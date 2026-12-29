use super::*;
use crate::saves::emu::ps1card::proof;

/// A save on a made-up card: its name, its blocks in order, and what its contents are made of.
pub(crate) type Made<'a> = (&'a str, &'a [usize], u8);

/// The contents of a save's block, its `k`th.
fn contents(of: u8, k: usize) -> Vec<u8> {
    (0..BLOCK).map(|i| (i / 7) as u8 ^ of.wrapping_mul(31).wrapping_add(k as u8)).collect()
}

fn finish(card: &mut [u8], i: usize) {
    let f = &mut card[i * FRAME..(i + 1) * FRAME];
    f[127] = f[..127].iter().fold(0, |a, b| a ^ b);
}

/// A formatted card with these saves. Every free block has something of its own in it.
pub(crate) fn made(saves: &[Made]) -> Vec<u8> {
    let mut out = vec![0xff; SIZE as usize];
    out[..64 * FRAME].fill(0);
    for i in [0, 63] {
        out[i * FRAME..i * FRAME + 2].copy_from_slice(b"MC");
        finish(&mut out, i);
    }
    for i in 1..36 {
        out[i * FRAME..i * FRAME + 4].copy_from_slice(&if i < 16 { [0xa0, 0, 0, 0] } else { [0xff; 4] });
        out[i * FRAME + 8..i * FRAME + 10].fill(0xff);
        finish(&mut out, i);
    }
    for i in 1..=BLOCKS {
        out[i * BLOCK..(i + 1) * BLOCK].fill(i as u8);
    }
    for (name, blocks, of) in saves {
        for (k, i) in blocks.iter().enumerate() {
            let f = &mut out[i * FRAME..(i + 1) * FRAME];
            let next = blocks.get(k + 1).map_or(0xffff, |n| *n as u16 - 1);
            f[8..10].copy_from_slice(&next.to_le_bytes());
            f[0] = if k == 0 {
                0x51
            } else if next == 0xffff {
                0x53
            } else {
                0x52
            };
            // (Some of what is behind the name isn't always empty.)
            f[100] = *of;
            if k == 0 {
                f[4..8].copy_from_slice(&((blocks.len() * BLOCK) as u32).to_le_bytes());
                f[10..10 + name.len()].copy_from_slice(name.as_bytes());
            }
            finish(&mut out, *i);
            out[i * BLOCK..(i + 1) * BLOCK].copy_from_slice(&contents(*of, k));
        }
    }
    out
}

/// The saves on a card, as their names say, with their contents.
fn on(card: &[u8]) -> Vec<(String, Vec<u8>)> {
    let c = Image::open(card.to_vec()).expect("a good card");
    let of = |s: &Save| {
        let all = s.blocks.iter().flat_map(|i| c.block(*i).to_vec()).collect();
        (String::from_utf8(s.name.clone()).unwrap(), all)
    };
    let mut out: Vec<_> = c.saves.iter().map(of).collect();
    out.sort();
    out
}

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|n| n.to_string()).collect()
}

/// `put`, with the proof that it is right.
fn proven(here: &[u8], backup: &[u8], named: &[&str]) -> Vec<u8> {
    let named = names(named);
    let new = put(here.to_vec(), backup.to_vec(), &named).unwrap();
    assert_eq!(proof::check(here, backup, &new, &named), Ok(()));
    assert_eq!(proof::is_there(&new, backup, &named), Ok(true));
    new
}

pub(crate) const QUEST: &str = "BASLUS-12345QUEST";
pub(crate) const RACER: &str = "BESLES-54321RACER";

#[test]
fn one_game_goes_back_and_the_others_stay() {
    let here = made(&[(QUEST, &[1, 4], 5), (RACER, &[3, 2, 6], 9)]);
    let backup = made(&[(RACER, &[1], 2), (QUEST, &[7, 2, 9], 1)]);
    let new = proven(&here, &backup, &[QUEST]);
    let of = |c: &[u8], n: &str| on(c).into_iter().find(|(name, _)| name == n).unwrap().1;
    assert!(of(&new, QUEST) == of(&backup, QUEST) && of(&new, RACER) == of(&here, RACER));
    assert_eq!(on(&new).len(), 2);
    for i in [3, 2, 6] {
        assert!(new[i * FRAME..(i + 1) * FRAME] == here[i * FRAME..(i + 1) * FRAME], "{i}");
        assert!(new[i * BLOCK..(i + 1) * BLOCK] == here[i * BLOCK..(i + 1) * BLOCK], "{i}");
    }
    // Into its own two blocks and the first free one, linked in that order.
    let next = |i: usize| (new[i * FRAME], u16::from_le_bytes([new[i * FRAME + 8], new[i * FRAME + 9]]));
    assert_eq!([next(1), next(4), next(5)], [(0x51, 3), (0x52, 4), (0x53, 0xffff)]);
}

