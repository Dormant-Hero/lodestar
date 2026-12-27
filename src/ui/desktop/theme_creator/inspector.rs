//! The inspector: the selected element's settings, drawn from the descriptor's rows (`fields`)
//! group by group (what makes it what it is, its items, how it looks, where it sits, when it
//! shows, how it moves), and the element as TOML for anything else. With nothing selected, the
//! view's own settings.

use super::super::Pal;
use super::doc::Doc;
use super::fields::{Group, KINDS, Kind, Parent, Place, WIDE_WIDTH, Widget};
use super::ops::{self, ElPath, Layer, Nest};
use super::widgets::{self, heading, note, row};
use super::{AssetFor, Banner, CreatorDlg, PickFor};
use crate::app::AppState;
use crate::theme::*;
use controls::{Asked, Edit, Panel};
use egui::{Id, RichText, Ui};
use header::Command;
use std::collections::HashMap;

mod controls;
mod header;
mod kept;
mod layers;
mod row;
mod search;
mod sections;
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
            let chain = super::fields::row_at(&rows, &key).is_some_and(|r| matches!(r.widget, Widget::Chain));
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
    /// The element as TOML, and the state of the theme and the selection it was made for.
    made: Option<(Made, String)>,
}

/// A theme's document and revision, the view, the element and the layer being edited.
type Made = (u64, u64, ViewKind, ElPath, Layer);

impl RawPane {
    pub fn reset(&mut self) {
        self.text = None;
        self.error = None;
    }

    /// `shown` as TOML, made again only when the theme or the selection changed.
    fn toml(&mut self, at: Made, shown: &Element) -> String {
        match &self.made {
            Some((made, text)) if *made == at => text.clone(),
            _ => {
                let text = element_toml(shown);
                self.made = Some((at, text.clone()));
                text
            }
        }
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

/// The settings panel, `height` high: the header pinned at the top, the settings under it
/// in a scroll of their own.
pub fn show(ui: &mut Ui, st: &mut AppState, d: &mut CreatorDlg, pal: &Pal, height: f32) {
    let ctx = ui.ctx().clone();
    let Some(head) = head(st, d) else { return };
    let asked = header::show(ui, &head, &mut d.insp, pal);
    let searching = search::Query::new(&d.insp.search).is_some();
    let trouble = marked_problems(d);
    let feet = usize::from(searching) + usize::from(!trouble.is_empty());
    let foot = (FOOT + ui.spacing().item_spacing.y) * feet as f32;
    let gap = ui.spacing().item_spacing.y;
    let rest = (height - header::height(head.layer.is_some()) - gap - foot).max(0.0);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("ls_creator_inspector")
        .max_height(rest)
        .auto_shrink([false, false])
        .animated(false)
        .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: false, ..Default::default() });
    let over = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), rest));
    if let Some(y) = d.insp.scroll_back(searching) {
        area = area.vertical_scroll_offset(y);
    } else if let Some(dy) = wheel(&ctx, over) {
        area = area.vertical_scroll_offset((d.insp.scroll - dy).clamp(0.0, d.insp.scroll_end));
    }
    let out = area.show(ui, |ui| {
        ui.set_width(WIDE_WIDTH);
        body(ui, st, d, pal);
    });
    d.insp.scroll = out.state.clamped_offset().y;
    d.insp.scroll_end = (out.content_size.y - out.inner_rect.height()).max(0.0);
    if searching {
        let edge = out.inner_rect.left() - 4.0;
        ui.painter().vline(edge, out.inner_rect.y_range(), egui::Stroke::new(2.0, pal.accent));
        search_foot(ui, d, head.found, pal);
    }
    if let Some(first) = trouble.first() {
        problem_foot(ui, d, trouble.len(), first, pal);
    }
    header_asked(&ctx, d, asked);
    take_paste(&ctx, d);
}

