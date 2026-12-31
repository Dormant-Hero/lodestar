//! What this library knows of each value it keeps the same with the player's other PCs (`sharing::values`): when it was
//! changed. The values themselves stay where they are: an older Lodestar, or a player without a second PC, sees nothing
//! of this.
//!
//! Nothing here is told when the player changes something. [`Db::settle_steps`] compares the library with what is known
//! and gives each change its time, also to those made with an older Lodestar.

use super::Db;
use crate::library::user::{self, UserCollection};
use crate::model::{CompletionStatus, GameId};
use crate::sharing::identity::PublicKey;
use crate::sharing::values::{Kept, Value};
use anyhow::Result;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sharing_values (
        game INTEGER NOT NULL,
        field TEXT NOT NULL,
        value TEXT NOT NULL,
        at INTEGER NOT NULL,
        after TEXT NOT NULL DEFAULT '[]',
        PRIMARY KEY (game, field)
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS sharing_collections (
        id INTEGER PRIMARY KEY,
        ids TEXT NOT NULL,
        name TEXT NOT NULL,
        at INTEGER NOT NULL,
        gone INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS sharing_met (pc TEXT PRIMARY KEY);";

/// Whether this library was looked at before (kv): what is found the first time is from before anything was shared.
const LOOKED: &str = "sharing_steps";

/// [`SharedCollection::at`] of a name that the player didn't give: another collection here has the one they gave. It is
/// older than any other, and no two collections are one because of it.
pub const HERE_ONLY: i64 = -1;

/// Which value of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Favourite,
    Completion,
    Stars,
    Score,
    Tags,
    Notes,
    /// Its place in the collection of this number here.
    In(u64),
}

impl Field {
    /// Those a game always has.
    const ALL: [Field; 6] =
        [Field::Favourite, Field::Completion, Field::Stars, Field::Score, Field::Tags, Field::Notes];

    fn key(self) -> String {
        match self {
            Field::Favourite => "favourite".into(),
            Field::Completion => "completion".into(),
            Field::Stars => "stars".into(),
            Field::Score => "score".into(),
            Field::Tags => "tags".into(),
            Field::Notes => "notes".into(),
            Field::In(id) => format!("in:{id}"),
        }
    }

    fn from_key(s: &str) -> Option<Field> {
        let of = Field::ALL.into_iter().find(|f| f.key() == s);
        of.or_else(|| s.strip_prefix("in:")?.parse().ok().map(Field::In))
    }

    /// Which one has this value. (A place in a collection doesn't say in which.)
    pub fn of(value: &Value) -> Option<Field> {
        match value {
            Value::Favourite(_) => Some(Field::Favourite),
            Value::Completion(_) => Some(Field::Completion),
            Value::Stars(_) => Some(Field::Stars),
            Value::Score(_) => Some(Field::Score),
            Value::Tags(_) => Some(Field::Tags),
            Value::Notes(_) => Some(Field::Notes),
            Value::Within(_) => None,
        }
    }

    /// Of a game the player did nothing with.
    fn nothing(self) -> Value {
        match self {
            Field::Favourite => Value::Favourite(false),
            Field::Completion => Value::Completion(None),
            Field::Stars => Value::Stars(None),
            Field::Score => Value::Score(None),
            Field::Tags => Value::Tags(vec![]),
            Field::Notes => Value::Notes(String::new()),
            Field::In(_) => Value::Within(false),
        }
    }
}

/// The values of each game that has any.
pub type Values = BTreeMap<GameId, BTreeMap<Field, Kept>>;

/// A collection as the PCs know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedCollection {
    /// Its number here.
    pub id: u64,
    /// Its names among the PCs: more than one when two PCs had the same collection before they met.
    pub ids: Vec<String>,
    pub name: String,
    /// When it was given this name; [`HERE_ONLY`]: Lodestar called it so.
    pub at: i64,
    /// The player deleted it here. It isn't told of, and doesn't come back.
    pub gone: bool,
}

