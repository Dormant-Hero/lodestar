//! `each.*`: the item a repeated box's copy is laid out for (`repeat`): the innermost one when
//! repeated boxes nest. `{each}` is its text, `{each.index}` its place from 0, and an item of
//! `{game.links}` has a `name` and a `url`.

use super::*;
use std::fmt::Write as _;

/// One item of a list value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct EachItem {
    pub text: String,
    /// Its place among the items laid out, from 0.
    pub index: usize,
    /// For an item of a list of records, its named fields.
    pub fields: Vec<(&'static str, String)>,
}

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "" => |b, _, _, out| out.push_str(b.each().map_or("", |e| &e.text)),
        "index" => |b, _, _, out| {
            if let Some(e) = b.each() {
                let _ = write!(out, "{}", e.index);
            }
        },
        "name" | "url" => |b, name, _, out| {
            let value = b.each().and_then(|e| e.fields.iter().find(|(k, _)| *k == name));
            out.push_str(value.map_or("", |(_, v)| v));
        },
        _ => return None,
    };
    Some((Field::new(write), name))
}

impl<'a> Binder<'a> {
    /// The item of the innermost repeated box being laid out or drawn.
    pub(crate) fn each(&self) -> Option<&'a EachItem> {
        self.desk.and_then(|d| d.each)
    }

    /// This binder for a copy laid out for `item`.
    pub(crate) fn with_each<'c>(&self, item: &'c EachItem) -> Binder<'c>
    where
        'a: 'c,
    {
        let desk = DeskValues { each: Some(item), ..self.desk.unwrap_or_default() };
        Binder { desk: Some(desk), ..*self }
    }

    /// Calls `f` with each item a `repeat` or `order` value gives and its fields: each item of a
    /// list value (`{game.genres}`, `{game.links}`), else the text as one item, or none when it
    /// is empty.
    pub(crate) fn each_listed(&self, value: &str, f: &mut OnRecord) {
        let mut push = |text: &str, fields: &[(&'static str, &str)]| {
            let text = text.trim();
            if !text.is_empty() {
                f(text, fields);
            }
        };
        if expr::template(value).each_record(self, &mut push).is_none() {
            push(&self.resolve(value, false), &[]);
        }
    }

    /// The first `most` items of a `repeat` value.
    pub(crate) fn list_items(&self, value: &str, most: usize) -> Vec<EachItem> {
        let mut out: Vec<EachItem> = vec![];
        self.each_listed(value, &mut |text, fields| {
            if out.len() < most {
                let fields = fields.iter().map(|(k, v)| (*k, v.to_string())).collect();
                out.push(EachItem { text: text.to_string(), index: out.len(), fields });
            }
        });
        out
    }
}
