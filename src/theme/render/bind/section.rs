//! `section.*`: the navigation rail's open section.

use super::*;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "name" => |b, _, _, out| out.push_str(b.section.unwrap_or("")),
        _ => return None,
    };
    Some((Field::new(write), ""))
}
