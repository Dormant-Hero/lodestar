//! Pause game: the launch monitor stops every process of a running game (SIGSTOP to its
//! process groups and processes, the ones Stop would signal) and continues them again
//! (SIGCONT). Play time doesn't count while a game is paused.
//!
//! A paused game must never stay frozen. Lodestar continues it when it is resumed, stopped,
//! when it ends, and when Lodestar quits. For a Lodestar that dies without quitting (a crash, a
//! kill), each pause has a watchdog: a tiny `/bin/sh` that waits on a pipe only Lodestar holds.
//! When Lodestar goes, however it goes, the pipe closes and the shell continues what was
//! paused. A normal resume ends the watchdog first.

use std::collections::BTreeSet;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// What one pause stopped, for continuing it again.
pub(super) struct Frozen {
    /// When the pause began (awake time, like the session's own clock).
    pub at: Instant,
    /// Process groups signalled as a whole (every live member was the game's).
    pub groups: BTreeSet<i32>,
    /// (pid, start) of every process signalled one by one.
    pub pids: BTreeSet<(i32, u64)>,
    /// The watchdog shell, while the game is paused.
    watchdog: Option<Child>,
}

impl Frozen {
    pub fn new(at: Instant) -> Frozen {
        Frozen { at, groups: BTreeSet::new(), pids: BTreeSet::new(), watchdog: None }
    }

    /// Start the watchdog for what is stopped now (see the module docs). Lodestar keeps the
    /// write end of its stdin; nothing is ever written to it. False when it couldn't start: the
    /// pause is then called off (no pause without the watchdog).
    pub fn watch(&mut self) -> bool {
        self.watch_with(SHELL)
    }

    fn watch_with(&mut self, shell: &str) -> bool {
        self.end_watchdog();
        self.watchdog = spawn_watchdog(shell, &watchdog_script(&self.groups, &self.pids));
        self.watchdog.is_some()
    }

    /// The pause is over (continued by Lodestar itself): the watchdog goes without signalling.
    pub fn end_watchdog(&mut self) {
        if let Some(mut w) = self.watchdog.take() {
            // SIGKILL to our own child, then reap it.
            let _ = w.kill();
            let _ = w.wait();
        }
    }

    /// The watchdog's pid (tests).
    #[cfg(test)]
    pub fn watchdog_pid(&self) -> Option<i32> {
        self.watchdog.as_ref().map(|w| w.id() as i32)
    }

    /// Tests: what a Lodestar that dies leaves the watchdog with: its stdin closes.
    #[cfg(test)]
    pub fn drop_lodestar_end(&mut self) -> Option<Child> {
        let mut w = self.watchdog.take()?;
        drop(w.stdin.take());
        Some(w)
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        // Dropped without a resume (shouldn't happen): leave the watchdog to continue the
        // game, by closing its pipe, rather than killing it.
        if let Some(mut w) = self.watchdog.take() {
            drop(w.stdin.take());
            let _ = std::thread::Builder::new().name("pause-watchdog".into()).spawn(move || {
                let _ = w.wait();
            });
        }
    }
}

/// The shell script the watchdog runs: wait for the pipe to close, then continue each group
/// and process (one `kill` each, so one that has gone doesn't stop the rest; `kill -s CONT --`
/// works in dash and bash alike).
pub(super) fn watchdog_script(groups: &BTreeSet<i32>, pids: &BTreeSet<(i32, u64)>) -> String {
    let mut s = String::from("read -r _ ;");
    for g in groups.iter().filter(|&&g| g > 1) {
        s.push_str(&format!(" kill -s CONT -- -{g} 2>/dev/null;"));
    }
    for (p, _) in pids.iter().filter(|(p, _)| *p > 1) {
        s.push_str(&format!(" kill -s CONT -- {p} 2>/dev/null;"));
    }
    s.push_str(" exit 0");
    s
}

/// The watchdog's shell.
const SHELL: &str = "/bin/sh";

