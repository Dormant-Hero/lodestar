//! Launcher hygiene: keep store clients out of sight while the game they started
//! runs, and close the clients Lodestar itself started once that game exits.
//!
//! One background thread, started with the first launch through a store client; it blocks on its
//! channel whenever nothing is scheduled (no polling loop while idle).
//!
//! * A launch through a Wine store client (Battle.net, EA app, Ubisoft Connect …) or a
//!   `heroic://` link is registered with its launch tag, prefix and game folder. Only launches
//!   tracked by the game's own folder take part: their `Started` means the game process was seen,
//!   so any login / update screen of the client is done by then.
//! * `Started`: the client's windows are minimised (winhide.rs) right away and again a few times
//!   over ~10 s (clients re-show their window). Client processes = the prefix's processes and
//!   the launch's tagged ones, minus the game (inside its folder, and its children) and Wine's own
//!   services; for Heroic, Heroic's processes.
//! * `Exited` (after a game that was seen running): a short while later, close what Lodestar
//!   started for this launch — the clients the store-client helper had to start for it
//!   (`client_launch::started_clients`, records whose `game_tag` is this launch's tag), through
//!   `client_launch::close_client` (polite, SIGTERM, SIGKILL). A client the user had open has no
//!   record and stays. Kept open too while a Windows program outside the client's folders runs in
//!   its prefix (the user started another game from it; EA / Ubisoft games need their client).
//!   Processes still carrying this launch's own tag outside the game (a client started without
//!   the helper) get SIGTERM, SIGKILL after a grace period. Heroic: closed (SIGTERM to its main
//!   process) when it wasn't running before the launch.
//! * A new launch through the same client while a close is pending (one game at a time switching
//!   between two Battle.net games) cancels the close; the client then belongs to the new launch
//!   and closes after that game instead.
//! * Heroic started for a launch without its window (`launch::heroic`): opened once when the game
//!   doesn't appear, Heroic ends, the player asks, or Lodestar quits before the game ran.
//! * Steam: its windows are minimised like a client's once the game itself runs, and while
//!   Steam gets the game ready (at each step Steam's logs name, see
//!   `launch::steam::logs`; Lodestar's Starting screen says the step and its progress). Those
//!   Steam opens meanwhile go only when they are known to be harmless (`launch::steam::windows`:
//!   "Launching…", its main window for the shaders, its updater's), the moment they open
//!   (`launch::steam::quiet`); the times here are for when that can't be. Windows that were open
//!   before the launch go once. All come to the front when Steam asks the player something (a
//!   licence agreement, which launch option, cloud saves out of sync), and when the player asks
//!   to see Steam (Starting screen's "Show Steam"); after the latter, or once the player opened
//!   Steam themself, nothing more of that launch is minimised. What was minimised comes back,
//!   behind the window in front, when the launch ends before its game ran or Lodestar quits
//!   before it did. Steam is closed only when the user asked for it, Lodestar started it
//!   (`launch/steam.rs` record) and it is idle after the game (cloud sync done, no setup step or
//!   shader work left, no update being installed), through `steam -shutdown` — never with a
//!   signal. After a launch whose game never started it stays; a Steam launch soon after takes it
//!   over and closes it after its game.

use super::heroic::{self, Watch};
use super::steam::installs::Installs;
use super::steam::quiet::{Back, Quiet};
use super::steam::windows::{Harmless, Kind as SteamKind};
use super::steam::{self as steam_ctl, IdleWatch, SteamPid, SteamStarted, SteamTiming, Updates};
use super::track::{self, TAG_VAR};
use super::winhide::SteamWindow;
use super::{Resolved, scope};
use crate::client_launch::StartedClient;
use crate::client_launch::procs::{dir_forms, image_under, same_prefix};
use crate::launch::SteamStep;
use crate::model::GameId;
use crate::procfs;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What the hygiene thread does (Settings → General → Launchers; off unless the app turns it on, so tests
/// and screenshot runs never touch anything).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HygieneConfig {
    /// Minimise store clients once their game runs.
    pub hide: bool,
    /// Close store clients Lodestar started once their game exits.
    pub close: bool,
    /// Minimise the Steam client's own windows while a Steam game starts and runs.
    pub hide_steam: bool,
    /// Close a Steam Lodestar started once its game ended and Steam is idle.
    pub close_steam: bool,
    /// Keep Steam running (Steam Input controller layouts): never closed, only minimised.
    pub keep_steam: bool,
}

impl HygieneConfig {
    pub fn from_settings(s: &crate::config::LaunchersConfig) -> HygieneConfig {
        HygieneConfig {
            hide: s.hide_launchers,
            close: s.close_launchers_after,
            hide_steam: s.hide_steam,
            close_steam: s.close_steam_after,
            keep_steam: s.keep_steam_for_controller,
        }
    }

    pub fn active(&self) -> bool {
        self.hide || self.close || self.hide_steam || self.closes_steam()
    }

    /// Steam may be closed after its game (when Lodestar started it).
    pub fn closes_steam(&self) -> bool {
        self.close_steam && !self.keep_steam
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    /// A Windows store client in a Wine prefix.
    Wine,
    /// Heroic (a `heroic://` link).
    Heroic,
    /// The Steam client (a Steam game): minimised; closed only when Lodestar started it and the
    /// user wants that.
    Steam,
}

#[derive(Clone, Debug)]
pub struct LaunchInfo {
    pub id: GameId,
    /// `TAG_VAR` value of this launch.
    pub tag: String,
    /// The game's install folder (tells the game's processes from the client's).
    pub folder: Option<PathBuf>,
    /// Wine prefix of the client.
    pub prefix: Option<PathBuf>,
    pub client: Client,
    /// Heroic was already running when the link was opened (then it stays open).
    pub heroic_was_running: bool,
    pub steam: Option<SteamLaunch>,
}

/// More about a `Client::Steam` launch.
#[derive(Clone, Debug)]
pub struct SteamLaunch {
    pub appid: u32,
    /// Steam's logs from before the launch on.
    pub logs: crate::launch::steam::logs::Tail,
    /// Set once the player opened Steam themself: its windows are left alone for this launch.
    pub opened: Arc<AtomicBool>,
}

/// Opens a launcher the player asked to see (returns at once).
pub type Opener = Arc<dyn Fn() + Send + Sync>;

pub enum Msg {
    Config(HygieneConfig),
    Launch(LaunchInfo),
    Started(GameId),
    Exited(GameId),
    /// What Steam does for a game that hasn't started yet (`LaunchEvent::Preparing`).
    SteamStep(GameId, Option<SteamStep>),
    /// The player asked to see Steam's windows while the game starts.
    /// With no window there, the second part opens Steam.
    ShowSteam(GameId, Opener),
    /// The link to Heroic is out. `quiet`: Heroic was started without its window, to be opened by
    /// `watch`; else it ran already.
    HeroicSent {
        id: GameId,
        watch: Option<Box<Watch>>,
        quiet: bool,
    },
    /// The player asked to see the window of a Heroic started without it.
    ShowHeroic(GameId),
    /// Lodestar quits: Steam's windows are left alone from now on, and those minimised for a game
    /// that hasn't started come back (Heroic's opens); then it answers.
    Leave(Sender<()>),
    /// Lodestar is about to quit (`--play`): do pending closes now, wait for them, then answer.
    Finish(Sender<()>),
}

/// What hygiene needs to know about one process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub start: u64,
    pub zombie: bool,
    pub cmdline: Vec<String>,
    pub exe: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    /// `WINEPREFIX` from its environment.
    pub prefix: Option<PathBuf>,
    /// `TAG_VAR` from its environment.
    pub tag: Option<String>,
    /// Heroic setting a game up, not the game (only told for processes with one of the above).
    pub heroic_setup: bool,
    /// Its pids in nested pid namespaces (Flatpak, pressure-vessel): `_NET_WM_PID` holds those.
    pub nspids: Vec<i32>,
}

/// The system as hygiene sees it (a fake one in tests).
pub trait Sys: Send + 'static {
    fn procs(&mut self) -> Vec<Proc>;
    /// Signal `pid` if it is still the process that started at `start`.
    fn signal(&mut self, pid: i32, start: u64, sig: i32);
    /// Minimise the windows of `pids` (real and pid-namespace pids): X11 first, then the
    /// compositor (native Wayland windows). Returns how many X11 windows were asked to.
    fn iconify(&mut self, pids: &[u32]) -> usize;
    /// Bring every normal window of `pids` to the front (un-minimised), the newest last: X11
    /// first, then the compositor. Returns how many X11 windows were asked to.
    fn show(&mut self, pids: &[u32]) -> usize;
    /// Run the command that opens Heroic's window (`launch::heroic`), after `wait`.
    fn open_heroic(&mut self, _open: &Resolved, _wait: Duration) {}
    /// Watch Steam's windows from now on, while it starts this game.
    fn watch_steam(&mut self, _launch: &SteamLaunch) -> Option<Box<dyn SteamWatch>> {
        None
    }
    /// The Steam client's normal windows.
    fn steam_windows(&mut self) -> Vec<SteamWindow> {
        vec![]
    }
    /// Minimise exactly these windows of Steam's.
    fn iconify_steam(&mut self, _windows: &[u32]) {}
    /// Un-minimise these, behind the window in front.
    fn restore_steam(&mut self, _windows: &[SteamWindow]) {}
    /// Clients the store-client helper started that still run (`client_launch` records).
    fn started_clients(&mut self) -> Vec<StartedClient>;
    /// Close one of them (in the background: it waits for the client to go).
    fn close_client(&mut self, c: StartedClient);
    /// Wait for the closes started by `close_client`.
    fn wait_closing(&mut self) {}
    /// The record of a Steam Lodestar started (`launch/steam.rs`).
    fn steam_record(&mut self) -> Option<SteamStarted>;
    fn save_steam_record(&mut self, r: &SteamStarted);
    fn remove_steam_record(&mut self);
    /// Steam's logs now: their sizes / change times, and the cloud log since the record's start.
    fn steam_logs(&mut self, r: &SteamStarted) -> (steam_ctl::LogSig, String);
    /// How much these processes have read from and written to disks so far, in bytes (0: not known).
    fn disk_use(&mut self, _pids: &[SteamPid]) -> u64 {
        0
    }
    /// `steam -shutdown` (Flatpak or not).
    fn steam_shutdown(&mut self, flatpak: bool);
}

/// Steam's harmless windows kept out of sight as they open, for one launch (`Quiet`).
pub trait SteamWatch: Send {
    /// The game runs.
    fn started(&self);
    /// The windows are followed (else the times here have to do).
    fn works(&self) -> bool;
    /// Stop, with `back` up again when it returns. False: not the main window from before
    /// ([`Back::All`]).
    fn stop(self: Box<Self>, back: Back) -> bool;
}

impl SteamWatch for Quiet {
    fn started(&self) {
        Quiet::started(self)
    }
    fn works(&self) -> bool {
        Quiet::works(self)
    }
    fn stop(self: Box<Self>, back: Back) -> bool {
        Quiet::stop(*self, back)
    }
}

/// The real system: /proc, kill(2), X11.
#[derive(Default)]
pub struct RealSys {
    closing: Vec<std::thread::JoinHandle<()>>,
}

impl Sys for RealSys {
    fn procs(&mut self) -> Vec<Proc> {
        read_procs(Path::new("/proc"))
    }

    fn signal(&mut self, pid: i32, start: u64, sig: i32) {
        let me = std::process::id() as i32;
        let same = procfs::is_same_live(Path::new("/proc"), pid, start);
        if same && pid > 1 && pid != me {
            // SAFETY: kill(2) on a pid checked just above.
            unsafe { libc::kill(pid, sig) };
        }
    }

    fn iconify(&mut self, pids: &[u32]) -> usize {
        let x11 = self.iconify_x11(pids);
        if x11 > 0 || cfg!(test) {
            return x11;
        }
        // Nothing on X11: the client may draw native Wayland windows (Heroic, winewayland).
        if let Some(route) = crate::launch::winhide_wayland::minimise(pids) {
            log::info!("asked the compositor ({route}) to minimise the windows of {pids:?}");
        }
        0
    }
    fn show(&mut self, pids: &[u32]) -> usize {
        show_windows(pids)
    }

    fn open_heroic(&mut self, open: &Resolved, wait: Duration) {
        // Unit tests never open the user's real Heroic.
        if cfg!(test) {
            return;
        }
        use std::os::unix::process::CommandExt as _;
        // `sh` does the waiting: Lodestar may be gone by then.
        let mut cmd = std::process::Command::new(if wait.is_zero() { open.program.as_str() } else { "sh" });
        if !wait.is_zero() {
            let secs = wait.as_secs() + 1;
            cmd.args(["-c", "sleep \"$0\"; exec \"$@\"", &secs.to_string(), &open.program]);
        }
        let null = std::process::Stdio::null;
        cmd.args(&open.args).envs(open.env.iter().map(|(k, v)| (k, v)));
        cmd.stdin(null()).stdout(null()).stderr(null()).process_group(0);
        // Started here, not on a thread of its own: Lodestar may be quitting.
        match scope::spawn(cmd, &scope::Scope::new(scope::Kind::Store, "Heroic")) {
            Ok(mut child) => {
                let _ = std::thread::Builder::new().name("open-heroic".into()).spawn(move || child.wait());
            }
            Err(e) => {
                log::warn!("couldn't open Heroic's window: {e:#}");
                crate::launch::detached::report(format!("Couldn't open Heroic: {e:#}"));
            }
        }
    }

    fn watch_steam(&mut self, l: &SteamLaunch) -> Option<Box<dyn SteamWatch>> {
        let q = Quiet::start(l.appid, l.logs.clone(), l.opened.clone())?;
        Some(Box::new(q))
    }

    fn steam_windows(&mut self) -> Vec<SteamWindow> {
        on_x11("looking at Steam's windows", || crate::launch::winhide::steam_windows(None)).unwrap_or_default()
    }

    fn iconify_steam(&mut self, windows: &[u32]) {
        on_x11("minimising Steam's windows", || crate::launch::winhide::iconify(None, windows));
    }

    fn restore_steam(&mut self, windows: &[SteamWindow]) {
        let titles: Vec<String> = windows.iter().map(|w| w.title.clone()).collect();
        if !cfg!(test) && !crate::launch::winhide_wayland::restore(&[], &titles) {
            let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
            on_x11("bringing Steam's windows back", || crate::launch::winhide::restore(None, &ids));
        }
    }

