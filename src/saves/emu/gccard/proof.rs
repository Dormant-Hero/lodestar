//! Whether a card made by [`super::put`] is right, told from its bytes alone: only the chosen saves are as in the
//! backup, and all else is what was on the card before, byte for byte. This reads cards in its own way and uses
//! nothing of the writer's or of the other reader's, so that a mistake there isn't made here too. Anything it can't
//! follow is a no.

use crate::saves::emu::card::alone::Wrong;
use std::collections::{BTreeMap, HashMap};

const KB8: usize = 8 * 1024;
/// The blocks before those of saves.
const FRONT: usize = 5;

fn sure(is: bool, or: Wrong) -> Result<(), Wrong> {
    if is { Ok(()) } else { Err(or) }
}

fn number(b: &[u8], at: usize) -> usize {
    usize::from(b[at]) * 256 + usize::from(b[at + 1])
}

fn part(card: &[u8], n: usize) -> &[u8] {
    &card[KB8 * n..KB8 * n + KB8]
}

/// The two numbers after or before `data` are its sum, and its sum with all bits turned around. Both are kept as
/// what is left when divided by 65536, and 65535 as 0.
fn adds_up(data: &[u8], said: &[u8]) -> bool {
    let words = data.len() / 2;
    let sum: usize = (0..words).map(|i| number(data, i * 2)).sum();
    let turned = words * 0xffff - sum;
    let kept = |n: usize| if n % 0x1_0000 == 0xffff { 0 } else { n % 0x1_0000 };
    number(said, 0) == kept(sum) && number(said, 2) == kept(turned)
}

/// A card's count, as the console compares them: from 0x8000 on it is below zero.
fn count(b: &[u8], at: usize) -> i64 {
    let n = number(b, at) as i64;
    if n >= 0x8000 { n - 0x1_0000 } else { n }
}

/// What the list says of a save but for where on the card it is.
fn but_place(entry: &[u8]) -> (&[u8], &[u8]) {
    (&entry[..0x36], &entry[0x38..0x40])
}

/// The game, its maker and the save's name.
fn name(entry: &[u8]) -> Vec<u8> {
    let text = entry[8..0x28].iter().take_while(|b| **b != 0);
    entry[..6].iter().chain(text).copied().collect()
}

/// A name as Lodestar shows it.
fn shown(name: &[u8]) -> String {
    let text = |b: &[u8]| -> String {
        let plain = |b: &u8| if (0x20..0x7f).contains(b) { char::from(*b) } else { '?' };
        b.iter().take_while(|b| **b != 0).map(plain).collect()
    };
    format!("{} {}", text(&name[..6]), text(&name[6..]))
}

struct One {
    entry: Vec<u8>,
    blocks: Vec<usize>,
}

struct Reading<'a> {
    card: &'a [u8],
    blocks: usize,
    /// Which of the two lists, and of the two maps, are good.
    lists: [bool; 2],
    maps: [bool; 2],
    list: &'a [u8],
    map: &'a [u8],
    /// The saves by their place in the list.
    saves: BTreeMap<usize, One>,
    /// Whose each block is, by the same.
    owner: HashMap<usize, usize>,
}

