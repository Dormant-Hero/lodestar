//! The panel's pinned top: what is selected and where it sits, how much of it the theme sets,
//! the layer being edited, the search box, and whether lengths read in pixels or shares. It is
//! the same height for every element, so the rows under it never jump.

use super::super::super::Pal;
use super::super::ops::ElPath;
use super::Memory;
use super::units::Reading;
use crate::ui::widgets::{Icon, icon_button};
use egui::{Align, Key, Layout, Modifiers, RichText, Sense, Ui, vec2};

/// The gap above the name, and under the pixels line.
const PAD: f32 = 8.0;
const NAME_ROW: f32 = 26.0;
const CRUMB_ROW: f32 = 16.0;
/// Only while a layer is being edited.
const LAYER_ROW: f32 = 18.0;
const GAP: f32 = 6.0;
const SEARCH_ROW: f32 = 24.0;
const READING_ROW: f32 = 16.0;
const SEPARATOR: f32 = 1.0;

/// The header's height, with the layer line or without it.
pub fn height(layer_line: bool) -> f32 {
    let layer = if layer_line { LAYER_ROW } else { 0.0 };
    PAD + NAME_ROW + CRUMB_ROW + layer + GAP + SEARCH_ROW + READING_ROW + PAD + SEPARATOR
}

/// What the header shows.
pub struct Head {
    /// The element's name; empty when it has none (the kind word stands in).
    pub name: String,
    /// "Carousel", "Text"; for the theme's own settings, empty.
    pub kind: &'static str,
    /// The view, then each element the selection sits in, then the selection: what each
    /// selects (None: nothing, the view itself).
    pub crumb: Vec<(String, Option<ElPath>)>,
    /// How many of the element's settings the theme sets, of how many it has.
    pub count: Option<(usize, usize)>,
    /// While searching: how many of the element's settings the search found, of how many, and
    /// how many keys it found that the element doesn't use.
    pub found: Option<(usize, usize, usize)>,
    /// "Editing the 4:3 shape — 3 settings changed here".
    pub layer: Option<String>,
    /// An element is selected: it can be copied, deleted and has the panel menu.
    pub element: bool,
    /// The layer being edited changes this element, and can take that back.
    pub layer_changes: bool,
    /// Edits go to the theme itself.
    pub base: bool,
    /// The screen the preview is laid out for, for the pixels line.
    pub screen: (f32, f32),
}

/// The panel menu's commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    CopyToml,
    PasteOver,
    OpenGroups,
    CloseGroups,
    UndoLayer,
    BackToDefaults,
}

/// What the header was asked to do.
#[derive(Default)]
pub struct Asked {
    pub duplicate: bool,
    pub delete: bool,
    /// A crumb was clicked: select this (None: the view itself).
    pub select: Option<Option<ElPath>>,
    pub command: Option<Command>,
}

/// Draw the header for `head`; the search text, the reading and the count's "show
/// everything" live in `memory`.
pub fn show(ui: &mut Ui, head: &Head, memory: &mut Memory, pal: &Pal) -> Asked {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        lines(ui, head, memory, pal)
    })
    .inner
}

fn lines(ui: &mut Ui, head: &Head, memory: &mut Memory, pal: &Pal) -> Asked {
    let mut asked = Asked::default();
    let width = ui.available_width();
    ui.add_space(PAD);
    line(ui, width, NAME_ROW, |ui| name_row(ui, head, pal, &mut asked));
    line(ui, width, CRUMB_ROW, |ui| crumb_row(ui, head, memory, pal, &mut asked));
    if let Some(layer) = &head.layer {
        line(ui, width, LAYER_ROW, |ui| {
            ui.label(RichText::new(layer).size(12.0).color(pal.accent));
        });
    }
    ui.add_space(GAP);
    line(ui, width, SEARCH_ROW, |ui| search_box(ui, memory, pal));
    line(ui, width, READING_ROW, |ui| reading(ui, head.screen, memory, pal));
    ui.add_space(PAD);
    let (rect, _) = ui.allocate_exact_size(vec2(width, SEPARATOR), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, pal.border));
    asked
}

/// One line of the header, exactly `h` high whatever it holds.
fn line(ui: &mut Ui, width: f32, h: f32, add: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add(&mut child);
}

fn name_row(ui: &mut Ui, head: &Head, pal: &Pal, asked: &mut Asked) {
    let buttons = if head.element { 130.0 } else { 0.0 };
    let words = ui.available_width() - buttons;
    ui.allocate_ui_with_layout(vec2(words, NAME_ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.set_max_width(words);
        let name = match (head.name.as_str(), head.kind) {
            ("", "") => RichText::new("The whole theme").size(15.0).strong().color(pal.text),
            ("", kind) => RichText::new(kind).size(15.0).italics().color(pal.dim),
            (name, _) => RichText::new(name).size(15.0).strong().color(pal.text),
        };
        let kind = (!head.name.is_empty() && !head.kind.is_empty()).then(|| {
            egui::WidgetText::from(RichText::new(head.kind).size(12.5).color(pal.dim)).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
        });
        let room = kind.as_ref().map_or(words, |k| words - k.size().x - ui.spacing().item_spacing.x);
        ui.allocate_ui_with_layout(vec2(room, NAME_ROW), Layout::left_to_right(Align::Center), |ui| {
            ui.set_max_width(room);
            ui.add(egui::Label::new(name).truncate());
        });
        if let Some(kind) = kind {
            ui.label(kind);
        }
    });
    if !head.element {
        return;
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let more = icon_button(ui, Icon::More, false, 22.0, "More for this element");
        egui::Popup::menu(&more).show(|ui| menu(ui, head, asked));
        asked.delete = icon_button(ui, Icon::Trash, false, 22.0, "Delete (Delete key)").clicked();
        asked.duplicate = ui
            .add(egui::Button::new(RichText::new("Duplicate").size(12.0)).min_size(vec2(0.0, 22.0)))
            .on_hover_text("Duplicate (Ctrl+D)")
            .clicked();
    });
}

