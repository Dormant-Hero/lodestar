//! Checking a theme, in plain words: what would stop it working, what looks like a mistake,
//! and what is only worth knowing.

use super::bindings;
use super::fields::{Row, Widget};
use super::ops::ElPath;
use crate::theme::model::notes::{Note, NoteKind, Wants};
use crate::theme::paths::ThemeFolder;
use crate::theme::*;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Controller mode can't use the theme as it is.
    Problem,
    /// Probably not what was meant.
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub level: Level,
    pub text: String,
    /// The element it is about (click to select it).
    pub at: Option<(ViewKind, ElPath)>,
    /// The key it is about: in the element (`style.color`), or, with no element, in the
    /// theme's own sections (`desktop.window_radius`).
    pub key: Option<String>,
}

pub const VIEW_NAMES: [(ViewKind, &str); 4] = [
    (ViewKind::Home, "Start page"),
    (ViewKind::Collections, "Collections"),
    (ViewKind::Games, "Games"),
    (ViewKind::Details, "Game page"),
];

pub fn view_name(k: ViewKind) -> &'static str {
    VIEW_NAMES.iter().find(|(v, _)| *v == k).map(|(_, n)| *n).unwrap_or("view")
}

fn label(e: &Element) -> String {
    let n = e.common().name.trim();
    if n.is_empty() { format!("a {}", super::ops::kind_word(e).to_lowercase()) } else { format!("“{n}”") }
}

/// `{game.backdrop}` anywhere but as a whole entry of a picture's `path`, where it is put in.
fn misplaced_backdrop(e: &Element) -> bool {
    use crate::theme::model::backdrop::BACKDROP;
    let whole = match e {
        Element::Image { path, .. } => path.0.iter().filter(|p| p.as_str() == BACKDROP).count(),
        _ => 0,
    };
    texts(e).iter().map(|t| t.matches(BACKDROP).count()).sum::<usize>() > whole
}

/// Every text of an element that may hold bindings, with what it is.
fn texts(e: &Element) -> Vec<&str> {
    let c = e.common();
    let mut v: Vec<&str> = vec![];
    v.extend(c.visible_if.as_deref());
    v.extend(c.hidden_if.as_deref());
    v.extend(c.item_subtext.as_deref());
    v.extend(c.item_caption.as_deref());
    match e {
        Element::Image { path, fallback_text, .. } => {
            v.extend(path.0.iter().map(String::as_str));
            v.extend(fallback_text.as_deref());
        }
        Element::Text { text, .. } => v.push(text),
        Element::Carousel { item_image, item_text, .. } | Element::Grid { item_image, item_text, .. } => {
            v.extend(item_image.0.iter().map(String::as_str));
            v.push(item_text);
        }
        Element::Rows { item_image, item_text, title, .. } => {
            v.extend(item_image.0.iter().map(String::as_str));
            v.push(item_text);
            v.push(title);
        }
        Element::TextList { item_text, .. } => v.push(item_text),
        Element::Rating { value, .. } | Element::DateTime { value, .. } => v.push(value),
        Element::Rect { fill: Some(f), .. } => v.push(f),
        _ => {}
    }
    v
}

/// Theme files an element uses (pictures, videos, fonts).
fn files(e: &Element) -> Vec<&str> {
    let mut v: Vec<&str> = vec![];
    match e {
        Element::Image { path, .. } => {
            // Only the first picture must exist (the others are tried after it); a fixed path
            // is checked.
            let first = path.split().0;
            if !first.is_empty() && !first.contains('{') {
                v.push(first);
            }
            v.extend(path.videos().filter(|p| !p.contains('{')));
        }
        Element::TextList { selector_image: Some(p), .. } => v.push(p),
        Element::Rating { filled_path, unfilled_path, .. } => {
            v.extend(filled_path.as_deref());
            v.extend(unfilled_path.as_deref());
        }
        _ => {}
    }
    v
}

fn text_style(e: &Element) -> Option<&TextStyle> {
    match e {
        Element::Text { style, .. }
        | Element::TextList { style, .. }
        | Element::DateTime { style, .. }
        | Element::Rail { style, .. }
        | Element::HelpBar { style, .. } => Some(style),
        Element::Carousel { item_text_style, .. } | Element::Grid { item_text_style, .. } => Some(item_text_style),
        _ => None,
    }
}

/// Why the theme path `path` names no file Lodestar uses, in words that follow "which": None
/// when the folder's index holds it, or when it is no file of the folder (empty, a binding, a
/// built-in or system font).
fn file_problem(folder: &ThemeFolder, path: &str) -> Option<String> {
    let p = path.trim();
    if p.is_empty() || p.contains('{') || p.starts_with("system:") || p.starts_with("builtin:") {
        return None;
    }
    let rel = p.strip_prefix("./").unwrap_or(p);
    if folder.has(rel) {
        return None;
    }
    let leaves = Path::new(rel).is_absolute()
        || rel.starts_with('~')
        || rel.contains('\\')
        || rel.split('/').any(|c| c == "..")
        || rel.as_bytes().get(1) == Some(&b':');
    Some(if leaves {
        "leaves the theme's folder, so Lodestar doesn't use it".into()
    } else if let Some(other) = folder.other_case(rel) {
        format!("isn't in the theme folder: it holds “{other}”, and the capitals must match")
    } else if folder.refuses(rel) {
        "is in the theme folder, but Lodestar doesn't use it: a link leading out, a hidden name, or no plain file"
            .into()
    } else {
        "isn't in the theme folder".into()
    })
}

/// How much a note matters on the Check page.
fn note_level(kind: &NoteKind) -> Level {
    match kind {
        NoteKind::LaterVersion { .. } => Level::Note,
        NoteKind::Unused { .. } | NoteKind::UnknownName { .. } | NoteKind::OtherKind { .. } => Level::Problem,
        NoteKind::Unread { .. }
        | NoteKind::Clamped { .. }
        | NoteKind::Trimmed { .. }
        | NoteKind::NotFinite
        | NoteKind::Cut { .. }
        | NoteKind::More { .. } => Level::Warning,
    }
}

/// The loader's reason for a value it couldn't read, in plain words: "invalid type: string
/// \"half\", expected f32" is "“half” isn't a number", and "unknown field `zzkey`, expected
/// one of …" is "Lodestar has no key “zzkey” here". A reason it doesn't recognise is kept.
pub fn plain_reason(reason: &str) -> String {
    let quoted = |r: &str| r.split_once('`').and_then(|(_, r)| r.split_once('`')).map(|(k, _)| k.to_string());
    if let Some(k) = reason.strip_prefix("unknown field ").and_then(quoted) {
        return format!("Lodestar has no key “{k}” here");
    }
    if let Some(w) = reason.strip_prefix("unknown variant ").and_then(quoted) {
        return format!("“{w}” isn't one of the words it takes");
    }
    let Some((found, wanted)) = reason.strip_prefix("invalid type: ").and_then(|r| r.rsplit_once(", expected ")) else {
        return reason.to_string();
    };
    let found = match found.split_once(' ') {
        Some((_, v)) if v.starts_with('"') => format!("“{}”", v.trim_matches('"')),
        Some((_, v)) => v.trim_matches('`').to_string(),
        None => match found {
            "sequence" => "a list".to_string(),
            "map" => "a table".to_string(),
            other => other.to_string(),
        },
    };
    let wanted = match wanted.trim_start_matches("a ").trim_start_matches("an ") {
        "f32" | "f64" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "number" | "integer" => {
            "a number"
        }
        "boolean" => "true or false",
        "string" => "text",
        w if w.starts_with("sequence") || w.starts_with("array") || w.starts_with("tuple") => "a list",
        w if w.starts_with("struct") || w == "map" => "a table",
        _ => return reason.to_string(),
    };
    format!("{found} isn't {wanted}")
}

