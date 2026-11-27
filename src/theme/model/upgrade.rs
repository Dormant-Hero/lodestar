//! Reading files written for an older Lodestar: `upgrade` turns such a document into the
//! current format, on the TOML table, before the model reads it.
//!
//! It is the only code that knows the older forms, it runs inside the loader (so wherever a
//! theme is read), and it is pure: it reads nothing but the table and writes nothing to disk;
//! the creator's next save writes the current form. Every rule rewrites only older keys, so a
//! current file passes through unchanged.
//!
//! Rules (and `[theme] format`, which marks the result as current). A table that holds an older
//! key beside the current key for the same idea keeps the older key's value: the importer lays
//! older keys over a base in the current format to change exactly that.
//! * `[theme] controller` is `controller_mode`; a `version` of one or two numbers gets three.
//! * `[sounds]`: the two older navigation sound names are `collection_browse` and `jump`.
//! * `padding = [x, y]` (an element's or a desktop control look's) is `[x, y, x, y]`.
//! * An element's `radius` is `corner_radius`; where its kind had a `corner_radius` of its own
//!   too, that one was drawn and is kept. `[desktop] rows.radius` is `rows.corner_radius`.
//! * A text list's `margin` is `item_padding`, the badges' `badge_gap`: `margin` is the room
//!   kept around any element. A list's `item_fill` is `item_background`, as on grids.
//! * An image's `fade` in seconds is `fade_ms`, in milliseconds.
//! * Easing curves have one name each (`quad_out`, `cubic_in_out` …).
//! * An image's `video`, `path` and `fallbacks` are one `path` chain, in that order; a list's
//!   `item_image` and `item_fallbacks` one `item_image` chain.
//! * A text's `wrap` and bool `scroll` are one `overflow`; a text style's `uppercase` is
//!   `case = "upper"`.
//! * A rect's gradient keys are its `color`, one Brush; an image's are its `overlay`, and its
//!   `tint` with `tint_end` one Brush of two colours. Other kinds drew none and lose them.
//! * A patch is upgraded together with the element it is laid on (`patches`).
//! * Element ids. Patches used to find elements by `name`; they now go by `id`. Every element
//!   with a name and no id gets one (`ident::IdScope::claim`, the same search the creator uses);
//!   an id repeated in its scope is replaced the same way, the first in file order keeping it.
//!   A patch key that is no id the file had and names elements becomes one entry per top-level
//!   element that had that name, which are the elements it reached before. A patch key that
//!   matches nothing is kept as it is, and no new id takes it, so it still reaches nothing. So
//!   is every key naming several elements when placing them all would copy more than
//!   `NAME_PATCH_BUDGET` bytes in the file. That is all or nothing: past the budget the small
//!   patches by name are left too, and their elements are given ids beside the name (`title-2`
//!   …). A key left so wakes up if an edit later gives some element that id.

use super::{FORMAT, ident};
use std::collections::{HashMap, HashSet};
use toml::{Table, Value};

const VIEWS: [&str; 4] = ["collections", "games", "details", "home"];
const PATCH_SETS: [&str; 3] = ["overrides", "variants", "aspects"];

/// Most bytes the id rule copies to place the patches by name of one file. A key naming n
/// elements becomes n patches, so without a bound a file of 100 KB could ask for millions of
/// them, or for hundreds of copies of one long text. It bounds what loading holds, not what a
/// save writes: a file close to the load limit can still grow past it, and the creator's save
/// (`theme_creator::files::save`) refuses such a text and keeps the file it had.
pub const NAME_PATCH_BUDGET: usize = 1 << 20;

/// The bytes copied to place `patch`, keyed by `name`, which `n` top-level elements have: all
/// of it, once for each element after the first. Keys and texts count as the file writes them,
/// escapes and all, and every value a little more, for what holding and writing it takes.
pub fn name_patch_copies(n: usize, name: &str, patch: &Value) -> usize {
    n.saturating_sub(1).saturating_mul(written(name) + size(patch))
}

/// The bytes holding `v` takes, as `name_patch_copies` counts them.
fn size(v: &Value) -> usize {
    16 + match v {
        Value::String(s) => written(s),
        Value::Table(t) => t.iter().map(|(k, v)| written(k) + size(v)).sum(),
        Value::Array(a) => a.iter().map(size).sum(),
        _ => 0,
    }
}

