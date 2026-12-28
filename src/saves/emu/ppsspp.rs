//! Where PPSSPP keeps its games' saves (its `Core/Dialog/SavedataParam.cpp`, `UI/NativeApp.cpp` and
//! `UI/GameInfoCache.cpp`, read December 2026): each save is a folder in the memory stick's `PSP/SAVEDATA`, named
//! after the game's number and what the game calls it (`ULUS12345DATA00`). The memory stick is its own folder, which
//! no setting moves on Linux. PPSSPP itself takes every folder that starts with the number for the game's.

use super::saver::{Saver, Way, settings};
use super::{SaveSet, Saves, Unplaced, real};
use crate::emulation::roots;

const NAME: &str = "PPSSPP";

pub const SAVER: Saver = Saver { id: "ppsspp", name: NAME, program: "ppsspp", place };

/// Said before a restore.
const LOADS_STATE: &str = "PPSSPP is set to load a save state when this game starts, which can bring back other \
                           progress than the restored saves. To start from them, turn that off first (in PPSSPP: \
                           Settings → System → Auto load savestate).";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    let of = |w: &str, name: &str| w.split('=').next() == Some(name);
    way.unmoved(|w| of(w, "--memstick"))?;
    let unknown = || Unplaced::Number(way.emu.name.clone());
    let number = way.number().ok_or_else(unknown)?.replace('-', "");
    let user = roots::user_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    let dir = real(&user.join("PSP/SAVEDATA"));
    out.sets.push(SaveSet::new(dir, "{id}*", &number, NAME).ok_or_else(unknown)?);
    // (A game's own settings count over the general ones.)
    let set = |file: String| {
        let [v] = settings(&user.join("PSP/SYSTEM").join(file), [("General", "AutoLoadSaveState")]);
        v
    };
    let state = set(format!("{number}_ppsspp.ini")).or_else(|| set("ppsspp.ini".into()));
    if state.is_some_and(|v| v != "0") || way.typed().is_some_and(|words| words.iter().any(|w| of(w, "--state"))) {
        out.notes.push(LOADS_STATE);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
