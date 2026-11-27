//! The ranges a theme's numbers and lists are held to. A theme can come from anyone, so a value
//! that would make drawing slow or huge (a carousel showing a billion items, a font as tall as
//! a building, a gradient of a million stops) is brought into its range when the theme loads,
//! and a note names the key, the value and the range.
//!
//! Each clamped key has one `pub const` here, the one source of its range. A key whose range
//! depends on the view's unit has a `ByUnit`: screen views size in fractions of the screen
//! height, desktop parts in points.
//!
//! `hold` runs on the loaded table, before it is read: so the elements of every view and the
//! patches of every variant, screen shape and console look are held to the same ranges, and a
//! count past its most never reaches the model.

use super::notes::{Note, NoteKind};
use std::collections::HashMap;
use toml::{Table, Value};

/// The values a key may take, both ends included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    const fn new(min: f32, max: f32) -> Range {
        Range { min, max }
    }
}

/// A range per unit of the view that holds the key. `widest` takes either unit, for a value
/// shared by views of both kinds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ByUnit {
    pub screen: Range,
    pub points: Range,
    pub widest: Range,
}

/// The unit a view sizes its elements in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Screen,
    Points,
}

impl ByUnit {
    pub fn of(self, unit: Unit) -> Range {
        match unit {
            Unit::Screen => self.screen,
            Unit::Points => self.points,
        }
    }
}

const fn by_unit(screen: Range, points: Range) -> ByUnit {
    let widest = Range::new(screen.min.min(points.min), screen.max.max(points.max));
    ByUnit { screen, points, widest }
}

/// A carousel's items drawn before and after the selected one.
pub const ITEMS_AROUND: Range = Range::new(0.0, 50.0);
pub const VISIBLE_ITEMS: Range = Range::new(1.0, 50.0);
pub const COLUMNS: Range = Range::new(1.0, 50.0);
pub const MAX_ROWS: Range = Range::new(1.0, 50.0);
pub const ROW_ITEMS: Range = Range::new(1.0, 200.0);
/// The badge lines and the badges on each.
pub const BADGE_LINES: Range = Range::new(1.0, 20.0);
pub const BADGES_PER_LINE: Range = Range::new(1.0, 50.0);
/// A text list's row height, a fraction of the screen height.
pub const ROW_HEIGHT: Range = Range::new(0.005, f32::MAX);
pub const MAX_LINES: Range = Range::new(1.0, 500.0);
pub const FONT_SIZE: ByUnit =
    ByUnit { screen: Range::new(0.002, 0.5), points: Range::new(1.0, 400.0), widest: Range::new(0.002, 400.0) };
pub const LINE_SPACING: Range = Range::new(0.3, 10.0);
pub const LETTER_SPACING: Range = Range::new(-1.0, 10.0);
pub const BLUR: ByUnit = by_unit(Range::new(0.0, 0.1), Range::new(0.0, 100.0));
pub const SHADOW_BLUR: ByUnit = BLUR;
pub const SHADOW_SPREAD: ByUnit = BLUR;
pub const GLOW_BLUR: ByUnit = BLUR;
pub const SELECTED_SCALE: Range = Range::new(0.05, 8.0);

/// The rows of a rows element.
pub const ROWS: usize = 50;
/// The badges a badges element lists.
pub const BADGE_SLOTS: usize = 32;
/// The stops of one gradient.
pub const STOPS: usize = 64;
/// The tiles one tiled picture draws; past them the tiles grow.
pub const TILES: usize = 16_384;
/// The tallest text drawn, in pixels.
pub const FONT_PX: f32 = 512.0;
/// The widest and tallest picture made from a drawing (SVG), in pixels, and its most bytes.
pub const RASTER_SIDE: u32 = 8_192;
pub const RASTER_BYTES: usize = 64 << 20;

