//! Session tracking for launched games: one monitor thread that polls /proc only while
//! something is tracked, plus one blocked waiter thread per spawned child (reaps it, costs nothing).

use super::pause::{self, Frozen, PauseError};
use super::spawn::SpawnJob;
use super::steam::{SteamPid, closing};
use super::{LaunchEvent, SteamStep};
use crate::model::GameId;
pub use crate::procfs::{ProcInfo, boot_time, clock_ticks, read_procs, read_procs_in, started_ago};
use crate::procfs::{env_entries, read_environ, read_stat};
#[cfg(test)]
pub(crate) use crate::procfs::{fake, parse_stat};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Running while any process in the child's session / process group (or a descendant we saw)
    /// exists. Handles launchers that fork the game and exit (wine, proton, umu, scripts).
    Session,
    /// Running while Steam's reaper (`SteamLaunch … AppId=<appid>`) exists.
    Steam { appid: u32 },
    /// Only the started process itself (TrackingMode::Process).
    Process,
    /// Running while the session runs or any process started since the launch has its
    /// executable, working directory or program path inside the install folder (launchers that
    /// hand off to the real game; TrackingMode::Folder). The folder comes with `Msg::Track`.
    Folder,
    /// Like `Folder`, but ONLY processes inside the install folder count, never the launch's own
    /// session: games started through a store client that stays open (Battle.net, EA app,
    /// Ubisoft Connect …). The game is over when nothing runs from its folder, even though the
    /// client keeps running, and Stop closes just the game (found testing Brawlhalla through
    /// Ubisoft Connect on a real machine).
    GameFolder,
    /// Only reap the child (xdg-open, TrackingMode::None).
    Untracked,
}

pub enum Msg {
    Track {
        id: GameId,
        child: Child,
        mode: Mode,
        log: PathBuf,
        /// Value of TAG_VAR in the launched process' environment.
        tag: String,
        /// Install folder for `Mode::Folder`.
        folder: Option<PathBuf>,
        /// The launcher already sent `Started` (the game runs from the moment it is spawned);
        /// otherwise the monitor sends it once it sees the game.
        announced: bool,
        /// The launched program is a helper that may give up ([`EXIT_GAVE_UP`]).
        helper: bool,
        /// Heroic starts the game: what it runs to set the game up isn't the game.
        heroic: bool,
        /// `Mode::Steam`.
        steam: Option<SteamFollow>,
    },
    /// Follow a game that was already running when Lodestar started (see [`find_running`]):
    /// there is no child to reap and no session id to match, only the processes found.
    Adopt(Adopt),
    Stop {
        id: GameId,
    },
    /// Pause game (`pause: true`, SIGSTOP to everything Stop would signal) or continue it
    /// (SIGCONT). The answer comes on `reply`.
    Pause {
        id: GameId,
        pause: bool,
        reply: Sender<Result<(), PauseError>>,
    },
    /// Continue every paused game (Lodestar quits); `reply` once done.
    ResumeAll {
        reply: Sender<()>,
    },
    ChildExited {
        token: u64,
        status: Option<ExitStatus>,
    },
}

/// What the monitor needs to follow a launch through Steam until its game runs.
pub struct SteamFollow {
    /// Steam's logs, from where they ended before the launch command ran ([`steam_log_tail`]).
    pub(super) logs: super::steam::logs::Tail,
    /// This launch started Steam.
    pub(super) starts: bool,
    /// The clients that ran when it was sent: it went to them.
    pub(super) clients: Vec<SteamPid>,
    /// The same launch, sent once more when that client goes before the game came.
    pub(super) again: Option<Box<SpawnJob>>,
}

/// What the monitor needs to follow an adopted game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adopt {
    pub id: GameId,
    /// `Session` (follow the tagged processes and their children), `Process` (only the launch's
    /// first process, as `TrackingMode::Process` does), `Folder` / `GameFolder` (also / only the
    /// install folder) or `Steam` (the reaper).
    pub mode: Mode,
    /// TAG_VAR value to keep following (empty for Steam).
    pub tag: String,
    pub folder: Option<PathBuf>,
    /// (pid, start) of the game's processes found.
    pub known: HashSet<(i32, u64)>,
    /// Earliest start of those (clock ticks since boot): only processes started since then can
    /// belong to the game (folder matches, tags).
    pub since: u64,
    /// How long ago the game started, in awake time (playtime counts from then).
    pub age: Duration,
}

/// A launch helper's exit code for "gave up: the game won't start" (`lodestar --epic-launch`),
/// its last line saying why in plain words. A launch followed by the game's folder ends at once
/// with that, instead of waiting for a game that won't come.
pub(crate) const EXIT_GAVE_UP: i32 = 3;

/// A game counts as "failed" when its command exits non-zero this soon.
pub(super) const FAIL_WINDOW: Duration = Duration::from_secs(10);
/// A command that ends with an error this soon after the launch says that the game didn't work
/// (`LaunchEvent::EndedInError`), not that the player closed it.
pub(super) const EARLY: Duration = Duration::from_secs(120);

/// Where a launch through Steam went, until its game runs.
#[derive(Default)]
struct Sent {
    /// As in [`SteamFollow`].
    starts: bool,
    clients: Vec<SteamPid>,
    again: Option<Box<SpawnJob>>,
    /// Steam asked the player something.
    asked: bool,
    /// A client was seen, and since when none is there, or only another.
    seen: bool,
    gone: Option<Instant>,
    another: Option<Instant>,
    /// To be sent again now.
    lost: bool,
}

/// What became of the client a launch went to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Client {
    There,
    /// Another one runs instead.
    Replaced,
    /// No Steam runs any more, nor starts.
    Gone,
}

struct Entry {
    token: u64,
    id: GameId,
    mode: Mode,
    /// Session id / process group id of the child (== its pid thanks to setsid()).
    sid: i32,
    /// Start time of the child, to notice its pid (== sid) being reused after it exited.
    child_start: Option<u64>,
    /// The session id now belongs to someone else: follow only known processes.
    sid_reused: bool,
    child_done: Option<Option<ExitStatus>>,
    created: Instant,
    started: Option<Instant>,
    /// (pid, starttime) of processes seen belonging to the game.
    known: HashSet<(i32, u64)>,
    /// Steam reaper pids last seen.
    reapers: Vec<i32>,
    /// When a started Steam game's reapers last disappeared (see STEAM_GRACE).
    gone_since: Option<Instant>,
    /// `TAG_VAR=<tag>` marks every process of this launch (inherited environment).
    tag: String,
    /// (pid, start) of processes whose environment was checked and did not carry the tag.
    untagged: HashSet<(i32, u64)>,
    log: PathBuf,
    stopping: bool,
    /// When Stop first sent SIGTERM; asking again a while after that sends SIGKILL.
    term_sent: Option<Instant>,
    /// (pid, start) of processes already sent SIGTERM (each is asked once, see `term_wave`).
    termed: HashSet<(i32, u64)>,
    /// SIGKILL already sent by the automatic escalation.
    killed: bool,
    /// `Mode::Folder`: the install folder and what is known about processes in it.
    folder: Option<PathBuf>,
    /// (pid, start) of processes found inside / outside the folder (each looked at once).
    in_folder: HashSet<(i32, u64)>,
    not_in_folder: HashSet<(i32, u64)>,
    /// A process inside the folder was seen at some point.
    folder_seen: bool,
    /// Picked up already running (`Msg::Adopt`): no child of ours, only `known` processes.
    adopted: bool,
    /// Paused now (Pause game): what was stopped.
    paused: Option<Frozen>,
    /// Time spent paused in earlier pauses (play time leaves it out).
    paused_total: Duration,
    /// Our child is a launch helper that says when it gives up ([`EXIT_GAVE_UP`]).
    helper: bool,
    /// Heroic starts the game ([`super::heroic::is_setup_step`]).
    heroic: bool,
    /// `Mode::Steam` before the game started: what Steam was last seen doing for it.
    step: Option<SteamStep>,
    /// `Mode::Steam`: Steam's logs, followed from the launch on, and what they said so far.
    steam_logs: Option<super::steam::logs::Tail>,
    steam_said: super::steam::logs::Launch,
    /// `Mode::Steam`: the client the launch went to.
    sent: Sent,
    /// `Mode::Steam`: when Steam's current step began (its progress within it doesn't count).
    step_since: Option<Instant>,
    /// When Steam was last seen preparing the game (the wait for it counts from then); once the
    /// game started, when Steam was last seen starting it again (its setup step, then shaders).
    busy_at: Option<Instant>,
}

/// A second stop request at least this long after the SIGTERM escalates to SIGKILL (a quick
/// double press doesn't).
const KILL_AFTER: Duration = Duration::from_secs(3);

/// How long to wait for a game started through a store client (Battle.net, EA, Ubisoft …) to
/// appear: the client may update, ask for a login, or need the user to press Play.
pub(crate) const CLIENT_GAME_WAIT: Duration = Duration::from_secs(600);

/// After Stop, anything of the game still alive this long after the first SIGTERM gets SIGKILL
/// without the user having to press Stop again (Wine's winedevice.exe ignores SIGTERM once its
/// wineserver is gone — found stopping a Proton game).
const AUTO_KILL_AFTER: Duration = Duration::from_secs(6);

/// After Stop, every process of the game not asked yet is asked to quit this long after the
/// first SIGTERM: a game process whose child ignores SIGTERM, or that keeps starting new ones
/// (Chromium and Electron helpers, a script looping on `sleep`), never runs out of children,
/// and should still get its chance to save before [`AUTO_KILL_AFTER`].
const ASK_ALL_AFTER: Duration = Duration::from_secs(3);

/// Environment variable set on every launched game; its value identifies the launch.
/// Wine/Proton put the game and wineserver in sessions of their own, reparented away from the
/// launcher, so session and parent links alone lose them (found launching a Proton game
/// directly: Stop ended the launcher while the game kept running).
pub const TAG_VAR: &str = "LODESTAR_GAME_TAG";

/// Some games restart themselves through Steam, and a launcher of theirs can hand over to the
/// game through it. So a Steam game only counts as exited once no reaper for its AppId has been
/// seen for this long. Found on a real launch: CHRONO TRIGGER's first reaper ended after ~14 s,
/// the game itself started a few seconds later. (Steam's setup step for a game, its install
/// scripts, also runs under the game's AppId; it is told apart by its command,
/// [`is_setup_step`], and never counts as the game.)
#[cfg(not(test))]
const STEAM_GRACE: Duration = Duration::from_secs(30);
#[cfg(test)]
const STEAM_GRACE: Duration = Duration::from_secs(2);

/// How long Steam's question for the player keeps a launch waiting (Steam logs nothing when the
/// player dismisses it); then the usual wait for Steam applies.
const STEAM_QUESTION_WAIT: Duration = Duration::from_secs(15 * 60);
/// The same for Steam downloading what the game needs, or checking its files.
const STEAM_DOWNLOAD_WAIT: Duration = Duration::from_secs(2 * 60 * 60);

/// No Steam runs this long after one did: it is gone. (One that restarts itself to update leaves
/// its script running meanwhile.)
#[cfg(not(test))]
const STEAM_GONE: Duration = Duration::from_secs(5);
#[cfg(test)]
const STEAM_GONE: Duration = Duration::from_secs(1);
/// The same when none was seen since the launch: one that starts may not be told at first.
const STEAM_NEVER: Duration = Duration::from_secs(20);

/// How long the Starting line says Steam couldn't start the game before the launch ends.
const STEAM_FAILED_SHOWN: Duration = Duration::from_secs(8);

/// `Mode::Folder`: the game only counts as exited once nothing of it (session or folder) has
/// been seen for this long, so a launcher that hands off to the game through some other process
/// (a service, a restart) isn't taken for the end of the session.
#[cfg(not(test))]
const FOLDER_GRACE: Duration = Duration::from_secs(10);
#[cfg(test)]
const FOLDER_GRACE: Duration = Duration::from_secs(1);

impl Entry {
    /// Session/process-group id to match, unless it was reused.
    fn session(&self) -> Option<i32> {
        (!self.sid_reused).then_some(self.sid)
    }

    /// Time spent paused by `now` (earlier pauses and the one going on).
    fn paused_for(&self, now: Instant) -> Duration {
        pause::paused_for(self.paused_total, self.paused.as_ref(), now)
    }

    /// Seconds played in `ran`, the session's length up to `end` (when its last process went):
    /// paused time left out, a pause going on counted only up to `end`, so a game that ended
    /// while paused isn't short of the grace period after it.
    fn played_secs(&self, ran: Duration, end: Instant) -> u64 {
        ran.saturating_sub(self.paused_for(end)).as_secs_f64().round() as u64
    }
}

pub fn spawn(ctx: egui::Context, ev_tx: Sender<LaunchEvent>, every: Duration, steam_timeout: Duration) -> Sender<Msg> {
    let (tx, rx) = unbounded();
    let tx2 = tx.clone();
    let r = std::thread::Builder::new()
        .name("launch-monitor".into())
        .spawn(move || Monitor { ctx, ev_tx, tx: tx2, every, steam_timeout, entries: vec![], next_token: 1 }.run(rx));
    if let Err(e) = r {
        log::error!("couldn't start the launch monitor thread: {e}");
    }
    tx
}

struct Monitor {
    ctx: egui::Context,
    ev_tx: Sender<LaunchEvent>,
    tx: Sender<Msg>,
    every: Duration,
    steam_timeout: Duration,
    entries: Vec<Entry>,
    next_token: u64,
}

impl Monitor {
    fn run(mut self, rx: Receiver<Msg>) {
        let mut last_scan = Instant::now();
        loop {
            let msg = if self.entries.is_empty() {
                // Nothing tracked: sleep until the next launch.
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return self.resume_all(),
                }
            } else {
                let wait = (last_scan + self.every).saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return self.resume_all(),
                }
            };
            let mut scan_now = false;
            if let Some(m) = msg {
                scan_now = self.handle(m);
            }
            if !self.entries.is_empty() && (scan_now || last_scan.elapsed() >= self.every) {
                self.scan();
                last_scan = Instant::now();
            }
        }
    }

    /// Returns true when a scan should happen right away.
    fn handle(&mut self, m: Msg) -> bool {
        match m {
            Msg::Track { id, mut child, mode, log, tag, folder, announced, helper, heroic, steam } => {
                let steam = steam.filter(|_| matches!(mode, Mode::Steam { .. }));
                let (steam_logs, sent) = match steam {
                    Some(SteamFollow { logs, starts, clients, again }) => {
                        (Some(logs), Sent { starts, clients, again, ..Default::default() })
                    }
                    None => Default::default(),
                };
                let token = self.next_token;
                self.next_token += 1;
                let sid = child.id() as i32;
                let tx = self.tx.clone();
                let waiter = std::thread::Builder::new().name(format!("reap-{sid}")).spawn(move || {
                    let status = child.wait().ok();
                    let _ = tx.send(Msg::ChildExited { token, status });
                });
                if let Err(e) = waiter {
                    log::warn!("couldn't start a waiter thread: {e}");
                }
                if mode == Mode::Untracked {
                    return false;
                }
                // Relaunching the same game while it runs: follow the newest session.
                self.entries.retain(|e| e.id != id);
                self.entries.push(Entry {
                    token,
                    id,
                    mode,
                    sid,
                    child_start: read_stat(sid).map(|p| p.start),
                    sid_reused: false,
                    child_done: None,
                    created: Instant::now(),
                    started: None,
                    known: HashSet::new(),
                    reapers: vec![],
                    gone_since: None,
                    tag,
                    untagged: HashSet::new(),
                    log,
                    stopping: false,
                    term_sent: None,
                    termed: HashSet::new(),
                    killed: false,
                    folder,
                    in_folder: HashSet::new(),
                    not_in_folder: HashSet::new(),
                    folder_seen: false,
                    adopted: false,
                    paused: None,
                    paused_total: Duration::ZERO,
                    helper,
                    heroic,
                    step: None,
                    busy_at: None,
                    steam_logs,
                    steam_said: Default::default(),
                    sent,
                    step_since: None,
                });
                if announced && let Some(e) = self.entries.last_mut() {
                    e.started = Some(e.created);
                }
                true
            }
            Msg::Adopt(a) => {
                if self.entries.iter().any(|e| e.id == a.id) {
                    log::info!("game {} is already followed; not adopting it again", a.id);
                    return false;
                }
                let token = self.next_token;
                self.next_token += 1;
                self.entries.push(adopted_entry(token, a, Instant::now()));
                true
            }
            Msg::Pause { id, pause, reply } => {
                let answer = match self.entries.iter_mut().find(|e| e.id == id) {
                    None => Err(PauseError::NotRunning),
                    Some(e) if pause => pause_entry(e),
                    Some(e) => {
                        resume_entry(e);
                        Ok(())
                    }
                };
                let _ = reply.send(answer);
                false
            }
            Msg::ResumeAll { reply } => {
                self.resume_all();
                let _ = reply.send(());
                false
            }
            Msg::ChildExited { token, status } => {
                let Some(e) = self.entries.iter_mut().find(|e| e.token == token) else {
                    return false;
                };
                e.child_done = Some(status);
                if let (Mode::Steam { .. }, Some(st)) = (e.mode, status)
                    && !st.success()
                {
                    log::warn!("steam command for game {} exited with {st}", e.id);
                }
                matches!(e.mode, Mode::Session | Mode::Process | Mode::Folder | Mode::GameFolder)
            }
            Msg::Stop { id } => {
                let Some(i) = self.entries.iter().position(|e| e.id == id) else {
                    return false;
                };
                if matches!(self.entries[i].mode, Mode::Steam { .. }) && self.entries[i].started.is_none() {
                    // Still waiting for Steam (updates, login …): just stop waiting.
                    self.entries.remove(i);
                    self.emit(LaunchEvent::Exited { id, secs: 0 });
                    return false;
                }
                // A paused game is continued first: it can only quit (and save) running.
                resume_entry(&mut self.entries[i]);
                let procs = read_procs(matches!(self.entries[i].mode, Mode::Steam { .. }));
                if matches!(self.entries[i].mode, Mode::Folder | Mode::GameFolder) {
                    let e = &mut self.entries[i];
                    let alive = folder_procs(e, &procs, Path::new("/proc"));
                    e.reapers = alive;
                }
                let e = &mut self.entries[i];
                let sig = match e.term_sent {
                    Some(t) if t.elapsed() >= KILL_AFTER => libc::SIGKILL,
                    Some(_) => return false, // just asked; give it time
                    None => libc::SIGTERM,
                };
                e.stopping = true;
                e.term_sent.get_or_insert_with(Instant::now);
                if sig == libc::SIGKILL {
                    kill_entry(e, &procs);
                } else {
                    term_wave(e, &procs, Ask::Leaves);
                }
                // Still waiting for a store client (login, update …): end the launch's own helper
                // (`lodestar --client-launch …`) too, or it would hand the client the request
                // later (one game at a time switched to another game meanwhile). Only that
                // process: the client it started runs in a process group of its own and stays.
                end_waiting_helper(e, sig);
                true
            }
        }
    }

    /// Continue every paused game (Lodestar quits, or the monitor's channel closed).
    fn resume_all(&mut self) {
        for e in &mut self.entries {
            resume_entry(e);
        }
    }

    fn emit(&self, ev: LaunchEvent) {
        let _ = self.ev_tx.send(ev);
        self.ctx.request_repaint();
    }

    fn scan(&mut self) {
        let want_cmdline = self.entries.iter().any(|e| matches!(e.mode, Mode::Steam { .. }));
        let procs = read_procs(want_cmdline);
        // Tests' made-up Steam is never the one that may run on this computer.
        #[cfg(test)]
        let procs = no_real_steam(procs);
        let mut events = vec![];
        let timeout = self.steam_timeout;
        let now = Instant::now();
        self.entries.retain_mut(|e| {
            let done = match e.mode {
                Mode::Session => update_session(e, &procs, &mut events),
                Mode::Process => update_process(e, &procs, &mut events),
                Mode::Folder | Mode::GameFolder => update_folder(e, &procs, &mut events, now, timeout),
                Mode::Steam { appid } => update_steam(e, appid, &procs, &mut events, now, timeout),
                Mode::Untracked => true,
            };
            if done {
                // Ended while paused (killed from outside, or its first process gone in
                // `Process` tracking): nothing of it is left stopped.
                resume_entry(e);
            }
            if !done && e.stopping && !e.killed {
                if e.term_sent.is_some_and(|t| t.elapsed() >= AUTO_KILL_AFTER) {
                    log::info!("game {} ignored the stop request; killing what is left", e.id);
                    e.killed = true;
                    kill_entry(e, &procs);
                } else if e.term_sent.is_some_and(|t| t.elapsed() >= ASK_ALL_AFTER) {
                    term_wave(e, &procs, Ask::All);
                } else {
                    // Wrappers whose game has gone but that stay are asked in turn.
                    term_wave(e, &procs, Ask::Leaves);
                }
            }
            !done
        });
        for ev in events {
            self.emit(ev);
        }
        let lost = self.entries.iter_mut().filter(|e| e.sent.lost);
        let again: Vec<_> = lost.filter_map(|e| Some((e.id, e.sent.again.take()?))).collect();
        for (id, job) in again {
            self.send_again(id, *job);
        }
    }

    /// The Steam that the launch of `id` went to is gone before the game came: once more, which
    /// starts Steam if none runs. Followed as a new launch, that isn't sent again.
    fn send_again(&mut self, id: GameId, job: SpawnJob) {
        log::info!("game {id}: the Steam it was sent to has closed; asking Steam again");
        self.emit(LaunchEvent::Preparing { id, step: None });
        let (tx, rx) = unbounded();
        match job.spawn(&tx) {
            // Taken in here, not queued: a Stop that waits in the queue is for this one too.
            Ok(()) => rx.try_iter().for_each(|m| {
                self.handle(m);
            }),
            Err(e) => {
                self.entries.retain(|x| x.id != id);
                self.emit(LaunchEvent::Failed { id, error: format!("{e:#}") });
                self.emit(LaunchEvent::Exited { id, secs: 0 });
            }
        }
    }
}

