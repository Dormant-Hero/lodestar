//! Path checks: nothing is ever written outside the game's own folder, through a link, into a
//! Wine prefix's Windows folder, or beside a same-name file in another case.

use super::Error;
use std::path::{Component, Path, PathBuf};

/// What is at a path, never following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Missing,
    File,
    Dir,
    /// A link, a device, a pipe …
    Other,
}

pub fn kind_of(p: &Path) -> Kind {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_file() => Kind::File,
        Ok(m) if m.file_type().is_dir() => Kind::Dir,
        Ok(_) => Kind::Other,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kind::Missing,
        Err(_) => Kind::Other,
    }
}

/// A plain absolute path: no `.` or `..` parts.
fn plain_abs(p: &Path) -> bool {
    p.is_absolute() && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// A relative path of plain names (no `..`, no root, not empty, at most 8 deep).
pub fn plain_rel(p: &Path) -> bool {
    let n = p.components().count();
    (1..=8).contains(&n)
        && p.components().all(|c| match c {
            Component::Normal(s) => !s.is_empty() && s.len() <= 255,
            _ => false,
        })
}

/// The target folder's real path, after checking that it is a folder inside `game_root` (or
/// `game_root` itself), that no part from `game_root` down to it is a link, that it isn't inside
/// a Wine prefix's `drive_c/windows`, that `game_root` isn't a broad folder (`/`, the home
/// folder …), and that it can be written.
pub fn check_target(target: &Path, game_root: &Path) -> Result<PathBuf, Error> {
    let bad = |why: &str| Err(Error::Folder(why.to_string()));
    if !plain_abs(target) || !plain_abs(game_root) {
        return bad("The game's folder isn't a plain full path.");
    }
    let Ok(rel) = target.strip_prefix(game_root) else {
        return bad("That folder isn't inside the game's folder.");
    };
    if kind_of(game_root) == Kind::Missing {
        return bad("The game's folder isn't there. Is the game installed?");
    }
    let Ok(root_real) = std::fs::canonicalize(game_root) else {
        return bad("The game's folder can't be read.");
    };
    if broad(&root_real) {
        return bad("The game's folder is too broad a folder (a whole drive or the home folder) to change.");
    }
    // From the game's folder down, every part must be a real folder, never a link.
    let mut p = root_real.clone();
    if kind_of(&p) != Kind::Dir {
        return bad("The game's folder isn't a folder.");
    }
    for c in rel.components() {
        p.push(c);
        match kind_of(&p) {
            Kind::Dir => {}
            Kind::Missing => return bad("That folder isn't there any more."),
            Kind::File => return bad("That path is a file, not a folder."),
            Kind::Other => return bad("That folder is a link to somewhere else, so Lodestar won't write into it."),
        }
    }
    if in_windows_dir(&p) {
        return bad("That folder is part of Wine's own Windows folder, not the game's.");
    }
    if !crate::fsutil::dir_writable(&p) {
        return bad("Lodestar can't write to the game's folder (it is read-only, or belongs to another user).");
    }
    Ok(p)
}

/// `/`, a top-level folder, or the home folder itself.
fn broad(p: &Path) -> bool {
    let depth = p.components().filter(|c| matches!(c, Component::Normal(_))).count();
    depth < 2 || dirs::home_dir().is_some_and(|h| h == p)
}

/// Inside `…/drive_c/windows` (any case).
fn in_windows_dir(p: &Path) -> bool {
    let parts: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.windows(2).any(|w| w[0] == "drive_c" && w[1] == "windows")
}

/// What is at `target/rel` now: every folder on the way is a real folder or missing, and the
/// file itself is a plain file or missing. Ok(true) when a file is there. A name in the same
/// folder that differs only in case is a conflict: Wine would see the two as one file.
pub fn check_dest(target: &Path, rel: &Path) -> Result<bool, Error> {
    if !plain_rel(rel) {
        return Err(Error::Unsafe(rel.to_path_buf(), "it isn't a plain path inside the folder".into()));
    }
    let parts: Vec<_> = rel.components().collect();
    let mut p = target.to_path_buf();
    for (i, c) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        if let Some(other) = case_twin(&p, c.as_os_str()) {
            return Err(Error::Unsafe(
                rel.to_path_buf(),
                format!("the folder already has {}, the same name in other letters", other.display()),
            ));
        }
        p.push(c);
        match kind_of(&p) {
            Kind::Missing => return Ok(false),
            Kind::Dir if !last => {}
            Kind::File if last => return Ok(true),
            Kind::Dir => return Err(Error::Unsafe(rel.to_path_buf(), "a folder has that name".into())),
            Kind::File => return Err(Error::Unsafe(rel.to_path_buf(), "a file is where a folder should be".into())),
            Kind::Other => {
                return Err(Error::Unsafe(rel.to_path_buf(), "something other than a file is there (a link?)".into()));
            }
        }
    }
    Ok(false)
}

/// An entry of `dir` whose name equals `name` ignoring case but isn't `name`.
fn case_twin(dir: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    let want = name.to_string_lossy().to_lowercase();
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let n = e.file_name();
        (n != name && n.to_string_lossy().to_lowercase() == want).then(|| PathBuf::from(n))
    })
}
