//! Thin top bar: app menu, view switcher, cover size, filters, sort, search, panel toggles.

use super::targets::Target;
use super::{Action, DesktopUi, settings::Tab};
use crate::app::{AppState, Mode};
use crate::config::{DesktopConfig, DesktopView, GroupBy, QuickPreset, SortBy, TopBarChoice, TopBarItem};
use crate::ui::widgets::{Icon, icon_button, paint_icon, readable_on};
use egui::{Align, Color32, Layout, Response, RichText, Sense, Ui, vec2};

mod arranged;

/// The bar's height, and the size of the items on it.
pub(super) const BAR_H: f32 = 28.0;

/// The search box's width for the room left in the bar: up to 280 px, and None (a search button
/// that opens the box below it) when less than 90 px is left, so the box never spills over the
/// view buttons on the left.
fn search_width(room: f32) -> Option<f32> {
    (room >= 90.0).then(|| room.min(280.0))
}

/// The least room `search_box` draws a box in, rather than a button.
const SEARCH_ROOM_MIN: f32 = 102.0;

/// From this width on, the search box says what it searches and its key.
const SEARCH_FULL_HINT: f32 = 200.0;

/// The gap before the gamer card's level.
const CHIP_GAP: f32 = 10.0;

/// How the gamer card's level shows: the icon with "Level 12", or with the number only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChipForm {
    Full,
    Short,
}

impl ChipForm {
    /// The widest form (`full` and `short` wide) for `room`; None: neither fits.
    fn for_room(room: f32, full: f32, short: f32) -> Option<ChipForm> {
        if room >= full { Some(ChipForm::Full) } else { (room >= short).then_some(ChipForm::Short) }
    }
}

/// The search box's text field (one id for the bar and its popup).
fn search_id() -> egui::Id {
    egui::Id::unique("ls_search")
}

/// The views in the bar's order, with their icons and names.
const VIEWS: [(DesktopView, Icon, &str); 3] = [
    (DesktopView::Details, Icon::Details, "Details"),
    (DesktopView::Grid, Icon::Grid, "Grid"),
    (DesktopView::List, Icon::List, "List"),
];