/// `path` with the home directory shown as `~` (shorter toasts).
pub(super) fn tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Returns true when the session is over.
fn update_session(e: &mut Entry, procs: &[ProcInfo], events: &mut Vec<LaunchEvent>) -> bool {
    if !e.sid_reused
        && e.child_done.is_some()
        && let Some(start) = e.child_start
        && procs.iter().any(|p| p.pid == e.sid && p.start != start)
    {
        e.sid_reused = true;
    }
    adopt_tagged(e, procs, Path::new("/proc"));
    let alive = session_members(e.session(), &e.known, procs);
    e.known = alive.iter().map(|p| (p.pid, p.start)).collect();
    if !alive.is_empty() {
        return false;
    }
    let Some(status) = e.child_done else {
        // The child is gone from /proc listings only as a zombie; wait for its waiter thread.
        return false;
    };
    finish_entry(e, status, e.created.elapsed(), Instant::now(), events);
    true
}

/// The session is over: `Failed` first when the command failed right away, then `Exited`.
fn finish_entry(e: &Entry, status: Option<ExitStatus>, ran: Duration, end: Instant, events: &mut Vec<LaunchEvent>) {
    let secs = e.played_secs(ran, end);
    if let Some(st) = status
        && !st.success()
        && !e.stopping
        && e.created.elapsed() < FAIL_WINDOW
    {
        let how = match st.code() {
            Some(c) => format!("exited with code {c}"),
            None => format!("{st}"),
        };
        let tail = log_tail(&e.log).map(|t| format!(": {t}")).unwrap_or_default();
        events.push(LaunchEvent::Failed {
            id: e.id,
            error: format!("{how}{tail} (log: {})", tilde(&e.log, dirs::home_dir().as_deref())),
        });
    } else if ended_in_error(e, e.created.elapsed()) {
        events.push(LaunchEvent::EndedInError { id: e.id });
    }
    events.push(LaunchEvent::Exited { id: e.id, secs });
}

/// Whether the launch's command ended with an error by itself, `after` it was started.
fn ended_in_error(e: &Entry, after: Duration) -> bool {
    !e.stopping && after < EARLY && e.child_done.flatten().is_some_and(|st| !st.success())
}

/// `Mode::Process`: over when the started process is (an adopted one: when its known process,
/// the launch's first one, is gone; leftovers it started don't count, as for a launch).
fn update_process(e: &mut Entry, procs: &[ProcInfo], events: &mut Vec<LaunchEvent>) -> bool {
    if e.adopted && procs.iter().any(|p| !p.zombie && e.known.contains(&(p.pid, p.start))) {
        return false;
    }
    let Some(status) = e.child_done else {
        return false;
    };
    finish_entry(e, status, e.created.elapsed(), Instant::now(), events);
    true
}

/// `Mode::Folder`: running while the launch's session or anything inside the install folder
/// runs. Returns true when the session is over.
fn update_folder(
    e: &mut Entry,
    procs: &[ProcInfo],
    events: &mut Vec<LaunchEvent>,
    now: Instant,
    timeout: Duration,
) -> bool {
    if !e.sid_reused
        && e.child_done.is_some()
        && let Some(start) = e.child_start
        && procs.iter().any(|p| p.pid == e.sid && p.start != start)
    {
        e.sid_reused = true;
    }
    adopt_tagged(e, procs, Path::new("/proc"));
    let session = session_members(e.session(), &e.known, procs);
    e.known = session.iter().map(|p| (p.pid, p.start)).collect();
    let in_folder = folder_procs(e, procs, Path::new("/proc"));
    let game_only = e.mode == Mode::GameFolder;
    let alive = !in_folder.is_empty() || (!game_only && !session.is_empty());
    e.reapers = in_folder;
    if alive {
        e.gone_since = None;
        // Not announced by the launcher (started through Steam …): the game is up once
        // something of it shows up in its folder.
        if e.started.is_none() && !e.reapers.is_empty() {
            e.started = Some(now);
            events.push(LaunchEvent::Started { id: e.id });
        }
        return false;
    }
    match e.started {
        Some(t) => {
            // The launcher's own process may still be a zombie waiting for its waiter thread.
            // (Not for a store client: it stays open after the game.)
            if e.child_done.is_none() && !game_only {
                return false;
            }
            let gone = *e.gone_since.get_or_insert(now);
            if !e.stopping && now.duration_since(gone) < FOLDER_GRACE {
                return false;
            }
            let status = e.child_done.flatten();
            // Only a launch that never got as far as the folder can have failed.
            let status = if e.folder_seen { None } else { status };
            if e.helper && !e.stopping {
                end_waiting_helper(e, libc::SIGTERM);
            }
            finish_entry(e, status, gone.saturating_duration_since(t), gone, events);
            true
        }
        None => {
            if game_only
                && e.helper
                && !e.stopping
                && !e.folder_seen
                && let Some(Some(st)) = e.child_done
                && st.code() == Some(EXIT_GAVE_UP)
            {
                let why = log_tail(&e.log).unwrap_or_else(|| "the game couldn't be started".into());
                log::info!("the launch helper of game {} gave up: {why}", e.id);
                events.push(LaunchEvent::Failed { id: e.id, error: why });
                events.push(LaunchEvent::Exited { id: e.id, secs: 0 });
                return true;
            }
            // A store client may need the user to press Play (Battle.net ignores launch
            // requests in some versions), log in or update first: give it longer.
            let timeout = if game_only { timeout.max(CLIENT_GAME_WAIT) } else { timeout };
            if e.stopping || now.duration_since(e.created) > timeout {
                log::info!("game {} never showed up in its folder; no longer tracking it", e.id);
                // A helper still waiting then would go on for a launch no one follows.
                if e.helper && !e.stopping {
                    end_waiting_helper(e, libc::SIGTERM);
                }
                events.push(LaunchEvent::Exited { id: e.id, secs: 0 });
                true
            } else {
                false
            }
        }
    }
}

/// End the launch's own helper (`lodestar --client-launch …`, `--epic-launch …`) while it still
/// waits for the game: only that process, never the store client it started (that runs in a
/// process group of its own and stays). An Epic helper (`e.helper`) goes with its launch
/// even after the game was seen: one that hasn't seen it yet would show the launcher or send
/// the link again for a game already over.
fn end_waiting_helper(e: &Entry, sig: i32) {
    if e.mode == Mode::GameFolder
        && (e.started.is_none() || e.helper)
        && e.child_done.is_none()
        && !e.sid_reused
        && e.child_start.is_some()
        && read_stat(e.sid).is_some_and(|p| Some(p.start) == e.child_start && !p.zombie)
    {
        log::info!("ending the launch helper of game {} (pid {})", e.id, e.sid);
        // SAFETY: kill(2) on our own child, checked to be the same process above.
        unsafe { libc::kill(e.sid, sig) };
    }
}

/// Live processes started since the launch whose executable, working directory or program path
/// (argv[0], also Wine's `Z:\…` form) is inside the entry's folder. Each process is looked at
/// once (a few readlinks), so this stays cheap while a game runs.
fn folder_procs(e: &mut Entry, procs: &[ProcInfo], proc_root: &Path) -> Vec<i32> {
    let Some(dir) = e.folder.clone() else {
        return vec![];
    };
    let since = e.child_start.unwrap_or(0);
    let present: HashSet<(i32, u64)> = procs.iter().map(|p| (p.pid, p.start)).collect();
    e.in_folder.retain(|k| present.contains(k));
    e.not_in_folder.retain(|k| present.contains(k));
    let me = std::process::id() as i32;
    let mut out = vec![];
    for p in procs {
        let key = (p.pid, p.start);
        if p.zombie || p.start < since || p.pid == me {
            continue;
        }
        if e.in_folder.contains(&key) {
            out.push(p.pid);
            continue;
        }
        if e.not_in_folder.contains(&key) {
            continue;
        }
        if runs_from(proc_root, p.pid, None, &dir) {
            // Not remembered: the same process may become the game.
            if e.heroic && is_heroic_setup(proc_root, p.pid) {
                continue;
            }
            e.in_folder.insert(key);
            e.folder_seen = true;
            out.push(p.pid);
        } else {
            e.not_in_folder.insert(key);
        }
    }
    out
}

fn is_heroic_setup(proc_root: &Path, pid: i32) -> bool {
    let cmdline = std::fs::read(proc_root.join(pid.to_string()).join("cmdline")).unwrap_or_default();
    let words: Vec<String> =
        cmdline.split(|&c| c == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    super::heroic::is_setup_step(read_environ(proc_root, pid).as_deref(), &words)
}

/// Process `pid`'s executable, working directory or program path (argv[0], also Wine's `Z:\…`
/// form) is inside `dir` (a few readlinks). `cmdline`: the process' command line when already
/// read (else it is read here).
pub(super) fn runs_from(proc_root: &Path, pid: i32, cmdline: Option<&[String]>, dir: &Path) -> bool {
    let base = proc_root.join(pid.to_string());
    let inside = |l: Option<PathBuf>| l.is_some_and(|l| is_inside(&l, dir));
    let argv0 = || match cmdline {
        Some(c) => unix_path_of(c.first()?),
        None => {
            let b = std::fs::read(base.join("cmdline")).ok()?;
            let first = b.split(|&c| c == 0).next()?;
            unix_path_of(&String::from_utf8_lossy(first))
        }
    };
    inside(std::fs::read_link(base.join("exe")).ok())
        || inside(std::fs::read_link(base.join("cwd")).ok())
        || inside(argv0())
}

/// `path` is `dir` or below it (component-wise, so `/games/foo2` isn't inside `/games/foo`).
pub(super) fn is_inside(path: &Path, dir: &Path) -> bool {
    !dir.as_os_str().is_empty() && dir != Path::new("/") && path.starts_with(dir)
}

/// A program path from argv[0]: absolute Unix paths as they are, Wine's `Z:\path\game.exe`
/// mapped back to `/path/game.exe`; anything else (relative, other drives) is None.
pub(super) fn unix_path_of(s: &str) -> Option<PathBuf> {
    if s.starts_with('/') {
        return Some(PathBuf::from(s));
    }
    let rest = s.strip_prefix("Z:").or_else(|| s.strip_prefix("z:"))?;
    let p = rest.replace('\\', "/");
    p.starts_with('/').then(|| PathBuf::from(p))
}

fn update_steam(
    e: &mut Entry,
    appid: u32,
    procs: &[ProcInfo],
    events: &mut Vec<LaunchEvent>,
    now: Instant,
    timeout: Duration,
) -> bool {
    let needle = format!("AppId={appid}");
    e.reapers = procs
        .iter()
        .filter(|p| !p.zombie && p.cmdline.as_ref().is_some_and(|c| is_reaper_for(c, &needle)))
        .map(|p| p.pid)
        .collect();
    if e.started.is_none() && e.reapers.is_empty() {
        // Not started yet: what Steam does for the game meanwhile (said when it changes), from
        // its logs when it wrote about the game, else from its processes. The wait goes on while
        // Steam does something: a new line about the game, its setup step or shaders running, an
        // update, or a question waiting for the player.
        let said = e.steam_logs.as_mut().map(|t| t.read(appid)).unwrap_or_default();
        let heard = !said.is_empty();
        for s in said {
            e.sent.asked |= matches!(s, super::steam::logs::Said::Asks(_));
            e.steam_said.take(s);
        }
        let seen = steam_step(procs, appid);
        let step = e.steam_said.shown().or(seen);
        if step != e.step {
            let same = matches!((e.step, step), (Some(a), Some(b)) if a.same_step(b));
            if !same {
                e.step_since = step.map(|_| now);
            }
            e.step = step;
            events.push(LaunchEvent::Preparing { id: e.id, step });
        }
        // Steps that log nothing for a long while (a download, Steam's question) keep the wait
        // going, up to a limit: Steam logs nothing when the player dismisses its question.
        let longest = match step {
            Some(SteamStep::Updating | SteamStep::Downloading | SteamStep::Verifying) => Some(STEAM_DOWNLOAD_WAIT),
            Some(SteamStep::Asks(_)) => Some(STEAM_QUESTION_WAIT),
            _ => None,
        };
        let working =
            longest.zip(e.step_since).is_some_and(|(longest, since)| now.saturating_duration_since(since) < longest);
        if heard || seen.is_some() || working {
            e.busy_at = Some(now);
        }
        // Steam went away (the player quit it, it crashed, it was closing already): it won't start
        // the game any more. After an error of Steam's that is what ends the launch.
        let client = if e.steam_said.failed.is_some() { Client::There } else { sent_to(e, seen.is_some(), procs, now) };
        if client != Client::There {
            // Not when Steam asked something (the player may have closed it for that), or may have
            // started the game already; nor when this launch started a Steam that never got to
            // the game (its sign-in closed, a crash): it would only do that again.
            let got_to = e.steam_said.step;
            let may = !e.sent.asked && got_to != Some(SteamStep::Launching) && (!e.sent.starts || got_to.is_some());
            if may && e.sent.again.is_some() {
                e.sent.lost = true;
                return false;
            }
            if client == Client::Gone {
                log::info!("game {}: no Steam runs any more; no longer waiting for it", e.id);
                let why = if e.sent.seen { "Steam closed before it started the game" } else { "Steam didn't start" };
                events.push(LaunchEvent::Failed { id: e.id, error: format!("{why}. Press Play to try again.") });
                events.push(LaunchEvent::Exited { id: e.id, secs: 0 });
                return true;
            }
        }
    }
    match (e.reapers.is_empty(), e.started) {
        (false, None) => {
            e.started = Some(now);
            e.gone_since = None;
            e.step = None;
            e.busy_at = None;
            events.push(LaunchEvent::Started { id: e.id });
            false
        }
        (false, Some(_)) => {
            e.gone_since = None;
            e.busy_at = None;
            false
        }
        (true, Some(t)) => {
            // Steam starting the game again (a launcher of the game handing over through Steam):
            // its setup step, then maybe its shaders, can outlast the grace period. Steam's own
            // shader work for the game after it ended, without a setup step first, doesn't count;
            // shaders count only while Steam was busy with the game within the grace period. The
            // setup step is looked for on its own: shader work beside it doesn't hide it.
            let setup = procs
                .iter()
                .filter(|p| !p.zombie)
                .filter_map(|p| p.cmdline.as_deref())
                .any(|c| setup_reaper_appid(c) == Some(appid));
            let busy_lately = e.busy_at.is_some_and(|b| now.saturating_duration_since(b) < STEAM_GRACE);
            if !e.stopping && (setup || (busy_lately && steam_step(procs, appid).is_some())) {
                e.busy_at = Some(now);
                e.gone_since = None;
                return false;
            }
            let gone = *e.gone_since.get_or_insert(now);
            // A stop the user asked for needs no grace period.
            if !e.stopping && now.duration_since(gone) < STEAM_GRACE {
                return false;
            }
            events.push(LaunchEvent::Exited { id: e.id, secs: e.played_secs(gone.saturating_duration_since(t), gone) });
            true
        }
        (true, None) => {
            // Counted from when Steam last did something for the game: processing its shaders
            // can take many minutes, waiting on the player in Steam's window.
            let since = e.busy_at.map_or(e.created, |b| b.max(e.created));
            // Steam gave up: said for a few seconds, then the launch ends.
            let failed = e.steam_said.failed;
            let limit = if failed.is_some() { STEAM_FAILED_SHOWN } else { timeout };
            if now.saturating_duration_since(since) > limit {
                match failed {
                    Some(n) => log::info!("Steam couldn't start game {} (AppError_{n})", e.id),
                    None => log::info!("game {} never showed up in Steam; no longer tracking it", e.id),
                }
                events.push(LaunchEvent::Exited { id: e.id, secs: 0 });
                true
            } else {
                false
            }
        }
    }
}

#[cfg(test)]
fn no_real_steam(mut procs: Vec<ProcInfo>) -> Vec<ProcInfo> {
    let its = |c: &[String]| super::steam::is_steam_main(c) || super::steam::is_steam_starting(c);
    procs.retain(|p| !p.cmdline.as_deref().is_some_and(its));
    procs
}

/// Whether the client the launch `e` went to is still there. `works`: Steam's processes work on
/// the game.
fn sent_to(e: &mut Entry, works: bool, procs: &[ProcInfo], now: Instant) -> Client {
    let live = procs.iter().filter(|p| !p.zombie);
    let live = live.filter_map(|p| Some((SteamPid { pid: p.pid, start: p.start }, p.cmdline.as_deref()?)));
    let clients = match closing::state(live, None, 0) {
        closing::State::Runs(c) | closing::State::Closing(c) => Some(c),
        closing::State::Gone => None,
    };
    let s = &mut e.sent;
    s.seen |= !s.clients.is_empty() || clients.is_some();
    // The command still runs: it is handing the link over, or it is the client. (Flatpak's stays
    // for a while after the client it started.)
    if works || clients.is_some() || (e.child_done.is_none() && !s.seen) {
        s.gone = None;
        let c = clients.unwrap_or_default();
        if s.clients.is_empty() {
            s.clients.clone_from(&c);
        }
        let another = !works && e.child_done.is_some() && !c.is_empty() && !c.iter().any(|p| s.clients.contains(p));
        // For a while: one that updates itself may start twice.
        let since = another.then(|| *s.another.get_or_insert(now));
        s.another = since;
        let stays = since.is_some_and(|t| now.saturating_duration_since(t) >= STEAM_GONE);
        return if stays { Client::Replaced } else { Client::There };
    }
    s.another = None;
    let wait = if s.seen { STEAM_GONE } else { STEAM_NEVER };
    if now.saturating_duration_since(*s.gone.get_or_insert(now)) >= wait { Client::Gone } else { Client::There }
}

/// Steam's reaper running the game: `…/reaper SteamLaunch AppId=<id> -- <game command…>`, also
/// when it is itself started through a wrapper (`steam-launch-wrapper -- …/reaper SteamLaunch
/// AppId=<id> -- …`). `AppId=` must belong to that `SteamLaunch` (before the next `--`), so a game
/// whose own arguments happen to contain `SteamLaunch` or `AppId=…` isn't mistaken for a reaper.
/// Not Steam's setup step for the game ([`is_setup_step`]).
fn is_reaper_for(cmdline: &[String], needle: &str) -> bool {
    launch_args(cmdline).is_some_and(|a| a.iter().any(|w| w == needle) && !is_setup_step(a))
}

/// What Steam does for `appid` before its game runs: its setup step ([`setup_reaper_appid`]) or
/// processing its shaders ([`shader_appid`]).
fn steam_step(procs: &[ProcInfo], appid: u32) -> Option<SteamStep> {
    let live = || procs.iter().filter(|p| !p.zombie).filter_map(|p| p.cmdline.as_deref());
    if live().any(|c| shader_appid(c) == Some(appid)) {
        Some(SteamStep::Shaders(None))
    } else if live().any(|c| setup_reaper_appid(c) == Some(appid)) {
        Some(SteamStep::Setup)
    } else {
        None
    }
}

/// The AppId whose shaders a `fossilize_replay` process works on: Steam runs it on the game's
/// pipeline cache, `<library>/steamapps/shadercache/<appid>/fozpipelinesv6/….foz` (Steam's
/// `shader_log.txt`: "Starting replay of FOZ databases for AppID 2679460 with
/// …/ubuntu12_64/fossilize_replay in: /mnt/…/steamapps/shadercache/2679460/fozpipelinesv6/…").
/// Shader work is Steam's own, never the game: only what the Starting line says.
pub(crate) fn shader_appid(cmdline: &[String]) -> Option<u32> {
    let prog = cmdline.first()?;
    if prog.rsplit('/').next() != Some("fossilize_replay") {
        return None;
    }
    cmdline[1..].iter().find_map(|a| {
        let (_, rest) = a.split_once("/shadercache/")?;
        let id = rest.split('/').next()?;
        id.parse::<u32>().ok().filter(|&n| n != 0)
    })
}

/// The words of a reaper's `SteamLaunch` (up to the game command's `--`).
fn launch_args(cmdline: &[String]) -> Option<&[String]> {
    let i = cmdline.iter().position(|a| a == "SteamLaunch")?;
    let rest = &cmdline[i + 1..];
    Some(&rest[..rest.iter().position(|w| w == "--").unwrap_or(rest.len())])
}

/// A reaper's `SteamLaunch` words name a setup step Steam runs under the game's AppId, not the
/// game: the install scripts it runs before a launch (`SteamLaunch AppId=<id> Install=1 -- …`,
/// Steam's "ProcessingInstallScript", which can take a minute on a cold start) and the uninstall
/// ones. Steam's logs show only these two forms (`AppId=<id> --` for the game itself). Found
/// launching Metaphor: ReFantazio on the real machine: the setup step was taken for the game,
/// which then "ended" while Steam waited on its shaders, and the same step of another game
/// Steam set up meanwhile was picked up as that game running.
fn is_setup_step(launch_args: &[String]) -> bool {
    launch_args.iter().any(|w| {
        let v = w.strip_prefix("Install=").or_else(|| w.strip_prefix("Uninstall="));
        v.is_some_and(|v| v != "0")
    })
}

/// Add processes started since the launch whose environment carries this launch's tag to
/// `e.known` (session_members then follows them and their children). Each new process'
/// environment is read once; only processes started after the launch are looked at.
fn adopt_tagged(e: &mut Entry, procs: &[ProcInfo], proc_root: &Path) {
    if e.tag.is_empty() {
        return;
    }
    let since = e.child_start.unwrap_or(0);
    let present: HashSet<(i32, u64)> = procs.iter().map(|p| (p.pid, p.start)).collect();
    e.untagged.retain(|k| present.contains(k));
    for p in procs {
        let key = (p.pid, p.start);
        if p.zombie || p.start < since || e.known.contains(&key) || e.untagged.contains(&key) {
            continue;
        }
        let tagged = read_environ(proc_root, p.pid)
            .is_some_and(|env| env_entries(&env).any(|(k, v)| k == TAG_VAR.as_bytes() && v == e.tag.as_bytes()));
        if tagged {
            e.known.insert(key);
        } else {
            e.untagged.insert(key);
        }
    }
}

/// Processes that belong to the session `sid`: same session or process group, previously seen
/// ones, and descendants of any of those (catches children that called setsid() themselves).
fn session_members<'a>(sid: Option<i32>, known: &HashSet<(i32, u64)>, procs: &'a [ProcInfo]) -> Vec<&'a ProcInfo> {
    let mut children: HashMap<i32, Vec<usize>> = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        children.entry(p.ppid).or_default().push(i);
    }
    let mut member = vec![false; procs.len()];
    let mut stack: Vec<usize> = procs
        .iter()
        .enumerate()
        .filter(|(_, p)| sid.is_some_and(|s| p.sid == s || p.pgrp == s) || known.contains(&(p.pid, p.start)))
        .map(|(i, _)| i)
        .collect();
    while let Some(i) = stack.pop() {
        if member[i] {
            continue;
        }
        member[i] = true;
        if let Some(c) = children.get(&procs[i].pid) {
            stack.extend(c.iter().copied().filter(|&j| !member[j]));
        }
    }
    procs.iter().zip(member).filter(|(p, m)| *m && !p.zombie).map(|(p, _)| p).collect()
}

