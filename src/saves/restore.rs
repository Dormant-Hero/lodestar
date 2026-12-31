//! Restoring a backup without ever damaging the saves that are there now.
//!
//! 1. **Check everything first.** The backup is read whole and every file checked against its
//!    SHA-256; it must be this version's format. Its save folders are looked up where the game keeps
//!    them now (`aim`), and each must be inside the folders
//!    the game may use (home, its prefix, its install folder, Steam's libraries) and not inside
//!    the backup folder or Lodestar's own; no folder on the way to a file may be a link, and no
//!    folder may sit where a file goes. The game must not be running. There must be room.
//! 2. **Undo first.** The files now in the save folders that the backup has too (the only ones a
//!    restore can change) are backed up ("Before a restore"), and that backup is read back and
//!    checked, before anything is touched. A restore that changes nothing keeps no undo backup,
//!    and one the same as an earlier "Before a restore" backup isn't kept twice; the limits never
//!    remove these (see `store::enforce`). For the saves of another PC ([`OtherPc`]) everything the game
//!    has here is backed up, and it is still what was compared, or nothing is changed.
//! 3. **Stage and verify.** Every file is written into a staging folder inside its save folder
//!    (so on the same drive), flushed to disk, then read back and checked.
//! 4. **Swap.** A journal saying what will happen is written to disk first. Then, file by file,
//!    the current file is renamed aside (into the staging folder) and checked to be the very file
//!    the undo backup holds (else it goes straight back and the restore stops), and the staged one
//!    is renamed in without replacing anything (`RENAME_NOREPLACE`). A rename is atomic: at any
//!    moment each file is wholly the old one or wholly the restored one. On any failure
//!    everything done is put back in reverse. Files the backup doesn't have are never touched, but
//!    for those named to be put away ([`Request::out`], [`Request::rest`]): renamed aside the same way, nothing in
//!    their place.
//! 5. **Commit.** Only once every file is in place are the set-aside originals removed (each
//!    only when its hash is the one the undo backup holds), then the staging folders (only when
//!    empty), and the journal.
//!
//! Nothing is ever removed by folder: only files Lodestar made or checked by hash. A crash or
//! power cut leaves the journal: [`recover`] (at start and before any backup or restore, never
//! while the game may run) looks at what is on disk, by hash. When every file is either the old
//! one or the restored one, the old ones are put back. When any file is neither (the game ran
//! since), nothing is put back, so the saves stay one consistent set as the game last left them,
//! and every set-aside original is kept beside its file as `<name>.before-restore`. A journal
//! from another computer is never acted on. One whose save folder isn't there (its drive isn't
//! connected) waits under another name, so it holds up no other restore, and is finished once the
//! folder is back ([`recover_waiting`]; looked at now and then while Lodestar is open). A restore that finishes
//! meanwhile has the last word on the saves it reached: they are never put back to before the one that waits.
//!
//! Inside a Wine prefix names are matched without regard to case, as Windows games see them.

use super::archive::{self, Index, Kind, Reader};
use super::turn;
use super::walk::{self, Kind as FsKind};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

const STAGE_PREFIX: &str = ".lodestar-restore-";

/// A folder of a restore's own in a save folder, by its name. What is in it is no save.
pub fn is_stage(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with(STAGE_PREFIX)
}

/// Room kept free on a drive beyond what a restore writes there (as a backup keeps).
const STAGE_MARGIN: u64 = 1024 * 1024 * 1024;

/// What a restore needs.
pub struct Request<'a> {
    /// The backup to restore.
    pub backup: &'a Path,
    /// The game it is restored for: the backup must be this game's, or one of [`also`](Self::also).
    pub game: archive::GameRef,
    /// Which backups in another game's folder are its own.
    pub split: super::store::Split,
    /// The launcher's name for it (`archive::Index::store_name`), for the copy a restore keeps.
    pub store_name: String,
    /// Keys (`GameRef::key`) of backups that are this game's too: made while it had another id
    /// (removed from the library and added again), found by its name.
    pub also: Vec<String>,
    /// Where the backup's save folders are now, in its order (`aim::aim`), or why one can't be told.
    /// Every check below is of these, but for those that are left alone.
    pub place: &'a dyn Fn(&Index) -> Result<Placed, Error>,
    /// Whether a save folder is one of this game's (its list paths, its own folders, its prefix
    /// or install folder).
    pub fits: &'a dyn Fn(&Path) -> bool,
    /// Whether a save folder is one others share (the home folder, `.config` …): then it needn't
    /// [`fits`](Self::fits), but every file the backup puts there must [`fits_file`](Self::fits_file),
    /// and only those files are watched and counted.
    pub shared: &'a dyn Fn(&Path) -> bool,
    pub fits_file: &'a dyn Fn(&Path) -> bool,
    /// The backup folder (the undo backup goes into the game's folder there).
    pub folder: &'a Path,
    /// The backup folder has to be there ([`archive::About::there`]), also when the backup isn't in it.
    pub there: bool,
    /// Where the journal is kept (`<data>/save-backups`).
    pub journal_dir: &'a Path,
    /// Save folders must be inside one of these.
    pub allowed: Vec<PathBuf>,
    /// … or be one of these: the game's own folders (its install folder, a Lutris game's .exe
    /// folder), whose saves may be right in them (`<base>/save.sv`), wherever they are.
    pub exact: Vec<PathBuf>,
    /// … and never inside one of these (the backup folder, Lodestar's folders).
    pub never: Vec<PathBuf>,
    /// Err(why) while the game (or anything that may write its saves) runs. Asked before the
    /// undo backup and again right before the swap.
    pub idle: &'a dyn Fn() -> Result<(), String>,
    /// Taken already, before anything that may hang.
    pub turn: Option<&'a turn::Restore>,
    /// What else to watch for, kept in the journal so recovery after a crash checks the same
    /// (see [`Watched`]).
    pub watch_dirs: Vec<PathBuf>,
    /// … and how the names of the programs start that may write them, whatever started those.
    pub watch_names: Vec<String>,
    pub steam_appid: Option<u64>,
    /// It is a Windows game ([`super::find::GameInfo::ignores_case`]).
    pub windows: bool,
    pub now: i64,
    /// Save files here the backup doesn't have that are put away with the restore, so that two sets don't mix.
    /// Only those in the backup's save folders, never in one others share; the undo backup has them.
    pub out: &'a [PathBuf],
    /// Folders go back whole (a memory card kept as one, a save that is one): what else is in them.
    pub rest: Option<&'a Rest>,
    /// The backup is one of another PC's saves.
    pub other_pc: Option<OtherPc<'a>>,
}

/// What else is to do for folders that go back whole.
///
/// Each is a set of its own: one the game wrote to since a restore was cut off stays as it left it, and the others
/// go back all the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rest {
    /// A memory card: each folder right in it is such a set.
    pub card: Option<PathBuf>,
    /// Folders that are.
    pub sets: Vec<PathBuf>,
    /// Those there now, for the undo backup to say so.
    pub undo: Vec<archive::Whole>,
    /// Folders to be there after it, with nothing in them.
    pub empty: Vec<PathBuf>,
    /// In the undo backup too, though the restore leaves them as they are.
    pub keep: Vec<PathBuf>,
    /// Put away as [`Request::out`], also where others share the save folder. (With no `card` or `sets`: files that hold
    /// a save of the backup under another name.)
    pub files: Vec<PathBuf>,
    /// Folders that go once nothing is left in them.
    pub folders: Vec<PathBuf>,
}

/// What a restore of another PC's saves does besides.
pub struct OtherPc<'a> {
    /// All of the game's saves here: the undo backup has them all, or nothing is changed.
    pub whole: Vec<archive::RootIn>,
    /// Err(why) when the saves here (as the undo backup has them; None: there are none) aren't those
    /// that were compared.
    pub still: &'a dyn Fn(Option<&Index>) -> Result<(), String>,
    /// The player was asked first ([`archive::OtherPc::asked`]).
    pub asked: bool,
}

/// A backup's save folders as they are now, and those of them a restore leaves alone.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub roots: Vec<archive::RootRec>,
    pub left: Vec<super::aim::Left>,
}

