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
//! So Play goes through `lodestar --epic-launch <link> --note N --parent P [--folder F]`
//! ([`through_helper`] turns the `xdg-open <link>` launch into that). The helper is the launch's
//! own process: off the UI thread, followed by the game's folder as before, and ended by Stop.
//! 1. **Get the launcher ready.** Running and holding its single-instance name on the session
//!    bus: go on. Starting (or closing): wait until it holds the name (or has gone). Not running:
//!    start it bare and hidden (`--autostart`, what its own "start on login" runs: it waits in
//!    the tray with no window), then wait until one holder has kept the name for [`SETTLE`].
//!    The link never sits in its command line.
//! 2. **Send the link once, straight to that holder** over D-Bus (the single-instance call a
//!    second copy of the launcher would make). No copy of the launcher is started for it, so
//!    none can end up holding the link in its argv; a holder that went away in between makes
//!    the call fail, and the helper waits for the next one. The call's object is
//!    `/com/epicgames/eglv2/SingleInstance` (the plugin's rule); a launcher that serves it
//!    elsewhere is asked where (D-Bus introspection, read only). Never `xdg-open` the link: the
//!    copy that would start can become the launcher, link in argv, if the holder restarts first.
//! 3. **Watch until the game shows up in its folder.** The launcher keeps itself in the tray
//!    only while all goes well; whenever it needs the player (sign-in, an update or download
//!    first, the game's EULA, an offline or error dialog, first-run screens) its window has to
//!    be seen: if the game hasn't appeared [`SHOW_AFTER`] after the link, the helper brings the
//!    launcher's window up (running it again without arguments, as its menu entry does) and the
//!    Starting line says the launcher needs you. A new holder of the name soon after the link
//!    (it restarted to update itself and lost the link it was holding) gets the link again, at
//!    most [`MAX_RESENDS`] times; one after the window was shown gets its window shown instead
//!    (it restarted for the player, who then starts the game there): a link sent long after
//!    Play could start a game the player has already quit.
//!
//! The helper writes what it is doing to the note file ([`Note`]), which the Starting line
//! reads. When it gives up (no launcher program, it closes before the game starts, it never
//! gets ready or doesn't answer, the game doesn't start within [`WATCH_LIMIT`]) it says why in
//! plain words as its last line and exits with [`track::EXIT_GAVE_UP`]; the launch then ends
//! with that message. It never hands a launcher that doesn't hold the name the link. Stop, or
//! Lodestar quitting or restarting, while it waits ends it before the link is sent (`track`
//! ends the helper with its launch; the helper checks its Lodestar, `--parent`, before each
//! step). Without a launch Lodestar follows (no game folder) there is nothing to tell the
//! player that the launcher needs them, so the launcher is then started with its window, and
//! the helper ends once the link is out. Epic's own settings are never written.
//!
//! **What was found in the launcher** (0.134, read from its program, not run): tauri's
//! single-instance plugin, which holds `<identifier>.SingleInstance` on the session bus
//! (identifier `com.epicgames.eglv2`; the bus drops the name when its holder dies, so no stale
//! lock is left behind) and serves `org.SingleInstance.DBus.ExecuteCallback(argv: as, cwd: s)`.
//! A copy that finds the name taken calls that with its own argv and exits; one that doesn't
//! becomes the launcher itself, link in argv and all. Its switches include `--autostart` /
//! `-autostart` ("start-minimized login launch: keeping launcher in the tray"; without a tray
//! it minimises: "start-minimized fallback"), and a launch link reaching a launcher in the tray
//! keeps it there unless the link needs the window ("silent or launch link: keeping launcher in
//! the tray until the link needs the window"; "deep link needs a sign-in; surfacing the
//! launcher"). A second plain start brings its window forward ("activating main with the second
//! launch's activation token").

use super::*;
use std::time::Instant;

/// `lodestar --epic-launch <link> …`.
pub const FLAG: &str = "--epic-launch";

/// Epic's launcher starts in the tray, with no window, given this (its start-on-login switch).
pub const HIDDEN_SWITCH: &str = "--autostart";

/// The single-instance plugin's D-Bus interface and its one method.
const SI_INTERFACE: &str = "org.SingleInstance.DBus";
const SI_METHOD: &str = "ExecuteCallback";

