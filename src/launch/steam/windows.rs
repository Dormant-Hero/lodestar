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
//! windows now.

use crate::launch::SteamStep;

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
    /// The updater's window.
    pub update: bool,
    /// Steam needs the player: nothing is hidden.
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
            update: step == Some(SteamStep::Updating),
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
        let hides = |step, started| {
            let h = Harmless::now(step, started);
            assert!(!h.hides(Kind::Other));
            (h.hides(Kind::Launching), h.hides(Kind::Main))
        };
        assert_eq!(hides(None, false), (true, false), "Steam starts, or wants a sign-in: only Launching");
        assert_eq!(hides(Some(SteamStep::Setup), false), (true, false));
        assert_eq!(hides(Some(SteamStep::Shaders(Some(3))), false), (true, true));
        assert_eq!(hides(Some(SteamStep::Shaders(None)), true), (true, false), "the game runs");
        assert_eq!(hides(Some(SteamStep::Updating), false), (true, true));
        assert_eq!(hides(Some(SteamStep::Asks(crate::launch::SteamAsk::Licence)), false), (false, false));
        assert_eq!(hides(Some(SteamStep::Failed(18)), false), (false, false));
    }
}
