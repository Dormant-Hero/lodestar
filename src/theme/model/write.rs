//! Writing a whole theme back to `theme.toml` (the theme creator saves through this).
//!
//! The file reads like a hand-written theme: sections in a fixed order (`[theme]`, `[palette]`,
//! `[fonts]` … then the views with one `[[<view>.elements]]` block per element), each element
//! starting with `type` and `name`, values an element would get anyway left out, numbers in
//! their shortest form ("0.05", not "0.05000000074505806").
//!
//! Guarantees:
//!   * `ThemeFile::parse(&file.to_theme_toml(None)?) == file`, but for `[theme] format`, which
//!     the writer stamps: the file says the format it is written in. Checked on every write;
//!     when the tidy form wouldn't parse back the same, the complete form is written instead,
//!     and if even that doesn't, it is written anyway and the mismatch logged — a save that
//!     writes a bloated file is better than one that drops the creator's work.
//!   * Keys Lodestar doesn't know survive: inside elements through `Common::extra`; elsewhere
//!     (`[theme]`, `[palette]`, a view, an unknown section) `original` — the table the theme was
//!     read from — gives them back.
//!
//! Comments of a hand-written file are not kept. A theme a newer Lodestar wrote keeps its newer
//! format number, while what the creator adds to it is written in this version's shapes, so
//! editing such a theme here is best-effort.

use super::ThemeFile;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;
use toml::{Table, Value};

/// Every section of the format, in the order they are written. Sections a later Lodestar adds
/// to the model already have their place, so they never change where the others go.
const ROOT_ORDER: [&str; 33] = [
    "theme",
    "palette",
    "fonts",
    "color_schemes",
    "collection_art",
    "backdrop",
    "sounds",
    "music",
    "sound_effects",
    "music_level",
    "vars",
    "options",
    "strings",
    "picks",
    "console_data",
    "components",
    "element_styles",
    "text_styles",
    "motions",
    "screen_transitions",
    "transition_profiles",
    "desktop",
    "controller",
    "collections",
    "games",
    "details",
    "home",
    "status",
    "variants",
    "aspects",
    "overrides",
    "layers",
    "text_sizes",
];

const VIEWS: [&str; 5] = ["collections", "games", "details", "home", "status"];
/// Sections whose entries patch views (`[<set>.<name>.<view>]`).
const PATCH_SETS: [&str; 5] = ["overrides", "variants", "aspects", "layers", "text_sizes"];
/// Sections whose entries are tables of plain keys, each written as its own section.
const ENTRY_SETS: [&str; 8] =
    ["color_schemes", "collection_art", "strings", "console_data", "picks", "motions", "element_styles", "text_styles"];
/// Element keys written first, in this order.
const ELEMENT_FIRST: [&str; 10] =
    ["type", "name", "id", "visible", "visible_if", "hidden_if", "z", "pos", "size", "origin"];
/// Element keys holding nested elements (written as their own blocks).
const NESTED: [&str; 2] = ["children", "item_elements"];

