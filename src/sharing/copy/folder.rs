//! Which folder a PC game is, or why that can't be told. Whoever wrote the entry in the library only had to name the
//! program: its folder may be one below the game's (`bin/x64`), or one with everything else in it too (`~/Downloads`).
//! So nothing is guessed wider than what is surely the game's, and each folder is looked at where links lead.

use crate::addgame::{is_excluded_program, is_for_many, is_generic, is_windows_name, norm_name};
use crate::emulation::detect::xdg_user_dir;
use crate::saves::lutris::{BIN_DIRS, too_broad};
use std::collections::HashSet;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Why a game's folder can't be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// The program isn't there (now).
    Gone,
    /// What starts it isn't a file of the game, or isn't in the folder the player set; or that folder may be one for
    /// many things, or only a part of the game, and the player set none.
    Unclear,
    /// The folder is one for many things: the home folder, a drive, `Downloads`.
    Wide,
    /// It is in a Windows folder of Wine or Proton, at a place that isn't one game's alone; or it holds one.
    Prefix,
    /// It is in one that a store's launcher is in too.
    BesideStore,
    /// Another game of the library is in it.
    Shared,
    /// A store's launcher keeps it.
    Store,
}

/// What is known of the folder besides the program's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    Nothing,
    /// The player's own word.
    Set(PathBuf),
    /// Folders its launcher has for it.
    Launcher(Vec<PathBuf>),
}

/// Another game of the library.
#[derive(Clone, Debug, Default)]
pub struct Other {
    pub name: String,
    /// Its program, folder and files, as far as they are known.
    pub at: Vec<PathBuf>,
    /// A store's launcher keeps it.
    pub store: bool,
}

/// What else there is on this PC.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub home: PathBuf,
    /// Lodestar's own folders, the backups, the launchers' data.
    pub never: Vec<PathBuf>,
    /// The library without the game.
    pub others: Vec<Other>,
}

/// A game's folder, links followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Its {
    pub dir: PathBuf,
    /// What starts it, a file in there.
    pub program: PathBuf,
}

/// Folders programs are in, below the game's own, besides [`BIN_DIRS`].
const MORE_BIN_DIRS: &[&str] = &[
    "linux",
    "linux32",
    "linux64",
    "linux_x64",
    "lin64",
    "x86_64",
    "amd64",
    "win_x64",
    "win_x86",
    "bin_x64",
    "bin_x86",
    "windows",
];
/// What the name of such a folder begins with, whatever build it is for: `x64_dx12`, `Win64_Shipping`, `linux-x86`.
const BUILDS: &[&str] = &["bin", "win", "windows", "linux", "lin", "x", "amd"];
/// Folders that may be a part of a game too, with the rest beside them.
const PARTS: &[&str] = &[
    "client",
    "release",
    "debug",
    "build",
    "dist",
    "game",
    "launcher",
    "app",
    "application",
    "program",
    "exe",
    "main",
    "data",
    "retail",
    "builds",
];
/// Words that a game's name may have in it, and that are what people call folders of their own.
const COMMON: &[&str] = &[
    "archive",
    "art",
    "books",
    "code",
    "collection",
    "company",
    "demo",
    "demos",
    "design",
    "dev",
    "disk",
    "download",
    "drive",
    "family",
    "files",
    "folder",
    "garden",
    "godot",
    "health",
    "home",
    "house",
    "job",
    "learning",
    "life",
    "media",
    "mine",
    "misc",
    "money",
    "movie",
    "movies",
    "music",
    "new",
    "notes",
    "office",
    "old",
    "other",
    "paper",
    "papers",
    "personal",
    "photo",
    "photos",
    "private",
    "project",
    "projects",
    "recipes",
    "retro",
    "runtime",
    "sandbox",
    "school",
    "secret",
    "secrets",
    "server",
    "setup",
    "share",
    "shared",
    "storage",
    "stories",
    "story",
    "studio",
    "stuff",
    "tax",
    "taxes",
    "test",
    "tests",
    "tool",
    "tools",
    "travel",
    "unity",
    "university",
    "unreal",
    "video",
    "videos",
    "work",
    "world",
    "writing",
];
/// What is put behind a game's name in its folder's.
const ADDED: &[&str] = &["gog", "goty", "linux", "windows", "win", "game", "portable"];
/// What only a home folder or a Windows user's has in it.
const OF_A_PERSON: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".bashrc",
    ".bash_history",
    ".mozilla",
    "NTUSER.DAT",
    "ntuser.dat",
    "AppData",
    "Application Data",
];
/// Folders for many things, besides those Lodestar knows of when a game is added.
const FOR_MANY: &[&str] = &[
    "pictures",
    "videos",
    "music",
    "public",
    "templates",
    "download",
    "dropbox",
    "nextcloud",
    "onedrive",
    "google drive",
    "programs",
    "apps",
    "software",
    "roms",
    "emulators",
    "backup",
    "backups",
    "temp",
    "tmp",
    "my games",
    "users",
    "steamlibrary",
    "spiele",
    "jeux",
    "juegos",
    "giochi",
    "jogos",
    "spellen",
    "spel",
    "spill",
    "gry",
    "hry",
    "pelit",
    "oyunlar",
    "игры",
    "ігри",
    "ゲーム",
    "游戏",
    "遊戲",
    "게임",
];
/// Where Windows' programs go, on its drive.
const PROGRAMS: &[&str] = &["program files", "program files (x86)"];
/// Folders on that drive which are Windows' own, or a person's.
const OF_WINDOWS: &[&str] = &[
    "windows",
    "windows.old",
    "users",
    "documents and settings",
    "programdata",
    "perflogs",
    "$recycle.bin",
    "recycler",
    "system volume information",
];
/// What the folders among the programs begin with that are Windows' too.
const ITS_PROGRAMS: &[&str] = &["common files", "internet explorer", "windows", "microsoft", "installshield"];
/// Folders that store launchers put their games in, or are in themselves.
const OF_STORES: &[&str] = &[
    "epic games",
    "origin games",
    "amazon games",
    "gog galaxy",
    "ubisoft game launcher",
    "riot games",
    "battle.net",
    "hoyoplay",
    "mihoyo launcher",
    "steam",
];
/// What a store's launcher puts into the folder of its game, and what stays there without it: Epic's, EA's,
/// Battle.net's, Ubisoft's.
const BY_A_STORE: &[&str] =
    &[".egstore", "__Installer", ".build.info", ".battle.net", "uplay_install.manifest", "uplay_install.state"];
/// Where those launchers are, among the programs, on the drive or among its games.
const LAUNCHERS: &[&str] = &[
    "Battle.net",
    "Ubisoft/Ubisoft Game Launcher",
    "Electronic Arts/EA Desktop",
    "EA Desktop",
    "Origin",
    "Epic Games/Launcher",
    "Rockstar Games/Launcher",
    "GOG Galaxy",
    "Amazon Games",
    "HoYoPlay",
    "miHoYo Launcher",
    "Riot Games",
    // (Proton makes `Steam/steamapps` and more itself.)
    "Steam/steamapps/common",
    "Steam/package",
];
/// What those keep elsewhere on the drive.
const THEIR_FILES: &[&str] =
    &["ProgramData/Battle.net/Agent/product.db", "ProgramData/Riot Games/RiotClientInstalls.json"];
/// What a second entry for the same game is called, besides its name.
const ITS_TOOLS: &[&str] = &[
    "settings",
    "setting",
    "config",
    "configuration",
    "configurator",
    "options",
    "setup",
    "launcher",
    "editor",
    "benchmark",
    "tool",
    "tools",
    "updater",
];
/// So far above its program a folder called like the game is looked for.
const HIGHEST: usize = 4;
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

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn is_bin(p: &Path) -> bool {
    let name = name_of(p);
    // (Whatever a build for another system is called: `Binaries/WinGDK`.)
    BIN_DIRS.contains(&name.as_str())
        || MORE_BIN_DIRS.contains(&name.as_str())
        || p.parent().is_some_and(|above| ["bin", "binaries"].contains(&name_of(above).as_str()))
        || is_a_build(&name)
}

/// Whether a folder of this name (lower case) has a build in it: `bin_dx11`, `win64eos`, `x86-64-v3`.
fn is_a_build(name: &str) -> bool {
    match &words(name)[..] {
        [first] => first == "bin",
        // (`X4`, `X Rebirth` and `Win That War` are games.)
        [first, next, ..] => {
            BUILDS.contains(&first.as_str())
                && (first == "bin" || first.starts_with("lin") || ["32", "64", "86"].contains(&next.as_str()))
        }
        [] => false,
    }
}

