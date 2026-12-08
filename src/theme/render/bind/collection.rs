//! `collection.*`: the collection entry being drawn, and console art (`collection.art.*`, which
//! `game.consoleart.*` reuses).

use super::*;
use std::fmt::Write as _;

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
        if let Some(map) = self.collection_art
            && let Some(own) = map.get(&full).or_else(|| key.and_then(|k| map.get(k))).and_then(|a| a.get(art_kind))
        {
            out.push_str(&own.to_string_lossy());
            return;
        }
        if let Some(p) = key.and_then(|k| console_art::path(k, art_kind)) {
            out.push_str(&p.to_string_lossy());
        }
    }

    /// `collection.*`: the collection entry being drawn.
    pub(super) fn collection_value(&self, key: &str, out: &mut String) {
        match key {
            "collection.cover" | "collection.hero" | "collection.logo" | "collection.banner" | "collection.icon" => {
                if let Some(c) = self.collection {
                    let p = match key {
                        "collection.cover" => &c.art.cover,
                        "collection.hero" => &c.art.hero,
                        "collection.logo" => &c.art.logo,
                        "collection.banner" => &c.art.banner,
                        _ => &c.art.icon,
                    };
                    if let Some(p) = p {
                        out.push_str(&p.to_string_lossy());
                    }
                }
            }
            "collection.name" => out.push_str(self.collection.map(|c| c.name.as_str()).unwrap_or("")),
            "collection.key" => {
                if let Some(c) = self.collection {
                    out.push_str(&c.collection.key());
                }
            }
            "collection.count" => {
                if let Some(c) = self.collection {
                    let _ = write!(out, "{}", c.count);
                }
            }
            "collection.countlabel" => {
                if let Some(c) = self.collection {
                    let _ = write!(out, "{} game{}", c.count, if c.count == 1 { "" } else { "s" });
                }
            }
            _ => {}
        }
    }
}
