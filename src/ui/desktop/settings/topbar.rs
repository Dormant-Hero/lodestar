//! Settings → Appearance → Top bar: where each control of the desktop top bar goes. Every
//! control is a tile in the bar's LEFT, MIDDLE or RIGHT part, or in "Not on the bar". A tile is
//! dragged with the mouse, or picked up with Enter (A on a pad), carried with the arrows (the
//! D-pad) and put down again; Delete (X) takes it off the bar. ☰ stays first, always. A bar that
//! is still in today's order writes no layout, just what was taken off.

use super::rows;
use super::*;
use crate::config::{Lane, Lanes, TopBarChoice, TopBarItem};
use crate::ui::desktop::emulation_ui::row_separator;
use crate::ui::widgets::with_alpha;
use egui::{Id, Key, Rect, Response, Sense, Stroke, vec2};

/// The four places a tile can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Area {
    Left,
    Middle,
    Right,
    Off,
}

const BAR: [Area; 3] = [Area::Left, Area::Middle, Area::Right];
const AREAS: [Area; 4] = [Area::Left, Area::Middle, Area::Right, Area::Off];

impl Area {
    fn of(lane: Lane) -> Area {
        match lane {
            Lane::Left => Area::Left,
            Lane::Middle => Area::Middle,
            Lane::Right => Area::Right,
        }
    }

    fn lane(self) -> Option<Lane> {
        match self {
            Area::Left => Some(Lane::Left),
            Area::Middle => Some(Lane::Middle),
            Area::Right => Some(Lane::Right),
            Area::Off => None,
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Area::Left => "LEFT",
            Area::Middle => "MIDDLE",
            Area::Right => "RIGHT",
            Area::Off => "NOT ON THE BAR · drag a control here, or back onto the bar",
        }
    }
}

/// The bar as the editor shows it: its three parts and the controls off it, each in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Board {
    pub lanes: Lanes,
    pub off: Vec<TopBarItem>,
}

impl Board {
    /// The bar from the settings. The gamer card's level is a tile only while the card is shown
    /// (`offered`), and on the bar while its switch is on too (`card_on`).
    pub fn of(tb: &TopBarChoice, offered: bool, card_on: bool) -> Board {
        let mut lanes = tb.lanes();
        if !(offered && card_on) {
            for l in [Lane::Left, Lane::Middle, Lane::Right] {
                lanes.lane_mut(l).retain(|&i| i != TopBarItem::Card);
            }
        }
        let off = TopBarItem::PLACED
            .into_iter()
            .filter(|&i| lanes.find(i).is_none() && (i != TopBarItem::Card || offered))
            .collect();
        Board { lanes, off }
    }

    pub fn area(&self, a: Area) -> &Vec<TopBarItem> {
        match a.lane() {
            Some(l) => self.lanes.lane(l),
            None => &self.off,
        }
    }

    fn area_mut(&mut self, a: Area) -> &mut Vec<TopBarItem> {
        match a.lane() {
            Some(l) => self.lanes.lane_mut(l),
            None => &mut self.off,
        }
    }

    /// Where `item` is: its area and its place in it.
    pub fn find(&self, item: TopBarItem) -> Option<(Area, usize)> {
        AREAS.into_iter().find_map(|a| self.area(a).iter().position(|&i| i == item).map(|n| (a, n)))
    }

    /// `item` into `area` before the tile at `index` (past the last: at the end).
    pub fn place(&mut self, item: TopBarItem, area: Area, index: usize) {
        let from = self.find(item);
        for a in AREAS {
            self.area_mut(a).retain(|&i| i != item);
        }
        // Further along its own area: the places after it moved up by one.
        let index = match from {
            Some((a, n)) if a == area && n < index => index - 1,
            _ => index,
        };
        let v = self.area_mut(area);
        v.insert(index.min(v.len()), item);
    }

