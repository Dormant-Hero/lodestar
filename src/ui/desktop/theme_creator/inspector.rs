//! The inspector: the selected element's settings, drawn from the descriptor's rows (`fields`)
//! group by group (what makes it what it is, its items, how it looks, where it sits, when it
//! shows, how it moves), and the element as TOML for anything else. With nothing selected, the
//! view's own settings.

use super::super::Pal;
use super::doc::Doc;
use super::fields::{KINDS, Kind, Parent, Place, Widget};
use super::ops::{self, ElPath, Layer, Nest};
use super::widgets::{self, heading, note, row};
use super::{AssetFor, Banner, CreatorDlg, PickFor};
use crate::app::AppState;
use crate::theme::*;
use controls::{Asked, Edit, Panel};
use egui::{Id, RichText, Ui};
use std::collections::HashMap;

mod controls;
mod layers;
mod row;
mod search;
mod units;

pub use layers::Memory;

/// Which file setting a picked file goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    Path,
    Video,
    /// The key at this path: the first picture of a list of them, or the whole value.
    Key(String),
}

/// Put theme path `rel` into slot `s` of `e`.
pub fn set_slot(e: &mut Element, s: Slot, rel: String) {
    match (s, e) {
        (Slot::Path, Element::Image { path, .. }) => path.set_first(rel),
        (Slot::Video, Element::Image { path, .. }) => path.set_video(Some(rel)),
        (Slot::Key(key), e) => {
            let rows = super::fields::rows_for_kind(e.kind());
            let chain = super::fields::row_at(&rows, &key).is_some_and(|r| matches!(r.widget.drawn(), Widget::Chain));
            let now = e.to_table().ok().and_then(|t| layers::value_at(&t, &key).cloned());
            let value = match now.and_then(|v| v.try_into::<Chain>().ok()) {
                Some(mut pictures) if chain => {
                    pictures.set_first(rel);
                    toml::Value::try_from(&pictures).ok()
                }
                _ => Some(toml::Value::String(rel)),
            };
            ops::keys::put_in(e, &key, value);
        }
        _ => {}
    }
}

/// The selected element's TOML being edited.
#[derive(Default)]
pub struct RawPane {
    pub open: bool,
    /// (what it was made for, text, error).
    text: Option<(String, String)>,
    error: Option<String>,
}

impl RawPane {
    pub fn reset(&mut self) {
        self.text = None;
        self.error = None;
    }
}

