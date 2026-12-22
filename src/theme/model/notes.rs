//! What loading a theme found to tell its author: the creator's Check page lists these notes.
//!
//! A note names the place and key it is about (`Note::key`): `[palette] accent` for a section's
//! key, `[games] title.gap` for an element's (the element by its id, or by its position, `#2`,
//! when it has none; a nested one after its parent, `info/title`).

use super::lenient::{At, UnreadValue};
use super::{Case, Columns, Element, Overflow, TextStyle, ThemeFile, Tile, View};

/// One thing about a key of the theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub key: String,
    pub kind: NoteKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NoteKind {
    /// The value couldn't be read: the key keeps its default, and the value is kept in the file.
    Unread { reason: String },
    /// The value is read and kept, but drawn by a later version of Lodestar: this one draws
    /// `drawn_as` instead.
    LaterVersion { drawn_as: &'static str },
    /// The value is read and kept, but not used, for `reason`.
    Unused { reason: &'static str },
    /// The number `value` was past the key's `range`: the nearer end of it is used and saved.
    /// `entry`: the `[palette]` entry it came from, when the key names one.
    Clamped { value: f64, range: super::limits::Range, entry: Option<String> },
    /// The list held `count` entries: its first `kept` are used and saved.
    Trimmed { count: usize, kept: usize },
    /// The number isn't finite (`nan`, `inf`): the key keeps its default.
    NotFinite,
    /// The key names a `[palette]` entry the theme hasn't got: it keeps nothing (`wants`
    /// says what that draws as).
    UnknownName { name: String, wants: Wants },
    /// The key names a `[palette]` entry of the other kind, a number where it `wants` a
    /// colour or a colour where it wants a number: it keeps nothing, as for an unknown name.
    OtherKind { name: String, wants: Wants },
    /// The text was `bytes` long: its first `kept` bytes are used and saved.
    Cut { bytes: usize, kept: usize },
    /// `count` more notes than a list keeps (`limits::NOTES`) were found and not listed. Its
    /// key is empty: it is about the whole theme.
    More { count: usize },
}

/// What a key that names a `[palette]` entry takes from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wants {
    Colour,
    Number,
}

/// Notes as a list keeps them: the first `limits::NOTES`, then a count of the rest in one
/// `More` note. A theme can come from anyone, and one that makes the same mistake a hundred
/// thousand times needs a line saying so, not a hundred thousand lines and the memory and the
/// time they take.
#[derive(Debug, Default)]
pub struct Notes {
    kept: Vec<Note>,
    more: usize,
}

impl Notes {
    pub fn push(&mut self, note: Note) {
        match note.kind {
            NoteKind::More { count } => self.more += count,
            _ if self.kept.len() < super::limits::NOTES => self.kept.push(note),
            _ => self.more += 1,
        }
    }

    /// `push(make())`, but past the notes the list keeps it only counts one and `make` is
    /// never called. (A `More` note is pushed with `push`: it counts more than one.)
    pub fn push_with(&mut self, make: impl FnOnce() -> Note) {
        if self.kept.len() < super::limits::NOTES {
            self.kept.push(make());
        } else {
            self.more += 1;
        }
    }

    pub fn into_vec(self) -> Vec<Note> {
        let mut out = self.kept;
        if self.more > 0 {
            out.push(Note { key: String::new(), kind: NoteKind::More { count: self.more } });
        }
        out
    }
}

impl Extend<Note> for Notes {
    fn extend<I: IntoIterator<Item = Note>>(&mut self, notes: I) {
        for n in notes {
            self.push(n);
        }
    }
}

impl FromIterator<Note> for Notes {
    fn from_iter<I: IntoIterator<Item = Note>>(notes: I) -> Notes {
        let mut out = Notes::default();
        out.extend(notes);
        out
    }
}

/// How many notes `notes` stands for, the ones a `More` note counts included.
pub fn count(notes: &[Note]) -> usize {
    notes.iter().map(|n| if let NoteKind::More { count } = n.kind { count } else { 1 }).sum()
}

impl ThemeFile {
    /// Read a whole theme, with what its author should know about it.
    pub fn load(text: &str) -> anyhow::Result<(ThemeFile, Vec<Note>)> {
        ThemeFile::load_table(&super::load::read_table(text)?)
    }

    /// `load` for a table already read: the values loading changed (held to their ranges,
    /// `limits.rs`), then the notes of the model.
    pub fn load_table(t: &toml::Table) -> anyhow::Result<(ThemeFile, Vec<Note>)> {
        let (file, notes) = ThemeFile::read(t)?;
        let mut notes: Notes = notes.into_iter().collect();
        notes.extend(file.notes());
        Ok((file, notes.into_vec()))
    }

    /// The notes the model shows: they follow it as the creator edits it. The values loading
    /// changed are named only by `load`: the model holds their new values.
    pub fn notes(&self) -> Vec<Note> {
        self.model_notes(true)
    }

    /// The notes on the values that were read: `notes` without the unread ones, which the
    /// Check page lists itself, each with the element or section it is in. A desktop part
    /// that can't be used is one note in both: it has no element to select.
    pub fn read_notes(&self) -> Vec<Note> {
        self.model_notes(false)
    }

    fn model_notes(&self, with_unread: bool) -> Vec<Note> {
        let mut out = Notes::default();
        for (place, unread) in self.unread_sections().into_iter().filter(|_| with_unread) {
            for (k, u) in unread.iter() {
                let key = if place.is_empty() { k.clone() } else { format!("{place} {k}") };
                out.push(Note { key, kind: NoteKind::Unread { reason: u.reason.clone() } });
            }
        }
        for (part, view) in &self.desktop.views.parts {
            if let super::DeskView::Broken { reason, .. } = view {
                let reason = format!("{reason}; Lodestar draws the part itself");
                out.push(Note { key: format!("[desktop.views.{}]", part.key()), kind: NoteKind::Unread { reason } });
            }
        }
        for (key, scheme) in &self.color_schemes {
            if scheme.extra.contains_key("swap") {
                let reason = "a scheme recolours by palette name now: a key follows it where the theme writes “@name”";
                out.push(Note { key: format!("[color_schemes.{key}] swap"), kind: NoteKind::Unused { reason } });
            }
        }
        for name in self.palette.extra.keys().filter(|n| !super::is_entry_name(n)) {
            let reason = "a palette name a key can ask for holds letters, numbers and “_”";
            out.push(Note { key: format!("[palette] {name}"), kind: NoteKind::Unused { reason } });
        }
        for (coll, art) in &self.collection_art {
            for kind in crate::theme::console_art::ArtKind::ALL {
                let Some(v) = art.get(kind.name()).filter(|v| v.contains('{')) else { continue };
                let key = format!("[collection_art.{coll}] {}", kind.name());
                let kind = if v.starts_with("{theme.user_dir}/") {
                    NoteKind::LaterVersion { drawn_as: "Lodestar's console picture" }
                } else {
                    NoteKind::Unused { reason: "a console picture is a file of the theme's folder, with no binding" }
                };
                out.push(Note { key, kind });
            }
        }
        self.backdrop_notes(&mut out);
        self.each_element(&mut |place, e| {
            for (k, u) in e.unread_values().filter(|_| with_unread) {
                out.push(Note { key: format!("{place}.{k}"), kind: NoteKind::Unread { reason: u.reason.clone() } });
            }
            for (k, drawn_as) in drawn_later(e) {
                out.push(Note { key: format!("{place}.{k}"), kind: NoteKind::LaterVersion { drawn_as } });
            }
        });
        out.into_vec()
    }

    /// `[backdrop]` names a picture or a console Lodestar doesn't know.
    fn backdrop_notes(&self, out: &mut Notes) {
        use super::backdrop::{Pick, SYSTEMS, system_key};
        let b = &self.backdrop;
        let lists = std::iter::once(("order".to_string(), &b.order))
            .chain(b.systems.iter().take(SYSTEMS).map(|(k, v)| (format!("systems.{k}"), v)));
        for (key, names) in lists {
            if names.iter().any(|n| Pick::parse(n).is_none()) {
                let reason = "a name that isn't one of video, hero, banner, cover, logo, icon or console is left out";
                out.push(Note { key: format!("[backdrop] {key}"), kind: NoteKind::Unused { reason } });
            }
        }
        for k in b.systems.keys().take(SYSTEMS).filter(|k| system_key(k).is_none()) {
            let reason = "not a console or store Lodestar knows, so no game uses this order";
            out.push(Note { key: format!("[backdrop] systems.{k}"), kind: NoteKind::Unused { reason } });
        }
        if b.systems.len() > SYSTEMS {
            out.push(Note {
                key: "[backdrop] systems".into(),
                kind: NoteKind::Trimmed { count: b.systems.len(), kept: SYSTEMS },
            });
        }
    }

    /// Every element of every view, nested ones included, with its place as notes name it.
    pub(crate) fn each_element(&self, f: &mut dyn FnMut(&str, &Element)) {
        let views: [(&str, Option<&View>); 4] = [
            ("collections", Some(&self.collections)),
            ("games", Some(&self.games)),
            ("details", self.details.as_ref()),
            ("home", self.home.as_ref()),
        ];
        for (name, view) in views {
            if let Some(v) = view {
                walk(&format!("[{name}] "), &v.elements, f);
            }
        }
        self.each_desktop_element(f);
    }

    /// `each_element` for the elements of the desktop's parts alone.
    pub(crate) fn each_desktop_element(&self, f: &mut dyn FnMut(&str, &Element)) {
        for part in super::DeskPart::ALL {
            if let Some(v) = self.desktop.views.get(part) {
                walk(&format!("[desktop.views.{}] ", part.key()), &v.elements, f);
            }
        }
    }
}

/// `els` and the elements nested in them, each with its place after `place` (`element_place`).
fn walk(place: &str, els: &[Element], f: &mut dyn FnMut(&str, &Element)) {
    for (i, e) in els.iter().enumerate() {
        let at = element_place(place, i, &e.common().id);
        f(&at, e);
        walk(&at, e.children(), f);
        walk(&at, &e.common().item_elements, f);
    }
}

/// Where an element is, as a note names it: its view and its id (its position, `#2`, when it
/// has none), after its parent's (`[games] info/title`). `place` is the view's (`[games] `,
/// with the separator) or its parent's.
pub(crate) fn element_place(place: &str, i: usize, id: &str) -> String {
    let own = if id.is_empty() { format!("#{i}") } else { id.to_string() };
    if place.ends_with(' ') { format!("{place}{own}") } else { format!("{place}/{own}") }
}

/// The keys of `e` this Lodestar reads but draws as something else, and what it draws.
fn drawn_later(e: &Element) -> Vec<(String, &'static str)> {
    let mut out = vec![];
    match e {
        Element::Grid { columns: Columns::Fit, .. } => out.push(("columns".into(), "the default number of columns")),
        Element::Text { overflow: Overflow::Clip | Overflow::Ticker, .. } => {
            out.push(("overflow".into(), "one line ending in “…”"))
        }
        Element::Image { tile: Some(t), .. } if *t != Tile::default() => out.push(("tile".into(), "tile = true")),
        _ => {}
    }
    if let Element::Rect { shadow: Some(_), .. }
    | Element::Stack { shadow: Some(_), .. }
    | Element::Image { shadow: Some(_), .. } = e
    {
        out.push(("shadow".into(), "no shadow"));
    }
    for (key, style) in e.text_styles() {
        if !matches!(style.case, Case::None | Case::Upper) {
            out.push((format!("{key}.case"), "the text as it is"));
        }
        if style.based_on.is_some() {
            out.push((format!("{key}.based_on"), "the style's own keys only"));
        }
    }
    out
}

/// The key of a value an element couldn't read, as notes write it after the element:
/// `opacity`, or `style.font_size` for a key of a table inside it.
#[derive(Clone, Copy, Debug)]
pub struct UnreadKey<'a> {
    pub at: Option<At>,
    pub key: &'a str,
}

