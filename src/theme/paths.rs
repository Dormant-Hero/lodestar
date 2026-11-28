//! A theme's folder: where its files are, and which of them a theme may use. A `Theme` holds
//! one (`Theme::new`), and only `ThemeFolder::open` makes one.
//!
//! Opening lists the folder once into an index of its regular files, by relative path. A
//! theme can come from anyone (a clone keeps links with any target), so the walk skips hidden
//! entries, stops at `MAX_DEPTH` folder levels, `MAX_FILES` files and `MAX_ENTRIES` entries
//! looked at, never follows a linked folder, and takes a linked file only when it really is a
//! regular file inside the folder. A path a theme writes is then usable exactly when the index
//! holds it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Bindings whose value is a path Lodestar stored (a game's art, a collection's pictures,
/// console art), which may lie anywhere on the disk. A picture entry that is exactly one of
/// them is used as stored; any other text a theme writes is a path in its own folder.
const STORED_PATHS: [&str; 3] = ["art.", "collection.art.", "game.consoleart."];
const STORED_COLLECTION: [&str; 5] = ["cover", "hero", "logo", "icon", "banner"];

/// `entry` (a picture chain's, `video:` allowed in front) is exactly one stored-path binding,
/// with no other text and no filter.
pub fn is_stored_binding(entry: &str) -> bool {
    let e = entry.trim();
    let e = e.strip_prefix("video:").unwrap_or(e);
    let Some(name) = e.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else { return false };
    !name.contains(['{', '}', '|', ' '])
        && (STORED_PATHS.iter().any(|p| name.starts_with(p))
            || name.strip_prefix("collection.").is_some_and(|k| STORED_COLLECTION.contains(&k)))
}

/// Most folder levels the index goes into.
pub const MAX_DEPTH: usize = 32;
/// Most files the index holds (a theme package has at most as many).
pub const MAX_FILES: usize = 10_000;
/// Most entries the walk looks at, folders and hidden ones counted: a folder costs as much to
/// list as a file, and a folder holds no files at all (10,000 files at 31 levels each are up to
/// 310,000 folders, and a folder copied in has no bound of its own).
pub const MAX_ENTRIES: usize = 50_000;

#[derive(Debug, Default)]
pub struct ThemeFolder {
    path: PathBuf,
    files: BTreeSet<String>,
    /// Lower-cased path → the file's own spelling (a theme made where case doesn't count).
    folded: BTreeMap<String, String>,
    /// The folder holds more files than `MAX_FILES`, or more entries than the walk looks at;
    /// the ones past them are not in the index.
    truncated: bool,
}

impl ThemeFolder {
    pub fn open(dir: PathBuf) -> Arc<ThemeFolder> {
        let mut folder = ThemeFolder { path: dir, ..Default::default() };
        if let Ok(root) = folder.path.canonicalize() {
            let mut left = MAX_ENTRIES;
            folder.walk(&root, &root, 0, &mut left);
        }
        Arc::new(folder)
    }

    fn walk(&mut self, root: &Path, dir: &Path, depth: usize, left: &mut usize) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if *left == 0 {
                self.truncated = true;
                return;
            }
            *left -= 1;
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            let p = e.path();
            if kind.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    self.walk(root, &p, depth + 1, left);
                }
                continue;
            }
            let Some(rel) = p.strip_prefix(root).ok().and_then(Path::to_str) else { continue };
            if !regular_inside(root, &p, kind) {
                continue;
            }
            if !self.insert(rel) {
                return;
            }
        }
    }

    /// Add `rel` to the index; false when it is full.
    fn insert(&mut self, rel: &str) -> bool {
        if self.files.len() >= MAX_FILES {
            self.truncated = true;
            return false;
        }
        self.folded.insert(rel.to_lowercase(), rel.to_string());
        self.files.insert(rel.to_string());
        true
    }

    /// This folder's index with the files `rels` (relative, `/`-separated) added, each one taken
    /// only as the walk would take it: for the files the creator writes into the folder.
    pub fn with_files<'a>(&self, rels: impl IntoIterator<Item = &'a str>) -> Arc<ThemeFolder> {
        let mut f = ThemeFolder {
            path: self.path.clone(),
            files: self.files.clone(),
            folded: self.folded.clone(),
            truncated: self.truncated,
        };
        if let Ok(root) = self.path.canonicalize() {
            for rel in rels {
                let parts: Vec<&str> = rel.split('/').collect();
                let plain = parts.len() <= MAX_DEPTH
                    && parts.iter().all(|c| !c.is_empty() && !c.starts_with('.') && !c.contains('\\'));
                let p = root.join(rel);
                // No linked folder on the way, as the walk never follows one.
                let direct = p.parent().is_some_and(|d| d.canonicalize().is_ok_and(|real| real == d));
                let kind = std::fs::symlink_metadata(&p).map(|m| m.file_type());
                if plain && direct && kind.is_ok_and(|k| regular_inside(&root, &p, k)) && !f.insert(rel) {
                    break;
                }
            }
        }
        Arc::new(f)
    }

    /// The folder as it was given (a link the player made stays a link).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The regular file `rel` (relative, `/`-separated) is in the folder.
    pub fn has(&self, rel: &str) -> bool {
        self.files.contains(rel)
    }

    /// The folder has an entry named `rel` (relative, `/`-separated, as `has` takes it) that
    /// the index would not take: a link leading out of the folder, a hidden name, something
    /// that is no plain file. This is the one answer the index can't give from what it holds,
    /// and it asks the disk, so it is for the Check page to name such a file to its author.
    pub fn refuses(&self, rel: &str) -> bool {
        !self.has(rel) && std::fs::symlink_metadata(self.path.join(rel)).is_ok()
    }

    /// The file `rel` names when case is ignored, when that is another spelling.
    pub fn other_case(&self, rel: &str) -> Option<&str> {
        self.folded.get(&rel.to_lowercase()).map(String::as_str).filter(|f| *f != rel)
    }

    /// The folder holds more than the index takes: more files, or more entries than the walk
    /// looks at.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Every indexed file, in order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }
}