/// What the library has now.
fn found(conn: &Connection, colls: &[UserCollection]) -> Result<HashMap<GameId, BTreeMap<Field, Value>>> {
    let mut all = HashMap::new();
    let mut st = conn.prepare(
        "SELECT id, favorite, user_rating, tags_json, e ->> 'completion', e ->> 'user_score', e ->> 'notes'
         FROM (SELECT *, IIF(json_valid(edits_json), edits_json, '{}') e FROM games)",
    )?;
    // (What isn't of the kind it should be was written by another version: it counts as nothing.)
    let small = |r: &Row, i| Ok::<_, rusqlite::Error>(r.get::<_, Option<i64>>(i).unwrap_or(None));
    let text = |r: &Row, i| Ok::<_, rusqlite::Error>(r.get::<_, Option<String>>(i).unwrap_or(None).unwrap_or_default());
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let status: Option<CompletionStatus> = serde_json::from_value(text(r, 4)?.into()).ok();
        let of = |n: Option<i64>, most: u8| n.and_then(|n| u8::try_from(n).ok()).filter(|n| *n <= most);
        let values = [
            (Field::Favourite, Value::Favourite(r.get::<_, i64>(1)? != 0)),
            (Field::Completion, Value::Completion(status)),
            (Field::Stars, Value::Stars(of(small(r, 2)?, 5))),
            (Field::Score, Value::Score(of(small(r, 5)?, 100))),
            (Field::Tags, Value::Tags(serde_json::from_str(&text(r, 3)?).unwrap_or_default())),
            (Field::Notes, Value::Notes(text(r, 6)?)),
        ];
        all.insert(r.get(0)?, BTreeMap::from(values));
    }
    for c in colls.iter().filter(|c| !c.is_smart()) {
        for g in &c.games {
            if let Some(values) = all.get_mut(g) {
                values.insert(Field::In(c.id), Value::Within(true));
            }
        }
    }
    Ok(all)
}

fn known(conn: &Connection) -> Result<Values> {
    let mut st = conn.prepare("SELECT game, field, value, at, after FROM sharing_values")?;
    let mut rows = st.query([])?;
    let mut all = Values::new();
    while let Some(r) = rows.next()? {
        // (A newer Lodestar's field stays in the table.)
        let Some(field) = Field::from_key(&r.get::<_, String>(1)?) else { continue };
        let Ok(value) = serde_json::from_str(&r.get::<_, String>(2)?) else { continue };
        let after = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
        all.entry(r.get(0)?).or_default().insert(field, Kept { value, at: r.get(3)?, after });
    }
    Ok(all)
}

fn write(conn: &Connection, game: GameId, field: Field, k: &Kept) -> Result<()> {
    let mut st = conn.prepare_cached(
        "INSERT OR REPLACE INTO sharing_values (game, field, value, at, after) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let (value, after) = (serde_json::to_string(&k.value)?, serde_json::to_string(&k.after)?);
    st.execute(params![game, field.key(), value, k.at, after])?;
    Ok(())
}

fn shared_collections(conn: &Connection) -> Result<Vec<SharedCollection>> {
    let mut st = conn.prepare("SELECT id, ids, name, at, gone FROM sharing_collections ORDER BY id")?;
    let all = st.query_map([], |r| {
        let ids = serde_json::from_str(&r.get::<_, String>(1)?)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(e)))?;
        let id = r.get::<_, i64>(0)? as u64;
        Ok(SharedCollection { id, ids, name: r.get(2)?, at: r.get(3)?, gone: r.get(4)? })
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

fn keep_collection(conn: &Connection, c: &SharedCollection) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO sharing_collections (id, ids, name, at, gone) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![c.id as i64, serde_json::to_string(&c.ids)?, c.name, c.at, c.gone],
    )?;
    Ok(())
}

