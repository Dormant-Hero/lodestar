//! Games of Epic's own Linux launcher (eglv2), started by its link
//! (`com.epicgames.launcher://apps/…?action=launch&silent=true`).
//!
//! **Why a helper.** Handing the link to a launcher that isn't running starts the launcher with
//! the link in its command line. Epic's launcher later starts a fresh copy of itself with the
//! same command line (after its browser process died, or to update itself), and that copy
//! follows the link again: the game opened by itself, hours later, while the player did
//! something else. Seen on a tester's machine: a launcher Lodestar had cold-started ran ~10 h
//! with the link in its argv, then a new copy with the same argv started Fortnite. A launcher
//! the user opened has no link in its argv, so it was only ever seen after Lodestar.
//!
//! So Play goes through `lodestar --epic-launch <link> --note N [--folder F]`
//! ([`through_helper`] turns the `xdg-open <link>` launch into that). The helper is the launch's
//! own process: off the UI thread, followed by the game's folder as before, and ended by Stop.
//! 1. **Get the launcher ready.** Running and holding its single-instance name on the session
//!    bus: go on. Starting: wait until it holds the name. Not running: start it bare and hidden
//!    (`--autostart`, what its own "start on login" runs: it waits in the tray with no window),
//!    then wait until one holder has kept the name for a second (a launcher that restarts at
//!    once to update itself gives it up again). The link never sits in its command line.
//! 2. **Send the link once** (`xdg-open`; the copy that starts hands it to the holder over D-Bus
//!    and exits).
//! 3. **Watch until the game shows up in its folder.** The launcher keeps itself in the tray
//!    only while all goes well; whenever it needs the player (sign-in, an update or download
//!    first, the game's EULA, an offline or error dialog, first-run screens) its window has to
//!    be seen: if the game hasn't appeared [`SHOW_AFTER`] after the link, the helper brings the
//!    launcher's window up (running it again without arguments, as its menu entry does) and the
//!    Starting line says the launcher needs you. A new holder of the name before the game
//!    started (it restarted to update itself and lost the link it was holding) gets the link
//!    again, at most [`MAX_RESENDS`] times.
//!
//! The helper writes what it is doing to the note file ([`Note`]), which the Starting line
//! reads. When it gives up (no launcher program, it closes before the game starts, it never
//! gets ready, the game doesn't start within [`WATCH_LIMIT`]) it says why in plain words as its
//! last line and exits with [`track::EXIT_GAVE_UP`]; the launch then ends with that message.
//! It never falls back to handing a closed launcher the link. Stop, or Lodestar quitting, while
//! it waits ends it before the link is sent (`track` ends a waiting helper; the helper checks
//! its parent before each step). Epic's own settings are never written.
//!
//! **What was found in the launcher** (0.134, read from its program, not run): tauri's
//! single-instance plugin, which holds `<identifier>.SingleInstance` on the session bus
//! (identifier `com.epicgames.eglv2`; the bus drops the name when its holder dies, so no stale
//! lock is left behind). A copy that finds the name taken forwards its argv to the holder and
//! exits; one that doesn't becomes the launcher itself, link in argv and all. Its switches
//! include `--autostart` / `-autostart` ("start-minimized login launch: keeping launcher in the
//! tray"; without a tray it minimises: "start-minimized fallback"), and a launch link reaching a
//! launcher in the tray keeps it there unless the link needs the window ("silent or launch link:
//! keeping launcher in the tray until the link needs the window"; "deep link needs a sign-in;
//! surfacing the launcher"). A second plain start brings its window forward ("activating main
//! with the second launch's activation token").

use super::*;
use std::time::Instant;

/// `lodestar --epic-launch <link> …`.
pub const FLAG: &str = "--epic-launch";

/// Epic's launcher starts in the tray, with no window, given this (its start-on-login switch).
pub const HIDDEN_SWITCH: &str = "--autostart";

