//! Keeps Steam's harmless windows (`super::windows`) out of sight while Steam starts a game, from
//! the moment they open.
//!
//! * A thread follows Steam's logs from the launch on (inotify: read as Steam writes them) and
//!   says which windows are harmless now ([`Harmless`]).
//! * On KDE Plasma 6 (Wayland and X11) a script stays loaded in KWin for the launch (`quiet.js`)
//!   and minimises them as KWin adds them, before their first picture. It asks what is harmless
//!   over D-Bus (`Next`, answered when that changes) and says which windows it minimised (`Hid`),
//!   that the player opened Steam (`Opened`) and why it did so (`Note`, for Lodestar's log). At the end it brings them back itself, before it
//!   is unloaded (`Done`): that needs none of the D-Bus tools, which can be slow. It is loaded and
//!   unloaded as Lodestar's other scripts are (`winhide_wayland::load_kwin_script`), and unloads
//!   itself after a crash.
//! * Elsewhere, or when KWin refuses the script, the X display's own list of windows is followed
//!   (`super::x11`).
//! * Lodestar's log says which way it is, or why Steam's windows aren't followed, and each
//!   decision about a window, so that a report can be answered from it.
//!
//! Launcher hygiene starts and stops it, brings back what it hid when the launch ends before the
//! game ran, and minimises on its own times too, for when neither works.

use super::logs::{self, Tail};
use super::windows::{self, Harmless};
use crate::launch::winhide_wayland::{self as kwin, Compositor};
use parking_lot::{Condvar, Mutex};
use std::io::Write as _;
use std::os::fd::{AsRawFd as _, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

pub const PATH: &str = "/io/github/Dormant_Hero/Lodestar/Steam";
pub const IFACE: &str = "io.github.Dormant_Hero.Lodestar.Steam";

/// `Next` is answered at least this often, so the script knows Lodestar is there …
const ALIVE_EVERY: Duration = Duration::from_secs(10);
/// … and without an answer for this long it stops and brings back what it minimised. D-Bus
/// itself gives up on an answer after 25 seconds.
const DEAD_AFTER_MS: u64 = 15_000;

/// How long after its interface opened the window for the shaders console_log may take to say that
/// Steam begins with them.
const STEP_WITHIN: Duration = Duration::from_secs(3);

/// So many lines about windows go into Lodestar's log for one launch.
const MOST_NOTES: usize = 60;

/// How long the script may take to say it is done at the end.
const DONE_WITHIN: Duration = Duration::from_secs(1);
/// How long the session bus may take to let Lodestar on, and the thread that follows the windows
/// to end: a bus can take the connection and never answer.
const BUS_WITHIN: Duration = Duration::from_secs(3);
const END_WITHIN: Duration = Duration::from_secs(2);

/// What comes back up, behind the window in front, as the watch stops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Back {
    #[default]
    Nothing,
    /// The windows it minimised.
    Own,
    /// Also Steam's main window that was open before and that launcher hygiene minimised.
    All,
}

/// What the threads and the script share.
pub struct Shared {
    state: Mutex<State>,
    /// The script waits here for its loading thread's stop.
    changed: Condvar,
    /// Wakes the thread that reads the logs, and the one that follows the X display.
    logs: UnixStream,
    windows: UnixStream,
    /// The player opened Steam.
    opened: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    now: Harmless,
    number: u64,
    started: bool,
    stop: bool,
    back: Back,
    /// The script did what it was told at the stop.
    done: bool,
    /// The windows aren't followed any more, nor minimised.
    ended: bool,
    works: bool,
    /// Lines about windows in Lodestar's log so far.
    notes: usize,
    /// The windows minimised and not back up: KWin's own ids, or X11's.
    hid: Vec<String>,
    in_kwin: bool,
    waiting: Vec<Waker>,
}

impl Shared {
    /// What is harmless now (None: stop).
    pub(super) fn harmless(&self) -> Option<Harmless> {
        let s = self.state.lock();
        (!s.stop).then_some(s.now)
    }

    /// Window `w` was minimised.
    pub(super) fn hid(&self, w: &str) {
        let mut s = self.state.lock();
        if !s.hid.iter().any(|x| x == w) {
            s.hid.push(w.to_string());
        }
    }

    /// It is back up.
    pub(super) fn back(&self, w: &str) {
        self.state.lock().hid.retain(|x| x != w);
    }

    /// The windows are followed from now on (`false`: no longer).
    pub(super) fn works(&self, on: bool) {
        self.state.lock().works = on;
    }

