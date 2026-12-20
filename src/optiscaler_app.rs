//! OptiScaler per game (`optiscaler`): the `AppState` side. Looking at a game, downloading and
//! unpacking the pinned release, turning it on and off, and the question before a launch whose
//! OptiScaler files changed. Every job runs on one thread of its own (`optiscaler`), one at a
//! time; the dialogs read what it last answered.

use crate::app::AppState;
use crate::game_files::Reverted;
use crate::model::{Game, GameId, LaunchSpec};
use crate::optiscaler::{self as os, Choices, Prepared, Settings, Survey, extract, fetch};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// What the OptiScaler thread is doing for a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Looking,
    Downloading,
    Installing,
    Removing,
}

impl Busy {
    pub fn label(self) -> &'static str {
        match self {
            Busy::Looking => "Looking at the game's folder…",
            Busy::Downloading => "Getting OptiScaler…",
            Busy::Installing => "Putting OptiScaler in the game's folder…",
            Busy::Removing => "Putting the game's folder back…",
        }
    }
}

/// The question before a launch: OptiScaler's files changed since they were put in place (or
/// its folder or record can't be found).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAsk {
    pub id: GameId,
    pub why: String,
    pub kind: os::Trouble,
}

/// The player's answer to [`LaunchAsk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Reinstall,
    PlayWithout,
    /// Start it as it is (its folder or record can't be found, so nothing can be changed).
    PlayAnyway,
    Cancel,
}

#[derive(Default)]
pub struct OptiState {
    worker: Option<(Sender<Job>, Receiver<Done>)>,
    /// The job running now.
    pub busy: Option<(GameId, Busy)>,
    /// Download progress (bytes, of).
    pub progress: Arc<(AtomicU64, AtomicU64)>,
    cancel: Arc<AtomicBool>,
    /// The last look at a game.
    pub survey: Option<(GameId, Survey)>,
    /// The last prepared install (the list the player agrees to), or why there is none.
    pub prepared: Option<(GameId, Result<Prepared, String>)>,
    /// The last on / off's outcome in plain words (Ok: done; Err: why not).
    pub outcome: Option<(GameId, Result<String, String>)>,
    pub ask: Option<LaunchAsk>,
    /// The player chose "Play anyway": the next launch of this game isn't asked about again.
    pass: Option<GameId>,
    started: bool,
}

enum Job {
    Start,
    Survey { id: GameId, root: Option<PathBuf>, named: Option<PathBuf>, chosen: Option<PathBuf> },
    Prepare { id: GameId, survey: Survey, choices: Choices },
    Install { id: GameId, prepared: Prepared },
    Off { id: GameId, then_play: bool },
    Reinstall { id: GameId, root: Option<PathBuf>, named: Option<PathBuf>, then_play: bool },
}

enum Done {
    Started(Vec<(GameId, Reverted)>),
    Busy(GameId, Busy),
    Survey(GameId, Survey),
    Prepared(GameId, Result<Prepared, String>),
    Installed(GameId, Result<(), String>),
    Off(GameId, Result<Reverted, String>, bool),
    Reinstalled(GameId, Result<(), String>, bool),
}

/// Where a game's install looks and which program its launch names.
fn game_place(g: &Game) -> (Option<PathBuf>, Option<PathBuf>) {
    let named = match &g.launch {
        Some(LaunchSpec::Command { program, args, .. }) => os::detect::named_exe(program, args),
        _ => None,
    };
    (g.install_dir.clone(), named)
}

/// Games OptiScaler can be offered for at all: installed, with a folder Lodestar knows.
pub fn can_offer(g: &Game) -> bool {
    g.installed && g.install_dir.is_some() && g.emu.is_none() && !g.is_cloud()
}

