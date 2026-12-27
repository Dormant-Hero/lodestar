//! Linux games run by a launcher that is a Flatpak: what they save in their data, config and home folder
//! goes to the launcher's own folder (`~/.var/app/<its id>`), not to the player's.
//!
//! Which launcher runs the game decides, not which ones are installed. The home folder is looked in as well:
//! saves from before the launcher was a Flatpak are there, and those of a game that doesn't follow the
//! folders it is told. Games in a Wine prefix save in it, whatever runs the launcher.

use super::super::walk::has_glob;
use super::{Env, GameInfo};
use crate::model::Source;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// The folder of Linux' that a save folder is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum In {
    Data,
    Config,
    Home,
}

impl In {
    /// Where it is in a home folder, unless a program is told otherwise.
    fn in_home(self) -> &'static str {
        match self {
            In::Data => ".local/share",
            In::Config => ".config",
            In::Home => "",
        }
    }

    /// `rel`, which is in this folder: `.config/…` in the home folder is in the config folder.
    fn told(self, rel: &Path) -> (In, PathBuf) {
        let of = |w: In| rel.strip_prefix(w.in_home()).ok().map(|r| (w, r.to_path_buf()));
        let inner = [In::Data, In::Config].into_iter().filter(|_| self == In::Home).find_map(of);
        inner.unwrap_or_else(|| (self, rel.to_path_buf()))
    }

    /// The player's own.
    fn players(self, env: &Env) -> Vec<PathBuf> {
        let mut out = match self {
            In::Data => vec![env.xdg_data.clone()],
            In::Config => vec![env.xdg_config.clone()],
            In::Home => vec![],
        };
        let usual = join(&env.home, self.in_home());
        if !out.contains(&usual) {
            out.push(usual);
        }
        out
    }
}

/// `dir` with `rel`, without a slash at its end when there is none.
fn join(dir: &Path, rel: impl AsRef<Path>) -> PathBuf {
    if rel.as_ref().as_os_str().is_empty() { dir.to_path_buf() } else { dir.join(rel) }
}

/// A launcher, as a Flatpak.
#[derive(Debug, PartialEq, Eq)]
pub struct App {
    id: &'static str,
    /// The data and config folder its games are told, in its own folder.
    data: &'static str,
    config: &'static str,
    /// Its games' home folder is its own too, not the player's.
    home: bool,
}

pub static STEAM: App = App { id: "com.valvesoftware.Steam", data: ".local/share", config: ".config", home: true };
pub static HEROIC: App = App { id: crate::scan::heroic::FLATPAK_ID, data: "data", config: "config", home: true };
pub static LUTRIS: App = App { id: crate::scan::lutris::FLATPAK_ID, data: "data", config: "config", home: false };
/// (Its games don't see the player's home folder, and nothing they write straight to it is kept, unless the player
/// gave the app that folder.)
pub static ITCH: App = App { id: crate::scan::itch::FLATPAK_ID, data: "data", config: "config", home: false };

/// Folders of a launcher's own in its data, config or home folder, with its logins and other games' files.
const LAUNCHERS_OWN: &[&str] = &[
    ".cache",
    ".config",
    ".ld.so",
    ".local",
    ".steam",
    ".var",
    "cache",
    "config",
    "data",
    "heroic",
    "itch",
    "legendary",
    "lutris",
    "nile",
    "pki",
    "steam",
    "wine",
];

/// The name `rel` begins with may be a game's own folder or file there. (`~/.local/<game>` too: only the
/// folders every program has there aren't.)
fn a_games(rel: &Path) -> bool {
    let name = |i: usize| match rel.components().nth(i) {
        Some(Component::Normal(n)) => Some(n.to_string_lossy().to_lowercase()),
        _ => None,
    };
    let Some(mut first) = name(0) else { return false };
    if first == ".local" {
        match name(1).filter(|n| !["bin", "lib", "share", "state"].contains(&n.as_str())) {
            Some(n) => first = n,
            None => return false,
        }
    }
    !has_glob(&first) && !first.contains('<') && !LAUNCHERS_OWN.contains(&first.as_str())
}

