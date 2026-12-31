//! Notices a game that was installed or removed in a Windows store app, without scanning all the
//! time and whoever opened the app.
//!
//! The kernel says when a file changes that names the store's games: the Windows folder's registry
//! (Wine saves it within 30 seconds of a change, as a new file put in the old one's place) and
//! Battle.net's own list. Then only that folder is read (a few ms), and only a different list of
//! games asks for a scan of the library. Without the kernel's notices the files' times are looked
//! at once a minute.
//!
//! While a store app loads a game, and only then, how far that is is looked at every two seconds
//! ([`super::download`]), and less while a game is played.
//!
//! What to watch is looked up when a scan begins, so that nothing is missed that changes while it
//! runs, and after it ([`Watch::look`]). The thread ends when there is
//! no store app; the next scan starts another.

use crate::client_launch::procs::same_prefix;
use crate::client_launch::procs::{Proc, ProcTable};
use crate::model::Source;
use crate::scan::ScanContext;
use crate::scan::wine_launchers::{self, Found, Loading, PrefixData, ea};
use crate::stores::download::{Download, Reader};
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
/// How often a download is looked at while its store app is open, and while a game is played.
const FOLLOW: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(15)];

/// … and whether they still load.
type Games = BTreeMap<(Source, String), Loading>;

/// The processes that run now (made up in tests).
type Procs = dyn Fn() -> Vec<Proc> + Send;

/// The waiting times (shorter in tests).
#[derive(Clone, Copy)]
struct Times {
    settled: Duration,
    again: Duration,
    loading: Duration,
    look_every: Duration,
    /// How often a download is looked at, and while a game is played.
    follow: [Duration; 2],
}

/// What the watching noticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// A store app has other games than before.
    Games,
    /// A download goes on, was paused or stopped. (How far one is, is asked for: [`Watch::download`].)
    Download,
}

/// The download of a game: in which Windows folder, whose, and its id there.
type Downloads = BTreeMap<(PathBuf, Source, String), Download>;

#[derive(Default)]
struct State {
    /// A scan begins or is done: look up again what to watch.
    look: Option<ScanContext>,
    stop: bool,
    /// Look now whether the downloads that stopped go on.
    again: bool,
    /// A game is played.
    playing: bool,
    downloads: Downloads,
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
    /// Watch the store apps `ctx` finds.
    pub fn start(ctx: ScanContext, changed: impl Fn(News) + Send + 'static) -> std::io::Result<Watch> {
        let times = Times { settled: SETTLED, again: AGAIN, loading: LOADING, look_every: LOOK_EVERY, follow: FOLLOW };
        Watch::start_with(ctx, times, Notices::new(), || ProcTable::real().list(), changed)
    }

    fn start_with(
        ctx: ScanContext,
        times: Times,
        notices: Option<Notices>,
        procs: impl Fn() -> Vec<Proc> + Send + 'static,
        changed: impl Fn(News) + Send + 'static,
    ) -> std::io::Result<Watch> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let state = Arc::new(Mutex::new(State { look: Some(ctx), ..Default::default() }));
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("store-watch".into())
            .spawn(move || run(&shared, &woken, times, notices, &procs, &changed))?;
        Ok(Watch { state, wake, thread })
    }

    /// A scan of the library begins or is done. False: there was no store app to watch, the thread ended.
    pub fn look(&self, ctx: ScanContext) -> bool {
        self.state.lock().look = Some(ctx);
        let _ = (&self.wake).write(&[1]);
        !self.thread.is_finished()
    }

    /// How far the game `id` of `store` in the Windows folder `prefix` is. None: not known (yet).
    #[allow(dead_code)] // The page that shows it comes next.
    pub fn download(&self, prefix: &Path, store: Source, id: &str) -> Option<Download> {
        let s = self.state.lock();
        let is = |(p, s, i): &(PathBuf, Source, String)| *s == store && i == id && same_prefix(p, prefix);
        s.downloads.iter().find(|(k, _)| is(k)).map(|(_, d)| d.clone())
    }

    /// Somebody looks at a download: one that stopped may go on.
    pub fn look_again(&self) {
        self.state.lock().again = true;
        let _ = (&self.wake).write(&[1]);
    }

    /// Whether a game is played: downloads are looked at less then.
    pub fn set_playing(&self, playing: bool) {
        self.state.lock().playing = playing;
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
    /// A folder where everything that comes or goes tells of its games.
    dir: Option<PathBuf>,
    /// The games that load.
    follows: Vec<Follow>,
    /// Look at them then. None: no app of theirs is open.
    follow: Option<Instant>,
    /// Whether these are open was looked at then.
    asked: Instant,
    /// Its games when it was last read.
    games: Games,
    /// Not read yet.
    new: bool,
    /// Read it then.
    due: Option<Instant>,
    /// Written to since, and not read yet.
    touched: Option<Instant>,
    failed: u32,
    /// How often a game was seen to load still, with nothing written meanwhile.
    loading: u32,
    /// The files' times, looked at when the kernel gives no notices for it.
    times: Option<Vec<Option<SystemTime>>>,
}

