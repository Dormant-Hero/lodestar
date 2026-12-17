//! Controller-mode list of a game's play sessions (the game menu's "Play history"): when each
//! one started and how long it lasted, newest first, over the game's blurred background as the
//! Achievements list is. ↑ / ↓ move, LT / RT page, B goes back to where it was opened. The
//! themed game page itself doesn't change.

use super::achievements::{glide, paint_backdrop};
use super::look::Look;
use crate::history::{self, Session};
use crate::images::ImageCache;
use crate::input::Nav;
use crate::model::{Game, GameId};
use crate::theme::render::draw::{Button, Hint, cr, fade, layout_line};
use egui::{Rect, Stroke, StrokeKind, pos2, vec2};

/// The open list.
pub struct HistoryList {
    pub game: GameId,
    /// Selected row (0 = newest) and the gliding highlight.
    sel: usize,
    sel_anim: f32,
    scroll: f32,
    scroll_init: bool,
    /// Rows the list had last frame, and whole rows on screen (LT / RT page by it).
    rows: usize,
    page: usize,
}

impl HistoryList {
    pub fn new(game: GameId) -> HistoryList {
        HistoryList { game, sel: 0, sel_anim: 0.0, scroll: 0.0, scroll_init: false, rows: 0, page: 6 }
    }

    /// Handle one press; false when the list closes.
    pub fn nav(&mut self, nav: Nav) -> bool {
        let page = self.page.max(1) as isize;
        match nav {
            Nav::Back | Nav::Menu | Nav::Guide => return false,
            Nav::Up => self.move_sel(-1),
            Nav::Down => self.move_sel(1),
            Nav::JumpUp => self.move_sel(-page),
            Nav::JumpDown => self.move_sel(page),
            _ => {}
        }
        true
    }

    fn move_sel(&mut self, by: isize) {
        let last = self.rows.saturating_sub(1) as isize;
        self.sel = (self.sel as isize + by).clamp(0, last) as usize;
    }

    /// What the sounds compare before and after a press.
    pub fn position(&self) -> usize {
        self.sel
    }

