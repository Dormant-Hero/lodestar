//! The side a game is copied to.
//!
//!   1. The list is checked, and there has to be room. A name that is taken already ends it here.
//!   2. The files are filled block by block in a hidden folder beside their place, on the same drive.
//!   3. All of it is there: it is moved to its place, each thing on the top level with one rename that never
//!      replaces anything. Where the player has a folder of that name, its contents are moved one level down.
//!      What starts the game comes last.
//!
//! It can be cut at any moment. [`Copy::go_on`] reads what is there again and only the rest is got; a cut while
//! things are being moved goes on with that. [`Copy::cancel`] takes away what this copy made and nothing else.
//!
//! What is in its place already is only taken back file by file, and only while each is as it was put there: what the
//! player added or changed meanwhile is theirs.

use super::beneath::drives::cut_here;
use super::beneath::{Dir, Kind};
use super::edat;
use super::give::is_data;
use super::journal::{About, Blocks, Hash, Journal, Phase};
use super::list::{Entry, List, OURS, Odd, What, is_where_prefixes_go, marks_a_game, only_a_pc_game, only_a_rom};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How much is asked for at a time: saves for another game go in between.
pub const BLOCK: u64 = if cfg!(test) { 16 } else { 8 << 20 };
/// So many pieces are asked for at once, up to one block together: a game of many small files would wait for an answer
/// to each otherwise.
const AT_ONCE: usize = 64;
/// A file from this size on is on the drive before the next one is begun.
const LARGE: u64 = BLOCK / 2;
/// Room left on the drive, and what putting a game in its place takes.
pub const MARGIN: u64 = 1 << 30;
const PLACING: u64 = 64 << 20;
/// So far apart two times may be and still be the same one (FAT counts in steps of two seconds).
const ABOUT_THEN: u64 = 2_000_000_000;

/// Why a copy doesn't go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Odd(Odd),
    /// Not enough room: needed, free.
    Room(u64, u64),
    /// Something of that name is there already.
    Taken(String),
    /// The game's folder would be the one where new games get their prefixes.
    Prefixes,
    /// The drive takes these two names for one.
    Alike(String, String),
    /// The drive can't hold names with one of these in them.
    Special(String),
    /// … nor a name as long as this one's,
    LongName(String),
    /// … nor a file as large as this one.
    LargeFile(String),
    /// The drive can't hold links,
    NoLinks,
    /// … or nothing on it can be started.
    NoPrograms,
    /// It isn't clear what starts it.
    NoStart,
    /// Linux is too old to keep the copy in its folder.
    OldLinux,
    /// The folder it goes into isn't there: a drive that isn't plugged in.
    NoFolder(PathBuf),
    /// Some of it isn't there any more, or was changed: the copy goes on with that.
    Again,
    /// The player stopped it, or something else needs the drive.
    Stopped,
    /// The player gave it up, and that was cut: [`Copy::cancel_it`] once more.
    GivenUp,
    Failed(String),
}

fn failed(e: io::Error) -> Stop {
    Stop::Failed(e.to_string())
}

/// A piece of a file to be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// Its place in the list.
    pub file: usize,
    pub from: u64,
    pub size: usize,
}

pub struct Copy {
    list: List,
    journal: Journal,
    /// The folder it goes into, and the hidden one in it.
    base: Dir,
    stage: Dir,
    blocks: Blocks,
    got: u64,
    /// Nothing before this block is missing.
    at: (usize, u64),
    open: Option<(usize, File)>,
    phase: Phase,
    /// What was put in its place (or was about to be), and where an empty file may have taken the name.
    placed: Vec<String>,
    claimed: Vec<String>,
    /// Files whose time the drive can't hold: which one they have instead.
    times: HashMap<usize, i64>,
    /// What went over to the player when a part of the game went back.
    stay: Vec<String>,
    /// Nothing is in the hidden folder any more.
    cleared: bool,
}

/// What is at `path`: something of the player's also where a link, a file or another drive is on the way to it.
fn at(dir: &Dir, path: &Path) -> io::Result<Option<Kind>> {
    match dir.kind(path) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR | libc::EXDEV)) => Ok(Some(Kind::Other)),
        // (A name the drive can't hold isn't there.)
        Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) => Ok(None),
        other => other,
    }
}

/// Remove what is at `path`, a folder only when it is empty.
fn away(dir: &Dir, path: &Path) -> io::Result<()> {
    if let None | Some(Kind::Other) = at(dir, path)? {
        return Ok(());
    }
    match dir.remove(path) {
        Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        other => other,
    }
}

fn above(path: &Path) -> impl Iterator<Item = &Path> {
    path.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty())
}

fn stage_name(id: &str) -> String {
    format!("{OURS}{id}")
}

/// `into`, made if need be, and what was made for that (outermost first).
fn make_into(into: &Path) -> io::Result<Vec<PathBuf>> {
    let mut made: Vec<PathBuf> =
        into.ancestors().take_while(|p| !p.exists() && !p.as_os_str().is_empty()).map(Path::to_path_buf).collect();
    made.reverse();
    std::fs::create_dir_all(into).inspect_err(|_| unmake(&made))?;
    Ok(made)
}