/// The Check page's line for one of the notes loading gives (`ThemeFile::load`).
pub fn note_finding(note: &Note) -> Finding {
    let key = &note.key;
    let text = match &note.kind {
        NoteKind::Unread { reason } => {
            format!("{key} can't be read ({}); it is kept in the file as it is.", plain_reason(reason))
        }
        NoteKind::LaterVersion { drawn_as } => {
            format!("{key}: kept in the file, and drawn by a later version of Lodestar; this one draws {drawn_as}.")
        }
        NoteKind::Unused { reason } => format!("{key}: kept in the file, but not used: {reason}."),
        NoteKind::Clamped { value, range, entry } => format!(
            "{key} was {value}{}, past what Lodestar draws ({} to {}): the nearer end is used.",
            entry.as_ref().map_or(String::new(), |e| format!(" (the palette's “{e}”)")),
            range.min,
            range.max
        ),
        NoteKind::Trimmed { count, kept } => {
            format!("{key} lists {count}: Lodestar uses the first {kept}, and saves those.")
        }
        NoteKind::NotFinite => format!("{key} isn't a number Lodestar can draw: its default is used."),
        NoteKind::UnknownName { name, wants } => {
            format!("{key} names “{name}”, which the theme's [palette] hasn't got: {}.", unfilled(*wants))
        }
        NoteKind::OtherKind { name, wants } => {
            let (has, needed) = match wants {
                Wants::Colour => ("a number", "a colour"),
                Wants::Number => ("a colour", "a number"),
            };
            format!(
                "{key} names “{name}”, {has} in the theme's [palette], where {needed} is needed: {}.",
                unfilled(*wants)
            )
        }
        NoteKind::Cut { bytes, kept } => {
            format!("{key} is {} KB long: Lodestar uses its first {} KB, and saves those.", bytes >> 10, kept >> 10)
        }
        NoteKind::More { count } => {
            format!("…and {count} more notes, not listed here: fix the ones above and check again.")
        }
    };
    Finding { level: note_level(&note.kind), text, at: None, key: None }
}

/// The view a note's or a section's name stands for.
fn view_of(name: &str) -> Option<ViewKind> {
    Some(match name {
        "collections" => ViewKind::Collections,
        "games" => ViewKind::Games,
        "details" => ViewKind::Details,
        "home" => ViewKind::Home,
        _ => return None,
    })
}

/// Where a note's key points: the element on a screen it is about, if any, and the key — in
/// that element (`style.color`), or in the theme's own sections (`desktop.window_radius`). It
/// reads both ways notes are written: `[games] info/title.style.color` (an element by its id,
/// or `#2` by its place, inside its parents) and `games.elements[0].children[1].text`. A place
/// that can't be told for sure (`#0` of an element with parts and items both) gives no element.
pub fn note_place(file: &ThemeFile, key: &str) -> (Option<(ViewKind, ElPath)>, Option<String>) {
    if key.is_empty() {
        return (None, None);
    }
    if let Some(rest) = key.strip_prefix('[') {
        let Some((section, rest)) = rest.split_once(']') else { return (None, None) };
        let rest = rest.trim_start();
        let parts: Vec<&str> = section.split('.').collect();
        let view = match parts[..] {
            [name] => view_of(name),
            ["variants" | "aspects" | "overrides", _, name] => view_of(name),
            _ => None,
        };
        if let (Some(view), Some((els, inner))) = (view, rest.split_once('.')) {
            let at = by_ids(file, view, els).map(|p| (view, p));
            return (at, Some(inner.to_string()));
        }
        let section = if parts.first() == Some(&"desktop") && parts.get(1) == Some(&"views") {
            parts[..parts.len().min(3)].join(".")
        } else if view.is_some() && parts.len() > 1 {
            return (None, None);
        } else if rest.is_empty() || parts.get(1) == Some(&"views") {
            section.to_string()
        } else {
            format!("{section}.{rest}")
        };
        return (None, Some(section));
    }
    let mut parts = key.splitn(2, '.');
    let (head, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let Some(view) = view_of(head).filter(|_| rest.starts_with("elements[")) else {
        return (None, Some(key.to_string()));
    };
    let mut rest = rest;
    let mut at: Option<ElPath> = None;
    let index = |s: &str, list: &str| -> Option<(usize, usize)> {
        let s = s.strip_prefix(list)?.strip_prefix('[')?;
        let close = s.find(']')?;
        Some((s[..close].parse().ok()?, list.len() + close + 2))
    };
    while let Some((list, nest)) = [
        ("elements", None),
        ("children", Some(super::ops::Nest::Children)),
        ("item_elements", Some(super::ops::Nest::Items)),
    ]
    .into_iter()
    .find(|(l, _)| rest.starts_with(&format!("{l}[")))
    {
        let Some((i, used)) = index(rest, list) else { break };
        at = match (at, nest) {
            (None, None) => Some(ElPath::top(i)),
            (Some(p), Some(n)) => Some(p.child(n, i)),
            _ => return (None, Some(key.to_string())),
        };
        rest = rest[used..].trim_start_matches('.');
    }
    let els = file.view(view).map_or(&[][..], |v| v.elements.as_slice());
    let at = at.filter(|p| super::ops::get(els, p).is_some()).map(|p| (view, p));
    (at, (!rest.is_empty()).then(|| rest.to_string()))
}

/// The element named `els` (`info/title`, `#2/year`: ids, or `#` and a place, from the top) on
/// the screen `view`.
fn by_ids(file: &ThemeFile, view: ViewKind, els: &str) -> Option<ElPath> {
    let list = &file.view(view)?.elements;
    let mut names = els.split('/');
    let pick = |list: &[Element], name: &str| match name.strip_prefix('#') {
        Some(i) => i.parse::<usize>().ok().filter(|i| *i < list.len()),
        None => list.iter().position(|e| e.common().id == name),
    };
    let mut path = ElPath::top(pick(list, names.next()?)?);
    for name in names {
        let e = super::ops::get(list, &path)?;
        let (children, items) = (e.children(), &e.common().item_elements);
        let in_children = pick(children, name);
        let in_items = pick(items, name);
        path = match (in_children, in_items) {
            (Some(i), None) => path.child(super::ops::Nest::Children, i),
            (None, Some(i)) => path.child(super::ops::Nest::Items, i),
            _ => return None,
        };
    }
    Some(path)
}

/// What a key of the descriptor's `widget` takes from the palette when it names an entry.
fn wants_of(widget: &Widget) -> Option<Wants> {
    match widget {
        Widget::Color | Widget::Brush => Some(Wants::Colour),
        Widget::Number { .. } | Widget::Sides4 | Widget::Corners4 | Widget::Points2 => Some(Wants::Number),
        Widget::Shorthand(short, _) => wants_of(short),
        Widget::List(entry) => wants_of(entry),
        _ => None,
    }
}

/// Whether the theme's palette has an entry `name` of the kind `wants`: the line saying what
/// is wrong when it hasn't.
fn named(file: &ThemeFile, name: &str, wants: Wants) -> Option<String> {
    named_then(file, name, wants, unfilled(wants))
}

/// `named`, ending with what is done instead (`then`).
fn named_then(file: &ThemeFile, name: &str, wants: Wants, then: &str) -> Option<String> {
    let name = name.split('/').next().unwrap_or(name);
    let colour = palette_slot(&file.palette, name).is_some()
        || matches!(file.palette.extra.get(name), Some(PaletteValue::Color(_)));
    let number = matches!(file.palette.extra.get(name), Some(PaletteValue::Number(_)));
    let (has, other) = match wants {
        Wants::Colour => (colour, number),
        Wants::Number => (number, colour),
    };
    if has {
        return None;
    }
    if !other {
        return Some(format!("names “@{name}”, which the theme's [palette] hasn't got: {then}"));
    }
    let (has, needed) = match wants {
        Wants::Colour => ("a number", "a colour"),
        Wants::Number => ("a colour", "a number"),
    };
    Some(format!("names “@{name}”, {has} in the theme's [palette], where {needed} is needed: {then}"))
}

/// The value `v` is of a kind a key edited with `widget` can hold.
fn fits(widget: &Widget, v: &toml::Value) -> bool {
    use toml::Value;
    let reference = v.as_str().is_some_and(|s| s.starts_with('@'));
    match (widget, v) {
        (Widget::Number { .. }, Value::Integer(_) | Value::Float(_)) => true,
        (Widget::Number { .. }, _) => reference,
        (Widget::Sides4 | Widget::Corners4, Value::Integer(_) | Value::Float(_) | Value::Array(_)) => true,
        (Widget::Sides4 | Widget::Corners4, _) => reference,
        (Widget::Points2, Value::Array(a)) => a.len() == 2,
        (Widget::Bool, v) => v.is_bool(),
        (Widget::Color | Widget::Text | Widget::Binding | Widget::Condition | Widget::Font | Widget::Picture, v) => {
            v.is_str()
        }
        (Widget::Choice(_), v) => v.is_str(),
        (Widget::Shorthand(short, long), v) => fits(short, v) || fits(long, v),
        (Widget::Table(_), v) => v.is_table(),
        _ => true,
    }
}

/// What in the change `t` a layer makes to an element (whose keys `rows` describe) the element
/// can't use: names its palette hasn't got and values of the wrong kind, each with its key
/// after `at`.
fn scan_patch(file: &ThemeFile, rows: &[Row], t: &toml::Table, at: &str, out: &mut Vec<(String, String)>) {
    for (k, v) in t {
        let Some(row) = rows.iter().find(|r| r.path == k) else { continue };
        let key = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
        if let (Some(sub), Some(inner)) = (row.widget.table(), v.as_table()) {
            scan_patch(file, sub, inner, &key, out);
            continue;
        }
        let names = |v: &toml::Value| -> Vec<String> {
            match v {
                toml::Value::String(s) => s.strip_prefix('@').map(str::to_string).into_iter().collect(),
                toml::Value::Array(a) => {
                    a.iter().filter_map(|x| x.as_str()?.strip_prefix('@').map(str::to_string)).collect()
                }
                _ => vec![],
            }
        };
        if let Some(wants) = wants_of(&row.widget) {
            for name in names(v) {
                if let Some(line) = named(file, &name, wants) {
                    out.push((key.clone(), line));
                }
            }
        }
        if !fits(&row.widget, v) {
            out.push((key, format!("can't be read: {v} isn't a value it takes")));
        }
    }
}

/// The lines for what the layers' changes can't use: `[variants.Big.games] t.style.color
/// names “@missing” …`, at the element they change.
fn patch_lines(file: &ThemeFile, listed: &mut Listed) {
    for (set_name, sets) in [("variants", &file.variants), ("aspects", &file.aspects), ("overrides", &file.overrides)] {
        for (k, o) in sets {
            for (kind, view_key) in VIEW_NAMES.iter().map(|(v, _)| (*v, view_key(*v))) {
                let Some(view) = file.view(kind) else { continue };
                for (id, patch) in super::ops::tables(o, kind) {
                    let Some(i) = view.elements.iter().position(|e| e.common().id == *id) else { continue };
                    let rows = super::fields::rows_for_kind(view.elements[i].kind());
                    let rows: Vec<Row> = rows.into_iter().copied().collect();
                    let mut found = vec![];
                    scan_patch(file, &rows, patch, "", &mut found);
                    for (key, line) in found {
                        listed.add(Level::Problem, || Finding {
                            level: Level::Problem,
                            text: format!("[{set_name}.{k}.{view_key}] {id}.{key} {line}."),
                            at: Some((kind, ElPath::top(i))),
                            key: Some(key.clone()),
                        });
                    }
                }
            }
        }
    }
}

/// A view as the file names its table.
fn view_key(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::Collections => "collections",
        ViewKind::Games => "games",
        ViewKind::Details => "details",
        ViewKind::Home => "home",
    }
}

