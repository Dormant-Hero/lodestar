//! Checking a theme, in plain words: what would stop it working, what looks like a mistake,
//! and what is only worth knowing.

use super::bindings;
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
            v.extend(path.video().filter(|p| !p.contains('{')));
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

/// The Check page's line for one of the notes loading gives (`ThemeFile::load`).
pub fn note_finding(note: &Note) -> Finding {
    let key = &note.key;
    let text = match &note.kind {
        NoteKind::Unread { reason } => format!("{key} can't be read ({reason}); it is kept in the file as it is."),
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
    Finding { level: note_level(&note.kind), text, at: None }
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
    check_with(&doc.file, Some(doc.folder()), doc.opened.iter().chain(&doc.filled))
}

/// The lines of the page that come from notes and from the values it can't read: the first
/// `limits::NOTES` of the most severe level first, then one line counting the rest, as a list
/// of notes keeps them. A problem found past the cap takes the place of a less severe line, so
/// a thousand warnings never hide it.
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

    fn note(&mut self, note: &Note) {
        match note.kind {
            NoteKind::More { count } => self.more += count,
            _ => self.add(note_level(&note.kind), || note_finding(note)),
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
    check_with(file, folder, std::iter::empty())
}

/// Check the whole theme, and list `notes` (what opening and filling it found) with the
/// model's own. `folder`: its folder's index (None: files aren't checked).
fn check_with<'a>(
    file: &ThemeFile,
    folder: Option<&ThemeFolder>,
    notes: impl Iterator<Item = &'a Note>,
) -> Vec<Finding> {
    let mut listed = Listed::default();
    let mut out = vec![];
    let mut add = |level, text: String, at: Option<(ViewKind, ElPath)>| out.push(Finding { level, text, at });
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
                for t in texts(e) {
                    for k in bindings::unknown_in(t) {
                        add(
                            Level::Warning,
                            format!("{} ({vname}) uses {{{k}}}, which Lodestar doesn't know — a typo?", label(e)),
                            at.clone(),
                        );
                    }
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
                            u.reason
                        ),
                        at: at.clone(),
                    });
                }
                if let Element::Stack { children, .. } = e {
                    for (j, ch) in children.iter().enumerate() {
                        stack.push((p.child(super::ops::Nest::Children, j), ch));
                    }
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
                text: format!("{place}: “{k}” can't be read ({}); it is kept in the file as it is.", u.reason),
                at: None,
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
        let place = if place.is_empty() { "The theme file".to_string() } else { place };
        for (k, u) in unread.iter() {
            listed.add(Level::Warning, || Finding {
                level: Level::Warning,
                text: format!("{place}: “{k}” can't be read ({}); it is kept in the file as it is.", u.reason),
                at: None,
            });
        }
    }
    // Unread values are listed above, by section and element.
    for note in &file.read_notes() {
        listed.note(note);
    }
    for note in notes {
        listed.note(note);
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
        listed.add(level, || Finding { level, text, at: None });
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