/// What recovery asks about before it touches an interrupted restore's files: nothing that may
/// write them runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    /// The save folders.
    pub roots: Vec<PathBuf>,
    /// The game's own folders (its prefix, its install folder).
    pub dirs: Vec<PathBuf>,
    /// How its emulator's program is called.
    pub names: Vec<String>,
    pub steam_appid: Option<u64>,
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
    /// Those of them that were put away ([`Request::out`]).
    pub put_away: usize,
    /// Folders were put back whole ([`Request::rest`]): so does the undo backup, and nothing this added stays then.
    pub whole: bool,
    /// Files that changed while restoring, kept beside their place as `.before-restore`.
    pub kept: Vec<PathBuf>,
    /// The save folders that are elsewhere now than when they were backed up: (then, now).
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// The backup's save folders that weren't put back, and why.
    pub left: Vec<(PathBuf, super::aim::Why)>,
    /// Where the game has saves in another folder too (filled in by the worker).
    pub two: Vec<super::aim::Two>,
    /// How many files that another PC's saves had added are there still, back to what was there before those came
    /// (filled in by the worker).
    pub from_other_pc: usize,
    /// What else to know of an emulated game's saves (filled in by the worker).
    pub emulated: Vec<String>,
    /// Why the emulator may go on using other saves than those put back ([`super::emu::twins`]).
    pub unsure: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The game (or something that may write its saves) is running.
    Running(String),
    /// The backup can't be read, or doesn't match its checksums.
    Unreadable(String),
    /// Made by a newer Lodestar.
    Newer,
    /// The backup is another game's.
    OtherGame(String),
    /// Two files differ only in case where Windows sees one name (inside a Wine prefix).
    Ambiguous(PathBuf),
    /// A save folder outside where the game may keep saves.
    NotAllowed(PathBuf),
    /// Where a save folder is now can't be told (why, and what to do).
    Unplaced(String),
    /// The game's Wine prefix isn't made yet: the game has to be started once first.
    StartFirst(String),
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
            Error::OtherGame(name) => write!(f, "This backup is of {name}, not this game. {unchanged}"),
            Error::Ambiguous(p) => write!(
                f,
                "{} has two versions whose names differ only in capitals, which the game sees as one. {unchanged}",
                p.display()
            ),
            Error::NotAllowed(p) => {
                write!(
                    f,
                    "This backup would write to {}, which isn't one of the game's save folders. {unchanged}",
                    p.display()
                )
            }
            Error::Unplaced(why) | Error::StartFirst(why) => write!(f, "{why} {unchanged}"),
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
    /// Empty: nothing comes in its place, it is put away.
    new_sha: String,
    /// The hash the undo backup holds for the file that was there.
    #[serde(default)]
    old_sha: Option<String>,
    had_original: bool,
    /// A later restore decided on this one, or it is back already: it stays as it is, and is only tidied.
    #[serde(default)]
    over: bool,
    /// … and that one replaced what the game had written since this restore: its set is one the game went on with.
    #[serde(default)]
    played: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Journal {
    game: String,
    /// The computer it was written on (`/etc/machine-id`).
    #[serde(default)]
    machine: String,
    backup: PathBuf,
    state: State,
    /// Staging folders (all Lodestar's own).
    stages: Vec<PathBuf>,
    /// Folders the restore made, in the order made, and those it empties: they go when nothing is in them.
    created: Vec<PathBuf>,
    entries: Vec<Entry>,
    /// The game's own folders and Steam app id, for the running check.
    #[serde(default)]
    watch_dirs: Vec<PathBuf>,
    /// [`Watched::names`].
    #[serde(default)]
    watch_names: Vec<String>,
    /// Every save folder of the backup (older journals: the staging folders' parents).
    #[serde(default)]
    roots: Vec<PathBuf>,
    /// What to watch for a program with a file open: the save folders, but in a shared one only
    /// the restore's files (older journals: [`Journal::roots`]).
    #[serde(default)]
    watch: Vec<PathBuf>,
    #[serde(default)]
    steam_appid: Option<u64>,
    /// [`Rest::card`].
    #[serde(default)]
    whole: Option<PathBuf>,
    /// [`Rest::sets`].
    #[serde(default)]
    sets: Vec<PathBuf>,
    /// The files in them that the restore leaves as they are, the same before and after it, with their checksums.
    #[serde(default)]
    same: Vec<(PathBuf, String)>,
    /// All files the restore decides on, also those that were right or gone already ([`has_the_last_word`]).
    #[serde(default)]
    had: Vec<PathBuf>,
    /// [`Request::windows`].
    #[serde(default)]
    windows: bool,
}

impl Journal {
    /// Which of the sets of files that belong together `e` is in: all are one, but in a folder that goes back whole.
    fn set<'a>(&'a self, e: &'a Entry) -> Option<&'a Path> {
        let on_card = || e.dest.strip_prefix(self.whole.as_ref()?).ok()?.iter().next().map(Path::new);
        self.sets.iter().find(|s| e.dest.starts_with(s)).map(PathBuf::as_path).or_else(on_card)
    }
}

fn journal_path(dir: &Path) -> PathBuf {
    dir.join("restore-journal.json")
}

/// This computer, for the journal (empty when unknown).
fn machine_id() -> String {
    std::fs::read_to_string("/etc/machine-id").map(|s| s.trim().to_string()).unwrap_or_default()
}

/// A file's place in the staging folder while the restored one is moved back out.
fn placed_path(e: &Entry) -> PathBuf {
    let mut s = e.staged.clone().into_os_string();
    s.push(".placed");
    PathBuf::from(s)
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
    /// Set-aside originals kept beside their files as `.before-restore`.
    pub unknown: Vec<PathBuf>,
    /// The game was played since: nothing was put back, the originals were kept beside.
    pub played_since: bool,
    /// … but only some games on a memory card were: the others' files were put back.
    pub in_part: bool,
    /// … or only some of the folders the game saves in were written to.
    pub some_folders: bool,
    /// The restore had finished; only tidying was left.
    pub was_done: bool,
    /// Another restore finished since: what that one had stays.
    pub later: bool,
    /// Not done now (why): the game, or something that may write its saves, runs.
    pub held: Option<String>,
    /// The journal was written on another computer: set aside, nothing changed.
    pub other_computer: bool,
    /// The journal couldn't be read: set aside, nothing changed.
    pub broken: bool,
    /// Everything is settled (the journal is gone).
    pub settled: bool,
    /// A save folder that had no saves before was made again meanwhile: what is in it stays.
    pub made_again: bool,
    /// The journal it was in.
    pub journal: PathBuf,
    /// Restored files left in place because their folder is a link now (never followed).
    pub behind_link: usize,
    /// Nothing done yet: this save folder isn't there. The journal waits for it.
    pub away: Option<PathBuf>,
    /// A save folder was made again meanwhile, without the originals that were set aside here in it.
    pub lost: Option<PathBuf>,
    /// This is a link (or no folder) now, and a save folder was there or in it: set aside, nothing changed.
    pub linked: Option<PathBuf>,
}

impl Recovered {
    /// Tried, with its save folder there and nothing in the way, and not every file could be put back: trying
    /// again soon would go the same way.
    pub fn stuck(&self) -> bool {
        !self.settled && self.held.is_none() && self.away.is_none()
    }

    pub fn message(&self) -> String {
        let g = &self.game;
        if self.broken {
            return "Lodestar found a note about an interrupted restore it couldn't read; it was set aside and \
                    nothing was changed."
                .into();
        }
        if self.other_computer {
            return format!(
                "{g}: a note about an unfinished restore from another computer was set aside; nothing was changed."
            );
        }
        if let Some(p) = self.linked.as_ref().filter(|_| self.settled) {
            if self.was_done {
                return format!(
                    "{g}: the last restore had finished; leftover files stay, its save folder is a link now."
                );
            }
            let p = p.display();
            return format!(
                "{g}: a restore was interrupted (Lodestar closed or the power went), and {p} is a link now, or not a \
                 folder any more. Lodestar doesn't follow links, so it changed nothing: some of the saves may be from \
                 before the restore, some from the backup, and some may be missing. Put the folder itself back in that \
                 place, then restore a backup of the game. If it had saves before the restore, those are there too, \
                 as \"Before a restore\"."
            );
        }
        if let Some(why) = &self.held {
            return format!("{g}: an interrupted restore is finished once the game is closed ({why}).");
        }
        if let Some(p) = &self.away {
            return format!(
                "{g}: a restore was interrupted, and the save folder {} isn't there now. If it is on a drive, connect \
                 it: Lodestar then puts your earlier saves back. If you deleted the folder, there is nothing to do: \
                 the saves from before the restore are in the game's backups too, as \"Before a restore\".",
                p.display()
            );
        }
        if !self.settled {
            return format!(
                "{g}: a restore was interrupted and not every file could be put back yet; Lodestar tries again next time."
            );
        }
        if let Some(p) = &self.lost {
            return format!(
                "{g}: a restore was interrupted, and its save folder was made again since, so the saves there were left \
                 as they are. The earlier ones were in {}, and are in the game's backups too, as \"Before a restore\".",
                p.display()
            );
        }
        let kept = |n: usize| format!(" The earlier version of {n} file(s) is kept beside it as \".before-restore\".");
        if self.was_done {
            let mut s = format!("{g}: the last restore had finished; leftover files were tidied.");
            if !self.unknown.is_empty() {
                s = format!("{g}: the last restore had finished, but some files changed meanwhile.");
                s.push_str(&kept(self.unknown.len()));
            }
            return s;
        }
        if self.in_part {
            let mut s = format!(
                "{g}: a restore was interrupted (Lodestar closed or the power went), and games saved on the card since. \
                 Their saves were left as they are, and the others put back as they were. The whole card from before is \
                 in its backups, as \"Before a restore\"."
            );
            if !self.unknown.is_empty() {
                s.push_str(&kept(self.unknown.len()));
            }
            return s;
        }
        if self.some_folders {
            let mut s = format!(
                "{g}: a restore was interrupted (Lodestar closed or the power went), and the game wrote some of its \
                 save folders since. Those were left as the game last saved them, and the others put back as they were. \
                 All of them from before are in its backups, as \"Before a restore\"."
            );
            if !self.unknown.is_empty() {
                s.push_str(&kept(self.unknown.len()));
            }
            return s;
        }
        if self.played_since {
            let mut s = format!(
                "{g}: a restore was interrupted (Lodestar closed or the power went) and the game wrote its saves \
                 since, so they were left as the game last saved them."
            );
            if !self.unknown.is_empty() {
                s.push_str(&kept(self.unknown.len()));
            }
            return s;
        }
        let mut s = format!(
            "{g}: a restore was interrupted (Lodestar closed or the power went). Your saves were put back as they were."
        );
        if self.later {
            s = format!("{g}: a restore was interrupted, and you restored a backup since. Those saves stay.");
            if self.put_back > 0 {
                s.push_str(" The others were put back as they were.");
            }
        }
        if self.made_again && self.behind_link == 0 {
            s = format!(
                "{g}: a restore was interrupted, and a save folder that had no saves before it was made again since: \
                 the saves there were left as they are."
            );
            if self.put_back > 0 {
                s.push_str(" The others were put back as they were.");
            }
        }
        if self.behind_link > 0 {
            s = format!(
                "{g}: a restore was interrupted (Lodestar closed or the power went). Your saves were put back as they \
                 were, except {} file(s) in a folder that is a link now, which Lodestar never follows: those stay as \
                 restored, and their earlier versions are kept in the save folder as \".before-restore\".",
                self.behind_link
            );
            return s;
        }
        if !self.unknown.is_empty() {
            s.push_str(&kept(self.unknown.len()));
        }
        s
    }
}

