//! Where the save folders of a backup are now: a restore puts them where the game saves today, not
//! where it saved when they were backed up.
//!
//! A backup names each folder by its path then and by its portable name (`<prefix>/drive_c/…`,
//! `<base>/…`, `<home>/…`, `archive::RootRec`). The portable name is followed with the game's Wine
//! prefix, install folder and home as they are now. In a prefix, the Windows user may have another
//! name, and Windows' own folders (`Documents`, `AppData/Roaming` …) another name or be a link:
//! they are looked up as the search for saves does (`find::shell_dir`). The path then is used only
//! when nothing in it moved, or when it has no portable name and is still one of the game's save
//! folders; never one in a prefix the game no longer runs in, unless the player set that very
//! folder for the game.
//!
//! Nothing is guessed: where more than one place would do, it is taken only when the player's own
//! folders or the saves the game has now single one out; failing that, nothing is restored and the
//! player is told why and what to do. The places found go through every check of a restore
//! (`restore`) like any other.

mod offer;

pub use offer::Offer;

use super::archive::{Added, FileRec, Index, RootRec, WholeRec, plain_rel};
use super::find::sandbox::Spot;
use super::find::{self, Env, GameInfo, Located, Places, PrefixNow};
use super::manifest::Manifest;
use super::restore::Error;
use super::walk::{self, Kind};
use std::collections::{BTreeSet, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// Where a backup's save folders go, and what the restore's checks go by.
pub struct Aim {
    /// The backup's save folders as they are now, in its order; or why one can't be told.
    pub roots: Result<Vec<RootRec>, Error>,
    /// What of them a restore leaves alone.
    pub left: Vec<Left>,
    /// Its folders that aren't known as the game's here: a restore asks about them first.
    pub offers: Vec<Offer>,
    /// Those that go to one of two folders here with saves of the game.
    pub two: Vec<Two>,
    /// Where the game may keep its saves ([`find::places`]), with the player's own folders in an
    /// earlier prefix followed to the one it runs in now.
    pub places: Places,
}

/// A Linux game has saves both where a folder of a backup goes and in another place: its launcher's
/// Flatpak has its own folders, beside the player's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Two {
    pub goes: PathBuf,
    /// Left as it is.
    pub other: PathBuf,
}

/// A folder of a backup, or part of one, that isn't put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    /// Its place in the backup's folders.
    pub root: usize,
    /// None: all of it.
    pub files: Option<BTreeSet<PathBuf>>,
    /// Where it is, as it is said.
    pub at: PathBuf,
    pub why: Why,
}

/// Why a folder of a backup isn't put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// The player left it out: nothing is written there until they include it again.
    LeftOut,
    /// It is another copy's of the game now, which looks after it.
    Copy(find::copies::Whose),
    /// A folder that is one save, and isn't among the game's now: the player took it off again.
    /// `there`: it is still where it was.
    NotAdded { there: bool },
}

const BY_HAND: &str = "You can put them back by hand: the backup is a zip file.";

impl Left {
    /// The backup's file `rel` in its folder `root` isn't put back.
    pub fn has(&self, root: usize, rel: &str) -> bool {
        let one = |files: &BTreeSet<PathBuf>| plain_rel(rel).is_some_and(|r| files.contains(&r));
        self.root == root && self.files.as_ref().is_none_or(one)
    }
}

impl Why {
    /// In plain words, for the question before a restore.
    pub fn before(self, at: &str) -> String {
        match self {
            Why::LeftOut => format!("The files from {at} won't be put back: you left that folder out."),
            Why::Copy(w) => {
                format!("The saves in {at} won't be put back: they are those of {} of this game.", w.copy())
            }
            Why::NotAdded { there: false } => format!(
                "The saves in {at} won't be put back: that folder isn't there now, and isn't one of this game's save \
                 folders. {BY_HAND}"
            ),
            Why::NotAdded { there: true } => format!(
                "The saves in {at} won't be put back: that isn't one of this game's save folders now. To restore them too, \
                 add it first (Advanced → Add folder…)."
            ),
        }
    }

    /// … and after it, about the saves of the folder `at`.
    pub fn line(self, at: &str) -> String {
        match self {
            Why::LeftOut => format!("The files from {at} weren't put back: you left that folder out."),
            Why::Copy(w) => format!(
                "The saves in {at} weren't put back: they are those of {} of this game. Restore them there.",
                w.copy()
            ),
            Why::NotAdded { there: false } => format!(
                "The saves in {at} weren't put back: that folder isn't there now, and isn't one of this game's save \
                 folders. {BY_HAND}"
            ),
            Why::NotAdded { there: true } => format!(
                "The saves in {at} weren't put back: that isn't one of this game's save folders now. To restore them, add \
                 it (Advanced → Add folder…), then restore again."
            ),
        }
    }
}

/// `at` isn't one of the game's save folders, and what to do. `never`: it can't become one.
pub fn not_its(at: &Path, never: bool) -> Error {
    let help = if never {
        "The backup is a zip file: you can put the files back by hand."
    } else {
        "If the game does save there, add that folder in its Save folders and choices (Advanced → Add folder…), then restore again. If \
         not, put the files back by hand: the backup is a zip file."
    };
    Error::Unplaced(format!(
        "This backup would write to {}, which isn't one of the game's save folders. {help}",
        at.display()
    ))
}

/// One of the game's folders (`base`) the saves of a backup may go to.
#[derive(Clone)]
struct Spare<'a> {
    base: &'a PathBuf,
    /// The folder of the backup it would be, and what was below that.
    was: PathBuf,
    tail: PathBuf,
    to: PathBuf,
    /// The list's lines for its files, and whether one spells out a folder (`<base>/Save`, not `<base>/*.sav`).
    lines: Vec<usize>,
    spelled: bool,
}

impl Spare<'_> {
    /// How many folders above the saves have the names they had.
    fn alike(&self) -> usize {
        let names = self.was.components().rev().zip(self.base.components().rev());
        let same = |(a, b): &(Component, Component)| {
            matches!(a, Component::Normal(_))
                && a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
        };
        names.take_while(same).count()
    }
}

/// What the backup's folders show of the game's own folder then ([`Now::by_the_others`]).
struct Shown {
    was: PathBuf,
    /// One of the others.
    other: PathBuf,
    /// Where the folder goes: known for sure, or only good to confirm what another rule says.
    sure: Option<PathBuf>,
    maybe: Option<PathBuf>,
}

/// A folder that may be in the Documents of a game's prefix ([`Now::in_home_documents`]).
struct OfDocuments {
    rel: PathBuf,
    /// It was in what this computer has as the home folder's Documents.
    sure: bool,
}

/// It has the name of a folder for programs (`bin`).
fn is_bin(d: &Path) -> bool {
    let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    super::lutris::BIN_DIRS.contains(&name.as_str())
}

/// One of the list's `lines` for the game's folder `base` has the file `f`.
fn takes(lines: &[walk::Pattern], base: &Path, f: &Path) -> bool {
    lines.iter().any(|x| x.base == base && x.takes(f))
}

/// In one of Windows' own folders on a prefix's drive.
fn in_windows(path: &Path) -> bool {
    let its = |d: Component| ["users", "programdata", "windows"].iter().any(|n| d.as_os_str().eq_ignore_ascii_case(n));
    at_drive(path).is_some_and(|(_, rel)| rel.components().nth(1).is_some_and(its))
}

fn low_path(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

/// The same place for a Windows game, which takes no notice of capitals.
fn same_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// `rel` in `d`, with the capitals of the folders that are there already.
fn find_dir(d: &Path, rel: &Path) -> PathBuf {
    rel.iter().fold(d.to_path_buf(), |at, name| folder_in(&at, name).unwrap_or_else(|| at.join(name)))
}

/// The folder `name` in `d`, whatever its capitals. None when there are several, and none is spelled just so: the
/// restore then says that there are two.
fn folder_in(d: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    let exact = d.join(name);
    if exact.is_dir() {
        return Some(exact);
    }
    let mut all = alike(d, name).into_iter();
    all.next().filter(|_| all.next().is_none())
}

/// The folders in `d` with the name `name`, whatever its capitals.
fn alike(d: &Path, name: &std::ffi::OsStr) -> Vec<PathBuf> {
    let low = |n: &std::ffi::OsStr| n.to_string_lossy().to_lowercase();
    let all = std::fs::read_dir(d).into_iter().flatten().flatten();
    all.filter(|e| low(&e.file_name()) == low(name)).map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// There is a file in `d` or further in. (Not looked for deeper than any save folder is.)
fn has_files(d: &Path, deep: usize) -> bool {
    let all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
    let dir = |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir());
    all.iter().any(|e| !dir(e)) || deep > 0 && all.iter().any(|e| has_files(&e.path(), deep - 1))
}

/// The one of `all` that `is`, when it is the only one.
fn only<'c, 'b>(all: &'c [Spare<'b>], is: impl Fn(&Spare) -> bool) -> Option<&'c Spare<'b>> {
    let mut some = all.iter().filter(|c| is(c));
    some.next().filter(|_| some.next().is_none())
}

/// What Wine and its helpers make in a prefix's own folder, besides its `.reg` files.
const WINES: &[&str] =
    &["drive_c", "dosdevices", "winetricks.log", "pfx", "pfx.lock", "version", "config_info", "tracked_files"];

/// The game as it is now, for one restore.
struct Now<'a> {
    name: &'a str,
    env: &'a Env,
    prefix: PrefixNow,
    located: Located,
    /// The game's own folders: its install folder, a Lutris game's .exe folder.
    bases: Vec<PathBuf>,
    install: Option<PathBuf>,
    /// It is a Lutris game.
    lutris: bool,
    /// It is a Windows game: capitals don't matter to it.
    windows: bool,
    /// The list's names for the game's own folder.
    folder_names: Vec<String>,
    /// The backup's folders, as they were.
    then: Vec<PathBuf>,
    /// It is a Minecraft instance.
    minecraft: bool,
    /// The Flatpak launcher that runs it, a Linux game.
    app: Option<&'static find::sandbox::App>,
    /// The Flatpak of its launcher, whether that runs it or not.
    flatpak: Option<&'static find::sandbox::App>,
    /// The backup's folders in the home folder, or in such a launcher's.
    spots: Vec<Spot>,
    /// The backup has worlds from both of its game folders.
    both_worlds: bool,
    /// The player's own folders for the game, as they set them.
    own: &'a [PathBuf],
    /// The backup holds saves of more than one Windows user.
    many_users: bool,
    /// The backup has a folder named by the game's prefix: it was known when it was made.
    known_then: bool,
    /// The folder of the Steam that runs the game.
    steam: Option<PathBuf>,
    /// … with two Steams here, and known for sure ([`find::sandbox::steam_of_two`]).
    steam_of_two: Option<PathBuf>,
}

/// Windows' own folders in a user folder: today's name, then Windows XP's.
const SHELL: &[(&[&str], &[&str])] = &[
    (&["AppData", "Roaming"], &["Application Data"]),
    (&["AppData", "Local"], &["Local Settings", "Application Data"]),
    (&["AppData", "LocalLow"], &[]),
    (&["Documents"], &["My Documents"]),
    (&["Saved Games"], &[]),
];

/// An emulated game's save folders: as they were while they are still its, else where the core
/// they were made with keeps them now.
fn aim_emulated(g: &GameInfo, env: &Env, m: Option<&Manifest>, index: &Index) -> Aim {
    let mut places = find::places(g, env, m);
    let mut left = vec![];
    let then = |r: &RootRec| named(r, "<home>").map_or_else(|| PathBuf::from(&r.path), |(_, rel)| env.home.join(rel));
    if let Some(saves) = &mut places.emu {
        let at = |f: &FileRec| Some(super::emu::real(&then(index.roots.get(f.root)?)).join(plain_rel(&f.rel)?));
        let files: HashSet<PathBuf> = index.files.iter().filter_map(at).collect();
        saves.told_by(|f| files.contains(f));
    }
    // Folders the player took off again, each with its files and why Lodestar can't tell itself whose it is.
    let files_of = |i: usize| index.files.iter().filter(move |f| f.root == i).filter_map(|f| plain_rel(&f.rel));
    let gone = |w: &WholeRec| {
        let (saves, r, rel) = (places.emu.as_ref()?, index.roots.get(w.root)?, plain_rel(&w.rel)?);
        let here = super::emu::real(&then(r));
        let dir = here.join(&rel);
        let its: BTreeSet<PathBuf> = files_of(w.root).filter(|f| f.starts_with(&rel)).collect();
        let why = saves.to_add(&here, &dir, &its.iter().cloned().collect::<Vec<_>>(), &index.cores)?;
        (!its.is_empty()).then_some((w.root, dir, its, why))
    };
    let gone: Vec<_> = index.whole.iter().filter_map(gone).collect();
    // The others go back without them.
    let others = gone.iter().map(|g| g.2.len()).sum::<usize>() < index.files.len();
    let place = |(i, r): (usize, &RootRec)| {
        let mut files: Vec<PathBuf> = files_of(i).collect();
        let here = then(r);
        let saves = places.emu.as_ref().ok_or_else(|| Error::NotAllowed(here.clone()))?;
        let unplaced = |why: String| {
            Error::Unplaced(format!(
                "Lodestar can't tell where {}'s saves from {} go now. {why} You can also put them back by hand: the \
                 backup is a zip file.",
                g.game.name,
                here.display()
            ))
        };
        let mut off_list = gone.iter().filter(|g| g.0 == i).peekable();
        if let Some((_, dir, _, why)) = off_list.peek().filter(|_| !others) {
            let why = why.clone().unwrap_or_else(|| {
                "Its game file may be another one than then, or you took that folder off its save folders.".into()
            });
            return Err(unplaced(format!(
                "{why} If these are this game's saves, add {} (Advanced → Add folder…), then restore again.",
                dir.display()
            )));
        }
        for (_, dir, its, _) in off_list {
            files.retain(|f| !its.contains(f));
            let off = g.off.iter().any(|o| dir.starts_with(o));
            let why = if off { Why::LeftOut } else { Why::NotAdded { there: dir.is_dir() } };
            left.push(Left { root: i, files: Some(its.clone()), at: dir.clone(), why });
        }
        let (real, some) = (super::emu::real(&here), left.iter().any(|l| l.root == i));
        let to = if some && files.is_empty() { Ok(real.clone()) } else { saves.place(&here, &files, &index.cores) };
        let to = to.map_err(unplaced)?;
        if some && to != real {
            // (What is with them went elsewhere, and they don't.)
            return Err(unplaced("Its saves are in more than one folder now.".into()));
        }
        for w in index.whole.iter().filter(|w| w.root == i) {
            let dir = to.join(plain_rel(&w.rel).ok_or_else(|| Error::NotAllowed(to.clone()))?);
            let off = g.off.iter().any(|o| dir.starts_with(o));
            if let Some(why) = super::emu::users::anothers(saves, w, &dir).filter(|_| !off) {
                return Err(unplaced(why));
            }
        }
        // (As for a backup: in a folder of the player's own, nothing is left out. But for a save that is a folder.)
        let own = |p: &Path| g.own.iter().any(|o| p.starts_with(super::emu::real(o)));
        let (whole, single): (Vec<PathBuf>, Vec<PathBuf>) =
            files.iter().cloned().partition(|f| saves.sets.iter().any(|s| s.has(&to.join(f))));
        if !whole.is_empty() {
            let mut of = left_out(&g.off, false, i, &to, &whole);
            if !single.is_empty() {
                // (All of these, not of the other files there.)
                for l in &mut of {
                    l.files.get_or_insert_with(|| whole.iter().cloned().collect());
                }
            }
            left.extend(of);
        }
        if !own(&to) && (whole.is_empty() || !single.is_empty()) {
            let off: Vec<PathBuf> = g.off.iter().filter(|o| !own(o)).cloned().collect();
            left.extend(left_out(&off, false, i, &to, &single));
        }
        let portable = find::portable(&to, None, None, &env.home);
        let path = to.to_str().ok_or_else(|| Error::NotAllowed(to.clone()))?.to_string();
        Ok(RootRec { path, portable, added: r.added })
    };
    let roots = index.roots.iter().enumerate().map(place).collect::<Result<Vec<_>, Error>>();
    let roots = roots.and_then(|roots| apart(index, roots, &left));
    Aim { roots, left, offers: vec![], two: vec![], places }
}

