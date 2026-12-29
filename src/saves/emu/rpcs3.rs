//! Where RPCS3 keeps its games' saves (its `Emu/Cell/Modules/cellSaveData.cpp`, `rpcs3qt/user_manager_dialog.cpp` and
//! `Emu/vfs_config.cpp`, read December 2026): in `home/<user>/savedata` on the console's drive, `dev_hdd0`, in folders
//! the game names itself. It may have many, and nearly always their names start with its number. (`.working_…` and
//! `.backup_…` are RPCS3's own copies, half made or old.)

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real};
use crate::emulation::roots;
use std::path::Path;

const NAME: &str = "RPCS3";

pub const SAVER: Saver = Saver { id: "rpcs3", name: NAME, program: "rpcs3", place };

/// Said before a restore.
const GAME_DATA: &str = "Some PS3 games also keep progress in the data they install. That isn't in the backup and stays as \
                         it is.";

/// Said before a restore.
const LOADS_STATE: &str = "This game starts with an argument that has RPCS3 load a save state, which can bring back other \
                           progress than the restored saves. To start from them, take that argument out first.";

/// After the emulator's name, for a PlayStation game from the store: its saves are on memory cards.
pub const CLASSICS: &str = " (PS1 Classics)";

/// The user RPCS3 makes when it first starts.
const FIRST: &str = "00000001";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|_| false)?;
    named::in_the_usual_folders(way, "", "rpcs3")?;
    let files = roots::user_dir(way.emu, &way.reg.home).ok_or_else(|| named::unknown(way))?.path;
    way.settings_text(&files.join("vfs.yml"))?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let id = way.number().map(|n| n.replace('-', "")).filter(|n| is_number(n)).ok_or_else(no_number)?;
    let drive = named::there(way, roots::saves::rpcs3_hdd0(way.emu, &way.reg.home))?;
    let dir = real(&drive.join("home"));
    let set = |names: &str| SaveSet::new(dir.clone(), names, &id, NAME).ok_or_else(no_number);
    let mut users = named::folders(way, &dir, |n| n.len() == 8 && named::is_number(n) && n != "00000000")?;
    if users.is_empty() {
        users.push(FIRST.into());
    }
    for user in &users {
        let its = set(&format!("{user}/savedata/{{id}}*"))?;
        out.sets.push(its.of(called(&dir.join(user), user)).reused());
    }
    out.unused.push((set("[0-9]*/savedata/{id}*")?, Unplaced::Profile(way.emu.name.clone())));
    out.notes.push(GAME_DATA);
    if way.typed().is_some_and(|w| w.iter().any(|w| w.starts_with("--savestate") || w.starts_with("--last-savestate")))
    {
        out.notes.push(LOADS_STATE);
    }
    // (A PlayStation game from the store: its memory cards, which aren't backed up yet.)
    if ["_mc1.VM1", "_mc2.VM1"].iter().any(|c| drive.join("savedata/vmc").join(format!("{id}{c}")).exists()) {
        return Err(Unplaced::Emulator(format!("{}{CLASSICS}", way.emu.name)));
    }
    let saved = out.sets.iter().any(|s| s.core == NAME && !s.folders().0.is_empty());
    if !saved && users.iter().any(|u| others(&dir.join(u).join("savedata"))) {
        return Err(Unplaced::OtherNames(way.emu.name.clone()));
    }
    Ok(())
}

/// A game's number, without its dash: "BLES01234".
fn is_number(n: &str) -> bool {
    n.len() == 9 && n.bytes().take(4).all(|b| b.is_ascii_uppercase()) && n.bytes().skip(4).all(|b| b.is_ascii_digit())
}

/// There are saves in `dir`. With none under the game's number, they may be its all the same: some games go by the
/// number of another edition, or by no number.
fn others(dir: &Path) -> bool {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.filter(|e| e.path().is_dir()).any(|e| !e.file_name().to_string_lossy().starts_with('.'))
}

/// A user, by name too: RPCS3 gives a new user the number of one that was deleted.
pub fn called(dir: &Path, number: &str) -> String {
    let name = roots::saves::if_there(&dir.join("localusername")).unwrap_or_default();
    // (As many letters as RPCS3 shows.)
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(16).collect();
    named::user(&name, number)
}

#[cfg(test)]
mod tests;