/// The lines for a colour scheme that sets an entry to a value the palette can't take: the
/// scheme isn't used at all then. Each entry is tried alone on the palette.
fn scheme_lines(file: &ThemeFile, listed: &mut Listed) {
    let Ok(toml::Value::Table(palette)) = toml::Value::try_from(&file.palette) else { return };
    for (k, scheme) in &file.color_schemes {
        for (slot, v) in &scheme.palette {
            let mut one = palette.clone();
            one.insert(slot.clone(), v.clone());
            let then = match toml::Value::Table(one).try_into::<Palette>() {
                Err(_) => "the scheme isn't used",
                Ok(p) if !p.unread.is_empty() => "the theme's own is used for it",
                Ok(_) => continue,
            };
            listed.add(Level::Warning, || Finding {
                level: Level::Warning,
                text: format!("The colour scheme “{k}” sets “{slot}” to {v}, which the palette can't take: {then}."),
                at: None,
                key: Some(format!("color_schemes.{k}.palette")),
            });
        }
    }
}

/// The lines for a box size that names a palette number the theme hasn't got.
fn box_size_lines(file: &ThemeFile, listed: &mut Listed) {
    file.each_element(&mut |place, e| {
        let Ok(t) = e.to_table() else { return };
        for key in ["width", "height", "row_sizes", "column_sizes"] {
            let mut names = vec![];
            words_in(t.get(key), &mut names);
            for name in names {
                // Laid out as if the size weren't set: a width of 0 would hide the element.
                if let Some(line) = named_then(file, &name, Wants::Number, "it is sized as if it weren't set") {
                    listed.add(Level::Warning, || Finding {
                        level: Level::Warning,
                        text: format!("{place}.{key} {line}."),
                        at: note_place(file, &format!("{place}.{key}")).0,
                        key: Some(key.to_string()),
                    });
                }
            }
        }
    });
}

/// The palette names (`@gap`) anywhere in `v`.
fn words_in(v: Option<&toml::Value>, out: &mut Vec<String>) {
    match v {
        Some(toml::Value::String(s)) => out.extend(s.strip_prefix('@').map(str::to_string)),
        Some(toml::Value::Array(a)) => a.iter().for_each(|x| words_in(Some(x), out)),
        Some(toml::Value::Table(t)) => t.values().for_each(|x| words_in(Some(x), out)),
        _ => {}
    }
}

/// A note's line, with the element and key its key points to.
fn placed(file: &ThemeFile, note: &Note) -> Finding {
    let (at, key) = note_place(file, &note.key);
    Finding { at, key, ..note_finding(note) }
}

/// The keys of the theme's own sections, in the file as read (`raw`), that no setting of the
/// format has: kept and saved as they are, and named here. Elements, patches, palette and font
/// names of the theme's own and the theme's own lists of things (sounds, console pictures, colour
/// schemes, controls) are left to their own checks.
fn unknown_section_keys(raw: &toml::Table, out: &mut Vec<String>) {
    let rows = super::fields::rows_for_file();
    for (section, v) in raw.iter().filter(|(k, _)| !matches!(k.as_str(), "palette" | "fonts")) {
        let Some(row) = rows.iter().find(|r| r.path == section) else {
            out.push(section.clone());
            continue;
        };
        if let (Some(t), Some(sub)) = (v.as_table(), row.widget.table()) {
            unknown_in(sub, t, section, out);
        }
    }
}

fn unknown_in(rows: &[super::fields::Row], t: &toml::Table, at: &str, out: &mut Vec<String>) {
    use super::fields::Widget;
    for (k, v) in t {
        let path = format!("{at}.{k}");
        let Some(row) = rows.iter().find(|r| r.path == k) else {
            out.push(path);
            continue;
        };
        match (row.widget, v.as_table()) {
            (Widget::Map(_), Some(parts)) if path == "desktop.views" => {
                let known = |k: &str| DeskPart::ALL.iter().any(|p| p.key() == k);
                out.extend(parts.keys().filter(|k| !known(k)).map(|k| format!("{path}.{k}")));
            }
            (Widget::Map(_) | Widget::Children, _) => {}
            (w, Some(inner)) => {
                if let Some(sub) = w.table() {
                    unknown_in(sub, inner, &path, out);
                }
            }
            _ => {}
        }
    }
}

/// What a key that names no entry it can take draws.
fn unfilled(wants: Wants) -> &'static str {
    match wants {
        Wants::Colour => "nothing is drawn in that colour",
        Wants::Number => "0 is used for it",
    }
}