/// How far the mouse wheel turned over `over` this frame, in points (down is negative). The
/// settings move by all of it at once rather than gliding, and stop at either end rather than
/// springing back from past it, so a click straight after a turn lands on what the pointer is
/// over; the turn isn't passed on to the scroll the panel is in.
fn wheel(ctx: &egui::Context, over: egui::Rect) -> Option<f32> {
    if !ctx.pointer_hover_pos().is_some_and(|at| over.contains(at)) {
        return None;
    }
    let line = ctx.options(|o| o.input_options.line_scroll_speed);
    let dy: f32 = ctx.input_mut(|i| {
        i.smooth_scroll_delta = egui::Vec2::ZERO;
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.command => Some(match unit {
                    egui::MouseWheelUnit::Point => delta.y,
                    egui::MouseWheelUnit::Line => delta.y * line,
                    egui::MouseWheelUnit::Page => delta.y * over.height(),
                }),
                _ => None,
            })
            .sum()
    });
    (dy != 0.0).then_some(dy)
}

/// The foot's height while searching.
const FOOT: f32 = 26.0;

/// "Showing 4 of 48 settings · Clear", under the settings while a search hides some.
fn search_foot(ui: &mut Ui, d: &mut CreatorDlg, found: Option<(usize, usize, usize)>, pal: &Pal) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), FOOT), egui::Sense::hover());
    let mut ui =
        ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().item_spacing.x = 4.0;
    if let Some((n, all, unused)) = found {
        ui.label(RichText::new(format!("{} ·", showing(n, all, unused))).size(12.0).color(pal.accent));
    }
    let clear = RichText::new("Clear").size(12.0).color(pal.accent).underline();
    if ui.add(egui::Label::new(clear).sense(egui::Sense::click())).clicked() {
        d.insp.search.clear();
    }
}

/// The selected element's problems worth a mark (values the file holds that couldn't be read,
/// and the like).
fn marked_problems(d: &CreatorDlg) -> Vec<String> {
    let (Some(doc), Some(p)) = (d.doc.as_ref(), d.sel.as_ref()) else { return vec![] };
    let Some(e) = doc.file.view(d.view).and_then(|v| ops::get(&v.elements, p)) else { return vec![] };
    kept::problems(doc, d.view, p, e).into_iter().filter(kept::Problem::marked).map(|pr| pr.key).collect()
}

/// "⚠ 1 problem — Show": Show scrolls to the first.
fn problem_foot(ui: &mut Ui, d: &mut CreatorDlg, n: usize, first: &str, pal: &Pal) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), FOOT), egui::Sense::hover());
    let mut ui =
        ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    ui.spacing_mut().item_spacing.x = 4.0;
    let problems = if n == 1 { "problem" } else { "problems" };
    ui.label(RichText::new(format!("⚠ {n} {problems} —")).size(12.0).color(pal.danger));
    let show = RichText::new("Show").size(12.0).color(pal.danger).underline();
    if ui.add(egui::Label::new(show).sense(egui::Sense::click())).clicked() {
        d.insp.reveal = Some(first.to_string());
    }
}

/// "Showing 4 of 48 settings", and how many found keys the element doesn't use, which are
/// listed dim under the rest.
fn showing(n: usize, all: usize, unused: usize) -> String {
    let settings = if all == 1 { "setting" } else { "settings" };
    match unused {
        0 => format!("Showing {n} of {all} {settings}"),
        _ => format!("Showing {n} of {all} {settings}, and {unused} it doesn't use"),
    }
}

/// Every setting of the selected element's kind is shown, not only those shown before "All
/// settings" is opened.
pub fn show_all(d: &mut CreatorDlg) {
    let kind = d.doc.as_ref().and_then(|doc| ops::get(&doc.file.view(d.view)?.elements, d.sel.as_ref()?).cloned());
    if let Some(kind) = kind.and_then(|e| KINDS.iter().find(|k| k.key == e.kind())) {
        d.insp.all.insert(kind.key);
    }
}

