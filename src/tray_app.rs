//! The app side of the system tray, hiding the window and the single instance:
//! * starts / stops the tray icon (tray.rs) with Settings → General → "Show Lodestar in the
//!   system tray", and keeps what it shows (game, Show / Hide) up to date;
//! * acts on tray clicks: toggle / show / hide the window, stop the game, quit;
//! * hides the window to the tray (winctl.rs) when closing says so (running_app.rs), and tells
//!   the user once where it went;
//! * a second start of the GUI (instance.rs) shows this window instead;
//! * `--tray` (starting at login) starts with the window hidden, and shows it when no tray
//!   turned up within [`TRAY_WAIT`].
//!
//! Everything here runs in `App::logic`, which eframe keeps calling while the window is hidden.

use crate::app::AppState;
use crate::tray::{TrayEvent, TrayHandle, TrayState};
use crate::winctl::Platform;
use crossbeam_channel::{Receiver, Sender};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Per-session state (`AppState::shell`).
pub(crate) struct ShellState {
    /// Events from the tray that runs now: a new channel for each start, so a tray thread that
    /// was turned off and is still winding down can never undo what its successor said.
    events_rx: Receiver<TrayEvent>,
    /// Messages from later starts (`activate [mode]`).
    activate_tx: Sender<String>,
    activate_rx: Receiver<String>,
    /// The window is closing for good: later starts are told so and run themselves once this
    /// process is gone, instead of handing over to a window that is going away.
    closing: Arc<AtomicBool>,
    tray: Option<TrayHandle>,
    /// A tray host shows the icon right now.
    tray_host: bool,
    /// The window is hidden to the tray.
    pub hidden: bool,
    /// The window was brought back by [`AppState::show_window`] and dialog windows may not be
    /// made yet: [`ShellState::windows_may_open`].
    pub(crate) back: Option<Back>,
    /// The tray may be used this session: the GUI, never screenshot runs or tests (they must not
    /// put an icon on the user's desktop).
    allowed: bool,
    platform: Platform,
    /// What the tray was last told.
    sent: Option<TrayState>,
    /// When the window last had the keyboard focus (a tray click hides a window only when it
    /// was in front just now; one behind others or minimised comes to the front instead).
    focused_at: Option<Instant>,
    /// Started with `--tray`: waiting for the tray to hide the window there.
    tray_start: Option<TrayStart>,
}

/// The main window coming back on screen.
#[derive(Debug)]
pub(crate) struct Back {
    pub shown: crate::winctl::Shown,
    /// The pass that first found it on screen.
    pub seen_in_pass: Option<u64>,
}

impl ShellState {
    /// Whether a dialog window may be made in the main window's pass `pass`. Not until a pass
    /// after the one that found the main window on screen: until then eframe may run a pass
    /// outside its event loop (the main window still out of sight as it began), where a window
    /// can't be made and egui panics. Waiting is woken by [`crate::winctl::watch_shown`] and
    /// by this, never by a timer.
    pub(crate) fn windows_may_open(&mut self, ctx: &egui::Context, pass: u64) -> bool {
        let Some(back) = &mut self.back else { return true };
        match back.seen_in_pass {
            Some(seen) if seen < pass => {
                self.back = None;
                true
            }
            Some(_) => false,
            None if back.shown.is() => {
                back.seen_in_pass = Some(pass);
                ctx.request_repaint();
                false
            }
            // Not on screen yet. If the X server never says so within watch_shown's minute (a
            // window manager keeping it on another desktop), dialog windows stay shut until the
            // main window gets the focus, which counts as shown too. Nothing retries on a timer.
            None => false,
        }
    }
}

impl Default for ShellState {
    fn default() -> Self {
        let (activate_tx, activate_rx) = crossbeam_channel::unbounded();
        ShellState {
            events_rx: crossbeam_channel::never(),
            activate_tx,
            activate_rx,
            closing: Arc::new(AtomicBool::new(false)),
            tray: None,
            tray_host: false,
            hidden: false,
            back: None,
            allowed: false,
            platform: Platform::X11,
            sent: None,
            focused_at: None,
            tray_start: None,
        }
    }
}

