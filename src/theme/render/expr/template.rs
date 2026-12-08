//! A template: literal text and bindings, with each binding's field found once.

use super::lex::{Piece, filters, key_and_filters, pieces};
use crate::theme::render::bind::{Binder, Field, Form};

#[derive(Debug)]
pub(crate) struct Template {
    parts: Box<[Part]>,
    /// Names the game's background (`{art.hero}`), so a picture from it takes the game's
    /// background placement.
    binds_hero: bool,
    /// Names console art (`{collection.art.…}` or `{game.consoleart.…}`), which falls back to
    /// Lodestar's own when the theme's picture is missing.
    console_art: bool,
}

#[derive(Debug)]
enum Part {
    Text(Box<str>),
    Bind(Binding),
}

#[derive(Debug)]
struct Binding {
    field: Field,
    /// What the field's key left over (`hero` in `collection.art.hero`).
    arg: Box<str>,
    /// `{game.genres[1]}`: one item of a list, counted from 0.
    index: Option<usize>,
}

impl Binding {
    fn compile(text: &str) -> Binding {
        let (key, filtered) = key_and_filters(text);
        let (key, index) = indexed(key);
        // No filter does anything yet: a binding with one writes nothing.
        let (field, arg) = match filtered.and_then(|f| filters(f).next()) {
            Some(_) => (Field::NONE, ""),
            None => Field::of(key),
        };
        Binding { field, arg: arg.into(), index }
    }

    fn write(&self, b: &Binder, form: Form, out: &mut String) {
        let mut item = |n: usize| {
            let mut i = 0;
            self.field.items(b, &self.arg, &mut |x| {
                if i == n {
                    out.push_str(x);
                }
                i += 1;
            })
        };
        match self.index {
            Some(n) => {
                // A value that isn't a list is one item.
                if item(n).is_none() && n == 0 {
                    self.field.write(b, &self.arg, form, out);
                }
            }
            // A picture is named after one item, the first.
            None if form == Form::Path => {
                if item(0).is_none() {
                    self.field.write(b, &self.arg, form, out);
                }
            }
            None => self.field.write(b, &self.arg, form, out),
        }
    }
}

/// A key and its `[n]`, if it ends in one. An index too big to count is past any list's end.
fn indexed(key: &str) -> (&str, Option<usize>) {
    if let Some(open) = key.rfind('[')
        && let Some(digits) = key[open + 1..].strip_suffix(']')
        && !digits.is_empty()
        && digits.bytes().all(|c| c.is_ascii_digit())
    {
        return (&key[..open], Some(digits.parse().unwrap_or(usize::MAX)));
    }
    (key, None)
}

impl Template {
    pub(super) fn compile(text: &str) -> Template {
        let parts = pieces(text)
            .map(|p| match p {
                Piece::Text(t) => Part::Text(t.into()),
                Piece::Bind(text) => Part::Bind(Binding::compile(text)),
            })
            .collect();
        Template {
            parts,
            binds_hero: text.contains("{art.hero}"),
            console_art: text.contains("{collection.art.") || text.contains("{game.consoleart."),
        }
    }

    pub(crate) fn write(&self, b: &Binder, form: Form, out: &mut String) {
        for p in &self.parts {
            match p {
                Part::Text(t) => out.push_str(t),
                Part::Bind(x) => x.write(b, form, out),
            }
        }
    }

    /// Calls `f` with each item when the template is one binding of a list value (no index);
    /// None otherwise.
    pub(super) fn each_item(&self, b: &Binder, f: &mut dyn FnMut(&str)) -> Option<()> {
        match &*self.parts {
            [Part::Bind(x)] if x.index.is_none() => x.field.items(b, &x.arg, f),
            _ => None,
        }
    }

    pub(crate) fn binds_hero(&self) -> bool {
        self.binds_hero
    }

    pub(crate) fn console_art(&self) -> bool {
        self.console_art
    }
}
