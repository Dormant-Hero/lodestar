//! Where Mesen 2 keeps its games' saves (its `Core/Shared/BatteryManager.cpp`, `Core/Shared/Emulator.cpp`,
//! `UI/Config/ConfigManager.cs` and `UI/Config/PreferencesConfig.cs`, read December 2026): in `Saves` in its own
//! folder, or in the folder its settings name, after the ROM's name. From a zip, that is the file in it.

use super::saver::{Saver, Way};
use super::{Saves, Unplaced, named};
use crate::emulation::roots;
use serde::Deserialize;
use std::path::Path;

const NAME: &str = "Mesen on its own";

pub const SAVER: Saver = Saver { id: "mesen", name: NAME, program: "mesen", place };

/// What a console's saves end in.
fn ends(platform: &str) -> &'static [&'static str] {
    match platform {
        "nintendo_nes" => {
            &[".sav", ".chr.sav", ".ips", ".chr.ips", ".eeprom128", ".eeprom256", ".turbofile.sav", ".battlebox.sav"]
        }
        // What the player's saves changed on the disk.
        "nintendo_famicom_disk" => &[".ips"],
        "nintendo_super_nes" => &[".srm", ".rtc"],
        "nintendo_gameboy" | "nintendo_gameboycolor" => &[".srm", ".rtc"],
        "nintendo_gameboyadvance" => &[".sav", ".rtc"],
        "sega_mastersystem" | "sega_gamegear" | "coleco_vision" => &[".sav"],
        "bandai_wonderswan" | "bandai_wonderswan_color" => &[".sav", ".eeprom", ".ieeprom"],
        _ => &[],
    }
}

/// The two of its settings that are needed; nothing else of the file is kept.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Config {
    preferences: Preferences,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Preferences {
    override_save_data_folder: bool,
    save_data_folder: String,
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    // (Every setting can be an argument: `--preferences.saveDataFolder=…`.)
    way.unmoved(|w| w.to_lowercase().contains("preferences."))?;
    let ends = ends(&way.e.platform);
    if ends.is_empty() {
        return Err(named::unknown(way));
    }
    let base = roots::base(way.emu, &way.reg.home);
    let own = named::beside(way)
        .filter(|d| d.join("settings.json").is_file())
        .unwrap_or_else(|| roots::saves::config_folder(way.emu, &way.reg.home, "Mesen2"));
    let config: Config = match way.settings_text(&own.join("settings.json"))? {
        Some(text) => serde_json::from_str(&text).map_err(|_| named::unknown(way))?,
        None => Config::default(),
    };
    let set = config.preferences.override_save_data_folder.then_some(config.preferences.save_data_folder);
    let dir = named::folder(way, set, &base.home)?.unwrap_or_else(|| own.join("Saves"));
    for f in &way.started {
        let names = match named::ending(f).as_str() {
            "zip" => {
                let games = named::zipped(f, &way.profile.extensions);
                games.iter().filter_map(|e| named::stem(Path::new(e.base_name())).map(str::to_string)).collect()
            }
            // (What is in it isn't looked up.)
            "7z" => vec![],
            _ => named::stem(f).map(str::to_string).into_iter().collect::<Vec<_>>(),
        };
        if names.is_empty() {
            return Err(named::unknown(way));
        }
        for name in names {
            named::add(out, &dir, &name, ends, NAME);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