/// What the header says about the selection.
fn head(st: &AppState, d: &mut CreatorDlg) -> Option<header::Head> {
    let doc = d.doc.as_ref()?;
    let screen = (units::SCREEN_HEIGHT * d.pv.shape.ratio(), units::SCREEN_HEIGHT);
    let base = d.layer == Layer::Base;
    let view = super::validate::view_name(d.view).to_string();
    let Some(p) = d.sel.clone() else {
        let crumb = vec![(view, None)];
        let (name, kind, count, found, layer) = (String::new(), "", None, None, None);
        let (element, layer_changes) = (false, false);
        return Some(header::Head { name, kind, crumb, count, found, layer, element, layer_changes, base, screen });
    };
    let els = doc.file.view(d.view)?.elements.as_slice();
    let el = ops::get(els, &p)?;
    let word = |e: &Element| match e.common().name.as_str() {
        "" => ops::kind_word(e).to_string(),
        name => name.to_string(),
    };
    let mut at = ElPath::top(p.top);
    let mut crumb = vec![(view, None), (word(ops::get(els, &at)?), Some(at.clone()))];
    for (nest, i) in &p.sub {
        at = at.child(*nest, *i);
        crumb.push((word(ops::get(els, &at)?), Some(at.clone())));
    }
    let id = els.get(p.top).map(|e| e.common().id.clone()).unwrap_or_default();
    let patched = d.layer.set(&doc.file).is_some_and(|o| ops::tables(o, d.view).contains_key(&id));
    let (mut count, mut found, mut layer) = (None, None, None);
    if let Some(kind) = KINDS.iter().find(|k| k.key == el.kind()) {
        let place = Place { parent: parent(&doc.file, d.view, &p), desktop: false, base };
        let shown = shown_stack(d);
        if let Some(t) = d.insp.tables(doc, d.view, &p, &d.layer, &shown) {
            count = Some(row::count(kind, place, &t.shown, &t.defaults));
            if let (Some(q), Some((_, all))) = (search::Query::new(&d.insp.search), count) {
                let hits = search::in_element(&q, kind, place, &t.shown, &t.defaults);
                let here = hits.iter().filter(|f| f.dim.is_none()).count();
                found = Some((here, all, hits.len() - here));
            }
            if !base {
                let n = t.set_by(&layers::Source::of(&d.layer));
                let settings = if n == 1 { "setting" } else { "settings" };
                layer = Some(format!("Editing {} — {n} {settings} changed here", layer_words(&d.layer, st)));
            }
        }
    }
    Some(header::Head {
        name: el.common().name.clone(),
        kind: ops::kind_word(el),
        crumb,
        count,
        found,
        layer,
        element: true,
        layer_changes: patched && p.sub.is_empty(),
        base,
        screen,
    })
}

/// The layer being edited, as the header names it: "the 4:3 shape".
fn layer_words(layer: &Layer, st: &AppState) -> String {
    match layer {
        Layer::Base => "the whole theme".into(),
        Layer::Variant(k) => format!("the variant “{k}”"),
        Layer::Aspect(k) => format!("the {k} shape"),
        Layer::Console(k) => format!("the {} look", super::preview::console_label(k, st)),
    }
}

/// What the preview lays on the view being edited, as the preview itself works it out.
fn shown_stack(d: &CreatorDlg) -> layers::Shown {
    let Some(doc) = d.doc.as_ref() else { return layers::Shown::default() };
    let super::preview::Shown { variant, aspect, console } = d.pv.shown_stack(&doc.file, d.view, &d.layer);
    layers::Shown { variant, aspect, console, scheme: d.pv.scheme.clone() }
}

/// Go to the layer `source` to change the key at `key` there, as "Changes go to" does, and
/// scroll back to its row. A colour scheme is changed on the Colours page.
fn jump(d: &mut CreatorDlg, source: layers::Source, key: String) {
    d.layer = match source {
        layers::Source::Scheme(_) => {
            d.page = super::Page::Colours;
            return;
        }
        layers::Source::Base => Layer::Base,
        layers::Source::Variant(v) => Layer::Variant(v),
        layers::Source::Aspect(a) => {
            d.pv.shape = super::preview::Shape::from_key(&a);
            Layer::Aspect(a)
        }
        layers::Source::Console(k) => {
            d.pv.show_console(&k, d.view);
            Layer::Console(k)
        }
    };
    d.insp.flash = Some(layers::Flash::new(&key, None));
    d.insp.reveal = Some(key);
}

/// Take back what `layer` sets at the key `key` of the element `p`, as one undo step.
fn take_back(doc: &mut Doc, layer: &Layer, view: ViewKind, p: &ElPath, key: &str, banner: &mut Option<Banner>) {
    let note = ops::keys::note_key(&doc.file, view, p, key);
    let mut said = None;
    doc.change_key(&note, 0, "Take a setting back", |f| match ops::keys::reset_key(f, layer, view, p, key) {
        Ok(lost) if !lost.is_empty() => said = Some(lost_words(&lost)),
        Ok(_) => {}
        Err(r) => said = Some(r.0),
    });
    if let Some(text) = said {
        *banner = Some(Banner { text, error: true });
    }
}

