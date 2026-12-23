//! The pieces the newer Settings pages are made of: sections with a big heading that fold
//! (remembered in config.toml, `[desktop] settings_open`), rows with a switch or a choice in a
//! card, an explanation behind a "?" (hover it, click it, or F1 / the pad's Y on the row), a
//! warning line that always shows, and tick pills for lists of things to show.

use super::SettingsDlg;
use crate::app::AppState;
use crate::ui::desktop::Pal;
use crate::ui::desktop::emulation_ui;
use crate::ui::widgets::{Icon, mix, paint_icon, toggle_switch, with_alpha};
use egui::{Color32, Key, Modifiers, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Size of a section's heading text.
pub(super) const HEADING_SIZE: f32 = 19.5;

fn title_font_id() -> egui::Id {
    egui::Id::unique("ls_settings_title_font")
}

/// Settings uses the font of its title for its headings (the theme's bold font).
pub(super) fn set_title_font(ctx: &egui::Context, family: egui::FontFamily) {
    ctx.data_mut(|d| d.insert_temp(title_font_id(), family));
}

/// The font of the Settings title (the theme's bold font; the UI font before Settings opened).
fn title_font(ctx: &egui::Context) -> egui::FontFamily {
    ctx.data(|d| d.get_temp(title_font_id())).unwrap_or(egui::FontFamily::Proportional)
}

/// A heading that doesn't fold, in the sections' size and font: pages that aren't made of
/// sections (Games, Libraries, Emulation, Achievements, Save backups) use it, so every page
/// has the same headings.
pub(in crate::ui::desktop) fn page_heading(ui: &mut Ui, text: &str, pal: &Pal) -> Response {
    let first = ui.min_rect().height() < 4.0;
    ui.add_space(if first { 0.0 } else { 14.0 });
    let font = egui::FontId::new(HEADING_SIZE, title_font(ui.ctx()));
    let r = ui.label(egui::RichText::new(text).font(font).color(pal.text));
    ui.add_space(4.0);
    r
}

/// One section of a Settings page.
pub(super) struct Section<'a> {
    /// "<page>.<section>", the key its open state is saved under.
    pub key: &'a str,
    pub title: &'a str,
    /// Open when the page is first shown (short sections), or closed (long lists).
    pub start_open: bool,
    /// What a closed section holds, after its title ("17 of 20 shown").
    pub summary: String,
    /// A line between the heading and the card, shown while it's open.
    pub lead: Option<&'a str>,
    /// The body draws its own frames (lists with a look of their own): no card around it.
    pub bare: bool,
}

impl<'a> Section<'a> {
    pub fn open(key: &'a str, title: &'a str) -> Section<'a> {
        Section { key, title, start_open: true, summary: String::new(), lead: None, bare: false }
    }

    pub fn closed(key: &'a str, title: &'a str) -> Section<'a> {
        Section { start_open: false, ..Section::open(key, title) }
    }

    pub fn summary(mut self, s: impl Into<String>) -> Section<'a> {
        self.summary = s.into();
        self
    }

    pub fn lead(mut self, s: &'a str) -> Section<'a> {
        self.lead = Some(s);
        self
    }

    pub fn bare(mut self) -> Section<'a> {
        self.bare = true;
        self
    }
}

/// A section: its heading (click it, or Enter / A on it, to fold it) and, while open, its card
/// with what `body` draws. Returns "changed" (a setting, or the section folded).
pub(super) fn section(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    pal: &Pal,
    s: Section,
    body: impl FnOnce(&mut Ui, &mut AppState, &mut SettingsDlg) -> bool,
) -> bool {
    let revealing = d.reveal.as_deref() == Some(s.key);
    if revealing {
        d.opened.insert(s.key.to_string());
    }
    let saved = st.config.desktop.section_open(s.key, s.start_open);
    let open = saved || d.all_open || d.opened.contains(s.key);
    let r = heading_row(ui, pal, &s, open);
    let mut ch = false;
    if r.clicked() {
        d.opened.remove(s.key);
        st.config.desktop.set_section_open(s.key, s.start_open, !open);
        ch = true;
    }
    if revealing {
        r.scroll_to_me(Some(egui::Align::TOP));
        d.reveal = None;
    }
    if !open {
        return ch;
    }
    if let Some(l) = s.lead {
        ui.add(egui::Label::new(egui::RichText::new(l).size(12.0).color(pal.dim)).wrap());
        ui.add_space(4.0);
    }
    // Its own id space: two sections may hold rows with the same title.
    ui.push_id(s.key, |ui| {
        if s.bare {
            ch |= body(ui, st, d);
        } else {
            emulation_ui::card(ui, pal, |ui| ch |= body(ui, st, d));
        }
    });
    ch
}

