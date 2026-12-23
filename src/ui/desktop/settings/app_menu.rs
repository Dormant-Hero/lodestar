//! Settings → General → Startup: Lodestar in the app menu, for the AppImage (app_menu_app.rs).

use super::rows;
use super::*;
use crate::app_menu::State;
use crate::app_menu_app::{self, CHANGED, Do, IN_MENU, Outcome, WHY};
use crate::ui::desktop::emulation_ui::row_separator;

/// The row's title.
const TITLE: &str = "Lodestar in the app menu";

/// What the row says under its title and the buttons it offers, right to left. `other`: where
/// Lodestar's own entry starts another copy (`~` for home), when it does; `file`: someone else's
/// entry, the same way.
fn plan(state: &State, other: Option<&str>, file: Option<&str>) -> (String, Vec<(&'static str, Do)>) {
    match state {
        State::Missing => (WHY.into(), vec![("Add", Do::Add)]),
        State::Ours(_) => match other {
            Some(path) => (app_menu_app::starts_other(path), vec![("Remove", Do::Remove), ("Use this copy", Do::Add)]),
            None => (IN_MENU.into(), vec![("Remove", Do::Remove)]),
        },
        State::Changed => (CHANGED.into(), vec![("Remove", Do::Remove)]),
        State::Theirs(_) => (app_menu_app::theirs(file.unwrap_or_default()), vec![]),
    }
}

/// Nothing when Lodestar doesn't run from an AppImage. `looked`: the menu was looked at since
/// Settings opened.
pub(super) fn block(ui: &mut Ui, st: &mut AppState, looked: &mut bool, pal: &Pal) {
    let Some(shown) = st.app_menu() else { return };
    if !*looked {
        *looked = true;
        st.look_at_app_menu();
    }
    let Some(state) = &shown.state else { return };
    let other = match state {
        State::Ours(starts) => (Some(starts) != st.app_menu.appimage.as_ref()).then(|| st.tilde(starts)),
        _ => None,
    };
    let file = match state {
        State::Theirs(file) => Some(st.tilde(file)),
        _ => None,
    };
    let (sub, buttons) = plan(state, other.as_deref(), file.as_deref());
    let mut click = None;
    row_separator(ui, pal);
    rows::row(ui, pal, TITLE, &sub, None, |ui| {
        for (label, what) in buttons {
            if ui.add_enabled(!shown.busy, egui::Button::new(label)).clicked() {
                click = Some(what);
            }
        }
    });
    if let Some(text) = shown.last_text() {
        if matches!(shown.last, Some(Outcome::Failed(_))) {
            rows::warning(ui, pal, text);
        } else {
            rows::note(ui, pal, text);
        }
    }
    if st.app_icon.test_home {
        rows::note(ui, pal, "Test home in use (LODESTAR_HOME): the app menu here is the test home's.");
    }
    if let Some(what) = click {
        st.change_app_menu(what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_row_says_where_lodestar_is_in_the_menu() {
        let (sub, b) = plan(&State::Missing, None, None);
        assert_eq!((sub.as_str(), b), (WHY, vec![("Add", Do::Add)]));
        let ours = State::Ours(PathBuf::from("/a/Lodestar.AppImage"));
        assert_eq!(plan(&ours, None, None), (IN_MENU.into(), vec![("Remove", Do::Remove)]));
        let (sub, b) = plan(&ours, Some("~/Old/Lodestar.AppImage"), None);
        assert!(sub.contains("~/Old/Lodestar.AppImage"), "{sub}");
        assert_eq!(b, [("Remove", Do::Remove), ("Use this copy", Do::Add)]);
        assert_eq!(plan(&State::Changed, None, None).1, [("Remove", Do::Remove)]);
        let theirs = State::Theirs(PathBuf::from("/x"));
        let (sub, b) = plan(&theirs, None, Some("~/.local/share/applications/lodestar.desktop"));
        assert!(sub.ends_with("lodestar.desktop"), "{sub}");
        assert!(b.is_empty(), "someone else's entry is left alone");
    }
}
