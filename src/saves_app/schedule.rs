//! When games' saves are backed up on their own (Settings → Save backups, `rules::When`): each
//! time a game closes, also when they changed some other way, every few times, or once a day or week
//! while Lodestar is open. The timed ones run quietly, at low priority, a few games at a time, and
//! never while a game runs.
//!
//! The backups due after a play that weren't made because the backup folder was away are caught up on
//! the same way, once it is back ([`Schedule::missed`]).

use crate::app::AppState;
use crate::model::{Game, GameId};
use crate::saves::GameRules;
use crate::saves::archive::Kind;
use crate::saves::find::GameInfo;
use crate::saves::rules::{Keep, When, day_of};
use crate::saves::worker::{Job, Outcome};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The first look after Lodestar starts, or after a schedule was chosen: starting and the player
/// come first.
const FIRST: Duration = Duration::from_secs(2 * 60);
/// Between looks for games whose day or week is up, or whose saves changed.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// While a game runs, or other save-backup work does.
const WAIT: Duration = Duration::from_secs(60);
/// While only other save-backup work does (it is soon done).
const SOON: Duration = Duration::from_secs(5);
/// After a game closes: it and its launcher may still be writing.
const CLOSED: Duration = Duration::from_secs(30);
/// Games in one go (the backup thread also stops between two when the player asks for something).
const AT_ONCE: usize = 20;
/// … this many emulated games counting as one.
const EMULATED_AS_ONE: usize = 15;
/// Until a game is tried again, in seconds: its backup failed, or it had no saves here (its drive
/// may not be there).
const FAILED: i64 = 3_600;
const NO_SAVES: i64 = 86_400;
/// At least so long, in seconds, between two backups of a game made because its saves changed: a file that
/// always changes (a folder kept the same with another computer's) would push out the earlier backups.
const APART: i64 = 6 * 3_600;

/// What is remembered between runs, by game key (`<data>/save-backups/schedule.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    /// When the game's day or week was last up and its saves were looked at.
    looked: BTreeMap<String, i64>,
    /// When to try a game again that couldn't be backed up then.
    again: BTreeMap<String, i64>,
    /// Times played since its last backup (only for games backed up every few times).
    plays: BTreeMap<String, u32>,
    /// When its last backup was made because its saves changed, for [`APART`].
    made: BTreeMap<String, i64>,
    /// The games whose backup after a play wasn't made, as the backup folder was away. A game leaves it once
    /// it was looked at, whatever for and whatever was found, or an earlier backup of it was put back.
    missed: BTreeSet<String>,
}

fn file(data: &Path) -> PathBuf {
    data.join("save-backups/schedule.json")
}

impl Schedule {
    /// None kept yet, or unreadable: every game's time is up (a game whose saves are as in its
    /// newest backup gets no new one).
    fn load(data: &Path) -> Schedule {
        std::fs::read(file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, data: &Path) {
        let f = file(data);
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let written = serde_json::to_vec(self)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::fsutil::write_atomic(&f, &b).map_err(|e| e.to_string()));
        if let Err(e) = written {
            log::warn!("couldn't keep when saves were last looked at: {e}");
        }
    }

    /// The game's day or week is up: by the calendar, so a daily backup doesn't slip to a later
    /// hour each day. A time to come (the clock was set back) counts as up.
    fn due(&self, key: &str, when: When, now: i64) -> bool {
        let Some(every) = when.every() else { return false };
        if let Some(&t) = self.again.get(key) {
            return now >= t || t - now > NO_SAVES;
        }
        self.looked.get(key).is_none_or(|&t| t > now || day_of(now) - day_of(t) >= every)
    }

    /// The game is to be tried again, but not yet.
    fn waits(&self, key: &str, now: i64) -> bool {
        self.again.get(key).is_some_and(|&t| now < t && t - now <= NO_SAVES)
    }

    /// The game's backup after a play is to be caught up on.
    fn catch_up(&self, key: &str, now: i64) -> bool {
        self.missed.contains(key) && !self.waits(key, now)
    }

    /// Its saves changed and were backed up a short while ago. (A time to come doesn't count: the clock was
    /// set back.)
    fn just_made(&self, key: &str, now: i64) -> bool {
        self.made.get(key).is_some_and(|&t| (0..APART).contains(&(now - t)))
    }

