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

/// Emulators that open a cue sheet's files by full paths: DuckStation (`cd_image_cue.cpp`).
/// Standalone Mednafen refuses full paths unless told otherwise (`filesys.untrusted_fip_check`).
const FULL_PATH_SHEET_EMULATORS: &[&str] = &["duckstation"];

/// RetroArch cores that do: SwanStation (as DuckStation), PCSX ReARMed (`cdriso.c` opens the name
/// as it is first) and the Beetle cores (`MDFN_EvalFIP`). Genesis Plus GX puts the sheet's folder
/// before every name.
const FULL_PATH_SHEET_CORES: &[&str] = &[
    "mednafen_psx_hw",
    "mednafen_psx",
    "swanstation",
    "pcsx_rearmed",
    "mednafen_saturn",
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
    profile.accepts_ext("m3u") && takes_full_paths(reg, emu, profile, PLAYLIST_EMULATORS, PLAYLIST_CORES)
}

/// Whether the emulator opens a cue sheet's files by full paths, so a sheet that lists them by
/// other names than theirs can start from a corrected copy ([`corrected_sheet`]).
pub fn corrects_sheets(reg: &Registry, emu: &Emulator, profile: &Profile) -> bool {
    takes_full_paths(reg, emu, profile, FULL_PATH_SHEET_EMULATORS, FULL_PATH_SHEET_CORES)
}

/// The emulator is one of `emulators`, or the profile's core one of `cores` in a RetroArch that
/// keeps its saves in its own folders (a file started from Lodestar's cache finds them there).
fn takes_full_paths(reg: &Registry, emu: &Emulator, profile: &Profile, emulators: &[&str], cores: &[&str]) -> bool {
    match profile.core.as_deref() {
        Some(core) => {
            let name = Path::new(core).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            cores.contains(&name.trim_end_matches("_libretro")) && retroarch_keeps_saves(emu, &reg.home)
        }
        None => emulators.contains(&emu.def.as_str()),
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

#[cfg(test)]
thread_local! {
    // Each test runs on a thread of its own: its playlists go when the test ends.
    static TEST_ROOT: tempfile::TempDir = tempfile::tempdir().expect("a temp folder");
}

/// Where Lodestar keeps the playlists it writes.
pub fn playlist_root() -> PathBuf {
    #[cfg(test)]
    return TEST_ROOT.with(|d| d.path().to_path_buf());
    #[cfg(not(test))]
    crate::config::Paths::detect().cache_dir.join("disc-sets")
}

/// Lodestar's folder for the files it writes for game `e`.
fn game_dir(e: &EmuRef) -> PathBuf {
    playlist_root().join(format!("{:08x}", crc32fast::hash(e.rom.as_os_str().as_encoded_bytes())))
}

/// Writes `text` to `path` with `write` when it isn't there yet. The disk is looked at once per
/// file and run, as commands are built on the UI thread too.
fn write_once(
    path: &Path,
    text: String,
    write: impl FnOnce(&Path, &str) -> std::io::Result<()>,
) -> std::io::Result<()> {
    static WRITTEN: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let written = written.get_or_insert_with(HashMap::new);
    if written.get(path) == Some(&text) {
        return Ok(());
    }
    if std::fs::read_to_string(path).ok().as_deref() != Some(text.as_str()) {
        write(path, &text)?;
    }
    written.insert(path.to_path_buf(), text);
    Ok(())
}

/// Where [`write_playlist`] writes the playlist of these discs.
pub fn playlist_path(e: &EmuRef, files: &[PathBuf]) -> PathBuf {
    let stem = files.first().and_then(|f| f.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    game_dir(e).join(format!("{stem}.m3u"))
}

/// Where [`corrected_sheet`] writes its copy of `sheet`.
pub fn corrected_path(e: &EmuRef, sheet: &Path) -> PathBuf {
    let folder = format!("{:08x}", crc32fast::hash(sheet.as_os_str().as_encoded_bytes()));
    game_dir(e).join("sheets").join(folder).join(sheet.file_name().unwrap_or_default())
}

/// The playlist of `e`'s discs (`files`, lowest disc first), written when it is new or the
/// discs changed. It is named like the first disc's file, so emulators that name saves after
/// the file they start keep using the first disc's saves.
pub fn write_playlist(e: &EmuRef, files: &[PathBuf]) -> std::io::Result<PathBuf> {
    let dir = game_dir(e);
    let path = playlist_path(e, files);
    let text: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    write_once(&path, text, |path, text| {
        std::fs::create_dir_all(&dir)?;
        for old in std::fs::read_dir(&dir)?.flatten().map(|d| d.path()).filter(|p| p != path) {
            let _ = std::fs::remove_file(old);
        }
        std::fs::write(path, text)
    })?;
    Ok(path)
}

/// A copy of cue sheet `sheet` that lists its files by their full paths, in Lodestar's cache:
/// for a sheet that lists them by other names than theirs ([`registry::renamed_tracks`]). It
/// has the sheet's name, so saves named after the file started stay the same, in a folder of
/// its own (the discs of a set are often named alike: `CD1/Game.cue`, `CD2/Game.cue`).
pub fn corrected_sheet(e: &EmuRef, sheet: &Path) -> std::io::Result<PathBuf> {
    let text = crate::scan::util::read_text(sheet)?;
    let mut files = registry::sheet_listing(sheet).into_iter().map(|(_, found)| found);
    let mut out = String::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let t = line.trim();
        match crate::scan::emulation::walk::cue_file_line(t).and_then(|_| files.next()) {
            Some(Some(file)) => {
                let kind = t.rsplit_once(char::is_whitespace).map(|(_, k)| k).filter(|k| !k.contains('"'));
                out.push_str(&format!("FILE \"{}\" {}\n", file.display(), kind.unwrap_or("BINARY")));
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    let path = corrected_path(e, sheet);
    write_once(&path, out, |path, text| {
        std::fs::create_dir_all(path.parent().unwrap_or(path))?;
        std::fs::write(path, text)
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_tests_playlists_go_when_it_ends() {
        let root = std::thread::spawn(|| {
            let root = super::playlist_root();
            std::fs::create_dir_all(root.join("game")).unwrap();
            std::fs::write(root.join("game/Game.m3u"), "x").unwrap();
            root
        })
        .join()
        .unwrap();
        assert!(!root.exists(), "{root:?}");
        assert_ne!(super::playlist_root(), root);
    }
}
