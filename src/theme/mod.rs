//! Themes: format (`model`), built-in themes (`builtin`), font registration (`fonts`), box
//! layout (`layout`), controller-mode renderer (`render`), the theme lists (`catalog`),
//! Lodestar's console artwork (`console_art`) and the Playnite theme importer (`playnite`).

pub mod builtin;
pub mod catalog;
pub mod console_art;
pub mod fill;
pub mod folders;
pub mod fonts;
pub mod identities;
mod layout;
pub mod model;
pub mod parts;
pub mod paths;
pub mod playnite;
pub mod render;
pub mod worker;

pub use model::*;

use paths::ThemeFolder;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A theme folder name from a theme's name: lower-case, `[a-z0-9-_]`, no leading dot; never empty.
pub fn sanitize_key(name: &str) -> String {
    let mut s = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            s.push(ch.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_matches('-').to_string();
    let s: String = s.chars().take(64).collect();
    if s.is_empty() { "theme".into() } else { s }
}

/// A loaded theme.
#[derive(Clone, Debug)]
pub struct Theme {
    /// Name used in config (`desktop_theme`, `controller.theme`). For user themes this is the
    /// directory name; for built-ins the built-in's name.
    pub key: String,
    pub file: ThemeFile,
    /// None for built-ins (their assets are embedded).
    folder: Option<Arc<ThemeFolder>>,
    /// `file.collection_art` as files of the folder.
    own_art: BTreeMap<String, console_art::OwnArt>,
    /// `file.backdrop` as drawing uses it.
    backdrop: model::backdrop::Orders,
}

impl Theme {
    pub fn new(key: impl Into<String>, file: ThemeFile, folder: Option<Arc<ThemeFolder>>) -> Theme {
        let backdrop = file.backdrop.orders();
        let mut t = Theme { key: key.into(), file, folder, own_art: BTreeMap::new(), backdrop };
        t.own_art = console_art::own_art(&t);
        t
    }

    /// What the theme calls the game's background (`{game.backdrop}`).
    pub fn backdrop(&self) -> &model::backdrop::Orders {
        &self.backdrop
    }

    /// The theme's own console pictures (`[collection_art]`) that are files of its folder.
    pub fn own_art(&self) -> &BTreeMap<String, console_art::OwnArt> {
        &self.own_art
    }

    /// Its folder; None for a built-in.
    pub fn dir(&self) -> Option<&Path> {
        self.folder.as_deref().map(ThemeFolder::path)
    }

    pub fn folder(&self) -> Option<&Arc<ThemeFolder>> {
        self.folder.as_ref()
    }

    /// Resolve a path the theme wrote ("art/bg.png", "./_inc/x.svg") to a file of its folder:
    /// None unless the folder's index holds it, so a path that would lead out (absolute, `~`,
    /// `..`, a backslash, a link) never resolves. Built-ins have no files.
    pub fn resolve(&self, p: &str) -> Option<PathBuf> {
        let p = p.trim();
        let rel = p.strip_prefix("./").unwrap_or(p);
        let folder = self.folder.as_deref()?;
        folder.has(rel).then(|| folder.path().join(rel))
    }

    /// The file `p` names, or every file below the folder `p` names, as `resolve` takes them.
    pub fn resolve_all(&self, p: &str) -> Vec<PathBuf> {
        let Some(folder) = self.folder.as_deref() else { return vec![] };
        let p = p.trim();
        let rel = p.strip_prefix("./").unwrap_or(p).trim_end_matches('/');
        if folder.has(rel) {
            return vec![folder.path().join(rel)];
        }
        let under = format!("{rel}/");
        folder.files().filter(|f| f.starts_with(&under)).map(|f| folder.path().join(f)).collect()
    }
}

#[derive(Clone, Debug)]
pub struct ThemeInfo {
    pub key: String,
    pub meta: ThemeMeta,
    /// None = built-in.
    pub dir: Option<PathBuf>,
    /// What Lodestar keeps per theme is keyed by this (identities.rs): the player's choices
    /// for it (`ControllerConfig::theme_choices`). The stored theme choice keeps it beside the
    /// folder key, so the theme is still found after its folder is renamed; the key decides
    /// when both name a theme, because a folder key is itself a valid id (`find_selected`).
    pub identity: String,
    /// Lodestar's importer made the folder (its options can be rebuilt).
    pub imported: bool,
    /// Why the theme didn't get the identity it claims (another folder holds it).
    pub identity_note: Option<String>,
}

pub struct ThemeManager {
    themes_dir: PathBuf,
    infos: Vec<ThemeInfo>,
    /// Folders in the themes folder that look like themes but can't be read, with the reason.
    unreadable: Vec<folders::Unreadable>,
    /// The identity record was damaged and has been rebuilt (Add-ons says so once).
    pub identities_rebuilt: bool,
    /// Keys of listed themes whose last load failed (a broken theme.toml), so the pickers
    /// can show the theme drawn in their place. A later load that works takes one off.
    failed: Mutex<HashSet<String>>,
}

impl ThemeManager {
    pub fn new(themes_dir: PathBuf) -> ThemeManager {
        let mut m = ThemeManager {
            themes_dir,
            infos: vec![],
            unreadable: vec![],
            identities_rebuilt: false,
            failed: Mutex::default(),
        };
        m.refresh();
        m
    }

    pub fn themes_dir(&self) -> &Path {
        &self.themes_dir
    }

    /// Re-discover built-in and user themes (folders.rs). Only each theme's `[theme]` table is
    /// read here; the rest is read when the theme is loaded.
    pub fn refresh(&mut self) {
        let mut infos: Vec<ThemeInfo> = builtin::all()
            .into_iter()
            .map(|(key, file)| ThemeInfo {
                identity: ident::builtin_identity(key),
                key: key.to_string(),
                meta: file.theme,
                dir: None,
                imported: false,
                identity_note: None,
            })
            .collect();
        let (found, unreadable) = match folders::scan(&self.themes_dir) {
            Ok(both) => both,
            // No themes folder yet, or not any more: nothing is installed, and nothing is
            // decided. A folder that has gone away with its themes in it looks like none at all,
            // so an older install's first run waits for a listing that has the folder (a new
            // install's record was written at start).
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.infos = infos;
                self.unreadable = vec![];
                return;
            }
            // The folder is there and couldn't be listed, so nothing is known about the themes
            // in it. The identities are not decided again and the record is left exactly as it
            // is, so no theme loses its identity or its import grant while the folder is away.
            Err(e) => {
                log::warn!("listing {}: {e}", self.themes_dir.display());
                self.infos = infos;
                self.unreadable = vec![folders::Unreadable {
                    key: None,
                    name: self.themes_dir.display().to_string(),
                    reason: format!(
                        "this folder can't be read ({e}); the themes in it and their settings are untouched"
                    ),
                }];
                return;
            }
        };
        // A themes folder that is an unmounted mount point lists as an empty folder, which no
        // listing can tell from one whose themes were all deleted, so their identities go.
        let mut assigned = identities::assign_scanned(&self.themes_dir, &found, &unreadable);
        self.identities_rebuilt |= assigned.rebuilt;
        let mut user: Vec<ThemeInfo> = found
            .into_iter()
            .map(|f| {
                let d = assigned.by_key.remove(&f.key);
                ThemeInfo {
                    identity: d.as_ref().map_or_else(|| ident::folder_identity(&f.key), |d| d.identity.clone()),
                    imported: d.as_ref().is_some_and(|d| d.imported),
                    identity_note: d.and_then(|d| d.note),
                    key: f.key,
                    meta: f.meta,
                    dir: Some(f.dir),
                }
            })
            .collect();
        user.sort_by_key(|i| i.meta.name.to_lowercase());
        infos.extend(user);
        self.infos = infos;
        self.unreadable = unreadable;
    }

    /// Make the themes folder when it isn't there, and list it (Add-ons → Open the themes
    /// folder; `identities::make_themes_folder`).
    pub fn create_folder(&mut self) -> std::io::Result<()> {
        identities::make_themes_folder(&self.themes_dir)?;
        self.refresh();
        Ok(())
    }

    pub fn list(&self) -> &[ThemeInfo] {
        &self.infos
    }

    /// Theme folders that can't be read, with the reason (Add-ons lists them with Remove).
    pub fn unreadable(&self) -> &[folders::Unreadable] {
        &self.unreadable
    }

    /// The installed theme a saved key names, found as `load_checked` finds it: the key
    /// itself, a built-in's older name, the key in other case, or the theme's name.
    pub fn find(&self, key: &str) -> Option<&ThemeInfo> {
        let key = builtin::current_key(key.trim());
        self.infos
            .iter()
            .find(|i| i.key == key)
            .or_else(|| self.infos.iter().find(|i| i.key.eq_ignore_ascii_case(key)))
            .or_else(|| self.infos.iter().find(|i| i.meta.name.trim().eq_ignore_ascii_case(key)))
    }

    /// The installed theme a saved choice names: the one its key names, as `find` finds it,
    /// else the one holding the identity saved with it (`id`: its folder was renamed). A key
    /// that names a theme wins over an id that names another, as an older Lodestar, which
    /// reads only the key, shows that theme too.
    pub fn find_selected(&self, key: &str, id: &str) -> Option<&ThemeInfo> {
        self.find(key).or_else(|| self.infos.iter().find(|i| !id.is_empty() && i.identity == id))
    }

    /// Listed theme `key` couldn't be loaded the last time it was tried.
    pub fn failed_to_load(&self, key: &str) -> bool {
        self.failed.lock().is_ok_and(|f| f.contains(key))
    }

    /// Remember whether listed theme `key` loaded the last time it was tried.
    pub(crate) fn note_load(&self, key: &str, ok: bool) {
        if let Ok(mut f) = self.failed.lock() {
            if ok {
                f.remove(key);
            } else {
                f.insert(key.to_string());
            }
        }
    }

    /// Load a theme by key. Never fails: unknown/broken themes fall back to the default built-in.
    /// For tests: the app reads user themes on the theme worker (`worker`).
    #[cfg(test)]
    pub fn load(&self, key: &str) -> Arc<Theme> {
        self.load_checked(key).0
    }

    /// `load_checked` with the theme's colour scheme `scheme` applied (when it has it).
    pub fn load_with_scheme(&self, key: &str, scheme: Option<&str>) -> (Arc<Theme>, Option<String>) {
        let (t, problem) = self.load_checked(key);
        (with_scheme(t, scheme), problem)
    }

    /// Like `load`, plus a message for the user when `key` couldn't be used and the default
    /// built-in was loaded instead ("Theme “x” not found, using Lodestar"). An empty key quietly
    /// means the default. Keys match case-insensitively when there is no exact match (config
    /// files say `theme = "shelf"` for the built-in "Shelf").
    ///
    /// A theme's own `[theme] id` is never matched here: config holds folder keys, a folder
    /// key is itself a valid id, and a theme folder can come from anyone.
    pub fn load_checked(&self, key: &str) -> (Arc<Theme>, Option<String>) {
        let key = builtin::current_key(key.trim());
        let problem = match self.load_listed(key) {
            Ok(theme) => return (theme, None),
            Err(problem) => problem,
        };
        let theme = default_theme(None);
        let k = &theme.key;
        let problem = problem.filter(|_| !k.eq_ignore_ascii_case(key)).map(|p| format!("{p}, using {k}"));
        if let Some(p) = &problem {
            log::warn!("{p}");
        }
        (theme, problem)
    }

    /// Listed theme `key` (already trimmed and renamed), or why not: None for an empty key.
    fn load_listed(&self, key: &str) -> Result<Arc<Theme>, Option<String>> {
        let mut problem = if key.is_empty() { None } else { Some(format!("Theme “{key}” not found")) };
        if let Some(info) = self.find(key) {
            let loaded = load_info(info, None);
            if info.dir.is_some() {
                self.note_load(&info.key, loaded.is_ok());
            }
            match loaded {
                Ok(theme) => return Ok(theme),
                Err(_) if info.dir.is_some() => problem = Some(format!("Theme “{key}” couldn't be loaded")),
                Err(_) => {}
            }
        }
        Err(problem)
    }
}

