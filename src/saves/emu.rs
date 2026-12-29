//! Emulated games' saves. They lie among other games' files, beside ROMs, BIOS files, keys and
//! settings that hold logins, so only known kinds of save file are ever picked up, and every one
//! passes a last check ([`guard`]) before it goes into a backup or comes out of one.

use super::archive::Whole;
use super::walk::{self, Found, Kind, Pattern};
use crate::emulation::detect::InstallKind;
use crate::emulation::registry::{self, Registry};
use crate::emulation::{platforms, roms};
use crate::model::{ActionKind, EmuRef, Game, GameAction, GameId};
use crate::scan::emulation::identify::{disc_number, is_chd, title_id};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub mod added;
mod ares;
mod azahar;
pub mod card;
mod cemu;
pub mod cores;
mod dolphin;
mod duckstation;
mod flycast;
pub mod foldercard;
pub mod gccard;
pub mod guard;
mod mame;
mod mednafen;
mod melonds;
mod mesen;
mod mgba;
mod n64;
mod named;
pub mod pcsx2;
mod ppsspp;
pub mod ps1card;
pub mod ps2card;
pub mod retroarch;
mod rpcs3;
mod ryujinx;
pub mod saver;
mod shadps4;
mod snes9x;
mod supermodel;
pub mod twins;
pub mod users;
mod vita3k;
pub mod whole;
mod yuzu;

use saver::Way;
use whole::NotWhole;

/// An emulated game, as the backup thread needs it (taken on the UI thread, nothing read).
#[derive(Clone, Debug)]
pub struct EmuGame {
    /// With its ROMs and the player's choice of emulator.
    pub game: Arc<Game>,
    /// The emulators found and their settings; None before the first look for them.
    pub reg: Option<Arc<Registry>>,
    /// Every game file of the library. None: not given, and then nothing passes the last check.
    pub roms: Option<Arc<guard::Roms>>,
    /// The library's other games with a game file of the same name, or the same number ([`Alike`]): they may use the
    /// same save. Of a game whose number only its file has, every one that may have the same.
    pub alike: Vec<Arc<Game>>,
}

/// The library's emulated games by the names of their game files, without the endings (lower case), and by number.
pub struct Alike<'a> {
    by_name: HashMap<String, Vec<&'a Game>>,
    /// Those whose saves go by a number, by console, and whether that is only in their file.
    by_console: HashMap<&'a str, Vec<(&'a Game, bool)>>,
    /// Those asked for so far, one copy of each.
    copies: RefCell<HashMap<GameId, Arc<Game>>>,
}

/// The consoles whose emulators name a save after the game's number, whatever its file is called, and whose numbers the
/// library knows. (On others, a changed game keeps the number of the one it is made from.)
const BY_NUMBER: &[&str] = &[
    "sony_psp",
    "sony_vita",
    "sony_playstation3",
    "sony_playstation4",
    "nintendo_3ds",
    "nintendo_switch",
    "nintendo_wii",
    "nintendo_wiiu",
];

/// The names a game's files are saved under, as far as its own files tell, and its number.
fn stems(g: &Game) -> HashSet<String> {
    let stem = |r: roms::Rom| Some(r.path.file_stem()?.to_string_lossy().to_lowercase());
    // (No file's name has a slash in it.)
    let numbered = g.emu.as_ref().filter(|e| BY_NUMBER.contains(&e.platform.as_str()));
    let number = numbered.and_then(|e| {
        let number = e.serial.as_deref()?.trim();
        // (After a disc's code comes who made it, and its saves don't go by that.)
        let code =
            if ["nintendo_wii", "nintendo_wiiu"].contains(&e.platform.as_str()) { number.get(..4) } else { None };
        Some(format!("{}/{}", e.platform, code.unwrap_or(number)))
    });
    roms::list(g).into_iter().filter_map(stem).chain(number.filter(|n| !n.ends_with('/'))).collect()
}

/// The game's saves go by a number the library doesn't have, or knows by the name of the file alone.
fn number_in_file(g: &Game) -> bool {
    g.emu.as_ref().is_some_and(|e| match e.platform.as_str() {
        "sega_dreamcast" => true,
        "sony_psp" => roms::list(g).iter().any(|r| is_chd(&r.path)),
        _ => false,
    })
}

/// The numbers of the game's discs, read from its files where the library doesn't have them.
fn numbers(g: &Game) -> HashSet<String> {
    let Some(e) = &g.emu else { return HashSet::new() };
    let files = || roms::list(g).into_iter().map(|r| r.path).chain(e.files.iter().cloned());
    match e.platform.as_str() {
        "sega_dreamcast" => files().filter_map(|f| title_id::dreamcast(&f)).collect(),
        "sony_psp" => files().filter(|f| is_chd(f)).filter_map(|f| disc_number(&f)).chain(e.serial.clone()).collect(),
        _ => HashSet::new(),
    }
}