    /// The game was looked at `now`, with this outcome.
    fn done(&mut self, key: String, when: When, r: &Outcome, now: i64) {
        if !matches!(r, Outcome::Failed(_) | Outcome::Changing(_)) {
            self.missed.remove(&key);
        }
        if matches!(r, Outcome::Made(_) | Outcome::Settings(_) | Outcome::Same) {
            self.plays.remove(&key);
        }
        if when == When::OnChange && matches!(r, Outcome::Made(_) | Outcome::Settings(_)) {
            self.made.retain(|_, t| (0..APART).contains(&(now - *t)));
            self.made.insert(key.clone(), now);
        }
        let wait = match r {
            // Being played or written: soon. None here: whenever they come (back), or in a day.
            Outcome::Changing(_) if when == When::OnChange => Some(EVERY.as_secs() as i64),
            Outcome::NoSaves { .. } if when == When::OnChange => None,
            Outcome::Failed(_) | Outcome::Changing(_) => Some(FAILED),
            Outcome::NoSaves { .. } => Some(NO_SAVES),
            Outcome::Made(_) | Outcome::Settings(_) | Outcome::Same | Outcome::Cloud(..) | Outcome::Online => None,
        };
        match wait {
            Some(s) => self.again.insert(key, now + s),
            None => {
                self.again.remove(&key);
                self.looked.insert(key, now)
            }
        };
    }
}

/// The app's side of it, while Lodestar runs.
#[derive(Default)]
pub struct Timer {
    /// Read once, when first needed.
    schedule: Option<Schedule>,
    /// The next look (None: no timed schedule is in use).
    pub(super) at: Option<Instant>,
    /// When the saves of games backed up when they change were last looked at ([`Job::Changes`]).
    looked: Option<Instant>,
    /// The games (by key) whose saves changed since: backed up next.
    changed: HashSet<String>,
    /// The missed games backed up since the folder is back, by name: said once all are ([`Schedule::missed`]).
    caught_up: Vec<(GameId, String)>,
    /// Another folder was chosen since, or the same one made again: not the one that was away.
    pub(super) moved: bool,
    /// A timed backup failed, and it was said (once a run; the log has each).
    told: bool,
}

impl AppState {
    fn schedule(&mut self) -> &mut Schedule {
        let data = &self.paths.data_dir;
        self.saves.timer.schedule.get_or_insert_with(|| Schedule::load(data))
    }

    fn keep_schedule(&mut self) {
        if let Some(s) = &self.saves.timer.schedule {
            s.save(&self.paths.data_dir);
        }
    }

    /// A game closed (`game_exited`): its saves are backed up when the player asked for that.
    pub(crate) fn saves_after_play(&mut self, id: GameId) {
        if let Some(at) = &mut self.saves.timer.at {
            *at = (*at).max(Instant::now() + CLOSED);
        }
        self.cards_after_play(id);
        self.saves_to_tell(id, None);
        let c = &self.config.save_backups;
        if !c.enabled {
            // (Its page, while saves go to another PC.)
            return self.look_again(id);
        }
        let Some(g) = self.saves_game(id).filter(|g| super::can_back_up(g)) else { return };
        let key = self.config.save_backups.key(g);
        let now = match self.game_when(g) {
            When::AfterPlay | When::OnChange => true,
            When::EveryPlays(n) => {
                let plays = self.schedule().plays.entry(key).or_default();
                *plays = plays.saturating_add(1);
                let now = *plays >= n;
                self.keep_schedule();
                now
            }
            When::Daily | When::Weekly | When::ByHand => false,
        };
        if now {
            self.back_up_as(&[id], Kind::AfterPlay, false);
        } else {
            // Its page says whether they changed.
            self.look_again(id);
        }
    }

    /// Tests: the plays counted for "every few plays" since its last backup.
    #[cfg(test)]
    pub(crate) fn plays_since_backup(&mut self, id: GameId) -> u32 {
        let key = self.saves_game(id).map(|g| self.config.save_backups.key(g)).unwrap_or_default();
        self.schedule().plays.get(&key).copied().unwrap_or(0)
    }

    /// The backup after these games were played wasn't made: the backup folder is away.
    pub(super) fn missed(&mut self, ids: impl Iterator<Item = GameId>) {
        for id in ids {
            let Some(key) = self.saves_game(id).map(|g| self.config.save_backups.key(g)) else { continue };
            let s = self.schedule();
            // (It was just played: nothing from before holds it back.)
            s.again.remove(&key);
            s.missed.insert(key);
        }
        self.saves.timer.moved = false;
        self.keep_schedule();
    }

