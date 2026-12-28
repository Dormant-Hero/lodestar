//! Where a game's saves are: Ludusavi's list (its placeholders filled in with what Lodestar knows
//! about the game: its install folder, its Wine / Proton prefix, Steam's libraries) and the
//! player's own folders for the game.
//!
//! Windows games' paths (`<winAppData>`, `<winDocuments>` …) are looked for inside the game's
//! prefix (`drive_c/users/<steamuser or $USER>/…`, names without case, the Windows XP names
//! too); Linux paths (`<home>`, `<xdgData>`, `<xdgConfig>`) in the home folder. A path that
//! names only a placeholder's whole folder (all of Documents) is never taken, nor anything
//! inside the backup folder or Lodestar's own folders.

pub mod copies;
pub mod doubt;
pub mod known;
pub mod moved;
pub mod numbered;
pub mod others;
pub mod sandbox;

use super::manifest::{Entry, Manifest};
use super::walk::{self, Found, Pattern};
use numbered::Numbered;
use std::path::{Path, PathBuf};

/// What the backup thread needs to know about a game (taken on the UI thread).
#[derive(Clone, Debug, Default)]
pub struct GameInfo {
    pub id: crate::model::GameId,
    pub game: super::archive::GameRef,
    /// Names to match the list by (the player's name for it, then the store's).
    pub names: Vec<String>,
    pub install_dir: Option<PathBuf>,
    /// It is a Windows game (false: a Linux one), when the library knows.
    pub windows: Option<bool>,
    pub steam_appid: Option<u64>,
    pub gog_id: Option<u64>,
    /// The prefix from the game's launch (`WINEPREFIX`, Steam's compat data).
    pub launch_prefix: Option<PathBuf>,
    /// Heroic's app name (Heroic, Epic, GOG, Amazon games).
    pub heroic_app: Option<String>,
    /// Epic's own launcher starts it (its prefix is that launcher's, named by `heroic_app`).
    pub epic_launcher: bool,
    /// The itch app starts it: a Windows game in the one prefix it has for all its games, a Linux one in its
    /// Flatpak.
    pub itch: bool,
    /// Steam for Windows in a Lutris game's prefix (Lutris's "steamwindows"): its folders, and its
    /// users (the folders in its `userdata`), for the game's Steam Cloud and `<root>`.
    pub steam_roots: Vec<PathBuf>,
    pub steam_users: Vec<String>,
    /// The player's own save folders (or files) for the game.
    pub own: Vec<PathBuf>,
    /// Folders and files found for it that the player left out.
    pub off: Vec<PathBuf>,
    /// The list's names for the game's store ([`list_stores`]).
    pub stores: &'static [&'static str],
    /// Folders the game's launcher keeps its saves in, which the list can't know: a Minecraft
    /// instance's worlds ([`launcher_saves`]).
    pub launcher_saves: Vec<PathBuf>,
    /// Lutris's id for the game: its prefix and folders are in Lutris's files ([`resolved`]).
    pub lutris_id: Option<String>,
    /// … run by the Flatpak Lutris (its own database).
    pub lutris_flatpak: bool,
    /// The game's folders besides [`GameInfo::install_dir`], for the list's `<base>` paths (a
    /// Lutris game's working folder and the folder of its .exe).
    pub bases: Vec<PathBuf>,
    /// How many games of its launcher use its prefix (0: not known).
    pub prefix_games: usize,
    /// The library's games ([`others`]). None: not given, and then no folder is taken for its saves by
    /// the game's number.
    pub others: Option<std::sync::Arc<others::Others>>,
    /// The other copies of it the library has ([`copies`]).
    pub copies: Vec<copies::Copy>,
    /// Whether what is kept under its Lutris number is its own isn't settled yet.
    pub number: Option<super::number::Unsettled>,
    /// Which backups in another game's folder are whose.
    pub split: super::store::Split,
    /// Whether what runs the game keeps its saves in the store's cloud.
    pub syncs: Syncs,
    /// Backups made for this game while it had another id (removed from the library and added
    /// again), found by its name: listed and restored as its own.
    pub adopted: Vec<super::archive::GameRef>,
    /// An emulated game: its ROM and the emulators, for its emulator's saves.
    pub emu: Option<super::emu::EmuGame>,
    /// An online game automatic backups leave out ([`super::online::left_out`]).
    pub online: bool,
    /// Backed up when its saves change (`rules::When::OnChange`): how they are is kept for the next look.
    pub on_change: bool,
    /// No folder is guessed to be its saves ([`super::online::never_alone`]).
    pub never_alone: bool,
    /// Whether the player's own folders look right is told too, by these.
    pub check: Option<doubt::Check>,
}

/// Whether what runs a game keeps its saves in its store's cloud: only then is it left out of
/// backups of many games as one whose saves are kept there ([`left_out`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Syncs {
    /// The store's own client runs it and keeps its saves in the cloud the list names: Steam,
    /// the EA app, Ubisoft Connect, Epic's own launcher.
    #[default]
    Store,
    /// Heroic runs it: only when the game's "sync saves" setting is on there.
    Heroic,
    /// Nothing that keeps its saves in a cloud: Lutris or plain Wine (a GOG game too: GOG Galaxy
    /// doesn't run on Linux), Legendary on its own.
    Never,
}

/// Epic's own launcher starts the game (its `com.epicgames.launcher:` link).
fn is_epic_launcher(g: &crate::model::Game) -> bool {
    matches!(&g.launch, Some(crate::model::LaunchSpec::Url(u)) if u.starts_with("com.epicgames.launcher:"))
}

/// What runs `g` and the store it came from: (the list's names for the store, [`Syncs`]).
fn store_and_sync(g: &crate::model::Game) -> (&'static [&'static str], Syncs) {
    use crate::model::Source;
    match g.source {
        // A non-Steam game added to Steam (`shortcut:<id>`): Steam Cloud never keeps its saves,
        // and the list's Steam paths aren't its.
        Source::Steam if g.steam_appid().is_none() => (&[], Syncs::Never),
        Source::Steam | Source::Ea | Source::Ubisoft => (list_stores(g.source), Syncs::Store),
        Source::Epic if is_epic_launcher(g) => (list_stores(g.source), Syncs::Store),
        Source::Epic | Source::Gog | Source::Amazon => (list_stores(g.source), Syncs::Heroic),
        _ => (list_stores(g.source), Syncs::Never),
    }
}

/// A Lutris game from a store (Lutris's `service`): the store's paths count; only a store's own
/// client running in Wine (Epic's, the EA app, Ubisoft Connect) keeps its saves in the cloud.
fn lutris_store(service: &str) -> (&'static [&'static str], Syncs) {
    use crate::model::Source;
    match service {
        "gog" => (list_stores(Source::Gog), Syncs::Never),
        "egs" => (list_stores(Source::Epic), Syncs::Store),
        "ea_app" | "origin" => (list_stores(Source::Ea), Syncs::Store),
        "ubisoft" => (list_stores(Source::Ubisoft), Syncs::Store),
        "steam" | "steamwindows" => (list_stores(Source::Steam), Syncs::Store),
        _ => (&[], Syncs::Never),
    }
}

/// Whether the game's saves are kept in its store's cloud by what runs it here.
fn syncs(g: &GameInfo, env: &Env) -> bool {
    match g.syncs {
        // Epic's own launcher: unless its cloud saves are turned off.
        Syncs::Store if g.epic_launcher => g.heroic_app.as_deref().is_none_or(|app| epic_cloud_saves(env, app)),
        Syncs::Store => true,
        Syncs::Never => false,
        Syncs::Heroic => g.heroic_app.as_deref().is_some_and(|app| !heroic_saves(env, app).is_empty()),
    }
}

/// Whether Epic's own launcher keeps the game `app`'s saves in its cloud: unless its settings
/// turn cloud saves off, for all games (`cloudSavesEnabled` in `settings/app-settings.json`) or
/// for this one (`cloudSaves` in `settings/game-settings.json`). Only those two keys are read
/// (the files hold other settings, a proxy's address among them), never the launcher's login,
/// cookie or storage files. A file that can't be read: on, the launcher's default.
fn epic_cloud_saves(env: &Env, app: &str) -> bool {
    let read = |f: PathBuf| -> Option<serde_json::Value> { serde_json::from_slice(&std::fs::read(f).ok()?).ok() };
    // The launcher folder whose prefix the game has, else any.
    let mine: Vec<&PathBuf> = env.epic.iter().filter(|d| epic_launcher_prefix(d, app).is_dir()).collect();
    let dirs = if mine.is_empty() { env.epic.iter().collect() } else { mine };
    !dirs.iter().any(|d| {
        let all = read(d.join("settings/app-settings.json"))
            .and_then(|v| v.get("cloudSavesEnabled").and_then(serde_json::Value::as_bool));
        let game = read(d.join("settings/game-settings.json")).and_then(|v| {
            let s = v.get("cloudSaves")?.get(app)?;
            s.as_bool().or_else(|| s.get("enabled").and_then(serde_json::Value::as_bool))
        });
        all == Some(false) || game == Some(false)
    })
}

/// The save folders Heroic syncs for a game: with its "sync saves" setting on (`autoSyncSaves`
/// in its `GamesConfig/<app>.json`), an Epic game's `savesPath`, a GOG game's `gogSaves`
/// locations, as Heroic wrote them (none: Heroic syncs nothing). Only that settings file is read,
/// never Heroic's login files.
fn heroic_saves(env: &Env, app: &str) -> Vec<String> {
    if app.contains('/') || app.starts_with('.') {
        return vec![];
    }
    for dir in &env.heroic {
        let file = dir.join("GamesConfig").join(format!("{app}.json"));
        let Ok(b) = std::fs::read(&file) else { continue };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { continue };
        let cfg = v.get(app).unwrap_or(&v);
        if cfg.get("autoSyncSaves").and_then(serde_json::Value::as_bool) != Some(true) {
            continue;
        }
        let gog = cfg.get("gogSaves").and_then(serde_json::Value::as_array).into_iter().flatten();
        let paths: Vec<String> = std::iter::once(cfg.get("savesPath"))
            .chain(gog.map(|s| s.get("location")))
            .filter_map(|s| s.and_then(serde_json::Value::as_str))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !paths.is_empty() {
            return paths;
        }
    }
    vec![]
}

/// A save folder as Heroic wrote it, on this computer: a path here, or a Windows one in the
/// game's prefix (`C:\users\…`; `Z:` is the computer's root). Anything else: none.
fn heroic_folder(p: &str, prefix: Option<&Path>) -> Option<PathBuf> {
    if p.starts_with('/') {
        return Some(PathBuf::from(p));
    }
    let b = p.as_bytes();
    if b.len() < 3 || b[1] != b':' || !matches!(b[2], b'/' | b'\\') {
        return None;
    }
    let rest = p[3..].replace('\\', "/");
    match b[0].to_ascii_lowercase() {
        b'c' => Some(prefix?.join("drive_c").join(rest)),
        b'z' => Some(Path::new("/").join(rest)),
        _ => None,
    }
}

/// `g` with what its launcher's files say filled in: a Lutris game's prefix ([`GameInfo::launch_prefix`])
/// and folders ([`GameInfo::bases`]), read on the backup thread.
pub fn resolved<'a>(g: &'a GameInfo, env: &Env) -> std::borrow::Cow<'a, GameInfo> {
    let Some(id) = g.lutris_id.as_deref().filter(|_| g.prefix_games == 0) else {
        return std::borrow::Cow::Borrowed(g);
    };
    let Some(l) = super::lutris::game(&env.lutris, &env.home, id, g.lutris_flatpak) else {
        return std::borrow::Cow::Borrowed(g);
    };
    let mut out = g.clone();
    // A prefix set in Lodestar isn't the one whose games Lutris can count: taken as shared.
    let elsewhere = out.launch_prefix.is_some() && out.launch_prefix != l.prefix;
    let lutris_prefix = l.prefix.clone();
    out.launch_prefix = out.launch_prefix.or(l.prefix);
    // Steam's own folder (a "Steam for Windows" game's .exe is Steam's) holds every game's and
    // Steam's own files: never the game's folder.
    let (steam, folders): (Vec<PathBuf>, Vec<PathBuf>) = l.folders.into_iter().partition(|d| is_steam_root(d));
    // … nor a folder holding it (the prefix Steam is in, Lutris's game folder for such a game).
    let steamy = |d: &Path| is_steam_root(d) || steam.iter().any(|r| r.starts_with(d));
    // … nor the prefix or a folder holding it, with the game's program on that prefix's drive.
    let holds = |d: &Path| lutris_prefix.as_deref().is_some_and(|p| super::lutris::holds(d, p));
    if out.install_dir.as_deref().is_some_and(|d| steamy(d) || l.around && holds(d)) {
        out.install_dir = None;
    }
    let folders: Vec<PathBuf> = folders.into_iter().filter(|d| !steamy(d)).collect();
    out.bases = folders.into_iter().filter(|d| Some(d) != g.install_dir.as_ref()).collect();
    out.prefix_games = if elsewhere { 2 } else { l.prefix_games.max(1) };
    if let Some((service, id)) = &l.service {
        (out.stores, out.syncs) = lutris_store(service);
        // A GOG game Lutris installed: its GOG id finds it in the list.
        if service == "gog" {
            out.gog_id = out.gog_id.or(id.parse().ok());
        }
        // A Steam game Lutris runs with Steam for Windows: its app id finds it in the list, and
        // that Steam's folders hold its install folder and its Steam Cloud folder.
        if service == "steam" || service == "steamwindows" {
            out.steam_appid = out.steam_appid.or(id.parse().ok());
            for root in steam {
                if let Some(app) = out.steam_appid {
                    let acf = root.join(format!("steamapps/appmanifest_{app}.acf"));
                    let dir = std::fs::read_to_string(&acf)
                        .ok()
                        .and_then(|t| crate::scan::steam::parse_manifest(&t, &root).ok())
                        .and_then(|m| m.install_path());
                    out.bases.extend(dir.filter(|d| d.is_dir() && !out.bases.contains(d)));
                }
                for u in steam_user_ids(&root) {
                    if !out.steam_users.contains(&u) {
                        out.steam_users.push(u);
                    }
                }
                out.steam_roots.push(root);
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Steam's files that hold its logins (`config/loginusers.vdf`, `config/config.vdf`,
/// `AppData/Local/Steam/local.vdf`, `registry.vdf`, `ssfn…`): never a game's saves.
fn steam_secret(f: &Path) -> bool {
    let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    name.starts_with("ssfn") || ["loginusers.vdf", "config.vdf", "local.vdf", "registry.vdf"].contains(&name.as_str())
}

/// `word` is in `s` with no letter right before it (nor after it, when `whole`).
fn has_word(s: &str, word: &str, whole: bool) -> bool {
    s.match_indices(word).any(|(i, _)| {
        !s[..i].ends_with(|c: char| c.is_alphabetic())
            && !(whole && s[i + word.len()..].starts_with(|c: char| c.is_alphabetic()))
    })
}

/// A file that may hold a login, by its name: never shown, kept or backed up by itself, and no folder
/// with one anywhere in it is taken or offered.
pub fn is_login(name: &str) -> bool {
    let n = name.to_lowercase();
    ["cookie", "credential", "login", "password", "passwd", "token", "session id", "sessionid", "oauth"]
        .iter()
        .any(|w| n.contains(w))
        || has_word(&n, "auth", true)
        || has_word(&n, "account", false)
        || [".pem", ".key", "key.txt", "keys.txt"].iter().any(|e| n.ends_with(e))
        || n.contains("key4.db")
        || n.contains("local state")
}

/// Whether `d` is Steam's own folder (Steam for Windows in a prefix): its `steam.exe` or
/// `steamapps` is there.
fn is_steam_root(d: &Path) -> bool {
    walk::kind_of(&d.join("steamapps")) == walk::Kind::Dir
        || std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| e.file_name().eq_ignore_ascii_case("steam.exe"))
}

/// Steam's user ids in a Steam folder (the folders in its `userdata`: names only).
pub(super) fn steam_user_ids(root: &Path) -> Vec<String> {
    let mut users: Vec<String> = std::fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "0" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    users.sort();
    users
}

/// Where a game's own launcher keeps its saves: a Minecraft instance (Prism Launcher, MultiMC,
/// ATLauncher) keeps its worlds in `saves` in its game folder, `minecraft/` or `.minecraft/` in
/// the instance's folder (ATLauncher: the instance's folder itself).
pub fn launcher_saves(source: crate::model::Source, install_dir: Option<&Path>) -> Vec<PathBuf> {
    match (source, install_dir) {
        (crate::model::Source::Minecraft, Some(d)) => {
            ["minecraft/saves", ".minecraft/saves", "saves"].iter().map(|s| d.join(s)).collect()
        }
        _ => vec![],
    }
}

/// `rel` in a Minecraft instance's folder: when it is one of the places of its worlds, the one this
/// instance uses. (An instance with both game folders uses `.minecraft`.)
pub fn worlds_in(instance: &Path, rel: &Path) -> PathBuf {
    let [new, old, plain] = ["minecraft/saves", ".minecraft/saves", "saves"].map(Path::new);
    if ![new, old, plain].contains(&rel) {
        return rel.to_path_buf();
    }
    let there = |p: &Path| walk::kind_of(&instance.join(p)) != walk::Kind::Missing;
    let now = if there(Path::new("instance.json")) {
        plain
    } else if there(Path::new(".minecraft")) {
        old
    } else if there(Path::new("minecraft")) || rel == plain && there(Path::new("instance.cfg")) {
        new
    } else {
        rel
    };
    now.to_path_buf()
}

/// The prefix the player set in the game's own launch options or command (`WINEPREFIX=… %command%`):
/// Lodestar starts the game in it, whatever its launcher says. Not when only a launcher is started
/// (Steam, Heroic, Lutris): the launcher starts the game, in the prefix of its own settings.
fn options_prefix(g: &crate::model::Game) -> Option<PathBuf> {
    let o = g.launch_override.as_ref()?;
    let program = match (o.command.as_deref().filter(|c| !c.trim().is_empty()), &g.launch) {
        // (Its first word that isn't a variable.)
        (Some(c), _) => c.split_whitespace().find(|w| !w.contains('='))?,
        (None, Some(crate::model::LaunchSpec::Command { program, .. })) => program,
        _ => return None,
    };
    let name = Path::new(program).file_name()?.to_string_lossy().to_lowercase();
    if ["lutris", "heroic", "flatpak", "xdg-open", "steam"].contains(&name.as_str()) {
        return None;
    }
    let names = |s: &str| s.contains("WINEPREFIX") || s.contains("STEAM_COMPAT_DATA_PATH");
    if !names(&o.options) && !o.command.as_deref().is_some_and(names) {
        return None;
    }
    let env = crate::launch::resolve(g).ok()?.env;
    let get = |k: &str| env.iter().rev().find(|(n, v)| n == k && !v.is_empty()).map(|(_, v)| PathBuf::from(v));
    get("WINEPREFIX").or_else(|| get("STEAM_COMPAT_DATA_PATH").map(|p| p.join("pfx")))
}

impl GameInfo {
    /// It is a Windows game: the capitals of its folders' and files' names don't matter to it. `prefix`: it
    /// has a Wine prefix here, which says so when the library doesn't know.
    pub fn ignores_case(&self, prefix: bool) -> bool {
        self.emu.is_none() && self.windows.unwrap_or(prefix)
    }

    /// The name its launcher gives it, when the player gave it another; else empty.
    pub fn store_name(&self) -> String {
        self.names.get(1).cloned().unwrap_or_default()
    }

    /// The game, with the player's own folders and the ones they left out from the settings.
    pub fn of(g: &crate::model::Game, c: &super::SavesConfig) -> GameInfo {
        let key = c.key(g);
        let own = c.own.get(&key).cloned().unwrap_or_default();
        let off = c.off.get(&key).cloned().unwrap_or_default();
        use crate::model::Source;
        let mut names = vec![g.display_name().to_string()];
        if g.name != names[0] {
            names.push(g.name.clone());
        }
        let heroic = matches!(g.source, Source::Heroic | Source::Epic | Source::Gog | Source::Amazon)
            .then(|| g.source_id.clone())
            .filter(|s| !s.is_empty() && !s.contains('/'));
        let (stores, syncs) = store_and_sync(g);
        let by_itch = g.itch_saves_by_app();
        GameInfo {
            id: g.id,
            game: super::archive::GameRef {
                source: g.source.key().to_string(),
                source_id: c.id_of(g).to_string(),
                name: g.display_name().to_string(),
            },
            names,
            install_dir: g.install_dir.clone(),
            windows: g.platform.as_deref().map(str::to_lowercase).and_then(|p| match p {
                p if p.contains("windows") => Some(true),
                p if p.contains("linux") => Some(false),
                _ => None,
            }),
            steam_appid: g.steam_appid().map(u64::from),
            gog_id: (g.source == Source::Gog).then(|| g.source_id.parse().ok()).flatten(),
            launch_prefix: options_prefix(g).or_else(|| match g.source {
                Source::Itch if by_itch => None,
                // (Not what the last scan had for it, when it isn't installed now.)
                Source::Itch if g.installs.is_empty() => g.edits.itch.prefix.clone(),
                _ => crate::launch::ActionVars::of(g).prefix.map(PathBuf::from),
            }),
            heroic_app: heroic,
            epic_launcher: g.source == Source::Epic && is_epic_launcher(g),
            itch: by_itch,
            own,
            off,
            stores,
            launcher_saves: launcher_saves(g.source, g.install_dir.as_deref()),
            lutris_id: (g.source == Source::Lutris).then(|| g.source_id.clone()),
            lutris_flatpak: g.source == Source::Lutris
                && matches!(&g.launch, Some(crate::model::LaunchSpec::Command { program, args, .. })
                    if program == "flatpak" && args.iter().any(|a| a == crate::scan::lutris::FLATPAK_ID)),
            bases: vec![],
            steam_roots: vec![],
            steam_users: vec![],
            prefix_games: 0,
            others: None,
            copies: vec![],
            on_change: false,
            number: c.unsettled(g),
            split: c.split(),
            syncs,
            adopted: vec![],
            emu: super::emu::EmuGame::of(g),
            online: super::online::left_out(g, c),
            never_alone: super::online::never_alone(g),
            check: None,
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
    /// Steam's user ids on this computer (the folders in `userdata`), for `<storeUserId>`.
    pub steam_users: Vec<String>,
    /// Heroic's config folders (`…/heroic`).
    pub heroic: Vec<PathBuf>,
    /// The login name (a Wine prefix's user folder).
    pub user: String,
    /// Never taken as saves: the backup folder, Lodestar's own folders.
    pub never: Vec<PathBuf>,
    /// Lutris's database and game files (native, Flatpak).
    pub lutris: Vec<super::lutris::Install>,
    /// Epic's own launcher's data folders (`com.epicgames.eglv2`): its games' prefixes are in
    /// `compat/compatdata/<app>/pfx`. Only those folders are looked at, no file of it is read.
    pub epic: Vec<PathBuf>,
    /// Steam games' Auto-Cloud rules, by app id ([`Env::read_steam_cloud`]); a game not in it, or
    /// with none: its cloud mark is taken for every file beside it.
    pub steam_cloud: std::collections::HashMap<u64, Vec<CloudRule>>,
    /// The backup folder, for what is backed up already.
    pub backups: Option<PathBuf>,
    /// The player chose it: it is only made when they do (`away`).
    pub chosen: bool,
    /// Lodestar's own data folder, where `away` notes which backup folders were used.
    pub data: PathBuf,
    /// The numbered folders of each prefix looked through so far.
    pub numbered: numbered::Seen,
    /// The games the launchers' Flatpaks run ([`sandbox`]).
    pub runs: sandbox::Runs,
    /// The folders in the home folder programs are run from by their name (`PATH`).
    pub programs: Vec<PathBuf>,
}

/// One of a Steam game's Auto-Cloud rules (`ufs/savefiles` in Steam's app info): Steam Cloud keeps
/// the files matching `pattern` in a folder whose path ends in `path` (and in its folders when
/// `recursive`). `path` is lowercase, Steam's `{…}` names (the player's Steam ID) made `*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudRule {
    pub path: Vec<String>,
    pub pattern: String,
    pub recursive: bool,
}

impl CloudRule {
    /// A game's rules from its app info entry.
    pub fn of_app(v: &crate::scan::vdf::Vdf) -> Vec<CloudRule> {
        let app = v.get("appinfo").unwrap_or(v);
        let Some(rules) = app.path(&["ufs", "savefiles"]) else { return vec![] };
        rules
            .entries()
            .iter()
            .map(|(_, r)| {
                let mut path = vec![];
                for part in r.get_str("path").unwrap_or_default().split(['/', '\\']) {
                    let part = part.trim();
                    if part.is_empty() || part == "." {
                        continue;
                    }
                    // `{64BitSteamID}`, `{Steam3AccountID}`: any.
                    let mut out = String::new();
                    let mut rest = part;
                    while let Some(i) = rest.find('{') {
                        out.push_str(&rest[..i]);
                        match rest[i..].find('}') {
                            Some(j) => {
                                out.push('*');
                                rest = &rest[i + j + 1..];
                            }
                            None => {
                                out.push_str(&rest[i..]);
                                rest = "";
                            }
                        }
                    }
                    out.push_str(rest);
                    path.push(out.to_lowercase());
                }
                let pattern = r.get_str("pattern").map(str::trim).filter(|p| !p.is_empty()).unwrap_or("*");
                CloudRule { path, pattern: pattern.to_string(), recursive: r.get_str("recursive") == Some("1") }
            })
            .collect()
    }

    /// The rule is for this folder: its path is the end of the folder's (a rule for a store's
    /// root folder, with no path of its own, is for no folder here).
    fn for_folder(&self, d: &Path) -> bool {
        let parts: Vec<String> = d.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
        !self.path.is_empty()
            && parts.len() >= self.path.len()
            && parts[parts.len() - self.path.len()..].iter().zip(&self.path).all(|(n, p)| walk::glob_match(p, n, true))
    }

    /// The file at `rel` in the rule's folder is one Steam Cloud keeps.
    fn keeps(&self, rel: &Path) -> bool {
        let name = rel.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        (self.recursive || rel.components().count() == 1) && walk::glob_match(&self.pattern, &name, true)
    }
}

impl Env {
    /// Read the Auto-Cloud rules of these Steam games from Steam's app info (app details only: no
    /// account's), once for all, so a game's cloud mark is judged per file.
    pub fn read_steam_cloud(&mut self, ids: impl IntoIterator<Item = u64>) {
        let wanted: std::collections::HashSet<u32> = ids
            .into_iter()
            .filter(|id| !self.steam_cloud.contains_key(id))
            .filter_map(|id| u32::try_from(id).ok())
            .collect();
        for root in &self.steam_roots {
            let Ok(apps) = crate::scan::steam::appinfo::read_entries_root(root, &wanted) else { continue };
            for (id, v) in apps {
                let rules = CloudRule::of_app(&v);
                if !rules.is_empty() {
                    self.steam_cloud.entry(u64::from(id)).or_insert(rules);
                }
            }
        }
    }

    pub fn detect(home: &Path, steam_roots: Vec<PathBuf>, never: Vec<PathBuf>) -> Env {
        // XDG_DATA_HOME and XDG_CONFIG_HOME are the home folder's: a test's own home uses its own.
        let real_home = std::env::var_os("HOME").is_some_and(|h| Path::new(&h) == home);
        let xdg = |var: &str, dflt: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute() && real_home)
                .unwrap_or_else(|| home.join(dflt))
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
        let mut users: Vec<String> = steam_roots.iter().flat_map(|r| steam_user_ids(r)).collect();
        users.sort();
        users.dedup();
        let (xdg_data, xdg_config) = (xdg("XDG_DATA_HOME", ".local/share"), xdg("XDG_CONFIG_HOME", ".config"));
        Env {
            steam_users: users,
            home: home.to_path_buf(),
            lutris: super::lutris::installs(home, &xdg_data, &xdg_config),
            runs: sandbox::Runs::of(home, &xdg_config, &steam_roots),
            xdg_data,
            xdg_config,
            steam_roots,
            steam_libraries: libs,
            heroic: vec![home.join(".config/heroic"), home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")],
            user: std::env::var("USER").unwrap_or_default(),
            epic: vec![home.join(".local/share").join(crate::scan::epic_launcher::DATA_FOLDER)],
            never,
            steam_cloud: Default::default(),
            backups: None,
            chosen: false,
            data: PathBuf::new(),
            numbered: Default::default(),
            programs: std::env::var_os("PATH")
                .map_or(vec![], |p| std::env::split_paths(&p).filter(|d| d != home && d.starts_with(home)).collect()),
        }
    }
}

/// Where a game's saves were found.
#[derive(Clone, Debug, Default)]
pub struct Located {
    pub found: Found,
    /// The list knows the game.
    pub known: bool,
    /// The store whose cloud keeps its saves too (the list's name: steam, gog, epic …): the list
    /// says so, or a Steam game's own Steam Cloud folder holds files; never when what runs the
    /// game here doesn't sync it ([`Syncs`]).
    pub cloud: Option<&'static str>,
    /// The list says this store's cloud keeps the game's saves, but what runs it here doesn't.
    pub cloud_unsynced: Option<&'static str>,
    /// Some of the saves found are kept in this store's cloud, not all (the game is backed up).
    pub cloud_partly: Option<&'static str>,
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
    /// The save folders were found by looking in the game's own prefix (the list had nothing
    /// there), not from the list.
    pub guessed: bool,
    /// The prefix is the game's alone (Steam's compat data for it, a prefix only it uses in
    /// Lutris or Heroic): when the list doesn't know the game, its saves are looked for there.
    pub prefix_own: bool,
    /// The game's folders (its install folder, a Lutris game's working folder and .exe's).
    pub folders: Vec<PathBuf>,
    /// The first of them: its install folder, when that is known.
    pub install: Option<PathBuf>,
    /// What was found is only what the game came with, no saves yet: empty placeholder files
    /// (a `dummy.txt` in its save folder), with or without files the list calls settings (its
    /// default `.ini`). Never with a folder of the player's.
    pub shipped: bool,
    /// Every file found is one the list calls settings, or settings or a log by its name where the
    /// list names only the folder: its saves are somewhere the list doesn't know (or there are none
    /// yet). Never with a folder of the player's.
    pub only_settings: bool,
    /// The files found that the list calls settings, not saves.
    pub settings: std::collections::BTreeSet<PathBuf>,
    /// Nothing but the player's own folders has saves of it: no file found another way may be one, and
    /// none is in a folder the list has as a save folder.
    pub own_alone: bool,
    /// … not counting those folders where the game's prefix has them now ([`moved`]).
    pub own_or_moved: bool,
    /// Its progress is in the Windows registry, by the list's word: never backed up.
    pub registry: Option<InRegistry>,
    /// An emulated game: where its emulator may keep its saves, or why that can't be told.
    pub emu: Option<super::emu::Saves>,
    /// Where a folder named for the game's number may be.
    pub numbered: Numbered,
    /// The player's own folders that are in another prefix than the game's, and where the same
    /// ones are in its own.
    pub moved: Vec<moved::Moved>,
    /// Save folders that are another copy's, which looks after them: not taken.
    pub theirs: Vec<(PathBuf, copies::Whose)>,
}

/// How much of a Windows game's progress is in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InRegistry {
    All,
    /// It has save files too.
    Part,
}

/// An emulated game's saves: where its emulator keeps them, never what the save-location list
/// says (its games are for PC), and in the player's own folders only the files named like it.
fn locate_emulated(g: &GameInfo, e: &super::emu::EmuGame, env: &Env) -> Located {
    let saves = e.saves(&g.own);
    let mut out = Located { known: saves.unplaced.is_none(), install: g.install_dir.clone(), ..Default::default() };
    out.found.skip = g.off.iter().chain(&env.never).cloned().collect();
    e.find(&saves, &g.off, &mut out.found);
    // Never the backup folder or Lodestar's own.
    for (root, files) in out.found.roots.iter_mut() {
        files.retain(|f| !env.never.iter().any(|n| root.join(f).starts_with(n)));
    }
    out.found.roots.retain(|root, files| !files.is_empty() && root.parent().is_some());
    // One file found through two folders counts once.
    out.found.merge_nested(|_| true);
    let there = |p: &Path| out.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| r.join(f).starts_with(p)));
    out.own_missing = g.own.iter().filter(|p| !there(&super::emu::real(p))).cloned().collect();
    out.emu = Some(saves);
    out
}

