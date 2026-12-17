//! Controller-mode list of every achievement of a game (the game menu's "Achievements"): icon,
//! name, description, when it was unlocked or "Locked", and how rare it is. LB / RB (or ← / →)
//! pick All / Unlocked / Locked, Y changes the order (unlock date, rarity, name), LT / RT page
//! through a long list (the keyboard's Home / End go to its ends), A shows what a hidden
//! achievement is (and hides it again), B goes back to where it was opened.
//!
//! It reads the game's achievements as the game page does (`ui::achievements::for_game`), which
//! asks only when no fresh answer is there or on its way. So opening it from the grid's game
//! menu before the page has asked starts the game's usual first lookup, and the list says
//! "Looking up achievements…" until the answer comes. Only the rows on screen are laid out and
//! drawn.

use super::look::{BlurredBackdrop, Look};
use crate::achievements::{Achievement, Progress, Service, State};
use crate::images::{ImageCache, ImgSize};
use crate::input::Nav;
use crate::model::{Game, GameId};
use crate::theme::render::draw::{Button, Hint, button_glyph, cr, fade, gradient_rect, layout_line};
use crate::theme::{Fit, TextStyle};
use crate::ui::achievements as ach;
use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
use std::collections::HashSet;
use std::sync::Arc;

/// Which achievements the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Unlocked,
    Locked,
}

impl Filter {
    const ALL: [Filter; 3] = [Filter::All, Filter::Unlocked, Filter::Locked];

    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Unlocked => "Unlocked",
            Filter::Locked => "Locked",
        }
    }

    fn keeps(self, a: &Achievement) -> bool {
        match self {
            Filter::All => true,
            Filter::Unlocked => a.unlocked_at.is_some(),
            Filter::Locked => a.unlocked_at.is_none(),
        }
    }

    fn index(self) -> usize {
        Filter::ALL.iter().position(|f| *f == self).unwrap_or(0)
    }
}

/// The list's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Newest unlock first; locked ones after, in the game's own order.
    #[default]
    UnlockDate,
    /// Rarest first; those without a share of players last.
    Rarity,
    Name,
}

impl Order {
    const ALL: [Order; 3] = [Order::UnlockDate, Order::Rarity, Order::Name];

    fn label(self) -> &'static str {
        match self {
            Order::UnlockDate => "Unlock date",
            Order::Rarity => "Rarity",
            Order::Name => "Name",
        }
    }

    fn next(self) -> Order {
        let i = Order::ALL.iter().position(|o| *o == self).unwrap_or(0);
        Order::ALL[(i + 1) % Order::ALL.len()]
    }
}

/// Indices into `list` of the achievements `filter` keeps, in `order`. Ties keep the game's own
/// order. Names sort by what the list shows, numbers by their value ("Level 9" before "Level
/// 10"), so a hidden achievement still locked sorts as "Hidden achievement" and its place gives
/// nothing away.
pub fn rows(list: &[Achievement], filter: Filter, order: Order) -> Vec<usize> {
    let mut v: Vec<usize> = (0..list.len()).filter(|&i| filter.keeps(&list[i])).collect();
    match order {
        Order::UnlockDate => {
            v.sort_by_key(|&i| (list[i].unlocked_at.is_none(), std::cmp::Reverse(list[i].unlocked_at)))
        }
        Order::Rarity => v.sort_by(|&a, &b| {
            let (ra, rb) = (list[a].rarity, list[b].rarity);
            ra.is_none().cmp(&rb.is_none()).then_with(|| ra.unwrap_or(0.0).total_cmp(&rb.unwrap_or(0.0)))
        }),
        Order::Name => {
            let names: Vec<String> = list.iter().map(|a| ach::shown_name(a).to_lowercase()).collect();
            v.sort_by(|&a, &b| crate::model::natural_cmp(&names[a], &names[b]));
        }
    }
    v
}

/// How many achievements each filter keeps: (all, unlocked, locked).
fn counts(list: &[Achievement]) -> [usize; 3] {
    let unlocked = list.iter().filter(|a| a.unlocked_at.is_some()).count();
    [list.len(), unlocked, list.len() - unlocked]
}

/// A row's first right-hand line: "Unlocked 12 Mar 2026" (just "Unlocked" when the service
/// didn't say when), or "Locked". Nothing while the player's progress isn't known (`synced`
/// false): the header says so once instead of every row claiming "Locked".
pub fn unlocked_line(a: &Achievement, synced: bool) -> String {
    match a.unlocked_at {
        None if !synced => String::new(),
        None => "Locked".into(),
        Some(t) if t <= 0 => "Unlocked".into(),
        Some(t) => {
            let (y, m, d) = crate::model::civil_from_days(t.div_euclid(86400));
            const MONTHS: [&str; 12] =
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("Unlocked {d} {} {y}", MONTHS[(m as usize).clamp(1, 12) - 1])
        }
    }
}

/// A row's second right-hand line: how rare it is, led by "Hardcore" (RetroAchievements) or
/// "Hidden" (a hidden one shown on request).
fn detail_line(a: &Achievement, service: Service, revealed: bool) -> String {
    let lead = if service == Service::RetroAchievements && a.unlocked_at.is_some() && a.hardcore {
        Some("Hardcore")
    } else if revealed && can_reveal(a) {
        Some("Hidden")
    } else {
        None
    };
    match (lead, a.rarity) {
        (Some(l), Some(r)) => format!("{l} · {}", ach::rarity_label(r)),
        (Some(l), None) => l.into(),
        (None, Some(r)) => ach::rarity_label(r),
        (None, None) => String::new(),
    }
}

