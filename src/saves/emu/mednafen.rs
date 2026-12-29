//! Where Mednafen keeps its games' saves (its `src/general.cpp`, `src/mednafen.cpp` and each console's own source,
//! read December 2026): in `sav` in `~/.mednafen`, or in the folder its settings name, as `<name>.<ending>` when that
//! is there, else as `<name>.<MD5 of the game>.<ending>`. The name is that of the file it is given, a zip's too.

use super::saver::{Saver, Way};
use super::{Saves, Told, Unplaced, named, real};
use crate::emulation::roots;
use std::collections::BTreeSet;
use std::path::Path;

const NAME: &str = "Mednafen";

pub const SAVER: Saver = Saver { id: "mednafen", name: NAME, program: "mednafen", place };

/// What a console's saves end in. (Not here: a Famicom disk's `.fds`, which is as good as its game file, and consoles
/// whose saves weren't found in its source.)
fn ends(platform: &str) -> &'static [&'static str] {
    match platform {
        "sony_playstation" => &[".0.mcr", ".1.mcr", ".2.mcr", ".3.mcr", ".4.mcr", ".5.mcr", ".6.mcr", ".7.mcr"],
        "sega_saturn" => &[".bkr", ".bcr", ".smpc", ".seep"],
        "nintendo_super_nes" => &[".srm", ".rtc", ".psr", ".sav"],
        "nintendo_gameboyadvance" => &[".sav", ".eep"],
        "nec_pcfx" => &[".sav", ".fxb"],
        "nec_turbografx_16" | "nec_turbografx_cd" | "nec_supergrafx" => {
            &[".sav", ".mg0", ".mg1", ".mg2", ".mg3", ".mg4", ".mg5", ".mg6", ".mg7"]
        }
        "snk_neogeopocket" | "snk_neogeopocket_color" => &[".flash"],
        "bandai_wonderswan" | "bandai_wonderswan_color" => &[".sav", ".flash"],
        "nintendo_nes"
        | "nintendo_gameboy"
        | "nintendo_gameboycolor"
        | "nintendo_virtualboy"
        | "sega_genesis"
        | "sega_mastersystem"
        | "sega_gamegear" => &[".sav"],
        _ => &[],
    }
}

const FOLDER: &str = "filesys.path_sav";
const NAMING: &str = "filesys.fname_sav";
const OWN_SETTINGS: &str = "filesys.path_pgconfig";

/// How it names saves unless that is changed.
const USUAL_NAMING: &str = "%f.%M%x";

/// The three settings in a settings file's text (`name value` on a line). No other line is kept.
fn read(text: &str) -> [Option<String>; 3] {
    let mut out = [None, None, None];
    for line in text.lines() {
        let (key, value) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
        if let Some(i) = [FOLDER, NAMING, OWN_SETTINGS].iter().position(|k| *k == key) {
            out[i] = Some(value.trim().to_string());
        }
    }
    out
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| ["path_sav", "fname_sav", "path_pgconfig", "ovconfig"].iter().any(|k| w.contains(k)))?;
    // (It has a variable for its folder.)
    if way.game.launch_override.as_ref().is_some_and(|o| o.options.contains("MEDNAFEN_HOME=")) {
        return Err(Unplaced::Arguments);
    }
    let ends = ends(&way.e.platform);
    let own = roots::user_dir(way.emu, &way.reg.home).map(|u| u.path).filter(|_| !ends.is_empty());
    let own = own.ok_or_else(|| named::unknown(way))?;
    let main = own.join("mednafen.cfg");
    let [folder, naming, games] = read(&way.settings_text(&main)?.unwrap_or_default());
    if naming.is_some_and(|n| n != USUAL_NAMING) {
        return Err(named::unknown(way));
    }
    // A console, or a game, can have settings of its own over these.
    let games = own.join(games.filter(|g| !g.is_empty()).unwrap_or_else(|| "pgconfig".into()));
    let more = [&own, &games].into_iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten();
    for p in more.map(|e| e.path()).filter(|p| named::ending(p) == "cfg" && *p != main) {
        let [f, n, _] = read(&way.settings_text(&p)?.unwrap_or_default());
        if (f.is_some() && f != folder) || n.is_some_and(|n| n != USUAL_NAMING) {
            return Err(named::unknown(way));
        }
    }
    let set = folder.filter(|f| !f.is_empty()).unwrap_or_else(|| "sav".into());
    let dir = real(&own.join(&set));
    if Path::new(&set).is_absolute() && !dir.is_dir() {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    for f in &way.started {
        let Some(name) = named::stem(f) else { continue };
        // A Famicom disk among the cartridges; or another game's file had this name once, and nothing says whose
        // saves are whose.
        if matches!(named::ending(f).as_str(), "fds" | "qd") || sums(&dir, name, ends) > 1 {
            return Err(named::unknown(way));
        }
        named::add(out, &dir, name, ends, NAME);
        let summed = format!("{}.{}", named::plainly(name), "[0-9a-f]".repeat(32));
        // (Nothing but the file name tells it from the save of another game with a file of that name.)
        out.told.extend(named::like(&dir, &summed, ends, NAME).into_iter().map(Told::or_a_namesakes));
    }
    Ok(())
}

/// How many MD5 sums the names of the saves of `name` in `dir` have.
fn sums(dir: &Path, name: &str, ends: &[&str]) -> usize {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let sum = |file: String| {
        let rest = file.strip_prefix(name)?.strip_prefix('.')?;
        let (sum, end) = (rest.get(..32)?, rest.get(32..)?);
        (sum.bytes().all(|b| b.is_ascii_hexdigit()) && ends.contains(&end)).then(|| sum.to_string())
    };
    files.filter_map(|e| sum(e.file_name().into_string().ok()?)).collect::<BTreeSet<_>>().len()
}

#[cfg(test)]
mod tests;
