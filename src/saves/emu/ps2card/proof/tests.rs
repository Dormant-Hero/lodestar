//! The proof says no to every way a new card can be wrong. Cards are made by the writer and then spoiled.

use super::super::put::{check_data, put};
use super::super::tests::{File, card, with_check_data};
use super::*;

const CLUSTER: usize = 1024;
const DATA: usize = 41;
const OLD: &[File] = &[("a", 5000, 1), ("b", 3000, 1)];
const NEW: &[File] = &[("a", 5000, 9), ("b", 3000, 9), ("c", 10, 9)];
const GAME: &str = "BASLUS-00001A";
const OTHER: &str = "BASLUS-00002B";

/// Plain cards: before, the backup, and the new one.
fn cards() -> [Vec<u8>; 3] {
    let backup = card(8, false, &[(GAME, OLD), (OTHER, OLD)]);
    let before = card(8, false, &[(OTHER, NEW), (GAME, NEW)]);
    let after = put(before.clone(), backup.clone(), &[GAME.into()]).unwrap();
    [before, backup, after]
}

/// What the proof says of the three, once `after` was changed.
fn spoiled(change: impl Fn(&mut Vec<u8>)) -> Result<(), Wrong> {
    let [before, backup, mut after] = cards();
    let chosen = [GAME.to_string()];
    assert_eq!(check(&before, &backup, &after, &chosen), Ok(()));
    let good = after.clone();
    change(&mut after);
    assert!(after != good, "nothing was changed");
    check(&with_check_data(&before), &with_check_data(&backup), &with_check_data(&after), &chosen)
}

fn number(c: &[u8], at: usize) -> usize {
    u32::from_le_bytes(c[at..at + 4].try_into().unwrap()) as usize
}

