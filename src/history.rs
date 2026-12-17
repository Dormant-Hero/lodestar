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

/// How many days and weeks the Statistics page's chart shows.
pub const DAYS: usize = 30;
pub const WEEKS: usize = 12;

/// The local calendar day of `ts`, as days since 1 Jan 1970.
pub fn day_of(ts: i64, tz: LocalTime) -> i64 {
    let (y, m, d, ..) = tz(ts);
    crate::model::days_from_civil(y, m, d)
}

/// The Monday that starts the week of `day` (weeks run Monday to Sunday).
pub fn monday_of(day: i64) -> i64 {
    // 1 Jan 1970 was a Thursday: day 0 is three days after a Monday.
    day - (day + 3).rem_euclid(7)
}

/// "16 Dec" for a day number.
pub fn day_text(day: i64) -> String {
    let (_, m, d) = crate::model::civil_from_days(day);
    format!("{d} {}", MONTHS[(m - 1) as usize])
}

/// "Tue 16 Dec" for a day number.
pub fn weekday_text(day: i64) -> String {
    format!("{} {}", WEEKDAYS[(day + 4).rem_euclid(7) as usize], day_text(day))
}

/// This calendar month's play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Month {
    pub secs: u64,
    pub sessions: usize,
    pub games: usize,
}

/// Play time by day and by week, and this month's, of some sessions (the Statistics page's
/// games). A session counts on the day it started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayTime {
    /// The last [`DAYS`] days, oldest first, today last: (day, seconds).
    pub days: Vec<(i64, u64)>,
    /// The last [`WEEKS`] weeks, this week last: (its Monday, seconds).
    pub weeks: Vec<(i64, u64)>,
    pub month: Month,
    /// Sessions counted (any day).
    pub sessions: usize,
}

impl PlayTime {
    pub fn compute<'a>(sessions: impl IntoIterator<Item = &'a Session>, now: i64, tz: LocalTime) -> PlayTime {
        let today = day_of(now, tz);
        let first_day = today - (DAYS as i64 - 1);
        let this_week = monday_of(today);
        let first_week = this_week - 7 * (WEEKS as i64 - 1);
        let (year, month, ..) = tz(now);
        let mut p = PlayTime {
            days: (first_day..=today).map(|d| (d, 0)).collect(),
            weeks: (0..WEEKS as i64).map(|w| (first_week + 7 * w, 0)).collect(),
            ..Default::default()
        };
        let mut games = std::collections::HashSet::new();
        for s in sessions {
            p.sessions += 1;
            let (y, m, d, ..) = tz(s.started);
            let day = crate::model::days_from_civil(y, m, d);
            if (first_day..=today).contains(&day) {
                p.days[(day - first_day) as usize].1 += s.secs;
            }
            let week = monday_of(day);
            if (first_week..=this_week).contains(&week) {
                p.weeks[((week - first_week) / 7) as usize].1 += s.secs;
            }
            if (y, m) == (year, month) {
                p.month.secs += s.secs;
                p.month.sessions += 1;
                games.insert(s.game);
            }
        }
        p.month.games = games.len();
        p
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
    #[test]
    fn days_and_weeks_read_plainly() {
        let today = day_of(at(2026, 12, 17, 23, 59), utc);
        assert_eq!(today, crate::model::days_from_civil(2026, 12, 17));
        assert_eq!(weekday_text(today), "Thu 17 Dec");
        assert_eq!(monday_of(today), crate::model::days_from_civil(2026, 12, 14));
        assert_eq!(monday_of(monday_of(today)), monday_of(today));
        assert_eq!(day_text(monday_of(today) - 1), "13 Dec");
    }

    #[test]
    fn play_time_by_day_week_and_month() {
        // Thursday 17 Dec 2026, 12:00.
        let now = at(2026, 12, 17, 12, 0);
        let sessions = [
            s(1, at(2026, 12, 17, 9, 0), 3600),
            s(2, at(2026, 12, 17, 10, 0), 600),
            // Tuesday this week, late: counts on the day it started.
            s(1, at(2026, 12, 15, 23, 30), 7200),
            // Last month, within the 30 days and the 12 weeks.
            s(3, at(2026, 11, 30, 20, 0), 1800),
            // Long ago: only in the session count.
            s(1, at(2025, 12, 17, 20, 0), 99),
        ];
        let p = PlayTime::compute(&sessions, now, utc);
        assert_eq!(p.days.len(), DAYS);
        assert_eq!(p.days.last(), Some(&(day_of(now, utc), 4200)));
        assert_eq!(p.days[DAYS - 3].1, 7200);
        assert_eq!(p.days[DAYS - 18], (crate::model::days_from_civil(2026, 11, 30), 1800));
        assert_eq!(p.days.iter().map(|d| d.1).sum::<u64>(), 4200 + 7200 + 1800);
        assert_eq!(p.weeks.len(), WEEKS);
        let (monday, secs) = *p.weeks.last().unwrap();
        assert_eq!((day_text(monday), secs), ("14 Dec".to_string(), 4200 + 7200));
        // 30 Nov 2026 is a Monday: that week's first day.
        assert_eq!(p.weeks[WEEKS - 3], (crate::model::days_from_civil(2026, 11, 30), 1800));
        assert_eq!(p.month, Month { secs: 4200 + 7200, sessions: 3, games: 2 });
        assert_eq!(p.sessions, 5);
        assert_eq!(PlayTime::compute(&[], now, utc).days.iter().map(|d| d.1).sum::<u64>(), 0);
    }
}
