//! The Statistics page (menu → Statistics): totals, completion, most played, sources and
//! platforms — for the whole library or the current filter, with or without hidden games.
//! Shown in place of the games, so the sidebar keeps working next to it (pick a filter, the
//! numbers follow). Charts are drawn here with the painter in the theme's colours. Esc or
//! "Back to games" closes it; a bar or a game opens the games it stands for.

use super::{Action, DesktopUi, FilterValue, LibSel, Pal};
use crate::app::AppState;
use crate::config::QuickPreset;
use crate::images::ImgSize;
use crate::model::{Game, GameId};
use crate::ui::widgets::{mix, name_tint, paint_cover, truncated, with_alpha};
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};

pub(crate) mod data;
use data::{Row, Stats, games, hours, sort_rows, thousands};

/// The page's switches and its cached numbers.
#[derive(Default)]
pub(crate) struct StatsPage {
    /// The current filter (else the whole library).
    pub filtered: bool,
    /// Count hidden games too.
    pub hidden: bool,
    /// Source / platform bars by play time (else by number of games).
    pub by_time: bool,
    /// The play time chart by week (else by day).
    pub weekly: bool,
    cache: Option<(Key, Stats)>,
}

/// What the numbers were computed for: library generation, filter fingerprint, switches, play
/// history generation, today.
type Key = (u64, u64, bool, bool, u64, i64);

impl StatsPage {
    /// Testing hook (`LODESTAR_DESKTOP_OPEN=stats[-filter][-hidden][-time]`).
    pub(crate) fn debug(rest: &str) -> StatsPage {
        let has = |w: &str| rest.split('-').any(|x| x == w);
        StatsPage {
            filtered: has("filter"),
            hidden: has("hidden"),
            by_time: has("time"),
            weekly: has("weekly"),
            cache: None,
        }
    }
}

/// Something clicked on the page (applied after drawing).
enum Click {
    Close,
    Filter(FilterValue),
    Game(GameId),
}

