//! The gamer card: a level from the achievements the player has earned, rarer ones worth more,
//! and a tier per game (Rookie … Grandmaster) from how much of that game's points they hold.
//!
//! Everything here is plain arithmetic over [`Record`]s: per game, how rare each achievement is
//! (share of players who have it) and which ones are earned. Records come from the game pages'
//! answers and the card's own background pass (`card/collect.rs`); they are kept in
//! `<cache>/achievements/card.json`.
//!
//! Scoring, in one place so it can be tuned:
//! * an earned achievement scores by its rarity grade, the points doubling per grade
//!   ([`Grade`]); one whose rarity isn't known scores as an Uncommon one;
//! * the level: going from level L to L + 1 costs `100 + 20 × (L − 1)` points, growing until
//!   2 000, after which every 2 000 points is one more level, without end;
//! * a game's tier is the share of that game's possible points the player holds; Grandmaster
//!   only with every achievement.

pub mod collect;

use super::{Progress, Service};
use crate::model::GameId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How rare an achievement is, by the share of players who have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    Common,
    Uncommon,
    Rare,
    VeryRare,
    Legendary,
}

impl Grade {
    pub const ALL: [Grade; 5] = [Grade::Common, Grade::Uncommon, Grade::Rare, Grade::VeryRare, Grade::Legendary];

    /// The grade of a share of players (0–100 %); None when the share isn't known.
    pub fn of(rarity: Option<f32>) -> Option<Grade> {
        let p = rarity.filter(|p| p.is_finite())?;
        Some(if p >= 40.0 {
            Grade::Common
        } else if p >= 15.0 {
            Grade::Uncommon
        } else if p >= 5.0 {
            Grade::Rare
        } else if p >= 1.0 {
            Grade::VeryRare
        } else {
            Grade::Legendary
        })
    }

    pub fn points(self) -> u32 {
        match self {
            Grade::Common => 10,
            Grade::Uncommon => 20,
            Grade::Rare => 40,
            Grade::VeryRare => 80,
            Grade::Legendary => 160,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Grade::Common => "Common",
            Grade::Uncommon => "Uncommon",
            Grade::Rare => "Rare",
            Grade::VeryRare => "Very rare",
            Grade::Legendary => "Legendary",
        }
    }

    /// The share of players it stands for, for the card's legend.
    pub fn range(self) -> &'static str {
        match self {
            Grade::Common => "40 % or more of players",
            Grade::Uncommon => "15–40 % of players",
            Grade::Rare => "5–15 % of players",
            Grade::VeryRare => "1–5 % of players",
            Grade::Legendary => "under 1 % of players",
        }
    }
}

/// What an achievement whose rarity isn't known scores (as an Uncommon one).
pub const UNKNOWN_POINTS: u32 = 20;

/// Points an earned achievement of this rarity scores.
pub fn points(rarity: Option<f32>) -> u32 {
    Grade::of(rarity).map_or(UNKNOWN_POINTS, Grade::points)
}

/// A game's tier: how much of its points the player holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Rookie,
    Apprentice,
    Journeyman,
    Expert,
    Master,
    Grandmaster,
}

impl Tier {
    pub const ALL: [Tier; 6] =
        [Tier::Rookie, Tier::Apprentice, Tier::Journeyman, Tier::Expert, Tier::Master, Tier::Grandmaster];

