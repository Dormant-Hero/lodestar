//! Where a game's saves are: Ludusavi's list (its placeholders filled in with what Lodestar knows
//! about the game: its install folder, its Wine / Proton prefix, Steam's libraries) and the
//! player's own folders for the game.
//!
//! Windows games' paths (`<winAppData>`, `<winDocuments>` …) are looked for inside the game's
//! prefix (`drive_c/users/<steamuser or $USER>/…`, names without case, the Windows XP names
//! too); Linux paths (`<home>`, `<xdgData>`, `<xdgConfig>`) in the home folder. A path that
//! names only a placeholder's whole folder (all of Documents) is never taken, nor anything
//! inside the backup folder or Lodestar's own folders.

use super::manifest::{Entry, Manifest};
use super::walk::{self, Found, Pattern};
use std::path::{Path, PathBuf};

/// What the backup thread needs to know about a game (taken on the UI thread).
#[derive(Clone, Debug, Default)]
pub struct GameInfo {
    pub id: crate::model::GameId,
    pub game: super::archive::GameRef,
    /// Names to match the list by (the player's name for it, then the store's).
    pub names: Vec<String>,
    pub install_dir: Option<PathBuf>,
    pub steam_appid: Option<u64>,
    pub gog_id: Option<u64>,
    /// The prefix from the game's launch (`WINEPREFIX`, Steam's compat data).
    pub launch_prefix: Option<PathBuf>,
    /// Heroic's app name (Heroic, Epic, GOG, Amazon games).
    pub heroic_app: Option<String>,
    /// The player's own save folders for the game.
    pub own: Vec<PathBuf>,
}

impl GameInfo {
    pub fn of(g: &crate::model::Game, own: Vec<PathBuf>) -> GameInfo {
        use crate::model::Source;
        let mut names = vec![g.display_name().to_string()];
        if g.name != names[0] {
            names.push(g.name.clone());
        }
        let heroic = matches!(g.source, Source::Heroic | Source::Epic | Source::Gog | Source::Amazon)
            .then(|| g.source_id.clone())
            .filter(|s| !s.is_empty() && !s.contains('/'));
        GameInfo {
            id: g.id,
            game: super::archive::GameRef {
                source: g.source.key().to_string(),
                source_id: g.source_id.clone(),
                name: g.display_name().to_string(),
            },
            names,
            install_dir: g.install_dir.clone(),
            steam_appid: g.steam_appid().map(u64::from),
            gog_id: (g.source == Source::Gog).then(|| g.source_id.parse().ok()).flatten(),
            launch_prefix: crate::launch::ActionVars::of(g).prefix.map(PathBuf::from),
            heroic_app: heroic,
            own,
        }
    }
}

/// This computer's folders (taken once by the backup thread).
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub home: PathBuf,
    pub xdg_data: PathBuf,
    pub xdg_config: PathBuf,
    /// Steam's roots (where `userdata` is).
    pub steam_roots: Vec<PathBuf>,
    /// Steam's library folders (where `steamapps` is).
    pub steam_libraries: Vec<PathBuf>,
    /// Heroic's config folders (`…/heroic`).
    pub heroic: Vec<PathBuf>,
    /// The login name (a Wine prefix's user folder).
    pub user: String,
    /// Never taken as saves: the backup folder, Lodestar's own folders.
    pub never: Vec<PathBuf>,
}

impl Env {
    pub fn detect(home: &Path, steam_roots: Vec<PathBuf>, never: Vec<PathBuf>) -> Env {
        let xdg = |var: &str, dflt: &str| {
            std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(dflt))
        };
        let mut libs = vec![];
        for r in &steam_roots {
            for l in crate::scan::steam::library_folders(r) {
                if !libs.contains(&l) {
                    libs.push(l);
                }
            }
            if !libs.contains(r) {
                libs.push(r.clone());
            }
        }
        Env {
            home: home.to_path_buf(),
            xdg_data: xdg("XDG_DATA_HOME", ".local/share"),
            xdg_config: xdg("XDG_CONFIG_HOME", ".config"),
            steam_roots,
            steam_libraries: libs,
            heroic: vec![home.join(".config/heroic"), home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")],
            user: std::env::var("USER").unwrap_or_default(),
            never,
        }
    }
}