impl DesktopUi {
    /// Fingerprint of everything that decides the current filter's games.
    fn filter_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.explorer_hash().hash(&mut h);
        self.filter.search.trim().hash(&mut h);
        self.filter.installed_only.hash(&mut h);
        self.filter.show_hidden.hash(&mut h);
        (self.preset as u8).hash(&mut h);
        h.finish()
    }

    /// No narrowing at all: the current filter is the whole library.
    fn nothing_filtered(&self) -> bool {
        self.no_extra_filters()
            && self.lib_sel == LibSel::All
            && self.filter.search.trim().is_empty()
            && !self.filter.installed_only
            && self.preset == QuickPreset::All
    }

    /// "Steam · RPG · Installed", for the line under the title.
    fn filter_summary(&self) -> String {
        let mut parts: Vec<String> = vec![];
        match self.lib_sel {
            LibSel::All => {}
            LibSel::Installed => parts.push("Installed".into()),
            LibSel::NotInstalled => parts.push("Not installed".into()),
            LibSel::NotInSteamLibrary => parts.push("Not in your Steam library".into()),
            LibSel::Favorites => parts.push("Favourites".into()),
            LibSel::Recent => parts.push("Recently played".into()),
            LibSel::Hidden => parts.push("Hidden".into()),
        }
        if self.filter.installed_only && self.lib_sel != LibSel::Installed {
            parts.push("Installed only".into());
        }
        // The top bar's Show: preset (Installed is "Installed only" above).
        match self.preset {
            QuickPreset::Favorites if self.lib_sel != LibSel::Favorites => parts.push("Favourites".into()),
            QuickPreset::Recent if self.lib_sel != LibSel::Recent => parts.push("Recent".into()),
            QuickPreset::MostPlayed => parts.push("Most played".into()),
            _ => {}
        }
        if let Some(name) = self.collection_name() {
            parts.push(format!("Collection: {name}"));
        }
        for (label, _) in self.active_filters() {
            parts.push(label);
        }
        let q = self.filter.search.trim();
        if !q.is_empty() {
            parts.push(format!("“{q}”"));
        }
        parts.join(" · ")
    }

    /// The numbers for the page's switches (cached until the library or the filter changes).
    fn stats_numbers(&mut self, st: &AppState) -> Stats {
        let filtered = self.stats.as_ref().is_some_and(|p| p.filtered);
        // On the Hidden entry every game is hidden: counting them is the point.
        let hidden = self.stats.as_ref().is_some_and(|p| p.hidden) || (filtered && self.lib_sel == LibSel::Hidden);
        let fp = if filtered { self.filter_fingerprint() } else { 0 };
        let now = crate::model::now_unix();
        let today = crate::history::day_of(now, crate::history::local);
        let key: Key = (st.library.generation, fp, filtered, hidden, st.history.generation, today);
        if let Some(p) = &self.stats
            && let Some((k, s)) = &p.cache
            && *k == key
        {
            return s.clone();
        }
        let scope: Vec<usize> =
            if filtered { self.filtered_indices(&st.library, true) } else { (0..st.library.games.len()).collect() };
        let mut s = Stats::compute(&st.library, &scope, hidden);
        s.play = data::play_time(&st.library, &scope, hidden, &st.history, now, crate::history::local);
        if let Some(p) = &mut self.stats {
            p.cache = Some((key, s.clone()));
        }
        s
    }

    pub(super) fn stats_page(&mut self, ui: &mut Ui, st: &mut AppState) {
        let pal = self.pal;
        let s = self.stats_numbers(st);
        let nothing_filtered = self.nothing_filtered();
        let summary = self.filter_summary();
        let Some(page) = self.stats.as_mut() else { return };
        let mut click: Option<Click> = None;
        // The page's controls, for the controller (pad.rs).
        let mut controls = vec![];
        egui::ScrollArea::vertical().id_salt("ls_stats_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let mark = super::pad::widget_mark(ui);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 18)).show(ui, |ui| {
                let w = ui.available_width();
                // Title, back button.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Statistics").family(self.fonts.bold.clone()).size(24.0).strong().color(pal.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Back to games").size(13.5)))
                            .on_hover_text("Esc")
                            .clicked()
                        {
                            click = Some(Click::Close);
                        }
                    });
                });
                ui.add_space(8.0);
                // Scope switches.
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if let Some(v) = segmented(
                        ui,
                        "ls_stats_scope",
                        &["Whole library", "Current filter"],
                        page.filtered as usize,
                        &pal,
                    ) {
                        page.filtered = v == 1;
                    }
                    ui.add_space(6.0);
                    ui.checkbox(&mut page.hidden, RichText::new("Include hidden games").size(13.0));
                });
                ui.add_space(4.0);
                let line = if !page.filtered {
                    "Every game in your library".to_string()
                } else if nothing_filtered {
                    "No filter picked: every game in your library. Pick one in the sidebar.".to_string()
                } else {
                    summary.clone()
                };
                ui.label(RichText::new(line).size(13.0).color(pal.dim));
                ui.add_space(14.0);

                if s.games == 0 {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No games here").size(16.0).color(pal.dim));
                    });
                    return;
                }

                tiles(ui, &s, page.hidden, &pal);
                if s.elsewhere {
                    ui.add_space(10.0);
                    let here = "Play time on this page is what was played on this PC.";
                    ui.label(RichText::new(here).size(12.5).color(pal.dim));
                }
                ui.add_space(16.0);
                play_card(ui, &s.play, &mut page.weekly, w, &pal);
                ui.add_space(16.0);

                let two = w >= 860.0;
                let col_w = if two { (w - 16.0) / 2.0 } else { w };
                let by_time = &mut page.by_time;
                let mut left = |ui: &mut Ui, click: &mut Option<Click>| {
                    card(ui, "Completion", col_w, &pal, None, |ui| {
                        let max = s.completion.iter().map(|r| r.games).max().unwrap_or(1);
                        for r in &s.completion {
                            let text = format!("{}  ·  {}", games(r.games), pct(r.games, s.games));
                            if bar_row(ui, &r.label, r.games as f64 / max as f64, &text, r.filter.is_some(), &pal)
                                .clicked()
                                && let Some(f) = &r.filter
                            {
                                *click = Some(Click::Filter(f.clone()));
                            }
                        }
                    });
                    ui.add_space(16.0);
                    card(ui, "Most played", col_w, &pal, None, |ui| {
                        if s.top.is_empty() {
                            ui.label(RichText::new("Nothing played yet").size(13.0).color(pal.dim));
                        }
                        let max = s.top.first().map_or(1, |t| t.1.max(1));
                        for (rank, &(id, secs)) in s.top.iter().enumerate() {
                            if let Some(g) = st.library.get(id)
                                && top_row(ui, &mut st.images, g, rank + 1, secs, max, &pal).clicked()
                            {
                                *click = Some(Click::Game(id));
                            }
                        }
                    });
                };
                let mut right = |ui: &mut Ui, click: &mut Option<Click>| {
                    let mut toggled = None;
                    for (title, rows) in [("Sources", &s.sources), ("Platforms", &s.platforms)] {
                        let mut rows: Vec<Row> = rows.clone();
                        sort_rows(&mut rows, *by_time);
                        let cur = *by_time as usize;
                        card(ui, title, col_w, &pal, Some((&mut toggled, cur, title)), |ui| {
                            rows_chart(ui, &rows, *by_time, &pal, click);
                        });
                        ui.add_space(16.0);
                    }
                    if let Some(t) = toggled {
                        *by_time = t;
                    }
                };
                if two {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.vertical(|ui| {
                            ui.set_width(col_w);
                            left(ui, &mut click);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(col_w);
                            right(ui, &mut click);
                        });
                    });
                } else {
                    left(ui, &mut click);
                    ui.add_space(16.0);
                    right(ui, &mut click);
                }
            });
            controls = super::pad::controls_since(ui, mark);
        });
        self.pad.page_shown(controls);
        let in_filter = page.filtered;
        if let Some(c) = click {
            self.stats_click(st, c, in_filter);
        }
    }

    /// Apply a click on the page: close it, show the games a bar stands for, or select a game
    /// (making sure it is in the view).
    fn stats_click(&mut self, st: &mut AppState, click: Click, in_filter: bool) {
        match click {
            Click::Close => self.stats = None,
            Click::Filter(v) => {
                // From the current filter: narrow it to that value (it replaces other values
                // picked in the same field, which would otherwise show those too); else start
                // from that value alone, like the bar was counted (whole library, no search).
                self.stats = None;
                if in_filter {
                    match &v {
                        FilterValue::Facet(f, _) => self.facet_sel[f.index()].clear(),
                        FilterValue::Source(_) => self.src_sel.clear(),
                        _ => {}
                    }
                } else {
                    self.set_lib_sel(LibSel::All);
                    self.filter.search.clear();
                }
                self.push(Action::FilterBy(v, in_filter));
            }
            Click::Game(id) => {
                self.stats = None;
                if !self.view.iter().any(|&i| st.library.games[i].id == id) {
                    self.bring_into_view(st, id);
                }
                self.push(Action::Select(id));
                self.scroll_to_sel = true;
            }
        }
    }

    /// Show game `id`, which the view leaves out: under Hidden or Not installed while the
    /// sidebar shows that entry, else under All games, with the Show: preset back on All when
    /// it would still leave the game out. A hidden game has no place in the list while the
    /// Hidden entry is taken out and Settings → Libraries keeps hidden games out of the
    /// library: the list stays as it is (no setting changes) and the game page shows it.
    pub(super) fn bring_into_view(&mut self, st: &mut AppState, id: GameId) {
        let Some(g) = st.library.get(id) else { return };
        let d = &mut st.config.desktop;
        let shows = |sel| super::explorer::choice::shows_entry(&d.sidebar, sel);
        let uninstalled = !g.installed && d.preset == QuickPreset::Installed;
        let sel = if g.hidden {
            if shows(LibSel::Hidden) {
                LibSel::Hidden
            } else if d.show_hidden {
                LibSel::All
            } else {
                return;
            }
        } else if uninstalled && shows(LibSel::NotInstalled) {
            LibSel::NotInstalled
        } else {
            LibSel::All
        };
        self.set_lib_sel(sel);
        self.filter.search.clear();
        if !preset_keeps(d.preset, g, sel) {
            self.set_preset(d, QuickPreset::All);
        }
    }
}

