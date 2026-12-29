//! One game's saves of a GameCube card's backup put on the card there is now, in memory: the bytes of a new card.
//! Every other save's bytes stay where they are. The writing is [`put`]'s alone; whether it is right is for
//! [`super::proof`] to say, which shares nothing with this file.
//!
//! The list of saves and the map of blocks are each on the card twice, and a console that finds one damaged goes by
//! the other. So both are written, with the same in them: whichever counts, the card is whole.

use super::{BLOCK, ENTRIES, ENTRY, FREE, LISTS, MBIT, is_right, is_size, sums, u16_at};
use crate::saves::emu::card::alone::No;

/// In the map: the last block of a save.
const LAST: u16 = 0xffff;
/// What the check numbers of a list, and of a map, are of; and where they are.
const LIST: (std::ops::Range<usize>, usize) = (0..0x1ffc, 0x1ffc);
const MAP: (std::ops::Range<usize>, usize) = (4..BLOCK, 0);
/// Where each has the number that says which of the two is newer.
const LIST_COUNT: usize = 0x1ffa;
const MAP_COUNT: usize = 4;
/// In the map: how many blocks are free, the last one that was taken, and the numbers of the blocks.
const FREE_BLOCKS: usize = 6;
const LAST_TAKEN: usize = 8;
const NUMBERS: usize = 0xa;
/// In an entry: the save's first block, and how many it has.
const START: std::ops::Range<usize> = 0x36..0x38;
const COUNT: usize = 0x38;
/// In the header: what the card was formatted with, which makes it this card and no other; and how names on it are written.
const CARD: std::ops::Range<usize> = 0..0x20;
const ENCODING: std::ops::Range<usize> = 0x24..0x26;

/// Saves that keep the number of the card they were made on, and that their games take on no other. (Those that
/// Dolphin's `GCMemcard.cpp` makes fit another card.)
const TIED: [&[u8]; 3] = [b"f_zero.dat", b"PSO_SYSTEM", b"PSO3_SYSTEM"];

fn set(b: &mut [u8], at: usize, n: u16) {
    b[at..at + 2].copy_from_slice(&n.to_be_bytes());
}

/// `block` with its check numbers put right.
fn put_right(block: &mut [u8], (of, at): (std::ops::Range<usize>, usize)) {
    let (sum, turned) = sums(&block[of]);
    set(block, at, sum);
    set(block, at + 2, turned);
}

/// A save on a card.
struct Save {
    /// Its place in the list, and what that says.
    place: usize,
    entry: Vec<u8>,
    blocks: Vec<usize>,
}

/// What a game knows a save by: its own number, its maker's, and the name.
fn identity(entry: &[u8]) -> (&[u8], &[u8]) {
    (&entry[..6], entry[8..0x28].split(|b| *b == 0).next().unwrap_or_default())
}

/// A card in memory whose saves can all be followed.
struct Image {
    b: Vec<u8>,
    /// The list and the map that count, and their places on the card (0 or 1).
    list: Vec<u8>,
    map: Vec<u8>,
    newer: (usize, usize),
    saves: Vec<Save>,
}

impl Image {
    /// None: something on it doesn't add up.
    fn open(b: Vec<u8>) -> Option<Image> {
        if !is_size(b.len() as u64) {
            return None;
        }
        let blocks = b.len() / BLOCK;
        let block = |i: usize| &b[i * BLOCK..(i + 1) * BLOCK];
        let head = block(0);
        if u64::from(u16_at(head, 0x22)) * MBIT != b.len() as u64 || !is_right(&head[..0x1fc], &head[0x1fc..0x200]) {
            return None;
        }
        let right = |b: &[u8], (of, at): (std::ops::Range<usize>, usize)| is_right(&b[of], &b[at..at + 4]);
        let free = |b: &[u8]| (0..blocks - LISTS).filter(|n| u16_at(b, NUMBERS + n * 2) == 0).count();
        let lists = [1, 2].map(|i| right(block(i), LIST));
        let maps = [3, 4].map(|i| right(block(i), MAP) && free(block(i)) == usize::from(u16_at(block(i), FREE_BLOCKS)));
        // (One of the four may be damaged. With two, the console gives the card up.)
        if lists.iter().chain(&maps).filter(|r| !**r).count() > 1 {
            return None;
        }
        let newer = |good: [bool; 2], first: usize, count: usize| match good {
            [true, true] => {
                let of = |i: usize| u16_at(block(first + i), count) as i16;
                usize::from(of(0) < of(1))
            }
            [a, _] => usize::from(!a),
        };
        let newer = (newer(lists, 1, LIST_COUNT), newer(maps, 3, MAP_COUNT));
        let (list, map) = (block(1 + newer.0).to_vec(), block(3 + newer.1).to_vec());
        let mut taken = vec![false; blocks];
        let mut saves = vec![];
        for place in 0..ENTRIES {
            let entry = &list[place * ENTRY..(place + 1) * ENTRY];
            if entry[..4] == FREE {
                continue;
            }
            let (mut at, mut its) = (u16_at(entry, START.start), vec![]);
            while at != LAST {
                let n = usize::from(at);
                if !(LISTS..blocks).contains(&n) || std::mem::replace(&mut taken[n], true) {
                    return None;
                }
                its.push(n);
                at = u16_at(&map, NUMBERS + (n - LISTS) * 2);
            }
            if its.is_empty() || its.len() != usize::from(u16_at(entry, COUNT)) {
                return None;
            }
            saves.push(Save { place, entry: entry.to_vec(), blocks: its });
        }
        Some(Image { b, list, map, newer, saves })
    }

