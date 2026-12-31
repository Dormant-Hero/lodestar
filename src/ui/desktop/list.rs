//! List view (sortable table) and the compact list used by the Details view. Both virtualised.

use super::grouping::{Blocks, Shown, Span, run_of};
use super::targets::Target;
use super::{Action, DesktopUi, Pal, game_menu, multi_menu};
use crate::app::AppState;
use crate::config::SortBy;
use crate::images::{ImageCache, ImgSize};
use crate::model::{Game, format_last_played, format_playtime};
use crate::ui::widgets::{Icon, mix, name_tint, paint_contain, paint_cover, paint_icon, star, truncated};
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

/// Content y range that shows row `p` (with its group header when it is the group's first),
/// `margin` around it.
fn row_range(b: &Blocks, spans: &[Span], n: usize, p: usize, row_h: f32, margin: f32) -> (f32, f32) {
    let (_, y) = b.item_pos(p);
    let first = run_of(spans, n, p).0 == p;
    (y - margin - if first { b.header_h } else { 0.0 }, y + row_h + margin)
}

/// Widget id of a row; `group` keeps the copies of a game shown in several groups apart.
fn row_id(ui: &Ui, base: (&str, crate::model::GameId), group: Option<&str>) -> egui::Id {
    let id = ui.scope_id().with(base);
    group.map_or(id, |k| id.with(k))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Col {
    Icon,
    Name,
    Source,
    /// Device icon + short name ("PS2", "Windows").
    Platform,
    Playtime,
    LastPlayed,
    /// "31 / 54" with a bar (only while the library shows achievement counts).
    Achievements,
    /// The value of a sort no other column shows (Release date, Install size …).
    Value,
    Installed,
}

impl Col {
    fn label(self) -> &'static str {
        match self {
            Col::Icon => "",
            Col::Name => "Name",
            Col::Source => "Source",
            Col::Platform => "Platform",
            Col::Playtime => "Play time",
            Col::LastPlayed => "Last played",
            Col::Achievements => "Achievements",
            Col::Value => "",
            Col::Installed => "Installed",
        }
    }
    fn sort(self) -> Option<SortBy> {
        match self {
            Col::Name => Some(SortBy::Name),
            Col::Source => Some(SortBy::Source),
            Col::Playtime => Some(SortBy::Playtime),
            Col::LastPlayed => Some(SortBy::LastPlayed),
            Col::Achievements => Some(SortBy::Achievements),
            _ => None,
        }
    }
}

/// Visible columns and their x-ranges for a table width (pure; the name column takes the slack).
/// When the table is narrow, the least important columns are dropped (Installed, then
/// Achievements, Last played, Playtime, Platform, Source) instead of overflowing past the panel
/// edge; the column of the sort in use goes last, so the order shown stays explained.
#[derive(Clone, Copy, Debug)]
struct Columns {
    cols: [(Col, f32, f32); 9],
    n: usize,
}

impl Columns {
    fn iter(&self) -> impl Iterator<Item = (Col, f32, f32)> + '_ {
        self.cols[..self.n].iter().copied()
    }
}

const MIN_NAME_W: f32 = 200.0;

/// Width of the Achievements column.
const ACH_W: f32 = 104.0;

/// `achievements`: the library shows achievement counts (the column is there). `sort`: the
/// sort in use.
fn columns(w: f32, achievements: bool, sort: SortBy) -> Columns {
    // In display order.
    let mut all = vec![
        (Col::Icon, 40.0),
        (Col::Name, 0.0),
        (Col::Source, 110.0),
        (Col::Platform, 110.0),
        (Col::Playtime, 110.0),
        (Col::LastPlayed, 130.0),
    ];
    if achievements {
        all.push((Col::Achievements, ACH_W));
    }
    if value_column(sort, achievements) {
        let paths = matches!(sort, SortBy::InstallFolder | SortBy::RomPath);
        all.push((Col::Value, if paths { 200.0 } else { 130.0 }));
    }
    all.push((Col::Installed, 90.0));
    // The drop order: Installed first (an uninstalled game's row is dimmed anyway), then from
    // the end of the list, the sort's column last. Icon and Name always stay.
    let mut drops: Vec<Col> = all.iter().map(|c| c.0).filter(|&c| c != Col::Icon && c != Col::Name).rev().collect();
    drops.sort_by_key(|&c| (c != Col::Installed, col_sort(c, sort) == Some(sort)));
    let pad = 16.0;
    let (all, drops) = (&all, &drops);
    let kept = |dropped: usize| all.iter().copied().filter(move |c| !drops[..dropped].contains(&c.0));
    let fixed = |dropped: usize| kept(dropped).map(|c| c.1).sum::<f32>();
    let mut dropped = 0;
    while dropped < drops.len() && w - fixed(dropped) - pad < MIN_NAME_W {
        dropped += 1;
    }
    let name_w = (w - fixed(dropped) - pad).max(140.0);
    let mut cols = [(Col::Icon, 0.0, 0.0); 9];
    let mut x = 8.0;
    let mut n = 0;
    for (c, cw) in kept(dropped) {
        let cw = if c == Col::Name { name_w } else { cw };
        cols[n] = (c, x, x + cw);
        x += cw;
        n += 1;
    }
    Columns { cols, n }
}

