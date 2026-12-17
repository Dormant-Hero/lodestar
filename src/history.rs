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

    /// The sessions of `id`, oldest first.
    pub fn of_game(&self, id: GameId) -> &[Session] {
        self.by_game.get(&id).map_or(&[], Vec::as_slice)
    }
}

/// Local time of a unix time: (year, month 1-12, day 1-31, hour, minute, weekday 0 = Sunday).
/// The app passes [`local`]; tests pass a fixed zone.
pub type LocalTime = fn(i64) -> (i64, u32, u32, u32, u32, u32);

/// The player's own time zone.
pub fn local(ts: i64) -> (i64, u32, u32, u32, u32, u32) {
    crate::theme::render::bind::local_time(ts)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// When a session started, for its row: "Tue 16 Dec, 20:15", with the year when it isn't this
/// year's ("Mon 15 Dec 2025, 20:15").
pub fn when_text(ts: i64, now: i64, tz: LocalTime) -> String {
    let (y, m, d, hh, mm, wd) = tz(ts);
    let year = if y == tz(now).0 { String::new() } else { format!(" {y}") };
    format!("{} {d} {}{year}, {hh:02}:{mm:02}", WEEKDAYS[wd as usize % 7], MONTHS[(m - 1) as usize % 12])
}

/// "16 Dec 2026": the day a game's history begins.
pub fn date_text(ts: i64, tz: LocalTime) -> String {
    let (y, m, d, ..) = tz(ts);
    format!("{d} {} {y}", MONTHS[(m - 1) as usize % 12])
}

/// "12 sessions since 3 Dec 2026".
pub fn count_line(sessions: &[Session], tz: LocalTime) -> String {
    let n = sessions.len();
    let first = sessions.first().map(|s| date_text(s.started, tz)).unwrap_or_default();
    format!("{n} session{} since {first}", if n == 1 { "" } else { "s" })
}

/// One row's text: when (and how it ended, when it was stopped), and how long.
pub fn row_text(s: &Session, now: i64, tz: LocalTime) -> (String, String) {
    let mut when = when_text(s.started, now, tz);
    if s.ended == Ended::Stopped {
        when.push_str("  ·  stopped in Lodestar");
    }
    (when, crate::model::format_playtime(s.secs))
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
        assert_eq!(h.of_game(1).len(), 3);
        assert!(h.of_game(9).is_empty());
    }

    #[test]
    fn unknown_endings_read_as_closed() {
        for e in [Ended::Closed, Ended::Stopped] {
            assert_eq!(Ended::from_key(e.key()), e);
        }
        assert_eq!(Ended::from_key("paused"), Ended::Closed);
    }

    /// UTC, so the tests don't depend on the machine's zone.
    fn utc(ts: i64) -> (i64, u32, u32, u32, u32, u32) {
        let day = ts.div_euclid(86_400);
        let (y, m, d) = crate::model::civil_from_days(day);
        let secs = ts.rem_euclid(86_400);
        (y, m, d, (secs / 3600) as u32, ((secs % 3600) / 60) as u32, (day + 4).rem_euclid(7) as u32)
    }

    /// Unix time of a UTC date and time.
    fn at(y: i64, m: u32, d: u32, hh: i64, mm: i64) -> i64 {
        crate::model::days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60
    }

    #[test]
    fn dates_read_plainly() {
        let now = at(2026, 12, 17, 12, 0);
        assert_eq!(when_text(at(2026, 12, 16, 20, 5), now, utc), "Wed 16 Dec, 20:05");
        assert_eq!(when_text(at(2025, 12, 15, 8, 0), now, utc), "Mon 15 Dec 2025, 08:00");
        assert_eq!(date_text(at(2026, 3, 1, 0, 0), utc), "1 Mar 2026");
    }

    #[test]
    fn rows_say_when_how_long_and_a_stop() {
        let t = at(2026, 12, 16, 20, 15);
        let s = Session { game: 1, started: t, secs: 7_500, ended: Ended::Closed };
        assert_eq!(row_text(&s, t + 86_400, utc), ("Wed 16 Dec, 20:15".to_string(), "2h 5m".to_string()));
        let stopped = Session { ended: Ended::Stopped, secs: 30, ..s };
        assert_eq!(row_text(&stopped, t, utc).0, "Wed 16 Dec, 20:15  ·  stopped in Lodestar");
        assert_eq!(row_text(&stopped, t, utc).1, "<1m");
        assert_eq!(count_line(&[s], utc), "1 session since 16 Dec 2026");
        assert_eq!(count_line(&[s, stopped], utc), "2 sessions since 16 Dec 2026");
    }
}
