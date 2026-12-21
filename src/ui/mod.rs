//! UIs. `desktop` = Playnite-style mouse/keyboard UI; `controller` = fullscreen themed UI.
//! Both get `&mut AppState` and act through its methods (see app.rs CONTRACT).

pub(crate) mod achievements;
pub mod addon_icons;
pub mod art_viewer;
pub mod controller;
pub mod credits;
pub mod desktop;
pub mod game_background;
pub mod gamer_card;
pub(crate) mod launching;
pub mod platform_icons;
pub(crate) mod screen_windows;
pub mod theme_options;
pub(crate) mod view_dump;
pub mod whats_new;
pub mod widgets;

/// The game's shown name, or "" when it is gone from the library.
pub(crate) fn game_name(st: &crate::app::AppState, id: crate::model::GameId) -> String {
    st.library.get(id).map(|g| g.display_name().to_string()).unwrap_or_default()
}
