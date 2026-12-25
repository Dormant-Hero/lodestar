//! The look after a play: which files changed in the places the game can write to, given to the
//! rules ([`super::learn`]), and what came out kept for the next play
//! (`<data>/save-backups/learned.json`). Names, sizes and dates only: no file is opened, no link
//! followed. Kept are folders, never files' names; none of them is logged.

use super::{
    Changed, Find, Known, MAX_CLEAR, Sure, is_id, is_login, learn, may_be_save, place_print, plain, shared_place,
};
use crate::saves::find::{self, Env, GameInfo};
use crate::saves::manifest::Manifest;
use crate::saves::walk;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A play that ended.
#[derive(Clone, Debug)]
pub struct Play {
    pub game: GameInfo,
    /// The library's other games.
    pub others: Vec<GameInfo>,
    /// Unix seconds.
    pub started: i64,
}

/// More files and folders than this in the prefix's user folders, or longer: nothing is learned.
const USER_FILES: usize = 50_000;
const USER_TIME: Duration = Duration::from_secs(60);
/// More than this, or longer, in the rest of the prefix and the game's folder: only that is left.
const REST_FILES: usize = 200_000;
const REST_TIME: Duration = Duration::from_secs(20);
const MAX_DEPTH: usize = 32;
/// Kept: folders of a game, plays of a folder, prefixes and places in one.
const FOLDERS: usize = 10;
const PLAYS: usize = 20;
const PREFIXES: usize = 50;
const PLACES: usize = 2_000;
/// A folder that changed between two plays is doubted until it hasn't at this many starts.
const DOUBTED: u8 = 3;
/// Looked at in the folders noticed when a game starts.
const START_FILES: usize = 5_000;
/// `learned.json` as this Lodestar writes it.
const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Learned {
    version: u32,
    /// By game key.
    games: BTreeMap<String, Noticed>,
    /// Newest last.
    prefixes: Vec<Places>,
}

/// What was noticed for a game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Noticed {
    /// What changed until then was its own: the last look, or a while after its last play.
    looked: i64,
    /// More than two clear folders in all: the rules don't fit this game, none is clear.
    many: bool,
    folders: Vec<Folder>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Folder {
    path: PathBuf,
    sure: Sure,
    /// The starts of the plays it changed in.
    plays: BTreeSet<i64>,
    /// It also changed between two plays: for how many more starts it is doubted.
    between: u8,
    newest: i64,
    files: usize,
    bytes: u64,
    by_id: bool,
}

/// What changed in one prefix while one game was played, as [`place_print`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Places {
    prefix: u64,
    game: u64,
    /// Oldest first.
    seen: Vec<u64>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("learned.json")
}

/// What was learned. None: a newer Lodestar wrote it, and it is left as it is.
fn load(dir: &Path) -> Option<Learned> {
    /// All that is sure of a newer one.
    #[derive(Default, Deserialize)]
    struct Version {
        #[serde(default)]
        version: u32,
    }
    let b = std::fs::read(file(dir)).unwrap_or_default();
    let Version { version } = serde_json::from_slice(&b).unwrap_or_default();
    (version <= VERSION).then(|| serde_json::from_slice(&b).unwrap_or_default())
}

fn save(dir: &Path, l: &mut Learned) {
    l.version = VERSION;
    let _ = std::fs::create_dir_all(dir);
    let written = serde_json::to_vec(l)
        .map_err(|e| e.to_string())
        .and_then(|b| crate::fsutil::write_atomic(&file(dir), &b).map_err(|e| e.to_string()));
    if let Err(e) = written {
        log::warn!("couldn't keep what was learned of games' saves: {e}");
    }
}

/// When a file's content or its record changed: a program can set the first to an old date.
fn dates(m: &std::fs::Metadata) -> [i64; 2] {
    [m.mtime(), m.ctime()]
}

/// A walk that notes what changed.
struct Walk<'a> {
    since: i64,
    until: i64,
    skip: Vec<PathBuf>,
    stop: &'a dyn Fn() -> bool,
    changed: Vec<Changed>,
    logins: HashSet<PathBuf>,
    with_folders: HashSet<PathBuf>,
    numbered: HashSet<PathBuf>,
}