/// Does Show: preset `p` keep game `g` in the view under LIBRARY entry `sel`? Not installed
/// wins over the Installed preset, as in `sync_filter`.
fn preset_keeps(p: QuickPreset, g: &Game, sel: LibSel) -> bool {
    match p {
        QuickPreset::All => true,
        QuickPreset::Installed => g.installed || sel.not_installed(),
        QuickPreset::Favorites => g.favorite,
        QuickPreset::Recent => g.recently_played().is_some(),
        QuickPreset::MostPlayed => g.total_secs() > 0,
    }
}

/// "12 %" of a total (no decimals; "<1 %" for a sliver).
fn pct(n: usize, total: usize) -> String {
    if total == 0 {
        return "0 %".into();
    }
    let p = n as f64 * 100.0 / total as f64;
    if p > 0.0 && p < 1.0 { "<1 %".into() } else { format!("{:.0} %", p) }
}

/// The row of number tiles at the top.
fn tiles(ui: &mut Ui, s: &Stats, with_hidden: bool, pal: &Pal) {
    let size = if s.no_size > 0 && s.size_bytes > 0 {
        format!("{} without a size", games(s.no_size))
    } else if s.size_bytes == 0 {
        "not known yet".into()
    } else {
        "installed games".into()
    };
    let hidden_sub = match (s.hidden, with_hidden) {
        (0, _) => "",
        (_, true) => "counted",
        (_, false) => "not counted",
    };
    let items: [(String, &str, String); 8] = [
        (thousands(s.games as u64), "Games", String::new()),
        (thousands(s.installed as u64), "Installed", pct(s.installed, s.games)),
        (thousands(s.favorites as u64), "Favourites", String::new()),
        (thousands(s.hidden as u64), "Hidden", hidden_sub.into()),
        (
            hours(s.total_secs),
            if s.elsewhere { "Played on this PC" } else { "Play time" },
            format!("{} played", games(s.played)),
        ),
        (hours(s.average_secs()), "Average play time", "per played game".into()),
        (if s.size_bytes > 0 { super::details::format_size(s.size_bytes) } else { "—".into() }, "Install size", size),
        (pct(s.played, s.games), "Played", "of these games".into()),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        let w = ui.available_width();
        // 4 per row when wide, 2 when narrow; always the full width.
        let per = if w >= 760.0 { 4.0 } else { 2.0 };
        let tw = ((w - 12.0 * (per - 1.0)) / per).floor();
        for (value, label, sub) in &items {
            let (rect, _) = ui.allocate_exact_size(vec2(tw, 78.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 8.0, pal.surface);
            p.rect_stroke(rect, 8.0, egui::Stroke::new(1.0, with_alpha(pal.border, 140)), egui::StrokeKind::Inside);
            let x = rect.left() + 14.0;
            let lg = p.layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), pal.dim);
            p.galley(pos2(x, rect.top() + 10.0), lg, pal.dim);
            let vg = truncated(p, value, egui::FontId::proportional(22.0), pal.text, tw - 28.0);
            p.galley(pos2(x, rect.top() + 28.0), vg, pal.text);
            if !sub.is_empty() {
                let sg = truncated(p, sub, egui::FontId::proportional(11.5), with_alpha(pal.dim, 200), tw - 28.0);
                p.galley(pos2(x, rect.bottom() - 20.0), sg, pal.dim);
            }
        }
    });
}