/// The sort has no column of its own (with `achievements`: the library shows achievement
/// counts, so Achievements has one).
fn value_column(sort: SortBy, achievements: bool) -> bool {
    match sort {
        SortBy::Name | SortBy::Source | SortBy::Playtime | SortBy::LastPlayed => false,
        SortBy::Achievements => !achievements,
        _ => true,
    }
}

/// The sort a click on column `c` picks (`sort`: the one in use, which the Value column shows).
fn col_sort(c: Col, sort: SortBy) -> Option<SortBy> {
    if c == Col::Value { Some(sort) } else { c.sort() }
}

/// A header is drawn lit when its column is the sort in use, or under the pointer when a click
/// on it sorts (not Platform or Installed, nor any while the sort is locked).
fn header_lit(c: Col, sort: SortBy, locked: bool, hovered: bool) -> bool {
    let Some(s) = col_sort(c, sort) else { return false };
    s == sort || (hovered && !locked)
}

/// The Value column's header for `sort`.
fn value_label(sort: SortBy) -> &'static str {
    match sort {
        SortBy::Added => "Added",
        SortBy::Modified => "Modified",
        SortBy::ReleaseYear => "Released",
        _ => sort.label(),
    }
}

/// The Value column's text: what `sort` orders `g` by, as people read it ("—" for nothing).
fn value_text(lib: &crate::library::Library, g: &Game, sort: SortBy) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let none = || "—".to_string();
    match sort {
        SortBy::Added => g.added_here().map_or_else(none, |t| format_last_played(Some(t))),
        SortBy::Modified => g.modified.or(g.added_here()).map_or_else(none, |t| format_last_played(Some(t))),
        SortBy::ReleaseYear => match crate::library::release_key(g) {
            Some((y, 0, _)) => y.to_string(),
            Some((y, m, 0)) => format!("{} {y}", MONTHS[m as usize - 1]),
            Some((y, m, d)) => format!("{d} {} {y}", MONTHS[m as usize - 1]),
            None => none(),
        },
        SortBy::PlayCount if g.total_count() > 0 => g.total_count().to_string(),
        SortBy::InstallSize => g.size_bytes.map_or_else(none, super::details::format_size),
        SortBy::UserScore => match g.user_stars() {
            Some(1) => "1 star".into(),
            Some(n) => format!("{n} stars"),
            None => none(),
        },
        SortBy::Completion => g.completion().map_or_else(none, |c| c.label().to_string()),
        SortBy::InstallFolder => g.install_dir.as_ref().map_or_else(none, |p| p.display().to_string()),
        SortBy::RomPath => {
            g.emu.as_ref().and_then(|e| e.rom.file_name()).map_or_else(none, |f| f.to_string_lossy().into_owned())
        }
        SortBy::Achievements => match lib.achievements.get(&g.id) {
            Some(&(u, t)) if t > 0 => format!("{} / {t}", u.min(t)),
            _ => none(),
        },
        _ => none(),
    }
}

impl DesktopUi {
    /// Draw the group headers in the viewport and return its rows: (position, index within
    /// its group, content y, group key). The key goes into the row's widget id: a game shown
    /// in several groups is one widget per group (egui keeps only the last rect of an id).
    fn visible_rows(
        &mut self,
        ui: &mut Ui,
        st: &mut AppState,
        b: &Blocks,
        spans: &[Span],
        (vp, origin, w): (Rect, egui::Pos2, f32),
    ) -> Vec<(usize, usize, f32, Option<usize>)> {
        let mut rows = vec![];
        for (bi, rs) in b.visible(vp.min.y, vp.max.y) {
            let (span, start, _, top) = b.blocks[bi];
            if let Some(si) = span
                && top + b.header_h >= vp.min.y
            {
                let hr = Rect::from_min_size(origin + vec2(0.0, top), vec2(w, b.header_h));
                self.group_header(ui, st, hr, &spans[si]);
            }
            for r in rs {
                rows.push((start + r, r, top + b.header_h + r as f32 * b.row_h, span));
            }
        }
        self.first_shown = rows.first().map(|r| r.0);
        rows
    }