/// Finish an interrupted restore, if there is one (see the module notes). `idle(what to watch)`
/// is Err while anything may write its saves: then nothing is done yet. None: nothing to do.
pub fn recover(journal_dir: &Path, idle: &dyn Fn(&Watched) -> Result<(), String>) -> Option<Recovered> {
    let path = journal_path(journal_dir);
    let r = recover_one(journal_dir, &path, idle)?;
    if r.away.is_some() {
        // Under a name of its own: other restores go on meanwhile.
        let free = |n: &u32| !waiting_path(journal_dir, *n).exists();
        if let Some(n) = (1..100).find(free) {
            let _ = std::fs::rename(&path, waiting_path(journal_dir, n));
            archive::sync_dir(Some(journal_dir));
        }
    }
    Some(r)
}

fn waiting_path(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("restore-journal.waiting-{n}.json"))
}

/// An interrupted restore is still to be finished, one whose journal isn't in `but`.
pub fn unfinished(journal_dir: &Path, but: &HashSet<PathBuf>) -> bool {
    let waiting = (1..100).map(|n| waiting_path(journal_dir, n));
    std::iter::once(journal_path(journal_dir)).chain(waiting).any(|p| !but.contains(&p) && p.exists())
}

/// An interrupted restore that put saves in `folder` is still to be finished (or one that can't be read).
pub fn unfinished_in(journal_dir: &Path, folder: &Path) -> bool {
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let within = |p: &PathBuf| p.starts_with(folder) || p.starts_with(&real);
    any_unfinished(journal_dir, |j| j.roots.iter().any(within) || j.entries.iter().any(|e| within(&e.dest)))
}

/// … that puts back a file which is one of `its`.
pub fn unfinished_for(journal_dir: &Path, its: impl Fn(&Path) -> bool) -> bool {
    any_unfinished(journal_dir, |j| j.entries.iter().any(|e| !e.over && its(&e.dest)))
}

/// An interrupted restore is still to be finished, and needs this backup: it puts it back, or it may be the copy of what
/// was there before. (Which copy that is, it doesn't say.)
pub fn needs(journal_dir: &Path, backup: &Path, kind: Kind) -> bool {
    any_unfinished(journal_dir, |j| kind == Kind::BeforeRestore || j.backup == backup)
}

fn any_unfinished(journal_dir: &Path, is: impl Fn(&Journal) -> bool) -> bool {
    let waiting = (1..100).map(|n| waiting_path(journal_dir, n));
    std::iter::once(journal_path(journal_dir)).chain(waiting).filter(|p| p.exists()).any(|p| {
        let read = std::fs::read(&p).ok().and_then(|t| serde_json::from_slice::<Journal>(&t).ok());
        read.is_none_or(|j| is(&j))
    })
}

/// [`recover`] and [`recover_waiting`], leaving the journals `but` as they are.
pub fn recover_all(
    journal_dir: &Path,
    but: &HashSet<PathBuf>,
    idle: &dyn Fn(&Watched) -> Result<(), String>,
) -> Vec<Recovered> {
    let now = if but.contains(&journal_path(journal_dir)) { None } else { recover(journal_dir, idle) };
    now.into_iter().chain(recover_waiting(journal_dir, but, idle)).collect()
}

/// Finish the interrupted restores that waited for a save folder which is back now.
fn recover_waiting(
    journal_dir: &Path,
    but: &HashSet<PathBuf>,
    idle: &dyn Fn(&Watched) -> Result<(), String>,
) -> Vec<Recovered> {
    let there = (1..100).map(|n| waiting_path(journal_dir, n)).filter(|p| !but.contains(p) && p.exists());
    there.filter_map(|p| recover_one(journal_dir, &p, idle)).filter(|r| r.away.is_none()).collect()
}

/// Written since the restore, or deleted: neither the old file nor the restored one is there.
fn written(j: &Journal, e: &Entry) -> bool {
    let kind = walk::kind_of(&e.dest);
    was_written(j, e, kind != FsKind::Missing, if kind == FsKind::File { sha_of(&e.dest) } else { None })
}

/// … when that file was `there`, with this checksum.
fn was_written(j: &Journal, e: &Entry, there: bool, sha: Option<String>) -> bool {
    if !there {
        // (Nor set aside: it was deleted since. Of a save that is a folder, the others alone would be part.)
        return j.set(e).is_some() && e.had_original && walk::kind_of(&e.aside) == FsKind::Missing;
    }
    sha.is_none() || (sha.as_deref() != Some(e.new_sha.as_str()) && sha != e.old_sha)
}

/// A restore that finished: the files it decided on, all in the folders `whole` too, and those of them it `swapped`.
struct Later<'a> {
    had: &'a [PathBuf],
    whole: Vec<PathBuf>,
    swapped: &'a [Entry],
    windows: bool,
    /// It finished some time ago: the power went right after.
    before: bool,
}

/// Where the case of letters makes no other file of it ([`resolve_ci`]): `p` in small letters.
fn in_small_letters(p: &Path, windows: bool) -> Option<String> {
    (windows || p.iter().any(|c| c == "drive_c")).then(|| p.to_string_lossy().to_lowercase())
}

/// No restore that waits for a folder may undo later what this one decided on. What else that one did to the same saves
/// goes back now, unless the game went on with it. But what is on a drive that isn't there now is out of reach, and is
/// seen to once it is.
fn has_the_last_word(journal_dir: &Path, later: &Later) {
    let names: HashSet<&Path> = later.had.iter().map(PathBuf::as_path).collect();
    let small = |p: &Path| in_small_letters(p, later.windows);
    let in_small: HashSet<String> = later.had.iter().filter_map(|p| small(p)).collect();
    let swapped: HashMap<&Path, &Entry> = later.swapped.iter().map(|e| (e.dest.as_path(), e)).collect();
    let decided = |e: &Entry| {
        names.contains(e.dest.as_path())
            || later.whole.iter().any(|w| e.dest.starts_with(w))
            // (Set aside, and there by a name in other letters now: in a Windows folder that is the same file.)
            || walk::kind_of(&e.dest) == FsKind::Missing && small(&e.dest).is_some_and(|p| in_small.contains(&p))
    };
    let waiting = |n| {
        let path = waiting_path(journal_dir, n);
        let j = serde_json::from_slice::<Journal>(&std::fs::read(&path).ok()?).ok()?;
        let its = j.state == State::Swapping && (j.machine.is_empty() || j.machine == machine_id());
        its.then_some((path, j))
    };
    let all: Vec<(PathBuf, Journal)> = (1..100).filter_map(waiting).collect();
    // What restores put there, and no game.
    let restored: HashSet<(PathBuf, String)> =
        all.iter().flat_map(|(_, j)| &j.entries).map(|e| (e.dest.clone(), e.new_sha.clone())).collect();
    // The file was written since that restore. As it was before the later one, which replaced the only sign of that.
    let was_played = |j: &Journal, e: &Entry| {
        let now = || sha_of(&e.dest).unwrap_or_default();
        let (written, was) = match swapped.get(e.dest.as_path()) {
            Some(s) if later.before && now() != s.new_sha => return true,
            Some(s) => (was_written(j, e, s.had_original, s.old_sha.clone()), s.old_sha.clone().unwrap_or_default()),
            None => (written(j, e), now()),
        };
        written && !restored.contains(&(e.dest.clone(), was))
    };
    for (path, mut j) in all {
        let in_reach = |e: &Entry| e.staged.parent().is_some_and(|s| walk::kind_of(s) == FsKind::Dir);
        let reached: Vec<usize> = (0..j.entries.len()).filter(|n| in_reach(&j.entries[*n])).collect();
        // (Some are over already when the power went in here, or by a restore before this one.)
        let (its, others): (Vec<usize>, Vec<usize>) = reached.into_iter().partition(|n| decided(&j.entries[*n]));
        let its: HashSet<usize> = its.into_iter().collect();
        let set = |j: &Journal, n: usize| j.set(&j.entries[n]).map(Path::to_path_buf);
        let sets: HashSet<Option<PathBuf>> = its.iter().map(|n| set(&j, *n)).collect();
        // Half done, they would stay so beside the later saves.
        let others: Vec<usize> =
            others.into_iter().filter(|n| !j.entries[*n].over && sets.contains(&set(&j, *n))).collect();
        let left: HashSet<Option<PathBuf>> = others.iter().map(|n| set(&j, *n)).collect();
        let was = j.clone();
        for n in 0..j.entries.len() {
            let (of, new) = (set(&j, n), its.contains(&n) && !j.entries[n].over);
            if new {
                j.entries[n].played = was_played(&j, &j.entries[n]);
                j.entries[n].over = true;
            }
            // (Of a set where the later one decided on all in reach, nothing is left of what the game wrote.)
            j.entries[n].played &= !sets.contains(&of) || left.contains(&of);
        }
        let keep = |j: &Journal| {
            let kept = serde_json::to_vec_pretty(j).map_err(std::io::Error::other);
            match kept.and_then(|b| crate::fsutil::write_atomic(&path, &b)) {
                Ok(()) => archive::sync_dir(Some(journal_dir)),
                Err(e) => log::warn!("a restore that waits couldn't be told of a later one: {e}"),
            }
        };
        if j != was {
            keep(&j);
        }
        let mut stay: HashSet<Option<PathBuf>> =
            (0..j.entries.len()).filter(|n| j.entries[*n].played).map(|n| set(&j, n)).collect();
        stay.extend(others.iter().filter(|n| written(&j, &j.entries[**n])).map(|n| set(&j, *n)));
        let roots = journal_roots(&j);
        let back: Vec<usize> = others
            .into_iter()
            .rev()
            .filter(|n| !stay.contains(&set(&j, *n)) && undo_entry(&j.entries[*n], &roots).is_ok())
            .collect();
        if !back.is_empty() {
            back.iter().for_each(|n| j.entries[*n].over = true);
            keep(&j);
        }
    }
}

