//! Setting up a store's own Windows app in a Windows folder of its own: the folder, the store's
//! installer in it, and the way back.
//!
//! The installer shows its own window, and so does the app after it, where the player signs in:
//! Lodestar sees nothing of that. Until the app is there, the folder holds [`BUSY`] (with the
//! installer in it), so what a set-up cut off by a power cut left can be told from a folder in
//! use. Anything that stops the set-up takes back all it made, or says what is left.

use super::installer::{Installer, Trouble};
use crate::art::net::Net;
use crate::authenticode;
use crate::client_launch::procs::{Proc, ProcTable, dir_forms, image_under, main_procs};
use crate::client_launch::{client_name, default_main};
use crate::launch::{itch, scope};
use crate::model::{LaunchSpec, Source};
use crate::scan::wine_launchers;
use crate::scan::winprefix::{self, Prefix, Runner};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// In the folder while it is being set up for the first time.
const BUSY: &str = ".lodestar-setup";
/// In one that is set up, while its installer runs again. Never the same name: what [`BUSY`] is
/// left in may be cleared away.
const AGAIN: &str = ".lodestar-again";
/// In either: held while a Lodestar is at work there. Becomes [`DONE`] when the app is there.
const HOLD: &str = "hold";
const DONE: &str = "done";
/// In a folder that Lodestar set up: a [`Record`].
const RECORD: &str = "lodestar-store.json";

/// What Lodestar knows about a store app it set up. It lies in the app's folder, so it goes
/// wherever the folder goes, and no other folder can be taken for one of Lodestar's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// [`client_name`] of the store.
    pub store: String,
    /// The Proton it was set up with. It stays with it: a new one may not suit the app.
    pub proton: PathBuf,
}

impl Record {
    /// The one of the app in `folder`, if Lodestar set it up.
    pub fn of(folder: &Path) -> Option<Record> {
        serde_json::from_slice(&std::fs::read(folder.join(RECORD)).ok()?).ok()
    }
}

/// How far it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Bytes loaded so far.
    Installer(u64),
    Checking,
    Folder,
    /// The installer's own window is open.
    Window,
}

/// Why there is no store app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Installer(Trouble),
    /// The folder is there already, and isn't one left by a set-up.
    Taken,
    /// It is being set up already, or (set up again) the app is open.
    InUse,
    /// The folder couldn't be made or written.
    Disk,
    /// Proton couldn't make its Windows folder, or couldn't be started.
    Proton,
    /// The installer ended before the app was there.
    Closed,
}

impl Stop {
    pub const CANCELLED: Stop = Stop::Installer(Trouble::Cancelled);
}

/// A set-up that came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub why: Stop,
    /// What Lodestar made and couldn't take back.
    pub left: Option<PathBuf>,
}

/// How long to wait for what.
#[derive(Clone, Copy)]
struct Times {
    look: Duration,
    /// umu loads its runtime first, which can take long; the player can cancel.
    folder: Duration,
    /// No installer and no app for this long: it was closed.
    closed: Duration,
    /// The same while other programs in the folder go on: helpers of the store may stay for good.
    helpers: Duration,
    /// The app is there and the installer over, but such programs go on.
    settle: Duration,
    /// After asking programs to end, and again after ending them.
    end: Duration,
}

const TIMES: Times = Times {
    look: Duration::from_millis(500),
    folder: Duration::from_secs(30 * 60),
    closed: Duration::from_secs(20),
    helpers: Duration::from_secs(10 * 60),
    settle: Duration::from_secs(60),
    end: Duration::from_secs(5),
};

/// One set-up. Waits for downloads and programs: not on the UI thread.
pub struct SetUp<'a> {
    pub installer: &'a Installer,
    /// The app's own folder.
    pub folder: PathBuf,
    /// The folder of the Proton it runs with.
    pub proton: PathBuf,
    /// The player's language, as in `LANG`.
    pub lang: String,
    /// Run the installer once more in a folder that is set up: nothing in it is taken away.
    pub again: bool,
}

