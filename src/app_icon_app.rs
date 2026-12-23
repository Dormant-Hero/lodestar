//! The app side of the app icon (icon.rs): the icon chosen in Settings (`Config::app_icon`) is
//! used for the window and the tray at once, and for the app menu when the icon there is
//! Lodestar's own (icon/menu.rs), looked at and changed off the UI thread.

use crate::app::AppState;
use crate::icon::{self, Art, custom, menu};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// `Config::app_icon` for the user's own image (kept in the data folder, `icon::custom`).
pub const CUSTOM: &str = "custom";

/// The user's own image's name in Settings.
pub(crate) const OWN_NAME: &str = "Your image";

/// Under the menu icon's line when the icon folder is in a test home.
pub(crate) const TEST_HOME_NOTE: &str = "Test home in use (LODESTAR_HOME): the app menu icon here is the test home's.";

/// Where the icon shows.
pub(crate) fn shown_where() -> &'static str {
    where_words(crate::app::is_wayland(|k| std::env::var_os(k)), icon::wayland::taken())
}

/// On Wayland a desktop that takes no icon from a window (`taken`: it does) shows the one of the
/// app menu's entry. Plasma takes it, and still prefers the entry's for the taskbar.
fn where_words(wayland: bool, taken: bool) -> &'static str {
    match (wayland, taken) {
        (false, _) => "Lodestar's window, taskbar button and tray icon.",
        (true, true) => {
            "Lodestar's window and tray icon. If Lodestar is in your app menu, its taskbar button shows the icon there."
        }
        (true, false) => "Lodestar's tray icon. Its window and taskbar button show the icon of your app menu.",
    }
}

/// A choice Settings shows.
#[derive(Clone, Debug)]
pub struct Choice {
    /// What config.toml keeps.
    pub id: String,
    pub name: String,
    pub art: Art,
}

/// What Lodestar knows about the menu icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuIcon {
    /// Not looked at yet, or being looked at or changed.
    Checking,
    /// No icon under Lodestar's name in the user's icon theme: the menu entry, if there is one,
    /// was made by another program.
    Missing,
    /// Another program's icon is there under Lodestar's name.
    Foreign,
    /// Lodestar's own icon is there, showing this choice (its id).
    Shows(String),
    /// Lodestar's own icon is there, but none of the choices: a picture the user had before, an
    /// icon no longer offered, or a change that was cut off.
    Earlier,
    /// Changing it failed (why, in words).
    Failed(String),
}

/// Per-session state (`AppState::app_icon`).
pub struct AppIconState {
    /// The user's icon theme folder (`menu::user_hicolor`; a temporary one in tests).
    hicolor: PathBuf,
    /// That folder is in a test home (`LODESTAR_HOME`).
    pub(crate) test_home: bool,
    menu: Arc<Mutex<MenuIcon>>,
    /// Held by the look that runs, so two quick choices never write at the same time.
    change: Arc<Mutex<()>>,
    /// The job that asked for a change no look has made yet (0: none).
    wanted: Arc<AtomicU64>,
    /// Bumped per look; only the newest one's answer is kept.
    job: Arc<AtomicU64>,
    /// The menu icon was changed since Lodestar started.
    changed: Arc<AtomicBool>,
    /// Bumped each time a look's answer is kept (controller Settings shows it again).
    answers: Arc<AtomicU64>,
    /// The user's own image as last read from the data folder (None: not read yet).
    own: std::cell::RefCell<Option<Option<Art>>>,
}

impl AppIconState {
    pub fn new(hicolor: PathBuf, test_home: bool) -> AppIconState {
        AppIconState {
            hicolor,
            test_home,
            menu: Arc::new(Mutex::new(MenuIcon::Checking)),
            change: Arc::default(),
            wanted: Arc::default(),
            job: Arc::default(),
            changed: Arc::default(),
            answers: Arc::default(),
            own: Default::default(),
        }
    }
}

