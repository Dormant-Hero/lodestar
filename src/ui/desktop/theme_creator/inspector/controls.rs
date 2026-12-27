//! The control each kind of setting is edited with, drawn from its descriptor row. A control
//! never changes the theme itself: it asks for an `Edit` of its key, and only when the user
//! acted (`Panel::emit`), so a control that rounds or clamps a value on its own can't change a
//! theme nobody touched.

use super::super::super::Pal;
use super::super::bindings::{self, Use};
use super::super::fields::{Ghost, Group, Limit, Row, Unit, Widget};
use super::super::files::Asset;
use super::super::ops::Nest;
use super::super::widgets::{self, edit_two_stops};
use super::super::{BindTarget, geom};
use super::Slot;
use super::kept::Problem;
use super::layers::{Flash, Marks, Source};
use super::row::Shows;
use super::units::{Base, Reading, Scale};
use crate::theme::limits::Unit as Units;
use crate::theme::render::expr::{filled, without_filters};
use crate::theme::{Brush, Chain, Color, Corners, Palette, PaletteValue, Ref, Sides, ViewKind};
use egui::{Id, RichText, Ui, vec2};
use std::sync::atomic::{AtomicU64, Ordering};
use toml::Value;

/// A change a control asks for: the key at `key` takes `value`, or is taken out.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub key: String,
    pub value: Option<Value>,
    /// The gesture that made it (one drag, one stretch of typing, one click): a gesture's
    /// changes to one key are one undo step.
    pub gesture: u64,
}

/// What the controls of one element share while it is drawn, and what they ask for.
pub struct Panel<'a> {
    pub pal: &'a Pal,
    pub palette: &'a Palette,
    /// The size of a desktop part's text that sets none (`DesktopStyle::body_text`).
    pub body_text: f32,
    /// The fonts a style may name.
    pub fonts: &'a [String],
    /// What a value (what is between its braces, `game.name`) shows now, for the line under a
    /// text that has some.
    pub value: &'a dyn Fn(&str) -> String,
    /// The line under a condition's field for the condition as typed (`condition_line`).
    /// None in a panel that can't read a condition: its field gets no line.
    pub condition: Option<&'a dyn Fn(&str) -> String>,
    pub view: ViewKind,
    pub base: Base,
    pub reading: Reading,
    /// The values picker's target, and the value picked in it.
    pub bind: &'a mut Option<BindTarget>,
    pub pick: &'a mut Option<(Id, String)>,
    /// The field that took the picked value in this frame.
    pub picked: Option<Id>,
    /// The element's own salt for widget ids.
    pub salt: Id,
    /// The element sits at the top of its view (not inside another).
    pub top: bool,
    /// Every table folds open.
    pub unfold: bool,
    pub edits: Vec<Edit>,
    /// Files asked for: what kind, where it goes, the picker's title.
    pub files: Vec<(Asset, Slot, &'static str)>,
    /// A part of this element asked to be selected.
    pub select: Option<(Nest, usize)>,
    /// The keys drawn with a control that can change them, in order.
    pub drawn: Vec<String>,
    /// Which settings are drawn: the groups open, and what a search found.
    pub shows: Shows<'a>,
    /// A group's heading was clicked: it is to be open (true) or closed.
    pub toggled: Option<(Group, bool)>,
    /// The groups held open for this element with nothing set in them (`Memory::held`).
    pub held: Vec<Group>,
    /// Where each value comes from, when the layers are known.
    pub marks: Option<Marks<'a>>,
    /// What there is to say about the element's keys.
    pub problems: &'a [Problem],
    /// A row lit for a moment, and a row to scroll to.
    pub flash: Option<&'a Flash>,
    pub reveal: Option<&'a str>,
    /// The row to scroll to was drawn.
    pub revealed: bool,
    /// A row's reset was clicked: take back what the layer being edited sets at this key.
    pub reset: Option<String>,
    /// Go to the layer that wins at this key, to change it there.
    pub jump: Option<(Source, String)>,
    /// An entry of one of the theme's own lists (a control's look) to open: its key.
    pub drill: Option<String>,
    /// The row being drawn unlinks its value in its reset gutter, so its control offers no
    /// unlink of its own.
    pub gutter_unlinks: bool,
}

