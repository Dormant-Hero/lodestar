//! Where Ryujinx keeps its games' saves (its `ApplicationHelper.cs`, `AppDataManager.cs` and `AccountSaveDataManager.cs`
//! in a copy of March 2025, read December 2026): in `bis/user/save`, in folders that are only numbered. Which number is
//! whose save of which game is in an index, as on the console: its layout is in Atmosphère's `kvdb_archive.cpp` and
//! `fs_save_data_types.hpp`. In each folder the saves are in `0`, or in `1` where there is no `0`; beside them are
//! Ryujinx's own notes on the save.
//!
//! The index is only ever read: an older one would lose the saves made since, of every game.

use super::saver::{Saver, Way};
use super::users::{self, EVERYONES};
use super::{SaveSet, Saves, Unplaced, named, real, whole};
use crate::emulation::detect::{InstallKind, is_appimage_file};
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const NAME: &str = "Ryujinx";

pub const SAVER: Saver = Saver { id: "ryujinx", name: NAME, program: "ryujinx", place };

/// The users, and the save folder of the index, in Ryujinx's own folder.
const PROFILES: &str = "system/Profiles.json";
const INDEX: &str = "bis/system/save/8000000000000000";

/// The index is never this large.
const MAX_INDEX: u64 = 16 * 1024 * 1024;

/// The game's number, as its file has it.
fn title(rom: &Path) -> Option<u64> {
    static TITLES: named::Once<Option<u64>> = named::Once::new();
    TITLES.get(rom, title_id::switch).flatten()
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| w.starts_with("-r") || w.starts_with("--r"))?;
    named::in_the_usual_folders(way, "", NAME)?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let unknown = || named::unknown(way);
    let title = title(&way.e.rom).ok_or_else(no_number)?;
    let user = roots::user_dir(way.emu, &way.reg.home).ok_or_else(unknown)?;
    // (It looks for `portable` beside the program itself: not beside a link to it, nor beside an AppImage, whose program
    // is in the image.)
    let named_so = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("appimage"));
    let image = |p: &PathBuf| named_so(p) || named_so(&real(p)) || is_appimage_file(p);
    let program = match &way.emu.kind {
        InstallKind::Binary { path } if !image(path) => named::beside(way),
        _ => None,
    };
    let portable = program.map(|p| p.join("portable")).filter(|p| p.is_dir()).map(|p| real(&p));
    if portable != (user.how == roots::Where::Portable).then(|| real(&user.path)) {
        return Err(unknown());
    }
    let user = user.path;
    let people = people(way.settings_text(&user.join(PROFILES))?.as_deref());
    let people = people.ok_or_else(|| Unplaced::Settings(way.emu.name.clone()))?;
    let dir = real(&user.join("bis/user/save"));
    let unread = || Unplaced::Unread(way.emu.name.clone());
    let index = read(&user.join(INDEX)).ok_or_else(unread)?;
    let its = |s: &&Entry| s.is_of(title);
    // (Two for one user, or one that isn't as a game's are: another version of the index, maybe.)
    let mut seen = HashSet::new();
    if index.iter().filter(its).any(|s| !s.plain() || !seen.insert((s.kind, s.user, s.title))) {
        return Err(unread());
    }
    let saved = |id: &str, of: &str| whole::list(&dir.join(id).join(of), &[]).map_or(true, |l| !l.files.is_empty());
    let lost = Unplaced::LostUser(way.emu.name.clone());
    let elsewhere = Unplaced::Renumbered(way.emu.name.clone());
    let mut left = false;
    for s in index.iter().filter(its) {
        let id = format!("{:016x}", s.number);
        let set = |names: &str| SaveSet::new(dir.clone(), names, &id, NAME).ok_or_else(unknown);
        let Some(who) = s.whose(&people) else {
            left |= saved(&id, "0") || saved(&id, "1");
            out.unused.push((set("{id}/[01]")?, lost.clone()));
            continue;
        };
        // (Only `1` is there when Ryujinx was closed while it saved. The game's next start there makes `0` of it.)
        let now = if dir.join(&id).join("0").exists() || !saved(&id, "1") { "0" } else { "1" };
        let who = s.part_of(who);
        out.sets.push(set(&format!("{{id}}/{now}"))?.of(who).for_good(s.game()));
        if now == "0" {
            out.unused.push((set("{id}/1")?, Unplaced::HalfSaved(way.emu.name.clone())));
        }
    }
    // Any other number: another game's now, or no one's. (They count up from 1.)
    if let Some(any) = SaveSet::new(dir.clone(), "{id}[0-9a-f]*/[01]", "0000", NAME) {
        out.unused.push((any, elsewhere));
    }
    if left {
        return Err(lost);
    }
    if index.iter().any(|s| its(&s)) {
        return Ok(());
    }
    // Saves the index doesn't have, as after it was lost and made anew: they may be this game's.
    let numbers: HashSet<String> = index.iter().map(|s| format!("{:016x}", s.number)).collect();
    let others = named::folders(way, &dir, |n| n.len() == 16 && !numbers.contains(&n.to_lowercase()))?;
    let some = others.iter().any(|id| saved(id, "0") || saved(id, "1"));
    if some { Err(Unplaced::Unlisted(way.emu.name.clone())) } else { Ok(()) }
}

