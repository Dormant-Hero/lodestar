//! A PlayStation memory card's file: 128 KB, in 16 blocks. The first holds the list of the other 15, 128 bytes for
//! each from the second 128 on: what it is used for, and in a save's first block the save's name, which starts with
//! the number of its game. (As DuckStation's `memory_card_image.cpp` reads it, December 2026.)

use std::io::Read;
use std::path::Path;

/// The size of every one.
pub const SIZE: u64 = 128 * 1024;

const FRAME: usize = 128;
const BLOCKS: usize = 15;
/// A block's use: a save's first.
const FIRST: u8 = 0x51;

/// The names of the saves on the card at `path` ("BASLUS-12345QUEST"). None: it is no card, or can't be read.
pub fn saves(path: &Path) -> Option<Vec<String>> {
    // (Not a link, nor what would wait for a writer.)
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == SIZE) {
        return None;
    }
    let mut list = [0; FRAME * (BLOCKS + 1)];
    std::fs::File::open(path).ok()?.read_exact(&mut list).ok()?;
    if !list.starts_with(b"MC") {
        return None;
    }
    let used = list.chunks_exact(FRAME).skip(1).filter(|f| f[..4] == [FIRST, 0, 0, 0]);
    let name = |f: &[u8]| String::from_utf8_lossy(f[10..31].split(|b| *b == 0).next().unwrap_or_default()).into_owned();
    Some(used.map(name).collect())
}

#[cfg(test)]
pub(crate) mod tests;
