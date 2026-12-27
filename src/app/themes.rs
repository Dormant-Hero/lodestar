//! Choosing and showing themes: the theme each mode uses, its colour scheme, and loading it
//! again when its files change.
//!
//! A user theme is read and parsed on the theme worker (`theme::worker`): the theme drawn and
//! the saved choice stay as they are until it lands, then `poll_theme_loads` shows it in one
//! step. A built-in theme needs no reading and is shown at once. Looks (a theme without its
//! colour scheme: the theme menu's live preview) are read there too.

use super::*;
use crate::theme::worker::{Landed, Worker};
use crate::theme::{ThemeInfo, builtin, load_info};
use std::collections::{HashMap, VecDeque};

/// The theme loads in flight, and what each mode does with its own when it lands.
pub(crate) struct ThemeLoads {
    worker: Worker,
    desktop: Option<Pending>,
    controller: Option<Pending>,
    last_ticket: u64,
    /// How the last few switches ended, newest last (`AppState::theme_outcome`).
    outcomes: VecDeque<(ThemeTicket, Result<(), String>)>,
    /// Looks asked for and not read yet, with the generation of the newest request.
    looking: HashMap<String, u64>,
    /// Looks read and not taken yet.
    looks: HashMap<String, Arc<Theme>>,
    /// A switch or a load drew controller mode's theme since `take_controller_drawn` asked.
    controller_drawn: bool,
}

/// A switch of theme asked for with `AppState::use_theme`, to ask how it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeTicket(u64);

/// What else a switch of theme does once the theme is shown (`AppState::use_theme_then`).
pub enum Then {
    Quiet,
    /// Tell the player.
    Say(String),
    /// Tell the player and open controller mode (the theme creator's Test).
    OpenControllerMode,
    /// When the theme can't be used, draw this one (what showed before a live preview).
    RestoreOnFail(Arc<Theme>),
}

/// A load asked for one mode.
struct Pending {
    /// The listed theme's key.
    key: String,
    /// The theme as it was asked for, which messages name.
    asked: String,
    after: After,
    /// The theme the mode keeps when this switch fails changed while it was read: show the
    /// mode's theme again then.
    reshow_on_fail: bool,
}

impl Pending {
    fn new(key: &str, asked: &str, after: After) -> Pending {
        Pending { key: key.to_string(), asked: asked.to_string(), after, reshow_on_fail: false }
    }
}

/// What a mode does with its theme once it is loaded.
enum After {
    /// Show it and save it as the choice; when it can't be loaded, draw Lodestar's own theme in
    /// its place and keep the choice (`reshow_theme`).
    Show,
    /// Show it and save it as the choice, then `Then`; when it can't be loaded, keep the theme
    /// shown and the saved choice and say why (`use_theme_then`).
    Switch(ThemeTicket, Then),
    /// Draw it, leaving the saved choice as it is; when it can't be loaded, draw Lodestar's own
    /// theme in its place (`reload_drawn`).
    Draw,
}

/// How many switches `theme_outcome` remembers.
const OUTCOMES: usize = 8;

impl ThemeLoads {
    pub(crate) fn new(worker: Worker) -> ThemeLoads {
        ThemeLoads {
            worker,
            desktop: None,
            controller: None,
            last_ticket: 0,
            outcomes: Default::default(),
            looking: HashMap::new(),
            looks: HashMap::new(),
            controller_drawn: false,
        }
    }

    fn slot(&mut self, part: Part) -> &mut Option<Pending> {
        match part {
            Part::Desktop => &mut self.desktop,
            Part::Controller => &mut self.controller,
        }
    }

    /// The load `part`'s mode waits for.
    fn waiting(&self, part: Part) -> Option<&Pending> {
        match part {
            Part::Desktop => self.desktop.as_ref(),
            Part::Controller => self.controller.as_ref(),
        }
    }

    /// The theme a switch of `part`'s mode waits for.
    fn switching_to(&self, part: Part) -> Option<&str> {
        self.waiting(part).filter(|p| matches!(p.after, After::Switch(..))).map(|p| p.key.as_str())
    }