/// Find the game's saves.
pub fn locate(g: &GameInfo, env: &Env, manifest: Option<&Manifest>) -> Located {
    if let Some(e) = &g.emu {
        return locate_emulated(g, e, env);
    }
    let g = &*resolved(g, env);
    let mut out = Located { prefix: prefix_of(g, env), ..Default::default() };
    // What the player left out and Lodestar's own folders are never walked: a big folder left out
    // (mods) doesn't fill the file limit.
    out.found.skip = g.off.iter().chain(&env.never).cloned().collect();
    out.prefix_own = out.prefix.as_deref().is_some_and(|p| own_prefix(g, env, p));
    out.folders = g.install_dir.iter().chain(&g.bases).cloned().collect();
    out.install = g.install_dir.clone();
    // (Its launcher says where they are, without the list.)
    out.known = !g.launcher_saves.is_empty();
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    // The files the list calls settings, not saves (for Steam Cloud and Heroic below).
    // Each file the list's paths find, by the most specific path finding it: whether that path is
    // only settings (a save folder inside a settings folder holds saves; a settings file inside
    // a save folder is settings).
    let mut settings: std::collections::HashMap<PathBuf, (usize, bool)> = Default::default();
    // 1. The list's paths.
    if let Some((entry, how)) = manifest.and_then(|m| m.find_how(g.steam_appid, g.gog_id, &names)) {
        out.known = true;
        out.cloud = entry.cloud_of(g.stores);
        if !syncs(g, env) {
            out.cloud_unsynced = out.cloud.take();
        }
        out.entry = Some((entry.name.clone(), how));
        out.in_prefix = needs_prefix(entry);
        let (pats, broad) = patterns(entry, g, env, out.prefix.as_deref(), out.prefix_own);
        out.patterns = pats.len();
        for p in &pats {
            walk::walk(p, &broad, &mut out.found);
        }
        let only = |f: &super::manifest::FileEntry| !f.is_save();
        if entry.files.iter().any(only) {
            for f in &entry.files {
                let one = super::manifest::Entry { files: vec![f.clone()], ..entry.clone() };
                let mut found = walk::Found { skip: out.found.skip.clone(), ..Default::default() };
                for p in &patterns(&one, g, env, out.prefix.as_deref(), out.prefix_own).0 {
                    walk::walk(p, &broad, &mut found);
                }
                let depth = f.path.split('/').filter(|s| !s.is_empty()).count();
                for (root, files) in found.roots {
                    for file in files {
                        let e = settings.entry(root.join(file)).or_insert((depth, only(f)));
                        // The deeper path decides; between equals, saves win.
                        if depth > e.0 || (depth == e.0 && !only(f)) {
                            *e = (depth, only(f));
                        }
                    }
                }
            }
        }
    }
    if let Some(m) = manifest.filter(|_| out.prefix.is_some()) {
        out.registry = in_registry(m, g, &names);
    }
    // The folders the game's launcher keeps its saves in.
    for d in &g.launcher_saves {
        walk::walk(&Pattern { base: d.clone(), rest: vec![], ci: false }, &[], &mut out.found);
    }
    // 2. A Steam game's own Steam Cloud folder (`userdata/<user>/<app id>/remote`), also when
    // the list doesn't name it: Steam Cloud keeps those saves.
    let remotes = steam_cloud_dirs(g, env);
    for remote in &remotes {
        walk::walk(&Pattern { base: remote.clone(), rest: vec![], ci: false }, &[], &mut out.found);
    }
    // What is another copy's of the game, and looked after there.
    let prefix = out.prefix.clone();
    out.found.roots.retain(|root, _| match copies::whose(g, env, manifest, prefix.as_deref(), root) {
        Some(w) => {
            out.theirs.push((root.clone(), w));
            false
        }
        None => true,
    });
    // 3. Nothing there, and no folder of the player's: the game's own prefix.
    if out.found.file_count() == 0
        && g.own.is_empty()
        && let Some(p) = out.prefix.clone().filter(|_| out.prefix_own && !g.never_alone)
    {
        guess(&p, env, &g.names, &mut out.found);
        out.guessed = out.found.file_count() > 0;
    }
    // 4. What the player left out of what was found.
    for p in &g.off {
        out.found.roots.retain(|root, _| !root.starts_with(p));
        for (root, files) in out.found.roots.iter_mut() {
            if p.starts_with(root) {
                files.retain(|f| !root.join(f).starts_with(p));
            }
        }
        out.found.roots.retain(|_, files| !files.is_empty());
    }
    // Steam Cloud keeps the files in its folder, and in a folder Steam Auto-Cloud keeps (it puts a
    // `steam_autocloud.vdf` there, also beside saves the list names one by one). Only the save
    // folder and the folders in it are looked at: one above may be a publisher's, other games'.
    // A Steam game counts as kept there only when every save file found is (the files the list
    // calls settings aside, unless there are only those): the list's word alone isn't enough
    // (Terraria keeps a character in Steam Cloud only when the player asks).
    if g.steam_appid.is_some() && syncs(g, env) && out.found.file_count() > 0 {
        let setting = |r: &Path, f: &Path| settings.get(&r.join(f)).is_some_and(|(_, s)| *s);
        let saves_only = out.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| !setting(r, f)));
        let vdf_in =
            |d: &Path| !shared_folder(env, d) && walk::kind_of(&d.join("steam_autocloud.vdf")) == walk::Kind::File;
        // A file right in a folder others' files may be in too (two games saving in one folder,
        // in a prefix several share): the mark there may be another game's, so it counts only
        // when all the files there are this game's. In the game's own prefix, every folder is
        // the game's.
        let own_place = |r: &Path| {
            (out.prefix_own && out.prefix.as_deref().is_some_and(|p| r.starts_with(p)))
                || g.install_dir.as_deref().is_some_and(|d| r.starts_with(d))
        };
        let all_ours = |r: &Path, fs: &std::collections::BTreeSet<PathBuf>| {
            std::fs::read_dir(r).into_iter().flatten().flatten().all(|e| {
                let name = PathBuf::from(e.file_name());
                walk::kind_of(&e.path()) != walk::Kind::File
                    || name == Path::new("steam_autocloud.vdf")
                    || fs.contains(&name)
            })
        };
        // Where Steam's app info has the game's Auto-Cloud rules, a marked folder's files are kept
        // only as its rules say (a pattern; its folders only when recursive). A folder no rule is
        // for (or a game with no rules read): every file beside its mark.
        let rules = g.steam_appid.and_then(|id| env.steam_cloud.get(&id)).map(Vec::as_slice).unwrap_or_default();
        let kept = |a: &Path, file: &Path| {
            let rel = file.strip_prefix(a).unwrap_or(file);
            let mut mine = rules.iter().filter(|r| r.for_folder(a)).peekable();
            // The mark itself is Steam's.
            mine.peek().is_none() || rel == Path::new("steam_autocloud.vdf") || mine.any(|r| r.keeps(rel))
        };
        let synced = |r: &Path, fs: &std::collections::BTreeSet<PathBuf>, f: &Path| {
            let file = r.join(f);
            remotes.iter().any(|d| file.starts_with(d))
                || file.ancestors().skip(1).take_while(|a| a.starts_with(r)).any(|a| {
                    vdf_in(a)
                        && (a != r || f.components().count() > 1 || own_place(r) || all_ours(r, fs))
                        && kept(a, &file)
                })
        };
        let judged: Vec<bool> = out
            .found
            .roots
            .iter()
            .flat_map(|(r, fs)| fs.iter().filter(|f| !(saves_only && setting(r, f))).map(|f| synced(r, fs, f)))
            .collect();
        if judged.iter().all(|s| *s) {
            out.cloud = Some("steam");
        } else {
            if out.cloud == Some("steam") {
                out.cloud_unsynced = out.cloud.take();
            }
            // Some of them are: a restore puts them back where Steam Cloud keeps them.
            if judged.iter().any(|s| *s) {
                out.cloud_partly = Some("steam");
            }
        }
    }
    // Heroic syncs only the folders set for the game (one left from an earlier prefix holds none
    // of the saves found here): kept there only when every save file found is in one of them
    // (the files the list calls settings aside, as for Steam).
    if g.syncs == Syncs::Heroic && out.cloud.is_some() && out.found.file_count() > 0 {
        let setting = |r: &Path, f: &Path| settings.get(&r.join(f)).is_some_and(|(_, s)| *s);
        let saves_only = out.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| !setting(r, f)));
        let app = g.heroic_app.as_deref().unwrap_or_default();
        let dirs: Vec<PathBuf> = heroic_saves(env, app)
            .iter()
            .filter_map(|p| heroic_folder(p, out.prefix.as_deref()))
            .flat_map(|d| {
                let real = std::fs::canonicalize(&d).ok();
                std::iter::once(d).chain(real)
            })
            .collect();
        let real_roots: std::collections::HashMap<&PathBuf, Option<PathBuf>> =
            out.found.roots.keys().map(|r| (r, std::fs::canonicalize(r).ok())).collect();
        let judged: Vec<bool> = out
            .found
            .roots
            .iter()
            .flat_map(|(r, fs)| fs.iter().map(move |f| (r, f)))
            .filter(|(r, f)| !(saves_only && setting(r, f)))
            .map(|(r, f)| {
                let real = real_roots[r].as_ref().map(|rr| rr.join(f));
                dirs.iter().any(|d| r.join(f).starts_with(d) || real.as_ref().is_some_and(|x| x.starts_with(d)))
            })
            .collect();
        if !judged.iter().all(|s| *s) {
            if judged.iter().any(|s| *s) {
                out.cloud_partly = out.cloud;
            }
            out.cloud_unsynced = out.cloud.take();
        }
    }
    // A folder named for the game's number, in its prefix. (Steam keeps its games' saves itself, and
    // what a store's cloud keeps is looked after.)
    if let (Some(m), Some(p)) = (manifest, out.prefix.as_deref())
        && let Some(entry) = m.find(g.steam_appid, g.gog_id, &names)
        && g.steam_appid.is_none()
        && out.cloud.is_none()
    {
        let mut numbered = Numbered::of(m, entry, p, env);
        numbered.find(g, entry, m, p, env, &mut out.found);
        out.numbered = numbered;
    }
    out.settings = settings.iter().filter(|(_, (_, only))| *only).map(|(p, _)| p.clone()).collect();
    // Only empty placeholders, with or without settings: the files a game comes with (Rayman 2
    // ships `Data/SaveGame/dummy.txt` and its `ubi.ini`), not saves.
    out.own_alone = true;
    if out.found.file_count() > 0 {
        let setting = |r: &Path, f: &Path| settings.get(&r.join(f)).is_some_and(|(_, s)| *s);
        let entry = manifest.and_then(|m| m.find(g.steam_appid, g.gog_id, &names));
        let by_name = |f: &Path| {
            let n = f.file_name().unwrap_or_default().to_string_lossy();
            g.emu.is_none() && super::names::surely_no_save(&n) && !entry.is_some_and(|e| e.names_save(&n))
        };
        // (`saves`: those that may be.)
        let (mut empty, mut other, mut saves, mut its) = (0, 0, 0, 0);
        for (r, fs) in &out.found.roots {
            for f in fs {
                match std::fs::symlink_metadata(r.join(f)).map(|m| m.len()) {
                    Ok(0) => empty += 1,
                    _ if setting(r, f) => {}
                    _ => {
                        other += 1;
                        saves += usize::from(!by_name(f));
                        its += usize::from(g.own.iter().any(|p| r.join(f).starts_with(p)));
                    }
                }
            }
        }
        out.own_alone = saves == 0 && its == 0;
        out.shipped = g.own.is_empty() && empty > 0 && other == 0;
        out.only_settings = g.own.is_empty() && !out.shipped && saves == 0;
    }
    // 5. The player's own folders and files (never left out).
    // They are walked on their own, so the list's folders never leave them out by filling the
    // file limit.
    let own_broad = [env.home.clone(), PathBuf::from("/")];
    let mut own = walk::Found { skip: env.never.clone(), ..Default::default() };
    for p in &g.own {
        if p.is_absolute() && !own_broad.contains(p) {
            walk::walk(&Pattern { base: p.clone(), rest: vec![], ci: false }, &own_broad, &mut own);
        }
    }
    // … and the same ones in the prefix the game uses now (Lodestar's find: it may be left out).
    out.moved = moved::moved(g, env, manifest, out.prefix_own);
    let mut now = walk::Found { skip: out.found.skip.clone(), ..Default::default() };
    for m in &out.moved {
        walk::walk(&Pattern { base: m.now.clone(), rest: vec![], ci: false }, &own_broad, &mut now);
    }
    out.own_or_moved = out.own_alone;
    out.own_alone &= now.roots.is_empty();
    for f in [own, now] {
        out.found.too_many |= f.too_many;
        out.found.skipped.extend(f.skipped);
        out.found.unread.extend(f.unread);
        for (root, files) in f.roots {
            out.found.roots.entry(root).or_default().extend(files);
        }
    }
    // 6. Never the backup folder or Lodestar's own: a root inside one goes, and a root holding one
    // (`~/.config` for a game's single file there) keeps its other files.
    for n in &env.never {
        out.found.roots.retain(|root, _| !root.starts_with(n));
        for (root, files) in out.found.roots.iter_mut() {
            if n.starts_with(root) {
                files.retain(|f| !root.join(f).starts_with(n));
            }
        }
    }
    out.found.unread.sort();
    out.found.unread.dedup();
    // Never Steam's login files, wherever they are (Steam for Windows in a prefix).
    for files in out.found.roots.values_mut() {
        files.retain(|f| !steam_secret(f));
    }
    out.found.roots.retain(|root, files| !files.is_empty() && root.parent().is_some());
    // A folder others share (home, `.config`, the folder of a file of the player's own) takes no
    // other save folder into itself: a restore writes only the game's own files there.
    let own_files = own_file_dirs(g.own.iter().chain(out.moved.iter().map(|m| &m.now)));
    out.found.merge_nested(|r| shared_folder(env, r) || own_files.iter().any(|d| d == r));
    for p in &g.own {
        let there = p.is_absolute()
            && !own_broad.contains(p)
            && out.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| r.join(f).starts_with(p)));
        if !there {
            out.own_missing.push(p.clone());
        }
    }
    out
}