/// How long a launcher may take to hold its name (first start, self-update, slow disk).
const READY_TIMEOUT: Duration = Duration::from_secs(180);
const POLL: Duration = Duration::from_millis(250);
/// The name has to stay with the same holder this long before the link goes out.
const SETTLE: Duration = Duration::from_millis(1000);
/// No launcher process and no name this long: it closed.
const GONE_GRACE: Duration = Duration::from_secs(5);
/// Without a session bus to ask: a launcher process that has run this long counts as ready.
const NO_BUS_WAIT: Duration = Duration::from_secs(10);
/// A launcher process that has run this long without its name on the bus counts as ready too
/// (a later launcher that names its lock differently must not hold every Play for
/// [`READY_TIMEOUT`]). It takes the name as it sets itself up, in the first seconds.
const NAMELESS_AFTER: Duration = Duration::from_secs(20);
/// Still no name after this long: the Starting line says it may be updating.
const SLOW_AFTER: Duration = Duration::from_secs(30);
/// The game hasn't shown up this long after the link: the launcher wants the player.
pub(crate) const SHOW_AFTER: Duration = Duration::from_secs(40);
/// The longest the helper watches for the game after the link (under the monitor's own 10 min).
const WATCH_LIMIT: Duration = Duration::from_secs(570);
/// Times the link is sent again to a new holder that took over before the game started.
const MAX_RESENDS: u32 = 2;
/// How long the program that hands the link over may take (it exits once it has).
const DELIVER_WAIT: Duration = Duration::from_secs(20);

/// Launch of an Epic launcher link handed to the desktop (`xdg-open <link>`): the same launch
/// through the helper, which writes its progress to `note` and watches `folder` for the game.
/// Everything else (environment, tracking, what the UI shows) stays.
pub(super) fn through_helper(r: &Resolved, folder: Option<&Path>, note: &Path) -> Option<Resolved> {
    if r.kind != ResolvedKind::OpenUrl || r.program != "xdg-open" {
        return None;
    }
    let [link] = r.args.as_slice() else { return None };
    if !crate::scan::epic_launcher::is_link(link) {
        return None;
    }
    let me = self_exe()?;
    let mut args = vec![FLAG.to_string(), link.clone(), "--note".into(), note.display().to_string()];
    if let Some(f) = folder.filter(|f| is_game_folder(f)) {
        args.extend(["--folder".to_string(), f.display().to_string()]);
    }
    Some(Resolved { program: me.to_string(), args, ..r.clone() })
}

// ---------------------------------------------------------------------------------------------
// What the Starting line shows

/// What the helper is doing, for the Starting line (one word in the note file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// Lodestar started the launcher in the background and waits for it.
    Starting,
    /// That takes long (an update, a slow disk).
    Slow,
    /// The link went out; waiting for the game.
    Sent,
    /// The game hasn't come: the launcher's window is up and wants the player.
    NeedsYou,
    /// Gave up (the launch ends with the reason).
    Failed,
}

impl Note {
    pub fn as_str(self) -> &'static str {
        match self {
            Note::Starting => "starting",
            Note::Slow => "slow",
            Note::Sent => "sent",
            Note::NeedsYou => "needs-you",
            Note::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Note> {
        Some(match s.trim() {
            "starting" => Note::Starting,
            "slow" => Note::Slow,
            "sent" => Note::Sent,
            "needs-you" => Note::NeedsYou,
            "failed" => Note::Failed,
            _ => return None,
        })
    }

    /// The Starting line for game `name`.
    pub fn line(self, name: &str) -> String {
        match self {
            Note::Starting => format!("Starting {name}: opening the Epic Games Launcher in the background…"),
            Note::Slow => format!("Starting {name}: the Epic Games Launcher is still starting (it may be updating)…"),
            Note::Sent | Note::Failed => format!("Starting {name} via the Epic Games Launcher…"),
            Note::NeedsYou => format!(
                "The Epic Games Launcher needs you: check its window (sign in, an update or a question). \
                 {name} starts after that."
            ),
        }
    }
}

/// The note file of a launch (`--note`).
pub fn read_note(path: &Path) -> Option<Note> {
    Note::parse(&std::fs::read_to_string(path).ok()?)
}

// ---------------------------------------------------------------------------------------------
// The helper

/// What one look at the system saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The single-instance name's holder (a unique bus name); None: nobody holds it.
    pub owner: Option<String>,
    /// The session bus could be asked.
    pub bus: bool,
    /// A launcher process of this user runs (its AppImage or its program).
    pub running: bool,
    /// How long the oldest of those has run (zero when none runs).
    pub age: Duration,
}