/// A hidden achievement still locked whose real text is known: A can show it.
fn can_reveal(a: &Achievement) -> bool {
    ach::is_secret(a) && a.secret.as_ref().is_some_and(|s| !s.name.trim().is_empty())
}

/// The name and description a row shows: a hidden achievement still locked keeps its secret
/// unless the player asked to see it.
fn row_text(a: &Achievement, revealed: bool) -> (&str, &str) {
    match &a.secret {
        Some(s) if revealed && can_reveal(a) => (s.name.trim(), s.description.trim()),
        _ if ach::is_secret(a) => (ach::shown_name(a), "Unlock it to find out what it is"),
        _ => (ach::shown_name(a), ach::shown_description(a)),
    }
}

/// The open list.
pub struct AchievementList {
    pub game: GameId,
    progress: Option<Arc<Progress>>,
    filter: Filter,
    order: Order,
    /// Indices into `progress.list`, as shown.
    rows: Vec<usize>,
    /// Selected row (index into `rows`) and the gliding highlight.
    sel: usize,
    sel_anim: f32,
    /// Scroll (points) of the last frame: the target and the gliding value.
    scroll: f32,
    scroll_init: bool,
    /// Whole rows on screen last frame (LT / RT page by it).
    page: usize,
    /// Hidden achievements the player asked to see (ids), for as long as the list is open.
    revealed: HashSet<String>,
    /// Keyboard Home / End held this frame (see [`AchievementList::hold_ends`]).
    ends: (bool, bool),
}

impl AchievementList {
    pub fn new(game: GameId) -> AchievementList {
        AchievementList {
            game,
            progress: None,
            filter: Filter::All,
            order: Order::UnlockDate,
            rows: vec![],
            sel: 0,
            sel_anim: 0.0,
            scroll: 0.0,
            scroll_init: false,
            page: 6,
            revealed: HashSet::new(),
            ends: (false, false),
        }
    }

    /// Keyboard Home / End are held this frame. They come as the same presses as LT / RT
    /// (a page up / down); with them held, those go to the first / last row instead.
    pub fn hold_ends(&mut self, (home, end): (bool, bool)) {
        self.ends = (home, end);
    }

