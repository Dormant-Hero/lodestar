//! When saves are backed up on their own, and how long backups are kept (Settings → Save
//! backups). Kept in config.toml as short codes, so a choice a later Lodestar adds (before
//! playing, say) is passed by here, not an error.

/// When games' saves are backed up without being asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum When {
    /// Each time a game closes.
    #[default]
    AfterPlay,
    /// … and when its saves changed some other way, while Lodestar is open: played outside it, files
    /// copied in (`saves_app::schedule` looks every few minutes).
    OnChange,
    /// When a game closes, once it was played so many times since its last backup.
    EveryPlays(u32),
    /// Once a day / a week while Lodestar is open, the games whose saves changed.
    Daily,
    Weekly,
    /// Never: only when the player presses Back up.
    ByHand,
}

impl When {
    /// What the lists offer.
    pub const CHOICES: [When; 8] = [
        When::AfterPlay,
        When::OnChange,
        When::EveryPlays(3),
        When::EveryPlays(5),
        When::EveryPlays(10),
        When::Daily,
        When::Weekly,
        When::ByHand,
    ];

    /// As config.toml has it.
    pub fn code(self) -> String {
        match self {
            When::AfterPlay => "play".into(),
            When::OnChange => "change".into(),
            When::EveryPlays(n) => format!("plays:{n}"),
            When::Daily => "day".into(),
            When::Weekly => "week".into(),
            When::ByHand => "hand".into(),
        }
    }

    /// None: not one this Lodestar knows.
    pub fn parse(s: &str) -> Option<When> {
        match s {
            "play" => Some(When::AfterPlay),
            "change" => Some(When::OnChange),
            "day" => Some(When::Daily),
            "week" => Some(When::Weekly),
            "hand" => Some(When::ByHand),
            _ => s.strip_prefix("plays:")?.parse().ok().filter(|n| *n > 1).map(When::EveryPlays),
        }
    }

    pub fn label(self) -> String {
        match self {
            When::AfterPlay => "After every play".into(),
            When::OnChange => "When its saves change".into(),
            When::EveryPlays(n) => format!("After every {n} plays"),
            When::Daily => "Every day".into(),
            When::Weekly => "Every week".into(),
            When::ByHand => "Only when I press Back up".into(),
        }
    }

    /// What happens, in plain words.
    pub fn says(self) -> String {
        let timed = |a: &str| {
            format!(
                "Once a {a}, while Lodestar is open and no game runs, the games whose saves changed are backed up \
                 quietly."
            )
        };
        match self {
            When::AfterPlay => "A game's saves are backed up when it closes.".into(),
            When::OnChange => "A game's saves are backed up when it closes, and also when they change another way: \
                               played outside Lodestar, or files copied in. Lodestar looks every few minutes, while \
                               it is open and no game runs, and makes at most one such backup of a game in 6 hours."
                .into(),
            When::EveryPlays(n) => {
                format!(
                    "A game's saves are backed up when it closes, once you've played it {n} times since the last backup."
                )
            }
            When::Daily => timed("day"),
            When::Weekly => timed("week"),
            When::ByHand => "Nothing is backed up on its own.".into(),
        }
    }

    /// Days between timed backups ([`When::OnChange`]: between the times each game is looked at in full,
    /// also for saves in a new place).
    pub fn every(self) -> Option<i64> {
        match self {
            When::Daily | When::OnChange => Some(1),
            When::Weekly => Some(7),
            _ => None,
        }
    }
}

/// How long a game's backups are kept. Whatever it says, some always stay (its newest, the newest
/// from each place it kept saves in …: `store::enforce`), and the space limits may take older ones
/// sooner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keep {
    /// The last so many (0: all of them).
    Last(u32),
    /// Those of the last so many days.
    Days(u32),
    /// Every one of the last day, then one a day for a week, one a week for a month, one a month.
    Thinned,
}

impl Default for Keep {
    fn default() -> Self {
        Keep::Last(0)
    }
}

pub const DAY: i64 = 24 * 3600;
/// "The last month" of [`Keep::Thinned`], in days.
const MONTH: i64 = 31;

impl Keep {
    /// What the lists offer.
    pub const CHOICES: [Keep; 10] = [
        Keep::Last(3),
        Keep::Last(5),
        Keep::Last(10),
        Keep::Last(20),
        Keep::Days(7),
        Keep::Days(30),
        Keep::Days(90),
        Keep::Days(365),
        Keep::Thinned,
        Keep::Last(0),
    ];