/// "Play time per day / week": this month's numbers and a bar chart of the play history.
fn play_card(ui: &mut Ui, p: &crate::history::PlayTime, weekly: &mut bool, w: f32, pal: &Pal) {
    egui::Frame::new()
        .fill(pal.surface)
        .stroke(egui::Stroke::new(1.0, with_alpha(pal.border, 140)))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(w - 28.0);
            ui.horizontal(|ui| {
                let title = if *weekly { "Play time per week" } else { "Play time per day" };
                ui.label(RichText::new(title).size(15.0).strong().color(pal.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(v) = segmented(ui, "ls_stats_play_by", &["Days", "Weeks"], *weekly as usize, pal) {
                        *weekly = v == 1;
                    }
                });
            });
            ui.add_space(6.0);
            if p.sessions == 0 {
                ui.label(
                    RichText::new("Lodestar keeps your play time per day from now on: play a game and it shows here.")
                        .size(13.0)
                        .color(pal.dim),
                );
                return;
            }
            let m = p.month;
            let month = if m.sessions == 0 {
                "Nothing played this month".to_string()
            } else {
                format!(
                    "{}  ·  {} session{}  ·  {}",
                    hours(m.secs),
                    m.sessions,
                    if m.sessions == 1 { "" } else { "s" },
                    games(m.games)
                )
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("THIS MONTH").size(10.5).color(pal.dim).extra_letter_spacing(0.8));
                ui.add_space(6.0);
                ui.label(RichText::new(month).size(13.0).color(pal.text));
            });
            ui.add_space(10.0);
            let bars = if *weekly { &p.weeks } else { &p.days };
            play_bars(ui, bars, *weekly, pal);
        });
}

/// The bars of `play_card`, oldest first: (day or week's Monday, seconds). Every seventh day
/// (every other week) is named under its bar; hovering one says its day and time.
fn play_bars(ui: &mut Ui, bars: &[(i64, u64)], weekly: bool, pal: &Pal) {
    let (chart_h, label_h) = (120.0, 18.0);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, chart_h + label_h), Sense::hover());
    let max = bars.iter().map(|b| b.1).max().unwrap_or(0).max(60);
    let p = ui.painter();
    let font = egui::FontId::proportional(11.5);
    let top_label = p.layout_no_wrap(hours(max), font.clone(), pal.dim);
    let left = rect.left() + top_label.size().x + 8.0;
    p.galley(pos2(rect.left(), rect.top() - 2.0), top_label, pal.dim);
    let base = rect.top() + chart_h;
    let line = egui::Stroke::new(1.0, with_alpha(pal.border, 120));
    p.line_segment([pos2(left, rect.top() + 4.0), pos2(rect.right(), rect.top() + 4.0)], line);
    p.line_segment([pos2(left, base), pos2(rect.right(), base)], line);
    let n = bars.len().max(1);
    let slot = (rect.right() - left) / n as f32;
    let bw = (slot * 0.7).clamp(2.0, 40.0);
    let hovered = resp.hover_pos().filter(|h| h.x >= left).map(|h| (((h.x - left) / slot) as usize).min(n - 1));
    let every = if weekly { 2 } else { 7 };
    for (i, &(day, secs)) in bars.iter().enumerate() {
        let cx = left + slot * (i as f32 + 0.5);
        let bh = (secs as f32 / max as f32 * (chart_h - 6.0)).max(if secs > 0 { 2.0 } else { 0.0 });
        let last = i + 1 == bars.len();
        let colour = if hovered == Some(i) || last { pal.accent } else { mix(pal.accent, pal.surface, 0.3) };
        if bh > 0.0 {
            p.rect_filled(Rect::from_min_max(pos2(cx - bw / 2.0, base - bh), pos2(cx + bw / 2.0, base)), 2.0, colour);
        }
        if (bars.len() - 1 - i).is_multiple_of(every) {
            let g = p.layout_no_wrap(crate::history::day_text(day), font.clone(), pal.dim);
            let x = (cx - g.size().x / 2.0).clamp(left, rect.right() - g.size().x);
            p.galley(pos2(x, base + 4.0), g, pal.dim);
        }
    }
    if let Some(i) = hovered
        && let Some(&(day, secs)) = bars.get(i)
    {
        let when = if weekly {
            format!("Week of {}", crate::history::day_text(day))
        } else {
            crate::history::weekday_text(day)
        };
        let time = if secs == 0 { "Not played".to_string() } else { hours(secs) };
        resp.on_hover_text_at_pointer(format!("{when}: {time}"));
    }
}