/// The Check page of an open theme: `check`, what opening it changed, and what its last fill
/// found (the names its palette can't answer as it is now, so a name fixed or mistyped since
/// it was opened is listed as it stands).
pub fn check_doc(doc: &super::doc::Doc) -> Vec<Finding> {
    check_with(&doc.file, Some(doc.folder()), Some(&doc.raw), doc.opened.iter().chain(&doc.filled))
}

/// What is wrong with the conditions of an element whose common settings are `c`: for each
/// problem, the key it is at and what to say about it. On the Check page it follows `who`, the
/// element and its screen; with no `who` it is said under the setting itself.
pub(super) fn condition_lines(c: &Common, who: Option<&str>) -> Vec<(&'static str, String)> {
    use crate::theme::render::expr::{ConditionCheck, condition_problems};
    let in_ = if who.is_some() { "in" } else { "In" };
    let mut out = vec![];
    for (key, cond, never) in [("visible_if", &c.visible_if, "shows"), ("hidden_if", &c.hidden_if, "hides")] {
        for check in cond.as_deref().map(condition_problems).unwrap_or_default() {
            let said = match check {
                ConditionCheck::Unreadable(why) => {
                    out.push((
                        key,
                        match who {
                            Some(who) => {
                                format!("{who} has a condition Lodestar can't read, so it never {never}: {why}.")
                            }
                            None => format!("Lodestar can't read this condition, so it never {never}: {why}."),
                        },
                    ));
                    continue;
                }
                ConditionCheck::TextBang { term, fix, marks } => format!(
                    "{in_} “{term}”, {} read as text, not as “not”. {}, write “{fix}”.",
                    if marks > 1 { "the “!” marks are" } else { "the “!” is" },
                    if marks % 2 == 0 { "As the “!” marks cancel out" } else { "To turn the test around" }
                ),
                ConditionCheck::BangList { term, word, fix, marks } => format!(
                    "{in_} “{term}”, “{word}” is read as plain text because of {} in front, so the test never holds. {}, write “{fix}”.",
                    if marks > 1 { "the “!” marks" } else { "the “!”" },
                    if marks % 2 == 0 { "As the “!” marks cancel out" } else { "To turn it around" }
                ),
                ConditionCheck::NeverHolds { term, fix, marks } => format!(
                    "{in_} “{term}”, {} read as “not”, and what follows it as plain text, so the test never holds. {}, write “{fix}”.",
                    if marks > 1 { "only the first “!” is" } else { "the “!” is" },
                    if marks % 2 == 0 { "As the “!” marks cancel out" } else { "To turn it around" }
                ),
            };
            let line = match who {
                Some(who) => format!("{who}: {said}"),
                None => said,
            };
            out.push((key, line));
        }
    }
    out
}

/// The lines of the page that come from notes and from the values and conditions of elements
/// (each with its key, which Show goes to): the first `limits::NOTES` of the most severe level
/// first, then one line counting the rest, as a list of notes keeps them. A problem found past
/// the cap takes the place of a less severe line, so a thousand warnings never hide it.
#[derive(Default)]
struct Listed {
    /// By level, `Level::Problem` first.
    lines: [Vec<Finding>; 3],
    more: usize,
}

impl Listed {
    fn add(&mut self, level: Level, line: impl FnOnce() -> Finding) {
        if self.lines.iter().map(Vec::len).sum::<usize>() >= crate::theme::model::limits::NOTES {
            self.more += 1;
            let lower = &mut self.lines[level as usize + 1..];
            let Some(last) = lower.iter_mut().rev().find(|l| !l.is_empty()) else { return };
            last.pop();
        }
        self.lines[level as usize].push(line());
    }

    fn note(&mut self, file: &ThemeFile, note: &Note) {
        match note.kind {
            NoteKind::More { count } => self.more += count,
            _ => self.add(note_level(&note.kind), || placed(file, note)),
        }
    }

    /// Its lines, most severe first, and the line counting the rest when there are more.
    fn into_lines(self) -> (Vec<Finding>, Option<Finding>) {
        let more = (self.more > 0)
            .then(|| note_finding(&Note { key: String::new(), kind: NoteKind::More { count: self.more } }));
        (self.lines.into_iter().flatten().collect(), more)
    }
}

/// `check_with` for a theme alone, with no notes from opening or filling it: what the tests
/// ask of the model.
#[cfg(test)]
pub fn check(file: &ThemeFile, folder: Option<&ThemeFolder>) -> Vec<Finding> {
    check_with(file, folder, None, std::iter::empty())
}

