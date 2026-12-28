//! What Lodestar knows of one emulator's saves. Each emulator has a file of its own beside this one, with a
//! [`Saver`] in it and a line in [`ALL`]. One that isn't here is said not to be known yet: nothing is guessed.

use super::{Saves, Unplaced, pcsx2, retroarch};
use crate::emulation::detect::{Emulator, Profile};
use crate::emulation::registry::{self, BuildOpts, Registry};
use crate::model::{EmuRef, Game, GameAction};
use std::path::PathBuf;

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
const HOMES: &[&str] = &["HOME=", "XDG_CONFIG_HOME=", "XDG_DATA_HOME="];

const ALL: &[Saver] = &[retroarch::SAVER, pcsx2::SAVER];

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
thread_local! {
    /// One more, for a test.
    pub(crate) static MADE_UP: std::cell::Cell<Option<Saver>> = const { std::cell::Cell::new(None) };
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