pub fn aim(g: &GameInfo, env: &Env, m: Option<&Manifest>, index: &Index) -> Aim {
    if g.emu.is_some() {
        return aim_emulated(g, env, m, index);
    }
    let g = &*find::resolved(g, env);
    let located = find::locate(g, env, m);
    let app = find::sandbox::of(g, env, located.prefix.as_deref());
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    // (It is set to run in a prefix that isn't made yet.)
    let set_up = g.launch_prefix.is_some() && matches!(find::prefix_now(g, env), PrefixNow::NotYet(_));
    let now = Now {
        app,
        flatpak: find::sandbox::kind_of(g),
        spots: index.roots.iter().filter_map(|r| Spot::of(&r.portable, app, env)).collect(),
        name: &g.game.name,
        env,
        prefix: find::prefix_now(g, env),
        bases: find::game_folders(&located, env),
        install: g.install_dir.clone(),
        lutris: g.lutris_id.is_some(),
        windows: g.ignores_case(located.prefix.is_some() || set_up),
        folder_names: m
            .and_then(|m| m.find(g.steam_appid, g.gog_id, &names))
            .map_or(vec![], |e| e.install_dirs.clone()),
        then: index.roots.iter().map(|r| PathBuf::from(&r.path)).collect(),
        minecraft: !g.launcher_saves.is_empty(),
        both_worlds: ["<base>/minecraft/saves", "<base>/.minecraft/saves"]
            .iter()
            .all(|n| index.roots.iter().any(|r| r.portable == *n)),
        own: &g.own,
        many_users: users_in(index) > 1,
        steam: find::sandbox::steam_of(g, env),
        steam_of_two: find::sandbox::steam_of_two(g, env),
        known_then: index.roots.iter().any(|r| r.portable.starts_with("<prefix>")),
        located,
    };
    let moved = GameInfo { own: now.own(&g.own, index), ..g.clone() };
    let places = find::places(&moved, env, m);
    let windows = g.ignores_case(now.located.prefix.is_some());
    let mut left = vec![];
    let mut all: Option<Places> = None;
    let mut offers: Vec<Offer> = vec![];
    // Folders Lodestar's own look finds, but only while the list finds nothing.
    let mut found_anyway: Vec<Offer> = vec![];
    let mut listed = false;
    let mut two = vec![];
    // (Each of them, so that all there is to ask about is found.)
    let roots: Vec<Result<RootRec, Error>> = index
        .roots
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let files: Vec<PathBuf> =
                index.files.iter().filter(|f| f.root == i).filter_map(|f| plain_rel(&f.rel)).collect();
            // Another copy's, where it is: it isn't followed anywhere.
            let there = PathBuf::from(&r.path);
            let prefix = if let PrefixNow::At(p) = &now.prefix { Some(p.as_path()) } else { None };
            if let Some(w) = find::copies::whose(g, env, m, prefix, &there) {
                left.push(Left { root: i, files: None, at: there, why: Why::Copy(w) });
                return Ok(r.clone());
            }
            let path = now.place(r, &files, &places).or_else(|why| {
                // A left-out folder that only Lodestar's own look finds isn't known as the game's any more.
                let all = all.get_or_insert_with(|| find::places(&GameInfo { off: vec![], ..moved.clone() }, env, m));
                let path = now.place(r, &files, all).ok();
                path.filter(|p| left_out(&g.off, windows, i, p, &files).iter().any(|l| l.files.is_none())).ok_or(why)
            });
            let path = match path {
                Ok(p) => p,
                Err(why) => {
                    // (In the home folder it is placed by its name there alone. Never where the game's folder was
                    // on another computer: the list says it is in that one.)
                    let home = named(r, "<home>").map(|(_, rel)| env.home.join(rel));
                    let home = home.filter(|at| now.by_the_list(at, &files, &places).is_empty());
                    // (Nor for what goes to the prefix's Documents.)
                    let of_prefix = |at: &PathBuf| now.in_its_documents(&now.in_home_documents(r, at)?, &files, &places);
                    let home = home.filter(|at| of_prefix(at).is_none());
                    offers.extend(home.and_then(|to| Offer::of((g, env, m), prefix, r, &files, &to)));
                    return Err(why);
                }
            };
            let off = left_out(&g.off, windows, i, &path, &files);
            let whole = off.iter().any(|l| l.files.is_none());
            left.extend(off);
            // (One the player added goes back with a word also where it may anyway, in the game's own prefix
            // or install folder: nothing here looks there any more. An older backup doesn't say that they did.)
            let named = by_the_list(g, env, &places, &path, &files);
            listed |= named;
            let known = looked_in(&now.located, &moved.own, &path, &files) || r.added == Added::No && named;
            if !whole && !(known && fits(&places, &path, &files)) {
                let offer = Offer::of((g, env, m), prefix, r, &files, &path);
                if r.added == Added::No && fits(&places, &path, &files) && would_guess(g, env, &now.located, &path) {
                    found_anyway.extend(offer);
                } else {
                    offers.extend(offer);
                }
            }
            if !whole && !places.hold(&path) && places.numbered.unsure(&path) {
                return Err(Error::Unplaced(format!(
                    "Your library has {} twice, so Lodestar can't tell which one the saves in {} are of. Add that folder \
                     in this game's Save folders and choices (Advanced → Add folder…), then restore again.",
                    now.name,
                    path.display()
                )));
            }
            if !whole {
                two.extend(now.two(r, &files, &path));
            }
            let base = find::base_of(now.install.as_deref(), &now.bases, &path);
            let portable = find::portable_in(now.app, &path, prefix, base.as_deref(), env);
            let path = path.to_str().ok_or_else(|| Error::NotAllowed(path.clone()))?.to_string();
            Ok(RootRec { path, portable, added: r.added })
        })
        .collect();
    let roots = roots.into_iter().collect::<Result<Vec<_>, Error>>();
    let roots = roots.and_then(|roots| apart(index, roots, &left));
    if listed {
        offers.extend(found_anyway);
    }
    Aim { roots, left, offers, two, places }
}

/// The backup's folder `path` with `files` is backed up with the game as it is set now: its saves are
/// found there, or the player added it (`own`).
fn looked_in(l: &Located, own: &[PathBuf], path: &Path, files: &[PathBuf]) -> bool {
    let added = |p: &Path| own.iter().any(|o| p.starts_with(o));
    l.found.roots.keys().any(|r| path.starts_with(r))
        || added(path)
        || !files.is_empty() && files.iter().all(|f| added(&path.join(f)))
}

/// The list, the game's launcher or Steam Cloud says that the saves `files` in `path` are the game's, so they
/// are backed up once they are there.
fn by_the_list(g: &GameInfo, env: &Env, places: &Places, path: &Path, files: &[PathBuf]) -> bool {
    let takes = |p: &walk::Pattern, f: &Path| p.takes(f) || p.rest.is_empty() && f.starts_with(&p.base);
    let named = |f: &PathBuf| places.patterns.iter().any(|p| takes(p, &path.join(f)));
    !files.is_empty() && files.iter().all(named)
        || places.numbered.holds(path)
        || g.launcher_saves.iter().chain(&find::steam_cloud_dirs(g, env)).any(|d| path.starts_with(d))
}

/// Lodestar looks in the game's own prefix by itself and finds `path` there, as long as nothing else of
/// the game's is found.
fn would_guess(g: &GameInfo, env: &Env, l: &Located, path: &Path) -> bool {
    let nothing_else = l.guessed || l.found.file_count() == 0;
    let looks = l.prefix_own && !g.never_alone && g.own.is_empty() && nothing_else;
    let below = |d: &PathBuf| path != d && path.starts_with(d);
    looks && l.prefix.as_deref().is_some_and(|p| find::others::user_places(p, env).iter().any(below))
}

/// What of the backup's folder `root`, which goes to `path` with `files`, the player left out: all of it,
/// or the files in folders in it.
fn left_out(off: &[PathBuf], windows: bool, root: usize, path: &Path, files: &[PathBuf]) -> Vec<Left> {
    // (As it is on disk: a restore writes over a name that differs only in capitals, for a `windows` game.)
    let on_disk = |p: &Path| super::restore::resolve_ci(p, windows).unwrap_or_else(|_| p.to_path_buf());
    let path = on_disk(path);
    if off.iter().any(|o| path.starts_with(o)) {
        return vec![Left { root, files: None, at: path, why: Why::LeftOut }];
    }
    let inside = off.iter().filter(|o| o.starts_with(&path)).map(|o| {
        let files = files.iter().filter(|f| on_disk(&path.join(f)).starts_with(o)).cloned().collect();
        Left { root, files: Some(files), at: o.clone(), why: Why::LeftOut }
    });
    inside.filter(|l| l.files.as_ref().is_some_and(|f| !f.is_empty())).collect()
}

/// How many Windows users (but Public) the backup holds saves of.
fn users_in(index: &Index) -> usize {
    let user = |r: &RootRec| {
        let (_, rel) = at_drive(Path::new(&r.path))?;
        let mut parts = rel.components().skip(1).map(|c| c.as_os_str().to_string_lossy().to_lowercase());
        parts.next().filter(|d| d == "users")?;
        parts.next().filter(|u| u != "public")
    };
    index.roots.iter().filter_map(user).collect::<BTreeSet<_>>().len()
}

/// Two folders of the backup that would go to one place hold the same files (a folder once found
/// by two names), or it can't be told which is meant.
fn apart(index: &Index, roots: Vec<RootRec>, left: &[Left]) -> Result<Vec<RootRec>, Error> {
    let left = |i: usize| left.iter().any(|l| l.root == i && l.files.is_none());
    let files = |i: usize| {
        index.files.iter().filter(|f| f.root == i).map(|f| (f.rel.as_str(), f.sha256.as_str())).collect::<BTreeSet<_>>()
    };
    for (i, r) in roots.iter().enumerate() {
        for j in 0..i {
            if !left(i)
                && !left(j)
                && roots[j].path == r.path
                && index.roots[i].path != index.roots[j].path
                && files(i) != files(j)
            {
                return Err(Error::Unplaced(format!(
                    "This backup holds two different sets of saves ({} and {}) that would both go to {} now. Put back \
                     the one you want by hand: the backup is a zip file.",
                    index.roots[j].path, index.roots[i].path, r.path
                )));
            }
        }
    }
    Ok(roots)
}

/// A folder's name relative to a named one: `<prefix>/a/b` → (the folder `<prefix>` was, `a/b`).
/// None when the name doesn't fit the path (then it says nothing).
fn named(r: &RootRec, name: &str) -> Option<(PathBuf, PathBuf)> {
    let rel = match r.portable.strip_prefix(name)? {
        "" => PathBuf::new(),
        s => plain_rel(s.strip_prefix('/')?)?,
    };
    let path = Path::new(&r.path);
    let was = path.ends_with(&rel).then(|| path.ancestors().nth(rel.components().count()))??;
    Some((was.to_path_buf(), rel))
}

/// `path` split at its Wine prefix: (the prefix, `drive_c/…`).
pub(super) fn at_drive(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let parts: Vec<Component> = path.components().collect();
    let i = parts.iter().position(|c| c.as_os_str() == "drive_c").filter(|i| *i > 0)?;
    Some((parts[..i].iter().collect(), parts[i..].iter().collect()))
}

/// A folder in Steam's own for its accounts (`userdata/<account>/<app id>/…`): Steam's folder, the account, and
/// what is below the account's folder.
fn in_userdata(path: &Path) -> Option<(PathBuf, String, PathBuf)> {
    let parts: Vec<_> = path.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    let number = |i: usize| parts.get(i).is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()));
    let i = (0..parts.len()).find(|i| parts[*i] == "userdata" && number(i + 1) && number(i + 2))?;
    let steam = path.components().take(i).collect();
    Some((steam, parts[i + 1].to_string(), path.components().skip(i + 2).collect()))
}

pub(super) fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// The first parts of `parts` are `names`, whatever their case.
fn starts_ci(parts: &[String], names: &[&str]) -> bool {
    !names.is_empty()
        && parts.len() >= names.len()
        && parts.iter().zip(names).all(|(p, n)| p.to_lowercase() == n.to_lowercase())
}

/// The one of these places last written to, by when its files last changed and when they came there: clear only
/// when the first says so by a minute or more, and the second doesn't say otherwise (a restore, or a copy, gives
/// files their old time).
fn clearly_last(times: &[(i64, i64)]) -> Option<usize> {
    const APART: i64 = 60;
    let i = (0..times.len()).max_by_key(|i| times[*i].0)?;
    let before = |(n, t): (usize, &(i64, i64))| {
        n == i || t.0 <= times[i].0.saturating_sub(APART) && t.1 < times[i].1.saturating_add(APART)
    };
    times.iter().enumerate().all(before).then_some(i)
}

/// A save folder is the game's by `places`, as a restore checks it: a shared one file by file.
fn fits(places: &Places, root: &Path, files: &[PathBuf]) -> bool {
    if places.shared_root(root) {
        !files.is_empty() && files.iter().all(|f| places.holds_file(&root.join(f)))
    } else {
        places.hold(root)
    }
}