#[cfg(test)]
thread_local! {
    /// The writing net's switch: controls behave as if the user acted in every frame.
    pub static FORCE_ACTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The user acted this frame (`widgets::user_acted`).
pub fn acted(ctx: &egui::Context) -> bool {
    #[cfg(test)]
    if FORCE_ACTED.with(std::cell::Cell::get) {
        return true;
    }
    widgets::user_acted(ctx)
}

static GESTURES: AtomicU64 = AtomicU64::new(1);

/// The gesture a change of the control `id` belongs to: a new one when a button was pressed
/// this frame (a click, the start of a drag, a field taking the focus), else the one before.
fn gesture(ui: &Ui, id: Id) -> u64 {
    let id = id.with("gesture");
    let pressed = ui.input(|i| i.pointer.any_pressed());
    ui.data_mut(|d| match d.get_temp::<u64>(id) {
        Some(g) if !pressed => g,
        _ => {
            let g = GESTURES.fetch_add(1, Ordering::Relaxed);
            d.insert_temp(id, g);
            g
        }
    })
}

/// What the controls of one element asked for in a frame.
pub struct Asked {
    pub edits: Vec<Edit>,
    /// An entry of one of the theme's own lists to open.
    pub drill: Option<String>,
    /// Take back what the layer being edited sets at this key.
    pub reset: Option<String>,
    /// Go to the layer that wins at this key.
    pub jump: Option<(Source, String)>,
    /// The row to scroll to was drawn.
    pub revealed: bool,
    pub files: Vec<(Asset, Slot, &'static str)>,
    pub select: Option<(Nest, usize)>,
}

impl Panel<'_> {
    pub fn asked(self) -> Asked {
        Asked {
            drill: self.drill,
            edits: self.edits,
            reset: self.reset,
            jump: self.jump,
            revealed: self.revealed,
            files: self.files,
            select: self.select,
        }
    }

    /// Ask for `key` to take `value`, when the user acted. A value picked for the control `id`
    /// was chosen in the frame before, so it counts whatever this frame holds, as a gesture of
    /// its own.
    pub fn emit(&mut self, ui: &Ui, id: Id, key: &str, value: Option<Value>) {
        let gesture = if self.picked == Some(id) {
            GESTURES.fetch_add(1, Ordering::Relaxed)
        } else if acted(ui.ctx()) {
            gesture(ui, id)
        } else {
            return;
        };
        self.edits.push(Edit { key: key.to_string(), value, gesture });
    }

    /// How the panel names a layer.
    pub fn words(&self, source: &Source) -> String {
        self.marks.as_ref().map_or_else(|| source.words(None), |m| m.words(source))
    }

    pub fn id(&self, key: &str) -> Id {
        self.salt.with(key)
    }
}

/// A value as the descriptor writes it (`adds`, a drawn ghost): TOML when it reads as TOML,
/// else the text itself (`@border`, `#ffffff`).
pub fn literal(s: &str) -> Value {
    toml::from_str::<toml::Table>(&format!("v = {s}"))
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| Value::String(s.to_string()))
}

/// What row `row` shows while unset, with `default` the kind's default for its key and, in a
/// desktop part, `body_text` the size of its texts: None when unset means "none".
pub fn ghost(row: &Row, default: Option<&Value>, body_text: Option<f32>) -> Option<Value> {
    match row.ghost {
        Ghost::TextSize => body_text.map(|size| Value::Float(size.into())).or_else(|| default.cloned()),
        Ghost::Model => default.cloned(),
        Ghost::Drawn { value } => Some(literal(value)),
        Ghost::Absent(_) => None,
    }
}

/// A value that follows a palette colour, as that colour itself: it then stays as it is
/// whatever the palette does.
pub fn unlinked(v: &Value, palette: &Palette) -> Option<Value> {
    let c = colour(v, palette)?;
    Value::try_from(Ref::new(c.get())).ok()
}

/// What switching on a key whose being unset means "none" puts in: a number starts from the
/// one shown while it was unset.
pub fn switched_on(row: &Row) -> Value {
    if let Some(adds) = row.adds {
        return literal(adds);
    }
    match row.widget {
        Widget::Color | Widget::Brush => Value::String("@accent".into()),
        Widget::Bool => Value::Boolean(true),
        Widget::Points2 => Value::Array(vec![Value::Float(0.0); 2]),
        Widget::Choice(choices) => Value::String(choices.first().map_or("", |(w, _)| *w).to_string()),
        Widget::Shorthand(short, _) => switched_on(&Row { widget: *short, adds: None, ..*row }),
        Widget::Table(_) | Widget::Map(_) => Value::Table(toml::Table::new()),
        Widget::List(_) => Value::Array(vec![]),
        Widget::Number { .. } => match row.ghost {
            Ghost::Absent(word) => Value::Float(word.parse().unwrap_or(0.0)),
            _ => Value::Float(0.0),
        },
        Widget::Sides4 => Value::try_from(Sides::all(0.0)).unwrap_or(Value::Float(0.0)),
        Widget::Corners4 => Value::try_from(Corners::all(0.0)).unwrap_or(Value::Float(0.0)),
        _ => Value::String(String::new()),
    }
}