/// A letter without its accent: `Pokémon` is `Pokemon` in many folders.
fn plain(c: char) -> char {
    const LETTERS: &[(&str, char)] = &[
        ("àáâãäå", 'a'),
        ("èéêë", 'e'),
        ("ìíîï", 'i'),
        ("òóôõöō", 'o'),
        ("ùúûüū", 'u'),
        ("ç", 'c'),
        ("ñ", 'n'),
        ("ÀÁÂÃÄÅ", 'A'),
        ("ÈÉÊË", 'E'),
        ("ÌÍÎÏ", 'I'),
        ("ÒÓÔÕÖŌ", 'O'),
        ("ÙÚÛÜŪ", 'U'),
        ("Ç", 'C'),
        ("Ñ", 'N'),
    ];
    LETTERS.iter().find(|(with, _)| with.contains(c)).map_or(c, |l| l.1)
}

/// The words of a name with its Roman numbers as others write them: `DARK SOULS III` is `Dark Souls 3`.
fn said(name: &str) -> Vec<String> {
    const ROMAN: &[&str] =
        &["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv", "xvi"];
    let mut all = words(name);
    for w in all.iter_mut().skip(1) {
        if let Some(n) = ROMAN.iter().position(|r| r == w) {
            *w = (n + 2).to_string();
        }
    }
    all
}

/// The words of a name, lower case: `TheWitcher3_GOG` has four.
fn words(name: &str) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    let mut last = None::<char>;
    for c in name.chars().filter(|c| !matches!(c, '\'' | '\u{2019}')).map(plain) {
        if !c.is_alphanumeric() {
            last = None;
            continue;
        }
        let same = last.is_some_and(|l| l.is_numeric() == c.is_numeric() && !(l.is_lowercase() && c.is_uppercase()));
        if !same {
            all.push(String::new());
        }
        if let Some(word) = all.last_mut() {
            word.extend(c.to_lowercase());
        }
        last = Some(c);
    }
    all
}

/// Whether some of `words`, one after another, are `whole` together: from which on, and how many.
fn run(words: &[String], whole: &str) -> Option<(usize, usize)> {
    (0..words.len()).find_map(|from| {
        let mut rest = whole;
        let n = words[from..].iter().take_while(|w| {
            rest.strip_prefix(w.as_str()).is_some_and(|r| {
                rest = r;
                true
            })
        });
        let n = n.count();
        (n > 0 && rest.is_empty()).then_some((from, n))
    })
}

/// Whether a folder of this name says nothing of a game: many things are called so.
fn says_nothing(name: &str) -> bool {
    let name = name.to_lowercase();
    // (`X4` is two words here.)
    let is_a_letter = |w: &str| w.len() == 1 && w.starts_with(char::is_alphabetic);
    let is = |n: &str| [PARTS, COMMON, FOR_MANY, BIN_DIRS, MORE_BIN_DIRS].iter().any(|l| l.contains(&n));
    is(&name)
        || is_generic(&name)
        || is_a_build(&name)
        || words(&name).iter().all(|w| is(w) || (is_generic(w) && !is_a_letter(w)))
}

/// Whether a folder of the name `dir` is called like the game `game`, which a program called `program` starts: the same,
/// with something added (`Quest v1.2`), shortened (`The Witcher 3`, `KCD2`), but never by a part of a word. One word of
/// several is only enough when the program is called so too: `Code` is no name for Code Vein.
fn called_like(dir: &str, game: &str, program: &str) -> bool {
    let (mut d, g) = (said(dir), said(game));
    let whole = g.concat();
    // (What shops and packers put behind a name, but for a game that is called so.)
    while d.len() > 1 && d.concat() != whole && d.last().is_some_and(|w| ADDED.contains(&w.as_str())) {
        d.pop();
    }
    let its = d.concat();
    if its.is_empty() || whole.is_empty() {
        return false;
    }
    if its == whole {
        return true;
    }
    if says_nothing(dir) || says_nothing(&its) {
        return false;
    }
    let first = usize::from(g.len() > 1 && ["the", "a", "an"].contains(&g[0].as_str()));
    let size = |s: &str| s.chars().count();
    let program = said(program).concat();
    // (Not three letters somewhere in the name of something else, nor `Home Videos` for a game called Home.)
    let holds = |g: &[String]| {
        let whole = g.concat();
        let (from, n) = match run(&d, &whole) {
            Some((0, n)) if size(&whole) >= 3 => (0, n),
            Some((from, n)) if size(&whole) >= 6 => (from, n),
            None if size(&whole) >= 6 && its.starts_with(&whole) => return true,
            _ => return false,
        };
        let more = d[..from].iter().chain(&d[from + n..]);
        let is_more = |w: &String| w.len() == 1 || w.starts_with(char::is_numeric) || ADDED.contains(&w.as_str());
        g.len() > 1 || more.into_iter().all(is_more) || program.starts_with(&whole)
    };
    if holds(&g) || holds(&g[first..]) {
        return true;
    }
    let short = match run(&g, &its) {
        Some((_, 1)) => {
            let long = size(&its) >= 4 || (size(&its) >= 2 && its.ends_with(|c: char| c.is_ascii_digit()));
            long && program.starts_with(&its)
        }
        Some(_) => true,
        None => false,
    };
    // (Its first letters: a number stays one.)
    let letter = |w: &String| match w.starts_with(char::is_numeric) {
        true => w.clone(),
        false => w.chars().take(1).collect(),
    };
    short || (size(&its) >= 3 && g.len() >= 3 && its == g.iter().map(letter).collect::<String>())
}

/// `p` as it is on most systems: where the system itself is read-only, `/home` and others lead into `/var`.
fn as_usual(p: &Path) -> PathBuf {
    let Ok(way) = p.strip_prefix("/var") else { return p.to_path_buf() };
    let there = ["home", "mnt", "opt", "srv", "media"].iter().any(|d| way.starts_with(d));
    if there { Path::new("/").join(way) } else { p.to_path_buf() }
}

/// Whether `d` can be one game's by its name and place, whatever is in it: `/opt/Quest`, but no folder of a person or
/// a drive.
fn may_be_one(d: &Path) -> bool {
    let above = d.parent().unwrap_or(d);
    d.components().count() >= 3
        && !["/home", "/media", "/run/media"].iter().any(|p| above == Path::new(p))
        && !is_for_many(d)
        && !FOR_MANY.contains(&name_of(d).as_str())
}

/// Both as it is written and where it leads.
fn ways(p: &Path) -> Vec<PathBuf> {
    let written: PathBuf = p.components().collect();
    let real = written.canonicalize().ok().filter(|r| *r != written);
    std::iter::once(written).chain(real).collect()
}

/// Whether another drive begins at `p`, or whether that can't be told.
pub fn is_a_drive(p: &Path) -> bool {
    let Ok(path) = CString::new(p.as_os_str().as_bytes()) else { return true };
    // SAFETY: all zero is a valid `statx`.
    let mut s: libc::statx = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string, only read, and a struct to be filled.
    let r = unsafe {
        libc::statx(libc::AT_FDCWD, path.as_ptr(), libc::AT_SYMLINK_NOFOLLOW, libc::STATX_BASIC_STATS, &raw mut s)
    };
    if r != 0 {
        return true;
    }
    let told = libc::STATX_ATTR_MOUNT_ROOT as u64;
    if s.stx_attributes_mask & told != 0 {
        // (A Btrfs subvolume has a number of its own, but is no other drive.)
        return s.stx_attributes & told != 0;
    }
    let of = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
    p.parent().is_none_or(|above| of(above) != of(p))
}

/// Whether `dir` is a Windows folder of Wine or Proton.
pub fn is_a_prefix(dir: &Path) -> bool {
    // (A folder that is only called `pfx` may hold a game's effects.)
    ["drive_c", "dosdevices", "pfx/drive_c", "pfx/dosdevices"].iter().any(|d| dir.join(d).is_dir())
}

/// Whether `p` is in one.
fn in_a_prefix(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("drive_c")) || p.ancestors().any(is_a_prefix)
}

/// The Windows drive of the prefix that `p` is in, and the way from there.
fn on_the_drive(p: &Path) -> Option<(PathBuf, Vec<String>)> {
    let parts: Vec<_> = p.iter().collect();
    let at = parts.iter().rposition(|n| n.eq_ignore_ascii_case("drive_c"))?;
    Some((parts[..=at].iter().collect(), parts[at + 1..].iter().map(|n| n.to_string_lossy().to_lowercase()).collect()))
}

/// The Windows drive that `p` is on, by its name alone.
fn drive_as_written(p: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = p.iter().collect();
    let by_letter = parts.windows(2).rposition(|n| n[0] == "dosdevices" && n[1].eq_ignore_ascii_case("c:"));
    let by_letter = by_letter.map(|at| parts[..at + 2].iter().collect());
    on_the_drive(p).map(|(drive, _)| drive).or(by_letter)
}

