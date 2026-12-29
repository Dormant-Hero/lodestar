//! Changing files in a game's folder so that every change can be undone exactly: the engine
//! behind per-game mods such as OptiScaler. It knows nothing about any one mod: it gets a list
//! of files (already checked and staged in Lodestar's own folders) and a folder to put them in.
//!
//! Rules:
//! * **Paths are checked first** (`guard`): the folder must be inside the game's own folder,
//!   with no link on the way and nowhere inside a Wine prefix's Windows folder; every file's
//!   path is a plain relative path with no `..`; nothing is written where a folder or a link
//!   is, or beside a file whose name differs from ours only in case (Windows games see those
//!   as one file).
//! * **Backup before overwrite.** A file that is already there is copied into the mod's store
//!   in Lodestar's data folder and read back by hash before anything in the game's folder is
//!   touched. A failed backup stops the install with nothing written.
//! * **Journal first.** The journal (what will be added, what will be replaced, every hash,
//!   where each backup is) is saved to disk before the first change in the game's folder.
//! * **Atomic writes.** Each file is written beside its place under a temporary name, flushed,
//!   read back by hash, then renamed into place: at any moment a file is wholly the old one or
//!   wholly the new one.
//! * **Fail closed.** A failed or cancelled install undoes what it did. After a crash or power
//!   cut, [`recover`] does the same from the journal.
//! * **Exact revert.** A file Lodestar added is removed only while its hash is still the one
//!   Lodestar wrote; a replaced file is put back from its backup (contents, permissions and
//!   modified time) and checked; folders Lodestar made are removed only when empty. A file the
//!   game or the player changed since is left alone and named in the result.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

mod apply;
pub mod guard;
#[cfg(test)]
mod tests;

pub use apply::{Faults, check, forget_keeping, install, preview, recover, relocate, revert};

/// One file to put into the game's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    /// Where it goes, relative to the target folder (`dxgi.dll`, `D3D12_Optiscaler/x.dll`).
    pub rel: PathBuf,
    /// The staged file in Lodestar's own folders that is copied there.
    pub source: PathBuf,
    /// A settings file the player (or the mod itself) may change while it is in place: a revert
    /// takes it out whatever it holds, and the launch check only asks that it is there. The mod
    /// saves it first if it wants to keep the player's changes.
    pub editable: bool,
}

/// What an install asks for.
pub struct Request<'a> {
    /// The folder the files go into (for OptiScaler, the folder of the game's main program).
    pub target: &'a Path,
    /// The game's own install folder: `target` must be inside it.
    pub game_root: &'a Path,
    pub changes: &'a [FileChange],
    /// Anything the mod wants kept with the install (its version, the name it chose …).
    pub meta: BTreeMap<String, String>,
    /// The list the player agreed to: the install stops when the folder no longer gives the
    /// same list (a game update finished meanwhile).
    pub expect: Option<&'a Preview>,
}

/// Where one mod keeps one game's journal and backups:
/// `<data>/game-files/<mod>/<game>/{journal.json, backups/}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn new(data_dir: &Path, mod_id: &str, game_key: &str) -> Store {
        Store { dir: data_dir.join("game-files").join(mod_id).join(game_key) }
    }
    pub fn journal_path(&self) -> PathBuf {
        self.dir.join("journal.json")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }
    /// The journal on disk, if any. A journal that can't be read is reported as `Err` so it is
    /// never mistaken for "nothing installed".
    pub fn journal(&self) -> Result<Option<Journal>, String> {
        match std::fs::read(self.journal_path()) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("unreadable journal: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("couldn't read the journal: {e}")),
        }
    }
    /// The mod is fully in place (as far as the journal knows; see [`check`]).
    pub fn installed(&self) -> Option<Journal> {
        self.journal().ok().flatten().filter(|j| j.state == State::Installed)
    }
}

/// What a file in a game's folder is to Lodestar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ours {
    /// Lodestar put it there.
    Added,
    /// … and something else changed it since, like a newer version of the mod.
    AddedAndChanged,
    /// … in place of the game's own, which is kept here.
    Replaced(PathBuf),
}