    /// ← / →: one place along; at the end of a part, into the next part (never off the bar).
    pub fn step(&mut self, item: TopBarItem, forward: bool) {
        let Some((a, n)) = self.find(item) else { return };
        let Some(pos) = BAR.iter().position(|&b| b == a) else { return };
        let len = self.area(a).len();
        if forward && n + 1 < len {
            self.area_mut(a).swap(n, n + 1);
        } else if !forward && n > 0 {
            self.area_mut(a).swap(n, n - 1);
        } else if forward && pos + 1 < BAR.len() {
            self.place(item, BAR[pos + 1], 0);
        } else if !forward && pos > 0 {
            let to = BAR[pos - 1];
            let end = self.area(to).len();
            self.place(item, to, end);
        }
    }

    /// ↑ / ↓: into the area before / after (left, middle, right, not on the bar): at its start
    /// going down, at its end going up.
    pub fn jump(&mut self, item: TopBarItem, down: bool) {
        let Some((a, _)) = self.find(item) else { return };
        let pos = AREAS.iter().position(|&b| b == a).unwrap_or(0);
        let to = match (down, pos) {
            (true, p) if p + 1 < AREAS.len() => AREAS[p + 1],
            (false, p) if p > 0 => AREAS[p - 1],
            _ => return,
        };
        let at = if down { 0 } else { self.area(to).len() };
        self.place(item, to, at);
    }

    /// Back onto the bar where today's order has it (Enter on a tile off the bar).
    pub fn home(&mut self, item: TopBarItem) {
        let lane = item.default_lane();
        let today = Lanes::today();
        let order = today.lane(lane);
        let rank = |i: &TopBarItem| order.iter().position(|o| o == i);
        let at = self.lanes.lane(lane).iter().take_while(|i| rank(i).is_some_and(|r| Some(r) < rank(&item))).count();
        self.place(item, Area::of(lane), at);
    }

    /// Today's order with only what is on this board: such a bar needs no layout.
    fn is_todays_order(lanes: &Lanes) -> bool {
        let today = Lanes::today();
        let keep = |l: &Vec<TopBarItem>| -> Vec<TopBarItem> {
            l.iter().copied().filter(|&i| lanes.find(i).is_some()).collect()
        };
        *lanes == Lanes { left: keep(&today.left), middle: keep(&today.middle), right: keep(&today.right) }
    }

    /// Into the settings. While the card is shown, the level's switch follows its tile; while
    /// it isn't, the level keeps its place. A bar in today's order keeps no layout.
    pub fn apply(&self, tb: &mut TopBarChoice, card_on: &mut bool, offered: bool) {
        let mut lanes = self.lanes.clone();
        let before = tb.lanes();
        if offered {
            *card_on = lanes.find(TopBarItem::Card).is_some();
        } else if let Some(l) = before.find(TopBarItem::Card) {
            let n = before.lane(l).iter().position(|&i| i == TopBarItem::Card).unwrap_or(0);
            let v = lanes.lane_mut(l);
            v.insert(n.min(v.len()), TopBarItem::Card);
        }
        if Self::is_todays_order(&lanes) {
            let more = tb.more;
            tb.reset();
            tb.more = more;
            for i in TopBarItem::PLACED {
                tb.set(i, lanes.find(i).is_some());
            }
        } else {
            tb.set_lanes(&lanes);
        }
    }
}

/// The tile carried with the keyboard or a pad (egui's temporary data).
fn carried_id() -> Id {
    Id::unique("ls_topbar_carried")
}

/// A tile's widget id: one for its control wherever it is, so the focus follows it.
pub(super) fn tile_id(item: TopBarItem) -> Id {
    Id::unique(("ls_topbar_tile", item.key()))
}

fn tile_tip(item: TopBarItem) -> Option<&'static str> {
    match item {
        TopBarItem::Name => Some("LODESTAR at the left of the bar, in a wide window"),
        TopBarItem::CoverSize => Some("The Grid view's slider. Ctrl + mouse wheel over the covers changes it too"),
        TopBarItem::Search => Some("Ctrl+F still opens it, and it stays on the bar while you search"),
        TopBarItem::Card => Some("Your level; click it on the bar to open the card"),
        _ => None,
    }
}

/// A change to the board this frame.
enum Move {
    Place(TopBarItem, Area, usize),
    Step(TopBarItem, bool),
    Jump(TopBarItem, bool),
    Home(TopBarItem),
}

