//! Notices a game that was installed or removed in a Windows store app, without scanning all the
//! time and whoever opened the app.
//!
//! The kernel says when a file changes that names the store's games: the Windows folder's registry
//! (Wine saves it within 30 seconds of a change, as a new file put in the old one's place) and
//! Battle.net's own list. Then only that folder is read (a few ms), and only a different list of
//! games asks for a scan of the library. Without the kernel's notices the files' times are looked
//! at once a minute.
//!
//! What to watch is looked up when a scan begins, so that nothing is missed that changes while it
//! runs, and after it ([`Watch::look`]). The thread ends when there is
//! no store app; the next scan starts another.

use crate::client_launch::procs::ProcTable;
use crate::model::Source;
use crate::scan::ScanContext;
use crate::scan::wine_launchers::{self, Loading};
use parking_lot::Mutex;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::os::fd::{AsRawFd as _, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How long the files stay as they are before they are read: an installer writes several times.
const SETTLED: Duration = Duration::from_secs(2);
/// A list that couldn't be read (being written) is read again after this long, so many times.
const AGAIN: Duration = Duration::from_secs(5);
const TRIES: u32 = 3;
/// A game that still loads is looked at again after this long, then after twice as long and so on
/// ([`LOOSER`] times): when the store app is closed meanwhile, nothing need be written.
const LOADING: Duration = Duration::from_secs(20);
const LOOSER: u32 = 4;
/// How often the files' times are looked at without the kernel's notices.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// … and whether they still load.
type Games = BTreeMap<(Source, String), Loading>;

/// The waiting times (shorter in tests).
#[derive(Clone, Copy)]
struct Times {
    settled: Duration,
    again: Duration,
    loading: Duration,
    look_every: Duration,
}

#[derive(Default)]
struct State {
    /// A scan begins or is done: look up again what to watch.
    look: Option<ScanContext>,
    stop: bool,
    /// How often what to watch was looked up.
    #[cfg(test)]
    looks: usize,
}

/// The thread that watches, while it runs.
pub struct Watch {
    state: Arc<Mutex<State>>,
    wake: UnixStream,
    thread: std::thread::JoinHandle<()>,
}

impl Watch {
    /// Watch the store apps `ctx` finds. `changed` is called when one has other games than before.
    pub fn start(ctx: ScanContext, changed: impl Fn() + Send + 'static) -> std::io::Result<Watch> {
        let times = Times { settled: SETTLED, again: AGAIN, loading: LOADING, look_every: LOOK_EVERY };
        Watch::start_with(ctx, times, Notices::new(), changed)
    }

    fn start_with(
        ctx: ScanContext,
        times: Times,
        notices: Option<Notices>,
        changed: impl Fn() + Send + 'static,
    ) -> std::io::Result<Watch> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let state = Arc::new(Mutex::new(State { look: Some(ctx), ..Default::default() }));
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("store-watch".into())
            .spawn(move || run(&shared, &woken, times, notices, &changed))?;
        Ok(Watch { state, wake, thread })
    }

    /// A scan of the library begins or is done. False: there was no store app to watch, the thread ended.
    pub fn look(&self, ctx: ScanContext) -> bool {
        self.state.lock().look = Some(ctx);
        let _ = (&self.wake).write(&[1]);
        !self.thread.is_finished()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.state.lock().stop = true;
        let _ = (&self.wake).write(&[1]);
    }
}

/// A Windows folder with a store app.
struct Folder {
    path: PathBuf,
    /// The files that name its games.
    files: Vec<PathBuf>,
    /// Its games when it was last read.
    games: Games,
    /// Not read yet.
    new: bool,
    /// Read it then.
    due: Option<Instant>,
    failed: u32,
    /// How often a game was seen to load still, with nothing written meanwhile.
    loading: u32,
    /// The files' times, looked at when the kernel gives no notices for it.
    times: Option<Vec<Option<SystemTime>>>,
}

fn run(
    state: &Mutex<State>,
    woken: &UnixStream,
    times: Times,
    mut notices: Option<Notices>,
    changed: &(dyn Fn() + Send),
) {
    let mut folders: Vec<Folder> = vec![];
    let mut off: Vec<String> = vec![];
    loop {
        let next = {
            let mut s = state.lock();
            if s.stop {
                return;
            }
            s.look.take()
        };
        if let Some(ctx) = next {
            off.clone_from(&ctx.config.disabled_sources);
            folders = look_up(&ctx, folders);
            if folders.is_empty() {
                return;
            }
            // Watched first, then read: what is written in between is noticed.
            watch_files(&mut folders, notices.as_mut());
            for f in folders.iter_mut().filter(|f| f.new) {
                read_again(f, &off, times);
                f.new = false;
            }
            #[cfg(test)]
            {
                state.lock().looks += 1;
            }
        }
        let now = Instant::now();
        for f in &mut folders {
            if f.due.is_some_and(|t| t <= now) && read_again(f, &off, times) {
                log::info!("the games of the store app in {} changed", f.path.display());
                changed();
            }
        }
        let by_times = folders.iter().any(|f| f.times.is_some());
        let due = folders.iter().filter_map(|f| f.due).min();
        let look = by_times.then(|| now + times.look_every);
        wait(notices.as_ref(), woken, due.into_iter().chain(look).min());
        let touched = notices.as_ref().map(Notices::read).unwrap_or_default();
        for f in &mut folders {
            let by_time = f.times.as_ref().is_some_and(|t| *t != file_times(&f.files));
            if by_time {
                f.times = Some(file_times(&f.files));
            }
            if by_time || touched.iter().any(|t| t.is_for(&f.files)) {
                f.due = Some(Instant::now() + times.settled);
                f.failed = 0;
                f.loading = 0;
            }
        }
    }
}

