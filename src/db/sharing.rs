//! What sharing between the player's own PCs remembers (`sharing`): the public half of this
//! Lodestar's key, the paired PCs and the networks it shares on. The private half is with the
//! other keys (`secrets`), never here. An older Lodestar never reads these tables.
#![allow(dead_code)] // (Used once PCs ask each other for saves.)

use crate::model::GameId;
use crate::saves::archive::GameRef;
use crate::saves::received::note::Note;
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
        takes INTEGER NOT NULL DEFAULT 0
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
    );";

/// `sharing_games.theirs`: the game isn't there, by the player's word.
const NONE: GameId = -1;

/// Where the public half of this Lodestar's own key is (kv).
const OWN_KEY: &str = "sharing_public_key";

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
        tx.execute("DELETE FROM sharing_games", [])?;
        tx.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![OWN_KEY, key.text()],
        )?;
        Ok(tx.commit()?)
    }

    pub fn paired_pcs(&self) -> Result<Vec<PairedPc>> {
        let mut st =
            self.conn.prepare("SELECT id, key, name, address, paired, seen, takes FROM sharing_pcs ORDER BY id")?;
        let rows = st.query_map([], |r| {
            let key = PublicKey::parse(&r.get::<_, String>(1)?);
            let (id, name, address) = (r.get(0)?, r.get(2)?, r.get(3)?);
            let (paired, seen, takes) = (r.get(4)?, r.get(5)?, r.get(6)?);
            Ok(key.map(|key| PairedPc { id, key, name, address, paired, seen, takes }))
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
        tx.execute("DELETE FROM sharing_games WHERE pc IN (SELECT id FROM sharing_pcs WHERE key = ?1)", [key.text()])?;
        tx.execute("DELETE FROM sharing_pcs WHERE key = ?1", [key.text()])?;
        Ok(tx.commit()?)
    }

    /// Whether saves the PC `pc` wants to send are taken without asking.
    pub fn take_from(&self, pc: i64, takes: bool) -> Result<()> {
        self.conn.execute("UPDATE sharing_pcs SET takes = ?2 WHERE id = ?1", params![pc, takes])?;
        Ok(())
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
    n == 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::sharing::identity::Identity;

    fn key() -> PublicKey {
        Identity::read(&Identity::new_key().unwrap()).unwrap().public()
    }

    #[test]
    fn an_older_library_gets_the_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let db = Db::open(&path).unwrap();
            db.conn
                .execute_batch("DROP TABLE sharing_pcs; DROP TABLE sharing_networks; DROP TABLE sharing_games;")
                .unwrap();
            assert!(!has_tables(&db.conn));
        }
        assert!(has_tables(&Db::open(&path).unwrap().conn));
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
