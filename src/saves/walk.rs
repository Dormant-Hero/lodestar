//! Finding a game's save files on disk from a save-location pattern (Ludusavi's globs: `*`, `?`,
//! `[…]`, `**`), without ever following a symbolic link.
//!
//! A pattern is a folder Lodestar already resolved (`base`: the home folder, a prefix's
//! AppData …) and the manifest's remaining path parts. A matched folder is a save folder (a
//! *root*) with every file under it; matched files belong to the deepest folder the pattern names
//! without a glob. Files are given relative to their root. Links and anything that isn't a plain file or folder are skipped and listed, so
//! a link inside a save folder can never lead a backup (or a restore) somewhere else.

use super::emu::whole::NotWhole;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// More files than this under one game is not a save folder (a pattern that matched a whole
/// drive, say): the walk stops and says so.
pub const MAX_FILES: usize = 50_000;
/// `**` goes at most this deep.
const MAX_DEPTH: usize = 32;

/// A save-location pattern: `base` (already resolved, exists or not) and the path parts after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub base: PathBuf,
    pub rest: Vec<String>,
    /// Names compare without case (Windows games in a Wine prefix).
    pub ci: bool,
}

impl Pattern {
    pub fn new(base: impl Into<PathBuf>, rest: &str, ci: bool) -> Pattern {
        let rest = rest.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").map(str::to_string).collect();
        Pattern { base: base.into(), rest, ci }
    }
}

impl Pattern {
    /// `path` below [`Pattern::base`] (its names compared as the pattern's are); None elsewhere.
    fn below(&self, path: &Path) -> Option<PathBuf> {
        if !self.ci {
            return path.strip_prefix(&self.base).ok().map(Path::to_path_buf);
        }
        let want: Vec<String> =
            self.base.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
        let have: Vec<_> = path.components().collect();
        let same = have.len() >= want.len()
            && have.iter().zip(&want).all(|(c, w)| c.as_os_str().to_string_lossy().to_lowercase() == *w);
        same.then(|| have[want.len()..].iter().collect())
    }

    /// Whether the pattern names `file`, or a folder it is in: the whole pattern, not only its
    /// first parts as for [`Pattern::holds`].
    pub fn takes(&self, file: &Path) -> bool {
        fn go(rest: &[String], parts: &[String], ci: bool) -> bool {
            match rest.split_first() {
                None => true,
                Some((p, after)) if p == "**" => (0..=parts.len()).any(|i| go(after, &parts[i..], ci)),
                Some((p, after)) => {
                    parts.split_first().is_some_and(|(n, more)| glob_match(p, n, ci) && go(after, more, ci))
                }
            }
        }
        let Some(rel) = self.below(file).filter(|_| !self.rest.is_empty()) else { return false };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        !parts.is_empty() && go(&self.rest, &parts, self.ci)
    }

    /// Whether `dir` is in a folder this pattern names, or around one.
    pub fn meets(&self, dir: &Path) -> bool {
        if self.base.starts_with(dir) {
            return true;
        }
        let Some(rel) = self.below(dir) else { return false };
        for (i, part) in rel.iter().enumerate() {
            match self.rest.get(i) {
                None => return true,
                Some(p) if p == "**" => return true,
                Some(p) if glob_match(p, &part.to_string_lossy(), self.ci) => {}
                Some(_) => return false,
            }
        }
        true
    }

    /// Whether `root` is a folder this pattern can give as a save folder: below `base`, each part
    /// after it matching the pattern's part there (a `**` matches the rest).
    pub fn holds(&self, root: &Path) -> bool {
        let Some(rel) = self.below(root) else { return false };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if parts.is_empty() {
            return false;
        }
        for (i, part) in parts.iter().enumerate() {
            match self.rest.get(i) {
                Some(p) if p == "**" => return true,
                Some(p) if glob_match(p, part, self.ci) => {}
                _ => return false,
            }
        }
        true
    }
}

