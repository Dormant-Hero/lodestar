//! Where Supermodel keeps its games' settings and scores (its `Src/OSD/Unix/FileSystemPath.cpp` and
//! `Src/OSD/SDL/Main.cpp`, read December 2026): `NVRAM/<set>.nv`, in `~/.supermodel` when that is there, else in
//! `~/.local/share/supermodel`. It asks the system for the home folder, so an AppImage's own one doesn't count.

use super::saver::{Saver, Way};
use super::{Saves, Unplaced, named};

const NAME: &str = "Supermodel";

pub const SAVER: Saver = Saver { id: "supermodel", name: NAME, program: "supermodel", place };

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|_| false)?;
    // (Started in a folder with its settings in it, it keeps everything there.)
    let there = !way.profile.cwd.is_empty() || way.profile.program.is_some();
    if there && named::beside(way).is_some_and(|d| d.join("Config").is_dir()) {
        return Err(named::unknown(way));
    }
    let home = &way.reg.home;
    let (old, usual) = (home.join(".supermodel"), home.join(".local/share/supermodel"));
    let own = [old, usual].into_iter().find(|d| d.is_dir());
    let own = own.unwrap_or_else(|| named::system_data(way, "supermodel"));
    // It names the file after the set it finds in the zip, whatever the zip is called.
    let is_set = |s: &&str| s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let set = named::stem(&way.e.rom).filter(is_set).ok_or_else(|| named::unknown(way))?;
    named::add(out, &own.join("NVRAM"), set, &[".nv"], NAME);
    Ok(())
}

#[cfg(test)]
mod tests;