    /// None: nothing earned in the game yet.
    pub fn of(earned_points: u64, possible_points: u64, earned: u32, total: u32) -> Option<Tier> {
        if earned == 0 || total == 0 {
            return None;
        }
        if earned >= total {
            return Some(Tier::Grandmaster);
        }
        let share = earned_points as f64 / possible_points.max(1) as f64;
        Some(if share >= 0.85 {
            Tier::Master
        } else if share >= 0.60 {
            Tier::Expert
        } else if share >= 0.35 {
            Tier::Journeyman
        } else if share >= 0.15 {
            Tier::Apprentice
        } else {
            Tier::Rookie
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Tier::Rookie => "Rookie",
            Tier::Apprentice => "Apprentice",
            Tier::Journeyman => "Journeyman",
            Tier::Expert => "Expert",
            Tier::Master => "Master",
            Tier::Grandmaster => "Grandmaster",
        }
    }

    /// What reaching it takes, for the card's legend.
    pub fn needs(self) -> &'static str {
        match self {
            Tier::Rookie => "a first achievement",
            Tier::Apprentice => "15 % of a game's points",
            Tier::Journeyman => "35 % of a game's points",
            Tier::Expert => "60 % of a game's points",
            Tier::Master => "85 % of a game's points",
            Tier::Grandmaster => "every achievement in a game",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// The step stops growing at this many points per level.
const MAX_STEP: u64 = 2_000;

/// Points it takes to go from `level` to the next one.
pub fn level_step(level: u32) -> u64 {
    (100 + 20 * u64::from(level.max(1) - 1)).min(MAX_STEP)
}

/// The level the step reaches its most.
const CAP_LEVEL: u32 = 96;

/// Total points needed to reach `level` (level 1 needs none).
pub fn points_for(level: u32) -> u64 {
    let l = u64::from(level.max(1));
    if level <= CAP_LEVEL {
        100 * (l - 1) + 10 * (l - 1) * (l.max(2) - 2)
    } else {
        points_for(CAP_LEVEL) + MAX_STEP * (l - u64::from(CAP_LEVEL))
    }
}

/// A level and how far the player is into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub level: u32,
    /// Points earned since reaching this level.
    pub into: u64,
    /// Points this level takes in all (`into` < `span`).
    pub span: u64,
}

impl Level {
    pub fn of(points: u64) -> Level {
        let level = if points >= points_for(CAP_LEVEL) {
            let more = (points - points_for(CAP_LEVEL)) / MAX_STEP;
            CAP_LEVEL.saturating_add(u32::try_from(more).unwrap_or(u32::MAX - CAP_LEVEL))
        } else {
            (1..CAP_LEVEL).find(|l| points < points_for(l + 1)).unwrap_or(CAP_LEVEL)
        };
        Level { level, into: points - points_for(level), span: level_step(level) }
    }

    /// Share of the way to the next level, 0..1.
    pub fn fraction(&self) -> f32 {
        (self.into as f64 / self.span.max(1) as f64).clamp(0.0, 1.0) as f32
    }

    /// Points still needed for the next level.
    pub fn to_next(self) -> u64 {
        self.span.saturating_sub(self.into)
    }
}

/// One earned achievement the card can name (the rarest and newest of a game).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    #[serde(rename = "n")]
    pub name: String,
    /// A local picture file, when one was downloaded.
    #[serde(rename = "i", default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Share of players, 0–100 %.
    #[serde(rename = "r", default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<f32>,
    /// Unlock time (unix seconds; 0 = not known).
    #[serde(rename = "t", default)]
    pub at: i64,
}

/// What the card knows of one game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    #[serde(rename = "s")]
    pub service: Service,
    /// Each achievement's share of players, in hundredths of a percent (None: not known).
    #[serde(rename = "r")]
    pub rarity: Vec<Option<u16>>,
    /// Each achievement's unlock time, same order: None = locked, Some(0) = date not known.
    #[serde(rename = "t")]
    pub unlocked: Vec<Option<i64>>,
    /// A few earned achievements to name on the card: the rarest, then the newest.
    #[serde(rename = "h", default)]
    pub shown: Vec<Shown>,
    /// When this was put together (unix seconds).
    #[serde(rename = "at", default)]
    pub built: i64,
}

/// How many of a game's rarest and newest earned achievements a record keeps by name.
const KEEP_RAREST: usize = 3;
const KEEP_NEWEST: usize = 3;

fn hundredths(p: Option<f32>) -> Option<u16> {
    p.filter(|p| p.is_finite()).map(|p| (p.clamp(0.0, 100.0) * 100.0).round() as u16)
}

impl Record {
    /// The record of a game page's answer: only when the player's own progress is known and
    /// the match is certain (as the library counts).
    pub fn of(p: &Progress, now: i64) -> Option<Record> {
        if !p.synced || p.probable || p.list.is_empty() {
            return None;
        }
        let items: Vec<Item> = p
            .list
            .iter()
            .map(|a| Item { name: a.name.clone(), icon: a.icon.clone(), rarity: a.rarity, unlocked: a.unlocked_at })
            .collect();
        Some(Record::build(p.service, &items, now))
    }

