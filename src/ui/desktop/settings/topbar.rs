//! Settings → Appearance → Top bar: where each control of the desktop top bar goes. Every
//! control is a tile in the bar's LEFT, MIDDLE or RIGHT part, or in "Not on the bar". A tile is
//! dragged with the mouse, or picked up with Enter (A on a pad), carried with the arrows (the
//! D-pad) and put down again; Delete (X) takes it off the bar. Each part is one column of tiles
//! of the same width, so ↑ ↓ move a tile within its part and ← → to the part beside it. ☰ stays
//! first, always. A bar that is still in today's order writes no layout, just what was taken off.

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

    /// A carried tile one step in `dir`, as the areas are drawn. In a part of the bar (a column):
    /// ↑ ↓ within it, ↓ past its end off the bar, ← → into the part beside it on the same row. Off
    /// the bar (a row): ← → along it, ↑ back onto the bar where today's order has it.
    pub fn carry(&mut self, item: TopBarItem, dir: Dir) {
        let Some((a, n)) = self.find(item) else { return };
        let len = self.area(a).len();
        match (a, dir) {
            (Area::Off, Dir::Left) if n > 0 => self.off.swap(n, n - 1),
            (Area::Off, Dir::Right) if n + 1 < len => self.off.swap(n, n + 1),
            (Area::Off, Dir::Up) => self.home(item),
            (Area::Off, _) => {}
            (_, Dir::Up) if n > 0 => self.area_mut(a).swap(n, n - 1),
            (_, Dir::Up) => {}
            (_, Dir::Down) if n + 1 < len => self.area_mut(a).swap(n, n + 1),
            (_, Dir::Down) => self.place(item, Area::Off, usize::MAX),
            (_, Dir::Left | Dir::Right) => {
                let pos = BAR.iter().position(|&b| b == a).unwrap_or(0);
                let to = if dir == Dir::Left { pos.checked_sub(1) } else { Some(pos + 1).filter(|&p| p < BAR.len()) };
                if let Some(to) = to.map(|p| BAR[p]) {
                    // The same row: on the left, ☰ takes the first.
                    let row = n + usize::from(a == Area::Left);
                    self.place(item, to, row.saturating_sub(usize::from(to == Area::Left)));
                }
            }
        }
    }

    /// Back onto the bar where today's order has it (Enter on a tile off the bar).
    pub fn home(&mut self, item: TopBarItem) {
        let lane = item.default_lane();
        let all = Lanes::order();
        let order = all.lane(lane);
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

/// Which way a carried tile goes (an arrow key, the D-pad).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dir {
    Up,
    Down,
    Left,
    Right,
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
        TopBarItem::Stores => {
            Some("A menu that opens the store apps you have: Steam, Heroic, Battle.net … (experimental)")
        }
        _ => None,
    }
}

