//! How far a store app is with loading a game, from the plain files it writes for itself:
//!
//! - Battle.net: `Agent/Agent.<n>/Logs/AgentUpdate-<time>.log`, "s1 Update Progress - 0.5095", and its list of games for
//!   a pause ([`battlenet::Update`]). (The Agent's own big log beside it has more, but also what belongs to the
//!   sign-in: it is never opened.)
//! - EA app: `EADesktopVerbose.log`, "received download progress downloaded = […] … offer = […]", and where the game
//!   stands ([`ea::log`]). It writes no total: that is what it has and what is left at its own speed and time.
//! - Others say nothing: what is in the game's folder so far.
//!
//! Of the logs only those lines are taken, and nothing of their text is shown, kept or logged.

use crate::model::Source;
use crate::progress::Progress;
use crate::scan::wine_launchers::{PrefixData, battlenet, ea};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// No growth for this long: said as such.
const QUIET: Duration = Duration::from_secs(60);
/// The folder is counted this often.
const COUNT: Duration = Duration::from_secs(10);
/// Of a log that wasn't read before, its last part.
const FIRST: u64 = 32 << 20;
/// What happened, this many lines.
const LINES: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Loading,
    /// Nothing came for a while, and the store doesn't say why.
    Quiet,
    Paused,
    /// The store app was closed.
    Stopped,
}

/// How far a game's download is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Download {
    pub state: State,
    /// 0 to 1, as the store says.
    pub part: Option<f32>,
    pub loaded: Option<u64>,
    pub total: Option<u64>,
    /// What happened, in Lodestar's words, the newest last.
    pub lines: Vec<String>,
}

impl Download {
    /// "51 %, 13.8 GB of 27.0 GB", "51 %", "12.4 GB so far".
    fn far(&self) -> Option<String> {
        let size = crate::theme::render::bind::format_size;
        let sizes = match (self.loaded, self.total) {
            (Some(a), Some(b)) => Some(format!("{} of {}", size(a), size(b))),
            (Some(a), None) if a > 0 => Some(format!("{} so far", size(a))),
            _ => None,
        };
        // (Rounded down: 100 % isn't said before it is.)
        let percent = self.part.map(|p| format!("{} %", (p * 100.0).floor()));
        match (percent, sizes) {
            (Some(p), Some(s)) => Some(format!("{p}, {s}")),
            (p, s) => p.or(s),
        }
    }

    /// All of it is there, and the store app does the rest.
    fn finishing(&self) -> bool {
        self.part.is_some_and(|p| p >= 0.9999)
    }

    /// For the game's page. `store`: in a sentence, `first` at its start.
    pub fn progress(&self, store: &str, first: &str) -> Progress {
        let far = self.far();
        let then = |rest: String| far.as_ref().map_or(rest.clone(), |f| format!("{rest} ({f})"));
        let says = match self.state {
            State::Loading if self.finishing() => format!("{first} is finishing it"),
            State::Loading => match &far {
                Some(f) => format!("{first} is downloading it: {f}"),
                None => format!("{first} is downloading it"),
            },
            State::Quiet => format!("{}. Look in {store}.", then("Not getting further at the moment".into())),
            State::Paused => then(format!("Paused in {store}")),
            State::Stopped => format!("{}. Open {store} to go on.", then("Stopped".into())),
        };
        Progress { says, part: self.part, lines: self.lines.clone() }
    }
}

/// Reads one game's download again and again, each time only what was written since.
pub struct Reader {
    from: From,
    seen: Download,
    /// When it got further last.
    moved: Instant,
}

enum From {
    BattleNet(BattleNet),
    Ea { log: Option<Tail>, prefix: PrefixData, dir: PathBuf, offer: Option<String> },
    Folder { dir: PathBuf, counted: Option<Instant> },
}

#[derive(Default)]
struct BattleNet {
    prefix: PathBuf,
    uid: String,
    log: Option<Tail>,
    /// What the log said last.
    told: Option<f32>,
    /// What its list says, and when that was written.
    list: Option<(SystemTime, battlenet::Update)>,
}