/// Check the whole theme, and list `notes` (what opening and filling it found) with the
/// model's own. `folder`: its folder's index (None: files aren't checked); `raw`: the file as
/// read (None: its keys aren't checked).
fn check_with<'a>(
    file: &ThemeFile,
    folder: Option<&ThemeFolder>,
    raw: Option<&toml::Table>,
    notes: impl Iterator<Item = &'a Note>,
) -> Vec<Finding> {
    let mut listed = Listed::default();
    let mut out = vec![];
    let mut add =
        |level, text: String, at: Option<(ViewKind, ElPath)>| out.push(Finding { level, text, at, key: None });
    if file.theme.name.trim().is_empty() {
        add(Level::Problem, "The theme needs a name (Theme → Name).".into(), None);
    }
    let font_names: Vec<String> =
        ["regular", "bold", "title"].iter().map(|s| s.to_string()).chain(file.fonts.extra.keys().cloned()).collect();
    if let Some(d) = folder {
        if d.truncated() {
            add(
                Level::Note,
                format!(
                    "The theme folder holds more than {} files; Lodestar uses the first {0}, in name order.",
                    crate::theme::paths::MAX_FILES
                ),
                None,
            );
        }
        for (k, v) in [("regular", &file.fonts.regular), ("bold", &file.fonts.bold), ("title", &file.fonts.title)] {
            if let Some(p) = v
                && let Some(why) = file_problem(d, p)
            {
                add(Level::Warning, format!("The {k} font file “{p}” {why}."), None);
            }
        }
        for (k, p) in &file.fonts.extra {
            if let Some(why) = file_problem(d, p) {
                add(Level::Warning, format!("The font “{k}” points to “{p}”, which {why}."), None);
            }
        }
        for (k, p) in &file.sounds {
            if let Some(why) = file_problem(d, p) {
                add(Level::Warning, format!("The sound for “{k}” (“{p}”) {why}."), None);
            }
        }
        for (k, a) in &file.collection_art {
            for (slot, label) in super::files::ART_SLOTS {
                if let Some(p) = a.get(slot)
                    && let Some(why) = file_problem(d, p)
                {
                    add(Level::Warning, format!("The {} picture for “{k}” (“{p}”) {why}.", label.to_lowercase()), None);
                }
            }
        }
        for p in &file.music {
            if let Some(why) = file_problem(d, p) {
                add(Level::Warning, format!("The music “{p}” {why}."), None);
            }
        }
    }
    for (kind, vname) in VIEW_NAMES {
        let Some(view) = file.view(kind) else { continue };
        let needs_list = matches!(kind, ViewKind::Collections | ViewKind::Games);
        if needs_list && !view.elements.iter().any(|e| e.is_focusable() && e.common().visible) {
            let what = if kind == ViewKind::Games { "games" } else { "collections" };
            add(
                Level::Problem,
                format!(
                    "The {vname} screen has no list to pick {what} from. Add a carousel, wheel, grid or list (Add → Lists)."
                ),
                None,
            );
        }
        if view.elements.iter().filter(|e| e.is_focusable() && e.common().visible).count() > 1 {
            add(
                Level::Note,
                format!(
                    "The {vname} screen has more than one list; the controller moves through the first one in the elements list."
                ),
                None,
            );
        }
        for (i, top) in view.elements.iter().enumerate() {
            let mut stack: Vec<(ElPath, &Element)> = vec![(ElPath::top(i), top)];
            while let Some((p, e)) = stack.pop() {
                let c = e.common();
                let at = Some((kind, p.clone()));
                if misplaced_backdrop(e) {
                    add(
                        Level::Warning,
                        format!(
                            "{} ({vname}) uses the game's background ({{game.backdrop}}) where it shows nothing: it works only as a picture's whole value",
                            label(e)
                        ),
                        at.clone(),
                    );
                }
                for t in texts(e) {
                    for k in bindings::unknown_in(t) {
                        add(
                            Level::Warning,
                            format!("{} ({vname}) uses {{{k}}}, which Lodestar doesn't know — a typo?", label(e)),
                            at.clone(),
                        );
                    }
                }
                for (key, text) in condition_lines(c, Some(&format!("{} ({vname})", label(e)))) {
                    listed.add(Level::Warning, || Finding {
                        level: Level::Warning,
                        text,
                        at: at.clone(),
                        key: Some(key.to_string()),
                    });
                }
                if let Some(d) = folder {
                    for f in files(e) {
                        if let Some(why) = file_problem(d, f) {
                            add(
                                Level::Warning,
                                format!("{} ({vname}) shows “{f}”, which {why}.", label(e)),
                                at.clone(),
                            );
                        }
                    }
                }
                if let Some(s) = text_style(e)
                    && let Some(f) = s.font.as_deref()
                    && !f.contains('/')
                    && !f.contains('.')
                    && !f.contains(':')
                    && !font_names.iter().any(|n| n == f)
                {
                    add(
                        Level::Warning,
                        format!("{} ({vname}) uses the font “{f}”, which the theme doesn't have.", label(e)),
                        at.clone(),
                    );
                }
                if p.sub.is_empty() && c.visible && c.size[0] > 0.0 && c.size[1] > 0.0 {
                    let (x0, y0) = (c.pos[0] - c.origin[0] * c.size[0], c.pos[1] - c.origin[1] * c.size[1]);
                    if x0 >= 1.0 || y0 >= 1.0 || x0 + c.size[0] <= 0.0 || y0 + c.size[1] <= 0.0 {
                        add(Level::Warning, format!("{} ({vname}) is outside the screen.", label(e)), at.clone());
                    }
                }
                if c.visible && c.opacity.get() <= 0.0 {
                    add(Level::Note, format!("{} ({vname}) is fully transparent.", label(e)), at.clone());
                }
                if !c.extra.is_empty() {
                    let keys: Vec<&str> = c.extra.keys().map(String::as_str).collect();
                    add(
                        Level::Note,
                        format!(
                            "{} ({vname}) has settings Lodestar doesn't use: {} (kept in the file).",
                            label(e),
                            keys.join(", ")
                        ),
                        at.clone(),
                    );
                }
                if let Element::Unknown { reason, .. } = e {
                    add(
                        Level::Warning,
                        format!(
                            "{} ({vname}) can't be read ({reason}): it isn't drawn, and is kept in the file.",
                            label(e)
                        ),
                        at.clone(),
                    );
                }
                for (k, u) in e.unread_values() {
                    listed.add(Level::Warning, || Finding {
                        level: Level::Warning,
                        text: format!(
                            "{} ({vname}): “{k}” can't be read ({}); it is kept in the file as it is.",
                            label(e),
                            plain_reason(&u.reason)
                        ),
                        at: at.clone(),
                        key: Some(k.to_string()),
                    });
                }
                for (j, ch) in e.children().iter().enumerate() {
                    stack.push((p.child(super::ops::Nest::Children, j), ch));
                }
                for (j, ch) in c.item_elements.iter().enumerate() {
                    stack.push((p.child(super::ops::Nest::Items, j), ch));
                }
            }
        }
        for id in ident::duplicate_ids(&view.elements) {
            add(
                Level::Problem,
                format!("Two elements on the {vname} screen have the id “{id}”: give one of them another."),
                None,
            );
        }
    }
    // The desktop's parts have no screen here to select an element on: a line names its place.
    // (An element of a kind Lodestar doesn't know makes its whole part one that can't be used.)
    file.each_desktop_element(&mut |place, e| {
        for (k, u) in e.unread_values() {
            listed.add(Level::Warning, || Finding {
                level: Level::Warning,
                text: format!(
                    "{place}: “{k}” can't be read ({}); it is kept in the file as it is.",
                    plain_reason(&u.reason)
                ),
                at: None,
                key: note_place(file, place).1,
            });
        }
        let extra = &e.common().extra;
        if !extra.is_empty() {
            let keys: Vec<&str> = extra.keys().map(String::as_str).collect();
            add(
                Level::Note,
                format!("{place} has settings Lodestar doesn't use: {} (kept in the file).", keys.join(", ")),
                None,
            );
        }
    });
    for (place, unread) in file.unread_sections() {
        for (k, u) in unread.iter() {
            let key = note_place(file, &format!("{place} {k}")).1.filter(|_| !place.is_empty());
            let place = if place.is_empty() { "The theme file" } else { place.as_str() };
            listed.add(Level::Warning, || Finding {
                level: Level::Warning,
                text: format!(
                    "{place}: “{k}” can't be read ({}); it is kept in the file as it is.",
                    plain_reason(&u.reason)
                ),
                at: None,
                key,
            });
        }
    }
    if let Some(raw) = raw {
        let mut unknown = vec![];
        unknown_section_keys(raw, &mut unknown);
        for key in unknown {
            let text = match key.rsplit_once('.') {
                Some((section, k)) => {
                    format!("[{section}] {k}: Lodestar has no such setting; it is kept in the file as it is.")
                }
                None => format!("[{key}]: Lodestar has no such section; it is kept in the file as it is."),
            };
            listed.add(Level::Note, || Finding { level: Level::Note, text, at: None, key: Some(key) });
        }
    }
    patch_lines(file, &mut listed);
    scheme_lines(file, &mut listed);
    box_size_lines(file, &mut listed);
    // Unread values are listed above, by section and element.
    for note in &file.read_notes() {
        listed.note(file, note);
    }
    for note in notes {
        listed.note(file, note);
    }
    for (set_name, sets) in
        [("variant", &file.variants), ("screen shape", &file.aspects), ("console look", &file.overrides)]
    {
        for (k, o) in sets {
            for (kind, _) in VIEW_NAMES {
                let tables = super::ops::tables(o, kind);
                let Some(view) = file.view(kind) else { continue };
                for id in tables.keys() {
                    if !view.elements.iter().any(|e| e.common().id == *id) {
                        add(
                            Level::Warning,
                            format!(
                                "The {set_name} “{k}” changes “{id}” on the {} screen, but no element there has that id.",
                                view_name(kind)
                            ),
                            None,
                        );
                    }
                }
            }
        }
    }
    // The loader leaves patches by a name several elements share where they are when placing
    // them would copy too much (upgrade.rs); the lines above name each one.
    let mut copies = 0usize;
    for (kind, _) in VIEW_NAMES {
        let Some(view) = file.view(kind) else { continue };
        let ids = ident::scope_ids(&view.elements);
        let mut named = std::collections::HashMap::new();
        for c in view.elements.iter().map(Element::common).filter(|c| !c.id.is_empty()) {
            *named.entry(c.name.as_str()).or_insert(0) += 1;
        }
        for o in file.variants.values().chain(file.aspects.values()).chain(file.overrides.values()) {
            for (k, patch) in super::ops::tables(o, kind) {
                if let Some(&n) = named.get(k.as_str())
                    && n > 1
                    && !ids.contains(k)
                {
                    copies = copies.saturating_add(name_patch_copies(n, k, &toml::Value::Table(patch.clone())));
                }
            }
        }
    }
    if copies > NAME_PATCH_BUDGET {
        let size = |b: usize| crate::theme::playnite::report::size_text(b as u64);
        add(
            Level::Warning,
            format!(
                "Some changes go by a name several elements share, not by an id, so they change nothing. \
                 Lodestar moves such changes onto ids only in a theme made for an older version, and only up to \
                 {}; here that would copy {}. Give each change the id of the element it is for.",
                size(NAME_PATCH_BUDGET),
                size(copies)
            ),
            None,
        );
    }
    for k in file.aspects.keys() {
        if aspect_ratio(k).is_none() {
            add(Level::Warning, format!("The screen shape “{k}” isn't a shape like 16:10 or 4:3."), None);
        }
    }
    for (k, s) in &file.color_schemes {
        for slot in s.palette.keys() {
            if slot != "dark" && palette_slot(&file.palette, slot).is_none() {
                add(
                    Level::Warning,
                    format!("The colour scheme “{k}” sets “{slot}”, which isn't a palette colour."),
                    None,
                );
            }
        }
    }
    let (lines, more) = listed.into_lines();
    out.extend(lines);
    out.sort_by_key(|f| f.level);
    // The count of the lines left out goes last, after every level it counts.
    out.extend(more);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::model::limits::NOTES;

    fn add(listed: &mut Listed, level: Level, text: String) {
        listed.add(level, || Finding { level, text, at: None, key: None });
    }

    const PLACES: &str = r##"
[[games.elements]]
type = "stack"
id = "info"

[[games.elements.children]]
type = "text"
id = "year"
text = "{game.year}"

[[games.elements.children]]
type = "text"
text = "{game.name}"

[[games.elements.item_elements]]
type = "text"
text = "{item.name}"

[[games.elements]]
type = "carousel"
id = "shelf"
"##;

    fn file(text: &str) -> ThemeFile {
        ThemeFile::load(text).expect("a theme").0
    }

    #[test]
    fn a_note_key_is_read_in_either_spelling_to_its_element_and_key() {
        let f = file(PLACES);
        let place = |key: &str| note_place(&f, key);
        let at = |p: ElPath| Some((ViewKind::Games, p));
        let key = |k: &str| Some(k.to_string());
        let info = ElPath::top(0);
        let year = info.child(super::super::ops::Nest::Children, 0);
        assert_eq!(place("[games] shelf.visible_items"), (at(ElPath::top(1)), key("visible_items")));
        assert_eq!(place("[games] info/year.style.color"), (at(year.clone()), key("style.color")));
        assert_eq!(place("[games] #0/#0.text"), (None, key("text")), "#0 is a part's place and an item's both");
        assert_eq!(place("[games] info/#1.text"), (at(info.child(super::super::ops::Nest::Children, 1)), key("text")));
        assert_eq!(place("[variants.Big.games] shelf.item_size"), (at(ElPath::top(1)), key("item_size")));
        assert_eq!(place("games.elements[0].children[0].text"), (at(year), key("text")));
        assert_eq!(place("games.elements[1]"), (at(ElPath::top(1)), None));
        assert_eq!(place("[desktop] window_radius"), (None, key("desktop.window_radius")));
        assert_eq!(place("[desktop.controls.play] padding"), (None, key("desktop.controls.play.padding")));
        assert_eq!(place("[desktop.views.tile]"), (None, key("desktop.views.tile")));
        assert_eq!(place("[desktop.views.topbar] t.style.color"), (None, key("desktop.views.topbar")));
        assert_eq!(place("[palette] zz-y"), (None, key("palette.zz-y")));
        assert_eq!(place("[games] background"), (None, key("games.background")));
        assert_eq!(place("theme.name"), (None, key("theme.name")));
        assert_eq!(place("color_schemes.nan.palette.big"), (None, key("color_schemes.nan.palette.big")));
        assert_eq!(place(""), (None, None), "the count of notes not listed is about the whole theme");
    }

    #[test]
    fn the_check_page_says_which_element_and_key_each_note_is_about() {
        let text = format!(
            "{PLACES}visible_items = 999\nselected_border = \"@nope\"\nopacity = \"half\"\n\n\
             [desktop]\nbogus = 1\nrows = {{ zz = 1 }}\n\n[desktop.frame.sidebar]\nfill = \"#000000\"\n\n\
             [desktop.views.hologram]\n\n[theme]\nname = \"t\"\nbogus = 2\n"
        );
        let doc = super::super::doc::Doc::new("t".into(), "/nonexistent/check".into(), &text).expect("a theme");
        let found = check_doc(&doc);
        let about = |key: &str| found.iter().find(|f| f.key.as_deref() == Some(key));
        let shelf = Some((ViewKind::Games, ElPath::top(1)));
        for key in ["visible_items", "selected_border", "opacity"] {
            assert_eq!(about(key).map(|f| f.at.clone()), Some(shelf.clone()), "{key}: {found:#?}");
        }
        for key in
            ["desktop.bogus", "desktop.rows.zz", "desktop.frame.sidebar", "desktop.views.hologram", "theme.bogus"]
        {
            assert!(about(key).is_some_and(|f| f.at.is_none()), "{key}: {found:#?}");
        }
    }

    #[test]
    fn no_built_in_has_a_section_key_lodestar_does_not_know() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
        for f in std::fs::read_dir(dir).expect("the built-ins").flatten() {
            let text = std::fs::read_to_string(f.path()).expect("a theme");
            let raw = crate::theme::load::read_table(&text).expect("a table");
            let mut unknown = vec![];
            unknown_section_keys(&raw, &mut unknown);
            assert_eq!(unknown, Vec::<String>::new(), "{:?}", f.path());
        }
    }

    #[test]
    fn the_games_background_is_a_value_lodestar_knows() {
        let text = "[[games.elements]]\ntype = \"image\"\npath = [\"{game.backdrop}\", \"{art.cover}\"]\n";
        let found = check(&file(text), None);
        assert!(!found.iter().any(|f| f.text.contains("backdrop")), "{found:#?}");
        for wrong in [
            "type = \"image\"\npath = \"x{game.backdrop}\"",
            "type = \"image\"\npath = \"video:{game.backdrop}\"",
            "type = \"text\"\ntext = \"{game.backdrop}\"",
            "type = \"grid\"\nitem_image = \"{game.backdrop}\"",
            "type = \"image\"\npath = \"{art.cover}\"\nvisible_if = \"{game.backdrop}\"",
        ] {
            let found = check(&file(&format!("[[games.elements]]\n{wrong}\n")), None);
            assert!(found.iter().any(|f| f.text.contains("where it shows nothing")), "{wrong}: {found:#?}");
        }
    }

    #[test]
    fn every_video_of_a_picture_missing_from_the_folder_is_named() {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::write(dir.path().join("hero.png"), b"x").expect("a file");
        let folder = ThemeFolder::open(dir.path().to_path_buf());
        let text = "[[games.elements]]\ntype = \"image\"\n\
                    path = [\"video:{art.video}\", \"video:videos/intro.mp4\", \"video:videos/b.mp4\", \"hero.png\"]\n";
        let found: Vec<String> = check(&file(text), Some(&*folder)).into_iter().map(|f| f.text).collect();
        for name in ["videos/intro.mp4", "videos/b.mp4"] {
            assert!(found.iter().any(|t| t.contains(name)), "{name}: {found:#?}");
        }
        assert!(!found.iter().any(|t| t.contains("hero.png") || t.contains("art.video")), "{found:#?}");
    }

    #[test]
    fn a_part_inside_a_box_or_a_scroll_box_is_checked_and_shown_where_it_is() {
        let dir = tempfile::tempdir().expect("a folder");
        let folder = ThemeFolder::open(dir.path().to_path_buf());
        for kind in ["box", "scroll"] {
            // A controller screen can't hold a box yet (loading one there sets it aside), but the
            // model can, and the desktop window's parts do.
            let mut f = file("[[games.elements]]\ntype = \"carousel\"\n");
            let part = format!("type = \"{kind}\"\nchildren = [{{ type = \"image\", path = \"missing.png\" }}]");
            f.games.elements.push(Element::from_table(toml::from_str(&part).expect("a table")));
            assert_eq!(f.games.elements[1].kind(), kind);
            let found = check(&f, Some(&*folder));
            let child = ElPath::top(1).child(super::super::ops::Nest::Children, 0);
            let missing = found.iter().find(|f| f.text.contains("missing.png")).unwrap_or_else(|| panic!("{found:#?}"));
            assert_eq!(missing.at, Some((ViewKind::Games, child)), "{kind}");
        }
    }

    #[test]
    fn a_change_for_a_layer_that_names_what_the_palette_hasnt_got_or_holds_the_wrong_kind_is_named() {
        let text = "[palette]\nglass = \"#ffffff80\"\n\n[[games.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\n\n\
                    [variants.v.games.t]\nstyle = { color = \"@missing\", font_size = \"big\" }\nopacity = \"@glass\"\n\n\
                    [aspects.\"4:3\".games.t]\nstyle = { color = \"@glass\" }\n";
        let found = check(&file(text), None);
        let lines: Vec<&str> = found.iter().filter(|f| f.text.starts_with('[')).map(|f| f.text.as_str()).collect();
        let at = Some((ViewKind::Games, ElPath::top(0)));
        for (start, key) in [
            ("[variants.v.games] t.style.color names “@missing”", "style.color"),
            ("[variants.v.games] t.style.font_size can't be read", "style.font_size"),
            ("[variants.v.games] t.opacity names “@glass”, a colour in the theme's [palette]", "opacity"),
        ] {
            let f = found.iter().find(|f| f.text.starts_with(start)).unwrap_or_else(|| panic!("{start}: {lines:#?}"));
            assert_eq!((f.at.clone(), f.key.as_deref()), (at.clone(), Some(key)));
        }
        assert_eq!(lines.len(), 3, "the shape's change uses a colour the palette has: {lines:#?}");
        assert_eq!(
            check(&file("[[games.elements]]\ntype = \"text\"\n"), None)
                .iter()
                .filter(|f| f.text.starts_with('['))
                .count(),
            0
        );
    }

    #[test]
    fn a_colour_scheme_with_a_value_the_palette_cant_take_is_named() {
        let text = "[color_schemes.x]\npalette = { accent = \"zz\" }\n\n[color_schemes.y]\npalette = { accent = \"#ff0000\" }\n";
        let found = check(&file(text), None);
        let schemes: Vec<&str> =
            found.iter().filter(|f| f.text.contains("colour scheme")).map(|f| f.text.as_str()).collect();
        assert_eq!(schemes.len(), 1, "{schemes:#?}");
        assert!(schemes[0].contains("“x”") && schemes[0].contains("accent"));
    }

    #[test]
    fn a_box_size_that_names_a_palette_number_the_theme_hasnt_got_is_named() {
        let text = "[palette]\ngap = 12\n\n[[desktop.views.panel.elements]]\ntype = \"box\"\nid = \"b\"\nwidth = \"@gap\"\nheight = \"@nope\"\n";
        let found = check(&file(text), None);
        let sizes: Vec<&Finding> = found.iter().filter(|f| f.text.contains("names “@")).collect();
        assert_eq!(sizes.len(), 1, "{found:#?}");
        assert!(sizes[0].text.starts_with("[desktop.views.panel] b.height names “@nope”"), "{}", sizes[0].text);
        assert!(sizes[0].text.ends_with(": it is sized as if it weren't set."), "{}", sizes[0].text);
    }

    #[test]
    fn the_notes_name_a_value_of_a_desktop_parts_text_that_couldnt_be_read() {
        let text =
            "[[desktop.views.topbar.elements]]\ntype = \"text\"\nid = \"t\"\ntext = \"x\"\nstyle = { color = 9 }\n";
        let (_, notes) = ThemeFile::load(text).expect("a theme");
        assert!(notes.iter().any(|n| n.key == "[desktop.views.topbar] t.style.color"), "{notes:#?}");
    }

    #[test]
    fn a_line_past_the_cap_takes_the_place_of_the_least_severe_line_never_one_of_its_own_level() {
        let mut listed = Listed::default();
        for i in 0..NOTES - 1 {
            add(&mut listed, Level::Warning, format!("w{i}"));
        }
        add(&mut listed, Level::Note, "n".into());
        // The list is full: a problem takes the place of a line of the least severe level.
        add(&mut listed, Level::Problem, "p0".into());
        let [problems, warnings, notes] = listed.lines.each_ref().map(Vec::len);
        assert_eq!((problems, warnings, notes), (1, NOTES - 1, 0));
        for i in 1..=NOTES {
            add(&mut listed, Level::Problem, format!("p{i}"));
        }
        let (lines, more) = listed.into_lines();
        let texts: Vec<&str> = lines.iter().map(|f| f.text.as_str()).collect();
        // Once every line is a problem, a later one is only counted: the first ones stay.
        assert_eq!(texts, (0..NOTES).map(|i| format!("p{i}")).collect::<Vec<_>>());
        assert!(more.is_some_and(|f| f.text.starts_with("…and 1001 more notes")));
    }
}