impl ThemeFile {
    /// The theme as `theme.toml` text (see the module docs). `original`: the table the theme
    /// was read from, for keys Lodestar doesn't know outside elements.
    pub fn to_theme_toml(&self, original: Option<&Table>) -> anyhow::Result<String> {
        // The writer writes this format, or a newer one the file already named and whose keys
        // it kept. The theme the forms below are compared against must say the same: a file
        // that named another number (or no number) matches no form, and every save of it would
        // take the unchecked last resort.
        let mut want = self.clone();
        want.theme.format = self.theme.format.max(super::FORMAT);
        want.theme.unread.remove("format");
        let Value::Table(mut full) = Value::try_from(&want)? else {
            anyhow::bail!("theme did not serialise to a table");
        };
        // Set in the table every form below is made from, the last resort included, so it says
        // what the writer wrote, whatever the model was read from (`format` isn't serialised).
        if let Some(Value::Table(theme)) = full.get_mut("theme") {
            theme.insert("format".into(), Value::Integer(want.theme.format.into()));
        }
        let mut tidy = full.clone();
        tidy_root(&mut tidy);
        let mut tried = vec![tidy, full];
        if let Some(orig) = original {
            // Compared in the current format, so a key an older file spelt another way (a patch
            // keyed by an element's name) isn't taken for one the model doesn't know.
            let orig = super::load::upgraded(orig);
            if let Ok(Value::Table(known)) = Value::try_from(ThemeFile::from_root(orig.clone())) {
                for t in &mut tried {
                    carry_unknown(&orig, &known, t);
                }
            }
        }
        for t in &tried {
            let text = emit_root(t);
            if ThemeFile::parse(&text).is_ok_and(|back| back == want) {
                return Ok(text);
            }
        }
        // Last resort: the serializer's own layout of the complete form, which carries the keys
        // only `original` knew (it parses back the same for every theme the tests know). It is
        // written even when it doesn't read back: `save_now` on quit drops a text it can't get,
        // so an error here would lose the creator's work, and a bloated file loses nothing (one
        // too large to load is refused by `files::save`, which keeps the last good file).
        let text = toml::to_string_pretty(tried.last().expect("the complete form"))?;
        if !ThemeFile::parse(&text).is_ok_and(|back| back == want) {
            log::warn!("theme “{}”: saved, but the file doesn't read back as the theme in hand", want.theme.name);
        }
        Ok(text)
    }
}

impl serde::Serialize for ThemeFile {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        struct Fields<'a>(&'a ThemeFile);
        impl serde::Serialize for Fields<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                ThemeFile::serialize(self.0, s)
            }
        }
        let mut v = Value::try_from(Fields(self)).map_err(serde::ser::Error::custom)?;
        super::lenient::shorten_floats(&mut v);
        if let Value::Table(t) = &mut v {
            write_root_unread(self, t);
        }
        v.serialize(s)
    }
}

/// The top-level values the loader couldn't read, back in place: a whole section, or one
/// entry of a map section (`<section>.<entry>`, see `ThemeFile::unread`).
fn write_root_unread(file: &ThemeFile, t: &mut Table) {
    for (k, u) in file.unread.iter() {
        match k.split_once('.') {
            Some((section, entry)) => {
                let slot = t.entry(section).or_insert_with(|| Value::Table(Table::new()));
                if let Value::Table(st) = slot {
                    st.insert(entry.to_string(), u.raw.clone());
                }
            }
            None => {
                t.insert(k.clone(), u.raw.clone());
            }
        }
    }
}

/// The table an element of `kind` gets when it sets nothing (its defaults), cached.
pub(super) fn default_element_table(kind: &str) -> Option<&'static Table> {
    static CACHE: OnceLock<parking_lot::Mutex<HashMap<String, Option<&'static Table>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock();
    if let Some(t) = c.get(kind) {
        return *t;
    }
    let mut src = Table::new();
    src.insert("type".into(), Value::String(kind.into()));
    let made = Value::Table(src).try_into::<super::Element>().ok().and_then(|e| Value::try_from(e).ok()).and_then(
        |v| match v {
            Value::Table(mut t) => {
                t.iter_mut().map(|(_, v)| v).for_each(super::lenient::shorten_floats);
                Some(&*Box::leak(Box::new(t)))
            }
            _ => None,
        },
    );
    c.insert(kind.to_string(), made);
    made
}

/// Leave out of an element table what equals its defaults (recursively into plain tables).
fn prune_element(t: &mut Table) {
    for k in NESTED {
        if let Some(Value::Array(a)) = t.get_mut(k) {
            for e in a.iter_mut() {
                if let Value::Table(et) = e {
                    prune_element(et);
                }
            }
        }
    }
    let Some(kind) = t.get("type").and_then(Value::as_str).map(str::to_string) else { return };
    let Some(def) = default_element_table(&kind) else { return };
    prune_against(t, def, true);
}

