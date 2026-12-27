//! Steam around Steam games.
//!
//! * **Quiet start**: when Steam isn't running, a Steam game's launch goes through
//!   `steam -silent …` (`flatpak run com.valvesoftware.Steam -silent …`), so Steam starts in the
//!   background and its library window never shows. Tracking stays Steam's reaper.
//! * **Started by Lodestar**: such a cold start writes `<cache_dir>/steam-started.json`
//!   ([`SteamStarted`]): the launch's tag (every process of that Steam inherits it as
//!   `LODESTAR_GAME_TAG`), Flatpak or not, Steam's log folder and where its cloud log stood. Once
//!   the game runs, the Steam client's main processes are added (pid + start time). A Steam the
//!   user opened has no record, or a record that doesn't match it, and is never closed.
//! * **Closing** (Settings → Launchers "Close Steam when the game ends", off by default): after
//!   the game exited, launcher hygiene waits until Steam is idle — no cloud upload still open in
//!   `logs/cloud_log.txt` since the start, and `cloud_log.txt` / `content_log.txt` unchanged for a
//!   few seconds ([`IdleWatch`]), at most two minutes — then runs `steam -shutdown` (Steam quits
//!   by itself and finishes any sync; never a signal). That takes it a while, in which it loses
//!   whatever it is told: the record says it is closing until it is gone ([`closing`]). An update
//!   Steam is installing ([`installs`]) is waited for as long as it moves, and so is one that
//!   follows it: cut off, it can leave a game with files missing. Downloads aren't: they go on
//!   where they were. Never while another Steam game runs (a reaper is alive), while Lodestar
//!   follows another Steam launch, or when "Keep Steam running for controller support" is on.
//!
//! Why closing is off by default: Steam takes a while to start again, Steam Input layouts, the
//! overlay and friends need it, and many people keep it running anyway; the user turns it on.

use super::hygiene::Proc;
pub use closing::State;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// The record file in the cache folder.
pub const RECORD_FILE: &str = "steam-started.json";
const FLATPAK_ID: &str = "com.valvesoftware.Steam";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamPid {
    pub pid: i32,
    /// Start time in clock ticks since boot (a reused pid isn't taken for Steam).
    pub start: u64,
}

/// A Steam client Lodestar started (cold start for a game).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteamStarted {
    /// `LODESTAR_GAME_TAG` of the launch that started it (Steam's processes inherit it).
    pub game_tag: String,
    /// Started through `flatpak run com.valvesoftware.Steam`.
    pub flatpak: bool,
    /// Steam's `logs` folder, when found.
    pub logs: Option<PathBuf>,
    /// Size of `cloud_log.txt` when Steam was started (cloud syncs are read from there on).
    pub cloud_offset: u64,
    /// The Steam client's main processes, once the game ran.
    pub pids: Vec<SteamPid>,
    /// Unix seconds.
    pub started_at: u64,
    /// When Lodestar asked it to quit (unix seconds): `pids` are closing since then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closing: Option<u64>,
}

impl SteamStarted {
    /// The record of this Steam once it was asked to quit: `pids` are the clients that run.
    pub fn asked_to_quit(&self, pids: Vec<SteamPid>) -> SteamStarted {
        SteamStarted { pids, closing: Some(now_unix()), ..self.clone() }
    }
}

pub fn record_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(RECORD_FILE)
}

pub fn read_record(path: &Path) -> Option<SteamStarted> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_record(path: &Path, r: &SteamStarted) -> anyhow::Result<()> {
    crate::fsutil::write_atomic(path, &serde_json::to_vec_pretty(r)?)?;
    Ok(())
}

pub fn remove_record(path: &Path) {
    let _ = std::fs::remove_file(path);
}

// ---------------------------------------------------------------------------------------------
// Command lines

fn base_name(a: &str) -> &str {
    a.rsplit('/').next().unwrap_or(a)
}

/// Where Steam's own arguments start in a command that runs the Steam client (`steam …` → 0,
/// `flatpak run com.valvesoftware.Steam …` → 2); None for anything else (xdg-open, wrappers).
pub fn steam_args_at(program: &str, args: &[String]) -> Option<usize> {
    match base_name(program) {
        "steam" => Some(0),
        "flatpak" if args.len() >= 2 && args[0] == "run" && args[1] == FLATPAK_ID => Some(2),
        _ => None,
    }
}