/// Hold the theme table `t` (current format) to the ranges, with a note for each value changed.
pub(super) fn hold(t: &mut Table) -> Vec<Note> {
    let mut out = vec![];
    let mut kinds = HashMap::new();
    for view in VIEWS {
        if let Some(els) = elements_of(t.get(view)) {
            kinds_by_id(view, els, &mut kinds);
        }
    }
    for view in VIEWS {
        if let Some(els) = elements_mut(t.get_mut(view)) {
            elements(&format!("[{view}]"), "", els, Unit::Screen, &mut out);
        }
    }
    if let Some(Value::Table(parts)) = t.get_mut("desktop").and_then(|d| d.get_mut("views")) {
        for (part, v) in parts.iter_mut() {
            if let Some(els) = elements_mut(Some(v)) {
                elements(&format!("[desktop.views.{part}]"), "", els, Unit::Points, &mut out);
            }
        }
    }
    for set in ["variants", "aspects", "overrides"] {
        let Some(Value::Table(sets)) = t.get_mut(set) else { continue };
        for (name, s) in sets.iter_mut() {
            for view in VIEWS {
                let Some(Value::Table(patches)) = s.get_mut(view) else { continue };
                for (id, p) in patches.iter_mut() {
                    if let Value::Table(p) = p {
                        let kind = kinds.get(&(view, id.clone())).map(String::as_str);
                        let place = format!("[{set}.{name}.{view}] {id}");
                        element(&place, p, kind, Unit::Screen, &mut out);
                    }
                }
            }
        }
    }
    out
}

const VIEWS: [&str; 4] = ["collections", "games", "details", "home"];
const NESTED: [&str; 2] = ["children", "item_elements"];
const TEXT_STYLES: [&str; 4] = ["style", "item_text_style", "title_style", "fallback_style"];

fn elements_of(v: Option<&Value>) -> Option<&Vec<Value>> {
    v?.get("elements")?.as_array()
}

fn elements_mut(v: Option<&mut Value>) -> Option<&mut Vec<Value>> {
    v?.get_mut("elements")?.as_array_mut()
}

/// Every element's kind by its id, nested ones too: a patch names its element by id.
fn kinds_by_id(view: &'static str, els: &[Value], out: &mut HashMap<(&'static str, String), String>) {
    for e in els {
        if let (Some(id), Some(kind)) = (e.get("id").and_then(Value::as_str), e.get("type").and_then(Value::as_str)) {
            out.insert((view, id.to_string()), kind.to_string());
        }
        for n in NESTED {
            if let Some(a) = e.get(n).and_then(Value::as_array) {
                kinds_by_id(view, a, out);
            }
        }
    }
}

/// The elements `els` of a view, `parent` the place of the element holding them.
fn elements(view: &str, parent: &str, els: &mut [Value], unit: Unit, out: &mut Vec<Note>) {
    for (i, e) in els.iter_mut().enumerate() {
        let Value::Table(e) = e else { continue };
        let own = match e.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => format!("#{i}"),
        };
        let at = if parent.is_empty() { own } else { format!("{parent}/{own}") };
        let kind = e.get("type").and_then(Value::as_str).map(str::to_string);
        element(&format!("{view} {at}"), e, kind.as_deref(), unit, out);
        for n in NESTED {
            if let Some(Value::Array(a)) = e.get_mut(n) {
                elements(view, &at, a, unit, out);
            }
        }
    }
}