impl<'a> Walk<'a> {
    fn new(since: i64, until: i64, stop: &'a dyn Fn() -> bool) -> Walk<'a> {
        Walk {
            since,
            until,
            skip: vec![],
            stop,
            changed: vec![],
            logins: HashSet::new(),
            with_folders: HashSet::new(),
            numbered: HashSet::new(),
        }
    }

    /// Everything below `top`. False: too much, too long or stopped.
    fn go(&mut self, top: &Path, left: &mut usize, until: Option<Instant>) -> bool {
        if walk::kind_of(top) != walk::Kind::Dir {
            return true;
        }
        let mut todo = vec![(top.to_path_buf(), 0)];
        while let Some((dir, depth)) = todo.pop() {
            if (self.stop)() || until.is_some_and(|t| Instant::now() > t) {
                return false;
            }
            if depth > MAX_DEPTH || self.skip.contains(&dir) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                // (Of the link itself, for a link.)
                let Ok(m) = e.metadata() else { continue };
                if *left == 0 {
                    return false;
                }
                *left -= 1;
                if m.is_dir() {
                    self.with_folders.insert(dir.clone());
                    if is_id(&e.file_name().to_string_lossy()) {
                        self.numbered.insert(e.path());
                    }
                    todo.push((e.path(), depth + 1));
                    continue;
                }
                if !m.is_file() {
                    continue;
                }
                if is_login(&e.file_name().to_string_lossy()) {
                    self.logins.insert(dir.clone());
                }
                let at = dates(&m).into_iter().find(|t| (self.since..=self.until).contains(t));
                if let Some(at) = at.filter(|_| !self.skip.contains(&e.path())) {
                    self.changed.push(Changed { path: e.path(), size: m.len(), at });
                }
            }
        }
        true
    }
}

/// The same game: of the same name (from two stores), or installed in the same folder with one's
/// name in the other's (its settings program). Not any two in one folder: many games may be in
/// `Games`, or in a prefix.
pub fn same_game(a: &GameInfo, b: &GameInfo) -> bool {
    let one_folder = a.install_dir.is_some() && a.install_dir == b.install_dir;
    let names = |g: &GameInfo| -> Vec<String> { g.names.iter().map(|n| plain(n)).filter(|n| !n.is_empty()).collect() };
    let other = names(b);
    names(a).iter().any(|n| {
        other.iter().any(|o| {
            let (long, short) = if n.len() > o.len() { (n, o) } else { (o, n) };
            n == o || (one_folder && short.len() > 3 && long.starts_with(short))
        })
    })
}

/// The game's ids in stores.
fn ids(g: &GameInfo) -> impl Iterator<Item = String> {
    let app = g.heroic_app.clone().filter(|a| a.bytes().all(|b| b.is_ascii_digit()));
    g.steam_appid.map(|i| i.to_string()).into_iter().chain(g.gog_id.map(|i| i.to_string())).chain(app)
}

/// `p` as a path of `prefix` (`real`: with its links resolved): what is in it under another name, by
/// a link to the prefix or in it (`users/<login name>`), is the same place.
fn in_prefix(p: &Path, prefix: &Path, real: &Path) -> Option<PathBuf> {
    let there = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let rel = there.strip_prefix(real).or_else(|_| p.strip_prefix(prefix)).ok()?;
    Some(prefix.join(rel))
}

/// What is `o`'s in `prefix` and in the game's own `folders`, wherever those are: what the list and the
/// player gave it, and where it is installed.
fn places_of(
    o: &GameInfo,
    (prefix, real): (&Path, &Path),
    folders: &[PathBuf],
    env: &Env,
    m: &Manifest,
) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = o.own.iter().chain(&o.install_dir).chain(&o.bases).cloned().collect();
    if find::prefix_of(o, env).is_some_and(|p| in_prefix(&p, prefix, real).is_some_and(|p| p == *prefix)) {
        let l = find::locate(o, env, Some(m));
        // (A guess isn't given to it by anyone.)
        for (root, files) in l.found.roots.iter().filter(|_| !l.guessed) {
            // Files right in Documents: those, not Documents.
            if in_prefix(root, prefix, real).is_none_or(|r| shared_place(prefix, &r)) {
                v.extend(files.iter().map(|f| root.join(f)));
            } else {
                v.push(root.clone());
            }
        }
    }
    let canon = |f: &PathBuf| std::fs::canonicalize(f).unwrap_or_else(|_| f.clone());
    let folders: Vec<(&PathBuf, PathBuf)> = folders.iter().map(|f| (f, canon(f))).collect();
    // (As the walk names it.)
    let named = |p: PathBuf| {
        let in_folder = || folders.iter().find_map(|(f, real)| in_prefix(&p, f, real));
        in_prefix(&p, prefix, real).or_else(in_folder).unwrap_or(p)
    };
    v.into_iter().map(named).filter(|p| !shared_place(prefix, p)).collect()
}