impl AppState {
    fn opti_send(&mut self, job: Job) {
        if self.optiscaler.worker.is_none() {
            let (tx, jobs) = unbounded::<Job>();
            let (out, rx) = unbounded::<Done>();
            let ui = self.ctx().clone();
            let data = self.paths.data_dir.clone();
            let cache = self.paths.cache_dir.clone();
            let progress = self.optiscaler.progress.clone();
            let cancel = self.optiscaler.cancel.clone();
            let spawned = std::thread::Builder::new().name("optiscaler".into()).spawn(move || {
                let send = |d: Done| {
                    let _ = out.send(d);
                    ui.request_repaint();
                };
                while let Ok(job) = jobs.recv() {
                    run(job, &data, &cache, &progress, &cancel, &send);
                }
            });
            if let Err(e) = spawned {
                log::warn!("couldn't start the OptiScaler thread: {e}");
                return;
            }
            self.optiscaler.worker = Some((tx, rx));
        }
        if let Some((tx, _)) = &self.optiscaler.worker {
            let _ = tx.send(job);
        }
    }

    /// Each frame: what the thread finished.
    pub(crate) fn poll_optiscaler(&mut self) {
        if !self.optiscaler.started {
            self.optiscaler.started = true;
            // Only when OptiScaler was ever used: nothing to settle otherwise.
            if self.paths.data_dir.join("game-files").join(os::MOD_ID).is_dir() {
                self.opti_send(Job::Start);
            }
        }
        let Some((_, rx)) = &self.optiscaler.worker else { return };
        let done: Vec<Done> = rx.try_iter().collect();
        for d in done {
            self.opti_done(d);
        }
    }

    fn opti_done(&mut self, d: Done) {
        // A job that changed the game's folder: what the dialog shows of the folder is stale.
        let changed = match &d {
            Done::Off(id, ..) | Done::Installed(id, _) | Done::Reinstalled(id, ..) => Some(*id),
            _ => None,
        };
        let o = &mut self.optiscaler;
        match d {
            Done::Started(settled) => {
                for (id, r) in settled {
                    let name = crate::ui::game_name(self, id);
                    self.notify_long(format!(
                        "Lodestar finished putting {name}'s folder back after OptiScaler was cut off. {}",
                        r.summary()
                    ));
                }
            }
            Done::Busy(id, b) => o.busy = Some((id, b)),
            Done::Survey(id, s) => {
                o.busy = None;
                o.survey = Some((id, s));
            }
            Done::Prepared(id, p) => {
                o.busy = None;
                o.prepared = Some((id, p));
            }
            Done::Installed(id, r) => {
                o.busy = None;
                o.prepared = None;
                o.outcome = Some((id, r.map(|()| "OptiScaler is on for this game.".to_string())));
            }
            Done::Off(id, r, then_play) => {
                o.busy = None;
                // Files a game update changed are left alone on purpose: that is done too.
                let ok = r.as_ref().is_ok_and(Reverted::settled);
                o.outcome = Some((
                    id,
                    match r {
                        Ok(r) if r.settled() => Ok(format!("OptiScaler is off. {}", r.summary())),
                        Ok(r) => Err(r.summary()),
                        Err(e) => Err(format!("Lodestar couldn't read its record of the changes: {e}")),
                    },
                ));
                if then_play && ok {
                    self.launch(id);
                } else if then_play {
                    let why = self.optiscaler.outcome.as_ref().and_then(|(_, r)| r.clone().err()).unwrap_or_default();
                    self.notify_long(why);
                }
            }
            Done::Reinstalled(id, r, then_play) => {
                o.busy = None;
                let ok = r.is_ok();
                let done =
                    if then_play { "OptiScaler is back in place." } else { "OptiScaler is on with the new settings." };
                o.outcome = Some((id, r.map(|()| done.to_string())));
                if then_play && ok {
                    self.launch(id);
                } else if let Some((_, Err(why))) = &self.optiscaler.outcome {
                    let why = format!("OptiScaler couldn't be put back: {why}");
                    self.notify_long(why);
                }
            }
        }
        if let Some(id) = changed {
            self.opti_resurvey(id);
        }
    }

