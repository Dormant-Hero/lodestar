//! A top bar the user arranged (Customise top bar): the left part after ☰, the right part from
//! the right edge, and the middle part centred in the window. When the bar runs out of room it
//! gives way one step at a time, in this order: the name goes, then the view buttons' words and
//! the Sort:/Group: prefixes, then the cover-size slider; then the middle search narrows from
//! 280 to 160 px, then the middle joins the start of the right part; last, Group by, Show: and
//! Random game go into More (back even when switched off) and the search becomes a button, as
//! on today's bar.

use super::{BarFit, CHIP_GAP, More};
use crate::app::AppState;
use crate::config::{DesktopView, GroupBy, Lanes, QuickPreset, TopBarChoice, TopBarItem};
use crate::ui::desktop::DesktopUi;
use crate::ui::desktop::targets::Target;
use egui::{Align, Layout, Ui};

/// The middle search's widest and narrowest.
const MIDDLE_SEARCH_MAX: f32 = 280.0;
const MIDDLE_SEARCH_MIN: f32 = 160.0;
/// Air between the middle part and the parts beside it.
const MIDDLE_AIR: f32 = 12.0;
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
    /// What the parts after the left one took last frame (the level's room).
    others_w: f32,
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

    /// One more step, `short` px of room being missing in a bar `bar_w` wide.
    fn give_way(&mut self, bar_w: f32, short: f32) {
        if self.steps < STEPS {
            self.back[self.steps] = bar_w + short + COME_BACK;
            self.steps += 1;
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
        }

        // ---- left, after ☰
        let start = ui.cursor().left();
        for &item in &lanes.left {
            self.bar_item(ui, st, item, fit, short, gw.others_w, &mut more);
        }
        let left_end = ui.min_rect().right().max(start);

        // ---- right, from the right edge; More at its start (after a search that leads it)
        let middle_out = gw.middle_out();
        let right = right_part(&lanes, middle_out, self.search_in_use(ui));
        let middle: Vec<TopBarItem> = if middle_out { vec![] } else { lanes.middle.clone() };
        // The chips go by the search, wherever it is; with no search on the bar, by More.
        let search_in_middle = middle.contains(&TopBarItem::Search);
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
                        self.search_chips(ui, st, tb, true);
                    }
                    self.bar_item(ui, st, item, fit, short, gw.others_w, &mut more);
                }
                if !lead_search {
                    if !right.contains(&TopBarItem::Search) && !search_in_middle {
                        self.search_chips(ui, st, tb, true);
                    }
                    self.bar_more_button(ui, st, tb, more, short);
                }
                ui.min_rect().left()
            })
            .inner;

        // ---- middle, centred in the window
        // Room on the tighter side of the centre (the chips take theirs on the right), and what
        // the middle wants of it.
        let half_room = (centre - left_end).min(right_start - centre - gw.chips_w) - MIDDLE_AIR;
        let mut missing = left_end + 6.0 - right_start;
        let mut middle_need = 0.0;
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
                    let at = child.cursor().left();
                    self.search_chips(&mut child, st, tb, false);
                    chips_w = child.cursor().left() - at;
                } else {
                    self.bar_item(&mut child, st, item, fit, short, gw.others_w, &mut more);
                }
            }
            let drawn = child.min_rect().width() - chips_w;
            gw.middle_w = (drawn + 6.0 - drawn_search).max(0.0);
            gw.slack = (total - drawn).max(0.0);
            gw.chips_w = chips_w;
            middle_need = gw.middle_w + if search_in_middle { MIDDLE_SEARCH_MIN } else { 0.0 };
        }

        // ---- not enough room: one more step (the next frame draws it)
        if missing > 0.0 {
            gw.give_way(bar_w, missing);
        }
        gw.others_w = (bar.right() - right_start) + middle_need;
        if gw != before {
            ui.data_mut(|d| d.insert_temp(give_way_id(), gw));
            if gw.steps != before.steps || gw.slack != before.slack || gw.chips_w != before.chips_w {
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

    /// One item of an arranged bar, as today's bar draws it. `short`: Group by, Show: and
    /// Random game are in More. `others_w`: what the rest of the bar takes (the level's room).
    #[allow(clippy::too_many_arguments)]
    fn bar_item(
        &mut self,
        ui: &mut Ui,
        st: &mut AppState,
        item: TopBarItem,
        fit: BarFit,
        short: bool,
        others_w: f32,
        more: &mut More,
    ) {
        let view = st.config.desktop.view;
        if item == TopBarItem::Card {
            if crate::ui::gamer_card::in_top_bar(st) {
                let room = ui.available_width() - CHIP_GAP - others_w;
                match self.card_chip(ui, st, room) {
                    Some(r) => self.targets.record(Target::Feature("gamer_card"), r.rect),
                    None => more.card = true,
                }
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
            TopBarItem::Search => ("search", self.search_box(ui).rect),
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

    /// A filter or grouping that is on while its control is off the bar: a chip by the search
    /// ("Installed ✕", "Grouped by Source ✕"). The chip opens the control's choices; ✕ switches
    /// it off. `rtl`: drawn into a right-to-left part (the last chip first). Nothing while
    /// nothing is on: sort never has one, every list has a sort.
    pub(super) fn search_chips(&mut self, ui: &mut Ui, st: &mut AppState, tb: &TopBarChoice, rtl: bool) {
        let d = &st.config.desktop;
        let mut chips = vec![];
        if !tb.shows(TopBarItem::Show) && d.preset != QuickPreset::All {
            chips.push(FilterChip::Show);
        }
        if !tb.shows(TopBarItem::Group) && d.group_by != GroupBy::None {
            chips.push(FilterChip::Group);
        }
        if rtl {
            chips.reverse();
        }
        for c in chips {
            let d = &mut st.config.desktop;
            let label = match c {
                FilterChip::Show => d.preset.label().to_string(),
                FilterChip::Group => format!("Grouped by {}", d.group_by.label()),
            };
            let (body, clear) = super::filter_chip(ui, &label, rtl, &self.pal);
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

#[derive(Clone, Copy)]
enum FilterChip {
    Show,
    Group,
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
        gw.give_way(1480.0, 30.0);
        assert!(!gw.fit(1480.0).wordmark && gw.fit(1480.0).view_labels);
        assert_eq!(gw.search_floor(), MIDDLE_SEARCH_MAX);
        for _ in 0..2 {
            gw.give_way(1480.0, 10.0);
        }
        assert!(!gw.fit(1480.0).slider && !gw.middle_out());
        assert_eq!(gw.search_floor(), MIDDLE_SEARCH_MIN);
        gw.give_way(1480.0, 10.0);
        assert!(gw.middle_out() && !gw.short());
        gw.give_way(1000.0, 10.0);
        assert!(gw.short());
        // Back from 1550 px (the first step), 1530 px (the next three) and 1050 px (the last).
        assert_eq!(gw.widened(1049.0).steps, 5);
        assert_eq!(gw.widened(1529.0).steps, 4);
        assert_eq!(gw.widened(1530.0).steps, 1);
        assert_eq!(gw.widened(1550.0).steps, 0);
    }
}
