//! The games that only a paired PC has, as entries of this library ([`Source::Paired`]).
//!
//! They come from the lists the paired PCs gave (`sharing_app::in_library`), and go with them: a PC that is switched
//! off or unpaired takes its games out at once. What the player gave such an entry (a favourite, tags, a place in a
//! collection, that it is hidden) is set aside, and there again when the PC is.
//! An entry whose game gets here by any way hands all that to the game.

use super::sharing::PairedPc;
use super::{Copies, Db, MergeStats, Renames, USER_DATA, fold, upsert_scanned};
use crate::emulation::platforms;
use crate::library::user;
use crate::model::{Game, GameId, ScannedGame, Source, sort_key};
use crate::sharing::entries::{Place, Theirs, places};
use crate::sharing::games::{Shown, tell_of_library};
use crate::sharing::identity::PublicKey;
use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// The entries that are set aside: `row` has every column as stored, `places` where it was in the collections.
/// (An older Lodestar never reads it.)
pub(super) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sharing_aside (
        source_id TEXT PRIMARY KEY,
        row TEXT NOT NULL,
        places TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS sharing_offers (
        game INTEGER NOT NULL,
        pc INTEGER NOT NULL,
        theirs INTEGER NOT NULL,
        maybe INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (game, pc)
    );";

/// A game of this library that isn't here can be copied from a paired PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Offer {
    pub game: GameId,
    pub pc: i64,
    /// Its number there.
    pub theirs: GameId,
    /// Whether it is the same game only the player knows.
    pub maybe: bool,
}

/// Whether a copy can take the place of `g`, which isn't here (any more). What a launcher lists it installs itself.
fn can_be_filled(g: &Game) -> bool {
    !g.installed && matches!(g.source, Source::Manual | Source::Emulator)
}

/// So much of a PC's key tells it from the player's others.
const SHORT: usize = 16;

/// `Game::source_id` of the game `id` of the PC `key`.
pub fn source_id(key: &PublicKey, id: GameId) -> String {
    format!("{}/{id}", &key.text()[..SHORT])
}

impl Db {
    /// Sharing was switched on or off: off, the next [`Db::merge_paired`] takes all such entries out.
    /// (Whether it was the other way before.)
    pub fn list_paired(&self, on: bool) -> Result<bool> {
        if self.kv_get(OFF).is_none() == on {
            return Ok(false);
        }
        if on {
            self.kv_delete(OFF)?
        } else {
            self.kv_set(OFF, "1")?
        }
        Ok(true)
    }