/// What a set-up made: the folders on the way, and the hold on its own.
struct Made {
    above: Vec<PathBuf>,
    /// All in the folder is from this set-up. Else it stays, whatever happens: the player may
    /// have games in it.
    fresh: bool,
    _hold: std::fs::File,
}

/// `folder` may be used for a new store app: nothing is in it, or only what a set-up left that
/// never got as far as the app.
fn unused(folder: &Path) -> bool {
    let is_dir = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_dir());
    let there = |p: PathBuf| p.symlink_metadata().is_ok();
    let empty = || std::fs::read_dir(folder).is_ok_and(|mut d| d.next().is_none());
    let left = || is_dir(&folder.join(BUSY)) && !there(folder.join(RECORD)) && !there(folder.join(BUSY).join(DONE));
    folder.symlink_metadata().is_err() || is_dir(folder) && (empty() || left())
}

/// A store app was found in `folder`. If Lodestar was closed while its installer ran, nobody saw
/// it finish: from now on nothing there is cleared away for a new set-up.
pub fn found_in(folder: &Path) {
    let busy = folder.join(BUSY);
    if !busy.is_dir() || busy.join(DONE).exists() {
        return;
    }
    // (Not while one is at work, which sees it by itself.)
    let free = std::fs::File::open(busy.join(HOLD)).map_or(true, |f| f.try_lock().is_ok());
    if free && let Err(e) = std::fs::File::create(busy.join(DONE)) {
        log::warn!("store set-up: {}: {e}", folder.display());
    }
}

/// Where a store app is set up: `~/Games/Lodestar/Battle.net`, or "Battle.net 2" where that is
/// something else. One that a set-up left unfinished is used again.
pub fn folder_for(base: &Path, name: &str) -> PathBuf {
    let numbered = (2..).map(|n| base.join(format!("{name} {n}")));
    std::iter::once(base.join(name)).chain(numbered).find(|p| unused(p)).unwrap_or_else(|| base.join(name))
}

/// What a store app that Lodestar set up is started with, each time. Nothing for another
/// launcher's: those start as they always did. `overrides`: the `WINEDLLOVERRIDES` of the game it
/// is started for, which stay.
pub fn env_of(prefix: &Path, overrides: Option<&str>) -> Vec<(String, String)> {
    let mut v = Record::of(&winprefix::compat_root(prefix)).map(|r| env(&r.store)).unwrap_or_default();
    if let Some((_, own)) = v.iter_mut().find(|(k, _)| k == OVERRIDES)
        && let Some(o) = overrides.filter(|o| !o.trim().is_empty())
    {
        *own = format!("{o};{own}");
    }
    v
}

const OVERRIDES: &str = "WINEDLLOVERRIDES";

fn env(store: &str) -> Vec<(String, String)> {
    let mut v = vec![
        // Proton builds made for games outside Steam know what each store's app needs.
        ("STORE", store),
        // No entries in the desktop's menu: they would be found as games of their own.
        (OVERRIDES, "winemenubuilder.exe=d"),
    ];
    if store != "rockstar" {
        // The same builds switch this on for these stores; Valve's knows it, but not STORE.
        v.push(("WINE_SIMULATE_WRITECOPY", "1"));
    }
    v.into_iter().map(|(k, x)| (k.to_string(), x.to_string())).collect()
}

/// What the store's installer is given, so that it asks for as little as it can.
fn args(store: Source, lang: &str) -> Vec<String> {
    match store {
        Source::BattleNet => {
            vec![r"--installpath=C:\Program Files (x86)\Battle.net".into(), format!("--lang={}", blizzards(lang))]
        }
        Source::Ea | Source::Ubisoft => vec!["/S".into()],
        _ => vec![],
    }
}

