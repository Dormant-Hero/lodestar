//! Where Azahar, and Lime3DS and Citra before it, keep their games' saves
//! (`src/core/file_sys/archive_source_sd_savedata.cpp` of all three, read December 2026): in the SD card's
//! `Nintendo 3DS/<zeros>/<zeros>/title/<title id>/data`, with a file beside the save itself that says how it is laid
//! out. The installed game is next to `data`, and never a save.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real};
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;

pub const AZAHAR: Saver =
    Saver { id: "azahar", name: "Azahar", program: "azahar", place: |w, o| place(w, o, "Azahar", "azahar-emu") };
pub const LIME3DS: Saver =
    Saver { id: "lime3ds", name: "Lime3DS", program: "lime", place: |w, o| place(w, o, "Lime3DS", "lime3ds-emu") };
pub const CITRA: Saver =
    Saver { id: "citra", name: "Citra", program: "citra", place: |w, o| place(w, o, "Citra", "citra-emu") };

/// Said before a restore.
const EXTRA_DATA: &str =
    "Some 3DS games also keep extra data outside their save. That isn't in the backup and stays as it is.";

/// `own`: the name of its folder.
fn place(way: &Way, out: &mut Saves, core: &'static str, own: &str) -> Result<(), Unplaced> {
    static TITLES: named::Once<Option<u64>> = named::Once::new();
    way.unmoved(|_| false)?;
    named::in_the_usual_folders(way, own, own)?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let id = TITLES.get(&way.e.rom, title_id::three_ds).flatten().ok_or_else(no_number)?;
    let sd = named::there(way, roots::saves::azahar_sd(way.emu, &way.reg.home))?;
    let zeros = "0".repeat(32);
    let dir = sd.join("Nintendo 3DS").join(&zeros).join(&zeros).join("title").join(format!("{:08x}", id >> 32));
    let low = format!("{:08x}", id & 0xFFFF_FFFF);
    out.sets.push(SaveSet::new(real(&dir), "{id}/data", &low, core).ok_or_else(no_number)?);
    out.notes.push(EXTRA_DATA);
    Ok(())
}

#[cfg(test)]
mod tests;
