//! What came with the first list after the player switched it on for a PC can be taken back, for a week. (Later ones
//! bring what the player just did on the other PC.)

use super::*;
use serde::{Deserialize, Serialize};

/// Without a time: nothing has come yet.
pub(in crate::db) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sharing_undo (
        pc INTEGER PRIMARY KEY,
        at INTEGER,
        first TEXT NOT NULL DEFAULT ''
    );";

const A_WEEK: i64 = 7 * 24 * 3600;

#[derive(Default, Serialize, Deserialize)]
struct First {
    /// (The game, [`Field::key`], as it was, as it came.)
    values: Vec<(GameId, String, Kept, Value)>,
    made: Vec<(u64, String)>,
    renamed: Vec<Renamed>,
}

impl First {
    /// Two collections are one now. What the player had put into one of them isn't what came: it stays, and so does the
    /// collection. Whether that is another First.
    fn join(&mut self, j: &Joined) -> bool {
        let came = |id| self.made.iter().any(|m| m.0 == id);
        let (was, into) = (Field::In(j.was).key(), Field::In(j.into).key());
        match (came(j.was), came(j.into)) {
            (true, true) => {
                let both = |v: &(GameId, String, Kept, Value)| v.1 == into && j.games.contains(&v.0);
                let known: HashSet<GameId> = self.values.iter().filter(|v| both(v)).map(|v| v.0).collect();
                self.values.retain(|v| v.1 != was || !known.contains(&v.0));
                self.values.iter_mut().filter(|v| v.1 == was).for_each(|v| v.1.clone_from(&into));
                self.made.retain(|m| m.0 != j.was);
            }
            (true, false) => {
                self.values.retain(|v| v.1 != was);
                self.made.retain(|m| m.0 != j.was);
            }
            (false, true) => {
                self.values.retain(|v| v.1 != into || !j.games.contains(&v.0));
                self.made.retain(|m| m.0 != j.into);
            }
            (false, false) => return false,
        }
        true
    }
}

/// How much that was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Came {
    pub favourites: usize,
    pub collections: usize,
    /// Games with something else that changed.
    pub games: usize,
    /// Collections that only have another name.
    pub names: usize,
}

/// Nothing has come yet since it was switched on for the PC `pc`.
pub(super) fn waits(conn: &Connection, pc: i64) -> Result<bool> {
    Ok(conn.prepare_cached("SELECT 1 FROM sharing_undo WHERE pc = ?1 AND at IS NULL")?.exists([pc])?)
}

/// `changed` came from the PC `pc`: it is kept when it was the first after the switch.
pub(super) fn keep(conn: &Connection, pc: i64, changed: &Changed, colls: &[UserCollection], now: i64) -> Result<()> {
    if changed.is_empty() {
        conn.execute("DELETE FROM sharing_undo WHERE pc = ?1 AND at IS NULL", [pc])?;
        return Ok(());
    }
    if !waits(conn, pc)? {
        return more(conn, pc, changed);
    }
    let values = changed.values.iter().map(|(g, f, was, is)| (*g, f.key(), was.clone(), is.clone())).collect();
    let made = colls.iter().filter(|c| changed.made.contains(&c.id)).map(|c| (c.id, c.name.clone())).collect();
    let first = serde_json::to_string(&First { values, made, renamed: changed.renamed.clone() })?;
    conn.execute("UPDATE sharing_undo SET at = ?2, first = ?3 WHERE pc = ?1", params![pc, now, first])?;
    Ok(())
}

/// A collection that came first goes on: the games that come to it later, and its new name, go with it.
fn more(conn: &Connection, pc: i64, changed: &Changed) -> Result<()> {
    let Some(mut first) = first(conn, pc)? else { return Ok(()) };
    let mut is_more = false;
    for j in &changed.joined {
        is_more |= first.join(j);
    }
    let made: Vec<String> = first.made.iter().map(|m| Field::In(m.0).key()).collect();
    for (game, field, was, is) in changed.values.iter().filter(|v| made.contains(&v.1.key())) {
        is_more = true;
        match first.values.iter_mut().find(|v| v.0 == *game && v.1 == field.key()) {
            Some(v) => v.3 = is.clone(),
            None => first.values.push((*game, field.key(), was.clone(), is.clone())),
        }
    }
    for r in &changed.renamed {
        // (Unless the player gave it another name in between.)
        if let Some(m) = first.made.iter_mut().find(|m| **m == (r.id, r.was.clone())) {
            (m.1, is_more) = (r.is.clone(), true);
        }
    }
    if is_more {
        let first = serde_json::to_string(&first)?;
        conn.execute("UPDATE sharing_undo SET first = ?2 WHERE pc = ?1", params![pc, first])?;
    }
    Ok(())
}