pub(super) fn block(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    rows::note(
        ui,
        pal,
        "Drag a control to where you want it: left, middle or right. The small preview shows the result.",
    );
    let offered = crate::ui::gamer_card::shown(&st.config.gamer_card, &st.config.achievements);
    let card_on = st.config.gamer_card.bar_chip && st.config.desktop.topbar.shows(TopBarItem::Card);
    let board = Board::of(&st.config.desktop.topbar, offered, card_on);
    let mut carried: Option<TopBarItem> = ui.data(|d| d.get_temp(carried_id()));
    if carried.is_some_and(|c| board.find(c).is_none()) {
        carried = None;
    }
    let mut moves = vec![];
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        preview(ui, pal, &board);
        ui.add_space(10.0);
        let gap = 10.0;
        let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
        if side_by_side(w, widest_tile(ui)) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for a in BAR {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        caption(ui, pal, a);
                        area(ui, pal, &board, a, &mut carried, &mut moves);
                    });
                }
            });
        } else {
            // Too narrow for three columns (Settings in a small window of its own): one under
            // another, so no tile runs out of its area.
            for a in BAR {
                caption(ui, pal, a);
                area(ui, pal, &board, a, &mut carried, &mut moves);
                ui.add_space(6.0);
            }
        }
        ui.add_space(8.0);
        caption(ui, pal, Area::Off);
        area(ui, pal, &board, Area::Off, &mut carried, &mut moves);
        ui.add_space(6.0);
        key_hints(ui, pal);
    });
    let mut next = board.clone();
    for m in moves {
        match m {
            Move::Place(i, a, n) => next.place(i, a, n),
            Move::Step(i, f) => next.step(i, f),
            Move::Jump(i, d) => next.jump(i, d),
            Move::Home(i) => next.home(i),
        }
    }
    ui.data_mut(|d| match carried {
        Some(c) => {
            d.insert_temp(carried_id(), c);
        }
        None => d.remove::<TopBarItem>(carried_id()),
    });
    if next != board {
        next.apply(&mut st.config.desktop.topbar, &mut st.config.gamer_card.bar_chip, offered);
        ch = true;
    }
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Show the More button (•••)",
        "Off: right-click the bar, or ☰ → Top bar, for what you took off",
        Some("On a bar too short for everything, it comes back by itself."),
        &mut st.config.desktop.topbar.more,
    );
    row_separator(ui, pal);
    let tb = &mut st.config.desktop.topbar;
    let standard = standard(tb);
    let mut reset = false;
    rows::row(ui, pal, "Back to the standard layout", "", None, |ui| {
        reset = ui.add_enabled(!standard, egui::Button::new("Reset")).clicked();
    });
    if reset {
        tb.reset();
        ch = true;
    }
    ch
}

/// What the section's title row says about the bar.
pub(super) fn summary(tb: &TopBarChoice) -> String {
    let off = TopBarItem::ALL.iter().filter(|&&i| !tb.shows(i)).count();
    match (tb.customised(), off) {
        (false, 0) => "standard layout".into(),
        (true, 0) => "arranged".into(),
        (false, n) => format!("{n} off the bar"),
        (true, n) => format!("arranged, {n} off the bar"),
    }
}

/// The standard bar: today's order, everything of this version on it, the More button on.
fn standard(tb: &TopBarChoice) -> bool {
    !tb.customised() && TopBarItem::ALL.iter().all(|&i| tb.shows(i)) && tb.more
}

fn caption(ui: &mut Ui, pal: &Pal, a: Area) {
    ui.label(egui::RichText::new(a.caption()).size(11.0).color(pal.dim));
}

