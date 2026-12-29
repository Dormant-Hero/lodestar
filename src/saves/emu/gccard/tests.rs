use super::*;
use std::io::Cursor;

/// A block with its check numbers put right: of `data`, at `check`.
fn put_right(b: &mut [u8], data: std::ops::Range<usize>, check: usize) {
    let words = |b: &[u8]| b.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>();
    let all = words(&b[data]);
    let sum = all.iter().fold(0u16, |a, n| a.wrapping_add(*n));
    let turned = all.iter().fold(0u16, |a, n| a.wrapping_add(n ^ 0xffff));
    for (i, n) in [sum, turned].into_iter().enumerate() {
        let n = if n == 0xffff { 0 } else { n };
        b[check + i * 2..check + i * 2 + 2].copy_from_slice(&n.to_be_bytes());
    }
}

/// A formatted card of 4 megabits with these saves (game and maker, name, when), two blocks each that don't lie side
/// by side.
pub(crate) fn card(saves: &[(&str, &str, u32)]) -> Vec<u8> {
    let mut out = vec![0xff; 4 * MBIT as usize];
    let blocks = out.len() / BLOCK;
    let half = (blocks - LISTS) / 2;
    out[..0x26].fill(0);
    out[0x23] = 4;
    put_right(&mut out[..BLOCK], 0..0x1fc, 0x1fc);
    for i in [1, 2] {
        let b = &mut out[i * BLOCK..(i + 1) * BLOCK];
        for (n, (game, name, when)) in saves.iter().enumerate() {
            let e = &mut b[n * ENTRY..(n + 1) * ENTRY];
            e[..6].copy_from_slice(game.as_bytes());
            e[8..0x28].fill(0);
            e[8..8 + name.len()].copy_from_slice(name.as_bytes());
            e[0x28..0x2c].copy_from_slice(&when.to_be_bytes());
            e[0x35] = 0;
            e[0x36..0x38].copy_from_slice(&((LISTS + n) as u16).to_be_bytes());
            e[0x38..0x3a].copy_from_slice(&2u16.to_be_bytes());
        }
        b[0x1ffa..0x1ffc].copy_from_slice(&(i as u16).to_be_bytes());
        put_right(b, 0..0x1ffc, 0x1ffc);
    }
    for i in [3, 4] {
        let b = &mut out[i * BLOCK..(i + 1) * BLOCK];
        b.fill(0);
        b[4..6].copy_from_slice(&(i as u16).to_be_bytes());
        b[6..8].copy_from_slice(&((blocks - LISTS - saves.len() * 2) as u16).to_be_bytes());
        for n in 0..saves.len() {
            let next = (LISTS + half + n) as u16;
            b[0xa + n * 2..0xc + n * 2].copy_from_slice(&next.to_be_bytes());
            b[0xa + (half + n) * 2..0xc + (half + n) * 2].copy_from_slice(&[0xff, 0xff]);
        }
        put_right(b, 4..BLOCK, 0);
    }
    out
}

fn of(bytes: &[u8]) -> Card {
    read(&mut Cursor::new(bytes), bytes.len() as u64).unwrap()
}

fn names(c: Card) -> Option<Vec<String>> {
    match c {
        Card::Saves(v) => v.map(|v| v.into_iter().map(|s| s.folder).collect()),
        other => panic!("{other:?}"),
    }
}

const TWO: [(&str, &str, u32); 2] = [("GTSE01", "quest data", 7), ("GOTE52", "racer", 8)];

#[test]
fn the_saves_on_a_card_are_told() {
    assert_eq!(names(of(&card(&[]))), Some(vec![]));
    assert_eq!(names(of(&card(&TWO))), Some(vec!["GOTE52 racer".into(), "GTSE01 quest data".into()]));
    assert_eq!((serial("GTSE01 quest data"), serial("GT?E01 x"), serial("GTS")), (Some("GTSE01"), None, None));
    // One that was written again is another version of it.
    let later = card(&[("GTSE01", "quest data", 9), TWO[1]]);
    assert_ne!(of(&later), of(&card(&TWO)));
}

#[test]
fn what_is_no_card_isnt_taken_for_one() {
    let whole = card(&TWO);
    assert_eq!(of(&whole[1..]), Card::Not);
    assert_eq!(of(&vec![0xff; whole.len()]), Card::Blank);
    assert_eq!(of(&vec![0; whole.len()]), Card::Not);
    // Its first block is damaged, or it was cut off to another card's size, or made longer.
    let mut bad = whole.clone();
    bad[3] ^= 1;
    assert_eq!(of(&bad), Card::Not);
    assert_eq!(of(&[whole.as_slice(), &vec![0xff; whole.len()]].concat()), Card::Not);
}

#[test]
fn one_damaged_list_is_made_up_for_and_two_arent() {
    let whole = card(&TWO);
    let hit = |blocks: &[usize]| {
        let mut b = whole.clone();
        blocks.iter().for_each(|i| b[i * BLOCK + 100] ^= 1);
        names(of(&b))
    };
    for one in 1..LISTS {
        assert_eq!(hit(&[one]), names(of(&whole)), "{one}");
        for two in one + 1..LISTS {
            assert_eq!(hit(&[one, two]), None, "{one} {two}");
        }
    }
}

#[test]
fn the_newer_list_counts() {
    let (old, new) = (card(&TWO[..1]), card(&TWO));
    let mut b = new.clone();
    // (The first list and map are older, as they are after one more save.)
    b[BLOCK..2 * BLOCK].copy_from_slice(&old[BLOCK..2 * BLOCK]);
    b[3 * BLOCK..4 * BLOCK].copy_from_slice(&old[3 * BLOCK..4 * BLOCK]);
    assert_eq!(names(of(&b)), names(of(&new)));
}

/// Numbers that lead out of the card, or around in it, end nowhere.
#[test]
fn made_up_numbers_are_a_damaged_card() {
    for (at, n) in
        [(0x36, 0u16), (0x36, 4), (0x36, 64), (0x36, 0xffff), (0x38, 0), (0x38, 1), (0x38, 3), (0x38, 0xffff)]
    {
        let mut b = card(&TWO);
        for i in [1, 2] {
            let list = &mut b[i * BLOCK..(i + 1) * BLOCK];
            list[at..at + 2].copy_from_slice(&n.to_be_bytes());
            put_right(list, 0..0x1ffc, 0x1ffc);
        }
        assert_eq!(names(of(&b)), None, "{at:#x} {n}");
    }
    // A block that comes after itself.
    let mut b = card(&TWO);
    for i in [3, 4] {
        let map = &mut b[i * BLOCK..(i + 1) * BLOCK];
        map[0xa..0xc].copy_from_slice(&(LISTS as u16).to_be_bytes());
        put_right(map, 4..BLOCK, 0);
    }
    assert_eq!(names(of(&b)), None);
}
