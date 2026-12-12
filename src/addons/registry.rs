//! What the rest of Lodestar knows about installed add-ons without holding an
//! [`AddonManager`](super::AddonManager): every add-on's source label, icon and capabilities,
//! published by `AddonManager::refresh` and read by the UI, the scanner's games and (later) the
//! theme renderer. Also where an add-on game's label and icon are resolved:
//!
//! - [`source_label`]: the label stored on the game's row at scan time (so a removed add-on's
//!   games still read "DLsite"), else the registry's (a library scanned before 0.18.10), else None
//!   (`Source::Addon.display()`, "Add-on").
//! - [`source_group_key`]: `addon:<addon id>`, one entry per add-on in Group by Source and the
//!   Sources filter.
//! - [`source_icon_path`]: the add-on's icon file, for the grid, list, details, filter and
//!   controller (and the planned `{art.sourceicon}` theme binding).
//!
//! Labels and keys are handed out as `&'static str` through a small intern table, so the
//! `Game::source_name` / `source_group_key` contract (`&'static str`, `Copy` keys in the
//! explorer) stays as it is. The table only ever holds the distinct labels and ids of add-ons
//! seen in this process: a few short strings.

use super::AddonInfo;
use crate::model::{Game, Source};
use parking_lot::RwLock;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

/// One installed add-on as the UI sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registered {
    /// The add-on's name (card title).
    pub name: String,
    /// The source label of its games.
    pub label: String,
    pub icon_path: Option<PathBuf>,
    pub capabilities: Vec<String>,
    /// Its games get Install / Uninstall (`install` capability or a contract 1 library add-on).
    pub offers_install: bool,
    /// Loaded with an error (broken manifest, contract too new): never run.
    pub broken: bool,
}

/// Per add-ons folder (the app has one; tests have one each), by add-on id.
static REGISTRY: RwLock<BTreeMap<PathBuf, BTreeMap<String, Registered>>> = RwLock::new(BTreeMap::new());
/// Labels of add-ons whose games are in the library but which aren't installed any more,
/// learnt from the games' rows (`source_label`), so the Sources filter can still name them.
static REMEMBERED: RwLock<BTreeMap<String, &'static str>> = RwLock::new(BTreeMap::new());
static INTERNED: RwLock<Option<HashSet<&'static str>>> = RwLock::new(None);

/// Replace what the registry holds for the add-ons folder `dir` (every `AddonManager::refresh`).
pub(super) fn publish(dir: &std::path::Path, infos: &[AddonInfo]) {
    let map: BTreeMap<String, Registered> = infos
        .iter()
        .map(|a| {
            let m = &a.manifest;
            (
                m.id.clone(),
                Registered {
                    name: m.name.clone(),
                    label: m.label().to_string(),
                    icon_path: a.icon_path.clone(),
                    capabilities: m.capabilities.clone(),
                    offers_install: m.offers_install(),
                    broken: a.error.is_some(),
                },
            )
        })
        .collect();
    REGISTRY.write().insert(dir.to_path_buf(), map);
}

/// The add-on `id` as last published (None: not installed).
pub fn registered(id: &str) -> Option<Registered> {
    REGISTRY.read().values().find_map(|m| m.get(id).cloned())
}

/// `s` as a string that lives for the rest of the process (one copy per distinct text).
pub fn intern(s: &str) -> &'static str {
    if let Some(set) = INTERNED.read().as_ref()
        && let Some(hit) = set.get(s)
    {
        return hit;
    }
    let mut w = INTERNED.write();
    let set = w.get_or_insert_with(HashSet::new);
    if let Some(hit) = set.get(s) {
        return hit;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

/// The add-on id of an add-on game.
pub fn addon_of(g: &Game) -> Option<&str> {
    (g.source == Source::Addon).then(|| super::split_source_id(&g.source_id).map(|(a, _)| a)).flatten()
}

/// The source label of an add-on game ("DLsite"): its row's label, else its add-on's current
/// one. None for other games, and for an add-on game of an add-on that is gone before 0.18.10
/// stored labels.
pub fn source_label(g: &Game) -> Option<&'static str> {
    let addon = addon_of(g)?;
    // A row scanned before labels were filtered may still hold hidden characters.
    let row = g.source_label.as_deref().map(super::manifest::visible_text);
    if let Some(l) = row.as_deref().filter(|l| !l.is_empty()) {
        let l = intern(l);
        if REMEMBERED.read().get(addon) != Some(&l) {
            REMEMBERED.write().insert(addon.to_string(), l);
        }
        return Some(l);
    }
    label_of_addon(addon)
}

/// The label of add-on `addon`: the installed add-on's, else one its games' rows carried.
fn label_of_addon(addon: &str) -> Option<&'static str> {
    if let Some(r) = registered(addon) {
        return Some(intern(&r.label));
    }
    REMEMBERED.read().get(addon).copied()
}

/// The grouping key of an add-on game: `addon:<addon id>`; "addon" when its id can't be read.
pub fn source_group_key(g: &Game) -> &'static str {
    match addon_of(g) {
        Some(a) => intern(&format!("addon:{a}")),
        None => Source::Addon.key(),
    }
}

/// The label for a Sources entry `addon:<id>` (a saved filter, the explorer's rows); the id
/// itself when nothing names the add-on any more.
pub fn group_label(key: &str) -> Option<&'static str> {
    Some(addon_label(key.strip_prefix("addon:")?))
}

/// The name of add-on `addon`'s games' source: its label ([`label_of_addon`]), else its id.
pub fn addon_label(addon: &str) -> &'static str {
    label_of_addon(addon).unwrap_or_else(|| intern(addon))
}

/// Does Sources entry `key` hold game `g`? Its group key, or the plain "addon" that a smart
/// collection or a saved filter of an older Lodestar may name: every add-on's games, as then.
pub fn source_key_matches(key: &str, g: &Game) -> bool {
    g.source_group_key() == key || (key == Source::Addon.key() && g.source == Source::Addon)
}

/// Is `key` a Sources entry of an add-on?
pub fn is_group_key(key: &str) -> bool {
    key.strip_prefix("addon:").is_some_and(super::manifest::valid_id)
}

/// The icon file of an add-on game's add-on, when it has one that passed its checks.
pub fn source_icon_path(g: &Game) -> Option<PathBuf> {
    icon_of_group(addon_of(g)?)
}

/// The icon of add-on `addon`.
pub fn icon_of_group(addon: &str) -> Option<PathBuf> {
    registered(addon)?.icon_path
}

/// The icon for a Sources entry `addon:<id>`.
pub fn group_icon(key: &str) -> Option<PathBuf> {
    icon_of_group(key.strip_prefix("addon:")?)
}