fn descendants<'a>(roots: &[i32], procs: &'a [ProcInfo]) -> Vec<&'a ProcInfo> {
    let mut children: HashMap<i32, Vec<&ProcInfo>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p);
    }
    let mut out: Vec<&ProcInfo> = vec![];
    let mut seen: HashSet<i32> = HashSet::new();
    let mut stack: Vec<i32> = roots.to_vec();
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if let Some(c) = children.get(&pid) {
            for p in c {
                out.push(p);
                stack.push(p.pid);
            }
        }
    }
    out
}

/// Pause game: SIGSTOP to what Stop would signal (`stop_targets`), looked at again until no
/// new process of the game shows up (one may have started between reading /proc and the
/// signal), at most a few rounds. A watchdog then makes sure the game is continued even if
/// Lodestar dies (pause.rs).
fn pause_entry(e: &mut Entry) -> Result<(), PauseError> {
    if e.paused.is_some() {
        return Ok(());
    }
    if e.stopping {
        return Err(PauseError::Closing);
    }
    if e.started.is_none() || e.mode == Mode::Untracked {
        return Err(PauseError::Starting);
    }
    let steam = matches!(e.mode, Mode::Steam { .. });
    if steam && steam_starts_it_again(e, &read_procs(true)) {
        return Err(PauseError::Starting);
    }
    let mut f = Frozen::new(Instant::now());
    for _ in 0..4 {
        let procs = read_procs(steam);
        if matches!(e.mode, Mode::Folder | Mode::GameFolder) {
            e.reapers = folder_procs(e, &procs, Path::new("/proc"));
        }
        let (groups, pids) = stop_targets(e, &procs, Myself::now());
        let start: HashMap<i32, u64> = procs.iter().map(|p| (p.pid, p.start)).collect();
        let new_groups: Vec<i32> = groups.into_iter().filter(|g| !f.groups.contains(g)).collect();
        let new_pids: Vec<(i32, u64)> =
            pids.into_iter().filter_map(|p| start.get(&p).map(|&s| (p, s))).filter(|k| !f.pids.contains(k)).collect();
        if new_groups.is_empty() && new_pids.is_empty() {
            break;
        }
        for &g in &new_groups {
            pause::signal_group(g, libc::SIGSTOP);
        }
        for &(p, _) in &new_pids {
            pause::signal_pid(p, libc::SIGSTOP);
        }
        f.groups.extend(new_groups);
        f.pids.extend(new_pids);
    }
    if f.pids.is_empty() {
        return Err(PauseError::NothingFound);
    }
    if !f.watch() {
        // No pause without the watchdog: what was stopped continues, and no time was paused.
        let total = e.paused_total;
        e.paused = Some(f);
        resume_entry(e);
        e.paused_total = total;
        log::warn!("not pausing game {}: the watchdog couldn't start", e.id);
        return Err(PauseError::NoWatchdog);
    }
    log::info!(
        "paused game {} (groups {:?}, pids {:?})",
        e.id,
        f.groups,
        f.pids.iter().map(|k| k.0).collect::<Vec<_>>()
    );
    e.paused = Some(f);
    Ok(())
}

/// Continue a paused game: the watchdog goes, then SIGCONT to what the pause stopped (a group
/// only while one of the processes stopped in it is still there, a process only while it is
/// the same one) and to whatever of the game runs now. Nothing when it isn't paused.
fn resume_entry(e: &mut Entry) {
    let Some(mut f) = e.paused.take() else { return };
    f.end_watchdog();
    // A game whose last process went while paused (killed from outside) is paused only until
    // then, not through the grace period after it.
    let end = e.gone_since.map_or_else(Instant::now, |g| g.max(f.at));
    e.paused_total += end.saturating_duration_since(f.at);
    let procs = read_procs(matches!(e.mode, Mode::Steam { .. }));
    let alive: BTreeSet<(i32, u64)> = procs.iter().map(|p| (p.pid, p.start)).filter(|k| f.pids.contains(k)).collect();
    for &g in &f.groups {
        if procs.iter().any(|p| p.pgrp == g && alive.contains(&(p.pid, p.start))) {
            pause::signal_group(g, libc::SIGCONT);
        }
    }
    for &(p, _) in &alive {
        pause::signal_pid(p, libc::SIGCONT);
    }
    let (groups, pids) = stop_targets(e, &procs, Myself::now());
    for g in groups {
        pause::signal_group(g, libc::SIGCONT);
    }
    for p in pids {
        pause::signal_pid(p, libc::SIGCONT);
    }
    log::info!("resumed game {} after {} s paused", e.id, f.at.elapsed().as_secs());
}

/// SIGKILL to everything of the game, whole process groups included.
fn kill_entry(e: &Entry, procs: &[ProcInfo]) {
    let (groups, pids) = stop_targets(e, procs, Myself::now());
    for g in groups {
        // SAFETY: kill(2) on groups `stop_targets` found to hold only the game's processes.
        unsafe { libc::kill(-g, libc::SIGKILL) };
    }
    for p in pids {
        // SAFETY: kill(2) on the game's own processes.
        unsafe { libc::kill(p, libc::SIGKILL) };
    }
    log::info!("killed game {}", e.id);
}

/// Which processes of the game Stop's polite step asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// Those that run nothing themselves.
    Leaves,
    /// Every one (from [`ASK_ALL_AFTER`] on).
    All,
}

/// Stop's polite step: SIGTERM to each process of the game that runs nothing itself, once.
/// What runs the game (a shell script, Steam's runtime, Flatpak's bubblewrap, a launcher) is
/// asked only once what it runs has gone, at a later scan if it stays: many wrappers kill what
/// they run when they are signalled themselves, or pass the signal on, and a second SIGTERM
/// makes some emulators (RetroArch) quit at once without saving their settings. With
/// [`Ask::All`] the rest are asked too, still once each.
fn term_wave(e: &mut Entry, procs: &[ProcInfo], ask: Ask) {
    let helper = |pid: i32| is_helper(Path::new("/proc"), pid);
    let targets = term_targets(e, procs, Myself::now(), ask, &helper);
    for &(pid, _) in &targets {
        // SAFETY: kill(2) on the game's own processes, just read from /proc.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    if !targets.is_empty() {
        log::info!("asked game {} to quit (pids {:?})", e.id, targets.iter().map(|t| t.0).collect::<Vec<_>>());
    }
    e.termed.extend(targets);
}

/// The processes `term_wave` signals now: the game's processes that haven't been asked before,
/// with [`Ask::Leaves`] only those with no live child. Helpers the game needs while it quits
/// (`helper`, see [`HELPERS`]) wait until no other process of the game that runs nothing
/// itself is left. Sorted by pid.
fn term_targets(e: &Entry, procs: &[ProcInfo], my: Myself, ask: Ask, helper: &dyn Fn(i32) -> bool) -> Vec<(i32, u64)> {
    let (_, pids) = stop_targets(e, procs, my);
    let parents: HashSet<i32> = procs.iter().filter(|p| !p.zombie).map(|p| p.ppid).collect();
    let game: Vec<&ProcInfo> = procs.iter().filter(|p| !p.zombie && pids.binary_search(&p.pid).is_ok()).collect();
    let mut helpers: HashMap<i32, bool> = HashMap::new();
    let mut serves = |pid: i32| *helpers.entry(pid).or_insert_with(|| helper(pid));
    let game_runs = game.iter().any(|p| !parents.contains(&p.pid) && !serves(p.pid));
    let mut out: Vec<(i32, u64)> = game
        .iter()
        .filter(|p| ask == Ask::All || !parents.contains(&p.pid))
        .filter(|p| !e.termed.contains(&(p.pid, p.start)))
        .filter(|p| !game_runs || !serves(p.pid))
        .map(|p| (p.pid, p.start))
        .collect();
    out.sort_unstable();
    out
}

/// Programs that serve the game rather than being it: a display server (gamescope and its
/// Xwayland), a Flatpak's D-Bus proxy and its bubblewrap. Asked together with the game, they
/// can go first and take the game down before it has saved (a game loses its X server), so
/// they are asked once the game has gone. They still get SIGKILL with the rest at the end.
const HELPERS: &[&str] = &["Xwayland", "gamescope", "xdg-dbus-proxy", "bwrap"];

/// `pid` under `proc_root` runs one of [`HELPERS`] (by its command name).
fn is_helper(proc_root: &Path, pid: i32) -> bool {
    std::fs::read_to_string(proc_root.join(pid.to_string()).join("comm"))
        .is_ok_and(|c| HELPERS.contains(&c.trim_end_matches('\n')))
}

/// Lodestar's own pid, process group and session (never signalled).
#[derive(Clone, Copy, Debug)]
struct Myself {
    pid: i32,
    pgrp: i32,
    sid: i32,
}

impl Myself {
    fn now() -> Myself {
        // SAFETY: getpgrp/getsid are plain syscalls.
        let (pgrp, sid) = unsafe { (libc::getpgrp(), libc::getsid(0)) };
        Myself { pid: std::process::id() as i32, pgrp, sid }
    }
}

/// What Stop signals for `e`: whole process groups (each only when every live member is the
/// game's) and single pids, sorted. Never pid / group 0 or 1, nor Lodestar itself.
fn stop_targets(e: &Entry, procs: &[ProcInfo], my: Myself) -> (Vec<i32>, Vec<i32>) {
    let Myself { pid: me, pgrp: my_pgrp, sid: my_sid } = my;
    let mut groups: HashSet<i32> = HashSet::new();
    let mut pids: HashSet<i32> = HashSet::new();
    match e.mode {
        // Only the game itself: the store client it was started through stays open.
        Mode::GameFolder => {
            for p in procs.iter().filter(|p| e.reapers.contains(&p.pid)) {
                pids.insert(p.pid);
            }
            for p in descendants(&e.reapers, procs) {
                pids.insert(p.pid);
            }
        }
        Mode::Session | Mode::Process | Mode::Folder => {
            for p in session_members(e.session(), &e.known, procs) {
                groups.insert(p.pgrp);
                pids.insert(p.pid);
            }
            if e.mode == Mode::Folder {
                for p in procs.iter().filter(|p| e.reapers.contains(&p.pid)) {
                    pids.insert(p.pid);
                }
                for p in descendants(&e.reapers, procs) {
                    pids.insert(p.pid);
                }
            }
        }
        Mode::Steam { .. } => {
            for p in procs.iter().filter(|p| e.reapers.contains(&p.pid)) {
                groups.insert(p.pgrp);
                pids.insert(p.pid);
            }
            for p in descendants(&e.reapers, procs) {
                pids.insert(p.pid);
            }
        }
        Mode::Untracked => {}
    }
    // Signal a whole process group (catches processes forked since the scan) only when every
    // live member of it is the game's: Steam's reaper may share the Steam client's group, and a
    // game process may have joined some unrelated group.
    let mut out_groups: Vec<i32> = groups
        .into_iter()
        .filter(|&g| {
            let ours = procs.iter().filter(|p| p.pgrp == g && !p.zombie).all(|p| pids.contains(&p.pid));
            ours && g > 1 && g != my_pgrp && g != my_sid && g != me
        })
        .collect();
    let mut out_pids: Vec<i32> = pids.into_iter().filter(|&p| p > 1 && p != me).collect();
    out_groups.sort_unstable();
    out_pids.sort_unstable();
    (out_groups, out_pids)
}

/// What a failed start's log says (bounded read of its end): a known failure in plain words,
/// else its last meaningful line.
pub(super) fn log_tail(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(4096);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    tail_of(&String::from_utf8_lossy(&buf))
}

/// [`log_tail`] of a log's text.
fn tail_of(text: &str) -> Option<String> {
    if let Some(plain) = known_failure(text) {
        return Some(plain.to_string());
    }
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("# "))?;
    Some(line.chars().take(200).collect())
}

/// Failures whose own words don't help, in plain ones. Bubblewrap (the sandbox Steam's runtime,
/// Flatpak and others start programs in) fails like this where the system doesn't let programs
/// make a sandbox. Steam's runtime is named only when the log shows the program ran in it.
fn known_failure(text: &str) -> Option<&'static str> {
    const SANDBOX: &[&str] = &["setting up uid map: Permission denied", "No permissions to create new namespace"];
    const STEAM_RUNTIME: &[&str] = &["pressure-vessel", "srt-bwrap", "SteamLinuxRuntime"];
    if !SANDBOX.iter().any(|m| text.contains(m)) {
        return None;
    }
    Some(if STEAM_RUNTIME.iter().any(|m| text.contains(m)) {
        "Your system blocks the sandbox Steam's runtime needs. Technical detail: unprivileged user namespaces are turned off, often by AppArmor on Ubuntu"
    } else {
        "Your system blocks the sandbox it needs. Technical detail: unprivileged user namespaces are turned off, often by AppArmor on Ubuntu"
    })
}

// ----- games that already run (Lodestar restarted while they play) -----

/// The monitor's entry for an adopted game: no child to reap (`child_done` is set), no session
/// id to match (`sid_reused`, so session matching follows only the known processes and their
/// children: session / group 0 would be every kernel thread), started `a.age` before `now`.
fn adopted_entry(token: u64, a: Adopt, now: Instant) -> Entry {
    let start = now.checked_sub(a.age).unwrap_or(now);
    let steam = matches!(a.mode, Mode::Steam { .. });
    let mut reapers: Vec<i32> = if steam { a.known.iter().map(|k| k.0).collect() } else { vec![] };
    reapers.sort_unstable();
    // `Process`: `known` is the launch's first process only, the game ends with it.
    Entry {
        token,
        id: a.id,
        mode: a.mode,
        sid: 0,
        child_start: Some(a.since),
        sid_reused: true,
        child_done: Some(None),
        created: start,
        started: Some(start),
        known: if steam { HashSet::new() } else { a.known },
        reapers,
        gone_since: None,
        tag: a.tag,
        untagged: HashSet::new(),
        log: PathBuf::new(),
        stopping: false,
        term_sent: None,
        termed: HashSet::new(),
        killed: false,
        folder: a.folder,
        in_folder: HashSet::new(),
        not_in_folder: HashSet::new(),
        folder_seen: false,
        adopted: true,
        paused: None,
        paused_total: Duration::ZERO,
        helper: false,
        heroic: false,
        step: None,
        busy_at: None,
        steam_logs: None,
        sent: Default::default(),
        steam_said: Default::default(),
        step_since: None,
    }
}

/// Something running that this Lodestar didn't start (see [`find_running`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub what: FoundKind,
    /// (pid, start) of its processes, sorted.
    pub procs: Vec<(i32, u64)>,
    /// Earliest start of those (clock ticks since boot).
    pub since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoundKind {
    /// Processes whose environment carries `TAG_VAR=<tag>` of a launch by another Lodestar run.
    /// `foreign`: that Lodestar still runs (another window, a `--play` shortcut) and follows them.
    /// `ours`: launched from this library ([`Tag::is_this_library`]). Else `id` is a game of
    /// another library: never adopted, only counted as a game that runs ([`other_game`]).
    Tagged { id: GameId, tag: String, foreign: bool, ours: bool },
    /// Steam's reaper for this AppId.
    Steam { appid: u32 },
}

/// A launch tag, as [`new_tag`] makes it: `<lodestar pid>-<game id>-<nanos>-<library>`.
/// Lodestar 0.18.15 and older made it without `-<library>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag<'a> {
    /// The Lodestar process that launched the game.
    pub lodestar: i32,
    /// The game's id in that Lodestar's library.
    pub id: GameId,
    /// [`library_id`] of that Lodestar; None: a tag of an older Lodestar.
    pub library: Option<&'a str>,
}

impl Tag<'_> {
    /// Launched from this Lodestar's library, so `id` means the same game here. A tag without a
    /// library counts: only an older Lodestar makes those (a game it launched before an update
    /// is still picked up after it), or an older test run, which [`find_running`] leaves out.
    pub fn is_this_library(&self) -> bool {
        self.library.is_none_or(|l| l == library_id())
    }

    /// Made by a test run's stand-in game, not by a real Lodestar: a real library is 8 hex
    /// digits ([`library_id_of`]), the test binary's isn't ([`library_id`]).
    pub fn is_test_run(&self) -> bool {
        self.library.is_some_and(|l| !(l.len() == 8 && l.bytes().all(|b| b.is_ascii_hexdigit())))
    }
}

