//! Claims: an add-on game that says it is a game another library lists (`"same_as"` in its
//! `list` entry, contract 2), such as "this DLsite game is the one Lutris installed". The other
//! library's row folds into the add-on game's (what the user gave it moves once, see
//! `Db::merge_scan`'s `absorbs`), and what the add-on's entry leaves out comes from the claimed
//! game: how to start it (while that library has it installed), its install folder, missing
//! art, the larger playtime and the later last-played time.
//!
//! Library add-ons scan in a pass of their own after the built-in libraries
//! (`app::scan_into_library`), so a claim reaches the built-in pass through the library: the
//! claims the last add-on pass made are kept ([`KV`]), and the built-in pass sets the games they
//! name aside ([`set_aside`]) instead of putting them back in the library. The add-on pass then
//! [`resolve`]s its claims against the built-in games, set aside or listed. A game set aside
//! that nothing claims any more (the add-on dropped the claim, or its game) goes back into the
//! library as before; one whose add-on pass failed stays aside, as the add-on's games stay.
//!
//! Only switched-on add-ons' claims count: switching the add-on off brings the other library's
//! game back with the next scan. A rescan that leaves the add-ons out (the local libraries
//! only) still keeps their claimed games out, as the add-on games stay.

use crate::model::{SameAs, ScannedGame, Source};
use std::collections::HashSet;

/// Library key-value entry holding the claims of the last add-on pass.
pub const KV: &str = "addons.claims";

/// A claim the last add-on pass made: add-on `addon` holds the game `id` of library `source`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    pub addon: String,
    pub source: String,
    pub id: String,
}

/// The claims kept in the library (none when the entry is missing or unreadable).
pub fn load(db: &crate::db::Db) -> Vec<Kept> {
    db.kv_get(KV).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Keep this add-on pass's claims for the next built-in pass.
pub fn save(db: &crate::db::Db, kept: &[Kept]) -> anyhow::Result<()> {
    if kept.is_empty() {
        return db.kv_delete(KV);
    }
    db.kv_set(KV, &serde_json::to_string(kept)?)
}

/// Built-in pass: take out of `games` the ones a switched-on add-on (`enabled`) claimed in the
/// last add-on pass, and return them.
pub fn set_aside(games: &mut Vec<ScannedGame>, kept: &[Kept], enabled: &[String]) -> Vec<ScannedGame> {
    let claimed: HashSet<(&str, &str)> =
        kept.iter().filter(|k| enabled.contains(&k.addon)).map(|k| (k.source.as_str(), k.id.as_str())).collect();
    if claimed.is_empty() {
        return vec![];
    }
    let (aside, keep): (Vec<ScannedGame>, Vec<ScannedGame>) =
        std::mem::take(games).into_iter().partition(|g| claimed.contains(&(g.source.key(), g.source_id.as_str())));
    *games = keep;
    aside
}

/// What [`resolve`] did.
#[derive(Debug, Default)]
pub struct Resolved {
    /// The claims to keep for the next built-in pass.
    pub kept: Vec<Kept>,
    /// Games set aside that nothing claims now: they go back into the library.
    pub leftovers: Vec<ScannedGame>,
    /// The library of every game a claim took (listed or set aside).
    pub claimed: Vec<Source>,
}

/// Add-on pass: match each add-on game's claim (`same_as`) against the built-in pass's games,
/// those it listed (`listed`) and those it set aside (`aside`). A claimed game leaves `listed`,
/// lends the add-on game what its entry left out, and its row folds into the add-on game's
/// (`absorbs`). A claim on a game the built-in pass doesn't list still folds the row its
/// library left behind (the game was uninstalled there), but only when that library scanned
/// fine (`ok`) and the claim names the library's own id. The first add-on game that claims a
/// game gets it.
pub fn resolve(
    addon_games: &mut [ScannedGame],
    listed: &mut Vec<ScannedGame>,
    aside: Vec<ScannedGame>,
    ok: &[Source],
) -> Resolved {
    let mut aside: Vec<Option<ScannedGame>> = aside.into_iter().map(Some).collect();
    let mut taken = vec![false; listed.len()];
    let mut claimed_keys: HashSet<(Source, String)> = HashSet::new();
    let mut out = Resolved::default();
    for g in addon_games.iter_mut() {
        let Some(claim) = g.same_as.clone() else { continue };
        let Some((addon, _)) = crate::addons::split_source_id(&g.source_id) else { continue };
        let addon = addon.to_string();
        let found = match aside.iter_mut().find(|s| s.as_ref().is_some_and(|c| matches(&claim, c))) {
            Some(slot) => slot.take(),
            None => (0..listed.len()).find(|&i| !taken[i] && matches(&claim, &listed[i])).map(|i| {
                taken[i] = true;
                listed[i].clone()
            }),
        };
        match found {
            Some(other) => {
                claimed_keys.insert((other.source, other.source_id.clone()));
                out.kept.push(Kept { addon, source: other.source.key().to_string(), id: other.source_id.clone() });
                out.claimed.push(other.source);
                lend(g, other, &claim);
            }
            None => {
                let key = (claim.source, claim.id.clone());
                if claim.service.is_none() && ok.contains(&claim.source) && !claimed_keys.contains(&key) {
                    claimed_keys.insert(key.clone());
                    g.absorbs.push(key);
                }
            }
        }
    }
    let mut i = 0;
    listed.retain(|_| {
        i += 1;
        !taken[i - 1]
    });
    out.leftovers = aside.into_iter().flatten().collect();
    out
}

/// Does `claim` name game `c`? Its library, and its own id there or (with a `service`) the id
/// of the store that library installed it from.
fn matches(claim: &SameAs, c: &ScannedGame) -> bool {
    c.source == claim.source
        && match &claim.service {
            None => c.source_id == claim.id,
            Some(s) => c.service.as_ref().is_some_and(|(cs, cid)| cs == s && *cid == claim.id),
        }
}

/// The add-on game `g` takes the place of `other`: `other`'s row (and the rows it takes over)
/// fold into `g`'s, and `g` fills what its entry left out from `other`.
fn lend(g: &mut ScannedGame, other: ScannedGame, claim: &SameAs) {
    g.absorbs.push((other.source, other.source_id.clone()));
    g.absorbs.extend(other.absorbs);
    // The game is installed through the other library: start it that way, unless the add-on
    // said how.
    if !claim.own_launch && other.installed && other.launch.is_some() {
        g.launch = other.launch;
        g.installed = true;
    }
    g.installed |= other.installed;
    g.install_dir = g.install_dir.take().or(other.install_dir);
    let a = &mut g.art;
    a.cover = a.cover.take().or(other.art.cover);
    a.hero = a.hero.take().or(other.art.hero);
    a.logo = a.logo.take().or(other.art.logo);
    a.icon = a.icon.take().or(other.art.icon);
    a.banner = a.banner.take().or(other.art.banner);
    g.playtime_secs = g.playtime_secs.max(other.playtime_secs);
    g.last_played = g.last_played.max(other.last_played);
    g.size_bytes = g.size_bytes.or(other.size_bytes);
    g.platform = g.platform.take().or(other.platform);
    g.source_launch_options = g.source_launch_options.take().or(other.source_launch_options);
    if g.installs.is_empty() {
        g.installs = other.installs;
    }
}

#[cfg(test)]
mod tests;
