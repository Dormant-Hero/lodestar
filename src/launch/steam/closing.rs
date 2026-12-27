//! A Steam that is closing. It still takes a link (`steam steam://rungameid/…` hands it over and
//! ends well), but never acts on it: the game isn't started, and once that Steam is gone nobody
//! remembers the link. Seen on the real machine: Steam, asked to quit, needed 13 s; a Play 6 s
//! into that was lost.
//!
//! * **Known to be closing**: Lodestar asked it to quit after a game (noted in Steam's record, so
//!   another Lodestar and `--play` see it too), or a `steam -shutdown` runs. A launch then waits
//!   until that client is gone ([`wait`]) and starts Steam as for any game.
//! * **Not known** (the player quit it from its menu, it crashed): the launch monitor sees that the
//!   client the link went to is gone and sends the link again, once
//!   (`track::update_steam`).

use super::{SteamPid, SteamStarted, is_steam_main, is_steam_starting};
use std::time::{Duration, Instant};

/// How long after it was asked to quit a Steam that still runs counts as closing, and the longest
/// a launch waits for one: after that the link goes to it as to any other.
pub const LIMIT: Duration = Duration::from_secs(120);
/// How often it is looked at.
const POLL: Duration = Duration::from_millis(250);
/// Steam's start scripts are still there this long after its client went: they are starting
/// another one (it restarts itself), not on their way out.
const SCRIPTS: Duration = Duration::from_secs(3);

/// What Steam does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// None runs or starts.
    Gone,
    /// It runs: its main processes (none yet: it is starting).
    Runs(Vec<SteamPid>),
    /// These are closing.
    Closing(Vec<SteamPid>),
}

/// `steam … -shutdown`: asks the running client to quit (it isn't one itself, nor starts one).
pub fn is_shutdown(cmdline: &[String]) -> bool {
    (is_steam_main(cmdline) || is_steam_starting(cmdline)) && cmdline.iter().any(|a| a == "-shutdown")
}

/// What Steam does, from the live processes `procs`, and the record of a Steam Lodestar started.
pub fn state<'a>(
    procs: impl Iterator<Item = (SteamPid, &'a [String])>,
    rec: Option<&SteamStarted>,
    now_unix: u64,
) -> State {
    let (mut mains, mut starting, mut asked) = (vec![], false, false);
    for (p, c) in procs {
        if is_shutdown(c) {
            asked = true;
        } else if is_steam_main(c) {
            mains.push(p);
        } else if is_steam_starting(c) {
            starting = true;
        }
    }
    let told = rec.filter(|r| r.closing.is_some_and(|at| now_unix.saturating_sub(at) < LIMIT.as_secs()));
    let closing: Vec<SteamPid> = match told {
        _ if asked => mains.clone(),
        Some(r) => mains.iter().filter(|p| r.pids.contains(p)).copied().collect(),
        None => vec![],
    };
    if !closing.is_empty() {
        State::Closing(closing)
    } else if starting || !mains.is_empty() {
        State::Runs(mains)
    } else {
        State::Gone
    }
}

/// How [`wait`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// No Steam was closing.
    Not,
    /// It is gone, or another one runs.
    Closed,
    /// It still runs after [`LIMIT`].
    Still,
    /// `go_on` said no.
    Stopped,
}

/// Wait while the Steam that `look` sees closes. `begin` is called once if there is one; `go_on`
/// at each look (false: stop waiting).
pub fn wait(look: &dyn Fn() -> State, begin: &mut dyn FnMut(), go_on: &dyn Fn() -> bool) -> Waited {
    wait_with(look, begin, go_on, LIMIT, POLL)
}