/// The panel menu: the whole element's commands, the destructive ones last.
fn menu(ui: &mut Ui, head: &Head, asked: &mut Asked) {
    let mut item = |ui: &mut Ui, words: &str, enabled: bool, why: &str, command: Command| {
        let r = ui.add_enabled(enabled, egui::Button::new(words));
        let r = if enabled || why.is_empty() { r } else { r.on_disabled_hover_text(why) };
        if r.clicked() {
            asked.command = Some(command);
            ui.close();
        }
    };
    item(ui, "Copy as TOML", true, "", Command::CopyToml);
    item(ui, "Paste over this element", true, "", Command::PasteOver);
    ui.separator();
    item(ui, "Open every group", true, "", Command::OpenGroups);
    item(ui, "Close every group", true, "", Command::CloseGroups);
    ui.separator();
    item(
        ui,
        "Undo everything this layer sets on this element",
        head.layer_changes,
        "The layer being edited doesn't change this element.",
        Command::UndoLayer,
    );
    item(
        ui,
        "Back to the kind's defaults",
        head.base,
        "Only the theme itself can do this: switch “Changes go to” to “The whole theme”.",
        Command::BackToDefaults,
    );
}

/// "Games ▸ hero ▸ shelf", cut from the left so the selection's own name stays, then the
/// count, which shows everything and puts it back.
fn crumb_row(ui: &mut Ui, head: &Head, memory: &mut Memory, pal: &Pal, asked: &mut Asked) {
    let count = head.count.map(|(set, all)| format!("{set} of {all} set"));
    let font = egui::FontId::proportional(11.5);
    let measure =
        |ui: &Ui, text: &str| ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), pal.dim).size().x);
    let room = ui.available_width() - count.as_deref().map_or(0.0, |c| measure(ui, c) + 16.0);
    let words: Vec<&str> = head.crumb.iter().map(|(w, _)| w.as_str()).collect();
    let mut from = 0;
    while from + 1 < words.len() && measure(ui, &format!("… ▸ {}", words[from..].join(" ▸ "))) > room {
        from += 1;
    }
    ui.allocate_ui_with_layout(vec2(room, CRUMB_ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if from > 0 {
            ui.label(RichText::new("… ▸").size(11.5).color(pal.dim));
        }
        let last = head.crumb.len().saturating_sub(1);
        for (i, (words, at)) in head.crumb.iter().enumerate().skip(from) {
            if i > from {
                ui.label(RichText::new("▸").size(11.5).color(pal.dim));
            }
            let text = RichText::new(words).size(11.5).color(pal.dim);
            if i == last {
                ui.add(egui::Label::new(text).truncate());
            } else if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_text("Select it").clicked() {
                asked.select = Some(at.clone());
            }
        }
    });
    let Some(count) = count else { return };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let text = RichText::new(count).size(11.5).color(if memory.everything { pal.accent } else { pal.dim });
        let tip = if memory.everything {
            "Put the groups and settings back as they were"
        } else {
            "Show every setting and open every group"
        };
        let r = ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_text(tip);
        if r.hovered() {
            ui.painter().hline(r.rect.x_range(), r.rect.bottom(), egui::Stroke::new(1.0, pal.dim));
        }
        if r.clicked() {
            memory.everything = !memory.everything;
        }
    });
}

/// The search box: always there, with ✕ once it holds text.
fn search_box(ui: &mut Ui, memory: &mut Memory, pal: &Pal) {
    let id = search_id();
    if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    // Escape here is the search's: the first clears it, the next gives up the focus. Left
    // alone it would close the creator.
    let focused = ui.memory(|m| m.has_focus(id));
    if (focused || !memory.search.is_empty()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if memory.search.is_empty() {
            ui.memory_mut(|m| m.surrender_focus(id));
        } else {
            memory.search.clear();
        }
    }
    let clear = 24.0;
    let field = egui::TextEdit::singleline(&mut memory.search)
        .id(id)
        .hint_text("🔍  Find a setting")
        .event_filter(egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false })
        .desired_width(ui.available_width() - clear - 4.0);
    ui.add(field);
    if !memory.search.is_empty()
        && ui
            .add(egui::Button::new(RichText::new("✕").size(12.0).color(pal.dim)).min_size(vec2(clear, 20.0)))
            .on_hover_text("Clear the search")
            .clicked()
    {
        memory.search.clear();
    }
}

/// The search box's widget id.
pub fn search_id() -> egui::Id {
    egui::Id::unique("ls_creator_insp_search")
}

/// "pixels at 1920 × 1080 — show shares instead", and the other way round.
fn reading(ui: &mut Ui, (w, h): (f32, f32), memory: &mut Memory, pal: &Pal) {
    let (now, other) = match memory.reading {
        Reading::Pixels => (format!("pixels at {} × {}", w.round(), h.round()), "show shares instead"),
        Reading::Shares => ("shares of the screen".to_string(), "show pixels instead"),
    };
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.label(RichText::new(format!("{now} —")).size(11.0).color(pal.dim));
    let r = ui
        .add(egui::Label::new(RichText::new(other).size(11.0).color(pal.accent)).sense(Sense::click()))
        .on_hover_text("How the lengths below read. The theme file always holds shares.");
    if r.clicked() {
        memory.reading = match memory.reading {
            Reading::Pixels => Reading::Shares,
            Reading::Shares => Reading::Pixels,
        };
    }
}

#[cfg(test)]
mod tests;
