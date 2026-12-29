//! One game's saves of a PlayStation card's backup put on the card there is now, in memory: the bytes of a new
//! card. Every other save's bytes stay where they are. The writing is [`put`]'s alone; whether it is right is for
//! [`super::proof`] to say, which shares nothing with this file.
//!
//! What a frame of the list is used for: `0x51` a save's first block, `0x52` one in its middle, `0x53` its last,
//! `0xa0` free, `0xa1` to `0xa3` free since a save was deleted.

use super::{BLOCK, BLOCKS, FIRST, FRAME, SIZE};
use crate::saves::emu::card::alone::No;

const MIDDLE: u8 = 0x52;
const LAST: u8 = 0x53;
const FREE: std::ops::RangeInclusive<u8> = 0xa0..=0xa3;
/// Where the numbers are of the card's sectors that are broken, and what is said for none.
const BROKEN: std::ops::Range<usize> = 16..36;
/// No block follows.
const END: u16 = 0xffff;

/// A frame's last byte: all the others together.
fn check_byte(frame: &[u8]) -> u8 {
    frame[..FRAME - 1].iter().fold(0, |a, b| a ^ b)
}

/// A save on a card.
struct Save {
    name: Vec<u8>,
    /// Its blocks, in order.
    blocks: Vec<usize>,
}

/// A card in memory whose saves can all be followed.
struct Image {
    b: Vec<u8>,
    saves: Vec<Save>,
}

impl Image {
    /// None: something on it doesn't add up.
    fn open(b: Vec<u8>) -> Option<Image> {
        if b.len() as u64 != SIZE || !b.starts_with(b"MC") {
            return None;
        }
        let mut c = Image { b, saves: vec![] };
        // (With one in the list, the console looks elsewhere for that sector. All zeros is none too: that sector is the
        // list's own first.)
        let broken = |i: usize| c.frame(i)[..4] != [0xff; 4] && c.frame(i)[..4] != [0; 4];
        if !c.is_right(0) || BROKEN.into_iter().any(broken) {
            return None;
        }
        for i in 1..=BLOCKS {
            match c.used_for(i)? {
                // (The console writes a whole frame for these anew: what is in it doesn't matter.)
                u if FREE.contains(&u) => {}
                FIRST | MIDDLE | LAST if c.is_right(i) => {}
                _ => return None,
            }
        }
        let mut taken = [false; BLOCKS + 1];
        let firsts: Vec<usize> = (1..=BLOCKS).filter(|i| c.used_for(*i) == Some(FIRST)).collect();
        for first in firsts {
            let (mut blocks, mut at) = (vec![], first);
            loop {
                if std::mem::replace(&mut taken[at], true) {
                    return None;
                }
                blocks.push(at);
                let next = c.next(at);
                let role = match (blocks.len(), next) {
                    (1, _) => FIRST,
                    (_, END) => LAST,
                    _ => MIDDLE,
                };
                if c.used_for(at) != Some(role) {
                    return None;
                }
                if next == END {
                    break;
                }
                at = Some(usize::from(next) + 1).filter(|n| *n <= BLOCKS)?;
            }
            c.saves.push(Save { name: super::name(c.frame(first)).to_vec(), blocks });
        }
        Some(c)
    }

    fn frame(&self, i: usize) -> &[u8] {
        &self.b[i * FRAME..(i + 1) * FRAME]
    }

    fn is_right(&self, i: usize) -> bool {
        check_byte(self.frame(i)) == self.frame(i)[FRAME - 1]
    }

    /// What the block `i` is used for. None: a number that is nothing known.
    fn used_for(&self, i: usize) -> Option<u8> {
        let f = self.frame(i);
        (f[1..4] == [0; 3]).then_some(f[0])
    }

    /// What the frame of the block `i` says of the next one, counted from 0.
    fn next(&self, i: usize) -> u16 {
        u16::from_le_bytes([self.frame(i)[8], self.frame(i)[9]])
    }

    fn block(&self, i: usize) -> &[u8] {
        &self.b[i * BLOCK..(i + 1) * BLOCK]
    }

    fn set_frame(&mut self, i: usize, mut frame: Vec<u8>, next: u16) {
        frame[8..10].copy_from_slice(&next.to_le_bytes());
        frame[FRAME - 1] = check_byte(&frame);
        self.b[i * FRAME..(i + 1) * FRAME].copy_from_slice(&frame);
    }

    /// The block `i` is free, as on a card that was just formatted. What is in it stays.
    fn set_free(&mut self, i: usize) {
        let mut frame = vec![0; FRAME];
        frame[0] = *FREE.start();
        self.set_frame(i, frame, END);
    }

    /// The save that is shown as `name`. Ok(None): there is none. Err: several are.
    fn find(&self, name: &str) -> Result<Option<&Save>, No> {
        let mut its = self.saves.iter().filter(|s| super::shown(&s.name) == name);
        let one = its.next();
        if its.next().is_some() { Err(No::Kept) } else { Ok(one) }
    }
}

/// The card `here` with the saves `named` as they are on the card `backup`. The game's saves that the backup
/// doesn't have aren't to be named: they stay.
pub fn put(here: Vec<u8>, backup: Vec<u8>, named: &[String]) -> Result<Vec<u8>, No> {
    let from = Image::open(backup).ok_or(No::Backup)?;
    let mut card = Image::open(here).ok_or(No::Card)?;
    let mut going = vec![];
    for n in named {
        let save = from.find(n)?.ok_or(No::Backup)?;
        // (How long it is, is said in its first frame too.)
        let f = from.frame(save.blocks[0]);
        let size = u32::from_le_bytes([f[4], f[5], f[6], f[7]]) as usize;
        if size != save.blocks.len() * BLOCK {
            return Err(No::Backup);
        }
        if let Some(old) = card.find(n)? {
            // (Two names that only look the same.)
            if old.name != save.name {
                return Err(No::Kept);
            }
            old.blocks.clone().into_iter().for_each(|i| card.set_free(i));
        }
        going.push(save);
    }
    let free: Vec<usize> = (1..=BLOCKS).filter(|i| card.used_for(*i).is_some_and(|u| FREE.contains(&u))).collect();
    let needed: usize = going.iter().map(|s| s.blocks.len()).sum();
    if needed > free.len() {
        return Err(No::Room(((needed - free.len()) * BLOCK) as u64));
    }
    let mut free = free.into_iter();
    for save in going {
        let to: Vec<usize> = free.by_ref().take(save.blocks.len()).collect();
        for (k, (old, new)) in save.blocks.iter().zip(&to).enumerate() {
            let next = to.get(k + 1).map_or(END, |n| *n as u16 - 1);
            card.set_frame(*new, from.frame(*old).to_vec(), next);
            card.b[new * BLOCK..(new + 1) * BLOCK].copy_from_slice(from.block(*old));
        }
    }
    Ok(card.b)
}

#[cfg(test)]
pub(crate) mod tests;