/// The control takes text: unset, it is an empty field rather than a word to switch on.
pub fn takes_text(w: &Widget) -> bool {
    matches!(w, Widget::Text | Widget::Binding | Widget::Condition | Widget::Picture | Widget::Chain)
}

fn as_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Integer(n) => Some(*n as f32),
        Value::Float(x) => Some(*x as f32),
        _ => None,
    }
}

/// `x` as the file writes it: a whole number where the key holds one, else its shortest
/// decimal.
fn number_value(x: f32, like: Option<&Value>, step: f32) -> Value {
    let whole = match like {
        Some(Value::Integer(_)) => true,
        Some(_) => false,
        None => step >= 1.0,
    };
    if whole { Value::Integer(x.round() as i64) } else { Value::Float(format!("{x}").parse().unwrap_or(f64::from(x))) }
}

/// A colour value (`"#4c8dff"`, `"@accent/80"`) as the colour control edits it, holding the
/// palette's colour when it follows a palette entry.
fn colour(v: &Value, palette: &Palette) -> Option<Ref<Color>> {
    let mut r: Ref<Color> = v.clone().try_into().ok()?;
    if let Some(entry) = r.name().and_then(|n| palette.color_named(n)) {
        r.fill(entry);
    }
    Some(r)
}

/// The palette name a value follows (`"@gap"`), if it follows one.
fn named(v: &Value) -> Option<&str> {
    v.as_str().and_then(|s| s.strip_prefix('@'))
}

/// Draw the control of `row` for the key at `key`, showing `shown` (its value, or what it
/// shows while unset).
pub fn control(ui: &mut Ui, p: &mut Panel, row: &Row, key: &str, shown: Option<&Value>) {
    let id = match row.fixed_id {
        Some(fixed) if p.top => Id::unique(fixed),
        _ => p.id(key),
    };
    match row.widget {
        Widget::Number { range, step } => {
            number(ui, p, id, key, shown, row.unit, range, step);
            if row.reference {
                link_number(ui, p, id, key);
            }
        }
        Widget::Points2 => points(ui, p, id, key, shown, row.unit),
        Widget::Sides4 | Widget::Corners4 => number(ui, p, id, key, shown, row.unit, Limit::None, 0.001),
        Widget::Text => text(ui, p, id, key, shown),
        Widget::Binding | Widget::Condition => {
            let kinds = if matches!(row.widget, Widget::Condition) { Use::Flag } else { Use::Text };
            let mut s = shown.and_then(Value::as_str).unwrap_or("").to_string();
            if text_with_values(ui, p, id, &mut s, kinds) {
                p.emit(ui, id, key, (!s.is_empty()).then_some(Value::String(s)));
            }
        }
        Widget::Picture => {
            if let Some(s) = picture(ui, p, id, key, shown.and_then(Value::as_str).unwrap_or(""), row.file_only) {
                p.emit(ui, id, key, (!s.is_empty()).then_some(Value::String(s)));
            }
        }
        Widget::Chain => chain(ui, p, id, key, shown),
        Widget::Font => font(ui, p, id, key, shown),
        Widget::Color => color(ui, p, id, key, shown),
        Widget::Brush => brush(ui, p, id, key, shown),
        Widget::Bool => {
            let mut on = shown.and_then(Value::as_bool).unwrap_or(false);
            if ui.checkbox(&mut on, "").changed() {
                p.emit(ui, id, key, Some(Value::Boolean(on)));
            }
        }
        Widget::Choice(choices) => choice(ui, p, id, key, shown, choices),
        Widget::Shorthand(short, long) => {
            let form = if in_long_form(short, shown) { long } else { short };
            control(ui, p, &Row { widget: *form, ..*row }, key, shown);
        }
        Widget::List(entry) => match entry {
            Widget::Choice(choices) => words(ui, p, id, key, shown, choices),
            _ => toml_text(ui, p, id, key, shown, "none: a TOML list, [ … ]"),
        },
        Widget::Table(_) | Widget::Map(_) => toml_text(ui, p, id, key, shown, "none: a TOML table, { … }"),
        Widget::Children => children(ui, p, key, shown),
    }
}