/// The heading of a section: a chevron, the title in the dialog's title font, and what a
/// closed one holds.
fn heading_row(ui: &mut Ui, pal: &Pal, s: &Section, open: bool) -> Response {
    let first = ui.min_rect().height() < 4.0;
    ui.add_space(match (first, open) {
        (true, _) => 0.0,
        (false, true) => 14.0,
        (false, false) => 6.0,
    });
    let font = egui::FontId::new(HEADING_SIZE, title_font(ui.ctx()));
    let p = ui.painter();
    let title = p.layout_no_wrap(s.title.to_string(), font, pal.text);
    let summary = (!open && !s.summary.is_empty())
        .then(|| p.layout_no_wrap(s.summary.clone(), egui::FontId::proportional(12.5), pal.dim));
    let h = title.size().y.max(22.0) + 8.0;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let label = match &summary {
        Some(_) => format!("{}, {}", s.title, s.summary),
        None => s.title.to_string(),
    };
    r.widget_info(|| WidgetInfo::labeled(Role::DisclosureTriangle, true, &label));
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_expanded(open));
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect, 6.0, with_alpha(pal.text, 10));
    }
    if r.has_focus() {
        p.rect_stroke(rect, 6.0, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
    let chev = egui::Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(12.0, 12.0));
    let col = if r.hovered() || r.has_focus() { pal.text } else { pal.dim };
    paint_icon(p, chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, col);
    let x = rect.left() + 22.0;
    let ty = rect.center().y - title.size().y / 2.0;
    let tw = title.size().x;
    p.galley(pos2(x, ty), title, pal.text);
    if let Some(g) = summary {
        p.galley(pos2(x + tw + 12.0, rect.center().y - g.size().y / 2.0 + 1.0), g, pal.dim);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row with a switch. `help`: the explanation behind its "?". Returns "changed".
pub(super) fn switch(ui: &mut Ui, pal: &Pal, title: &str, sub: &str, help: Option<&str>, on: &mut bool) -> bool {
    let mut changed = false;
    row(ui, pal, title, sub, help, |ui| {
        let r = toggle_switch(ui, on, 20.0, pal.accent);
        r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), *on, title));
        if let Some(h) = help {
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(h.to_string()));
        }
        changed = r.changed();
    });
    changed
}

/// A row with a drop-down of `choices` (value, its name). Returns "changed".
#[allow(clippy::too_many_arguments)]
pub(super) fn choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    pal: &Pal,
    id: &str,
    title: &str,
    sub: &str,
    help: Option<&str>,
    width: f32,
    value: &mut T,
    choices: &[(T, String)],
) -> bool {
    let mut changed = false;
    row(ui, pal, title, sub, help, |ui| {
        let shown = choices.iter().find(|(v, _)| v == value).map(|(_, n)| n.clone()).unwrap_or_default();
        egui::ComboBox::from_id_salt(id).width(width).selected_text(shown).show_ui(ui, |ui| {
            for (v, name) in choices {
                if ui.selectable_label(*v == *value, name).clicked() && *v != *value {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// A row: title, sub-line, the controls `right` lays out from the right edge, and the
/// explanation `help` behind a "?" after the title (open under the row while asked for).
pub(super) fn row(ui: &mut Ui, pal: &Pal, title: &str, sub: &str, help: Option<&str>, right: impl FnOnce(&mut Ui)) {
    let sub: Vec<(String, Color32)> = if sub.is_empty() { vec![] } else { vec![(sub.to_string(), pal.dim)] };
    let shown = emulation_ui::row_help(ui, pal, title, help, &sub, right);
    let Some(h) = help else { return };
    let id = ui.scope_id().with(("ls_help_open", title));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let asked = shown.help_clicked || (shown.focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)));
    if asked {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if open {
        explanation(ui, pal, h, shown.focused);
    }
}

/// The explanation under a row, with how to hide it again while the row has the focus.
fn explanation(ui: &mut Ui, pal: &Pal, text: &str, focused: bool) {
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 0, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Frame::new()
            .fill(with_alpha(pal.accent, 22))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(pal.text)).wrap());
                if focused {
                    ui.label(egui::RichText::new("F1 or Y on a controller: hide this").size(11.0).color(pal.dim));
                }
            });
    });
}

