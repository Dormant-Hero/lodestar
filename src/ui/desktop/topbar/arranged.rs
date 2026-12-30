//! A top bar the user arranged (Customise top bar): the left part after ☰, the right part from
//! the right edge, and the middle part centred in the window. When the bar runs out of room it
//! gives way one step at a time, in this order: the name goes; then the view buttons' words and
//! the Sort:/Group: prefixes go and the level shows its number only (one step: they go at the
//! same width on today's bar); then the cover-size slider goes; then the middle search narrows
//! from 280 to 160 px, then the middle joins the start of the right part; last, Group by, Show:,
//! Random game and the level go into More (back even when switched off), the chips by the
//! search go (the lit More button says a filter is on) and the search becomes a button, as on
//! today's bar. A step that changes nothing at the bar's width is passed over in the same frame.
//!
//! A search outside the middle takes the room the rest of the bar leaves it, measured the frame
//! before, up to 280 px.

use super::{BarFit, FilterChip, More, SEARCH_ROOM_MIN};
use crate::app::AppState;
use crate::config::{DesktopView, GroupBy, Lane, Lanes, QuickPreset, TopBarChoice, TopBarItem};
use crate::ui::desktop::DesktopUi;
use crate::ui::desktop::targets::Target;
use egui::{Align, Layout, Ui};

/// The middle search's widest and narrowest.
const MIDDLE_SEARCH_MAX: f32 = 280.0;
const MIDDLE_SEARCH_MIN: f32 = 160.0;
/// Air between the middle part and the parts beside it.
const MIDDLE_AIR: f32 = 12.0;
/// The least air between the left and the right part.
const PART_AIR: f32 = 6.0;
/// How much more room the bar must have before a step comes back, so a bar at the edge
/// doesn't flip every frame.
const COME_BACK: f32 = 40.0;
/// The first steps draw the bar as one this wide would be (BarFit's thresholds, just under
/// each): no name; no view words or prefixes; no cover-size slider.
const SQUEEZE: [f32; 3] = [1459.0, 1359.0, 1059.0];
/// Step 4: the middle joins the right part. Step 5: the extras go into More.
const STEPS: usize = 5;

/// What an arranged bar gave way to, from the frames before (egui's temporary data).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct GiveWay {
    /// The middle part's width without its search, last frame.
    middle_w: f32,
    /// How many steps the bar has given way (0 to 5).
    steps: usize,
    /// For each step taken, the bar width from which it comes back.
    back: [f32; STEPS],
    /// The room a search outside the middle had last frame: what the rest of the bar left it.
    /// None before the first frame (it takes its widest, and the next frame its room).
    search_room: Option<f32>,
    /// How much narrower the middle was drawn than asked for last frame (its search's frame),
    /// so it is centred exactly.
    slack: f32,
    /// The chips by a middle search, last frame: beside it, never counted in its centring.
    chips_w: f32,
}

impl GiveWay {
    /// Take back the steps the bar is now wide enough for, last first.
    fn widened(mut self, bar_w: f32) -> GiveWay {
        while self.steps > 0 && bar_w >= self.back[self.steps - 1] {
            self.steps -= 1;
        }
        self
    }

    /// Give way, `missing` px of room being short in a bar `bar_w` wide: one step, and the
    /// squeezing steps after it that change nothing at this width (`middle_search`: the
    /// narrower middle search is a change).
    fn give_way(&mut self, bar_w: f32, missing: f32, middle_search: bool) {
        while self.steps < STEPS {
            let before = (self.fit(bar_w), self.search_floor());
            self.back[self.steps] = bar_w + missing + COME_BACK;
            self.steps += 1;
            let changed = self.fit(bar_w) != before.0 || (middle_search && self.search_floor() != before.1);
            if changed || self.steps > SQUEEZE.len() {
                return;
            }
        }
    }

    /// What the bar shows at `bar_w` after the squeezing steps.
    fn fit(&self, bar_w: f32) -> BarFit {
        let w = match self.steps {
            0 => bar_w,
            n => bar_w.min(SQUEEZE[n.min(SQUEEZE.len()) - 1]),
        };
        BarFit::for_width(w)
    }

