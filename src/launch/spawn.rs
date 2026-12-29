//! Spawning a resolved launch: the spawn job (on its own thread), the checks before it, and
//! the per-launch log file.

use super::*;

/// Pre-launch state: before-start scripts still running, or a closing Steam waited for.
pub(super) const PRE_PENDING: u8 = 0;

pub(super) const PRE_SPAWNED: u8 = 1;
/// The monitor follows the game: what comes from now on is for it.
pub(super) const PRE_SENT: u8 = 3;
/// Cancelled while the game was being started: the monitor is told once it follows it.
pub(super) const PRE_STOP: u8 = 4;

pub(super) const PRE_CANCELLED: u8 = 2;

/// A store link (`heroic://`, `lutris:`, `itch://`) that no installed desktop entry handles (an
/// AppImage that was never integrated): hand it to the app itself instead of `xdg-open`.
pub(super) fn direct_url(r: &Resolved) -> Option<Resolved> {
    if r.kind != ResolvedKind::OpenUrl || r.program != "xdg-open" || r.args.len() != 1 {
        return None;
    }
    let home = dirs::home_dir()?;
    let (program, args) = crate::app_locate::direct_url_command(&home, &r.args[0])?;
    log::info!("no handler registered for {}; opening it with {program}", r.args[0]);
    Some(Resolved { program, args, ..r.clone() })
}

/// `heroic://…` handed to the desktop.
pub(super) fn is_heroic_link(r: &Resolved) -> bool {
    r.kind == ResolvedKind::OpenUrl && r.args.iter().any(|a| a.trim().to_ascii_lowercase().starts_with("heroic://"))
}

/// `com.epicgames.launcher://…` (Epic's own launcher) handed to the desktop.
pub(super) fn is_epic_launcher_link(r: &Resolved) -> bool {
    r.kind == ResolvedKind::OpenUrl && r.args.iter().any(|a| crate::scan::epic_launcher::is_link(a))
}

/// The Wine prefix a store-client launch runs in: `WINEPREFIX` of the command, or the Battle.net
/// helper's `--prefix`.
pub(super) fn launch_prefix(r: &Resolved) -> Option<PathBuf> {
    if let Some((_, v)) = r.env.iter().rev().find(|(k, _)| k == "WINEPREFIX") {
        return Some(PathBuf::from(v));
    }
    let i = r.args.iter().position(|a| a == "--prefix")?;
    r.args.get(i + 1).map(PathBuf::from)
}

/// Everything needed to spawn a resolved launch (on the UI thread or after the before-start
/// scripts on the pre-launch thread).
pub(super) struct SpawnJob {
    pub(super) id: GameId,
    pub(super) name: String,
    pub(super) r: Resolved,
    pub(super) program: String,
    pub(super) log_dir: PathBuf,
    pub(super) log_path: PathBuf,
    pub(super) mode: track::Mode,
    pub(super) folder: Option<PathBuf>,
    pub(super) announced: bool,
    /// `track::TAG_VAR` value for this launch.
    pub(super) tag: String,
    /// The systemd scope it runs in.
    pub(super) scope: scope::Scope,
    /// Through the Steam client.
    pub(super) steam: Option<SteamJob>,
    /// Through Heroic: starts it without its window, if it isn't running.
    pub(super) heroic: Option<super::heroic::Handover>,
}

/// What a launch through the Steam client needs to know about it.
pub(super) struct SteamJob {
    pub(super) eyes: steam::Eyes,
    /// What Steam did a moment ago; None: look when the command is started.
    pub(super) seen: Option<steam::State>,
    /// Launcher hygiene and what it was told of this launch, when it takes part.
    pub(super) hygiene: Option<(Sender<hygiene::Msg>, hygiene::LaunchInfo)>,
    /// Sent a second time: the client it went to first is gone.
    pub(super) again: bool,
}

