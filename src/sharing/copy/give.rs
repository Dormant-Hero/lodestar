//! The side a game is copied from: which files it consists of, and reading them.
//!
//! Only what the library lists for the game leaves this PC, and never a BIOS file, firmware, a key or a licence.
//! The other PC asks for a piece of a file by its place in the list, never by a path.

use super::beneath::Dir;
use super::folder::Unfit;
use super::list::{Entry, MOST_ENTRIES, What, never_named};
use super::{edat, logins};
use crate::emulation::{bios, platforms};
use crate::model::EmuRef;
use crate::scan::emulation::walk::DISC_EXTS;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// A game that may be copied.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub entries: Vec<Entry>,
    /// Where each of them is here.
    pub(in crate::sharing) at: Vec<PathBuf>,
    /// What starts it.
    pub main: String,
    /// The names of files that stay here.
    pub left: Vec<String>,
    /// … of a PC game, where they are in it, and why.
    pub kept: Vec<Kept>,
    /// Files that go, but may be saves.
    pub maybe_saves: Vec<String>,
    /// The processor a PC game's program is made for ([`crate::addgame::made_for`]).
    pub made_for: Option<String>,
    /// It is started with options here. They aren't told: a password may be among them.
    pub options: bool,
    /// A PC game's folder: its files are only opened in there.
    pub(in crate::sharing) base: Option<PathBuf>,
}

/// A file or folder of a PC game that stays here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// From the game's folder on, that included.
    pub path: String,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// It may hold a login.
    Login,
    /// A save: those go another way.
    Save,
    /// A console's key, licence or BIOS file.
    Private,
    /// A mod's that Lodestar put there, changed since: the other PC gets the game without it.
    Mod,
    /// It leads out of the game's folder, or another drive begins there.
    Elsewhere,
    /// It can't be read.
    Unread,
    /// (Its name, what it is; or what a newer Lodestar says.)
    #[serde(other)]
    Other,
}

/// Why a game can't be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cant {
    /// Its file isn't there (now).
    Gone,
    /// What starts it is one of those that never leave.
    Private,
    TooMany,
    /// (A name that isn't text.)
    Name,
    /// It is installed in an emulator, for that PC and its account.
    Installed,
    /// A PC game whose folder isn't to be copied.
    Unfit(Unfit),
    /// Java runs it.
    Java,
    /// Another program runs it, which isn't a part of the game.
    Another,
    /// What Lodestar itself changed in its folder can't be told.
    Failed,
}

/// BIOS files, firmware, keys and licences: by the name, or by what is in it. `path`: its place in the game.
fn never(p: &Path, path: &str) -> bool {
    let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return true };
    never_named(&name)
        || (edat::is_one(path) && !open(p).is_ok_and(|f| is_data(&f, path)))
        || bios::identify_file(p).is_some()
}

/// (Not a pipe that took its place: opening one could wait for ever.)
fn open(p: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(p)
}