/// Of the save folders where files were being swapped: the first that isn't there, and the first staging
/// folder that is gone with the originals in it, while other files are where those were.
fn missing(j: &Journal) -> (Option<PathBuf>, Option<PathBuf>) {
    let (mut away, mut lost) = (None, None);
    for s in &j.stages {
        let Some(root) = s.parent().filter(|_| j.state != State::Staging) else { continue };
        if walk::kind_of(root) == FsKind::Missing {
            away.get_or_insert(root.to_path_buf());
        } else if j.state == State::Swapping && walk::kind_of(s) == FsKind::Missing {
            // An original is where it was or in there. (An empty folder may be where a drive goes.)
            let had: Vec<&Entry> = j
                .entries
                .iter()
                .filter(|e| !e.over && e.had_original && e.aside.parent() == Some(s.as_path()))
                .collect();
            if had.is_empty() {
                continue;
            }
            if had.iter().all(|e| walk::kind_of(&e.dest) == FsKind::Missing) {
                away.get_or_insert(root.to_path_buf());
            } else if had.iter().all(|e| sha_of(&e.dest) != e.old_sha) {
                lost.get_or_insert(s.clone());
            }
        }
    }
    (away, lost)
}

fn recover_one(journal_dir: &Path, path: &Path, idle: &dyn Fn(&Watched) -> Result<(), String>) -> Option<Recovered> {
    let bytes = std::fs::read(path).ok()?;
    let set_aside = |why: &str| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let name = |n: u64| journal_dir.join(format!("restore-journal.{why}-{}.json", now + n));
        // (Two of them in one second.)
        let to = (0..100).map(name).find(|p| !p.exists()).unwrap_or_else(|| name(0));
        let moved = std::fs::rename(path, &to).is_ok();
        archive::sync_dir(Some(journal_dir));
        log::warn!("a restore journal was set aside ({why}): {}", to.display());
        moved
    };
    let Ok(j) = serde_json::from_slice::<Journal>(&bytes) else {
        let settled = set_aside("unreadable");
        let (game, journal) = ("Save backups".into(), path.to_path_buf());
        return Some(Recovered { game, broken: true, settled, journal, ..Default::default() });
    };
    let mut r = Recovered { game: j.game.clone(), journal: path.to_path_buf(), ..Default::default() };
    if !j.machine.is_empty() && j.machine != machine_id() {
        r.other_computer = true;
        r.settled = set_aside("other-computer");
        return Some(r);
    }
    let roots = journal_roots(&j);
    let watch = if j.watch.is_empty() { roots.clone() } else { j.watch.clone() };
    let (dirs, names) = (j.watch_dirs.clone(), j.watch_names.clone());
    let watched = Watched { roots: watch, dirs, names, steam_appid: j.steam_appid };
    let turn = turn::restoring(journal_dir);
    if let Err(why) = idle(&watched).and_then(|()| turn.as_ref().map(drop).ok_or_else(|| turn::PLAYED.into())) {
        r.held = Some(why);
        return Some(r);
    }
    r.was_done = j.state == State::Committed;
    // Files may have come from one place into another then, and nothing goes through a link: it is left to the player.
    // It wouldn't end either, and hold up every other restore.
    let linked = linked_root(&j, &roots);
    if linked.is_some() && j.state == State::Swapping {
        r.linked = linked;
        r.settled = set_aside("linked");
        return Some(r);
    }
    // (The power went before those that wait knew of it. Once this one waits itself, there may be later ones.)
    if j.state == State::Committed && path == journal_path(journal_dir) {
        let Some(_files) = turn.as_ref().and_then(turn::Restore::replaces) else {
            r.held = Some(turn::TOO_LONG.into());
            return Some(r);
        };
        let whole = j.whole.iter().chain(&j.sets).cloned().collect();
        has_the_last_word(
            journal_dir,
            &Later { had: &j.had, whole, swapped: &j.entries, windows: j.windows, before: true },
        );
    }
    (r.away, r.lost) = missing(&j);
    if r.away.is_some() {
        return Some(r);
    }
    let all_back = match j.state {
        State::Staging | State::Committed => true,
        State::Swapping => {
            // Look first, change nothing: is every file the restore swaps the old one, the restored
            // one, or gone? Then none of them was written since, and the whole set goes back as it
            // was before the restore. Other files in the save folders are never judged: the restore
            // never changed them, and whatever wrote them (the game, Steam, a sync tool) stays.
            r.later = j.entries.iter().any(|e| e.over);
            let open = || j.entries.iter().filter(|e| !e.over);
            let mut played: HashSet<Option<&Path>> = open().filter(|e| written(&j, e)).map(|e| j.set(e)).collect();
            played.extend(j.entries.iter().filter(|e| e.played).map(|e| j.set(e)));
            // (In a folder that is one save, a file the restore left alone tells as well. One that is only new doesn't:
            // a file manager or a sync tool may have put it there.)
            let changed = |(p, sha): &&(PathBuf, String)| sha_of(p).as_ref() != Some(sha);
            let of = |(p, _): &(PathBuf, String)| j.sets.iter().find(|s| p.starts_with(s)).map(PathBuf::as_path);
            played.extend(j.same.iter().filter(changed).filter_map(of).map(Some));
            // (Nor is a part put back beside a folder made again.)
            let (left, back): (Vec<&Entry>, Vec<&Entry>) =
                open().partition(|e| r.lost.is_some() || played.contains(&j.set(e)));
            let Some(_files) = turn.as_ref().and_then(turn::Restore::replaces) else {
                r.held = Some(turn::TOO_LONG.into());
                return Some(r);
            };
            let mut ok = true;
            if !left.is_empty() {
                // Nothing put back: the saves stay one set, as the game left them.
                r.played_since = true;
                r.in_part = j.whole.is_some() && r.lost.is_none();
                r.some_folders = !j.sets.is_empty() && !back.is_empty();
                for e in left {
                    match walk::kind_of(&e.aside) {
                        FsKind::Missing => {}
                        // (There it would be one more file of the save the game went on without. The undo backup
                        // has it.)
                        _ if r.lost.is_none() && j.set(e).is_some() && is_held(e) => {}
                        _ if walk::kind_of(&e.dest) == FsKind::Missing
                            && put_back(&e.aside, &e.dest, &roots).is_ok() =>
                        {
                            r.put_back += 1
                        }
                        _ if j.set(e).is_some() && is_held(e) => {}
                        _ => match keep_aside(e, &roots) {
                            Some(kept) => r.unknown.push(kept),
                            None => ok = false,
                        },
                    }
                }
            }
            for e in back.into_iter().rev() {
                // A file the restore added is moved into the staging folder first. That one is gone, so its
                // save folder was removed since, and nothing of before the restore was in it.
                let staging = e.staged.parent().map(walk::kind_of);
                if !e.had_original && staging == Some(FsKind::Missing) {
                    r.made_again |= walk::kind_of(&e.dest) != FsKind::Missing;
                    continue;
                }
                if place_of(&e.dest, &roots).1 == Place::Other && walk::kind_of(&e.dest) != FsKind::Missing {
                    r.behind_link += 1;
                }
                match undo_entry(e, &roots) {
                    Ok(true) => r.put_back += 1,
                    Ok(false) => {}
                    Err(Undone::Unknown) => match keep_aside(e, &roots) {
                        Some(kept) => r.unknown.push(kept),
                        None => ok = false,
                    },
                    Err(Undone::Failed) => ok = false,
                }
            }
            ok
        }
    };
    let (tidied, kept) = if all_back { tidy_after(&j) } else { (false, vec![]) };
    r.unknown.extend(kept);
    if tidied {
        let _ = std::fs::remove_file(path);
        archive::sync_dir(Some(journal_dir));
        r.settled = true;
    } else if all_back && linked.is_some() {
        // (All saves are as they should be. What is left over can't be tidied there.)
        r.linked = linked;
        r.settled = set_aside("linked");
    }
    Some(r)
}

/// The journal's save folders (an older journal: the staging folders' parents).
fn journal_roots(j: &Journal) -> Vec<PathBuf> {
    if j.roots.is_empty() {
        j.stages.iter().filter_map(|s| s.parent().map(Path::to_path_buf)).collect()
    } else {
        j.roots.clone()
    }
}

/// Of the save folders the restore wrote in: the first link, or other thing that is no folder, in the place of one or on
/// the way to it. (There was none when it began, see [`check_root`].)
fn linked_root(j: &Journal, roots: &[PathBuf]) -> Option<PathBuf> {
    let of_files = j.entries.iter().map(|e| place_of(&e.dest, roots).0);
    let written = of_files.chain(j.stages.iter().filter_map(|s| s.parent()));
    let on_the_way = |root: &Path| {
        let mut down: Vec<&Path> = root.ancestors().collect();
        down.reverse();
        down.into_iter().find(|d| !matches!(walk::kind_of(d), FsKind::Dir | FsKind::Missing)).map(Path::to_path_buf)
    };
    written.collect::<std::collections::BTreeSet<_>>().into_iter().find_map(on_the_way)
}

/// Put `from` back at `dest`, never replacing anything and never through a link: the folders
/// from its save folder down are checked one by one (lstat), and those gone since are made again.
fn put_back(from: &Path, dest: &Path, roots: &[PathBuf]) -> std::io::Result<()> {
    let refused = || std::io::Error::other(format!("{} isn't in a plain folder any more", dest.display()));
    let (root, Place::Plain | Place::Missing) = place_of(dest, roots) else { return Err(refused()) };
    let rel = dest.parent().and_then(|p| p.strip_prefix(root).ok()).ok_or_else(refused)?;
    if walk::kind_of(root) == FsKind::Missing {
        std::fs::create_dir_all(root)?;
        if check_root(root).is_err() {
            return Err(refused());
        }
    }
    let mut p = root.to_path_buf();
    for c in rel.components() {
        p.push(c);
        match walk::kind_of(&p) {
            FsKind::Dir => {}
            FsKind::Missing => std::fs::create_dir(&p)?,
            _ => return Err(refused()),
        }
    }
    rename_noreplace(from, dest)?;
    archive::sync_dir(dest.parent());
    Ok(())
}