    fn started_clients(&mut self) -> Vec<StartedClient> {
        // Unit tests never look at (or close) the user's real clients.
        if cfg!(test) {
            return vec![];
        }
        crate::client_launch::started_clients(&crate::config::Paths::detect())
    }

    fn close_client(&mut self, c: StartedClient) {
        if cfg!(test) {
            return;
        }
        let r = std::thread::Builder::new().name("close-client".into()).spawn(move || {
            match crate::client_launch::close_client(&c) {
                Ok(rep) => log::info!(
                    "closed {} ({} processes, politely: {}, terminated {:?}, killed {:?})",
                    c.client,
                    rep.found,
                    rep.closed_politely,
                    rep.terminated,
                    rep.killed
                ),
                Err(e) => log::warn!("closing {}: {e:#}", c.client),
            }
        });
        match r {
            Ok(h) => self.closing.push(h),
            Err(e) => log::warn!("couldn't start a thread to close a store client: {e}"),
        }
        self.closing.retain(|h| !h.is_finished());
    }

    fn wait_closing(&mut self) {
        for h in self.closing.drain(..) {
            let _ = h.join();
        }
    }

    fn steam_record(&mut self) -> Option<SteamStarted> {
        // Unit tests never look at (or close) the user's real Steam.
        if cfg!(test) {
            return None;
        }
        steam_ctl::read_record(&Self::steam_record_path())
    }

    fn save_steam_record(&mut self, r: &SteamStarted) {
        if cfg!(test) {
            return;
        }
        if let Err(e) = steam_ctl::write_record(&Self::steam_record_path(), r) {
            log::warn!("couldn't update the Steam record: {e:#}");
        }
    }

    fn remove_steam_record(&mut self) {
        if !cfg!(test) {
            steam_ctl::remove_record(&Self::steam_record_path());
        }
    }

    fn steam_logs(&mut self, r: &SteamStarted) -> (steam_ctl::LogSig, String) {
        match &r.logs {
            Some(d) => (steam_ctl::LogSig::read(d), steam_ctl::cloud_text_since(d, r.cloud_offset)),
            None => Default::default(),
        }
    }

    fn disk_use(&mut self, pids: &[SteamPid]) -> u64 {
        pids.iter().filter_map(|p| procfs::disk_use(Path::new("/proc"), p.pid)).sum()
    }

    fn steam_shutdown(&mut self, flatpak: bool) {
        steam_ctl::shutdown(flatpak);
    }
}

impl RealSys {
    fn steam_record_path() -> PathBuf {
        steam_ctl::record_path(&crate::config::Paths::detect().cache_dir)
    }

    /// Minimise on `$DISPLAY`.
    fn iconify_x11(&mut self, pids: &[u32]) -> usize {
        // Unit tests never reach for the user's real desktop.
        if cfg!(test) {
            return 0;
        }
        // x11rb can panic on a malformed $DISPLAY; that must not end the hygiene thread.
        match std::panic::catch_unwind(|| crate::launch::winhide::iconify_windows_of(None, pids)) {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                log::info!("minimising store client windows: {e:#}");
                0
            }
            Err(_) => {
                log::warn!("minimising store client windows failed ($DISPLAY)");
                0
            }
        }
    }
}

/// `f` on `$DISPLAY`; never in unit tests (they never reach for the user's real desktop).
fn on_x11<T>(what: &str, f: impl FnOnce() -> anyhow::Result<T> + std::panic::UnwindSafe) -> Option<T> {
    if cfg!(test) {
        return None;
    }
    // x11rb can panic on a malformed $DISPLAY; that must not end the hygiene thread.
    match std::panic::catch_unwind(f) {
        Ok(Ok(v)) => Some(v),
        Ok(Err(e)) => {
            log::info!("{what}: {e:#}");
            None
        }
        Err(_) => None,
    }
}

/// Bring every normal window of `pids` to the front: X11 first, then the compositor. Never in
/// unit tests (they never reach for the user's real desktop).
fn show_windows(pids: &[u32]) -> usize {
    if cfg!(test) || pids.is_empty() {
        return 0;
    }
    // x11rb can panic on a malformed $DISPLAY; that must not end the calling thread.
    let x11 = match std::panic::catch_unwind(|| crate::launch::winhide::show_windows_of(None, pids)) {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            log::info!("showing a launcher's windows: {e:#}");
            0
        }
        Err(_) => 0,
    };
    if x11 == 0
        && let Some(route) = crate::launch::winhide_wayland::show_all(pids)
    {
        log::info!("asked the compositor ({route}) to show the windows of {pids:?}");
    }
    x11
}

/// The Steam client's windows to the front now, for a player who asked to see them (no launcher
/// hygiene running to do it); `open` it when there is none.
pub fn show_steam_now(open: &Opener) {
    let procs = read_procs(Path::new("/proc"));
    let clients: Vec<&Proc> = procs.iter().filter(|p| !p.zombie && is_steam_client_process(&p.cmdline)).collect();
    let pids = window_pids(&clients);
    let n = show_windows(&pids);
    log::info!("showing Steam's windows ({n} on X11, pids {pids:?})");
    if n == 0 {
        open();
    }
}

/// The pids windows of `procs` may carry: real ones and pid-namespace ones.
fn window_pids(procs: &[&Proc]) -> Vec<u32> {
    let mut pids: Vec<u32> = vec![];
    for p in procs {
        for x in std::iter::once(p.pid).chain(p.nspids.iter().copied()) {
            if x > 0 && !pids.contains(&(x as u32)) {
                pids.push(x as u32);
            }
        }
    }
    pids
}

/// When Steam's windows are minimised after each step Steam's logs name for a game that hasn't
/// started yet (its "Launching…" window, then the shader window …), for where they can't be
/// followed. Nothing before the first: Steam may still be starting or asking for a sign-in,
/// which its logs don't mark as a question.
const STEAM_HIDE_AT: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(6)];

/// When the client's windows are minimised after the game showed up (clients re-show them).
const HIDE_AT: [Duration; 5] =
    [Duration::ZERO, Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(7), Duration::from_secs(10)];
/// How long after the game exited its client is closed (a following launch through the same
/// client, e.g. one game at a time switching games, takes it over meanwhile).
const CLOSE_DELAY: Duration = Duration::from_secs(4);
/// SIGKILL for what of a client is still there this long after SIGTERM.
const KILL_AFTER: Duration = Duration::from_secs(8);
/// How long Steam's windows are followed after its game showed up ("Launching…" may still open).
const STEAM_WATCH_AFTER: Duration = Duration::from_secs(15);
/// A main window of Steam's that opens within this time of Steam asking the player something is
/// taken as opened for that.
const FOR_QUESTION: Duration = Duration::from_secs(1);
/// How long after Steam updated itself its updater's window is gone; one that isn't comes back.
const UPDATER_GONE: Duration = Duration::from_secs(2);

/// What was done about one of Steam's windows.
#[derive(Default)]
struct Asked {
    /// How often it was asked to be minimised.
    times: u8,
    /// Seen minimised after that.
    down: bool,
    /// Asked while Steam updated itself.
    updater: bool,
}

struct Launch {
    info: LaunchInfo,
    /// Launch tags whose processes belong to this launch's client (its own, plus ones taken over).
    tags: Vec<String>,
    /// Lodestar started Heroic for this launch (or one it took over).
    heroic_ours: bool,
    started: bool,
    /// Folders the client's own Windows programs run from (seen while the game ran).
    client_dirs: HashSet<String>,
    /// Steam, before the game runs: what it does for the game.
    steam_step: Option<SteamStep>,
    /// Steam: the player asked to see its windows, or opened them (none are minimised any more).
    steam_shown: bool,
    /// Steam: its windows that were open before the launch.
    steam_before: HashSet<u32>,
    /// Steam: its main windows there when it asked the player something, and those that go again
    /// after the answer: minimised here before it, or opened by Steam for the question (right
    /// after it). One that comes at another time is the player's.
    steam_at_question: HashSet<u32>,
    steam_for_question: HashSet<u32>,
    steam_asked: HashMap<u32, Asked>,
    steam_watch: Option<Box<dyn SteamWatch>>,
    /// A Heroic started without its window for this launch.
    heroic: Option<Box<Watch>>,
    /// What ran from the game's folder already when the link went out: not the game.
    heroic_before: HashSet<(i32, u64)>,
}

impl Launch {
    fn new(info: LaunchInfo) -> Launch {
        Launch {
            tags: vec![info.tag.clone()],
            heroic_ours: info.client == Client::Heroic && !info.heroic_was_running,
            started: false,
            client_dirs: HashSet::new(),
            steam_step: None,
            steam_shown: false,
            steam_before: HashSet::new(),
            steam_at_question: HashSet::new(),
            steam_for_question: HashSet::new(),
            steam_asked: HashMap::new(),
            steam_watch: None,
            heroic: None,
            heroic_before: HashSet::new(),
            info,
        }
    }

    /// Take over the client of `old` (it closes after this launch's game instead).
    fn take_over(&mut self, old: Launch) {
        for t in old.tags {
            if !self.tags.contains(&t) {
                self.tags.push(t);
            }
        }
        self.heroic_ours |= old.heroic_ours;
        self.client_dirs.extend(old.client_dirs);
    }

    fn shares_client(&self, o: &Launch) -> bool {
        self.info.client == o.info.client
            && match self.info.client {
                Client::Heroic | Client::Steam => true,
                Client::Wine => match (&self.info.prefix, &o.info.prefix) {
                    (Some(a), Some(b)) => same_prefix(a, b),
                    _ => false,
                },
            }
    }

    /// Processes in the game's folder.
    fn in_folder<'a>(&self, procs: &'a [Proc]) -> impl Iterator<Item = &'a Proc> {
        procs.iter().filter(|p| !p.zombie && in_game(p, self.info.folder.as_deref()))
    }

    /// The game of a Heroic launch runs (its `Started` comes by way of the UI, which may be a
    /// moment behind).
    fn heroic_game_runs(&self, procs: &[Proc]) -> bool {
        self.in_folder(procs).any(|p| !p.heroic_setup && !self.heroic_before.contains(&(p.pid, p.start)))
    }

    fn tagged(&self, p: &Proc) -> bool {
        p.tag.as_ref().is_some_and(|t| self.tags.contains(t))
    }
}

enum Job {
    Hide(GameId),
    /// Steam's windows to the front for a game that hasn't started yet; the player asked: Steam is
    /// opened when it has none.
    ShowSteam(GameId, Option<Opener>),
    /// Steam asked the player something: its main window may have come for that.
    AtQuestion(GameId),
    /// Steam updated itself: a window of its updater's that is still there comes back.
    UpdaterGone(GameId),
    /// Steam's windows aren't followed any more.
    StopWatch(GameId),
    /// A look at a Heroic started without its window.
    LookAtHeroic(GameId),
    /// Heroic's window was opened: to the front.
    HeroicToFront(GameId),
    Close(Launch),
    Kill(Vec<(i32, u64)>),
    /// Waiting for a Steam Lodestar started to be idle before `steam -shutdown`.
    SteamWait(Box<SteamWait>),
    /// A Steam launch whose game never started: a Steam launch until then takes over the Steam
    /// Lodestar started for it (`SteamTiming::retry`); when due, nothing happens (Steam stays).
    Parked(Launch),
}

struct SteamWait {
    launch: Launch,
    rec: SteamStarted,
    watch: IdleWatch,
    /// Steam's updates (None: its logs weren't found).
    installs: Option<Installs>,
    /// The apps whose updates were waited for (logged once each).
    waited_for: Vec<u32>,
}

impl Job {
    /// Has to do with the closed window of a Heroic started for `id`.
    fn about_heroic(&self, id: GameId) -> bool {
        matches!(self, Job::LookAtHeroic(h) | Job::HeroicToFront(h) if *h == id)
    }

    /// The launch whose client this job is about to close.
    fn closing(&self) -> Option<&Launch> {
        match self {
            Job::Close(l) | Job::Parked(l) => Some(l),
            Job::SteamWait(w) => Some(&w.launch),
            _ => None,
        }
    }

    fn into_closing(self) -> Option<Launch> {
        match self {
            Job::Close(l) | Job::Parked(l) => Some(l),
            Job::SteamWait(w) => Some(w.launch),
            _ => None,
        }
    }
}

pub struct Hygiene<S: Sys> {
    sys: S,
    cfg: HygieneConfig,
    launches: HashMap<GameId, Launch>,
    jobs: Vec<(Instant, Job)>,
    hide_at: Vec<Duration>,
    close_delay: Duration,
    kill_after: Duration,
    steam_timing: SteamTiming,
    /// The Heroic (pid, start) Lodestar started without its window and never opened it for.
    closed_heroic: Option<(i32, u64)>,
}

impl<S: Sys> Hygiene<S> {
    pub fn new(sys: S, cfg: HygieneConfig) -> Hygiene<S> {
        Hygiene {
            sys,
            cfg,
            launches: HashMap::new(),
            jobs: vec![],
            hide_at: HIDE_AT.to_vec(),
            close_delay: CLOSE_DELAY,
            kill_after: KILL_AFTER,
            steam_timing: SteamTiming::default(),
            closed_heroic: None,
        }
    }

    /// Other waits for Steam (tests).
    #[cfg(test)]
    pub fn with_steam_timing(mut self, t: SteamTiming) -> Self {
        self.steam_timing = t;
        self
    }

    /// Shorter waits (tests).
    #[cfg(test)]
    pub fn with_timing(mut self, hide_at: Vec<Duration>, close_delay: Duration, kill_after: Duration) -> Self {
        self.hide_at = hide_at;
        self.close_delay = close_delay;
        self.kill_after = kill_after;
        self
    }

    /// When the next scheduled job is due.
    pub fn next_due(&self) -> Option<Instant> {
        self.jobs.iter().map(|(t, _)| *t).min()
    }

