//! Where Eden, and the other emulators made from yuzu, keep their games' saves (Eden's
//! `src/core/file_sys/savedata_factory.cpp` and `src/core/hle/service/acc/profile_manager.cpp`, the same files of yuzu
//! and of a public copy of Citron, read December 2026; of Sudachi no source was found, it is taken to be like yuzu): in
//! `user/save`, in a folder for each profile and in it one for each title id. A newer layout counts where its folder is
//! there.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real, users::EVERYONES};
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;
use std::path::{Path, PathBuf};

pub const EDEN: Saver = Saver { id: "eden", name: "Eden", program: "eden", place: |w, o| place(w, o, "Eden", "eden") };
pub const CITRON: Saver =
    Saver { id: "citron", name: "Citron", program: "citron", place: |w, o| place(w, o, "Citron", "citron") };
pub const SUDACHI: Saver =
    Saver { id: "sudachi", name: "Sudachi", program: "sudachi", place: |w, o| place(w, o, "Sudachi", "sudachi") };

/// A profile, by the 16 bytes it is known by.
type Profile = [u8; 16];

/// What isn't any profile's is of this one: the whole console's.
const CONSOLE: Profile = [0; 16];

/// `own`: the name of its folder.
fn place(way: &Way, out: &mut Saves, core: &'static str, own: &str) -> Result<(), Unplaced> {
    static TITLES: named::Once<Option<u64>> = named::Once::new();
    way.unmoved(|w| w.starts_with("-c") || w.starts_with("--config"))?;
    named::in_the_usual_folders(way, own, own)?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let title = TITLES.get(&way.e.rom, title_id::switch).flatten().ok_or_else(no_number)?;
    let nand = named::there(way, roots::saves::switch_nand(way.emu, &way.reg.home))?;
    let saves = named::there(way, roots::saves::switch_saves(way.emu, &way.reg.home, title))?;
    let (dir, id) = (real(&saves.join("user/save")), format!("{title:016X}"));
    let set = |names: &str| SaveSet::new(dir.clone(), names, &id, core).ok_or_else(no_number);
    // (A game of several programs saves as each of them in the older layout, by the last digits. An update's id has 8 in
    // them.)
    let parts = |profile: &str| {
        SaveSet::new(dir.clone(), &format!("{profile}/{{id}}0[0-9A-F]"), &id[..14], core).ok_or_else(no_number)
    };
    let mut its = profiles(&nand.join("system/save/8000000000000010/su/avators/profiles.dat"))
        .ok_or_else(|| named::unknown(way))?;
    its.push((CONSOLE, EVERYONES.into()));
    for (p, name) in &its {
        let newer = if *p == CONSOLE { "device".to_string() } else { format!("account/{}", hex(p)) };
        let there = std::fs::symlink_metadata(dir.join(&newer).join(&id).join("0")).is_ok();
        let both = (set(&format!("{newer}/{{id}}/0"))?, parts(&old(p))?);
        let (its, not) = if there { both } else { (both.1, both.0) };
        out.unused.push((not, Unplaced::Moved(way.emu.name.clone())));
        out.sets.push(its.of(name.clone()));
    }
    // Those of a profile that was deleted, or lost with `profiles.dat`: nothing reads them.
    let gone = Unplaced::Profile(way.emu.name.clone());
    for its in [parts("0000000000000000/*")?, set("account/*/{id}/0")?] {
        out.unused.push((its, gone.clone()));
    }
    let known =
        |name: &str| its.iter().any(|(p, _)| name == old(p).rsplit('/').next().unwrap_or_default() || name == hex(p));
    let mut left = false;
    let older = (0..16).map(|n| format!("{}{n:02X}", &id[..14])).collect();
    for (all, saves) in [("0000000000000000", older), ("account", vec![format!("{id}/0")])] {
        let all = dir.join(all);
        let some = |d: PathBuf| d.read_dir().is_ok_and(|mut d| d.next().is_some());
        let saved = |p: &String| saves.iter().any(|s: &String| some(all.join(p).join(s)));
        left |= named::folders(way, &all, |p| !known(p))?.iter().any(saved);
    }
    if left { Err(gone) } else { Ok(()) }
}

fn hex(p: &Profile) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}

/// The profile's folder in the older layout: its bytes the other way round.
fn old(p: &Profile) -> String {
    let name: String = p.iter().rev().map(|b| format!("{b:02X}")).collect();
    format!("0000000000000000/{name}")
}

/// The profiles in `file`: eight places of 0xC8 bytes from 0x10 on, each with the profile's bytes first and its name, of
/// 32 bytes, at 0x28. A file that is too short counts as none, as the emulator then makes a new profile. None: it can't
/// be read.
fn profiles(file: &Path) -> Option<Vec<(Profile, String)>> {
    const PLACES: usize = 8;
    const ONE: usize = 0xC8;
    const FIRST: usize = 0x10;
    let bytes = match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        m => m.ok().filter(|m| m.is_file() && m.len() < 1 << 20).and_then(|_| std::fs::read(file).ok())?,
    };
    if bytes.len() < FIRST + PLACES * ONE {
        return Some(vec![]);
    }
    let place = |n: usize| {
        let one = bytes.get(FIRST + n * ONE..FIRST + (n + 1) * ONE)?;
        let name = String::from_utf8_lossy(one.get(0x28..0x48)?.split(|b| *b == 0).next()?).trim().to_string();
        Some((*one.first_chunk::<16>()?, format!("{name} (profile {})", n + 1).trim().to_string()))
    };
    Some((0..PLACES).filter_map(place).filter(|(p, _)| *p != CONSOLE).collect())
}

#[cfg(test)]
mod tests;