fn put_number(c: &mut [u8], at: usize, n: usize) {
    c[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

fn fat(n: usize) -> usize {
    9 * CLUSTER + n * 4
}

/// The entry `i` of the root.
fn root(i: usize) -> usize {
    DATA * CLUSTER + i * 512
}

/// The entry `i` of the folder at `folder` in the root.
fn inside(c: &[u8], folder: usize, i: usize) -> usize {
    let mut n = number(c, root(folder) + 16);
    for _ in 0..i / 2 {
        n = number(c, fat(n)) & 0x7fff_ffff;
    }
    (DATA + n) * CLUSTER + i % 2 * 512
}

/// The first byte of the file at `i` in the folder at `folder`.
fn first_byte(c: &[u8], folder: usize, i: usize) -> usize {
    (DATA + number(c, inside(c, folder, i) + 16)) * CLUSTER
}

const THE_OTHER: usize = 2;
const THE_GAME: usize = 3;

#[test]
fn the_other_games_bytes() {
    // One bit of a file, the unused end of its last cluster, a date, a name, its own folder's.
    let no = spoiled(|c| {
        let at = first_byte(c, THE_OTHER, 2);
        c[at] ^= 1;
    });
    assert_eq!(no, Err("another game's bytes are different"));
    let no = spoiled(|c| {
        let at = first_byte(c, THE_OTHER, 4);
        c[at + 1000] ^= 1;
    });
    assert_eq!(no, Err("another game's bytes are different"));
    for byte in [0, 5, 28, 64] {
        let no = spoiled(|c| {
            let at = inside(c, THE_OTHER, 2);
            c[at + byte] ^= 1;
        });
        assert!(no.is_err(), "{byte}");
        let no = spoiled(|c| c[root(THE_OTHER) + byte] ^= 1);
        assert!(no.is_err(), "the root's {byte}");
    }
    // Its files end sooner.
    let no = spoiled(|c| {
        let n = number(c, inside(c, THE_OTHER, 2) + 16);
        put_number(c, fat(n), u32::MAX as usize);
    });
    assert!(no.is_err());
    // It is gone, and its room is still taken.
    assert!(spoiled(|c| c[root(THE_OTHER) + 1] &= 0x7f).is_err());
}

#[test]
fn the_games_own_files() {
    // As on the card before, or anything else than in the backup.
    let no = spoiled(|c| {
        let at = first_byte(c, THE_GAME, 2);
        c[at] ^= 1;
    });
    assert_eq!(no, Err("the folder's files aren't the backup's"));
    for byte in [0, 4, 28, 64] {
        let no = spoiled(|c| {
            let at = inside(c, THE_GAME, 2);
            c[at + byte] ^= 1;
        });
        assert!(no.is_err(), "{byte}");
        assert!(spoiled(|c| c[root(THE_GAME) + byte] ^= 1).is_err(), "the root's {byte}");
    }
    // The date in its "." or "..", or their names.
    for (i, byte) in [(0, 28), (1, 28), (0, 64), (1, 65)] {
        let no = spoiled(|c| {
            let at = inside(c, THE_GAME, i);
            c[at + byte] ^= 1;
        });
        assert_eq!(no, Err("the folder's own entries aren't the backup's"), "{i} {byte}");
    }
    // Its "." says it is elsewhere in the root.
    let no = spoiled(|c| {
        let at = inside(c, THE_GAME, 0);
        c[at + 20] = 2;
    });
    assert_eq!(no, Err("the folder says it is elsewhere"));
    // Not put back at all.
    let [before, backup, _] = cards();
    let chosen = [GAME.to_string()];
    assert!(check(&before, &backup, &before, &chosen).is_err());
    assert!(check(&before, &backup, &backup, &chosen).is_err(), "nor the whole card");
    // Nor a folder that wasn't chosen, or none.
    let [before, backup, after] = cards();
    let both = [GAME.to_string(), OTHER.to_string()];
    for chosen in [&both[..], &both[1..], &[]] {
        assert!(check(&before, &backup, &after, chosen).is_err());
    }
    assert_eq!(is_there(&after, &backup, &both[..1]), Ok(true));
    assert_eq!(is_there(&after, &backup, &both), Ok(false));
    assert_eq!(is_there(&before, &backup, &both[..1]), Ok(false));
}

#[test]
fn the_cards_own_places() {
    // The first cluster, the FAT's lists, the FAT behind the files, the spare blocks, the root's own entries.
    for at in [30, 336, 8 * CLUSTER, fat(8140), 1022 * 8 * CLUSTER, 1023 * 8 * CLUSTER, root(0) + 28, root(1) + 28] {
        assert!(spoiled(|c| c[at] ^= 1).is_err(), "{at}");
    }
    // A cluster in use for nothing.
    let no = spoiled(|c| put_number(c, fat(5000), u32::MAX as usize));
    assert_eq!(no, Err("a cluster is in use for nothing"));
    // The game's file goes on in the other's.
    let no = spoiled(|c| {
        let (mine, its) = (number(c, inside(c, THE_GAME, 2) + 16), number(c, inside(c, THE_OTHER, 2) + 16));
        put_number(c, fat(mine), 0x8000_0000 | its);
    });
    assert_eq!(no, Err("a cluster with two owners"));
    // What was free may be anything.
    assert_eq!(spoiled(|c| c[(DATA + 5000) * CLUSTER] ^= 1), Ok(()));
}

/// What is left in the root of a deleted folder stays as it is.
#[test]
fn a_deleted_entry() {
    let chosen = [GAME.to_string()];
    let backup = card(8, false, &[(GAME, OLD)]);
    let mut before = card(8, false, &[(OTHER, NEW), (GAME, NEW), ("BASLUS-00003C", NEW)]);
    before[root(4) + 1] &= 0x7f;
    let after = put(before.clone(), backup.clone(), &chosen).unwrap();
    assert_eq!(check(&before, &backup, &after, &chosen), Ok(()));
    for byte in [0, 28, 64] {
        let mut spoiled = after.clone();
        spoiled[root(4) + byte] ^= 1;
        let no = check(&before, &backup, &spoiled, &chosen);
        assert_eq!(no, Err("another entry of the root is different"), "{byte}");
    }
}

/// The game may not be put where the console puts nothing: behind the last full thousand, or in a bad block.
#[test]
fn clusters_the_console_leaves_alone() {
    // The one cluster of its file "a" is moved to `to`.
    let moved = |bad: Option<usize>, to: usize| {
        let chosen = [GAME.to_string()];
        let small: &[File] = &[("a", 10, 1)];
        let backup = card(8, false, &[(GAME, small)]);
        let mut before = card(8, false, &[(OTHER, NEW)]);
        let mut after = put(before.clone(), backup.clone(), &chosen).unwrap();
        let entry = inside(&after, THE_GAME, 2);
        let from = number(&after, entry + 16);
        after.copy_within((DATA + from) * CLUSTER..(DATA + from + 1) * CLUSTER, (DATA + to) * CLUSTER);
        put_number(&mut after, entry + 16, to);
        put_number(&mut after, fat(to), u32::MAX as usize);
        put_number(&mut after, fat(from), 0x7fff_ffff);
        if let Some(block) = bad {
            put_number(&mut before, 208, block);
            put_number(&mut after, 208, block);
        }
        check(&before, &backup, &after, &chosen)
    };
    let no = Err("a cluster the console leaves alone");
    assert_eq!((moved(None, 8000), moved(None, 8001)), (Ok(()), no));
    let block = (DATA + 5000) / 8;
    assert_eq!((moved(None, 5000), moved(Some(block), 5000), moved(Some(block + 1), 5000)), (Ok(()), no, Ok(())));
}

/// A cluster in use that no file has is no free room.
#[test]
fn an_unknown_cluster() {
    let [mut before, backup, _] = cards();
    put_number(&mut before, fat(3000), u32::MAX as usize);
    let chosen = [GAME.to_string()];
    let after = put(before.clone(), backup.clone(), &chosen).unwrap();
    assert_eq!(check(&before, &backup, &after, &chosen), Ok(()));
    let mut spoiled = after.clone();
    put_number(&mut spoiled, fat(3000), 0x7fff_ffff);
    assert_eq!(check(&before, &backup, &spoiled, &chosen), Err("an unknown cluster is different"));
    let mut spoiled = after;
    spoiled[(DATA + 3000) * CLUSTER] ^= 1;
    assert_eq!(check(&before, &backup, &spoiled, &chosen), Err("an unknown cluster is different"));
}

#[test]
fn wrong_check_data() {
    let [before, backup, after] = cards().map(|c| with_check_data(&c));
    let chosen = [GAME.to_string()];
    assert_eq!(check(&before, &backup, &after, &chosen), Ok(()));
    let changed: Vec<usize> =
        (0..after.len() / 528).filter(|n| before[n * 528..][..528] != after[n * 528..][..528]).collect();
    assert!(changed.len() > 10);
    for n in changed {
        for byte in [512, 523, 527] {
            let mut c = after.clone();
            c[n * 528 + byte] ^= 1;
            assert!(check(&before, &backup, &c, &chosen).is_err(), "{n} {byte}");
        }
    }
}

/// Worked out in two ways, the same: each single bit, and pages of anything.
#[test]
fn both_ways_of_check_data_agree() {
    let mut page = vec![0u8; 512];
    for bit in 0..4096 {
        page[bit / 8] = 1 << (bit % 8);
        assert!(checked(&page, &check_data(&page)), "{bit}");
        page[bit / 8] = 0;
    }
    for seed in 0..200u32 {
        let page: Vec<u8> = (0..512u32).map(|i| ((seed * 512 + i).wrapping_mul(2_654_435_761) >> 23) as u8).collect();
        let good = check_data(&page);
        assert!(checked(&page, &good));
        let mut bad = page.clone();
        bad[seed as usize] ^= 4;
        assert!(!checked(&bad, &good));
    }
}