impl<'a> Alike<'a> {
    pub fn of(games: &'a [Game]) -> Alike<'a> {
        let mut by_name: HashMap<String, Vec<&Game>> = HashMap::new();
        for g in games.iter().filter(|g| g.emu.is_some()) {
            for s in stems(g) {
                by_name.entry(s).or_default().push(g);
            }
        }
        let mut by_console: HashMap<&str, Vec<_>> = HashMap::new();
        for (g, e) in games.iter().filter_map(|g| Some((g, g.emu.as_ref()?))) {
            if ["sega_dreamcast", "sony_psp"].contains(&e.platform.as_str()) {
                by_console.entry(&e.platform).or_default().push((g, number_in_file(g)));
            }
        }
        Alike { by_name, by_console, copies: Default::default() }
    }

    /// The others named like `g`, or that may have its number, each once. Nothing is read.
    pub fn others(&self, g: &Game) -> Vec<Arc<Game>> {
        let mut seen = HashSet::from([g.id]);
        let all = stems(g).into_iter().filter_map(|s| self.by_name.get(&s)).flatten();
        let its = number_in_file(g);
        let console = g.emu.as_ref().and_then(|e| self.by_console.get(e.platform.as_str())).into_iter().flatten();
        let all = all.chain(console.filter(|(_, theirs)| its || *theirs).map(|(o, _)| o));
        let mut copies = self.copies.borrow_mut();
        let copy = |o: &&Game| copies.entry(o.id).or_insert_with(|| Arc::new((*o).clone())).clone();
        all.filter(|o| seen.insert(o.id)).map(copy).collect()
    }
}

/// Why Lodestar can't tell where a game's emulator keeps its saves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Unplaced {
    /// The emulators weren't looked for yet (just after the start).
    NotLooked,
    /// No emulator starts it here.
    NoEmulator,
    /// Not RetroArch: its name.
    Emulator(String),
    /// A RetroArch core whose save files aren't known: its name.
    Core(String),
    /// The emulator keeps this console's saves in files all its games share.
    Shared(String),
    /// On memory cards, which are backed up as items of their own ([`card`]): the emulator.
    Card(String),
    /// The game's number, which the emulator (its name) names its saves after, isn't known.
    Number(String),
    /// The emulator (its name) has saves, but none under the game's number, and a game may go by another.
    OtherNames(String),
    /// Its emulator (its name) names a save after the game file and something that can't be worked out, and another
    /// game here has a file of the same name ([`Told::or_a_namesakes`]).
    Namesake(String),
    /// It is in an archive, and the emulator (its name) names its save after the file in there, which can't be told.
    Packed(String),
    /// A settings file of the emulator (its name) is there but can't be read, and may name another folder.
    Settings(String),
    /// The profile, or user, the saves are of isn't in the emulator (its name) any more.
    Profile(String),
    /// The emulator (its name) keeps the game's saves in another kind of folder now than then.
    Moved(String),
    /// The emulator (its name) numbers its save folders, and the one these are of isn't the game's now.
    Renumbered(String),
    /// The emulator (its name) has saves that its own list of them doesn't have, and none of the game's in it.
    Unlisted(String),
    /// These are of a folder the emulator (its name) uses only when it was closed while it saved.
    HalfSaved(String),
    /// Saves of the game are of a user the emulator (its name) doesn't know any more, and could bring back.
    LostUser(String),
    /// The emulator's (its name) own list of its saves can't be read, or isn't as it should be.
    Unread(String),
    /// The player's own arguments, launch options, working folder or program may put its saves elsewhere.
    Arguments,
    /// The save folder of the emulator's settings isn't there: its name. RetroArch would use its usual one,
    /// and a save left there from before would pass for the newest.
    Away(String),
}

impl Unplaced {
    /// In plain words.
    pub fn line(&self) -> String {
        match self {
            Unplaced::NotLooked => "Lodestar is still looking for your emulators.".into(),
            Unplaced::NoEmulator => {
                "No emulator for this game was found, so Lodestar can't tell where it saves.".into()
            }
            Unplaced::Emulator(e) => format!("Lodestar can't find saves made in {e} yet."),
            Unplaced::Core(c) => format!("Lodestar doesn't know where RetroArch's {c} core saves yet."),
            Unplaced::Shared(e) => {
                format!(
                    "{e} keeps this console's saves in files all its games share. Lodestar can't back those up yet."
                )
            }
            Unplaced::Card(e) => format!("Games in {e} save on its memory cards, which have backups of their own."),
            Unplaced::Number(e) => format!(
                "{e} keeps saves under the game's number, and Lodestar couldn't read that from the game file, so it can't \
                 tell which are this game's."
            ),
            Unplaced::OtherNames(e) => format!(
                "{e} has saves, but none under this game's number. Some games save under another edition's number or a \
                 name of their own. If this game has saves there, choose their folder with \"Add folder…\"."
            ),
            Unplaced::Namesake(e) => format!(
                "Another game here has a game file of the same name, and Lodestar can't tell which of the two a save in \
                 {e} is of. Choose this game's own with \"Add file…\"."
            ),
            Unplaced::Packed(e) => format!(
                "{e} names this game's save after the file inside its archive, and Lodestar can't tell which that is. \
                 Unpack the game to have its saves backed up."
            ),
            Unplaced::Settings(e) => format!(
                "A settings file of {e} can't be read, and it may name another save folder, so Lodestar can't tell where \
                 this game saves."
            ),
            Unplaced::Profile(e) => format!(
                "Some of this game's saves are of a profile that isn't in {e} any more, and {e} wouldn't find them. \
                 Lodestar leaves those alone."
            ),
            Unplaced::Moved(e) => format!(
                "{e} keeps this game's saves in another kind of folder now, and doesn't read the one these are of."
            ),
            Unplaced::Renumbered(e) => format!(
                "{e} numbers its save folders, and one that these saves were in isn't used for this game now. Start the \
                 game once in {e} and try again. If that doesn't help, the game has other numbers now, and Lodestar \
                 can't put them back yet."
            ),
            Unplaced::Unlisted(e) => format!(
                "{e} has saves that its own list of saves doesn't name, so Lodestar can't tell whether some are this \
                 game's."
            ),
            Unplaced::HalfSaved(e) => format!(
                "These saves were backed up after {e} had stopped while it saved, from a folder it doesn't use now. \
                 Lodestar can't put them back by itself."
            ),
            Unplaced::LostUser(e) => format!(
                "{e} has saves of this game from a user it doesn't know any more, and Lodestar can't back those up or \
                 put them back. To get that user back, choose \"Recover Lost Accounts\" in {e}'s user profiles."
            ),
            Unplaced::Unread(e) => format!(
                "{e}'s own list of saves can't be read, or isn't as Lodestar knows it, so Lodestar can't tell which are \
                 this game's."
            ),
            Unplaced::Arguments => {
                "This game starts with arguments, launch options, a working folder or a program of its own that may \
                 change where it saves, so Lodestar can't tell where."
                    .into()
            }
            Unplaced::Away(e) => format!(
                "The save folder in {e}'s settings isn't there now. Connect its drive, or choose the folder again in \
                 {e}."
            ),
        }
    }
}

/// A file a game's save may be in, there or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFile {
    /// The folder a backup names.
    pub dir: PathBuf,
    /// Its place in it.
    pub file: PathBuf,
    /// The core that writes it (`cores::Core::library`).
    pub core: &'static str,
}

