//! For emulators that name a save after the file the game is started from, as RetroArch does: small helpers their own
//! files beside this one share.

use super::saver::Way;
use super::{SaveFile, Saves, Unplaced, real};
use crate::emulation::{detect, roots};
use std::path::{Path, PathBuf};

/// Lodestar knows the emulator, but not where this install, or a game started like this, saves.
pub fn unknown(way: &Way) -> Unplaced {
    Unplaced::Emulator(way.emu.name.clone())
}

/// The files `<name><ending>` in `dir`, there or not.
pub fn add(out: &mut Saves, dir: &Path, name: &str, ends: &[&str], core: &'static str) {
    let dir = real(dir);
    out.files.extend(ends.iter().map(|end| SaveFile { dir: dir.clone(), file: format!("{name}{end}").into(), core }));
}

/// A file's name without its last ending.
pub fn stem(file: &Path) -> Option<&str> {
    file.file_stem()?.to_str().filter(|s| !s.is_empty())
}

/// The folder a setting names. None: it names none, and the usual one counts. Err: not one that can be told, or it
/// isn't there now.
pub fn folder(way: &Way, setting: Option<String>, home: &Path) -> Result<Option<PathBuf>, Unplaced> {
    let Some(v) = setting.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else { return Ok(None) };
    let dir = detect::expand_home(&v, home);
    match (dir.is_absolute(), dir.is_dir()) {
        // (From whatever folder the emulator is started in.)
        (false, _) => Err(unknown(way)),
        (_, false) => Err(Unplaced::Away(way.emu.name.clone())),
        _ => Ok(Some(dir)),
    }
}

/// The settings file `file` as text. None: there is none. Err: there is one, but it can't be read, so it may name
/// another folder.
pub fn text(way: &Way, file: &Path) -> Result<Option<String>, Unplaced> {
    match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => roots::saves::text(file).map(Some).ok_or_else(|| unknown(way)),
    }
}

/// [`saver::settings`](super::saver::settings) of a file that must be readable when it is there ([`text`]).
pub fn settings<const N: usize>(
    way: &Way,
    file: &Path,
    wanted: [(&str, &str); N],
) -> Result<[Option<String>; N], Unplaced> {
    text(way, file)?;
    Ok(super::saver::settings(file, wanted))
}
