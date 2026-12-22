//! Scroll boxes (`type = "scroll"`, desktop parts). A scroll box's content is laid out at its
//! full length (boxes.rs) and its pieces are kept where that puts them; each frame they are
//! moved up or along by how far the box is scrolled and cut to the box. The wheel scrolls the
//! innermost scroll box under the pointer that can still go its way; how far each is scrolled is
//! kept in egui's memory for the game shown, so another game starts at the top.

#[cfg(test)]
mod tests;

use super::boxes::{Piece, What, in_frame};
use super::plan::Hits;
use super::*;
use crate::theme::layout as engine;

/// Where a piece is this frame: its rect moved by the scroll boxes it is in and what it is cut
/// to (part coordinates).
#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub rect: engine::Rect,
    pub clip: Option<engine::Rect>,
}

/// How far the scroll box with state key `key` is scrolled, for the game shown.
fn offset_id(ui: &egui::Ui, key: usize, game: Option<i64>) -> egui::Id {
    ui.scope_id().with("theme-scroll").with(key).with(game)
}

/// Where each of `pieces` is with its scroll boxes scrolled as `offset` says, None for a part
/// without one (each piece is where it was laid out). A piece in a scroll box keeps only what
/// boxes inside the box's content cut it to (boxes.rs), so the box's own cut is laid on here,
/// unmoved. None is scrolled past the end of its content, which may have got shorter since the
/// wheel last turned (another tab, a section closed, a taller window).
pub(super) fn place(pieces: &[Piece], offset: impl Fn(usize) -> Vec2) -> Option<Vec<Placed>> {
    if !pieces.iter().any(|p| matches!(p.what, What::Box { room: Some(_), .. })) {
        return None;
    }
    // The scroll boxes the piece is in, innermost last: where their pieces end, how far those
    // are moved, and the box's view.
    let mut open: Vec<(usize, Vec2, engine::Rect)> = vec![];
    let mut out = Vec::with_capacity(pieces.len());
    for (i, p) in pieces.iter().enumerate() {
        while open.last().is_some_and(|(end, ..)| *end <= i) {
            open.pop();
        }
        let (moved, placed) = match open.last() {
            Some(&(_, by, view)) => {
                let rect = moved(p.rect, by);
                let clip = p.clip.map_or(view, |c| moved(c, by).intersect(&view));
                (by, Placed { rect, clip: Some(clip) })
            }
            None => (Vec2::ZERO, Placed { rect: p.rect, clip: p.clip }),
        };
        if let What::Box { room: Some(room), end, .. } = p.what {
            let view = placed.clip.map_or(placed.rect, |c| c.intersect(&placed.rect));
            open.push((end, moved - offset(p.key).min(room.into()), view));
        }
        out.push(placed);
    }
    Some(out)
}

fn moved(r: engine::Rect, by: Vec2) -> engine::Rect {
    engine::Rect::new(r.x + by.x, r.y + by.y, r.w, r.h)
}

impl Hits<'_> {
    /// Scroll the innermost scroll box of `pieces` (placed as `placed` says, the part's corner
    /// at `at`) that the pointer is on and that can still go the way the wheel turns, taking the
    /// wheel's turns: one at its end, or whose content fits, leaves them to the box around it.
    /// Says whether one moved. A popup over the part keeps the wheel from it.
    pub(super) fn scroll(&mut self, pieces: &[Piece], placed: &[Placed], at: Vec2, game: Option<i64>) -> bool {
        let turns = self.ctx().input(|i| i.smooth_scroll_delta);
        if turns == Vec2::ZERO {
            return false;
        }
        // The scroll box on top under the pointer and those around it, outermost first: where
        // their pieces end, their state keys and how far their content can go.
        let mut under: Vec<(usize, usize, [f32; 2])> = vec![];
        for (i, (p, placed)) in pieces.iter().zip(placed).enumerate() {
            let What::Box { room: Some(room), end, .. } = p.what else { continue };
            // Content that fits (to half a point) has nowhere to go.
            let room = room.map(|r| if r < 0.5 { 0.0 } else { r });
            if room == [0.0; 2] {
                continue;
            }
            let view = placed.clip.map_or(placed.rect, |c| c.intersect(&placed.rect));
            if self.pointer_on(in_frame(view, at)) {
                under.retain(|(end, ..)| *end > i);
                under.push((end, p.key, room));
            }
        }
        for (_, key, room) in under.into_iter().rev() {
            // A box that scrolls only along takes the wheel's turns that way too.
            let by = if room[1] == 0.0 && turns.x == 0.0 { vec2(turns.y, 0.0) } else { turns };
            // From where it shows, which isn't past the content's end (`place`).
            let was = self.offset(key, game).min(room.into());
            let now = vec2((was.x - by.x).clamp(0.0, room[0]), (was.y - by.y).clamp(0.0, room[1]));
            if now != was {
                let id = offset_id(self.ui_ref(), key, game);
                self.ctx().data_mut(|d| d.insert_temp(id, now));
                self.ctx().input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
                return true;
            }
        }
        false
    }

    /// How far the scroll box with state key `key` is scrolled for `game`.
    pub(super) fn offset(&self, key: usize, game: Option<i64>) -> Vec2 {
        let id = offset_id(self.ui_ref(), key, game);
        self.ctx().data(|d| d.get_temp(id)).unwrap_or_default()
    }
}