    /// The List view. `top_inset`: the column header goes that much lower, so neither the
    /// header nor the rows are ever under a bar drawn over the top.
    pub(super) fn list_view(&mut self, ui: &mut Ui, st: &mut AppState, shown: &Shown, top_inset: f32) {
        let (view, items, spans) = (shown.view, shown.items, shown.spans);
        self.note_input(ui);
        let pal = self.pal;
        let full = ui.available_rect_before_wrap();
        // The library's achievement counts (the column shows while there are any to show).
        let counts = st.achievements.counts().clone();
        let sort = self.effective_sort(&st.config.desktop).0;
        let cols = columns(full.width(), !counts.is_empty(), sort);
        // Rows start right under the header (no item spacing between them).
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(top_inset);
        self.list_header(ui, st, &cols, full.width());

        let running = crate::ui::launching::running_game(st);
        let sel_pos = self.sel_pos;
        let row_look = super::style::RowLook::of(&st.desktop_theme.file.desktop, &pal);
        let (to_top, scroll_to) = self.take_scroll();
        let stripe = self.fills.stripe;
        let row_h = self.sizes.rows.row_h;
        let b = Blocks::new(spans, items.len(), 1, row_h, self.sizes.rows.group_h, (0.0, 0.0));
        let content_h = b.total_h;
        let range = if to_top {
            Some((0.0, 0.0))
        } else {
            sel_pos.filter(|_| scroll_to).map(|p| row_range(&b, spans, items.len(), p, row_h, 0.0))
        };
        let area = egui::ScrollArea::vertical().id_salt("ls_list").auto_shrink([false, false]);
        let out = self.list_keep.apply(area, ui.available_height(), range, content_h).show_viewport(ui, |ui, vp| {
            let w = ui.available_width();
            let (content, _) = ui.allocate_exact_size(vec2(w, content_h), Sense::hover());
            self.page_rows = ((vp.height() / row_h) as usize).max(1);
            let rows = self.visible_rows(ui, st, &b, spans, (vp, content.min, w));
            for (pos, local, y, span) in rows {
                let Some(g) = items.get(pos).map(|&i| &st.library.games[i]) else { continue };
                let rect = Rect::from_min_size(content.min + vec2(0.0, y), vec2(w, row_h));
                self.targets.record_shown(Target::Item(pos), rect, ui.clip_rect());
                let resp = ui.interact(
                    rect,
                    row_id(ui, ("ls_row", g.id), span.map(|si| spans[si].key.as_str())),
                    Sense::click_and_drag(),
                );
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(super::explorer::colls::drag_ids(self, &st.library, view, g.id));
                }
                let selected = sel_pos == Some(pos) || self.in_multi(g.id);
                let p = ui.painter();
                if selected {
                    row_look.paint_selected(p, rect, 0);
                    if self.multi.len() > 1 && sel_pos == Some(pos) {
                        // The focused game of a multi-selection (shown in the details).
                        p.rect_stroke(
                            rect.shrink(1.0),
                            0.0,
                            egui::Stroke::new(1.5, pal.selection),
                            egui::StrokeKind::Inside,
                        );
                    }
                } else if resp.hovered() {
                    p.rect_filled(rect, 0.0, pal.hover);
                } else if local % 2 == 1 {
                    p.rect_filled(rect, 0.0, stripe);
                }
                for (c, x0, x1) in cols.iter() {
                    let cell = Rect::from_x_y_ranges(rect.left() + x0..=rect.left() + x1, rect.y_range());
                    let ach = if c == Col::Achievements { counts.get(&g.id).copied() } else { None };
                    let value = if c == Col::Value { value_text(&st.library, g, sort) } else { String::new() };
                    let saved =
                        c == Col::Name && crate::saves_app::mark_of(&st.saves, &st.config.save_backups, g).is_some();
                    paint_cell(p, &mut st.images, g, (c, &value, saved), cell, &pal, ach);
                }
                if running == Some(g.id) {
                    p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, row_h)), 0.0, pal.accent);
                }
                self.row_clicks(ui, st, &resp, g, pos, view);
            }
        });
        self.note_offset(out.state.clamped_offset().y);
        if self.list_keep.update(out.state.clamped_offset().y, out.inner_rect.height()) {
            self.keep_in_view();
            ui.ctx().request_repaint();
        }
    }

    /// The column headers: a click sorts by that column (again: reverses), the sorted one
    /// shows the direction.
    fn list_header(&mut self, ui: &mut Ui, st: &mut AppState, cols: &Columns, full_w: f32) {
        let pal = self.pal;
        let (hrect, _) = ui.allocate_exact_size(vec2(full_w, self.sizes.rows.header_h), Sense::hover());
        ui.painter().rect_filled(hrect, 0.0, self.fills.header);
        ui.painter().hline(hrect.x_range(), hrect.bottom() - 0.5, egui::Stroke::new(1.0, pal.border));
        let (eff_sort, eff_rev, locked) = self.effective_sort(&st.config.desktop);
        let locked_tip = self.sort_lock_tip(&st.config.desktop);
        let cfg = &mut st.config.desktop;
        let mut sort_changed = false;
        for (c, x0, x1) in cols.iter() {
            if c == Col::Icon {
                continue;
            }
            let r = Rect::from_x_y_ranges(hrect.left() + x0..=hrect.left() + x1, hrect.y_range());
            let resp = ui.interact(
                r,
                ui.scope_id().with(("ls_hdr", c as u8)),
                if col_sort(c, eff_sort).is_some() && !locked { Sense::click() } else { Sense::hover() },
            );
            let active = col_sort(c, eff_sort) == Some(eff_sort);
            let color = if header_lit(c, eff_sort, locked, resp.hovered()) { pal.text } else { pal.dim };
            let label = if c == Col::Value { value_label(eff_sort) } else { c.label() };
            let g = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(12.5), color);
            let ty = r.center().y - g.size().y / 2.0;
            let gw = g.size().x;
            ui.painter().galley(pos2(r.left() + 6.0, ty), g, color);
            if active {
                let ir = Rect::from_min_size(pos2(r.left() + 10.0 + gw, r.center().y - 7.0), vec2(14.0, 14.0));
                paint_icon(ui.painter(), ir, if eff_rev { Icon::SortDesc } else { Icon::SortAsc }, pal.selection);
            }
            if locked && col_sort(c, eff_sort).is_some() {
                resp.on_hover_text(locked_tip);
            } else if resp.clicked()
                && let Some(s) = col_sort(c, eff_sort)
            {
                if cfg.sort == s {
                    cfg.sort_descending = !cfg.sort_descending;
                } else {
                    cfg.sort = s;
                    cfg.sort_descending = false;
                }
                sort_changed = true;
            }
        }
        if sort_changed {
            self.mark_config_dirty();
        }
    }

    /// A row's clicks (select, Ctrl / Shift, double-click plays) and its right-click menu.
    fn row_clicks(&mut self, ui: &Ui, st: &AppState, resp: &egui::Response, g: &Game, pos: usize, view: &[usize]) {
        let pal = self.pal;
        let running = crate::ui::launching::running_game(st);
        let paused = running.filter(|&r| crate::ui::launching::is_paused(st, r));
        let in_multi = self.in_multi(g.id);
        if resp.clicked() {
            self.note_click(pos);
            self.push(Self::click_action(ui, g.id));
        } else if resp.secondary_clicked() && !in_multi {
            self.note_click(pos);
            self.push(Action::Select(g.id));
        }
        if resp.double_clicked() {
            self.push(Action::Play(g.id));
        }
        let caps = self.caps_for(g.id).cloned();
        let mut acts = vec![];
        let n_multi = if in_multi { self.multi.len() } else { 0 };
        let cur = self.coll_sel;
        self.game_menu_popup(resp, pos).show(|ui| {
            if n_multi > 1 {
                let ids = self.multi_ids_in(&st.library, view);
                multi_menu(ui, &st.library, &ids, cur, &pal, &mut acts)
            } else {
                let colls = (&st.library, cur);
                game_menu(ui, g, running == Some(g.id), paused == Some(g.id), caps.as_ref(), colls, &pal, &mut acts)
            }
        });
        self.actions.extend(acts);
    }

    /// Compact list (icon + name) for the Details view's left side. `top_inset`: the first row
    /// starts that much lower inside the scrolled content, so the rows scroll under a bar drawn
    /// over their top, and a selection brought into view is kept out from under that band.
    pub(super) fn compact_list(&mut self, ui: &mut Ui, st: &mut AppState, shown: &Shown, top_inset: f32) {
        let (view, items, spans) = (shown.view, shown.items, shown.spans);
        self.note_input(ui);
        let pal = self.pal;
        let running = crate::ui::launching::running_game(st);
        let paused = running.filter(|&r| crate::ui::launching::is_paused(st, r));
        let sel_pos = self.sel_pos;
        let row_look = super::style::RowLook::of(&st.desktop_theme.file.desktop, &pal);
        let (to_top, scroll_to) = self.take_scroll();
        let row_h = self.sizes.rows.compact_row_h;
        let b = Blocks::new(spans, items.len(), 1, row_h, self.sizes.rows.compact_group_h, (6.0 + top_inset, 6.0));
        let content_h = b.total_h;
        let range = if to_top {
            Some((0.0, 0.0))
        } else {
            sel_pos.filter(|_| scroll_to).map(|p| {
                let (top, bottom) = row_range(&b, spans, items.len(), p, row_h, 6.0);
                (top - top_inset, bottom)
            })
        };
        let area = egui::ScrollArea::vertical().id_salt("ls_compact").auto_shrink([false, false]);
        let out = self.compact_keep.apply(area, ui.available_height(), range, content_h).show_viewport(ui, |ui, vp| {
            let w = ui.available_width();
            let (content, _) = ui.allocate_exact_size(vec2(w, content_h), Sense::hover());
            self.page_rows = ((vp.height() / row_h) as usize).max(1);
            let rows = self.visible_rows(ui, st, &b, spans, (vp, content.min, w));
            // What a bar drawn over the band at the top leaves in view.
            let seen = ui.clip_rect().with_min_y(ui.clip_rect().min.y + top_inset);
            for (pos, _, y, span) in rows {
                let Some(g) = items.get(pos).map(|&i| &st.library.games[i]) else { continue };
                let rect = Rect::from_min_size(content.min + vec2(0.0, y), vec2(w, row_h));
                self.targets.record_shown(Target::Item(pos), rect, seen);
                let resp = ui.interact(
                    rect,
                    row_id(ui, ("ls_crow", g.id), span.map(|si| spans[si].key.as_str())),
                    Sense::click_and_drag(),
                );
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(super::explorer::colls::drag_ids(self, &st.library, view, g.id));
                }
                let selected = sel_pos == Some(pos) || self.in_multi(g.id);
                let p = ui.painter();
                let inner = rect.shrink2(vec2(6.0, 1.0));
                if selected {
                    row_look.paint_selected(p, inner, 4);
                    if self.multi.len() > 1 && sel_pos == Some(pos) {
                        // The focused game of a multi-selection (shown in the details).
                        p.rect_stroke(inner, 4.0, egui::Stroke::new(1.5, pal.selection), egui::StrokeKind::Inside);
                    }
                } else if resp.hovered() {
                    p.rect_filled(inner, 4.0, pal.hover);
                }
                let ir = Rect::from_min_size(pos2(inner.left() + 6.0, inner.center().y - 11.0), vec2(22.0, 22.0));
                paint_small_icon(p, &mut st.images, g, ir, &pal, !g.installed);
                let fg = row_look.text_for(selected, g.installed);
                // Consoles get their device icon at the right (PC games, the usual case,
                // stay unmarked). A favourite's star follows its name, so the icons line up
                // down the list.
                let console = g.emu.as_ref().and_then(|e| crate::emulation::platforms::by_id(&e.platform));
                let right_pad = 6.0 + if console.is_some() { 22.0 } else { 0.0 };
                if let Some(pl) = console {
                    let ir = Rect::from_center_size(pos2(inner.right() - 16.0, inner.center().y), vec2(16.0, 16.0));
                    crate::ui::platform_icons::paint(
                        p,
                        ir,
                        crate::ui::platform_icons::shape_for(pl.id),
                        mix(pal.dim, pal.bg, 0.1),
                    );
                }
                let saved = crate::saves_app::mark_of(&st.saves, &st.config.save_backups, g).is_some();
                let gal = truncated(
                    p,
                    g.display_name(),
                    egui::FontId::proportional(13.5),
                    fg,
                    inner.right()
                        - ir.right()
                        - 10.0
                        - right_pad
                        - if g.favorite { 18.0 } else { 0.0 }
                        - if saved { 18.0 } else { 0.0 },
                );
                let mut star_x = ir.right() + 9.0 + gal.size().x + 9.0;
                p.galley(pos2(ir.right() + 9.0, inner.center().y - gal.size().y / 2.0), gal, fg);
                if g.favorite {
                    star(p, pos2(star_x, inner.center().y), 5.5, pal.fav);
                    star_x += 16.0;
                }
                if saved {
                    saved_mark(p, pos2(star_x, inner.center().y), &pal);
                }
                if running == Some(g.id) {
                    p.rect_filled(
                        Rect::from_min_size(inner.min + vec2(0.0, 6.0), vec2(3.0, row_h - 14.0)),
                        1.5,
                        pal.accent,
                    );
                }
                let in_multi = self.in_multi(g.id);
                if resp.clicked() {
                    self.note_click(pos);
                    self.push(Self::click_action(ui, g.id));
                } else if resp.secondary_clicked() && !in_multi {
                    self.note_click(pos);
                    self.push(Action::Select(g.id));
                }
                if resp.double_clicked() {
                    self.push(Action::Play(g.id));
                }
                let caps = self.caps_for(g.id).cloned();
                let mut acts = vec![];
                let n_multi = if in_multi { self.multi.len() } else { 0 };
                let cur = self.coll_sel;
                self.game_menu_popup(&resp, pos).show(|ui| {
                    if n_multi > 1 {
                        let ids = self.multi_ids_in(&st.library, view);
                        multi_menu(ui, &st.library, &ids, cur, &pal, &mut acts)
                    } else {
                        let colls = (&st.library, cur);
                        game_menu(
                            ui,
                            g,
                            running == Some(g.id),
                            paused == Some(g.id),
                            caps.as_ref(),
                            colls,
                            &pal,
                            &mut acts,
                        )
                    }
                });
                self.actions.extend(acts);
            }
        });
        self.note_offset(out.state.clamped_offset().y);
        if self.compact_keep.update(out.state.clamped_offset().y, out.inner_rect.height()) {
            self.keep_in_view();
            ui.ctx().request_repaint();
        }
    }
}

