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
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod apply;
pub mod guard;
#[cfg(test)]
mod tests;

pub use apply::{Faults, check, install, preview, recover, revert};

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
    /// The target folder is gone (the game was uninstalled or moved): nothing to put back.
    pub folder_gone: bool,
}

impl Reverted {
    /// The folder is back to how it was.
    pub fn clean(&self) -> bool {
        self.left.is_empty() && self.kept_dirs.is_empty()
    }
    /// The result in plain words.
    pub fn summary(&self) -> String {
        if self.folder_gone {
            return "The game's folder is gone, so there was nothing to put back.".into();
        }
        if self.clean() {
            return "The game's folder is back to how it was.".into();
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
    /// The folder the mod went into is gone (the game moved or was uninstalled).
    FolderGone,
    /// An install or revert was cut off; [`recover`] settles it.
    Unfinished,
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
