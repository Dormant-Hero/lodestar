//! Where mGBA on its own keeps its games' saves (its `src/core/directories.c`, `core.c` and `config.c`, and the Qt
//! program's `CoreManager.cpp`, read December 2026): `<ROM's name>.sav`, beside the ROM or in the folder its
//! settings name. A ROM in an archive goes by the archive's name.

use super::saver::{Saver, Way};
use super::{SaveFile, Saves, Unplaced, real};
use crate::emulation::detect::InstallKind;
use crate::emulation::roots;
use std::path::{Path, PathBuf};

/// Not the name of RetroArch's core, whose files have other names.
const NAME: &str = "mGBA on its own";

pub const SAVER: Saver = Saver { id: "mgba", name: NAME, program: "mgba", place };

/// Said before a restore.
const LOADS_STATE: &str = "mGBA loads a save state it made of this game when the game starts, which can bring back \
                           other progress than the restored saves. To start from them, turn that off first (in mGBA: \
                           Tools → Settings → Load last state).";

/// `-C option=value` sets any option. (Also in a row of short ones; a long one may be cut short.)
fn moves_saves(w: &str) -> bool {
    w.starts_with("--co") || (w.starts_with('-') && !w.starts_with("--") && w.contains('C'))
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(moves_saves)?;
    let away = || Unplaced::Away(way.emu.name.clone());
    let own = roots::user_dir(way.emu, &way.reg.home).ok_or_else(away)?.path;
    // The Qt program's own section counts over the general one, which is on top without a name.
    let sdl = matches!(&way.emu.kind, InstallKind::Binary { path } if path.ends_with("mgba"));
    let port = if sdl { "ports.sdl" } else { "ports.qt" };
    let keys = ["savegamePath", "savePlayerId", "autoload", "savestatePath"];
    let config = own.join("config.ini");
    let (first, then) =
        (way.settings(&config, keys.map(|k| (port, k)))?, way.settings(&config, keys.map(|k| ("", k)))?);
    let mut set = first.into_iter().zip(then).map(|(a, b)| a.or(b).filter(|v| !v.is_empty()));
    let [folder, player, autoload, states] = std::array::from_fn(|_| set.next().flatten());
    // (Relative to its own folder. It makes the folder, but not on a drive that isn't there.)
    let folder = folder.map(|v| own.join(v));
    if folder.as_ref().is_some_and(|d| !d.is_dir() && !d.parent().is_some_and(Path::is_dir)) {
        return Err(away());
    }
    let end = match player.and_then(|p| p.parse::<u32>().ok()) {
        Some(n) if n > 1 => format!(".sa{n}"),
        _ => ".sav".to_string(),
    };
    let states = states.map(|v| own.join(v));
    for f in &way.started {
        let (Some(name), Some(beside)) = (f.file_stem().and_then(|n| n.to_str()), f.parent()) else { continue };
        let dir = real(folder.as_deref().unwrap_or(beside));
        out.files.push(SaveFile { dir, file: PathBuf::from(format!("{name}{end}")), core: NAME });
        let state = states.as_deref().unwrap_or(beside).join(format!("{name}.ss0"));
        let given = |w: &String| w.starts_with("-t") || w.starts_with("--savestate");
        if (autoload.as_deref() != Some("0") && state.is_file()) || way.typed().is_some_and(|w| w.iter().any(given)) {
            out.notes.push(LOADS_STATE);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
