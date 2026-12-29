//! What Lodestar knows of one emulator's saves. Each emulator has a file of its own beside this one, with a
//! [`Saver`] in it and a line in [`ALL`]. One that isn't here is said not to be known yet: nothing is guessed.

use super::{
    Saves, Unplaced, ares, azahar, cemu, dolphin, duckstation, flycast, mame, mednafen, melonds, mesen, mgba, n64,
    pcsx2, ppsspp, retroarch, rpcs3, ryujinx, shadps4, snes9x, supermodel, vita3k, yuzu,
};
use crate::emulation::detect::{Emulator, Profile};
use crate::emulation::registry::{self, BuildOpts, Registry};
use crate::model::{EmuRef, Game, GameAction};
use crate::scan::emulation::identify::{disc_number, is_chd};
use std::path::{Path, PathBuf};

/// One emulator.
#[derive(Clone, Copy)]
pub struct Saver {
    /// Its id in [`crate::emulation::defs`].
    pub id: &'static str,
    /// What backups of its saves say they were made with, and the player is told. (RetroArch's: each core's own
    /// name.) No core's name, nor another emulator's.
    pub name: &'static str,
    /// How its program's name starts, in lower case. While one is open, whatever started it, it may write saves.
    /// (Not the start of another program's: `dolphin` is also a file manager.)
    pub program: &'static str,
    /// Adds what the game started this way may save. Err: why that can't be told, or not all of it.
    pub place: fn(&Way, &mut Saves) -> Result<(), Unplaced>,
}

/// What launch options move an emulator's folders with.
const HOMES: &[&str] = &["HOME=", "XDG_CONFIG_HOME=", "XDG_DATA_HOME=", "DOLPHIN_EMU_USERPATH="];

const ALL: &[Saver] = &[
    retroarch::SAVER,
    pcsx2::SAVER,
    ppsspp::SAVER,
    melonds::SAVER,
    mgba::SAVER,
    dolphin::SAVER,
    duckstation::SAVER,
    snes9x::SAVER,
    mesen::SAVER,
    mednafen::SAVER,
    ares::SAVER,
    supermodel::SAVER,
    flycast::SAVER,
    mame::SAVER,
    n64::MUPEN_SAVER,
    n64::RMG_SAVER,
    n64::GOPHER_SAVER,
    shadps4::SAVER,
    vita3k::SAVER,
    azahar::AZAHAR,
    azahar::LIME3DS,
    azahar::CITRA,
    yuzu::EDEN,
    yuzu::CITRON,
    yuzu::SUDACHI,
    rpcs3::SAVER,
    cemu::SAVER,
    ryujinx::SAVER,
];

/// The emulator with this id.
pub fn of(id: &str) -> Option<Saver> {
    #[cfg(test)]
    if let Some(s) = MADE_UP.get().filter(|s| s.id == id) {
        return Some(s);
    }
    ALL.iter().copied().find(|s| s.id == id)
}

/// What a backup was made with, for the player: an emulator, or one of RetroArch's cores.
pub fn said(made: &str) -> String {
    #[cfg(test)]
    let more = MADE_UP.get();
    #[cfg(not(test))]
    let more: Option<Saver> = None;
    if ALL.iter().chain(&more).any(|s| s.name == made) { made.to_string() } else { format!("RetroArch's {made} core") }
}

#[cfg(test)]
pub(crate) fn ids() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|s| s.id)
}

#[cfg(test)]
thread_local! {
    /// One more, for a test.
    pub(crate) static MADE_UP: std::cell::Cell<Option<Saver>> = const { std::cell::Cell::new(None) };
}

/// A settings file is never this large.
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// The values `wanted` (`[section]`, `key`; their case doesn't matter) has in an emulator's settings file, where the
/// first of two counts. No other line is kept, as these files also hold logins; don't log a value.
///
/// A file that can't be read is as one that isn't there: where it may name a save folder, use [`Way::settings`].
pub fn settings<const N: usize>(file: &Path, wanted: [(&str, &str); N]) -> [Option<String>; N] {
    read_settings(file, wanted).unwrap_or([const { None }; N])
}

