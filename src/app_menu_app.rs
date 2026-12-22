//! The app side of Lodestar's app menu entry (app_menu.rs): what Settings offers and says when
//! Lodestar runs from its AppImage, adding and removing the entry off the UI thread, and pointing
//! it at an AppImage that moved.

use crate::app::AppState;
use crate::app_icon_app::{known_icons, on_menu_thread};
use crate::app_menu::{self, Places, State};
use crate::icon::menu::Record;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// What the button that adds the entry says, everywhere.
pub(crate) const ADD: &str = "Add Lodestar to the app menu";
pub(crate) const REMOVE: &str = "Remove it from the app menu";
/// For Lodestar's own entry that starts another copy.
pub(crate) const ADD_THIS: &str = "Start this copy from the app menu";
pub(crate) const IN_MENU: &str = "Lodestar is in your app menu.";
pub(crate) const CHANGED: &str = "You changed Lodestar's entry in the app menu, so it stays the way you made it.";
/// What adding it is good for.
pub(crate) const WHY: &str =
    "You can then start it from there, and your desktop shows its icon on the window and the taskbar.";

/// Someone else's entry is there, in this file.
pub(crate) fn theirs(file: &str) -> String {
    format!("There is already a menu entry for Lodestar. Lodestar didn't add it, so it stays as it is: {file}")
}

/// Lodestar's own entry starts the AppImage at `path`, not the one that runs.
pub(crate) fn starts_other(path: &str) -> String {
    format!("Your app menu starts the Lodestar at {path}")
}

/// What Settings knows about the entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// None: not looked at yet.
    pub state: Option<State>,
    /// Being added or removed.
    pub busy: bool,
    pub last: Option<Outcome>,
}

impl Shown {
    /// What to say about the last click.
    pub(crate) fn last_text(&self) -> Option<&str> {
        self.last.as_ref().map(|o| o.text(crate::icon::kde::here() && !crate::icon::wayland::taken()))
    }
}

/// What became of the last click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `icon`: with Lodestar's icon (another program's is there otherwise).
    Added {
        icon: bool,
    },
    Removed,
    /// Why, in a sentence.
    Failed(String),
}

impl Outcome {
    /// `late`: on KDE an open window looks for its entry only when it opens (the taskbar button finds a
    /// new one at once); the icon of an entry that is gone stays empty until then. A window that brings
    /// its own icon (`icon::wayland`) shows it all along. GNOME follows at once.
    fn text(&self, late: bool) -> &str {
        match self {
            Outcome::Added { icon: true } if late => {
                "Added. The title bar shows Lodestar's icon after you restart Lodestar."
            }
            Outcome::Added { icon: true } => "Added to the app menu.",
            Outcome::Added { icon: false } => {
                "Added. There is already an icon called lodestar that Lodestar didn't make, so the menu shows that one."
            }
            Outcome::Removed if late => {
                "Removed from the app menu. The title bar and the taskbar follow after you restart Lodestar."
            }
            Outcome::Removed => "Removed from the app menu.",
            Outcome::Failed(why) => why,
        }
    }
}

/// A click in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Also makes Lodestar's own entry start this copy.
    Add,
    Remove,
}

/// What the menu's thread does before it looks at the entry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Look,
    /// Correct Lodestar's own entry after the AppImage moved.
    Follow,
    Click(Do),
}

/// Per-session state (`AppState::app_menu`).
pub struct AppMenuState {
    pub(crate) places: Places,
    /// The AppImage that runs. None: not an AppImage, so nothing is offered or looked at.
    pub(crate) appimage: Option<PathBuf>,
    shown: Arc<Mutex<Shown>>,
}

impl AppMenuState {
    pub fn new(home: &Path) -> AppMenuState {
        let install = if cfg!(test) { crate::update::Install::Other } else { crate::update::Install::from_env() };
        AppMenuState {
            places: Places::of_the_user(home),
            appimage: install.appimage().map(Path::to_path_buf),
            shown: Arc::default(),
        }
    }
}

impl AppState {
    /// What Settings shows about the entry; None when Lodestar doesn't run from an AppImage.
    pub(crate) fn app_menu(&self) -> Option<Shown> {
        self.app_menu.appimage.as_ref()?;
        Some(self.app_menu.shown.lock().clone())
    }

    /// Lodestar runs from an AppImage and isn't in the app menu.
    pub(crate) fn missing_from_app_menu(&self) -> bool {
        self.app_menu().is_some_and(|s| s.state == Some(State::Missing))
    }

    /// Look at the app menu again, off the UI thread (at start, and when Settings opens).
    pub(crate) fn look_at_app_menu(&self) {
        self.app_menu_job(Job::Look);
    }

    /// Add or remove the entry, off the UI thread. Only ever called for the player's click.
    pub(crate) fn change_app_menu(&self, what: Do) {
        self.app_menu_job(Job::Click(what));
    }

