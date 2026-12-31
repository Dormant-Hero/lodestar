//! What another PC has, taken in: the library has the values both agree on afterwards.

use super::*;
use crate::db::played::{self, Played};
use crate::sharing::values::{agree, agree_at_first, in_either};
use serde::{Deserialize, Serialize};

/// A collection of the other PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TheirCollection {
    /// [`SharedCollection::ids`].
    pub ids: Vec<String>,
    pub name: String,
    pub at: i64,
}

/// Which value of a game, as the other PC says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TheirField {
    Its(Field),
    /// Its place in that one of [`Theirs::collections`].
    In(usize),
}

/// … by the games of this library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theirs {
    pub collections: Vec<TheirCollection>,
    pub values: Vec<(GameId, TheirField, Kept)>,
    /// That PC had taken in what this one has.
    pub met: bool,
    /// Names of collections that it knows and doesn't tell of: deleted there, or nothing of them is in sight.
    pub untold: HashSet<String>,
}

/// A collection that has another name now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renamed {
    pub id: u64,
    pub was: String,
    /// [`SharedCollection::at`] of that name.
    pub at: i64,
    pub is: String,
}

/// A collection that is part of another one now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    pub was: u64,
    pub into: u64,
    /// What was in it.
    pub games: Vec<GameId>,
}

/// What is different in the library now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// (The game, what of it, as it was, as it is.)
    pub values: Vec<(GameId, Field, Kept, Value)>,
    /// Collections that weren't here, by their number.
    pub made: Vec<u64>,
    pub renamed: Vec<Renamed>,
    pub joined: Vec<Joined>,
}

impl Changed {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.made.is_empty() && self.renamed.is_empty() && self.joined.is_empty()
    }
}

/// A collection keeps no more names than this.
const MOST_NAMES: usize = 20;
/// With so many here, none is made for another PC.
const MOST_COLLECTIONS: usize = 500;

pub(super) fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The player gave both the same title.
fn called_the_same(k: &SharedCollection, c: &TheirCollection) -> bool {
    same_name(&k.name, &c.name) && k.at != HERE_ONLY && c.at != HERE_ONLY
}

/// The names of both, in the same order on every PC.
fn all_ids(a: &[String], b: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = a.iter().chain(b).cloned().collect();
    ids.sort_unstable();
    ids.dedup();
    ids.truncate(MOST_NAMES);
    ids
}

/// The player's collections while something is taken in.
struct Collections {
    all: Vec<UserCollection>,
    shared: Vec<SharedCollection>,
    /// [`Theirs::untold`].
    untold: HashSet<String>,
    changed: bool,
}

/// Which of these new titles the collections can have: they are looked at together, as two may change titles with each
/// other. (No two have the same one afterwards.)
pub(super) fn can_have(all: &[UserCollection], mut new: BTreeMap<u64, String>) -> BTreeMap<u64, String> {
    loop {
        let title = |c: &UserCollection| new.get(&c.id).unwrap_or(&c.name).trim().to_lowercase();
        let mut has: HashMap<String, usize> = HashMap::new();
        all.iter().for_each(|c| *has.entry(title(c)).or_default() += 1);
        let taken = all.iter().find(|c| new.contains_key(&c.id) && has[&title(c)] > 1).map(|c| c.id);
        let Some(id) = taken else { return new };
        new.remove(&id);
    }
}

impl Collections {
    fn is(&self, c: &TheirCollection, gone: bool) -> Option<u64> {
        let same = |k: &&SharedCollection| k.gone == gone && k.ids.iter().any(|id| c.ids.contains(id));
        self.shared.iter().find(same).map(|k| k.id)
    }

    /// `k` is known there, and not told of: it is none of those that are.
    fn is_untold(&self, k: &SharedCollection) -> bool {
        k.ids.iter().any(|id| self.untold.contains(id))
    }

    /// One of the same name, that isn't one of `others` there. (Two PCs may have had it before they met. What the
    /// player deleted on one of them isn't what has its name there now. Nor is one whose name the player never gave.)
    fn named(&self, c: &TheirCollection, others: &[Option<u64>]) -> Option<u64> {
        let fits = |k: &&SharedCollection| {
            !k.gone && called_the_same(k, c) && !others.contains(&Some(k.id)) && !self.is_untold(k)
        };
        self.shared.iter().find(fits).filter(|_| self.is(c, true).is_none()).map(|k| k.id)
    }

    /// `c` isn't here, and may be: the player didn't delete it, and no smart one has its name.
    fn may_come(&self, c: &TheirCollection) -> bool {
        let taken = self.all.iter().any(|m| m.is_smart() && same_name(&m.name, &c.name));
        self.is(c, true).is_none() && !taken && self.all.len() < MOST_COLLECTIONS
    }

