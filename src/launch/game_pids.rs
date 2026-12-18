//! The processes of a game Lodestar started (to bring its window back, to put it on its
//! screen): those carrying Lodestar's launch tag for it, Steam's reaper for its app id, and all
//! their descendants, with their pid-namespace pids (`_NET_WM_PID` of containerised games).

use crate::model::GameId;
use crate::procfs;
use std::path::Path;

/// Pids (real and pid-namespace ones, for `_NET_WM_PID` of containerised games) of the processes
/// of game `id`: those whose environment carries a launch tag for it from this library (another
/// library's game `id` is another game), Steam's reaper for `steam_appid`, and all their descendants.
pub fn game_pids(proc_root: &Path, id: GameId, steam_appid: Option<u32>) -> Vec<u32> {
    pids(proc_root, id, steam_appid, false)
}

/// The processes whose windows are the game's (to put them on the game's screen): as
/// [`game_pids`], but a web browser among them and its children are left out. A launcher's login
/// or store page, or a link the game opens, can start the player's browser as the game's child
/// (or with Lodestar's launch tag); its windows are the player's, not the game's.
pub fn window_pids(proc_root: &Path, id: GameId, steam_appid: Option<u32>) -> Vec<u32> {
    pids(proc_root, id, steam_appid, true)
}

/// Web browsers, by the file name of the program (`cmdline[0]`).
const BROWSERS: &[&str] = &[
    "firefox",
    "firefox-bin",
    "firefox-esr",
    "librewolf",
    "waterfox",
    "floorp",
    "zen",
    "zen-bin",
    "chrome",
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "brave",
    "brave-browser",
    "vivaldi",
    "vivaldi-bin",
    "opera",
    "msedge",
    "microsoft-edge",
    "thorium",
    "falkon",
    "epiphany",
    "konqueror",
];

fn is_browser(p: &procfs::ProcInfo) -> bool {
    let Some(prog) = p.cmdline.as_ref().and_then(|c| c.first()) else { return false };
    let name = prog.rsplit('/').next().unwrap_or(prog);
    BROWSERS.contains(&name)
}

fn pids(proc_root: &Path, id: GameId, steam_appid: Option<u32>, skip_browsers: bool) -> Vec<u32> {
    let procs = procfs::read_procs_in(proc_root, true);
    let skip = |p: &procfs::ProcInfo| skip_browsers && is_browser(p);
    let tag_key = crate::launch::track::TAG_VAR.as_bytes();
    let mut roots: Vec<i32> = vec![];
    for p in &procs {
        if p.zombie || skip(p) {
            continue;
        }
        let steam =
            steam_appid.is_some() && p.cmdline.as_deref().and_then(crate::launch::track::reaper_appid) == steam_appid;
        let tagged = procfs::read_environ(proc_root, p.pid).is_some_and(|env| {
            procfs::env_entries(&env).any(|(k, v)| {
                k == tag_key
                    && crate::launch::track::parse_own_tag(&String::from_utf8_lossy(v)).is_some_and(|t| t.id == id)
            })
        });
        if steam || tagged {
            roots.push(p.pid);
        }
    }
    // Descendants (a launcher's child is the game; Steam's reaper runs it).
    let mut all: Vec<i32> = roots.clone();
    let mut i = 0;
    while i < all.len() {
        let parent = all[i];
        for p in &procs {
            if p.ppid == parent && !all.contains(&p.pid) && !p.zombie && !skip(p) {
                all.push(p.pid);
            }
        }
        i += 1;
    }
    let mut out: Vec<u32> = vec![];
    for pid in all {
        for x in std::iter::once(pid).chain(nspids(proc_root, pid)) {
            if x > 1 && !out.contains(&(x as u32)) {
                out.push(x as u32);
            }
        }
    }
    out
}

