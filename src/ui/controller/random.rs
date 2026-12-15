//! The Random button (the right stick pressed in, R on the keyboard): "Pick a random game?"
//! first, unless its "Don't ask again" (Settings → Input) is on. Menu → Library → Random game
//! picks without asking: choosing it there is asking already.

use super::menu::Setting;
use super::*;

/// What Settings → Input's switch says about the button, named for the device in use (the
/// pad's or the keyboard's, never both).
pub(super) fn random_button_help(st: &AppState) -> String {
    let prompts = st.prompts();
    let name = prompts.face(Button::R3).name;
    let button =
        if prompts.style.is_keyboard() { name.to_string() } else { format!("{name} (the right stick pressed in)") };
    format!("{button} picks a random game. On: it asks first.")
}

impl ControllerUi {
    /// The Random button was pressed on a library screen.
    pub(super) fn random_button(&mut self, st: &mut AppState, now: f64) {
        if !st.config.controller.random_asks {
            self.random_game(st, now);
            return;
        }
        let m = Menu::new(MenuKind::RandomAsk, "Pick a random game?", self.random_ask_items(st), now).centred();
        self.menus.push(m);
    }

    pub(super) fn random_ask_items(&self, st: &AppState) -> Vec<Item> {
        let from = if self.random_from_list() { "the list on screen" } else { "all your games" };
        let dont_ask = settings::on(!st.config.controller.random_asks);
        vec![
            Item::info(
                "Random game",
                format!("Lodestar picks a game from {from} and opens its page. Nothing starts until you press Play."),
            ),
            Item::action("Pick one", Act::RandomGame),
            Item::action("Cancel", Act::CloseMenu),
            Item::value("Don't ask again", dont_ask, Act::Setting(Setting::RandomAsks)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn setup() -> (tempfile::TempDir, AppState, ControllerUi) {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library.replace((1..=5).map(|i| Game { id: i, ..Game::blank(&format!("Game {i}")) }).collect());
        let mut ui = ControllerUi::new();
        ui.refresh_collections(&st.library);
        (dir, st, ui)
    }

    fn nav(ui: &mut ControllerUi, st: &mut AppState, navs: &[Nav]) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        for &n in navs {
            ui.handle_nav(st, n, screen, 1.0, (false, false));
            ui.refresh_list(&st.library);
        }
    }

    fn last_row(ui: &ControllerUi) -> (String, Option<String>) {
        let it = ui.menus.last().and_then(|m| m.items.last()).unwrap();
        (it.label.clone(), it.value.clone())
    }

    #[test]
    fn the_random_button_asks_until_told_not_to() {
        let (_d, mut st, mut ui) = setup();
        let start = ui.screen;
        assert!(st.config.controller.random_asks, "asks by default");
        nav(&mut ui, &mut st, &[Nav::Random]);
        assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::RandomAsk));
        assert_eq!(ui.menus.last().and_then(|m| m.selected_act()), Some(&Act::RandomGame), "Pick one first");
        assert_eq!(ui.screen, start, "nothing picked yet");
        // Cancel: nothing happens.
        nav(&mut ui, &mut st, &[Nav::Down, Nav::Accept]);
        assert!(ui.menus.is_empty());
        assert_eq!(ui.screen, start);
        // Pick one: a game's page.
        nav(&mut ui, &mut st, &[Nav::Random, Nav::Accept]);
        assert!(ui.menus.is_empty());
        assert_eq!(ui.screen, Screen::Details);
        // Don't ask again: the switch flips in the box and is saved.
        nav(&mut ui, &mut st, &[Nav::Random, Nav::Down, Nav::Down]);
        assert_eq!(last_row(&ui), ("Don't ask again".into(), Some("Off".into())));
        nav(&mut ui, &mut st, &[Nav::Accept]);
        assert_eq!(last_row(&ui), ("Don't ask again".into(), Some("On".into())));
        assert!(!st.config.controller.random_asks);
        assert!(!crate::config::Config::load(&st.paths).controller.random_asks, "saved");
        // The next press picks at once; Settings → Input turns the question on again.
        nav(&mut ui, &mut st, &[Nav::Back]);
        assert!(ui.menus.is_empty());
        let shown = ui.details.as_ref().map(|d| d.game);
        nav(&mut ui, &mut st, &[Nav::Random]);
        assert!(ui.menus.is_empty(), "no question");
        assert_ne!(ui.details.as_ref().map(|d| d.game), shown, "another game");
        let input = ControllerUi::settings_items(&st, 3);
        let row = input.iter().find(|i| i.act == Some(Act::Setting(Setting::RandomAsks))).unwrap();
        assert_eq!(row.value.as_deref(), Some("Off"));
    }

    #[test]
    fn the_random_button_waits_while_something_covers_the_library() {
        let (_d, mut st, mut ui) = setup();
        let start = ui.screen;
        st.config.controller.random_asks = false;
        nav(&mut ui, &mut st, &[Nav::Menu, Nav::Random]);
        assert_eq!(ui.menus.len(), 1, "the menu stays as it was");
        assert_eq!(ui.screen, start);
    }

    #[test]
    fn the_question_says_where_the_game_comes_from() {
        let (_d, st, mut ui) = setup();
        let text = |ui: &ControllerUi| ui.random_ask_items(&st)[0].value.clone().unwrap();
        assert!(text(&ui).contains("all your games"));
        // The switch's help names the pad's button only, never a key beside it.
        let help = random_button_help(&st);
        assert!(help.contains("(the right stick pressed in)") && !help.contains("keyboard"), "{help}");
        ui.enter_collection(&st.library, 0, 0.0);
        assert_eq!(ui.screen, Screen::Games);
        assert!(text(&ui).contains("the list on screen"));
    }
}