/// What a walk found: plain files under their roots, and what it skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Root folder → files relative to it.
    pub roots: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Links and special files met (never followed or read).
    pub skipped: Vec<PathBuf>,
    /// Folders that couldn't be read, or lie too deep: what is in them isn't in `roots`.
    pub unread: Vec<PathBuf>,
    /// … that are only backed up whole, and why they aren't (in `unread` too).
    pub not_whole: Vec<(PathBuf, NotWhole)>,
    /// Folders among `roots` that are backed up whole.
    pub whole: Vec<super::archive::Whole>,
    /// Files of an emulated game that the last check (`emu::guard`) refused.
    pub refused: usize,
    /// The walk stopped at [`MAX_FILES`].
    pub too_many: bool,
    /// Never walked, nor counted: the folders the player left out, Lodestar's own.
    pub skip: Vec<PathBuf>,
    /// The files counted against [`MAX_FILES`]: each once, also when two roots overlap (a list's
    /// folder and a folder inside it), before [`Found::merge_nested`] folds them together.
    pub counted: usize,
}

/// A folder that isn't backed up as it can't be read, or for `why`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    pub at: PathBuf,
    pub why: Option<NotWhole>,
    /// Saves in it that Lodestar knows by itself are backed up all the same.
    pub but: bool,
}

impl Found {
    /// The folders that can't be read, or be backed up whole.
    pub fn left(&self) -> Vec<Unread> {
        let why = |p: &PathBuf| self.not_whole.iter().find(|(d, _)| d == p).map(|(_, w)| w.clone());
        let but = |p: &PathBuf| self.whole.iter().any(|w| w.dir.starts_with(p));
        self.unread.iter().map(|p| Unread { at: p.clone(), why: why(p), but: but(p) }).collect()
    }

    pub fn file_count(&self) -> usize {
        self.roots.values().map(BTreeSet::len).sum()
    }

    /// Fold roots that sit inside another root into it (their files keep their place). A root
    /// `apart` says is a shared folder (the home folder's `.config` holding one game's file) takes
    /// no other root in: it only gives up the files the inner root has too.
    pub fn merge_nested(&mut self, apart: impl Fn(&Path) -> bool) {
        let keys: Vec<PathBuf> = self.roots.keys().cloned().collect();
        for k in &keys {
            let outer =
                keys.iter().filter(|o| *o != k && k.starts_with(o) && !apart(o)).min_by_key(|o| o.components().count());
            let inner = self.roots.get(k).cloned().unwrap_or_default();
            for o in keys.iter().filter(|o| *o != k && k.starts_with(o) && apart(o)) {
                let sub = k.strip_prefix(o).unwrap_or(Path::new("")).to_path_buf();
                if let Some(files) = self.roots.get_mut(o) {
                    files.retain(|f| f.strip_prefix(&sub).map_or(true, |rest| !inner.contains(rest)));
                }
            }
            if let Some(outer) = outer {
                let inner = self.roots.remove(k).unwrap_or_default();
                let sub = k.strip_prefix(outer).unwrap_or(Path::new("")).to_path_buf();
                let dst = self.roots.entry(outer.clone()).or_default();
                for f in inner {
                    dst.insert(sub.join(f));
                }
            }
        }
    }

    fn skips(&self, p: &Path) -> bool {
        self.skip.iter().any(|s| p.starts_with(s))
    }

    fn cant_read(&mut self, dir: &Path) {
        if !self.skips(dir) && !self.unread.iter().any(|d| d == dir) {
            self.unread.push(dir.to_path_buf());
        }
    }

    fn add(&mut self, root: &Path, rel: PathBuf) -> bool {
        if self.skips(&root.join(&rel)) {
            return true;
        }
        // Found already, under this root or one it overlaps: not counted again.
        let file = root.join(&rel);
        let again = self.roots.iter().any(|(r, fs)| file.strip_prefix(r).is_ok_and(|x| fs.contains(x)));
        if !again {
            if self.counted >= MAX_FILES {
                self.too_many = true;
                return false;
            }
            self.counted += 1;
        }
        self.roots.entry(root.to_path_buf()).or_default().insert(rel);
        true
    }
}

/// What is at `p`, never following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// A link, a device, a socket …
    Other,
    Missing,
}

/// `p` can't be looked at, as the folder it is in may not be read.
fn denied(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

pub fn kind_of(p: &Path) -> Kind {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_file() => Kind::File,
        Ok(m) if m.file_type().is_dir() => Kind::Dir,
        Ok(_) => Kind::Other,
        Err(_) => Kind::Missing,
    }
}