    /// The game's folder changed (OptiScaler went in or out): the dialog's look at it is taken
    /// again, keeping the message about the change.
    fn opti_resurvey(&mut self, id: GameId) {
        if !self.optiscaler.survey.as_ref().is_some_and(|(s, _)| *s == id) || self.optiscaler.busy.is_some() {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let (root, named) = game_place(g);
        let chosen = self.opti_settings(id).exe;
        self.optiscaler.survey = None;
        self.optiscaler.busy = Some((id, Busy::Looking));
        self.opti_send(Job::Survey { id, root, named, chosen });
    }

    pub fn opti_settings(&self, id: GameId) -> Settings {
        os::load_settings(&self.paths.data_dir, id)
    }

    /// Keep the player's choices (and chosen program) for a game.
    pub fn opti_save_settings(&mut self, id: GameId, s: &Settings) {
        if let Err(e) = os::save_settings(&self.paths.data_dir, id, s) {
            self.notify_error(format!("Couldn't save the OptiScaler settings: {e}"));
        }
    }

    /// Lodestar has a record of OptiScaler for this game (in place, or something to settle).
    pub fn opti_on(&self, id: GameId) -> bool {
        os::has_record(&self.paths.data_dir, id)
    }

    /// One OptiScaler job at a time, and nothing that changes a game's files while it runs.
    /// False (and the player told why) when this one can't start now.
    fn opti_may_start(&mut self, id: GameId, writes: bool) -> bool {
        let why = if let Some((other, _)) = self.optiscaler.busy {
            if other == id {
                "OptiScaler is still being changed for this game. Try again in a moment.".to_string()
            } else {
                format!("OptiScaler is busy with {}. Try again when that is done.", crate::ui::game_name(self, other))
            }
        } else if writes && self.launcher.active_games().contains(&id) {
            format!(
                "Close {} first: Lodestar doesn't change a game's files while it runs.",
                crate::ui::game_name(self, id)
            )
        } else {
            return true;
        };
        self.optiscaler.outcome = Some((id, Err(why.clone())));
        self.notify(why);
        false
    }

    /// Look at a game's folder (the dialog shows what was found).
    pub fn opti_survey(&mut self, id: GameId) {
        if self.optiscaler.busy.is_some_and(|(b, _)| b == id) {
            return; // its dialog shows the job
        }
        if !self.opti_may_start(id, false) {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let (root, named) = game_place(g);
        let chosen = self.opti_settings(id).exe;
        self.optiscaler.busy = Some((id, Busy::Looking));
        self.optiscaler.prepared = None;
        self.optiscaler.outcome = None;
        self.opti_send(Job::Survey { id, root, named, chosen });
    }

    /// Download (when needed) and unpack OptiScaler and lay out the install, with nothing
    /// written to the game's folder: the dialog then lists the changes for the player to agree.
    pub fn opti_prepare(&mut self, id: GameId, survey: Survey, choices: Choices) {
        if !self.opti_may_start(id, false) {
            return;
        }
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Downloading));
        self.opti_send(Job::Prepare { id, survey, choices });
    }