/// The folder Proton's own script keeps the game's prefix in, when that isn't there yet: the script ends with an error
/// then. (umu-run makes it.) Not on a drive that isn't there.
fn protons_folder(r: &Resolved) -> Option<PathBuf> {
    let is_proton = |p: &String| Path::new(p).file_name().is_some_and(|n| n == "proton");
    if r.kind != ResolvedKind::Process || !std::iter::once(&r.program).chain(&r.args).any(is_proton) {
        return None;
    }
    let dir = r.env.iter().rev().find(|(k, _)| k == "STEAM_COMPAT_DATA_PATH").map(|(_, v)| PathBuf::from(v))?;
    let at_home = dirs::home_dir().is_some_and(|h| dir.starts_with(h));
    let may_be_made = at_home || dir.parent().is_some_and(Path::is_dir);
    (dir.is_absolute() && may_be_made && !dir.exists()).then_some(dir)
}

impl SpawnJob {
    /// The same launch once more, for when Steam goes away before the game came (None: this is
    /// that one, or it isn't one Steam starts a game for).
    fn again(&self) -> Option<SpawnJob> {
        let s = self.steam.as_ref().filter(|s| !s.again && matches!(self.mode, track::Mode::Steam { .. }))?;
        Some(SpawnJob {
            id: self.id,
            name: self.name.clone(),
            r: self.r.clone(),
            program: self.program.clone(),
            log_dir: self.log_dir.clone(),
            log_path: self.log_path.clone(),
            mode: self.mode,
            folder: self.folder.clone(),
            announced: self.announced,
            tag: self.tag.clone(),
            scope: self.scope.clone(),
            steam: Some(SteamJob { eyes: s.eyes.clone(), seen: None, hygiene: s.hygiene.clone(), again: true }),
            heroic: None,
        })
    }

    /// A Steam that is closing loses what it is told: wait until it is gone. `say` gets what the
    /// Starting line says meanwhile; `go_on` false: the launch was cancelled.
    pub(super) fn wait_for_steam(&self, go_on: &dyn Fn() -> bool, say: &dyn Fn(Option<SteamStep>)) {
        use steam::closing::{Waited, wait};
        let Some(s) = &self.steam else { return };
        let mut begin = || {
            log::info!("launch {} ({}): waiting for Steam to finish closing", self.id, self.name);
            say(Some(SteamStep::Closing));
        };
        match wait(&*s.eyes.look, &mut begin, go_on) {
            Waited::Not | Waited::Stopped => {}
            Waited::Closed => {
                log::info!("Steam has closed");
                say(None);
            }
            Waited::Still => {
                log::warn!("Steam was asked to quit but still runs: asking it to start the game all the same");
                say(None);
            }
        }
    }