/// A game that loads.
struct Follow {
    store: Source,
    id: String,
    reader: Reader,
    open: bool,
}

fn run(
    state: &Mutex<State>,
    woken: &UnixStream,
    times: Times,
    mut notices: Option<Notices>,
    procs: &Procs,
    changed: &(dyn Fn(News) + Send),
) {
    let mut folders: Vec<Folder> = vec![];
    let mut off: Vec<String> = vec![];
    loop {
        let (next, again, playing) = {
            let mut s = state.lock();
            if s.stop {
                return;
            }
            (s.look.take(), std::mem::take(&mut s.again), s.playing)
        };
        let mut news = false;
        if let Some(ctx) = next {
            off.clone_from(&ctx.config.disabled_sources);
            folders = look_up(&ctx, folders);
            news = true;
            if folders.is_empty() {
                return;
            }
            // Watched first, then read: what is written in between is noticed.
            watch_files(&mut folders, notices.as_mut());
            for f in folders.iter_mut().filter(|f| f.new) {
                read_again(f, &off, times, procs);
                f.new = false;
            }
            #[cfg(test)]
            {
                state.lock().looks += 1;
            }
        }
        let now = Instant::now();
        for f in &mut folders {
            let stopped = again && f.follow.is_none() && !f.follows.is_empty();
            if stopped || f.due.is_some_and(|t| t <= now) {
                if read_again(f, &off, times, procs) {
                    log::info!("the games of the store app in {} changed", f.path.display());
                    changed(News::Games);
                }
                news = true;
            }
            if f.follow.is_some_and(|t| t <= now) {
                follow(f, times, playing, procs);
                news = true;
            }
        }
        if news && publish(state, &folders) {
            changed(News::Download);
        }
        let by_times = folders.iter().any(|f| f.times.is_some());
        let due = folders.iter().flat_map(|f| [f.due, f.follow]).flatten().min();
        let look = by_times.then(|| now + times.look_every);
        wait(notices.as_ref(), woken, due.into_iter().chain(look).min());
        let touched = notices.as_ref().map(Notices::read).unwrap_or_default();
        if folders.iter().any(|f| f.dir.as_ref().is_some_and(|d| touched.contains(&Touched::File(d.clone())))) {
            // It was made: what comes in it counts from now on.
            watch_files(&mut folders, notices.as_mut());
        }
        for f in &mut folders {
            let by_time = f.times.as_ref().is_some_and(|t| *t != file_times(&f.files));
            if by_time {
                f.times = Some(file_times(&f.files));
            }
            if by_time || touched.iter().any(|t| t.is_for(&f.files, f.dir.as_deref())) {
                // (Battle.net writes its list on and on while it loads a game: that isn't waited out.)
                let since = *f.touched.get_or_insert_with(Instant::now);
                f.due = Some((Instant::now() + times.settled).min(since + times.settled * 5));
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
            v.push(Folder { files: files_of(&p.path, &apps), dir: dir_of(&p.path, &apps), ..f });
            continue;
        }
        v.push(Folder {
            files: files_of(&p.path, &apps),
            dir: dir_of(&p.path, &apps),
            follows: vec![],
            follow: None,
            asked: Instant::now(),
            games: Games::new(),
            path: p.path,
            new: true,
            due: None,
            touched: None,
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
    // (Made with the first game: its own folder is there before.)
    v.extend(dir_of(prefix, apps).filter(|d| d.parent().is_some_and(Path::is_dir)));
    if apps.contains(&Source::BattleNet) {
        v.extend(crate::scan::winprefix::win_to_unix(prefix, "C:\\ProgramData\\Battle.net\\Agent\\product.db"));
    }
    v
}

/// The folder where the EA app begins with a game: neither the registry nor another file tells that it does.
fn dir_of(prefix: &Path, apps: &[Source]) -> Option<PathBuf> {
    apps.contains(&Source::Ea).then(|| ea::begun(prefix)).flatten()
}

/// What reading a folder's games gave.
struct Read {
    games: Games,
    /// Those that load, or did.
    loads: Vec<Found>,
    /// The stores that may still load some: their app is open.
    open: Vec<Source>,
    /// Battle.net's list couldn't be read: its games are those it `had`.
    failed: bool,
}

fn games_in(prefix: &Path, off: &[String], had: &Games, procs: &Procs) -> Read {
    let (mut found, errors) = wine_launchers::scan_prefix(prefix);
    let is_off = |s: Source| off.iter().any(|o| o == s.key());
    found.retain(|f| !is_off(f.source));
    let mut open = wine_launchers::settle(prefix, &mut found, procs);
    if !is_off(Source::Ea)
        && !open.contains(&Source::Ea)
        && ea::begins(&PrefixData::new(prefix))
        && wine_launchers::is_open(prefix, Source::Ea, &procs())
    {
        open.push(Source::Ea);
    }
    let mut games: Games = found.iter().map(|f| ((f.source, f.id.clone()), f.loading)).collect();
    let loads = found.into_iter().filter(|f| f.loading != Loading::No).collect();
    let failed = !errors.is_empty() && !is_off(Source::BattleNet);
    if failed {
        games.extend(had.iter().filter(|((s, _), _)| *s == Source::BattleNet).map(|(g, l)| (g.clone(), *l)));
    }
    Read { games, loads, open, failed }
}

/// Read `f`'s games again: did they change?
fn read_again(f: &mut Folder, off: &[String], times: Times, procs: &Procs) -> bool {
    f.touched = None;
    let r = games_in(&f.path, off, &f.games, procs);
    let mut waits = vec![];
    if r.failed {
        f.failed += 1;
        waits.extend((f.failed < TRIES).then_some(times.again));
    }
    if !r.open.is_empty() {
        waits.push(times.loading * 2u32.pow(f.loading.min(LOOSER)));
        f.loading += 1;
    }
    f.due = waits.into_iter().min().map(|w| Instant::now() + w);
    let other = r.games != f.games;
    f.games = r.games;
    if !r.failed {
        let mut had = std::mem::take(&mut f.follows);
        for g in r.loads {
            let open = r.open.contains(&g.source);
            let known = had.iter().position(|h| (h.store, &h.id) == (g.source, &g.id)).map(|i| had.swap_remove(i));
            f.follows.push(match known {
                Some(h) => Follow { open, ..h },
                None => {
                    let reader = Reader::new(&f.path, g.source, &g.launch_ids, &g.install_dir);
                    Follow { store: g.source, id: g.id, reader, open }
                }
            });
        }
        f.asked = Instant::now();
        look_at_downloads(f, times.follow[0]);
    }
    other
}

/// The games of `f` that load: how far are they, and does their store app still run?
fn follow(f: &mut Folder, times: Times, playing: bool, procs: &Procs) {
    if f.asked.elapsed() >= times.loading {
        f.asked = Instant::now();
        let procs = procs();
        for g in f.follows.iter_mut().filter(|g| g.open) {
            g.open = wine_launchers::is_open(&f.path, g.store, &procs);
            if !g.open {
                f.due = Some(Instant::now());
            }
        }
    }
    look_at_downloads(f, times.follow[usize::from(playing)]);
}

fn look_at_downloads(f: &mut Folder, again: Duration) {
    let unix = crate::model::now_unix();
    for g in &mut f.follows {
        if g.open {
            g.reader.look(Instant::now(), unix);
        } else {
            g.reader.stopped(unix);
        }
    }
    f.follow = f.follows.iter().any(|g| g.open).then(|| Instant::now() + again);
}

/// Let the app ask for them. Whether one stands otherwise than before.
fn publish(state: &Mutex<State>, folders: &[Folder]) -> bool {
    let all = folders.iter().flat_map(|f| f.follows.iter().map(move |g| (f, g)));
    let now: Downloads = all.map(|(f, g)| ((f.path.clone(), g.store, g.id.clone()), g.reader.seen().clone())).collect();
    let mut s = state.lock();
    let stands = |d: &Downloads| d.iter().map(|(k, d)| (k.clone(), d.state)).collect::<Vec<_>>();
    let other = stands(&now) != stands(&s.downloads);
    s.downloads = now;
    other
}

fn file_times(files: &[PathBuf]) -> Vec<Option<SystemTime>> {
    files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect()
}

/// Ask the kernel about the folders of the files (a file put in another's place is a new file);
/// where it can't, go by the files' times.
fn watch_files(folders: &mut [Folder], mut notices: Option<&mut Notices>) {
    if let Some(n) = notices.as_mut() {
        let of = |f: &'_ Folder| -> Vec<PathBuf> {
            let files = f.files.iter().filter_map(|x| x.parent());
            files.map(Path::to_path_buf).chain(f.dir.clone().filter(|d| d.is_dir())).collect()
        };
        let dirs: Vec<PathBuf> = folders.iter().flat_map(of).collect();
        let dirs: BTreeSet<&Path> = dirs.iter().map(PathBuf::as_path).collect();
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
    fn is_for(&self, files: &[PathBuf], dir: Option<&Path>) -> bool {
        match self {
            Touched::File(p) => files.contains(p) || dir.is_some_and(|d| p.parent() == Some(d)),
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
            let what = libc::IN_CLOSE_WRITE
                | libc::IN_MODIFY
                | libc::IN_CREATE
                | libc::IN_MOVED_TO
                | libc::IN_DELETE
                | libc::IN_ONLYDIR;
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
