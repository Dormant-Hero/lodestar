//! Where RetroArch keeps its games' saves, worked out as RetroArch does (its `configuration.c`,
//! `runloop.c` and `config_file.c`, the same in 1.22.2 and today's source): its settings file,
//! then the core's, the ROM folder's and the game's override files, each over the ones before.

use super::saver::{Saver, Way};
use super::{SaveFile, Saves, Unplaced, cores, is_famicom_disk, real};
use crate::emulation::detect::{Emulator, InstallKind, retroarch_cfg};
use crate::emulation::roots;
use crate::saves::walk::{self, Kind};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Arguments that change which settings RetroArch reads, or where it saves.
const MOVES_SAVES: &[&str] = &["-c", "--config", "--appendconfig", "-s", "--save"];

fn moves_saves(word: &str) -> bool {
    let short = |f: &str| word.starts_with(f) && !word.starts_with("--");
    MOVES_SAVES.contains(&word.split('=').next().unwrap_or(word)) || short("-c") || short("-s")
}

/// The core `words` start RetroArch with. None: none, or more than one.
fn only_core(words: &[String]) -> Option<&str> {
    let given = words.iter().enumerate().filter_map(|(i, w)| match w.as_str() {
        "-L" | "--libretro" => Some(words.get(i + 1).map_or("", String::as_str)),
        w => w.strip_prefix("--libretro=").or_else(|| w.strip_prefix("-L")),
    });
    let mut given = given.collect::<Vec<_>>();
    given.pop().filter(|_| given.is_empty())
}

/// Its save files are named after the file the game is started from, by the core that plays it.
pub const SAVER: Saver = Saver { id: "retroarch", name: "RetroArch", program: "retroarch", place };

/// Said before a restore, and after one of several games'.
const LOADS_STATE: &str = "RetroArch is set to load a save state when this game starts, which can bring back other \
                           progress than the restored saves. To start from them, turn that off first (in RetroArch: \
                           Settings → Saving → Load State Automatically).";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    let Way { reg, emu, profile, e, .. } = way;
    let core = profile.core.as_deref().filter(|_| profile.program.is_none()).and_then(cores::of);
    let Some(core) = core else { return Err(Unplaced::Core(profile.name.clone())) };
    let own = |words: &[String]| only_core(words).is_some_and(|c| c == "{core}" || Some(c) == profile.core.as_deref());
    if way.typed().is_none_or(|words| words.iter().any(|w| moves_saves(w)) || !own(&words))
        || way.launch_moves_saves(|w| moves_saves(w) || w.starts_with("-L") || w.starts_with("--libretro"))
    {
        return Err(Unplaced::Arguments);
    }
    // Where all games share files, a `.srm` isn't this console's: only what the core writes when
    // it is set to keep one per game.
    let shared = core.shared.contains(&e.platform.as_str());
    if core.files.is_empty() && !shared {
        return Err(Unplaced::Core(profile.name.clone()));
    }
    let mut known = !shared;
    for f in &way.started {
        let Some(name) = f.file_stem().and_then(|n| n.to_str()) else { continue };
        let filing = Filing::of(emu, &reg.home, core.library, f);
        if filing.away {
            return Err(Unplaced::Away(emu.name.clone()));
        }
        if filing.loads_state {
            out.notes.push(LOADS_STATE);
        }
        let Some(dir) = filing.dir(core.library, f) else { continue };
        // (A disk's `.ips` or `.ups` is where its core keeps what the player changed, there too.)
        let disk = is_famicom_disk(&e.platform, f);
        let patch_place = !disk && f.parent().is_some_and(|d| real(d) == dir);
        for (sub, end) in core.files {
            if (shared && *end == ".srm") || (patch_place && cores::PATCHES.contains(end)) {
                continue;
            }
            let file = Path::new(sub).join(format!("{name}{end}"));
            known |= walk::kind_of(&dir.join(&file)) == Kind::File;
            out.files.push(SaveFile { dir: dir.clone(), file, core: core.library });
        }
    }
    if known { Ok(()) } else { Err(Unplaced::Shared(profile.name.clone())) }
}

