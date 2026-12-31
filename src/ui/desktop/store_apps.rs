//! The stores' own apps in desktop mode: the "Store apps" menu (☰, the top bar), "Open Battle.net" in
//! a source's right-click menu, and the rows under a store in Settings → Libraries.

use super::{Action, DesktopUi, Pal};
use crate::app::AppState;
use crate::model::Source;
use crate::stores_app::{LOOK_AGAIN, Listed};
use crate::ui::widgets::{Icon, paint_icon, truncated, with_alpha};
use egui::{Align, Layout, RichText, Sense, Ui, pos2, vec2};

/// The hover text of the menus with store apps.
pub(super) const MENU_TIP: &str = "Open a store's own app (experimental)";

impl DesktopUi {
    /// The "Store apps" menu: every store app on this computer. Empty: says so (the button is on the
    /// bar because the player put it there).
    pub(super) fn stores_menu(&mut self, ui: &mut Ui, st: &AppState) {
        ui.set_min_width(190.0);
        match st.store_apps() {
            None => {
                ui.weak("Looking…");
            }
            Some([]) => {
                ui.weak("No store apps found on this PC");
            }
            Some(apps) => {
                for l in apps {
                    if item(ui, st, l, l.name(), of(l.app.store)) {
                        self.push(Action::OpenStoreApp(Box::new(l.clone())));
                    }
                }
            }
        }
    }
}

/// A menu's item that opens `l`. On its right: that it is open or didn't start, else `of` and, of
/// several of one store, how many games it has. True: clicked.
fn item(ui: &mut Ui, st: &AppState, l: &Listed, label: String, of: &str) -> bool {
    let trouble = st.store_trouble(l);
    let games = super::libraries::games(l.games);
    let says = match trouble {
        _ if l.open => "open",
        _ if st.store_opening(l) => "opening…",
        Some(_) => "didn't start",
        None if l.which.is_none() => of,
        None if of.is_empty() => &games,
        None => &format!("{of} · {games}"),
    };
    let r = ui.add(egui::Button::new(label).shortcut_text(says));
    if let Some(why) = trouble {
        return r.on_hover_text(why).clicked();
    }
    match &l.place {
        Some(p) => r.on_hover_text(format!("{p}\nExperimental")).clicked(),
        None => r.on_hover_text("Experimental").clicked(),
    }
}

/// Whose games a store has, in a word, where its name doesn't tell.
fn of(s: Source) -> &'static str {
    match s {
        Source::BattleNet => "Blizzard",
        Source::HoYoPlay => "HoYoverse",
        _ => "",
    }
}

/// The apps that install games of the source `s`, in its right-click menu. Returns the one to
/// open.
pub(super) fn open_items(ui: &mut Ui, st: &AppState, s: Option<Source>) -> Option<Action> {
    let heroic = matches!(s, Some(Source::Epic | Source::Gog | Source::Amazon)).then_some(Source::Heroic);
    let mut chosen = None;
    let mut any = false;
    for l in s.into_iter().chain(heroic).flat_map(|s| st.apps_of(s)) {
        any = true;
        if item(ui, st, l, format!("Open {}", l.name()), "") {
            chosen = Some(Action::OpenStoreApp(Box::new(l.clone())));
        }
    }
    if any {
        ui.separator();
    }
    chosen
}

/// How wide a row's Open button is.
pub(super) const BUTTON_W: f32 = 84.0;

/// The Open button of a store app: "Show" while it runs. True: clicked.
pub(super) fn open_button(ui: &mut Ui, at: egui::Rect, st: &AppState, l: &Listed) -> bool {
    let (text, tip) = if st.store_opening(l) {
        ("Opening…", "A first start can take a few minutes".to_string())
    } else if l.open {
        ("Show", format!("{} is open: bring its window up", l.app.name()))
    } else {
        ("Open", format!("Open {} to install or update games there", l.app.name()))
    };
    // (`put` centres the word on the button.)
    ui.new_child(egui::UiBuilder::new().max_rect(at)).put(at, egui::Button::new(text)).on_hover_text(tip).clicked()
}

/// The Open button of a store that is here more than once: a menu of its apps. Some: the place of
/// the one to open.
pub(super) fn open_one_of(ui: &mut Ui, at: egui::Rect, st: &AppState, apps: &[Listed]) -> Option<usize> {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
    let r = child.put(at, egui::Button::new("Open")).on_hover_text("Choose which one to open");
    let mut chosen = None;
    egui::Popup::menu(&r).show(|ui| {
        for (i, l) in apps.iter().enumerate() {
            if item(ui, st, l, l.name(), "") {
                chosen = Some(i);
            }
        }
    });
    chosen
}