impl Now<'_> {
    /// Where the folder `r` with `files` goes.
    fn place(&self, r: &RootRec, files: &[PathBuf], places: &Places) -> Result<PathBuf, Error> {
        let to = self.by_the_rules(r, files, places)?;
        // (Not the very folder that the player added.)
        match self.empty_beside(&to).filter(|_| !self.own.contains(&to)) {
            Some(two) => Err(Error::Ambiguous(two)),
            None => Ok(to),
        }
    }

    /// `to`, or a folder it is in, when that is there without any file, and one beside it that differs only in capitals
    /// has some: a Windows game takes them for one, and it isn't known which. (In the game's folder, or on a prefix's
    /// drive.)
    fn empty_beside(&self, to: &Path) -> Option<PathBuf> {
        if !self.windows && at_drive(to).is_none() {
            return None;
        }
        let its = |d: &&Path| !self.bases.iter().any(|b| b == d) && !d.ends_with("drive_c") && d.parent().is_some();
        let two = |d: &Path| {
            let all = alike(d.parent()?, d.file_name()?);
            let full = |o: &PathBuf| o != d && has_files(o, 8);
            (all.len() > 1 && d.is_dir() && !has_files(d, 8) && all.iter().any(full)).then(|| d.to_path_buf())
        };
        let inside = self.bases.iter().any(|b| to.starts_with(b)) || at_drive(to).is_some();
        to.ancestors().take_while(its).filter(|_| inside).find_map(two)
    }

    /// Where `r` goes by the rules. The backup may have two sets of saves, in two places that the list spells out in the
    /// folder of a game in Lutris, one with the end of the other's name (`Save` and `Valley/Save`). Then both go where
    /// they show that they belong, or neither: they would change places, or one would go over the other.
    fn by_the_rules(&self, r: &RootRec, files: &[PathBuf], places: &Places) -> Result<PathBuf, Error> {
        let to = self.placed(r, files, places);
        let twins = |a: &Path, b: &Path| a.ends_with(b) || b.ends_with(a);
        let two = self.by_the_others(r, files, places, twins);
        let by_hand = |other: &Path| {
            let nr = |p: &Path| self.then.iter().position(|t| t == p).unwrap_or_default();
            let path = Path::new(&r.path);
            Error::Unplaced(format!(
                "This backup has two sets of {}'s saves, and Lodestar can't tell which goes where here. You can put them \
                 back by hand: in desktop mode, Open folder under All backups in the game's Saves menu shows the backup, a zip file. In \
                 it, files/{} is from {}, and files/{} from {}.",
                self.name,
                nr(path),
                path.display(),
                nr(other),
                other.display()
            ))
        };
        let to = match (to, &two) {
            (to, None) => to,
            (Ok(to), Some(Shown { sure: Some(sure), .. })) if same_ci(sure, &to) => Ok(to),
            // (Not against a folder that the player added.)
            (Ok(to), Some(Shown { sure: Some(sure), .. })) if !self.is_own(&to) => Ok(sure.clone()),
            (Err(_), Some(Shown { sure: Some(sure), .. })) => Ok(sure.clone()),
            (Ok(to), Some(Shown { sure: None, maybe: Some(maybe), .. })) if same_ci(maybe, &to) => Ok(to),
            (_, Some(two)) => return Err(by_hand(&two.other)),
        };
        // Its own folder is still there, and has saves: it goes there, unless the player added the very one it saves in
        // now. Or the game has another folder with the same place in it, which has saves too: then the rules say which
        // of the two, and nothing else.
        let Some(old) = self.still_there(r, files)? else { return to };
        let same = |a: &Path, b: &Path| same_dir(a, b) || self.windows && same_ci(a, b);
        let exact = |d: &PathBuf| self.own.contains(d) && (!self.whole(d) || self.has_program(d));
        if to.as_ref().is_ok_and(exact) {
            return to;
        }
        let rivals = self.rivals(&old, files, places);
        let refuse = |other: &[PathBuf]| match &two {
            Some(two) => by_hand(&two.other),
            None => {
                let folders: Vec<PathBuf> = [old.clone()].into_iter().chain(other.iter().cloned()).collect();
                // (Adding it wouldn't help: it was, or it holds the game's program further in.)
                let no_help = |d: &PathBuf| self.own.contains(d) || self.whole(d) && !self.has_program(d);
                self.one_of_these_or_by_hand(Path::new(&r.path), &folders, other.iter().any(no_help))
            }
        };
        // (The saves were right in the game's folder, and they added one that its program is further in: it may be that
        // one, or only the game's whole folder.)
        let unclear = |o: &PathBuf| self.whole(o) && !self.has_program(o) && !same(o, &old);
        if self.bases.contains(&old) && self.own.iter().any(unclear) {
            return Err(refuse(&self.own.iter().filter(|o| unclear(o)).cloned().collect::<Vec<_>>()));
        }
        // (Saves in a place that the backup doesn't have say that the game may have moved, or that what was one of the
        // list's places is another now: `Valley/Save`, the `Save` of a game in `Valley`.)
        let known = |f: &PathBuf| self.then.iter().any(|t| f.starts_with(t) || low_path(f).starts_with(low_path(t)));
        let new: Vec<PathBuf> = self.saves_now().filter(|f| !known(f)).collect();
        if rivals.is_empty() && !new.is_empty() {
            match to {
                Ok(to) if !same(&to, &old) => return Err(refuse(&[to])),
                Err(why) => return Err(why),
                _ => {}
            }
            // (Or they are in a folder of the game's further in, in another of the list's places.)
            let of = self.bases.iter().filter(|b| old.starts_with(b)).max_by_key(|b| b.components().count());
            let its = |b: &&PathBuf| of.is_some_and(|of| *b != of && b.starts_with(of)) && !is_bin(b);
            let lists = |b: &PathBuf, f: &PathBuf| {
                let ci = |x: &walk::Pattern| walk::Pattern { ci: x.ci || self.windows, ..x.clone() };
                places.patterns.iter().any(|x| x.base == *b && ci(x).takes(f))
            };
            let further = self.bases.iter().filter(its).find(|b| new.iter().any(|f| lists(b, f)));
            if let (Some(b), Some(rel)) = (further, of.and_then(|of| old.strip_prefix(of).ok())) {
                return Err(refuse(&[find_dir(b, rel)]));
            }
        }
        match to {
            _ if rivals.is_empty() => Ok(old),
            Ok(to) if rivals.iter().any(|o| same(o, &to)) => Ok(to),
            // (What they added says that it isn't the old one, or not which.)
            Ok(to) if same(&to, &old) && !self.own.iter().any(|o| self.whole(o) || rivals.contains(o)) => Ok(to),
            Ok(_) => Err(refuse(&rivals)),
            why => why,
        }
    }

    /// The backup's folder `r` itself, when it is in one of the game's own folders of today and has saves of the
    /// game. (Not one of Windows' own: those are the Wine prefix's, which may be another one now.)
    fn still_there(&self, r: &RootRec, files: &[PathBuf]) -> Result<Option<PathBuf>, Error> {
        let path = Path::new(&r.path);
        let inside = |b: &PathBuf| path.starts_with(b) || self.windows && low_path(path).starts_with(low_path(b));
        // (Or in the one the player added that holds them.)
        let mut of_game = self.bases.iter().chain(self.own.iter().filter(|o| self.whole(o)));
        if in_windows(path) || !of_game.any(inside) {
            return Ok(None);
        }
        // (Two that differ only in capitals: the restore says so.)
        let path = super::restore::resolve_ci(path, self.windows)?;
        // (Each folder is read once: there may be thousands of saves.)
        let mut dirs: std::collections::HashMap<PathBuf, std::collections::HashSet<String>> = Default::default();
        let low = |n: &std::ffi::OsStr| {
            let n = n.to_string_lossy();
            if self.windows { n.to_lowercase() } else { n.into_owned() }
        };
        let read = |dir: &Path| -> std::collections::HashSet<String> {
            let at = super::restore::resolve_ci(&path.join(dir), self.windows).ok();
            let all = at.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
            all.filter(|e| e.path().is_file()).map(|e| low(&e.file_name())).collect()
        };
        let mut there = |f: &PathBuf| {
            let (Some(dir), Some(name)) = (f.parent(), f.file_name()) else { return false };
            dirs.entry(dir.to_path_buf()).or_insert_with(|| read(dir)).contains(&low(name))
        };
        let has = !self.bases.contains(&path) && self.saves_in(&path) || files.iter().any(&mut there);
        Ok(has.then_some(path))
    }

    /// The game's program is right in its folder `d`, or in a folder for programs there (`bin`).
    fn has_program(&self, d: &Path) -> bool {
        let there = self.bases.iter().any(|b| b == d || b.parent() == Some(d) && is_bin(b));
        there && !self.bases.iter().any(|b| b != d && b.starts_with(d) && !is_bin(b))
    }

    /// The folders with saves that are what `old` is, in another of the game's own: the same place of the list's.
    fn rivals(&self, old: &Path, files: &[PathBuf], places: &Places) -> Vec<PathBuf> {
        let lines: Vec<walk::Pattern> = places
            .patterns
            .iter()
            .filter(|x| self.bases.contains(&x.base))
            .map(|x| walk::Pattern { ci: x.ci || self.windows, ..x.clone() })
            .collect();
        let listed = |b: &PathBuf, at: &Path| {
            let its: Vec<&walk::Pattern> = lines.iter().filter(|x| x.base == *b).collect();
            !files.is_empty() && files.iter().all(|f| its.iter().any(|x| x.takes(&at.join(f))))
        };
        let in_base = |b: &PathBuf| old.strip_prefix(b).ok().filter(|_| listed(b, old)).map(Path::to_path_buf);
        let mut rels: Vec<PathBuf> = self.bases.iter().filter_map(in_base).collect();
        if rels.is_empty() {
            // (A folder of the game's that it no longer has.)
            let n = old.components().count();
            let tails = (0..n).map(|i| old.components().skip(n - i).collect::<PathBuf>());
            rels = tails.filter(|rel| self.bases.iter().any(|b| listed(b, &find_dir(b, rel)))).collect();
        }
        rels.sort();
        rels.dedup();
        let low = |p: &Path| if self.windows { PathBuf::from(p.to_string_lossy().to_lowercase()) } else { p.into() };
        let saves: Vec<(PathBuf, PathBuf)> = self.saves_now().map(|f| (low(&f), f)).collect();
        let mut out: Vec<PathBuf> = vec![];
        for b in &self.bases {
            for rel in &rels {
                let at = find_dir(b, rel);
                // (Right in the game's folder, only what the list's lines for these files have there.)
                let takes = |x: &&walk::Pattern| x.base == *b && files.iter().any(|f| x.takes(&at.join(f)));
                let its: Vec<&walk::Pattern> = lines.iter().filter(takes).collect();
                let of = |f: &Path| !rel.as_os_str().is_empty() || its.iter().any(|x| x.takes(f));
                let has = || saves.iter().any(|(l, f)| l.starts_with(low(&at)) && of(f));
                if low(&at) != low(old) && !out.contains(&at) && !its.is_empty() && has() {
                    out.push(at);
                }
            }
        }
        out
    }

    /// What the game's folder in Lutris was, shown by the backup's other folders: `r` and they are in places that the
    /// list spells out in one folder. Which one it is now is sure only when there is one, or nothing moved. (`like`: which
    /// of the others count, by the place of `r` and theirs.)
    fn by_the_others(
        &self,
        r: &RootRec,
        files: &[PathBuf],
        places: &Places,
        like: impl Fn(&Path, &Path) -> bool,
    ) -> Option<Shown> {
        let path = Path::new(&r.path);
        if !self.lutris || files.is_empty() || r.added != Added::No || self.own.iter().any(|o| o == path) {
            return None;
        }
        let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        // What the list spells out below a folder of the game's: its folders up to the first wildcard.
        let lines: BTreeSet<PathBuf> = places
            .patterns
            .iter()
            .filter(|x| self.bases.contains(&x.base))
            .map(|x| x.rest.iter().take_while(|n| !n.contains(['*', '?', '['])).map(|n| n.to_lowercase()).collect())
            .collect();
        let listed = |rel: &Path| !rel.as_os_str().is_empty() && lines.iter().any(|l| l.starts_with(rel));
        // The game's folder then, the place below it, and the others.
        type Others<'a> = Vec<(PathBuf, &'a PathBuf)>;
        let mut then: Vec<(&Path, &Path, Others)> = vec![];
        for was in path.ancestors().skip(1) {
            let Ok(rel) = path.strip_prefix(was) else { continue };
            if !listed(&low(rel)) {
                continue;
            }
            let others = self.then.iter().filter(|t| *t != path);
            let others = others.filter_map(|t| Some((low(t).strip_prefix(low(was)).ok()?.to_path_buf(), t)));
            let others: Vec<_> = others.filter(|(o, _)| listed(o) && like(&low(rel), o)).collect();
            if !others.is_empty() {
                then.push((was, rel, others));
            }
        }
        // (A folder in the game's that has the same places again shows less of them.)
        let most = then.iter().map(|(_, _, others)| others.len()).max()?;
        then.retain(|(_, _, others)| others.len() == most);
        let (was, rel, others) = then.first()?;
        let (was, other) = (was.to_path_buf(), others.first()?.1.clone());
        if then.len() > 1 {
            return Some(Shown { was, other, sure: None, maybe: None });
        }
        let mut bases: Vec<&PathBuf> = self.bases.iter().collect();
        bases.sort_by_key(|b| b.components().count());
        let outer = *bases.first()?;
        bases.retain(|b| *b == outer || !is_bin(b));
        let to = |base: &'_ PathBuf| find_dir(base, rel);
        let whole = |b: &&PathBuf| {
            let (was, tail, to) = (was.clone(), rel.to_path_buf(), to(b));
            let c = Spare { base: b, was, tail, to, lines: vec![], spelled: true };
            self.maybe_above(&c, path).is_none()
        };
        // The only one with saves in all of these places. (Not with one that is also a place of another folder's: its
        // save may be of that one.)
        let spots = |b: &PathBuf| -> Vec<PathBuf> {
            others.iter().map(|(other, _)| find_dir(b, other)).chain([to(b)]).collect()
        };
        let not_of = |b: &PathBuf, spot: &PathBuf| !bases.iter().any(|o| *o != b && spots(o).contains(spot));
        // Another folder has saves in one of these places, that isn't also a place of `b`.
        let elsewhere = |b: &PathBuf| {
            let its = spots(b);
            let has = |o: &PathBuf| spots(o).iter().any(|s| !its.contains(s) && self.saves_in(s));
            bases.iter().any(|o| *o != b && has(o))
        };
        let all = |b: &&PathBuf| spots(b).iter().all(|s| self.saves_in(s) && not_of(b, s)) && !elsewhere(b);
        // The one that is in the outer one as the game's was in the folder that the backup names.
        let inside = named(r, "<base>").and_then(|(base, _)| was.strip_prefix(base).map(low).ok());
        let same = |b: &&PathBuf| {
            inside
                .as_ref()
                .is_some_and(|i| !i.as_os_str().is_empty() && b.strip_prefix(outer).is_ok_and(|b| low(b) == *i))
        };
        let one = |is: &dyn Fn(&&PathBuf) -> bool| {
            let mut some = bases.iter().copied().filter(|b| is(b));
            some.next().filter(|_| some.next().is_none())
        };
        // (Only where the list has these very files.)
        let goes = |base: Option<&PathBuf>| base.map(to).filter(|to| self.listed(to, files, places));
        // The only one of the game's folders (when it isn't the program's, further in). Or it is where it was: none of
        // the others is further in, or has saves in one of these places that isn't also its own.
        let only = || one(&|_| true).filter(whole).filter(|b| !is_bin(b) || b.file_name() == was.file_name());
        let last = |b: &&PathBuf| !bases.iter().any(|o| *o != *b && o.starts_with(b));
        let stayed = || {
            let b = *bases.iter().find(|b| same_ci(b, &was))?;
            (last(&b) && !elsewhere(b)).then_some(b)
        };
        let sure = goes(only().or_else(stayed));
        let maybe = goes(one(&all).or_else(|| one(&same).filter(last)));
        Some(Shown { was, other, sure, maybe })
    }

    fn placed(&self, r: &RootRec, files: &[PathBuf], places: &Places) -> Result<PathBuf, Error> {
        let path = PathBuf::from(&r.path);
        if let Some(to) = self.in_its_folders(r, files, places) {
            return to;
        }
        if let Some((was, rel)) = named(r, "<prefix>") {
            return self.in_prefix(&path, &was, &rel, files, places);
        }
        let home = named(r, "<home>").map(|(_, rel)| rel);
        let at = home.as_ref().map_or_else(|| path.clone(), |rel| self.env.home.join(rel));
        // The player's own folder, in another prefix than the game's (or it has none).
        if let Some((was, _)) = at_drive(&at)
            && self.is_own(&at)
            && fits(places, &at, files)
        {
            return match &self.prefix {
                // Backed up when the game's prefix wasn't known, and it has saves in that one now.
                PrefixNow::At(p) if !same_dir(&was, p) && !self.known_then && self.saves_in(p) => {
                    Err(Error::Unplaced(format!(
                        "Lodestar can't tell where {} saves now: it runs in the Wine prefix {} and has saves there, and \
                         the folder set for it ({}) is in another one. If it no longer saves in that folder, take it \
                         out of its Save folders and choices, then restore again.",
                        self.name,
                        p.display(),
                        at.display()
                    )))
                }
                _ => Ok(at),
            };
        }
        // Another Steam's than the one that runs the game now, both here.
        if let (Some((was, account, rel)), Some(steam)) = (in_userdata(&at), &self.steam_of_two)
            && !same_dir(&was, steam)
            && !self.is_own(&at)
        {
            return self.in_steam(&account, &rel, files, places).ok_or_else(|| {
                Error::Unplaced(format!(
                    "{} runs in the Steam in {} now, and Lodestar can't tell which of its accounts the saves from {} go \
                     to. Sign in there with the account they are of, then restore again.",
                    self.name,
                    steam.display(),
                    at.display()
                ))
            });
        }
        let of_prefix = self.in_home_documents(r, &at).filter(|_| named(r, "<base>").is_none());
        if let Some(to) = of_prefix.as_ref().and_then(|rel| self.in_its_documents(rel, files, places)) {
            return to;
        }
        if let Some(to) = self.in_linux_folders(r, files, places) {
            return to;
        }
        if let Some((was, rel)) = named(r, "<base>") {
            // Lutris' folder for the game was its prefix or held it. (Now it is the program's folder.)
            let in_drive =
                at_drive(&path).filter(|_| rel.components().any(|c| c.as_os_str() == "drive_c") && !self.is_own(&path));
            let inside = |p: &Path| self.install.as_ref().is_none_or(|b| b.starts_with(p));
            if let (Some((p, rel)), PrefixNow::At(now) | PrefixNow::NotYet(now)) = (in_drive, &self.prefix)
                && inside(now)
            {
                return self.in_prefix(&path, &p, &rel, files, places);
            }
            let known = self.is_own(&path) || r.added != Added::No || fits(places, &path, files);
            if let Some(to) = self.further_in(&rel, files, places).filter(|_| !known) {
                return Ok(to);
            }
            let to = self.in_install(&path, &was, &rel, files, places)?;
            // An install folder that holds the prefix (which wasn't known then).
            return match at_drive(&to).filter(|_| !self.installed_at(&to)) {
                Some((p, rel)) if self.prefix != PrefixNow::Unknown => self.in_prefix(&to, &p, &rel, files, places),
                _ => Ok(to),
            };
        }
        if let Some((was, rel)) = at_drive(&at).filter(|_| !self.installed_at(&at)) {
            return self.in_prefix(&at, &was, &rel, files, places);
        }
        if fits(places, &at, files) {
            return Ok(at);
        }
        if let Some((_, account, rel)) = in_userdata(&at) {
            return self.in_steam(&account, &rel, files, places).ok_or_else(|| not_its(&at, false));
        }
        // The game's own folder, from before its name was kept for a game without an install folder. (Without a prefix,
        // what was in Documents may be of the prefix then.)
        let unsure = of_prefix.is_some() && self.prefix == PrefixNow::Unknown;
        let cands = if unsure { vec![] } else { self.by_the_list(&at, files, places) };
        if !cands.is_empty() {
            return self.the_one(cands, &at);
        }
        // (A folder others share, or Lodestar's, never becomes the game's by adding it.)
        let never = places.shared_root(&at) || self.env.never.iter().any(|n| at.starts_with(n));
        Err(not_its(&at, never))
    }

    /// `at`, where `r` was, is in the home folder's Documents, and may be of a Windows game's prefix: Wine makes the
    /// prefix's Documents a link to them. Then: where it is in there. (Not one of the player's own here, or a prefix kept
    /// in there. One that they added on another computer may be of the prefix, but it takes the list to say so.)
    fn in_home_documents(&self, r: &RootRec, at: &Path) -> Option<OfDocuments> {
        let docs = crate::emulation::detect::xdg_user_dir(&self.env.home, "xdg-documents")?;
        // (On another computer they may have another name: `Dokumente`. Hidden folders are the launchers'.)
        let other = || {
            let mut rel = at.strip_prefix(&self.env.home).ok()?.components();
            let name = rel.next()?.as_os_str().to_string_lossy().into_owned();
            (!name.starts_with('.')).then(|| OfDocuments { rel: rel.collect(), sure: false })
        };
        let same =
            at.strip_prefix(docs).ok().map(|rel| OfDocuments { rel: rel.to_path_buf(), sure: r.added == Added::No });
        let of = same.or_else(|| other().filter(|_| r.added == Added::No)).filter(|d| !d.rel.as_os_str().is_empty())?;
        (self.windows && !self.is_own(at) && at_drive(at).is_none()).then_some(of)
    }

    /// `of` in the Documents of the game's prefix, when the game may save there: once the prefix is made. (When it isn't
    /// sure that it was in Documents, only where the list has these files.)
    fn in_its_documents(&self, of: &OfDocuments, files: &[PathBuf], places: &Places) -> Option<Result<PathBuf, Error>> {
        match &self.prefix {
            PrefixNow::At(p) => {
                let (users, rel) = (find::user_dirs(p), Path::new("Documents").join(&of.rel));
                let has = |f: PathBuf| places.patterns.iter().any(|x| x.takes(&f));
                let listed = |to: &Path| !files.is_empty() && files.iter().all(|f| has(to.join(f)));
                let ok = |to: &PathBuf| if of.sure { fits(places, to, files) } else { listed(to) };
                let fit = |to: &Result<PathBuf, Error>| to.as_ref().is_ok_and(ok);
                let its = |u: &String| fit(&self.in_user(p, std::slice::from_ref(u), None, &rel));
                let to = self.in_user(p, &users, None, &rel);
                // (Without a user in it, it isn't made yet either.)
                (fit(&to) || to.is_err() && (users.is_empty() || users.iter().any(its))).then_some(to)
            }
            PrefixNow::NotYet(p) => Some(Err(self.start_first(p))),
            PrefixNow::Unknown => None,
        }
    }

    /// The game's prefix `p` isn't made yet.
    fn start_first(&self, p: &Path) -> Error {
        Error::StartFirst(format!(
            "{} runs in the Wine prefix {} now, which isn't there yet. Start the game once so it is made, close it, then \
             restore again. If it no longer runs with Wine or Proton, put the files back by hand: the backup is a zip \
             file.",
            self.name,
            p.display()
        ))
    }

    /// A folder of a Linux game, when a launcher's Flatpak runs it now or did then: in that launcher's
    /// folder or the player's own. With the same folder from more than one place in the backup, each goes
    /// where it was. Else it goes where the launcher that runs the game now has it, whatever is in the other
    /// place. (Lutris' games see both: where the only saves are, or those the game wrote last.)
    fn in_linux_folders(&self, r: &RootRec, files: &[PathBuf], places: &Places) -> Option<Result<PathBuf, Error>> {
        let spot = Spot::of(&r.portable, self.app, self.env).filter(|s| s.flatpak || self.app.is_some())?;
        let path = PathBuf::from(&r.path);
        if self.is_own(&path) && fits(places, &path, files) {
            return Some(Ok(path));
        }
        let all = spot.places(self.app, self.env);
        let mut to: Vec<&PathBuf> = all.iter().filter(|d| fits(places, d, files)).collect();
        // (In the order the list has them.)
        let takes = |p: &walk::Pattern, d: &Path| files.iter().any(|f| p.takes(&d.join(f)) || p.holds(d));
        to.sort_by_key(|d| places.patterns.iter().position(|p| takes(p, d)).unwrap_or(usize::MAX));
        let own = |to: &[&PathBuf]| spot.own.clone().filter(|o| to.contains(&o));
        if self.spots.iter().any(|s| s.beside(&spot))
            && let Some(own) = own(&to)
        {
            return Some(Ok(own));
        }
        // (The player said where.)
        if to.iter().any(|d| self.is_own(d)) {
            to.retain(|d| self.is_own(d));
        }
        let app = self.app.filter(|a| a.has_own_home()).map(|a| a.dir(self.env));
        if let Some(dir) = app.filter(|dir| to.iter().any(|d| d.starts_with(dir))) {
            to.retain(|d| d.starts_with(&dir));
        }
        let has: Vec<&PathBuf> = to.iter().filter(|d| self.saves_in(d)).copied().collect();
        if has.len() > 1 && self.app.is_some_and(|a| !a.has_own_home()) {
            let last = self.wrote_last(&has).cloned();
            return Some(last.ok_or_else(|| {
                let all: Vec<String> = has.iter().map(|d| d.display().to_string()).collect();
                Error::Unplaced(format!(
                    "Lodestar can't tell where {} saves now: it has saves in {}. Add the folder it saves in to its Save \
                     backups (Advanced → Add folder…), then restore again.",
                    self.name,
                    all.join(" and in ")
                ))
            }));
        }
        if let Some(own) = own(&has) {
            return Some(Ok(own));
        }
        match (has.as_slice(), to.first()) {
            ([one], _) => Some(Ok((*one).clone())),
            (_, Some(first)) => Some(Ok((*first).clone())),
            // (One in the home folder is looked at as any other.)
            _ => spot.flatpak.then(|| Err(not_its(all.first().unwrap_or(&path), false))),
        }
    }

    /// Of the folders `dirs`, all with saves, the one the game wrote to last. When their own files don't tell
    /// (they were copied from one to the other), all of its saves in the launcher's folder and outside it do.
    fn wrote_last<'a>(&self, dirs: &[&'a PathBuf]) -> Option<&'a PathBuf> {
        let newest = |counts: &dyn Fn(&Path) -> bool| {
            let files = self.located.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)));
            let times = files.filter(|f| counts(f)).filter_map(|f| {
                let m = std::fs::symlink_metadata(f).ok()?;
                Some((m.mtime(), m.ctime()))
            });
            times.fold((i64::MIN, i64::MIN), |a, b| (a.0.max(b.0), a.1.max(b.1)))
        };
        let times: Vec<_> = dirs.iter().map(|d| newest(&|f| f.starts_with(d))).collect();
        if let Some(i) = clearly_last(&times) {
            return Some(dirs[i]);
        }
        let flatpak = self.app?.dir(self.env);
        let both = [newest(&|f| f.starts_with(&flatpak)), newest(&|f| !f.starts_with(&flatpak))];
        let inside = clearly_last(&both)? == 0;
        let mut there = dirs.iter().filter(|d| d.starts_with(&flatpak) == inside);
        there.next().filter(|_| there.next().is_none()).copied()
    }

    /// The backup's folder `r` goes to `to`, and the game has saves in the other place too, its launcher's
    /// Flatpak or the player's own folder, or another Steam's.
    fn two(&self, r: &RootRec, files: &[PathBuf], to: &Path) -> Vec<Two> {
        if let Some((steam, _, rel)) = in_userdata(to) {
            if !self.saves_in(to) {
                return vec![];
            }
            // (The other Steam's aren't looked at as the game's.)
            let any = |d: &Path| std::fs::read_dir(d).is_ok_and(|mut r| r.next().is_some());
            let there = |s: &PathBuf| -> Vec<PathBuf> {
                find::steam_user_ids(s).iter().map(|a| s.join("userdata").join(a).join(&rel)).collect()
            };
            let others = self.env.steam_roots.iter().filter(|s| !same_dir(s, &steam)).flat_map(there);
            let mut others: Vec<PathBuf> = others.filter(|d| any(d)).collect();
            others.sort();
            others.dedup();
            return others.into_iter().map(|other| Two { goes: to.to_path_buf(), other }).collect();
        }
        let Some(spot) = Spot::of(&r.portable, self.app, self.env) else { return vec![] };
        if self.spots.iter().any(|s| s.beside(&spot)) {
            return vec![];
        }
        let has = |d: &Path| self.saves_in(d) || files.iter().any(|f| walk::kind_of(&d.join(f)) == Kind::File);
        let mut others = spot.places(self.app.or(self.flatpak), self.env);
        others.push(PathBuf::from(&r.path));
        others.retain(|d| !same_dir(d, to) && has(d));
        others.sort();
        others.dedup();
        if !has(to) {
            return vec![];
        }
        others.into_iter().map(|other| Two { goes: to.to_path_buf(), other }).collect()
    }

    /// A folder Steam keeps for the game, `rel` in the folder of the Steam account `account`: in the Steam that
    /// runs the game now, for the same account or the only one there. (No account yet: the same one.)
    fn in_steam(&self, account: &str, rel: &Path, files: &[PathBuf], places: &Places) -> Option<PathBuf> {
        let steam = self.steam.as_ref()?;
        let mut here = find::steam_user_ids(steam);
        if here.is_empty() || here.iter().any(|a| a == account) {
            here = vec![account.to_string()];
        }
        let [one] = here.as_slice() else { return None };
        Some(steam.join("userdata").join(one).join(rel)).filter(|to| fits(places, to, files))
    }

    /// Where the list has the save folder `path` in the game's own folder (`<base>/…`), which was elsewhere:
    /// the places that would be in its folders now.
    fn by_the_list(&self, path: &Path, files: &[PathBuf], places: &Places) -> Vec<PathBuf> {
        // (Those in home the list names as such.)
        let env = self.env;
        if files.is_empty() || [&env.xdg_data, &env.xdg_config].iter().any(|d| path.starts_with(d)) {
            return vec![];
        }
        // (Nor is one of Steam's own ever in the game's.)
        if in_userdata(path).is_some() {
            return vec![];
        }
        let parts: Vec<Component> = path.components().collect();
        let mut out: Vec<PathBuf> = vec![];
        let mut same_name: Vec<PathBuf> = vec![];
        for b in &self.bases {
            for n in 0..parts.len() {
                let (was, rel) = parts.split_at(parts.len() - n);
                let at = rel.iter().fold(b.clone(), |d, c| d.join(c));
                let named = |f: &PathBuf| places.patterns.iter().any(|x| x.base == *b && x.takes(&at.join(f)));
                if !files.iter().all(named) {
                    continue;
                }
                if was.last().map(|c| c.as_os_str()) == b.file_name() && !same_name.contains(&at) {
                    same_name.push(at.clone());
                }
                if !out.contains(&at) {
                    out.push(at);
                }
            }
        }
        // (The folder had the name of one of the game's: that one.)
        if same_name.len() == 1 { same_name } else { out }
    }

    /// The one of `cands` the saves of `path` go to: the only one, or the only one with saves now.
    fn the_one(&self, mut cands: Vec<PathBuf>, path: &Path) -> Result<PathBuf, Error> {
        if cands.len() > 1 {
            let has: Vec<PathBuf> = cands.iter().filter(|c| self.saves_in(c)).cloned().collect();
            if has.len() == 1 {
                cands = has;
            }
        }
        if let [one] = cands.as_slice() {
            return Ok(one.clone());
        }
        Err(Error::Unplaced(format!(
            "These saves were in {}, and {} has more than one folder now that could be theirs. Add the one it saves in to \
             its Save folders and choices (Advanced → Add folder…), then restore again. If that doesn't help, put the files back by \
             hand: the backup is a zip file.",
            path.display(),
            self.name
        )))
    }

    /// `path` is one of the player's own folders for the game, is in one, or holds their own file.
    fn is_own(&self, path: &Path) -> bool {
        self.own.iter().any(|o| path.starts_with(o) || (o.parent() == Some(path) && walk::kind_of(o) != Kind::Dir))
    }

    /// The player's own folders say that the saves in `path` go there. Below one that is the game's whole folder, or
    /// holds it, they don't: only that it is somewhere in there.
    fn added(&self, path: &Path) -> bool {
        let file = |o: &PathBuf| o.parent() == Some(path) && walk::kind_of(o) != Kind::Dir;
        self.own.iter().any(|o| path == o || path.starts_with(o) && !self.whole(o) || file(o))
    }

    /// `folder` is one of the game's own folders, or holds one.
    fn whole(&self, folder: &Path) -> bool {
        self.bases.iter().any(|b| b.starts_with(folder))
    }

    /// Where the player's own folders say the saves of `path` go, for a place that can't be worked
    /// out otherwise: the one folder of theirs, elsewhere than `path`, with its name or that of a
    /// folder it is in. A name alone says little, so only one where the game is now: in its prefix
    /// (in any, when which is its isn't known) or one of its own folders; and in the same one of
    /// Windows' folders (not `AppData/Local` for `AppData/Roaming`).
    fn told(&self, path: &Path, files: &[PathBuf], places: &Places) -> Option<PathBuf> {
        let here = |o: &Path| {
            self.installed_at(o)
                || match (at_drive(o), &self.prefix) {
                    (Some((w, _)), PrefixNow::At(p)) => same_dir(&w, p),
                    (Some(_), PrefixNow::Unknown) => true,
                    _ => false,
                }
        };
        let shell = |p: &Path| {
            let (_, rel) = at_drive(p)?;
            let users = rel.components().nth(1)?.as_os_str().eq_ignore_ascii_case("users");
            users.then(|| shell_of(&rel.components().skip(3).collect::<PathBuf>()).map(|(names, _)| names))
        };
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
        let mut to: Vec<PathBuf> = vec![];
        for o in self.own.iter().filter(|o| !path.starts_with(o) && !o.starts_with(path) && here(o)) {
            if walk::kind_of(o) == Kind::File || shell(path) != shell(o) {
                continue;
            }
            let Some(a) = path.ancestors().find(|a| name(a).is_some() && name(a) == name(o)) else { continue };
            let t: PathBuf = o.components().chain(path.components().skip(a.components().count())).collect();
            if !to.contains(&t) && fits(places, &t, files) {
                to.push(t);
            }
        }
        (to.len() == 1).then(|| to.remove(0))
    }

    /// The list has all of `files` in `at`, in one of the game's own folders.
    fn listed(&self, at: &Path, files: &[PathBuf], places: &Places) -> bool {
        let its = |x: &&walk::Pattern| self.bases.contains(&x.base);
        let named = |f: &PathBuf| places.patterns.iter().filter(its).any(|x| x.takes(&at.join(f)));
        !files.is_empty() && files.iter().all(named)
    }

    /// A folder of a Windows game in Lutris that was in one of the game's own: Lutris' folder for the game may be
    /// that one or hold it, its program may be further in, and its prefix may be in there too. So each of its folders
    /// here is looked at, and one is taken only when something says that it is the one. None: there is only one,
    /// or it wasn't in the game's.
    fn in_its_folders(&self, r: &RootRec, files: &[PathBuf], places: &Places) -> Option<Result<PathBuf, Error>> {
        let path = Path::new(&r.path);
        let (PrefixNow::At(p) | PrefixNow::NotYet(p)) = &self.prefix else { return None };
        let name = r.portable.split('/').next().unwrap_or_default();
        let known = matches!((name, &self.prefix), ("<base>", _) | ("<prefix>", PrefixNow::At(_)));
        if !self.lutris || !known || files.is_empty() || r.added != Added::No || self.own.iter().any(|o| o == path) {
            return None;
        }
        if in_windows(path) {
            return None;
        }
        let mut bases: Vec<&PathBuf> = self.bases.iter().collect();
        bases.sort_by_key(|b| b.components().count());
        let outer = *bases.first()?;
        if bases.iter().any(|b| !b.starts_with(outer)) {
            return None;
        }
        // Where the list has these files in each of them. (Whatever their capitals: also before the prefix is made.)
        let its = places.patterns.iter().filter(|x| self.bases.contains(&x.base));
        let patterns: Vec<walk::Pattern> = its.map(|x| walk::Pattern { ci: true, ..x.clone() }).collect();
        let below = named(r, "<base>").map(|(_, rel)| rel);
        let depth = path.components().count();
        // Every place, those left when each folder has chosen between its own, and what the backup's own is in each.
        let (mut every, mut all): (Vec<Spare>, Vec<Spare>) = (vec![], vec![]);
        let mut rests: Vec<Spare> = vec![];
        for base in bases {
            let mut here: Vec<Spare> = vec![];
            for n in 0..depth {
                let was: PathBuf = path.components().take(depth - n).collect();
                let tail: PathBuf = path.components().skip(depth - n).collect();
                let to = find_dir(base, &tail);
                let takes = |x: &walk::Pattern, f: &PathBuf| x.base == *base && x.takes(&to.join(f));
                let named = |f: &PathBuf| patterns.iter().any(|x| takes(x, f));
                // (Not where another folder of the backup was.)
                let free = same_ci(&to, path) || !self.then.iter().any(|t| same_ci(t, &to));
                if free && files.iter().all(named) {
                    let its = patterns.iter().enumerate().filter(|(_, x)| files.iter().any(|f| takes(x, f)));
                    let lines: Vec<usize> = its.map(|(i, _)| i).collect();
                    let folders = |i: &usize| patterns[*i].rest.iter().take(tail.components().count());
                    let spelled = lines.iter().flat_map(folders).any(|n| !n.contains(['*', '?', '[']));
                    here.push(Spare { base, was, tail, to, lines, spelled });
                }
            }
            // (Two folders that lead to one place: it is the inner one's.)
            every.retain(|c| !here.iter().any(|h| h.to == c.to));
            every.extend(here.iter().cloned());
            // Several places in the same folder: the one the backup has them in (it names them from the outermost, so
            // for one further in only what is left below it), else one the list spells out, and the nearest of one
            // line's. What is left is of several lines, which nothing here tells apart.
            let rest = || {
                let (rel, inner) = (below.as_ref()?, base.strip_prefix(outer).ok()?);
                let n = inner.components().count();
                let head: PathBuf = rel.components().take(n).collect();
                let same = head.as_os_str().eq_ignore_ascii_case(inner.as_os_str());
                same.then(|| rel.components().skip(n).collect::<PathBuf>())
            };
            if let Some(i) = rest().and_then(|rest| here.iter().position(|c| c.tail == rest)) {
                here = vec![here.swap_remove(i)];
                rests.extend(here.iter().cloned());
            }
            if here.iter().any(|c| c.spelled) {
                here.retain(|c| c.spelled);
            }
            if here.first().is_some_and(|a| a.lines.iter().any(|l| here.iter().all(|c| c.lines.contains(l)))) {
                here.truncate(1);
            }
            all.retain(|c| !here.iter().any(|h| h.to == c.to));
            all.append(&mut here);
        }
        if self.bases.len() == 1 {
            // (The player added it: the folder above the program's.)
            let above = all.first().and_then(|c| Some(find_dir(c.base.parent()?, &c.tail)));
            if let Some(to) = above.filter(|to| self.own.contains(to)) {
                return Some(Ok(to));
            }
        }
        // It was in a folder of theirs, and stays, unless they added the very one it goes to and no folder of the
        // game's here has it where it was. (That the game's whole folder is theirs doesn't say where in it.)
        if self.is_own(path) {
            // (The save folder itself: then it is that one, wherever it was.)
            let save = |c: &Spare| self.own.contains(&c.to) && !self.whole(&c.to);
            if let Some(c) = only(&every, save) {
                return Some(Ok(c.to.clone()));
            }
            let here = every.iter().any(|c| same_ci(&c.to, path));
            let exact = every.iter().any(|c| self.own.contains(&c.to));
            let stays = if exact { here } else { self.added(path) || self.saves_in(path) };
            if stays && !every.iter().any(save) {
                return None;
            }
        }
        // A program folder (`bin`) has the same name wherever the game is.
        let not_bin = |c: &Spare| {
            let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            let bin = c.base != outer && super::lutris::BIN_DIRS.contains(&name(c.base).as_str());
            !bin || name(&c.was) == name(c.base)
                || self.added(&c.to)
                || self.own.contains(c.base)
                || self.saves_in(&c.to)
        };
        all.retain(not_bin);
        every.retain(not_bin);
        // The game's whole folder is theirs, and the list has a place right in it: it is that one of the game's
        // folders, and where in it is chosen as always.
        let told = only(&every, |c| self.own.contains(&c.to) && self.whole(&c.to)).map(|c| c.base);
        if let Some(base) = told {
            all.retain(|c| c.base == base);
            every.retain(|c| c.base == base);
        }
        if let Some(to) = self.of_two_listed((r, files, places), &every, rests.first(), &patterns, p) {
            return Some(to);
        }
        if self.bases.len() == 1 && told.is_none() {
            if let Some(why) = all.first().filter(|_| all.len() == 1).and_then(|c| self.maybe_above(c, path)) {
                return Some(Err(why));
            }
            // (With only one, only what isn't in the same place below it as it was, or was beside a prefix's drive.)
            let same = || named(r, "<base>").is_none_or(|(_, rel)| self.listed(&outer.join(rel), files, places));
            if !p.starts_with(outer) && (at_drive(path).is_some() || name == "<base>" && same()) {
                return None;
            }
        }
        if every.len() > 1 {
            if let Some(c) = self.added_one(&every) {
                return Some(Ok(c.to.clone()));
            }
            // The only place with saves now. (Not when the backup has more of the game's folders: they may be of one of
            // those.)
            let was = named(r, "<base>").map(|(was, _)| was);
            let more = was.is_some_and(|was| self.then.iter().any(|t| t != path && t.starts_with(&was)));
            if let Some(c) = self.with_saves(&every, &patterns).filter(|_| !more) {
                let rest = rests.iter().find(|o| o.base == c.base);
                match rest {
                    // The backup's own place in that folder is another one of the list's.
                    Some(o) if o.to != c.to && c.spelled && !o.lines.iter().any(|l| c.lines.contains(l)) => {
                        return Some(Err(self.one_of_these(path, &[o.to.clone(), c.to.clone()], true)));
                    }
                    Some(o) if self.bases.len() > 1 => return Some(Ok(o.to.clone())),
                    None if c.spelled => return Some(Ok(c.to.clone())),
                    _ => {}
                }
                if all.iter().any(|o| o.base == c.base) {
                    all.retain(|o| o.base == c.base);
                }
            }
        }
        let one = match all.as_slice() {
            [] => return None,
            [one] if told.is_some() => return Some(Ok(one.to.clone())),
            [one] => Some(one),
            _ => match self.added_one(&all).or_else(|| self.with_saves(&all, &patterns)) {
                Some(c) => return Some(Ok(c.to.clone())),
                None => self.the_games(&all, p).filter(|c| all.iter().filter(|o| o.base == c.base).count() == 1),
            },
        };
        let Some(c) = one else {
            return Some(Err(self.one_of_these(path, &all.iter().map(|c| c.to.clone()).collect::<Vec<_>>(), true)));
        };
        // (`in_folder` takes all in a folder of theirs for theirs.)
        let whole = self.is_own(path) && !self.added(path);
        Some(if name == "<base>" && !whole {
            let tail = c.to.strip_prefix(c.base).unwrap_or(&c.tail);
            self.in_folder(Some(c.base), path, &c.was, tail, files, places)
        } else {
            Ok(c.to.clone())
        })
    }

    /// Not told which of `folders` is the game's. (`seen`: Lodestar finds saves in each of them.)
    fn one_of_these(&self, path: &Path, folders: &[PathBuf], seen: bool) -> Error {
        let folders: Vec<String> = folders.iter().map(|d| d.display().to_string()).collect();
        let first = if seen { "Start it, save once, close it, then restore again; or add" } else { "Add" };
        let then = if seen { "" } else { ", then restore again" };
        Error::Unplaced(format!(
            "These saves were in {}, and Lodestar can't tell where {} saves now: {}. {first} the folder it saves in to \
             its Save folders and choices (Advanced → Add folder…){then}.",
            path.display(),
            self.name,
            folders.join(" or ")
        ))
    }

    /// The same, when adding a folder doesn't help (`by_hand`).
    fn one_of_these_or_by_hand(&self, path: &Path, folders: &[PathBuf], by_hand: bool) -> Error {
        if !by_hand {
            return self.one_of_these(path, folders, false);
        }
        let folders: Vec<String> = folders.iter().map(|d| d.display().to_string()).collect();
        Error::Unplaced(format!(
            "These saves were in {}, and Lodestar can't tell where {} saves now: {}. You can put them back by hand: in \
             desktop mode, Open folder under All backups in the game's Saves menu shows the backup, a zip file.",
            path.display(),
            self.name,
            folders.join(" or ")
        ))
    }

    /// The only folder known of the game is its program's, on the prefix's drive, and that is in one with files of
    /// its own: the game's folder may be that one. Not when the program's has the name it had, or the list's.
    fn maybe_above(&self, c: &Spare, path: &Path) -> Option<Error> {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
        let its = name(c.base)?;
        let above = c.base.parent()?;
        let (_, rel) = at_drive(above)?;
        let shared = rel.components().count() == 2 && find::SHARED_DRIVE_FOLDERS.contains(&name(above)?.as_str());
        let own = self.added(&c.to) || self.added(&find_dir(above, &c.tail));
        if shared || rel.components().count() < 2 || same_ci(&c.to, path) || self.saves_in(&c.to) || own {
            return None;
        }
        if name(&c.was).is_some_and(|n| n == its) || self.folder_names.iter().any(|n| n.to_lowercase() == its) {
            return None;
        }
        let mut files = std::fs::read_dir(above).ok()?.flatten();
        let has = files.any(|e| e.file_type().is_ok_and(|t| t.is_file()));
        has.then(|| self.one_of_these(path, &[find_dir(above, &c.tail), c.to.clone()], false))
    }

    /// For a list that spells out several places in the game's folder (`Save` and `Valley/Save`) the path in the
    /// backup may fit more than one of `all`: which one depends on where the game's folder was in Lutris', and that
    /// may be another one here. So it is the one with saves now. While none has any, the backup's own (`rest`) may be
    /// it only if the first folder of the longer one says so: the game comes with that. Some: where it goes, or that
    /// it can't be told. None: there aren't several, or nothing speaks against the backup's own.
    fn of_two_listed(
        &self,
        (r, files, places): (&RootRec, &[PathBuf], &Places),
        all: &[Spare],
        rest: Option<&Spare>,
        lines: &[walk::Pattern],
        prefix: &Path,
    ) -> Option<Result<PathBuf, Error>> {
        let path = Path::new(&r.path);
        // (The list's lines for each, as they are for any of the game's folders. Not those with a wildcard for a folder.)
        let spelled = |c: &Spare| -> Vec<String> {
            let folders = |i: &usize| lines[*i].rest.iter().take(c.tail.components().count());
            let plain = c.lines.iter().filter(|i| folders(i).all(|n| !n.contains(['*', '?', '['])));
            plain.map(|i| lines[*i].rest.join("/").to_lowercase()).collect()
        };
        let spots: Vec<(&Spare, Vec<String>)> = all
            .iter()
            .filter(|c| !c.tail.as_os_str().is_empty())
            .map(|c| (c, spelled(c)))
            .filter(|(_, lines)| !lines.is_empty())
            .collect();
        let apart = |a: &[String], b: &[String]| !a.iter().any(|l| b.contains(l));
        if !spots.iter().any(|(_, a)| spots.iter().any(|(_, b)| apart(a, b))) {
            return None;
        }
        // The backup has the other one too, from the same folder: then its own place is clear.
        let low = |p: &Path| p.to_string_lossy().to_lowercase();
        let beside = |a: &Spare, b: &Spare| {
            a.tail != b.tail && {
                let other = low(&a.was.join(&b.tail));
                self.then.iter().any(|t| t != path && low(t) == other)
            }
        };
        if spots.iter().any(|(a, _)| spots.iter().any(|(b, _)| beside(a, b))) {
            return None;
        }
        if let Some(c) = self.added_one(all) {
            return Some(Ok(c.to.clone()));
        }
        let has = self.saved(all, lines);
        let has: Vec<&Spare> =
            has.iter().map(|i| &all[*i]).filter(|c| spots.iter().any(|(o, _)| o.to == c.to)).collect();
        // (Or where the backup's other folders show that it belongs, unless only another place has saves, which none of
        // those was.)
        let sure = self.by_the_others(r, files, places, |_, _| true).and_then(|s| Some((s.was, s.sure?)));
        if let [one] = has.as_slice() {
            let low = |p: &Path| PathBuf::from(low(p));
            let of = |was: &Path| {
                let spot = low(&was.join(&one.tail));
                let below = |t: &&PathBuf| *t != path && low(t) != low(was) && low(t).starts_with(low(was));
                self.then.iter().filter(below).any(|t| low(t).starts_with(&spot) || spot.starts_with(low(t)))
            };
            let to = sure.filter(|(was, _)| of(was)).map(|(_, to)| to);
            return Some(Ok(to.unwrap_or_else(|| one.to.clone())));
        }
        if let Some((_, to)) = sure {
            return Some(Ok(to));
        }
        // (In a prefix it is named from the prefix.)
        let drive = || at_drive(path).and_then(|(_, rel)| all.iter().find(|c| same_ci(&c.to, &prefix.join(&rel))));
        let clear = rest.or_else(drive).is_some_and(|rest| {
            let long = |c: &Spare| c.tail.components().count();
            let first = |c: &Spare| c.tail.iter().next().and_then(|d| alike(c.base, d).into_iter().next());
            let its = spelled(rest);
            // (Not when it is the game's own folder: then the game may have another one in it.)
            let others = || spots.iter().filter(|(_, lines)| apart(lines, &its)).map(|(c, _)| *c);
            others().all(|c| long(c) < long(rest) || first(c).is_none())
                && (others().all(|c| long(c) > long(rest)) || first(rest).is_some_and(|d| !self.whole(&d)))
        });
        if has.is_empty() && clear {
            return None;
        }
        Some(Err(self.one_of_these(path, &spots.iter().map(|(c, _)| c.to.clone()).collect::<Vec<_>>(), has.is_empty())))
    }

    /// The one of `all` that the player added, or the only one in a folder they added. (Not the game's whole folder:
    /// that doesn't say where in it.)
    fn added_one<'c, 'b>(&self, all: &'c [Spare<'b>]) -> Option<&'c Spare<'b>> {
        only(all, |c| self.own.contains(&c.to) && !self.whole(&c.to)).or_else(|| only(all, |c| self.is_own(&c.to)))
    }

    /// Which of `all` have saves now. (`lines`: the list's for the game's folders.)
    fn saved(&self, all: &[Spare], lines: &[walk::Pattern]) -> Vec<usize> {
        // (A save is only of the innermost that holds it; right in the game's folder, only what the list has there.)
        let depth = |p: &Path| p.components().count();
        let its = |c: &Spare, f: &Path| c.lines.iter().any(|i| lines[*i].takes(f));
        let holds = |c: &Spare, f: &Path| f.starts_with(&c.to) && (!c.tail.as_os_str().is_empty() || its(c, f));
        let inner = |f: PathBuf| {
            let of = all.iter().enumerate().filter(|(_, c)| holds(c, &f));
            of.max_by_key(|(_, c)| depth(&c.to)).map(|(i, _)| i)
        };
        let mut has: Vec<usize> = self.saves_now().filter_map(inner).collect();
        has.sort();
        has.dedup();
        has
    }

    /// The game's saves that are here now.
    fn saves_now(&self) -> impl Iterator<Item = PathBuf> {
        self.located.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)))
    }

    /// The only one of `all` with saves now. (`lines`: the list's for the game's folders.)
    fn with_saves<'c, 'b>(&self, all: &'c [Spare<'b>], lines: &[walk::Pattern]) -> Option<&'c Spare<'b>> {
        match self.saved(all, lines).as_slice() {
            [one] => return all.get(*one),
            [_, _, ..] => return None,
            [] => {}
        }
        // The game has others of its saves in one of these folders.
        let theirs = |c: &Spare| {
            let others = |f: &Path| all.iter().any(|o| o.base != c.base && takes(lines, o.base, f));
            self.saves_now().any(|f| takes(lines, c.base, &f) && !others(&f))
        };
        only(all, theirs)
    }

    /// Which of `all`, the folders saves may go to, is the game's, when nothing says so for sure: the one where more
    /// of the folders they go in are there already, or the one with the name it had, or the list's, when the game
    /// shows in it. That it is where they were says nothing: it may be another computer.
    fn the_games<'c, 'b>(&self, all: &'c [Spare<'b>], prefix: &Path) -> Option<&'c Spare<'b>> {
        let there: Vec<usize> = all.iter().map(|c| self.begun(c)).collect();
        let most = there.iter().max().copied().filter(|n| *n > 0);
        if let Some(most) = most
            && there.iter().filter(|n| **n == most).count() == 1
        {
            return all.iter().zip(&there).find(|(_, n)| **n == most).map(|(c, _)| c);
        }
        // Its program is right in there, or in a program folder of it (`bin`). Anything else in it, also a program, may
        // be the player's, Lutris' or an installer's.
        let bin =
            |d: Component| super::lutris::BIN_DIRS.contains(&d.as_os_str().to_string_lossy().to_lowercase().as_str());
        let further = |c: &Spare, b: &PathBuf| b.strip_prefix(c.base).is_ok_and(|rel| !rel.components().all(bin));
        let shows = |c: &&Spare| self.begun(c) > 0 || !self.bases.iter().any(|b| further(c, b));
        // A folder with nothing in it but the next one and the prefix says nothing by its name: the player, or
        // Lutris, gave it that.
        let bare = |c: &Spare| {
            let inner = all.iter().map(|o| o.base).filter(|b| *b != c.base && b.starts_with(c.base));
            let known: Vec<&Path> = inner.chain([&c.to]).map(PathBuf::as_path).chain([prefix]).collect();
            known.len() > 2
                && std::fs::read_dir(c.base).into_iter().flatten().flatten().map(|e| e.path()).all(|e| {
                    let name = e.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                    let wine = prefix == c.base && (WINES.contains(&name.as_str()) || name.ends_with(".reg"));
                    wine || name.starts_with('.') || known.iter().any(|k| k.starts_with(&e))
                })
        };
        let most = all.iter().filter(|c| !bare(c)).map(Spare::alike).max().filter(|n| *n > 0);
        if let Some(most) = most {
            return only(all, |c| !bare(c) && c.alike() == most).filter(shows);
        }
        let lists = |c: &Spare| {
            let name = c.base.file_name().map(|n| n.to_string_lossy().to_lowercase());
            self.folder_names.iter().any(|n| Some(n.to_lowercase()) == name) && !bare(c)
        };
        only(all, lists).filter(shows)
    }

    /// How many of the folders the saves go in below `c`'s are there already. None that the program is in: that may
    /// be the game's own folder and not one of these, but for an Unreal game (`Valley/Binaries` beside `Valley/Saved`).
    fn begun(&self, c: &Spare) -> usize {
        let mut parts = c.tail.iter();
        if let (Some(project), Some(saved)) = (parts.next(), parts.next())
            && saved.eq_ignore_ascii_case("Saved")
            && folder_in(c.base, project).is_some_and(|d| folder_in(&d, "Binaries".as_ref()).is_some())
        {
            return usize::MAX;
        }
        let (mut at, mut n) = (c.base.clone(), 0);
        while let Some(d) = c.tail.iter().nth(n).and_then(|name| folder_in(&at, name)) {
            (at, n) = (d, n + 1);
        }
        if self.bases.iter().any(|b| b.starts_with(&at)) { 0 } else { n }
    }

    /// `rel` was in a folder that held the game's own folder and its prefix: where the list has it in the
    /// game's folder now. That it was the game's own is told by its name, the same as now or the list's.
    /// None when the list has it as it is.
    fn further_in(&self, rel: &Path, files: &[PathBuf], places: &Places) -> Option<PathBuf> {
        if self.bases.iter().any(|b| self.listed(&b.join(rel), files, places)) {
            return None;
        }
        let parts: Vec<Component> = rel.components().collect();
        let below = |i: usize| parts[i + 1..].iter().collect::<PathBuf>();
        let same = |b: &PathBuf| {
            let i = parts.iter().position(|c| Some(c.as_os_str()) == b.file_name())?;
            Some((b.clone(), below(i)))
        };
        let lists = || {
            let is = |c: &Component| {
                let name = c.as_os_str().to_string_lossy().to_lowercase();
                self.folder_names.iter().any(|n| n.to_lowercase() == name)
            };
            let outermost = find::outermost(&self.bases);
            let b = self
                .install
                .clone()
                .or_else(|| Some(outermost.first().filter(|_| outermost.len() == 1)?.to_path_buf()))?;
            Some((b, below(parts.iter().position(is)?)))
        };
        let (b, rest) = self.bases.iter().find_map(same).or_else(lists)?;
        Some(b.join(rest)).filter(|at| self.listed(at, files, places))
    }

    /// In the game's install folder: as it is now.
    fn in_install(
        &self,
        path: &Path,
        was: &Path,
        rel: &Path,
        files: &[PathBuf],
        places: &Places,
    ) -> Result<PathBuf, Error> {
        // (Minecraft: this instance's own folder for worlds.)
        // (With worlds from both of its game folders, and both here: each in its own.)
        let there = |b: &Path, rel: &Path| rel.parent().is_some_and(|d| walk::kind_of(&b.join(d)) != Kind::Missing);
        let both = |b: &Path| {
            self.both_worlds && ["minecraft/saves", ".minecraft/saves"].iter().all(|w| there(b, Path::new(w)))
        };
        let worlds = self.install.as_deref().filter(|b| self.minecraft && !both(b)).map(|b| find::worlds_in(b, rel));
        let rel = worlds.as_deref().unwrap_or(rel);
        // (A Lutris game added by hand has no install folder: the folders of its program.)
        let install = match (&self.install, find::outermost(&self.bases).as_slice()) {
            (None, _) if fits(places, path, files) => return Ok(path.to_path_buf()),
            (None, [one]) => Some((*one).clone()),
            (None, [_, _, ..]) => {
                let listed = self.by_the_list(path, files, places);
                let all = || find::outermost(&self.bases).into_iter().map(|b| b.join(rel)).collect();
                return self.the_one(if listed.is_empty() { all() } else { listed }, path);
            }
            (install, _) => (*install).clone(),
        };
        self.in_folder(install.as_ref(), path, was, rel, files, places)
    }

    /// `rel` of the folder `was`, which is `install` now.
    fn in_folder(
        &self,
        install: Option<&PathBuf>,
        path: &Path,
        was: &Path,
        rel: &Path,
        files: &[PathBuf],
        places: &Places,
    ) -> Result<PathBuf, Error> {
        match install {
            Some(b) if same_dir(was, b) => Ok(b.join(rel)),
            Some(b) if walk::kind_of(b) == Kind::Dir => {
                let to = b.join(rel);
                // Only the folder the library has for it may be another one (`Game/bin` for `Game`).
                let within = b.starts_with(was) || was.starts_with(b);
                if within && self.is_own(path) {
                    return Ok(path.to_path_buf());
                }
                let gone = |p: &Path| walk::kind_of(p) == Kind::Missing;
                let named = |f: &PathBuf| places.patterns.iter().any(|x| x.base == *b && x.takes(&to.join(f)));
                let listed = !files.is_empty() && files.iter().all(named);
                let own = self.is_own(path);
                if self.saves_in(&to) || gone(was) || (!within && !own && (gone(path) || listed)) {
                    return Ok(to);
                }
                // The player's own folder didn't move with the library's.
                if own {
                    return Ok(path.to_path_buf());
                }
                if let Some(to) = self.told(path, files, places) {
                    return Ok(to);
                }
                Err(Error::Unplaced(format!(
                    "These saves were in {}, and {}'s install folder is {} now. Lodestar can't tell where the game saves \
                     now. If it still saves there, or in its install folder, add the folder with the saves to its \
                     Save folders and choices (Advanced → Add folder…), then restore again. If not, put the files back by hand: \
                     the backup is a zip file.",
                    path.display(),
                    self.name,
                    b.display()
                )))
            }
            Some(b) => Err(Error::Unplaced(format!(
                "These saves go in {}'s install folder, and {} isn't there. Install the game, then restore again.",
                self.name,
                b.display()
            ))),
            None => Err(Error::Unplaced(format!(
                "These saves go in {}'s install folder, and Lodestar doesn't know where that is now. Install the game, \
                 then restore again.",
                self.name
            ))),
        }
    }

    /// `path` is in one of the game's own folders as they are now. One that holds the prefix the
    /// path is in, or its whole drive (a game right in `drive_c`), doesn't count: that prefix may be
    /// one the game no longer runs in.
    fn installed_at(&self, path: &Path) -> bool {
        let drive = at_drive(path).map(|(p, _)| p.join("drive_c"));
        self.bases.iter().any(|b| path.starts_with(b) && drive.as_ref().is_none_or(|d| !d.starts_with(b)))
    }

    /// In a Wine prefix: `rel` (`drive_c/…`) of the prefix `was`.
    fn in_prefix(
        &self,
        path: &Path,
        was: &Path,
        rel: &Path,
        files: &[PathBuf],
        places: &Places,
    ) -> Result<PathBuf, Error> {
        // Beside the game's program, which stayed where it was.
        if self.installed_at(path) {
            return Ok(path.to_path_buf());
        }
        let p = match &self.prefix {
            PrefixNow::At(p) => p,
            PrefixNow::NotYet(p) => return Err(self.start_first(p)),
            PrefixNow::Unknown if fits(places, path, files) => return Ok(path.to_path_buf()),
            PrefixNow::Unknown => {
                if let Some(to) = self.told(path, files, places) {
                    return Ok(to);
                }
                return Err(Error::Unplaced(format!(
                    "These saves were in a Wine prefix ({}), and Lodestar doesn't know which one {} uses now. Add the \
                     folder it saves in now, in that prefix and with the same name, to its Save folders and choices \
                     (Advanced → Add folder…), then restore again. If that doesn't help, put the files back by \
                     hand: the backup is a zip file.",
                    was.display(),
                    self.name
                )));
            }
        };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let is = |i: usize, n: &str| parts.get(i).is_some_and(|p| p.eq_ignore_ascii_case(n));
        if is(0, "drive_c") && is(1, "users") && parts.len() > 2 && !is(2, "public") {
            let tail: PathBuf = rel.components().skip(3).collect();
            let user = p.join("drive_c/users").join(&parts[2]);
            if same_dir(was, p) && walk::kind_of(&user) == Kind::Dir {
                // Nothing moved: the same prefix, with the same user and Windows folder.
                let shell = shell_of(&tail).map_or(0, |(_, used)| used);
                let there = |n: usize| walk::kind_of(&tail.components().take(n).fold(user.clone(), |d, c| d.join(c)));
                if (1..=shell).all(|n| there(n) == Kind::Dir) {
                    return Ok(p.join(rel));
                }
                return self.in_user(p, &parts[2..3], Some(&parts[2]), &tail);
            }
            return self.in_user(p, &find::user_dirs(p), Some(&parts[2]), &tail);
        }
        if is(0, "drive_c") && (is(1, "users") || is(1, "programdata") || is(1, "windows")) {
            return Ok(p.join(rel));
        }
        self.beside_the_program(path, p, was, rel, files, places)
    }

    /// In a Windows user's folder (`tail`: below it) of the prefix `p`, one of `users`: the user
    /// `was` may have another name here, and Windows' folders another name or be links.
    fn in_user(&self, p: &Path, users: &[String], was: Option<&str>, tail: &Path) -> Result<PathBuf, Error> {
        let (names, used) = shell_of(tail).unwrap_or((vec![], 0));
        let rest: PathBuf = tail.components().skip(used).collect();
        let mut cands: Vec<(&String, PathBuf)> = vec![];
        for u in users {
            let user = p.join("drive_c/users").join(u);
            if names.is_empty() {
                cands.push((u, user));
                continue;
            }
            let mut dirs: Vec<PathBuf> = vec![];
            for n in names.iter().filter(|n| !n.is_empty()) {
                if let Some(d) = find::shell_dir(&user, n).filter(|d| !dirs.contains(d)) {
                    dirs.push(d);
                }
            }
            if dirs.is_empty() {
                // Not made yet; something else in its place is refused by the restore's own check.
                let by_name = || names[0].iter().fold(user.clone(), |d, n| d.join(n));
                dirs.push(find::shell_place(&user, names[0]).unwrap_or_else(by_name));
            }
            cands.extend(dirs.into_iter().map(|d| (u, d)));
        }
        // The same folder by two names, or for two users (both linked to the home folder's).
        let mut places: Vec<(&String, PathBuf)> = vec![];
        for (u, d) in cands {
            let to = if rest.as_os_str().is_empty() { d } else { d.join(&rest) };
            if !places.iter().any(|(_, x)| *x == to) {
                places.push((u, to));
            }
        }
        if places.len() > 1 {
            // Where the game has saves now: there, else anywhere in that user's folder.
            let mut has: Vec<_> = places.iter().filter(|(_, to)| self.saves_in(to)).cloned().collect();
            if has.is_empty() {
                let user = |u: &String| p.join("drive_c/users").join(u);
                has = places.iter().filter(|(u, _)| self.saves_in(&user(u))).cloned().collect();
            }
            // The player says which.
            let own: Vec<_> = places
                .iter()
                .filter(|(_, to)| self.own.iter().any(|o| to.starts_with(o) || o.starts_with(to)))
                .cloned()
                .collect();
            if own.len() == 1 {
                places = own;
            } else if has.len() == 1 {
                places = has;
            } else if self.many_users {
                // Each user's own, as they were backed up.
                let same: Vec<_> = has.iter().filter(|(u, _)| was.is_some_and(|w| w == u.as_str())).cloned().collect();
                if same.len() == 1 {
                    places = same;
                }
            }
        }
        match places.as_slice() {
            [(_, to)] => Ok(to.clone()),
            [] if users.is_empty() => Err(Error::StartFirst(format!(
                "{}'s Wine prefix ({}) has no user folder yet. Start the game once so it is made, close it, then restore \
                 again.",
                self.name,
                p.display()
            ))),
            _ => Err(Error::Unplaced(format!(
                "Lodestar can't tell which folder {} saves in now: its Wine prefix ({}) has more than one that could be \
                 it ({}). Add the folder it saves in to its Save folders and choices (Advanced → Add folder…), then restore again.",
                self.name,
                p.display(),
                users.iter().map(|u| format!("the Windows user {u}")).collect::<Vec<_>>().join(", ")
            ))),
        }
    }

    /// The game has saves in `dir` now.
    fn saves_in(&self, dir: &Path) -> bool {
        self.located.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| r.join(f).starts_with(dir)))
    }

    /// Elsewhere on a prefix's drive (`drive_c/GOG Games/…`): mostly the game's own folder, whose
    /// name and place may have changed too. The save-location list says which of the folders is
    /// its save folder now.
    fn beside_the_program(
        &self,
        path: &Path,
        p: &Path,
        was: &Path,
        rel: &Path,
        files: &[PathBuf],
        places: &Places,
    ) -> Result<PathBuf, Error> {
        let to = p.join(rel);
        // Beside the prefix's drive: Lutris' folder for the game was its prefix.
        let beside = self.lutris && !rel.starts_with("drive_c");
        if let Some(to) = self.further_in(rel, files, places).filter(|_| beside) {
            return Ok(to);
        }
        if self.installed_at(&to) && (!beside || self.listed(&to, files, places)) {
            return Ok(to);
        }
        // What says so must be more than being somewhere in the prefix.
        let known = Places {
            dirs: places.dirs.iter().filter(|d| !p.starts_with(d) && !was.starts_with(d)).cloned().collect(),
            ..places.clone()
        };
        let mut cands: Vec<PathBuf> = vec![];
        if fits(&known, &to, files) {
            cands.push(find_dir(p, rel));
        }
        let depth = rel.components().count();
        for b in self.bases.iter().filter(|b| !p.starts_with(b)) {
            for n in 0..depth {
                let at = find_dir(b, &rel.components().skip(depth - n).collect::<PathBuf>());
                let named = |f: &PathBuf| places.patterns.iter().any(|x| x.base == *b && x.takes(&at.join(f)));
                if !files.is_empty() && files.iter().all(named) && !cands.contains(&at) {
                    cands.push(at);
                }
            }
        }
        if cands.len() > 1 {
            // (A save is only of the innermost that holds it; right in the game's folder, only what the list's lines
            // for these files have there.)
            // (Told once for each: there may be thousands of saves here and in the backup.)
            let lines = |c: &PathBuf| -> Vec<&walk::Pattern> {
                let named = |x: &&walk::Pattern| x.base == *c && files.iter().any(|f| x.takes(&c.join(f)));
                places.patterns.iter().filter(named).collect()
            };
            let lines: Vec<(&PathBuf, Vec<&walk::Pattern>)> = cands.iter().map(|c| (c, lines(c))).collect();
            let its = |c: &PathBuf, f: &Path| lines.iter().any(|(o, l)| *o == c && l.iter().any(|x| x.takes(f)));
            let holds = |c: &PathBuf, f: &Path| f.starts_with(c) && (!self.bases.contains(c) || its(c, f));
            let inner =
                |f: PathBuf| cands.iter().filter(|c| holds(c, &f)).max_by_key(|c| c.components().count()).cloned();
            let has: BTreeSet<PathBuf> = self.saves_now().filter_map(inner).collect();
            if has.len() == 1 {
                cands = has.into_iter().collect();
            }
        }
        if let [one] = cands.as_slice() {
            return Ok(one.clone());
        }
        // The same prefix, and no sign that the game's folder moved in it.
        if cands.is_empty()
            && same_dir(was, p)
            && (self.bases.is_empty() || walk::kind_of(&to) == Kind::Dir)
            && fits(places, &to, files)
        {
            return Ok(to);
        }
        if let Some(to) = self.told(path, files, places) {
            return Ok(to);
        }
        Err(Error::Unplaced(format!(
            "These saves were beside the game's program ({}), and Lodestar can't tell where that folder is now. Start {}, \
             save once, close it, then restore again; or add the folder it saves in now to its Save folders and choices (Advanced \
             → Add folder…). If that doesn't help, put the files back by hand: the backup is a zip file.",
            path.display(),
            self.name
        )))
    }

    /// The player's own folders for the game: one in the prefix a folder of the backup was in, when
    /// the game runs in another now, is followed there (left out when it can't be told where).
    fn own(&self, own: &[PathBuf], index: &Index) -> Vec<PathBuf> {
        let PrefixNow::At(p) = &self.prefix else { return own.to_vec() };
        let was: Vec<PathBuf> = index
            .roots
            .iter()
            .filter_map(|r| named(r, "<prefix>"))
            .map(|(was, _)| was)
            .filter(|w| !same_dir(w, p))
            .collect();
        own.iter()
            .filter_map(|o| {
                let Some(w) = was.iter().find(|w| o.starts_with(w)).filter(|_| !self.installed_at(o)) else {
                    return Some(o.clone());
                };
                let rel = o.strip_prefix(w).ok()?;
                let mut parts = rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
                let (drive, dir, user) = (parts.next()?, parts.next()?, parts.next());
                let to = match (drive.as_str(), dir.as_str(), user) {
                    ("drive_c", "users", Some(u)) if u != "public" => {
                        let u = rel.components().nth(2)?.as_os_str().to_string_lossy().into_owned();
                        self.in_user(p, &find::user_dirs(p), Some(&u), &rel.components().skip(3).collect::<PathBuf>())
                            .ok()?
                    }
                    ("drive_c", "users" | "programdata" | "windows", _) => p.join(rel),
                    _ => Some(p.join(rel)).filter(|t| walk::kind_of(t) != Kind::Missing)?,
                };
                Some(to)
            })
            .collect()
    }
}