    /// A record from each achievement's name, picture, rarity and unlock time.
    pub fn build(service: Service, items: &[Item], now: i64) -> Record {
        let rarity = items.iter().map(|a| hundredths(a.rarity)).collect();
        let unlocked = items.iter().map(|a| a.unlocked).collect();
        let shown_of = |a: &Item| Shown {
            name: a.name.clone(),
            icon: a.icon.clone(),
            rarity: a.rarity.filter(|r| r.is_finite()),
            at: a.unlocked.unwrap_or(0),
        };
        let mut earned: Vec<&Item> = items.iter().filter(|a| a.unlocked.is_some()).collect();
        let mut shown: Vec<Shown> = vec![];
        earned.sort_by(|a, b| {
            let r = |x: &Item| x.rarity.filter(|r| r.is_finite()).unwrap_or(f32::INFINITY);
            r(a).total_cmp(&r(b))
        });
        for a in earned.iter().filter(|a| a.rarity.is_some()).take(KEEP_RAREST) {
            shown.push(shown_of(a));
        }
        earned.sort_by_key(|a| std::cmp::Reverse(a.unlocked));
        for a in earned.iter() {
            if shown.len() >= KEEP_RAREST + KEEP_NEWEST {
                break;
            }
            if !shown.iter().any(|s| s.name == a.name && s.at == a.unlocked.unwrap_or(0)) {
                shown.push(shown_of(a));
            }
        }
        Record { service, rarity, unlocked, shown, built: now }
    }

    pub fn total(&self) -> u32 {
        self.unlocked.len() as u32
    }

    pub fn earned(&self) -> u32 {
        self.unlocked.iter().filter(|t| t.is_some()).count() as u32
    }

    /// Each achievement's rarity, 0–100 %.
    fn rarities(&self) -> impl Iterator<Item = Option<f32>> + '_ {
        (0..self.unlocked.len()).map(|i| self.rarity.get(i).copied().flatten().map(|h| f32::from(h) / 100.0))
    }

    /// (points earned, points possible) in this game.
    pub fn points(&self) -> (u64, u64) {
        let mut got = 0u64;
        let mut all = 0u64;
        for (r, t) in self.rarities().zip(&self.unlocked) {
            let p = u64::from(points(r));
            all += p;
            if t.is_some() {
                got += p;
            }
        }
        (got, all)
    }
}

/// One achievement, for [`Record::build`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub icon: Option<String>,
    pub rarity: Option<f32>,
    pub unlocked: Option<i64>,
}

/// One game on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct GameScore {
    pub id: GameId,
    pub service: Service,
    pub tier: Tier,
    pub points: u64,
    pub possible: u64,
    pub earned: u32,
    pub total: u32,
    /// The newest unlock (unix seconds; 0 = not known).
    pub last: i64,
}

/// Everything the card shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub points: u64,
    pub level: Level,
    /// Achievements earned, in every game on the card.
    pub earned: u32,
    /// Games with at least one achievement earned, best first (tier, then points).
    pub games: Vec<GameScore>,
    /// How many games are at each tier (Rookie first).
    pub tiers: [u32; 6],
    /// How many earned achievements are of each grade (Common first), and of unknown rarity.
    pub grades: [u32; 5],
    pub unknown: u32,
    /// The rarest earned achievements (rarest first), with their game.
    pub rarest: Vec<(GameId, Shown)>,
    /// The first unlock with a known date (unix seconds).
    pub since: Option<i64>,
}

/// How many rarest achievements the card lists.
pub const RAREST: usize = 10;

