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

/// The processes whose windows are the game's (to bring it back with Resume, to put it on the
/// game's screen): as [`game_pids`], but without the store client's own processes and what isn't
/// the game.
///
/// * A Steam game, once Steam's reaper for it runs: only the reaper's processes. A Steam that
///   Lodestar started for the launch carries the launch's tag, so all of Steam (its library and
///   store windows, its web helper's sandbox with its own namespace pids) would count otherwise:
///   found on the real machine, where Resume brought Steam's store window to the front.
/// * The Steam client (`steam`, `steamwebhelper`) and what it runs are left out, and so is a web
///   browser with its children: a launcher's login or store page, or a link the game opens, can
///   start the player's browser as the game's child (or with Lodestar's launch tag); its windows
///   are the player's, not the game's.
/// * Heroic's own processes are left out, the game it starts (its child) stays.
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

fn pids(proc_root: &Path, id: GameId, steam_appid: Option<u32>, windows: bool) -> Vec<u32> {
    use crate::launch::hygiene::{is_heroic_process, is_steam_client_process};
    let procs = procfs::read_procs_in(proc_root, true);
    // Not the game, nor anything they start (a Steam game's reaper is found by its app id).
    let skip =
        |p: &procfs::ProcInfo| windows && (is_browser(p) || p.cmdline.as_deref().is_some_and(is_steam_client_process));
    // Not the game, but what they start may be.
    let pass = |p: &procfs::ProcInfo| windows && p.cmdline.as_deref().is_some_and(is_heroic_process);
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
    // Everything the Steam client (or a browser) runs, its sandboxes included: never the game's
    // windows, whatever tag it inherited; a game's reaper is taken by its app id below.
    let mut banned: std::collections::HashSet<i32> = procs.iter().filter(|p| skip(p)).map(|p| p.pid).collect();
    let mut queue: Vec<i32> = banned.iter().copied().collect();
    while let Some(parent) = queue.pop() {
        for p in procs.iter().filter(|p| p.ppid == parent) {
            if banned.insert(p.pid) {
                queue.push(p.pid);
            }
        }
    }
    if windows && steam_appid.is_some() {
        let reapers: Vec<i32> = roots
            .iter()
            .copied()
            .filter(|r| {
                procs.iter().any(|p| {
                    p.pid == *r && p.cmdline.as_deref().and_then(crate::launch::track::reaper_appid) == steam_appid
                })
            })
            .collect();
        if !reapers.is_empty() {
            roots = reapers;
        } else {
            roots.retain(|r| !banned.contains(r));
        }
    } else {
        roots.retain(|r| !banned.contains(r));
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
        if procs.iter().any(|p| p.pid == pid && pass(p)) {
            continue;
        }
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

    /// Resume brings back the game's window, never Steam's: with a Steam Lodestar started for
    /// the launch (it carries the launch's tag, so all of Steam did count) and with a Steam that
    /// already ran; Steam's web helper sandbox and its namespace pids stay out.
    #[test]
    fn the_games_windows_are_never_steams() {
        use crate::procfs::fake::{self, P};
        for steam_was_running in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            const F: i32 = 4_500_000;
            let tag = format!("{}={}", crate::launch::track::TAG_VAR, crate::launch::track::new_tag(63));
            fake::boot(root, 1_700_000_000);
            let env: Vec<&str> = if steam_was_running { vec![] } else { vec![&tag] };
            // `steam steam://rungameid/…` (Lodestar's child: tagged), the client, its web helper
            // in its sandbox (namespace pids), and the reaper with the game.
            fake::add(root, P::new(F + 1, 10, &["/usr/bin/steam", "steam://rungameid/2679460"]).env(&[&tag]));
            fake::add(
                root,
                P::new(F + 2, 11, &["/home/u/.local/share/Steam/ubuntu12_32/steam", "-srt-logger-opened"])
                    .env(&env)
                    .parent(F + 1, F + 2, F + 2),
            );
            fake::add(
                root,
                P::new(F + 3, 12, &["/home/u/.local/share/Steam/ubuntu12_64/srt-bwrap", "--args"]).env(&env).parent(
                    F + 2,
                    F + 2,
                    F + 2,
                ),
            );
            fake::add(
                root,
                P::new(F + 4, 13, &["/home/u/.local/share/Steam/steamrt64/steamwebhelper"]).env(&env).parent(
                    F + 3,
                    F + 2,
                    F + 2,
                ),
            );
            std::fs::write(root.join((F + 3).to_string()).join("status"), "NSpid:\t4500003\t3\n").unwrap();
            std::fs::write(root.join((F + 4).to_string()).join("status"), "NSpid:\t4500004\t4\n").unwrap();
            fake::add(
                root,
                P::new(F + 5, 14, &["/home/u/.local/share/Steam/ubuntu12_32/reaper", "SteamLaunch", "AppId=2679460"])
                    .env(&env)
                    .parent(F + 2, F + 2, F + 2),
            );
            fake::add(
                root,
                P::new(F + 6, 15, &["S:\\steamapps\\common\\METAPHOR\\METAPHOR.exe"]).env(&env).parent(
                    F + 5,
                    F + 5,
                    F + 5,
                ),
            );
            std::fs::write(root.join((F + 6).to_string()).join("status"), "NSpid:\t4500006\t32\n").unwrap();
            let mut got = window_pids(root, 63, Some(2679460));
            got.sort();
            assert_eq!(got, vec![32, (F + 5) as u32, (F + 6) as u32], "Steam ran before: {steam_was_running}");
            // Before Steam's reaper runs: none of Steam either.
            let reaperless = window_pids(root, 63, Some(1));
            assert!(!reaperless.iter().any(|p| [3, 4, (F + 2) as u32, (F + 4) as u32].contains(p)), "{reaperless:?}");
        }
        // Heroic's own window isn't the game's; the game it starts is.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        const H: i32 = 4_600_000;
        let tag = format!("{}={}", crate::launch::track::TAG_VAR, crate::launch::track::new_tag(5));
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(H + 1, 10, &["/opt/Heroic/heroic"]).env(&[&tag]));
        fake::add(root, P::new(H + 2, 11, &["/g/game.exe"]).env(&[&tag]).parent(H + 1, H + 1, H + 1));
        assert_eq!(window_pids(root, 5, None), vec![(H + 2) as u32]);
    }
}
