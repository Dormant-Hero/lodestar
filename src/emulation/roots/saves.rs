//! Where emulators with a save folder for each title keep them: the folder all of these are in,
//! as the emulator's own settings say. Only the settings named here are read, nothing else of
//! those files is kept (some hold a login), and no value is ever logged.

use super::{UserDir, Where, base, config_dir, user_dir, xdg_folder, yuzu_name};
use crate::emulation::detect::{Emulator, expand_home};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// A settings file is never this large.
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// A folder an emulator's settings can move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// The settings name it, and it isn't the usual one.
    pub moved: bool,
}

impl Folder {
    fn usual(path: PathBuf) -> Folder {
        Folder { path, moved: false }
    }

    /// The folder the settings name, `usual` when they name none.
    fn set(named: Option<String>, usual: PathBuf, home: &Path) -> Folder {
        match named.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            Some(v) => {
                // (Compared and joined as paths, a slash at the end makes no difference.)
                let path: PathBuf = expand_home(&v, home).components().collect();
                Folder { moved: path != usual, path }
            }
            None => Folder::usual(usual),
        }
    }

    /// It was moved to a folder that isn't there now, on a drive that isn't connected, say. The
    /// emulator would use its usual one then, and a save left there from before would pass for
    /// the newest.
    pub fn away(&self) -> bool {
        self.moved && !(self.path.is_absolute() && self.path.is_dir())
    }
}

/// The settings folder `sub` of an emulator that keeps it in XDG_CONFIG_HOME.
pub fn config_folder(emu: &Emulator, home: &Path, sub: &str) -> PathBuf {
    let b = base(emu, home);
    xdg_folder(&b, home, sub, b.config.join(sub))
}

/// The folder `sub` in XDG_DATA_HOME, as [`config_folder`]: `usual`, unless the player's own variable says another.
pub fn data_folder(usual: PathBuf, home: &Path, sub: &str) -> PathBuf {
    let set = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute() && p.starts_with(home));
    // (Set only where Lodestar runs, maybe: the folder the emulator has been using counts then.)
    set.map(|x| x.join(sub)).filter(|x| x.is_dir() || !usual.is_dir()).unwrap_or(usual)
}

/// A settings file as text; None: not there, or no settings file.
pub fn text(file: &Path) -> Option<String> {
    let m = std::fs::metadata(file).ok()?;
    let bytes = (m.is_file() && m.len() <= MAX_FILE).then(|| std::fs::read(file).ok())??;
    Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

/// [`text`], and nothing when there is no such file. None: it is there but can't be read, so it may name another folder.
pub fn if_there(file: &Path) -> Option<String> {
    match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        _ => text(file),
    }
}

/// `key` in `[section]`, as it is written. Of two equal keys the last counts.
fn ini<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let (mut inside, mut out) = (false, None);
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name.trim().replace("%20", " ").eq_ignore_ascii_case(section);
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            out = Some(v.trim());
        }
    }
    out
}