    /// The game's answer this frame: a new list replaces the old one, keeping the selected
    /// achievement when it is still there. A lookup on its way keeps what is shown.
    pub fn update(&mut self, state: Option<&State>) {
        let fresh = match state {
            Some(State::Ready(p)) => Some(p),
            Some(State::Loading) if self.progress.is_some() => return,
            _ => None,
        };
        let same = match (fresh, &self.progress) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || **a == **b,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.progress = fresh.cloned();
            self.rebuild(false);
        }
    }

    fn list(&self) -> &[Achievement] {
        self.progress.as_deref().map_or(&[], |p| p.list.as_slice())
    }

    /// The player's progress is known (see [`Progress::synced`]).
    fn synced(&self) -> bool {
        self.progress.as_ref().is_some_and(|p| p.synced)
    }

    fn selected(&self) -> Option<&Achievement> {
        self.rows.get(self.sel).and_then(|&i| self.list().get(i))
    }

    fn selected_id(&self) -> Option<&str> {
        self.selected().map(|a| a.id.as_str())
    }

    /// Show the selected hidden achievement, or hide it again.
    fn toggle_reveal(&mut self) {
        let Some(id) = self.selected().filter(|a| can_reveal(a)).map(|a| a.id.clone()) else {
            return;
        };
        if !self.revealed.remove(&id) {
            self.revealed.insert(id);
        }
    }

    /// Sort and filter again; the selection stays on the same achievement when it is still
    /// shown, else goes to the top. `snap`: jump there (another filter / order) instead of
    /// gliding.
    fn rebuild(&mut self, snap: bool) {
        let keep = self.selected_id().map(str::to_string);
        // Progress not known: which ones are unlocked isn't either.
        self.rows = if self.synced() || self.filter == Filter::All {
            rows(self.list(), self.filter, self.order)
        } else {
            vec![]
        };
        let list = self.list();
        self.sel = keep.and_then(|id| self.rows.iter().position(|&i| list[i].id == id)).unwrap_or(0);
        if snap {
            self.scroll_init = false;
            self.sel_anim = self.sel as f32;
        }
    }

    fn set_filter(&mut self, f: Filter) {
        if f != self.filter {
            self.filter = f;
            self.rebuild(true);
        }
    }

    fn move_sel(&mut self, d: isize) {
        let n = self.rows.len();
        if n > 0 {
            self.sel = self.sel.saturating_add_signed(d).min(n - 1);
        }
    }

    /// Handle one press; false when the list closes.
    pub fn nav(&mut self, nav: Nav) -> bool {
        let f = self.filter.index();
        let n = Filter::ALL.len();
        match nav {
            Nav::Back | Nav::Menu | Nav::Guide => return false,
            Nav::Up => self.move_sel(-1),
            Nav::Down => self.move_sel(1),
            Nav::JumpUp if self.ends.0 => self.sel = 0,
            Nav::JumpDown if self.ends.1 => self.sel = self.rows.len().saturating_sub(1),
            Nav::JumpUp => self.move_sel(-(self.page.max(1) as isize)),
            Nav::JumpDown => self.move_sel(self.page.max(1) as isize),
            Nav::Left => self.set_filter(Filter::ALL[f.saturating_sub(1)]),
            Nav::Right => self.set_filter(Filter::ALL[(f + 1).min(n - 1)]),
            Nav::PageUp => self.set_filter(Filter::ALL[(f + n - 1) % n]),
            Nav::PageDown => self.set_filter(Filter::ALL[(f + 1) % n]),
            Nav::Search => {
                self.order = self.order.next();
                self.rebuild(true);
            }
            Nav::Accept => self.toggle_reveal(),
            _ => {}
        }
        true
    }

    /// What the sounds compare before and after a press.
    pub fn position(&self) -> (usize, usize, usize, usize) {
        (self.sel, self.filter.index(), self.order as usize, self.revealed.len())
    }

    /// The help bar's buttons: A only on a hidden achievement it can show. Paging last: a
    /// narrow bar leaves it out first.
    fn hints(&self) -> Vec<Hint> {
        let mut v = vec![
            Hint::new(Button::B, "Back"),
            Hint::pair(Button::LB, Button::RB, "Filter"),
            Hint::new(Button::Y, "Sort"),
            Hint::pair(Button::LT, Button::RT, "Page"),
        ];
        if let Some(a) = self.selected().filter(|a| can_reveal(a)) {
            v.insert(0, Hint::new(Button::A, if self.revealed.contains(&a.id) { "Hide" } else { "Reveal" }));
        }
        v
    }

    /// Draw over `screen`; true while something glides. `pointer`: position and click.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &egui::Ui,
        screen: Rect,
        look: &Look,
        images: &mut ImageCache,
        game: &Game,
        state: Option<&State>,
        dt: f32,
        pointer: Option<(egui::Pos2, bool)>,
    ) -> bool {
        self.update(state);
        let p = ui.painter_at(screen);
        paint_backdrop(&p, screen, look, images, game);
        let mut animating = false;
        let tabs_bottom = self.paint_header(&p, screen, look, game, pointer);
        let list = Rect::from_min_max(
            pos2(screen.left() + 0.06 * look.sw, tabs_bottom + look.h(0.02)),
            pos2(screen.right() - 0.06 * look.sw, screen.top() + 0.9 * look.sh),
        );
        match &self.progress {
            Some(_) if self.rows.is_empty() => self.paint_message(&p, list, look, &self.empty_text()),
            Some(_) => animating |= self.paint_rows(&p, list, look, images, dt, pointer),
            None => {
                let text = match state {
                    Some(State::Loading) => "Looking up achievements…".to_string(),
                    Some(State::Hint(h)) => h.clone(),
                    _ => "No achievements for this game".to_string(),
                };
                self.paint_message(&p, list, look, &text);
            }
        }
        let hb = Rect::from_min_max(
            pos2(screen.left() + 0.04 * look.sw, screen.bottom() - 0.075 * look.sh),
            pos2(screen.right() - 0.045 * look.sw, screen.bottom() - 0.015 * look.sh),
        );
        look.paint_screen_hints(&p, hb, &self.hints(), fade(look.text, 0.85));
        animating
    }

    /// What an empty filter says.
    fn empty_text(&self) -> String {
        match self.filter {
            Filter::Unlocked | Filter::Locked if !self.synced() => "Your progress isn't known yet".into(),
            Filter::Unlocked => "None unlocked yet".into(),
            Filter::Locked => "Every achievement is unlocked".into(),
            Filter::All => "No achievements for this game".into(),
        }
    }

    fn paint_message(&self, p: &egui::Painter, list: Rect, look: &Look, text: &str) {
        let style = TextStyle::default();
        let g = crate::theme::render::draw::layout(
            p,
            text,
            look.regular.clone(),
            look.h(0.024) * look.text_scale,
            look.dim,
            &style,
            Some(list.width() * 0.6),
            Some(4),
        );
        p.galley(pos2(list.center().x - g.size().x / 2.0, list.top() + look.h(0.12)), g, look.dim);
    }

    /// Service, game name and progress on top, then the filter tabs and the order. Returns the
    /// bottom of the tabs row.
    fn paint_header(
        &mut self,
        p: &egui::Painter,
        screen: Rect,
        look: &Look,
        game: &Game,
        pointer: Option<(egui::Pos2, bool)>,
    ) -> f32 {
        let left = screen.left() + 0.06 * look.sw;
        let right = screen.right() - 0.06 * look.sw;
        let top = screen.top() + 0.055 * look.sh;
        let head = match &self.progress {
            Some(pr) => format!("ACHIEVEMENTS · {}", pr.service.label().to_uppercase()),
            None => "ACHIEVEMENTS".into(),
        };
        let hg = p.layout_no_wrap(head, look.bold(0.0165), look.dim);
        let hh = hg.size().y;
        p.galley(pos2(left, top), hg, look.dim);
        let progress_w = 0.28 * look.sw;
        let name =
            layout_line(p, game.display_name(), look.title(0.046), look.text, right - left - progress_w - look.h(0.05));
        let name_y = top + hh + look.h(0.006);
        let name_h = name.size().y;
        p.galley(pos2(left, name_y), name, look.text);

        if let Some(pr) = self.progress.clone() {
            // Count and share on the right, the bar under them, a note under that.
            let count = p.layout_no_wrap(ach::count_line(&pr), look.medium(0.03), look.text);
            let cy = top + hh * 0.3;
            let mut x = right;
            if pr.synced && pr.total > 0 {
                let pct = p.layout_no_wrap(ach::percent_label(&pr), look.font(0.021), look.dim);
                x -= pct.size().x;
                p.galley(pos2(x, cy + count.size().y - pct.size().y - look.h(0.003)), pct, look.dim);
                x -= look.h(0.016);
            }
            let ch = count.size().y;
            p.galley(pos2(x - count.size().x, cy), count, look.text);
            let mut y = cy + ch + look.h(0.01);
            if pr.synced {
                let bar = Rect::from_min_size(pos2(right - progress_w, y), vec2(progress_w, look.h(0.008)));
                p.rect_filled(bar, cr(bar.height() / 2.0), fade(look.text, 0.16));
                let f = ach::fraction(&pr);
                if f > 0.0 {
                    let fill = Rect::from_min_size(bar.min, vec2((bar.width() * f).max(bar.height()), bar.height()));
                    p.rect_filled(fill, cr(bar.height() / 2.0), look.accent);
                }
                y += bar.height() + look.h(0.01);
            }
            if let Some(line) = ach::hardcore_line(&pr).or_else(|| pr.note.clone()) {
                let g = layout_line(p, &line, look.font(0.0175), look.dim, progress_w * 1.3);
                p.galley(pos2(right - g.size().x, y), g, look.dim);
            }
        }

        // Tabs: [LB] All 40   Unlocked 12   Locked 28 [RB]          [Y] Sort: Unlock date
        let ty = name_y + name_h + look.h(0.035);
        let gh = look.h(0.032);
        let glyph = |b: Button, x: f32, y: f32| {
            button_glyph(
                p,
                pos2(x, y),
                gh,
                b,
                look.prompts,
                fade(Color32::WHITE, 0.92),
                Color32::from_rgb(20, 22, 28),
                look.medium.clone(),
            )
        };
        let counts = counts(self.list());
        let tab_font = look.medium(0.024);
        let row_h = p.layout_no_wrap("Ag".into(), tab_font.clone(), look.text).size().y;
        let cy = ty + row_h / 2.0;
        let lb = glyph(Button::LB, left + gh * 0.75, cy);
        let mut x = left + lb.max(gh * 1.5) + look.h(0.02);
        let mut clicked = None;
        for (i, f) in Filter::ALL.iter().enumerate() {
            let on = *f == self.filter;
            let c = if on { look.text } else { look.dim };
            let counted = self.progress.is_some() && (self.synced() || *f == Filter::All);
            let label = if counted { format!("{}  {}", f.label(), counts[i]) } else { f.label().into() };
            let g = p.layout_no_wrap(label, tab_font.clone(), c);
            let size = g.size();
            let r = Rect::from_min_size(pos2(x, ty), size);
            p.galley(r.min, g, c);
            if on {
                p.rect_filled(
                    Rect::from_min_size(pos2(x, ty + size.y + look.h(0.006)), vec2(size.x, look.h(0.004))),
                    0.0,
                    look.accent,
                );
            }
            if let Some((pos, true)) = pointer
                && r.expand(look.h(0.01)).contains(pos)
            {
                clicked = Some(*f);
            }
            x += size.x + look.h(0.04);
        }
        glyph(Button::RB, x - look.h(0.02) + gh * 0.75, cy);
        let sort = p.layout_no_wrap(format!("Sort: {}", self.order.label()), tab_font, look.dim);
        let sx = right - sort.size().x;
        p.galley(pos2(sx, ty), sort, look.dim);
        glyph(Button::Y, sx - look.h(0.012) - gh / 2.0, cy);
        if let Some(f) = clicked {
            self.set_filter(f);
        }
        let bottom = ty + row_h + look.h(0.022);
        p.rect_filled(
            Rect::from_min_max(pos2(left, bottom - look.h(0.0015)), pos2(right, bottom)),
            0.0,
            fade(look.text, 0.1),
        );
        bottom
    }

    /// The rows in `list`: only those on screen are laid out. True while the list glides.
    fn paint_rows(
        &mut self,
        p: &egui::Painter,
        list: Rect,
        look: &Look,
        images: &mut ImageCache,
        dt: f32,
        pointer: Option<(egui::Pos2, bool)>,
    ) -> bool {
        let Some(pr) = self.progress.clone() else { return false };
        let m = RowMetrics::new(p, look);
        let pitch = m.row_h + m.gap;
        let n = self.rows.len();
        let avail = list.height();
        let total = n as f32 * pitch - m.gap;
        self.page = ((avail / pitch).floor() as usize).max(1);
        self.sel = self.sel.min(n.saturating_sub(1));
        // Keep the selected row in the middle where the list allows it.
        let target = if total <= avail {
            0.0
        } else {
            (self.sel as f32 * pitch + m.row_h / 2.0 - avail / 2.0).clamp(0.0, total - avail)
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
        let first = ((self.scroll / pitch).floor().max(0.0) as usize).min(n);
        let last = (((self.scroll + avail) / pitch).ceil().max(0.0) as usize + 1).min(n);
        // The selection ring glides between rows.
        let ring_y = list.top() - self.scroll + self.sel_anim * pitch;
        let ring = Rect::from_min_size(pos2(list.left(), ring_y), vec2(list.width(), m.row_h));
        lp.rect_filled(ring, cr(look.h(0.012)), look.surface_alt);
        let mut clicked = None;
        for k in first..last {
            let r = Rect::from_min_size(
                pos2(list.left(), list.top() - self.scroll + k as f32 * pitch),
                vec2(list.width(), m.row_h),
            );
            let a = &pr.list[self.rows[k]];
            // A row cut by either edge fades by how much of it is cut.
            let shown = (r.bottom().min(list.bottom()) - r.top().max(list.top())) / r.height();
            let mut rp = lp.clone();
            rp.multiply_opacity(shown.clamp(0.0, 1.0));
            paint_row(&rp, r, look, images, a, (pr.service, self.revealed.contains(&a.id), pr.synced), &m);
            if let Some((pos, true)) = pointer
                && r.contains(pos)
                && list.contains(pos)
            {
                clicked = Some(k);
            }
        }
        lp.rect_stroke(ring, cr(look.h(0.012)), Stroke::new(look.h(0.0035), look.selection), StrokeKind::Inside);
        // Pictures of the rows just past either edge, so scrolling doesn't show empty tiles.
        let ahead = self.page.min(8);
        for k in first.saturating_sub(ahead)..(last + ahead).min(n) {
            if !(first..last).contains(&k)
                && let Some(path) = icon_path(&pr.list[self.rows[k]])
            {
                images.prefetch(std::path::Path::new(path), ImgSize::Icon);
            }
        }
        if total > avail {
            // Where in the list this is.
            let track = Rect::from_min_max(
                pos2(list.right() + look.h(0.018), list.top()),
                pos2(list.right() + look.h(0.023), list.bottom()),
            );
            p.rect_filled(track, cr(track.width() / 2.0), fade(look.text, 0.08));
            let h = (avail / total * track.height()).max(look.h(0.03));
            let y = track.top() + (self.scroll / (total - avail)).clamp(0.0, 1.0) * (track.height() - h);
            let thumb = Rect::from_min_size(pos2(track.left(), y), vec2(track.width(), h));
            p.rect_filled(thumb, cr(track.width() / 2.0), fade(look.text, 0.45));
        }
        if let Some(k) = clicked {
            // A click selects; on the selected row it does what A does.
            if k == self.sel {
                self.toggle_reveal();
            }
            self.sel = k;
            moving = true;
        }
        moving
    }
}