/// `way` in `dir`, whatever its capitals are there.
fn there(dir: &Path, way: &str) -> Option<PathBuf> {
    way.split('/').try_fold(dir.to_path_buf(), |at, name| {
        let exact = at.join(name);
        if exact.symlink_metadata().is_ok() {
            return Some(exact);
        }
        let mut all = std::fs::read_dir(&at).ok()?.flatten();
        all.find(|e| e.file_name().eq_ignore_ascii_case(name)).map(|e| e.path())
    })
}

/// Whether a store's launcher is on this Windows drive.
fn has_a_launcher(drive: &Path) -> bool {
    let places = ["Program Files", "Program Files (x86)", "Games"].iter().filter_map(|d| there(drive, d));
    let mut places = std::iter::once(drive.to_path_buf()).chain(places);
    // (Amazon's is in a person's folders.)
    let users = there(drive, "users").and_then(|u| std::fs::read_dir(u).ok()).into_iter().flatten().flatten();
    places.any(|d| LAUNCHERS.iter().any(|l| there(&d, l).is_some()))
        || THEIR_FILES.iter().any(|f| there(drive, f).is_some())
        || users.into_iter().any(|u| there(&u.path(), "AppData/Local/Amazon Games").is_some())
}

/// Whether the prefix `p` is itself on the Windows drive of another.
fn in_a_prefix_above(p: &Path) -> bool {
    p.iter().any(|n| n.eq_ignore_ascii_case("drive_c"))
}

/// Why `dir` (links followed), which is in a prefix, can't be one game's by its place there.
fn no_place_for_one(dir: &Path) -> Option<Unfit> {
    let Some((drive, way)) = on_the_drive(dir) else { return Some(Unfit::Prefix) };
    let way: Vec<&str> = way.iter().map(String::as_str).collect();
    let own = match way[..] {
        [] => return Some(Unfit::Prefix),
        [top, ..] if OF_WINDOWS.contains(&top) => return Some(Unfit::Prefix),
        [top, ref own @ ..] if PROGRAMS.contains(&top) => own,
        ref own => own,
    };
    let of_windows = match own {
        [] => true,
        ["microsoft games", more @ ..] => more.is_empty(),
        [first, ..] => ITS_PROGRAMS.iter().any(|w| first.starts_with(w)),
    };
    // (A prefix in a prefix.)
    let mut up_to_the_drive = dir.ancestors().take_while(|d| *d != drive);
    let in_another = drive.parent().is_some_and(in_a_prefix_above);
    if of_windows || in_another || up_to_the_drive.clone().any(is_a_prefix) {
        return Some(Unfit::Prefix);
    }
    let marked = |d: &Path| BY_A_STORE.iter().any(|n| d.join(n).symlink_metadata().is_ok());
    if own.iter().any(|n| OF_STORES.contains(n)) || up_to_the_drive.any(marked) {
        return Some(Unfit::Store);
    }
    if has_a_launcher(&drive) {
        return Some(Unfit::BesideStore);
    }
    (!may_be_one(dir)).then_some(Unfit::Prefix)
}

/// Whether an installer made `dir` for the program that is right in it: a folder where those go, and none with other
/// programs in folders of their own, as a maker of several has. (What comes with many games is none.)
fn by_an_installer(dir: &Path, program: &Path) -> bool {
    let Some((_, way)) = on_the_drive(dir) else { return false };
    let way: Vec<&str> = way.iter().map(String::as_str).collect();
    let its_place = match way[..] {
        [top, _] => PROGRAMS.contains(&top) || ["games", "gog games"].contains(&top),
        _ => false,
    };
    // (Not all of it: the game's folder may have thousands.)
    fn has_one(d: &Path, deep: usize) -> bool {
        let is_a_program =
            |p: &Path| is_windows_name(p) && !is_excluded_program(&p.file_stem().unwrap_or_default().to_string_lossy());
        std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| match e.file_type() {
            Ok(t) if t.is_dir() => deep > 0 && has_one(&e.path(), deep - 1),
            _ => is_a_program(&e.path()),
        })
    }
    let mut below = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    its_place && program.parent() == Some(dir) && !below.any(|d| !is_bin(&d) && has_one(&d, 2))
}

/// Whether `p` is in a prefix that Steam keeps: those are beside its games.
fn in_steams_prefix(p: &Path) -> bool {
    p.iter().any(|n| n.eq_ignore_ascii_case("compatdata"))
}

/// Whether an entry called `other` is for a tool of the game `name`: `Quest Settings`.
fn is_its_tool(other: &str, name: &str) -> bool {
    let (other, name) = (said(other), said(name));
    let more = other.strip_prefix(&name[..]).filter(|_| !name.is_empty());
    more.is_some_and(|more| !more.is_empty() && more.iter().all(|w| ITS_TOOLS.contains(&w.as_str())))
}

impl Around {
    /// The home folder, as it is written and where it leads.
    fn homes(&self) -> Vec<PathBuf> {
        ways(&self.home).iter().map(|h| as_usual(h)).collect()
    }

    /// Whether the folder `d` (links followed) can't be the game `name`, by its place.
    fn wide(&self, d: &Path, name: &str) -> bool {
        // (The names are the desktop's language's.)
        let users = USERS.iter().filter_map(|n| xdg_user_dir(&self.home, n));
        if users.flat_map(|u| ways(&u)).any(|u| u.starts_with(d)) || is_a_drive(d) {
            return true;
        }
        if OF_A_PERSON.iter().any(|n| d.join(n).symlink_metadata().is_ok())
            || (d.join(".config").is_dir() && [".cache", ".local"].iter().any(|n| d.join(n).is_dir()))
            || d.parent().is_some_and(|above| name_of(above) == "users")
        {
            return true;
        }
        // (A game may be called `Home`, but not where a drive or a person has a folder of that name.)
        let its_name = norm_name(&name_of(d)) == norm_name(name)
            && d.components().count() >= 4
            && d.parent().is_some_and(|above| !is_a_drive(above) && !self.homes().contains(&as_usual(above)));
        let d = &*as_usual(d);
        let homes = self.homes();
        // (Another person's, or a drive's trash.)
        let elsewhere = !homes.iter().any(|h| d.starts_with(h));
        if elsewhere && !homes.iter().any(|h| h.starts_with(d)) && !d.iter().all(shows) {
            return true;
        }
        // (Behind a link the home folder is another one.)
        homes.iter().any(|home| {
            too_broad(d, home)
                // What doesn't show there is settings and programs' data, but for one folder that is for games.
                || d.strip_prefix(home).is_ok_and(|way| {
                    let hidden = way.iter().any(|n| n.as_encoded_bytes().starts_with(b"."));
                    hidden && !way.strip_prefix(".local/share/games").is_ok_and(|w| w.iter().next().is_some_and(shows))
                })
        }) || !(may_be_one(d) || its_name)
            || !d.file_name().is_some_and(shows)
    }

    /// Whether `d` is in a hidden folder of another person. (On a drive the player may well have such a folder.)
    fn hidden_at_anothers(&self, d: &Path) -> bool {
        let usual = as_usual(d);
        let at_home = self.homes().iter().any(|h| usual.starts_with(h));
        !at_home && ["/home", "/root"].iter().any(|h| usual.starts_with(h)) && !d.iter().all(shows)
    }

    /// The same for one in a prefix, wherever that is: launchers keep them in folders that don't show.
    fn wide_inside(&self, d: &Path) -> bool {
        self.hidden_at_anothers(d)
            || is_a_drive(d)
            || OF_A_PERSON.iter().any(|n| d.join(n).symlink_metadata().is_ok())
            || !d.file_name().is_some_and(shows)
    }

    /// The folder of the game `name`, by what the folders `program` is in are called. None: only the player can say.
    fn by_name(&self, name: &str, program: &Path) -> Option<PathBuf> {
        let stem = program.file_stem().unwrap_or_default().to_string_lossy();
        let named = |d: &Path| d.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // (Not the prefix, which launchers call like the game.)
        let drive = on_the_drive(program).map(|(drive, _)| drive);
        let within = |d: &Path| drive.as_ref().is_none_or(|drive| d != drive && d.starts_with(drive));
        let its = |d: &&Path| within(d) && called_like(&named(d), name, &stem);
        let base = above_programs(program);
        // (`Linux Tycoon`, whose name is a program folder's. Not beside an Unreal game's `Engine`: it needs that.)
        let below = || program.ancestors().skip(1).take_while(|d| *d != base).filter(|_| !base.join("Engine").is_dir());
        // (`BioShock 2/SP/Builds/Binaries`.)
        let above = || base.ancestors().skip(1).take(HIGHEST);
        let by_the_game = Some(&*base).filter(its).or_else(|| below().find(its)).or_else(|| above().find(its));
        // (The library may have another name for it than its maker.)
        let by_its_program = |d: &&Path| {
            let dir = named(d);
            // (`Robin/robin.sh` is the player's own.)
            let is_me = self.home.file_name().is_some_and(|me| norm_name(&me.to_string_lossy()) == norm_name(&dir));
            dir.chars().count() >= 5 && !is_me && !says_nothing(&dir) && norm_name(&dir) == norm_name(&stem)
        };
        let by_its_place = |d: &&Path| !says_nothing(&named(d)) && by_an_installer(d, program);
        let by_base = || Some(&*base).filter(|d| by_its_program(d) || by_its_place(d));
        by_the_game.or_else(by_base).map(Path::to_path_buf)
    }