/// A line in a card that always shows, in the warning colour: what a setting risks, or why it
/// can't be used here.
pub(super) fn warning(ui: &mut Ui, pal: &Pal, text: &str) {
    let c = emulation_ui::tone(emulation_ui::ChipTone::Warn, pal);
    note_with(ui, text, c, Some(Icon::Warning));
}

/// A dim line in a card (a note that belongs with the rows above it).
pub(super) fn note(ui: &mut Ui, pal: &Pal, text: &str) {
    note_with(ui, text, pal.dim, None);
}

fn note_with(ui: &mut Ui, text: &str, c: Color32, icon: Option<Icon>) {
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 2, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            if let Some(i) = icon {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 15.0), Sense::hover());
                paint_icon(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(13.0, 13.0)), i, c);
            }
            ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(c)).wrap());
        });
    });
}

/// Pills in a card that wrap to the next line, with a dim group name above them.
pub(super) fn pills(ui: &mut Ui, group: Option<&str>, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 8, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(g) = group {
            ui.label(egui::RichText::new(g).size(12.0).color(ui.visuals().weak_text_color()));
            ui.add_space(4.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            add(ui);
        });
    });
}

/// One pill: on, a filled pill with a tick; off, a plain dim outline with an empty ring where the
/// tick goes (clear without colour, and a tick box to a screen reader). Click, Enter or A
/// switches it. Not `enabled`: greyed, and no stop for the keyboard or the pad.
pub(super) fn pill(ui: &mut Ui, pal: &Pal, label: &str, on: bool, enabled: bool) -> Response {
    let font = egui::FontId::proportional(13.0);
    let enabled = enabled && ui.is_enabled();
    let text_c = if on { pal.text } else { pal.dim };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, text_c);
    let size = vec2(g.size().x + 40.0, 28.0);
    let (rect, r) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = ui.painter();
    let a = |c: Color32, al: u8| with_alpha(c, if enabled { al } else { al / 2 });
    let hover = r.hovered() && enabled;
    if on {
        p.rect_filled(rect, 14.0, a(pal.accent, if hover { 64 } else { 44 }));
        p.rect_stroke(rect, 14.0, egui::Stroke::new(1.0, a(pal.accent, 170)), egui::StrokeKind::Inside);
    } else {
        if hover {
            p.rect_filled(rect, 14.0, with_alpha(pal.text, 12));
        }
        p.rect_stroke(rect, 14.0, egui::Stroke::new(1.0, a(pal.dim, 130)), egui::StrokeKind::Inside);
    }
    let dot = pos2(rect.left() + 15.0, rect.center().y);
    if on {
        p.circle_filled(dot, 7.0, a(pal.accent, 255));
        let tick = egui::Rect::from_center_size(dot, vec2(10.0, 10.0));
        paint_icon(p, tick, Icon::Check, if enabled { Color32::WHITE } else { mix(Color32::WHITE, pal.dim, 0.5) });
    } else {
        p.circle_stroke(dot, 6.5, egui::Stroke::new(1.2, a(pal.dim, 170)));
    }
    if r.has_focus() {
        p.rect_stroke(rect.expand(2.0), 16.0, ui.visuals().selection.stroke, egui::StrokeKind::Outside);
    }
    let c = if enabled { text_c } else { with_alpha(text_c, 140) };
    p.galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, c);
    r
}

#[cfg(test)]
mod tests;
