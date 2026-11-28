//! The app side of starting at login (autostart.rs): what Settings shows, turning it on and
//! off from either mode, and pointing the entry at this Lodestar when it starts from somewhere
//! else.

use crate::app::AppState;
use crate::autostart::{self, OpenIn, State};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Under the switch when the entry is in a test home.
pub(crate) const TEST_HOME_NOTE: &str =
    "Test home in use (LODESTAR_HOME): your desktop won't start Lodestar from here.";

/// Under "Open in: Hidden in the tray" when Lodestar's own tray icon is off.
pub(crate) const TRAY_ICON_OFF_NOTE: &str = "Lodestar's tray icon is turned off, so at login its window opens instead.";
/// ... and when the icon is on but no tray shows it now.
pub(crate) const NO_TRAY_NOTE: &str =
    "There is no system tray right now. If there is none shortly after you log in, Lodestar shows its window instead.";

/// How long Settings trusts the last read of the entry before reading the file again.
const REREAD: Duration = Duration::from_secs(1);

/// Per-session state (`AppState::autostart`).
pub struct AutostartState {
    /// The autostart folder (`autostart::dir()`; a temporary one in tests).
    dir: PathBuf,
    /// That folder is in a test home (`LODESTAR_HOME`): no desktop starts Lodestar from it.
    pub(crate) test_home: bool,
    /// The entry as last read, and when: Settings asks on every frame it draws.
    last: RefCell<Option<(Instant, State)>>,
}

impl AutostartState {
    pub fn new(dir: PathBuf, test_home: bool) -> AutostartState {
        AutostartState { dir, test_home, last: RefCell::new(None) }
    }
}

impl AppState {
    /// Whether Lodestar starts at login, and how it opens then, as the file says now.
    pub(crate) fn autostart(&self) -> State {
        let mut last = self.autostart.last.borrow_mut();
        match &*last {
            Some((at, state)) if at.elapsed() < REREAD => state.clone(),
            _ => {
                let state = autostart::read(&self.autostart.dir);
                *last = Some((Instant::now(), state.clone()));
                state
            }
        }
    }