    /// As config.toml has it.
    pub fn code(self) -> String {
        match self {
            Keep::Last(0) => "all".into(),
            Keep::Last(n) => format!("last:{n}"),
            Keep::Days(n) => format!("days:{n}"),
            Keep::Thinned => "thinned".into(),
        }
    }

    /// None: not one this Lodestar knows.
    pub fn parse(s: &str) -> Option<Keep> {
        let n = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
        match s.split_once(':') {
            None if s == "all" => Some(Keep::Last(0)),
            None if s == "thinned" => Some(Keep::Thinned),
            Some(("last", v)) => n(v).map(Keep::Last),
            Some(("days", v)) => n(v).map(Keep::Days),
            _ => None,
        }
    }

    pub fn label(self) -> String {
        match self {
            Keep::Last(0) => "Every backup".into(),
            Keep::Last(1) => "Only the last backup".into(),
            Keep::Last(n) => format!("The last {n} backups"),
            Keep::Days(1) => "Backups from the last day".into(),
            Keep::Days(7) => "Backups from the last week".into(),
            Keep::Days(30) => "Backups from the last month".into(),
            Keep::Days(90) => "Backups from the last 3 months".into(),
            Keep::Days(365) => "Backups from the last year".into(),
            Keep::Days(n) => format!("Backups from the last {n} days"),
            Keep::Thinned => "Fewer as they get older".into(),
        }
    }

    /// What stays, in plain words.
    pub fn says(self) -> String {
        let what = match self {
            Keep::Last(0) => return "Each game keeps every backup, until the space for backups is full.".into(),
            Keep::Last(1) => "Each game keeps its last backup.".to_string(),
            Keep::Last(n) => format!("Each game keeps its last {n} backups."),
            Keep::Days(n) => format!(
                "Each game keeps the backups from the last {}.",
                if n == 1 { "day".into() } else { format!("{n} days") }
            ),
            Keep::Thinned => "Each game keeps every backup from the last day, then one a day for a week, one a week \
                              for a month, and one a month after that."
                .to_string(),
        };
        format!("{what} A few older ones stay too, so a good save isn't lost.")
    }

    /// Which older ones those are.
    pub fn stay_too(self) -> Option<&'static str> {
        const THEY: &str = "Always kept: the newest backup from each place a game has saved in, one that held far \
                            more than the later ones, and those made before a restore.";
        (self != Keep::Last(0)).then_some(THEY)
    }

    /// Both, where nothing can be hovered: each on a line of its own.
    pub fn says_all(self, of_one: bool) -> String {
        let says = if of_one { self.says_of_one() } else { self.says() };
        self.stay_too().map_or(says.clone(), |too| format!("{says}\n{too}"))
    }

    /// The same, said of one game on its own page.
    pub fn says_of_one(self) -> String {
        self.says().replacen("Each game", "It", 1)
    }

    /// Whether it surely keeps every backup `other` does.
    pub fn keeps_all_of(self, other: Keep) -> bool {
        match (self, other) {
            (Keep::Last(0), _) => true,
            (_, Keep::Last(0)) => false,
            (Keep::Last(a), Keep::Last(b)) | (Keep::Days(a), Keep::Days(b)) => a >= b,
            (a, b) => a == b,
        }
    }

    /// Which of a game's backups, made at `times` (newest first), stay at `now`.
    pub fn stays(self, times: &[i64], now: i64) -> Vec<bool> {
        // The last day, week and month kept so far: the newest of each stands for it, so a backup
        // kept today is still the one kept once it is older.
        let (mut day, mut week, mut month) = (None, None, None);
        times
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let age = now.saturating_sub(t);
                let at = Place::of(t);
                let stays = i == 0
                    || match self {
                        Keep::Last(n) => n == 0 || i < n as usize,
                        Keep::Days(n) => age <= i64::from(n) * DAY,
                        Keep::Thinned if age < DAY => true,
                        Keep::Thinned if age < 7 * DAY => day != Some(at.day),
                        Keep::Thinned if age < MONTH * DAY => week != Some(at.week),
                        Keep::Thinned => month != Some(at.month),
                    };
                if stays {
                    (day, week, month) = (Some(at.day), Some(at.week), Some(at.month));
                }
                stays
            })
            .collect()
    }
}

/// The local day, week (from Monday) and month a time is in.
struct Place {
    day: i64,
    week: i64,
    month: (i64, u32),
}