/// Blizzard's name for the language in `LANG` ("de_AT.UTF-8": "deDE").
fn blizzards(lang: &str) -> &'static str {
    let lang = lang.split(['.', '@']).next().unwrap_or("");
    let (l, country) = lang.split_once('_').unwrap_or((lang, ""));
    match (l, country) {
        ("de", _) => "deDE",
        ("es", "" | "ES") => "esES",
        ("es", _) => "esMX",
        ("fr", _) => "frFR",
        ("it", _) => "itIT",
        ("ja", _) => "jaJP",
        ("ko", _) => "koKR",
        ("pl", _) => "plPL",
        ("pt", "PT") => "ptPT",
        ("pt", _) => "ptBR",
        ("ru", _) => "ruRU",
        ("th", _) => "thTH",
        ("tr", _) => "trTR",
        ("zh", "TW" | "HK") => "zhTW",
        ("zh", _) => "zhCN",
        _ => "enUS",
    }
}

impl SetUp<'_> {
    /// Do it, and say where the app's program is. `now`: unix seconds.
    pub fn run(
        &self,
        net: &Arc<dyn Net>,
        now: i64,
        cancel: &AtomicBool,
        step: &mut dyn FnMut(Step),
    ) -> Result<PathBuf, Ended> {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        self.run_with(net, now, cancel, step, winprefix::find_umu(&home), TIMES)
    }

    fn run_with(
        &self,
        net: &Arc<dyn Net>,
        now: i64,
        cancel: &AtomicBool,
        step: &mut dyn FnMut(Step),
        umu: Option<String>,
        times: Times,
    ) -> Result<PathBuf, Ended> {
        let real = SetUp { folder: real(&self.folder), proton: self.proton.clone(), lang: self.lang.clone(), ..*self };
        real.go(net, now, cancel, step, umu, times).inspect_err(|e| {
            log::warn!("store set-up: {:?} stopped: {e:?}", self.installer.store);
        })
    }

    fn go(
        &self,
        net: &Arc<dyn Net>,
        now: i64,
        cancel: &AtomicBool,
        step: &mut dyn FnMut(Step),
        umu: Option<String>,
        times: Times,
    ) -> Result<PathBuf, Ended> {
        let made = self.begin(times)?;
        let done = match self.app().filter(|_| !self.again) {
            // The set-up before this one got that far.
            Some(exe) => Ok(exe),
            None => self.steps(net, now, cancel, step, umu, times),
        };
        let exe = done.map_err(|why| Ended { why, left: self.take_back(&made, times) })?;
        // From here on it is the player's, who may be signing in already: nothing goes any more.
        self.keep().map_err(|why| Ended { why, left: made.fresh.then(|| self.folder.clone()) })?;
        Ok(exe)
    }

    fn busy(&self) -> PathBuf {
        self.folder.join(if self.again { AGAIN } else { BUSY })
    }

    /// The store app's program, once it is there.
    fn app(&self) -> Option<PathBuf> {
        let prefix = winprefix::prefix_in(&self.folder)?;
        let apps = wine_launchers::launchers_in(&prefix);
        apps.into_iter().find(|(s, _)| *s == self.installer.store).map(|(_, exe)| exe)
    }

    /// Make the folder, or take over one of our own; and hold it.
    fn begin(&self, times: Times) -> Result<Made, Ended> {
        let stop = |why| Ended { why, left: None };
        let made = self.folders().map_err(stop)?;
        let hold = match std::fs::File::create(self.busy().join(HOLD)) {
            Ok(f) => f,
            Err(e) => {
                // (Only empty ones go.)
                let _ = std::fs::remove_dir(self.busy());
                made.iter().rev().for_each(|d| drop(std::fs::remove_dir(d)));
                return Err(stop(disk(e)));
            }
        };
        // Another one is at work: all here is its own.
        hold.try_lock().map_err(|_| stop(Stop::InUse))?;
        let fresh = !self.again && self.app().is_none();
        if fresh && made.is_empty() {
            log::info!("store set-up: beginning anew in {}", self.folder.display());
            let left = |why| Ended { why, left: Some(self.folder.clone()) };
            if !self.end(times, &|_| true) {
                return Err(left(Stop::InUse));
            }
            self.clear().map_err(|e| left(disk(e)))?;
        }
        Ok(Made { above: made, fresh, _hold: hold })
    }

    /// The folders made for this, the outermost first. None are new: it was there, and is ours.
    fn folders(&self) -> Result<Vec<PathBuf>, Stop> {
        use std::os::unix::fs::DirBuilderExt;
        if self.again {
            let ours = Record::of(&self.folder).is_some_and(|r| Some(&*r.store) == client_name(self.installer.store));
            if !ours {
                return Err(Stop::Taken);
            }
            if !self.inside(&ProcTable::real().list()).is_empty() {
                return Err(Stop::InUse);
            }
        } else if !unused(&self.folder) {
            // One whose record couldn't be written gets it now.
            let done = self.busy().join(DONE).is_file() && self.folder.join(RECORD).symlink_metadata().is_err();
            return if done && self.app().is_some() { Ok(vec![]) } else { Err(Stop::Taken) };
        }
        let busy = self.busy();
        let mut new: Vec<&Path> = busy.ancestors().take_while(|p| p.symlink_metadata().is_err()).collect();
        new.reverse();
        let mut made: Vec<PathBuf> = vec![];
        for d in new {
            // (The installer's place is the player's alone.)
            let mode = if d == busy { 0o700 } else { 0o777 };
            if let Err(e) = std::fs::DirBuilder::new().mode(mode).create(d) {
                made.iter().rev().for_each(|d| drop(std::fs::remove_dir(d)));
                return Err(disk(e));
            }
            made.push(d.to_path_buf());
        }
        made.retain(|d| *d != busy);
        Ok(made)
    }

    /// Remove all that is in the folder but [`BUSY`], by which it can be told what it is. Links
    /// in it, such as Windows' drive Z: for the whole PC, are removed, never followed.
    fn clear(&self) -> std::io::Result<()> {
        for e in std::fs::read_dir(&self.folder)? {
            let e = e?;
            if e.file_name() == BUSY {
                continue;
            }
            if e.file_type()?.is_dir() {
                std::fs::remove_dir_all(e.path())?;
            } else {
                std::fs::remove_file(e.path())?;
            }
        }
        Ok(())
    }

    fn steps(
        &self,
        net: &Arc<dyn Net>,
        now: i64,
        cancel: &AtomicBool,
        step: &mut dyn FnMut(Step),
        umu: Option<String>,
        times: Times,
    ) -> Result<PathBuf, Stop> {
        step(Step::Installer(0));
        let mut progress = |n| step(Step::Installer(n));
        let setup = self.installer.fetch(net, &self.busy(), now, cancel, &mut progress).map_err(Stop::Installer)?;
        if winprefix::prefix_in(&self.folder).is_none_or(|p| !itch::complete(&p)) {
            step(Step::Folder);
            self.make_prefix(cancel, umu.clone(), times)?;
        }
        step(Step::Checking);
        // Once more, right before it runs: it lay on the disk meanwhile.
        authenticode::check(&setup, &self.installer.signed_by, now).map_err(|_| Stop::Installer(Trouble::NotTheirs))?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::CANCELLED);
        }
        step(Step::Window);
        self.install(&setup, cancel, umu, times)
    }

    fn spec(&self, exe: &Path, umu: Option<String>) -> LaunchSpec {
        let prefix = Prefix {
            path: self.folder.clone(),
            origin: String::new(),
            runner: Runner::Proton { path: self.proton.clone() },
        };
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let args = args(self.installer.store, &self.lang);
        winprefix::run_in_prefix_with(&prefix, exe, &args, umu, None, &home)
    }

    fn start(&self, mut cmd: Command) -> Result<Started, Stop> {
        use std::os::unix::process::CommandExt;
        cmd.envs(env(client_name(self.installer.store).unwrap_or("")))
            // (These windows were only ever tried through X.)
            .env("PROTON_ENABLE_WAYLAND", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let name = format!("{} set-up", self.installer.store.display());
        let child = scope::spawn(cmd, &scope::Scope::new(scope::Kind::Store, &name));
        child.map(Started).map_err(|e| {
            log::warn!("store set-up: Proton couldn't be started: {e}");
            Stop::Proton
        })
    }

    /// The Windows folder, without the installer yet and without a window.
    fn make_prefix(&self, cancel: &AtomicBool, umu: Option<String>, times: Times) -> Result<(), Stop> {
        let spec = self.spec(Path::new("/"), umu);
        let (script, env, _) = itch::prefix_script(&spec).ok_or(Stop::Proton)?;
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script).envs(env);
        let mut child = self.start(cmd)?;
        let t0 = Instant::now();
        while !child.ended() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::CANCELLED);
            }
            if t0.elapsed() > times.folder {
                return Err(Stop::Proton);
            }
            std::thread::sleep(times.look);
        }
        // (umu may say it failed though all is there.)
        if itch::complete(&self.folder) { Ok(()) } else { Err(Stop::Proton) }
    }

    /// Run the installer until the app is there.
    fn install(&self, setup: &Path, cancel: &AtomicBool, umu: Option<String>, times: Times) -> Result<PathBuf, Stop> {
        let LaunchSpec::Command { program, args, cwd, env } = self.spec(setup, umu) else { return Err(Stop::Proton) };
        let mut cmd = Command::new(program);
        cmd.args(args).envs(env);
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        let mut child = self.start(cmd)?;
        let table = ProcTable::real();
        let mains: Vec<String> =
            default_main(client_name(self.installer.store).unwrap_or("")).iter().map(|m| m.to_string()).collect();
        // The installer has been seen, or what started it is over.
        let mut began = false;
        // Since when it is gone: with the app there, and without.
        let (mut there, mut gone): (Option<Instant>, Option<Instant>) = (None, None);
        loop {
            let ended = child.ended();
            let procs = table.list();
            let inside = self.inside(&procs);
            let runs = inside.iter().any(|p| is_setup(p));
            began |= runs || ended;
            let app = self.app();
            let more = inside.iter().any(|p| works(p) && !app.as_ref().is_some_and(|a| self.is_its(p, a)));
            let long = |since: &mut Option<Instant>, most| since.get_or_insert_with(Instant::now).elapsed() > most;
            match app {
                // Some installers stay until the app they opened is closed.
                Some(exe) if !main_procs(&procs, &self.folder, &mains).is_empty() => return Ok(exe),
                Some(exe) if began && !runs => {
                    if !more || long(&mut there, times.settle) {
                        return Ok(exe);
                    }
                }
                None if began && !runs => {
                    if long(&mut gone, if more { times.helpers } else { times.closed }) {
                        return Err(Stop::Closed);
                    }
                }
                _ => (there, gone) = (None, None),
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::CANCELLED);
            }
            std::thread::sleep(times.look);
        }
    }

    /// `p` is the store app at `exe`, or one of its helpers beside it.
    fn is_its(&self, p: &Proc, exe: &Path) -> bool {
        let dirs = exe.parent().map(|d| dir_forms(&self.folder, d)).unwrap_or_default();
        p.image().is_some_and(|i| image_under(&i, &dirs))
    }

    /// It is done: from now on the folder is the player's.
    fn keep(&self) -> Result<(), Stop> {
        let busy = self.busy();
        // (First, and without needing room: nobody clears it away now, even if the rest fails.)
        std::fs::rename(busy.join(HOLD), busy.join(DONE)).map_err(disk)?;
        let store = client_name(self.installer.store).unwrap_or("").to_string();
        let text = serde_json::to_vec_pretty(&Record { store, proton: self.proton.clone() }).map_err(|_| Stop::Disk)?;
        let part = busy.join("record");
        let write = || {
            std::fs::write(&part, text)?;
            std::fs::File::open(&part)?.sync_all()?;
            std::fs::rename(&part, self.folder.join(RECORD))?;
            std::fs::File::open(&self.folder)?.sync_all()
        };
        write().map_err(disk)?;
        for b in [BUSY, AGAIN] {
            let _ = std::fs::remove_dir_all(self.folder.join(b));
        }
        Ok(())
    }

    /// Everything as it was before. What couldn't be taken back, else None.
    fn take_back(&self, made: &Made, times: Times) -> Option<PathBuf> {
        if !made.fresh {
            // The installer goes; the app stays, open or not.
            let app = self.app();
            self.end(times, &|p| works(p) && !app.as_ref().is_some_and(|a| self.is_its(p, a)));
            let _ = std::fs::remove_dir_all(self.busy());
            return None;
        }
        if self.end(times, &|_| true) {
            let all = self.clear().and_then(|()| std::fs::remove_dir_all(self.busy()));
            // (What tells whose it is goes last, so that a later set-up can go on with the rest.)
            if let Err(e) = all.and_then(|()| std::fs::remove_dir(&self.folder)) {
                log::warn!("store set-up: {} couldn't be removed: {e}", self.folder.display());
            }
        }
        for d in made.above.iter().rev().filter(|d| **d != self.folder) {
            // (Only an empty one.)
            let _ = std::fs::remove_dir(d);
        }
        self.folder.symlink_metadata().is_ok().then(|| self.folder.clone())
    }

    /// The programs in this folder: all of them began with this set-up.
    fn inside<'p>(&self, procs: &'p [Proc]) -> Vec<&'p Proc> {
        let me = std::process::id() as i32;
        procs.iter().filter(|p| p.pid != me && p.in_prefix(&self.folder)).collect()
    }

    /// End the programs in the folder that `which` names; whether none is left.
    fn end(&self, times: Times, which: &dyn Fn(&Proc) -> bool) -> bool {
        let table = ProcTable::real();
        for signal in [libc::SIGTERM, libc::SIGKILL] {
            let t0 = Instant::now();
            // (Again each time: one may start another while it ends.)
            loop {
                let procs = table.list();
                let inside: Vec<&Proc> = self.inside(&procs).into_iter().filter(|p| which(p)).collect();
                if inside.is_empty() {
                    return true;
                }
                for p in inside.iter().filter(|p| table.alive(p.pid, p.start)) {
                    // SAFETY: sends a signal, nothing else.
                    unsafe { libc::kill(p.pid, signal) };
                }
                if t0.elapsed() > times.end {
                    break;
                }
                std::thread::sleep(times.look.min(Duration::from_millis(200)));
            }
        }
        false
    }
}