impl Seen {
    /// A launcher runs and has had long enough to take its name, but nobody holds it.
    fn nameless(&self) -> bool {
        self.running && self.owner.is_none() && self.age >= if self.bus { NAMELESS_AFTER } else { NO_BUS_WAIT }
    }

    /// Neither a launcher process nor a holder of its name.
    fn gone(&self) -> bool {
        !self.running && self.owner.is_none()
    }
}

/// What the helper needs from the system (faked in tests).
pub(crate) trait Ops {
    fn look(&mut self) -> Seen;
    /// Start the launcher bare and hidden; returns what was started (for the log).
    fn start_hidden(&mut self) -> anyhow::Result<String>;
    /// Hand `link` over the usual way; returns that program's exit code (None: still running
    /// after a while, or ended by a signal).
    fn deliver(&mut self, link: &str) -> anyhow::Result<Option<i32>>;
    /// Bring the launcher's window up.
    fn show(&mut self) -> anyhow::Result<()>;
    /// A process of the game runs from its folder (started since the helper).
    fn game_seen(&mut self) -> bool;
    /// The Lodestar that started the helper still runs.
    fn parent_alive(&self) -> bool;
    fn note(&mut self, n: Note);
    fn sleep(&mut self, d: Duration);
    /// Monotonic time.
    fn now(&self) -> Duration;
}

/// How getting the launcher ready went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// The launcher was running and holding its name.
    Running,
    /// The launcher was starting (`started`: the helper started it) and is ready now.
    Ready { started: bool, after: Duration },
    /// A launcher runs but its name isn't to be seen (no session bus, or a launcher that names
    /// its lock differently): the link goes out once it has run a while.
    Nameless { started: bool },
    /// Lodestar quit (or the launch was ended) meanwhile: nothing is sent.
    Cancelled,
    /// Nothing can be sent: why, in plain words.
    GaveUp(String),
}

/// How the helper's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The game showed up.
    Started,
    /// The link went out; no folder to watch.
    Sent,
    /// Lodestar quit meanwhile (before anything was sent, nothing was).
    Cancelled,
    /// Why, in plain words; the launch ends with it.
    GaveUp(String),
}

const NO_LAUNCHER: &str = "Couldn't find the Epic Games Launcher. Open it once from your applications menu \
     (reinstall it if it isn't there), then press Play again.";
const CLOSED_STARTING: &str =
    "The Epic Games Launcher closed while it was starting. Open it from your applications menu, then press Play again.";
const NOT_READY: &str = "The Epic Games Launcher didn't finish starting. Open it from your applications menu, \
     then press Play again.";
const CLOSED_BEFORE_GAME: &str = "The Epic Games Launcher closed before the game started. Press Play to try again.";
const NOT_STARTED: &str = "The game didn't start within 10 minutes. If the Epic Games Launcher isn't responding, \
     quit it from its tray icon, then press Play again.";