/// Sizes of one row, from the look (bigger text makes taller rows).
struct RowMetrics {
    row_h: f32,
    gap: f32,
    icon: f32,
    pad: f32,
}

impl RowMetrics {
    fn new(p: &egui::Painter, look: &Look) -> RowMetrics {
        let line = |f: egui::FontId| p.layout_no_wrap("Ag".into(), f, Color32::WHITE).size().y;
        let text_h = line(look.medium(0.024)) + look.h(0.004) + 2.0 * line(look.font(0.0185));
        let icon = look.h(0.066);
        let pad = look.h(0.014);
        RowMetrics { row_h: icon.max(text_h) + 2.0 * pad, gap: look.h(0.008), icon, pad }
    }
}

/// The picture a row shows: the locked one while locked, when the service has one.
fn icon_path(a: &Achievement) -> Option<&str> {
    if a.unlocked_at.is_none() { a.icon_locked.as_deref().or(a.icon.as_deref()) } else { a.icon.as_deref() }
}

/// One achievement in `r`: picture, name and description, and on the right when it was
/// unlocked (or "Locked", when the progress is known) over how rare it is. Locked ones are
/// dimmer.
fn paint_row(
    p: &egui::Painter,
    r: Rect,
    look: &Look,
    images: &mut ImageCache,
    a: &Achievement,
    (service, revealed, synced): (Service, bool, bool),
    m: &RowMetrics,
) {
    let locked = a.unlocked_at.is_none();
    let ir = Rect::from_min_size(pos2(r.left() + m.pad, r.center().y - m.icon / 2.0), vec2(m.icon, m.icon));
    let radius = look.h(0.008);
    match icon_path(a).and_then(|i| images.get(std::path::Path::new(i), ImgSize::Icon)) {
        Some(t) => {
            let tint = if locked { Color32::from_gray(150).gamma_multiply(0.55) } else { Color32::WHITE };
            crate::theme::render::draw::paint_image(p, ir, &t, Fit::Cover, tint, radius, 0.0);
        }
        None => {
            p.rect_filled(ir, cr(radius), fade(look.text, 0.1));
        }
    }
    let right_w = 0.2 * look.sw;
    let when = unlocked_line(a, synced);
    let when_c = when_colour(look, locked);
    let when = (!when.is_empty()).then(|| p.layout_no_wrap(when, look.medium(0.02), when_c));
    let detail = detail_line(a, service, revealed);
    let detail = (!detail.is_empty()).then(|| layout_line(p, &detail, look.font(0.017), look.dim, right_w));
    let rx = r.right() - m.pad;
    let (rh, detail_y) = stacked(when.as_ref().map(|g| g.size().y), detail.as_ref().map(|g| g.size().y), look.h(0.004));
    let ry = r.center().y - rh / 2.0;
    if let Some(g) = when {
        p.galley(pos2(rx - g.size().x, ry), g, when_c);
    }
    if let Some(g) = detail {
        p.galley(pos2(rx - g.size().x, ry + detail_y), g, look.dim);
    }

    let tx = ir.right() + look.h(0.022);
    let tw = (rx - right_w - look.h(0.03) - tx).max(10.0);
    let name_c = if locked { fade(look.text, 0.75) } else { look.text };
    let (name, text) = row_text(a, revealed);
    let name = layout_line(p, name, look.medium(0.024), name_c, tw);
    let desc = (!text.is_empty()).then(|| wrapped(p, text, look.font(0.0185), look.dim, tw, 2));
    let th = name.size().y + desc.as_ref().map_or(0.0, |g| g.size().y + look.h(0.004));
    let ty = r.center().y - th / 2.0;
    let name_h = name.size().y;
    p.galley(pos2(tx, ty), name, name_c);
    if let Some(g) = desc {
        let c = if locked { fade(look.dim, 0.8) } else { look.dim };
        p.galley(pos2(tx, ty + name_h + look.h(0.004)), g, c);
    }
}