/// How long after losing the focus the window still counts as in front for a tray click.
const IN_FRONT_GRACE: Duration = Duration::from_millis(1500);

/// `--tray`: how long Lodestar waits for a system tray (at login the tray may come up after
/// Lodestar) before it shows its window instead.
pub(crate) const TRAY_WAIT: Duration = Duration::from_secs(30);

/// What a `lodestar --tray` start tells a Lodestar that runs already: nothing to show.
pub(crate) const TRAY_START_MESSAGE: &str = "start in tray";

/// What a start of the GUI tells a Lodestar that runs already (instance.rs): show the window
/// (in the mode asked for), or for `--tray` (a login start) leave it as it is.
pub(crate) fn instance_message(opts: &crate::app::LaunchOptions) -> &'static str {
    use crate::app::Mode;
    match opts.force_mode {
        _ if opts.in_tray => TRAY_START_MESSAGE,
        Some(Mode::Controller) => "activate controller",
        Some(Mode::Desktop) => "activate desktop",
        None => "activate",
    }
}

/// `--tray` on X11 when the window couldn't be kept out of sight before it mapped: how long
/// after it first maps before it is hidden. The window manager must have taken the window in
/// first, or it would map it again after the hide.
const X11_SETTLE: Duration = Duration::from_millis(250);

/// Starting hidden in the tray (`--tray`), step by step. eframe shows the window at the end of
/// its first frame, so it is hidden right then: on Wayland a minimise sent in that frame
/// reaches the compositor together with the window's first picture; on X11 the window manager
/// takes it in minimised and out of the taskbar (`winctl::start_out_of_sight`), else it is
/// hidden after [`X11_SETTLE`]. Then it waits for the tray, and is shown if none came within
/// [`TRAY_WAIT`]. It is hidden once only, at the start: a window the user brought up meanwhile
/// (a later start, the tray menu, the taskbar where the window stays in it) is never hidden
/// again.
#[derive(Debug)]
struct TrayStart {
    since: Instant,
    frames: u32,
    hidden: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum TrayStep {
    Wait,
    Hide,
    /// The tray is there: done, the window stays hidden.
    InTray,
    Show,
    /// Done: the user has the window in front already.
    Done,
}

impl TrayStart {
    fn new(now: Instant) -> TrayStart {
        TrayStart { since: now, frames: 0, hidden: false }
    }

    /// One frame: `settle` the hide waits for the window manager ([`X11_SETTLE`]), `tray_on`
    /// the tray icon is wanted (and allowed), `tray_up` it shows now, `in_front` the window is
    /// shown and has the focus.
    fn step(&mut self, now: Instant, settle: bool, tray_on: bool, tray_up: bool, in_front: bool) -> TrayStep {
        self.frames += 1;
        let waited = now.duration_since(self.since);
        if !tray_on {
            return TrayStep::Show;
        }
        if !self.hidden {
            if settle && (self.frames < 2 || waited < X11_SETTLE) {
                return TrayStep::Wait;
            }
            self.hidden = true;
            return TrayStep::Hide;
        }
        if tray_up {
            return TrayStep::InTray;
        }
        if waited >= TRAY_WAIT {
            // Opened from the taskbar meanwhile (Wayland without KWin keeps it there) and in
            // front: it stays as it is.
            return if in_front { TrayStep::Done } else { TrayStep::Show };
        }
        TrayStep::Wait
    }
}

pub(crate) const TRAY_HINT: &str = "Lodestar is in the system tray — click its icon to bring it back.";

impl AppState {
    /// At startup (GUI): the tray when allowed and wanted, and answering later starts.
    pub(crate) fn init_shell(&mut self, allowed: bool, instance: Option<crate::instance::Instance>) {
        self.shell.allowed = allowed;
        self.shell.platform = Platform::detect();
        self.apply_tray_setting();
        if let Some(inst) = instance {
            let (tx, ctx, closing) = (self.shell.activate_tx.clone(), self.ctx().clone(), self.shell.closing.clone());
            inst.serve(move |m| {
                if closing.load(Ordering::SeqCst) {
                    log::info!("another start of Lodestar ({m}) while quitting: it runs itself");
                    return false;
                }
                log::info!("another start of Lodestar: {m}");
                let _ = tx.send(m);
                ctx.request_repaint();
                true
            });
        }
    }