    fn app_menu_job(&self, job: Job) {
        let Some(appimage) = self.app_menu.appimage.clone() else { return };
        let click = matches!(job, Job::Click(_));
        {
            let mut shown = self.app_menu.shown.lock();
            if shown.busy {
                return; // one click at a time
            }
            shown.busy = click;
            shown.last = None;
        }
        let places = self.app_menu.places.clone();
        let shown = self.app_menu.shown.clone();
        let icon = self.app_icon_choice();
        let record = Record::new(&self.paths.data_dir);
        // Never at the same time as a change of the menu's icon.
        let one_at_a_time = self.menu_change();
        let answers = self.menu_icon_answered();
        let look_at_icon = click.then(|| self.menu_icon_look(false));
        let ctx = self.ctx().clone();
        let runs = on_menu_thread(move || {
            {
                let _one = one_at_a_time.lock();
                let known = known_icons(&icon);
                let last = match job {
                    Job::Look => None,
                    Job::Follow => {
                        match app_menu::follow(&places, &appimage) {
                            Ok(true) => log::info!("app menu: now starts {}", appimage.display()),
                            Ok(false) => {}
                            Err(e) => log::warn!("app menu: the entry can't follow the AppImage: {e}"),
                        }
                        None
                    }
                    Job::Click(Do::Add) => Some(match app_menu::add(&places, &appimage, &record, &icon.art, &known) {
                        Ok(icon) => {
                            log::info!("app menu: added, starting {}", appimage.display());
                            Outcome::Added { icon }
                        }
                        Err(e) => Outcome::Failed(format!("Lodestar couldn't be added to the app menu: {e}.")),
                    }),
                    Job::Click(Do::Remove) => Some(match app_menu::remove(&places, &record, &known) {
                        Ok(()) => {
                            log::info!("app menu: removed");
                            Outcome::Removed
                        }
                        Err(e) => Outcome::Failed(format!("Lodestar couldn't be removed from the app menu: {e}.")),
                    }),
                };
                if let Some(Outcome::Failed(why)) = &last {
                    log::warn!("{why}");
                }
                let state = app_menu::look(&places, &appimage);
                let mut shown = shown.lock();
                shown.state = Some(state);
                if click {
                    shown.busy = false;
                    shown.last = last;
                }
            }
            answers.fetch_add(1, Ordering::SeqCst);
            // Settings → App icon says what the menu shows now.
            if let Some(look) = look_at_icon {
                look();
            }
            ctx.request_repaint();
        });
        if !runs {
            self.app_menu.shown.lock().busy = false;
        }
    }

    /// At a start: Lodestar's own entry follows an AppImage that was moved, and what the menu has
    /// is looked at, off the UI thread. Nothing is ever added here. A screenshot run changes nothing.
    pub(crate) fn follow_in_app_menu(&self, opts: &crate::app::LaunchOptions) {
        self.app_menu_job(if opts.screenshot.is_none() { Job::Follow } else { Job::Look });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state that runs from an AppImage in its own folder.
    fn from_appimage(root: &Path) -> AppState {
        let mut st = AppState::for_test(root);
        let app = root.join("apps/Lodestar.AppImage");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "x").unwrap();
        st.app_menu.appimage = Some(app);
        st
    }

    fn state(st: &AppState) -> Option<State> {
        st.app_menu().unwrap().state
    }

    /// Only an AppImage is offered it, and looking at it (every start) writes nothing.
    #[test]
    fn only_an_appimage_is_offered_it() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        st.follow_in_app_menu(&Default::default());
        st.change_app_menu(Do::Add);
        assert_eq!((st.app_menu(), st.missing_from_app_menu()), (None, false));
        assert!(!st.app_menu.places.own.exists());
        let st = from_appimage(dir.path());
        assert!(!st.missing_from_app_menu(), "not looked at yet");
        st.follow_in_app_menu(&Default::default());
        assert!(st.missing_from_app_menu());
        assert!(!st.app_menu.places.own.exists() && !st.app_menu.places.hicolor.exists());
    }

    #[test]
    fn a_click_adds_it_and_another_removes_it() {
        use crate::app_icon_app::MenuIcon;
        let dir = tempfile::tempdir().unwrap();
        let mut st = from_appimage(dir.path());
        st.set_app_icon("dusk");
        st.change_app_menu(Do::Add);
        let app = st.app_menu.appimage.clone().unwrap();
        let want = Shown { state: Some(State::Ours(app)), busy: false, last: Some(Outcome::Added { icon: true }) };
        assert_eq!(st.app_menu(), Some(want));
        assert_eq!(st.menu_icon(), MenuIcon::Shows("dusk".into()), "Settings → App icon knows");
        // Another icon chosen later is the menu's too.
        st.set_app_icon("papercut");
        assert_eq!(st.menu_icon(), MenuIcon::Shows("papercut".into()));
        st.change_app_menu(Do::Remove);
        assert_eq!((state(&st), st.app_menu().unwrap().last), (Some(State::Missing), Some(Outcome::Removed)));
        assert_eq!(st.menu_icon(), MenuIcon::Missing);
    }

    /// Someone else added it after Settings looked: nothing is written over it.
    #[test]
    fn an_entry_added_meanwhile_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let st = from_appimage(dir.path());
        st.follow_in_app_menu(&Default::default());
        let theirs = st.app_menu.places.own.join(app_menu::FILE);
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        std::fs::write(&theirs, "[Desktop Entry]\nExec=x\n").unwrap();
        st.change_app_menu(Do::Add);
        let shown = st.app_menu().unwrap();
        assert_eq!(shown.state, Some(State::Theirs(theirs.clone())));
        assert!(matches!(&shown.last, Some(Outcome::Failed(why)) if why.contains("stays as it is")), "{shown:?}");
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "[Desktop Entry]\nExec=x\n");
    }

    /// Moved: the next start corrects the entry; a screenshot run doesn't.
    #[test]
    fn a_start_after_a_move_corrects_the_entry() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = from_appimage(dir.path());
        st.change_app_menu(Do::Add);
        let old = st.app_menu.appimage.clone().unwrap();
        let new = dir.path().join("Lodestar.AppImage");
        std::fs::rename(&old, &new).unwrap();
        st.app_menu.appimage = Some(new.clone());
        let screenshot = crate::app::LaunchOptions { screenshot: Some(dir.path().join("x.png")), ..Default::default() };
        st.follow_in_app_menu(&screenshot);
        assert_eq!(state(&st), Some(State::Ours(old)));
        st.follow_in_app_menu(&Default::default());
        assert_eq!(state(&st), Some(State::Ours(new)));
    }
}