impl BattleNet {
    /// How far it is, and whether it is paused.
    fn read(&mut self) -> (Option<f32>, bool) {
        self.read_log();
        if let Some(db) = battlenet::db_path(&self.prefix)
            && let Ok(written) = std::fs::metadata(&db).and_then(|m| m.modified())
            && self.list.is_none_or(|(t, _)| t != written)
            && let Some(u) = battlenet::update_in_list(&db, &self.uid)
        {
            self.list = Some((written, u));
        }
        let list = self.list.map(|(_, u)| u).unwrap_or_default();
        if list.paused(self.told) {
            return (Some(list.part), true);
        }
        (self.told.or((list.part > 0.0).then_some(list.part)), false)
    }

    fn read_log(&mut self) {
        let Some(newest) = battlenet::update_log(&self.prefix) else { return };
        let known = self.log.as_ref().is_some_and(|l| l.path == newest);
        if !known {
            // Battle.net was started anew.
            self.told = None;
            self.log = Some(Tail::new(newest));
        }
        let Some(log) = &mut self.log else { return };
        // (One nobody wrote to lately may tell of an earlier download that was done.)
        let old = !known && log.is_old();
        let text = log.more();
        let last = text.lines().rev().find_map(|l| battlenet::update_progress(l, &self.uid));
        self.told = last.filter(|p| !old || *p < 1.0).or(self.told);
    }
}

impl Reader {
    /// `ids`: those the store knows the game by ([`crate::scan::wine_launchers::Found::launch_ids`]).
    pub fn new(prefix: &Path, source: Source, ids: &[String], dir: &Path) -> Reader {
        let data = PrefixData::new(prefix);
        let from = match (source, ids.first()) {
            (Source::BattleNet, Some(uid)) => {
                From::BattleNet(BattleNet { prefix: prefix.into(), uid: uid.clone(), ..Default::default() })
            }
            (Source::Ea, ..) => {
                From::Ea { log: ea::log::path(&data).map(Tail::new), prefix: data, dir: dir.into(), offer: None }
            }
            _ => From::Folder { dir: dir.into(), counted: None },
        };
        Reader { from, seen: Download::default(), moved: Instant::now() }
    }

    /// Look again. `now_unix`: for the times of the lines.
    pub fn look(&mut self, now: Instant, now_unix: i64) -> &Download {
        let first = self.seen.lines.is_empty();
        let before = self.seen.clone();
        let paused = self.read(now);
        let further = (self.seen.part, self.seen.loaded) != (before.part, before.loaded);
        if further || paused || before.state == State::Stopped || first {
            self.moved = now;
        }
        let quiet = !self.seen.finishing() && now.saturating_duration_since(self.moved) >= QUIET;
        self.seen.state = match (paused, quiet) {
            (true, _) => State::Paused,
            (_, true) => State::Quiet,
            _ => State::Loading,
        };
        if first {
            self.say(now_unix, "Lodestar saw it loading");
        } else if before.state != self.seen.state {
            let what = match self.seen.state {
                State::Loading => "Going on",
                State::Paused => "Paused",
                _ => "Nothing new for a minute",
            };
            self.say(now_unix, what);
        }
        &self.seen
    }

    pub fn seen(&self) -> &Download {
        &self.seen
    }

    /// The store app was closed.
    pub fn stopped(&mut self, now_unix: i64) -> &Download {
        if self.seen.state != State::Stopped {
            // (Closed since before Lodestar looked: how far it came is there all the same.)
            if self.seen.lines.is_empty() {
                self.read(Instant::now());
            }
            self.seen.state = State::Stopped;
            // (Closed before it was seen: when isn't known.)
            if !self.seen.lines.is_empty() {
                self.say(now_unix, "The store app was closed");
            }
        }
        &self.seen
    }