/// The most bytes a text or key takes in the file: a control character is written as `\u0001`,
/// a quote or backslash with a backslash before it.
fn written(s: &str) -> usize {
    let escapes: usize = s
        .bytes()
        .map(|b| match b {
            0..=0x1f | 0x7f => 5,
            b'"' | b'\\' => 1,
            _ => 0,
        })
        .sum();
    s.len() + escapes
}

/// Whether the loader must upgrade `t`: files of the current format name it in `[theme]`.
pub fn needed(t: &Table) -> bool {
    t.get("theme").and_then(Value::as_table).is_none_or(theme_needed)
}

/// `needed` for a `[theme]` table alone (the theme lists read only that). A marker that isn't
/// a number, or names an older format, means an older file; a higher number is a newer
/// Lodestar's and is left alone, since every rule here only rewrites older keys.
pub fn theme_needed(theme: &Table) -> bool {
    theme.get("format").and_then(Value::as_integer).is_none_or(|n| n < i64::from(FORMAT))
}

/// Apply every rule to `t`.
pub fn upgrade(t: &mut Table) {
    element_ids(t);
    patches(t);
    each_element(t, &mut element);
    if let Some(Value::Table(desktop)) = t.get_mut("desktop") {
        if let Some(Value::Table(controls)) = desktop.get_mut("controls") {
            controls.iter_mut().filter_map(|(_, v)| v.as_table_mut()).for_each(two_entry_padding);
        }
        if let Some(Value::Table(rows)) = desktop.get_mut("rows") {
            rename(rows, "radius", "corner_radius");
        }
        play_fill(desktop);
    }
    if let Some(Value::Table(sounds)) = t.get_mut("sounds") {
        sound_names(sounds);
    }
    if let Value::Table(theme) = t.entry("theme").or_insert_with(|| Value::Table(Table::new())) {
        theme_table(theme);
    }
}

/// The rules for `[theme]` alone, which the theme lists read without the rest of the file.
pub fn theme_table(theme: &mut Table) {
    theme.insert("format".into(), Value::Integer(FORMAT.into()));
    rename(theme, "controller", "controller_mode");
    if let Some(Value::String(v)) = theme.get_mut("version") {
        *v = three_part_version(v);
    }
}

/// "1" → "1.0.0", "1.2" → "1.2.0"; any other text as it is (another launcher's free text).
fn three_part_version(v: &str) -> String {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() < 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
        let mut out = parts.join(".");
        for _ in parts.len()..3 {
            out.push_str(".0");
        }
        out
    } else {
        v.to_string()
    }
}

/// `old` → `new`: a table holding both keeps the older key's value, written last over a base in
/// the current format (the importer's tables) to change exactly that.
fn rename(t: &mut Table, old: &str, new: &str) {
    if let Some(v) = t.remove(old) {
        t.insert(new.into(), v);
    }
}

/// The top-level element tables of the views and the desktop's parts.
fn each_element(t: &mut Table, f: &mut dyn FnMut(&mut Table)) {
    let mut views: Vec<&mut Table> = vec![];
    for (k, v) in t.iter_mut() {
        let Value::Table(v) = v else { continue };
        if VIEWS.contains(&k.as_str()) {
            views.push(v);
        } else if k == "desktop"
            && let Some(Value::Table(parts)) = v.get_mut("views")
        {
            views.extend(parts.iter_mut().filter_map(|(_, p)| p.as_table_mut()));
        }
    }
    for view in views {
        if let Some(Value::Array(els)) = view.get_mut("elements") {
            els.iter_mut().filter_map(Value::as_table_mut).for_each(&mut *f);
        }
    }
}

const NESTED: [&str; 2] = ["children", "item_elements"];