/// A value of a two-form key is in its long form: a table, or a word where the short form
/// takes a number (`columns = "fit"`).
fn in_long_form(short: &Widget, v: Option<&Value>) -> bool {
    match v {
        Some(Value::Table(_)) => true,
        Some(Value::String(_)) => matches!(short, Widget::Number { .. } | Widget::Bool),
        _ => false,
    }
}

/// The rows the key at `row` folds open to while it holds `v`: a table's, a long form's, a
/// gradient's of more than two colours. None for a key edited in its row.
pub fn folds(row: &Row, v: Option<&Value>) -> Option<&'static [Row]> {
    match (row.widget, v) {
        (Widget::Table(rows), _) => Some(rows),
        (Widget::Shorthand(short, long), v) if in_long_form(short, v) => long.table(),
        (Widget::Brush, Some(v @ Value::Table(_))) => match v.clone().try_into::<Brush>() {
            Ok(Brush::Gradient(g)) if g.two_colours().is_some() => None,
            _ => row.widget.table(),
        },
        _ => None,
    }
}

/// What a folded table holds, in a few words.
pub fn fold_summary(rows: &[Row], v: Option<&Value>) -> String {
    let set = v.and_then(Value::as_table).map_or(0, |t| rows.iter().filter(|r| t.contains_key(r.path)).count());
    match set {
        0 => "nothing set".to_string(),
        n => format!("{n} of {} set", rows.len()),
    }
}

/// The four values of a four-value key, as their rows are labelled, in the file's order.
pub fn four_labels(w: &Widget) -> [(&'static str, &'static str); 4] {
    match w {
        Widget::Corners4 => [
            ("top_left", "Top left"),
            ("top_right", "Top right"),
            ("bottom_right", "Bottom right"),
            ("bottom_left", "Bottom left"),
        ],
        _ => [("left", "Left"), ("top", "Top"), ("right", "Right"), ("bottom", "Bottom")],
    }
}

#[allow(clippy::too_many_arguments)]
fn number(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>, unit: Unit, range: Limit, step: f32) {
    if let Some(name) = v.and_then(named) {
        linked_number(ui, p, id, key, name);
        return;
    }
    let scale = Scale::of(unit, p.base, p.reading);
    let mut shown = scale.shown(v.and_then(as_f32).unwrap_or(0.0));
    let mut drag = egui::DragValue::new(&mut shown).speed(f64::from(step * scale.shown(1.0)));
    let ends = match range {
        Limit::Widget(r) => Some(r),
        limit => limit.held(if p.base == Base::Points { Units::Points } else { Units::Screen }),
    };
    if let Some(r) = ends.filter(|r| r.max < f32::MAX) {
        drag = drag.range(scale.shown(r.min)..=scale.shown(r.max));
    }
    if ui.add_sized(vec2(72.0, 20.0), drag).changed() {
        p.emit(ui, id, key, Some(number_value(scale.stored(shown), v, step)));
    }
}

/// A number that follows a palette entry: the entry's name and what it holds, and a button
/// that keeps the number and stops following.
fn linked_number(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, name: &str) {
    let now = p.palette.number_named(name);
    ui.label(RichText::new(format!("( @{name} )")).size(12.0).color(p.pal.accent));
    if let Some(n) = now {
        ui.label(RichText::new(geom::tidy(n).to_string()).size(12.0).color(p.pal.dim));
        if !p.gutter_unlinks
            && ui.small_button("⛓").on_hover_text("Keep this number and stop following the palette").clicked()
        {
            p.emit(ui, id, key, Some(number_value(n, None, 0.0)));
        }
    }
}

/// "Link to a palette number": the palette's numbers, one of which the key may follow.
fn link_number(ui: &mut Ui, p: &mut Panel, id: Id, key: &str) {
    let names: Vec<&String> =
        p.palette.extra.iter().filter(|(_, v)| matches!(v, PaletteValue::Number(_))).map(|(k, _)| k).collect();
    if names.is_empty() {
        return;
    }
    let button = ui.small_button("▾").on_hover_text("Link to a palette number");
    let mut picked = None;
    egui::Popup::menu(&button).id(id.with("link")).show(|ui| {
        ui.label(RichText::new("Link to a palette number").size(12.0).color(p.pal.dim));
        for name in &names {
            if ui.selectable_label(false, format!("@{name}")).clicked() {
                picked = Some(format!("@{name}"));
            }
        }
    });
    if let Some(name) = picked {
        p.emit(ui, id, key, Some(Value::String(name)));
    }
}

