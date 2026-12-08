//! A template: literal text and bindings, with each binding's field found once.

use super::lex::{Piece, pieces};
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
}

impl Template {
    pub(super) fn compile(text: &str) -> Template {
        let parts = pieces(text)
            .map(|p| match p {
                Piece::Text(t) => Part::Text(t.into()),
                Piece::Bind(key) => {
                    let (field, arg) = Field::of(key.trim());
                    Part::Bind(Binding { field, arg: arg.into() })
                }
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
                Part::Bind(x) => x.field.write(b, &x.arg, form, out),
            }
        }
    }

    pub(crate) fn binds_hero(&self) -> bool {
        self.binds_hero
    }

    pub(crate) fn console_art(&self) -> bool {
        self.console_art
    }
}