    /// The middle search may narrow below its widest once the squeezing steps are taken.
    fn search_floor(&self) -> f32 {
        if self.steps >= SQUEEZE.len() { MIDDLE_SEARCH_MIN } else { MIDDLE_SEARCH_MAX }
    }

    fn middle_out(&self) -> bool {
        self.steps > SQUEEZE.len()
    }

    fn short(&self) -> bool {
        self.steps >= STEPS
    }
}

/// The middle search's width in `room` beside `others` (the middle's other items): None when
/// even the narrowest doesn't fit, and the middle joins the right part.
pub(super) fn middle_search_width(room: f32, others: f32) -> Option<f32> {
    let w = (room - others).min(MIDDLE_SEARCH_MAX);
    (w >= MIDDLE_SEARCH_MIN).then_some(w)
}

/// The right part as drawn: the middle's items first when it joined it, and the search (while
/// it is in use, Ctrl+F) at its start when it isn't on the bar.
pub(super) fn right_part(lanes: &Lanes, middle_out: bool, search_in_use: bool) -> Vec<TopBarItem> {
    let mut right = if middle_out { lanes.middle.clone() } else { vec![] };
    right.extend(&lanes.right);
    if search_in_use && !right.contains(&TopBarItem::Search) && lanes.find(TopBarItem::Search).is_none() {
        right.insert(0, TopBarItem::Search);
    }
    right
}

fn give_way_id() -> egui::Id {
    egui::Id::unique("ls_topbar_give_way")
}

/// What one frame of an arranged bar drew, for the next.
#[derive(Default)]
struct Drawn {
    /// A search outside the middle: its part and the width it took, its spacing too.
    search: Option<(Lane, f32)>,
}