/// Whether the `.edat` file `f` may go. One that can't be read may not.
pub(super) fn is_data(f: &File, path: &str) -> bool {
    let (mut head, mut n) = ([0; edat::HEAD], 0);
    while n < head.len() {
        match f.read_at(&mut head[n..], n as u64) {
            Ok(0) => break,
            Ok(more) => n += more,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    edat::is_data(path, &head[..n])
}

pub(super) fn time(m: &Metadata) -> i64 {
    m.mtime().saturating_mul(1_000_000_000).saturating_add(m.mtime_nsec())
}

/// Folders emulators install games in: what is there belongs to that PC and its account.
pub(super) const INSTALLED: &[&str] = &[
    "dev_hdd0",
    "dev_flash",
    "dev_flash2",
    "dev_flash3",
    "ux0",
    "ur0",
    "vs0",
    "os0",
    "sa0",
    "pd0",
    "nand",
    "mlc01",
    "mlc",
];
/// … and those that hold what never leaves.
const PRIVATE_FOLDERS: &[&str] = &["bios", "firmware", "keys", "licenses", "license", "exdata"];

fn has_folder(path: &Path, names: &[&str]) -> bool {
    path.components().any(|c| c.as_os_str().to_str().is_some_and(|c| names.contains(&c.to_lowercase().as_str())))
}

/// What disc images are made of besides those the scan knows as one.
const PARTS: &[&str] = &["sub", "raw"];
/// … and their sound.
const SOUNDS: &[&str] = &["wav", "mp3", "ogg", "flac", "ape"];
/// Beside a game under its name, and used by the emulators without a word: what a disc's copy protection needs, and
/// patches. (The scan passes over them.)
const WITH: &[&str] = &["sbi", "ips", "ups", "bps", "xdelta", "ppf", "aps"];
const ARCHIVES: &[&str] = &["zip", "7z", "rar", "gz", "bz2", "xz", "zst", "tar", "tgz", "lha", "lzh"];

fn ending(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Whether `p` begins with the title of the game `rom`: its name up to the first tag.
fn has_its_title(p: &Path, rom: &Path) -> bool {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let (name, rom) = (name(p), name(rom));
    let title = rom.split(['(', '[', '.']).next().unwrap_or_default().trim();
    let rest = name.strip_prefix(title).filter(|_| !title.is_empty());
    rest.is_some_and(|r| !r.starts_with(char::is_alphabetic))
}

/// Whether a file like `p` belongs to the game `e`, by its name. (A sheet or playlist could name any.)
fn is_a_games(e: &EmuRef, p: &Path) -> bool {
    let ending = ending(p);
    let ending = ending.as_str();
    let is_arcade = matches!(e.platform.as_str(), "arcade" | "snk_neogeo_aes");
    let is_roms = !ending.is_empty() && self::ending(&e.rom) == ending;
    if ARCHIVES.contains(&ending) {
        // Anything may be in one. (An arcade game needs others beside it, by other names.)
        return has_its_title(p, &e.rom) || (is_arcade && is_roms && p.parent() == e.rom.parent());
    }
    let console = platforms::by_id(&e.platform).is_some_and(|c| c.extensions.contains(&ending));
    // (DOS games are started by one, but so are many other things, with a password in them.)
    ending != "conf"
        && (is_roms || console || [DISC_EXTS, PARTS, SOUNDS, WITH].iter().any(|some| some.contains(&ending)))
}

/// Whether `dir` is a game or an update as a folder, as the scan knows them.
fn is_a_game_folder(dir: &Path) -> bool {
    let names: HashSet<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    let has = |all: &[&str]| all.iter().all(|n| names.contains(*n));
    has(&["eboot.bin", "sce_sys"])
        || has(&["ps3_game"])
        || has(&["param.sfo", "usrdir"])
        || has(&["code", "content", "meta"])
        || has(&["psp_game"])
        || has(&["eboot.pbp"])
        || names.iter().any(|n| n == "title.tmd" || n.starts_with("tmd."))
}

/// Whether only plain names are on this way, none of them with a dot in front. (The scan passes over those, and a
/// folder of games may be the home folder itself.)
fn shown(way: &Path) -> bool {
    let plain = |c: Component| matches!(c, Component::Normal(n) if !n.as_encoded_bytes().starts_with(b"."));
    way.components().next().is_some() && way.components().all(plain)
}

/// Where the files of one game may be, links followed.
struct Roots {
    /// The folder of the game itself: discs beside it are often in a folder that doesn't show.
    its: Option<PathBuf>,
    /// The folders its console's games are in.
    consoles: Vec<PathBuf>,
    /// Folders with games of any console: only what is in a folder with its console's name.
    mixed: Vec<PathBuf>,
    /// All folders of games.
    all: Vec<PathBuf>,
}

impl Roots {
    fn of(e: &EmuRef, console: &Path, all: &[(PathBuf, String)]) -> Roots {
        let real = |p: &Path| p.canonicalize().ok().filter(|p| p.parent().is_some());
        // (The scan found the game itself by walking there, so the folders on the way are theirs, by whatever links.)
        let way = e.rom.ancestors().skip(1).take_while(|a| *a != console && a.starts_with(console));
        let of = |platform: &str| -> Vec<PathBuf> {
            all.iter().filter(|(_, its)| its == platform).filter_map(|(dir, _)| real(dir)).collect()
        };
        let mut consoles: Vec<PathBuf> =
            Some(console).into_iter().chain(e.rom.parent()).chain(way).filter_map(real).collect();
        if !e.platform.is_empty() {
            consoles.extend(of(&e.platform));
        }
        let home = dirs::home_dir().and_then(|h| h.canonicalize().ok());
        Roots {
            // (Not where that is the home folder or above it, with everything else in it that doesn't show.)
            its: e.rom.parent().and_then(real).filter(|r| home.is_none_or(|h| !h.starts_with(r))),
            all: consoles.iter().cloned().chain(all.iter().filter_map(|(dir, _)| real(dir))).collect(),
            consoles,
            mixed: of(""),
        }
    }

    fn is_beside(&self, p: &Path) -> bool {
        let real = p.canonicalize();
        self.its.as_ref().is_some_and(|its| p.starts_with(its) || real.is_ok_and(|p| p.starts_with(its)))
    }

    /// Whether `p` is in one of them. `below`: its way from the console's folder, if it is there. The library also
    /// lists what a playlist or a sheet names, and such a file may have come from anywhere: it could name any file of
    /// this PC.
    fn have(&self, e: &EmuRef, p: &Path, below: Option<&Path>) -> bool {
        // (By whatever links: the player put those there, as none is ever copied.)
        if below.is_some_and(shown) {
            return true;
        }
        let named = |dir: &OsStr| platforms::by_folder_name(&dir.to_string_lossy()).is_some_and(|c| c.id == e.platform);
        let in_its_own = |root: &PathBuf, p: &Path| {
            p.strip_prefix(root).is_ok_and(|way| {
                let folders = way.parent().into_iter().flat_map(Path::iter).chain(root.file_name());
                shown(way) && folders.into_iter().any(named)
            })
        };
        let inside = |p: &Path| {
            self.its.as_ref().is_some_and(|r| p != r && p.starts_with(r))
                || self.consoles.iter().any(|r| p.strip_prefix(r).is_ok_and(shown))
                || self.mixed.iter().any(|r| in_its_own(r, p))
        };
        p.canonicalize().is_ok_and(|p| inside(&p))
            // (It may itself be a link to another drive.)
            || std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink())
                && p.parent().and_then(|d| d.canonicalize().ok()).is_some_and(|d| inside(&d.join("x")))
    }

    /// Whether `p` is in a folder for what never leaves, also behind a link.
    fn in_a_private_one(&self, p: &Path, console: &Path, below: Option<&Path>) -> bool {
        // (As the player keeps their games: only what is below their folders counts, where it is in one.)
        let seen = |p: &Path| {
            if let Ok(way) = p.strip_prefix(console) {
                return has_folder(way, PRIVATE_FOLDERS);
            }
            let mut ways = self.all.iter().filter_map(|r| p.strip_prefix(r).ok()).peekable();
            if ways.peek().is_none() {
                has_folder(p, PRIVATE_FOLDERS)
            } else {
                ways.any(|w| has_folder(w, PRIVATE_FOLDERS))
            }
        };
        let dir = p.parent().and_then(|d| d.canonicalize().ok());
        below.is_some_and(|w| has_folder(w, PRIVATE_FOLDERS))
            || dir.is_some_and(|d| seen(&d))
            || p.canonicalize().is_ok_and(|p| seen(&p))
    }
}

impl Given {
    /// An emulated game. `console`: the folder its console's games are in. `all`: the folders of all games, each with
    /// the console it is for ("": for any).
    /// (Reads files to know a BIOS: not on the app's own thread.)
    pub fn rom(e: &EmuRef, console: &Path, all: &[(PathBuf, String)]) -> Result<Given, Cant> {
        let real = std::fs::canonicalize(console).ok();
        // As it lies in the console's folder, so that sheets and lists find their files; else beside the others.
        let below = |p: &Path| {
            let r = p.strip_prefix(console).ok().or_else(|| p.strip_prefix(real.as_ref()?).ok());
            r.filter(|r| !r.as_os_str().is_empty()).map(Path::to_path_buf)
        };
        let place = |p: &Path| -> Option<String> {
            Some(below(p).or_else(|| p.file_name().map(PathBuf::from))?.to_str()?.to_string())
        };
        let installed =
            |p: &Path| has_folder(p, INSTALLED) || p.canonicalize().is_ok_and(|p| has_folder(&p, INSTALLED));
        if installed(&e.rom) {
            return Err(Cant::Installed);
        }
        let mut given = Given { main: place(&e.rom).ok_or(Cant::Name)?, ..Default::default() };
        let roots = Roots::of(e, console, all);
        let real_console = real.clone().unwrap_or_else(|| console.to_path_buf());
        let with = |p: &PathBuf| {
            let there = |ending: &&str| [p.with_extension(ending), p.with_extension(ending.to_uppercase())];
            WITH.iter().flat_map(there).filter(|p| p.is_file()).collect::<Vec<_>>()
        };
        let with: Vec<PathBuf> = [&e.rom].into_iter().chain(&e.files).flat_map(with).collect();
        let (mut seen, mut names) = (HashSet::new(), HashSet::new());
        for p in [&e.rom].into_iter().chain(&e.files).chain(&e.updates).chain(&e.dlc).chain(&with) {
            if !seen.insert(p) {
                continue;
            }
            // An update or DLC may be a folder, but its playlist's files are listed with it: only one that looks like a
            // game's. Of the other files only what games of that console consist of.
            let folder = || (e.updates.contains(p) || e.dlc.contains(p)) && is_a_game_folder(p);
            let way = below(p);
            let way = way.as_deref();
            let odd = if *p == e.rom {
                // (That is the game, wherever it is.)
                way.is_some_and(|w| has_folder(w, PRIVATE_FOLDERS))
            } else {
                !(if p.is_dir() { folder() } else { is_a_games(e, p) })
                    || !roots.have(e, p, way)
                    || (SOUNDS.contains(&ending(p).as_str()) && !roots.is_beside(p))
                    || roots.in_a_private_one(p, &real_console, way)
                    || installed(p)
            };
            match place(p) {
                // (A second copy of the game elsewhere has the same names.)
                Some(path) if !odd && names.insert(path.to_lowercase()) => given.add(p, path)?,
                _ => given.leave(p),
            }
        }
        let main = given.main.as_str();
        let starts = |e: &Entry| e.path == main || e.path.strip_prefix(main).is_some_and(|r| r.starts_with('/'));
        if given.entries.iter().any(starts) {
            Ok(given)
        } else if e.rom.exists() {
            Err(Cant::Private)
        } else {
            Err(Cant::Gone)
        }
    }

    /// Whether it is a PC game, not an emulated one.
    pub fn is_pc(&self) -> bool {
        self.base.is_some()
    }

    /// A PC game's file is only opened in its folder, by no link that took a folder's place.
    fn open(&self, at: &Path) -> io::Result<File> {
        match self.base.as_ref().and_then(|b| Some((b, at.strip_prefix(b).ok()?))) {
            Some((base, way)) => Dir::open(base)?.read(way),
            None => open(at),
        }
    }

    fn leave(&mut self, p: &Path) {
        self.left.push(p.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }

    /// One of the game's files, or a folder with all that is in it.
    fn add(&mut self, p: &Path, path: String) -> Result<(), Cant> {
        // (The library's own files may be links to another drive.)
        let Ok(m) = std::fs::metadata(p) else {
            self.leave(p);
            return Ok(());
        };
        if m.is_dir() {
            return self.add_folder(p, path);
        }
        self.add_file(p, path, &m)
    }

    pub(super) fn push(&mut self, at: PathBuf, entry: Entry) -> Result<(), Cant> {
        if self.entries.len() == MOST_ENTRIES {
            return Err(Cant::TooMany);
        }
        self.entries.push(entry);
        self.at.push(at);
        Ok(())
    }

    fn add_file(&mut self, p: &Path, path: String, m: &Metadata) -> Result<(), Cant> {
        if !m.is_file() || never(p, &path) {
            self.leave(p);
            return Ok(());
        }
        // (An emulated game is never a program.)
        let what = What::File { size: m.len(), time: time(m), program: false };
        self.push(p.to_path_buf(), Entry { path, what })
    }

    fn add_folder(&mut self, top: &Path, path: String) -> Result<(), Cant> {
        let mut left = vec![(top.to_path_buf(), path)];
        while let Some((dir, path)) = left.pop() {
            let mut all: Vec<_> = match std::fs::read_dir(&dir) {
                Ok(d) => d.flatten().map(|e| e.path()).collect(),
                Err(_) => {
                    self.leave(&dir);
                    continue;
                }
            };
            all.sort();
            if all.is_empty() {
                self.push(dir, Entry { path, what: What::Folder })?;
                continue;
            }
            for p in all {
                let name = p.file_name().and_then(|n| n.to_str());
                match (std::fs::symlink_metadata(&p), name) {
                    (Ok(m), Some(name)) if m.is_dir() => left.push((p.clone(), format!("{path}/{name}"))),
                    (Ok(m), Some(name)) => self.add_file(&p, format!("{path}/{name}"), &m)?,
                    _ => self.leave(&p),
                }
            }
        }
        Ok(())
    }
}

/// Why a piece isn't there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPiece {
    /// The file isn't the one of the list any more.
    Changed,
    /// It isn't one of the list.
    Odd,
}

/// Reads the pieces of a game that are asked for.
pub struct Reader {
    given: Arc<Given>,
    open: Option<(usize, File)>,
}

impl Reader {
    pub fn new(given: Arc<Given>) -> Reader {
        Reader { given, open: None }
    }

    pub fn given(&self) -> Arc<Given> {
        self.given.clone()
    }

    /// `size` bytes of a file, from `from` on.
    pub fn read(&mut self, file: usize, from: u64, size: usize) -> Result<Vec<u8>, NoPiece> {
        let (Some(e), Some(at)) = (self.given.entries.get(file), self.given.at.get(file)) else {
            return Err(NoPiece::Odd);
        };
        let What::File { size: whole, time: when, .. } = e.what else { return Err(NoPiece::Odd) };
        if size == 0 || from.checked_add(size as u64).is_none_or(|end| end > whole) {
            return Err(NoPiece::Odd);
        }
        if self.open.as_ref().is_none_or(|(n, _)| *n != file) {
            let opened = self.given.open(at).map_err(|_| NoPiece::Changed)?;
            // (It may be another file by now, though it looks the same: the next list leaves it out.)
            if edat::is_one(&e.path) && !is_data(&opened, &e.path) {
                return Err(NoPiece::Changed);
            }
            if self.given.base.is_some()
                && logins::is_read(&e.path, whole)
                && logins::holds_one(&opened, whole, logins::has_texts(&e.path)).unwrap_or(true)
            {
                return Err(NoPiece::Changed);
            }
            self.open = Some((file, opened));
        }
        let read = |f: &File| -> io::Result<Option<Vec<u8>>> {
            let same = || f.metadata().map(|m| m.is_file() && (m.len(), time(&m)) == (whole, when));
            if !same()? {
                return Ok(None);
            }
            let mut buf = vec![0; size];
            f.read_exact_at(&mut buf, from)?;
            // (Written to while it was read.)
            Ok(same()?.then_some(buf))
        };
        let there = self.open.as_ref().and_then(|(_, f)| read(f).ok().flatten());
        if there.is_none() {
            self.open = None;
        }
        there.ok_or(NoPiece::Changed)
    }
}

#[cfg(test)]
pub(in crate::sharing) mod tests {
    use super::super::edat::tests::made_up;
    use super::super::list::List;
    use super::*;

    /// Files below a folder of their own; what each holds is its path.
    pub fn roms(files: &[&str]) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        for f in files {
            let p = t.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f).unwrap();
        }
        t
    }

    pub fn game(t: &Path, rom: &str, files: &[&str]) -> EmuRef {
        EmuRef { rom: t.join(rom), files: files.iter().map(|f| t.join(f)).collect(), ..Default::default() }
    }

    fn paths(g: &Given) -> Vec<&str> {
        g.entries.iter().map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn the_files_of_a_game_are_told_as_they_lie() {
        let t = roms(&["psx/RPG/Quest/q.cue", "psx/RPG/Quest/1.bin", "psx/other.bin", "elsewhere/up.bin"]);
        let mut e = game(t.path(), "psx/RPG/Quest/q.cue", &["psx/RPG/Quest/1.bin", "elsewhere/up.bin"]);
        e.platform = "sony_playstation".into();
        let any = |dir: &str| [(t.path().join(dir), e.platform.clone())];
        e.updates = vec![t.path().join("elsewhere/up.bin"), t.path().join("gone.bin")];
        let g = Given::rom(&e, &t.path().join("psx"), &any("elsewhere")).unwrap();
        assert_eq!(paths(&g), ["RPG/Quest/q.cue", "RPG/Quest/1.bin", "up.bin"]);
        assert_eq!((g.main.as_str(), g.left.as_slice()), ("RPG/Quest/q.cue", ["gone.bin".to_string()].as_slice()));
        assert!(List::check(g.entries).is_ok());
        std::fs::remove_file(&e.rom).unwrap();
        assert_eq!(Given::rom(&e, &t.path().join("psx"), &any("elsewhere")), Err(Cant::Gone));
    }

    #[test]
    fn a_game_that_is_a_folder_is_told_whole() {
        let t = roms(&["Quest/PS3_GAME/a.bin", "Quest/PS3_GAME/deep/b.bin", "Quest/PS3_UPDATE/PS3UPDAT.PUP", "secret"]);
        std::fs::create_dir(t.path().join("Quest/empty")).unwrap();
        std::os::unix::fs::symlink(t.path().join("secret"), t.path().join("Quest/link")).unwrap();
        std::os::unix::fs::symlink(t.path(), t.path().join("Quest/round")).unwrap();
        let mut g = Given::rom(&game(t.path(), "Quest", &[]), t.path(), &[]).unwrap();
        g.entries.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(paths(&g), ["Quest/PS3_GAME/a.bin", "Quest/PS3_GAME/deep/b.bin", "Quest/empty"]);
        assert_eq!(g.main, "Quest");
        g.left.sort();
        assert_eq!(g.left, ["PS3UPDAT.PUP", "link", "round"]);
    }

    /// Whatever the library took for a part of the game.
    #[test]
    fn keys_licences_and_bios_files_stay_here() {
        let private = [
            "prod.keys",
            "Title.KEYS",
            "game.rap",
            "x.rif",
            "act.dat",
            "boot9.bin",
            "neogeo.zip",
            "title.tik",
            "disc.dkey",
            "work.bin",
        ];
        let all: Vec<&str> = private.iter().copied().chain(["game.nsp", "update.nsp"]).collect();
        let t = roms(&all);
        let g = Given::rom(&game(t.path(), "game.nsp", &all), t.path(), &[]).unwrap();
        assert_eq!(paths(&g), ["game.nsp", "update.nsp"]);
        assert_eq!(g.left, private);
        assert_eq!(Given::rom(&game(t.path(), "neogeo.zip", &[]), t.path(), &[]), Err(Cant::Private));
        assert!(private.iter().all(|n| never_named(&n.to_lowercase())));
        assert!(!["game.nsp", "game.ini", "video.cfg", "keys"].iter().any(|n| never_named(n)));
    }

    /// A PS3 game's `.edat` files: by what is in them, when the list is made and once more when they are read.
    #[test]
    fn an_edat_goes_unless_it_needs_a_licence() {
        let t = roms(&["Q/PS3_GAME/USRDIR/EBOOT.BIN", "Q/PS3_GAME/USRDIR/plain.edat", "Q/a.rap", "Q/tiny.edat"]);
        let put = |f: &str, b: &[u8]| std::fs::write(t.path().join("Q").join(f), b).unwrap();
        let (free, licensed) = (made_up(3, "XX0000"), made_up(2, "XX0000"));
        put("free.EDAT", &free);
        put("licensed.edat", &licensed);
        put("program.edat", &[b"SCE\0", &[0; 200][..]].concat());
        put("tiny.edat", b"NPD\0");
        // (Whatever is in it.)
        put("a.rap", &free);
        let given = || Given::rom(&game(t.path(), "Q", &[]), t.path(), &[]).unwrap();
        let g = given();
        let free_one = g.entries.iter().position(|e| e.path == "Q/free.EDAT").unwrap();
        assert!(paths(&g).contains(&"Q/PS3_GAME/USRDIR/plain.edat"));
        assert_eq!(g.entries.len(), 3);
        assert_eq!(g.left, ["a.rap", "licensed.edat", "program.edat", "tiny.edat"]);
        assert_eq!(super::super::list::only_a_rom(&g.entries), Ok(()));
        // Another one in its place, with the same size and time.
        let at = t.path().join("Q/free.EDAT");
        let then = std::fs::metadata(&at).unwrap().modified().unwrap();
        let g = Arc::new(g);
        assert_eq!(Reader::new(g.clone()).read(free_one, 0, free.len()).unwrap(), free);
        put("free.EDAT", &licensed);
        File::options().write(true).open(&at).unwrap().set_modified(then).unwrap();
        assert_eq!(Reader::new(g).read(free_one, 0, free.len()), Err(NoPiece::Changed));
        assert!(given().left.contains(&"free.EDAT".to_string()));
    }

    /// A playlist can name any file: only those in the folders of the player's games go.
    #[test]
    fn what_a_playlist_names_elsewhere_stays_here() {
        let all = [
            "home/.ssh/id",
            "home/roms/psx/q.m3u",
            "home/roms/psx/q.chd",
            "home/roms/psx/sub/r.chd",
            "home/other/x.chd",
            "home/roms/gba/g.cue",
            "home/roms/psx/bios/b.chd",
            "big/linked.chd",
        ];
        let t = roms(&all);
        let home = t.path().join("home");
        let (psx, gba) = (home.join("roms/psx"), home.join("roms/gba"));
        std::os::unix::fs::symlink(t.path().join("big/linked.chd"), psx.join("linked.chd")).unwrap();
        std::os::unix::fs::symlink(&home, psx.join("way")).unwrap();
        let named = [
            "home/roms/psx/q.chd",
            "home/roms/psx/linked.chd",
            "home/roms/gba/g.cue",
            "home/.ssh/id",
            "home/.ssh",
            "home/roms/psx/way/.ssh/id",
            "home/roms/psx/way/.ssh",
            "home/roms/psx/sub",
            "home/roms/psx",
            "home",
            "home/other/x.chd",
            "home/roms/psx/bios/b.chd",
        ];
        let mut e = game(t.path(), "home/roms/psx/q.m3u", &named);
        e.platform = "sony_playstation".into();
        for (its, more) in [("nintendo_gba", 0), ("", 0), ("sony_playstation", 1)] {
            let g = Given::rom(&e, &psx, &[(gba.clone(), its.into())]).unwrap();
            assert_eq!(paths(&g), ["q.m3u", "q.chd", "linked.chd", "g.cue"][..3 + more]);
            assert_eq!(g.left.len(), named.len() - 2 - more);
        }
    }

    /// A whole drive can be a folder of games. Nothing else on it goes, whatever a playlist or an add-on's names.
    #[test]
    fn a_wide_folder_gives_only_what_games_consist_of() {
        let all = [
            "Data/ps3/Quest.m3u",
            "Data/ps3/Quest.chd",
            "Data/ps3/Quest [Update].m3u",
            "Data/ps3/Patch/PS3_GAME/PARAM.SFO",
            "Data/ps3/Patch/USRDIR/any.cfg",
            "Data/Documents/tax.pdf",
            "Data/Documents/.hidden",
            "Data/emulator/retroarch.cfg",
            "Data/bios/custom.bin",
            "Data/notes",
        ];
        let t = roms(&all);
        let (data, ps3) = (t.path().join("Data"), t.path().join("Data/ps3"));
        let mut e = game(&ps3, "Quest.m3u", &["Quest.chd", "Quest [Update].m3u", "Patch"]);
        let named =
            ["Documents", "Documents/tax.pdf", "emulator/retroarch.cfg", "bios/custom.bin", "notes", "ps3", "."];
        e.files.extend(named.map(|n| data.join(n)));
        (e.updates, e.dlc) = (e.files.clone(), vec![data.join("emulator")]);
        e.platform = "sony_playstation3".into();
        for wide in [vec![], vec![(data.clone(), String::new())]] {
            let g = Given::rom(&e, &ps3, &wide).unwrap();
            let its =
                ["Quest.m3u", "Quest.chd", "Quest [Update].m3u", "Patch/PS3_GAME/PARAM.SFO", "Patch/USRDIR/any.cfg"];
            let (mut there, mut its) = (paths(&g), its);
            there.sort_unstable();
            its.sort_unstable();
            assert_eq!(there, its);
            assert_eq!(g.left.len(), named.len() + 1);
        }
    }

    /// The endings of games are also those of other things: only in its console's own folders, and what anything can be
    /// in only by the game's name.
    #[test]
    fn a_wide_folder_gives_nothing_that_only_looks_like_a_game() {
        let its = ["dos/Quest.m3u", "dos/Quest1.zip", "dos/sub/Quest (Disk 2).zip", "dos/Quest.img"];
        let more = ["old/MS-DOS games/Quest (Disk 3).img", "dos/track.wav"];
        let others = [
            "vpn/wg0.conf",
            "dos/wg1.conf",
            "Backups/home.zip",
            "dos/mail.zip",
            "dos/Quests of others.zip",
            "phone.img",
            "Recordings/talk.wav",
            "dos/sub/talk.wav",
            "gba/other.img",
        ];
        let all: Vec<&str> = its.into_iter().chain(more).chain(others).collect();
        let t = roms(&all);
        // (The game is in a folder of its own there, so what is beside that isn't its.)
        let mut e = game(t.path(), all[0], &all[1..]);
        e.platform = "pc_dos".into();
        let g = Given::rom(&e, &t.path().join("dos"), &[(t.path().into(), String::new())]).unwrap();
        let sound = "dos/sub/talk.wav";
        let left: Vec<&str> = others.iter().filter(|o| **o != sound).map(|o| o.rsplit('/').next().unwrap()).collect();
        assert_eq!(g.left, left, "{:?}", paths(&g));
        assert_eq!(g.entries.len(), its.len() + more.len() + 1);
    }

    /// An arcade game needs others, by other names, in the same folder.
    #[test]
    fn archives_beside_an_archive_go_too() {
        let t = roms(&["arcade/pacman.zip", "arcade/puckman.zip", "arcade/x/home.zip"]);
        let arcade = t.path().join("arcade");
        let mut e = game(&arcade, "pacman.zip", &["puckman.zip", "x/home.zip"]);
        assert_eq!(paths(&Given::rom(&e, &arcade, &[]).unwrap()), ["pacman.zip"], "of another console");
        e.platform = "arcade".into();
        let g = Given::rom(&e, &arcade, &[]).unwrap();
        assert_eq!((paths(&g), g.left.len()), (vec!["pacman.zip", "puckman.zip"], 1));
    }

    /// The player keeps a game, an update and a disc on another drive, and links to their folders.
    #[test]
    fn linked_folders_of_a_game_go_whole() {
        let t = roms(&[
            "big/Quest/PS3_GAME/PARAM.SFO",
            "big/up/PS3_GAME/PARAM.SFO",
            "big/discs/2.chd",
            "bios/custom.chd",
            "roms/ps3/x",
        ]);
        let ps3 = t.path().join("roms/ps3");
        for (from, to) in [("big/Quest", "Quest"), ("big/up", "up"), ("big/discs", "discs"), ("bios", "b")] {
            std::os::unix::fs::symlink(t.path().join(from), ps3.join(to)).unwrap();
        }
        let mut e = game(&ps3, "Quest", &["up", "discs/2.chd", "b/custom.chd"]);
        e.updates = vec![ps3.join("up")];
        let g = Given::rom(&e, &ps3, &[]).unwrap();
        assert_eq!(paths(&g), ["Quest/PS3_GAME/PARAM.SFO", "up/PS3_GAME/PARAM.SFO", "discs/2.chd"]);
        assert_eq!(g.left, ["custom.chd"], "a link doesn't open a private folder");
    }

    /// Emulators use them without a word, so the game would be another one there.
    #[test]
    fn patches_beside_a_game_go_too() {
        let t = roms(&["q.cue", "q.bin", "q.sbi", "q.PPF", "other.sbi"]);
        let g = Given::rom(&game(t.path(), "q.cue", &["q.bin"]), t.path(), &[]).unwrap();
        assert_eq!((paths(&g), g.left.len()), (vec!["q.cue", "q.bin", "q.sbi", "q.PPF"], 0));
    }

    /// Discs that don't show in lists, and those beside the first one below a folder that is a link.
    #[test]
    fn discs_in_other_folders_of_the_game_go_too() {
        let t = roms(&[
            "roms/psx/.discs/1.chd",
            "roms/psx/q.m3u",
            "big/Quest (Disc 1)/1.cue",
            "big/Quest (Disc 2)/2.cue",
            "big/.config/x.cue",
        ]);
        let psx = t.path().join("roms/psx");
        let g = Given::rom(&game(&psx, "q.m3u", &[".discs/1.chd"]), &psx, &[]).unwrap();
        assert_eq!(paths(&g), ["q.m3u", ".discs/1.chd"]);
        std::os::unix::fs::symlink(t.path().join("big"), psx.join("Big")).unwrap();
        let e = game(&psx, "Big/Quest (Disc 1)/1.cue", &["Big/Quest (Disc 2)/2.cue", "Big/.config/x.cue"]);
        let g = Given::rom(&e, &psx, &[]).unwrap();
        assert_eq!(paths(&g), ["Big/Quest (Disc 1)/1.cue", "Big/Quest (Disc 2)/2.cue"]);
    }

    #[test]
    fn a_bios_by_another_name_stays_here() {
        let t = roms(&["q.sfc"]);
        std::fs::write(t.path().join("disc.bin"), "lodestar fake ps1 bios").unwrap();
        assert!(!never_named("disc.bin"));
        let g = Given::rom(&game(t.path(), "q.sfc", &["disc.bin"]), t.path(), &[]).unwrap();
        assert_eq!((paths(&g), g.left.as_slice()), (vec!["q.sfc"], ["disc.bin".to_string()].as_slice()));
    }

    #[test]
    fn a_second_copy_elsewhere_isnt_given_twice() {
        let t = roms(&["a/q.sfc", "b/q.sfc"]);
        let mut e = game(t.path(), "a/q.sfc", &["b/q.sfc"]);
        e.platform = "nintendo_snes".into();
        let g = Given::rom(&e, &t.path().join("a"), &[(t.path().join("b"), e.platform.clone())]).unwrap();
        assert_eq!((paths(&g), g.left.len()), (vec!["q.sfc"], 1));
        assert!(List::check(g.entries).is_ok());
    }

    #[test]
    fn what_an_emulator_installed_isnt_given() {
        let t = roms(&["rpcs3/dev_hdd0/game/Q/a.bin"]);
        let e = game(t.path(), "rpcs3/dev_hdd0/game/Q", &[]);
        assert_eq!(Given::rom(&e, &t.path().join("rpcs3/dev_hdd0/game"), &[]), Err(Cant::Installed));
        // … nor by a link.
        std::os::unix::fs::symlink(t.path().join("rpcs3/dev_hdd0/game"), t.path().join("ps3")).unwrap();
        assert_eq!(Given::rom(&game(t.path(), "ps3/Q", &[]), &t.path().join("ps3"), &[]), Err(Cant::Installed));
    }

    #[test]
    fn only_pieces_of_the_list_are_read() {
        let t = roms(&["q.sfc", "secret"]);
        std::fs::create_dir(t.path().join("folder")).unwrap();
        let given = Given::rom(&game(t.path(), "q.sfc", &["folder"]), t.path(), &[]).unwrap();
        let mut r = Reader::new(Arc::new(given));
        assert_eq!(r.read(0, 0, 5).unwrap(), b"q.sfc");
        assert_eq!(r.read(0, 2, 3).unwrap(), b"sfc");
        for (file, from, size) in [(0, 0, 6), (0, 5, 1), (0, u64::MAX, 1), (0, 0, 0), (1, 0, 1), (2, 0, 1)] {
            assert_eq!(r.read(file, from, size), Err(NoPiece::Odd), "{file} {from} {size}");
        }
    }

    #[test]
    fn a_file_that_changed_isnt_read() {
        let t = roms(&["q.sfc"]);
        let (rom, given) =
            (t.path().join("q.sfc"), || Given::rom(&game(t.path(), "q.sfc", &[]), t.path(), &[]).unwrap());
        let mut r = Reader::new(Arc::new(given()));
        r.read(0, 0, 1).unwrap();
        std::fs::write(&rom, "Q.sfc").unwrap();
        File::open(&rom).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        assert_eq!(r.read(0, 0, 1), Err(NoPiece::Changed), "as long as before, at another time");
        let mut r = Reader::new(Arc::new(given()));
        assert_eq!(r.read(0, 0, 1).unwrap(), b"Q");
        std::fs::write(&rom, "Q").unwrap();
        assert_eq!(r.read(0, 0, 1), Err(NoPiece::Changed));
        let mut r = Reader::new(Arc::new(given()));
        std::fs::remove_file(&rom).unwrap();
        assert_eq!(r.read(0, 0, 1), Err(NoPiece::Changed));
    }
}
