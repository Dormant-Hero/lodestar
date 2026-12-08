//! Games of several discs: how Play reaches every disc. An emulator whose playlist (.m3u) reader
//! takes full paths starts the game through a playlist Lodestar writes in its own cache folder
//! (never next to the ROMs), so the game changes discs by itself; with any other emulator Play
//! starts one disc and asks which ("Choose disc"). A game kept with its own .m3u starts that.

use super::detect::{Emulator, Profile};
use super::registry::{self, Registry};
use crate::model::EmuRef;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// How Play reaches the discs of a game.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// One disc, or the game's own playlist.
    One,
    /// Each disc's file, lowest first, for a playlist Lodestar writes.
    Playlist(Vec<PathBuf>),
    /// Each disc's number and file: Play asks which disc to start.
    Ask(Vec<(u32, PathBuf)>),
}

/// Emulators whose m3u reader takes full paths (their sources: DuckStation's
/// `cd_image_m3u.cpp`, Dolphin's and PrimeHack's `Boot.cpp`).
const PLAYLIST_EMULATORS: &[&str] = &["duckstation", "dolphin", "primehack"];

/// RetroArch cores whose m3u reader takes full paths. Genesis Plus GX, PicoDrive and Yabause put
/// the playlist's folder before every line, so they get "Choose disc".
const PLAYLIST_CORES: &[&str] = &[
    "dolphin",
    "mednafen_psx_hw",
    "mednafen_psx",
    "pcsx_rearmed",
    "swanstation",
    "pcsx2",
    "mednafen_saturn",
    "kronos",
    "flycast",
    "mednafen_pce_fast",
    "mednafen_pce",
];

pub fn plan(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Plan {
    // A disc whose file is gone is left out: Dolphin refuses a playlist with a missing file.
    let discs: Vec<(u32, PathBuf)> =
        registry::disc_files(profile, e).into_iter().filter(|(_, p)| registry::on_disk(p)).collect();
    if discs.len() < 2 || registry::own_playlist(profile, e).is_some() {
        return Plan::One;
    }
    if reads_playlists(reg, emu, profile) {
        Plan::Playlist(discs.into_iter().map(|(_, p)| p).collect())
    } else {
        Plan::Ask(discs)
    }
}

fn reads_playlists(reg: &Registry, emu: &Emulator, profile: &Profile) -> bool {
    if !profile.accepts_ext("m3u") {
        return false;
    }
    match profile.core.as_deref() {
        Some(core) => {
            let name = Path::new(core).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            PLAYLIST_CORES.contains(&name.trim_end_matches("_libretro")) && retroarch_keeps_saves(emu, &reg.home)
        }
        None => PLAYLIST_EMULATORS.contains(&emu.def.as_str()),
    }
}

/// Does RetroArch keep saves, save states and BIOS files in its own folders? Otherwise it looks
/// for them next to the file it starts (or in a folder named after that file's folder), and a
/// game started from Lodestar's playlist would not find the saves made from its disc.
fn retroarch_keeps_saves(emu: &Emulator, home: &Path) -> bool {
    static SEEN: Mutex<Option<HashMap<PathBuf, (SystemTime, bool)>>> = Mutex::new(None);
    let cfg = super::detect::retroarch_cfg(&emu.kind, home);
    let Some(mtime) = std::fs::metadata(&cfg).and_then(|m| m.modified()).ok() else { return false };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some((t, v)) = seen.get(&cfg)
        && *t == mtime
    {
        return *v;
    }
    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
    let value = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    let own_folder = |key: &str| value(key).is_some_and(|v| !v.is_empty() && v != "default");
    let on = |key: &str| value(key).as_deref() == Some("true");
    let keeps = own_folder("savefile_directory")
        && own_folder("savestate_directory")
        && ![
            "savefiles_in_content_dir",
            "savestates_in_content_dir",
            "systemfiles_in_content_dir",
            "sort_savefiles_by_content_enable",
            "sort_savestates_by_content_enable",
        ]
        .iter()
        .any(|k| on(k));
    seen.insert(cfg, (mtime, keeps));
    keeps
}

/// Where Lodestar keeps the playlists it writes.
pub fn playlist_root() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join("lodestar-test-disc-sets");
    #[cfg(not(test))]
    crate::config::Paths::detect().cache_dir.join("disc-sets")
}

/// The playlist of `e`'s discs (`files`, lowest disc first), written when it is new or the
/// discs changed. It is named like the first disc's file, so emulators that name saves after
/// the file they start keep using the first disc's saves. The disk is looked at once per
/// playlist and run, as commands are built on the UI thread too.
pub fn write_playlist(e: &EmuRef, files: &[PathBuf]) -> std::io::Result<PathBuf> {
    static WRITTEN: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    let dir = playlist_root().join(format!("{:08x}", crc32fast::hash(e.rom.as_os_str().as_encoded_bytes())));
    let stem = files.first().and_then(|f| f.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let path = dir.join(format!("{stem}.m3u"));
    let text: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let written = written.get_or_insert_with(HashMap::new);
    if written.get(&path) == Some(&text) {
        return Ok(path);
    }
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir)?;
        for old in std::fs::read_dir(&dir)?.flatten().map(|d| d.path()).filter(|p| *p != path) {
            let _ = std::fs::remove_file(old);
        }
        std::fs::write(&path, &text)?;
    }
    written.insert(path.clone(), text);
    Ok(path)
}
