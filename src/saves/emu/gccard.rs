//! A GameCube memory card in one file: 8 KB blocks. The first says how large it is, the next two are the list of
//! saves, twice, the two after that which blocks follow which, twice too; the newer of each counts. (As Dolphin's
//! `GCMemcard.cpp` reads it, December 2026.) A card may be damaged or made up, so every number in it is checked.

use super::card::Format;
use super::ps2card::{Card, Save};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const BLOCK: usize = 0x2000;
/// The blocks before those with saves.
const LISTS: usize = 5;
const MBIT: u64 = 1024 * 1024 / 8;
/// The sizes of cards, in megabits.
const SIZES: [u64; 6] = [4, 8, 16, 32, 64, 128];
/// The largest there is.
const LARGEST: u64 = 128 * MBIT;
const ENTRY: usize = 0x40;
const ENTRIES: usize = 127;
/// An entry nothing is in.
const FREE: [u8; 4] = [0xff; 4];

pub const FORMAT: Format = Format {
    largest: LARGEST,
    is_size,
    read_file,
    read: |b| read(&mut std::io::Cursor::new(b), b.len() as u64),
    serial,
    // (The console keeps nothing of its own on one.)
    is_system: |_| false,
};

fn is_size(len: u64) -> bool {
    SIZES.iter().any(|s| s * MBIT == len)
}

/// The number of the game a save on a card is of ("GTSE01"), by the save's name here.
fn serial(folder: &str) -> Option<&str> {
    folder.get(..6).filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub fn read_file(p: &Path) -> std::io::Result<Card> {
    let mut f = crate::saves::archive::open_nofollow(p)?;
    let len = f.metadata()?.len();
    read(&mut f, len)
}

/// The card `r`, `len` bytes long, its saves by game and name ("GTSE01 data"). Err: it couldn't be read from the disk.
fn read(r: &mut (impl Read + Seek), len: u64) -> std::io::Result<Card> {
    if !is_size(len) {
        return Ok(Card::Not);
    }
    let mut lists = vec![0; LISTS * BLOCK];
    r.seek(SeekFrom::Start(0))?;
    r.read_exact(&mut lists)?;
    let block = |i: usize| &lists[i * BLOCK..(i + 1) * BLOCK];
    let head = block(0);
    if head.iter().all(|b| *b == 0xff) {
        return Ok(Card::Blank);
    }
    if u64::from(u16_at(head, 0x22)) * MBIT != len || !is_right(&head[..0x1fc], &head[0x1fc..0x200]) {
        return Ok(Card::Not);
    }
    Ok(Card::Saves(saves(block, (len / BLOCK as u64) as usize)))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// What `data` adds up to, and what it adds up to with every bit turned around.
fn sums(data: &[u8]) -> (u16, u16) {
    let (mut sum, mut turned) = (0u16, 0u16);
    for i in (0..data.len()).step_by(2) {
        sum = sum.wrapping_add(u16_at(data, i));
        turned = turned.wrapping_add(!u16_at(data, i));
    }
    let of = |n: u16| if n == 0xffff { 0 } else { n };
    (of(sum), of(turned))
}

/// `check` is what `data` adds up to ([`sums`]).
fn is_right(data: &[u8], check: &[u8]) -> bool {
    sums(data) == (u16_at(check, 0), u16_at(check, 2))
}

/// The save the list's entry `e` is about, as [`Save::folder`] has it.
fn shown(e: &[u8]) -> String {
    let plain = |b: &[u8]| -> String {
        let b = b.split(|b| *b == 0).next().unwrap_or_default();
        b.iter().map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '?' }).collect()
    };
    format!("{} {}", plain(&e[..6]), plain(&e[8..0x28]))
}

/// The saves on a card with this many `blocks`. None: a game would call it damaged.
fn saves<'a>(block: impl Fn(usize) -> &'a [u8], blocks: usize) -> Option<Vec<Save>> {
    let list = |i: usize| Some(block(i)).filter(|b| is_right(&b[..0x1ffc], &b[0x1ffc..]));
    let map = |i: usize| {
        let b = block(i);
        let free = (0..blocks - LISTS).filter(|n| u16_at(b, 0xa + n * 2) == 0).count();
        (is_right(&b[4..], &b[..4]) && free == usize::from(u16_at(b, 6))).then_some(b)
    };
    let (lists, maps) = ([list(1), list(2)], [map(3), map(4)]);
    // (One of the four may be cut off. With two, the console gives the card up.)
    if lists.iter().chain(&maps).filter(|b| b.is_none()).count() > 1 {
        return None;
    }
    let newer = |[a, b]: [Option<&'a [u8]>; 2], at: usize| {
        let count = |b: &[u8]| u16_at(b, at) as i16;
        match (a, b) {
            (Some(a), Some(b)) => Some(if count(a) >= count(b) { a } else { b }),
            (a, b) => a.or(b),
        }
    };
    let (list, map) = (newer(lists, 0x1ffa)?, newer(maps, 4)?);
    let mut out = vec![];
    for e in list.as_chunks::<ENTRY>().0.iter().take(ENTRIES).filter(|e| e[..4] != FREE) {
        let (first, count) = (u16_at(e, 0x36), u16_at(e, 0x38));
        // Its blocks lead to the last one in just as many steps.
        let mut at = first;
        for left in (0..count).rev() {
            let i = usize::from(at).checked_sub(LISTS).filter(|_| usize::from(at) < blocks)?;
            at = u16_at(map, 0xa + i * 2);
            if (at == 0xffff) != (left == 0) {
                return None;
            }
        }
        if count == 0 {
            return None;
        }
        // (When it was last written, and how often it was copied.)
        let mut version = [0; 8];
        version[..4].copy_from_slice(&e[0x28..0x2c]);
        version[4] = e[0x35];
        let files = vec![("data".into(), u32::from(count) * BLOCK as u32, version)];
        out.push(Save { folder: shown(e), files });
    }
    out.sort_by(|a, b| a.folder.cmp(&b.folder));
    Some(out)
}

/// How one game goes back on a card.
pub const ALONE: super::card::alone::Alone = super::card::alone::Alone {
    put: put::put,
    check: proof::check,
    is_there: proof::is_there,
    delete_in: "Dolphin (Tools, Memory Card Manager)",
    folders: false,
};

pub mod proof;
pub mod put;

#[cfg(test)]
pub(crate) mod tests;