/// With two Steams here, the one that has `g` and its accounts ([`sandbox::steam_of_two`]): the game sees nothing
/// of what the other one keeps for it.
fn its_steam(g: &GameInfo, env: &Env) -> Option<(PathBuf, Vec<String>)> {
    let root = sandbox::steam_of_two(g, env)?;
    let users = steam_user_ids(&root);
    Some((root, users))
}

/// A Steam game's Steam Cloud folders here (`userdata/<user>/<app id>/remote`, each Steam user).
pub(super) fn steam_cloud_dirs(g: &GameInfo, env: &Env) -> Vec<PathBuf> {
    let Some(id) = g.steam_appid else { return vec![] };
    let mut v = vec![];
    if let Some((root, users)) = its_steam(g, env) {
        return users.iter().map(|u| root.join("userdata").join(u).join(id.to_string()).join("remote")).collect();
    }
    for root in env.steam_roots.iter().chain(&g.steam_roots) {
        for u in env.steam_users.iter().chain(&g.steam_users) {
            v.push(root.join("userdata").join(u).join(id.to_string()).join("remote"));
        }
    }
    v
}

/// Folders in a prefix's user folders that are Wine's, Windows' or a launcher's, never a game's
/// saves (lower case; also anything named like [`NOT_SAVES_PARTS`]).
pub(super) const NOT_SAVES: &[&str] = &[
    "microsoft",
    "temp",
    "crashdumps",
    "crashreportclient",
    "nvidia",
    "nvidia corporation",
    "amd",
    "wine",
    "wine_gecko",
    "wine_mono",
    "packages",
    "connecteddevicesplatform",
    "comms",
    "history",
    "temporary internet files",
    "easyanticheat",
    "easyanticheat_eos",
    "mod.io",
    "unrealengine",
    "unrealenginelauncher",
    "epicgameslauncher",
    "cef",
    "steam",
    "origin",
    "ea desktop",
    "eadesktop",
    "ealaunchhelper",
    "ubisoft game launcher",
    "battle.net",
    "squirrel",
    "openal",
    "vulkan",
    "dxvk",
    "vkd3d",
    "nvapi",
    "programs",
    "publishers",
    "logs",
    "my music",
    "my pictures",
    "my videos",
    "desktop",
    "downloads",
];

/// Stores' and launchers' own folders (lower case, whole names): their logins, sessions and
/// caches, never a game's saves, wherever they are in a guessed folder ("Electronic Arts/EA
/// Desktop", "Rockstar Games/Social Club").
pub(super) const LAUNCHERS: &[&str] = &[
    "ea desktop",
    "eadesktop",
    "ea app",
    "ea core",
    "ealaunchhelper",
    "ubisoft game launcher",
    "ubisoft connect",
    "epicgameslauncher",
    "epic games launcher",
    "epic online services",
    "gog galaxy",
    "galaxyclient",
    "battle.net",
    "rockstar games launcher",
    "social club",
    "plariumplay",
    "riot client",
    "bethesda.net launcher",
    "xboxapp",
];

/// Names that are a store's or a launcher's folder only as a guessed folder itself: deeper in a
/// game's folder they are the game's own (`Saved/SaveGames/Steam/<id>`, Final Fantasy XV's
/// `Origin/savestorage`, a publisher's `Blizzard Entertainment/<game>`).
pub(super) const LAUNCHERS_TOP: &[&str] = &[
    "steam",
    "steamworks",
    "origin",
    "origin games",
    "uplay",
    "gog.com",
    "blizzard entertainment",
    "riot games",
    "plarium",
    "itch",
    "amazon games",
    "mozilla",
    "moonchild productions",
    "waterfox",
];

/// A web browser's storage folders (lower case): never taken from a guessed folder, at any depth.
const WEB_STORAGE: &[&str] = &[
    "local storage",
    "session storage",
    "indexeddb",
    "leveldb",
    "service worker",
    "blob_storage",
    "webstorage",
    "shared_proto_db",
];

/// The folders of a Chromium profile (an Electron or NW.js game's own web view): its storage,
/// caches and settings, never saves.
pub(super) const CHROMIUM_DIRS: &[&str] = &[
    "network",
    "local storage",
    "session storage",
    "indexeddb",
    "leveldb",
    "databases",
    "service worker",
    "blob_storage",
    "sessions",
    "shared_proto_db",
    "webstorage",
    "gpucache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "grshadercache",
    "shadercache",
    "graphitedawncache",
    "code cache",
    "crashpad",
    "extension state",
    "extensions",
    "local extension settings",
    "sync extension settings",
    "managed extension settings",
    "sync data",
    "file system",
    "platform notifications",
    "videodecodestats",
    "autofillstrikedatabase",
    "shared dictionary",
    "segmentation platform",
    "feature engagement tracker",
    "optimization_guide_hint_cache_store",
    "optimization_guide_model_metadata_store",
    "budgetdatabase",
    "commerce subscription db",
    "download service",
    "pepper data",
    "web applications",
    "partitions",
    "default",
    "dictionaries",
    "safe browsing",
    "safe browsing network",
    "browsermetrics",
    "persistentorigintrials",
    "site characteristics database",
    "gcm store",
    "accounts",
    "extension rules",
    "extension scripts",
    "webrtcvideostats",
    "trust tokens",
    "clientcertificates",
    "crowd deny",
    "certificaterevocation",
    "origintrials",
    "pkimetadata",
    "subresource filter",
    "widevinecdm",
    "hyphen-data",
];

/// Chromium's own files with an extension, right in its profile (lower case).
const CHROMIUM_FILES: &[&str] = &[
    "first_party_sets.db",
    "first_party_sets.db-journal",
    "heavy_ad_intervention_opt_out.db",
    "heavy_ad_intervention_opt_out.db-journal",
    "chrome_shutdown_ms.txt",
];

/// Whether `rel` (in a guessed folder) is a web browser's or a launcher's, wherever it is: in a
/// launcher's folder ([`LAUNCHERS`]) or a browser's storage ([`WEB_STORAGE`]), or a cookie file.
fn browser_or_launcher(rel: &Path) -> bool {
    let lower = |s: &std::ffi::OsStr| s.to_string_lossy().to_lowercase();
    let in_dir = rel.parent().into_iter().flat_map(Path::components).any(|c| {
        let d = lower(c.as_os_str());
        WEB_STORAGE.contains(&d.as_str()) || LAUNCHERS.contains(&d.as_str())
    });
    in_dir || rel.file_name().map(lower).unwrap_or_default().contains("cookie")
}

/// In a guessed folder that is an Electron or NW.js game's own Chromium profile, whether `rel`
/// (relative to the profile) may be a save: in a folder of its own that isn't Chromium's, or a
/// file right in the profile with an extension (Chromium's own files there have none:
/// `Preferences`, `Local State`, `Login Data` …).
fn chromium_game_file(rel: &Path) -> bool {
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    match parts.as_slice() {
        [name] => {
            rel.extension().is_some_and(|e| !e.eq_ignore_ascii_case("pma"))
                && !WEB_BROWSER_STORES.iter().any(|s| name.starts_with(s))
                && !BROWSER_PROFILE.contains(&name.as_str())
                && !CHROMIUM_FILES.contains(&name.as_str())
        }
        // Chromium's extensions' storage is `Storage/ext`; a game's own `storage` folder (Electron's
        // electron-json-storage) holds its saves.
        [dir, sub, ..] if dir == "storage" => sub != "ext",
        [dir, ..] => !CHROMIUM_DIRS.contains(&dir.as_str()),
        [] => false,
    }
}

/// NetEase's game SDK (UniSDK) in a prefix: its web view's state, its account and consent folders,
/// and its logs, next to the `UniSDK` folders (lower case). Its files may hold a login session.
pub(super) const NETEASE_SDK: &[&str] =
    &["unicompactview", "netease", "mpay", "cc", "ngconsentmanager", "cef", "unisdk"];

/// Whether NetEase's SDK is in this prefix user's folders (a `UniSDK…` or `netease` folder in
/// AppData): then its other folders there are never a game's saves.
fn netease_sdk(user: &Path) -> bool {
    ["AppData/Local", "AppData/Roaming"].iter().any(|place| {
        std::fs::read_dir(user.join(place)).into_iter().flatten().flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.starts_with("unisdk") || n == "netease"
        })
    })
}

/// Parts of a folder's name that say it is a launcher's, a library's or a log, not saves.
pub(super) const NOT_SAVES_PARTS: &[&str] =
    &["cache", "crash", "launcher", "sdk", "consent", "telemetry", "analytics", "updater"];

/// Files that mark a web browser's profile (a launcher's or an SDK's web view, with its cookies):
/// the profile's folder is never taken.
const BROWSER_PROFILE: &[&str] = &["cookies", "cookies-journal", "local state"];

/// Files that mark a Gecko (Firefox) profile, its logins and their key: the profile's folder is
/// never taken, not even a guessed folder's own.
const GECKO_PROFILE: &[&str] = &["cookies.sqlite", "key4.db", "logins.json", "places.sqlite", "cert9.db"];

/// Inside a guessed folder, sub-folders that are a program's logs, caches or a web view's stores,
/// not saves (whole names, lower case; also any name ending in "cache" or "sdk"). A game's own folder in a
/// publisher's may be named anything ("Crash Drive 3"), so parts of names don't count here.
const NOT_SAVES_INSIDE: &[&str] = &[
    "log",
    "logs",
    "crashes",
    "crashdumps",
    "crashreports",
    "crash reports",
    "launcher",
    "local storage",
    "session storage",
    "indexeddb",
    "blob_storage",
    "webview",
];

/// A web browser's own files in a profile (lower case, beginnings of names), never a game's save.
const WEB_BROWSER_STORES: &[&str] = &[
    "login data",
    "web data",
    "trust tokens",
    "transportsecurity",
    "network persistent state",
    "history",
    "visited links",
    "top sites",
    "current session",
    "current tabs",
    "last session",
    "last tabs",
];

/// Folders only a Chromium web view writes (lower case): never saves. With Chromium's
/// `Preferences` file beside one, the folder holding them is a profile; alone they may be a
/// game's embedded web view's (a Unity game's `GPUCache` beside its saves), so only they go.
const CHROMIUM_MARKS: &[&str] = &[
    "local storage",
    "session storage",
    "blob_storage",
    "gpucache",
    "code cache",
    "service worker",
    "shared_proto_db",
    "dawncache",
    "dawngraphitecache",
    "grshadercache",
];

/// Whether the folder `d` is named for the game (one of `names`): letters and digits alike, one
/// name holding the other ("Made Game" and `madegame`).
fn named_for(d: &Path, names: &[String]) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let Some(dir) = d.file_name().map(|n| norm(&n.to_string_lossy())).filter(|n| n.len() >= 3) else {
        return false;
    };
    names.iter().map(|n| norm(n)).filter(|n| n.len() >= 3).any(|n| n.contains(&dir) || dir.contains(&n))
}

/// Whether a web view's profile at `p` (relative to a guessed folder) is the folder's own: the
/// folder itself (Electron) or its `User Data` / `User Data/Default` (NW.js).
fn web_game_profile(p: &Path) -> bool {
    let parts: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.is_empty() || parts == ["user data"] || parts == ["user data", "default"]
}

/// Whether a file in a guessed folder (`rel`, relative to it) may be a save: not in a log or
/// cache folder, not a log or a crash dump.
fn guessed_save(rel: &Path) -> bool {
    let dirs = rel.parent().into_iter().flat_map(Path::components);
    let dir_ok = dirs.into_iter().all(|c| {
        let n = c.as_os_str().to_string_lossy().to_lowercase();
        !NOT_SAVES_INSIDE.contains(&n.as_str())
            && !n.ends_with("cache")
            && !n.ends_with("sdk")
            && !n.starts_with("webcache")
    });
    let ext = rel.extension().map(|e| e.to_string_lossy().to_lowercase());
    dir_ok && !matches!(ext.as_deref(), Some("log" | "dmp" | "tmp"))
}

/// A folder in a game's own prefix bigger than this is taken for a download or a cache, not saves.
const GUESS_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// The game's prefix is its alone: Steam's compat data for its app id, or a Heroic prefix no other
/// of Heroic's games uses. Its other folders can then be taken as the game's.
fn own_prefix(g: &GameInfo, env: &Env, prefix: &Path) -> bool {
    // A prefix Steam for Windows is in: Steam runs other games there. Wine's own prefix (and
    // umu's default one): anything run with Wine may use it.
    if g.steam_roots.iter().any(|r| r.starts_with(prefix)) || super::lutris::default_prefix(&env.home, prefix) {
        return false;
    }
    // A Lutris prefix no other game of Lutris's names.
    if g.lutris_id.is_some()
        && g.prefix_games == 1
        && g.launch_prefix.as_deref().is_some_and(|l| prefix == l || prefix == l.join("pfx"))
    {
        return true;
    }
    if let Some(id) = g.steam_appid {
        let compat = Path::new("steamapps/compatdata").join(id.to_string()).join("pfx");
        if prefix.ends_with(&compat) {
            return true;
        }
    }
    let Some(app) = &g.heroic_app else { return false };
    // Epic's own launcher's prefix for this game: named for it.
    if g.epic_launcher && env.epic.iter().any(|d| prefix == epic_launcher_prefix(d, app)) {
        return true;
    }
    let mut mine = false;
    let mut others = false;
    for dir in &env.heroic {
        let Ok(rd) = std::fs::read_dir(dir.join("GamesConfig")) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(key) = name.strip_suffix(".json") else { continue };
            let Some(p) = heroic_prefix(&e.path(), key, env) else { continue };
            if p == prefix || p.join("pfx") == prefix {
                if key == app { mine = true } else { others = true }
            }
        }
    }
    mine && !others
}

/// The `winePrefix` a Heroic game's settings file names.
fn heroic_prefix(file: &Path, app: &str, env: &Env) -> Option<PathBuf> {
    let b = std::fs::read(file).ok()?;
    let v = serde_json::from_slice::<serde_json::Value>(&b).ok()?;
    let cfg = v.get(app).unwrap_or(&v);
    let p = cfg.get("winePrefix")?.as_str()?;
    Some(match p.strip_prefix("~/") {
        Some(rest) => env.home.join(rest),
        None => PathBuf::from(p),
    })
}

/// Saves in a game's own prefix that the list doesn't name: each folder in its user folders'
/// AppData (Roaming, Local, LocalLow), Documents, Documents/My Games and Saved Games that isn't
/// Wine's, Windows', a launcher's or a library's, and holds at most [`GUESS_MAX_BYTES`]; never a
/// web browser's profile, and inside it no logs or caches ([`guessed_save`]). Only real
/// folders of the prefix: a link (Wine's Documents to the home folder's) leads to folders other
/// programs share, and is never taken.
fn guess(prefix: &Path, env: &Env, names: &[String], out: &mut walk::Found) {
    for u in prefix_users(prefix, env) {
        let user = prefix.join("drive_c/users").join(&u);
        let netease = netease_sdk(&user);
        for place in
            ["AppData/Roaming", "AppData/Local", "AppData/LocalLow", "Documents", "Documents/My Games", "Saved Games"]
        {
            let dir = user.join(place);
            let real = (0..=place.matches('/').count()).all(|i| {
                let part: PathBuf = place.split('/').take(i + 1).collect();
                walk::kind_of(&user.join(part)) == walk::Kind::Dir
            });
            if !real {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut found: Vec<PathBuf> = rd
                .flatten()
                .filter(|e| walk::kind_of(&e.path()) == walk::Kind::Dir)
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    !NOT_SAVES.contains(&n.as_str())
                        && !LAUNCHERS.contains(&n.as_str())
                        && !LAUNCHERS_TOP.contains(&n.as_str())
                        // Named like a launcher's, a cache or an SDK: not in the folders that hold
                        // games' own folders (Documents, My Games, Saved Games), nor a folder
                        // named for the game ("Crash Drive 3").
                        && (!place.starts_with("AppData")
                            || !NOT_SAVES_PARTS.iter().any(|p| n.contains(p))
                            || named_for(&e.path(), names))
                        && !(place == "Documents" && n == "my games")
                        && !(netease && NETEASE_SDK.iter().any(|s| n == *s || n.starts_with("unisdk")))
                })
                .map(|e| e.path())
                .collect();
            found.sort();
            for d in found {
                // What the player left out isn't read nor counted (a big mods folder in it).
                let mut one = walk::Found { skip: out.skip.clone(), ..Default::default() };
                walk::walk(&Pattern { base: d.clone(), rest: vec![], ci: false }, &[], &mut one);
                // A web browser's profile (the folder holding its cookies; above `Network`), or a
                // Gecko one: left out whole, the game's saves beside it kept.
                let all: Vec<&PathBuf> = one.roots.values().flatten().collect();
                let name = |f: &Path| f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                // A Gecko profile's other half (in `Local`: `Profiles/<x>/cache2`, `startupCache`)
                // has none of those files: told by its cache folders.
                let is = |p: &Path, n: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n));
                let gecko_cache = |f: &&&PathBuf| {
                    f.ancestors().skip(1).any(|a| {
                        (is(a, "cache2") || is(a, "startupcache"))
                            && a.parent().and_then(Path::parent).is_some_and(|pp| is(pp, "profiles"))
                    })
                };
                let gecko: Vec<PathBuf> = all
                    .iter()
                    .filter(|f| GECKO_PROFILE.contains(&name(f).as_str()))
                    .filter_map(|f| f.parent().map(Path::to_path_buf))
                    .chain(all.iter().filter(gecko_cache).filter_map(|f| {
                        f.ancestors().find(|a| a.parent().is_some_and(|pp| is(pp, "profiles"))).map(Path::to_path_buf)
                    }))
                    .collect();
                // A Chromium profile is told by its files (cookies, `Local State`), or by its
                // structure: a folder only a web view writes (`Local Storage`, `blob_storage` …)
                // with Chromium's `Preferences` file beside it, at any depth.
                let mark = |a: &Path| {
                    a.file_name().is_some_and(|n| CHROMIUM_MARKS.contains(&n.to_string_lossy().to_lowercase().as_str()))
                };
                let web_view = |f: &Path| f.ancestors().skip(1).any(mark);
                let preferences = |d: &Path| all.iter().any(|f| f.parent() == Some(d) && name(f) == "preferences");
                let profiles: Vec<PathBuf> = all
                    .iter()
                    .filter(|f| BROWSER_PROFILE.contains(&name(f).as_str()))
                    .filter_map(|f| {
                        let d = f.parent()?;
                        let net = d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("network"));
                        Some(if net { d.parent()? } else { d }.to_path_buf())
                    })
                    .chain(all.iter().filter_map(|f| {
                        f.ancestors()
                            .skip(1)
                            .find(|a| mark(a))
                            .and_then(Path::parent)
                            .filter(|d| preferences(d))
                            .map(Path::to_path_buf)
                    }))
                    .collect();
                // A guessed folder that is itself a Chromium profile, named for the game, is an
                // Electron or NW.js game's: only its files outside Chromium's own may be saves. One
                // named otherwise is another program's (a launcher, with its logins and session):
                // left out whole. Web storage never is taken (add the folder by hand for a game
                // that keeps its saves there).
                let the_games = named_for(&d, names);
                for files in one.roots.values_mut() {
                    files.retain(|f| {
                        if !guessed_save(f)
                            || browser_or_launcher(f)
                            || web_view(f)
                            || gecko.iter().any(|p| f.starts_with(p))
                        {
                            return false;
                        }
                        match profiles.iter().filter(|p| f.starts_with(p)).max_by_key(|p| p.components().count()) {
                            None => true,
                            Some(p) if the_games && web_game_profile(p) => {
                                f.strip_prefix(p).is_ok_and(chromium_game_file)
                            }
                            Some(_) => false,
                        }
                    });
                }
                one.roots.retain(|_, fs| !fs.is_empty());
                let bytes: u64 = one
                    .roots
                    .iter()
                    .flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)))
                    .filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.len()))
                    .sum();
                if one.too_many || bytes > GUESS_MAX_BYTES {
                    log::debug!(
                        "save backups: a big folder in a game's own prefix isn't taken for saves: {bytes} bytes"
                    );
                    continue;
                }
                if !one.roots.is_empty() {
                    out.unread.extend(one.unread);
                }
                for (root, files) in one.roots {
                    out.roots.entry(root).or_default().extend(files);
                }
            }
        }
    }
}