/// Wait until the launcher is the running single instance, starting it first when it doesn't
/// run. Never sends the link itself.
pub(crate) fn prepare(ops: &mut dyn Ops) -> Route {
    if !ops.parent_alive() {
        return Route::Cancelled;
    }
    let first = ops.look();
    if first.owner.is_some() {
        return Route::Running;
    }
    if first.nameless() {
        return Route::Nameless { started: false };
    }
    let start = |ops: &mut dyn Ops| match ops.start_hidden() {
        Ok(what) => {
            eprintln!("Epic Games Launcher isn't running: started it in the background ({what})");
            ops.note(Note::Starting);
            Ok(())
        }
        Err(e) => {
            eprintln!("couldn't start the Epic Games Launcher: {e:#}");
            Err(Route::GaveUp(NO_LAUNCHER.into()))
        }
    };
    let mut started = false;
    if first.gone() {
        if let Err(r) = start(ops) {
            return r;
        }
        started = true;
    }
    let t0 = ops.now();
    let mut holder: Option<(String, Duration)> = None;
    let mut gone: Option<Duration> = None;
    let mut slow = false;
    loop {
        ops.sleep(POLL);
        if !ops.parent_alive() {
            return Route::Cancelled;
        }
        let s = ops.look();
        let now = ops.now();
        match (&s.owner, &holder) {
            (Some(o), Some((h, since))) if o == h => {
                if now.saturating_sub(*since) >= SETTLE {
                    return Route::Ready { started, after: now.saturating_sub(t0) };
                }
            }
            (Some(o), _) => holder = Some((o.clone(), now)),
            (None, _) => holder = None,
        }
        if !s.gone() {
            gone = None;
        } else if now.saturating_sub(*gone.get_or_insert(now)) >= GONE_GRACE {
            // Never hand a closed launcher the link (it would start with it in its argv). One
            // that was closing when Play was pressed is started again, once.
            if started {
                return Route::GaveUp(CLOSED_STARTING.into());
            }
            if let Err(r) = start(ops) {
                return r;
            }
            started = true;
            gone = None;
        }
        if s.nameless() {
            return Route::Nameless { started };
        }
        if started && !slow && now.saturating_sub(t0) >= SLOW_AFTER {
            slow = true;
            ops.note(Note::Slow);
        }
        if now.saturating_sub(t0) >= READY_TIMEOUT {
            return Route::GaveUp(NOT_READY.into());
        }
    }
}

/// Send the link; a failure to is the end.
fn send(ops: &mut dyn Ops, link: &str) -> Result<(), End> {
    match ops.deliver(link) {
        Ok(Some(0) | None) => {
            ops.note(Note::Sent);
            Ok(())
        }
        Ok(Some(code)) => {
            eprintln!("handing the link over ended with code {code}");
            Err(End::GaveUp("Couldn't hand the game to the Epic Games Launcher. Press Play to try again.".into()))
        }
        Err(e) => {
            eprintln!("couldn't hand the link over: {e:#}");
            Err(End::GaveUp("Couldn't hand the game to the Epic Games Launcher. Press Play to try again.".into()))
        }
    }
}

/// Get the launcher ready, send the link once, then watch for the game (`watch`: the game's
/// folder is known).
pub(crate) fn drive(link: &str, watch: bool, ops: &mut dyn Ops) -> End {
    match prepare(ops) {
        Route::Running => {}
        Route::Ready { started, after } => eprintln!(
            "Epic Games Launcher {} after {:.1} s; sending the game's link",
            if started { "ready" } else { "finished starting" },
            after.as_secs_f64()
        ),
        Route::Nameless { started } => eprintln!(
            "the Epic Games Launcher{} has run for a while without its single-instance name on the session bus; \
             sending the game's link",
            if started { " Lodestar started" } else { "" }
        ),
        Route::Cancelled => return End::Cancelled,
        Route::GaveUp(why) => return End::GaveUp(why),
    }
    // The holder the link went to (None: sent to a launcher without the name).
    let mut holder = ops.look().owner;
    if let Err(e) = send(ops, link) {
        return e;
    }
    if !watch {
        return End::Sent;
    }
    let t0 = ops.now();
    let mut sent_at = t0;
    let mut shown = false;
    let mut resends = 0;
    let mut gone: Option<Duration> = None;
    let mut new_holder: Option<(String, Duration)> = None;
    loop {
        ops.sleep(POLL);
        if !ops.parent_alive() {
            return End::Cancelled;
        }
        if ops.game_seen() {
            return End::Started;
        }
        let s = ops.look();
        let now = ops.now();
        if !s.gone() {
            gone = None;
        } else if now.saturating_sub(*gone.get_or_insert(now)) >= GONE_GRACE {
            return End::GaveUp(CLOSED_BEFORE_GAME.into());
        }
        // Taken over by a new holder (a restart to update itself) before the game came: the
        // link it was holding may be lost with the old one, so the new one gets it, once it has
        // kept the name for a moment.
        match (&s.owner, &holder) {
            (Some(o), Some(h)) if o != h => match &new_holder {
                Some((n, since)) if n == o => {
                    if now.saturating_sub(*since) >= SETTLE && resends < MAX_RESENDS {
                        resends += 1;
                        eprintln!("the Epic Games Launcher restarted before the game started; sending the link again");
                        if let Err(e) = send(ops, link) {
                            return e;
                        }
                        holder = Some(o.clone());
                        new_holder = None;
                        sent_at = now;
                    }
                }
                _ => new_holder = Some((o.clone(), now)),
            },
            _ => new_holder = None,
        }
        if !shown && now.saturating_sub(sent_at) >= SHOW_AFTER {
            shown = true;
            eprintln!(
                "the game hasn't started {} s after the link; showing the Epic Games Launcher",
                SHOW_AFTER.as_secs()
            );
            if let Err(e) = ops.show() {
                eprintln!("couldn't show the Epic Games Launcher: {e:#}");
            }
            ops.note(Note::NeedsYou);
        }
        if now.saturating_sub(t0) >= WATCH_LIMIT {
            return End::GaveUp(NOT_STARTED.into());
        }
    }
}