/// Where a game's saves were found.
#[derive(Clone, Debug, Default)]
pub struct Located {
    pub found: Found,
    /// The list knows the game.
    pub known: bool,
    /// Steam Cloud keeps its saves too.
    pub steam_cloud: bool,
    /// The game's Wine / Proton prefix, when it has one.
    pub prefix: Option<PathBuf>,
    /// The player's own folders that aren't there (or are a whole home folder).
    pub own_missing: Vec<PathBuf>,
    /// The list's game, and what matched it.
    pub entry: Option<(String, super::manifest::Match)>,
    /// The list has paths for it that are only inside a Wine / Proton prefix.
    pub in_prefix: bool,
    /// The list's paths that could be looked for (placeholders filled in).
    pub patterns: usize,
}

/// Find the game's saves.
pub fn locate(g: &GameInfo, env: &Env, manifest: Option<&Manifest>) -> Located {
    let mut out = Located { prefix: prefix_of(g, env), ..Default::default() };
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    if let Some((entry, how)) = manifest.and_then(|m| m.find_how(g.steam_appid, g.gog_id, &names)) {
        out.known = true;
        out.steam_cloud = entry.steam_cloud;
        out.entry = Some((entry.name.clone(), how));
        out.in_prefix = needs_prefix(entry);
        let (pats, broad) = patterns(entry, g, env, out.prefix.as_deref());
        out.patterns = pats.len();
        for p in &pats {
            walk::walk(p, &broad, &mut out.found);
        }
    }
    let own_broad = [env.home.clone(), PathBuf::from("/")];
    for p in &g.own {
        let before = out.found.file_count();
        if p.is_absolute() && !own_broad.contains(p) {
            walk::walk(&Pattern { base: p.clone(), rest: vec![], ci: false }, &own_broad, &mut out.found);
        }
        if out.found.file_count() == before {
            out.own_missing.push(p.clone());
        }
    }
    out.found.roots.retain(|root, _| !env.never.iter().any(|n| root.starts_with(n) || n.starts_with(root)));
    out.found.merge_nested();
    out
}

/// Where a game may keep its saves, for checking a backup's folders before a restore.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The list's paths for it.
    pub patterns: Vec<Pattern>,
    /// Folders all its own: its prefix, its install folder, the player's folders for it, and the
    /// save folders found now.
    pub dirs: Vec<PathBuf>,
}

impl Places {
    /// `root` is one of the game's save folders (or inside one of its own folders).
    pub fn hold(&self, root: &Path) -> bool {
        self.dirs.iter().any(|d| root.starts_with(d)) || self.patterns.iter().any(|p| p.holds(root))
    }
}

/// Where `g` may keep its saves.
pub fn places(g: &GameInfo, env: &Env, manifest: Option<&Manifest>) -> Places {
    let l = locate(g, env, manifest);
    let mut out = Places::default();
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    if let Some(entry) = manifest.and_then(|m| m.find(g.steam_appid, g.gog_id, &names)) {
        out.patterns = patterns(entry, g, env, l.prefix.as_deref()).0;
    }
    out.dirs.extend(l.prefix);
    // An install folder that is a whole library or home isn't the game's own.
    out.dirs.extend(g.install_dir.clone().filter(|d| !env.steam_libraries.contains(d) && *d != env.home));
    out.dirs.extend(g.own.iter().filter(|p| p.is_absolute() && **p != env.home && p.as_os_str() != "/").cloned());
    out.dirs.extend(l.found.roots.into_keys());
    out
}

/// The game's prefix: its launch's, Steam's compat data for its app id, Heroic's setting, else the
/// prefix its install folder is in.
pub fn prefix_of(g: &GameInfo, env: &Env) -> Option<PathBuf> {
    let is_prefix = |p: &Path| p.join("drive_c").is_dir();
    if let Some(p) = g.launch_prefix.as_ref().filter(|p| is_prefix(p)) {
        return Some(p.clone());
    }
    if let Some(id) = g.steam_appid {
        for lib in &env.steam_libraries {
            let p = lib.join("steamapps/compatdata").join(id.to_string()).join("pfx");
            if is_prefix(&p) {
                return Some(p);
            }
        }
    }
    if let Some(app) = &g.heroic_app {
        for dir in &env.heroic {
            let Ok(b) = std::fs::read(dir.join("GamesConfig").join(format!("{app}.json"))) else { continue };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { continue };
            let cfg = v.get(app).unwrap_or(&v);
            if let Some(p) = cfg.get("winePrefix").and_then(|p| p.as_str()) {
                let p = match p.strip_prefix("~/") {
                    Some(rest) => env.home.join(rest),
                    None => PathBuf::from(p),
                };
                // Heroic's Proton prefixes keep Wine's in `pfx`.
                for cand in [p.join("pfx"), p] {
                    if is_prefix(&cand) {
                        return Some(cand);
                    }
                }
            }
        }
    }
    let dir = g.install_dir.as_ref()?;
    crate::addgame::prefix_of(&dir.join("x")).filter(|p| is_prefix(p))
}

