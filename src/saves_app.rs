//! Save backups (`saves`): the `AppState` side. Backing up a game, a category or everything,
//! after playing, restoring, a game's save folders and backups for the dialog / menu, and what
//! the toasts say. Every job runs on the save-backups thread (`saves::worker`).

use crate::app::AppState;
use crate::model::{Game, GameId, Source};
use crate::saves::archive::Kind;
use crate::saves::find::GameInfo;
use crate::saves::manifest::{Checked, Meta};
use crate::saves::worker::{Ctx, Done, Job, Outcome, Totals, View, Worker};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct SavesState {
    worker: Option<Worker>,
    /// Jobs sent and not finished.
    pub busy: bool,
    /// Jobs sent in all (busy until the thread has done as many).
    sent: u64,
    /// "Back up all saves now": (done, of, the game now).
    pub progress: Option<(usize, usize, String)>,
    /// The game whose save folders and backups are open, and what was found (None while it looks).
    pub view: Option<(GameId, Option<View>)>,
    /// What the backups use in all (Settings), once asked.
    pub totals: Option<Totals>,
    /// The last time the limits removed backups, or a game was over them (Settings shows it).
    pub notice: Option<String>,
    /// The save-location list's last check.
    pub list: Option<Meta>,
    /// A restore is running for this game.
    pub restoring: Option<GameId>,
    /// The last restore's outcome for the open view (Ok = done, Err = why not).
    pub restored: Option<(GameId, Result<String, String>)>,
    /// "Over your total limit" was said this session (it is said once).
    told_over: bool,
    started: bool,
}

/// Games whose saves Lodestar can look for (not emulated, streamed or cloud games yet).
pub fn can_back_up(g: &Game) -> bool {
    !matches!(g.source, Source::Emulator | Source::Romm | Source::Moonlight) && !g.is_cloud()
}

impl AppState {
    fn saves_ctx(&self) -> Ctx {
        let c = &self.config.save_backups;
        Ctx {
            folder: c.folder(&self.paths),
            limits: crate::saves::store::Limits::of(c),
            paths: self.paths.clone(),
            scan: self.config.scan.clone(),
            online: c.enabled,
            include_cloud: c.include_cloud,
        }
    }

    fn saves_send(&mut self, job: Job) {
        let ctx = self.saves_ctx();
        if self.saves.worker.is_none() {
            let ui = self.ctx().clone();
            self.saves.worker = Some(Worker::start(move || ui.request_repaint()));
        }
        if let Some(w) = &self.saves.worker {
            w.send(ctx, job);
            self.saves.sent += 1;
        }
        self.saves.busy = true;
    }

    /// At start: an interrupted restore is finished (always, even with backups off since),
    /// half-written backups are tidied, and the list is checked when due.
    fn saves_start(&mut self) {
        self.saves.started = true;
        let journal = self.paths.data_dir.join("save-backups/restore-journal.json");
        if self.config.save_backups.enabled || journal.exists() {
            self.saves_send(Job::Recover);
        }
        if self.config.save_backups.enabled {
            self.saves_send(Job::CheckList { force: false });
            self.count_saves();
        }
    }

    fn game_info(&self, g: &Game) -> GameInfo {
        let key = format!("{}-{}", g.source.key(), g.source_id);
        let own = self.config.save_backups.own.get(&key).cloned().unwrap_or_default();
        GameInfo::of(g, own)
    }

    /// The player's own save folders for a game.
    pub fn own_save_folders(&self, id: GameId) -> Vec<PathBuf> {
        let Some(g) = self.library.get(id) else { return vec![] };
        self.game_info(g).own
    }

    /// Add one of the player's own save folders to a game (and look again).
    pub fn add_own_save_folder(&mut self, id: GameId, path: PathBuf) {
        let Some(g) = self.library.get(id) else { return };
        let key = format!("{}-{}", g.source.key(), g.source_id);
        let v = self.config.save_backups.own.entry(key).or_default();
        if !v.contains(&path) {
            v.push(path);
        }
        self.save_config();
        self.look_at_saves(id);
    }

