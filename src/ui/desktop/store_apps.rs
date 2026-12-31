//! The stores' own apps in desktop mode: the "Store apps" menu (☰, the top bar), "Open Battle.net" in
//! a source's right-click menu, and the rows under a store in Settings → Libraries.

use super::{Action, DesktopUi, Pal};
use crate::app::AppState;
use crate::model::Source;
use crate::stores_app::set_up::{AGAIN, PROTON_IS, firm, page_of};
use crate::stores_app::{LOOK_AGAIN, Listed};
use crate::ui::widgets::{Icon, icon_button, paint_icon, truncated, with_alpha};
use egui::{Align, Layout, RichText, Sense, Ui, pos2, vec2};
use std::path::Path;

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
        ui.separator();
        if ui.button("Set up a store app…").on_hover_text("Battle.net, EA app, Ubisoft Connect, Rockstar").clicked() {
            self.push(Action::SetUpStores);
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
        if item(ui, st, l, format!("Open {}", l.said()), "") {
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
        ("Show", format!("{} is open: bring its window up", l.app.said_first()))
    } else {
        ("Open", format!("Open {} to install or update games there", l.app.said()))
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
pub(super) fn place_line(st: &AppState, l: &Listed, on: bool) -> String {
    if let Some(next) = st.next_after_set_up(l) {
        return next;
    }
    if l.open && on {
        return "Open. What you install there appears in Lodestar by itself.".into();
    }
    l.place.clone().unwrap_or_default()
}

/// How wide a row's ••• is.
const MORE_W: f32 = 26.0;

/// What was clicked in a store app's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Click {
    /// Open the one at this place in the row's list.
    Open(usize),
    SetUp,
    Folder,
    Proton,
    Again,
}

/// The buttons of a store's row, from `right` leftwards: •••, "Set up…", Open. `here`: its apps to
/// open from this row; `one`: the app that ••• is about. Returns what was clicked, and where the
/// buttons begin.
pub(super) fn buttons(
    ui: &mut Ui,
    right: egui::Pos2,
    st: &AppState,
    here: &[Listed],
    one: Option<&Listed>,
    set_up: Option<&str>,
) -> (Option<Click>, f32) {
    let mut out = None;
    let at = |x: f32, w: f32, h: f32| egui::Rect::from_min_size(pos2(x - w, right.y - h / 2.0), vec2(w, h));
    let mut x = right.x;
    if let Some(l) = one {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at(x, MORE_W, MORE_W)));
        out = more_menu(&mut child, l);
    }
    // (Its place stays free without one, so the buttons of all rows stand in line.)
    x -= MORE_W + 8.0;
    if let Some(tip) = set_up {
        let r = at(x, BUTTON_W, 28.0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        if child.put(r, egui::Button::new("Set up…")).on_hover_text(tip).clicked() {
            out = Some(Click::SetUp);
        }
        x -= BUTTON_W + 8.0;
    }
    if !here.is_empty() {
        let r = at(x, BUTTON_W, 28.0);
        let open = match here {
            [one] => open_button(ui, r, st, one).then_some(0),
            several => open_one_of(ui, r, st, several),
        };
        out = open.map(Click::Open).or(out);
        x -= BUTTON_W + 8.0;
    }
    (out, x - 6.0)
}

/// ••• of one store app. What only suits one that Lodestar set up isn't offered for another
/// launcher's.
fn more_menu(ui: &mut Ui, l: &Listed) -> Option<Click> {
    let more = icon_button(ui, Icon::More, false, MORE_W, &format!("More for {}", l.said()));
    let mut out = None;
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(170.0);
        if l.ours {
            if ui.button("Choose Proton…").on_hover_text(PROTON_IS).clicked() {
                out = Some(Click::Proton);
            }
            if ui.button("Set up again…").on_hover_text(AGAIN).clicked() {
                out = Some(Click::Again);
            }
        }
        if ui.button("Open its folder").clicked() {
            out = Some(Click::Folder);
        }
    });
    out
}

/// Do it. `apps`: those the row was drawn with; `one`: the app its ••• is about.
pub(super) fn act(st: &mut AppState, store: Source, click: Click, here: &[Listed], one: Option<&Listed>) {
    match (click, one) {
        (Click::Open(i), _) => {
            if let Some(l) = here.get(i) {
                st.open_store_app(l);
            }
        }
        (Click::SetUp, _) => st.ask_set_up(store),
        (Click::Folder, Some(l)) => {
            if let Some(p) = l.folder().map(Path::to_path_buf) {
                st.open_path(&p);
            }
        }
        (Click::Proton, Some(l)) => st.ask_store_proton(l),
        (Click::Again, Some(l)) => st.ask_set_up_again(l),
        (_, None) => {}
    }
}

/// Under a store's row while its app is set up: how far it is, and Cancel; or why that came to
/// nothing, and what can be done about it.
pub(super) fn set_up_block(ui: &mut Ui, st: &mut AppState, store: Source, pal: &Pal) {
    let (progress, failed) = (st.set_up_progress(store), st.set_up_failed(store).cloned());
    if progress.is_none() && failed.is_none() {
        return;
    }
    let margin = egui::Margin { left: 40, right: 14, top: 0, bottom: 10 };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        if let Some(p) = progress {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 110.0).clamp(120.0, 460.0);
                ui.allocate_ui(vec2(w, 30.0), |ui| {
                    ui.set_width(w);
                    super::progress_ui::show(ui, &p, w, pal);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let tip = "Stop, and remove what was made";
                    if ui.add(egui::Button::new("Cancel").min_size(vec2(BUTTON_W, 28.0))).on_hover_text(tip).clicked() {
                        st.cancel_set_up(store);
                    }
                });
            });
        } else if let Some(f) = failed {
            let color = super::emulation_ui::tone(super::emulation_ui::ChipTone::Warn, pal);
            ui.add(egui::Label::new(RichText::new(&f.why).size(12.5).color(color)).wrap());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.button("Try again").clicked() {
                    st.try_set_up_again(store);
                }
                if f.page && ui.button(format!("{}'s page", firm(store))).on_hover_text(page_of(store)).clicked() {
                    st.open_url(page_of(store));
                }
                if let Some(left) = &f.left {
                    if f.removable && ui.button("Remove what is left").clicked() {
                        st.remove_left(store);
                    } else if !f.removable && ui.button("Open its folder").clicked() {
                        st.open_path(left);
                    }
                }
            });
        }
    });
}

/// "Another one: from Lutris", "2 others": those beside Lodestar's own.
pub(super) fn others_line(own: &str, others: &[Listed]) -> String {
    match others {
        [one] => format!("{own} · Another one: {}", one.which.as_deref().unwrap_or("not Lodestar's")),
        _ => format!("{own} · {} others", others.len()),
    }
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

/// One of several apps of a store, under the store's row. What was clicked in it.
pub(super) fn app_row(ui: &mut Ui, st: &AppState, l: &Listed, right: f32, pal: &Pal) -> Option<Click> {
    let trouble = st.store_trouble(l);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let at = pos2(rect.right() - right, rect.center().y);
    let (clicked, left) = buttons(ui, at, st, std::slice::from_ref(l), Some(l), None);
    let n = super::libraries::games(l.games);
    let count = egui::Rect::from_min_max(pos2(left - 96.0, rect.top()), pos2(left, rect.bottom()));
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
    let place = place_line(st, l, st.config.source_enabled(l.app.store));
    let place = truncated(p, &place, egui::FontId::proportional(11.5), pal.dim, room);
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