    /// What Settings says under the switch: why the desktop won't start Lodestar as the switch
    /// reads, if it won't.
    pub(crate) fn autostart_notes(&self) -> Vec<&'static str> {
        let mut notes = vec![];
        if self.autostart.test_home {
            notes.push(TEST_HOME_NOTE);
        }
        notes
    }

    /// Under "Open in" when it says hidden in the tray but that can't happen now.
    pub(crate) fn autostart_tray_note(&self, open_in: OpenIn) -> Option<&'static str> {
        if open_in != OpenIn::Tray || self.tray_shown() {
            None
        } else if !self.config.tray_icon {
            Some(TRAY_ICON_OFF_NOTE)
        } else {
            Some(NO_TRAY_NOTE)
        }
    }

    /// How Lodestar opens at login when it's turned on: as it starts now.
    pub(crate) fn autostart_default(&self) -> OpenIn {
        match self.config.start_mode {
            crate::config::StartMode::Desktop => OpenIn::Desktop,
            crate::config::StartMode::Controller => OpenIn::Controller,
        }
    }

    /// Start at login opened as `open_in`, or not (`None`). `replace`: someone else's
    /// `lodestar.desktop` may be replaced. A failure is a toast.
    pub(crate) fn set_autostart(&mut self, open_in: Option<OpenIn>, replace: bool) {
        let dir = self.autostart.dir.clone();
        let done = match open_in {
            Some(o) => match autostart::program() {
                Some(program) => autostart::turn_on(&dir, &program, o, replace),
                None => {
                    self.notify_error("Couldn't find Lodestar's own program to start at login.");
                    return;
                }
            },
            None => autostart::turn_off(&dir),
        };
        *self.autostart.last.borrow_mut() = None;
        match done {
            Ok(()) => log::info!("start at login: {}", open_in.map_or("off", OpenIn::label)),
            Err(e) => self.notify_error(format!("Couldn't change starting at login: {e}.")),
        }
    }

    /// At startup: Lodestar's entry, turned on, starts this Lodestar (the AppImage instead of
    /// a build, a build that moved). Never from a screenshot run: a test binary would take over
    /// the user's login.
    pub(crate) fn refresh_autostart(&mut self, opts: &crate::app::LaunchOptions) {
        if opts.screenshot.is_some() {
            return;
        }
        let Some(program) = autostart::program() else { return };
        match autostart::refresh(&self.autostart.dir, &program) {
            Ok(true) => log::info!("start at login now starts {}", program.display()),
            Ok(false) => {}
            Err(e) => log::warn!("couldn't point the start-at-login entry at {}: {e}", program.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_see_the_file_and_change_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let folder = dir.path().join("autostart");
        assert_eq!(st.autostart(), State::Off);
        st.set_autostart(Some(OpenIn::Controller), false);
        assert_eq!(st.autostart(), State::On(OpenIn::Controller));
        assert!(folder.join(autostart::FILE).is_file());
        // Removed by hand while Settings is open: off once the last read is a moment old.
        std::fs::remove_file(folder.join(autostart::FILE)).unwrap();
        *st.autostart.last.borrow_mut() = Some((Instant::now() - REREAD, State::On(OpenIn::Controller)));
        assert_eq!(st.autostart(), State::Off);
        // Someone else's file: kept, and said so.
        std::fs::write(folder.join(autostart::FILE), "[Desktop Entry]\nExec=other\n").unwrap();
        st.set_autostart(Some(OpenIn::Desktop), false);
        assert_eq!(st.autostart(), State::Foreign);
        assert!(st.toasts.iter().any(|t| t.text.contains("didn't make")), "told");
        st.set_autostart(Some(OpenIn::Desktop), true);
        assert_eq!(st.autostart(), State::On(OpenIn::Desktop));
        st.set_autostart(None, false);
        assert_eq!(st.autostart(), State::Off);
        assert_eq!(st.autostart_default(), OpenIn::Desktop);
    }

    #[test]
    fn a_folder_that_cant_be_written_is_one_plain_sentence() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: plain libc call.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anyway
        }
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let folder = dir.path().join("autostart");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        st.set_autostart(Some(OpenIn::Desktop), false);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let want = format!("Couldn't change starting at login: no permission to write to {}.", folder.display());
        assert!(
            st.toasts.iter().any(|t| t.text == want),
            "{:?}",
            st.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_test_home_says_the_desktop_wont_start_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        assert!(st.autostart_notes().is_empty());
        st.autostart.test_home = true;
        assert_eq!(st.autostart_notes(), [TEST_HOME_NOTE]);
        // The switch still works there (screenshot runs and tests rely on it).
        st.set_autostart(Some(OpenIn::Desktop), false);
        assert_eq!(st.autostart(), State::On(OpenIn::Desktop));
    }

    #[test]
    fn hidden_in_the_tray_says_why_it_cant_happen_now() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        assert_eq!(st.autostart_tray_note(OpenIn::Desktop), None);
        assert_eq!(st.autostart_tray_note(OpenIn::Tray), Some(NO_TRAY_NOTE), "no tray shows the icon");
        // The tray is there, but Lodestar's icon is turned off: that's the reason, not the tray.
        st.config.tray_icon = false;
        assert_eq!(st.autostart_tray_note(OpenIn::Tray), Some(TRAY_ICON_OFF_NOTE));
        st.config.tray_icon = true;
        st.fake_tray(true);
        assert_eq!(st.autostart_tray_note(OpenIn::Tray), None);
    }

    #[test]
    fn the_entry_follows_lodestar_when_it_moved() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let folder = dir.path().join("autostart");
        autostart::turn_on(&folder, std::path::Path::new("/old/place/lodestar"), OpenIn::Tray, false).unwrap();
        let before = std::fs::read_to_string(folder.join(autostart::FILE)).unwrap();
        // A screenshot run leaves the entry alone.
        let screenshot = crate::app::LaunchOptions { screenshot: Some(dir.path().join("x.png")), ..Default::default() };
        st.refresh_autostart(&screenshot);
        assert_eq!(std::fs::read_to_string(folder.join(autostart::FILE)).unwrap(), before);
        st.refresh_autostart(&Default::default());
        let text = std::fs::read_to_string(folder.join(autostart::FILE)).unwrap();
        let me = autostart::program().unwrap();
        assert!(text.contains(&format!("\nExec={} --tray\n", me.display())), "{text}");
        // Off: stays off.
        st.set_autostart(None, false);
        st.refresh_autostart(&Default::default());
        assert!(!folder.join(autostart::FILE).exists());
    }
}
