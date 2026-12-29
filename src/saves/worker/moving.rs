//! The player chose another backup folder and wants the earlier backups there too. All of them are copied first, each
//! copy read back and compared; only then the old ones go, each one only while its copy is there. Whenever it is cut
//! off, every backup is in one of the two folders, whole, and it can go on: what is there already isn't copied again.
//!
//! A note (`<data>/save-backups/moving-backups.json`) says from where to where from before the first copy until the
//! end. While it is there no limit removes backups there, as they aren't all there yet.

use super::{Ctx, KEEP_FREE, archive, restore};
use crate::model::GameId;
use crate::saves::store::{self, Backup};
use crate::saves::{away, short_path, size_label, walk};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const NO_COPY: &str = "One of the copies isn't there any more or can't be read, so the old backups that are left stay.";
const RESTORE: &str = "A restore that was interrupted isn't finished yet, and may need them.";

/// Between which folders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub from: PathBuf,
    pub to: PathBuf,
    /// The new folder was where a drive is connected: without the drive an empty folder may be there.
    #[serde(default)]
    pub drive: bool,
}

impl Way {
    pub fn new(from: PathBuf, to: PathBuf) -> Way {
        Way { from, to, drive: false }
    }
}

/// What is kept of it on disk.
#[derive(Serialize, Deserialize)]
struct Note {
    #[serde(flatten)]
    way: Way,
    /// The player hasn't answered yet.
    #[serde(default)]
    asked: bool,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("moving-backups.json")
}

fn noted(dir: &Path) -> Option<Note> {
    serde_json::from_slice(&std::fs::read(file(dir)).ok()?).ok()
}

fn note(dir: &Path, way: &Way, asked: bool) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(&Note { way: way.clone(), asked }).map_err(std::io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    crate::fsutil::write_atomic(&file(dir), &bytes)
}

/// The move that isn't finished. `dir`: `<data>/save-backups`.
pub fn unfinished(dir: &Path) -> Option<Way> {
    noted(dir).filter(|n| !n.asked).map(|n| n.way)
}

/// The one the player was asked about, without an answer.
pub fn unanswered(dir: &Path) -> Option<Way> {
    noted(dir).filter(|n| n.asked).map(|n| n.way)
}

/// It is over: what is still in the earlier folder stays there.
pub fn forget(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file(dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// How large a file was and when it was written.
type Stamp = (u64, Option<SystemTime>);

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
    Some((m.len(), m.modified().ok()))
}

/// A backup whose copy was compared with it.
#[derive(Clone, Debug)]
struct Copied {
    copy: PathBuf,
    /// Of the old one and of the copy, then.
    were: (Stamp, Stamp),
}

/// A move, and what is known of it from the parts done so far: it makes way for other jobs and for games.
#[derive(Clone, Debug)]
pub struct Move {
    pub way: Way,
    copied: HashMap<PathBuf, Copied>,
    /// Those that couldn't be read.
    unread: HashSet<PathBuf>,
    /// The old ones that are gone.
    removed: usize,
    /// (Tests copy on one drive as between two.)
    links: bool,
}

impl Move {
    pub fn new(way: Way) -> Move {
        Move { way, copied: HashMap::new(), unread: HashSet::new(), removed: 0, links: true }
    }
}

/// How a part of a move ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// All of it is done. `old`: how many of the old ones couldn't be removed, `unread`: how many files there couldn't be
    /// read, so aren't in the new folder.
    Done { there: usize, old: usize, unread: usize },
    /// The two are one folder: nothing to do.
    Same,
    /// Something else goes first.
    Waits,
    /// It can't go on now, and why (a sentence).
    Stopped(String),
}

/// Why one backup wasn't copied.
enum Not {
    Read,
    Write(std::io::Error),
    Room(u64),
    Waits,
    /// The old one and the one in the new folder are one file.
    Same,
}

/// Both are one folder, by whatever way it is reached: a file made in one is seen in the other.
fn one_folder(way: &Way) -> std::io::Result<bool> {
    let real = [&way.from, &way.to].map(std::fs::canonicalize);
    if let [Ok(a), Ok(b)] = &real
        && a == b
    {
        return Ok(true);
    }
    let id = [&way.from, &way.to].map(|p| std::fs::metadata(p).map(|m| (m.dev(), m.ino())));
    if let [Ok(a), Ok(b)] = &id
        && a == b
    {
        return Ok(true);
    }
    // (A drive of the network connected twice, or several folders shown as one: a new file may go to another of them,
    // so it is tried both ways. It may not work in the earlier folder: `run` tries in each game's too.)
    Ok(shows(&way.to, &way.from)? || shows(&way.from, &way.to).unwrap_or(false))
}

