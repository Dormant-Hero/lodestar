//! When games' saves are backed up on their own (Settings → Save backups, `rules::When`): each
//! time a game closes, every few times, or once a day or week while Lodestar is open. The timed
//! ones run quietly, at low priority, a few games at a time, and never while a game runs.

use crate::app::AppState;
use crate::model::{Game, GameId};
use crate::saves::archive::Kind;
use crate::saves::find::GameInfo;
use crate::saves::rules::{Keep, When};
use crate::saves::worker::{Job, Outcome};
use crate::saves::{GameRules, SavesConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The first look after Lodestar starts, or after a schedule was chosen: starting and the player
/// come first.
const FIRST: Duration = Duration::from_secs(2 * 60);
/// Between looks for games whose day or week is up.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// While a game runs, or other save-backup work does.
const WAIT: Duration = Duration::from_secs(60);
/// Games in one go, so that anything the player asks for meanwhile doesn't wait for them all.
const AT_ONCE: usize = 20;

/// What is remembered between runs, by game key (`<data>/save-backups/schedule.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    /// When the game's day or week was last up and its saves were looked at.
    looked: BTreeMap<String, i64>,
    /// Times played since its last backup (only for games backed up every few times).
    plays: BTreeMap<String, u32>,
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

    /// The game's day or week is up. A time to come (the clock was set back) counts as up.
    fn due(&self, key: &str, when: When, now: i64) -> bool {
        let Some(every) = when.every() else { return false };
        self.looked.get(key).is_none_or(|&t| t > now || now - t >= every)
    }
}