/// A titled card of width `w`. `toggle`: a "Games | Play time" switch in the header (the
/// clicked choice goes into the `Option<bool>`).
fn card(
    ui: &mut Ui,
    title: &str,
    w: f32,
    pal: &Pal,
    toggle: Option<(&mut Option<bool>, usize, &str)>,
    add: impl FnOnce(&mut Ui),
) {
    egui::Frame::new()
        .fill(pal.surface)
        .stroke(egui::Stroke::new(1.0, with_alpha(pal.border, 140)))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(w - 28.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(15.0).strong().color(pal.text));
                if let Some((out, cur, id)) = toggle {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(v) = segmented(ui, &format!("ls_stats_by_{id}"), &["Games", "Play time"], cur, pal)
                        {
                            *out = Some(v == 1);
                        }
                    });
                }
            });
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            add(ui);
        });
}

/// The source / platform bars (the longest ten, then "Other" for the rest).
fn rows_chart(ui: &mut Ui, rows: &[Row], by_time: bool, pal: &Pal, click: &mut Option<Click>) {
    const SHOWN: usize = 10;
    let val = |r: &Row| if by_time { r.secs as f64 } else { r.games as f64 };
    let mut shown: Vec<Row> = rows.iter().take(SHOWN).cloned().collect();
    if rows.len() > SHOWN {
        let rest = &rows[SHOWN..];
        shown.push(Row {
            label: format!("{} more", rest.len()),
            filter: None,
            games: rest.iter().map(|r| r.games).sum(),
            secs: rest.iter().map(|r| r.secs).sum(),
        });
    }
    let max = shown.iter().map(val).fold(0.0, f64::max).max(1.0);
    for r in &shown {
        let text = format!("{}  ·  {}", games(r.games), hours(r.secs));
        if bar_row(ui, &r.label, val(r) / max, &text, r.filter.is_some(), pal).clicked()
            && let Some(f) = &r.filter
        {
            *click = Some(Click::Filter(f.clone()));
        }
    }
}

/// One horizontal bar: label, bar (`frac` of the space), value text. Clickable rows highlight
/// on hover and say what a click does.
fn bar_row(ui: &mut Ui, label: &str, frac: f64, text: &str, clickable: bool, pal: &Pal) -> egui::Response {
    let w = ui.available_width();
    let h = 26.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), if clickable { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov = clickable && resp.hovered();
        if hov {
            p.rect_filled(rect.expand2(vec2(4.0, 0.0)), 4.0, pal.hover);
        }
        let label_w = (w * 0.26).clamp(90.0, 170.0);
        let text_w = (w * 0.30).clamp(110.0, 190.0);
        let fg = if hov { pal.text } else { mix(pal.text, pal.dim, 0.15) };
        let lg = truncated(p, label, egui::FontId::proportional(13.0), fg, label_w - 8.0);
        p.galley(pos2(rect.left(), rect.center().y - lg.size().y / 2.0), lg, fg);
        let track = Rect::from_min_max(
            pos2(rect.left() + label_w, rect.center().y - 6.0),
            pos2(rect.right() - text_w, rect.center().y + 6.0),
        );
        if track.width() > 4.0 {
            p.rect_filled(track, 3.0, with_alpha(pal.text, 16));
            let fw = (track.width() * frac.clamp(0.0, 1.0) as f32).max(if frac > 0.0 { 3.0 } else { 0.0 });
            let fill = Rect::from_min_size(track.min, vec2(fw, track.height()));
            p.rect_filled(fill, 3.0, if hov { mix(pal.accent, pal.text, 0.2) } else { pal.accent });
        }
        let tg = truncated(p, text, egui::FontId::proportional(12.5), pal.dim, text_w - 10.0);
        p.galley(pos2(rect.right() - tg.size().x, rect.center().y - tg.size().y / 2.0), tg, pal.dim);
    }
    if clickable { resp.on_hover_text("Show these games") } else { resp }
}