impl DesktopUi {
    pub(super) fn top_bar(&mut self, ui: &mut Ui, st: &mut AppState) {
        let f = self.sizes.topbar;
        ui.set_height(f.height);
        // The whole bar, its margins too: a right-click anywhere on it, on a control as well,
        // offers "Customise top bar…".
        let bar = ui.max_rect().expand2(f.margin.left_top());
        // Hover only: it takes no click or keyboard focus from anything.
        let bg = ui.interact(bar, egui::Id::unique("ls_topbar_bg"), Sense::hover());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let fit = BarFit::for_width(ui.available_width());
            let tb = st.config.desktop.topbar.clone();
            let menu = self.app_menu(ui, st);
            self.targets.record(Target::Feature("menu"), menu.rect);
            ui.add_space(4.0);
            if tb.customised() {
                self.bar_arranged(ui, st, &tb);
            } else {
                self.bar_today(ui, st, &tb, fit);
            }
        });
        self.top_bar_menu(ui, st, &bg);
    }

    /// Everything after ☰ in today's order, without what was taken off the bar.
    fn bar_today(&mut self, ui: &mut Ui, st: &mut AppState, tb: &TopBarChoice, fit: BarFit) {
        if fit.wordmark && tb.shows(TopBarItem::Name) {
            let name = self.wordmark(ui);
            self.targets.record(Target::Feature("name"), name.rect);
            ui.add_space(10.0);
        }
        // The view this frame started with.
        let view = st.config.desktop.view;
        if tb.shows(TopBarItem::Views) {
            let buttons = self.view_buttons(ui, &mut st.config.desktop, fit);
            let views = buttons.iter().fold(buttons[0].rect, |all, b| all.union(b.rect));
            self.targets.record(Target::Feature("views"), views);
            for (b, action) in buttons.iter().zip(["view:details", "view:grid", "view:list"]) {
                self.targets.record(Target::Action(action), b.rect);
            }
        }
        // Before the slider, so it stays where it is in every view.
        let card_chip = crate::ui::gamer_card::in_top_bar(st) && tb.shows(TopBarItem::Card);
        let mut card_off = card_chip;
        let room = ui.available_width() - CHIP_GAP - self.room_after_views(ui, &st.config.desktop, fit);
        if card_chip && let Some(chip) = self.card_chip(ui, st, room, false) {
            self.targets.record(Target::Feature("gamer_card"), chip.rect);
            card_off = false;
        }
        if view == DesktopView::Grid && fit.slider && tb.shows(TopBarItem::CoverSize) {
            ui.add_space(10.0);
            let zoom = self.cover_size(ui, &mut st.config.desktop);
            self.targets.record(Target::Feature("zoom"), zoom.rect);
        }

        // ---- right side, from the right edge
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let d = &mut st.config.desktop;
            if view != DesktopView::Details && tb.shows(TopBarItem::Details) {
                let panel = self.details_panel_button(ui, d);
                self.targets.record(Target::Feature("panel_toggle"), panel.rect);
            }
            if tb.shows(TopBarItem::Sidebar) {
                let sidebar = self.sidebar_button(ui, d);
                self.targets.record(Target::Feature("explorer_toggle"), sidebar.rect);
            }
            ui.add_space(4.0);
            if tb.shows(TopBarItem::Reverse) {
                let reverse = self.reverse_button(ui, d);
                self.targets.record(Target::Feature("reverse"), reverse.rect);
            }
            if tb.shows(TopBarItem::Sort) {
                let sort = self.sort_combo(ui, d, fit);
                self.targets.record(Target::Feature("sort"), sort.rect);
            }
            // Group by (every view; shown anyway while grouping).
            let group_w = (tb.shows(TopBarItem::Group) && (fit.group || d.group_by != GroupBy::None))
                .then(|| group_combo_width(fit));
            let preset_w = if tb.shows(TopBarItem::Show) { self.preset_combo_width(d, fit) } else { None };
            let mut more = More::taken_off(tb, view);
            // Taken off the bar: back while a search is on or being typed (Ctrl+F).
            let search = tb.shows(TopBarItem::Search) || self.search_in_use(ui);
            let dice = tb.shows(TopBarItem::Random);
            let buttons = usize::from(dice) + usize::from(more.any() && tb.more);
            let fits = extras_fit(ui.available_width(), group_w, preset_w, buttons);
            if fits {
                if group_w.is_some() {
                    let group = self.group_by_combo(ui, d, fit);
                    self.targets.record(Target::Feature("group"), group.rect);
                }
                if dice {
                    let random = self.random_button(ui);
                    self.targets.record(Target::Feature("random"), random.rect);
                }
                ui.add_space(4.0);
                if tb.shows(TopBarItem::Show)
                    && let Some(show) = self.quick_presets(ui, d, fit)
                {
                    self.targets.record(Target::Feature("show"), show.rect);
                }
            } else {
                // A bar too short for them (a small window at a large UI scale): in a menu
                // rather than over the view buttons.
                more.too_short();
            }
            // No room for the level: with what else is in the menu (☰ always has the card).
            more.card = card_off && more.any();
            // The chips by the search, while they leave it room for its box (More counted
            // as shown); else the More button, lit, says a filter is on.
            let chips = chip_list(&st.config.desktop, tb);
            let chips_w = chips_width(ui, &chips);
            let search_need = if search { SEARCH_ROOM_MIN } else { 0.0 };
            let chips_fit = chips_w == 0.0 || ui.available_width() - (BAR_H + 10.0) - chips_w >= search_need;
            // Switched off, it still comes back on a bar too short for what it holds.
            if more.any() && (tb.more || !fits || !chips_fit) {
                let more = self.more_menu(ui, &mut st.config.desktop, more);
                self.targets.record(Target::Feature("more"), more.rect);
            }
            ui.add_space(4.0);
            if chips_fit {
                // Right to left: drawn before the search, they show after it.
                self.search_chips(ui, st, &chips);
            }
            // Taken off the bar: back while a search is on or being typed (Ctrl+F).
            if search {
                let search = self.search_box(ui, ui.available_width());
                self.targets.record(Target::Feature("search"), search.rect);
            }
        });
    }

    /// The bar's right-click menu: "Customise top bar…" (Settings → Appearance → Top bar), then,
    /// with the More button switched off, the controls taken off the bar, each with its choices.
    fn top_bar_menu(&mut self, ui: &mut Ui, st: &mut AppState, bg: &Response) {
        let right = ui.input(|i| i.pointer.secondary_clicked()) && ui.rect_contains_pointer(bg.rect);
        let open = right.then_some(egui::SetOpenCommand::Bool(true));
        egui::Popup::menu(bg).at_pointer_fixed().open_memory(open).show(|ui| {
            ui.set_min_width(200.0);
            if ui.button("Customise top bar…").clicked() {
                self.push(Action::TopBarSettings);
            }
            // With the More button switched off, what it would hold.
            if !st.config.desktop.topbar.more {
                self.taken_off_items(ui, st);
            }
        });
    }

    /// The controls taken off the bar, each with its choices, and "Show the More button again"
    /// while it is switched off: in the bar's right-click menu and ☰ → Top bar, so a keyboard or
    /// pad user without the More button is never stuck.
    fn taken_off_items(&mut self, ui: &mut Ui, st: &mut AppState) {
        let d = &mut st.config.desktop;
        let more = More::taken_off(&d.topbar, d.view);
        if more.any() {
            ui.separator();
            self.more_contents(ui, d, more);
        }
        if !d.topbar.more {
            ui.separator();
            if ui.button("Show the More button again").clicked() {
                d.topbar.more = true;
                self.mark_config_dirty();
            }
        }
    }

    /// A search is on, asked for (Ctrl+F) or being typed: the search box shows even when taken
    /// off the bar.
    fn search_in_use(&self, ui: &Ui) -> bool {
        !self.filter.search.is_empty() || self.focus_search || ui.memory(|m| m.has_focus(search_id()))
    }

    /// The ☰ app menu (Insert opens it with its Add game submenu).
    fn app_menu(&mut self, ui: &mut Ui, st: &mut AppState) -> Response {
        let menu_resp = icon_button(ui, Icon::Menu, false, BAR_H, "Menu");
        if self.debug_menu.as_deref() == Some("appmenu") {
            self.debug_menu = None;
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&menu_resp));
        }
        if std::mem::take(&mut self.pad.open_app_menu) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&menu_resp));
        }
        if std::mem::take(&mut self.open_add_menu) {
            // Insert: the app menu with its Add game submenu open.
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&menu_resp));
            self.add_submenu_open = true;
        }
        egui::Popup::menu(&menu_resp).show(|ui| {
            ui.set_min_width(230.0);
            let add = ui.menu_button("Add game", |ui| self.add_game_menu(ui, st));
            if std::mem::take(&mut self.add_submenu_open) {
                use egui::containers::menu::{MenuState, SubMenu};
                let sub = SubMenu::id_from_widget_id(add.response.id);
                MenuState::from_ui(ui, |s, _| s.open_item = Some(sub));
                ui.ctx().request_repaint();
            }
            let scan_label = if st.scan.running { "Scanning…" } else { "Rescan library" };
            if ui.add_enabled(!st.scan.running, egui::Button::new(scan_label)).clicked() {
                st.rescan();
            }
            if ui.button("Download artwork…").clicked() {
                let scope = if self.multi.len() > 1 {
                    super::artwork::BulkScope::Selection
                } else {
                    super::artwork::BulkScope::View
                };
                self.push(Action::BulkArt(scope));
            }
            if ui.button("Add videos…").on_hover_text("Give games their own clips or trailers").clicked() {
                self.push(Action::AddVideos(vec![]));
            }
            if ui.button("Add music…").on_hover_text("Songs for controller mode's background music").clicked() {
                self.push(Action::AddMusic);
            }
            if ui.button("Add-ons…").on_hover_text("Extra libraries, metadata sources and more").clicked() {
                self.push(Action::Addons(super::addons::Section::All));
            }
            if ui.button("Theme creator…").on_hover_text("Make your own controller-mode theme").clicked() {
                self.push(Action::ThemeCreator(None));
            }
            if ui.button("Statistics").on_hover_text("Play time, completion, sources and more").clicked() {
                self.push(Action::Statistics);
            }
            // Once switched on (Settings → Save backups), as in controller mode.
            if st.config.save_backups.enabled
                && ui
                    .button("Save backups")
                    .on_hover_text("Every game's backups: see what each holds, restore")
                    .clicked()
            {
                self.push(Action::BackupsPage);
            }
            if crate::ui::gamer_card::shown(&st.config.gamer_card, &st.config.achievements)
                && ui
                    .button("Gamer card")
                    .on_hover_text("Your level and tiers from the achievements you earned")
                    .clicked()
            {
                self.push(Action::GamerCard);
            }
            if st.store_apps().is_some_and(|a| !a.is_empty()) {
                ui.menu_button("Stores", |ui| self.stores_menu(ui, st))
                    .response
                    .on_hover_text(super::store_apps::MENU_TIP);
            }
            ui.separator();
            ui.menu_button("Top bar", |ui| {
                ui.set_min_width(200.0);
                self.taken_off_items(ui, st);
                if More::taken_off(&st.config.desktop.topbar, st.config.desktop.view).any()
                    || !st.config.desktop.topbar.more
                {
                    ui.separator();
                }
                if ui.button("Customise top bar…").clicked() {
                    self.push(Action::TopBarSettings);
                }
            });
            for pc in st.pcs_with_games() {
                if ui.button(format!("Games on {}…", pc.name)).clicked() {
                    self.push(Action::GamesOn(pc.id));
                }
            }
            if ui.button("Settings…").clicked() {
                self.push(Action::Settings(Tab::General));
            }
            let switch = egui::Button::new("Switch to controller mode").shortcut_text(crate::input::MODE_KEY.name());
            if ui.add(switch).clicked() {
                st.switch_mode(Mode::Controller);
            }
            ui.separator();
            if ui.button("Changelog…").clicked() {
                self.push(Action::WhatsNew);
            }
            if ui.button("Check for updates…").on_hover_text("Ask GitHub now whether a newer Lodestar is out").clicked()
            {
                st.check_updates_from_menu();
            }
            if ui.button("About Lodestar…").clicked() {
                self.push(Action::About);
            }
            if ui.add(egui::Button::new("Quit").shortcut_text("Ctrl+Q")).clicked() {
                st.quit();
            }
        });
        menu_resp
    }

    /// The LODESTAR wordmark.
    fn wordmark(&self, ui: &mut Ui) -> Response {
        ui.label(
            RichText::new("LODESTAR")
                .family(self.fonts.title.clone())
                .size(13.0)
                .strong()
                .color(self.pal.text)
                .extra_letter_spacing(1.5),
        )
    }

    /// App menu → Add game ▸.
    fn add_game_menu(&mut self, ui: &mut Ui, st: &AppState) {
        ui.set_min_width(190.0);
        if ui.button("Manually…").on_hover_text("Fill in the details yourself").clicked() {
            self.push(Action::AddManual);
        }
        if ui
            .button("Pick a program…")
            .on_hover_text("A Linux program, script, AppImage, Windows .exe or .desktop file")
            .clicked()
        {
            self.push(Action::AddProgram);
        }
        if ui
            .button("Scan for games…")
            .on_hover_text("Find games in a folder or installed ones that aren't in the library")
            .clicked()
        {
            self.push(Action::AddScan);
        }
        if ui
            .button("Emulated games…")
            .on_hover_text("Console games from a ROM folder, started with an emulator")
            .clicked()
        {
            self.push(Action::AddRoms);
        }
        if ui
            .button("Cloud game…")
            .on_hover_text("A game you stream from GeForce NOW, Xbox Cloud Gaming, Amazon Luna, Boosteroid …")
            .clicked()
        {
            self.push(Action::AddCloud);
        }
        if st.store_apps().is_some_and(|a| !a.is_empty()) {
            ui.menu_button("From a store", |ui| self.stores_menu(ui, st)).response.on_hover_text(
                "Open the store's own app and install the game there: it appears in Lodestar by itself (experimental)",
            );
        }
    }

    /// Details / Grid / List, in the order of `VIEWS`.
    fn view_buttons(&mut self, ui: &mut Ui, d: &mut DesktopConfig, fit: BarFit) -> [Response; 3] {
        let cur = d.view;
        VIEWS.map(|(v, icon, label)| {
            let r = seg_button(ui, icon, label, fit.view_labels, cur == v, &self.pal);
            if r.clicked() && cur != v {
                self.set_view(d, v);
            }
            r
        })
    }

    /// The gamer card's level (Settings → Achievements): opens the card, or closes it again. It
    /// only shows what is worked out already: "Level 12" when `room` (what is left for it on the
    /// bar) has room for it, else the number only, else nothing (None). `short_only`: the number
    /// only, whatever the room.
    fn card_chip(&mut self, ui: &mut Ui, st: &mut AppState, room: f32, short_only: bool) -> Option<Response> {
        use crate::ui::gamer_card::{self as gc, paint};
        const MARK: f32 = 18.0;
        let level = gc::card(st).map(|c| c.level);
        let pal = self.pal;
        let text = |t: String| ui.painter().layout_no_wrap(t, egui::FontId::proportional(13.0), pal.text);
        // Not opened yet: no level to show, the chip is the way to it.
        let full = text(level.map_or_else(|| "Gamer card".to_string(), |l| format!("Level {}", l.level)));
        let short = level.map(|l| text(l.level.to_string()));
        let width = |text_w: f32| 8.0 + MARK + 6.0 + text_w + 10.0;
        let short_w = short.as_ref().map_or(8.0 + MARK + 8.0, |g| width(g.size().x));
        let full_w = if short_only { f32::INFINITY } else { width(full.size().x) };
        let (w, label) = match ChipForm::for_room(room, full_w, short_w)? {
            ChipForm::Full => (width(full.size().x), Some(full)),
            ChipForm::Short => (short_w, short),
        };
        ui.add_space(CHIP_GAP);
        let (rect, r) = ui.allocate_exact_size(vec2(w, BAR_H), Sense::click());
        let open = self.card.is_some();
        if ui.is_rect_visible(rect) {
            let icons = gc::icons::resolve_chip(st);
            let p = ui.painter();
            let (bg, fg) = match (open, r.hovered()) {
                (true, _) => (pal.sel_bg, pal.text),
                (_, true) => (pal.hover, pal.text),
                _ => (Color32::TRANSPARENT, pal.dim),
            };
            p.rect_filled(rect, 5.0, bg);
            let mark = egui::pos2(rect.left() + 8.0 + MARK / 2.0, rect.center().y);
            paint::level_mark(p, &icons, mark, MARK, level.map_or(1, |l| l.level));
            if let Some(g) = label {
                let at = egui::pos2(mark.x + MARK / 2.0 + 6.0, rect.center().y - g.size().y / 2.0);
                p.galley_with_override_text_color(at, g, fg);
            }
            if let Some(l) = level {
                // The way to the next level, a thin line along the bottom.
                let line = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 8.0, rect.bottom() - 3.0),
                    egui::pos2(rect.right() - 8.0, rect.bottom() - 1.0),
                );
                let mut done = line;
                done.set_width(line.width() * l.fraction().clamp(0.0, 1.0));
                p.rect_filled(line, 1.0, pal.border);
                p.rect_filled(done, 1.0, paint::level_colour(l.level));
            }
        }
        if r.clicked() {
            if open {
                self.card = None;
            } else {
                self.push(Action::GamerCard);
            }
        }
        let name = level.map_or_else(|| "Gamer card".to_string(), |l| format!("Gamer card, level {}", l.level));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &name));
        Some(r.on_hover_ui(|ui| match gc::model(st) {
            Some(m) => {
                ui.label(RichText::new(&m.name).strong());
                ui.label(&m.level_line);
                ui.label(&m.to_next);
            }
            None => {
                ui.label("Open your gamer card to see your level");
            }
        }))
    }

    /// What the controls after the view buttons take, with a search box still worth typing in:
    /// the slider's room counts in every view, so the level chip is the same in all of them, and
    /// at every width, so the chip doesn't go again when the window grows to where the slider is.
    fn room_after_views(&self, ui: &Ui, d: &DesktopConfig, fit: BarFit) -> f32 {
        let tb = &d.topbar;
        let item = |w: f32| w + 6.0;
        let button = |i| if tb.shows(i) { item(BAR_H) } else { 0.0 };
        // The three 4 px gaps, and the search box with its 12 px of air.
        let mut w = 3.0 * 4.0 + item(SEARCH_FULL_HINT + 12.0);
        w += button(TopBarItem::Details) + button(TopBarItem::Sidebar) + button(TopBarItem::Reverse);
        w += button(TopBarItem::Random);
        if tb.shows(TopBarItem::CoverSize) {
            w += 10.0 + item(ui.spacing().slider_width);
        }
        if tb.shows(TopBarItem::Sort) {
            w += item(if fit.sort_prefix { 170.0 } else { 125.0 });
        }
        if tb.shows(TopBarItem::Group) && (fit.group || d.group_by != GroupBy::None) {
            w += item(group_combo_width(fit));
        }
        if tb.shows(TopBarItem::Show) {
            w += if fit.preset_chips { 470.0 } else { self.preset_combo_width(d, fit).map_or(0.0, item) };
        }
        if More::taken_off(tb, d.view).any() {
            w += item(BAR_H);
        }
        w
    }

    /// The cover size slider (the grid).
    fn cover_size(&mut self, ui: &mut Ui, d: &mut DesktopConfig) -> Response {
        let mut w = d.cover_width;
        let r = ui
            .add(egui::Slider::new(&mut w, 100.0..=320.0).show_value(false).trailing_fill(true))
            .on_hover_text("Cover size (Ctrl + mouse wheel over the covers)");
        if r.changed() {
            d.cover_width = w;
            self.scroll_to_sel = true;
            self.mark_config_dirty();
        }
        r
    }

    fn details_panel_button(&mut self, ui: &mut Ui, d: &mut DesktopConfig) -> Response {
        let r = icon_button(ui, Icon::Panel, d.show_details_panel, BAR_H, "Show or hide the details panel");
        if r.clicked() {
            d.show_details_panel = !d.show_details_panel;
            self.mark_config_dirty();
        }
        r
    }

    fn sidebar_button(&mut self, ui: &mut Ui, d: &mut DesktopConfig) -> Response {
        let r = icon_button(ui, Icon::Sidebar, d.show_sidebar, BAR_H, "Show or hide the sidebar");
        if r.clicked() {
            d.show_sidebar = !d.show_sidebar;
            self.mark_config_dirty();
        }
        r
    }

    fn random_button(&mut self, ui: &mut Ui) -> Response {
        let r = icon_button(ui, Icon::Dice, false, BAR_H, "Random game (Ctrl+R)");
        if r.clicked() {
            self.push(Action::RandomGame);
        }
        r
    }

    /// The menu of the stores' own apps (off the bar until the player puts it there).
    fn stores_button(&mut self, ui: &mut Ui, st: &AppState) -> Response {
        let r = icon_button(ui, Icon::Stores, false, BAR_H, super::store_apps::MENU_TIP);
        egui::Popup::menu(&r).show(|ui| self.stores_menu(ui, st));
        r
    }

    fn set_view(&mut self, d: &mut DesktopConfig, v: DesktopView) {
        d.view = v;
        self.scroll_to_sel = true;
        self.mark_config_dirty();
    }

    /// The sort direction button.
    fn reverse_button(&mut self, ui: &mut Ui, d: &mut DesktopConfig) -> Response {
        // "Normal" order is each field's natural one (A→Z, most recent / most played /
        // newest first), so talk about reversing rather than ascending/descending.
        // "Recently played" always sorts newest first: show that, and lock the controls.
        let (_, eff_rev, locked) = self.effective_sort(d);
        let locked_tip = self.sort_lock_tip(d);
        let (icon, tip) = if eff_rev {
            (Icon::SortDesc, "Reversed order — click for the normal order")
        } else {
            (Icon::SortAsc, "Normal order — click to reverse")
        };
        let r = ui.add_enabled_ui(!locked, |ui| icon_button(ui, icon, false, BAR_H, if locked { "" } else { tip }));
        let r = r.inner.on_disabled_hover_text(locked_tip);
        if !locked && r.clicked() {
            d.sort_descending = !d.sort_descending;
            self.mark_config_dirty();
        }
        r
    }

    /// The Sort drop-down.
    fn sort_combo(&mut self, ui: &mut Ui, d: &mut DesktopConfig, fit: BarFit) -> Response {
        let (eff_sort, _, locked) = self.effective_sort(d);
        let locked_tip = self.sort_lock_tip(d);
        let before = d.sort;
        // Locked: say so on the control itself, not only in its hover text.
        let sort_text = match (fit.sort_prefix, locked) {
            (true, false) => format!("Sort: {}", eff_sort.label()),
            (false, false) => eff_sort.label().to_string(),
            (_, true) => format!("{} (locked)", eff_sort.label()),
        };
        let combo = ui.add_enabled_ui(!locked, |ui| {
            egui::ComboBox::from_id_salt("ls_sort")
                .selected_text(sort_text)
                .width(if fit.sort_prefix { 170.0 } else { 125.0 })
                .height(600.0)
                .show_ui(ui, |ui| {
                    // egui caps a popup's first (sizing) frame at 400 px: tighter rows keep
                    // every entry visible without a hidden scroll.
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for s in SortBy::ALL {
                        ui.selectable_value(&mut d.sort, s, s.label());
                    }
                })
        });
        let combo = combo.inner.response.on_disabled_hover_text(locked_tip);
        if self.debug_menu.as_deref() == Some("sortmenu") {
            self.debug_menu = None;
            egui::Popup::open_id(ui.ctx(), combo.id.with("popup"));
        }
        if d.sort != before {
            self.mark_config_dirty();
        }
        combo
    }

    fn group_by_combo(&mut self, ui: &mut Ui, d: &mut DesktopConfig, fit: BarFit) -> Response {
        let before = d.group_by;
        let r = egui::ComboBox::from_id_salt("ls_group")
            .selected_text(format!("Group: {}", d.group_by.label()))
            .width(group_combo_width(fit))
            .height(600.0)
            .show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for g in GroupBy::ALL {
                    ui.selectable_value(&mut d.group_by, g, g.label());
                }
            })
            .response
            .on_hover_text("Group the games under headers (click a header to fold it)");
        if self.debug_menu.as_deref() == Some("groupmenu") {
            self.debug_menu = None;
            egui::Popup::open_id(ui.ctx(), r.id.with("popup"));
        }
        if d.group_by != before {
            self.scroll_to_sel = true;
            self.mark_config_dirty();
        }
        r
    }

    /// The quick presets: chips in a wide bar, else a "Show:" drop-down (always shown while one
    /// is active, so it never hides itself). None when neither shows.
    fn quick_presets(&mut self, ui: &mut Ui, d: &mut DesktopConfig, fit: BarFit) -> Option<Response> {
        let cur_preset = d.preset;
        let mut want = cur_preset;
        let mut shown: Option<Response> = None;
        if fit.preset_chips {
            // Right to left: the last one first.
            for p in QuickPreset::ALL.into_iter().rev() {
                let mut on = cur_preset == p;
                let overridden = self.preset_overridden(p).filter(|_| on);
                let label = if overridden.is_some() { format!("{} (overridden)", p.label()) } else { p.label().into() };
                let r = chip(ui, &label, &mut on, &self.pal).on_hover_text(overridden.unwrap_or(p.tip()));
                if r.clicked() {
                    // Clicking the active preset again goes back to All.
                    want = if cur_preset == p { QuickPreset::All } else { p };
                }
                shown = Some(match shown {
                    Some(all) => all.union(r),
                    None => r,
                });
            }
        } else if let Some(width) = self.preset_combo_width(d, fit) {
            let overridden = self.preset_overridden(cur_preset);
            let r = egui::ComboBox::from_id_salt("ls_preset")
                .selected_text(self.preset_text(cur_preset))
                .width(width)
                .show_ui(ui, |ui| {
                    for p in QuickPreset::ALL {
                        ui.selectable_value(&mut want, p, p.label()).on_hover_text(p.tip());
                    }
                })
                .response
                .on_hover_text(overridden.unwrap_or("Quick filter"));
            if self.debug_menu.as_deref() == Some("presetmenu") {
                self.debug_menu = None;
                egui::Popup::open_id(ui.ctx(), r.id.with("popup"));
            }
            shown = Some(r);
        }
        if want != cur_preset {
            self.set_preset(d, want);
        }
        shown
    }

    /// The Show: drop-down's width, when it is the drop-down that shows (not the chips of a wide
    /// bar, and not hidden on a short bar while no preset is on).
    fn preset_combo_width(&self, d: &DesktopConfig, fit: BarFit) -> Option<f32> {
        if fit.preset_chips || (!fit.chips && d.preset == QuickPreset::All) {
            return None;
        }
        Some(match (self.preset_overridden(d.preset).is_some(), fit.sort_prefix) {
            (true, true) => 220.0,
            (true, false) => 190.0,
            (false, true) => 150.0,
            (false, false) => 125.0,
        })
    }

    /// The More menu: the controls taken off the bar (Settings → Appearance → Top bar), and
    /// Group by, Show: and Random game on a bar too short for them. Its button is lit while
    /// grouping or a Show: choice is on and that control is in the menu, so a filter never
    /// hides itself.
    fn more_menu(&mut self, ui: &mut Ui, d: &mut DesktopConfig, more: More) -> Response {
        let on = (more.group && d.group_by != GroupBy::None) || (more.show && d.preset != QuickPreset::All);
        let btn = icon_button(ui, Icon::More, on, BAR_H, &more.tip());
        egui::Popup::menu(&btn).show(|ui| self.more_contents(ui, d, more));
        btn
    }

    /// What the More menu holds: `more`'s controls, each with the choices it has on the bar. A
    /// choice applies at once.
    fn more_contents(&mut self, ui: &mut Ui, d: &mut DesktopConfig, more: More) {
        let (group_before, preset_before, sort_before, view_before) = (d.group_by, d.preset, d.sort, d.view);
        let mut preset = d.preset;
        let show_text = self.preset_text(d.preset);
        let (eff_sort, eff_rev, locked) = self.effective_sort(d);
        let locked_tip = self.sort_lock_tip(d);
        let (mut random, mut search, mut reverse, mut sidebar, mut details) = (false, false, false, false, false);
        let mut view = d.view;
        if more.views {
            let name = VIEWS.iter().find(|v| v.0 == view).map_or("", |v| v.2);
            ui.menu_button(format!("View: {name}"), |ui| {
                for (v, _, label) in VIEWS {
                    ui.selectable_value(&mut view, v, label);
                }
            });
        }
        if more.search {
            search = ui.add(egui::Button::new("Search").shortcut_text("Ctrl+F")).clicked();
        }
        if more.sort {
            let text = if locked {
                format!("Sort: {} (locked)", eff_sort.label())
            } else {
                format!("Sort: {}", eff_sort.label())
            };
            ui.add_enabled_ui(!locked, |ui| {
                ui.menu_button(text, |ui| {
                    let max_h = ui.ctx().content_rect().height() - 40.0;
                    egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        for s in SortBy::ALL {
                            ui.selectable_value(&mut d.sort, s, s.label());
                        }
                    });
                })
                .response
                .on_disabled_hover_text(locked_tip);
            });
        }
        if more.reverse {
            let mut rev = eff_rev;
            reverse = ui
                .add_enabled(!locked, egui::Checkbox::new(&mut rev, "Reverse order"))
                .on_disabled_hover_text(locked_tip)
                .changed();
        }
        if more.group {
            ui.menu_button(format!("Group: {}", d.group_by.label()), |ui| {
                // A short window: the list scrolls rather than run off the screen.
                let max_h = ui.ctx().content_rect().height() - 40.0;
                egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for g in GroupBy::ALL {
                        ui.selectable_value(&mut d.group_by, g, g.label());
                    }
                });
            });
        }
        if more.show {
            ui.menu_button(show_text, |ui| {
                for p in QuickPreset::ALL {
                    ui.selectable_value(&mut preset, p, p.label()).on_hover_text(p.tip());
                }
            });
        }
        if more.random {
            random = ui.button("Random game (Ctrl+R)").clicked();
        }
        if more.sidebar {
            let mut on = d.show_sidebar;
            sidebar = ui.checkbox(&mut on, "Sidebar").changed();
        }
        if more.details {
            let mut on = d.show_details_panel;
            details = ui.checkbox(&mut on, "Details panel").changed();
        }
        if more.card && ui.button("Gamer card").clicked() {
            self.push(Action::GamerCard);
        }
        if d.group_by != group_before {
            self.scroll_to_sel = true;
            self.mark_config_dirty();
        }
        if preset != preset_before {
            self.set_preset(d, preset);
        }
        if random {
            self.push(Action::RandomGame);
        }
        if view != view_before {
            self.set_view(d, view);
        }
        if search {
            self.focus_search = true;
        }
        if d.sort != sort_before {
            self.mark_config_dirty();
        }
        if reverse {
            d.sort_descending = !d.sort_descending;
            self.mark_config_dirty();
        }
        if sidebar {
            d.show_sidebar = !d.show_sidebar;
            self.mark_config_dirty();
        }
        if details {
            d.show_details_panel = !d.show_details_panel;
            self.mark_config_dirty();
        }
    }

    pub(super) fn set_preset(&mut self, d: &mut DesktopConfig, p: QuickPreset) {
        d.preset = p;
        d.installed_only = p == QuickPreset::Installed;
        self.mark_config_dirty();
    }

    /// The search box in `room`, or with too little of it a search button that opens the box
    /// below.
    fn search_box(&mut self, ui: &mut Ui, room: f32) -> Response {
        if let Some(width) = search_width(room - 12.0) {
            return self.search_field(ui, width).response;
        }
        let q = self.filter.search.trim();
        let tip = if q.is_empty() { "Search library (Ctrl+F)".to_string() } else { format!("Search: “{q}”") };
        let btn = icon_button(ui, Icon::Search, !q.is_empty(), BAR_H, &tip);
        let popup = egui::Popup::default_response_id(&btn);
        if self.focus_search {
            egui::Popup::open_id(ui.ctx(), popup);
        }
        let done = egui::Popup::from_toggle_button_response(&btn)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if btn.clicked() {
                    self.focus_search = true;
                }
                self.search_field(ui, 260.0).inner
            })
            .is_some_and(|r| r.inner);
        // Enter, Down or Esc gave the keyboard back to the games: the box gets out of their way.
        if done {
            egui::Popup::close_id(ui.ctx(), popup);
        }
        btn
    }

    /// The search box itself, `width` wide. Its inner value is true when the box gave up the
    /// keyboard this frame (Enter, Esc, Down or Page Down).
    fn search_field(&mut self, ui: &mut Ui, width: f32) -> egui::InnerResponse<bool> {
        let mut done = false;
        let pal = self.pal;
        let fill = ui.visuals().text_edit_bg_color();
        let id = search_id();
        let focused = ui.memory(|m| m.has_focus(id));
        let field = egui::Frame::new()
            .fill(fill)
            .corner_radius(5)
            .stroke(egui::Stroke::new(1.0, if focused { pal.accent } else { pal.border }))
            .inner_margin(egui::Margin { left: 6, right: 4, top: 2, bottom: 2 })
            .show(ui, |ui| {
                ui.set_width(width);
                // Explicitly left-to-right: the box sits inside the bar's right-to-left half, and
                // a plain `horizontal` would inherit that (icon on the right, × on the left).
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 20.0), Sense::hover());
                    paint_icon(ui.painter(), r, Icon::Search, pal.dim);
                    let clear_w = if self.filter.search.is_empty() { 0.0 } else { 22.0 };
                    let te = egui::TextEdit::singleline(&mut self.filter.search)
                        .id(id)
                        .hint_text(
                            RichText::new(if width < SEARCH_FULL_HINT { "Search" } else { "Search library  (Ctrl+F)" })
                                .color(pal.dim),
                        )
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(ui.available_width() - clear_w);
                    let resp = ui.add(te);
                    if self.focus_search {
                        self.focus_search = false;
                        resp.request_focus();
                    }
                    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if esc && (resp.lost_focus() || resp.has_focus()) {
                        self.filter.search.clear();
                        resp.surrender_focus();
                        done = true;
                    }
                    // Down / Page Down hand the keyboard back to the results (query kept);
                    // Enter already does that (single-line edits drop focus on Enter).
                    if resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::PageDown))
                    {
                        resp.surrender_focus();
                        done = true;
                    }
                    done |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if !self.filter.search.is_empty()
                        && icon_button(ui, Icon::Close, false, 18.0, "Clear search").clicked()
                    {
                        self.filter.search.clear();
                    }
                });
            });
        egui::InnerResponse::new(done, field.response)
    }
}

