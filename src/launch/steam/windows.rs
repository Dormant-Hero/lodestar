//! Steam's windows while it starts a game: which are known to be harmless and may stay out of
//! sight, and when.
//!
//! * "Launching…" ([`Kind::Launching`]): the small window with the game's picture, its name and an
//!   "Open Steam" button. Steam never asks anything in it (its interface's own code: questions
//!   are windows of their own, or shown in the main window).
//! * Steam's main window ([`Kind::Main`]), only while Steam updates itself (its updater's small
//!   window has the same title) or processes the game's shaders (Steam opens it to show that).
//! * Every other window ([`Kind::Other`]: signing in, a question, an error, an agreement, a chat,
//!   one Lodestar doesn't know) is left alone.
//!
//! What Steam does comes from its logs ([`super::logs`]); [`Harmless`] is what that means for its
//! windows now. [`Rules`] applies it to the windows of an X11 display (`super::x11`); KWin's
//! script (`super::quiet`, `quiet.js`) follows the same rules.

use crate::launch::SteamStep;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A window of the Steam client, by its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Launching,
    Main,
    Other,
}

/// The title of the "Launching…" window in each of Steam's languages
/// (`GameAction_LaunchingDialog_Title` in `steamui/localization`, December 2026).
pub const LAUNCHING: &[&str] = &[
    "جارٍ التشغيل...",        // arabic
    "Iniciando...",          // brazilian, latam, spanish
    "Пускане…",              // bulgarian
    "Spouštění...",          // czech
    "Starter...",            // danish
    "Wordt gestart ...",     // dutch
    "Launching...",          // english
    "Käynnistetään...",      // finnish
    "Lancement…",            // french
    "Wird gestartet\u{a0}…", // german
    "Γίνεται εκκίνηση…",     // greek
    "Indítás...",            // hungarian
    "Meluncurkan...",        // indonesian
    "Avvio in corso...",     // italian
    "起動中...",             // japanese
    "실행 중...",            // koreana
    "Starter …",             // norwegian
    "Uruchamianie…",         // polish
    "A iniciar...",          // portuguese
    "Se lansează...",        // romanian
    "Запуск...",             // russian, ukrainian
    "启动中...",             // schinese
    "Startar ...",           // swedish
    "正在啟動…",             // tchinese
    "กำลังเปิด...",            // thai
    "Başlatılıyor...",       // turkish
    "Đang khởi động...",     // vietnamese
];

/// The title of Steam's main window, and of its updater's (`WindowName_SteamDesktop`; the second
/// is Steam China's).
pub const MAIN: &[&str] = &["Steam", "蒸汽平台"];

/// The kind of a window of Steam's titled `title`.
pub fn kind(title: &str) -> Kind {
    if LAUNCHING.contains(&title) {
        Kind::Launching
    } else if MAIN.contains(&title) {
        Kind::Main
    } else {
        Kind::Other
    }
}

/// Which of Steam's windows are harmless now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Harmless {
    pub launching: bool,
    /// The main window, for the game's shaders.
    pub main: bool,
    /// Steam's log says it is at the shaders (its interface may have said so first).
    pub step: bool,
    /// The updater's window.
    pub update: bool,
    /// The game hasn't started: a main window opening may be one of these two a moment before
    /// Steam's log says so.
    pub wait: bool,
    /// Steam needs the player: a window coming back up is meant to.
    pub asks: bool,
}

impl Harmless {
    /// While Steam is at `step` (`logs::Launch::shown`); `started`: the game runs.
    pub fn now(step: Option<SteamStep>, started: bool) -> Harmless {
        let step = step.filter(|_| !started);
        if step.is_some_and(|s| s.needs_player()) {
            return Harmless { asks: true, ..Default::default() };
        }
        Harmless {
            launching: true,
            main: matches!(step, Some(SteamStep::Shaders(_))),
            step: matches!(step, Some(SteamStep::Shaders(_))),
            update: step == Some(SteamStep::Updating),
            wait: !started,
            asks: false,
        }
    }

