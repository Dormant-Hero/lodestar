//! Whether what a save folder the player added holds is known to be saves: only then does a game's mark
//! say that its saves are backed up. By names, sizes, times and the backups' lists of files only: no save is
//! opened. What isn't known is backed up all the same, and says so.

use super::doubt::{self, Doubt, ListEnd, files_in, mere, named_by_the_list_as, same};
use super::{Env, GameInfo, Located};
use crate::saves::archive::{self, Added, Index};
use crate::saves::learn;
use crate::saves::manifest::Entry;
use crate::saves::names;
use crate::saves::store::Backup;
use crate::update::Version;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A game still writes this long (seconds) after its play was seen to end.
const CLOSING: i64 = 5 * 60;

/// The first Lodestar whose backups say which folders the player added (`RootRec::added`).
const SAYS_ADDED: &str = "0.18.24";

/// What the folders the player added to a game are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judged {
    /// They hold its saves, or Lodestar found saves of it too.
    Right,
    /// Nothing says so yet: this folder.
    Unsure(PathBuf),
    /// One looks wrong.
    Wrong(Doubt),
}

/// What a folder the player added holds, said as soon as it is added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// Files that look like saves: how many of them there are, and when the newest was written.
    Saves {
        files: usize,
        newest: i64,
    },
    /// Only settings or logs.
    Settings,
    /// It is the game's install folder, and no saves are seen in it.
    Install,
    Nothing,
    /// Files that may be anything.
    Files {
        files: usize,
        newest: i64,
        /// Its folders are known to be right all the same.
        right: bool,
    },
}

impl Holds {
    pub fn line(&self, now: i64) -> String {
        let counted = |files: usize, newest: i64| {
            let word = if files == 1 { "1 file".to_string() } else { format!("{files} files") };
            format!("{word}, newest from {}", crate::saves::store::day_word(newest, now))
        };
        match *self {
            Holds::Saves { files, newest } => format!("Looks like saves: {}", counted(files, newest)),
            Holds::Settings => "Only settings or logs in it so far".into(),
            Holds::Install => "This is the folder the game is installed in".into(),
            Holds::Nothing => "Nothing in it yet".into(),
            Holds::Files { files, newest, right: true } => counted(files, newest),
            Holds::Files { files, newest, .. } => {
                format!("Not sure yet that these are saves: {}", counted(files, newest))
            }
        }
    }
}

/// A game's backups' lists of files, read once they are asked for: there may be many.
pub struct Lists<'a> {
    backups: Box<dyn Fn() -> Vec<Backup> + 'a>,
    read: std::cell::OnceCell<Vec<Index>>,
}

impl<'a> Lists<'a> {
    pub fn of(backups: impl Fn() -> Vec<Backup> + 'a) -> Self {
        Lists { backups: Box::new(backups), read: Default::default() }
    }

    pub(super) fn all(&self) -> &[Index] {
        self.read.get_or_init(|| {
            let all = (self.backups)().into_iter().filter(|b| !b.newer);
            all.filter_map(|b| archive::read_index(&b.path).ok()).collect()
        })
    }
}

/// What the player's folders for `g` are. None without any.
pub fn judge(g: &GameInfo, env: &Env, entry: Option<&Entry>, l: &Located, lists: &Lists) -> Option<Judged> {
    let check = g.check.as_ref()?;
    let first = g.own.first()?;
    if let Some(d) = doubt::doubt(g, entry, l, lists) {
        return Some(Judged::Wrong(d));
    }
    // (An emulated game's save may be the game itself, and what Lodestar found by itself stays as it is.)
    let found = !l.own_or_moved || g.emu.is_some() || g.online || !g.launcher_saves.is_empty();
    if found || g.own.iter().any(|p| check.fine.contains(p)) {
        return Some(Judged::Right);
    }
    let own: Vec<&PathBuf> = g.own.iter().chain(l.moved.iter().map(|m| &m.now)).collect();
    let folders: Vec<Folder> = own.iter().map(|p| Folder::of(p, g, env, entry, l)).collect();
    let here: Vec<Vec<File>> = own.iter().map(|p| on_disk(p, l)).collect();
    let now = folders.iter().zip(&here).any(|(f, files)| f.holds_saves(files, &check.plays));
    if now || folders.iter().any(|f| f.in_backups(lists.all(), &check.plays)) || by_lodestar(lists, g, entry) {
        return Some(Judged::Right);
    }
    let at = here.iter().position(|files| !files.is_empty()).and_then(|i| g.own.get(i)).unwrap_or(first);
    Some(Judged::Unsure(at.clone()))
}

