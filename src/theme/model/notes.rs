//! What loading a theme found to tell its author: the creator's Check page lists these notes.
//!
//! A note names the place and key it is about (`Note::key`): `[palette] accent` for a section's
//! key, `[games] title.gap` for an element's (the element by its id, or by its position, `#2`,
//! when it has none; a nested one after its parent, `info/title`).

use super::{Element, ThemeFile, View};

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
}

impl ThemeFile {
    /// Read a whole theme, with what its author should know about it.
    pub fn load(text: &str) -> anyhow::Result<(ThemeFile, Vec<Note>)> {
        let file = ThemeFile::parse(text)?;
        let notes = file.notes();
        Ok((file, notes))
    }

    /// The notes the model shows: they follow it as the creator edits it.
    pub fn notes(&self) -> Vec<Note> {
        let mut out = vec![];
        for (place, unread) in self.unread_sections() {
            for (k, u) in unread.iter() {
                let key = if place.is_empty() { k.clone() } else { format!("{place} {k}") };
                out.push(Note { key, kind: NoteKind::Unread { reason: u.reason.clone() } });
            }
        }
        self.each_element(&mut |place, e| {
            for (k, u) in e.common().unread.iter() {
                out.push(Note { key: format!("{place}.{k}"), kind: NoteKind::Unread { reason: u.reason.clone() } });
            }
        });
        out
    }

    /// Every element of every view, nested ones included, with its place as notes name it.
    pub(super) fn each_element(&self, f: &mut dyn FnMut(&str, &Element)) {
        fn walk(view: &str, parent: &str, els: &[Element], f: &mut dyn FnMut(&str, &Element)) {
            for (i, e) in els.iter().enumerate() {
                let own = if e.common().id.is_empty() { format!("#{i}") } else { e.common().id.clone() };
                let at = if parent.is_empty() { own } else { format!("{parent}/{own}") };
                f(&format!("[{view}] {at}"), e);
                walk(view, &at, e.children(), f);
                walk(view, &at, &e.common().item_elements, f);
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
                walk(name, "", &v.elements, f);
            }
        }
        for part in super::DeskPart::ALL {
            if let Some(v) = self.desktop.views.get(part) {
                walk(&format!("desktop.views.{}", part.key()), "", &v.elements, f);
            }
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
}