/// The Group by drop-down's width.
fn group_combo_width(fit: BarFit) -> f32 {
    if fit.sort_prefix { 160.0 } else { 125.0 }
}

/// Do Group by (`group_w`, when shown), `buttons` square buttons (Random game, and the More
/// menu while it holds controls taken off the bar) and Show: (`preset_w`, when shown) fit in
/// `room` (logical px) beside the smallest search, the search button? Otherwise they go into
/// the More menu, so nothing runs over the view buttons.
fn extras_fit(room: f32, group_w: Option<f32>, preset_w: Option<f32>, buttons: usize) -> bool {
    // Item spacing 6 px, the 4 px gaps, the 28 px dice, More and search buttons.
    let item = |w: f32| w + 6.0;
    let needed =
        group_w.map_or(0.0, item) + item(BAR_H) * buttons as f32 + 4.0 + preset_w.map_or(0.0, item) + 4.0 + item(BAR_H);
    room >= needed
}

/// What the More menu holds: the controls taken off the bar that have a place there, and on a
/// bar too short for them, Group by, Show: and Random game. The name and the cover size have
/// none (the cover size is in Settings → Appearance → Grid, and Ctrl + mouse wheel over the
/// covers changes it). Pure; unit-tested.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct More {
    pub views: bool,
    pub search: bool,
    pub sort: bool,
    pub reverse: bool,
    pub group: bool,
    pub show: bool,
    pub random: bool,
    pub sidebar: bool,
    pub details: bool,
    /// The gamer card, when its level has no room on the bar.
    pub card: bool,
}