    /// A decision about a window, for Lodestar's log. What comes over D-Bus could be anything.
    pub(super) fn note(&self, line: &str) {
        let n = {
            let mut s = self.state.lock();
            s.notes += 1;
            s.notes
        };
        if n <= MOST_NOTES {
            log::info!("Steam's windows: {}", note_line(line));
        }
    }

    /// The player opened Steam.
    pub(super) fn opened(&self) {
        self.opened.store(true, Ordering::Relaxed);
    }

    /// Something changed: everyone waiting looks again.
    fn change(&self, f: impl FnOnce(&mut State)) {
        let waiting = {
            let mut s = self.state.lock();
            f(&mut s);
            s.number += 1;
            std::mem::take(&mut s.waiting)
        };
        self.changed.notify_all();
        waiting.into_iter().for_each(Waker::wake);
        let _ = (&self.windows).write(&[1]);
    }
}

/// `text` as one line of a sensible length.
fn note_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect()
}

/// Empty a non-blocking wake-up pipe.
pub(super) fn drain(fd: RawFd) {
    let mut buf = [0u8; 4096];
    // SAFETY: reads into a buffer of that size from a non-blocking descriptor.
    while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

struct Answers(Arc<Shared>);

#[zbus::interface(name = "io.github.Dormant_Hero.Lodestar.Steam")]
impl Answers {
    /// "<number> <letters>" once its number isn't `seen` any more.
    async fn next(&self, seen: &str) -> String {
        std::future::poll_fn(|cx| {
            let mut s = self.0.state.lock();
            if s.number.to_string() == seen && !s.stop {
                s.waiting.push(cx.waker().clone());
                return Poll::Pending;
            }
            // "x": the script hides nothing more and doesn't ask again.
            let end = match s.back {
                Back::Nothing => "x",
                Back::Own => "xb",
                Back::All => "xbo",
            };
            Poll::Ready(format!("{} {}", s.number, if s.stop { end.into() } else { s.now.letters() }))
        })
        .await
    }

    /// The script minimised `window` (its `internalId`).
    fn hid(&self, window: &str) {
        self.0.hid(window);
    }

    /// `window` is back up.
    fn back(&self, window: &str) {
        self.0.back(window);
    }

    /// What the script decided about a window, and why.
    fn note(&self, line: &str) {
        self.0.note(line);
    }

    /// The script did what it was told at its end.
    fn done(&self) {
        self.0.change(|s| s.done = true);
    }

    /// The player opened Steam (its window `_window`): the script hides nothing more.
    fn opened(&self, _window: &str) {
        self.0.opened();
    }
}

/// The script loaded as `name`, asking on the bus name `feed`.
fn script(name: &str, feed: &str) -> String {
    let list = |l: &[&str]| serde_json::to_string(l).unwrap_or_else(|_| "[]".into());
    let str = crate::screens::kwin::js_str;
    format!(
        "const scriptName = {};\nconst launchingTitles = {};\nconst mainTitles = {};\nconst feed = {};\nconst feedPath = {};\n\
         const feedIface = {};\nconst waitFor = {};\nconst lateFor = {};\nconst soonFor = {};\n\
         const deadAfter = {DEAD_AFTER_MS};\n{}",
        str(name),
        list(windows::LAUNCHING),
        list(windows::MAIN),
        str(feed),
        str(PATH),
        str(IFACE),
        windows::WAIT.as_millis(),
        windows::LATE.as_millis(),
        windows::SOON.as_millis(),
        include_str!("quiet.js"),
    )
}

/// One launch's watch over Steam's windows; dropping it stops it (KWin's script is unloaded).
pub struct Quiet {
    shared: Arc<Shared>,
}

impl Quiet {
    /// Watch while Steam starts `appid`, its logs read on from `tail`; `opened` is set when the
    /// player opens Steam themself. None in unit tests (they
    /// never reach for the user's desktop), and without Steam's logs: a question of Steam's
    /// couldn't be told.
    pub fn start(appid: u32, tail: Tail, opened: Arc<AtomicBool>) -> Option<Quiet> {
        if cfg!(test) {
            return None;
        }
        if tail.dirs().is_empty() {
            log::info!("Steam's windows aren't followed: no logs of Steam's found");
            return None;
        }
        Quiet::start_with(appid, tail, opened, |shared, wake| {
            let desktop = kwin::detect();
            if desktop == Compositor::Kwin && in_kwin(shared) {
                return;
            }
            let how = match desktop {
                Compositor::Kwin => "without KWin's script they can show for a moment",
                Compositor::Hyprland => "Hyprland has no minimised windows, so they may stay on screen",
                Compositor::Sway => "Sway has no minimised windows, so they may stay on screen",
                Compositor::Other => "on this desktop they can show for a moment",
            };
            log::info!("following Steam's windows over X11: {how}");
            // x11rb can panic on a malformed $DISPLAY.
            let watched =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::x11::watch(None, shared, wake)));
            shared.works(false);
            match watched {
                Ok(Ok(())) => {}
                Ok(Err(e)) => log::info!("Steam's windows aren't followed: {e:#}"),
                Err(_) => log::warn!("Steam's windows aren't followed: the X display can't be used"),
            }
        })
        .inspect_err(|e| log::warn!("couldn't watch Steam's windows: {e}"))
        .ok()
    }

    /// With the thread's part that hides the windows given (tests).
    pub(super) fn start_with(
        appid: u32,
        tail: Tail,
        opened: Arc<AtomicBool>,
        hide: impl FnOnce(&Arc<Shared>, RawFd) + Send + 'static,
    ) -> std::io::Result<Quiet> {
        let (logs, logs_wake) = UnixStream::pair()?;
        let (wins, wins_wake) = UnixStream::pair()?;
        for s in [&logs, &logs_wake, &wins, &wins_wake] {
            s.set_nonblocking(true)?;
        }
        let state = State { now: Harmless::now(None, false), number: 1, ..Default::default() };
        let shared =
            Arc::new(Shared { state: Mutex::new(state), changed: Condvar::new(), logs, windows: wins, opened });
        // Dropped, so ended, when a thread can't be started.
        let q = Quiet { shared: shared.clone() };
        let s = shared.clone();
        let t = std::thread::Builder::new().name("steam-logs".into());
        t.spawn(move || follow(&s, appid, tail, logs_wake.as_raw_fd()))?;
        let t = std::thread::Builder::new().name("steam-windows".into());
        t.spawn(move || {
            hide(&shared, wins_wake.as_raw_fd());
            shared.change(|s| s.ended = true);
        })?;
        Ok(q)
    }

    /// The game runs: only a "Launching…" window that is still around is harmless from now on.
    pub fn started(&self) {
        self.shared.change(|s| s.started = true);
        let _ = (&self.shared.logs).write(&[1]);
    }

    /// The player opened Steam during the launch.
    #[cfg(test)]
    pub fn opened(&self) -> bool {
        self.shared.opened.load(Ordering::Relaxed)
    }

    /// Steam's windows are followed (not yet, or no way to: false).
    pub fn works(&self) -> bool {
        self.shared.state.lock().works
    }

    /// Stop, with `back` up again when it returns. False: not the main window from before
    /// ([`Back::All`]); that is left to the caller.
    pub fn stop(self, back: Back) -> bool {
        let hid = {
            let mut s = self.shared.state.lock();
            s.back = back;
            s.hid.len()
        };
        self.end();
        if back != Back::Nothing && hid > 0 {
            log::info!("{hid} window(s) of Steam's back up");
        }
        let mut s = self.shared.state.lock();
        // Nothing may be minimised after this, but it isn't worth waiting for ever.
        let until = Instant::now() + END_WITHIN;
        while !s.ended && !self.shared.changed.wait_until(&mut s, until).timed_out() {}
        if s.in_kwin || back == Back::Nothing || s.hid.is_empty() {
            return s.in_kwin && s.done;
        }
        let ids: Vec<u32> = s.hid.iter().filter_map(|w| w.parse().ok()).collect();
        let r = std::panic::catch_unwind(|| crate::launch::winhide::restore(None, &ids));
        if let Ok(Err(e)) = r {
            log::info!("bringing Steam's windows back: {e:#}");
        }
        false
    }

    fn end(&self) {
        self.shared.change(|s| s.stop = true);
        let _ = (&self.shared.logs).write(&[1]);
    }

    /// The windows minimised and not back up since.
    #[cfg(test)]
    pub fn hid(&self) -> Vec<String> {
        self.shared.state.lock().hid.clone()
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        self.end();
    }
}

