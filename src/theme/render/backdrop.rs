//! `{game.backdrop}` in a picture's path: the game's background as the theme's `[backdrop]`
//! names it (model/backdrop.rs), put in its place for each game as it is drawn, so the rest of
//! drawing only ever sees an ordinary chain (`["video:{art.video}", "{art.hero}", …]`).

use super::*;
use crate::config::GameBackground;
use crate::model::ThemeVideo;
use crate::theme::model::backdrop::Pick;
use std::borrow::Cow;

impl Renderer {
    /// `chain` with the game's background in place of `{game.backdrop}`; `chain` itself when
    /// it doesn't name it.
    /// The game's own answer (Edit → Media → Video) goes over both: "Pictures only" also
    /// takes its videos out of a chain the theme wrote by hand. A `blurred` picture shows the
    /// game's background as a picture, never its video: a video isn't blurred.
    pub(super) fn backdrop<'c>(
        &self,
        theme: &Theme,
        game: Option<&Game>,
        chain: &'c Chain,
        blurred: bool,
    ) -> Cow<'c, Chain> {
        let own = game.and_then(|g| g.edits.theme_video);
        let pictures = own == Some(ThemeVideo::Pictures);
        if !chain.0.iter().any(|e| e == BACKDROP) {
            if pictures && chain.0.iter().any(|e| games_video(e)) {
                return Cow::Owned(Chain(chain.0.iter().filter(|e| !games_video(e)).cloned().collect()));
            }
            return Cow::Borrowed(chain);
        }
        let mut picks = picks(theme, game, self.opts.game_background);
        if blurred {
            picks.retain(|p| *p != Pick::Video);
        }
        let mut out = expand(chain, &picks);
        if pictures {
            out.0.retain(|e| !games_video(e));
        }
        Cow::Owned(out)
    }
}

/// What `{game.backdrop}` becomes for `game`, in order: its console's or the theme's order, the
/// player's `choice` for the theme over it, the game's own answer over both.
pub fn picks(theme: &Theme, game: Option<&Game>, choice: GameBackground) -> Vec<Pick> {
    for_game(layered(theme.backdrop().of(game), choice), game.and_then(|g| g.edits.theme_video))
}

/// A video entry that plays something of the game's (`video:{art.video}`,
/// `video:videos/{game.name}.mp4`), not one of the theme's own files.
fn games_video(entry: &str) -> bool {
    entry.strip_prefix("video:").is_some_and(|v| v.contains("{art.") || v.contains("{game."))
}

/// `picks` with the game's own answer over them: its video first, or no video.
fn for_game(mut picks: Vec<Pick>, own: Option<ThemeVideo>) -> Vec<Pick> {
    match own {
        None => {}
        Some(ThemeVideo::Video) => {
            picks.retain(|p| *p != Pick::Video);
            picks.insert(0, Pick::Video);
        }
        Some(ThemeVideo::Pictures) => picks.retain(|p| *p != Pick::Video),
    }
    picks
}

/// The theme's order with the player's choice for the theme in front of it: their pick first,
/// and no video when they picked a picture.
fn layered(theme: &[Pick], choice: GameBackground) -> Vec<Pick> {
    let first = match choice {
        GameBackground::Theme => return theme.to_vec(),
        GameBackground::Video => Pick::Video,
        GameBackground::Picture => Pick::Hero,
        GameBackground::Cover => Pick::Cover,
    };
    let video = choice == GameBackground::Video;
    let rest = theme.iter().copied().filter(|p| *p != first && (video || *p != Pick::Video));
    std::iter::once(first).chain(rest).collect()
}

