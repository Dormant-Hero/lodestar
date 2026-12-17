//! Installing, checking and reverting (see the rules at the top of `game_files.rs`).

use super::guard::{self, Kind, kind_of};
use super::*;
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};

/// Room kept free on a drive beyond what is written there.
const MARGIN: u64 = 16 * 1024 * 1024;
/// Suffix of a file being written beside its place.
const TEMP_SUFFIX: &str = ".lodestar-new";

/// Made-up failures for the tests (production passes `Faults::default()`).
#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// The process "dies" after this many files are in place: no clean-up at all.
    pub crash_after_files: Option<usize>,
    /// Writing file number N fails (as a full disk would).
    pub fail_write_at: Option<usize>,
    /// Saving the backup of an original fails.
    pub fail_backup: bool,
    /// The process "dies" during a revert after this many files were settled.
    pub crash_revert_after: Option<usize>,
    /// Leave half a temporary file beside file number N, then "die".
    pub partial_write_at: Option<usize>,
}

/// What an install would do, without changing anything.
pub fn preview(req: &Request) -> Result<Preview, Error> {
    Ok(plan(req)?.0)
}

struct Planned {
    entries: Vec<Entry>,
    sources: Vec<PathBuf>,
}

fn plan(req: &Request) -> Result<(Preview, Planned), Error> {
    let target = guard::check_target(req.target, req.game_root)?;
    let mut seen = std::collections::HashSet::new();
    let mut pv = Preview { target: target.clone(), ..Default::default() };
    let mut planned = Planned { entries: vec![], sources: vec![] };
    for c in req.changes {
        if !seen.insert(c.rel.to_string_lossy().to_lowercase()) {
            return Err(Error::Unsafe(c.rel.clone(), "it is in the list twice".into()));
        }
        if kind_of(&c.source) != Kind::File {
            return Err(Error::Unsafe(c.rel.clone(), "its downloaded copy is missing".into()));
        }
        let new_sha = sha_file(&c.source)
            .ok_or_else(|| Error::Unsafe(c.rel.clone(), "its downloaded copy can't be read".into()))?;
        let size = std::fs::metadata(&c.source).map(|m| m.len()).unwrap_or(0);
        let exists = guard::check_dest(&target, &c.rel)?;
        let (action, original) = if exists {
            let p = target.join(&c.rel);
            let st = stamp_of(&p).ok_or_else(|| Error::Unsafe(c.rel.clone(), "the file there can't be read".into()))?;
            (Action::Replaced, Some(st))
        } else {
            (Action::Added, None)
        };
        let mode = original.as_ref().map(|o| o.mode).unwrap_or(0o644);
        // Folders on the way that aren't there yet, parents first.
        let mut dir = PathBuf::new();
        if let Some(parent) = c.rel.parent() {
            for part in parent.components() {
                dir.push(part);
                if kind_of(&target.join(&dir)) == Kind::Missing && !pv.new_dirs.contains(&dir) {
                    pv.new_dirs.push(dir.clone());
                }
            }
        }
        match action {
            Action::Added => pv.added.push(c.rel.clone()),
            Action::Replaced => pv.replaced.push(c.rel.clone()),
        }
        pv.bytes += size;
        let backup = (action == Action::Replaced).then(|| PathBuf::from(planned.entries.len().to_string()));
        planned.entries.push(Entry {
            rel: c.rel.clone(),
            action,
            new: Stamp { sha256: new_sha, size, mode, mtime: None },
            original,
            backup,
            editable: c.editable,
        });
        planned.sources.push(c.source.clone());
    }
    Ok((pv, planned))
}

