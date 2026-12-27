//! A Steam that is closing. It still takes a link (`steam steam://rungameid/…` hands it over and
//! ends well), but never acts on it: the game isn't started, and once that Steam is gone nobody
//! remembers the link. Seen on the real machine: Steam, asked to quit, needed 13 s; a Play 6 s
//! into that was lost.
//!
//! Known to be closing: Lodestar asked it to quit after a game (noted in Steam's record, so
//! another Lodestar and `--play` see it too), or a `steam -shutdown` runs.

use super::{SteamPid, SteamStarted, is_steam_main, is_steam_starting};
use std::time::Duration;

/// How long after it was asked to quit a Steam that still runs counts as closing.
pub const LIMIT: Duration = Duration::from_secs(120);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