/// The "Unlocked <date>" / "Locked" line's colour: as bright as the text once unlocked, so
/// unlocked rows stand out from locked ones.
fn when_colour(look: &Look, locked: bool) -> Color32 {
    if locked { look.dim } else { look.text }
}

/// Two lines stacked `gap` apart, either of them maybe missing (heights `first` and
/// `second`): the height of the block and where the second line starts in it. The gap counts
/// only when both are there, so a single line sits in the middle.
fn stacked(first: Option<f32>, second: Option<f32>, gap: f32) -> (f32, f32) {
    let gap = if first.is_some() && second.is_some() { gap } else { 0.0 };
    let top = first.unwrap_or(0.0) + gap;
    (top + second.unwrap_or(0.0), top)
}

/// `text` wrapped to `max_rows` lines of `w`, the last one ending in "…" when cut.
fn wrapped(
    p: &egui::Painter,
    text: &str,
    font: egui::FontId,
    c: Color32,
    w: f32,
    max_rows: usize,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, c, w.max(1.0));
    job.wrap = egui::text::TextWrapping {
        max_width: w.max(1.0),
        max_rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    p.layout_job(job)
}

/// How the list blurs the game's picture behind itself: as far as its page does (the same
/// blurred picture), a little fainter.
const BLURRED: BlurredBackdrop = BlurredBackdrop { alpha: 0.3, ..super::details::BLURRED };