    /// The missed games are caught up on: said once for all, and only if a backup was made.
    fn say_caught_up(&mut self) {
        let said = match std::mem::take(&mut self.saves.timer.caught_up).as_slice() {
            [] => return,
            [(_, one)] => format!("{one} is backed up now."),
            more => format!("{} are backed up now.", super::cards::count_of(more.iter().map(|(id, _)| *id))),
        };
        let back = if self.saves.timer.moved { "" } else { "The backup folder is back: " };
        self.notify_long(format!("{back}{said}"));
    }

    /// The game was looked at some other way: there is nothing left to catch up on.
    pub(super) fn not_missed(&mut self, id: GameId) {
        let Some(key) = self.saves_game(id).map(|g| self.config.save_backups.key(g)) else { return };
        if self.schedule().missed.remove(&key) {
            self.keep_schedule();
        }
    }

    /// The game under the key `was` got an id of its own.
    pub(super) fn missed_as(&mut self, was: &str, key: String) {
        if self.schedule().missed.remove(was) {
            self.schedule().missed.insert(key);
            self.keep_schedule();
        }
    }

    /// A backup of the game was put back: a second one of those saves isn't wanted. (Nothing was put back when
    /// they were there already; and those beside them may be in no backup yet.)
    pub(super) fn restored_over(&mut self, id: GameId, r: &Result<crate::saves::restore::Restored, String>) {
        if r.as_ref().is_ok_and(|r| !r.same && r.left_alone == 0) {
            self.not_missed(id);
        }
        self.changed_since_look(id);
        if super::cards::is_card_id(id) {
            self.cards_changed();
        }
    }

    /// Forget the missed games that are backed up another way now, or only by hand, and those gone from the
    /// library.
    fn judge_missed(&mut self) {
        let Some(s) = self.saves.timer.schedule.as_ref().filter(|s| !s.missed.is_empty()) else { return };
        let of = |g: &Game| Some(self.config.save_backups.key(g)).filter(|k| s.missed.contains(k));
        let after_play = |g: &Game| matches!(self.game_when(g), When::AfterPlay | When::EveryPlays(_));
        let games = self.library.games.iter().chain(self.card_items());
        let mut still: BTreeSet<String> = games.filter_map(|g| of(g).filter(|_| after_play(g))).collect();
        if !self.cards_known() {
            still.extend(s.missed.iter().filter(|k| crate::saves::emu::card::is_key(k)).cloned());
        }
        if still != s.missed {
            self.schedule().missed = still;
            self.keep_schedule();
        }
    }

