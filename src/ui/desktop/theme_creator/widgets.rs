//! Small editing widgets the creator's panels share: labelled rows, percentages, colours with
//! the palette's swatches, optional values, text with a value picker.

use super::super::Pal;
use crate::theme::{Brush, Color, Corners, Gradient, Palette, Ref, SLOT_ORDER, palette_slot};
use egui::{RichText, Ui, vec2};

/// Width of the label column of a property row.
pub const LABEL_W: f32 = 100.0;

/// A property row: label on the left, the control on the right.
pub fn row<R>(ui: &mut Ui, label: &str, pal: &Pal, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_sized(vec2(LABEL_W, 20.0), egui::Label::new(RichText::new(label).size(12.5).color(pal.dim)).truncate());
        add(ui)
    })
    .inner
}

/// A section heading inside a panel.
pub fn heading(ui: &mut Ui, text: &str, pal: &Pal) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).size(13.0).strong().color(pal.text));
    ui.add_space(2.0);
}

/// A fraction shown as a percentage (of the screen).
pub fn pct(ui: &mut Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::Response {
    let mut p = *v * 100.0;
    let r = ui.add(
        egui::DragValue::new(&mut p)
            .speed(0.1)
            .range(*range.start() * 100.0..=*range.end() * 100.0)
            .fixed_decimals(1)
            .suffix(" %"),
    );
    if r.changed() {
        *v = super::geom::tidy(p / 100.0);
    }
    r
}

/// `pct` for a number that may follow a palette entry: the value is shown and edited, the name
/// stays, and the next fill decides whether the edit unlinks it (spec §1.10).
pub fn pct_ref(ui: &mut Ui, v: &mut Ref<f32>, range: std::ops::RangeInclusive<f32>) -> egui::Response {
    let mut one = v.get();
    let r = pct(ui, &mut one, range);
    if r.changed() {
        v.set(one);
    }
    r
}

/// `num` for one of those.
#[expect(dead_code, reason = "the settings panel draws these from its rows now")]
pub fn num_ref(
    ui: &mut Ui,
    v: &mut Ref<f32>,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
) -> egui::Response {
    let mut one = v.get();
    let r = num(ui, &mut one, speed, range, decimals);
    if r.changed() {
        v.set(one);
    }
    r
}

/// `opt_num` for one of those.
#[expect(dead_code, reason = "the settings panel draws these from its rows now")]
pub fn opt_num_ref(
    ui: &mut Ui,
    v: &mut Option<Ref<f32>>,
    default: f32,
    percent: bool,
    range: std::ops::RangeInclusive<f32>,
    pal: &Pal,
) -> bool {
    let mut one = v.as_ref().map(Ref::get);
    let changed = opt_num(ui, &mut one, default, percent, range, pal);
    if changed {
        *v = match (one, v.take()) {
            (Some(x), Some(mut r)) => {
                r.set(x);
                Some(r)
            }
            (Some(x), None) => Some(Ref::new(x)),
            (None, _) => None,
        };
    }
    changed
}

/// One radius for every corner, as a percentage (`pct`); 0 leaves the kind's square corners.
pub fn pct_corners(ui: &mut Ui, v: &mut Option<Corners>, range: std::ops::RangeInclusive<f32>) -> egui::Response {
    let mut one = v.as_ref().map_or(0.0, |c| c.top_left.get());
    let r = pct(ui, &mut one, range);
    if r.changed() {
        *v = (one != 0.0).then(|| Corners::all(one));
    }
    r
}

/// One radius for every corner, or the kind's own (`opt_num`).
#[expect(dead_code, reason = "the settings panel draws these from its rows now")]
pub fn opt_corners(
    ui: &mut Ui,
    v: &mut Option<Corners>,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
    pal: &Pal,
) -> bool {
    let mut one = v.as_ref().map(|c| c.top_left.get());
    let changed = opt_num(ui, &mut one, default, true, range, pal);
    if changed {
        *v = one.map(Corners::all);
    }
    changed
}

/// A plain number.
pub fn num(
    ui: &mut Ui,
    v: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
) -> egui::Response {
    ui.add(egui::DragValue::new(v).speed(speed).range(range).fixed_decimals(decimals))
}

pub fn slot_label(k: &str) -> &'static str {
    match k {
        "accent" => "Accent",
        "selection" => "Selection",
        "text" => "Text",
        "text_dim" => "Dim text",
        "accent_text" => "Text on accent",
        "favorite" => "Favourite",
        "danger" => "Warning",
        "background" => "Background",
        "surface" => "Panels",
        "surface_alt" => "Cards",
        "border" => "Borders",
        _ => "",
    }
}

