//! What sharing between the player's own PCs remembers (`sharing`): the public half of this
//! Lodestar's key, the paired PCs and the networks it shares on. The private half is with the
//! other keys (`secrets`), never here. An older Lodestar never reads these tables.

use crate::model::GameId;
use crate::saves::archive::GameRef;
use crate::saves::changes::Seen;
use crate::saves::received::note::Note;
use crate::sharing::copy::journal::About;
use crate::sharing::identity::PublicKey;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

/// Created by `Db::init` on every start (`IF NOT EXISTS`). A PC's number is never given out again
/// (AUTOINCREMENT): what is kept for it lies in a folder of that number.
pub(super) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sharing_pcs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        key TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL,
        address TEXT NOT NULL DEFAULT '',
        paired INTEGER NOT NULL,
        seen INTEGER,
        takes INTEGER NOT NULL DEFAULT 0,
        by_itself INTEGER NOT NULL DEFAULT 0,
        gives INTEGER NOT NULL DEFAULT 0,
        gives_pc INTEGER NOT NULL DEFAULT 0,
        shows INTEGER NOT NULL DEFAULT 1,
        saves INTEGER NOT NULL DEFAULT 0,
        in_step INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS sharing_games (
        pc INTEGER NOT NULL,
        game TEXT NOT NULL,
        name TEXT NOT NULL,
        theirs INTEGER,
        their_name TEXT NOT NULL DEFAULT '',
        note TEXT,
        PRIMARY KEY (pc, game)
    );
    CREATE TABLE IF NOT EXISTS sharing_networks (
        profile TEXT NOT NULL,
        gateway TEXT NOT NULL,
        name TEXT NOT NULL,
        announced TEXT NOT NULL,
        PRIMARY KEY (profile, gateway)
    );
    CREATE TABLE IF NOT EXISTS sharing_tells (
        pc INTEGER NOT NULL,
        game TEXT NOT NULL,
        name TEXT NOT NULL,
        due INTEGER NOT NULL DEFAULT 0,
        told INTEGER NOT NULL DEFAULT 0,
        seen TEXT,
        PRIMARY KEY (pc, game)
    );
    CREATE TABLE IF NOT EXISTS sharing_news (
        pc INTEGER NOT NULL,
        theirs INTEGER NOT NULL,
        digest TEXT NOT NULL,
        at INTEGER NOT NULL,
        asked INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (pc, theirs)
    );
    CREATE TABLE IF NOT EXISTS sharing_copies (
        copy TEXT PRIMARY KEY,
        pc INTEGER NOT NULL,
        paused INTEGER NOT NULL DEFAULT 0,
        about TEXT
    );";

/// What a library from an earlier Lodestar lacks: from before saves went by themselves, before games were copied, before
/// PC games were, or before another PC's games were in the library. After [`CREATE`].
pub(super) fn upgrade(conn: &rusqlite::Connection) -> Result<()> {
    for (column, on) in [("by_itself", 0), ("gives", 0), ("gives_pc", 0), ("shows", 1), ("in_step", 0)] {
        if !conn.prepare("SELECT 1 FROM pragma_table_info('sharing_pcs') WHERE name = ?1")?.exists([column])? {
            conn.execute_batch(&format!("ALTER TABLE sharing_pcs ADD COLUMN {column} INTEGER NOT NULL DEFAULT {on};"))?;
        }
    }
    if !conn.prepare("SELECT 1 FROM pragma_table_info('sharing_copies') WHERE name = 'about'")?.exists([])? {
        conn.execute_batch("ALTER TABLE sharing_copies ADD COLUMN about TEXT;")?;
    }
    // (Both or neither: a PC paired before isn't one the player switched off.)
    if !conn.prepare("SELECT 1 FROM pragma_table_info('sharing_pcs') WHERE name = 'saves'")?.exists([])? {
        conn.execute_batch(&format!(
            "SAVEPOINT saves; ALTER TABLE sharing_pcs ADD COLUMN saves INTEGER NOT NULL DEFAULT 0;
             UPDATE sharing_pcs SET saves = {FROM_BEFORE}; RELEASE saves;"
        ))?;
    }
    Ok(())
}

/// `sharing_pcs.saves`: 0 none, 1 they do. An earlier Lodestar had no such choice, only `by_itself`: its PCs have this
/// until [`Db::settle_saves`].
const FROM_BEFORE: i64 = 2;

/// `sharing_games.theirs`: the game isn't there, by the player's word.
const NONE: GameId = -1;

/// Which game of the other PC it is, by the player's word or the saves that went (None: nothing says so; Some(None): it
/// isn't there).
pub(super) fn which(picked: Option<GameId>, note: Option<&Note>) -> Option<Option<GameId>> {
    let theirs = picked.or(note.map(|n| n.game))?;
    Some((theirs != NONE).then_some(theirs))
}

