//! The ranges a theme's numbers and lists are held to. A theme can come from anyone, so a value
//! that would make drawing slow or huge (a carousel showing a billion items, a font as tall as
//! a building, a gradient of a million stops) is brought into its range when the theme loads,
//! and a note names the key, the value and the range.
//!
//! Each clamped key has one `pub const` here, the one source of its range. A key whose range
//! depends on the view's unit has a `ByUnit`: screen views size in fractions of the screen
//! height, desktop parts in points.
//!
//! `hold` runs on the loaded table, before it is read: the elements of every view, the patches
//! of every variant, screen shape and console look together with the elements they bring, and
//! the numbers, gradients and the desktop's background layers outside them all, so no value or
//! count past its most reaches the model.

use super::notes::{Note, NoteKind, Notes};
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

    /// `v` brought into the range (both ends included).
    pub fn hold(self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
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
/// A picture's video: seconds it waits, seconds it fades in, times it plays (0 loops).
pub const VIDEO_DELAY: Range = Range::new(0.0, 15.0);
pub const VIDEO_FADE: Range = Range::new(0.0, 8.0);
pub const VIDEO_PLAYS: Range = Range::new(0.0, 10.0);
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
/// The desktop's background picture layers and masks: each is drawn over the whole window
/// every frame.
pub const BACKGROUND_LAYERS: usize = 16;
pub const BACKGROUND_MASKS: usize = 16;
/// The tiles one tiled picture draws; past them the tiles grow.
pub const TILES: usize = 16_384;
/// The tallest text drawn, in pixels.
pub const FONT_PX: f32 = 512.0;
/// The notes one load, one fill or the Check page lists; past them one note counts the rest.
pub const NOTES: usize = 1_000;
/// The rows, and the columns, of one grid box.
pub const TRACKS: usize = 256;
/// The states of one element.
pub const STATES: usize = 16;
/// The variables of one view.
pub const VARS: usize = 64;
/// The elements of one view, nested ones counted, and of the whole theme.
pub const ELEMENTS_PER_VIEW: usize = 5_000;
pub const ELEMENTS: usize = 50_000;
/// The longest text, in bytes, and the longest condition (`visible_if`, `hidden_if`).
pub const STRING_BYTES: usize = 64 << 10;
pub const CONDITION_BYTES: usize = 4 << 10;
/// The widest and tallest picture made from a drawing (SVG), in pixels, and its most bytes.
pub const RASTER_SIDE: u32 = 8_192;
pub const RASTER_BYTES: usize = 64 << 20;

/// Hold the theme table `t` (current format) to the ranges, with a note for each value changed.
pub(super) fn hold(t: &mut Table) -> Vec<Note> {
    let mut out = Notes::default();
    cut_strings(t, "", &mut out);
    let mut theme_left = ELEMENTS;
    let mut all: Vec<(String, &mut Value)> = vec![];
    for (k, v) in t.iter_mut() {
        if VIEWS.contains(&k.as_str()) {
            all.push((format!("[{k}]"), v));
        } else if k == "desktop"
            && let Some(Value::Table(parts)) = v.get_mut("views")
        {
            all.extend(parts.iter_mut().map(|(p, v)| (format!("[desktop.views.{p}]"), v)));
        }
    }
    let mut left_in: HashMap<String, usize> = HashMap::new();
    for (view, v) in all {
        if let Value::Table(t) = &mut *v {
            Clamp { place: format!("{view} "), out: &mut out }.count_entries(t, "vars", VARS);
        }
        if let Some(els) = elements_mut(Some(v)) {
            let mut left = ELEMENTS_PER_VIEW;
            keep_elements(&format!("{view} elements"), els, &mut left, &mut theme_left, &mut out);
            left_in.insert(view, left);
        }
    }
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
    for set in PATCH_SETS {
        let Some(Value::Table(sets)) = t.get_mut(set) else { continue };
        for (name, s) in sets.iter_mut() {
            for view in VIEWS {
                let Some(Value::Table(patches)) = s.get_mut(view) else { continue };
                let place = format!("[{set}.{name}.{view}]");
                // A patch brings its children to the view it names, beside the view's own
                // elements, so they are drawn together and count together. The patches of one
                // entry share what the view has left; each entry is a layout of its own.
                let mut left = left_in.get(&format!("[{view}]")).copied().unwrap_or(ELEMENTS_PER_VIEW);
                for (id, p) in patches.iter_mut() {
                    let Value::Table(p) = p else { continue };
                    for n in NESTED {
                        if let Some(Value::Array(a)) = p.get_mut(n) {
                            keep_elements(&format!("{place} {id}.{n}"), a, &mut left, &mut theme_left, &mut out);
                        }
                    }
                    // A patch that gives the element another kind is held to that kind's ranges.
                    let own = p.get("type").and_then(Value::as_str).map(str::to_string);
                    let held_as: Vec<&str> = match own.as_deref() {
                        Some(kind) => vec![kind],
                        None => {
                            kinds.get(&(view, id.clone())).map_or(vec![], |k| k.iter().map(String::as_str).collect())
                        }
                    };
                    element(&format!("{place} {id}"), p, &held_as, Unit::Screen, &mut out);
                    for n in NESTED {
                        if let Some(Value::Array(a)) = p.get_mut(n) {
                            elements(&place, id, a, Unit::Screen, &mut out);
                        }
                    }
                }
            }
        }
    }
    // The rest of the file: a view's own background and viewbox, `[desktop]` with its control
    // looks, the palette. Only the ranges need a kind, and these keys have none.
    let mut rest = Clamp { place: String::new(), out: &mut out };
    if let Some(Value::Table(d)) = t.get_mut("desktop") {
        rest.count(d, "desktop.", "background_image_layers", BACKGROUND_LAYERS);
        rest.count(d, "desktop.", "background_image_masks", BACKGROUND_MASKS);
    }
    rest.not_finite(t, "");
    rest.stops(t, "");
    out.into_vec()
}

const VIEWS: [&str; 4] = ["collections", "games", "details", "home"];
const NESTED: [&str; 2] = ["children", "item_elements"];
const PATCH_SETS: [&str; 3] = ["variants", "aspects", "overrides"];
/// The keys holding the tables that are held by the kind of the element they belong to: the
/// element lists of the views and the boxes, and the patch sets. The walk over the rest of the
/// file steps around them, so no value is held twice.
const HELD_BY_KIND: [&str; 6] = ["elements", "children", "item_elements", "variants", "aspects", "overrides"];
const TEXT_STYLES: [&str; 4] = ["style", "item_text_style", "title_style", "fallback_style"];

/// Cut every text in `t` past `STRING_BYTES` at a character boundary.
fn cut_strings(t: &mut Table, at: &str, out: &mut Notes) {
    for (k, v) in t.iter_mut() {
        cut_value(v, &format!("{at}{k}"), out);
    }
}

fn cut_value(v: &mut Value, key: &str, out: &mut Notes) {
    match v {
        Value::String(s) if s.len() > STRING_BYTES => {
            let bytes = s.len();
            s.truncate(s.floor_char_boundary(STRING_BYTES));
            out.push(Note { key: key.to_string(), kind: NoteKind::Cut { bytes, kept: s.len() } });
        }
        Value::Table(t) => cut_strings(t, &format!("{key}."), out),
        Value::Array(a) => {
            for (i, v) in a.iter_mut().enumerate() {
                cut_value(v, &format!("{key}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// Keep the elements of `els` (and their nested ones, in file order) while the view's and the
/// theme's counts last; the rest are left out.
fn keep_elements(key: &str, els: &mut Vec<Value>, view: &mut usize, theme: &mut usize, out: &mut Notes) {
    let count = els.len();
    for i in 0..count {
        if *view == 0 || *theme == 0 {
            out.push(Note { key: key.to_string(), kind: NoteKind::Trimmed { count, kept: i } });
            els.truncate(i);
            return;
        }
        *view -= 1;
        *theme -= 1;
        for n in NESTED {
            if let Some(Value::Array(a)) = els[i].get_mut(n) {
                keep_elements(&format!("{key}[{i}].{n}"), a, view, theme, out);
            }
        }
    }
}

fn elements_of(v: Option<&Value>) -> Option<&Vec<Value>> {
    v?.get("elements")?.as_array()
}

fn elements_mut(v: Option<&mut Value>) -> Option<&mut Vec<Value>> {
    v?.get_mut("elements")?.as_array_mut()
}

/// The kinds of the elements of each id, nested ones too: a patch names its element by id. Ids
/// are the theme's own to write, and a patch is laid on every element of that id
/// (`render::prepare::apply_tables`), so an id two kinds share lists both.
fn kinds_by_id(view: &'static str, els: &[Value], out: &mut HashMap<(&'static str, String), Vec<String>>) {
    for e in els {
        if let (Some(id), Some(kind)) = (e.get("id").and_then(Value::as_str), e.get("type").and_then(Value::as_str)) {
            let kinds = out.entry((view, id.to_string())).or_default();
            if !kinds.iter().any(|k| k == kind) {
                kinds.push(kind.to_string());
            }
        }
        for n in NESTED {
            if let Some(a) = e.get(n).and_then(Value::as_array) {
                kinds_by_id(view, a, out);
            }
        }
    }
}

/// The elements `els` of a view, `parent` the place of the element holding them.
fn elements(view: &str, parent: &str, els: &mut [Value], unit: Unit, out: &mut Notes) {
    for (i, e) in els.iter_mut().enumerate() {
        let Value::Table(e) = e else { continue };
        let own = match e.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => format!("#{i}"),
        };
        let at = if parent.is_empty() { own } else { format!("{parent}/{own}") };
        let kind = e.get("type").and_then(Value::as_str).map(str::to_string);
        let kind = kind.as_deref();
        element(&format!("{view} {at}"), e, kind.as_slice(), unit, out);
        for n in NESTED {
            if let Some(Value::Array(a)) = e.get_mut(n) {
                elements(view, &at, a, unit, out);
            }
        }
    }
}

/// One element's table (or a patch of one), held to the ranges of every `kind` it is drawn as
/// (an element has one; a patch has the kinds of the elements it is laid on, or its own when it
/// gives them another).
fn element(place: &str, e: &mut Table, kinds: &[&str], unit: Unit, out: &mut Notes) {
    Clamp { place: format!("{place}."), out: &mut *out }.count(e, "", "states", STATES);
    element_keys(place, e, kinds, unit, out);
    // What a state sets is drawn as the element's own keys, so it is held to the same ranges.
    if let Some(Value::Array(states)) = e.get_mut("states") {
        for (i, s) in states.iter_mut().enumerate() {
            if let Some(Value::Table(set)) = s.get_mut("set") {
                element_keys(&format!("{place}.states[{i}].set"), set, kinds, unit, out);
            }
        }
    }
}

/// The keys of one element's table (or of what one of its states sets), held as `element` says.
fn element_keys(place: &str, e: &mut Table, kinds: &[&str], unit: Unit, out: &mut Notes) {
    let mut c = Clamp { place: format!("{place}."), out };
    c.not_finite(e, "");
    for kind in kinds {
        match *kind {
            "carousel" => {
                c.number(e, "visible_items", VISIBLE_ITEMS);
                if let Some(Value::Array(a)) = e.get_mut("items_around") {
                    for (i, v) in a.iter_mut().enumerate() {
                        c.value(&format!("items_around[{i}]"), v, ITEMS_AROUND);
                    }
                }
            }
            "grid" => c.number(e, "columns", COLUMNS),
            "rows" => {
                c.number(e, "max_rows", MAX_ROWS);
                c.number(e, "row_items", ROW_ITEMS);
                c.count(e, "", "rows", ROWS);
            }
            "badges" => {
                c.number(e, "lines", BADGE_LINES);
                c.number(e, "per_line", BADGES_PER_LINE);
                c.count(e, "", "slots", BADGE_SLOTS);
            }
            "textlist" => c.number(e, "row_height", ROW_HEIGHT),
            "text" => c.number(e, "max_lines", MAX_LINES),
            "image" => {
                c.number(e, "video_delay", VIDEO_DELAY);
                c.number(e, "video_fade", VIDEO_FADE);
                c.number(e, "video_plays", VIDEO_PLAYS);
            }
            "box" | "scroll" => {
                c.count(e, "", "row_sizes", TRACKS);
                c.count(e, "", "column_sizes", TRACKS);
            }
            _ => {}
        }
    }
    if kinds.iter().any(|k| matches!(*k, "carousel" | "grid" | "rows")) {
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
    out: &'a mut Notes,
}

impl Clamp<'_> {
    /// A note on the element's `key`. Past the notes the list keeps, it is only counted and
    /// no key is made for it.
    fn note(&mut self, key: &str, kind: NoteKind) {
        self.out.push_with(|| Note { key: format!("{}{key}", self.place), kind });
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
        self.note(key, NoteKind::Clamped { value, range, entry: None });
    }

    /// Keep the first `most` entries of the list at `key` of `t` (`at`: the path to `t`).
    fn count(&mut self, t: &mut Table, at: &str, key: &str, most: usize) {
        if let Some(Value::Array(a)) = t.get_mut(key)
            && a.len() > most
        {
            let count = a.len();
            a.truncate(most);
            self.note(&format!("{at}{key}"), NoteKind::Trimmed { count, kept: most });
        }
    }

    /// Keep the first `most` entries (by name) of the table at `key` of `t`.
    fn count_entries(&mut self, t: &mut Table, key: &str, most: usize) {
        if let Some(Value::Table(entries)) = t.get_mut(key)
            && entries.len() > most
        {
            let count = entries.len();
            let past: Vec<String> = entries.keys().skip(most).cloned().collect();
            for k in past {
                entries.remove(&k);
            }
            self.note(key, NoteKind::Trimmed { count, kept: most });
        }
    }

    /// Every gradient's stops in `t` and the tables below it, lists of tables included (not the
    /// elements of a view or a box, nor the patch sets: those are held with the kind of their
    /// element).
    fn stops(&mut self, t: &mut Table, at: &str) {
        for (k, v) in t.iter_mut() {
            if HELD_BY_KIND.contains(&k.as_str()) {
                continue;
            }
            match v {
                Value::Array(a) if k == "stops" && a.len() > STOPS => {
                    let count = a.len();
                    a.truncate(STOPS);
                    self.note(&format!("{at}{k}"), NoteKind::Trimmed { count, kept: STOPS });
                }
                Value::Table(sub) => self.stops(sub, &format!("{at}{k}.")),
                Value::Array(a) => {
                    for (i, v) in a.iter_mut().enumerate() {
                        if let Value::Table(sub) = v {
                            self.stops(sub, &format!("{at}{k}[{i}]."));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Take out every key of `t` (and of the tables below it, the elements and the patch sets
    /// apart, as in `stops`) that holds a number that isn't finite, alone or in a list: the key
    /// keeps its default.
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
            if HELD_BY_KIND.contains(&k.as_str()) {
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
            .filter(|n| {
                matches!(
                    n.kind,
                    NoteKind::Clamped { .. } | NoteKind::Trimmed { .. } | NoteKind::NotFinite | NoteKind::Cut { .. }
                )
            })
            .collect();
        (file, limits)
    }

    fn el(kind: &str, keys: &str) -> String {
        format!("[[games.elements]]\ntype = \"{kind}\"\nid = \"e\"\n{keys}\n")
    }

    #[test]
    fn past_the_notes_a_list_keeps_the_limits_count_the_rest_without_making_them() {
        // Three values past their ranges in each element, three times the notes a list keeps.
        let theme = |keys: &str| {
            let mut s = String::from("[theme]\nformat = 3\n");
            for i in 0..NOTES {
                s.push_str(&el("rect", keys).replace("\"e\"", &format!("\"e{i}\"")));
            }
            crate::theme::model::load::read_table(&s).unwrap()
        };
        let keys = |v: &str| format!("blur = {v}\nshadow = {{ blur = {v}, spread = {v} }}");
        let (mut past_them, mut within) = (theme(&keys("1e9")), theme(&keys("0")));
        let (notes, past) = crate::test_support::allocations(|| hold(&mut past_them));
        let (none, held) = crate::test_support::allocations(|| hold(&mut within));
        assert_eq!((super::super::notes::count(&notes), notes.len(), none.len()), (3 * NOTES, NOTES + 1, 0));
        // What they cost is the notes kept, not the ones counted.
        assert!(past < held + 3 * NOTES, "{past} allocations against {held}");
    }

    #[test]
    fn each_range_keeps_its_ends_and_brings_a_value_past_them_back() {
        let cases: [(&str, &str, Range); 16] = [
            ("carousel", "visible_items", VISIBLE_ITEMS),
            ("carousel", "selected_scale", SELECTED_SCALE),
            ("grid", "columns", COLUMNS),
            ("rows", "max_rows", MAX_ROWS),
            ("rows", "row_items", ROW_ITEMS),
            ("badges", "lines", BADGE_LINES),
            ("badges", "per_line", BADGES_PER_LINE),
            ("textlist", "row_height", ROW_HEIGHT),
            ("text", "max_lines", MAX_LINES),
            ("image", "video_delay", VIDEO_DELAY),
            ("image", "video_fade", VIDEO_FADE),
            ("image", "video_plays", VIDEO_PLAYS),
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
                    [Note { key: format!("[games] e.{key}"), kind: NoteKind::Clamped { value, range, entry: None } }],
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
            .flat_map(|e| e.text_styles().into_iter().map(|(_, s)| s.font_size.get()))
            .collect();
        assert_eq!(sizes, [50.0, 400.0]);
        assert!(matches!(notes[..], [Note { kind: NoteKind::Clamped { range, .. }, .. }] if range == FONT_SIZE.points));
        let (f, _) = limited(&el("text", "style = { font_size = 50 }"));
        assert_eq!(f.games.elements[0].text_styles()[0].1.font_size.get(), 0.5);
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
        assert_eq!((c.opacity.get(), c.pos), (1.0, [0.0, 0.0]));
        // The model is then stable: it writes and reads back as itself.
        let back = ThemeFile::parse(&f.to_theme_toml(None).unwrap()).unwrap();
        assert_eq!(back, f);
    }

    /// Every test of the counts runs on a thread with a small stack, as a theme from anyone is
    /// read on any thread. Reading the deepest theme the TOML limit allows (31 element levels)
    /// takes between 256 and 320 KiB with the keys' current shapes, so the bound here is 512
    /// KiB: well under the 2 MiB a spawned thread gets by default and the 8 MiB of the main
    /// one, and small enough to fail if the loader ever recursed per element rather than per
    /// level.
    fn small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(512 << 10).spawn(f).unwrap().join().unwrap()
    }

    #[test]
    fn a_view_and_a_theme_keep_their_first_elements() {
        small_stack(|| {
            let rects = |view: &str, n: usize| format!("[[{view}.elements]]\ntype = \"rect\"\n").repeat(n);
            let (f, notes) = limited(&rects("games", ELEMENTS_PER_VIEW + 1));
            assert_eq!(f.games.elements.len(), ELEMENTS_PER_VIEW);
            assert_eq!(
                notes,
                [Note {
                    key: "[games] elements".into(),
                    kind: NoteKind::Trimmed { count: ELEMENTS_PER_VIEW + 1, kept: ELEMENTS_PER_VIEW }
                }]
            );
            // Nested elements count, in file order: the stack's two children fill the view.
            let src = format!(
                "{}[[games.elements]]\ntype = \"stack\"\nchildren = [{{ type = \"rect\" }}, {{ type = \"rect\" }}]\n",
                rects("games", ELEMENTS_PER_VIEW - 2)
            );
            let (f, notes) = limited(&src);
            assert_eq!(f.games.elements.len(), ELEMENTS_PER_VIEW - 1);
            assert_eq!(f.games.elements.last().unwrap().children().len(), 1);
            assert_eq!(notes[0].key, format!("[games] elements[{}].children", ELEMENTS_PER_VIEW - 2));
            // The theme's count over the desktop parts' views too.
            let parts = ["backdrop", "topbar", "strip", "tile", "row", "group", "page", "panel"];
            let mut src = ["collections", "games", "details", "home"].map(|v| rects(v, ELEMENTS_PER_VIEW)).concat();
            for p in parts {
                src += &rects(&format!("desktop.views.{p}"), ELEMENTS_PER_VIEW);
            }
            let (_, notes) = limited(&src);
            let kept: usize = notes
                .iter()
                .map(|n| match n.kind {
                    NoteKind::Trimmed { kept, .. } => kept,
                    _ => panic!("{n:?}"),
                })
                .sum::<usize>()
                + (12 - notes.len()) * ELEMENTS_PER_VIEW;
            assert_eq!(kept, ELEMENTS);
        });
    }

    #[test]
    fn a_long_text_is_cut_and_a_long_condition_isnt_read() {
        small_stack(|| {
            let long = "é".repeat(STRING_BYTES); // two bytes each
            let (f, notes) = limited(&el("text", &format!("text = \"x{long}\"")));
            let Some(crate::theme::Element::Text { text, .. }) = f.games.elements.first() else { panic!() };
            assert!(text.len() <= STRING_BYTES && text.len() > STRING_BYTES - 2 && text.ends_with('é'));
            assert_eq!(notes[0].key, "games.elements[0].text");
            let cond = "{game.name}".repeat(CONDITION_BYTES / 10);
            let (f, notes) = ThemeFile::load(&el("rect", &format!("visible_if = \"{cond}\""))).unwrap();
            let c = f.games.elements[0].common();
            assert_eq!(c.visible_if, None, "drawn as if it weren't set");
            assert!(c.unread.contains("visible_if"));
            assert!(notes.iter().any(|n| n.key == "[games] e.visible_if"), "{notes:?}");
            assert!(f.to_theme_toml(None).unwrap().contains(&cond), "kept in the file");
        });
    }

    #[test]
    fn a_grid_box_keeps_its_first_256_rows_and_columns() {
        small_stack(|| {
            let sizes = |n: usize| format!("[{}]", vec!["10"; n].join(", "));
            let src = format!(
                "[[desktop.views.page.elements]]\ntype = \"box\"\nid = \"g\"\nlayout = \"grid\"\n\
                 row_sizes = {}\ncolumn_sizes = {}\n",
                sizes(100_000),
                sizes(TRACKS)
            );
            let (f, notes) = limited(&src);
            let Some(crate::theme::Element::Box { keys, .. }) =
                f.desktop.views.get(crate::theme::DeskPart::Page).and_then(|v| v.elements.first())
            else {
                panic!("{notes:?}")
            };
            assert_eq!((keys.row_sizes.len(), keys.column_sizes.len()), (TRACKS, TRACKS));
            let trimmed: Vec<_> = notes.iter().map(|n| (n.key.as_str(), &n.kind)).collect();
            assert_eq!(trimmed.len(), 1, "{trimmed:?}");
            assert!(trimmed[0].0.ends_with("row_sizes"), "{trimmed:?}");
            assert_eq!(*trimmed[0].1, NoteKind::Trimmed { count: 100_000, kept: TRACKS });
        });
    }

    #[test]
    fn boxes_nest_at_most_31_deep() {
        small_stack(|| {
            let nested = |levels: usize| {
                let mut e = "{ type = \"box\" }".to_string();
                for _ in 1..levels {
                    e = format!("{{ type = \"box\", children = [{e}] }}");
                }
                format!("[games]\nelements = [{e}]\n")
            };
            assert!(ThemeFile::parse(&nested(31)).is_ok());
            let e = ThemeFile::parse(&nested(32)).unwrap_err().to_string();
            assert!(e.contains("64 deep"), "{e}");
        });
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

    #[test]
    fn a_patch_is_held_by_the_kinds_it_is_drawn_as() {
        // A patch that makes the text a carousel is held to a carousel's ranges, not a text's.
        let src = format!("{}[variants.V.games.e]\ntype = \"carousel\"\nvisible_items = 900\n", el("text", ""));
        let (f, notes) = limited(&src);
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[variants.V.games] e.visible_items"]);
        assert_eq!(f.variants["V"].games["e"]["visible_items"].as_integer(), Some(50));
        // An id two elements share (a file written now, which the id rule hasn't been through):
        // the patch is laid on both, so the ranges of both kinds hold.
        let src = crate::test_support::current_theme(&format!(
            "{}{}[variants.V.games.e]\nvisible_items = 900\nmax_lines = 900\n",
            el("carousel", ""),
            el("text", "")
        ));
        let (_, notes) = limited(&src);
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[variants.V.games] e.visible_items", "[variants.V.games] e.max_lines"]);
    }

    #[test]
    fn the_elements_a_patch_brings_count_for_the_screen_it_reaches() {
        small_stack(|| {
            let kids = "{ type = \"rect\" },".repeat(ELEMENTS_PER_VIEW);
            let src = format!("{}[variants.V.games.e]\nchildren = [{kids}]\n", el("stack", ""));
            let (f, notes) = limited(&src);
            // The view's own stack counts first, so the patch keeps one child fewer.
            let kept = ELEMENTS_PER_VIEW - 1;
            assert_eq!(f.variants["V"].games["e"]["children"].as_array().map(Vec::len), Some(kept));
            assert_eq!(
                notes,
                [Note {
                    key: "[variants.V.games] e.children".into(),
                    kind: NoteKind::Trimmed { count: ELEMENTS_PER_VIEW, kept }
                }]
            );
        });
    }

    #[test]
    fn an_element_a_patch_brings_is_held_like_the_views_own() {
        let stops = (0..1000).map(|i| format!("[\"#000000\", {}]", i as f32 / 1e3)).collect::<Vec<_>>().join(",");
        let src = format!(
            "{}[variants.V.games.e]\nchildren = [{{ type = \"text\", id = \"t\", max_lines = 900, opacity = nan }}, \
             {{ type = \"rect\", id = \"r\", color = {{ stops = [{stops}] }} }}]\n",
            el("stack", "")
        );
        let (f, notes) = limited(&src);
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "[variants.V.games] e/t.opacity",
                "[variants.V.games] e/t.max_lines",
                "[variants.V.games] e/r.color.stops"
            ]
        );
        let kids = f.variants["V"].games["e"]["children"].as_array().unwrap();
        assert_eq!(kids[0]["max_lines"].as_integer(), Some(500));
        assert_eq!(kids[1]["color"]["stops"].as_array().map(Vec::len), Some(STOPS));
    }

    #[test]
    fn the_numbers_and_gradients_outside_the_elements_are_held_too() {
        let stops = (0..1000).map(|i| format!("[\"#000000\", {}]", i as f32 / 1e3)).collect::<Vec<_>>().join(",");
        let src = format!(
            "[games]\nviewbox = [1920.0, nan]\nbackground = {{ stops = [{stops}] }}\n\n\
             [desktop]\npanel_opacity = nan\nwindow_gradient = {{ stops = [{stops}] }}\n"
        );
        let (f, notes) = limited(&src);
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(
            keys,
            ["desktop.panel_opacity", "games.viewbox", "desktop.window_gradient.stops", "games.background.stops"]
        );
        let stops_of = |b: Option<&crate::theme::Brush>| match b {
            Some(crate::theme::Brush::Gradient(g)) => g.stops.len(),
            other => panic!("{other:?}"),
        };
        assert_eq!(stops_of(f.games.background.as_ref()), STOPS);
        assert_eq!(stops_of(f.desktop.window_gradient.as_ref()), STOPS);
        assert_eq!(f.games.viewbox, None);
        assert_eq!(f.desktop.panel_opacity, crate::theme::DesktopStyle::default().panel_opacity);
    }

    #[test]
    fn the_desktop_keeps_its_first_background_layers_and_masks_and_their_stops() {
        // Each layer and mask is drawn over the whole window every frame.
        let stops = (0..60_000).map(|i| format!("[\"#000000\", {}]", i as f32 / 6e4)).collect::<Vec<_>>().join(",");
        let layers = "\"#00000010\", ".repeat(1_000);
        let masks = "{ stops = [[\"#000000\", 0.0], [\"#ffffff\", 1.0]] }, ".repeat(1_000);
        let src = format!(
            "[desktop]\nbackground_image_layers = [{{ stops = [{stops}] }}, {layers}]\n\
             background_image_masks = [{{ stops = [{stops}] }}, {masks}]\n"
        );
        let (f, notes) = limited(&src);
        let mut keys: Vec<(&str, &NoteKind)> = notes.iter().map(|n| (n.key.as_str(), &n.kind)).collect();
        keys.sort_by_key(|(k, _)| *k);
        assert_eq!(
            keys,
            [
                ("desktop.background_image_layers", &NoteKind::Trimmed { count: 1_001, kept: BACKGROUND_LAYERS }),
                ("desktop.background_image_layers[0].stops", &NoteKind::Trimmed { count: 60_000, kept: STOPS }),
                ("desktop.background_image_masks", &NoteKind::Trimmed { count: 1_001, kept: BACKGROUND_MASKS }),
                ("desktop.background_image_masks[0].stops", &NoteKind::Trimmed { count: 60_000, kept: STOPS }),
            ]
        );
        let d = &f.desktop;
        assert_eq!(
            (d.background_image_layers.len(), d.background_image_masks.len()),
            (BACKGROUND_LAYERS, BACKGROUND_MASKS)
        );
        assert!(matches!(&d.background_image_layers[0], crate::theme::Brush::Gradient(g) if g.stops.len() == STOPS));
        assert_eq!(d.background_image_masks[0].stops.len(), STOPS);
    }
}