/// The arguments with `-silent` in front of Steam's own ones (None: not a Steam client command,
/// or already silent).
pub fn with_silent(program: &str, args: &[String]) -> Option<Vec<String>> {
    let at = steam_args_at(program, args)?;
    if args[at..].iter().any(|a| a == "-silent") {
        return None;
    }
    let mut v = args.to_vec();
    v.insert(at, "-silent".to_string());
    Some(v)
}

/// Opens the main window of the Steam that `r` goes through, starting Steam if none runs: the same
/// command (or the desktop's opener) with that link instead.
pub fn open_main(r: &super::Resolved) -> crate::model::LaunchSpec {
    const LINK: &str = "steam://open/main";
    let (program, args) = match steam_args_at(&r.program, &r.args) {
        Some(at) => (r.program.clone(), [&r.args[..at], &[LINK.to_string()]].concat()),
        None => ("xdg-open".to_string(), vec![LINK.to_string()]),
    };
    crate::model::LaunchSpec::Command { program, args, cwd: None, env: vec![] }
}

/// `steam -shutdown` / `flatpak run com.valvesoftware.Steam -shutdown`: asks the running client to
/// quit (it finishes cloud syncs first).
pub fn shutdown_argv(flatpak: bool) -> (String, Vec<String>) {
    if flatpak {
        ("flatpak".into(), vec!["run".into(), FLATPAK_ID.into(), "-shutdown".into()])
    } else {
        ("steam".into(), vec!["-shutdown".into()])
    }
}

// ---------------------------------------------------------------------------------------------
// Processes

/// The Steam client's main process: `…/ubuntu12_32/steam`, `…/steamrt64/steam` (native or Flatpak,
/// seen from the host; Steam's folder can have any name). Not steamwebhelper, the reaper or a game.
pub fn is_steam_main(cmdline: &[String]) -> bool {
    let its_folder = |a: &str| ["ubuntu12_32", "steamrt64/", "Steam/"].iter().any(|d| a.contains(d));
    cmdline.first().is_some_and(|a| base_name(a) == "steam" && its_folder(a))
}

/// Steam is still starting: its launcher scripts (`/usr/bin/steam`, `/usr/lib/steam/steam`,
/// `…/steam.sh`, `flatpak run com.valvesoftware.Steam`) run before the client does (Steam
/// autostarting at login takes a few seconds there).
pub fn is_steam_starting(cmdline: &[String]) -> bool {
    let script = |a: &String| {
        a == "/usr/bin/steam"
            || a == "/usr/lib/steam/steam"
            || a.ends_with("/steam.sh")
            || a.ends_with("/usr/games/steam")
    };
    let flatpak = cmdline.first().is_some_and(|a| base_name(a) == "flatpak")
        && cmdline.iter().any(|a| a == "run")
        && cmdline.iter().any(|a| a == FLATPAK_ID);
    cmdline.iter().take(2).any(script) || flatpak
}

/// The Steam clients that run (their main processes), whoever started them.
pub fn clients(procs: &[Proc]) -> Vec<SteamPid> {
    let live = procs.iter().filter(|p| !p.zombie && is_steam_main(&p.cmdline) && !closing::is_shutdown(&p.cmdline));
    live.map(|p| SteamPid { pid: p.pid, start: p.start }).collect()
}

/// The Steam that runs now is the one the record is about: a live main process carrying the
/// record's launch tag, or one of its recorded processes.
pub fn is_ours(rec: &SteamStarted, procs: &[Proc]) -> bool {
    procs.iter().filter(|p| !p.zombie && is_steam_main(&p.cmdline)).any(|p| {
        (!rec.game_tag.is_empty() && p.tag.as_deref() == Some(rec.game_tag.as_str()))
            || rec.pids.iter().any(|x| x.pid == p.pid && x.start == p.start)
    })
}

/// The main processes of the Steam a record is about, to note once its game runs: the ones
/// carrying the record's launch tag; for a Flatpak Steam (the tag may not be visible in the
/// sandbox) the untagged ones. A Steam without the tag is someone else's (the user opened it
/// while Lodestar started its own, e.g. Steam autostarting at login): none.
pub fn claim_pids(rec: &SteamStarted, procs: &[Proc]) -> Vec<SteamPid> {
    let mains = || procs.iter().filter(|p| !p.zombie && is_steam_main(&p.cmdline));
    let tagged: Vec<SteamPid> = mains()
        .filter(|p| !rec.game_tag.is_empty() && p.tag.as_deref() == Some(rec.game_tag.as_str()))
        .map(|p| SteamPid { pid: p.pid, start: p.start })
        .collect();
    if !tagged.is_empty() || !rec.flatpak {
        return tagged;
    }
    mains().filter(|p| p.tag.is_none()).map(|p| SteamPid { pid: p.pid, start: p.start }).collect()
}

