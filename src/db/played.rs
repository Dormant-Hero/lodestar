//! What the player's other PCs counted of a game (`sharing::in_step`): their figures as they said them last, never
//! added to `games.playtime_secs`. So nothing can be counted twice, and an older Lodestar shows this PC's own time.

use super::Db;
use crate::model::{Counted, Game, GameId, OnPc};
use crate::sharing::identity::PublicKey;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// `pc`: its key, so that a PC that is paired again is the same one. `theirs`: the number of the game there. `same_…`:
/// what it and this library had counted together before they met (one is a copy of the other), and `same_as` the same
/// for other PCs: (key, time, starts). `sharing_played_on`: PCs that were removed, whose hours stay.
pub(super) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sharing_play (
        pc TEXT NOT NULL,
        game INTEGER NOT NULL,
        theirs INTEGER NOT NULL,
        secs INTEGER NOT NULL,
        count INTEGER NOT NULL,
        last INTEGER,
        counter TEXT,
        added INTEGER NOT NULL,
        same_secs INTEGER NOT NULL DEFAULT 0,
        same_count INTEGER NOT NULL DEFAULT 0,
        same_as TEXT NOT NULL DEFAULT '[]',
        PRIMARY KEY (pc, game)
    ) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS sharing_play_by_game ON sharing_play (game);
    CREATE TABLE IF NOT EXISTS sharing_played_on (
        pc TEXT PRIMARY KEY,
        name TEXT NOT NULL
    );";

/// The hours of the PCs that count now: those the library is in step with, and those that were kept.
const SHOWN: &str = "SELECT p.*, s.name FROM sharing_play p JOIN (SELECT key, name FROM sharing_pcs WHERE in_step
        UNION SELECT pc, name FROM sharing_played_on WHERE pc NOT IN (SELECT key FROM sharing_pcs WHERE in_step)) s ON s.key = p.pc";

/// What a PC told of all it counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Played {
    /// (The game here, its number there, what was counted.)
    pub games: Vec<(GameId, GameId, Counted)>,
    /// The numbers there of all the games it told of.
    pub told: HashSet<GameId>,
}

/// A row of `sharing_play`.
#[derive(Clone, PartialEq)]
struct Row {
    pc: String,
    game: GameId,
    theirs: GameId,
    counted: Counted,
    /// (Time, starts.)
    same: (u64, u32),
    same_as: Vec<(String, u64, u32)>,
}

impl Row {
    fn read(r: &rusqlite::Row) -> rusqlite::Result<Row> {
        let whole = |c| Ok::<_, rusqlite::Error>(r.get::<_, i64>(c)?.max(0) as u64);
        let count = |c| Ok::<_, rusqlite::Error>(whole(c)?.min(u32::MAX.into()) as u32);
        let counted = Counted {
            secs: whole("secs")?,
            count: count("count")?,
            last: r.get("last")?,
            counter: r.get("counter")?,
            added: r.get("added")?,
        };
        Ok(Row {
            pc: r.get("pc")?,
            game: r.get("game")?,
            theirs: r.get("theirs")?,
            counted,
            same: (whole("same_secs")?, count("same_count")?),
            same_as: serde_json::from_str(&r.get::<_, String>("same_as")?).unwrap_or_default(),
        })
    }