/// Saves whose files a game names itself, told by where they are: folders of the game's own, one or more, named after
/// its number. Each goes into a backup, and back, whole ([`whole`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveSet {
    /// Below the folder a backup names, which other games' saves are in too.
    pattern: Pattern,
    /// The emulator that writes them ([`saver::Saver::name`]).
    core: &'static str,
    /// The user or profile of the emulator whose they are, as the player is told. Empty: it has none.
    who: String,
    /// The emulator may give the user's folder to a new one, once this user is deleted.
    reused: bool,
    /// It is one folder the player added ([`added`]): a backup goes back there, and nothing else to it.
    added: bool,
    /// The folder is this user's for good, for the game with this number: what a backup has of another never goes in.
    for_good: Option<String>,
}

impl SaveSet {
    /// The folders `names` below `dir` (links in it followed: [`real`]), with the game's number for `{id}`:
    /// "{id}*", "*/{id}". None when that isn't a whole number no other game has: `names` would be every game's.
    pub fn new(dir: PathBuf, names: &str, id: &str, core: &'static str) -> Option<SaveSet> {
        let whole = id.len() >= 4 && id.chars().all(|c| c.is_ascii_alphanumeric());
        (whole && names.contains("{id}") && !names.contains("**")).then(|| SaveSet {
            pattern: Pattern::new(dir, &names.replace("{id}", id), false),
            core,
            who: String::new(),
            reused: false,
            added: false,
            for_good: None,
        })
    }

    /// … of this user or profile.
    pub fn of(self, who: String) -> SaveSet {
        SaveSet { who, ..self }
    }

    /// … whose folder may be another's later ([`users::others`]).
    pub fn reused(self) -> SaveSet {
        SaveSet { reused: true, ..self }
    }

    /// … whose folder is never another's, nor of another game than the one with this number, unless the emulator is set
    /// up anew ([`users::anothers`]).
    pub fn for_good(self, game: String) -> SaveSet {
        SaveSet { for_good: Some(game), ..self }
    }

    pub fn dir(&self) -> &PathBuf {
        &self.pattern.base
    }

    /// The user or profile whose they are, as the player is told. Empty: the emulator has none.
    pub fn who(&self) -> &str {
        &self.who
    }

    /// The game's folder `path` (there or not) is in, or is.
    pub fn folder_of(&self, path: &Path) -> Option<PathBuf> {
        // (`..` would lead out of it.)
        let plain = path.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        let depth = self.dir().components().count() + self.pattern.rest.len();
        (plain && self.pattern.takes(path)).then(|| path.components().take(depth).collect())
    }

    /// They are all in `dir`, below it.
    fn is_in(&self, dir: &Path) -> bool {
        let its = self.path();
        its != dir && its.starts_with(dir)
    }

    /// The folder it names, or like which: there may be a `*` in it.
    fn path(&self) -> PathBuf {
        self.pattern.rest.iter().fold(self.dir().clone(), |d, part| d.join(part))
    }

    /// `file` (there or not) is in one of them.
    pub fn has(&self, file: &Path) -> bool {
        self.folder_of(file).is_some_and(|d| d != file)
    }