/// Lodestar's default built-in theme with colour scheme `scheme` (when it has it), drawn in
/// place of a theme that can't be loaded.
pub fn default_theme(scheme: Option<&str>) -> Arc<Theme> {
    let (k, file) = builtin::all().into_iter().next().expect("at least one built-in theme");
    with_scheme(Arc::new(Theme::new(k, file, None)), scheme)
}

/// Listed theme `info` with colour scheme `scheme` applied (when it has it): a user theme's
/// `theme.toml` read and its folder's files listed, a built-in from the model parsed at start.
/// Why not, for the log, when it can't be read.
pub fn load_info(info: &ThemeInfo, scheme: Option<&str>) -> Result<Arc<Theme>, String> {
    let Some(dir) = &info.dir else {
        let (k, file) = builtin::all()
            .into_iter()
            .find(|(k, _)| *k == info.key)
            .ok_or_else(|| format!("no built-in theme {}", info.key))?;
        return Ok(with_scheme(Arc::new(Theme::new(k, file, None)), scheme));
    };
    #[cfg(test)]
    FULL_LOADS.with(|n| n.set(n.get() + 1));
    match load::read_text(dir, "theme.toml", load::THEME_FILE_LIMIT).and_then(|t| ThemeFile::load(&t)) {
        Ok((file, notes)) => {
            log_notes(&info.key, &file, &notes);
            let folder = ThemeFolder::open(dir.clone());
            Ok(with_scheme(Arc::new(Theme::new(info.key.clone(), file, Some(folder))), scheme))
        }
        Err(e) => {
            log::warn!("loading theme {}: {e:#}", info.key);
            Err(format!("{e:#}"))
        }
    }
}