/// What is kept for a paired PC, and goes with it.
const OF_A_PC: [&str; 5] = ["sharing_games", "sharing_tells", "sharing_news", "sharing_copies", "sharing_undo"];

/// Where the public half of this Lodestar's own key is (kv).
const OWN_KEY: &str = "sharing_public_key";

/// Whether saves go between this PC and a paired one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SavesWith {
    /// Not at all. Nothing is shown of it, and that PC gets none.
    #[default]
    Off,
    /// When the player asks for it.
    Ask,
    /// Also without a click ([`crate::sharing_app::by_itself`]).
    Themselves,
}

/// A PC the player paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedPc {
    pub id: i64,
    pub key: PublicKey,
    pub name: String,
    /// Where it answered last (`192.168.1.20:28757`; empty: it never did).
    pub address: String,
    pub paired: i64,
    /// When it was last connected. None: only the code was right so far, which the other PC may
    /// not have heard (the last message can get lost).
    pub seen: Option<i64>,
    /// Saves it wants to send are taken without a question first (one about the saves themselves is
    /// still asked).
    pub takes: bool,
    pub saves: SavesWith,
    /// It may copy games from this PC ([`crate::sharing_app::games`]).
    pub gives: bool,
    /// … also PC games, which are programs: a permission of its own. (Nothing without the first.)
    pub gives_pc: bool,
    /// Its games are in this library too ([`Source::Paired`](crate::model::Source::Paired)), as far as it gives them:
    /// that is what the player has to allow there, so this is on until they switch it off.
    pub shows: bool,
    /// Favourites, collections and the like are the same there and here, as far as that PC has this on too.
    pub in_step: bool,
}

/// A game that is copied from a paired PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copying {
    pub copy: String,
    pub pc: i64,
    pub paused: bool,
    /// Of a PC game, which no scan finds: kept until the library has it.
    pub about: Option<About>,
}

/// A game here that is known to be one of a paired PC's, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// `GameRef::key` and the name.
    pub game: String,
    pub name: String,
    /// Its number there. None: it isn't there, by the player's word.
    pub theirs: Option<GameId>,
    pub note: Option<Note>,
}

/// Whether a paired PC is to be told that a game's saves here changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tell {
    /// `GameRef::key` and the name.
    pub game: String,
    pub name: String,
    /// It is, as soon as it can be.
    pub due: bool,
    /// When it last was (0: never).
    pub told: i64,
    /// How the saves were when it was, or when both PCs had the same.
    pub seen: Option<Seen>,
}

/// A paired PC said that it has saves of a game that weren't got here yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    /// The game's number there.
    pub theirs: GameId,
    /// Which saves ([`State::digest`](crate::saves::received::note::State)).
    pub digest: String,
    /// When it was said.
    pub at: i64,
    /// When the player last put it off (0: never).
    pub asked: i64,
}

/// What is remembered of a game here and a paired PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharedGame {
    /// The player said which game it is there: its number and name in that PC's library, or none of them.
    pub picked: Option<Option<(GameId, String)>>,
    /// Its saves when both PCs were last in step.
    pub note: Option<Note>,
}

/// A network the player shares on: known by its profile on this PC and its router together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedNetwork {
    pub profile: String,
    pub gateway: String,
    pub name: String,
    /// What this PC calls itself there when it is looked for: random, new for every network.
    pub announced: String,
}

impl super::Db {
    /// The public half of this Lodestar's own key, when it has made one.
    pub fn sharing_key(&self) -> Result<Option<PublicKey>> {
        // (Never taken for "none made yet" when it can't be read: that would unpair all PCs.)
        let text: Option<String> =
            self.conn.query_row("SELECT value FROM kv WHERE key = ?1", [OWN_KEY], |r| r.get(0)).optional()?;
        text.map(|t| PublicKey::parse(&t).context("this PC's public key can't be read")).transpose()
    }