    /// Those that are there, and what may be one but can't be looked into.
    fn folders(&self) -> (Vec<PathBuf>, Vec<(PathBuf, NotWhole)>) {
        let (mut at, mut not) = (vec![self.dir().clone()], vec![]);
        for part in &self.pattern.rest {
            let mut next = vec![];
            for d in at {
                let names = match std::fs::read_dir(&d).and_then(|r| r.collect::<std::io::Result<Vec<_>>>()) {
                    Ok(all) => all.into_iter().map(|e| e.file_name()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(_) => {
                        not.push((d, NotWhole::Unread));
                        continue;
                    }
                };
                for name in names.filter(|n| walk::glob_match(part, &n.to_string_lossy(), false)) {
                    let p = d.join(&name);
                    match walk::kind_of(&p) {
                        Kind::Dir => next.push(p),
                        // (What may be one is behind it.)
                        Kind::Other => not.push((p, NotWhole::NotPlain(name.to_string_lossy().into_owned()))),
                        _ => {}
                    }
                }
            }
            at = next;
        }
        // (A name that isn't valid text.)
        let stored = |p: &PathBuf| p.strip_prefix(self.dir()).is_ok_and(|r| r.to_str().is_some());
        let (mut at, odd): (Vec<_>, Vec<_>) = at.into_iter().partition(stored);
        not.extend(odd.into_iter().map(|p| (p, NotWhole::Name)));
        at.sort();
        (at, not)
    }
}

/// Save files right in a folder all games share that can be told to be the game's, by what is in them or by a part of
/// their names, though their whole names can't be worked out before they are there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    dir: PathBuf,
    core: &'static str,
    by: By,
    /// Another game with a game file of the same name may have saved such a file.
    loose: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum By {
    /// Files with such a name.
    Name(String),
    /// GameCube saves with this code ([`dolphin::is_of`]).
    Code(String),
    /// PlayStation memory cards for this slot with saves of these numbers only ([`duckstation::is_of`]).
    Cards(&'static str, Vec<String>),
}

impl Told {
    /// Those in `dir` with a name like `name`, where `*` is any text and `?` any character, dots too (`[[]` is a `[`):
    /// "*-1A2B3C4D.eep". None when so little of it is the game's own that it may be another's: with a `*` it has eight
    /// letters and digits in a row besides the ending.
    pub fn named(dir: PathBuf, name: &str, core: &'static str) -> Option<Told> {
        let (stem, ending) = name.rsplit_once('.')?;
        let own = stem.split(|c: char| !c.is_alphanumeric()).map(|w| w.chars().count()).max()?;
        let least = if name.contains('*') { 8 } else { 1 };
        let plain = !name.contains('/') && !ending.is_empty() && !walk::has_glob(ending);
        (plain && own >= least).then(|| Told { dir, core, by: By::Name(name.to_string()), loose: false })
    }

    /// … whose name has no more of the game than its game file's name, and something that isn't known. While another
    /// game may save such files too, they are no one's.
    pub fn or_a_namesakes(self) -> Told {
        Told { loose: true, ..self }
    }

    /// `file` is the game's, or can be: one that isn't there, or a card with nothing on it.
    fn has(&self, file: &Path) -> bool {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return false };
        let kind = match &self.by {
            By::Name(like) => walk::glob_match(like, name, false),
            By::Code(code) => name.ends_with(".gci") && dolphin::is_of(file, code),
            By::Cards(slot, n) => name.ends_with(&format!("_{slot}.mcd")) && duckstation::is_of(file, n) != Some(false),
        };
        kind && file.parent() == Some(&self.dir)
    }

    /// The game's files that are there. Err: the folder can't be read.
    fn find(&self) -> std::io::Result<Vec<PathBuf>> {
        let all = match std::fs::read_dir(&self.dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            all => all?.collect::<std::io::Result<Vec<_>>>()?,
        };
        let is = |f: &PathBuf| match &self.by {
            By::Name(_) | By::Code(_) => true,
            By::Cards(_, n) => duckstation::is_of(f, n) == Some(true),
        };
        let mut its: Vec<PathBuf> = all.into_iter().map(|e| e.path()).filter(|f| self.has(f) && is(f)).collect();
        its.sort();
        Ok(its)
    }
}

/// What is known of where an emulated game saves.
#[derive(Clone, Debug, Default)]
pub struct Saves {
    pub files: Vec<SaveFile>,
    pub sets: Vec<SaveSet>,
    pub told: Vec<Told>,
    /// Folders that would be the game's, but that its emulator doesn't use now, and why.
    unused: Vec<(SaveSet, Unplaced)>,
    /// Why Play's own way isn't among them.
    pub unplaced: Option<Unplaced>,
    /// … and how the player can add them.
    pub hint: Option<added::Hint>,
    /// The kinds of save folder its emulators have.
    kinds: Vec<added::Its>,
    /// The player's own folders that can't be told to be this game's alone, and what to say.
    pub not_its: Vec<(PathBuf, String)>,
    /// Those only a backup can tell ([`added::Sorted::hollow`]).
    hollow: Vec<SaveSet>,
    /// What an added folder stands for ([`added::Sorted::inside`]).
    inside: Vec<SaveSet>,
    /// The names its files are started under, without their endings.
    names: Vec<String>,
    /// The player's own folders and files for it, links followed.
    own: Vec<PathBuf>,
    /// Its console.
    console: String,
    /// Folders (lower case) named like the game, its ROM's folder or its core: what is in them may
    /// be its own, whatever else they are named like.
    home: HashSet<String>,
    /// Folders (lower case) where the library has another game of its name.
    others: HashSet<String>,
    /// What to know when its saves are restored (that its emulator is set to load a save state).
    notes: Vec<&'static str>,
    /// It is a memory card ([`card`]), this file. (Not one of `files`: those say that RetroArch writes them.)
    card: Option<SaveFile>,
    /// The programs of its emulator, every install of it: a Flatpak by its folder in `~/.var/app`.
    pub programs: Vec<PathBuf>,
    /// How the names of these programs start ([`saver::Saver::program`]).
    pub called: Vec<&'static str>,
}

const FAMICOM_DISK: &str = "nintendo_famicom_disk";

/// One side of a Famicom disk, in bytes.
const DISK_SIDE: u64 = 65_500;

/// The game started from `file` on `console` is a Famicom disk (NES folders have them too).
fn is_famicom_disk(console: &str, file: &Path) -> bool {
    console == FAMICOM_DISK
        || file.extension().is_some_and(|x| x.eq_ignore_ascii_case("fds") || x.eq_ignore_ascii_case("qd"))
}

/// Whether people keep games of the consoles `a` and `b` in one folder: a console's disks with its
/// cartridges, a handheld's colour games with its others.
fn same_shelf(a: &str, b: &str) -> bool {
    const SHELVES: &[[&str; 2]] = &[["nintendo_gameboy", "nintendo_gameboycolor"], ["nintendo_nes", FAMICOM_DISK]];
    a == b || SHELVES.iter().any(|s| s.contains(&a) && s.contains(&b))
}

impl EmuGame {
    /// None: not an emulated game.
    pub fn of(g: &Game) -> Option<EmuGame> {
        g.emu.as_ref()?;
        Some(EmuGame {
            game: Arc::new(g.clone()),
            reg: crate::emulation::registry::current(),
            roms: None,
            alike: vec![],
        })
    }

    /// The game's console (Playnite's id for it).
    pub fn console(&self) -> &str {
        self.game.emu.as_ref().map_or("", |e| &e.platform)
    }

    /// Where another game of the library saves.
    fn saves_of(&self, g: &Arc<Game>) -> Saves {
        EmuGame { game: g.clone(), reg: self.reg.clone(), roms: None, alike: vec![] }.ways(&[])
    }

    /// Take out of `saves` the files that may as well be another game's.
    fn leave_a_namesakes(&self, saves: &mut Saves) {
        if !saves.told.iter().any(|t| t.loose) {
            return;
        }
        let mine = stems(&self.game);
        let named = self.alike.iter().filter(|g| !stems(g).is_disjoint(&mine));
        let theirs: Vec<Told> = named.flat_map(|g| self.saves_of(g).told).collect();
        let (not, its): (Vec<Told>, _) =
            std::mem::take(&mut saves.told).into_iter().partition(|t| t.loose && theirs.contains(t));
        saves.told = its;
        if let Some(t) = not.first().filter(|_| saves.unplaced.is_none()) {
            let why = Unplaced::Namesake(t.core.into());
            saves.hint = added::hint(&why, added::Add::Unsure);
            saves.unplaced = Some(why);
        }
    }

    /// The library's other games that have one of `files`, where they are or will be put, as their save file too:
    /// RetroArch names them after the game's file alone.
    pub fn shares_with(&self, files: &[PathBuf]) -> Vec<String> {
        if files.is_empty() {
            return vec![];
        }
        // (Another disc is only read when nothing else tells.)
        let (named, numbered) = (stems(&self.game), std::cell::LazyCell::new(|| numbers(&self.game)));
        let may = |g: &&Arc<Game>| {
            !stems(g).is_disjoint(&named) || (!numbered.is_empty() && !numbers(g).is_disjoint(&numbered))
        };
        let uses = |g: &&Arc<Game>| {
            let its = self.saves_of(g);
            its.files.iter().any(|f| files.contains(&f.dir.join(&f.file)))
                || its.told.iter().any(|t| files.iter().any(|f| t.has(f)))
                || its.sets.iter().any(|s| files.iter().any(|f| s.has(f)))
        };
        let name = |g: &Arc<Game>| {
            let console = g.emu.as_ref().and_then(|e| platforms::by_id(&e.platform)).map_or("", |p| p.name);
            if console.is_empty() { g.display_name().into() } else { format!("{} ({console})", g.display_name()) }
        };
        let mut others: Vec<String> = self.alike.iter().filter(may).filter(uses).map(name).collect();
        others.sort();
        others
    }