impl App {
    /// A game it runs sees none of the player's own home folder.
    pub fn has_own_home(&self) -> bool {
        self.home
    }

    /// The launcher's own folder.
    pub fn dir(&self, env: &Env) -> PathBuf {
        env.home.join(".var/app").join(self.id)
    }

    /// The launcher's own folders a game it runs may keep `what` in: the one it is told first.
    fn its(&self, env: &Env, what: In) -> Vec<PathBuf> {
        let v = self.dir(env);
        let mut out = match what {
            In::Data => vec![v.join(self.data)],
            In::Config => vec![v.join(self.config)],
            In::Home => vec![],
        };
        let at_home = join(&v, what.in_home());
        if self.home && !out.contains(&at_home) {
            out.push(at_home);
        }
        out
    }

    /// The folders one of the list's paths is looked for in (`rel`: below the player's folder for `what`),
    /// and what is below them: where the game most likely saves first, the player's own last. In the
    /// launcher's folder only a folder or file with a name of its own.
    pub fn listed(&self, env: &Env, what: In, rel: &str) -> Vec<(PathBuf, String)> {
        let (inner, below) = what.told(Path::new(rel));
        let mut dirs = if a_games(&below) { self.its(env, inner) } else { vec![] };
        dirs.extend(inner.players(env));
        // (A path in the home folder itself: the game doesn't go by the folder it is told.)
        if inner != what {
            let first = if self.home { self.dir(env) } else { env.home.clone() }.join(inner.in_home());
            if let Some(i) = dirs.iter().position(|d| *d == first) {
                dirs[..=i].rotate_right(1);
            }
        }
        dirs.into_iter().map(|d| (d, below.to_string_lossy().into_owned())).collect()
    }

    /// The name of `root` for another computer, when it is in the launcher's folder and not the launcher's.
    pub fn portable(&self, env: &Env, root: &Path) -> Option<String> {
        let v = self.dir(env);
        let mut named = vec![("<xdgData>", v.join(self.data)), ("<xdgConfig>", v.join(self.config))];
        named.extend(self.home.then_some(("<launcherHome>", v)));
        let (name, rel) = named.iter().find_map(|(n, d)| Some((*n, root.strip_prefix(d).ok()?)))?;
        let what = if name == "<launcherHome>" { In::Home } else { In::Data };
        let (_, below) = what.told(rel);
        if !a_games(&below) && !below.as_os_str().is_empty() {
            return None;
        }
        Some(if rel.as_os_str().is_empty() { name.into() } else { format!("{name}/{}", rel.display()) })
    }
}

/// Which games the Flatpaks here run.
#[derive(Clone, Debug, Default)]
pub struct Runs {
    /// Heroic's Linux games, by its name for them.
    heroic: HashSet<String>,
    /// Steam's libraries that only the Flatpak has.
    steam: Vec<PathBuf>,
    /// … and those it doesn't have, but another Steam here.
    not_steam: Vec<PathBuf>,
    /// There is no other Steam.
    only_steam: bool,
    /// The itch app has games in its Flatpak, and there is no other.
    only_itch: bool,
}

impl Runs {
    pub fn of(home: &Path, xdg_config: &Path, steam_roots: &[PathBuf]) -> Runs {
        let apps = home.join(".var/app");
        if !apps.is_dir() {
            return Runs::default();
        }
        let itch_in = |config: PathBuf| config.join("itch/db/butler.db").is_file();
        let mut out = Runs {
            only_itch: itch_in(apps.join(ITCH.id).join(ITCH.config)) && !itch_in(xdg_config.to_path_buf()),
            ..Default::default()
        };
        let (heroic, others) = (heroic_games(&apps.join(HEROIC.id).join("config/heroic")), xdg_config.join("heroic"));
        if !heroic.is_empty() {
            // (In both: Lodestar's scan takes the other one's.)
            let others: HashSet<String> = heroic_games(&others).into_iter().map(|(app, _)| app).collect();
            out.heroic =
                heroic.into_iter().filter(|(app, linux)| *linux && !others.contains(app)).map(|g| g.0).collect();
        }
        let its = [apps.join(STEAM.id), std::fs::canonicalize(apps.join(STEAM.id)).unwrap_or_default()];
        let its = |r: &&PathBuf| its.iter().any(|v| !v.as_os_str().is_empty() && r.starts_with(v));
        let (flatpak, others): (Vec<&PathBuf>, Vec<&PathBuf>) = steam_roots.iter().partition(its);
        if !flatpak.is_empty() {
            let libraries = |r: &[&PathBuf]| -> Vec<PathBuf> {
                r.iter().flat_map(|r| crate::scan::steam::library_folders(r)).collect()
            };
            let theirs = libraries(&others);
            let its = libraries(&flatpak);
            out.not_steam = theirs.iter().filter(|l| !its.contains(l)).cloned().collect();
            out.steam = its.into_iter().filter(|l| !theirs.contains(l)).collect();
            out.only_steam = others.is_empty();
        }
        out
    }
}