/// Every rule for one element's table, then for the elements nested in it (children, item
/// templates).
fn element(e: &mut Table) {
    two_entry_padding(e);
    one_corner_radius(e);
    rename(e, "item_fill", "item_background");
    seconds_to_ms(e, "fade", "fade_ms");
    for key in ["style", "item_text_style", "title_style", "fallback_style"] {
        if let Some(Value::Table(style)) = e.get_mut(key) {
            letter_case(style);
        }
    }
    match e.get("type").and_then(Value::as_str) {
        Some("rect") => rect_paint(e),
        Some("image") => {
            one_chain(e, "path", "fallbacks", Some("video"));
            image_paint(e);
        }
        // Only rects and images drew them.
        _ => {
            for k in GRADIENT_KEYS {
                e.remove(k);
            }
        }
    }
    match e.get("type").and_then(Value::as_str) {
        Some("text") => overflow(e),
        Some("carousel" | "grid" | "rows") => one_chain(e, "item_image", "item_fallbacks", None),
        _ => {}
    }
    if let Some(Value::Table(ts)) = e.get_mut("transitions") {
        for (_, tr) in ts.iter_mut() {
            if let Some(Value::String(name)) = tr.get_mut("easing") {
                *name = easing_name(name).to_string();
            }
        }
    }
    match e.get("type").and_then(Value::as_str) {
        Some("textlist") => rename(e, "margin", "item_padding"),
        Some("badges") => rename(e, "margin", "badge_gap"),
        _ => {}
    }
    for nested in NESTED {
        if let Some(Value::Array(a)) = e.get_mut(nested) {
            a.iter_mut().filter_map(Value::as_table_mut).for_each(element);
        }
    }
}

/// Most bytes of element tables `patches` copies to upgrade the patches of one file. Past them
/// each patch is upgraded on its own, without the element it is laid on.
const PATCH_BASE_BUDGET: usize = 4 << 20;