/// Serve the script's questions, load it and keep it until the stop. False when KWin refused it.
fn in_kwin(shared: &Arc<Shared>) -> bool {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("{IFACE}.p{}.n{n}", std::process::id());
    let Some(_conn) = serve_within(BUS_WITHIN, zbus::blocking::connection::Builder::session, shared, &name) else {
        return false;
    };
    let begun = Instant::now();
    let Some(loaded) = kwin::load_kwin_script("steam", |own| script(own, &name)) else {
        log::info!("KWin refused the script for Steam's windows");
        return false;
    };
    log::info!("following Steam's windows with a script in KWin, loaded in {} ms", begun.elapsed().as_millis());
    let mut s = shared.state.lock();
    (s.works, s.in_kwin) = (true, true);
    while !s.stop {
        shared.changed.wait(&mut s);
    }
    // Never unloaded before it brought them back.
    let until = Instant::now() + DONE_WITHIN;
    while !s.done && !shared.changed.wait_until(&mut s, until).timed_out() {}
    let left = if s.done || s.back == Back::Nothing { vec![] } else { s.hid.clone() };
    drop(s);
    if !left.is_empty() {
        log::info!("KWin's script for Steam's windows didn't answer: bringing them back another way");
        kwin::restore(&left, &[]);
    }
    // The script unloads itself too: nobody waits for this.
    shared.change(|s| s.ended = true);
    kwin::unload_kwin_script(&loaded);
    true
}