/// Put the files in place (see the module rules). On any failure or a cancel, everything done
/// is undone before this returns.
pub fn install(store: &Store, req: &Request, cancel: &AtomicBool, faults: &Faults) -> Result<Installed, Error> {
    match store.journal() {
        Ok(None) => {}
        Ok(Some(_)) => return Err(Error::AlreadyInstalled),
        Err(e) => return Err(Error::Journal(e)),
    }
    let (pv, planned) = plan(req)?;
    let target = pv.target.clone();
    // Room: the new files in the game's folder, the originals in Lodestar's.
    let need_game = pv.bytes + MARGIN;
    if let Some(free) = free_space(&target)
        && free < need_game
    {
        return Err(Error::NotEnoughSpace { need: need_game, free });
    }
    let backup_bytes: u64 = planned.entries.iter().filter_map(|e| e.original.as_ref()).map(|o| o.size).sum();
    if backup_bytes > 0
        && let Some(free) = free_space(&store.dir)
        && free < backup_bytes + MARGIN
    {
        return Err(Error::NotEnoughSpace { need: backup_bytes + MARGIN, free });
    }

    // Backups first, each read back by hash. A stray backups folder (a crash before any journal
    // was saved) is ours and holds nothing anyone needs.
    let backups = store.backups_dir();
    let _ = std::fs::remove_dir_all(&backups);
    for e in planned.entries.iter().filter(|e| e.action == Action::Replaced) {
        let (Some(orig), Some(name)) = (&e.original, &e.backup) else { continue };
        let r = crate::fsutil::create_private_dir(&backups).map_err(|err| err.to_string()).and_then(|()| {
            if faults.fail_backup {
                return Err("no space left on device".to_string());
            }
            copy_checked(&target.join(&e.rel), &backups.join(name), 0o600, &orig.sha256, None)
        });
        if let Err(why) = r {
            let _ = std::fs::remove_dir_all(&backups);
            return Err(Error::Backup(e.rel.clone(), why));
        }
    }

    let mut journal = Journal {
        version: JOURNAL_VERSION,
        state: State::Installing,
        target: target.clone(),
        game_root: req.game_root.to_path_buf(),
        entries: planned.entries,
        made_dirs: pv.new_dirs.clone(),
        meta: req.meta.clone(),
        at: now(),
    };
    if let Err(e) = save_journal(store, &journal) {
        let _ = std::fs::remove_dir_all(&backups);
        return Err(Error::Journal(e.to_string()));
    }

    let fail = |path: PathBuf, why: String, journal: &Journal| {
        let undone = undo(store, journal, &Faults::default());
        Error::Write { path, why, undone: Box::new(undone) }
    };
    for d in &journal.made_dirs {
        let p = target.join(d);
        if kind_of(&p) == Kind::Missing
            && let Err(e) = std::fs::create_dir(&p)
        {
            return Err(fail(d.clone(), e.to_string(), &journal));
        }
        if kind_of(&p) != Kind::Dir {
            return Err(fail(d.clone(), "something other than a folder is there".into(), &journal));
        }
    }
    for (i, e) in journal.entries.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            let undone = undo(store, &journal, &Faults::default());
            return Err(Error::Cancelled { undone: Box::new(undone) });
        }
        if faults.crash_after_files == Some(i) {
            return Err(Error::Crashed);
        }
        if faults.partial_write_at == Some(i) {
            let tmp = temp_of(&target.join(&e.rel));
            let _ = std::fs::write(&tmp, b"half a fi");
            return Err(Error::Crashed);
        }
        if faults.fail_write_at == Some(i) {
            return Err(fail(e.rel.clone(), "no space left on device".into(), &journal));
        }
        if let Err(why) = place(&target, e, &planned.sources[i]) {
            return Err(fail(e.rel.clone(), why, &journal));
        }
    }
    sync_dirs(&target, &journal);
    journal.state = State::Installed;
    for e in journal.entries.iter_mut() {
        e.new.mtime = std::fs::symlink_metadata(target.join(&e.rel)).ok().map(|m| (m.mtime(), m.mtime_nsec() as u32));
    }
    if let Err(e) = save_journal(store, &journal) {
        let undone = undo(store, &journal, &Faults::default());
        return Err(Error::Write { path: store.journal_path(), why: e.to_string(), undone: Box::new(undone) });
    }
    let replaced = journal.entries.iter().filter(|e| e.action == Action::Replaced).count();
    Ok(Installed { added: journal.entries.len() - replaced, replaced })
}