/// The only settings ever taken from its files, which also hold logins. No other line is kept,
/// and no value is logged.
const KEYS: &[&str] = &[
    "savefile_directory",
    "savefiles_in_content_dir",
    "sort_savefiles_enable",
    "sort_savefiles_by_content_enable",
    "rgui_config_directory",
    "auto_overrides_enable",
    "savestate_auto_load",
];

/// A settings file is never this large.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// `#include` lines are followed this deep.
const MAX_DEPTH: usize = 8;

type Values = HashMap<&'static str, String>;

/// `key = "value"`: the key and its value (up to the closing quote; without quotes, up to the
/// first space or `#`).
fn setting(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once('=')?;
    let (k, v) = (k.trim(), v.trim_start());
    let v = match v.strip_prefix('"') {
        Some(q) => q.split('"').next()?,
        None => v.split(|c: char| c.is_whitespace() || c == '#').next()?,
    };
    Some((k, v))
}

/// The [`KEYS`] of `file` into `out`. The first of two equal keys counts, also over one in a file
/// it includes further down.
fn read(file: &Path, home: &Path, depth: usize, out: &mut Values) {
    if depth > MAX_DEPTH || !std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return;
    }
    let Ok(bytes) = std::fs::read(file) else { return };
    for line in String::from_utf8_lossy(&bytes).lines() {
        if let Some(inc) = line.strip_prefix("#include ") {
            let Some(name) = inc.trim_start().strip_prefix('"').and_then(|q| q.split('"').next()) else { continue };
            let path = match name.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => file.parent().unwrap_or(Path::new("/")).join(name),
            };
            read(&path, home, depth + 1, out);
        } else if let Some((k, v)) = setting(line)
            && let Some(key) = KEYS.iter().find(|key| **key == k)
        {
            out.entry(key).or_insert_with(|| v.to_string());
        }
    }
}

/// Where an install looks: its folders, and what its paths may start with.
struct Install {
    /// HOME as RetroArch sees it (`~`).
    home: PathBuf,
    /// The program's folder (`:`). None: inside a Flatpak or a mounted AppImage.
    program: Option<PathBuf>,
    /// RetroArch's own folder, which its built-in defaults are in.
    own: PathBuf,
    cfg: PathBuf,
}

impl Install {
    fn of(emu: &Emulator, home: &Path) -> Install {
        let mut own = roots::retroarch_own(emu, home);
        let mut cfg = retroarch_cfg(&emu.kind, home);
        let dir = match &emu.kind {
            InstallKind::Binary { path } | InstallKind::Steam { path, .. } | InstallKind::AppImage { path } => {
                super::real(path).parent().map(Path::to_path_buf)
            }
            InstallKind::Flatpak { .. } => None,
        };
        let beside = dir.is_some() && cfg.parent().map(super::real) == dir;
        let program = dir.filter(|_| !matches!(emu.kind, InstallKind::AppImage { .. }));
        match &emu.kind {
            // Steam's keeps everything in its own folder.
            InstallKind::Steam { .. } if beside => own = cfg.parent().unwrap_or(home).to_path_buf(),
            // Any other reads only the one in its config folder, then `~/.retroarch.cfg`: one beside
            // the program is a template.
            InstallKind::Binary { .. } | InstallKind::AppImage { .. } if beside => {
                let old = roots::base(emu, home).home.join(".retroarch.cfg");
                cfg = own.join("retroarch.cfg");
                if !cfg.is_file() && old.is_file() {
                    cfg = old;
                }
            }
            _ => {}
        }
        Install { home: roots::base(emu, home).home, program, own, cfg }
    }