/// A patch (`[variants.<name>.<view>] <id>` …) is laid over its element's table, and was
/// written over it in the older form: `padding = [x, y]` over its padding, `fallbacks` after its
/// `path`, `wrap` beside its `max_lines`. So it is upgraded as part of that table: the patch
/// becomes what the upgraded element and the upgraded element with the patch laid on differ
/// by. A patch whose key reaches no element is upgraded on its own.
fn patches(t: &mut Table) {
    let mut bases: HashMap<(&str, String), (Table, usize)> = HashMap::new();
    for view in VIEWS {
        let named: HashSet<&str> = view_patches(t, view).flat_map(|p| p.keys()).map(String::as_str).collect();
        let Some(Value::Array(els)) = t.get(view).and_then(|v| v.get("elements")) else { continue };
        for e in els.iter().filter_map(Value::as_table) {
            let Some(id) = e.get("id").and_then(Value::as_str).filter(|id| named.contains(id)) else { continue };
            // Without its nested elements: no rule reads them for their parent, and a patch
            // that brings its own has them upgraded with it.
            let own: Table =
                e.iter().filter(|(k, _)| !NESTED.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            let bytes = own.iter().map(|(k, v)| written(k) + size(v)).sum();
            bases.entry((view, id.to_string())).or_insert((own, bytes));
        }
    }
    let mut copied = 0usize;
    for entry in patch_entries(t) {
        for view in VIEWS {
            let Some(Value::Table(patches)) = entry.get_mut(view) else { continue };
            for (id, p) in patches.iter_mut() {
                let Value::Table(p) = p else { continue };
                let base = bases.get(&(view, id.clone())).filter(|(_, bytes)| {
                    copied = copied.saturating_add(*bytes);
                    copied <= PATCH_BASE_BUDGET
                });
                *p = upgraded_patch(base.map(|(b, _)| b), p);
            }
        }
    }
}

fn upgraded_patch(base: Option<&Table>, patch: &Table) -> Table {
    let mut before = base.cloned().unwrap_or_default();
    let mut after = before.clone();
    super::merge_table(&mut after, patch);
    element(&mut before);
    element(&mut after);
    difference(&before, &after)
}

/// The values that say what a key left out says, for the keys the rules can leave out of a
/// table they kept before (`wrap = false` laid over `wrap = true`).
const UNSET: [(&str, &str); 2] = [("overflow", "ellipsis"), ("case", "none")];

/// What a patch must hold for `before` with it laid on (`merge_table`) to read as `after`.
fn difference(before: &Table, after: &Table) -> Table {
    let mut out = Table::new();
    for (k, a) in after {
        match (before.get(k), a) {
            (Some(b), a) if b == a => {}
            (Some(Value::Table(b)), Value::Table(a)) => {
                out.insert(k.clone(), Value::Table(difference(b, a)));
            }
            _ => {
                out.insert(k.clone(), a.clone());
            }
        }
    }
    for (k, unset) in UNSET {
        if before.contains_key(k) && !after.contains_key(k) {
            out.insert(k.into(), Value::String(unset.into()));
        }
    }
    out
}

/// `padding = [x, y]`: the same room left and right, and above and below.
fn two_entry_padding(t: &mut Table) {
    if let Some(Value::Array(a)) = t.get_mut("padding")
        && a.len() == 2
    {
        *a = vec![a[0].clone(), a[1].clone(), a[0].clone(), a[1].clone()];
    }
}

/// `old` seconds → `new` milliseconds, a whole number. A value that is no number is left to be
/// named as one that can't be read.
fn seconds_to_ms(t: &mut Table, old: &str, new: &str) {
    let secs = match t.get(old) {
        Some(Value::Float(s)) => *s,
        Some(Value::Integer(s)) => *s as f64,
        _ => return,
    };
    t.remove(old);
    let ms = (secs * 1000.0).round();
    t.insert(new.into(), Value::Integer(if ms.is_finite() { ms.clamp(0.0, u32::MAX as f64) as i64 } else { 0 }));
}

/// The keys an older file painted a gradient with.
const GRADIENT_KEYS: [&str; 5] =
    ["gradient", "gradient_horizontal", "gradient_stops", "gradient_angle", "gradient_radial"];

/// The older gradient keys, taken out of `e`, as the one Brush they drew (None: they drew no
/// gradient). Stops replace the two colours; the angle is `gradient_angle`, else left to right
/// with `gradient_horizontal`, else top to bottom (left out, the default).
fn take_gradient(e: &mut Table) -> Option<Value> {
    let mut old: HashMap<&str, Value> = GRADIENT_KEYS.iter().filter_map(|k| Some((*k, e.remove(*k)?))).collect();
    let stops = match (old.remove("gradient_stops"), old.remove("gradient")) {
        (Some(Value::Array(s)), _) if !s.is_empty() => s,
        (_, Some(Value::Array(two))) if two.len() == 2 => {
            vec![
                Value::Array(vec![two[0].clone(), Value::Integer(0)]),
                Value::Array(vec![two[1].clone(), Value::Integer(1)]),
            ]
        }
        _ => return None,
    };
    let mut brush = Table::new();
    brush.insert("stops".into(), Value::Array(stops));
    match old.remove("gradient_angle") {
        Some(angle) => {
            brush.insert("angle".into(), angle);
        }
        None if old.remove("gradient_horizontal").and_then(|h| h.as_bool()) == Some(true) => {
            brush.insert("angle".into(), Value::Integer(0));
        }
        None => {}
    }
    if let Some(radial) = old.remove("gradient_radial") {
        brush.insert("radial".into(), radial);
    }
    Some(Value::Table(brush))
}

/// A rect's gradient is its `color`, a Brush, which the gradient replaces (an older file's
/// colour wasn't drawn under it). A progress bar (`fill`) drew its colour and no gradient.
fn rect_paint(e: &mut Table) {
    let bar = e.contains_key("fill");
    if let Some(brush) = take_gradient(e)
        && !bar
    {
        e.insert("color".into(), brush);
    }
}

/// An image's gradient is its `overlay`; a `tint_end` makes its `tint` a gradient of two, along
/// `gradient_horizontal` like the overlay (an older file without `tint` tinted from white).
fn image_paint(e: &mut Table) {
    let horizontal = e.get("gradient_horizontal").and_then(Value::as_bool) == Some(true);
    if let Some(end) = e.remove("tint_end") {
        let start = e.remove("tint").unwrap_or_else(|| Value::String("#ffffff".into()));
        let mut tint = Table::new();
        tint.insert(
            "stops".into(),
            Value::Array(vec![
                Value::Array(vec![start, Value::Integer(0)]),
                Value::Array(vec![end, Value::Integer(1)]),
            ]),
        );
        if horizontal {
            tint.insert("angle".into(), Value::Integer(0));
        }
        e.insert("tint".into(), Value::Table(tint));
    }
    if let Some(overlay) = take_gradient(e) {
        e.insert("overlay".into(), overlay);
    }
}

/// A text style's `uppercase` is `case = "upper"`; written over a base's `case`, it decides.
fn letter_case(style: &mut Table) {
    let Some(upper) = style.remove("uppercase") else { return };
    if upper.as_bool() == Some(true) {
        style.insert("case".into(), Value::String("upper".into()));
    } else if style.contains_key("case") {
        style.insert("case".into(), Value::String("none".into()));
    }
}

/// A text's `wrap` and bool `scroll` are one `overflow`. Master scrolled only a text that
/// wrapped; a text with room for several lines (`max_lines` over 1) wrapped too.
fn overflow(e: &mut Table) {
    let wrap = e.remove("wrap");
    let scroll = match e.get("scroll") {
        Some(Value::Boolean(_)) => e.remove("scroll"),
        _ => None,
    };
    let on = |v: &Option<Value>| v.as_ref().and_then(Value::as_bool) == Some(true);
    let lines = e.get("max_lines").and_then(Value::as_integer).is_some_and(|n| n > 1);
    // An `overflow` beside the older keys is a base's, which they were written over.
    let (older, current) = (wrap.is_some() || scroll.is_some(), e.contains_key("overflow"));
    let value = if on(&wrap) {
        Some(if on(&scroll) { "scroll" } else { "wrap" })
    } else if lines && (older || !current) {
        Some("wrap")
    } else if older && current {
        Some("ellipsis")
    } else {
        None
    };
    if let Some(v) = value {
        e.insert("overflow".into(), Value::String(v.into()));
    }
}

/// `key` with `fallbacks` (and `video`, first) joined into one chain of paths. `key` may hold
/// a chain already (a table of the current format the importer added to): its entries stand
/// where it stands.
fn one_chain(e: &mut Table, key: &str, fallbacks: &str, video: Option<&str>) {
    let video = video.and_then(|v| e.remove(v));
    let rest = e.remove(fallbacks);
    if video.is_none() && rest.is_none() {
        return;
    }
    let mut chain: Vec<Value> = vec![];
    if let Some(Value::String(v)) = video {
        chain.push(Value::String(format!("video:{v}")));
    }
    match e.remove(key) {
        Some(Value::Array(a)) => chain.extend(a),
        Some(one) => chain.push(one),
        None => {}
    }
    if let Some(Value::Array(a)) = rest {
        chain.extend(a);
    }
    chain.retain(|v| v.as_str() != Some(""));
    let value = match chain.len() {
        0 => Value::String(String::new()),
        1 => chain.remove(0),
        _ => Value::Array(chain),
    };
    e.insert(key.into(), value);
}

/// The one name of an easing curve that had several.
fn easing_name(name: &str) -> &str {
    match name {
        "ease_in" | "ease-in" => "quad_in",
        "ease_out" | "ease-out" | "ease" => "quad_out",
        "ease_in_out" | "ease-in-out" => "quad_in_out",
        "cubic-in" => "cubic_in",
        "cubic-out" => "cubic_out",
        "cubic-in-out" | "cubic" => "cubic_in_out",
        other => other,
    }
}

/// Kinds whose corners came from their own `corner_radius`; the others' came from `radius`.
const OWN_CORNER_RADIUS: [&str; 6] = ["image", "rect", "grid", "textlist", "stack", "box"];

/// `radius` is `corner_radius`. A table holding both keeps the value its kind was drawn with.
fn one_corner_radius(e: &mut Table) {
    let own = e.get("type").and_then(Value::as_str).is_some_and(|k| OWN_CORNER_RADIUS.contains(&k));
    if let Some(r) = e.remove("radius")
        && !(own && e.contains_key("corner_radius"))
    {
        e.insert("corner_radius".into(), r);
    }
}

/// `[desktop] play_fill` is the Play button's control look, `[desktop.controls.play]
/// normal.fill`, which it was written over. Left as it is where that path holds no tables.
fn play_fill(desktop: &mut Table) {
    const PATH: [&str; 3] = ["controls", "play", "normal"];
    let mut at = &*desktop;
    for key in PATH {
        match at.get(key) {
            Some(Value::Table(t)) => at = t,
            Some(_) => return,
            None => break,
        }
    }
    let Some(fill) = desktop.remove("play_fill") else { return };
    let mut at = desktop;
    for key in PATH {
        at = match at.entry(key).or_insert_with(|| Value::Table(Table::new())) {
            Value::Table(t) => t,
            _ => unreachable!("checked above"),
        };
    }
    at.insert("fill".into(), fill);
}

/// The two navigation sounds that had other names (in any case, as they were matched).
fn sound_names(sounds: &mut Table) {
    for (old, new) in [("systembrowse", "collection_browse"), ("quicksysselect", "jump")] {
        let older: Vec<String> = sounds.keys().filter(|k| k.eq_ignore_ascii_case(old)).cloned().collect();
        for k in older {
            rename(sounds, &k, new);
        }
    }
}

/// What the id rule learnt about one view: the ids it had before, and the ids of its top-level
/// elements by their name.
#[derive(Default)]
struct ViewIds {
    before: HashSet<String>,
    by_name: HashMap<String, Vec<String>>,
}

fn element_ids(t: &mut Table) {
    let mut unplaced = over_budget(t);
    let mut views = HashMap::new();
    for view in VIEWS {
        let left = unplaced.remove(view).unwrap_or_default();
        let mut reserved = inert_patch_keys(t, view);
        reserved.extend(left.iter().cloned());
        if let Some(Value::Array(els)) =
            t.get_mut(view).and_then(Value::as_table_mut).and_then(|v| v.get_mut("elements"))
        {
            let mut ids = give_ids(els, reserved);
            ids.by_name.retain(|name, _| !left.contains(name));
            views.insert(view, ids);
        }
    }
    for entry in patch_entries(t) {
        for (view, ids) in &views {
            if let Some(Value::Table(patches)) = entry.get_mut(*view) {
                rename_patch_keys(patches, ids);
            }
        }
    }
}

/// Every entry of the patch sets (`[overrides.<key>]`, `[variants.<name>]` …).
fn patch_entries(t: &mut Table) -> impl Iterator<Item = &mut Table> {
    t.iter_mut()
        .filter(|(k, _)| PATCH_SETS.contains(&k.as_str()))
        .filter_map(|(_, v)| v.as_table_mut())
        .flat_map(|set| set.iter_mut().filter_map(|(_, v)| v.as_table_mut()))
}

/// The patches of `view` in every entry of the patch sets.
fn view_patches<'a>(t: &'a Table, view: &'a str) -> impl Iterator<Item = &'a Table> {
    PATCH_SETS
        .iter()
        .filter_map(|set| t.get(*set)?.as_table())
        .flat_map(|set| set.values())
        .filter_map(move |entry| entry.get(view)?.as_table())
}

/// The patch keys of `view` that reach no element: no id in its scope, no top-level name.
fn inert_patch_keys(t: &Table, view: &str) -> HashSet<String> {
    let mut known = HashSet::new();
    if let Some(Value::Array(els)) = t.get(view).and_then(|v| v.get("elements")) {
        each_in_scope(els, &mut |e| known.extend(e.get("id").and_then(Value::as_str).map(str::to_string)));
        known.extend(els.iter().filter_map(|e| e.get("name")?.as_str()).map(str::to_string));
    }
    view_patches(t, view).flat_map(|patches| patches.keys()).filter(|k| !known.contains(*k)).cloned().collect()
}

/// Per view, the patch keys that name several top-level elements and are no id, when placing
/// them all would copy more than `NAME_PATCH_BUDGET` bytes in the whole file; none when it
/// wouldn't.
fn over_budget(t: &Table) -> HashMap<&'static str, HashSet<String>> {
    let mut copies = 0usize;
    let mut shared = HashMap::new();
    for view in VIEWS {
        let Some(Value::Array(els)) = t.get(view).and_then(|v| v.get("elements")) else { continue };
        let mut ids = HashSet::new();
        each_in_scope(els, &mut |e| ids.extend(e.get("id").and_then(Value::as_str).map(str::to_string)));
        // The elements that will have that name and an id, as `give_ids` counts them.
        let mut named: HashMap<&str, usize> = HashMap::new();
        for e in els.iter().filter_map(Value::as_table) {
            if let Some(name) = e.get("name").and_then(Value::as_str)
                && (!name.is_empty() || e.get("id").is_some_and(Value::is_str))
            {
                *named.entry(name).or_default() += 1;
            }
        }
        let keys: &mut HashSet<String> = shared.entry(view).or_default();
        for (k, patch) in view_patches(t, view).flatten() {
            if let Some(&n) = named.get(k.as_str())
                && n > 1
                && !ids.contains(k)
            {
                copies = copies.saturating_add(name_patch_copies(n, k, patch));
                keys.insert(k.clone());
            }
        }
    }
    if copies <= NAME_PATCH_BUDGET {
        shared.clear();
    }
    shared
}

