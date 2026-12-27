use super::*;
use std::io::Cursor;

/// A file of a made-up save: its name, size and the day it was written.
pub(crate) type File<'a> = (&'a str, u32, u8);

/// A made-up card of `mb` MB with these folders, each with its files. `raw`: with the check data after each page.
pub(crate) fn card(mb: usize, raw: bool, saves: &[(&str, &[File])]) -> Vec<u8> {
    let clusters = mb * 1024;
    let lists = clusters.div_ceil(NUMBERS);
    let data = 9 + lists;
    let used = clusters - data - 16;
    let mut plain = vec![0xff; clusters * CLUSTER];
    let mut fat = vec![0x7fff_ffff_u32; lists * NUMBERS];
    let put = |b: &mut [u8], at: usize, n: u32| b[at..at + 4].copy_from_slice(&n.to_le_bytes());
    // The first cluster says how the card is laid out.
    plain[..CLUSTER].fill(0);
    plain[..MAGIC.len()].copy_from_slice(MAGIC);
    plain[40..42].copy_from_slice(&512u16.to_le_bytes());
    plain[42..44].copy_from_slice(&2u16.to_le_bytes());
    for (at, n) in [(48, clusters), (52, data), (56, used), (60, 0), (80, 8)] {
        put(&mut plain, at, n as u32);
    }
    for i in 0..lists {
        put(&mut plain, 8 * CLUSTER + i * 4, (9 + i) as u32);
    }
    let entry = |mode: u16, length: usize, cluster: usize, day: u8, name: &str| {
        let mut e = vec![0u8; PAGE];
        e[..2].copy_from_slice(&mode.to_le_bytes());
        put(&mut e, 4, length as u32);
        put(&mut e, 16, cluster as u32);
        e[24..32].copy_from_slice(&[0, 1, 2, 3, day, 5, 0xd6, 0x07]);
        e[64..64 + name.len()].copy_from_slice(name.as_bytes());
        e
    };
    // Each folder's list, the root's first: clusters that aren't beside each other.
    let mut free = saves.len().div_ceil(2) + 2;
    let mut write = |first: usize, entries: Vec<Vec<u8>>, plain: &mut Vec<u8>| {
        let mut at = first;
        for (i, two) in entries.chunks(2).enumerate() {
            if i > 0 {
                fat[at] = 0x8000_0000 | free as u32;
                at = free;
                free += 1;
            }
            fat[at] = u32::MAX;
            for (n, e) in two.iter().enumerate() {
                let to = (data + at) * CLUSTER + n * PAGE;
                plain[to..to + PAGE].copy_from_slice(e);
            }
        }
        let next = free;
        free += 1;
        next
    };
    let dot = |n: usize| vec![entry(0x8427, n, 0, 1, "."), entry(0xa426, 0, 0, 1, "..")];
    let mut root = dot(saves.len() + 2);
    let mut at = write(0, vec![vec![0; PAGE]], &mut plain);
    for (name, files) in saves {
        root.push(entry(0x8427, files.len() + 2, at, 1, name));
        let mut list = dot(0);
        list.extend(files.iter().map(|(n, size, day)| entry(0x8497, *size as usize, 0, *day, n)));
        at = write(at, list, &mut plain);
    }
    write(0, root, &mut plain);
    for (i, n) in fat.iter().enumerate() {
        put(&mut plain, 9 * CLUSTER + i * 4, *n);
    }
    if !raw {
        return plain;
    }
    plain.chunks(PAGE).flat_map(|p| p.iter().copied().chain([0u8; 16])).collect()
}

fn read_bytes(b: Vec<u8>) -> Card {
    let len = b.len() as u64;
    read(&mut Cursor::new(b), len).unwrap()
}

fn folders(c: Card) -> Vec<String> {
    let Card::Saves(Some(v)) = c else { panic!("{c:?}") };
    v.into_iter().map(|s| s.folder).collect()
}

const QUEST: (&str, &[File]) = ("BASLUS-12345QUEST", &[("icon.sys", 964, 1), ("BASLUS-12345QUEST", 60_000, 2)]);
const OTHER: (&str, &[File]) = ("BESLES-54321", &[("save", 10, 1)]);