/// A file made in `made` is seen in `other`.
fn shows(made: &Path, other: &Path) -> std::io::Result<bool> {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let name = format!(".lodestar-{}-{since}", std::process::id());
    let probe = made.join(&name);
    File::options().write(true).create_new(true).open(&probe)?;
    let seen = other.join(&name).symlink_metadata().is_ok();
    std::fs::remove_file(&probe)?;
    Ok(seen)
}

/// A drive is connected at `p`.
fn is_mount(p: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(p) else { return false };
    let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    real.parent().is_none_or(|up| dev(up) != dev(&real))
}

/// The backups in `way.from` that could be moved: how many, and their size. None: there are none, or it isn't there.
/// That the player is asked is noted, so the question comes again when Lodestar closes before the answer.
pub fn earlier(ctx: &Ctx, way: &mut Way) -> Option<(usize, u64)> {
    let dir = ctx.journal_dir();
    if unfinished(&dir).is_some() || away::is_away(&ctx.paths.data_dir, &way.from) {
        return None;
    }
    let same = way.to.is_dir() && one_folder(way).unwrap_or(false);
    let all = if same { vec![] } else { listed(&way.from) };
    if all.is_empty() {
        let _ = forget(&dir);
        return None;
    }
    // (Asked before, and the drive isn't connected now: the note stays, for the next start.)
    let mount = is_mount(&way.to);
    if way.drive && !mount {
        return None;
    }
    way.drive = mount;
    if let Err(e) = note(&dir, way, true) {
        log::warn!("a question about earlier backups couldn't be noted: {e}");
    }
    Some((all.len(), all.iter().map(|b| b.size).sum()))
}

fn listed(folder: &Path) -> Vec<Backup> {
    store::list_all(folder, &Default::default()).into_iter().flatten().collect()
}

/// The zips in the games' folders that aren't backups Lodestar can read, and the folders that can't be read.
fn unlisted(folder: &Path, listed: &[Backup]) -> usize {
    let known: HashSet<&Path> = listed.iter().map(|b| b.path.as_path()).collect();
    let zip = |p: &PathBuf| p.extension().is_some_and(|e| e == "zip") && !known.contains(p.as_path());
    let of = |d: PathBuf| match std::fs::read_dir(d) {
        Ok(rd) => rd.flatten().map(|f| f.path()).filter(zip).count(),
        Err(_) => 1,
    };
    store::game_dirs(folder).into_iter().map(of).sum()
}

/// What an old backup's name ends in while it is looked whether its copy is there without it.
const ASIDE: &str = "moving";

/// Remove the old backup `old`, whose copy is `copy`: only if the copy is there without it, as the two folders may
/// show one file by ways that nothing else tells.
fn take_away(old: &Path, copy: &Path) -> Result<(), Not> {
    let size = std::fs::symlink_metadata(old).map_err(Not::Write)?.len();
    let mut aside = old.as_os_str().to_owned();
    aside.push(format!(".{ASIDE}"));
    let aside = PathBuf::from(aside);
    name(old, &aside).map_err(Not::Write)?;
    let not = match File::open(copy).and_then(|f| f.metadata()) {
        Ok(m) if m.is_file() && m.len() == size => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Not::Same),
        _ => Some(Not::Read),
    };
    if let Some(not) = not {
        name(&aside, old).map_err(Not::Write)?;
        return Err(not);
    }
    std::fs::remove_file(&aside).map_err(|e| {
        let _ = name(&aside, old);
        Not::Write(e)
    })
}

/// Those that were cut off in it get their names back.
pub fn put_names_back(folder: &Path) {
    let files = store::game_dirs(folder).into_iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten());
    for aside in files.map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == ASIDE)) {
        let old = aside.with_extension("");
        if old.extension().is_some_and(|e| e == "zip")
            && let Err(e) = name(&aside, &old)
        {
            log::warn!("an old backup couldn't get its name back: {e}");
        }
    }
}