/// Only those with nothing in them.
fn unmake(made: &[PathBuf]) {
    for dir in made.iter().rev() {
        let _ = std::fs::remove_dir(dir);
    }
}

fn room(into: &Path, need: u64) -> Result<(), Stop> {
    match crate::saves::restore::free_space(into) {
        Some(free) if free < need => Err(Stop::Room(need, free)),
        _ => Ok(()),
    }
}

/// Whether a game could be copied, as far as the list the other PC told of says.
pub fn could_be(entries: &[Entry], main: &str, rom: bool) -> Result<(), Stop> {
    checked(entries.to_vec(), main, rom).map(drop)
}

fn not_among_prefixes(about: &About, main: &str) -> Result<(), Stop> {
    match !about.rom && is_where_prefixes_go(&about.into, main) {
        true => Err(Stop::Prefixes),
        false => Ok(()),
    }
}

fn checked(entries: Vec<Entry>, main: &str, rom: bool) -> Result<List, Stop> {
    if rom {
        only_a_rom(&entries).map_err(Stop::Odd)?;
    } else {
        only_a_pc_game(&entries).map_err(Stop::Odd)?;
    }
    let list = List::check(entries).map_err(Stop::Odd)?;
    let there = |e: &Entry| e.path == main && matches!(e.what, What::File { .. });
    // (A game that is a folder is started as that.)
    let is_it = |main: &str| !main.is_empty() && list.names_in(main).is_some();
    if !list.entries().iter().any(there) && !(rom && is_it(main)) {
        return Err(Stop::Odd(Odd::Path(main.into())));
    }
    // (One that doesn't show could be where a program keeps its settings.)
    if !rom && list.one_folder().is_none_or(|f| f.starts_with('.')) {
        return Err(Stop::Odd(Odd::NotAFolder));
    }
    Ok(list)
}

/// The folder that is never mixed with one of that name: a PC game's own, or an emulated game that is a folder.
/// (An emulated game's other files go into folders that games share.)
fn own_folder(main: &str, rom: bool) -> &str {
    if rom { main } else { main.split('/').next().unwrap_or(main) }
}

/// Whether the drive had no room for it.
fn is_full(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

/// Whether a line was written. Giving up goes on without one that a full drive has no room for.
fn noted(line: io::Result<()>) -> Result<bool, Stop> {
    match line {
        Err(e) if is_full(&e) => Ok(false),
        other => other.map(|()| true).map_err(failed),
    }
}

/// The files that are made to try the drive out, by names no list has: as they are, with the characters that some
/// drives can't hold, and as long as the longest name.
fn tries(list: &List) -> [String; 3] {
    let plain = format!("{OURS}try");
    let long = format!("{plain:x<0$}", list.longest().0);
    [plain.clone(), format!("{plain}{}", list.special()), long]
}

/// Whether the drive can hold every name and file of `list`, tried out in `stage`.
fn holds(stage: &Dir, list: &List) -> Result<(), Stop> {
    let try_name = |name: &str, other: &str| -> io::Result<bool> {
        stage.remove(name.as_ref())?;
        drop(stage.create(name.as_ref(), false)?);
        let there = stage.kind(other.as_ref())?.is_some();
        stage.remove_file(name.as_ref())?;
        Ok(there)
    };
    let special = list.special();
    let [plain, odd, long] = tries(list);
    if let Some((a, b)) = &list.alike
        && try_name(&plain, &plain.to_uppercase()).map_err(failed)?
    {
        return Err(Stop::Alike(a.clone(), b.clone()));
    }
    if !special.is_empty() && !try_name(&odd, &odd).unwrap_or(false) {
        return Err(Stop::Special(special));
    }
    match try_name(&long, &long) {
        Err(e) if e.raw_os_error() == Some(libc::ENAMETOOLONG) => {
            return Err(Stop::LongName(list.longest().1.to_string()));
        }
        other => drop(other.map_err(failed)?),
    }
    let any = |f: fn(&What) -> bool| list.entries().iter().any(|e| f(&e.what));
    let name: &OsStr = plain.as_ref();
    if any(|w| matches!(w, What::File { program: true, .. })) {
        // (One may be left of a try that was cut.)
        drop(stage.remove(name.as_ref()).and_then(|()| stage.create(name, true)).map_err(failed)?);
        cut_here();
        let starts = stage.starts(name).map_err(failed)?;
        stage.remove_file(name).map_err(failed)?;
        if !starts {
            return Err(Stop::NoPrograms);
        }
    }
    if any(|w| matches!(w, What::Link(_))) {
        stage.remove(name.as_ref()).map_err(failed)?;
        match stage.link(".", name).inspect(|()| cut_here()) {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EPERM | libc::ENOTSUP | libc::ENOSYS)) => {
                return Err(Stop::NoLinks);
            }
            other => other.and_then(|()| stage.remove_file(name)).map_err(failed)?,
        }
    }
    let most = stage.largest_file();
    match list.entries().iter().find(|e| e.size() > most) {
        Some(e) => Err(Stop::LargeFile(e.path.clone())),
        None => Ok(()),
    }
}

