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

/// The question before a launch: OptiScaler's files changed since they were put in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAsk {
    pub id: GameId,
    pub why: String,
}

/// The player's answer to [`LaunchAsk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Reinstall,
    PlayWithout,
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
                let ok = r.as_ref().is_ok_and(Reverted::clean);
                o.outcome = Some((
                    id,
                    match r {
                        Ok(r) if r.clean() => Ok(format!("OptiScaler is off. {}", r.summary())),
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

    /// OptiScaler is in this game's folder.
    pub fn opti_on(&self, id: GameId) -> bool {
        os::launch_info(id).is_some()
    }

    /// Look at a game's folder (the dialog shows what was found).
    pub fn opti_survey(&mut self, id: GameId) {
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
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Downloading));
        self.opti_send(Job::Prepare { id, survey, choices });
    }

    /// Put the prepared OptiScaler in place (the player agreed to the list).
    pub fn opti_install(&mut self, id: GameId) {
        let Some((pid, Ok(p))) = self.optiscaler.prepared.clone() else { return };
        if pid != id {
            return;
        }
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Installing));
        self.opti_send(Job::Install { id, prepared: p });
    }

    pub fn opti_turn_off(&mut self, id: GameId) {
        self.optiscaler.busy = Some((id, Busy::Removing));
        self.opti_send(Job::Off { id, then_play: false });
    }

    /// Put OptiScaler in again with the settings saved now (the dialog's "Apply the new
    /// settings").
    pub fn opti_reapply(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let (root, named) = game_place(g);
        self.optiscaler.cancel.store(false, Ordering::Relaxed);
        self.optiscaler.busy = Some((id, Busy::Installing));
        self.optiscaler.outcome = None;
        self.opti_send(Job::Reinstall { id, root, named, then_play: false });
    }

    /// Stop a download or install (an install undoes what it did).
    pub fn opti_cancel(&mut self) {
        self.optiscaler.cancel.store(true, Ordering::Relaxed);
    }

    /// Before a game starts: true when it may. With OptiScaler on and its files changed (or a
    /// change cut off), the launch waits for the player's answer ([`LaunchAsk`]).
    pub(crate) fn opti_launch_gate(&mut self, id: GameId) -> bool {
        if self.optiscaler.busy.is_some_and(|(b, _)| b == id) {
            self.notify("OptiScaler is still being changed for this game. Try again in a moment.");
            return false;
        }
        match os::launch_check(&self.paths.data_dir, id) {
            None => true,
            Some(why) => {
                self.optiscaler.ask = Some(LaunchAsk { id, why });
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
            Answer::PlayWithout => {
                self.optiscaler.busy = Some((id, Busy::Removing));
                self.opti_send(Job::Off { id, then_play: true });
            }
            Answer::Reinstall => {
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
            send(Done::Survey(id, os::survey(root.as_deref(), named.as_deref(), chosen.as_deref())))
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
            let r = reinstall(data, cache, id, root, named, progress, cancel, send);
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
    progress: &(AtomicU64, AtomicU64),
    cancel: &AtomicBool,
    send: &dyn Fn(Done),
) -> Result<(), String> {
    send(Done::Busy(id, Busy::Removing));
    let r = os::turn_off(data, id)?;
    if !r.clean() && !r.folder_gone {
        return Err(r.summary());
    }
    let settings = os::load_settings(data, id);
    let survey = os::survey(root.as_deref(), named.as_deref(), settings.exe.as_deref());
    send(Done::Busy(id, Busy::Downloading));
    let p = payload(cache, progress, cancel)?;
    let prepared = os::prepare(&p, &survey, &settings.choices, Some(&os::saved_ini(data, id)), &work_dir(cache, id))?;
    send(Done::Busy(id, Busy::Installing));
    os::install(data, id, &prepared, fetch::PINNED.version, cancel)
}
