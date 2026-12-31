//! What a PC says of its library to another one of the player's, so that both have the same favourites, collections and
//! the like ([`values`](super::values)): every game with what the player gave it, and the collections.
//!
//! All of it is said each time something changed, not only the changes: a library that was put back from an old copy
//! needs nothing special then. Unchanged, it is one short message (`service::steps`).
//!
//! Nothing that comes is trusted. What isn't as this Lodestar would write it is left out, and so is what it doesn't
//! know: a newer one may say more.

use super::games::{Match, Told, matches, tell};
use super::identity::PublicKey;
use super::values::{Kept, Value};
use crate::db::paired::source_id;
use crate::db::played::Played;
use crate::db::steps::{Field, HERE_ONLY, SharedCollection, TheirCollection, TheirField, Theirs, Values};
use crate::model::{Counted, Game, GameId, Source, now_unix};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// One entry of the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
// (Nearly all are games.)
#[allow(clippy::large_enum_variant)]
pub enum Part {
    /// A collection. The first is number 0 for [`OfGame::within`].
    Collection {
        ids: Vec<String>,
        name: String,
        at: i64,
    },
    Game(OfGame),
    /// What the PC that is asking has was taken in here before.
    Met,
    /// Collections that aren't told of: they were deleted here, or nothing of them is in sight.
    Untold {
        ids: Vec<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OfGame {
    pub told: Told,
    /// It is only listed there: this game of the PC that is asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yours: Option<GameId>,
    /// (Each a [`Kept`], read one by one.)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<serde_json::Value>,
    /// Its place in the collections: which, and a [`Kept`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub within: Vec<(usize, serde_json::Value)>,
    /// What that PC counted itself, a [`Counted`]. (What it heard from others, those say.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played: Option<serde_json::Value>,
}

/// The limits of what is said and believed.
const MOST_COLLECTIONS: usize = 500;
const MOST_IDS: usize = 20;
const MOST_UNTOLD: usize = 5000;
const LONGEST_NAME: usize = 200;
/// No clock is that wrong (the year 36812), and there is room for a later change.
const LATEST: i64 = 1 << 40;

/// Text as a player writes it: nothing that turns other text around or hides in it. (`lines`: notes. They may be
/// copied from a page, with its places to break a word. In a name those would only make two look the same.)
fn plain(text: &str, lines: bool) -> bool {
    let odd = |c: char| {
        c.is_control() && !(lines && matches!(c, '\n' | '\r' | '\t'))
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e0fff}')
            || !lines
                && matches!(
                    c,
                    '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{fff0}'..='\u{fffb}'
                )
    };
    !text.chars().any(odd)
}

fn short_name(name: &str) -> bool {
    plain(name, false) && !name.trim().is_empty() && name.chars().count() <= LONGEST_NAME
}

/// Whether both PCs can have this as it is. (Cut short on one of them, they would never agree.)
fn fits(k: &Kept) -> bool {
    let value = match &k.value {
        Value::Stars(n) => n.is_none_or(|n| n <= 5),
        Value::Score(n) => n.is_none_or(|n| n <= 100),
        Value::Tags(t) => t.iter().all(|t| short_name(t)),
        Value::Notes(n) => plain(n, true),
        Value::Favourite(_) | Value::Within(_) | Value::Completion(_) => true,
    };
    value && k.is_short() && k.fits() && (0..=LATEST).contains(&k.at)
}

/// The collections where nothing is in sight: all that is in them is hidden, or none of the `games`.
fn hidden_ones(games: &[Game], values: &Values) -> HashSet<u64> {
    let shown: HashSet<GameId> = games.iter().filter(|g| !g.hidden).map(|g| g.id).collect();
    let (mut seen, mut unseen) = (HashSet::new(), HashSet::new());
    for (game, values) in values {
        for (field, _) in values.iter().filter(|(_, k)| k.value == Value::Within(true)) {
            if let Field::In(id) = field {
                if shown.contains(game) { &mut seen } else { &mut unseen }.insert(*id);
            }
        }
    }
    unseen.difference(&seen).copied().collect()
}

/// What the PC `to` hears. Of a hidden game nothing, nor of a collection that only has such.
pub fn say(games: &[Game], values: &Values, collections: &[SharedCollection], to: &PublicKey) -> Vec<Part> {
    let hidden = hidden_ones(games, values);
    let told = collections.iter().filter(|c| !c.gone && !hidden.contains(&c.id) && short_name(&c.name));
    let told = told.take(MOST_COLLECTIONS);
    let told: Vec<&SharedCollection> = told.collect();
    let number: HashMap<u64, usize> = told.iter().enumerate().map(|(n, c)| (c.id, n)).collect();
    let mut parts: Vec<Part> =
        told.iter().map(|c| Part::Collection { ids: c.ids.clone(), name: c.name.clone(), at: c.at }).collect();
    let untold = collections.iter().rev().filter(|c| !number.contains_key(&c.id)).flat_map(|c| c.ids.clone());
    let untold: Vec<String> = untold.take(MOST_UNTOLD).collect();
    // (Each part goes in one message.)
    parts.extend(untold.chunks(500).map(|ids| Part::Untold { ids: ids.to_vec() }));
    let its = source_id(to, 0);
    let its = its.trim_end_matches('0');
    for g in games.iter().filter(|g| !g.hidden) {
        let (told, yours) = match tell(g) {
            Some(told) => (told, None),
            // (Another PC's hears it itself.)
            None => match g.source_id.strip_prefix(its).filter(|_| g.source == Source::Paired).map(str::parse) {
                Some(Ok(id)) => (bare(g), Some(id)),
                _ => continue,
            },
        };
        let played = Some(counted(g)).filter(|c| yours.is_none() && (c.secs > 0 || c.last.is_some()));
        let played = played.and_then(|c| serde_json::to_value(c).ok());
        let mut of = OfGame { told, yours, values: vec![], within: vec![], played };
        for (field, kept) in values.get(&g.id).into_iter().flatten().filter(|(_, k)| fits(k)) {
            let Ok(kept) = serde_json::to_value(kept) else { continue };
            match field {
                Field::In(id) => of.within.extend(number.get(id).map(|n| (*n, kept))),
                _ => of.values.push(kept),
            }
        }
        // (Its game is known by the number. Without anything there is nothing to say.)
        if yours.is_none() || !of.values.is_empty() || !of.within.is_empty() {
            parts.push(Part::Game(of));
        }
    }
    parts
}

fn counted(g: &Game) -> Counted {
    let counter = g.counter().map(Into::into);
    Counted { secs: g.playtime_secs, count: g.play_count, last: g.last_played, counter, added: g.added }
}

/// No game was played before the year 2000, nor more than all the time since.
const FIRST: i64 = 946_684_800;

fn may_be(c: &Counted, now: i64) -> bool {
    c.secs <= (now - FIRST).max(0) as u64 && c.count <= 10_000_000 && c.counter.as_ref().is_none_or(|c| short_name(c))
}

/// … with a day that can be. (By a clock that is wrong, the hours are no less played.)
fn dated(c: Counted, now: i64) -> Counted {
    let last = c.last.filter(|t| *t >= FIRST).map(|t| if t > now + 24 * 3600 { now } else { t });
    Counted { last, ..c }
}

/// A listed game: the other PC knows it better.
fn bare(g: &Game) -> Told {
    let (name, source) = (g.name.clone(), g.source.key().to_string());
    Told { id: g.id, name, source, store_id: None, installed: false, version: None, rom: None }
}

/// The library here, for [`hear`].
pub struct Here<'a> {
    pub games: &'a [Game],
    /// The PC that says it.
    pub from: &'a PublicKey,
    /// Games here that are one of its games, or none, by the player's word.
    pub picked: &'a [(GameId, Option<GameId>)],
}