impl AppState {
    /// The choices Settings shows: the built-in icons, then the user's own image when one is
    /// kept.
    pub(crate) fn app_icon_choices(&self) -> Vec<Choice> {
        let mut v: Vec<Choice> = icon::BUILTINS.iter().map(choice_of).collect();
        v.extend(self.own_icon());
        v
    }

    /// The user's own image as a choice, when one is kept (read once).
    fn own_icon(&self) -> Option<Choice> {
        let mut own = self.app_icon.own.borrow_mut();
        let art = own.get_or_insert_with(|| custom::load(&self.paths.data_dir).map(Art::Image)).clone()?;
        Some(Choice { id: CUSTOM.into(), name: OWN_NAME.into(), art })
    }

    /// The choice in use: the saved one, or the default when that can't be used (an image that
    /// is gone, an icon of a newer Lodestar).
    pub(crate) fn app_icon_choice(&self) -> Choice {
        if self.config.app_icon == CUSTOM
            && let Some(own) = self.own_icon()
        {
            return own;
        }
        builtin_choice(&self.config.app_icon)
    }

    /// Use the chosen icon for the window and the tray (at start, and after a change).
    pub(crate) fn apply_app_icon(&self) {
        let art = self.app_icon_choice().art;
        if let Some(ic) = icon::window_icon(&art) {
            self.ctx().send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Icon(Some(Arc::new(ic))));
        }
        // Tests run side by side in one process: the icon in use stays the default there.
        if !cfg!(test) {
            icon::set_current(art);
        }
    }

    /// Choose `id` (a built-in icon's, or [`CUSTOM`]): saved, used at once, and put in the app
    /// menu too when the icon there is Lodestar's own. The default is saved by its name as well:
    /// who picks it keeps it, also in a Lodestar with another default.
    pub(crate) fn set_app_icon(&mut self, id: &str) {
        if self.config.app_icon == id {
            return;
        }
        self.config.app_icon = id.to_string();
        self.save_config();
        self.apply_app_icon();
        self.check_menu_icon(true);
    }

    /// Keep the picture `img` (`custom::read`) as the user's own icon and use it.
    pub(crate) fn use_own_app_icon(&mut self, img: Arc<image::RgbaImage>) -> Result<(), custom::Problem> {
        custom::save(&img, &self.paths.data_dir)?;
        *self.app_icon.own.borrow_mut() = Some(Some(Art::Image(img)));
        self.config.app_icon.clear();
        self.set_app_icon(CUSTOM);
        Ok(())
    }

    /// Look at the menu icon off the UI thread; with `change`, also change it to the icon in use
    /// when it is Lodestar's own and shows another one.
    pub(crate) fn check_menu_icon(&self, change: bool) {
        on_menu_thread(self.menu_icon_look(change));
    }

    /// The work of [`Self::check_menu_icon`], for the menu's thread.
    pub(crate) fn menu_icon_look(&self, change: bool) -> impl FnOnce() + Send + 'static {
        let choices = self.app_icon_choices();
        let want = self.app_icon_choice().id;
        let hicolor = self.app_icon.hicolor.clone();
        let record = menu::Record::new(&self.paths.data_dir);
        let (one_at_a_time, wanted) = (self.app_icon.change.clone(), self.app_icon.wanted.clone());
        let menu = self.app_icon.menu.clone();
        let job = self.app_icon.job.fetch_add(1, Ordering::SeqCst) + 1;
        if change {
            self.app_icon.wanted.store(job, Ordering::SeqCst);
        }
        let jobs = self.app_icon.job.clone();
        let answers = self.app_icon.answers.clone();
        let changed = self.app_icon.changed.clone();
        let ctx = self.ctx().clone();
        *menu.lock() = MenuIcon::Checking;
        move || {
            let _one = one_at_a_time.lock();
            // A newer look knows the newest choice, and makes the change this one was for.
            if jobs.load(Ordering::SeqCst) != job {
                return;
            }
            // A change asked for after this look began is the newer look's.
            let asked = wanted.load(Ordering::SeqCst);
            let change = (1..=job).contains(&asked)
                && wanted.compare_exchange(asked, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok();
            let found = look(&hicolor, &record, &choices, &want, change, &changed);
            if jobs.load(Ordering::SeqCst) == job {
                *menu.lock() = found;
                answers.fetch_add(1, Ordering::SeqCst);
                ctx.request_repaint();
            }
        }
    }

    /// Held while the app menu's files are looked at or changed: one at a time.
    pub(crate) fn menu_change(&self) -> Arc<Mutex<()>> {
        self.app_icon.change.clone()
    }

    /// Say that a look has an answer ([`Self::menu_icon_answers`]).
    pub(crate) fn menu_icon_answered(&self) -> Arc<AtomicU64> {
        self.app_icon.answers.clone()
    }

    /// Changes each time a look at the menu icon has an answer.
    pub(crate) fn menu_icon_answers(&self) -> u64 {
        self.app_icon.answers.load(Ordering::SeqCst)
    }

    /// Said by the App icon setting after a change on KDE: Plasma's taskbar button of an open window
    /// keeps the picture it has.
    pub(crate) fn taskbar_note(&self) -> Option<&'static str> {
        taskbar_note(icon::kde::here(), self.app_icon.changed.load(Ordering::SeqCst))
    }

    /// What Lodestar knows about the menu icon now.
    pub(crate) fn menu_icon(&self) -> MenuIcon {
        self.app_icon.menu.lock().clone()
    }

    /// Write the icon in use as a picture in the data folder, for the user to give their menu
    /// editor; returns where it is.
    pub(crate) fn save_app_icon_file(&self) -> Result<PathBuf, String> {
        let dest = self.paths.data_dir.join("lodestar-icon.png");
        icon::png(&self.app_icon_choice().art, 512)
            .and_then(|png| Ok(crate::fsutil::write_atomic(&dest, &png)?))
            .map_err(|e| format!("Couldn't save the icon: {e}"))?;
        Ok(dest)
    }
}