    pub fn remove_own_save_folder(&mut self, id: GameId, path: &Path) {
        let Some(g) = self.library.get(id) else { return };
        let key = format!("{}-{}", g.source.key(), g.source_id);
        if let Some(v) = self.config.save_backups.own.get_mut(&key) {
            v.retain(|p| p != path);
            if v.is_empty() {
                self.config.save_backups.own.remove(&key);
            }
        }
        self.save_config();
        self.look_at_saves(id);
    }

    /// Back up these games' saves now (a category, all games). Games whose store keeps their
    /// saves in its cloud are left out unless the settings include them.
    pub fn back_up_saves(&mut self, ids: &[GameId]) {
        self.back_up_as(ids, Kind::Manual, false);
    }

    /// Back up one game's saves now, by hand (its Save backups dialog / menu): also when its
    /// store's cloud keeps them.
    pub fn back_up_game_saves(&mut self, id: GameId) {
        self.back_up_as(&[id], Kind::Manual, true);
    }

    fn back_up_as(&mut self, ids: &[GameId], kind: Kind, by_hand: bool) {
        if !self.config.save_backups.enabled {
            return;
        }
        let games: Vec<GameInfo> = ids
            .iter()
            .filter_map(|id| self.library.get(*id))
            .filter(|g| can_back_up(g))
            .map(|g| self.game_info(g))
            .collect();
        if games.is_empty() {
            if kind == Kind::Manual {
                self.notify("Emulated, streamed and cloud games' saves can't be backed up.");
            }
            return;
        }
        if games.len() > 1 && self.saves.progress.is_some() {
            self.notify("Already backing up saves…");
            return;
        }
        if games.len() > 1 {
            self.saves.progress = Some((0, games.len(), String::new()));
        }
        self.saves_send(Job::Backup { games, kind, by_hand });
    }

    /// Back up every game's saves.
    pub fn back_up_all_saves(&mut self) {
        let ids: Vec<GameId> = self.library.games.iter().filter(|g| can_back_up(g)).map(|g| g.id).collect();
        self.back_up_saves(&ids);
    }

    /// A game closed (`game_exited`): its saves are backed up when the player asked for that.
    pub(crate) fn saves_after_play(&mut self, id: GameId) {
        let c = &self.config.save_backups;
        if c.enabled && c.after_play {
            self.back_up_as(&[id], Kind::AfterPlay, false);
        }
    }

    /// A restore waits: this game, or any game started from Lodestar, runs.
    pub fn restore_waits(&self, id: GameId) -> bool {
        crate::ui::launching::is_active(self, id) || !self.launcher.active_games().is_empty()
    }

    /// Restore one of a game's backups (refused while it runs).
    pub fn restore_saves(&mut self, id: GameId, backup: PathBuf) {
        let Some(g) = self.library.get(id) else { return };
        if self.saves.restoring.is_some() {
            self.notify("One restore at a time: wait for the one running.");
            return;
        }
        if self.restore_waits(id) {
            let why = format!("Close {} first: saves are never restored while a game runs.", g.display_name());
            self.saves.restored = Some((id, Err(why.clone())));
            self.notify_error(why);
            return;
        }
        let game = self.game_info(g);
        self.saves.restoring = Some(id);
        self.saves.restored = None;
        self.saves_send(Job::Restore { game, backup });
    }

    /// Look up a game's save folders and backups (`saves.view`).
    pub fn look_at_saves(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let game = self.game_info(g);
        let keep = self.saves.view.take().filter(|(v, _)| *v == id).and_then(|(_, v)| v);
        self.saves.view = Some((id, keep));
        self.saves_send(Job::Look { game });
    }

    /// The dialog / menu closed.
    pub fn close_saves_view(&mut self) {
        self.saves.view = None;
        self.saves.restored = None;
    }

    /// Ask what the backups use (Settings).
    pub fn count_saves(&mut self) {
        self.saves_send(Job::Totals);
    }

    /// "Check now": the save-location list, asked at once (still a conditional request).
    pub fn check_save_list(&mut self) {
        self.saves_send(Job::CheckList { force: true });
    }

