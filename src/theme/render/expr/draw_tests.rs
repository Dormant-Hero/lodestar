//! Conditions and templates through the renderer's own path: a theme prepared with
//! `Renderer::prepare` and drawn headless with `Renderer::draw`.

use crate::images::ImageCache;
use crate::library::{Collection, CollectionKind};
use crate::model::{Game, Source};
use crate::theme::fonts::FontRegistry;
use crate::theme::render::{CollectionItem, DeskScene, Items, Renderer, RowScene, Scene, SceneExtra};
use crate::theme::{DeskPart, Theme, ThemeFile, ViewKind, ViewRef};

fn game(id: i64) -> Game {
    Game {
        id,
        source: Source::Steam,
        favorite: id % 2 == 0,
        meta: crate::model::Metadata { genres: vec!["Puzzle".into()], ..Default::default() },
        ..Game::blank(&format!("Game {id}"))
    }
}

/// Prepares and draws `views` of `theme` for `frames` frames with a few selections each.
fn draw(theme: &Theme, views: &[ViewRef], frames: usize) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut images = ImageCache::new(&ctx, dir.path().to_path_buf());
    let fonts = FontRegistry::new();
    let games: Vec<Game> = (0..12).map(game).collect();
    let indices: Vec<usize> = (0..games.len()).collect();
    let colls: Vec<CollectionItem> = [CollectionKind::All, CollectionKind::Source(Source::Steam)]
        .into_iter()
        .map(|kind| CollectionItem {
            collection: Collection { kind, name: "C".into() },
            name: "C".into(),
            count: 12,
            art: Default::default(),
        })
        .collect();
    let mut r = Renderer::new();
    for &view in views {
        let (kind, desk) = match view {
            ViewRef::Controller(kind) => (kind, None),
            ViewRef::Desktop(part) => (ViewKind::Details, Some(part)),
        };
        for sel in [0, 3, 7, 11] {
            let coll = &colls[sel % colls.len()];
            let Some(p) = r.prepare(theme, view, Some(&coll.collection), None) else { continue };
            let items = match kind {
                ViewKind::Collections => Items::Collections(&colls),
                _ => Items::Games { games: &games, indices: &indices },
            };
            let rows: Vec<RowScene> =
                colls.iter().map(|c| RowScene { collection: c, indices: &indices, selected: sel }).collect();
            let scene = Scene {
                kind,
                game: games.get(sel),
                collection: Some(coll),
                items,
                selected: sel,
                list_id: 1,
                hints: &[],
                prompts: crate::input::Prompts::new(crate::input::ButtonStyle::Xbox, false),
                opacity: 1.0,
                interactive: true,
                extra: SceneExtra {
                    games: &games,
                    rows: &rows,
                    section: Some("Platforms"),
                    rail: None,
                    row: 0,
                    desk: desk.map(|part| DeskScene { part, item: None }),
                },
            };
            for _ in 0..frames {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let screen = ui.max_rect();
                    r.draw(ui, screen, theme, &p, &fonts, &mut images, &scene);
                });
                out.textures_delta.clear();
            }
        }
    }
}

/// A condition of 2,000 nested brackets is under the 4 KB a condition may hold: the theme loads,
/// prepares and draws, and the element is hidden (brackets nest at most 32 deep).
#[test]
fn a_condition_nested_past_the_limit_hides_its_element() {
    let deep = format!("{}{{game.name}}{}", "(".repeat(2000), ")".repeat(2000));
    assert!(deep.len() < crate::theme::model::limits::CONDITION_BYTES);
    let text = format!(
        "[games]\n[[games.elements]]\ntype = \"text\"\ntext = \"{{game.name}}\"\nsize = [0.5, 0.1]\nvisible_if = \"{deep}\"\n"
    );
    let theme = Theme::new("deep", ThemeFile::parse(&text).unwrap(), None);
    let c = theme.file.games.elements[0].common();
    assert_eq!(c.visible_if.as_deref(), Some(deep.as_str()));
    let g = game(1);
    assert!(!crate::theme::render::Binder::default().with_game(Some(&g)).visible(c));
    std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(move || draw(&theme, &[ViewKind::Games.into()], 2))
        .unwrap()
        .join()
        .unwrap();
}

