//! Save folders of a backup that Lodestar doesn't know as the game's on this computer: a folder
//! the player added on another one, mostly. The question before a restore names them, and only with
//! the player's yes are they the game's here.
//!
//! A backup file can come from anywhere, so what it says of itself counts for nothing here: only
//! where the folder would go decides, and only a place where a game may keep saves is asked about.
//! The rest is refused as before.

use super::super::archive::{Added, RootRec};
use super::super::find::others::{Others, Taken, user_places};
use super::super::find::{self, Env, GameInfo, LAUNCHERS, LAUNCHERS_TOP, NOT_SAVES, SHARED_DRIVE_FOLDERS};
use super::super::manifest::Manifest;
use super::super::walk;
use super::{at_drive, same_dir, shell_of};
use crate::saves_app::name_key;
use std::path::{Component, Path, PathBuf};

/// What to ask the player about: a folder, or files whose folder others share.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Offer {
    /// The folder of the backup, or its files, where they would go here.
    pub at: Vec<PathBuf>,
    /// The backup says the player added it.
    pub added: bool,
    /// These are files the player added one by one, not a folder.
    pub files: bool,
}

impl Offer {
    /// `r`, which holds `files`, would go to `to`. None: a restore doesn't ask about such a place.
    pub(super) fn of(
        (g, env, m): (&GameInfo, &Env, Option<&Manifest>),
        prefix: Option<&Path>,
        r: &RootRec,
        files: &[PathBuf],
        to: &Path,
    ) -> Option<Offer> {
        // (More are no save files the player picked one by one.)
        const FILES: usize = 20;
        let at = match r.added {
            Added::Files if files.len() <= FILES => files.iter().map(|f| to.join(f)).collect(),
            Added::Files => return None,
            _ => vec![to.to_path_buf()],
        };
        let ok = named(r)
            && !at.is_empty()
            && !files.iter().any(|f| started_from(&to.join(f)))
            && at.iter().all(|p| may_ask(g, env, m, prefix, p))
            && (at_drive(to).is_some() || !files.iter().any(|f| in_a_drive(f)) && !holds_prefix(to));
        ok.then(|| Offer { at, added: r.added != Added::No, files: r.added == Added::Files })
    }
}

/// The backup names the folder by the game's prefix, its install folder or the home folder: any other
/// place is that of one computer.
fn named(r: &RootRec) -> bool {
    ["<prefix>/", "<base>/", "<home>/"].iter().any(|n| r.portable.starts_with(n))
}

/// Folders of a Windows user that aren't for saves, besides Windows' own ([`shell_of`]): programs start
/// from some of them.
const NOT_IN_USER: &[&str] = &[
    "appdata",
    "application data",
    "cookies",
    "desktop",
    "favorites",
    "links",
    "local settings",
    "nethood",
    "printhood",
    "recent",
    "sendto",
    "start menu",
    "temp",
    "templates",
];

/// Folders in the home folder that programs are run from.
const NOT_IN_HOME: &[&str] = &["applications", "bin", "desktop", "sbin"];

/// Windows starts what is in such a folder (`…/Start Menu/Programs/Startup`).
fn started_from(file: &Path) -> bool {
    let dirs = file.parent().map(names).unwrap_or_default();
    dirs.iter().any(|n| ["start menu", "startup"].contains(&n.as_str()))
}

fn in_a_drive(rel: &Path) -> bool {
    names(rel).iter().any(|n| n == "drive_c" || n == "dosdevices")
}

/// `dir` is a Wine prefix, or one is in it: it holds all the saves and settings of what runs there. One too
/// big to look through may.
fn holds_prefix(dir: &Path) -> bool {
    let (mut left, mut at) = (2_000, vec![dir.to_path_buf()]);
    for _ in 0..4 {
        let mut next = vec![];
        for e in at.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            if left == 0 {
                return true;
            }
            left -= 1;
            if walk::kind_of(&e.path()) == walk::Kind::Dir {
                if in_a_drive(Path::new(&e.file_name())) {
                    return true;
                }
                next.push(e.path());
            }
        }
        at = next;
    }
    false
}