    /// The games of these PCs are those in the library now, but for the ones that are here in another way. Whether
    /// that changed anything.
    pub fn merge_paired(&mut self, pcs: &[(&PairedPc, Vec<&Shown>)]) -> Result<bool> {
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // (Looked at now: a scan may have begun before the player switched one off.)
        let on = shown_now(&tx)?;
        let pcs: Vec<_> = pcs.iter().filter(|(pc, _)| on.contains(&pc.id)).collect();
        let before = listed(&tx)?;
        let offered = offers(&tx)?;
        if pcs.iter().all(|(_, games)| games.is_empty()) && before.is_empty() && offered.is_empty() {
            return Ok(false);
        }
        let theirs = pcs.iter().map(|(pc, games)| said_of(&tx, pc.id, games)).collect::<Result<Vec<_>>>()?;
        let all_here = not_paired(&tx)?;
        let here: Vec<_> = all_here.iter().filter_map(tell_of_library).collect();
        let places = places(&here, &theirs);

        let (mut seen, mut new, mut back) = (HashSet::new(), HashMap::new(), vec![]);
        let entry = |(n, id): (usize, GameId)| source_id(&pcs[n].0.key, id);
        for (n, (pc, games)) in pcs.iter().enumerate() {
            for g in games {
                let (place, sid) = (&places[&(n, g.told.id)], entry((n, g.told.id)));
                // (One of several here: it waits until the player says which.)
                if !matches!(place, Place::Maybe(ids) if ids.len() != 1) {
                    back.extend(put_back(&tx, &sid)?);
                }
                if *place == Place::Own && seen.insert(sid.clone()) {
                    let scanned = scanned(g, sid.clone(), &pc.name);
                    let known = id_of(&tx, &sid)?.is_some();
                    write(&tx, &scanned)?;
                    if !known {
                        new.insert((sort_key(&scanned.name), scanned.platform), sid);
                    }
                }
            }
        }
        if !new.is_empty() {
            // (What was given to the entry of a PC that is off is for this one now.)
            for (sid, named) in names_aside(&tx)? {
                if new.contains_key(&named) && !seen.contains(&sid) {
                    back.extend(put_back(&tx, &sid)?);
                }
            }
        }
        into_collections(&tx, &back)?;
        // (Where the entries go that aren't of their own any more.)
        let (mut to, mut unsure): (HashMap<String, GameId>, HashSet<GameId>) = Default::default();
        for (of, place) in &places {
            let id = match place {
                Place::Here(id) => Some(*id),
                Place::As(other) => id_of(&tx, &entry(*other))?,
                // (By its name it is that one. Not known for sure, it doesn't hide it.)
                Place::Maybe(ids) if ids.len() == 1 => Some(ids[0]),
                Place::Own | Place::Maybe(_) => None,
            };
            if matches!(place, Place::Maybe(_)) {
                unsure.extend(id);
            }
            to.extend(id.map(|id| (entry(*of), id)));
        }
        let mut had_by: HashMap<GameId, Vec<&Offer>> = HashMap::new();
        for o in offered.iter().filter(|o| !o.maybe) {
            had_by.entry(o.game).or_default().push(o);
        }
        let (mut handed_over, mut gone) = (false, vec![]);
        for e in listed(&tx)?.into_iter().filter(|e| !seen.contains(&e.source_id)) {
            // (Another PC has it too, maybe under another name, and this one was switched off.)
            let there = |o: &&Offer| pcs.iter().position(|p| p.0.id == o.pc).map(|n| entry((n, o.theirs)));
            let mut others = had_by.get(&e.id).into_iter().flatten().filter_map(there);
            let twin = others.find(|sid| seen.contains(sid) || to.contains_key(sid));
            let twin = twin.or_else(|| new.get(&(sort_key(&e.name), e.platform.clone())).cloned());
            let into = match (to.get(&e.source_id), twin) {
                (Some(id), _) => Some(*id),
                (None, Some(sid)) => to.get(&sid).copied().map_or_else(|| id_of(&tx, &sid), |id| Ok(Some(id)))?,
                (None, None) => None,
            };
            match into {
                Some(id) => {
                    if !unsure.contains(&id) {
                        stays_hidden(&tx, e.id, id)?;
                    }
                    fold_entry(&tx, e.id, id)?;
                    handed_over = true;
                }
                None => gone.push(e),
            }
        }
        set_aside(&tx, &gone)?;
        let to_fill: HashSet<GameId> = all_here.iter().filter(|g| can_be_filled(g)).map(|g| g.id).collect();
        let mut now = vec![];
        for (of, place) in &places {
            let (game, maybe) = match place {
                Place::Own => (id_of(&tx, &entry(*of))?, false),
                Place::As(other) => (id_of(&tx, &entry(*other))?, false),
                Place::Here(id) => (to_fill.contains(id).then_some(*id), false),
                Place::Maybe(ids) => (Some(ids[0]).filter(|id| ids.len() == 1 && to_fill.contains(id)), true),
            };
            now.extend(game.map(|game| Offer { game, pc: pcs[of.0].0.id, theirs: of.1, maybe }));
        }
        now.sort_unstable();
        // (One of a PC for each game.)
        now.dedup_by_key(|o| (o.game, o.pc));
        if now != offered {
            keep_offers(&tx, &now)?;
        }
        // (Of one that was set aside until now no entry is seen, before or after.)
        let changed = handed_over || now != offered || listed(&tx)? != before;
        tx.commit()?;
        Ok(changed)
    }
}

impl Db {
    /// The games that can be copied from a paired PC, those of the first PC first.
    pub fn offers(&self) -> Result<Vec<Offer>> {
        offers(&self.conn)
    }