/// What is moved to its place with one rename each. `ours`: what was already, while it is being put there.
fn moves(
    list: &List,
    (main, rom): (&str, bool),
    stage: &Dir,
    base: &Dir,
    ours: Option<&HashSet<String>>,
) -> Result<Vec<String>, Stop> {
    let mut found = vec![];
    let mut left = vec![String::new()];
    let own = own_folder(main, rom);
    // (Also when that was written down and never came to be: then what is there is another one.)
    let half = |folder: &str| {
        let its = |e: &&Entry| e.what != What::Folder && Path::new(&e.path).starts_with(folder);
        list.entries().iter().filter(its).any(|e| matches!(at(stage, e.path.as_ref()), Ok(None)))
    };
    while let Some(folder) = left.pop() {
        let new = ours
            .is_some_and(|o| o.contains(&folder) || above(folder.as_ref()).any(|a| o.contains(&*a.to_string_lossy())));
        for name in list.names_in(&folder).unwrap_or_default() {
            let path = if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") };
            let there = at(base, path.as_ref()).map_err(failed)?;
            let moved = ours.is_some() && at(stage, path.as_ref()).map_err(failed)?.is_none();
            // (A game that is a folder isn't mixed with another one of that name.)
            let mixes = path != own || (ours.is_some_and(|o| o.contains(&path)) && half(&path));
            match there {
                None if moved => return Err(Stop::Again),
                // All that is in that folder would be taken for a game, and could be copied as one.
                None if rom && !new && marks_a_game(name) => {
                    return Err(if folder.is_empty() { Stop::Odd(Odd::NotARom(path)) } else { Stop::Taken(folder) });
                }
                None => found.push(path),
                Some(_) if moved => {}
                Some(Kind::Folder { .. }) if mixes && list.names_in(&path).is_some() => left.push(path),
                Some(_) => return Err(Stop::Taken(path)),
            }
        }
    }
    Ok(found)
}

/// What was put in its place, or was about to be.
struct Placed(HashSet<PathBuf>);

impl Placed {
    fn has(&self, path: &Path) -> bool {
        self.0.contains(path) || above(path).any(|a| self.0.contains(a))
    }
}

impl Copy {
    /// A new one. Nothing of it stays when it can't begin.
    pub fn start(data: &Path, about: About, entries: Vec<Entry>) -> Result<Copy, Stop> {
        let list = checked(entries, &about.main, about.rom)?;
        not_among_prefixes(&about, &about.main)?;
        if !about.into.is_absolute() {
            return Err(Stop::NoFolder(about.into));
        }
        #[cfg(test)]
        crate::test_support::only_temporary(&about.into);
        room(&about.into, list.bytes().saturating_add(list.around()).saturating_add(MARGIN))?;
        let into = about.into.clone();
        let made = make_into(&into).map_err(failed)?;
        let started = (|| {
            let base = Dir::open(&into).map_err(failed)?;
            if !base.can() {
                return Err(Stop::OldLinux);
            }
            moves(&list, (&about.main, about.rom), &base, &base, None)?;
            let journal = Journal::start(data, about, list.entries().to_vec(), made.clone()).map_err(failed)?;
            cut_here();
            let name = stage_name(&journal.head.id);
            let stage = match base.make_dir(name.as_ref()).and_then(|()| base.dir(name.as_ref())) {
                Ok(s) => s,
                Err(e) => {
                    let _ = base.remove_dir(name.as_ref());
                    let _ = journal.forget();
                    return Err(failed(e));
                }
            };
            cut_here();
            let mut copy = Copy::new(list, journal, base, stage);
            copy.begin().inspect_err(|_| {
                if copy.clear().is_ok() {
                    let _ = copy.journal.forget();
                }
            })?;
            Ok(copy)
        })();
        if started.is_err() {
            unmake(&made);
        }
        started
    }

    fn new(list: List, journal: Journal, base: Dir, stage: Dir) -> Copy {
        Copy {
            list,
            journal,
            base,
            stage,
            blocks: HashMap::new(),
            got: 0,
            at: (0, 0),
            open: None,
            phase: Phase::New,
            placed: vec![],
            claimed: vec![],
            times: HashMap::new(),
            stay: vec![],
            cleared: false,
        }
    }

    /// The hidden folder is there: whether the drive will do, and it is written down once the folder is there for good.
    fn begin(&mut self) -> Result<(), Stop> {
        holds(&self.stage, &self.list)?;
        self.base.sync().map_err(failed)?;
        self.journal.made().map_err(failed)?;
        self.phase = Phase::Getting;
        cut_here();
        Ok(())
    }

    /// One that was cut. What is there is read again; `on` hears how much was, and says whether to go on.
    pub fn go_on(data: &Path, id: &str, on: &mut dyn FnMut(u64) -> bool) -> Result<Copy, Stop> {
        let (mut copy, blocks) = Copy::open(data, id)?;
        match copy.phase {
            Phase::GivingUp => return Err(Stop::GivenUp),
            Phase::New | Phase::Getting | Phase::Placing if copy.cleared => return Err(Stop::GivenUp),
            Phase::Placing | Phase::Done => return Ok(copy),
            Phase::New | Phase::Getting => {}
        }
        if copy.about().rom {
            only_a_rom(copy.entries()).map_err(Stop::Odd)?;
        }
        // (Before the long reading: a name that was taken meanwhile ends it.)
        moves(&copy.list, copy.starts(), &copy.base, &copy.base, None)?;
        if copy.phase == Phase::New {
            copy.begin()?;
        }
        copy.read_again(blocks, on)?;
        copy.clear_gone()?;
        copy.has_room()?;
        Ok(copy)
    }