/// `p` (of file type `kind`, below `root`) is a regular file, or a link to one inside `root`.
fn regular_inside(root: &Path, p: &Path, kind: std::fs::FileType) -> bool {
    kind.is_file()
        || kind.is_symlink()
            && p.canonicalize().is_ok_and(|real| real.starts_with(root) && real.metadata().is_ok_and(|m| m.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{within, write_file};
    use std::os::unix::fs::symlink;

    #[test]
    fn the_index_holds_the_folders_own_regular_files() {
        let d = tempfile::tempdir().unwrap();
        let theme = d.path().join("theme");
        for f in ["theme.toml", "images/bg.png", "images/Logo.PNG", ".git/config", "images/.hidden.png"] {
            write_file(&theme.join(f), b"x");
        }
        write_file(&d.path().join("private/key.txt"), b"secret");
        symlink(d.path().join("private/key.txt"), theme.join("out.txt")).unwrap();
        symlink(theme.join("images/bg.png"), theme.join("same.png")).unwrap();
        symlink(d.path().join("private"), theme.join("linked")).unwrap();
        symlink("/dev/null", theme.join("device")).unwrap();
        nix_fifo(&theme.join("fifo"));
        let f = ThemeFolder::open(theme.clone());
        assert_eq!(f.files().collect::<Vec<_>>(), ["images/Logo.PNG", "images/bg.png", "same.png", "theme.toml"]);
        assert!(f.has("images/bg.png") && !f.has("out.txt") && !f.has("linked/key.txt"));
        assert_eq!((f.other_case("images/logo.png"), f.other_case("images/bg.png")), (Some("images/Logo.PNG"), None));
        // A theme folder that is itself a link (one the player made) is listed as its target.
        symlink(&theme, d.path().join("via-link")).unwrap();
        assert!(ThemeFolder::open(d.path().join("via-link")).has("images/bg.png"));
    }

    #[test]
    fn files_added_later_join_the_index_by_the_same_rules() {
        let d = tempfile::tempdir().unwrap();
        let theme = d.path().join("theme");
        write_file(&theme.join("theme.toml"), b"x");
        let f = ThemeFolder::open(theme.clone());
        write_file(&theme.join("images/new.png"), b"x");
        write_file(&d.path().join("private/key.txt"), b"secret");
        symlink(d.path().join("private/key.txt"), theme.join("out.txt")).unwrap();
        symlink(d.path().join("private"), theme.join("linked")).unwrap();
        write_file(&theme.join(".hidden/x.png"), b"x");
        let g = f.with_files([
            "images/new.png",
            "out.txt",
            "linked/key.txt",
            ".hidden/x.png",
            "../private/key.txt",
            "nope.png",
        ]);
        assert_eq!(g.files().collect::<Vec<_>>(), ["images/new.png", "theme.toml"]);
        assert!(!f.has("images/new.png"), "the old index stays as it was");
    }

    fn nix_fifo(p: &Path) {
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
    }

    #[test]
    fn only_one_whole_stored_binding_is_a_stored_path() {
        for e in [
            "{art.cover}",
            " {art.hero} ",
            "video:{art.video}",
            "{collection.hero}",
            "{collection.art.card}",
            "{game.consoleart.mark}",
        ] {
            assert!(is_stored_binding(e), "{e}");
        }
        for e in [
            "x{art.cover}",
            "{art.cover}.png",
            "{collection.name}",
            "{game.name}",
            "{art.cover | x}",
            "bg.png",
            "/abs.png",
            "",
        ] {
            assert!(!is_stored_binding(e), "{e}");
        }
    }

    #[test]
    fn the_walk_stops_at_its_limits_and_never_loops() {
        let d = tempfile::tempdir().unwrap();
        let many = d.path().join("many");
        std::fs::create_dir_all(&many).unwrap();
        for i in 0..=MAX_FILES {
            std::fs::write(many.join(format!("{i:05}.png")), b"").unwrap();
        }
        let f = within(5, move || ThemeFolder::open(many));
        assert!(f.truncated());
        assert_eq!(f.files().count(), MAX_FILES);
        // Folders count as the entries they are, so a folder tree of its own is bounded too.
        let dirs = d.path().join("dirs");
        write_file(&dirs.join("a.png"), b"");
        for i in 0..=MAX_ENTRIES {
            std::fs::create_dir(dirs.join(format!("{i:06}"))).unwrap();
        }
        let f = within(5, move || ThemeFolder::open(dirs));
        assert!(f.truncated());
        assert_eq!(f.files().count(), 0, "the walk stopped in the folders, before the file behind them");
        let deep = d.path().join("deep");
        let mut p = deep.clone();
        for i in 0..MAX_DEPTH + 1 {
            p = p.join(format!("d{i}"));
        }
        write_file(&p.join("x.png"), b"");
        write_file(&deep.join("d0/near.png"), b"");
        let f = ThemeFolder::open(deep.clone());
        assert_eq!(f.files().collect::<Vec<_>>(), ["d0/near.png"]);
        // A folder linking back to itself is never followed.
        let looped = d.path().join("loop");
        std::fs::create_dir_all(&looped).unwrap();
        symlink(&looped, looped.join("again")).unwrap();
        write_file(&looped.join("a.png"), b"");
        let f = within(5, move || ThemeFolder::open(looped));
        assert_eq!(f.files().collect::<Vec<_>>(), ["a.png"]);
    }
}