/// Answer the script's questions on `bus`, if that lets Lodestar on in time.
fn serve_within(
    limit: Duration,
    bus: impl FnOnce() -> zbus::Result<zbus::blocking::connection::Builder<'static>> + Send + 'static,
    shared: &Arc<Shared>,
    name: &str,
) -> Option<zbus::blocking::Connection> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (shared, name) = (shared.clone(), name.to_string());
    let serve = move || {
        // Too late: the connection is closed again.
        let _ = tx.send(bus().and_then(|b| serve_on(b, shared, &name)));
    };
    std::thread::Builder::new().name("steam-windows-bus".into()).spawn(serve).ok()?;
    match rx.recv_timeout(limit) {
        Ok(Ok(c)) => return Some(c),
        Ok(Err(e)) => log::warn!("no answers for KWin's script about Steam's windows on D-Bus ({e})"),
        Err(_) => log::warn!("the session bus doesn't answer: no script about Steam's windows for KWin"),
    }
    None
}

fn serve_on(
    builder: zbus::blocking::connection::Builder<'static>,
    shared: Arc<Shared>,
    name: &str,
) -> zbus::Result<zbus::blocking::Connection> {
    builder.name(name.to_string())?.serve_at(PATH, Answers(shared))?.build()
}

/// Read Steam's logs as it writes them, and say what is harmless whenever that changes.
fn follow(shared: &Shared, appid: u32, mut tail: Tail, wake: RawFd) {
    let notify = LogNotices::new(&tail);
    let mut said = logs::Launch::default();
    // Steam's main window may open for the shaders when Steam is already past them (few to do).
    let mut shaders_since: Option<Instant> = None;
    // Until when console_log may still say what Steam's interface said already.
    let mut announced: Option<Instant> = None;
    let mut told = Instant::now();
    loop {
        for s in tail.read(appid) {
            if s == logs::Said::ShowsShaders {
                announced = Some(Instant::now() + STEP_WITHIN);
            }
            said.take(s);
        }
        let (stop, started, was) = {
            let s = shared.state.lock();
            (s.stop, s.started, s.now)
        };
        if stop {
            return;
        }
        let mut now = Harmless::now(said.shown(), started);
        announced = announced.filter(|t| !now.step && !started && !now.asks && Instant::now() < *t);
        now.main |= announced.is_some();
        if now.step && !was.step {
            shaders_since = Some(Instant::now());
        } else if now.main {
            shaders_since.get_or_insert_with(Instant::now);
        } else if !started && !now.asks && shaders_since.is_some_and(|t| t.elapsed() < windows::SOON) {
            now.main = true;
        } else {
            shaders_since = None;
        }
        if now != was || told.elapsed() >= ALIVE_EVERY {
            shared.change(|s| s.now = now);
            told = Instant::now();
        }
        let linger = shaders_since.filter(|_| !now.step).map(|t| t + windows::SOON);
        let next = announced.or(linger).map_or(told + ALIVE_EVERY, |t| t.min(told + ALIVE_EVERY));
        notify.wait(wake, next.saturating_duration_since(Instant::now()));
    }
}

/// The kernel's notices about Steam's log folders.
struct LogNotices(Option<std::os::fd::OwnedFd>);