/// One area: its tiles in a drop zone, in the bar's order from left to right. (A right part
/// filled from the right would read backwards once its tiles wrap onto a second row.)
fn area(ui: &mut Ui, pal: &Pal, board: &Board, a: Area, carried: &mut Option<TopBarItem>, moves: &mut Vec<Move>) {
    let frame = egui::Frame::new().inner_margin(8).corner_radius(6).stroke(Stroke::new(1.0, with_alpha(pal.dim, 90)));
    let items = board.area(a).clone();
    let (inner, dropped) = ui.dnd_drop_zone::<TopBarItem, Vec<(TopBarItem, Rect)>>(frame, |ui| {
        ui.set_min_size(vec2(ui.available_width(), 34.0));
        let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
        // One row high to start with, as egui's own wrapping rows: a taller start would centre
        // the tiles in all the height there is.
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), layout, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if a == Area::Left {
                locked_menu_tile(ui, pal);
            }
            let mut rects: Vec<(TopBarItem, Rect)> = vec![];
            for &item in &items {
                let r = tile(ui, pal, item, *carried == Some(item));
                keys(ui, &r, item, a, carried, moves);
                rects.push((item, r.rect));
            }
            if items.is_empty() && a == Area::Off {
                ui.label(egui::RichText::new("Nothing taken off").color(pal.dim));
            }
            rects
        })
        .inner
    });
    let rects = inner.inner;
    // Where a tile let go over the area goes: before the first tile the pointer is before.
    let at = |p: egui::Pos2| {
        rects
            .iter()
            .position(|(_, r)| p.y < r.top() || (p.y <= r.bottom() && p.x < r.center().x))
            .unwrap_or(rects.len())
    };
    if let Some(p) = ui.ctx().pointer_interact_pos()
        && inner.response.contains_pointer()
        && egui::DragAndDrop::has_payload_of_type::<TopBarItem>(ui.ctx())
    {
        // A line where it would land.
        let n = at(p);
        let line = match (rects.get(n), n.checked_sub(1).and_then(|m| rects.get(m))) {
            (Some((_, r)), _) => Some((r.left() - 3.0, r.y_range())),
            (None, Some((_, r))) => Some((r.right() + 3.0, r.y_range())),
            _ => None,
        };
        if let Some((x, y)) = line {
            ui.painter().vline(x, y, Stroke::new(2.0, pal.accent));
        }
    }
    if let Some(item) = dropped {
        let p = ui.ctx().pointer_interact_pos().unwrap_or(inner.response.rect.right_bottom());
        moves.push(Move::Place(*item, a, at(p)));
        *carried = None;
    }
}

/// ☰, always first on the left: shown, never moved.
fn locked_menu_tile(ui: &mut Ui, pal: &Pal) {
    let g = ui.painter().layout_no_wrap("Menu".into(), egui::FontId::proportional(13.0), pal.dim);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 50.0, 30.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_stroke(rect, 6.0, Stroke::new(1.0, with_alpha(pal.dim, 70)), egui::StrokeKind::Inside);
        let icon = Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
        crate::ui::widgets::paint_icon(p, icon, crate::ui::widgets::Icon::Menu, pal.dim);
        p.galley(egui::pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g.clone(), pal.dim);
        // A small padlock.
        let c = egui::pos2(rect.right() - 12.0, rect.center().y + 2.0);
        p.rect_filled(Rect::from_center_size(c, vec2(8.0, 6.0)), 1.0, pal.dim);
        let shackle = Rect::from_center_size(c - vec2(0.0, 5.0), vec2(5.0, 7.0));
        p.rect_stroke(shackle, 2.5, Stroke::new(1.2, pal.dim), egui::StrokeKind::Middle);
    }
    r.on_hover_text("☰ stays first on the bar: it is the way to Settings");
}

/// One tile: a grip and its name. `carried`: picked up with the keyboard or a pad. Dragged with
/// the mouse it follows the pointer and leaves a faint copy where it was.
/// A tile's width: its name, the grip and the margins.
fn tile_width(ui: &Ui, item: TopBarItem) -> f32 {
    ui.painter().layout_no_wrap(item.label().into(), TILE_FONT, egui::Color32::WHITE).size().x + 32.0
}

const TILE_FONT: egui::FontId = egui::FontId::proportional(13.0);

/// The widest tile there can be, with its area's margins.
fn widest_tile(ui: &Ui) -> f32 {
    TopBarItem::ALL.iter().map(|&i| tile_width(ui, i)).fold(0.0, f32::max) + 18.0
}

/// Whether the three parts fit side by side in columns `column` wide.
fn side_by_side(column: f32, widest: f32) -> bool {
    column >= widest
}