/// `chain` with `picks` in place of `{game.backdrop}`. Videos lead a chain, so a video it brings
/// goes before every picture; an entry already there isn't added twice.
fn expand(chain: &Chain, picks: &[Pick]) -> Chain {
    let mut entries: Vec<String> = Vec::with_capacity(chain.0.len() + picks.len());
    for e in &chain.0 {
        if e == BACKDROP {
            entries.extend(picks.iter().map(|p| p.entry().to_string()));
        } else {
            entries.push(e.clone());
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(entries.len());
    let (videos, pictures): (Vec<String>, Vec<String>) = entries.into_iter().partition(|e| e.starts_with("video:"));
    for e in videos.into_iter().chain(pictures) {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    Chain(out)
}

/// Every text `{game.backdrop}` can become, so a view that names it compiles them when it is
/// prepared, not while drawing (expr/walk.rs).
pub(super) fn texts() -> impl Iterator<Item = &'static str> {
    Pick::ALL.into_iter().map(|p| p.entry().strip_prefix("video:").unwrap_or(p.entry()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::model::backdrop::Pick::*;

    fn chain(entries: &[&str]) -> Chain {
        Chain(entries.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn the_backdrop_becomes_the_pictures_in_order_and_videos_lead() {
        let c = chain(&["{game.backdrop}"]);
        assert_eq!(expand(&c, &[Hero, Banner, Cover]).0, ["{art.hero}", "{art.banner}", "{art.cover}"]);
        // A video goes first wherever the list names it, and the element's own entries stay
        // where they are, each once.
        let c = chain(&["{art.logo}", "{game.backdrop}", "{art.cover}", "bg.png"]);
        assert_eq!(
            expand(&c, &[Hero, Video, Cover]).0,
            ["video:{art.video}", "{art.logo}", "{art.hero}", "{art.cover}", "bg.png"]
        );
        // A theme video before it stays the first video.
        let c = chain(&["video:intro.mp4", "{game.backdrop}"]);
        assert_eq!(expand(&c, &[Video, Console]).0, ["video:intro.mp4", "video:{art.video}", "{game.consoleart.hero}"]);
        // A chain without it is the same chain, not a copy.
        let c = chain(&["{art.hero}"]);
        let plain = Theme::new("p", ThemeFile::default(), None);
        assert!(matches!(Renderer::new().backdrop(&plain, None, &c, false), Cow::Borrowed(_)));
    }

    #[test]
    fn the_players_choice_comes_first_and_a_picture_means_no_video() {
        let theme = [Video, Banner, Cover];
        assert_eq!(layered(&theme, GameBackground::Theme), [Video, Banner, Cover]);
        assert_eq!(layered(&[Hero, Cover], GameBackground::Video), [Video, Hero, Cover]);
        assert_eq!(layered(&theme, GameBackground::Video), [Video, Banner, Cover]);
        assert_eq!(layered(&theme, GameBackground::Picture), [Hero, Banner, Cover]);
        assert_eq!(layered(&theme, GameBackground::Cover), [Cover, Banner]);
        // Through the renderer: the player's choice, for every element naming the backdrop.
        let t = Theme::new("t", ThemeFile::parse("[backdrop]\norder = [\"hero\"]\n").unwrap(), None);
        let mut r = Renderer::new();
        let c = chain(&["{game.backdrop}"]);
        r.opts.game_background = GameBackground::Video;
        assert_eq!(r.backdrop(&t, None, &c, false).0, ["video:{art.video}", "{art.hero}"]);
        // A chain the theme wrote by hand is the theme's.
        let own = chain(&["{art.hero}"]);
        assert_eq!(r.backdrop(&t, None, &own, false).0, ["{art.hero}"]);
    }

    #[test]
    fn a_blurred_picture_shows_the_games_background_but_never_its_video() {
        let t = Theme::new("t", ThemeFile::parse("[backdrop]\norder = [\"video\", \"hero\"]\n").unwrap(), None);
        let mut r = Renderer::new();
        let c = chain(&["{game.backdrop}"]);
        assert_eq!(r.backdrop(&t, None, &c, true).0, ["{art.hero}"]);
        r.opts.game_background = GameBackground::Cover;
        assert_eq!(r.backdrop(&t, None, &c, true).0, ["{art.cover}", "{art.hero}"]);
        // Not even the game's own "This game's video".
        let mut g = Game::blank("Portal 2");
        g.edits.theme_video = Some(ThemeVideo::Video);
        assert_eq!(r.backdrop(&t, Some(&g), &c, true).0, ["{art.cover}", "{art.hero}"]);
        assert_eq!(r.backdrop(&t, Some(&g), &c, false).0[0], "video:{art.video}");
    }

    #[test]
    fn a_games_own_answer_goes_over_the_players_choice_for_the_theme() {
        let t = Theme::new("t", ThemeFile::parse("[backdrop]\norder = [\"video\", \"hero\"]\n").unwrap(), None);
        let mut r = Renderer::new();
        let c = chain(&["{game.backdrop}"]);
        let mut g = Game::blank("Portal 2");
        g.edits.theme_video = Some(ThemeVideo::Pictures);
        assert_eq!(r.backdrop(&t, Some(&g), &c, false).0, ["{art.hero}"]);
        // Also over a choice of the game's video for the whole theme.
        r.opts.game_background = GameBackground::Video;
        assert_eq!(r.backdrop(&t, Some(&g), &c, false).0, ["{art.hero}"]);
        // "Pictures only" takes the game's videos out of a chain written by hand; the theme's
        // own video file stays.
        let own = chain(&["video:{art.video}", "video:videos/{game.name}.mp4", "video:intro.mp4", "{art.hero}"]);
        assert_eq!(r.backdrop(&t, Some(&g), &own, false).0, ["video:intro.mp4", "{art.hero}"]);
        // Its video first, also where the player picked a picture for the theme.
        g.edits.theme_video = Some(ThemeVideo::Video);
        r.opts.game_background = GameBackground::Cover;
        assert_eq!(r.backdrop(&t, Some(&g), &c, false).0, ["video:{art.video}", "{art.cover}", "{art.hero}"]);
        // A hand-written chain is the theme's: no video is added to it.
        let hand = chain(&["{art.cover}"]);
        assert!(matches!(r.backdrop(&t, Some(&g), &hand, false), Cow::Borrowed(_)));
        // Following the choice for the theme: as before.
        g.edits.theme_video = None;
        assert_eq!(r.backdrop(&t, Some(&g), &c, false).0, ["{art.cover}", "{art.hero}"]);
    }

    #[test]
    fn a_game_gets_its_consoles_order_else_the_themes_else_lodestars() {
        let text = "[backdrop]\norder = [\"cover\", \"hero\"]\nsystems.snes = [\"video\", \"screenshot\", \"cover\"]\n\
                    systems.steam = [\"banner\"]\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let r = Renderer::new();
        let c = chain(&["{game.backdrop}"]);
        let snes = crate::emulation::platforms::by_folder_name("snes").unwrap();
        let mut g = Game::blank("Chrono Trigger");
        g.source = crate::model::Source::Manual;
        g.platform = Some(snes.name.to_string());
        // Its console's list (by the short name the theme used), the unknown name left out.
        assert_eq!(r.backdrop(&theme, Some(&g), &c, false).0, ["video:{art.video}", "{art.cover}"]);
        // A store's list goes by the store.
        let mut steam = Game::blank("Portal 2");
        steam.source = crate::model::Source::Steam;
        steam.platform = Some("PC (Windows)".into());
        assert_eq!(r.backdrop(&theme, Some(&steam), &c, false).0, ["{art.banner}"]);
        // Any other game: the theme's order.
        let mut pc = Game::blank("Doom");
        pc.source = crate::model::Source::Gog;
        assert_eq!(r.backdrop(&theme, Some(&pc), &c, false).0, ["{art.cover}", "{art.hero}"]);
        // A theme without [backdrop]: Lodestar's order, ending in the console's picture, no video.
        let plain = Theme::new("p", ThemeFile::default(), None);
        assert_eq!(
            r.backdrop(&plain, Some(&g), &c, false).0,
            ["{art.hero}", "{art.banner}", "{art.cover}", "{game.consoleart.hero}"]
        );
    }

    /// The stock themes' background pictures, sharp and blurred, name the game's background;
    /// by default they show exactly the pictures they always did, never a video, for any game.
    #[test]
    fn the_stock_themes_backdrops_show_what_they_always_did_until_the_player_chooses() {
        let hero = ["{art.hero}"];
        let three = ["{art.hero}", "{art.banner}", "{art.cover}"];
        // Fullscreen's start page and games screen each have a blurred "backdrop"; Single Row's
        // start page a sharp "pn_picture", its games screen a blurred one.
        let want: &[(&str, &str, &[&str])] = &[
            ("Lodestar", "hero", &hero),
            ("Lodestar", "backdrop", &three),
            ("Lodestar Ambient", "hero", &hero),
            ("Lodestar Ambient", "backdrop", &three),
            ("Fullscreen", "hero", &hero),
            ("Fullscreen", "backdrop", &three),
            ("Fullscreen", "backdrop", &three),
            ("Atlas", "wash", &["{collection.art.hero}", "{art.hero}"]),
            ("Classic", "art", &three),
            ("Meridian", "art", &three),
            ("Single Row", "pn_picture", &three),
            ("Single Row", "pn_picture", &three),
            ("Top Bar", "pn_picture", &["{art.hero}", "{art.banner}"]),
        ];
        let snes = crate::emulation::platforms::by_folder_name("snes").unwrap();
        let mut games = [Game::blank("Portal 2"), Game::blank("Chrono Trigger")];
        games[0].source = crate::model::Source::Steam;
        games[1].source = crate::model::Source::Manual;
        games[1].platform = Some(snes.name.to_string());
        let mut r = Renderer::new();
        let mut named = vec![];
        for (key, file) in crate::theme::builtin::all() {
            let theme = Theme::new(key, file, None);
            theme.file.each_element(&mut |_, e| {
                let Element::Image { path, common, .. } = e else { return };
                if !path.0.iter().any(|p| p == BACKDROP) {
                    return;
                }
                named.push((key, common.name.clone()));
                let (_, _, chain) = want
                    .iter()
                    .find(|(k, n, _)| *k == key && *n == common.name)
                    .unwrap_or_else(|| panic!("{key}: {} is not in the list", common.name));
                let blurred = common.blur.get() > 0.0;
                for g in &games {
                    r.opts.game_background = GameBackground::Theme;
                    assert_eq!(r.backdrop(&theme, Some(g), path, blurred).0, *chain, "{key}");
                    // The player's video choice is what brings one in, to a sharp picture.
                    r.opts.game_background = GameBackground::Video;
                    let with = r.backdrop(&theme, Some(g), path, blurred);
                    assert_eq!(with.0[0] == "video:{art.video}", !blurred, "{key}: {}", common.name);
                    // A picture choice reaches the blurred ones too.
                    r.opts.game_background = GameBackground::Cover;
                    let cover = r.backdrop(&theme, Some(g), path, blurred);
                    assert!(
                        cover.0.iter().position(|e| e == "{art.cover}")
                            < cover.0.iter().position(|e| e == "{art.hero}"),
                        "{key}"
                    );
                }
            });
        }
        assert_eq!(named.len(), want.len(), "{named:?}");
    }

    /// One frame of the games view with `game` selected; the renderer, to see what it looked up.
    fn draw_once(theme: &Theme, game: &Game) -> Renderer {
        draw_once_with(theme, game, ViewOpts::default())
    }

    fn draw_once_with(theme: &Theme, game: &Game, opts: ViewOpts) -> Renderer {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().to_path_buf());
        let fonts = FontRegistry::new();
        let coll = CollectionItem {
            collection: Collection { kind: crate::library::CollectionKind::All, name: "All".into() },
            name: "All".into(),
            count: 1,
            art: Default::default(),
        };
        let mut r = Renderer::new();
        r.opts = opts;
        let p = r.prepare(theme, ViewKind::Games, Some(&coll.collection), None).unwrap();
        let games = std::slice::from_ref(game);
        let scene = Scene {
            kind: ViewKind::Games,
            game: Some(game),
            collection: Some(&coll),
            items: Items::Games { games, indices: &[0] },
            selected: 0,
            list_id: 1,
            hints: &[],
            prompts: Default::default(),
            opacity: 1.0,
            interactive: false,
            extra: Default::default(),
        };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            r.draw(ui, ui.max_rect(), theme, &p, &fonts, &mut images, &scene);
        });
        r
    }

    #[test]
    fn a_picture_naming_the_backdrop_draws_the_games_pictures() {
        let text = "[backdrop]\norder = [\"banner\", \"cover\"]\n\
                    [[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\nsize = [1.0, 1.0]\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let mut g = Game::blank("Doom");
        g.art.banner = Some("/nonexistent/banner.jpg".into());
        g.art.cover = Some("/nonexistent/cover.jpg".into());
        g.art.hero = Some("/nonexistent/hero.jpg".into());
        let r = draw_once(&theme, &g);
        // Drawing looked for the banner, then the cover, never the hero the order leaves out.
        let mut looked: Vec<_> = r.exists.keys().map(|p| p.display().to_string()).collect();
        looked.sort();
        assert_eq!(looked, ["/nonexistent/banner.jpg", "/nonexistent/cover.jpg"]);
    }

    #[test]
    fn hidden_blurred_pictures_arent_drawn_and_the_sharp_ones_are() {
        let text = "[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\nsize = [1.0, 1.0]\nblur = 0.02\n\
                    [[games.elements]]\ntype = \"image\"\npath = \"{art.cover}\"\nsize = [0.3, 0.4]\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let mut g = Game::blank("Doom");
        g.art.cover = Some("/nonexistent/cover.jpg".into());
        g.art.hero = Some("/nonexistent/hero.jpg".into());
        let looked = |opts: ViewOpts| {
            let r = draw_once_with(&theme, &g, opts);
            let mut l: Vec<_> = r.exists.keys().map(|p| p.display().to_string()).collect();
            l.sort();
            l
        };
        assert_eq!(looked(ViewOpts::default()), ["/nonexistent/cover.jpg", "/nonexistent/hero.jpg"]);
        let hidden = ViewOpts { hide_blurred: true, ..ViewOpts::default() };
        assert_eq!(looked(hidden), ["/nonexistent/cover.jpg"]);
    }
}
