//! The stores' own apps in desktop mode: the "Stores" menu (☰, the top bar), "Open Battle.net" in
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
    /// The "Stores" menu: every store app on this computer. Empty: says so (the button is on the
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
                    if item(ui, st, l, l.name()) {
                        self.push(Action::OpenStoreApp(Box::new(l.clone())));
                    }
                }
            }
        }
    }
}

/// A menu's item that opens `l`. True: clicked.
fn item(ui: &mut Ui, st: &AppState, l: &Listed, label: String) -> bool {
    let r = ui.button(label);
    if let Some(why) = st.store_trouble(l) {
        return r.on_hover_text(why).clicked();
    }
    match &l.place {
        Some(p) => r.on_hover_text(format!("{p}\nExperimental")).clicked(),
        None => r.on_hover_text("Experimental").clicked(),
    }
}

/// The apps that install games of the source `s`, in its right-click menu. Returns the one to
/// open.
pub(super) fn open_items(ui: &mut Ui, st: &AppState, s: Option<Source>) -> Option<Action> {
    let heroic = matches!(s, Some(Source::Epic | Source::Gog | Source::Amazon)).then_some(Source::Heroic);
    let mut apps = s.into_iter().chain(heroic).flat_map(|s| st.apps_of(s)).peekable();
    if apps.peek().is_some() {
        ui.separator();
    }
    let mut chosen = None;
    for l in apps {
        if item(ui, st, l, format!("Open {}", l.name())) {
            chosen = Some(Action::OpenStoreApp(Box::new(l.clone())));
        }
    }
    chosen
}

/// Whose games a store has, for somebody who looks for a game and doesn't know the store.
pub(super) fn known_for(s: Source) -> &'static str {
    match s {
        Source::BattleNet => "Blizzard's games, such as Diablo and Overwatch",
        Source::Ea => "EA's games, such as The Sims and Battlefield",
        Source::Ubisoft => "Ubisoft's games, such as Assassin's Creed and Far Cry",
        Source::Rockstar => "Rockstar's games, such as Grand Theft Auto and Red Dead Redemption",
        Source::Riot => "Riot's games, such as League of Legends",
        Source::HoYoPlay => "HoYoverse's games, such as Genshin Impact",
        _ => "",
    }
}

/// How wide a row's Open button is.
pub(super) const BUTTON_W: f32 = 84.0;

/// The Open button of a store app: "Show" while it runs. True: clicked.
pub(super) fn open_button(ui: &mut Ui, l: &Listed) -> bool {
    let (text, tip) = if l.open {
        ("Show", format!("{} is open: bring its window up", l.app.name()))
    } else {
        ("Open", format!("Open {} to install or update games there", l.app.name()))
    };
    ui.add(egui::Button::new(text).min_size(vec2(BUTTON_W, 28.0))).on_hover_text(tip).clicked()
}

/// What a store app's row says under its name; `trouble`: why it didn't come up.
pub(super) fn place_line<'a>(l: &'a Listed, trouble: Option<&'a str>) -> &'a str {
    if let Some(why) = trouble {
        return why;
    }
    if l.open {
        return "Open. What you install there appears in Lodestar by itself.";
    }
    l.place.as_deref().unwrap_or_default()
}

/// What the row of a store with several apps says: "2 accounts · 1 open". `failed`: so many
/// didn't come up.
pub(super) fn accounts_line(apps: &[Listed], failed: usize) -> String {
    let mut s = format!("{} accounts", apps.len());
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
pub(super) fn app_row(ui: &mut Ui, l: &Listed, trouble: Option<&str>, right: f32, pal: &Pal) -> bool {
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let button =
        egui::Rect::from_min_size(pos2(rect.right() - right - BUTTON_W, rect.center().y - 14.0), vec2(BUTTON_W, 28.0));
    let clicked = open_button(&mut ui.new_child(egui::UiBuilder::new().max_rect(button)), l);
    let n = super::libraries::games(l.games);
    let count =
        egui::Rect::from_min_max(pos2(button.left() - 110.0, rect.top()), pos2(button.left() - 14.0, rect.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(count).layout(Layout::right_to_left(Align::Center)));
    let shown = child.label(RichText::new(n).size(12.5).color(pal.dim)).rect;
    let p = ui.painter();
    let mut x = rect.left() + 40.0;
    if l.open {
        x += open_dot(p, pos2(x, rect.center().y), pal);
    }
    let room = (shown.left() - 16.0 - x).max(40.0);
    let name = l.which.as_deref().unwrap_or_else(|| l.app.name());
    let name = truncated(p, name, egui::FontId::proportional(14.0), pal.text, room);
    let color = if trouble.is_some() { pal.danger } else { pal.dim };
    let place = truncated(p, place_line(l, trouble), egui::FontId::proportional(11.5), color, room);
    let y = rect.center().y - (name.size().y + 1.0 + place.size().y) / 2.0;
    let below = y + name.size().y + 1.0;
    p.galley(pos2(x, y), name, pal.text);
    p.galley(pos2(x, below), place, color);
    if let Some(why) = trouble {
        row.on_hover_text(why);
    }
    clicked
}

/// The rows show which apps are open: drawn again when that is looked up.
pub(super) fn keep_fresh(ui: &Ui) {
    ui.ctx().request_repaint_after(LOOK_AGAIN);
}