const ALL_VIEWS: [ViewRef; 5] = [
    ViewRef::Controller(ViewKind::Collections),
    ViewRef::Controller(ViewKind::Games),
    ViewRef::Controller(ViewKind::Details),
    ViewRef::Controller(ViewKind::Home),
    ViewRef::Desktop(DeskPart::Page),
];

fn fixture() -> Theme {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/expressions");
    let text = std::fs::read_to_string(dir.join("theme.toml")).unwrap();
    Theme::new("expressions", ThemeFile::parse(&text).unwrap(), Some(crate::theme::paths::ThemeFolder::open(dir)))
}

/// Draws and returns how many texts this thread's drawing had to compile; fails if the store
/// was cleared meanwhile (a clear would drop what the prepare compiled).
fn compiled_while_drawing(theme: &Theme, views: &[ViewRef]) -> u64 {
    let (before, clears) = (super::draw_time_compiles(), super::store_clears());
    draw(theme, views, 3);
    assert_eq!(super::store_clears(), clears, "the global store was cleared during the run");
    super::draw_time_compiles() - before
}

#[test]
fn the_walk_lists_every_text_the_renderer_reads() {
    use super::walk::{Use, each_text};
    use Use::{Chips, Condition as C, Template as T};
    let theme = fixture();
    let mut got = vec![];
    let views =
        [Some(&theme.file.collections), Some(&theme.file.games), theme.file.details.as_ref(), theme.file.home.as_ref()];
    let page = theme.file.desktop.views.get(DeskPart::Page);
    for e in views.into_iter().chain([page]).flatten().flat_map(|v| &v.elements) {
        e.for_each_nested(&mut |e| each_text(e, &mut |text, how| got.push((text.to_string(), how))));
    }
    let want = [
        ("{collection.count} > 0 && {collection.name} != fixture-carousel-cond", C),
        ("{collection.countlabel} fixture-carousel-subtext", T),
        ("{collection.name} fixture-carousel-caption", T),
        ("{collection.cover} fixture-carousel-image", T),
        ("{collection.art.card} fixture-carousel-fallback", T),
        ("{collection.name} fixture-carousel-text", T),
        ("{collection.key} == fixture-collections-hidden", C),
        ("{collection.name} fixture-collections-text", T),
        ("({game.installed} || {game.favorite}) && !(fixture-image-cond == x)", C),
        ("{art.hero} fixture-video", T),
        ("{art.logo} fixture-video-two", T),
        ("{art.hero} fixture-image-path", T),
        ("{art.cover} fixture-image-fallback", T),
        ("{game.name} fixture-image-fallback-text", T),
        ("{game.year} fixture-grid-subtext", T),
        ("{game.playtimelabel} fixture-grid-caption", T),
        ("{art.cover} fixture-grid-image", T),
        ("{game.name} fixture-grid-text", T),
        ("{art.banner} fixture-tile-background", T),
        ("{art.logo} fixture-tile-selector", T),
        ("{item.focused} || !({game.genres} contains fixture-item-cond)", C),
        ("{game.sourcekey} fixture-item-text", T),
        ("{game.genres[0]} != fixture-chips-cond", C),
        ("{game.genrelist} | {game.controllershort} | fixture-chips", Chips),
        ("{game.achievementspercent}fixture-fill", T),
        ("{game.rating}fixture-rating", T),
        ("{theme.dir}/fixture-filled.png", T),
        ("{theme.dir}/fixture-unfilled.png", T),
        ("{game.lastplayed}fixture-date", T),
        ("{game.sourcekey} in [fixture-stack-cond, x]", C),
        ("'fixture && stack' != {game.name}", C),
        ("{game.developer} fixture-stack-text", T),
        ("{art.logo} fixture-stack-image", T),
        ("{game.name} fixture-stack-fallback", T),
        ("{game.year} | fixture-stack-chips", Chips),
        ("{game.added}fixture-stack-date", T),
        ("!({game.name} contains fixture-box-cond)", C),
        ("{game.publisher} fixture-box-text", T),
        ("{ui.fixture_box_height}", T),
        ("{ui.fixture_text_width}", T),
        ("{ui.fixture_row}", T),
        ("{ui.fixture_column}", T),
        ("{game.developer} fixture-grid-cell", T),
        ("{game.name} fixture-box-order", T),
        ("{game.name} fixture-box-repeat", T),
        ("{game.year} fixture-box-copied", T),
        ("{game.year} | fixture-box-chips", Chips),
        ("{game.name} fixture-textlist-cond", C),
        ("{game.name} fixture-textlist-text", T),
        ("{theme.dir}/fixture-selector.png", T),
        ("{game.description} fixture-details-text", T),
        ("{art.cover} fixture-rows-image", T),
        ("{art.banner} fixture-rows-fallback", T),
        ("{game.name} fixture-rows-text", T),
        ("{collection.name} fixture-rows-title", T),
        ("{game.year} fixture-rows-subtext", T),
    ];
    // Every element is shown for the games the counter tests draw, so they draw every text.
    let (g, item) = (
        game(0),
        CollectionItem {
            collection: Collection { kind: CollectionKind::All, name: "C".into() },
            name: "C".into(),
            count: 12,
            art: Default::default(),
        },
    );
    let b = crate::theme::render::Binder::default().with_game(Some(&g)).with_collection(Some(&item));
    for e in views.into_iter().chain([page]).flatten().flat_map(|v| &v.elements) {
        e.for_each_nested(&mut |e| assert!(b.visible(e.common()), "{} is hidden", e.common().name));
    }
    let mut want: Vec<(String, Use)> = want.into_iter().map(|(t, u)| (t.to_string(), u)).collect();
    let key = |x: &(String, Use)| (x.0.clone(), format!("{:?}", x.1));
    want.sort_by_key(key);
    got.sort_by_key(key);
    assert_eq!(got, want);
}