fn first(conn: &Connection, pc: i64) -> Result<Option<First>> {
    let text = "SELECT first FROM sharing_undo WHERE pc = ?1 AND at IS NOT NULL";
    let text: Option<String> = conn.query_row(text, [pc], |r| r.get(0)).optional()?;
    // (One of a newer Lodestar that can't be read can't be undone.)
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

impl Db {
    /// What came first from the PC `pc`, while it can be taken back.
    pub fn came_first(&self, pc: i64, now: i64) -> Result<Option<Came>> {
        self.conn.execute("DELETE FROM sharing_undo WHERE at < ?1", [now - A_WEEK])?;
        let Some(first) = first(&self.conn, pc)? else { return Ok(None) };
        let made: Vec<String> = first.made.iter().map(|m| Field::In(m.0).key()).collect();
        let is_favourite = |v: &&(GameId, String, Kept, Value)| v.3 == Value::Favourite(true);
        let others = first.values.iter().filter(|v| !is_favourite(v) && !made.contains(&v.1));
        Ok(Some(Came {
            favourites: first.values.iter().filter(is_favourite).count(),
            collections: made.len(),
            games: others.map(|v| v.0).collect::<HashSet<_>>().len(),
            names: first.renamed.len(),
        }))
    }

    /// Take it back, and switch it off for that PC. What the player changed since stays. Whether there was anything.
    ///
    /// The values are again as old as they were: switched on once more, they are put together as the first time, and
    /// nothing goes away on the other PC.
    pub fn take_back(&self, pc: i64, now: i64) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        self.settle(&tx, now)?;
        let first = first(&tx, pc)?;
        let is_there = first.is_some();
        let first = first.unwrap_or_default();
        let (known, mut colls) = (known(&tx)?, collections(&tx)?);
        for (game, field, was, is) in &first.values {
            let Some(field) = Field::from_key(field) else { continue };
            if known.get(game).and_then(|v| v.get(&field)).is_none_or(|k| k.value != *is) {
                continue;
            }
            take::give(&tx, *game, &was.value)?;
            if let (Field::In(id), Value::Within(on)) = (field, &was.value) {
                take::put(&mut colls, id, *game, *on);
            }
            write(&tx, *game, field, was)?;
        }
        let shared = shared_collections(&tx)?;
        for (id, name) in &first.made {
            let as_made = |c: &UserCollection| c.id == *id && c.name == *name && c.games.is_empty() && !c.is_smart();
            if colls.iter().any(as_made) {
                colls.retain(|c| c.id != *id);
                // (Not as one the player deleted, which doesn't come back.)
                tx.execute("DELETE FROM sharing_collections WHERE id = ?1", [*id as i64])?;
                tx.execute("DELETE FROM sharing_values WHERE field = ?1", [Field::In(*id).key()])?;
            }
        }
        let is_so = |r: &&Renamed| colls.iter().any(|c| c.id == r.id && c.name == r.is);
        let old = first.renamed.iter().filter(is_so).map(|r| (r.id, r.was.clone())).collect();
        let can = take::can_have(&colls, old);
        for r in first.renamed.iter().filter(|r| can.contains_key(&r.id)) {
            let (mine, known) = (colls.iter_mut().find(|c| c.id == r.id), shared.iter().find(|k| k.id == r.id));
            if let (Some(mine), Some(known)) = (mine, known) {
                mine.name = r.was.clone();
                keep_collection(&tx, &SharedCollection { name: r.was.clone(), at: r.at, ..known.clone() })?;
            }
        }
        if is_there {
            self.kv_set(user::KV, &serde_json::to_string(&colls)?)?;
        }
        tx.execute("DELETE FROM sharing_undo WHERE pc = ?1", [pc])?;
        // (The next time is the first time again.)
        tx.execute("DELETE FROM sharing_met WHERE pc IN (SELECT key FROM sharing_pcs WHERE id = ?1)", [pc])?;
        tx.execute("UPDATE sharing_pcs SET in_step = 0 WHERE id = ?1", [pc])?;
        tx.commit()?;
        Ok(is_there)
    }
}

#[cfg(test)]
mod tests;