#[test]
fn the_games_on_cards_of_every_size() {
    for mb in [8, 16, 32, 64] {
        for raw in [true, false] {
            let c = card(mb, raw, &[QUEST, OTHER, ("BADATA-SYSTEM", &[("BXDATA-SYSTEM", 5, 1)])]);
            assert_eq!(folders(read_bytes(c)), ["BADATA-SYSTEM", "BASLUS-12345QUEST", "BESLES-54321"], "{mb} {raw}");
        }
    }
    assert_eq!(card(64, true, &[]).len() as u64, LARGEST);
    let Card::Saves(Some(v)) = read_bytes(card(8, true, &[QUEST, OTHER, ("BADATA-SYSTEM", &[])])) else { panic!() };
    assert_eq!(v.iter().map(|s| serial(&s.folder)).collect::<Vec<_>>(), [None, Some("SLUS-12345"), Some("SLES-54321")]);
    assert_eq!(v.iter().map(|s| is_system(&s.folder)).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(read_bytes(card(8, true, &[])), Card::Saves(Some(vec![])), "formatted, and nothing on it");
}

#[test]
fn a_long_list_of_saves_is_read_whole() {
    let names: Vec<String> = (0..301).map(|i| format!("BASLUS-{i:05}A")).collect();
    let files: Vec<File> = vec![("a", 1, 1), ("b", 2, 1), ("c", 3, 1)];
    let saves: Vec<(&str, &[File])> = names.iter().map(|n| (n.as_str(), files.as_slice())).collect();
    let c = read_bytes(card(8, true, &saves));
    let Card::Saves(Some(v)) = &c else { panic!() };
    assert!(v.iter().all(|s| s.files.len() == 3));
    assert_eq!(folders(c), names);
}

#[test]
fn what_is_no_card_or_an_empty_one() {
    assert_eq!(read_bytes(vec![0xff; 8 * 1024 * 1024 / 512 * 528]), Card::Blank);
    assert_eq!(read_bytes(vec![0; 8 * 1024 * 1024]), Card::Not, "another file of a card's size");
    let mut c = card(8, true, &[QUEST]);
    c.pop();
    assert_eq!(read_bytes(c), Card::Not, "cut short");
    assert_eq!(read_bytes(vec![]), Card::Not);
    // An error of the disk isn't a damaged card.
    let half = card(8, true, &[QUEST])[..5000].to_vec();
    assert!(read(&mut Cursor::new(half), 8 * 1024 * 1024 / 512 * 528).is_err());
}

/// Every number that leads somewhere, set to lead elsewhere: nothing is guessed, and it always ends.
#[test]
fn a_damaged_card_is_said_to_be_unreadable() {
    let good = card(8, false, &[QUEST, OTHER, ("BASLUS-00001", &[("a", 1, 1)])]);
    let data = 9 + 32;
    let set = |at: usize, n: u32| {
        let mut c = good.clone();
        c[at..at + 4].copy_from_slice(&n.to_le_bytes());
        read_bytes(c)
    };
    let unreadable = Card::Saves(None);
    for (at, what) in [(48, "size"), (52, "where the files start"), (56, "end"), (60, "root"), (80, "first list")] {
        for n in [0x7fff_fff0, u32::MAX] {
            assert_eq!(set(at, n), unreadable, "{what}");
        }
    }
    assert_eq!(set(8 * CLUSTER, 0xffff_fff0), unreadable, "a list past the end");
    assert_eq!(set(9 * CLUSTER, 0x7fff_ffff), unreadable, "the root's cluster isn't in use");
    assert_eq!(set(9 * CLUSTER, 0xffff_fff0), unreadable, "leads past the end");
    // It leads back into itself, and says it is endless.
    let mut c = good.clone();
    c[9 * CLUSTER..9 * CLUSTER + 4].copy_from_slice(&0x8000_0000_u32.to_le_bytes());
    c[data * CLUSTER + 4..data * CLUSTER + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(read_bytes(c), unreadable);
}

#[test]
fn random_bytes_never_panic() {
    let good = card(8, true, &[QUEST, OTHER]);
    let mut n = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        n ^= n << 13;
        n ^= n >> 7;
        n ^= n << 17;
        n as usize
    };
    for _ in 0..300 {
        let mut c = good.clone();
        for _ in 0..40 {
            // Where the lists are.
            let at = [next() % 340, 8 * 1056 + next() % 1056, 9 * 1056 + next() % 200, 41 * 1056 + next() % 9000];
            c[at[next() % 4]] = next() as u8;
        }
        read_bytes(c);
    }
}

#[test]
fn what_changed_on_a_card() {
    let saves = |v: &[(&str, &[File])]| match read_bytes(card(8, true, v)) {
        Card::Saves(Some(v)) => v,
        c => panic!("{c:?}"),
    };
    let then = saves(&[QUEST, OTHER]);
    assert_eq!(compare(&then, &saves(&[OTHER, QUEST])), Compared::default(), "in another order");
    let later = saves(&[("BASLUS-12345QUEST", &[("icon.sys", 964, 1), ("BASLUS-12345QUEST", 60_000, 9)]), OTHER]);
    let names = |v: &[Save]| v.iter().map(|s| s.folder.clone()).collect::<Vec<_>>();
    assert_eq!(names(&compare(&then, &later).changed), ["BASLUS-12345QUEST"]);
    let c = compare(&then, &saves(&[OTHER, ("BASLUS-00001", &[])]));
    assert_eq!((names(&c.changed), names(&c.new)), (vec![], vec!["BASLUS-00001".to_string()]));
}

/// A save with no files, for tests that only need its game.
pub(crate) fn save(folder: &str) -> Save {
    Save { folder: folder.into(), files: vec![] }
}