/// A text value of a settings file Qt writes: maybe in quotes, `\\` and `\"` for those signs, and
/// `\x` with a number for letters outside English.
fn qt_text(v: &str) -> String {
    let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
    let mut out = String::new();
    let mut rest = v.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('x') => {
                let mut n = 0u32;
                while let Some(d) = rest.peek().and_then(|c| c.to_digit(16)) {
                    n = n.saturating_mul(16).saturating_add(d);
                    rest.next();
                }
                out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
            }
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// The SD card folder of Azahar, Lime3DS or Citra (`Nintendo 3DS` is in it): its own, or the one
/// set for "custom storage" when that is on.
pub fn azahar_sd(emu: &Emulator, home: &Path) -> Option<Folder> {
    let u = user_dir(emu, home)?;
    let config = match (emu.def.as_str(), u.how) {
        ("azahar" | "lime3ds" | "citra", Where::Portable) => u.path.join("config"),
        ("azahar" | "lime3ds" | "citra", _) => base(emu, home).config.join(u.path.file_name()?),
        _ => return None,
    };
    let ini_text = if_there(&config.join("qt-config.ini"))?;
    // A value marked as the default is an old one that no longer counts.
    let value = |key: &str| {
        let at = |k: &str| ini(&ini_text, "Data Storage", k);
        at(key).filter(|_| at(&format!("{key}\\default")) != Some("true"))
    };
    let custom = value("use_custom_storage") == Some("true");
    let named = value("sdmc_directory").filter(|_| custom).map(qt_text);
    Some(Folder::set(named, u.path.join("sdmc"), home))
}

/// The folder that has the `user/save` for the game `title` of Eden and the emulators like it:
/// the NAND folder, or one set for saves alone.
pub fn switch_saves(emu: &Emulator, home: &Path, title: u64) -> Option<Folder> {
    let (u, ini_text) = switch_settings(emu, home)?;
    let nand = switch_folder(&ini_text, "nand_directory", u.path.join("nand"), home);
    if emu.def == "citron" {
        // Kept the same as a folder elsewhere at each start: a restored save would be undone.
        if citron_game(&ini_text, "MirroredSaves", title).is_some() {
            return None;
        }
        let on = |key: &str| {
            let at = |k: &str| ini(&ini_text, "Data Storage", k);
            at(key).filter(|_| at(&format!("{key}\\default")) != Some("true"))
        };
        let all = || on("global_custom_save_path").filter(|_| on("global_custom_save_path_enabled") == Some("true"));
        let own = citron_game(&ini_text, "CustomSavePaths", title).or_else(all);
        return Some(match own.map(|v| v.replace('"', "")) {
            Some(own) if !own.trim().is_empty() => Folder::set(Some(own), nand.path, home),
            _ => nand,
        });
    }
    let saves = switch_folder(&ini_text, "save_directory", nand.path.clone(), home);
    Some(if saves.moved { saves } else { nand })
}

/// The NAND folder of Eden and the emulators like it, where their profiles are.
pub fn switch_nand(emu: &Emulator, home: &Path) -> Option<Folder> {
    let (u, ini_text) = switch_settings(emu, home)?;
    Some(switch_folder(&ini_text, "nand_directory", u.path.join("nand"), home))
}

fn switch_settings(emu: &Emulator, home: &Path) -> Option<(UserDir, String)> {
    let name = yuzu_name(&emu.def)?;
    let u = user_dir(emu, home)?;
    let config = if u.how == Where::Portable { u.path.join("config") } else { base(emu, home).config.join(name) };
    Some((u, if_there(&config.join("qt-config.ini"))?))
}

fn switch_folder(ini_text: &str, key: &str, usual: PathBuf, home: &Path) -> Folder {
    let at = |k: &str| ini(ini_text, "Data Storage", k);
    let named = at(key).map(|v| v.replace('"', ""));
    let set = Folder::set(named, usual.clone(), home);
    // One marked as the default is used too, but only if it is there: it may be from another
    // install, and the usual folder counts then.
    let default = at(&format!("{key}\\default")) == Some("true");
    if default && set.away() { Folder::usual(usual) } else { set }
}

/// The folder a list in Citron's settings (`1\title_id=…`, `1\path=…`) names for a game.
fn citron_game<'a>(text: &'a str, list: &str, title: u64) -> Option<&'a str> {
    let size: u32 = ini(text, list, "size")?.parse().ok()?;
    (1..=size.min(4096)).find_map(|n| {
        let id: u64 = ini(text, list, &format!("{n}\\title_id"))?.parse().ok()?;
        ini(text, list, &format!("{n}\\path")).filter(|p| id == title && !p.trim_matches('"').is_empty())
    })
}

/// Cemu's `mlc01`: the console's own storage, with `usr/save` in it.
pub fn cemu_mlc(emu: &Emulator, home: &Path) -> Option<Folder> {
    let u = user_dir(emu, home).filter(|_| emu.def == "cemu")?;
    let b = base(emu, home);
    let config = match u.how {
        Where::Portable => u.path.clone(),
        _ => xdg_folder(&b, home, "Cemu", b.config.join("Cemu")),
    };
    let xml = if_there(&config.join("settings.xml"))?;
    let doc = if xml.is_empty() { None } else { Some(roxmltree::Document::parse(&xml).ok()?) };
    let named = doc.as_ref().and_then(|d| {
        let top = d.root_element();
        top.children().find(|e| e.has_tag_name("mlc_path"))?.text().map(str::to_string)
    });
    Some(Folder::set(named, u.path.join("mlc01"), home))
}