fn prune_against(t: &mut Table, def: &Table, top: bool) {
    let keys: Vec<String> = t.keys().cloned().collect();
    for k in keys {
        if top && (k == "type" || NESTED.contains(&k.as_str())) {
            continue;
        }
        let Some(d) = def.get(&k) else { continue };
        let same = match (t.get_mut(&k), d) {
            (Some(Value::Table(sub)), Value::Table(dsub)) => {
                prune_against(sub, dsub, false);
                sub.is_empty()
            }
            (Some(v), d) => v == d,
            (None, _) => false,
        };
        if same {
            t.remove(&k);
        }
    }
}

fn tidy_root(t: &mut Table) {
    t.iter_mut().map(|(_, v)| v).for_each(super::lenient::shorten_floats);
    let prune_view = |vt: &mut Table| {
        if let Some(Value::Array(els)) = vt.get_mut("elements") {
            for e in els.iter_mut() {
                if let Value::Table(et) = e {
                    prune_element(et);
                }
            }
        }
    };
    for view in VIEWS {
        if let Some(Value::Table(vt)) = t.get_mut(view) {
            prune_view(vt);
        }
    }
    if let Some(Value::Table(parts)) =
        t.get_mut("desktop").and_then(Value::as_table_mut).and_then(|d| d.get_mut("views"))
    {
        for vt in parts.iter_mut().filter_map(|(_, v)| v.as_table_mut()) {
            prune_view(vt);
        }
    }
    // Empty per-view tables of overrides / variants / layouts, and empty sets.
    for set in PATCH_SETS {
        if let Some(Value::Table(s)) = t.get_mut(set) {
            for o in s.iter_mut().map(|(_, v)| v) {
                if let Value::Table(ot) = o {
                    ot.retain(|_, v| !matches!(v, Value::Table(x) if x.is_empty()));
                }
            }
        }
        if matches!(t.get(set), Some(Value::Table(s)) if s.is_empty()) {
            t.remove(set);
        }
    }
}

/// Copy keys of `raw` that the model doesn't know (absent from `known`, the model's reading of
/// `raw` written out again) into `out`, through tables only (arrays are the model's own).
fn carry_unknown(raw: &Table, known: &Table, out: &mut Table) {
    for (k, rv) in raw {
        match known.get(k) {
            None => {
                if !out.contains_key(k) {
                    out.insert(k.clone(), rv.clone());
                }
            }
            Some(Value::Table(kt)) => {
                if let (Value::Table(rt), Some(Value::Table(ot))) = (rv, out.get_mut(k)) {
                    carry_unknown(rt, kt, ot);
                }
            }
            Some(_) => {}
        }
    }
}

/// A key as TOML writes it: bare when it can be.
fn toml_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_string()
    } else {
        Value::String(k.to_string()).to_string()
    }
}

fn path_of(parts: &[&str]) -> String {
    parts.iter().map(|p| toml_key(p)).collect::<Vec<_>>().join(".")
}

fn inline(out: &mut String, k: &str, v: &Value) {
    let _ = writeln!(out, "{} = {}", toml_key(k), v);
}

/// What goes into its own `[section]` (true) instead of a `key = value` line.
#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    View,
    Element,
    PatchSet,
    Patch,
    /// `[desktop]`: its `frame`, `controls` and `views` get sections of their own.
    Desktop,
    /// A table whose every entry is a section of plain keys (`[desktop.controls.<name>]`).
    Entries,
    /// `[desktop.views]`: every part is a view.
    DeskViews,
    /// `[options]`: every entry a section, its `patch` a set of patches by choice.
    Options,
    OptionEntry,
    /// `[components]`: every entry an element.
    Components,
    /// `[transition_profiles]`: every entry a section, then its `moments` table.
    Profiles,
    Profile,
    /// Everything inline.
    Flat,
}