    /// What the player should know of them.
    pub fn shared_note(&self, files: &[PathBuf]) -> Option<String> {
        let others = self.shares_with(files);
        let others: Vec<&str> = others.iter().map(String::as_str).collect();
        (!others.is_empty()).then(|| {
            format!(
                "This game shares its save file with {}, because their game files have the same name or number. \
                 Saving in one, or restoring it, replaces the progress of the other.",
                crate::saves_app::names(&others)
            )
        })
    }

    /// One of `files` is a save that holds the whole game: a Famicom disk's `.srm` is every side of it
    /// ([`DISK_SIDE`] each), and a 64DD disk is far larger than any other Nintendo 64 save.
    pub fn whole_game_note(&self, files: &[PathBuf]) -> Option<String> {
        let least = match self.console() {
            "nintendo_64" => guard::LARGEST + 1,
            _ if self.game.emu.as_ref().is_some_and(|e| is_famicom_disk(&e.platform, &e.rom)) => DISK_SIDE,
            _ => return None,
        };
        let whole = |f: &PathBuf| {
            f.extension().is_some_and(|e| e.eq_ignore_ascii_case("srm"))
                && std::fs::symlink_metadata(f).is_ok_and(|m| m.len() >= least)
        };
        let said = "This game's save is a copy of the whole game disk, so its backups hold the game too.";
        files.iter().any(whole).then(|| said.to_string())
    }

    /// Take out of `files` (in the folder `root`) what may not be in a backup: how many. `saves`: where the
    /// game's are.
    pub fn keep_allowed(&self, saves: &Saves, root: &Path, files: &mut Vec<PathBuf>) -> usize {
        let guard = guard::Guard::of(self, saves);
        let before = files.len();
        files.retain(|f| guard.refuses(&root.join(f)).is_none());
        before - files.len()
    }

    /// Where the game saves, by the emulator, the core and the settings it starts with now: Play's
    /// own way first, then its other ROMs and the player's actions. `own`: the player's folders and
    /// files for it.
    pub fn saves(&self, own: &[PathBuf]) -> Saves {
        let mut out = self.ways(own);
        self.leave_a_namesakes(&mut out);
        let chosen: Vec<_> = own.iter().filter(|p| may_be_own(p)).map(|p| (p.clone(), real(p))).collect();
        let sorted = added::sort(&chosen, &out.kinds, &out.names, &mut out.sets);
        (out.not_its, out.hollow, out.inside) = (sorted.not_its, sorted.hollow, sorted.inside);
        if !out.inside.is_empty() {
            out.notes.retain(|n| *n != cemu::OLD_ACCOUNT);
        }
        // Only needed to tell files apart in the player's own folders.
        if !out.own.is_empty() {
            let folders = self.game.emu.iter().flat_map(|e| std::iter::once(&e.rom).chain(&e.files));
            let folders = folders.filter_map(|p| p.parent()?.file_name()).map(|n| n.to_string_lossy());
            let cores = out.files.iter().map(|f| f.core);
            out.home = folders
                .chain(cores.map(Into::into))
                .chain(out.names.iter().map(Into::into))
                .map(|n| n.to_lowercase())
                .collect();
            let mine = guard::Roms::of([&*self.game]);
            out.others = self.roms.as_ref().map(|r| r.namesakes(&out.names, &mine)).unwrap_or_default();
        }
        out
    }

    /// A memory card's own file, however many games save on it.
    fn card(&self, file: &Path) -> Saves {
        let mut out = Saves { console: self.console().to_string(), ..Default::default() };
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return out };
        let Some(m) = card::maker_of(&self.game) else { return out };
        out.card = Some(SaveFile { dir: dir.to_path_buf(), file: name.into(), core: m.saver.name });
        match &self.reg {
            Some(reg) => {
                out.programs = programs(reg, m.saver.id);
                out.called = vec![m.saver.program];
            }
            None => out.unplaced = Some(Unplaced::NotLooked),
        }
        out
    }

