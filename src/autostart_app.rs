//! The app side of starting at login (autostart.rs): what Settings shows, and turning it on
//! and off from either mode.

use crate::app::AppState;
use crate::autostart::{self, OpenIn, State};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long Settings trusts the last read of the entry before reading the file again.
const REREAD: Duration = Duration::from_secs(1);

/// Per-session state (`AppState::autostart`).
pub struct AutostartState {
    /// The autostart folder (`autostart::dir()`; a temporary one in tests).
    dir: PathBuf,
    /// The entry as last read, and when: Settings asks on every frame it draws.
    last: RefCell<Option<(Instant, State)>>,
}

impl AutostartState {
    pub fn new(dir: PathBuf) -> AutostartState {
        AutostartState { dir, last: RefCell::new(None) }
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
}