#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    pub theirs: Theirs,
    /// What that PC counted.
    pub played: Played,
}

/// A name of a collection among the PCs.
#[allow(clippy::ptr_arg)]
fn is_id(id: &String) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What a PC said, by the games of this library. A game that isn't here, or only may be, is left out.
pub fn hear(parts: &[Part], here: &Here) -> Heard {
    let (mut theirs, mut played) = (Theirs::default(), Played::default());
    // (Those that are left out keep their number.)
    let mut place: Vec<Option<usize>> = vec![];
    let mut games: Vec<&OfGame> = vec![];
    for p in parts {
        match p {
            Part::Collection { ids, name, at } => {
                let fits = theirs.collections.len() < MOST_COLLECTIONS
                    && short_name(name)
                    && (HERE_ONLY..=LATEST).contains(at)
                    && (1..=MOST_IDS).contains(&ids.len())
                    && ids.iter().all(is_id);
                place.push(fits.then_some(theirs.collections.len()));
                if fits {
                    let name = name.trim().to_string();
                    theirs.collections.push(TheirCollection { ids: ids.clone(), name, at: *at });
                }
            }
            Part::Game(g) => games.push(g),
            Part::Met => theirs.met = true,
            Part::Untold { ids } => {
                let room = MOST_UNTOLD.saturating_sub(theirs.untold.len());
                theirs.untold.extend(ids.iter().filter(|i| is_id(i)).take(room).cloned());
            }
            Part::Unknown => {}
        }
    }
    let is = which(&games, here);
    let mut heard = HashSet::new();
    played.told = games.iter().map(|g| g.told.id).collect();
    for g in games {
        let Some(id) = is.get(&g.told.id).copied().filter(|id| heard.insert(*id)) else { continue };
        let read = |v: &serde_json::Value| serde_json::from_value::<Kept>(v.clone()).ok().filter(fits);
        let mut values: BTreeMap<Field, Kept> = BTreeMap::new();
        for kept in g.values.iter().filter_map(read) {
            if let Some(field) = Field::of(&kept.value) {
                values.entry(field).or_insert(kept);
            }
        }
        theirs.values.extend(values.into_iter().map(|(f, k)| (id, TheirField::Its(f), k)));
        let mut within: BTreeMap<usize, Kept> = BTreeMap::new();
        for (n, kept) in &g.within {
            let kept = read(kept).filter(|k| matches!(k.value, Value::Within(_)));
            if let (Some(n), Some(kept)) = (place.get(*n).copied().flatten(), kept) {
                within.entry(n).or_insert(kept);
            }
        }
        theirs.values.extend(within.into_iter().map(|(n, k)| (id, TheirField::In(n), k)));
        let count = g.played.as_ref().and_then(|p| serde_json::from_value::<Counted>(p.clone()).ok());
        let now = now_unix();
        played.games.extend(count.filter(|c| may_be(c, now)).map(|c| (id, g.told.id, dated(c, now))));
    }
    Heard { theirs, played }
}

