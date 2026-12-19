//! Lodestar's answers to the session script (`kwin::session_script`) over D-Bus, so one script
//! can stay loaded for the whole game: KWin scripts can't look at processes, and a script loaded
//! again for every new process of a starting game forgot what it was doing.
//!
//! * `IsGame(pid)`: whether a window's process is the running game's. The script asks when a
//!   window of a process it doesn't know yet opens, and places the window on the answer.
//! * `Settling(window, tries)`: a window of the game the script placed is being held to its
//!   screen for a few seconds (`kwin::SETTLE_MS`). If the script is loaded again in that time (a
//!   setting changed), the next one is told and keeps holding it ([`Shared::settling`]).
//! * `SteamWindow(window)`: the Steam client opened a window while a Steam game Lodestar started
//!   was starting (its shaders, an update). A script loaded later (a retry of the launch, a
//!   setting changed) is told, and that window still uncovers its screen
//!   ([`Shared::steam_windows`]).
//!
//! Answered on a session-bus connection of Lodestar's own under a name with its pid
//! ([`bus_name`]), from zbus's threads: a stuck UI thread doesn't stop the answers (the covers'
//! own sign of life is their titles). Numbers come as text: a script's numbers can reach D-Bus
//! as integers or doubles.

use crate::model::GameId;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PATH: &str = "/io/github/Dormant_Hero/Lodestar/Screens";
pub const IFACE: &str = "io.github.Dormant_Hero.Lodestar.Screens";

/// The bus name Lodestar (process `pid`) answers under.
pub fn bus_name(pid: u32) -> String {
    format!("{IFACE}.p{pid}")
}

/// A lookup this recent answers "no" without looking again (a script loaded asks about every
/// window's process at once).
const FRESH: Duration = Duration::from_millis(50);

/// The running game, as the answers need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: GameId,
    /// Its Steam app id (Steam's reaper runs it).
    pub steam_appid: Option<u32>,
    /// A cloud game: the browser Lodestar starts is the game, not a page the game opened.
    pub in_browser: bool,
}

impl Game {
    /// The processes whose windows are this game's (`launch::game_pids`).
    fn window_pids(&self, proc_root: &std::path::Path) -> Vec<u32> {
        use crate::launch::game_pids;
        if self.in_browser {
            game_pids::game_pids(proc_root, self.id, self.steam_appid)
        } else {
            game_pids::window_pids(proc_root, self.id, self.steam_appid)
        }
    }
}

/// What the answers are given from. The UI thread sets the game; the answers fill the rest.
#[derive(Debug, Default)]
pub struct Shared {
    /// The running game, while the session script may ask.
    game: Option<Game>,
    /// Its windows' processes as last looked up, and when.
    looked: Option<(Instant, Vec<u32>)>,
    /// The game's windows being held to their screen: KWin's id for each, since when, and how
    /// often it was sent back.
    settling: HashMap<String, (Instant, u32)>,
    /// The Steam client's windows opened while a Steam game was starting (KWin's id), and when;
    /// kept across games, for a retry ([`STEAM_WINDOWS_FOR`]).
    steam_windows: HashMap<String, Instant>,
}

/// How long a Steam window opened while a game was starting still counts as Steam's question
/// for a later script: as long as Lodestar keeps Steam open for a retry
/// (`launch::steam::SteamTiming::retry`).
pub const STEAM_WINDOWS_FOR: Duration = Duration::from_secs(600);

pub type Handle = Arc<Mutex<Shared>>;

impl Shared {
    /// The running game (None: none); a new one starts with nothing known.
    pub fn set_game(&mut self, game: Option<Game>) {
        if self.game != game {
            let steam_windows = std::mem::take(&mut self.steam_windows);
            *self = Shared { game, steam_windows, ..Default::default() };
        }
    }

    /// The game's windows' processes found so far.
    pub fn known(&self) -> Vec<u32> {
        self.looked.as_ref().map(|(_, p)| p.clone()).unwrap_or_default()
    }