    fn ended(&mut self, ticket: ThemeTicket, outcome: Result<(), String>) {
        if self.outcomes.len() == OUTCOMES {
            self.outcomes.pop_front();
        }
        self.outcomes.push_back((ticket, outcome));
    }
}

impl AppState {
    /// Switch `part`'s mode to listed theme `key`, a user theme once it is read. When it can't
    /// be loaded the player is told why, and the theme shown and the saved choice stay as they
    /// were (no other theme is saved in its place).
    pub fn use_theme(&mut self, part: Part, key: &str) -> ThemeTicket {
        self.use_theme_then(part, key, Then::Quiet)
    }

    /// `use_theme`, and `then` once the theme is shown.
    pub fn use_theme_then(&mut self, part: Part, key: &str, then: Then) -> ThemeTicket {
        self.theme_loads.last_ticket += 1;
        let ticket = ThemeTicket(self.theme_loads.last_ticket);
        let asked = builtin::current_key(key.trim()).to_string();
        let after = After::Switch(ticket, then);
        // A switch this one replaces was marked to show the mode's theme again if it failed
        // (that theme changed while it was read): this one keeps the mark.
        let reshow_on_fail =
            self.theme_loads.waiting(part).is_some_and(|p| matches!(p.after, After::Switch(..)) && p.reshow_on_fail);
        match self.themes.find(&asked).cloned() {
            Some(info) => {
                let pending = Pending { reshow_on_fail, ..Pending::new(&info.key, &asked, after) };
                self.load(part, info, pending);
            }
            None => {
                let problem = if asked.is_empty() {
                    "No theme was chosen".to_string()
                } else {
                    format!("Theme “{asked}” not found")
                };
                self.land(part, Pending::new(&asked, &asked, after), Err(problem));
            }
        }
        ticket
    }

    /// The theme a switch of `part`'s mode waits for, while it is read.
    pub fn theme_switching_to(&self, part: Part) -> Option<&str> {
        self.theme_loads.switching_to(part)
    }

    /// While a switch of `part`'s mode asked from a live preview is read, the theme that showed
    /// before the preview: what the mode shows if the switch fails.
    pub fn theme_before_switch(&self, part: Part) -> Option<Arc<Theme>> {
        match self.theme_loads.waiting(part)?.after {
            After::Switch(_, Then::RestoreOnFail(ref before)) => Some(before.clone()),
            _ => None,
        }
    }

    /// Whether a switch or a load drew controller mode's theme since the last call, so a live
    /// preview, which draws its looks itself, can tell when a theme was drawn in their place.
    pub fn take_controller_drawn(&mut self) -> bool {
        std::mem::take(&mut self.theme_loads.controller_drawn)
    }

    /// How switch `ticket` ended: None while it waits (or after a newer switch of its mode
    /// replaced it), else whether the theme is in use or why not.
    pub fn theme_outcome(&self, ticket: ThemeTicket) -> Option<Result<(), String>> {
        self.theme_loads.outcomes.iter().find(|(t, _)| *t == ticket).map(|(_, o)| o.clone())
    }

    /// Pick colour scheme `scheme` (None: the theme's own) for `part`'s mode and show it.
    pub fn set_color_scheme(&mut self, part: Part, scheme: Option<String>) {
        match part {
            Part::Desktop => self.config.desktop_color_scheme = scheme,
            Part::Controller => self.config.controller.color_scheme = scheme,
        }
        self.reshow_theme(part);
    }

    /// Load the theme `part`'s mode is set to again, with its colour scheme (the scheme or the
    /// theme's files changed); while a switch of that mode waits, the theme it switches to, and
    /// this one again if the switch fails. While that theme can't be loaded, Lodestar's own
    /// theme is drawn in its place, as at start, and the choice stays saved: a change to
    /// something else never swaps a broken theme for Lodestar.
    pub fn reshow_theme(&mut self, part: Part) {
        if self.theme_loads.switching_to(part).is_some() {
            self.reshow_if_switch_fails(part);
            return self.ask_again(part);
        }
        let (saved, id) = self.saved(part);
        let asked = builtin::current_key(saved.trim()).to_string();
        let listed = if asked.is_empty() { builtin::SOURCES[0].0 } else { &asked };
        match self.themes.find_selected(listed, id).cloned() {
            Some(info) => self.load_theme(part, info, &asked, After::Show),
            None => {
                self.cancel_theme_load(part);
                self.land(part, Pending::new(&asked, &asked, After::Show), Err(format!("Theme “{asked}” not found")));
            }
        }
    }

