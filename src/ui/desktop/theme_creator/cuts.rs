//! The Check page's lines about where a limit cuts a desktop part off. How much a part holds
//! follows the game it shows, so each part is laid out for the preview's game, out of sight, in
//! the largest window, and the renderer says what it left out or no longer makes ahead. A font of
//! the theme that is too slow for the parts, or for the controller screens, has a line here too.

use super::doc::Doc;
use super::preview::Preview;
use super::validate::{Finding, Level, fixed_looks_past_ahead, fixed_texts_too_long};
use crate::app::AppState;
use crate::theme::render::{Cut, DeskScene, DeskUi, ItemPlace, Items, Limit, Renderer, Scene, SceneExtra};
use crate::theme::{DeskPart, Theme, ViewKind, ViewRef};
use egui::{Rect, Ui, Vec2, vec2};
use std::path::Path;

/// The largest window a part is drawn in, in points: 4K at the smallest interface size.
const WINDOW: Vec2 = vec2(5120.0, 2880.0);
/// The smallest covers, and how many of them it shows, their names left out: 46 across, 19 rows.
const SMALLEST_COVER: Vec2 = vec2(100.0, 150.0);
const TILES: usize = 46 * 19;
/// How many list rows or group headers it shows.
const ROWS: usize = 130;

/// How often the parts are looked at again at most while pictures of theirs still load.
const LOOKS: u8 = 60;

/// What the lines were found for: the theme (its changes and colour scheme), the library, the
/// fonts in use, and the collection and game the preview shows.
type FoundFor = (u64, Option<String>, u64, u64, usize, usize);

/// The lines of the last look, and what they were found for.
#[derive(Default)]
pub struct Cuts {
    found_for: Option<FoundFor>,
    found: Vec<Finding>,
    /// How often to look again, as pictures were still loading: a tiled one counts for nothing
    /// until it is there, and one no longer asked for isn't loaded.
    again: u8,
    /// The frame of the last look.
    looked_in: u64,
}

impl Preview {
    /// Where a limit cuts a desktop part off for the preview's game. Looked for again when the
    /// theme, its fonts or the game change, but not during a drag, which changes the theme each frame.
    pub fn cuts(&mut self, ui: &mut Ui, st: &mut AppState, doc: &Doc) -> &[Finding] {
        let generations = (st.library.generation, st.fonts.generation());
        let found_for = (doc.rev, self.scheme.clone(), generations.0, generations.1, self.game_coll, self.game_sel);
        let known = self.cuts.found_for.as_ref() == Some(&found_for);
        let frame = ui.ctx().cumulative_frame_nr();
        let again = self.cuts.again > 0 && self.cuts.looked_in != frame;
        if (!known || again) && !ui.input(|i| i.pointer.any_down()) {
            let left = if known { self.cuts.again - 1 } else { LOOKS };
            let drawn = !doc.file.desktop.views.is_empty();
            let mut found = if drawn { self.find_cuts(ui, st, doc) } else { vec![] };
            if doc.file.theme.controller_mode {
                let theme = self.ensure_theme(doc);
                let line =
                    |file| slow_font(file, &theme, "The controller screens use Lodestar's own font in its place.");
                found.extend(st.fonts.heavy_fonts(&theme).into_iter().map(line));
            }
            let again = if drawn && st.images.waiting() > 0 { left } else { 0 };
            self.cuts = Cuts { found_for: Some(found_for), found, again, looked_in: frame };
        }
        &self.cuts.found
    }

    fn find_cuts(&mut self, ui: &mut Ui, st: &mut AppState, doc: &Doc) -> Vec<Finding> {
        #[cfg(test)]
        tests::looked();
        let theme = self.ensure_theme(doc);
        self.ensure_data(&st.library);
        let (list, shown) = self.games();
        let name = shown.map(|i| st.library.games[i].name.clone());
        let mut found = vec![];
        // One for all the parts, as a window has: they share the letters of a frame.
        let mut renderer = Renderer::new();
        for part in DeskPart::ALL {
            for cut in cuts_of(&mut renderer, ui, st, &theme, part, list, shown) {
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
        let instead = "The parts of the desktop use Lodestar's own font in its place, until the theme's fonts are loaded \
                       again.";
        found.extend(st.fonts.slow_fonts(&theme).into_iter().map(|file| slow_font(file, &theme, instead)));
        found
    }
}

/// Lay `part` out once, or a tile, list row or group header as often as the window shows it, for
/// the games in `list` over and over.
fn cuts_of(
    renderer: &mut Renderer,
    ui: &mut Ui,
    st: &mut AppState,
    theme: &Theme,
    part: DeskPart,
    list: &[usize],
    shown: Option<usize>,
) -> Vec<Cut> {
    let Some(prepared) = renderer.prepare(theme, ViewRef::Desktop(part), None, None) else { return vec![] };
    let [cover_width, cover_height] = SMALLEST_COVER.into();
    let desk_ui = DeskUi { show_names: true, background_image: true, cover_width, cover_height };
    let (count, size) = match part {
        DeskPart::Tile => (TILES, SMALLEST_COVER),
        DeskPart::Row | DeskPart::Group => (ROWS, vec2(WINDOW.x, WINDOW.y / ROWS as f32)),
        _ => (1, WINDOW),
    };
    let repeated = count > 1;
    let rect = Rect::from_min_size(ui.max_rect().min, size);
    let items: Vec<Option<usize>> =
        if repeated { list.iter().cycle().take(count).copied().map(Some).collect() } else { vec![shown] };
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
        Limit::Control(name) => format!(
            "this part has more than one slot for “{name}”. Lodestar draws each of its controls once in a part, a \
             tile, a row or a header, in the first slot in view. The others stay empty, from {element} on. Remove \
             them, or let only one show at a time."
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

/// The line for the font in `file`, which is too slow. `instead` says what is drawn in another.
fn slow_font(file: &Path, theme: &Theme, instead: &str) -> Finding {
    let name = theme.dir().and_then(|dir| file.strip_prefix(dir).ok()).unwrap_or(file).display();
    let text = format!(
        "The font “{name}” takes too long to draw. {instead} Use another font, or a simpler version of this one."
    );
    Finding { level: Level::Warning, text, at: None, key: None }
}

#[cfg(test)]
mod tests;