    /// Why `dir` (links followed) isn't to be copied for the game `name` with this `program`.
    fn refuses(&self, dir: &Path, program: &Path, name: &str) -> Option<Unfit> {
        if dir.iter().any(|n| n.eq_ignore_ascii_case("steamapps")) {
            // (What the player installed with a program they added to Steam isn't Steam's.)
            return Some(if in_steams_prefix(dir) { Unfit::Prefix } else { Unfit::Store });
        }
        let inside = in_a_prefix(dir);
        if inside && let Some(no) = no_place_for_one(dir) {
            return Some(no);
        }
        // (Said first: a folder further in, like `bin`, may be too wide a name besides.)
        let homes = self.homes();
        let one = |p: &Path| may_be_one(&as_usual(p)) && !homes.iter().any(|h| h.starts_with(as_usual(p)));
        let in_a_stores = |o: &Other| o.at.iter().flat_map(|p| ways(p)).any(|p| dir.starts_with(&p) && one(&p));
        if self.others.iter().any(|o| o.store && in_a_stores(o)) {
            return Some(Unfit::Store);
        }
        let wide = if inside { self.wide_inside(dir) } else { self.wide(dir, name) };
        if wide {
            return Some(Unfit::Wide);
        }
        let never = self.never.iter().flat_map(|n| ways(n));
        if never.into_iter().any(|n| dir.starts_with(&n) || n.starts_with(dir)) {
            return Some(Unfit::Wide);
        }
        let mut found = None;
        for o in &self.others {
            let at: HashSet<PathBuf> = o.at.iter().flat_map(|p| ways(p)).collect();
            // (A game of a store may be in the library a second time, added by hand.)
            if o.store && at.iter().any(|p| p.starts_with(dir)) {
                return Some(Unfit::Store);
            }
            let same = norm_name(&o.name) == norm_name(name) || at.contains(program) || is_its_tool(&o.name, name);
            if !same && at.iter().any(|p| p.starts_with(dir)) {
                found = Some(Unfit::Shared);
            }
        }
        found
    }

    /// The folder of the game `name`, which `program` starts.
    pub fn folder_of(&self, name: &str, program: &Path, known: &Known) -> Result<Its, Unfit> {
        if !program.is_absolute() {
            return Err(Unfit::Unclear);
        }
        let written = drive_as_written(program);
        let program = program.canonicalize().map_err(|_| Unfit::Gone)?;
        if !program.is_file() {
            return Err(Unfit::Gone);
        }
        let inside = in_a_prefix(&program);
        // (Behind a link nothing says any more where on that Windows drive it is.)
        let real_drive = on_the_drive(&program).map(|(drive, _)| drive);
        let led_away = written.is_some_and(|w| w.canonicalize().ok() != real_drive);
        if led_away || inside && !is_windows_name(&program) {
            return Err(Unfit::Prefix);
        }
        let holds = |d: &PathBuf| program.starts_with(d) && program != **d;
        let real = |d: &Path| d.canonicalize().ok().filter(|d| holds(d));
        // (Why it can't be copied says more than that nobody knows.)
        let unclear = || {
            let why = |d: &Path| self.refuses(d, &program, name);
            match why(&above_programs(&program)) {
                // (Only the one above is: the folder it is in can still be set.)
                Some(Unfit::Wide) if program.parent().and_then(why) != Some(Unfit::Wide) => Unfit::Unclear,
                no => no.unwrap_or(Unfit::Unclear),
            }
        };
        let dir = match known {
            Known::Set(dir) => real(dir).ok_or(Unfit::Unclear)?,
            // (The outermost it has that is called like the game: a launcher may only know the folder the program is in,
            // or one that holds more.)
            Known::Launcher(dirs) => {
                let mut dirs: Vec<PathBuf> = dirs.iter().filter_map(|d| real(d)).collect();
                dirs.sort_by_key(|d| d.components().count());
                let its = |d: &PathBuf| {
                    let stem = program.file_stem().unwrap_or_default().to_string_lossy();
                    called_like(&d.file_name().unwrap_or_default().to_string_lossy(), name, &stem)
                        && self.refuses(d, &program, name).is_none()
                };
                dirs.into_iter().find(its).or_else(|| self.by_name(name, &program)).ok_or_else(unclear)?
            }
            Known::Nothing => self.by_name(name, &program).ok_or_else(unclear)?,
        };
        match self.refuses(&dir, &program, name) {
            Some(no) => Err(no),
            None => Ok(Its { dir, program }),
        }
    }

    /// The one file a game is: an AppImage, which usually lies among others.
    pub fn file_of(&self, program: &Path) -> Result<PathBuf, Unfit> {
        let program = program.canonicalize().map_err(|_| Unfit::Gone)?;
        // (Whoever put it into a prefix or a launcher's folder, that is no place for one.)
        match program.parent() {
            _ if !program.is_file() => Err(Unfit::Gone),
            Some(d) if d.iter().any(|n| n.eq_ignore_ascii_case("steamapps")) => Err(Unfit::Store),
            Some(d) if in_a_prefix(d) => Err(Unfit::Prefix),
            _ => Ok(program),
        }
    }
}

fn shows(name: &std::ffi::OsStr) -> bool {
    !name.as_encoded_bytes().starts_with(b".")
}