/// Where a file of the restore stands now: its folders from its save folder down.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// All plain folders.
    Plain,
    /// Plain as far as they go, the rest gone (made again to put a file back).
    Missing,
    /// A link, a file or another thing where a folder was, or no save folder of the restore.
    Other,
}

/// `dest`'s save folder (the deepest of `roots` it is in) and how its folders stand, by lstat
/// from the save folder down, never following a link.
fn place_of<'a>(dest: &Path, roots: &'a [PathBuf]) -> (&'a Path, Place) {
    let Some(root) = roots.iter().filter(|r| dest.starts_with(r)).max_by_key(|r| r.components().count()) else {
        return (Path::new("/"), Place::Other);
    };
    let Some(rel) = dest.parent().and_then(|p| p.strip_prefix(root).ok()) else { return (root, Place::Other) };
    if check_root(root).is_err() {
        return (root, Place::Other);
    }
    match walk::kind_of(root) {
        FsKind::Dir => {}
        // Removed since (its nearest folder there is a plain one, `check_root`): made again.
        FsKind::Missing => return (root, Place::Missing),
        _ => return (root, Place::Other),
    }
    let mut p = root.to_path_buf();
    for c in rel.components() {
        p.push(c);
        match walk::kind_of(&p) {
            FsKind::Dir => {}
            FsKind::Missing => return (root, Place::Missing),
            _ => return (root, Place::Other),
        }
    }
    (root, Place::Plain)
}

enum Undone {
    /// Neither the old file nor the restored one is there.
    Unknown,
    /// A rename or removal failed.
    Failed,
}

/// Put one file back as it was, by what is on disk. Ok(true) when something was changed. Nothing
/// is replaced or removed unchecked: the restored file is first moved out (never replacing) and
/// its hash checked, and goes back where it was when it isn't the restored one after all.
fn undo_entry(e: &Entry, roots: &[PathBuf]) -> Result<bool, Undone> {
    let aside = walk::kind_of(&e.aside);
    if place_of(&e.dest, roots).1 == Place::Other {
        // Its folder is a link (or not a folder) now: nothing is moved through it. The original
        // is kept in its save folder instead (see `keep_aside`); a file the restore added stays.
        return if aside == FsKind::Missing { Ok(false) } else { Err(Undone::Unknown) };
    }
    let dest = walk::kind_of(&e.dest);
    let dest_sha = if dest == FsKind::File { sha_of(&e.dest) } else { None };
    let dest_is_new = dest_sha.as_deref() == Some(e.new_sha.as_str());
    // Move the restored file out of the way, checked; false when it wasn't the restored one.
    let take_out = || -> Result<bool, Undone> {
        let out = placed_path(e);
        rename_noreplace(&e.dest, &out).map_err(|_| Undone::Failed)?;
        if walk::kind_of(&out) == FsKind::File && sha_of(&out).as_deref() == Some(e.new_sha.as_str()) {
            return Ok(true);
        }
        rename_noreplace(&out, &e.dest).map_err(|_| Undone::Failed)?;
        Ok(false)
    };
    if aside != FsKind::Missing {
        if dest == FsKind::Missing {
            // Its folder may have gone since (the game or the player removed it): made again.
            // Refused: kept instead (`keep_aside`).
            put_back(&e.aside, &e.dest, roots).map_err(|_| Undone::Unknown)?;
            return Ok(true);
        }
        if dest_is_new {
            if !take_out()? {
                return Err(Undone::Unknown);
            }
            if rename_noreplace(&e.aside, &e.dest).is_err() {
                let _ = rename_noreplace(&placed_path(e), &e.dest);
                return Err(Undone::Failed);
            }
            let _ = std::fs::remove_file(placed_path(e));
            archive::sync_dir(e.dest.parent());
            return Ok(true);
        }
        if aside == FsKind::File && e.old_sha.is_some() && dest_sha == e.old_sha && sha_of(&e.aside) == e.old_sha {
            // The hard-link fallback stopped half-way: both names are the original.
            std::fs::remove_file(&e.aside).map_err(|_| Undone::Failed)?;
            return Ok(false);
        }
        return Err(Undone::Unknown);
    }
    if !e.had_original && dest_is_new {
        // A file the restore added (its content is in the backup).
        if !take_out()? {
            return Ok(false);
        }
        let _ = std::fs::remove_file(placed_path(e));
        archive::sync_dir(e.dest.parent());
        return Ok(true);
    }
    Ok(false)
}

/// A file changed since the interrupted restore (neither the old nor the restored one): it stays,
/// and the set-aside original is kept beside it as `<name>.before-restore` (never replacing
/// anything). Its path, or None when it couldn't be kept (the journal then stays).
fn keep_aside(e: &Entry, roots: &[PathBuf]) -> Option<PathBuf> {
    keep_beside(&e.aside, &e.dest, roots)
}

/// Move `file` beside `dest` as `<name>.before-restore` (or `-2` …), never replacing anything.
/// When `dest`'s folder isn't a plain folder any more (a link made since), never through it: kept
/// in its save folder instead, named after its whole path there (`sub_b.sav.before-restore`).
fn keep_beside(file: &Path, dest: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let (root, place) = place_of(dest, roots);
    let (dir, name) = match place {
        Place::Plain => (dest.parent()?.to_path_buf(), dest.file_name()?.to_string_lossy().into_owned()),
        _ if place_of(&root.join("x"), roots).1 == Place::Plain => {
            let rel = dest.strip_prefix(root).ok()?;
            let flat: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            (root.to_path_buf(), flat.join("_"))
        }
        _ => return None,
    };
    let name = short_name(&name);
    let dir = dir.as_path();
    for n in 1..100 {
        let kept = if n == 1 {
            dir.join(format!("{name}.before-restore"))
        } else {
            dir.join(format!("{name}.before-restore-{n}"))
        };
        match rename_noreplace(file, &kept) {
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

/// A name with room for ".before-restore-99" within a file name's 255 bytes: a longer one is cut
/// and given a short hash of the whole name, so two never meet.
fn short_name(name: &str) -> String {
    const MAX: usize = 200;
    if name.len() <= MAX {
        return name.to_string();
    }
    let mut cut = MAX - 13;
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let hash = archive::hex(&<sha2::Sha256 as sha2::Digest>::digest(name.as_bytes()));
    format!("{}-{}", &name[..cut], &hash[..12])
}

/// The original set aside is as the undo backup has it.
fn is_held(e: &Entry) -> bool {
    walk::kind_of(&e.aside) == FsKind::File && e.old_sha.is_some() && sha_of(&e.aside) == e.old_sha
}

/// Tidy after a restore (finished, rolled back or recovered). Nothing is removed by folder: the
/// staged copies (files named by number in Lodestar's own staging folders), the restored files
/// moved back out (checked by hash), the set-aside originals only when their hash is the one the
/// undo backup holds (any other is kept beside its file as `.before-restore`), then the staging
/// folders and the folders the restore made, only when empty. false when an original couldn't be
/// kept (the journal then stays).
fn tidy_after(j: &Journal) -> (bool, Vec<PathBuf>) {
    let roots = journal_roots(j);
    let mut ok = true;
    let mut kept = vec![];
    for e in &j.entries {
        if walk::kind_of(&e.aside) == FsKind::Missing {
            continue;
        }
        if is_held(e) {
            let _ = std::fs::remove_file(&e.aside);
        } else {
            match keep_aside(e, &roots) {
                Some(k) => kept.push(k),
                None => ok = false,
            }
        }
    }
    for e in &j.entries {
        // A file moved out while undoing that turned out not to be the restored one, and couldn't
        // go back: back where it was, or beside it.
        let placed = placed_path(e);
        match walk::kind_of(&placed) {
            FsKind::Missing => {}
            FsKind::File if sha_of(&placed).as_deref() == Some(e.new_sha.as_str()) => {
                let _ = std::fs::remove_file(&placed);
            }
            _ => {
                let back = walk::kind_of(&e.dest) == FsKind::Missing && put_back(&placed, &e.dest, &roots).is_ok();
                if !back {
                    match keep_beside(&placed, &e.dest, &roots) {
                        Some(k) => kept.push(k),
                        None => ok = false,
                    }
                }
            }
        }
    }
    for s in &j.stages {
        let ours = s.file_name().is_some_and(is_stage);
        if !ours || walk::kind_of(s) != FsKind::Dir {
            continue;
        }
        for f in std::fs::read_dir(s).into_iter().flatten().flatten() {
            let staged = f.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit());
            if staged && walk::kind_of(&f.path()) == FsKind::File {
                let _ = std::fs::remove_file(f.path());
            }
        }
        let _ = std::fs::remove_dir(s);
    }
    for d in j.created.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
    (ok, kept)
}

fn sha_of(p: &Path) -> Option<String> {
    archive::sha_file(p)
}

/// The backup's save folders that aren't where they were (`then`: their paths in the backup).
fn moved_roots(index: &Index, then: &[String]) -> Vec<(PathBuf, PathBuf)> {
    let mut v: Vec<(PathBuf, PathBuf)> = vec![];
    let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    for (r, was) in index.roots.iter().zip(then).filter(|(r, was)| r.path != **was) {
        // (The same folder by another name, as Proton's link `My Documents`, hasn't moved.)
        if real(&r.path) != real(was) && !v.iter().any(|(_, now)| *now == Path::new(&r.path)) {
            v.push((was.into(), PathBuf::from(&r.path)));
        }
    }
    v
}

/// Lodestar 0.18.19 and 0.18.20 found a Proton game's save folders twice: once more through the
/// links Proton makes for the Windows XP names (`My Documents` → `Documents`). Such a folder, whose
/// real path is another folder of the same backup with exactly the same files, is left out: those
/// files are restored once, through the real folder. Any other folder with a link on its way is
/// still refused ([`check_root`]).
pub(super) fn without_link_twins(index: archive::Index) -> archive::Index {
    let files_of = |i: usize| -> std::collections::BTreeSet<(&str, &str)> {
        index.files.iter().filter(|f| f.root == i).map(|f| (f.rel.as_str(), f.sha256.as_str())).collect()
    };
    let mut twins = vec![];
    for (i, r) in index.roots.iter().enumerate() {
        let path = Path::new(&r.path);
        // (Not there yet: two that go to one place now are twins by their name.)
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let other = (0..index.roots.len()).find(|j| *j != i && Path::new(&index.roots[*j].path) == real);
        if let Some(j) = other
            && !twins.contains(&j)
            && files_of(i) == files_of(j)
        {
            twins.push(i);
        }
    }
    without(index, &twins)
}

/// The backup without what a restore leaves alone, and which of its folders that leaves out whole.
pub(super) fn without_left(mut index: archive::Index, left: &[super::aim::Left]) -> (archive::Index, Vec<usize>) {
    let had: Vec<bool> = (0..index.roots.len()).map(|i| index.files.iter().any(|f| f.root == i)).collect();
    index.files.retain(|f| {
        let rel = archive::plain_rel(&f.rel);
        !left.iter().any(|l| {
            l.root == f.root && l.files.as_ref().is_none_or(|files| rel.as_ref().is_some_and(|r| files.contains(r)))
        })
    });
    let gone: Vec<usize> = (0..index.roots.len())
        .filter(|i| {
            left.iter().any(|l| l.root == *i && l.files.is_none())
                || (had[*i] && !index.files.iter().any(|f| f.root == *i))
        })
        .collect();
    (without(index, &gone), gone)
}

/// The backup without its save folders `gone` and their files.
fn without(mut index: archive::Index, gone: &[usize]) -> archive::Index {
    if gone.is_empty() {
        return index;
    }
    let keep: Vec<usize> = (0..index.roots.len()).filter(|i| !gone.contains(i)).collect();
    index.files = std::mem::take(&mut index.files)
        .into_iter()
        .filter_map(|mut f| {
            f.root = keep.iter().position(|k| *k == f.root)?;
            Some(f)
        })
        .collect();
    index.roots = keep.iter().map(|k| index.roots[*k].clone()).collect();
    index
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
pub(super) fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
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
        if let Err(e) = std::fs::remove_file(from) {
            // Both names are the same file: take the new one away again.
            let _ = std::fs::remove_file(to);
            return Err(e);
        }
        return Ok(());
    }
    Err(e)
}

// ---- restoring -------------------------------------------------------------------------------

/// `p` as a Windows game sees it: each existing part is found whatever its case, so a restore never
/// adds `Save1.sav` beside the game's `save1.sav`. For another game (not `windows`) only inside a Wine
/// prefix (after `drive_c`). Two parts that differ only in case: Ambiguous.
pub(super) fn resolve_ci(p: &Path, windows: bool) -> Result<PathBuf, Error> {
    let mut out = PathBuf::new();
    let mut ignores_case = windows;
    let mut exists = true;
    for c in p.components() {
        let name = c.as_os_str();
        if !ignores_case || !exists || walk::kind_of(&out.join(name)) != FsKind::Missing {
            out.push(name);
        } else {
            let want = name.to_string_lossy().to_lowercase();
            let found: Vec<std::ffi::OsString> = std::fs::read_dir(&out)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name())
                .filter(|n| n.to_string_lossy().to_lowercase() == want)
                .collect();
            match found.as_slice() {
                [] => out.push(name),
                [one] => out.push(one),
                _ => return Err(Error::Ambiguous(out.join(name))),
            }
        }
        exists = exists && walk::kind_of(&out) != FsKind::Missing;
        if name == "drive_c" {
            ignores_case = true;
        }
    }
    Ok(out)
}

