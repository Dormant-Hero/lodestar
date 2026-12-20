//! `art.*`: the selected game's pictures (stored paths).

use super::*;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "cover" => |b, _, _, out| picture(b, out, |a| &a.cover),
        "hero" => |b, _, _, out| picture(b, out, |a| &a.hero),
        "logo" => |b, _, _, out| picture(b, out, |a| &a.logo),
        "icon" => |b, _, _, out| picture(b, out, |a| &a.icon),
        "banner" => |b, _, _, out| picture(b, out, |a| &a.banner),
        "video" => |b, _, _, out| picture(b, out, |a| &a.video),
        // The small icons Lodestar's own list draws: the game's add-on's icon, and its
        // console's outline (none for PC games).
        "sourceicon" => |b, _, _, out| {
            if let Some(p) = b.game.and_then(crate::addons::source_icon_path) {
                out.push_str(&p.to_string_lossy());
            }
        },
        "platformicon" => |b, _, _, out| {
            use crate::ui::platform_icons as icons;
            let console = b.game.and_then(icons::platform_of).filter(|p| !icons::is_pc(p.id));
            if let Some(p) = console.and_then(|p| icons::file(icons::shape_for(p.id))) {
                out.push_str(&p.to_string_lossy());
            }
        },
        // Gives nothing, but names a stored path all the same: a picture entry that is only
        // `{art.…}` is never a file of the theme's folder.
        _ => |_, _, _, _| {},
    };
    Some((Field::path(write), ""))
}

fn picture(b: &Binder, out: &mut String, sel: fn(&Art) -> &Option<std::path::PathBuf>) {
    if let Some(p) = b.game.and_then(|g| sel(&g.art).as_ref()) {
        out.push_str(&p.to_string_lossy());
    }
}
