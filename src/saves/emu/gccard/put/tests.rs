use super::*;
use crate::saves::emu::gccard::proof;
use crate::saves::emu::ps1card::put::tests::Chance;

/// A save on a made-up card: its game and maker, its name, its blocks in order, and what its contents are made of.
pub(crate) type Made<'a> = (&'a str, &'a str, &'a [usize], u8);

/// The contents of a save's block, its `k`th.
fn contents(of: u8, k: usize) -> Vec<u8> {
    (0..BLOCK).map(|i| (i / 7) as u8 ^ of.wrapping_mul(31).wrapping_add(k as u8)).collect()
}

/// A block's check numbers, worked out word by word.
pub(crate) fn finish(b: &mut [u8], of: std::ops::Range<usize>, at: usize) {
    let (mut sum, mut turned) = (0u32, 0u32);
    for w in b[of].chunks(2) {
        let w = u32::from(w[0]) << 8 | u32::from(w[1]);
        (sum, turned) = ((sum + w) & 0xffff, (turned + (0xffff - w)) & 0xffff);
    }
    for (i, n) in [sum, turned].into_iter().enumerate() {
        let n = if n == 0xffff { 0 } else { n as u16 };
        b[at + i * 2..at + i * 2 + 2].copy_from_slice(&n.to_be_bytes());
    }
}

/// The list and the map with these saves, on a card of so many blocks. `count` tells the newer ones.
fn lists(blocks: usize, saves: &[Made], count: i16) -> [Vec<u8>; 2] {
    let (mut list, mut map) = (vec![0xff; BLOCK], vec![0; BLOCK]);
    for (n, (game, name, its, of)) in saves.iter().enumerate() {
        // (Each second place stays empty.)
        let e = &mut list[n * 2 * ENTRY..(n * 2 + 1) * ENTRY];
        e[..6].copy_from_slice(game.as_bytes());
        e[8..0x28].fill(0);
        e[8..8 + name.len()].copy_from_slice(name.as_bytes());
        e[0x28..0x36].fill(*of);
        set(e, 0x36, its[0] as u16);
        set(e, 0x38, its.len() as u16);
        for (k, i) in its.iter().enumerate() {
            set(&mut map, i * 2, its.get(k + 1).map_or(0xffff, |n| *n as u16));
        }
    }
    set(&mut list, 0x1ffa, count as u16);
    finish(&mut list, 0..0x1ffc, 0x1ffc);
    set(&mut map, 4, count as u16);
    let used: usize = saves.iter().map(|s| s.2.len()).sum();
    set(&mut map, 6, (blocks - LISTS - used) as u16);
    set(&mut map, 8, 5);
    finish(&mut map, 4..BLOCK, 0);
    [list, map]
}

/// A formatted card of so many megabits with these saves, and with `older` in the lists that don't count. Every free
/// block has something of its own in it.
pub(crate) fn made_of(mbits: usize, saves: &[Made], older: &[Made], counts: [i16; 2]) -> Vec<u8> {
    let blocks = mbits * MBIT as usize / BLOCK;
    let mut out: Vec<u8> = (0..blocks).flat_map(|i| [i as u8; BLOCK]).collect();
    let head = &mut out[..BLOCK];
    head.fill(0xff);
    head[..0x26].copy_from_slice(&[7; 0x26]);
    head[0x20..0x26].copy_from_slice(&[0, 0, 0, mbits as u8, 0, 0]);
    finish(head, 0..0x1fc, 0x1fc);
    for (i, (v, count)) in [saves, older].into_iter().zip(counts).enumerate() {
        let [list, map] = lists(blocks, v, count);
        out[(1 + i) * BLOCK..(2 + i) * BLOCK].copy_from_slice(&list);
        out[(3 + i) * BLOCK..(4 + i) * BLOCK].copy_from_slice(&map);
    }
    for (_, _, its, of) in saves {
        for (k, i) in its.iter().enumerate() {
            out[i * BLOCK..(i + 1) * BLOCK].copy_from_slice(&contents(*of, k));
        }
    }
    out
}

