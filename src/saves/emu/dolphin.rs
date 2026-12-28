//! Where Dolphin keeps GameCube games' saves (its `EXI_DeviceMemoryCard.cpp`, `GCMemcardDirectory.cpp`,
//! `MainSettings.cpp` and `GameConfigLoader.cpp`, read December 2026): usually a file for each save, in a folder for
//! all games of a region (`GC/USA/Card A/01-GAME-name.gci`). Dolphin goes by the game's code in the file, whatever it
//! is called. A slot may have a memory card in one file instead, which is shared.

use super::saver::{Saver, Way};
use super::{By, Saves, Told, Unplaced, real};
use crate::emulation::roots;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Not the name of RetroArch's core.
const NAME: &str = "Dolphin on its own";

/// (KDE's file manager is called `dolphin`.)
pub const SAVER: Saver = Saver { id: "dolphin", name: NAME, program: "dolphin-emu", place };

/// What may be in a slot (`EXIDeviceType`).
const CARD_FILE: &str = "1";
const CARD_FOLDER: &str = "8";
const NOTHING: &str = "255";

/// The folders for the regions: how the usual place and a place of the player's call them.
const REGIONS: [(&str, &str); 3] = [("USA", "USA"), ("JAP", "JPN"), ("EUR", "EUR")];

/// The region of a game's code (its last letter), by its place in [`REGIONS`].
fn region(code: &str) -> usize {
    match code.chars().last() {
        Some('E' | 'B' | 'N') => 0,
        Some('J' | 'K' | 'Q' | 'T' | 'W') => 1,
        _ => 2,
    }
}

/// `-u` moves its folders, and `-C Dolphin.Core.GCIFolderAPath=…` sets any option.
fn moves_saves(w: &str) -> bool {
    let w = w.to_lowercase();
    let set = [".slota", ".slotb", ".gcifolder", ".memcard"].iter().any(|k| w.contains(k));
    w.starts_with("-u") || w.starts_with("--u") || set
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    if way.e.platform != "nintendo_gamecube" {
        // (A Wii game's are in Dolphin's copy of the console's memory.)
        return Err(Unplaced::Emulator(format!("{} (Wii)", way.emu.name)));
    }
    way.unmoved(moves_saves)?;
    let unknown = || Unplaced::Number(way.emu.name.clone());
    let id =
        way.number().filter(|n| n.len() == 6 && n.chars().all(|c| c.is_ascii_alphanumeric())).ok_or_else(unknown)?;
    let user = roots::user_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    let config = roots::config_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    let mut shared = false;
    for slot in ["A", "B"] {
        let [kind, folder, exact] = set_for(way, &user, &config, &id, slot)?;
        match kind.as_deref().unwrap_or(if slot == "A" { CARD_FOLDER } else { NOTHING }) {
            CARD_FILE => shared = true,
            CARD_FOLDER => folders(way, out, &user.join(format!("GC/{{}}/Card {slot}")), folder, exact, &id[..4])?,
            _ => {}
        }
    }
    if way.typed().is_some_and(|w| w.iter().any(|w| w.starts_with("-s") || w.starts_with("--s"))) {
        out.notes.push(LOADS_STATE);
    }
    if shared { Err(Unplaced::Shared(way.emu.name.clone())) } else { Ok(()) }
}

/// Said before a restore.
const LOADS_STATE: &str = "This game starts with an argument that has Dolphin load a save state, which can bring back \
                           other progress than the restored saves. To start from them, take that argument out first.";

/// What is in the slot, and its folder, with and without one for each region in it. A game's own settings count over
/// the general ones, the more exact file over the other.
fn set_for(way: &Way, user: &Path, config: &Path, id: &str, slot: &str) -> Result<[Option<String>; 3], Unplaced> {
    let keys = [format!("Slot{slot}"), format!("GCIFolder{slot}Path"), format!("GCIFolder{slot}PathOverride")];
    let own = [id, &id[..3], &id[..1]].map(|n| user.join("GameSettings").join(format!("{n}.ini")));
    let mut out = [const { None }; 3];
    // (`[Main.Core]` is the same section in a game's file.)
    let files = own.iter().flat_map(|f| [(f.clone(), "Core"), (f.clone(), "Main.Core")]);
    for (file, section) in files.chain([(config.join("Dolphin.ini"), "Core")]) {
        let there = way.settings(&file, std::array::from_fn::<_, 3, _>(|i| (section, keys[i].as_str())))?;
        for (o, v) in out.iter_mut().zip(there) {
            *o = o.take().or(v);
        }
    }
    // (An empty one is as if it weren't set; Dolphin takes quotes off.)
    Ok(out.map(|v| v.map(|v| v.trim_matches('"').to_string()).filter(|v| !v.is_empty())))
}

/// The folder of a slot: `usual` with the region for `{}`, or the player's own.
fn folders(
    way: &Way,
    out: &mut Saves,
    usual: &Path,
    folder: Option<String>,
    exact: Option<String>,
    code: &str,
) -> Result<(), Unplaced> {
    let away = |d: &Path| !d.is_absolute() || (!d.is_dir() && !d.parent().is_some_and(Path::is_dir));
    let set = |dir: PathBuf| Told { dir: real(&dir), core: NAME, by: By::Code(code.into()), loose: false };
    if let Some(dir) = exact.map(PathBuf::from) {
        if away(&dir) {
            return Err(Unplaced::Away(way.emu.name.clone()));
        }
        out.told.push(set(dir));
        return Ok(());
    }
    // (Its last part may be a region, any.)
    let base = folder.map(|f| {
        let f = PathBuf::from(f);
        let ends = REGIONS.iter().any(|(_, r)| f.ends_with(r)) || f.ends_with("DEV");
        if ends { f.parent().map(Path::to_path_buf).unwrap_or_default() } else { f }
    });
    if base.as_deref().is_some_and(away) {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    let at = |i: usize| match &base {
        Some(b) => b.join(REGIONS[i].1),
        None => PathBuf::from(usual.to_string_lossy().replace("{}", REGIONS[i].0)),
    };
    let own = region(code);
    out.told.push(set(at(own)));
    // Some games' region isn't the one their code says. No other game has the code, so its saves tell.
    let more = (0..REGIONS.len()).filter(|i| *i != own).map(|i| set(at(i)));
    out.told.extend(more.filter(|t| t.find().is_ok_and(|v| !v.is_empty())));
    Ok(())
}

/// The save file `file` is of the game with this code: by what is in it, as Dolphin tells it. One that isn't there by
/// its name, unless that is one of the player's.
pub fn is_of(file: &Path, code: &str) -> bool {
    match std::fs::metadata(file) {
        Ok(m) => {
            let mut head = [0; 4];
            let mut read = || std::fs::File::open(file)?.read_exact(&mut head);
            m.is_file() && read().is_ok() && head == code.as_bytes()
        }
        Err(_) => {
            let name = file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let mut parts = name.split('-');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(maker), Some(of), Some(_)) if maker.len() == 2 && of.len() == 4 => of == code,
                _ => true,
            }
        }
    }
}

#[cfg(test)]
mod tests;
