//! `[backdrop]`: what a theme calls the game's background, said once. A picture element names
//! it with `{game.backdrop}` in its `path`, and the renderer puts the pictures this lists in
//! its place (render/backdrop.rs), so the player's own choices can change it for every element
//! that shows it.
//!
//! ```toml
//! [backdrop]
//! order = ["video", "hero", "banner", "cover"]
//! systems.snes = ["video", "cover"]
//! ```

use super::Unread;
use super::lenient::lenient_section;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// The path entry a picture element writes to show the game's background.
pub const BACKDROP: &str = "{game.backdrop}";

/// The section as written. Every list is optional; left out, Lodestar's own order is used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Backdrop {
    /// The pictures tried, in order, by their names (`Pick`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// An order for the games of one console or store, by its key: a console's short name
    /// ("snes", "ps2"), Lodestar's platform id ("sony_playstation2") or collection key
    /// ("platform:sony_playstation2"), or a store ("steam").
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub systems: BTreeMap<String, Vec<String>>,
    /// Kept as they are: keys of a newer Lodestar.
    #[serde(flatten)]
    pub extra: toml::Table,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(Backdrop);

/// The most `systems` entries read; the rest are left out (a theme can come from anyone).
pub const SYSTEMS: usize = 500;

impl Backdrop {
    pub fn is_empty(&self) -> bool {
        *self == Backdrop::default()
    }

    /// The orders as drawing uses them, read once when the theme loads.
    pub fn orders(&self) -> Orders {
        let mut systems = HashMap::new();
        for (key, names) in self.systems.iter().take(SYSTEMS) {
            let picks = picks(names);
            if let Some(k) = system_key(key).filter(|_| !picks.is_empty()) {
                systems.entry(k).or_insert(picks);
            }
        }
        Orders { order: picks(&self.order), systems }
    }
}

/// A theme's `[backdrop]` as drawing uses it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Orders {
    /// Empty: Lodestar's order (`Pick::DEFAULT`).
    order: Vec<Pick>,
    /// By `system_key`.
    systems: HashMap<&'static str, Vec<Pick>>,
}

impl Orders {
    /// The pictures tried for a game (None: no game): its console's or store's order, else the
    /// theme's, else Lodestar's.
    pub fn of(&self, game: Option<&crate::model::Game>) -> &[Pick] {
        if let Some(own) = game.and_then(|g| game_systems(g).into_iter().flatten().find_map(|k| self.systems.get(k))) {
            return own;
        }
        if self.order.is_empty() { &Pick::DEFAULT } else { &self.order }
    }
}

/// One of the pictures an order can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// The game's own video, when it has one and videos play.
    Video,
    Hero,
    Banner,
    Cover,
    Logo,
    Icon,
    /// Lodestar's picture of the game's console (`{game.consoleart.hero}`).
    Console,
}

impl Pick {
    pub const ALL: [Pick; 7] =
        [Pick::Video, Pick::Hero, Pick::Banner, Pick::Cover, Pick::Logo, Pick::Icon, Pick::Console];

    /// Lodestar's order for a theme that names none: the pictures, then the console's. No
    /// video: a video plays only when the theme or the player asks for it.
    pub const DEFAULT: [Pick; 4] = [Pick::Hero, Pick::Banner, Pick::Cover, Pick::Console];

    pub fn name(self) -> &'static str {
        match self {
            Pick::Video => "video",
            Pick::Hero => "hero",
            Pick::Banner => "banner",
            Pick::Cover => "cover",
            Pick::Logo => "logo",
            Pick::Icon => "icon",
            Pick::Console => "console",
        }
    }

    pub fn parse(name: &str) -> Option<Pick> {
        Pick::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The path entry it stands for.
    pub fn entry(self) -> &'static str {
        match self {
            Pick::Video => "video:{art.video}",
            Pick::Hero => "{art.hero}",
            Pick::Banner => "{art.banner}",
            Pick::Cover => "{art.cover}",
            Pick::Logo => "{art.logo}",
            Pick::Icon => "{art.icon}",
            Pick::Console => "{game.consoleart.hero}",
        }
    }
}

/// The pictures a list names, in order, each once; names Lodestar doesn't know are left out
/// (the creator's Check page names them).
pub fn picks(names: &[String]) -> Vec<Pick> {
    let mut out: Vec<Pick> = Vec::new();
    for s in names.iter().filter_map(|n| Pick::parse(n)) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The key a `systems` entry goes by: Lodestar's platform id for a console (whichever name the
/// theme wrote it by), else a store's key. None: neither.
pub fn system_key(key: &str) -> Option<&'static str> {
    use crate::emulation::platforms;
    let k = key.trim();
    let k = k.strip_prefix("platform:").unwrap_or(k);
    platforms::by_id(k)
        .map(|p| p.id)
        .or_else(|| crate::model::Source::from_key(&k.to_ascii_lowercase()).map(|s| s.key()))
        .or_else(|| platforms::by_folder_name(k).map(|p| p.id))
}

/// The keys a game's order is looked up by, as `system_key` gives them: its console, then its
/// store (a Windows game from Steam goes by "pc_windows", then "steam").
pub fn game_systems(g: &crate::model::Game) -> [Option<&'static str>; 2] {
    use crate::emulation::platforms;
    let console = g
        .emu
        .as_ref()
        .and_then(|e| platforms::by_id(&e.platform))
        .or_else(|| g.platform.as_deref().and_then(platforms::by_name))
        .map(|p| p.id);
    [console, Some(g.source.key())]
}

#[cfg(test)]
mod tests {
    use crate::theme::ThemeFile;
    use crate::theme::model::notes::NoteKind;

    #[test]
    fn backdrop_reads_writes_back_and_names_what_it_cant_use() {
        let text = "[backdrop]\norder = [\"video\", \"hero\", \"fanart\"]\nsystems.ps2 = [\"cover\"]\nsystems.nowhere = [\"hero\"]\n";
        let t = ThemeFile::parse(text).unwrap();
        assert_eq!(t.backdrop.order, ["video", "hero", "fanart"]);
        assert_eq!(t.backdrop.systems["ps2"], ["cover"]);
        let again = ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap();
        assert_eq!(again.backdrop, t.backdrop);
        let all = t.notes();
        let unused = |key: &str| all.iter().any(|n| n.key == key && matches!(n.kind, NoteKind::Unused { .. }));
        assert!(unused("[backdrop] order"), "{all:?}");
        assert!(unused("[backdrop] systems.nowhere"), "{all:?}");
        assert!(!unused("[backdrop] systems.ps2"), "{all:?}");
        // A store by its key in any case, as a console's folder name is.
        assert_eq!(super::system_key("Steam"), Some("steam"));
        assert_eq!(super::system_key("SNES"), super::system_key("snes"));
        // A theme without the section writes none.
        assert!(!ThemeFile::default().to_theme_toml(None).unwrap().contains("backdrop"));
        // A value of the wrong kind is named, and written back as it was.
        let odd = ThemeFile::parse("[backdrop]\norder = \"hero\"\n").unwrap();
        assert!(odd.backdrop.order.is_empty());
        let notes = odd.notes();
        assert!(notes.iter().any(|n| n.key.contains("[backdrop]") && n.key.contains("order")), "{notes:?}");
        assert!(odd.to_theme_toml(None).unwrap().contains("order = \"hero\""));
    }
}
