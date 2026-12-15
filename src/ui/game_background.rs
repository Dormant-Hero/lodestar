//! "Game background", the player's own choice for a controller theme that names the game's
//! background (`{game.backdrop}`): the words desktop Settings → Appearance and controller
//! Settings → Visuals show for it, and setting it.

use crate::app::AppState;
use crate::config::GameBackground;
use crate::model::{Game, ThemeVideo};
use crate::theme::Theme;
use crate::theme::model::backdrop::Pick;

/// The setting's name wherever it is listed. Experimental: the owner tries it out before it
/// is settled.
pub const TITLE: &str = "Game background (experimental)";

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

/// A picture of `[backdrop]` in words: "background picture", "console picture".
pub fn pick_words(p: Pick) -> &'static str {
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

/// Edit → Media → Video's "Show in controller themes" choices: None follows the player's choice
/// for the theme.
pub const FOR_GAME: [(Option<ThemeVideo>, &str); 3] = [
    (None, "Follow my choice for the theme"),
    (Some(ThemeVideo::Video), "This game's video"),
    (Some(ThemeVideo::Pictures), "Pictures only"),
];

/// What controller theme `theme` (called `name`) does with `game`'s video, with the player's
/// `choice` for the theme and the game's own answer, in a sentence.
pub fn for_game(theme: &Theme, name: &str, game: &Game, choice: GameBackground) -> String {
    let own = game.edits.theme_video;
    if own == Some(ThemeVideo::Pictures) {
        return format!("{name} shows this game's pictures, never its video.");
    }
    if theme.file.plays_backdrop_video() {
        if crate::theme::render::backdrop_picks(theme, Some(game), choice).contains(&Pick::Video) {
            if game.art.video.is_none() {
                return format!(
                    "{name} plays this game's video as its background once you add one; until then it shows its pictures."
                );
            }
            return format!("{name} plays this game's video as its background.");
        }
        return format!(
            "{name} shows this game's pictures as its background. Choose “This game's video” to play it, or \
             change Game background for the whole theme in Settings → Appearance."
        );
    }
    if theme.file.plays_game_videos() {
        if game.art.video.is_none() {
            return format!("{name} plays the game's video on its page once you add one.");
        }
        return format!("{name} plays the game's video on its page.");
    }
    format!("{name} shows pictures as game backgrounds. Themes made for game videos play it.")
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

    #[test]
    fn edit_game_details_says_what_the_theme_does_with_this_games_video() {
        let t = |text: &str| Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let backdrop = t("[[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\n");
        let by_hand = t("[[games.elements]]\ntype = \"image\"\npath = [\"video:{art.video}\", \"{art.hero}\"]\n");
        let pictures = t("[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\n");
        let mut g = Game::blank("Portal 2");
        assert_eq!(
            for_game(&backdrop, "Aurora", &g, GameBackground::Video),
            "Aurora plays this game's video as its background once you add one; until then it shows its pictures."
        );
        assert_eq!(
            for_game(&by_hand, "Aurora", &g, GameBackground::Theme),
            "Aurora plays the game's video on its page once you add one."
        );
        g.art.video = Some("/videos/portal-2.mp4".into());
        let says = |th: &Theme, g: &Game, c| for_game(th, "Aurora", g, c);
        assert_eq!(
            says(&backdrop, &g, GameBackground::Theme),
            "Aurora shows this game's pictures as its background. Choose “This game's video” to play it, or change \
             Game background for the whole theme in Settings → Appearance."
        );
        assert_eq!(says(&backdrop, &g, GameBackground::Video), "Aurora plays this game's video as its background.");
        assert_eq!(says(&by_hand, &g, GameBackground::Theme), "Aurora plays the game's video on its page.");
        assert!(says(&pictures, &g, GameBackground::Theme).starts_with("Aurora shows pictures"));
        g.edits.theme_video = Some(ThemeVideo::Video);
        assert_eq!(says(&backdrop, &g, GameBackground::Cover), "Aurora plays this game's video as its background.");
        // Only a blurred picture names the game's background: it never plays the video.
        let blurred = t("[[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\nblur = 0.02\n");
        assert!(says(&blurred, &g, GameBackground::Cover).starts_with("Aurora shows pictures"));
        g.edits.theme_video = Some(ThemeVideo::Pictures);
        for th in [&backdrop, &by_hand] {
            assert_eq!(says(th, &g, GameBackground::Video), "Aurora shows this game's pictures, never its video.");
        }
    }
}
