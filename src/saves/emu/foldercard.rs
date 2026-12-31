//! A PlayStation 2 memory card that PCSX2 keeps as a folder: a folder for each save right in it, and one file of
//! the card's own, its first block. PCSX2 finds the saves by looking, so nothing else says which there are. Beside
//! a save's files it keeps notes of its own there: their order and dates (`_pcsx2_index`), and what a file's name
//! can't hold (`_pcsx2_meta`).

use super::ps2card::{self, Save};
use crate::saves::archive::{self, FileRec, Index};
use crate::saves::walk::{self, Kind};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Error, ErrorKind, Read, Result};
use std::path::{Component, Path, PathBuf};
use yaml_rust2::parser::{Event, Parser};

/// The card's first block. Without a whole one a game sees a card that isn't formatted, whatever saves are there.
const SUPERBLOCK: &str = "_pcsx2_superblock";
const SUPERBLOCK_LEN: usize = 8192;
/// PCSX2's note of a folder's files.
const NOTE: &str = "_pcsx2_index";
/// … never this large.
pub const MAX_NOTE: u64 = 1024 * 1024;
/// How its own names start. A folder right in the card with one is no save (`_pcsx2_deleted_…`: one that was
/// deleted, which it never looks at again).
const ITS_OWN: &str = "_pcsx2_";
/// Folders in folders, and files: more than any card has.
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 20_000;

/// What a card has in it, by their places there: only what belongs to it ([`belongs`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub files: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
}

/// The save's folder that `rel`, a place in the card, is in.
fn save_of(rel: &Path) -> Option<&str> {
    let mut parts = rel.components();
    let (Some(Component::Normal(first)), Some(_)) = (parts.next(), parts.next()) else { return None };
    first.to_str().filter(|f| !f.starts_with(ITS_OWN))
}

/// `rel` is the place of a file of the card's: its first block, or one in a save's folder. What else lies there
/// PCSX2 doesn't look at either.
pub fn belongs(rel: &Path) -> bool {
    rel == Path::new(SUPERBLOCK) || save_of(rel).is_some()
}

/// The folder `dir` is such a card, also one whose first block was lost.
pub fn is_card(dir: &Path) -> bool {
    let saves = || std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_FILES);
    walk::kind_of(&dir.join(SUPERBLOCK)) == Kind::File
        || saves().any(|e| {
            !e.file_name().to_string_lossy().starts_with(ITS_OWN) && walk::kind_of(&e.path().join(NOTE)) == Kind::File
        })
}

/// All of the card `dir`; nothing when it isn't there. Err: something of it can't be read, or can't be in a backup
/// (a link, a name that isn't text). A card is taken whole or not at all.
pub fn list(dir: &Path) -> Result<Listed> {
    let mut out = Listed::default();
    match walk::kind_of(dir) {
        Kind::Dir => list_in(dir, Path::new(""), 0, &mut out)?,
        Kind::Missing if dir.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) => {}
        _ => return Err(Error::other("not a folder")),
    }
    out.files.sort();
    out.folders.sort();
    Ok(out)
}

fn list_in(dir: &Path, rel: &Path, depth: usize, out: &mut Listed) -> Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let (name, at) = (e.file_name(), rel.join(e.file_name()));
        // (Right in the card: what PCSX2 doesn't look at.)
        let other = depth == 0 && name != SUPERBLOCK && name.to_string_lossy().starts_with(ITS_OWN);
        let other = other || crate::saves::restore::is_stage(&name);
        if other || depth == 0 && name != SUPERBLOCK && !e.path().is_dir() {
            continue;
        }
        if name.to_str().is_none() || depth > MAX_DEPTH || out.files.len() + out.folders.len() > MAX_FILES {
            return Err(Error::other("more than a memory card has"));
        }
        match walk::kind_of(&e.path()) {
            Kind::File => out.files.push(at),
            Kind::Dir if name != SUPERBLOCK => {
                list_in(&e.path(), &at, depth + 1, out)?;
                out.folders.push(at);
            }
            _ => return Err(Error::other("neither a file nor a folder")),
        }
    }
    Ok(())
}

/// Every file of a card with the checksum of what is in it.
pub type Sums = BTreeMap<PathBuf, String>;

/// Those of the card `dir`; none when it isn't there.
pub fn sums(dir: &Path) -> Result<Sums> {
    let sum = |rel: PathBuf| {
        let sum = archive::sha_file(&dir.join(&rel)).ok_or_else(|| Error::other("a file can't be read"))?;
        Ok((rel, sum))
    };
    list(dir)?.files.into_iter().map(sum).collect()
}

/// Those in the backup `index` of the card `dir`. None: it is of something else.
pub fn in_backup(dir: &Path, index: &Index) -> Option<Sums> {
    let on_it = |f: &FileRec| {
        let rel = archive::plain_rel(&f.rel)?.strip_prefix(dir.file_name()?).ok()?.to_path_buf();
        belongs(&rel).then(|| (rel, f.sha256.clone()))
    };
    index.files.iter().map(on_it).collect::<Option<Sums>>().filter(|all| !all.is_empty())
}

/// The saves among `files` of a card, each a place there, a size, and what tells a version of it from another.
pub fn saves<'a>(files: impl Iterator<Item = (&'a Path, u64, &'a str)>) -> Vec<Save> {
    let mut all: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for (rel, size, sum) in files {
        let Some(folder) = save_of(rel) else { continue };
        let name = rel.strip_prefix(folder).unwrap_or(rel).to_string_lossy().into_owned();
        let version = sum.get(..16).and_then(|s| u64::from_str_radix(s, 16).ok()).unwrap_or_default().to_be_bytes();
        all.entry(folder.to_string()).or_default().push((name, size.min(u32::MAX.into()) as u32, version));
    }
    let save = |(folder, mut files): (String, Vec<_>)| {
        files.sort();
        Save { folder, files }
    };
    all.into_iter().map(save).collect()
}