/// The choice `id` (`Config::app_icon`) names, or the default when it can't be used (an image
/// that is gone, an icon of a newer Lodestar, one no longer offered). `data_dir` keeps the user's own image.
pub fn choice_for(id: &str, data_dir: &Path) -> Choice {
    if id == CUSTOM
        && let Some(img) = custom::load(data_dir)
    {
        return Choice { id: CUSTOM.into(), name: OWN_NAME.into(), art: Art::Image(img) };
    }
    builtin_choice(id)
}

/// The built-in icon `id` names, or the default one.
fn builtin_choice(id: &str) -> Choice {
    choice_of(icon::builtin(id).unwrap_or_else(icon::default_builtin))
}

fn choice_of(b: &'static icon::Builtin) -> Choice {
    Choice { id: b.id.into(), name: b.name.into(), art: Art::Builtin(b) }
}

/// How long the window waits at most for the desktop to hear of a new menu icon.
const TELL_LIMIT: std::time::Duration = std::time::Duration::from_millis(700);

/// An app menu that doesn't show `now`, the icon in use, gets it when every file there is
/// Lodestar's own: after an update (an icon no longer offered, install.sh's default over the one
/// chosen, older drawings) or a change that was cut off. Called before the window opens, so that
/// the desktop never shows the old icon for it; other starts have nothing to do.
pub fn update_menu_icon(hicolor: &Path, data_dir: &Path, now: &Choice) {
    let record = menu::Record::new(data_dir);
    if !menu::outdated(hicolor, &record, &now.art) {
        return;
    }
    match menu::check(hicolor, &record, &known_icons(now)) {
        menu::Found::Ours(_) => match menu::apply(hicolor, &record, &now.art) {
            Ok(()) => {
                menu::announce_within(hicolor, &record, TELL_LIMIT);
                log::info!("menu icon changed to {}, the one in use", now.id);
            }
            Err(e) => log::warn!("menu icon: changing {}: {e:#}", hicolor.display()),
        },
        menu::Found::Foreign(why) => {
            log::info!("menu icon left as it is: {why}");
            record.settled();
        }
        menu::Found::Missing => record.settled(),
    }
}