/// What DuckStation and the console make of a deleted save's blocks, and of those that aren't used again.
#[test]
fn a_shorter_save_leaves_clean_free_blocks() {
    let here = made(&[(QUEST, &[2, 5, 8], 5)]);
    let new = proven(&here, &made(&[(QUEST, &[1], 1)]), &[QUEST]);
    // (A frame of a card that was just formatted.)
    let free = &made(&[])[FRAME..2 * FRAME];
    for i in [2, 5, 8] {
        assert_eq!(&new[i * FRAME..(i + 1) * FRAME], free, "{i}");
        assert!(new[i * BLOCK..(i + 1) * BLOCK] == here[i * BLOCK..(i + 1) * BLOCK], "what is in it stays");
    }
}

#[test]
fn a_game_the_card_has_no_more_comes_back() {
    let mut here = made(&[(RACER, &[2], 9)]);
    // (A deleted save's blocks, one with a wrong check byte, count as free.)
    here[FRAME] = 0xa1;
    here[3 * FRAME] = 0xa3;
    finish(&mut here, 1);
    let new = proven(&here, &made(&[(QUEST, &[4, 3, 2], 1)]), &[QUEST]);
    assert_eq!(on(&new).len(), 2);
}

#[test]
fn all_of_a_games_saves_go_back_together() {
    let (one, two) = ("BASLUS-12345-0", "BASLUS-12345-1");
    let here = made(&[(two, &[1], 5), (RACER, &[2], 9), (one, &[3], 6)]);
    let backup = made(&[(one, &[1, 2], 1), (two, &[3, 4], 2)]);
    let new = proven(&here, &backup, &[one, two]);
    let there = on(&new);
    assert!(there.contains(&on(&backup)[0]) && there.contains(&on(&backup)[1]) && there.len() == 3);
    // One that isn't named stays as it is on the card.
    let new = proven(&here, &backup, &[one]);
    assert!(on(&new).contains(&on(&here).into_iter().find(|(n, _)| n == two).unwrap()));
}

#[test]
fn a_full_card_is_left_alone() {
    let others = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    let here = made(&[(QUEST, &[1], 5), (RACER, &others, 9)]);
    let of = |blocks: &[usize]| put(here.clone(), made(&[(QUEST, blocks, 1)]), &names(&[QUEST]));
    assert!(of(&[1, 2]).is_ok(), "its own block counts as free");
    assert_eq!(of(&[1, 2, 3, 4]).unwrap_err(), No::Room(2 * BLOCK as u64));
}

/// What isn't surely known is no card to write on, nor to take from.
#[test]
fn a_card_that_doesnt_add_up_is_left_alone() {
    let good = made(&[(QUEST, &[1, 4], 5), (RACER, &[3, 2], 9)]);
    let of = |at: usize, to: &[u8], fix: Option<usize>| {
        let mut c = good.clone();
        c[at..at + to.len()].copy_from_slice(to);
        fix.into_iter().for_each(|i| finish(&mut c, i));
        c
    };
    let bad = [
        ("no card", of(0, b"XX", Some(0))),
        ("its first check byte", of(127, &[1], None)),
        ("a check byte of the list", of(3 * FRAME + 50, &[1], None)),
        ("an unknown use", of(9 * FRAME, &[0x61], Some(9))),
        ("a use of more bytes", of(9 * FRAME + 2, &[1], Some(9))),
        ("a broken sector", of(16 * FRAME, &[70, 0, 0, 0], Some(16))),
        ("into a free block", of(FRAME + 8, &[8, 0], Some(1))),
        ("into another save", of(FRAME + 8, &[1, 0], Some(1))),
        ("round in a ring", of(4 * FRAME + 8, &[0, 0], Some(4))),
        ("off the card", of(4 * FRAME + 8, &[15, 0], Some(4))),
        ("a first block that ends, with more", of(4 * FRAME, &[0x52], Some(4))),
        ("another size", good[..good.len() - 1].to_vec()),
        ("longer", [&good[..], &[0]].concat()),
        ("nothing", vec![]),
        ("not formatted", vec![0xff; SIZE as usize]),
    ];
    for (what, c) in bad {
        assert_eq!(put(c.clone(), good.clone(), &names(&[QUEST])), Err(No::Card), "{what}");
        assert_eq!(put(good.clone(), c.clone(), &names(&[QUEST])), Err(No::Backup), "{what}");
        // (That there are broken sectors is the writer's to say: no byte of theirs is written.)
        assert!(proof::is_there(&c, &good, &names(&[QUEST])).is_err() || what == "a broken sector", "{what}");
    }
    // A list of broken sectors that is all zeros names none.
    let mut zeros = good.clone();
    zeros[16 * FRAME..36 * FRAME].fill(0);
    proven(&zeros, &good, &[QUEST]);
    // The save's first frame says another length.
    let c = of(FRAME + 5, &[0x60], Some(1));
    assert_eq!(put(good.clone(), c, &names(&[QUEST])), Err(No::Backup));
    assert_eq!(put(good.clone(), good.clone(), &names(&["BASLUS-00000NONE"])), Err(No::Backup));
}