/// The games from GOG and those the player added that Heroic has in `dir`, and which are Linux games. (Those of
/// its other stores never are.) No other file of Heroic's is read.
fn heroic_games(dir: &Path) -> Vec<(String, bool)> {
    let read = |f: &str| {
        let text = std::fs::read(dir.join(f)).ok()?;
        serde_json::from_slice::<serde_json::Value>(&text).ok()
    };
    let list = |v: Option<serde_json::Value>, key: &str| match v {
        Some(serde_json::Value::Object(mut o)) => o.remove(key).and_then(|l| l.as_array().cloned()).unwrap_or_default(),
        _ => vec![],
    };
    let linux =
        |v: Option<&serde_json::Value>| v.and_then(|p| p.as_str()).is_some_and(|p| p.eq_ignore_ascii_case("linux"));
    let name = |v: &serde_json::Value, key: &str| v.get(key).and_then(|n| n.as_str()).map(str::to_string);
    let gog = list(read("gog_store/installed.json"), "installed");
    let added = list(read("sideload_apps/library.json"), "games");
    let gog = gog.iter().filter_map(|g| Some((name(g, "appName")?, linux(g.get("platform")))));
    let added = added.iter().filter_map(|g| Some((name(g, "app_name")?, linux(g.pointer("/install/platform")))));
    gog.chain(added).collect()
}

/// The Flatpak launcher that runs `g`, a Linux game. `prefix`: the Wine prefix it has.
pub fn of(g: &GameInfo, env: &Env, prefix: Option<&Path>) -> Option<&'static App> {
    if g.emu.is_some() {
        return None;
    }
    // (Heroic may have a prefix set for a Linux game too.)
    if g.heroic_app.as_ref().is_some_and(|a| !g.epic_launcher && env.runs.heroic.contains(a)) {
        return Some(&HEROIC);
    }
    if prefix.is_some() {
        return None;
    }
    if g.lutris_id.is_some() {
        return g.lutris_flatpak.then_some(&LUTRIS);
    }
    if g.itch {
        return flatpak_itch(g, env).then_some(&ITCH);
    }
    let steams = g.steam_appid.is_some() || g.game.source == Source::Steam.key();
    (steams && flatpak_steam(g, env)).then_some(&STEAM)
}

/// The Flatpak itch app runs `g`, a game of itch's: it is in that app's own folder, or there is no other itch app.
pub fn flatpak_itch(g: &GameInfo, env: &Env) -> bool {
    env.runs.only_itch || g.install_dir.as_ref().is_some_and(|d| d.starts_with(ITCH.dir(env)))
}

/// The Flatpak Steam runs `g`, a Steam game.
fn flatpak_steam(g: &GameInfo, env: &Env) -> bool {
    let its = |l: &PathBuf| g.install_dir.as_ref().is_some_and(|d| d.starts_with(l));
    env.runs.only_steam || env.runs.steam.iter().any(its)
}

