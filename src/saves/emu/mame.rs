//! Where MAME keeps what an arcade machine remembers: scores, settings, progress (its `src/emu/machine.cpp`,
//! `src/emu/emuopts.cpp` and `src/osd/sdl/sdlopts.cpp`, and the Flatpak's `mame.ini`, read December 2026): in
//! `<nvram folder>/<set>`, or `<set>_<number>` with another BIOS than the usual one. MAME's built-in folder depends on
//! where it is started from, so only one its settings name counts.
//!
//! Left out: what a game writes to its hard disk, which is filed by the disk's name, not the game's.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real};
use crate::emulation::detect::{self, InstallKind};
use crate::emulation::roots;
use std::path::PathBuf;

const NAME: &str = "MAME";

pub const SAVER: Saver = Saver { id: "mame", name: NAME, program: "mame", place };

/// The values of `keys` in a settings file's text (`name value` on a line, `#` starts a comment, the last of two
/// counts). No other line is kept.
fn read<const N: usize>(text: &str, keys: [&str; N]) -> [Option<String>; N] {
    let mut out = [const { None }; N];
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once(char::is_whitespace) else { continue };
        let Some(i) = keys.iter().position(|k| *k == key) else { continue };
        let mut quoted = false;
        let comment = value.find(|c| {
            quoted ^= c == '"';
            c == '#' && !quoted
        });
        out[i] = Some(value[..comment.unwrap_or(value.len())].trim().trim_matches('"').to_string());
    }
    out
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    const MOVES: [&str; 5] = ["-nvram_directory", "-inipath", "-homepath", "-noreadconfig", "-norc"];
    way.unmoved(|w| MOVES.contains(&w))?;
    let home = roots::base(way.emu, &way.reg.home).home;
    let own = home.join(".mame");
    let ini = own.join("mame.ini");
    let [main, paths] = read(&way.settings_text(&ini)?.unwrap_or_default(), ["nvram_directory", "inipath"]);
    // A console, a source file or a game can have settings of its own over these. (Those in a folder that hangs on
    // where MAME is started aren't seen.)
    let paths = paths.iter().flat_map(|p| p.split(';')).map(|p| detect::expand_home(p.trim(), &home));
    let mut folders: Vec<PathBuf> = paths.filter(|p| p.is_absolute()).chain([own.clone()]).collect();
    folders.extend(folders.clone().iter().map(|d| d.join("source")));
    for p in folders.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path()) {
        if named::ending(&p) == "ini"
            && let [Some(its)] = read(&way.settings_text(&p)?.unwrap_or_default(), ["nvram_directory"])
            && Some(&its) != main.as_ref()
        {
            return Err(named::unknown(way));
        }
    }
    // (The Flatpak brings settings that say so, for when there are none of the player's.)
    let usual = (matches!(way.emu.kind, InstallKind::Flatpak { .. }) && !ini.exists()).then(|| own.join("nvram"));
    let is_usual = |v: &String| detect::expand_home(v, &home) == own.join("nvram");
    let dir = match main {
        // (Not there before the first game that writes one.)
        Some(v) if is_usual(&v) => own.join("nvram"),
        set => named::folder(way, set, &home)?.or(usual).ok_or_else(|| named::unknown(way))?,
    };
    let set = named::stem(&way.e.rom).ok_or_else(|| named::unknown(way))?;
    for names in ["{id}", "{id}_[0-9]", "{id}_[0-9][0-9]"] {
        // (A name of three letters is too short to be sure of.)
        out.sets.push(SaveSet::new(real(&dir), names, set, NAME).ok_or_else(|| named::unknown(way))?);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
