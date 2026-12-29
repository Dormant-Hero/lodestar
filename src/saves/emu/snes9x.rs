//! Where Snes9x keeps its games' saves (its `gtk/src/gtk_file.cpp`, `gtk/src/gtk_config.cpp` and `memmap.cpp`, read
//! December 2026): `<name of the ROM or zip>.srm` and `.rtc`, beside it or in the folder its settings name. That is
//! its program with a window, `snes9x-gtk`. The plain `snes9x` has settings of its own, which aren't read.

use super::saver::{Saver, Way};
use super::{Saves, Unplaced, named};
use crate::emulation::detect::InstallKind;
use crate::emulation::roots;

const NAME: &str = "Snes9x on its own";

pub const SAVER: Saver = Saver { id: "snes9x", name: NAME, program: "snes9x", place };

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| w.eq_ignore_ascii_case("-conf") || w.eq_ignore_ascii_case("-nostdconf"))?;
    if let InstallKind::Binary { path } = &way.emu.kind
        && path.file_name().is_some_and(|n| n == "snes9x")
    {
        return Err(named::unknown(way));
    }
    let conf = roots::saves::config_folder(way.emu, &way.reg.home, "snes9x").join("snes9x.conf");
    let [set] = named::settings(way, &conf, [("Files", "SRAMDirectory")])?;
    // (`##` is how it writes a `#`.)
    let set = set.map(|v| v.trim_matches('"').replace("##", "#"));
    let home = roots::base(way.emu, &way.reg.home).home;
    let dir = named::folder(way, set, &home)?;
    for f in &way.started {
        let (Some(name), Some(beside)) = (named::stem(f), f.parent()) else { continue };
        named::add(out, dir.as_deref().unwrap_or(beside), name, &[".srm", ".rtc"], NAME);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