/// The list (or the store's cloud) has the game's saves, or the player added a folder: nothing to
/// learn. Settings alone aren't saves; a guess in the game's own prefix is taken as it is.
fn saves_known(g: &GameInfo, l: &find::Located) -> bool {
    let name = |f: &Path| f.file_name().is_some_and(|n| may_be_save(&n.to_string_lossy()));
    let saves = l.guessed || l.found.roots.values().flatten().any(|f| name(f));
    (l.found.file_count() > 0 && saves && !l.shipped) || l.cloud.is_some() || !g.own.is_empty()
}

/// After `play`: the folders that changed, by the rules, kept in `dir`. How many were found; None:
/// the game's saves are known, it has no prefix, or the look was stopped.
pub fn after_play(play: &Play, env: &Env, m: &Manifest, dir: &Path, stop: &dyn Fn() -> bool) -> Option<usize> {
    // (A Lutris game's folders and store ids are in Lutris's files.)
    let g = &*find::resolved(&play.game, env);
    let l = find::locate(g, env, Some(m));
    if saves_known(g, &l) {
        return None;
    }
    let prefix = l.prefix.clone()?;
    let mut learned = load(dir)?;
    let now = crate::model::now_unix();
    let mut w = Walk::new(play.started, now, stop);
    w.skip = g.off.iter().chain(&env.never).cloned().collect();
    // The user folders first, whole or not at all. (A link in the way leads out of the prefix.)
    let drive = prefix.join("drive_c");
    if [&drive, &drive.join("users")].iter().any(|d| walk::kind_of(d) != walk::Kind::Dir) {
        return None;
    }
    let users: Vec<PathBuf> = find::prefix_users(&prefix, env).iter().map(|u| drive.join("users").join(u)).collect();
    let (mut left, until) = (USER_FILES, Instant::now() + USER_TIME);
    if !users.iter().all(|u| w.go(u, &mut left, Some(until))) {
        return None;
    }
    // Then the rest of the drive, and the game's folders elsewhere: left out when that is too much.
    let in_users = w.changed.len();
    let folders: Vec<PathBuf> =
        find::game_folders(&l, env).into_iter().filter(|d| !find::shared_folder(env, d)).collect();
    w.skip.extend(users);
    w.skip.push(drive.join("windows"));
    // (Each once: a folder in another one is walked with it.)
    let elsewhere: BTreeSet<&PathBuf> = folders
        .iter()
        .filter(|d| !d.starts_with(&drive) && !drive.starts_with(d))
        .filter(|d| !folders.iter().any(|o| o != *d && d.starts_with(o)))
        .collect();
    let (mut left, until) = (REST_FILES, Instant::now() + REST_TIME);
    if !std::iter::once(&drive).chain(elsewhere).all(|d| w.go(d, &mut left, Some(until))) {
        w.changed.truncate(in_users);
    }

    let real = std::fs::canonicalize(&prefix).unwrap_or_else(|_| prefix.clone());
    let (mut mine, mut other_ids, mut theirs) = (HashSet::from_iter(ids(g)), HashSet::new(), vec![]);
    for o in &play.others {
        if stop() {
            return None;
        }
        let o = &*find::resolved(o, env);
        if same_game(g, o) {
            mine.extend(ids(o));
        } else {
            other_ids.extend(ids(o));
            // (Not a folder the game itself is in: the launcher it is started from.)
            let places = places_of(o, (&prefix, &real), &folders, env, m);
            theirs.extend(places.into_iter().filter(|p| !folders.iter().any(|f| f.starts_with(p))));
        }
    }
    let key = g.game.key();
    let before = learned.games.remove(&key).unwrap_or_default();
    let here = place_print(&prefix);
    let name = place_print(Path::new(&plain(&g.game.name)));
    let noticed =
        |f: &dyn Fn(&Folder) -> bool| before.folders.iter().filter(|x| f(x)).map(|f| f.path.clone()).collect();
    let known = Known {
        names: g.names.clone(),
        folders,
        ids: mine,
        other_ids,
        others: theirs,
        // (The game's own earlier prefix isn't another's.)
        everywhere: learned
            .prefixes
            .iter()
            .filter(|p| p.prefix != here && p.game != name)
            .flat_map(|p| p.seen.iter().copied())
            .collect(),
        logins: w.logins,
        earlier: noticed(&|_| true),
        between: noticed(&|f| f.between > 0),
        with_folders: w.with_folders,
        numbered: w.numbered,
        prefix,
    };
    let finds = learn(&w.changed, &known);
    let found = finds.len();
    // A folder noticed before, where what changed now changes in other prefixes too.
    let place = |c: &Changed| c.path.strip_prefix(&known.prefix).ok().map(place_print);
    let common = |f: &Path| {
        let at = |c: &&Changed| c.path.starts_with(f) && place(c).is_some_and(|p| known.everywhere.contains(&p));
        w.changed.iter().any(|c| at(&c))
    };
    let mut had = before.folders;
    had.retain(|f| !known.refuses(&f.path) && !common(&f.path));
    learned.note_places(here, name, w.changed.iter().filter_map(place));
    let mut kept = Noticed { looked: now, many: before.many, folders: merged(had, finds, play.started) };
    kept.limit();
    if !kept.folders.is_empty() {
        learned.games.insert(key, kept);
    }
    save(dir, &mut learned);
    Some(found)
}

