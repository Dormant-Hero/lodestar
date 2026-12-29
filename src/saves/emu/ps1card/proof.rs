//! Whether a card made by [`super::put`] is right, told from its bytes alone: only the chosen saves are as in the
//! backup, and all else is what was on the card before, byte for byte. This reads cards in its own way and uses
//! nothing of the writer's or of the other reader's, so that a mistake there isn't made here too. Anything it can't
//! follow is a no.

use crate::saves::emu::card::alone::Wrong;
use std::collections::BTreeMap;

const WHOLE: usize = 131_072;
const EACH: usize = 8_192;
const LINE: usize = 128;

fn sure(is: bool, or: Wrong) -> Result<(), Wrong> {
    if is { Ok(()) } else { Err(or) }
}

/// The 128 bytes of the list about the block `n` (1 to 15).
fn line(card: &[u8], n: usize) -> &[u8] {
    &card[LINE * n..LINE * n + LINE]
}

fn contents(card: &[u8], n: usize) -> &[u8] {
    &card[EACH * n..EACH * n + EACH]
}

/// All bytes of a line together, the last too, come to nothing.
fn adds_up(line: &[u8]) -> bool {
    line.iter().copied().reduce(|a, b| a ^ b) == Some(0)
}

/// What a line says but for where the save goes on, which is the card's own business, and the byte that checks it.
fn but_place(line: &[u8]) -> (&[u8], &[u8]) {
    (&line[..8], &line[10..127])
}

/// What is said of the use of a block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Free,
    Start,
    Within,
    End,
}

/// Whose a block is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Whose {
    Free,
    /// Of the save that starts in this block.
    Of(usize),
    /// In use, and no save leads to it.
    Lost,
}

/// A card's saves: by the block each starts in, its name and its blocks in order.
struct Saves<'a> {
    card: &'a [u8],
    all: BTreeMap<usize, (Vec<u8>, Vec<usize>)>,
}