    pub fn hides(&self, kind: Kind) -> bool {
        match kind {
            Kind::Launching => self.launching,
            Kind::Main => self.main || self.update,
            Kind::Other => false,
        }
    }

    /// Steam's interface said that it begins with the shaders, its log not yet: a main window that
    /// opens later than [`SOON`] after the first may still be shown for them.
    fn log_to_come(&self) -> bool {
        self.main && !self.step
    }

    /// For KWin's script: a letter for each that is on.
    pub fn letters(&self) -> String {
        let all = [
            (self.launching, 'l'),
            (self.main, 'm'),
            (self.step, 's'),
            (self.update, 'u'),
            (self.wait, 'w'),
            (self.asks, 'a'),
        ];
        all.iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect()
    }
}

/// How long after a window opened Steam's log may still say it is harmless.
pub const LATE: Duration = Duration::from_millis(1000);
/// How long Steam's log may take to say why its main window opened or came back up. Without a
/// word from it, the player opened it.
pub const WAIT: Duration = Duration::from_millis(250);
/// Steam shows its main window for the shaders right as its logs say it begins with them (its
/// interface does both at once, without a timer; console_log can be later: counted from either).
/// One that opens or comes back up later than this is taken for the player's and left up, even if
/// Steam was only slow: better Steam's window once too often than a click undone.
pub const SOON: Duration = Duration::from_millis(500);

/// What to do about a window (its X11 id).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Minimise(u32),
    /// It turned out not to be harmless.
    Restore(u32),
    /// Minimised by these rules, it is back up by other means.
    Back(u32),
    /// The player opened Steam: nothing more is hidden for this launch.
    Opened,
}

#[derive(Clone, Copy, Debug)]
struct Win {
    kind: Kind,
    opened: Instant,
    minimised: bool,
    /// Minimised by these rules, and whether as the updater's window.
    ours: Option<bool>,
    /// Minimised by these rules until Steam asked the player something.
    asked: bool,
    /// Came back up, and Steam's log hasn't said why ([`WAIT`]).
    raised: Option<Instant>,
}

/// Steam itself showed its main window at `at`, for the shaders: `said` is when its logs first and
/// last said it begins with them (until [`SOON`] after, from [`WAIT`] before).
fn for_the_shaders(said: Option<(Instant, Instant)>, at: Instant) -> bool {
    let near = |said: Instant| at + WAIT >= said && at <= said + SOON;
    said.is_some_and(|(first, last)| near(first) || near(last))
}

/// The rules for one launch's windows (see the module docs), fed with what happens to them.
#[derive(Debug, Default)]
pub struct Rules {
    now: Harmless,
    /// When Steam's logs first and last said that it begins with the shaders.
    shaders: Option<(Instant, Instant)>,
    /// When the updater was done: a window of it still there then says something else.
    update_over: Option<Instant>,
    windows: HashMap<u32, Win>,
    off: bool,
    /// What was decided and why, for Lodestar's log (as `quiet.js` does).
    notes: Vec<String>,
}

impl Rules {
    /// The decisions since the last look, a line each: the kind of window, never its title.
    pub fn notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    fn note(&mut self, kind: Kind, what: &str) {
        let name = match kind {
            Kind::Launching => "the Launching window",
            Kind::Main => "Steam's main window",
            Kind::Other => "another window of Steam's",
        };
        self.notes.push(format!("{name} {what}"));
    }

    /// Minimised `after` it opened.
    fn note_hidden(&mut self, kind: Kind, again: bool, after: Duration) {
        let why = match kind {
            Kind::Launching => "",
            _ if self.now.update => " (Steam updates itself)",
            _ => " (the game's shaders)",
        };
        let hidden = if again { "hidden again" } else { "hidden" };
        self.note(kind, &format!("{hidden}, {} ms after it opened{why}", after.as_millis()));
    }

    fn note_opened(&mut self, kind: Kind) {
        self.note(kind, "came back up: taken for the player's, nothing more is hidden");
    }

