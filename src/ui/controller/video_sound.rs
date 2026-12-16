//! "Game video sound": when the selected game's own video is heard. Only in controller mode
//! with Lodestar in front, nothing open over the screen and no game starting or running; after
//! a long while without a press it goes quiet (the video keeps playing). Desktop mode, a
//! hidden window and quitting draw no video, so its sound fades out by itself.

use super::ControllerUi;
use crate::app::AppState;
use crate::theme::render::VideoSound;

/// No press for this long: the video's sound goes quiet until the next one.
pub(super) const QUIET_AFTER_SECS: f64 = 600.0;

/// What the controller noticed for it: whether Lodestar is in front, and the last press.
#[derive(Debug)]
pub(super) struct Hearing {
    pub focused: bool,
    pub last_input: f64,
}

impl Default for Hearing {
    fn default() -> Self {
        Hearing { focused: true, last_input: 0.0 }
    }
}

impl ControllerUi {
    /// Note this frame's focus and presses (`frame_start`).
    pub(super) fn note_hearing(&mut self, focused: bool, has_input: bool, now: f64) {
        self.hearing.focused = focused;
        if has_input {
            self.hearing.last_input = now;
        }
    }

    /// Whether the selected game's video is heard this frame.
    pub(super) fn video_sound(&self, st: &AppState, now: f64) -> VideoSound {
        let c = &st.config.controller;
        if !c.video_sound || !c.theme_videos || self.running.is_some() {
            return VideoSound::Off;
        }
        let open = self.osk.is_some()
            || st.welcome.open
            || self.viewer.is_some()
            || self.achievements.is_some()
            || !self.menus.is_empty()
            || !self.sys.menus.is_empty()
            || crate::ui::launching::prompt(st).is_some();
        let starting = st.launcher.running().is_some() || crate::ui::launching::running(st).is_some();
        let idle = now - self.hearing.last_input > QUIET_AFTER_SECS;
        if open || starting || idle || !self.hearing.focused { VideoSound::Quiet } else { VideoSound::Heard }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_only_in_front_with_nothing_over_it_and_no_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = ControllerUi::new();
        ui.note_hearing(true, true, 1.0);
        assert_eq!(ui.video_sound(&st, 2.0), VideoSound::Off, "off until turned on");
        st.config.controller.video_sound = true;
        assert_eq!(ui.video_sound(&st, 2.0), VideoSound::Heard);
        // A menu (Settings here) over the screen: quiet, heard again once it closes.
        ui.open_settings(&st, 2.0);
        assert_eq!(ui.video_sound(&st, 2.0), VideoSound::Quiet);
        ui.menus.clear();
        assert_eq!(ui.video_sound(&st, 2.0), VideoSound::Heard);
        st.welcome.open = true;
        assert_eq!(ui.video_sound(&st, 2.0), VideoSound::Quiet, "the welcome step");
        st.welcome.open = false;
        // Lodestar not in front (another window, the screen locked).
        ui.note_hearing(false, false, 3.0);
        assert_eq!(ui.video_sound(&st, 3.0), VideoSound::Quiet);
        ui.note_hearing(true, false, 3.0);
        assert_eq!(ui.video_sound(&st, 3.0), VideoSound::Heard);
        // Ten minutes without a press: quiet until the next.
        assert_eq!(ui.video_sound(&st, 1.0 + QUIET_AFTER_SECS - 1.0), VideoSound::Heard);
        assert_eq!(ui.video_sound(&st, 2.0 + QUIET_AFTER_SECS), VideoSound::Quiet);
        ui.note_hearing(true, true, 2.0 + QUIET_AFTER_SECS);
        assert_eq!(ui.video_sound(&st, 2.0 + QUIET_AFTER_SECS), VideoSound::Heard);
        // A game starting or running: the videos rest, and their sound with them.
        ui.running = Some((1, crate::awake::Since::now(), 2.0));
        assert_eq!(ui.video_sound(&st, 3.0), VideoSound::Off);
        ui.running = None;
        // Theme videos off: no video, nothing to hear.
        st.config.controller.theme_videos = false;
        assert_eq!(ui.video_sound(&st, 3.0), VideoSound::Off);
    }
}
