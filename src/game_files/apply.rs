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
    /// The staged copy of file number N changes just before it is written.
    pub tamper_source_at: Option<usize>,
    /// The game's own file at the place of file number N changes just before it is replaced.
    pub change_original_at: Option<usize>,
    /// During a revert, the game's folder goes away (a drive unplugged) once this many files
    /// were settled: it is renamed to `<folder>.away`.
    pub vanish_revert_after: Option<usize>,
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
    if req.expect.is_some_and(|agreed| *agreed != pv) {
        return Err(Error::FolderChanged);
    }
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
    // The backups' names must survive a power cut as surely as the files they copy.
    if let Ok(d) = std::fs::File::open(&backups) {
        let _ = d.sync_all();
    }

    let mut journal = Journal {
        version: JOURNAL_VERSION,
        state: State::Installing,
        target: target.clone(),
        // Its real path, like the target's, so a later move can be followed from one to the other.
        game_root: std::fs::canonicalize(req.game_root).unwrap_or_else(|_| req.game_root.to_path_buf()),
        entries: planned.entries,
        made_dirs: pv.new_dirs.clone(),
        meta: req.meta.clone(),
        at: now(),
        unfinished: false,
        dev: std::fs::metadata(&target).ok().map(|m| m.dev()),
        fs: fs_id(&target),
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
        if faults.tamper_source_at == Some(i) {
            let _ = std::fs::write(&planned.sources[i], b"changed after the plan");
        }
        if faults.change_original_at == Some(i) {
            let _ = std::fs::write(target.join(&e.rel), b"the game's own update");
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

/// The game is gone for good (the player says so): Lodestar's record of it is set aside, and
/// its copies of the game's original files are kept, never deleted, in a `kept-<time>` folder
/// of the store (returned when there were any). The game's folder is never touched.
pub fn forget_keeping(store: &Store) -> Result<Option<PathBuf>, String> {
    let backups = store.backups_dir();
    let has_backups = std::fs::read_dir(&backups).is_ok_and(|mut d| d.next().is_some());
    let has_journal = kind_of(&store.journal_path()) == Kind::File;
    if !has_backups && !has_journal {
        let _ = std::fs::remove_dir(&backups);
        return Ok(None);
    }
    let mut kept = store.dir.join(format!("kept-{}", now()));
    for n in 1.. {
        if kind_of(&kept) == Kind::Missing {
            break;
        }
        kept = store.dir.join(format!("kept-{}-{n}", now()));
    }
    crate::fsutil::create_private_dir(&kept).map_err(|e| e.to_string())?;
    // The originals first: a record without them is still safe to read, the other way round
    // a later install would take them for leftovers.
    if has_backups {
        std::fs::rename(&backups, kept.join("originals")).map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_dir(&backups);
    }
    if has_journal {
        std::fs::rename(store.journal_path(), kept.join("record.json")).map_err(|e| e.to_string())?;
    }
    if let Ok(d) = std::fs::File::open(&store.dir) {
        let _ = d.sync_all();
    }
    Ok(has_backups.then_some(kept))
}

/// The game moved (Steam's "Move install folder", a new library drive): point the record at
/// `new_target` when every file there is exactly what Lodestar wrote. Nothing in either folder
/// is changed.
pub fn relocate(store: &Store, new_target: &Path, new_root: &Path) -> Result<(), String> {
    let mut j = store.journal()?.ok_or("there is nothing to move")?;
    if j.state != State::Installed {
        return Err("a change was cut off; it is settled first".into());
    }
    let target = guard::check_target(new_target, new_root).map_err(|e| e.to_string())?;
    for e in &j.entries {
        let p = target.join(&e.rel);
        if !guard::check_dest(&target, &e.rel).map_err(|e| e.to_string())?
            || (!e.editable && sha_file(&p).as_deref() != Some(e.new.sha256.as_str()))
        {
            return Err(format!("{} there isn't the file Lodestar put in", e.rel.display()));
        }
    }
    j.dev = std::fs::metadata(&target).ok().map(|m| m.dev());
    j.fs = fs_id(&target);
    j.target = target;
    j.game_root = new_root.to_path_buf();
    save_journal(store, &j).map_err(|e| e.to_string())
}

fn undo(store: &Store, journal: &Journal, faults: &Faults) -> Reverted {
    let mut out = Reverted::default();
    let target = &journal.target;
    // Not there, can't be read, or not the folder the files went into (maybe moved, or a drive
    // not mounted yet). Nothing is changed and nothing is forgotten; the originals stay with
    // the record.
    let Some(dev) = folder_dev(target).filter(|_| same_folder(journal, sha_file)) else {
        out.folder_gone = true;
        return out;
    };
    if journal.state != State::Reverting {
        let mut j = journal.clone();
        j.state = State::Reverting;
        if let Err(err) = save_journal(store, &j) {
            // Without the record, a cut-off revert couldn't be finished later: don't start.
            let why = format!("Lodestar couldn't save its record of the changes ({err})");
            out.left = journal.entries.iter().map(|e| (e.rel.clone(), Left::Failed(why.clone()))).collect();
            out.record_kept = true;
            return out;
        }
    }
    let backups = store.backups_dir();
    // Originals of files a game update replaced since: kept out of the way, never put back.
    let mut keep_backups = vec![];
    // Entries not settled (their file, and backup, stay recorded for another try).
    let mut unsettled = vec![];
    for (i, e) in journal.entries.iter().enumerate().rev() {
        if faults.crash_revert_after == Some(journal.entries.len() - 1 - i) {
            return out;
        }
        if faults.vanish_revert_after == Some(journal.entries.len() - 1 - i) {
            let _ = std::fs::rename(target, target.with_extension("away"));
        }
        let dest = target.join(&e.rel);
        // A leftover temporary file of ours (a write cut off halfway).
        let tmp = temp_of(&dest);
        if kind_of(&tmp) == Kind::File {
            let _ = std::fs::remove_file(&tmp);
        }
        let here = match guard::check_dest(target, &e.rel) {
            Ok(true) => match sha_file(&dest) {
                Some(sha) => Some(sha),
                // There but unreadable (a failing disk): never taken for already gone.
                None => {
                    out.left.push((e.rel.clone(), Left::Failed("it couldn't be read".into())));
                    unsettled.push(i);
                    continue;
                }
            },
            Ok(false) => None,
            Err(err) => {
                out.left.push((e.rel.clone(), Left::Failed(err.to_string())));
                unsettled.push(i);
                continue;
            }
        };
        match e.action {
            Action::Added => match here {
                None => {}
                Some(sha) if sha == e.new.sha256 || e.editable => match std::fs::remove_file(&dest) {
                    Ok(()) => out.removed.push(e.rel.clone()),
                    Err(err) => {
                        out.left.push((e.rel.clone(), Left::Failed(err.to_string())));
                        unsettled.push(i);
                    }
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
                            None => {
                                out.left.push((e.rel.clone(), Left::NoBackup));
                                unsettled.push(i);
                            }
                            Some(from) => {
                                let tmp = temp_of(&dest);
                                let r = copy_checked(&from, &tmp, orig.mode, &orig.sha256, orig.mtime)
                                    .and_then(|()| std::fs::rename(&tmp, &dest).map_err(|e| e.to_string()));
                                match r {
                                    Ok(()) => out.restored.push(e.rel.clone()),
                                    Err(why) => {
                                        let _ = std::fs::remove_file(&tmp);
                                        out.left.push((e.rel.clone(), Left::Failed(why)));
                                        unsettled.push(i);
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
    // A file found missing may only have been on a drive that went away meanwhile: nothing is
    // forgotten unless the folder is still the same one. The record (still "reverting") and
    // every original stay for the next try.
    if folder_dev(target) != Some(dev) {
        out.folder_gone = true;
        return out;
    }
    sync_dirs(target, journal);
    // Keep the originals of files changed since, out of the way of a later install. One that
    // can't be moved stays recorded, with its backup.
    for i in keep_backups {
        let e = &journal.entries[i];
        let Some(b) = &e.backup else { continue };
        let name = e.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Named after the backup, unique in this install (indexes change when a record of
        // what is left is saved).
        let kept = store.dir.join(format!("kept-{}", journal.at)).join(format!("{}-{name}", b.display()));
        let from = backups.join(b);
        // Moved by an earlier try of this revert.
        let moved = kind_of(&from) == Kind::Missing && kind_of(&kept) == Kind::File;
        if moved
            || kept.parent().is_some_and(|p| crate::fsutil::create_private_dir(p).is_ok())
                && std::fs::rename(&from, &kept).is_ok()
        {
            out.kept_backups.push(kept);
        } else {
            unsettled.push(i);
        }
    }
    // A backup goes only once its file is settled; with anything unsettled the record stays,
    // holding just what is still in the game's folder.
    let backups_except = |skip: &[usize]| -> Vec<PathBuf> {
        journal
            .entries
            .iter()
            .enumerate()
            .filter(|(i, _)| !skip.contains(i))
            .filter_map(|(_, e)| e.backup.clone())
            .collect()
    };
    if unsettled.is_empty() {
        for b in backups_except(&[]) {
            let _ = std::fs::remove_file(backups.join(b));
        }
        let _ = std::fs::remove_dir(&backups);
        let _ = std::fs::remove_file(store.journal_path());
        // Only when empty: kept originals (and anything unknown) stay.
        let _ = std::fs::remove_dir(&store.dir);
        return out;
    }
    unsettled.sort_unstable();
    unsettled.dedup();
    let mut j = journal.clone();
    j.entries = unsettled.iter().map(|&i| journal.entries[i].clone()).collect();
    j.made_dirs = journal.made_dirs.iter().filter(|d| kind_of(&target.join(d)) == Kind::Dir).cloned().collect();
    j.state = State::Installed;
    j.unfinished = true;
    out.record_kept = true;
    match save_journal(store, &j) {
        Ok(()) => {
            for b in backups_except(&unsettled) {
                let _ = std::fs::remove_file(backups.join(b));
            }
        }
        // The cut-off revert's record stays, with every backup: the next start tries again.
        Err(e) => log::warn!("game files: {}: couldn't save the record: {e}", store.dir.display()),
    }
    out
}

/// Whether the files are still the ones Lodestar wrote: size and modified time first, a hash
/// only for a file whose stats changed.
pub fn check(store: &Store) -> Check {
    let j = match store.journal() {
        Ok(None) => return Check::NotInstalled,
        Ok(Some(j)) => j,
        Err(e) => return Check::Unreadable(e),
    };
    // First: whatever the record says, nothing can be done in a folder that isn't the one.
    let remembered = |p: &Path| std::fs::symlink_metadata(p).ok().and_then(|m| sha_remembered(p, &m));
    if folder_dev(&j.target).is_none() || !same_folder(&j, remembered) {
        return Check::FolderGone;
    }
    if j.state != State::Installed {
        return Check::Unfinished;
    }
    if j.unfinished {
        return Check::Partial;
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
            || (!same_stats && !e.editable && sha_remembered(&p, &m).as_deref() != Some(e.new.sha256.as_str()));
        if changed {
            different.push(e.rel.clone());
        }
    }
    if missing.is_empty() && different.is_empty() { Check::Intact } else { Check::Changed { missing, different } }
}

// ---- helpers ---------------------------------------------------------------------------------

/// The drive of `target` when it is a folder that can be listed.
fn folder_dev(target: &Path) -> Option<u64> {
    let m = std::fs::symlink_metadata(target).ok()?;
    (m.file_type().is_dir() && std::fs::read_dir(target).is_ok()).then(|| m.dev())
}

/// Whether `j.target` is provably the folder the files went into, so it is safe to put
/// originals back and forget them. A drive mounted at the game's folder itself, not mounted
/// yet, leaves an empty folder of another filesystem in its place: an original put back there
/// would be hidden once the drive mounts, with OptiScaler still beside the game. So: the same
/// filesystem (by the mount table; the device number only for a record without that, as it
/// changes across restarts), and at least one recorded file there as Lodestar wrote it or as
/// the original was (in any state when the record replaced a file, since a cut-off change
/// leaves those in one form or the other). On another filesystem only when every file is
/// exactly what Lodestar wrote.
fn same_folder(j: &Journal, sha: impl Fn(&Path) -> Option<String>) -> bool {
    let Some(dev) = folder_dev(&j.target) else { return false };
    let is = |e: &Entry, f: &dyn Fn(&str) -> bool| {
        let p = j.target.join(&e.rel);
        kind_of(&p) == Kind::File && sha(&p).is_some_and(|s| f(&s))
    };
    let other = match (&j.fs, fs_id(&j.target)) {
        (Some(was), Some(now)) => *was != now,
        _ => j.dev.is_some_and(|d| d != dev),
    };
    if other {
        return j.state == State::Installed
            && !j.entries.is_empty()
            && j.entries.iter().all(|e| {
                if e.editable { kind_of(&j.target.join(&e.rel)) == Kind::File } else { is(e, &|s| s == e.new.sha256) }
            });
    }
    // A cut-off change with only added files may have left none of them, and with nothing to
    // put back nothing can land in a stand-in: the filesystem decides.
    if j.state != State::Installed && !j.entries.iter().any(|e| e.action == Action::Replaced) {
        return true;
    }
    j.entries
        .iter()
        .filter(|e| !e.editable)
        .any(|e| is(e, &|s| s == e.new.sha256 || e.original.as_ref().is_some_and(|o| o.sha256 == s)))
}

/// The filesystem `p` is on, from `/proc/self/mountinfo`: the innermost mount holding it, as
/// its mount point, type, source (by UUID when the source is a disk that has one: a replugged
/// USB drive comes back as another /dev/sdX) and the folder of the filesystem mounted there (a
/// btrfs subvolume). None when it can't be told.
pub(super) fn fs_id(p: &Path) -> Option<String> {
    let p = std::fs::canonicalize(p).ok()?;
    let info = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let (point, kind, source, root) = mount_of(&info, &p)?;
    let source = disk_uuid(&source).unwrap_or(source);
    Some(format!("{point} {kind} {source} {root}"))
}

/// The innermost mount of `mountinfo` holding `p`: (mount point, type, source, root). The
/// last of mounts stacked on the same point wins, as it hides the others.
pub(super) fn mount_of(mountinfo: &str, p: &Path) -> Option<(String, String, String, String)> {
    let unescape =
        |s: &str| s.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\");
    let mut best: Option<(String, String, String, String)> = None;
    for line in mountinfo.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let Some(dash) = f.iter().position(|x| *x == "-") else { continue };
        let (Some(root), Some(point), Some(kind), Some(source)) =
            (f.get(3), f.get(4), f.get(dash + 1), f.get(dash + 2))
        else {
            continue;
        };
        let point = unescape(point);
        if !p.starts_with(&point) {
            continue;
        }
        if best.as_ref().is_none_or(|b| Path::new(&point).components().count() >= Path::new(&b.0).components().count())
        {
            best = Some((point, kind.to_string(), unescape(source), unescape(root)));
        }
    }
    best
}

/// `UUID=…` for a disk listed in /dev/disk/by-uuid.
fn disk_uuid(source: &str) -> Option<String> {
    if !source.starts_with("/dev/") {
        return None;
    }
    let dev = std::fs::canonicalize(source).ok()?;
    std::fs::read_dir("/dev/disk/by-uuid").ok()?.flatten().find_map(|e| {
        (std::fs::canonicalize(e.path()).ok()? == dev).then(|| format!("UUID={}", e.file_name().to_string_lossy()))
    })
}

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

/// [`sha_file`], remembered while the file's size, modified time and inode stay the same: the
/// launch check runs each frame a page shows it, and a file a game update replaced would be
/// hashed every time. Only for that check; installs and reverts always hash.
fn sha_remembered(p: &Path, m: &std::fs::Metadata) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    type Key = (PathBuf, u64, i64, u32, u64);
    static SEEN: Mutex<Option<HashMap<Key, String>>> = Mutex::new(None);
    let key = (p.to_path_buf(), m.len(), m.mtime(), m.mtime_nsec() as u32, m.ino());
    if let Some(sha) = SEEN.lock().ok().and_then(|s| s.as_ref().and_then(|s| s.get(&key).cloned())) {
        return Some(sha);
    }
    let sha = sha_file(p)?;
    if let Ok(mut s) = SEEN.lock() {
        let map = s.get_or_insert_with(HashMap::new);
        if map.len() > 256 {
            map.clear();
        }
        map.insert(key, sha.clone());
    }
    Some(sha)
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