/// A change to the board this frame.
enum Move {
    Place(TopBarItem, Area, usize),
    Carry(TopBarItem, Dir),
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
        let side = side_by_side(w);
        // Every tile is as wide as a part's column allows, off the bar too.
        let tile_w = (if side { w } else { ui.available_width() } - 2.0 * (AREA_PAD + 1.0)).floor();
        let mut look = Look { tile_w, min_h: 0.0 };
        if side {
            // The three parts equally tall: the middle is as easy to drop onto as the others.
            let rows = BAR.iter().map(|&a| board.area(a).len() + usize::from(a == Area::Left)).max().unwrap_or(1);
            look.min_h = rows as f32 * TILE_H + rows.saturating_sub(1) as f32 * TILE_GAP;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for a in BAR {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        caption(ui, pal, a);
                        area(ui, pal, &board, a, look, &mut carried, &mut moves);
                    });
                }
            });
        } else {
            // Too narrow for three columns (Settings in a small window of its own): one under
            // another, the full width each.
            for a in BAR {
                caption(ui, pal, a);
                area(ui, pal, &board, a, look, &mut carried, &mut moves);
                ui.add_space(6.0);
            }
        }
        ui.add_space(8.0);
        caption(ui, pal, Area::Off);
        look.min_h = 0.0;
        area(ui, pal, &board, Area::Off, look, &mut carried, &mut moves);
        ui.add_space(6.0);
        key_hints(ui, pal);
    });
    let mut next = board.clone();
    for m in moves {
        match m {
            Move::Place(i, a, n) => next.place(i, a, n),
            Move::Carry(i, d) => next.carry(i, d),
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

/// A tile's height, the room between tiles and an area's margin inside its frame.
const TILE_H: f32 = 30.0;
const TILE_GAP: f32 = 6.0;
const AREA_PAD: f32 = 8.0;
const TILE_FONT: egui::FontId = egui::FontId::proportional(13.0);
/// Narrower parts go one under another.
const MIN_COLUMN: f32 = 150.0;

/// How the areas are drawn this time: every tile's width, and the parts' height.
#[derive(Clone, Copy)]
struct Look {
    tile_w: f32,
    min_h: f32,
}

/// Whether the three parts fit side by side in columns `column` wide.
fn side_by_side(column: f32) -> bool {
    column >= MIN_COLUMN
}

/// Where a tile let go at `p` lands among the tiles drawn at `rects`: in a column before the
/// first tile whose middle is below the pointer, in a row (off the bar) before the first one
/// the pointer is before.
fn drop_index(rects: &[Rect], p: egui::Pos2, column: bool) -> usize {
    rects
        .iter()
        .position(
            |r| if column { p.y < r.center().y } else { p.y < r.top() || (p.y <= r.bottom() && p.x < r.center().x) },
        )
        .unwrap_or(rects.len())
}

/// One area: its tiles in a drop zone, in the bar's order. A part of the bar is one column, top
/// to bottom; "Not on the bar" is a row that wraps.
fn area(
    ui: &mut Ui,
    pal: &Pal,
    board: &Board,
    a: Area,
    look: Look,
    carried: &mut Option<TopBarItem>,
    moves: &mut Vec<Move>,
) {
    let column = a != Area::Off;
    let frame = egui::Frame::new()
        .inner_margin(AREA_PAD as i8)
        .corner_radius(6)
        .stroke(Stroke::new(1.0, with_alpha(pal.dim, 90)));
    let items = board.area(a).clone();
    // A drop zone of its own: egui's fills the area with a strong colour that hides the line.
    let mut zone = frame.begin(ui);
    let rects = {
        let ui = &mut zone.content_ui;
        ui.set_min_size(vec2(ui.available_width(), look.min_h.max(TILE_H)));
        let layout = if column {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)
        };
        // One row high to start with, as egui's own wrapping rows: a taller start would centre
        // the tiles in all the height there is.
        ui.allocate_ui_with_layout(vec2(ui.available_width(), TILE_H), layout, |ui| {
            ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
            if a == Area::Left {
                locked_menu_tile(ui, pal, look.tile_w);
            }
            let mut rects = vec![];
            for &item in &items {
                let r = tile(ui, pal, item, *carried == Some(item), look.tile_w);
                keys(ui, &r, item, a, carried, moves);
                rects.push(r.rect);
            }
            if items.is_empty() && a == Area::Off {
                ui.label(egui::RichText::new("Nothing taken off").color(pal.dim));
            }
            rects
        })
        .inner
    };
    let response = zone.allocate_space(ui);
    let carrying = egui::DragAndDrop::has_payload_of_type::<TopBarItem>(ui.ctx());
    if carrying && response.contains_pointer() {
        zone.frame.fill = with_alpha(pal.accent, 18);
        zone.frame.stroke = Stroke::new(1.5, pal.accent);
    }
    zone.paint(ui);
    let dropped = response.dnd_release_payload::<TopBarItem>();
    // Over the dragged tile, which is drawn on the tooltip layer.
    let line_painter =
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Debug, Id::unique("ls_topbar_drop_line")));
    if let Some(p) = ui.ctx().pointer_interact_pos()
        && response.contains_pointer()
        && carrying
    {
        // A line where it would land: between two rows in a column, between two tiles in a row.
        let n = drop_index(&rects, p, column);
        let (next, before) = (rects.get(n), n.checked_sub(1).and_then(|m| rects.get(m)));
        let stroke = Stroke::new(2.0, pal.accent);
        if column {
            let y = match (before, next) {
                (Some(b), Some(r)) => Some((b.bottom() + r.top()) / 2.0),
                (None, Some(r)) => Some(r.top() - TILE_GAP / 2.0),
                (Some(b), None) => Some(b.bottom() + TILE_GAP / 2.0),
                _ => None,
            };
            if let Some(y) = y {
                let x = response.rect.shrink(AREA_PAD + 1.0).x_range();
                line_painter.hline(x, y, stroke);
            }
        } else {
            let line = match (next, before) {
                (Some(r), _) => Some((r.left() - 3.0, r.y_range())),
                (None, Some(r)) => Some((r.right() + 3.0, r.y_range())),
                _ => None,
            };
            if let Some((x, y)) = line {
                line_painter.vline(x, y, stroke);
            }
        }
    }
    if let Some(item) = dropped {
        let p = ui.ctx().pointer_interact_pos().unwrap_or(response.rect.right_bottom());
        moves.push(Move::Place(*item, a, drop_index(&rects, p, column)));
        *carried = None;
    }
}