    /// Others here that are one with `id`, going by `c`, which is `id` there: it has their names among the PCs, or `id`
    /// will be called as they are. (Not one that is another of `theirs`: there the player gave both a new name.)
    fn one_with(&self, id: u64, c: &TheirCollection, theirs: &[Option<u64>]) -> Vec<u64> {
        let Some(mine) = self.shared.iter().find(|k| k.id == id) else { return vec![] };
        let renamed = mine.at != HERE_ONLY && (c.at, &c.name) > (mine.at, &mine.name);
        let one = |k: &&SharedCollection| {
            k.ids.iter().any(|i| c.ids.contains(i))
                || renamed && called_the_same(k, c) && !theirs.contains(&Some(k.id)) && !self.is_untold(k)
        };
        self.shared.iter().filter(|k| k.id != id && !k.gone).filter(one).map(|k| k.id).collect()
    }

    /// The collection `other` is part of `id` from now on.
    fn merge(&mut self, conn: &Connection, (other, id): (u64, u64), mine: &mut Values, is: &mut Changed) -> Result<()> {
        let of = |n: u64| self.shared.iter().position(|k| k.id == n);
        let (Some(from), Some(to)) = (of(other), of(id)) else { return Ok(()) };
        let went = self.shared[from].clone();
        self.shared[to].ids = all_ids(&self.shared[to].ids, &went.ids);
        keep_collection(conn, &self.shared[to])?;
        let mut games = vec![];
        for (game, values) in mine.iter_mut() {
            let Some(place) = values.remove(&Field::In(other)).filter(|k| k.value == Value::Within(true)) else {
                continue;
            };
            let was = values.get(&Field::In(id)).cloned();
            let was = was.unwrap_or_else(|| Kept::before(Value::Within(false)));
            let now = in_either(&was, &place);
            write(conn, *game, Field::In(id), &now)?;
            if now.value != was.value {
                put(&mut self.all, id, *game, true);
            }
            games.push(*game);
            values.insert(Field::In(id), now);
        }
        conn.execute("DELETE FROM sharing_values WHERE field = ?1", [Field::In(other).key()])?;
        conn.execute("DELETE FROM sharing_collections WHERE id = ?1", [other as i64])?;
        self.shared.remove(from);
        self.all.retain(|c| c.id != other);
        self.changed = true;
        is.joined.push(Joined { was: other, into: id, games });
        Ok(())
    }

    /// The player gave `id` a later title here than `c`, which it is there.
    fn is_later(&self, id: u64, c: &TheirCollection) -> bool {
        c.at != HERE_ONLY && self.shared.iter().any(|k| k.id == id && (k.at, &k.name) > (c.at, &c.name))
    }

    /// Which of `theirs` give their title to the one they are here (`places`).
    fn titles(&self, theirs: &[TheirCollection], places: &[Option<u64>]) -> HashSet<usize> {
        let mut new: BTreeMap<u64, usize> = BTreeMap::new();
        for (n, c) in theirs.iter().enumerate() {
            let Some(mine) = places[n].and_then(|id| self.shared.iter().find(|k| k.id == id)) else { continue };
            let than = new.get(&mine.id).map_or((mine.at, &mine.name), |o| (theirs[*o].at, &theirs[*o].name));
            if c.at != HERE_ONLY && (c.at, &c.name) > than {
                new.insert(mine.id, n);
            }
        }
        let can = can_have(&self.all, new.iter().map(|(id, n)| (*id, theirs[*n].name.clone())).collect());
        new.into_iter().filter(|(id, _)| can.contains_key(id)).map(|(_, n)| n).collect()
    }

    /// `id` is `c` there: both have all its names, and the later title if it can be had (`title`). The title that went.
    fn join(&mut self, conn: &Connection, id: u64, c: &TheirCollection, title: bool) -> Result<Option<Renamed>> {
        let Some(mine) = self.shared.iter().position(|k| k.id == id) else { return Ok(None) };
        let k = &self.shared[mine];
        let mut next = SharedCollection { ids: all_ids(&k.ids, &c.ids), ..k.clone() };
        if title && (c.at, &c.name) > (k.at, &k.name) {
            (next.name, next.at) = (c.name.clone(), c.at);
        }
        let renamed =
            (next.name != k.name).then(|| Renamed { id, was: k.name.clone(), at: k.at, is: next.name.clone() });
        if next != *k {
            keep_collection(conn, &next)?;
            if let Some(m) = self.all.iter_mut().find(|m| m.id == id && renamed.is_some()) {
                m.name = next.name.clone();
                self.changed = true;
            }
            self.shared[mine] = next;
        }
        Ok(renamed)
    }