    /// A folder as a setting writes it.
    fn path(&self, v: &str) -> Option<PathBuf> {
        let join = |d: &Path, rest: &str| d.join(rest.trim_start_matches('/'));
        let p = match (v.strip_prefix('~'), v.strip_prefix(':')) {
            (Some(rest), _) => join(&self.home, rest),
            (_, Some(rest)) => join(self.program.as_deref()?, rest),
            _ => PathBuf::from(v),
        };
        p.is_absolute().then_some(p)
    }
}

/// How RetroArch files the saves of one game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filing {
    /// The save folder of the settings (whether or not it is used: see `beside_rom`).
    folder: PathBuf,
    /// Saves go in the ROM's folder instead.
    beside_rom: bool,
    /// … in a folder there named like the ROM's folder.
    by_rom_folder: bool,
    /// … in a folder there named like the core.
    by_core: bool,
    /// The folder the settings name isn't there (a drive that isn't connected).
    pub away: bool,
    /// It loads a save state when the game starts, over the save it just read.
    pub loads_state: bool,
}

impl Filing {
    /// As the settings have it for the game started as `started` with the core named `core`.
    pub fn of(emu: &Emulator, home: &Path, core: &str, started: &Path) -> Filing {
        let install = Install::of(emu, home);
        let mut main = Values::new();
        read(&install.cfg, &install.home, 0, &mut main);
        // RetroArch's own defaults.
        let mut f = Filing {
            folder: install.own.join("saves"),
            beside_rom: false,
            by_rom_folder: false,
            by_core: true,
            away: false,
            loads_state: false,
        };
        f.apply(&main, &install);
        if flag(&main, "auto_overrides_enable") != Some(false) {
            let dir = match main.get("rgui_config_directory").map(String::as_str) {
                None => Some(install.own.join("config")),
                Some("" | "default") => install.cfg.parent().map(Path::to_path_buf),
                Some(v) => install.path(v),
            };
            let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned());
            let names =
                [Some(core.to_string()), name(started.parent().and_then(Path::file_name)), name(started.file_stem())];
            for n in names.into_iter().flatten() {
                let mut over = Values::new();
                if let Some(d) = &dir {
                    read(&d.join(core).join(format!("{n}.cfg")), &install.home, 0, &mut over);
                }
                f.apply(&over, &install);
            }
        }
        f.away &= !f.beside_rom;
        f
    }

    fn apply(&mut self, v: &Values, install: &Install) {
        match v.get("savefile_directory").map(String::as_str) {
            Some("default") => (self.folder, self.away) = (install.own.join("saves"), false),
            // One that isn't there is ignored: the folder set before stays.
            Some(d) => match install.path(d) {
                Some(p) if p.is_dir() => (self.folder, self.away) = (p, false),
                // (Its usual folder is made when it starts; `:` is part of the program.)
                Some(p) => self.away |= p != install.own.join("saves") && !d.starts_with(':'),
                None => {}
            },
            None => {}
        }
        for (key, to) in [
            ("savefiles_in_content_dir", &mut self.beside_rom),
            ("sort_savefiles_by_content_enable", &mut self.by_rom_folder),
            ("sort_savefiles_enable", &mut self.by_core),
            ("savestate_auto_load", &mut self.loads_state),
        ] {
            *to = flag(v, key).unwrap_or(*to);
        }
    }

    /// The folder the saves of the game started as `started` are in, there or not (RetroArch makes
    /// it when the game starts). Links to it are followed, as a backup never follows one.
    pub fn dir(&self, core: &str, started: &Path) -> Option<PathBuf> {
        let rom_dir = started.parent()?;
        let mut dir = if self.beside_rom { rom_dir.to_path_buf() } else { self.folder.clone() };
        if self.by_rom_folder {
            dir.push(rom_dir.file_name()?);
        }
        if self.by_core {
            dir.push(core);
        }
        let there = dir.ancestors().find(|a| a.is_dir())?;
        Some(std::fs::canonicalize(there).ok()?.join(dir.strip_prefix(there).ok()?))
    }
}

/// `true` / `1`, `false` / `0`; anything else is as if it weren't there.
fn flag(v: &Values, key: &str) -> Option<bool> {
    match v.get(key)?.as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