/// Every match of `pat` into `out`. A whole-folder match of one of `broad` (the home folder, a
/// prefix's AppData …: a manifest path that names only a placeholder) is skipped: it isn't a
/// save folder.
pub fn walk(pat: &Pattern, broad: &[PathBuf], out: &mut Found) {
    let Some(first_glob) = pat.rest.iter().position(|p| has_glob(p)) else {
        // Only names: the path itself, a file or a folder.
        let Some(p) = resolve_literal(&pat.base, &pat.rest, pat.ci, out) else { return };
        if out.skips(&p) {
            return;
        }
        match kind_of(&p) {
            Kind::File => {
                if let (Some(dir), Some(name)) = (p.parent(), p.file_name()) {
                    out.add(dir, PathBuf::from(name));
                }
            }
            Kind::Dir if broad.contains(&p) => log::debug!("save path names a whole folder: {p:?}"),
            Kind::Dir => all_files(&p, &p, Path::new(""), 0, out),
            Kind::Other => out.skipped.push(p),
            Kind::Missing => {}
        }
        return;
    };
    let Some(root) = resolve_literal(&pat.base, &pat.rest[..first_glob], pat.ci, out) else { return };
    if kind_of(&root) != Kind::Dir || out.skips(&root) {
        return;
    }
    let rest = &pat.rest[first_glob..];
    walk_parts(&root, &root, PathBuf::new(), rest, pat.ci, broad, 0, out);
}

/// `base` joined with names (no globs), each looked up without case when `ci`. None when one
/// isn't there, or is a link (listed in `skipped`).
fn resolve_literal(base: &Path, parts: &[String], ci: bool, out: &mut Found) -> Option<PathBuf> {
    let mut p = base.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        if part == ".." {
            return None;
        }
        let exact = p.join(part);
        let next = match kind_of(&exact) {
            Kind::Missing if denied(&exact) => {
                out.cant_read(&p);
                return None;
            }
            Kind::Missing if ci => find_ci(&p, part)?,
            Kind::Missing => return None,
            _ => exact,
        };
        let last = i + 1 == parts.len();
        match kind_of(&next) {
            Kind::Dir => {}
            Kind::File if last => {}
            Kind::Other => {
                out.skipped.push(next);
                return None;
            }
            _ => return None,
        }
        p = next;
    }
    Some(p)
}

/// The entry of `dir` named `name` in any case.
pub(crate) fn find_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_lowercase();
    let rd = std::fs::read_dir(dir).ok()?;
    let mut hits: Vec<PathBuf> =
        rd.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase() == want).map(|e| e.path()).collect();
    hits.sort();
    hits.into_iter().next()
}

#[allow(clippy::too_many_arguments)]
fn walk_parts(
    root: &Path,
    dir: &Path,
    rel: PathBuf,
    rest: &[String],
    ci: bool,
    broad: &[PathBuf],
    depth: usize,
    out: &mut Found,
) {
    // (What can't be read in the home folder, AppData … needn't be the game's.)
    let its = !broad.iter().any(|b| b == root);
    if out.too_many || depth > MAX_DEPTH {
        if its && !out.too_many {
            out.cant_read(dir);
        }
        return;
    }
    let in_it = |out: &mut Found| {
        let before = out.unread.len();
        let v = entries(dir, out);
        if !its {
            out.unread.truncate(before);
        }
        v
    };
    let Some((part, after)) = rest.split_first() else {
        // Matched: a folder means all of it, and is a save folder of its own.
        match kind_of(dir) {
            Kind::Dir if broad.iter().any(|b| b == dir) => {}
            Kind::Dir => all_files(dir, dir, Path::new(""), 0, out),
            Kind::File => {
                out.add(root, rel);
            }
            _ => {}
        }
        return;
    };
    if part == ".." {
        return;
    }
    if part == "**" {
        // Zero folders …
        walk_parts(root, dir, rel.clone(), after, ci, broad, depth + 1, out);
        if after.is_empty() {
            // A trailing `**` is the whole folder, which the line above took (or refused).
            return;
        }
        // … or one more, and still `**`.
        for (name, path) in in_it(out) {
            if kind_of(&path) == Kind::Dir {
                walk_parts(root, &path, rel.join(&name), rest, ci, broad, depth + 1, out);
            }
        }
        return;
    }
    if part == "*" && after.is_empty() && broad.iter().any(|b| b == dir) {
        // Everything in a placeholder's folder is that whole folder.
        return;
    }
    for (name, path) in in_it(out) {
        if glob_match(part, &name.to_string_lossy(), ci) {
            match kind_of(&path) {
                Kind::Dir => walk_parts(root, &path, rel.join(&name), after, ci, broad, depth + 1, out),
                Kind::File if after.is_empty() || after.iter().all(|a| a == "**") => {
                    out.add(root, rel.join(&name));
                }
                _ => {}
            }
        }
    }
}