    /// This Lodestar has a new key. The other PCs knew the old one, so all are paired anew.
    pub fn set_sharing_key(&self, key: &PublicKey) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM sharing_pcs", [])?;
        for table in OF_A_PC {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![OWN_KEY, key.text()],
        )?;
        Ok(tx.commit()?)
    }

    pub fn paired_pcs(&self) -> Result<Vec<PairedPc>> {
        let mut st = self.conn.prepare(
            "SELECT id, key, name, address, paired, seen, takes, by_itself, gives, gives_pc, saves, shows, in_step
             FROM sharing_pcs
             ORDER BY id",
        )?;
        let rows = st.query_map([], |r| {
            let key = PublicKey::parse(&r.get::<_, String>(1)?);
            let (id, name, address) = (r.get(0)?, r.get(2)?, r.get(3)?);
            let (paired, seen, takes) = (r.get(4)?, r.get(5)?, r.get(6)?);
            // (An earlier Lodestar switches only the first.)
            let saves = match (r.get(7)?, r.get::<_, i64>(10)? != 0) {
                (true, _) => SavesWith::Themselves,
                (false, true) => SavesWith::Ask,
                (false, false) => SavesWith::Off,
            };
            let (gives, gives_pc, shows, in_step) = (r.get(8)?, r.get(9)?, r.get(11)?, r.get(12)?);
            Ok(key.map(|key| PairedPc {
                id,
                key,
                name,
                address,
                paired,
                seen,
                takes,
                saves,
                gives,
                gives_pc,
                shows,
                in_step,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    /// The code was right with this PC. Paired before: it keeps its number.
    pub fn add_paired_pc(&self, key: &PublicKey, name: &str, address: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sharing_pcs (key, name, address, paired) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET name = excluded.name, address = excluded.address,
                paired = excluded.paired",
            params![key.text(), name, address, now],
        )?;
        Ok(())
    }

    /// A paired PC was connected: it is paired for good, called `name`, at `address` (empty: as
    /// before).
    pub fn paired_pc_seen(&self, key: &PublicKey, name: &str, address: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sharing_pcs SET seen = ?4, name = ?2, address = CASE WHEN ?3 = '' THEN address ELSE ?3 END
             WHERE key = ?1",
            params![key.text(), name, address, now],
        )?;
        Ok(())
    }

    pub fn remove_paired_pc(&self, key: &PublicKey) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for table in OF_A_PC {
            let its = format!("DELETE FROM {table} WHERE pc IN (SELECT id FROM sharing_pcs WHERE key = ?1)");
            tx.execute(&its, [key.text()])?;
        }
        tx.execute("DELETE FROM sharing_pcs WHERE key = ?1", [key.text()])?;
        Ok(tx.commit()?)
    }

    /// Whether saves the PC `pc` wants to send are taken without asking.
    pub fn take_from(&self, pc: i64, takes: bool) -> Result<()> {
        self.conn.execute("UPDATE sharing_pcs SET takes = ?2 WHERE id = ?1", params![pc, takes])?;
        Ok(())
    }

    /// Whether saves go to and from the PC `pc`.
    pub fn share_saves(&self, pc: i64, how: SavesWith) -> Result<()> {
        self.conn.execute(
            "UPDATE sharing_pcs SET by_itself = ?2, saves = ?3 WHERE id = ?1",
            params![pc, how == SavesWith::Themselves, how != SavesWith::Off],
        )?;
        Ok(())
    }

    /// The PCs of an earlier Lodestar, once: what the player could do with their saves stays. `went`: saves went to and
    /// from them. Without, none did, whatever was switched on, and none begin to by the update.
    pub fn settle_saves(&self, went: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE sharing_pcs SET by_itself = by_itself AND ?1, saves = 1 WHERE saves = ?2",
            params![went, FROM_BEFORE],
        )?;
        Ok(())
    }

    /// Whether the PC `pc` may copy games from this one.
    pub fn give_games_to(&self, pc: i64, on: bool) -> Result<()> {
        self.conn
            .execute("UPDATE sharing_pcs SET gives = ?2, gives_pc = gives_pc AND ?2 WHERE id = ?1", params![pc, on])?;
        Ok(())
    }

    /// Whether PC games are among them. (Taken back with the first permission: that one alone doesn't bring it again.)
    pub fn give_pc_games_to(&self, pc: i64, on: bool) -> Result<()> {
        self.conn.execute("UPDATE sharing_pcs SET gives_pc = ?2 WHERE id = ?1", params![pc, on])?;
        Ok(())
    }

    /// Whether favourites, collections and the like are kept the same as on the PC `pc`.
    #[allow(dead_code)] // (Until the app uses it.)
    pub fn keep_in_step(&self, pc: i64, on: bool) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let set = "UPDATE sharing_pcs SET in_step = ?2 WHERE id = ?1 AND in_step != ?2";
        if tx.execute(set, params![pc, on])? > 0 {
            tx.execute("DELETE FROM sharing_undo WHERE pc = ?1", [pc])?;
            if on {
                // What comes first can be taken back.
                tx.execute("INSERT INTO sharing_undo (pc) VALUES (?1)", [pc])?;
            }
        }
        Ok(tx.commit()?)
    }

    /// Whether the games of the PC `pc` are in this library.
    pub fn show_games_of(&self, pc: i64, on: bool) -> Result<()> {
        self.conn.execute("UPDATE sharing_pcs SET shows = ?2 WHERE id = ?1", params![pc, on])?;
        Ok(())
    }

    /// The games that are being copied to this PC, in their order: which copy, from which PC, and whether the player
    /// paused it. (The rest is in the copy's own notes, `sharing::copy::journal`. One that isn't here is of a PC that
    /// was removed.)
    pub fn copies(&self) -> Result<Vec<Copying>> {
        let mut st = self.conn.prepare("SELECT copy, pc, paused, about FROM sharing_copies ORDER BY rowid")?;
        let all = st.query_map([], |r| {
            let about = r.get::<_, Option<String>>(3)?.and_then(|a| serde_json::from_str(&a).ok());
            Ok(Copying { copy: r.get(0)?, pc: r.get(1)?, paused: r.get(2)?, about })
        })?;
        Ok(all.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_copy(&self, copy: &str, about: &About) -> Result<()> {
        let kept = (!about.rom).then(|| serde_json::to_string(about)).transpose()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO sharing_copies (copy, pc, about) VALUES (?1, ?2, ?3)",
            params![copy, about.pc, kept],
        )?;
        Ok(())
    }

    pub fn pause_copy(&self, copy: &str, paused: bool) -> Result<()> {
        self.conn.execute("UPDATE sharing_copies SET paused = ?2 WHERE copy = ?1", params![copy, paused])?;
        Ok(())
    }

    pub fn forget_copy(&self, copy: &str) -> Result<()> {
        self.conn.execute("DELETE FROM sharing_copies WHERE copy = ?1", [copy])?;
        Ok(())
    }

    /// The games the PC `pc` is or was told of.
    pub fn tells(&self, pc: i64) -> Result<Vec<Tell>> {
        let mut st =
            self.conn.prepare("SELECT game, name, due, told, seen FROM sharing_tells WHERE pc = ?1 ORDER BY game")?;
        let rows = st.query_map([pc], |r| {
            // (How they were can't be read: they are looked at in full.)
            let seen = r.get::<_, Option<String>>(4)?.and_then(|s| serde_json::from_str(&s).ok());
            Ok(Tell { game: r.get(0)?, name: r.get(1)?, due: r.get(2)?, told: r.get(3)?, seen })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn keep_tell(&self, pc: i64, t: &Tell) -> Result<()> {
        let seen = t.seen.as_ref().map(serde_json::to_string).transpose()?;
        self.conn.execute(
            "INSERT INTO sharing_tells (pc, game, name, due, told, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(pc, game) DO UPDATE SET name = excluded.name, due = excluded.due, told = excluded.told,
                seen = excluded.seen",
            params![pc, t.game, t.name, t.due, t.told, seen],
        )?;
        Ok(())
    }

    /// What the PC `pc` said it has, and wasn't got yet.
    pub fn news(&self, pc: i64) -> Result<Vec<News>> {
        let mut st =
            self.conn.prepare("SELECT theirs, digest, at, asked FROM sharing_news WHERE pc = ?1 ORDER BY at")?;
        let rows =
            st.query_map([pc], |r| Ok(News { theirs: r.get(0)?, digest: r.get(1)?, at: r.get(2)?, asked: r.get(3)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn keep_news(&self, pc: i64, n: &News) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sharing_news (pc, theirs, digest, at, asked) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(pc, theirs) DO UPDATE SET digest = excluded.digest, at = excluded.at, asked = excluded.asked",
            params![pc, n.theirs, n.digest, n.at, n.asked],
        )?;
        Ok(())
    }

    /// All of one message, written once.
    pub fn keep_all_news(&self, pc: i64, news: &[News]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        news.iter().try_for_each(|n| self.keep_news(pc, n))?;
        Ok(tx.commit()?)
    }

    /// What it said of its games `theirs` is over.
    pub fn drop_news(&self, pc: i64, theirs: &[GameId]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for id in theirs {
            self.conn.execute("DELETE FROM sharing_news WHERE pc = ?1 AND theirs = ?2", params![pc, id])?;
        }
        Ok(tx.commit()?)
    }

    /// The games here that something is remembered of with the PC `pc`.
    pub fn shared_games(&self, pc: i64) -> Result<Vec<Shared>> {
        let mut st = self.conn.prepare("SELECT game, name, theirs, note FROM sharing_games WHERE pc = ?1")?;
        let rows = st.query_map([pc], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<GameId>>(2)?, r.get::<_, Option<String>>(3)?))
        })?;
        let of = |(game, name, picked, note): (String, String, Option<GameId>, Option<String>)| {
            let note: Option<Note> = note.and_then(|n| serde_json::from_str(&n).ok());
            let theirs = which(picked, note.as_ref())?;
            Some(Shared { game, name, theirs, note: note.filter(|n| Some(n.game) == theirs) })
        };
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter_map(of).collect())
    }

    /// What is remembered of `game` and the PC `pc`. Nothing when that was of another game: a launcher may give
    /// a number out again.
    pub fn shared_game(&self, pc: i64, game: &GameRef) -> Result<SharedGame> {
        let row = self
            .conn
            .query_row(
                "SELECT theirs, their_name, note FROM sharing_games WHERE pc = ?1 AND game = ?2 AND name = ?3",
                params![pc, game.key(), game.name],
                |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
            )
            .optional()?;
        let Some((theirs, name, note)) = row else { return Ok(SharedGame::default()) };
        // (A note that can't be read is none: then the player is asked.)
        let note = note.and_then(|n| serde_json::from_str(&n).ok());
        Ok(SharedGame { picked: theirs.map(|id| (id != NONE).then_some((id, name))), note })
    }

    fn shared_game_row(&self, pc: i64, game: &GameRef) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sharing_games (pc, game, name) VALUES (?1, ?2, ?3)
             ON CONFLICT(pc, game) DO UPDATE SET name = excluded.name, theirs = NULL, their_name = '', note = NULL
             WHERE name <> excluded.name",
            params![pc, game.key(), game.name],
        )?;
        Ok(())
    }

    /// `game` and its like on the PC `pc` are in step.
    pub fn keep_note(&self, pc: i64, game: &GameRef, note: &Note) -> Result<()> {
        self.shared_game_row(pc, game)?;
        let note = serde_json::to_string(note)?;
        self.conn
            .execute("UPDATE sharing_games SET note = ?3 WHERE pc = ?1 AND game = ?2", params![pc, game.key(), note])?;
        Ok(())
    }

    /// The player said what `game` is on the PC `pc` (None: nothing there). What was noted was of another.
    pub fn pick_game(&self, pc: i64, game: &GameRef, theirs: Option<(GameId, &str)>) -> Result<()> {
        self.shared_game_row(pc, game)?;
        let (id, name) = theirs.unwrap_or((NONE, ""));
        self.conn.execute(
            "UPDATE sharing_games SET theirs = ?3, their_name = ?4, note = NULL WHERE pc = ?1 AND game = ?2",
            params![pc, game.key(), id, name],
        )?;
        Ok(())
    }

    /// Forget the PCs paired before `then` that were never connected since.
    pub fn forget_half_paired(&self, then: i64) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM sharing_pcs WHERE seen IS NULL AND paired < ?1", [then])?)
    }

    pub fn shared_networks(&self) -> Result<Vec<SharedNetwork>> {
        let mut st =
            self.conn.prepare("SELECT profile, gateway, name, announced FROM sharing_networks ORDER BY rowid")?;
        let rows = st.query_map([], |r| {
            Ok(SharedNetwork { profile: r.get(0)?, gateway: r.get(1)?, name: r.get(2)?, announced: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Share on this network too. One that is known keeps what it is announced as.
    pub fn share_on(&self, n: &SharedNetwork) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sharing_networks (profile, gateway, name, announced) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(profile, gateway) DO UPDATE SET name = excluded.name",
            params![n.profile, n.gateway, n.name, n.announced],
        )?;
        Ok(())
    }

    pub fn stop_sharing_on(&self, profile: &str, gateway: &str) -> Result<()> {
        self.conn.execute("DELETE FROM sharing_networks WHERE profile = ?1 AND gateway = ?2", [profile, gateway])?;
        Ok(())
    }
}

/// The tables are there (tests: a library from before them gets them).
#[cfg(test)]
fn has_tables(conn: &rusqlite::Connection) -> bool {
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name LIKE 'sharing_%'", [], |r| {
            r.get(0)
        })
        .unwrap();
    n == 12
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::db::Db;
    use crate::sharing::identity::Identity;

    pub fn key() -> PublicKey {
        Identity::read(&Identity::new_key().unwrap()).unwrap().public()
    }

    #[test]
    fn an_older_library_gets_the_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let db = Db::open(&path).unwrap();
            db.conn
                .execute_batch(
                    "DROP TABLE sharing_pcs; DROP TABLE sharing_networks; DROP TABLE sharing_games;
                     DROP TABLE sharing_tells; DROP TABLE sharing_news;",
                )
                .unwrap();
            assert!(!has_tables(&db.conn));
        }
        assert!(has_tables(&Db::open(&path).unwrap().conn));
    }

    /// From the first Lodestar that shared: its PCs stay paired, with nothing going by itself. It can still read them.
    #[test]
    fn pcs_paired_before_stay_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let laptop = key();
        {
            let db = Db::open(&path).unwrap();
            db.add_paired_pc(&laptop, "Laptop", "192.168.1.20:1", 1).unwrap();
            db.take_from(1, true).unwrap();
            db.conn
                .execute_batch(
                    "ALTER TABLE sharing_pcs DROP COLUMN by_itself; ALTER TABLE sharing_pcs DROP COLUMN gives;
                     ALTER TABLE sharing_pcs DROP COLUMN gives_pc; ALTER TABLE sharing_pcs DROP COLUMN shows;
                     ALTER TABLE sharing_pcs DROP COLUMN saves; ALTER TABLE sharing_pcs DROP COLUMN in_step;
                     ALTER TABLE sharing_copies DROP COLUMN about;
                     INSERT INTO sharing_copies (copy, pc) VALUES ('old', 1);
                     DROP TABLE sharing_tells; DROP TABLE sharing_news;",
                )
                .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let pc = db.paired_pcs().unwrap().remove(0);
        assert_eq!((pc.key, pc.takes, pc.saves, pc.gives, pc.gives_pc), (laptop, true, SavesWith::Ask, false, false));
        assert!(pc.shows, "that PC decides what it gives");
        assert!(!pc.in_step);
        let old = Copying { copy: "old".into(), pc: 1, paused: false, about: None };
        assert_eq!(db.copies().unwrap(), [old]);
        db.share_saves(pc.id, SavesWith::Themselves).unwrap();
        db.give_games_to(pc.id, true).unwrap();
        assert!(!db.paired_pcs().unwrap()[0].gives_pc, "a permission of its own");
        db.show_games_of(pc.id, false).unwrap();
        assert!(!db.paired_pcs().unwrap()[0].shows);
        db.give_pc_games_to(pc.id, true).unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert!(db.paired_pcs().unwrap()[0].gives_pc);
        db.give_games_to(pc.id, true).unwrap();
        assert!(db.paired_pcs().unwrap()[0].gives_pc, "asked for again");
        for on in [false, true] {
            db.give_games_to(pc.id, on).unwrap();
            assert!(!db.paired_pcs().unwrap()[0].gives_pc, "gone with the first");
        }
        db.give_pc_games_to(pc.id, true).unwrap();
        assert!(db.paired_pcs().unwrap()[0].saves == SavesWith::Themselves && db.paired_pcs().unwrap()[0].gives);
        // As that Lodestar pairs one.
        let row = "INSERT INTO sharing_pcs (key, name, address, paired) VALUES (?1, 'Deck', '', 2)";
        db.conn.execute(row, [key().text()]).unwrap();
        assert!(db.paired_pcs().unwrap()[1].saves == SavesWith::Off && !db.paired_pcs().unwrap()[1].gives);
    }

    /// From a Lodestar where saves went by themselves or by hand: that stays, but for a PC whose saves went nowhere as
    /// save backups were off. Once, and that Lodestar reads and switches its own afterwards.
    #[test]
    fn what_saves_did_with_a_pc_stays_after_the_update() {
        for went in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("library.db");
            {
                let db = Db::open(&path).unwrap();
                for name in ["Laptop", "Deck"] {
                    db.add_paired_pc(&key(), name, "", 1).unwrap();
                }
                let before =
                    "UPDATE sharing_pcs SET by_itself = 1 WHERE id = 1; ALTER TABLE sharing_pcs DROP COLUMN saves;";
                db.conn.execute_batch(before).unwrap();
            }
            let all = |db: &Db| db.paired_pcs().unwrap().iter().map(|p| p.saves).collect::<Vec<_>>();
            let db = Db::open(&path).unwrap();
            db.settle_saves(went).unwrap();
            let first = if went { SavesWith::Themselves } else { SavesWith::Ask };
            assert_eq!(all(&db), [first, SavesWith::Ask]);
            // Paired since: off, and never settled.
            db.add_paired_pc(&key(), "New", "", 2).unwrap();
            drop(db);
            let db = Db::open(&path).unwrap();
            db.settle_saves(!went).unwrap();
            assert_eq!(all(&db), [first, SavesWith::Ask, SavesWith::Off]);
            db.share_saves(2, SavesWith::Off).unwrap();
            db.share_saves(3, SavesWith::Themselves).unwrap();
            assert_eq!(all(&db), [first, SavesWith::Off, SavesWith::Themselves]);
            // The earlier Lodestar: what it reads, and its switch.
            let old = "SELECT id, key, name, address, paired, seen, takes, by_itself, gives, gives_pc FROM sharing_pcs";
            let read = || {
                let mut st = db.conn.prepare(old).unwrap();
                let v = st.query_map([], |r| r.get::<_, bool>(7)).unwrap().collect::<rusqlite::Result<Vec<_>>>();
                v.unwrap()
            };
            assert_eq!(read(), [went, false, true]);
            db.conn.execute("UPDATE sharing_pcs SET by_itself = NOT by_itself", []).unwrap();
            assert_eq!(all(&db)[1..], [SavesWith::Themselves, SavesWith::Ask], "off there: asked for here");
        }
    }

    #[test]
    fn copies_keep_their_order_and_go_with_their_pc() {
        let db = Db::open_memory().unwrap();
        let (a, b) = (key(), key());
        db.add_paired_pc(&a, "Desktop", "", 1).unwrap();
        db.add_paired_pc(&b, "Deck", "", 1).unwrap();
        let about = |pc, rom| About {
            pc,
            game: 5,
            name: "Q".into(),
            into: "/g".into(),
            main: "Q/q".into(),
            rom,
            proton: None,
            saves: false,
            prefix: None,
        };
        for (copy, pc, rom) in [("z", 1, true), ("a", 2, true), ("m", 1, false)] {
            db.add_copy(copy, &about(pc, rom)).unwrap();
        }
        db.pause_copy("a", true).unwrap();
        // (An emulated game is found by a scan, so nothing more is kept of it.)
        let of =
            |c: &str, pc, paused| Copying { copy: c.into(), pc, paused, about: (c == "m").then(|| about(pc, false)) };
        assert_eq!(db.copies().unwrap(), [of("z", 1, false), of("a", 2, true), of("m", 1, false)]);
        db.forget_copy("z").unwrap();
        db.remove_paired_pc(&b).unwrap();
        assert_eq!(db.copies().unwrap(), [of("m", 1, false)]);
    }

    #[test]
    fn what_a_pc_is_told_of_and_says_goes_with_it() {
        let db = Db::open_memory().unwrap();
        let laptop = key();
        db.add_paired_pc(&laptop, "Laptop", "", 1).unwrap();
        let pc = db.paired_pcs().unwrap()[0].id;
        let tell = Tell { game: "steam-1".into(), name: "Quest".into(), due: true, told: 0, seen: None };
        db.keep_tell(pc, &tell).unwrap();
        assert_eq!((db.tells(pc).unwrap(), db.tells(pc + 1).unwrap()), (vec![tell.clone()], vec![]));
        let told = Tell { due: false, told: 7, seen: Some(Seen::default()), ..tell };
        db.keep_tell(pc, &told).unwrap();
        assert_eq!(db.tells(pc).unwrap(), [told]);
        let news = News { theirs: 4, digest: "a".into(), at: 5, asked: 6 };
        db.keep_news(pc, &news).unwrap();
        let newer = News { digest: "b".into(), at: 8, asked: 0, ..news };
        db.keep_news(pc, &newer).unwrap();
        let more = [5, 6].map(|theirs| News { theirs, ..newer.clone() });
        db.keep_all_news(pc, &more).unwrap();
        assert_eq!(db.news(pc).unwrap().len(), 3);
        db.drop_news(pc, &[5, 6]).unwrap();
        assert_eq!(db.news(pc).unwrap(), [newer]);
        db.remove_paired_pc(&laptop).unwrap();
        assert!(db.tells(pc).unwrap().is_empty() && db.news(pc).unwrap().is_empty());
    }

    #[test]
    fn games_known_on_both_pcs_are_listed() {
        let db = Db::open_memory().unwrap();
        db.add_paired_pc(&key(), "Laptop", "", 1).unwrap();
        let game = |id: &str| GameRef { source: "steam".into(), source_id: id.into(), name: format!("Game {id}") };
        let note = |game| Note { game, at: 5, ..Default::default() };
        db.keep_note(1, &game("1"), &note(11)).unwrap();
        db.pick_game(1, &game("2"), Some((12, "Game"))).unwrap();
        db.pick_game(1, &game("3"), None).unwrap();
        // The player picked another one since: the note is of the one before.
        db.pick_game(1, &game("4"), Some((14, "Game"))).unwrap();
        db.keep_note(1, &game("4"), &note(44)).unwrap();
        let mut all = db.shared_games(1).unwrap();
        all.sort_by_key(|g| g.game.clone());
        let of =
            |id: &str, theirs, note| Shared { game: format!("steam-{id}"), name: format!("Game {id}"), theirs, note };
        assert_eq!(
            all,
            [of("1", Some(11), Some(note(11))), of("2", Some(12), None), of("3", None, None), of("4", Some(14), None)]
        );
    }

    #[test]
    fn a_paired_pc_is_kept_until_removed() {
        let db = Db::open_memory().unwrap();
        let (a, b) = (key(), key());
        db.add_paired_pc(&a, "Laptop", "192.168.1.20:1", 100).unwrap();
        db.add_paired_pc(&b, "Deck", "", 200).unwrap();
        db.paired_pc_seen(&a, "Travel PC", "", 300).unwrap();
        let pcs = db.paired_pcs().unwrap();
        assert_eq!(
            (pcs[0].name.as_str(), pcs[0].address.as_str(), pcs[0].seen),
            ("Travel PC", "192.168.1.20:1", Some(300))
        );
        assert_eq!((pcs[1].key, pcs[1].seen), (b, None));
        // Paired again: the same PC.
        db.add_paired_pc(&a, "Laptop", "192.168.1.21:1", 400).unwrap();
        assert_eq!(db.paired_pcs().unwrap()[0].id, pcs[0].id);
        // A half-done one goes by itself, a connected one doesn't.
        assert_eq!(db.forget_half_paired(300).unwrap(), 1);
        db.remove_paired_pc(&a).unwrap();
        assert_eq!(db.paired_pcs().unwrap(), []);
        // Its number isn't given to another.
        db.add_paired_pc(&key(), "New", "", 500).unwrap();
        assert!(db.paired_pcs().unwrap()[0].id > pcs[1].id);
    }

    #[test]
    fn a_games_note_and_pick_are_kept_for_that_game_and_pc() {
        let db = Db::open_memory().unwrap();
        let laptop = key();
        db.add_paired_pc(&laptop, "Laptop", "", 1).unwrap();
        let pc = db.paired_pcs().unwrap()[0].id;
        let game = |name: &str| GameRef { source: "lutris".into(), source_id: "12".into(), name: name.into() };
        let quest = game("Quest");
        assert_eq!(db.shared_game(pc, &quest).unwrap(), SharedGame::default());
        let note = Note { at: 5, earlier: vec!["x".into()], ..Default::default() };
        db.keep_note(pc, &quest, &note).unwrap();
        assert_eq!(db.shared_game(pc, &quest).unwrap(), SharedGame { picked: None, note: Some(note.clone()) });
        assert_eq!(db.shared_game(pc + 1, &quest).unwrap(), SharedGame::default());
        // Another game there: the note was of the one before.
        db.pick_game(pc, &quest, Some((44, "Quest 1"))).unwrap();
        let picked = Some(Some((44, "Quest 1".to_string())));
        assert_eq!(db.shared_game(pc, &quest).unwrap(), SharedGame { picked: picked.clone(), note: None });
        db.keep_note(pc, &quest, &note).unwrap();
        assert_eq!(db.shared_game(pc, &quest).unwrap(), SharedGame { picked, note: Some(note.clone()) });
        db.pick_game(pc, &quest, None).unwrap();
        assert_eq!(db.shared_game(pc, &quest).unwrap().picked, Some(None));
        // Lutris gave its number to another game.
        assert_eq!(db.shared_game(pc, &game("Racer")).unwrap(), SharedGame::default());
        db.keep_note(pc, &game("Racer"), &note).unwrap();
        assert_eq!(db.shared_game(pc, &game("Racer")).unwrap().picked, None);
        assert_eq!(db.shared_game(pc, &quest).unwrap(), SharedGame::default());
        // It goes with the PC.
        db.take_from(pc, true).unwrap();
        assert!(db.paired_pcs().unwrap()[0].takes);
        db.remove_paired_pc(&laptop).unwrap();
        assert_eq!(db.shared_game(pc, &game("Racer")).unwrap(), SharedGame::default());
    }

    #[test]
    fn a_new_key_of_ones_own_unpairs_all() {
        let db = Db::open_memory().unwrap();
        assert_eq!(db.sharing_key().unwrap(), None);
        let (old, new) = (key(), key());
        db.set_sharing_key(&old).unwrap();
        db.add_paired_pc(&key(), "Laptop", "", 1).unwrap();
        db.set_sharing_key(&new).unwrap();
        assert_eq!(db.sharing_key().unwrap(), Some(new));
        assert_eq!(db.paired_pcs().unwrap(), []);
        // One that can't be read isn't "none": a new one would unpair all PCs again.
        db.kv_set(OWN_KEY, "?").unwrap();
        assert!(db.sharing_key().is_err());
    }

    #[test]
    fn networks_are_known_by_profile_and_router() {
        let db = Db::open_memory().unwrap();
        let home = |gateway: &str, announced: &str| SharedNetwork {
            profile: "u1".into(),
            gateway: gateway.into(),
            name: "Home".into(),
            announced: announced.into(),
        };
        db.share_on(&home("aa", "one")).unwrap();
        db.share_on(&home("bb", "two")).unwrap();
        db.share_on(&home("aa", "three")).unwrap();
        assert_eq!(db.shared_networks().unwrap(), [home("aa", "one"), home("bb", "two")]);
        db.stop_sharing_on("u1", "aa").unwrap();
        assert_eq!(db.shared_networks().unwrap(), [home("bb", "two")]);
    }
}