/// Run work on the app menu's files off the UI thread (at once in tests). Whether it runs.
pub(crate) fn on_menu_thread(run: impl FnOnce() + Send + 'static) -> bool {
    if cfg!(test) {
        run();
    } else if let Err(e) = std::thread::Builder::new().name("menu-icon".into()).spawn(run) {
        log::warn!("menu icon: no thread ({e})");
        return false;
    }
    true
}

/// The icons Lodestar knows as its own in the app menu: every built-in one, offered or not, and
/// `now`, the one in use.
pub(crate) fn known_icons(now: &Choice) -> Vec<Art> {
    icon::RETIRED.iter().chain(icon::BUILTINS).map(Art::Builtin).chain([now.art.clone()]).collect()
}

fn taskbar_note(kde: bool, changed: bool) -> Option<&'static str> {
    (kde && changed).then_some("Your taskbar may show the new icon after you restart Lodestar.")
}

/// The menu icon in `hicolor` among `choices`, changed to `want` first when `change` and it is
/// Lodestar's own (`changed` says so).
fn look(
    hicolor: &Path,
    record: &menu::Record,
    choices: &[Choice],
    want: &str,
    change: bool,
    changed: &AtomicBool,
) -> MenuIcon {
    // The icons no longer offered come after the choices: Lodestar's own, but none of them.
    let arts: Vec<Art> = choices.iter().map(|c| c.art.clone()).chain(icon::RETIRED.iter().map(Art::Builtin)).collect();
    let shows = match menu::check(hicolor, record, &arts) {
        menu::Found::Missing => return MenuIcon::Missing,
        menu::Found::Foreign(why) => {
            log::info!("menu icon left as it is: {why}");
            return MenuIcon::Foreign;
        }
        // The user's picture can look like a built-in icon: the one in use counts first.
        menu::Found::Ours(all) => {
            let ids = || all.iter().filter_map(|&i| choices.get(i)).map(|c| c.id.as_str());
            ids().find(|id| *id == want).or_else(|| ids().next()).map(str::to_string)
        }
    };
    let now = shows.map_or(MenuIcon::Earlier, MenuIcon::Shows);
    // A new picture may differ too little from the one before to tell: it is always written.
    let there = now == MenuIcon::Shows(want.into()) && want != CUSTOM;
    let Some(art) = choices.iter().find(|c| c.id == want).map(|c| &c.art).filter(|_| change && !there) else {
        return now;
    };
    if let Err(e) = menu::apply(hicolor, record, art) {
        log::warn!("menu icon: changing {}: {e:#}", hicolor.display());
        return MenuIcon::Failed(e.to_string());
    }
    changed.store(true, Ordering::SeqCst);
    menu::announce(hicolor, record);
    log::info!("menu icon changed to {want}");
    MenuIcon::Shows(want.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hicolor(st: &AppState) -> PathBuf {
        st.app_icon.hicolor.clone()
    }

    /// A new user has the default icon, and config.toml says nothing about it.
    #[test]
    fn the_default_icon_is_in_use_until_another_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        assert_eq!(st.config.app_icon, "");
        assert_eq!(st.app_icon_choice().id, icon::DEFAULT);
        let ids: Vec<_> = st.app_icon_choices().into_iter().map(|c| c.id).collect();
        assert_eq!(ids.first().map(String::as_str), Some("aurora"));
        assert!(!ids.iter().any(|id| id == "classic"), "no longer offered");
        assert_eq!(ids, icon::BUILTINS.iter().map(|b| b.id).collect::<Vec<_>>(), "no own image yet");
    }

    /// Choosing an icon keeps it, the default too: an older Lodestar has another default.
    #[test]
    fn a_chosen_icon_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.set_app_icon("star-chart");
        assert_eq!(st.config.app_icon, "star-chart");
        assert_eq!(st.app_icon_choice().id, "star-chart");
        st.set_app_icon(icon::DEFAULT);
        assert_eq!(st.config.app_icon, "aurora");
    }

    /// An icon this Lodestar doesn't have (a newer one's, or Classic), or an own image that is gone,
    /// falls back to the default without changing the saved choice.
    #[test]
    fn an_unusable_choice_uses_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        for id in ["from-a-newer-lodestar", "classic", CUSTOM] {
            st.config.app_icon = id.into();
            assert_eq!(st.app_icon_choice().id, icon::DEFAULT, "{id}");
            assert_eq!(st.config.app_icon, id);
        }
    }

    /// The window is told its new icon at once.
    #[test]
    fn the_window_follows_the_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.set_app_icon("star-chart");
        let out = st.ctx().clone().run_ui(egui::RawInput::default(), |_| {});
        let sent = out.viewport_output[&egui::ViewportId::ROOT].commands.iter().rev().find_map(|c| match c {
            egui::ViewportCommand::Icon(i) => i.clone(),
            _ => None,
        });
        let star = Art::Builtin(icon::builtin("star-chart").unwrap()).render(128).unwrap();
        assert!(sent.unwrap().rgba == star);
    }

    /// The user's own image is a choice once taken, and the one in use.
    #[test]
    fn an_imported_image_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let src = dir.path().join("pic.png");
        image::RgbaImage::from_pixel(40, 40, image::Rgba([0, 200, 0, 255])).save(&src).unwrap();
        st.use_own_app_icon(custom::read(&src).unwrap()).unwrap();
        assert_eq!(st.config.app_icon, CUSTOM);
        let c = st.app_icon_choice();
        assert_eq!((c.id.as_str(), c.name.as_str()), (CUSTOM, "Your image"));
        assert!(matches!(c.art, Art::Image(ref i) if i.width() == 40));
    }

    /// Settings promises the window the icon only where it gets it.
    #[test]
    fn the_words_say_where_the_icon_shows() {
        assert_eq!(where_words(false, false), "Lodestar's window, taskbar button and tray icon.");
        assert!(where_words(true, true).starts_with("Lodestar's window and tray icon."));
        assert!(where_words(true, false).starts_with("Lodestar's tray icon."));
    }

    /// The word about the taskbar is for KDE only, and only once the menu icon was changed.
    #[test]
    fn the_taskbar_note_is_for_a_change_on_kde() {
        assert!(taskbar_note(true, true).is_some());
        for (kde, changed) in [(true, false), (false, true), (false, false)] {
            assert_eq!(taskbar_note(kde, changed), None);
        }
    }

    /// Without Lodestar's icon in the icon theme nothing is written there; with it, a new choice
    /// changes it.
    #[test]
    fn the_menu_icon_changes_only_when_it_is_lodestars() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.set_app_icon("star-chart");
        assert_eq!(st.menu_icon(), MenuIcon::Missing);
        assert!(!hicolor(&st).exists(), "nothing written");

        icon::export(&hicolor(&st)).unwrap();
        st.check_menu_icon(false);
        assert_eq!(st.menu_icon(), MenuIcon::Shows(icon::DEFAULT.into()), "looking changes nothing");
        assert!(!st.app_icon.changed.load(Ordering::SeqCst));
        st.check_menu_icon(true);
        assert_eq!(st.menu_icon(), MenuIcon::Shows("star-chart".into()));
        assert!(st.app_icon.changed.load(Ordering::SeqCst));
        st.set_app_icon("star-chart-bold");
        assert_eq!(st.menu_icon(), MenuIcon::Shows("star-chart-bold".into()));
        let svg = std::fs::read(hicolor(&st).join("scalable/apps/lodestar.svg")).unwrap();
        assert_eq!(svg, icon::builtin("star-chart-bold").unwrap().svg());
    }

    /// The user's picture replaced by another one, however like it, replaces the one in the menu.
    #[test]
    fn a_new_picture_replaces_the_old_one_in_the_menu() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        icon::export(&hicolor(&st)).unwrap();
        for shade in [10, 200, 201] {
            let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([shade, 0, 0, 255]));
            st.use_own_app_icon(Arc::new(img)).unwrap();
            assert_eq!(st.menu_icon(), MenuIcon::Shows(CUSTOM.into()), "{shade}");
            let shown = image::open(hicolor(&st).join("64x64/apps/lodestar.png")).unwrap().into_rgba8();
            assert_eq!(shown.get_pixel(5, 5).0, [shade, 0, 0, 255]);
        }
    }

    /// A picture that looks like a built-in icon shows as the user's own while it is chosen.
    #[test]
    fn a_picture_like_a_builtin_icon_is_still_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        icon::export(&hicolor(&st)).unwrap();
        let same = Art::Builtin(icon::default_builtin()).render(512).unwrap();
        st.use_own_app_icon(Arc::new(image::RgbaImage::from_raw(512, 512, same).unwrap())).unwrap();
        assert_eq!(st.menu_icon(), MenuIcon::Shows(CUSTOM.into()));
    }

    /// A picture that can't be kept is said so, and the icon stays.
    #[test]
    fn a_picture_that_cant_be_kept_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        std::fs::create_dir_all(custom::path(&st.paths.data_dir)).unwrap();
        let img = Arc::new(image::RgbaImage::from_pixel(64, 64, image::Rgba([1, 2, 3, 255])));
        assert_eq!(st.use_own_app_icon(img), Err(custom::Problem::NotSaved));
        assert_eq!((st.config.app_icon.as_str(), st.app_icon_choice().id.as_str()), ("", icon::DEFAULT));
    }

    /// The menu's scalable icon.
    fn menu_svg(st: &AppState) -> Vec<u8> {
        std::fs::read(hicolor(st).join("scalable/apps/lodestar.svg")).unwrap()
    }

    fn start(st: &AppState) {
        let now = choice_for(&st.config.app_icon, &st.paths.data_dir);
        update_menu_icon(&hicolor(st), &st.paths.data_dir, &now);
    }

    /// The first start after an update: a menu that still has Classic gets the icon in use (the
    /// new default, or what the user chose), every size of it.
    #[test]
    fn classic_in_the_menu_becomes_the_icon_in_use() {
        for (saved, want) in [("", "aurora"), ("classic", "aurora"), ("dusk", "dusk")] {
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            st.config.app_icon = saved.into();
            icon::export_icon(&hicolor(&st), &icon::RETIRED[0]).unwrap();
            st.check_menu_icon(false);
            assert_eq!(st.menu_icon(), MenuIcon::Earlier, "Lodestar's own, but not offered");
            start(&st);
            st.check_menu_icon(false);
            assert_eq!(st.menu_icon(), MenuIcon::Shows(want.into()), "{saved}");
            assert_eq!(menu_svg(&st), icon::builtin(want).unwrap().svg());
            assert_eq!(st.config.app_icon, saved, "the settings stay as they were");
        }
    }

    /// The user's own picture takes Classic's place too, and a change cut off halfway is finished
    /// at the next start.
    #[test]
    fn classic_gives_way_to_a_picture_and_after_a_cut_off_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.use_own_app_icon(Arc::new(image::RgbaImage::from_pixel(64, 64, image::Rgba([7, 90, 7, 255])))).unwrap();
        icon::export_icon(&hicolor(&st), &icon::RETIRED[0]).unwrap();
        start(&st);
        st.check_menu_icon(false);
        assert_eq!(st.menu_icon(), MenuIcon::Shows(CUSTOM.into()));

        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        icon::export_icon(&hicolor(&st), &icon::RETIRED[0]).unwrap();
        let small = icon::png(&Art::Builtin(icon::default_builtin()), 16).unwrap();
        std::fs::write(hicolor(&st).join("16x16/apps/lodestar.png"), small).unwrap();
        start(&st);
        st.check_menu_icon(false);
        assert_eq!(st.menu_icon(), MenuIcon::Shows("aurora".into()));
    }

    /// install.sh, run again for an update, puts the default over the icon the user chose: the next
    /// start puts that one back.
    #[test]
    fn a_chosen_icon_comes_back_after_install_sh() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        icon::export(&hicolor(&st)).unwrap();
        st.config.app_icon = "dusk".into();
        start(&st);
        st.check_menu_icon(false);
        assert_eq!(st.menu_icon(), MenuIcon::Shows("dusk".into()));
        st.use_own_app_icon(Arc::new(image::RgbaImage::from_pixel(64, 64, image::Rgba([7, 90, 7, 255])))).unwrap();
        icon::export(&hicolor(&st)).unwrap();
        start(&st);
        st.check_menu_icon(false);
        assert_eq!(st.menu_icon(), MenuIcon::Shows(CUSTOM.into()));
    }

    /// The icon in use with small sizes drawn again since: the menu gets the new ones, when
    /// Lodestar wrote the old ones.
    #[test]
    fn redrawn_small_sizes_reach_the_menu_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        icon::export(&hicolor(&st)).unwrap();
        let png = hicolor(&st).join("16x16/apps/lodestar.png");
        let new = std::fs::read(&png).unwrap();
        // No icon of today's, as the drawings of an earlier Lodestar.
        image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255])).save(&png).unwrap();
        let old = std::fs::read(&png).unwrap();
        start(&st);
        assert!(std::fs::read(&png).unwrap() == old, "not known as Lodestar's: left alone");
        use sha2::Digest as _;
        let hash: String = sha2::Sha256::digest(&old).iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(st.paths.data_dir.join("menu-icon.sha256"), hash).unwrap();
        start(&st);
        assert!(std::fs::read(&png).unwrap() == new);
    }

    /// The icon files and what the data folder says of them, by path.
    fn everything(st: &AppState) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        for d in std::fs::read_dir(hicolor(st)).unwrap().flatten() {
            for f in std::fs::read_dir(d.path().join("apps")).unwrap().flatten() {
                out.insert(f.path(), std::fs::read(f.path()).unwrap());
            }
        }
        for name in ["menu-icon.sha256", "menu-icon.changing"] {
            let p = st.paths.data_dir.join(name);
            if let Ok(bytes) = std::fs::read(&p) {
                out.insert(p, bytes);
            }
        }
        out
    }

    /// Lodestar ended after any step of a change, from and to a built-in icon or a picture: the next
    /// start finishes it, and the one after has nothing to do.
    #[test]
    fn a_change_cut_off_at_any_step_is_finished_at_start() {
        let picture = |red| Arc::new(image::RgbaImage::from_pixel(64, 64, image::Rgba([red, 90, 7, 255])));
        let builtin = |id: &str| Choice { id: id.into(), ..builtin_choice(id) };
        let own = |red| Choice { id: CUSTOM.into(), name: OWN_NAME.into(), art: Art::Image(picture(red)) };
        for (from, to) in [
            (builtin("star-chart"), builtin("dusk")),
            (builtin("star-chart"), own(200)),
            (own(10), builtin("dusk")),
            (own(10), own(200)),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let st = AppState::for_test(dir.path());
            let record = menu::Record::new(&st.paths.data_dir);
            menu::apply(&hicolor(&st), &record, &from.art).unwrap();
            menu::announce(&hicolor(&st), &record);
            let before = everything(&st);
            menu::apply(&hicolor(&st), &record, &to.art).unwrap();
            let after = everything(&st);
            let mark = st.paths.data_dir.join("menu-icon.changing");
            assert!(after.contains_key(&mark) && !before.contains_key(&mark));
            // The sizes in the order they are written, then the scalable icon.
            let size = |p: &PathBuf| {
                p.iter().rev().nth(2).unwrap().to_string_lossy().split('x').next().unwrap().parse::<u32>()
            };
            let mut files: Vec<PathBuf> =
                before.keys().chain(after.keys()).filter(|p| p.starts_with(hicolor(&st))).cloned().collect();
            files.sort_by_key(|p| size(p).unwrap_or(u32::MAX));
            files.dedup();
            for done in 0..=files.len() {
                let now = |i: usize| if i < done { &after } else { &before };
                for (i, p) in files.iter().enumerate() {
                    match now(i).get(p) {
                        Some(bytes) => std::fs::write(p, bytes).unwrap(),
                        None => drop(std::fs::remove_file(p)),
                    }
                }
                let sums = |m: &std::collections::BTreeMap<PathBuf, Vec<u8>>| {
                    String::from_utf8(m[&st.paths.data_dir.join("menu-icon.sha256")].clone()).unwrap()
                };
                std::fs::write(st.paths.data_dir.join("menu-icon.sha256"), sums(&before) + &sums(&after)).unwrap();
                std::fs::write(&mark, b"").unwrap();
                update_menu_icon(&hicolor(&st), &st.paths.data_dir, &to);
                let mut want = after.clone();
                want.remove(&mark);
                assert!(everything(&st) == want, "{} to {}, {done} files done", from.id, to.id);
                assert!(!menu::outdated(&hicolor(&st), &record, &to.art), "nothing left for the next start");
            }
        }
    }

    /// A menu icon that isn't Lodestar's stays at start, also with one file changed by hand, and
    /// none is written where there is none.
    #[test]
    fn a_start_leaves_other_menu_icons_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        start(&st);
        assert!(!hicolor(&st).exists(), "nothing written");
        icon::export(&hicolor(&st)).unwrap();
        st.config.app_icon = "dusk".into();
        std::fs::write(hicolor(&st).join("scalable/apps/lodestar.svg"), b"<svg/>").unwrap();
        start(&st);
        assert_eq!(menu_svg(&st), b"<svg/>");
        icon::export_icon(&hicolor(&st), &icon::RETIRED[0]).unwrap();
        let png = hicolor(&st).join("48x48/apps/lodestar.png");
        image::RgbaImage::from_pixel(48, 48, image::Rgba([1, 2, 3, 255])).save(&png).unwrap();
        start(&st);
        assert_eq!(menu_svg(&st), icon::RETIRED[0].svg());
    }

    /// Someone else's icon under Lodestar's name stays as it was.
    #[test]
    fn someone_elses_menu_icon_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let apps = hicolor(&st).join("48x48/apps");
        std::fs::create_dir_all(&apps).unwrap();
        image::RgbaImage::from_pixel(48, 48, image::Rgba([1, 2, 3, 255])).save(apps.join("lodestar.png")).unwrap();
        let before = std::fs::read(apps.join("lodestar.png")).unwrap();
        st.set_app_icon("star-chart");
        assert_eq!(st.menu_icon(), MenuIcon::Foreign);
        assert_eq!(std::fs::read(apps.join("lodestar.png")).unwrap(), before);
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 1);
    }

    /// The icon in use can be saved as a picture for a menu editor, in the data folder.
    #[test]
    fn the_icon_can_be_saved_for_a_menu_editor() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        let p = st.save_app_icon_file().unwrap();
        assert!(p.starts_with(&st.paths.data_dir));
        let img = image::open(&p).unwrap();
        assert_eq!((img.width(), img.height()), (512, 512));
    }
}