/// The folders with a store app whose games Lodestar lists. One watched already keeps what was
/// read of it: a change the scan was too early for still shows.
fn look_up(ctx: &ScanContext, mut before: Vec<Folder>) -> Vec<Folder> {
    let off = &ctx.config.disabled_sources;
    let mut v = vec![];
    for p in crate::scan::winprefix::find_prefixes(ctx) {
        let apps: Vec<Source> = wine_launchers::launchers_in(&p.path)
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| !off.iter().any(|o| o == s.key()))
            .collect();
        if apps.is_empty() {
            continue;
        }
        super::set_up::found_in(&crate::scan::winprefix::compat_root(&p.path));
        if let Some(i) = before.iter().position(|f| f.path == p.path) {
            let mut f = before.swap_remove(i);
            // Those of a store switched off since don't count as gone when it is read again.
            f.games.retain(|(s, _), _| !off.iter().any(|o| o == s.key()));
            v.push(Folder { files: files_of(&p.path, &apps), ..f });
            continue;
        }
        v.push(Folder {
            files: files_of(&p.path, &apps),
            games: Games::new(),
            path: p.path,
            new: true,
            due: None,
            failed: 0,
            loading: 0,
            times: None,
        });
    }
    v
}

/// The files that name the games of `apps` in the Windows folder `prefix`.
fn files_of(prefix: &Path, apps: &[Source]) -> Vec<PathBuf> {
    let mut v = vec![];
    if apps.iter().any(|s| *s != Source::BattleNet) {
        v.push(prefix.join("system.reg"));
    }
    if apps.contains(&Source::HoYoPlay) {
        v.push(prefix.join("user.reg"));
    }
    if apps.contains(&Source::Riot) {
        v.extend(crate::scan::winprefix::win_to_unix(prefix, "C:\\ProgramData\\Riot Games\\RiotClientInstalls.json"));
    }
    if apps.contains(&Source::BattleNet) {
        v.extend(crate::scan::winprefix::win_to_unix(prefix, "C:\\ProgramData\\Battle.net\\Agent\\product.db"));
    }
    v
}

/// What reading a folder's games gave.
struct Read {
    games: Games,
    /// Some may still load: their store app is open.
    loading: bool,
    /// Battle.net's list couldn't be read: its games are those it `had`.
    failed: bool,
}

fn games_in(prefix: &Path, off: &[String], had: &Games) -> Read {
    let (mut found, errors) = wine_launchers::scan_prefix(prefix);
    let is_off = |s: Source| off.iter().any(|o| o == s.key());
    found.retain(|f| !is_off(f.source));
    let loading = wine_launchers::settle(prefix, &mut found, || ProcTable::real().list());
    let mut games: Games = found.into_iter().map(|f| ((f.source, f.id), f.loading)).collect();
    let failed = !errors.is_empty() && !is_off(Source::BattleNet);
    if failed {
        games.extend(had.iter().filter(|((s, _), _)| *s == Source::BattleNet).map(|(g, l)| (g.clone(), *l)));
    }
    Read { games, loading, failed }
}

/// Read `f`'s games again: did they change?
fn read_again(f: &mut Folder, off: &[String], times: Times) -> bool {
    let r = games_in(&f.path, off, &f.games);
    let mut waits = vec![];
    if r.failed {
        f.failed += 1;
        waits.extend((f.failed < TRIES).then_some(times.again));
    }
    if r.loading {
        waits.push(times.loading * 2u32.pow(f.loading.min(LOOSER)));
        f.loading += 1;
    }
    f.due = waits.into_iter().min().map(|w| Instant::now() + w);
    let other = r.games != f.games;
    f.games = r.games;
    other
}

fn file_times(files: &[PathBuf]) -> Vec<Option<SystemTime>> {
    files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect()
}

/// Ask the kernel about the folders of the files (a file put in another's place is a new file);
/// where it can't, go by the files' times.
fn watch_files(folders: &mut [Folder], mut notices: Option<&mut Notices>) {
    if let Some(n) = notices.as_mut() {
        let dirs: BTreeSet<&Path> = folders.iter().flat_map(|f| &f.files).filter_map(|f| f.parent()).collect();
        n.only(&dirs);
    }
    for f in folders {
        let all = notices.as_ref().is_some_and(|n| f.files.iter().filter_map(|x| x.parent()).all(|d| n.has(d)));
        match (all, &f.times) {
            (true, _) => f.times = None,
            (false, None) => {
                log::warn!("no notices for {}: looking once a minute", f.path.display());
                f.times = Some(file_times(&f.files));
            }
            (false, Some(_)) => {}
        }
    }
}