    /// Ask again for the theme `part`'s mode waits for, with the mode's colour scheme now and
    /// the theme's files now.
    fn ask_again(&mut self, part: Part) {
        let Some(mut pending) = self.theme_loads.slot(part).take() else { return };
        match self.themes.find(&pending.key).cloned() {
            Some(info) => {
                pending.key.clone_from(&info.key);
                self.load(part, info, pending);
            }
            None => {
                self.cancel_theme_load(part);
                let problem = format!("Theme “{}” not found", pending.asked);
                self.land(part, pending, Err(problem));
            }
        }
    }

    /// The colour scheme picked for `part`'s mode.
    fn scheme(&self, part: Part) -> Option<&str> {
        match part {
            Part::Desktop => self.config.desktop_color_scheme.as_deref(),
            Part::Controller => self.config.controller.color_scheme.as_deref(),
        }
    }

    /// Load listed theme `info` (asked for as `asked`) for `part`'s mode, in place of any load
    /// asked for it before, and then do `after` with it: a built-in at once, a user theme
    /// when the worker has read it.
    fn load_theme(&mut self, part: Part, info: ThemeInfo, asked: &str, after: After) {
        let pending = Pending::new(&info.key, asked, after);
        self.load(part, info, pending);
    }

    /// Load listed theme `info` for `part`'s mode and do what `pending` asks with it.
    fn load(&mut self, part: Part, info: ThemeInfo, pending: Pending) {
        if info.dir.is_none() {
            self.cancel_theme_load(part);
            let theme = load_info(&info, self.scheme(part));
            return self.land(part, pending, theme);
        }
        let scheme = self.scheme(part).map(str::to_string);
        *self.theme_loads.slot(part) = Some(pending);
        self.theme_loads.worker.load(part, info, scheme);
        self.poll_theme_loads();
    }

    /// Forget the load asked for `part`'s mode; it is dropped when it lands.
    fn cancel_theme_load(&mut self, part: Part) {
        *self.theme_loads.slot(part) = None;
        self.theme_loads.worker.cancel_load(part);
    }

    /// Show the themes that finished loading, and keep the looks read (every frame).
    pub(crate) fn poll_theme_loads(&mut self) {
        for landed in self.theme_loads.worker.take_landed() {
            match landed {
                Landed::Load { part, key, result } => {
                    let Some(pending) = self.theme_loads.slot(part).take() else { continue };
                    self.themes.note_load(&key, result.is_ok());
                    let result = result.map_err(|_| format!("Theme “{}” couldn't be loaded", pending.asked));
                    self.land(part, pending, result);
                }
                Landed::Look { key, generation, result } => {
                    self.themes.note_load(&key, result.is_ok());
                    if self.theme_loads.looking.get(&key).is_some_and(|asked| *asked <= generation) {
                        self.theme_loads.looking.remove(&key);
                    }
                    self.theme_loads.looks.insert(key, result.unwrap_or_else(|_| crate::theme::default_theme(None)));
                }
            }
        }
    }

    /// Read theme `key` as it looks without a colour scheme, for a preview (`take_look`): a
    /// user theme on the theme worker, a built-in at once. One that can't be read looks like
    /// Lodestar's own theme.
    pub fn request_look(&mut self, key: &str) {
        match self.themes.find(key).cloned() {
            Some(info) if info.dir.is_some() => {
                let generation = self.theme_loads.worker.look(info);
                self.theme_loads.looking.insert(key.to_string(), generation);
                self.poll_theme_loads();
            }
            info => {
                let theme = info.and_then(|i| load_info(&i, None).ok());
                self.theme_loads
                    .looks
                    .insert(key.to_string(), theme.unwrap_or_else(|| crate::theme::default_theme(None)));
            }
        }
    }