/// The quiet mark after a game's name: its saves are backed up (centred at `c`).
fn saved_mark(p: &egui::Painter, c: egui::Pos2, pal: &Pal) {
    let r = Rect::from_center_size(c + vec2(1.0, 0.0), vec2(13.0, 13.0));
    crate::ui::widgets::paint_icon(p, r, crate::ui::widgets::Icon::SavedCheck, mix(pal.dim, pal.bg, 0.15));
}

/// Small square icon: the game's icon, else a cropped cover, else a tinted initial.
pub(crate) fn paint_small_icon(p: &egui::Painter, images: &mut ImageCache, g: &Game, rect: Rect, pal: &Pal, dim: bool) {
    let tint = if dim { Color32::from_gray(130) } else { Color32::WHITE };
    if let Some(icon) = &g.art.icon
        && let Some(tex) = images.get(icon, ImgSize::Icon)
    {
        paint_contain(p, rect, &tex, tint, vec2(0.5, 0.5));
        return;
    }
    if let Some(cover) = &g.art.cover
        && let Some(tex) = images.get(cover, ImgSize::Icon)
    {
        paint_cover(p, rect, &tex, 3, tint, vec2(0.5, 0.25));
        return;
    }
    let base = name_tint(g.display_name(), pal.surface_alt);
    p.rect_filled(rect, 4.0, if dim { mix(base, pal.bg, 0.4) } else { base });
    let initial: String =
        g.display_name().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let gal = p.layout_no_wrap(initial, egui::FontId::proportional(rect.height() * 0.55), pal.text);
    p.galley(rect.center() - gal.size() / 2.0, gal, pal.text);
}

