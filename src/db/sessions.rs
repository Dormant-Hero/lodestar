//! The `sessions` table: play history (`history.rs`). Added in 0.19; an older Lodestar never
//! reads it, so going back keeps the library working.

use crate::history::{Ended, Session};
use crate::model::GameId;
use anyhow::Result;
use rusqlite::{Connection, params};

/// Created by `Db::init` on every start (`IF NOT EXISTS`). No foreign key: a game's row may go
/// (removed from its library) while its sessions stay; they no longer show anywhere then.
pub(super) const CREATE: &str = "CREATE TABLE IF NOT EXISTS sessions (
        id INTEGER PRIMARY KEY,
        game_id INTEGER NOT NULL,
        started INTEGER NOT NULL,
        secs INTEGER NOT NULL,
        ended TEXT NOT NULL DEFAULT 'closed'
    );
    CREATE INDEX IF NOT EXISTS sessions_game ON sessions (game_id, started);";

/// A session starts when its game is seen running (up to a monitor poll after the launch) while
/// its length counts from the launch, so a quick relaunch can seem to share a second or two with
/// the run before it. More than this is the same play.
const SAME_PLAY_SECS: i64 = 10;

/// Row `from` folds into row `to`: its sessions go with its playtime.
pub(super) fn move_sessions(conn: &Connection, from: i64, to: i64) -> Result<()> {
    conn.execute("UPDATE sessions SET game_id = ?2 WHERE game_id = ?1", params![from, to])?;
    Ok(())
}

impl super::Db {
    /// Game `from` is merged into `to` (`addgame::merge_in_db`): its sessions go with it.
    pub fn move_sessions(&self, from: GameId, to: GameId) -> Result<()> {
        move_sessions(&self.conn, from, to)
    }

    /// A play session ended: keep it, unless one kept already shares more than
    /// [`SAME_PLAY_SECS`] with it. A game runs once at a time, so that is the same play seen by
    /// two Lodestars (a desktop shortcut's `--play` and the library window). False: not kept.
    pub fn add_session(&self, s: &Session) -> Result<bool> {
        let secs = s.secs.min(i64::MAX as u64) as i64;
        let added = self.conn.execute(
            "INSERT INTO sessions (game_id, started, secs, ended) SELECT ?1, ?2, ?3, ?4
             WHERE NOT EXISTS (SELECT 1 FROM sessions
                 WHERE game_id = ?1 AND MIN(?2 + ?3, started + secs) - MAX(?2, started) > ?5)",
            params![s.game, s.started, secs, s.ended.key(), SAME_PLAY_SECS],
        )?;
        Ok(added > 0)
    }

    /// Every session kept. A library without the table (opened read-only, from before play
    /// history) has none.
    pub fn sessions(&self) -> Result<Vec<Session>> {
        let has: bool =
            self.conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sessions'")?.exists([])?;
        if !has {
            return Ok(vec![]);
        }
        let mut st = self.conn.prepare("SELECT game_id, started, secs, ended FROM sessions ORDER BY started")?;
        let rows = st.query_map([], |r| {
            Ok(Session {
                game: r.get::<_, GameId>(0)?,
                started: r.get(1)?,
                secs: r.get::<_, i64>(2)?.max(0) as u64,
                ended: Ended::from_key(&r.get::<_, String>(3)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::history::{Ended, Session};
    use crate::model::{DroppedShortcut, ScannedGame, Source};

    fn session(game: i64, started: i64, secs: u64, ended: Ended) -> Session {
        Session { game, started, secs, ended }
    }

    /// One play seen by two Lodestars is kept once; plays one after the other are all kept.
    #[test]
    fn a_session_overlapping_a_kept_one_is_the_same_play() {
        let db = Db::open_memory().unwrap();
        assert!(db.add_session(&session(7, 1_000, 600, Ended::Closed)).unwrap());
        assert!(!db.add_session(&session(7, 1_003, 597, Ended::Closed)).unwrap(), "the same play");
        assert!(!db.add_session(&session(7, 900, 120, Ended::Closed)).unwrap(), "20 s of it");
        assert!(db.add_session(&session(7, 1_598, 60, Ended::Closed)).unwrap(), "a quick relaunch");
        assert!(db.add_session(&session(7, 900, 100, Ended::Closed)).unwrap(), "right before it");
        assert!(db.add_session(&session(8, 1_000, 600, Ended::Closed)).unwrap(), "another game");
        assert_eq!(db.sessions().unwrap().len(), 4);
    }

    #[test]
    fn sessions_are_kept_and_read_back() {
        let db = Db::open_memory().unwrap();
        db.add_session(&session(7, 2_000, 3_600, Ended::Stopped)).unwrap();
        db.add_session(&session(7, 1_000, 60, Ended::Closed)).unwrap();
        assert_eq!(
            db.sessions().unwrap(),
            vec![session(7, 1_000, 60, Ended::Closed), session(7, 2_000, 3_600, Ended::Stopped)]
        );
    }

    #[test]
    fn a_library_from_before_play_history_gets_the_table_and_keeps_its_games() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        {
            let mut db = Db::open(&path).unwrap();
            db.merge_scan(&[ScannedGame::new(Source::Steam, "10", "Portal")], &[Source::Steam]).unwrap();
            // What an older Lodestar left: no sessions table.
            db.exec_for_test("DROP TABLE sessions;").unwrap();
            assert!(db.sessions().unwrap().is_empty(), "no table reads as no sessions");
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.load_all().unwrap().len(), 1);
        let id = db.load_all().unwrap()[0].id;
        db.add_session(&session(id, 5, 6, Ended::Closed)).unwrap();
        assert_eq!(db.sessions().unwrap().len(), 1);
    }

    #[test]
    fn sessions_follow_a_row_folded_into_another() {
        let mut db = Db::open_memory().unwrap();
        let stores = [Source::Epic, Source::Gog, Source::Amazon, Source::Heroic, Source::Desktop];
        let hades = ScannedGame::new(Source::Epic, "Hades", "Hades");
        let rl = ScannedGame::new(Source::Epic, "Sugar", "Rocket League");
        let menu = ScannedGame::new(Source::Desktop, "hades.desktop", "Hades");
        db.merge_scan(&[hades, rl.clone(), menu], &stores).unwrap();
        let all = db.load_all().unwrap();
        let id = |src: Source| all.iter().find(|g| g.source == src && g.name == "Hades").unwrap().id;
        let (epic, dup) = (id(Source::Epic), id(Source::Desktop));
        db.add_playtime(dup, 90).unwrap();
        db.add_session(&session(dup, 1, 90, Ended::Closed)).unwrap();
        db.add_session(&session(epic, 2, 30, Ended::Closed)).unwrap();
        // The menu entry turns out to be a shortcut into the Epic game: its row folds into it.
        let dropped = [DroppedShortcut {
            shortcut: (Source::Desktop, "hades.desktop".into()),
            target: (Source::Heroic, "Hades".into()),
        }];
        db.merge_scan_with_shortcuts(&[rl], &stores, &dropped).unwrap();
        assert!(db.get(dup).unwrap().is_none());
        assert_eq!(
            db.sessions().unwrap().iter().map(|s| (s.game, s.secs)).collect::<Vec<_>>(),
            [(epic, 90), (epic, 30)]
        );
    }
}
