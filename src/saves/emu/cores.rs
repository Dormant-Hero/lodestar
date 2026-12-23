//! How RetroArch's cores name their save files, read in each core's own source: the name RetroArch
//! files them under (`library_name`) and their endings, after the name of the file the game was
//! started from. A core that isn't here, or whose files are named another way (by a disc's serial,
//! an arcade set, a memory card for all games), is said to be unknown: nothing is guessed.

/// One core's save files.
pub struct Core {
    /// Its file's name without `_libretro.so`.
    pub id: &'static str,
    /// The folder RetroArch gives its saves, and its override files.
    pub library: &'static str,
    /// What follows the game's name; before it, a folder the core makes for itself.
    pub files: &'static [(&'static str, &'static str)],
    /// Consoles it keeps all games' saves of in the same files.
    pub shared: &'static [&'static str],
}

macro_rules! core {
    ($id:literal, $library:literal, [$($end:literal),*]) => {
        Core { id: $id, library: $library, files: &[$(("", $end)),*], shared: &[] }
    };
}

const SEGA_CD: &[&str] = &["sega_cd"];

const CORES: &[Core] = &[
    core!("mgba", "mGBA", [".srm", ".rtc"]),
    core!("gambatte", "Gambatte", [".srm", ".rtc"]),
    core!("sameboy", "SameBoy", [".srm", ".rtc", ".srm.2"]),
    core!("vbam", "VBA-M", [".srm", ".rtc"]),
    core!("gpsp", "gpSP", [".srm"]),
    core!("snes9x", "Snes9x", [".srm", ".rtc"]),
    core!("bsnes", "bsnes", [".srm", ".rtc", ".psr"]),
    core!("bsnes_hd_beta", "bsnes-hd beta", [".srm", ".rtc"]),
    core!("mesen", "Mesen", [".srm", ".ips"]),
    core!("mesen-s", "Mesen-S", [".srm", ".bs"]),
    core!("nestopia", "Nestopia", [".srm", ".sav", ".ups", ".ips"]),
    // For a Famicom Disk System game its `.srm` is the whole disk, the player's changes in it.
    core!("fceumm", "FCEUmm", [".srm"]),
    // Mega CD games share `scd_U.brm` and the like, unless its settings say otherwise.
    Core {
        id: "genesis_plus_gx",
        library: "Genesis Plus GX",
        files: &[("", ".srm"), ("", ".brm"), ("", "_4Mbit_cart.brm")],
        shared: SEGA_CD,
    },
    Core {
        id: "genesis_plus_gx_wide",
        library: "Genesis Plus GX Wide",
        files: &[("", ".srm"), ("", ".brm"), ("", "_4Mbit_cart.brm")],
        shared: SEGA_CD,
    },
    core!("picodrive", "PicoDrive", [".srm"]),
    core!("mupen64plus_next", "Mupen64Plus-Next", [".srm"]),
    // With a 64DD disk, its `.srm` holds that whole disk too.
    core!("parallel_n64", "ParaLLEl N64", [".srm"]),
    core!("melonds", "melonDS", [".sav"]),
    core!("melondsds", "melonDS DS", [".srm", ".public.sav", ".private.sav", ".banner.sav"]),
    core!("desmume", "DeSmuME", [".dsv"]),
    core!("desmume2015", "DeSmuME 2015", [".dsv"]),
    // `.srm` or `.bkr` by its settings; `.bcr` is the cartridge, `.smpc` the clock.
    core!("mednafen_saturn", "Beetle Saturn", [".srm", ".bkr", ".bcr", ".4mb.bcr", ".smpc", ".stveep"]),
    Core {
        id: "kronos",
        library: "Kronos",
        files: &[
            ("kronos/saturn", ".ram"),
            ("kronos/saturn", "-ext512K.ram"),
            ("kronos/saturn", "-ext1M.ram"),
            ("kronos/saturn", "-ext2M.ram"),
            ("kronos/saturn", "-ext4M.ram"),
            ("kronos/stv", ".ram"),
            ("", ".bkr"),
            ("", ".bcr"),
        ],
        shared: &[],
    },
    core!("yabause", "Yabause", [".srm"]),
    core!("mednafen_psx", "Beetle PSX", [".srm", ".0.mcr", ".1.mcr"]),
    core!("mednafen_psx_hw", "Beetle PSX HW", [".srm", ".0.mcr", ".1.mcr"]),
    core!("swanstation", "SwanStation", [".srm"]),
    core!("pcsx_rearmed", "PCSX-ReARMed", [".srm"]),
    core!("mednafen_pce", "Beetle PCE", [".srm"]),
    core!("mednafen_pce_fast", "Beetle PCE Fast", [".srm"]),
    core!("mednafen_ngp", "Beetle NeoPop", [".flash"]),
    core!("mednafen_wswan", "Beetle WonderSwan", [".srm"]),
    core!("mednafen_vb", "Beetle VB", [".srm"]),
    core!("handy", "Handy", [".eeprom"]),
    // Its memory cards are in RetroArch's system folder.
    Core { id: "flycast", library: "Flycast", files: &[], shared: &["sega_dreamcast"] },
];

/// The core of a RetroArch profile (`core`: the path of its file).
pub fn of(core: &str) -> Option<&'static Core> {
    let file = std::path::Path::new(core).file_name()?.to_str()?;
    let stem = file.strip_suffix(".so").or_else(|| file.strip_suffix(".dll")).unwrap_or(file);
    let id = stem.strip_suffix("_libretro").unwrap_or(stem);
    CORES.iter().find(|c| c.id == id)
}

/// Whether the core RetroArch names the save folder `folder` after plays `console`'s games. None: it
/// isn't a core's.
pub fn plays(folder: &str, console: &str) -> Option<bool> {
    let known = CORES.iter().find(|c| c.library.eq_ignore_ascii_case(folder));
    let profiles = crate::emulation::defs::by_id("retroarch")?.profiles.iter();
    // (A core here that Lodestar doesn't offer is another build of one it does: `desmume2015`.)
    let of = profiles.filter(|p| match known {
        Some(c) => p.core.and_then(|n| n.strip_suffix("_libretro")).is_some_and(|n| c.id.starts_with(n)),
        None => p.name.eq_ignore_ascii_case(folder),
    });
    Some(of.max_by_key(|p| p.core.map_or(0, str::len))?.platforms.contains(&console))
}

/// Endings of save files that emulators and flash cartridges also use, for a folder the player adds.
const OTHERS: &[&str] = &[
    ".sa1", ".sa2", ".save", ".nv", ".nvram", ".hi", ".eep", ".fla", ".sra", ".mpk", ".mcr", ".mcd", ".mc", "_1.mcd",
    "_2.mcd",
];

/// Beside a ROM, a file with its name and one of these is a patch RetroArch applies to it.
pub const PATCHES: &[&str] = &[".ips", ".ups"];

/// Every ending of a save file, after the game's name. Not [`PATCHES`]: in a folder the player
/// adds, they may be just that.
pub fn endings() -> impl Iterator<Item = &'static str> {
    let of_cores = CORES.iter().flat_map(|c| c.files.iter().map(|(_, end)| *end));
    of_cores.filter(|e| !PATCHES.contains(e)).chain(OTHERS.iter().copied())
}