fn spawn_watchdog(shell: &str, script: &str) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(shell);
    cmd.args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own process group: Ctrl+C in a terminal that runs Lodestar doesn't end it.
        .process_group(0);
    // SAFETY: only marks descriptors close-on-exec between fork and exec (async-signal-safe), so
    // the shell holds none of Lodestar's files (controllers, sockets) while it waits.
    unsafe {
        cmd.pre_exec(|| {
            super::mark_inherited_fds_cloexec();
            Ok(())
        });
    }
    cmd.spawn().map_err(|e| log::warn!("couldn't start the pause watchdog: {e}")).ok()
}

/// `sig` to a process group (never 0, 1 or a negative id).
pub(super) fn signal_group(g: i32, sig: libc::c_int) {
    if g > 1 {
        // SAFETY: kill(2) on a group the monitor found to hold only the game's processes.
        unsafe { libc::kill(-g, sig) };
    }
}

/// `sig` to one process (never 0 or 1).
pub(super) fn signal_pid(p: i32, sig: libc::c_int) {
    if p > 1 {
        // SAFETY: kill(2) on one of the game's processes, just read from /proc.
        unsafe { libc::kill(p, sig) };
    }
}

/// The time paused by `now`: `total` from earlier pauses plus the one going on.
pub(super) fn paused_for(total: Duration, current: Option<&Frozen>, now: Instant) -> Duration {
    total + current.map_or(Duration::ZERO, |f| now.saturating_duration_since(f.at))
}

/// The UI's view of a game's pauses (the monitor keeps its own for the play time): for
/// "Paused" and for a session time that stands still while paused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Paused since then (None: running).
    pub since: Option<Instant>,
    /// Earlier pauses.
    pub total: Duration,
}

impl Clock {
    pub fn paused(&self) -> bool {
        self.since.is_some()
    }