    /// Per tick: once a game's day or week is up, its saves are backed up if they changed; every few
    /// minutes, the games to back up when their saves change are looked at. Also catches up on the missed ones.
    pub(super) fn saves_timer(&mut self) {
        let c = &self.config.save_backups;
        let (on, timed) = (c.enabled, c.timed());
        if !on || !timed && self.schedule().missed.is_empty() {
            self.say_caught_up();
            self.saves.timer.at = None;
            return;
        }
        let at = *self.saves.timer.at.get_or_insert_with(|| Instant::now() + FIRST);
        let left = at.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            // Looked at when due even if nothing else happens by then.
            self.ctx().request_repaint_after(left);
            return;
        }
        let next = if !self.launcher.active_games().is_empty() {
            WAIT
        } else if self.saves.busy {
            SOON
        } else if self.back_up_due(crate::model::now_unix()) {
            WAIT
        } else {
            self.say_caught_up();
            self.look_for_changes()
        };
        self.saves.timer.at = Some(Instant::now() + next);
        self.ctx().request_repaint_after(next);
    }

    /// Look which saves changed, of the games to back up then, unless that was just done. The answer is
    /// [`saves_changed`](Self::saves_changed). Returns when to look next.
    fn look_for_changes(&mut self) -> Duration {
        if let Some(left) = self.saves.timer.looked.and_then(|t| EVERY.checked_sub(t.elapsed())) {
            return left;
        }
        self.schedule();
        let Some(s) = &self.saves.timer.schedule else { return EVERY };
        let (c, now) = (&self.config.save_backups, crate::model::now_unix());
        let games = self.library.games.iter().filter(|g| super::can_back_up(g)).chain(self.cards_to_back_up());
        let games = games.filter(|g| self.game_when(g) == When::OnChange);
        let keys = games.filter(|g| !crate::saves::online::left_out(g, c)).map(|g| c.key(g));
        let keys: Vec<String> = keys.filter(|k| !s.just_made(k, now)).collect();
        if !keys.is_empty() {
            self.saves.timer.looked = Some(Instant::now());
            self.saves_send(Job::Changes { keys });
        }
        EVERY
    }

    /// These games' saves changed ([`Job::Changes`]).
    pub(super) fn saves_changed(&mut self, keys: Vec<String>) {
        if !keys.is_empty() {
            self.saves.timer.changed = keys.into_iter().collect();
            self.saves.timer.at = Some(Instant::now());
            self.ctx().request_repaint();
        }
    }

    /// Send the next few games whose time is up, whose saves changed, or that were missed. False: none is.
    fn back_up_due(&mut self, now: i64) -> bool {
        self.schedule();
        self.judge_missed();
        let Timer { schedule: Some(s), changed, .. } = &self.saves.timer else { return false };
        // (Emulated games wait until their emulators were looked for.)
        let emulators = self.emulators().is_some();
        let games: Vec<GameInfo> = self
            .library
            .games
            .iter()
            .filter(|g| super::can_back_up(g) && (emulators || g.emu.is_none()))
            .chain(self.cards_to_back_up())
            .filter(|g| {
                let (key, when) = (self.config.save_backups.key(g), self.game_when(g));
                let changed = when == When::OnChange && changed.contains(&key) && !s.waits(&key, now);
                let held = when == When::OnChange && s.just_made(&key, now);
                !held && (changed || s.due(&key, when, now) || s.catch_up(&key, now))
            })
            // Emulated games cost little (nothing is searched), and there may be thousands.
            .scan(0, |sum, g| {
                *sum += if g.emu.is_some() { 1 } else { EMULATED_AS_ONE };
                (*sum <= AT_ONCE * EMULATED_AS_ONE).then_some(g)
            })
            .map(|g| self.game_info(g))
            .collect();
        if games.is_empty() {
            self.saves.timer.changed.clear();
            return false;
        }
        for g in &games {
            self.saves.timer.changed.remove(&g.game.key());
        }
        self.settle_game_rules(games.iter().map(|g| g.id).collect());
        self.saves_send(Job::Backup { games, kind: Kind::Timed, by_hand: false });
        true
    }

    /// Timed backups were made: nothing is said unless one failed (once a run). The next few
    /// games follow at once.
    /// `away`: the backup folder isn't there, so they stay due.
    pub(super) fn timed_done(&mut self, results: &[(GameId, String, Outcome)], away: bool) {
        let now = crate::model::now_unix();
        for (id, name, r) in results {
            let game = self.saves_game(*id).map(|g| (self.config.save_backups.key(g), self.game_when(g)));
            if let Some((key, when)) = game {
                let missed = self.schedule().missed.contains(&key);
                self.schedule().done(key, when, r, now);
                if missed && matches!(r, Outcome::Made(_) | Outcome::Settings(_)) {
                    self.saves.timer.caught_up.push((*id, name.clone()));
                }
            }
            match r {
                Outcome::Made(_) | Outcome::Settings(_) => self.look_again(*id),
                Outcome::Failed(why) if !self.saves.timer.told => {
                    self.saves.timer.told = true;
                    self.notify_error_unlogged(format!("Save backup failed: {name}: {why}"));
                }
                _ => {}
            }
        }
        self.keep_schedule();
        // (Those left wait, for their emulator to close.)
        if results.is_empty() && !away && self.launcher.active_games().is_empty() {
            self.say_caught_up();
        }
        // None looked at (another Lodestar has the backups, or a game started): later.
        let next = match results.is_empty() {
            _ if away => EVERY,
            true => WAIT,
            false => Duration::ZERO,
        };
        self.saves.timer.at = Some(Instant::now() + next);
        self.ctx().request_repaint_after(next);
    }

    /// The game's own choice of when it is backed up (None: the same as all games).
    pub fn set_game_when(&mut self, id: GameId, w: Option<When>) {
        if self.number_waits(id) {
            return;
        }
        self.set_game_rules(id, |r| r.when = w.map(When::code).unwrap_or_default());
    }

    /// The game's own choice of how long its backups are kept (None: the same as all games).
    pub fn set_game_keep(&mut self, id: GameId, k: Option<Keep>) {
        if self.number_waits(id) {
            return;
        }
        self.set_game_rules(id, |r| r.keep = k.map(Keep::code).unwrap_or_default());
    }

    fn set_game_rules(&mut self, id: GameId, change: impl FnOnce(&mut GameRules)) {
        let Some(g) = self.saves_game(id) else { return };
        let (key, mut rules) = (self.config.save_backups.key(g), self.game_rules(g));
        change(&mut rules);
        rules.name = g.name.clone();
        // From when it had another id: what it took over is kept under this one from now on.
        let earlier = if self.config.save_backups.games.contains_key(&key) { None } else { self.earlier_rules(g) };
        if let Some((old, taken)) = earlier {
            let mut left = self.config.save_backups.games.get(&old).cloned().unwrap_or_default();
            if !taken.when.is_empty() {
                left.when.clear();
            }
            if !taken.keep.is_empty() {
                left.keep.clear();
            }
            self.config.save_backups.set_game_rules(&old, left);
        }
        self.config.save_backups.set_game_rules(&key, rules);
        self.save_config();
    }

    /// Before these games are backed up: a choice of when, taken over from an earlier id, becomes
    /// the game's own. (Once it has backups under this id, none is taken over.)
    pub(super) fn settle_game_rules(&mut self, ids: Vec<GameId>) {
        if self.config.save_backups.games.is_empty() {
            return;
        }
        for id in ids {
            let Some(g) = self.saves_game(id) else { continue };
            let own = self.config.save_backups.games.contains_key(&self.config.save_backups.key(g));
            if !self.saves.numbers_open.contains(&id)
                && !own
                && self.earlier_rules(g).is_some_and(|(_, r)| !r.when.is_empty())
            {
                self.set_game_rules(id, |_| {});
            }
        }
    }

    /// The game's own choices, those made while it had another id included.
    pub fn game_rules(&self, g: &Game) -> GameRules {
        let own = self.config.save_backups.games.get(&self.config.save_backups.key(g)).cloned();
        own.or_else(|| self.earlier_rules(g).map(|(_, r)| r)).unwrap_or_default()
    }

    /// The choices made for a game of this name under an id no game of the library has (that
    /// key, and what this game takes over). They may be another game's: how long backups are kept
    /// is taken over only when it keeps all that the choice for all games does, and when they are
    /// made only by a game with no backups of its own yet.
    fn earlier_rules(&self, g: &Game) -> Option<(String, GameRules)> {
        let c = &self.config.save_backups;
        if c.games.is_empty() {
            return None;
        }
        let names = super::game_names(c, g);
        let (key, rules) = c
            .games
            .iter()
            .filter(|(_, r)| names.contains(&super::name_key(&r.name)))
            // (Which console a removed emulated game was on isn't known.)
            .filter(|(k, _)| g.emu.is_none() && !k.starts_with("emulator-") && !k.starts_with("romm-"))
            .find(|(k, _)| !self.library.games.iter().any(|g| self.config.save_backups.key(g) == **k))?;
        let mut rules = rules.clone();
        let own = self.config.save_backups.key(g);
        // (With the backup folder away, that it has none isn't known.)
        let new =
            self.saves.totals.as_ref().is_some_and(|t| {
                t.away.is_none() && !t.all.iter().any(|l| l.first().is_some_and(|b| b.game.key() == own))
            });
        if !new {
            rules.when.clear();
        }
        if rules.keep().is_some_and(|k| !k.keeps_all_of(c.keep_rule())) {
            rules.keep.clear();
        }
        Some((key.clone(), rules))
    }

    /// When this game's saves are backed up: its own choice, else as all games.
    pub(super) fn game_when(&self, g: &Game) -> When {
        self.game_rules(g).when().unwrap_or_else(|| self.config.save_backups.when())
    }

    /// A game's saves are backed up (or are as in its newest backup): its times played start over.
    pub(super) fn plays_backed_up(&mut self, id: GameId) {
        let Some(key) = self.saves_game(id).map(|g| self.config.save_backups.key(g)) else { return };
        if self.schedule().plays.remove(&key).is_some() {
            self.keep_schedule();
        }
    }
}