    /// A look of `key` was asked for and is still being read.
    pub fn looking(&self, key: &str) -> bool {
        self.theme_loads.looking.contains_key(key)
    }

    /// The look of `key` read since it was asked for, once.
    pub fn take_look(&mut self, key: &str) -> Option<Arc<Theme>> {
        self.theme_loads.looks.remove(key)
    }

    /// Drop the looks asked for and not taken: none of them lands any more.
    pub fn cancel_looks(&mut self) {
        self.theme_loads.worker.cancel_looks();
        self.theme_loads.looking.clear();
        self.theme_loads.looks.clear();
    }

    /// A theme is being loaded, or waits to be shown.
    pub(crate) fn theme_loads_pending(&self) -> bool {
        self.theme_loads.worker.pending()
    }

    /// Do what `pending` asked with `part`'s loaded theme, or with why it couldn't be loaded.
    fn land(&mut self, part: Part, pending: Pending, theme: Result<Arc<Theme>, String>) {
        let Pending { after, reshow_on_fail, .. } = pending;
        match (after, theme) {
            (After::Show, Ok(theme)) => self.show_theme(part, theme),
            (After::Show, Err(problem)) => {
                let theme = crate::theme::default_theme(self.scheme(part));
                self.notify_error(format!("{problem}, using {}", theme.key));
                self.draw_theme(part, theme);
                self.save_config();
            }
            (After::Switch(ticket, then), Ok(theme)) => {
                let name = theme.file.theme.name.clone();
                self.show_theme(part, theme);
                self.theme_loads.ended(ticket, Ok(()));
                match then {
                    Then::Say(text) => self.notify(text),
                    Then::OpenControllerMode => {
                        self.notify(format!("Controller mode uses “{name}” now"));
                        self.switch_mode(Mode::Controller);
                    }
                    Then::Quiet | Then::RestoreOnFail(_) => {}
                }
            }
            (After::Switch(ticket, then), Err(problem)) => {
                self.notify_error(problem.clone());
                self.theme_loads.ended(ticket, Err(problem));
                if let Then::RestoreOnFail(before) = then {
                    self.draw_theme(part, before);
                }
                if reshow_on_fail {
                    self.reshow_theme(part);
                }
            }
            (After::Draw, Ok(theme)) => self.draw_theme(part, theme),
            (After::Draw, Err(_)) => self.draw_theme(part, crate::theme::default_theme(self.scheme(part))),
        }
    }

    /// Show `theme` in `part`'s mode and save it as that mode's choice, its key and its
    /// identity.
    fn show_theme(&mut self, part: Part, theme: Arc<Theme>) {
        let key = theme.key.clone();
        let id = self.themes.list().iter().find(|i| i.key == key).map(|i| i.identity.clone()).unwrap_or_default();
        match part {
            Part::Desktop => (self.config.desktop_theme, self.config.desktop_theme_id) = (key, id),
            Part::Controller => (self.config.controller.theme, self.config.controller.theme_id) = (key, id),
        }
        self.draw_theme(part, theme);
        self.save_config();
    }

    /// `part`'s saved choice: the theme's key and the identity saved with it.
    fn saved(&self, part: Part) -> (&str, &str) {
        match part {
            Part::Desktop => (&self.config.desktop_theme, &self.config.desktop_theme_id),
            Part::Controller => (&self.config.controller.theme, &self.config.controller.theme_id),
        }
    }

    /// The theme `part`'s mode draws.
    fn drawn(&self, part: Part) -> &Arc<Theme> {
        match part {
            Part::Desktop => &self.desktop_theme,
            Part::Controller => &self.controller_theme,
        }
    }

    /// The key of the theme `part`'s mode keeps drawing when the switch it waits for fails.
    fn kept_on_fail(&self, part: Part) -> Option<&str> {
        match &self.theme_loads.waiting(part)?.after {
            After::Switch(_, Then::RestoreOnFail(before)) => Some(&before.key),
            After::Switch(..) => Some(&self.drawn(part).key),
            After::Show | After::Draw => None,
        }
    }