/// Two saves that can't be told apart by the name the player is shown.
#[test]
fn names_that_look_the_same_arent_mixed_up() {
    let good = made(&[(QUEST, &[1], 5), (RACER, &[3], 9)]);
    let twice = made(&[(QUEST, &[1], 5), (QUEST, &[3], 9)]);
    assert_eq!(put(twice.clone(), good.clone(), &names(&[QUEST])), Err(No::Kept));
    assert_eq!(put(good.clone(), twice, &names(&[QUEST])), Err(No::Kept));
    // Two bytes that are no text are both shown as one sign.
    let odd = |b: u8| {
        let mut c = good.clone();
        c[FRAME + 12] = b;
        finish(&mut c, 1);
        c
    };
    let name = crate::saves::emu::ps1card::shown(&Image::open(odd(0xf0)).unwrap().saves[0].name);
    proven(&odd(0xf0), &odd(0xf0), &[&name]);
    assert_eq!(put(odd(0xf0), odd(0xf1), &[name]), Err(No::Kept));
}

/// Blocks that say they are in use, and that no save leads to, are nobody's to take.
#[test]
fn lost_blocks_stay() {
    let mut here = made(&[(QUEST, &[1], 5)]);
    for i in 2..=14 {
        here[i * FRAME] = 0x52;
        finish(&mut here, i);
    }
    let new = proven(&here, &made(&[(QUEST, &[1, 2], 1)]), &[QUEST]);
    assert!(new[2 * FRAME..15 * FRAME] == here[2 * FRAME..15 * FRAME]);
    // Whatever they say comes next: a block that is free, one of the game's, or nothing there is.
    for (used, next) in [(0x52, 14), (0x52, 0), (0x52, 3), (0x53, 14), (0x53, 0), (0x52, 70)] {
        let mut c = here.clone();
        (c[3 * FRAME], c[3 * FRAME + 8], c[3 * FRAME + 9]) = (used, next, 0);
        finish(&mut c, 3);
        let new = proven(&c, &made(&[(QUEST, &[1, 2], 1)]), &[QUEST]);
        assert!(new[2 * FRAME..15 * FRAME] == c[2 * FRAME..15 * FRAME]);
    }
    let three = made(&[(QUEST, &[1, 2, 3], 1)]);
    assert_eq!(put(here, three, &names(&[QUEST])), Err(No::Room(BLOCK as u64)));
}

/// Made-up numbers, always the same ones.
pub(crate) struct Chance(pub u64);

impl Chance {
    pub(crate) fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    pub(crate) fn shuffled(&mut self, mut v: Vec<usize>) -> Vec<usize> {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
        v
    }
}

/// Cards of any kind: each new one is proven, and has the right contents, or there was no room.
#[test]
fn many_cards_come_out_right() {
    let all = ["BASLUS-12345A", "BASLUS-12345B", "BESLES-54321C", "BISLPS-00001D", "BASCUS-00002E"];
    let mut chance = Chance(1);
    let mut random = |of: u8| {
        let mut blocks = chance.shuffled((1..=BLOCKS).collect());
        let mut saves: Vec<(&str, Vec<usize>, u8)> = vec![];
        for (n, name) in all.iter().enumerate() {
            let count = chance.below(5);
            if count > 0 && blocks.len() >= count {
                saves.push((name, blocks.split_off(blocks.len() - count), of + n as u8));
            }
        }
        saves
    };
    let (mut done, mut full) = (0, 0);
    for _ in 0..400 {
        let (here, backup) = (random(10), random(100));
        let card = |v: &[(&str, Vec<usize>, u8)]| {
            made(&v.iter().map(|(n, b, of)| (*n, b.as_slice(), *of)).collect::<Vec<Made>>())
        };
        let named: Vec<&str> = backup.iter().map(|s| s.0).filter(|n| n.contains("12345")).collect();
        if named.is_empty() {
            continue;
        }
        let of = |v: &[(&str, Vec<usize>, u8)], its: bool| -> usize {
            v.iter().filter(|s| named.contains(&s.0) == its).map(|s| s.1.len()).sum()
        };
        let (h, b) = (card(&here), card(&backup));
        let short = (of(&here, false) + of(&backup, true)).saturating_sub(BLOCKS);
        if short > 0 {
            assert_eq!(put(h, b, &names(&named)), Err(No::Room((short * BLOCK) as u64)));
            full += 1;
            continue;
        }
        let new = proven(&h, &b, &named);
        let mut want: Vec<_> = on(&h).into_iter().filter(|(n, _)| !named.contains(&n.as_str())).collect();
        want.extend(on(&b).into_iter().filter(|(n, _)| named.contains(&n.as_str())));
        want.sort();
        assert!(on(&new) == want);
        done += 1;
    }
    assert!(done > 150 && full > 5, "{done} {full}");
}
