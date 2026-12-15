//! "Game background", the player's own choice for a controller theme that names the game's
//! background (`{game.backdrop}`): the words desktop Settings → Appearance and controller
//! Settings → Visuals show for it, and setting it.

use crate::app::AppState;
use crate::config::GameBackground;
use crate::theme::Theme;
use crate::theme::model::backdrop::Pick;

/// The row shows: the controller theme drawn names the game's background, and the player's
/// choice can be kept for it (it is in the theme list).
pub fn shown(st: &AppState) -> bool {
    st.controller_theme.file.shows_backdrop() && st.controller_identity().is_some()
}

/// The choice as the list shows it: "Theme's choice (background picture)", "The game's video
/// when it has one" …
pub fn label(g: GameBackground, theme: &Theme) -> String {
    match g {
        GameBackground::Theme => format!("Theme's choice ({})", themes_choice(theme)),
        GameBackground::Video => "The game's video when it has one".into(),
        GameBackground::Picture => "Background picture".into(),
        GameBackground::Cover => "Cover".into(),
    }
}

/// The choice in a few words, for the controller's settings row.
pub fn short(g: GameBackground) -> &'static str {
    match g {
        GameBackground::Theme => "Theme's choice",
        GameBackground::Video => "Video",
        GameBackground::Picture => "Background picture",
        GameBackground::Cover => "Cover",
    }
}

/// What the theme shows first, in words: "background picture", "video, then cover".
pub fn themes_choice(theme: &Theme) -> String {
    let picks = theme.backdrop().of(None);
    match picks {
        [Pick::Video, next, ..] => format!("video, then {}", pick_words(*next)),
        [first, ..] => pick_words(*first).to_string(),
        [] => pick_words(Pick::Hero).to_string(),
    }
}

fn pick_words(p: Pick) -> &'static str {
    match p {
        Pick::Video => "video",
        Pick::Hero => "background picture",
        Pick::Banner => "banner",
        Pick::Cover => "cover",
        Pick::Logo => "logo",
        Pick::Icon => "icon",
        Pick::Console => "console picture",
    }
}

/// Keep `g` as the player's choice for the controller theme drawn, and save the settings.
pub fn set(st: &mut AppState, g: GameBackground) {
    let Some(id) = st.controller_identity().map(str::to_string) else { return };
    st.config.controller.set_game_background(&id, g);
    st.save_config();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeFile;

    #[test]
    fn the_themes_choice_is_named_in_words() {
        let t = |text: &str| Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        assert_eq!(themes_choice(&t("")), "background picture");
        assert_eq!(themes_choice(&t("[backdrop]\norder = [\"video\", \"cover\"]")), "video, then cover");
        assert_eq!(label(GameBackground::Theme, &t("[backdrop]\norder = [\"banner\"]")), "Theme's choice (banner)");
        assert_eq!(themes_choice(&t("[backdrop]\norder = [\"video\"]")), "video");
    }
}