/// What each of the player's folders for `g` holds now. `right`: they are known to be ([`Judged::Right`]).
pub fn holds(g: &GameInfo, env: &Env, entry: Option<&Entry>, l: &Located, right: bool) -> Vec<(PathBuf, Holds)> {
    if g.emu.is_some() {
        return vec![];
    }
    let plays = g.check.as_ref().map_or(&[][..], |c| &c.plays);
    let of = |p: &PathBuf| {
        let folder = Folder::of(p, g, env, entry, l);
        let files: Vec<File> = on_disk(p, l).into_iter().filter(|f| f.len > 0).collect();
        let saves: Vec<&File> = files.iter().filter(|f| folder.is_save(&f.path, f.len, f.written, plays)).collect();
        let newest = files.iter().map(|f| f.written).max();
        // (Nothing is said of what can't be seen: not here now, not readable, behind a link or never walked.)
        let unseen = |u: &PathBuf| u.starts_with(p) || p.starts_with(u);
        let hidden = l.found.unread.iter().chain(&l.found.skipped).any(unseen) || *p == env.home;
        let holds = match newest {
            None if hidden || !p.is_dir() => return None,
            None => Holds::Nothing,
            Some(_) if let Some(newest) = saves.iter().map(|f| f.written).max() => {
                Holds::Saves { files: saves.len(), newest }
            }
            Some(_) if folder.install => Holds::Install,
            Some(_) if files.iter().all(|f| mere(&f.path, entry)) => Holds::Settings,
            Some(newest) => Holds::Files { files: files.len(), newest, right },
        };
        Some((p.clone(), holds))
    };
    g.own.iter().filter_map(of).collect()
}

/// Saves in its backups that Lodestar found itself, in a folder that may be gone since. Not one the player left
/// out, and only by backups that say which folders were the player's.
fn by_lodestar(lists: &Lists, g: &GameInfo, entry: Option<&Entry>) -> bool {
    let says =
        |b: &&Index| Version::parse(&b.lodestar).is_some_and(|v| Version::parse(SAYS_ADDED).is_some_and(|s| v >= s));
    lists.all().iter().filter(says).any(|b| {
        b.files.iter().filter(|f| f.size > 0).any(|f| {
            let root = b.roots.get(f.root).filter(|r| r.added == Added::No);
            let at = root.map(|r| Path::new(&r.path).join(&f.rel));
            at.is_some_and(|at| !mere(&at, entry) && !g.own.iter().chain(&g.off).any(|p| at.starts_with(p)))
        })
    })
}

struct File {
    path: PathBuf,
    len: u64,
    written: i64,
}

fn on_disk(p: &Path, l: &Located) -> Vec<File> {
    let see = |path: PathBuf| {
        let m = std::fs::symlink_metadata(&path).ok()?;
        Some(File { len: m.len(), written: m.mtime(), path })
    };
    files_in(p, l).into_iter().filter_map(see).collect()
}

/// One of the player's folders, and what its place says.
struct Folder<'a> {
    path: &'a Path,
    entry: Option<&'a Entry>,
    names: &'a [String],
    /// It is the game's install folder.
    install: bool,
    /// The game's own files or other programs' are in it too: there a name or a change alone says little.
    mixed: bool,
    /// The list names it as the game's.
    listed: bool,
}

impl<'a> Folder<'a> {
    fn of(path: &'a Path, g: &'a GameInfo, env: &Env, entry: Option<&'a Entry>, l: &Located) -> Self {
        let install = l.install.as_deref().is_some_and(|i| same(i, path));
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let at = real(path);
        let around = l.install.as_deref().map(real).is_some_and(|i| i.starts_with(&at));
        let inside = l.install.as_deref().map(real).is_some_and(|i| at.starts_with(&i));
        let shared = shared(env, path, l.prefix.as_deref());
        let mixed = around || inside || shared;
        // (`Data` alone is any program's.)
        let sure = |end: &ListEnd| {
            !end.of_files && (end.fixed.len() > 1 || end.fixed.iter().any(|f| learn::named_for(f, &g.names)))
        };
        let listed = !mixed && entry.is_some_and(|e| named_by_the_list_as(e, path, &sure));
        Folder { path, entry, names: &g.names, install, mixed, listed }
    }