/// The helper's whole run. Returns the exit code.
pub(crate) fn run(link: &str, watch: bool, ops: &mut dyn Ops) -> i32 {
    match drive(link, watch, ops) {
        End::Started | End::Sent => 0,
        End::Cancelled => {
            eprintln!("Lodestar isn't waiting any more; stopped");
            0
        }
        End::GaveUp(why) => {
            ops.note(Note::Failed);
            // The last line: the launch ends with it (track::EXIT_GAVE_UP).
            eprintln!("{why}");
            track::EXIT_GAVE_UP
        }
    }
}

/// The helper's command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Args {
    pub link: String,
    pub note: Option<PathBuf>,
    pub folder: Option<PathBuf>,
}

pub(crate) fn parse_args(it: &mut dyn Iterator<Item = String>) -> Option<Args> {
    let link = it.next().filter(|l| crate::scan::epic_launcher::is_link(l))?;
    let mut a = Args { link, ..Default::default() };
    while let Some(o) = it.next() {
        match o.as_str() {
            "--note" => a.note = Some(PathBuf::from(it.next()?)),
            "--folder" => a.folder = Some(PathBuf::from(it.next()?)),
            _ => return None,
        }
    }
    Some(a)
}

/// `lodestar --epic-launch <link> [--note N] [--folder F]`: returns the process exit code.
pub fn cli(it: &mut dyn Iterator<Item = String>) -> i32 {
    match parse_args(it) {
        Some(a) => {
            let (link, watch) = (a.link.clone(), a.folder.is_some());
            run(&link, watch, &mut RealOps::new(a))
        }
        None => {
            eprintln!("{FLAG} needs an Epic Games Launcher link (com.epicgames.launcher://…), then --note / --folder");
            2
        }
    }
}

/// A bus name of the launcher's single-instance lock: `com.epicgames.eglv2.SingleInstance`
/// (tauri may add the version after the identifier).
pub(crate) fn is_single_instance_name(name: &str) -> bool {
    name.starts_with(crate::scan::epic_launcher::DATA_FOLDER) && name.ends_with(".SingleInstance")
}

/// A command line of Epic's Linux launcher: its AppImage (`EpicGamesLauncher-x86_64.AppImage`)
/// or the program inside (`…/usr/bin/EpicGamesLauncher`), by argv[0] or the executable's file
/// name. Not the Windows launcher in a Wine prefix (`EpicGamesLauncher.exe`).
pub(crate) fn is_launcher_process(argv0: &str, exe_name: &str) -> bool {
    let is = |n: &str| {
        let n = n.rsplit('/').next().unwrap_or(n).to_ascii_lowercase();
        n.starts_with("epicgameslauncher") && !n.ends_with(".exe")
    };
    is(argv0) || is(exe_name)
}

/// The command that starts Epic's launcher plainly: the link handler's own command (what
/// `xdg-open` would run; a handler whose program is gone doesn't count), else the newest
/// AppImage found on disk.
pub(crate) fn launcher_command(home: &Path) -> Option<(String, Vec<String>)> {
    let scheme = crate::scan::epic_launcher::SCHEME;
    let mut argv = crate::app_locate::scheme_handler(home, scheme).filter(|a| !a.is_empty()).or_else(|| {
        let (p, mut a) = crate::app_locate::command(&crate::app_locate::EPIC_LAUNCHER, home)?;
        a.insert(0, p);
        Some(a)
    })?;
    let program = argv.remove(0);
    Some((program, argv))
}