/// One element's table (or a patch of one), `kind` its type when known.
fn element(place: &str, e: &mut Table, kind: Option<&str>, unit: Unit, out: &mut Vec<Note>) {
    let mut c = Clamp { place: format!("{place}."), out };
    c.not_finite(e, "");
    match kind {
        Some("carousel") => {
            c.number(e, "visible_items", VISIBLE_ITEMS);
            if let Some(Value::Array(a)) = e.get_mut("items_around") {
                for (i, v) in a.iter_mut().enumerate() {
                    c.value(&format!("items_around[{i}]"), v, ITEMS_AROUND);
                }
            }
        }
        Some("grid") => c.number(e, "columns", COLUMNS),
        Some("rows") => {
            c.number(e, "max_rows", MAX_ROWS);
            c.number(e, "row_items", ROW_ITEMS);
            c.count(e, "rows", ROWS);
        }
        Some("badges") => {
            c.number(e, "lines", BADGE_LINES);
            c.number(e, "per_line", BADGES_PER_LINE);
            c.count(e, "slots", BADGE_SLOTS);
        }
        Some("textlist") => c.number(e, "row_height", ROW_HEIGHT),
        Some("text") => c.number(e, "max_lines", MAX_LINES),
        _ => {}
    }
    if matches!(kind, Some("carousel" | "grid" | "rows")) {
        c.number(e, "selected_scale", SELECTED_SCALE);
    }
    c.number(e, "blur", BLUR.of(unit));
    if let Some(Value::Table(g)) = e.get_mut("selected_glow") {
        c.number_in(g, "selected_glow.", "blur", GLOW_BLUR.of(unit));
    }
    if let Some(Value::Table(s)) = e.get_mut("shadow") {
        c.number_in(s, "shadow.", "blur", SHADOW_BLUR.of(unit));
        c.number_in(s, "shadow.", "spread", SHADOW_SPREAD.of(unit));
    }
    for key in TEXT_STYLES {
        let Some(Value::Table(s)) = e.get_mut(key) else { continue };
        let at = format!("{key}.");
        c.number_in(s, &at, "font_size", FONT_SIZE.of(unit));
        c.number_in(s, &at, "line_spacing", LINE_SPACING);
        c.number_in(s, &at, "letter_spacing", LETTER_SPACING);
        if let Some(Value::Table(sh)) = s.get_mut("shadow") {
            c.number_in(sh, &format!("{at}shadow."), "blur", SHADOW_BLUR.of(unit));
        }
    }
    c.stops(e, "");
}

struct Clamp<'a> {
    /// The element's place and a dot, ready for a key.
    place: String,
    out: &'a mut Vec<Note>,
}