/// The folder `program` is in, or the one above when that is only for programs: `Game/bin/x64/game`.
fn above_programs(program: &Path) -> PathBuf {
    let mut dir = program.parent().unwrap_or(program);
    let mut last = PathBuf::new();
    while is_bin(dir)
        && let Some(above) = dir.parent()
    {
        last = dir.to_path_buf();
        dir = above;
    }
    // An Unreal game: `Quest/Quest/Binaries/Linux/Quest`, with `Quest/Engine` beside it.
    match dir.parent() {
        Some(above) if name_of(&last) == "binaries" && above.join("Engine").is_dir() => above.to_path_buf(),
        _ => dir.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Pc {
        t: tempfile::TempDir,
        around: Around,
    }

    impl Pc {
        fn new(files: &[&str]) -> Pc {
            let t = tempfile::Builder::new().prefix("pc").tempdir().unwrap();
            let home = t.path().canonicalize().unwrap().join("home/me");
            std::fs::create_dir_all(&home).unwrap();
            let pc = Pc { t, around: Around { home, ..Default::default() } };
            files.iter().for_each(|f| pc.file(f));
            pc
        }

        fn at(&self, p: &str) -> PathBuf {
            self.around.home.join(p)
        }

        fn file(&self, p: &str) {
            std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
            std::fs::write(self.at(p), p).unwrap();
        }

        fn of(&self, program: &str, known: &Known) -> Result<String, Unfit> {
            let its = self.around.folder_of("Quest", &self.at(program), known)?;
            assert!(its.program.starts_with(&its.dir) && its.program.is_file());
            Ok(its.dir.strip_prefix(&self.around.home).unwrap_or(&its.dir).to_string_lossy().into_owned())
        }

        fn other(&mut self, name: &str, at: &str, store: bool) {
            self.around.others.push(Other { name: name.into(), at: vec![self.at(at)], store });
        }
    }

    const NOTHING: &Known = &Known::Nothing;

    #[test]
    fn a_program_folder_isnt_the_game() {
        let programs = [
            ("Games/Quest/quest", "Games/Quest"),
            ("Games/Quest/bin/x64/quest.exe", "Games/Quest"),
            ("Games/Quest/Binaries/Win64/quest.exe", "Games/Quest"),
            ("Games/Quest/Binaries/WinGDK/quest.exe", "Games/Quest"),
            ("Games/QuestGame/Quest/Binaries/Linux/Quest", "Games/QuestGame"),
            (".local/share/games/Quest/quest", ".local/share/games/Quest"),
        ];
        let pc = Pc::new(&programs.map(|p| p.0));
        pc.file("Games/QuestGame/Engine/x");
        for (program, dir) in programs {
            assert_eq!(pc.of(program, NOTHING).as_deref(), Ok(dir), "{program}");
        }
    }

    #[test]
    fn folders_for_many_things_are_refused() {
        let wide = [
            "quest",
            "Games/quest",
            "Games/bin/quest",
            "Downloads/quest",
            "bin/quest",
            "Desktop/quest.exe",
            ".local/share/games/quest",
            ".local/share/quest/quest",
            ".ssh/x/quest",
            ".config/app/quest/quest",
            "Games/.hidden/quest",
            "Pictures/quest",
            "Dropbox/quest",
            "disk/Spiele/quest",
        ];
        let pc = Pc::new(&wide);
        for program in wide {
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
            // … also when the player or a launcher says so.
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert_eq!(pc.of(program, &Known::Set(dir.clone())), Err(Unfit::Wide), "{program}");
            assert_eq!(pc.of(program, &Known::Launcher(vec![dir])), Err(Unfit::Wide), "{program}");
        }
        for above in ["", "..", "../.."] {
            assert_eq!(pc.of("Games/quest", &Known::Set(pc.at(above))), Err(Unfit::Wide), "{above}");
        }
        let sh = Path::new("/bin/sh");
        assert_eq!(pc.around.folder_of("Quest", sh, NOTHING), Err(Unfit::Wide));
        assert_eq!(pc.around.folder_of("Quest", sh, &Known::Set("/".into())), Err(Unfit::Wide));
        assert!(is_a_drive(Path::new("/proc")) && !is_a_drive(&pc.around.home));
    }

    /// They are called otherwise in other languages, and the desktop says how.
    #[test]
    fn the_users_folders_are_known_in_every_language() {
        let pc =
            Pc::new(&["Téléchargements/quest", "disk/Bilder/quest", "Quest/quest", "Zeug/quest", "Zeug/Quest/quest"]);
        pc.file(".config/user-dirs.dirs");
        let says = "XDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\nXDG_PICTURES_DIR=\"$HOME/disk/Bilder\"\n";
        std::fs::write(pc.at(".config/user-dirs.dirs"), says).unwrap();
        for program in ["Téléchargements/quest", "disk/Bilder/quest"] {
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
            assert_eq!(pc.of(program, &Known::Set(dir)), Err(Unfit::Wide), "{program}");
        }
        // Any other right in the home folder is the game's when it is called like it, or the player says so.
        assert_eq!(pc.of("Quest/quest", NOTHING).as_deref(), Ok("Quest"));
        assert_eq!(pc.of("Zeug/quest", NOTHING), Err(Unfit::Unclear));
        assert_eq!(pc.of("Zeug/quest", &Known::Launcher(vec![pc.at("Zeug")])), Err(Unfit::Unclear));
        assert_eq!(pc.of("Zeug/quest", &Known::Set(pc.at("Zeug"))).as_deref(), Ok("Zeug"));
        assert_eq!(pc.of("Zeug/Quest/quest", NOTHING).as_deref(), Ok("Zeug/Quest"));
    }

    #[test]
    fn a_part_of_a_game_isnt_taken_for_all_of_it() {
        let pc = Pc::new(&["Games/Q/Client/quest.exe", "Games/Q/release/quest", "Games/Game/quest"]);
        for program in ["Games/Q/Client/quest.exe", "Games/Q/release/quest", "Games/Game/quest"] {
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Unclear), "{program}");
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert!(pc.of(program, &Known::Set(dir)).is_ok(), "{program}");
        }
        let its = pc.around.folder_of("Game", &pc.at("Games/Game/quest"), NOTHING);
        assert_eq!(its.map(|i| i.dir), Ok(pc.at("Games/Game")), "called like it");
    }

    /// Where the system is read-only, `/home` leads to `/var/home`: nothing below `/var` is a game's otherwise.
    #[test]
    fn a_home_folder_elsewhere_changes_nothing() {
        assert_eq!(as_usual(Path::new("/var/home/me/Games/Quest")), Path::new("/home/me/Games/Quest"));
        assert_eq!(as_usual(Path::new("/var/lib/x")), Path::new("/var/lib/x"));
        assert_eq!(as_usual(Path::new("/var/homes/x")), Path::new("/var/homes/x"));
        let around = |home: &str| Around { home: home.into(), ..Default::default() };
        for home in ["/home/me", "/var/home/me"] {
            // (Folders that aren't there count as drives, so only the parts of it are asked.)
            assert_eq!(around(home).homes()[0], Path::new("/home/me"));
        }
        for one in ["/opt/Quest", "/games/Quest", "/mnt/Quest", "/home/me/x/Quest"] {
            assert!(may_be_one(Path::new(one)), "{one}");
        }
        for many in ["/opt", "/home/you", "/media/me", "/run/media/me", "/mnt/games", "/mnt/x/Spiele", "/"] {
            assert!(!may_be_one(Path::new(many)), "{many}");
        }
        // The home folder is a link itself.
        let mut pc = Pc::new(&["Games/Quest/quest", "Downloads/quest"]);
        let link = pc.t.path().canonicalize().unwrap().join("home/link");
        symlink(&pc.around.home, &link).unwrap();
        let real = std::mem::replace(&mut pc.around.home, link);
        let its = |p: &str| pc.around.folder_of("Quest", &pc.at(p), NOTHING).map(|i| i.dir);
        assert_eq!(its("Games/Quest/quest"), Ok(real.join("Games/Quest")));
        assert_eq!(its("Downloads/quest"), Err(Unfit::Wide));
    }

    /// Bottles only knows the program's own folder, and so may Lutris.
    #[test]
    fn a_launchers_folder_may_be_the_programs() {
        let pc = Pc::new(&[
            "Games/Quest/bin/x64/quest.exe",
            "Games/QuestGame/Quest/Binaries/Win64/quest.exe",
            "Games/QuestGame/Engine/x",
        ]);
        for (program, dir) in [
            ("Games/Quest/bin/x64/quest.exe", "Games/Quest"),
            ("Games/QuestGame/Quest/Binaries/Win64/quest.exe", "Games/QuestGame"),
        ] {
            let its = pc.at(program).parent().unwrap().to_path_buf();
            let two = vec![its.clone(), its.parent().unwrap().to_path_buf()];
            for known in [Known::Launcher(vec![]), Known::Launcher(vec![its]), Known::Launcher(two)] {
                assert_eq!(pc.of(program, &known).as_deref(), Ok(dir));
            }
        }
    }

    /// A folder with a harmless name that leads to one of those.
    #[test]
    fn a_link_doesnt_make_a_folder_fit() {
        let mut pc = Pc::new(&["quest", "Downloads/quest", "Games/Two/quest", "Games/Two/other", ".mozilla/x/quest"]);
        pc.file("wine/drive_c/users/me/Quest/quest.exe");
        pc.file("lib/steamapps/common/Quest/quest");
        pc.other("Other", "Games/Two/other", false);
        for (to, link, no) in [
            ("", "Games/A", Unfit::Wide),
            ("Downloads", "Games/B", Unfit::Wide),
            (".mozilla/x", "Games/C", Unfit::Wide),
            ("Games/Two", "Games/D", Unfit::Shared),
            ("wine/drive_c/users/me/Quest", "Games/E", Unfit::Prefix),
            ("lib/steamapps/common/Quest", "Games/F", Unfit::Store),
        ] {
            symlink(pc.at(to), pc.at(link)).unwrap();
            let exe = if pc.at(link).join("quest").exists() { "quest" } else { "quest.exe" };
            let program = format!("{link}/{exe}");
            for known in [Known::Nothing, Known::Set(pc.at(link)), Known::Launcher(vec![pc.at(link)])] {
                assert_eq!(pc.of(&program, &known), Err(no), "{link}");
            }
        }
        // The program itself is one: its folder is where it leads.
        symlink(pc.at("Downloads/quest"), pc.at("Games/Two/start")).unwrap();
        assert_eq!(pc.of("Games/Two/start", NOTHING), Err(Unfit::Wide));
        assert_eq!(pc.of("Games/Two/start", &Known::Set(pc.at("Games/Two"))), Err(Unfit::Unclear));
    }

    #[test]
    fn a_folder_with_another_game_in_it_is_refused() {
        let mut pc = Pc::new(&["Games/Quest/quest", "Games/Quest/more/other", "Games/All/Quest/quest", "Games/All/o"]);
        assert_eq!(pc.of("Games/Quest/quest", NOTHING).as_deref(), Ok("Games/Quest"));
        pc.other("Other", "Games/Quest/more", false);
        assert_eq!(pc.of("Games/Quest/quest", NOTHING), Err(Unfit::Shared));
        // The game itself, a second time; and one in a folder above.
        pc.around.others.clear();
        pc.other("Quest", "Games/Quest", false);
        pc.other("By another name", "Games/Quest/quest", false);
        pc.other("All", "Games/All", false);
        assert_eq!(pc.of("Games/Quest/quest", NOTHING).as_deref(), Ok("Games/Quest"));
        assert_eq!(pc.of("Games/All/Quest/quest", NOTHING).as_deref(), Ok("Games/All/Quest"));
    }

    #[test]
    fn a_stores_game_added_by_hand_is_refused() {
        let mut pc = Pc::new(&["Games/Quest/bin/quest", "Games/Quest 2/r"]);
        pc.other("Quest", "Games/Quest", true);
        assert_eq!(pc.of("Games/Quest/bin/quest", NOTHING), Err(Unfit::Store));
        assert_eq!(pc.of("Games/Quest/bin/quest", &Known::Set(pc.at("Games/Quest/bin"))), Err(Unfit::Store));
        // (A store's game without a real folder says nothing of the others.)
        pc.other("Odd", "Games", true);
        assert_eq!(pc.of("Games/Quest 2/r", NOTHING).as_deref(), Ok("Games/Quest 2"));
    }

    /// A game that an installer put into a prefix: its own folder, wherever the prefix is.
    #[test]
    fn a_games_own_folder_in_a_prefix_is_found() {
        for prefix in ["Faugus/quest", ".wine", ".local/share/bottles/bottles/Quest", "P/pfx"] {
            for (program, dir) in [
                ("Program Files (x86)/Quest v1.2/bin/x64/start.exe", "Program Files (x86)/Quest v1.2"),
                ("Program Files/Maker/Quest/quest.exe", "Program Files/Maker/Quest"),
                ("GOG Games/Quest/quest.exe", "GOG Games/Quest"),
                ("Quest/quest.exe", "Quest"),
                ("Program Files (x86)/Microsoft Games/Quest/quest.exe", "Program Files (x86)/Microsoft Games/Quest"),
                // (By its place: an installer's folder with the program right in it.)
                ("Program Files/Red Lantern/rl.exe", "Program Files/Red Lantern"),
            ] {
                let pc = Pc::new(&[&format!("{prefix}/drive_c/{program}"), &format!("{prefix}/user.reg")]);
                pc.file(&format!("{prefix}/drive_c/users/me/AppData/x"));
                // (All of that is Proton's.)
                for its in ["steamclient.dll", "steam.exe", "config/x", "steamapps/libraryfolders.vdf"] {
                    pc.file(&format!("{prefix}/drive_c/Program Files (x86)/Steam/{its}"));
                }
                pc.file(&format!("{prefix}/drive_c/ProgramData/EA Desktop/x"));
                let dir = format!("{prefix}/drive_c/{dir}");
                let program = format!("{prefix}/drive_c/{program}");
                assert_eq!(pc.of(&program, NOTHING).as_deref(), Ok(&*dir), "{program}");
                for known in [Known::Set(pc.at(&dir)), Known::Launcher(vec![pc.at(prefix), pc.at(&dir)])] {
                    assert_eq!(pc.of(&program, &known).as_deref(), Ok(&*dir), "{program}");
                }
            }
        }
    }

    #[test]
    fn nothing_else_of_a_prefix_is_ever_a_game() {
        let not = [
            ("quest.exe", Unfit::Prefix),
            ("Program Files/quest.exe", Unfit::Prefix),
            ("windows/system32/quest.exe", Unfit::Prefix),
            ("Windows/Quest/quest.exe", Unfit::Prefix),
            ("ProgramData/Quest/quest.exe", Unfit::Prefix),
            ("users/me/Quest/quest.exe", Unfit::Prefix),
            ("users/me/AppData/Local/Programs/Quest/quest.exe", Unfit::Prefix),
            ("Program Files/Common Files/Quest/quest.exe", Unfit::Prefix),
            ("Program Files/Microsoft Quest/quest.exe", Unfit::Prefix),
            ("Program Files/Microsoft Games/quest.exe", Unfit::Prefix),
            ("Quest/pfx/drive_c/users/me/Quest/quest.exe", Unfit::Prefix),
            ("users/me/x/drive_c/Quest/quest.exe", Unfit::Prefix),
            ("Games/quest.exe", Unfit::Prefix),
            ("Program Files/Epic Games/Quest/quest.exe", Unfit::Store),
            ("Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Quest/quest.exe", Unfit::Store),
            ("Program Files/Tools/x.exe", Unfit::Unclear),
            ("Program Files/Maker/Lantern/x.exe", Unfit::Unclear),
            ("Program Files/Maker/bin/x.exe", Unfit::Unclear),
            // (Right on the drive the player makes folders too, and other languages have other names for Windows'.)
            ("Abandonware/x.exe", Unfit::Unclear),
            ("Games/Emulators/x.exe", Unfit::Prefix),
            ("Dokumente/x.exe", Unfit::Unclear),
            ("Programme/x.exe", Unfit::Unclear),
            ("Program Files/Maker/Games/Poker/x.exe", Unfit::Unclear),
        ];
        for (program, no) in not {
            let pc = Pc::new(&[&format!("quest/drive_c/{program}")]);
            assert_eq!(pc.of(&format!("quest/drive_c/{program}"), NOTHING), Err(no), "{program}");
        }
        // Whatever the player or a launcher says.
        let pc = Pc::new(&["quest/drive_c/users/me/Quest/quest.exe", "quest/user.reg"]);
        for dir in ["quest", "quest/drive_c", "quest/drive_c/users", "quest/drive_c/users/me/Quest"] {
            for known in [Known::Set(pc.at(dir)), Known::Launcher(vec![pc.at(dir)])] {
                assert_eq!(pc.of("quest/drive_c/users/me/Quest/quest.exe", &known), Err(Unfit::Prefix), "{dir}");
            }
        }
        // A maker's folder with another program in it. (What comes with many games is none.)
        let pc =
            Pc::new(&["p/drive_c/Program Files/Maker/x.exe", "p/drive_c/Program Files/Maker/redist/vcredist_x64.exe"]);
        assert_eq!(
            pc.of("p/drive_c/Program Files/Maker/x.exe", NOTHING).as_deref(),
            Ok("p/drive_c/Program Files/Maker")
        );
        pc.file("p/drive_c/Program Files/Maker/Other/bin/x64/other.exe");
        assert_eq!(pc.of("p/drive_c/Program Files/Maker/x.exe", NOTHING), Err(Unfit::Unclear));
        // A prefix in the game's folder, with the game in no prefix of its own.
        let pc = Pc::new(&["p/drive_c/Quest/quest.exe", "p/drive_c/Quest/pfx/drive_c/x"]);
        assert_eq!(pc.of("p/drive_c/Quest/quest.exe", NOTHING), Err(Unfit::Prefix));
        // A person's folder, whatever it is called.
        let pc = Pc::new(&["p/drive_c/Quest/quest.exe", "p/drive_c/Quest/NTUSER.DAT"]);
        assert_eq!(pc.of("p/drive_c/Quest/quest.exe", NOTHING), Err(Unfit::Wide));
        // A Linux program has no business there.
        let pc = Pc::new(&["quest/drive_c/Quest/quest"]);
        assert_eq!(pc.of("quest/drive_c/Quest/quest", NOTHING), Err(Unfit::Prefix));
    }

    #[test]
    fn a_stores_game_in_a_prefix_is_refused() {
        let quest = "p/drive_c/Program Files/Quest/quest.exe";
        for (beside, no) in [
            ("p/drive_c/Program Files (x86)/Battle.net/x", Unfit::BesideStore),
            ("p/drive_c/Program Files/Electronic Arts/EA Desktop/x", Unfit::BesideStore),
            ("p/drive_c/Riot Games/x", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/Steam/steamapps/common/Y/y", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/Steam/package/x", Unfit::BesideStore),
            ("p/drive_c/program files (x86)/battle.net/x", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/x", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/Origin/x", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/Epic Games/Launcher/x", Unfit::BesideStore),
            ("p/drive_c/Program Files/Rockstar Games/Launcher/x", Unfit::BesideStore),
            ("p/drive_c/Program Files (x86)/GOG Galaxy/x", Unfit::BesideStore),
            ("p/drive_c/Program Files/HoYoPlay/x", Unfit::BesideStore),
            ("p/drive_c/Program Files/miHoYo Launcher/x", Unfit::BesideStore),
            ("p/drive_c/Games/Battle.net/x", Unfit::BesideStore),
            ("p/drive_c/ProgramData/Battle.net/Agent/product.db", Unfit::BesideStore),
            ("p/drive_c/users/me/AppData/Local/Amazon Games/x", Unfit::BesideStore),
            ("p/drive_c/Program Files/Quest/.build.info", Unfit::Store),
            ("p/drive_c/Program Files/Quest/uplay_install.manifest", Unfit::Store),
            ("p/drive_c/Program Files/Quest/.egstore/x", Unfit::Store),
            ("p/drive_c/Program Files/Quest/__Installer/x", Unfit::Store),
        ] {
            let mut pc = Pc::new(&[quest]);
            assert!(pc.of(quest, NOTHING).is_ok());
            pc.file(beside);
            assert_eq!(pc.of(quest, NOTHING), Err(no), "{beside}");
            pc = Pc::new(&[quest]);
            pc.other("Its shop's", "p/drive_c/Program Files/Quest", true);
            assert_eq!(pc.of(quest, NOTHING), Err(Unfit::Store));
        }
    }

    /// The marks of a store may be above the folder of the program.
    #[test]
    fn a_stores_mark_above_counts() {
        let pc = Pc::new(&["p/drive_c/Games/Three/Game/Quest/quest.exe", "p/drive_c/Games/Three/__Installer/x"]);
        assert_eq!(pc.of("p/drive_c/Games/Three/Game/Quest/quest.exe", NOTHING), Err(Unfit::Store));
        let pc = Pc::new(&["p/drive_c/Program Files/miHoYo Launcher/games/Quest/quest.exe"]);
        assert_eq!(pc.of("p/drive_c/Program Files/miHoYo Launcher/games/Quest/quest.exe", NOTHING), Err(Unfit::Store));
        // What a program the player added to Steam installed isn't Steam's, but isn't copied either.
        let pc = Pc::new(&["lib/steamapps/compatdata/7/pfx/drive_c/Quest/quest.exe"]);
        assert_eq!(pc.of("lib/steamapps/compatdata/7/pfx/drive_c/Quest/quest.exe", NOTHING), Err(Unfit::Prefix));
    }

    /// A Windows drive that is a link has another name where it leads, and a game may lead out of it.
    #[test]
    fn behind_a_link_the_rules_of_a_prefix_hold() {
        let pc = Pc::new(&[
            "big/wine/users/me/Desktop/Quest/quest.exe",
            "big/wine/ProgramData/Quest/quest.exe",
            "big/wine/Program Files/Quest/quest.exe",
            "ssd/Quest/quest.exe",
            "q/drive_c/Program Files (x86)/Battle.net/x",
            "real/drive_c/Quest/quest.exe",
        ]);
        std::fs::create_dir_all(pc.at("p")).unwrap();
        symlink(pc.at("big/wine"), pc.at("p/drive_c")).unwrap();
        symlink(pc.at("ssd/Quest"), pc.at("q/drive_c/Quest")).unwrap();
        for way in ["users/me/Desktop/Quest", "ProgramData/Quest", "Program Files/Quest"] {
            for known in [Known::Nothing, Known::Set(pc.at(&format!("p/drive_c/{way}")))] {
                assert_eq!(pc.of(&format!("p/drive_c/{way}/quest.exe"), &known), Err(Unfit::Prefix), "{way}");
            }
        }
        assert_eq!(pc.of("q/drive_c/Quest/quest.exe", NOTHING), Err(Unfit::Prefix));
        // By the drive's letter, and into another prefix.
        for p in ["p", "real"] {
            std::fs::create_dir_all(pc.at(p).join("dosdevices")).unwrap();
            symlink("../drive_c", pc.at(p).join("dosdevices/c:")).unwrap();
        }
        assert_eq!(pc.of("p/dosdevices/c:/users/me/Desktop/Quest/quest.exe", NOTHING), Err(Unfit::Prefix));
        assert_eq!(pc.of("real/dosdevices/c:/Quest/quest.exe", NOTHING).as_deref(), Ok("real/drive_c/Quest"));
        symlink(pc.at("real/drive_c/Quest"), pc.at("q/drive_c/Another")).unwrap();
        assert_eq!(pc.of("q/drive_c/Another/quest.exe", NOTHING), Err(Unfit::Prefix));
        // The prefix itself behind one is as any.
        symlink(pc.at("real"), pc.at("linked")).unwrap();
        assert_eq!(pc.of("linked/drive_c/Quest/quest.exe", NOTHING).as_deref(), Ok("real/drive_c/Quest"));
    }

    /// A prefix may be in a folder that doesn't show, on another drive too, but not in another person's.
    #[test]
    fn another_persons_hidden_folders_are_refused() {
        let pc = Pc::new(&[]);
        let hidden = |p: &str| pc.around.hidden_at_anothers(Path::new(p));
        assert!(hidden("/home/other-person/.wine/drive_c/Quest"));
        assert!(!hidden("/mnt/ssd/.prefixes/q/drive_c/Quest"));
        assert!(!pc.around.hidden_at_anothers(&pc.at(".wine/drive_c/Quest")));
        // (The test's folder is on no drive that begins there.)
        let there = Pc::new(&["../../ssd/.prefixes/q/drive_c/Quest/quest.exe"]);
        assert!(there.of("../../ssd/.prefixes/q/drive_c/Quest/quest.exe", NOTHING).is_ok());
    }

    /// `Quest` and `Quest Settings` are one game; `Quest` and `Quest 2` aren't.
    #[test]
    fn a_games_own_tool_is_no_other_game() {
        for (other, ok) in
            [("Quest Settings", true), ("Quest Config Tool", true), ("Quest 2", false), ("Settings", false)]
        {
            for quest in ["p/drive_c/Program Files/Quest/quest.exe", "Games/Quest/quest.exe"] {
                let mut pc = Pc::new(&[quest]);
                pc.other(other, quest.replace("quest.exe", "other.exe").as_str(), false);
                let got = pc.of(quest, NOTHING);
                assert_eq!(got.err(), (!ok).then_some(Unfit::Shared), "{other}");
            }
        }
    }

    #[test]
    fn prefixes_and_what_is_never_to_go_are_refused() {
        let mut pc = Pc::new(&[
            "Games/Quest/quest.exe",
            "Games/Quest/drive_c/x",
            "Games/P/pfx/drive_c/x",
            "Games/P/g/quest.exe",
        ]);
        assert_eq!(pc.of("Games/Quest/quest.exe", NOTHING), Err(Unfit::Prefix));
        assert_eq!(pc.of("Games/P/g/quest.exe", NOTHING), Err(Unfit::Prefix));
        for (program, never) in
            [("Games/Quest B/b", "Games/Quest B/backups"), ("Games/Quest L/data/b", "Games/Quest L")]
        {
            pc.file(program);
            assert!(pc.of(program, NOTHING).is_ok());
            pc.around.never = vec![pc.at(never)];
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
        }
    }

    /// A folder that is only called like one of Wine's.
    #[test]
    fn effects_are_no_prefix() {
        let pc = Pc::new(&["Games/Quest/quest", "Games/Quest/pfx/fire.dds"]);
        assert_eq!(pc.of("Games/Quest/quest", NOTHING).as_deref(), Ok("Games/Quest"));
        assert!(!is_a_prefix(&pc.at("Games/Quest")));
    }

    #[test]
    fn the_players_and_a_launchers_folder_count() {
        let pc = Pc::new(&["Games/Q/Client/quest.exe", "Games/R/r"]);
        let program = "Games/Q/Client/quest.exe";
        assert_eq!(pc.of(program, &Known::Set(pc.at("Games/Q"))).as_deref(), Ok("Games/Q"));
        assert_eq!(pc.of(program, &Known::Set(pc.at("Games/R"))), Err(Unfit::Unclear));
        let dirs = |d: &[&str]| Known::Launcher(d.iter().map(|d| pc.at(d)).collect());
        // (No folder of a launcher's counts without the game's name: it may only be a part.)
        assert_eq!(pc.of(program, &dirs(&["Games/Q/Client", "Games/Q", "Games"])), Err(Unfit::Unclear));
        pc.file("Games/Quest/Quest Data/Client/quest.exe");
        let known = dirs(&["Games/Quest/Quest Data", "Games/Quest", "Games"]);
        assert_eq!(pc.of("Games/Quest/Quest Data/Client/quest.exe", &known).as_deref(), Ok("Games/Quest"));
        assert_eq!(pc.of(program, &dirs(&["Games", "Games/R"])), Err(Unfit::Unclear));
        assert_eq!(pc.of("Games/Q/gone.exe", NOTHING), Err(Unfit::Gone));
        assert_eq!(pc.of("Games/Q/Client", NOTHING), Err(Unfit::Gone));
        assert_eq!(pc.around.folder_of("Quest", Path::new("quest"), NOTHING), Err(Unfit::Unclear));
    }

    #[test]
    fn a_folder_is_called_like_the_game_by_whole_words() {
        for (dir, game, program) in [
            ("Quest", "Quest", "q"),
            ("quest", "Quest™", "q"),
            ("Quest v1.2", "Quest", "q"),
            ("quest-linux-1.4", "Quest", "q"),
            ("Quest_linux", "Quest", "q"),
            ("Quest Deluxe", "Quest", "Quest.x86_64"),
            ("TheWitcher3_GOG", "The Witcher 3: Wild Hunt", "w"),
            ("The Witcher 3", "The Witcher 3: Wild Hunt", "w"),
            ("Witcher 3", "The Witcher 3: Wild Hunt", "w"),
            ("Skyrim", "The Elder Scrolls V: Skyrim", "SkyrimSE"),
            ("KCD2", "Kingdom Come: Deliverance II", "w"),
            ("Baldurs Gate 3", "Baldur's Gate 3", "bg3"),
            ("HollowKnightSilksong", "Hollow Knight: Silksong", "h"),
            ("stardewvalley", "Stardew Valley", "s"),
            ("Dark Souls 3", "DARK SOULS III", "d"),
            ("Final Fantasy 7", "Final Fantasy VII", "f"),
            ("Civilization 6", "Sid Meier's Civilization VI", "c"),
            ("Quake 3 Arena", "Quake III Arena", "q"),
            ("Pokemon", "Pokémon", "p"),
            ("X4", "X4", "X4"),
            ("X4 Foundations v7.5", "X4: Foundations", "X4"),
            ("Home", "Home", "h"),
            ("Red", "Red", "r"),
            ("Big Game", "Big Game", "b"),
        ] {
            assert!(called_like(dir, game, program), "{dir} for {game}");
        }
        for (dir, game) in [
            ("old", "Gold Rush"),
            ("dev", "Devil May Cry"),
            ("art", "Heart of Darkness"),
            ("shared", "Red"),
            ("app", "Happy Wheels"),
            ("Game", "Endgame"),
            ("Game", "The Game of Life"),
            ("dist", "Distance"),
            ("build", "Building Dreams"),
            ("Build", "Build a Farm"),
            ("Home", "Home Sweet Home"),
            ("Home Videos", "Home"),
            ("Photos", "Photos of Us"),
            ("Code", "Code Vein"),
            ("Papers", "Papers, Please"),
            ("Unity", "Unity of Command II"),
            ("Project", "Project Zomboid"),
            ("Game Dev", "Game Dev Tycoon"),
            ("Sandbox", "Universe Sandbox"),
            ("Test", "Test Drive"),
            ("Robin", "Robin the Brave"),
            ("Dokumente", "Quest"),
            ("Old Games", "Gold Rush"),
            ("home_linux", "Home Sweet Home"),
            ("bin", "Bin Diver"),
            ("linux-x64", "Linux Tycoon"),
            ("", "Quest"),
            ("Quest", ""),
            ("---", "!!!"),
        ] {
            assert!(!called_like(dir, game, "start"), "{dir} for {game}");
        }
        // (The program begins so by chance too.)
        assert!(!called_like("Code", "Code Vein", "CodeVein") && !called_like("Papers", "Papers, Please", "papers"));
    }

    /// What starts a game is often called something that says nothing of it.
    #[test]
    fn a_programs_name_only_counts_when_it_says_something() {
        let given =
            ["Game Dev/game.x86_64", "New Folder/new.sh", "Test files/test.x86_64", "Stuff/stuff", "Private/private"];
        let pc = Pc::new(&given.map(|p| format!("disk/{p}")).each_ref().map(|p| &**p));
        for p in given {
            assert_eq!(pc.of(&format!("disk/{p}"), NOTHING), Err(Unfit::Unclear), "{p}");
        }
        for part in ["client/client.exe", "Launcher/Launcher.exe", "server/server", "runtime/runtime"] {
            let program = format!("Games/Quest/{part}");
            pc.file(&program);
            assert_eq!(pc.of(&program, NOTHING).as_deref(), Ok("Games/Quest"), "{part}");
        }
        // The library has another name for it.
        pc.file("Games/Lantern/lantern");
        assert_eq!(pc.of("Games/Lantern/lantern", NOTHING).as_deref(), Ok("Games/Lantern"));
    }

    /// The folder a program is in is no folder for many things because the one above is.
    #[test]
    fn a_program_folder_right_among_others_isnt_wide() {
        let pc = Pc::new(&["Downloads/linux-x64/quest", "Games/X4/X4"]);
        assert_eq!(pc.of("Downloads/linux-x64/quest", NOTHING), Err(Unfit::Unclear));
        let set = Known::Set(pc.at("Downloads/linux-x64"));
        assert_eq!(pc.of("Downloads/linux-x64/quest", &set).as_deref(), Ok("Downloads/linux-x64"));
        let its = pc.around.folder_of("X4: Foundations", &pc.at("Games/X4/X4"), NOTHING);
        assert_eq!(its.map(|i| i.dir), Ok(pc.at("Games/X4")));
    }

    /// Whatever the folder for a build is called, the game isn't cut down to it.
    #[test]
    fn a_game_isnt_cut_down_to_its_programs() {
        for way in [
            "bin/x64_dx12",
            "bin/linux-x86",
            "Bin/Win64MasterMasterGogPGO",
            "Base/Binaries/Win64EOS",
            "SP/Builds/Binaries",
            "linux-x64",
            "Win64_Shipping",
            "retail",
            "lib/py3-linux-x86_64",
        ] {
            let pc = Pc::new(&[&format!("Games/Quest/{way}/quest"), &format!("Games/Q/{way}/quest")]);
            assert_eq!(pc.of(&format!("Games/Quest/{way}/quest"), NOTHING).as_deref(), Ok("Games/Quest"), "{way}");
            assert_eq!(pc.of(&format!("Games/Q/{way}/quest"), NOTHING), Err(Unfit::Unclear), "{way}");
        }
    }

    /// Whoever unpacked a game among their own things never meant to give those.
    #[test]
    fn the_players_own_things_dont_go_with_a_game() {
        let own = [
            "Dokumente",
            "Bilder",
            "Téléchargements",
            "PC Games",
            "Epic Games",
            "Emulation",
            "oldhome",
            "USB/Stuff",
            "Kram/Linux",
        ];
        let pc = Pc::new(&own.map(|d| format!("disk/{d}/quest.exe")).each_ref().map(|d| &**d));
        for d in own {
            assert_eq!(pc.of(&format!("disk/{d}/quest.exe"), NOTHING), Err(Unfit::Unclear), "{d}");
        }
        for d in ["Documents/Tax", "Downloads/new", "Pictures/x"] {
            pc.file(&format!("{d}/quest.exe"));
            assert_eq!(pc.of(&format!("{d}/quest.exe"), NOTHING), Err(Unfit::Unclear), "{d}");
        }
        // Not even by the player's word: a person's folder, and what holds the desktop's own.
        for (d, has) in [
            ("disk/win/Users", "Robin/x"),
            ("disk/win/Users/Robin", "x"),
            ("disk/a", ".ssh/config"),
            ("disk/b", "NTUSER.DAT"),
            ("disk/c", "AppData/x"),
            ("disk/d", ".bashrc"),
            ("disk/me", "Pictures/x"),
        ] {
            let program = format!("{d}/quest.exe");
            pc.file(&program);
            pc.file(&format!("{d}/{has}"));
            pc.file(".config/user-dirs.dirs");
            let says = "XDG_PICTURES_DIR=\"$HOME/disk/me/Pictures\"\n";
            std::fs::write(pc.at(".config/user-dirs.dirs"), says).unwrap();
            for known in [Known::Nothing, Known::Set(pc.at(d)), Known::Launcher(vec![pc.at(d)])] {
                assert_eq!(pc.of(&program, &known), Err(Unfit::Wide), "{d}");
            }
        }
    }

    /// Another person's, on the same PC.
    #[test]
    fn hidden_folders_elsewhere_are_refused() {
        let pc = Pc::new(&["../you/.config/Quest/quest", "../you/Games/Quest/quest"]);
        let hidden = "../you/.config/Quest";
        for known in [Known::Nothing, Known::Set(pc.at(hidden))] {
            assert_eq!(pc.of(&format!("{hidden}/quest"), &known), Err(Unfit::Wide));
        }
        assert!(pc.of("../you/Games/Quest/quest", NOTHING).is_ok());
    }

    #[test]
    fn a_game_may_be_called_like_a_folder_for_many() {
        let pc = Pc::new(&["Games/Home/home", "Games/Spill/spill", "Games/Linux Tycoon/lt", "Spill/spill"]);
        for (name, program) in
            [("Home", "Games/Home/home"), ("Spill", "Games/Spill/spill"), ("Linux Tycoon", "Games/Linux Tycoon/lt")]
        {
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            for known in [Known::Nothing, Known::Set(dir.clone())] {
                let its = pc.around.folder_of(name, &pc.at(program), &known);
                assert_eq!(its.map(|i| i.dir), Ok(dir.clone()), "{name}");
            }
        }
        // (Right in the home folder it is the folder for many.)
        let its = pc.around.folder_of("Spill", &pc.at("Spill/spill"), &Known::Set(pc.at("Spill")));
        assert_eq!(its, Err(Unfit::Wide));
    }

    #[test]
    fn an_appimage_is_one_file() {
        let pc = Pc::new(&["Applications/Quest.AppImage", "wine/drive_c/Q.AppImage"]);
        let its = pc.at("Applications/Quest.AppImage");
        assert_eq!(pc.around.file_of(&its), Ok(its.clone()));
        assert_eq!(pc.around.file_of(&pc.at("wine/drive_c/Q.AppImage")), Err(Unfit::Prefix));
        assert_eq!(pc.around.file_of(&pc.at("Applications")), Err(Unfit::Gone));
        assert!(pc.t.path().exists());
    }
}