    fn ways(&self, own: &[PathBuf]) -> Saves {
        if let Some(file) = card::file(&self.game) {
            return self.card(file);
        }
        let own = own.iter().filter(|p| may_be_own(p)).map(|p| real(p.as_path())).collect();
        let mut out = Saves { own, console: self.console().to_string(), ..Default::default() };
        // Without an emulator to say more, the player's own folders still have files named like the ROM.
        let named = |e: &EmuRef| {
            let n = if e.rom.is_dir() { e.rom.file_name() } else { e.rom.file_stem() };
            n.and_then(|n| n.to_str()).map(str::to_string)
        };
        out.names.extend(self.game.emu.as_ref().and_then(named));
        let (Some(base), Some(reg)) = (&self.game.emu, &self.reg) else {
            out.unplaced = Some(Unplaced::NotLooked);
            return out;
        };
        let g = &*self.game;
        let rom = |key: Option<&str>| roms::rom_ref(g, base, key).ok().map(|e| roms::with_start_file(g, e));
        let mut ways: Vec<(EmuRef, Option<&GameAction>)> = rom(None).into_iter().map(|e| (e, None)).collect();
        ways.extend(roms::list(g).iter().skip(1).filter_map(|r| Some((rom(Some(&r.key))?, None))));
        let actions = || g.edits.actions.iter().filter(|a| a.kind == ActionKind::Emulator);
        ways.extend(actions().filter_map(|a| Some((rom(a.rom.as_deref())?, Some(a)))));
        // An action marked Play is what Play runs, whatever emulator is the default.
        let play = g.play_action().filter(|a| a.kind == ActionKind::Emulator);
        let own = play.and_then(|p| ways.iter().position(|(_, a)| a.is_some_and(|a| std::ptr::eq(a, p)))).unwrap_or(0);
        for (i, (e, action)) in ways.iter().enumerate() {
            out.names.extend(named(e));
            let chosen = match action {
                Some(a) => registry::action_choice(reg, g, a).ok(),
                None => registry::choose_for(reg, Some(g), e),
            };
            let mut add = added::Add::Unsure;
            let placed = match chosen {
                Some((emu, profile)) => {
                    out.programs.extend(programs(reg, &emu.def));
                    let started = registry::started_files(reg, &emu, &profile, e);
                    out.names.extend(started.iter().filter_map(|f| Some(f.file_stem()?.to_str()?.to_string())));
                    let way = Way { game: g, reg, emu: &emu, profile: &profile, e, action: *action, started };
                    match saver::of(&emu.def) {
                        Some(s) => {
                            add = added::of(s.id, &e.platform);
                            if let added::Add::Folder(kind) = add {
                                out.kinds.push(added::Its::new(kind, s.name, &emu, &reg.home, &e.rom));
                            }
                            out.called.push(s.program);
                            (s.place)(&way, &mut out)
                        }
                        None => Err(Unplaced::Emulator(emu.name.clone())),
                    }
                }
                None => Err(Unplaced::NoEmulator),
            };
            if i == own {
                out.unplaced = placed.err();
                out.hint = out.unplaced.as_ref().and_then(|w| added::hint(w, add));
            }
        }
        out.names.sort();
        out.names.dedup();
        out.programs.sort();
        out.programs.dedup();
        out.called.sort();
        out.called.dedup();
        out.notes.sort();
        out.notes.dedup();
        out
    }

    /// Its save files now: those `saves` names, and in the player's own folders the files named
    /// like the game. Never one the last check refuses, nor one the player left out (`off`; in a
    /// folder of their own, it counts).
    pub fn find(&self, saves: &Saves, off: &[PathBuf], out: &mut Found) {
        let guard = guard::Guard::of(self, saves);
        if let Some(card) = &saves.card
            && walk::kind_of(&card.dir.join(&card.file)) == Kind::Dir
        {
            return find_card(card, &guard, out);
        }
        let maker = card::maker_of(&self.game);
        let one = |root: &Path, file: &Path, out: &mut Found| {
            let p = root.join(file);
            match walk::kind_of(&p) {
                Kind::File if maker.is_some_and(|m| card::has_games(&p, m) != Some(true)) => {
                    // (An empty card: its backups stay the newest.)
                    if maker.is_some_and(|m| card::has_games(&p, m).is_none()) {
                        out.unread.push(p);
                    }
                }
                Kind::File if guard.refuses(&p).is_some() => out.refused += 1,
                Kind::File => {
                    out.roots.entry(root.to_path_buf()).or_default().insert(file.to_path_buf());
                }
                Kind::Missing => {}
                Kind::Dir | Kind::Other => out.skipped.push(p),
            }
        };
        for SaveFile { dir, file, .. } in saves.all_files() {
            if !off.iter().any(|o| dir.join(file).starts_with(o)) {
                one(dir, file, out);
            }
        }
        find_sets(&saves.sets, &guard, off, out);
        // (An added folder that can't be backed up whole: what Lodestar finds in it by itself still can.)
        let left = |s: &&SaveSet| out.not_whole.iter().any(|(d, _)| s.is_in(d));
        let inside: Vec<SaveSet> = saves.inside.iter().filter(left).cloned().collect();
        find_sets(&inside, &guard, off, out);
        for t in &saves.told {
            let Ok(files) = t.find() else {
                out.unread.push(t.dir.clone());
                continue;
            };
            for f in files.iter().filter(|f| !off.iter().any(|o| f.starts_with(o))) {
                one(&t.dir, f.strip_prefix(&t.dir).unwrap_or(f), out);
            }
        }
        let whole_one = |p: &PathBuf| saves.sets.iter().any(|s| s.added && s.folder_of(p).is_some());
        for p in saves.own.iter().filter(|p| !whole_one(p)) {
            let mut there =
                Found { skip: out.skip.iter().filter(|s| !off.contains(s)).cloned().collect(), ..Default::default() };
            walk::walk(&Pattern { base: p.clone(), rest: vec![], ci: false }, &[], &mut there);
            let whole = walk::kind_of(p) == Kind::Dir;
            out.too_many |= there.too_many;
            out.unread.append(&mut there.unread);
            for (root, files) in &there.roots {
                // (What is in a save that is a folder is backed up with it, or not at all.)
                let in_set = |f: &PathBuf| saves.sets.iter().any(|s| s.has(&root.join(f)));
                for f in files.iter().filter(|f| (!whole || saves.owns(p, &root.join(f))) && !in_set(f)) {
                    one(root, f, out);
                }
            }
        }
    }
}

/// The folders `sets` name, each whole or not at all.
fn find_sets(sets: &[SaveSet], guard: &guard::Guard, off: &[PathBuf], out: &mut Found) {
    let skip: Vec<PathBuf> = out.skip.iter().chain(off).cloned().collect();
    let mut all: BTreeMap<PathBuf, (&SaveSet, whole::Listed)> = BTreeMap::new();
    let mut not: Vec<(PathBuf, NotWhole)> = vec![];
    for set in sets {
        let (folders, cant) = set.folders();
        not.extend(cant);
        for dir in folders {
            match whole::allowed(&dir, &skip, guard) {
                Ok(l) => drop(all.insert(dir, (set, l))),
                Err(why) => not.push((dir, why)),
            }
        }
    }
    let left_out = |p: &Path| skip.iter().any(|s| p.starts_with(s));
    all.retain(|dir, (_, l)| !l.files.is_empty() && !left_out(dir));
    let (bytes, files) = all.values().fold((0u64, 0), |(b, f), (_, l)| (b.saturating_add(l.bytes), f + l.files.len()));
    let too = (bytes > whole::LARGEST).then_some(NotWhole::TooLarge);
    if let Some(why) = too.or_else(|| (files > walk::MAX_FILES).then_some(NotWhole::TooMany)) {
        not.extend(all.values().next().map(|(set, _)| (set.dir().clone(), why)));
        all.clear();
    }
    for (dir, (set, l)) in all {
        let rel = dir.strip_prefix(set.dir()).unwrap_or(&dir);
        out.roots.entry(set.dir().clone()).or_default().extend(l.files.iter().map(|f| rel.join(f)));
        out.whole.push(Whole { empty: l.empty, who: set.who.clone(), dir });
    }
    not.retain(|(p, _)| !left_out(p));
    not.sort_by(|a, b| a.0.cmp(&b.0));
    not.dedup();
    out.unread.extend(not.iter().map(|(p, _)| p.clone()));
    out.not_whole.extend(not);
}