fn emit_root(t: &Table) -> String {
    let mut out = String::new();
    // Plain values first: they belong to the root only before any [section].
    let mut keys: Vec<&String> = t.keys().collect();
    keys.sort_by_key(|k| (ROOT_ORDER.iter().position(|r| r == k).unwrap_or(ROOT_ORDER.len()), (*k).clone()));
    let blocks = |k: &str| k == "music_level" && is_table_array(&t[k]);
    for k in &keys {
        if !matches!(t[k.as_str()], Value::Table(_)) && !blocks(k) {
            inline(&mut out, k, &t[k.as_str()]);
        }
    }
    for k in &keys {
        match &t[k.as_str()] {
            Value::Table(sub) => emit_section(&mut out, &[k.as_str()], sub, root_ctx(k), false),
            Value::Array(a) if blocks(k) => {
                for b in a.iter().filter_map(Value::as_table) {
                    emit_section(&mut out, &[k.as_str()], b, Ctx::Flat, true);
                }
            }
            _ => {}
        }
    }
    out
}

/// How a top-level section is laid out.
fn root_ctx(k: &str) -> Ctx {
    if VIEWS.contains(&k) {
        Ctx::View
    } else if PATCH_SETS.contains(&k) {
        Ctx::PatchSet
    } else if ENTRY_SETS.contains(&k) {
        Ctx::Entries
    } else {
        match k {
            "desktop" | "controller" => Ctx::Desktop,
            "options" => Ctx::Options,
            "components" => Ctx::Components,
            "transition_profiles" => Ctx::Profiles,
            _ => Ctx::Flat,
        }
    }
}

fn emit_section(out: &mut String, path: &[&str], t: &Table, ctx: Ctx, array: bool) {
    if !out.is_empty() {
        out.push('\n');
    }
    if array {
        let _ = writeln!(out, "[[{}]]", path_of(path));
    } else {
        let _ = writeln!(out, "[{}]", path_of(path));
    }
    let mut keys: Vec<&String> = t.keys().collect();
    if ctx == Ctx::Element {
        keys.sort_by_key(|k| (ELEMENT_FIRST.iter().position(|r| r == k).unwrap_or(ELEMENT_FIRST.len()), (*k).clone()));
    }
    let leaf_box = ctx == Ctx::Element && is_box(t) && t.get("children").is_some_and(only_leaves);
    let own_section = |k: &str, v: &Value| -> bool {
        match ctx {
            Ctx::View => k == "elements" && is_table_array(v),
            Ctx::Element => NESTED.contains(&k) && is_table_array(v) && !(leaf_box && k == "children"),
            Ctx::PatchSet | Ctx::Entries | Ctx::DeskViews | Ctx::Options | Ctx::Components | Ctx::Profiles => {
                matches!(v, Value::Table(_))
            }
            Ctx::OptionEntry => k == "patch" && matches!(v, Value::Table(_)),
            Ctx::Profile => k == "moments" && matches!(v, Value::Table(_)),
            Ctx::Patch => VIEWS.contains(&k) && matches!(v, Value::Table(_)),
            Ctx::Desktop => matches!(k, "frame" | "controls" | "views") && matches!(v, Value::Table(_)),
            Ctx::Flat => false,
        }
    };
    for k in &keys {
        let v = &t[k.as_str()];
        if leaf_box && k.as_str() == "children" {
            inline_list(out, k, v);
        } else if !own_section(k, v) {
            inline(out, k, v);
        }
    }
    for k in &keys {
        let v = &t[k.as_str()];
        if !own_section(k, v) {
            continue;
        }
        let mut p: Vec<&str> = path.to_vec();
        p.push(k.as_str());
        match (ctx, v) {
            (Ctx::View | Ctx::Element, Value::Array(a)) => {
                for e in a {
                    if let Value::Table(et) = e {
                        emit_section(out, &p, et, Ctx::Element, true);
                    }
                }
            }
            (Ctx::PatchSet, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::Patch, false),
            (Ctx::Patch | Ctx::Entries | Ctx::Profile, Value::Table(sub)) => {
                emit_section(out, &p, sub, Ctx::Flat, false)
            }
            (Ctx::Options, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::OptionEntry, false),
            (Ctx::OptionEntry, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::PatchSet, false),
            (Ctx::Components, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::Element, false),
            (Ctx::Profiles, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::Profile, false),
            (Ctx::DeskViews, Value::Table(sub)) => emit_section(out, &p, sub, Ctx::View, false),
            (Ctx::Desktop, Value::Table(sub)) => {
                let next = match k.as_str() {
                    "controls" => Ctx::Entries,
                    "views" => Ctx::DeskViews,
                    _ => Ctx::Flat,
                };
                emit_section(out, &p, sub, next, false);
            }
            _ => {}
        }
    }
}

