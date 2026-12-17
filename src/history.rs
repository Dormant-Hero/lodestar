//! Play history: one record per play session (when it started, how long it lasted, how it
//! ended), kept in the library's `sessions` table and in memory for the game page, the
//! Statistics page and controller mode's "Play history" list.
//!
//! A session's length is the same awake time its game's playtime gets (`awake.rs`). Sessions
//! exist only from the version that started keeping them: older playtime has no dates and stays
//! in the totals alone.

use crate::model::GameId;
use std::collections::HashMap;

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The game ended by itself (the player quit in the game).
    Closed,
    /// The player stopped it from Lodestar (Stop, or "Quit game" in the in-game menu).
    Stopped,
}

impl Ended {
    /// The word kept in the library. Unknown words (a later Lodestar's) read as `Closed`.
    pub fn key(self) -> &'static str {
        match self {
            Ended::Closed => "closed",
            Ended::Stopped => "stopped",
        }
    }

    pub fn from_key(s: &str) -> Ended {
        match s {
            "stopped" => Ended::Stopped,
            _ => Ended::Closed,
        }
    }
}

/// One play session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub game: GameId,
    /// Unix seconds.
    pub started: i64,
    /// Awake time played.
    pub secs: u64,
    pub ended: Ended,
}

/// Every recorded session, by game, oldest first.
#[derive(Clone, Debug, Default)]
pub struct History {
    by_game: HashMap<GameId, Vec<Session>>,
    /// Bumped on every change, for caches (the Statistics page).
    pub generation: u64,
}

impl History {
    #[cfg(test)]
    pub fn new(sessions: Vec<Session>) -> History {
        let mut h = History::default();
        h.replace(sessions);
        h
    }

    /// Replace everything (the library was read again: a fold may have moved sessions).
    pub fn replace(&mut self, sessions: Vec<Session>) {
        self.by_game.clear();
        for s in sessions {
            self.by_game.entry(s.game).or_default().push(s);
        }
        for v in self.by_game.values_mut() {
            v.sort_by_key(|s| s.started);
        }
        self.generation += 1;
    }

    pub fn push(&mut self, s: Session) {
        let v = self.by_game.entry(s.game).or_default();
        let at = v.partition_point(|o| o.started <= s.started);
        v.insert(at, s);
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(game: GameId, started: i64, secs: u64) -> Session {
        Session { game, started, secs, ended: Ended::Closed }
    }

    #[test]
    fn sessions_stay_in_order_per_game() {
        let starts = |h: &History, id| h.by_game[&id].iter().map(|s| s.started).collect::<Vec<_>>();
        let mut h = History::new(vec![s(1, 300, 10), s(2, 100, 5), s(1, 100, 20)]);
        assert_eq!(starts(&h, 1), [100, 300]);
        let g = h.generation;
        h.push(s(1, 200, 30));
        assert_eq!(starts(&h, 1), [100, 200, 300]);
        assert!(h.generation > g);
        assert_eq!(starts(&h, 2), [100]);
    }

    #[test]
    fn unknown_endings_read_as_closed() {
        for e in [Ended::Closed, Ended::Stopped] {
            assert_eq!(Ended::from_key(e.key()), e);
        }
        assert_eq!(Ended::from_key("paused"), Ended::Closed);
    }
}