    pub fn handle(&mut self, m: Msg, now: Instant) {
        match m {
            Msg::Config(c) => {
                if self.cfg.hide_steam && !c.hide_steam {
                    self.leave_steam();
                }
                self.cfg = c;
            }
            Msg::Launch(info) => {
                let mut l = Launch::new(info);
                if let Some(old) = self.launches.remove(&l.info.id) {
                    // The same launch again (Steam had closed): the player's wish to see Steam stays.
                    l.steam_shown = old.steam_shown && old.info.tag == l.info.tag;
                    l.take_over(old);
                }
                // A client about to be closed that this launch uses too stays open.
                let mut i = 0;
                while i < self.jobs.len() {
                    if self.jobs[i].1.closing().is_some_and(|old| old.shares_client(&l)) {
                        if let Some(old) = self.jobs.swap_remove(i).1.into_closing() {
                            log::info!("store client of game {} stays open for game {}", old.info.id, l.info.id);
                            l.take_over(old);
                        }
                    } else {
                        i += 1;
                    }
                }
                if l.info.steam.is_some() && l.steam_shown {
                    log::info!(
                        "Steam's windows are left alone for game {}: they were left up earlier in this launch",
                        l.info.id
                    );
                }
                if let Some(s) = l.info.steam.as_ref().filter(|_| self.cfg.hide_steam && !l.steam_shown) {
                    l.steam_before = self.sys.steam_windows().iter().map(|w| w.id).collect();
                    l.steam_watch = self.sys.watch_steam(s);
                }
                self.launches.insert(l.info.id, l);
            }
            Msg::SteamStep(id, step) => {
                let Some(l) = self.launches.get_mut(&id) else { return };
                if l.started || l.info.client != Client::Steam {
                    return;
                }
                // Only a new step: Steam's progress within one (its shader percentage every ten
                // seconds) changes nothing here, so a window the player brought up stays up.
                let same = match (l.steam_step, step) {
                    (Some(a), Some(b)) => a.same_step(b),
                    (a, b) => a.is_none() && b.is_none(),
                };
                let before = std::mem::replace(&mut l.steam_step, step);
                if same {
                    return;
                }
                if matches!(before, Some(SteamStep::Asks(_))) && !step.is_some_and(|s| s.needs_player()) {
                    // Up for Steam's question, now answered: treated as if open before.
                    l.steam_before.extend(l.steam_for_question.drain());
                    self.jobs.retain(|(_, j)| !matches!(j, Job::AtQuestion(q) if *q == id));
                }
                if matches!(step, Some(SteamStep::Asks(_))) {
                    l.steam_at_question = main_windows(&mut self.sys).collect();
                    let ours = l.steam_asked.iter().filter(|(w, a)| a.times > 0 && l.steam_at_question.contains(w));
                    l.steam_for_question.extend(ours.map(|(w, _)| *w));
                    self.jobs.push((now + FOR_QUESTION, Job::AtQuestion(id)));
                }
                if before == Some(SteamStep::Updating) {
                    self.jobs.push((now + UPDATER_GONE, Job::UpdaterGone(id)));
                }
                if step.is_some_and(|s| s.needs_player()) {
                    // Steam waits for the player in its window, or says there why it couldn't
                    // start the game: to the front.
                    self.jobs.retain(|(_, j)| !matches!(j, Job::Hide(h) if *h == id));
                    self.jobs.push((now, Job::ShowSteam(id, None)));
                } else if !l.steam_shown && step.is_some() {
                    // Steam may open or raise a window for the new step a moment later.
                    for d in std::iter::once(Duration::ZERO).chain(STEAM_HIDE_AT) {
                        self.jobs.push((now + d, Job::Hide(id)));
                    }
                }
            }
            Msg::ShowSteam(id, open) => {
                if let Some(l) = self.launches.get_mut(&id) {
                    l.steam_shown = true;
                    l.steam_asked.clear();
                    if let Some(w) = l.steam_watch.take() {
                        w.stop(Back::Nothing);
                    }
                    self.jobs.retain(|(_, j)| !matches!(j, Job::Hide(h) if *h == id));
                }
                self.jobs.push((now, Job::ShowSteam(id, Some(open))));
            }
            Msg::HeroicSent { id, mut watch, quiet } => {
                let procs = self.sys.procs();
                if !quiet {
                    // The Heroic that runs is one whose window Lodestar left closed: 2.22 shows it
                    // for this link, 3.0 doesn't. Followed like a new one; any other is as always.
                    let closed = |p: &Proc| is_heroic_main(&p.cmdline) && Some((p.pid, p.start)) == self.closed_heroic;
                    let waited = self.launches.values().any(|l| l.heroic.as_ref().is_some_and(|w| w.still_closed()));
                    watch = watch.filter(|_| waited || procs.iter().any(closed));
                    if let Some(w) = &watch {
                        w.may_be_open();
                    }
                }
                // This launch opens the window from now on.
                for w in self.launches.values_mut().filter_map(|l| l.heroic.as_mut()) {
                    w.leave();
                }
                if let Some(l) = self.launches.get_mut(&id).filter(|l| !l.started) {
                    l.heroic = watch;
                    l.heroic_before = l.in_folder(&procs).map(|p| (p.pid, p.start)).collect();
                    self.look_at_heroic(id, now);
                }
            }
            Msg::ShowHeroic(id) => {
                if let Some(w) = self.launches.get_mut(&id).and_then(|l| l.heroic.as_mut()) {
                    w.ask();
                    self.look_at_heroic(id, now);
                }
            }
            Msg::Started(id) => {
                let Some(l) = self.launches.get_mut(&id) else { return };
                if l.started {
                    return;
                }
                l.started = true;
                l.heroic = None;
                self.jobs.retain(|(_, j)| !j.about_heroic(id));
                let steam = l.info.client == Client::Steam;
                if let Some(w) = &l.steam_watch {
                    w.started();
                    self.jobs.push((now + STEAM_WATCH_AFTER, Job::StopWatch(id)));
                }
                for d in &self.hide_at {
                    self.jobs.push((now + *d, Job::Hide(id)));
                }
                if steam {
                    self.claim_steam(id);
                }
            }
            Msg::Leave(done) => {
                self.leave_steam();
                self.leave_heroic();
                let _ = done.send(());
            }
            Msg::Finish(done) => {
                self.finish();
                let _ = done.send(());
            }
            Msg::Exited(id) => {
                self.jobs.retain(|(_, j)| match j {
                    j if j.about_heroic(id) => false,
                    Job::Hide(h) | Job::AtQuestion(h) | Job::UpdaterGone(h) | Job::StopWatch(h) => *h != id,
                    _ => true,
                });
                let Some(mut l) = self.launches.remove(&id) else { return };
                leave_windows(&mut self.sys, &mut l);
                // A game that never showed up: the user may still be busy in the client (login,
                // update, a stopped wait), so it stays. A Steam Lodestar started for it is kept
                // for a retry, which closes it after its game (no cold start for each try).
                let close = if l.info.client == Client::Steam { self.cfg.closes_steam() } else { self.cfg.close };
                if l.started && close {
                    self.jobs.push((now + self.close_delay, Job::Close(l)));
                } else if close && l.info.client == Client::Steam {
                    if let Some(other) = self.launches.values_mut().find(|o| o.shares_client(&l)) {
                        // Another Steam game runs: Steam closes after it. Its processes are
                        // noted now if that game already started (a Flatpak Steam shows no tag).
                        other.take_over(l);
                        let (other, started) = (other.info.id, other.started);
                        if started {
                            self.claim_steam(other);
                        }
                    } else {
                        log::info!("game {id} never started: Steam stays open (a new launch uses it)");
                        self.jobs.push((now + self.steam_timing.retry, Job::Parked(l)));
                    }
                }
            }
        }
    }

    /// Before Lodestar quits: pending closes run now (no later launch can take the client over),
    /// their SIGKILL follow-ups when due, and the record closes are waited for.
    fn finish(&mut self) {
        let now = Instant::now();
        self.leave_steam();
        self.leave_heroic();
        self.jobs.retain(|(_, j)| !matches!(j, Job::Hide(_) | Job::ShowSteam(..) | Job::Parked(_)));
        for (t, j) in &mut self.jobs {
            if matches!(j, Job::Close(_)) {
                *t = now;
            }
        }
        self.run_due(now);
        while let Some(t) = self.next_due() {
            std::thread::sleep(t.saturating_duration_since(Instant::now()));
            self.run_due(Instant::now());
        }
        self.sys.wait_closing();
    }

    /// Run every job due at `now`.
    pub fn run_due(&mut self, now: Instant) {
        loop {
            let Some(i) = self.jobs.iter().position(|(t, _)| *t <= now) else { return };
            let (_, job) = self.jobs.swap_remove(i);
            match job {
                Job::Hide(id) => {
                    // Several due by now are one.
                    self.jobs.retain(|(t, j)| *t > now || !matches!(j, Job::Hide(h) if *h == id));
                    self.hide(id)
                }
                Job::ShowSteam(id, player) => self.show_steam(id, player.as_ref()),
                Job::AtQuestion(id) => {
                    if let Some(l) = self.launches.get_mut(&id) {
                        let new = main_windows(&mut self.sys).filter(|w| !l.steam_at_question.contains(w));
                        l.steam_for_question.extend(new);
                    }
                }
                Job::UpdaterGone(id) => self.updater_gone(id),
                Job::StopWatch(id) => {
                    if let Some(w) = self.launches.get_mut(&id).and_then(|l| l.steam_watch.take()) {
                        w.stop(Back::Nothing);
                    }
                }
                Job::LookAtHeroic(id) => self.look_at_heroic(id, now),
                Job::HeroicToFront(id) => self.heroic_to_front(id),
                Job::Close(l) => self.close(l, now),
                Job::SteamWait(w) => self.steam_wait(*w, now),
                Job::Parked(_) => {}
                Job::Kill(v) => {
                    let procs = self.sys.procs();
                    for p in procs.iter().filter(|p| !p.zombie && v.contains(&(p.pid, p.start))) {
                        log::info!("store client process {} ignored SIGTERM; killing it", p.pid);
                        self.sys.signal(p.pid, p.start, libc::SIGKILL);
                    }
                }
            }
        }
    }

    fn hide(&mut self, id: GameId) {
        let Some(l) = self.launches.get_mut(&id) else { return };
        if l.info.client == Client::Steam {
            return self.hide_steam(id);
        }
        let procs = self.sys.procs();
        let clients = client_procs(l, &procs);
        for p in &clients {
            if let Some(d) = exe_dir(&p.cmdline) {
                l.client_dirs.insert(d);
            }
        }
        if !self.cfg.hide || clients.is_empty() {
            return;
        }
        let pids = window_pids(&clients);
        let n = self.sys.iconify(&pids);
        if n > 0 {
            log::info!("minimised {n} store client window(s) for game {id}");
        } else {
            log::debug!("no store client windows to minimise for game {id} (pids {pids:?})");
        }
    }

    /// Minimise Steam's windows that may go now (see the module docs): those that were open before
    /// the launch, and the harmless ones the watch didn't get.
    fn hide_steam(&mut self, id: GameId) {
        let Some(l) = self.launches.get_mut(&id).filter(|_| self.cfg.hide_steam) else { return };
        let works = l.steam_watch.as_ref().is_some_and(|w| w.works());
        l.steam_shown |= l.info.steam.as_ref().is_some_and(|s| s.opened.load(Ordering::Relaxed));
        let harmless = Harmless::now(l.steam_step, l.started);
        if l.steam_shown || harmless.asks {
            return;
        }
        // Asked again for a window manager that is slow; with a working watch one that is still up
        // may be up again, by the player.
        let most = if works { 1 } else { 2 };
        let mut ask = vec![];
        for w in self.sys.steam_windows() {
            let a = l.steam_asked.entry(w.id).or_default();
            if w.minimised {
                a.down |= a.times > 0;
                continue;
            }
            if a.down && works {
                // The watch tells Steam's own doing from the player's.
                continue;
            }
            if a.down {
                // Minimised, and up again: the player opened it.
                l.steam_shown = true;
                if let Some(s) = &l.info.steam {
                    s.opened.store(true, Ordering::Relaxed);
                }
                return;
            }
            let may = if l.steam_before.contains(&w.id) {
                // Any other window may be a sign-in or a question; the game doesn't run without.
                w.kind != SteamKind::Other || l.started
            } else {
                // A working watch has seen it open: it is hidden already, or to be left up.
                harmless.hides(w.kind) && !works
            };
            if may && a.times < most {
                a.times += 1;
                a.updater = harmless.update;
                ask.push(w.id);
            }
        }
        if !ask.is_empty() {
            self.sys.iconify_steam(&ask);
            log::info!("minimised {} window(s) of Steam's for game {id}", ask.len());
        }
    }

    /// Steam no longer updates itself: its updater's window closed, or says something else now.
    fn updater_gone(&mut self, id: GameId) {
        let Some(l) = self.launches.get_mut(&id) else { return };
        let harmless = Harmless::now(l.steam_step, l.started);
        let asked = &mut l.steam_asked;
        let left = self.sys.steam_windows().into_iter().filter(|w| w.minimised && !harmless.hides(w.kind));
        let left: Vec<SteamWindow> = left.filter(|w| asked.get(&w.id).is_some_and(|a| a.updater)).collect();
        for w in &left {
            // Up again, and not by the player.
            asked.insert(w.id, Asked { times: 2, ..Default::default() });
        }
        if !left.is_empty() {
            self.sys.restore_steam(&left);
        }
    }

    /// Steam's windows are left alone from now on ([`leave_windows`]).
    fn leave_steam(&mut self) {
        for l in self.launches.values_mut() {
            leave_windows(&mut self.sys, l);
            l.steam_shown = true;
        }
    }

    /// Whether the window of a Heroic started without it is to be opened now; else the next look.
    fn look_at_heroic(&mut self, id: GameId, now: Instant) {
        self.jobs.retain(|(_, j)| !matches!(j, Job::LookAtHeroic(h) if *h == id));
        let Some(l) = self.launches.get_mut(&id) else { return };
        let procs = self.sys.procs();
        let game = l.heroic_game_runs(&procs);
        let sets_up = l.in_folder(&procs).any(|p| p.heroic_setup);
        let Some(w) = l.heroic.as_mut() else { return };
        if sets_up {
            w.at_work(now);
        }
        if w.still_closed() {
            self.closed_heroic =
                procs.iter().find(|p| !p.zombie && is_heroic_main(&p.cmdline)).map(|p| (p.pid, p.start));
        }
        if let Some(why) = w.look(&procs, game, now) {
            log::info!("opening Heroic's window for game {id}: {}", why.text());
            self.sys.open_heroic(&w.open, Duration::ZERO);
            w.opened(why);
            self.closed_heroic = None;
            self.jobs.extend(heroic::FRONT_AT.map(|d| (now + d, Job::HeroicToFront(id))));
        }
        if !w.idle() {
            self.jobs.push((now + heroic::LOOK_EVERY, Job::LookAtHeroic(id)));
        }
    }