    pub(super) fn spawn(self, monitor: &Sender<track::Msg>) -> anyhow::Result<()> {
        use std::os::unix::process::CommandExt;
        let again = self.again().map(Box::new);
        let SpawnJob {
            id,
            name,
            r,
            program,
            log_dir,
            log_path,
            mode,
            folder,
            announced,
            tag,
            scope,
            steam: through_steam,
            heroic,
        } = self;
        // Steam isn't running: start it quietly (no library window), and remember that Lodestar did.
        let mut started = through_steam.as_ref().map(|s| s.eyes.started.lock());
        let starting = steam::is_starting(started.as_ref().and_then(|p| **p));
        let now = through_steam.as_ref().map(|s| s.seen.clone().unwrap_or_else(|| (s.eyes.look)()));
        let starts_steam = !starting && now == Some(steam::State::Gone);
        let quiet = if starts_steam { steam::quiet_start(&r) } else { None };
        let scope = match &quiet {
            Some(q) => {
                steam::note_cold_start(&q.program, &tag);
                // It runs on after the game: its scope is Steam's.
                scope::Scope::new(scope::Kind::Client, "Steam")
            }
            None => scope,
        };
        let r = quiet.unwrap_or(r);
        let (r, opens) = match &heroic {
            Some(h) => h.quieten(r),
            None => (r, None),
        };
        // The steam command may *become* the Steam client (when Steam wasn't running) and print
        // for as long as Steam runs; keep that out of the game log. Steam games' own output
        // goes to Steam anyway.
        let steam = matches!(r.kind, ResolvedKind::Steam { .. } | ResolvedKind::SteamShortcut { .. });
        let log = if steam { None } else { open_log(&log_dir, &log_path, &name, &r) };
        for d in r.make_dirs.iter().chain(protons_folder(&r).as_ref()) {
            if let Err(e) = std::fs::create_dir_all(d) {
                log::warn!("{}: {e}", d.display());
            }
        }
        let mut cmd = std::process::Command::new(&program);
        cmd.args(&r.args).stdin(std::process::Stdio::null());
        // Lodestar's own helper (`--client-launch`) must write its client records under the
        // same root the app reads them from, and start clients in scopes only where the app
        // does; the clients it starts lose the variables again.
        if is_self_program(&program) {
            for k in ["LODESTAR_HOME", "LODESTAR_NO_SCOPES"] {
                if let Some(v) = std::env::var_os(k) {
                    cmd.env(k, v);
                }
            }
        }
        cmd.envs(r.env.iter().map(|(k, v)| (k, v)));
        // Every process of this launch inherits the tag, including ones that detach into their
        // own session (Wine/Proton do), so tracking and Stop can find all of them.
        cmd.env(track::TAG_VAR, &tag);
        // So a Lodestar that picks the game up later times it by awake time too.
        cmd.env(crate::awake::LAUNCH_VAR, crate::awake::launch_var_value());
        if let Some(cwd) = &r.cwd {
            cmd.current_dir(cwd);
        }
        match log.as_ref().and_then(|f| Some((f.try_clone().ok()?, f.try_clone().ok()?))) {
            Some((out, err)) => {
                cmd.stdout(out).stderr(err);
            }
            None => {
                cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            }
        }
        // SAFETY: setsid(), close_range()/fcntl() are async-signal-safe syscalls and touch no
        // memory of the parent.
        // A new session keeps the game alive when Lodestar quits or gets Ctrl-C, and gives us
        // a session id (== child pid) to follow forked launchers by.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                mark_inherited_fds_cloexec();
                Ok(())
            });
        }
        // Steam's logs from where they end now, before Steam is asked to start the game: its
        // first lines (a licence question comes at once) are written right after.
        let steam = matches!(mode, track::Mode::Steam { .. }).then(|| track::SteamFollow {
            logs: track::steam_log_tail(starts_steam),
            starts: starts_steam,
            clients: match now {
                Some(steam::State::Runs(p) | steam::State::Closing(p)) => p,
                _ => vec![],
            },
            again,
        });
        if let (Some(s), Some(f)) = (&through_steam, &steam)
            && s.again
            && let Some((tx, info)) = &s.hygiene
        {
            // Its windows are followed from the new start on.
            let mut info = info.clone();
            if let Some(l) = &mut info.steam {
                l.logs = f.logs.clone();
            }
            let _ = tx.send(hygiene::Msg::Launch(info));
        }
        let child = scope::spawn(cmd, &scope).with_context(|| format!("couldn't start {}", r.program))?;
        log::info!("launch {id} ({name}): {} [pid {}, {mode:?}]", r.display, child.id());
        if starts_steam && let Some(s) = &mut started {
            let pid = child.id() as i32;
            let first = crate::procfs::read_stat(pid).map(|p| steam::SteamPid { pid, start: p.start });
            **s = first.map(|p| (p, std::time::Instant::now()));
        }
        drop(started);
        // `lodestar --epic-launch …` says why when it gives up.
        let helper = r.args.first().is_some_and(|a| a == super::epic::FLAG);
        let by_heroic = is_heroic_link(&r);
        let _ = monitor.send(track::Msg::Track {
            id,
            child,
            mode,
            log: log_path,
            tag,
            folder,
            announced,
            helper,
            heroic: by_heroic,
            steam,
        });
        if let Some(h) = heroic {
            h.sent(id, opens);
        }
        Ok(())
    }
}