    /// What is harmless changed.
    pub fn set(&mut self, now: Harmless, at: Instant) -> Vec<Do> {
        let was = std::mem::replace(&mut self.now, now);
        if now.main && !was.main {
            self.shaders = Some((at, at));
        } else if now.step && !was.step {
            self.shaders = self.shaders.map(|(first, _)| (first, at));
        }
        if was.update && !now.update {
            self.update_over = Some(at);
        }
        if self.off {
            return vec![];
        }
        let mut out = vec![];
        let shaders = self.shaders;
        let mut hidden = vec![];
        for (id, w) in &mut self.windows {
            let late = match w.kind {
                Kind::Main if now.main => for_the_shaders(shaders, w.opened),
                _ => at.saturating_duration_since(w.opened) < LATE,
            };
            // Main windows only for the shaders they came up for: Steam's log may still be to come.
            let harmless = |t| now.hides(w.kind) && (!now.main || for_the_shaders(shaders, t));
            if w.raised.is_some_and(|t| now.asks || harmless(t)) {
                w.raised = None;
                if now.asks {
                    out.extend(w.ours.take().map(|_| Do::Back(*id)));
                } else {
                    w.ours = Some(now.update);
                    out.push(Do::Minimise(*id));
                    hidden.push((w.kind, true, at.saturating_duration_since(w.opened)));
                    continue;
                }
            }
            let answered = w.asked && !now.asks;
            w.asked &= now.asks;
            if (late || answered) && !w.minimised && w.ours.is_none() && now.hides(w.kind) {
                w.ours = Some(now.update);
                out.push(Do::Minimise(*id));
                hidden.push((w.kind, answered, at.saturating_duration_since(w.opened)));
            }
        }
        for (kind, again, after) in hidden {
            self.note_hidden(kind, again, after);
        }
        out
    }

    /// Window `id` of Steam's is there: titled so and minimised or not. `new`: it opened just
    /// now (those there at the launch's start are left as they are).
    pub fn window(&mut self, id: u32, kind: Kind, minimised: bool, new: bool, at: Instant) -> Vec<Do> {
        let now = self.now;
        let opened = if new { at } else { at.checked_sub(LATE).unwrap_or(at) };
        let known = self.windows.contains_key(&id);
        let blank = Win { kind, opened, minimised, ours: None, asked: false, raised: None };
        let w = self.windows.entry(id).or_insert(blank);
        let was = std::mem::replace(w, Win { kind, minimised, ..*w });
        let up = known && was.minimised && !minimised;
        if minimised || kind == Kind::Other {
            w.raised = None;
        }
        if self.off {
            let back = up && w.ours.take().is_some();
            return if back { vec![Do::Back(id)] } else { vec![] };
        }
        if w.ours.is_some() && kind == Kind::Other {
            w.ours = None;
            self.note(kind, "back up: it took another title");
            return vec![Do::Restore(id)];
        }
        let age = at.saturating_duration_since(w.opened);
        if up {
            // Back up: Steam's question, a window restored above, Steam itself, or the player.
            let mut out: Vec<Do> = w.ours.map(|_| Do::Back(id)).into_iter().collect();
            if now.asks || kind == Kind::Other {
                w.asked = now.asks && !out.is_empty();
                w.ours = None;
                if now.asks {
                    self.note(kind, "came back up: Steam needs the player");
                }
                return out;
            }
            // By Steam itself: right after it opened (nobody clicks that fast), or for the
            // shaders. It may do so more than once.
            let shaders = kind == Kind::Main && now.main && for_the_shaders(self.shaders, at);
            if now.hides(kind) && (shaders || at <= w.opened + SOON) {
                w.ours = Some(now.update);
                self.note_hidden(kind, true, age);
                return vec![Do::Minimise(id)];
            }
            if kind == Kind::Main && now.wait && (!now.hides(kind) || now.log_to_come()) {
                w.raised = Some(at);
                return vec![];
            }
            w.ours = None;
            self.off = true;
            self.note_opened(kind);
            out.push(Do::Opened);
            return out;
        }
        let fresh = !known || was.kind != kind;
        if !fresh || minimised || w.ours.is_some() || age >= LATE {
            return vec![];
        }
        let early = kind == Kind::Main && now.main && !for_the_shaders(self.shaders, w.opened);
        if early && !now.log_to_come() {
            self.note(kind, "left up: it opened too long after the shaders began, so the player did");
            return vec![];
        }
        if now.hides(kind) && !early {
            w.ours = Some(now.update);
            self.note_hidden(kind, false, age);
            return vec![Do::Minimise(id)];
        }
        let left = match kind {
            _ if now.asks => "left up: Steam asks something",
            Kind::Main if now.wait => "left up, unless Steam's logs say in a moment why it opened",
            _ => "left up: not one known to be harmless now",
        };
        self.note(kind, left);
        vec![]
    }