/// The tag every process of a launch of game `id` by this Lodestar carries (`TAG_VAR`).
/// The library is part of it: another Lodestar with another library (another `LODESTAR_HOME`, a
/// portable copy, the Flatpak next to the AppImage, a test run) has games under the same ids.
pub fn new_tag(id: GameId) -> String {
    format!("{}-{id}-{}-{}", std::process::id(), super::spawn::now_unix_nanos(), library_id())
}

/// A launch tag, new or old ([`Tag`]); None: not one.
pub fn parse_tag(tag: &str) -> Option<Tag<'_>> {
    let mut it = tag.splitn(4, '-');
    let lodestar = it.next()?.parse().ok()?;
    let id = it.next()?.parse().ok()?;
    it.next()?.parse::<u128>().ok()?;
    let library = match it.next() {
        None => None,
        Some(l) if !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric()) => Some(l),
        Some(_) => return None,
    };
    Some(Tag { lodestar, id, library })
}

/// A launch tag of this library ([`Tag::is_this_library`]); None for anything else.
pub fn parse_own_tag(tag: &str) -> Option<Tag<'_>> {
    parse_tag(tag).filter(Tag::is_this_library)
}

/// This Lodestar's library in launch tags: a short hash of its data folder (resolved, so a
/// symlinked folder is the same library). The test binary has one of its own that no real
/// library has (no hex digits only): its stand-in games are never taken for a real Lodestar's,
/// whatever home the tests run with.
pub fn library_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        if cfg!(test) {
            format!("test{:x}", std::process::id())
        } else {
            library_id_of(&crate::config::Paths::detect().data_dir)
        }
    })
}

/// [`library_id`] of the data folder `data_dir`: 8 hex digits (FNV-1a, stable across runs).
fn library_id_of(data_dir: &Path) -> String {
    let dir = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let h = crate::db::fnv1a(dir.as_os_str().as_encoded_bytes());
    format!("{:08x}", (h ^ (h >> 32)) as u32)
}

/// The AppId of Steam's reaper command line (`… SteamLaunch AppId=<id> -- …`, as
/// [`is_reaper_for`] matches it), its setup steps too ([`is_setup_step`]): what Steam runs for
/// a game, a game or not (its windows are the game's, and something runs that the controller
/// must not drive). For the game itself, [`game_reaper_appid`].
pub(crate) fn reaper_appid(cmdline: &[String]) -> Option<u32> {
    launch_args(cmdline)?.iter().find_map(|w| w.strip_prefix("AppId=")?.parse::<u32>().ok()).filter(|&n| n != 0)
}

/// The AppId of a reaper that runs the game itself, not one of Steam's setup steps for it
/// ([`is_setup_step`]): a game that runs (picked up, started, keeping Steam open).
pub(crate) fn game_reaper_appid(cmdline: &[String]) -> Option<u32> {
    reaper_appid(cmdline).filter(|_| launch_args(cmdline).is_some_and(|a| !is_setup_step(a)))
}

/// A Steam game seen running whose game Steam is starting (again): none of its reapers runs
/// (a launcher of the game that handed over through Steam, the grace period after it went), or
/// Steam's setup step for it runs beside the reaper (the launcher's, while Steam sets up the game
/// it starts next). Pausing then would stop at most the launcher, and Steam would start the game
/// itself unpaused: Pause game waits. Steam's shader work alone doesn't count: it can run beside
/// the game.
fn steam_starts_it_again(e: &Entry, procs: &[ProcInfo]) -> bool {
    let Mode::Steam { appid } = e.mode else { return false };
    e.reapers.is_empty()
        || procs
            .iter()
            .filter(|p| !p.zombie)
            .filter_map(|p| p.cmdline.as_deref())
            .any(|c| setup_reaper_appid(c) == Some(appid))
}

/// The AppId of a reaper that runs one of Steam's setup steps for a game ([`is_setup_step`]).
pub(crate) fn setup_reaper_appid(cmdline: &[String]) -> Option<u32> {
    reaper_appid(cmdline).filter(|_| launch_args(cmdline).is_some_and(is_setup_step))
}

/// `TAG_VAR` in process `pid`'s environment (None: not set, or not readable: another user's).
fn tag_of(proc_root: &Path, pid: i32) -> Option<String> {
    env_of(proc_root, pid, TAG_VAR)
}

/// The awake clock when the launch `pid` belongs to was made ([`crate::awake::LAUNCH_VAR`]).
pub(super) fn launched_awake(proc_root: &Path, pid: i32) -> Option<Duration> {
    crate::awake::parse_launch_var(&env_of(proc_root, pid, crate::awake::LAUNCH_VAR)?)
}

fn env_of(proc_root: &Path, pid: i32, var: &str) -> Option<String> {
    let env = read_environ(proc_root, pid)?;
    env_entries(&env)
        .find_map(|(k, v)| (k == var.as_bytes()).then_some(v))
        .map(|v| String::from_utf8_lossy(v).into_owned())
}

/// `pid` is a live Lodestar process (by its executable or argv[0]; `procs` with command lines).
fn is_lodestar(procs: &[ProcInfo], proc_root: &Path, pid: i32) -> bool {
    let Some(p) = procs.iter().find(|p| p.pid == pid && !p.zombie) else {
        return false;
    };
    let named = |s: &Path| {
        s.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().starts_with("lodestar"))
    };
    std::fs::read_link(proc_root.join(pid.to_string()).join("exe")).ok().is_some_and(|e| named(&e))
        || p.cmdline.as_ref().and_then(|c| c.first()).is_some_and(|a| named(Path::new(a)))
}

/// `pid` is a live test binary (cargo puts those in `target/<profile>/deps/`; a real Lodestar is
/// never there), by its executable or argv[0]. A tag without a library launched from one is a
/// stand-in game of a test run that predates library tags, not a game an older Lodestar started.
fn is_test_binary(procs: &[ProcInfo], proc_root: &Path, pid: i32) -> bool {
    let Some(p) = procs.iter().find(|p| p.pid == pid && !p.zombie) else {
        return false;
    };
    let in_deps = |s: &Path| s.parent().and_then(Path::file_name).is_some_and(|n| n == "deps");
    std::fs::read_link(proc_root.join(pid.to_string()).join("exe")).ok().is_some_and(|e| in_deps(&e))
        || p.cmdline.as_ref().and_then(|c| c.first()).is_some_and(|a| in_deps(Path::new(a)))
}

/// A live Lodestar runs `--play <id>` (a desktop shortcut): it follows game `id` and keeps its
/// session. `procs` must come with command lines.
pub fn played_by_shortcut(procs: &[ProcInfo], proc_root: &Path, id: GameId) -> bool {
    let id = id.to_string();
    procs.iter().any(|p| {
        p.cmdline.as_ref().is_some_and(|c| c.windows(2).any(|w| w[0] == "--play" && w[1] == id))
            && is_lodestar(procs, proc_root, p.pid)
    })
}

/// Games running that this Lodestar (pid `me`) didn't start this run: processes tagged by an
/// earlier (or another) Lodestar run, and Steam reapers. `procs` must come with command lines.
/// Launches from another library are marked (`ours: false`: its game ids aren't this one's), and
/// test runs' stand-in games ([`Tag::is_test_run`], or an older test run's tag without a library
/// while that test binary still runs: [`is_test_binary`]) are left out.
/// Tags of `me` are skipped (this run follows its own launches, or already saw them end), and so
/// is Steam's game wrapper when it runs `me` ([`parent_pids`]).
/// Reads each process' environment once (a few ms for a desktop's few hundred processes).
pub fn find_running(procs: &[ProcInfo], proc_root: &Path, me: i32) -> Vec<Found> {
    use std::collections::BTreeMap;
    let mut tagged: BTreeMap<String, Vec<(i32, u64)>> = BTreeMap::new();
    let mut steam: BTreeMap<u32, Vec<(i32, u64)>> = BTreeMap::new();
    let mine = parent_pids(procs, me);
    for p in procs {
        if p.zombie || p.pid == me {
            continue;
        }
        // Steam's setup step for a game (it can run for a game nobody started) isn't that game.
        if let Some(appid) = p.cmdline.as_deref().and_then(game_reaper_appid).filter(|_| !mine.contains(&p.pid)) {
            steam.entry(appid).or_default().push((p.pid, p.start));
        }
        if let Some(tag) = tag_of(proc_root, p.pid)
            && parse_tag(&tag).is_some_and(|t| t.lodestar != me && (t.is_this_library() || !t.is_test_run()))
        {
            tagged.entry(tag).or_default().push((p.pid, p.start));
        }
    }
    let found = |what: FoundKind, mut procs: Vec<(i32, u64)>| {
        procs.sort_unstable();
        let since = procs.iter().map(|k| k.1).min().unwrap_or(0);
        Found { what, procs, since }
    };
    let mut out: Vec<Found> = steam.into_iter().map(|(appid, v)| found(FoundKind::Steam { appid }, v)).collect();
    for (tag, v) in tagged {
        let Some(t) = parse_tag(&tag) else { continue };
        if t.library.is_none() && is_test_binary(procs, proc_root, t.lodestar) {
            continue;
        }
        let (id, ours) = (t.id, t.is_this_library());
        let foreign = is_lodestar(procs, proc_root, t.lodestar);
        out.push(found(FoundKind::Tagged { id, tag, foreign, ours }, v));
    }
    out
}

/// Something that looks like a game runs that Lodestar may not follow (the background
/// controller's and desktop mode's safety check, input/gate.rs), and what: a Steam reaper (any
/// AppId, in the library or not), a launch tagged by another Lodestar run, also one from another
/// library (`found`, from [`find_running`], without the Steam client one started:
/// [`without_steam`]), a Windows program
/// (Wine / Proton: argv[0] ends in `.exe`), a known emulator, a game-streaming / cloud-gaming
/// app, or a program running from one of `game_dirs` (installed games' folders). Not Steam's game
/// wrapper when it runs Lodestar itself ([`parent_pids`]). Errs on the side of "a game runs": then
/// only the Guide button reaches an unfocused Lodestar.
pub fn other_game(
    found: &[Found],
    procs: &[ProcInfo],
    proc_root: &Path,
    me: i32,
    game_dirs: &[PathBuf],
) -> Option<OtherGame> {
    let roots = if found.is_empty() { vec![] } else { steam_roots() };
    if let Some(f) = found.iter().find_map(|f| without_steam(f, procs, proc_root, &roots)) {
        return Some(OtherGame::of(&f));
    }
    let mine = parent_pids(procs, me);
    procs.iter().filter(|p| !p.zombie && p.pid != me).find_map(|p| {
        let argv = p.cmdline.as_deref().unwrap_or_default();
        let argv0 = argv.first().map(String::as_str).unwrap_or_default();
        if let Some(appid) = reaper_appid(argv).filter(|_| !mine.contains(&p.pid)) {
            return Some(OtherGame::Steam { appid });
        }
        let game_like = looks_like_game_program(argv0)
            || (!game_dirs.is_empty()
                && std::fs::read_link(proc_root.join(p.pid.to_string()).join("exe"))
                    .is_ok_and(|exe| game_dirs.iter().any(|d| exe.starts_with(d))));
        game_like.then(|| OtherGame::Process { pid: p.pid, program: argv0.to_string() })
    })
}

/// What [`other_game`] saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtherGame {
    /// A launch by another Lodestar run; `foreign`: that Lodestar still runs.
    Launch { id: GameId, foreign: bool },
    /// A launch by a Lodestar with another library (its game ids aren't this library's).
    OtherLibrary { foreign: bool },
    /// Steam's reaper: a game runs in Steam.
    Steam { appid: u32 },
    /// A program that looks like a game.
    Process { pid: i32, program: String },
}

/// Who started a launch another Lodestar run made (`foreign`: that Lodestar still runs).
fn launcher(foreign: bool) -> &'static str {
    if foreign { "another Lodestar that still runs" } else { "an earlier Lodestar" }
}

impl OtherGame {
    fn of(f: &Found) -> OtherGame {
        match f.what {
            FoundKind::Tagged { id, foreign, ours: true, .. } => OtherGame::Launch { id, foreign },
            FoundKind::Tagged { foreign, ours: false, .. } => OtherGame::OtherLibrary { foreign },
            FoundKind::Steam { appid } => OtherGame::Steam { appid },
        }
    }

    /// In plain words, with the names of `games` (the library; empty: ids only).
    pub fn describe(&self, games: &[crate::model::Game]) -> String {
        match self {
            OtherGame::Launch { foreign, .. } | OtherGame::OtherLibrary { foreign } => {
                format!("{} (started by {})", self.name(games), launcher(*foreign))
            }
            OtherGame::Steam { .. } => format!("{} (running in Steam)", self.name(games)),
            OtherGame::Process { pid, program } => format!("process {pid} {program}"),
        }
    }

    /// The game's name in `games`, else its id (a process: its program).
    fn name(&self, games: &[crate::model::Game]) -> String {
        let (game, or) = match self {
            OtherGame::Launch { id, .. } => (games.iter().find(|g| g.id == *id), format!("game {id}")),
            OtherGame::Steam { appid } => {
                (games.iter().find(|g| g.steam_appid() == Some(*appid)), format!("AppID {appid}"))
            }
            OtherGame::OtherLibrary { .. } => (None, "another library's game".into()),
            OtherGame::Process { program, .. } => (None, program.clone()),
        };
        game.map_or(or, |g| g.display_name().to_string())
    }
}

/// `--running`'s report on what runs, in plain words: the launches of other Lodestar runs (another
/// library's marked as such) and the
/// games running in Steam (a Steam an earlier launch opened is listed as no game), then whether
/// something that looks like a game keeps the controller waiting (`other_game`).
pub fn running_report(
    found: &[Found],
    procs: &[ProcInfo],
    proc_root: &Path,
    me: i32,
    game_dirs: &[PathBuf],
    games: &[crate::model::Game],
) -> String {
    use std::fmt::Write;
    let mut out = String::from("Started elsewhere:\n");
    if found.is_empty() {
        out.push_str("  nothing\n");
    }
    let roots = steam_roots();
    for f in found {
        let line = match without_steam(f, procs, proc_root, &roots) {
            None => {
                let foreign = matches!(f.what, FoundKind::Tagged { foreign: true, .. });
                let game = OtherGame::of(f).name(games);
                format!("Steam (opened by {}'s launch of {game}; not counted as a game)", launcher(foreign))
            }
            Some(g) => {
                let n = g.procs.len();
                format!("{}, {n} process{}", OtherGame::of(&g).describe(games), if n == 1 { "" } else { "es" })
            }
        };
        let _ = writeln!(out, "  {line}");
    }
    let _ = match other_game(found, procs, proc_root, me, game_dirs) {
        Some(what) => writeln!(out, "Controller: waits, this looks like a game: {}", what.describe(games)),
        None => writeln!(out, "Controller: may act, nothing looks like a game"),
    };
    out
}

/// `f` without the Steam client a tagged launch started (None: nothing else is left, the tag
/// says nothing about a game). Lodestar launching something through Steam while Steam was closed
/// makes its launch command the Steam client, and Steam and everything it runs keep that launch's
/// tag for as long as Steam runs. A game running in that Steam is seen by its reaper and by the
/// checks on every process (`other_game`), so only Steam's own processes ([`steam_own`], or
/// [`runs_steam_program`] by what really runs) and what the Steam client itself started are left
/// out. Every other process keeps the launch counted, whatever game the tag names (a tag names
/// the game, not which of its actions ran: a Steam game's extra action may run a native source
/// port), and also when the launch started Steam besides its own program. `roots`:
/// [`steam_roots`].
pub(crate) fn without_steam(f: &Found, procs: &[ProcInfo], proc_root: &Path, roots: &[PathBuf]) -> Option<Found> {
    if !matches!(f.what, FoundKind::Tagged { .. }) {
        return Some(f.clone());
    }
    let by_pid = by_pid(procs);
    // One of Steam's own, or started by the Steam client itself (up to 64 parents up). Not by a
    // launcher script or Flatpak: a shell that ran a game in the background before it became
    // `steam` (`sh -c 'gzdoom & steam'` execs the last command) is the game's parent too.
    let from_steam = |pid: i32| {
        let Some(me) = by_pid.get(&pid) else { return false };
        if steam_own(argv(me), in_flatpak_steam(proc_root, pid), roots) || runs_steam_program(proc_root, me, roots) {
            return true;
        }
        parents(me, &by_pid).any(|p| steam_client(argv(p), roots))
    };
    let rest: Vec<(i32, u64)> = f.procs.iter().copied().filter(|&(pid, _)| !from_steam(pid)).collect();
    let since = rest.iter().map(|k| k.1).min()?;
    Some(Found { what: f.what.clone(), procs: rest, since })
}

/// The processes by pid.
fn by_pid(procs: &[ProcInfo]) -> HashMap<i32, &ProcInfo> {
    procs.iter().map(|p| (p.pid, p)).collect()
}

/// `p`'s parents, nearest first, up to 64 up (`by_pid`: the processes by pid). A "parent" that
/// started after its child is a reused pid, not the parent: the chain ends there.
fn parents<'a>(p: &'a ProcInfo, by_pid: &'a HashMap<i32, &'a ProcInfo>) -> impl Iterator<Item = &'a ProcInfo> {
    std::iter::successors(Some(p), move |child| {
        by_pid.get(&child.ppid).copied().filter(|p| p.pid != child.pid && p.start <= child.start)
    })
    .skip(1)
    .take(64)
}

/// The pids of `pid`'s parents ([`parents`]). Steam's game wrapper among Lodestar's own is Steam
/// running Lodestar itself, added to Steam as a non-Steam game (for Steam Input or Big Picture):
/// it lives as long as Lodestar does, and it is no game beside it.
fn parent_pids(procs: &[ProcInfo], pid: i32) -> HashSet<i32> {
    let by_pid = by_pid(procs);
    by_pid.get(&pid).map_or_else(HashSet::new, |p| parents(p, &by_pid).map(|p| p.pid).collect())
}

/// What process `p` really runs is one of Steam's own programs ([`in_steam_folder`]): its
/// executable, or the program it names by a relative path in its working folder. Steam starts its
/// web helper as `./steamwebhelper` and the helper's own processes as `/proc/self/exe`, names that
/// say nothing by themselves: when the Steam client is gone and they linger, only this tells
/// they are Steam's.
fn runs_steam_program(proc_root: &Path, p: &ProcInfo, roots: &[PathBuf]) -> bool {
    let dir = proc_root.join(p.pid.to_string());
    let steams = |path: PathBuf| path.to_str().is_some_and(|path| in_steam_folder(path, roots));
    // A bare name was looked up in PATH, not in the working folder.
    let relative = argv(p).first().filter(|a| !a.starts_with('/') && a.contains('/'));
    std::fs::read_link(dir.join("exe")).is_ok_and(steams)
        || relative.is_some_and(|a| std::fs::read_link(dir.join("cwd")).is_ok_and(|cwd| steams(cwd.join(a))))
}

/// One of the Steam client's own processes: its launcher scripts (`/usr/bin/steam`, `steam.sh`),
/// anything in Flatpak Steam's sandbox (`flatpak`: its app scope, see [`in_flatpak_steam`]), or a
/// program or a shell script from Steam's own folders ([`in_steam_folder`]: the client, its web
/// helper and their wrappers, the runtime's helpers). A game binary that happens to be called
/// `steam` or `steamwebhelper` elsewhere isn't.
pub(crate) fn steam_own(argv: &[String], flatpak: bool, roots: &[PathBuf]) -> bool {
    let base = |a: &str| a.rsplit('/').next().unwrap_or(a).to_string();
    let Some(argv0) = argv.first() else { return flatpak };
    let script = |a: &str| matches!(base(a).as_str(), "steam.sh" | "bin_steam.sh");
    // A script shows as its interpreter (`/bin/bash …/steamrt64/pv-run.sh`): the script it runs.
    let run = argv.get(1).filter(|_| matches!(base(argv0).as_str(), "sh" | "bash" | "dash"));
    let launcher = script(argv0) || run.is_some_and(|a| script(a) || (a.starts_with("/usr/") && base(a) == "steam"));
    launcher || flatpak || in_steam_folder(argv0, roots) || run.is_some_and(|a| in_steam_folder(a, roots))
}