/// Whether `at` is where the game may keep saves, for all that can be told.
fn may_ask(g: &GameInfo, env: &Env, m: Option<&Manifest>, prefix: Option<&Path>, at: &Path) -> bool {
    let plain = at.is_absolute() && at.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if !plain
        || env.never.iter().chain(&env.programs).any(|n| at.starts_with(n) || n.starts_with(at))
        || find::shared_folder(env, at)
        || g.off.iter().any(|o| at.starts_with(o))
        || g.others.as_ref().is_none_or(|o| anothers(g, env, m, prefix, o, at))
    {
        return false;
    }
    if let Some((p, rel)) = at_drive(at) {
        return prefix.is_some_and(|now| same_dir(&p, now)) && in_drive(&names(&rel)[1..]);
    }
    // In the game's install folder (never one that holds the home folder, or a whole library).
    let own = |b: &&Path| !env.home.starts_with(b) && !env.steam_libraries.iter().any(|l| l.starts_with(b));
    if let Some(rel) = g.install_dir.as_deref().filter(own).and_then(|b| at.strip_prefix(b).ok()) {
        return !rel.as_os_str().is_empty() && !names(rel).iter().any(|n| n.starts_with('.'));
    }
    let Ok(rel) = at.strip_prefix(&env.home) else { return false };
    !env.steam_libraries.iter().chain(&env.steam_roots).any(|l| at.starts_with(l)) && in_home(g, &names(rel))
}

fn names(p: &Path) -> Vec<String> {
    p.components()
        .filter_map(|c| if let Component::Normal(n) = c { Some(n) } else { None })
        .map(|n| n.to_string_lossy().to_lowercase())
        .collect()
}

/// A folder of a program that isn't a game: Windows', a launcher's.
fn a_programs(name: &str) -> bool {
    [NOT_SAVES, LAUNCHERS, LAUNCHERS_TOP].iter().any(|all| all.contains(&name))
}

/// `rel`: below a prefix's `drive_c`, in lower case.
fn in_drive(rel: &[String]) -> bool {
    // The first folder below one that holds many programs' folders.
    let below = |n: usize| rel.get(n).is_some_and(|name| !a_programs(name) && !name.starts_with('.'));
    match rel.first().map(String::as_str) {
        None | Some("windows") => false,
        Some("users") => {
            let tail: PathBuf = rel.iter().skip(2).collect();
            match shell_of(&tail) {
                Some((_, used)) => below(2 + used),
                None => below(2) && !NOT_IN_USER.contains(&rel[2].as_str()),
            }
        }
        Some(n) if SHARED_DRIVE_FOLDERS.contains(&n) => below(1) && rel[1] != "common files",
        Some(_) => below(0),
    }
}

/// `rel`: below the home folder, in lower case. In a hidden folder there are other programs' settings
/// and what is run when the desktop starts: only one with the game's own name.
fn in_home(g: &GameInfo, rel: &[String]) -> bool {
    let at = match rel.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [".config", _, ..] => 1,
        [".local", "share", _, ..] => 2,
        [n, ..] if n.starts_with('.') => 0,
        [n, _, ..] => {
            let programs = rel.last().is_some_and(|n| ["bin", "sbin"].contains(&n.as_str()));
            return !programs && !NOT_IN_HOME.contains(n) && !rel.iter().any(|n| n.starts_with('.'));
        }
        _ => return false,
    };
    let (its, rest) = (rel[at].trim_start_matches('.'), &rel[at + 1..]);
    // (Two letters are no name to go by.)
    let named = g.names.iter().any(|n| name_key(n).chars().count() > 2 && name_key(n) == name_key(its));
    named && !a_programs(its) && !rest.iter().any(|n| n.starts_with('.'))
}

/// It is, or may be, another game's of the library: in or around its install folder or a folder the
/// player added for it, where the list has its saves, or in a folder of its name.
fn anothers(g: &GameInfo, env: &Env, m: Option<&Manifest>, prefix: Option<&Path>, others: &Others, at: &Path) -> bool {
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    let entry = m.and_then(|m| m.find(g.steam_appid, g.gog_id, &names));
    let nowhere = Path::new("/");
    let bases = prefix.map(|p| user_places(p, env)).unwrap_or_default();
    let parts: Vec<String> = at.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let taken = Taken::of(g, entry, others, m, (prefix.unwrap_or(nowhere), &bases), env);
    taken.has(at, &parts) || taken.has_in_any_case(at) || others.named_for_another(g, &parts)
}