    /// Paused time by `now`.
    pub fn paused_for(&self, now: Instant) -> Duration {
        self.total + self.since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    pub fn pause(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    pub fn resume(&mut self, now: Instant) {
        if let Some(t) = self.since.take() {
            self.total += now.saturating_duration_since(t);
        }
    }
}

/// Why a pause or resume didn't happen, in words for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseError {
    /// Lodestar doesn't follow that game (it ended, or was never started from here).
    NotRunning,
    /// Still starting (a launcher, a store client): nothing to pause yet.
    Starting,
    /// Being closed.
    Closing,
    /// None of the game's processes could be found.
    NothingFound,
    /// The launch monitor didn't answer in time.
    NoAnswer,
    /// The watchdog couldn't start, so the pause was called off.
    NoWatchdog,
}

impl std::fmt::Display for PauseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PauseError::NotRunning => "The game isn't running.",
            PauseError::Starting => "The game is still starting.",
            PauseError::Closing => "The game is closing.",
            PauseError::NothingFound => "Lodestar couldn't find the game's processes to pause.",
            PauseError::NoAnswer => "Lodestar didn't get an answer in time. Try again.",
            PauseError::NoWatchdog => {
                "Lodestar couldn't start the helper that makes sure a paused game always continues, so the game \
                 keeps running."
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// State letter of a process (`T` stopped), None once it has gone.
    pub(crate) fn state(pid: i32) -> Option<char> {
        let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        s.rsplit_once(')')?.1.trim_start().chars().next()
    }

    fn wait_state(pid: i32, want: impl Fn(Option<char>) -> bool) -> Option<char> {
        let t0 = Instant::now();
        loop {
            let s = state(pid);
            if want(s) || t0.elapsed() > Duration::from_secs(5) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A stand-in game: `sleep` in a process group of its own, started by the test.
    fn stand_in() -> Child {
        use std::os::unix::process::CommandExt;
        Command::new("sleep").arg("30").process_group(0).spawn().unwrap()
    }

    #[test]
    fn the_watchdog_script_continues_each_group_and_process_once_the_pipe_closes() {
        let groups = BTreeSet::from([4321]);
        let pids = BTreeSet::from([(4321, 9), (4400, 12), (1, 1)]);
        assert_eq!(
            watchdog_script(&groups, &pids),
            "read -r _ ; kill -s CONT -- -4321 2>/dev/null; kill -s CONT -- 4321 2>/dev/null; \
             kill -s CONT -- 4400 2>/dev/null; exit 0"
        );
        // Never pid / group 0 or 1.
        let s = watchdog_script(&BTreeSet::from([0, 1]), &BTreeSet::from([(0, 0), (1, 0)]));
        assert_eq!(s, "read -r _ ; exit 0");
    }

    #[test]
    fn a_lodestar_that_dies_leaves_its_watchdog_to_continue_the_game() {
        let mut game = stand_in();
        let pid = game.id() as i32;
        signal_group(pid, libc::SIGSTOP);
        assert_eq!(wait_state(pid, |s| s == Some('T')), Some('T'));
        let mut f = Frozen::new(Instant::now());
        f.groups.insert(pid);
        f.watch();
        let watchdog = f.watchdog_pid().unwrap();
        // While Lodestar lives, the watchdog only waits.
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(state(pid), Some('T'));
        assert!(state(watchdog).is_some());
        // Lodestar gone: its end of the pipe closes, and the game runs again.
        let mut w = f.drop_lodestar_end().unwrap();
        assert!(w.wait().unwrap().success());
        assert_ne!(wait_state(pid, |s| s != Some('T')), Some('T'));
        let _ = game.kill();
        let _ = game.wait();
    }

    #[test]
    fn a_normal_resume_ends_the_watchdog_without_it_signalling() {
        let mut game = stand_in();
        let pid = game.id() as i32;
        signal_pid(pid, libc::SIGSTOP);
        assert_eq!(wait_state(pid, |s| s == Some('T')), Some('T'));
        let mut f = Frozen::new(Instant::now());
        f.pids.insert((pid, 0));
        f.watch();
        let watchdog = f.watchdog_pid().unwrap();
        f.end_watchdog();
        assert_eq!(state(watchdog), None, "reaped");
        // The watchdog didn't continue it: that is Lodestar's own step.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(state(pid), Some('T'));
        signal_pid(pid, libc::SIGCONT);
        assert_ne!(wait_state(pid, |s| s != Some('T')), Some('T'));
        let _ = game.kill();
        let _ = game.wait();
    }

    #[test]
    fn no_watchdog_is_reported_so_the_pause_can_be_called_off() {
        let mut f = Frozen::new(Instant::now());
        f.pids.insert((999_999, 0));
        assert!(!f.watch_with("/nonexistent/sh"));
        assert_eq!(f.watchdog_pid(), None);
        assert!(f.watch());
        f.end_watchdog();
    }

    #[test]
    fn paused_time_adds_the_pause_going_on() {
        let t0 = Instant::now();
        let f = Frozen::new(t0);
        let later = t0 + Duration::from_secs(5);
        assert_eq!(paused_for(Duration::from_secs(3), Some(&f), later), Duration::from_secs(8));
        assert_eq!(paused_for(Duration::from_secs(3), None, later), Duration::from_secs(3));
    }

    #[test]
    fn the_ui_clock_stands_still_while_paused() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let mut c = Clock::default();
        assert!(!c.paused());
        c.pause(s(10));
        c.pause(s(12)); // a second pause changes nothing
        assert!(c.paused());
        assert_eq!(c.paused_for(s(15)), Duration::from_secs(5));
        c.resume(s(20));
        c.resume(s(25));
        assert!(!c.paused());
        assert_eq!(c.paused_for(s(100)), Duration::from_secs(10));
    }

    #[test]
    fn errors_are_said_in_plain_words() {
        assert_eq!(PauseError::Starting.to_string(), "The game is still starting.");
        assert!(PauseError::NothingFound.to_string().contains("couldn't find"));
    }
}