#[cfg(test)]
mod missed_tests;

#[cfg(test)]
mod tests {
    use super::super::tests::{game, settle};
    use super::*;

    /// The next timed look is now.
    fn due_now(st: &mut AppState) {
        st.saves.timer.at = Some(Instant::now());
        st.saves_timer();
    }

    fn setup(dir: &Path) -> (AppState, GameId, PathBuf) {
        let mut st = AppState::for_test(dir);
        let id = game(&mut st);
        st.saves.started = true;
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.join("backups")));
        let saves = dir.join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("a.sav"), b"one").unwrap();
        st.add_own_save_folder(id, saves.clone());
        settle(&mut st);
        (st, id, saves)
    }

    fn kinds(st: &mut AppState, id: GameId) -> Vec<Kind> {
        st.count_saves();
        settle(st);
        st.backups_of(id).iter().map(|b| b.kind).collect()
    }

    #[test]
    fn a_day_or_a_week_is_up() {
        const DAY: i64 = 86_400;
        let mut s = Schedule::default();
        // The last second of a day here.
        let mut t = 1_000_000_000;
        while day_of(t + 1) == day_of(t) {
            t += if day_of(t + 600) == day_of(t) { 600 } else { 1 };
        }
        assert!(s.due("a", When::Daily, t), "never looked at");
        s.done("a".into(), When::Weekly, &Outcome::Same, t - 7_200);
        assert!(!s.due("a", When::Daily, t));
        assert!(s.due("a", When::Daily, t + 1), "the next day, though not 24 hours later");
        assert!(!s.due("a", When::Weekly, t + 1 + 5 * DAY + 7_200));
        assert!(s.due("a", When::Weekly, t + 1 + 6 * DAY + 7_200));
        assert!(s.due("a", When::Weekly, t - 7_201), "the clock was set back");
        assert!(!s.due("a", When::AfterPlay, t + 99 * DAY) && !s.due("b", When::ByHand, t));
        // One that failed is tried again in an hour, not next week.
        s.done("a".into(), When::Weekly, &Outcome::Failed("full".into()), t);
        assert!(!s.due("a", When::Weekly, t + 60) && s.due("a", When::Weekly, t + 3_600));
        assert!(s.due("a", When::Weekly, t - 9 * DAY), "the clock was set back");
        s.done("a".into(), When::Weekly, &Outcome::Made(1), t + 3_600);
        assert!(!s.due("a", When::Weekly, t + 7_200));
    }

    /// Every third time: not after the first two, then once, then it counts anew; a backup by
    /// hand starts the count over too. The count outlives Lodestar.
    #[test]
    fn every_few_plays() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, id, saves) = setup(dir.path());
        st.config.save_backups.set_when(When::EveryPlays(3));
        st.saves_after_play(id);
        st.saves.timer.schedule = None;
        settle(&mut st);
        st.saves_after_play(id);
        settle(&mut st);
        assert!(st.backups_of(id).is_empty(), "not yet");
        // (The backup itself waits a few seconds after a game closed.)
        st.saves_after_play(id);
        assert!(st.saves.busy, "the third time");
        settle(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::AfterPlay]);
        assert!(Schedule::load(&st.paths.data_dir).plays.is_empty(), "from the start");
        st.saves_after_play(id);
        std::fs::write(saves.join("a.sav"), b"two!").unwrap();
        st.back_up_game_saves(id);
        settle(&mut st);
        assert!(st.schedule().plays.is_empty(), "a backup by hand counts");
        // One made with the game's emulator still open may not have the newest save.
        st.saves_after_play(id);
        settle(&mut st);
        let results = vec![(id, "Quest".to_string(), Outcome::Made(1))];
        let done = |open| crate::saves::worker::Done::BackedUp {
            kind: Kind::Manual,
            results: results.clone(),
            open,
            unread: vec![],
            tidy: Default::default(),
            away: None,
        };
        st.saves_done(done(vec![id]));
        assert!(st.toasts.last().unwrap().text.contains("Quest's emulator is open"), "said");
        assert!(!st.schedule().plays.is_empty(), "still due");
        st.saves_done(done(vec![]));
        assert!(st.schedule().plays.is_empty());
        settle(&mut st);
        // Only by hand, or on a timer: nothing after playing.
        for w in [When::ByHand, When::Daily] {
            st.config.save_backups.set_when(w);
            let before = kinds(&mut st, id).len();
            std::fs::write(saves.join("a.sav"), format!("after {w:?}")).unwrap();
            st.look_for_page(id);
            settle(&mut st);
            st.saves_after_play(id);
            settle(&mut st);
            assert_eq!(kinds(&mut st, id).len(), before, "{w:?}");
            assert!(matches!(st.save_status(id), Some(super::super::SaveStatus::Changed { .. })), "its page says so");
        }
    }

    /// Over a limit with only what is always kept, it is so after every backup, though the one
    /// before goes each time: said once, and a quiet run (only Settings has it) isn't that once.
    #[test]
    fn being_over_a_limit_is_said_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, ..) = setup(dir.path());
        let mut over = |quiet: bool| {
            let tidy = crate::saves::store::Tidy {
                removed: vec![("Quest".into(), 1, 1)],
                thinned: vec![],
                over_game: vec![("Quest".into(), 9)],
                over_total: Some(9),
            };
            st.saves_tidied(tidy, quiet);
            st.saves.notice.clone().unwrap().matches("over your").count()
        };
        assert_eq!([true, true, false, false, true].map(&mut over), [2, 2, 2, 0, 0]);
    }

    /// Once a day: a game whose saves changed is backed up quietly (no message, no progress), one
    /// whose didn't isn't, and nothing happens while a game runs or before the day is up.
    #[test]
    fn once_a_day_what_changed_is_backed_up_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, id, saves) = setup(dir.path());
        due_now(&mut st);
        assert!(!st.saves.busy && st.saves.timer.at.is_none(), "after every play: no timer");
        st.config.save_backups.set_when(When::Daily);
        st.launcher.pretend_running(id);
        due_now(&mut st);
        assert!(!st.saves.busy, "not while a game runs");
        st.launcher.pretend_stopped(id);
        // (Nor when the limits remove a backup: only Settings says that.)
        let said = st.toasts.len();
        let gone = crate::saves::store::Tidy { removed: vec![("Quest".into(), 1, 1)], ..Default::default() };
        st.saves_tidied(gone, true);
        assert!(st.saves.notice.is_some());
        due_now(&mut st);
        assert!(st.saves.busy && st.saves.progress.is_none());
        settle(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::Timed]);
        assert_eq!(st.toasts.len(), said, "nothing is said");
        std::fs::write(saves.join("a.sav"), b"a longer one").unwrap();
        due_now(&mut st);
        assert!(!st.saves.busy, "its day isn't up");
        let a_day_ago = |st: &mut AppState| st.schedule().looked.values_mut().for_each(|t| *t -= 86_400);
        a_day_ago(&mut st);
        due_now(&mut st);
        settle(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::Timed, Kind::Timed]);
        a_day_ago(&mut st);
        due_now(&mut st);
        settle(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 2, "the saves are as they were");
        // Not right after a game closed.
        a_day_ago(&mut st);
        st.saves.timer.at = Some(Instant::now());
        st.saves_after_play(id);
        settle(&mut st);
        st.saves_timer();
        assert!(!st.saves.busy, "it may still be writing");
        // The game's own choice: only by hand, though the others are backed up every day.
        st.set_game_when(id, Some(When::ByHand));
        a_day_ago(&mut st);
        due_now(&mut st);
        assert!(!st.saves.busy);
        assert_eq!(crate::config::Config::load(&st.paths).save_backups, st.config.save_backups);
    }

    /// Look at what changed now, and back up what did, hours after the last such backup.
    fn look_now(st: &mut AppState) {
        st.schedule().made.clear();
        look_soon(st);
    }

    /// … a few minutes after it.
    fn look_soon(st: &mut AppState) {
        st.saves.timer.looked = None;
        for _ in 0..4 {
            due_now(st);
            settle(st);
        }
    }

    /// Backed up when it closes, and when its saves changed without Lodestar starting it: files copied in,
    /// an older save put in place, played elsewhere. Not when only a file's time changed, and not while
    /// it is being played.
    #[test]
    fn what_changed_some_other_way_is_backed_up_too() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, id, saves) = setup(dir.path());
        st.config.save_backups.set_when(When::OnChange);
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::Timed], "it had none");
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 1);
        let said = st.toasts.len();
        std::fs::write(saves.join("b.sav"), b"copied in").unwrap();
        st.launcher.pretend_running(id);
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 1, "not while a game runs");
        st.launcher.pretend_stopped(id);
        due_now(&mut st);
        settle(&mut st);
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::Timed, Kind::Timed]);
        assert_eq!(st.toasts.len(), said, "nothing is said");
        // Written again as it was.
        std::fs::write(saves.join("b.sav"), b"copied in").unwrap();
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 2, "nothing really changed");
        // As in an earlier backup: that one has it.
        std::fs::remove_file(saves.join("b.sav")).unwrap();
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 2, "an earlier backup has them");
        // A program that Lodestar didn't start has the save open.
        std::fs::write(saves.join("a.sav"), b"further on").unwrap();
        let open = std::fs::File::open(saves.join("a.sav")).unwrap();
        let mut game = std::process::Command::new("sleep").arg("60").stdin(open).spawn().unwrap();
        look_now(&mut st);
        let while_open = kinds(&mut st, id).len();
        game.kill().unwrap();
        game.wait().unwrap();
        assert_eq!(while_open, 2, "still being played");
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 2, "tried again a little later");
        st.schedule().again.values_mut().for_each(|t| *t -= EVERY.as_secs() as i64);
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 3);
        assert_eq!(st.toasts.len(), said, "nothing is said");
        // Its drive isn't connected, and then is: with a save made elsewhere on it.
        std::fs::rename(&saves, dir.path().join("away")).unwrap();
        st.schedule().looked.clear();
        look_now(&mut st);
        std::fs::rename(dir.path().join("away"), &saves).unwrap();
        std::fs::write(saves.join("a.sav"), b"made elsewhere").unwrap();
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 4);
        // Played in Lodestar: at once.
        std::fs::write(saves.join("a.sav"), b"played").unwrap();
        st.saves_after_play(id);
        settle(&mut st);
        assert_eq!(kinds(&mut st, id)[0], Kind::AfterPlay);
        // Its own choice stands.
        st.set_game_when(id, Some(When::ByHand));
        std::fs::write(saves.join("a.sav"), b"and once more").unwrap();
        look_now(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 5);
    }

    /// A save that is different at every look makes one backup in six hours, and doesn't push the earlier ones
    /// out. Closing the game and Back up now aren't held back, and its page says that the saves changed.
    #[test]
    fn saves_that_always_change_are_backed_up_once_in_six_hours() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, id, saves) = setup(dir.path());
        st.config.save_backups.set_when(When::OnChange);
        st.config.save_backups.set_keep_rule(crate::saves::rules::Keep::Last(0));
        st.back_up_as(&[id], Kind::Manual, true);
        settle(&mut st);
        let first = st.latest_backup(id).unwrap().path;
        let mut n = 0;
        let mut change = || {
            n += 1;
            std::fs::write(saves.join("a.sav"), format!("state {n}")).unwrap();
        };
        for _ in 0..12 {
            change();
            look_soon(&mut st);
        }
        assert_eq!(kinds(&mut st, id), [Kind::Timed, Kind::Manual]);
        assert!(first.exists());
        // Also after a new start of Lodestar.
        st.saves.timer.schedule = None;
        look_soon(&mut st);
        assert_eq!(kinds(&mut st, id).len(), 2);
        st.saves.page_view = None;
        st.look_for_page(id);
        settle(&mut st);
        assert_eq!(st.page_saves(id).unwrap().changed, Some(true));
        st.saves_after_play(id);
        settle(&mut st);
        change();
        st.back_up_as(&[id], Kind::Manual, true);
        settle(&mut st);
        assert_eq!(kinds(&mut st, id), [Kind::Manual, Kind::AfterPlay, Kind::Timed, Kind::Manual]);
        // The time is up; and the clock was set back.
        for ago in [-APART, 3_600] {
            change();
            look_soon(&mut st);
            let before = kinds(&mut st, id).len();
            st.schedule().made.values_mut().for_each(|t| *t += ago);
            look_soon(&mut st);
            assert_eq!(kinds(&mut st, id).len(), before + 1, "{ago}");
        }
    }

    /// One look is asked for every few minutes, not one after the other.
    #[test]
    fn a_look_at_what_changed_comes_every_few_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, ..) = setup(dir.path());
        st.config.save_backups.set_when(When::OnChange);
        look_now(&mut st);
        let sent = st.saves.sent;
        due_now(&mut st);
        assert_eq!(st.saves.sent, sent);
        let left = st.saves.timer.at.unwrap().saturating_duration_since(Instant::now());
        assert!(left > EVERY / 2 && left <= EVERY, "{left:?}");
    }
}
