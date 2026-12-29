//! Where ares keeps its games' saves (its `mia/pak/pak.cpp`, `mia/medium/` and `desktop-ui/desktop-ui.cpp`, read
//! December 2026): beside the game file, or in a folder for the console in the one its settings name, after the file's
//! name. A zip's name counts, not that of the file in it.

use super::saver::{Saver, Way};
use super::{Saves, Unplaced, named};

const NAME: &str = "ares";

pub const SAVER: Saver = Saver { id: "ares", name: NAME, program: "ares", place };

/// The folder of a console's saves, and what they end in. None: they are in files its games share, or it isn't known.
fn console(platform: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match platform {
        "nintendo_64" => ("Nintendo 64", &[".ram", ".eeprom", ".flash", ".rtc", ".pak", ".2.pak", ".3.pak", ".4.pak"]),
        "nintendo_super_nes" => ("Super Famicom", &[".ram", ".iram", ".bsx", ".rtc", ".dram"]),
        "nintendo_nes" => ("Famicom", &[".ram", ".eeprom", ".external.eeprom", ".flash"]),
        "nintendo_famicom_disk" => ("Famicom Disk System", &[".d1a", ".d1b", ".d2a", ".d2b"]),
        "nintendo_gameboy" | "nintendo_gameboycolor" => ("Game Boy", &[".ram", ".eeprom", ".flash", ".rtc"]),
        "nintendo_gameboyadvance" => ("Game Boy Advance", &[".ram", ".eeprom", ".flash", ".rtc"]),
        "sega_genesis" => ("Mega Drive", &[".ram", ".eeprom"]),
        "sega_32x" => ("Mega 32X", &[".ram", ".eeprom"]),
        "sega_mastersystem" => ("Master System", &[".ram"]),
        "sega_gamegear" => ("Game Gear", &[".ram"]),
        "sega_sg1000" => ("SG-1000", &[".ram"]),
        "nec_turbografx_16" => ("PC Engine", &[".ram"]),
        "nec_supergrafx" => ("SuperGrafx", &[".ram"]),
        "snk_neogeopocket" => ("Neo Geo Pocket", &[".sav"]),
        "snk_neogeopocket_color" => ("Neo Geo Pocket Color", &[".sav"]),
        "bandai_wonderswan" => ("WonderSwan", &[".ram", ".eeprom", ".rtc", ".flash"]),
        "bandai_wonderswan_color" => ("WonderSwan Color", &[".ram", ".eeprom", ".rtc", ".flash"]),
        _ => return None,
    })
}

/// `Paths/Saves` in its settings: lines, each further in than the one it belongs to. No other line is kept.
fn saves_setting(text: &str) -> Option<String> {
    let mut inside = false;
    text.lines().find_map(|line| {
        if !line.starts_with([' ', '\t']) {
            inside = line.trim() == "Paths";
            return None;
        }
        let value = line.trim().strip_prefix("Saves").filter(|_| inside)?;
        let value = value.trim_start().strip_prefix([':', '='])?;
        Some(value.trim().trim_matches('"').to_string())
    })
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    let moves = |w: &str| w.starts_with("--settings-file") || (w.starts_with("--setting") && w.contains("Paths/"));
    way.unmoved(moves)?;
    if way.typed().is_some_and(|words| words.iter().any(|w| w.contains("Paths/"))) {
        return Err(Unplaced::Arguments);
    }
    let (folder, ends) = console(&way.e.platform).ok_or_else(|| Unplaced::Shared(way.emu.name.clone()))?;
    let settings = [named::beside(way), Some(named::system_data(way, "ares"))];
    let settings = settings.into_iter().flatten().map(|d| d.join("settings.bml")).find(|f| f.exists());
    let settings = settings.map(|f| way.settings_text(&f)).transpose()?.flatten();
    let dir = named::folder(way, settings.and_then(|t| saves_setting(&t)), &way.reg.home)?.map(|d| d.join(folder));
    for f in &way.started {
        // (A game that is a folder has its saves in it, under other names.)
        if f.is_dir() {
            return Err(named::unknown(way));
        }
        let (Some(name), Some(beside)) = (named::stem(f), f.parent()) else { continue };
        named::add(out, dir.as_deref().unwrap_or(beside), name, ends, NAME);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
