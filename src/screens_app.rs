//! `AppState`'s side of the screen settings (screens.rs): the connected screens, kept up to date
//! from winit's monitors, and which one Lodestar's window is on.

use crate::app::AppState;
use crate::screens::{self, Screen};
use std::time::{Duration, Instant};

/// How often winit's monitor list is looked at (a cheap call; the files are read only when it
/// changed).
const LOOK_EVERY: Duration = Duration::from_secs(2);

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
}

impl ScreensState {
    /// At start: whether the settings work in this session, and (screenshot runs only) a made-up
    /// screen list.
    pub fn new(compositor: crate::launch::winhide_wayland::Compositor, scripted: bool) -> ScreensState {
        let fake = scripted.then(|| std::env::var("LODESTAR_FAKE_SCREENS").ok()).flatten().map(|v| fake_screens(&v));
        ScreensState { available: screens::available(compositor), fake, ..Default::default() }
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
    /// Once per pass (`App::logic`): look at winit's monitors now and then; read the screens'
    /// names again when they changed. Nothing at all off KDE Plasma.
    pub(crate) fn poll_screens(&mut self, frame: &eframe::Frame) {
        let s = &mut self.screens;
        if !s.available || s.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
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
}