fn points(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>, unit: Unit) {
    let units: [Unit; 2] = match unit {
        Unit::Each([a, b]) => [*a, *b],
        one => [one, one],
    };
    let mut two: Vec<Value> = v.and_then(Value::as_array).cloned().unwrap_or_default();
    two.resize(2, Value::Float(0.0));
    let mut changed = false;
    for (i, unit) in units.into_iter().enumerate() {
        let scale = Scale::of(unit, p.base, p.reading);
        let mut shown = scale.shown(as_f32(&two[i]).unwrap_or(0.0));
        let drag = egui::DragValue::new(&mut shown).speed(f64::from(0.001 * scale.shown(1.0)));
        if ui.add_sized(vec2(72.0, 20.0), drag).changed() {
            two[i] = number_value(scale.stored(shown), Some(&two[i]), 0.0);
            changed = true;
        }
    }
    if changed {
        p.emit(ui, id, key, Some(Value::Array(two)));
    }
}

fn text(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>) {
    let mut s = v.and_then(Value::as_str).unwrap_or("").to_string();
    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(172.0).id(id)).changed() {
        p.emit(ui, id, key, (!s.is_empty()).then_some(Value::String(s)));
    }
}

/// Text that may hold values like `{game.name}`: the field, "＋ Value" for the values picker,
/// and what it shows now under it. True when it changed.
fn text_with_values(ui: &mut Ui, p: &mut Panel, id: Id, s: &mut String, kinds: Use) -> bool {
    let mut changed = false;
    if let Some((pid, picked)) = p.pick.as_ref()
        && *pid == id
    {
        s.push_str(picked);
        *p.pick = None;
        p.picked = Some(id);
        changed = true;
    }
    ui.horizontal(|ui| {
        let w = ui.available_width() - 84.0;
        changed |= ui.add(egui::TextEdit::singleline(s).desired_width(w).id(id)).changed();
        if ui.button("＋ Value").on_hover_text("Insert a value like the game's name").clicked() {
            *p.bind = Some(BindTarget { id, kind: kinds, desktop: p.base == Base::Points });
        }
    });
    let line = match kinds {
        Use::Flag => p.condition.filter(|_| !s.is_empty()).map(|line| line(s)),
        _ => s.contains('{').then(|| now_line(&filled(s, p.value), kinds)),
    };
    if let Some(line) = line {
        ui.label(RichText::new(line).size(11.5).color(p.pal.dim));
    }
    changed
}

/// A file's name, without the folders it is in.
fn file_name(path: &str) -> Option<String> {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned())
}

/// A whole path by its file's name: "…/run.sh". None for anything else.
fn short_path(s: &str) -> Option<String> {
    let whole = s
        .strip_prefix('/')
        .is_some_and(|rest| rest.contains('/') && rest.split('/').all(|part| !part.is_empty() && part.trim() == part));
    whole.then(|| file_name(s).map_or_else(|| s.to_string(), |n| format!("…/{n}")))
}

/// "Now: …", what a text with values shows for the selected game: a picture, or any other
/// whole path, by its file's name, not the folders it is in.
fn now_line(now: &str, kinds: Use) -> String {
    let now = match (now.trim(), kinds) {
        ("", _) => "(empty for this game)".to_string(),
        (path, Use::Picture) => format!("a picture ({})", file_name(path).unwrap_or_default()),
        (path, _) => short_path(path).unwrap_or_else(|| now.to_string()),
    };
    format!("Now: {now}").chars().take(120).collect()
}

/// The line under a condition: whether it holds for the selected game, and what each value in
/// it is ("Now: false · {game.installed} is empty (false)").
pub fn condition_line(holds: bool, values: &[(String, String)]) -> String {
    let mut line = format!("Now: {holds}");
    for (key, value) in values {
        let value = match value.trim() {
            "" => bindings::find(without_filters(key)).map_or_else(|| "empty".to_string(), |b| bindings::shown(b, "")),
            v => format!("“{}”", short_path(v).unwrap_or_else(|| v.to_string())),
        };
        line.push_str(&format!(" · {{{key}}} is {value}"));
    }
    line.chars().take(120).collect()
}

