//! When the look after a play runs (`saves::learn`), for a game whose saves Lodestar can't find.

use super::can_back_up;
use crate::app::AppState;
use crate::model::{Game, GameId, now_unix};
use crate::saves::find::GameInfo;
use crate::saves::learn::look::{Play, same_game};
use crate::saves::worker::Job;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// After a game closes: it and its launcher may still be writing.
const CLOSED: Duration = Duration::from_secs(30);
/// After a look that made way for something else.
const AGAIN: Duration = Duration::from_secs(5);
/// The awake time played may be this much longer than what the clock says.
const CLOCK: i64 = 120;

#[derive(Default)]
pub struct Learning {
    /// Off, and nothing switches it on: it reads file names after a play, so it waits for the
    /// question on the game's page and its switch.
    pub(super) on: bool,
    waiting: Option<(Instant, Box<Play>)>,
    /// The start of the play that was given to the worker to look at; None once a game started since.
    given: Option<i64>,
    /// When games last ended in this run, by the clock (the play history keeps the time awake).
    ended: HashMap<GameId, i64>,
}

/// Not of an emulated game: its emulator says where its saves are, and it has no prefix.
fn can_learn(g: &Game) -> bool {
    can_back_up(g) && g.emu.is_none()
}

impl AppState {
    /// Any run of a game that had started ended (`game_exited`), a play or not.
    pub(crate) fn learn_game_ended(&mut self, id: GameId) {
        if !self.saves.learning.on || !self.config.save_backups.enabled {
            return;
        }
        let now = now_unix();
        self.saves.learning.ended.insert(id, now);
        let Some(g) = self.library.get(id).filter(|g| can_learn(g)) else { return };
        let game = self.game_info(g);
        let entries = self.library.games.iter().filter(|o| can_learn(o)).map(|o| self.game_info(o));
        let games = entries.filter(|o| o.id == id || same_game(&game, o)).map(|o| o.game).collect();
        let until = now.saturating_add_unsigned(CLOSED.as_secs());
        self.saves_send(Job::LearnEnd { games, until });
    }

    /// A play that counted ended (`game_exited`), `secs` of it awake.
    pub(crate) fn learn_after_play(&mut self, id: GameId, started: i64, secs: u64) {
        if !self.saves.learning.on || !self.config.save_backups.enabled {
            return;
        }
        let Some(g) = self.library.get(id).filter(|g| can_learn(g)) else { return };
        let game = self.game_info(g);
        let ended = now_unix();
        let others: Vec<GameInfo> =
            self.library.games.iter().filter(|o| o.id != id && can_learn(o)).map(|o| self.game_info(o)).collect();
        // The clock was set back: the dates say nothing. Another game ran too: nor whose they are.
        let secs = i64::try_from(secs).unwrap_or(i64::MAX);
        let active = self.launcher.active_games();
        let during =
            |s: &crate::history::Session| s.started < ended && s.started.saturating_add_unsigned(s.secs) > started;
        let too = |o: &crate::model::Game| {
            o.id != id
                && (active.contains(&o.id)
                    || self.saves.learning.ended.get(&o.id).is_some_and(|at| *at > started)
                    || self.history.of_game(o.id).iter().any(during))
                && !same_game(&game, &self.game_info(o))
        };
        if ended - started < secs.saturating_sub(CLOCK) || self.library.games.iter().any(too) {
            return;
        }
        self.saves.learning.waiting = Some((Instant::now() + CLOSED, Box::new(Play { game, others, started })));
        self.ctx().request_repaint_after(CLOSED);
    }

    /// A game starts.
    pub(crate) fn learn_before_play(&mut self, id: GameId, now: i64) {
        if !self.saves.learning.on || !self.config.save_backups.enabled {
            return;
        }
        self.saves.learning.waiting = None;
        self.saves.learning.given = None;
        if let Some(g) = self.library.get(id).filter(|g| can_learn(g)) {
            let game = self.game_info(g).game;
            self.saves_send(Job::LearnStart { game, now });
        }
    }