    /// … as its notes say, nothing looked at.
    fn open(data: &Path, id: &str) -> Result<(Copy, Blocks), Stop> {
        let (journal, log) = Journal::open(data, id).map_err(failed)?;
        let about = &journal.head.about;
        let list = List::check(journal.head.entries.clone()).map_err(Stop::Odd)?;
        let no_folder = || Stop::NoFolder(about.into.clone());
        let base = Dir::open(&about.into).map_err(|_| no_folder())?;
        if !base.can() {
            return Err(Stop::OldLinux);
        }
        let name = stage_name(id);
        if at(&base, name.as_ref()).map_err(failed)?.is_none() {
            // Another folder than it was, where a drive isn't plugged in: nothing is begun anew there, nor taken for
            // gone. Unless nothing is in the hidden folder any more.
            if !log.cleared && log.phase != Phase::Done {
                return Err(no_folder());
            }
            base.make_dir(name.as_ref()).map_err(failed)?;
        }
        let stage = base.dir(name.as_ref()).map_err(failed)?;
        let mut copy = Copy::new(list, journal, base, stage);
        (copy.phase, copy.placed, copy.claimed, copy.times) = (log.phase, log.placed, log.claimed, log.times);
        (copy.stay, copy.cleared) = (log.stay, log.cleared);
        Ok((copy, log.blocks))
    }

    /// Give up one that isn't open. [`Stop::NoFolder`]: what it made can't be reached now ([`forget`] leaves it).
    pub fn cancel_it(data: &Path, id: &str) -> Result<Vec<String>, Stop> {
        match Copy::open(data, id) {
            Ok((copy, _)) => copy.cancel(),
            Err(e @ Stop::NoFolder(_)) => {
                let (journal, log) = Journal::open(data, id).map_err(failed)?;
                // (Cut as it began, or at the very end: at most an empty folder stays.)
                if log.phase != Phase::New && !log.cleared {
                    return Err(e);
                }
                journal.forget().map_err(failed)?;
                unmake(&journal.head.made);
                Ok(vec![])
            }
            Err(e) => Err(e),
        }
    }

    /// Keep those of `blocks` that are really there.
    fn read_again(&mut self, blocks: Blocks, on: &mut dyn FnMut(u64) -> bool) -> Result<(), Stop> {
        let mut all: Vec<_> = blocks.into_iter().collect();
        all.sort_unstable();
        let (mut file, mut buf, mut read) = (None, vec![], 0);
        for ((n, block), hash) in all {
            let Some(e) = self.list.entries().get(n) else { continue };
            let from = block.saturating_mul(BLOCK);
            let size = e.size().saturating_sub(from).min(BLOCK);
            if size == 0 {
                continue;
            }
            if file.as_ref().is_none_or(|(f, _)| *f != n) {
                file = Some((n, self.stage.file(e.path.as_ref()).ok()));
            }
            buf.resize(size as usize, 0);
            let there = file.as_ref().and_then(|(_, f)| f.as_ref());
            if there.is_some_and(|f| f.read_exact_at(&mut buf, from).is_ok())
                && Hash::from(Sha256::digest(&buf)) == hash
            {
                self.blocks.insert((n, block), hash);
                self.got += size;
            }
            read += size;
            if !on(read) {
                return Err(Stop::Stopped);
            }
        }
        Ok(())
    }

    /// Whether there is room for what is still missing.
    pub fn has_room(&self) -> Result<(), Stop> {
        if let Phase::Placing | Phase::Done = self.phase {
            return Ok(());
        }
        room(&self.about().into, self.needs())
    }

    fn needs(&self) -> u64 {
        match self.list.bytes() - self.got {
            0 => PLACING,
            left => left.saturating_add(self.list.around()).saturating_add(MARGIN),
        }
    }

    pub fn about(&self) -> &About {
        &self.journal.head.about
    }

    /// What starts it, and whether it is an emulated game.
    fn starts(&self) -> (&str, bool) {
        (&self.about().main, self.about().rom)
    }

    pub fn id(&self) -> &str {
        &self.journal.head.id
    }

    pub fn entries(&self) -> &[Entry] {
        self.list.entries()
    }

    /// How much is there: (bytes, of).
    pub fn progress(&self) -> (u64, u64) {
        let all = self.list.bytes();
        if let Phase::Placing | Phase::Done = self.phase { (all, all) } else { (self.got, all) }
    }

    /// The next piece that is missing. None: all of it is there.
    pub fn next(&mut self) -> Option<Want> {
        let (at, want) = self.missing(self.at);
        self.at = at;
        want
    }

    /// The first block that is missing from `at` on.
    fn missing(&self, mut at: (usize, u64)) -> ((usize, u64), Option<Want>) {
        if self.phase != Phase::Getting {
            return (at, None);
        }
        while let Some(e) = self.list.entries().get(at.0) {
            let from = at.1 * BLOCK;
            if from >= e.size() {
                at = (at.0 + 1, 0);
            } else if self.blocks.contains_key(&at) {
                at.1 += 1;
            } else {
                return (at, Some(Want { file: at.0, from, size: (e.size() - from).min(BLOCK) as usize }));
            }
        }
        (at, None)
    }

