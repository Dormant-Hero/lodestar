//! A PlayStation memory card's file: 128 KB, in 16 blocks. The first holds the list of the other 15, 128 bytes for
//! each from the second 128 on: what it is used for, and in a save's first block the save's name, which starts with
//! the number of its game. (As DuckStation's `memory_card_image.cpp` reads it, December 2026.)

use super::card::Format;
use super::ps2card::{self, Card, Save};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// The size of every one.
const SIZE: u64 = 128 * 1024;

const FRAME: usize = 128;
const BLOCK: usize = 8192;
const BLOCKS: usize = 15;
/// A block's use: a save's first.
const FIRST: u8 = 0x51;

pub const FORMAT: Format = Format {
    largest: SIZE,
    is_size: |len| len == SIZE,
    read_file: |p| {
        let mut f = crate::saves::archive::open_nofollow(p)?;
        let mut out = vec![];
        // (Another size says enough.)
        f.by_ref().take(SIZE + 1).read_to_end(&mut out)?;
        Ok(read(&out))
    },
    read: |b| Ok(read(b)),
    serial: ps2card::serial,
    // (The console keeps nothing of its own on one.)
    is_system: |_| false,
};

/// The name of the save a frame of the list is about.
fn name(frame: &[u8]) -> &[u8] {
    frame[10..31].split(|b| *b == 0).next().unwrap_or_default()
}

/// … as [`Save::folder`] has it.
fn shown(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// The card `b`, its saves by name ("BASLUS-12345QUEST").
fn read(b: &[u8]) -> Card {
    if b.len() as u64 != SIZE {
        return Card::Not;
    }
    if b[..BLOCK].iter().all(|b| *b == 0xff) {
        return Card::Blank;
    }
    if !b.starts_with(b"MC") {
        return Card::Not;
    }
    let entry = |i: usize| &b[i * FRAME..(i + 1) * FRAME];
    let save = |i: usize| {
        // (The card has no dates: what is in its blocks tells one version from another.)
        let (mut sum, mut at, mut size) = (Sha256::new(), i, 0);
        while (1..=BLOCKS).contains(&at) && size < BLOCKS {
            sum.update(&b[at * BLOCK..(at + 1) * BLOCK]);
            size += 1;
            at = usize::from(u16::from_le_bytes([entry(at)[8], entry(at)[9]])) + 1;
        }
        let version = sum.finalize()[..8].try_into().unwrap_or_default();
        Save { folder: shown(name(entry(i))), files: vec![("data".into(), (size * BLOCK) as u32, version)] }
    };
    let mut saves: Vec<Save> = (1..=BLOCKS).filter(|i| entry(*i)[..4] == [FIRST, 0, 0, 0]).map(save).collect();
    saves.sort_by(|a, b| a.folder.cmp(&b.folder));
    Card::Saves(Some(saves))
}

/// The names of the saves on the card at `path`. None: it is no card, or can't be read.
pub fn saves(path: &Path) -> Option<Vec<String>> {
    match (FORMAT.read_file)(path).ok()? {
        Card::Saves(v) => Some(v?.into_iter().map(|s| s.folder).collect()),
        Card::Blank => Some(vec![]),
        Card::Not => None,
    }
}

/// How one game goes back on a card.
pub const ALONE: super::card::alone::Alone = super::card::alone::Alone {
    put: put::put,
    check: proof::check,
    is_there: proof::is_there,
    delete_in: "DuckStation (Tools, Memory Card Editor)",
    folders: false,
};

pub mod proof;
pub mod put;

#[cfg(test)]
pub(crate) mod tests;
