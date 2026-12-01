//! shadPS4's Qt launcher and the shadPS4 versions it keeps.
//!
//! Since 0.20 shadPS4 is two programs: the emulator (`shadps4`, also called the core) and a Qt
//! launcher (`shadPS4QtLauncher`) for settings and picking games. The launcher downloads
//! versions of the emulator and starts the one selected in it. Lodestar does the same: Play runs
//! a version directly, with the emulator's usual arguments, and "shadPS4 settings…" opens the
//! launcher.
//!
//! What the launcher keeps, in `<data>` = `shadPS4QtLauncher` in the data folder it sees
//! (`~/.local/share`, the Flatpak's `~/.var/app/net.shadps4.shadPS4/data`, an AppImage's
//! `<file>.home/.local/share`):
//! * `versions.json`: `[{"name", "path", "codename", "date", "type"}]`, `path` = the version's
//!   program. The Flatpak lists its built-in version as `/app/bin/shadps4`, a path inside the
//!   Flatpak.
//! * `qt_ui.ini`: `[version_manager] versionSelected=<path>`, the launcher's own choice.
//! * `versions/`: the downloaded versions.
//!
//! Both files are read during emulator detection only; detection's cache watches them
//! ([`watched`]).

use super::detect::{Emulator, InstallKind};
use std::path::{Path, PathBuf};

mod identify;
pub use identify::is_launcher;

/// The launcher's folder name inside the data folder.
const LAUNCHER_DIR: &str = "shadPS4QtLauncher";

/// Arguments for the launcher itself when it has no usable version: `-d` starts its default
/// version, `-g` the game (it takes fullscreen from its own settings and rejects `-f`).
pub const LAUNCHER_ARGS: &str = "{args} -d -g {rom}";

/// What to tell the user when the launcher has no version Lodestar can start.
pub const NO_VERSION_HINT: &str = "Download a shadPS4 version in its launcher";

/// One version the launcher lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    /// Its program, as the launcher saved it (relative paths made absolute).
    pub path: PathBuf,
    /// The program was there when emulators were last looked for (the Flatpak's built-in
    /// version always is).
    pub present: bool,
}

impl Version {
    /// A program only the Flatpak has (`/app/bin/shadps4`, its built-in version).
    pub fn in_flatpak(&self) -> bool {
        self.path.starts_with("/app")
    }
}

/// A shadPS4 install that is the Qt launcher, with the versions it keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launcher {
    /// Where it keeps `versions.json` and `qt_ui.ini`.
    pub data_dir: PathBuf,
    pub versions: Vec<Version>,
    /// The version selected in the launcher (`versionSelected`), as saved.
    pub selected: Option<PathBuf>,
    /// What an AppImage's runtime sets for the launcher, and so for the versions it starts:
    /// `HOME=<file>.home` and `XDG_CONFIG_HOME=<file>.config` when those folders exist.
    pub env: Vec<(String, String)>,
}

/// The version to start and the picks that were passed over because their program is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice<'a> {
    pub version: Option<&'a Version>,
    /// Names of picked versions that were skipped.
    pub skipped: Vec<String>,
}

impl Launcher {
    /// The versions whose program is there.
    pub fn usable(&self) -> impl Iterator<Item = &Version> {
        self.versions.iter().filter(|v| v.present)
    }

    /// The version a saved pick names (by its program).
    pub fn find(&self, pick: &str) -> Option<&Version> {
        let p = self.resolve(pick.trim());
        self.versions.iter().find(|v| v.path == p)
    }

    /// The launcher's own choice when it can start, else its first version that can.
    pub fn launchers_choice(&self) -> Option<&Version> {
        let selected = self.selected.as_ref().and_then(|s| self.usable().find(|v| v.path == *s));
        selected.or_else(|| self.usable().next())
    }

    /// The version to start: the first of `picks` (most specific first; "" = no pick at that
    /// level) whose program is there, else the launcher's choice.
    pub fn choose(&self, picks: &[&str]) -> Choice<'_> {
        let mut skipped = vec![];
        for pick in picks.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
            match self.find(pick) {
                Some(v) if v.present => return Choice { version: Some(v), skipped },
                _ => skipped.push(self.name_of(pick)),
            }
        }
        Choice { version: self.launchers_choice(), skipped }
    }

    /// A pick's name for the user: the version's own, else its folder's or file's.
    pub fn name_of(&self, pick: &str) -> String {
        if let Some(v) = self.find(pick) {
            return v.name.clone();
        }
        let p = Path::new(pick.trim());
        let dir = p.parent().and_then(Path::file_name).filter(|d| *d != "versions");
        dir.or(p.file_name()).map_or_else(|| pick.trim().to_string(), |n| n.to_string_lossy().into_owned())
    }

    fn resolve(&self, p: &str) -> PathBuf {
        let p = Path::new(p);
        if p.is_absolute() { p.to_path_buf() } else { self.data_dir.join("versions").join(p) }
    }
}