/// The files below `dir` (its real path) that Lodestar put there, whichever game it did that for. One it replaced that
/// is another by now is the game's own again. Err: a record can't be read.
pub fn ours_in(data_dir: &Path, dir: &Path) -> Result<HashMap<PathBuf, Ours>, String> {
    let below = |p: &Path| -> Result<Vec<PathBuf>, String> {
        match std::fs::read_dir(p) {
            Ok(all) => Ok(all.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(format!("couldn't read {}: {e}", p.display())),
        }
    };
    let mut ours = HashMap::new();
    for of_mod in below(&data_dir.join("game-files"))? {
        for game in below(&of_mod)? {
            let store = Store { dir: game };
            let Some(j) = store.journal()? else { continue };
            for e in &j.entries {
                let at = j.target.join(&e.rel);
                if !at.starts_with(dir) {
                    continue;
                }
                let is_it = || apply::sha_file(&at).is_some_and(|sha| sha == e.new.sha256);
                let its = match (e.action, &e.backup) {
                    (Action::Added, _) if e.editable || is_it() => Ours::Added,
                    (Action::Added, _) => Ours::AddedAndChanged,
                    (Action::Replaced, Some(b)) if is_it() => Ours::Replaced(store.backups_dir().join(b)),
                    (Action::Replaced, _) => continue,
                };
                ours.insert(at, its);
            }
        }
    }
    Ok(ours)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Files are being written: a journal left in this state is undone at the next start.
    Installing,
    Installed,
    /// Files are being put back: a journal left in this state is finished at the next start.
    Reverting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Added,
    Replaced,
}

/// A file as it was or as Lodestar wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub sha256: String,
    pub size: u64,
    /// Permission bits.
    pub mode: u32,
    /// Modified time (seconds, nanoseconds) of an original, put back with it.
    #[serde(default)]
    pub mtime: Option<(i64, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub rel: PathBuf,
    pub action: Action,
    /// What Lodestar writes there.
    pub new: Stamp,
    /// What was there before (Replaced only).
    #[serde(default)]
    pub original: Option<Stamp>,
    /// The backup of the original, relative to the store's `backups/` (Replaced only).
    #[serde(default)]
    pub backup: Option<PathBuf>,
    /// See [`FileChange::editable`].
    #[serde(default)]
    pub editable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub version: u32,
    pub state: State,
    /// The folder the files went into (its real path, checked at install).
    pub target: PathBuf,
    pub game_root: PathBuf,
    pub entries: Vec<Entry>,
    /// Folders Lodestar made, relative to `target`, parents first.
    pub made_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub meta: BTreeMap<String, String>,
    /// When it was installed (Unix seconds).
    pub at: i64,
    /// A revert couldn't finish (a read-only folder, a full drive): the entries left are the
    /// files still in the game's folder, with their backups. Never settled on its own: the
    /// player turns it off again (or reinstalls).
    #[serde(default)]
    pub unfinished: bool,
    /// The drive the target folder was on (`st_dev`), to tell it from an empty folder of
    /// another drive at the same path.
    #[serde(default)]
    pub dev: Option<u64>,
    /// The filesystem the target folder is on, as the mount table names it (see
    /// `apply::fs_id`): stable across restarts and replugs, unlike `dev`, which is only the
    /// fallback when this is missing.
    #[serde(default)]
    pub fs: Option<String>,
}

pub const JOURNAL_VERSION: u32 = 1;

/// What an install would do, for the list the player sees before agreeing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// The real path of the target folder.
    pub target: PathBuf,
    /// Relative to `target`.
    pub added: Vec<PathBuf>,
    /// Relative to `target`; their originals are backed up.
    pub replaced: Vec<PathBuf>,
    pub new_dirs: Vec<PathBuf>,
    /// Bytes written into the game's folder.
    pub bytes: u64,
}

/// The result of an install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub added: usize,
    pub replaced: usize,
}

/// Why a file was left as it is by a revert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// It isn't the file Lodestar wrote any more (a game update, the player, another mod).
    Changed,
    /// The backup of the original is missing or damaged.
    NoBackup,
    /// Putting it back failed.
    Failed(String),
}

/// The result of a revert.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reverted {
    pub removed: Vec<PathBuf>,
    pub restored: Vec<PathBuf>,
    /// Files left as they are, and why.
    pub left: Vec<(PathBuf, Left)>,
    /// Folders Lodestar made that weren't empty, so they stayed.
    pub kept_dirs: Vec<PathBuf>,
    /// Backups kept in Lodestar's folder because their file couldn't be put back.
    pub kept_backups: Vec<PathBuf>,
    /// The target folder isn't there or can't be read (the game moved, its drive isn't
    /// mounted, it was uninstalled): nothing was changed, and the record and the originals
    /// are kept.
    pub folder_gone: bool,
    /// Not everything could be settled: Lodestar kept its record of what is still in the
    /// game's folder, with the originals, to try again.
    pub record_kept: bool,
}