    /// Heroic's window, just opened, to the front (unless the game came meanwhile).
    fn heroic_to_front(&mut self, id: GameId) {
        let Some(l) = self.launches.get(&id) else { return };
        let procs = self.sys.procs();
        if l.heroic_game_runs(&procs) {
            return;
        }
        let pids = window_pids(&client_procs(l, &procs));
        self.sys.show(&pids);
    }

    /// Lodestar quits: nobody is left to open the window later, so it opens for a game that hasn't
    /// appeared, now or as soon as Heroic is ready.
    fn leave_heroic(&mut self) {
        self.jobs.retain(|(_, j)| !matches!(j, Job::LookAtHeroic(_) | Job::HeroicToFront(_)));
        let now = Instant::now();
        for l in self.launches.values_mut() {
            let game = l.heroic_game_runs(&self.sys.procs());
            let Some(w) = l.heroic.as_mut().filter(|w| w.still_closed() || !w.idle()) else { continue };
            if !game {
                log::info!("opening Heroic's window for game {}: Lodestar quits", l.info.id);
                self.sys.open_heroic(&w.open, w.ready_in(now));
            }
            w.leave();
        }
    }

    /// Steam's windows to the front: the player asked, or Steam asks the player something
    /// (then only when Lodestar minimises Steam's windows at all).
    fn show_steam(&mut self, id: GameId, player: Option<&Opener>) {
        if player.is_none() && !self.cfg.hide_steam {
            return;
        }
        if let Some(l) = self.launches.get_mut(&id) {
            l.steam_asked.clear();
        }
        let procs = self.sys.procs();
        let clients: Vec<&Proc> = procs.iter().filter(|p| !p.zombie && is_steam_client_process(&p.cmdline)).collect();
        let pids = window_pids(&clients);
        let n = self.sys.show(&pids);
        log::info!("showed Steam's windows for game {id} ({n} on X11)");
        if let Some(open) = player.filter(|_| n == 0) {
            open();
        }
    }

    fn close(&mut self, l: Launch, now: Instant) {
        // Another game runs through the same client (several games at once): it stays for that one.
        if let Some(other) = self.launches.values_mut().find(|o| o.shares_client(&l)) {
            other.take_over(l);
            return;
        }
        let procs = self.sys.procs();
        match l.info.client {
            // Only a Steam Lodestar started for this launch (or one it took over) is closed, once idle.
            Client::Steam => {
                if !self.cfg.closes_steam() {
                    return;
                }
                match self.sys.steam_record() {
                    Some(rec) if rec.closing.is_none() && l.tags.contains(&rec.game_tag) => {
                        log::info!("game {} ended: closing Steam (Lodestar started it) once it is idle", l.info.id);
                        let installs = rec.logs.as_deref().map(Installs::new);
                        let watch = IdleWatch::new(now);
                        let wait = SteamWait { launch: l, rec, watch, installs, waited_for: vec![] };
                        self.jobs.push((now, Job::SteamWait(Box::new(wait))));
                    }
                    _ => log::info!("Steam stays open after game {}: Lodestar didn't start it", l.info.id),
                }
            }
            Client::Heroic => {
                if !l.heroic_ours {
                    return;
                }
                for p in procs.iter().filter(|p| !p.zombie && is_heroic_main(&p.cmdline)) {
                    log::info!("closing Heroic (pid {}): Lodestar started it for game {}", p.pid, l.info.id);
                    crate::launch::heroic::closes((p.pid, p.start));
                    self.sys.signal(p.pid, p.start, libc::SIGTERM);
                }
            }
            Client::Wine => {
                let mut kept = false;
                for c in self.sys.started_clients() {
                    if !c.game_tag.as_ref().is_some_and(|t| l.tags.contains(t)) {
                        continue;
                    }
                    match client_in_use(&l, &c, &procs) {
                        Some(why) => {
                            log::info!("{} stays open after game {}: {why}", c.client, l.info.id);
                            kept = true;
                        }
                        None => {
                            log::info!("closing {}: Lodestar started it for game {}", c.client, l.info.id);
                            self.sys.close_client(c);
                        }
                    }
                }
                if kept {
                    return;
                }
                match leftovers(&l, &procs) {
                    Ok(v) if v.is_empty() => {}
                    Ok(v) => {
                        log::info!("ending what is left of game {}'s launch ({} processes)", l.info.id, v.len());
                        for (pid, start) in &v {
                            self.sys.signal(*pid, *start, libc::SIGTERM);
                        }
                        self.jobs.push((now + self.kill_after, Job::Kill(v)));
                    }
                    Err(why) => log::info!("store client of game {} stays open: {why}", l.info.id),
                }
            }
        }
    }
}

impl<S: Sys> Hygiene<S> {
    /// The game of a Steam launch runs: if Lodestar started that Steam, note its main processes in
    /// the record (the Steam that runs now is that one).
    fn claim_steam(&mut self, id: GameId) {
        let Some(l) = self.launches.get(&id) else { return };
        let Some(mut rec) = self.sys.steam_record() else { return };
        if !l.tags.contains(&rec.game_tag) || !rec.pids.is_empty() {
            return;
        }
        let pids = steam_ctl::claim_pids(&rec, &self.sys.procs());
        if !pids.is_empty() {
            rec.pids = pids;
            self.sys.save_steam_record(&rec);
        }
    }

    /// One look at Steam after its game: still ours, nothing else using it, idle → `steam -shutdown`.
    fn steam_wait(&mut self, mut w: SteamWait, now: Instant) {
        if !self.cfg.closes_steam() {
            log::info!("Steam stays open: closing it was turned off");
            return;
        }
        // Another Steam game Lodestar follows: it belongs to that one now.
        if let Some(other) = self.launches.values_mut().find(|o| o.shares_client(&w.launch)) {
            other.take_over(w.launch);
            return;
        }
        let procs = self.sys.procs();
        if !steam_ctl::is_ours(&w.rec, &procs) {
            log::info!("Steam stays as it is: the Steam Lodestar started is gone");
            self.sys.remove_steam_record();
            return;
        }
        if let Some(app) = steam_ctl::other_game(&procs) {
            log::info!("Steam stays open: another Steam game runs (AppId {app})");
            return;
        }
        // A game's setup step or shaders (Steam working through its queue): not idle.
        if steam_ctl::busy(&procs) {
            w.watch.busy(now);
        }
        let (sig, cloud) = self.sys.steam_logs(&w.rec);
        let pending = steam_ctl::cloud_pending(&cloud);
        let installs = w.installs.as_mut().map(|i| i.look()).unwrap_or_default();
        let updates = if !installs.is_empty() {
            Updates::Installs(self.sys.disk_use(&steam_ctl::clients(&procs)))
        } else if w.installs.as_ref().is_some_and(|i| i.prepares()) {
            Updates::Next
        } else {
            Updates::Quiet
        };
        for app in &installs {
            if !w.waited_for.contains(app) {
                log::info!("Steam stays open for now: it installs an update (AppId {app})");
                w.waited_for.push(*app);
            }
        }
        match w.watch.poll(now, &self.steam_timing, sig, &pending, updates) {
            steam_ctl::Idle::Wait => self.jobs.push((now + self.steam_timing.poll, Job::SteamWait(Box::new(w)))),
            v => {
                if v == steam_ctl::Idle::TimedOut {
                    log::info!(
                        "Steam still busy after the game (cloud sync of {pending:?}, installing {installs:?}?); asking it to quit anyway"
                    );
                } else {
                    log::info!("Steam is idle after game {}: asking it to quit", w.launch.info.id);
                }
                // First: a Play from now on must know that this Steam doesn't take it any more.
                self.sys.save_steam_record(&w.rec.asked_to_quit(steam_ctl::clients(&procs)));
                self.sys.steam_shutdown(w.rec.flatpak);
            }
        }
    }
}

/// Steam's main windows there now.
fn main_windows<S: Sys>(sys: &mut S) -> impl Iterator<Item = u32> + use<S> {
    sys.steam_windows().into_iter().filter(|w| w.kind == SteamKind::Main).map(|w| w.id)
}

/// Stop following Steam's windows for `l`. When its game never ran, those minimised for it come
/// back, behind the window in front.
fn leave_windows<S: Sys>(sys: &mut S, l: &mut Launch) {
    let ours: Vec<u32> = l.steam_asked.drain().filter(|(_, a)| a.times > 0).map(|(w, _)| w).collect();
    let mut left: Vec<SteamWindow> = vec![];
    if !l.started && !ours.is_empty() {
        left = sys.steam_windows();
        left.retain(|w| w.minimised && ours.contains(&w.id));
        log::info!("game {} didn't start: {} window(s) of Steam's back up", l.info.id, left.len());
    }
    let back = match (l.started, ours.is_empty()) {
        (true, _) => Back::Nothing,
        (false, true) => Back::Own,
        (false, false) => Back::All,
    };
    let done = l.steam_watch.take().is_some_and(|w| w.stop(back));
    if !done && !left.is_empty() {
        sys.restore_steam(&left);
    }
}

/// The client's processes for a launch: Wine — in its prefix or carrying its tags, minus the game
/// (inside its folder, and everything it started) and Wine's own services; Heroic — Heroic's.
fn client_procs<'a>(l: &Launch, procs: &'a [Proc]) -> Vec<&'a Proc> {
    let live = procs.iter().filter(|p| !p.zombie);
    match l.info.client {
        Client::Heroic => live.filter(|p| is_heroic_process(&p.cmdline)).collect(),
        Client::Steam => live.filter(|p| is_steam_client_process(&p.cmdline)).collect(),
        Client::Wine => {
            let game: HashSet<i32> = descendants_incl(procs, |p| in_game(p, l.info.folder.as_deref()));
            live.filter(|p| {
                let ours =
                    l.tagged(p) || matches!((&p.prefix, &l.info.prefix), (Some(a), Some(b)) if same_prefix(a, b));
                ours && !game.contains(&p.pid) && !p.cmdline.first().is_some_and(|a| is_wine_system(a))
            })
            .collect()
        }
    }
}

/// Why a client the helper started must stay open after the game: the game still runs, or a
/// Windows program from outside the client's folders runs in its prefix (another game started
/// from the client, which may need it). Wine's own services don't count.
fn client_in_use(l: &Launch, c: &StartedClient, procs: &[Proc]) -> Option<String> {
    let mut dirs: Vec<String> = c.client_dirs.iter().flat_map(|d| dir_forms(&c.prefix, d)).collect();
    dirs.extend(l.client_dirs.iter().cloned());
    for p in procs.iter().filter(|p| !p.zombie && p.prefix.as_deref().is_some_and(|x| same_prefix(x, &c.prefix))) {
        if in_game(p, l.info.folder.as_deref()) {
            return Some(format!("the game still runs (pid {})", p.pid));
        }
        let Some(img) = image(&p.cmdline) else { continue };
        if img.ends_with(".exe") && !is_wine_system(&img) && !image_under(&img, &dirs) {
            return Some(format!("{img} runs in its prefix"));
        }
    }
    None
}

/// What to close for a Wine client after its game: this launch's tagged processes (but not Wine's
/// own services and wineserver, which end by themselves once the client is gone). Err when
/// something says the client is still in use.
fn leftovers(l: &Launch, procs: &[Proc]) -> Result<Vec<(i32, u64)>, String> {
    let me = std::process::id() as i32;
    let tagged: Vec<&Proc> = procs.iter().filter(|p| !p.zombie && p.pid != me && l.tagged(p)).collect();
    if let Some(p) = tagged.iter().find(|p| in_game(p, l.info.folder.as_deref())) {
        return Err(format!("the game still runs (pid {})", p.pid));
    }
    let mut out = vec![];
    for p in tagged {
        let argv0 = p.cmdline.first().map(String::as_str).unwrap_or("");
        if is_wine_system(argv0) {
            continue;
        }
        if let Some(img) = image(&p.cmdline).filter(|i| i.ends_with(".exe"))
            && !image_under(&img, &l.client_dirs.iter().cloned().collect::<Vec<_>>())
        {
            return Err(format!("{img} runs from it (another game?)"));
        }
        out.push((p.pid, p.start));
    }
    Ok(out)
}

/// Pids of processes matching `root` and all their descendants.
fn descendants_incl(procs: &[Proc], root: impl Fn(&Proc) -> bool) -> HashSet<i32> {
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p.pid);
    }
    let mut out = HashSet::new();
    let mut stack: Vec<i32> = procs.iter().filter(|p| root(p)).map(|p| p.pid).collect();
    while let Some(pid) = stack.pop() {
        if out.insert(pid)
            && let Some(c) = children.get(&pid)
        {
            stack.extend(c.iter().copied());
        }
    }
    out
}

/// The process runs from the game's folder (executable, working directory or program path; Wine
/// `C:\…` paths through its prefix's `drive_c`).
fn in_game(p: &Proc, folder: Option<&Path>) -> bool {
    let Some(dir) = folder else { return false };
    let inside = |x: &Path| track::is_inside(x, dir) || lower(x).starts_with(&lower(dir));
    if p.exe.as_deref().is_some_and(inside) || p.cwd.as_deref().is_some_and(inside) {
        return true;
    }
    let Some(a0) = p.cmdline.first() else { return false };
    if let Some(u) = track::unix_path_of(a0) {
        return inside(&u);
    }
    // `C:\Program Files\Game\game.exe` → `<prefix>/drive_c/Program Files/Game/game.exe`.
    if let (Some(rest), Some(pfx)) = (a0.strip_prefix("C:").or_else(|| a0.strip_prefix("c:")), &p.prefix) {
        let pfx = if pfx.join("drive_c").is_dir() || !pfx.join("pfx").is_dir() { pfx.clone() } else { pfx.join("pfx") };
        let u = pfx.join("drive_c").join(rest.replace('\\', "/").trim_start_matches('/'));
        return inside(&u);
    }
    false
}

fn lower(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase();
    let s = s.trim_end_matches('/');
    format!("{s}/")
}

