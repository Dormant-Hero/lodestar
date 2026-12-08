//! `theme.*`: the theme's own folder.

use super::*;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "dir" => |b, _, _, out| {
            if let Some(d) = b.theme_dir {
                out.push_str(&d.to_string_lossy());
            }
        },
        _ => return None,
    };
    Some((Field::new(write), ""))
}
