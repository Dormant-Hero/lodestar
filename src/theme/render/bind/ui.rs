//! `ui.*`: the desktop's settings a desktop part follows, so a theme sizes its covers and shows
//! names as the user set them rather than with values of its own.

use super::*;
use std::fmt::Write as _;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "show_names" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.ui.show_names), out),
        "background_image" => |b, _, _, out| flag(b.desk.is_some_and(|d| d.ui.background_image), out),
        "cover_width" => |b, _, _, out| points(b.desk.map(|d| d.ui.cover_width), out),
        "cover_height" => |b, _, _, out| points(b.desk.map(|d| d.ui.cover_height), out),
        _ => return None,
    };
    Some((Field::new(write), ""))
}

fn flag(on: bool, out: &mut String) {
    if on {
        out.push_str("true");
    }
}

fn points(v: Option<f32>, out: &mut String) {
    if let Some(v) = v {
        let _ = write!(out, "{v}");
    }
}
