//! The `Launcher`: starting resolved commands with their scripts and tracking mode, following
//! sessions through `track`, launcher hygiene, and the events the UI polls.

use super::*;
use pause::PauseError;
use std::time::Instant;

/// How long a pause / resume waits for the launch monitor's answer.
const PAUSE_ANSWER: Duration = Duration::from_secs(2);

/// What else a launch needs besides the resolved command: how to track it and the scripts that
/// run around the session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchPlan {
    pub tracking: TrackingMode,
    /// For `TrackingMode::Folder`.
    pub install_dir: Option<PathBuf>,
    /// Started through a store client that stays open (Battle.net, EA, Ubisoft …): follow only the
    /// game's own folder, not the client.
    pub via_client: bool,
    pub scripts: SessionScripts,
}

impl LaunchPlan {
    /// The plan for starting `game`: with `action` (the Play action or another one) its tracking
    /// mode, scripts (global from Settings + the game's) for a play session only.
    pub fn for_game(game: &Game, action: Option<&GameAction>, global_scripts: &GameScripts, play: bool) -> LaunchPlan {
        let mut tracking = action.map(|a| a.tracking).unwrap_or_default();
        let mut install_dir = game.install_dir.clone();
        // An emulated game whose emulator profile says how to follow it (its own program, a
        // fork that hands off …): the profile's tracking, unless the action sets its own.
        if tracking == TrackingMode::Default
            && game.emu.is_some()
            && let Some(reg) = crate::emulation::registry::current()
            && let Some((t, folder)) = crate::emulation::registry::profile_tracking(&reg, game, action)
        {
            tracking = t;
            if t == TrackingMode::Folder && folder.is_some() {
                install_dir = folder;
            }
        }
        LaunchPlan {
            tracking,
            install_dir,
            // Only for the source's own launch: a user action may run something else entirely.
            via_client: action.is_none_or(|a| a.play && a.path.trim().is_empty()) && launched_via_client(game.source),
            scripts: if play { SessionScripts::for_game(game, global_scripts) } else { SessionScripts::default() },
        }
    }
}

/// How the monitor follows a launch, from how it was resolved and the action's tracking mode.
pub(super) fn track_mode(kind: ResolvedKind, tracking: TrackingMode, folder: Option<&Path>) -> track::Mode {
    let default = match kind {
        ResolvedKind::Process => track::Mode::Session,
        ResolvedKind::Steam { appid } | ResolvedKind::SteamShortcut { appid } => track::Mode::Steam { appid },
        // A link handed to a store client (Heroic's heroic://launch, itch …): the client starts
        // the game later from its install folder, so follow that folder when it is known
        // (found testing a real GOG game through Heroic: it appeared ~40 s after the link).
        ResolvedKind::OpenUrl if folder.is_some_and(is_game_folder) => track::Mode::Folder,
        ResolvedKind::OpenUrl => track::Mode::Untracked,
    };
    match tracking {
        TrackingMode::Default => default,
        TrackingMode::None => track::Mode::Untracked,
        TrackingMode::Process if kind == ResolvedKind::Process => track::Mode::Process,
        // `steam -applaunch` / xdg-open exit at once: the started process says nothing there.
        TrackingMode::Process => default,
        TrackingMode::Folder => match folder {
            Some(d) if is_game_folder(d) => track::Mode::Folder,
            _ => {
                log::warn!("folder tracking without an install folder; tracking as usual");
                default
            }
        },
    }
}

/// What a launch goes through, for "Starting X via Y…".
pub(super) fn via_of(r: &Resolved, plan: &LaunchPlan) -> Via {
    if is_heroic_link(r) {
        Via::Heroic
    } else if is_epic_launcher_link(r) {
        Via::EpicLauncher
    } else if plan.via_client {
        Via::StoreClient
    } else if matches!(r.kind, ResolvedKind::Steam { .. } | ResolvedKind::SteamShortcut { .. }) {
        Via::Steam
    } else {
        Via::Direct
    }
}

/// How the monitor follows the launch of `r` under `plan` (`track_mode` plus the store-client
/// and store-link cases).
pub(super) fn launch_mode(r: &Resolved, plan: &LaunchPlan) -> track::Mode {
    let mut mode = track_mode(r.kind, plan.tracking, plan.install_dir.as_deref());
    if plan.via_client
        && plan.tracking == TrackingMode::Default
        && plan.install_dir.as_deref().is_some_and(is_game_folder)
        && matches!(mode, track::Mode::Session | track::Mode::Folder)
    {
        mode = track::Mode::GameFolder;
    }
    // A store link's handler is the store client (Heroic, Epic's launcher, itch, Lutris …): it
    // stays open after the game and, started by the link, carries the launch tag. Follow only
    // the game's folder, or the session would last until the client is closed.
    if r.kind == ResolvedKind::OpenUrl && mode == track::Mode::Folder {
        mode = track::Mode::GameFolder;
    }
    mode
}

impl Launcher {
    pub fn new(ctx: &egui::Context) -> Launcher {
        let log_dir = crate::config::Paths::detect().cache_dir.join("logs");
        Launcher::with_log_dir(ctx, log_dir)
    }