    /// Per tick: the look, once the game has been closed for a while and no other runs.
    pub(super) fn learn_timer(&mut self) {
        let Some((at, _)) = &self.saves.learning.waiting else { return };
        let left = at.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            self.ctx().request_repaint_after(left);
        } else if let Some((_, play)) = self.saves.learning.waiting.take()
            && self.launcher.active_games().is_empty()
        {
            self.saves.learning.given = Some(play.started);
            self.saves_send(Job::Learn(play));
        }
    }

    /// The look made way for something else (often only the count after the backup of that very play): once
    /// more in a moment, unless a game started since.
    pub(super) fn learn_again(&mut self, play: Box<Play>) {
        let l = &mut self.saves.learning;
        if l.waiting.is_none() && l.given == Some(play.started) && self.launcher.active_games().is_empty() {
            l.waiting = Some((Instant::now() + AGAIN, play));
            self.ctx().request_repaint_after(AGAIN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::settle;
    use super::*;
    use crate::model::{LaunchSpec, ScannedGame, Source};
    use std::path::Path;

    /// Two made-up games in one prefix, each a program that saves; the list is there and knows
    /// neither.
    fn setup(dir: &Path) -> (AppState, GameId, GameId) {
        let mut st = AppState::for_test(dir);
        let prefix = dir.join("prefix");
        let user = prefix.join("drive_c/users/steamuser/AppData/Roaming");
        std::fs::create_dir_all(&user).unwrap();
        let scanned = ["One", "Two"].map(|n| {
            let mut g = ScannedGame::new(Source::Desktop, format!("{n}.desktop"), format!("Quest {n}"));
            let saves = user.join(format!("Emu/{n}"));
            let script = format!(
                "sleep 0.4 && mkdir -p '{0}' && echo x > '{0}/save1.dat' && echo x > '{0}/game.log' && sleep 1.2",
                saves.display()
            );
            g.launch = Some(LaunchSpec::Command {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                cwd: None,
                env: vec![("WINEPREFIX".into(), prefix.display().to_string())],
            });
            g
        });
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&scanned, &[Source::Desktop]).unwrap();
        st.reload_library();
        let id = |n: &str| st.library.games.iter().find(|g| g.name == n).unwrap().id;
        let ids = (id("Quest One"), id("Quest Two"));
        let cache = st.paths.cache_dir.join("save-backups");
        std::fs::create_dir_all(&cache).unwrap();
        let list = crate::saves::manifest::Data::default();
        std::fs::write(cache.join("manifest.json"), serde_json::to_vec(&list).unwrap()).unwrap();
        st.saves.started = true;
        st.config.save_backups.enabled = true;
        (st, ids.0, ids.1)
    }

    fn played(st: &mut AppState, id: GameId) {
        st.launch(id);
        assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "game never exited");
    }

    /// The wait after a game closed is over, and any after a look that made way.
    fn look_now(st: &mut AppState) {
        let start = Instant::now();
        while let Some((at, _)) = &mut st.saves.learning.waiting {
            assert!(start.elapsed() < Duration::from_secs(20), "the look never comes to its end");
            *at = Instant::now();
            st.learn_timer();
            settle(st);
        }
        settle(st);
    }

    fn learned(st: &AppState) -> String {
        std::fs::read_to_string(st.paths.data_dir.join("save-backups/learned.json")).unwrap_or_default()
    }

    /// As Lodestar ships: nothing is looked at after a play.
    #[test]
    fn it_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, _) = setup(dir.path());
        played(&mut st, one);
        assert!(st.saves.learning.waiting.is_none());
        look_now(&mut st);
        assert_eq!(learned(&st), "");
    }

    #[test]
    fn games_in_one_prefix_are_told_apart_by_when_they_ran() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, two) = setup(dir.path());
        st.saves.learning.on = true;
        played(&mut st, one);
        assert!(st.saves.learning.waiting.is_some(), "after a while");
        look_now(&mut st);
        let after = learned(&st);
        assert!(after.contains("Emu/One") && !after.contains("Emu/Two"), "{after}");
        assert!(!after.contains("save1.dat") && !after.contains("game.log"), "no file's name: {after}");
        std::thread::sleep(Duration::from_millis(1100));
        played(&mut st, two);
        look_now(&mut st);
        let v: serde_json::Value = serde_json::from_str(&learned(&st)).unwrap();
        for n in ["One", "Two"] {
            let folders = v["games"][format!("desktop-{n}.desktop")]["folders"].as_array().unwrap();
            assert_eq!(folders.len(), 1, "{v}");
            assert!(folders[0]["path"].as_str().unwrap().ends_with(&format!("Emu/{n}")), "{v}");
            assert_eq!(folders[0]["sure"], "Clear");
        }
    }

    /// The count of the backups that follows the play's own backup isn't the end of the look, but a game that
    /// starts is.
    #[test]
    fn a_look_that_made_way_comes_again_unless_a_game_started() {
        use std::os::fd::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, two) = setup(dir.path());
        st.saves.learning.on = true;
        played(&mut st, one);
        settle(&mut st);
        let lock = std::fs::File::create(st.paths.data_dir.join("save-backups/lock")).unwrap();
        // The look waits for the lock, and the count is asked for meanwhile.
        let made_way = |st: &mut AppState| {
            // SAFETY: flock on a file of this test's own.
            assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) }, 0);
            st.saves.learning.waiting.as_mut().unwrap().0 = Instant::now();
            st.learn_timer();
            st.count_saves();
            assert!(st.saves.learning.waiting.is_none());
            // SAFETY: as above.
            assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) }, 0);
        };
        made_way(&mut st);
        settle(&mut st);
        assert!(st.saves.learning.waiting.is_some(), "again in a moment");
        assert_eq!(learned(&st).matches("Emu/One").count(), 0);
        made_way(&mut st);
        st.learn_before_play(two, now_unix());
        settle(&mut st);
        assert!(st.saves.learning.waiting.is_none(), "a game started since");
        assert_eq!(learned(&st).matches("Emu/One").count(), 0);
    }

    #[test]
    fn nothing_is_learned_of_an_emulated_game() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, _) = setup(dir.path());
        st.saves.learning.on = true;
        let g = st.library.games.iter_mut().find(|g| g.id == one).unwrap();
        g.emu = Some(crate::model::EmuRef { rom: dir.path().join("Quest.gba"), ..Default::default() });
        assert!(can_back_up(g));
        st.learn_after_play(one, now_unix() - 100, 100);
        assert!(st.saves.learning.waiting.is_none());
    }

    #[test]
    fn nothing_is_learned_when_another_game_ran_or_the_clock_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, two) = setup(dir.path());
        st.saves.learning.on = true;
        let now = now_unix();
        st.learn_after_play(one, now - 100, 5_000);
        assert!(st.saves.learning.waiting.is_none(), "the clock was set back");
        let other =
            |started| crate::history::Session { game: two, started, secs: 60, ended: crate::history::Ended::Closed };
        st.history.push(other(now - 1_000));
        st.learn_after_play(one, now - 100, 100);
        assert!(st.saves.learning.waiting.is_some(), "an earlier play of another");
        st.learn_before_play(two, now);
        assert!(st.saves.learning.waiting.is_none(), "another starts");
        st.history.push(other(now - 120));
        st.learn_after_play(one, now - 100, 100);
        assert!(st.saves.learning.waiting.is_none(), "another ended during it");
        // Its time awake says it ended before; the clock says otherwise.
        let dir = tempfile::tempdir().unwrap();
        let (mut st, one, two) = setup(dir.path());
        st.saves.learning.on = true;
        st.history.push(other(now - 3_600));
        st.learn_game_ended(two);
        st.learn_after_play(one, now - 100, 100);
        assert!(st.saves.learning.waiting.is_none(), "the computer slept while it ran");
        st.config.save_backups.enabled = false;
        st.learn_after_play(one, now - 30, 30);
        assert!(st.saves.learning.waiting.is_none(), "save backups are off");
    }
}
