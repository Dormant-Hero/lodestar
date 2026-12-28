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
    /// How its program's name starts, in lower case. While one is open, whatever started it, it may write saves.
    /// (Not the start of another program's: `dolphin` is also a file manager.)
    pub program: &'static str,
    /// Adds what the game started this way may save. Err: why that can't be told, or not all of it.
    pub place: fn(&Way, &mut Saves) -> Result<(), Unplaced>,
}

const ALL: &[Saver] = &[retroarch::SAVER, pcsx2::SAVER];

/// The emulator with this id.
pub fn of(id: &str) -> Option<Saver> {
    ALL.iter().copied().find(|s| s.id == id)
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

    /// The game's own launch options may send its saves elsewhere: a command of its own, another home or config
    /// folder, or an argument that `moves` them.
    pub fn launch_moves_saves(&self, moves: impl Fn(&str) -> bool) -> bool {
        let Some(o) = &self.game.launch_override else { return false };
        let own_command = o.command.as_deref().is_some_and(|c| !c.trim().is_empty());
        let Ok(words) = crate::launch::split_command(&o.options) else { return true };
        let after = words.iter().skip_while(|w| *w != "%command%").count();
        // (Words before `%command%` are other programs' and variables; without it, all are the game's.)
        let args = if after == 0 { &words[..] } else { &words[words.len() - after..] };
        own_command
            || words.iter().any(|w| w.starts_with("HOME=") || w.starts_with("XDG_CONFIG_HOME="))
            || args.iter().any(|w| moves(w))
    }
}
