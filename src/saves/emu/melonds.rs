//! Where melonDS on its own keeps its games' saves (its `src/frontend/qt_sdl/EmuInstance.cpp`, `Window.cpp` and
//! `Config.cpp`, read December 2026): `<ROM's name>.sav`, beside the ROM or in the folder its settings name. A ROM
//! in an archive goes by its own name, not the archive's. (`.sav.2` is a second window's.)

use super::saver::{Saver, Way};
use super::{SaveFile, Saves, Unplaced, real};
use crate::emulation::{roots, zipread};
use std::path::{Path, PathBuf};

/// Not the name of RetroArch's core, whose files have other names.
const NAME: &str = "melonDS on its own";

pub const SAVER: Saver = Saver { id: "melonds", name: NAME, program: "melonds", place };

/// What it opens in an archive.
const ROMS: &[&str] = &["nds", "srl", "dsi", "ids", "gba", "agb"];

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    // (`-a`: another file in the archive.)
    way.unmoved(|w| w.starts_with("--archive") || (w.starts_with("-a") && !w.starts_with("--")))?;
    let away = || Unplaced::Away(way.emu.name.clone());
    let own = roots::user_dir(way.emu, &way.reg.home).ok_or_else(away)?.path;
    let folder = save_folder(way, &own)?;
    // (It doesn't make the folder, and one that isn't a whole path depends on where it was started.)
    if folder.as_ref().is_some_and(|d| !d.is_absolute() || !d.is_dir()) {
        return Err(away());
    }
    for f in &way.started {
        let Some(name) = rom_name(f).ok_or_else(|| Unplaced::Packed(way.emu.name.clone()))? else { continue };
        let Some(beside) = f.parent() else { continue };
        let dir = real(folder.as_deref().unwrap_or(beside));
        out.names.push(name.clone());
        out.files.push(SaveFile { dir, file: PathBuf::from(format!("{name}.sav")), core: NAME });
    }
    Ok(())
}

/// `SaveFilePath` of its first window. Before 1.0 it was in `melonDS.ini`, which is read as long as there is no newer
/// file.
fn save_folder(way: &Way, own: &Path) -> Result<Option<PathBuf>, Unplaced> {
    let set = if let Some(text) = way.settings_text(&own.join("melonDS.toml"))? {
        // (One it can't make sense of is as if it were empty.)
        let all = text.parse::<toml::Table>().unwrap_or_default();
        all.get("Instance0").and_then(|i| i.get("SaveFilePath")?.as_str()).map(str::to_string)
    } else {
        let [v] = way.settings(&own.join("melonDS.ini"), [("", "SaveFilePath")])?;
        v
    };
    Ok(set.filter(|v| !v.is_empty()).map(PathBuf::from))
}

/// What the save of the game file `f` is called, without its ending (Some(None): it has no name in plain text). None:
/// it is in an archive and which one it is can't be told.
fn rom_name(f: &Path) -> Option<Option<String>> {
    let ending = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = |p: &Path| p.file_stem().and_then(|n| n.to_str()).map(str::to_string);
    match ending(f).as_str() {
        "zip" => {
            let inside = zipread::list(f)?.into_iter().map(|e| PathBuf::from(e.name));
            let mut roms = inside.filter(|p| ROMS.contains(&ending(p).as_str()));
            let one = roms.next().filter(|_| roms.next().is_none())?;
            Some(stem(&one))
        }
        "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" => None,
        "zst" => Some(stem(f).and_then(|n| stem(Path::new(&n)))),
        _ => Some(stem(f)),
    }
}

#[cfg(test)]
mod tests;