/// The day `t` is in here, counted from 1 January 1970.
pub fn day_of(t: i64) -> i64 {
    let (y, m, d, ..) = super::store::local(t);
    crate::model::days_from_civil(y, m, d)
}

impl Place {
    fn of(t: i64) -> Place {
        let (y, m, ..) = super::store::local(t);
        let day = day_of(t);
        // 1 January 1970 was a Thursday.
        Place { day, week: (day + 3).div_euclid(7), month: (y, m) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_read_back_and_others_are_passed_by() {
        for k in Keep::CHOICES.into_iter().chain([Keep::Last(7), Keep::Days(45)]) {
            assert_eq!(Keep::parse(&k.code()), Some(k));
        }
        for w in When::CHOICES.into_iter().chain([When::EveryPlays(4)]) {
            assert_eq!(When::parse(&w.code()), Some(w));
        }
        for bad in ["", "plays", "plays:", "plays:0", "plays:1", "plays:x", "before-play"] {
            assert_eq!(When::parse(bad), None, "{bad:?}");
        }
        for bad in ["", "last", "last:0", "days:0", "days:-1", "last:x", "hours:3", "Thinned "] {
            assert_eq!(Keep::parse(bad), None, "{bad:?}");
        }
    }

    /// Short, with the exact rule apart from it. Of every backup kept there is none.
    #[test]
    fn what_stays_is_said_short_and_exactly() {
        for k in Keep::CHOICES {
            let (says, rule) = (k.says(), k.stay_too());
            assert_eq!(rule.is_none(), k == Keep::Last(0));
            assert_eq!(says.contains("A few older ones stay too"), rule.is_some(), "{says}");
            assert_eq!(k.says_all(false).lines().count(), 1 + usize::from(rule.is_some()));
        }
        assert_eq!(
            Keep::Last(5).says_of_one(),
            "It keeps its last 5 backups. A few older ones stay too, so a good save isn't lost."
        );
    }

    #[test]
    fn a_count_or_an_age() {
        let now = 1_800_000_000;
        let ago = |d: i64| now - d * DAY;
        assert_eq!(Keep::Last(2).stays(&[ago(0), ago(1), ago(2)], now), [true, true, false]);
        assert_eq!(Keep::Last(0).stays(&[ago(0), ago(900)], now), [true, true]);
        assert_eq!(Keep::Days(7).stays(&[ago(1), ago(7), ago(8)], now), [true, true, false]);
        assert_eq!(Keep::Days(7).stays(&[ago(400), ago(401)], now), [true, false], "the newest always stays");
        // A clock set back: a backup "from tomorrow" isn't old.
        assert_eq!(Keep::Days(1).stays(&[ago(-3), ago(-2)], now), [true, true]);
        assert!(Keep::Thinned.stays(&[], now).is_empty());
    }

    /// Three backups a day for 400 days, tidied after each one as Lodestar does: what is left is
    /// what the setting promises, with no month lost on the way.
    #[test]
    fn thinned_keeps_a_backup_for_every_day_week_and_month() {
        let start = 1_800_000_000;
        let mut v: Vec<i64> = vec![];
        let mut now = start;
        for i in 0..400 * 3 {
            now = start + i * DAY / 3;
            v.insert(0, now);
            let stays = Keep::Thinned.stays(&v, now);
            v = v.into_iter().zip(stays).filter(|(_, s)| *s).map(|(t, _)| t).collect();
        }
        let aged = |from: i64, to: i64| v.iter().filter(|t| (from * DAY..to * DAY).contains(&(now - **t))).count();
        assert_eq!(aged(0, 1), 3, "every one of the last day");
        assert!((6..=7).contains(&aged(1, 7)), "one a day: {}", aged(1, 7));
        assert!((3..=5).contains(&aged(7, 31)), "one a week: {}", aged(7, 31));
        let months: std::collections::BTreeSet<_> = v.iter().map(|t| Place::of(*t).month).collect();
        assert!(months.len() >= 13, "a backup of every month: {months:?}");
        assert!(v.len() <= 30, "{} left", v.len());
    }

    #[test]
    fn days_and_weeks_are_calendar_ones() {
        // Noon UTC is the same date in the usual zones: Monday 21 December 2026, and the day before.
        let monday = 1_797_854_400;
        let (a, b) = (Place::of(monday), Place::of(monday - DAY));
        assert_eq!(a.day, b.day + 1);
        assert_eq!(a.week, b.week + 1, "weeks start on Monday");
        assert_eq!(Place::of(monday + 6 * DAY).week, a.week);
    }
}