/// Give ids in one scope (and, separately, in every scope inside it: item templates, repeated
/// boxes), none of them one of `reserved`.
fn give_ids(els: &mut [Value], reserved: HashSet<String>) -> ViewIds {
    // Both walks go in file order, so the n-th element of one is the n-th of the other.
    let mut before = HashSet::new();
    let mut repeated = Vec::new();
    each_in_scope(els, &mut |e| {
        let id = e.get("id").and_then(Value::as_str);
        repeated.push(id.is_some_and(|id| !before.insert(id.to_string())));
    });
    let mut taken = ident::IdScope::new(before.union(&reserved).cloned().collect());
    let mut n = 0;
    each_in_scope_mut(els, &mut |e| {
        let has_id = e.get("id").and_then(Value::as_str).is_some();
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if repeated[n] || (!has_id && !name.is_empty()) {
            let kind = e.get("type").and_then(Value::as_str).unwrap_or("element");
            let id = taken.claim(&name, kind);
            e.insert("id".into(), Value::String(id));
        }
        n += 1;
        if let Some(Value::Array(items)) = e.get_mut("item_elements") {
            give_ids(items, HashSet::new());
        }
        if repeats(e)
            && let Some(Value::Array(children)) = e.get_mut("children")
        {
            give_ids(children, HashSet::new());
        }
    });
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for e in els.iter().filter_map(Value::as_table) {
        if let (Some(name), Some(id)) = (e.get("name").and_then(Value::as_str), e.get("id").and_then(Value::as_str)) {
            by_name.entry(name.to_string()).or_default().push(id.to_string());
        }
    }
    ViewIds { before, by_name }
}