/// The Steam client itself (`…/ubuntu12_32/steam`, `…/steamrt64/steam`) or its web helper, run from
/// Steam's own folders: what it starts is Steam's (its helpers; its games run under a reaper).
fn steam_client(argv: &[String], roots: &[PathBuf]) -> bool {
    argv.first()
        .is_some_and(|a| in_steam_folder(a, roots) && matches!(a.rsplit('/').next(), Some("steam" | "steamwebhelper")))
}

/// `pid` runs in Flatpak Steam's sandbox: the app scope systemd gives it
/// (`app-flatpak-com.valvesoftware.Steam-<n>.scope`). A game a launch started before it ran
/// `flatpak run` stays outside, whatever it is the child of.
fn in_flatpak_steam(proc_root: &Path, pid: i32) -> bool {
    std::fs::read_to_string(proc_root.join(pid.to_string()).join("cgroup"))
        .is_ok_and(|c| c.contains("app-flatpak-com.valvesoftware.Steam-"))
}

/// A process' command line (empty when unreadable).
fn argv(p: &ProcInfo) -> &[String] {
    p.cmdline.as_deref().unwrap_or_default()
}

/// Steam's program folders (what runs from them is Steam's own).
const STEAM_PROGRAM_DIRS: [&str; 4] = ["ubuntu12_32", "ubuntu12_64", "steamrt32", "steamrt64"];

/// `rest`, the parts of a path below a Steam install, is one of Steam's own programs: anything in
/// its program folders, or its crash reporter. The crash reporter is the one program in the
/// folders that otherwise hold Steam's libraries (`linux32`, `linux64`); it runs when the client
/// has crashed, so there is no client left to know it by. A game someone put into those folders
/// by hand stays a game.
fn steam_program_at(rest: &[&str]) -> bool {
    rest.first().is_some_and(|dir| STEAM_PROGRAM_DIRS.contains(dir))
        || matches!(rest, ["linux32" | "linux64", "steamerrorreporter"])
}

/// `path` (`.` and `..` resolved by its text) is one of Steam's own programs ([`steam_program_at`])
/// under a Steam install: a `.local/share/Steam` (also Flatpak's and Snap's) or a
/// `.steam/steam`, `.steam/root` or `.steam/debian-installation` anywhere in the path, or one of
/// `roots` (where those really are, [`steam_roots`]). Not just any folder called Steam: people
/// name drives that, and install games by hand into Steam's folder.
fn in_steam_folder(path: &str, roots: &[PathBuf]) -> bool {
    let path = normalized(path);
    let parts: Vec<&str> = path.split('/').collect();
    let usual = (0..parts.len().saturating_sub(3)).any(|i| {
        let w = &parts[i..];
        let root = (w[0] == ".local" && w[1] == "share" && w[2] == "Steam")
            || (w[1] == ".steam" && matches!(w[2], "steam" | "root" | "debian-installation"));
        root && steam_program_at(&w[3..])
    });
    let path = Path::new(&path);
    let below = |r: &PathBuf| path.strip_prefix(r).ok()?.to_str().map(|rest| rest.split('/').collect::<Vec<_>>());
    usual || roots.iter().filter_map(below).any(|rest| steam_program_at(&rest))
}

/// `path` with `.`, `..` and repeated `/` resolved by its text alone (no link is followed).
fn normalized(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut out: Vec<&str> = vec![];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            // Above `/` is `/`.
            ".." if absolute => {}
            _ => out.push(part),
        }
    }
    let joined = out.join("/");
    if absolute { format!("/{joined}") } else { joined }
}

/// Steam's logs from where they end now, to follow a launch through Steam (unit tests never read
/// the user's real ones).
pub(crate) fn steam_log_tail(starts_steam: bool) -> super::steam::logs::Tail {
    super::steam::logs::Tail::new(&if cfg!(test) { vec![] } else { steam_roots() }, starts_steam)
}

/// Where Steam is installed here, as its processes show it: its usual folders as they are and as
/// they resolve (Steam's launcher runs it from the real folder when its folder links to another
/// drive). Read once per look for running games.
pub(crate) fn steam_roots() -> Vec<PathBuf> {
    dirs::home_dir().map(|h| steam_roots_in(&h)).unwrap_or_default()
}