#[cfg(test)]
mod condition_tests {
    use super::{Level, check};
    use crate::theme::ThemeFile;

    /// The Check page's lines about conditions for a games-view text with `key = cond`.
    fn lines(key: &str, cond: &str) -> Vec<(Level, String)> {
        let src = format!(
            "[[games.elements]]\ntype = \"grid\"\nname = \"list\"\n\
             [[games.elements]]\ntype = \"text\"\nname = \"Title\"\ntext = \"x\"\n{key} = {}\n",
            toml::Value::String(cond.into())
        );
        let file = ThemeFile::parse(&src).unwrap();
        check(&file, None)
            .into_iter()
            .filter(|f| f.text.contains("condition") || f.text.contains("“!”"))
            .map(|f| {
                assert!(f.at.is_some(), "Show goes to the element: {f:?}");
                assert_eq!(f.key.as_deref(), Some(key), "and to the condition in it");
                (f.level, f.text)
            })
            .collect()
    }

    #[test]
    fn a_condition_lodestar_cant_read_is_a_warning() {
        let deep = format!("{}{{game.name}}{}", "(".repeat(33), ")".repeat(33));
        for (cond, why) in [
            (deep.as_str(), "brackets nest more than 32 deep"),
            ("({game.favorite} && {art.logo}", "a bracket isn't closed"),
            ("({game.favorite}) {art.logo}", "something other than && or || follows a closing bracket"),
        ] {
            assert_eq!(
                lines("visible_if", cond),
                [(
                    Level::Warning,
                    format!("“Title” (Games) has a condition Lodestar can't read, so it never shows: {why}.")
                )]
            );
            assert_eq!(
                lines("hidden_if", cond),
                [(
                    Level::Warning,
                    format!("“Title” (Games) has a condition Lodestar can't read, so it never hides: {why}.")
                )]
            );
        }
    }