/// What a layer couldn't take away, and how to.
fn lost_words(lost: &[String]) -> String {
    format!(
        "Only the theme itself can take away {} — switch “Changes go to” to “The whole theme” for that.",
        lost.join(", ")
    )
}

/// Do what the header was asked.
fn header_asked(ctx: &egui::Context, d: &mut CreatorDlg, asked: header::Asked) {
    if asked.duplicate {
        super::panel::duplicate_selected(d);
    }
    if asked.delete {
        super::panel::delete_selected(d);
    }
    if let Some(at) = asked.select {
        d.sel = at;
    }
    let Some(command) = asked.command else { return };
    let (Some(doc), Some(p)) = (d.doc.as_mut(), d.sel.clone()) else { return };
    let (layer, view) = (d.layer.clone(), d.view);
    match command {
        Command::CopyToml => {
            if let Some(text) = shown_toml(&doc.file, &layer, view, &p) {
                ctx.copy_text(text);
            }
        }
        Command::PasteOver => {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            d.insp.paste = Some((p, ctx.cumulative_pass_nr()));
        }
        Command::OpenGroups | Command::CloseGroups => {
            let open = command == Command::OpenGroups;
            d.insp.groups = Group::ALL.into_iter().map(|g| (g, open)).collect();
            d.insp.everything = false;
        }
        Command::UndoLayer => {
            let id = base_top_id(doc, view, p.top);
            doc.change("Undo the changes for a layer", |f| {
                ops::reset_in_layer(f, &layer, view, &id);
            });
        }
        Command::BackToDefaults => {
            doc.change("Back to the kind's defaults", |f| {
                if let Some(e) = super::panel::view_mut(f, view).and_then(|v| ops::get_mut(&mut v.elements, &p)) {
                    *e = back_to_defaults(e);
                }
            });
        }
    }
}

/// The element `p` as `layer` shows it, as TOML.
fn shown_toml(file: &ThemeFile, layer: &Layer, view: ViewKind, p: &ElPath) -> Option<String> {
    let top = ops::shown_in_layer(file, layer, view, file.view(view)?.elements.get(p.top)?);
    ops::get(std::slice::from_ref(&top), &ElPath { top: 0, sub: p.sub.clone() }).map(element_toml)
}

/// An element of `e`'s kind with nothing set but what makes it this element: its name, its id
/// and its parts.
fn back_to_defaults(e: &Element) -> Element {
    let Ok(t) = e.to_table() else { return e.clone() };
    let kept = ["type", "name", "id", "children", "item_elements"];
    Element::from_table(t.into_iter().filter(|(k, _)| kept.contains(&k.as_str())).collect())
}

/// The text the system's clipboard gave for "Paste over this element", put over the element
/// it was asked for. The answer comes a frame or two later; one that doesn't come is
/// forgotten after a few.
fn take_paste(ctx: &egui::Context, d: &mut CreatorDlg) {
    let Some((p, asked_at)) = d.insp.paste.clone() else { return };
    let text = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Paste(t) => Some(t.clone()),
            _ => None,
        })
    });
    let Some(text) = text else {
        if ctx.cumulative_pass_nr() > asked_at + 10 {
            d.insp.paste = None;
        }
        return;
    };
    d.insp.paste = None;
    if d.sel.as_ref() != Some(&p) {
        return;
    }
    let Some(doc) = d.doc.as_mut() else { return };
    if let Err(text) = paste_over(doc, &d.layer, d.view, &p, &text) {
        d.banner = Some(Banner { text, error: true });
    }
}

/// Put the element `text` describes over the element `p`, as one undo step.
fn paste_over(doc: &mut Doc, layer: &Layer, view: ViewKind, p: &ElPath, text: &str) -> Result<(), String> {
    let new = parse_element(text)?;
    let mut lost = vec![];
    doc.change("Paste over an element", |f| {
        if let Ok(l) = ops::edit_in_layer(f, layer, view, p, |e| *e = new) {
            lost = l;
        }
    });
    if lost.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Only the theme itself can take away {} — switch “Changes go to” to “The whole theme” for that.",
        lost.join(", ")
    ))
}