/// `text` with its values as the preview shows them.
pub fn resolve(values: &HashMap<&'static str, String>, text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                out.push_str(values.get(after[..close].trim()).map(String::as_str).unwrap_or(""));
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn show(ui: &mut Ui, st: &mut AppState, d: &mut CreatorDlg, pal: &Pal) {
    let ctx = ui.ctx().clone();
    let values = d.pv.binding_values(st, d.doc.as_ref(), d.view);
    let Some(doc) = d.doc.as_ref() else { return };
    let Some(p) = d.sel.clone() else {
        heading(ui, "Nothing selected", pal);
        note(ui, "Click an element in the preview or in the list to change it. ＋ Add puts in new ones.", pal);
        ui.add_space(8.0);
        view_settings(ui, d, pal);
        return;
    };
    let Some(view) = doc.file.view(d.view) else { return };
    let Some(base_top) = view.elements.get(p.top) else {
        d.sel = None;
        return;
    };
    // The element as the current layer has it.
    let patched = d.layer.set(&doc.file).is_some_and(|o| ops::tables(o, d.view).contains_key(&base_top.common().id));
    let shown_top = ops::shown_in_layer(&doc.file, &d.layer, d.view, base_top);
    let sub = ElPath { top: 0, sub: p.sub.clone() };
    let Some(shown) = ops::get(std::slice::from_ref(&shown_top), &sub).cloned() else {
        d.sel = None;
        return;
    };
    let mut fonts: Vec<String> = vec!["regular".into(), "bold".into(), "title".into()];
    fonts.extend(doc.file.fonts.extra.keys().cloned());
    let palette = doc.file.palette.clone();
    let z_front = view.elements.iter().map(|e| e.common().z).fold(0.0f32, f32::max) + 1.0;
    let z_back = view.elements.iter().map(|e| e.common().z).fold(0.0f32, f32::min) - 1.0;
    let mut el = shown.clone();
    let nested = !p.sub.is_empty();
    // Header.
    let (mut del, mut dup) = (false, false);
    ui.horizontal(|ui| {
        ui.label(RichText::new(ops::kind_word(&el)).size(15.0).strong().color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            del = crate::ui::widgets::icon_button(
                ui,
                crate::ui::widgets::Icon::Trash,
                false,
                22.0,
                "Delete (Delete key)",
            )
            .clicked();
            dup = ui.small_button("Duplicate").on_hover_text("Ctrl+D").clicked();
        });
    });
    if del {
        super::panel::delete_selected(d);
        return;
    }
    if dup {
        super::panel::duplicate_selected(d);
        return;
    }
    if let Element::Unknown { reason, raw, .. } = &el {
        note(
            ui,
            &format!("Lodestar can't read this part ({reason}), so it isn't drawn. It is saved exactly as it is."),
            pal,
        );
        ui.label(RichText::new(toml::to_string(raw).unwrap_or_default()).monospace().size(12.0).color(pal.dim));
        return;
    }
    let Some(kind) = KINDS.iter().find(|k| k.key == el.kind()) else { return };
    if patched {
        changed_for(ui, &d.layer, st, pal);
    }
    unread_keys(ui, &mut el, pal);
    let asked = settings(ui, d, kind, &p, &values, &fonts, &palette, pal);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if nested {
            if ui.small_button("▲ Earlier").clicked() {
                d.sel = shift(d, &p, -1);
            }
            if ui.small_button("▼ Later").clicked() {
                d.sel = shift(d, &p, 1);
            }
        } else {
            if ui.small_button("Bring to front").clicked() {
                el.common_mut().z = z_front;
            }
            if ui.small_button("Send to back").clicked() {
                el.common_mut().z = z_back;
            }
        }
    });
    // Patch reset.
    if patched
        && !nested
        && ui.button(format!("Undo the changes for {}", super::preview::layer_label(&d.layer, st))).clicked()
        && let Some(doc) = d.doc.as_mut()
    {
        let (layer, view, id) = (d.layer.clone(), d.view, base_top_id(doc, d.view, p.top));
        doc.change("Reset an element", |f| {
            ops::reset_in_layer(f, &layer, view, &id);
        });
        return;
    }
    raw_pane(ui, d, &shown, pal);
    if let Some(asked) = asked {
        if let Some((nest, i)) = asked.select {
            d.sel = Some(p.child(nest, i));
        }
        if let Some(doc) = d.doc.as_mut() {
            apply(doc, &d.layer, d.view, &p, asked.edits, &mut d.banner);
        }
        for (kind, slot, title) in asked.files {
            d.pick(&ctx, PickFor::Asset(kind, AssetFor::Element(d.view, p.clone(), slot)), title);
        }
    }
    if el != shown
        && widgets::user_acted(&ctx)
        && let Some(doc) = d.doc.as_mut()
    {
        let newel = el.clone();
        super::edit_element(doc, &ctx, &d.layer.clone(), d.view, &p, &mut d.banner, move |e| *e = newel);
    }
}

/// "● Changed for <layer>": the layer being edited changes this element.
fn changed_for(ui: &mut Ui, layer: &Layer, st: &AppState, pal: &Pal) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("● Changed for {}", super::preview::layer_label(layer, st)))
                .size(12.0)
                .color(pal.accent),
        );
    });
}

/// The settings of the element at `p`, drawn from the rows of its `kind`, and what they asked
/// for.
#[allow(clippy::too_many_arguments)]
fn settings(
    ui: &mut Ui,
    d: &mut CreatorDlg,
    kind: &'static Kind,
    p: &ElPath,
    values: &HashMap<&'static str, String>,
    fonts: &[String],
    palette: &Palette,
    pal: &Pal,
) -> Option<Asked> {
    let doc = d.doc.as_ref()?;
    let shown = layers::Shown {
        variant: d.pv.variant.clone(),
        aspect: doc.file.aspect_key(d.pv.shape.ratio()).map(str::to_string),
        console: None,
        scheme: d.pv.scheme.clone(),
    };
    let place = Place { parent: parent(&doc.file, d.view, p), desktop: false, base: d.layer == Layer::Base };
    let tables = d.insp.tables(doc, d.view, p, &d.layer, &shown)?;
    let mut panel = Panel {
        pal,
        palette,
        fonts,
        values,
        view: d.view,
        base: units::Base::new(place.parent, place.desktop, d.pv.shape.ratio()),
        reading: d.insp.reading,
        bind: &mut d.bind,
        pick: &mut d.bind_pick,
        salt: Id::unique(("ls_creator_insp", d.view, p)),
        top: p.sub.is_empty(),
        unfold: false,
        edits: vec![],
        files: vec![],
        select: None,
        drawn: vec![],
    };
    row::element(ui, &mut panel, kind, place, &tables.shown, &tables.defaults);
    Some(panel.asked())
}