fn tile(ui: &mut Ui, pal: &Pal, item: TopBarItem, carried: bool) -> Response {
    let g = ui.painter().layout_no_wrap(item.label().into(), TILE_FONT, pal.text);
    let (rect, _) = ui.allocate_exact_size(vec2(tile_width(ui, item), 30.0), Sense::hover());
    let r = ui.interact(rect, tile_id(item), Sense::click_and_drag());
    let spoken = if carried { format!("{}, picked up", item.label()) } else { item.label().to_string() };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, &spoken));
    r.dnd_set_drag_payload(item);
    let dragged = r.dragged();
    let paint = |p: &egui::Painter, rect: Rect, faint: bool| {
        let a = |c: egui::Color32, al: u8| with_alpha(c, if faint { al / 3 } else { al });
        let lifted = carried || (dragged && !faint);
        let fill = if lifted { a(pal.accent, 60) } else { a(pal.text, if r.hovered() { 24 } else { 12 }) };
        p.rect_filled(rect, 6.0, fill);
        let stroke = if lifted { Stroke::new(2.0, a(pal.accent, 255)) } else { Stroke::new(1.0, a(pal.dim, 120)) };
        p.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
        // The grip: two columns of three dots.
        for (dx, dy) in [(0.0, -4.0), (0.0, 0.0), (0.0, 4.0), (3.5, -4.0), (3.5, 0.0), (3.5, 4.0)] {
            p.circle_filled(egui::pos2(rect.left() + 9.0 + dx, rect.center().y + dy), 1.1, a(pal.dim, 230));
        }
        let at = egui::pos2(rect.left() + 21.0, rect.center().y - g.size().y / 2.0);
        p.galley_with_override_text_color(at, g.clone(), a(pal.text, 255));
    };
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, dragged);
    }
    if dragged && let (Some(now), Some(from)) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.press_origin())) {
        let layer = egui::LayerId::new(egui::Order::Tooltip, tile_id(item).with("dragged"));
        paint(&ui.ctx().layer_painter(layer), rect.translate(now - from), false);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 8.0, ui.visuals().selection.stroke, egui::StrokeKind::Outside);
    }
    match tile_tip(item) {
        Some(t) if !dragged => r.on_hover_text(t),
        _ => r,
    }
}

/// The keyboard (and a pad, which sends the same keys) on a focused tile. Enter picks it up or
/// puts it down (on a tile off the bar: puts it back on the bar where it was), the arrows carry
/// it, Delete takes it off the bar, Esc puts it down. Not carried, the arrows move the focus.
fn keys(ui: &Ui, r: &Response, item: TopBarItem, a: Area, carried: &mut Option<TopBarItem>, moves: &mut Vec<Move>) {
    let id = r.id;
    if !r.has_focus() {
        if *carried == Some(item) {
            // The focus went elsewhere (a click, Tab): put down where it is.
            *carried = None;
        }
        return;
    }
    let pressed = |k: Key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    let arrows = [
        (Key::ArrowLeft, egui::FocusDirection::Left),
        (Key::ArrowRight, egui::FocusDirection::Right),
        (Key::ArrowUp, egui::FocusDirection::Up),
        (Key::ArrowDown, egui::FocusDirection::Down),
    ];
    // The arrows and Esc are the tile's while it is carried, from the pass it is picked up in:
    // egui reads the filter as the next pass begins.
    let hold = |ui: &Ui| {
        ui.memory_mut(|m| {
            let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false };
            m.set_focus_lock_filter(id, filter);
        })
    };
    if *carried == Some(item) {
        hold(ui);
        for (k, _) in arrows {
            if pressed(k) {
                // Had egui already taken the arrow as a move of the focus, it stays here.
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                moves.push(match k {
                    Key::ArrowLeft => Move::Step(item, false),
                    Key::ArrowRight => Move::Step(item, true),
                    Key::ArrowUp => Move::Jump(item, false),
                    _ => Move::Jump(item, true),
                });
            }
        }
        let off = pressed(Key::Delete) || pressed(Key::Backspace);
        if off {
            moves.push(Move::Place(item, Area::Off, usize::MAX));
        }
        if off || pressed(Key::Enter) || pressed(Key::Space) || pressed(Key::Escape) {
            *carried = None;
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter::default()));
        }
        return;
    }
    // A pad's arrows come after egui moved the focus for this pass: move it here.
    for (k, dir) in arrows {
        if ui.input(|i| i.key_pressed(k) && i.modifiers.is_none()) {
            ui.memory_mut(|m| m.move_focus(dir));
        }
    }
    if pressed(Key::Enter) || pressed(Key::Space) {
        if a == Area::Off {
            moves.push(Move::Home(item));
        } else {
            *carried = Some(item);
            hold(ui);
        }
    } else if a != Area::Off && (pressed(Key::Delete) || pressed(Key::Backspace)) {
        moves.push(Move::Place(item, Area::Off, usize::MAX));
    }
}