/// Every text the fixture's views draw was compiled when they were prepared: drawing them
/// compiles nothing.
#[test]
fn drawing_a_prepared_view_compiles_nothing() {
    assert_eq!(compiled_while_drawing(&fixture(), &ALL_VIEWS), 0);
}

#[test]
fn drawing_the_built_in_themes_compiles_nothing() {
    for (key, file) in crate::theme::builtin::all() {
        let theme = Theme::new(key, file, None);
        assert_eq!(compiled_while_drawing(&theme, &ALL_VIEWS), 0, "{key}");
    }
}

/// What `{game.backdrop}` becomes is compiled with the view that names it.
#[test]
fn drawing_the_games_backdrop_compiles_nothing() {
    let file =
        ThemeFile::parse("[[games.elements]]\ntype = \"image\"\nsize = [1.0, 1.0]\npath = \"{game.backdrop}\"\n")
            .unwrap();
    assert_eq!(compiled_while_drawing(&Theme::new("backdrop", file, None), &[ViewKind::Games.into()]), 0);
}

/// A text first met somewhere else (another thread's drawing) is still prepared with its view.
#[test]
fn a_text_drawn_elsewhere_first_counts_as_prepared() {
    let text = "{game.name} fixture-elsewhere";
    std::thread::spawn(move || {
        let g = game(3);
        let b = crate::theme::render::Binder::default().with_game(Some(&g));
        assert_eq!(b.resolve(text, false), "Game 3 fixture-elsewhere");
    })
    .join()
    .unwrap();
    let file =
        ThemeFile::parse(&format!("[[games.elements]]\ntype = \"text\"\nsize = [0.5, 0.1]\ntext = \"{text}\"\n"))
            .unwrap();
    assert_eq!(compiled_while_drawing(&Theme::new("elsewhere", file, None), &[ViewKind::Games.into()]), 0);
}