impl More {
    /// The controls `tb` took off the bar, in `view` (the details panel button is never on the
    /// bar in the Details view, so it isn't missed there).
    pub fn taken_off(tb: &TopBarChoice, view: DesktopView) -> More {
        let off = |i| !tb.shows(i);
        More {
            views: off(TopBarItem::Views),
            search: off(TopBarItem::Search),
            sort: off(TopBarItem::Sort),
            reverse: off(TopBarItem::Reverse),
            group: off(TopBarItem::Group),
            show: off(TopBarItem::Show),
            random: off(TopBarItem::Random),
            sidebar: off(TopBarItem::Sidebar),
            details: off(TopBarItem::Details) && view != DesktopView::Details,
            card: false,
        }
    }

    /// A bar too short for Group by, Show: and Random game: they come here too.
    pub fn too_short(&mut self) {
        (self.group, self.show, self.random) = (true, true, true);
    }

    pub fn any(self) -> bool {
        self != More::default()
    }

    /// The menu button's hover text: what is in it.
    fn tip(self) -> String {
        let names: Vec<&str> = [
            (self.views, "View"),
            (self.search, "Search"),
            (self.sort, "Sort"),
            (self.reverse, "Reverse order"),
            (self.group, "Group"),
            (self.show, "Show"),
            (self.random, "Random game"),
            (self.sidebar, "Sidebar"),
            (self.details, "Details panel"),
            (self.card, "Gamer card"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        match names.split_last() {
            Some((last, [])) => last.to_string(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        }
    }
}

/// Which optional top-bar items fit at a given bar width (logical px), so nothing overlaps at
/// small windows or large UI scales. Pure; unit-tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarFit {
    pub wordmark: bool,
    pub view_labels: bool,
    pub slider: bool,
    pub sort_prefix: bool,
    /// The quick presets as chips (else a small drop-down).
    pub preset_chips: bool,
    /// The quick presets at all (shown anyway while one is active).
    pub chips: bool,
    /// The Group by drop-down (shown anyway while grouping).
    pub group: bool,
}

impl BarFit {
    pub fn for_width(w: f32) -> BarFit {
        BarFit {
            // The presets are a compact "Show" drop-down unless the bar is really wide: the
            // wordmark and the view labels matter more (the sidebar has the same entries).
            wordmark: w >= 1460.0,
            view_labels: w >= 1360.0,
            sort_prefix: w >= 1360.0,
            preset_chips: w >= 1960.0,
            slider: w >= 1060.0,
            chips: w >= 760.0,
            group: w >= 700.0,
        }
    }
}

/// Segmented view-switcher button (icon + label, or icon only when space is short).
fn seg_button(ui: &mut Ui, icon: Icon, label: &str, show_label: bool, selected: bool, pal: &super::Pal) -> Response {
    let font = egui::FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(if show_label { label } else { "" }.to_owned(), font, pal.text);
    let size = if show_label { vec2(16.0 + 6.0 + galley.size().x + 20.0, BAR_H) } else { vec2(16.0 + 20.0, BAR_H) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (bg, fg) = if selected {
            (pal.sel_bg, pal.text)
        } else if resp.hovered() {
            (pal.hover, pal.text)
        } else {
            (Color32::TRANSPARENT, pal.dim)
        };
        p.rect_filled(rect, 5.0, bg);
        let ir = egui::Rect::from_min_size(rect.min + vec2(10.0, (BAR_H - 16.0) / 2.0), vec2(16.0, 16.0));
        let icon_fg = if selected { readable_on(pal.selection, bg, pal.text) } else { fg };
        paint_icon(p, ir, icon, icon_fg);
        p.galley_with_override_text_color(
            egui::pos2(ir.right() + 6.0, rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );
    }
    resp.on_hover_text(format!("{label} view"))
}

/// A chip by the search: a filter or grouping that is on while its control is off the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterChip {
    Show,
    Group,
}

/// The chips the search has by it now, with their labels ("Installed", "Grouped by Source").
/// None while nothing is on; sort never has one, every list has a sort.
fn chip_list(d: &DesktopConfig, tb: &TopBarChoice) -> Vec<(FilterChip, String)> {
    let mut chips = vec![];
    if !tb.shows(TopBarItem::Show) && d.preset != QuickPreset::All {
        chips.push((FilterChip::Show, d.preset.label().to_string()));
    }
    if !tb.shows(TopBarItem::Group) && d.group_by != GroupBy::None {
        chips.push((FilterChip::Group, format!("Grouped by {}", d.group_by.label())));
    }
    chips
}

const CHIP_FONT: f32 = 12.5;
/// The ✕ part of a chip, and the gap between two chips.
const CHIP_X_W: f32 = 22.0;
const CHIPS_GAP: f32 = 6.0;

/// A chip's width for `label`.
fn chip_width(ui: &Ui, label: &str) -> f32 {
    let g = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(CHIP_FONT), Color32::WHITE);
    g.size().x + 20.0 + CHIP_X_W
}

/// What `chips` take of the bar, the spacing after them too; 0 for none.
fn chips_width(ui: &Ui, chips: &[(FilterChip, String)]) -> f32 {
    chips.iter().map(|(_, l)| chip_width(ui, l) + CHIPS_GAP).sum()
}

/// One chip in `pill`: an accent pill with `label` and a ✕ at its right end. The body is a button
/// (it opens the control's choices), read out as `spoken`; the ✕ switches it off. Returns the
/// body and whether the ✕ was clicked. The body comes first for Tab, whatever the layout.
fn filter_chip(ui: &mut Ui, pill: egui::Rect, label: &str, spoken: &str, pal: &super::Pal) -> (Response, bool) {
    let g = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(CHIP_FONT), pal.text);
    let h = pill.height();
    let x_rect = egui::Rect::from_min_max(egui::pos2(pill.right() - CHIP_X_W, pill.top()), pill.max);
    let body_rect = egui::Rect::from_min_max(pill.min, egui::pos2(x_rect.left(), pill.bottom()));
    let id = egui::Id::unique(("ls_filter_chip", label));
    let body = ui.interact(body_rect, id, Sense::click());
    let x = ui.interact(x_rect, id.with("x"), Sense::click());
    if ui.is_rect_visible(pill) {
        let p = ui.painter();
        let fill = if body.hovered() || x.hovered() { 70 } else { 46 };
        p.rect_filled(pill, h / 2.0, crate::ui::widgets::with_alpha(pal.accent, fill));
        p.rect_stroke(
            pill,
            h / 2.0,
            egui::Stroke::new(1.0, crate::ui::widgets::with_alpha(pal.accent, 170)),
            egui::StrokeKind::Inside,
        );
        p.galley(egui::pos2(body_rect.left() + 12.0, body_rect.center().y - g.size().y / 2.0), g, pal.text);
        let c = x_rect.center() - vec2(3.0, 0.0);
        if x.hovered() {
            p.circle_filled(c, 8.0, crate::ui::widgets::with_alpha(pal.text, 40));
        }
        paint_icon(p, egui::Rect::from_center_size(c, vec2(10.0, 10.0)), Icon::Close, pal.text);
    }
    if body.has_focus() || x.has_focus() {
        let r = if body.has_focus() { body_rect } else { x_rect };
        ui.painter().rect_stroke(r.expand(1.0), h / 2.0, ui.visuals().selection.stroke, egui::StrokeKind::Outside);
    }
    let x = x.on_hover_text("Switch it off");
    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Switch off {spoken}")));
    let body = body.on_hover_cursor(egui::CursorIcon::PointingHand);
    body.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, spoken));
    (body, x.clicked())
}