/// A colour: a swatch that opens a picker with the palette's colours, the colour itself and a
/// hex field. Picking a palette colour makes the colour follow it (`link`); the field then says
/// which one it follows. Typing a value in leaves the name for the next fill, which unlinks it.
pub fn color(ui: &mut Ui, target: &mut Ref<Color>, p: &Palette, pal: &Pal) -> bool {
    let mut value = target.get();
    let c = &mut value;
    let mut picked = None;
    let id = ui.next_auto_id();
    let mut rgba = c.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let r = ui.color_edit_button_srgba_unmultiplied(&mut rgba);
        if r.changed() {
            *c = Color(rgba);
        }
        // Palette swatches.
        let btn = ui.add(egui::Button::new(RichText::new("▾").size(11.0)).min_size(vec2(18.0, 18.0)));
        let popup = egui::Popup::menu(&btn).id(id.with("pal"));
        popup.show(|ui| {
            ui.label(RichText::new("Palette colours").size(12.0).color(pal.dim));
            for k in SLOT_ORDER {
                let Some(s) = palette_slot(p, k) else { continue };
                ui.horizontal(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::click());
                    ui.painter().rect_filled(rect, 3.0, s.to_egui());
                    let l = ui.selectable_label(false, slot_label(k));
                    if resp.clicked() || l.clicked() {
                        picked = Some(k);
                        ui.close();
                    }
                });
            }
        });
        let mut hex = c.to_hex();
        let r = ui.add(egui::TextEdit::singleline(&mut hex).desired_width(76.0).font(egui::TextStyle::Monospace));
        if r.changed()
            && let Some(n) = Color::parse(&hex)
        {
            *c = n;
        }
        if let Some(name) = target.name()
            && ui.available_width() > 50.0
        {
            let label = match slot_label(name) {
                "" => name,
                l => l,
            };
            ui.add(egui::Label::new(RichText::new(label).size(11.5).color(pal.dim)).truncate());
        }
    });
    apply_colour(target, value, picked, p)
}

/// How a colour field ends a frame: a palette colour picked from its menu makes the colour
/// follow it (`link`); otherwise the value from the picker or the hex field is taken, which the
/// next fill reads as an edit and unlinks. True when the colour changed.
pub(super) fn apply_colour(target: &mut Ref<Color>, typed: Color, picked: Option<&str>, p: &Palette) -> bool {
    if let Some(name) = picked {
        link(target, p, name);
        return true;
    }
    let changed = typed != target.get();
    if changed {
        target.set(typed);
    }
    changed
}

/// Make `target` follow the palette entry `name` at the transparency it has now: written
/// `"@accent"`, or `"@accent/80"` when it isn't opaque. The entry's value goes in at once, so
/// the field and the preview show it before the next fill. A colour naming an entry the
/// palette hasn't got draws nothing, so its transparency is the one its name asked for.
fn link(target: &mut Ref<Color>, p: &Palette, name: &str) {
    let unresolved = target.name().is_some_and(|n| p.color_named(n).is_none());
    let alpha = if unresolved { target.alpha().unwrap_or(0xff) } else { target.get().0[3] };
    let mut linked = Ref::named(name, (alpha != 0xff).then_some(alpha));
    if let Some(entry) = p.color_named(name) {
        linked.fill(entry);
    }
    *target = linked;
}

/// An optional colour: a switch and the colour.
pub fn opt_color(ui: &mut Ui, c: &mut Option<Ref<Color>>, default: Color, p: &Palette, pal: &Pal) -> bool {
    let before = c.clone();
    ui.horizontal(|ui| {
        let mut on = c.is_some();
        if ui.checkbox(&mut on, "").changed() {
            *c = on.then(|| Ref::new(default));
        }
        if let Some(v) = c {
            color(ui, v, p, pal);
        } else {
            ui.label(RichText::new("none").size(12.0).color(pal.dim));
        }
    });
    *c != before
}

/// An optional fill as one colour (`opt_color`); a gradient shows its average, and choosing a
/// colour replaces it.
pub fn opt_brush(ui: &mut Ui, b: &mut Option<Brush>, default: Color, p: &Palette, pal: &Pal) -> bool {
    let mut c = b.as_ref().map(brush_colour);
    let changed = opt_color(ui, &mut c, default, p, pal);
    if changed {
        *b = c.map(Brush::Solid);
    }
    changed
}

/// The one colour `opt_brush` shows for a fill: a solid fill's own, with the palette entry it
/// follows, so switching the fill off and on or editing beside it keeps the name; a
/// gradient's average.
pub(super) fn brush_colour(b: &Brush) -> Ref<Color> {
    match b {
        Brush::Solid(r) => r.clone(),
        Brush::Gradient(g) => Ref::new(g.average()),
    }
}