type Hint = (&'static [&'static str], &'static str);

/// The hint line: the pad's buttons when the pad was used last, else the keyboard's keys.
fn hints(pad: bool) -> [Hint; 4] {
    if pad {
        [
            (&["D-pad ← →"], "move along"),
            (&["D-pad ↑ ↓"], "to another area"),
            (&["A"], "pick up · put down"),
            (&["X"], "take off the bar"),
        ]
    } else {
        [
            (&["←", "→"], "move along"),
            (&["↑", "↓"], "to another area"),
            (&["Enter"], "pick up · put down"),
            (&["Delete"], "take off the bar"),
        ]
    }
}

/// The keys (or the pad's buttons), in one quiet line under the areas. Each key and what it
/// does wrap as one.
fn key_hints(ui: &mut Ui, pal: &Pal) {
    let pad = crate::ui::desktop::pad::used_last(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for (keys, what) in hints(pad) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for k in keys {
                    egui::Frame::new()
                        .stroke(Stroke::new(1.0, with_alpha(pal.dim, 110)))
                        .corner_radius(3)
                        .inner_margin(egui::Margin::symmetric(4, 0))
                        .show(ui, |ui| ui.label(egui::RichText::new(*k).size(11.0).color(pal.dim)));
                }
                ui.label(egui::RichText::new(what).size(11.0).color(pal.dim));
            });
        }
    });
}

/// A control's name in the small preview: short, as the bar shows most of them as icons.
fn mini(item: TopBarItem) -> &'static str {
    match item {
        TopBarItem::Name => "LODESTAR",
        TopBarItem::Views => "Views",
        TopBarItem::CoverSize => "Size",
        TopBarItem::Search => "Search",
        TopBarItem::Show => "Show",
        TopBarItem::Random => "Random",
        TopBarItem::Group => "Group",
        TopBarItem::Sort => "Sort",
        TopBarItem::Reverse => "Reverse",
        TopBarItem::Sidebar => "Sidebar",
        TopBarItem::Details => "Details",
        TopBarItem::Card => "Level",
    }
}

/// How the preview fits a bar into `room`: the scale for every chip (at most 1), so the left,
/// middle and right parts never run into each other.
fn preview_scale(needed: f32, room: f32) -> f32 {
    if needed <= room || needed <= 0.0 { 1.0 } else { (room / needed).max(0.3) }
}