    /// The windows still held at `now`: KWin's id, the time left (ms) and the tries used.
    pub fn settling(&mut self, now: Instant) -> Vec<(String, u64, u32)> {
        let all = Duration::from_millis(super::kwin::SETTLE_MS);
        self.settling.retain(|_, (at, _)| now.saturating_duration_since(*at) < all);
        let mut out: Vec<(String, u64, u32)> = self
            .settling
            .iter()
            .map(|(id, (at, tries))| {
                let left = all.saturating_sub(now.saturating_duration_since(*at));
                (id.clone(), left.as_millis() as u64, *tries)
            })
            .collect();
        out.sort();
        out
    }
}

impl Shared {
    /// The Steam client's windows opened while a Steam game was starting, still counted at `now`
    /// (KWin's ids).
    pub fn steam_windows(&mut self, now: Instant) -> Vec<String> {
        self.steam_windows.retain(|_, at| now.saturating_duration_since(*at) < STEAM_WINDOWS_FOR);
        let mut out: Vec<String> = self.steam_windows.keys().cloned().collect();
        out.sort();
        out
    }
}

/// Whether `id` is a KWin window id (`internalId`, a UUID in braces): only those are kept and
/// written into a later script.
fn kwin_id(id: &str) -> bool {
    id.len() == 38
        && id.starts_with('{')
        && id.ends_with('}')
        && id.as_bytes()[1..37].iter().all(|b| b.is_ascii_hexdigit() || *b == b'-')
}

struct Answers {
    shared: Handle,
    proc_root: PathBuf,
}

#[zbus::interface(name = "io.github.Dormant_Hero.Lodestar.Screens")]
impl Answers {
    /// Whether process `pid` is the running game's, a browser it started left out unless the
    /// game plays in a browser ([`Game::window_pids`]).
    fn is_game(&self, pid: &str) -> bool {
        let Ok(pid) = pid.trim().parse::<f64>().map(|p| p as u32) else { return false };
        let Some(game) = self.shared.lock().game else { return false };
        if let Some((at, pids)) = &self.shared.lock().looked {
            if pids.contains(&pid) {
                return true;
            }
            if at.elapsed() < FRESH {
                return false;
            }
        }
        let pids = game.window_pids(&self.proc_root);
        let yes = pids.contains(&pid);
        let mut s = self.shared.lock();
        if s.game == Some(game) {
            s.looked = Some((Instant::now(), pids));
        }
        yes
    }

    /// Window `window` (KWin's id) of the game is held to its screen, sent back `tries` times.
    fn settling(&self, window: &str, tries: &str) {
        let tries = tries.trim().parse::<f64>().map_or(0, |t| t as u32);
        let mut s = self.shared.lock();
        if s.game.is_some() && kwin_id(window) && (s.settling.len() < 256 || s.settling.contains_key(window)) {
            s.settling.entry(window.to_string()).or_insert((Instant::now(), 0)).1 = tries;
        }
    }

    /// Window `window` (KWin's id) of the Steam client opened while a Steam game was starting.
    fn steam_window(&self, window: &str) {
        let mut s = self.shared.lock();
        let now = Instant::now();
        s.steam_windows.retain(|_, at| now.saturating_duration_since(*at) < STEAM_WINDOWS_FOR);
        if s.game.is_some() && kwin_id(window) && (s.steam_windows.len() < 256 || s.steam_windows.contains_key(window))
        {
            s.steam_windows.insert(window.to_string(), now);
        }
    }
}

/// The connection the answers are served on; dropping it stops them.
pub struct Feed {
    _conn: zbus::blocking::Connection,
}

impl Feed {
    /// Answer on the session bus under [`bus_name`] (None when that fails). Never in tests.
    pub fn start(shared: Handle) -> Option<Feed> {
        if cfg!(test) {
            return None;
        }
        let builder = zbus::blocking::connection::Builder::session().ok()?;
        Feed::start_on(builder, shared, "/proc".into(), &bus_name(std::process::id()))
            .inspect_err(|e| log::warn!("screens: no answers for KWin's script on D-Bus ({e})"))
            .ok()
    }

