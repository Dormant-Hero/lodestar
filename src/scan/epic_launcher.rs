//! Epic's own Linux launcher ("Epic Games Launcher", shipped as an AppImage; its data folder is
//! `com.epicgames.eglv2`). Only the files below are read, never its login, cookie or storage files.
//!
//! * Installed games: `~/.local/share/com.epicgames.eglv2/installations.jsonl`, JSON Lines written
//!   append-only: a header line `{version, writtenAt, entries}`, then one line per change of an
//!   install. The last line of an `installationId` is its state, and only `complete: true` counts
//!   (`false` while it downloads). A last line that isn't a complete install (an uninstall,
//!   whatever form it takes) ends the game's listing, and so does a `dir` that is gone.
//!   Fields used: `installationId`, `complete`, `dir`, `platform`, `namespace`, `itemId`,
//!   `artifactId`, `launchExecutable` (relative to `dir`).
//! * Title, developer, pictures: `cache/prod/catalog-cache.json`, `items.<itemId>.item` =
//!   `{title, developer, description, mainGameItem, categories, keyImages: [{type, url, localUrl}]}`.
//!   The picture types are the ones Heroic uses for Epic games (`DieselGameBoxTall` cover,
//!   `DieselGameBox` background, `DieselGameBoxLogo` logo); a picture counts when it is a file:
//!   its `localUrl` (an image inside Epic's cache folder), or Heroic's cached copy of the URL.
//! * Size: `cache/manifest-summaries/<installationId>.json` `installSize`, when the id is a plain
//!   file name.
//! * Start: `com.epicgames.launcher://apps/<namespace>%3A<itemId>%3A<artifactId>?action=launch&silent=true`.
//!   With the launcher closed it opens it and starts the game once. Never the game's own .exe:
//!   the launcher hands the game its login.
//!
//! `source_id` = `artifactId`, which is also Legendary's (and Heroic's) app name of the game, so a
//! game both launchers have is one library entry (`heroic::scan` merges them).
//!
//! The data folder is found by itself; `scan.extra_epic_dirs` (Settings → Libraries → Epic Games)
//! adds folders for a launcher kept somewhere else.
//!
//! A list that can't be read (too large, not a file) fails this part only: `heroic::scan` reports
//! it as a `Part` error, and the launcher's games keep what an earlier scan found.

use super::ScanContext;
use super::desktop::common;
use super::heroic::{platform, s};
use crate::model::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The launcher's data folder name under `~/.local/share`.
pub const DATA_FOLDER: &str = "com.epicgames.eglv2";
/// The launcher's link scheme (`x-scheme-handler/com.epicgames.launcher`).
pub const SCHEME: &str = "com.epicgames.launcher";

/// `Install::via` of a game this launcher installed.
pub const VIA: &str = "epic-launcher";

/// Its window class (`StartupWMClass` of its menu entry).
const WM_CLASS: &str = "EpicGamesLauncher";

/// One complete install from `installations.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub installation_id: String,
    pub dir: PathBuf,
    pub platform: String,
    pub namespace: String,
    pub item_id: String,
    pub artifact_id: String,
    /// The game's program, relative to `dir`.
    pub executable: Option<String>,
}

/// An id the launcher wrote, safe to put in a file name or a link.
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !id.contains("..")
}

/// The complete installs of an `installations.jsonl`, in the order they first appear. The last
/// line of each `installationId` decides; lines that don't parse (the header, a line being
/// written) and installs without the ids a launch needs are left out.
pub fn parse_installations(text: &str) -> Vec<Installation> {
    let mut order: Vec<String> = vec![];
    let mut last: HashMap<String, Value> = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let id = s(&v, "installationId").to_string();
        if id.is_empty() {
            continue;
        }
        if !last.contains_key(&id) {
            order.push(id.clone());
        }
        last.insert(id, v);
    }
    order
        .into_iter()
        .filter_map(|id| {
            let v = &last[&id];
            if v.get("complete").and_then(Value::as_bool) != Some(true) {
                return None;
            }
            let dir = s(v, "dir");
            let (namespace, item_id, artifact_id) = (s(v, "namespace"), s(v, "itemId"), s(v, "artifactId"));
            if !dir.starts_with('/') || ![namespace, item_id, artifact_id].iter().all(|x| safe_id(x)) {
                return None;
            }
            let exe = s(v, "launchExecutable");
            Some(Installation {
                installation_id: id,
                dir: PathBuf::from(dir),
                platform: s(v, "platform").to_string(),
                namespace: namespace.to_string(),
                item_id: item_id.to_string(),
                artifact_id: artifact_id.to_string(),
                executable: (!exe.is_empty() && !exe.contains("..")).then(|| exe.to_string()),
            })
        })
        .collect()
}