    /// When the switch `part`'s mode waits for fails, load the theme the mode is set to again.
    fn reshow_if_switch_fails(&mut self, part: Part) {
        if let Some(pending) = self.theme_loads.slot(part) {
            pending.reshow_on_fail = true;
        }
    }

    /// Draw `part`'s mode with `theme`, leaving the saved choice as it is.
    fn draw_theme(&mut self, part: Part, theme: Arc<Theme>) {
        match part {
            Part::Desktop => {
                self.desktop_theme = theme;
                self.style_generation += 1;
            }
            Part::Controller => {
                self.controller_theme = theme;
                self.theme_loads.controller_drawn = true;
            }
        }
    }

    /// The key of the theme `part`'s mode shows, as the theme list knows it (the pickers mark
    /// it chosen): the saved choice, also when it was saved under a theme's older name or in
    /// other case ("Playnite Classic", "meridian"). While that names no installed theme, or
    /// one that fails to load, Lodestar's own theme, which is drawn in its place. Never the
    /// theme a live preview shows.
    pub fn theme_key(&self, part: Part) -> &str {
        match self.set_to(part) {
            Some(key) if !self.themes.failed_to_load(key) => key,
            _ => crate::theme::builtin::SOURCES[0].0,
        }
    }

    /// The identity of the controller theme drawn, which the player's choices for it are kept
    /// by (`ControllerConfig::theme_choices`). None for a theme the list doesn't hold (the
    /// creator's test run).
    pub fn controller_identity(&self) -> Option<&str> {
        self.identity_of(&self.controller_theme)
    }

    /// The identity of the desktop theme drawn, for `DesktopConfig::theme_choices`.
    pub fn desktop_identity(&self) -> Option<&str> {
        self.identity_of(&self.desktop_theme)
    }

    fn identity_of(&self, theme: &Theme) -> Option<&str> {
        self.themes.list().iter().find(|i| i.key == theme.key).map(|i| i.identity.as_str())
    }

    /// The player's "Game background" for the controller theme drawn.
    pub fn game_background(&self) -> crate::config::GameBackground {
        self.controller_identity().map(|id| self.config.controller.game_background(id)).unwrap_or_default()
    }

    /// The listed theme `part`'s mode is set to, also when it fails to load (None: the saved
    /// choice names no installed theme). Removing, deleting and reloading a theme go by this.
    fn set_to(&self, part: Part) -> Option<&str> {
        let (saved, id) = self.saved(part);
        self.themes.find_selected(saved, id).map(|i| i.key.as_str())
    }

    /// Whether either mode is set to theme `key`.
    pub fn uses_theme(&self, key: &str) -> bool {
        [Part::Desktop, Part::Controller].into_iter().any(|p| self.set_to(p) == Some(key))
    }

    /// Before theme `key` goes: a switch to it waiting to be read is dropped (a live preview
    /// it ended is put back), and each mode set to it switches to Lodestar's own theme, so
    /// nothing is left pointing at a folder that is gone.
    pub fn leave_theme(&mut self, key: &str) {
        for part in [Part::Desktop, Part::Controller] {
            if self.theme_loads.switching_to(part) == Some(key) {
                if let Some(Pending { after: After::Switch(_, Then::RestoreOnFail(before)), .. }) =
                    self.theme_loads.slot(part).take()
                {
                    self.draw_theme(part, before);
                }
                self.cancel_theme_load(part);
            }
            if self.set_to(part) == Some(key) {
                self.use_theme(part, "Lodestar");
            }
        }
    }

    /// Theme `key`'s files were saved (the theme creator): each mode drawing it draws them, with
    /// its colour scheme, and the saved choices stay as they are. While a load of a mode waits,
    /// a save of the theme it loads is read again, also before that theme is drawn, and a save
    /// of the theme a failing switch would leave drawn is read when the switch fails.
    pub fn reload_drawn(&mut self, key: &str) {
        for part in [Part::Desktop, Part::Controller] {
            match self.theme_loads.waiting(part).map(|p| p.key == key) {
                Some(true) => self.ask_again(part),
                Some(false) if self.kept_on_fail(part) == Some(key) => self.reshow_if_switch_fails(part),
                Some(false) => {}
                None if self.drawn(part).key != key => {}
                None => match self.themes.find(key).cloned() {
                    Some(info) => self.load_theme(part, info, key, After::Draw),
                    None => {
                        self.cancel_theme_load(part);
                        let pending = Pending::new(key, key, After::Draw);
                        self.land(part, pending, Err(format!("Theme “{key}” not found")));
                    }
                },
            }
        }
    }