    /// On the bus `builder` connects to, with processes from `proc_root` (tests).
    pub(crate) fn start_on(
        builder: zbus::blocking::connection::Builder<'static>,
        shared: Handle,
        proc_root: PathBuf,
        name: &str,
    ) -> zbus::Result<Feed> {
        let conn = builder.name(name.to_string())?.serve_at(PATH, Answers { shared, proc_root })?.build()?;
        Ok(Feed { _conn: conn })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: GameId) -> Game {
        Game { id, steam_appid: None, in_browser: false }
    }

    #[test]
    fn a_cloud_games_browser_is_the_game() {
        use crate::procfs::fake::{self, P};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        const F: i32 = 4_500_000;
        let tag = format!("{}={}-7-1700000000000000000", crate::launch::track::TAG_VAR, F + 99);
        fake::boot(root, 1_700_000_000);
        // Lodestar starts the browser itself, straight or through Flatpak.
        fake::add(
            root,
            P::new(F + 1, 10, &["/usr/bin/google-chrome-stable", "--app=https://play.geforcenow.com"]).env(&[&tag]),
        );
        fake::add(
            root,
            P::new(F + 2, 11, &["/opt/google/chrome/chrome", "--type=renderer"]).parent(F + 1, F + 1, F + 1),
        );
        fake::add(root, P::new(F + 3, 12, &["/usr/bin/flatpak", "run", "com.microsoft.Edge"]).env(&[&tag]));
        fake::add(
            root,
            P::new(F + 4, 13, &["/app/extra/microsoft-edge", "--app=https://xbox.com/play"]).parent(
                F + 3,
                F + 3,
                F + 3,
            ),
        );
        let mut cloud = Game { in_browser: true, ..game(7) }.window_pids(root);
        cloud.sort();
        assert_eq!(cloud, (1..=4).map(|i| (F + i) as u32).collect::<Vec<_>>());
        // The same processes for a game that isn't a cloud game: browsers it opened, left out.
        assert_eq!(game(7).window_pids(root), vec![(F + 3) as u32]);
    }

    #[test]
    fn the_windows_held_are_kept_for_their_time_only() {
        let mut s = Shared::default();
        s.set_game(Some(game(7)));
        let t = Instant::now();
        s.settling.insert("{a}".into(), (t, 1));
        s.settling.insert("{b}".into(), (t + Duration::from_secs(4), 0));
        let at = t + Duration::from_secs(6);
        assert_eq!(s.settling(at), [("{a}".to_string(), 4000, 1), ("{b}".to_string(), 8000, 0)]);
        assert_eq!(s.settling(t + Duration::from_secs(12)), [("{b}".to_string(), 2000, 0)]);
        // Another game: nothing known.
        s.set_game(Some(game(8)));
        assert!(s.settling(t).is_empty() && s.known().is_empty());
    }

    #[test]
    fn only_kwins_window_ids_are_taken() {
        assert!(kwin_id("{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a11}"));
        for bad in ["", "{w-1}", "0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a11", "{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a1\u{2028}"]
        {
            assert!(!kwin_id(bad), "{bad:?}");
        }
        assert!(!kwin_id("{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a1é}"));
    }

    /// Steam's windows opened while a game was starting are kept when the game ends and another
    /// launch begins (a retry finds Steam's shader window still open), for ten minutes.
    #[test]
    fn steams_windows_outlast_the_launch_for_a_retry() {
        let mut s = Shared::default();
        s.set_game(Some(game(7)));
        let t = Instant::now();
        s.steam_windows.insert("{s}".into(), t);
        s.set_game(None);
        s.set_game(Some(game(7)));
        assert_eq!(s.steam_windows(t + Duration::from_secs(60)), ["{s}"]);
        assert!(s.steam_windows(t + STEAM_WINDOWS_FOR).is_empty());
    }

