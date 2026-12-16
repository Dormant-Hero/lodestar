//! `AppState`'s side of the screen settings (screens.rs): the connected screens, kept up to date
//! from winit's monitors, which one Lodestar's window is on, and putting the window on the chosen
//! screen at start and after a mode change.

use crate::app::{AppState, Mode};
use crate::screens::{self, Placement, Screen};
use std::time::{Duration, Instant};

/// How often winit's monitor list is looked at (a cheap call; the files are read only when it
/// changed).
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// How long "Identify screens" shows the numbers.
pub const IDENTIFY_FOR: Duration = Duration::from_secs(4);

/// "Identify screens": each screen's number shown big on it, for a few seconds.
#[derive(Clone, Debug)]
pub struct Identify {
    pub since: Instant,
    pub screens: Vec<Screen>,
}

impl Identify {
    /// Time left at `now` (None: over, the windows close).
    pub fn left(&self, now: Instant) -> Option<Duration> {
        IDENTIFY_FOR.checked_sub(now.saturating_duration_since(self.since)).filter(|d| !d.is_zero())
    }
}

#[derive(Default)]
pub struct ScreensState {
    /// KDE Plasma: the settings work here (else they are greyed out and nothing runs).
    pub available: bool,
    /// The connected screens, in KDE's number order.
    pub list: Vec<Screen>,
    /// The screen Lodestar's main window is on (connector name), when winit knows.
    pub here: Option<String>,
    /// winit's monitors as last seen (the files are read again when they change).
    seen: Vec<screens::list::Live>,
    looked: Option<Instant>,
    /// `LODESTAR_FAKE_SCREENS` (screenshot runs): this list instead of the real one.
    fake: Option<Vec<Screen>>,
    /// The main window is to be put on its screen at this time (start, a mode change).
    place_at: Option<Instant>,
    /// "Identify screens" is showing (ui/screen_windows.rs draws it).
    pub identify: Option<Identify>,
}

impl ScreensState {
    /// At start: whether the settings work in this session, and (screenshot runs only) a made-up
    /// screen list.
    pub fn new(compositor: crate::launch::winhide_wayland::Compositor, scripted: bool) -> ScreensState {
        let fake = scripted.then(|| std::env::var("LODESTAR_FAKE_SCREENS").ok()).flatten().map(|v| fake_screens(&v));
        ScreensState {
            available: screens::available(compositor),
            fake,
            place_at: Some(Instant::now()),
            ..Default::default()
        }
    }

    /// Put the main window on its screen in `after` (a mode change: once the compositor has
    /// applied it).
    pub fn place_after(&mut self, after: Duration) {
        self.place_at = Some(Instant::now() + after);
        // Where the window is now, read again first.
        self.looked = None;
    }
}

/// `DP-2:ASUS XG27AQDMG:2560x1440,HDMI-A-1:LG TV:3840x2160` → screens numbered in that order.
fn fake_screens(spec: &str) -> Vec<Screen> {
    spec.split(',')
        .filter(|s| !s.trim().is_empty())
        .enumerate()
        .map(|(i, s)| {
            let mut parts = s.splitn(3, ':');
            let output = parts.next().unwrap_or_default().trim().to_string();
            let model = parts.next().unwrap_or_default().trim().to_string();
            let size = parts.next().and_then(|r| {
                let (w, h) = r.trim().split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            });
            Screen { id: Some(format!("FAKE {i}")), output, model, number: i as u32 + 1, size, ..Default::default() }
        })
        .collect()
}

impl AppState {
    /// Once per pass (`App::logic`): look at winit's monitors now and then (the screens' names
    /// are read again when they changed), and put the main window on its screen when that is
    /// due. Nothing at all off KDE Plasma.
    pub(crate) fn poll_screens(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.screens.available {
            self.screens.place_at = None;
            return;
        }
        self.look_at_screens(frame);
        if let Some(t) = self.screens.place_at {
            let now = Instant::now();
            if now < t {
                ctx.request_repaint_after(t - now);
            } else if self.screens.looked.is_some() {
                self.screens.place_at = None;
                self.place_main_window(ctx);
            }
        }
    }

    /// The main window goes on its chosen screen (nothing when it is Automatic or not connected).
    fn place_main_window(&mut self, ctx: &egui::Context) {
        let controller = self.mode == Mode::Controller;
        let s = &self.screens;
        let p =
            screens::placement(&self.config.screens, controller, self.wants_fullscreen(), &s.list, s.here.as_deref());
        log::info!("screens: the main window {p:?}");
        match p {
            Placement::Stay => {}
            Placement::Fullscreen(i) => ctx.send_viewport_cmd(egui::ViewportCommand::SetMonitor(i)),
            Placement::Send(output) => {
                screens::kwin::run_soon("place", screens::kwin::place_script(std::process::id(), &output));
            }
        }
    }

    /// "Identify screens": every connected screen winit can open a window on shows its number.
    pub(crate) fn identify_screens(&mut self) {
        let s = &mut self.screens;
        if s.available {
            let screens: Vec<Screen> = s.list.iter().filter(|x| x.index.is_some()).cloned().collect();
            s.identify = Some(Identify { since: Instant::now(), screens });
        }
    }

    /// Controller mode going fullscreen: on its chosen screen when there is one.
    pub(crate) fn controller_fullscreen(&self) -> egui::ViewportCommand {
        let s = &self.screens;
        match screens::placement(&self.config.screens, true, true, &s.list, None) {
            Placement::Fullscreen(i) if s.available => egui::ViewportCommand::SetMonitor(i),
            _ => egui::ViewportCommand::Fullscreen(true),
        }
    }

    fn look_at_screens(&mut self, frame: &eframe::Frame) {
        let s = &mut self.screens;
        if s.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            return;
        }
        s.looked = Some(Instant::now());
        let Some(window) = frame.winit_window() else { return };
        let live: Vec<screens::list::Live> = window
            .available_monitors()
            .enumerate()
            .map(|(index, m)| screens::list::Live {
                index,
                name: m.name(),
                size: (m.size().width, m.size().height),
                position: (m.position().x, m.position().y),
            })
            .collect();
        s.here = window.current_monitor().and_then(|m| m.name());
        if let Some(fake) = &s.fake {
            s.list = fake.clone();
            return;
        }
        if live != s.seen || s.list.is_empty() {
            let r = crate::game_options::caps::ProbeRoots::real();
            s.list = screens::list::screens(&r, &live);
            s.seen = live;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_up_screens_for_screenshot_runs() {
        let s = fake_screens("DP-2:ASUS XG27AQDMG:2560x1440, HDMI-A-1:LG TV:3840x2160,");
        let labels: Vec<String> = s.iter().map(Screen::label).collect();
        assert_eq!(labels, ["1 · ASUS XG27AQDMG (DP-2), 2560×1440", "2 · LG TV (HDMI-A-1), 3840×2160"]);
        assert_eq!(fake_screens("DP-1")[0].label(), "1 · DP-1");
    }

    #[test]
    fn identify_closes_after_a_few_seconds() {
        let t = Instant::now();
        let id = Identify { since: t, screens: vec![] };
        assert_eq!(id.left(t), Some(IDENTIFY_FOR));
        assert_eq!(id.left(t + Duration::from_secs(3)), Some(Duration::from_secs(1)));
        assert_eq!(id.left(t + IDENTIFY_FOR), None);
        assert_eq!(id.left(t + Duration::from_secs(60)), None);
    }
}