/// The bar in small: ☰, then each part where it sits.
fn preview(ui: &mut Ui, pal: &Pal, board: &Board) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 4.0, with_alpha(pal.text, 14));
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, with_alpha(pal.dim, 70)), egui::StrokeKind::Inside);
    let menu = Rect::from_center_size(egui::pos2(rect.left() + 12.0, rect.center().y), vec2(10.0, 10.0));
    crate::ui::widgets::paint_icon(&p, menu, crate::ui::widgets::Icon::Menu, pal.dim);

    // Measured at full size first, then all scaled alike to fit.
    let full = egui::FontId::proportional(10.0);
    let text_w = |i: TopBarItem| p.layout_no_wrap(mini(i).to_owned(), full.clone(), pal.dim).size().x;
    let (pad, gap, part_gap) = (10.0, 4.0, 16.0);
    let lane_w = |l: &[TopBarItem]| -> f32 {
        l.iter().map(|&i| text_w(i) + pad).sum::<f32>() + gap * l.len().saturating_sub(1) as f32
    };
    let (lw, mw, rw) = (lane_w(&board.lanes.left), lane_w(&board.lanes.middle), lane_w(&board.lanes.right));
    let parts = [lw, mw, rw].iter().filter(|w| **w > 0.0).count();
    let room = rect.width() - 24.0 - 6.0;
    let k = preview_scale(lw + mw + rw + part_gap * parts.saturating_sub(1) as f32, room);
    let font = egui::FontId::proportional((10.0 * k).max(6.0));
    let draw = |x: f32, i: TopBarItem| -> f32 {
        let w = (text_w(i) + pad) * k;
        let r = Rect::from_min_size(egui::pos2(x, rect.top() + 4.0), vec2(w, rect.height() - 8.0));
        p.rect_stroke(r, 3.0, Stroke::new(1.0, with_alpha(pal.dim, 110)), egui::StrokeKind::Inside);
        let g = p.layout_no_wrap(mini(i).to_owned(), font.clone(), pal.dim);
        p.with_clip_rect(r.shrink(1.0)).galley(
            egui::pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0),
            g,
            pal.dim,
        );
        w + gap * k
    };
    let left0 = rect.left() + 24.0;
    let mut x = left0;
    for &i in &board.lanes.left {
        x += draw(x, i);
    }
    let right0 = rect.right() - 6.0 - rw * k;
    let mut x = right0;
    for &i in &board.lanes.right {
        x += draw(x, i);
    }
    // The middle sits in the centre when it can, else between the other two.
    let (lo, hi) = (left0 + lw * k + part_gap * k, right0 - part_gap * k);
    let mut x = (rect.center().x - mw * k / 2.0).clamp(lo, (hi - mw * k).max(lo));
    for &i in &board.lanes.middle {
        x += draw(x, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TopBarItem as I;

    /// A bar nobody arranged is today's order; the level is a tile only while the card is shown.
    #[test]
    fn the_board_starts_from_todays_bar() {
        let tb = TopBarChoice::default();
        let b = Board::of(&tb, false, false);
        assert_eq!(b.lanes.left, [I::Name, I::Views, I::CoverSize]);
        assert!(b.lanes.middle.is_empty() && b.off.is_empty());
        assert_eq!(Board::of(&tb, true, false).off, [I::Card], "shown, off the bar until switched on");
        assert_eq!(Board::of(&tb, true, true).lanes.left, [I::Name, I::Views, I::Card, I::CoverSize]);
    }

    /// ← → move along a part and on into the next at its end; ↑ ↓ go to the area before or after,
    /// down to "Not on the bar"; Enter on a tile off the bar puts it back where today's order has
    /// it.
    #[test]
    fn tiles_move_with_the_keys() {
        let mut b = Board::of(&TopBarChoice::default(), false, false);
        b.step(I::Search, false);
        assert_eq!(b.lanes.middle, [I::Search], "from the start of the right part into the middle");
        b.step(I::Search, false);
        assert_eq!(b.lanes.left.last(), Some(&I::Search), "on to the end of the left part");
        b.step(I::Search, true);
        b.step(I::Search, true);
        assert_eq!(b.lanes.right.first(), Some(&I::Search));
        b.step(I::Details, true);
        assert_eq!(b.lanes.right.last(), Some(&I::Details), "the bar's end: it stays");
        b.jump(I::Sort, true);
        assert_eq!(b.off, [I::Sort], "down from the right part: off the bar");
        b.jump(I::Sort, true);
        assert_eq!(b.off, [I::Sort], "nothing below");
        b.home(I::Sort);
        assert_eq!(b, Board::of(&TopBarChoice::default(), false, false), "back in its place");
        b.jump(I::Name, false);
        assert_eq!(b.lanes.left[0], I::Name, "nothing above the left part");
    }

    /// Dropped further along its own area, a tile lands where it was dropped.
    #[test]
    fn a_tile_dropped_further_along_its_own_area_lands_there() {
        let mut b = Board::of(&TopBarChoice::default(), false, false);
        b.place(I::Name, Area::Left, 2);
        assert_eq!(b.lanes.left, [I::Views, I::Name, I::CoverSize]);
        b.place(I::CoverSize, Area::Left, 0);
        assert_eq!(b.lanes.left, [I::CoverSize, I::Views, I::Name]);
        b.place(I::Group, Area::Off, usize::MAX);
        assert_eq!(b.off, [I::Group]);
    }

    /// A board still in today's order writes no layout, just what was taken off; any other writes
    /// the layout; the level's switch follows its tile while the card is shown.
    #[test]
    fn only_a_real_arrangement_writes_a_layout() {
        let mut tb = TopBarChoice::default();
        let mut card = false;
        let mut b = Board::of(&tb, true, false);
        b.place(I::Group, Area::Off, usize::MAX);
        b.apply(&mut tb, &mut card, true);
        assert!(!tb.customised() && !tb.shows(I::Group) && !card);
        b.place(I::Search, Area::Middle, 0);
        b.home(I::Card);
        b.apply(&mut tb, &mut card, true);
        assert!(tb.customised() && card);
        assert_eq!(tb.lanes().middle, [I::Search]);
        let mut b = Board::of(&tb, true, true);
        b.home(I::Search);
        b.home(I::Group);
        b.apply(&mut tb, &mut card, true);
        assert!(!tb.customised(), "today's order again: no layout");
        assert!(tb.is_empty(), "{tb:?}");
        assert!(card, "the level stays on");
    }

    /// While the card isn't shown its level keeps its place, on an arranged bar too.
    #[test]
    fn the_levels_place_waits_while_the_card_is_off() {
        let mut tb = TopBarChoice::default();
        let mut card = true;
        let mut b = Board::of(&tb, false, true);
        b.place(I::Group, Area::Off, usize::MAX);
        b.apply(&mut tb, &mut card, false);
        assert!(card && tb.shows(I::Card));
        tb.set_lanes(&Lanes { left: vec![I::Card, I::Views], middle: vec![], right: vec![I::Sort] });
        let mut b = Board::of(&tb, false, true);
        assert!(b.find(I::Card).is_none(), "no tile");
        b.place(I::Search, Area::Middle, 0);
        b.apply(&mut tb, &mut card, false);
        assert_eq!(tb.lanes().left, [I::Card, I::Views], "{tb:?}");
        assert!(card);
    }

    #[test]
    fn the_hints_name_the_pad_or_the_keys_never_both() {
        let words = |pad| hints(pad).iter().flat_map(|(k, w)| k.iter().copied().chain([*w])).collect::<Vec<_>>();
        let (keys, pad) = (words(false), words(true));
        assert!(keys.contains(&"Enter") && keys.contains(&"Delete"), "{keys:?}");
        assert!(!keys.iter().any(|w| w.contains("D-pad") || *w == "A" || *w == "X"), "{keys:?}");
        assert!(pad.contains(&"A") && pad.contains(&"X") && pad.iter().any(|w| w.contains("D-pad")), "{pad:?}");
        assert!(!pad.iter().any(|w| w.contains("Enter") || w.contains("Delete")), "{pad:?}");
    }

    #[test]
    fn narrow_columns_put_the_parts_one_under_another() {
        assert!(side_by_side(180.0, 175.0));
        assert!(!side_by_side(113.0, 175.0), "Settings at its own window's smallest");
    }

    #[test]
    fn the_preview_shrinks_a_wide_bar_to_fit() {
        assert_eq!(preview_scale(300.0, 500.0), 1.0);
        assert_eq!(preview_scale(0.0, 500.0), 1.0);
        assert!((preview_scale(1000.0, 500.0) - 0.5).abs() < 1e-6);
        assert_eq!(preview_scale(10_000.0, 500.0), 0.3);
    }

    /// The section's title row says whether the bar was arranged and how much is off it.
    #[test]
    fn the_summary_says_how_the_bar_is() {
        let mut tb = TopBarChoice::default();
        assert_eq!(summary(&tb), "standard layout");
        assert!(standard(&tb));
        tb.set(I::Sort, false);
        assert_eq!(summary(&tb), "1 off the bar");
        tb.set_lanes(&Lanes { left: vec![I::Views], middle: vec![I::Search], right: vec![I::Details] });
        assert!(summary(&tb).starts_with("arranged, "), "{}", summary(&tb));
        tb.reset();
        assert!(standard(&tb) && summary(&tb) == "standard layout");
    }
}