    pub fn with_log_dir(ctx: &egui::Context, log_dir: PathBuf) -> Launcher {
        scope::connect_early();
        let (ev_tx, ev_rx) = unbounded();
        let (notice_tx, notices) = unbounded();
        Launcher {
            ctx: ctx.clone(),
            log_dir,
            monitor: None,
            ev_tx,
            ev_rx,
            pending: vec![],
            active: vec![],
            started: vec![],
            logs: HashMap::new(),
            kinds: HashMap::new(),
            poll_every: Duration::from_millis(1500),
            steam_timeout: Duration::from_secs(180),
            scripts: ScriptRunner::new(ctx, notice_tx),
            notices,
            session_scripts: HashMap::new(),
            script_started: Default::default(),
            prelaunch: HashMap::new(),
            hygiene_cfg: Default::default(),
            hygiene: None,
            hygiene_ids: Default::default(),
            leaving_until: None,
            via: HashMap::new(),
            modes: HashMap::new(),
            foreign: Default::default(),
            adopted_tags: HashMap::new(),
            ended_tags: Default::default(),
            adopted_at: HashMap::new(),
            stop_asked: Default::default(),
            pauses: HashMap::new(),
            running_scan: None,
            others_look: None,
            epic_notes: HashMap::new(),
            steam_steps: HashMap::new(),
            steam_shown: Default::default(),
            steam_open: Default::default(),
            steam_opened: Default::default(),
            heroic_windows: HashMap::new(),
            steam_eyes: Default::default(),
            heroic_closes: heroic::is_closing,
            heroic_runs: || hygiene::heroic_running(&track::read_procs(true)),
            unstarted_ends: Default::default(),
            epic_seen: Default::default(),
        }
    }

    /// Turn launcher hygiene on / off (Settings → General → Launchers). Off by default, so tests, tools and
    /// screenshot runs never minimise or close anything.
    pub fn set_hygiene(&mut self, cfg: hygiene::HygieneConfig) {
        if cfg == self.hygiene_cfg {
            return;
        }
        if let Some(tx) = &self.hygiene {
            let _ = tx.send(hygiene::Msg::Config(cfg.clone()));
        }
        self.hygiene_cfg = cfg;
    }

