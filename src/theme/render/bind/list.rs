//! `list.*`: the focused list's selection and size.

use super::*;
use std::fmt::Write as _;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "index" => |b, _, _, out| {
            if let Some((i, n)) = b.list
                && n > 0
            {
                let _ = write!(out, "{}", i + 1);
            }
        },
        "countlabel" => |b, _, _, out| {
            if let Some((_, n)) = b.list {
                let _ = write!(out, "{n} game{}", if n == 1 { "" } else { "s" });
            }
        },
        "count" => |b, _, _, out| {
            if let Some((_, n)) = b.list {
                let _ = write!(out, "{n}");
            }
        },
        _ => return None,
    };
    Some((Field::new(write), ""))
}
