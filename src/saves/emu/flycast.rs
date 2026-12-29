//! Where Flycast keeps its games' saves (its `core/oslib/oslib.cpp`, `core/emulator.cpp`, `core/cfg/option.h`,
//! `core/hw/flashrom/nvmem.cpp` and `core/hw/naomi/`, read December 2026):
//! - A Dreamcast game has the first memory card to itself, `<its number>_vmu_save_A1.bin`, unless that is switched off.
//!   The other cards are every game's. Before version 2.7 (August 2026) it was off unless switched on.
//! - What an arcade machine remembers: `<the game's file, with its ending>.nvmem` and so on.

use super::saver::{Saver, Way};
use super::{SaveFile, Saves, Unplaced, named, real};
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;
use std::path::PathBuf;

const NAME: &str = "Flycast on its own";

pub const SAVER: Saver = Saver { id: "flycast", name: NAME, program: "flycast", place };

/// What an arcade game's files end in: its memory, and the cards and teams players have for it. (Not `-hopper.bin`, the
/// coins in it.)
const ARCADE: &[&str] = &[
    ".nvmem",
    "-main.nvmem",
    ".nvmem2",
    ".eeprom",
    "-main.eeprom",
    ".card",
    "-p1.card",
    "-p2.card",
    "-p3.card",
    "-p4.card",
    "-team.json",
    "-jp.eeprom",
    "-us.eeprom",
    "-exp.eeprom",
    "-jp.rfid0",
    "-us.rfid0",
    "-exp.rfid0",
    "-jp.rfid1",
    "-us.rfid1",
    "-exp.rfid1",
];

/// The first card when a game has none of its own.
const EVERYONES: &str = "vmu_save_A1.bin";

fn is_on(v: &str) -> bool {
    ["yes", "true", "on", "1"].iter().any(|on| v.eq_ignore_ascii_case(on))
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    // (`-config config:Dreamcast.VMUPath=…`: any setting can be an argument.)
    way.unmoved(|w| ["VMUPath", "SavePath", "PerGameVmu"].iter().any(|k| w.contains(k)))?;
    let home = &way.reg.home;
    let cfg = roots::saves::config_folder(way.emu, home, "flycast").join("emu.cfg");
    let wanted = [("config", "PerGameVmu"), ("config", "Dreamcast.VMUPath"), ("config", "Dreamcast.SavePath")];
    let [own_card, cards, arcade] = named::settings(way, &cfg, wanted)?;
    let usual = real(&named::data(way, "flycast"));
    let dir = |set: Option<String>| -> Result<PathBuf, Unplaced> {
        Ok(real(&named::folder(way, set, &roots::base(way.emu, home).home)?.unwrap_or_else(|| usual.clone())))
    };
    if way.e.platform != "sega_dreamcast" {
        let dir = dir(arcade)?;
        for f in &way.started {
            let name = f.file_name().and_then(|n| n.to_str()).ok_or_else(|| named::unknown(way))?;
            named::add(out, &dir, name, ARCADE, NAME);
        }
        return Ok(());
    }
    let dir = dir(cards)?;
    for f in &way.started {
        let number = title_id::dreamcast(f).ok_or_else(|| Unplaced::Number(way.emu.name.clone()))?;
        // (A game's own settings are in a part named by its number.)
        let [its] = named::settings(way, &cfg, [(&number, "config.PerGameVmu")])?;
        let own = its.or_else(|| own_card.clone()).map(|v| is_on(&v));
        let card = number.replace([' ', '/', '\\', ':', '*', '?', '|', '<', '>', '"'], "_") + "_vmu_save_A1.bin";
        let file = f.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        // Where it looks for one, the last under an older version's name. A new one goes in the first place.
        let places = [(&dir, card.clone()), (&usual, card), (&usual, format!("{file}_vmu_save_A1.bin"))];
        let there = places.iter().find(|(d, f)| d.join(f).is_file());
        // (Nothing set: it depends on its version, and the card that is there tells.)
        let shared = own.is_none() && there.is_none() && [&dir, &usual].iter().any(|d| d.join(EVERYONES).is_file());
        if own == Some(false) || shared {
            return Err(Unplaced::Shared(way.emu.name.clone()));
        }
        let (dir, card) = there.unwrap_or(&places[0]);
        out.files.push(SaveFile { dir: dir.to_path_buf(), file: card.into(), core: NAME });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