    /// The next pieces that are missing, to be asked for at once and [`Copy::put`] in this order.
    pub fn wants(&self) -> Vec<Want> {
        let (mut wants, mut room, mut from) = (vec![], BLOCK as usize, self.at);
        while wants.len() < AT_ONCE
            && let (at, Some(w)) = self.missing(from)
            && let Some(less) = room.checked_sub(w.size)
        {
            wants.push(w);
            (room, from) = (less, (at.0, at.1 + 1));
        }
        wants
    }

    /// `bytes` are what was asked for with `want`.
    pub fn put(&mut self, want: Want, bytes: &[u8]) -> Result<(), Stop> {
        if Some(want) != self.next() || bytes.len() != want.size {
            return Err(Stop::Failed("another piece came than was asked for".into()));
        }
        let needs = self.needs();
        self.write(want, bytes).map_err(|e| match () {
            _ if is_full(&e) => {
                let free = crate::saves::restore::free_space(&self.about().into).unwrap_or(0);
                Stop::Room(needs, free)
            }
            _ => failed(e),
        })?;
        let hash = Hash::from(Sha256::digest(bytes));
        self.journal.block(self.at, &hash).map_err(failed)?;
        self.blocks.insert(self.at, hash);
        self.got += want.size as u64;
        Ok(())
    }

    fn write(&mut self, want: Want, bytes: &[u8]) -> io::Result<()> {
        if self.open.as_ref().is_none_or(|(n, _)| *n != want.file) {
            // (Little by little, so that a large game isn't all written in one go at the end. Not for a small file: a
            // game can have many of them, and each would be waited for.)
            if let Some((n, f)) = self.open.take()
                && self.list.entries()[n].size() >= LARGE
            {
                f.sync_data()?;
            }
            let file = self.open_or_make(want.file)?;
            self.open = Some((want.file, file));
        }
        let Some((_, f)) = &self.open else { return Ok(()) };
        f.write_all_at(bytes, want.from)
    }

    fn open_or_make(&self, n: usize) -> io::Result<File> {
        let e = &self.list.entries()[n];
        let path = Path::new(&e.path);
        match self.stage.file(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            other => return other,
        }
        let dir = self.stage.make_dirs(path.parent().unwrap_or(Path::new("")))?;
        let program = matches!(e.what, What::File { program: true, .. });
        dir.create(path.file_name().unwrap_or_default(), program)
    }

    /// The other PC's files changed: `entries` are what the game is now. What is there of files that are still the
    /// same stays.
    pub fn relist(&mut self, entries: Vec<Entry>, main: String) -> Result<(), Stop> {
        if self.phase != Phase::Getting {
            // (All of it was there: the game as it was then.)
            return Ok(());
        }
        // All that can go wrong comes first: until the new list is written down, the copy is as it was.
        let list = checked(entries, &main, self.about().rom)?;
        not_among_prefixes(self.about(), &main)?;
        moves(&list, (&main, self.about().rom), &self.base, &self.base, None)?;
        holds(&self.stage, &list)?;
        self.open = None;
        let now: HashMap<&str, (usize, &What)> =
            list.entries().iter().enumerate().map(|(n, e)| (e.path.as_str(), (n, &e.what))).collect();
        let (mut new_number, mut gone) = (HashMap::new(), vec![]);
        for (n, e) in self.list.entries().iter().enumerate() {
            match now.get(e.path.as_str()) {
                Some((new, what)) if **what == e.what => drop(new_number.insert(n, *new)),
                _ => gone.push(e.path.clone()),
            }
        }
        let kept: HashMap<_, _> =
            self.blocks.iter().filter_map(|((n, b), h)| Some(((*new_number.get(n)?, *b), *h))).collect();
        let size = |(n, b): &(usize, u64)| (list.entries()[*n].size() - b * BLOCK).min(BLOCK);
        let got: u64 = kept.keys().map(size).sum();
        room(&self.about().into, (list.bytes() - got).saturating_add(list.around()).saturating_add(MARGIN))?;
        self.journal.relist(list.entries().to_vec(), main, &kept, gone, &self.stay).map_err(failed)?;
        (self.list, self.blocks, self.got, self.at) = (list, kept, got, (0, 0));
        cut_here();
        self.clear_gone()
    }

    /// Remove from the hidden folder what is of an earlier list, unless something of it was got since.
    fn clear_gone(&mut self) -> Result<(), Stop> {
        let gone = &self.journal.head.gone;
        if gone.is_empty() {
            return Ok(());
        }
        let got: HashSet<&str> = self.blocks.keys().map(|(n, _)| self.list.entries()[*n].path.as_str()).collect();
        for path in gone.iter().filter(|p| !got.contains(p.as_str())) {
            for p in Some(Path::new(path)).into_iter().chain(above(Path::new(path))) {
                // (On the way to it there may be a file of the new list.)
                if p == Path::new(path) || matches!(at(&self.stage, p), Ok(Some(Kind::Folder { .. }))) {
                    away(&self.stage, p).map_err(failed)?;
                }
            }
            cut_here();
        }
        // (Before the names are forgotten: a power cut could bring the files back.)
        self.base.sync().map_err(failed)?;
        // (The next list's is only what that one doesn't have: otherwise it would grow with each.)
        self.journal.head.gone.clear();
        Ok(())
    }

