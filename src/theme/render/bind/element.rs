//! `self.*`: the element being drawn, as the pointer and its own conditions leave it. A box is
//! hovered while the pointer is on anything in it; only an element with an action is pressed.

use super::*;

/// Where the pointer is on an element, and whether it is active (`active_if`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SelfState {
    pub hovered: bool,
    pub pressed: bool,
    pub active: bool,
}

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "hovered" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.this.hovered), out),
        "pressed" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.this.pressed), out),
        "active" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.this.active), out),
        _ => return None,
    };
    Some((Field::new(write), ""))
}

fn flag(on: bool, out: &mut String) {
    if on {
        out.push_str("true");
    }
}

impl<'a> Binder<'a> {
    /// This binder for an element in `state`.
    pub(crate) fn with_this(&self, this: SelfState) -> Binder<'a> {
        let desk = DeskValues { this, ..self.desk.unwrap_or_default() };
        Binder { desk: Some(desk), ..*self }
    }
}