/// Under a store app's row: why it didn't come up, and what to do. `left`: where the names begin.
pub(super) fn why_line(ui: &mut Ui, why: &str, left: i8, pal: &Pal) {
    egui::Frame::new().inner_margin(egui::Margin { left, right: 14, top: 0, bottom: 8 }).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(why).size(12.0).color(pal.danger)).wrap());
    });
}

/// What a store app's row says under its name; `on`: Lodestar lists its games.
pub(super) fn place_line(l: &Listed, on: bool) -> &str {
    if l.open && on {
        return "Open. What you install there appears in Lodestar by itself.";
    }
    l.place.as_deref().unwrap_or_default()
}

/// What the row of a store with several apps says: "Installed 2 times · 1 open". `failed`: so many
/// didn't come up.
pub(super) fn several_line(apps: &[Listed], failed: usize) -> String {
    let mut s = format!("Installed {} times", apps.len());
    for (n, what) in [(apps.iter().filter(|l| l.open).count(), "open"), (failed, "didn't start")] {
        if n > 0 {
            s += &format!(" · {n} {what}");
        }
    }
    s
}

/// The folded line of the store apps that aren't on this computer: "Others", which ones, an
/// arrow. True: clicked.
pub(super) fn others_row(ui: &mut Ui, names: &str, open: bool, pal: &Pal) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, format!("Others: {names}")));
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_expanded(open));
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect.shrink2(vec2(3.0, 1.0)), 6.0, with_alpha(pal.text, 8));
    }
    let left = rect.left() + 14.0;
    let arrow = egui::Rect::from_center_size(pos2(left + 7.0, rect.center().y), vec2(13.0, 13.0));
    paint_icon(p, arrow, if open { Icon::ChevronDown } else { Icon::ChevronRight }, pal.dim);
    let title = p.layout_no_wrap("Others".into(), egui::FontId::proportional(14.0), pal.text);
    let x = left + 26.0;
    let after = x + title.size().x + 12.0;
    let which = truncated(p, names, egui::FontId::proportional(11.5), pal.dim, (rect.right() - 14.0 - after).max(40.0));
    p.galley(pos2(x, rect.center().y - title.size().y / 2.0), title, pal.text);
    p.galley(pos2(after, rect.center().y - which.size().y / 2.0), which, pal.dim);
    r.clicked()
}

/// The dot before the name of a store app that runs; returns the room it took.
pub(super) fn open_dot(p: &egui::Painter, at: egui::Pos2, pal: &Pal) -> f32 {
    p.circle_filled(at + vec2(4.0, 0.0), 4.0, pal.accent);
    17.0
}

/// One of several apps of a store, under the store's row. True: open it.
pub(super) fn app_row(ui: &mut Ui, st: &AppState, l: &Listed, right: f32, pal: &Pal) -> bool {
    let trouble = st.store_trouble(l);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let button =
        egui::Rect::from_min_size(pos2(rect.right() - right - BUTTON_W, rect.center().y - 14.0), vec2(BUTTON_W, 28.0));
    let clicked = open_button(ui, button, st, l);
    let n = super::libraries::games(l.games);
    let count =
        egui::Rect::from_min_max(pos2(button.left() - 110.0, rect.top()), pos2(button.left() - 14.0, rect.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(count).layout(Layout::right_to_left(Align::Center)));
    let shown = child.label(RichText::new(n).size(12.5).color(pal.dim)).rect;
    let p = ui.painter();
    // Under the store's own name.
    let mut x = rect.left() + 62.0;
    if l.open {
        x += open_dot(p, pos2(x, rect.center().y), pal);
    }
    let room = (shown.left() - 16.0 - x).max(40.0);
    let name = truncated(p, &l.name(), egui::FontId::proportional(14.0), pal.text, room);
    let place = place_line(l, st.config.source_enabled(l.app.store));
    let place = truncated(p, place, egui::FontId::proportional(11.5), pal.dim, room);
    let y = rect.center().y - (name.size().y + 1.0 + place.size().y) / 2.0;
    let below = y + name.size().y + 1.0;
    p.galley(pos2(x, y), name, pal.text);
    p.galley(pos2(x, below), place, pal.dim);
    if let Some(why) = trouble {
        why_line(ui, why, 62, pal);
    }
    clicked
}

/// The rows show which apps are open: drawn again when that is looked up.
pub(super) fn keep_fresh(ui: &Ui) {
    ui.ctx().request_repaint_after(LOOK_AGAIN);
}