    fn write(&self, conn: &Connection) -> Result<()> {
        let c = &self.counted;
        conn.prepare_cached(
            "INSERT OR REPLACE INTO sharing_play
             (pc, game, theirs, secs, count, last, counter, added, same_secs, same_count, same_as)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?
        .execute(params![
            self.pc,
            self.game,
            self.theirs,
            c.secs as i64,
            c.count,
            c.last,
            c.counter,
            c.added,
            self.same.0 as i64,
            self.same.1,
            serde_json::to_string(&self.same_as)?
        ])?;
        Ok(())
    }
}

fn rows_of(conn: &Connection, game: GameId) -> Result<Vec<Row>> {
    let mut st = conn.prepare_cached("SELECT * FROM sharing_play WHERE game = ?1")?;
    Ok(st.query_map([game], Row::read)?.collect::<rusqlite::Result<_>>()?)
}

/// `games` with what other PCs counted.
pub(super) fn attach(conn: &Connection, games: &mut [Game]) -> Result<()> {
    // (A copy opened to be read only may be from before.)
    if !conn.prepare_cached("SELECT 1 FROM sqlite_master WHERE name = 'sharing_played_on'")?.exists([])? {
        return Ok(());
    }
    let one = if let [g] = games { Some(g.id) } else { None };
    let mut st = conn.prepare_cached(&format!("{SHOWN} WHERE ?1 IS NULL OR p.game = ?1 ORDER BY s.name, p.pc"))?;
    let mut all: HashMap<GameId, Vec<(Row, String)>> = HashMap::new();
    for row in st.query_map([one], |r| Ok((Row::read(r)?, r.get("name")?)))? {
        let (row, name) = row?;
        all.entry(row.game).or_default().push((row, name));
    }
    for g in games {
        let Some(rows) = all.remove(&g.id) else { continue };
        let on = |(row, name): &(Row, String)| {
            // (Only what another one that counts here has too.)
            let (mut same_secs, mut same_count) = row.same;
            for (pc, secs, count) in &row.same_as {
                let Some((other, _)) = rows.iter().find(|(r, _)| r.pc == *pc) else { continue };
                same_count = same_count.max(*count);
                // (Of a count that all share, the largest is taken.)
                if row.counted.counter.is_none() || row.counted.counter != other.counted.counter {
                    same_secs = same_secs.max(*secs);
                }
            }
            OnPc { pc: name.clone(), counted: row.counted.clone(), same_secs, same_count }
        };
        g.elsewhere = rows.iter().map(on).collect();
    }
    Ok(())
}

/// Game `from` is `to` now, with the hours of both. (With a count that PCs share in it, all of it is taken for one: too
/// little of the other rather than that one twice.)
pub(super) fn move_played(conn: &Connection, from: GameId, to: GameId) -> Result<()> {
    let there = rows_of(conn, to)?;
    for mut row in rows_of(conn, from)? {
        row.game = to;
        if let Some(t) = there.iter().find(|t| t.pc == row.pc) {
            row.theirs = t.theirs;
            row.counted.secs = row.counted.secs.saturating_add(t.counted.secs);
            row.counted.count = row.counted.count.saturating_add(t.counted.count);
            row.counted.counter = t.counted.counter.clone().or(row.counted.counter);
            row.counted.last = row.counted.last.max(t.counted.last);
            row.same = (row.same.0.saturating_add(t.same.0), row.same.1.saturating_add(t.same.1));
            for (pc, secs, count) in &t.same_as {
                match row.same_as.iter_mut().find(|s| s.0 == *pc) {
                    Some(s) => (s.1, s.2) = (s.1.saturating_add(*secs), s.2.saturating_add(*count)),
                    None => row.same_as.push((pc.clone(), *secs, *count)),
                }
            }
        }
        row.write(conn)?;
    }
    conn.execute("DELETE FROM sharing_play WHERE game = ?1", [from])?;
    Ok(())
}

/// The PC `pc` counted this. Whether that is new. What it doesn't tell of any more (the player hid the game there, or
/// has it no longer) was played all the same.
pub(super) fn take(conn: &Connection, pc: &PublicKey, all: &Played) -> Result<bool> {
    let key = pc.text();
    let mut had: HashMap<GameId, Row> = {
        let mut st = conn.prepare("SELECT * FROM sharing_play WHERE pc = ?1")?;
        st.query_map([&key], |r| Ok((r.get("game")?, Row::read(r)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut changed = false;
    for (game, theirs, counted) in &all.games {
        let was = had.remove(game);
        let now = match &was {
            Some(was) => Row { theirs: *theirs, counted: counted.clone(), ..was.clone() },
            None => first(conn, &key, (*game, *theirs), counted)?,
        };
        if was.is_none_or(|w| w != now) {
            now.write(conn)?;
            changed = true;
        }
    }
    // (Told, but not as this game: it never was, or its time was taken back there.)
    for (game, _) in had.iter().filter(|(_, row)| all.told.contains(&row.theirs)) {
        conn.execute("DELETE FROM sharing_play WHERE pc = ?1 AND game = ?2", params![key, game])?;
        changed = true;
    }
    Ok(changed)
}

impl Db {
    #[cfg(test)]
    pub fn take_played(&self, pc: &PublicKey, all: &Played) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)?;
        let changed = take(&tx, pc, all)?;
        tx.commit()?;
        Ok(changed)
    }

    /// Game `from` becomes `to`, which has its hours on other PCs from now on.
    pub fn move_played(&self, from: GameId, to: GameId) -> Result<()> {
        move_played(&self.conn, from, to)
    }

    /// Whether there are hours of the PC `pc` that count now.
    pub fn counts_played(&self, pc: &PublicKey) -> Result<bool> {
        let shown = format!("{SHOWN} WHERE p.pc = ?1 AND p.secs > p.same_secs");
        Ok(self.conn.prepare_cached(&shown)?.exists([pc.text()])?)
    }

    /// The PC `pc` is removed: its hours that count now stay all the same, under this name, or don't count any more.
    /// (They are still known: paired again, it goes on from there.)
    pub fn keep_played(&self, pc: &PublicKey, name: Option<&str>) -> Result<()> {
        let key = pc.text();
        match name {
            Some(_) if !self.counts_played(pc)? => 0,
            Some(name) => {
                let keep = "INSERT OR REPLACE INTO sharing_played_on (pc, name) VALUES (?1, ?2)";
                self.conn.execute(keep, params![key, name])?
            }
            None => self.conn.execute("DELETE FROM sharing_played_on WHERE pc = ?1", [&key])?,
        };
        Ok(())
    }
}

/// What two libraries have counted of a game together, when they meet: one of them was made from the other, or it is
/// the same one, of a PC with a new key. (Both have the game since the same second, or all the same figures.) Rather
/// too much than twice.
fn together(a: &Counted, b: &Counted) -> Option<(u64, u32)> {
    let copied = a.added > 0 && a.added == b.added;
    let alike = a.last.is_some() && (a.secs, a.count, a.last) == (b.secs, b.count, b.last);
    (copied || alike).then(|| (a.secs.min(b.secs), a.count.min(b.count)))
}

/// The first time the PC `pc` tells of a game.
fn first(conn: &Connection, pc: &str, (game, theirs): (GameId, GameId), counted: &Counted) -> Result<Row> {
    let mine = conn
        .prepare_cached("SELECT playtime_secs, play_count, last_played, added FROM games WHERE id = ?1")?
        .query_row([game], |r| {
            let (secs, count) = (r.get::<_, i64>(0)?.max(0) as u64, r.get::<_, i64>(1)?.max(0) as u32);
            Ok(Counted { secs, count, last: r.get(2)?, counter: None, added: r.get(3)? })
        })
        .optional()?;
    let same = mine.and_then(|m| together(&m, counted)).unwrap_or_default();
    let mut same_as = vec![];
    for mut other in rows_of(conn, game)? {
        same_as.extend(together(&other.counted, counted).map(|(secs, count)| (other.pc.clone(), secs, count)));
        // (Each of two would leave to the other what they have together.)
        if other.same_as.iter().any(|s| s.0 == pc) {
            other.same_as.retain(|s| s.0 != pc);
            other.write(conn)?;
        }
    }
    Ok(Row { pc: pc.into(), game, theirs, counted: counted.clone(), same, same_as })
}

#[cfg(test)]
mod tests;
