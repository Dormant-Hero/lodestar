//! The other copies of a game in the library, as its native Linux one beside a Windows one, or
//! Steam's beside one from no store. The save-location list names every copy's places, so one copy
//! would take the other's saves too, and put them back with its own. A folder that is another
//! copy's is left to it, but only once that copy looks after it: it has a backup with that folder,
//! or its store's cloud keeps it. Until then nobody else would back it up.

use super::super::aim::{at_drive, same_dir};
use super::super::{archive::Kind, manifest::Manifest, store};
use super::{Env, GameInfo, locate, places, prefix_of, prefix_users, shell_dir};
use crate::saves_app::name_key;
use std::path::{Path, PathBuf};

/// Another copy of the game.
#[derive(Clone, Debug)]
pub struct Copy {
    pub info: GameInfo,
    /// It is backed up without being asked: after playing it, or every day or week.
    pub on: bool,
}

/// Which copy a folder is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    Linux,
    Steam,
}

impl Whose {
    pub fn copy(self) -> &'static str {
        match self {
            Whose::Linux => "the Linux version",
            Whose::Steam => "the Steam version",
        }
    }
}

/// The copy that the folder `root` is of, when it is one's own and that one looks after it.
pub fn whose(g: &GameInfo, env: &Env, m: Option<&Manifest>, prefix: Option<&Path>, root: &Path) -> Option<Whose> {
    if g.copies.is_empty() || g.own.iter().any(|o| root.starts_with(o) || o.starts_with(root)) {
        return None;
    }
    let whose = kind(g, env, prefix, root)?;
    let its = |c: &&Copy| match whose {
        Whose::Steam => c.info.steam_appid.is_some(),
        Whose::Linux => prefix_of(&c.info, env).is_none(),
    };
    g.copies.iter().filter(its).any(|c| looks_after(c, env, m, root)).then_some(whose)
}

/// The copy that could have `root` for its own: Steam's folder for its accounts, for a game that isn't
/// Steam's; a folder of the home folder, for one in a Wine prefix that has no link to it.
fn kind(g: &GameInfo, env: &Env, prefix: Option<&Path>, root: &Path) -> Option<Whose> {
    let of_steam = |r: &PathBuf| root.starts_with(r.join("userdata"));
    if env.steam_roots.iter().any(of_steam) {
        return (g.steam_appid.is_none() && !g.steam_roots.iter().any(of_steam)).then_some(Whose::Steam);
    }
    let prefix = prefix?;
    let folders = || g.install_dir.iter().chain(&g.bases).chain(&g.launcher_saves).chain(&g.steam_roots);
    if at_drive(root).is_some() || root.starts_with(prefix) || folders().any(|d| root.starts_with(d)) {
        return None;
    }
    // Wine links these to the home folder's: the Windows copy saves there.
    let shell: [&[&str]; 6] = [
        &["Documents"],
        &["My Documents"],
        &["Saved Games"],
        &["AppData", "Roaming"],
        &["AppData", "Local"],
        &["AppData", "LocalLow"],
    ];
    let linked = prefix_users(prefix, env).iter().any(|u| {
        let user = prefix.join("drive_c/users").join(u);
        shell.iter().filter_map(|p| shell_dir(&user, p)).any(|d| root.starts_with(d))
    });
    (root.starts_with(&env.home) && !linked).then_some(Whose::Linux)
}

/// The newest backup that is this game's own. While it isn't settled whose those under its Lutris
/// number are ([`super::super::number`]): only of those made under its name.
pub fn newest(g: &GameInfo, folder: &Path) -> Option<store::Backup> {
    let name = g.number.as_ref().map(|n| name_key(&n.name));
    let its = |b: &store::Backup| name.as_ref().is_none_or(|n| *n == name_key(b.launcher_name()));
    let all = store::list_game(folder, &g.game, &g.split);
    all.into_iter().find(|b| b.kind != Kind::BeforeRestore && !b.newer && its(b))
}

/// The copy `c` saves in `root`, and its saves there are in a backup of its own or in its store's
/// cloud.
fn looks_after(c: &Copy, env: &Env, m: Option<&Manifest>, root: &Path) -> bool {
    if c.info.off.iter().any(|o| root.starts_with(o) || o.starts_with(root)) {
        return false;
    }
    let in_it = |d: &Path| root.starts_with(d) || same_dir(root, d);
    let l = locate(&c.info, env, m);
    if l.cloud.is_some() && l.found.roots.keys().any(|r| in_it(r)) {
        return true;
    }
    let newest = env.backups.as_ref().and_then(|f| newest(&c.info, f));
    c.on && newest.is_some_and(|b| b.roots.iter().any(|(r, _)| in_it(r))) && places(&c.info, env, m).hold(root)
}