/// The mode of `visible_if` / `hidden_if`: always, while a value is there, while it is
/// missing, or by a condition. Picking another mode moves the value between the two keys.
pub fn condition_mode(ui: &mut Ui, p: &mut Panel, visible_if: Option<&str>, hidden_if: Option<&str>) {
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Always,
        Has,
        Lacks,
        Custom,
    }
    let single = |s: &str| {
        let t = s.trim();
        t.starts_with('{') && t.ends_with('}') && t.matches('{').count() == 1
    };
    let mode = match (visible_if, hidden_if) {
        (None, None) => Mode::Always,
        (Some(v), None) if single(v) => Mode::Has,
        (None, Some(h)) if single(h) => Mode::Lacks,
        _ => Mode::Custom,
    };
    let mut m = mode;
    let id = p.id("visible_if").with("mode");
    let options = [
        (Mode::Always, "Always"),
        (Mode::Has, "When a value is there"),
        (Mode::Lacks, "When a value is missing"),
        (Mode::Custom, "When… (a condition)"),
    ];
    if !widgets::choice(ui, id, &mut m, &options) {
        return;
    }
    let either = || Some(Value::String(visible_if.or(hidden_if).unwrap_or("{art.logo}").to_string()));
    let (shows, hidden) = match m {
        Mode::Always => (None, None),
        Mode::Has => (either(), None),
        Mode::Lacks => (None, either()),
        Mode::Custom => (
            Some(Value::String(visible_if.unwrap_or("{game.achievementstotal} > 0").to_string())),
            hidden_if.map(|h| Value::String(h.to_string())),
        ),
    };
    p.emit(ui, id, "visible_if", shows);
    p.emit(ui, id, "hidden_if", hidden);
}

/// The pictures a picture key may name in the view being edited: (value, words). The game's
/// background only as a picture's own `path`, the one place it is put in.
pub(super) fn picture_sources(view: ViewKind, key: &str) -> Vec<(&'static str, &'static str)> {
    let mut options: Vec<(&str, &str)> = if view == ViewKind::Collections {
        vec![
            ("{collection.hero}", "A recent game's background"),
            ("{collection.cover}", "A recent game's cover"),
            ("{collection.logo}", "A recent game's logo"),
        ]
    } else {
        let backdrop = (key == "path").then_some(("{game.backdrop}", "The game's background"));
        backdrop
            .into_iter()
            .chain([
                ("{art.cover}", "Cover"),
                ("{art.hero}", "Background"),
                ("{art.logo}", "Logo"),
                ("{art.banner}", "Banner"),
                ("{art.icon}", "Icon"),
                ("{game.consoleart.mark}", "Its console's name badge"),
                ("{game.consoleart.device}", "Its console's device"),
            ])
            .collect()
    };
    options.extend([
        ("{collection.art.card}", "Console card"),
        ("{collection.art.hero}", "Console background"),
        ("{collection.art.mark}", "Console name badge"),
        ("{collection.art.device}", "Console device"),
    ]);
    options
}

/// A picture: one of the game's or the console's, a file of the theme (brought in with
/// "File…"), or any value typed in. `file_only`: a file of the theme or none, nothing else
/// offered. The new value when it changed.
fn picture(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, now: &str, file_only: bool) -> Option<String> {
    let options = if file_only { vec![] } else { picture_sources(p.view, key) };
    let mut s = now.to_string();
    let mut chosen = None;
    let mut pick_file = false;
    ui.horizontal(|ui| {
        let cur = options.iter().find(|(k, _)| *k == s).map(|(_, l)| *l).unwrap_or(match s.trim() {
            "" => "None",
            t if t.contains('{') => "Custom",
            _ => "A file",
        });
        egui::ComboBox::from_id_salt(id.with("source")).selected_text(cur).width(150.0).show_ui(ui, |ui| {
            for (k, l) in &options {
                if ui.selectable_label(s == *k, *l).clicked() {
                    chosen = Some(k.to_string());
                }
            }
            if file_only {
                if ui.selectable_label(cur == "A file", "A file").clicked() {
                    pick_file = true;
                }
            } else {
                ui.separator();
            }
            if ui.selectable_label(s.is_empty(), "None").clicked() {
                chosen = Some(String::new());
            }
        });
        pick_file |= ui.small_button("File…").on_hover_text("Pick a picture file (copied into the theme)").clicked();
    });
    if pick_file {
        p.files.push((Asset::Picture, Slot::Key(key.to_string()), "Choose a picture"));
    }
    let typed = if file_only {
        ui.add(egui::TextEdit::singleline(&mut s).desired_width(ui.available_width()).id(id)).changed()
    } else {
        text_with_values(ui, p, id, &mut s, Use::Picture)
    };
    match chosen {
        Some(c) if c != now => Some(c),
        _ => typed.then_some(s),
    }
}

/// A picture's video entry that plays the game's own video.
const GAME_VIDEO: &str = "{art.video}";

