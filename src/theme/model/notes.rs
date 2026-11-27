//! What loading a theme found to tell its author: the creator's Check page lists these notes.
//!
//! A note names the place and key it is about (`Note::key`): `[palette] accent` for a section's
//! key, `[games] title.gap` for an element's (the element by its id, or by its position, `#2`,
//! when it has none; a nested one after its parent, `info/title`).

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
    /// The key names a `[palette]` entry the theme hasn't got: it keeps nothing.
    UnknownName { name: String },
    /// The text was `bytes` long: its first `kept` bytes are used and saved.
    Cut { bytes: usize, kept: usize },
}

impl ThemeFile {
    /// Read a whole theme, with what its author should know about it.
    pub fn load(text: &str) -> anyhow::Result<(ThemeFile, Vec<Note>)> {
        ThemeFile::load_table(&super::load::read_table(text)?)
    }

    /// `load` for a table already read: the values loading changed (held to their ranges,
    /// `limits.rs`), then the notes of the model.
    pub fn load_table(t: &toml::Table) -> anyhow::Result<(ThemeFile, Vec<Note>)> {
        let (file, mut notes) = ThemeFile::read(t)?;
        notes.extend(file.notes());
        Ok((file, notes))
    }

    /// The notes the model shows: they follow it as the creator edits it. The values loading
    /// changed are named only by `load`: the model holds their new values.
    pub fn notes(&self) -> Vec<Note> {
        let mut out = vec![];
        for (place, unread) in self.unread_sections() {
            for (k, u) in unread.iter() {
                let key = if place.is_empty() { k.clone() } else { format!("{place} {k}") };
                out.push(Note { key, kind: NoteKind::Unread { reason: u.reason.clone() } });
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
        self.each_element(&mut |place, e| {
            for (k, u) in e.common().unread.iter() {
                out.push(Note { key: format!("{place}.{k}"), kind: NoteKind::Unread { reason: u.reason.clone() } });
            }
            for (k, drawn_as) in drawn_later(e) {
                out.push(Note { key: format!("{place}.{k}"), kind: NoteKind::LaterVersion { drawn_as } });
            }
        });
        out
    }

    /// Every element of every view, nested ones included, with its place as notes name it.
    pub(crate) fn each_element(&self, f: &mut dyn FnMut(&str, &Element)) {
        fn walk(place: &str, els: &[Element], f: &mut dyn FnMut(&str, &Element)) {
            for (i, e) in els.iter().enumerate() {
                let at = element_place(place, i, &e.common().id);
                f(&at, e);
                walk(&at, e.children(), f);
                walk(&at, &e.common().item_elements, f);
            }
        }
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
        for part in super::DeskPart::ALL {
            if let Some(v) = self.desktop.views.get(part) {
                walk(&format!("[desktop.views.{}] ", part.key()), &v.elements, f);
            }
        }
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

impl Element {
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