/// A paint as one colour or a gradient between two: a switch, then the two colours and their
/// direction. A gradient of more colours is shown as its average and becomes one colour when
/// switched off.
pub fn two_colour_gradient(ui: &mut Ui, paint: &mut Brush, p: &Palette, pal: &Pal) {
    let mut on = matches!(paint, Brush::Gradient(_));
    if ui.checkbox(&mut on, "").changed() {
        *paint = match &*paint {
            Brush::Solid(c) => Brush::Gradient(Gradient::two(c.get().with_alpha(0), c.get(), false)),
            Brush::Gradient(g) => Brush::solid(g.two_colours().map_or_else(|| g.average(), |([_, b], _)| b)),
        };
    }
    if let Brush::Gradient(g) = paint {
        two_colours(ui, g, p, pal);
    }
}

/// An optional gradient laid over something: a switch (on: `on`), then its two colours and
/// their direction.
pub fn opt_gradient(ui: &mut Ui, b: &mut Option<Brush>, on: Gradient, p: &Palette, pal: &Pal) {
    let mut is_on = b.is_some();
    if ui.checkbox(&mut is_on, "").changed() {
        *b = is_on.then_some(Brush::Gradient(on));
    }
    if let Some(Brush::Gradient(g)) = b {
        two_colours(ui, g, p, pal);
    }
}

/// A gradient's two colours and their direction, when it is a gradient of two along an axis.
fn two_colours(ui: &mut Ui, g: &mut Gradient, p: &Palette, pal: &Pal) {
    edit_two_stops(g, |[a, b], horizontal| {
        ui.vertical(|ui| {
            color(ui, a, p, pal) | color(ui, b, p, pal) | ui.checkbox(horizontal, "left to right").changed()
        })
        .inner
    });
}

/// Hand a gradient of two along an axis to `edit` as its two colours, each with the palette
/// entry it follows, and its direction; when `edit` says it changed them, the gradient is
/// made again from them, so an end nobody touched keeps its name.
pub(super) fn edit_two_stops(g: &mut Gradient, edit: impl FnOnce(&mut [Ref<Color>; 2], &mut bool) -> bool) {
    let Some((_, mut horizontal)) = g.two_colours() else { return };
    let stops = g.sorted_stops();
    let mut ends = [stops[0].color.clone(), stops[1].color.clone()];
    if edit(&mut ends, &mut horizontal) {
        let [a, b] = ends;
        *g = Gradient::two(a.get(), b.get(), horizontal);
        g.stops[0].color = a;
        g.stops[1].color = b;
    }
}

/// An optional number (a switch, then the value).
pub fn opt_num(
    ui: &mut Ui,
    v: &mut Option<f32>,
    default: f32,
    percent: bool,
    range: std::ops::RangeInclusive<f32>,
    pal: &Pal,
) -> bool {
    let before = *v;
    ui.horizontal(|ui| {
        let mut on = v.is_some();
        if ui.checkbox(&mut on, "").changed() {
            *v = on.then_some(default);
        }
        match v {
            Some(x) if percent => {
                pct(ui, x, range);
            }
            Some(x) => {
                num(ui, x, 0.01, range, 2);
            }
            None => {
                ui.label(RichText::new("automatic").size(12.0).color(pal.dim));
            }
        }
    });
    *v != before
}

/// One line of text.
pub fn line(ui: &mut Ui, s: &mut String, hint: &str, w: f32) -> egui::Response {
    ui.add(egui::TextEdit::singleline(s).hint_text(hint).desired_width(w))
}

/// A choice among `options` ((value, label)).
pub fn choice<T: PartialEq + Clone>(ui: &mut Ui, id: egui::Id, v: &mut T, options: &[(T, &str)]) -> bool {
    let before = v.clone();
    let cur = options.iter().find(|(o, _)| o == v).map(|(_, l)| *l).unwrap_or("Other");
    egui::ComboBox::from_id_salt(id).selected_text(cur).show_ui(ui, |ui| {
        for (o, l) in options {
            ui.selectable_value(v, o.clone(), *l);
        }
    });
    *v != before
}

/// Two numbers side by side ([x, y]), as percentages.
pub fn pct2(ui: &mut Ui, v: &mut [f32; 2], range: std::ops::RangeInclusive<f32>) -> bool {
    let before = *v;
    pct(ui, &mut v[0], range.clone());
    pct(ui, &mut v[1], range);
    *v != before
}

/// A small dim note.
pub fn note(ui: &mut Ui, text: &str, pal: &Pal) {
    ui.label(RichText::new(text).size(11.5).color(pal.dim));
}

/// The user pressed, released or typed something this frame. Edits from the panels' widgets
/// are taken only then: a widget that rounds or clamps a value on its own (a slider showing
/// whole pixels) never changes a theme nobody touched.
pub fn user_acted(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.pointer.any_down()
            || i.pointer.any_released()
            || i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)))
    })
}
