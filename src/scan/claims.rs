//! Claims: an add-on game that says it is a game another library lists (`"same_as"` in its
//! `list` entry, contract 2), such as "this DLsite game is the one Lutris installed". The other
//! library's row folds into the add-on game's (what the user gave it moves once, see
//! `Db::merge_scan`'s `absorbs`), and what the add-on's entry leaves out comes from the claimed
//! game: how to start it (while that library has it installed), its install folder, missing
//! art and the later last-played time.
//!
//! Library add-ons scan in a pass of their own after the built-in libraries
//! (`app::scan_into_library`), so a claim reaches the built-in pass through the library: the
//! claims the last add-on pass made are kept ([`KV`]), and the built-in pass sets the games they
//! name aside ([`set_aside`]) instead of putting them back in the library. The add-on pass then
//! [`resolve`]s its claims against the built-in games, set aside or listed. A game set aside
//! that nothing claims any more (the add-on dropped the claim, or its game, or failed while
//! other add-ons worked and its games went missing) goes back into the library as before; when
//! the whole add-on pass fails, the add-on games stay as they were and so do their claims.
//!
//! Only switched-on add-ons' claims count: switching the add-on off brings the other library's
//! game back with the next scan. A rescan that leaves the add-ons out (the local libraries
//! only) still keeps their claimed games out, as the add-on games stay.

use crate::model::{SameAs, ScannedGame, Source};
use std::collections::HashSet;

/// Library key-value entry holding the claims of the last add-on pass.
pub const KV: &str = "addons.claims";
/// Library key-value entry holding every game an add-on's claim has folded once (as [`Kept`]).
/// Should that game's row come back (the add-on stopped claiming it for a while) and be claimed
/// again by the same add-on, its playtime is not added a second time (`Db::merge_scan`); and
/// from the second pass on, the add-on game takes that library's hours when they are larger
/// (time played by starting the game there directly).
pub const FOLDED_KV: &str = "addons.claims.folded";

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

/// Remember that the games of `kept` were folded by a claim (see [`FOLDED_KV`]).
pub fn remember_folded(db: &crate::db::Db, kept: &[Kept]) -> anyhow::Result<()> {
    let mut all = load_folded(db);
    let before = all.len();
    for k in kept {
        if !all.contains(k) {
            all.push(k.clone());
        }
    }
    if all.len() == before {
        return Ok(());
    }
    db.kv_set(FOLDED_KV, &serde_json::to_string(&all)?)
}

/// The games claims have folded (see [`FOLDED_KV`]).
pub fn load_folded(db: &crate::db::Db) -> Vec<Kept> {
    db.kv_get(FOLDED_KV).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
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
    /// The library of every listed game a claim took (it leaves that library's count).
    pub claimed: Vec<Source>,
    /// Add-on games whose claimed library didn't scan this time: they keep how they started,
    /// whether installed and the install folder from their stored row ([`keep_stored`]).
    pub waiting: Vec<usize>,
    /// Claims on a game its library no longer lists: the row it left behind folds now. The
    /// caller remembers those whose row exists as folded ([`FOLDED_KV`]).
    pub folded_now: Vec<Kept>,
}

