//! Learning where a game saves from what changed while it was played, for a game whose saves
//! Lodestar can't find: the rules alone. Changed files and what is known go in, folders the
//! player can be asked about come out. Nothing here reads the disk, and no file is ever opened:
//! names, sizes and times are all it goes by.
//!
//! A wrong folder is worse than none (a later restore would put old files into it), so whatever
//! leaves a doubt is never asked about.

pub mod look;

use super::find::{self, is_login};
use super::names::{SETTINGS_ENDINGS, SETTINGS_NAMES, save_stem, split};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A file that changed during a play.
#[derive(Clone, Debug)]
pub struct Changed {
    pub path: PathBuf,
    pub size: u64,
    /// When (Unix seconds).
    pub at: i64,
}

/// What Lodestar knows of the game and of everything around it.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// The game's names.
    pub names: Vec<String>,
    /// The Wine folder it runs in (the one with `drive_c`).
    pub prefix: PathBuf,
    /// Its own folders: where it is installed.
    pub folders: Vec<PathBuf>,
    /// Its ids in stores, and those of other games. A store's emulation may file saves under one,
    /// not always the right one.
    pub ids: HashSet<String>,
    pub other_ids: HashSet<String>,
    /// Folders (and files) the list or the player gave to other games.
    pub others: Vec<PathBuf>,
    /// What changes in other prefixes too ([`place_print`]): Wine's own, or a launcher's.
    pub everywhere: HashSet<u64>,
    /// Folders holding a file that may be a login ([`is_login`]), changed or not.
    pub logins: HashSet<PathBuf>,
    /// Folders found in earlier plays of it, and folders that changed between two plays.
    pub earlier: HashSet<PathBuf>,
    pub between: HashSet<PathBuf>,
    /// Folders that hold other folders: right below a user folder, one may be a publisher's.
    pub with_folders: HashSet<PathBuf>,
    /// Folders with a number for a name that may be a game's id ([`is_id`]).
    pub numbered: HashSet<PathBuf>,
}

impl Known {
    /// Never `folder`: other programs share it, a login is in it, or something another game has.
    pub fn refuses(&self, folder: &Path) -> bool {
        shared_place(&self.prefix, folder)
            || self.logins.iter().any(|l| l.starts_with(folder))
            || self.others.iter().any(|o| o.starts_with(folder) || folder.starts_with(o))
    }
}

/// How sure it is that a folder holds the game's saves, surest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Sure {
    /// The player can be asked.
    Clear,
    /// Likely, outside the prefix's user folders: asked once a second play changes it too.
    Waiting,
    /// Shown only to a player who looks for it.
    #[default]
    Unsure,
}

/// A folder that may hold the game's saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Find {
    pub folder: PathBuf,
    pub sure: Sure,
    /// The files that changed in it, and their size.
    pub files: usize,
    pub bytes: u64,
    /// When the last of them changed.
    pub newest: i64,
    /// In a folder with the game's own id for a name.
    pub by_id: bool,
}

/// A folder without a sign of a save in it isn't one when more than this changed.
const UNSURE_MAX_BYTES: u64 = 100 * 1024 * 1024;
/// This many files of the game's own folder in one minute: an install or an update.
const INSTALL_FILES: usize = 40;
/// Outside the user folders, more changed files than this are the game's data.
const ELSEWHERE_FILES: usize = 200;
/// More clear folders than this say the rules don't fit the game.
pub const MAX_CLEAR: usize = 2;

/// The folders of a prefix's user that programs keep their own folders in, inner ones first.
const USER_FOLDERS: &[&str] =
    &["appdata/roaming", "appdata/local", "appdata/locallow", "documents/my games", "documents", "saved games"];

/// More folders of a prefix's user that aren't one program's: Windows XP's names, the rest.
const MORE_USER_FOLDERS: &[&str] = &[
    "my documents/my games",
    "application data",
    "local settings/application data",
    "desktop",
    "downloads",
    "pictures",
    "music",
    "videos",
];