/// A restore of `backup` that is cut off with its files half swapped, for tests.
#[cfg(test)]
pub fn cut_off(backup: &Path, folder: &Path, journal_dir: &Path, allowed: &Path) {
    let req = Request {
        backup,
        game: peek(backup).unwrap().game,
        split: Default::default(),
        store_name: String::new(),
        also: vec![],
        place: &|i| Ok(Placed { roots: i.roots.clone(), left: vec![] }),
        fits: &|_| true,
        shared: &|_| false,
        fits_file: &|_| false,
        watch_dirs: vec![],
        watch_names: vec![],
        steam_appid: None,
        windows: false,
        folder,
        there: false,
        journal_dir,
        allowed: vec![allowed.to_path_buf()],
        exact: vec![],
        never: vec![],
        idle: &|| Ok(()),
        turn: None,
        now: 2_000,
        out: &[],
        rest: None,
        other_pc: None,
    };
    assert!(restore(&req, Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    assert!(unfinished(journal_dir, &HashSet::new()));
}

/// Restore `req.backup` (see the module notes). When it fails with the saves as they were, the
/// undo backup it made isn't kept (it holds the saves that are there).
pub fn restore(req: &Request, faults: Faults) -> Result<Restored, Error> {
    let own;
    let turn = match req.turn {
        Some(turn) => turn,
        None => {
            own = turn::restoring(req.journal_dir).ok_or_else(|| Error::Running(turn::PLAYED.into()))?;
            &own
        }
    };
    drop(turn.replaces().ok_or_else(|| Error::Running(turn::TOO_LONG.into()))?);
    let mut run = Run::default();
    let r = restore_in(req, faults, turn, &mut run);
    if let (Err(e), Some(p)) = (&r, &run.made)
        && !matches!(e, Error::Swap(_, false))
        && run.kept.get() == 0
        && !run.only_undo.get()
    {
        let _ = std::fs::remove_file(p);
    }
    r
}

/// What a restore leaves behind for [`restore`] to settle: the undo backup it made, and how many
/// files that changed meanwhile it kept beside their place (then the undo stays).
#[derive(Default)]
struct Run {
    made: Option<PathBuf>,
    kept: std::cell::Cell<usize>,
    /// A file that changed meanwhile is only in the undo backup as it was before.
    only_undo: std::cell::Cell<bool>,
}

impl Run {
    /// `e` changed meanwhile and stays so. What was there before is kept beside it; but not in a folder that goes back
    /// whole, where it would be one more file of the save: the undo backup has it. false: it couldn't be kept.
    fn keep(&self, j: &Journal, e: &Entry, roots: &[PathBuf]) -> bool {
        if j.set(e).is_some() && is_held(e) {
            self.only_undo.set(true);
            return true;
        }
        let kept = keep_aside(e, roots).is_some();
        self.kept.set(self.kept.get() + usize::from(kept));
        kept
    }
}

/// While files are swapped, whether the game was started is looked at again this often.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 0 } else { 300 });

fn restore_in(req: &Request, faults: Faults, turn: &turn::Restore, run: &mut Run) -> Result<Restored, Error> {
    // An interrupted restore is settled first, by `recover` with its own check (the worker does
    // that before every job); until then nothing more is restored.
    if journal_path(req.journal_dir).exists() {
        return Err(Error::Pending(
            "Lodestar finishes it once nothing that may write those saves runs; then try again.".into(),
        ));
    }
    // 1. The backup, whole and checked, and this game's.
    let index = archive::verify(req.backup).map_err(|e| Error::Unreadable(e.to_string()))?;
    if index.format > archive::FORMAT {
        return Err(Error::Newer);
    }
    let of = req.split.game(&index.game, &index.store_name).key();
    if of != req.game.key() && !req.also.contains(&of) {
        return Err(Error::OtherGame(index.game.name.clone()));
    }
    let mut index = index;
    // Where the zip has each file: under its folder's number there, which changes here when a folder is left
    // out. (Files of one name and checksum are the same: any of them does.)
    let stored: HashMap<(String, String), usize> =
        index.files.iter().map(|f| ((f.rel.clone(), f.sha256.clone()), f.root)).collect();
    let mut then: Vec<String> = index.roots.iter().map(|r| r.path.clone()).collect();
    let Placed { roots, left } = (req.place)(&index)?;
    index.roots = roots;
    if index.roots.len() != then.len() {
        return Err(Error::Unreadable("its save folders couldn't be read".into()));
    }
    let (index, gone) = without_left(index, &left);
    let left: Vec<(PathBuf, super::aim::Why)> = left.into_iter().map(|l| (l.at, l.why)).collect();
    then = then.into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, t)| t).collect();
    if let Some((p, why)) = left.first().filter(|_| index.files.is_empty()) {
        return Err(Error::Unplaced(why.line(&p.display().to_string())));
    }
    let moved = moved_roots(&index, &then);
    let mut index = without_link_twins(index);
    if req.other_pc.is_some() {
        // (Never a program.)
        index.files.iter_mut().for_each(|f| f.mode &= 0o666);
    }
    let canon = |v: &[PathBuf]| -> Vec<PathBuf> {
        v.iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())).collect()
    };
    let allowed = canon(&req.allowed);
    let exact = canon(&req.exact);
    let never = canon(&req.never);
    let mut roots: Vec<PathBuf> = vec![];
    let mut shared: Vec<bool> = vec![];
    for (i, r) in index.roots.iter().enumerate() {
        let root = PathBuf::from(&r.path);
        let is_shared = (req.shared)(&root);
        // A shared one may be one of these itself (the home folder): its files are checked.
        let inside = allowed.iter().any(|a| root.starts_with(a) && (&root != a || is_shared)) || exact.contains(&root);
        // A save folder holding one of these (`~/.config`) is fine: no file may go into it (below).
        let barred = never.iter().any(|n| root.starts_with(n));
        let fits = if is_shared {
            index
                .files
                .iter()
                .filter(|f| f.root == i)
                .all(|f| archive::plain_rel(&f.rel).is_some_and(|rel| (req.fits_file)(&root.join(rel))))
        } else {
            (req.fits)(&root)
        };
        if !plain_abs(&root) || !inside || barred || !fits {
            return Err(Error::NotAllowed(root));
        }
        shared.push(is_shared);
        let root = resolve_ci(&root, req.windows)?;
        check_root(&root)?;
        roots.push(root);
    }
    // Every file: a plain path, where a file may go.
    struct Todo {
        dest: PathBuf,
        root: usize,
        exists: bool,
    }
    let mut todo: Vec<Todo> = vec![];
    let mut seen = std::collections::HashSet::new();
    for f in &index.files {
        let rel = archive::plain_rel(&f.rel)
            .filter(|_| f.root < roots.len())
            .ok_or_else(|| Error::Unreadable(format!("{} isn't a plain path", f.rel)))?;
        let dest = resolve_ci(&roots[f.root].join(rel), req.windows)?;
        if never.iter().any(|n| dest.starts_with(n)) {
            return Err(Error::NotAllowed(dest));
        }
        if !seen.insert(dest.clone()) {
            return Err(Error::Ambiguous(dest));
        }
        let exists = check_dest(&roots[f.root], &dest)?;
        todo.push(Todo { dest, root: f.root, exists });
    }
    // Those to put away: (the file, its save folder).
    let mut out: Vec<(PathBuf, usize)> = vec![];
    let rest = req.rest.into_iter().flat_map(|r| &r.files);
    for (p, whole) in req.out.iter().map(|p| (p, false)).chain(rest.map(|p| (p, true))) {
        let of = (0..roots.len()).filter(|i| (whole || !shared[*i]) && p.starts_with(&roots[*i]));
        let Some(root) = of.max_by_key(|i| roots[*i].components().count()) else { continue };
        let p = resolve_ci(p, req.windows)?;
        if never.iter().any(|n| p.starts_with(n)) {
            return Err(Error::NotAllowed(p));
        }
        if check_dest(&roots[root], &p)? && seen.insert(p.clone()) {
            out.push((p, root));
        }
    }
    let mut stay: Vec<(PathBuf, usize)> = vec![];
    for p in req.rest.into_iter().flat_map(|r| &r.keep) {
        let of = (0..roots.len()).filter(|i| p.starts_with(&roots[*i]));
        if let Some(root) = of.max_by_key(|i| roots[*i].components().count())
            && check_dest(&roots[root], p)?
            && seen.insert(p.clone())
        {
            stay.push((p.clone(), root));
        }
    }
    (req.idle)().map_err(Error::Running)?;

    // 2. The saves there now that the backup has too and those to put away (what a restore can change),
    // backed up first. For another PC's saves: all there are.
    let mut now_there: std::collections::BTreeMap<usize, Vec<PathBuf>> = Default::default();
    let there = todo
        .iter()
        .filter(|t| t.exists)
        .map(|t| (&t.dest, t.root))
        .chain(out.iter().chain(&stay).map(|(p, r)| (p, *r)));
    for (p, root) in there {
        if let Ok(rel) = p.strip_prefix(&roots[root]) {
            now_there.entry(root).or_default().push(rel.to_path_buf());
        }
    }
    // Kept with the game's own backups (a backup from when it had another id included).
    let mut plan = archive::Plan {
        game: req.game.clone(),
        kind: Kind::BeforeRestore,
        created: req.now,
        roots: now_there
            .iter()
            .map(|(root, files)| archive::RootIn {
                path: roots[*root].clone(),
                portable: index.roots[*root].portable.clone(),
                files: files.clone(),
            })
            .collect(),
        skipped: vec![],
    };
    if let Some(pc) = &req.other_pc {
        let held: std::collections::HashSet<PathBuf> =
            plan.roots.iter().flat_map(|r| r.files.iter().map(|f| r.path.join(f))).collect();
        for r in &pc.whole {
            let more: Vec<PathBuf> = r.files.iter().filter(|f| !held.contains(&r.path.join(f))).cloned().collect();
            match plan.roots.iter_mut().find(|x| x.path == r.path) {
                _ if more.is_empty() => {}
                Some(x) => x.files.extend(more),
                None => {
                    plan.roots.push(archive::RootIn { path: r.path.clone(), portable: r.portable.clone(), files: more })
                }
            }
        }
    }
    let current_bytes: u64 = plan
        .roots
        .iter()
        .flat_map(|r| r.files.iter().map(|f| r.path.join(f)))
        .filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.len()))
        .sum();
    // What is there now, by destination → hash (from the undo backup's index).
    let mut undo = None;
    let mut old_sha = HashMap::new();
    if !plan.roots.is_empty() {
        let free = free_space(req.folder).unwrap_or(u64::MAX);
        if free < current_bytes + STAGE_MARGIN {
            return Err(Error::Space(req.folder.to_path_buf(), current_bytes + STAGE_MARGIN, free));
        }
        let dir = super::store::game_dir(req.folder, &req.game);
        let path = super::store::new_path(&dir, req.now);
        let there = req.there || req.backup.starts_with(req.folder);
        let about = archive::About {
            console: index.console.clone(),
            cores: index.cores.clone(),
            store_name: req.store_name.clone(),
            there,
            whole: req.rest.map(|r| r.undo.clone()).unwrap_or_default(),
            other_pc: req.other_pc.as_ref().map(|pc| archive::OtherPc {
                asked: pc.asked,
                came: todo.iter().filter(|t| !t.exists).map(|t| t.dest.to_string_lossy().into_owned()).collect(),
            }),
            ..Default::default()
        };
        #[cfg(test)]
        super::worker::before_writing();
        // (Reading what is here took a while. Where the folder's drive goes, an empty one may stay.)
        let data = req.journal_dir.parent().unwrap_or(req.journal_dir);
        if there && super::away::is_away(data, req.folder) {
            return Err(Error::Undo("the backup folder isn't there".into()));
        }
        let made = archive::write_about(&path, &plan, &about).map_err(|e| Error::Undo(e.to_string()))?;
        if made.files.len() != plan.roots.iter().map(|r| r.files.len()).sum::<usize>()
            && (req.other_pc.is_some() || req.rest.is_some())
        {
            let _ = std::fs::remove_file(&path);
            return Err(Error::Undo("a save file here has a name that can't be backed up".into()));
        }
        for f in &made.files {
            if let Some(d) = made.dest(f) {
                old_sha.insert(d, f.sha256.clone());
            }
        }
        // The same saves as an earlier "Before a restore" backup: that one is the undo.
        // Only one read back whole and checked now replaces the copy just made; never one that the limits may
        // remove, nor for another PC's saves (it says what came).
        let earlier = super::store::list_game(req.folder, &req.game, &req.split).into_iter().find(|b| {
            b.kind == Kind::BeforeRestore
                && req.other_pc.is_none()
                && !b.may_go
                && b.path != path
                && archive::read_index(&b.path).is_ok_and(|i| i.same_saves(&made))
                && archive::verify(&b.path).is_ok_and(|i| i.same_saves(&made))
        });
        match earlier {
            Some(b) => {
                let _ = std::fs::remove_file(&path);
                undo = Some(b.path);
            }
            None => {
                run.made = Some(path.clone());
                undo = Some(path);
            }
        }
    }
    if let Some(pc) = &req.other_pc {
        let made = match &undo {
            Some(p) => Some(archive::read_index(p).map_err(|e| Error::Undo(e.to_string()))?),
            None => None,
        };
        (pc.still)(made.as_ref()).map_err(Error::Running)?;
    }
    let left_alone = {
        let mut there = walk::Found::default();
        // Not in a shared folder: everything else there is other programs'.
        for root in roots.iter().zip(&shared).filter(|(_, s)| !**s).map(|(r, _)| r) {
            if walk::kind_of(root) == FsKind::Dir {
                walk::walk(&walk::Pattern { base: root.clone(), rest: vec![], ci: false }, &[], &mut there);
            }
        }
        let dests: std::collections::HashSet<&PathBuf> =
            todo.iter().map(|t| &t.dest).chain(out.iter().map(|(p, _)| p)).collect();
        there.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).filter(|d| !dests.contains(d)).count()
    };
    // Files already the same are left as they are.
    let changes: Vec<(usize, &Todo)> = todo
        .iter()
        .enumerate()
        .filter(|(i, t)| !t.exists || old_sha.get(&t.dest) != Some(&index.files[*i].sha256))
        .collect();
    // All that is as this restore wants it, once it is done. (To be put away, and gone already: that too.)
    let away = req.out.iter().chain(req.rest.iter().flat_map(|r| &r.files));
    let had: Vec<PathBuf> = todo
        .iter()
        .map(|t| &t.dest)
        .chain(out.iter().chain(&stay).map(|(p, _)| p))
        .chain(away)
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let whole: Vec<PathBuf> = req.rest.iter().flat_map(|r| r.card.iter().chain(&r.sets)).cloned().collect();
    // The folders that go when nothing is in them, the inner ones last (they are tidied from the end).
    let mut emptied: Vec<PathBuf> = req.rest.map(|r| r.folders.clone()).unwrap_or_default();
    emptied.sort_by_key(|p| p.components().count());
    // … and those to make for nothing to be in them.
    let empty: Vec<&PathBuf> = req.rest.iter().flat_map(|r| &r.empty).collect();
    if changes.is_empty() && out.is_empty() {
        let _files = turn.replaces().ok_or_else(|| Error::Running(turn::TOO_LONG.into()))?;
        for d in &empty {
            std::fs::create_dir_all(d).map_err(|e| Error::Stage(e.to_string()))?;
        }
        emptied.iter().rev().for_each(|d| drop(std::fs::remove_dir(d)));
        has_the_last_word(
            req.journal_dir,
            &Later { had: &had, whole, swapped: &[], windows: req.windows, before: false },
        );
        // Nothing to undo: an undo backup made just now isn't kept.
        if let Some(u) = undo.take()
            && u.starts_with(super::store::game_dir(req.folder, &req.game))
            && archive::read_index(&u).is_ok_and(|i| i.created == req.now && i.kind == Kind::BeforeRestore)
        {
            let _ = std::fs::remove_file(&u);
        }
        let (undo, kept, emulated) = (None, vec![], vec![]);
        let (two, put_away) = (vec![], 0);
        let from_other_pc = 0;
        return Ok(Restored {
            written: 0,
            same: true,
            undo,
            left_alone,
            put_away,
            whole: false,
            kept,
            moved,
            left,
            two,
            from_other_pc,
            emulated,
            unsure: vec![],
        });
    }
    // Room for the staged files on each drive.
    let mut need: HashMap<usize, u64> = Default::default();
    for (i, t) in &changes {
        *need.entry(t.root).or_default() += index.files[*i].size;
    }
    for (_, root) in &out {
        need.entry(*root).or_default();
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
        machine: machine_id(),
        backup: req.backup.to_path_buf(),
        state: State::Staging,
        stages: need.keys().map(|r| roots[*r].join(&token)).collect(),
        created: vec![],
        entries: vec![],
        watch_dirs: req.watch_dirs.clone(),
        watch_names: req.watch_names.clone(),
        roots: roots.clone(),
        watch: roots
            .iter()
            .enumerate()
            .flat_map(|(i, r)| {
                if shared[i] {
                    todo.iter().filter(|t| t.root == i).map(|t| t.dest.clone()).collect()
                } else {
                    vec![r.clone()]
                }
            })
            .collect(),
        steam_appid: req.steam_appid,
        whole: req.rest.and_then(|r| r.card.clone()),
        sets: req.rest.map(|r| r.sets.clone()).unwrap_or_default(),
        same: vec![],
        had,
        windows: req.windows,
    };
    j.stages.sort();
    // The folders to make: missing save folders, and the folders on the way to new files.
    let mut to_make: Vec<PathBuf> = vec![];
    let of_files = changes.iter().filter_map(|(_, t)| Some((t.dest.parent()?, &roots[t.root])));
    let of_empty = empty.iter().filter_map(|d| Some((d.as_path(), roots.iter().find(|r| d.starts_with(r))?)));
    for (first, root) in of_files.chain(of_empty) {
        let mut chain = vec![];
        let mut d = Some(first.to_path_buf());
        while let Some(p) = d {
            if walk::kind_of(&p) == FsKind::Dir {
                break;
            }
            chain.push(p.clone());
            if p == *root {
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
    for (n, s) in j.stages.clone().iter().enumerate() {
        if let Err(e) = std::fs::create_dir(s) {
            // Only the staging folders made here are tidied.
            j.stages.truncate(n);
            return Err(fail_stage(&j, format!("{}: {e}", s.display())));
        }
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
            let root = stored.get(&(rec.rel.clone(), rec.sha256.clone())).copied().unwrap_or(rec.root);
            stage_file(&mut reader, &archive::FileRec { root, ..rec.clone() }, &staged)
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
            old_sha: if t.exists { old_sha.get(&t.dest).cloned() } else { None },
            had_original: t.exists,
            over: false,
            played: false,
        });
    }
    for (n, (dest, root)) in out.iter().enumerate().map(|(n, o)| (changes.len() + n, o)) {
        let stage = roots[*root].join(&token);
        j.entries.push(Entry {
            dest: dest.clone(),
            staged: stage.join(format!("{n}")),
            aside: stage.join(format!("{n}.old")),
            new_sha: String::new(),
            old_sha: old_sha.get(dest).cloned(),
            had_original: true,
            over: false,
            played: false,
        });
    }
    let swapped: HashSet<&PathBuf> = j.entries.iter().map(|e| &e.dest).collect();
    let stays = |p: &PathBuf| j.sets.iter().any(|s| p.starts_with(s)) && !swapped.contains(p);
    let same: Vec<_> = old_sha.iter().filter(|(p, _)| stays(p)).map(|(p, sha)| (p.clone(), sha.clone())).collect();
    j.same = same;
    for s in &j.stages {
        archive::sync_dir(Some(s));
    }
    if let Err(why) = (req.idle)() {
        let _ = fail_stage(&j, String::new());
        return Err(Error::Running(why));
    }
    let Some(_files) = turn.replaces() else {
        let _ = fail_stage(&j, String::new());
        return Err(Error::Running(turn::TOO_LONG.into()));
    };

    // 4. Swap, journal first.
    j.state = State::Swapping;
    write_journal(req.journal_dir, &j).map_err(|e| fail_stage(&j, e.to_string()))?;
    for d in &to_make {
        if walk::kind_of(d) == FsKind::Missing
            && let Err(e) = std::fs::create_dir(d)
        {
            let back = rollback(&j, 0, req.journal_dir, run);
            return Err(Error::Swap(e.to_string(), back));
        }
    }
    // Many or large files take a while. Started meanwhile, the game would read some old and some new ones.
    let mut looked = std::time::Instant::now();
    let mut started = |done: usize, run: &Run| {
        if looked.elapsed() < LOOK_AGAIN {
            return Ok(());
        }
        let said = (req.idle)();
        looked = std::time::Instant::now();
        said.map_err(|why| {
            let back = rollback(&j, done, req.journal_dir, run);
            if back && run.kept.get() == 0 && !run.only_undo.get() {
                Error::Running(why)
            } else {
                swap_error(std::io::Error::other(why), back, run)
            }
        })
    };
    for (n, e) in j.entries.iter().enumerate() {
        started(n, run)?;
        let step = (|| -> Result<(), Result<std::io::Error, Stop>> {
            if e.had_original {
                faults.at(Point::Aside(n))?;
                // Still the very file the undo backup holds (a plain file, never a link), checked
                // before it moves, so it is never missing for longer than two renames. If anything
                // wrote it since, nothing more is done.
                let changed = || std::io::Error::other(format!("{} was changed while restoring", e.dest.display()));
                let before = std::fs::symlink_metadata(&e.dest).ok().filter(|m| m.file_type().is_file());
                if before.is_none() || e.old_sha.is_none() || sha_of(&e.dest) != e.old_sha {
                    return Err(Ok(changed()));
                }
                rename_noreplace(&e.dest, &e.aside).map_err(Ok)?;
                // And the same file moved: same inode, size and time as when it was checked.
                let same_file = |a: &std::fs::Metadata, b: &std::fs::Metadata| {
                    a.file_type().is_file()
                        && (a.dev(), a.ino(), a.size(), a.mtime(), a.mtime_nsec())
                            == (b.dev(), b.ino(), b.size(), b.mtime(), b.mtime_nsec())
                };
                let moved = std::fs::symlink_metadata(&e.aside).ok();
                if !matches!((&moved, &before), (Some(a), Some(b)) if same_file(a, b)) {
                    if rename_noreplace(&e.aside, &e.dest).is_err() {
                        run.keep(&j, e, &roots);
                    }
                    return Err(Ok(changed()));
                }
            }
            faults.at(Point::Place(n))?;
            if e.new_sha.is_empty() {
                return Ok(());
            }
            if let Err(err) = rename_noreplace(&e.staged, &e.dest) {
                // Put this one back at once (never over something new).
                if e.had_original && rename_noreplace(&e.aside, &e.dest).is_err() {
                    run.keep(&j, e, &roots);
                }
                return Err(Ok(err));
            }
            Ok(())
        })();
        match step {
            Ok(()) => {}
            Err(Err(Stop)) => return Err(Error::Swap("stopped".into(), false)),
            Err(Ok(err)) => {
                let back = rollback(&j, n + 1, req.journal_dir, run);
                return Err(swap_error(err, back, run));
            }
        }
    }
    started(j.entries.len(), run)?;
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
            let back = rollback(&j, j.entries.len(), req.journal_dir, run);
            return Err(swap_error(err, back, run));
        }
        Ok(()) => {}
    }
    j.state = State::Committed;
    // (Those with nothing in them that are meant to be there stay.)
    j.created.retain(|d| !empty.iter().any(|e| e.starts_with(d)));
    // (Tidied as those the restore made: only while they are empty.)
    j.created.extend(emptied);
    if let Err(err) = write_journal(req.journal_dir, &j) {
        let back = rollback(&j, j.entries.len(), req.journal_dir, run);
        return Err(swap_error(err, back, run));
    }
    has_the_last_word(
        req.journal_dir,
        &Later { had: &j.had, whole, swapped: &j.entries, windows: req.windows, before: false },
    );
    // The set-aside originals are in the undo backup (checked by hash); then the journal goes.
    let (tidied, kept) = tidy_after(&j);
    if tidied {
        let _ = std::fs::remove_file(journal_path(req.journal_dir));
        archive::sync_dir(Some(req.journal_dir));
    }
    Ok(Restored {
        written: changes.len(),
        same: false,
        undo,
        left_alone,
        put_away: out.len(),
        whole: req.rest.is_some_and(|r| r.card.is_some() || !r.sets.is_empty()),
        kept,
        moved,
        left,
        two: vec![],
        from_other_pc: 0,
        emulated: vec![],
        unsure: vec![],
    })
}