/// The Windows folder `tail` (below a user's folder) starts with: its names (today's first), and
/// how many parts of `tail` name it.
pub(super) fn shell_of(tail: &Path) -> Option<(Vec<&'static [&'static str]>, usize)> {
    let parts: Vec<String> = tail.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    SHELL.iter().find_map(|(new, old)| {
        let used = [new, old].into_iter().find(|n| starts_ci(&parts, n))?.len();
        Some((vec![*new, *old], used))
    })
}

#[cfg(test)]
mod tests {
    use super::super::archive::FileRec;
    use super::*;
    use std::fs;

    fn index(path: &Path, portable: &str) -> Index {
        Index {
            roots: vec![RootRec {
                path: path.to_string_lossy().into_owned(),
                portable: portable.into(),
                ..Default::default()
            }],
            files: vec![FileRec { root: 0, rel: "slot.sav".into(), ..Default::default() }],
            ..Default::default()
        }
    }

    fn user(prefix: &Path) -> PathBuf {
        let d = prefix.join("drive_c/users/player/AppData/Roaming/Valley");
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A game whose .exe is right in the old prefix's drive: that drive isn't "beside the program"
    /// for its users' folders.
    /// A place counts as written last only when its files say so clearly, and nothing came to the other since.
    #[test]
    fn the_place_written_last_has_to_be_clear() {
        assert_eq!(clearly_last(&[(100, 100), (900, 900)]), Some(1));
        assert_eq!(clearly_last(&[(900, 900), (100, 100)]), Some(0));
        assert_eq!(clearly_last(&[(900, 900), (880, 880)]), None);
        // An older save was put back in the first one.
        assert_eq!(clearly_last(&[(100, 5_000), (900, 900)]), None);
        assert_eq!(clearly_last(&[(100, 950), (900, 900)]), Some(1));
        assert_eq!(clearly_last(&[(100, 100), (900, 900), (890, 890)]), None);
    }

    #[test]
    fn a_program_right_in_drive_c_does_not_hold_on_to_the_old_prefix() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (old, new) = (home.join("old"), home.join("new"));
        let (from, to) = (user(&old), user(&new));
        let env = Env { home, ..Default::default() };
        let g = GameInfo {
            lutris_id: Some("1".into()),
            prefix_games: 1,
            launch_prefix: Some(new),
            bases: vec![old.join("drive_c")],
            ..Default::default()
        };
        let roots = aim(&g, &env, None, &index(&from, "<prefix>/drive_c/users/player/AppData/Roaming/Valley")).roots;
        assert_eq!(roots.unwrap()[0].path, to.to_string_lossy());
    }