    /// `c` is here too from now on. When another one has its name, one that the player deleted there, it is called a
    /// little otherwise here, and only here.
    fn make(&mut self, db: &Db, c: &TheirCollection) -> Result<u64> {
        let id = user::new_id(db, &self.all);
        let name = user::unique_name(&self.all, &c.name, None);
        let at = if name == c.name { c.at } else { HERE_ONLY };
        let new = SharedCollection { id, ids: all_ids(&c.ids, &[]), name: name.clone(), at, gone: false };
        keep_collection(&db.conn, &new)?;
        self.shared.push(new);
        self.all.push(UserCollection { id, name, games: vec![], rule: None });
        self.changed = true;
        Ok(id)
    }
}

/// `game` is in the collection `id`, or isn't. Whether there is such a collection.
pub(super) fn put(all: &mut [UserCollection], id: u64, game: GameId, within: bool) -> bool {
    let Some(c) = all.iter_mut().find(|c| c.id == id && !c.is_smart()) else { return false };
    c.games.retain(|g| *g != game);
    if within {
        c.games.push(game);
    }
    true
}

/// `game` has this value from now on, where the library keeps it. (A place in a collection: [`put`].)
pub(super) fn give(conn: &Connection, game: GameId, value: &Value) -> Result<()> {
    // (Nothing there is no entry, as when the player clears it.)
    let edit = |what: &str, v: Option<rusqlite::types::Value>| -> Result<()> {
        let e = "IIF(json_valid(edits_json), edits_json, '{}')";
        match v {
            Some(v) => conn
                .prepare_cached(&format!("UPDATE games SET edits_json = json_set({e}, '$.{what}', ?2) WHERE id = ?1"))?
                .execute(params![game, v])?,
            None => conn
                .prepare_cached(&format!("UPDATE games SET edits_json = json_remove({e}, '$.{what}') WHERE id = ?1"))?
                .execute([game])?,
        };
        Ok(())
    };
    match value {
        Value::Favourite(on) => {
            conn.prepare_cached("UPDATE games SET favorite = ?2 WHERE id = ?1")?.execute(params![game, on])?;
        }
        Value::Stars(n) => {
            conn.prepare_cached("UPDATE games SET user_rating = ?2 WHERE id = ?1")?.execute(params![game, n])?;
        }
        Value::Tags(t) => {
            let t = serde_json::to_string(t)?;
            conn.prepare_cached("UPDATE games SET tags_json = ?2 WHERE id = ?1")?.execute(params![game, t])?;
        }
        Value::Completion(c) => {
            let c = c.map(serde_json::to_value).transpose()?;
            edit("completion", c.and_then(|c| c.as_str().map(|s| s.to_string().into())))?;
        }
        Value::Score(n) => edit("user_score", n.map(|n| i64::from(n).into()))?,
        Value::Notes(n) => edit("notes", (!n.is_empty()).then(|| n.clone().into()))?,
        Value::Within(_) => {}
    }
    Ok(())
}

impl Db {
    #[cfg(test)]
    pub fn take_steps(&self, from: Option<i64>, theirs: &Theirs, now: i64) -> Result<Changed> {
        Ok(self.take_steps_when(from, theirs, None, now, || true)?.unwrap_or_default().0)
    }

    /// The library and that of another PC agree on `theirs` from now on, and what was `played` there is known. A hidden
    /// game stays as it is. What changed, and whether hours did.
    ///
    /// What the player changed here since the last time counts as changed `now`. `from`: only while that PC has it
    /// switched on here, and what comes first can be taken back ([`Db::take_back`]). `may`: asked with all of it ready
    /// to be written, when there is anything to see of it. None: it may not be now, and nothing is different.
    pub fn take_steps_when(
        &self,
        from: Option<i64>,
        theirs: &Theirs,
        played: Option<(&PublicKey, &Played)>,
        now: i64,
        may: impl FnOnce() -> bool,
    ) -> Result<Option<(Changed, bool)>> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        if let Some(pc) = from
            && !tx.prepare_cached("SELECT 1 FROM sharing_pcs WHERE id = ?1 AND in_step")?.exists([pc])?
        {
            return Ok(Some(Default::default()));
        }
        let key = "SELECT key FROM sharing_pcs WHERE id = ?1";
        let key: Option<String> = tx.query_row(key, [from], |r| r.get(0)).optional()?;
        let new = key.filter(|k| !has_met(&tx, k).unwrap_or(true));
        // (Known to one of the two: this library was put back from an old copy, or that one was.)
        let agree: fn(&Kept, &Kept) -> Kept = if new.is_some() && !theirs.met { agree_at_first } else { agree };
        // What came first can be taken back. Until then no collection becomes part of another one.
        let calm = from.map_or(Ok(true), |pc| undo::waits(&tx, pc).map(|w| !w))?;
        self.settle(&tx, now)?;
        let mut mine = known(&tx)?;
        let mut st = tx.prepare("SELECT id FROM games WHERE NOT hidden")?;
        let shown: HashSet<GameId> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        drop(st);
        let mut colls = Collections {
            all: collections(&tx)?,
            shared: shared_collections(&tx)?,
            untold: theirs.untold.clone(),
            changed: false,
        };
        let mut is = Changed::default();

