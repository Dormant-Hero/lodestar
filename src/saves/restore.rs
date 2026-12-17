//! Restoring a backup without ever damaging the saves that are there now.
//!
//! 1. **Check everything first.** The backup is read whole and every file checked against its
//!    SHA-256; it must be this version's format. Every save folder must be inside the folders
//!    the game may use (home, its prefix, its install folder, Steam's libraries) and not inside
//!    the backup folder or Lodestar's own; no folder on the way to a file may be a link, and no
//!    folder may sit where a file goes. The game must not be running. There must be room.
//! 2. **Undo first.** The files now in the save folders that the backup has too (the only ones a
//!    restore can change) are backed up ("Before a restore"), and that backup is read back and
//!    checked, before anything is touched.
//! 3. **Stage and verify.** Every file is written into a staging folder inside its save folder
//!    (so on the same drive), flushed to disk, then read back and checked.
//! 4. **Swap.** A journal saying what will happen is written to disk first. Then, file by file,
//!    the current file is renamed aside (into the staging folder) and the staged one renamed in
//!    without replacing anything (`RENAME_NOREPLACE`). A rename is atomic: at any moment each
//!    file is wholly the old one or wholly the restored one. On any failure everything done is
//!    put back in reverse. Files the backup doesn't have are never touched.
//! 5. **Commit.** Only once every file is in place are the set-aside originals (which the undo
//!    backup holds) and the staging folders removed, and the journal with them.
//!
//! A crash or power cut leaves the journal: [`recover`] (at start and before any backup or
//! restore) looks at what is on disk, by hash, and puts the old files back. A file that is
//! neither the old one nor the restored one (the game ran since) is left alone, and the old one
//! is kept beside it as `<name>.before-restore`.

use super::archive::{self, Index, Kind, Reader};
use super::walk::{self, Kind as FsKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

const STAGE_PREFIX: &str = ".lodestar-restore-";
/// Room kept free on a save folder's drive beyond what a restore writes.
const STAGE_MARGIN: u64 = 64 * 1024 * 1024;

/// What a restore needs.
pub struct Request<'a> {
    /// The backup to restore.
    pub backup: &'a Path,
    /// The backup folder (the undo backup goes into the game's folder there).
    pub folder: &'a Path,
    /// Where the journal is kept (`<data>/save-backups`).
    pub journal_dir: &'a Path,
    /// Save folders must be inside one of these.
    pub allowed: Vec<PathBuf>,
    /// … and never inside one of these (the backup folder, Lodestar's folders).
    pub never: Vec<PathBuf>,
    /// Err(why) while the game (or anything that may write its saves) runs. Asked before the
    /// undo backup and again right before the swap.
    pub idle: &'a dyn Fn() -> Result<(), String>,
    pub now: i64,
}