/// A Steam game still runs (its reaper `… SteamLaunch AppId=<id> -- …` is alive): its AppId. A
/// setup step Steam runs for a game isn't one.
pub fn other_game(procs: &[Proc]) -> Option<u32> {
    procs.iter().filter(|p| !p.zombie).find_map(|p| super::track::game_reaper_appid(&p.cmdline))
}

/// Steam works on a game now: its setup step for it (install scripts) or its shaders
/// (`fossilize_replay`, for this game or in the background). Closing Steam would break it off.
pub fn busy(procs: &[Proc]) -> bool {
    procs.iter().filter(|p| !p.zombie).any(|p| {
        super::track::setup_reaper_appid(&p.cmdline).is_some()
            || p.cmdline.first().is_some_and(|a| base_name(a) == "fossilize_replay")
    })
}

// ---------------------------------------------------------------------------------------------
// Logs

/// Steam's `logs` folder: native `~/.steam/steam` (→ `~/.local/share/Steam`), Flatpak
/// `~/.var/app/com.valvesoftware.Steam/{.local/share,data}/Steam`.
pub fn logs_dir(home: &Path, flatpak: bool) -> Option<PathBuf> {
    let roots: Vec<PathBuf> = if flatpak {
        let app = home.join(".var/app").join(FLATPAK_ID);
        vec![app.join(".local/share/Steam"), app.join("data/Steam"), app.join(".steam/steam")]
    } else {
        vec![home.join(".steam/steam"), home.join(".local/share/Steam"), home.join(".steam/root")]
    };
    roots.into_iter().map(|r| r.join("logs")).find(|d| d.is_dir())
}

pub const CLOUD_LOG: &str = "cloud_log.txt";
pub const CONTENT_LOG: &str = "content_log.txt";

/// Size and change time of the logs that show Steam working after a game (cloud sync,
/// downloads / updates): a change means Steam isn't idle yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogSig(pub Vec<(u64, Option<SystemTime>)>);

impl LogSig {
    pub fn read(logs: &Path) -> LogSig {
        LogSig(
            [CLOUD_LOG, CONTENT_LOG]
                .iter()
                .map(|f| match std::fs::metadata(logs.join(f)) {
                    Ok(m) => (m.len(), m.modified().ok()),
                    Err(_) => (0, None),
                })
                .collect(),
        )
    }
}

pub fn cloud_log_len(logs: &Path) -> u64 {
    std::fs::metadata(logs.join(CLOUD_LOG)).map(|m| m.len()).unwrap_or(0)
}

