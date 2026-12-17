//! The save-backups thread: one named thread does every backup, restore, look and list check in
//! turn (so a backup and a restore never run at once), and reports back over a channel.
//! Started on the first job.

use super::archive::{self, Kind};
use super::find::{self, Env, GameInfo};
use super::manifest::{self, Checked, Manifest, Meta};
use super::restore::{self, Recovered, Restored};
use super::store::{self, Backup, Limits, Tidy};
use crate::model::GameId;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// After a game closes, its saves are read this long after (the game or Steam may still be
/// writing them).
const AFTER_PLAY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// A backup is not started when it would leave less than this free on the backup folder's drive.
pub const KEEP_FREE: u64 = 1024 * 1024 * 1024;

/// The settings one job runs with.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub folder: PathBuf,
    pub limits: Limits,
    pub paths: crate::config::Paths,
    pub scan: crate::config::ScanConfig,
    /// Save backups are on: the save-location list may be checked (when due).
    pub online: bool,
}

impl Ctx {
    fn journal_dir(&self) -> PathBuf {
        self.paths.data_dir.join("save-backups")
    }
    fn never(&self) -> Vec<PathBuf> {
        vec![
            self.folder.clone(),
            self.paths.data_dir.clone(),
            self.paths.config_dir.clone(),
            self.paths.cache_dir.clone(),
        ]
    }
    fn env(&self) -> Env {
        let mut cfg = crate::config::Config::default();
        cfg.scan = self.scan.clone();
        let mut ctx = crate::scan::ScanContext::from_config(&cfg);
        // Lodestar's own idea of home (a test's home in tests).
        ctx.home = self.paths.home.clone();
        let roots = crate::scan::steam::find_roots(&ctx).into_iter().map(|r| r.path).collect();
        Env::detect(&ctx.home, roots, self.never())
    }
}

#[derive(Clone, Debug)]
pub enum Job {
    Backup {
        games: Vec<GameInfo>,
        kind: Kind,
    },
    Restore {
        game: GameInfo,
        backup: PathBuf,
    },
    /// A game's save folders and backups (the Save backups dialog / menu).
    Look {
        game: GameInfo,
    },
    /// What the backups use in all.
    Totals,
    /// Check the save-location list (`force`: "Check now").
    CheckList {
        force: bool,
    },
    /// Finish an interrupted restore, tidy half-written backups.
    Recover,
}

/// How one game's backup went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A new backup (its zip size).
    Made(u64),
    /// The saves are the same as the newest backup: none made.
    Same,
    /// No saves found.
    NoSaves {
        known: bool,
    },
    Failed(String),
}

/// A game's save folders as the dialog shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// What Look found.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub folders: Vec<Folder>,
    pub backups: Vec<Backup>,
    /// The list knows the game.
    pub known: bool,
    pub steam_cloud: bool,
    pub prefix: Option<PathBuf>,
    /// The player's own folders that have no files.
    pub own_missing: Vec<PathBuf>,
    /// Links and special files skipped.
    pub skipped: usize,
    /// The list was there to look in.
    pub have_list: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub bytes: u64,
    pub backups: usize,
    pub games: usize,
}

#[derive(Clone, Debug)]
pub enum Done {
    Progress {
        done: usize,
        total: usize,
        name: String,
    },
    BackedUp {
        kind: Kind,
        results: Vec<(GameId, String, Outcome)>,
        tidy: Tidy,
    },
    Restored {
        id: GameId,
        name: String,
        result: Result<Restored, String>,
        tidy: Tidy,
    },
    Looked {
        id: GameId,
        view: View,
    },
    Totals(Totals),
    ListChecked {
        checked: Checked,
        meta: Meta,
    },
    Recovered(Recovered),
    /// The job queue is empty.
    Idle,
}

pub struct Worker {
    tx: Sender<(Ctx, Job)>,
    pub rx: Receiver<Done>,
    /// Games Lodestar is launching or running (kept up to date by the UI thread).
    pub running: Arc<Mutex<HashSet<GameId>>>,
}