/// A folder's plain entries (sorted); links and special files go to `skipped`.
fn entries(dir: &Path, out: &mut Found) -> Vec<(std::ffi::OsString, PathBuf)> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                out.cant_read(dir);
            }
            return vec![];
        }
    };
    let mut v = vec![];
    for e in rd {
        let Ok(e) = e else {
            out.cant_read(dir);
            continue;
        };
        let path = e.path();
        if out.skips(&path) || super::restore::is_stage(&e.file_name()) {
            continue;
        }
        match kind_of(&path) {
            Kind::File | Kind::Dir => v.push((e.file_name(), path)),
            Kind::Other => out.skipped.push(path),
            Kind::Missing if denied(&path) => out.cant_read(dir),
            Kind::Missing => {}
        }
    }
    v.sort();
    v
}

/// Every plain file under `dir` into `root`'s list (`rel` = `dir` relative to `root`).
fn all_files(root: &Path, dir: &Path, rel: &Path, depth: usize, out: &mut Found) {
    if out.too_many {
        return;
    }
    if depth > MAX_DEPTH {
        out.cant_read(dir);
        return;
    }
    for (name, path) in entries(dir, out) {
        match kind_of(&path) {
            Kind::Dir => all_files(root, &path, &rel.join(&name), depth + 1, out),
            Kind::File if !out.add(root, rel.join(&name)) => return,
            _ => {}
        }
    }
}

/// The part has a glob character (`*`, `?`, `[`).
pub fn has_glob(part: &str) -> bool {
    part.contains(['*', '?', '['])
}

/// One path part against a glob part: `*` any run, `?` one character, `[abc]` / `[!abc]` /
/// `[a-z]` one of a set (`[[]` is a literal `[`).
pub fn glob_match(pat: &str, name: &str, ci: bool) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = if ci {
        (pat.to_lowercase().chars().collect(), name.to_lowercase().chars().collect())
    } else {
        (pat.chars().collect(), name.chars().collect())
    };
    matches(&p, &n)
}