/// The files of a memory card kept as a folder: all of them, or none when one can't be read or may not be in a
/// backup. (An empty card: its backups stay the newest.)
fn find_card(card: &SaveFile, guard: &guard::Guard, out: &mut Found) {
    let dir = card.dir.join(&card.file);
    match foldercard::list(&dir) {
        Ok(l) if l.files.iter().any(|f| guard.refuses(&dir.join(f)).is_some()) => out.unread.push(dir),
        Ok(_) if card::has_games(&dir, &pcsx2::CARDS) != Some(true) => {}
        Ok(l) => {
            let files = l.files.into_iter().map(|f| card.file.join(f));
            out.roots.entry(card.dir.clone()).or_default().extend(files);
        }
        Err(_) => out.unread.push(dir),
    }
}

/// Two cores that are one emulator, with the same save files.
const SAME_SAVES: &[(&str, &str)] = &[("Beetle PSX", "Beetle PSX HW")];

/// What the installs of the emulator `def` run as.
fn programs(reg: &Registry, def: &str) -> Vec<PathBuf> {
    let paths = reg.emulators.iter().filter(|e| e.def == def).flat_map(|e| match &e.kind {
        InstallKind::Flatpak { app_id } => vec![reg.home.join(".var/app").join(app_id)],
        InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. } => {
            std::iter::once(path.clone()).chain(std::fs::canonicalize(path).ok()).collect()
        }
    });
    paths.collect()
}

/// [`Saves::place`] for a memory card's backup: only onto the card with the same file name, and never one kept
/// as a file over one kept as a folder, or the other way round.
fn place_card(card: &SaveFile, files: &[PathBuf], then: &[String]) -> Result<PathBuf, String> {
    let kind = card::Kept::of(&card.file, files).filter(|_| matches!(then, [c] if c == card.core));
    let kind = kind.zip(card::maker_with(card.core));
    let (kind, maker) = kind.ok_or("This memory card's file has another name than the one in the backup.")?;
    match card::Kept::here(&card.dir.join(&card.file)) {
        Some(here) if here != kind => Err(kind.not_over(&card.file.to_string_lossy(), maker)),
        _ => Ok(card.dir.clone()),
    }
}

/// Why it can't be told where a backup's folder goes.
enum Nowhere {
    For(String),
    /// Nothing says that it is the game's: with why Lodestar can't tell where that saves, if it can't.
    NotKnown(Option<String>),
}

impl Saves {
    /// The set that has `dir` as one of its folders, there or not.
    pub fn set_of(&self, dir: &Path) -> Option<&SaveSet> {
        self.sets.iter().find(|s| s.folder_of(dir).is_some_and(|d| d == dir))
    }

    /// `dir` is one of its folders, there or not, or a part of one the player added. (A backup made when Lodestar found
    /// the saves by itself may have the parts.)
    pub fn takes_whole(&self, dir: &Path) -> bool {
        self.set_of(dir).is_some() || self.sets.iter().any(|s| s.added && s.folder_of(dir).is_some())
    }

    /// Users' folders in one the player added that a backup with `files` has nothing of: a restore leaves them alone.
    pub fn others_inside(&self, files: &[PathBuf]) -> Vec<PathBuf> {
        let all = self.inside.iter().map(SaveSet::path);
        all.filter(|d| !files.iter().any(|f| f.starts_with(d))).collect()
    }

    /// A backup with the files `has` tells which of the folders the player added are its saves, though something is
    /// missing there now.
    pub fn told_by(&mut self, has: impl Fn(&Path) -> bool) {
        for s in std::mem::take(&mut self.hollow) {
            let dir = s.path();
            if has(&dir.join(added::EVERY_SAVE)) {
                self.not_its.retain(|(d, _)| *d != dir);
                self.sets.push(s);
            }
        }
    }

    /// They are a memory card.
    pub fn is_card(&self) -> bool {
        self.card.is_some()
    }

    /// The card's file or folder.
    pub fn card_path(&self) -> Option<PathBuf> {
        self.card.as_ref().map(|c| c.dir.join(&c.file))
    }

    /// `file` is on the card, a folder.
    fn on_card(&self, file: &Path) -> bool {
        self.card_path().is_some_and(|c| file.strip_prefix(c).is_ok_and(foldercard::belongs))
    }

    fn all_files(&self) -> impl Iterator<Item = &SaveFile> {
        self.files.iter().chain(&self.card)
    }

    /// `file` (there or not) is one of the game's save files.
    pub fn holds(&self, file: &Path) -> bool {
        self.all_files().any(|f| f.dir.join(&f.file) == file)
            || self.sets.iter().any(|s| s.has(file))
            || self.told.iter().any(|t| t.has(file))
            || self.on_card(file)
            || self.own.iter().any(|o| o == file || self.owns(o, file))
    }

    /// What the player should know when a backup is restored.
    pub fn restore_notes(&self) -> Vec<String> {
        self.notes.iter().map(|n| n.to_string()).collect()
    }