/// A process' pids in nested pid namespaces (`NSpid:` beyond the first).
fn nspids(proc_root: &Path, pid: i32) -> Vec<i32> {
    std::fs::read_to_string(proc_root.join(pid.to_string()).join("status"))
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("NSpid:"))
                .map(|l| l.split_whitespace().skip(2).filter_map(|x| x.parse().ok()).collect())
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_processes_by_tag_and_steam_reaper() {
        use crate::procfs::fake::{self, P};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        const F: i32 = 4_200_000;
        let tag7 = format!("{}={}-7-1700000000000000000", crate::launch::track::TAG_VAR, F + 99);
        let tag8 = format!("{}={}-8-1700000000000000000", crate::launch::track::TAG_VAR, F + 99);
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(F + 1, 10, &["/g/launcher"]).env(&[&tag7]));
        fake::add(root, P::new(F + 2, 11, &["/g/game.exe"]).parent(F + 1, F + 1, F + 1));
        fake::add(root, P::new(F + 3, 12, &["/other"]).env(&[&tag8]));
        fake::add(root, P::new(F + 4, 13, &["/s/reaper", "SteamLaunch", "AppId=570", "--", "/g/dota"]));
        fake::add(root, P::new(F + 5, 14, &["/g/dota2"]).parent(F + 4, F + 4, F + 4));
        std::fs::write(root.join((F + 2).to_string()).join("status"), "Name:\tgame\nNSpid:\t4200002\t12\n").unwrap();
        // Game 7 of this library launched by today's Lodestar (the tag names the library) …
        let own = format!("{}={}", crate::launch::track::TAG_VAR, crate::launch::track::new_tag(7));
        fake::add(root, P::new(F + 6, 15, &["/g/again"]).env(&[&own]));
        // … and game 7 of another library (another Lodestar's, a test run's): another game.
        let other = format!("{}={}-7-1700000000000000000-0123abcd", crate::launch::track::TAG_VAR, F + 98);
        fake::add(root, P::new(F + 7, 16, &["/elsewhere/game"]).env(&[&other]));
        fake::add(root, P::new(F + 8, 17, &["/elsewhere/child"]).parent(F + 7, F + 7, F + 7));
        let mut got = game_pids(root, 7, None);
        got.sort();
        assert_eq!(
            got,
            vec![12, (F + 1) as u32, (F + 2) as u32, (F + 6) as u32],
            "another library's game 7 is left out"
        );
        let mut got = game_pids(root, 99, Some(570));
        got.sort();
        assert_eq!(got, vec![(F + 4) as u32, (F + 5) as u32]);
        assert!(game_pids(root, 99, None).is_empty());
    }

    #[test]
    fn a_browser_the_game_starts_isnt_the_games_window() {
        use crate::procfs::fake::{self, P};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        const F: i32 = 4_400_000;
        let tag = format!("{}={}-7-1700000000000000000", crate::launch::track::TAG_VAR, F + 99);
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(F + 1, 10, &["/g/launcher"]).env(&[&tag]));
        // The launcher's login page in the player's browser, and the browser's own children.
        fake::add(root, P::new(F + 2, 11, &["/usr/lib/firefox/firefox", "https://login"]).parent(F + 1, F + 1, F + 1));
        fake::add(root, P::new(F + 3, 12, &["/usr/lib/firefox/firefox", "-contentproc"]).parent(F + 2, F + 2, F + 2));
        fake::add(root, P::new(F + 4, 13, &["/opt/google/chrome/chrome"]).env(&[&tag]));
        fake::add(root, P::new(F + 5, 14, &["/g/game.exe"]).parent(F + 1, F + 1, F + 1));
        let mut all = game_pids(root, 7, None);
        all.sort();
        assert_eq!(all.len(), 5, "the game's processes all the same (to bring it back, to end it)");
        let mut windows = window_pids(root, 7, None);
        windows.sort();
        assert_eq!(windows, vec![(F + 1) as u32, (F + 5) as u32]);
    }
}