/// What Steam's cloud log says since `offset` (the whole file when it was rotated meanwhile; at
/// most its last 2 MB).
pub fn cloud_text_since(logs: &Path, offset: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    const MAX: u64 = 2 << 20;
    let Ok(mut f) = std::fs::File::open(logs.join(CLOUD_LOG)) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = if offset > len { 0 } else { offset }.max(len.saturating_sub(MAX));
    let mut buf = vec![];
    if f.seek(SeekFrom::Start(from)).is_err() || f.take(MAX).read_to_end(&mut buf).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Apps whose cloud upload is still open in `text` (Steam's `cloud_log.txt`): a
/// `[AppID N] Starting sync (up,…)` without a later `[AppID N] Upload complete…` (`… in build
/// list` when nothing had to go up, `…, result OK` after uploading).
pub fn cloud_pending(text: &str) -> Vec<u32> {
    let mut open: Vec<u32> = vec![];
    for line in text.lines() {
        let Some(i) = line.find("[AppID ") else { continue };
        let rest = &line[i + 7..];
        let Some(j) = rest.find(']') else { continue };
        let Ok(app) = rest[..j].trim().parse::<u32>() else { continue };
        let msg = rest[j + 1..].trim_start();
        if let Some(flags) = msg.strip_prefix("Starting sync (") {
            let flags = flags.split(')').next().unwrap_or("");
            if flags.split(',').any(|f| f.trim() == "up") && !open.contains(&app) {
                open.push(app);
            }
        } else if msg.starts_with("Upload complete") {
            open.retain(|a| *a != app);
        }
    }
    open
}

// ---------------------------------------------------------------------------------------------
// Waiting for Steam to be idle

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SteamTiming {
    /// How often Steam is looked at while waiting.
    pub poll: Duration,
    /// Never sooner than this after the wait began (Steam starts its exit sync).
    pub min_wait: Duration,
    /// The logs must have been unchanged this long.
    pub quiet: Duration,
    /// Close anyway after this (`-shutdown` lets Steam finish its sync itself).
    pub max_wait: Duration,
    /// Not sooner than this after an update was installed: the next in Steam's queue begins
    /// some seconds later.
    pub after_install: Duration,
    /// An install without any sign of life for this long isn't waited for any more.
    pub stuck: Duration,
    /// After a launch whose game never started (the player stopped the wait while Steam set the
    /// game up or processed its shaders), a Steam launch this soon takes over the Steam Lodestar
    /// started for it, which then closes after that game. Later, it stays open.
    pub retry: Duration,
}

impl Default for SteamTiming {
    fn default() -> Self {
        SteamTiming {
            poll: Duration::from_secs(1),
            min_wait: Duration::from_secs(3),
            quiet: Duration::from_secs(5),
            max_wait: Duration::from_secs(120),
            after_install: Duration::from_secs(15),
            stuck: Duration::from_secs(600),
            retry: Duration::from_secs(600),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// Look again in `poll`.
    Wait,
    /// Nothing open, logs quiet.
    Ready,
    /// Waited `max_wait`, or an install is `stuck`.
    TimedOut,
}

/// Is Steam done after the game? Fed what the logs look like at each poll (a fake clock in tests).
#[derive(Clone, Debug)]
pub struct IdleWatch {
    since: Instant,
    last_change: Instant,
    last: Option<LogSig>,
    /// When Steam last worked on a game (`busy`) or had a sync open.
    worked: Option<Instant>,
    install: Option<Install>,
}

/// What Steam's updates do, for `IdleWatch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Updates {
    /// None puts files in place (it may download, or wait).
    Quiet,
    /// One has begun and may put files in place next.
    Next,
    /// One puts files in place, or did since the last look; Steam has read and written this
    /// many bytes so far.
    Installs(u64),
}

/// The installs seen while waiting.
#[derive(Clone, Copy, Debug)]
struct Install {
    /// One goes on.
    on: bool,
    /// When one was last seen going on.
    seen: Instant,
    /// When it last showed that it moves, and what Steam had read and written by then.
    alive: Instant,
    disk: u64,
}

/// Steam read or wrote this much more: its install moves (not only its logs and caches).
const MOVED: u64 = 16 << 20;

impl IdleWatch {
    pub fn new(now: Instant) -> IdleWatch {
        IdleWatch { since: now, last_change: now, last: None, worked: None, install: None }
    }

    /// Steam is working on something now (a game's setup step, shaders): not idle yet.
    pub fn busy(&mut self, now: Instant) {
        self.last_change = now;
        self.worked = Some(now);
    }

    pub fn poll(&mut self, now: Instant, t: &SteamTiming, sig: LogSig, pending: &[u32], updates: Updates) -> Idle {
        let logged = self.last.as_ref().is_some_and(|l| *l != sig);
        if logged {
            self.last_change = now;
        }
        self.last = Some(sig);
        if let Updates::Installs(disk) = updates {
            let new = Install { on: true, seen: now, alive: now, disk };
            let i = self.install.get_or_insert(new);
            if !i.on || logged || disk.abs_diff(i.disk) >= MOVED {
                *i = new;
            }
            if now.saturating_duration_since(i.alive) < t.stuck {
                i.seen = now;
                return Idle::Wait;
            }
        } else if let Some(i) = &mut self.install {
            i.on = false;
            let soon = now.saturating_duration_since(i.seen) < t.after_install;
            if soon && updates == Updates::Next && now.saturating_duration_since(i.alive) < t.stuck {
                i.seen = now;
            }
        }
        if self.install.is_some_and(|i| now.saturating_duration_since(i.seen) < t.after_install) {
            return Idle::Wait;
        }
        let waited = now.saturating_duration_since(self.since);
        let quiet = now.saturating_duration_since(self.last_change) >= t.quiet;
        if waited >= t.min_wait && pending.is_empty() && quiet && !matches!(updates, Updates::Installs(_)) {
            return Idle::Ready;
        }
        // A sync, a setup step or shaders have their time after an install too, also with a moment
        // between two of them; downloads don't.
        if !pending.is_empty() {
            self.worked = Some(now);
        }
        let works = self.worked.is_some_and(|w| now.saturating_duration_since(w) < t.quiet);
        let from = self.install.filter(|_| works).map_or(self.since, |i| i.seen.max(self.since));
        if now.saturating_duration_since(from) >= t.max_wait {
            return Idle::TimedOut;
        }
        Idle::Wait
    }
}

// ---------------------------------------------------------------------------------------------
// The launch side

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What Steam does this moment (one /proc scan).
pub fn look() -> State {
    let procs = super::track::read_procs(true);
    // Unit tests never read the user's own record.
    let rec = if cfg!(test) { None } else { read_record(&record_path(&crate::config::Paths::detect().cache_dir)) };
    let live = procs.iter().filter(|p| !p.zombie);
    let live = live.filter_map(|p| Some((SteamPid { pid: p.pid, start: p.start }, p.cmdline.as_deref()?)));
    closing::state(live, rec.as_ref(), now_unix())
}

/// Whether a launch goes through the Steam client (its own command, or a link the desktop hands
/// to it).
pub fn is_through_client(r: &super::Resolved) -> bool {
    use super::ResolvedKind::{Steam, SteamShortcut};
    steam_args_at(&r.program, &r.args).is_some() || matches!(r.kind, Steam { .. } | SteamShortcut { .. })
}

/// How a `Launcher`'s launches see Steam.
#[derive(Clone)]
pub struct Eyes {
    /// What Steam does now (tests put their own answer here).
    pub look: Arc<dyn Fn() -> State + Send + Sync>,
    /// The last Steam started here (its first process): it counts as starting before its
    /// processes can be told, so several games never start one each. Held while one is started.
    pub started: Arc<Mutex<Option<(SteamPid, Instant)>>>,
}

/// How long a Steam started here counts as starting before its processes can be told. Later, one
/// whose first process is still there without them is on its way out.
const STARTING: Duration = Duration::from_secs(20);

/// The Steam last started here ([`Eyes::started`]) is still starting.
pub fn is_starting(last: Option<(SteamPid, Instant)>) -> bool {
    last.is_some_and(|(p, at)| {
        at.elapsed() < STARTING && crate::procfs::is_same_live(Path::new("/proc"), p.pid, p.start)
    })
}

impl Default for Eyes {
    fn default() -> Eyes {
        Eyes { look: Arc::new(look), started: Default::default() }
    }
}

/// For a Steam client command when Steam isn't running: the same command starting it quietly.
pub fn quiet_start(r: &super::Resolved) -> Option<super::Resolved> {
    let args = with_silent(&r.program, &r.args)?;
    Some(super::Resolved { args, ..r.clone() })
}

/// The record for a cold start through `program` by the launch tagged `tag`.
pub fn new_record(program: &str, tag: &str, home: Option<&Path>, now_unix: u64) -> SteamStarted {
    let flatpak = base_name(program) == "flatpak";
    let logs = home.and_then(|h| logs_dir(h, flatpak));
    SteamStarted {
        game_tag: tag.to_string(),
        flatpak,
        cloud_offset: logs.as_deref().map(cloud_log_len).unwrap_or(0),
        logs,
        pids: vec![],
        started_at: now_unix,
        closing: None,
    }
}

/// Remember that Lodestar starts Steam for the launch `tag` (never in unit tests).
pub fn note_cold_start(program: &str, tag: &str) {
    if cfg!(test) {
        return;
    }
    let rec = new_record(program, tag, dirs::home_dir().as_deref(), now_unix());
    let path = record_path(&crate::config::Paths::detect().cache_dir);
    match write_record(&path, &rec) {
        Ok(()) => log::info!("Steam isn't running: starting it quietly for this game (recorded in {})", path.display()),
        Err(e) => log::warn!("couldn't record that Lodestar starts Steam: {e:#}"),
    }
}

/// Run `steam -shutdown` in the background (never in unit tests).
pub fn shutdown(flatpak: bool) {
    if cfg!(test) {
        return;
    }
    let (program, args) = shutdown_argv(flatpak);
    let mut cmd = std::process::Command::new(&program);
    cmd.args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env_remove(super::track::TAG_VAR);
    match cmd.spawn() {
        Ok(mut child) => {
            log::info!("asked Steam to quit ({program} {})", args.join(" "));
            let _ = std::thread::Builder::new().name("steam-shutdown".into()).spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => log::warn!("couldn't run {program} -shutdown: {e}"),
    }
}

pub mod closing;
pub mod installs;
pub mod logs;
pub mod quiet;
pub mod windows;
mod x11;

#[cfg(test)]
mod tests;