    /// The save-location list's last check (read from the cache once).
    pub fn save_list_meta(&mut self) -> Meta {
        self.saves.list.get_or_insert_with(|| crate::saves::manifest::read_meta(&self.paths.cache_dir)).clone()
    }

    /// Save backups switched on or off (Settings).
    pub fn saves_switched(&mut self) {
        self.save_config();
        if self.config.save_backups.enabled {
            self.saves_send(Job::Recover);
            self.saves_send(Job::CheckList { force: false });
            self.count_saves();
        }
    }

    /// Open the backup folder in the file manager (made first when missing).
    pub fn open_saves_folder(&mut self, id: Option<GameId>) {
        let c = &self.config.save_backups;
        let mut dir = c.folder(&self.paths);
        if let Some(g) = id.and_then(|id| self.library.get(id)) {
            let game = self.game_info(g).game;
            let d = crate::saves::store::game_dir(&dir, &game);
            if d.is_dir() {
                dir = d;
            }
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.notify_error(format!("Couldn't open the backup folder: {e}"));
            return;
        }
        self.open_path(&dir);
    }

    /// Each frame: keep the worker's list of running games current, and take its answers.
    pub(crate) fn poll_saves(&mut self) {
        if !self.saves.started {
            self.saves_start();
        }
        let Some(w) = &self.saves.worker else { return };
        {
            let active = self.launcher.active_games();
            let mut r = w.running.lock();
            if r.len() != active.len() || active.iter().any(|a| !r.contains(a)) {
                r.clear();
                r.extend(active.iter().copied());
            }
        }
        let done: Vec<Done> = w.rx.try_iter().collect();
        for d in done {
            self.saves_done(d);
        }
    }

    fn saves_done(&mut self, d: Done) {
        match d {
            // An earlier job's "idle" can arrive after a new one was sent.
            Done::Idle(done) if done < self.saves.sent => {}
            Done::Idle(_) => {
                self.saves.busy = false;
                self.saves.progress = None;
            }
            Done::Progress { done, total, name } => self.saves.progress = Some((done, total, name)),
            Done::Looked { id, view } => {
                if self.saves.view.as_ref().is_some_and(|(v, _)| *v == id) {
                    self.saves.view = Some((id, Some(view)));
                }
            }
            Done::Totals(t) => self.saves.totals = Some(t),
            Done::ListChecked { checked, meta } => {
                if let Checked::Failed(why) = &checked {
                    log::info!("save-location list not checked: {why}");
                }
                self.saves.list = Some(meta);
            }
            Done::Recovered(r) => {
                if r.settled && r.was_done && r.unknown.is_empty() {
                    log::info!("{}", r.message());
                } else {
                    self.notify_long(r.message());
                }
            }
            Done::Restored { id, name, result, tidy } => {
                self.saves.restoring = None;
                let line = match &result {
                    Ok(r) if r.same => Ok(format!("{name}'s saves are already the ones in this backup.")),
                    Ok(r) => {
                        let mut t = format!("{name}: saves restored.");
                        if r.undo.is_some() {
                            t.push_str(
                                " The saves you had are kept as a \"Before a restore\" backup, so you can undo this.",
                            );
                        }
                        if !r.kept.is_empty() {
                            t.push_str(&format!(
                                " {} file(s) changed while restoring; the earlier version of each is kept beside it as \
                                 \".before-restore\".",
                                r.kept.len()
                            ));
                        }
                        if r.left_alone > 0 {
                            t.push_str(&format!(
                                " {} other file(s) in the save folders that the backup doesn't have were left as they are.",
                                r.left_alone
                            ));
                        }
                        Ok(t)
                    }
                    Err(why) => Err(why.clone()),
                };
                match &line {
                    Ok(t) => self.notify_long(t.clone()),
                    Err(t) => self.notify_error(t.clone()),
                }
                self.saves.restored = Some((id, line));
                self.saves_tidied(tidy);
                self.count_saves();
            }
            Done::BackedUp { kind, results, tidy } => {
                let one = results.len() == 1;
                let mut made = 0;
                let mut bytes = 0;
                let mut failed = vec![];
                for (id, name, r) in &results {
                    match r {
                        Outcome::Made(b) => {
                            made += 1;
                            bytes += b;
                            if one {
                                self.notify(format!("Saves backed up: {name} ({})", crate::saves::size_label(*b)));
                            }
                        }
                        Outcome::Same if one && kind == Kind::Manual => {
                            self.notify(format!("{name}: no changes since the last backup."))
                        }
                        Outcome::NoSaves { known } if one && kind == Kind::Manual => self.notify(if *known {
                            format!("No saves of {name} were found on this computer.")
                        } else {
                            format!(
                                "Lodestar doesn't know where {name} keeps its saves. Add its save folder in desktop \
                                 mode: right-click it → Save backups…"
                            )
                        }),
                        Outcome::Failed(why) => failed.push(format!("{name}: {why}")),
                        _ => {}
                    }
                    if self.saves.view.as_ref().is_some_and(|(v, _)| v == id) {
                        self.look_at_saves(*id);
                    }
                }
                if !one && made == 0 && failed.is_empty() {
                    self.notify("Save backups: no changes since the last backups.");
                } else if !one {
                    self.notify_long(format!(
                        "Save backups: saves of {made} game{} backed up ({}){}.",
                        if made == 1 { "" } else { "s" },
                        crate::saves::size_label(bytes),
                        if failed.is_empty() { String::new() } else { format!(", {} couldn't be", failed.len()) }
                    ));
                }
                for f in failed.iter().take(3) {
                    self.notify_error(format!("Save backup failed: {f}"));
                }
                self.saves_tidied(tidy);
                self.count_saves();
            }
        }
    }