    #[test]
    fn a_not_read_as_text_is_a_warning_with_the_fix() {
        let line = |term: &str, fix: &str| {
            vec![(
                Level::Warning,
                format!(
                    "“Title” (Games): in “{term}”, the “!” is read as text, not as “not”. To turn the test around, write “{fix}”."
                ),
            )]
        };
        assert_eq!(
            lines("visible_if", "!{game.name} == Portal"),
            line("!{game.name} == Portal", "{game.name} != Portal")
        );
        assert_eq!(
            lines("hidden_if", "!{game.name} != Portal"),
            line("!{game.name} != Portal", "{game.name} == Portal")
        );
        assert_eq!(
            lines("visible_if", "{art.logo} && !{game.playcount} > 3"),
            line("!{game.playcount} > 3", "!({game.playcount} > 3)")
        );
        // Each such term has its own line.
        assert_eq!(
            lines("visible_if", "!{game.name} == Portal || !{game.year} == 2011"),
            [
                line("!{game.name} == Portal", "{game.name} != Portal"),
                line("!{game.year} == 2011", "{game.year} != 2011")
            ]
            .concat()
        );
        // An operator after `contains` still makes a comparison.
        assert_eq!(
            lines("visible_if", "!{game.genres} contains RPG == x"),
            line("!{game.genres} contains RPG == x", "!({game.genres} contains RPG == x)")
        );
        // The comparison's own operator is swapped, not the same one inside a quoted side.
        assert_eq!(
            lines("visible_if", "!'a==b' == {game.name}"),
            line("!'a==b' == {game.name}", "'a==b' != {game.name}")
        );
        // A `!` or `=` that ends the left side stays apart from the new `==`.
        assert_eq!(
            lines("visible_if", "!{game.name}!!=Portal"),
            line("!{game.name}!!=Portal", "{game.name}! ==Portal")
        );
        // Each `!` turns the test around once: the fix holds no `!` read as text.
        assert_eq!(
            lines("visible_if", "!! !{game.name} == Portal"),
            vec![(
                Level::Warning,
                "“Title” (Games): in “!! !{game.name} == Portal”, the “!” marks are read as text, not as “not”. To turn the test around, write “{game.name} != Portal”.".to_string()
            )]
        );
        assert_eq!(
            lines("visible_if", "!!{game.name} == Portal"),
            vec![(
                Level::Warning,
                "“Title” (Games): in “!!{game.name} == Portal”, the “!” marks are read as text, not as “not”. As the “!” marks cancel out, write “{game.name} == Portal”.".to_string()
            )]
        );
        assert_eq!(
            lines("visible_if", "!!{game.genres} contains RPG"),
            vec![(
                Level::Warning,
                "“Title” (Games): in “!!{game.genres} contains RPG”, “contains” is read as plain text because of the “!” marks in front, so the test never holds. As the “!” marks cancel out, write “{game.genres} contains RPG”.".to_string()
            )]
        );
    }

