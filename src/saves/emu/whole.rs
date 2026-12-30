//! A folder that is all one game's save ([`super::SaveSet`]). What is in it only means something together, so it is
//! backed up and put back whole, or not at all: a file that may not be in a backup is a reason for none of it.

use super::guard::{Guard, Refused};
use crate::saves::archive;
use crate::saves::walk;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// More bytes than one game's saves have, all its folders together.
pub const LARGEST: u64 = 2 * 1024 * 1024 * 1024;
/// Folders in folders.
const MAX_DEPTH: usize = 32;

/// Why such a folder isn't backed up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWhole {
    /// The game's saves together are more than [`LARGEST`].
    TooLarge,
    TooMany,
    /// Something in it, or it itself, can't be read.
    Unread,
    /// A link or a device in it, by its name.
    NotPlain(String),
    /// A file in it that is never in a backup, by its name.
    Refused(String, Refused),
    /// Its own name, or that of something in it, is one a backup can't store.
    Name,
}

impl NotWhole {
    /// In plain words, of the folder `at`.
    pub fn line(&self, at: &str) -> String {
        if *self == NotWhole::TooLarge {
            let most = crate::saves::size_label(LARGEST);
            return format!("This game's saves in {at} are larger than {most} together, so they aren't backed up.");
        }
        format!("Lodestar doesn't back up the save folder {at}: {}. Such a folder is only backed up whole.", self.why())
    }

    /// Why, after a colon.
    pub fn why(&self) -> String {
        match self {
            NotWhole::TooLarge => format!("it is larger than {}", crate::saves::size_label(LARGEST)),
            NotWhole::TooMany => "there are too many files in it".into(),
            NotWhole::Unread => "something in it can't be read".into(),
            NotWhole::NotPlain(n) => format!("{n} in it is a link, not a file or folder of its own"),
            NotWhole::Refused(n, Refused::Private) => format!("{n} in it is a key or a licence"),
            NotWhole::Refused(n, Refused::Bios | Refused::SystemFolder) => {
                format!("{n} in it is a BIOS or system file")
            }
            NotWhole::Refused(n, Refused::GameFile) => format!("{n} in it is a game file of your library"),
            NotWhole::Refused(n, _) => format!("{n} in it isn't a save file"),
            NotWhole::Name => "its name, or that of a file in it, can't be stored in a backup".into(),
        }
    }
}

/// What is in such a folder, by the places there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub files: Vec<PathBuf>,
    /// Every folder in it, those around others first.
    pub folders: Vec<PathBuf>,
    /// … that have nothing in them.
    pub empty: Vec<PathBuf>,
    pub bytes: u64,
}

/// All of the folder `dir` but what is in `skip`; nothing when it isn't there.
pub fn list(dir: &Path, skip: &[PathBuf]) -> Result<Listed, NotWhole> {
    let mut out = Listed::default();
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(_) => return Err(NotWhole::Unread),
        Ok(m) if !m.is_dir() => return Err(NotWhole::NotPlain(name(dir))),
        Ok(_) => {}
    }
    list_in(dir, Path::new(""), skip, 0, &mut out)?;
    out.files.sort();
    out.folders.sort();
    out.empty.sort();
    Ok(out)
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn list_in(dir: &Path, rel: &Path, skip: &[PathBuf], depth: usize, out: &mut Listed) -> Result<(), NotWhole> {
    let mut any = false;
    for e in std::fs::read_dir(dir).map_err(|_| NotWhole::Unread)? {
        let e = e.map_err(|_| NotWhole::Unread)?;
        let (path, at) = (e.path(), rel.join(e.file_name()));
        any = true;
        if skip.iter().any(|s| path.starts_with(s)) || crate::saves::restore::is_stage(&e.file_name()) {
            continue;
        }
        if !e.file_name().to_str().is_some_and(|n| archive::plain_rel(n).is_some()) {
            return Err(NotWhole::Name);
        }
        if depth > MAX_DEPTH || out.files.len() + out.folders.len() >= walk::MAX_FILES {
            return Err(NotWhole::TooMany);
        }
        let m = std::fs::symlink_metadata(&path).map_err(|_| NotWhole::Unread)?;
        if m.is_dir() {
            out.folders.push(at.clone());
            list_in(&path, &at, skip, depth + 1, out)?;
        } else if m.is_file() {
            out.bytes = out.bytes.saturating_add(m.len());
            out.files.push(at);
        } else {
            return Err(NotWhole::NotPlain(name(&path)));
        }
    }
    if !any && depth > 0 {
        out.empty.push(rel.to_path_buf());
    }
    Ok(())
}

/// [`list`] of a folder that can be backed up: nothing in it is refused, and every file opens.
pub fn allowed(dir: &Path, skip: &[PathBuf], guard: &Guard) -> Result<Listed, NotWhole> {
    let all = list(dir, skip)?;
    let refused = |f: &PathBuf| Some(NotWhole::Refused(name(f), guard.refuses(&dir.join(f))?));
    // (Looked at before the backup is made, so that the player is told why there is none.)
    let unread = |f: &PathBuf| archive::open_nofollow(&dir.join(f)).err().map(|_| NotWhole::Unread);
    match all.files.iter().find_map(refused).or_else(|| all.files.iter().find_map(unread)) {
        Some(why) => Err(why),
        None => Ok(all),
    }
}

/// What goes when the folder that has `here` becomes one with `files` and the empty folders `empty`: the files that
/// aren't among them, and the folders with nothing in them after that.
pub fn to_go(here: &Listed, files: &HashSet<PathBuf>, empty: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let needed = |d: &PathBuf| files.iter().chain(empty).any(|f| f.starts_with(d));
    let gone = here.files.iter().filter(|f| !files.contains(*f)).cloned().collect();
    (gone, here.folders.iter().filter(|d| !needed(d)).cloned().collect())
}

/// What may be in the folders a restore replaces until it is done: each file as it was before, or as in the backup.
#[derive(Debug, Default)]
pub struct Expected {
    dirs: Vec<PathBuf>,
    skip: Vec<PathBuf>,
    sums: HashMap<PathBuf, Vec<String>>,
}

impl Expected {
    pub fn new(skip: &[PathBuf]) -> Expected {
        Expected { skip: skip.to_vec(), ..Default::default() }
    }

    /// The folder `dir` with `now` in it, that becomes one with the files `then` (their places in it and checksums).
    pub fn add(&mut self, dir: &Path, now: &Listed, then: &HashMap<PathBuf, String>) -> Result<(), NotWhole> {
        self.dirs.push(dir.to_path_buf());
        for f in &now.files {
            let at = dir.join(f);
            let sum = archive::sha_file(&at).ok_or(NotWhole::Unread)?;
            self.sums.entry(at).or_default().push(sum);
        }
        for (f, sum) in then {
            self.sums.entry(dir.join(f)).or_default().push(sum.clone());
        }
        Ok(())
    }

    /// Nothing else is there. (Some may be on their way.)
    pub fn holds(&self) -> bool {
        let known = |f: PathBuf| {
            let of = self.sums.get(&f)?;
            of.contains(&archive::sha_file(&f)?).then_some(())
        };
        let as_seen =
            |d: &PathBuf| list(d, &self.skip).is_ok_and(|l| l.files.into_iter().all(|f| known(d.join(f)).is_some()));
        self.dirs.iter().all(as_seen)
    }
}

#[cfg(test)]
mod tests;