    /// Put the prepared OptiScaler in place (the player agreed to the list).
    pub fn opti_install(&mut self, id: GameId) {
        let Some((pid, Ok(p))) = self.optiscaler.prepared.clone() else { return };
        if pid != id || !self.opti_may_start(id, true) {
            return;
        }
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Installing));
        self.opti_send(Job::Install { id, prepared: p });
    }

    pub fn opti_turn_off(&mut self, id: GameId) {
        if !self.opti_may_start(id, true) {
            return;
        }
        self.optiscaler.busy = Some((id, Busy::Removing));
        self.opti_send(Job::Off { id, then_play: false });
    }

    /// Put OptiScaler in again with the settings saved now (the dialog's "Apply the new
    /// settings").
    pub fn opti_reapply(&mut self, id: GameId) {
        if !self.opti_may_start(id, true) {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let (root, named) = game_place(g);
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Installing));
        self.optiscaler.outcome = None;
        self.opti_send(Job::Reinstall { id, root, named, then_play: false });
    }

    /// The game is uninstalled for good: set Lodestar's record aside (its copies of the game's
    /// original files are kept).
    pub fn opti_forget(&mut self, id: GameId) {
        if !self.opti_may_start(id, false) {
            return;
        }
        let r = match os::forget(&self.paths.data_dir, id) {
            Ok(Some(dir)) => Ok(format!(
                "Lodestar set its record aside. Its copies of the game's original files are kept in {}.",
                dir.display()
            )),
            Ok(None) => Ok("Lodestar set its record aside.".to_string()),
            Err(e) => Err(format!("Lodestar couldn't set its record aside: {e}")),
        };
        self.optiscaler.outcome = Some((id, r));
        self.opti_resurvey(id);
    }

    /// Stop a download or install (an install undoes what it did).
    pub fn opti_cancel(&mut self) {
        self.optiscaler.cancel.store(true, Ordering::Relaxed);
    }

    /// Before a game starts: true when it may. With OptiScaler on and its files changed (or a
    /// change cut off), the launch waits for the player's answer ([`LaunchAsk`]).
    pub(crate) fn opti_launch_gate(&mut self, id: GameId) -> bool {
        if self.optiscaler.pass == Some(id) {
            self.optiscaler.pass = None;
            return true;
        }
        if self.optiscaler.busy.is_some_and(|(b, _)| b == id) {
            self.notify("OptiScaler is still being changed for this game. Try again in a moment.");
            return false;
        }
        let dir = self.library.get(id).and_then(|g| g.install_dir.clone());
        match os::before_launch(&self.paths.data_dir, id, dir.as_deref()) {
            None => true,
            Some(p) => {
                self.optiscaler.ask = Some(LaunchAsk { id, why: p.why, kind: p.kind });
                false
            }
        }
    }

    /// The player's answer to the launch question.
    pub fn opti_answer(&mut self, a: Answer) {
        let Some(ask) = self.optiscaler.ask.take() else { return };
        let id = ask.id;
        match a {
            Answer::Cancel => {}
            Answer::PlayAnyway => {
                self.optiscaler.pass = Some(id);
                self.launch(id);
            }
            Answer::PlayWithout => {
                if !self.opti_may_start(id, true) {
                    return;
                }
                self.optiscaler.busy = Some((id, Busy::Removing));
                self.opti_send(Job::Off { id, then_play: true });
            }
            Answer::Reinstall => {
                if !self.opti_may_start(id, true) {
                    return;
                }
                let Some(g) = self.library.get(id) else { return };
                let (root, named) = game_place(g);
                self.optiscaler.cancel.store(false, Ordering::Relaxed);
                self.optiscaler.busy = Some((id, Busy::Installing));
                self.opti_send(Job::Reinstall { id, root, named, then_play: true });
            }
        }
    }
}

// ---- the thread ------------------------------------------------------------------------------

fn run(
    job: Job,
    data: &Path,
    cache: &Path,
    progress: &(AtomicU64, AtomicU64),
    cancel: &AtomicBool,
    send: &dyn Fn(Done),
) {
    match job {
        Job::Start => send(Done::Started(os::start(data))),
        Job::Survey { id, root, named, chosen } => {
            let in_use = os::targets_in_use(data, id);
            send(Done::Survey(id, os::survey(root.as_deref(), named.as_deref(), chosen.as_deref(), &in_use)))
        }
        Job::Prepare { id, survey, choices } => {
            let r = payload(cache, progress, cancel).and_then(|p| {
                send(Done::Busy(id, Busy::Looking));
                os::prepare(&p, &survey, &choices, Some(&os::saved_ini(data, id)), &work_dir(cache, id))
            });
            send(Done::Prepared(id, r));
        }
        Job::Install { id, prepared } => {
            send(Done::Installed(id, os::install(data, id, &prepared, fetch::PINNED.version, cancel)))
        }
        Job::Off { id, then_play } => send(Done::Off(id, os::turn_off(data, id), then_play)),
        Job::Reinstall { id, root, named, then_play } => {
            let r = reinstall(data, cache, id, root, named, cancel, &|| payload(cache, progress, cancel), send);
            send(Done::Reinstalled(id, r, then_play));
        }
    }
}

