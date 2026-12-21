//! Controller-mode gamer card (Start → Library → Gamer card, or the home screen's level chip):
//! the card on the left, the games by tier on the right, the rarest awards under the card.
//! ↑ / ↓ go through the games, LT / RT a page, X saves the card as a picture, B goes back.

use super::achievements::glide;
use super::look::Look;
use crate::achievements::card::{Card, STYLE_GAME, STYLE_PICTURE};
use crate::app::AppState;
use crate::images::ImgSize;
use crate::input::Nav;
use crate::theme::render::draw::{Button, Hint, cr, fade, layout_line};
use crate::ui::gamer_card::{self as gc, paint};
use egui::{Rect, Stroke, StrokeKind, pos2, vec2};

/// The open card.
#[derive(Default)]
pub struct CardView {
    /// The gamer card's icons, this frame.
    icons: gc::icons::IconSet,
    sel: usize,
    sel_anim: f32,
    scroll: f32,
    scroll_init: bool,
    rows: usize,
    page: usize,
    /// X pressed: take the card's picture next frame.
    save: bool,
    shot: Option<gc::Shot>,
    message: Option<String>,
}

impl CardView {
    /// Handle one press; false when the card closes.
    pub fn nav(&mut self, nav: Nav) -> bool {
        let page = self.page.max(1) as isize;
        match nav {
            Nav::Back | Nav::Menu | Nav::Guide => return false,
            Nav::Up => self.move_sel(-1),
            Nav::Down => self.move_sel(1),
            Nav::JumpUp => self.move_sel(-page),
            Nav::JumpDown => self.move_sel(page),
            Nav::Favorite if self.shot.is_none() => self.save = true,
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
    pub fn draw(&mut self, ui: &egui::Ui, st: &mut AppState, screen: Rect, look: &Look, dt: f32) -> bool {
        let ctx = ui.ctx().clone();
        if let Some(shot) = &self.shot
            && let Some(img) = shot.poll()
        {
            self.message = Some(gc::finish_shot(&ctx, st, shot, img));
            self.shot = None;
        }
        let p = ui.painter_at(screen);
        p.rect_filled(screen, 0.0, look.bg);
        let card = gc::card(st);
        let model = gc::model(st);
        self.icons = gc::icons::resolve(st);
        let icons = self.icons.clone();
        let left = screen.left() + 0.05 * look.sw;
        let right = screen.right() - 0.05 * look.sw;
        let top = screen.top() + 0.05 * look.sh;
        let hg = p.layout_no_wrap("GAMER CARD".into(), look.bold(0.0165), look.dim);
        let hh = hg.size().y;
        p.galley(pos2(left, top), hg, look.dim);
        // The card.
        let cw = (0.58 * look.sw).min((0.62 * look.sh) * paint::ASPECT);
        let card_rect = Rect::from_min_size(pos2(left, top + hh + look.h(0.02)), vec2(cw, cw / paint::ASPECT));
        if let Some(m) = &model {
            let style = gc::style(&st.config.gamer_card.style);
            let back = match style.art {
                Some(_) => gc::art(&ctx, style, false)
                    .map(|t| paint::Backdrop::Texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)))),
                None if [STYLE_GAME, STYLE_PICTURE].contains(&style.id) => {
                    gc::picture_path(st, card.as_deref().and_then(Card::best_game))
                        .and_then(|path| st.images.get(&path, ImgSize::Full))
                        .map(|t| {
                            let [w, h] = t.size();
                            paint::Backdrop::Texture(t.id(), paint::cover_uv(w as f32, h as f32))
                        })
                }
                None => None,
            }
            .unwrap_or(paint::Backdrop::Plain);
            let frame = gc::art(&ctx, style, true).map(|t| t.id());
            let fonts = paint::Fonts { regular: look.regular.clone(), bold: look.bold.clone() };
            paint::paint(&p, card_rect, m, &style.palette, &back, frame, &fonts, &icons);
        }
        if std::mem::take(&mut self.save) {
            self.shot = Some(gc::Shot::take(&ctx, card_rect, false));
            self.message = None;
        }
        // Under the card: the rarest awards, or the last save's answer.
        let below = card_rect.bottom() + look.h(0.03);
        if let Some(m) = &self.message {
            let g = layout_line(&p, m, look.font(0.022), look.dim, cw);
            p.galley(pos2(left, below), g, look.dim);
        } else if let Some(c) = &card {
            self.paint_rarest(
                &p,
                st,
                look,
                c,
                Rect::from_min_max(pos2(left, below), pos2(left + cw, screen.bottom() - 0.1 * look.sh)),
            );
        }
        // RetroAchievements records come from the library's counts: say so while they are off.
        let a = &st.config.achievements;
        if a.retroachievements && a.ra_ready() && !a.library_counts {
            let note = "RetroAchievements games show here once \"Achievement counts in the library\" is on \
                        (Settings → Visuals); until then only those whose page you opened.";
            let g = p.layout(note.into(), look.font(0.017), look.dim, cw);
            p.galley(pos2(left, screen.bottom() - 0.1 * look.sh - g.size().y), g, look.dim);
        }
        // The games.
        let lx = card_rect.right() + 0.035 * look.sw;
        let list_top = card_rect.top();
        let hg = p.layout_no_wrap("YOUR GAMES".into(), look.bold(0.0165), look.dim);
        p.galley(pos2(lx, top), hg, look.dim);
        let list = Rect::from_min_max(pos2(lx, list_top), pos2(right, screen.bottom() - 0.1 * look.sh));
        let animating = match &card {
            Some(c) if !c.games.is_empty() => self.paint_games(&p, st, look, c, list, dt),
            _ => {
                self.rows = 0;
                let g = p.layout(
                    "No achievements on your card yet. Play a Steam game, or an emulated game with RetroAchievements set up, and it fills in."
                        .into(),
                    look.font(0.022),
                    look.dim,
                    list.width(),
                );
                p.galley(list.min, g, look.dim);
                false
            }
        };
        let hb = Rect::from_min_max(
            pos2(screen.left() + 0.04 * look.sw, screen.bottom() - 0.075 * look.sh),
            pos2(screen.right() - 0.045 * look.sw, screen.bottom() - 0.015 * look.sh),
        );
        let hints = [
            Hint::new(Button::B, "Back"),
            Hint::new(Button::X, "Save picture"),
            Hint::pair(Button::LT, Button::RT, "Page"),
        ];
        look.paint_screen_hints(&p, hb, &hints, fade(look.text, 0.85));
        animating || self.shot.is_some()
    }

    fn paint_rarest(&self, p: &egui::Painter, st: &mut AppState, look: &Look, c: &Card, area: Rect) {
        if c.rarest.is_empty() {
            return;
        }
        let hg = p.layout_no_wrap("RAREST AWARDS".into(), look.bold(0.0145), look.dim);
        let y0 = area.top();
        p.galley(pos2(area.left(), y0), hg, look.dim);
        let tile_w = (area.width() - 2.0 * look.h(0.015)) / 3.0;
        let tile_h = look.h(0.085);
        for (k, (id, s)) in c.rarest.iter().take(3).enumerate() {
            let r = Rect::from_min_size(
                pos2(area.left() + k as f32 * (tile_w + look.h(0.015)), y0 + look.h(0.032)),
                vec2(tile_w, tile_h),
            );
            if r.bottom() > area.bottom() + look.h(0.04) {
                break;
            }
            p.rect_filled(r, cr(look.h(0.012)), look.surface_alt);
            let icon =
                Rect::from_center_size(pos2(r.left() + tile_h / 2.0, r.center().y), vec2(tile_h * 0.62, tile_h * 0.62));
            let grade =
                crate::achievements::card::Grade::of(s.rarity).unwrap_or(crate::achievements::card::Grade::Uncommon);
            match s.icon.as_ref().and_then(|i| st.images.get(std::path::Path::new(i), ImgSize::Icon)) {
                Some(t) => {
                    p.image(t.id(), icon, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                }
                None => paint::rarity_mark(p, &self.icons, icon.center(), icon.height() * 0.45, grade, 1.0),
            }
            let x = r.left() + tile_h;
            let w = r.right() - x - look.h(0.01);
            let ng = layout_line(p, &s.name, look.medium(0.02), look.text, w);
            p.galley(pos2(x, r.top() + look.h(0.012)), ng, look.text);
            let sub = format!("{} · {}", s.rarity.map(gc::percent).unwrap_or_default(), crate::ui::game_name(st, *id));
            let sg = layout_line(p, &sub, look.font(0.017), paint::grade_colour(grade), w);
            p.galley(pos2(x, r.top() + look.h(0.045)), sg, paint::grade_colour(grade));
        }
    }

    fn paint_games(&mut self, p: &egui::Painter, st: &AppState, look: &Look, c: &Card, list: Rect, dt: f32) -> bool {
        let n = c.games.len();
        self.rows = n;
        let font = look.medium(0.022);
        let small = look.font(0.017);
        let pad = look.h(0.012);
        let row_h = look.h(0.074);
        let pitch = row_h + look.h(0.006);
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
        for (k, g) in c.games.iter().enumerate().take(last).skip(first) {
            let r = Rect::from_min_size(
                pos2(list.left(), list.top() - self.scroll + k as f32 * pitch),
                vec2(list.width(), row_h),
            );
            let badge = pos2(r.left() + pad + row_h * 0.3, r.center().y);
            paint::tier_badge(&lp, &self.icons, badge, row_h * 0.26, g.tier, look.bg, 1.0);
            let x = r.left() + 2.0 * pad + row_h * 0.6;
            let w = r.right() - pad - x;
            let ng = layout_line(&lp, &crate::ui::game_name(st, g.id), font.clone(), look.text, w);
            lp.galley(pos2(x, r.top() + pad * 0.7), ng, look.text);
            let line =
                format!("{} · {} of {} · {} points", g.tier.label(), g.earned, g.total, paint::grouped(g.points));
            let lg = layout_line(&lp, &line, small.clone(), look.dim, w);
            lp.galley(pos2(x, r.top() + pad * 0.7 + look.h(0.03)), lg, look.dim);
            let bar = Rect::from_min_max(
                pos2(x, r.bottom() - pad * 0.9),
                pos2(r.right() - pad, r.bottom() - pad * 0.9 + look.h(0.0035)),
            );
            lp.rect_filled(bar, cr(look.h(0.002)), fade(look.text, 0.12));
            let mut fill = bar;
            fill.set_width(bar.width() * (g.points as f32 / g.possible.max(1) as f32).clamp(0.0, 1.0));
            lp.rect_filled(fill, cr(look.h(0.002)), paint::tier_colour(g.tier));
        }
        lp.rect_stroke(ring, cr(look.h(0.012)), Stroke::new(look.h(0.0035), look.selection), StrokeKind::Inside);
        moving
    }
}

/// The home screen's level chip (Settings → Visuals → Gamer card on the home screen): where it
/// goes, left of the clock line. None: nothing to show.
pub fn chip_text(st: &AppState) -> Option<String> {
    if !st.config.gamer_card.home_chip || !gc::shown(&st.config.gamer_card, &st.config.achievements) {
        return None;
    }
    let c = gc::card(st)?;
    Some(format!("Level {}", c.level.level))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_move_through_the_games_x_saves_and_back_closes() {
        let mut v = CardView { rows: 12, page: 4, ..Default::default() };
        assert!(v.nav(Nav::Up));
        assert_eq!(v.position(), 0);
        v.nav(Nav::Down);
        v.nav(Nav::JumpDown);
        assert_eq!(v.position(), 5);
        for _ in 0..5 {
            v.nav(Nav::JumpDown);
        }
        assert_eq!(v.position(), 11);
        assert!(v.nav(Nav::Favorite));
        assert!(v.save, "X takes the card's picture");
        assert!(!v.nav(Nav::Back));
        assert!(!v.nav(Nav::Guide));
    }
}
