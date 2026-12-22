//! Settings → General → Startup: Lodestar in the app menu, for the AppImage (app_menu_app.rs).

use super::*;
use crate::app_menu::State;
use crate::app_menu_app::{self, ADD, ADD_THIS, CHANGED, Do, IN_MENU, Outcome, REMOVE, WHY};

/// Nothing when Lodestar doesn't run from an AppImage. `looked`: the menu was looked at since
/// Settings opened.
pub(super) fn block(ui: &mut Ui, st: &mut AppState, looked: &mut bool, pal: &Pal) {
    let Some(shown) = st.app_menu() else { return };
    if !*looked {
        *looked = true;
        st.look_at_app_menu();
    }
    let Some(state) = &shown.state else { return };
    let mut click = None;
    let mut button = |ui: &mut Ui, label: &str, what: Do| {
        if ui.add_enabled(!shown.busy, egui::Button::new(label)).clicked() {
            click = Some(what);
        }
    };
    ui.add_space(6.0);
    match state {
        State::Missing => {
            button(ui, ADD, Do::Add);
            hint_text(ui, WHY, pal);
        }
        State::Ours(starts) => {
            let other = (Some(starts) != st.app_menu.appimage.as_ref()).then(|| st.tilde(starts));
            ui.horizontal_wrapped(|ui| {
                if other.is_some() {
                    button(ui, ADD_THIS, Do::Add);
                } else {
                    ui.label(IN_MENU);
                }
                button(ui, REMOVE, Do::Remove);
            });
            if let Some(path) = other {
                hint_text(ui, &app_menu_app::starts_other(&path), pal);
            }
        }
        State::Changed => {
            button(ui, REMOVE, Do::Remove);
            hint_text(ui, CHANGED, pal);
        }
        State::Theirs(file) => hint_text(ui, &app_menu_app::theirs(&st.tilde(file)), pal),
    }
    if let Some(text) = shown.last_text() {
        let failed = matches!(shown.last, Some(Outcome::Failed(_)));
        ui.label(RichText::new(text).size(12.0).color(if failed { pal.danger } else { pal.dim }));
    }
    if st.app_icon.test_home {
        hint_text(ui, "Test home in use (LODESTAR_HOME): the app menu here is the test home's.", pal);
    }
    if let Some(what) = click {
        st.change_app_menu(what);
    }
}