/// What holds the element at `p`.
fn parent(file: &ThemeFile, view: ViewKind, p: &ElPath) -> Parent {
    let els = file.view(view).map_or(&[][..], |v| v.elements.as_slice());
    match p.sub.last() {
        None => Parent::Screen,
        Some((Nest::Items, _)) => Parent::Item,
        Some((Nest::Children, _)) => match p.parent().and_then(|up| ops::get(els, &up)) {
            Some(Element::Stack { .. }) => Parent::Stack,
            _ => Parent::Box,
        },
    }
}

/// Make the changes the settings asked for in one frame, as one undo step.
fn apply(doc: &mut Doc, layer: &Layer, view: ViewKind, p: &ElPath, edits: Vec<Edit>, banner: &mut Option<Banner>) {
    let Some(first) = edits.first() else { return };
    let note = ops::keys::note_key(&doc.file, view, p, &first.key);
    let (mut lost, mut refused) = (vec![], None);
    doc.change_key(&note, first.gesture, "Change a setting", |f| {
        for e in edits {
            match ops::keys::set_key(f, layer, view, p, &e.key, e.value) {
                Ok(l) => lost.extend(l),
                Err(r) => refused = Some(r.0),
            }
        }
    });
    if let Some(text) = refused {
        *banner = Some(Banner { text, error: true });
    } else if !lost.is_empty() {
        *banner = Some(Banner {
            text: format!(
                "Only the theme itself can take away {} — switch “Changes go to” to “The whole theme” for that.",
                lost.join(", ")
            ),
            error: true,
        });
    }
}

/// The keys of this element that couldn't be read: their value and why, kept as they are until
/// changed here.
fn unread_keys(ui: &mut Ui, el: &mut Element, pal: &Pal) {
    let keys: Vec<(String, String, String)> =
        el.common().unread.iter().map(|(k, u)| (k.clone(), u.raw.to_string(), u.reason.clone())).collect();
    if keys.is_empty() {
        return;
    }
    heading(ui, "Couldn't be read", pal);
    for (key, raw, why) in keys {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{key} = {raw}")).monospace().size(12.0).color(pal.text));
            if ui.small_button("Use the default").on_hover_text(&why).clicked() {
                el.common_mut().unread.remove(&key);
            }
        });
        note(ui, &format!("{why}. It is kept and saved as it is until you change it."), pal);
    }
}

fn base_top_id(doc: &super::doc::Doc, view: ViewKind, top: usize) -> String {
    doc.file.view(view).and_then(|v| v.elements.get(top)).map(|e| e.common().id.clone()).unwrap_or_default()
}

fn shift(d: &mut CreatorDlg, p: &ElPath, by: isize) -> Option<ElPath> {
    let doc = d.doc.as_mut()?;
    let view = d.view;
    let mut np = None;
    doc.change("Move a part", |f| {
        if let Some(v) = super::panel::view_mut(f, view) {
            np = ops::shift_nested(&mut v.elements, p, by);
        }
    });
    np.or(Some(p.clone()))
}

fn item_title(pal: &Palette) -> Element {
    Element::Text {
        common: Common {
            name: "item_title".into(),
            pos: [0.0, 1.0],
            origin: [0.0, 1.0],
            size: [1.0, 0.0],
            padding: Some(Sides::symmetric(0.06, 0.03)),
            ..Default::default()
        },
        text: "{game.name}".into(),
        style: TextStyle {
            font: Some("bold".into()),
            font_size: Ref::new(0.08),
            color: Ref::new(pal.text),
            ..Default::default()
        },
        background: Some(Brush::solid(pal.background.with_alpha(200))),
        overflow: Overflow::Ellipsis,
        max_lines: Some(1),
    }
}

fn item_focus_text(pal: &Palette) -> Element {
    Element::Text {
        common: Common {
            name: "item_focus".into(),
            pos: [0.5, 0.5],
            origin: [0.5, 0.5],
            visible_if: Some("{item.focused}".into()),
            ..Default::default()
        },
        text: "▶".into(),
        style: TextStyle {
            font_size: Ref::new(0.2),
            color: Ref::new(pal.accent),
            align: Align::Center,
            ..Default::default()
        },
        background: None,
        overflow: Overflow::Ellipsis,
        max_lines: None,
    }
}