/// What a restore did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// Files put in place (files already the same aren't touched).
    pub written: usize,
    /// The saves were already the backup's.
    pub same: bool,
    /// The "Before a restore" backup of the saves that were there.
    pub undo: Option<PathBuf>,
    /// Files in the save folders that the backup doesn't have (left as they are).
    pub left_alone: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The game (or something that may write its saves) is running.
    Running(String),
    /// The backup can't be read, or doesn't match its checksums.
    Unreadable(String),
    /// Made by a newer Lodestar.
    Newer,
    /// A save folder outside where the game may keep saves.
    NotAllowed(PathBuf),
    /// A link (or something that isn't a folder) on the way to a save file.
    Link(PathBuf),
    /// Something other than a plain file where a save file goes.
    NotAFile(PathBuf),
    /// Not enough room on a drive (needed, free).
    Space(PathBuf, u64, u64),
    /// The undo backup couldn't be made: nothing was changed.
    Undo(String),
    /// Writing or checking the staged files failed: nothing was changed.
    Stage(String),
    /// Putting files in place failed; everything was put back (`false`: not all of it, the
    /// journal stays and the rest is tried again at start).
    Swap(String, bool),
    /// An earlier restore was interrupted and couldn't be fully put back.
    Pending(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let unchanged = "Nothing was changed.";
        match self {
            Error::Running(why) => write!(f, "{why} {unchanged}"),
            Error::Unreadable(why) => write!(f, "This backup can't be used: {why}. {unchanged}"),
            Error::Newer => write!(f, "This backup was made by a newer Lodestar. Update Lodestar to restore it."),
            Error::NotAllowed(p) => {
                write!(
                    f,
                    "This backup would write to {}, which isn't one of the game's save folders. {unchanged}",
                    p.display()
                )
            }
            Error::Link(p) => {
                write!(f, "{} is a link; Lodestar never restores through links. {unchanged}", p.display())
            }
            Error::NotAFile(p) => write!(f, "Something other than a save file is at {}. {unchanged}", p.display()),
            Error::Space(p, need, free) => write!(
                f,
                "Not enough room on the drive of {} ({} needed, {} free). {unchanged}",
                p.display(),
                super::size_label(*need),
                super::size_label(*free)
            ),
            Error::Undo(why) => write!(f, "Your current saves couldn't be backed up first ({why}). {unchanged}"),
            Error::Stage(why) => write!(f, "The backup couldn't be prepared ({why}). {unchanged}"),
            Error::Swap(why, true) => write!(f, "The restore failed ({why}); your saves were put back as they were."),
            Error::Swap(why, false) => write!(
                f,
                "The restore failed ({why}) and not every file could be put back yet. Lodestar tries again when it \
                 starts; your saves are also in the backup made just before."
            ),
            Error::Pending(why) => write!(f, "An earlier restore still needs finishing: {why}"),
        }
    }
}

/// Points where tests make a step fail (like a full drive) or stop dead (like a power cut).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    pub fail: Option<Point>,
    pub crash: Option<Point>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// Staging the n-th file.
    Stage(usize),
    /// Moving the n-th current file aside.
    Aside(usize),
    /// Renaming the n-th staged file in.
    Place(usize),
    /// Before the journal says "committed".
    Commit,
}

#[derive(Debug)]
struct Stop;

impl Faults {
    fn at(&self, p: Point) -> Result<(), Result<std::io::Error, Stop>> {
        if self.crash == Some(p) {
            return Err(Err(Stop));
        }
        if self.fail == Some(p) {
            return Err(Ok(std::io::Error::from_raw_os_error(libc::ENOSPC)));
        }
        Ok(())
    }
}

// ---- the journal -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum State {
    Staging,
    Swapping,
    Committed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    dest: PathBuf,
    staged: PathBuf,
    aside: PathBuf,
    new_sha: String,
    had_original: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Journal {
    game: String,
    backup: PathBuf,
    state: State,
    /// Staging folders (all Lodestar's own).
    stages: Vec<PathBuf>,
    /// Folders the restore made, in the order made.
    created: Vec<PathBuf>,
    entries: Vec<Entry>,
}

fn journal_path(dir: &Path) -> PathBuf {
    dir.join("restore-journal.json")
}

fn write_journal(dir: &Path, j: &Journal) -> std::io::Result<()> {
    let b = serde_json::to_vec_pretty(j).map_err(std::io::Error::other)?;
    crate::fsutil::write_atomic(&journal_path(dir), &b)?;
    archive::sync_dir(Some(dir));
    Ok(())
}

/// What [`recover`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    /// The game whose restore was interrupted.
    pub game: String,
    /// Files put back as they were.
    pub put_back: usize,
    /// Files that are neither the old nor the restored one, left alone.
    pub unknown: Vec<PathBuf>,
    /// The restore had finished; only tidying was left.
    pub was_done: bool,
    /// Everything is settled (the journal is gone).
    pub settled: bool,
}