/// One cell of a game's row (dimmed when the game isn't installed).
fn paint_cell(
    p: &egui::Painter,
    images: &mut ImageCache,
    g: &Game,
    (c, value, saved): (Col, &str, bool),
    cell: Rect,
    pal: &Pal,
    achievements: Option<(u32, u32)>,
) {
    let dimmed = !g.installed;
    let fg = if dimmed { pal.dim } else { pal.text };
    match c {
        Col::Icon => {
            let ir = Rect::from_center_size(cell.center(), vec2(24.0, 24.0));
            paint_small_icon(p, images, g, ir, pal, dimmed);
        }
        Col::Name => {
            let mut x = cell.left() + 6.0;
            let maxw = cell.width() - 12.0 - if g.favorite { 18.0 } else { 0.0 } - if saved { 18.0 } else { 0.0 };
            let gal = truncated(p, g.display_name(), egui::FontId::proportional(14.0), fg, maxw);
            let gw = gal.size().x;
            p.galley(pos2(x, cell.center().y - gal.size().y / 2.0), gal, fg);
            x += gw + 10.0;
            if g.favorite {
                star(p, pos2(x, cell.center().y), 6.0, pal.fav);
                x += 17.0;
            }
            if saved {
                saved_mark(p, pos2(x, cell.center().y), pal);
            }
        }
        Col::Platform => {
            if let Some(pl) = crate::ui::platform_icons::platform_of(g) {
                let color = if dimmed { mix(pal.dim, pal.bg, 0.2) } else { pal.dim };
                let ir = Rect::from_center_size(pos2(cell.left() + 14.0, cell.center().y), vec2(16.0, 16.0));
                crate::ui::platform_icons::paint(p, ir, crate::ui::platform_icons::shape_for(pl.id), color);
                let gal = truncated(p, pl.short, egui::FontId::proportional(13.0), color, cell.width() - 34.0);
                p.galley(pos2(cell.left() + 28.0, cell.center().y - gal.size().y / 2.0), gal, color);
            }
        }
        Col::Achievements => {
            let Some((n, total)) = achievements else { return };
            let color = if dimmed { mix(pal.dim, pal.bg, 0.2) } else { pal.text };
            let text = format!("{} / {total}", n.min(total));
            let gal = truncated(p, &text, egui::FontId::proportional(12.5), color, cell.width() - 12.0);
            let top = cell.center().y - (gal.size().y + 6.0) / 2.0;
            p.galley(pos2(cell.left() + 6.0, top), gal.clone(), color);
            let track = Rect::from_min_size(
                pos2(cell.left() + 6.0, top + gal.size().y + 3.0),
                vec2((cell.width() - 30.0).max(20.0), 3.0),
            );
            p.rect_filled(track, 1.5, mix(pal.border, pal.bg, 0.2));
            let f = crate::achievements::summary::fraction((n, total));
            if f > 0.0 {
                let fill = Rect::from_min_size(track.min, vec2((track.width() * f).max(3.0), 3.0));
                p.rect_filled(fill, 1.5, if dimmed { mix(pal.accent, pal.bg, 0.4) } else { pal.accent });
            }
        }
        Col::Installed => {
            if g.installed {
                let ir = Rect::from_center_size(pos2(cell.left() + 16.0, cell.center().y), vec2(14.0, 14.0));
                paint_icon(p, ir, Icon::Check, mix(pal.accent, pal.text, 0.3));
            } else {
                let gal = truncated(p, "—", egui::FontId::proportional(13.0), pal.dim, cell.width());
                p.galley(pos2(cell.left() + 12.0, cell.center().y - gal.size().y / 2.0), gal, pal.dim);
            }
        }
        _ => {
            let text = match c {
                Col::Source => g.source_name().to_string(),
                Col::Playtime => format_playtime(g.total_secs()),
                Col::LastPlayed => format_last_played(g.last_played_anywhere()),
                Col::Value => value.to_string(),
                _ => String::new(),
            };
            let color = if dimmed { mix(pal.dim, pal.bg, 0.2) } else { pal.dim };
            // An add-on game's source leads with its add-on's icon, like a console in Platform.
            let mut x = cell.left() + 6.0;
            if c == Col::Source
                && let Some(icon) = crate::ui::addon_icons::of_game(g)
            {
                let ir = Rect::from_center_size(pos2(cell.left() + 14.0, cell.center().y), vec2(16.0, 16.0));
                if crate::ui::addon_icons::paint(p, ir, &icon, if dimmed { 150 } else { 255 }) {
                    x = cell.left() + 28.0;
                }
            }
            let gal = truncated(p, &text, egui::FontId::proportional(13.0), color, cell.right() - 6.0 - x);
            p.galley(pos2(x, cell.center().y - gal.size().y / 2.0), gal, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Col, MIN_NAME_W, columns};
    use crate::config::SortBy;

    #[test]
    fn columns_are_contiguous_and_name_flexes() {
        let c = columns(1100.0, false, SortBy::Name);
        assert_eq!(c.n, 7, "all columns fit at 1100 px");
        let v: Vec<_> = c.iter().collect();
        for w in v.windows(2) {
            assert_eq!(w[0].2, w[1].1);
        }
        let name = v.iter().find(|c| c.0 == Col::Name).unwrap();
        assert!(name.2 - name.1 > 400.0);
    }

    #[test]
    fn narrow_tables_drop_columns_instead_of_overflowing() {
        for w in [700.0, 560.0, 420.0, 330.0] {
            let c = columns(w, false, SortBy::Name);
            let last = c.iter().last().unwrap();
            assert!(last.2 <= w, "width {w}: columns end at {}", last.2);
            let name = c.iter().find(|c| c.0 == Col::Name).unwrap();
            assert!(name.2 - name.1 >= MIN_NAME_W - 0.5, "width {w}");
        }
        // Drop order: Installed goes first, Source last.
        let c = columns(600.0, false, SortBy::Name);
        assert!(c.iter().all(|c| c.0 != Col::Installed));
        assert!(c.iter().any(|c| c.0 == Col::Source));
        // Never fewer than icon + name, even when absurdly narrow.
        let tiny = columns(100.0, false, SortBy::Name);
        assert_eq!(tiny.n, 2);
        assert!(tiny.iter().any(|c| c.0 == Col::Name));
    }

    #[test]
    fn the_achievements_column_is_added_next_to_installed_and_dropped_after_it() {
        let names = |c: &super::Columns| c.iter().map(|c| c.0).collect::<Vec<_>>();
        let wide = columns(1400.0, true, SortBy::Name);
        assert_eq!(
            names(&wide),
            [
                Col::Icon,
                Col::Name,
                Col::Source,
                Col::Platform,
                Col::Playtime,
                Col::LastPlayed,
                Col::Achievements,
                Col::Installed
            ]
        );
        // A little short: Installed goes, Achievements stays.
        let fixed: f32 = wide.iter().filter(|c| c.0 != Col::Name).map(|c| c.2 - c.1).sum();
        let w = fixed + 16.0 + super::MIN_NAME_W - 10.0;
        let c = columns(w, true, SortBy::Name);
        assert!(c.iter().any(|c| c.0 == Col::Achievements) && c.iter().all(|c| c.0 != Col::Installed), "{w}");
        // Switched off: the table is as before.
        assert_eq!(names(&columns(1400.0, false, SortBy::Name)).len(), 7);
        assert!(columns(1400.0, false, SortBy::Name).iter().all(|c| c.0 != Col::Achievements));
    }

    #[test]
    fn a_sort_without_a_column_gets_one() {
        let names = |c: &super::Columns| c.iter().map(|c| c.0).collect::<Vec<_>>();
        let c = columns(1600.0, false, SortBy::InstallSize);
        assert_eq!(
            names(&c),
            [
                Col::Icon,
                Col::Name,
                Col::Source,
                Col::Platform,
                Col::Playtime,
                Col::LastPlayed,
                Col::Value,
                Col::Installed
            ]
        );
        assert_eq!(super::col_sort(Col::Value, SortBy::InstallSize), Some(SortBy::InstallSize));
        assert_eq!(super::value_label(SortBy::ReleaseYear), "Released");
        for s in [SortBy::Name, SortBy::Source, SortBy::Playtime, SortBy::LastPlayed] {
            assert!(columns(1600.0, false, s).iter().all(|c| c.0 != Col::Value), "{s:?} has its own column");
        }
        assert!(columns(1600.0, true, SortBy::Achievements).iter().all(|c| c.0 != Col::Value));
        assert!(columns(1600.0, false, SortBy::Achievements).iter().any(|c| c.0 == Col::Value));
        // Narrow: kept to the last, like any sorted column.
        let c = columns(40.0 + 130.0 + 16.0 + MIN_NAME_W + 1.0, false, SortBy::ReleaseYear);
        assert_eq!(names(&c), [Col::Icon, Col::Name, Col::Value]);
    }

    #[test]
    fn only_headers_that_sort_light_up_under_the_pointer() {
        use super::header_lit;
        assert!(!header_lit(Col::Platform, SortBy::Name, false, true));
        assert!(!header_lit(Col::Installed, SortBy::Name, false, true));
        assert!(header_lit(Col::Source, SortBy::Name, false, true));
        assert!(!header_lit(Col::Source, SortBy::Name, true, true), "locked: a click does nothing");
        assert!(header_lit(Col::Playtime, SortBy::Playtime, true, false), "the sort in use");
        assert!(!header_lit(Col::Source, SortBy::Name, false, false));
    }

    #[test]
    fn value_cells_read_like_the_sort() {
        let mut g = crate::model::Game::blank("A");
        let lib = crate::library::Library::new(vec![]);
        let text = |g: &crate::model::Game, s| super::value_text(&lib, g, s);
        assert_eq!(text(&g, SortBy::ReleaseYear), "—");
        g.meta.release_year = Some(2015);
        assert_eq!(text(&g, SortBy::ReleaseYear), "2015");
        g.meta.release_date = Some("2015-07-07".into());
        assert_eq!(text(&g, SortBy::ReleaseYear), "7 Jul 2015");
        g.size_bytes = Some(3 * 1024 * 1024 * 1024);
        assert_eq!(text(&g, SortBy::InstallSize), "3.0 GB");
        assert_eq!(text(&g, SortBy::PlayCount), "—");
        g.play_count = 4;
        assert_eq!(text(&g, SortBy::PlayCount), "4");
        g.user_rating = Some(4);
        assert_eq!(text(&g, SortBy::UserScore), "4 stars");
    }

    #[test]
    fn the_sorted_column_is_dropped_last() {
        let has = |c: &super::Columns, col: Col| c.iter().any(|c| c.0 == col);
        // Room for Name and one more column: under Last played it is Last played.
        let w = 40.0 + 130.0 + 16.0 + MIN_NAME_W + 1.0;
        let c = columns(w, true, SortBy::LastPlayed);
        assert!(has(&c, Col::LastPlayed), "{c:?}");
        assert_eq!(c.n, 3);
        let c = columns(w + 40.0, true, SortBy::Achievements);
        assert!(has(&c, Col::Achievements) && !has(&c, Col::LastPlayed), "{c:?}");
        // Under Name the usual order: Source is the last to go.
        let c = columns(40.0 + 110.0 + 16.0 + MIN_NAME_W + 1.0, true, SortBy::Name);
        assert!(has(&c, Col::Source) && c.n == 3, "{c:?}");
    }
}