/// What keeps the game's saves in its cloud, as the player may back its games up anyway.
pub fn cloud_source(l: &Located, g: &GameInfo) -> Option<crate::saves::CloudSource> {
    l.cloud.and_then(|c| crate::saves::CloudSource::of(c, g.syncs == Syncs::Heroic))
}

/// Why the game is left out of a backup of many games, or after playing (`backed`: the cloud
/// sources the player backs up anyway): its store keeps its saves in its cloud. Never when the
/// player added a save folder of their own for it.
pub fn left_out(l: &Located, g: &GameInfo, backed: &[crate::saves::CloudSource]) -> Option<&'static str> {
    let source = cloud_source(l, g)?;
    l.cloud.filter(|_| !backed.contains(&source) && g.own.is_empty())
}

/// A folder other programs keep their files in too: the home folder, `.config`, `.local/share`
/// (or above them), or one holding the backup folder or Lodestar's own. A save folder there is
/// the game's only file by file.
pub fn shared_folder(env: &Env, d: &Path) -> bool {
    env.home.starts_with(d)
        || env.xdg_config.starts_with(d)
        || env.xdg_data.starts_with(d)
        || sandbox::shared(env, d)
        || env.never.iter().chain(&env.backups).any(|n| n.starts_with(d))
}

/// The folders of the player's own files (`own`; not their folders): such a folder may hold
/// anything else, so it is the game's only file by file.
pub fn own_file_dirs<'a>(own: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    own.filter(|p| p.is_absolute() && walk::kind_of(p) == walk::Kind::File)
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect()
}

/// Where a game may keep its saves, for checking a backup's folders before a restore.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The list's paths for it.
    pub patterns: Vec<Pattern>,
    /// Folders all its own: its prefix, its install folder, the player's folders for it, and the
    /// save folders found now (not those in folders others share).
    pub dirs: Vec<PathBuf>,
    /// Save folders that are the game's only file by file ([`shared_folder`], the folders of
    /// the player's own files), and its files there: the ones found now and the player's own.
    pub shared: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    /// An emulated game: its emulator's folders hold other games' saves too, so every folder is
    /// its only file by file.
    pub emu: Option<super::emu::Saves>,
    /// Its folders named for its number.
    pub numbered: Numbered,
    /// This computer's shared folders (see [`shared_folder`]).
    pub env: Env,
}

impl Places {
    /// `root` is one of the game's save folders (or inside one of its own folders). A shared
    /// one ([`Places::shared_root`]) never is: its files are checked one by one.
    pub fn hold(&self, root: &Path) -> bool {
        !self.shared_root(root)
            && (self.dirs.iter().any(|d| root.starts_with(d))
                || self.patterns.iter().any(|p| p.holds(root))
                || self.numbered.holds(root))
    }

    /// A save folder that is the game's only file by file: each file a restore puts there must be
    /// one of [`Places::holds_file`].
    pub fn shared_root(&self, root: &Path) -> bool {
        self.emu.is_some() || shared_folder(&self.env, root) || self.shared.iter().any(|s| s == root)
    }

    /// `file` is one of the game's: found there now, the player's own, one the list names, or in
    /// a folder of the game's own (its prefix, a list's folder) that others don't share.
    pub fn holds_file(&self, file: &Path) -> bool {
        if let Some(e) = &self.emu {
            return e.holds(file);
        }
        if self.files.iter().any(|f| f == file) || self.patterns.iter().any(|p| p.holds(file)) {
            return true;
        }
        // In a folder of its own, or anywhere below a folder the list names for it.
        file.parent().is_some_and(|d| {
            !shared_folder(&self.env, d)
                && (self.dirs.iter().any(|x| d.starts_with(x))
                    || self.numbered.holds(d)
                    || d.ancestors().any(|a| self.patterns.iter().any(|p| p.holds(a))))
        })
    }
}

/// The game's own folders (its install folder, a Lutris game's .exe folder) that a restore may
/// write anywhere in. One that is a whole library or home isn't the game's own; nor, in a prefix
/// others share, one that holds the prefix's drive or its users' or Windows' folders (a game
/// installed into the prefix itself, or with its .exe right in `drive_c`).
pub fn game_folders(l: &Located, env: &Env) -> Vec<PathBuf> {
    let shared = l.prefix.as_deref().filter(|_| !l.prefix_own);
    l.folders
        .iter()
        .filter(|d| {
            !env.steam_libraries.contains(d) && **d != env.home && !shared.is_some_and(|p| in_shared_drive(p, d))
        })
        .cloned()
        .collect()
}

/// The one of the game's folders `path` is in, for its name (`<base>/…`): its install folder, else (a
/// Lutris game added by hand has only its .exe) the outermost of the others. `folders`: [`game_folders`].
pub fn base_of(install: Option<&Path>, folders: &[PathBuf], path: &Path) -> Option<PathBuf> {
    match install {
        Some(d) => Some(d.to_path_buf()),
        None => outermost(folders).into_iter().find(|d| path.starts_with(d)).cloned(),
    }
}

/// The folders that are in none of the others.
pub fn outermost(folders: &[PathBuf]) -> Vec<&PathBuf> {
    folders.iter().filter(|d| !folders.iter().any(|o| o != *d && d.starts_with(o))).collect()
}

/// Whether `d`, in the prefix others share `prefix`, isn't a game's own folder: it holds the
/// prefix's drive, is one of the drive's folders that hold many programs (`Program Files`,
/// `Games` …; a game's own `drive_c/FALLOUT2` is fine), or is in its users' or Windows' folders.
fn in_shared_drive(prefix: &Path, d: &Path) -> bool {
    let c = prefix.join("drive_c");
    let many = d.parent() == Some(c.as_path())
        && d.file_name().is_some_and(|n| SHARED_DRIVE_FOLDERS.contains(&n.to_string_lossy().to_lowercase().as_str()));
    c.starts_with(d) || many || d.starts_with(c.join("users")) || d.starts_with(c.join("windows"))
}

/// Folders right in a prefix's drive that hold many programs (lower case).
pub(super) const SHARED_DRIVE_FOLDERS: &[&str] =
    &["program files", "program files (x86)", "programdata", "games", "gog games", "users", "windows"];

/// Where `g` may keep its saves.
pub fn places(g: &GameInfo, env: &Env, manifest: Option<&Manifest>) -> Places {
    if let Some(e) = &g.emu {
        return Places { emu: Some(e.saves(&g.own)), env: env.clone(), ..Default::default() };
    }
    let g = &*resolved(g, env);
    let l = locate(g, env, manifest);
    let mut out = Places::default();
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    if let Some(entry) = manifest.and_then(|m| m.find(g.steam_appid, g.gog_id, &names)) {
        out.patterns = patterns(entry, g, env, l.prefix.as_deref(), l.prefix_own).0;
    }
    // A prefix the game shares with others holds their saves too: only the folders found there.
    let shared_prefix = l.prefix.as_deref().filter(|_| !l.prefix_own);
    out.dirs.extend(l.prefix.clone().filter(|_| l.prefix_own));
    // Its Steam Cloud folders, also once emptied (a restore is wanted most then).
    out.dirs.extend(steam_cloud_dirs(g, env));
    out.dirs.extend(game_folders(&l, env));
    // The player's own folders, and their files: that file, in its folder. One that is gone (when
    // a restore is wanted most) may have been either.
    let own: Vec<&PathBuf> = g.own.iter().chain(l.moved.iter().map(|m| &m.now)).collect();
    out.shared = own_file_dirs(own.iter().copied());
    // A folder a list's path starts at in a prefix others share (`<winAppData>` for
    // `<winAppData>/game.sav`) is the game's only for the list's files there.
    if let Some(p) = shared_prefix {
        out.shared.extend(out.patterns.iter().filter(|pat| pat.base.starts_with(p)).map(|pat| pat.base.clone()));
    }
    for p in own.into_iter().filter(|p| p.is_absolute()) {
        let kind = walk::kind_of(p);
        if kind != walk::Kind::File && !shared_folder(env, p) {
            out.dirs.push(p.clone());
        }
        if kind == walk::Kind::File {
            out.files.push(p.clone());
        } else if kind == walk::Kind::Missing {
            out.files.push(p.clone());
            out.shared.extend(p.parent().filter(|d| d.parent().is_some()).map(Path::to_path_buf));
        }
    }
    out.env = env.clone();
    // (Whatever a store's cloud keeps now: a backup may have such a folder.)
    if let (Some(m), Some(p)) = (manifest, l.prefix.as_deref())
        && let Some(entry) = m.find(g.steam_appid, g.gog_id, &names).filter(|_| g.steam_appid.is_none())
    {
        out.numbered = Numbered::of(m, entry, p, env);
        out.numbered.settle(g, entry, m, p, env);
    }
    for (root, files) in l.found.roots {
        if out.shared_root(&root) {
            out.files.extend(files.iter().map(|f| root.join(f)));
            out.shared.push(root);
        } else {
            out.dirs.push(root);
        }
    }
    out
}

/// The game's prefix: the one set for it ([`set_prefix`]), else the prefix its install folder is in.
pub fn prefix_of(g: &GameInfo, env: &Env) -> Option<PathBuf> {
    set_prefix(g, env).ok().or_else(|| install_prefix(g))
}

/// The prefix a game runs in now, for a restore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefixNow {
    At(PathBuf),
    /// It is set to run in this one, which isn't there yet (made when the game first starts):
    /// never taken for the one its install folder may still be in.
    NotYet(PathBuf),
    Unknown,
}

pub fn prefix_now(g: &GameInfo, env: &Env) -> PrefixNow {
    // The one it is started in (Steam's: in the library it is installed in) is it, there or not:
    // one of an earlier library or of its install folder isn't.
    if let Some(p) = &g.launch_prefix {
        let there = [p.clone(), p.join("pfx")].into_iter().find(|p| is_prefix(p));
        return there.map_or_else(|| PrefixNow::NotYet(p.clone()), PrefixNow::At);
    }
    match set_prefix(g, env) {
        Ok(p) => PrefixNow::At(p),
        Err(Some(p)) => PrefixNow::NotYet(p),
        Err(None) => install_prefix(g).map_or(PrefixNow::Unknown, PrefixNow::At),
    }
}

fn is_prefix(p: &Path) -> bool {
    p.join("drive_c").is_dir()
}

/// The prefix the game's install folder is in.
fn install_prefix(g: &GameInfo) -> Option<PathBuf> {
    let dir = g.install_dir.as_ref()?;
    crate::addgame::prefix_of(&dir.join("x")).filter(|p| is_prefix(p))
}

/// The prefix set for the game: its launch's, Steam's compat data for its app id, Heroic's setting.
/// Err: the one Heroic has for it but isn't there, if any.
fn set_prefix(g: &GameInfo, env: &Env) -> Result<PathBuf, Option<PathBuf>> {
    let mut missing = None;
    // umu and Proton keep Wine's prefix in `pfx`.
    if let Some(p) =
        g.launch_prefix.as_ref().and_then(|p| [p.clone(), p.join("pfx")].into_iter().find(|p| is_prefix(p)))
    {
        return Ok(p);
    }
    if let Some(id) = g.steam_appid {
        for lib in &env.steam_libraries {
            let p = lib.join("steamapps/compatdata").join(id.to_string()).join("pfx");
            if is_prefix(&p) {
                return Ok(p);
            }
        }
    }
    // Epic's own launcher keeps each game's Proton prefix under its data folder.
    if let Some(app) = g.heroic_app.as_ref().filter(|a| g.epic_launcher && !a.starts_with('.')) {
        for dir in &env.epic {
            let p = epic_launcher_prefix(dir, app);
            if is_prefix(&p) {
                return Ok(p);
            }
        }
    }
    if let Some(app) = &g.heroic_app {
        for dir in &env.heroic {
            if let Some(p) = heroic_prefix(&dir.join("GamesConfig").join(format!("{app}.json")), app, env) {
                // Heroic's Proton prefixes keep Wine's in `pfx`; umu makes that a link to the prefix
                // itself, and nothing is ever restored through a link.
                let pfx = p.join("pfx");
                let linked = walk::kind_of(&pfx) == walk::Kind::Other && is_prefix(&p);
                for cand in if linked { [p.clone(), pfx] } else { [pfx, p.clone()] } {
                    if is_prefix(&cand) {
                        return Ok(cand);
                    }
                }
                missing.get_or_insert(p);
            }
        }
    }
    // itch's one prefix, whatever game it is.
    if g.itch && g.windows == Some(true) {
        let p = itch_prefix(g, env);
        if is_prefix(&p) {
            return Ok(p);
        }
    }
    Err(missing)
}

/// The prefix the itch app runs `g`, a Windows game, in: the same for all its games. Its Flatpak has one of its
/// own; else it is Wine's.
pub fn itch_prefix(g: &GameInfo, env: &Env) -> PathBuf {
    if sandbox::flatpak_itch(g, env) { sandbox::ITCH.dir(env).join("data/wine") } else { env.home.join(".wine") }
}

/// The Proton prefix Epic's own launcher (data folder `dir`) runs the game `app` in.
fn epic_launcher_prefix(dir: &Path, app: &str) -> PathBuf {
    dir.join("compat/compatdata").join(app).join("pfx")
}

/// The user folders in a prefix (`steamuser`, the login name, any other but Public); the names
/// Wine and Proton use when it has none yet.
pub(super) fn prefix_users(prefix: &Path, env: &Env) -> Vec<String> {
    let mut v = user_dirs(prefix);
    if v.is_empty() {
        v.push("steamuser".into());
        if !env.user.is_empty() {
            v.push(env.user.clone());
        }
    }
    v
}

/// The user folders that are in a prefix (any but Public; a link to one isn't another).
pub(crate) fn user_dirs(prefix: &Path) -> Vec<String> {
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
    v
}

/// Windows' own folders in a prefix's user folder that may be links (Wine links `Documents` to the
/// home folder's; Proton links the Windows XP names to today's).
const SHELL: &[&str] = &["Documents", "My Documents", "Saved Games", "AppData", "Application Data", "Local Settings"];

/// `user` (a prefix's `drive_c/users/<name>`) joined with Windows' own folder names
/// (`Documents`, `AppData/Roaming`, the XP names `My Documents`, `Application Data` …), each
/// looked up without case. A link among these names is followed once, here, to the folder it names:
/// Wine links `Documents` to the home folder's, and Proton links the XP names to today's, so a
/// folder reached by two names is the same folder and is looked at once. Nothing below these
/// names is ever followed. None when it isn't a folder.
pub(crate) fn shell_dir(user: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut p = user.to_path_buf();
    for part in parts {
        let exact = p.join(part);
        let next = match walk::kind_of(&exact) {
            walk::Kind::Missing => walk::find_ci(&p, part)?,
            _ => exact,
        };
        let meta = std::fs::symlink_metadata(&next).ok()?;
        p = if meta.is_dir() {
            next
        } else if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&next).ok()?;
            let t = if target.is_absolute() {
                std::fs::canonicalize(&target).ok()?
            } else {
                // Inside the prefix (`My Documents` → `./Documents`): by name, each folder on the
                // way a real one of the prefix's drive, never a second link.
                let mut t = p.clone();
                for c in target.components() {
                    match c {
                        std::path::Component::ParentDir => {
                            t.pop();
                        }
                        std::path::Component::Normal(n) => t.push(n),
                        _ => {}
                    }
                }
                let drive = user.parent().and_then(Path::parent)?;
                let rel = t.strip_prefix(drive).ok()?;
                let mut at = drive.to_path_buf();
                for c in rel.components() {
                    at.push(c);
                    if walk::kind_of(&at) != walk::Kind::Dir {
                        return None;
                    }
                }
                t
            };
            if walk::kind_of(&t) != walk::Kind::Dir {
                return None;
            }
            t
        } else {
            return None;
        };
    }
    Some(p)
}

/// [`shell_dir`], and when the folder (or its last parts) isn't there yet, where Windows would make
/// it. None when something that isn't a folder is in its place.
pub(crate) fn shell_place(user: &Path, parts: &[&str]) -> Option<PathBuf> {
    let (n, mut p) =
        (0..=parts.len()).rev().find_map(|n| Some((n, shell_dir(user, &parts[..n]).filter(|d| d.is_dir())?)))?;
    let Some(next) = parts.get(n) else { return Some(p) };
    if walk::kind_of(&p.join(next)) != walk::Kind::Missing || walk::find_ci(&p, next).is_some() {
        return None;
    }
    p.extend(&parts[n..]);
    Some(p)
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
    allowed_for(f, os, &[])
}

/// [`allowed`], for a game from one of `stores` (the list's names; none: from any store).
fn allowed_for(f: &super::manifest::FileEntry, os: &str, stores: &[&str]) -> bool {
    f.when.is_empty()
        || f.when.iter().any(|w| {
            w.os.as_deref().is_none_or(|o| o == os)
                && w.store.as_deref().is_none_or(|s| stores.is_empty() || stores.contains(&s))
        })
}

/// What the list says of the registry for the Windows version of a game: its Mac and Linux files
/// say nothing about that one.
fn in_registry(m: &Manifest, g: &GameInfo, names: &[&str]) -> Option<InRegistry> {
    let here = |f: &super::manifest::FileEntry| f.is_save() && allowed_for(f, "windows", g.stores);
    let entry = m
        .find(g.steam_appid, g.gog_id, names)
        .or_else(|| m.find_registry_only(g.steam_appid, g.gog_id, names))
        .filter(|e| e.registry.iter().any(here))?;
    let file = |f: &super::manifest::FileEntry| here(f) && !f.path.starts_with("<xdg");
    Some(if entry.files.iter().any(file) { InRegistry::Part } else { InRegistry::All })
}

/// The list's names for the store a game is from (`when: store:`); none when it isn't a store
/// the list names.
pub fn list_stores(source: crate::model::Source) -> &'static [&'static str] {
    use crate::model::Source;
    match source {
        Source::Steam => &["steam"],
        Source::Gog => &["gog", "gogGalaxy"],
        Source::Epic => &["epic", "legendary"],
        Source::Ea => &["ea", "origin"],
        Source::Ubisoft => &["uplay"],
        Source::Amazon => &["prime"],
        _ => &[],
    }
}