impl LogNotices {
    fn new(tail: &Tail) -> LogNotices {
        use std::os::fd::FromRawFd as _;
        // SAFETY: a new descriptor, owned below; the paths are valid C strings for the calls.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return LogNotices(None);
        }
        let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
        for d in tail.dirs() {
            use std::os::unix::ffi::OsStrExt as _;
            if let Ok(p) = std::ffi::CString::new(d.as_os_str().as_bytes()) {
                let what = libc::IN_MODIFY | libc::IN_CREATE | libc::IN_MOVED_TO;
                unsafe { libc::inotify_add_watch(fd.as_raw_fd(), p.as_ptr(), what) };
            }
        }
        LogNotices(Some(fd))
    }

    /// Until a log changed, `wake` is readable, or `limit`; without notices, a moment.
    fn wait(&self, wake: RawFd, limit: Duration) {
        let own = self.0.as_ref().map(|f| f.as_raw_fd());
        let limit = if own.is_some() { limit } else { limit.min(Duration::from_millis(100)) };
        let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // A negative descriptor is left out by poll.
        let mut fds = [fd(own.unwrap_or(-1)), fd(wake)];
        let ms = i32::try_from(limit.as_millis() + 1).unwrap_or(i32::MAX);
        // SAFETY: two pollfds that outlive the call.
        unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        own.into_iter().chain([wake]).for_each(drain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::SteamStep;

    fn wait_for(what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(10), "never: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn append(path: &std::path::Path, text: &str) {
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path).unwrap();
        writeln!(f, "[2026-12-23 21:18:31] {text}").unwrap();
    }

    fn task(t: &str) -> String {
        format!("GameAction [AppID 570, ActionID 1] : LaunchApp {t}")
    }

    #[test]
    fn what_is_harmless_follows_steams_logs() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let tail = Tail::new(&[dir.path().to_path_buf()], true);
        let q = Quiet::start_with(570, tail, Default::default(), |_, _| {}).unwrap();
        let shared = q.shared.clone();
        let is = |step| shared.harmless() == Some(Harmless::now(step, false));
        let (cold, update, shaders) = (None, Some(SteamStep::Updating), Some(SteamStep::Shaders(None)));
        assert!(is(cold));
        append(&logs.join("bootstrap_log.txt"), "Found pending update");
        wait_for("the update", || is(update));
        append(&logs.join("bootstrap_log.txt"), "Update complete, launching Steam...");
        wait_for("its end", || is(cold));
        let begun = Instant::now();
        append(&logs.join("console_log.txt"), &task("changed task to ProcessingShaderCache with \"\""));
        wait_for("the shaders", || is(shaders));
        append(&logs.join("console_log.txt"), &task("changed task to CreatingProcess with \"\""));
        wait_for("past the shaders", || is(cold));
        assert!(begun.elapsed() >= windows::SOON, "for a moment longer");
        // Steam's interface says so first, and opens its window.
        let interface = || shared.harmless().is_some_and(|h| h.main && !h.step);
        append(
            &logs.join("webhelper_js.txt"),
            "SteamUI: INFO: LaunchGameAction: OnGameActionUserRequest: 570 LaunchApp ProcessingShaderCache ",
        );
        wait_for("the interface", interface);
        append(&logs.join("console_log.txt"), &task("changed task to SynchronizingControllerConfig with \"\""));
        std::thread::sleep(windows::SOON + Duration::from_millis(100));
        assert!(interface(), "until console_log says so too");
        append(&logs.join("console_log.txt"), &task("changed task to ProcessingShaderCache with \"\""));
        wait_for("console_log", || is(shaders));
        append(&logs.join("console_log.txt"), &task("changed task to CreatingProcess with \"\""));
        wait_for("past them again", || is(cold));
        append(&logs.join("console_log.txt"), &task("waiting for user response to ShowEula \"\""));
        wait_for("the question", || shared.harmless().is_some_and(|h| h.asks));
        append(&logs.join("console_log.txt"), &task("continues with user response \"0\""));
        q.started();
        wait_for("the game", || shared.harmless() == Some(Harmless::now(None, true)));
        drop(q);
        assert!(shared.harmless().is_none(), "stopped");
    }

    #[test]
    fn the_script_is_told_over_d_bus() {
        let Some(bus) = crate::test_support::PrivateBus::start() else {
            eprintln!("dbus-daemon not available; skipping");
            return;
        };
        let q = Quiet::start_with(570, Tail::default(), Default::default(), |_, _| {}).unwrap();
        let on = || zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap();
        let _conn = serve_on(on(), q.shared.clone(), "test.Steam").unwrap();
        let conn = on().build().unwrap();
        let proxy = zbus::blocking::Proxy::new(&conn, "test.Steam", PATH, IFACE).unwrap();
        let next = |seen: &str| -> String { proxy.call("Next", &(seen,)).unwrap() };
        let first = next("");
        let (n, letters) = first.split_once(' ').unwrap();
        assert_eq!(letters, "lw");
        // Asked again with the number it has: answered when something changes, not before.
        let (shared, seen) = (q.shared.clone(), n.to_string());
        let asked = std::thread::spawn({
            let conn = conn.clone();
            move || -> String {
                let p = zbus::blocking::Proxy::new(&conn, "test.Steam", PATH, IFACE).unwrap();
                p.call("Next", &(seen.as_str(),)).unwrap()
            }
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!asked.is_finished());
        // Other calls are answered meanwhile.
        let _: () = proxy.call("Hid", &("{a}",)).unwrap();
        let _: () = proxy.call("Hid", &("{a}",)).unwrap();
        let _: () = proxy.call("Hid", &("{b}",)).unwrap();
        let _: () = proxy.call("Back", &("{b}",)).unwrap();
        let _: () = proxy.call("Note", &("the Launching window hidden",)).unwrap();
        assert_eq!(shared.state.lock().notes, 1);
        assert_eq!(q.hid(), ["{a}"]);
        assert!(!q.opened());
        let _: () = proxy.call("Opened", &("{a}",)).unwrap();
        assert!(q.opened());
        shared.change(|s| s.now = Harmless { launching: true, main: true, ..Default::default() });
        assert!(asked.join().unwrap().ends_with(" lm"));
        shared.change(|s| s.stop = true);
        for (back, letters) in [(Back::Nothing, " x"), (Back::Own, " xb"), (Back::All, " xbo")] {
            shared.state.lock().back = back;
            assert!(next("").ends_with(letters), "the script's end");
        }
        let _: () = proxy.call("Done", &()).unwrap();
        assert!(shared.state.lock().done);
    }

    /// A session bus that takes the connection and never says a word: given up on, and a thread
    /// that is stuck doesn't hold up the end of the watch.
    #[test]
    fn a_silent_session_bus_holds_nothing_up() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("bus");
        let _silent = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let addr = format!("unix:path={}", sock.display());
        let q = Quiet::start_with(570, Tail::default(), Default::default(), |_, _| {}).unwrap();
        let shared = q.shared.clone();
        let served = crate::test_support::within(10, move || {
            let bus = move || zbus::blocking::connection::Builder::address(addr.as_str());
            serve_within(Duration::from_millis(200), bus, &shared, "test.Steam").is_some()
        });
        assert!(!served);
        let (free, stuck) = std::sync::mpsc::channel::<()>();
        let hide = move |_: &Arc<Shared>, _| {
            let _ = stuck.recv();
        };
        let q = Quiet::start_with(570, Tail::default(), Default::default(), hide).unwrap();
        assert!(!crate::test_support::within(10, move || q.stop(Back::All)));
        drop(free);
    }

    /// `quiet.js` itself, in a made-up KWin (`quiet_test.js`).
    #[test]
    fn the_script_follows_the_rules() {
        use std::process::{Command, Stdio};
        let mut node = Command::new("node");
        let node = node.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let Ok(mut node) = node.spawn() else {
            eprintln!("node not available; skipping");
            return;
        };
        let text = serde_json::to_string(&script("lodestar-steam-1-0", "a.b")).unwrap();
        let test = format!("const script = {text};\n{}", include_str!("quiet_test.js"));
        node.stdin.take().unwrap().write_all(test.as_bytes()).unwrap();
        let out = node.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("all fine"));
    }

    #[test]
    fn notes_are_one_line_of_a_sensible_length() {
        assert_eq!(note_line("a window\nleft up\u{1b}[0m"), "a window left up [0m");
        assert_eq!(note_line(&"ü".repeat(900)).chars().count(), 200);
    }

    #[test]
    fn the_script_carries_its_values() {
        let s = script("c", "a.b");
        assert!(s.contains("const scriptName = \"c\";"));
        assert!(s.contains("const feed = \"a.b\";") && s.contains("\"Launching...\"") && s.contains("[\"Steam\","));
        assert!(s.contains("const waitFor = 250;") && s.contains("const deadAfter = 15000;"));
        assert_eq!(s.matches('{').count(), s.matches('}').count());
        assert!(ALIVE_EVERY.as_millis() < DEAD_AFTER_MS.into());
    }
}
