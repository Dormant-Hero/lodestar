//! `item.*`: the item an item template is drawn for, and on the desktop the item a tile, a list
//! row or a group header is drawn for.

use super::*;
use std::fmt::Write as _;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "focused" => |b, _, _, out| flag(b.focused, out),
        "hovered" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.place.hovered), out),
        "selected" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.place.selected), out),
        "index" => |b, _, _, out| {
            if let Some(p) = place(b) {
                let _ = write!(out, "{}", p.index);
            }
        },
        "first" => |b, _, _, out| flag(place(b).is_some_and(|p| p.index == 0), out),
        "last" => |b, _, _, out| flag(place(b).is_some_and(|p| p.index + 1 == p.count), out),
        // Every other item, starting with the second.
        "alt" => |b, _, _, out| flag(place(b).is_some_and(|p| p.index % 2 == 1), out),
        _ => return None,
    };
    Some((Field::new(write), ""))
}

/// The item's place, for a desktop part drawn for one of a list's items.
fn place(b: &Binder) -> Option<super::super::ItemPlace> {
    b.desk.map(|d| d.place).filter(|p| p.count > 0)
}

fn flag(on: bool, out: &mut String) {
    if on {
        out.push_str("true");
    }
}