impl<'a> Saves<'a> {
    fn read(card: &'a [u8]) -> Result<Saves<'a>, Wrong> {
        sure(card.len() == WHOLE, "another size")?;
        sure(card[0] == b'M' && card[1] == b'C' && adds_up(&card[..LINE]), "no card")?;
        let mut uses = vec![];
        for n in 1..16 {
            let l = line(card, n);
            let of = u32::from(l[0]) | u32::from(l[1]) << 8 | u32::from(l[2]) << 16 | u32::from(l[3]) << 24;
            let of = match of {
                0xa0..=0xa3 => Use::Free,
                0x51 => Use::Start,
                0x52 => Use::Within,
                0x53 => Use::End,
                _ => return Err("a block with an unknown use"),
            };
            sure(of == Use::Free || adds_up(l), "wrong check byte")?;
            uses.push(of);
        }
        let of = |n: usize| uses[n - 1];
        // Backwards: the block that leads to each.
        let mut before: BTreeMap<usize, usize> = BTreeMap::new();
        let mut leads: BTreeMap<usize, usize> = BTreeMap::new();
        for n in (1..16).filter(|n| of(*n) != Use::Free) {
            let l = line(card, n);
            let to = usize::from(l[8]) + 256 * usize::from(l[9]);
            if to == 0xffff {
                // (A save that breaks off in its middle is found out below, when it is followed.)
                continue;
            }
            let to = to + 1;
            sure(of(n) != Use::End, "a last block that leads on")?;
            // (One that no save leads to may say anything.)
            let fits = to < 16 && matches!(of(to), Use::Within | Use::End);
            sure(fits || of(n) == Use::Within, "a save leads to what isn't its own")?;
            if fits {
                sure(before.insert(to, n).is_none(), "a block with two owners")?;
                leads.insert(n, to);
            }
        }
        let mut all = BTreeMap::new();
        for start in (1..16).filter(|n| of(*n) == Use::Start) {
            let mut blocks = vec![start];
            while let Some(to) = blocks.last().and_then(|n| leads.get(n)) {
                sure(blocks.len() < 15, "a save longer than the card")?;
                blocks.push(*to);
            }
            let last = blocks[blocks.len() - 1];
            sure(blocks.len() == 1 || of(last) == Use::End, "a save that breaks off")?;
            let name = line(card, start)[10..31].split(|b| *b == 0).next().unwrap_or(&[]).to_vec();
            all.insert(start, (name, blocks));
        }
        Ok(Saves { card, all })
    }

    fn whose(&self, n: usize) -> Whose {
        if line(self.card, n)[0] & 0xf0 == 0xa0 {
            return Whose::Free;
        }
        self.all.iter().find(|(_, (_, b))| b.contains(&n)).map_or(Whose::Lost, |(s, _)| Whose::Of(*s))
    }

    /// The save with exactly this name, by its first block. Err: there are two.
    fn named(&self, name: &[u8]) -> Result<Option<usize>, Wrong> {
        let its: Vec<usize> = self.all.iter().filter(|(_, (n, _))| n == name).map(|(s, _)| *s).collect();
        sure(its.len() < 2, "two saves with one name")?;
        Ok(its.first().copied())
    }

    /// The names that are shown as one of `chosen`.
    fn shown_as(&self, chosen: &[String]) -> Vec<Vec<u8>> {
        let is = |n: &[u8]| chosen.iter().any(|c| *c == String::from_utf8_lossy(n));
        self.all.values().map(|(n, _)| n.clone()).filter(|n| is(n)).collect()
    }

    /// Both have the save `name`, with the same contents, and the same said of it.
    fn same(&self, other: &Saves, name: &[u8]) -> Result<bool, Wrong> {
        let (Some(a), Some(b)) = (self.named(name)?, other.named(name)?) else { return Ok(false) };
        let (a, b) = (&self.all[&a].1, &other.all[&b].1);
        let each = |(a, b): (&usize, &usize)| {
            contents(self.card, *a) == contents(other.card, *b)
                && but_place(line(self.card, *a)) == but_place(line(other.card, *b))
        };
        Ok(a.len() == b.len() && a.iter().zip(b).all(each))
    }
}

/// The saves `chosen` are the same on both cards already.
pub fn is_there(here: &[u8], backup: &[u8], chosen: &[String]) -> Result<bool, Wrong> {
    let (here, backup) = (Saves::read(here)?, Saves::read(backup)?);
    let names = backup.shown_as(chosen);
    if names.len() != chosen.len() || here.shown_as(chosen).len() != chosen.len() {
        return Ok(false);
    }
    for n in &names {
        if !here.same(&backup, n)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `after` is the card `before` with the saves `chosen` as `backup` has them, and nothing else is different.
pub fn check(before: &[u8], backup: &[u8], after: &[u8], chosen: &[String]) -> Result<(), Wrong> {
    let (was, from, is) = (Saves::read(before)?, Saves::read(backup)?, Saves::read(after)?);
    let names = from.shown_as(chosen);
    sure(!chosen.is_empty() && names.len() == chosen.len(), "the backup hasn't all of them")?;
    // (Also not one that is only shown the same.)
    sure(was.shown_as(chosen).iter().all(|n| names.contains(n)), "another save is shown by that name")?;

    // Around the list of blocks.
    sure(before[..LINE] == after[..LINE], "the card's first bytes are different")?;
    sure(before[16 * LINE..EACH] == after[16 * LINE..EACH], "something behind the list is different")?;

    let is_chosen = |s: &Saves, w: Whose| matches!(w, Whose::Of(n) if names.contains(&s.all[&n].0));
    for n in 1..16 {
        let (then, now) = (was.whose(n), is.whose(n));
        let same_line = line(before, n) == line(after, n);
        let same_contents = contents(before, n) == contents(after, n);
        // Only what the chosen saves have now has other contents.
        sure(same_contents || is_chosen(&is, now), "other contents are different")?;
        if is_chosen(&was, then) {
            let freed = || {
                let l = line(after, n);
                let empty = l[1..8].iter().chain(&l[10..127]).all(|b| *b == 0);
                l[0] == 0xa0 && l[8..10] == [0xff; 2] && empty && adds_up(l)
            };
            sure(is_chosen(&is, now) || now == Whose::Free && freed(), "a block of the game's changed hands")?;
        } else if then == Whose::Free {
            sure(is_chosen(&is, now) || now == Whose::Free && same_line, "a free block changed hands")?;
        } else {
            sure(same_line && now == then, "another game's block changed hands")?;
        }
    }

    // The others are all there, and nothing is new but the chosen ones.
    let others = |s: &Saves| -> Vec<(usize, Vec<u8>, Vec<usize>)> {
        let not = s.all.iter().filter(|(_, (n, _))| !names.contains(n));
        not.map(|(s, (n, b))| (*s, n.clone(), b.clone())).collect()
    };
    sure(others(&was) == others(&is), "other saves are missing or new")?;
    for n in &names {
        sure(is.same(&from, n)?, "a chosen save isn't the backup's")?;
        // (As long as its first line says.)
        let (start, (_, blocks)) = is.all.iter().find(|(_, (name, _))| name == n).ok_or("a chosen save is missing")?;
        let said = line(after, *start)[4..8].iter().rev().fold(0usize, |a, b| a << 8 | usize::from(*b));
        sure(said == blocks.len() * EACH, "a save of another length than it says")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