impl UnreadKey<'_> {
    /// The keys from the element's table down to the value (`tiles`, `selector_color`,
    /// `zzkey`; an entry of a list by its place).
    pub(super) fn steps(&self) -> Vec<String> {
        self.at.iter().flat_map(At::steps).chain([self.key.to_string()]).collect()
    }
}

impl std::fmt::Display for UnreadKey<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self.at {
            Some(at) => write!(f, "{at}.{}", self.key),
            None => f.write_str(self.key),
        }
    }
}

impl Element {
    /// The values of the element and of the tables inside it that couldn't be read.
    pub fn unread_values(&self) -> impl Iterator<Item = (UnreadKey<'_>, &UnreadValue)> {
        let own = self.common().unread.iter().map(|(k, u)| (UnreadKey { at: None, key: k }, u));
        let inner = self
            .inner_tables()
            .into_iter()
            .flat_map(|(at, unread)| unread.iter().map(move |(k, u)| (UnreadKey { at: Some(at), key: k }, u)));
        own.chain(inner)
    }

    /// The text styles the element holds, by key.
    pub fn text_styles(&self) -> Vec<(&'static str, &TextStyle)> {
        match self {
            Element::Image { fallback_style, .. } => fallback_style.iter().map(|s| ("fallback_style", s)).collect(),
            Element::Text { style, .. }
            | Element::TextList { style, .. }
            | Element::DateTime { style, .. }
            | Element::Rail { style, .. }
            | Element::HelpBar { style, .. } => vec![("style", style)],
            Element::Carousel { item_text_style, .. } | Element::Grid { item_text_style, .. } => {
                vec![("item_text_style", item_text_style)]
            }
            Element::Rows { title_style, item_text_style, .. } => {
                vec![("title_style", title_style), ("item_text_style", item_text_style)]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_cant_be_read_is_one_note_naming_its_place() {
        let src = "[palette]\naccent = 5\n[[games.elements]]\ntype = \"stack\"\nid = \"info\"\n\
                   [[games.elements.children]]\ntype = \"text\"\nmax_lines = \"two\"\n";
        let (file, notes) = ThemeFile::load(src).unwrap();
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[palette] accent", "[games] info/#0.max_lines"]);
        assert!(matches!(&notes[0].kind, NoteKind::Unread { reason } if !reason.is_empty()));
        assert_eq!(file.notes(), notes);
    }

    #[test]
    fn a_value_a_text_style_cant_read_is_a_note_naming_the_style() {
        let src = r##"
[[games.elements]]
type = "text"
id = "t"
style = { color = "#zzzzzz", shadow = { color = "#000000", spread = 0.01 } }
[[games.elements]]
type = "rows"
id = "r"
title_style = { font_size = "big" }
item_text_style = { color = 3 }
[[games.elements]]
type = "image"
id = "i"
fallback_style = { line_spacing = "wide" }
[[games.elements]]
type = "stack"
id = "s"
[[games.elements.children]]
type = "text"
id = "c"
style = { font_size = "@a/80" }
"##;
        let (file, notes) = ThemeFile::load(src).unwrap();
        let unread: Vec<&str> =
            notes.iter().filter(|n| matches!(n.kind, NoteKind::Unread { .. })).map(|n| n.key.as_str()).collect();
        assert_eq!(
            unread,
            [
                "[games] t.style.color",
                "[games] t.style.shadow",
                "[games] r.title_style.font_size",
                "[games] r.item_text_style.color",
                "[games] i.fallback_style.line_spacing",
                "[games] s/c.style.font_size",
            ]
        );
        let spread = notes.iter().find(|n| n.key == "[games] t.style.shadow").unwrap();
        assert!(matches!(&spread.kind, NoteKind::Unread { reason } if reason.contains("no spread")), "{spread:?}");
        // The model's notes name them too; the Check page lists them with their element.
        assert_eq!(file.notes(), notes);
        assert!(file.read_notes().iter().all(|n| !matches!(n.kind, NoteKind::Unread { .. })));
    }

    #[test]
    fn a_desktop_part_that_cant_be_used_is_a_note_with_the_reason() {
        let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\nopacity = \"x\"\n\
                   [[desktop.views.row.elements]]\ntype = \"hologram\"\n\
                   [[desktop.views.panel.elements]]\ntype = \"rect\"\n";
        let (file, notes) = ThemeFile::load(src).unwrap();
        let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["[desktop.views.tile]", "[desktop.views.row]"]);
        assert!(
            matches!(&notes[0].kind, NoteKind::Unread { reason } if reason.contains("“opacity” on a rect")),
            "{notes:?}"
        );
        assert!(matches!(&notes[1].kind, NoteKind::Unread { reason } if reason.contains("hologram")), "{notes:?}");
        // The Check page has no element to list it with, so it takes the note.
        assert_eq!(file.notes(), notes);
        assert_eq!(file.read_notes(), notes);
    }

    #[test]
    fn a_load_keeps_its_first_notes_and_counts_the_rest() {
        use crate::theme::model::limits::NOTES;
        // Each element makes one mistake loading holds (a blur past its range), one fill finds
        // (a palette name the theme hasn't got) and one the model shows (a value that can't be
        // read): far more notes than anyone can read.
        let el = "{ type = \"rect\", blur = 1e9, padding = \"@a\", z = \"x\" },\n";
        let src = format!("[games]\nelements = [\n{}]\n", el.repeat(5_000));
        let (file, notes) = ThemeFile::load(&src).unwrap();
        assert_eq!(file.games.elements.len(), 5_000);
        assert_eq!(notes.len(), NOTES + 1);
        assert_eq!(notes[NOTES], Note { key: String::new(), kind: NoteKind::More { count: 15_000 - NOTES } });
        assert_eq!(count(&notes), 15_000);
        // The model's own notes are kept the same way.
        let shown = file.notes();
        assert_eq!((shown.len(), count(&shown)), (NOTES + 1, 5_000));
    }

    #[test]
    fn each_value_a_later_version_draws_is_one_note() {
        let later = |el: &str| {
            let (_, notes) = ThemeFile::load(&format!("[[games.elements]]\nid = \"e\"\n{el}")).unwrap();
            notes
                .into_iter()
                .filter(|n| matches!(n.kind, NoteKind::LaterVersion { .. }))
                .map(|n| n.key)
                .collect::<Vec<_>>()
        };
        for (el, key) in [
            ("type = \"grid\"\ncolumns = \"fit\"", "[games] e.columns"),
            ("type = \"rect\"\nshadow = \"#000000\"", "[games] e.shadow"),
            ("type = \"stack\"\nshadow = \"#000000\"", "[games] e.shadow"),
            ("type = \"image\"\nshadow = \"#000000\"", "[games] e.shadow"),
            ("type = \"text\"\noverflow = \"clip\"", "[games] e.overflow"),
            ("type = \"text\"\noverflow = \"ticker\"", "[games] e.overflow"),
            ("type = \"text\"\nstyle = { case = \"title\" }", "[games] e.style.case"),
            ("type = \"image\"\ntile = { size = [8, 8] }", "[games] e.tile"),
        ] {
            assert_eq!(later(el), [key], "{el}");
        }
        let (_, notes) = ThemeFile::load(
            "[collection_art.ps2]\ncard = \"{theme.user_dir}/ps2.png\"\nhero = \"{game.name}.png\"\nmark = \"m.png\"",
        )
        .unwrap();
        assert!(
            matches!(
                &notes[..],
                [Note { key: k1, kind: NoteKind::LaterVersion { .. } }, Note { key: k2, kind: NoteKind::Unused { .. } }]
                    if k1 == "[collection_art.ps2] card" && k2 == "[collection_art.ps2] hero"
            ),
            "{notes:?}"
        );
        for el in [
            "type = \"grid\"\ncolumns = 4",
            "type = \"text\"\nstyle = { case = \"upper\" }",
            "type = \"image\"\ntile = true",
            "type = \"text\"\noverflow = \"wrap\"",
        ] {
            assert!(later(el).is_empty(), "{el}");
        }
    }
}