    /// `--tray`: start hidden, until the tray is there (see [`TrayStart`]). False when there is
    /// no tray icon to come back from (turned off, screenshot runs): a normal start then.
    pub(crate) fn start_in_tray(&mut self) -> bool {
        if self.shell.tray.is_none() {
            log::info!("started for the tray, but Lodestar's tray icon is off: opening the window");
            return false;
        }
        self.shell.tray_start = Some(TrayStart::new(Instant::now()));
        true
    }

    /// Right after [`Self::start_in_tray`], before the window first shows: kept out of sight
    /// from the start where the session allows it.
    pub(crate) fn start_out_of_sight(&mut self) {
        crate::winctl::start_out_of_sight(self.shell.platform);
    }

    fn poll_tray_start(&mut self) {
        let settle = self.shell.platform == Platform::X11 && !crate::winctl::out_of_sight();
        let (tray_on, tray_up, in_front) = (self.shell.tray.is_some(), self.shell.tray_host, self.in_front());
        let Some(t) = &mut self.shell.tray_start else { return };
        let step = t.step(Instant::now(), settle, tray_on, tray_up, in_front);
        let waited = t.since.elapsed();
        match step {
            TrayStep::Wait | TrayStep::Done => {}
            TrayStep::Hide => self.hide_window(),
            TrayStep::InTray => {
                log::info!("started in the tray");
                if self.shell.hidden {
                    self.tell_where_hidden();
                }
            }
            TrayStep::Show => {
                let why = if tray_on { "there is no tray" } else { "the tray icon was turned off" };
                log::info!("started for the tray, but {why} after {waited:?}: showing the window");
                self.show_window();
            }
        }
        if matches!(step, TrayStep::Wait | TrayStep::Hide) {
            // Also when nothing else happens: the wait ends on time.
            self.ctx().request_repaint_after(Duration::from_millis(250));
        } else {
            self.shell.tray_start = None;
        }
    }

    /// The tray icon on or off per the setting.
    pub(crate) fn apply_tray_setting(&mut self) {
        if !self.shell.allowed {
            return;
        }
        let want = self.config.tray_icon;
        if want && self.shell.tray.is_none() {
            let state = self.tray_state();
            let (tx, rx) = crossbeam_channel::unbounded();
            self.shell.events_rx = rx;
            self.shell.tray = Some(crate::tray::start(self.ctx(), tx, state.clone()));
            self.shell.sent = Some(state);
        } else if !want && self.shell.tray.is_some() {
            self.shell.tray = None;
            self.shell.events_rx = crossbeam_channel::never();
            self.shell.sent = None;
            self.set_tray_host(false);
        }
    }

    /// Lodestar's icon is in the tray (so hiding there can be undone).
    pub(crate) fn tray_shown(&self) -> bool {
        self.shell.tray.is_some() && self.shell.tray_host
    }

    /// Hiding takes the window out of the taskbar here (else it only minimises).
    pub(crate) fn can_hide_from_taskbar(&self) -> bool {
        self.shell.platform.hides_from_taskbar()
    }

    fn set_tray_host(&mut self, up: bool) {
        self.shell.tray_host = up;
        // The tray went away while the window was hidden there: never leave it unreachable.
        // (While a `--tray` start waits for the tray, the wait decides.)
        if !up && self.shell.hidden && self.shell.tray_start.is_none() {
            self.show_window();
        }
    }

    fn tray_state(&self) -> TrayState {
        TrayState {
            shown: !self.shell.hidden,
            game: self.running_game().map(|id| self.game_name(id)),
            paused: self.running_game().is_some_and(|id| self.launcher.is_paused(id)),
            copying: self.copying_line(),
            can_stop: !self.no_launch,
            icon: crate::icon::generation(),
        }
    }