/// The link that starts a game through the launcher.
pub fn launch_url(namespace: &str, item_id: &str, artifact_id: &str) -> String {
    let e = common::percent_encode;
    format!("{SCHEME}://apps/{}%3A{}%3A{}?action=launch&silent=true", e(namespace), e(item_id), e(artifact_id))
}

/// The `artifactId` a launch link names (a menu shortcut that starts an Epic game).
pub fn artifact_of_link(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let ids = rest.strip_prefix("apps/")?.split(['?', '#']).next()?;
    let ids = common::percent_decode(ids, false);
    let artifact = ids.split(':').nth(2)?;
    safe_id(artifact).then(|| artifact.to_string())
}

/// A link of this launcher.
pub fn is_link(url: &str) -> bool {
    url.trim().split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// The launcher's data folders: its usual place and the user's extra folders (each the data
/// folder itself, or a folder holding it), those that exist.
pub fn data_dirs(ctx: &ScanContext) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    let candidates =
        std::iter::once(ctx.data_home().join(DATA_FOLDER)).chain(ctx.config.extra_epic_dirs.iter().map(|d| {
            if d.join("installations.jsonl").exists() || !d.join(DATA_FOLDER).is_dir() {
                d.clone()
            } else {
                d.join(DATA_FOLDER)
            }
        }));
    for d in candidates {
        if d.is_dir() && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Where the launcher was found, for Settings → Libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detection {
    /// Its data folder (the first one that exists).
    pub data_dir: Option<PathBuf>,
    /// The data folder is one the user added (`scan.extra_epic_dirs`), not the usual one.
    pub set_by_hand: bool,
    /// Its menu entry, looked for only when there is no data folder.
    pub app: Option<PathBuf>,
}

/// Look for the launcher: its data folder, else its menu entry. Without a data folder it reads
/// every menu entry: call it off the UI thread.
pub fn detect(ctx: &ScanContext) -> Detection {
    let data_dir = data_dirs(ctx).into_iter().next();
    let set_by_hand = data_dir.as_ref().is_some_and(|d| *d != ctx.data_home().join(DATA_FOLDER));
    let app = if data_dir.is_none() { menu_entry(ctx) } else { None };
    Detection { data_dir, set_by_hand, app }
}

/// The launcher's menu entry: `StartupWMClass=EpicGamesLauncher`, or a handler of its links.
pub fn menu_entry(ctx: &ScanContext) -> Option<PathBuf> {
    let mut dirs = vec![ctx.data_home().join("applications")];
    dirs.extend(ctx.xdg_data_dirs.iter().map(|d| d.join("applications")));
    let mime = format!("x-scheme-handler/{SCHEME}");
    dirs.iter().find_map(|dir| {
        let rd = std::fs::read_dir(dir).ok()?;
        rd.flatten().take(5000).map(|e| e.path()).find(|p| {
            p.extension().is_some_and(|x| x == "desktop")
                && super::util::read_text(p).ok().and_then(|t| super::desktop::DesktopEntry::parse(&t)).is_some_and(
                    |e| {
                        e.get("StartupWMClass").is_some_and(|c| c.eq_ignore_ascii_case(WM_CLASS))
                            || e.get("MimeType")
                                .is_some_and(|m| m.split(';').any(|t| t.trim().eq_ignore_ascii_case(&mime)))
                    },
                )
        })
    })
}

/// The command that opens the launcher: its menu entry's program (without a link to open),
/// else its AppImage wherever it is kept. Reads files: not on the UI thread.
pub fn open_command(ctx: &ScanContext) -> Option<(String, Vec<String>)> {
    let from_entry = menu_entry(ctx).and_then(|p| {
        let text = super::util::read_text(&p).ok()?;
        let argv = super::desktop::parse_exec(super::desktop::DesktopEntry::parse(&text)?.get("Exec")?);
        let (program, args) = argv.split_first()?;
        crate::launch::find_in_path(program)?;
        Some((program.clone(), args.to_vec()))
    });
    from_entry.or_else(|| crate::app_locate::command(&crate::app_locate::EPIC_LAUNCHER, &ctx.home))
}

/// A catalogue item that is a game: not DLC, not Unreal Engine or one of its add-ons.
fn is_game(item: &Value) -> bool {
    if item.get("mainGameItem").is_some_and(|v| !v.is_null()) || s(item, "namespace") == "ue" {
        return false;
    }
    let cats = item.get("categories").and_then(Value::as_array).into_iter().flatten().map(|c| s(c, "path"));
    !cats.into_iter().any(|c| matches!(c, "addons" | "digitalextras" | "plugins" | "engines" | "assets"))
}

/// Where Epic's launcher keeps the catalogue's pictures: its cache folder (in `$XDG_CACHE_HOME`
/// when that is set, else `~/.cache`), and the data folder's own.
fn epic_caches(home: &Path, xdg_cache_home: Option<std::ffi::OsString>, data: &Path) -> Vec<PathBuf> {
    let cache_home = xdg_cache_home.map(PathBuf::from).filter(|p| p.is_absolute());
    let mut caches = vec![home.join(".cache").join(DATA_FOLDER), data.join("cache")];
    if let Some(c) = cache_home.map(|c| c.join(DATA_FOLDER)).filter(|c| !caches.contains(c)) {
        caches.insert(0, c);
    }
    caches
}

/// Why `list` couldn't be read, in words for Settings (the system's own, without its error
/// number, when there are none plainer).
fn why_unreadable(e: &std::io::Error, list: &Path) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        return "you don't have permission to read it".into();
    }
    if e.raw_os_error() == Some(libc::ELOOP) {
        return "it is a link that leads back to itself".into();
    }
    let why = e.to_string();
    let why = why.strip_prefix(&format!("{}: ", list.display())).unwrap_or(&why);
    let why = match why.rfind(" (os error ") {
        Some(i) if why.ends_with(')') => &why[..i],
        _ => why,
    };
    let mut chars = why.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

/// Installed games of every data folder (the same `artifactId` once). `image_caches`: Heroic's
/// picture caches, which may hold the catalogue's pictures (`sha256(url)` file names).
pub fn scan(ctx: &ScanContext, image_caches: &[PathBuf]) -> anyhow::Result<Vec<ScannedGame>> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    for dir in data_dirs(ctx) {
        let list = dir.join("installations.jsonl");
        // Regular files only, size-capped: a FIFO or a device never blocks the scan.
        let text = match super::util::read_text(&list) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => anyhow::bail!("couldn't read {}: {}", list.display(), why_unreadable(&e, &list)),
        };
        let catalog = super::heroic::read_json_opt(&dir.join("cache/prod/catalog-cache.json"));
        let pictures = Pictures {
            epic_caches: epic_caches(&ctx.home, std::env::var_os("XDG_CACHE_HOME"), &dir)
                .iter()
                .filter_map(|c| std::fs::canonicalize(c).ok())
                .collect(),
            heroic_caches: image_caches,
        };
        for inst in parse_installations(&text) {
            // A game whose folder is gone (deleted by hand, a drive not mounted) isn't installed.
            if !is_install_folder(&inst.dir, &ctx.home) || seen.contains(&inst.artifact_id) {
                continue;
            }
            let item = catalog.as_ref().and_then(|c| c.get("items")?.get(&inst.item_id)?.get("item"));
            if item.is_some_and(|i| !is_game(i)) {
                continue;
            }
            seen.insert(inst.artifact_id.clone());
            out.push(game(&dir, &inst, item, &pictures));
        }
    }
    Ok(out)
}