/// The unpacked pinned release, downloaded first when the cache doesn't have it.
fn payload(cache: &Path, progress: &(AtomicU64, AtomicU64), cancel: &AtomicBool) -> Result<extract::Payload, String> {
    let pin = fetch::PINNED;
    let archive = match fetch::cached(cache, &pin) {
        Some(p) => p,
        None => {
            if crate::art::net::local_only() {
                return Err("Lodestar is offline in this run, so OptiScaler can't be downloaded.".into());
            }
            let net = crate::art::net::UreqNet::new();
            fetch::ensure_archive(&net, cache, &pin, cancel, &mut |n, total| {
                progress.0.store(n, Ordering::Relaxed);
                progress.1.store(total, Ordering::Relaxed);
            })?
        }
    };
    extract::stage(&archive, pin.sha256, &fetch::cache_dir(cache).join(format!("staged-{}", pin.version)))
}

fn work_dir(cache: &Path, id: GameId) -> PathBuf {
    fetch::cache_dir(cache).join("games").join(id.to_string())
}

/// Off, then on again with the same choices (a game update undid part of it).
#[allow(clippy::too_many_arguments)]
fn reinstall(
    data: &Path,
    cache: &Path,
    id: GameId,
    root: Option<PathBuf>,
    named: Option<PathBuf>,
    cancel: &AtomicBool,
    payload: &dyn Fn() -> Result<extract::Payload, String>,
    send: &dyn Fn(Done),
) -> Result<(), String> {
    send(Done::Busy(id, Busy::Removing));
    let r = os::turn_off(data, id)?;
    // Files a game update changed stay (their originals kept); anything else unsettled, or a
    // folder that isn't there, stops here: never a second OptiScaler beside the first.
    if !r.settled() {
        return Err(r.summary());
    }
    let settings = os::load_settings(data, id);
    let survey = os::survey(root.as_deref(), named.as_deref(), settings.exe.as_deref(), &os::targets_in_use(data, id));
    send(Done::Busy(id, Busy::Downloading));
    let p = payload()?;
    let prepared = os::prepare(&p, &survey, &settings.choices, Some(&os::saved_ini(data, id)), &work_dir(cache, id))?;
    send(Done::Busy(id, Busy::Installing));
    os::install(data, id, &prepared, fetch::PINNED.version, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(st: &AppState, id: GameId, words: &str) {
        assert!(st.optiscaler.busy.is_none_or(|(b, _)| b != id), "no job started for {id}");
        let why = st.optiscaler.outcome.as_ref().filter(|(g, _)| *g == id).and_then(|(_, r)| r.clone().err());
        assert!(why.as_deref().is_some_and(|w| w.contains(words)), "{why:?}");
    }

    #[test]
    fn nothing_changes_a_running_games_files() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        st.launcher.pretend_running(5);
        // Another game started after it ("Allow several"): 5 still runs.
        st.launcher.pretend_running(6);
        st.optiscaler.prepared = Some((5, Err("not needed".into())));
        st.opti_turn_off(5);
        refused(&st, 5, "Close");
        st.optiscaler.outcome = None;
        st.opti_reapply(5);
        refused(&st, 5, "Close");
        for a in [Answer::PlayWithout, Answer::Reinstall] {
            st.optiscaler.outcome = None;
            st.optiscaler.ask = Some(LaunchAsk { id: 5, why: String::new(), kind: os::Trouble::Changed });
            st.opti_answer(a);
            refused(&st, 5, "Close");
        }
        assert!(st.optiscaler.worker.is_none(), "no job was sent");
    }

    #[test]
    fn one_job_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        st.optiscaler.busy = Some((1, Busy::Installing));
        st.opti_turn_off(2);
        refused(&st, 2, "busy with");
        st.opti_forget(2);
        refused(&st, 2, "busy with");
        assert_eq!(st.optiscaler.busy, Some((1, Busy::Installing)));
        assert!(st.optiscaler.worker.is_none());
    }

    #[test]
    fn reinstall_stops_when_the_old_one_isnt_out() {
        // The game moved: Off can't take OptiScaler out of the old place, so a second one is
        // never put in.
        let tmp = tempfile::tempdir().unwrap();
        let (root, _, data) = os::tests::turned_on(tmp.path(), 31);
        let away = tmp.path().join("moved");
        std::fs::rename(&root, &away).unwrap();
        let asked = std::cell::Cell::new(false);
        let r = reinstall(
            &data,
            &tmp.path().join("cache"),
            31,
            Some(away.clone()),
            None,
            &AtomicBool::new(false),
            &|| {
                asked.set(true);
                Err("no download in tests".into())
            },
            &|_| {},
        );
        assert!(r.as_ref().is_err_and(|e| e.contains("nothing was changed")), "{r:?}");
        assert!(!asked.get(), "no new copy was fetched");
        assert!(os::store(&data, 31).journal_path().exists(), "the record stays");
    }

    fn sh_game(st: &mut AppState, name: &str, marker: &std::path::Path) -> GameId {
        let mut g = crate::model::ScannedGame::new(crate::model::Source::Desktop, format!("{name}.desktop"), name);
        g.launch = Some(crate::model::LaunchSpec::Command {
            program: "sh".into(),
            args: vec!["-c".into(), format!("touch '{}'", marker.display())],
            cwd: None,
            env: vec![],
        });
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[g], &[crate::model::Source::Desktop]).unwrap();
        st.reload_library();
        st.library.games.iter().find(|g| g.name == name).unwrap().id
    }

    #[test]
    fn play_without_it_starts_the_game_after_files_an_update_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        let marker = tmp.path().join("launched");
        let id = sh_game(&mut st, "Updated", &marker);
        // Off left one file a game update replaced (its original kept): settled, not clean.
        let r = Reverted { left: vec![("libxess.dll".into(), crate::game_files::Left::Changed)], ..Default::default() };
        assert!(r.settled() && !r.clean());
        st.opti_done(Done::Off(id, Ok(r), true));
        let t = std::time::Instant::now();
        while !marker.exists() && t.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(marker.exists(), "the game started");
        // A folder that isn't there: no launch.
        let marker2 = tmp.path().join("launched2");
        let id2 = sh_game(&mut st, "Gone", &marker2);
        st.opti_done(Done::Off(id2, Ok(Reverted { folder_gone: true, ..Default::default() }), true));
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!marker2.exists());
    }

    #[test]
    fn a_hand_added_game_with_optiscaler_on_isnt_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        let id = st
            .db
            .add_manual(
                "By hand",
                LaunchSpec::Command { program: "true".into(), args: vec![], cwd: None, env: vec![] },
                Default::default(),
            )
            .unwrap();
        st.reload_library();
        let journal = os::store(&st.paths.data_dir, id).journal_path();
        std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
        std::fs::write(&journal, "{}").unwrap();
        st.remove_game(id);
        assert!(st.library.get(id).is_some(), "kept while OptiScaler's record is there");
        std::fs::remove_file(&journal).unwrap();
        st.remove_game(id);
        assert!(st.library.get(id).is_none());
    }

    #[test]
    fn after_off_the_dialog_looks_at_the_folder_again() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        let id = sh_game(&mut st, "Upscaled", &tmp.path().join("unused"));
        // Looked at while OptiScaler was in the folder.
        let mut s = os::survey(None, None, None, &[]);
        s.blockers.push("OptiScaler is already in this game's folder".into());
        st.optiscaler.survey = Some((id, s));
        st.opti_done(Done::Off(id, Ok(Reverted::default()), false));
        assert!(st.optiscaler.survey.is_none(), "the old look is gone");
        assert_eq!(st.optiscaler.busy, Some((id, Busy::Looking)), "and a new one asked for");
        assert!(st.optiscaler.outcome.as_ref().is_some_and(|(_, r)| r.as_ref().is_ok_and(|m| m.contains("is off"))));
    }

    #[test]
    fn play_anyway_lets_exactly_one_launch_through() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        st.optiscaler.pass = Some(3);
        assert!(st.opti_launch_gate(3));
        assert_eq!(st.optiscaler.pass, None);
    }
}