/// Endings of logs, programs, caches and a game's data.
const NOT_SAVE_ENDINGS: &[&str] = &[
    "log",
    "dmp",
    "mdmp",
    "tmp",
    "temp",
    "etl",
    "pdb",
    "dll",
    "exe",
    "so",
    "lock",
    "pid",
    "dxvk-cache",
    "upipelinecache",
    "ushaderprecache",
    "foz",
    "cache",
    "blf",
    "regtrans-ms",
    "lnk",
    "mp4",
    "bk2",
    "webm",
    "pak",
    "ucas",
    "utoc",
    "bdt",
    "bhd",
];
/// Endings of pictures, sounds and recordings.
const MEDIA_ENDINGS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "gif", "webp", "avif", "jxl", "tga", "dds", "ico", "wav", "ogg", "mp3", "flac",
    "opus", "mkv", "avi", "mov", "webm", "mp4",
];
/// Endings only saves have (and any with `sav` in it).
const SAVE_ENDINGS: &[&str] = &["sl2", "ess", "fos", "lsv", "rxdata", "es3"];
/// A folder for saves, by its whole name without spaces, `_` and `-`. Not `Saved Games` (Windows')
/// nor `Saved` (Unreal's: settings and web data too).
const SAVE_FOLDERS: &[&str] = &[
    "save",
    "saves",
    "savegame",
    "savegames",
    "savedata",
    "savefile",
    "savefiles",
    "gamesave",
    "gamesaves",
    "saveslot",
    "saveslots",
];

/// Letters and digits in lower case, without a trademark's sign.
fn plain(s: &str) -> String {
    let s = s.to_lowercase().replace("(tm)", "").replace("(r)", "");
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `part` of a path is named for the game.
pub fn named_for(part: &str, names: &[String]) -> bool {
    let p = plain(part);
    p.chars().count() > 3
        && names.iter().map(|n| plain(n)).any(|n| n.chars().count() > 3 && (n.contains(&p) || p.contains(&n)))
}

/// The titles in `names`, each without what follows a colon or a dash too.
fn titles(names: &[String]) -> impl Iterator<Item = &str> {
    let short = |n: &str| n.split([':', '–', '—']).next().and_then(|s| s.split(" - ").next()).unwrap_or(n).len();
    names.iter().flat_map(move |n| [n.as_str(), &n[..short(n)]])
}

/// `part` of a path is the game's title, or holds it in whole words (a long one however it is
/// written): more than [`named_for`], which takes a publisher's name in the title too.
fn titled(part: &str, names: &[String]) -> bool {
    /// A shorter title may be a part of any word.
    const LONG: usize = 10;
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).filter(|w| !w.is_empty()).collect()
    };
    let (p, w) = (plain(part), words(part));
    titles(names).any(|t| {
        let (t, of) = (plain(t), words(t));
        let count = t.chars().count();
        p == t && count > 0
            || (count >= LONG && p.contains(&t))
            || (count > 2 && !of.is_empty() && w.windows(of.len()).any(|x| x == of.as_slice()))
    })
}

/// `part` of a path is the game's title and nothing else.
fn is_title(part: &str, names: &[String]) -> bool {
    let p = plain(part);
    !p.is_empty() && titles(names).any(|t| plain(t) == p)
}

/// A folder's name that may be a game's id in a store.
pub fn is_id(name: &str) -> bool {
    name.len() >= 3 && !name.starts_with('0') && name.bytes().all(|b| b.is_ascii_digit())
}

/// A cache, log, shader or crash folder, or such a file (without its ending), in lower case.
fn is_noise(n: &str) -> bool {
    ["cache", "shader", "crash", "telemetry", "analytics", "webview", "dump", "pipeline", "redist", "dxvk", "benchmark"]
        .iter()
        .any(|w| n.contains(w))
        || ["log", "logs", "temp", "tmp", "cef", "sdk", "screenshot", "screenshots"].iter().any(|w| n.ends_with(w))
        || n.starts_with("pso")
}

/// The file's own name says it is a save.
fn save_file(name: &str) -> bool {
    let (stem, end) = split(name);
    end.contains("sav") || SAVE_ENDINGS.contains(&end.as_str()) || save_stem(&stem)
}

pub fn save_folder(name: &str, names: &[String]) -> bool {
    let n: String = name.to_lowercase().chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect();
    // `Saved Games` is Windows'; a game called "Save" isn't a sign.
    SAVE_FOLDERS.contains(&n.as_str()) && !names.iter().any(|g| plain(g) == n)
}

/// A folder for one save of several (`AutoSave-12`, `slot1`): the next one gets another. Never a
/// bare number, which may be a game's or a player's.
fn one_slot(name: &str) -> bool {
    let n = name.to_lowercase();
    let rest = n.trim_end_matches(|c: char| c.is_ascii_digit());
    if rest.is_empty() || !(1..=3).contains(&(n.len() - rest.len())) {
        return false;
    }
    let rest: String = rest.chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect();
    let strip = |s: &str, of: &[&str]| of.iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s).to_string();
    let rest = strip(&rest, &["autosave", "quicksave", "manualsave", "auto", "quick", "manual", "chapter"]);
    let rest = strip(&rest, &["save"]);
    strip(&rest, &["slot"]).is_empty()
}