impl Card {
    /// The card of `records`, counting only the games `include` lets in (still in the library,
    /// their service switched on).
    pub fn compute(records: &HashMap<GameId, Record>, include: &dyn Fn(GameId, Service) -> bool) -> Card {
        let mut c = Card {
            points: 0,
            level: Level::of(0),
            earned: 0,
            games: vec![],
            tiers: [0; 6],
            grades: [0; 5],
            unknown: 0,
            rarest: vec![],
            since: None,
        };
        for (&id, r) in records {
            if !include(id, r.service) {
                continue;
            }
            let earned = r.earned();
            let (got, all) = r.points();
            let Some(tier) = Tier::of(got, all, earned, r.total()) else { continue };
            for (rarity, t) in r.rarities().zip(&r.unlocked) {
                let Some(t) = t else { continue };
                match Grade::of(rarity) {
                    Some(g) => c.grades[g as usize] += 1,
                    None => c.unknown += 1,
                }
                if *t > 0 {
                    c.since = Some(c.since.map_or(*t, |s| s.min(*t)));
                }
            }
            c.points += got;
            c.earned += earned;
            c.tiers[tier.index()] += 1;
            let last = r.unlocked.iter().flatten().copied().max().unwrap_or(0);
            c.games.push(GameScore {
                id,
                service: r.service,
                tier,
                points: got,
                possible: all,
                earned,
                total: r.total(),
                last,
            });
            c.rarest.extend(r.shown.iter().filter(|s| s.rarity.is_some()).map(|s| (id, s.clone())));
        }
        c.games.sort_by(|a, b| b.tier.cmp(&a.tier).then(b.points.cmp(&a.points)).then(a.id.cmp(&b.id)));
        c.rarest.sort_by(|a, b| {
            let r = |s: &Shown| s.rarity.unwrap_or(f32::INFINITY);
            r(&a.1).total_cmp(&r(&b.1)).then(b.1.at.cmp(&a.1.at)).then(a.0.cmp(&b.0))
        });
        c.rarest.truncate(RAREST);
        c.level = Level::of(c.points);
        c
    }

    /// The game whose art the card shows by default: the best one on it.
    pub fn best_game(&self) -> Option<GameId> {
        self.games.first().map(|g| g.id)
    }
}

/// Settings → Achievements → Gamer card (`[gamer_card]` in config.toml; written only once
/// something differs from the defaults).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardConfig {
    /// The card is in the menus (off, the default until the player turns it on: hidden everywhere
    /// and nothing about it runs).
    pub show: bool,
    /// The card was opened once: its background pass keeps it up to date from the start.
    pub started: bool,
    /// The name on the card ("" = automatic: the Steam profile name, else the
    /// RetroAchievements username, else the computer account's name).
    pub name: String,
    /// The look: a style's id ([`STYLES`]), [`STYLE_GAME`] or [`STYLE_PICTURE`].
    pub style: String,
    /// The game whose art [`STYLE_GAME`] shows (None: the best game on the card).
    pub game: Option<GameId>,
    /// The player's own picture for [`STYLE_PICTURE`], copied into Lodestar's data folder.
    pub picture: Option<PathBuf>,
    /// Controller mode: the level in a small chip on the home screen, next to the clock.
    pub home_chip: bool,
    /// Desktop mode: the level in the top bar, after the view buttons.
    pub bar_chip: bool,
    /// The pictures for the level, the tiers and rarity: "stars", a built-in set's id or
    /// "own:<folder>" for one of the player's sets (`ui::gamer_card::icons`).
    pub icons: String,
}

/// The card's drawn styles, the first is the default.
pub const STYLES: [&str; 6] = ["starfall", "neon-drive", "pixel-quest", "comic-burst", "abyss", "sakura-dusk"];
/// A game's own background art under a dark wash.
pub const STYLE_GAME: &str = "game";
/// The player's own picture.
pub const STYLE_PICTURE: &str = "picture";

impl Default for CardConfig {
    fn default() -> Self {
        CardConfig {
            show: false,
            started: false,
            name: String::new(),
            style: STYLES[0].to_string(),
            game: None,
            picture: None,
            home_chip: false,
            bar_chip: false,
            icons: "stars".to_string(),
        }
    }
}

impl CardConfig {
    pub fn is_default(&self) -> bool {
        *self == CardConfig::default()
    }

    /// The card runs: shown, opened once, and achievements are on.
    pub fn running(&self, achievements: &crate::config::AchievementsConfig) -> bool {
        self.show && self.started && achievements.show
    }
}

/// What `card.json` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// The RetroAchievements account the RetroAchievements records belong to.
    pub ra_user: String,
    pub games: HashMap<GameId, Record>,
    /// The level the player was last told about (a higher one is a level-up).
    pub level_seen: u32,
}

pub fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("card.json")
}

pub fn load(cache_dir: &Path) -> Saved {
    std::fs::read(file(cache_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(cache_dir: &Path, s: &Saved) {
    let _ = std::fs::create_dir_all(cache_dir);
    match serde_json::to_vec(s) {
        Ok(b) => {
            if let Err(e) = crate::fsutil::write_atomic(&file(cache_dir), &b) {
                log::warn!("gamer card: couldn't save: {e}");
            }
        }
        Err(e) => log::warn!("gamer card: couldn't save: {e}"),
    }
}

#[cfg(test)]
mod tests;