    /// The cores its files are of.
    pub fn cores(&self) -> Vec<String> {
        let all = self.all_files().map(|f| f.core).chain(self.sets.iter().map(|s| s.core));
        let all = all.chain(self.told.iter().map(|t| t.core));
        let mut v: Vec<String> = all.map(str::to_string).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Where a backup's folder with `files`, of the cores `then`, goes now: `here` (where it was,
    /// on this computer) while that is still the game's, else the one folder a core that reads them
    /// keeps them in now. Err: why it can't be told.
    pub fn place(&self, here: &Path, files: &[PathBuf], then: &[String]) -> Result<PathBuf, String> {
        self.place_now(here, files, then).map_err(|why| match why {
            Nowhere::For(why) | Nowhere::NotKnown(Some(why)) => why,
            Nowhere::NotKnown(None) => {
                "The game's saves have other names now: its game file isn't the one it was then.".into()
            }
        })
    }

    /// The backup's save folder `dir` with `files` (by their places in `here`) isn't known as the game's now, and is if
    /// the player adds it, as they may have before. With that why Lodestar can't tell itself, if it is known.
    pub fn to_add(&self, here: &Path, dir: &Path, files: &[PathBuf], then: &[String]) -> Option<Option<String>> {
        let Err(Nowhere::NotKnown(why)) = self.place_now(here, files, then) else { return None };
        let one = self.kinds.iter().any(|k| k.fits(dir, &self.names));
        (one && !self.takes_whole(dir) && !self.own.iter().any(|o| o == dir)).then_some(why)
    }

    fn place_now(&self, here: &Path, files: &[PathBuf], then: &[String]) -> Result<PathBuf, Nowhere> {
        if let Some(card) = &self.card {
            return place_card(card, files, then).map_err(Nowhere::For);
        }
        let here = real(here);
        if !files.is_empty() && files.iter().all(|f| self.holds(&here.join(f))) {
            return Ok(here);
        }
        // (In a folder named like one of several cores, they are that core's.)
        let named = then.iter().find(|t| here.file_name().is_some_and(|n| n == t.as_str()));
        let then = named.map_or(then, std::slice::from_ref);
        let reads = |now: &str| {
            let pair = |t: &str| SAME_SAVES.iter().any(|(a, b)| (*a, *b) == (t, now) || (*b, *a) == (t, now));
            then.iter().any(|t| t == now || pair(t))
        };
        let mut dirs: Vec<(&PathBuf, &str)> = self.files.iter().map(|f| (&f.dir, f.core)).collect();
        // (Not to a folder the player added: that is for the saves that were in it.)
        let sets = || self.sets.iter().filter(|s| !s.added);
        dirs.extend(sets().map(|s| (s.dir(), s.core)));
        dirs.extend(self.told.iter().map(|t| (&t.dir, t.core)));
        dirs.sort();
        dirs.dedup();
        let has = |dir: &PathBuf, file: &PathBuf| {
            self.files.iter().any(|f| f.dir == *dir && f.file == *file)
                || sets().any(|s| s.dir() == dir && s.has(&dir.join(file)))
                || self.told.iter().any(|t| t.dir == *dir && t.has(&dir.join(file)))
        };
        dirs.retain(|(d, _)| !files.is_empty() && files.iter().all(|f| has(d, f)));
        let other = dirs.iter().find(|(_, c)| !reads(c)).map(|(_, c)| *c);
        let mut dirs: Vec<&PathBuf> = dirs.into_iter().filter(|(_, c)| reads(c)).map(|(d, _)| d).collect();
        dirs.dedup();
        let unused = self.unused.iter().find(|(s, _)| files.iter().any(|f| s.has(&s.dir().join(f))));
        match (dirs.as_slice(), other, unused.map(|(_, why)| why).or(self.unplaced.as_ref())) {
            ([one], ..) => Ok(one.to_path_buf()),
            ([], Some(now), _) if !then.is_empty() => {
                let then: Vec<String> = then.iter().map(|t| saver::said(t)).collect();
                Err(Nowhere::For(format!(
                    "They were made with {}. The game starts with {} now, which may not read them: choose the other \
                     one for it again (Edit → Installation), then restore.",
                    then.join(" or "),
                    saver::said(now)
                )))
            }
            (_, _, Some(why)) => {
                let helps = unused.is_none() && self.hint.as_ref().is_some_and(|h| !h.file);
                Err(if helps { Nowhere::NotKnown(Some(why.line())) } else { Nowhere::For(why.line()) })
            }
            _ => Err(Nowhere::NotKnown(None)),
        }
    }

    /// The folders its saves may be in.
    pub fn dirs(&self) -> impl Iterator<Item = &PathBuf> {
        let named = self.all_files().map(|f| &f.dir).chain(self.sets.iter().map(SaveSet::dir));
        named.chain(self.told.iter().map(|t| &t.dir)).chain(&self.own)
    }

    /// `file` is the game's in `folder`, one the player added for it: named like it, and in no folder
    /// there that says it is another console's or another game's (`saves/FCEUmm`, `saves/nes`). The
    /// folder they chose itself isn't asked.
    fn owns(&self, folder: &Path, file: &Path) -> bool {
        let Some(dirs) = file.strip_prefix(folder).ok().and_then(Path::parent) else { return false };
        let anothers = |d: &std::ffi::OsStr| {
            let d = d.to_string_lossy().to_lowercase();
            !self.home.contains(&d)
                && (self.others.contains(&d)
                    || cores::plays(&d, &self.console) == Some(false)
                    || platforms::by_folder_name(&d).is_some_and(|p| !same_shelf(p.id, &self.console)))
        };
        self.named(file) && !dirs.iter().any(anothers)
    }

    /// `file` has the game's name and the ending of a save: nothing else tells `Quest v1`'s files
    /// from `Quest v1.1`'s, or a save from a ROM.
    fn named(&self, file: &Path) -> bool {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return false };
        self.names.iter().any(|n| {
            name.strip_prefix(n.as_str()).is_some_and(|rest| cores::endings().any(|e| rest.eq_ignore_ascii_case(e)))
        })
    }
}

/// A path the player may add: not all of the disk.
fn may_be_own(p: &Path) -> bool {
    p.is_absolute() && p.parent().is_some()
}

/// `p` with every link in it followed, as far as it is there.
pub(super) fn real(p: &Path) -> PathBuf {
    let followed = p.ancestors().find_map(|a| {
        let there = std::fs::canonicalize(a).ok()?;
        let rest = p.strip_prefix(a).ok()?;
        Some(if rest.as_os_str().is_empty() { there } else { there.join(rest) })
    });
    followed.unwrap_or_else(|| p.to_path_buf())
}

#[cfg(test)]
pub(crate) mod tests;