/// `p` with the links on the way to it followed: umu does the same, and programs are found by
/// this name. The folder itself stays as it is named.
fn real(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(up), Some(name)) => std::fs::canonicalize(up).unwrap_or_else(|_| real(up)).join(name),
        _ => p.to_path_buf(),
    }
}

/// What was started for a set-up, waited for so that nothing dead stays behind.
struct Started(Child);

impl Started {
    fn ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        if self.ended() {
            return;
        }
        // It may live as long as the app does.
        let pid = self.0.id() as i32;
        std::thread::spawn(move || {
            // SAFETY: waits for this process's own child, which nothing else waits for any more.
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
        });
    }
}

/// The store's installer, by its place: Wine may name that by any of its drives.
fn is_setup(p: &Proc) -> bool {
    p.image().is_some_and(|i| [BUSY, AGAIN].iter().any(|b| i.ends_with(&format!("/{b}/setup.exe"))))
}

/// A Windows program that may still be setting something up: not one of Windows' own that stay
/// around, nor what Proton is started with.
fn works(p: &Proc) -> bool {
    let Some(i) = p.image() else { return false };
    let windows = ["c:/windows/system32/", "c:/windows/syswow64/", "c:/windows/explorer.exe"];
    let own = i.starts_with("c:/") && (i.ends_with("/msiexec.exe") || !windows.iter().any(|w| i.starts_with(w)));
    own || is_setup(p)
}

fn disk(e: std::io::Error) -> Stop {
    log::warn!("store set-up: {e}");
    Stop::Disk
}

#[cfg(test)]
mod tests;