/// One "Most played" row: rank, small cover, name with a thin bar, play time.
fn top_row(
    ui: &mut Ui,
    images: &mut crate::images::ImageCache,
    g: &crate::model::Game,
    rank: usize,
    secs: u64,
    max: u64,
    pal: &Pal,
) -> egui::Response {
    let w = ui.available_width();
    let h = 44.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        if hov {
            ui.painter().rect_filled(rect.expand2(vec2(4.0, 0.0)), 4.0, pal.hover);
        }
        let p = ui.painter();
        let rg = p.layout_no_wrap(rank.to_string(), egui::FontId::proportional(13.0), pal.dim);
        p.galley(pos2(rect.left() + 18.0 - rg.size().x, rect.center().y - rg.size().y / 2.0), rg, pal.dim);
        let cover = Rect::from_min_size(pos2(rect.left() + 28.0, rect.top() + 3.0), vec2(28.0, h - 6.0));
        let tex = g.art.cover.as_ref().and_then(|c| images.get(c, ImgSize::Icon));
        match tex {
            Some(t) => paint_cover(p, cover, &t, 3, Color32::WHITE, vec2(0.5, 0.25)),
            None => {
                p.rect_filled(cover, 3.0, name_tint(g.display_name(), pal.surface_alt));
            }
        }
        let x = cover.right() + 12.0;
        let tg = p.layout_no_wrap(hours(secs), egui::FontId::proportional(12.5), pal.dim);
        // A fixed column for the time, so the bars line up whatever the text.
        let name_w = rect.right() - x - tg.size().x.max(84.0) - 16.0;
        let fg = if hov { pal.text } else { mix(pal.text, pal.dim, 0.1) };
        let ng = truncated(p, g.display_name(), egui::FontId::proportional(13.5), fg, name_w);
        p.galley(pos2(x, rect.top() + 7.0), ng, fg);
        let track = Rect::from_min_size(pos2(x, rect.bottom() - 13.0), vec2(name_w.max(10.0), 4.0));
        p.rect_filled(track, 2.0, with_alpha(pal.text, 16));
        let fw = track.width() * (secs as f32 / max.max(1) as f32).clamp(0.0, 1.0);
        p.rect_filled(Rect::from_min_size(track.min, vec2(fw.max(2.0), 4.0)), 2.0, pal.accent);
        p.galley(pos2(rect.right() - tg.size().x, rect.center().y - tg.size().y / 2.0), tg, pal.dim);
    }
    resp.on_hover_text("Show this game")
}