/// Dolphin's Wii storage, with `title` in it.
pub fn dolphin_wii(emu: &Emulator, home: &Path) -> Option<Folder> {
    let u = user_dir(emu, home).filter(|_| matches!(emu.def.as_str(), "dolphin" | "primehack"))?;
    let ini_text = if_there(&config_dir(emu, home)?.path.join("Dolphin.ini"))?;
    let named = ini(&ini_text, "General", "NANDRootPath").map(|v| v.trim_matches('"').to_string());
    Some(Folder::set(named, u.path.join("Wii"), home))
}

/// RPCS3's `dev_hdd0`: the console's own drive, with `home` in it.
pub fn rpcs3_hdd0(emu: &Emulator, home: &Path) -> Option<Folder> {
    let root = user_dir(emu, home).filter(|_| emu.def == "rpcs3")?.path;
    let text = if_there(&root.join("vfs.yml"))?;
    // None: written in a way that isn't read here.
    let value = |key: &str| -> Option<Option<String>> {
        let mut all = text.lines().filter_map(|l| {
            let (k, v) = l.split_once(": ").or_else(|| l.trim_end().strip_suffix(':').map(|k| (k, "")))?;
            (k.trim().trim_matches(['"', '\'']) == key).then(|| v.trim())
        });
        let Some(v) = all.next() else { return Some(None) };
        let plain = |v: &str| !v.contains(" #") && !v.starts_with(['&', '*', '|', '>', '!', '{', '[', '#', '%', '@']);
        let v = match v.chars().next() {
            Some('"') => v.strip_prefix('"')?.strip_suffix('"').filter(|v| !v.contains('\\'))?,
            Some('\'') => v.strip_prefix('\'')?.strip_suffix('\'')?,
            _ => Some(v).filter(|v| plain(v))?,
        };
        Some(Some(v.to_string()).filter(|v| !v.is_empty()))
    };
    let own = value("$(EmulatorDir)")?.map_or_else(|| root.clone(), PathBuf::from);
    // (Without one, it is in the emulator's own folder, which the file may move too.)
    let named = value("/dev_hdd0/")?.unwrap_or_else(|| "$(EmulatorDir)dev_hdd0/".into());
    let named = named.replace("$(EmulatorDir)", &format!("{}/", own.display()));
    Some(Folder::set(Some(named), root.join("dev_hdd0"), home))
}

/// shadPS4's folder of saves before version 0.16, with a folder for each user in it.
pub fn shadps4_before(emu: &Emulator, home: &Path) -> Option<Folder> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Config {
        #[serde(rename = "GUI")]
        gui: Gui,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Gui {
        #[serde(rename = "saveDataPath")]
        save_data_path: Option<String>,
    }
    let u = user_dir(emu, home).filter(|_| emu.def == "shadps4")?;
    let config: Config = toml::from_str(&if_there(&u.path.join("config.toml"))?).ok()?;
    Some(Folder::set(config.gui.save_data_path, u.path.join("savedata"), home))
}

/// shadPS4's folder of users, each with its `savedata`: from the version that has users (0.16)
/// on. Before that: [`shadps4_before`].
pub fn shadps4_home(emu: &Emulator, home: &Path) -> Option<Folder> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Config {
        #[serde(rename = "General")]
        general: General,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct General {
        home_dir: Option<String>,
    }
    let u = user_dir(emu, home).filter(|_| emu.def == "shadps4")?;
    let json = if_there(&u.path.join("config.json"))?;
    let config: Config = if json.is_empty() { Config::default() } else { serde_json::from_str(&json).ok()? };
    Some(Folder::set(config.general.home_dir, u.path.join("home"), home))
}

#[cfg(test)]
mod tests;
