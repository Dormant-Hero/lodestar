//! `collection.*`: the collection entry being drawn, and console art (`collection.art.*`, which
//! `game.consoleart.*` reuses).

use super::*;
use std::fmt::Write as _;

/// The field a `collection.*` name reads; `art.<kind>` reads the collection's console art.
pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    if let Some(kind) = name.strip_prefix("art.") {
        return Some((Field::path(|b, kind, _, out| b.console_art_value(kind, false, out)), kind));
    }
    let write: Write = match name {
        "cover" => |b, _, _, out| picture(b, out, |a| &a.cover),
        "hero" => |b, _, _, out| picture(b, out, |a| &a.hero),
        "logo" => |b, _, _, out| picture(b, out, |a| &a.logo),
        "banner" => |b, _, _, out| picture(b, out, |a| &a.banner),
        "icon" => |b, _, _, out| picture(b, out, |a| &a.icon),
        "name" => |b, _, _, out| out.push_str(b.collection.map(|c| c.name.as_str()).unwrap_or("")),
        "key" => |b, _, _, out| {
            if let Some(c) = b.collection {
                out.push_str(&c.collection.key());
            }
        },
        "count" => |b, _, _, out| {
            if let Some(c) = b.collection {
                let _ = write!(out, "{}", c.count);
            }
        },
        "countlabel" => |b, _, _, out| {
            if let Some(c) = b.collection {
                let _ = write!(out, "{} game{}", c.count, if c.count == 1 { "" } else { "s" });
            }
        },
        _ => return None,
    };
    let stored = matches!(name, "cover" | "hero" | "logo" | "banner" | "icon");
    Some((if stored { Field::path(write) } else { Field::new(write) }, ""))
}

/// One of the pictures of the collection's representative game.
fn picture(b: &Binder, out: &mut String, sel: fn(&Art) -> &Option<std::path::PathBuf>) {
    if let Some(p) = b.collection.and_then(|c| sel(&c.art).as_ref()) {
        out.push_str(&p.to_string_lossy());
    }
}

impl Binder<'_> {
    /// `collection.art.*` / `game.consoleart.*` (`kind`: card, hero, mark, device): the theme's
    /// own picture for the collection (or the game's console) when it has one, else Lodestar's.
    pub(super) fn console_art_value(&self, kind: &str, game: bool, out: &mut String) {
        use crate::theme::console_art::{self, ArtKind};
        let Some(art_kind) = ArtKind::parse(kind) else { return };
        let (full, key) = if game {
            let Some(id) = self.game.and_then(console_art::key_for_game) else { return };
            (format!("platform:{id}"), Some(id))
        } else {
            let Some(c) = self.collection else { return };
            (c.collection.key(), console_art::key_for(&c.collection))
        };
        // A theme's own art goes by the collection's key ("addon:dlsite"), then the art key
        // ("addon"); Lodestar's by the art key, an add-on's made its own.
        if let Some(map) = self.collection_art
            && let Some(own) = map.get(&full).or_else(|| key.and_then(|k| map.get(k))).and_then(|a| a.get(art_kind))
        {
            out.push_str(&own.to_string_lossy());
            return;
        }
        let lodestar = |k: &str| match (game, self.game, self.collection) {
            (true, Some(g), _) => console_art::game_path(g, k, art_kind),
            (false, _, Some(c)) => console_art::collection_path(&c.collection, k, art_kind),
            _ => None,
        };
        if let Some(p) = key.and_then(lodestar) {
            out.push_str(&p.to_string_lossy());
        }
    }
}