fn matches(p: &[char], n: &[char]) -> bool {
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() {
            match p[pi] {
                '*' => {
                    star = Some((pi, ni));
                    pi += 1;
                    continue;
                }
                '?' => {
                    pi += 1;
                    ni += 1;
                    continue;
                }
                '[' => {
                    if let Some((hit, len)) = class(&p[pi..], n[ni]) {
                        if hit {
                            pi += len;
                            ni += 1;
                            continue;
                        }
                    } else if n[ni] == '[' {
                        // An unclosed `[` is itself.
                        pi += 1;
                        ni += 1;
                        continue;
                    }
                }
                c if c == n[ni] => {
                    pi += 1;
                    ni += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((sp, sn)) => {
                pi = sp + 1;
                ni = sn + 1;
                star = Some((sp, sn + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// A `[…]` class at the start of `p`: (does `c` match, the class's length). None = not closed.
fn class(p: &[char], c: char) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(p.get(i), Some('!') | Some('^'));
    if negate {
        i += 1;
    }
    let start = i;
    let mut hit = false;
    while i < p.len() {
        if p[i] == ']' && i > start {
            return Some((hit != negate, i + 1));
        }
        if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
            if p[i] <= c && c <= p[i + 2] {
                hit = true;
            }
            i += 3;
        } else {
            if p[i] == c {
                hit = true;
            }
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    fn rels(f: &Found, root: &Path) -> Vec<String> {
        f.roots.get(root).map(|s| s.iter().map(|p| p.to_string_lossy().into_owned()).collect()).unwrap_or_default()
    }

    /// What an interrupted restore left in a save folder isn't one of the saves.
    #[test]
    fn a_restores_own_folder_is_no_save() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("saves");
        for f in ["a.sav", "sub/b.sav", ".lodestar-restore-1-2/0.old", "sub/.lodestar-restore-1-2/1"] {
            touch(&root.join(f));
        }
        let mut f = Found::default();
        walk(&Pattern::new(dir.path(), "saves", false), &[], &mut f);
        assert_eq!(rels(&f, &root), ["a.sav", "sub/b.sav"]);
    }

    #[test]
    fn globs() {
        assert!(glob_match("*.sav", "slot1.sav", false));
        assert!(!glob_match("*.sav", "slot1.sav.bak", false));
        assert!(glob_match("slot?.sav", "slot1.sav", false));
        assert!(glob_match("SLOT*", "slot1.sav", true));
        assert!(!glob_match("SLOT*", "slot1.sav", false));
        assert!(glob_match("[abc]x", "bx", false));
        assert!(!glob_match("[!abc]x", "bx", false));
        assert!(glob_match("[0-9].dat", "7.dat", false));
        assert!(glob_match("[[]1]", "[1]", false));
        assert!(glob_match("*", ".hidden", false));
        assert!(glob_match("a*b*c", "aXXbYYc", false));
        assert!(!glob_match("a*b*c", "aXXbYY", false));
    }

    #[test]
    fn a_pattern_takes_only_what_it_names_in_full() {
        let takes = |rest: &str, file: &str| Pattern::new("/g", rest, true).takes(Path::new(file));
        assert!(takes("Saves", "/g/saves/a/b.sav") && takes("a/b.sav", "/g/A/b.sav"));
        assert!(takes("*/s*", "/g/x/slot.sav") && takes("**/x.sav", "/g/a/b/x.sav") && takes("a/**", "/g/a/b/c"));
        assert!(!takes("a/b", "/g/a/x") && !takes("a/b", "/g/a") && !takes("*.sav", "/g/x.txt"));
        assert!(!takes("a", "/h/a/x") && !takes("", "/g/a"));
    }

    #[test]
    fn folder_match_takes_everything_under_it() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("share/Game");
        touch(&game.join("save1.dat"));
        touch(&game.join("sub/save2.dat"));
        let mut f = Found::default();
        walk(&Pattern::new(t.path(), "share/Game", false), &[], &mut f);
        assert_eq!(rels(&f, &game), ["save1.dat", "sub/save2.dat"]);
    }

    #[test]
    fn globs_root_at_the_deepest_plain_folder() {
        let t = tempfile::tempdir().unwrap();
        let sg = t.path().join("XV83/Saved/SaveGames");
        touch(&sg.join("a/1.sav"));
        touch(&sg.join("2.sav"));
        touch(&sg.join("notes.txt"));
        let mut f = Found::default();
        walk(&Pattern::new(t.path(), "XV83/Saved/SaveGames/**/*.sav", false), &[], &mut f);
        assert_eq!(rels(&f, &sg), ["2.sav", "a/1.sav"]);
    }

    #[test]
    fn a_single_file_roots_at_its_folder() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("cfg/game.ini"));
        touch(&t.path().join("cfg/other.ini"));
        let mut f = Found::default();
        walk(&Pattern::new(t.path(), "cfg/game.ini", false), &[], &mut f);
        assert_eq!(rels(&f, &t.path().join("cfg")), ["game.ini"]);
    }

    #[test]
    fn case_is_ignored_only_when_asked() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("AppData/Roaming/MyGame/s.sav"));
        let mut f = Found::default();
        walk(&Pattern::new(t.path(), "appdata/roaming/mygame", false), &[], &mut f);
        assert!(f.roots.is_empty());
        walk(&Pattern::new(t.path(), "appdata/roaming/mygame", true), &[], &mut f);
        assert_eq!(rels(&f, &t.path().join("AppData/Roaming/MyGame")), ["s.sav"]);
    }

    #[test]
    fn links_are_never_followed() {
        let t = tempfile::tempdir().unwrap();
        let outside = t.path().join("outside");
        touch(&outside.join("secret.txt"));
        let game = t.path().join("Game");
        touch(&game.join("save.dat"));
        std::os::unix::fs::symlink(&outside, game.join("link-dir")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), game.join("link-file")).unwrap();
        // A link as the save folder itself.
        std::os::unix::fs::symlink(&outside, t.path().join("Linked")).unwrap();
        let mut f = Found::default();
        walk(&Pattern::new(t.path(), "Game", false), &[], &mut f);
        walk(&Pattern::new(t.path(), "Game/**/*", false), &[], &mut f);
        walk(&Pattern::new(t.path(), "Linked", false), &[], &mut f);
        walk(&Pattern::new(t.path(), "Linked/*.txt", false), &[], &mut f);
        assert_eq!(rels(&f, &game), ["save.dat"]);
        assert_eq!(f.roots.len(), 1);
        assert!(f.skipped.contains(&game.join("link-dir")));
        assert!(f.skipped.contains(&game.join("link-file")));
        assert!(f.skipped.contains(&t.path().join("Linked")));
    }

    #[test]
    fn whole_placeholder_folders_and_dotdot_are_refused() {
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("docs/a.txt"));
        touch(&t.path().join("x/y.sav"));
        let mut f = Found::default();
        walk(&Pattern::new(t.path().join("docs"), "", false), &[t.path().join("docs")], &mut f);
        walk(&Pattern::new(t.path().join("docs"), "*", false), &[t.path().join("docs")], &mut f);
        walk(&Pattern::new(t.path().join("docs"), "**", false), &[t.path().join("docs")], &mut f);
        assert!(f.roots.is_empty(), "a placeholder's whole folder is never a save folder");
        walk(&Pattern::new(t.path().join("docs"), "*.txt", false), &[t.path().join("docs")], &mut f);
        assert_eq!(rels(&f, &t.path().join("docs")), ["a.txt"], "a file inside is fine");
        let mut g = Found::default();
        walk(&Pattern::new(t.path().join("docs"), "../x/y.sav", false), &[], &mut g);
        assert!(g.roots.is_empty());
    }

    #[test]
    fn nested_roots_fold_into_the_outer_one() {
        let mut f = Found::default();
        f.add(Path::new("/a"), "1".into());
        f.add(Path::new("/a/b/c"), "2".into());
        f.add(Path::new("/z"), "3".into());
        f.merge_nested(|_| false);
        // A shared root takes nothing in and gives up only what the inner root holds too.
        let mut s = Found::default();
        s.roots.insert(
            "/h/.config".into(),
            ["Game/settings.ini", "Game/a.sav", "x.cfg"].iter().map(PathBuf::from).collect(),
        );
        s.roots.insert("/h/.config/Game".into(), [PathBuf::from("a.sav")].into());
        s.merge_nested(|r| r == Path::new("/h/.config"));
        assert_eq!(
            s.roots[Path::new("/h/.config")],
            ["Game/settings.ini", "x.cfg"].iter().map(PathBuf::from).collect()
        );
        assert_eq!(s.roots[Path::new("/h/.config/Game")], [PathBuf::from("a.sav")].into());
        assert_eq!(f.roots.len(), 2);
        assert!(f.roots[Path::new("/a")].contains(Path::new("b/c/2")));
    }

    #[test]
    fn stops_at_too_many_files() {
        let mut f = Found::default();
        for i in 0..MAX_FILES + 5 {
            f.add(Path::new("/r"), PathBuf::from(i.to_string()));
        }
        assert!(f.too_many);
        assert_eq!(f.file_count(), MAX_FILES);
    }

    /// A list's folder and a folder inside it: their files are counted once against the limit.
    #[test]
    fn files_two_roots_share_count_once() {
        let mut f = Found::default();
        let n = MAX_FILES * 3 / 5;
        for i in 0..n {
            assert!(f.add(Path::new("/r"), PathBuf::from(format!("saves/{i}"))));
        }
        for i in 0..n {
            assert!(f.add(Path::new("/r/saves"), PathBuf::from(i.to_string())));
        }
        assert!(f.add(Path::new("/r"), PathBuf::from("saves/0")), "the same file again");
        assert!(!f.too_many);
        assert_eq!(f.counted, n);
        f.merge_nested(|_| false);
        assert_eq!(f.file_count(), n);
        // New files still stop at the limit.
        for i in 0..MAX_FILES {
            f.add(Path::new("/r"), PathBuf::from(format!("more/{i}")));
        }
        assert!(f.too_many);
        assert_eq!(f.counted, MAX_FILES);
    }
}