    fn block(&self, n: usize) -> &[u8] {
        &self.b[n * BLOCK..(n + 1) * BLOCK]
    }

    fn head(&self) -> &[u8] {
        self.block(0)
    }

    fn set_next(&mut self, n: usize, next: u16) {
        set(&mut self.map, NUMBERS + (n - LISTS) * 2, next);
    }

    /// The free blocks, in order.
    fn free(&self) -> Vec<usize> {
        (LISTS..self.b.len() / BLOCK).filter(|n| u16_at(&self.map, NUMBERS + (n - LISTS) * 2) == 0).collect()
    }

    /// The save that is shown as `name`. Ok(None): there is none. Err: several are.
    fn find(&self, name: &str) -> Result<Option<&Save>, No> {
        let mut its = self.saves.iter().filter(|s| super::shown(&s.entry) == name);
        let one = its.next();
        if its.next().is_some() { Err(No::Kept) } else { Ok(one) }
    }

    /// The card with this list and map, on it twice each.
    fn written(mut self) -> Vec<u8> {
        let free = self.free().len() as u16;
        set(&mut self.map, FREE_BLOCKS, free);
        let both = [(1, self.newer.0, self.list, LIST_COUNT, LIST), (3, self.newer.1, self.map, MAP_COUNT, MAP)];
        for (first, newer, mut block, count, check) in both {
            // (The other one was the older: now it is the newer, as after any save.)
            let was = u16_at(&block, count) as i16;
            for (i, n) in [(newer, was), (1 - newer, was.saturating_add(1))] {
                set(&mut block, count, n as u16);
                put_right(&mut block, check.clone());
                let at = (first + i) * BLOCK;
                self.b[at..at + BLOCK].copy_from_slice(&block);
            }
        }
        self.b
    }
}

/// The card `here` with the saves `named` as they are on the card `backup`. The game's saves that the backup
/// doesn't have aren't to be named: they stay.
pub fn put(here: Vec<u8>, backup: Vec<u8>, named: &[String]) -> Result<Vec<u8>, No> {
    let from = Image::open(backup).ok_or(No::Backup)?;
    let mut card = Image::open(here).ok_or(No::Card)?;
    if from.head()[ENCODING] != card.head()[ENCODING] {
        return Err(No::Writing);
    }
    let same_card = from.head()[CARD] == card.head()[CARD];
    let mut going = vec![];
    for n in named {
        let save = from.find(n)?.ok_or(No::Backup)?;
        let its = identity(&save.entry);
        if !same_card && TIED.contains(&its.1) {
            return Err(No::Tied);
        }
        let old = card.find(n)?.map(|old| (old.place, old.blocks.clone(), identity(&old.entry) == its));
        if let Some((place, blocks, same)) = &old {
            // (Two names that only look the same.)
            if !same {
                return Err(No::Kept);
            }
            card.list[place * ENTRY..(place + 1) * ENTRY].fill(FREE[0]);
            blocks.iter().for_each(|b| card.set_next(*b, 0));
        }
        going.push((save, old.map(|o| o.0)));
    }
    let free = card.free();
    let needed: usize = going.iter().map(|(s, _)| s.blocks.len()).sum();
    if needed > free.len() {
        return Err(No::Room(((needed - free.len()) * BLOCK) as u64));
    }
    let mut free = free.into_iter();
    // (Those with a place of their own first: it isn't to be given away.)
    going.sort_by_key(|(_, place)| place.is_none());
    for (save, place) in going {
        let unused = || (0..ENTRIES).find(|i| card.list[i * ENTRY..][..4] == FREE);
        let place = place.or_else(unused).ok_or(No::Full)?;
        let to: Vec<usize> = free.by_ref().take(save.blocks.len()).collect();
        for (k, (old, new)) in save.blocks.iter().zip(&to).enumerate() {
            card.b[new * BLOCK..(new + 1) * BLOCK].copy_from_slice(from.block(*old));
            card.set_next(*new, to.get(k + 1).map_or(LAST, |n| *n as u16));
        }
        let mut entry = save.entry.clone();
        set(&mut entry, START.start, to[0] as u16);
        card.list[place * ENTRY..(place + 1) * ENTRY].copy_from_slice(&entry);
        set(&mut card.map, LAST_TAKEN, to[to.len() - 1] as u16);
    }
    Ok(card.written())
}

#[cfg(test)]
pub(crate) mod tests;