impl Recovered {
    pub fn message(&self) -> String {
        if self.was_done {
            return format!("{}: the last restore had finished; leftover files were tidied.", self.game);
        }
        let mut s = format!(
            "{}: a restore was interrupted (Lodestar closed or the power went). Your saves were put back as they were.",
            self.game
        );
        if !self.unknown.is_empty() {
            s.push_str(&format!(
                " {} file(s) had changed since and were left as they are; the earlier version of each is kept \
                 beside it as \".before-restore\".",
                self.unknown.len()
            ));
        }
        if !self.settled {
            s = format!(
                "{}: a restore was interrupted and not every file could be put back yet; Lodestar tries again next time.",
                self.game
            );
        }
        s
    }
}

/// Finish an interrupted restore, if there is one (see the module notes). None: nothing to do.
pub fn recover(journal_dir: &Path) -> Option<Recovered> {
    let path = journal_path(journal_dir);
    let bytes = std::fs::read(&path).ok()?;
    let Ok(j) = serde_json::from_slice::<Journal>(&bytes) else {
        log::warn!("an unreadable restore journal was left alone: {}", path.display());
        return Some(Recovered { game: "Save backups".into(), ..Default::default() });
    };
    let mut r = Recovered { game: j.game.clone(), ..Default::default() };
    let all_back = match j.state {
        State::Staging => true,
        State::Committed => {
            r.was_done = true;
            true
        }
        State::Swapping => {
            let mut ok = true;
            for e in j.entries.iter().rev() {
                match undo_entry(e) {
                    Ok(true) => r.put_back += 1,
                    Ok(false) => {}
                    Err(Undone::Unknown) => match keep_aside(e) {
                        Some(kept) => r.unknown.push(kept),
                        None => ok = false,
                    },
                    Err(Undone::Failed) => ok = false,
                }
            }
            ok
        }
    };
    if all_back {
        tidy_after(&j);
        let _ = std::fs::remove_file(&path);
        archive::sync_dir(Some(journal_dir));
        r.settled = true;
    }
    Some(r)
}

enum Undone {
    /// Neither the old file nor the restored one is there.
    Unknown,
    /// A rename or removal failed.
    Failed,
}

/// Put one file back as it was, by what is on disk. Ok(true) when something was changed.
fn undo_entry(e: &Entry) -> Result<bool, Undone> {
    let aside = walk::kind_of(&e.aside) == FsKind::File;
    let dest = walk::kind_of(&e.dest);
    let dest_is_new = dest == FsKind::File && sha_of(&e.dest).as_deref() == Some(e.new_sha.as_str());
    if aside {
        // The original was set aside: the restored file (or nothing) is where it was.
        if dest == FsKind::Missing || dest_is_new {
            std::fs::rename(&e.aside, &e.dest).map_err(|_| Undone::Failed)?;
            archive::sync_dir(e.dest.parent());
            return Ok(true);
        }
        return Err(Undone::Unknown);
    }
    if !e.had_original && dest_is_new {
        // A file the restore added.
        std::fs::remove_file(&e.dest).map_err(|_| Undone::Failed)?;
        archive::sync_dir(e.dest.parent());
        return Ok(true);
    }
    Ok(false)
}