/// The view's own settings (shown with nothing selected).
fn view_settings(ui: &mut Ui, d: &mut CreatorDlg, pal: &Pal) {
    let Some(doc) = d.doc.as_mut() else { return };
    let palette = doc.file.palette.clone();
    let vk = d.view;
    let Some(view) = doc.file.view(vk).cloned() else { return };
    let mut v = view.clone();
    heading(ui, &format!("The {} screen", super::validate::view_name(vk)), pal);
    row(ui, "Background", pal, |ui| widgets::opt_brush(ui, &mut v.background, palette.background, &palette, pal));
    let mut vb = v.viewbox.is_some();
    row(ui, "Scaling", pal, |ui| {
        if ui
            .checkbox(&mut vb, "keep proportions on every screen")
            .on_hover_text("Laid out for 1920×1080 and scaled as one piece; other screen shapes get room at the edges")
            .changed()
        {
            v.viewbox = vb.then_some([1920.0, 1080.0]);
        }
    });
    if vk == ViewKind::Games || vk == ViewKind::Collections {
        let mut start_games = doc.file.theme.start == "games";
        if vk == ViewKind::Games
            && doc.file.home.is_none()
            && ui.checkbox(&mut start_games, "Controller mode opens here (All games)").changed()
        {
            doc.change("Start screen", |f| f.theme.start = if start_games { "games".into() } else { String::new() });
        }
    }
    if v != view && widgets::user_acted(ui.ctx()) {
        doc.change("Change the screen", |f| {
            if let Some(x) = super::panel::view_mut(f, vk) {
                *x = v;
            }
        });
    }
}

/// The element as TOML, to change anything else (applied with "Apply").
fn raw_pane(ui: &mut Ui, d: &mut CreatorDlg, shown: &Element, pal: &Pal) {
    ui.add_space(8.0);
    let open = egui::CollapsingHeader::new(RichText::new("Advanced: this element as TOML").size(12.5))
        .id_salt("ls_creator_raw")
        .default_open(d.raw.open)
        .show(ui, |ui| {
            let current = element_toml(shown);
            if d.raw.text.as_ref().is_none_or(|(made, _)| *made != current) && d.raw.error.is_none() {
                d.raw.text = Some((current.clone(), current.clone()));
            }
            let Some((_, text)) = d.raw.text.as_mut() else { return };
            ui.add(
                egui::TextEdit::multiline(text)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY),
            );
            let unknown: Vec<String> = shown.common().extra.keys().cloned().collect();
            if !unknown.is_empty() {
                note(ui, &format!("Kept but not used by Lodestar: {}", unknown.join(", ")), pal);
            }
            if let Some(e) = &d.raw.error {
                ui.label(RichText::new(e).size(12.0).color(pal.danger));
            }
            let mut apply = None;
            let mut revert = false;
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    apply = Some(text.clone());
                }
                revert = ui.button("Revert").clicked();
            });
            if revert {
                d.raw.text = None;
                d.raw.error = None;
            }
            if let Some(t) = apply {
                match parse_element(&t) {
                    Ok(e) => {
                        d.raw.error = None;
                        let ctx = ui.ctx().clone();
                        if let (Some(doc), Some(p)) = (d.doc.as_mut(), d.sel.clone()) {
                            super::edit_element(doc, &ctx, &d.layer.clone(), d.view, &p, &mut d.banner, move |x| {
                                *x = e
                            });
                        }
                        d.raw.text = None;
                    }
                    Err(e) => d.raw.error = Some(e),
                }
            }
        });
    d.raw.open = open.fully_open();
}

/// One element as TOML (tidy: defaults left out, like the theme file).
pub fn element_toml(e: &Element) -> String {
    let mut f = ThemeFile::default();
    f.games.elements.push(e.clone());
    let text = f.to_theme_toml(None).unwrap_or_default();
    let body = text.split("[[games.elements]]\n").nth(1).unwrap_or("");
    // Nested parts keep their headers, relative to the element.
    body.replace("[[games.elements.", "[[").trim_end().to_string()
}

/// Parse what `element_toml` wrote (or the user typed).
pub fn parse_element(t: &str) -> Result<Element, String> {
    // Text typed here is in the current format, so it says so: the loader reads it within its
    // limits and never upgrades it.
    let wrapped = format!(
        "[theme]\nformat = {}\n\n[[games.elements]]\n{}",
        crate::theme::model::FORMAT,
        t.replace("\n[[", "\n[[games.elements.").replace("[[games.elements.games.elements]]", "[[games.elements]]")
    );
    let mut f = ThemeFile::parse(&wrapped).map_err(|e| format!("Not quite right: {e:#}"))?;
    if f.games.elements.len() != 1 {
        return Err("Write one element (it starts with type = \"…\").".into());
    }
    let e = f.games.elements.remove(0);
    // A theme file may hold what this Lodestar can't read; text typed here should be right.
    if let Element::Unknown { reason, .. } = &e {
        return Err(format!("Not quite right: {reason}."));
    }
    if let Some((k, u)) = e.common().unread.iter().next() {
        return Err(format!("Not quite right: “{k}”: {}.", u.reason));
    }
    Ok(e)
}

#[cfg(test)]
mod tests;