    /// Per frame: tray clicks, later starts, and the tray's state.
    pub(crate) fn poll_shell(&mut self) {
        while let Ok(ev) = self.shell.events_rx.try_recv() {
            self.on_tray_event(ev);
        }
        // Before the `--tray` start's step: a window asked for is never hidden.
        while let Ok(m) = self.shell.activate_rx.try_recv() {
            if m == TRAY_START_MESSAGE {
                continue;
            }
            self.show_window();
            if let Some(mode) = crate::instance::requested_mode(&m) {
                self.switch_mode(mode);
            }
        }
        self.poll_tray_start();
        if let Some(t) = &self.shell.tray {
            let s = self.tray_state();
            if self.shell.sent.as_ref() != Some(&s) {
                t.set_state(s.clone());
                self.shell.sent = Some(s);
            }
        }
    }

    pub(crate) fn on_tray_event(&mut self, ev: TrayEvent) {
        match ev {
            TrayEvent::Toggle if !self.in_front() => self.show_window(),
            TrayEvent::Toggle | TrayEvent::Hide => self.hide_to_tray(),
            TrayEvent::Show => self.show_window(),
            TrayEvent::StopGame => {
                if let Some(id) = self.running_game() {
                    crate::ui::launching::stop(self, id);
                }
            }
            TrayEvent::Quit => self.quit(),
            TrayEvent::Host(up) => self.set_tray_host(up),
        }
    }

    /// Hide the window to the tray (out of the taskbar where the desktop allows it, else
    /// minimised). The first time ever, says where it went.
    pub(crate) fn hide_to_tray(&mut self) {
        if self.shell.hidden {
            return;
        }
        self.hide_window();
        self.tell_where_hidden();
    }

    fn hide_window(&mut self) {
        log::info!("window hidden to the tray");
        crate::winctl::hide(self.ctx(), self.shell.platform);
        self.shell.hidden = true;
        // Don't pop back up when the game ends.
        self.running.minimised_for_close = true;
    }

    /// The first time the window is hidden to the tray ever: where it went.
    fn tell_where_hidden(&mut self) {
        if !self.config.tray_hint_shown {
            self.config.tray_hint_shown = true;
            self.save_config();
            self.notify_long(TRAY_HINT);
            if self.shell.allowed {
                desktop_notice(TRAY_HINT);
            }
        }
    }

    /// Show the window (from the tray, a later start) and bring it to the front. A `--tray`
    /// start that still waits for the tray ends here: the window stays shown.
    pub(crate) fn show_window(&mut self) {
        crate::winctl::show(self.ctx(), self.shell.platform);
        self.shell.hidden = false;
        let shown = match self.shell.allowed {
            true => crate::winctl::watch_shown(self.ctx(), self.shell.platform),
            false => crate::winctl::Shown::now(),
        };
        self.shell.back = Some(Back { shown, seen_in_pass: None });
        self.shell.tray_start = None;
    }

    /// The window closes for good (quit, or a close that wasn't turned into hiding).
    pub(crate) fn on_closing(&mut self) {
        self.shell.closing.store(true, Ordering::SeqCst);
    }

    /// The window got the focus: whatever hid it, it is shown now.
    pub(crate) fn on_shown(&mut self) {
        self.shell.hidden = false;
        if let Some(back) = &self.shell.back {
            back.shown.set();
        }
    }

    /// Per frame: the window has the keyboard focus.
    pub(crate) fn note_focus(&mut self, focused: bool) {
        if focused {
            self.shell.focused_at = Some(Instant::now());
        }
    }

    /// The window is shown and was in front just now (clicking the tray may have taken the
    /// focus a moment ago). A minimised window, or one behind others, is not.
    fn in_front(&self) -> bool {
        !self.shell.hidden && self.shell.focused_at.is_some_and(|t| t.elapsed() < IN_FRONT_GRACE)
    }