    fn say(&mut self, now_unix: i64, what: &str) {
        self.seen.lines.push(format!("{} {what}", crate::art::limits::clock(now_unix)));
        let over = self.seen.lines.len().saturating_sub(LINES);
        self.seen.lines.drain(..over);
    }

    /// Whether it is paused.
    fn read(&mut self, now: Instant) -> bool {
        let seen = &mut self.seen;
        match &mut self.from {
            From::BattleNet(b) => {
                let (part, paused) = b.read();
                seen.part = part.or(seen.part);
                paused
            }
            From::Ea { log, prefix, dir, offer } => {
                if log.is_none() {
                    *log = ea::log::path(prefix).map(Tail::new);
                }
                let Some(log) = log else { return false };
                let mut paused = seen.state == State::Paused;
                for line in log.more().lines() {
                    for s in ea::log::status(line) {
                        if prefix.path_of(&s.folder).is_some_and(|d| d == *dir) {
                            paused = s.paused;
                            if s.installed {
                                (seen.part, seen.loaded, seen.total) = (None, None, None);
                            }
                            *offer = Some(s.offer);
                        }
                    }
                    let Some(p) = ea::log::progress(line).filter(|p| offer.as_deref() == Some(p.offer)) else {
                        continue;
                    };
                    if seen.loaded.is_some_and(|had| p.loaded < had) {
                        seen.total = None;
                    }
                    seen.loaded = Some(p.loaded);
                    // (At a standstill it says neither speed nor time.)
                    seen.total = p.total.or(seen.total);
                    seen.part = seen.total.map(|t| (p.loaded as f64 / t.max(1) as f64).min(1.0) as f32);
                }
                paused
            }
            From::Folder { dir, counted } => {
                if counted.is_none_or(|t| now.saturating_duration_since(t) >= COUNT) {
                    *counted = Some(now);
                    seen.loaded = Some(size_on_disk(dir));
                }
                false
            }
        }
    }
}

/// What the files in `dir` take up. (Room only set aside for them doesn't count.)
fn size_on_disk(dir: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    let (mut dirs, mut size, mut seen) = (vec![dir.to_path_buf()], 0u64, 0);
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            // (Of the entry itself: links aren't followed.)
            let Ok(m) = e.metadata() else { continue };
            seen += 1;
            if seen > 200_000 {
                return size;
            }
            if m.is_dir() {
                dirs.push(e.path());
            } else if m.is_file() {
                size += m.len().min(m.blocks() * 512);
            }
        }
    }
    size
}

/// A log that is being written: what came since it was read last.
struct Tail {
    path: PathBuf,
    /// Read up to here. None: not yet.
    at: Option<u64>,
    /// The line that isn't finished.
    rest: Vec<u8>,
}

impl Tail {
    fn new(path: PathBuf) -> Tail {
        Tail { path, at: None, rest: vec![] }
    }

    fn is_old(&self) -> bool {
        let written = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        written.and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d >= QUIET)
    }

    /// The whole lines that are new.
    fn more(&mut self) -> String {
        use std::io::{Read as _, Seek as _, SeekFrom};
        let Ok(m) = std::fs::metadata(&self.path) else { return String::new() };
        if !m.is_file() {
            return String::new();
        }
        let from = match self.at {
            Some(at) if at == m.len() => return String::new(),
            Some(at) if at < m.len() => at,
            // (Shorter than it was: begun anew.)
            _ => {
                self.rest.clear();
                m.len().saturating_sub(FIRST)
            }
        };
        let mut new = vec![];
        let read = std::fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(from))?;
            f.take(FIRST).read_to_end(&mut new)
        });
        let Ok(n) = read else { return String::new() };
        self.at = Some(from + n as u64);
        self.rest.append(&mut new);
        let whole = self.rest.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let lines: Vec<u8> = self.rest.drain(..whole).collect();
        String::from_utf8_lossy(&lines).into_owned()
    }
}

#[cfg(test)]
mod tests;