/// What a changed file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Login,
    /// Another program's, a cache, a log, settings.
    Other,
    MayBe,
}

/// `parts`: its path from the prefix, or from the game's folder (`user`: below a user folder there).
fn kind(parts: &[&str], user: Option<usize>, names: &[String]) -> Kind {
    let Some((file, dirs)) = parts.split_last() else { return Kind::Other };
    if is_login(file) {
        return Kind::Login;
    }
    let dirs: Vec<String> = dirs.iter().map(|d| d.to_lowercase()).collect();
    let top = |d: &str| find::LAUNCHERS_TOP.contains(&d) || find::NOT_SAVES.contains(&d);
    let others_top = match user {
        // Right in a user folder these are programs'; deeper they are the game's own (`Steam/<id>`).
        Some(n) => dirs.get(n).is_some_and(|d| top(d) || find::NETEASE_SDK.contains(&d.as_str())),
        None => dirs.iter().any(|d| top(d) && !named_for(d, names)),
    };
    // Proton's copies of a user folder it replaced: `Documents BACKUP`.
    let in_users = dirs.get(1).is_some_and(|d| d == "users");
    let copy = in_users && dirs.iter().take(5).any(|d| d.ends_with(" backup"));
    let never = |d: &str| {
        find::LAUNCHERS.contains(&d)
            || find::CHROMIUM_DIRS.contains(&d)
            || find::NOT_SAVES_PARTS.iter().any(|p| d.contains(p))
            || is_noise(d)
    };
    // (Not by the user's own name.)
    let mine = |i: usize| in_users && i == 2;
    if others_top || copy || dirs.iter().enumerate().any(|(i, d)| !mine(i) && !named_for(d, names) && never(d)) {
        return Kind::Other;
    }
    let (stem, end) = split(file);
    let settings = SETTINGS_ENDINGS.contains(&end.as_str())
        || (SETTINGS_NAMES.iter().any(|w| stem.contains(w)) && !save_stem(&stem));
    if NOT_SAVE_ENDINGS.contains(&end.as_str())
        || (is_noise(&stem) && !named_for(&stem, names))
        || file.eq_ignore_ascii_case("steam_autocloud.vdf")
        || settings
    {
        return Kind::Other;
    }
    Kind::MayBe
}

/// A file that isn't a log, settings or a login, by its name alone.
pub fn may_be_save(name: &str) -> bool {
    kind(&[name], None, &[]) == Kind::MayBe
}

/// A file that is passing: a cache, a crash dump, a log, a temporary file, a picture, a recording, a program or
/// a game's data. `dirs`: the folders it is in, as far as they are asked about; `names`: the game's.
pub fn is_passing<'a>(name: &str, mut dirs: impl Iterator<Item = &'a str>, names: &[String]) -> bool {
    let (stem, end) = split(name);
    let passing = |n: &str| is_noise(n) && !named_for(n, names);
    NOT_SAVE_ENDINGS.contains(&end.as_str())
        || MEDIA_ENDINGS.contains(&end.as_str())
        || passing(&stem)
        || name.eq_ignore_ascii_case("steam_autocloud.vdf")
        || dirs.any(|d| passing(&d.to_lowercase()))
}

/// Its name may be a save's (not a program's, a picture's or a sound's that is about saving).
pub fn like_a_save(name: &str) -> bool {
    const NOT: &[&str] = &[
        "exe", "dll", "so", "dylib", "py", "pyc", "lua", "js", "css", "html", "class", "svg", "ttf", "otf", "lnk",
        "pak",
    ];
    let (_, end) = split(name);
    save_file(name) && !NOT.contains(&end.as_str()) && !MEDIA_ENDINGS.contains(&end.as_str())
}

/// A place in a prefix (`rel`, from the prefix) as it is compared with other prefixes: lower case,
/// long numbers in the file's name alike (a date, a session). Not in its folders': there one is a
/// game's id, and a store's emulation has the same files for each. Any user's folder is the same
/// place (Proton's `steamuser`, Wine's own).
fn place_key(rel: &Path) -> String {
    let mut dirs: Vec<String> =
        rel.parent().into_iter().flatten().map(|d| d.to_string_lossy().to_lowercase()).collect();
    if dirs.len() > 2 && dirs[1] == "users" && dirs[2] != "public" {
        dirs[2] = "*".into();
    }
    let dir = dirs.join("/");
    let name = rel.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = dir + "/";
    let mut digits = String::new();
    for c in name.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        out.push_str(if digits.len() >= 5 { "#" } else { &digits });
        digits.clear();
        out.push(c);
    }
    out.push_str(if digits.len() >= 5 { "#" } else { &digits });
    out
}