fn read_settings<const N: usize>(file: &Path, wanted: [(&str, &str); N]) -> Option<[Option<String>; N]> {
    let mut out = [const { None }; N];
    let bytes = read(file)?;
    let mut section = String::new();
    for line in String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            section = s.trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| !line.starts_with([';', '#'])) else { continue };
        let is = |(s, key): &(&str, &str)| s.eq_ignore_ascii_case(&section) && key.eq_ignore_ascii_case(k.trim());
        if let Some(i) = wanted.iter().position(is) {
            out[i].get_or_insert_with(|| v.trim().to_string());
        }
    }
    Some(out)
}

/// What is in a settings file. None: it isn't there, or can't be read.
fn read(file: &Path) -> Option<Vec<u8>> {
    let sized = std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
    std::fs::read(file).ok().filter(|_| sized)
}

/// One way a game is started.
pub struct Way<'a> {
    pub game: &'a Game,
    pub reg: &'a Registry,
    pub emu: &'a Emulator,
    pub profile: &'a Profile,
    /// The game, with the ROM this way starts.
    pub e: &'a EmuRef,
    /// The player's action, when it is one.
    pub action: Option<&'a GameAction>,
    /// The files the emulator is given: each disc, or a playlist.
    pub started: Vec<PathBuf>,
}

impl Way<'_> {
    /// Every argument the player or the profile gives the emulator. None: one of them can't be read.
    pub fn typed(&self) -> Option<Vec<String>> {
        let o = BuildOpts { fullscreen: None, game: Some(self.game), action: self.action };
        registry::typed_words(self.reg, self.emu, self.profile, &self.e.platform, &o)
    }

    /// The number of the game this way starts, as its file has it ("ULUS-12345"). Only a file the library hasn't
    /// read (a `.chd`, another ROM of the game) is opened for it.
    pub fn number(&self) -> Option<String> {
        let scanned = self.game.emu.as_ref().filter(|e| e.rom == self.e.rom);
        let inside = |look: bool| look.then(|| disc_number(&self.e.rom))?;
        // (The number the library has for a `.chd` goes by the file's name alone.)
        inside(is_chd(&self.e.rom))
            .or_else(|| self.e.serial.clone())
            .or_else(|| scanned?.serial.clone())
            .or_else(|| inside(scanned.is_none()))
    }

    /// [`settings`] of one of the emulator's files. Err: it is there, but can't be read.
    pub fn settings<const N: usize>(
        &self,
        file: &Path,
        wanted: [(&str, &str); N],
    ) -> Result<[Option<String>; N], Unplaced> {
        match read_settings(file, wanted) {
            Some(v) => Ok(v),
            None => self.gone(file).map(|()| [const { None }; N]),
        }
    }

    /// The text of one of the emulator's settings files. Never log it. None: there is none. Err as in
    /// [`Self::settings`].
    pub fn settings_text(&self, file: &Path) -> Result<Option<String>, Unplaced> {
        match read(file) {
            Some(b) => Ok(Some(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string())),
            None => self.gone(file).map(|()| None),
        }
    }

    /// Err: `file` is there.
    fn gone(&self, file: &Path) -> Result<(), Unplaced> {
        let gone = std::fs::metadata(file).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if gone { Ok(()) } else { Err(Unplaced::Settings(self.emu.name.clone())) }
    }

    /// Err when an argument that `moves` the saves, or one that can't be read, starts the game, or its launch options
    /// may send them elsewhere.
    pub fn unmoved(&self, moves: impl Fn(&str) -> bool + Copy) -> Result<(), Unplaced> {
        let typed = self.typed().is_some_and(|words| !words.iter().any(|w| moves(w)));
        if typed && !self.launch_moves_saves(moves) { Ok(()) } else { Err(Unplaced::Arguments) }
    }

    /// The game's own launch options may send its saves elsewhere: a command of its own, another home or config
    /// folder, or an argument that `moves` them.
    pub fn launch_moves_saves(&self, moves: impl Fn(&str) -> bool) -> bool {
        let Some(o) = &self.game.launch_override else { return false };
        let own_command = o.command.as_deref().is_some_and(|c| !c.trim().is_empty());
        let Ok(words) = crate::launch::split_command(&o.options) else { return true };
        let after = words.iter().skip_while(|w| *w != "%command%").count();
        // (Words before `%command%` are other programs' and variables; without it, all are the game's.)
        let args = if after == 0 { &words[..] } else { &words[words.len() - after..] };
        own_command || words.iter().any(|w| HOMES.iter().any(|h| w.starts_with(h))) || args.iter().any(|w| moves(w))
    }
}