/// [`launcher_command`] with [`HIDDEN_SWITCH`]: bare and hidden.
pub(crate) fn hidden_command(home: &Path) -> Option<(String, Vec<String>)> {
    let (program, mut args) = launcher_command(home)?;
    args.push(HIDDEN_SWITCH.into());
    Some((program, args))
}

/// The command that hands `link` over: `xdg-open`, or the launcher itself when no desktop entry
/// handles its links (as `spawn::direct_url` does).
pub(crate) fn deliver_command(home: &Path, link: &str) -> (String, Vec<String>) {
    crate::app_locate::direct_url_command(home, link).unwrap_or_else(|| ("xdg-open".into(), vec![link.into()]))
}

struct RealOps {
    t0: Instant,
    home: PathBuf,
    args: Args,
    bus: Option<zbus::blocking::Connection>,
    bus_tried: bool,
    /// Lodestar, which started the helper.
    parent: i32,
    /// Processes that started before this (clock ticks since boot) aren't the game's.
    since: u64,
}

impl RealOps {
    fn new(args: Args) -> RealOps {
        // SAFETY: getppid(2) has no failure mode and touches no memory.
        let parent = unsafe { libc::getppid() };
        let since = crate::procfs::read_stat(std::process::id() as i32).map(|p| p.start).unwrap_or(0);
        RealOps {
            t0: Instant::now(),
            home: dirs::home_dir().unwrap_or_default(),
            args,
            bus: None,
            bus_tried: false,
            parent,
            since,
        }
    }

    fn holder(&mut self) -> Option<Result<Option<String>, String>> {
        if !self.bus_tried {
            self.bus_tried = true;
            match session_bus() {
                Ok(c) => self.bus = Some(c),
                Err(e) => eprintln!("can't ask the session bus whether the Epic Games Launcher runs: {e}"),
            }
        }
        let conn = self.bus.as_ref()?;
        Some(single_instance_holder(conn).map_err(|e| e.to_string()))
    }

    /// Start a launcher command detached: its own session and scope, without Lodestar's
    /// variables (the launch's tag included, so the launcher isn't taken for the game).
    fn spawn_launcher(&self, program: &str, args: &[String]) -> anyhow::Result<u32> {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(program);
        cmd.args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // SAFETY: setsid(2) is async-signal-safe and touches no memory of the parent.
        // A session of its own: the launcher outlives the game and the launch (Stop ends only
        // the game's folder, and this helper while it waits).
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = scope::spawn(cmd, &scope::Scope::new(scope::Kind::Client, "Epic Games Launcher"))
            .with_context(|| format!("couldn't start {program}"))?;
        let pid = child.id();
        // This helper ends soon after; the launcher is then reaped by whoever adopts it.
        std::thread::spawn(move || {
            let mut child = child;
            let _ = child.wait();
        });
        Ok(pid)
    }
}

#[cfg(not(test))]
fn session_bus() -> Result<zbus::blocking::Connection, String> {
    zbus::blocking::connection::Builder::session()
        .and_then(|b| b.method_timeout(Duration::from_secs(5)).build())
        .map_err(|e| e.to_string())
}

/// Tests never ask the real session bus.
#[cfg(test)]
fn session_bus() -> Result<zbus::blocking::Connection, String> {
    Err("tests never use the real session bus".into())
}

/// The holder of the launcher's single-instance name, if any.
fn single_instance_holder(conn: &zbus::blocking::Connection) -> zbus::Result<Option<String>> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn)?;
    for name in dbus.list_names()? {
        if !is_single_instance_name(name.as_str()) {
            continue;
        }
        // Gone between the two calls: nobody holds it.
        if let Ok(owner) = dbus.get_name_owner(name.as_ref()) {
            return Ok(Some(owner.to_string()));
        }
    }
    Ok(None)
}