/// The user folders in a prefix (`steamuser`, the login name, any other but Public).
fn prefix_users(prefix: &Path, env: &Env) -> Vec<String> {
    let users = prefix.join("drive_c/users");
    let mut v: Vec<String> = std::fs::read_dir(&users)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| walk::kind_of(&e.path()) == walk::Kind::Dir)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.eq_ignore_ascii_case("public"))
        .collect();
    v.sort();
    if v.is_empty() {
        v.push("steamuser".into());
        if !env.user.is_empty() {
            v.push(env.user.clone());
        }
    }
    v
}

/// The list's paths for `entry` are all inside a Windows game's prefix (none at home, in the
/// install folder or in Steam's).
fn needs_prefix(entry: &Entry) -> bool {
    let head = |f: &super::manifest::FileEntry| f.path.split(['/', '\\']).next().unwrap_or("").to_string();
    let in_prefix = |f: &super::manifest::FileEntry| {
        let h = head(f);
        allowed(f, "windows") && (h.starts_with("<win") || h.eq_ignore_ascii_case("C:") || h == "<home>")
    };
    let elsewhere = |f: &super::manifest::FileEntry| {
        let h = head(f);
        h == "<base>"
            || h == "<root>"
            || (allowed(f, "linux") && matches!(h.as_str(), "<home>" | "<xdgData>" | "<xdgConfig>"))
    };
    entry.files.iter().any(in_prefix) && !entry.files.iter().any(elsewhere)
}

/// Whether an entry's conditions allow this OS ("windows" in a prefix, "linux" at home).
fn allowed(f: &super::manifest::FileEntry, os: &str) -> bool {
    f.when.is_empty() || f.when.iter().any(|w| w.os.as_deref().is_none_or(|o| o == os))
}

/// The list's paths of `entry` as patterns for this game, and the whole folders that are never
/// saves by themselves.
fn patterns(entry: &Entry, g: &GameInfo, env: &Env, prefix: Option<&Path>) -> (Vec<Pattern>, Vec<PathBuf>) {
    let mut pats = vec![];
    let mut broad = vec![env.home.clone(), env.xdg_data.clone(), env.xdg_config.clone(), PathBuf::from("/")];
    let game_dir = entry
        .install_dirs
        .first()
        .cloned()
        .or_else(|| g.install_dir.as_ref().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| entry.name.clone());
    let store_id = g.steam_appid.or(g.gog_id).map(|i| i.to_string()).unwrap_or_else(|| "*".into());
    // <root>: Steam's roots and the game's library; <base>: the install folder.
    let mut roots: Vec<PathBuf> = env.steam_roots.clone();
    if let Some(d) = &g.install_dir {
        let lib = match d.parent() {
            Some(common) if common.ends_with("steamapps/common") => common.parent().and_then(Path::parent),
            other => other,
        };
        roots.extend(lib.map(Path::to_path_buf));
        broad.push(d.clone());
    }
    broad.extend(roots.iter().cloned());
    let users = prefix.map(|p| prefix_users(p, env)).unwrap_or_default();
    if let Some(p) = prefix {
        broad.push(p.to_path_buf());
        broad.push(p.join("drive_c"));
    }
    for f in &entry.files {
        let path = f.path.replace('\\', "/");
        let (head, rest) = match path.split_once('/') {
            Some((h, r)) => (h.to_string(), r.to_string()),
            None => (path.clone(), String::new()),
        };
        let fill = |r: &str, user: &str| {
            r.replace("<storeUserId>", "*")
                .replace("<storeGameId>", &store_id)
                .replace("<game>", &game_dir)
                .replace("<osUserName>", user)
        };
        let mut add = |bases: Vec<PathBuf>, ci: bool, user: &str, broad: &mut Vec<PathBuf>| {
            for b in bases {
                broad.push(b.clone());
                let r = fill(&rest, user);
                if r.contains('<') {
                    // A placeholder Lodestar doesn't know: not guessed.
                    continue;
                }
                pats.push(Pattern::new(b, &r, ci));
            }
        };
        let win = allowed(f, "windows");
        let linux = allowed(f, "linux");
        match head.as_str() {
            "<base>" => add(g.install_dir.iter().cloned().collect(), prefix.is_some(), &env.user, &mut broad),
            "<root>" => add(roots.clone(), false, &env.user, &mut broad),
            "<xdgData>" if linux => add(vec![env.xdg_data.clone()], false, &env.user, &mut broad),
            "<xdgConfig>" if linux => add(vec![env.xdg_config.clone()], false, &env.user, &mut broad),
            "<home>" => {
                if linux {
                    add(vec![env.home.clone()], false, &env.user, &mut broad);
                }
                if win && let Some(p) = prefix {
                    for u in &users {
                        add(vec![p.join("drive_c/users").join(u)], true, u, &mut broad);
                    }
                }
            }
            h if win && h.starts_with("<win") => {
                let Some(p) = prefix else { continue };
                let c = p.join("drive_c");
                let per_user: &[&str] = match h {
                    "<winAppData>" => &["AppData/Roaming", "Application Data"],
                    "<winLocalAppData>" => &["AppData/Local", "Local Settings/Application Data"],
                    "<winLocalAppDataLow>" => &["AppData/LocalLow"],
                    "<winDocuments>" => &["Documents", "My Documents"],
                    _ => &[],
                };
                if !per_user.is_empty() {
                    for u in &users {
                        let bases = per_user.iter().map(|s| c.join("users").join(u).join(s)).collect();
                        add(bases, true, u, &mut broad);
                    }
                } else {
                    let base = match h {
                        "<winPublic>" => c.join("users/Public"),
                        "<winProgramData>" => c.join("ProgramData"),
                        "<winDir>" => c.join("windows"),
                        _ => continue,
                    };
                    add(vec![base], true, &env.user, &mut broad);
                }
            }
            h if win && (h.eq_ignore_ascii_case("C:")) => {
                if let Some(p) = prefix {
                    add(vec![p.join("drive_c")], true, &env.user, &mut broad);
                }
            }
            _ => {}
        }
    }
    (pats, broad)
}

