//! The Check page's lines about where a limit cuts a desktop part off. How much a part holds
//! follows the game it shows, so each part is laid out for the preview's game, out of sight,
//! and the renderer says what it left out or no longer makes ahead.

use super::doc::Doc;
use super::preview::Preview;
use super::validate::{Finding, Level, fixed_looks_past_ahead, fixed_texts_too_long};
use crate::app::AppState;
use crate::theme::render::{Cut, DeskScene, DeskUi, ItemPlace, Items, Limit, Renderer, Scene, SceneExtra};
use crate::theme::{DeskPart, Theme, ViewKind, ViewRef};
use egui::{Rect, Ui, vec2};

/// The most tiles or list rows a window has room for: small covers on a large screen.
const ON_SCREEN: usize = 200;

/// What the lines were found for: the theme (its changes and colour scheme), the library, and
/// the collection and game the preview shows.
type FoundFor = (u64, Option<String>, u64, usize, usize);

/// The lines of the last look, and what they were found for.
#[derive(Default)]
pub struct Cuts(Option<(FoundFor, Vec<Finding>)>);

impl Preview {
    /// Where a limit cuts a desktop part off for the preview's game. Looked for again when the
    /// theme or the game changes, but not during a drag, which changes the theme each frame.
    pub fn cuts(&mut self, ui: &mut Ui, st: &mut AppState, doc: &Doc) -> &[Finding] {
        let found_for = (doc.rev, self.scheme.clone(), st.library.generation, self.game_coll, self.game_sel);
        let known = self.cuts.0.as_ref().is_some_and(|(of, _)| *of == found_for);
        if !known && !ui.input(|i| i.pointer.any_down()) {
            let found = if doc.file.desktop.views.is_empty() { vec![] } else { self.find_cuts(ui, st, doc) };
            self.cuts.0 = Some((found_for, found));
        }
        self.cuts.0.as_ref().map_or(&[], |(_, found)| found)
    }

    fn find_cuts(&mut self, ui: &mut Ui, st: &mut AppState, doc: &Doc) -> Vec<Finding> {
        let theme = self.ensure_theme(doc);
        self.ensure_data(&st.library);
        let (list, shown) = self.games();
        let name = shown.map(|i| st.library.games[i].name.clone());
        let mut found = vec![];
        for part in DeskPart::ALL {
            for cut in cuts_of(ui, st, &theme, part, list, shown) {
                // What the file alone makes certain has its line already.
                let certain = match cut.limit {
                    Limit::Reading => fixed_texts_too_long(&doc.file, part),
                    Limit::Ahead => fixed_looks_past_ahead(&doc.file, part),
                    _ => false,
                };
                if !certain {
                    found.push(finding(&cut, name.as_deref()));
                }
            }
        }
        found
    }
}

/// Lay `part` out with a renderer of its own, once, or for a tile, list row or group header
/// once for each of the first games in `list`, as the window does in one frame.
fn cuts_of(
    ui: &mut Ui,
    st: &mut AppState,
    theme: &Theme,
    part: DeskPart,
    list: &[usize],
    shown: Option<usize>,
) -> Vec<Cut> {
    let mut renderer = Renderer::new();
    let Some(prepared) = renderer.prepare(theme, ViewRef::Desktop(part), None, None) else { return vec![] };
    let cover_width = st.config.desktop.cover_width;
    let cover_height = cover_width * 1.5;
    let desk_ui = DeskUi { show_names: true, background_image: true, cover_width, cover_height };
    let repeated = matches!(part, DeskPart::Tile | DeskPart::Row | DeskPart::Group);
    let size = if repeated { vec2(cover_width, cover_height) } else { vec2(1600.0, 900.0) };
    let rect = Rect::from_min_size(ui.max_rect().min, size);
    let items: Vec<Option<usize>> =
        if repeated { list.iter().take(ON_SCREEN).copied().map(Some).collect() } else { vec![shown] };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).invisible());
    child.set_clip_rect(rect);
    let mut cuts: Vec<Cut> = vec![];
    for (index, game) in items.iter().enumerate() {
        let game = game.map(|i| &st.library.games[i]);
        let place = ItemPlace { index, count: items.len(), ..ItemPlace::default() };
        let item = game.filter(|_| repeated).map(|g| g.id as u64);
        let scene = Scene {
            kind: ViewKind::Games,
            game,
            collection: None,
            items: Items::Games { games: &st.library.games, indices: list },
            selected: 0,
            list_id: 0,
            hints: &[],
            prompts: Default::default(),
            opacity: 1.0,
            interactive: false,
            extra: SceneExtra {
                section: game.filter(|_| part == DeskPart::Group).map(|g| g.name.as_str()),
                desk: Some(DeskScene { part, item, ui: desk_ui, place }),
                ..SceneExtra::default()
            },
        };
        for cut in renderer.draw(&mut child, rect, theme, &prepared, &st.fonts, &mut st.images, &scene).cuts {
            if !cuts.iter().any(|c| c.limit == cut.limit) {
                cuts.push(cut);
            }
        }
    }
    cuts
}

/// The line for `cut`, found with the game `game` shown.
fn finding(cut: &Cut, game: Option<&str>) -> Finding {
    let element = if cut.id.is_empty() { format!("a {} without an id", cut.kind) } else { format!("“{}”", cut.id) };
    let shown = game.map(|g| format!("With “{g}” shown, ")).unwrap_or_default();
    let text = match cut.limit {
        Limit::Copies => format!(
            "the list that {element} repeats over has more than 500 items. Lodestar lays out the first 500 only."
        ),
        Limit::Elements => format!(
            "this part has more than 5,000 elements, counting every copy a repeat makes. It is cut off at {element}, \
             and nothing after it is drawn. Use fewer elements in the boxes that repeat, or put fewer repeats inside \
             each other."
        ),
        Limit::Reading => format!(
            "this part has more to read and draw than Lodestar does for one part: texts, lists and conditions, \
             gradients and tiled pictures, once for every copy. It is cut off at {element}, and nothing after it is \
             drawn. Shorten its texts and conditions, or repeat fewer elements."
        ),
        Limit::Letters => format!(
            "its texts, with those of the other parts, take more letters than Lodestar draws in one frame. A letter \
             counts once for every font and size it is shown in, a large one for more. It is cut off at {element}, \
             and nothing after it is drawn. Use fewer text sizes, or smaller ones."
        ),
        Limit::Looks => format!(
            "states give its elements more than 6,000 different looks at once. From {element} on, elements that \
             need another look are drawn without their states. Give fewer elements states."
        ),
        Limit::Ahead => format!(
            "this part has more looks for the pointer (hover and press), counting every copy a repeat makes, than \
             Lodestar makes ahead: 1,000 at most, fewer when their texts or lists are very long. From {element} on, a \
             look may be made only when the pointer first needs it. Nothing is left out. To have them all made ahead, \
             repeat fewer elements, or give fewer of them such states."
        ),
        Limit::Tiles => "a window full of these holds more than Lodestar draws at once, so the last ones are cut off \
                         or stay empty. Use fewer elements, or shorter texts and conditions."
            .to_string(),
    };
    let text = format!("[desktop.views.{}] {shown}{text}", cut.part.key());
    let level = if cut.limit == Limit::Ahead { Level::Note } else { Level::Warning };
    Finding { level, text, at: None, key: Some(format!("desktop.views.{}", cut.part.key())) }
}

#[cfg(test)]
mod tests;