/// How long a launcher may take to hold its name (first start, self-update, slow disk).
const READY_TIMEOUT: Duration = Duration::from_secs(180);
const POLL: Duration = Duration::from_millis(250);
/// The name has to stay with the same holder this long before the link goes out.
const SETTLE: Duration = Duration::from_millis(1000);
/// No launcher process and no name this long: it closed.
const GONE_GRACE: Duration = Duration::from_secs(5);
/// Still no name after this long: the Starting line says it may be updating.
const SLOW_AFTER: Duration = Duration::from_secs(30);
/// The game hasn't shown up this long after the link: the launcher wants the player.
pub(crate) const SHOW_AFTER: Duration = Duration::from_secs(40);
/// The longest the helper runs while it waits for the game, from its start (under the
/// monitor's own wait for a store client's game, `track::CLIENT_GAME_WAIT`, which counts from
/// the same moment and ends a helper still waiting then).
const WATCH_LIMIT: Duration = Duration::from_secs(540);
/// Times the link is sent again to a new holder that took over before the game started.
const MAX_RESENDS: u32 = 2;
/// Times the launcher is got ready again when its holder went away just as the link went out.
const MAX_TRIES: u32 = 3;
/// The session bus has left every question unanswered this long: as if there were none.
const NO_ANSWER_WAIT: Duration = Duration::from_secs(20);
/// The longest a single-instance call or a bus question may take (the connection's timeout).
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Launch of an Epic launcher link handed to the desktop (`xdg-open <link>`): the same launch
/// through the helper, which writes its progress to `note` and stops when this Lodestar is
/// gone. `followed`: the game's folder when Lodestar follows the launch (it waits for the game
/// there): the helper watches it too. Everything else (environment, tracking, what the UI
/// shows) stays.
pub(super) fn through_helper(r: &Resolved, followed: Option<&Path>, note: &Path) -> Option<Resolved> {
    if !goes_through_helper(r) {
        return None;
    }
    let [link] = r.args.as_slice() else { return None };
    let me = self_exe()?;
    let mut args = vec![FLAG.to_string(), link.clone(), "--note".into(), note.display().to_string()];
    args.extend(["--parent".to_string(), std::process::id().to_string()]);
    if let Some(f) = followed {
        args.extend(["--folder".to_string(), f.display().to_string()]);
    }
    Some(Resolved { program: me.to_string(), args, ..r.clone() })
}

/// `r` is an Epic launcher link handed to the desktop, which Play hands to the helper instead.
pub(crate) fn goes_through_helper(r: &Resolved) -> bool {
    r.kind == ResolvedKind::OpenUrl
        && r.program == "xdg-open"
        && matches!(r.args.as_slice(), [link] if crate::scan::epic_launcher::is_link(link))
}

// ---------------------------------------------------------------------------------------------
// What the Starting line shows

/// What the helper is doing, for the Starting line (one word in the note file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The launcher is being started in the background (or is starting) and waited for.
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

/// Whether the session bus could be asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Bus {
    #[default]
    Ok,
    /// Connected, but this question went unanswered (a busy bus): nothing is known this time.
    CallFailed,
    /// No session bus at all: the launcher can't be reached (nor can it tell its copies apart).
    Unavailable,
}

/// What one look at the system saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The single-instance name's holder (a unique bus name); None: nobody holds it (or the
    /// bus didn't say).
    pub owner: Option<String>,
    pub bus: Bus,
    /// The launcher's own program runs for this user (not its AppImage's runtime).
    pub running: bool,
}

impl Seen {
    /// Known to be neither running nor holding its name.
    fn gone(&self) -> bool {
        self.bus == Bus::Ok && !self.running && self.owner.is_none()
    }
}

/// How handing the link to a holder went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// The holder took it.
    Done,
    /// The holder had gone (it closed or restarted in between): it didn't get it.
    HolderGone,
    /// The holder has no such call, where it was looked for (a later launcher).
    NoReceiver(String),
    /// No answer in time: it may have taken it (busy) or be frozen. Not sent again.
    Unsure(String),
    /// Another error.
    Failed(String),
}