    /// What this copy made in the hidden folder goes.
    fn empty(&self) -> Result<(), Stop> {
        // (A name the drive can't hold isn't there either.)
        let goes = |path: &Path| match away(&self.stage, path) {
            Err(e) if e.raw_os_error() != Some(libc::EINVAL) => Err(failed(e)),
            _ => Ok(()),
        };
        let files = self.list.entries().iter().filter(|e| e.what != What::Folder && self.phase != Phase::Done);
        files.map(|e| Path::new(&e.path)).try_for_each(goes)?;
        tries(&self.list).iter().map(Path::new).try_for_each(goes)?;
        for path in self.journal.head.gone.iter().map(Path::new) {
            Some(path).into_iter().chain(above(path)).try_for_each(goes)?;
        }
        self.list.folders().into_iter().rev().map(Path::new).try_for_each(goes)?;
        cut_here();
        Ok(())
    }

    /// … and that folder. (Something else in it isn't this copy's: then it stays.)
    fn clear(&mut self) -> Result<(), Stop> {
        self.empty()?;
        // Only now it may be missing: before, that would mean that its drive isn't there.
        self.base.sync().map_err(failed)?;
        if !noted(self.journal.cleared())? && self.phase != Phase::Done {
            // (Of one that was only just begun, it may be missing too.)
            noted(self.journal.anew())?;
        }
        self.cleared = true;
        cut_here();
        match self.base.remove_dir(stage_name(self.id()).as_ref()) {
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => {
                log::warn!("sharing: the hidden folder of a copy stays, as something else is in it");
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
            _ => {}
        }
        // (Before it is forgotten: nobody would look for it any more.)
        self.base.sync().map_err(failed)?;
        cut_here();
        Ok(())
    }

    /// All of it is there: put it in its place. The way to what starts the game, once it is done.
    /// [`Stop::Again`]: something is missing after all, and is asked for next.
    pub fn finish(&mut self) -> Result<PathBuf, Stop> {
        if self.phase == Phase::Getting {
            if self.next().is_some() {
                return Err(Stop::Again);
            }
            self.complete()?;
            // (Looked at when it began, but that may be days ago.)
            self.has_room()?;
            moves(&self.list, self.starts(), &self.stage, &self.base, None)?;
            self.stage.sync().map_err(failed)?;
            cut_here();
            self.journal.placing(&self.times).map_err(failed)?;
            self.phase = Phase::Placing;
            cut_here();
        }
        if self.phase == Phase::Placing {
            if let Err(e) = self.place() {
                if let Err(other) = self.back() {
                    log::warn!("sharing: a copy couldn't be taken back for now: {other:?}");
                }
                return Err(e);
            }
            self.base.sync().map_err(failed)?;
            cut_here();
            self.journal.done().map_err(failed)?;
            self.phase = Phase::Done;
            cut_here();
        }
        if self.phase != Phase::Done {
            return Err(Stop::GivenUp);
        }
        let main = self.about().into.join(&self.about().main);
        // (Left behind, it would only be found done once more.)
        if let Err(e) = self.clear().and_then(|()| self.journal.forget().map_err(failed)) {
            log::warn!("sharing: the notes on a copy that is done stay: {e:?}");
        }
        Ok(main)
    }

    /// Each file has its size and time, and what has no bytes to be got is made.
    fn complete(&mut self) -> Result<(), Stop> {
        self.open = None;
        self.times.clear();
        let (mut lost, mut licensed) = (HashSet::new(), None);
        for (n, e) in self.list.entries().iter().enumerate() {
            let path = Path::new(&e.path);
            match &e.what {
                What::File { size, time, .. } => {
                    let file = self.open_or_make(n).map_err(failed)?;
                    let there = file.metadata().map_err(failed)?.len();
                    if there > *size {
                        file.set_len(*size).map_err(failed)?;
                    } else if there < *size {
                        lost.insert(n);
                    } else if self.about().rom && edat::is_one(&e.path) && !is_data(&file, &e.path) {
                        // (The other PC looks at it too, but it isn't trusted.)
                        licensed.get_or_insert((n, e.path.clone()));
                    }
                    // (Best effort: a time the drive can't hold is no reason to do without the game.)
                    if let Some(t) = u64::try_from(*time).ok().map(Duration::from_nanos) {
                        let _ = file.set_modified(SystemTime::UNIX_EPOCH + t);
                    }
                    if let Some(Kind::File { time: now, .. }) = self.stage.kind(path).map_err(failed)?
                        && now.abs_diff(*time) > ABOUT_THEN
                    {
                        self.times.insert(n, now);
                    }
                }
                What::Folder => drop(self.stage.make_dirs(path).map_err(failed)?),
                What::Link(_) => {}
            }
        }
        if let Some((n, path)) = licensed {
            self.lose(|m| m == n);
            return Err(Stop::Odd(Odd::NotARom(path)));
        }
        if !lost.is_empty() {
            self.lose(|n| lost.contains(&n));
            return Err(Stop::Again);
        }
        // Last, so that nothing was ever written through one.
        for e in self.list.entries() {
            let What::Link(to) = &e.what else { continue };
            let path = Path::new(&e.path);
            if self.stage.kind(path).map_err(failed)?.is_none() {
                let dir = self.stage.make_dirs(path.parent().unwrap_or(Path::new(""))).map_err(failed)?;
                dir.link(to, path.file_name().unwrap_or_default()).map_err(failed)?;
            } else if self.stage.link_says(path).map_err(failed)? != to.as_str() {
                return Err(Stop::Failed(format!("{} is something else", e.path)));
            }
        }
        Ok(())
    }

    /// The blocks of these files have to be got again.
    fn lose(&mut self, which: impl Fn(usize) -> bool) {
        self.blocks.retain(|(n, _), _| !which(*n));
        let size = |(n, b): &(usize, u64)| (self.list.entries()[*n].size() - b * BLOCK).min(BLOCK);
        self.got = self.blocks.keys().map(size).sum();
        self.at = (0, 0);
    }

    /// Whether entry `n` is in `dir` as it was put there.
    fn untouched(&self, n: usize, dir: &Dir) -> io::Result<bool> {
        let e = &self.list.entries()[n];
        let path = Path::new(&e.path);
        Ok(match (&e.what, at(dir, path)?) {
            (What::File { size, time, .. }, Some(Kind::File { size: is, time: then, .. })) => {
                is == *size && then.abs_diff(*self.times.get(&n).unwrap_or(time)) <= ABOUT_THEN
            }
            (What::Link(to), Some(Kind::Link { .. })) => dir.link_says(path)? == to.as_str(),
            _ => false,
        })
    }

    /// What a cut in the middle of a move left on drives that can't do it in one step: an empty file that only took
    /// the name, or the file under both its names. The one in the hidden folder is what stays.
    fn settle(&mut self) -> io::Result<()> {
        if self.claimed.is_empty() {
            return Ok(());
        }
        let numbers: HashMap<&str, usize> =
            self.list.entries().iter().enumerate().map(|(n, e)| (e.path.as_str(), n)).collect();
        for claimed in &self.claimed {
            let path = Path::new(claimed);
            let (Some(own), Some(there)) = (at(&self.stage, path)?, at(&self.base, path)?) else { continue };
            // (Some drives have another number for each name.)
            let n = numbers.get(claimed.as_str()).copied();
            let second = own == there || n.map_or(Ok(false), |n| self.untouched(n, &self.base))?;
            if second || matches!(there, Kind::File { size: 0, .. }) {
                self.base.remove(path)?;
            }
        }
        Ok(())
    }

    /// The folders that were put in their place go again, where nothing is in them.
    fn folders_back(&self) -> Result<(), Stop> {
        let placed = self.placed();
        for f in self.list.folders().iter().rev().map(Path::new).filter(|f| placed.has(f)) {
            // (Not a file that has the folder's place by now.)
            if let Some(Kind::Folder { .. }) = at(&self.base, f).map_err(failed)? {
                away(&self.base, f).map_err(failed)?;
            }
        }
        Ok(())
    }

    fn placed(&self) -> Placed {
        Placed(self.placed.iter().map(PathBuf::from).collect())
    }

    /// Each file is in the hidden folder or in its place. (A folder is moved at once, whatever is missing in it.)
    fn is_whole(&self) -> Result<(), Stop> {
        let placed = self.placed();
        for path in self.list.entries().iter().filter(|e| e.what != What::Folder).map(|e| Path::new(&e.path)) {
            let there = |dir: &Dir| at(dir, path).map(|k| k.is_some()).map_err(failed);
            if !there(&self.stage)? && !(placed.has(path) && there(&self.base)?) {
                return Err(Stop::Again);
            }
        }
        Ok(())
    }

    fn place(&mut self) -> Result<(), Stop> {
        self.settle().map_err(failed)?;
        // (Empty ones are left of going back, which was cut.)
        self.folders_back()?;
        // (Going back, which was cut, may have removed them, as they are only made again.)
        for e in self.list.entries().iter().filter(|e| e.what == What::Folder) {
            let path = Path::new(&e.path);
            let gone = |d: &Dir| at(d, path).map(|k| k.is_none()).map_err(failed);
            if gone(&self.stage)? && gone(&self.base)? {
                self.stage.make_dirs(path).map_err(failed)?;
            }
        }
        let main = self.about().main.clone();
        let ours: HashSet<String> = self.placed.iter().cloned().collect();
        let mut all = moves(&self.list, self.starts(), &self.stage, &self.base, Some(&ours))?;
        self.is_whole()?;
        all.sort_by_key(|p| main == *p || main.strip_prefix(p.as_str()).is_some_and(|r| r.starts_with('/')));
        for path in all {
            self.journal.place(&path).map_err(failed)?;
            self.placed.push(path.clone());
            cut_here();
            let (journal, claimed) = (&mut self.journal, &mut self.claimed);
            let mut claim = || -> io::Result<()> {
                if !claimed.contains(&path) {
                    journal.claim(&path)?;
                    claimed.push(path.clone());
                }
                Ok(())
            };
            let mut moved = self.stage.move_to(&self.base, path.as_ref(), &mut claim);
            if moved.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::Unsupported) {
                claim().map_err(failed)?;
                moved = self.stage.claim_and_move(&self.base, path.as_ref());
            }
            // (What is there is the player's, also when it is empty.)
            if moved.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists) && self.claimed.contains(&path) {
                self.claimed.retain(|p| *p != path);
                self.journal.unclaim(&path).map_err(failed)?;
            }
            moved.map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotADirectory => {
                    Stop::Taken(path.clone())
                }
                _ => failed(e),
            })?;
            cut_here();
        }
        Ok(())
    }

    /// Each file that is in its place as it was put there goes back to the hidden folder. The others are the player's
    /// by now, and are noted for [`Copy::cancel`] to name. Which files the hidden folder doesn't have then.
    /// `for_good`: what a full drive can't take back there goes altogether.
    fn bring_back(&mut self, for_good: bool) -> Result<HashSet<usize>, Stop> {
        self.settle().map_err(failed)?;
        let (placed, mut lost) = (self.placed(), HashSet::new());
        for (n, e) in self.list.entries().iter().enumerate().filter(|(_, e)| e.what != What::Folder) {
            let path = Path::new(&e.path);
            let own = at(&self.stage, path).map_err(failed)?.is_some();
            let same = placed.has(path) && self.untouched(n, &self.base).map_err(failed)?;
            if same && !own {
                // (Not removed there straight away: after a cut, only what the hidden folder has tells this copy's
                // files from the same ones that the player put there since.)
                let made = self.stage.make_dirs(path.parent().unwrap_or(Path::new("")));
                match made.and_then(|_| self.base.move_back(&self.stage, path)) {
                    Err(e) if for_good && is_full(&e) => {
                        self.base.remove(path).map_err(failed)?;
                        lost.insert(n);
                    }
                    other => other.map_err(failed)?,
                }
                cut_here();
                if self.claimed.contains(&e.path) {
                    self.claimed.retain(|p| *p != e.path);
                    noted(self.journal.unclaim(&e.path))?;
                }
                continue;
            }
            if !own {
                lost.insert(n);
            }
            // (In both: another one of the player's, or a drive that was pulled out shows it twice.)
            let theirs = same || (!own && placed.has(path) && at(&self.base, path).map_err(failed)?.is_some());
            if theirs && !self.stay.contains(&e.path) {
                self.stay.push(e.path.clone());
            }
        }
        self.folders_back()?;
        self.base.sync().map_err(failed)?;
        cut_here();
        Ok(lost)
    }

    /// It couldn't all be put in its place: the copy waits as a whole again.
    fn back(&mut self) -> Result<(), Stop> {
        let lost = self.bring_back(false)?;
        self.journal.back(&self.stay).map_err(failed)?;
        (self.phase, self.cleared) = (Phase::Getting, false);
        (self.placed, self.claimed, self.times) = Default::default();
        for (n, e) in self.list.entries().iter().enumerate().filter(|(n, _)| !lost.contains(n)) {
            // (All of it was there when it was put in its place; the hashes aren't needed any more.)
            for b in 0..e.size().div_ceil(BLOCK) {
                self.blocks.entry((n, b)).or_insert([0; 32]);
            }
        }
        self.lose(|n| lost.contains(&n));
        cut_here();
        Ok(())
    }

    /// Given up: what this copy made goes, and nothing else. What was in its place already and was changed since stays
    /// there: these files. An error: it isn't all gone yet, and this can be called again ([`Copy::cancel_it`]).
    pub fn cancel(mut self) -> Result<Vec<String>, Stop> {
        self.open = None;
        if self.phase != Phase::Done {
            let mut said = noted(self.journal.give_up())?;
            cut_here();
            if !self.placed.is_empty() {
                self.bring_back(true)?;
                // From now on nothing outside the hidden folder is this copy's: a file that is put there later isn't.
                said &= noted(self.journal.out(&self.stay))?;
                (self.placed, self.claimed) = Default::default();
                cut_here();
            }
            if !said {
                // No room to say so. Before anything goes, the notes do: they would tell of files that aren't there
                // any more. After a cut it is a copy of which nothing was got yet.
                noted(self.journal.nothing_got())?;
                cut_here();
                noted(self.journal.give_up())?;
            }
            self.phase = Phase::GivingUp;
        }
        self.clear()?;
        self.journal.forget().map_err(failed)?;
        cut_here();
        if self.phase == Phase::GivingUp {
            unmake(&self.journal.head.made);
        }
        // (Those that went since aren't there to be named.)
        let there = |p: &String| self.phase != Phase::Done && !matches!(at(&self.base, p.as_ref()), Ok(None));
        let mut stay = std::mem::take(&mut self.stay);
        stay.retain(there);
        Ok(stay)
    }
}

/// Know nothing more of a copy whose folder can't be reached. What it made there stays.
pub fn forget(data: &Path, id: &str) -> Result<(), Stop> {
    let (journal, _) = Journal::open(data, id).map_err(failed)?;
    journal.forget().map_err(failed)
}

#[cfg(test)]
mod tests;