    /// Theme `key`'s files changed (installed again, options rebuilt): each mode set to it
    /// loads it again, so the change shows at once. When it no longer loads, the mode stays
    /// set to it (`reshow_theme`). While a switch of a mode waits, a change to the theme it
    /// switches to is read again, and a change to the theme the mode is set to is read if the
    /// switch fails.
    pub fn reload_theme(&mut self, key: &str) {
        for part in [Part::Desktop, Part::Controller] {
            match self.theme_loads.switching_to(part) {
                Some(to) if to == key => self.ask_again(part),
                Some(_) if self.set_to(part) == Some(key) => self.reshow_if_switch_fails(part),
                Some(_) => {}
                None if self.set_to(part) == Some(key) => self.reshow_theme(part),
                None => {}
            }
        }
    }
}

/// Point a saved choice (a theme's `key` and the identity `id` saved with it) at the installed
/// theme it names (`ThemeManager::find_selected`), in memory: `id` becomes that theme's
/// identity, and `key` its folder's key when only the identity names it (the folder was
/// renamed). A choice that names no theme is left as it is. Nothing is written here:
/// config.toml has it from the next save on.
pub(crate) fn resolve_saved(themes: &ThemeManager, key: &mut String, id: &mut String) {
    let Some(info) = themes.find_selected(key, id) else { return };
    if themes.find(key).is_none() {
        *key = info.key.clone();
    }
    *id = info.identity.clone();
}

/// A theme worker thread whose loads wait until the test lets each one go, so a test sees what
/// is drawn meanwhile.
#[cfg(test)]
pub(crate) struct HeldLoads {
    started: crossbeam_channel::Receiver<String>,
    go: crossbeam_channel::Sender<()>,
    /// Times the worker asked for a frame.
    pub(crate) woken: Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(test)]
use crate::theme::worker::BACKSTOP;

#[cfg(test)]
impl HeldLoads {
    /// The key of the next load the worker starts.
    pub(crate) fn started(&self) -> String {
        self.started.recv_timeout(BACKSTOP).expect("a theme load started")
    }

    /// No load started that the test hasn't seen.
    pub(crate) fn none_started(&self) -> bool {
        self.started.is_empty()
    }

    /// Let one load finish.
    pub(crate) fn release(&self) {
        self.go.send(()).unwrap();
    }

    pub(crate) fn woken(&self) -> usize {
        self.woken.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
impl AppState {
    /// Load themes on a worker thread through `loader`. The count of the frames it asked for.
    pub(crate) fn load_themes_with(
        &mut self,
        loader: crate::theme::worker::Loader,
    ) -> Arc<std::sync::atomic::AtomicUsize> {
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woken.clone();
        let waker = Box::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        self.theme_loads = ThemeLoads::new(Worker::thread(loader, waker));
        woken
    }

    /// Load themes on a worker thread that holds each load until `HeldLoads::release`.
    pub(crate) fn hold_theme_loads(&mut self) -> HeldLoads {
        let (started_tx, started) = crossbeam_channel::unbounded();
        let (go, go_rx) = crossbeam_channel::unbounded::<()>();
        let woken = self.load_themes_with(Box::new(move |info, scheme| {
            let _ = started_tx.send(info.key.clone());
            go_rx.recv_timeout(BACKSTOP).map_err(|_| "held past the backstop".to_string())?;
            load_info(info, scheme)
        }));
        HeldLoads { started, go, woken }
    }

    /// Wait until every theme load landed and was shown.
    pub(crate) fn settle_theme_loads(&mut self) {
        assert!(self.poll_until(BACKSTOP, |st| !st.theme_loads_pending()), "the theme loads landed");
    }
}