/// The app's side of it, while Lodestar runs.
#[derive(Default)]
pub struct Timer {
    /// Read once, when first needed.
    schedule: Option<Schedule>,
    /// The next look (None: no timed schedule is in use).
    at: Option<Instant>,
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
        let c = &self.config.save_backups;
        let Some(g) = self.library.get(id).filter(|g| c.enabled && super::can_back_up(g)) else { return };
        let key = SavesConfig::key(g);
        let now = match self.game_when(g) {
            When::AfterPlay => true,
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
        }
    }

    /// Per tick: once a game's day or week is up, its saves are backed up if they changed.
    pub(super) fn saves_timer(&mut self) {
        let c = &self.config.save_backups;
        if !c.enabled || !c.timed() {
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
        let waits = self.saves.busy || !self.launcher.active_games().is_empty();
        let next = if waits || self.back_up_due(crate::model::now_unix()) { WAIT } else { EVERY };
        self.saves.timer.at = Some(Instant::now() + next);
        self.ctx().request_repaint_after(next);
    }

    /// Send the next few games whose time is up. False: none is.
    fn back_up_due(&mut self, now: i64) -> bool {
        self.schedule();
        let Some(s) = &self.saves.timer.schedule else { return false };
        let games: Vec<GameInfo> = self
            .library
            .games
            .iter()
            .filter(|g| super::can_back_up(g))
            .filter(|g| s.due(&SavesConfig::key(g), self.game_when(g), now))
            .take(AT_ONCE)
            .map(|g| self.game_info(g))
            .collect();
        if games.is_empty() {
            return false;
        }
        self.saves_send(Job::Backup { games, kind: Kind::Timed, by_hand: false });
        true
    }

    /// Timed backups were made: nothing is said unless one failed (once a run). The next few
    /// games follow at once.
    pub(super) fn timed_done(&mut self, results: &[(GameId, String, Outcome)]) {
        let now = crate::model::now_unix();
        for (id, name, r) in results {
            if let Some(key) = self.library.get(*id).map(SavesConfig::key) {
                self.schedule().looked.insert(key, now);
            }
            match r {
                Outcome::Made(_) => self.look_again(*id),
                Outcome::Failed(why) if !self.saves.timer.told => {
                    self.saves.timer.told = true;
                    self.notify_error_unlogged(format!("Save backup failed: {name}: {why}"));
                }
                _ => {}
            }
        }
        self.keep_schedule();
        // None looked at (another Lodestar has the backups, or a game started): later.
        let next = if results.is_empty() { WAIT } else { Duration::ZERO };
        self.saves.timer.at = Some(Instant::now() + next);
        self.ctx().request_repaint_after(next);
    }

    /// The game's own choice of when it is backed up (None: the same as all games).
    pub fn set_game_when(&mut self, id: GameId, w: Option<When>) {
        self.set_game_rules(id, |r| r.when = w.map(When::code).unwrap_or_default());
    }

    /// The game's own choice of how long its backups are kept (None: the same as all games).
    pub fn set_game_keep(&mut self, id: GameId, k: Option<Keep>) {
        self.set_game_rules(id, |r| r.keep = k.map(Keep::code).unwrap_or_default());
    }

    fn set_game_rules(&mut self, id: GameId, change: impl FnOnce(&mut GameRules)) {
        let Some(g) = self.library.get(id) else { return };
        let (key, mut rules) = (SavesConfig::key(g), self.game_rules(g));
        change(&mut rules);
        rules.name = g.name.clone();
        // From when it had another id: they are kept under this one from now on.
        if let Some(old) = self.earlier_rules(g).cloned() {
            self.config.save_backups.games.remove(&old);
        }
        self.config.save_backups.set_game_rules(&key, rules);
        self.save_config();
    }

    /// The game's own choices, those made while it had another id included.
    pub fn game_rules(&self, g: &Game) -> GameRules {
        let games = &self.config.save_backups.games;
        let own = games.get(&SavesConfig::key(g));
        own.or_else(|| self.earlier_rules(g).and_then(|k| games.get(k))).cloned().unwrap_or_default()
    }

    /// The key of the choices a game of this name made under an id no game of the library has.
    fn earlier_rules(&self, g: &Game) -> Option<&String> {
        let games = &self.config.save_backups.games;
        if games.is_empty() {
            return None;
        }
        let names = super::game_names(g);
        let mut named = games.iter().filter(|(_, r)| names.contains(&super::name_key(&r.name))).map(|(k, _)| k);
        named.find(|k| !self.library.games.iter().any(|g| SavesConfig::key(g) == **k))
    }

    /// When this game's saves are backed up: its own choice, else as all games.
    fn game_when(&self, g: &Game) -> When {
        self.game_rules(g).when().unwrap_or_else(|| self.config.save_backups.when())
    }

    /// A game's saves are backed up (or are as in its newest backup): its times played start over.
    pub(super) fn plays_backed_up(&mut self, id: GameId) {
        let Some(key) = self.library.get(id).map(SavesConfig::key) else { return };
        if self.schedule().plays.remove(&key).is_some() {
            self.keep_schedule();
        }
    }
}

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
        st.config.save_backups.folder = Some(dir.join("backups"));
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
        let mut s = Schedule::default();
        assert!(s.due("a", When::Daily, 1_000_000), "never looked at");
        s.looked.insert("a".into(), 1_000_000);
        assert!(!s.due("a", When::Daily, 1_000_000 + 86_399));
        assert!(s.due("a", When::Daily, 1_000_000 + 86_400));
        assert!(!s.due("a", When::Weekly, 1_000_000 + 6 * 86_400));
        assert!(s.due("a", When::Weekly, 1_000_000 + 7 * 86_400));
        assert!(s.due("a", When::Weekly, 999_999), "the clock was set back");
        assert!(!s.due("a", When::AfterPlay, i64::MAX) && !s.due("b", When::ByHand, i64::MAX));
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
        st.saves_after_play(id);
        assert!(!st.saves.busy, "not yet");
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
        // Only by hand, or on a timer: nothing after playing.
        for w in [When::ByHand, When::Daily] {
            st.config.save_backups.set_when(w);
            st.saves_after_play(id);
            assert!(!st.saves.busy, "{w:?}");
        }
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
        let said = st.toasts.len();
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
        // The game's own choice: only by hand, though the others are backed up every day.
        st.set_game_when(id, Some(When::ByHand));
        a_day_ago(&mut st);
        due_now(&mut st);
        assert!(!st.saves.busy);
        assert_eq!(crate::config::Config::load(&st.paths).save_backups, st.config.save_backups);
    }
}