/// How long the oldest launcher process of this user has run (`/proc`); None: none runs. One
/// whose start can't be read counts as just started.
fn launcher_age(proc_root: &Path) -> Option<Duration> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid(2) has no failure mode and touches no memory.
    let me = unsafe { libc::getuid() };
    let rd = std::fs::read_dir(proc_root).ok()?;
    let btime = crate::procfs::boot_time(proc_root);
    let hz = crate::procfs::clock_ticks();
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let mut oldest: Option<Duration> = None;
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
        if e.metadata().map(|m| m.uid()).ok() != Some(me) {
            continue;
        }
        let p = e.path();
        let cmdline = std::fs::read(p.join("cmdline")).unwrap_or_default();
        let argv0 = cmdline.split(|b| *b == 0).next().map(String::from_utf8_lossy).unwrap_or_default();
        let exe = std::fs::read_link(p.join("exe"))
            .ok()
            .and_then(|x| x.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        // A process that has exited (a zombie) has an empty command line.
        if argv0.is_empty() || !is_launcher_process(&argv0, &exe) {
            continue;
        }
        let age = match (crate::procfs::read_stat_in(proc_root, pid), btime) {
            (Some(st), Some(bt)) => crate::procfs::started_ago(st.start, bt, hz, now),
            _ => Duration::ZERO,
        };
        oldest = Some(oldest.map_or(age, |o| o.max(age)));
    }
    oldest
}

/// A process of this user started at `since` (clock ticks since boot) or later runs from
/// `folder` (its executable, working folder or program path), not a zombie.
fn game_in_folder(proc_root: &Path, folder: &Path, since: u64) -> bool {
    crate::procfs::read_procs_in(proc_root, false)
        .iter()
        .filter(|p| !p.zombie && p.start >= since && p.pid != std::process::id() as i32)
        .any(|p| track::runs_from(proc_root, p.pid, None, folder))
}

impl Ops for RealOps {
    fn look(&mut self) -> Seen {
        let (bus, owner) = match self.holder() {
            Some(Ok(o)) => (true, o),
            Some(Err(e)) => {
                eprintln!("asking the session bus failed: {e}");
                (false, None)
            }
            None => (false, None),
        };
        let age = launcher_age(Path::new("/proc"));
        Seen { owner, bus, running: age.is_some(), age: age.unwrap_or_default() }
    }

    fn start_hidden(&mut self) -> anyhow::Result<String> {
        let (program, args) =
            hidden_command(&self.home).ok_or_else(|| anyhow!("no Epic Games Launcher program found"))?;
        let pid = self.spawn_launcher(&program, &args)?;
        Ok(format!("{} {}, pid {pid}", program, args.join(" ")))
    }

    fn deliver(&mut self, link: &str) -> anyhow::Result<Option<i32>> {
        let (program, args) = deliver_command(&self.home, link);
        let mut child = std::process::Command::new(&program)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .spawn()
            .with_context(|| format!("couldn't start {program}"))?;
        let t0 = Instant::now();
        while t0.elapsed() < DELIVER_WAIT {
            if let Some(st) = child.try_wait()? {
                return Ok(st.code());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Still running (a launcher that took the link itself, or one that doesn't answer):
        // leave it be; the watch decides what comes next.
        eprintln!("{program} is still running after {} s; leaving it", DELIVER_WAIT.as_secs());
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(None)
    }

    fn show(&mut self) -> anyhow::Result<()> {
        let (program, args) =
            launcher_command(&self.home).ok_or_else(|| anyhow!("no Epic Games Launcher program found"))?;
        self.spawn_launcher(&program, &args)?;
        Ok(())
    }

    fn game_seen(&mut self) -> bool {
        match &self.args.folder {
            Some(f) => game_in_folder(Path::new("/proc"), f, self.since),
            None => false,
        }
    }

    fn parent_alive(&self) -> bool {
        // SAFETY: getppid(2) has no failure mode and touches no memory.
        unsafe { libc::getppid() == self.parent }
    }

    fn note(&mut self, n: Note) {
        if let Some(p) = &self.args.note
            && let Err(e) = p
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| crate::fsutil::write_atomic(p, n.as_str().as_bytes()))
        {
            eprintln!("note {}: {e}", p.display());
        }
    }

    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }

    fn now(&self) -> Duration {
        self.t0.elapsed()
    }
}

#[cfg(test)]
mod tests;