/// The folder of the Steam that runs `g`, a Steam game (a Windows one too). None when it can't be told.
pub fn steam_of(g: &GameInfo, env: &Env) -> Option<PathBuf> {
    if g.steam_appid.is_none() || g.lutris_id.is_some() || g.emu.is_some() {
        return None;
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (flatpak, its) = (flatpak_steam(g, env), real(&STEAM.dir(env)));
    let mut roots = env.steam_roots.iter().filter(|r| real(r).starts_with(&its) == flatpak);
    let first = roots.next()?;
    roots.all(|r| real(r) == real(first)).then(|| first.clone())
}

/// [`steam_of`] with the Flatpak Steam and another one here, when `g` is in a library that only one of them has.
pub fn steam_of_two(g: &GameInfo, env: &Env) -> Option<PathBuf> {
    let d = g.install_dir.as_ref()?;
    let told = env.runs.steam.iter().chain(&env.runs.not_steam).any(|l| d.starts_with(l));
    steam_of(g, env).filter(|_| told && !env.runs.only_steam)
}

/// The Flatpak of the launcher `g` is from, whether that runs it or not.
pub fn kind_of(g: &GameInfo) -> Option<&'static App> {
    if g.emu.is_some() {
        None
    } else if g.lutris_id.is_some() {
        Some(&LUTRIS)
    } else if g.heroic_app.is_some() && !g.epic_launcher {
        Some(&HEROIC)
    } else if g.itch {
        Some(&ITCH)
    } else {
        (g.steam_appid.is_some() || g.game.source == Source::Steam.key()).then_some(&STEAM)
    }
}

/// `d` is a folder of the Flatpaks' that holds a whole program's files, or holds such folders.
pub fn shared(env: &Env, d: &Path) -> bool {
    let Ok(rel) = d.strip_prefix(env.home.join(".var")) else { return false };
    let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    match parts.iter().map(|p| &**p).collect::<Vec<_>>().as_slice() {
        [] | ["app"] | ["app", _] => true,
        ["app", _, rest @ ..] => {
            matches!(rest, ["data" | "config" | "cache" | ".cache" | ".config" | ".local"] | [".local", "share"])
        }
        _ => false,
    }
}

/// A folder of a backup of a Linux game, by its name there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    what: In,
    /// Below it.
    rel: PathBuf,
    /// Where that very folder is here, if the launcher has one like it.
    pub own: Option<PathBuf>,
    /// It was in a Flatpak's folder.
    pub flatpak: bool,
}

impl Spot {
    /// `portable`: the backup's name for it. `app`: what runs the game here.
    pub fn of(portable: &str, app: Option<&App>, env: &Env) -> Option<Spot> {
        let (name, rel) = portable.split_once('/').unwrap_or((portable, ""));
        let rel = PathBuf::from(rel);
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            return None;
        }
        let (what, own) = match name {
            "<xdgData>" => (In::Data, app.map(|a| a.dir(env).join(a.data))),
            "<xdgConfig>" => (In::Config, app.map(|a| a.dir(env).join(a.config))),
            "<launcherHome>" => (In::Home, app.filter(|a| a.home).map(|a| a.dir(env))),
            "<home>" => (In::Home, Some(env.home.clone())),
            _ => return None,
        };
        let own = own.map(|d| join(&d, &rel));
        let (what, rel) = what.told(&rel);
        Some(Spot { what, rel, own, flatpak: name != "<home>" })
    }

    /// Where its saves may go here, for the game `app` runs.
    pub fn places(&self, app: Option<&App>, env: &Env) -> Vec<PathBuf> {
        let mut dirs = app
            .filter(|_| a_games(&self.rel) || self.rel.as_os_str().is_empty())
            .map(|a| a.its(env, self.what))
            .unwrap_or_default();
        dirs.extend(self.what.players(env));
        dirs.into_iter().map(|d| join(&d, &self.rel)).collect()
    }

    /// The same folder of the game's as `other` (or one of them is in the other), in another place. Two
    /// folders of the game's side by side in one place aren't.
    pub fn beside(&self, other: &Spot) -> bool {
        let place = |s: &Spot| {
            let own = s.own.as_ref()?;
            own.ancestors().nth(s.rel.components().count()).map(Path::to_path_buf)
        };
        let whole = |s: &Spot| s.rel.as_os_str().is_empty();
        let same = self.rel == other.rel
            || !whole(self) && !whole(other) && (self.rel.starts_with(&other.rel) || other.rel.starts_with(&self.rel));
        self.what == other.what && same && place(self) != place(other)
    }
}

#[cfg(test)]
mod tests;
