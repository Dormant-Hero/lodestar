//! `item.*`: the item an item template is drawn for.

use super::*;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "focused" => |b, _, _, out| {
            if b.focused {
                out.push_str("true");
            }
        },
        _ => return None,
    };
    Some((Field::new(write), ""))
}