impl Reverted {
    /// The folder is back to how it was.
    pub fn clean(&self) -> bool {
        self.left.is_empty() && self.kept_dirs.is_empty() && !self.folder_gone && !self.record_kept
    }
    /// Nothing of the mod is left to settle: at most files a game update changed (left alone
    /// on purpose, their originals kept) and folders with other files in them.
    pub fn settled(&self) -> bool {
        !self.folder_gone && !self.record_kept
    }
    /// The result in plain words.
    pub fn summary(&self) -> String {
        if self.folder_gone && (self.removed.is_empty() && self.restored.is_empty()) {
            return "The game's folder isn't there, can't be read, or isn't the folder the files went into (the game \
                    moved, its drive isn't mounted, or it was uninstalled), so nothing was changed. Lodestar keeps its \
                    copies of the game's original files."
                .into();
        }
        if self.folder_gone {
            return "The game's folder went away partway through (a drive unplugged?), so this wasn't finished. \
                    Lodestar keeps its record and its copies of the game's original files, and finishes it when the \
                    folder is back."
                .into();
        }
        if self.clean() {
            // Only what Lodestar recorded: a file the mod wrote by itself while the game ran (a
            // log) isn't known, so the words don't promise more.
            return "Lodestar's files are out of the game's folder and its original files are back.".into();
        }
        let mut s = String::from("Most of it was put back, but not everything:");
        for (p, why) in &self.left {
            let why = match why {
                Left::Changed => "it changed since (a game update or another program), so it was left alone".into(),
                Left::NoBackup => "the saved copy of the original is missing".into(),
                Left::Failed(e) => format!("it couldn't be put back ({e})"),
            };
            s.push_str(&format!("\n• {}: {why}", p.display()));
        }
        for d in &self.kept_dirs {
            s.push_str(&format!("\n• the folder {} has other files in it, so it stayed", d.display()));
        }
        for b in &self.kept_backups {
            s.push_str(&format!("\n• the original is kept at {}", b.display()));
        }
        if self.record_kept {
            s.push_str(
                "\nLodestar keeps its record of what is still there, and the originals: try again when the \
                 game's folder can be written.",
            );
        }
        s
    }
}

/// What a launch-time check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    NotInstalled,
    /// Every file is the one Lodestar wrote.
    Intact,
    /// Some files are missing or different (a game update, Steam's "Verify").
    Changed {
        missing: Vec<PathBuf>,
        different: Vec<PathBuf>,
    },
    /// The folder the mod went into isn't there or can't be read (the game moved, its drive
    /// isn't mounted, it was uninstalled).
    FolderGone,
    /// An install or revert was cut off; [`recover`] settles it.
    Unfinished,
    /// A revert couldn't finish: part of the mod is still in the folder ([`Journal::unfinished`]).
    Partial,
    /// The record can't be read (damaged, or written by a newer Lodestar).
    Unreadable(String),
}

/// Why an install didn't happen. Every message is a plain sentence for the player.
#[derive(Debug)]
pub enum Error {
    /// The folder can't be used (outside the game's folder, a link, read-only …).
    Folder(String),
    /// A file's path or what is at its place makes it unsafe to write.
    Unsafe(PathBuf, String),
    AlreadyInstalled,
    NotEnoughSpace {
        need: u64,
        free: u64,
    },
    /// Saving the original failed: nothing was changed.
    Backup(PathBuf, String),
    /// Writing failed; what was written was undone (`undone` false: not all of it).
    Write {
        path: PathBuf,
        why: String,
        undone: Box<Reverted>,
    },
    Cancelled {
        undone: Box<Reverted>,
    },
    /// The journal couldn't be saved: nothing was changed.
    Journal(String),
    /// The folder no longer gives the list the player agreed to: nothing was changed.
    FolderChanged,
    /// Test only: the process "died" here (no clean-up at all).
    Crashed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let undo = |r: &Reverted| {
            if r.clean() {
                " Everything Lodestar had changed was put back.".to_string()
            } else {
                format!(" {}", r.summary())
            }
        };
        match self {
            Error::Folder(why) => write!(f, "{why}"),
            Error::Unsafe(p, why) => write!(f, "Lodestar won't write {}: {why}", p.display()),
            Error::AlreadyInstalled => write!(f, "It is already installed in this game's folder."),
            Error::NotEnoughSpace { need, free } => {
                write!(f, "There isn't enough free space ({} needed, {} free).", size_text(*need), size_text(*free))
            }
            Error::Backup(p, why) => {
                write!(f, "Couldn't save a copy of {} ({why}), so nothing was changed.", p.display())
            }
            Error::Write { path, why, undone } => {
                write!(f, "Couldn't write {} ({why}).{}", path.display(), undo(undone))
            }
            Error::Cancelled { undone } => write!(f, "Cancelled.{}", undo(undone)),
            Error::Journal(why) => {
                write!(f, "Couldn't save Lodestar's record of the changes ({why}), so nothing was changed.")
            }
            Error::FolderChanged => write!(
                f,
                "The game's folder changed since you saw the list (a game update?), so nothing was changed. Look again."
            ),
            Error::Crashed => write!(f, "(test) stopped"),
        }
    }
}

/// `70.4 MB`, for messages.
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else if bytes >= 1_000 {
        format!("{} KB", bytes / 1_000)
    } else {
        format!("{bytes} bytes")
    }
}