/// The saves on the card `dir`, as they are now.
pub fn read(dir: &Path) -> Result<Vec<Save>> {
    let sums = sums(dir)?;
    let size = |rel: &Path| dir.join(rel).symlink_metadata().map(|m| m.len());
    let files = sums.iter().map(|(rel, sum)| Ok((rel.as_path(), size(rel)?, sum.as_str())));
    Ok(saves(files.collect::<Result<Vec<_>>>()?.into_iter()))
}

/// Which saves are on the card `dir`. What is in them isn't read, so they can't be compared.
pub fn names(dir: &Path) -> Result<Vec<Save>> {
    let all = list(dir)?;
    Ok(saves(all.files.iter().map(|f| (f.as_path(), 0, ""))))
}

/// When something on the card `dir` was last written, or deleted.
pub fn written(dir: &Path) -> Option<std::time::SystemTime> {
    let all = list(dir).ok()?;
    let at = |rel: &PathBuf| dir.join(rel).symlink_metadata().ok()?.modified().ok();
    all.files.iter().chain(&all.folders).filter_map(at).max()
}

/// What of a card was being written when that broke off, as far as it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    /// Games see a card that isn't formatted.
    pub card: bool,
    /// The saves' folders where it shows.
    pub saves: HashSet<String>,
}

/// … of the card with these `files`. `read`: what is in one of them.
pub fn damage(files: &[PathBuf], mut read: impl FnMut(&Path) -> Option<Vec<u8>>) -> Damage {
    let block = has_block(files).then(|| read(Path::new(SUPERBLOCK))).flatten();
    let mut out = Damage { card: !block.is_some_and(|b| is_formatted(&b)), ..Default::default() };
    for note in files.iter().filter(|f| f.file_name().is_some_and(|n| n == NOTE)) {
        let Some(save) = save_of(note) else { continue };
        if !read(note).is_some_and(|b| is_whole(&b)) {
            out.saves.insert(save.to_string());
        }
    }
    out
}

/// [`damage`] of the card `dir` here.
pub fn damage_here(dir: &Path) -> Result<Damage> {
    let read = |rel: &Path| {
        let mut out = vec![];
        let f = archive::open_nofollow(&dir.join(rel)).ok()?;
        f.take(MAX_NOTE).read_to_end(&mut out).ok()?;
        Some(out)
    };
    Ok(damage(&list(dir)?.files, read))
}

fn is_formatted(superblock: &[u8]) -> bool {
    superblock.len() >= SUPERBLOCK_LEN && superblock.starts_with(ps2card::MAGIC)
}

/// The note `b` was written to its end. Which files it names says nothing: PCSX2 goes by the files, and up to 2.4 a
/// deleted one kept its line. (Those versions also filled the names up with zeros.)
fn is_whole(b: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(b) else { return false };
    let mut text = text.replace('\0', "");
    // (Some versions wrote `%ROOT` for `$ROOT`, where YAML has a directive.)
    if text.starts_with('%') {
        text.replace_range(..1, "$");
    }
    let mut events = Parser::new_from_str(&text);
    let mut named = false;
    // (One by one: `Parser::load` calls itself for each level, however many there are.)
    loop {
        match events.next_token() {
            Ok((Event::StreamEnd, _)) => return named,
            Ok((Event::MappingStart(..), _)) => named = true,
            Ok((Event::SequenceStart(..) | Event::Scalar(..), _)) if !named => return false,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// What is on a card before a restore and what comes: until that is done, nothing else may be there.
#[derive(Debug)]
pub struct Expected {
    dir: PathBuf,
    sums: HashMap<PathBuf, Vec<String>>,
}

impl Expected {
    pub fn new(dir: &Path, now: &Sums, then: &Sums) -> Expected {
        let mut sums: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for (rel, sum) in now.iter().chain(then) {
            sums.entry(rel.clone()).or_default().push(sum.clone());
        }
        Expected { dir: dir.to_path_buf(), sums }
    }

    /// Each file there is one of them. (Some may be on their way.)
    pub fn holds(&self) -> bool {
        let is = |(rel, sum): (&PathBuf, &String)| self.sums.get(rel).is_some_and(|of| of.contains(sum));
        sums(&self.dir).is_ok_and(|now| now.iter().all(is))
    }
}

/// The card's own first block, when it is there: with every copy of the card made before a restore, also of one that
/// leaves it as it is.
pub fn block(dir: &Path) -> Vec<PathBuf> {
    Some(dir.join(SUPERBLOCK)).filter(|b| walk::kind_of(b) == Kind::File).into_iter().collect()
}

/// `files` of a card have its first block among them.
pub fn has_block<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> bool {
    files.into_iter().any(|f| f == Path::new(SUPERBLOCK))
}

/// What goes when the card that has `here` becomes one with the files `then`: the files of saves that aren't among
/// them, and the folders with nothing in them after that. (An empty one would be a broken save.) Not the card's
/// first block.
pub fn to_go(here: &Listed, then: &Sums) -> Listed {
    let files = here.files.iter().filter(|f| save_of(f).is_some() && !then.contains_key(*f));
    let needed = |d: &&PathBuf| then.keys().any(|f| f.starts_with(d));
    Listed { files: files.cloned().collect(), folders: here.folders.iter().filter(|d| !needed(d)).cloned().collect() }
}

#[cfg(test)]
pub(crate) mod tests;