/// The scroll under the header: the selected element's settings, or the view's own.
fn body(ui: &mut Ui, st: &mut AppState, d: &mut CreatorDlg, pal: &Pal) {
    let ctx = ui.ctx().clone();
    let values = d.pv.binding_values(st, d.doc.as_ref(), d.view);
    let Some(doc) = d.doc.as_ref() else { return };
    // A group is held open for one element: another selection, or none, lets go of it.
    let selected = d.sel.as_ref().map(|p| (d.view, p));
    d.insp.held.take_if(|(of, _)| Some((of.0, &of.1)) != selected);
    let Some(p) = d.sel.clone() else {
        let desktop_theme = &st.desktop_theme;
        let elsewhere = (desktop_theme.key != doc.key).then(|| match desktop_theme.file.theme.name.trim() {
            "" => desktop_theme.key.clone(),
            name => name.to_string(),
        });
        if d.insp.section.is_none() && d.insp.reveal.is_none() {
            if doc.older {
                note(ui, "This theme was made for an older Lodestar. Saving writes it in today's format.", pal);
                ui.add_space(4.0);
            }
            note(ui, "Click an element in the preview or in the list to change it. ＋ Add puts in new ones.", pal);
            ui.add_space(8.0);
            view_settings(ui, d, pal);
        }
        sections::show(ui, d, elsewhere.as_deref(), pal);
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
    let console = match &d.layer {
        Layer::Console(k) => Some(k.clone()),
        _ => shown_stack(d).console,
    };
    let console = console.map(|k| super::preview::console_label(&k, st));
    let problems = d.doc.as_ref().map(|doc| kept::problems(doc, d.view, &p, &shown)).unwrap_or_default();
    let look = Look { values: &values, fonts: &fonts, palette: &palette, console, problems: &problems };
    let asked = settings(ui, st, d, kind, &p, look, pal);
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
        if asked.revealed {
            d.insp.reveal = None;
        }
        if let Some(doc) = d.doc.as_mut() {
            if let Some(flash) = apply(doc, &d.layer, d.view, &p, asked.edits, &mut d.banner) {
                d.insp.flash = Some(flash);
            }
            if let Some(key) = &asked.reset {
                take_back(doc, &d.layer, d.view, &p, key, &mut d.banner);
            }
        }
        if let Some((source, key)) = asked.jump {
            jump(d, source, key);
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

/// What the settings of an element are drawn with besides the element itself.
struct Look<'a> {
    values: &'a HashMap<&'static str, String>,
    fonts: &'a [String],
    palette: &'a Palette,
    /// The name of the console the preview shows.
    console: Option<String>,
    problems: &'a [kept::Problem],
}

/// The settings of the element at `p`, drawn from the rows of its `kind`, and what they asked
/// for.
fn settings(
    ui: &mut Ui,
    st: &AppState,
    d: &mut CreatorDlg,
    kind: &'static Kind,
    p: &ElPath,
    look: Look,
    pal: &Pal,
) -> Option<Asked> {
    let Look { values, fonts, palette, console, problems } = look;
    let shown = shown_stack(d);
    let doc = d.doc.as_ref()?;
    let place = Place { parent: parent(&doc.file, d.view, p), desktop: false, base: d.layer == Layer::Base };
    let tables = d.insp.tables(doc, d.view, p, &d.layer, &shown)?;
    let found = search::Query::new(&d.insp.search)
        .map(|q| search::in_element(&q, kind, place, &tables.shown, &tables.defaults));
    let nothing = found.as_ref().is_some_and(|f| f.iter().all(|f| f.dim.is_some()));
    if nothing {
        ui.add_space(6.0);
        note(ui, &format!("Nothing here matches “{}”.", d.insp.search.trim()), pal);
        if ui.button("✕ Show all settings").clicked() {
            d.insp.search.clear();
        }
    }
    let condition = |cond: &str| {
        let now = d.pv.condition_now(st, Some(doc), d.view, cond);
        controls::condition_line(now.holds, &now.values)
    };
    let mut panel = Panel {
        pal,
        palette,
        body_text: doc.file.desktop.body_text(),
        fonts,
        values,
        condition: Some(&condition),
        view: d.view,
        base: units::Base::new(place.parent, place.desktop, d.pv.shape.ratio()),
        reading: d.insp.reading,
        bind: &mut d.bind,
        pick: &mut d.bind_pick,
        picked: None,
        salt: Id::unique(("ls_creator_insp", d.view, p)),
        top: p.sub.is_empty(),
        unfold: false,
        edits: vec![],
        files: vec![],
        select: None,
        drawn: vec![],
        shows: row::Shows {
            everything: d.insp.everything,
            all: d.insp.all.contains(kind.key),
            groups: &d.insp.groups,
            found: found.as_deref(),
        },
        toggled: None,
        held: d.insp.held.take().map(|(_, groups)| groups).unwrap_or_default(),
        marks: Some(layers::Marks {
            layered: layers::Layered::Element(&tables),
            editing: layers::Source::of(&d.layer),
            console,
        }),
        problems,
        flash: d.insp.flash.as_ref(),
        reveal: d.insp.reveal_now(ui.ctx()),
        revealed: false,
        reset: None,
        jump: None,
        drill: None,
        gutter_unlinks: false,
    };
    row::element(ui, &mut panel, kind, place, &tables.shown, &tables.defaults);
    let (toggled, held, asked) = (panel.toggled, std::mem::take(&mut panel.held), panel.asked());
    if let Some((group, open)) = toggled {
        d.insp.groups.insert(group, open);
    }
    d.insp.held = (!held.is_empty()).then(|| ((d.view, p.clone()), held));
    let hidden = row::hidden(kind, place, &tables.shown, &tables.defaults, problems);
    all_settings(ui, d, kind, hidden, pal);
    if found.is_some() {
        also_in_sections(ui, d, pal);
    }
    Some(asked)
}

/// "▸ All settings (19 more)" under the groups: the rest of the element's settings, each in
/// its own group; "▾ Show fewer settings" puts them away again. Kept per kind.
fn all_settings(ui: &mut Ui, d: &mut CreatorDlg, kind: &Kind, hidden: usize, pal: &Pal) {
    if d.insp.everything {
        return;
    }
    ui.add_space(8.0);
    if search::Query::new(&d.insp.search).is_some() {
        note(ui, "All settings — on while you are searching", pal);
        return;
    }
    let on = d.insp.all.contains(kind.key);
    if !on && hidden == 0 {
        return;
    }
    let words = if on { "▾ Show fewer settings".to_string() } else { format!("▸ All settings ({hidden} more)") };
    let text = RichText::new(words).size(12.5).color(pal.dim);
    if ui.add(egui::Label::new(text).sense(egui::Sense::click())).clicked() {
        if on {
            d.insp.all.remove(kind.key);
        } else {
            d.insp.all.insert(kind.key);
        }
    }
}

/// "Also 4 matches in the theme's own settings — show": the search goes on there.
fn also_in_sections(ui: &mut Ui, d: &mut CreatorDlg, pal: &Pal) {
    let Some(doc) = d.doc.as_ref() else { return };
    let text = d.insp.search.clone();
    let n = d.insp.found_in_sections(doc, &text);
    if n == 0 {
        return;
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let matches = if n == 1 { "match" } else { "matches" };
        ui.label(RichText::new(format!("Also {n} {matches} in the theme's own settings —")).size(11.5).color(pal.dim));
        let show = RichText::new("show").size(11.5).color(pal.accent).underline();
        if ui.add(egui::Label::new(show).sense(egui::Sense::click())).clicked() {
            d.sel = None;
        }
    });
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
/// A number typed past the range the model holds it to is held to it: the row says so for a
/// moment.
fn apply(
    doc: &mut Doc,
    layer: &Layer,
    view: ViewKind,
    p: &ElPath,
    edits: Vec<Edit>,
    banner: &mut Option<Banner>,
) -> Option<layers::Flash> {
    let first = edits.first()?;
    let asked: Vec<(String, f64)> =
        edits.iter().filter_map(|e| Some((e.key.clone(), e.value.as_ref().and_then(number)?))).collect();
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
        *banner = Some(Banner { text: lost_words(&lost), error: true });
    }
    let now = doc.file.view(view).and_then(|v| v.elements.get(p.top)).and_then(|top| {
        let top = ops::shown_in_layer(&doc.file, layer, view, top);
        ops::get(std::slice::from_ref(&top), &ElPath { top: 0, sub: p.sub.clone() })?.to_table().ok()
    })?;
    asked.into_iter().find_map(|(key, typed)| {
        let held = layers::value_at(&now, &key).and_then(number)?;
        let words = match held {
            h if h < typed => format!("The most is {}, so {} is used.", tidy(h), tidy(h)),
            h if h > typed => format!("The least is {}, so {} is used.", tidy(h), tidy(h)),
            _ => return None,
        };
        Some(layers::Flash::new(&key, Some(words)))
    })
}

/// A number as the file writes it.
fn number(v: &toml::Value) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|n| n as f64))
}

