use super::*;
use std::io::Cursor;

/// A file of a made-up save: its name, size and the day it was written, which its contents go by too.
pub(crate) type File<'a> = (&'a str, u32, u8);

/// What is in such a file.
pub(super) fn contents((name, size, day): File) -> Vec<u8> {
    let seed = name.bytes().fold(u32::from(day) + 1, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
    (0..size).map(|i| (seed.wrapping_add(i).wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

fn put_u32(b: &mut [u8], at: usize, n: usize) {
    b[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

/// An entry of a folder. `at`: the first cluster, and for "." the folder's own place in the one above.
fn entry(mode: u16, length: usize, at: (usize, usize), day: u8, name: &str) -> Vec<u8> {
    let mut e = vec![0u8; PAGE];
    e[..2].copy_from_slice(&mode.to_le_bytes());
    put_u32(&mut e, 4, length);
    put_u32(&mut e, 16, at.0);
    put_u32(&mut e, 20, at.1);
    e[24..32].copy_from_slice(&[0, 1, 2, 3, day, 5, 0xd6, 0x07]);
    e[64..64 + name.len()].copy_from_slice(name.as_bytes());
    e
}

/// The clusters of a made-up card.
struct Making {
    plain: Vec<u8>,
    fat: Vec<u32>,
    data: usize,
    free: usize,
}

impl Making {
    /// `bytes` in clusters of their own, the last one first. The first one's number.
    fn write(&mut self, bytes: &[u8]) -> usize {
        let count = bytes.len().div_ceil(CLUSTER);
        let mine: Vec<usize> = (self.free..self.free + count).rev().collect();
        self.free += count;
        self.fill(&mine, bytes);
        mine.first().map_or(u32::MAX as usize, |n| *n)
    }

    fn fill(&mut self, mine: &[usize], bytes: &[u8]) {
        for (i, (n, part)) in mine.iter().zip(bytes.chunks(CLUSTER)).enumerate() {
            self.fat[*n] = mine.get(i + 1).map_or(u32::MAX, |next| 0x8000_0000 | *next as u32);
            let to = (self.data + n) * CLUSTER;
            self.plain[to..to + CLUSTER].fill(0);
            self.plain[to..to + part.len()].copy_from_slice(part);
        }
    }
}

/// A made-up card of `mb` MB with these folders, each with its files. `raw`: with the check data after each page.
pub(crate) fn card(mb: usize, raw: bool, saves: &[(&str, &[File])]) -> Vec<u8> {
    let clusters = mb * 1024;
    let lists = clusters.div_ceil(NUMBERS);
    let data = 9 + lists;
    let mut plain = vec![0xff; clusters * CLUSTER];
    // The first cluster says how the card is laid out.
    plain[..CLUSTER].fill(0);
    plain[..MAGIC.len()].copy_from_slice(MAGIC);
    for (at, n) in [(40, 512u16), (42, 2), (44, 16)] {
        plain[at..at + 2].copy_from_slice(&n.to_le_bytes());
    }
    let blocks = clusters / 8;
    let used = clusters - data - 16;
    for (at, n) in [(48, clusters), (52, data), (56, used), (60, 0), (64, blocks - 1), (68, blocks - 2), (80, 8)] {
        put_u32(&mut plain, at, n);
    }
    plain[208..336].fill(0xff);
    for i in 0..lists {
        put_u32(&mut plain, 8 * CLUSTER + i * 4, 9 + i);
    }
    // The root's list first, then each folder's with its files.
    let of_root = (saves.len() + 2).div_ceil(2);
    let mut m = Making { plain, fat: vec![0x7fff_ffff; lists * NUMBERS], data, free: of_root };
    let dots = |n: usize, at: usize| [entry(0x8427, n, (0, at), 1, "."), entry(0xa426, 0, (0, 0), 1, "..")].concat();
    let mut root = dots(saves.len() + 2, 0);
    for (i, (name, files)) in saves.iter().enumerate() {
        let mut list = dots(0, i + 2);
        for f in *files {
            let at = m.write(&contents(*f));
            list.extend(entry(0x8497, f.1 as usize, (at, 0), f.2, f.0));
        }
        let at = m.write(&list);
        root.extend(entry(0x8427, files.len() + 2, (at, 0), 1, name));
    }
    let mine: Vec<usize> = (0..of_root).collect();
    m.fill(&mine, &root);
    let Making { mut plain, fat, .. } = m;
    for (i, n) in fat.iter().enumerate() {
        put_u32(&mut plain, 9 * CLUSTER + i * 4, *n as usize);
    }
    if raw { with_check_data(&plain) } else { plain }
}

/// A plain card as PCSX2 keeps it: with the check data after each page.
pub(super) fn with_check_data(plain: &[u8]) -> Vec<u8> {
    // (A page never written is all ones, its check data too.)
    let spare = |p: &[u8]| if p.iter().all(|b| *b == 0xff) { [0xff; 16] } else { put::check_data(p) };
    plain.chunks(PAGE).flat_map(|p| p.iter().copied().chain(spare(p))).collect()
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