/// A folder that exists and can hold one game: not `/`, the home folder or one above it.
fn is_install_folder(dir: &Path, home: &Path) -> bool {
    let Ok(dir) = std::fs::canonicalize(dir) else { return false };
    let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    dir.is_dir() && !home.starts_with(&dir)
}

/// The manifest summary that holds an install's size; none for an id that isn't a plain file
/// name (it could point the read anywhere).
fn size_file(data_dir: &Path, installation_id: &str) -> Option<PathBuf> {
    safe_id(installation_id).then(|| data_dir.join("cache/manifest-summaries").join(format!("{installation_id}.json")))
}

/// Where a catalogue picture may come from.
struct Pictures<'a> {
    /// Epic's cache folders (resolved): a `localUrl` counts only inside one.
    epic_caches: Vec<PathBuf>,
    /// Heroic's picture caches.
    heroic_caches: &'a [PathBuf],
}

fn game(dir: &Path, inst: &Installation, item: Option<&Value>, pictures: &Pictures) -> ScannedGame {
    let exe_stem = inst
        .executable
        .as_deref()
        .and_then(|e| Path::new(e).file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = super::heroic::folder_name(&inst.dir.to_string_lossy());
    let title = super::heroic::first_nonempty(&[item.map(|i| s(i, "title")).unwrap_or(""), &exe_stem, &folder]);
    let mut g = ScannedGame::new(Source::Epic, &inst.artifact_id, title);
    g.launch = Some(LaunchSpec::Url(launch_url(&inst.namespace, &inst.item_id, &inst.artifact_id)));
    g.install_dir = Some(inst.dir.clone());
    g.installed = true;
    g.platform = platform(&inst.platform);
    g.size_bytes = size_file(dir, &inst.installation_id)
        .and_then(|f| super::heroic::read_json_opt(&f))
        .and_then(|v| v.get("installSize")?.as_u64())
        .filter(|&n| n > 0);
    if let Some(item) = item {
        let dev = s(item, "developer");
        if !dev.is_empty() {
            g.meta.developer = Some(dev.to_string());
        }
        // Small games' "description" is often just the title again.
        let desc = s(item, "description");
        if !desc.is_empty() && desc != title {
            g.meta.description = Some(desc.to_string());
        }
        let pic = |kinds: &[&str]| -> Option<PathBuf> {
            let images = item.get("keyImages").and_then(Value::as_array)?;
            kinds.iter().find_map(|k| images.iter().filter(|i| s(i, "type") == *k).find_map(|i| picture(i, pictures)))
        };
        g.art.cover = pic(&["DieselGameBoxTall"]);
        g.art.banner = pic(&["DieselGameBox"]);
        g.art.hero = g.art.banner.clone();
        g.art.logo = pic(&["DieselGameBoxLogo"]);
        g.art.icon = pic(&["Thumbnail"]);
    }
    g
}

/// A key image as a file: its `localUrl` when that is an image in Epic's cache, or Heroic's
/// cached copy of its URL.
fn picture(image: &Value, pictures: &Pictures) -> Option<PathBuf> {
    let local = common::local_art(s(image, "localUrl")).filter(|p| {
        std::fs::canonicalize(p).is_ok_and(|real| pictures.epic_caches.iter().any(|c| real.starts_with(c)))
            && is_image(p)
    });
    if local.is_some() {
        return local;
    }
    let url = s(image, "url");
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let name = common::sha256_hex(url.as_bytes());
    pictures.heroic_caches.iter().find_map(|c| super::util::file_if_exists(c.join(&name)))
}

/// A regular file that starts like a PNG, JPEG, WebP or GIF (Epic's cache names its files by
/// hash, without an extension).
fn is_image(p: &Path) -> bool {
    use std::io::Read as _;
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::with_capacity(16);
    std::fs::File::open(p).and_then(|f| f.take(16).read_to_end(&mut head)).is_ok()
        && crate::metadata::parse::image_ext(&head).is_some()
}

#[cfg(test)]
mod tests;
