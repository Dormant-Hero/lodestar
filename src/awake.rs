//! Play sessions count the time the PC was awake, not the time it slept (suspend).
//!
//! The rule: a session's length is measured on `CLOCK_MONOTONIC`, which stops while the PC
//! sleeps. Rust's `Instant` reads that clock on Linux, so the launch monitor's `Instant`
//! differences already are awake time. Anything dated on a clock that keeps going in sleep
//! (`CLOCK_BOOTTIME`, which process start times in /proc are counted on, and unix time) is
//! turned into awake time here.

use std::time::Duration;

/// The awake clock ([`Clocks::awake`], milliseconds) when the game was launched. Every game
/// launch carries it in its environment, so a Lodestar that picks the game up later (restarted
/// while it plays) can time it by awake time too.
pub const LAUNCH_VAR: &str = "LODESTAR_LAUNCH_AWAKE_MS";

/// One reading of the two clocks that start at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clocks {
    /// `CLOCK_MONOTONIC`: time awake since boot.
    pub awake: Duration,
    /// `CLOCK_BOOTTIME`: time since boot, sleep included.
    pub boot: Duration,
}

impl Clocks {
    pub fn now() -> Clocks {
        // Read the boot clock last, so a sleep between the two readings can't make it look
        // shorter than the awake clock.
        let awake = read(libc::CLOCK_MONOTONIC);
        Clocks { awake, boot: read(libc::CLOCK_BOOTTIME).max(awake) }
    }

    /// Awake time since a moment `ago` back on the boot clock (sleep included) that belongs to a
    /// launch made at `launched` on the awake clock: no more than either. The moment may be later
    /// than the launch (a launcher that waited, then started the game), so sleep since the launch
    /// is never simply taken off `ago`. Launch unknown (`None`, an older Lodestar's): the boot
    /// clock as before, but never more than the time awake since boot.
    pub fn awake_since(&self, ago: Duration, launched: Option<Duration>) -> Duration {
        let since_launch = launched.map_or(self.awake, |l| self.awake.saturating_sub(l));
        ago.min(since_launch)
    }
}

fn read(clock: libc::clockid_t) -> Duration {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime only writes the timespec it is given.
    if unsafe { libc::clock_gettime(clock, &mut ts) } != 0 {
        return Duration::ZERO;
    }
    Duration::new(ts.tv_sec.max(0) as u64, ts.tv_nsec.clamp(0, 999_999_999) as u32)
}

/// The value of [`LAUNCH_VAR`] for a launch starting now.
pub fn launch_var_value() -> String {
    Clocks::now().awake.as_millis().to_string()
}

/// [`LAUNCH_VAR`]'s value as read from a game's environment.
pub fn parse_launch_var(v: &str) -> Option<Duration> {
    v.trim().parse::<u64>().ok().map(Duration::from_millis)
}

/// When a running game started: the wall-clock time to show ("Started 20:15") and the awake
/// clock to time it by ("Playing for 1 h").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Since {
    /// Unix seconds.
    pub unix: i64,
    /// [`Clocks::awake`] at the start.
    awake: Duration,
}

impl Since {
    pub fn now() -> Since {
        Since::ago(Clocks::now(), crate::model::now_unix(), Duration::ZERO, Duration::ZERO)
    }

    /// A start `wall_ago` back in real time and `awake_ago` back in awake time from `now`
    /// (`now_unix`).
    pub fn ago(now: Clocks, now_unix: i64, wall_ago: Duration, awake_ago: Duration) -> Since {
        Since { unix: now_unix - wall_ago.as_secs() as i64, awake: now.awake.saturating_sub(awake_ago) }
    }

    /// How long the game has been played by `now`: awake time only.
    pub fn played(&self, now: Clocks) -> Duration {
        now.awake.saturating_sub(self.awake)
    }

    /// The same start, with `paused` (Pause game) left out of the time played since: the
    /// session time stands still while the game is paused. "Started" keeps the real time.
    pub fn without(self, paused: Duration) -> Since {
        Since { unix: self.unix, awake: self.awake + paused }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: u64 = 3600;

    fn at(awake: u64, boot: u64) -> Clocks {
        Clocks { awake: Duration::from_secs(awake), boot: Duration::from_secs(boot) }
    }

    #[test]
    fn a_session_that_spans_a_suspend_counts_only_the_awake_hours() {
        // Booted, slept 1 h, then the game was launched (2 h awake, boot clock 3 h).
        let launch = at(2 * H, 3 * H);
        // Played 6 h, the PC slept 8 h, the game ended 10 s after it woke.
        let end = at(8 * H + 10, 17 * H + 10);
        let ago = end.boot - launch.boot;
        assert_eq!(end.awake_since(ago, Some(launch.awake)), Duration::from_secs(6 * H + 10));
        // A launch that didn't record it: the boot clock, as before, but never more than the PC
        // was awake since boot.
        assert_eq!(end.awake_since(ago, None), end.awake);
        assert_eq!(end.awake_since(Duration::from_secs(H), None), Duration::from_secs(H));
    }

    #[test]
    fn sleep_before_the_game_started_is_not_taken_off_twice() {
        // Launched in the evening (1 h awake so far), the launcher waited through 8 h of sleep;
        // the game itself started in the morning and has run 2 h.
        let end = at(3 * H, 11 * H);
        assert_eq!(
            end.awake_since(Duration::from_secs(2 * H), Some(Duration::from_secs(H))),
            Duration::from_secs(2 * H)
        );
        // Sleep long before the launch counts for nothing either way.
        let end = at(3 * H, 11 * H);
        assert_eq!(end.awake_since(Duration::from_secs(H), Some(Duration::from_secs(2 * H))), Duration::from_secs(H));
        // A value from a later awake clock than now (can't be this boot's): nothing counted
        // rather than too much.
        assert_eq!(end.awake_since(Duration::from_secs(H), Some(Duration::from_secs(50 * H))), Duration::ZERO);
    }

    #[test]
    fn playing_for_leaves_out_the_night_but_started_keeps_the_real_time() {
        let started = at(5 * H, 5 * H);
        let since = Since::ago(started, 1_000_000, Duration::ZERO, Duration::ZERO);
        // 2 h played, 8 h asleep, 1 h played.
        let now = at(8 * H, 16 * H);
        assert_eq!(since.played(now), Duration::from_secs(3 * H));
        assert_eq!(since.unix, 1_000_000);
        // 1 h of the 3 paused (Pause game): 2 h played, started at the same time.
        let paused = since.without(Duration::from_secs(H));
        assert_eq!(paused.played(now), Duration::from_secs(2 * H));
        assert_eq!(paused.unix, 1_000_000);
        // Picked up 30 min (awake) after its start, which was 9 h ago in real time.
        let picked = Since::ago(now, 2_000_000, Duration::from_secs(9 * H), Duration::from_secs(H / 2));
        assert_eq!((picked.unix, picked.played(now)), (2_000_000 - 9 * H as i64, Duration::from_secs(H / 2)));
    }

    #[test]
    fn the_launch_variable_reads_back() {
        assert_eq!(parse_launch_var(" 28500000 "), Some(Duration::from_secs(28_500)));
        assert_eq!(parse_launch_var("soon"), None);
        let v = parse_launch_var(&launch_var_value()).unwrap();
        assert!(v <= Clocks::now().awake && v > Duration::ZERO, "{v:?}");
    }

    #[test]
    fn the_boot_clock_is_never_behind_the_awake_clock() {
        let c = Clocks::now();
        assert!(c.boot >= c.awake && c.awake > Duration::ZERO, "{c:?}");
    }
}