/// A box's children that are all leaves are written in its own table, one per line; a child
/// box or scroll gets a block of its own, so header depth is the depth of boxes.
fn inline_list(out: &mut String, k: &str, v: &Value) {
    let Value::Array(items) = v else { return inline(out, k, v) };
    let _ = writeln!(out, "{} = [", toml_key(k));
    for item in items {
        let _ = writeln!(out, "    {item},");
    }
    out.push_str("]\n");
}

fn is_box(t: &Table) -> bool {
    matches!(t.get("type").and_then(Value::as_str), Some("box" | "scroll"))
}

fn only_leaves(v: &Value) -> bool {
    matches!(v, Value::Array(a) if a.iter().all(|c| c.as_table().is_some_and(|ct| !is_box(ct))))
}

fn is_table_array(v: &Value) -> bool {
    matches!(v, Value::Array(a) if !a.is_empty() && a.iter().all(|e| matches!(e, Value::Table(_))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_theme_is_written_tidy_and_reads_back_the_same() {
        for (key, src) in crate::theme::builtin::SOURCES {
            let t = ThemeFile::parse(src).unwrap();
            let text = t.to_theme_toml(None).unwrap();
            assert_eq!(ThemeFile::parse(&text).unwrap(), t, "{key}");
            // The tidy form, not a fallback: elements start with their type, no float noise,
            // defaults left out.
            assert!(text.contains("[[games.elements]]\ntype = "), "{key}:\n{text}");
            let noisy = text
                .split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .any(|w| w.split_once('.').is_some_and(|(a, b)| !a.is_empty() && b.len() > 7));
            assert!(!noisy, "{key}: float noise\n{text}");
            assert!(!text.contains("visible = true"), "{key}: defaults written\n{text}");
            // Writing again gives the very same text (stable files, quiet diffs).
            assert_eq!(ThemeFile::parse(&text).unwrap().to_theme_toml(None).unwrap(), text, "{key}");
        }
    }

    #[test]
    fn unknown_keys_survive_a_save_everywhere() {
        let src = r##"
top_level_note = "made by hand"
[theme]
name = "U"
website = "example.org"
[palette]
accent = "#ff0000"
glow = "#00ff00"
[games]
mood = "calm"
[[games.elements]]
type = "image"
name = "bg"
path = "{art.hero}"
future_effect = { strength = 0.5 }
[[games.elements]]
type = "stack"
name = "s"
[[games.elements.children]]
type = "text"
text = "{game.name}"
sparkle = true
[future_section]
a = 1
"##;
        let raw: Table = toml::from_str(src).unwrap();
        let t = ThemeFile::parse(src).unwrap();
        let text = t.to_theme_toml(Some(&raw)).unwrap();
        let back: Table = toml::from_str(&text).unwrap();
        assert_eq!(back["top_level_note"].as_str(), Some("made by hand"));
        assert_eq!(back["theme"]["website"].as_str(), Some("example.org"));
        assert_eq!(back["palette"]["glow"].as_str(), Some("#00ff00"));
        assert_eq!(back["games"]["mood"].as_str(), Some("calm"));
        assert_eq!(back["future_section"]["a"].as_integer(), Some(1));
        let els = back["games"]["elements"].as_array().unwrap();
        assert_eq!(els[0]["future_effect"]["strength"].as_float(), Some(0.5));
        assert_eq!(els[1]["children"][0]["sparkle"].as_bool(), Some(true));
        assert_eq!(ThemeFile::parse(&text).unwrap(), t);
        // The element's unknown key is in the model (the creator shows it).
        assert!(t.games.elements[0].common().extra.contains_key("future_effect"));
    }

    #[test]
    fn an_older_files_patch_keys_are_not_carried_back_as_unknown() {
        // Read, the patch goes by the element's new id; the name it was keyed by is the older
        // file's spelling of the same patch, not a key to keep.
        let src = r##"
[theme]
name = "Old"
[[games.elements]]
type = "image"
name = "Cover Art"
[variants.Big.games."Cover Art"]
opacity = 0.5
"##;
        let raw: Table = toml::from_str(src).unwrap();
        let t = ThemeFile::parse(src).unwrap();
        let text = t.to_theme_toml(Some(&raw)).unwrap();
        assert!(text.contains("[variants.Big.games]\ncover-art = "), "{text}");
        assert!(!text.contains("Cover Art\" ="), "{text}");
        // The tidy form, not the serializer's fallback.
        assert!(!text.contains("rotation = "), "{text}");
        assert_eq!(ThemeFile::parse(&text).unwrap(), t);
    }

    /// A theme written by a newer Lodestar: `format` holds `marker`, and the file has a section
    /// and a `[palette]` key this Lodestar doesn't know.
    fn newer_file(marker: &str) -> String {
        format!(
            "[theme]\nname = \"Newer\"\nformat = {marker}\n\n[palette]\nglow = \"#00ff00\"\n\n\
             [[games.elements]]\ntype = \"image\"\nid = \"bg\"\n\n[future_section]\na = 1\n"
        )
    }

    #[test]
    fn a_newer_formats_file_is_saved_tidy_and_keeps_its_marker() {
        let newer = super::super::FORMAT + 1;
        let src = newer_file(&newer.to_string());
        let raw: Table = toml::from_str(&src).unwrap();
        let t = ThemeFile::parse(&src).unwrap();
        assert_eq!(t.theme.format, newer);
        let text = t.to_theme_toml(Some(&raw)).unwrap();
        // The tidy form, not the serializer's fallback.
        assert!(!text.contains("rotation = "), "{text}");
        let back: Table = toml::from_str(&text).unwrap();
        assert_eq!(back["theme"]["format"].as_integer(), Some(newer.into()), "the newer format is kept: {text}");
        assert_eq!(back["palette"]["glow"].as_str(), Some("#00ff00"), "{text}");
        assert_eq!(back["future_section"]["a"].as_integer(), Some(1), "{text}");
        assert_eq!(ThemeFile::parse(&text).unwrap(), t);
    }

    #[test]
    fn a_format_marker_this_lodestar_cant_hold_is_written_as_this_format() {
        // A string is an older file, which the upgrader stamps; a number too big for the model
        // is left to the writer, which mustn't compare the save with the marker it couldn't read.
        for marker in ["\"2\"", "4294967296"] {
            let src = newer_file(marker);
            let raw: Table = toml::from_str(&src).unwrap();
            let t = ThemeFile::parse(&src).unwrap();
            let text = t.to_theme_toml(Some(&raw)).unwrap();
            assert!(!text.contains("rotation = "), "{text}");
            let back: Table = toml::from_str(&text).unwrap();
            assert_eq!(back["theme"]["format"].as_integer(), Some(super::super::FORMAT.into()), "{text}");
            assert_eq!(back["future_section"]["a"].as_integer(), Some(1), "{text}");
        }
    }

    #[test]
    fn the_last_resort_keeps_what_only_the_original_knew() {
        // A box on a controller screen reads back as a part Lodestar can't use there, so no
        // form reads back as the theme in hand and the save takes the last resort.
        let src = "[theme]\nname = \"Odd\"\n\n[[desktop.views.page.elements]]\ntype = \"box\"\nid = \"b\"\n\n\
                   [future_section]\na = 1\n";
        let raw: Table = toml::from_str(src).unwrap();
        let mut t = ThemeFile::parse(src).unwrap();
        let b = t.desktop.views.get(crate::theme::model::DeskPart::Page).unwrap().elements[0].clone();
        t.games.elements.push(b);
        let text = t.to_theme_toml(Some(&raw)).unwrap();
        assert!(text.contains("rotation = "), "the last resort: {text}");
        let back: Table = toml::from_str(&text).unwrap();
        assert_eq!(back["future_section"]["a"].as_integer(), Some(1), "{text}");
        assert_eq!(back["theme"]["format"].as_integer(), Some(super::super::FORMAT.into()), "{text}");
    }

    #[test]
    fn sections_a_later_lodestar_adds_are_written_in_their_place_and_shape() {
        // This Lodestar's model doesn't hold these yet; they are carried over, and laid out the
        // way the format writes them.
        let src = r##"
[[music_level]]
at = 0.5
[text_sizes.Large.games.title]
style = { font_size = 0.07 }
[transition_profiles.soft]
ms = 300
moments = { enter = "fade" }
[components.hdr]
type = "box"
children = [{ type = "text", text = "{game.name}" }]
[options.blur]
type = "choice"
patch = { on = { games = { bg = { blur = 8 } } } }
[strings.de]
play = "Spielen"
[vars]
gap = 12
[[games.elements]]
type = "image"
id = "bg"
[theme]
name = "Later"
"##;
        let raw: Table = toml::from_str(src).unwrap();
        let t = ThemeFile::parse(src).unwrap();
        let text = t.to_theme_toml(Some(&raw)).unwrap();
        let headers: Vec<&str> = text.lines().filter(|l| l.starts_with('[')).collect();
        let order = |h: &str| headers.iter().position(|x| *x == h).unwrap_or_else(|| panic!("{h}\n{text}"));
        let expected = [
            "[theme]",
            "[[music_level]]",
            "[vars]",
            "[options.blur]",
            "[options.blur.patch.on.games]",
            "[strings.de]",
            "[components.hdr]",
            "[transition_profiles.soft]",
            "[transition_profiles.soft.moments]",
            "[[games.elements]]",
            "[text_sizes.Large.games]",
        ];
        for pair in expected.windows(2) {
            assert!(order(pair[0]) < order(pair[1]), "{} before {}\n{text}", pair[0], pair[1]);
        }
        assert!(text.contains("[strings.de]\nplay = \"Spielen\""), "{text}");
        assert!(text.contains("[components.hdr]\ntype = \"box\"\nchildren = [\n"), "{text}");
        let back: Table = toml::from_str(&text).unwrap();
        for k in ["music_level", "text_sizes", "transition_profiles", "components", "options", "strings", "vars"] {
            assert_eq!(back[k], raw[k], "{k}");
        }
    }

    #[test]
    fn overrides_variants_and_schemes_are_written_as_readable_sections() {
        let src = r##"
[theme]
name = "O"
[games]
[[games.elements]]
type = "image"
name = "bg"
[overrides."platform:sony_playstation2".games.bg]
path = "consoles/ps2.jpg"
[overrides.steam]
display_name = "Steam"
[variants.Grid.games.bg]
opacity = 0.5
[aspects."4:3".games.bg]
size = [1.0, 0.8]
[color_schemes.light]
label = "Light"
palette = { dark = false }
"##;
        let t = ThemeFile::parse(src).unwrap();
        let text = t.to_theme_toml(None).unwrap();
        assert_eq!(ThemeFile::parse(&text).unwrap(), t);
        assert!(text.contains("[overrides.\"platform:sony_playstation2\".games]\nbg = "), "{text}");
        assert!(text.contains("[variants.Grid.games]"), "{text}");
        assert!(text.contains("[aspects.\"4:3\".games]"), "{text}");
        assert!(text.contains("[color_schemes.light]\nlabel = \"Light\""), "{text}");
        // Empty per-view tables aren't written.
        assert!(!text.contains("[overrides.steam.games]"), "{text}");
    }
}