impl<'a> Reading<'a> {
    fn new(card: &'a [u8]) -> Result<Reading<'a>, Wrong> {
        let sizes = [64, 128, 256, 512, 1024, 2048].map(|n| n * KB8);
        sure(sizes.contains(&card.len()), "another size")?;
        let blocks = card.len() / KB8;
        sure(number(card, 0x22) * 16 == blocks, "another size than it says")?;
        sure(adds_up(&card[..0x1fc], &card[0x1fc..0x200]), "the first block doesn't add up")?;
        let list_ok = |n: usize| adds_up(&part(card, n)[..0x1ffc], &part(card, n)[0x1ffc..]);
        let map_ok = |n: usize| {
            let m = part(card, n);
            let free = (FRONT..blocks).filter(|b| number(m, 2 * b) == 0).count();
            adds_up(&m[4..], &m[..4]) && number(m, 6) == free
        };
        let (lists, maps) = ([list_ok(1), list_ok(2)], [map_ok(3), map_ok(4)]);
        let bad = [lists, maps].concat().into_iter().filter(|ok| !ok).count();
        sure(bad < 2, "two of its lists are damaged")?;
        let pick = |ok: [bool; 2], a: &'a [u8], b: &'a [u8], at: usize| {
            let second = !ok[0] || (ok[1] && count(b, at) > count(a, at));
            if second { b } else { a }
        };
        let list = pick(lists, part(card, 1), part(card, 2), 0x1ffa);
        let map = pick(maps, part(card, 3), part(card, 4), 4);
        let mut r = Reading { card, blocks, lists, maps, list, map, saves: BTreeMap::new(), owner: HashMap::new() };
        for place in 0..127 {
            let entry = &list[64 * place..64 * place + 64];
            if entry.starts_with(&[255, 255, 255, 255]) {
                continue;
            }
            let mut its = vec![number(entry, 0x36)];
            for i in 0..number(entry, 0x38) {
                let n = its[i];
                sure((FRONT..blocks).contains(&n), "a save leads off the card")?;
                sure(r.owner.insert(n, place).is_none(), "a block with two owners")?;
                its.push(r.next(n));
            }
            sure(its.len() > 1 && its.pop() == Some(0xffff), "a save of another length than it says")?;
            r.saves.insert(place, One { entry: entry.to_vec(), blocks: its });
        }
        Ok(r)
    }

    /// The map's number for the block `n`. (The first is that of block 5, ten bytes in.)
    fn next(&self, n: usize) -> usize {
        number(self.map, 2 * n)
    }

    /// The names that are shown as one of `chosen`.
    fn shown_as(&self, chosen: &[String]) -> Vec<Vec<u8>> {
        self.saves.values().map(|s| name(&s.entry)).filter(|n| chosen.contains(&shown(n))).collect()
    }

    /// Where the save with this name is in the list. Err: there are two.
    fn place(&self, of: &[u8]) -> Result<Option<usize>, Wrong> {
        let its: Vec<usize> = self.saves.iter().filter(|(_, s)| name(&s.entry) == of).map(|(p, _)| *p).collect();
        sure(its.len() < 2, "two saves with one name")?;
        Ok(its.first().copied())
    }

    /// Both have the save `of`, with the same contents, and the same said of it.
    fn same(&self, other: &Reading, of: &[u8]) -> Result<bool, Wrong> {
        let (Some(a), Some(b)) = (self.place(of)?, other.place(of)?) else { return Ok(false) };
        let (a, b) = (&self.saves[&a], &other.saves[&b]);
        let each = |(a, b): (&usize, &usize)| part(self.card, *a) == part(other.card, *b);
        let contents = a.blocks.len() == b.blocks.len() && a.blocks.iter().zip(&b.blocks).all(each);
        Ok(contents && but_place(&a.entry) == but_place(&b.entry))
    }
}

/// The saves `chosen` are the same on both cards already.
pub fn is_there(here: &[u8], backup: &[u8], chosen: &[String]) -> Result<bool, Wrong> {
    let (here, backup) = (Reading::new(here)?, Reading::new(backup)?);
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
    sure(before.len() == after.len(), "another size")?;
    let (was, from, is) = (Reading::new(before)?, Reading::new(backup)?, Reading::new(after)?);
    sure(part(before, 0) == part(after, 0), "the first block is different")?;
    let names = from.shown_as(chosen);
    sure(!chosen.is_empty() && names.len() == chosen.len(), "the backup hasn't all of them")?;
    // (Also not one that is only shown the same.)
    sure(was.shown_as(chosen).iter().all(|n| names.contains(n)), "another save is shown by that name")?;

    // Both lists and both maps are good, and say the same: all but which of them is newer.
    sure(is.lists == [true; 2] && is.maps == [true; 2], "a list or map doesn't add up")?;
    sure(part(after, 1)[..0x1ffa] == part(after, 2)[..0x1ffa], "the two lists are different")?;
    sure(part(after, 3)[6..] == part(after, 4)[6..], "the two maps are different")?;
    let not_older = |a: &[u8], b: &[u8], at: usize| count(a, at) >= count(b, at);
    sure(not_older(is.list, was.list, 0x1ffa) && not_older(is.map, was.map, 4), "an older list than before")?;
    // … and what is in neither for a save stays.
    sure(was.list[127 * 64..0x1ffa] == is.list[127 * 64..0x1ffa], "something behind the list is different")?;
    sure(was.map[2 * was.blocks..] == is.map[2 * is.blocks..], "something behind the map is different")?;
    sure((FRONT..is.blocks).contains(&number(is.map, 8)), "the last block taken is off the card")?;

    // The list: every entry at its place, but for the chosen ones'.
    let its = |r: &Reading, place: usize| r.saves.get(&place).is_some_and(|s| names.contains(&name(&s.entry)));
    for place in 0..127 {
        let of = |r: &Reading<'_>| r.list[64 * place..64 * place + 64].to_vec();
        if its(&is, place) {
            // (In its own place, or in one nothing was in.)
            let own = its(&was, place) && name(&of(&was)) == name(&of(&is));
            sure(own || !was.saves.contains_key(&place), "a save in another's place")?;
        } else {
            sure(!its(&was, place) && of(&was) == of(&is), "another entry is different")?;
        }
    }

    // Every block: what is in it, what the map says of it, and whose it is.
    for n in FRONT..is.blocks {
        let (then, now) = (was.owner.get(&n), is.owner.get(&n));
        let taken = now.is_some_and(|p| its(&is, *p));
        sure(taken || part(before, n) == part(after, n), "other contents are different")?;
        if then.is_some_and(|p| its(&was, *p)) || (then.is_none() && was.next(n) == 0) {
            sure(taken || (now.is_none() && is.next(n) == 0), "a free block changed hands")?;
        } else {
            // (Another save's, or in use and nobody's.)
            sure(was.next(n) == is.next(n) && then == now, "another save's block changed hands")?;
        }
    }

    for n in &names {
        sure(is.same(&from, n)?, "a chosen save isn't the backup's")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