/// A small segmented switch ("Whole library | Current filter"); returns the clicked option.
fn segmented(ui: &mut Ui, id: &str, labels: &[&str], cur: usize, pal: &Pal) -> Option<usize> {
    let font = egui::FontId::proportional(13.0);
    let gals: Vec<_> =
        labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), pal.text)).collect();
    let h = 26.0;
    let ws: Vec<f32> = gals.iter().map(|g| g.size().x + 24.0).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(ws.iter().sum(), h), Sense::hover());
    let mut out = None;
    let mut x = rect.left();
    let last = gals.len().saturating_sub(1);
    for (i, gal) in gals.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(ws[i], h));
        x += ws[i];
        let on = i == cur;
        let resp = ui.interact(r, ui.scope_id().with((id, i)), Sense::click());
        if resp.clicked() && !on {
            out = Some(i);
        }
        let rad = 13u8;
        let cr = egui::CornerRadius {
            nw: if i == 0 { rad } else { 0 },
            sw: if i == 0 { rad } else { 0 },
            ne: if i == last { rad } else { 0 },
            se: if i == last { rad } else { 0 },
        };
        let fill = if on {
            with_alpha(pal.accent, 160)
        } else if resp.hovered() {
            pal.hover
        } else {
            pal.surface_alt
        };
        let p = ui.painter();
        p.rect_filled(r, cr, fill);
        let col = if on { pal.text } else { pal.dim };
        p.galley_with_override_text_color(r.center() - gal.size() / 2.0, gal, col);
    }
    ui.painter().rect_stroke(
        rect,
        h / 2.0,
        egui::Stroke::new(1.0, with_alpha(pal.border, 200)),
        egui::StrokeKind::Inside,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Facet, SrcKey};
    use super::*;
    use crate::library::Library;
    use crate::model::{Game, Source};

    fn game(id: GameId, source: Source, installed: bool) -> Game {
        let mut g = Game::blank(&format!("G{id}"));
        g.id = id;
        g.source = source;
        g.installed = installed;
        g.playtime_secs = 3600 * id as u64;
        g
    }

    /// The numbers are kept while nothing they count changed, and worked out again on a new
    /// day: the play time bars move on at midnight.
    #[test]
    fn the_numbers_are_worked_out_again_on_a_new_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![game(1, Source::Steam, true)]);
        let mut ui = DesktopUi::new();
        ui.stats = Some(StatsPage::default());
        fn marked(ui: &mut DesktopUi) -> &mut Key {
            let (key, s) = ui.stats.as_mut().unwrap().cache.as_mut().unwrap();
            s.play.sessions = 99;
            key
        }
        assert_eq!(ui.stats_numbers(&st).play.sessions, 0);
        let today = crate::history::day_of(crate::model::now_unix(), crate::history::local);
        assert_eq!(marked(&mut ui).5, today);
        assert_eq!(ui.stats_numbers(&st).play.sessions, 99, "kept");
        marked(&mut ui).5 -= 1;
        assert_eq!(ui.stats_numbers(&st).play.sessions, 0, "yesterday's numbers");
    }

    #[test]
    fn clicks_show_the_games_they_stand_for() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library =
            Library::new(vec![game(1, Source::Steam, true), game(2, Source::Gog, true), game(3, Source::Steam, false)]);
        st.config.desktop.installed_only = true;
        st.config.desktop.preset = crate::config::QuickPreset::Installed;
        let mut ui = DesktopUi::new();
        ui.sync_filter(&st);
        // Current filter with Steam + GOG picked: a Steam bar narrows to Steam alone.
        ui.src_sel = vec![SrcKey::source(Source::Steam), SrcKey::source(Source::Gog)];
        ui.facet_sel[Facet::Completion.index()] = vec!["playing".into(), "beaten".into()];
        ui.stats_click(&mut st, Click::Filter(FilterValue::Source(SrcKey::source(Source::Steam))), true);
        ui.stats_click(&mut st, Click::Filter(FilterValue::Facet(Facet::Completion, "Beaten".into())), true);
        ui.apply_actions(&st.ctx().clone(), &mut st);
        assert_eq!(ui.src_sel, [SrcKey::source(Source::Steam)]);
        assert_eq!(ui.facet_sel[Facet::Completion.index()], ["beaten"]);
        // Whole library: the value alone, from every game (search and Library entry reset).
        ui.lib_sel = LibSel::Favorites;
        ui.filter.search = "g".into();
        ui.stats_click(&mut st, Click::Filter(FilterValue::Source(SrcKey::source(Source::Gog))), false);
        ui.apply_actions(&st.ctx().clone(), &mut st);
        assert_eq!(ui.lib_sel, LibSel::All);
        assert!(ui.filter.search.is_empty() && !ui.no_extra_filters());
        assert_eq!(ui.src_sel, [SrcKey::source(Source::Gog)]);
        assert!(ui.facet_sel.iter().all(Vec::is_empty));
        // Most played: an uninstalled game the top bar's Installed toggle hides → Not installed.
        ui.sync_filter(&st);
        ui.refresh_view_for(&st.library);
        ui.stats = Some(StatsPage::default());
        ui.stats_click(&mut st, Click::Game(3), false);
        assert!(ui.stats.is_none());
        assert_eq!(ui.lib_sel, LibSel::NotInstalled);
        ui.sync_filter(&st);
        ui.refresh_view_for(&st.library);
        assert!(ui.view.iter().any(|&i| st.library.games[i].id == 3), "now in view");
    }

    /// A game outside the view is brought into it, never under a LIBRARY entry the user took
    /// out of the sidebar: All games instead, with the Installed preset lifted where it would
    /// still leave the game out. A hidden game with no place in the list (Hidden taken out,
    /// hidden games kept out of the library) leaves the list and the settings as they are;
    /// it is still selected, so its game page shows it.
    #[test]
    fn a_game_click_skips_entries_taken_out_of_the_sidebar() {
        use crate::config::QuickPreset;
        /// Click game `id` from Favourites under the Installed preset: is it then in view?
        fn click(ui: &mut DesktopUi, st: &mut AppState, id: GameId) -> bool {
            st.config.desktop.preset = QuickPreset::Installed;
            st.config.desktop.installed_only = true;
            ui.set_lib_sel(LibSel::Favorites);
            ui.sync_filter(st);
            ui.refresh_view_for(&st.library);
            ui.stats_click(st, Click::Game(id), false);
            ui.apply_actions(&st.ctx().clone(), st);
            assert_eq!(ui.selected, Some(id), "game {id} selected");
            ui.sync_filter(st);
            ui.refresh_view_for(&st.library);
            ui.view.iter().any(|&i| st.library.games[i].id == id)
        }
        let hide = |mut g: Game| {
            g.hidden = true;
            g
        };
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![
            game(1, Source::Steam, true),
            hide(game(2, Source::Gog, true)),
            game(3, Source::Steam, false),
            hide(game(4, Source::Gog, false)),
        ]);
        st.config.desktop.sidebar.set_entry("notinstalled", false);
        st.config.desktop.sidebar.set_entry("hidden", false);
        let mut ui = DesktopUi::new();
        let preset = |st: &AppState| st.config.desktop.preset;

        // Not installed is out: All games, and Show: All so the Installed preset lets it in.
        assert!(click(&mut ui, &mut st, 3));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::All, QuickPreset::All));
        // Hidden is out and hidden games stay out of the library: nothing changes.
        for id in [2, 4] {
            assert!(!click(&mut ui, &mut st, id), "game {id}");
            assert_eq!((ui.lib_sel, preset(&st)), (LibSel::Favorites, QuickPreset::Installed), "game {id}");
            assert!(!st.config.desktop.show_hidden);
        }
        // With hidden games in the library, All games has them.
        st.config.desktop.show_hidden = true;
        assert!(click(&mut ui, &mut st, 2));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::All, QuickPreset::Installed));
        assert!(click(&mut ui, &mut st, 4));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::All, QuickPreset::All));
        st.config.desktop.show_hidden = false;

        // With the entries shown, the click goes there.
        st.config.desktop.sidebar = Default::default();
        assert!(click(&mut ui, &mut st, 3));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::NotInstalled, QuickPreset::Installed));
        assert!(click(&mut ui, &mut st, 2));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::Hidden, QuickPreset::Installed));
        assert!(click(&mut ui, &mut st, 4));
        assert_eq!((ui.lib_sel, preset(&st)), (LibSel::Hidden, QuickPreset::All));
    }

    /// Show: Favourites, Recent and Most played leave a game out as Installed does, and a click
    /// on it lifts them the same way. A game the preset keeps, left out only by the search,
    /// keeps the preset: the search is cleared instead.
    #[test]
    fn a_game_click_lifts_any_show_preset_that_leaves_it_out() {
        use crate::config::QuickPreset;
        /// Click game `id` under preset `p` and search `search` (it is out of view then): is it
        /// in view after the click?
        fn click(ui: &mut DesktopUi, st: &mut AppState, id: GameId, p: QuickPreset, search: &str) -> bool {
            let in_view = |ui: &DesktopUi, st: &AppState| ui.view.iter().any(|&i| st.library.games[i].id == id);
            ui.set_preset(&mut st.config.desktop, p);
            ui.set_lib_sel(LibSel::All);
            ui.filter.search = search.into();
            ui.sync_filter(st);
            ui.refresh_view_for(&st.library);
            assert!(!in_view(ui, st), "game {id} out of view under {p:?}");
            ui.stats_click(st, Click::Game(id), false);
            ui.apply_actions(&st.ctx().clone(), st);
            ui.sync_filter(st);
            ui.refresh_view_for(&st.library);
            in_view(ui, st)
        }
        let mut kept = game(1, Source::Steam, true);
        kept.favorite = true;
        kept.last_played = Some(1_700_000_000);
        let mut left_out = game(2, Source::Steam, true);
        left_out.playtime_secs = 0;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![kept, left_out]);
        let mut ui = DesktopUi::new();
        for p in [QuickPreset::Favorites, QuickPreset::Recent, QuickPreset::MostPlayed] {
            assert!(click(&mut ui, &mut st, 2, p, ""), "{p:?}");
            assert_eq!(st.config.desktop.preset, QuickPreset::All, "{p:?}");
            assert!(click(&mut ui, &mut st, 1, p, "no such game"), "{p:?}");
            assert_eq!(st.config.desktop.preset, p);
            assert!(ui.filter.search.is_empty(), "{p:?}");
        }
    }

    /// "Current filter" counts what the games view shows, the top bar's Show: preset included.
    #[test]
    fn the_current_filter_follows_the_show_preset() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut never = game(3, Source::Gog, true);
        never.playtime_secs = 0;
        st.library = Library::new(vec![game(1, Source::Steam, true), game(2, Source::Gog, false), never]);
        st.config.desktop.preset = QuickPreset::MostPlayed;
        let mut ui = DesktopUi::new();
        ui.sync_filter(&st);
        ui.refresh_view_for(&st.library);
        ui.stats = Some(StatsPage { filtered: true, ..Default::default() });
        assert!(!ui.nothing_filtered());
        assert_eq!(ui.filter_summary(), "Most played");
        let shown = ui.filtered_indices(&st.library, true);
        assert_eq!(shown, ui.view, "the games the view shows");
        assert_eq!(shown.len(), 2, "the never-played game is left out");
        let before = ui.filter_fingerprint();
        st.config.desktop.preset = QuickPreset::All;
        ui.sync_filter(&st);
        assert_ne!(ui.filter_fingerprint(), before, "a preset change counts again");
        assert!(ui.nothing_filtered());
    }
}
