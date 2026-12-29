//! A memory card that many games save on. It is backed up and restored whole, as an item of its own beside the
//! games: once, however many of them were played.

use super::ps2card::{self, Card, Save};
use super::saver::Saver;
use super::{dolphin, duckstation, foldercard, pcsx2};
use crate::emulation::detect::Emulator;
use crate::emulation::registry::Registry;
use crate::model::{EmuRef, Game, GameId, Source};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub mod alone;
pub mod saved;

/// How a card's id starts. (An emulated game's starts with its ROM folder's id.)
const PREFIX: &str = "card:";

/// An emulator with such cards.
pub struct Maker {
    /// Backups of its cards say they were made with its name ([`super::SaveFile::core`]).
    pub saver: Saver,
    /// What the player calls it. Its cards' names start so.
    pub name: &'static str,
    /// The console, and what its games are listed in ([`crate::emulation::romdb`]).
    pub platform: &'static str,
    pub database: &'static str,
    pub format: Format,
    /// How one game is put back out of a card. None: it can't be.
    pub one_game: Option<alone::Alone>,
    /// The cards of one install, by its settings and what is in its folder for them.
    pub cards_of: fn(&Emulator, &Path) -> Vec<CardFile>,
}

impl Maker {
    /// A card of it may be a folder.
    pub fn folders(&self) -> bool {
        self.one_game.as_ref().is_some_and(|a| a.folders)
    }
}

impl std::fmt::Debug for Maker {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

/// How a console's cards are written.
#[derive(Clone, Copy)]
pub struct Format {
    pub largest: u64,
    /// A card's file is one of a few sizes.
    pub is_size: fn(u64) -> bool,
    pub read_file: fn(&Path) -> std::io::Result<Card>,
    pub read: fn(&[u8]) -> std::io::Result<Card>,
    /// The number of the game a save on it is of, by the save's name.
    pub serial: fn(&str) -> Option<&str>,
    /// That save is the console's own settings, no game's.
    pub is_system: fn(&str) -> bool,
}

impl Format {
    /// These saves are worth a backup: a game's is among them, or they can't be told.
    pub fn has_games(&self, saves: &Option<Vec<Save>>) -> bool {
        saves.as_ref().is_none_or(|v| v.iter().any(|s| !(self.is_system)(&s.folder)))
    }
}

static MAKERS: &[Maker] = &[pcsx2::CARDS, duckstation::CARDS, dolphin::CARDS];

/// The emulator with this id, when it has cards.
pub fn maker(id: &str) -> Option<&'static Maker> {
    MAKERS.iter().find(|m| m.saver.id == id)
}

/// One of them is for this console.
pub fn is_platform(platform: &str) -> bool {
    MAKERS.iter().any(|m| m.platform == platform)
}

/// The one with the card `g`.
pub fn maker_of(g: &Game) -> Option<&'static Maker> {
    file(g).and(maker(&g.emu.as_ref()?.emulator))
}

/// The one whose backups say they were made with `core`.
pub fn maker_with(core: &str) -> Option<&'static Maker> {
    MAKERS.iter().find(|m| m.saver.name == core)
}

/// … with a card called `name`, which may not be here (any more).
pub fn maker_by_name(name: &str) -> Option<&'static Maker> {
    MAKERS.iter().find(|m| name.strip_prefix(m.name).is_some_and(|rest| rest.starts_with(' ')))
}

/// What is on a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum On {
    /// Its saves. None: they can't be told.
    Saves(Option<Vec<Save>>),
    /// Nothing, or it isn't there (any more).
    Nothing,
}

/// A memory card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFile {
    /// Its file, or its folder. Links followed.
    pub path: PathBuf,
    /// "PCSX2 memory card 1", "PCSX2 memory card (Quest)".
    pub name: String,
    pub on: On,
}

/// The cards of every emulator here, each file once, and whose each is. Reads the emulators' settings and the cards'
/// lists of saves.
pub fn cards(reg: &Registry) -> Vec<(CardFile, &'static Maker)> {
    let mut out: Vec<(CardFile, &Maker)> = vec![];
    for emu in &reg.emulators {
        let Some(m) = maker(&emu.def) else { continue };
        for mut c in (m.cards_of)(emu, &reg.home) {
            if out.iter().any(|(o, _)| o.path == c.path) {
                continue;
            }
            // (Two installs, each with a card 1.)
            if out.iter().any(|(o, _)| o.name == c.name) && !emu.how.is_empty() {
                c.name = format!("{} ({})", c.name, emu.how);
            }
            out.push((c, m));
        }
    }
    out
}

/// The card as an item to back up. Its id goes by where it is, from the home folder on: the same card, whatever
/// it is called, and the same after a new install.
pub fn item(c: &CardFile, m: &Maker, home: &Path) -> Game {
    let source_id = format!("{PREFIX}{}", crate::saves::find::portable(&c.path, None, None, &super::real(home)));
    // (Below zero: no game of the library's. Never kept.)
    let mut hash = std::hash::DefaultHasher::new();
    source_id.hash(&mut hash);
    let id = -((hash.finish() >> 2) as GameId) - 1;
    let emu =
        EmuRef { platform: m.platform.into(), rom: c.path.clone(), emulator: m.saver.id.into(), ..Default::default() };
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

/// How an emulator keeps a card (PCSX2 has both). Both kinds have the same names and places.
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
    pub fn not_over(self, name: &str, m: &Maker) -> String {
        let e = m.name;
        let (then, now) = if self == Kept::Folder { ("a folder", "a file") } else { ("a file", "a folder") };
        format!(
            "This backup is of a card that {e} kept as {then}, and the card here is {now}. To restore it, first move \
             or rename {name} in {e}'s folder for memory cards."
        )
    }
}

/// There is something on the card to back up: not when it is empty, or was wiped. None: it can't be read.
pub fn has_games(file: &Path, m: &Maker) -> Option<bool> {
    if file.is_dir() {
        return Some(ps2card::FORMAT.has_games(&Some(foldercard::names(file).ok()?)));
    }
    match (m.format.read_file)(file).ok()? {
        Card::Saves(v) => Some(m.format.has_games(&v)),
        Card::Blank | Card::Not => Some(false),
    }
}

/// When something on it was last written.
pub fn written(file: &Path) -> Option<SystemTime> {
    if file.is_dir() { foldercard::written(file) } else { file.metadata().ok()?.modified().ok() }
}

/// What is there may be replaced by a card's file, or backed up as one.
pub fn may_be(file: &Path, m: &Maker) -> bool {
    matches!((m.format.read_file)(file), Ok(Card::Saves(_) | Card::Blank))
}

#[cfg(test)]
mod tests;