/// The page behind the list: the game's artwork blurred and darkened, as on its page.
pub(super) fn paint_backdrop(p: &egui::Painter, screen: Rect, look: &Look, images: &mut ImageCache, game: &Game) {
    p.rect_filled(screen, 0.0, look.bg);
    if !look.hide_blurred
        && let Some(src) = super::details::blurred_source(game)
    {
        BLURRED.paint(p, images, src, screen, game.edits.background_placement);
    }
    p.rect_filled(screen, 0.0, fade(look.bg, 0.55));
    gradient_rect(
        p,
        Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + 0.35 * look.sh)),
        0.0,
        [fade(look.bg, 0.6), fade(look.bg, 0.0)],
        false,
    );
}

/// Move `v` towards `target` (frame-rate independent); `moving` when it isn't there yet.
pub(super) fn glide(v: &mut f32, target: f32, dt: f32, rate: f32, close: f32, moving: &mut bool) {
    let d = target - *v;
    if d.abs() <= close {
        *v = target;
    } else {
        *v += d * (1.0 - (-dt * rate).exp());
        *moving = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(id: &str, unlocked: Option<i64>, rarity: Option<f32>, hidden: bool) -> Achievement {
        Achievement {
            id: id.into(),
            name: id.into(),
            description: format!("{id} text"),
            unlocked_at: unlocked,
            rarity,
            hidden,
            ..Default::default()
        }
    }

    fn names(list: &[Achievement], rows: &[usize]) -> Vec<String> {
        rows.iter().map(|&i| list[i].id.clone()).collect()
    }

    fn sample() -> Vec<Achievement> {
        vec![
            a("Bravo", Some(200), Some(40.0), false),
            a("alpha", None, Some(3.5), false),
            a("Charlie", Some(500), None, false),
            a("Delta", None, None, false),
            a("Echo", Some(100), Some(0.5), false),
        ]
    }

    #[test]
    fn filters_keep_what_they_say() {
        let l = sample();
        assert_eq!(rows(&l, Filter::All, Order::Name).len(), 5);
        assert_eq!(names(&l, &rows(&l, Filter::Unlocked, Order::Name)), ["Bravo", "Charlie", "Echo"]);
        assert_eq!(names(&l, &rows(&l, Filter::Locked, Order::Name)), ["alpha", "Delta"]);
        assert_eq!(counts(&l), [5, 3, 2]);
        assert!(rows(&[], Filter::All, Order::Rarity).is_empty());
    }

    #[test]
    fn unlock_date_puts_the_newest_first_and_locked_ones_after_in_game_order() {
        let l = sample();
        assert_eq!(
            names(&l, &rows(&l, Filter::All, Order::UnlockDate)),
            ["Charlie", "Bravo", "Echo", "alpha", "Delta"]
        );
        // Unlocked without a known date: after the dated ones, before the locked ones.
        let mut l2 = l.clone();
        l2.push(a("Foxtrot", Some(0), None, false));
        assert_eq!(rows(&l2, Filter::All, Order::UnlockDate)[3], 5);
    }

    #[test]
    fn rarity_puts_the_rarest_first_and_unknown_last() {
        let l = sample();
        assert_eq!(names(&l, &rows(&l, Filter::All, Order::Rarity)), ["Echo", "alpha", "Bravo", "Charlie", "Delta"]);
        // Nothing known: the game's own order.
        let none: Vec<_> = l.iter().map(|x| Achievement { rarity: None, ..x.clone() }).collect();
        assert_eq!(rows(&none, Filter::All, Order::Rarity), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn names_sort_without_case_and_hidden_ones_by_what_shows() {
        let mut l = sample();
        // A locked hidden one whose real name would sort first: it sorts as "Hidden achievement".
        l.push(a("Aardvark", None, None, true));
        assert_eq!(
            names(&l, &rows(&l, Filter::All, Order::Name)),
            ["alpha", "Bravo", "Charlie", "Delta", "Echo", "Aardvark"]
        );
        // Unlocked, it shows (and sorts by) its real name.
        l[5].unlocked_at = Some(1);
        assert_eq!(rows(&l, Filter::All, Order::Name)[0], 5);
        // Numbers by their value.
        let n: Vec<Achievement> = ["Level 10", "level 9", "Level 100", "Level 9b"]
            .into_iter()
            .map(|name| a(name, Some(1), None, false))
            .collect();
        assert_eq!(names(&n, &rows(&n, Filter::All, Order::Name)), ["level 9", "Level 9b", "Level 10", "Level 100"]);
    }

    #[test]
    fn right_hand_lines() {
        assert_eq!(unlocked_line(&a("x", None, None, false), true), "Locked");
        assert_eq!(unlocked_line(&a("x", None, None, false), false), "", "progress not known");
        assert_eq!(unlocked_line(&a("x", Some(0), None, false), true), "Unlocked");
        // 1 March 2024, 12:00 UTC.
        assert_eq!(unlocked_line(&a("x", Some(1_709_294_400), None, false), true), "Unlocked 1 Mar 2024");
        let mut hc = a("x", Some(5), Some(0.4), false);
        hc.hardcore = true;
        assert_eq!(detail_line(&hc, Service::RetroAchievements, false), "Hardcore · Under 1% of players");
        assert_eq!(detail_line(&hc, Service::Steam, false), "Under 1% of players");
        assert_eq!(detail_line(&a("x", None, None, false), Service::Steam, false), "");
    }

    fn open(list: Vec<Achievement>) -> AchievementList {
        let unlocked = list.iter().filter(|x| x.unlocked_at.is_some()).count() as u32;
        let p = Progress {
            service: Service::Steam,
            unlocked,
            total: list.len() as u32,
            list,
            page_url: None,
            note: None,
            synced: true,
            probable: false,
        };
        let mut l = AchievementList::new(1);
        l.update(Some(&State::Ready(Arc::new(p))));
        l
    }

    #[test]
    fn pad_moves_filters_and_orders() {
        let mut l = open(sample());
        assert_eq!(l.selected_id(), Some("Charlie"), "newest unlock first");
        assert!(l.nav(Nav::Up));
        assert_eq!(l.sel, 0, "stops at the top");
        l.nav(Nav::Down);
        assert_eq!(l.selected_id(), Some("Bravo"));
        // Another order keeps the selected achievement.
        l.nav(Nav::Search);
        assert_eq!((l.order, l.selected_id()), (Order::Rarity, Some("Bravo")));
        l.nav(Nav::Search);
        l.nav(Nav::Search);
        assert_eq!(l.order, Order::UnlockDate, "Y goes round");
        // Locked only: Bravo isn't there, so the top one is selected.
        l.nav(Nav::PageDown);
        l.nav(Nav::PageDown);
        assert_eq!((l.filter, l.selected_id()), (Filter::Locked, Some("alpha")));
        l.nav(Nav::PageDown);
        assert_eq!(l.filter, Filter::All, "the shoulders go round");
        l.nav(Nav::Left);
        assert_eq!(l.filter, Filter::All, "the d-pad stops at the ends");
        l.nav(Nav::Right);
        assert_eq!(l.filter, Filter::Unlocked);
        l.nav(Nav::JumpDown);
        assert_eq!(l.sel, 2, "a page down stops at the end");
        assert!(!l.nav(Nav::Back), "B closes");
    }

    #[test]
    fn home_and_end_go_to_the_first_and_last_row() {
        let list: Vec<Achievement> = (1..=40).map(|i| a(&format!("A{i}"), None, None, false)).collect();
        let mut l = open(list);
        l.page = 6;
        l.nav(Nav::JumpDown);
        assert_eq!(l.sel, 6, "RT: a page");
        l.hold_ends((false, true));
        l.nav(Nav::JumpDown);
        assert_eq!(l.sel, 39, "End: the last row");
        l.hold_ends((true, false));
        l.nav(Nav::JumpUp);
        assert_eq!(l.sel, 0, "Home: the first row");
        l.hold_ends((false, false));
        l.nav(Nav::JumpDown);
        assert_eq!(l.sel, 6);
    }

    #[test]
    fn a_single_right_hand_line_sits_in_the_middle() {
        assert_eq!(stacked(Some(20.0), Some(10.0), 4.0), (34.0, 24.0), "both lines, with the gap");
        assert_eq!(stacked(Some(20.0), None, 4.0), (20.0, 20.0), "no share line: no gap below");
        assert_eq!(stacked(None, Some(10.0), 4.0), (10.0, 0.0), "progress not known: no gap above");
        assert_eq!(stacked(None, None, 4.0).0, 0.0);
    }

    #[test]
    fn the_achievements_page_leaves_out_its_blurred_picture_when_the_player_hides_them() {
        let paint = |p: &egui::Painter, screen: Rect, look: &Look, images: &mut ImageCache, game: &Game| {
            paint_backdrop(p, screen, look, images, game);
        };
        assert!(crate::ui::controller::look::loads_blurred_picture(false, BLURRED, paint));
        assert!(!crate::ui::controller::look::loads_blurred_picture(true, BLURRED, paint));
        // Blurred when it was decoded and drawn as one picture, not as copies of the plain one.
        assert_eq!(crate::ui::controller::look::blurred_picture_draws(BLURRED, paint), (1, 0));
    }

    #[test]
    fn the_unlocked_line_is_bright_and_the_locked_one_dim() {
        let dir = tempfile::tempdir().unwrap();
        let st = crate::app::AppState::for_test(dir.path());
        let look = Look::new(&st, Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 1080.0)));
        assert_ne!(look.text, look.dim, "the theme tells them apart");
        assert_eq!(when_colour(&look, false), look.text);
        assert_eq!(when_colour(&look, true), look.dim);
    }

    #[test]
    fn unknown_progress_claims_nothing_is_locked() {
        let list: Vec<Achievement> = sample().into_iter().map(|x| Achievement { unlocked_at: None, ..x }).collect();
        let mut l = open(list);
        let p = Progress { synced: false, unlocked: 0, ..(**l.progress.as_ref().unwrap()).clone() };
        l.update(Some(&State::Ready(Arc::new(p))));
        assert_eq!(l.rows.len(), 5, "All lists every one");
        for f in [Filter::Unlocked, Filter::Locked] {
            l.set_filter(f);
            assert!(l.rows.is_empty(), "{f:?}");
            assert_eq!(l.empty_text(), "Your progress isn't known yet");
        }
    }

    #[test]
    fn a_new_answer_keeps_the_selection() {
        let mut l = open(sample());
        l.nav(Nav::Down);
        l.nav(Nav::Down);
        assert_eq!(l.selected_id(), Some("Echo"));
        let mut more = sample();
        more[3].unlocked_at = Some(900);
        let p = Progress {
            service: Service::Steam,
            unlocked: 4,
            total: 5,
            list: more,
            page_url: None,
            note: None,
            synced: true,
            probable: false,
        };
        l.update(Some(&State::Ready(Arc::new(p))));
        assert_eq!(l.selected_id(), Some("Echo"), "Delta unlocked moved above it");
        l.update(Some(&State::Loading));
        assert_eq!(l.rows.len(), 5, "a lookup on its way keeps the list");
        l.update(None);
        assert!(l.rows.is_empty());
    }

    /// A hidden achievement still locked, as the services give it: its text kept apart.
    fn secret(id: &str, real: &str) -> Achievement {
        Achievement {
            name: "Hidden achievement".into(),
            description: String::new(),
            secret: Some(Box::new(crate::achievements::Secret {
                name: real.into(),
                description: format!("{real} text"),
            })),
            ..a(id, None, Some(12.0), true)
        }
    }

    #[test]
    fn hidden_ones_stay_hidden_until_a_shows_them() {
        let h = secret("H", "Secret Ending");
        assert!(can_reveal(&h));
        assert_eq!(row_text(&h, false), ("Hidden achievement", "Unlock it to find out what it is"));
        assert_eq!(row_text(&h, true), ("Secret Ending", "Secret Ending text"));
        assert_eq!(detail_line(&h, Service::Steam, true), "Hidden · 12% of players");
        assert_eq!(detail_line(&h, Service::Steam, false), "12% of players");
        // Unlocked: its own text, nothing to reveal.
        let done = a("D", Some(3), None, true);
        assert!(!can_reveal(&done));
        assert_eq!(row_text(&done, true), ("D", "D text"));
        // A service that didn't give the real text: nothing to show, still the secret.
        let blank = Achievement { secret: None, ..h.clone() };
        assert!(!can_reveal(&blank));
        assert_eq!(row_text(&blank, true).0, "Hidden achievement");
    }

    #[test]
    fn the_help_bar_names_the_filter_and_page_buttons() {
        let h = open(sample()).hints();
        assert!(h.contains(&Hint::pair(Button::LB, Button::RB, "Filter")), "{h:?}");
        assert_eq!(h.last(), Some(&Hint::pair(Button::LT, Button::RT, "Page")), "paging goes first on a narrow bar");
    }

    #[test]
    fn a_reveals_the_selected_hidden_one_and_the_help_bar_says_so() {
        let mut l = open(vec![a("Plain", Some(9), None, false), secret("H", "Secret Ending")]);
        let first = |l: &AchievementList| l.hints().first().map(|h| (h.button, h.label.clone()));
        assert_eq!(first(&l).map(|h| h.0), Some(Button::B), "no A on an ordinary one");
        l.nav(Nav::Accept);
        assert!(l.revealed.is_empty(), "A on an ordinary one does nothing");
        l.nav(Nav::Down);
        assert_eq!(first(&l), Some((Button::A, "Reveal".to_string())));
        l.nav(Nav::Accept);
        assert!(l.revealed.contains("H"));
        assert_eq!(first(&l), Some((Button::A, "Hide".to_string())));
        // Another order keeps it shown (and its place: it sorts by the name it hides behind).
        l.nav(Nav::Search);
        l.nav(Nav::Search);
        assert_eq!(l.order, Order::Name);
        assert_eq!(l.selected_id(), Some("H"));
        assert!(l.revealed.contains("H"));
        l.nav(Nav::Accept);
        assert!(l.revealed.is_empty(), "A hides it again");
    }
}