/// The SHA-256 of what `from` gives, written to `to` as it is read.
fn pour(from: &mut File, mut to: Option<&mut File>, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, Not> {
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if stop() {
            return Err(Not::Waits);
        }
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(hash.finalize().to_vec()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Not::Read),
        };
        hash.update(&buf[..n]);
        if let Some(to) = &mut to {
            to.write_all(&buf[..n]).map_err(Not::Write)?;
        }
    }
}

/// What `p` holds, as the drive has it.
fn hash(p: &Path, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, Not> {
    let mut f = File::open(p).map_err(|_| Not::Read)?;
    // SAFETY: the descriptor is this function's; it only drops what is kept in memory of the file.
    unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    pour(&mut f, None, stop)
}

/// `a`, a backup, and `b` hold the same.
fn alike(a: &Path, b: &Path, stop: &dyn Fn() -> bool) -> Result<bool, Not> {
    let (Ok(x), Ok(y)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) else { return Err(Not::Read) };
    if (x.dev(), x.ino()) == (y.dev(), y.ino()) {
        // One file with two names, or one name reached in two ways.
        return if x.nlink() > 1 { Ok(true) } else { Err(Not::Same) };
    }
    if !y.is_file() || x.len() != y.len() {
        return Ok(false);
    }
    // (A copy that can't be read isn't one.)
    let there = match hash(b, stop) {
        Err(Not::Read) => return Ok(false),
        h => h?,
    };
    Ok(hash(a, stop)? == there)
}

/// `b` as the new file `dest`, read back.
fn copy(b: &Path, dest: &Path, links: bool, stop: &dyn Fn() -> bool) -> Result<(), Not> {
    // On the same drive the file gets a second name: nothing is written, and the drive needs no room for it.
    if links && std::fs::hard_link(b, dest).is_ok() {
        archive::sync_dir(dest.parent());
        return Ok(());
    }
    let mut from = File::open(b).map_err(|_| Not::Read)?;
    let meta = from.metadata().map_err(|_| Not::Read)?;
    if restore::free_space(dest).is_some_and(|free| free < meta.len().saturating_add(KEEP_FREE)) {
        return Err(Not::Room(meta.len()));
    }
    let part = archive::part_path(dest);
    // (Of a copy that was cut off.)
    if walk::kind_of(&part) == walk::Kind::File {
        std::fs::remove_file(&part).map_err(Not::Write)?;
    }
    let mut to = File::options().write(true).create_new(true).open(&part).map_err(Not::Write)?;
    let done = (|| {
        let read = pour(&mut from, Some(&mut to), stop)?;
        if let Ok(at) = meta.modified() {
            let _ = to.set_modified(at);
        }
        to.sync_all().map_err(Not::Write)?;
        let there = hash(&part, stop).map_err(|e| match e {
            Not::Read => Not::Write(std::io::Error::other("a copy couldn't be read back")),
            e => e,
        })?;
        if there != read {
            return Err(Not::Write(std::io::Error::other("a copy differs from its backup")));
        }
        name(&part, dest).map_err(Not::Write)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    archive::sync_dir(dest.parent());
    done
}

/// Give the finished copy its name, never another file's.
fn name(part: &Path, dest: &Path) -> std::io::Result<()> {
    restore::rename_noreplace(part, dest).or_else(|e| {
        // (A drive that can't do that: as a new backup gets its name.)
        if walk::kind_of(dest) == walk::Kind::Missing { std::fs::rename(part, dest) } else { Err(e) }
    })
}

/// The folder in `to` for the backup `b`: the one its game has there, which may have another name (only one is looked in
/// for a game), else one with the name it has now.
fn place(b: &Backup, to: &Path) -> Option<PathBuf> {
    let its = store::game_dir(to, &b.game);
    if its.is_dir() { Some(its) } else { Some(to.join(b.path.parent()?.file_name()?)) }
}

/// `b` is in the folder `to` from now on, or is already: where.
fn bring(b: &Backup, to: &Path, links: bool, stop: &dyn Fn() -> bool) -> Result<Copied, Not> {
    let old = stamp(&b.path).ok_or(Not::Read)?;
    let (Some(dir), Some(own)) = (place(b, to), b.path.file_name()) else { return Err(Not::Read) };
    match walk::kind_of(&dir) {
        walk::Kind::Dir => {}
        // (Only the game's: the backup folder itself is never made here.)
        walk::Kind::Missing => {
            std::fs::create_dir(&dir).map_err(Not::Write)?;
            archive::sync_dir(Some(to));
        }
        _ => return Err(Not::Write(std::io::Error::other("a game's folder there isn't a folder"))),
    }
    let mut dest = dir.join(own);
    if walk::kind_of(&dest) != walk::Kind::Missing {
        // This one already, under its name or another, or another backup of the same second.
        let mut others: Vec<PathBuf> =
            std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        others.retain(|p| p.extension().is_some_and(|e| e == "zip") && stamp(p).is_some_and(|s| s.0 == old.0));
        others.sort_by_key(|p| *p != dest);
        for p in others {
            if alike(&b.path, &p, stop)? {
                let new = stamp(&p).ok_or(Not::Read)?;
                return Ok(Copied { copy: p, were: (old, new) });
            }
        }
        dest = store::new_path(&dir, b.created);
    }
    copy(&b.path, &dest, links, stop)?;
    let new = stamp(&dest).ok_or_else(|| Not::Write(std::io::Error::other("a copy isn't there any more")))?;
    Ok(Copied { copy: dest, were: (old, new) })
}

/// Do as much of `m` as can be done now. `said`: how many of how many are in the new folder.
pub fn run(
    ctx: &Ctx,
    m: &mut Move,
    running: &Mutex<HashSet<GameId>>,
    asked: &dyn Fn() -> bool,
    said: &dyn Fn(usize, usize),
) -> End {
    let (dir, data) = (ctx.journal_dir(), &ctx.paths.data_dir);
    let Way { from, to, drive } = m.way.clone();
    let playing = || !running.lock().is_empty();
    if playing() {
        return End::Waits;
    }
    if restore::unfinished(&dir, &HashSet::new()) {
        return End::Stopped(RESTORE.into());
    }
    if ctx.folder != to {
        let now = short_path(&ctx.folder, &ctx.paths.home);
        return End::Stopped(format!("The backup folder is another one now: {now}."));
    }
    if let Err(e) = note(&dir, &m.way, false) {
        return End::Stopped(format!("Lodestar couldn't note where they go: {e}."));
    }
    // (The usual folder is Lodestar's own. A chosen one may be on a drive that is away.)
    let usual = to == crate::saves::default_folder(&ctx.paths);
    if usual {
        let _ = std::fs::create_dir_all(&to);
    }
    let home = &ctx.paths.home;
    let gone = || {
        let no_drive = |p: &Path| drive && p == to && !is_mount(p);
        let away = [&to, &from].into_iter().find(|p| no_drive(p) || away::is_away(data, p))?;
        let which = if away == &to { "The new backup folder" } else { "The earlier backup folder" };
        Some(End::Stopped(format!("{which} isn't there: {}.", short_path(away, home))))
    };
    let same = || match one_folder(&m.way) {
        Ok(false) => None,
        Ok(true) => Some(End::Same),
        Err(e) => Some(End::Stopped(format!("Lodestar can't write to {}: {e}.", short_path(&to, home)))),
    };
    if let Some(end) = gone().or_else(same) {
        return finish(&dir, end);
    }
    put_names_back(&from);
    let all = listed(&from);
    let unlisted = unlisted(&from, &all);
    let waiting: Vec<&Backup> =
        all.iter().filter(|b| !m.copied.contains_key(&b.path) && !m.unread.contains(&b.path)).collect();
    // Room for all of them, before the first.
    let drive = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    if drive(&from) != drive(&to) {
        let there = |b: &Backup| {
            let its = place(b, &to).and_then(|dir| stamp(&dir.join(b.path.file_name()?)));
            its.is_some_and(|s| s.0 == b.size)
        };
        let need: u64 = waiting.iter().filter(|b| !there(b)).map(|b| b.size).sum();
        if let Some(free) = restore::free_space(&to).filter(|free| need > 0 && *free < need.saturating_add(KEEP_FREE)) {
            return End::Stopped(no_room(need, free));
        }
    }
    let of = m.removed + all.len();
    for (n, b) in waiting.iter().enumerate() {
        if n > 0 && asked() {
            return End::Waits;
        }
        said(m.removed + m.copied.len(), of);
        // (Before each: a drive may go at any time, and another folder be in its place.)
        if let Some(end) = gone() {
            return end;
        }
        match bring(b, &to, m.links, &playing) {
            Ok(c) => {
                m.copied.insert(b.path.clone(), c);
                // An empty folder there isn't the one any more.
                if !usual {
                    away::note(data, &to);
                }
            }
            Err(Not::Waits) => return End::Waits,
            Err(Not::Same) => return finish(&dir, End::Same),
            Err(Not::Room(need)) => {
                return End::Stopped(no_room(need, restore::free_space(&to).unwrap_or_default()));
            }
            // One that is broken stays where it is. (But not all of them, when the drive is gone.)
            Err(Not::Read) => match gone() {
                Some(end) => return end,
                None => drop(m.unread.insert(b.path.clone())),
            },
            Err(Not::Write(e)) => {
                return gone().unwrap_or_else(|| {
                    End::Stopped(format!("A backup couldn't be copied to {}: {e}.", short_path(&to, home)))
                });
            }
        }
    }
    // All are there. (Asked once more: from here on files are removed, each only while its copy is there.)
    if let Some(end) = gone().or_else(same) {
        return finish(&dir, end);
    }
    // The earlier folder may well be empty from now on.
    away::forget(data, &from);
    let mut old = 0;
    let mut dirs = HashSet::new();
    let mut apart: HashMap<PathBuf, bool> = HashMap::new();
    for b in all.iter().filter(|b| !m.unread.contains(&b.path)) {
        if playing() {
            return End::Waits;
        }
        let Some(c) = m.copied.get(&b.path) else { continue };
        let now = (stamp(&b.path), stamp(&c.copy));
        let as_they_were = now == (Some(c.were.0), Some(c.were.1));
        if !as_they_were {
            match alike(&b.path, &c.copy, &playing) {
                Ok(true) => {}
                Err(Not::Waits) => return End::Waits,
                // Its copy isn't there any more, or is another: both stay.
                _ => {
                    m.copied.remove(&b.path);
                    return gone().unwrap_or(End::Stopped(NO_COPY.into()));
                }
            }
        }
        // The game's folder isn't the one in the new folder, shown there by a way `one_folder` couldn't tell. Where
        // that can't be tried, nothing is removed.
        let game = b.path.parent().unwrap_or(&from);
        if !apart.contains_key(game) {
            let seen = shows(game, &to.join(game.file_name().unwrap_or_default()));
            if matches!(seen, Ok(true)) {
                away::note(data, &from);
                return finish(&dir, End::Same);
            }
            apart.insert(game.to_path_buf(), seen.is_ok());
        }
        if !apart[game] {
            old += 1;
            continue;
        }
        // (The one the game was last restored from is known by where it is.)
        let rel = b.path.strip_prefix(&from).ok();
        if rel.is_some_and(|rel| to.join(rel) != c.copy)
            && ctx.last_restored().get(&b.game.key()).map(PathBuf::as_path) == rel
        {
            ctx.remember_restored(&b.game, &c.copy);
        }
        match take_away(&b.path, &c.copy) {
            // It went and came back with the old one. (Or the drive went.)
            Err(Not::Same) if m.removed == 0 && gone().is_none() => {
                away::note(data, &from);
                return finish(&dir, End::Same);
            }
            Err(Not::Same | Not::Read) => {
                m.copied.remove(&b.path);
                return gone().unwrap_or(End::Stopped(NO_COPY.into()));
            }
            Ok(()) => {
                m.removed += 1;
                m.copied.remove(&b.path);
                dirs.extend(b.path.parent().map(Path::to_path_buf));
            }
            Err(e) => {
                if let Not::Write(e) = e {
                    log::warn!("an old backup couldn't be removed after it was copied: {e}");
                }
                old += 1;
            }
        }
    }
    // Only those that are empty now.
    for d in dirs {
        let _ = std::fs::remove_dir(d);
    }
    finish(&dir, End::Done { there: m.removed + old, old, unread: m.unread.len() + unlisted })
}

fn no_room(need: u64, free: u64) -> String {
    format!(
        "There isn't enough room in the new backup folder: {} for the backups and {} to spare, and {} are free.",
        size_label(need),
        size_label(KEEP_FREE),
        size_label(free)
    )
}

/// The note isn't needed any more, unless it stopped.
fn finish(dir: &Path, end: End) -> End {
    if matches!(end, End::Done { .. } | End::Same)
        && let Err(e) = forget(dir)
    {
        log::warn!("the note of a move of backups couldn't be removed: {e}");
    }
    end
}

#[cfg(test)]
mod tests;