    /// Draw over `screen`; true while something glides.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &egui::Ui,
        screen: Rect,
        look: &Look,
        images: &mut ImageCache,
        game: &Game,
        sessions: &[Session],
        dt: f32,
    ) -> bool {
        self.rows = sessions.len();
        let p = ui.painter_at(screen);
        paint_backdrop(&p, screen, look, images, game);
        let left = screen.left() + 0.06 * look.sw;
        let right = screen.right() - 0.06 * look.sw;
        let top = screen.top() + 0.055 * look.sh;
        let hg = p.layout_no_wrap("PLAY HISTORY".into(), look.bold(0.0165), look.dim);
        let hh = hg.size().y;
        p.galley(pos2(left, top), hg, look.dim);
        let count = if sessions.is_empty() { String::new() } else { history::count_line(sessions, history::local) };
        let cg = p.layout_no_wrap(count, look.medium(0.024), look.dim);
        let name_w = right - left - cg.size().x - look.h(0.04);
        let name = layout_line(&p, game.display_name(), look.title(0.046), look.text, name_w);
        let name_y = top + hh + look.h(0.006);
        let name_h = name.size().y;
        p.galley(pos2(left, name_y), name, look.text);
        p.galley(pos2(right - cg.size().x, name_y + name_h - cg.size().y), cg, look.dim);
        let line_y = name_y + name_h + look.h(0.022);
        p.rect_filled(
            Rect::from_min_max(pos2(left, line_y), pos2(right, line_y + look.h(0.0015))),
            0.0,
            fade(look.text, 0.1),
        );
        let list = Rect::from_min_max(pos2(left, line_y + look.h(0.03)), pos2(right, screen.top() + 0.9 * look.sh));
        let animating = if sessions.is_empty() {
            let g = p.layout_no_wrap("Not played since play history began".into(), look.font(0.024), look.dim);
            p.galley(pos2(list.center().x - g.size().x / 2.0, list.top() + look.h(0.12)), g, look.dim);
            false
        } else {
            self.paint_rows(&p, list, look, sessions, dt)
        };
        let hb = Rect::from_min_max(
            pos2(screen.left() + 0.04 * look.sw, screen.bottom() - 0.075 * look.sh),
            pos2(screen.right() - 0.045 * look.sw, screen.bottom() - 0.015 * look.sh),
        );
        let hints = [Hint::new(Button::B, "Back"), Hint::pair(Button::LT, Button::RT, "Page")];
        look.paint_screen_hints(&p, hb, &hints, fade(look.text, 0.85));
        animating
    }

    fn paint_rows(&mut self, p: &egui::Painter, list: Rect, look: &Look, sessions: &[Session], dt: f32) -> bool {
        let font = look.medium(0.026);
        let line_h = p.layout_no_wrap("Ag".into(), font.clone(), look.text).size().y;
        let pad = look.h(0.016);
        let row_h = line_h + 2.0 * pad;
        let pitch = row_h + look.h(0.006);
        let n = sessions.len();
        let avail = list.height();
        let total = n as f32 * pitch;
        self.page = ((avail / pitch).floor() as usize).max(1);
        self.sel = self.sel.min(n.saturating_sub(1));
        let target = if total <= avail {
            0.0
        } else {
            (self.sel as f32 * pitch + row_h / 2.0 - avail / 2.0).clamp(0.0, total - avail)
        };
        let mut moving = false;
        if !self.scroll_init {
            self.scroll = target;
            self.sel_anim = self.sel as f32;
            self.scroll_init = true;
        }
        glide(&mut self.scroll, target, dt, 16.0, 0.5, &mut moving);
        glide(&mut self.sel_anim, self.sel as f32, dt, 18.0, 0.002, &mut moving);
        let lp = p.with_clip_rect(list.expand2(vec2(look.h(0.01), 0.0)));
        let ring = Rect::from_min_size(
            pos2(list.left(), list.top() - self.scroll + self.sel_anim * pitch),
            vec2(list.width(), row_h),
        );
        lp.rect_filled(ring, cr(look.h(0.012)), look.surface_alt);
        let first = ((self.scroll / pitch).floor().max(0.0) as usize).min(n);
        let last = (((self.scroll + avail) / pitch).ceil().max(0.0) as usize + 1).min(n);
        let now = crate::model::now_unix();
        for k in first..last {
            let s = &sessions[n - 1 - k];
            let r = Rect::from_min_size(
                pos2(list.left(), list.top() - self.scroll + k as f32 * pitch),
                vec2(list.width(), row_h),
            );
            let (when, long) = history::row_text(s, now, history::local);
            let lg = p.layout_no_wrap(long, font.clone(), look.text);
            let lx = r.right() - pad - lg.size().x;
            lp.galley(pos2(lx, r.center().y - lg.size().y / 2.0), lg, look.text);
            let wg = layout_line(&lp, &when, font.clone(), look.text, (lx - r.left() - 3.0 * pad).max(10.0));
            lp.galley(pos2(r.left() + pad, r.center().y - wg.size().y / 2.0), wg, look.text);
        }
        lp.rect_stroke(ring, cr(look.h(0.012)), Stroke::new(look.h(0.0035), look.selection), StrokeKind::Inside);
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_move_within_the_list_and_back_closes_it() {
        let mut l = HistoryList::new(1);
        l.rows = 20;
        l.page = 5;
        assert!(l.nav(Nav::Up));
        assert_eq!(l.position(), 0);
        l.nav(Nav::Down);
        l.nav(Nav::JumpDown);
        assert_eq!(l.position(), 6);
        l.nav(Nav::JumpDown);
        l.nav(Nav::JumpDown);
        l.nav(Nav::JumpDown);
        assert_eq!(l.position(), 19);
        assert!(!l.nav(Nav::Back));
        assert!(!l.nav(Nav::Menu));
    }
}