    /// Backed up when the prefix wasn't known, by the install folder that holds it: followed too.
    #[test]
    fn an_install_folder_holding_the_prefix_is_followed_to_the_new_one() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (install, new) = (home.join("game"), home.join("new"));
        let (from, to) = (user(&install), user(&new));
        let env = Env { home, ..Default::default() };
        let g = GameInfo { launch_prefix: Some(new), install_dir: Some(install), ..Default::default() };
        let roots = aim(&g, &env, None, &index(&from, "<base>/drive_c/users/player/AppData/Roaming/Valley")).roots;
        assert_eq!(roots.unwrap()[0].path, to.to_string_lossy());
    }

    /// Backed up on a computer where Lutris' folder for the game was more than the game's own: its prefix,
    /// which wasn't known then, or one with its prefix beside the game.
    #[test]
    fn a_folder_that_held_more_than_the_game_is_not_its_install_folder() {
        use super::super::manifest::{Data, Entry, FileEntry};
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let now = home.join("Games/new/drive_c/Games/Valley");
        fs::create_dir_all(&now).unwrap();
        user(&home.join("Games/new"));
        let save = FileEntry { path: "<base>/Save".into(), tags: vec!["save".into()], when: vec![] };
        let entry = Entry { name: "Made-up Valley".into(), files: vec![save], ..Default::default() };
        let m = Manifest::new(Data { games: vec![entry], ..Default::default() });
        let env = Env { home: home.clone(), ..Default::default() };
        let g = GameInfo {
            names: vec!["Made-up Valley".into()],
            lutris_id: Some("1".into()),
            prefix_games: 1,
            launch_prefix: Some(home.join("Games/new")),
            bases: vec![now.clone()],
            ..Default::default()
        };
        for rel in ["drive_c/GOG Games/Valley/Save", "Valley/Save", "Save"] {
            let i = index(&home.join("Games/old").join(rel), &format!("<base>/{rel}"));
            let roots = aim(&g, &env, Some(&m), &i).roots;
            assert_eq!(roots.unwrap()[0].path, now.join("Save").to_string_lossy(), "{rel}");
        }
    }

    /// The player's own folder in some prefix counts whatever the game's prefix is said to be: not
    /// made yet, or another one.
    #[test]
    fn an_own_folder_that_did_not_move_is_taken() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (install, known) = (home.join("game"), home.join("known"));
        let mine = user(&install.join("pfx"));
        user(&known);
        let env = Env { home: home.clone(), ..Default::default() };
        let rel = "pfx/drive_c/users/player/AppData/Roaming/Valley";
        for prefix in [known, home.join("not made")] {
            for portable in [format!("<base>/{rel}"), format!("<home>/game/{rel}")] {
                let g = GameInfo {
                    launch_prefix: Some(prefix.clone()),
                    install_dir: Some(install.clone()),
                    own: vec![mine.clone()],
                    ..Default::default()
                };
                let roots = aim(&g, &env, None, &index(&mine, &portable)).roots;
                assert_eq!(roots.unwrap()[0].path, mine.to_string_lossy(), "{portable}");
            }
        }
    }

    /// Following a refusal's advice works: the folder the player adds is where the saves go, when
    /// only one of theirs can be meant.
    #[test]
    fn an_added_folder_says_where_saves_beside_the_program_go() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (old, new) = (home.join("old"), home.join("new"));
        user(&old);
        user(&new);
        let from = old.join("drive_c/Games/Valley/Saves");
        let (a, b) = (new.join("drive_c/GOG/Valley/Saves"), new.join("drive_c/Other/Saves"));
        for d in [&from, &a, &b] {
            fs::create_dir_all(d).unwrap();
        }
        let env = Env { home, ..Default::default() };
        let of = |own: Vec<PathBuf>| {
            let g = GameInfo { launch_prefix: Some(new.clone()), own, ..Default::default() };
            aim(&g, &env, None, &index(&from, "<prefix>/drive_c/Games/Valley/Saves")).roots
        };
        assert!(matches!(of(vec![]), Err(Error::Unplaced(_))));
        assert_eq!(of(vec![a.clone()]).unwrap()[0].path, a.to_string_lossy());
        assert!(matches!(of(vec![a, b]), Err(Error::Unplaced(_))), "two could be meant");
        // A name says little: not a folder outside the prefix, nor a Windows user's.
        for other in [env.home.join("mods/Valley"), user(&new)] {
            fs::create_dir_all(&other).unwrap();
            assert!(matches!(of(vec![other]), Err(Error::Unplaced(_))));
        }
    }

    /// Which prefix the game uses isn't known: only a folder in one can stand for the old one's.
    #[test]
    fn windows_saves_go_to_no_folder_outside_a_prefix() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (from, to) = (user(&home.join("old")), user(&home.join("new")));
        fs::remove_dir_all(home.join("old")).unwrap();
        let env = Env { home: home.clone(), ..Default::default() };
        let of = |own: &Path| {
            fs::create_dir_all(own).unwrap();
            let g = GameInfo { own: vec![own.to_path_buf()], ..Default::default() };
            aim(&g, &env, None, &index(&from, "<prefix>/drive_c/users/player/AppData/Roaming/Valley")).roots
        };
        for own in [".local/share/Valley", "mods/Valley", "new/drive_c/Valley"] {
            assert!(matches!(of(&home.join(own)), Err(Error::Unplaced(_))), "{own}");
        }
        assert_eq!(of(&to).unwrap()[0].path, to.to_string_lossy());
    }

    /// A folder the player added is never taken for another: not while the prefix isn't there yet
    /// or has no user, not another of Windows' folders, not one with another name.
    #[test]
    fn an_unrelated_own_folder_is_not_taken() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (old, new) = (home.join("old"), home.join("new"));
        let from = user(&old);
        let env = Env { home: home.clone(), ..Default::default() };
        let refused = |own: PathBuf| {
            fs::create_dir_all(&own).unwrap();
            let g = GameInfo { launch_prefix: Some(new.clone()), own: vec![own], ..Default::default() };
            let i = index(&from, "<prefix>/drive_c/users/player/AppData/Roaming/Valley");
            matches!(aim(&g, &env, None, &i).roots, Err(Error::Unplaced(_) | Error::StartFirst(_)))
        };
        let in_old = old.join("drive_c/users/player/AppData/Local/Valley");
        assert!(refused(home.join("ValleyMods")) && refused(home.join("mods/Valley")) && refused(in_old));
        fs::create_dir_all(new.join("drive_c")).unwrap();
        assert!(refused(home.join("mods/Valley")), "no user yet");
        for u in ["player", "steamuser"] {
            fs::create_dir_all(new.join("drive_c/users").join(u)).unwrap();
        }
        assert!(refused(new.join("drive_c/users/steamuser/AppData/Local/Valley")), "two users");
    }

    /// The library's folder for the game became another one, and the player's own folder in the
    /// old one is still there: it is where they say.
    #[test]
    fn an_own_folder_in_the_old_install_folder_stands() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (saves, other) = (home.join("Valley/Saves"), home.join("launcher"));
        let (beside, inside) = (home.join("Valley 2/Saves"), other.join("game/Saves"));
        for d in [&saves, &beside, &inside] {
            fs::create_dir_all(d).unwrap();
        }
        let env = Env { home, ..Default::default() };
        let of = |own: Vec<PathBuf>| {
            let g = GameInfo { install_dir: Some(other.clone()), own, ..Default::default() };
            aim(&g, &env, None, &index(&saves, "<base>/Saves")).roots.map(|r| r[0].path.clone())
        };
        assert_eq!(of(vec![saves.clone()]).unwrap(), saves.to_string_lossy());
        assert_eq!(of(vec![saves.clone(), beside.clone()]).unwrap(), saves.to_string_lossy());
        // Not theirs any more: one in the install folder is where the game saves, no other.
        assert!(matches!(of(vec![beside]), Err(Error::Unplaced(_))));
        assert_eq!(of(vec![inside.clone()]).unwrap(), inside.to_string_lossy());
    }

    /// A folder at home that isn't the game's any more: another of the player's with its name
    /// (`~/.local/share/valley` for `~/.config/valley`) isn't it.
    #[test]
    fn a_home_folder_is_not_swapped_for_another_with_its_name() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let (config, data) = (home.join(".config/valley"), home.join(".local/share/valley"));
        let env = Env { home, ..Default::default() };
        let of = |own: &Path| {
            let g = GameInfo { own: vec![own.to_path_buf()], ..Default::default() };
            aim(&g, &env, None, &index(&config, "<home>/.config/valley")).roots
        };
        assert!(matches!(of(&data), Err(Error::Unplaced(_))));
        assert_eq!(of(&config).unwrap()[0].path, config.to_string_lossy());
    }

    fn env_in(home: &Path) -> Env {
        let (xdg_data, xdg_config) = (home.join(".local/share"), home.join(".config"));
        Env { home: home.to_path_buf(), xdg_data, xdg_config, ..Default::default() }
    }

    /// The list knows "Valley" by these paths.
    fn valley(paths: &[&str]) -> Manifest {
        use super::super::manifest::{Data, Entry, FileEntry};
        let file = |p: &&str| FileEntry { path: p.to_string(), tags: vec!["save".into()], ..Default::default() };
        let entry = Entry { name: "Valley".into(), files: paths.iter().map(file).collect(), ..Default::default() };
        Manifest::new(Data { games: vec![entry], ..Default::default() })
    }

    /// A game known by the folders of its program alone (added to Lutris by hand), which is elsewhere on this
    /// computer: its saves go in its own folder, whether the backup has that folder's name or is from before,
    /// and the old computer's folder is never offered.
    #[test]
    fn saves_in_a_hand_added_games_own_folder_go_where_it_is_now() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let env = env_in(&home);
        let m = valley(&["<base>/saves", "<xdgData>/Valley/saves"]);
        let (old, new) = (home.join("Games/Valley"), home.join("Spiele/Linux/Valley"));
        fs::create_dir_all(new.join("bin")).unwrap();
        let game = |bases: &[&PathBuf]| GameInfo {
            names: vec!["Valley".into()],
            bases: bases.iter().map(|b| b.to_path_buf()).collect(),
            others: Some(Default::default()),
            ..Default::default()
        };
        let from = old.join("saves");
        for portable in ["<base>/saves", "<home>/Games/Valley/saves", ""] {
            // (Its program is in `bin`: the folder above is the game's too.)
            for bases in [vec![&new], vec![&new.join("bin"), &new]] {
                let a = aim(&game(&bases), &env, Some(&m), &index(&from, portable));
                let r = &a.roots.unwrap()[0];
                assert_eq!(
                    (r.path.as_str(), r.portable.as_str()),
                    (new.join("saves").to_str().unwrap(), "<base>/saves")
                );
                assert!(a.offers.is_empty(), "{portable}: {:?}", a.offers);
            }
        }
        // Two folders of that name could be meant: refused, unless only one has saves.
        let two = home.join("Copies/Valley");
        fs::create_dir_all(&two).unwrap();
        for portable in ["<base>/saves", "<home>/Games/Valley/saves"] {
            let a = aim(&game(&[&new, &two]), &env, Some(&m), &index(&from, portable));
            assert!(matches!(a.roots, Err(Error::Unplaced(_))) && a.offers.is_empty(), "{portable}: {:?}", a.offers);
        }
        fs::create_dir_all(two.join("saves")).unwrap();
        fs::write(two.join("saves/slot.sav"), b"x").unwrap();
        let a = aim(&game(&[&new, &two]), &env, Some(&m), &index(&from, "<base>/saves"));
        assert_eq!(a.roots.unwrap()[0].path, two.join("saves").to_string_lossy());
        // Where the game is isn't known here, or the list doesn't have the folder: as before.
        let i = index(&from, "<home>/Games/Valley/saves");
        assert!(aim(&game(&[]), &env, Some(&m), &i).roots.is_err());
        let a = aim(&game(&[&new]), &env, Some(&valley(&["<xdgData>/Valley"])), &i);
        assert!(a.roots.is_err());
        assert_eq!(a.offers.iter().map(|o| &o.at[..]).collect::<Vec<_>>(), [std::slice::from_ref(&from)]);
    }

    /// A backup from before it was noted which folders the player had added: one that nothing here looks in is
    /// asked about, also in the game's own prefix or folder. Those the list names aren't, nor what Lodestar
    /// finds by itself while the list finds nothing.
    #[test]
    fn an_older_backups_added_folder_is_asked_about_in_the_games_own_folders_too() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let env = env_in(&home);
        let (pfx, install) = (home.join("pfx"), home.join("Games/Valley"));
        fs::create_dir_all(&install).unwrap();
        let listed = user(&pfx);
        fs::remove_dir(&listed).unwrap();
        fs::create_dir_all(pfx.join("drive_c/users/player/Documents")).unwrap();
        let g = GameInfo {
            names: vec!["Valley".into()],
            lutris_id: Some("1".into()),
            prefix_games: 1,
            launch_prefix: Some(pfx.clone()),
            install_dir: Some(install),
            others: Some(Default::default()),
            ..Default::default()
        };
        let list = valley(&["<winAppData>/Valley", "<base>/saves"]);
        let by_list = ["<prefix>/drive_c/users/player/AppData/Roaming/Valley", "<base>/saves"];
        let (docs, odd) =
            ("<prefix>/drive_c/users/player/Documents/Odd Place", "<prefix>/drive_c/users/player/Odd Place");
        let at = |p: &str| match p.strip_prefix("<prefix>/") {
            Some(rel) => pfx.join(rel),
            None => home.join("Games/Valley").join(p.strip_prefix("<base>/").unwrap()),
        };
        let asked = |m: Option<&Manifest>, folders: &[&str]| {
            let mut i = Index::default();
            for (n, p) in folders.iter().enumerate() {
                let one = index(&at(p), p);
                i.roots.extend(one.roots);
                i.files.extend(one.files.into_iter().map(|f| FileRec { root: n, ..f }));
            }
            let a = aim(&g, &env, m, &i);
            assert!(a.roots.is_ok(), "{folders:?}: {:?}", a.roots);
            a.offers.into_iter().flat_map(|o| o.at).collect::<Vec<_>>()
        };
        assert!(asked(Some(&list), &by_list).is_empty(), "the list's");
        for p in [odd, "<base>/odd place"] {
            assert_eq!(asked(Some(&list), &[by_list[0], p]), [at(p)]);
            assert_eq!(asked(None, &[p]), [at(p)]);
        }
        assert!(asked(None, &[docs]).is_empty(), "found by itself");
        assert_eq!(asked(Some(&list), &[by_list[0], docs]), [at(docs)], "not beside the list's");
    }

    /// A folder at home is offered, but not one programs are run from.
    #[test]
    fn a_folder_of_the_players_programs_is_not_offered() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let env = Env { programs: vec![home.join("tools/of mine")], ..env_in(&home) };
        let g = GameInfo { others: Some(Default::default()), ..Default::default() };
        let offered =
            |rel: &str| !aim(&g, &env, None, &index(&home.join(rel), &format!("<home>/{rel}"))).offers.is_empty();
        assert!(offered("tools/saves") && offered("Games/Valley/bin/saves"));
        for rel in ["tools/of mine", "tools/of mine/deeper", "go/bin", "Games/Valley/sbin"] {
            assert!(!offered(rel), "{rel}");
        }
    }

    /// Nothing moved: they go back where they were.
    #[test]
    fn a_hand_added_game_that_did_not_move_keeps_its_folder() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let env = env_in(&home);
        let (own, from) = (home.join("Games/Valley"), home.join("Games/Valley/bin/saves"));
        fs::create_dir_all(own.join("bin")).unwrap();
        let g = GameInfo { bases: vec![own.join("bin"), own], names: vec!["Valley".into()], ..Default::default() };
        for portable in ["<base>/bin/saves", "<base>/saves", "<home>/Games/Valley/bin/saves"] {
            let roots = aim(&g, &env, Some(&valley(&["<base>/saves"])), &index(&from, portable)).roots;
            assert_eq!(roots.unwrap()[0].path, from.to_string_lossy(), "{portable}");
        }
    }
}