impl Noticed {
    /// The rules' "more than two clear folders is none", over all plays.
    fn limit(&mut self) {
        self.many |= self.folders.iter().filter(|f| f.sure == Sure::Clear).count() > MAX_CLEAR;
        if self.many {
            self.folders.iter_mut().for_each(|f| f.sure = Sure::Unsure);
        }
    }
}

/// The folders noticed before, and those of this play.
fn merged(mut had: Vec<Folder>, finds: Vec<Find>, started: i64) -> Vec<Folder> {
    for f in finds {
        let i = had.iter().position(|h| h.path == f.folder).unwrap_or_else(|| {
            had.push(Folder { path: f.folder, ..Default::default() });
            had.len() - 1
        });
        let h = &mut had[i];
        (h.sure, h.newest, h.files, h.bytes, h.by_id) = (f.sure, f.newest, f.files, f.bytes, f.by_id);
        h.plays.insert(started);
        while h.plays.len() > PLAYS {
            h.plays.pop_first();
        }
    }
    // Of clear folders in one another, the outer one.
    let clear: Vec<PathBuf> = had.iter().filter(|h| h.sure == Sure::Clear).map(|h| h.path.clone()).collect();
    had.retain(|h| h.sure != Sure::Clear || !clear.iter().any(|c| *c != h.path && h.path.starts_with(c)));
    // The likeliest: found surest, under its own id, then in the most plays, then last.
    had.sort_by_key(|h| (h.sure, !h.by_id, std::cmp::Reverse((h.plays.len(), h.newest))));
    had.truncate(FOLDERS);
    had
}

impl Learned {
    fn note_places(&mut self, prefix: u64, game: u64, seen: impl Iterator<Item = u64>) {
        let i = self.prefixes.iter().position(|p| p.prefix == prefix && p.game == game);
        let mut p = i.map(|i| self.prefixes.remove(i)).unwrap_or(Places { prefix, game, seen: vec![] });
        let new: BTreeSet<u64> = seen.collect();
        p.seen.retain(|s| !new.contains(s));
        p.seen.extend(new);
        p.seen.drain(..p.seen.len().saturating_sub(PLACES));
        if !p.seen.is_empty() {
            self.prefixes.push(p);
        }
        self.prefixes.drain(..self.prefixes.len().saturating_sub(PREFIXES));
    }
}

/// A play of one of `keys` (one game's entries) ended, whether it is looked at or not: what
/// changes in the folders noticed up to `until` is its own.
pub fn play_ended(keys: &[String], until: i64, dir: &Path) {
    let Some(mut learned) = load(dir) else { return };
    let mut any = false;
    for (_, g) in learned.games.iter_mut().filter(|(k, g)| keys.contains(k) && g.looked < until) {
        g.looked = until;
        any = true;
    }
    if any {
        save(dir, &mut learned);
    }
}

/// The game `key` starts: a folder noticed for it where something else than logs and settings
/// changed since its last play may be another program's.
pub fn before_play(key: &str, now: i64, dir: &Path) {
    let Some(mut learned) = load(dir) else { return };
    let Some(g) = learned.games.get_mut(key) else { return };
    let mut left = START_FILES;
    let before = g.clone();
    for f in &mut g.folders {
        let mut w = Walk::new(g.looked + 1, now - 1, &|| false);
        let whole = w.go(&f.path, &mut left, None);
        let name = |c: &Changed| c.path.file_name().is_some_and(|n| may_be_save(&n.to_string_lossy()));
        if w.changed.iter().any(name) {
            f.between = DOUBTED;
        } else if whole {
            f.between = f.between.saturating_sub(1);
        }
    }
    if *g != before {
        save(dir, &mut learned);
    }
}

#[cfg(test)]
mod tests;
