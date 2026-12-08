//! Conditions and templates through the renderer's own path: a theme prepared with
//! `Renderer::prepare` and drawn headless with `Renderer::draw`.

use crate::images::ImageCache;
use crate::library::{Collection, CollectionKind};
use crate::model::{Game, Source};
use crate::theme::fonts::FontRegistry;
use crate::theme::render::{CollectionItem, Items, Renderer, RowScene, Scene, SceneExtra};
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
                extra: SceneExtra { games: &games, rows: &rows, section: Some("Platforms"), rail: None, row: 0, desk },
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
        ("{collection.count} > 0 && {collection.name} != e0-carousel-cond", C),
        ("{collection.countlabel} e0-carousel-subtext", T),
        ("{collection.name} e0-carousel-caption", T),
        ("{collection.cover} e0-carousel-image", T),
        ("{collection.art.card} e0-carousel-fallback", T),
        ("{collection.name} e0-carousel-text", T),
        ("{collection.key} == e0-collections-hidden", C),
        ("{collection.name} e0-collections-text", T),
        ("({game.installed} || {game.favorite}) && !(e0-image-cond == x)", C),
        ("{art.hero} e0-video", T),
        ("{art.hero} e0-image-path", T),
        ("{art.cover} e0-image-fallback", T),
        ("{game.name} e0-image-fallback-text", T),
        ("{game.year} e0-grid-subtext", T),
        ("{game.playtimelabel} e0-grid-caption", T),
        ("{art.cover} e0-grid-image", T),
        ("{game.name} e0-grid-text", T),
        ("{art.banner} e0-tile-background", T),
        ("{art.logo} e0-tile-selector", T),
        ("{item.focused} || !({game.genres} contains e0-item-cond)", C),
        ("{game.sourcekey} e0-item-text", T),
        ("{game.genres[0]} != e0-chips-cond", C),
        ("{game.genrelist} | {game.controllershort} | e0-chips", Chips),
        ("{game.achievementspercent}e0-fill", T),
        ("{game.rating}e0-rating", T),
        ("{theme.dir}/e0-filled.png", T),
        ("{theme.dir}/e0-unfilled.png", T),
        ("{game.lastplayed}e0-date", T),
        ("{game.sourcekey} in [e0-stack-cond, x]", C),
        ("'e0 && stack' != {game.name}", C),
        ("{game.developer} e0-stack-text", T),
        ("{art.logo} e0-stack-image", T),
        ("{game.name} e0-stack-fallback", T),
        ("{game.year} | e0-stack-chips", Chips),
        ("{game.added}e0-stack-date", T),
        ("!({game.name} contains e0-box-cond)", C),
        ("{game.publisher} e0-box-text", T),
        ("{game.name} e0-textlist-cond", C),
        ("{game.name} e0-textlist-text", T),
        ("{theme.dir}/e0-selector.png", T),
        ("{game.description} e0-details-text", T),
        ("{art.cover} e0-rows-image", T),
        ("{art.banner} e0-rows-fallback", T),
        ("{game.name} e0-rows-text", T),
        ("{collection.name} e0-rows-title", T),
        ("{game.year} e0-rows-subtext", T),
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

/// A text first met somewhere else (another thread's drawing) is still prepared with its view.
#[test]
fn a_text_drawn_elsewhere_first_counts_as_prepared() {
    let text = "{game.name} e0-elsewhere";
    std::thread::spawn(move || {
        let g = game(3);
        let b = crate::theme::render::Binder::default().with_game(Some(&g));
        assert_eq!(b.resolve(text, false), "Game 3 e0-elsewhere");
    })
    .join()
    .unwrap();
    let file =
        ThemeFile::parse(&format!("[[games.elements]]\ntype = \"text\"\nsize = [0.5, 0.1]\ntext = \"{text}\"\n"))
            .unwrap();
    assert_eq!(compiled_while_drawing(&Theme::new("elsewhere", file, None), &[ViewKind::Games.into()]), 0);
}