/// Add-on pass: match each add-on game's claim (`same_as`) against the built-in pass's games,
/// those it listed (`listed`) and those it set aside (`aside`). A claimed game leaves `listed`,
/// lends the add-on game what its entry left out, and its row folds into the add-on game's
/// (`absorbs`). A claim on a game the built-in pass doesn't list still folds the row its
/// library left behind (the game was uninstalled there), but only when that library scanned
/// fine (`ok`) and the claim names the library's own id. A claim on a library that didn't
/// scan (it failed, or wasn't part of this scan) keeps the claims it made before (`old`) and
/// waits; one on a library the user switched off (`off`) ends, as the game would be gone
/// with it. The first add-on game that claims a game gets it. `folded`: the games claims folded
/// in earlier passes ([`FOLDED_KV`]), whose library's hours the add-on game now takes.
pub fn resolve(
    addon_games: &mut [ScannedGame],
    listed: &mut Vec<ScannedGame>,
    aside: Vec<ScannedGame>,
    ok: &[Source],
    off: &[Source],
    old: &[Kept],
    folded: &[Kept],
) -> Resolved {
    let mut aside: Vec<Option<ScannedGame>> = aside.into_iter().map(Some).collect();
    let mut taken = vec![false; listed.len()];
    let mut claimed_keys: HashSet<(Source, String)> = HashSet::new();
    let mut out = Resolved::default();
    for (idx, g) in addon_games.iter_mut().enumerate() {
        let Some(claim) = g.same_as.clone() else { continue };
        let Some((addon, _)) = crate::addons::split_source_id(&g.source_id) else { continue };
        let addon = addon.to_string();
        let found = match aside.iter_mut().find(|s| s.as_ref().is_some_and(|c| matches(&claim, c))) {
            Some(slot) => slot.take(),
            None => (0..listed.len()).find(|&i| !taken[i] && matches(&claim, &listed[i])).map(|i| {
                taken[i] = true;
                out.claimed.push(listed[i].source);
                listed[i].clone()
            }),
        };
        match found {
            Some(other) => {
                claimed_keys.insert((other.source, other.source_id.clone()));
                let k = Kept { addon, source: other.source.key().to_string(), id: other.source_id.clone() };
                let hours = folded.contains(&k);
                out.kept.push(k);
                lend(g, other, &claim, hours);
            }
            None if off.contains(&claim.source) => {}
            None if !ok.contains(&claim.source) => {
                let source = claim.source.key();
                for k in old.iter().filter(|k| k.addon == addon && k.source == source) {
                    if !out.kept.contains(k) {
                        out.kept.push(k.clone());
                    }
                }
                out.waiting.push(idx);
            }
            None => {
                let key = (claim.source, claim.id.clone());
                if claim.service.is_none() && !claimed_keys.contains(&key) {
                    out.folded_now.push(Kept { addon, source: claim.source.key().to_string(), id: claim.id.clone() });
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
fn lend(g: &mut ScannedGame, other: ScannedGame, claim: &SameAs, hours: bool) {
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
    a.video = a.video.take().or(other.art.video);
    // The playtime only once the claimed row folded in an earlier pass: its hours moved then,
    // and from now on the library's count (larger when the game was started there directly)
    // replaces the stored one only when it is larger. Lent before that first fold, they would
    // count twice.
    if hours {
        g.playtime_secs = g.playtime_secs.max(other.playtime_secs);
    }
    g.last_played = g.last_played.max(other.last_played);
    g.size_bytes = g.size_bytes.or(other.size_bytes);
    g.platform = g.platform.take().or(other.platform);
    g.source_launch_options = g.source_launch_options.take().or(other.source_launch_options);
    if g.installs.is_empty() {
        g.installs = other.installs;
    }
}

/// An add-on game waiting for its claimed library ([`Resolved::waiting`]) keeps how its
/// stored row starts (unless its entry says how), whether it is installed and its install
/// folder, instead of falling back to what the entry alone says.
pub fn keep_stored(g: &mut ScannedGame, stored: &crate::model::Game) {
    if !g.same_as.as_ref().is_some_and(|c| c.own_launch) {
        g.launch = stored.launch.clone();
        g.installed = stored.installed;
    }
    g.install_dir = g.install_dir.take().or_else(|| stored.install_dir.clone());
    g.size_bytes = g.size_bytes.or(stored.size_bytes);
    g.source_launch_options = g.source_launch_options.take().or_else(|| stored.source_launch_options.clone());
    if g.installs.is_empty() {
        g.installs = stored.installs.clone();
    }
}

#[cfg(test)]
mod tests;
