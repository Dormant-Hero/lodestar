//! Emulated games' saves. They lie among other games' files, beside ROMs, BIOS files, keys and
//! settings that hold logins, so only known kinds of save file are ever picked up, and every one
//! passes a last check ([`guard`]) before it goes into a backup or comes out of one.

use crate::emulation::registry::Registry;
use crate::model::Game;
use std::path::PathBuf;
use std::sync::Arc;

pub mod guard;

/// An emulated game, as the backup thread needs it (taken on the UI thread, nothing read).
#[derive(Clone, Debug)]
pub struct EmuGame {
    /// With its ROMs and the player's choice of emulator.
    #[expect(dead_code, reason = "the search for its saves reads it, in the next step")]
    pub game: Arc<Game>,
    /// The emulators found and their settings; None before the first look for them.
    pub reg: Option<Arc<Registry>>,
    /// Every game file of the library. None: not given, and then nothing passes the last check.
    pub roms: Option<Arc<guard::Roms>>,
}

impl EmuGame {
    /// None: not an emulated game.
    pub fn of(g: &Game) -> Option<EmuGame> {
        g.emu.as_ref()?;
        Some(EmuGame { game: Arc::new(g.clone()), reg: crate::emulation::registry::current(), roms: None })
    }

    /// Take out of `files` (in the folder `root`) what may not be in a backup: how many.
    pub fn keep_allowed(&self, root: &std::path::Path, files: &mut Vec<PathBuf>) -> usize {
        let guard = guard::Guard::of(self);
        let before = files.len();
        files.retain(|f| guard.refuses(&root.join(f)).is_none());
        before - files.len()
    }
}