/// What the helper needs from the system (faked in tests).
pub(crate) trait Ops {
    fn look(&mut self) -> Seen;
    /// Start the launcher bare (`hidden`: in the tray); returns what was started (for the log).
    fn start(&mut self, hidden: bool) -> anyhow::Result<String>;
    /// Hand `link` to `owner`, the holder of the single-instance name, over D-Bus.
    fn deliver(&mut self, link: &str, owner: &str) -> Delivery;
    /// Bring the launcher's window up.
    fn show(&mut self) -> anyhow::Result<()>;
    /// A process of the game runs from its folder (started since the helper).
    fn game_seen(&mut self) -> bool;
    /// The Lodestar that started the helper still runs (and wasn't replaced by another).
    fn parent_alive(&self) -> bool;
    fn note(&mut self, n: Note);
    fn sleep(&mut self, d: Duration);
    /// Monotonic time since the helper started.
    fn now(&self) -> Duration;
}

/// How getting the launcher ready went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `owner` holds the name and has kept it (`started`: the helper started the launcher;
    /// `waited`: how long it waited for it).
    Ready { owner: String, started: bool, waited: Duration },
    /// No session bus: the launcher can't be reached.
    NoBus,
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
const NOT_ANSWERING: &str =
    "The Epic Games Launcher isn't responding. Quit it from its tray icon, then press Play again.";
const NO_RECEIVER: &str = "Lodestar couldn't hand the game to the Epic Games Launcher, so it opened the launcher \
     for you: start the game from there.";
const NO_BUS: &str = "Lodestar couldn't reach the Epic Games Launcher, so it opened the launcher for you: \
     start the game from there.";
const CLOSED_BEFORE_GAME: &str = "The Epic Games Launcher closed before the game started. Press Play to try again.";
const NOT_STARTED: &str = "The game didn't start. If the Epic Games Launcher isn't responding, \
     quit it from its tray icon, then press Play again.";