fn steam_roots_in(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    for rel in [
        ".steam/steam",
        ".steam/root",
        ".steam/debian-installation",
        ".local/share/Steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ] {
        let dir = home.join(rel);
        for d in [std::fs::canonicalize(&dir).ok(), Some(dir)].into_iter().flatten() {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// argv[0] of a Windows program (Wine / Proton), a known emulator, or a game-streaming /
/// cloud-gaming app.
fn looks_like_game_program(argv0: &str) -> bool {
    use std::sync::OnceLock;
    static EMULATORS: OnceLock<HashSet<String>> = OnceLock::new();
    // Wine shows Windows paths (`C:\Games\x.exe`, `Z:\…`): the name after the last separator.
    let name = argv0.rsplit(['/', '\\']).next().unwrap_or(argv0).to_ascii_lowercase();
    if name.ends_with(".exe") {
        // Wine's own helpers live as long as any Windows program does (and a few seconds more);
        // the program itself is what counts.
        const WINE_HELPERS: &[&str] = &[
            "services.exe",
            "winedevice.exe",
            "plugplay.exe",
            "explorer.exe",
            "rpcss.exe",
            "svchost.exe",
            "tabtip.exe",
            "conhost.exe",
            "start.exe",
            "rundll32.exe",
            "winemenubuilder.exe",
            "wineboot.exe",
            "mscorsvw.exe",
        ];
        return !WINE_HELPERS.contains(&name.as_str());
    }
    // Game streaming (Moonlight, PS Remote Play, Steam Remote Play's `ubuntu12_64/streaming_client`)
    // and cloud-gaming apps: while one runs, the pad plays a game on another machine.
    const STREAMING: &[&str] = &["moonlight", "moonlight-qt", "chiaki", "chiaki-ng", "streaming_client"];
    let emulators = EMULATORS.get_or_init(|| {
        crate::emulation::defs::all()
            .iter()
            .flat_map(|d| d.binaries.iter().copied())
            .chain(STREAMING.iter().copied())
            .chain(
                crate::cloud::Service::ALL.iter().flat_map(|s| s.apps().iter().flat_map(|a| a.procs.iter().copied())),
            )
            .map(|b| b.to_ascii_lowercase())
            .collect()
    });
    emulators.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pids no real process has here (above the usual pid_max), so nothing a test does can
    /// reach a real process even by mistake.
    const FAKE: i32 = 4_100_000;

    /// The background controller's safety check: Steam reapers, Windows programs (but not Wine's
    /// own helpers), emulators and programs from an installed game's folder count as a game.
    #[test]
    fn other_game_sees_games_started_elsewhere() {
        use fake::P;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proc");
        let me = FAKE + 99;
        fake::boot(&root, 1_700_000_000);
        fake::add(&root, P::new(me, 10, &["/usr/bin/lodestar"]));
        fake::add(&root, P::new(FAKE + 1, 20, &["/usr/bin/plasmashell"]));
        fake::add(&root, P::new(FAKE + 2, 30, &["C:\\windows\\system32\\services.exe"]));
        fake::add(&root, P::new(FAKE + 3, 30, &["/usr/bin/firefox", "--new-window"]));
        // The Steam client sitting open without a game (as measured on Steam 2026-11): the client,
        // its web helper, the runtime's launcher service and the shader pre-compiling it does
        // in the background.
        let steam = "/home/u/.local/share/Steam";
        fake::add(&root, P::new(FAKE + 10, 31, &["bash", &format!("{steam}/steam.sh"), "-srt-logger-opened"]));
        fake::add(&root, P::new(FAKE + 11, 31, &[&format!("{steam}/steamrt64/steam"), "-srt-logger-opened"]));
        fake::add(&root, P::new(FAKE + 12, 31, &["./steamwebhelper", "-nocrashdialog"]));
        fake::add(&root, P::new(FAKE + 13, 31, &[&format!("{steam}/steamrt64/steamwebhelper"), "--type=zygote"]));
        fake::add(
            &root,
            P::new(FAKE + 14, 31, &[&format!("{steam}/steamrt64/../ubuntu12_64/fossilize_replay"), "x.foz"]),
        );
        let srt = "pressure-vessel/libexec/steam-runtime-tools-0/x86_64-linux-gnu-srt-launcher-service";
        fake::add(
            &root,
            P::new(FAKE + 15, 31, &[&format!("{steam}/steamrt64/pv-runtime/steam-runtime-steamrt/{srt}")]),
        );
        let procs = read_procs_in(&root, true);
        let none = |dirs: &[PathBuf], procs: &[ProcInfo]| other_game(&[], procs, &root, me, dirs).is_none();
        assert!(none(&[], &procs), "desktop programs, Wine helpers and an idle Steam aren't games");
        let steam_lib = PathBuf::from("/mnt/games/SteamLibrary/steamapps/common/Celeste");
        assert!(none(&[steam_lib], &procs), "nor with a Steam game installed");

        let with = |p: P| {
            let d = tempfile::tempdir().unwrap();
            let r = d.path().join("proc");
            fake::boot(&r, 1_700_000_000);
            let exe = r.join(p.pid.to_string()).join("exe");
            fake::add(&r, p);
            (d, r, exe)
        };
        for argv in [
            &["/home/u/.local/share/Steam/ubuntu12_32/reaper", "SteamLaunch", "AppId=3999999901", "--", "x"][..],
            &["Z:\\home\\u\\Games\\Witcher\\witcher3.exe"][..],
            &["/app/bin/pcsx2-qt", "-batch"][..],
            &["/tmp/.mount_x/usr/bin/RPCS3"][..],
            &["/app/bin/moonlight", "stream", "desk", "Steam"][..],
            &["/home/u/.local/share/Steam/ubuntu12_64/streaming_client", "-steam"][..],
            &["/opt/BoosteroidGamesS.R.L./bin/Boosteroid"][..],
        ] {
            let (_d, r, _exe) = with(P::new(FAKE + 5, 40, argv));
            let procs = read_procs_in(&r, true);
            // `--running` says which process it was.
            let want = if argv.get(1) == Some(&"SteamLaunch") {
                "AppID 3999999901 (running in Steam)".to_string()
            } else {
                format!("process {} {}", FAKE + 5, argv[0])
            };
            assert_eq!(other_game(&[], &procs, &r, me, &[]).map(|o| o.describe(&[])), Some(want), "{argv:?}");
        }
        // A native game started from a desktop shortcut: its program is in an installed game's
        // folder.
        let game = dir.path().join("Games/Celeste");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Celeste.bin.x86_64"), b"").unwrap();
        let (_d, r, exe) = with(P::new(FAKE + 6, 50, &["./Celeste.bin.x86_64"]));
        std::os::unix::fs::symlink(game.join("Celeste.bin.x86_64"), &exe).unwrap();
        let procs = read_procs_in(&r, true);
        assert!(other_game(&[], &procs, &r, me, std::slice::from_ref(&game)).is_some());
        assert!(other_game(&[], &procs, &r, me, &[dir.path().join("Games/Other")]).is_none());
        // Lodestar itself never counts, nor do zombies.
        let (_d, r, _exe) = with(P::new(me, 60, &["C:\\x\\game.exe"]));
        assert!(other_game(&[], &read_procs_in(&r, true), &r, me, &[]).is_none());
        // What find_running reported (tags of another Lodestar run, reapers) counts as well, and
        // `--running` says which.
        let f = Found { what: FoundKind::Steam { appid: 7 }, procs: vec![], since: 0 };
        assert_eq!(other_game(&[f], &procs, &r, me, &[]), Some(OtherGame::Steam { appid: 7 }));
        let tagged = |foreign| Found {
            what: FoundKind::Tagged { id: 3, tag: "x".into(), foreign, ours: true },
            procs: vec![(FAKE + 77, 1)],
            since: 1,
        };
        let launch = other_game(&[tagged(false)], &procs, &r, me, &[]).unwrap();
        assert_eq!(launch, OtherGame::Launch { id: 3, foreign: false });
        // In plain words, with the library's names.
        let doom = crate::model::Game { id: 3, ..crate::model::Game::blank("DOOM") };
        assert_eq!(launch.describe(std::slice::from_ref(&doom)), "DOOM (started by an earlier Lodestar)");
        assert_eq!(launch.describe(&[]), "game 3 (started by an earlier Lodestar)");
        let foreign = other_game(&[tagged(true)], &procs, &r, me, &[]).unwrap();
        assert_eq!(foreign.describe(&[]), "game 3 (started by another Lodestar that still runs)");
        // Another library's launch counts too, but its game 3 isn't this library's.
        let mut elsewhere = tagged(true);
        elsewhere.what = FoundKind::Tagged { id: 3, tag: "x".into(), foreign: true, ours: false };
        let elsewhere = other_game(&[elsewhere], &procs, &r, me, &[]).unwrap();
        assert_eq!(elsewhere, OtherGame::OtherLibrary { foreign: true });
        assert_eq!(
            elsewhere.describe(std::slice::from_ref(&doom)),
            "another library's game (started by another Lodestar that still runs)"
        );
    }

    /// Steam's own processes, which a tag a launch gave Steam says nothing about (`without_steam`).
    #[test]
    fn steam_own_processes() {
        let v = |argv: &[&str]| argv.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let own = |argv: &[&str]| steam_own(&v(argv), false, &[]);
        for argv in [
            &["bash", "/home/u/.local/share/Steam/steam.sh", "-silent"][..],
            &["/bin/sh", "/usr/bin/steam", "-silent", "steam://rungameid/570"][..],
            &["/usr/lib/steam/bin_steam.sh", "-silent"][..],
            &["/home/u/.local/share/Steam/steamrt64/steam", "-srt-logger-opened"][..],
            &["/home/u/.steam/debian-installation/ubuntu12_32/steam"][..],
            &["/home/u/.steam/steam/ubuntu12_64/steamwebhelper", "--type=zygote"][..],
            &["/home/u/.local/share/Steam/steamrt64/pv-runtime/steam-runtime-steamrt/srt-logger"][..],
            &["/home/u/.var/app/com.valvesoftware.Steam/.local/share/Steam/ubuntu12_32/steam"][..],
            // The 32-bit runtime's shader work and game launcher, and the crash reporter.
            &["/home/u/.local/share/Steam/steamrt32/fossilize_replay"][..],
            &["/home/u/.local/share/Steam/steamrt32/gamelauncher"][..],
            &["/home/u/.local/share/Steam/linux32/steamerrorreporter"][..],
            &["/home/u/.steam/root/linux64/steamerrorreporter"][..],
            // Steam's own shell wrappers, shown as their interpreter.
            &["/bin/bash", "/home/u/.local/share/Steam/ubuntu12_64/steamwebhelper.sh", "-nocrashdialog"][..],
            &["/bin/bash", "/home/u/.local/share/Steam/ubuntu12_64/steamwebhelper_sniper_wrap.sh"][..],
            &["/bin/bash", "/home/u/.local/share/Steam/steamrt64/steamwebhelper.sh"][..],
            &["/bin/bash", "/home/u/.local/share/Steam/steamrt64/pv-run.sh", "./steamwebhelper"][..],
            &["/bin/sh", "/home/u/.local/share/Steam/ubuntu12_32/legacy-run-stub.sh"][..],
            &["sh", "/home/u/.local/share/Steam/ubuntu12_32/legacy-setup-stub.sh"][..],
            // As Steam itself writes it, and with doubled or `.` parts.
            &["/home/u/.local/share/Steam/steamrt64/../ubuntu12_64/fossilize_replay"][..],
            &["/home/u/.local/share//Steam/./ubuntu12_32/steam"][..],
        ] {
            assert!(own(argv), "{argv:?}");
        }
        for argv in [
            &["/usr/bin/gzdoom"][..],
            &["/g/steam"][..],
            &["bash", "/home/u/bin/play.sh"][..],
            // A game's own script in Steam's library, a script handed to a program that isn't a
            // shell.
            &["/bin/bash", "/home/u/.local/share/Steam/steamapps/common/Foo/start.sh"][..],
            &["/usr/bin/gzdoom", "/home/u/.local/share/Steam/steamrt64/pv-run.sh"][..],
            &["/home/u/.local/share/Steam/steamapps/common/Celeste/Celeste"][..],
            &["/mnt/g/SteamLibrary/steamapps/common/Doom/gzdoom"][..],
            // Out of Steam's program folders by `..`; a game put by hand into Steam's folder
            // (linux32 / linux64 hold Steam's libraries, and of its programs only the crash
            // reporter).
            &["/home/u/.local/share/Steam/ubuntu12_32/../steamapps/common/Doom/gzdoom"][..],
            &["/home/u/.local/share/Steam/linux64/MyGame/game.x86_64"][..],
            &["/home/u/.local/share/Steam/linux64/MyGame/steamerrorreporter"][..],
            &["/run/media/u/Steam/linux64/steamerrorreporter"][..],
            // A drive or folder someone called Steam, a web helper outside Steam (by its name
            // alone `./steamwebhelper` says nothing: it is Steam's as the client's child, or by
            // what it really runs, `runs_steam_program`).
            &["/run/media/u/Steam/Games/Foo/foo.x86_64"][..],
            &["/run/media/u/Steam/ubuntu12_32/foo"][..],
            &["/home/u/.steam/games/foo"][..],
            &["/g/steamwebhelper"][..],
            &["./steamwebhelper"][..],
            // Flatpak's launcher (gone a moment later): only its sandbox's scope counts.
            &["flatpak", "run", "com.valvesoftware.Steam", "-silent"][..],
            &[][..],
        ] {
            assert!(!own(argv), "{argv:?}");
        }
        // In Flatpak Steam's sandbox: Steam's, whatever its path.
        assert!(steam_own(&v(&["bwrap", "--args", "40", "/app/bin/steam-wrapper"]), true, &[]));
    }

    #[test]
    fn paths_are_normalized_by_their_text() {
        assert_eq!(normalized("/a/b/../c/./d//e"), "/a/c/d/e");
        assert_eq!(normalized("./steamwebhelper"), "steamwebhelper");
        assert_eq!(normalized("/../a"), "/a");
        assert_eq!(normalized("../a"), "../a");
    }

    /// Steam's folder linked to another drive: its launcher runs it from the real folder, which
    /// counts as Steam's once looked up; that drive's games don't.
    #[test]
    fn steam_moved_to_another_drive_is_found_where_it_really_is() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let real = dir.path().join("ssd/SteamInstall");
        std::fs::create_dir_all(real.join("steamrt64")).unwrap();
        std::fs::create_dir_all(home.join(".local/share")).unwrap();
        std::fs::create_dir_all(home.join(".steam")).unwrap();
        std::os::unix::fs::symlink(&real, home.join(".local/share/Steam")).unwrap();
        std::os::unix::fs::symlink(home.join(".local/share/Steam"), home.join(".steam/steam")).unwrap();
        let roots = steam_roots_in(&home);
        let real = std::fs::canonicalize(&real).unwrap();
        assert!(roots.contains(&real), "{roots:?}");
        let client = real.join("steamrt64/steam").to_string_lossy().into_owned();
        assert!(steam_client(std::slice::from_ref(&client), &roots));
        assert!(!steam_client(&[client], &[]), "not without looking it up");
        let program = |rel: &str| vec![real.join(rel).to_string_lossy().into_owned()];
        assert!(steam_own(&program("steamrt32/fossilize_replay"), false, &roots));
        assert!(steam_own(&program("linux32/steamerrorreporter"), false, &roots));
        assert!(!steam_own(&program("linux32/MyGame/game"), false, &roots));
        assert!(!steam_own(&program("steamapps/common/Foo/foo"), false, &roots));
    }

    /// Flatpak Steam's processes are told by their app scope; a game started beside it isn't in it.
    #[test]
    fn flatpak_steam_by_its_scope() {
        use fake::P;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proc");
        fake::boot(&root, 1_700_000_000);
        fake::add(&root, P::new(FAKE + 1, 10, &["bwrap", "--args", "40", "/app/bin/steam-wrapper"]));
        fake::add(&root, P::new(FAKE + 2, 11, &["/usr/bin/gzdoom"]));
        let scope = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-com.valvesoftware.Steam-4242.scope\n";
        std::fs::write(root.join((FAKE + 1).to_string()).join("cgroup"), scope).unwrap();
        std::fs::write(
            root.join((FAKE + 2).to_string()).join("cgroup"),
            "0::/user.slice/app.slice/app-lodestar.scope\n",
        )
        .unwrap();
        assert!(in_flatpak_steam(&root, FAKE + 1));
        assert!(!in_flatpak_steam(&root, FAKE + 2));
        assert!(!in_flatpak_steam(&root, FAKE + 3), "gone");
    }

    #[test]
    fn finds_games_tagged_by_an_earlier_lodestar_and_steam_reapers() {
        use fake::P;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let me = FAKE + 99;
        let dead = FAKE + 1; // the Lodestar that launched the game is gone
        let live = FAKE + 2; // another Lodestar (a `--play` shortcut) still runs
        let tag_dead = format!("{TAG_VAR}={dead}-11-1700000000000000000");
        let tag_live = format!("{TAG_VAR}={live}-12-1700000000000000001");
        let tag_me = format!("{TAG_VAR}={me}-13-1700000000000000002");
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(me, 10, &["/usr/bin/lodestar"]));
        fake::add(root, P::new(live, 20, &["/home/u/bin/lodestar", "--play", "12"]));
        // Game 11: a launcher that forked the game (both tagged), started at ticks 500 / 520.
        fake::add(root, P::new(FAKE + 10, 520, &["/g/game.exe"]).env(&[&tag_dead, "A=1"]));
        fake::add(root, P::new(FAKE + 11, 500, &["/g/launcher"]).env(&["X=1", &tag_dead]));
        fake::add(root, P::new(FAKE + 12, 600, &["/g12/run"]).env(&[&tag_live]));
        // This Lodestar's own launch: it follows those itself.
        fake::add(root, P::new(FAKE + 13, 700, &["/g13/run"]).env(&[&tag_me]));
        // Steam's reaper and its wrapper for AppId 570.
        fake::add(
            root,
            P::new(
                FAKE + 20,
                800,
                &["/s/steam-launch-wrapper", "--", "/s/reaper", "SteamLaunch", "AppId=570", "--", "/g/dota"],
            ),
        );
        fake::add(root, P::new(FAKE + 21, 801, &["/s/reaper", "SteamLaunch", "AppId=570", "--", "/g/dota"]));
        // Another library's Lodestar launched its own game 14 (another home, a portable copy) …
        let tag_other = format!("{TAG_VAR}={live}-14-1700000000000000003-0123abcd");
        fake::add(root, P::new(FAKE + 14, 710, &["/elsewhere/run"]).env(&[&tag_other]));
        // … and a test run its stand-in game 15 (left out).
        let tag_test = format!("{TAG_VAR}={live}-15-1700000000000000004-test1f2e");
        fake::add(root, P::new(FAKE + 15, 720, &["/tmp/stand-in"]).env(&[&tag_test]));
        // Unrelated: no tag, a garbage tag, a game whose arguments look like Steam's.
        fake::add(root, P::new(FAKE + 30, 900, &["/usr/bin/firefox"]).env(&["HOME=/home/u"]));
        let garbage = format!("{TAG_VAR}=nonsense");
        fake::add(root, P::new(FAKE + 31, 901, &["/x"]).env(&[&garbage]));
        fake::add(root, P::new(FAKE + 32, 902, &["/g/run", "AppId=10", "SteamLaunch"]));
        // Steam's setup step for another game it was asked to prepare (its install scripts, as
        // logged on a real launch): not that game running.
        let wrapper = "/s/steamrt64/steam-launch-wrapper";
        let setup = ["/s/steamrt64/reaper", "SteamLaunch", "AppId=4259190", "Install=1", "--", "/s/common/x/run"];
        fake::add(root, P::new(FAKE + 33, 903, &[&[wrapper, "--"][..], &setup[..]].concat()));
        fake::add(root, P::new(FAKE + 34, 904, &setup));
        let procs = read_procs_in(root, true);
        let found = find_running(&procs, root, me);
        assert_eq!(found.len(), 4, "{found:#?}");
        assert_eq!(
            found[0],
            Found {
                what: FoundKind::Steam { appid: 570 },
                procs: vec![(FAKE + 20, 800), (FAKE + 21, 801)],
                since: 800
            }
        );
        assert_eq!(
            found[1],
            Found {
                what: FoundKind::Tagged {
                    id: 11,
                    tag: tag_dead[TAG_VAR.len() + 1..].to_string(),
                    foreign: false,
                    ours: true
                },
                procs: vec![(FAKE + 10, 520), (FAKE + 11, 500)],
                since: 500,
            }
        );
        assert!(
            matches!(&found[2].what, FoundKind::Tagged { id: 12, foreign: true, ours: true, .. }),
            "a live Lodestar's launch is marked as followed by it: {:?}",
            found[2]
        );
        assert!(
            matches!(&found[3].what, FoundKind::Tagged { id: 14, ours: false, .. }),
            "another library's launch is marked: {:?}",
            found[3]
        );
        // Nothing running: nothing found.
        let empty = tempfile::tempdir().unwrap();
        fake::add(empty.path(), P::new(FAKE + 30, 900, &["/usr/bin/firefox"]));
        assert!(find_running(&read_procs_in(empty.path(), true), empty.path(), me).is_empty());
    }

    #[test]
    fn an_older_test_runs_stand_in_game_is_left_out() {
        use crate::procfs::fake::P;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let me = FAKE + 99;
        let (dead, real, test_argv, test_exe) = (FAKE + 1, FAKE + 2, FAKE + 3, FAKE + 4);
        let tag = |by: i32, id: i32| format!("{TAG_VAR}={by}-{id}-1700000000000000000");
        let tags = [tag(dead, 21), tag(real, 22), tag(test_argv, 23), tag(test_exe, 24)];
        fake::boot(root, 1_700_000_000);
        fake::add(root, P::new(me, 10, &["/usr/bin/lodestar"]));
        // An older Lodestar that still runs, and two test binaries of a branch without library
        // tags: one seen by its argv[0], one by its executable.
        fake::add(root, P::new(real, 11, &["/home/u/Applications/Lodestar.AppImage"]));
        fake::add(root, P::new(test_argv, 12, &["/w/target/release/deps/lodestar-0123abcd", "launch::"]));
        fake::add(root, P::new(test_exe, 13, &["lodestar-0123abcd"]));
        let exe = root.join(test_exe.to_string()).join("exe");
        std::os::unix::fs::symlink("/w/target/debug/deps/lodestar-0123abcd", exe).unwrap();
        for (i, t) in tags.iter().enumerate() {
            fake::add(root, P::new(FAKE + 20 + i as i32, 500, &["/g/run"]).env(&[t]));
        }
        let found = find_running(&read_procs_in(root, true), root, me);
        let ids: Vec<_> = found
            .iter()
            .filter_map(|f| match f.what {
                FoundKind::Tagged { id, foreign, ours, .. } => Some((id, foreign, ours)),
                FoundKind::Steam { .. } => None,
            })
            .collect();
        // The game a Lodestar launched before an update is still picked up, whether that
        // Lodestar is gone or still runs; the test runs' stand-ins are not.
        assert_eq!(ids, [(21, false, true), (22, true, true)], "{found:#?}");
    }

    #[test]
    fn tags_and_start_times() {
        // An older Lodestar's tag (no library) and today's.
        let old = Tag { lodestar: 1234, id: 56, library: None };
        assert_eq!(parse_tag("1234-56-1700000000123456789"), Some(old));
        assert_eq!(parse_tag("1234-56-1700000000123456789-0123abcd"), Some(Tag { library: Some("0123abcd"), ..old }));
        assert_eq!(parse_tag("1234-56"), None);
        assert_eq!(parse_tag("x-56-1"), None);
        assert_eq!(parse_tag("1234-56-1-"), None);
        assert_eq!(parse_tag("1234-56-1-ab-cd"), None);
        assert_eq!(parse_tag(""), None);
        // This Lodestar's own tags name its library; another library's don't count as its own.
        let own = new_tag(56);
        let t = parse_tag(&own).unwrap();
        assert_eq!((t.lodestar, t.id, t.library), (std::process::id() as i32, 56, Some(library_id())));
        assert!(t.is_this_library() && old.is_this_library());
        assert_eq!(parse_own_tag("1234-56-1700000000123456789"), Some(old));
        assert_eq!(parse_own_tag("1234-56-1700000000123456789-0123abcd"), None);
        // A test run's stand-in games carry the test binary's library, never a real one.
        assert!(parse_tag("1234-56-1-test1f2e").unwrap().is_test_run() && t.is_test_run());
        assert!(!parse_tag("1234-56-1-0123abcd").unwrap().is_test_run() && !old.is_test_run());
        // A real library is 8 hex digits of its folder, never the test binary's.
        let dir = tempfile::tempdir().unwrap();
        let id = library_id_of(dir.path());
        assert!(id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert_eq!(id, library_id_of(dir.path()), "stable");
        assert_ne!(id, library_id_of(&dir.path().join("other")));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert_eq!(library_id_of(&link), id, "a symlinked folder is the same library");
        // Pinned: a game launched before an update is adopted after it only while the new
        // Lodestar hashes the same folder to the same id. Never change this value.
        assert_eq!(library_id_of(Path::new("/nonexistent/lodestar-golden")), "426990cb");
        assert!(library_id().starts_with("test"));
        let dir = tempfile::tempdir().unwrap();
        fake::boot(dir.path(), 1_700_000_000);
        assert_eq!(boot_time(dir.path()), Some(1_700_000_000));
        assert_eq!(boot_time(&dir.path().join("nope")), None);
        // Started 500 ticks (5 s at 100 Hz) after boot; it is now 65 s after boot.
        let ago = started_ago(500, 1_700_000_000, 100, 1_700_000_065.0);
        assert_eq!(ago, Duration::from_secs(60));
        // A clock that went backwards never gives a negative age.
        assert_eq!(started_ago(500, 1_700_000_000, 100, 1_600_000_000.0), Duration::ZERO);
        assert!(clock_ticks() > 0);
    }

    fn adopt_msg(mode: Mode, known: &[(i32, u64)], age: u64) -> Adopt {
        Adopt {
            id: 11,
            mode,
            tag: format!("{}-11-1", FAKE + 1),
            folder: None,
            known: known.iter().copied().collect(),
            since: known.iter().map(|k| k.1).min().unwrap_or(0),
            age: Duration::from_secs(age),
        }
    }

    #[test]
    fn adopted_session_ends_with_its_processes_timed_from_the_real_start() {
        let now = Instant::now();
        let mut e = adopted_entry(1, adopt_msg(Mode::Session, &[(FAKE + 10, 500)], 3600), now);
        // Followed by its processes, never by a session id (0 would be the kernel's).
        assert_eq!((e.mode, e.session(), e.child_done), (Mode::Session, None, Some(None)));
        let mut game = p(FAKE + 10, 1, FAKE + 10, FAKE + 10);
        game.start = 500;
        let mut child = p(FAKE + 11, FAKE + 10, FAKE + 10, FAKE + 10);
        child.start = 510;
        let kthread = p(2, 0, 0, 0);
        let mut ev = vec![];
        assert!(!update_session(&mut e, &[kthread.clone(), game, child.clone()], &mut ev));
        // The launcher is gone, its child (the game) still runs.
        assert!(!update_session(&mut e, &[kthread.clone(), child], &mut ev));
        assert!(ev.is_empty());
        assert!(update_session(&mut e, &[kthread], &mut ev));
        let [LaunchEvent::Exited { id: 11, secs }] = ev.as_slice() else { panic!("{ev:?}") };
        assert!((3600..3610).contains(secs), "timed from the game's start: {secs}");
    }

    #[test]
    fn adopted_process_tracking_ends_with_the_first_process_not_its_leftovers() {
        let now = Instant::now();
        let mut e = adopted_entry(1, adopt_msg(Mode::Process, &[(FAKE + 10, 500)], 120), now);
        assert_eq!((e.mode, e.session()), (Mode::Process, None));
        let mut game = p(FAKE + 10, 1, FAKE + 10, FAKE + 10);
        game.start = 500;
        // Something it started that stays behind (an updater, say), reparented away later.
        let mut helper = p(FAKE + 11, FAKE + 10, FAKE + 10, FAKE + 10);
        helper.start = 510;
        let mut ev = vec![];
        assert!(!update_process(&mut e, &[game.clone(), helper.clone()], &mut ev));
        // Stop: the game and what it runs, never by a session id.
        let my = Myself { pid: FAKE + 99, pgrp: FAKE + 99, sid: FAKE + 98 };
        let kthread = p(2, 0, 0, 0);
        let procs = [kthread.clone(), game, helper.clone()];
        assert_eq!(stop_targets(&e, &procs, my), (vec![FAKE + 10], vec![FAKE + 10, FAKE + 11]));
        helper.ppid = 1;
        assert!(update_process(&mut e, &[kthread, helper], &mut ev), "ended with its first process");
        let [LaunchEvent::Exited { id: 11, secs }] = ev.as_slice() else { panic!("{ev:?}") };
        assert!((120..125).contains(secs), "{secs}");
    }

    #[test]
    fn adopted_steam_game_ends_when_its_reaper_does() {
        let t0 = Instant::now();
        let mut e = adopted_entry(1, adopt_msg(Mode::Steam { appid: 570 }, &[(FAKE + 20, 800)], 600), t0);
        assert_eq!(e.reapers, vec![FAKE + 20]);
        let mut reaper = p(FAKE + 20, 1, FAKE + 20, FAKE + 20);
        reaper.cmdline = Some(vec!["reaper".into(), "SteamLaunch".into(), "AppId=570".into()]);
        let mut ev = vec![];
        let to = Duration::from_secs(180);
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&reaper), &mut ev, t0, to));
        assert!(ev.is_empty(), "already started: no second Started");
        assert!(!update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(10), to));
        assert!(update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(11) + STEAM_GRACE, to));
        assert_eq!(ev, vec![LaunchEvent::Exited { id: 11, secs: 610 }]);
    }

    #[test]
    fn stop_of_an_adopted_game_signals_only_its_processes() {
        let my = Myself { pid: FAKE + 99, pgrp: FAKE + 99, sid: FAKE + 98 };
        let e = adopted_entry(1, adopt_msg(Mode::Session, &[(FAKE + 10, 1000)], 60), Instant::now());
        let mut game = p(FAKE + 10, 1, FAKE + 10, FAKE + 10);
        game.start = 1000;
        let child = p(FAKE + 11, FAKE + 10, FAKE + 10, FAKE + 10);
        // Shares the game's old session id but isn't the game's (nor a child of it).
        let same_session = p(FAKE + 12, 1, FAKE + 12, FAKE + 10);
        // The pid of a known process, reused by something else (another start time).
        let mut reused = p(FAKE + 13, 1, FAKE + 13, FAKE + 13);
        reused.start = 7;
        let procs = vec![
            p(1, 0, 1, 1),
            p(2, 0, 0, 0), // kernel thread: session / group 0
            game,
            child,
            same_session,
            reused,
            p(FAKE + 99, 1, FAKE + 99, FAKE + 98), // Lodestar itself
        ];
        assert_eq!(stop_targets(&e, &procs, my), (vec![FAKE + 10], vec![FAKE + 10, FAKE + 11]));
        // Steam: the reaper and what it runs; its group (shared with the Steam client) isn't.
        let e = adopted_entry(1, adopt_msg(Mode::Steam { appid: 570 }, &[(FAKE + 20, 5)], 60), Instant::now());
        let procs = vec![
            p(FAKE + 30, 1, FAKE + 30, FAKE + 30), // Steam client
            p(FAKE + 20, FAKE + 30, FAKE + 30, FAKE + 30),
            p(FAKE + 21, FAKE + 20, FAKE + 21, FAKE + 21),
            p(2, 0, 0, 0),
        ];
        assert_eq!(stop_targets(&e, &procs, my), (vec![], vec![FAKE + 20, FAKE + 21]));
    }

    /// Pause game through Steam: nothing is paused while Steam gets the game ready (its setup
    /// step, its shader processing), and once the game runs only Steam's reaper for it and what
    /// that runs are, never the Steam client, its helpers or its shader work.
    #[test]
    fn pausing_a_steam_game_waits_for_the_game_and_leaves_steam_alone() {
        let my = Myself { pid: FAKE + 99, pgrp: FAKE + 99, sid: FAKE + 98 };
        let t0 = Instant::now();
        let to = Duration::from_secs(180);
        let mut e = steam_entry(t0);
        let cmd = |pid: i32, ppid: i32, words: &[&str]| {
            let mut q = p(pid, ppid, FAKE + 30, FAKE + 30);
            q.cmdline = Some(words.iter().map(|w| w.to_string()).collect());
            q
        };
        let client = cmd(FAKE + 30, 1, &["/s/steam"]);
        let helper = cmd(FAKE + 31, FAKE + 30, &["/s/steamwebhelper"]);
        let shaders = cmd(
            FAKE + 32,
            FAKE + 30,
            &["/s/ubuntu12_64/fossilize_replay", "/l/steamapps/shadercache/570/fozpipelinesv6/steam.foz"],
        );
        let setup =
            cmd(FAKE + 33, FAKE + 30, &["/s/reaper", "SteamLaunch", "AppId=570", "Install=1", "--", "/x/setup"]);
        let mut ev = vec![];
        let preparing = vec![client.clone(), helper.clone(), shaders.clone(), setup];
        assert!(!update_steam(&mut e, 570, &preparing, &mut ev, t0, to));
        assert!(e.started.is_none() && e.reapers.is_empty());
        assert_eq!(pause_entry(&mut e), Err(PauseError::Starting), "Steam's work isn't the game");
        assert!(e.paused.is_none());
        // The game runs: its reaper shares the Steam client's group, so no group is signalled.
        let reaper = cmd(FAKE + 40, FAKE + 30, &["/s/reaper", "SteamLaunch", "AppId=570", "--", "/g/game"]);
        let mut game = p(FAKE + 41, FAKE + 40, FAKE + 41, FAKE + 41);
        game.cmdline = Some(vec!["/g/game".into()]);
        let running = vec![client.clone(), helper.clone(), shaders.clone(), reaper.clone(), game.clone()];
        assert!(!update_steam(&mut e, 570, &running, &mut ev, t0 + Duration::from_secs(5), to));
        assert!(e.started.is_some());
        assert_eq!(stop_targets(&e, &running, my), (vec![], vec![FAKE + 40, FAKE + 41]));
        // Steam's shader work beside the running game doesn't hold a pause up.
        assert!(!steam_starts_it_again(&e, &running));
        // Steam setting the game up again beside the reaper (a launcher of the game handing over
        // through Steam): the setup step is never a target, and Pause game waits.
        let setup2 = cmd(FAKE + 50, FAKE + 30, &["/s/reaper", "SteamLaunch", "AppId=570", "Install=1", "--", "/x/s"]);
        let both = vec![client.clone(), helper.clone(), reaper, game, setup2.clone()];
        assert!(!update_steam(&mut e, 570, &both, &mut ev, t0 + Duration::from_secs(6), to));
        assert_eq!(stop_targets(&e, &both, my), (vec![], vec![FAKE + 40, FAKE + 41]));
        assert!(steam_starts_it_again(&e, &both));
        // The reaper gone, Steam setting the game up again: seen running still, but nothing to
        // pause, and the pause is refused before anything is signalled.
        let again = vec![client, helper, setup2];
        assert!(!update_steam(&mut e, 570, &again, &mut ev, t0 + Duration::from_secs(7), to));
        assert!(e.started.is_some() && e.reapers.is_empty());
        assert!(steam_starts_it_again(&e, &again));
        assert_eq!(stop_targets(&e, &again, my), (vec![], vec![]));
        assert_eq!(pause_entry(&mut e), Err(PauseError::Starting));
        assert!(e.paused.is_none());
    }

    #[test]
    fn stop_asks_the_game_first_and_what_runs_it_once_it_has_gone() {
        let my = Myself { pid: FAKE + 99, pgrp: FAKE + 99, sid: FAKE + 98 };
        let k = |pid: i32| (pid, pid as u64 * 10);
        let none = |_: i32| false;
        // Steam's RetroArch: its runtime's wrappers, its script, RetroArch; plus a helper the
        // game left running on its own.
        let mut e = adopted_entry(1, adopt_msg(Mode::Session, &[k(FAKE + 10), k(FAKE + 14)], 60), Instant::now());
        let mut zombie = p(FAKE + 15, FAKE + 11, FAKE + 10, FAKE + 10);
        zombie.zombie = true;
        let mut procs = vec![
            p(1, 0, 1, 1),
            p(FAKE + 10, 1, FAKE + 10, FAKE + 10),         // bwrap
            p(FAKE + 11, FAKE + 10, FAKE + 10, FAKE + 10), // pv-adverb
            p(FAKE + 12, FAKE + 11, FAKE + 10, FAKE + 10), // sh retroarch.sh
            p(FAKE + 13, FAKE + 12, FAKE + 10, FAKE + 10), // retroarch
            p(FAKE + 14, 1, FAKE + 14, FAKE + 14),         // helper
            zombie,
            p(FAKE + 99, 1, FAKE + 99, FAKE + 98),
        ];
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &none), vec![k(FAKE + 13), k(FAKE + 14)]);
        // Each is asked once: a scan while RetroArch saves its settings sends nothing more.
        e.termed.extend(term_targets(&e, &procs, my, Ask::Leaves, &none));
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &none), vec![]);
        // RetroArch quit, its script stays: the script is asked next, then what ran it.
        procs.retain(|p| p.pid != FAKE + 13);
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &none), vec![k(FAKE + 12)]);
        e.termed.extend(term_targets(&e, &procs, my, Ask::Leaves, &none));
        procs.retain(|p| p.pid != FAKE + 12);
        // Only a zombie child left: pv-adverb counts as running nothing.
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &none), vec![k(FAKE + 11)]);
        // Asking everyone left reaches what runs the game too, but still nobody twice.
        assert_eq!(term_targets(&e, &procs, my, Ask::All, &none), vec![k(FAKE + 10), k(FAKE + 11)]);
        e.termed.extend(term_targets(&e, &procs, my, Ask::All, &none));
        assert_eq!(term_targets(&e, &procs, my, Ask::All, &none), vec![]);
    }

    #[test]
    fn display_and_d_bus_helpers_are_asked_once_the_game_has_gone() {
        let my = Myself { pid: FAKE + 99, pgrp: FAKE + 99, sid: FAKE + 98 };
        let k = |pid: i32| (pid, pid as u64 * 10);
        // gamescope with its Xwayland and the game; a Flatpak's D-Bus proxy under its bubblewrap.
        let helpers = [FAKE + 10, FAKE + 11, FAKE + 20, FAKE + 21];
        let helper = |pid: i32| helpers.contains(&pid);
        let mut e = adopted_entry(1, adopt_msg(Mode::Session, &[k(FAKE + 10), k(FAKE + 20)], 60), Instant::now());
        let mut procs = vec![
            p(FAKE + 10, 1, FAKE + 10, FAKE + 10),         // gamescope
            p(FAKE + 11, FAKE + 10, FAKE + 10, FAKE + 10), // Xwayland
            p(FAKE + 12, FAKE + 10, FAKE + 10, FAKE + 10), // the game
            p(FAKE + 20, 1, FAKE + 20, FAKE + 20),         // bwrap
            p(FAKE + 21, FAKE + 20, FAKE + 20, FAKE + 20), // xdg-dbus-proxy
        ];
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &helper), vec![k(FAKE + 12)]);
        // Asking everyone (the game is slow to quit) still leaves them be.
        assert_eq!(term_targets(&e, &procs, my, Ask::All, &helper), vec![k(FAKE + 12)]);
        e.termed.insert(k(FAKE + 12));
        assert_eq!(term_targets(&e, &procs, my, Ask::All, &helper), vec![]);
        procs.retain(|p| p.pid != FAKE + 12);
        assert_eq!(term_targets(&e, &procs, my, Ask::Leaves, &helper), vec![k(FAKE + 11), k(FAKE + 21)]);
        // Without a game in between, a helper is asked like anything else.
        let alone = vec![p(FAKE + 10, 1, FAKE + 10, FAKE + 10)];
        let e = adopted_entry(2, adopt_msg(Mode::Session, &[k(FAKE + 10)], 60), Instant::now());
        assert_eq!(term_targets(&e, &alone, my, Ask::Leaves, &helper), vec![k(FAKE + 10)]);
    }

    #[test]
    fn helpers_are_known_by_their_command_name() {
        let dir = tempfile::tempdir().unwrap();
        for (pid, comm) in [(1, "Xwayland\n"), (2, "xdg-dbus-proxy\n"), (3, "retroarch\n"), (4, "Xwaylandx\n")] {
            std::fs::create_dir_all(dir.path().join(pid.to_string())).unwrap();
            std::fs::write(dir.path().join(pid.to_string()).join("comm"), comm).unwrap();
        }
        let found: Vec<i32> = (1..=5).filter(|&pid| is_helper(dir.path(), pid)).collect();
        assert_eq!(found, vec![1, 2]);
    }

    #[test]
    fn a_game_is_adopted_once() {
        let (ev_tx, _ev_rx) = unbounded();
        let (tx, _rx) = unbounded();
        let mut m = Monitor {
            ctx: egui::Context::default(),
            ev_tx,
            tx,
            every: Duration::from_secs(1),
            steam_timeout: Duration::from_secs(1),
            entries: vec![],
            next_token: 1,
        };
        assert!(m.handle(Msg::Adopt(adopt_msg(Mode::Session, &[(FAKE + 10, 5)], 1))));
        assert!(!m.handle(Msg::Adopt(adopt_msg(Mode::Session, &[(FAKE + 10, 5)], 1))));
        assert_eq!(m.entries.len(), 1);
    }

    fn p(pid: i32, ppid: i32, pgrp: i32, sid: i32) -> ProcInfo {
        ProcInfo { pid, ppid, pgrp, sid, start: pid as u64 * 10, zombie: false, cmdline: None }
    }

    #[test]
    fn stat_parsing() {
        let s = "1234 (my (weird) game) S 1 1234 1234 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 3 0 98765 1000 10 18446744073709551615";
        let p = parse_stat(1234, s).unwrap();
        assert_eq!((p.ppid, p.pgrp, p.sid, p.start, p.zombie), (1, 1234, 1234, 98765, false));
        assert!(parse_stat(1, "garbage").is_none());
        assert!(parse_stat(1, "1 (x) Z 1 2").is_none());
        let z = "7 (x) Z 1 7 7 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 55 0 0";
        assert!(parse_stat(7, z).unwrap().zombie);
    }

    #[test]
    fn members_follow_session_group_and_descendants() {
        let procs = vec![
            p(100, 1, 100, 100),   // launcher (session leader)
            p(101, 1, 101, 100),   // forked, own group, same session
            p(200, 1, 200, 200),   // escaped via setsid, but we saw it before…
            p(201, 200, 200, 200), // …and its child
            p(300, 1, 300, 300),   // unrelated
            p(400, 101, 400, 400), // child of a member that called setsid
        ];
        let known: HashSet<(i32, u64)> = [(200, 2000)].into_iter().collect();
        let mut m: Vec<i32> = session_members(Some(100), &known, &procs).iter().map(|p| p.pid).collect();
        m.sort();
        assert_eq!(m, vec![100, 101, 200, 201, 400]);
        // Reused pid (different start time) is not "known".
        let known: HashSet<(i32, u64)> = [(200, 1)].into_iter().collect();
        let mut m: Vec<i32> = session_members(Some(100), &known, &procs).iter().map(|p| p.pid).collect();
        m.sort();
        assert_eq!(m, vec![100, 101, 400]);
    }

    #[test]
    fn reused_session_id_is_not_followed() {
        let procs = vec![p(100, 1, 100, 100), p(101, 100, 100, 100), p(7, 1, 7, 7)];
        let known: HashSet<(i32, u64)> = [(7, 70)].into_iter().collect();
        let m: Vec<i32> = session_members(None, &known, &procs).iter().map(|p| p.pid).collect();
        assert_eq!(m, vec![7]);
    }

    #[test]
    fn reaper_detection() {
        let c: Vec<String> =
            ["/x/reaper", "SteamLaunch", "AppId=570", "--", "/x/game"].iter().map(|s| s.to_string()).collect();
        assert!(is_reaper_for(&c, "AppId=570"));
        assert!(!is_reaper_for(&c, "AppId=57"));
        let no: Vec<String> = ["steam", "AppId=570"].iter().map(|s| s.to_string()).collect();
        assert!(!is_reaper_for(&no, "AppId=570"));
        let v = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        // Reaper started through steam-launch-wrapper (newer clients).
        let wrapped = v(&[
            "/s/ubuntu12_32/steam-launch-wrapper",
            "--",
            "/s/ubuntu12_32/reaper",
            "SteamLaunch",
            "AppId=570",
            "--",
            "/s/common/SteamLinuxRuntime_sniper/_v2-entry-point",
            "--verb=waitforexitandrun",
            "--",
            "/s/common/Proton/proton",
            "waitforexitandrun",
            "/g/game.exe",
        ]);
        assert!(is_reaper_for(&wrapped, "AppId=570"));
        // Non-Steam shortcut: 32-bit appid.
        let sc = v(&["reaper", "SteamLaunch", "AppId=3123456789", "--", "/opt/x/run"]);
        assert!(is_reaper_for(&sc, "AppId=3123456789"));
        // `AppId=` only counts before the game command, right after `SteamLaunch`.
        let game_args = v(&["reaper", "SteamLaunch", "AppId=10", "--", "/g/run", "AppId=570"]);
        assert!(!is_reaper_for(&game_args, "AppId=570"));
        assert!(is_reaper_for(&game_args, "AppId=10"));
        let not_reaper = v(&["/g/run", "AppId=570", "SteamLaunch"]);
        assert!(!is_reaper_for(&not_reaper, "AppId=570"));
        assert_eq!(reaper_appid(&wrapped), Some(570));
        assert_eq!(game_reaper_appid(&wrapped), Some(570));
        assert_eq!(reaper_appid(&not_reaper), None);
        // Steam's setup step for the game (install scripts, uninstall): Steam runs it under the
        // game's AppId, but it isn't the game.
        let setup = v(&[
            "/s/steamrt64/steam-launch-wrapper",
            "--",
            "/s/steamrt64/reaper",
            "SteamLaunch",
            "AppId=2679460",
            "Install=1",
            "--",
            "/s/common/SteamLinuxRuntime_4/_v2-entry-point",
            "--verb=run",
        ]);
        assert!(!is_reaper_for(&setup, "AppId=2679460"));
        assert_eq!(reaper_appid(&setup), Some(2679460), "still what Steam runs for that game");
        assert_eq!(game_reaper_appid(&setup), None);
        assert_eq!(setup_reaper_appid(&setup), Some(2679460));
        assert_eq!(setup_reaper_appid(&wrapped), None);
        let uninstall = v(&["reaper", "SteamLaunch", "AppId=570", "Uninstall=1", "--", "/x/uninstall"]);
        assert_eq!((game_reaper_appid(&uninstall), reaper_appid(&uninstall)), (None, Some(570)));
        // Only the reaper's own words: a game given `Install=1` is still the game.
        let game_args = v(&["reaper", "SteamLaunch", "AppId=570", "--", "/g/setup.sh", "Install=1"]);
        assert!(is_reaper_for(&game_args, "AppId=570"));
        assert_eq!(game_reaper_appid(&game_args), Some(570));
        let zero = v(&["reaper", "SteamLaunch", "AppId=570", "Install=0", "--", "/g/run"]);
        assert!(is_reaper_for(&zero, "AppId=570"));
    }

    /// Resumed (or stopped) during the grace period after a paused game went: the pause counts
    /// only up to when it went. (Steam mode with no reapers: nothing is signalled.)
    #[test]
    fn a_pause_resumed_after_the_game_went_counts_up_to_its_end() {
        let now = Instant::now();
        let ago = |s| now.checked_sub(Duration::from_secs(s)).unwrap();
        let mut e = adopted_entry(
            1,
            Adopt {
                id: 9,
                mode: Mode::Steam { appid: 570 },
                tag: String::new(),
                folder: None,
                known: HashSet::new(),
                since: 0,
                age: Duration::from_secs(60),
            },
            now,
        );
        e.paused = Some(Frozen::new(ago(20)));
        e.gone_since = Some(ago(12));
        resume_entry(&mut e);
        assert!(e.paused.is_none());
        assert_eq!(e.paused_total.as_secs(), 8);
        // Still there (no `gone_since`): counted to now.
        e.paused = Some(Frozen::new(ago(5)));
        e.gone_since = None;
        resume_entry(&mut e);
        assert_eq!(e.paused_total.as_secs(), 13);
    }

    /// A launch through Steam (game 9, AppId 570) made at `created`, nothing seen yet.
    fn steam_entry(created: Instant) -> Entry {
        Entry {
            token: 1,
            id: 9,
            mode: Mode::Steam { appid: 570 },
            sid: 1,
            child_start: None,
            sid_reused: false,
            child_done: None,
            created,
            started: None,
            known: HashSet::new(),
            reapers: vec![],
            gone_since: None,
            tag: String::new(),
            untagged: HashSet::new(),
            log: PathBuf::new(),
            stopping: false,
            term_sent: None,
            termed: HashSet::new(),
            killed: false,
            folder: None,
            in_folder: HashSet::new(),
            not_in_folder: HashSet::new(),
            folder_seen: false,
            adopted: false,
            paused: None,
            paused_total: Duration::ZERO,
            helper: false,
            heroic: false,
            step: None,
            busy_at: None,
            steam_logs: None,
            sent: Default::default(),
            steam_said: Default::default(),
            step_since: None,
        }
    }

    #[test]
    fn steam_state_machine() {
        let t0 = Instant::now();
        let mut e = steam_entry(t0);
        let mut reaper = p(50, 1, 50, 50);
        reaper.cmdline = Some(vec!["reaper".into(), "SteamLaunch".into(), "AppId=570".into()]);
        let mut ev = vec![];
        let to = Duration::from_secs(180);
        assert!(!update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(5), to));
        assert!(ev.is_empty());
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&reaper), &mut ev, t0 + Duration::from_secs(10), to));
        assert_eq!(ev, vec![LaunchEvent::Started { id: 9 }]);
        // Reaper gone: nothing yet (grace period) …
        assert!(!update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(70), to));
        assert_eq!(ev.len(), 1);
        // … it comes back (Steam's pre-launch step ended, the real game started): still running.
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&reaper), &mut ev, t0 + Duration::from_secs(80), to));
        assert_eq!(ev.len(), 1);
        assert!(!update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(100), to));
        // 25 s of it paused (Pause game): left out of the time played.
        e.paused_total = Duration::from_secs(25);
        // Gone for the whole grace period: exited, timed to when it disappeared.
        assert!(update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(101) + STEAM_GRACE, to));
        assert_eq!(ev[1], LaunchEvent::Exited { id: 9, secs: 65 });
        e.paused_total = Duration::ZERO;
        // Ended while paused (killed from outside): the pause counts up to when it went, not
        // through the grace period after.
        e.paused = Some(Frozen::new(t0 + Duration::from_secs(95)));
        assert_eq!(e.played_secs(Duration::from_secs(90), t0 + Duration::from_secs(100)), 85);
        assert_eq!(e.played_secs(Duration::from_secs(90), t0 + Duration::from_secs(150)), 35);
        e.paused = None;
        e.gone_since = None;
        // Never seen -> silent stop after the timeout.
        e.started = None;
        ev.clear();
        assert!(!update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(179), to));
        assert!(update_steam(&mut e, 570, &[], &mut ev, t0 + Duration::from_secs(181), to));
        assert_eq!(ev, vec![LaunchEvent::Exited { id: 9, secs: 0 }]);
    }

    /// A launch sent to the Steam that runs as pid 7, its command done.
    fn sent_entry(t0: Instant) -> Entry {
        let mut e = steam_entry(t0);
        e.child_done = Some(None);
        e.sent.clients = vec![SteamPid { pid: 7, start: 1 }];
        e.sent.again = Some(Box::new(crate::launch::spawn::tests::job(9)));
        e
    }

    fn cmd(pid: i32, words: &str) -> ProcInfo {
        let mut x = p(pid, 1, pid, pid);
        (x.start, x.cmdline) = (1, Some(words.split(' ').map(str::to_string).collect()));
        x
    }

    const STEAM: &str = "/home/u/.local/share/Steam/ubuntu12_32/steam";

    /// Looks at these processes, each this many seconds after the launch: the events, and whether
    /// the launch ended or is to be sent again.
    fn looks(e: &mut Entry, looks: &[(u64, &[ProcInfo])]) -> (Vec<LaunchEvent>, bool, bool) {
        let (t0, mut ev, mut done) = (e.created, vec![], false);
        for (secs, procs) in looks {
            assert!(!done && !e.sent.lost, "{secs}: {ev:?}");
            let now = t0 + Duration::from_secs(*secs);
            done = update_steam(e, 570, procs, &mut ev, now, Duration::from_secs(180));
        }
        (ev, done, e.sent.lost)
    }

    #[test]
    fn a_launch_goes_out_again_when_its_steam_has_closed() {
        let steam = [cmd(7, STEAM)];
        let mut e = sent_entry(Instant::now());
        // Not while it closes, nor in the moment after (it may restart itself).
        assert_eq!(looks(&mut e, &[(1, &steam), (8, &steam), (10, &[])]), (vec![], false, false));
        assert_eq!(looks(&mut e, &[(11, &[])]), (vec![], false, true));

        // Restarting itself to update, its script stays: no second Steam. The link went with the
        // old client, so the new one gets it.
        let script = [cmd(6, "/bin/bash /home/u/.local/share/Steam/steam.sh")];
        let new = [script[0].clone(), cmd(8, STEAM)];
        let mut e = sent_entry(Instant::now());
        assert_eq!(looks(&mut e, &[(1, &steam), (2, &script), (60, &script)]), (vec![], false, false));
        assert_eq!(looks(&mut e, &[(61, &new)]), (vec![], false, false));
        assert_eq!(looks(&mut e, &[(62, &new)]), (vec![], false, true));
        // A Steam this launch started had got to the game, and the player opened it anew at once.
        let mut e = sent_entry(Instant::now());
        (e.sent.starts, e.sent.clients) = (true, vec![]);
        e.steam_said.take(crate::launch::steam::logs::Said::Step(crate::launch::SteamStep::Cloud));
        assert!(looks(&mut e, &[(1, &steam), (2, &new), (3, &new)]).2);
        // Flatpak's command outlives the client it became.
        let mut e = sent_entry(Instant::now());
        e.child_done = None;
        assert!(looks(&mut e, &[(1, &steam), (3, &[]), (4, &[])]).2);

        // Its command still hands the link over, or has become the client itself.
        let mut e = sent_entry(Instant::now());
        e.child_done = None;
        assert_eq!(looks(&mut e, &[(1, &steam), (5, &[]), (60, &new)]), (vec![], false, false));
        // Steam's own work on the game goes on: not gone.
        let setup = [cmd(8, "/s/reaper SteamLaunch AppId=570 Install=1 -- /g/setup")];
        let mut e = sent_entry(Instant::now());
        assert!(!looks(&mut e, &[(1, &setup), (60, &setup)]).2);
    }

    #[test]
    fn a_launch_isnt_sent_again_after_steam_answered_it() {
        use crate::launch::steam::logs::Said;
        use crate::launch::{SteamAsk, SteamStep};
        let end = |why: &str| {
            let error = format!("{why}. Press Play to try again.");
            vec![LaunchEvent::Failed { id: 9, error }, LaunchEvent::Exited { id: 9, secs: 0 }]
        };
        let closed = end("Steam closed before it started the game");
        let (steam, none): ([ProcInfo; 1], [ProcInfo; 0]) = ([cmd(7, STEAM)], []);
        let gone: [(u64, &[ProcInfo]); 3] = [(1, &steam), (10, &none), (11, &none)];
        // Sent again already: the player is told soon.
        let mut e = sent_entry(Instant::now());
        e.sent.again = None;
        assert_eq!(looks(&mut e, &gone), (closed.clone(), true, false));
        // Its question (declined by closing Steam, even if a step followed), or the game may have
        // come and gone already.
        for step in [SteamStep::Cloud, SteamStep::Launching] {
            let mut e = sent_entry(Instant::now());
            e.sent.asked = step == SteamStep::Cloud;
            e.steam_said.take(Said::Step(step));
            let (ev, done, again) = looks(&mut e, &gone);
            assert_eq!((&ev[ev.len() - 2..], done, again), (&closed[..], true, false), "{step:?}");
        }
        e = sent_entry(Instant::now());
        e.steam_said.take(Said::Asks(SteamAsk::Licence));
        e.sent.asked = true;
        assert!(looks(&mut e, &gone).1);
        // An error is said for a while, as always.
        let mut e = sent_entry(Instant::now());
        e.steam_said.take(Said::Failed(18));
        let (ev, done, again) = looks(&mut e, &[(1, &steam), (3, &none), (5, &none)]);
        assert_eq!((ev.len(), done, again), (1, false, false), "{ev:?}");

        // A Steam this launch started: only once it had got to the game (else its sign-in was
        // closed, or it can't start).
        let cold = |step: Option<SteamStep>| {
            let mut e = sent_entry(Instant::now());
            (e.sent.starts, e.sent.clients) = (true, vec![]);
            step.into_iter().for_each(|s| e.steam_said.take(Said::Step(s)));
            e
        };
        assert_eq!(looks(&mut cold(None), &gone), (closed, true, false));
        assert!(looks(&mut cold(Some(SteamStep::Cloud)), &gone).2);
        // None was ever seen: it may only take a while to be told.
        let mut e = cold(None);
        assert_eq!(looks(&mut e, &[(1, &none), (20, &none)]), (vec![], false, false));
        assert_eq!(looks(&mut e, &[(21, &none)]), (end("Steam didn't start"), true, false));
    }

    /// Steam's setup step for the game (`SteamLaunch AppId=<id> Install=1`) runs before the
    /// game, under its AppId, for up to a minute on a cold start; then Steam may wait on its
    /// shaders. Neither is the game: it starts with the game's own reaper, and nothing "ends"
    /// in between (found launching Metaphor: ReFantazio, which "exited after 56 s" before it had
    /// started). Each step is said (the Starting line) and keeps the wait going.
    #[test]
    fn steams_setup_step_is_not_the_game() {
        let t0 = Instant::now();
        let mut e = steam_entry(t0);
        let mut setup = p(50, 1, 50, 50);
        setup.cmdline =
            Some(["reaper", "SteamLaunch", "AppId=570", "Install=1", "--", "/x/run"].map(String::from).to_vec());
        let mut game = p(60, 1, 60, 60);
        game.cmdline = Some(["reaper", "SteamLaunch", "AppId=570", "--", "/g/dota"].map(String::from).to_vec());
        let mut ev = vec![];
        let to = Duration::from_secs(180);
        let at = |s: u64| t0 + Duration::from_secs(s);
        let prep = |step| LaunchEvent::Preparing { id: 9, step };
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&setup), &mut ev, at(5), to));
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&setup), &mut ev, at(60), to));
        assert!(e.started.is_none() && e.reapers.is_empty(), "{ev:?}");
        assert_eq!(ev, vec![prep(Some(SteamStep::Setup))], "said once");
        // The step ended, Steam processes the game's shaders (its own fossilize_replay; another
        // game's shaders don't count): still waiting, nothing ended, and said so.
        let foz = |pid, app: u32| {
            let mut f = p(pid, 1, pid, pid);
            let cache = format!("/mnt/lib/steamapps/shadercache/{app}/fozpipelinesv6/steam_pipeline_cache.foz");
            f.cmdline = Some(vec![
                "/home/u/.local/share/Steam/steamrt64/../ubuntu12_64/fossilize_replay".into(),
                "--master-process".into(),
                cache,
            ]);
            f
        };
        let other = [foz(70, 4259190)];
        assert!(!update_steam(&mut e, 570, &other, &mut ev, at(61), to));
        assert_eq!(ev[1..], [prep(None)]);
        let shaders = [foz(71, 570), foz(72, 4259190)];
        assert!(!update_steam(&mut e, 570, &shaders, &mut ev, at(62), to));
        assert_eq!(ev[2..], [prep(Some(SteamStep::Shaders(None)))]);
        // Shaders for minutes (Steam's window waits on the player): no timeout meanwhile, and
        // the wait counts from the last time Steam was seen at it.
        assert!(!update_steam(&mut e, 570, &shaders, &mut ev, at(400), to));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(401), to));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(570), to));
        assert_eq!(ev[3..], [prep(None)]);
        // The game's own reaper: started now.
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&game), &mut ev, at(575), to));
        assert_eq!(ev[4..], [LaunchEvent::Started { id: 9 }]);
        assert_eq!(e.reapers, vec![60]);
        assert_eq!(e.step, None);
        // Never started, Steam idle long enough after its last step: given up.
        let mut e = steam_entry(t0);
        let mut ev = vec![];
        assert!(!update_steam(&mut e, 570, &shaders, &mut ev, at(100), to));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(279), to));
        assert!(update_steam(&mut e, 570, &[], &mut ev, at(281), to));
        assert_eq!(ev.last(), Some(&LaunchEvent::Exited { id: 9, secs: 0 }));
        assert!(shader_appid(&["fossilize_replay".to_string(), "/x/shadercache/abc/y.foz".into()]).is_none());
        assert!(shader_appid(&["/bin/cp".to_string(), "/x/shadercache/570/y.foz".into()]).is_none());
    }

    /// With Steam's logs: each step as Steam writes it, its shader progress, a question that
    /// keeps the wait going however long, and Steam giving up ending the launch soon after.
    #[test]
    fn steams_logs_say_each_step_as_it_happens() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let console = root.join("logs/console_log.txt");
        let shader = root.join("logs/shader_log.txt");
        std::fs::write(&console, "[old] GameAction [AppID 570, ActionID 1] : LaunchApp changed task to Completed\n")
            .unwrap();
        std::fs::write(&shader, "").unwrap();
        let log = |path: &std::path::Path, text: &str| {
            let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
            writeln!(f, "[2026-12-19 21:02:18] {text}").unwrap();
        };
        let ga = |rest: &str| format!("GameAction [AppID 570, ActionID 1] : LaunchApp {rest}");
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let to = Duration::from_secs(180);
        let prep = |step| LaunchEvent::Preparing { id: 9, step };
        let mut e = steam_entry(t0);
        e.steam_logs = Some(super::super::steam::logs::Tail::new(std::slice::from_ref(&root), true));
        let mut ev = vec![];
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(1), to));
        assert!(ev.is_empty(), "the line from before the launch isn't read: {ev:?}");
        log(&console, &ga("changed task to CheckShaderDepotManifest with \"\""));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(2), to));
        log(&console, &ga("changed task to ProcessingShaderCache with \"\""));
        log(&console, &ga("waiting for user response to ProcessingShaderCache \"\""));
        log(&shader, "Still replaying 570 (15%, 9641/31843).");
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(3), to));
        assert_eq!(ev, vec![prep(Some(SteamStep::Setup)), prep(Some(SteamStep::Shaders(Some(15))))]);
        // Silence for longer than the wait: given up as before.
        let mut quiet = steam_entry(t0);
        quiet.steam_logs = Some(super::super::steam::logs::Tail::new(std::slice::from_ref(&root), true));
        let mut qev = vec![];
        assert!(update_steam(&mut quiet, 570, &[], &mut qev, at(181), to));
        // A question in Steam's window: the wait goes on however long the player takes.
        log(&console, &ga("waiting for user response to ShowEula \"\""));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(4), to));
        assert_eq!(ev[2..], [prep(Some(SteamStep::Asks(crate::launch::SteamAsk::Licence)))]);
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(800), to));
        log(&console, &ga("continues with user response \"0\""));
        log(&console, &ga("failed with AppError_18 with \"\""));
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(801), to));
        assert_eq!(ev[3..], [prep(Some(SteamStep::Failed(18)))]);
        // Steam gave up: said for a few seconds, then the launch ends.
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(801) + STEAM_FAILED_SHOWN, to));
        assert!(update_steam(&mut e, 570, &[], &mut ev, at(802) + STEAM_FAILED_SHOWN, to));
        assert_eq!(ev.last(), Some(&LaunchEvent::Exited { id: 9, secs: 0 }));
    }

    /// Steam's question the player dismissed (Steam logs nothing more) keeps the launch waiting
    /// for a long while, not for ever; so does a download.
    #[test]
    fn a_dismissed_steam_question_ends_the_wait_in_the_end() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let console = root.join("logs/console_log.txt");
        std::fs::write(&console, "").unwrap();
        let t0 = Instant::now();
        let to = Duration::from_secs(180);
        for (line, longest) in [
            ("waiting for user response to SynchronizingCloud \"syncfailed\"", STEAM_QUESTION_WAIT),
            ("changed task to DownloadingDepots with \"\"", STEAM_DOWNLOAD_WAIT),
        ] {
            let mut e = steam_entry(t0);
            e.steam_logs = Some(super::super::steam::logs::Tail::new(std::slice::from_ref(&root), true));
            let mut f = std::fs::OpenOptions::new().append(true).open(&console).unwrap();
            writeln!(f, "[t] GameAction [AppID 570, ActionID 1] : LaunchApp {line}").unwrap();
            let mut ev = vec![];
            let mut now = t0;
            // Looked at every second, as the monitor does.
            let ended = loop {
                now += Duration::from_secs(1);
                if update_steam(&mut e, 570, &[], &mut ev, now, to) {
                    break now - t0;
                }
                assert!(now - t0 < longest + to + Duration::from_secs(5), "{line}: never ends");
            };
            assert!(ended > longest, "{line}: waits while Steam may still be busy ({ended:?})");
        }
    }

    /// A started game that Steam starts again (its launcher hands over through Steam) isn't
    /// over while Steam runs its setup step and then its shaders, however long; Steam's shader
    /// work after the game ended, with no setup step first, doesn't keep it running.
    #[test]
    fn a_restart_through_steams_setup_step_is_still_the_game() {
        let t0 = Instant::now();
        let mut e = steam_entry(t0);
        let mut game = p(60, 1, 60, 60);
        game.cmdline = Some(["reaper", "SteamLaunch", "AppId=570", "--", "/g/dota"].map(String::from).to_vec());
        let mut setup = p(70, 1, 70, 70);
        setup.cmdline =
            Some(["reaper", "SteamLaunch", "AppId=570", "Install=1", "--", "/x/run"].map(String::from).to_vec());
        let mut foz = p(80, 1, 80, 80);
        foz.cmdline = Some(vec![
            "/s/ubuntu12_64/fossilize_replay".into(),
            "/l/steamapps/shadercache/570/fozpipelinesv6/steam_pipeline_cache.foz".into(),
        ]);
        let mut ev = vec![];
        let to = Duration::from_secs(180);
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&game), &mut ev, at(1), to));
        // Setup for a minute, then shaders for a minute: still running.
        for s in 2..62 {
            assert!(!update_steam(&mut e, 570, std::slice::from_ref(&setup), &mut ev, at(s), to), "{ev:?}");
        }
        for s in 62..122 {
            assert!(!update_steam(&mut e, 570, std::slice::from_ref(&foz), &mut ev, at(s), to), "{ev:?}");
        }
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&game), &mut ev, at(123), to));
        assert_eq!(ev, vec![LaunchEvent::Started { id: 9 }]);
        // The game ends, Steam processes its shaders afterwards: over after the grace period,
        // timed to when the game went.
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(200), to));
        let mut done = false;
        for s in 201..(202 + STEAM_GRACE.as_secs()) {
            done |= update_steam(&mut e, 570, std::slice::from_ref(&foz), &mut ev, at(s), to);
            if done {
                break;
            }
        }
        assert!(done);
        assert_eq!(ev[1..], [LaunchEvent::Exited { id: 9, secs: 199 }]);
        // Stopped by the player: no wait for Steam's setup step.
        let mut e = steam_entry(t0);
        let mut ev = vec![];
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&game), &mut ev, at(1), to));
        e.stopping = true;
        assert!(update_steam(&mut e, 570, std::slice::from_ref(&setup), &mut ev, at(2), to));
        // The setup step with shader work beside it (Steam lists shaders first): still running.
        let mut e = steam_entry(t0);
        let mut ev = vec![];
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&game), &mut ev, at(1), to));
        let both = [setup.clone(), foz.clone()];
        for s in 2..62 {
            assert!(!update_steam(&mut e, 570, &both, &mut ev, at(s), to), "ended at {s}: {ev:?}");
        }
        // A setup step, then the game doesn't come back: shader work seen once Steam has been
        // idle for the grace period doesn't keep the run going (the run ends when the grace
        // period counted from the setup step's end is over).
        let g = STEAM_GRACE.as_secs();
        assert!(!update_steam(&mut e, 570, &[], &mut ev, at(62), to));
        assert!(!update_steam(&mut e, 570, std::slice::from_ref(&foz), &mut ev, at(61 + g), to));
        assert!(update_steam(&mut e, 570, std::slice::from_ref(&foz), &mut ev, at(62 + g), to), "{ev:?}");
        assert_eq!(ev[1..], [LaunchEvent::Exited { id: 9, secs: 61 }]);
    }

    #[test]
    fn reads_real_proc() {
        let me = std::process::id() as i32;
        let procs = read_procs(true);
        let mine = procs.iter().find(|p| p.pid == me).expect("own process listed");
        assert!(mine.cmdline.as_ref().is_some_and(|c| !c.is_empty()));
    }

    #[test]
    fn a_blocked_sandbox_is_said_in_plain_words() {
        let steam = "Your system blocks the sandbox Steam's runtime needs. Technical detail: unprivileged user namespaces are turned off, often by AppArmor on Ubuntu";
        for log in [
            "# Lodestar: RetroArch\nbwrap: setting up uid map: Permission denied\npressure-vessel-wrap[12]: E: Failed to run bwrap\n",
            "srt-bwrap: No permissions to create new namespace, likely because the kernel does not allow\nexit 1\n",
        ] {
            assert_eq!(tail_of(log).as_deref(), Some(steam), "{log}");
        }
        // Started some other way (a Flatpak, a program's own bubblewrap): no word of Steam.
        let other = "Your system blocks the sandbox it needs. Technical detail: unprivileged user namespaces are turned off, often by AppArmor on Ubuntu";
        let flatpak = "# Lodestar: mGBA\n# flatpak run io.mgba.mGBA\nbwrap: setting up uid map: Permission denied\nerror: ldconfig failed, exit status 1\n";
        assert_eq!(tail_of(flatpak).as_deref(), Some(other));
        // Anything else: the log's last line, as before.
        assert_eq!(tail_of("# header\nstarting\nfatal: no GPU\n\n").as_deref(), Some("fatal: no GPU"));
        assert_eq!(tail_of("# only a header\n"), None);
    }

    #[test]
    fn log_paths_are_shown_relative_to_home() {
        let home = Path::new("/home/u");
        assert_eq!(
            tilde(Path::new("/home/u/.cache/lodestar/logs/1-x.log"), Some(home)),
            "~/.cache/lodestar/logs/1-x.log"
        );
        assert_eq!(tilde(Path::new("/tmp/l/1.log"), Some(home)), "/tmp/l/1.log");
        assert_eq!(tilde(Path::new("/home/user2/a.log"), Some(home)), "/home/user2/a.log");
        assert_eq!(tilde(Path::new("/tmp/a.log"), None), "/tmp/a.log");
    }

    /// An Epic helper launch whose child is a real `sleep` standing in for the helper.
    fn helper_entry(child: &std::process::Child, folder: &Path, created: Instant) -> Entry {
        let sid = child.id() as i32;
        Entry {
            token: 1,
            id: 7,
            mode: Mode::GameFolder,
            sid,
            child_start: read_stat(sid).map(|p| p.start),
            sid_reused: false,
            child_done: None,
            created,
            started: None,
            known: HashSet::new(),
            reapers: vec![],
            gone_since: None,
            tag: String::new(),
            untagged: HashSet::new(),
            log: PathBuf::new(),
            stopping: false,
            term_sent: None,
            termed: HashSet::new(),
            killed: false,
            folder: Some(folder.to_path_buf()),
            in_folder: HashSet::new(),
            not_in_folder: HashSet::new(),
            folder_seen: false,
            adopted: false,
            paused: None,
            paused_total: Duration::ZERO,
            helper: true,
            heroic: false,
            step: None,
            busy_at: None,
            steam_logs: None,
            sent: Default::default(),
            steam_said: Default::default(),
            step_since: None,
        }
    }

    #[test]
    fn an_early_error_is_told_apart_from_a_game_the_player_closed() {
        use std::os::unix::process::ExitStatusExt;
        let secs = Duration::from_secs;
        let mut e = steam_entry(Instant::now());
        assert!(!ended_in_error(&e, secs(30)), "still running, or no command of ours");
        e.child_done = Some(None);
        assert!(!ended_in_error(&e, secs(30)), "how it ended isn't known");
        e.child_done = Some(Some(ExitStatus::from_raw(0)));
        assert!(!ended_in_error(&e, secs(30)));
        e.child_done = Some(Some(ExitStatus::from_raw(1 << 8)));
        assert!(ended_in_error(&e, secs(30)));
        assert!(!ended_in_error(&e, EARLY), "played for a while");
        e.stopping = true;
        assert!(!ended_in_error(&e, secs(30)), "the player stopped it");
    }

    /// Heroic's set-up of a game runs from the game's folder, and the same process can become the
    /// game.
    #[test]
    fn heroics_set_up_of_a_game_is_not_the_game() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("40");
        std::fs::create_dir(&dir).unwrap();
        std::os::unix::fs::symlink("/g/rayman", dir.join("cwd")).unwrap();
        std::fs::write(dir.join("cmdline"), "python3\0/umu/umu-run\0").unwrap();
        std::fs::write(dir.join("environ"), "PROTON_VERB=run\0").unwrap();
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let mut e = helper_entry(&child, Path::new("/g/rayman"), Instant::now());
        child.wait().unwrap();
        (e.child_start, e.heroic) = (None, true);
        let procs = [p(40, 1, 40, 40)];
        assert!(folder_procs(&mut e, &procs, root.path()).is_empty());
        assert!(!e.folder_seen);
        std::fs::write(dir.join("cmdline"), "S:\\rayman\\Rayman2.exe\0").unwrap();
        std::fs::write(dir.join("environ"), "PROTON_VERB=waitforexitandrun\0HEROIC_APP_NAME=1\0").unwrap();
        assert_eq!(folder_procs(&mut e, &procs, root.path()), vec![40]);
        // Another launcher's game: whatever runs from its folder, as always.
        std::fs::write(dir.join("environ"), "PROTON_VERB=run\0").unwrap();
        (e.heroic, e.in_folder) = (false, HashSet::new());
        assert_eq!(folder_procs(&mut e, &procs, root.path()), vec![40]);
    }

    /// Ended by SIGTERM within a few seconds.
    fn ended_by_term(child: &mut std::process::Child) -> bool {
        use std::os::unix::process::ExitStatusExt;
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if let Some(st) = child.try_wait().unwrap() {
                return st.signal() == Some(libc::SIGTERM);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    }

    #[test]
    fn an_epic_helper_ends_with_its_launch() {
        let dir = tempfile::tempdir().unwrap();
        let sleep = || std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let t0 = Instant::now();
        // The monitor stops waiting for the game: the helper still waiting goes too.
        let mut child = sleep();
        let mut e = helper_entry(&child, dir.path(), t0);
        let mut ev = vec![];
        assert!(update_folder(
            &mut e,
            &[],
            &mut ev,
            t0 + CLIENT_GAME_WAIT + Duration::from_secs(1),
            Duration::from_secs(60)
        ));
        assert_eq!(ev, vec![LaunchEvent::Exited { id: 7, secs: 0 }]);
        assert!(ended_by_term(&mut child), "the waiting helper was left running");
        // The game was seen (by the monitor first) and is over before the helper saw it.
        let mut child = sleep();
        let mut e = helper_entry(&child, dir.path(), t0);
        e.started = Some(t0);
        e.folder_seen = true;
        let mut ev = vec![];
        assert!(!update_folder(&mut e, &[], &mut ev, t0 + Duration::from_secs(5), Duration::from_secs(60)));
        assert!(update_folder(
            &mut e,
            &[],
            &mut ev,
            t0 + Duration::from_secs(5) + FOLDER_GRACE,
            Duration::from_secs(60)
        ));
        assert!(ended_by_term(&mut child), "the helper outlived its game");
        // Not a helper (a store client's own command): left alone, as before.
        let mut child = sleep();
        let mut e = helper_entry(&child, dir.path(), t0);
        e.helper = false;
        e.started = Some(t0);
        e.folder_seen = true;
        let mut ev = vec![];
        update_folder(&mut e, &[], &mut ev, t0 + Duration::from_secs(5), Duration::from_secs(60));
        update_folder(&mut e, &[], &mut ev, t0 + Duration::from_secs(5) + FOLDER_GRACE, Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none(), "a client's command was ended");
        let _ = child.kill();
        let _ = child.wait();
    }
}