/// [`place_key`] as a number that says nothing of the name, the same in every run (FNV-1a).
pub fn place_print(rel: &Path) -> u64 {
    place_key(rel).bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// `dir` of the prefix is one many programs share: its drive, `Program Files`, a user's folder,
/// Documents, AppData and the like, or above them.
pub fn shared_place(prefix: &Path, dir: &Path) -> bool {
    let Ok(rel) = dir.strip_prefix(prefix) else { return prefix.starts_with(dir) };
    let parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    match parts.as_slice() {
        [] | [_] => true,
        [_, top] if find::SHARED_DRIVE_FOLDERS.contains(&top.as_str()) => true,
        [_, top, ..] if top == "windows" => true,
        [_, _, sub] if sub == "common files" => true,
        [_, users, rest @ ..] if users == "users" => {
            let below = rest.get(1..).unwrap_or_default().join("/");
            let holds = |u: &&str| u.strip_prefix(&below).is_some_and(|r| r.is_empty() || r.starts_with('/'));
            below.is_empty() || USER_FOLDERS.iter().chain(MORE_USER_FOLDERS).any(holds)
        }
        _ => false,
    }
}

/// The stretches of time in which an install or an update wrote to the game's folder: this many
/// files within a minute ([`INSTALL_FILES`]), from the times its files changed.
fn installs(mut at: Vec<i64>) -> Vec<(i64, i64)> {
    at.sort_unstable();
    let mut out: Vec<(i64, i64)> = vec![];
    for w in at.windows(INSTALL_FILES) {
        let (from, to) = (w[0], w[INSTALL_FILES - 1]);
        if to - from >= 60 {
            continue;
        }
        match out.last_mut() {
            Some(l) if from <= l.1 => l.1 = to,
            _ => out.push((from, to)),
        }
    }
    out
}

/// What one folder's changed files say together.
#[derive(Default)]
struct Group {
    files: usize,
    bytes: u64,
    newest: i64,
    user: bool,
    sign: bool,
    doubt: bool,
    by_id: bool,
}

/// Where the game may keep its saves, by what changed in one play: the folders to ask about first.
pub fn learn(changed: &[Changed], k: &Known) -> Vec<Find> {
    // The game's own folder may be inside the prefix: it is the game's first. Not one that holds
    // the prefix's drive or its users (a game installed into the prefix itself).
    let own: Vec<&PathBuf> = k.folders.iter().filter(|d| !shared_place(&k.prefix, d)).collect();
    let game_dir = |p: &Path| own.iter().copied().filter(|d| p.starts_with(d)).max_by_key(|d| d.components().count());
    let installs = installs(changed.iter().filter(|c| game_dir(&c.path).is_some()).map(|c| c.at).collect());
    let installed = |c: &Changed| installs.iter().any(|(from, to)| (*from..=*to).contains(&c.at));
    let mut groups: HashMap<PathBuf, Group> = HashMap::new();
    let mut logins: Vec<PathBuf> = vec![];
    for c in changed {
        // (A name that isn't text can't be backed up.)
        let (Some(dir), Some(_)) = (c.path.parent(), c.path.to_str()) else { continue };
        let game = game_dir(&c.path);
        let Some(root) = game.or(Some(&k.prefix).filter(|p| c.path.starts_with(p))) else { continue };
        let Ok(rel) = c.path.strip_prefix(root) else { continue };
        let parts: Vec<&str> = rel.iter().filter_map(|p| p.to_str()).collect();
        // The user folder it is below (`drive_c/users/<name>/AppData/Local`), by how many parts.
        let lower: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
        let in_users = game.is_none() && lower.len() > 3 && lower[..2] == ["drive_c", "users"];
        let below = |u: &&&str| {
            let n = u.split('/').count();
            lower.len() > 3 + n && lower[3..3 + n].join("/") == **u
        };
        let user = USER_FOLDERS.iter().filter(|_| in_users).find(below).map(|u| 3 + u.split('/').count());
        match kind(&parts, user, &k.names) {
            Kind::Login => {
                logins.push(dir.to_path_buf());
                continue;
            }
            Kind::Other => continue,
            Kind::MayBe => {}
        }
        if (game.is_some() && installed(c))
            || (game.is_none() && k.everywhere.contains(&place_print(rel)))
            || k.others.iter().any(|o| c.path.starts_with(o))
        {
            continue;
        }
        // The folder shared with other programs, or the game's own, that is never offered itself.
        let top_parts = user.unwrap_or(usize::from(game.is_none()));
        let top: PathBuf = root.join(parts[..top_parts.min(parts.len() - 1)].iter().collect::<PathBuf>());
        if dir == top {
            continue;
        }
        let inner = &parts[top_parts..parts.len() - 1];
        let upto = |n: usize| top.join(inner[..n].iter().collect::<PathBuf>());
        let games_own = game.is_some() || inner.iter().any(|d| titled(d, &k.names));
        // Only then is a folder above one with a number for a name the game's alone.
        let whole = game.is_some() || inner.iter().any(|d| is_title(d, &k.names));
        let named = inner.iter().position(|d| save_folder(d, &k.names));
        let folder = match named {
            // `<store emulator>/saves/<number>`: every game's saves are in the one above.
            Some(i) if !whole => {
                let id = inner.iter().skip(i + 1).position(|d| is_id(d)).map_or(0, |n| n + 1);
                upto(i + 1 + id)
            }
            Some(i) => upto(i + 1),
            None => {
                let mut n = inner.len();
                while n > 1 && one_slot(inner[n - 1]) && !shared_place(&k.prefix, &upto(n - 1)) {
                    n -= 1;
                }
                upto(n)
            }
        };
        let ids = || inner.iter().filter(|p| is_id(p));
        let anothers = ids().any(|n| k.other_ids.contains(*n) && !k.ids.contains(*n));
        // Right below a folder programs share, with folders in it and without the game's title: a
        // publisher's. With numbered folders in it: perhaps every game's of a store emulator.
        let publishers = (!games_own
            && k.with_folders.contains(&folder)
            && folder.parent().is_some_and(|p| shared_place(&k.prefix, p)))
            || (!whole && k.numbered.iter().any(|n| *n != folder && n.starts_with(&folder)));
        let g = groups.entry(folder.clone()).or_default();
        g.files += 1;
        g.bytes += c.size;
        g.newest = g.newest.max(c.at);
        g.user = user.is_some();
        g.sign |= named.is_some() || parts.last().is_some_and(|f| save_file(f));
        g.doubt |= anothers || publishers || k.between.iter().any(|b| b.starts_with(&folder));
        g.by_id |= ids().any(|n| k.ids.contains(*n));
    }
    // What holds a doubtful folder is as doubtful.
    let doubtful: Vec<PathBuf> = groups.iter().filter(|(_, g)| g.doubt).map(|(f, _)| f.clone()).collect();
    for (folder, g) in &mut groups {
        g.doubt |= doubtful.iter().any(|d| d.starts_with(folder));
    }
    let mut out: Vec<Find> = groups
        .into_iter()
        .filter(|(folder, _)| !k.refuses(folder) && !logins.iter().any(|l| l.starts_with(folder)))
        .filter_map(|(folder, g)| {
            let sure = match g {
                Group { sign: true, doubt: true, .. } => Sure::Unsure,
                Group { sign: true, user: true, .. } => Sure::Clear,
                Group { sign: true, files, .. } if files < ELSEWHERE_FILES => {
                    if k.earlier.contains(&folder) {
                        Sure::Clear
                    } else {
                        Sure::Waiting
                    }
                }
                Group { user: true, bytes, .. } if bytes < UNSURE_MAX_BYTES => Sure::Unsure,
                _ => return None,
            };
            Some(Find { folder, sure, files: g.files, bytes: g.bytes, newest: g.newest, by_id: g.by_id })
        })
        .collect();
    // Of clear folders in one another, the outer one.
    let clear: Vec<PathBuf> = out.iter().filter(|f| f.sure == Sure::Clear).map(|f| f.folder.clone()).collect();
    out.retain(|f| f.sure != Sure::Clear || !clear.iter().any(|c| *c != f.folder && f.folder.starts_with(c)));
    if out.iter().filter(|f| f.sure == Sure::Clear).count() > MAX_CLEAR {
        out.iter_mut().for_each(|f| f.sure = Sure::Unsure);
    }
    out.sort_by(|a, b| {
        let key = |f: &Find| (f.sure, !f.by_id, std::cmp::Reverse(f.files));
        key(a).cmp(&key(b)).then_with(|| a.folder.cmp(&b.folder))
    });
    out
}

#[cfg(test)]
mod tests;