    /// Some of `files` are the game's saves.
    fn holds_saves(&self, files: &[File], plays: &[(i64, i64)]) -> bool {
        files.iter().any(|f| self.is_save(&f.path, f.len, f.written, plays))
    }

    fn is_save(&self, path: &Path, len: u64, written: i64, plays: &[(i64, i64)]) -> bool {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy()).filter(|_| len > 0) else { return false };
        // (A file the player picked is what they meant.)
        if path == self.path {
            return true;
        }
        let named = learn::like_a_save(&name);
        let played =
            plays.iter().any(|(at, secs)| (*at..=at.saturating_add(*secs).saturating_add(CLOSING)).contains(&written));
        // (`*.dat` in the list says little of a file among the game's own.)
        if let Some(e) = self.entry.filter(|e| e.names_save(&name)) {
            return !self.mixed || named || played || e.names_save_itself(&name);
        }
        if !self.may_be(path) {
            return false;
        }
        let named = named || self.called_saves(path);
        self.listed || if self.mixed { named && played } else { named || played }
    }

    /// Not settings, a log, a login or something passing.
    fn may_be(&self, path: &Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let dirs = self.dirs(path, self.path.file_name());
        let passing = learn::is_passing(&name, dirs.iter().map(String::as_str), self.names);
        !passing && !names::maybe_settings(&name) && !names::is_log(&name) && !super::is_login(&name)
    }

    /// The folder, the one it is in or one in it is called as folders for saves are.
    fn called_saves(&self, path: &Path) -> bool {
        let above = self.path.parent().and_then(Path::file_name);
        let dirs = self.dirs(path, above.into_iter().chain(self.path.file_name()));
        dirs.iter().any(|d| learn::save_folder(d, self.names))
    }

    /// `first`, and the folders from this one to `path`.
    fn dirs<'b>(&self, path: &Path, first: impl IntoIterator<Item = &'b std::ffi::OsStr>) -> Vec<String> {
        let below = path.parent().and_then(|d| d.strip_prefix(self.path).ok()).into_iter().flat_map(Path::iter);
        let below: Vec<String> = below.map(|c| c.to_string_lossy().into_owned()).collect();
        first.into_iter().map(|c| c.to_string_lossy().into_owned()).chain(below).collect()
    }

    /// The game's backups have saves of this folder: by what they are, or as one changed between two.
    fn in_backups(&self, backups: &[Index], plays: &[(i64, i64)]) -> bool {
        let mut held: HashMap<PathBuf, &str> = HashMap::new();
        for b in backups {
            for f in &b.files {
                let Some(root) = b.roots.get(f.root) else { continue };
                let at = Path::new(&root.path).join(&f.rel);
                if !at.starts_with(self.path) {
                    continue;
                }
                if self.is_save(&at, f.size, f.mtime, plays) {
                    return true;
                }
                if !self.mixed && f.size > 0 && self.may_be(&at) && *held.entry(at).or_insert(&f.sha256) != f.sha256 {
                    return true;
                }
            }
        }
        false
    }
}

/// `p` is a folder many programs share: Documents, `~/.config`, a Wine prefix or AppData in it.
fn shared(env: &Env, p: &Path, prefix: Option<&Path>) -> bool {
    const USERS: &[&str] = &[
        "xdg-desktop",
        "xdg-documents",
        "xdg-download",
        "xdg-music",
        "xdg-pictures",
        "xdg-public-share",
        "xdg-templates",
        "xdg-videos",
    ];
    // (Any prefix it is in, by the drive's folder.)
    let drive = p.ancestors().find(|d| d.file_name().is_some_and(|n| n == "drive_c")).and_then(Path::parent);
    let users = |n: &&str| crate::emulation::detect::xdg_user_dir(&env.home, n).is_some_and(|d| d == p);
    // (The top of a drive, and where one engine's games all save.)
    let device = |d: &Path| std::fs::metadata(d).map(|m| m.dev()).ok();
    let drive_top = p.parent().is_some_and(|above| device(p).is_some() && device(p) != device(above));
    super::shared_folder(env, p)
        || drive_top
        || p.file_name().is_some_and(|n| n == "unity3d")
        || prefix.into_iter().chain(drive).any(|x| learn::shared_place(x, p))
        || USERS.iter().any(users)
        || p.join("drive_c").is_dir()
}

#[cfg(test)]
#[path = "known_tests.rs"]
mod tests;