    #[cfg(test)]
    pub(crate) fn fake_tray(&mut self, host: bool) {
        self.shell.tray = Some(crate::tray::TrayHandle::detached());
        self.shell.tray_host = host;
    }
}

/// A desktop notification (the window it would show in is hidden), best effort.
fn desktop_notice(text: &str) {
    let Some(ns) = crate::launch::find_in_path("notify-send") else { return };
    let child = std::process::Command::new(ns)
        .args(["--app-name=Lodestar", "--icon=lodestar", "--expire-time=6000", "Lodestar", text])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut c) = child {
        let _ = std::thread::Builder::new().name("notify-send".into()).spawn(move || c.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WhenClosing;
    use crate::model::{Art, LaunchSpec};

    fn sleeper(st: &mut AppState) -> crate::model::GameId {
        st.add_manual_game(
            "Sleeper",
            LaunchSpec::Command { program: "sleep".into(), args: vec!["3".into()], cwd: None, env: vec![] },
            Art::default(),
        );
        st.library.games.iter().find(|g| g.name == "Sleeper").unwrap().id
    }

    #[test]
    fn closing_hides_to_the_tray_and_the_tray_brings_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(true);
        let id = sleeper(&mut st);
        st.launch(id);
        assert!(st.on_close_request(false), "close not cancelled");
        assert!(st.shell.hidden && st.running.minimised_for_close);
        assert!(st.config.tray_hint_shown);
        assert!(st.toasts.iter().any(|t| t.text == TRAY_HINT));
        assert_eq!(
            st.tray_state(),
            TrayState {
                shown: false,
                game: Some("Sleeper".into()),
                paused: false,
                copying: None,
                can_stop: true,
                icon: crate::icon::generation()
            }
        );
        // The hint only once.
        st.toasts.clear();
        st.on_tray_event(TrayEvent::Show);
        assert!(!st.shell.hidden);
        // Shown but never in front (minimised, behind other windows): a click brings it forward.
        st.on_tray_event(TrayEvent::Toggle);
        assert!(!st.shell.hidden);
        // In front: a click hides it.
        st.on_focus(true);
        st.on_tray_event(TrayEvent::Toggle);
        assert!(st.shell.hidden && st.toasts.is_empty());
        st.on_tray_event(TrayEvent::Toggle);
        assert!(!st.shell.hidden);
        // The tray going away while hidden shows the window.
        st.on_tray_event(TrayEvent::Hide);
        st.on_tray_event(TrayEvent::Host(false));
        assert!(!st.shell.hidden && !st.tray_shown());
        // No tray: closing minimises (the automatic setting falls back).
        assert!(st.on_close_request(false));
        assert!(!st.shell.hidden && st.running.minimised_for_close);
        // Stop from the tray stops the game; Quit quits.
        st.on_tray_event(TrayEvent::StopGame);
        assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "not stopped");
        st.on_tray_event(TrayEvent::Quit);
        assert!(st.quitting());
    }