/// Until the kernel or [`Watch`] says something, or `until`.
fn wait(notices: Option<&Notices>, woken: &UnixStream, until: Option<Instant>) {
    let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // A negative descriptor is left out by poll.
    let mut fds = [fd(notices.map_or(-1, |n| n.fd.as_raw_fd())), fd(woken.as_raw_fd())];
    let ms = until
        .map_or(-1, |t| i32::try_from(t.saturating_duration_since(Instant::now()).as_millis() + 1).unwrap_or(i32::MAX));
    // SAFETY: two pollfds that outlive the call.
    unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
    read_all(woken.as_raw_fd());
}

/// Everything there is to read from a non-blocking descriptor.
fn read_all(fd: RawFd) -> Vec<u8> {
    let mut out = vec![];
    let mut buf = [0u8; 4096];
    loop {
        // SAFETY: reads into a buffer of that size.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        match usize::try_from(n) {
            Ok(n) if n > 0 => out.extend_from_slice(&buf[..n]),
            _ => return out,
        }
    }
}

/// The kernel's notices (inotify) about some folders.
struct Notices {
    fd: OwnedFd,
    dirs: Vec<(i32, PathBuf)>,
}

/// Something the kernel said.
#[derive(Debug, PartialEq, Eq)]
enum Touched {
    File(PathBuf),
    /// There was more than it could keep: anything may have changed.
    Anything,
}

impl Touched {
    fn is_for(&self, files: &[PathBuf]) -> bool {
        match self {
            Touched::File(p) => files.contains(p),
            Touched::Anything => true,
        }
    }
}

impl Notices {
    fn new() -> Option<Notices> {
        use std::os::fd::FromRawFd as _;
        // SAFETY: a new descriptor, owned by the value made from it.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        // SAFETY: checked to be a descriptor nobody else has.
        (fd >= 0).then(|| Notices { fd: unsafe { OwnedFd::from_raw_fd(fd) }, dirs: vec![] })
    }

    /// Watch exactly `dirs`.
    fn only(&mut self, dirs: &BTreeSet<&Path>) {
        let fd = self.fd.as_raw_fd();
        self.dirs.retain(|(wd, d)| {
            let keep = dirs.contains(d.as_path());
            if !keep {
                // SAFETY: takes numbers only.
                unsafe { libc::inotify_rm_watch(fd, *wd) };
            }
            keep
        });
        for d in dirs {
            use std::os::unix::ffi::OsStrExt as _;
            let Ok(p) = std::ffi::CString::new(d.as_os_str().as_bytes()) else { continue };
            let what = libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_ONLYDIR;
            // SAFETY: a valid path for the call. A folder watched already gives its number again;
            // one that was replaced a new one.
            let wd = unsafe { libc::inotify_add_watch(fd, p.as_ptr(), what) };
            self.dirs.retain(|(_, x)| x != d);
            if wd >= 0 {
                self.dirs.push((wd, d.to_path_buf()));
            }
        }
    }

    fn has(&self, dir: &Path) -> bool {
        self.dirs.iter().any(|(_, d)| d == dir)
    }

    fn read(&self) -> Vec<Touched> {
        let mut v = vec![];
        for (wd, mask, name) in events(&read_all(self.fd.as_raw_fd())) {
            let t = if mask & libc::IN_Q_OVERFLOW != 0 {
                Touched::Anything
            } else {
                match self.dirs.iter().find(|(w, _)| *w == wd) {
                    Some((_, d)) if !name.is_empty() => Touched::File(d.join(name)),
                    _ => continue,
                }
            };
            if !v.contains(&t) {
                v.push(t);
            }
        }
        v
    }
}

/// The kernel's `inotify_event`s: which folder, what, and the file's name.
fn events(mut b: &[u8]) -> Vec<(i32, u32, std::ffi::OsString)> {
    use std::os::unix::ffi::OsStringExt as _;
    const HEAD: usize = 16;
    let mut v = vec![];
    while b.len() >= HEAD {
        let n = |i: usize| <[u8; 4]>::try_from(&b[i..i + 4]).unwrap_or_default();
        let (wd, mask, len) = (i32::from_ne_bytes(n(0)), u32::from_ne_bytes(n(4)), u32::from_ne_bytes(n(12)) as usize);
        let Some(name) = b.get(HEAD..HEAD + len) else { break };
        let name: Vec<u8> = name.iter().copied().take_while(|c| *c != 0).collect();
        v.push((wd, mask, std::ffi::OsString::from_vec(name)));
        b = &b[HEAD + len..];
    }
    v
}

#[cfg(test)]
mod tests;