/// The version `emu` starts a game with: the game's pick (Edit → Installation), the emulator's
/// (Start options), else the launcher's choice. None: `emu` isn't shadPS4's launcher.
pub fn choice<'a>(
    emu: &'a Emulator,
    cfg: &crate::config::EmulationConfig,
    game: Option<&crate::model::Game>,
) -> Option<Choice<'a>> {
    let l = emu.launcher.as_ref()?;
    let game_pick = game.and_then(|g| g.edits.emulator_version.as_deref()).unwrap_or("");
    Some(l.choose(&[game_pick, emulator_pick(cfg, &emu.id)]))
}

/// The version picked for every game of an emulator (its Start options; "" = none).
pub fn emulator_pick<'a>(cfg: &'a crate::config::EmulationConfig, emu: &str) -> &'a str {
    cfg.emulator_settings.get(emu).map_or("", |s| s.version.as_str())
}

/// Where an install of shadPS4's launcher keeps its versions. Only an AppImage's runtime gives
/// the program a `<file>.home`: a plain program uses the usual folder even with one beside it.
pub fn data_dir(emu: &Emulator, home: &Path) -> PathBuf {
    let data = match emu.kind {
        InstallKind::Binary { .. } => home.join(".local/share"),
        _ => super::roots::base(emu, home).data,
    };
    data.join(LAUNCHER_DIR)
}

/// The launcher behind a shadPS4 install, read from its data folder (None: not a shadPS4
/// launcher). A Flatpak counts once its launcher has listed a version: older Flatpaks had none.
pub fn launcher_for(emu: &Emulator, home: &Path) -> Option<Launcher> {
    if emu.def != "shadps4" {
        return None;
    }
    let flatpak = match &emu.kind {
        InstallKind::Flatpak { .. } => true,
        InstallKind::AppImage { path } if is_launcher(path, true) => false,
        InstallKind::Binary { path } if is_launcher(path, false) => false,
        _ => return None,
    };
    let mut l = read(&data_dir(emu, home), flatpak);
    if matches!(emu.kind, InstallKind::AppImage { .. }) {
        l.env = runtime_env(&super::roots::base(emu, home), home);
    }
    (!flatpak || !l.versions.is_empty()).then_some(l)
}

/// The folders an AppImage's runtime gives the program in it (its portable mode), as
/// environment variables: none when the AppImage uses the usual ones.
fn runtime_env(b: &super::roots::Base, home: &Path) -> Vec<(String, String)> {
    let mut env = vec![];
    if b.home != home {
        env.push(("HOME".to_string(), b.home.to_string_lossy().into_owned()));
    }
    if b.config != b.home.join(".config") {
        env.push(("XDG_CONFIG_HOME".to_string(), b.config.to_string_lossy().into_owned()));
    }
    env
}

/// The launcher's files detection's cache watches for the shadPS4 installs in `found`.
pub fn watched(found: &[Emulator], home: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in found.iter().filter(|e| e.def == "shadps4" && !matches!(e.kind, InstallKind::Steam { .. })) {
        let d = data_dir(e, home);
        out.extend([d.join("versions.json"), d.join("qt_ui.ini"), d.join("versions")]);
    }
    out
}

/// The versions in `data_dir` (none when it has no `versions.json`). `flatpak`: the launcher
/// runs in a Flatpak, so its `/app` versions are there.
pub fn read(data_dir: &Path, flatpak: bool) -> Launcher {
    let mut l = Launcher { data_dir: data_dir.to_path_buf(), ..Default::default() };
    let list: Vec<serde_json::Value> = std::fs::read_to_string(data_dir.join("versions.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    for entry in &list {
        let text = |k: &str| entry.get(k).and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
        if text("path").is_empty() {
            continue;
        }
        let path = l.resolve(text("path"));
        let name = [text("name"), text("codename")].into_iter().find(|s| !s.is_empty()).map(str::to_string);
        let mut v = Version { name: String::new(), path, present: false };
        v.present = if v.in_flatpak() { flatpak } else { v.path.is_file() };
        v.name = name.unwrap_or_else(|| l.name_of(&v.path.to_string_lossy()));
        if !l.versions.iter().any(|x| x.path == v.path) {
            l.versions.push(v);
        }
    }
    l.selected = std::fs::read_to_string(data_dir.join("qt_ui.ini"))
        .ok()
        .and_then(|ini| ini_value(&ini, "version_manager", "versionSelected"))
        .filter(|s| !s.is_empty())
        .map(|s| l.resolve(&s));
    l
}

/// A value of a Qt settings file (`[section]`, `key=value`; Qt quotes a value with commas or
/// edge spaces and escapes `"` and `\` inside quotes).
fn ini_value(ini: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in ini.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name.trim() == section;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let v = v.trim();
            return Some(match v.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                Some(q) => q.replace("\\\"", "\"").replace("\\\\", "\\"),
                None => v.to_string(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests;