/// … of 4 megabits, as after a save.
pub(crate) fn made(saves: &[Made]) -> Vec<u8> {
    made_of(4, saves, &[], [8, 7])
}

/// The saves on a card, as their names say, with their contents.
fn on(card: &[u8]) -> Vec<(String, Vec<u8>)> {
    let c = Image::open(card.to_vec()).expect("a good card");
    let of = |s: &Save| {
        let all = s.blocks.iter().flat_map(|i| c.block(*i).to_vec()).collect();
        (crate::saves::emu::gccard::shown(&s.entry), all)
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

const QUEST: &str = "GTSE01 quest";
const RACER: &str = "GOTE52 racer";

fn quest(blocks: &[usize], of: u8) -> Made<'_> {
    ("GTSE01", "quest", blocks, of)
}

fn racer(blocks: &[usize], of: u8) -> Made<'_> {
    ("GOTE52", "racer", blocks, of)
}

#[test]
fn one_game_goes_back_and_the_others_stay() {
    let here = made(&[quest(&[5, 9], 5), racer(&[8, 7, 11], 9)]);
    let backup = made(&[racer(&[5], 2), quest(&[60, 6, 30], 1)]);
    let new = proven(&here, &backup, &[QUEST]);
    let of = |c: &[u8], n: &str| on(c).into_iter().find(|(name, _)| name == n).unwrap().1;
    assert!(of(&new, QUEST) == of(&backup, QUEST) && of(&new, RACER) == of(&here, RACER));
    assert_eq!(on(&new).len(), 2);
    // Its own two blocks and the first free one, in its own place in the list.
    let c = Image::open(new.clone()).unwrap();
    assert_eq!((c.saves[0].place, c.saves[0].blocks.clone()), (0, vec![5, 6, 9]));
    assert_eq!((c.saves[1].place, c.saves[1].blocks.clone()), (2, vec![8, 7, 11]));
    // Only one block fewer is free, and the last one taken is said.
    let free = |c: &[u8]| u16_at(&c[3 * BLOCK..], 6);
    assert_eq!((free(&here), free(&new), u16_at(&new[3 * BLOCK..], 8)), (54, 53, 9));
    // All of the rest is as it was.
    assert!(new[..BLOCK] == here[..BLOCK]);
    for i in (LISTS..64).filter(|i| ![5, 6, 9].contains(i)) {
        assert!(new[i * BLOCK..(i + 1) * BLOCK] == here[i * BLOCK..(i + 1) * BLOCK], "{i}");
    }
}