/// A file changed since the interrupted restore (neither the old nor the restored one): it stays,
/// and the set-aside original is kept beside it as `<name>.before-restore` (never replacing
/// anything). Its path, or None when it couldn't be kept (the journal then stays).
fn keep_aside(e: &Entry) -> Option<PathBuf> {
    let name = e.dest.file_name()?.to_string_lossy().into_owned();
    let dir = e.dest.parent()?;
    for n in 1..100 {
        let kept = if n == 1 {
            dir.join(format!("{name}.before-restore"))
        } else {
            dir.join(format!("{name}.before-restore-{n}"))
        };
        match rename_noreplace(&e.aside, &kept) {
            Ok(()) => {
                archive::sync_dir(Some(dir));
                return Some(kept);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Remove the staging folders (only Lodestar's own: named so, plain folders) and the folders the
/// restore made, when they are empty.
fn tidy_after(j: &Journal) {
    for s in &j.stages {
        let ours = s.file_name().is_some_and(|n| n.to_string_lossy().starts_with(STAGE_PREFIX));
        if ours && walk::kind_of(s) == FsKind::Dir {
            let _ = std::fs::remove_dir_all(s);
        }
    }
    for d in j.created.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
}

fn sha_of(p: &Path) -> Option<String> {
    let mut f = archive::open_nofollow(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(archive::hex(&h.finalize()))
}

// ---- checks ----------------------------------------------------------------------------------

/// A plain absolute path (no `.`/`..` parts).
fn plain_abs(p: &Path) -> bool {
    p.is_absolute() && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// No link anywhere on the way to `p`: its nearest existing folder is its own real path, and `p`
/// itself, when there, is a plain folder.
fn check_root(root: &Path) -> Result<(), Error> {
    let mut existing = root.to_path_buf();
    while walk::kind_of(&existing) == FsKind::Missing {
        if !existing.pop() {
            return Err(Error::NotAllowed(root.to_path_buf()));
        }
    }
    if walk::kind_of(&existing) != FsKind::Dir {
        return Err(Error::Link(existing));
    }
    match std::fs::canonicalize(&existing) {
        Ok(real) if real == existing => Ok(()),
        _ => Err(Error::Link(existing)),
    }
}

/// Every part from `root` to `dest`'s folder is a folder (or missing), and `dest` is a plain
/// file or missing. Ok(true) when `dest` is there.
fn check_dest(root: &Path, dest: &Path) -> Result<bool, Error> {
    let rel = dest.strip_prefix(root).map_err(|_| Error::NotAllowed(dest.to_path_buf()))?;
    let mut p = root.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    for (i, c) in parts.iter().enumerate() {
        p.push(c);
        let last = i + 1 == parts.len();
        match walk::kind_of(&p) {
            FsKind::Missing => return Ok(false),
            FsKind::Dir if !last => {}
            FsKind::File if last => return Ok(true),
            FsKind::Dir => return Err(Error::NotAFile(p)),
            FsKind::File => return Err(Error::NotAFile(p)),
            FsKind::Other => {
                return Err(if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                    Error::Link(p)
                } else {
                    Error::NotAFile(p)
                });
            }
        }
    }
    Ok(false)
}

/// Free bytes on the drive of `p` (its nearest existing folder).
pub fn free_space(p: &Path) -> Option<u64> {
    let mut d = p.to_path_buf();
    while walk::kind_of(&d) != FsKind::Dir {
        if !d.pop() {
            return None;
        }
    }
    let c = CString::new(d.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs writes only into the struct it is given; `c` is a valid C string.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return None;
        }
        Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
    }
}

/// Rename `from` to `to` only if `to` isn't there (atomic). Falls back to a hard link (which
/// also never replaces) where the drive doesn't do RENAME_NOREPLACE.
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    let a = CString::new(from.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    let b = CString::new(to.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: both are valid C strings; renameat2 only reads them.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    if matches!(e.raw_os_error(), Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::ENOTSUP)) {
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)?;
        return Ok(());
    }
    Err(e)
}

// ---- restoring -------------------------------------------------------------------------------

/// Restore `req.backup` (see the module notes).
pub fn restore(req: &Request, faults: Faults) -> Result<Restored, Error> {
    if let Some(r) = recover(req.journal_dir)
        && !r.settled
    {
        return Err(Error::Pending(r.message()));
    }
    // 1. The backup, whole and checked.
    let index = archive::verify(req.backup).map_err(|e| Error::Unreadable(e.to_string()))?;
    if index.format > archive::FORMAT {
        return Err(Error::Newer);
    }
    let canon = |v: &[PathBuf]| -> Vec<PathBuf> {
        v.iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())).collect()
    };
    let allowed = canon(&req.allowed);
    let never = canon(&req.never);
    let roots: Vec<PathBuf> = index.roots.iter().map(|r| PathBuf::from(&r.path)).collect();
    for root in &roots {
        let inside = allowed.iter().any(|a| root.starts_with(a) && root != a);
        let barred = never.iter().any(|n| root.starts_with(n) || n.starts_with(root));
        if !plain_abs(root) || !inside || barred {
            return Err(Error::NotAllowed(root.clone()));
        }
        check_root(root)?;
    }
    // Every file: a plain path, where a file may go.
    struct Todo {
        dest: PathBuf,
        root: usize,
        exists: bool,
    }
    let mut todo = vec![];
    for f in &index.files {
        let dest = index.dest(f).ok_or_else(|| Error::Unreadable(format!("{} isn't a plain path", f.rel)))?;
        let exists = check_dest(&roots[f.root], &dest)?;
        todo.push(Todo { dest, root: f.root, exists });
    }
    (req.idle)().map_err(Error::Running)?;

    // 2. The saves there now that the backup has too (what a restore can change), backed up first.
    let mut now_there = walk::Found::default();
    for (t, f) in todo.iter().zip(&index.files) {
        if t.exists
            && let Some(rel) = archive::plain_rel(&f.rel)
        {
            now_there.roots.entry(roots[t.root].clone()).or_default().insert(rel);
        }
    }
    let plan = archive::Plan {
        game: index.game.clone(),
        kind: Kind::BeforeRestore,
        created: req.now,
        roots: now_there
            .roots
            .iter()
            .map(|(root, files)| archive::RootIn {
                path: root.clone(),
                portable: index
                    .roots
                    .iter()
                    .find(|r| Path::new(&r.path) == root)
                    .map(|r| r.portable.clone())
                    .unwrap_or_default(),
                files: files.iter().cloned().collect(),
            })
            .collect(),
        skipped: vec![],
    };
    let current_bytes: u64 = now_there
        .roots
        .iter()
        .flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)))
        .filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.len()))
        .sum();
    // What is there now, by destination → hash (from the undo backup's index).
    let mut undo = None;
    let mut old_sha = std::collections::HashMap::new();
    if now_there.file_count() > 0 {
        let free = free_space(req.folder).unwrap_or(u64::MAX);
        if free < current_bytes + STAGE_MARGIN {
            return Err(Error::Space(req.folder.to_path_buf(), current_bytes + STAGE_MARGIN, free));
        }
        let dir = super::store::game_dir(req.folder, &index.game);
        let path = super::store::new_path(&dir, req.now);
        let made = archive::write(&path, &plan).map_err(|e| Error::Undo(e.to_string()))?;
        for f in &made.files {
            if let Some(d) = made.dest(f) {
                old_sha.insert(d, f.sha256.clone());
            }
        }
        undo = Some(path);
    }
    let left_alone = {
        let mut there = walk::Found::default();
        for root in &roots {
            if walk::kind_of(root) == FsKind::Dir {
                walk::walk(&walk::Pattern { base: root.clone(), rest: vec![], ci: false }, &[], &mut there);
            }
        }
        let dests: std::collections::HashSet<&PathBuf> = todo.iter().map(|t| &t.dest).collect();
        there.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).filter(|d| !dests.contains(d)).count()
    };
    // Files already the same are left as they are.
    let changes: Vec<(usize, &Todo)> = todo
        .iter()
        .enumerate()
        .filter(|(i, t)| !t.exists || old_sha.get(&t.dest) != Some(&index.files[*i].sha256))
        .collect();
    if changes.is_empty() {
        return Ok(Restored { written: 0, same: true, undo, left_alone });
    }
    // Room for the staged files on each drive.
    let mut need: std::collections::HashMap<usize, u64> = Default::default();
    for (i, t) in &changes {
        *need.entry(t.root).or_default() += index.files[*i].size;
    }
    for (root, bytes) in &need {
        let free = free_space(&roots[*root]).unwrap_or(u64::MAX);
        if free < bytes + STAGE_MARGIN {
            return Err(Error::Space(roots[*root].clone(), bytes + STAGE_MARGIN, free));
        }
    }

    // 3. Stage and verify. The journal names the staging folders before they exist.
    let token = format!("{STAGE_PREFIX}{}-{}", std::process::id(), req.now);
    let mut j = Journal {
        game: index.game.name.clone(),
        backup: req.backup.to_path_buf(),
        state: State::Staging,
        stages: need.keys().map(|r| roots[*r].join(&token)).collect(),
        created: vec![],
        entries: vec![],
    };
    j.stages.sort();
    // The folders to make: missing save folders, and the folders on the way to new files.
    let mut to_make: Vec<PathBuf> = vec![];
    for (_, t) in &changes {
        let root = &roots[t.root];
        let mut chain = vec![];
        let mut d = t.dest.parent().map(Path::to_path_buf);
        while let Some(p) = d {
            if walk::kind_of(&p) == FsKind::Dir {
                break;
            }
            chain.push(p.clone());
            if &p == root {
                // Its missing parents too.
                let mut up = p.parent().map(Path::to_path_buf);
                while let Some(u) = up {
                    if walk::kind_of(&u) == FsKind::Dir {
                        break;
                    }
                    chain.push(u.clone());
                    up = u.parent().map(Path::to_path_buf);
                }
                break;
            }
            d = p.parent().map(Path::to_path_buf);
        }
        for c in chain.into_iter().rev() {
            if !to_make.contains(&c) {
                to_make.push(c);
            }
        }
    }
    to_make.sort_by_key(|p| p.components().count());
    j.created = to_make.clone();
    write_journal(req.journal_dir, &j).map_err(|e| Error::Stage(e.to_string()))?;
    let fail_stage = |j: &Journal, why: String| {
        tidy_after(j);
        let _ = std::fs::remove_file(journal_path(req.journal_dir));
        Error::Stage(why)
    };
    // Save folders that are missing are made now (the staging folder lives in them).
    for d in &to_make {
        if roots.iter().any(|r| r.starts_with(d)) && walk::kind_of(d) == FsKind::Missing {
            std::fs::create_dir(d).map_err(|e| fail_stage(&j, e.to_string()))?;
        }
    }
    for s in &j.stages {
        std::fs::create_dir(s).map_err(|e| fail_stage(&j, format!("{}: {e}", s.display())))?;
    }
    let mut reader = Reader::open(req.backup).map_err(|e| fail_stage(&j, e.to_string()))?;
    for (n, (i, t)) in changes.iter().enumerate() {
        let rec = &index.files[*i];
        let stage = roots[t.root].join(&token);
        let staged = stage.join(format!("{n}"));
        let aside = stage.join(format!("{n}.old"));
        let step = (|| -> Result<(), String> {
            match faults.at(Point::Stage(n)) {
                Err(Err(Stop)) => return Err("stopped".into()),
                Err(Ok(e)) => return Err(e.to_string()),
                Ok(()) => {}
            }
            stage_file(&mut reader, rec, &staged)
        })();
        if let Err(why) = step {
            if faults.crash == Some(Point::Stage(n)) {
                return Err(Error::Stage("stopped".into()));
            }
            return Err(fail_stage(&j, why));
        }
        j.entries.push(Entry {
            dest: t.dest.clone(),
            staged,
            aside,
            new_sha: rec.sha256.clone(),
            had_original: t.exists,
        });
    }
    for s in &j.stages {
        archive::sync_dir(Some(s));
    }
    if let Err(why) = (req.idle)() {
        let _ = fail_stage(&j, String::new());
        return Err(Error::Running(why));
    }

    // 4. Swap, journal first.
    j.state = State::Swapping;
    write_journal(req.journal_dir, &j).map_err(|e| fail_stage(&j, e.to_string()))?;
    for d in &to_make {
        if walk::kind_of(d) == FsKind::Missing
            && let Err(e) = std::fs::create_dir(d)
        {
            let back = rollback(&j, 0, req.journal_dir);
            return Err(Error::Swap(e.to_string(), back));
        }
    }
    for (n, e) in j.entries.iter().enumerate() {
        let step = (|| -> Result<(), Result<std::io::Error, Stop>> {
            if e.had_original {
                faults.at(Point::Aside(n))?;
                // Still a plain file (the check above); never move a link.
                if walk::kind_of(&e.dest) != FsKind::File {
                    return Err(Ok(std::io::Error::other(format!("{} changed", e.dest.display()))));
                }
                rename_noreplace(&e.dest, &e.aside).map_err(Ok)?;
            }
            faults.at(Point::Place(n))?;
            if let Err(err) = rename_noreplace(&e.staged, &e.dest) {
                if e.had_original {
                    // Put this one back at once.
                    let _ = std::fs::rename(&e.aside, &e.dest);
                }
                return Err(Ok(err));
            }
            Ok(())
        })();
        match step {
            Ok(()) => {}
            Err(Err(Stop)) => return Err(Error::Swap("stopped".into(), false)),
            Err(Ok(err)) => {
                let back = rollback(&j, n + 1, req.journal_dir);
                return Err(Error::Swap(err.to_string(), back));
            }
        }
    }
    let mut dirs: Vec<&Path> = j.entries.iter().filter_map(|e| e.dest.parent()).collect();
    dirs.sort();
    dirs.dedup();
    for d in dirs {
        archive::sync_dir(Some(d));
    }

    // 5. Commit.
    match faults.at(Point::Commit) {
        Err(Err(Stop)) => return Err(Error::Swap("stopped".into(), false)),
        Err(Ok(err)) => {
            let back = rollback(&j, j.entries.len(), req.journal_dir);
            return Err(Error::Swap(err.to_string(), back));
        }
        Ok(()) => {}
    }
    j.state = State::Committed;
    if let Err(err) = write_journal(req.journal_dir, &j) {
        let back = rollback(&j, j.entries.len(), req.journal_dir);
        return Err(Error::Swap(err.to_string(), back));
    }
    // The set-aside originals are in the undo backup; the staging folders go, and the journal.
    for s in &j.stages {
        let _ = std::fs::remove_dir_all(s);
    }
    let _ = std::fs::remove_file(journal_path(req.journal_dir));
    archive::sync_dir(Some(req.journal_dir));
    Ok(Restored { written: j.entries.len(), same: false, undo, left_alone })
}