/// The program a process runs, normalised (`c:/program files/x/x.exe`; after a Wine loader).
fn image(cmdline: &[String]) -> Option<String> {
    crate::client_launch::procs::Proc { cmdline: cmdline.to_vec(), ..Default::default() }.image()
}

/// The folder of a Windows program (normalised, no trailing `/`); None for anything that isn't a
/// `.exe` (umu / pressure-vessel / Lodestar's own helper) or a bare `game.exe`.
fn exe_dir(cmdline: &[String]) -> Option<String> {
    let img = image(cmdline).filter(|i| i.ends_with(".exe"))?;
    let (dir, _) = img.rsplit_once('/')?;
    (!dir.is_empty()).then(|| dir.to_string())
}

fn base_name(argv0: &str) -> String {
    argv0.rsplit(['/', '\\']).next().unwrap_or(argv0).to_lowercase()
}

/// Wine's (and Proton's) own processes: never minimised or signalled.
pub(crate) fn is_wine_system(argv0: &str) -> bool {
    matches!(
        base_name(argv0).as_str(),
        "wineserver"
            | "wine"
            | "wine64"
            | "wine-preloader"
            | "wine64-preloader"
            | "explorer.exe"
            | "services.exe"
            | "winedevice.exe"
            | "plugplay.exe"
            | "svchost.exe"
            | "rpcss.exe"
            | "conhost.exe"
            | "start.exe"
            | "winedbg.exe"
            | "tabtip.exe"
            | "rundll32.exe"
            | "wineboot.exe"
            | "winemenubuilder.exe"
            | "xalia.exe"
            | "steam.exe"
    )
}

/// `/opt/Heroic/heroic`, `/app/bin/heroic/heroic` (Flatpak), `/tmp/.mount_Heroic…/heroic`; a package
/// that uses the system's Electron (Arch): `/usr/lib/electron43/electron
/// /usr/lib/heroic-games-launcher/app.asar`, its page's process with `--app-path=` before that.
pub(crate) fn is_heroic_process(cmdline: &[String]) -> bool {
    let cmdline = &helper_words(cmdline)[..];
    let Some(name) = cmdline.first().map(|a| base_name(a)) else { return false };
    let its_app = |a: &String| {
        let a = a.strip_prefix("--app-path=").unwrap_or(a).to_lowercase();
        a.strip_suffix("/app.asar").is_some_and(|dir| base_name(dir).contains("heroic"))
    };
    matches!(name.as_str(), "heroic" | "heroic.bin")
        || (name.starts_with("electron") && cmdline[1..].iter().any(its_app))
}

/// The Steam client's own processes (whose windows are Steam's library, popups, "launching…"):
/// `…/ubuntu12_32/steam` and `steamwebhelper` (native or Flatpak). Never the game: games run
/// through `reaper` / Proton, which have other names.
pub(crate) fn is_steam_client_process(cmdline: &[String]) -> bool {
    steam_ctl::is_steam_main(cmdline) || cmdline.first().is_some_and(|a| base_name(a) == "steamwebhelper")
}

/// Heroic's main (Electron browser) process: not one of its `--type=…` helpers.
pub fn is_heroic_main(cmdline: &[String]) -> bool {
    is_heroic_process(cmdline) && !helper_words(cmdline).iter().any(|a| a.starts_with("--type="))
}

/// The words of a command line. Electron writes a helper's (`--type=…`) as a single one, with
/// spaces between its parts; and Heroic's own one too, once a link started it
/// (`/app/bin/heroic/heroic heroic://launch?…`).
pub(crate) fn helper_words(cmdline: &[String]) -> Cow<'_, [String]> {
    let [one] = cmdline else { return cmdline.into() };
    // The program's own path may have spaces.
    let program_ends = |i: usize| {
        let rest = one[i + 1..].trim_start();
        let link = rest.get(..9).is_some_and(|r| r.eq_ignore_ascii_case("heroic://"));
        match base_name(&one[..i]).as_str() {
            "heroic" | "heroic.bin" => link || rest.starts_with("--"),
            name => name.starts_with("electron") && (link || rest.starts_with("--") || rest.starts_with('/')),
        }
    };
    let end = if one.contains(" --type=") {
        one.find(" --")
    } else {
        one.match_indices(' ').map(|(i, _)| i).find(|&i| program_ends(i))
    };
    match end {
        Some(i) => {
            let rest = one[i..].split(' ').filter(|w| !w.is_empty());
            std::iter::once(&one[..i]).chain(rest).map(str::to_string).collect::<Vec<_>>().into()
        }
        None => cmdline.into(),
    }
}

/// Heroic runs now (checked when a `heroic://` link is opened).
pub fn heroic_running(procs: &[track::ProcInfo]) -> bool {
    procs.iter().any(|p| !p.zombie && p.cmdline.as_deref().is_some_and(is_heroic_main))
}

/// Processes under `root` (a /proc), with environment facts for those readable (ours); the
/// executable / working directory / pid namespaces only where hygiene can need them.
pub fn read_procs(root: &Path) -> Vec<Proc> {
    let mut out = vec![];
    for p in track::read_procs_in(root, true) {
        let dir = root.join(p.pid.to_string());
        let mut q = Proc {
            pid: p.pid,
            ppid: p.ppid,
            start: p.start,
            zombie: p.zombie,
            cmdline: p.cmdline.unwrap_or_default(),
            ..Default::default()
        };
        if let Some(env) = procfs::read_environ(root, p.pid) {
            for (k, v) in procfs::env_entries(&env) {
                if k == b"WINEPREFIX" {
                    q.prefix = Some(PathBuf::from(String::from_utf8_lossy(v).into_owned()));
                } else if k == TAG_VAR.as_bytes() {
                    q.tag = Some(String::from_utf8_lossy(v).into_owned());
                }
            }
            q.heroic_setup = (q.prefix.is_some() || q.tag.is_some()) && heroic::is_setup_step(Some(&env), &q.cmdline);
        }
        if q.prefix.is_some() || q.tag.is_some() || is_heroic_process(&q.cmdline) {
            q.exe = std::fs::read_link(dir.join("exe")).ok();
            q.cwd = std::fs::read_link(dir.join("cwd")).ok();
            if let Ok(st) = std::fs::read_to_string(dir.join("status"))
                && let Some(l) = st.lines().find(|l| l.starts_with("NSpid:"))
            {
                q.nspids = l.split_whitespace().skip(2).filter_map(|x| x.parse().ok()).collect();
            }
        }
        out.push(q);
    }
    out
}

/// Start the hygiene thread; it ends when the sender is dropped.
pub fn spawn(cfg: HygieneConfig) -> Sender<Msg> {
    spawn_with(Hygiene::new(RealSys::default(), cfg))
}

pub fn spawn_with<S: Sys>(h: Hygiene<S>) -> Sender<Msg> {
    let (tx, rx) = unbounded();
    let r = std::thread::Builder::new().name("launch-hygiene".into()).spawn(move || run(h, rx));
    if let Err(e) = r {
        log::warn!("couldn't start the launcher hygiene thread: {e}");
    }
    tx
}

