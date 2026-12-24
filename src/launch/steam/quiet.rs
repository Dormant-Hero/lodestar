//! Keeps Steam's harmless windows (`super::windows`) out of sight while Steam starts a game, from
//! the moment they open.
//!
//! * A thread follows Steam's logs from the launch on (inotify: read as Steam writes them) and
//!   says which windows are harmless now ([`Harmless`]).
//! * The X display's own list of windows is followed (`super::x11`).
//!
//! Launcher hygiene starts and stops it, brings back what it hid when the launch ends before the
//! game ran, and minimises on its own times too, for when that doesn't work.

use super::logs::{self, Tail};
use super::windows::Harmless;
use crate::launch::SteamStep;
use parking_lot::Mutex;
use std::io::Write as _;
use std::os::fd::{AsRawFd as _, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Steam's main window may open for the shaders when Steam is already past them (few to do).
const SHADERS_LINGER: Duration = Duration::from_secs(2);

/// The logs are looked at this often at least.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

/// What the threads share.
pub struct Shared {
    state: Mutex<State>,
    /// Wakes the thread that reads the logs, and the one that follows the X display.
    logs: UnixStream,
    windows: UnixStream,
    /// The player opened Steam.
    opened: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    now: Harmless,
    started: bool,
    stop: bool,
    works: bool,
    /// The windows minimised and not back up: their X11 ids.
    hid: Vec<String>,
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

    /// The player opened Steam.
    pub(super) fn opened(&self) {
        self.opened.store(true, Ordering::Relaxed);
    }

    /// Something changed: everyone waiting looks again.
    fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock());
        let _ = (&self.windows).write(&[1]);
    }
}

/// Empty a non-blocking wake-up pipe.
pub(super) fn drain(fd: RawFd) {
    let mut buf = [0u8; 4096];
    // SAFETY: reads into a buffer of that size from a non-blocking descriptor.
    while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

/// One launch's watch over Steam's windows; dropping it stops it.
pub struct Quiet {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Quiet {
    /// Watch while Steam starts `appid`, its logs read on from `tail`; `opened` is set when the
    /// player opens Steam themself. None in unit tests (they
    /// never reach for the user's desktop), and without Steam's logs: a question of Steam's
    /// couldn't be told.
    pub fn start(appid: u32, tail: Tail, opened: Arc<AtomicBool>) -> Option<Quiet> {
        if cfg!(test) || tail.dirs().is_empty() {
            return None;
        }
        Quiet::start_with(appid, tail, opened, |shared, wake| {
            // x11rb can panic on a malformed $DISPLAY.
            let watched =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::x11::watch(None, shared, wake)));
            shared.works(false);
            if let Ok(Err(e)) = watched {
                log::info!("not following Steam's windows: {e:#}");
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
        let state = State { now: Harmless::now(None, false), ..Default::default() };
        let shared = Arc::new(Shared { state: Mutex::new(state), logs, windows: wins, opened });
        let mut q = Quiet { shared: shared.clone(), threads: vec![] };
        let s = shared.clone();
        let t = std::thread::Builder::new().name("steam-logs".into());
        q.threads.push(t.spawn(move || follow(&s, appid, tail, logs_wake.as_raw_fd()))?);
        let t = std::thread::Builder::new().name("steam-windows".into());
        q.threads.push(t.spawn(move || hide(&shared, wins_wake.as_raw_fd()))?);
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

    /// Stop; `back`: the windows it minimised come back, behind the window in front.
    pub fn stop(mut self, back: bool) {
        self.end();
        let s = self.shared.state.lock();
        if !back || s.hid.is_empty() {
            return;
        }
        log::info!("{} window(s) of Steam's back up", s.hid.len());
        let ids: Vec<u32> = s.hid.iter().filter_map(|w| w.parse().ok()).collect();
        let r = std::panic::catch_unwind(|| crate::launch::winhide::restore(None, &ids));
        if let Ok(Err(e)) = r {
            log::info!("bringing Steam's windows back: {e:#}");
        }
    }

    fn end(&mut self) {
        self.shared.change(|s| s.stop = true);
        let _ = (&self.shared.logs).write(&[1]);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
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

/// Read Steam's logs as it writes them, and say what is harmless whenever that changes.
fn follow(shared: &Shared, appid: u32, mut tail: Tail, wake: RawFd) {
    let notify = LogNotices::new(&tail);
    let mut said = logs::Launch::default();
    let mut shaders_at: Option<Instant> = None;
    loop {
        for s in tail.read(appid) {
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
        if now.main {
            shaders_at = Some(Instant::now());
        } else if !started && !now.asks && shaders_at.is_some_and(|t| t.elapsed() < SHADERS_LINGER) {
            now.main = true;
        }
        if now != was {
            shared.change(|s| s.now = now);
        }
        let linger = shaders_at.filter(|_| now.main && !matches!(said.step, Some(SteamStep::Shaders(_))));
        let next = linger.map(|t| (t + SHADERS_LINGER).saturating_duration_since(Instant::now()));
        notify.wait(wake, next.unwrap_or(LOOK_AGAIN));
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
        append(&logs.join("console_log.txt"), &task("changed task to ProcessingShaderCache with \"\""));
        wait_for("the shaders", || is(shaders));
        append(&logs.join("console_log.txt"), &task("changed task to CreatingProcess with \"\""));
        std::thread::sleep(Duration::from_millis(100));
        assert!(is(shaders), "for a moment longer");
        wait_for("past the shaders", || is(cold));
        append(&logs.join("console_log.txt"), &task("waiting for user response to ShowEula \"\""));
        wait_for("the question", || shared.harmless().is_some_and(|h| h.asks));
        append(&logs.join("console_log.txt"), &task("continues with user response \"0\""));
        q.started();
        wait_for("the game", || shared.harmless() == Some(Harmless::now(None, true)));
        drop(q);
        assert!(shared.harmless().is_none(), "stopped");
    }
}