/// Undo the first `done` entries in reverse, then tidy. true when everything is back (the
/// journal is then removed; otherwise it stays for [`recover`]).
fn rollback(j: &Journal, done: usize, journal_dir: &Path) -> bool {
    let mut ok = true;
    for e in j.entries[..done.min(j.entries.len())].iter().rev() {
        if let Err(Undone::Failed) = undo_entry(e) {
            ok = false;
        }
    }
    if ok {
        tidy_after(j);
        let _ = std::fs::remove_file(journal_path(journal_dir));
        archive::sync_dir(Some(journal_dir));
    }
    ok
}

/// Write one file of the backup to `staged` (new), flush it, give it its time and mode, and
/// read it back.
fn stage_file(reader: &mut Reader, rec: &archive::FileRec, staged: &Path) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(staged)
        .map_err(|e| e.to_string())?;
    {
        let mut w = std::io::BufWriter::with_capacity(256 * 1024, &mut f);
        reader.extract(rec, &mut w).map_err(|e| e.to_string())?;
        w.flush().map_err(|e| e.to_string())?;
    }
    let when = std::time::UNIX_EPOCH
        .checked_add(std::time::Duration::new(rec.mtime.max(0) as u64, rec.mtime_nsec.min(999_999_999)))
        .unwrap_or(std::time::UNIX_EPOCH);
    let _ = f.set_times(std::fs::FileTimes::new().set_modified(when));
    let _ = f.set_permissions(std::fs::Permissions::from_mode((rec.mode & 0o777) | 0o600));
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    let m = std::fs::symlink_metadata(staged).map_err(|e| e.to_string())?;
    if m.size() != rec.size || sha_of(staged).as_deref() != Some(rec.sha256.as_str()) {
        return Err(format!("{} didn't read back correctly", rec.rel));
    }
    Ok(())
}

/// The index of a backup without checking its files (listing).
pub fn peek(backup: &Path) -> std::io::Result<Index> {
    archive::read_index(backup)
}

#[cfg(test)]
mod tests;