    /// Window `id` closed.
    pub fn closed(&mut self, id: u32) {
        self.windows.remove(&id);
    }

    /// When [`Rules::due`] has something to look at.
    pub fn next(&self) -> Option<Instant> {
        let raised = self.windows.values().filter_map(|w| w.raised).min().map(|t| t + WAIT);
        self.update_over.map(|t| t + LATE).into_iter().chain(raised).min()
    }

    /// The updater is done and its window should be gone: one still there is brought back. One
    /// that came back up without a word in Steam's log is the player's.
    pub fn due(&mut self, at: Instant) -> Vec<Do> {
        let mut out = vec![];
        let mut opened = None;
        for (id, w) in &mut self.windows {
            if w.raised.is_some_and(|t| at >= t + WAIT) {
                w.raised = None;
                out.extend(w.ours.take().map(|_| Do::Back(*id)));
                if !std::mem::replace(&mut self.off, true) {
                    out.push(Do::Opened);
                    opened = Some(w.kind);
                }
            }
        }
        if let Some(kind) = opened {
            self.note_opened(kind);
        }
        if self.update_over.is_none_or(|t| at < t + LATE) {
            return out;
        }
        self.update_over = None;
        let mut stayed = None;
        for (id, w) in &mut self.windows {
            if w.ours == Some(true) && !self.now.hides(w.kind) && !self.off {
                w.ours = None;
                // Its coming back isn't the player's doing.
                w.minimised = false;
                out.push(Do::Restore(*id));
                stayed = Some(w.kind);
            }
        }
        if let Some(kind) = stayed {
            self.note(kind, "back up: still there after Steam's update");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_titles_are_harmless() {
        assert_eq!(kind("Launching..."), Kind::Launching);
        assert_eq!(kind("Wird gestartet\u{a0}…"), Kind::Launching);
        assert_eq!(kind("起動中..."), Kind::Launching);
        assert_eq!(kind("Steam"), Kind::Main);
        for t in ["Sign in to Steam", "Steam - Error", "Friends List", "Metaphor: ReFantazio", "Launching", "", "steam"]
        {
            assert_eq!(kind(t), Kind::Other, "{t}");
        }
        let all: Vec<&str> = LAUNCHING.iter().chain(MAIN).copied().collect();
        assert!(all.iter().all(|t| !t.is_empty() && !t.contains(['"', '\\'])));
    }

    #[test]
    fn what_steam_does_says_which_windows_are_harmless() {
        let letters = |step, started| Harmless::now(step, started).letters();
        assert_eq!(letters(None, false), "lw", "Steam starts, or wants a sign-in: only Launching");
        assert_eq!(letters(Some(SteamStep::Setup), false), "lw");
        assert_eq!(letters(Some(SteamStep::Shaders(Some(3))), false), "lmsw");
        assert_eq!(letters(Some(SteamStep::Shaders(None)), true), "l", "the game runs");
        assert_eq!(letters(Some(SteamStep::Updating), false), "luw");
        assert_eq!(letters(Some(SteamStep::Asks(crate::launch::SteamAsk::Licence)), false), "a", "nothing hidden");
        assert_eq!(letters(Some(SteamStep::Failed(18)), false), "a");
        assert!(!Harmless::now(Some(SteamStep::Shaders(None)), false).hides(Kind::Other));
    }

    struct Test {
        r: Rules,
        t: Instant,
    }

    impl Test {
        fn new() -> Test {
            Test { r: Rules::default(), t: Instant::now() }
        }
        fn at(&self, ms: u64) -> Instant {
            self.t + Duration::from_millis(ms)
        }
        fn step(&mut self, ms: u64, step: Option<SteamStep>) -> Vec<Do> {
            let at = self.at(ms);
            self.r.set(Harmless::now(step, false), at)
        }
        fn updating(&mut self, ms: u64, updating: bool) -> Vec<Do> {
            let at = self.at(ms);
            self.r.set(Harmless::now(updating.then_some(SteamStep::Updating), false), at)
        }
        fn win(&mut self, ms: u64, id: u32, title: &str, minimised: bool) -> Vec<Do> {
            let at = self.at(ms);
            self.r.window(id, kind(title), minimised, true, at)
        }
    }

    #[test]
    fn harmless_windows_go_as_they_open_and_no_others() {
        let mut t = Test::new();
        t.step(0, None);
        assert_eq!(t.win(10, 1, "Sign in to Steam", false), []);
        assert_eq!(t.win(20, 2, "Steam", false), [], "no reason known");
        t.step(5000, Some(SteamStep::Setup));
        assert_eq!(t.win(5100, 3, "Launching...", false), [Do::Minimise(3)]);
        assert_eq!(t.win(5110, 3, "Launching...", true), []);
        t.step(6000, Some(SteamStep::Shaders(None)));
        assert_eq!(t.win(6100, 4, "Steam", false), [Do::Minimise(4)]);
        assert_eq!(t.win(6200, 5, "Metaphor - Agreement", false), []);
        // Titled a moment after it opened; one that takes another title comes back.
        assert_eq!(t.win(7000, 6, "", false), []);
        assert_eq!(t.win(7050, 6, "Launching...", false), [Do::Minimise(6)]);
        t.win(7100, 6, "Launching...", true);
        assert_eq!(t.win(7200, 6, "Something went wrong", true), [Do::Restore(6)]);
        assert_eq!(t.win(7250, 6, "Something went wrong", false), [], "not the player's doing");
        assert_eq!(t.win(7300, 7, "Launching...", false), [Do::Minimise(7)], "still hiding");
    }

    #[test]
    fn steams_log_may_come_a_moment_after_the_window() {
        let mut t = Test::new();
        t.updating(0, false);
        assert_eq!(t.win(100, 1, "Steam", false), []);
        assert_eq!(t.updating(150, true), [Do::Minimise(1)]);
        t.win(160, 1, "Steam", true);
        // The updater is done, and its window closes: nothing left.
        assert_eq!(t.updating(9000, false), []);
        t.r.closed(1);
        assert_eq!(t.r.due(t.at(10_100)), []);
        // A library opened long before the shaders is not Steam's shader window.
        t.win(11_000, 2, "Steam", false);
        assert_eq!(t.step(20_000, Some(SteamStep::Shaders(None))), []);
    }

    #[test]
    fn an_updater_that_stays_after_an_error_comes_back() {
        let mut t = Test::new();
        t.updating(0, true);
        assert_eq!(t.win(100, 1, "Steam", false), [Do::Minimise(1)]);
        t.win(110, 1, "Steam", true);
        t.updating(5000, false);
        assert_eq!(t.r.due(t.at(5500)), []);
        assert_eq!(t.r.due(t.at(6000)), [Do::Restore(1)]);
        assert_eq!(t.win(6010, 1, "Steam", false), []);
        assert!(t.r.next().is_none());
    }

    #[test]
    fn a_window_the_player_opens_stays_open() {
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Shaders(None)));
        t.win(100, 1, "Steam", false);
        t.win(120, 1, "Steam", true);
        // Steam itself brings it up as the shaders begin, also twice.
        assert_eq!(t.win(300, 1, "Steam", false), [Do::Minimise(1)]);
        t.win(310, 1, "Steam", true);
        assert_eq!(t.win(400, 1, "Steam", false), [Do::Minimise(1)]);
        t.win(410, 1, "Steam", true);
        assert_eq!(t.win(700, 1, "Steam", false), [Do::Back(1), Do::Opened]);
        assert_eq!(t.win(2000, 2, "Launching...", false), [], "nothing more for this launch");
        // A window that was there before Play, minimised meanwhile, opened again.
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Setup));
        let at = t.at(0);
        assert_eq!(t.r.window(9, Kind::Main, false, false, at), []);
        t.win(500, 9, "Steam", true);
        assert_eq!(t.win(9000, 9, "Steam", false), [], "Steam's log may say why");
        assert_eq!(t.r.next(), Some(t.at(9250)));
        assert_eq!(t.r.due(t.at(9250)), [Do::Opened]);
        assert!(t.r.next().is_none());
        // Brought up for Steam's question: not the player's.
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Shaders(None)));
        t.win(100, 1, "Steam", false);
        t.win(120, 1, "Steam", true);
        let at = t.at(8000);
        t.r.set(Harmless { asks: true, ..Default::default() }, at);
        assert_eq!(t.win(8100, 1, "Steam", false), [Do::Back(1)]);
        assert_eq!(t.win(8200, 2, "Launching...", false), []);
        // Answered: Steam's shader window goes again.
        assert_eq!(t.step(10_000, Some(SteamStep::Shaders(None))), [Do::Minimise(1)]);
        assert_eq!(t.win(10_100, 3, "Launching...", false), [Do::Minimise(3)]);
    }

    /// Steam opens its main window right as its log says it begins with the shaders. One that comes
    /// later, or was there before, is the player's: the first click counts.
    #[test]
    fn a_window_the_player_opens_early_in_the_shaders_stays_open() {
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Shaders(None)));
        assert_eq!(t.win(600, 1, "Steam", false), []);
        assert_eq!(t.step(700, Some(SteamStep::Shaders(Some(50)))), [], "looked at again");
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Cloud));
        let at = t.at(0);
        t.r.window(9, Kind::Main, false, false, at);
        t.win(500, 9, "Steam", true);
        t.step(2000, Some(SteamStep::Shaders(None)));
        assert_eq!(t.win(2600, 9, "Steam", false), [Do::Opened]);
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Cloud));
        assert_eq!(t.win(1000, 1, "Steam", false), []);
        assert_eq!(t.step(1400, Some(SteamStep::Shaders(None))), []);
    }

    /// Steam's interface says so first, console_log up to a second later: counted from both.
    #[test]
    fn the_interface_may_say_so_before_the_log() {
        let interface = Harmless { main: true, step: false, ..Harmless::now(Some(SteamStep::Cloud), false) };
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Cloud));
        assert_eq!(t.r.set(interface, t.at(1000)), []);
        assert_eq!(t.win(1010, 1, "Steam", false), [Do::Minimise(1)]);
        t.win(1020, 1, "Steam", true);
        assert_eq!(t.step(1900, Some(SteamStep::Shaders(None))), []);
        assert_eq!(t.win(2200, 2, "Steam", false), [Do::Minimise(2)], "soon after console_log's");
        assert_eq!(t.win(2600, 3, "Steam", false), []);
    }

    /// Between the two lines, long after the first: Steam's when the log says so in a moment, else
    /// the player's, and then the log's line changes nothing.
    #[test]
    fn a_window_between_the_interface_and_the_log() {
        let interface = Harmless { main: true, step: false, ..Harmless::now(Some(SteamStep::Cloud), false) };
        for (log, steams) in [(900, true), (1100, false)] {
            let mut t = Test::new();
            t.r.set(interface, t.at(0));
            assert_eq!(t.win(700, 1, "Steam", false), []);
            assert_eq!(t.r.set(interface, t.at(710)), []);
            let hidden = if steams { vec![Do::Minimise(1)] } else { vec![] };
            assert_eq!(t.step(log, Some(SteamStep::Shaders(None))), hidden, "opened, the log at {log}");
            // One from before Play that comes back up.
            let mut t = Test::new();
            t.r.set(interface, t.at(0));
            let at = t.at(0);
            t.r.window(9, Kind::Main, true, false, at);
            assert_eq!(t.win(700, 9, "Steam", false), []);
            assert_eq!(t.r.set(interface, t.at(710)), []);
            assert_eq!(t.r.due(t.at(710)), []);
            if steams {
                assert_eq!(t.step(log, Some(SteamStep::Shaders(None))), [Do::Minimise(9)]);
                assert_eq!(t.r.due(t.at(1000)), []);
            } else {
                assert_eq!(t.r.due(t.at(950)), [Do::Opened]);
                assert_eq!(t.step(log, Some(SteamStep::Shaders(None))), []);
            }
        }
    }

    /// A library open before Play that Steam raises for its shaders, just before its log says so.
    #[test]
    fn steam_may_raise_its_window_a_moment_before_its_log_says_why() {
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Cloud));
        let at = t.at(0);
        t.r.window(9, Kind::Main, false, false, at);
        t.win(500, 9, "Steam", true);
        assert_eq!(t.win(3000, 9, "Steam", false), []);
        assert_eq!(t.step(3100, Some(SteamStep::Shaders(None))), [Do::Minimise(9)]);
        t.win(3110, 9, "Steam", true);
        assert_eq!(t.r.due(t.at(3300)), []);
        assert_eq!(t.win(5000, 9, "Steam", false), [Do::Back(9), Do::Opened], "long after");
    }

    #[test]
    fn each_decision_is_noted_once_without_the_title() {
        let mut t = Test::new();
        t.step(0, Some(SteamStep::Setup));
        t.win(10, 1, "Launching...", false);
        t.win(20, 1, "Launching...", true);
        t.win(30, 2, "Sign in to Steam", false);
        t.win(40, 2, "Sign in to Steam", false);
        let seen = [
            "the Launching window hidden, 0 ms after it opened",
            "another window of Steam's left up: not one known to be harmless now",
        ];
        assert_eq!(t.r.notes(), seen);
        t.win(1000, 3, "Steam", false);
        t.step(1100, Some(SteamStep::Shaders(None)));
        t.win(2000, 4, "Steam", false);
        t.win(2010, 1, "Launching...", false);
        let seen = [
            "Steam's main window left up, unless Steam's logs say in a moment why it opened",
            "Steam's main window hidden, 100 ms after it opened (the game's shaders)",
            "Steam's main window left up: it opened too long after the shaders began, so the player did",
            "the Launching window came back up: taken for the player's, nothing more is hidden",
        ];
        assert_eq!(t.r.notes(), seen);
        assert!(t.r.notes().is_empty());
    }

    /// Nobody clicks on a window that opened a moment ago: Steam brought it up again itself.
    #[test]
    fn steam_may_raise_a_window_right_after_opening_it() {
        for (step, title) in [(SteamStep::Setup, "Launching..."), (SteamStep::Updating, "Steam")] {
            let mut t = Test::new();
            t.step(0, Some(step));
            assert_eq!(t.win(5000, 1, title, false), [Do::Minimise(1)]);
            for ms in [5050, 5400] {
                t.win(ms - 10, 1, title, true);
                assert_eq!(t.win(ms, 1, title, false), [Do::Minimise(1)], "{title}");
            }
            t.win(5410, 1, title, true);
            assert_eq!(t.win(5600, 1, title, false), [Do::Back(1), Do::Opened], "{title}: the player's");
        }
    }
}
