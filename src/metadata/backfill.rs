//! Background lookups for games looked up before a source was set up or switched on (IGDB,
//! Wikipedia, exact-title matching): the app side's bookkeeping. Which games had theirs is kept
//! in the DB `kv` as JSON, so each game is asked once, ever, per `key` (the credentials or the
//! setting the list is for); a session queues them once.

use crate::db::Db;
use crate::model::{Game, GameId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashSet;

/// A list's key and how it is named in the saved JSON. The names are the ones older builds
/// wrote and read (Wikipedia's is `prefer`), so a list survives an update either way.
pub trait DoneKey: Copy + PartialEq + Default + Serialize + DeserializeOwned {
    const FIELD: &'static str = "key";
}

impl DoneKey for u64 {}
impl DoneKey for () {}
impl DoneKey for bool {
    const FIELD: &'static str = "prefer";
}

/// The games asked so far, for `key`.
#[derive(Debug, Default)]
pub struct Done<K> {
    pub key: K,
    pub done: HashSet<GameId>,
}

impl<K: DoneKey> Done<K> {
    /// Read from the saved JSON; a broken or missing part is the default (an empty list).
    pub fn from_json(s: &str) -> Done<K> {
        let v: Value = serde_json::from_str(s).unwrap_or(Value::Null);
        let key = v.get(K::FIELD).and_then(|k| serde_json::from_value(k.clone()).ok()).unwrap_or_default();
        let done = v.get("done").and_then(|d| serde_json::from_value(d.clone()).ok()).unwrap_or_default();
        Done { key, done }
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(&serde_json::json!({ K::FIELD: self.key, "done": self.done }))
    }
}

/// One source's backfill. Off in screenshot / test runs.
#[derive(Debug)]
pub struct Backfill<K> {
    pub enabled: bool,
    /// The DB `kv` key the list is saved under, and the source's name for log lines.
    kv: &'static str,
    what: &'static str,
    /// Loaded from the DB on first use.
    state: Option<Done<K>>,
    /// The key the games were queued for this session.
    queued_for: Option<K>,
    /// Every game is asked, not only those looked up before (`for_every_game`).
    every_game: bool,
}

impl<K: DoneKey> Backfill<K> {
    pub fn new(kv: &'static str, what: &'static str) -> Backfill<K> {
        Backfill { enabled: false, kv, what, state: None, queued_for: None, every_game: false }
    }

    /// Ask every game, also those never looked up (a download of its own, not a gap in an
    /// earlier lookup).
    pub fn for_every_game(mut self) -> Backfill<K> {
        self.every_game = true;
        self
    }

    /// Queue the games not asked yet again when next asked (`games_to_ask`).
    pub fn requeue(&mut self) {
        self.queued_for = None;
    }

    /// Start over: no game was asked (saved at once), and the games are queued again.
    pub fn forget(&mut self, db: &Db) {
        self.state = Some(Done::default());
        self.queued_for = None;
        if let Err(e) = db.kv_set(self.kv, "{}") {
            log::warn!("{}: saving lookups: {e:#}", self.what);
        }
    }

    /// The games still to ask for `key`: every game not hidden, not asked before and looked up
    /// before (the ones never looked up go through the ordinary lookup). Empty after the first
    /// call of a session for `key`, before the library is loaded, and while the backfill is off.
    /// A new key starts the list over, unless `keep_done` (the games asked stay asked).
    pub fn games_to_ask<'a>(&mut self, db: &Db, key: K, games: &'a [Game], keep_done: bool) -> Vec<&'a Game> {
        if !self.enabled || games.is_empty() || self.queued_for == Some(key) {
            return vec![];
        }
        self.queued_for = Some(key);
        let st = self.state.get_or_insert_with(|| db.kv_get(self.kv).map(|s| Done::from_json(&s)).unwrap_or_default());
        if st.key != key {
            if !keep_done {
                st.done.clear();
            }
            st.key = key;
        }
        games
            .iter()
            .filter(|g| {
                !g.hidden && !st.done.contains(&g.id) && (self.every_game || matches!(db.fetched_at(g.id), Ok(Some(_))))
            })
            .collect()
    }

    /// Game `id` may be asked again (from the next session on): its answer was replaced.
    pub fn unmark(&mut self, db: &Db, id: GameId) {
        let kv = self.kv;
        let st = self.state.get_or_insert_with(|| db.kv_get(kv).map(|s| Done::from_json(&s)).unwrap_or_default());
        if st.done.remove(&id) {
            self.save(db);
        }
    }

    fn save(&self, db: &Db) {
        let Some(st) = self.state.as_ref() else { return };
        match st.to_json() {
            Ok(s) => {
                if let Err(e) = db.kv_set(self.kv, &s) {
                    log::warn!("{}: saving lookups: {e:#}", self.what);
                }
            }
            Err(e) => log::warn!("{}: saving lookups: {e}", self.what),
        }
    }

    /// Game `id` had its lookup: never asked again for this key (saved at once).
    pub fn mark_done(&mut self, db: &Db, id: GameId) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        if !st.done.insert(id) {
            return;
        }
        self.save(db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Art, Metadata, ScannedGame, Source};

    /// Three games: one looked up, one looked up but hidden, one never looked up.
    fn library() -> (Db, Vec<Game>) {
        let mut db = Db::open_memory().unwrap();
        let scanned: Vec<ScannedGame> =
            ["A", "B", "C"].into_iter().map(|n| ScannedGame::new(Source::Desktop, n, n)).collect();
        db.merge_scan(&scanned, &[Source::Desktop]).unwrap();
        let games = db.load_all().unwrap();
        db.set_fetched(games[0].id, &Art::default(), &Metadata::default()).unwrap();
        db.set_fetched(games[1].id, &Art::default(), &Metadata::default()).unwrap();
        db.set_hidden(games[1].id, true).unwrap();
        let games = db.load_all().unwrap();
        (db, games)
    }

    #[test]
    fn games_are_asked_once_per_key_and_the_list_survives_a_restart() {
        let (db, games) = library();
        let (a, c) = (games[0].id, games[2].id);
        let ids = |v: Vec<&Game>| v.iter().map(|g| g.id).collect::<Vec<_>>();
        let mut b: Backfill<u64> = Backfill::new("test_backfill", "Test");
        assert!(b.games_to_ask(&db, 1, &games, false).is_empty(), "off in tests until enabled");
        b.enabled = true;
        assert!(b.games_to_ask(&db, 1, &[], false).is_empty(), "before the library is loaded");
        assert_eq!(ids(b.games_to_ask(&db, 1, &games, false)), [a], "looked up, not hidden: {c} was never looked up");
        assert!(b.games_to_ask(&db, 1, &games, false).is_empty(), "queued once per session");
        b.mark_done(&db, a);
        // Next session, same key: nothing left. Another key: asked again.
        let mut b: Backfill<u64> = Backfill::new("test_backfill", "Test");
        b.enabled = true;
        assert!(b.games_to_ask(&db, 1, &games, false).is_empty());
        assert_eq!(ids(b.games_to_ask(&db, 2, &games, false)), [a]);
        // A key change that keeps the list (Wikipedia switching "prefer" off): nothing to ask.
        let mut b: Backfill<u64> = Backfill::new("test_backfill", "Test");
        b.enabled = true;
        b.mark_done(&db, a);
        assert!(b.games_to_ask(&db, 3, &games, true).is_empty());
        assert_eq!(ids(b.games_to_ask(&db, 4, &games, false)), [a], "a new list without the kept games");
        // Unmarked: asked again in the next session (saved at once).
        let mut b: Backfill<u64> = Backfill::new("test_backfill", "Test");
        b.enabled = true;
        assert_eq!(ids(b.games_to_ask(&db, 4, &games, false)), [a]);
        b.mark_done(&db, a);
        b.unmark(&db, a);
        let mut b: Backfill<u64> = Backfill::new("test_backfill", "Test");
        b.enabled = true;
        assert_eq!(ids(b.games_to_ask(&db, 4, &games, false)), [a]);
    }

    /// The saved lists keep the names 0.18.8 wrote and read (Wikipedia's key is `prefer`), so
    /// an update or a downgrade never asks a game again.
    #[test]
    fn the_saved_lists_keep_their_old_names() {
        let d = Done::<bool>::from_json(r#"{"prefer":true,"done":[7,9]}"#);
        assert!(d.key && d.done.contains(&7) && d.done.contains(&9));
        let back: Value = serde_json::from_str(&d.to_json().unwrap()).unwrap();
        assert_eq!(back["prefer"], Value::Bool(true));
        assert!(back.get("key").is_none());
        let d = Done::<u64>::from_json(r#"{"key":42,"done":[1]}"#);
        assert_eq!((d.key, d.done.len()), (42, 1));
        assert!(d.to_json().unwrap().contains(r#""key":42"#));
        let d = Done::<()>::from_json(r#"{"done":[1]}"#);
        assert_eq!(d.done.len(), 1);
        // Broken or missing: an empty list, never a crash.
        assert!(Done::<bool>::from_json("{nope").done.is_empty());
        assert!(Done::<u64>::from_json(r#"{"key":"x"}"#).done.is_empty());
    }
}