/// The games that were in the collection `id` when it was looked at last. (Not those that are set aside since.)
fn were_in(conn: &Connection, id: u64) -> Result<HashSet<GameId>> {
    let within = serde_json::to_string(&Value::Within(true))?;
    let mut st = conn.prepare_cached(
        "SELECT game FROM sharing_values WHERE field = ?1 AND value = ?2 AND game IN (SELECT id FROM games)",
    )?;
    Ok(st.query_map([Field::In(id).key(), within], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// `c` has the number of `known`, and another name. An older Lodestar gives the number of a deleted one out again:
/// then it is another one, and that shows by its games. (When in doubt it is: so nothing goes on the other PC.)
fn is_another(conn: &Connection, known: &SharedCollection, c: &UserCollection) -> Result<bool> {
    let were = were_in(conn, known.id)?;
    Ok(known.gone || c.games.iter().filter(|g| were.contains(g)).count() * 2 < were.len())
}

/// The collection `id` is gone, and its number belongs to another one: it is still known, so that it doesn't come back.
fn set_aside(conn: &Connection, id: u64, colls: &[UserCollection]) -> Result<()> {
    let last: i64 = conn.query_row("SELECT max(id) FROM sharing_collections", [], |r| r.get(0))?;
    let free = colls.iter().map(|c| c.id as i64).fold(last, i64::max) + 1;
    conn.execute("UPDATE sharing_collections SET id = ?2, gone = 1 WHERE id = ?1", params![id as i64, free])?;
    conn.execute("DELETE FROM sharing_values WHERE field = ?1", [Field::In(id).key()])?;
    Ok(())
}

/// A name for a collection among all PCs.
fn new_name() -> Result<String> {
    let random = ring::rand::generate::<[u8; 16]>(&ring::rand::SystemRandom::new());
    let id = random.map_err(|_| anyhow::anyhow!("the system gave no random numbers"))?.expose();
    Ok(crate::sharing::identity::hex(&id))
}

/// The collections the player has now: those that are new, have another name or are gone.
fn settle_collections(conn: &Connection, colls: &[UserCollection], first: bool, now: i64) -> Result<bool> {
    let known = shared_collections(conn)?;
    let mut changed = false;
    for c in colls.iter().filter(|c| !c.is_smart()) {
        let next = match known.iter().find(|k| k.id == c.id) {
            Some(k) if k.name == c.name && !k.gone => continue,
            Some(k) if k.name == c.name => SharedCollection { gone: false, ..k.clone() },
            Some(k) if !is_another(conn, k, c)? => {
                let at = now.max(k.at.saturating_add(1));
                SharedCollection { name: c.name.clone(), at, ..k.clone() }
            }
            other => {
                if other.is_some() {
                    set_aside(conn, c.id, colls)?;
                }
                let at = if first { 0 } else { now };
                SharedCollection { id: c.id, ids: vec![new_name()?], name: c.name.clone(), at, gone: false }
            }
        };
        keep_collection(conn, &next)?;
        changed = true;
    }
    for k in known.iter().filter(|k| !k.gone && !colls.iter().any(|c| c.id == k.id && !c.is_smart())) {
        keep_collection(conn, &SharedCollection { gone: true, ..k.clone() })?;
        // (Which games were in it is of no use any more: only that it is gone.)
        conn.execute("DELETE FROM sharing_values WHERE field = ?1", [Field::In(k.id).key()])?;
        changed = true;
    }
    Ok(changed)
}

fn collections(conn: &Connection) -> Result<Vec<UserCollection>> {
    let all =
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [user::KV], |r| r.get::<_, String>(0)).optional()?;
    Ok(all.map(|s| user::parse(&s)).unwrap_or_default())
}

fn has_met(conn: &Connection, key: &str) -> Result<bool> {
    Ok(conn.prepare_cached("SELECT 1 FROM sharing_met WHERE pc = ?1")?.exists([key])?)
}

impl Db {
    /// The library was changed since this was asked last: every change has the time `now`, those found the first time
    /// none ([`crate::sharing::values::BEFORE`]). Whether there was any.
    pub fn settle_steps(&self, now: i64) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let changed = self.settle(&tx, now)?;
        tx.commit()?;
        Ok(changed)
    }

    fn settle(&self, tx: &rusqlite::Transaction, now: i64) -> Result<bool> {
        let first = self.kv_get(LOOKED).is_none();
        let colls = collections(tx)?;
        let mut changed = settle_collections(tx, &colls, first, now)?;
        let mut known = known(tx)?;
        for (game, values) in found(tx, &colls)? {
            let mut old = known.remove(&game).unwrap_or_default();
            // (A place that was given up is found by what is known only.)
            let given_up =
                old.keys().filter(|f| !values.contains_key(f)).map(|f| (*f, f.nothing())).collect::<Vec<_>>();
            for (field, value) in values.into_iter().chain(given_up) {
                let had = old.remove(&field);
                let new = had.is_none();
                let was = had.unwrap_or_else(|| Kept::before(field.nothing()));
                if was.value == value {
                    continue;
                }
                let kept = if first && new { Kept::before(value) } else { was.changed(value, now) };
                write(tx, game, field, &kept)?;
                changed = true;
            }
        }
        // What is left is of games that aren't in the library. (Another PC's come back with it.)
        let mut aside = tx.prepare("SELECT 1 FROM sharing_aside WHERE json_valid(row) AND row ->> 'id' = ?1")?;
        for game in known.keys() {
            if !aside.exists([game])? {
                tx.execute("DELETE FROM sharing_values WHERE game = ?1", [game])?;
            }
        }
        drop(aside);
        if first {
            self.kv_set(LOOKED, "1")?;
        }
        Ok(changed)
    }

    /// Every value that is known, as [`Db::settle_steps`] left it. (A game without any isn't in it.)
    pub fn steps(&self) -> Result<Values> {
        known(&self.conn)
    }

    pub fn shared_collections(&self) -> Result<Vec<SharedCollection>> {
        shared_collections(&self.conn)
    }

    /// What the PC `pc` has was taken in before.
    pub fn has_met(&self, pc: &PublicKey) -> Result<bool> {
        has_met(&self.conn, &pc.text())
    }
}

mod take;
#[allow(unused_imports)] // (Until the app uses it.)
pub use take::{Changed, Joined, Renamed, TheirCollection, TheirField, Theirs};
pub(super) mod undo;
#[allow(unused_imports)] // (Until the app uses it.)
pub use undo::Came;

#[cfg(test)]
mod tests;