/// ☰, always first on the left: shown, never moved; its padlock at the right edge.
fn locked_menu_tile(ui: &mut Ui, pal: &Pal, width: f32) {
    let g = ui.painter().layout_no_wrap("Menu".into(), TILE_FONT, pal.dim);
    let (rect, r) = ui.allocate_exact_size(vec2(width, TILE_H), Sense::hover());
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

/// One tile, `width` wide: a grip and its name, cut with "…" when it doesn't fit (the full name
/// shows on hover). `carried`: picked up with the keyboard or a pad. Dragged with the mouse it
/// follows the pointer and leaves a faint copy where it was.
fn tile(ui: &mut Ui, pal: &Pal, item: TopBarItem, carried: bool, width: f32) -> Response {
    let mut job = egui::text::LayoutJob::simple_singleline(item.label().into(), TILE_FONT, pal.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width((width - 30.0).max(10.0));
    let g = ui.painter().layout_job(job);
    let cut = g.elided;
    let (rect, _) = ui.allocate_exact_size(vec2(width, TILE_H), Sense::hover());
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
        // See-through, so the rows under it and the line where it would land show.
        let mut floating = ui.ctx().layer_painter(layer);
        floating.set_opacity(0.6);
        paint(&floating, rect.translate(now - from), false);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 8.0, ui.visuals().selection.stroke, egui::StrokeKind::Outside);
    }
    let tip = match (tile_tip(item), cut) {
        (Some(t), true) => Some(format!("{}. {t}", item.label())),
        (Some(t), false) => Some(t.to_string()),
        (None, true) => Some(item.label().to_string()),
        (None, false) => None,
    };
    match tip {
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
                let dir = match k {
                    Key::ArrowLeft => Dir::Left,
                    Key::ArrowRight => Dir::Right,
                    Key::ArrowUp => Dir::Up,
                    _ => Dir::Down,
                };
                moves.push(Move::Carry(item, dir));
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
            (&["D-pad ↑ ↓"], "move up · down"),
            (&["D-pad ← →"], "to the part beside"),
            (&["A"], "pick up · put down"),
            (&["X"], "take off the bar"),
        ]
    } else {
        [
            (&["↑", "↓"], "move up · down"),
            (&["←", "→"], "to the part beside"),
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
        TopBarItem::Stores => "Stores",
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
        assert!(b.lanes.middle.is_empty());
        assert_eq!(b.off, [I::Stores], "off the bar until it is wanted");
        assert_eq!(Board::of(&tb, true, false).off, [I::Card, I::Stores], "shown, off the bar until switched on");
        assert_eq!(Board::of(&tb, true, true).lanes.left, [I::Name, I::Views, I::Card, I::CoverSize]);
    }

    /// As the parts are drawn, one column each: ↑ ↓ within a part and off the bar past its end,
    /// ← → to the same row of the part beside (☰ is the left part's first row); off the bar ← →
    /// along the row and ↑ back where today's order has it.
    #[test]
    fn tiles_move_with_the_keys() {
        // (Without the Stores tile, which waits off the bar.)
        let today = || Board { off: vec![], ..Board::of(&TopBarChoice::default(), false, false) };
        let mut b = today();
        b.carry(I::Search, Dir::Left);
        assert_eq!(b.lanes.middle, [I::Search], "from the right part into the middle");
        b.carry(I::Search, Dir::Left);
        assert_eq!(b.lanes.left, [I::Search, I::Name, I::Views, I::CoverSize], "row 1 is ☰'s: just under it");
        b.carry(I::Search, Dir::Up);
        assert_eq!(b.lanes.left[0], I::Search, "nothing above but ☰: it stays");
        b.carry(I::Search, Dir::Down);
        assert_eq!(b.lanes.left, [I::Name, I::Search, I::Views, I::CoverSize], "down within the part");
        b.carry(I::Views, Dir::Right);
        assert_eq!(b.lanes.middle, [I::Views], "the same row, or the end of a shorter part");
        b.carry(I::Details, Dir::Right);
        assert_eq!(b.lanes.right.last(), Some(&I::Details), "no part right of the right one");
        b.carry(I::Details, Dir::Down);
        assert_eq!(b.off, [I::Details], "down past the end: off the bar");
        b.carry(I::Sidebar, Dir::Down);
        b.carry(I::Details, Dir::Right);
        assert_eq!(b.off, [I::Sidebar, I::Details], "along the row off the bar");
        b.carry(I::Details, Dir::Down);
        assert_eq!(b.off, [I::Sidebar, I::Details], "nothing below");
        b.carry(I::Details, Dir::Up);
        assert_eq!(b.lanes.right.last(), Some(&I::Details), "up: back where today's order has it");
        for i in [I::Sidebar, I::Search, I::Views] {
            b.home(i);
        }
        assert_eq!(b, today(), "all back in place");
    }

    /// A tile let go over a column lands before the first tile whose middle is below the pointer;
    /// over the row off the bar, before the first one it is left of.
    #[test]
    fn a_drop_lands_where_the_line_shows() {
        let row = |y: f32| Rect::from_min_size(egui::pos2(0.0, y), vec2(150.0, TILE_H));
        let col = [row(0.0), row(36.0), row(72.0)];
        let at = |x: f32, y: f32| drop_index(&col, egui::pos2(x, y), true);
        assert_eq!(at(140.0, 5.0), 0, "the top half of the first: before it");
        assert_eq!(at(140.0, 20.0), 1, "its bottom half: after it, wherever across");
        assert_eq!(at(10.0, 60.0), 2);
        assert_eq!(at(10.0, 200.0), 3, "below them all: at the end");
        let off = [
            Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(150.0, TILE_H)),
            Rect::from_min_size(egui::pos2(156.0, 0.0), vec2(150.0, TILE_H)),
        ];
        assert_eq!(drop_index(&off, egui::pos2(100.0, 10.0), false), 1);
        assert_eq!(drop_index(&off, egui::pos2(160.0, 10.0), false), 1);
        assert_eq!(drop_index(&off, egui::pos2(300.0, 10.0), false), 2);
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
        assert_eq!(b.off, [I::Stores, I::Group], "Stores starts off the bar");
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

    /// The Stores tile waits off the bar; put there it goes after Show, and that is a layout.
    #[test]
    fn the_stores_tile_goes_onto_the_bar() {
        let mut tb = TopBarChoice::default();
        let mut card = false;
        let mut b = Board::of(&tb, false, false);
        assert_eq!(b.off, [I::Stores]);
        b.apply(&mut tb, &mut card, false);
        assert!(tb.is_empty(), "left alone, nothing is written: {tb:?}");
        assert!(standard(&tb) && summary(&tb) == "standard layout");
        b.home(I::Stores);
        b.apply(&mut tb, &mut card, false);
        assert!(tb.customised() && tb.shows(I::Stores));
        assert_eq!(tb.lanes().right[..3], [I::Search, I::Show, I::Stores]);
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
        assert!(side_by_side(180.0));
        assert!(!side_by_side(113.0), "Settings at its own window's smallest");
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