/// Wait until the launcher is the running single instance, starting it first (`hidden`: in the
/// tray) when it doesn't run. Never sends the link itself.
pub(crate) fn prepare(ops: &mut dyn Ops, hidden: bool) -> Route {
    if !ops.parent_alive() {
        return Route::Cancelled;
    }
    let t0 = ops.now();
    let first = ops.look();
    if first.bus == Bus::Unavailable {
        return Route::NoBus;
    }
    if let Some(owner) = first.owner {
        return Route::Ready { owner, started: false, waited: Duration::ZERO };
    }
    ops.note(Note::Starting);
    let start = |ops: &mut dyn Ops| match ops.start(hidden) {
        Ok(what) => {
            eprintln!(
                "Epic Games Launcher isn't running: started it{} ({what})",
                if hidden { " in the background" } else { "" }
            );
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
    let mut holder: Option<(String, Duration)> = None;
    let mut gone: Option<Duration> = None;
    let mut unanswered: Option<Duration> = None;
    let mut slow = false;
    loop {
        ops.sleep(POLL);
        if !ops.parent_alive() {
            return Route::Cancelled;
        }
        let s = ops.look();
        let now = ops.now();
        if s.bus != Bus::CallFailed {
            unanswered = None;
        }
        match s.bus {
            Bus::Unavailable => return Route::NoBus,
            // Nothing known this time: neither a holder nor its absence; for long, no bus.
            Bus::CallFailed => {
                if now.saturating_sub(*unanswered.get_or_insert(now)) >= NO_ANSWER_WAIT {
                    return Route::NoBus;
                }
            }
            Bus::Ok => match (&s.owner, &holder) {
                (Some(o), Some((h, since))) if o == h => {
                    if now.saturating_sub(*since) >= SETTLE {
                        return Route::Ready { owner: o.clone(), started, waited: now.saturating_sub(t0) };
                    }
                }
                (Some(o), _) => holder = Some((o.clone(), now)),
                (None, _) => holder = None,
            },
        }
        if !s.gone() {
            gone = None;
        } else if now.saturating_sub(*gone.get_or_insert(now)) >= GONE_GRACE {
            // One that was closing when Play was pressed is started again, once; one this
            // helper started that closed again isn't (something is wrong: say so).
            if started {
                return Route::GaveUp(CLOSED_STARTING.into());
            }
            if let Err(r) = start(ops) {
                return r;
            }
            started = true;
            gone = None;
        }
        if !slow && now.saturating_sub(t0) >= SLOW_AFTER {
            slow = true;
            ops.note(Note::Slow);
        }
        if now.saturating_sub(t0) >= READY_TIMEOUT || now >= WATCH_LIMIT {
            return Route::GaveUp(NOT_READY.into());
        }
    }
}

/// Why a link didn't go out.
enum NotSent {
    /// The holder went away first: get the launcher ready again.
    Again,
    /// The end of the helper's run.
    End(End),
}

/// Send the link to `owner`.
fn send(ops: &mut dyn Ops, link: &str, owner: &str) -> Result<(), NotSent> {
    // Lodestar may have gone while the launcher was looked at.
    if !ops.parent_alive() {
        return Err(NotSent::End(End::Cancelled));
    }
    match ops.deliver(link, owner) {
        Delivery::Done => {}
        Delivery::HolderGone => {
            eprintln!("the Epic Games Launcher went away just as the link went out; waiting for it again");
            return Err(NotSent::Again);
        }
        Delivery::NoReceiver(e) => {
            // Never `xdg-open` it instead: that copy can become the launcher, link in argv.
            eprintln!("the Epic Games Launcher has no single-instance call ({e}); showing it");
            if let Err(e) = ops.show() {
                eprintln!("couldn't show the Epic Games Launcher: {e:#}");
            }
            return Err(NotSent::End(End::GaveUp(NO_RECEIVER.into())));
        }
        Delivery::Unsure(e) => {
            // Not sent again: it may well have it (the watch shows the window if it hangs).
            eprintln!("the Epic Games Launcher didn't answer in time ({e}); taking the link as sent");
        }
        Delivery::Failed(e) => {
            eprintln!("the Epic Games Launcher didn't take the link: {e}");
            return Err(NotSent::End(End::GaveUp(NOT_ANSWERING.into())));
        }
    }
    ops.note(Note::Sent);
    Ok(())
}

/// Get the launcher ready, send the link once, then watch for the game (`watch`: Lodestar
/// follows the launch by the game's folder; without that the launcher is started with its
/// window, as nothing could say that it needs the player).
pub(crate) fn drive(link: &str, watch: bool, ops: &mut dyn Ops) -> End {
    let mut tries = 0;
    let mut holder = loop {
        let owner = match prepare(ops, watch) {
            Route::Ready { owner, started, waited } => {
                if started || !waited.is_zero() {
                    eprintln!(
                        "Epic Games Launcher {} after {:.1} s; sending the game's link",
                        if started { "ready" } else { "finished starting" },
                        waited.as_secs_f64()
                    );
                }
                owner
            }
            Route::NoBus => {
                eprintln!("no session bus: the Epic Games Launcher can't be handed the link; showing it");
                if let Err(e) = ops.show() {
                    eprintln!("couldn't show the Epic Games Launcher: {e:#}");
                }
                return End::GaveUp(NO_BUS.into());
            }
            Route::Cancelled => return End::Cancelled,
            Route::GaveUp(why) => return End::GaveUp(why),
        };
        // No link so late that the game couldn't be waited for (nor the window shown).
        if ops.now() + SHOW_AFTER > WATCH_LIMIT {
            return End::GaveUp(NOT_READY.into());
        }
        match send(ops, link, &owner) {
            Ok(()) => break owner,
            Err(NotSent::Again) if tries + 1 < MAX_TRIES => {
                tries += 1;
                ops.sleep(POLL);
            }
            Err(NotSent::Again) => return End::GaveUp(NOT_READY.into()),
            Err(NotSent::End(e)) => return e,
        }
    };
    if !watch {
        return End::Sent;
    }
    let mut sent_at = ops.now();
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
        // Taken over by a new holder before the game came, once it has kept the name for a
        // moment. Soon after the link (a restart to update itself, the link it was holding
        // possibly lost with the old one): the new one gets the link. After the window was
        // shown (it restarted for the player, maybe hidden in the tray again): its window is
        // shown, and the player starts the game there; a link this late could start a game
        // already played and quit.
        match &s.owner {
            Some(o) if *o != holder => match &new_holder {
                Some((n, since)) if n == o => {
                    if now.saturating_sub(*since) >= SETTLE && resends < MAX_RESENDS {
                        resends += 1;
                        holder = o.clone();
                        new_holder = None;
                        if !shown && now.saturating_sub(sent_at) < SHOW_AFTER && now + SHOW_AFTER <= WATCH_LIMIT {
                            eprintln!(
                                "the Epic Games Launcher restarted before the game started; sending the link again"
                            );
                            match send(ops, link, &holder) {
                                Ok(()) => sent_at = now,
                                // Gone again: the next holder is waited for.
                                Err(NotSent::Again) => holder.clear(),
                                Err(NotSent::End(e)) => return e,
                            }
                        } else {
                            eprintln!("the Epic Games Launcher restarted; showing it again");
                            shown = true;
                            match ops.show() {
                                Ok(()) => ops.note(Note::NeedsYou),
                                Err(e) => eprintln!("couldn't show the Epic Games Launcher: {e:#}"),
                            }
                        }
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
            match ops.show() {
                Ok(()) => ops.note(Note::NeedsYou),
                Err(e) => eprintln!("couldn't show the Epic Games Launcher: {e:#}"),
            }
        }
        if now >= WATCH_LIMIT {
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
            // The last line: the launch ends with it (track::EXIT_GAVE_UP). Before the note,
            // which `--play` takes as the moment to read it.
            eprintln!("{why}");
            ops.note(Note::Failed);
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
    /// The Lodestar that follows the launch: the helper stops when it is gone.
    pub parent: Option<i32>,
}

pub(crate) fn parse_args(it: &mut dyn Iterator<Item = String>) -> Option<Args> {
    let link = it.next().filter(|l| crate::scan::epic_launcher::is_link(l))?;
    let mut a = Args { link, ..Default::default() };
    while let Some(o) = it.next() {
        match o.as_str() {
            "--note" => a.note = Some(PathBuf::from(it.next()?)),
            "--folder" => a.folder = Some(PathBuf::from(it.next()?)),
            "--parent" => a.parent = Some(it.next()?.parse().ok().filter(|p| *p > 1)?),
            _ => return None,
        }
    }
    Some(a)
}

/// `lodestar --epic-launch <link> [--note N] [--folder F] [--parent P]`: returns the process
/// exit code.
pub fn cli(it: &mut dyn Iterator<Item = String>) -> i32 {
    match parse_args(it) {
        Some(a) => {
            let (link, watch) = (a.link.clone(), a.folder.is_some());
            run(&link, watch, &mut RealOps::new(a))
        }
        None => {
            eprintln!(
                "{FLAG} needs an Epic Games Launcher link (com.epicgames.launcher://…), then --note / --folder / --parent"
            );
            2
        }
    }
}

/// A bus name of the launcher's single-instance lock: `com.epicgames.eglv2.SingleInstance`
/// (tauri may add the version after the identifier).
pub(crate) fn is_single_instance_name(name: &str) -> bool {
    name.starts_with(crate::scan::epic_launcher::DATA_FOLDER) && name.ends_with(".SingleInstance")
}

/// The object the single-instance plugin serves under `name`: its dots turned into slashes
/// (`/com/epicgames/eglv2/SingleInstance`).
pub(crate) fn single_instance_path(name: &str) -> String {
    format!("/{}", name.replace('.', "/").replace('-', "_"))
}

/// The executable of Epic's Linux launcher itself (`…/usr/bin/EpicGamesLauncher` inside its
/// AppImage, or an extracted copy), by its file name. Not the AppImage's runtime, which can be
/// left over after the launcher ended (`EpicGamesLauncher-x86_64.AppImage`), and not the
/// Windows launcher in a Wine prefix (`EpicGamesLauncher.exe`).
pub(crate) fn is_launcher_program(exe_name: &str) -> bool {
    let n = exe_name.strip_suffix(" (deleted)").unwrap_or(exe_name).to_ascii_lowercase();
    n.starts_with("epicgameslauncher") && !n.ends_with(".exe") && !n.ends_with(".appimage")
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

struct RealOps {
    t0: Instant,
    home: PathBuf,
    args: Args,
    bus: Option<zbus::blocking::Connection>,
    bus_tried: bool,
    /// The single-instance name last seen held (its object path is made from it).
    lock_name: Option<String>,
    /// The executable of the Lodestar given by `--parent` when the helper started: one that
    /// restarted in place (after an update) is another.
    parent_exe: Option<PathBuf>,
    /// Processes that started before this (clock ticks since boot) aren't the game's.
    since: u64,
}

impl RealOps {
    fn new(args: Args) -> RealOps {
        let since = crate::procfs::read_stat(std::process::id() as i32).map(|p| p.start).unwrap_or(0);
        let parent_exe = args.parent.and_then(exe_of);
        RealOps {
            t0: Instant::now(),
            home: dirs::home_dir().unwrap_or_default(),
            args,
            bus: None,
            bus_tried: false,
            lock_name: None,
            parent_exe,
            since,
        }
    }

    fn connection(&mut self) -> Option<&zbus::blocking::Connection> {
        if !self.bus_tried {
            self.bus_tried = true;
            match session_bus() {
                Ok(c) => self.bus = Some(c),
                Err(e) => eprintln!("can't reach the session bus: {e}"),
            }
        }
        self.bus.as_ref()
    }

    /// Start a launcher command detached: its own session, scope and working folder, without
    /// Lodestar's variables (the launch's tag included, so the launcher isn't taken for the
    /// game).
    fn spawn_launcher(&self, program: &str, args: &[String]) -> anyhow::Result<u32> {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(program);
        cmd.args(args)
            .current_dir(&self.home)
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

/// The executable of process `pid`, without the " (deleted)" a rebuilt program gets.
fn exe_of(pid: i32) -> Option<PathBuf> {
    let x = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    match x.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => Some(PathBuf::from(s)),
        None => Some(x),
    }
}

#[cfg(not(test))]
fn session_bus() -> Result<zbus::blocking::Connection, String> {
    zbus::blocking::connection::Builder::session()
        .and_then(|b| b.method_timeout(CALL_TIMEOUT).build())
        .map_err(|e| e.to_string())
}

/// Tests never ask the real session bus.
#[cfg(test)]
fn session_bus() -> Result<zbus::blocking::Connection, String> {
    Err("tests never use the real session bus".into())
}

/// The launcher's single-instance name and its holder, if anyone holds it.
fn single_instance_holder(conn: &zbus::blocking::Connection) -> zbus::Result<Option<(String, String)>> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn)?;
    for name in dbus.list_names()? {
        if !is_single_instance_name(name.as_str()) {
            continue;
        }
        // Gone between the two calls: nobody holds it.
        if let Ok(owner) = dbus.get_name_owner(name.as_ref()) {
            return Ok(Some((name.to_string(), owner.to_string())));
        }
    }
    Ok(None)
}

/// What a failed single-instance call means.
pub(crate) fn delivery_error(e: &zbus::Error) -> Delivery {
    if let zbus::Error::MethodError(name, msg, _) = e {
        let detail = format!("{}{}", name.as_str(), msg.as_deref().map(|m| format!(": {m}")).unwrap_or_default());
        return match name.as_str() {
            // Gone before the call reached it, or while it was on its way (a restart).
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.NoReply" => Delivery::HolderGone,
            "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.UnknownInterface"
            | "org.freedesktop.DBus.Error.UnknownMethod" => Delivery::NoReceiver(detail),
            _ => Delivery::Failed(detail),
        };
    }
    if let zbus::Error::InputOutput(io) = e
        && io.kind() == std::io::ErrorKind::TimedOut
    {
        return Delivery::Unsure(e.to_string());
    }
    Delivery::Failed(e.to_string())
}

/// What one introspected object says: where below it the single-instance interface is
/// served (`Some("")`: by the object itself; zbus describes the whole subtree, nested), and its
/// direct children (other servers may list only those, to be asked in turn).
pub(crate) fn introspected(xml: &str) -> (Option<String>, Vec<String>) {
    let attr = |tag: &str| {
        let rest = tag.split_once("name=\"")?.1;
        Some(rest.split('"').next()?.to_string())
    };
    // Names of the nodes we are inside (the described object itself first, unnamed).
    let mut stack: Vec<String> = vec![];
    let mut children = vec![];
    for piece in xml.split('<').skip(1) {
        let tag = piece.split('>').next().unwrap_or("");
        if tag.starts_with("/node") {
            stack.pop();
        } else if tag.starts_with("node") && !tag.starts_with("node_") {
            // The object itself may carry its own full path as its name: not a child.
            let name = if stack.is_empty() { String::new() } else { attr(tag).unwrap_or_default() };
            if stack.len() == 1 && !name.is_empty() {
                children.push(name.clone());
            }
            if !tag.ends_with('/') {
                stack.push(name);
            }
        } else if tag.starts_with("interface") && attr(tag).as_deref() == Some(SI_INTERFACE) {
            let path: Vec<&str> = stack.iter().skip(1).map(String::as_str).collect();
            return (Some(path.join("/")), children);
        }
    }
    (None, children)
}

/// Where `owner` serves the single-instance call, asked by introspection (read only; a few
/// levels, a few dozen objects at most).
fn find_single_instance(conn: &zbus::blocking::Connection, owner: &str) -> Option<String> {
    let mut queue = std::collections::VecDeque::from([("/".to_string(), 0)]);
    let mut asked = 0;
    while let Some((path, depth)) = queue.pop_front() {
        asked += 1;
        if asked > 64 {
            return None;
        }
        let xml = zbus::blocking::fdo::IntrospectableProxy::builder(conn)
            .destination(owner)
            .and_then(|b| b.path(path.as_str()))
            .and_then(|b| b.build())
            .and_then(|p| p.introspect().map_err(zbus::Error::from))
            .ok()?;
        let (served, children) = introspected(&xml);
        if let Some(below) = served {
            let base = path.trim_end_matches('/');
            return Some(if below.is_empty() { path } else { format!("{base}/{below}") });
        }
        if depth < 8 {
            let base = path.trim_end_matches('/');
            queue.extend(children.into_iter().map(|c| (format!("{base}/{c}"), depth + 1)));
        }
    }
    None
}

/// Whether the launcher's own program runs for this user (`/proc`), not a zombie.
fn launcher_running(proc_root: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid(2) has no failure mode and touches no memory.
    let me = unsafe { libc::getuid() };
    let Ok(rd) = std::fs::read_dir(proc_root) else { return false };
    rd.flatten().any(|e| {
        let name = e.file_name();
        if name.to_str().and_then(|n| n.parse::<i32>().ok()).is_none() || e.metadata().map(|m| m.uid()).ok() != Some(me)
        {
            return false;
        }
        let p = e.path();
        // A process that has exited (a zombie) has an empty command line.
        let live = std::fs::read(p.join("cmdline")).is_ok_and(|c| !c.is_empty());
        live && std::fs::read_link(p.join("exe"))
            .ok()
            .and_then(|x| x.file_name().map(|n| n.to_string_lossy().into_owned()))
            .is_some_and(|n| is_launcher_program(&n))
    })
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
        let (bus, owner) = match self.connection().map(single_instance_holder) {
            None => (Bus::Unavailable, None),
            Some(Ok(h)) => {
                let owner = h.map(|(name, owner)| {
                    self.lock_name = Some(name);
                    owner
                });
                (Bus::Ok, owner)
            }
            Some(Err(e)) => {
                eprintln!("asking the session bus failed: {e}");
                (Bus::CallFailed, None)
            }
        };
        Seen { owner, bus, running: launcher_running(Path::new("/proc")) }
    }

    fn start(&mut self, hidden: bool) -> anyhow::Result<String> {
        let (program, args) = if hidden { hidden_command(&self.home) } else { launcher_command(&self.home) }
            .ok_or_else(|| anyhow!("no Epic Games Launcher program found"))?;
        let pid = self.spawn_launcher(&program, &args)?;
        Ok(format!("{} {}, pid {pid}", program, args.join(" ")))
    }

    fn deliver(&mut self, link: &str, owner: &str) -> Delivery {
        let Some(name) = self.lock_name.clone() else {
            return Delivery::Failed("no single-instance name seen".into());
        };
        // What a second copy of the launcher would forward: its program and the link.
        let program = launcher_command(&self.home).map(|(p, _)| p).unwrap_or_else(|| "EpicGamesLauncher".into());
        let body = (vec![program, link.to_string()], self.home.display().to_string());
        let Some(conn) = self.connection() else { return Delivery::Failed("no session bus".into()) };
        let call = |path: &str| match conn.call_method(Some(owner), path, Some(SI_INTERFACE), SI_METHOD, &body) {
            Ok(_) => Delivery::Done,
            Err(e) => delivery_error(&e),
        };
        let path = single_instance_path(&name);
        match call(&path) {
            Delivery::NoReceiver(e) => match find_single_instance(conn, owner) {
                Some(p) if p != path => {
                    eprintln!("the single-instance call is at {p}, not {path}");
                    call(&p)
                }
                _ => Delivery::NoReceiver(e),
            },
            d => d,
        }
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
        let Some(p) = self.args.parent else { return true };
        // SAFETY: getppid(2) has no failure mode and touches no memory.
        let ppid = unsafe { libc::getppid() };
        ppid == p && exe_of(p) == self.parent_exe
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