/// A number as the panel writes it in words: no needless digits.
fn tidy(x: f64) -> String {
    super::geom::tidy(x as f32).to_string()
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
            padding: Some(Box::new(Sides::symmetric(0.06, 0.03))),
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
    let (Some(doc), Some(p)) = (d.doc.as_ref(), d.sel.clone()) else { return };
    let at = (doc.serial, doc.rev, d.view, p, d.layer.clone());
    ui.add_space(8.0);
    let open = egui::CollapsingHeader::new(RichText::new("Advanced: this element as TOML").size(12.5))
        .id_salt("ls_creator_raw")
        .default_open(d.raw.open)
        .show(ui, |ui| {
            let current = d.raw.toml(at, shown);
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
    let body = text.split_once("[[games.elements]]\n").map_or("", |(_, body)| own_part(body));
    // Nested parts keep their headers, relative to the element.
    headers(body, |line| line.strip_prefix("[[games.elements.").map(|rest| format!("[[{rest}"))).trim_end().to_string()
}

/// `text` with each header line (one that starts with `[` outside a string of several lines)
/// changed by `edit`, where it gives a new line.
fn headers(text: &str, edit: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open = None;
    for line in text.split_inclusive('\n') {
        match edit(line).filter(|_| open.is_none() && line.starts_with('[')) {
            Some(new) => out.push_str(&new),
            None => out.push_str(line),
        }
        open = still_open(line.as_bytes(), open);
    }
    out
}

/// The element's own lines at the start of `body`. When the writer writes the blank theme's
/// every section, its other sections follow the element; the first is a header line that
/// isn't the element's and isn't inside a string of several lines.
fn own_part(body: &str) -> &str {
    let mut open = None;
    let mut end = 0;
    for line in body.split_inclusive('\n') {
        let header =
            line.starts_with('[') && !line.starts_with("[[games.elements.") && !line.starts_with("[games.elements.");
        if header && open.is_none() {
            return &body[..end];
        }
        open = still_open(line.as_bytes(), open);
        end += line.len();
    }
    body
}

/// The quote (`"` or `'`) of the string of several lines left open at the end of the TOML
/// line `b`, given the one open at its start.
fn still_open(b: &[u8], mut open: Option<u8>) -> Option<u8> {
    let three = |i: usize, q: u8| b[i..].starts_with(&[q; 3]);
    let mut i = 0;
    while i < b.len() {
        match open {
            Some(q) if three(i, q) => {
                // Up to two more quotes end the string's own text.
                i += 3 + b[i + 3..].iter().take_while(|&&c| c == q).take(2).count();
                open = None;
            }
            Some(b'"') if b[i] == b'\\' => i += 2,
            Some(_) => i += 1,
            None => match b[i] {
                b'#' => break,
                q @ (b'"' | b'\'') if three(i, q) => (open, i) = (Some(q), i + 3),
                q @ (b'"' | b'\'') => i += 1 + closing(&b[i + 1..], q),
                _ => i += 1,
            },
        }
    }
    open
}

/// Where a string of one line that `quote` opened ends in `b`, its closing quote counted: a
/// backslash takes the next byte with it in a `"` string.
fn closing(b: &[u8], quote: u8) -> usize {
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            c if c == quote => return i + 1,
            b'\\' if quote == b'"' => i += 2,
            _ => i += 1,
        }
    }
    b.len()
}

/// Parse what `element_toml` wrote (or the user typed).
pub fn parse_element(t: &str) -> Result<Element, String> {
    // Text typed here is in the current format, so it says so: the loader reads it within its
    // limits and never upgrades it.
    let wrapped = format!(
        "[theme]\nformat = {}\n\n[[games.elements]]\n{}",
        crate::theme::model::FORMAT,
        headers(t, |line| {
            let nested = line.starts_with("[[") && !line.starts_with("[[games.elements");
            nested.then(|| format!("[[games.elements.{}", &line[2..]))
        })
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