    #[test]
    fn the_script_gets_its_answers_over_d_bus() {
        use crate::procfs::fake::{self, P};
        let Some(bus) = crate::test_support::PrivateBus::start() else {
            eprintln!("dbus-daemon not available; skipping");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        const F: i32 = 4_300_000;
        let tag = format!("{}={}-7-1700000000000000000", crate::launch::track::TAG_VAR, F + 99);
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(F + 1, 10, &["/g/launcher"]).env(&[&tag]));
        fake::add(root, P::new(F + 2, 11, &["/g/game.exe"]).parent(F + 1, F + 1, F + 1));
        fake::add(root, P::new(F + 3, 12, &["/usr/bin/kate"]));
        // The launcher's login page in the player's browser.
        fake::add(root, P::new(F + 5, 14, &["/usr/lib/firefox/firefox"]).parent(F + 1, F + 1, F + 1));
        let shared = Handle::default();
        let builder = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap();
        let name = bus_name(4242);
        let _feed = Feed::start_on(builder, shared.clone(), root.to_path_buf(), &name).unwrap();
        let conn = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        let proxy = zbus::blocking::Proxy::new(&conn, name.as_str(), PATH, IFACE).unwrap();
        let is_game = |pid: &str| -> bool { proxy.call("IsGame", &(pid,)).unwrap() };
        // No game running: nothing is.
        assert!(!is_game(&(F + 1).to_string()));
        shared.lock().set_game(Some(game(7)));
        assert!(is_game(&(F + 2).to_string()), "a child of the tagged launcher");
        // As a script's number may come (a double): still the same process.
        assert!(is_game(&format!("{}.0", F + 1)));
        assert!(!is_game(&(F + 3).to_string()), "the player's own program");
        assert!(!is_game(&(F + 5).to_string()), "a browser the game started");
        assert!(!is_game("not a pid"));
        // A process that starts later is found when asked about (the last lookup is too old).
        std::thread::sleep(FRESH * 2);
        fake::add(root, P::new(F + 4, 13, &["/g/helper.exe"]).parent(F + 2, F + 1, F + 1));
        assert!(is_game(&(F + 4).to_string()));
        assert_eq!(shared.lock().known().len(), 3, "{:?}", shared.lock().known());
        // The windows held to their screen.
        let () = proxy.call("Settling", &("{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a11}", "0")).unwrap();
        let () = proxy.call("Settling", &("{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a11}", "1")).unwrap();
        let held = shared.lock().settling(Instant::now());
        assert_eq!(held.len(), 1);
        assert_eq!((held[0].0.as_str(), held[0].2), ("{0b6e0f6c-3f7d-4f43-9c39-9c3a1d0e2a11}", 1));
        assert!(held[0].1 > 9000, "{held:?}");
        // Steam's windows opened while the game starts.
        let () = proxy.call("SteamWindow", &("{5f1c7a9e-0d2b-4e8a-b6f1-2c3d4e5f6a7b}",)).unwrap();
        let () = proxy.call("SteamWindow", &("",)).unwrap();
        // Only KWin's ids: anything else would be written into a later script.
        let () = proxy.call("SteamWindow", &("{\u{2028}x}",)).unwrap();
        let () = proxy.call("Settling", &("not an id", "0")).unwrap();
        assert_eq!(shared.lock().steam_windows(Instant::now()), ["{5f1c7a9e-0d2b-4e8a-b6f1-2c3d4e5f6a7b}"]);
        // Not without a game.
        shared.lock().set_game(None);
        let () = proxy.call("SteamWindow", &("{9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d}",)).unwrap();
        assert_eq!(shared.lock().steam_windows(Instant::now()), ["{5f1c7a9e-0d2b-4e8a-b6f1-2c3d4e5f6a7b}"]);
    }
}