/// A user, by the two halves of its id.
type User = (u64, u64);

/// The one Ryujinx always has.
const FIRST: User = (1, 0);

fn called(u: User, name: &str) -> String {
    named::user(name, &format!("{:08x}", u.0 & 0xFFFF_FFFF))
}

/// The users in the text of [`PROFILES`] (None: there is none), with their names. (It has their pictures too, and no
/// login.) None: it isn't as it should be.
fn people(text: Option<&str>) -> Option<Vec<(User, String)>> {
    let mut all = vec![];
    if let Some(text) = text {
        let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        for one in json.get("profiles")?.as_array()? {
            let id = one.get("user_id").and_then(|v| v.as_str()).filter(|v| v.len() == 32 && v.is_ascii())?;
            let half = |s: &str| u64::from_str_radix(s, 16).ok();
            let name = one.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let name: String = name.trim().chars().filter(|c| !c.is_control()).take(32).collect();
            all.push(((half(&id[..16])?, half(&id[16..])?), name));
        }
    }
    if !all.iter().any(|(u, _)| *u == FIRST) {
        all.push((FIRST, String::new()));
    }
    Some(all)
}

/// Whose the save `dir` is (`…/bis/user/save/<number>/0`), which the player says is the game's in `rom`, by the index of
/// the Ryujinx `dir` is in. (A number may be another game's later: a backup says which it was, where the file doesn't.)
/// With the game's number. None: it is another game's, or no save, or the index can't be read.
pub fn chosen(dir: &Path, rom: &Path) -> Option<(String, String)> {
    let unlisted = || Some((users::UNLISTED.to_string(), String::new()));
    // (A link to it, somewhere else: there is no index beside that.)
    let Some(list) = list(dir) else { return unlisted() };
    let number = u64::from_str_radix(dir.parent()?.file_name()?.to_str()?, 16).ok()?;
    let user = dir.ancestors().nth(5)?;
    let index = read(&list)?;
    let Some(s) = index.iter().find(|s| s.number == number) else { return unlisted() };
    let title = title(rom);
    if s.title == 0 || !s.is_of(title.unwrap_or(s.title)) || !s.plain() {
        return None;
    }
    let people = match std::fs::read(user.join(PROFILES)) {
        Ok(b) => people(Some(&String::from_utf8_lossy(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => people(None),
        Err(_) => None,
    };
    // (Where the users can't be read, by the number alone.)
    let who = s.whose(&people.unwrap_or_else(|| vec![(s.user, String::new())]))?;
    let who = if title.is_some() { s.part_of(who) } else { users::with_game(&who, &s.game()) };
    Some((who, s.game()))
}

/// Where the index is that says whose the save folder `dir` is. None: it isn't among Ryujinx's save folders.
fn list(dir: &Path) -> Option<PathBuf> {
    let its = dir.ancestors().nth(2).is_some_and(|d| d.ends_with("bis/user/save"));
    its.then(|| Some(dir.ancestors().nth(5)?.join(INDEX)))?
}

/// The same index says it of both, two paths of one folder.
pub fn one_list(a: &Path, b: &Path) -> bool {
    list(a).zip(list(b)).is_some_and(|(a, b)| real(&a) == real(&b))
}

/// Said of a folder [`chosen`] refuses.
pub const NOT_ITS: &str = "Ryujinx's own list of saves has this folder for another game, or for a user it doesn't know any \
                           more, or the list can't be read, so it isn't backed up.";

/// A save in the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    title: u64,
    user: User,
    /// For the console's own saves.
    system: u64,
    kind: u8,
    rank: u8,
    place: u16,
    /// What comes after is empty, as it is for a user's save.
    ends: bool,
    /// Its folder.
    number: u64,
}

/// Saves of a user, and of the whole console. (The others are news a game was sent, and what it can fetch again.)
const OF_USER: u8 = 1;
const OF_CONSOLE: u8 = 3;

impl Entry {
    /// It is a save of the game `title`, or of a program of it: those have ids of their own, up to 15 higher.
    fn is_of(&self, title: u64) -> bool {
        self.title & !0xF == title & !0xF && [OF_USER, OF_CONSOLE].contains(&self.kind)
    }

    /// Whose it is, of `people`. None: none of them.
    fn whose(&self, people: &[(User, String)]) -> Option<String> {
        match self.user {
            (0, 0) => Some(EVERYONES.to_string()),
            u => people.iter().find(|(p, _)| *p == u || *p == (u.1, u.0)).map(|(p, name)| called(*p, name)),
        }
    }

    /// `who`, with the program of the game it is of, where that isn't the first.
    fn part_of(&self, who: String) -> String {
        if self.title & 0xF == 0 { who } else { users::part(&who, self.title & 0xF) }
    }

    /// The number of the game, or of the program of it.
    fn game(&self) -> String {
        format!("{:016X}", self.title)
    }

    /// … as every game's are.
    fn plain(&self) -> bool {
        let user = (self.user == (0, 0)) == (self.kind == OF_CONSOLE);
        let ends = self.ends || self.kind != OF_USER;
        user && ends
            && self.system == 0
            && self.rank == 0
            && self.place == 0
            && self.number >> 48 == 0
            && self.number != 0
    }
}

/// The index in the save folder `of`; empty when there is none yet. None: it can't be read, or isn't as it should be.
fn read(of: &Path) -> Option<Vec<Entry>> {
    let file = of.join("0/imkvdb.arc");
    match std::fs::metadata(&file) {
        // (With only the copy it is written from, that one counts.)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            of.join("1/imkvdb.arc").try_exists().is_ok_and(|there| !there).then(Vec::new)
        }
        Ok(m) if m.is_file() && m.len() <= MAX_INDEX => entries(&std::fs::read(&file).ok()?),
        _ => None,
    }
}

/// The saves in an index: a head with their count, and for each a head, 64 bytes of what it is and 64 of where.
fn entries(b: &[u8]) -> Option<Vec<Entry>> {
    const HEAD: usize = 12;
    const ONE: usize = HEAD + 64 + 64;
    let int = |b: &[u8], at: usize| Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?));
    let long = |b: &[u8], at: usize| Some(u64::from_le_bytes(*b.get(at..)?.first_chunk()?));
    let (head, rest) = b.split_at_checked(HEAD)?;
    let count = usize::try_from(int(head, 8)?).ok()?;
    if !head.starts_with(b"IMKV") || rest.len() != count.checked_mul(ONE)? {
        return None;
    }
    let mut numbers = HashSet::new();
    let mut one = |b: &[u8]| {
        let known = b.starts_with(b"IMEN") && int(b, 4)? == 64 && int(b, 8)? == 64;
        let key = &b[HEAD..HEAD + 64];
        let number = long(b, HEAD + 64)?;
        let place = u16::from_le_bytes(*key.get(0x22..)?.first_chunk()?);
        let s = Entry {
            title: long(key, 0)?,
            user: (long(key, 8)?, long(key, 0x10)?),
            system: long(key, 0x18)?,
            kind: key[0x20],
            rank: key[0x21],
            place,
            ends: key[0x24..].iter().all(|b| *b == 0),
            number,
        };
        // (No two are in one folder, and no kind is higher.)
        (known && s.kind <= 6 && numbers.insert(number)).then_some(s)
    };
    rest.as_chunks::<ONE>().0.iter().map(|b| one(b)).collect()
}

#[cfg(test)]
pub(super) mod tests;