        // Which collection each of theirs is here; None: it isn't. (By the name only once the others are known: that PC
        // may have given one another name, and its old name to a new one.)
        let mut places: Vec<Option<u64>> = theirs.collections.iter().map(|c| colls.is(c, false)).collect();
        for (n, c) in theirs.collections.iter().enumerate() {
            let Some(id) = places[n] else { continue };
            for other in if calm { colls.one_with(id, c, &places) } else { vec![] } {
                colls.merge(&tx, (other, id), &mut mine, &mut is)?;
                places.iter_mut().filter(|p| **p == Some(other)).for_each(|p| *p = Some(id));
            }
        }
        let titles = colls.titles(&theirs.collections, &places);
        for (n, c) in theirs.collections.iter().enumerate() {
            let Some(id) = places[n] else { continue };
            is.renamed.extend(colls.join(&tx, id, c, titles.contains(&n))?);
        }
        let is_in = |v: &&(GameId, TheirField, Kept)| v.2.value == Value::Within(true) && shown.contains(&v.0);
        let used: Vec<TheirField> = theirs.values.iter().filter(is_in).map(|v| v.1).collect();
        for (n, c) in theirs.collections.iter().enumerate().filter(|(n, _)| places[*n].is_none()).collect::<Vec<_>>() {
            // (Made there while the one that is here, and was called otherwise there, got the same name. Not when that
            // one was called so before, and its later title there can't be had here.)
            let other_name = |(m, p): (usize, &Option<u64>)| {
                let there = &theirs.collections[m];
                p.filter(|id| !same_name(&there.name, &c.name) && colls.is_later(*id, there))
            };
            let called_so: Vec<Option<u64>> =
                places.iter().enumerate().map(other_name).filter(Option::is_some).collect();
            let named = colls.named(c, &places);
            let one = named.or_else(|| colls.named(c, &[]).filter(|id| called_so.contains(&Some(*id))));
            if let Some(id) = one {
                let taken = colls.all.iter().any(|m| m.id != id && same_name(&m.name, &c.name));
                is.renamed.extend(colls.join(&tx, id, c, !taken)?);
                places[n] = Some(id);
            } else if used.contains(&TheirField::In(n)) && colls.may_come(c) {
                // (One without a game that is here is of no use here.)
                let id = colls.make(self, c)?;
                is.made.push(id);
                places[n] = Some(id);
            }
        }

        // (Two of theirs may be one here.)
        let mut said: Vec<(GameId, Field, Kept)> = vec![];
        let mut seen: HashMap<(GameId, u64), usize> = HashMap::new();
        for (game, field, kept) in theirs.values.iter().filter(|v| shown.contains(&v.0)) {
            let field = match field {
                TheirField::Its(f) => *f,
                TheirField::In(n) => {
                    let Some(id) = places.get(*n).copied().flatten() else { continue };
                    if let Some(at) = seen.insert((*game, id), said.len()) {
                        said[at].2 = in_either(&said[at].2, kept);
                        seen.insert((*game, id), at);
                        continue;
                    }
                    Field::In(id)
                }
            };
            said.push((*game, field, kept.clone()));
        }
        for (game, field, kept) in &said {
            let field = *field;
            let values = mine.entry(*game).or_default();
            let was = values.get(&field).cloned();
            let was = was.unwrap_or_else(|| Kept::before(field.nothing()));
            let kept_now = agree(&was, kept);
            // (Two notes that are too long together stay as they are.)
            if kept_now == was || !kept_now.is_short() {
                continue;
            }
            if kept_now.value != was.value {
                give(&tx, *game, &kept_now.value)?;
                if let (Field::In(id), Value::Within(on)) = (field, &kept_now.value) {
                    colls.changed |= put(&mut colls.all, id, *game, *on);
                }
                is.values.push((*game, field, was, kept_now.value.clone()));
            }
            write(&tx, *game, field, &kept_now)?;
            values.insert(field, kept_now);
        }
        if colls.changed {
            self.kv_set(user::KV, &serde_json::to_string(&colls.all)?)?;
        }
        if let Some(pc) = from {
            undo::keep(&tx, pc, &is, &colls.all, now)?;
        }
        if let Some(key) = new {
            tx.execute("INSERT OR IGNORE INTO sharing_met (pc) VALUES (?1)", [key])?;
        }
        let hours = played.map_or(Ok(false), |(pc, all)| played::take(&tx, pc, all))?;
        if (hours || !is.is_empty()) && !may() {
            return Ok(None);
        }
        tx.commit()?;
        Ok(Some((is, hours)))
    }
}