/// Which game here each of theirs is, by its number there.
fn which(games: &[&OfGame], here: &Here) -> HashMap<GameId, GameId> {
    let mut is: HashMap<GameId, GameId> = HashMap::new();
    let mut taken: HashSet<GameId> = HashSet::new();
    let mut put = |theirs: GameId, id: GameId| {
        if !is.contains_key(&theirs) && taken.insert(id) {
            is.insert(theirs, id);
        }
    };
    // For sure: what is only listed on one of the two.
    let own: HashSet<GameId> = here.games.iter().filter(|g| g.source != Source::Paired).map(|g| g.id).collect();
    for g in games {
        if let Some(id) = g.yours.filter(|id| own.contains(id)) {
            put(g.told.id, id);
        }
    }
    let listed: HashMap<&str, GameId> =
        here.games.iter().filter(|g| g.source == Source::Paired).map(|g| (g.source_id.as_str(), g.id)).collect();
    let real: Vec<&&OfGame> = games.iter().filter(|g| g.yours.is_none()).collect();
    for g in &real {
        if let Some(id) = listed.get(source_id(here.from, g.told.id).as_str()) {
            put(g.told.id, *id);
        }
    }
    // By the player's word, else where there is no doubt.
    for (id, theirs) in here.picked {
        if let Some(theirs) = theirs.filter(|t| real.iter().any(|g| g.told.id == *t)) {
            put(theirs, *id);
        }
    }
    let picked: HashSet<GameId> = here.picked.iter().map(|p| p.0).collect();
    let mine: Vec<Told> = here.games.iter().filter_map(tell).collect();
    let there: Vec<Told> = real.iter().map(|g| g.told.clone()).collect();
    let found = matches(&mine, &there).into_iter().filter(|(id, _)| !picked.contains(id));
    // (Saves are kept apart by the version. A favourite isn't, unless two here could be it.)
    let mut other_version: HashMap<GameId, Vec<GameId>> = HashMap::new();
    for (id, found) in found {
        match found {
            Match::Same(theirs) => put(theirs, id),
            Match::OtherVersion(theirs) => other_version.entry(theirs).or_default().push(id),
            _ => {}
        }
    }
    for (theirs, ids) in other_version {
        if let [id] = ids[..] {
            put(theirs, id);
        }
    }
    is
}

#[cfg(test)]
mod tests;