// A theme may be loaded on one thread and drawn on another.
const _: () = {
    fn send_sync<T: Send + Sync>() {}
    let _ = send_sync::<Theme>;
    let _ = send_sync::<ThemeInfo>;
};

#[cfg(test)]
thread_local! {
    static FULL_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many user themes this thread has read from their folders.
#[cfg(test)]
pub(crate) fn full_loads_here() -> usize {
    FULL_LOADS.with(|n| n.get())
}

/// Theme `t` with its colour scheme `scheme` applied, when it has it.
fn with_scheme(t: Arc<Theme>, scheme: Option<&str>) -> Arc<Theme> {
    match scheme.filter(|s| t.file.color_schemes.contains_key(*s)) {
        Some(s) => Arc::new(Theme::new(t.key.clone(), t.file.with_color_scheme(s), t.folder.clone())),
        None => t,
    }
}

/// One line for a theme that loaded with parts it can't use or notes for its author (the
/// creator's Check page lists them).
fn log_notes(key: &str, file: &ThemeFile, notes: &[Note]) {
    let mut unknown = 0;
    let views = [Some(&file.collections), Some(&file.games), file.details.as_ref(), file.home.as_ref()];
    for e in views.into_iter().flatten().flat_map(|v| &v.elements) {
        e.for_each_nested(&mut |x| unknown += usize::from(matches!(x, Element::Unknown { .. })));
    }
    let notes = model::notes::count(notes);
    if unknown + notes > 0 {
        log::warn!("theme {key}: {unknown} part(s) it can't use and {notes} note(s) on the creator's Check page");
    }
}

/// Move a freshly built theme folder `new` to `dest`, replacing what is there without a moment
/// where neither exists: the old folder is renamed aside first, put back if the move fails,
/// and deleted only once the new one is in place.
pub(crate) fn replace_dir(new: &Path, dest: &Path) -> std::io::Result<()> {
    if !dest.exists() {
        return std::fs::rename(new, dest);
    }
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("theme");
    let aside = dest.with_file_name(format!(
        ".{name}.old-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    ));
    std::fs::rename(dest, &aside)?;
    if let Err(e) = std::fs::rename(new, dest) {
        if let Err(back) = std::fs::rename(&aside, dest) {
            log::warn!("couldn't put {} back: {back}", dest.display());
        }
        return Err(e);
    }
    if let Err(e) = std::fs::remove_dir_all(&aside) {
        log::warn!("couldn't remove {}: {e}", aside.display());
    }
    Ok(())
}

/// A themes folder for a test, inside a temporary folder of its own as in a real data folder:
/// Lodestar keeps its identity record beside the themes folder (identities.rs), so a test that
/// used a bare temporary folder would share one record with every other test.
#[cfg(test)]
pub(crate) struct TempThemes {
    _root: tempfile::TempDir,
    dir: PathBuf,
}

#[cfg(test)]
impl TempThemes {
    pub(crate) fn new() -> TempThemes {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("themes");
        std::fs::create_dir(&dir).unwrap();
        TempThemes { _root: root, dir }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_theme_folder_keeps_the_old_one_when_the_move_fails() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("mytheme");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("theme.toml"), "old").unwrap();
        // The new folder is missing: the move fails and the earlier import is still there.
        assert!(replace_dir(&dir.path().join(".missing"), &dest).is_err());
        assert_eq!(std::fs::read_to_string(dest.join("theme.toml")).unwrap(), "old");
        // A real replacement swaps it and leaves nothing aside.
        let new = dir.path().join(".new");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("theme.toml"), "new").unwrap();
        replace_dir(&new, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("theme.toml")).unwrap(), "new");
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("mytheme")]);
        // Into an empty place.
        let fresh = dir.path().join(".fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        replace_dir(&fresh, &dir.path().join("other")).unwrap();
        assert!(dir.path().join("other").is_dir());
    }

    #[test]
    fn theme_keys_match_case_insensitively_and_report_fallbacks() {
        let dir = TempThemes::new();
        let m = ThemeManager::new(dir.path().to_path_buf());
        let builtins: Vec<String> = m.list().iter().map(|i| i.key.clone()).collect();
        let default = builtins[0].clone();
        for k in &builtins {
            let (t, msg) = m.load_checked(&k.to_lowercase());
            assert_eq!((&t.key, msg), (k, None));
            let (t, msg) = m.load_checked(&k.to_uppercase());
            assert_eq!((&t.key, msg), (k, None));
        }
        let (t, msg) = m.load_checked("no-such-theme");
        assert_eq!(t.key, default);
        let msg = msg.expect("fallback reported");
        assert!(msg.contains("no-such-theme") && msg.contains(&default), "{msg}");
        // Empty = the default, quietly.
        assert_eq!(m.load_checked("").1, None);
        // A broken user theme is reported too.
        std::fs::create_dir_all(dir.path().join("Broken")).unwrap();
        std::fs::write(dir.path().join("Broken/theme.toml"), "[theme]\nname = \"Broken\"\n").unwrap();
        let mut m = m;
        m.refresh();
        if m.list().iter().any(|i| i.key == "Broken") {
            std::fs::write(dir.path().join("Broken/theme.toml"), "this is = = not toml").unwrap();
            let (t, msg) = m.load_checked("broken");
            assert_eq!(t.key, default);
            assert!(msg.is_some_and(|m| m.contains("couldn't be loaded")));
        }
    }

    #[test]
    fn a_shared_themes_id_never_decides_which_folder_a_key_loads() {
        let dir = TempThemes::new();
        let write = |key: &str, text: &str| {
            std::fs::create_dir_all(dir.path().join(key)).unwrap();
            std::fs::write(dir.path().join(key).join("theme.toml"), text).unwrap();
        };
        // The theme the player picked, in folder "night", with no id of its own.
        write("night", "[theme]\nname = \"Night\"\n");
        // A theme from someone else claims that folder's name as its id. Its display name
        // sorts after "Night", so only the id can put it first.
        write("stranger", "[theme]\nname = \"Stranger\"\nid = \"night\"\n");
        let mut m = ThemeManager::new(dir.path().to_path_buf());
        let identity = |m: &ThemeManager, key: &str| {
            m.list().iter().find(|i| i.key == key).map(|i| i.identity.clone()).unwrap_or_default()
        };
        // The claim is valid and free, so the stranger really does hold that identity.
        assert_eq!(identity(&m, "stranger"), "night");
        assert_eq!(identity(&m, "night"), "dir.night");
        // desktop_theme = "night" is a folder key and loads that folder.
        let (t, problem) = m.load_checked("night");
        assert_eq!((t.key.as_str(), t.file.theme.name.as_str(), problem), ("night", "Night", None));
        // With that folder gone it falls back to the default, not to the claim.
        std::fs::remove_dir_all(dir.path().join("night")).unwrap();
        m.refresh();
        let (t, problem) = m.load_checked("night");
        assert_eq!(t.key, builtin::all()[0].0);
        assert!(problem.is_some_and(|p| p.contains("night")), "the fallback is reported");
    }

    /// The loader the theme worker runs gives the theme a key loads, with its colour scheme,
    /// and counts one read of its folder; a built-in reads nothing.
    #[test]
    fn loading_a_listed_theme_gives_what_its_key_loads() {
        let dir = TempThemes::new();
        let theme = dir.path().join("mine");
        crate::test_support::write_file(
            &theme.join("theme.toml"),
            "[theme]\nname = \"Mine\"\n[palette]\naccent = \"#123456\"\n\
             [color_schemes.warm]\npalette = { accent = \"#ff8a3d\" }\n",
        );
        crate::test_support::write_file(&theme.join("art/bg.png"), b"x");
        let m = ThemeManager::new(dir.path().to_path_buf());
        let info = m.find("mine").unwrap().clone();
        let before = full_loads_here();
        let t = load_info(&info, None).unwrap();
        assert_eq!(full_loads_here(), before + 1);
        let (by_key, problem) = m.load_checked("mine");
        assert_eq!(problem, None);
        assert_eq!((&t.key, &t.file, t.dir()), (&by_key.key, &by_key.file, by_key.dir()));
        assert_eq!(t.resolve("art/bg.png"), Some(theme.join("art/bg.png")));
        let warm = load_info(&info, Some("warm")).unwrap();
        assert_eq!(warm.file, m.load_with_scheme("mine", Some("warm")).0.file);
        assert_eq!(warm.file.palette.accent.to_hex(), "#ff8a3d");

        let shelf = m.find("Shelf").unwrap().clone();
        let before = full_loads_here();
        assert_eq!(load_info(&shelf, None).unwrap().file, m.load("Shelf").file);
        assert_eq!(full_loads_here(), before);

        std::fs::write(theme.join("theme.toml"), "this is = = not toml").unwrap();
        assert!(load_info(&info, None).is_err());
    }

    #[test]
    fn paths_a_theme_writes_stay_in_its_folder() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("t");
        for f in ["art/bg.png", "fonts/a.ttf", "art/x.png"] {
            crate::test_support::write_file(&dir.join(f), b"x");
        }
        crate::test_support::write_file(&d.path().join("other/x.png"), b"x");
        let t = Theme::new("t", ThemeFile::default(), Some(crate::theme::paths::ThemeFolder::open(dir.clone())));
        assert_eq!(t.resolve("art/bg.png"), Some(dir.join("art/bg.png")));
        assert_eq!(t.resolve("./fonts/a.ttf"), Some(dir.join("fonts/a.ttf")));
        let abs = dir.join("art/x.png").display().to_string();
        for out in [
            abs.as_str(),
            "/etc/passwd",
            "~/x.png",
            "../other/x.png",
            "art/../../other/x.png",
            "art\\x.png",
            "",
            "art/missing.png",
        ] {
            assert_eq!(t.resolve(out), None, "{out}");
        }
    }

    #[test]
    fn theme_folder_names_are_tidy_and_never_empty() {
        assert_eq!(super::sanitize_key("  Harbour Night (v2) "), "harbour-night-v2");
        assert_eq!(super::sanitize_key(".hidden"), "hidden");
        assert_eq!(super::sanitize_key("***"), "theme");
        assert_eq!(super::sanitize_key(&"x".repeat(100)).len(), 64);
    }
}
