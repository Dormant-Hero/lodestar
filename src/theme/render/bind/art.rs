//! `art.*`: the selected game's pictures.

use super::*;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "cover" => |b, _, _, out| picture(b, out, |a| &a.cover),
        "hero" => |b, _, _, out| picture(b, out, |a| &a.hero),
        "logo" => |b, _, _, out| picture(b, out, |a| &a.logo),
        "icon" => |b, _, _, out| picture(b, out, |a| &a.icon),
        "banner" => |b, _, _, out| picture(b, out, |a| &a.banner),
        _ => return None,
    };
    Some((Field::new(write), ""))
}

fn picture(b: &Binder, out: &mut String, sel: fn(&Art) -> &Option<std::path::PathBuf>) {
    if let Some(p) = b.game.and_then(|g| sel(&g.art).as_ref()) {
        out.push_str(&p.to_string_lossy());
    }
}