fn wait_with(
    look: &dyn Fn() -> State,
    begin: &mut dyn FnMut(),
    go_on: &dyn Fn() -> bool,
    limit: Duration,
    poll: Duration,
) -> Waited {
    let t0 = Instant::now();
    let mut closing: Vec<SteamPid> = vec![];
    // Since when only Steam's scripts are left.
    let mut scripts: Option<Instant> = None;
    loop {
        match look() {
            State::Closing(p) => {
                if closing.is_empty() {
                    begin();
                }
                closing.extend(p);
                scripts = None;
            }
            _ if closing.is_empty() => return Waited::Not,
            State::Gone => return Waited::Closed,
            State::Runs(mains) if mains.is_empty() => {
                if scripts.get_or_insert_with(Instant::now).elapsed() >= SCRIPTS {
                    return Waited::Closed;
                }
            }
            // Another client: the one that closed is gone.
            State::Runs(mains) if mains.iter().any(|m| !closing.contains(m)) => return Waited::Closed,
            // The command that asked it to quit has ended; it is still on its way out.
            State::Runs(_) => {}
        }
        if !go_on() {
            return Waited::Stopped;
        }
        if t0.elapsed() >= limit {
            return Waited::Still;
        }
        std::thread::sleep(poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const MAIN: &str = "/home/u/.local/share/Steam/steamrt64/steam";

    fn at(pid: i32) -> SteamPid {
        SteamPid { pid, start: pid as u64 * 10 }
    }

    fn look(procs: &[(i32, &str)], rec: Option<&SteamStarted>, now: u64) -> State {
        let words: Vec<(SteamPid, Vec<String>)> =
            procs.iter().map(|(p, c)| (at(*p), c.split(' ').map(str::to_string).collect())).collect();
        state(words.iter().map(|(p, c)| (*p, c.as_slice())), rec, now)
    }

    fn told(closing: Option<u64>, pids: &[i32]) -> SteamStarted {
        SteamStarted { closing, pids: pids.iter().map(|p| at(*p)).collect(), ..Default::default() }
    }

    #[test]
    fn a_steam_asked_to_quit_is_closing_until_it_is_gone() {
        let steam = [(7, MAIN), (8, "./steamwebhelper --type=renderer")];
        assert_eq!(look(&[], None, 1000), State::Gone);
        assert_eq!(look(&steam, None, 1000), State::Runs(vec![at(7)]));
        // Lodestar started it and hasn't asked it to quit.
        assert_eq!(look(&steam, Some(&told(None, &[7])), 1000), State::Runs(vec![at(7)]));
        let rec = told(Some(990), &[7]);
        assert_eq!(look(&steam, Some(&rec), 1000), State::Closing(vec![at(7)]));
        assert_eq!(look(&[], Some(&rec), 1000), State::Gone);
        // One the player started since, and an old record: not that one.
        assert_eq!(look(&[(9, MAIN)], Some(&rec), 1000), State::Runs(vec![at(9)]));
        // It didn't quit after all.
        assert_eq!(look(&steam, Some(&rec), 990 + LIMIT.as_secs()), State::Runs(vec![at(7)]));
    }

    #[test]
    fn the_command_that_asks_steam_to_quit_is_no_steam() {
        let ask = "/bin/sh /usr/bin/steam -shutdown";
        assert_eq!(look(&[(5, ask)], None, 0), State::Gone);
        assert_eq!(look(&[(5, ask), (7, MAIN)], None, 0), State::Closing(vec![at(7)]));
        assert_eq!(look(&[(5, &format!("{MAIN} -shutdown")), (7, MAIN)], None, 0), State::Closing(vec![at(7)]));
        assert_eq!(
            look(&[(5, "flatpak run com.valvesoftware.Steam -shutdown"), (7, MAIN)], None, 0),
            State::Closing(vec![at(7)])
        );
        // Starting: no client yet.
        assert_eq!(look(&[(5, "/bin/sh /usr/bin/steam -silent")], None, 0), State::Runs(vec![]));
    }

    /// The states one after the other (the last one stays), and what became of the wait.
    fn waited(states: &[State], go_on: impl Fn(usize) -> bool, limit: Duration) -> (Waited, u32) {
        let (n, begun) = (Cell::new(0), RefCell::new(0));
        let see = || {
            let i = n.replace(n.get() + 1);
            states[i.min(states.len() - 1)].clone()
        };
        let w = wait_with(&see, &mut || *begun.borrow_mut() += 1, &|| go_on(n.get()), limit, Duration::from_millis(1));
        (w, begun.into_inner())
    }

    #[test]
    fn a_launch_waits_for_a_closing_steam() {
        let (closing, long) = (State::Closing(vec![at(7)]), Duration::from_secs(60));
        let runs = |p: &[i32]| State::Runs(p.iter().map(|p| at(*p)).collect());
        let always = |_| true;
        assert_eq!(waited(&[State::Gone], always, long), (Waited::Not, 0));
        assert_eq!(waited(&[runs(&[7])], always, long), (Waited::Not, 0));
        assert_eq!(waited(&[runs(&[])], always, long), (Waited::Not, 0), "Steam is starting");
        assert_eq!(waited(&[closing.clone(), closing.clone(), State::Gone], always, long), (Waited::Closed, 1));
        // The command that asked it ended first, its scripts last.
        let seen = [closing.clone(), runs(&[7]), runs(&[7]), runs(&[]), State::Gone];
        assert_eq!(waited(&seen, always, long), (Waited::Closed, 1));
        // The player opened Steam again meanwhile, or it restarted itself.
        assert_eq!(waited(&[closing.clone(), runs(&[9])], always, long), (Waited::Closed, 1));
        // It never goes; cancelled.
        assert_eq!(waited(std::slice::from_ref(&closing), always, Duration::from_millis(20)), (Waited::Still, 1));
        assert_eq!(waited(&[closing], |n| n < 5, long), (Waited::Stopped, 1));
    }
}