/// A swap that failed and was rolled back (`back`: everything as it was), saying when a file
/// that changed meanwhile was kept beside its place.
fn swap_error(err: std::io::Error, back: bool, run: &Run) -> Error {
    let mut why = err.to_string();
    if run.kept.get() > 0 {
        why.push_str("; a file that changed meanwhile is kept beside it as \".before-restore\"");
    }
    if run.only_undo.get() {
        why.push_str("; a save file that changed meanwhile stays as it is now, and the \"Before a restore\" backup has it as it was");
    }
    Error::Swap(why, back)
}

/// Undo the first `done` entries in reverse, then tidy. true when everything is back (the
/// journal is then removed; otherwise it stays for [`recover`]).
fn rollback(j: &Journal, done: usize, journal_dir: &Path, run: &Run) -> bool {
    let mut ok = true;
    let roots = journal_roots(j);
    for e in j.entries[..done.min(j.entries.len())].iter().rev() {
        match undo_entry(e, &roots) {
            Ok(_) => {}
            Err(Undone::Unknown) => ok &= run.keep(j, e, &roots),
            Err(Undone::Failed) => ok = false,
        }
    }
    let (tidied, kept) = if ok { tidy_after(j) } else { (false, vec![]) };
    run.kept.set(run.kept.get() + kept.len());
    if tidied {
        let _ = std::fs::remove_file(journal_path(journal_dir));
        archive::sync_dir(Some(journal_dir));
        return true;
    }
    false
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

#[cfg(test)]
mod edge_tests;

#[cfg(test)]
mod other_pc_tests;