impl Clamp<'_> {
    fn note(&mut self, key: &str, kind: NoteKind) {
        self.out.push(Note { key: format!("{}{key}", self.place), kind });
    }

    fn number(&mut self, t: &mut Table, key: &str, range: Range) {
        self.number_in(t, "", key, range);
    }

    fn number_in(&mut self, t: &mut Table, at: &str, key: &str, range: Range) {
        if let Some(v) = t.get_mut(key) {
            self.value(&format!("{at}{key}"), v, range);
        }
    }

    /// Bring the number `v` into `range` (anything else is left to the reader).
    fn value(&mut self, key: &str, v: &mut Value, range: Range) {
        let (min, max) = (f64::from(range.min), f64::from(range.max));
        let value = match v {
            Value::Integer(i) => *i as f64,
            Value::Float(f) => *f,
            _ => return,
        };
        if (min..=max).contains(&value) {
            return;
        }
        let held = value.clamp(min, max);
        // A whole number stays one (a count reads only those); an end between them is written as it is.
        *v = if v.is_integer() && held.fract() == 0.0 { Value::Integer(held as i64) } else { Value::Float(held) };
        self.note(key, NoteKind::Clamped { value, range });
    }

    /// Keep the first `most` entries of the list at `key`.
    fn count(&mut self, t: &mut Table, key: &str, most: usize) {
        if let Some(Value::Array(a)) = t.get_mut(key)
            && a.len() > most
        {
            let count = a.len();
            a.truncate(most);
            self.note(key, NoteKind::Trimmed { count, kept: most });
        }
    }

    /// Every gradient's stops in `t` and the tables below it (not its nested elements).
    fn stops(&mut self, t: &mut Table, at: &str) {
        for (k, v) in t.iter_mut() {
            if NESTED.contains(&k.as_str()) && at.is_empty() {
                continue;
            }
            match v {
                Value::Array(a) if k == "stops" && a.len() > STOPS => {
                    let count = a.len();
                    a.truncate(STOPS);
                    self.note(&format!("{at}{k}"), NoteKind::Trimmed { count, kept: STOPS });
                }
                Value::Table(sub) => self.stops(sub, &format!("{at}{k}.")),
                _ => {}
            }
        }
    }

    /// Take out every key of `t` (and the tables below it, not its nested elements) that holds
    /// a number that isn't finite, alone or in a list: the key keeps its default.
    fn not_finite(&mut self, t: &mut Table, at: &str) {
        fn finite(v: &Value) -> bool {
            match v {
                Value::Float(f) => f.is_finite(),
                Value::Array(a) => a.iter().all(|v| v.is_table() || finite(v)),
                _ => true,
            }
        }
        let bad: Vec<String> = t.iter().filter(|(_, v)| !finite(v)).map(|(k, _)| k.clone()).collect();
        for k in bad {
            t.remove(&k);
            self.note(&format!("{at}{k}"), NoteKind::NotFinite);
        }
        for (k, v) in t.iter_mut() {
            if NESTED.contains(&k.as_str()) && at.is_empty() {
                continue;
            }
            match v {
                Value::Table(sub) => self.not_finite(sub, &format!("{at}{k}.")),
                Value::Array(a) => {
                    for (i, v) in a.iter_mut().enumerate() {
                        if let Value::Table(sub) = v {
                            self.not_finite(sub, &format!("{at}{k}[{i}]."));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeFile;

    fn limited(src: &str) -> (ThemeFile, Vec<Note>) {
        let (file, notes) = ThemeFile::load(src).unwrap();
        let limits = notes
            .into_iter()
            .filter(|n| matches!(n.kind, NoteKind::Clamped { .. } | NoteKind::Trimmed { .. } | NoteKind::NotFinite))
            .collect();
        (file, limits)
    }

    fn el(kind: &str, keys: &str) -> String {
        format!("[[games.elements]]\ntype = \"{kind}\"\nid = \"e\"\n{keys}\n")
    }

    #[test]
    fn each_range_keeps_its_ends_and_brings_a_value_past_them_back() {
        let cases: [(&str, &str, Range); 13] = [
            ("carousel", "visible_items", VISIBLE_ITEMS),
            ("carousel", "selected_scale", SELECTED_SCALE),
            ("grid", "columns", COLUMNS),
            ("rows", "max_rows", MAX_ROWS),
            ("rows", "row_items", ROW_ITEMS),
            ("badges", "lines", BADGE_LINES),
            ("badges", "per_line", BADGES_PER_LINE),
            ("textlist", "row_height", ROW_HEIGHT),
            ("text", "max_lines", MAX_LINES),
            ("rect", "blur", BLUR.screen),
            ("text", "style.font_size", FONT_SIZE.screen),
            ("text", "style.line_spacing", LINE_SPACING),
            ("text", "style.letter_spacing", LETTER_SPACING),
        ];
        let line = |key: &str, v: f64| match key.split_once('.') {
            Some((t, k)) => format!("{t} = {{ {k} = {v:?} }}"),
            None => format!("{key} = {v:?}"),
        };
        for (kind, key, range) in cases {
            for end in [range.min, range.max] {
                let (_, notes) = limited(&el(kind, &line(key, f64::from(end))));
                assert!(notes.is_empty(), "{kind} {key} = {end}: {notes:?}");
            }
            let past = [f64::from(range.min) - 1.0, f64::from(range.max) * 2.0 + 1.0];
            for value in past.into_iter().filter(|v| v.abs() < 1e30) {
                let (_, notes) = limited(&el(kind, &line(key, value)));
                assert_eq!(
                    notes,
                    [Note { key: format!("[games] e.{key}"), kind: NoteKind::Clamped { value, range } }],
                    "{kind} {key} = {value}"
                );
            }
        }
    }

    #[test]
    fn a_value_past_its_range_is_drawn_at_the_end_of_it() {
        let (f, _) = limited(&el("carousel", "visible_items = 4000000000\nitems_around = [4000000000, -3]"));
        let Some(crate::theme::Element::Carousel { visible_items, items_around, .. }) = f.games.elements.first() else {
            panic!()
        };
        assert_eq!((*visible_items, *items_around), (50.0, Some([50, 0])));
        // A desktop part sizes in points.
        let (f, notes) = limited(
            "[[desktop.views.panel.elements]]\ntype = \"text\"\nstyle = { font_size = 50 }\n\
             [[desktop.views.panel.elements]]\ntype = \"text\"\nstyle = { font_size = 900 }\n",
        );
        let sizes: Vec<f32> = f
            .desktop
            .views
            .get(crate::theme::DeskPart::Panel)
            .unwrap()
            .elements
            .iter()
            .flat_map(|e| e.text_styles().into_iter().map(|(_, s)| s.font_size))
            .collect();
        assert_eq!(sizes, [50.0, 400.0]);
        assert!(matches!(notes[..], [Note { kind: NoteKind::Clamped { range, .. }, .. }] if range == FONT_SIZE.points));
        let (f, _) = limited(&el("text", "style = { font_size = 50 }"));
        assert_eq!(f.games.elements[0].text_styles()[0].1.font_size, 0.5);
    }

    #[test]
    fn lists_keep_their_first_entries() {
        let many = |n: usize| (0..n).map(|i| format!("\"r{i}\"")).collect::<Vec<_>>().join(", ");
        let (f, notes) = limited(&el("rows", &format!("rows = [{}]", many(ROWS + 7))));
        let Some(crate::theme::Element::Rows { rows, .. }) = f.games.elements.first() else { panic!() };
        assert_eq!((rows.len(), rows[0].as_str()), (ROWS, "r0"));
        assert_eq!(notes[0].kind, NoteKind::Trimmed { count: ROWS + 7, kept: ROWS });
        let stops = (0..100_000).map(|i| format!("[\"#000000\", {}]", i as f32 / 1e5)).collect::<Vec<_>>().join(",");
        let (f, notes) = limited(&el("rect", &format!("color = {{ stops = [{stops}] }}")));
        let Some(crate::theme::Element::Rect { color: crate::theme::Brush::Gradient(g), .. }) =
            f.games.elements.first()
        else {
            panic!()
        };
        assert_eq!(g.stops.len(), STOPS);
        assert_eq!(
            notes,
            [Note { key: "[games] e.color.stops".into(), kind: NoteKind::Trimmed { count: 100_000, kept: STOPS } }]
        );
    }

    #[test]
    fn a_number_that_isnt_finite_leaves_its_key_at_the_default() {
        let (f, notes) =
            limited(&el("rect", "opacity = nan\npos = [nan, inf]\nshadow = { color = \"#000000\", blur = inf }"));
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[games] e.opacity", "[games] e.pos", "[games] e.shadow.blur"]);
        let c = f.games.elements[0].common();
        assert_eq!((c.opacity, c.pos), (1.0, [0.0, 0.0]));
        // The model is then stable: it writes and reads back as itself.
        let back = ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap();
        assert_eq!(back, f);
    }

    #[test]
    fn patches_are_held_to_the_ranges_of_their_element() {
        let src = format!(
            "{}[variants.V.games.e]\nvisible_items = 900\n[aspects.\"4:3\".games.e]\nstyle = {{ font_size = 9.0 }}\n",
            el("carousel", "")
        );
        let (f, notes) = limited(&src);
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[variants.V.games] e.visible_items", "[aspects.4:3.games] e.style.font_size"]);
        assert_eq!(f.variants["V"].games["e"]["visible_items"].as_integer(), Some(50));
    }
}