    /// Before quitting (`--play`): let the hygiene thread close what it still has to close (the
    /// clients of a game that just exited), waiting at most `timeout`.
    pub fn finish_hygiene(&mut self, timeout: Duration) {
        let Some(tx) = self.hygiene.take() else { return };
        let (done_tx, done_rx) = unbounded();
        if tx.send(hygiene::Msg::Finish(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(timeout);
        }
    }

    /// Lodestar quits: Steam's windows that were minimised for a game that hasn't started come
    /// back, and a Heroic started without its window for one opens it; also those of a launch
    /// cancelled just now that are still on their way (then no launch is registered any more).
    /// Waits a moment at most; with nothing to do the answer is immediate.
    pub fn leave_steams_windows(&mut self) {
        self.leave_steams_windows_within(Duration::from_secs(4));
    }

    /// Closing asks in more than one frame: `limit` is for all of them together.
    pub(super) fn leave_steams_windows_within(&mut self, limit: Duration) {
        let Some(tx) = &self.hygiene else { return };
        let (done_tx, done_rx) = unbounded();
        if tx.send(hygiene::Msg::Leave(done_tx)).is_err() {
            return;
        }
        let until = *self.leaving_until.get_or_insert_with(|| Instant::now() + limit);
        if Instant::now() < until && done_rx.recv_deadline(until).is_err() {
            log::warn!("closing without knowing that Steam's windows are back up");
        }
    }

    pub(super) fn hygiene_tx(&mut self) -> Sender<hygiene::Msg> {
        if let Some(tx) = &self.hygiene {
            return tx.clone();
        }
        let tx = hygiene::spawn(self.hygiene_cfg.clone());
        self.hygiene = Some(tx.clone());
        tx
    }

    /// Steam games: Steam's own windows are minimised once the game runs; a Steam Lodestar started
    /// may be closed after the game (launch/steam.rs). Returns what the hygiene thread was told.
    fn register_steam(
        &mut self,
        id: GameId,
        plan: &LaunchPlan,
        mode: track::Mode,
        tag: &str,
        starts_steam: bool,
    ) -> Option<hygiene::LaunchInfo> {
        self.hygiene_ids.remove(&id);
        let track::Mode::Steam { appid } = mode else { return None };
        if !self.hygiene_cfg.hide_steam {
            log::info!("Steam's windows are left alone for game {id}: minimising Steam is switched off");
        }
        if !self.hygiene_cfg.active() || (!self.hygiene_cfg.hide_steam && !self.hygiene_cfg.closes_steam()) {
            return None;
        }
        let opened = self.steam_opened.entry(id).insert_entry(Default::default());
        let info = hygiene::LaunchInfo {
            id,
            tag: tag.to_string(),
            folder: plan.install_dir.clone(),
            prefix: None,
            client: hygiene::Client::Steam,
            heroic_was_running: false,
            steam: Some(hygiene::SteamLaunch {
                appid,
                logs: track::steam_log_tail(starts_steam),
                opened: opened.get().clone(),
            }),
        };
        let _ = self.hygiene_tx().send(hygiene::Msg::Launch(info.clone()));
        self.hygiene_ids.insert(id);
        Some(info)
    }

    /// Hand a launch to the hygiene thread when it goes through a store client and is followed
    /// by the game's own folder (so `Started` means the game itself runs). Through Heroic with
    /// "Hide store launchers while playing" on: what starts Heroic without its window.
    pub(super) fn register_hygiene(
        &mut self,
        id: GameId,
        r: &Resolved,
        plan: &LaunchPlan,
        mode: track::Mode,
        tag: &str,
        heroic_closes: bool,
    ) -> Option<heroic::Handover> {
        self.heroic_windows.remove(&id);
        if !self.hygiene_cfg.active() {
            return None;
        }
        if mode != track::Mode::GameFolder {
            return None;
        }
        let client = if is_heroic_link(r) {
            hygiene::Client::Heroic
        } else if plan.via_client {
            hygiene::Client::Wine
        } else {
            return None;
        };
        // Whether Heroic already runs decides whether it is closed after the game: look before
        // the link is opened (one /proc scan, only for Heroic links).
        let heroic_was_running = client == hygiene::Client::Heroic && !heroic_closes && (self.heroic_runs)();
        let info = hygiene::LaunchInfo {
            id,
            tag: tag.to_string(),
            folder: plan.install_dir.clone(),
            prefix: launch_prefix(r),
            client,
            heroic_was_running,
            steam: None,
        };
        let tx = self.hygiene_tx();
        let _ = tx.send(hygiene::Msg::Launch(info));
        self.hygiene_ids.insert(id);
        if client != hygiene::Client::Heroic || !self.hygiene_cfg.hide {
            return None;
        }
        let window = heroic::Shared::default();
        self.heroic_windows.insert(id, window.clone());
        // Scripts before the game can take a while (or start Heroic): then it looks again.
        let now = plan.scripts.before_start.is_empty() && !heroic_closes;
        let running = now.then_some(heroic_was_running);
        Some(heroic::Handover { tx, window, running, runs: self.heroic_runs })
    }

    /// Resolve and start `game` (its Play action when set). Returns once the process is spawned
    /// (never waits for it). No scripts; see `launch_planned`.
    pub fn launch(&mut self, game: &Game) -> anyhow::Result<()> {
        let r = resolve(game)?;
        let plan = LaunchPlan {
            tracking: game.play_action().map(|a| a.tracking).unwrap_or_default(),
            install_dir: game.install_dir.clone(),
            via_client: game.play_action().is_none() && launched_via_client(game.source),
            scripts: Default::default(),
        };
        self.launch_planned(game.id, game.display_name(), &r, &plan)
    }

    /// Start an already resolved command (also used by tests with harmless commands).
    #[cfg(test)]
    pub fn launch_resolved(&mut self, id: GameId, name: &str, r: &Resolved) -> anyhow::Result<()> {
        self.launch_planned(id, name, r, &LaunchPlan::default())
    }

    /// Start a resolved command tracked per `plan.tracking`, with its scripts: before-start
    /// scripts run first on a background thread (each waited for up to 30 s; a failure is
    /// reported and the game still starts), after-start ones once the game runs, after-exit ones
    /// when it ended. Errors that are known at once (missing program / folder) are returned;
    /// a spawn that fails after the before-start scripts arrives as `Failed` + `Exited`.
    pub fn launch_planned(&mut self, id: GameId, name: &str, r: &Resolved, plan: &LaunchPlan) -> anyhow::Result<()> {
        // Epic's own launcher: started bare and hidden first when it doesn't run, so the link
        // never sits in its command line, and shown when it needs the player (launch/epic.rs).
        self.forget_epic_note(id);
        let note = self.log_dir.join(format!("{id}.epic-status"));
        // One left by an earlier run (Lodestar quit while it waited) isn't this launch's.
        let _ = std::fs::remove_file(&note);
        // Followed by the game's folder: the helper watches it too, and stops with this Lodestar.
        let followed =
            (launch_mode(r, plan) == track::Mode::GameFolder).then_some(plan.install_dir.as_deref()).flatten();
        let epic = epic::through_helper(r, followed, &note);
        if epic.is_some() {
            self.epic_notes.insert(id, note);
        }
        let r = epic.as_ref().unwrap_or(r);
        let direct = direct_url(r);
        let r = direct.as_ref().unwrap_or(r);
        // Through Steam: what it does now decides whether this launch starts it (one /proc scan).
        let steam = steam::is_through_client(r).then(|| (self.steam_eyes.look)());
        let steam_closes = matches!(steam, Some(steam::State::Closing(_)));
        let starts_steam = steam_closes || steam == Some(steam::State::Gone);
        if steam.is_some() {
            self.steam_open.insert(id, steam::open_main(r));
        }
        let program = check_runnable(r)?;
        let mode = launch_mode(r, plan);
        let folder =
            matches!(mode, track::Mode::Folder | track::Mode::GameFolder).then(|| plan.install_dir.clone()).flatten();
        let tracked = mode != track::Mode::Untracked;
        // The game runs from the moment it is spawned (the monitor announces the others once
        // it sees them).
        let announced = matches!(mode, track::Mode::Session | track::Mode::Process)
            || (mode == track::Mode::Folder && r.kind == ResolvedKind::Process);
        let log_path = self.log_dir.join(log_file_name(id, name));
        // Every process of this launch inherits the tag (see SpawnJob::spawn).
        let tag = track::new_tag(id);
        let mut job = SpawnJob {
            id,
            name: name.to_string(),
            r: r.clone(),
            program,
            log_dir: self.log_dir.clone(),
            log_path: log_path.clone(),
            mode,
            folder,
            announced,
            tag: tag.clone(),
            scope: scope::Scope::new(scope::Kind::Game(id), name),
            steam: None,
            heroic: None,
        };
        let tx = self.monitor_tx();
        self.via.insert(id, via_of(r, plan));
        self.modes.insert(id, mode);
        let steam_info = self.register_steam(id, plan, mode, &tag, starts_steam);
        // One Lodestar closes after the last game: this launch starts a new one.
        let heroic_closes = is_heroic_link(r) && (self.heroic_closes)();
        job.heroic = self.register_hygiene(id, r, plan, mode, &tag, heroic_closes);
        let scripts = &plan.scripts;
        // Scripts before the game can take a while, as can a closing launcher: then it looks again.
        let waits = steam_closes || heroic_closes || !scripts.before_start.is_empty();
        job.steam = steam.map(|now| SteamJob {
            eyes: self.steam_eyes.clone(),
            seen: (!waits).then_some(now),
            hygiene: self.hygiene.clone().zip(steam_info),
            again: false,
        });
        self.foreign.remove(&id);
        self.adopted_tags.remove(&id);
        self.adopted_at.remove(&id);
        self.stop_asked.remove(&id);
        self.script_started.remove(&id);
        self.session_scripts.remove(&id);
        self.prelaunch.remove(&id);
        if !waits {
            if let Err(e) = job.spawn(&tx) {
                self.never_launched(id);
                return Err(e);
            }
            self.logs.insert(id, log_path);
            self.kinds.insert(id, r.kind);
            if tracked {
                self.mark_active(id);
                if !scripts.after_start.is_empty() || !scripts.after_exit.is_empty() {
                    self.session_scripts.insert(id, scripts.clone());
                }
            } else {
                // Not followed: after-start scripts run right away, after-exit ones never.
                self.scripts.spawn(scripts.after_start.clone(), scripts.env.clone(), scripts.cwd.clone(), false);
            }
            if announced {
                self.pending.push(LaunchEvent::Started { id });
                // Running from now on: a second Play before the next poll() must not start a
                // second instance.
                if tracked && !self.started.contains(&id) {
                    self.started.push(id);
                }
            }
            return Ok(());
        }
        // Before-start scripts (and a closing launcher) first, off the UI thread; the game counts as
        // launching meanwhile.
        self.logs.insert(id, log_path);
        self.kinds.insert(id, r.kind);
        if tracked {
            self.mark_active(id);
            self.session_scripts.insert(id, scripts.clone());
        }
        let state = Arc::new(AtomicU8::new(PRE_PENDING));
        self.prelaunch.insert(id, state.clone());
        let runner = self.scripts.clone();
        let ev_tx = self.ev_tx.clone();
        let ctx = self.ctx.clone();
        let closes = self.heroic_closes;
        let scripts = scripts.clone();
        let spawned = std::thread::Builder::new().name("pre-launch".into()).spawn(move || {
            let guard = runner.hold();
            for s in &scripts.before_start {
                if state.load(Ordering::SeqCst) == PRE_CANCELLED {
                    break;
                }
                runner.run_one(s, &scripts.env, scripts.cwd.as_deref(), false);
            }
            let send = |ev: LaunchEvent| {
                let _ = ev_tx.send(ev);
                ctx.request_repaint();
            };
            let go_on = || state.load(Ordering::SeqCst) != PRE_CANCELLED;
            if heroic_closes {
                heroic::wait_closed(closes, &go_on);
            }
            job.wait_for_steam(&go_on, &|step| send(LaunchEvent::Preparing { id, step }));
            let go = state.compare_exchange(PRE_PENDING, PRE_SPAWNED, Ordering::SeqCst, Ordering::SeqCst).is_ok();
            if !go {
                log::info!("launch of game {id} cancelled before it started");
                send(LaunchEvent::Exited { id, secs: 0 });
                return;
            }
            match job.spawn(&tx) {
                Ok(()) => {
                    if state.swap(PRE_SENT, Ordering::SeqCst) == PRE_STOP {
                        let _ = tx.send(track::Msg::Stop { id });
                    }
                    if announced {
                        send(LaunchEvent::Started { id });
                    }
                    if !tracked {
                        for s in &scripts.after_start {
                            runner.run_one(s, &scripts.env, scripts.cwd.as_deref(), false);
                        }
                    }
                }
                Err(e) => {
                    send(LaunchEvent::Failed { id, error: format!("{e:#}") });
                    if tracked {
                        send(LaunchEvent::Exited { id, secs: 0 });
                    }
                }
            }
            drop(guard);
        });
        if let Err(e) = spawned {
            self.active.retain(|a| *a != id);
            self.session_scripts.remove(&id);
            self.prelaunch.remove(&id);
            self.never_launched(id);
            bail!("couldn't start the pre-launch thread: {e}");
        }
        Ok(())
    }

    /// The launch of `id` failed before it had a process: launcher hygiene lets go of it.
    pub(super) fn never_launched(&mut self, id: GameId) {
        self.steam_opened.remove(&id);
        self.heroic_windows.remove(&id);
        if self.hygiene_ids.remove(&id) {
            let _ = self.hygiene_tx().send(hygiene::Msg::Exited(id));
        }
    }

    pub(super) fn mark_active(&mut self, id: GameId) {
        self.unstarted_ends.remove(&id);
        self.active.retain(|a| *a != id);
        self.active.push(id);
        self.started.retain(|a| *a != id);
    }

    pub(super) fn monitor_tx(&mut self) -> Sender<track::Msg> {
        if let Some(tx) = &self.monitor {
            return tx.clone();
        }
        let tx = track::spawn(self.ctx.clone(), self.ev_tx.clone(), self.poll_every, self.steam_timeout);
        self.monitor = Some(tx.clone());
        tx
    }

    /// Events since the last call (non-blocking). Also starts the session's after-start /
    /// after-exit scripts (in the background).
    pub fn poll(&mut self) -> Vec<LaunchEvent> {
        let mut out = std::mem::take(&mut self.pending);
        out.extend(self.ev_rx.try_iter());
        for ev in &out {
            if let Some(tx) = &self.hygiene {
                match ev {
                    LaunchEvent::Started { id } if self.hygiene_ids.contains(id) => {
                        let _ = tx.send(hygiene::Msg::Started(*id));
                    }
                    LaunchEvent::Exited { id, .. } if self.hygiene_ids.remove(id) => {
                        let _ = tx.send(hygiene::Msg::Exited(*id));
                    }
                    // (Nothing of Steam's to keep away while it closes.)
                    LaunchEvent::Preparing { id, step }
                        if self.hygiene_ids.contains(id) && *step != Some(SteamStep::Closing) =>
                    {
                        let _ = tx.send(hygiene::Msg::SteamStep(*id, *step));
                    }
                    _ => {}
                }
            }
            match ev {
                LaunchEvent::Exited { id, .. } => {
                    self.pauses.remove(id);
                    self.forget_epic_note(*id);
                    self.steam_steps.remove(id);
                    self.steam_shown.remove(id);
                    self.steam_open.remove(id);
                    self.steam_opened.remove(id);
                    self.heroic_windows.remove(id);
                    if self.active.contains(id) && !self.started.contains(id) {
                        self.unstarted_ends.insert(*id);
                    } else {
                        self.unstarted_ends.remove(id);
                    }
                    if let Some(tag) = self.adopted_tags.remove(id) {
                        self.ended_tags.insert(tag);
                    }
                    self.active.retain(|a| a != id);
                    self.started.retain(|a| a != id);
                    self.prelaunch.remove(id);
                    let ran = self.script_started.remove(id);
                    if let Some(s) = self.session_scripts.remove(id)
                        && ran
                    {
                        self.scripts.spawn(s.after_exit, s.env, s.cwd, false);
                    }
                }
                LaunchEvent::Started { id } => {
                    self.steam_steps.remove(id);
                    self.steam_shown.remove(id);
                    self.steam_open.remove(id);
                    self.steam_opened.remove(id);
                    self.heroic_windows.remove(id);
                    if !self.started.contains(id) {
                        self.started.push(*id);
                    }
                    if self.script_started.insert(*id)
                        && let Some(s) = self.session_scripts.get(id)
                    {
                        self.scripts.spawn(s.after_start.clone(), s.env.clone(), s.cwd.clone(), false);
                    }
                }
                LaunchEvent::Failed { .. } | LaunchEvent::EndedInError { .. } => {}
                LaunchEvent::Preparing { id, step } => match step {
                    Some(s) => {
                        // Once per step, not for each of its progress lines.
                        let known = self.steam_steps.get(id).is_some_and(|o| o.same_step(*s));
                        if !known && *s != SteamStep::Closing {
                            log::info!("game {id}: Steam is preparing it ({s:?})");
                        }
                        self.steam_steps.insert(*id, *s);
                    }
                    None => {
                        self.steam_steps.remove(id);
                    }
                },
            }
        }
        out
    }

    /// Finished scripts since the last call (failures, and Test results) for toasts.
    pub fn script_notices(&mut self) -> Vec<ScriptNotice> {
        self.notices.try_iter().collect()
    }

    /// Scripts are still running (`--play` waits for after-exit scripts before it quits).
    pub fn scripts_busy(&self) -> bool {
        self.scripts.busy()
    }

    /// Run scripts now in the background (Test button); every result is reported.
    pub fn run_scripts(&self, scripts: Vec<scripts::Script>, env: Vec<(String, String)>, cwd: Option<PathBuf>) {
        self.scripts.spawn(scripts, env, cwd, true);
    }

    /// The game being launched or running (most recent), if any.
    pub fn running(&self) -> Option<GameId> {
        self.active.last().copied()
    }

    /// The game actually seen running (most recent). Unlike `running()`, this is None while a
    /// Steam game is still being started (Steam may sit on an update or login dialog for minutes),
    /// so use this to decide whether to ignore the controller.
    pub fn started(&self) -> Option<GameId> {
        self.started.last().copied()
    }

    /// Ask the running game to quit (SIGTERM, once, to its processes: the game first, what runs
    /// it once that has gone), best effort. Asking again once it has ignored that for a few
    /// seconds kills it (SIGKILL), as does the monitor a few seconds later on its own. While a Steam game hasn't shown
    /// up yet, this just stops waiting for it (Exited { secs: 0 }); while its before-start
    /// scripts run, or a closing Steam is waited for, the game isn't started at all.
    pub fn stop(&mut self) {
        if let Some(id) = self.running() {
            self.stop_game(id);
        }
    }

    /// The launch of `id` hasn't begun yet: its before-start scripts run, or Steam is still closing.
    pub fn is_waiting(&self, id: GameId) -> bool {
        self.prelaunch.get(&id).is_some_and(|s| matches!(s.load(Ordering::SeqCst), PRE_PENDING | PRE_CANCELLED))
    }

    /// `stop()` for one game of several (one game at a time closing the running one).
    pub fn stop_game(&mut self, id: GameId) {
        if !self.active.contains(&id) {
            return;
        }
        if let Some(state) = self.prelaunch.get(&id)
            && state.compare_exchange(PRE_PENDING, PRE_CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_ok()
        {
            self.stop_asked.insert(id);
            return;
        }
        // Just being started: the monitor doesn't know it yet, so the pre-launch thread passes it on.
        if let Some(state) = self.prelaunch.get(&id)
            && state.compare_exchange(PRE_SPAWNED, PRE_STOP, Ordering::SeqCst, Ordering::SeqCst).is_ok()
        {
            self.stop_asked.insert(id);
            return;
        }
        if let Some(tx) = &self.monitor {
            self.stop_asked.insert(id);
            // The monitor continues a paused game before asking it to quit.
            if let Some(c) = self.pauses.get_mut(&id) {
                c.resume(Instant::now());
            }
            let _ = tx.send(track::Msg::Stop { id });
        }
    }

    /// Pause game: stop every process of the running game `id` (SIGSTOP), its play time with
    /// it, until `resume_game`. Only for a game seen running; the answer is the monitor's.
    pub fn pause_game(&mut self, id: GameId) -> Result<(), PauseError> {
        if !self.started.contains(&id) {
            return Err(if self.active.contains(&id) { PauseError::Starting } else { PauseError::NotRunning });
        }
        if self.stop_asked.contains(&id) {
            return Err(PauseError::Closing);
        }
        match self.ask_pause(id, true) {
            Ok(()) => {
                self.pauses.entry(id).or_default().pause(Instant::now());
                Ok(())
            }
            Err(PauseError::NoAnswer) => {
                // The pause may still happen once the monitor gets to it: make sure it's undone
                // (in order after it), without waiting a second time.
                if let Some(tx) = &self.monitor {
                    let (reply, _) = crossbeam_channel::bounded(1);
                    let _ = tx.send(track::Msg::Pause { id, pause: false, reply });
                }
                Err(PauseError::NoAnswer)
            }
            Err(e) => Err(e),
        }
    }

    /// Continue a paused game (SIGCONT). Its clock goes on whatever the monitor answers: it
    /// continues the game in any case once it gets the request, so a late answer is no failure
    /// (asking again would change nothing).
    pub fn resume_game(&mut self, id: GameId) -> Result<(), PauseError> {
        if let Some(c) = self.pauses.get_mut(&id) {
            c.resume(Instant::now());
        }
        match self.ask_pause(id, false) {
            Err(PauseError::NoAnswer) => {
                log::warn!("game {id}: the launch monitor is slow to answer; it continues the game when it gets to it");
                Ok(())
            }
            r => r,
        }
    }

    /// Send the monitor a pause / resume request and wait (briefly) for its answer.
    fn ask_pause(&self, id: GameId, pause: bool) -> Result<(), PauseError> {
        let tx = self.monitor.as_ref().ok_or(PauseError::NotRunning)?;
        let (reply, answer) = crossbeam_channel::bounded(1);
        tx.send(track::Msg::Pause { id, pause, reply }).map_err(|_| PauseError::NotRunning)?;
        answer.recv_timeout(PAUSE_ANSWER).unwrap_or(Err(PauseError::NoAnswer))
    }

    /// `id` is paused (Pause game).
    pub fn is_paused(&self, id: GameId) -> bool {
        self.pauses.get(&id).is_some_and(pause::Clock::paused)
    }

    /// How long `id` has been paused this session in all (the session time leaves it out).
    pub fn paused_for(&self, id: GameId) -> Duration {
        self.pauses.get(&id).map_or(Duration::ZERO, |c| c.paused_for(Instant::now()))
    }

    /// Continue every paused game (Lodestar quits). Waits for the monitor, a moment at most.
    pub fn resume_all(&mut self) {
        let now = Instant::now();
        let any = self.pauses.values().any(pause::Clock::paused);
        for c in self.pauses.values_mut() {
            c.resume(now);
        }
        if !any {
            return;
        }
        if let Some(tx) = &self.monitor {
            let (reply, done) = crossbeam_channel::bounded(1);
            if tx.send(track::Msg::ResumeAll { reply }).is_ok() && done.recv_timeout(PAUSE_ANSWER).is_err() {
                log::warn!("the launch monitor didn't confirm that paused games were continued");
            }
        }
    }

    /// The player asked Lodestar to stop `id` since it was launched (or picked up). Still
    /// answers after its `Exited` event.
    pub fn stop_asked(&self, id: GameId) -> bool {
        self.stop_asked.contains(&id)
    }

    /// The last launch of `id` ended before its game was ever seen running: the player stopped
    /// the wait, or Steam / a store client never started it (the wait gave up). Still answers
    /// after its `Exited` event, until `id` is launched again.
    pub fn ended_unstarted(&self, id: GameId) -> bool {
        self.unstarted_ends.contains(&id)
    }

    /// Games being launched or running, oldest first.
    pub fn active_games(&self) -> &[GameId] {
        &self.active
    }

    /// `id` was seen running (not just being started).
    pub fn is_started(&self, id: GameId) -> bool {
        self.started.contains(&id)
    }

    /// What `id` was last started through this session.
    pub fn launched_via(&self, id: GameId) -> Option<Via> {
        self.via.get(&id).copied()
    }

    /// What the Epic launcher helper of `id` is doing (None: not such a launch, or nothing
    /// said yet). Read from its note at most once a second; asks for a frame a second later
    /// meanwhile, so the Starting line follows it.
    pub fn epic_note(&self, id: GameId) -> Option<epic::Note> {
        let path = self.epic_notes.get(&id)?;
        self.ctx.request_repaint_after(Duration::from_secs(1));
        let mut seen = self.epic_seen.lock();
        if let Some((at, n)) = seen.get(&id)
            && at.elapsed() < Duration::from_secs(1)
        {
            return *n;
        }
        let n = epic::read_note(path);
        seen.insert(id, (std::time::Instant::now(), n));
        n
    }

    /// What Steam does for `id`, a Steam game it hasn't started yet (None: nothing seen, or not
    /// such a launch).
    pub fn steam_step(&self, id: GameId) -> Option<super::SteamStep> {
        self.steam_steps.get(&id).copied()
    }

    /// The player asked to see Steam's windows while `id` starts through Steam: brought to the
    /// front, and (launcher hygiene) none minimised any more for this launch. With none there (no
    /// Steam runs, or it hides in the tray) Steam is opened.
    pub fn show_steam(&mut self, id: GameId) {
        self.steam_shown.insert(id);
        let open = self.steam_opener(id);
        if self.hygiene_ids.contains(&id)
            && let Some(tx) = &self.hygiene
        {
            let _ = tx.send(hygiene::Msg::ShowSteam(id, open));
        } else if !cfg!(test) {
            let show = move || hygiene::show_steam_now(&open);
            let _ = std::thread::Builder::new().name("show-steam".into()).spawn(show);
        }
    }

    /// Opens Steam's main window, once a Steam that is closing is gone. Why it couldn't is shown to
    /// the player (`detached`).
    fn steam_opener(&self, id: GameId) -> hygiene::Opener {
        let spec = self.steam_open.get(&id).cloned();
        let (look, log, ctx) =
            (self.steam_eyes.look.clone(), super::detached::log_path(&self.log_dir, "Steam"), self.ctx.clone());
        Arc::new(move || {
            // Unit tests never open the user's real Steam.
            let Some(spec) = spec.clone().filter(|_| !cfg!(test)) else { return };
            let (look, log, ctx) = (look.clone(), log.clone(), ctx.clone());
            log::info!("opening Steam: it has no window to show");
            let open = move || {
                steam::closing::wait(&*look, &mut || {}, &|| true);
                if let Err(e) = super::detached::start(spec, "Steam", log, ctx) {
                    super::detached::report(format!("Couldn't open Steam: {e}"));
                }
            };
            let _ = std::thread::Builder::new().name("open-steam".into()).spawn(open);
        })
    }

    /// Heroic's window for `id`, on its way through a Heroic started without it (None: not such a
    /// launch, or the game runs). Asks for a frame a second later meanwhile, as [`Self::epic_note`].
    pub fn heroic_window(&self, id: GameId) -> Option<heroic::Window> {
        let w = self.heroic_windows.get(&id)?;
        self.ctx.request_repaint_after(Duration::from_secs(1));
        w.get()
    }

    /// The player asked to see the window of the Heroic that starts `id`.
    pub fn show_heroic(&mut self, id: GameId) {
        if let Some(tx) = &self.hygiene {
            if let Some(w) = self.heroic_windows.get(&id) {
                w.set(heroic::Window::Opening);
            }
            let _ = tx.send(hygiene::Msg::ShowHeroic(id));
        }
    }

    /// The player asked to see Steam's windows while `id` starts ([`Launcher::show_steam`]), or
    /// opened Steam themself.
    pub fn steam_shown(&self, id: GameId) -> bool {
        self.steam_shown.contains(&id)
            || self.steam_opened.get(&id).is_some_and(|o| o.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// An Epic launcher helper of `id` hasn't yet said the link is out or that it gave up
    /// (false: no such launch). `--play` waits for that on a launch it doesn't follow: the
    /// helper stops when the Lodestar that started it is gone.
    pub fn epic_handing_over(&self, id: GameId) -> bool {
        self.epic_notes.contains_key(&id) && !matches!(self.epic_note(id), Some(epic::Note::Sent | epic::Note::Failed))
    }

    /// The launch of `id` is over or starts again: its Epic note goes.
    fn forget_epic_note(&mut self, id: GameId) {
        if let Some(p) = self.epic_notes.remove(&id) {
            let _ = std::fs::remove_file(p);
        }
        self.epic_seen.lock().remove(&id);
    }

    /// How `id` was last launched this session (None: not launched). Still answers after its
    /// `Exited` event, so the app can tell a session it timed itself (`Process`) from one the
    /// Steam client ran and counts.
    pub fn launch_kind(&self, id: GameId) -> Option<ResolvedKind> {
        self.kinds.get(&id).copied()
    }

    /// Tests: `id` counts as running (`running()`) without anything being started.
    #[cfg(test)]
    pub fn pretend_running(&mut self, id: GameId) {
        self.active.push(id);
    }

    /// Tests: … and no longer.
    #[cfg(test)]
    pub fn pretend_ended(&mut self, id: GameId) {
        self.active.retain(|g| *g != id);
    }

    /// Tests: `id` counts as running and paused, with nothing started or signalled.
    #[cfg(test)]
    pub fn pretend_paused(&mut self, id: GameId) {
        self.active.push(id);
        self.started.push(id);
        self.pauses.entry(id).or_default().pause(Instant::now());
    }

    /// Tests: the wait for `id` gave up before it was seen running.
    #[cfg(test)]
    pub fn pretend_gave_up(&mut self, id: GameId) {
        self.unstarted_ends.insert(id);
    }

    /// Tests: the player asked Lodestar to stop `id` (it is closing).
    #[cfg(test)]
    pub fn pretend_stop_asked(&mut self, id: GameId) {
        self.stop_asked.insert(id);
    }

    /// Tests: `id` no longer counts as running.
    #[cfg(test)]
    pub fn pretend_stopped(&mut self, id: GameId) {
        self.active.retain(|&a| a != id);
    }

    /// Tests: `id` counts as launched as `kind`.
    #[cfg(test)]
    pub fn pretend_kind(&mut self, id: GameId, kind: ResolvedKind) {
        self.kinds.insert(id, kind);
    }

    /// Lodestar knows the processes of game `id` for sure: it follows them (the launch's tag and
    /// its session, the started process, or Steam's reaper), not only its install folder (a game
    /// handed to another launcher or a store client, one picked up running by its folder).
    pub fn follows_processes(&self, id: GameId) -> bool {
        matches!(self.modes.get(&id), Some(track::Mode::Session | track::Mode::Process | track::Mode::Steam { .. }))
    }

    /// Tests: `id` counts as followed as `mode`.
    #[cfg(test)]
    pub fn pretend_mode(&mut self, id: GameId, mode: track::Mode) {
        self.modes.insert(id, mode);
    }

    /// Tests: `id` counts as launched through `via`.
    #[cfg(test)]
    pub fn pretend_via(&mut self, id: GameId, via: Via) {
        self.via.insert(id, via);
    }

    /// Tests: `ev` comes with the next `poll()`, as if the monitor had sent it.
    #[cfg(test)]
    pub fn pretend_event(&mut self, ev: LaunchEvent) {
        self.pending.push(ev);
    }

    /// Log file (stdout/stderr) of the last launch of `id` this session.
    #[cfg(test)]
    pub fn last_log(&self, id: GameId) -> Option<&Path> {
        self.logs.get(&id).map(PathBuf::as_path)
    }
}

impl crate::app::AppState {
    /// Ask the running game to quit (best effort).
    #[cfg(test)]
    pub fn stop_running_game(&mut self) {
        self.launcher.stop();
    }

    /// What launching `id` would run right now (None if the game is unknown).
    pub fn launch_preview(&self, id: GameId) -> Option<anyhow::Result<Resolved>> {
        self.library.get(id).map(resolve)
    }
}
