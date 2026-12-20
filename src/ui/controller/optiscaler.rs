//! OptiScaler in controller mode (the work is `optiscaler_app.rs`'s): the game menu's
//! "OptiScaler" line and its side menu (what is in place, Turn off with a centred confirm),
//! and the question before a launch whose OptiScaler files changed. Turning it on stays a
//! desktop-mode step: it opens a long warning and a list of the game's files to agree to.

use super::*;
use crate::optiscaler_app::Answer;

/// The game menu's value.
pub(super) fn menu_value(st: &AppState, id: GameId) -> &'static str {
    if st.optiscaler.busy.is_some_and(|(b, _)| b == id) {
        "Working…"
    } else if st.opti_on(id) {
        if crate::optiscaler::launch_check(&st.paths.data_dir, id).is_some() { "Needs attention" } else { "On" }
    } else {
        "Off"
    }
}

impl ControllerUi {
    pub(super) fn open_optiscaler(&mut self, st: &mut AppState, id: GameId, now: f64) {
        let m = Menu::new(MenuKind::OptiScaler(id), "OptiScaler", Self::optiscaler_items(st, id), now)
            .with_subtitle(crate::ui::game_name(st, id))
            .wide();
        self.menus.push(m);
    }

    pub(super) fn optiscaler_items(st: &AppState, id: GameId) -> Vec<Item> {
        let mut v = vec![Item::info("OptiScaler (experimental)", crate::optiscaler::WHAT)];
        if let Some((_, b)) = st.optiscaler.busy.filter(|(g, _)| *g == id) {
            v.push(Item::info("Working", b.label()));
            return v;
        }
        if let Some((_, r)) = st.optiscaler.outcome.as_ref().filter(|(g, _)| *g == id) {
            match r {
                Ok(t) => v.push(Item::info("Done", t.clone())),
                Err(t) => v.push(Item::info("Not done", t.clone())),
            }
        }
        match crate::optiscaler::store(&st.paths.data_dir, id).installed() {
            Some(j) => {
                let dll = j.meta.get("dll").cloned().unwrap_or_default();
                let ver = j.meta.get("version").cloned().unwrap_or_default();
                let state = crate::optiscaler::launch_check(&st.paths.data_dir, id)
                    .unwrap_or_else(|| "All its files are as Lodestar put them.".into());
                v.push(Item::info(format!("On · OptiScaler {ver} as {dll}"), state));
                let steam = st
                    .library
                    .get(id)
                    .and_then(|g| crate::launch::resolve(g).ok())
                    .is_some_and(|r| r.steam_string.is_some());
                if steam {
                    v.push(Item::info(
                        "Steam",
                        "Steam starts this game, so OptiScaler only loads once a line is in the game's launch options \
                         in Steam. Desktop mode shows the line: right-click the game → OptiScaler…",
                    ));
                }
                v.push(Item::action("Turn off", Act::AskOptiOff(id)).danger());
                v.push(Item::info(
                    "Settings",
                    "The upscaler, FSR 4 and frame generation are set in desktop mode: right-click the game → OptiScaler…",
                ));
            }
            None if st.opti_on(id) => {
                let why = crate::optiscaler::launch_check(&st.paths.data_dir, id).unwrap_or_default();
                v.push(Item::info("Needs attention", why));
                v.push(Item::action("Turn off", Act::AskOptiOff(id)).danger());
            }
            None => {
                v.push(Item::info(
                    "Off",
                    "Turning it on changes the game's files and can get an account banned in games with anti-cheat, \
                     so it is done in desktop mode, where Lodestar shows the warning and every file it will change: \
                     right-click the game → OptiScaler…",
                ));
                v.push(Item::action("Switch to desktop mode", Act::SwitchDesktop));
            }
        }
        v
    }

    /// Turn off: a centred question first (Cancel selected).
    pub(super) fn ask_opti_off(&mut self, id: GameId, now: f64) {
        let mut m = Menu::new(
            MenuKind::OptiOff(id),
            "Turn OptiScaler off?",
            vec![
                Item::info(
                    "Turn off",
                    "Lodestar takes OptiScaler out and puts the game's folder back as it was. Your settings are kept.",
                ),
                Item::action("Turn off", Act::OptiOff(id)).danger(),
                Item::action("Cancel", Act::CloseMenu),
            ],
            now,
        )
        .centred();
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    pub(super) fn opti_off(&mut self, st: &mut AppState, id: GameId) {
        if self.menus.last().is_some_and(|m| m.kind == MenuKind::OptiOff(id)) {
            self.menus.pop();
        }
        st.opti_turn_off(id);
    }

    /// The launch question's answer.
    pub(super) fn opti_answer(&mut self, st: &mut AppState, a: Answer) {
        self.menus.retain(|m| !matches!(m.kind, MenuKind::OptiAsk(_)));
        st.opti_answer(a);
    }

    /// Per frame: the launch question appears when a launch waits on it, and the menus showing
    /// OptiScaler follow the thread's answers.
    pub(super) fn refresh_optiscaler(&mut self, st: &AppState, now: f64) {
        match &st.optiscaler.ask {
            Some(ask) if !self.menus.iter().any(|m| m.kind == MenuKind::OptiAsk(ask.id)) => {
                let mut items = vec![Item::info(crate::ui::game_name(st, ask.id), ask.why.clone())];
                let title = if ask.kind.can_fix() {
                    items.push(Item::action("Reinstall and play", Act::OptiAnswer(Answer::Reinstall)));
                    items.push(Item::action("Play without it", Act::OptiAnswer(Answer::PlayWithout)));
                    "OptiScaler changed"
                } else {
                    items.push(Item::action("Play anyway", Act::OptiAnswer(Answer::PlayAnyway)));
                    "OptiScaler"
                };
                items.push(Item::action("Cancel", Act::OptiAnswer(Answer::Cancel)));
                let mut m = Menu::new(MenuKind::OptiAsk(ask.id), title, items, now).centred();
                m.select_act(&Act::OptiAnswer(Answer::Cancel));
                self.menus.push(m);
            }
            None => self.menus.retain(|m| !matches!(m.kind, MenuKind::OptiAsk(_))),
            _ => {}
        }
        let shows = |k: &MenuKind| matches!(k, MenuKind::OptiScaler(_) | MenuKind::GameOptions(_));
        if !self.menus.iter().any(|m| shows(&m.kind)) {
            return;
        }
        let o = &st.optiscaler;
        let sig = hash_of((o.busy.map(|(id, b)| (id, b as u8)), &o.outcome, o.survey.as_ref().map(|(id, _)| *id)));
        if self.opti_sig == sig {
            return;
        }
        self.opti_sig = sig;
        let ids: Vec<(bool, GameId)> = self
            .menus
            .iter()
            .filter_map(|m| match m.kind {
                MenuKind::OptiScaler(id) => Some((true, id)),
                MenuKind::GameOptions(id) => Some((false, id)),
                _ => None,
            })
            .collect();
        for (own, id) in ids {
            if own {
                let items = Self::optiscaler_items(st, id);
                for m in self.menus.iter_mut().filter(|m| m.kind == MenuKind::OptiScaler(id)) {
                    m.replace_items(items.clone());
                }
            } else {
                self.refresh_game_options(st, id);
            }
        }
    }
}
