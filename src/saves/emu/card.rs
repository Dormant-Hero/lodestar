//! A memory card that many games save on. It is backed up and restored whole, as an item of its own beside the
//! games: once, however many of them were played.

use super::pcsx2::{self, CardFile};
use super::{foldercard, ps2card};
use crate::model::{EmuRef, Game, GameId, Source};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How a card's id starts. (An emulated game's starts with its ROM folder's id.)
const PREFIX: &str = "card:";
/// What a backup of one says it was made with ([`super::SaveFile::core`]).
pub const CORE: &str = pcsx2::SAVER.name;

/// The card as an item to back up. Its id goes by where it is, from the home folder on: the same card, whatever
/// it is called, and the same after a new install.
pub fn item(c: &CardFile, home: &Path) -> Game {
    let source_id = format!("{PREFIX}{}", crate::saves::find::portable(&c.path, None, None, &super::real(home)));
    // (Below zero: no game of the library's. Never kept.)
    let mut hash = std::hash::DefaultHasher::new();
    source_id.hash(&mut hash);
    let id = -((hash.finish() >> 2) as GameId) - 1;
    let emu = EmuRef {
        platform: "sony_playstation2".into(),
        rom: c.path.clone(),
        emulator: pcsx2::ID.into(),
        ..Default::default()
    };
    Game { id, source: Source::Emulator, source_id, emu: Some(emu), ..Game::blank(&c.name) }
}

/// Whether backups under this key (`GameRef::key`) are a card's.
pub fn is_key(key: &str) -> bool {
    key.strip_prefix(Source::Emulator.key()).and_then(|k| k.strip_prefix('-')).is_some_and(|id| id.starts_with(PREFIX))
}

/// The name of a card's file, by its id or its backups' key.
pub fn file_name(key: &str) -> Option<String> {
    let at = key.split_once(PREFIX)?.1;
    Some(at.rsplit('/').next()?.to_string())
}

/// Where a card is, by its id or its backups' key: "~/.config/PCSX2/memcards/Mcd001.ps2".
pub fn place(key: &str) -> Option<String> {
    let at = key.split_once(PREFIX)?.1;
    Some(at.strip_prefix("<home>").map_or_else(|| at.to_string(), |rest| format!("~{rest}")))
}

/// The card's file, or its folder ([`foldercard`]).
pub fn file(g: &Game) -> Option<&Path> {
    let is = g.source == Source::Emulator && g.source_id.starts_with(PREFIX);
    g.emu.as_ref().filter(|_| is).map(|e| e.rom.as_path())
}

/// How PCSX2 keeps a card. Both kinds have the same names and places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    File,
    Folder,
}

impl Kept {
    /// The one at `path`. None: nothing is there.
    pub fn here(path: &Path) -> Option<Kept> {
        path.symlink_metadata().ok().map(|m| if m.is_dir() { Kept::Folder } else { Kept::File })
    }

    /// The one the backup with these `files` is of. None: it isn't of a card called `name`.
    pub fn of(name: &Path, files: &[PathBuf]) -> Option<Kept> {
        let on_it = |f: &PathBuf| f.strip_prefix(name).is_ok_and(foldercard::belongs);
        match files {
            [one] if one == name => Some(Kept::File),
            [_, ..] if files.iter().all(on_it) => Some(Kept::Folder),
            _ => None,
        }
    }

    /// Why the backup of a card `name` kept this way can't go onto the one here, kept the other way.
    pub fn not_over(self, name: &str) -> String {
        let (then, now) = if self == Kept::Folder { ("a folder", "a file") } else { ("a file", "a folder") };
        format!(
            "This backup is of a card that PCSX2 kept as {then}, and the card here is {now}. To restore it, first move \
             or rename {name} in PCSX2's folder for memory cards."
        )
    }
}

/// There is something on the card to back up: not when it is empty, or was wiped. None: it can't be read.
pub fn has_games(file: &Path) -> Option<bool> {
    if file.is_dir() {
        return Some(ps2card::has_games(&Some(foldercard::names(file).ok()?)));
    }
    match ps2card::read_file(file).ok()? {
        ps2card::Card::Saves(v) => Some(ps2card::has_games(&v)),
        ps2card::Card::Blank | ps2card::Card::Not => Some(false),
    }
}

/// When something on it was last written.
pub fn written(file: &Path) -> Option<SystemTime> {
    if file.is_dir() { foldercard::written(file) } else { file.metadata().ok()?.modified().ok() }
}

/// What is there may be replaced by a card's file, or backed up as one.
pub fn may_be(file: &Path) -> bool {
    matches!(ps2card::read_file(file), Ok(ps2card::Card::Saves(_) | ps2card::Card::Blank))
}

#[cfg(test)]
mod tests;