/// Checks that can fail at once (shown to the user right away): the working directory exists and
/// the program can be found. Returns the program to run.
pub(super) fn check_runnable(r: &Resolved) -> anyhow::Result<String> {
    if let Some(cwd) = &r.cwd
        && !cwd.is_dir()
    {
        bail!("working directory doesn't exist: {}", cwd.display());
    }
    // `./run.sh` with a working directory means relative to that directory.
    let in_cwd = |p: &str| match &r.cwd {
        Some(cwd) if p.contains('/') && Path::new(p).is_relative() => cwd.join(p).to_string_lossy().into_owned(),
        _ => p.to_string(),
    };
    let program = in_cwd(&r.program);
    if find_in_command_path(&program, &r.env).is_none() {
        bail!("program not found: {}", r.program);
    }
    // Under wrappers (Keep screen awake, Gamescope, GameMode …) the game's own program is
    // further in: a missing one is still caught here, not after the wrapper started.
    if r.kind == ResolvedKind::Process {
        let mut argv = vec![r.program.clone()];
        argv.extend(r.args.iter().cloned());
        // An `env PATH=…` in the chain changes where a bare core is looked up.
        let mut env = r.env.clone();
        if let Some(p) = argv.iter().rev().find_map(|w| w.strip_prefix("PATH=")) {
            env.push(("PATH".into(), p.to_string()));
        }
        if let Some(core) = compose::core_program(&argv, self_exe())
            && core != r.program
            && core != "@lodestar"
            && !core.contains(char::is_whitespace)
            && find_in_command_path(&in_cwd(&core), &env).is_none()
        {
            bail!("program not found: {core}");
        }
    }
    Ok(program)
}

pub(super) fn log_file_name(id: GameId, name: &str) -> String {
    let slug = slug(name);
    if slug.is_empty() { format!("{id}.log") } else { format!("{id}-{slug}.log") }
}

/// A name as a file name part: lower-case letters and digits joined by "-", at most 40.
pub(super) fn slug(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    slug.chars().take(40).collect()
}

pub(super) fn open_log(dir: &Path, path: &Path, name: &str, r: &Resolved) -> Option<std::fs::File> {
    use std::io::Write;
    if let Err(e) = std::fs::create_dir_all(dir) {
        log::warn!("log dir {}: {e}", dir.display());
        return None;
    }
    match std::fs::File::create(path) {
        Ok(mut f) => {
            let _ = writeln!(f, "# Lodestar: {name}\n# started {}\n# {}\n", now_unix(), r.display);
            Some(f)
        }
        Err(e) => {
            log::warn!("log file {}: {e}", path.display());
            None
        }
    }
}

pub(super) fn now_unix_nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A launch of game `id` through Steam (never started).
    pub(in crate::launch) fn job(id: GameId) -> SpawnJob {
        let kind = ResolvedKind::Steam { appid: 570 };
        SpawnJob {
            id,
            name: "Game".into(),
            r: finish("steam".into(), vec!["steam://rungameid/570".into()], vec![], None, kind, vec![]),
            program: "steam".into(),
            log_dir: PathBuf::new(),
            log_path: PathBuf::new(),
            mode: track::Mode::Steam { appid: 570 },
            folder: None,
            announced: false,
            tag: "t".into(),
            scope: scope::Scope::new(scope::Kind::Game(id), "Game"),
            steam: Some(SteamJob { eyes: Default::default(), seen: None, hygiene: None, again: true }),
            heroic: None,
        }
    }

    #[test]
    fn a_steam_launch_goes_out_a_second_time_at_most() {
        let mut j = job(1);
        assert!(j.again().is_none(), "this is the second time");
        j.steam.as_mut().unwrap().again = false;
        let again = j.again().unwrap();
        assert!(again.steam.as_ref().unwrap().again && again.again().is_none());
        assert_eq!((again.tag.as_str(), &again.r), ("t", &j.r), "the same launch, told apart by its tag as before");
        j.mode = track::Mode::Untracked;
        assert!(j.again().is_none(), "a Steam page, not a game");
    }
}