    /// The entries that are set aside.
    pub fn paired_aside(&self) -> Result<HashSet<GameId>> {
        let mut st = self
            .conn
            .prepare("SELECT row ->> 'id' FROM sharing_aside WHERE json_valid(row) AND row ->> 'id' IS NOT NULL")?;
        Ok(st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The game of the entry `from` was copied, and is the game `to`: it has all that the player gave the entry.
    pub fn was_copied(&mut self, from: GameId, to: GameId) -> Result<()> {
        let tx = self.conn.transaction()?;
        let paired = tx
            .query_row("SELECT source = ?2 FROM games WHERE id = ?1", params![from, Source::Paired.key()], |r| r.get(0))
            .optional()?;
        match paired {
            None => return Ok(()),
            Some(true) => fold_entry(&tx, from, to)?,
            Some(false) => fold::fold_into(&tx, from, to)?,
        }
        tx.execute("DELETE FROM sharing_offers WHERE game = ?1", [from])?;
        Ok(tx.commit()?)
    }
}

fn offers(conn: &Connection) -> Result<Vec<Offer>> {
    let mut st = conn.prepare("SELECT game, pc, theirs, maybe FROM sharing_offers ORDER BY game, pc")?;
    let all =
        st.query_map([], |r| Ok(Offer { game: r.get(0)?, pc: r.get(1)?, theirs: r.get(2)?, maybe: r.get(3)? }))?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

fn keep_offers(conn: &Connection, all: &[Offer]) -> Result<()> {
    conn.execute("DELETE FROM sharing_offers", [])?;
    let mut st = conn.prepare("INSERT INTO sharing_offers (game, pc, theirs, maybe) VALUES (?1, ?2, ?3, ?4)")?;
    for o in all {
        st.execute(params![o.game, o.pc, o.theirs, o.maybe])?;
    }
    Ok(())
}

/// Whether sharing is on, as far as the entries go (kv).
const OFF: &str = "sharing_lists_off";

fn shown_now(conn: &Connection) -> Result<HashSet<i64>> {
    let mut st =
        conn.prepare("SELECT id FROM sharing_pcs WHERE shows = 1 AND NOT EXISTS (SELECT 1 FROM kv WHERE key = ?1)")?;
    Ok(st.query_map([OFF], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// An entry, as far as another PC can change it.
#[derive(PartialEq)]
struct Entry {
    id: GameId,
    source_id: String,
    name: String,
    platform: Option<String>,
    size: Option<i64>,
    label: Option<String>,
}

fn listed(conn: &Connection) -> Result<Vec<Entry>> {
    let mut st = conn.prepare(
        "SELECT id, source_id, name, platform, size_bytes, source_label FROM games WHERE source = ?1 ORDER BY id",
    )?;
    let all = st.query_map([Source::Paired.key()], |r| {
        let (id, source_id, name) = (r.get(0)?, r.get(1)?, r.get(2)?);
        Ok(Entry { id, source_id, name, platform: r.get(3)?, size: r.get(4)?, label: r.get(5)? })
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

fn not_paired(conn: &Connection) -> Result<Vec<Game>> {
    let mut st = conn.prepare(&format!("SELECT {} FROM games WHERE source <> ?1", Db::COLS))?;
    let all = st.query_map([Source::Paired.key()], Db::row_to_game)?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

fn id_of(conn: &Connection, source_id: &str) -> Result<Option<GameId>> {
    let mut st = conn.prepare_cached("SELECT id FROM games WHERE source = ?1 AND source_id = ?2")?;
    Ok(st.query_row(params![Source::Paired.key(), source_id], |r| r.get(0)).optional()?)
}

/// The games of the PC `pc`, and what is known of them.
fn said_of<'a>(conn: &Connection, pc: i64, games: &[&'a Shown]) -> Result<Theirs<'a>> {
    let mut theirs = Theirs { games: games.to_vec(), ..Default::default() };
    // (`GameRef::key`: a launcher may give a number out again, so the name has to be the same too, now or before the player
    // gave it another.)
    let mut st = conn.prepare(
        "SELECT g.id, s.theirs, s.note FROM sharing_games s
         JOIN games g ON g.source || '-' || g.source_id = s.game AND s.name IN (g.user_name, g.name)
         WHERE s.pc = ?1 AND g.source <> ?2",
    )?;
    let said = st.query_map(params![pc, Source::Paired.key()], |r| {
        Ok((r.get::<_, GameId>(0)?, r.get::<_, Option<GameId>>(1)?, r.get::<_, Option<String>>(2)?))
    })?;
    for s in said {
        let (here, picked, note) = s?;
        match super::sharing::which(picked, note.and_then(|n| serde_json::from_str(&n).ok()).as_ref()) {
            Some(Some(there)) => drop(theirs.same.insert(there, here)),
            Some(None) => drop(theirs.without.insert(here)),
            None => {}
        }
    }
    Ok(theirs)
}

fn scanned(g: &Shown, source_id: String, pc: &str) -> ScannedGame {
    let mut s = ScannedGame::new(Source::Paired, source_id, g.told.name.clone());
    s.installed = false;
    s.platform = match &g.told.rom {
        Some(r) => Some(platforms::by_id(&r.console).map_or_else(|| r.console.clone(), |p| p.name.into())),
        None => g.told.version.clone(),
    };
    s.size_bytes = g.size;
    s.source_label = Some(format!("On {pc}"));
    s
}

/// (Added at no time: what another PC has is never new here.)
fn write(conn: &Connection, g: &ScannedGame) -> Result<()> {
    let nothing = HashSet::new();
    let mut renames = Renames { vanished: HashMap::new(), new_names: HashMap::new() };
    let copies = Copies { seen: &HashSet::new(), named: HashMap::new() };
    upsert_scanned(conn, g, &nothing, &copies, &mut renames, 0, &mut MergeStats::default())
}

/// The game of the entry `from` is the game `to` now, which was added when it was.
fn fold_entry(conn: &Connection, from: GameId, to: GameId) -> Result<()> {
    conn.execute("UPDATE games SET added = (SELECT added FROM games WHERE id = ?2) WHERE id = ?1", [from, to])?;
    fold::fold_into(conn, from, to)
}

/// The player doesn't want to see the entry `from`, or said that it is no game: that goes for `to` too, which is the same
/// game, listed by another PC or a library of this one. (Not for one that is installed here by now.)
fn stays_hidden(conn: &Connection, from: GameId, to: GameId) -> Result<()> {
    conn.execute(
        "UPDATE games SET hidden = 1 WHERE id = ?2 AND installed = 0 AND (SELECT hidden FROM games WHERE id = ?1)",
        [from, to],
    )?;
    conn.execute(
        "UPDATE OR IGNORE exclusions SET (source, source_id) = (SELECT source, source_id FROM games WHERE id = ?2)
         WHERE (source, source_id) = (SELECT source, source_id FROM games WHERE id = ?1)
            AND EXISTS (SELECT 1 FROM games WHERE id = ?2 AND installed = 0)",
        [from, to],
    )?;
    Ok(())
}

/// The games of these entries aren't listed any more. What the player gave them is kept, if they did.
fn set_aside(conn: &Connection, gone: &[Entry]) -> Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    // (Read and written once: with a PC that is switched off thousands may go.)
    let mut colls = collections(conn)?;
    let mut at: HashMap<GameId, Vec<(u64, usize)>> = HashMap::new();
    for c in &colls {
        c.games.iter().enumerate().for_each(|(i, g)| at.entry(*g).or_default().push((c.id, i)));
    }
    let mut given = conn.prepare(&format!("SELECT ({USER_DATA}) FROM games WHERE id = ?1"))?;
    let mut whole = conn.prepare("SELECT * FROM games WHERE id = ?1")?;
    let cols: Vec<String> = whole.column_names().map(Into::into).collect();
    let mut keep = conn.prepare("INSERT OR REPLACE INTO sharing_aside (source_id, row, places) VALUES (?1, ?2, ?3)")?;
    let mut delete = conn.prepare("DELETE FROM games WHERE id = ?1")?;
    for e in gone {
        let places = at.get(&e.id).map(Vec::as_slice).unwrap_or_default();
        if !places.is_empty() || given.query_row([e.id], |r| r.get(0))? {
            let row = whole.query_row([e.id], |r| {
                cols.iter()
                    .enumerate()
                    .map(|(i, c)| Ok((c.clone(), as_json(r.get(i)?))))
                    .collect::<rusqlite::Result<serde_json::Map<_, _>>>()
            })?;
            keep.execute(params![e.source_id, serde_json::to_string(&row)?, serde_json::to_string(places)?])?;
        }
        delete.execute([e.id])?;
    }
    let ids: HashSet<GameId> = gone.iter().map(|e| e.id).collect();
    if ids.iter().any(|id| at.contains_key(id)) {
        colls.iter_mut().for_each(|c| c.games.retain(|g| !ids.contains(g)));
        keep_collections(conn, &colls)?;
    }
    Ok(())
}

/// An entry that is back, and where it was in the collections.
type Back = (GameId, Vec<(u64, usize)>);

/// The entry `source_id` as the player had it, when it was set aside. Its places are for [`into_collections`].
fn put_back(conn: &Connection, source_id: &str) -> Result<Option<Back>> {
    let mut st = conn.prepare_cached("SELECT row, places FROM sharing_aside WHERE source_id = ?1")?;
    let aside = st.query_row([source_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
    let Some((row, places)) = aside else { return Ok(None) };
    let row: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&row).unwrap_or_default();
    // (Another version's library may have had others.)
    let mut has = conn.prepare_cached("SELECT 1 FROM pragma_table_info('games') WHERE name = ?1")?;
    let mut kept = vec![];
    for (col, value) in row {
        if has.exists([&col])? {
            kept.push((col, from_json(value)));
        }
    }
    let cols: Vec<&str> = kept.iter().map(|(c, _)| c.as_str()).collect();
    let marks = vec!["?"; cols.len()].join(", ");
    let values = rusqlite::params_from_iter(kept.iter().map(|(_, v)| v));
    // (Never over one that is there.)
    let sql = format!("INSERT OR IGNORE INTO games ({}) VALUES ({marks})", cols.join(", "));
    let came = !cols.is_empty() && conn.execute(&sql, values)? > 0;
    conn.execute("DELETE FROM sharing_aside WHERE source_id = ?1", [source_id])?;
    let places: Vec<(u64, usize)> = serde_json::from_str(&places).unwrap_or_default();
    Ok(id_of(conn, source_id)?.filter(|_| came && !places.is_empty()).map(|id| (id, places)))
}

/// In the order they had there.
fn into_collections(conn: &Connection, back: &[Back]) -> Result<()> {
    if back.is_empty() {
        return Ok(());
    }
    let mut colls = collections(conn)?;
    for c in colls.iter_mut().filter(|c| !c.is_smart()) {
        let has: HashSet<GameId> = c.games.iter().copied().collect();
        let of = |(id, places): &Back| places.iter().find(|p| p.0 == c.id).map(|p| (p.1, *id));
        let mut its: Vec<(usize, GameId)> = back.iter().filter_map(of).filter(|p| !has.contains(&p.1)).collect();
        its.sort_unstable();
        its.into_iter().for_each(|(at, id)| c.games.insert(at.min(c.games.len()), id));
    }
    keep_collections(conn, &colls)
}

/// What a game is called, and for what it is.
type Named = (String, Option<String>);

/// … for each entry that is set aside.
fn names_aside(conn: &Connection) -> Result<Vec<(String, Named)>> {
    let mut st = conn.prepare(
        "SELECT source_id, row ->> 'name', row ->> 'platform' FROM sharing_aside
         WHERE json_valid(row) AND row ->> 'name' IS NOT NULL",
    )?;
    let all = st.query_map([], |r| Ok((r.get(0)?, (sort_key(&r.get::<_, String>(1)?), r.get(2)?))))?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

/// A game's id, when it was added, and its three columns of pictures.
pub(super) type Pictures = (GameId, i64, String, String, String);

/// … of each entry that is set aside.
pub(super) fn pictures_aside(conn: &Connection) -> Result<Vec<Pictures>> {
    let mut st = conn.prepare(
        "SELECT row ->> 'id', 0, row ->> 'art_json', row ->> 'user_art_json', row ->> 'fetched_art_json'
         FROM sharing_aside WHERE json_valid(row) AND row ->> 'id' IS NOT NULL",
    )?;
    let text = |r: &rusqlite::Row, i| Ok::<_, rusqlite::Error>(r.get::<_, Option<String>>(i)?.unwrap_or_default());
    let all = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, text(r, 2)?, text(r, 3)?, text(r, 4)?)))?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

fn as_json(v: Value) -> serde_json::Value {
    match v {
        Value::Integer(i) => i.into(),
        Value::Real(f) => f.into(),
        Value::Text(t) => t.into(),
        // (No column holds bytes.)
        Value::Null | Value::Blob(_) => serde_json::Value::Null,
    }
}

fn from_json(v: serde_json::Value) -> Value {
    match v {
        serde_json::Value::String(s) => Value::Text(s),
        serde_json::Value::Number(n) => {
            n.as_i64().map_or_else(|| Value::Real(n.as_f64().unwrap_or(0.0)), Value::Integer)
        }
        _ => Value::Null,
    }
}

fn collections(conn: &Connection) -> Result<Vec<user::UserCollection>> {
    let all =
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [user::KV], |r| r.get::<_, String>(0)).optional()?;
    Ok(all.map(|s| user::parse(&s)).unwrap_or_default())
}

fn keep_collections(conn: &Connection, colls: &[user::UserCollection]) -> Result<()> {
    conn.execute("UPDATE kv SET value = ?2 WHERE key = ?1", params![user::KV, serde_json::to_string(colls)?])?;
    Ok(())
}

#[cfg(test)]
mod tests;