/// The list's paths of `entry` as patterns for this game, and the whole folders that are never
/// saves by themselves.
fn patterns(
    entry: &Entry,
    g: &GameInfo,
    env: &Env,
    prefix: Option<&Path>,
    prefix_own: bool,
) -> (Vec<Pattern>, Vec<PathBuf>) {
    let mut pats = vec![];
    let mut broad = vec![env.home.clone(), env.xdg_data.clone(), env.xdg_config.clone(), PathBuf::from("/")];
    // (A Linux game's, in its launcher's Flatpak too.)
    let app = sandbox::of(g, env, prefix);
    let linux_at = |what: sandbox::In, players: &PathBuf, rest: &str| match app {
        Some(a) => a.listed(env, what, rest),
        None => vec![(players.clone(), rest.to_string())],
    };
    let steam_users: Vec<&String> = env.steam_users.iter().chain(&g.steam_users).collect();
    let its_steam = its_steam(g, env);
    let game_dir = entry
        .install_dirs
        .first()
        .cloned()
        .or_else(|| {
            g.install_dir
                .as_ref()
                .or(g.bases.last())
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| entry.name.clone());
    let store_id = g.steam_appid.or(g.gog_id).map(|i| i.to_string()).unwrap_or_else(|| "*".into());
    // <root>: the store's folder: Steam's roots (for a Steam game, or one from no store the list
    // names), and the game's library; <base>: the install folder.
    let steam = g.stores.is_empty() || g.stores.contains(&"steam");
    let mut roots: Vec<PathBuf> =
        if steam { env.steam_roots.iter().chain(&g.steam_roots).cloned().collect() } else { vec![] };
    if let Some(d) = &g.install_dir {
        let lib = match d.parent() {
            Some(common) if common.ends_with("steamapps/common") => common.parent().and_then(Path::parent),
            // Ubisoft Connect: `<launcher>/games/<game>`, its saves in `<launcher>/savegames`.
            Some(games)
                if g.stores.contains(&"uplay")
                    && games.file_name().is_some_and(|n| n.eq_ignore_ascii_case("games")) =>
            {
                games.parent()
            }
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
        let mut path = f.path.replace('\\', "/");
        // Steam's own folder for its accounts, written out: in each Steam that is here.
        let written = ["<xdgData>/Steam/", "<home>/.local/share/Steam/", "<home>/.steam/steam/", "<home>/.steam/root/"];
        if let Some(own) = written.iter().find_map(|w| path.strip_prefix(w)).filter(|p| p.starts_with("userdata/"))
            && !env.steam_roots.is_empty()
            && allowed_for(f, "linux", g.stores)
        {
            path = format!("<root>/{own}");
        }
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
        let mut add = |bases: Vec<PathBuf>, rest: &str, ci: bool, user: &str, broad: &mut Vec<PathBuf>| {
            for b in bases {
                broad.push(b.clone());
                let r = fill(rest, user);
                if r.contains('<') {
                    // A placeholder Lodestar doesn't know: not guessed.
                    continue;
                }
                let pat = Pattern::new(b, &r, ci);
                // The same folder by two names (Windows XP's and today's) is looked at once.
                if !pats.contains(&pat) {
                    pats.push(pat);
                }
            }
        };
        let win = allowed_for(f, "windows", g.stores);
        let linux = allowed_for(f, "linux", g.stores);
        // `<root>` and `<base>` are the store's and the game's folders, whatever the OS: only the
        // store counts.
        let store = f.when.is_empty()
            || f.when.iter().any(|w| w.store.as_deref().is_none_or(|s| g.stores.is_empty() || g.stores.contains(&s)));
        // A path for Steam (or for no store in particular) holds Steam's user id.
        let steam_path = steam
            && (f.when.iter().all(|w| w.store.is_none()) || f.when.iter().any(|w| w.store.as_deref() == Some("steam")));
        match head.as_str() {
            "<base>" | "<root>" if !store => {}
            // Never a folder of a prefix others share that isn't the game's own (the prefix itself,
            // when it is the game's folder in Lutris): the list's `<base>/**` would take it all.
            "<base>" => add(
                g.install_dir
                    .iter()
                    .chain(&g.bases)
                    .filter(|d| prefix.filter(|_| !prefix_own).is_none_or(|p| !in_shared_drive(p, d)))
                    .cloned()
                    .collect(),
                &rest,
                // (Also before a Windows game's prefix is made.)
                prefix.is_some() || g.ignores_case(false),
                &env.user,
                &mut broad,
            ),
            "<root>" if steam_path && rest.starts_with("userdata/") && its_steam.is_some() => {
                let (root, users) = its_steam.clone().unwrap_or_default();
                let filled = users.iter().map(|id| rest.replacen("<storeUserId>", id, 1));
                let all: Vec<String> = if users.is_empty() { vec![rest.clone()] } else { filled.collect() };
                for rest in all {
                    add(vec![root.clone()], &rest, false, &env.user, &mut broad);
                }
            }
            // Steam's user ids filled in, so a match is the game's own folder, not all of `userdata`.
            "<root>" if steam_path && rest.contains("<storeUserId>") && !steam_users.is_empty() => {
                // Only the first is Steam's (`…/remote/<storeUserId>/Saves`: a later one is
                // another service's id, matched as any folder).
                for id in &steam_users {
                    add(roots.clone(), &rest.replacen("<storeUserId>", id, 1), false, &env.user, &mut broad);
                }
            }
            "<root>" => add(roots.clone(), &rest, false, &env.user, &mut broad),
            "<xdgData>" if linux => {
                for (d, rest) in linux_at(sandbox::In::Data, &env.xdg_data, &rest) {
                    add(vec![d], &rest, false, &env.user, &mut broad);
                }
            }
            "<xdgConfig>" if linux => {
                for (d, rest) in linux_at(sandbox::In::Config, &env.xdg_config, &rest) {
                    add(vec![d], &rest, false, &env.user, &mut broad);
                }
            }
            "<home>" => {
                if linux {
                    for (d, rest) in linux_at(sandbox::In::Home, &env.home, &rest) {
                        add(vec![d], &rest, false, &env.user, &mut broad);
                    }
                }
                if win && let Some(p) = prefix {
                    for u in &users {
                        let user = p.join("drive_c/users").join(u);
                        // `<home>/Documents/…`: Windows' own folder, which Wine may have made a link.
                        let (first, after) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
                        if SHELL.iter().any(|s| s.eq_ignore_ascii_case(first)) {
                            let dir = shell_place(&user, &[first]);
                            add(dir.into_iter().collect(), after, true, u, &mut broad);
                        } else {
                            add(vec![user], &rest, true, u, &mut broad);
                        }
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
                        let user = c.join("users").join(u);
                        let mut bases: Vec<PathBuf> = vec![];
                        for s in per_user {
                            let parts: Vec<&str> = s.split('/').collect();
                            if let Some(b) = shell_dir(&user, &parts).filter(|b| !bases.contains(b)) {
                                bases.push(b);
                            }
                        }
                        // Not made yet: where Windows makes it, so a restore may.
                        if bases.is_empty()
                            && let Some(s) = per_user.first()
                        {
                            bases.extend(shell_place(&user, &s.split('/').collect::<Vec<_>>()));
                        }
                        add(bases, &rest, true, u, &mut broad);
                    }
                } else {
                    let base = match h {
                        "<winPublic>" => c.join("users/Public"),
                        "<winProgramData>" => c.join("ProgramData"),
                        "<winDir>" => c.join("windows"),
                        _ => continue,
                    };
                    add(vec![base], &rest, true, &env.user, &mut broad);
                }
            }
            h if win && (h.eq_ignore_ascii_case("C:")) => {
                if let Some(p) = prefix {
                    add(vec![p.join("drive_c")], &rest, true, &env.user, &mut broad);
                }
            }
            _ => {}
        }
    }
    (pats, broad)
}

/// [`portable`], also for a folder in the Flatpak of the game's launcher (`app`): `<xdgData>/…`,
/// `<xdgConfig>/…`, `<launcherHome>/…`.
pub fn portable_in(
    app: Option<&sandbox::App>,
    root: &Path,
    prefix: Option<&Path>,
    base: Option<&Path>,
    env: &Env,
) -> String {
    let named = [prefix, base].into_iter().flatten().any(|d| root.starts_with(d));
    let its = app.filter(|_| !named).and_then(|a| a.portable(env, root));
    its.unwrap_or_else(|| portable(root, prefix, base, &env.home))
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
            steam_main: Some(4242),
            gog: vec![],
            steam_cloud: true,
            cloud: vec!["steam".into()],
            registry: vec![],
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
            ..Default::default()
        };
        Home { _t: t, env, lib: steam }
    }

    /// [`steam_game`], also named for the Electron and NW.js profiles the tests make.
    fn electron_game(h: &Home) -> GameInfo {
        GameInfo { names: vec!["Made-up Quest".into(), "Made Game".into(), "NW Game".into()], ..steam_game(h) }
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
            ..Default::default()
        });
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert!(l.known);
        assert_eq!(l.cloud, None, "a game from no store");
        // The list says Steam Cloud keeps its saves, but only files in folders Steam Auto-Cloud
        // marks are kept there (Terraria keeps a character there only when the player asks).
        let g = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        let cloud = |g: &GameInfo| {
            let l = locate(g, &h.env, Some(&m));
            (l.cloud, l.cloud_unsynced)
        };
        assert_eq!(cloud(&g), (None, Some("steam")));
        touch(&saves.join("steam_autocloud.vdf"));
        assert_eq!(cloud(&g), (None, Some("steam")), "its settings file isn't kept there");
        touch(&pfx.join("drive_c/users/steamuser/Documents/My Games/MadeUp/steam_autocloud.vdf"));
        assert_eq!(cloud(&g), (Some("steam"), None));
        assert_eq!(l.prefix.as_deref(), Some(pfx.as_path()));
        assert!(l.found.roots[&saves].contains(Path::new("slot1.sav")), "{:?}", l.found.roots);
        assert_eq!(l.found.roots.len(), 2);
    }

    /// Steam Cloud is judged on the save files: a settings folder the list names beside them
    /// (Cyberpunk 2077's) doesn't make a game Steam keeps the saves of a game to back up; local
    /// saves Steam doesn't keep (Terraria's) do.
    #[test]
    fn steam_cloud_is_judged_on_the_save_files() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        let saves = user.join("Saved Games/MadeUp");
        touch(&saves.join("s1.sav"));
        touch(&saves.join("steam_autocloud.vdf"));
        let settings = user.join("AppData/Local/MadeUp");
        touch(&settings.join("UserSettings.json"));
        let tagged = |path: &str, tag: &str| FileEntry {
            path: path.into(),
            tags: vec![tag.into()],
            when: vec![When { os: Some("windows".into()), store: None }],
        };
        let list = |files: Vec<FileEntry>| {
            Manifest::new(Data { games: vec![Entry { files, ..entry(&[]) }], ..Default::default() })
        };
        let m = list(vec![tagged("<home>/Saved Games/MadeUp", "save"), tagged("<winLocalAppData>/MadeUp", "config")]);
        let g = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(l.found.roots.len(), 2);
        assert_eq!((l.cloud, l.cloud_unsynced), (Some("steam"), None));
        // In its own prefix, files the list doesn't name beside the saves (The Witcher 3's .json)
        // don't change that.
        touch(&saves.join("s1.json"));
        let witcher = list(vec![tagged("<home>/Saved Games/MadeUp/*.sav", "save")]);
        let l = locate(&g, &h.env, Some(&witcher));
        assert_eq!(l.found.roots[&saves].iter().collect::<Vec<_>>(), [Path::new("s1.sav")]);
        assert_eq!(l.cloud, Some("steam"));
        // Two games saving right in one folder of a prefix several share: the other's mark there
        // doesn't count for this game's file, and a game with some saves Steam keeps says so.
        let wine = h.env.home.join("Games/steam-shared");
        touch(&wine.join("drive_c/windows/win.ini"));
        let wu = wine.join("drive_c/users/steamuser");
        let shared_dir = wu.join("AppData/Roaming/MMFApplications");
        touch(&shared_dir.join("b.ini"));
        touch(&shared_dir.join("a.ini"));
        touch(&shared_dir.join("steam_autocloud.vdf"));
        touch(&wu.join("Saved Games/MadeUp/s1.sav"));
        touch(&wu.join("Saved Games/MadeUp/steam_autocloud.vdf"));
        let mmf = list(vec![
            tagged("<winAppData>/MMFApplications/b.ini", "save"),
            tagged("<home>/Saved Games/MadeUp", "save"),
        ]);
        let in_wine = GameInfo { launch_prefix: Some(wine.clone()), ..g.clone() };
        let l = locate(&in_wine, &h.env, Some(&mmf));
        assert_eq!(l.prefix.as_ref(), Some(&wine));
        assert!(!l.prefix_own);
        assert_eq!((l.cloud, l.cloud_unsynced, l.cloud_partly), (None, Some("steam"), Some("steam")));
        fs::remove_file(shared_dir.join("a.ini")).unwrap();
        assert_eq!(locate(&in_wine, &h.env, Some(&mmf)).cloud, Some("steam"), "the folder's files are all this game's");
        // A save folder inside a folder the list calls settings holds saves: one Steam doesn't
        // keep there makes the game backed up.
        let local = user.join("AppData/Local/MadeUp");
        touch(&local.join("Saves/slot1.sav"));
        let nested = list(vec![
            tagged("<home>/Saved Games/MadeUp", "save"),
            tagged("<winLocalAppData>/MadeUp", "config"),
            tagged("<winLocalAppData>/MadeUp/Saves", "save"),
        ]);
        let l = locate(&g, &h.env, Some(&nested));
        assert_eq!((l.cloud, l.cloud_unsynced, l.cloud_partly), (None, Some("steam"), Some("steam")));
        fs::remove_dir_all(local.join("Saves")).unwrap();
        // Only settings found: judged on them.
        fs::remove_dir_all(&saves).unwrap();
        assert_eq!(locate(&g, &h.env, Some(&m)).cloud_unsynced, Some("steam"));
        // Terraria: its save folder holds its settings file too, and characters Steam doesn't keep.
        let terraria = user.join("Documents/My Games/MadeUp");
        touch(&terraria.join("config.json"));
        touch(&terraria.join("Players/Local Hero.plr"));
        let m = list(vec![
            tagged("<winDocuments>/My Games/MadeUp", "save"),
            tagged("<winDocuments>/My Games/MadeUp/config.json", "config"),
        ]);
        assert_eq!(locate(&g, &h.env, Some(&m)).cloud_unsynced, Some("steam"));
        fs::remove_file(terraria.join("Players/Local Hero.plr")).unwrap();
        touch(&terraria.join("Players/steam_autocloud.vdf"));
        touch(&terraria.join("Players/Cloud Hero.plr"));
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!((l.cloud, l.cloud_unsynced), (Some("steam"), None), "{:?}", l.found);
    }

    /// Proton links the Windows XP names to today's folders: each save folder is found once, by
    /// its real path, and a backup never walks through a link.
    #[test]
    fn the_xp_names_proton_links_find_each_folder_once() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        let user = pfx.join("drive_c/users/steamuser");
        touch(&user.join("AppData/Roaming/MadeUp/Saves/slot1.sav"));
        touch(&user.join("Documents/My Games/MadeUp/cfg.ini"));
        touch(&user.join("AppData/Local/MadeUp/local.sav"));
        std::os::unix::fs::symlink("./Documents", user.join("My Documents")).unwrap();
        std::os::unix::fs::symlink("AppData/Roaming", user.join("Application Data")).unwrap();
        fs::create_dir_all(user.join("Local Settings")).unwrap();
        std::os::unix::fs::symlink("../AppData/Local", user.join("Local Settings/Application Data")).unwrap();
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<winAppData>/madeup/saves", Some("windows")),
                ("<winDocuments>/My Games/<game>", Some("windows")),
                ("<winLocalAppData>/MadeUp", Some("windows")),
                ("<home>/My Documents/My Games/MadeUp", Some("windows")),
            ])],
            ..Default::default()
        });
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        let roots: Vec<_> = l.found.roots.keys().cloned().collect();
        assert_eq!(
            roots,
            [
                user.join("AppData/Local/MadeUp"),
                user.join("AppData/Roaming/MadeUp/Saves"),
                user.join("Documents/My Games/MadeUp")
            ],
            "{:?}",
            l.found
        );
        assert!(
            l.found.skipped.is_empty(),
            "the XP names aren't links met inside a save folder: {:?}",
            l.found.skipped
        );
    }

    /// Wine (Lutris, Heroic, Bottles, plain Wine) links a prefix's Documents to the home folder's:
    /// saves kept in Documents are found there.
    #[test]
    fn a_prefixs_documents_linked_to_the_home_folders_is_followed_once() {
        let h = home();
        let docs = h.env.home.join("Documents");
        touch(&docs.join("My Games/MadeUp/save1.sav"));
        let pfx = h.env.home.join("Games/lutris-madeup");
        let user = pfx.join("drive_c/users/player");
        fs::create_dir_all(&user).unwrap();
        std::os::unix::fs::symlink(&docs, user.join("Documents")).unwrap();
        // A link inside the save folder is still never followed.
        std::os::unix::fs::symlink("/etc", docs.join("My Games/MadeUp/elsewhere")).unwrap();
        let m = Manifest::new(Data {
            games: vec![entry(&[("<winDocuments>/My Games/MadeUp", Some("windows")), ("<winDocuments>", None)])],
            ..Default::default()
        });
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            install_dir: Some(pfx.join("drive_c/Games/MadeUp")),
            ..Default::default()
        };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(l.prefix.as_deref(), Some(pfx.as_path()));
        let saves = docs.join("My Games/MadeUp");
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&saves], "{:?}", l.found);
        assert_eq!(l.found.roots[&saves].iter().collect::<Vec<_>>(), [Path::new("save1.sav")]);
        assert_eq!(l.found.skipped, [saves.join("elsewhere")]);
        // The places a restore may write to hold it, and never all of Documents.
        let pl = places(&g, &h.env, Some(&m));
        assert!(pl.hold(&saves) && !pl.hold(&docs));
    }

    #[test]
    fn shell_folders_resolve_without_case_and_refuse_what_isnt_a_folder() {
        let t = tempfile::tempdir().unwrap();
        let user = t.path().join("drive_c/users/steamuser");
        fs::create_dir_all(user.join("appdata/roaming")).unwrap();
        assert_eq!(shell_dir(&user, &["AppData", "Roaming"]), Some(user.join("appdata/roaming")));
        assert_eq!(shell_dir(&user, &["Saved Games"]), None);
        touch(&user.join("Documents"));
        assert_eq!(shell_dir(&user, &["Documents"]), None, "a file isn't a folder");
        std::os::unix::fs::symlink(t.path().join("nowhere"), user.join("My Documents")).unwrap();
        assert_eq!(shell_dir(&user, &["My Documents"]), None, "a broken link");
        // A relative link to another link isn't followed a second time.
        std::os::unix::fs::symlink("My Documents", user.join("Saved Games")).unwrap();
        assert_eq!(shell_dir(&user, &["Saved Games"]), None);
        // A relative link never leads out of the prefix's drive, nor on through a second link.
        let outside = t.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink("../../../outside", user.join("Application Data")).unwrap();
        assert_eq!(shell_dir(&user, &["Application Data"]), None);
        let shared = t.path().join("shared/AppData");
        fs::create_dir_all(shared.join("Local")).unwrap();
        fs::remove_dir_all(user.join("AppData")).ok();
        std::os::unix::fs::symlink(&shared, user.join("AppData")).unwrap();
        fs::create_dir_all(user.join("Local Settings")).unwrap();
        std::os::unix::fs::symlink("../AppData/Local", user.join("Local Settings/Application Data")).unwrap();
        assert_eq!(shell_dir(&user, &["Local Settings", "Application Data"]), None);
        assert_eq!(shell_dir(&user, &["AppData", "Local"]), Some(fs::canonicalize(shared.join("Local")).unwrap()));
    }

    #[test]
    fn linux_paths_at_home_and_the_players_own_folders() {
        let h = home();
        let native = h.env.xdg_data.join("madeup");
        touch(&native.join("save.json"));
        let own = h.env.home.join("Games/other/saves");
        touch(&own.join("s.dat"));
        let m =
            Manifest::new(Data { games: vec![entry(&[("<xdgData>/madeup", Some("linux"))])], ..Default::default() });
        let mut g = steam_game(&h);
        g.own = vec![own.clone(), h.env.home.join("gone"), h.env.home.clone()];
        let l = locate(&g, &h.env, Some(&m));
        assert!(l.found.roots[&native].contains(Path::new("save.json")));
        assert!(l.found.roots[&own].contains(Path::new("s.dat")));
        assert_eq!(l.own_missing, [h.env.home.join("gone"), h.env.home.clone()]);
        assert!(l.prefix.is_none());
    }

    /// A Steam game Lutris runs with Steam for Windows ("steamwindows"): its .exe is Steam's, whose
    /// folder holds every game's files and Steam's own, never the game's folder. The game is
    /// found in the list by its Steam app id, in its install folder in that Steam, and that Steam's
    /// Cloud keeps what is in its Steam Cloud folder.
    #[test]
    fn lutris_steam_for_windows_games_are_steam_games() {
        let mut h = home();
        h.env.lutris = super::super::lutris::installs(&h.env.home, &h.env.xdg_data, &h.env.xdg_config);
        let pfx = h.env.home.join("Games/steam");
        touch(&pfx.join("drive_c/windows/win.ini"));
        let steam = pfx.join("drive_c/Program Files (x86)/Steam");
        touch(&steam.join("Steam.exe"));
        touch(&steam.join("config/loginusers.vdf"));
        let acf = steam.join("steamapps/appmanifest_4242.acf");
        touch(&acf);
        fs::write(&acf, "\"AppState\"\n{\n\t\"appid\"\t\t\"4242\"\n\t\"installdir\"\t\t\"Made Up Game\"\n}\n").unwrap();
        // Another game Steam runs there: Steam's prefix is never this game's alone.
        touch(&pfx.join("drive_c/users/steamuser/AppData/Local/OtherGame/o.sav"));
        let install = steam.join("steamapps/common/Made Up Game");
        touch(&install.join("Saves/slot1.sav"));
        let remote = steam.join("userdata/77/4242/remote");
        touch(&remote.join("cloud.sav"));
        touch(&steam.join("userdata/77/config/localconfig.vdf"));
        let data = h.env.xdg_data.join("lutris");
        fs::create_dir_all(data.join("games")).unwrap();
        let c = rusqlite::Connection::open(data.join("pga.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, directory TEXT, configpath TEXT, \
             service TEXT, service_id TEXT, runner TEXT);
             INSERT INTO games VALUES (1, 'A Lutris Name', 'x', '', 'g-1', 'steamwindows', '4242', 'wine');",
        )
        .unwrap();
        let yml = format!(
            "game:\n  args: -applaunch 4242\n  exe: {}\n  prefix: {}\n",
            steam.join("Steam.exe").display(),
            pfx.display()
        );
        fs::write(data.join("games/g-1.yml"), yml).unwrap();
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<base>/Saves", Some("windows")),
                ("<root>/userdata/<storeUserId>/4242/remote", None),
            ])],
            ..Default::default()
        });
        // Its game folder as the library has it: the folder of its .exe, Steam's.
        let g = GameInfo {
            names: vec!["A Lutris Name".into()],
            lutris_id: Some("1".into()),
            install_dir: Some(steam.clone()),
            ..Default::default()
        };
        let l = locate(&g, &h.env, Some(&m));
        assert!(!l.prefix_own);
        assert_eq!(l.entry.as_ref().map(|e| e.0.as_str()), Some("Made-up Quest"));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&install.join("Saves"), &remote]);
        assert!(!l.folders.contains(&steam) && l.folders.contains(&install), "{:?}", l.folders);
        // Steam keeps its Cloud folder, not the saves in the install folder.
        assert_eq!((l.cloud, l.cloud_unsynced), (None, Some("steam")));
        fs::remove_dir_all(install.join("Saves")).unwrap();
        assert_eq!(locate(&g, &h.env, Some(&m)).cloud, Some("steam"));
        fs::remove_dir_all(&remote).unwrap();
        let l = locate(&g, &h.env, Some(&m));
        assert!(!l.guessed && l.found.file_count() == 0, "{:?}", l.found);
        touch(&install.join("Saves/slot1.sav"));
        // A restore never writes into Steam's own folder, only the game's there.
        let p = places(&g, &h.env, Some(&m));
        assert!(p.hold(&remote.join("cloud.sav")) && p.hold(&install.join("Saves/slot1.sav")));
        assert!(!p.hold(&steam.join("config/loginusers.vdf")) && !p.hold(&steam.join("x.sav")));
        // As Lutris records such a game: its game folder is the prefix Steam is in. A list path
        // that takes all of `<base>` never takes the prefix, Steam's files or its registry.
        touch(&steam.join("config/config.vdf"));
        touch(&pfx.join("user.reg"));
        let m = Manifest::new(Data { games: vec![entry(&[("<base>/**/*.*", None)])], ..Default::default() });
        let g = GameInfo { install_dir: Some(pfx.clone()), ..g };
        let l = locate(&g, &h.env, Some(&m));
        let files: Vec<PathBuf> = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
        assert!(files.contains(&install.join("Saves/slot1.sav")));
        assert!(
            files.iter().all(|f| f.starts_with(&install) || f.starts_with(steam.join("userdata/77/4242"))),
            "{files:?}"
        );
        assert!(!l.folders.contains(&pfx));
        let p = places(&g, &h.env, Some(&m));
        assert!(!p.hold(&steam.join("config/loginusers.vdf")) && !p.hold(&pfx.join("user.reg")));
        // Steam's login files are never taken, even from a folder of the player's.
        let own = GameInfo { own: vec![steam.join("config")], ..g };
        assert_eq!(locate(&own, &h.env, Some(&m)).own_missing, [steam.join("config")]);
    }

    /// A Lutris game's prefix and folders come from Lutris's files: a game in a prefix other games
    /// share gets only what the list names for it (its saves next to its .exe too, with no game
    /// folder in Lutris), and nothing is guessed there; a prefix that is the game's alone is.
    #[test]
    fn lutris_games_get_their_prefix_and_folders_from_lutris() {
        let mut h = home();
        h.env.lutris = super::super::lutris::installs(&h.env.home, &h.env.xdg_data, &h.env.xdg_config);
        let shared = h.env.home.join("Games/wine-shared");
        let su = shared.join("drive_c/users/player");
        touch(&shared.join("drive_c/windows/win.ini"));
        touch(&su.join("AppData/Roaming/MadeUp/s1.sav"));
        touch(&su.join("AppData/Roaming/MadeUpTwo/s2.sav"));
        touch(&su.join("AppData/Roaming/MadeUpThree/s3.sav"));
        let repack = h.env.home.join("Games/repacks/MadeUp");
        touch(&repack.join("System/game.exe"));
        touch(&repack.join("Save/slot1.sav"));
        let own = h.env.home.join("Games/four");
        touch(&own.join("drive_c/users/player/AppData/Local/MadeUpFour/s4.sav"));
        touch(&own.join("drive_c/Games/Four/four.exe"));
        let data = h.env.xdg_data.join("lutris");
        fs::create_dir_all(data.join("games")).unwrap();
        let c = rusqlite::Connection::open(data.join("pga.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, directory TEXT, configpath TEXT)",
        )
        .unwrap();
        let add = |id: i64, dir: &str, exe: &Path, prefix: &Path| {
            c.execute("INSERT INTO games VALUES (?1, ?1, ?1, ?2, ?3)", rusqlite::params![id, dir, format!("g-{id}")])
                .unwrap();
            let yml = format!("game:\n  exe: {}\n  prefix: {}\n", exe.display(), prefix.display());
            fs::write(data.join(format!("games/g-{id}.yml")), yml).unwrap();
        };
        add(1, "", &repack.join("System/game.exe"), &shared);
        add(2, "", &shared.join("drive_c/Games/Two/two.exe"), &shared);
        add(3, "", &shared.join("drive_c/Games/Three/three.exe"), &shared);
        add(4, own.to_str().unwrap(), &own.join("drive_c/Games/Four/four.exe"), &own);
        let named =
            |name: &str, paths: &[(&str, Option<&str>)]| Entry { name: name.into(), steam: vec![], ..entry(paths) };
        let m = Manifest::new(Data {
            games: vec![
                named(
                    "Made-up Quest",
                    &[
                        ("<winAppData>/MadeUp", Some("windows")),
                        ("<base>/Save", Some("windows")),
                        ("<base>/*.cfg", Some("windows")),
                    ],
                ),
                named(
                    "Made-up Two",
                    &[("<winAppData>/MadeUpTwo", Some("windows")), ("<winAppData>/two.ini", Some("windows"))],
                ),
            ],
            ..Default::default()
        });
        let game = |id: &str, name: &str| GameInfo {
            names: vec![name.into()],
            lutris_id: Some(id.into()),
            ..Default::default()
        };
        let roots = |l: &Located| l.found.roots.keys().cloned().collect::<Vec<_>>();
        let l = locate(&game("1", "Made-up Quest"), &h.env, Some(&m));
        assert_eq!(l.prefix.as_deref(), Some(shared.as_path()));
        assert_eq!(roots(&l), [repack.join("Save"), su.join("AppData/Roaming/MadeUp")]);
        let l = locate(&game("2", "Made-up Two"), &h.env, Some(&m));
        assert_eq!(roots(&l), [su.join("AppData/Roaming/MadeUpTwo")]);
        let l = locate(&game("3", "Made-up Three"), &h.env, Some(&m));
        assert_eq!((l.known, l.guessed, l.found.file_count(), l.prefix_own), (false, false, 0, false));
        assert_eq!(super::super::report::Why::of(&l, &game("3", "x"), &[]), super::super::report::Why::SharedPrefix);
        let l = locate(&game("4", "Made-up Four"), &h.env, Some(&m));
        assert_eq!((l.guessed, roots(&l)), (true, vec![own.join("drive_c/users/player/AppData/Local/MadeUpFour")]));
        // A restore may write to the found folders again; in a shared prefix never to another
        // game's, in a prefix of its own anywhere.
        let p = places(&game("1", "Made-up Quest"), &h.env, Some(&m));
        assert!(p.hold(&repack.join("Save")) && p.hold(&su.join("AppData/Roaming/MadeUp")));
        assert!(!p.hold(&su.join("AppData/Roaming/MadeUpTwo")) && !p.hold(&su.join("AppData/Roaming/Other")));
        assert!(
            places(&game("4", "Made-up Four"), &h.env, Some(&m)).hold(&own.join("drive_c/users/player/Saved Games/X"))
        );
        // The folder of its .exe, for the list's `<base>` files, once they are gone.
        assert!(p.hold(&repack) && p.hold(&repack.join("System")));
        // A game whose .exe is right in a shared prefix's drive: not its drive either.
        let mut three = game("3", "Made-up Three");
        three.install_dir = Some(shared.join("drive_c"));
        let p3 = places(&three, &h.env, Some(&m));
        assert!(!p3.hold(&su.join("AppData/Roaming/MadeUp")) && !p3.hold(&shared.join("drive_c/Games/Other")));
        // A game whose .exe is right in a shared prefix's drive: not its drive either.
        let mut three = game("3", "Made-up Three");
        three.install_dir = Some(shared.join("drive_c"));
        let p3 = places(&three, &h.env, Some(&m));
        assert!(!p3.hold(&su.join("AppData/Roaming/MadeUp")) && !p3.hold(&shared.join("drive_c/Games/Other")));
        // A game in a folder of its own right in the shared prefix's drive: that folder is its.
        let fallout = shared.join("drive_c/FALLOUT2");
        touch(&fallout.join("data/SAVEGAME/SLOT01/SAVE.DAT"));
        let fm = Manifest::new(Data {
            games: vec![Entry {
                name: "Made-up Fallout".into(),
                steam: vec![],
                ..entry(&[("<base>/data/SAVEGAME", Some("windows"))])
            }],
            ..Default::default()
        });
        let fo = GameInfo { install_dir: Some(fallout.clone()), ..game("3", "Made-up Fallout") };
        assert_eq!(
            locate(&fo, &h.env, Some(&fm)).found.roots.keys().collect::<Vec<_>>(),
            [&fallout.join("data/SAVEGAME")]
        );
        assert!(places(&fo, &h.env, Some(&fm)).hold(&fallout.join("data/SAVEGAME/SLOT01/SAVE.DAT")));
        // … but never a folder of many programs there.
        touch(&shared.join("drive_c/Program Files/data/SAVEGAME/other.dat"));
        let pf = GameInfo { install_dir: Some(shared.join("drive_c/Program Files")), ..game("3", "Made-up Fallout") };
        assert_eq!(locate(&pf, &h.env, Some(&fm)).found.file_count(), 0);
        // A game Lutris installed into the prefix others share: not the whole prefix either.
        let mut two = game("2", "Made-up Two");
        two.install_dir = Some(shared.clone());
        let p = places(&two, &h.env, Some(&m));
        assert!(p.hold(&su.join("AppData/Roaming/MadeUpTwo")) && !p.hold(&su.join("AppData/Roaming/MadeUp")));
        // The list's file right in a Windows folder of the shared prefix, once gone: that file only.
        let roaming = su.join("AppData/Roaming");
        assert!(!p.hold(&roaming) && p.shared_root(&roaming));
        assert!(p.holds_file(&roaming.join("two.ini")) && !p.holds_file(&roaming.join("other.ini")));
        // With that file there, its folder and the list's folder below it are one backup folder:
        // a save deeper in the list's folder goes back too once deleted, another game's never.
        touch(&roaming.join("two.ini"));
        touch(&roaming.join("MadeUpTwo/slot/deep.sav"));
        let l = locate(&two, &h.env, Some(&m));
        assert_eq!(roots(&l), std::slice::from_ref(&roaming));
        let p = places(&two, &h.env, Some(&m));
        assert!(p.shared_root(&roaming) && p.holds_file(&roaming.join("MadeUpTwo/slot/gone.sav")));
        assert!(!p.holds_file(&roaming.join("MadeUp/slot/x.sav")) && !p.holds_file(&roaming.join("Other/x.sav")));
    }

    /// A file of the player's own may go back once it is gone, and alone; a file of theirs in a
    /// folder the list names leaves that folder's other files restorable.
    #[test]
    fn own_files_restore_once_gone() {
        let h = home();
        let data = h.env.xdg_data.join("madeup");
        touch(&data.join("slot1.sav"));
        let drive = h._t.path().join("mnt/games");
        let gone = drive.join("madeup/save.dat");
        fs::create_dir_all(gone.parent().unwrap()).unwrap();
        let gone_cfg = h.env.xdg_config.join("madeup.cfg");
        let m =
            Manifest::new(Data { games: vec![entry(&[("<xdgData>/madeup", Some("linux"))])], ..Default::default() });
        let g = GameInfo { own: vec![data.join("slot1.sav"), gone.clone(), gone_cfg.clone()], ..steam_game(&h) };
        let p = places(&g, &h.env, Some(&m));
        // Gone: that path alone, in a folder that is the game's only file by file.
        for f in [&gone, &gone_cfg] {
            assert!(p.shared_root(f.parent().unwrap()) && p.holds_file(f), "{f:?}");
        }
        assert!(!p.holds_file(&drive.join("madeup/other.dat")));
        assert!(!p.holds_file(&h.env.xdg_config.join("autostart/evil.desktop")));
        // The list's folder still vouches for a slot deleted since the backup.
        assert!(p.holds_file(&data.join("slot2.sav")));
    }

    /// A single save file next to Lodestar's own folders (in `~/.config`, `~/.local/share`, the
    /// home folder) is found, without anything of Lodestar's; a restore may put back only the
    /// game's files there.
    #[test]
    fn single_files_beside_lodestars_own_folders() {
        let mut h = home();
        let lodestar = h.env.xdg_config.join("lodestar");
        h.env.never.push(lodestar.clone());
        touch(&lodestar.join("config.toml"));
        let cfg = h.env.xdg_config.join("madeup.cfg");
        touch(&cfg);
        let data = h.env.xdg_data.join("madeup/save.json");
        touch(&data);
        let own = h.env.xdg_config.join("other.ini");
        touch(&own);
        let at_home = h.env.home.join("madeup.sav");
        touch(&at_home);
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<xdgConfig>/madeup.cfg", Some("linux")),
                ("<xdgConfig>/lodestar", Some("linux")),
                ("<xdgData>/madeup", Some("linux")),
            ])],
            ..Default::default()
        });
        let g = GameInfo { own: vec![own.clone(), at_home.clone()], ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&m));
        let all: Vec<PathBuf> = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
        assert_eq!(all, [at_home.clone(), cfg.clone(), own.clone(), data.clone()]);
        // A shared folder takes no other folder in: each stays its own save folder.
        assert_eq!(
            l.found.roots.keys().collect::<Vec<_>>(),
            [&h.env.home, &h.env.xdg_config, &data.parent().unwrap().to_path_buf()]
        );
        assert!(l.own_missing.is_empty());
        // A restore: the game's own files there, never anything else in `.config` or home.
        let p = places(&g, &h.env, Some(&m));
        assert!(p.shared_root(&h.env.xdg_config) && p.shared_root(&h.env.home));
        assert!(!p.hold(&h.env.xdg_config) && !p.hold(&h.env.xdg_config.join("autostart")));
        for f in [&cfg, &own, &at_home, &data] {
            assert!(p.holds_file(f), "{f:?}");
        }
        for f in ["autostart/evil.desktop", "evil.cfg", "lodestar/config.toml"] {
            assert!(!p.holds_file(&h.env.xdg_config.join(f)), "{f}");
        }
        assert!(!p.holds_file(&h.env.home.join(".bashrc")));
        // The game's own folder isn't shared: anything in it is the game's.
        assert!(!p.shared_root(data.parent().unwrap()) && p.hold(data.parent().unwrap()));
        assert!(p.holds_file(&data.parent().unwrap().join("slot2.json")));
    }

    /// The player can leave out a folder or a file Lodestar found, and add a single file; their
    /// own are never left out.
    #[test]
    fn folders_left_out_and_files_of_the_players_own() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        let roaming = pfx.join("drive_c/users/steamuser/AppData/Roaming");
        touch(&roaming.join("MadeUp/Saves/slot1.sav"));
        touch(&roaming.join("MadeUp/Saves/huge.cache"));
        touch(&roaming.join("MadeUp/Logs/a.log"));
        let elsewhere = h.env.home.join("Games/MadeUp/profile.dat");
        touch(&elsewhere);
        let m = Manifest::new(Data { games: vec![entry(&[("<winAppData>/MadeUp", None)])], ..Default::default() });
        let g = GameInfo {
            off: vec![roaming.join("MadeUp/Logs"), roaming.join("MadeUp/Saves/huge.cache")],
            own: vec![elsewhere.clone()],
            ..steam_game(&h)
        };
        let l = locate(&g, &h.env, Some(&m));
        let all: Vec<PathBuf> = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
        assert_eq!(all, [roaming.join("MadeUp/Saves/slot1.sav"), elsewhere.clone()]);
        assert!(l.own_missing.is_empty());
        // Leaving out the whole folder leaves the player's file; their own is never left out.
        let g = GameInfo { off: vec![roaming.join("MadeUp"), elsewhere.clone()], ..g };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&h.env.home.join("Games/MadeUp")]);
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
            ..Default::default()
        });
        let remote = h.lib.join("userdata/77/4242/remote");
        touch(&remote.join("cloud.sav"));
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&remote], "{:?}", l.found.roots);
    }

    /// A game Epic's own launcher runs: its Proton prefix is that launcher's, named for the game,
    /// and the game's alone (its saves are guessed there when the list doesn't know it).
    #[test]
    fn epic_launcher_games_get_the_launchers_prefix() {
        let mut h = home();
        let egl = h.env.xdg_data.join("com.epicgames.eglv2");
        h.env.epic = vec![egl.clone()];
        let user = egl.join("compat/compatdata/ArtOne/pfx/drive_c/users/steamuser");
        touch(&user.join("AppData/Local/MadeUp/Saved/SaveGames/s.sav"));
        let other = egl.join("compat/compatdata/ArtTwo/pfx/drive_c/users/steamuser");
        touch(&other.join("AppData/Local/Radiant/Saved/SaveGames/r.sav"));
        let m = Manifest::new(Data {
            games: vec![Entry {
                steam: vec![],
                ..entry(&[("<winLocalAppData>/MadeUp/Saved/SaveGames", Some("windows"))])
            }],
            ..Default::default()
        });
        let game = |app: &str, name: &str| GameInfo {
            names: vec![name.into()],
            heroic_app: Some(app.into()),
            epic_launcher: true,
            install_dir: Some(h.env.home.join("Games").join(app)),
            ..Default::default()
        };
        let l = locate(&game("ArtOne", "Made-up Quest"), &h.env, Some(&m));
        assert_eq!(l.prefix, Some(egl.join("compat/compatdata/ArtOne/pfx")));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&user.join("AppData/Local/MadeUp/Saved/SaveGames")]);
        let l = locate(&game("ArtTwo", "Made-up Radiant"), &h.env, Some(&m));
        assert!(l.prefix_own && l.guessed);
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&other.join("AppData/Local/Radiant")]);
        // Not started by that launcher (Heroic's or Legendary's copy): not its prefix.
        let heroic = GameInfo { epic_launcher: false, ..game("ArtOne", "Made-up Quest") };
        assert_eq!(locate(&heroic, &h.env, Some(&m)).prefix, None);
    }

    /// A store's app or launcher in the game's own prefix (Proton puts the EA app in each EA game's
    /// prefix): its logins, sessions and web storage are never guessed as the game's saves.
    #[test]
    fn launchers_and_browser_profiles_are_never_guessed() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        for f in [
            "AppData/Local/Electronic Arts/EA Desktop/cookie.ini",
            "AppData/Local/Electronic Arts/EA Desktop/user_1.ini",
            "AppData/Local/Electronic Arts/EA Desktop/SEC/production/aa/bb",
            "AppData/Local/Electronic Arts/EA Desktop/OTT/OTT",
            "AppData/Local/Electronic Arts/EA Desktop/Telemetry/t1",
            "AppData/Roaming/Origin/local.xml",
            "AppData/Local/PlariumPlay/Local Storage/leveldb/000003.log",
            "AppData/Local/PlariumPlay/Local Storage/leveldb/CURRENT",
            "AppData/Roaming/SomeLauncher/Local Storage/leveldb/000003.log",
            "AppData/Roaming/SomeLauncher/IndexedDB/https_x/1.ldb",
            "AppData/Roaming/SomeLauncher/Session Storage/000001.log",
            "AppData/Roaming/SomeLauncher/Local State",
            "AppData/Roaming/SomeLauncher/Cookies",
            "AppData/Roaming/SomeLauncher/Login Data",
            "Documents/Rockstar Games/Social Club/Profiles/p.dat",
            "Documents/Rockstar Games/Launcher/settings.json",
        ] {
            touch(&user.join(f));
        }
        touch(&user.join("Documents/Rockstar Games/Made Game/Profiles/save0001"));
        let l = locate(&steam_game(&h), &h.env, Some(&Manifest::default()));
        let files: Vec<PathBuf> = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
        assert_eq!(files, [user.join("Documents/Rockstar Games/Made Game/Profiles/save0001")], "{:?}", l.found);
    }

    /// A guess keeps a game's own folders named like a store (`Saved/SaveGames/Steam/<id>`),
    /// files named like a browser's outside a browser's profile, and an Electron game's own files;
    /// never Chromium's files in that game's profile, nor anything of a Gecko profile.
    #[test]
    fn guesses_keep_saves_named_like_stores_and_browsers() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        let keep = [
            "AppData/Local/MadeGame/Saved/SaveGames/Steam/7656/slot1.sav",
            "Documents/My Games/MADE RPG/Steam/7656/SAVE01.dat",
            "Documents/My Games/MADE XV/Origin/savestorage/s.sav",
            "AppData/Local/First_Attempt/Saved/SaveGames/History.sav",
            "AppData/LocalLow/Wild/SaveData/1/Sessions/a.sessionData",
            "AppData/Local/Netgame/Network/profile.sav",
            "AppData/Roaming/madegame/saves/slot1.json",
            "AppData/Roaming/madegame/progress.json",
            "AppData/Roaming/madegame/storage/save.json",
            "AppData/Local/nwgame/User Data/Default/saves/s.json",
            "AppData/Local/Pub/Game/s.sav",
            "AppData/LocalLow/Pub2/Product/save.dat",
            "AppData/Local/ProjectX/Saved/SaveGames/slot1.sav",
        ];
        for f in keep {
            touch(&user.join(f));
        }
        let electron = user.join("AppData/Roaming/madegame");
        for f in [
            "Local State",
            "Network/Cookies",
            "Preferences",
            "Secure Preferences",
            "Account Web Data",
            "QuotaManager",
            "QuotaManager-journal",
            "DIPS",
            "LOCK",
            "LOG",
            "shared_proto_db/000003.log",
            "File System/000/t/00/00000000",
            "Local Storage/leveldb/000003.log",
            "IndexedDB/https_x_0.indexeddb.leveldb/000003.log",
            "Dictionaries/en-US-10-1.bdic",
            "first_party_sets.db",
            "BrowserMetrics-spare.pma",
            "Storage/ext/abc/def/000003.log",
        ] {
            touch(&electron.join(f));
        }
        // An NW.js game's (or a browser's) `User Data`: Chrome's own folders stay out.
        let nw = user.join("AppData/Local/nwgame/User Data");
        for f in [
            "Local State",
            "Default/Network/Cookies",
            "Default/Login Data",
            "Default/GCM Store/000005.ldb",
            "Default/Site Characteristics Database/000003.ldb",
            "Default/Accounts/Avatar Images/a.png",
            "Default/Extension Rules/000003.ldb",
        ] {
            touch(&nw.join(f));
        }
        // A launcher's Electron profile (named for no game): left out whole, its settings and
        // session too, also one told only by its folders.
        for f in [
            "AppData/Roaming/Humble App/Local State",
            "AppData/Roaming/Humble App/Network/Cookies",
            "AppData/Roaming/Humble App/config.json",
            "AppData/Roaming/Humble App/auth-token.json",
            "AppData/Roaming/Humble App/saves/x.json",
            "AppData/Roaming/OtherApp/Session Storage/000003.log",
            "AppData/Roaming/OtherApp/Preferences",
            "AppData/Roaming/OtherApp/settings.json",
            "AppData/Local/Pub/webview/blob_storage/x",
            "AppData/Local/Pub/webview/Preferences",
            "AppData/Local/Pub/webview/session.json",
            // An embedded web view's folders alone (a Unity game's), beside saves: only they go.
            "AppData/LocalLow/Pub2/Product/GPUCache/data_0",
            "AppData/LocalLow/Pub2/Product/Local Storage/leveldb/000003.log",
            "AppData/Local/ProjectX/blob_storage/x",
        ] {
            touch(&user.join(f));
        }
        // A Gecko browser's cache half, in `Local`.
        let gecko_local = user.join("AppData/Local/SomeBrowser/Profiles/x.default");
        for f in ["cache2/entries/ABCDEF0123", "cache2/index", "thumbnails/abc.png", "startupCache/s.bin"] {
            touch(&gecko_local.join(f));
        }
        // A Gecko profile in the game's prefix: its logins and their key never go.
        let gecko = user.join("AppData/Roaming/SomeBrowser/Profiles/x.default");
        for f in ["logins.json", "key4.db", "cookies.sqlite", "prefs.js", "storage/default/x/ls/data.sqlite"] {
            touch(&gecko.join(f));
        }
        touch(&user.join("AppData/Roaming/Mozilla/Firefox/Profiles/y.default/logins.json"));
        let l = locate(&electron_game(&h), &h.env, Some(&Manifest::default()));
        let mut files: Vec<PathBuf> =
            l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
        files.sort();
        let mut want: Vec<PathBuf> = keep.iter().map(|f| user.join(f)).collect();
        want.sort();
        assert_eq!(files, want);
        // An Electron game's profile with nothing of its own: nothing guessed there.
        for f in keep {
            fs::remove_file(user.join(f)).unwrap();
        }
        let l = locate(&electron_game(&h), &h.env, Some(&Manifest::default()));
        assert_eq!(l.found.file_count(), 0, "{:?}", l.found);
    }

    /// A game's own folder named like a crash reporter, a cache or a launcher is still guessed
    /// where games keep their folders, and in AppData when it is named for the game.
    #[test]
    fn a_games_folder_named_like_a_crash_or_a_launcher_is_guessed() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        for f in [
            "Documents/My Games/Crash Drive 3/save.dat",
            "Saved Games/Cache Quest/s.sav",
            "AppData/LocalLow/Crash Landing/s.sav",
            "AppData/Local/CrashReporter/r.dat",
            "AppData/Local/SomeSDK/x.dat",
        ] {
            touch(&user.join(f));
        }
        let g = GameInfo { names: vec!["Crash Landing".into()], ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&Manifest::default()));
        let mut roots: Vec<&PathBuf> = l.found.roots.keys().collect();
        roots.sort();
        assert_eq!(
            roots,
            [
                &user.join("AppData/LocalLow/Crash Landing"),
                &user.join("Documents/My Games/Crash Drive 3"),
                &user.join("Saved Games/Cache Quest")
            ]
        );
    }

    /// NetEase's SDK in a game's own prefix (Where Winds Meet's, as it is on a real machine): its
    /// web view's state, account, consent and log folders are never guessed as saves.
    #[test]
    fn netease_sdk_folders_are_never_guessed() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        touch(&user.join("AppData/Local/loose.bin"));
        for f in [
            "AppData/Local/CEF/User Data/x",
            "AppData/Local/netease/UniSDK/cfg.json",
            "AppData/Local/NgConsentManager/consent.json",
            "AppData/Local/UniCompactView/0123456789abcdef0123456789abcdef",
            "AppData/Local/UniCompactView/fedcba9876543210fedcba9876543210",
            "AppData/Local/UniSDK/sdk.dat",
            "AppData/Local/UniSDK_FirstOpen/first.dat",
            "AppData/Roaming/CC/logs/cc.txt",
            "AppData/Roaming/Netease/Mpay/MWSlocalStorage/ngconsentmanager/Network/Cookies",
            "AppData/Roaming/Netease/Mpay/state.json",
        ] {
            touch(&user.join(f));
        }
        let l = locate(&steam_game(&h), &h.env, Some(&Manifest::default()));
        assert_eq!(l.found.file_count(), 0, "{:?}", l.found);
        // Without the SDK, a folder named like one of its is a game's.
        fs::remove_dir_all(user.join("AppData/Local/UniSDK")).unwrap();
        fs::remove_dir_all(user.join("AppData/Local/UniSDK_FirstOpen")).unwrap();
        fs::remove_dir_all(user.join("AppData/Local/netease")).unwrap();
        fs::remove_dir_all(user.join("AppData/Roaming/Netease")).unwrap();
        let l = locate(&steam_game(&h), &h.env, Some(&Manifest::default()));
        assert!(l.found.roots.contains_key(&user.join("AppData/Local/UniCompactView")), "{:?}", l.found);
    }

    /// A game the list doesn't know, or whose list paths hold nothing: in a prefix that is its
    /// alone, its folders there are its saves; never Wine's or a launcher's, never what a link
    /// leads to, and never in a prefix other games share.
    /// The registry is spoken of only for a game run in Wine, by what the list says of its Windows
    /// version for its store.
    #[test]
    fn a_windows_game_that_keeps_its_progress_in_the_registry() {
        let t = tempfile::tempdir().unwrap();
        let pfx = t.path().join("prefix");
        fs::create_dir_all(pfx.join("drive_c")).unwrap();
        let key = |store: Option<&str>| FileEntry {
            path: "HKEY_CURRENT_USER/Software/MadeUp".into(),
            tags: vec!["save".into()],
            when: store.map(|s| vec![When { os: None, store: Some(s.into()) }]).unwrap_or_default(),
        };
        let env = Env { home: t.path().join("home"), ..Default::default() };
        let game = GameInfo {
            names: vec!["Made-up Quest".into()],
            launch_prefix: Some(pfx.clone()),
            stores: &["gog", "gogGalaxy"],
            ..Default::default()
        };
        let said = |g: &GameInfo, e: Entry| {
            let e = Entry { cloud: vec![], steam_cloud: false, ..e };
            let data = if e.files.is_empty() {
                Data { registry_only: vec![e], ..Default::default() }
            } else {
                Data { games: vec![e], ..Default::default() }
            };
            let l = locate(g, &env, Some(&Manifest::new(data)));
            (l.registry, crate::saves::report::Why::of(&l, g, &[]))
        };
        use crate::saves::report::Why;
        let only = |k: FileEntry| Entry { registry: vec![k], ..entry(&[]) };
        assert_eq!(said(&game, only(key(None))), (Some(InRegistry::All), Why::Registry));
        assert_eq!(said(&game, only(key(Some("gog")))).0, Some(InRegistry::All));
        assert_eq!(said(&game, only(key(Some("steam")))).0, None, "another store's version");
        // The files of its Mac and Linux versions say nothing about this one.
        let elsewhere = [("<home>/Library/MadeUp", Some("mac")), ("<xdgConfig>/madeup", Some("linux"))];
        let e = |paths: &[(&str, Option<&str>)]| Entry { registry: vec![key(None)], ..entry(paths) };
        assert_eq!(said(&game, e(&elsewhere)), (Some(InRegistry::All), Why::Registry));
        let files = [("<winAppData>/MadeUp", Some("windows"))];
        assert_eq!(said(&game, e(&files)), (Some(InRegistry::Part), Why::NothingThere));
        // Settings files aren't progress.
        let mut settings = e(&files);
        settings.files[0].tags = vec!["config".into()];
        assert_eq!(said(&game, settings).0, Some(InRegistry::All));
        assert_eq!(said(&game, entry(&files)).0, None);
        // Not run in Wine, or with a folder of the player's.
        let native = GameInfo { launch_prefix: None, ..game.clone() };
        assert_eq!(said(&native, only(key(None))), (None, Why::NoEntry));
        let own = GameInfo { own: vec![t.path().join("mine")], ..game.clone() };
        assert_ne!(said(&own, only(key(None))).1, Why::Registry);
        // Files found all the same are backed up.
        let saves = pfx.join("drive_c/users/player/AppData/Roaming/MadeUp");
        touch(&saves.join("slot.sav"));
        let env2 = Env { user: "player".into(), ..Default::default() };
        let m = Manifest::new(Data { games: vec![e(&files)], ..Default::default() });
        let l = locate(&game, &Env { home: env.home.clone(), ..env2 }, Some(&m));
        assert_eq!((l.found.file_count(), Why::of(&l, &game, &[])), (1, Why::Found));
    }

    #[test]
    fn the_games_own_prefix_is_looked_in_when_the_list_finds_nothing() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        let user = pfx.join("drive_c/users/steamuser");
        let saves = user.join("AppData/Local/TheDarken");
        touch(&saves.join("Saved/SaveGames/1_Data.sav"));
        touch(&user.join("Saved Games/MadeUp/slot.sav"));
        touch(&user.join("Documents/My Games/MadeUp2/cfg.ini"));
        for noise in [
            "AppData/Local/Microsoft/x",
            "AppData/Roaming/wine_gecko/x",
            "AppData/Local/D3DSCache/x",
            "AppData/Local/UniSDK/x",
            "AppData/Local/MadeUpLauncher/x",
        ] {
            touch(&user.join(noise));
        }
        // A big folder is a download or a cache.
        let big = user.join("AppData/Local/Assets/big.bin");
        touch(&big);
        fs::File::options().write(true).open(&big).unwrap().set_len(GUESS_MAX_BYTES + 1).unwrap();
        // … unless the big part is one the player left out (its mods): the rest is guessed.
        let modded = user.join("AppData/Local/Modded");
        touch(&modded.join("Saved/s.sav"));
        let pak = modded.join("Mods/big.pak");
        touch(&pak);
        fs::File::options().write(true).open(&pak).unwrap().set_len(GUESS_MAX_BYTES + 1).unwrap();
        // A web view's profile (an SDK's consent page, with its cookies): never taken.
        touch(&user.join("AppData/Roaming/Pub/Mpay/Network/Cookies"));
        touch(&user.join("AppData/Roaming/Pub/Mpay/prefs.json"));
        // … but the game's saves beside a launcher's web view are, and a game named like a crash.
        let publisher = user.join("AppData/Local/Made Studios");
        touch(&publisher.join("Launcher/CefCache/Network/Cookies"));
        touch(&publisher.join("Made Game/PlayerProfiles/Public/s1.lsv"));
        touch(&publisher.join("WebView Data/Local State"));
        touch(&publisher.join("WebView Data/Default/prefs"));
        let unity = user.join("AppData/LocalLow/M2H");
        touch(&unity.join("Crash Drive 3/save.dat"));
        // An Electron game's folder is a web view's profile itself: its saves go in, never the
        // browser's files or web storage (a launcher keeps its logins there).
        let web = user.join("AppData/Roaming/madegame");
        for f in [
            "Network/Cookies",
            "Local State",
            "Cookies-journal",
            "Extension Cookies",
            "Login Data",
            "Web Data",
            "History",
            "Sessions/Session_1",
            "GPUCache/data_0",
            "Crashpad/x",
            "debug.log",
        ] {
            touch(&web.join(f));
        }
        // … and an NW.js game's, whose profile is its `User Data/Default`.
        let nw = user.join("AppData/Local/nwgame");
        for f in ["User Data/Local State", "User Data/Default/Network/Cookies", "User Data/Default/Login Data"] {
            touch(&nw.join(f));
        }
        touch(&nw.join("User Data/Default/Local Storage/leveldb/000005.ldb"));
        touch(&web.join("saves/slot1.json"));
        touch(&web.join("Local Storage/leveldb/000003.log"));
        // Logs and caches inside a game's folder stay out; its saves go in.
        touch(&saves.join("Saved/Logs/run.log"));
        touch(&saves.join("Saved/webcache/f_0001"));
        touch(&saves.join("Saved/crash.dmp"));
        let shared = h.env.home.join("Documents");
        touch(&shared.join("Other Program/notes.txt"));
        std::os::unix::fs::symlink(&shared, user.join("My Documents")).unwrap();
        // The list knows the game, but its path holds nothing here.
        let m = Manifest::new(Data { games: vec![entry(&[("<base>/TheDarken/Saved", None)])], ..Default::default() });
        let l = locate(&electron_game(&h), &h.env, Some(&m));
        assert!(l.guessed);
        assert_eq!(
            l.found.roots.keys().collect::<Vec<_>>(),
            [
                &publisher,
                &saves,
                &unity,
                &web,
                &user.join("Documents/My Games/MadeUp2"),
                &user.join("Saved Games/MadeUp")
            ],
            "{:?}",
            l.found
        );
        assert_eq!(
            l.found.roots[&publisher].iter().collect::<Vec<_>>(),
            [Path::new("Made Game/PlayerProfiles/Public/s1.lsv")]
        );
        assert_eq!(l.found.roots[&unity].iter().collect::<Vec<_>>(), [Path::new("Crash Drive 3/save.dat")]);
        assert_eq!(l.found.roots[&web].iter().collect::<Vec<_>>(), [Path::new("saves/slot1.json")]);
        assert_eq!(l.found.roots[&saves].iter().collect::<Vec<_>>(), [Path::new("Saved/SaveGames/1_Data.sav")]);
        let off = GameInfo { off: vec![modded.join("Mods")], ..steam_game(&h) };
        assert_eq!(
            locate(&off, &h.env, Some(&m)).found.roots[&modded].iter().collect::<Vec<_>>(),
            [Path::new("Saved/s.sav")]
        );
        // Not in the list at all: the same.
        assert!(locate(&electron_game(&h), &h.env, Some(&Manifest::default())).guessed);
        // The player's own folders win: nothing is guessed.
        let own = h.env.home.join("mine");
        touch(&own.join("a"));
        let l = locate(&GameInfo { own: vec![own], ..steam_game(&h) }, &h.env, None);
        assert!(!l.guessed && l.found.roots.len() == 1);
        // A prefix a launcher's games share (the game is installed inside it): nothing guessed.
        let launcher = h.env.home.join("Games/battlenet");
        touch(&launcher.join("drive_c/users/steamuser/AppData/Local/Blizzard/x"));
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            install_dir: Some(launcher.join("drive_c/Program Files/MadeUp")),
            ..Default::default()
        };
        let l = locate(&g, &h.env, None);
        assert_eq!(l.prefix.as_deref(), Some(launcher.as_path()));
        assert!(!l.guessed && l.found.file_count() == 0);
    }

    /// Heroic syncs a game's saves only with "sync saves" on and the save folder to sync set.
    #[test]
    fn heroic_syncs_only_a_set_save_folder() {
        let h = home();
        let cfg = h.env.heroic[0].join("GamesConfig");
        fs::create_dir_all(&cfg).unwrap();
        let syncs = |json: &str| {
            fs::write(cfg.join("abc.json"), format!(r#"{{"abc": {json}}}"#)).unwrap();
            !heroic_saves(&h.env, "abc").is_empty()
        };
        assert!(!syncs(r#"{"autoSyncSaves": true}"#));
        assert!(!syncs(r#"{"autoSyncSaves": true, "savesPath": " "}"#));
        assert!(!syncs(r#"{"autoSyncSaves": true, "gogSaves": [{"name": "a", "location": ""}]}"#));
        assert!(!syncs(r#"{"autoSyncSaves": false, "savesPath": "/x/Saved"}"#));
        assert!(syncs(r#"{"autoSyncSaves": true, "savesPath": "/x/Saved"}"#));
        assert!(syncs(r#"{"autoSyncSaves": true, "gogSaves": [{"name": "a", "location": "C:/x"}]}"#));
        let pfx = Path::new("/p");
        assert_eq!(heroic_folder("C:\\users\\x\\Saves", Some(pfx)), Some(PathBuf::from("/p/drive_c/users/x/Saves")));
        assert_eq!(heroic_folder("Z:/home/x", Some(pfx)), Some(PathBuf::from("/home/x")));
        assert_eq!(heroic_folder("/home/x", None), Some(PathBuf::from("/home/x")));
        assert_eq!(heroic_folder("x", Some(pfx)), None);
        assert_eq!(heroic_folder("C:/x", None), None);
    }

    /// Steam Cloud keeps only the files its Auto-Cloud rules name (Kingdom Rush keeps its
    /// slot*.lua there, not its other .lua files beside them): with the rules read, the cloud mark
    /// is judged per file.
    #[test]
    fn steam_auto_cloud_rules_judge_each_file() {
        let h = home();
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        let saves = user.join("AppData/Roaming/kingdom_rush");
        for f in ["slot_1.lua", "global.lua", "steam_autocloud.vdf"] {
            touch(&saves.join(f));
        }
        let m = Manifest::new(Data {
            games: vec![Entry { steam_cloud: true, ..entry(&[("<winAppData>/kingdom_rush", Some("windows"))]) }],
            ..Default::default()
        });
        let g = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        let rule = |path: &str, pattern: &str, recursive: bool| CloudRule {
            path: path.split('/').filter(|p| !p.is_empty()).map(str::to_lowercase).collect(),
            pattern: pattern.into(),
            recursive,
        };
        let with = |rules: Vec<CloudRule>| {
            let mut env = h.env.clone();
            env.steam_cloud.insert(4242, rules);
            let l = locate(&g, &env, Some(&m));
            (l.cloud, l.cloud_unsynced, l.cloud_partly)
        };
        // No rules read: the mark keeps every file.
        assert_eq!(with(vec![]), (Some("steam"), None, None));
        // Only slot*.lua: global.lua is in no cloud, so the game is backed up.
        assert_eq!(with(vec![rule("kingdom_rush", "slot*.lua", false)]), (None, Some("steam"), Some("steam")));
        assert_eq!(with(vec![rule("Kingdom_Rush", "*.lua", false)]), (Some("steam"), None, None));
        // A rule for another folder: the mark there is judged as before.
        assert_eq!(with(vec![rule("other", "slot*.lua", false)]), (Some("steam"), None, None));
        // Subfolders only with a recursive rule.
        touch(&saves.join("db/a.lua"));
        assert_eq!(with(vec![rule("kingdom_rush", "*.lua", false)]).0, None);
        assert_eq!(with(vec![rule("kingdom_rush", "*.lua", true)]).0, Some("steam"));
        // The player's Steam ID in the rule's path is any folder.
        let id = user.join("AppData/Roaming/Pub/76561190000000000");
        fs::remove_dir_all(&saves).unwrap();
        touch(&id.join("save.dat"));
        touch(&id.join("steam_autocloud.vdf"));
        let m2 = Manifest::new(Data {
            games: vec![Entry { steam_cloud: true, ..entry(&[("<winAppData>/Pub/*", Some("windows"))]) }],
            ..Default::default()
        });
        let mut env = h.env.clone();
        env.steam_cloud.insert(4242, vec![rule("pub/*", "*.dat", false)]);
        assert_eq!(locate(&g, &env, Some(&m2)).cloud, Some("steam"));
        env.steam_cloud.insert(4242, vec![rule("pub/*", "*.sav", false)]);
        assert_eq!(locate(&g, &env, Some(&m2)).cloud, None);
    }

    /// A game's Auto-Cloud rules as Steam's app info has them.
    #[test]
    fn steam_auto_cloud_rules_are_read_from_app_info() {
        use crate::scan::vdf::Vdf;
        let o = |kv: Vec<(&str, Vdf)>| Vdf::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let st = |v: &str| Vdf::Str(v.into());
        let app = o(vec![(
            "appinfo",
            o(vec![(
                "ufs",
                o(vec![(
                    "savefiles",
                    o(vec![
                        (
                            "0",
                            o(vec![
                                ("root", st("WinAppDataRoaming")),
                                ("path", st("Pub\\{64BitSteamID}/Saves")),
                                ("pattern", st("*.sav")),
                                ("recursive", st("1")),
                            ]),
                        ),
                        ("1", o(vec![("root", st("gameinstall")), ("path", st("")), ("pattern", st(""))])),
                    ]),
                )]),
            )]),
        )]);
        let rules = CloudRule::of_app(&app);
        assert_eq!(
            rules,
            [
                CloudRule {
                    path: vec!["pub".into(), "*".into(), "saves".into()],
                    pattern: "*.sav".into(),
                    recursive: true
                },
                CloudRule { path: vec![], pattern: "*".into(), recursive: false },
            ]
        );
        assert!(rules[0].for_folder(Path::new("/p/AppData/Roaming/PUB/7656/Saves")));
        assert!(!rules[0].for_folder(Path::new("/p/AppData/Roaming/Pub/Saves")));
        assert!(!rules[1].for_folder(Path::new("/games/x")), "a root's own rule: no folder here");
        assert!(rules[0].keeps(Path::new("a/b.SAV")));
        assert!(CloudRule::of_app(&o(vec![])).is_empty());
    }

    /// Epic's own launcher keeps a game's saves in its cloud unless its settings turn cloud
    /// saves off, for all games or for this one.
    #[test]
    fn epic_launcher_cloud_saves_can_be_off() {
        let h = home();
        let saves = h.env.xdg_data.join("radiant");
        touch(&saves.join("s.sav"));
        let m = Manifest::new(Data {
            games: vec![Entry { cloud: vec!["epic".into()], ..entry(&[("<xdgData>/radiant", None)]) }],
            ..Default::default()
        });
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            heroic_app: Some("Radiant".into()),
            epic_launcher: true,
            stores: list_stores(crate::model::Source::Epic),
            syncs: Syncs::Store,
            ..Default::default()
        };
        let env = Env { epic: vec![h.env.xdg_data.join("com.epicgames.eglv2")], ..h.env.clone() };
        let egl = env.epic[0].join("settings");
        fs::create_dir_all(&egl).unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud, Some("epic"), "no settings: on");
        fs::write(egl.join("app-settings.json"), r#"{"cloudSavesEnabled": true, "proxy": "x"}"#).unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud, Some("epic"));
        fs::write(egl.join("game-settings.json"), r#"{"cloudSaves": {"Other": false}}"#).unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud, Some("epic"), "another game's");
        fs::write(egl.join("game-settings.json"), r#"{"cloudSaves": {"Radiant": false}}"#).unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud_unsynced, Some("epic"));
        fs::write(egl.join("game-settings.json"), r#"{"cloudSaves": {"Radiant": {"enabled": false}}}"#).unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud_unsynced, Some("epic"));
        fs::remove_file(egl.join("game-settings.json")).unwrap();
        fs::write(egl.join("app-settings.json"), r#"{"cloudSavesEnabled": false}"#).unwrap();
        let l = locate(&g, &env, Some(&m));
        assert_eq!((l.cloud, l.cloud_unsynced), (None, Some("epic")));
        fs::write(egl.join("app-settings.json"), "not json").unwrap();
        assert_eq!(locate(&g, &env, Some(&m)).cloud, Some("epic"), "unreadable: on");
    }

    /// Heroic keeps a game's saves only in the folders it syncs: saves found elsewhere (a folder
    /// left from the game's earlier prefix) are not in its cloud.
    #[test]
    fn heroic_keeps_only_the_saves_in_the_folders_it_syncs() {
        let h = home();
        let cfg = h.env.heroic[0].join("GamesConfig");
        fs::create_dir_all(&cfg).unwrap();
        let pfx = h.env.home.join("Games/Heroic/Prefixes/Cloudy");
        let saves = pfx.join("drive_c/users/player/AppData/Roaming/Cloudy");
        touch(&saves.join("s1.sav"));
        let cloudy = |paths: &[(&str, Option<&str>)]| {
            Manifest::new(Data {
                games: vec![Entry { cloud: vec!["gog".into()], ..entry(paths) }],
                ..Default::default()
            })
        };
        let m = cloudy(&[("<winAppData>/Cloudy", Some("windows"))]);
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            heroic_app: Some("abc".into()),
            stores: list_stores(crate::model::Source::Gog),
            syncs: Syncs::Heroic,
            launch_prefix: Some(pfx.clone()),
            ..Default::default()
        };
        let write = |loc: &str| {
            let json = format!(
                r#"{{"abc": {{"winePrefix": "{}", "autoSyncSaves": true, "gogSaves": [{{"name": "a", "location": "{loc}"}}]}}}}"#,
                pfx.display()
            );
            fs::write(cfg.join("abc.json"), json).unwrap();
        };
        write(&saves.display().to_string());
        assert_eq!(locate(&g, &h.env, Some(&m)).cloud, Some("gog"));
        write("C:/users/player/AppData/Roaming/Cloudy");
        assert_eq!(locate(&g, &h.env, Some(&m)).cloud, Some("gog"), "as Windows writes it");
        // Heroic's folder from an earlier prefix: these saves are in no cloud.
        write(
            &h.env
                .home
                .join("Games/Heroic/Prefixes/Old/drive_c/users/player/AppData/Roaming/Cloudy")
                .display()
                .to_string(),
        );
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!((l.cloud, l.cloud_unsynced, l.cloud_partly), (None, Some("gog"), None));
        // Some of them there: partly.
        touch(&pfx.join("drive_c/users/player/Saved Games/Cloudy/s2.sav"));
        let both = cloudy(&[("<winAppData>/Cloudy", Some("windows")), ("<home>/Saved Games/Cloudy", Some("windows"))]);
        write(&saves.display().to_string());
        let l = locate(&g, &h.env, Some(&both));
        assert_eq!((l.cloud, l.cloud_unsynced, l.cloud_partly), (None, Some("gog"), Some("gog")));
        // A settings folder the list names beside the saves: Heroic syncs the saves, so kept.
        let config = pfx.join("drive_c/users/player/AppData/Local/Cloudy/Config");
        touch(&config.join("GameUserSettings.ini"));
        let mut entry = Entry { cloud: vec!["gog".into()], ..entry(&[("<winAppData>/Cloudy", Some("windows"))]) };
        entry.files.push(FileEntry {
            path: "<winLocalAppData>/Cloudy/Config".into(),
            tags: vec!["config".into()],
            when: vec![When { os: Some("windows".into()), store: None }],
        });
        let with_config = Manifest::new(Data { games: vec![entry], ..Default::default() });
        let l = locate(&g, &h.env, Some(&with_config));
        assert_eq!(l.found.file_count(), 2);
        assert_eq!((l.cloud, l.cloud_unsynced), (Some("gog"), None));
    }

    #[test]
    fn a_heroic_prefix_is_the_games_own_only_when_no_other_game_uses_it() {
        let h = home();
        let cfg = h.env.heroic[0].join("GamesConfig");
        fs::create_dir_all(&cfg).unwrap();
        let pfx = h.env.home.join("Games/Heroic/Prefixes/Thing");
        touch(&pfx.join("drive_c/users/player/AppData/Roaming/Thing/s.sav"));
        let write = |app: &str, p: &Path| {
            fs::write(cfg.join(format!("{app}.json")), format!(r#"{{"{app}":{{"winePrefix":"{}"}}}}"#, p.display()))
                .unwrap()
        };
        write("abc", &pfx);
        let g = GameInfo { heroic_app: Some("abc".into()), ..Default::default() };
        assert!(locate(&g, &h.env, None).guessed);
        write("other", &pfx);
        assert!(!locate(&g, &h.env, None).guessed, "another Heroic game uses the same prefix");
        // Wine's own prefix, or umu's default one: anything run with Wine may use it.
        for shared in [".wine", "Games/umu/umu-default"] {
            let wine = h.env.home.join(shared);
            touch(&wine.join("drive_c/users/player/AppData/Roaming/Thing/s.sav"));
            write("solo", &wine);
            let l = locate(&GameInfo { heroic_app: Some("solo".into()), ..Default::default() }, &h.env, None);
            assert_eq!(l.prefix.as_ref(), Some(&wine));
            assert!(!l.prefix_own && !l.guessed, "{shared}");
        }
    }

    /// Worlds go to the folder the instance uses, whichever they were backed up from.
    #[test]
    fn worlds_go_where_the_instance_keeps_them() {
        let h = home();
        let of = |name: &str, has: &[&str], rel: &str| {
            let inst = h.env.home.join(name);
            has.iter().for_each(|f| touch(&inst.join(f)));
            worlds_in(&inst, Path::new(rel)).to_string_lossy().into_owned()
        };
        let (new, old) = ("minecraft/saves", ".minecraft/saves");
        assert_eq!(of("a", &["instance.cfg", "minecraft/options.txt"], old), new);
        assert_eq!(of("b", &["instance.cfg", ".minecraft/options.txt"], new), old);
        assert_eq!(of("c", &["instance.cfg", ".minecraft/options.txt", "minecraft/options.txt"], new), old);
        assert_eq!(of("d", &["instance.json", "options.txt"], old), "saves");
        // Not started yet: as it was, but for one of a launcher that has no such folder.
        assert_eq!((of("e", &["instance.cfg"], old), of("e", &[], "saves")), (old.to_string(), new.to_string()));
        assert_eq!(of("a", &[], "minecraft/screenshots"), "minecraft/screenshots");
    }

    /// A Steam game's own Steam Cloud folder is found also when the list doesn't name it, and
    /// says Steam Cloud keeps its saves.
    #[test]
    fn a_minecraft_instances_worlds_are_its_saves() {
        let h = home();
        let inst = h.env.home.join(".local/share/PrismLauncher/instances/1.21");
        touch(&inst.join("minecraft/saves/My World/level.dat"));
        touch(&inst.join("minecraft/options.txt"));
        let g = GameInfo {
            names: vec!["Minecraft: 1.21".into()],
            launcher_saves: launcher_saves(crate::model::Source::Minecraft, Some(&inst)),
            ..Default::default()
        };
        let l = locate(&g, &h.env, Some(&Manifest::default()));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&inst.join("minecraft/saves")]);
        assert_eq!(l.found.file_count(), 1);
        // Without worlds, Lodestar still knows where they would be.
        let why = |g: &GameInfo| super::super::report::Why::of(&locate(g, &h.env, None), g, &[]);
        assert_eq!(why(&g), super::super::report::Why::Found);
        fs::remove_dir_all(inst.join("minecraft/saves")).unwrap();
        assert_eq!(why(&g), super::super::report::Why::NoWorlds);
        // Only a Minecraft instance's folder is read so.
        assert!(launcher_saves(crate::model::Source::Steam, Some(&inst)).is_empty());
        assert!(launcher_saves(crate::model::Source::Minecraft, None).is_empty());
    }

    #[test]
    fn a_steam_games_cloud_folder_is_found_and_marks_it_cloud_saved() {
        let mut h = home();
        h.env.steam_users = vec!["77".into()];
        let remote = h.lib.join("userdata/77/4242/remote");
        touch(&remote.join("profile/slot.sav"));
        let mut e = entry(&[("<winDocuments>/MadeUp", Some("windows"))]);
        e.cloud.clear();
        e.steam_cloud = false;
        let m = Manifest::new(Data { games: vec![e], ..Default::default() });
        let g = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&remote]);
        assert_eq!(l.cloud, Some("steam"));
        assert_eq!(left_out(&l, &g, &[]), Some("steam"));
        assert_eq!(left_out(&l, &g, &[crate::saves::CloudSource::Steam]), None);
        assert_eq!(
            left_out(&l, &g, &[crate::saves::CloudSource::Ea, crate::saves::CloudSource::Heroic]),
            Some("steam")
        );
        // Not a Steam game: never looked at.
        let l = locate(&GameInfo { steam_appid: None, ..g }, &h.env, Some(&m));
        assert_eq!((l.found.file_count(), l.cloud), (0, None));
    }

    /// The list naming the Steam Cloud folder itself, or a folder Steam Auto-Cloud keeps, marks
    /// the game cloud-saved; the Steam Cloud folder is looked in before the prefix is guessed at;
    /// and a left-out Steam Cloud folder no longer counts.
    #[test]
    fn steam_cloud_is_seen_however_its_folder_was_found() {
        let mut h = home();
        h.env.steam_users = vec!["77".into()];
        let remote = h.lib.join("userdata/77/4242/remote");
        touch(&remote.join("slot.sav"));
        let user = h.lib.join("steamapps/compatdata/4242/pfx/drive_c/users/steamuser");
        touch(&user.join("AppData/Local/SomeEngine/settings.ini"));
        let steam = list_stores(crate::model::Source::Steam);
        let quiet = |paths: &[(&str, Option<&str>)]| {
            let mut e = entry(paths);
            e.cloud.clear();
            e.steam_cloud = false;
            Manifest::new(Data { games: vec![e], ..Default::default() })
        };
        // The list names the folder (no cloud flag).
        let m = quiet(&[("<root>/userdata/<storeUserId>/4242/remote", None)]);
        let g = GameInfo { stores: steam, ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!((l.found.roots.keys().collect::<Vec<_>>(), l.cloud), (vec![&remote], Some("steam")));
        // The list's paths miss: Steam Cloud's folder, and nothing guessed from the prefix.
        let m = quiet(&[("<winDocuments>/Nowhere", Some("windows"))]);
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!((l.found.roots.keys().collect::<Vec<_>>(), l.guessed), (vec![&remote], false));
        // Left out: the game is no longer taken for cloud-saved.
        let elsewhere = h.env.xdg_data.join("madeup");
        touch(&elsewhere.join("s.sav"));
        let m = quiet(&[("<xdgData>/madeup", Some("linux"))]);
        let off = GameInfo { off: vec![remote.clone()], ..g.clone() };
        let l = locate(&off, &h.env, Some(&m));
        assert_eq!((l.found.roots.keys().collect::<Vec<_>>(), l.cloud), (vec![&elsewhere], None));
        // Emptied, it is still a folder a restore may write to.
        fs::remove_file(remote.join("slot.sav")).unwrap();
        assert!(places(&g, &h.env, Some(&m)).hold(&remote));
        // Steam Auto-Cloud keeps a folder outside `remote`, also one the list names by its saves.
        let m = quiet(&[("<xdgData>/madeup/*.sav", Some("linux"))]);
        assert_eq!(locate(&off, &h.env, Some(&m)).cloud, None);
        touch(&elsewhere.join("steam_autocloud.vdf"));
        assert_eq!(locate(&off, &h.env, Some(&m)).cloud, Some("steam"));
        let m = quiet(&[("<xdgData>/madeup", Some("linux"))]);
        assert_eq!(locate(&off, &h.env, Some(&m)).cloud, Some("steam"));
        // Another game's mark in a publisher's or an engine's folder above isn't this game's.
        let publisher = h.env.xdg_config.join("unity3d/SamePub");
        touch(&publisher.join("GameB/saves/s.dat"));
        touch(&publisher.join("steam_autocloud.vdf"));
        touch(&h.env.xdg_config.join("unity3d/steam_autocloud.vdf"));
        for path in ["<xdgConfig>/unity3d/SamePub/GameB", "<xdgConfig>/unity3d/SamePub/GameB/saves/*.dat"] {
            let m = quiet(&[(path, Some("linux"))]);
            let l = locate(&off, &h.env, Some(&m));
            assert_eq!((l.found.roots.is_empty(), l.cloud), (false, None), "{path}");
        }
    }

    /// A path the list gives only for another store's version of the game isn't looked at.
    #[test]
    fn paths_for_another_stores_version_are_left_out() {
        let h = home();
        let pfx = h.lib.join("steamapps/compatdata/4242/pfx");
        let local = pfx.join("drive_c/users/steamuser/AppData/Local");
        touch(&local.join("Packages/MadeUp_xyz/SystemAppData/wgs/a"));
        touch(&local.join("MadeUp/Steam/s.sav"));
        touch(&local.join("MadeUp/Any/a.sav"));
        let mut e = entry(&[("<winLocalAppData>/Packages/MadeUp_xyz/SystemAppData/wgs", None)]);
        e.files[0].when = vec![When { os: Some("windows".into()), store: Some("microsoft".into()) }];
        e.files.push(FileEntry {
            path: "<winLocalAppData>/MadeUp/Steam".into(),
            when: vec![When { os: None, store: Some("steam".into()) }],
            ..Default::default()
        });
        e.files.push(FileEntry { path: "<winLocalAppData>/MadeUp/Any".into(), ..Default::default() });
        let m = Manifest::new(Data { games: vec![e], ..Default::default() });
        let g = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(
            l.found.roots.keys().collect::<Vec<_>>(),
            [&local.join("MadeUp/Any"), &local.join("MadeUp/Steam")],
            "{:?}",
            l.found
        );
        // A game from no store the list names (Lutris, Faugus …): every path is looked at.
        let any = GameInfo { stores: &[], ..steam_game(&h) };
        assert_eq!(locate(&any, &h.env, Some(&m)).found.roots.len(), 3);
    }

    /// `<root>` is the store's own folder: a GOG game never takes the Steam copy's Steam Cloud
    /// folder, and a Ubisoft Connect game's saves are in the launcher's `savegames`.
    #[test]
    fn root_paths_are_the_games_own_stores() {
        let mut h = home();
        h.env.steam_users = vec!["77".into()];
        let steam_copy = h.lib.join("userdata/77/4242/remote");
        touch(&steam_copy.join("steam-copy.sav"));
        let mut e = entry(&[]);
        e.gog = vec![1111];
        e.files.push(FileEntry {
            path: "<root>/userdata/<storeUserId>/4242/remote".into(),
            when: vec![When { os: None, store: Some("steam".into()) }],
            ..Default::default()
        });
        e.files.push(FileEntry {
            path: "<root>/savegames/<storeUserId>/46".into(),
            when: vec![When { os: Some("windows".into()), store: Some("uplay".into()) }],
            ..Default::default()
        });
        let m = Manifest::new(Data { games: vec![e], ..Default::default() });
        let gog = GameInfo {
            names: vec!["Made-up Quest".into()],
            gog_id: Some(1111),
            install_dir: Some(h.env.home.join("Games/Heroic/MadeUp")),
            stores: list_stores(crate::model::Source::Gog),
            ..Default::default()
        };
        assert_eq!(locate(&gog, &h.env, Some(&m)).found.file_count(), 0);
        // The Steam copy itself still finds it.
        let steam = GameInfo { stores: list_stores(crate::model::Source::Steam), ..steam_game(&h) };
        assert_eq!(locate(&steam, &h.env, Some(&m)).found.roots.keys().collect::<Vec<_>>(), [&steam_copy]);
        // Ubisoft Connect, with Steam installed too: the launcher's folder, any Ubisoft user.
        let launcher = h.env.home.join("Games/ubisoft/drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher");
        let saves = launcher.join("savegames/0f1e2d3c-aaaa-bbbb-cccc-0123456789ab/46");
        touch(&saves.join("1.save"));
        let ubi = GameInfo {
            names: vec!["Made-up Quest".into()],
            install_dir: Some(launcher.join("games/MadeUp")),
            stores: list_stores(crate::model::Source::Ubisoft),
            ..Default::default()
        };
        assert_eq!(locate(&ubi, &h.env, Some(&m)).found.roots.keys().collect::<Vec<_>>(), [&saves]);
    }

    /// `<storeUserId>` under Steam's folder is each Steam user here: the save folder is the game's
    /// own `remote`, never all of `userdata`.
    #[test]
    fn steam_user_ids_are_filled_in() {
        let mut h = home();
        let remote = h.lib.join("userdata/77/4242/remote");
        touch(&remote.join("cloud.sav"));
        touch(&h.lib.join("userdata/77/9999/remote/other.sav"));
        let xbox = h.lib.join("userdata/77/4242/remote/2535463543622774/Saves");
        touch(&xbox.join("s.sav"));
        let m = Manifest::new(Data {
            games: vec![entry(&[
                ("<root>/userdata/<storeUserId>/<storeGameId>/remote", None),
                ("<root>/userdata/<storeUserId>/<storeGameId>/remote/<storeUserId>/Saves", None),
            ])],
            ..Default::default()
        });
        let env = Env::detect(&h.env.home, h.env.steam_roots.clone(), h.env.never.clone());
        assert_eq!(env.steam_users, ["77"]);
        h.env.steam_users = env.steam_users;
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&remote]);
        assert_eq!(l.found.file_count(), 2, "a later <storeUserId> (another service's id) is any folder");
        // Without them known, any user's folder is still found.
        h.env.steam_users.clear();
        let l = locate(&steam_game(&h), &h.env, Some(&m));
        assert_eq!(l.found.file_count(), 2);
    }

    /// Another home than the user's (a test's) never takes the user's XDG folders.
    #[test]
    fn another_home_uses_its_own_xdg_folders() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::detect(t.path(), vec![], vec![]);
        assert_eq!(env.xdg_data, t.path().join(".local/share"));
        assert_eq!(env.xdg_config, t.path().join(".config"));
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

    /// umu keeps `pfx` in a prefix as a link to the prefix: the folder itself is taken.
    #[test]
    fn a_heroic_prefix_made_by_umu_is_the_folder_itself() {
        let h = home();
        let pfx = h.env.home.join("Games/Heroic/Thing");
        fs::create_dir_all(pfx.join("drive_c")).unwrap();
        std::os::unix::fs::symlink(".", pfx.join("pfx")).unwrap();
        let file = h.env.heroic[0].join("GamesConfig/abc123.json");
        touch(&file);
        fs::write(&file, r#"{"abc123":{"winePrefix":"~/Games/Heroic/Thing"}}"#).unwrap();
        let g = GameInfo { heroic_app: Some("abc123".into()), ..Default::default() };
        assert_eq!(prefix_of(&g, &h.env), Some(pfx.clone()));
        assert!(own_prefix(&g, &h.env, &pfx));
        // Proton's own layout: a real `pfx` folder.
        fs::remove_file(pfx.join("pfx")).unwrap();
        fs::create_dir_all(pfx.join("pfx/drive_c")).unwrap();
        assert_eq!(prefix_of(&g, &h.env), Some(pfx.join("pfx")));
    }

    /// The itch app runs every Windows game in one prefix: its Flatpak's, or Wine's own.
    #[test]
    fn an_itch_game_saves_in_the_prefix_all_of_itchs_games_share() {
        use crate::model::{Game, LaunchSpec, Source};
        let mut h = home();
        let its = h.env.home.join(".var/app/io.itch.itch");
        let (own, wine) = (its.join("data/wine"), h.env.home.join(".wine"));
        let mut game = Game::blank("MadeUp");
        game.source = Source::Itch;
        game.source_id = "cave".into();
        game.platform = Some("windows".into());
        game.launch = Some(LaunchSpec::Url("itch://caves/cave/launch".into()));
        game.install_dir = Some(its.join("config/itch/apps/madeup"));
        let info = |g: &Game| GameInfo::of(g, &Default::default());
        let g = info(&game);
        assert!(g.itch);
        assert_eq!(prefix_of(&g, &h.env), None, "nothing was started yet");
        touch(&own.join("drive_c/users/player/AppData/Roaming/MadeUp/s1.sav"));
        touch(&own.join("drive_c/users/player/AppData/Roaming/Other/s1.sav"));
        let listed = Entry { name: "MadeUp".into(), ..entry(&[("<winAppData>/MadeUp", None)]) };
        let m = Manifest::new(Data { games: vec![listed], ..Default::default() });
        let l = locate(&g, &h.env, Some(&m));
        assert_eq!(l.prefix.as_ref(), Some(&own));
        assert_eq!(
            l.found.roots.keys().collect::<Vec<_>>(),
            [&own.join("drive_c/users/player/AppData/Roaming/MadeUp")]
        );
        // Other games save there too: nothing is guessed in it.
        let l = locate(&g, &h.env, None);
        assert!(!l.prefix_own && l.found.roots.is_empty(), "{:?}", l.found.roots);
        // Installed elsewhere, with only the Flatpak here; then with no Flatpak: Wine's own.
        game.install_dir = Some("/games/madeup".into());
        fs::create_dir_all(wine.join("drive_c")).unwrap();
        assert_eq!(prefix_of(&info(&game), &h.env), Some(wine));
        touch(&its.join("config/itch/db/butler.db"));
        h.env.runs = sandbox::Runs::of(&h.env.home, &h.env.xdg_config, &[]);
        assert_eq!(prefix_of(&info(&game), &h.env), Some(own));
        // Not a Linux game, nor one Lodestar starts itself.
        game.platform = Some("linux".into());
        assert_eq!(prefix_of(&info(&game), &h.env), None);
        game.platform = Some("windows".into());
        game.edits.itch.prefix = Some("/games/its-own".into());
        let g = info(&game);
        assert_eq!((g.itch, g.launch_prefix), (false, Some("/games/its-own".into())));
    }

    /// `WINEPREFIX` in the options counts when Lodestar starts the game itself; a launcher starts
    /// it in the prefix of its own settings.
    #[test]
    fn launch_options_set_the_prefix_only_of_a_game_started_directly() {
        use crate::model::{Game, LaunchOverride, LaunchSpec};
        let of = |program: &str, command: Option<&str>| {
            let g = Game {
                launch: Some(LaunchSpec::Command {
                    program: program.into(),
                    args: vec!["x.exe".into()],
                    cwd: None,
                    env: vec![],
                }),
                launch_override: Some(LaunchOverride {
                    options: "WINEPREFIX=/games/p %command%".into(),
                    command: command.map(str::to_string),
                    ..Default::default()
                }),
                ..Game::blank("x")
            };
            options_prefix(&g)
        };
        assert_eq!(of("wine", None), Some("/games/p".into()));
        assert_eq!(of("/usr/bin/lutris", None), None);
        assert_eq!(of("flatpak", None), None);
        assert_eq!(of("lutris", Some("wine x.exe")), Some("/games/p".into()));
        assert_eq!(of("lutris", Some(" ")), None);
        assert_eq!(of("wine", Some("A=1 lutris lutris:rungameid/1")), None);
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