    #[test]
    fn every_fix_reads_as_the_marks_mean() {
        use crate::theme::render::Binder;
        use crate::theme::render::expr::{ConditionCheck, condition_problems};
        let game = |name: &str, genre: &str, plays: u32| crate::model::Game {
            meta: crate::model::Metadata { genres: vec![genre.into()], ..Default::default() },
            play_count: plays,
            ..crate::model::Game::blank(name)
        };
        let games =
            [game("Portal", "RPG", 5), game("a==b", "Puzzle", 0), game("x != y", "", 3), game("=Portal", "", 0)];
        // Each condition with a `!` that doesn't do what it seems to, and what its `!` marks
        // mean when read as "not".
        for (cond, means) in [
            ("!{game.name} == Portal", "!({game.name} == Portal)"),
            ("!{game.name} != Portal", "!({game.name} != Portal)"),
            ("!'a==b' == {game.name}", "!('a==b' == {game.name})"),
            ("!\"x != y\" != {game.name}", "!(\"x != y\" != {game.name})"),
            ("!{game.name} == 'a==b'", "!({game.name} == 'a==b')"),
            ("!{game.playcount} > 3", "!({game.playcount} > 3)"),
            ("!{game.genres} contains RPG", "!({game.genres} contains RPG)"),
            ("!{game.name} in [Portal, 'a==b']", "!({game.name} in [Portal, 'a==b'])"),
            ("!{game.name}!!=Portal", "!({game.name}!!=Portal)"),
            ("!{game.name}=!=Portal", "!({game.name}=!=Portal)"),
            ("!!{game.name} == Portal", "!(!({game.name} == Portal))"),
            ("!! !{game.name} != Portal", "!(!(!({game.name} != Portal)))"),
            ("!!{game.playcount} > 3", "!(!({game.playcount} > 3))"),
            ("!!{game.genres} contains RPG", "!(!({game.genres} contains RPG))"),
            ("!!{game.genres}", "!(!({game.genres}))"),
            ("!! !{game.genres}", "!(!(!({game.genres})))"),
            ("!!'{game.genres}'", "!(!('{game.genres}'))"),
            ("!!({game.genres} contains RPG)", "!(!({game.genres} contains RPG))"),
            ("!! !({game.genres} contains RPG)", "!(!(!({game.genres} contains RPG)))"),
            ("!!({game.playcount} > 3)", "!(!({game.playcount} > 3))"),
            ("!!!({game.name} == Portal)", "!(!(!({game.name} == Portal)))"),
        ] {
            let fix = match &condition_problems(cond)[..] {
                [
                    ConditionCheck::TextBang { fix, .. }
                    | ConditionCheck::BangList { fix, .. }
                    | ConditionCheck::NeverHolds { fix, .. },
                ] => fix.clone(),
                _ => panic!("one line for {cond}"),
            };
            assert!(condition_problems(&fix).is_empty(), "{cond}: {fix}");
            for g in &games {
                let b = Binder::default().with_game(Some(g));
                assert_eq!(b.condition(&fix), b.condition(means), "{cond}: {fix} for {}", g.name);
            }
        }
    }

    #[test]
    fn a_list_test_after_a_not_is_a_warning_with_the_fix() {
        let line = |term: &str, word: &str, fix: &str| {
            vec![(
                Level::Warning,
                format!(
                    "“Title” (Games): in “{term}”, “{word}” is read as plain text because of the “!” in front, so the test never holds. To turn it around, write “{fix}”."
                ),
            )]
        };
        assert_eq!(
            lines("visible_if", "!{game.genres} contains RPG"),
            line("!{game.genres} contains RPG", "contains", "!({game.genres} contains RPG)")
        );
        assert_eq!(
            lines("visible_if", "!{game.sourcekey} in [steam, gog]"),
            line("!{game.sourcekey} in [steam, gog]", "in", "!({game.sourcekey} in [steam, gog])")
        );
        // What the line says: the term never holds, whatever the game.
        let g = crate::model::Game {
            meta: crate::model::Metadata { genres: vec!["Puzzle".into()], ..Default::default() },
            ..crate::model::Game::blank("Portal 2")
        };
        let b = crate::theme::render::Binder::default().with_game(Some(&g));
        for cond in ["!{game.genres} contains RPG", "!{game.genres} contains Puzzle", "!{game.name} in [Portal 2]"] {
            assert!(!b.condition(cond), "{cond}");
        }
    }

    #[test]
    fn several_marks_before_a_value_or_a_group_are_a_warning() {
        let line = |term: &str, how: &str, fix: &str| {
            vec![(
                Level::Warning,
                format!(
                    "“Title” (Games): in “{term}”, only the first “!” is read as “not”, and what follows it as plain text, so the test never holds. {how}, write “{fix}”."
                ),
            )]
        };
        let cancel = "As the “!” marks cancel out";
        assert_eq!(lines("visible_if", "!!{game.favorite}"), line("!!{game.favorite}", cancel, "{game.favorite}"));
        assert_eq!(
            lines("visible_if", "!!({game.favorite})"),
            line("!!({game.favorite})", cancel, "({game.favorite})")
        );
        assert_eq!(
            lines("hidden_if", "!! !({game.favorite})"),
            line("!! !({game.favorite})", "To turn it around", "!({game.favorite})")
        );
        // `&&` cuts the group, so no fix of it could be read.
        assert_eq!(lines("visible_if", "!!({game.favorite} && {art.logo})"), []);
        // A single `!` before a quote turns around everything after it, read as one quoted text.
        assert_eq!(
            lines("visible_if", "!\"{game.name}\" == \"Portal\""),
            vec![(
                Level::Warning,
                "“Title” (Games): in “!\"{game.name}\" == \"Portal\"”, the “!” is read as “not”, and what follows it as plain text, so the test never holds. To turn it around, write “\"{game.name}\" != \"Portal\"”.".to_string()
            )]
        );
        // What the line says: the term never holds, whatever the game.
        let g = crate::model::Game { favorite: true, ..crate::model::Game::blank("Portal") };
        let b = crate::theme::render::Binder::default().with_game(Some(&g));
        for (cond, fix) in [("!!{game.favorite}", "{game.favorite}"), ("!!({game.name})", "({game.name})")] {
            assert!(!b.condition(cond), "{cond}");
            assert!(b.condition(fix), "{fix}");
        }
    }

    #[test]
    fn marks_with_nothing_to_turn_around_say_nothing() {
        // The `!` of `!=` is the operator's, and a lone `!` is the value compared.
        for cond in ["! != x", "!!=Portal", "!!== x", "!! == x", "!!", "! !"] {
            assert_eq!(lines("visible_if", cond), [], "{cond}");
        }
    }

    #[test]
    fn conditions_that_read_well_say_nothing() {
        for cond in [
            "{game.name} == Baldur's Gate",
            "{game.name} == \"x",
            "!{game.favorite}",
            "!({game.favorite} && {art.logo})",
            "{game.genres} contains RPG || ({game.year} > 2000)",
            "!{game.favorite} && {art.logo}",
        ] {
            assert_eq!(lines("visible_if", cond), [], "{cond}");
        }
        for (key, file) in crate::theme::builtin::all() {
            let found = check(&file, None);
            assert!(
                !found.iter().any(|f| f.text.contains("can't read, so it never") || f.text.contains("“!”")),
                "{key}: {found:?}"
            );
        }
    }
}
