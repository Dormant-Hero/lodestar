//! Conditions and templates through the renderer's own path: a theme prepared with
//! `Renderer::prepare` and drawn headless with `Renderer::draw`.

use crate::images::ImageCache;
use crate::library::{Collection, CollectionKind};
use crate::model::{Game, Source};
use crate::theme::fonts::FontRegistry;
use crate::theme::render::{CollectionItem, Items, Renderer, Scene, SceneExtra};
use crate::theme::{Theme, ThemeFile, ViewKind};

fn game(id: i64) -> Game {
    Game {
        id,
        source: Source::Steam,
        favorite: id % 2 == 0,
        meta: crate::model::Metadata { genres: vec!["Puzzle".into()], ..Default::default() },
        ..Game::blank(&format!("Game {id}"))
    }
}

/// Prepares and draws `kinds` of `theme` for `frames` frames with a few selections each.
fn draw(theme: &Theme, kinds: &[ViewKind], frames: usize) {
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
    for &kind in kinds {
        for sel in [0, 3, 7, 11] {
            let coll = &colls[sel % colls.len()];
            let Some(p) = r.prepare(theme, kind, Some(&coll.collection), None) else { continue };
            let items = match kind {
                ViewKind::Collections => Items::Collections(&colls),
                _ => Items::Games { games: &games, indices: &indices },
            };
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
                extra: SceneExtra { games: &games, section: Some("Platforms"), ..Default::default() },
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
        .spawn(move || draw(&theme, &[ViewKind::Games], 2))
        .unwrap()
        .join()
        .unwrap();
}