/// Toggle "chip": outlined when off, accent-filled when on.
fn chip(ui: &mut Ui, label: &str, on: &mut bool, pal: &super::Pal) -> Response {
    let font = egui::FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, pal.text);
    let size = vec2(galley.size().x + 22.0, BAR_H - 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (bg, fg, stroke) = if *on {
            (pal.accent, pal.accent_text, egui::Stroke::NONE)
        } else if resp.hovered() {
            (pal.hover, pal.text, egui::Stroke::new(1.0, pal.border))
        } else {
            (Color32::TRANSPARENT, pal.dim, egui::Stroke::new(1.0, pal.border))
        };
        p.rect_filled(rect, rect.height() / 2.0, bg);
        if stroke.width > 0.0 {
            p.rect_stroke(rect, rect.height() / 2.0, stroke, egui::StrokeKind::Inside);
        }
        p.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, fg);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::{BarFit, ChipForm, More, extras_fit, search_width};
    use crate::config::{DesktopView, TopBarChoice, TopBarItem};

    #[test]
    fn the_search_box_never_spills_over_the_view_buttons() {
        assert_eq!(search_width(400.0), Some(280.0));
        assert_eq!(search_width(150.0), Some(150.0));
        assert_eq!(search_width(95.0), Some(95.0));
        assert_eq!(search_width(89.0), None, "too little room: a search button instead");
        assert_eq!(search_width(-20.0), None);
    }

    #[test]
    fn group_show_and_random_fold_into_a_menu_on_a_short_bar() {
        // 1280x800 at 150 %: room for all of them.
        assert!(extras_fit(430.0, Some(125.0), Some(125.0), 1));
        // 900x560 at 150 % (600 px), grouped and with a Show: choice: a menu instead.
        assert!(!extras_fit(190.0, Some(125.0), Some(125.0), 1));
        // Nothing but the dice and the search button.
        assert!(extras_fit(80.0, None, None, 1));
        // The dice and a More menu for controls taken off the bar need a button's room more.
        assert!(!extras_fit(80.0, None, None, 2));
        assert!(extras_fit(114.0, None, None, 2));
    }

    #[test]
    fn the_level_shows_its_number_only_before_it_goes() {
        let form = |room| ChipForm::for_room(room, 100.0, 50.0);
        assert_eq!([form(120.0), form(99.0), form(49.0)], [Some(ChipForm::Full), Some(ChipForm::Short), None]);
    }

    /// The Stores menu isn't missed while it's off the bar: no ••• appears for it, on the standard
    /// bar or one arranged before there was a Stores menu.
    #[test]
    fn the_stores_menu_brings_no_more_button() {
        let mut arranged = TopBarChoice::default();
        arranged.set_lanes(&crate::config::Lanes::today());
        for mut tb in [TopBarChoice::default(), arranged] {
            assert!(!tb.shows(TopBarItem::Stores) && !More::taken_off(&tb, DesktopView::Grid).any(), "{tb:?}");
            tb.set(TopBarItem::Stores, true);
            tb.set(TopBarItem::Stores, false);
            assert!(!More::taken_off(&tb, DesktopView::Grid).any(), "taken off again: {tb:?}");
        }
    }

    /// By default nothing is taken off the bar, so the More menu shows only on a short bar,
    /// with Group by, Show: and Random game, as before.
    #[test]
    fn the_more_menu_is_empty_by_default() {
        let tb = TopBarChoice::default();
        for view in [DesktopView::Details, DesktopView::Grid, DesktopView::List] {
            assert!(!More::taken_off(&tb, view).any());
        }
        let mut short = More::taken_off(&tb, DesktopView::Grid);
        short.too_short();
        assert_eq!(short.tip(), "Group, Show and Random game");
    }

    /// Every control taken off the bar is still in the More menu, but the name (nothing to
    /// reach) and the cover size (Settings → Appearance → Grid, Ctrl + wheel): never a dead end.
    #[test]
    fn a_control_taken_off_the_bar_stays_in_the_more_menu() {
        for item in TopBarItem::ALL {
            let mut tb = TopBarChoice::default();
            tb.set(item, false);
            let more = More::taken_off(&tb, DesktopView::Grid);
            let has_place = !matches!(item, TopBarItem::Name | TopBarItem::CoverSize);
            assert_eq!(more.any(), has_place, "{item:?}");
        }
        let mut tb = TopBarChoice::default();
        tb.set(TopBarItem::Details, false);
        assert!(More::taken_off(&tb, DesktopView::List).details);
        assert!(!More::taken_off(&tb, DesktopView::Details).any(), "no details panel button in Details");
        tb.set(TopBarItem::Sort, false);
        tb.set(TopBarItem::Random, false);
        assert_eq!(More::taken_off(&tb, DesktopView::Grid).tip(), "Sort, Random game and Details panel");
    }

    #[test]
    fn bar_items_drop_out_as_the_window_narrows() {
        let wide = BarFit::for_width(2000.0);
        assert!(wide.wordmark && wide.view_labels && wide.slider && wide.chips && wide.preset_chips);
        // The default window (1480 px): wordmark and view labels, presets as a drop-down.
        let default = BarFit::for_width(1480.0);
        assert!(!default.preset_chips && default.slider && default.view_labels && default.wordmark);
        // 1280 px at ui_scale 1.5 ≈ 853 logical px: compact, but the filters stay.
        let narrow = BarFit::for_width(853.0);
        assert!(!narrow.wordmark && !narrow.view_labels && !narrow.slider);
        assert!(narrow.chips);
        let tiny = BarFit::for_width(600.0);
        assert!(!tiny.chips && !tiny.sort_prefix);
        // Monotonic: a wider bar never shows fewer items.
        let mut prev = BarFit::for_width(0.0);
        for w in (0..2000).step_by(10) {
            let f = BarFit::for_width(w as f32);
            assert!(f.wordmark >= prev.wordmark && f.view_labels >= prev.view_labels);
            assert!(f.slider >= prev.slider && f.chips >= prev.chips);
            assert!(f.preset_chips >= prev.preset_chips && f.group >= prev.group);
            prev = f;
        }
    }
}