    fn saves_tidied(&mut self, mut tidy: crate::saves::store::Tidy) {
        // Still over the total after removing all it may: said once a session (the backups left
        // are the newest of each game and those made before a restore).
        if tidy.over_total.is_some() && tidy.removed.is_empty() && tidy.over_game.is_empty() {
            if self.saves.told_over {
                tidy.over_total = None;
            }
            self.saves.told_over = true;
        }
        if let Some(s) = tidy.summary() {
            self.notify_long(s.clone());
            let day = crate::saves::store::day_label(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0),
            );
            self.saves.notice = Some(format!("{s} ({day})"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScannedGame;
    use std::time::{Duration, Instant};

    fn game(st: &mut AppState) -> GameId {
        let g = ScannedGame::new(Source::Desktop, "madeup.desktop", "Made-up Quest");
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[g], &[Source::Desktop]).unwrap();
        st.reload_library();
        st.library.games.iter().find(|g| g.name == "Made-up Quest").unwrap().id
    }

    fn settle(st: &mut AppState) {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            st.poll_saves();
            if !st.saves.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the save-backups thread didn't finish");
    }

    #[test]
    fn nothing_happens_until_switched_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.poll_saves();
        st.saves_after_play(id);
        st.back_up_saves(&[id]);
        assert!(st.saves.worker.is_none(), "no thread, no list check, no backup");
        assert!(!st.config.save_backups.enabled);
    }

    /// "Back up all" (or a category) while one runs: said, not queued again.
    #[test]
    fn a_second_back_up_of_many_waits_for_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        st.saves.progress = Some((3, 50, "Made-up Quest".into()));
        st.back_up_saves(&[id, id]);
        assert!(st.saves.worker.is_none(), "nothing queued");
        assert_eq!(st.saves.progress, Some((3, 50, "Made-up Quest".into())));
    }

    #[test]
    fn backs_up_on_request_and_restores() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let saves = st.paths.home.join(".local/share/madeup");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"first").unwrap();
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(dir.path().join("backups"));
        st.add_own_save_folder(id, saves.clone());
        st.back_up_saves(&[id]);
        settle(&mut st);
        st.look_at_saves(id);
        settle(&mut st);
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.backups.len(), 1);
        assert_eq!(view.folders.len(), 1);
        std::fs::write(saves.join("slot.sav"), b"second").unwrap();
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(saves.join("slot.sav")).unwrap(), b"first");
        // The saves it replaced are kept.
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert!(view.backups.iter().any(|b| b.kind == Kind::BeforeRestore));
    }
}