impl Worker {
    pub fn start(repaint: impl Fn() + Send + 'static) -> Worker {
        let (tx, jobs) = unbounded::<(Ctx, Job)>();
        let (out, rx) = unbounded();
        let running: Arc<Mutex<HashSet<GameId>>> = Default::default();
        let run = running.clone();
        let spawned = std::thread::Builder::new().name("save-backups".into()).spawn(move || {
            let mut list: Option<(PathBuf, Manifest)> = None;
            while let Ok((ctx, job)) = jobs.recv() {
                let send = |d: Done| {
                    let _ = out.send(d);
                    repaint();
                };
                do_job(&ctx, job, &mut list, &run, &send);
                if jobs.is_empty() {
                    send(Done::Idle);
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("couldn't start the save-backups thread: {e}");
        }
        Worker { tx, rx, running }
    }

    pub fn send(&self, ctx: Ctx, job: Job) {
        let _ = self.tx.send((ctx, job));
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The cached list for `cache_dir`, loaded once.
fn the_list<'a>(ctx: &Ctx, list: &'a mut Option<(PathBuf, Manifest)>) -> Option<&'a Manifest> {
    let dir = &ctx.paths.cache_dir;
    if list.as_ref().is_none_or(|(d, _)| d != dir) {
        *list = manifest::load(dir).map(|m| (dir.clone(), m));
    }
    list.as_ref().map(|(_, m)| m)
}

fn do_job(
    ctx: &Ctx,
    job: Job,
    list: &mut Option<(PathBuf, Manifest)>,
    running: &Mutex<HashSet<GameId>>,
    send: &dyn Fn(Done),
) {
    // An interrupted restore is settled before anything else reads or writes saves.
    if !matches!(job, Job::Totals | Job::CheckList { .. })
        && let Some(r) = restore::recover(&ctx.journal_dir())
    {
        send(Done::Recovered(r));
    }
    match job {
        Job::Recover => store::clean_parts(&ctx.folder),
        Job::CheckList { force } => {
            let checked = manifest::refresh(&ctx.paths.cache_dir, &manifest::Http, now(), force);
            if matches!(checked, Checked::Updated(_)) {
                *list = None;
            }
            send(Done::ListChecked { checked, meta: manifest::read_meta(&ctx.paths.cache_dir) });
        }
        Job::Totals => send(Done::Totals(totals(&ctx.folder))),
        Job::Look { game } => {
            let env = ctx.env();
            let have_list = the_list(ctx, list).is_some();
            let view = look(&game, &env, the_list(ctx, list), &ctx.folder, have_list);
            send(Done::Looked { id: game.id, view });
        }
        Job::Backup { games, kind } => {
            if ctx.online
                && let Checked::Updated(_) = manifest::refresh(&ctx.paths.cache_dir, &manifest::Http, now(), false)
            {
                *list = None;
            }
            if kind == Kind::AfterPlay {
                std::thread::sleep(AFTER_PLAY_WAIT);
            }
            let env = ctx.env();
            let total = games.len();
            let mut results = vec![];
            for (i, g) in games.iter().enumerate() {
                if total > 1 {
                    send(Done::Progress { done: i, total, name: g.game.name.clone() });
                }
                let m = the_list(ctx, list);
                let mut r = back_up(g, &env, m, &ctx.folder, kind, now());
                if matches!(&r, Outcome::Failed(why) if why.contains("changed while")) {
                    // The game (or Steam) was still writing: once more, a little later.
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    r = back_up(g, &env, the_list(ctx, list), &ctx.folder, kind, now());
                }
                results.push((g.id, g.game.name.clone(), r));
            }
            let tidy = store::enforce(&ctx.folder, ctx.limits, None);
            send(Done::BackedUp { kind, results, tidy });
        }
        Job::Restore { game, backup } => {
            let env = ctx.env();
            let located = find::locate(&game, &env, the_list(ctx, list));
            let mut allowed = vec![env.home.clone()];
            allowed.extend(located.prefix.clone());
            allowed.extend(game.install_dir.clone());
            allowed.extend(env.steam_libraries.iter().cloned());
            allowed.extend(game.own.iter().filter_map(|p| p.parent().map(Path::to_path_buf)));
            let mut dirs: Vec<PathBuf> = located.prefix.iter().cloned().collect();
            dirs.extend(game.install_dir.clone().filter(|d| !env.steam_libraries.contains(d) && *d != env.home));
            let idle = || -> Result<(), String> {
                if let Some(id) = running.lock().iter().next().copied() {
                    let what = if id == game.id { game.game.name.clone() } else { "the game that is running".into() };
                    return Err(format!("Close {what} first: saves are never restored while a game runs."));
                }
                if let Some(name) = process_in(Path::new("/proc"), &dirs) {
                    return Err(format!(
                        "{} seems to be running ({name}). Close it first: saves are never restored while it runs.",
                        game.game.name
                    ));
                }
                Ok(())
            };
            let req = restore::Request {
                backup: &backup,
                folder: &ctx.folder,
                journal_dir: &ctx.journal_dir(),
                allowed,
                never: ctx.never(),
                idle: &idle,
                now: now(),
            };
            let result = restore::restore(&req, restore::Faults::default()).map_err(|e| e.to_string());
            let tidy = store::enforce(&ctx.folder, ctx.limits, result.as_ref().ok().and_then(|r| r.undo.as_deref()));
            send(Done::Restored { id: game.id, name: game.game.name.clone(), result, tidy });
            let view = look(&game, &env, the_list(ctx, list), &ctx.folder, true);
            send(Done::Looked { id: game.id, view });
        }
    }
}

fn totals(folder: &Path) -> Totals {
    let all = store::list_all(folder);
    Totals {
        bytes: all.iter().flatten().map(|b| b.size).sum(),
        backups: all.iter().map(Vec::len).sum(),
        games: all.len(),
    }
}

fn look(g: &GameInfo, env: &Env, m: Option<&Manifest>, folder: &Path, have_list: bool) -> View {
    let l = find::locate(g, env, m);
    let folders = l
        .found
        .roots
        .iter()
        .map(|(root, files)| Folder {
            path: root.clone(),
            files: files.len(),
            bytes: files.iter().filter_map(|f| std::fs::symlink_metadata(root.join(f)).ok()).map(|m| m.len()).sum(),
        })
        .collect();
    View {
        folders,
        backups: store::list_game(folder, &g.game),
        known: l.known,
        steam_cloud: l.steam_cloud,
        prefix: l.prefix,
        own_missing: l.own_missing,
        skipped: l.found.skipped.len(),
        have_list,
    }
}

/// Back up one game's saves.
pub fn back_up(g: &GameInfo, env: &Env, m: Option<&Manifest>, folder: &Path, kind: Kind, now: i64) -> Outcome {
    let l = find::locate(g, env, m);
    if l.found.file_count() == 0 {
        return Outcome::NoSaves { known: l.known };
    }
    let bytes: u64 = l
        .found
        .roots
        .iter()
        .flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)))
        .filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.len()))
        .sum();
    if let Some(free) = restore::free_space(folder)
        && free < bytes.saturating_add(KEEP_FREE)
    {
        return Outcome::Failed(format!(
            "not enough room in the backup folder ({} free, {} needed plus 1 GB kept free)",
            super::size_label(free),
            super::size_label(bytes)
        ));
    }
    let base = g.install_dir.as_deref();
    let plan = archive::Plan {
        game: g.game.clone(),
        kind,
        created: now,
        roots: l
            .found
            .roots
            .iter()
            .map(|(root, files)| archive::RootIn {
                path: root.clone(),
                portable: find::portable(root, l.prefix.as_deref(), base, &env.home),
                files: files.iter().cloned().collect(),
            })
            .collect(),
        skipped: l.found.skipped.iter().map(|p| format!("{} (a link)", p.display())).collect(),
    };
    let dir = store::game_dir(folder, &g.game);
    let newest = store::list_game(folder, &g.game).into_iter().find(|b| b.kind != Kind::BeforeRestore && !b.newer);
    let path = store::new_path(&dir, now);
    match archive::write(&path, &plan) {
        Ok(idx) => {
            if let Some(n) = newest
                && archive::read_index(&n.path).is_ok_and(|old| old.same_saves(&idx))
            {
                // Just made, the same as the newest: not kept.
                let _ = std::fs::remove_file(&path);
                return Outcome::Same;
            }
            Outcome::Made(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0))
        }
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// A process whose program or working folder is inside one of `dirs`, or whose WINEPREFIX is one
/// of them: its name.
pub fn process_in(proc_root: &Path, dirs: &[PathBuf]) -> Option<String> {
    if dirs.is_empty() {
        return None;
    }
    let me = std::process::id().to_string();
    let rd = std::fs::read_dir(proc_root).ok()?;
    for e in rd.flatten() {
        let name = e.file_name();
        let pid = name.to_string_lossy();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == me {
            continue;
        }
        let p = e.path();
        let inside = |link: &str| std::fs::read_link(p.join(link)).is_ok_and(|t| dirs.iter().any(|d| t.starts_with(d)));
        let prefix_env = std::fs::read(p.join("environ")).ok().is_some_and(|env| {
            crate::procfs::env_entries(&env).any(|(k, v)| {
                (k == b"WINEPREFIX" || k == b"STEAM_COMPAT_DATA_PATH")
                    && dirs.iter().any(|d| {
                        let v = Path::new(std::ffi::OsStr::from_bytes(v));
                        v.is_absolute() && v.components().count() > 2 && (v == d || d.starts_with(v))
                    })
            })
        });
        if inside("exe") || inside("cwd") || prefix_env {
            let comm = std::fs::read_to_string(p.join("comm")).unwrap_or_default();
            return Some(comm.trim().to_string()).filter(|s| !s.is_empty()).or(Some(format!("process {pid}")));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_process_in_the_games_folders_is_seen() {
        let t = tempfile::tempdir().unwrap();
        let proc_root = t.path().join("proc");
        let game = t.path().join("games/MadeUp");
        let pfx = t.path().join("pfx");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&pfx).unwrap();
        let p1 = proc_root.join("100");
        fs::create_dir_all(&p1).unwrap();
        std::os::unix::fs::symlink("/usr/bin/bash", p1.join("exe")).unwrap();
        std::os::unix::fs::symlink("/home", p1.join("cwd")).unwrap();
        fs::write(p1.join("comm"), "bash\n").unwrap();
        assert_eq!(process_in(&proc_root, &[game.clone(), pfx.clone()]), None);
        let p2 = proc_root.join("200");
        fs::create_dir_all(&p2).unwrap();
        std::os::unix::fs::symlink(game.join("game.x86_64"), p2.join("exe")).unwrap();
        fs::write(p2.join("comm"), "game.x86_64\n").unwrap();
        assert_eq!(process_in(&proc_root, &[game.clone()]).as_deref(), Some("game.x86_64"));
        let p3 = proc_root.join("300");
        fs::create_dir_all(&p3).unwrap();
        fs::write(p3.join("environ"), format!("A=1\0WINEPREFIX={}\0", pfx.display())).unwrap();
        fs::write(p3.join("comm"), "wineserver\n").unwrap();
        assert_eq!(process_in(&proc_root, &[pfx]).as_deref(), Some("wineserver"));
    }

    fn env_at(home: &Path) -> Env {
        Env {
            home: home.to_path_buf(),
            xdg_data: home.join(".local/share"),
            xdg_config: home.join(".config"),
            never: vec![home.join("backups")],
            ..Default::default()
        }
    }

    #[test]
    fn unchanged_saves_make_no_new_backup() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join("my-saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let g = GameInfo {
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 100), Outcome::Made(_)));
        assert_eq!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 200), Outcome::Same);
        fs::write(saves.join("a.sav"), b"two").unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 300), Outcome::Made(_)));
        assert_eq!(store::list_game(&folder, &g.game).len(), 2);
        let nothing = GameInfo { game: g.game.clone(), ..Default::default() };
        assert_eq!(back_up(&nothing, &env, None, &folder, Kind::Manual, 400), Outcome::NoSaves { known: false });
        // The game's files are as they were.
        assert_eq!(fs::read(saves.join("a.sav")).unwrap(), b"two");
    }
}