/// Pictures tried in order: the first as a picture, the ones after it one per line.
fn chain(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>) {
    let mut c: Chain = v.cloned().and_then(|v| v.try_into().ok()).unwrap_or_default();
    let (first, rest) = c.split();
    let (first, mut rest) = (first.to_string(), rest.join("\n"));
    let picked = picture(ui, p, id, key, &first, false);
    ui.label(RichText::new("If it's missing, try (one per line)").size(11.5).color(p.pal.dim));
    let more = egui::TextEdit::multiline(&mut rest).desired_rows(1).desired_width(f32::INFINITY).id(id.with("rest"));
    let typed = ui.add(more).changed();
    let mut game_video = false;
    if key == "path" {
        ui.horizontal(|ui| {
            if ui.small_button("Video…").on_hover_text("Pick a video file (copied into the theme)").clicked() {
                p.files.push((Asset::Video, Slot::Video, "Choose a video"));
            }
            let has = c.video() == Some(GAME_VIDEO);
            let videos: Vec<&str> = c.videos().collect();
            if !videos.is_empty() {
                let words = videos.join(", then ");
                ui.label(RichText::new(format!("Plays {words}")).size(11.5).color(p.pal.dim));
            }
            let tip = "Play the game's own clip or trailer (players add them in Lodestar); games without one \
                       show the pictures";
            if ui.add_enabled(!has, egui::Button::new("The game's video").small()).on_hover_text(tip).clicked() {
                game_video = true;
            }
        });
    }
    if game_video {
        c.put_video_first(GAME_VIDEO);
    } else if picked.is_none() && !typed {
        return;
    }
    if let Some(first) = picked {
        c.set_first(first);
    }
    if typed {
        c.set_rest(rest.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect());
    }
    let value =
        Value::try_from(&c).ok().filter(|v| v.as_str() != Some("") && v.as_array().is_none_or(|a| !a.is_empty()));
    p.emit(ui, id, key, value);
}

fn font(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>) {
    let cur = v.and_then(Value::as_str).unwrap_or("regular").to_string();
    let label = |f: &str| match f {
        "regular" => "Regular".to_string(),
        "bold" => "Bold".to_string(),
        "title" => "Title".to_string(),
        other => other.to_string(),
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id).selected_text(label(&cur)).width(172.0).show_ui(ui, |ui| {
        for f in p.fonts {
            if ui.selectable_label(cur == *f, label(f)).clicked() {
                chosen = Some(f.clone());
            }
        }
    });
    if let Some(f) = chosen.filter(|f| *f != cur) {
        p.emit(ui, id, key, Some(Value::String(f)));
    }
}

/// A colour: the swatch, the palette's colours to follow one, the hex value (`widgets::color`),
/// and, while it follows one, a button that keeps the colour and stops following.
fn color(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>) {
    let mut c = v.and_then(|v| colour(v, p.palette)).unwrap_or_else(|| Ref::new(Color([0, 0, 0, 0])));
    let before = c.clone();
    let mut changed = widgets::color(ui, &mut c, p.palette, p.pal);
    if c.name().is_some()
        && !p.gutter_unlinks
        && ui.small_button("⛓").on_hover_text("Keep this colour and stop following the palette").clicked()
    {
        c = Ref::new(c.get());
        changed = true;
    }
    if changed {
        settle(&before, &mut c, p.palette);
        if let Ok(v) = Value::try_from(&c) {
            p.emit(ui, id, key, Some(v));
        }
    }
}

/// A colour as the file is to hold it after an edit: a value typed over a palette colour no
/// longer follows it, unless only its transparency changed (`"@accent/80"`); a palette colour
/// picked over a see-through one is followed as it is, not as an invisible link.
fn settle(before: &Ref<Color>, c: &mut Ref<Color>, palette: &Palette) {
    let now = c.get();
    let Some(name) = c.name().map(str::to_string) else { return };
    let entry = palette.color_named(&name);
    if c.edited() {
        *c = match entry {
            Some(e) if e.0[..3] == now.0[..3] => {
                let mut kept = Ref::named(&name, (now.0[3] != 0xff).then_some(now.0[3]));
                kept.fill(e);
                kept
            }
            _ => Ref::new(now),
        };
    } else if before.name().is_none()
        && c.alpha() == Some(0)
        && let Some(e) = entry
    {
        *c = Ref::named(&name, None);
        c.fill(e);
    }
}