impl DesktopUi {
    /// Everything after ☰ on a bar the user arranged.
    pub(super) fn bar_arranged(&mut self, ui: &mut Ui, st: &mut AppState, tb: &TopBarChoice) {
        let bar = ui.max_rect();
        let bar_w = bar.width();
        let centre = bar.center().x;
        let before: GiveWay = ui.data(|d| d.get_temp(give_way_id())).unwrap_or_default();
        let mut gw = before.widened(bar_w);
        let fit = gw.fit(bar_w);
        let lanes = tb.lanes();
        let short = gw.short();
        let mut more = More::taken_off(tb, st.config.desktop.view);
        if short {
            more.too_short();
            // The level too, while it is on the bar.
            more.card = crate::ui::gamer_card::in_top_bar(st) && lanes.find(TopBarItem::Card).is_some();
        }
        // On a short bar the chips go: the lit More button says a filter is on.
        let chips = if short { vec![] } else { super::chip_list(&st.config.desktop, tb) };
        let search_room = if short { 0.0 } else { gw.search_room.unwrap_or(f32::INFINITY) };
        let mut drawn = Drawn::default();

        // ---- left, after ☰; chips after a search here
        let start = ui.cursor().left();
        for &item in &lanes.left {
            self.bar_item(ui, st, item, fit, short, search_room, Lane::Left, &mut drawn);
            if item == TopBarItem::Search {
                self.search_chips(ui, st, &chips);
            }
        }
        let left_end = ui.min_rect().right().max(start);

        // ---- right, from the right edge; More at its start (after a search that leads it)
        let middle_out = gw.middle_out();
        let right = right_part(&lanes, middle_out, self.search_in_use(ui));
        let middle: Vec<TopBarItem> = if middle_out { vec![] } else { lanes.middle.clone() };
        // The chips go by the search, wherever it is; with no search on the bar, by More.
        let search_in_middle = middle.contains(&TopBarItem::Search);
        let search_elsewhere = search_in_middle || lanes.left.contains(&TopBarItem::Search);
        let right_start = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let lead_search = right.first() == Some(&TopBarItem::Search);
                for (n, &item) in right.iter().enumerate().rev() {
                    if n == 0 && lead_search {
                        self.bar_more_button(ui, st, tb, more, short);
                        ui.add_space(4.0);
                    }
                    if item == TopBarItem::Search {
                        // Right to left: drawn before the search, they show after it.
                        self.search_chips(ui, st, &chips);
                    }
                    self.bar_item(ui, st, item, fit, short, search_room, Lane::Right, &mut drawn);
                }
                if !lead_search {
                    if !right.contains(&TopBarItem::Search) && !search_elsewhere {
                        self.search_chips(ui, st, &chips);
                    }
                    self.bar_more_button(ui, st, tb, more, short);
                }
                ui.min_rect().left()
            })
            .inner;

        // A search outside the middle counts as the least it needs (on a short bar, the button
        // it is), so the steps go by what the rest of the bar takes, never by its own width.
        let (mut left_need, mut right_need) = (left_end, right_start);
        let mut left_bare = left_end;
        let mut right_bare = right_start;
        if let Some((lane, used)) = drawn.search {
            let need = if short { used } else { SEARCH_ROOM_MIN };
            if lane == Lane::Left {
                left_bare -= used;
                left_need = left_bare + need;
            } else {
                right_bare += used;
                right_need = right_bare - need;
            }
        }

        // ---- middle, centred in the window
        // Room on the tighter side of the centre (the chips take theirs on the right), and what
        // the middle wants of it.
        let half_room = (centre - left_need).min(right_need - centre - gw.chips_w) - MIDDLE_AIR;
        let mut missing = left_need + PART_AIR - right_need;
        let mut middle_rect = None;
        if !middle.is_empty() {
            let floor = if search_in_middle { gw.search_floor() } else { 0.0 };
            missing = missing.max(2.0 * ((gw.middle_w + floor) / 2.0 - half_room));
            let search_w = if search_in_middle {
                middle_search_width(2.0 * half_room, gw.middle_w).unwrap_or(MIDDLE_SEARCH_MIN)
            } else {
                0.0
            };
            let total = gw.middle_w + search_w;
            let rect = egui::Rect::from_center_size(
                egui::pos2(centre, bar.center().y),
                egui::vec2((total - gw.slack).max(1.0), bar.height()),
            );
            let mut child =
                ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
            child.spacing_mut().item_spacing.x = 6.0;
            let mut drawn_search = 0.0;
            let mut chips_w = 0.0;
            for &item in &middle {
                if item == TopBarItem::Search {
                    // The field's frame adds 10 px to its text area, and 6 px of spacing.
                    let r = self.search_field(&mut child, search_w - 16.0).response;
                    self.targets.record(Target::Feature("search"), r.rect);
                    drawn_search = r.rect.width() + 6.0;
                    // From the search's own edge: the spacing after it goes with the chips.
                    let at = r.rect.right();
                    self.search_chips(&mut child, st, &chips);
                    chips_w = (child.cursor().left() - at - 6.0).max(0.0);
                } else {
                    self.bar_item(&mut child, st, item, fit, short, search_room, Lane::Middle, &mut drawn);
                }
            }
            let shown = child.min_rect();
            let drawn_w = shown.width() - chips_w;
            gw.middle_w = (drawn_w + 6.0 - drawn_search).max(0.0);
            gw.slack = (total - drawn_w).max(0.0);
            gw.chips_w = chips_w;
            middle_rect = Some(shown);
        }

        // ---- a search outside the middle: the room the rest leaves it next frame
        // (Less the spacing after it: the box fills the room it is given.)
        let spacing = ui.spacing().item_spacing.x;
        gw.search_room = drawn.search.map(|(lane, _)| {
            let room = match (lane, middle_rect) {
                (Lane::Left, Some(m)) => m.left() - MIDDLE_AIR - left_bare,
                (_, Some(m)) => right_bare - (m.right() + MIDDLE_AIR),
                (_, None) => right_bare - left_bare - PART_AIR,
            };
            room - spacing
        });

        // ---- not enough room: give way (the pass is drawn again)
        if missing > 0.0 {
            gw.give_way(bar_w, missing, search_in_middle);
        }
        if gw != before {
            ui.data_mut(|d| d.insert_temp(give_way_id(), gw));
            let room_moved = match (gw.search_room, before.search_room) {
                (Some(a), Some(b)) => (a - b).abs() > 0.5,
                (a, b) => a.is_some() != b.is_some(),
            };
            if gw.steps != before.steps || gw.slack != before.slack || gw.chips_w != before.chips_w || room_moved {
                ui.ctx().request_discard("top bar gave way");
                ui.ctx().request_repaint();
            }
        }
    }

    /// The More button, when it holds anything and is switched on, or the bar is too short.
    fn bar_more_button(&mut self, ui: &mut Ui, st: &mut AppState, tb: &TopBarChoice, more: More, short: bool) {
        if more.any() && (tb.more || short) {
            let r = self.more_menu(ui, &mut st.config.desktop, more);
            self.targets.record(Target::Feature("more"), r.rect);
        }
    }

    /// One item of an arranged bar, as today's bar draws it, in `lane`. `short`: Group by,
    /// Show:, Random game and the level are in More. `search_room`: the room a search outside
    /// the middle has.
    #[allow(clippy::too_many_arguments)]
    fn bar_item(
        &mut self,
        ui: &mut Ui,
        st: &mut AppState,
        item: TopBarItem,
        fit: BarFit,
        short: bool,
        search_room: f32,
        lane: Lane,
        drawn: &mut Drawn,
    ) {
        let view = st.config.desktop.view;
        if item == TopBarItem::Card {
            // Its form goes by the steps, never by its room, so it can't flip at an edge.
            if crate::ui::gamer_card::in_top_bar(st)
                && !short
                && let Some(r) = self.card_chip(ui, st, f32::INFINITY, !fit.view_labels)
            {
                self.targets.record(Target::Feature("gamer_card"), r.rect);
            }
            return;
        }
        // On a short bar ☰ → Store apps has it.
        if item == TopBarItem::Stores {
            if !short {
                let r = self.stores_button(ui, st);
                self.targets.record(Target::Feature("stores"), r.rect);
            }
            return;
        }
        let d = &mut st.config.desktop;
        let (name, rect) = match item {
            TopBarItem::Name if fit.wordmark => {
                let r = self.wordmark(ui);
                ui.add_space(4.0);
                ("name", r.rect)
            }
            TopBarItem::Views => {
                let buttons = self.view_buttons(ui, d, fit);
                for (b, action) in buttons.iter().zip(["view:details", "view:grid", "view:list"]) {
                    self.targets.record(Target::Action(action), b.rect);
                }
                ("views", buttons.iter().fold(buttons[0].rect, |all, b| all.union(b.rect)))
            }
            TopBarItem::CoverSize if view == DesktopView::Grid && fit.slider => {
                ui.add_space(4.0);
                ("zoom", self.cover_size(ui, d).rect)
            }
            TopBarItem::Search => {
                let r = self.search_box(ui, search_room.min(ui.available_width()));
                drawn.search = Some((lane, r.rect.width() + ui.spacing().item_spacing.x));
                ("search", r.rect)
            }
            TopBarItem::Show if !short => match self.quick_presets(ui, d, fit) {
                Some(r) => ("show", r.rect),
                None => return,
            },
            TopBarItem::Random if !short => ("random", self.random_button(ui).rect),
            TopBarItem::Group if !short && (fit.group || d.group_by != GroupBy::None) => {
                ("group", self.group_by_combo(ui, d, fit).rect)
            }
            TopBarItem::Sort => ("sort", self.sort_combo(ui, d, fit).rect),
            TopBarItem::Reverse => ("reverse", self.reverse_button(ui, d).rect),
            TopBarItem::Sidebar => ("explorer_toggle", self.sidebar_button(ui, d).rect),
            TopBarItem::Details if view != DesktopView::Details => {
                ("panel_toggle", self.details_panel_button(ui, d).rect)
            }
            _ => return,
        };
        self.targets.record(Target::Feature(name), rect);
    }

    /// The chips by the search ("Installed ✕", "Grouped by Source ✕"), in their order whatever
    /// the part's direction. A chip opens its control's choices; ✕ switches it off.
    pub(super) fn search_chips(&mut self, ui: &mut Ui, st: &mut AppState, chips: &[(FilterChip, String)]) {
        if chips.is_empty() {
            return;
        }
        let widths: Vec<f32> = chips.iter().map(|(_, l)| super::chip_width(ui, l)).collect();
        let total = widths.iter().sum::<f32>() + super::CHIPS_GAP * (chips.len() - 1) as f32;
        let (all, _) = ui.allocate_exact_size(egui::vec2(total, super::BAR_H - 4.0), egui::Sense::hover());
        let mut x = all.left();
        for ((c, label), w) in chips.iter().zip(widths) {
            let pill = egui::Rect::from_min_size(egui::pos2(x, all.top()), egui::vec2(w, all.height()));
            x += w + super::CHIPS_GAP;
            let d = &mut st.config.desktop;
            let spoken = match c {
                FilterChip::Show => format!("Show: {label}"),
                FilterChip::Group => format!("Group by: {}", d.group_by.label()),
            };
            let (body, clear) = super::filter_chip(ui, pill, label, &spoken, &self.pal);
            let mut preset = d.preset;
            let group_before = d.group_by;
            egui::Popup::menu(&body).show(|ui| match c {
                FilterChip::Show => {
                    for p in QuickPreset::ALL {
                        ui.selectable_value(&mut preset, p, p.label()).on_hover_text(p.tip());
                    }
                }
                FilterChip::Group => {
                    let max_h = ui.ctx().content_rect().height() - 40.0;
                    egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                        for g in GroupBy::ALL {
                            ui.selectable_value(&mut d.group_by, g, g.label());
                        }
                    });
                }
            });
            if clear {
                match c {
                    FilterChip::Show => preset = QuickPreset::All,
                    FilterChip::Group => d.group_by = GroupBy::None,
                }
            }
            if preset != d.preset {
                self.set_preset(d, preset);
            }
            if d.group_by != group_before {
                self.scroll_to_sel = true;
                self.mark_config_dirty();
            }
            let name = match c {
                FilterChip::Show => "chip:show",
                FilterChip::Group => "chip:group",
            };
            self.targets.record(Target::Feature(name), body.rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TopBarItem as I;

    /// The middle search narrows from 280 to 160 px beside what else is in the middle, then
    /// gives up its place.
    #[test]
    fn the_middle_search_narrows_then_gives_way() {
        assert_eq!(middle_search_width(600.0, 0.0), Some(280.0));
        assert_eq!(middle_search_width(200.0, 0.0), Some(200.0));
        assert_eq!(middle_search_width(260.0, 80.0), Some(180.0));
        assert_eq!(middle_search_width(150.0, 0.0), None);
    }

    /// A middle that gave way leads the right part; a search in use comes back at its start.
    #[test]
    fn the_right_part_takes_the_middle_and_a_search_in_use() {
        let lanes = Lanes { left: vec![I::Views], middle: vec![I::Search], right: vec![I::Sort] };
        assert_eq!(right_part(&lanes, false, false), [I::Sort]);
        assert_eq!(right_part(&lanes, true, false), [I::Search, I::Sort]);
        let off = Lanes { left: vec![], middle: vec![], right: vec![I::Sort] };
        assert_eq!(right_part(&off, false, true), [I::Search, I::Sort]);
        assert_eq!(right_part(&off, false, false), [I::Sort]);
    }

    /// A step comes back once the bar is wide enough again, the last one first; the first
    /// steps only draw the bar narrower, then the middle leaves, then the extras.
    #[test]
    fn the_steps_come_back_as_the_bar_widens() {
        let mut gw = GiveWay::default();
        assert!(gw.fit(1480.0).wordmark);
        gw.give_way(1480.0, 30.0, true);
        assert!(!gw.fit(1480.0).wordmark && gw.fit(1480.0).view_labels);
        assert_eq!(gw.search_floor(), MIDDLE_SEARCH_MAX);
        for _ in 0..2 {
            gw.give_way(1480.0, 10.0, true);
        }
        assert!(!gw.fit(1480.0).slider && !gw.middle_out());
        assert_eq!(gw.search_floor(), MIDDLE_SEARCH_MIN);
        gw.give_way(1480.0, 10.0, true);
        assert!(gw.middle_out() && !gw.short());
        gw.give_way(1000.0, 10.0, true);
        assert!(gw.short());
        // Back from 1550 px (the first step), 1530 px (the next three) and 1050 px (the last).
        assert_eq!(gw.widened(1049.0).steps, 5);
        assert_eq!(gw.widened(1529.0).steps, 4);
        assert_eq!(gw.widened(1530.0).steps, 1);
        assert_eq!(gw.widened(1550.0).steps, 0);
    }
}
