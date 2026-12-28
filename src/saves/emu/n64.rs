//! Where the Nintendo 64 emulators that name a save after what is in the ROM keep them (read December 2026):
//! - Mupen64Plus and RMG, which is built on it (`src/main/main.c` and `src/main/rom.c` of mupen64plus-core;
//!   `Source/RMG-Core/Directories.cpp`): `<title>-<start of the ROM's MD5>.eep` and so on. The title is from a list of
//!   its own, so the sum tells. A save named only after the title is an older version's, and wins over the other.
//! - gopher64 (`src/ui/storage.rs`, `src/ui.rs`): `<name in the ROM>-<SHA-256 of the ROM>.eep` and so on.

use super::saver::{Saver, Way};
use super::{SaveFile, Saves, Unplaced, named, real};
use crate::emulation::{roots, zipread};
use md5::Md5;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

const MUPEN: &str = "Mupen64Plus";
const RMG: &str = "Rosalie's Mupen GUI";
const GOPHER: &str = "gopher64";

pub const MUPEN_SAVER: Saver = Saver { id: "mupen64plus", name: MUPEN, program: "mupen64plus", place: mupen };
pub const RMG_SAVER: Saver = Saver { id: "rmg", name: RMG, program: "rmg", place: rmg };
pub const GOPHER_SAVER: Saver = Saver { id: "gopher64", name: GOPHER, program: "gopher64", place: gopher };

/// The largest cartridge is 64 MB; a changed one may be a little more.
const MAX_ROM: u64 = 128 * 1024 * 1024;

const ENDS: &[&str] = &[".eep", ".sra", ".fla", ".mpk"];

/// What saves are named after, of the ROM as the console has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rom {
    md5: String,
    sha256: String,
}

/// The three ways ROMs are stored, by their first bytes, into the console's own.
fn in_order(mut rom: Vec<u8>) -> Option<Vec<u8>> {
    match rom.get(..4)? {
        [0x80, 0x37, ..] => {}
        [0x37, 0x80, ..] => rom.as_chunks_mut::<2>().0.iter_mut().for_each(|c| c.reverse()),
        [_, _, 0x37, 0x80] => rom.as_chunks_mut::<4>().0.iter_mut().for_each(|c| c.reverse()),
        _ => return None,
    }
    Some(rom)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn read(file: &Path) -> Option<Rom> {
    let bytes = match named::ending(file).as_str() {
        "zip" => match &named::zipped(file, &["z64", "n64", "v64"].map(String::from))[..] {
            [one] => zipread::read(file, one, MAX_ROM)?,
            _ => return None,
        },
        _ => std::fs::metadata(file).ok().filter(|m| m.len() <= MAX_ROM).and_then(|_| std::fs::read(file).ok())?,
    };
    let rom = in_order(bytes)?;
    Some(Rom { md5: hex(&Md5::digest(&rom)), sha256: hex(&Sha256::digest(&rom)) })
}

type Known = HashMap<PathBuf, (u64, Option<SystemTime>, Option<Rom>)>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

/// [`read`], once for each file as long as it doesn't change.
fn rom(file: &Path) -> Option<Rom> {
    let m = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    let (size, time) = (m.len(), m.modified().ok());
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, t, rom)) = lock().get_or_insert_default().get(file)
        && (*s, *t) == (size, time)
    {
        return rom.clone();
    }
    let rom = read(file);
    lock().get_or_insert_default().insert(file.to_path_buf(), (size, time, rom.clone()));
    rom
}

fn mupen(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| ["--configdir", "--datadir", "--set"].contains(&w))?;
    by_title(way, out, "mupen64plus", "save", MUPEN)
}

fn rmg(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|_| false)?;
    let beside = named::beside(way);
    // Its portable build keeps everything beside its program, by paths from wherever it is started.
    if beside.is_some_and(|d| d.join("portable.txt").is_file() || d.join("Config/mupen64plus.cfg").is_file()) {
        return Err(named::unknown(way));
    }
    by_title(way, out, "RMG", "Save/Game", RMG)
}

/// `own`: its folder's name. `usual`: where in it saves are unless its settings say otherwise.
fn by_title(way: &Way, out: &mut Saves, own: &str, usual: &str, core: &'static str) -> Result<(), Unplaced> {
    let cfg = roots::saves::config_folder(way.emu, &way.reg.home, own).join("mupen64plus.cfg");
    // (RMG has the naming in a part of its own too, and puts it in the other when a game starts.)
    const RMGS: &str = "Rosalie's Mupen GUI Core Overlay";
    let wanted = [("Core", "SaveSRAMPath"), ("Core", "SaveFilenameFormat"), (RMGS, "SaveFilenameFormat")];
    let [folder, naming, rmgs] = named::settings(way, &cfg, wanted)?;
    // (0: after the name in the ROM alone, which other versions of a game have too.)
    if rmgs.or(naming).is_some_and(|n| n != "1") {
        return Err(named::unknown(way));
    }
    let base = roots::base(way.emu, &way.reg.home);
    let usual = named::data(way, own).join(usual);
    let set = folder.map(|v| v.trim_matches('"').to_string()).filter(|v| Path::new(v) != usual);
    let dir = real(&named::folder(way, set, &base.home)?.unwrap_or(usual));
    for f in &way.started {
        let rom = rom(f).ok_or_else(|| named::unknown(way))?;
        let sum = format!("-{}", &rom.md5[..8]);
        // A save an older version named after the whole title alone stays in use. Its newer ones say which title that
        // is, or its first 32 letters.
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        let files: Vec<String> = files.filter_map(|e| e.file_name().into_string().ok()).collect();
        let split = |f: &str| ENDS.iter().find_map(|e| f.strip_suffix(e).map(str::to_string));
        let titles: Vec<String> =
            files.iter().filter_map(|f| Some(split(f)?.strip_suffix(&sum)?.to_string())).collect();
        let older: Vec<(&String, String)> = files.iter().filter_map(|f| Some((f, split(f)?))).collect();
        let older = || older.iter().filter(|(_, name)| !is_summed(name));
        // Without one that says it, or with a longer title that starts so, it can't be told whose they are.
        let longer = |name: &str, t: &String| t.len() == 32 && name.len() > 32 && name.starts_with(t.as_str());
        if (titles.is_empty() && older().next().is_some())
            || older().any(|(_, name)| titles.iter().any(|t| longer(name, t)))
        {
            return Err(named::unknown(way));
        }
        let its = older().filter(|(_, name)| titles.contains(name));
        out.files.extend(its.map(|(f, _)| SaveFile { dir: dir.clone(), file: f.into(), core }));
        out.told.extend(named::like(&dir, &format!("*{sum}"), ENDS, core));
    }
    Ok(())
}

/// A name that ends in a sum, as another version's does.
fn is_summed(name: &str) -> bool {
    name.rsplit_once('-').is_some_and(|(_, s)| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn gopher(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|_| false)?;
    let portable = named::beside(way).filter(|d| d.join("portable.txt").exists()).map(|d| d.join("portable_data/data"));
    let dir = portable.unwrap_or_else(|| named::data(way, "gopher64")).join("saves");
    for f in &way.started {
        let rom = rom(f).ok_or_else(|| named::unknown(way))?;
        // (The sum is enough. `.img` is the memory card of a flash cartridge, never a save of the game's own.)
        out.told.extend(named::like(
            &dir,
            &format!("*-{}", rom.sha256),
            &[".eep", ".sra", ".fla", ".mpk", ".romsave"],
            GOPHER,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