/// The element tables of a scope in file order: each element, then its children, unless they
/// are a scope of their own.
fn each_in_scope(els: &[Value], f: &mut dyn FnMut(&Table)) {
    for e in els.iter().filter_map(Value::as_table) {
        f(e);
        if let Some(Value::Array(children)) = e.get("children")
            && !repeats(e)
        {
            each_in_scope(children, f);
        }
    }
}

fn each_in_scope_mut(els: &mut [Value], f: &mut dyn FnMut(&mut Table)) {
    for e in els.iter_mut().filter_map(Value::as_table_mut) {
        f(e);
        let own_scope = repeats(e);
        if let Some(Value::Array(children)) = e.get_mut("children")
            && !own_scope
        {
            each_in_scope_mut(children, f);
        }
    }
}

/// A box or scroll repeated over a list (`Element::repeats`).
fn repeats(e: &Table) -> bool {
    matches!(e.get("type").and_then(Value::as_str), Some("box" | "scroll")) && e.contains_key("repeat")
}

fn rename_patch_keys(patches: &mut Table, view: &ViewIds) {
    // All taken out before any goes back, so a name and an id that are the same word can't
    // meet half way ("title" the name of one element, `title` the new id of another).
    let by_name: Vec<(String, Value)> = patches
        .keys()
        .filter(|k| !view.before.contains(*k) && view.by_name.contains_key(*k))
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|k| patches.remove_entry(&k))
        .collect();
    for (name, patch) in by_name {
        if let Some((last, rest)) = view.by_name[&name].split_last() {
            for id in rest {
                patches.entry(id.clone()).or_insert_with(|| patch.clone());
            }
            patches.entry(last.clone()).or_insert(patch);
        }
    }
}

#[cfg(test)]
mod tests;