    #[test]
    fn always_to_the_tray_also_without_a_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.when_closing = Some(WhenClosing::TrayAlways);
        // No tray: nothing to hide to, so closing quits.
        assert!(!st.on_close_request(false));
        st.fake_tray(true);
        assert!(st.on_close_request(false));
        assert!(st.shell.hidden);
        st.quit();
        assert!(!st.on_close_request(false), "Quit always quits");
    }

    #[test]
    fn a_click_hides_only_a_window_that_was_in_front() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(true);
        st.on_focus(true);
        // Clicking the tray icon may take the focus away a moment before the click arrives.
        st.on_focus(false);
        st.on_tray_event(TrayEvent::Toggle);
        assert!(st.shell.hidden, "in front a moment ago: hidden");
        st.on_tray_event(TrayEvent::Toggle);
        assert!(!st.shell.hidden);
        // Long out of focus (behind other windows, minimised while a game runs): shown instead.
        st.shell.focused_at = Some(Instant::now() - Duration::from_secs(10));
        st.on_tray_event(TrayEvent::Toggle);
        assert!(!st.shell.hidden);
        // Hide in the menu always hides.
        st.on_tray_event(TrayEvent::Hide);
        assert!(st.shell.hidden);
    }

    #[test]
    fn starting_in_the_tray_hides_at_once_then_waits_for_it() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        // Wayland: hidden in the frame that first shows the window; the tray comes a little later.
        let mut t = TrayStart::new(t0);
        assert_eq!(t.step(t0, false, true, false, false), TrayStep::Hide);
        assert_eq!(t.step(at(1), false, true, false, false), TrayStep::Wait);
        assert_eq!(t.step(at(4), false, true, true, false), TrayStep::InTray);
        // X11 without the window kept out of sight: once the window manager has taken it in.
        let mut t = TrayStart::new(t0);
        assert_eq!(t.step(t0, true, true, true, false), TrayStep::Wait, "eframe maps it at the end of this frame");
        assert_eq!(t.step(t0, true, true, true, false), TrayStep::Wait, "too soon for the window manager");
        assert_eq!(t.step(t0 + X11_SETTLE, true, true, true, false), TrayStep::Hide);
        assert_eq!(t.step(t0 + X11_SETTLE, true, true, true, false), TrayStep::InTray);
        // No tray in time: the window is shown, never left out of reach.
        let mut t = TrayStart::new(t0);
        t.step(t0, false, true, false, false);
        assert_eq!(t.step(at(29), false, true, false, false), TrayStep::Wait);
        assert_eq!(t.step(t0 + TRAY_WAIT, false, true, false, false), TrayStep::Show);
        // ... unless the user opened it from the taskbar meanwhile and has it in front.
        let mut t = TrayStart::new(t0);
        t.step(t0, false, true, false, false);
        assert_eq!(t.step(t0 + TRAY_WAIT, false, true, false, true), TrayStep::Done);
        // The tray icon off (or turned off while waiting): a normal start.
        let mut t = TrayStart::new(t0);
        assert_eq!(t.step(t0, true, false, false, false), TrayStep::Show);
        let mut t = TrayStart::new(t0);
        t.step(t0, false, true, false, false);
        assert_eq!(t.step(at(1), false, false, false, false), TrayStep::Show);
    }

    #[test]
    fn a_tray_start_hides_the_window_only_once() {
        let t0 = Instant::now();
        for settle in [false, true] {
            let mut t = TrayStart::new(t0);
            let mut hides = 0;
            // Whatever the tray and the focus do while waiting (Wayland can't say whether the
            // user opened the window from the taskbar), the window is hidden once, at the start.
            for ms in (0..TRAY_WAIT.as_millis() as u64).step_by(100) {
                let (up, focused) = ((ms / 700) % 2 == 1, (ms / 300) % 2 == 1);
                match t.step(t0 + Duration::from_millis(ms), settle, true, up, focused) {
                    TrayStep::Hide => hides += 1,
                    TrayStep::Wait => {}
                    _ => t = TrayStart { hidden: true, ..TrayStart::new(t0) },
                }
            }
            assert_eq!(hides, 1, "settle {settle}");
        }
    }

    /// A `--tray` start in an AppState with a fake tray, past the X11 settling time (tests run
    /// as X11 and never keep a window out of sight: hidden on the second frame).
    fn tray_start(st: &mut AppState) {
        assert!(st.start_in_tray());
        st.shell.tray_start.as_mut().unwrap().since = Instant::now() - X11_SETTLE;
    }

    #[test]
    fn a_tray_start_hides_the_window_until_the_tray_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(false);
        tray_start(&mut st);
        st.poll_shell();
        st.poll_shell();
        assert!(st.shell.hidden && st.shell.tray_start.is_some(), "hidden, waiting");
        // The tray thread says there's no tray yet: the wait goes on.
        st.on_tray_event(TrayEvent::Host(false));
        st.poll_shell();
        assert!(st.shell.hidden && st.shell.tray_start.is_some());
        assert!(st.toasts.is_empty(), "no tray to point at yet");
        st.on_tray_event(TrayEvent::Host(true));
        st.poll_shell();
        assert!(st.shell.hidden && st.shell.tray_start.is_none());
        assert!(st.toasts.iter().any(|t| t.text == TRAY_HINT), "where it went, once the tray is there");
        // A later `--tray` start leaves it where it is; a plain one shows it.
        st.shell.activate_tx.send(TRAY_START_MESSAGE.into()).unwrap();
        st.poll_shell();
        assert!(st.shell.hidden);
        st.shell.activate_tx.send("activate".into()).unwrap();
        st.poll_shell();
        assert!(!st.shell.hidden);
        // Without a tray icon (turned off, screenshot runs) the start is a normal one.
        let mut st = AppState::for_test(dir.path());
        assert!(!st.start_in_tray());
        st.poll_shell();
        assert!(!st.shell.hidden && st.shell.tray_start.is_none());
    }

    #[test]
    fn a_window_brought_up_during_a_tray_start_stays_up() {
        let dir = tempfile::tempdir().unwrap();
        // Another start of Lodestar before the window was even hidden, or while it waits.
        for polls_first in [0, 2] {
            let mut st = AppState::for_test(dir.path());
            st.fake_tray(false);
            tray_start(&mut st);
            for _ in 0..polls_first {
                st.poll_shell();
            }
            st.shell.activate_tx.send("activate".into()).unwrap();
            st.poll_shell();
            assert!(!st.shell.hidden && st.shell.tray_start.is_none(), "after {polls_first} frames");
            st.on_tray_event(TrayEvent::Host(true));
            st.poll_shell();
            assert!(!st.shell.hidden, "the tray coming later doesn't hide it");
        }
        // Show in the tray menu while waiting.
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(false);
        tray_start(&mut st);
        st.poll_shell();
        st.on_tray_event(TrayEvent::Show);
        st.on_tray_event(TrayEvent::Host(true));
        st.poll_shell();
        assert!(!st.shell.hidden && st.shell.tray_start.is_none());
        // No tray in time: shown.
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(false);
        tray_start(&mut st);
        st.poll_shell();
        st.poll_shell();
        assert!(st.shell.hidden);
        st.shell.tray_start.as_mut().unwrap().since = Instant::now() - TRAY_WAIT;
        st.poll_shell();
        assert!(!st.shell.hidden && st.shell.tray_start.is_none());
    }

    #[test]
    fn a_later_start_shows_the_window_unless_it_is_a_tray_start() {
        use crate::app::{LaunchOptions, Mode};
        let dir = tempfile::tempdir().unwrap();
        let tray = LaunchOptions { in_tray: true, ..Default::default() };
        let tray_controller = LaunchOptions { force_mode: Some(Mode::Controller), ..tray.clone() };
        for opts in [tray, tray_controller] {
            let mut st = AppState::for_test(dir.path());
            st.fake_tray(true);
            st.hide_to_tray();
            st.shell.activate_tx.send(instance_message(&opts).into()).unwrap();
            st.poll_shell();
            assert!(st.shell.hidden, "{opts:?} leaves the running Lodestar hidden");
        }
        for (mode, asks) in
            [(None, None), (Some(Mode::Desktop), Some(Mode::Desktop)), (Some(Mode::Controller), Some(Mode::Controller))]
        {
            let opts = LaunchOptions { force_mode: mode, ..Default::default() };
            let message = instance_message(&opts);
            assert_eq!(crate::instance::requested_mode(message), asks);
            let mut st = AppState::for_test(dir.path());
            st.fake_tray(true);
            st.hide_to_tray();
            st.shell.activate_tx.send(message.into()).unwrap();
            st.poll_shell();
            assert!(!st.shell.hidden, "{opts:?} shows it");
        }
    }

    #[test]
    fn a_later_start_shows_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.fake_tray(true);
        st.hide_to_tray();
        st.shell.activate_tx.send("activate controller".into()).unwrap();
        st.poll_shell();
        assert!(!st.shell.hidden);
    }
}