#[test]
fn a_game_the_card_has_no_more_comes_back() {
    let here = made(&[racer(&[5], 9)]);
    let new = proven(&here, &made(&[quest(&[7, 5], 1)]), &[QUEST]);
    let c = Image::open(new).unwrap();
    assert_eq!(c.saves.iter().map(|s| s.place).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn all_of_a_games_saves_go_back_together() {
    let two = ("GTSE01", "quest 2");
    let here = made(&[(two.0, two.1, &[5], 5), racer(&[6], 9)]);
    let backup = made(&[quest(&[5, 6], 1), (two.0, two.1, &[7, 8], 2)]);
    // (The one with a place of its own keeps it, whichever comes first.)
    let new = proven(&here, &backup, &[QUEST, "GTSE01 quest 2"]);
    assert_eq!(Image::open(new.clone()).unwrap().saves[0].entry[8..15], *b"quest 2");
    assert!(on(&backup).iter().all(|s| on(&new).contains(s)) && on(&new).len() == 3);
    let new = proven(&here, &backup, &[QUEST]);
    assert!(on(&new).contains(&on(&here)[1]), "one that isn't named stays as it is");
}

/// The lists that count are read, and both are the same after: either alone is the card then.
#[test]
fn either_list_alone_is_the_new_card() {
    let (now, then) = ([quest(&[5, 9], 5), racer(&[8], 9)], [racer(&[8], 9)]);
    let backup = made(&[quest(&[5], 1)]);
    // (The second one newer; counts below zero; the highest there is.)
    let firsts = [[8, 7], [0, -1], [i16::MAX, i16::MAX - 1], [i16::MAX, i16::MIN], [3, 3]];
    let mut cards: Vec<Vec<u8>> = firsts.map(|c| made_of(4, &now, &then, c)).to_vec();
    let mut second = made_of(4, &now, &then, [9, 8]);
    for (a, b, of, at) in [(1, 2, 0..0x1ffc, 0x1ffc), (3, 4, 4..BLOCK, 0)] {
        let (x, y) = second.split_at_mut(b * BLOCK);
        x[a * BLOCK..(a + 1) * BLOCK].swap_with_slice(&mut y[..BLOCK]);
        // (Already right: they were swapped whole.)
        finish(&mut second[a * BLOCK..(a + 1) * BLOCK], of, at);
    }
    cards.push(second);
    for here in cards {
        let new = proven(&here, &backup, &[QUEST]);
        for (hurt, other) in [(1, 2), (2, 1), (3, 4), (4, 3)] {
            let mut c = new.clone();
            c[hurt * BLOCK + 700] ^= 1;
            assert!(on(&c) == on(&new), "{hurt}");
            let same = |of: std::ops::Range<usize>| new[hurt * BLOCK..][of.clone()] == new[other * BLOCK..][of];
            assert!(if hurt < 3 { same(0..0x1ffa) } else { same(6..BLOCK) });
        }
    }
}

/// One damaged list is made up for, as the console does.
#[test]
fn a_card_with_one_damaged_list_is_put_right() {
    let good = made_of(4, &[quest(&[5, 9], 5), racer(&[8], 9)], &[quest(&[5, 9], 5), racer(&[8], 9)], [8, 7]);
    let backup = made(&[quest(&[5], 1)]);
    for i in 1..LISTS {
        let mut c = good.clone();
        c[i * BLOCK + 700] ^= 1;
        proven(&c, &backup, &[QUEST]);
        proven(&good, &c, &[QUEST]);
        for j in i + 1..LISTS {
            let mut two = c.clone();
            two[j * BLOCK + 700] ^= 1;
            assert_eq!(put(two.clone(), backup.clone(), &names(&[QUEST])), Err(No::Card), "{i} {j}");
            assert_eq!(put(good.clone(), two, &names(&[QUEST])), Err(No::Backup), "{i} {j}");
        }
    }
}

#[test]
fn a_full_card_is_left_alone() {
    let others: Vec<usize> = (6..64).collect();
    let here = made(&[quest(&[5], 5), racer(&others, 9)]);
    let of = |blocks: &[usize]| put(here.clone(), made(&[quest(blocks, 1)]), &names(&[QUEST]));
    assert!(of(&[9]).is_ok(), "its own block counts as free");
    assert_eq!(of(&[9, 10, 11]).unwrap_err(), No::Room(2 * BLOCK as u64));
    // Every place in the list is taken.
    let all: Vec<String> = (0..64).map(|i| format!("n{i}")).collect();
    let (one, two): (Vec<[usize; 1]>, Vec<[usize; 1]>) =
        ((5..69).map(|i| [i]).collect(), (69..133).map(|i| [i]).collect());
    let mut full = made_of(
        16,
        &all.iter().zip(&one).map(|(n, b)| ("GAAE01", n.as_str(), &b[..], 1)).collect::<Vec<_>>(),
        &[],
        [8, 7],
    );
    let more = lists(256, &all.iter().zip(&two).map(|(n, b)| ("GBBE01", n.as_str(), &b[..], 2)).collect::<Vec<_>>(), 8);
    for i in 0..63 {
        let (at, from) = (BLOCK + (2 * i + 1) * ENTRY, 2 * i * ENTRY);
        full[at..at + ENTRY].copy_from_slice(&more[0][from..from + ENTRY]);
        set(&mut full[3 * BLOCK..4 * BLOCK], (69 + i) * 2, 0xffff);
    }
    set(&mut full[3 * BLOCK..4 * BLOCK], 6, 251 - 127);
    finish(&mut full[BLOCK..2 * BLOCK], 0..0x1ffc, 0x1ffc);
    finish(&mut full[3 * BLOCK..4 * BLOCK], 4..BLOCK, 0);
    assert_eq!(Image::open(full.clone()).unwrap().saves.len(), ENTRIES);
    assert_eq!(put(full.clone(), made(&[quest(&[5], 1)]), &names(&[QUEST])), Err(No::Full));
    // One that is on it goes back all the same.
    proven(&full, &made(&[("GAAE01", "n7", &[5, 6], 3)]), &["GAAE01 n7"]);
}

/// What isn't surely known is no card to write on, nor to take from.
#[test]
fn a_card_that_doesnt_add_up_is_left_alone() {
    let good = made(&[quest(&[5, 9], 5), racer(&[8, 7], 9)]);
    // The list, the map, or the first block with other numbers, and the check numbers put right.
    let list = |at: usize, n: u16| {
        let mut c = good.clone();
        let b = &mut c[BLOCK..2 * BLOCK];
        set(b, at, n);
        finish(b, 0..0x1ffc, 0x1ffc);
        c
    };
    let map = |at: usize, n: u16| {
        let mut c = good.clone();
        let b = &mut c[3 * BLOCK..4 * BLOCK];
        set(b, at, n);
        finish(b, 4..BLOCK, 0);
        c
    };
    let head = |at: usize, n: u16| {
        let mut c = good.clone();
        set(&mut c[..BLOCK], at, n);
        finish(&mut c[..BLOCK], 0..0x1fc, 0x1fc);
        c
    };
    let bad = [
        ("starts in the lists", list(0x36, 4)),
        ("starts off the card", list(0x36, 64)),
        ("starts nowhere", list(0x36, 0xffff)),
        ("no block", list(0x38, 0)),
        ("one block fewer", list(0x38, 1)),
        ("one block more", list(0x38, 3)),
        ("into another save", map(5 * 2, 8)),
        ("round in a ring", map(9 * 2, 5)),
        ("off the card", map(9 * 2, 64)),
        ("into a list", map(9 * 2, 3)),
        ("another size than it says", head(0x22, 8)),
        ("longer", [&good[..], &[0]].concat()),
        ("cut short", good[..BLOCK].to_vec()),
        ("nothing", vec![]),
        ("not formatted", vec![0xff; good.len()]),
    ];
    for (what, c) in bad {
        assert_eq!(put(c.clone(), good.clone(), &names(&[QUEST])), Err(No::Card), "{what}");
        assert_eq!(put(good.clone(), c.clone(), &names(&[QUEST])), Err(No::Backup), "{what}");
        assert!(proof::is_there(&c, &good, &names(&[QUEST])).is_err(), "{what}");
    }
    assert_eq!(put(good.clone(), good.clone(), &names(&["GAAE01 none"])), Err(No::Backup));
    // Names on it are written in another way.
    assert_eq!(put(good.clone(), head(0x24, 1), &names(&[QUEST])), Err(No::Writing));
}

/// Two saves that can't be told apart by the name the player is shown.
#[test]
fn names_that_look_the_same_arent_mixed_up() {
    let good = made(&[quest(&[5], 5), racer(&[6], 9)]);
    let twice = made(&[quest(&[5], 5), quest(&[6], 9)]);
    assert_eq!(put(twice.clone(), good.clone(), &names(&[QUEST])), Err(No::Kept));
    assert_eq!(put(good.clone(), twice, &names(&[QUEST])), Err(No::Kept));
    let odd = |b: u8| {
        let mut c = good.clone();
        c[BLOCK + 9] = b;
        finish(&mut c[BLOCK..2 * BLOCK], 0..0x1ffc, 0x1ffc);
        c
    };
    proven(&odd(0xf0), &odd(0xf0), &["GTSE01 q?est"]);
    assert_eq!(put(odd(0xf0), odd(0xf1), &names(&["GTSE01 q?est"])), Err(No::Kept));
}

/// A few games' saves belong to the card they were made on. (Lodestar takes them back to that one only.)
#[test]
fn a_save_tied_to_its_card_goes_to_no_other() {
    for name in ["f_zero.dat", "PSO_SYSTEM", "PSO3_SYSTEM"] {
        let of = |fill: u8| made(&[("GXXE01", name, &[5], fill), quest(&[7], fill)]);
        let named = format!("GXXE01 {name}");
        proven(&of(5), &of(1), &[&named]);
        // Formatted anew since.
        let mut here = of(5);
        here[3] ^= 1;
        finish(&mut here[..BLOCK], 0..0x1fc, 0x1fc);
        assert_eq!(put(here.clone(), of(1), &names(&[&named])), Err(No::Tied));
        proven(&here, &of(1), &[QUEST]);
    }
}

/// Blocks that are in use, and that no save leads to, are nobody's to take.
#[test]
fn lost_blocks_stay() {
    let mut here = made(&[quest(&[5], 5)]);
    let map = &mut here[3 * BLOCK..4 * BLOCK];
    for n in 6..63 {
        set(map, n * 2, n as u16 + 1);
    }
    set(map, 6, 1);
    finish(map, 4..BLOCK, 0);
    let new = proven(&here, &made(&[quest(&[5, 6], 1)]), &[QUEST]);
    assert!(new[6 * BLOCK..63 * BLOCK] == here[6 * BLOCK..63 * BLOCK]);
    let three = made(&[quest(&[5, 6, 7], 1)]);
    assert_eq!(put(here, three, &names(&[QUEST])), Err(No::Room(BLOCK as u64)));
}

/// Cards of any kind and size: each new one is proven, and has the right contents, or there was no room.
#[test]
fn many_cards_come_out_right() {
    let all = [("GAAE01", "one"), ("GAAE01", "two"), ("GBBE01", "one"), ("GCCP02", "x"), ("GDDJ03", "y")];
    let mut chance = Chance(2);
    type Its = Vec<(usize, Vec<usize>, u8)>;
    let mut random = |total: usize, of: u8| -> Its {
        let mut blocks = chance.shuffled((LISTS..total).collect());
        let mut saves = vec![];
        for n in chance.shuffled((0..all.len()).collect()) {
            let count = chance.below(28);
            if count > 0 && blocks.len() >= count {
                saves.push((n, blocks.split_off(blocks.len() - count), of + n as u8));
            }
        }
        saves
    };
    let (mut done, mut full) = (0, 0);
    for round in 0..120 {
        let mbits = if round % 10 == 0 { 8 } else { 4 };
        let total = mbits * MBIT as usize / BLOCK;
        let (here, old, backup) = (random(total, 10), random(total, 50), random(64, 100));
        let card = |mbits: usize, v: &Its, old: &Its| {
            let a: Vec<Made> = v.iter().map(|(n, b, of)| (all[*n].0, all[*n].1, b.as_slice(), *of)).collect();
            let b: Vec<Made> = old.iter().map(|(n, b, of)| (all[*n].0, all[*n].1, b.as_slice(), *of)).collect();
            made_of(mbits, &a, &b, [8, 7])
        };
        let its = |n: usize| all[n].0 == "GAAE01";
        let named: Vec<String> =
            backup.iter().filter(|s| its(s.0)).map(|s| format!("{} {}", all[s.0].0, all[s.0].1)).collect();
        if named.is_empty() {
            continue;
        }
        let named: Vec<&str> = named.iter().map(String::as_str).collect();
        let (h, b) = (card(mbits, &here, &old), card(4, &backup, &vec![]));
        let stays = |(n, ..): &&(usize, Vec<usize>, u8)| {
            !its(*n) || !named.contains(&format!("{} {}", all[*n].0, all[*n].1).as_str())
        };
        let kept: usize = here.iter().filter(stays).map(|s| s.1.len()).sum();
        let comes: usize = backup.iter().filter(|s| its(s.0)).map(|s| s.1.len()).sum();
        let short = (kept + comes).saturating_sub(total - LISTS);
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
    assert!(done > 40 && full > 5, "{done} {full}");
}