/// A colour, or a gradient of two colours along an axis edited in place (any other gradient
/// folds open as its rows, see `folds`).
fn brush(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>) {
    let Some(Ok(Brush::Gradient(mut g))) = v.filter(|v| v.is_table()).map(|v| v.clone().try_into::<Brush>()) else {
        color(ui, p, id, key, v);
        return;
    };
    let (palette, pal) = (p.palette, p.pal);
    let mut changed = false;
    edit_two_stops(&mut g, |ends, horizontal| {
        ui.vertical(|ui| {
            for end in ends.iter_mut() {
                if let Some(entry) = end.name().and_then(|n| palette.color_named(n)) {
                    end.fill(entry);
                }
                let before = end.clone();
                if widgets::color(ui, end, palette, pal) {
                    settle(&before, end, palette);
                    changed = true;
                }
            }
            changed |= ui.checkbox(horizontal, "left to right").changed();
        });
        changed
    });
    if changed && let Ok(v) = Value::try_from(Brush::Gradient(g)) {
        p.emit(ui, id, key, Some(v));
    }
}

/// One of a list of words. A value of the theme's own that isn't one of them (a custom date
/// format) is shown as it is and kept until another word is picked; none is "Not set".
fn choice(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>, choices: &[(&str, &str)]) {
    let cur = v.map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).unwrap_or_default();
    let shown = match choices.iter().find(|(w, _)| *w == cur) {
        Some((_, l)) => l.to_string(),
        None if v.is_none() => "Not set".to_string(),
        None => format!("Custom: {cur}"),
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(172.0).truncate().show_ui(ui, |ui| {
        for (w, l) in choices {
            if ui.selectable_label(*w == cur, *l).clicked() {
                chosen = Some(*w);
            }
        }
    });
    if let Some(w) = chosen.filter(|w| *w != cur) {
        p.emit(ui, id, key, Some(Value::String(w.to_string())));
    }
}

/// A list of words from `choices`, each ticked on or off; one ticked on goes at the end.
fn words(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>, choices: &[(&str, &str)]) {
    let mut list: Vec<Value> = v.and_then(Value::as_array).cloned().unwrap_or_default();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(180.0);
        for (w, l) in choices {
            let mut on = list.iter().any(|x| x.as_str() == Some(w));
            if ui.checkbox(&mut on, *l).changed() {
                if on {
                    list.push(Value::String(w.to_string()));
                } else {
                    list.retain(|x| x.as_str() != Some(w));
                }
                changed = true;
            }
        }
    });
    if changed {
        p.emit(ui, id, key, Some(Value::Array(list)));
    }
}

/// A value of the theme's own shape (a list of tables, a map) as its TOML: what is typed is
/// taken once it reads, and until then the reason it doesn't is shown under it. `hint` stands
/// in the field while it is empty.
fn toml_text(ui: &mut Ui, p: &mut Panel, id: Id, key: &str, v: Option<&Value>, hint: &str) {
    let now = v.map(Value::to_string).unwrap_or_default();
    let kept = ui.data(|d| d.get_temp::<(String, String)>(id)).filter(|(made, _)| *made == now);
    let mut text = kept.map_or_else(|| now.clone(), |(_, t)| t);
    let field = egui::TextEdit::multiline(&mut text)
        .desired_rows(1)
        .desired_width(172.0)
        .font(egui::TextStyle::Monospace)
        .hint_text(hint)
        .id(id);
    let read = |text: &str| match text.trim() {
        "" => Some(None),
        t => toml::from_str::<toml::Table>(&format!("v = {t}")).ok().map(|mut t| t.remove("v")),
    };
    if ui.add(field).changed() {
        ui.data_mut(|d| d.insert_temp(id, (now.clone(), text.clone())));
        if let Some(value) = read(&text) {
            p.emit(ui, id, key, value);
        }
    }
    if read(&text).is_none() {
        ui.label(RichText::new("Not quite right yet: it is taken once it reads").size(11.5).color(p.pal.danger));
    }
}

/// The parts inside this element: a button for each that selects it.
fn children(ui: &mut Ui, p: &mut Panel, key: &str, v: Option<&Value>) {
    let nest = if key == "item_elements" { Nest::Items } else { Nest::Children };
    let parts = v.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    ui.vertical(|ui| {
        let count = match parts.len() {
            0 => "none yet".to_string(),
            1 => "1 part".to_string(),
            n => format!("{n} parts"),
        };
        ui.label(RichText::new(count).size(12.0).color(p.pal.dim));
        for (i, part) in parts.iter().enumerate() {
            let word = |k: &str| part.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
            let label = match (word("name").or(word("id")), word("type")) {
                (Some(name), Some(kind)) => format!("{name} ({kind})"),
                (Some(name), None) => name.to_string(),
                (None, kind) => kind.unwrap_or("a part").to_string(),
            };
            if ui.small_button(label).on_hover_text("Select it").clicked() {
                p.select = Some((nest, i));
            }
        }
    });
}

#[cfg(test)]
pub(super) mod tests;