/// `root` with the parts that differ between computers named: `<prefix>/…`, `<base>/…`,
/// `<home>/…`.
pub fn portable(root: &Path, prefix: Option<&Path>, base: Option<&Path>, home: &Path) -> String {
    let named = [("<prefix>", prefix), ("<base>", base), ("<home>", Some(home))];
    for (name, dir) in named {
        if let Some(d) = dir
            && let Ok(rest) = root.strip_prefix(d)
        {
            return if rest.as_os_str().is_empty() { name.to_string() } else { format!("{name}/{}", rest.display()) };
        }
    }
    root.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::super::manifest::{Data, FileEntry, When};
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    fn entry(paths: &[(&str, Option<&str>)]) -> Entry {
        Entry {
            name: "Made-up Quest".into(),
            files: paths
                .iter()
                .map(|(p, os)| FileEntry {
                    path: p.to_string(),
                    tags: vec!["save".into()],
                    when: os.map(|o| vec![When { os: Some(o.into()), store: None }]).unwrap_or_default(),
                })
                .collect(),
            install_dirs: vec!["MadeUp".into()],
            steam: vec![4242],
            gog: vec![],
            steam_cloud: true,
        }
    }

    struct Home {
        _t: tempfile::TempDir,
        env: Env,
        lib: PathBuf,
    }

    fn home() -> Home {
        let t = tempfile::tempdir().unwrap();
        let h = t.path().join("home");
        let steam = h.join(".local/share/Steam");
        fs::create_dir_all(steam.join("steamapps/common")).unwrap();
        let env = Env {
            home: h.clone(),
            xdg_data: h.join(".local/share"),
            xdg_config: h.join(".config"),
            steam_roots: vec![steam.clone()],
            steam_libraries: vec![steam.clone()],
            heroic: vec![h.join(".config/heroic")],
            user: "player".into(),
            never: vec![h.join("Lodestar Save Backups")],
        };
        Home { _t: t, env, lib: steam }
    }

    fn steam_game(h: &Home) -> GameInfo {
        GameInfo {
            names: vec!["Made-up Quest".into()],
            install_dir: Some(h.lib.join("steamapps/common/MadeUp")),
            steam_appid: Some(4242),
            ..Default::default()
        }
    }

    #[test]
    fn windows_paths_are_found_in_the_proton_prefix() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        let saves = pfx.join("drive_c/users/steamuser/AppData/Roaming/MadeUp/Saves");
        touch(&saves.join("slot1.sav"));
        touch(&pfx.join("drive_c/users/steamuser/Documents/My Games/MadeUp/cfg.ini"));
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<winAppData>/madeup/saves", Some("windows")),
                ("<winDocuments>/My Games/<game>", Some("windows")),
                ("<home>/.local/share/madeup", Some("linux")),
            ])],
            aliases: vec![],
        });
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert!(l.known && l.steam_cloud);
        assert_eq!(l.prefix.as_deref(), Some(pfx.as_path()));
        assert!(l.found.roots[&saves].contains(Path::new("slot1.sav")), "{:?}", l.found.roots);
        assert_eq!(l.found.roots.len(), 2);
    }

    #[test]
    fn linux_paths_at_home_and_the_players_own_folders() {
        let h = home();
        let native = h.env.xdg_data.join("madeup");
        touch(&native.join("save.json"));
        let own = h.env.home.join("Games/other/saves");
        touch(&own.join("s.dat"));
        let m = Manifest::new(Data { games: vec![entry(&[("<xdgData>/madeup", Some("linux"))])], aliases: vec![] });
        let mut g = steam_game(&h);
        g.own = vec![own.clone(), h.env.home.join("gone"), h.env.home.clone()];
        let l = locate(&g, &h.env, Some(&m));
        assert!(l.found.roots[&native].contains(Path::new("save.json")));
        assert!(l.found.roots[&own].contains(Path::new("s.dat")));
        assert_eq!(l.own_missing, [h.env.home.join("gone"), h.env.home.clone()]);
        assert!(l.prefix.is_none());
    }

    #[test]
    fn unknown_games_use_only_the_players_folders() {
        let h = home();
        let own = h.env.home.join("my-saves");
        touch(&own.join("a"));
        let g = GameInfo { names: vec!["Nobody Knows".into()], own: vec![own.clone()], ..Default::default() };
        let l = locate(&g, &h.env, Some(&Manifest::default()));
        assert!(!l.known);
        assert_eq!(l.found.file_count(), 1);
        let none = locate(&GameInfo::default(), &h.env, None);
        assert_eq!(none.found.file_count(), 0);
    }

    #[test]
    fn whole_folders_and_the_backup_folder_are_never_saves() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        touch(&pfx.join("drive_c/users/steamuser/Documents/huge.iso"));
        touch(&h.env.home.join("Lodestar Save Backups/x/1.zip"));
        touch(&h.env.home.join("notes.txt"));
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<winDocuments>", None),
                ("<home>", None),
                ("<home>/*", None),
                ("<home>/Lodestar Save Backups", None),
                ("<root>/userdata/<storeUserId>/<storeGameId>/remote", None),
            ])],
            aliases: vec![],
        });
        let remote = h.lib.join("userdata/77/4242/remote");
        touch(&remote.join("cloud.sav"));
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&remote], "{:?}", l.found.roots);
    }

    #[test]
    fn heroic_prefixes_are_read_from_its_settings() {
        let h = home();
        let pfx = h.env.home.join("Games/Heroic/Prefixes/default/Thing");
        fs::create_dir_all(pfx.join("drive_c")).unwrap();
        touch(&h.env.heroic[0].join("GamesConfig/abc123.json"));
        fs::write(
            h.env.heroic[0].join("GamesConfig/abc123.json"),
            r#"{"abc123":{"winePrefix":"~/Games/Heroic/Prefixes/default/Thing"}}"#,
        )
        .unwrap();
        let g = GameInfo { heroic_app: Some("abc123".into()), ..Default::default() };
        assert_eq!(prefix_of(&g, &h.env), Some(pfx));
    }

    #[test]
    fn portable_names_the_machine_parts() {
        let home = Path::new("/home/p");
        let pfx = Path::new("/home/p/.local/share/Steam/steamapps/compatdata/1/pfx");
        assert_eq!(
            portable(&pfx.join("drive_c/users/steamuser/AppData"), Some(pfx), None, home),
            "<prefix>/drive_c/users/steamuser/AppData"
        );
        assert_eq!(portable(Path::new("/home/p/.config/g"), None, None, home), "<home>/.config/g");
        assert_eq!(portable(Path::new("/mnt/x"), None, None, home), "/mnt/x");
    }
}