/// Write one file beside its place, check it, and rename it in.
fn place(target: &Path, e: &Entry, source: &Path) -> Result<(), String> {
    let dest = target.join(&e.rel);
    // The place must still be what the plan saw (nothing swapped in a link meanwhile).
    let exists = guard::check_dest(target, &e.rel).map_err(|err| err.to_string())?;
    match (&e.action, exists) {
        (Action::Added, true) => return Err("a file appeared there meanwhile".into()),
        (Action::Replaced, false) => return Err("the original disappeared meanwhile".into()),
        (Action::Replaced, true) => {
            let orig = e.original.as_ref().map(|o| o.sha256.as_str());
            if sha_file(&dest).as_deref() != orig {
                return Err("the original changed meanwhile".into());
            }
        }
        _ => {}
    }
    let tmp = temp_of(&dest);
    copy_checked(source, &tmp, e.new.mode, &e.new.sha256, None)?;
    let r = match e.action {
        Action::Added => rename_noreplace(&tmp, &dest),
        Action::Replaced => std::fs::rename(&tmp, &dest),
    };
    if let Err(err) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

/// Revert an install (or settle an interrupted one). The journal and backups go once every
/// file is settled; what couldn't be put back is named in the result.
pub fn revert(store: &Store, faults: &Faults) -> Result<Reverted, String> {
    let Some(j) = store.journal()? else { return Ok(Reverted::default()) };
    Ok(undo(store, &j, faults))
}

/// At start (and before any change for the game): finish an install or revert that was cut
/// off, by undoing it. None when there is nothing to settle.
pub fn recover(store: &Store) -> Option<Reverted> {
    match store.journal() {
        Ok(Some(j)) if j.state != State::Installed => Some(undo(store, &j, &Faults::default())),
        Ok(_) => None,
        Err(e) => {
            log::warn!("game files: {}: {e}", store.dir.display());
            None
        }
    }
}

/// Forget an install whose game is gone (its journal and backups only; the game's folder is
/// never touched).
fn forget(store: &Store) -> std::io::Result<()> {
    match std::fs::remove_dir_all(&store.dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn undo(store: &Store, journal: &Journal, faults: &Faults) -> Reverted {
    let mut out = Reverted::default();
    let target = &journal.target;
    if kind_of(target) != Kind::Dir {
        out.folder_gone = true;
        let _ = forget(store);
        return out;
    }
    if journal.state != State::Reverting {
        let mut j = journal.clone();
        j.state = State::Reverting;
        if let Err(err) = save_journal(store, &j) {
            // Without the record, a cut-off revert couldn't be finished later: don't start.
            let why = format!("Lodestar couldn't save its record of the changes ({err})");
            out.left = journal.entries.iter().map(|e| (e.rel.clone(), Left::Failed(why.clone()))).collect();
            return out;
        }
    }
    let backups = store.backups_dir();
    let mut keep_backups = vec![];
    for (i, e) in journal.entries.iter().enumerate().rev() {
        if faults.crash_revert_after == Some(journal.entries.len() - 1 - i) {
            return out;
        }
        let dest = target.join(&e.rel);
        // A leftover temporary file of ours (a write cut off halfway).
        let tmp = temp_of(&dest);
        if kind_of(&tmp) == Kind::File {
            let _ = std::fs::remove_file(&tmp);
        }
        let here = match guard::check_dest(target, &e.rel) {
            Ok(true) => sha_file(&dest),
            Ok(false) => None,
            Err(err) => {
                out.left.push((e.rel.clone(), Left::Failed(err.to_string())));
                keep_backups.push(i);
                continue;
            }
        };
        match e.action {
            Action::Added => match here {
                None => {}
                Some(sha) if sha == e.new.sha256 || e.editable => match std::fs::remove_file(&dest) {
                    Ok(()) => out.removed.push(e.rel.clone()),
                    Err(err) => out.left.push((e.rel.clone(), Left::Failed(err.to_string()))),
                },
                Some(_) => out.left.push((e.rel.clone(), Left::Changed)),
            },
            Action::Replaced => {
                let Some(orig) = &e.original else { continue };
                match here {
                    Some(sha) if sha == orig.sha256 => out.restored.push(e.rel.clone()),
                    Some(ref sha) if *sha != e.new.sha256 && !e.editable => {
                        out.left.push((e.rel.clone(), Left::Changed));
                        keep_backups.push(i);
                    }
                    _ => {
                        let from = e.backup.as_ref().map(|b| backups.join(b));
                        match from.filter(|f| sha_file(f).as_deref() == Some(orig.sha256.as_str())) {
                            None => out.left.push((e.rel.clone(), Left::NoBackup)),
                            Some(from) => {
                                let tmp = temp_of(&dest);
                                let r = copy_checked(&from, &tmp, orig.mode, &orig.sha256, orig.mtime)
                                    .and_then(|()| std::fs::rename(&tmp, &dest).map_err(|e| e.to_string()));
                                match r {
                                    Ok(()) => out.restored.push(e.rel.clone()),
                                    Err(why) => {
                                        let _ = std::fs::remove_file(&tmp);
                                        out.left.push((e.rel.clone(), Left::Failed(why)));
                                        keep_backups.push(i);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for d in journal.made_dirs.iter().rev() {
        let p = target.join(d);
        match kind_of(&p) {
            Kind::Missing => {}
            Kind::Dir if std::fs::remove_dir(&p).is_ok() => {}
            _ => out.kept_dirs.push(d.clone()),
        }
    }
    sync_dirs(target, journal);
    // Keep the originals that couldn't be put back, out of the way of a later install.
    for i in keep_backups {
        let e = &journal.entries[i];
        let Some(b) = &e.backup else { continue };
        let name = e.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let kept = store.dir.join(format!("kept-{}", journal.at)).join(format!("{i}-{name}"));
        if kept.parent().is_some_and(|p| crate::fsutil::create_private_dir(p).is_ok())
            && std::fs::rename(backups.join(b), &kept).is_ok()
        {
            out.kept_backups.push(kept);
        }
    }
    let _ = std::fs::remove_dir_all(&backups);
    let _ = std::fs::remove_file(store.journal_path());
    // Only when empty: kept originals stay.
    let _ = std::fs::remove_dir(&store.dir);
    out
}

/// Whether the files are still the ones Lodestar wrote: size and modified time first, a hash
/// only for a file whose stats changed.
pub fn check(store: &Store) -> Check {
    let j = match store.journal() {
        Ok(None) => return Check::NotInstalled,
        Ok(Some(j)) => j,
        Err(_) => return Check::Unfinished,
    };
    if j.state != State::Installed {
        return Check::Unfinished;
    }
    if kind_of(&j.target) != Kind::Dir {
        return Check::FolderGone;
    }
    let (mut missing, mut different) = (vec![], vec![]);
    for e in &j.entries {
        let p = j.target.join(&e.rel);
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            missing.push(e.rel.clone());
            continue;
        };
        let same_stats =
            m.file_type().is_file() && m.len() == e.new.size && e.new.mtime == Some((m.mtime(), m.mtime_nsec() as u32));
        let changed = !m.file_type().is_file()
            || (!same_stats && !e.editable && sha_file(&p).as_deref() != Some(e.new.sha256.as_str()));
        if changed {
            different.push(e.rel.clone());
        }
    }
    if missing.is_empty() && different.is_empty() { Check::Intact } else { Check::Changed { missing, different } }
}

// ---- helpers ---------------------------------------------------------------------------------

fn save_journal(store: &Store, j: &Journal) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(j).map_err(std::io::Error::other)?;
    crate::fsutil::write_atomic_private(&store.journal_path(), &bytes)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `.<name>.lodestar-new` beside `dest`.
fn temp_of(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dest.with_file_name(format!(".{name}{TEMP_SUFFIX}"))
}

pub(super) fn sha_file(p: &Path) -> Option<String> {
    crate::saves::archive::sha_file(p)
}

fn stamp_of(p: &Path) -> Option<Stamp> {
    let m = std::fs::symlink_metadata(p).ok()?;
    Some(Stamp {
        sha256: sha_file(p)?,
        size: m.len(),
        mode: m.permissions().mode() & 0o7777,
        mtime: Some((m.mtime(), m.mtime_nsec() as u32)),
    })
}

/// Copy `from` to a new file `to` (never replacing one; a leftover of ours is removed first),
/// flushed to disk, and check it hashes to `sha`. `mtime` is set on the copy when given.
fn copy_checked(from: &Path, to: &Path, mode: u32, sha: &str, mtime: Option<(i64, u32)>) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if kind_of(to) == Kind::File {
        let _ = std::fs::remove_file(to);
    }
    let r = (|| -> std::io::Result<String> {
        let mut src = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(from)?;
        let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            h.update(&buf[..n]);
            dst.write_all(&buf[..n])?;
        }
        dst.set_permissions(std::fs::Permissions::from_mode(mode))?;
        if let Some((s, ns)) = mtime {
            let t = std::time::UNIX_EPOCH + std::time::Duration::new(s.max(0) as u64, ns);
            dst.set_times(std::fs::FileTimes::new().set_modified(t))?;
        }
        dst.sync_all()?;
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    })();
    match r {
        Ok(got) if got == sha => Ok(()),
        Ok(_) => {
            let _ = std::fs::remove_file(to);
            Err("the copy doesn't match the original".into())
        }
        Err(e) => {
            if kind_of(to) == Kind::File {
                let _ = std::fs::remove_file(to);
            }
            Err(e.to_string())
        }
    }
}

/// Flush the folders that changed, so the renames survive a power cut.
fn sync_dirs(target: &Path, j: &Journal) {
    let mut dirs: Vec<PathBuf> = vec![target.to_path_buf()];
    for e in &j.entries {
        if let Some(p) = target.join(&e.rel).parent() {
            dirs.push(p.to_path_buf());
        }
    }
    dirs.sort();
    dirs.dedup();
    for d in dirs {
        if let Ok(f) = std::fs::File::open(&d) {
            let _ = f.sync_all();
        }
    }
}

fn free_space(p: &Path) -> Option<u64> {
    crate::saves::restore::free_space(p)
}

/// Rename `from` to `to` only if `to` isn't there (atomic); a hard link where the drive has no
/// RENAME_NOREPLACE.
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
        return std::fs::remove_file(from);
    }
    Err(e)
}