fn run<S: Sys>(mut h: Hygiene<S>, rx: Receiver<Msg>) {
    loop {
        let msg = match h.next_due() {
            // Nothing scheduled: sleep until the next message.
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
            Some(t) => match rx.recv_timeout(t.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        if let Some(m) = msg {
            h.handle(m, Instant::now());
        }
        h.run_due(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::SteamAsk;
    use std::sync::Mutex;

    #[derive(Default)]
    struct World {
        procs: Vec<Proc>,
        signals: Vec<(i32, i32)>,
        iconified: Vec<Vec<u32>>,
        shown: Vec<Vec<u32>>,
        /// What Heroic's window was opened with.
        opened_heroic: Vec<String>,
        /// How long the last of them waits.
        opened_after: Duration,
        records: Vec<StartedClient>,
        /// Records closed (by their client tag).
        closed: Vec<String>,
        /// Steam's windows, those asked to be minimised and brought back.
        steam: Vec<SteamWindow>,
        steam_asked: Vec<Vec<u32>>,
        restored: Vec<Vec<u32>>,
        /// The watch over them: how many started, and what it says.
        watched: usize,
        watch_runs: bool,
        watch_works: bool,
        opened: Option<Arc<AtomicBool>>,
        /// What it was to bring back, and whether it did so itself.
        watch_back: Back,
        watch_does: bool,
    }

    impl SteamWatch for Fake {
        fn started(&self) {}
        fn works(&self) -> bool {
            self.0.lock().unwrap().watch_works
        }
        fn stop(self: Box<Self>, back: Back) -> bool {
            let mut w = self.0.lock().unwrap();
            w.watch_runs = false;
            w.watch_back = back;
            w.watch_does
        }
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<World>>);

    impl Sys for Fake {
        fn procs(&mut self) -> Vec<Proc> {
            self.0.lock().unwrap().procs.clone()
        }
        fn signal(&mut self, pid: i32, start: u64, sig: i32) {
            let mut w = self.0.lock().unwrap();
            if w.procs.iter().any(|p| p.pid == pid && p.start == start) {
                w.signals.push((pid, sig));
            }
        }
        fn iconify(&mut self, pids: &[u32]) -> usize {
            let mut v = pids.to_vec();
            v.sort();
            self.0.lock().unwrap().iconified.push(v);
            1
        }
        fn show(&mut self, pids: &[u32]) -> usize {
            let mut v = pids.to_vec();
            v.sort();
            let n = v.len().min(1);
            self.0.lock().unwrap().shown.push(v);
            n
        }
        fn open_heroic(&mut self, open: &Resolved, wait: Duration) {
            let mut w = self.0.lock().unwrap();
            w.opened_heroic.push(open.args.join(" "));
            w.opened_after = wait;
        }
        fn watch_steam(&mut self, l: &SteamLaunch) -> Option<Box<dyn SteamWatch>> {
            assert_eq!(l.appid, 570);
            let mut w = self.0.lock().unwrap();
            w.watched += 1;
            w.watch_runs = true;
            w.opened = Some(l.opened.clone());
            Some(Box::new(self.clone()))
        }
        fn steam_windows(&mut self) -> Vec<SteamWindow> {
            self.0.lock().unwrap().steam.clone()
        }
        fn iconify_steam(&mut self, windows: &[u32]) {
            self.0.lock().unwrap().steam_asked.push(windows.to_vec());
        }
        fn restore_steam(&mut self, windows: &[SteamWindow]) {
            self.0.lock().unwrap().restored.push(windows.iter().map(|w| w.id).collect());
        }
        fn started_clients(&mut self) -> Vec<StartedClient> {
            self.0.lock().unwrap().records.clone()
        }
        fn close_client(&mut self, c: StartedClient) {
            let mut w = self.0.lock().unwrap();
            w.closed.push(c.tag.clone());
            w.records.retain(|r| r.tag != c.tag);
        }
        fn steam_record(&mut self) -> Option<SteamStarted> {
            None
        }
        fn save_steam_record(&mut self, _: &SteamStarted) {}
        fn remove_steam_record(&mut self) {}
        fn steam_logs(&mut self, _: &SteamStarted) -> (steam_ctl::LogSig, String) {
            Default::default()
        }
        fn steam_shutdown(&mut self, _: bool) {
            panic!("no Steam record: never shut down");
        }
    }

    fn cmd(s: &str) -> Vec<String> {
        s.split('|').map(str::to_string).collect()
    }

    fn proc_(pid: i32, ppid: i32, cmdline: &str) -> Proc {
        Proc { pid, ppid, start: pid as u64 * 10, cmdline: cmd(cmdline), ..Default::default() }
    }

    fn wine(pid: i32, ppid: i32, cmdline: &str, prefix: &str, tag: Option<&str>) -> Proc {
        Proc { prefix: Some(prefix.into()), tag: tag.map(str::to_string), ..proc_(pid, ppid, cmdline) }
    }

    fn info(id: GameId, client: Client, tag: &str, prefix: Option<&str>, heroic_was_running: bool) -> LaunchInfo {
        LaunchInfo {
            id,
            tag: tag.into(),
            folder: Some("/games/bnet/drive_c/Program Files (x86)/Overwatch".into()),
            prefix: prefix.map(PathBuf::from),
            client,
            heroic_was_running,
            steam: (client == Client::Steam).then(|| SteamLaunch {
                appid: 570,
                logs: Default::default(),
                opened: Default::default(),
            }),
        }
    }

    fn hygiene(w: &Fake) -> Hygiene<Fake> {
        let cfg = HygieneConfig { hide: true, close: true, hide_steam: true, ..Default::default() };
        Hygiene::new(w.clone(), cfg).with_timing(
            vec![Duration::ZERO, Duration::from_secs(5)],
            Duration::from_secs(2),
            Duration::from_secs(3),
        )
    }

    const PFX: &str = "/games/bnet";
    const BNET: &str = "C:\\Program Files (x86)\\Battle.net\\Battle.net.exe";

    /// Battle.net started by the launch (tagged) with its helper and wineserver, the game run by it.
    fn bnet_world(tag: &str) -> Vec<Proc> {
        let mut game = wine(40, 10, "C:\\Program Files (x86)\\Overwatch\\_retail_\\Overwatch.exe", PFX, Some(tag));
        game.cwd = Some(format!("{PFX}/drive_c/Program Files (x86)/Overwatch/_retail_").into());
        let mut ui = wine(10, 1, BNET, PFX, Some(tag));
        ui.nspids = vec![7];
        vec![
            ui,
            wine(11, 10, "C:\\Program Files (x86)\\Battle.net\\Battle.net Helper.exe|--type=renderer", PFX, Some(tag)),
            wine(12, 1, "/opt/proton/files/bin/wineserver", PFX, Some(tag)),
            wine(13, 1, "C:\\windows\\system32\\explorer.exe|/desktop", PFX, Some(tag)),
            game,
            wine(41, 40, "C:\\Program Files (x86)\\Overwatch\\crash.exe", PFX, Some(tag)),
            proc_(99, 1, "/usr/bin/konsole"),
        ]
    }

    #[test]
    fn hides_the_client_not_the_game_and_closes_what_it_started() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = bnet_world("t1");
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.run_due(t0);
        assert!(w.0.lock().unwrap().iconified.is_empty(), "nothing before the game runs");
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        // Battle.net and its helper (also by its namespace pid), not the game, its child, Wine's
        // own processes or anything else.
        assert_eq!(w.0.lock().unwrap().iconified, vec![vec![7, 10, 11]]);
        h.run_due(t0 + Duration::from_secs(5));
        assert_eq!(w.0.lock().unwrap().iconified.len(), 2, "re-checked later");
        // Game exits: the client closes a little later (not wineserver / explorer).
        w.0.lock().unwrap().procs.retain(|p| p.pid != 40 && p.pid != 41);
        let t1 = t0 + Duration::from_secs(60);
        h.handle(Msg::Exited(1), t1);
        h.run_due(t1);
        assert!(w.0.lock().unwrap().signals.is_empty());
        h.run_due(t1 + Duration::from_secs(2));
        assert_eq!(w.0.lock().unwrap().signals, vec![(10, libc::SIGTERM), (11, libc::SIGTERM)]);
        // The helper ignored it.
        w.0.lock().unwrap().procs.retain(|p| p.pid != 10);
        h.run_due(t1 + Duration::from_secs(5));
        assert_eq!(w.0.lock().unwrap().signals.last(), Some(&(11, libc::SIGKILL)));
        assert!(h.next_due().is_none(), "idle again");
    }

    #[test]
    fn a_client_the_user_had_open_stays_open() {
        let w = Fake::default();
        // Nothing carries the launch's tag: the client was running before.
        let mut procs = bnet_world("user");
        for p in &mut procs {
            if p.tag.is_some() {
                p.tag = None;
            }
        }
        w.0.lock().unwrap().procs = procs;
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some("/games/bnet/"), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        assert_eq!(w.0.lock().unwrap().iconified, vec![vec![7, 10, 11]], "still minimised (same prefix)");
        w.0.lock().unwrap().procs.retain(|p| p.pid != 40 && p.pid != 41);
        h.handle(Msg::Exited(1), t0);
        h.run_due(t0 + Duration::from_secs(30));
        assert!(w.0.lock().unwrap().signals.is_empty());
    }

    #[test]
    fn another_game_started_from_the_client_keeps_it_open() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = bnet_world("t1");
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0 + Duration::from_secs(10));
        {
            let mut w = w.0.lock().unwrap();
            w.procs.retain(|p| p.pid != 40 && p.pid != 41);
            // The user pressed Play on another game in Battle.net.
            w.procs.push(wine(50, 10, "C:\\Program Files (x86)\\Diablo IV\\Diablo IV.exe", PFX, Some("t1")));
        }
        h.handle(Msg::Exited(1), t0 + Duration::from_secs(20));
        h.run_due(t0 + Duration::from_secs(30));
        assert!(w.0.lock().unwrap().signals.is_empty());
    }

    #[test]
    fn nothing_is_closed_when_the_game_never_showed_up_or_closing_is_off() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = bnet_world("t1");
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Exited(1), t0);
        h.run_due(t0 + Duration::from_secs(30));
        let cfg = HygieneConfig { hide: false, close: false, hide_steam: false, ..Default::default() };
        h.handle(Msg::Config(cfg), t0);
        h.handle(Msg::Launch(info(2, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(2), t0);
        h.run_due(t0 + Duration::from_secs(1));
        h.handle(Msg::Exited(2), t0 + Duration::from_secs(1));
        h.run_due(t0 + Duration::from_secs(30));
        let w = w.0.lock().unwrap();
        assert!(w.signals.is_empty() && w.iconified.is_empty());
    }

    #[test]
    fn switching_to_a_game_of_the_same_client_keeps_it_open_until_that_one_ends() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = bnet_world("t1");
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        w.0.lock().unwrap().procs.retain(|p| p.pid != 40 && p.pid != 41);
        h.handle(Msg::Exited(1), t0);
        // The next game goes through the same Battle.net (its own launch, tag t2) before the close.
        h.handle(Msg::Launch(info(2, Client::Wine, "t2", Some("/games/bnet/pfx"), false)), t0 + Duration::from_secs(1));
        h.run_due(t0 + Duration::from_secs(10));
        assert!(w.0.lock().unwrap().signals.is_empty(), "closed under the next game");
        h.handle(Msg::Started(2), t0 + Duration::from_secs(10));
        h.run_due(t0 + Duration::from_secs(10));
        h.handle(Msg::Exited(2), t0 + Duration::from_secs(20));
        h.run_due(t0 + Duration::from_secs(25));
        // Now the client Lodestar started for the first game closes.
        assert_eq!(w.0.lock().unwrap().signals, vec![(10, libc::SIGTERM), (11, libc::SIGTERM)]);
    }

    fn record(client_tag: &str, game_tag: &str) -> StartedClient {
        StartedClient {
            kind: "battlenet".into(),
            client: "battlenet".into(),
            prefix: PFX.into(),
            exe: format!("{PFX}/drive_c/Program Files (x86)/Battle.net/Battle.net.exe").into(),
            client_dirs: vec![format!("{PFX}/drive_c/Program Files (x86)/Battle.net").into()],
            main: vec!["Battle.net.exe".into()],
            tag: client_tag.into(),
            game_tag: Some(game_tag.into()),
            ..Default::default()
        }
    }

    /// The helper started Battle.net for launch t1: the client has its own tag (not the game's).
    fn helper_world() -> Vec<Proc> {
        let mut v = bnet_world("t1");
        for p in &mut v {
            if p.pid != 40 && p.pid != 41 {
                p.tag = None;
            }
        }
        v
    }

    #[test]
    fn clients_the_helper_started_for_this_launch_are_closed_through_their_record() {
        let w = Fake::default();
        {
            let mut w = w.0.lock().unwrap();
            w.procs = helper_world();
            w.records = vec![record("c1", "t1"), record("c-other", "t9")];
        }
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        assert_eq!(w.0.lock().unwrap().iconified, vec![vec![7, 10, 11]], "found by its prefix");
        // While the game runs nothing is closed.
        h.run_due(t0 + Duration::from_secs(30));
        assert!(w.0.lock().unwrap().closed.is_empty());
        w.0.lock().unwrap().procs.retain(|p| p.pid != 40 && p.pid != 41);
        h.handle(Msg::Exited(1), t0 + Duration::from_secs(40));
        h.run_due(t0 + Duration::from_secs(45));
        let w = w.0.lock().unwrap();
        assert_eq!(w.closed, vec!["c1".to_string()], "only this launch's client");
        assert!(w.signals.is_empty(), "closing is the record's business");
    }

    #[test]
    fn a_recorded_client_stays_while_another_game_runs_in_its_prefix() {
        let w = Fake::default();
        {
            let mut w = w.0.lock().unwrap();
            w.procs = helper_world();
            w.records = vec![record("c1", "t1")];
        }
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0 + Duration::from_secs(10));
        {
            let mut w = w.0.lock().unwrap();
            w.procs.retain(|p| p.pid != 40 && p.pid != 41);
            w.procs.push(wine(60, 10, "C:\\Program Files (x86)\\Diablo IV\\Diablo IV.exe", PFX, None));
        }
        h.handle(Msg::Exited(1), t0 + Duration::from_secs(20));
        h.run_due(t0 + Duration::from_secs(30));
        let w = w.0.lock().unwrap();
        assert!(w.closed.is_empty() && w.signals.is_empty());
    }

    #[test]
    fn finish_closes_at_once() {
        let w = Fake::default();
        {
            let mut w = w.0.lock().unwrap();
            w.procs = helper_world();
            w.records = vec![record("c1", "t1")];
        }
        let cfg = HygieneConfig { hide: true, close: true, hide_steam: true, ..Default::default() };
        // Real waits: finish must not sit them out (the close delay is far longer than the test).
        let mut h = Hygiene::new(w.clone(), cfg).with_timing(
            vec![Duration::ZERO, Duration::from_secs(600)],
            Duration::from_secs(600),
            Duration::from_millis(50),
        );
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(1, Client::Wine, "t1", Some(PFX), false)), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        w.0.lock().unwrap().procs.retain(|p| p.pid != 40 && p.pid != 41);
        h.handle(Msg::Exited(1), t0);
        let (tx, rx) = unbounded();
        h.handle(Msg::Finish(tx), Instant::now());
        assert!(rx.try_recv().is_ok());
        assert!(t0.elapsed() < Duration::from_secs(5));
        assert_eq!(w.0.lock().unwrap().closed, vec!["c1".to_string()]);
        assert!(h.next_due().is_none());
    }

    fn heroic_world() -> Vec<Proc> {
        vec![
            proc_(20, 1, "/app/bin/heroic/heroic|--no-sandbox"),
            proc_(21, 20, "/app/bin/heroic/heroic --type=zygote --no-sandbox"),
            proc_(22, 20, "/app/bin/heroic/heroic --type=renderer --enable-crash-reporter=1 --lang=en"),
            proc_(30, 1, "/usr/bin/bwrap|--args|40|--|/app/bin/heroic-run"),
        ]
    }

    #[test]
    fn heroic_is_closed_only_when_lodestar_started_it() {
        // The second as the Flatpak's looks when a link started it.
        let mains =
            ["/app/bin/heroic/heroic|--no-sandbox", "/app/bin/heroic/heroic heroic://launch?appName=a&gui=false"];
        for (was_running, main) in [false, true].into_iter().flat_map(|r| mains.map(|m| (r, m))) {
            let w = Fake::default();
            w.0.lock().unwrap().procs = heroic_world();
            w.0.lock().unwrap().procs[0].cmdline = cmd(main);
            let mut h = hygiene(&w);
            let t0 = Instant::now();
            h.handle(Msg::Launch(info(3, Client::Heroic, "t3", None, was_running)), t0);
            h.handle(Msg::Started(3), t0);
            h.run_due(t0);
            assert_eq!(w.0.lock().unwrap().iconified, vec![vec![20, 21, 22]]);
            h.handle(Msg::Exited(3), t0);
            h.run_due(t0 + Duration::from_secs(10));
            let want = if was_running { vec![] } else { vec![(20, libc::SIGTERM)] };
            assert_eq!(w.0.lock().unwrap().signals, want, "{main}, was running: {was_running}");
        }
    }

    /// A Heroic launch whose link is out at `t0`, Heroic started without its window.
    fn quiet_heroic(w: &Fake, t0: Instant) -> (Hygiene<Fake>, heroic::Shared) {
        let mut h = hygiene(w);
        h.handle(Msg::Launch(info(3, Client::Heroic, "t3", None, false)), t0);
        let window = heroic::Shared::default();
        h.handle(sent(3, &window, true, t0), t0);
        window.set(heroic::Window::Closed);
        (h, window)
    }

    fn sent(id: GameId, window: &heroic::Shared, quiet: bool, t: Instant) -> Msg {
        let open = Resolved {
            program: "xdg-open".into(),
            args: vec!["heroic://ping".into()],
            env: vec![],
            cwd: None,
            kind: crate::launch::ResolvedKind::OpenUrl,
            display: String::new(),
            notes: vec![],
            options: vec![],
            steam_string: None,
            make_dirs: vec![],
        };
        Msg::HeroicSent { id, watch: Some(Box::new(Watch::new(open, window.clone(), t))), quiet }
    }

    /// Run what is due, second by second, from `from` to `to` after `t0`.
    fn seconds(h: &mut Hygiene<Fake>, t0: Instant, from: u64, to: u64) {
        for s in from..=to {
            h.run_due(t0 + Duration::from_secs(s));
        }
    }

    fn opened(w: &Fake) -> usize {
        w.0.lock().unwrap().opened_heroic.len()
    }

    fn overwatch(pid: i32) -> Proc {
        proc_(pid, 20, "/games/bnet/drive_c/Program Files (x86)/Overwatch/game")
    }

    #[test]
    fn a_closed_heroic_opens_once_when_the_game_does_not_come() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = heroic_world();
        let t0 = Instant::now();
        let (mut h, window) = quiet_heroic(&w, t0);
        seconds(&mut h, t0, 0, 39);
        assert_eq!((opened(&w), window.get()), (0, Some(heroic::Window::Closed)));
        seconds(&mut h, t0, 40, 120);
        assert_eq!(w.0.lock().unwrap().opened_heroic, ["heroic://ping"], "once");
        assert_eq!(window.get(), Some(heroic::Window::NeedsYou));
        assert_eq!(w.0.lock().unwrap().shown, [[20, 21, 22], [20, 21, 22]], "and to the front");
        assert!(h.next_due().is_none(), "nothing is looked at any more");
    }

    #[test]
    fn a_closed_heroic_stays_closed_when_the_game_comes_or_the_player_cancels() {
        for how in ["started", "seen", "cancelled"] {
            let w = Fake::default();
            w.0.lock().unwrap().procs = heroic_world();
            let t0 = Instant::now();
            let (mut h, _) = quiet_heroic(&w, t0);
            seconds(&mut h, t0, 0, 20);
            match how {
                "started" => h.handle(Msg::Started(3), t0 + Duration::from_secs(20)),
                "cancelled" => h.handle(Msg::Exited(3), t0 + Duration::from_secs(20)),
                // Its `Started` is held up (Lodestar's window is hidden).
                _ => w.0.lock().unwrap().procs.push(overwatch(40)),
            }
            seconds(&mut h, t0, 21, 120);
            h.handle(Msg::ShowHeroic(9), t0 + Duration::from_secs(120));
            assert_eq!(opened(&w), 0, "{how}");
            let (tx, _rx) = unbounded();
            h.handle(Msg::Leave(tx), t0 + Duration::from_secs(121));
            assert_eq!(opened(&w), 0, "{how}, then Lodestar quits");
        }
    }

    /// The store's set-up runs from the game's folder before a first start. It isn't the game, and
    /// Heroic doesn't need the player while it runs.
    #[test]
    fn the_wait_for_the_game_starts_after_its_set_up() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = heroic_world();
        let t0 = Instant::now();
        let (mut h, _) = quiet_heroic(&w, t0);
        let folder = h.launches[&3].info.folder.clone().unwrap();
        seconds(&mut h, t0, 0, 9);
        let mut step = proc_(50, 1, "python3|/umu/umu-run");
        (step.cwd, step.heroic_setup) = (Some(folder), true);
        w.0.lock().unwrap().procs.push(step);
        seconds(&mut h, t0, 10, 99);
        assert_eq!(opened(&w), 0, "set up for a minute and a half");
        w.0.lock().unwrap().procs.retain(|p| p.pid != 50);
        seconds(&mut h, t0, 100, 135);
        assert_eq!(opened(&w), 0);
        seconds(&mut h, t0, 136, 145);
        assert_eq!(opened(&w), 1, "no game after it");
    }

    /// Heroic hides its window when it gets to the link: the player's wish waits for that, and is
    /// the only time the window opens, unless they ask again.
    #[test]
    fn the_player_can_open_a_closed_heroic_at_any_moment() {
        let at = |t0: Instant, s| t0 + Duration::from_secs(s);
        let w = Fake::default();
        let t0 = Instant::now();
        let (mut h, window) = quiet_heroic(&w, t0);
        h.handle(Msg::ShowHeroic(3), t0);
        seconds(&mut h, t0, 0, 3);
        assert_eq!(opened(&w), 0, "Heroic isn't there yet");
        w.0.lock().unwrap().procs = heroic_world();
        seconds(&mut h, t0, 4, 8);
        assert_eq!(opened(&w), 0, "it hasn't got to the link");
        seconds(&mut h, t0, 9, 120);
        assert_eq!((opened(&w), window.get()), (1, Some(heroic::Window::Asked)));
        // Again: at once.
        h.handle(Msg::ShowHeroic(3), at(t0, 121));
        assert_eq!(opened(&w), 2);
        seconds(&mut h, t0, 122, 200);
        assert_eq!(opened(&w), 2);
        assert!(h.next_due().is_none());
    }

    #[test]
    fn a_closed_heroic_that_ends_is_opened_sooner() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = heroic_world();
        let t0 = Instant::now();
        let (mut h, window) = quiet_heroic(&w, t0);
        seconds(&mut h, t0, 0, 9);
        w.0.lock().unwrap().procs.clear();
        seconds(&mut h, t0, 10, 14);
        assert_eq!(opened(&w), 0, "it may restart itself");
        seconds(&mut h, t0, 15, 60);
        assert_eq!((opened(&w), window.get()), (1, Some(heroic::Window::NeedsYou)));
    }

    /// Without its page told apart, or slow to start, it waits for Heroic itself.
    #[test]
    fn a_slow_heroic_is_opened_when_it_is_ready() {
        let w = Fake::default();
        let t0 = Instant::now();
        let (mut h, _) = quiet_heroic(&w, t0);
        seconds(&mut h, t0, 0, 34);
        w.0.lock().unwrap().procs = vec![heroic_world().remove(0)];
        seconds(&mut h, t0, 35, 49);
        assert_eq!(opened(&w), 0);
        seconds(&mut h, t0, 50, 90);
        assert_eq!(opened(&w), 1);
        // One that never showed up: opening it starts it.
        let w = Fake::default();
        let (mut h, _) = quiet_heroic(&w, t0);
        seconds(&mut h, t0, 0, 90);
        assert_eq!(opened(&w), 1);
        // Sooner when the player asks.
        let w = Fake::default();
        let (mut h, _) = quiet_heroic(&w, t0);
        h.handle(Msg::ShowHeroic(3), t0);
        seconds(&mut h, t0, 0, 14);
        assert_eq!(opened(&w), 0, "it may still come");
        seconds(&mut h, t0, 15, 60);
        assert_eq!(opened(&w), 1);
    }

    #[test]
    fn a_closed_heroic_opens_when_lodestar_quits_before_the_game() {
        let long_ago = Instant::now().checked_sub(Duration::from_secs(20)).unwrap();
        for (finish, there, loaded, waits) in
            [(false, true, true, 0), (true, true, true, 0), (false, true, false, 5), (false, false, false, 15)]
        {
            let w = Fake::default();
            if there {
                w.0.lock().unwrap().procs = heroic_world();
            }
            let t0 = if loaded { long_ago } else { Instant::now() };
            let (mut h, _) = quiet_heroic(&w, t0);
            let (tx, rx) = unbounded();
            h.handle(if finish { Msg::Finish(tx) } else { Msg::Leave(tx) }, Instant::now());
            assert!(rx.try_recv().is_ok());
            seconds(&mut h, Instant::now(), 1, 60);
            assert_eq!(opened(&w), 1, "finish: {finish}");
            // Heroic would hide it again before that.
            let after = w.0.lock().unwrap().opened_after;
            assert!(after <= Duration::from_secs(waits) && after + Duration::from_secs(2) > Duration::from_secs(waits));
        }
    }

    /// Another game's link while the first waits, or after a game that left Heroic without its
    /// window: that Heroic may stay closed for it (3.0), so the window opens for the new game.
    #[test]
    fn a_heroic_left_closed_is_followed_for_the_next_game() {
        for first_ended in [false, true] {
            let w = Fake::default();
            w.0.lock().unwrap().procs = heroic_world();
            let t0 = Instant::now();
            let (mut h, _) = quiet_heroic(&w, t0);
            h.cfg.close = false;
            seconds(&mut h, t0, 0, 10);
            let t1 = t0 + Duration::from_secs(10);
            if first_ended {
                h.handle(Msg::Started(3), t1);
                h.handle(Msg::Exited(3), t1);
            }
            let second = heroic::Shared::default();
            h.handle(Msg::Launch(info(4, Client::Heroic, "t4", None, true)), t1);
            h.handle(sent(4, &second, false, t1), t1);
            assert_eq!(second.get(), Some(heroic::Window::Asked));
            seconds(&mut h, t1, 0, 39);
            assert_eq!(opened(&w), 0);
            seconds(&mut h, t1, 40, 100);
            assert_eq!((opened(&w), second.get()), (1, Some(heroic::Window::NeedsYou)), "ended: {first_ended}");
        }
    }

    #[test]
    fn a_heroic_the_player_had_open_is_left_alone() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = heroic_world();
        let t0 = Instant::now();
        let mut h = hygiene(&w);
        let window = heroic::Shared::default();
        h.handle(Msg::Launch(info(3, Client::Heroic, "t3", None, true)), t0);
        h.handle(sent(3, &window, false, t0), t0);
        seconds(&mut h, t0, 0, 100);
        assert_eq!((opened(&w), window.get()), (0, None));
        assert!(h.next_due().is_none());
    }

    /// Something left in the game's folder from before isn't the game.
    #[test]
    fn a_leftover_in_the_games_folder_does_not_keep_heroic_closed() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = heroic_world();
        w.0.lock().unwrap().procs.push(overwatch(40));
        let t0 = Instant::now();
        let (mut h, _) = quiet_heroic(&w, t0);
        seconds(&mut h, t0, 0, 60);
        assert_eq!(opened(&w), 1);
    }

    #[test]
    fn steam_windows_are_minimised_but_steam_is_never_closed() {
        let w = Fake::default();
        w.0.lock().unwrap().procs = vec![
            proc_(50, 1, "/home/u/.local/share/Steam/ubuntu12_32/steam|-srt-logger-opened"),
            proc_(51, 50, "/home/u/.local/share/Steam/ubuntu12_64/steamwebhelper|-lang=en_US"),
            proc_(60, 50, "/home/u/.local/share/Steam/ubuntu12_32/reaper|SteamLaunch|AppId=570"),
            proc_(61, 60, "/home/u/.local/share/Steam/steamapps/common/dota 2 beta/game/bin/linuxsteamrt64/dota2"),
            proc_(70, 1, "/usr/bin/steam-not-the-client-helper"),
        ];
        steam_win(&w, 1, SteamKind::Main);
        steam_win(&w, 2, SteamKind::Other);
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        h.handle(Msg::Started(5), t0);
        h.run_due(t0);
        assert_eq!(asked(&w), [[1, 2]], "every window of Steam's that was open");
        h.handle(Msg::Exited(5), t0);
        h.run_due(t0 + Duration::from_secs(30));
        assert!(w.0.lock().unwrap().signals.is_empty(), "Steam is never closed");
        assert!(w.0.lock().unwrap().closed.is_empty());
    }

    /// Steam's windows in `World`: (id, kind).
    fn steam_win(w: &Fake, id: u32, kind: SteamKind) {
        w.0.lock().unwrap().steam.push(SteamWindow { id, kind, title: format!("{kind:?}"), minimised: false });
    }

    /// The window manager minimised `id`, or it is up again.
    fn put(w: &Fake, id: u32, minimised: bool) {
        w.0.lock().unwrap().steam.iter_mut().filter(|x| x.id == id).for_each(|x| x.minimised = minimised);
    }

    fn steam_world() -> Fake {
        let w = Fake::default();
        w.0.lock().unwrap().procs = vec![
            proc_(50, 1, "/home/u/.local/share/Steam/ubuntu12_32/steam|-srt-logger-opened"),
            proc_(51, 50, "/home/u/.local/share/Steam/ubuntu12_64/steamwebhelper|-lang=en_US"),
        ];
        w
    }

    fn asked(w: &Fake) -> Vec<Vec<u32>> {
        std::mem::take(&mut w.0.lock().unwrap().steam_asked)
    }

    /// While Steam gets the game ready only its harmless windows are minimised, and those that
    /// were open before; a question of Steam's brings them to the front and keeps them there
    /// until it is answered; the player asking to see Steam keeps them up for good.
    #[test]
    fn steams_windows_stay_under_lodestar_while_it_starts_the_game() {
        let w = steam_world();
        steam_win(&w, 1, SteamKind::Main);
        steam_win(&w, 2, SteamKind::Other);
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        steam_win(&w, 3, SteamKind::Other);
        h.run_due(at(10));
        assert!(asked(&w).is_empty(), "nothing before Steam names a step (it may want a sign-in)");
        steam_win(&w, 4, SteamKind::Launching);
        steam_win(&w, 5, SteamKind::Main);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), at(10));
        h.run_due(at(10));
        assert_eq!(asked(&w), [[1, 4]], "the library that was open, and Launching");
        put(&w, 1, true);
        put(&w, 4, true);
        // Its main window for the shaders. The same step with its progress changes nothing.
        h.handle(Msg::SteamStep(5, Some(SteamStep::Shaders(None))), at(11));
        h.run_due(at(11));
        assert_eq!(asked(&w), [[5]]);
        put(&w, 5, true);
        let queued = h.jobs.len();
        h.handle(Msg::SteamStep(5, Some(SteamStep::Shaders(Some(15)))), at(12));
        assert_eq!(h.jobs.len(), queued, "nothing more to minimise");
        h.run_due(at(20));
        assert!(asked(&w).is_empty());
        // Steam asks: to the front, and nothing minimised while it waits.
        h.handle(Msg::SteamStep(5, Some(SteamStep::Asks(SteamAsk::Licence))), at(21));
        h.run_due(at(30));
        assert_eq!(w.0.lock().unwrap().shown, [[50, 51]]);
        [1, 4, 5].into_iter().for_each(|id| put(&w, id, false));
        h.run_due(at(31));
        assert!(asked(&w).is_empty());
        // Answered: minimised again with the next step.
        h.handle(Msg::SteamStep(5, Some(SteamStep::Launching)), at(32));
        h.run_due(at(32));
        assert_eq!(asked(&w), [[1, 4, 5]]);
        // The player asks to see Steam: to the front, and nothing more minimised, also once the
        // game runs.
        h.handle(Msg::ShowSteam(5, Arc::new(|| ())), at(33));
        h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), at(33));
        h.run_due(at(60));
        h.handle(Msg::Started(5), at(61));
        h.run_due(at(90));
        assert!(asked(&w).is_empty());
        assert_eq!(w.0.lock().unwrap().shown.len(), 2);
    }

    #[test]
    fn hiding_steam_off_hides_nothing_and_its_errors_come_up() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let w = steam_world();
        steam_win(&w, 1, SteamKind::Main);
        let mut h = Hygiene::new(w.clone(), HygieneConfig { close_steam: true, ..Default::default() });
        h.handle(Msg::Launch(info(6, Client::Steam, "t6", None, false)), t0);
        steam_win(&w, 2, SteamKind::Launching);
        h.handle(Msg::SteamStep(6, Some(SteamStep::Setup)), t0);
        h.handle(Msg::SteamStep(6, Some(SteamStep::Asks(SteamAsk::Other))), t0);
        h.run_due(at(10));
        assert!(asked(&w).is_empty());
        assert_eq!(w.0.lock().unwrap().watched, 0);
        assert!(w.0.lock().unwrap().shown.is_empty(), "never minimised: nothing to show");
        let opened = Arc::new(AtomicBool::new(false));
        let open: Opener = {
            let o = opened.clone();
            Arc::new(move || o.store(true, Ordering::Relaxed))
        };
        h.handle(Msg::ShowSteam(6, open.clone()), at(10));
        h.run_due(at(10));
        assert_eq!(w.0.lock().unwrap().shown.len(), 1, "the player asked");
        assert!(!opened.load(Ordering::Relaxed), "its windows came");
        // No Steam runs: the button opens it.
        w.0.lock().unwrap().procs.clear();
        h.handle(Msg::ShowSteam(6, open), at(11));
        h.run_due(at(11));
        assert!(opened.load(Ordering::Relaxed));
        // Steam couldn't start a game: its error window comes up like a question.
        let w = steam_world();
        steam_win(&w, 1, SteamKind::Main);
        let mut h = hygiene(&w);
        h.handle(Msg::Launch(info(7, Client::Steam, "t7", None, false)), t0);
        h.handle(Msg::SteamStep(7, Some(SteamStep::Failed(18))), t0);
        h.run_due(at(10));
        assert_eq!(w.0.lock().unwrap().shown.len(), 1);
        assert!(asked(&w).is_empty());
    }

    /// Without a way to follow the windows: the updater's window goes while Steam's log says it
    /// updates, and comes back when it is still there afterwards.
    #[test]
    fn the_updaters_window_goes_by_the_times_too() {
        let w = steam_world();
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        steam_win(&w, 1, SteamKind::Main);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Updating)), at(1));
        h.run_due(at(1));
        assert_eq!(asked(&w), [[1]]);
        put(&w, 1, true);
        h.handle(Msg::SteamStep(5, None), at(9));
        h.run_due(at(10));
        assert!(w.0.lock().unwrap().restored.is_empty());
        h.run_due(at(11));
        assert_eq!(w.0.lock().unwrap().restored, [[1]], "still there: it says something else");
        put(&w, 1, false);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Shaders(None))), at(12));
        h.run_due(at(20));
        assert!(asked(&w).is_empty());
    }

    #[test]
    fn a_steam_window_the_player_opens_is_left_open() {
        let w = steam_world();
        steam_win(&w, 1, SteamKind::Main);
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), t0);
        h.run_due(t0);
        assert_eq!(asked(&w), [[1]]);
        put(&w, 1, true);
        h.run_due(at(1));
        put(&w, 1, false);
        h.run_due(at(3));
        h.handle(Msg::Started(5), at(5));
        h.run_due(at(30));
        assert!(asked(&w).is_empty());
        // One that opens once the game runs is the player's too.
        let w = steam_world();
        let mut h = hygiene(&w);
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        h.handle(Msg::Started(5), at(5));
        h.run_due(at(5));
        steam_win(&w, 1, SteamKind::Main);
        steam_win(&w, 2, SteamKind::Other);
        h.run_due(at(30));
        assert!(asked(&w).is_empty());
    }

    /// A main window Steam opened for a question goes with the others once that is answered.
    #[test]
    fn a_window_opened_for_steams_question_goes_after_the_answer() {
        let w = steam_world();
        w.0.lock().unwrap().watch_works = true;
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Asks(SteamAsk::Licence))), t0);
        steam_win(&w, 1, SteamKind::Main);
        steam_win(&w, 2, SteamKind::Other);
        h.run_due(t0 + Duration::from_secs(1));
        assert!(asked(&w).is_empty());
        h.handle(Msg::SteamStep(5, Some(SteamStep::Cloud)), t0 + Duration::from_secs(4));
        h.run_due(t0 + Duration::from_secs(4));
        assert_eq!(asked(&w), [[1]]);
    }

    /// The library the player opened, during the shaders or while Steam's question is there, stays
    /// after they answered it.
    #[test]
    fn a_library_the_player_opened_stays_after_they_answer_a_question() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        for opened in [40, 65] {
            let w = steam_world();
            w.0.lock().unwrap().watch_works = true;
            let mut h = hygiene(&w);
            h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
            h.handle(Msg::SteamStep(5, Some(SteamStep::Shaders(None))), t0);
            h.run_due(at(10));
            if opened < 60 {
                steam_win(&w, 1, SteamKind::Main);
            }
            h.handle(Msg::SteamStep(5, Some(SteamStep::Asks(SteamAsk::Other))), at(60));
            h.run_due(at(62));
            if opened > 60 {
                steam_win(&w, 1, SteamKind::Main);
            }
            h.handle(Msg::SteamStep(5, Some(SteamStep::Launching)), at(70));
            h.run_due(at(80));
            assert!(asked(&w).is_empty(), "opened after {opened} s");
        }
    }

    /// Not one that was up before the question, nor when the launch failed and the player goes
    /// on in Steam: those are the player's.
    #[test]
    fn a_window_the_player_opened_stays_after_steams_question() {
        let t0 = Instant::now();
        for (seen, step) in [(true, SteamStep::Asks(SteamAsk::Licence)), (false, SteamStep::Failed(18))] {
            let w = steam_world();
            w.0.lock().unwrap().watch_works = true;
            let mut h = hygiene(&w);
            h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
            if seen {
                steam_win(&w, 1, SteamKind::Main);
            }
            h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), t0);
            h.run_due(t0);
            h.handle(Msg::SteamStep(5, Some(step)), t0);
            h.run_due(t0);
            if !seen {
                steam_win(&w, 1, SteamKind::Main);
            }
            h.handle(Msg::SteamStep(5, Some(SteamStep::Cloud)), t0);
            h.run_due(t0 + Duration::from_secs(9));
            assert!(asked(&w).is_empty(), "{step:?}");
        }
    }

    /// A window minimised here that is up again: the watch says whose doing it was.
    #[test]
    fn a_working_watch_tells_steams_doing_from_the_players() {
        let w = steam_world();
        w.0.lock().unwrap().watch_works = true;
        steam_win(&w, 1, SteamKind::Main);
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), t0);
        h.run_due(t0);
        assert_eq!(asked(&w), [[1]]);
        // Down and up again before the next look at it: not asked once more.
        h.run_due(t0 + Duration::from_secs(1));
        put(&w, 1, true);
        h.run_due(t0 + Duration::from_secs(3));
        put(&w, 1, false);
        h.run_due(t0 + Duration::from_secs(9));
        assert!(asked(&w).is_empty());
        assert!(!w.0.lock().unwrap().opened.as_ref().unwrap().load(Ordering::Relaxed));
    }

    /// The watch gets the windows as they open; the times here leave those to it.
    #[test]
    fn a_working_watch_does_the_hiding() {
        let w = steam_world();
        w.0.lock().unwrap().watch_works = true;
        steam_win(&w, 1, SteamKind::Main);
        let mut h = hygiene(&w);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
        assert_eq!(w.0.lock().unwrap().watched, 1);
        steam_win(&w, 2, SteamKind::Main);
        steam_win(&w, 3, SteamKind::Launching);
        h.handle(Msg::SteamStep(5, Some(SteamStep::Shaders(None))), t0);
        h.run_due(t0);
        assert_eq!(asked(&w), [[1]], "one the watch left up may be the player's");
        put(&w, 1, true);
        h.handle(Msg::Started(5), at(5));
        w.0.lock().unwrap().opened.as_ref().unwrap().store(true, Ordering::Relaxed);
        put(&w, 1, false);
        h.run_due(at(30));
        assert!(asked(&w).is_empty(), "the player opened Steam");
        assert!(!w.0.lock().unwrap().watch_runs, "ended a while after the game started");
    }

    /// The launch ends before the game ran, or Lodestar quits: nothing stays minimised.
    #[test]
    fn steams_windows_come_back_when_the_game_never_ran() {
        let t0 = Instant::now();
        let ends = [(false, false), (true, false), (false, true), (true, true)];
        for ((quits, started), does) in ends.into_iter().flat_map(|e| [(e, false), (e, true)]) {
            let w = steam_world();
            w.0.lock().unwrap().watch_works = true;
            w.0.lock().unwrap().watch_does = does;
            steam_win(&w, 1, SteamKind::Main);
            steam_win(&w, 2, SteamKind::Launching);
            let mut h = hygiene(&w);
            h.handle(Msg::Launch(info(5, Client::Steam, "t5", None, false)), t0);
            h.handle(Msg::SteamStep(5, Some(SteamStep::Setup)), t0);
            steam_win(&w, 3, SteamKind::Launching);
            steam_win(&w, 4, SteamKind::Other);
            h.run_due(t0);
            [1, 2, 3, 4].into_iter().for_each(|id| put(&w, id, true));
            if started {
                h.handle(Msg::Started(5), t0);
            }
            if quits {
                let (tx, rx) = unbounded();
                h.handle(Msg::Leave(tx), t0);
                rx.try_recv().unwrap();
                h.run_due(t0 + Duration::from_secs(9));
            } else {
                h.handle(Msg::Exited(5), t0);
            }
            let x = w.0.lock().unwrap();
            assert!(!x.watch_runs);
            assert_eq!(x.watch_back, if started { Back::Nothing } else { Back::All });
            let want: &[Vec<u32>] = if started || does { &[] } else { &[vec![1, 2]] };
            assert_eq!(x.restored, want, "quits {quits}, started {started}, by the watch {does}");
        }
    }

    #[test]
    fn heroic_detection_from_process_lists() {
        let pi = |pid: i32, c: &str| track::ProcInfo {
            pid,
            ppid: 1,
            pgrp: pid,
            sid: pid,
            start: 1,
            zombie: false,
            cmdline: Some(cmd(c)),
        };
        assert!(heroic_running(&[pi(1, "/usr/bin/bash"), pi(2, "/opt/Heroic/heroic")]));
        assert!(heroic_running(&[pi(2, "/tmp/.mount_HeroicXyz/heroic|--ozone-platform=wayland")]));
        assert!(
            !heroic_running(&[pi(2, "/opt/Heroic/heroic --type=gpu-process --no-sandbox")]),
            "a leftover helper isn't Heroic running"
        );
        // Arch's package: the system's Electron with Heroic's app.
        let asar = "/usr/lib/heroic-games-launcher/app.asar";
        assert!(heroic_running(&[pi(2, &format!("/usr/lib/electron43/electron|{asar}|heroic://ping"))]));
        assert!(!heroic_running(&[pi(
            2,
            &format!("/usr/lib/electron43/electron --type=renderer --lang=en --app-path={asar} --x")
        )]));
        assert!(is_heroic_process(&cmd(&format!(
            "/usr/lib/electron43/electron --type=renderer --lang=en --app-path={asar} --x"
        ))));
        assert!(!heroic_running(&[pi(2, "/usr/lib/electron43/electron|/usr/lib/code/app.asar")]), "another app's");
        // The older form, a word for each part, and a path with spaces.
        assert!(!heroic_running(&[pi(2, "/opt/Heroic/heroic|--type=gpu-process|--no-sandbox")]));
        assert!(is_heroic_process(&cmd("/opt/My Games/heroic --type=renderer --lang=en")));
        assert!(heroic_running(&[pi(2, "/opt/My --Games/heroic")]));
        assert!(!heroic_running(&[pi(2, &format!("/usr/bin/nano|{asar}"))]));
        assert!(!heroic_running(&[pi(2, "/usr/bin/xdg-open|heroic://launch/gog/1")]));
        assert!(!heroic_running(&[pi(2, "/home/u/.config/heroic/tools/legendary")]));
        assert!(is_heroic_main(&cmd("/app/bin/heroic/heroic")));
        // Started by a link, its own command line is a single word too.
        let link = "heroic://launch?appName=1207658940&runner=gog&gui=false";
        for main in [
            format!("/app/bin/heroic/heroic {link}"),
            format!("/app/bin/heroic/heroic --ozone-platform=wayland {link}"),
            format!("/opt/My Games/Heroic/heroic {link}"),
            format!("/usr/lib/electron43/electron {asar} {link}"),
        ] {
            assert!(heroic_running(&[pi(2, &main)]), "{main}");
        }
        for other in [
            format!("/usr/bin/xdg-open {link}"),
            "/opt/heroic saga/game".into(),
            "/usr/lib/electron43/electron /usr/lib/code/app.asar".into(),
            format!("/app/bin/heroic/heroic --type=renderer {link}"),
        ] {
            assert!(!heroic_running(&[pi(2, &other)]), "{other}");
        }
    }

    #[test]
    fn helpers() {
        assert!(same_prefix(Path::new("/g/umu/x/"), Path::new("/g/umu/x/pfx")));
        assert!(!same_prefix(Path::new("/g/a"), Path::new("/g/b")));
        assert!(is_wine_system("C:\\windows\\system32\\services.exe"));
        assert!(is_wine_system("/usr/lib/wine/wineserver"));
        assert!(!is_wine_system(BNET));
        assert_eq!(exe_dir(&cmd(BNET)).as_deref(), Some("c:/program files (x86)/battle.net"));
        assert_eq!(exe_dir(&cmd("/usr/bin/wine64|C:\\Games\\x.exe")).as_deref(), Some("c:/games"));
        assert_eq!(exe_dir(&cmd("/usr/bin/umu-run|x")), None);
        assert_eq!(exe_dir(&cmd("game.exe")), None);
        let mut p = proc_(1, 0, "C:\\Program Files\\EA Games\\The Sims 4\\Game\\Bin\\TS4_x64.exe");
        p.prefix = Some("/nonexistent/ea".into());
        assert!(in_game(&p, Some(Path::new("/nonexistent/ea/drive_c/Program Files/EA Games/The Sims 4"))));
        assert!(!in_game(&p, Some(Path::new("/nonexistent/ea/drive_c/Program Files/EA Games/The Sims"))));
        assert!(!in_game(&p, None));
    }

    fn alive(pid: i32) -> bool {
        procfs::read_stat(pid).is_some_and(|p| !p.zombie)
    }

    /// The whole path with harmless processes: a launch through a "store client" (a tagged
    /// `sleep` outside the game folder) whose "game" runs in its folder; once the game exits, the
    /// client the launch started is ended, one the user started stays.
    #[test]
    fn launcher_closes_the_client_its_launch_started_after_the_game() {
        use crate::launch::{LaunchPlan, Launcher, Resolved, ResolvedKind};
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        std::fs::create_dir_all(&game).unwrap();
        let pidfile = dir.path().join("client.pid");
        let mut user = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let script = format!("sleep 30 & echo $! > '{}'; cd '{}' && sleep 1.5", pidfile.display(), game.display());
        let r = Resolved {
            program: "sh".into(),
            args: vec!["-c".into(), script.clone()],
            env: vec![("WINEPREFIX".into(), dir.path().join("pfx").display().to_string())],
            cwd: None,
            kind: ResolvedKind::Process,
            display: script,
            notes: vec![],
            options: vec![],
            steam_string: None,
            make_dirs: vec![],
        };
        let plan = LaunchPlan { install_dir: Some(game.clone()), via_client: true, ..Default::default() };
        let mut l = Launcher::with_log_dir(&egui::Context::default(), dir.path().join("logs"));
        l.poll_every = Duration::from_millis(100);
        l.set_hygiene(HygieneConfig { hide: true, close: true, hide_steam: true, ..Default::default() });
        l.launch_planned(70, "Client game", &r, &plan).unwrap();
        let t = Instant::now();
        let mut evs = vec![];
        while t.elapsed() < Duration::from_secs(15)
            && !evs.iter().any(|e| matches!(e, crate::launch::LaunchEvent::Exited { .. }))
        {
            evs.extend(l.poll());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(evs.contains(&crate::launch::LaunchEvent::Started { id: 70 }), "{evs:?}");
        let client: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        assert!(alive(client), "the client outlives the game");
        let t = Instant::now();
        while alive(client) && t.elapsed() < CLOSE_DELAY + Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let closed = !alive(client);
        let user_alive = alive(user.id() as i32);
        let _ = user.kill();
        let _ = user.wait();
        if !closed {
            unsafe { libc::kill(client, libc::SIGKILL) };
        }
        assert!(closed, "the client the launch started wasn't closed");
        assert!(user_alive, "a process the launch didn't start was touched");
    }

    #[test]
    fn reads_this_process_from_proc() {
        let me = std::process::id() as i32;
        let procs = read_procs(Path::new("/proc"));
        let p = procs.iter().find(|p| p.pid == me).expect("own process");
        assert!(!p.cmdline.is_empty());
    }
}
