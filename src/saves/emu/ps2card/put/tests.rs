//! One game's folders put on made-up cards. Every new card is also read by the reader the pages use, and
//! judged by `proof`.

use super::super::tests::{File, card, contents, with_check_data};
use super::super::{Card, proof, read};
use super::*;

const SYSTEM: (&str, &[File]) = ("BADATA-SYSTEM", &[("BXDATA-SYSTEM", 5, 1)]);
/// The first cluster of the files on a card of 8 MB, and how many of them the console takes.
const DATA: usize = 41;
const TAKEN: usize = 8001;

type Folders<'a> = &'a [(&'a str, &'a [File<'a>])];

/// `put`, and what a proof and the reader say of it.
fn put_back(here: &[u8], backup: &[u8], named: &[&str]) -> Result<Vec<u8>, No> {
    let named: Vec<String> = named.iter().map(|n| n.to_string()).collect();
    let new = put(here.to_vec(), backup.to_vec(), &named)?;
    assert_eq!(proof::check(here, backup, &new, &named), Ok(()));
    assert_eq!(proof::is_there(&new, backup, &named), Ok(true));
    let (then, there, now) = (saves(here), saves(backup), saves(&new));
    for s in &now {
        let of = if named.contains(&s.folder) { &there } else { &then };
        assert!(of.contains(s), "{}", s.folder);
    }
    assert!(then.iter().all(|s| now.iter().any(|n| n.folder == s.folder)));
    Ok(new)
}

fn saves(c: &[u8]) -> Vec<super::super::Save> {
    match read(&mut std::io::Cursor::new(c), c.len() as u64).unwrap() {
        Card::Saves(Some(v)) => v,
        c => panic!("{c:?}"),
    }
}

fn names(c: &[u8]) -> Vec<String> {
    saves(c).into_iter().map(|s| s.folder).collect()
}

/// What is in a file on a card, by the writer's own reader.
fn file(c: &[u8], folder: &str, file: &str) -> Vec<u8> {
    let c = Image::open(c.to_vec()).unwrap();
    let (_, root) = c.root().unwrap();
    let e = root.iter().find(|e| is_there(e) && name(e) == folder).unwrap();
    let Ok((f, _)) = c.folder(e) else { panic!() };
    let (e, bytes) = f.files.into_iter().find(|(e, _)| name(e) == file).unwrap();
    let mut out = bytes.concat();
    out.truncate(length(&e));
    out
}

/// A plain card of 8 MB changed by hand.
pub(in super::super) struct Hand(pub Vec<u8>);

impl Hand {
    pub fn fat(&mut self, n: usize) -> &mut [u8] {
        &mut self.0[9 * CLUSTER + n * 4..][..4]
    }

    pub fn next(&mut self, n: usize) -> u32 {
        u32_at(self.fat(n), 0) as u32
    }

    /// Where the entry `i` of the root is. (Its clusters are the first ones, in order.)
    pub fn entry(i: usize) -> usize {
        DATA * CLUSTER + i * PAGE
    }

    /// The folder at `i` in the root and its files are deleted, as the console does it.
    pub fn delete(&mut self, i: usize) {
        let at = Hand::entry(i);
        let first_of = |c: &[u8], at: usize| u32_at(c, at + 16);
        let list = first_of(&self.0, at);
        let mut free = vec![list];
        let (mut n, mut left) = (list, u32_at(&self.0, at + 4));
        while left > 0 {
            for e in 0..left.min(2) {
                let at = (DATA + n) * CLUSTER + e * PAGE;
                if self.0[at + 64] != b'.' && u32_at(&self.0, at + 4) > 0 {
                    free.push(first_of(&self.0, at));
                }
            }
            left -= left.min(2);
            n = (self.next(n) & !IN_USE) as usize;
        }
        for mut n in free {
            loop {
                let next = self.next(n);
                self.fat(n).copy_from_slice(&(next & !IN_USE).to_le_bytes());
                if next == LAST {
                    break;
                }
                n = (next & !IN_USE) as usize;
            }
        }
        self.0[at + 1] &= 0x7f;
    }

    /// Every free cluster but `leave` is a file nobody has.
    pub fn fill(&mut self, leave: usize) {
        let free: Vec<usize> = (0..TAKEN).filter(|n| self.next(*n) & IN_USE == 0).collect();
        for n in &free[leave..] {
            self.fat(*n).fill(0xff);
        }
    }
}

/// As ps2sdk's memory card driver (mcman) and PCSX2 both list them: the bytes 0x00 to 0x0f, and every 16th.
const LISTED_LOW: [u8; 16] =
    [0x00, 0x87, 0x96, 0x11, 0xa5, 0x22, 0x33, 0xb4, 0xb4, 0x33, 0x22, 0xa5, 0x11, 0x96, 0x87, 0x00];
const LISTED_HIGH: [u8; 16] =
    [0x00, 0xc3, 0xd2, 0x11, 0xe1, 0x22, 0x33, 0xf0, 0xf0, 0x33, 0x22, 0xe1, 0x11, 0xd2, 0xc3, 0x00];

#[test]
fn the_check_data_goes_by_the_consoles_own_table() {
    for b in 0..256 {
        // (Every other one in the list is the two of its halves together.)
        assert_eq!(COLUMNS[b], LISTED_HIGH[b >> 4] ^ LISTED_LOW[b & 15], "{b:#x}");
    }
    // Four in the middle of the list, as they are there.
    assert_eq!([COLUMNS[0x5a], COLUMNS[0x7f], COLUMNS[0x96], COLUMNS[0xc5]], [0x00, 0xf0, 0x00, 0x33]);
}

#[test]
fn the_check_data_of_a_page() {
    let of = |page: &[u8]| check_data(page)[..3].to_vec();
    assert_eq!(of(&[0; PAGE]), [0x77, 0x7f, 0x7f]);
    assert_eq!(of(&[0xff; PAGE]), [0x77, 0x7f, 0x7f]);
    // The first bit of all, and the last one of a part.
    let mut page = [0; PAGE];
    page[0] = 1;
    assert_eq!(check_data(&page), [0x70, 0, 0x7f, 0x77, 0x7f, 0x7f, 0x77, 0x7f, 0x7f, 0x77, 0x7f, 0x7f, 0, 0, 0, 0]);
    page[0] = 0;
    page[127] = 0x80;
    assert_eq!(of(&page), [0x07, 0x7f, 0]);
}

#[test]
fn one_game_goes_back_and_the_others_stay() {
    let quest = |day| [("icon.sys", 964, 1), ("data", 70_000, day), ("empty", 0, day)];
    let (old, new) = (quest(1), quest(9));
    let racer = |day| [("save", 3000, day)];
    let (racer_old, racer_new) = (racer(1), racer(9));
    let backup: Folders = &[("BASLUS-12345Q", &old), SYSTEM, ("BESLES-54321R", &racer_old)];
    let here: Folders = &[SYSTEM, ("BESLES-54321R", &racer_new), ("BASLUS-12345Q", &new)];
    for (raw, other) in [(true, true), (true, false), (false, true), (false, false)] {
        for mb in [8, 16] {
            let new = put_back(&card(8, raw, here), &card(mb, other, backup), &["BASLUS-12345Q"]).unwrap();
            assert_eq!(new.len(), card(8, raw, &[]).len());
            assert_eq!(file(&new, "BASLUS-12345Q", "data"), contents(("data", 70_000, 1)));
            assert_eq!(file(&new, "BESLES-54321R", "save"), contents(("save", 3000, 9)));
            assert_eq!(file(&new, "BADATA-SYSTEM", "BXDATA-SYSTEM"), contents(("BXDATA-SYSTEM", 5, 1)));
        }
    }
    // The largest card.
    put_back(&card(64, true, here), &card(8, true, backup), &["BASLUS-12345Q"]).unwrap();
}

/// Formatting a card, the console writes eight bytes behind the header and leaves the check data of that page as
/// it is for an empty one (seen on a card formatted by the BIOS in PCSX2). That isn't damage.
#[test]
fn a_card_the_console_formatted_is_taken() {
    let formatted = |own: u8, folders: Folders| {
        let mut c = card(8, true, folders);
        let page = &mut c[RAW_PAGE..2 * RAW_PAGE];
        page.fill(0xff);
        page[..8].copy_from_slice(&[0x1d, 0x8f, 0x49, own, 0x05, 0x7e, 0xd8, 0x19]);
        page[PAGE..].copy_from_slice(&check_data(&[0xff; PAGE]));
        assert_ne!(page[PAGE..], check_data(&page[..PAGE]));
        c
    };
    let quest = |day| [("data", 70_000, day)];
    let (old, new) = (quest(1), quest(9));
    let here = formatted(7, &[("BASLUS-12345Q", &new), SYSTEM]);
    let after = put_back(&here, &formatted(3, &[SYSTEM, ("BASLUS-12345Q", &old)]), &["BASLUS-12345Q"]).unwrap();
    assert_eq!(file(&after, "BASLUS-12345Q", "data"), contents(("data", 70_000, 1)));
    // That page stays this card's own.
    assert_eq!(after[..2 * RAW_PAGE], here[..2 * RAW_PAGE]);
    // The header's own check data still counts.
    let mut c = here.clone();
    c[300] ^= 1;
    assert_eq!(put(c, here, &["BASLUS-12345Q".into()]), Err(No::Card));
}

#[test]
fn a_game_that_isnt_on_the_card_comes_back() {
    let f: &[File] = &[("a", 5000, 1), ("b", 1, 1), ("c", 1024, 1)];
    let backup = card(8, true, &[("BASLUS-00001A", f), ("BASLUS-00002B", f)]);
    // At the end of the root, in a cluster that is there already or one more.
    for others in [&[("BASLUS-00009X", f)][..], &[("BASLUS-00009X", f), ("BASLUS-00008Y", f)], &[]] {
        let new = put_back(&card(8, true, others), &backup, &["BASLUS-00002B"]).unwrap();
        assert_eq!(names(&new).len(), others.len() + 1);
        let new = put_back(&new, &backup, &["BASLUS-00001A"]).unwrap();
        assert_eq!(names(&new).len(), others.len() + 2);
    }
    // In the place of a deleted one, whose files' room is free again.
    let mut hand = Hand(card(8, false, &[("BASLUS-00009X", f), ("BASLUS-00008Y", f)]));
    hand.delete(2);
    let new = put_back(&with_check_data(&hand.0), &backup, &["BASLUS-00001A"]).unwrap();
    assert_eq!(names(&new), ["BASLUS-00001A", "BASLUS-00008Y"]);
    let c = Image::open(new).unwrap();
    assert_eq!(c.root().unwrap().1.len(), 4, "the root got no longer");
}

#[test]
fn a_game_with_several_folders() {
    let day = |d| [("a", 2500, d)];
    let (old, new) = (day(1), day(9));
    let backup = card(8, true, &[("BASLUS-00001A", &old), ("BASLUS-00001B", &old), ("BASLUS-00007Z", &old)]);
    let here = card(8, true, &[("BASLUS-00001C", &new), ("BASLUS-00001B", &new), ("BASLUS-00007Z", &new)]);
    let made = put_back(&here, &backup, &["BASLUS-00001A", "BASLUS-00001B"]).unwrap();
    assert_eq!(names(&made), ["BASLUS-00001A", "BASLUS-00001B", "BASLUS-00001C", "BASLUS-00007Z"]);
    assert_eq!(file(&made, "BASLUS-00001B", "a"), contents(("a", 2500, 1)));
    assert_eq!(file(&made, "BASLUS-00001C", "a"), contents(("a", 2500, 9)), "one made since stays");
    // Two that are new: a place for each.
    let empty = card(8, true, &[]);
    assert_eq!(names(&put_back(&empty, &backup, &["BASLUS-00001B", "BASLUS-00001A"]).unwrap()).len(), 2);
}

/// Files deleted out of the game's folder: what is left of them in the backup's list doesn't come along.
#[test]
fn a_folder_with_deleted_files() {
    let f: &[File] = &[("a", 5000, 1), ("b", 1000, 1), ("c", 3000, 1), ("d", 700, 1)];
    let mut backup = Hand(card(8, false, &[("BASLUS-00001A", f)]));
    let list = u32_at(&backup.0, Hand::entry(2) + 16);
    let second = (backup.next(list) & !IN_USE) as usize;
    // "b", of one cluster: the last of the list's second one.
    let b = (DATA + second) * CLUSTER + PAGE;
    assert_eq!(backup.0[b + 64], b'b');
    backup.0[b + 1] &= 0x7f;
    let its = u32_at(&backup.0, b + 16);
    backup.fat(its).copy_from_slice(&0x7fff_ffff_u32.to_le_bytes());
    let backup = with_check_data(&backup.0);
    let here = card(8, true, &[("BASLUS-00001A", &[("a", 10, 9)]), ("BASLUS-00002B", f)]);
    let new = put_back(&here, &backup, &["BASLUS-00001A"]).unwrap();
    let c = Image::open(new.clone()).unwrap();
    assert_eq!(length(&c.root().unwrap().1[2]), 5, "the two of its own, and three files");
    assert_eq!(file(&new, "BASLUS-00001A", "d"), contents(("d", 700, 1)));
}

#[test]
fn a_full_card() {
    let (old, new): (&[File], &[File]) = (&[("a", 9 * 1024, 1)], &[("a", 6 * 1024, 9)]);
    let backup = card(8, true, &[("BASLUS-00001A", old)]);
    let full = |leave: usize| {
        let mut c = Hand(card(8, false, &[("BASLUS-00001A", new), ("BASLUS-00002B", new)]));
        c.fill(leave);
        put_back(&with_check_data(&c.0), &backup, &["BASLUS-00001A"])
    };
    // (Its old files' room counts.)
    assert_eq!(full(0), Err(No::Room(3 * 1024)));
    assert_eq!(full(2), Err(No::Room(1024)));
    full(3).unwrap();
    // The console's own reserve isn't touched.
    let c = Image::open(card(8, true, &[])).unwrap();
    assert_eq!((c.free().last(), c.used), (Some(&(TAKEN - 1)), 8135));
}

#[test]
fn a_bad_block_is_left_alone() {
    let mut c = Hand(card(8, false, &[]));
    // Blocks 6 and 7: the clusters 48 to 63 of the card, 7 to 22 of the files.
    c.0[208..216].copy_from_slice(&[6, 0, 0, 0, 7, 0, 0, 0]);
    let c = with_check_data(&c.0);
    let free = Image::open(c.clone()).unwrap().free();
    assert!((1..7).chain(23..30).all(|n| free.contains(&n)) && (7..23).all(|n| !free.contains(&n)));
    put_back(&c, &card(8, true, &[("BASLUS-00001A", &[("a", 40_000, 1)])]), &["BASLUS-00001A"]).unwrap();
}

/// What doesn't add up is refused, on either card.
#[test]
fn a_damaged_card_is_refused() {
    let f: &[File] = &[("a", 5000, 1), ("b", 3000, 1)];
    let good = card(8, false, &[("BASLUS-00001A", f), ("BASLUS-00002B", f)]);
    let named = ["BASLUS-00001A".to_string()];
    let refused = |c: Hand| {
        let c = with_check_data(&c.0);
        let raw = with_check_data(&good);
        assert_eq!(put(c.clone(), raw.clone(), &named), Err(No::Card));
        assert_eq!(put(raw, c, &named), Err(No::Backup));
    };
    let hand = || Hand(good.clone());
    let first = |c: &Hand, i: usize| u32_at(&c.0, Hand::entry(i) + 16);
    // The other game's list, and one of its files: free, or the chosen one's too, or endless, or past the end.
    let mut c = hand();
    let n = first(&c, 3);
    c.fat(n).copy_from_slice(&0x7fff_ffff_u32.to_le_bytes());
    refused(c);
    let mut c = hand();
    let mine = first(&c, 2);
    set(&mut c.0, Hand::entry(3) + 16, mine);
    refused(c);
    let mut c = hand();
    let n = first(&c, 3);
    c.fat(n).copy_from_slice(&(IN_USE | n as u32).to_le_bytes());
    refused(c);
    let mut c = hand();
    set(&mut c.0, Hand::entry(3) + 16, 8135);
    refused(c);
    // A folder longer than its clusters, and a root that is.
    for i in [0, 3] {
        let mut c = hand();
        set(&mut c.0, Hand::entry(i) + 4, 90);
        refused(c);
    }
    // Two folders of one name.
    let mut c = hand();
    let name = c.0[Hand::entry(2) + 64..Hand::entry(2) + 96].to_vec();
    c.0[Hand::entry(3) + 64..Hand::entry(3) + 96].copy_from_slice(&name);
    refused(c);
    // One part of the FAT listed twice.
    let mut c = hand();
    set(&mut c.0, 8 * CLUSTER + 4, 9);
    refused(c);
    // The check data of the FAT, of a list and of a file of the game is wrong.
    let raw = with_check_data(&good);
    let list = first(&hand(), 2);
    for n in [9, DATA, DATA + list] {
        let mut c = raw.clone();
        c[n * 2 * RAW_PAGE + 5] ^= 1;
        assert_eq!(put(c, raw.clone(), &named), Err(No::Card), "{n}");
    }
    let mut c = raw.clone();
    let at = c.windows(64).position(|w| w == &contents(("a", 5000, 1))[..64]).unwrap();
    c[at] ^= 1;
    assert_eq!(put(raw.clone(), c, &named), Err(No::Backup), "a file of the game");
    // Not on the backup, no card at all, and a blank one.
    assert_eq!(put(raw.clone(), raw.clone(), &["BASLUS-00003C".into()]), Err(No::Backup));
    assert_eq!(put(vec![0; raw.len()], raw.clone(), &named), Err(No::Card));
    assert_eq!(put(vec![0xff; raw.len()], raw.clone(), &named), Err(No::Card));
    assert_eq!(put(vec![], raw, &named), Err(No::Card));
}

/// The console would finish that write over ours.
#[test]
fn a_card_with_an_unfinished_write_is_refused() {
    let f: &[File] = &[("a", 5000, 1)];
    let good = card(8, true, &[("BASLUS-00001A", f)]);
    let mut c = card(8, false, &[("BASLUS-00001A", f)]);
    c[1022 * 8 * CLUSTER..][..4].copy_from_slice(&300u32.to_le_bytes());
    let c = with_check_data(&c);
    let named = ["BASLUS-00001A".to_string()];
    assert_eq!(put(c.clone(), good.clone(), &named), Err(No::CutOff(true)));
    assert_eq!(put(good, c, &named), Err(No::CutOff(false)));
}

#[test]
fn folders_in_a_games_folder_are_refused() {
    let f: &[File] = &[("a", 5000, 1), ("b", 512, 1)];
    let named = ["BASLUS-00001A".to_string()];
    let good = card(8, true, &[("BASLUS-00001A", f), ("BASLUS-00002B", f)]);
    // "b" is a folder with nothing in it now.
    let nested = |i: usize| {
        let mut c = Hand(card(8, false, &[("BASLUS-00001A", f), ("BASLUS-00002B", f)]));
        let list = u32_at(&c.0, Hand::entry(i) + 16);
        let second = (c.next(list) & !IN_USE) as usize;
        let at = (DATA + second) * CLUSTER + PAGE;
        assert_eq!(c.0[at + 64], b'b');
        c.0[at..at + 2].copy_from_slice(&0x8427u16.to_le_bytes());
        set(&mut c.0, at + 4, 0);
        with_check_data(&c.0)
    };
    assert_eq!(put(nested(2), good.clone(), &named), Err(No::Folders));
    assert_eq!(put(good.clone(), nested(2), &named), Err(No::Folders));
    // Another game's is its own affair.
    put_back(&nested(3), &good, &["BASLUS-00001A"]).unwrap();
}

struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % below
    }
}

/// Many games back and forth between cards, one after the other on the same one: always proven, and the room
/// that is free only goes by what is on the card.
#[test]
fn many_games_in_any_order() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let ids: Vec<String> = (0..9).map(|i| format!("BASLUS-{i:05}")).collect();
    for round in 0..4 {
        let mut made = |raw: bool| {
            let mut of: Vec<(&str, Vec<File>)> = vec![];
            for id in &ids {
                if dice.next(4) > 0 {
                    let count = dice.next(6);
                    let sizes = [0, 1, 511, 1024, 1025, 40_000, 200_000];
                    let files = ["a", "b", "c", "d", "e", "f"][..count].iter();
                    of.push((id, files.map(|n| (*n, sizes[dice.next(7)], dice.next(28) as u8)).collect()));
                }
            }
            let of: Vec<(&str, &[File])> = of.iter().map(|(n, f)| (*n, f.as_slice())).collect();
            card(8, raw, &of)
        };
        let backups = [made(true), made(false), made(true)];
        let mut here = made(round % 2 == 0);
        for _ in 0..12 {
            let backup = &backups[dice.next(3)];
            let all = names(backup);
            let mut some: Vec<&str> = all.iter().filter(|_| dice.next(3) == 0).map(String::as_str).collect();
            if some.is_empty() {
                some.push(&all[0]);
            }
            here = put_back(&here, backup, &some).unwrap();
        }
        // Nothing got lost on the way: as much is in use as on a card made with these files at once.
        let c = Image::open(here.clone()).unwrap();
        let sizes = saves(&here).into_iter().map(|s| {
            let files = s.files.iter().map(|(_, size, _)| (*size as usize).div_ceil(CLUSTER)).sum::<usize>();
            files + (s.files.len() + 2).div_ceil(2)
        });
        let root = c.root().unwrap().0.len();
        assert_eq!(TAKEN - c.free().len(), sizes.sum::<usize>() + root);
    }
}

/// Damaged at random, plain or with check data: an answer, never a panic, and what is made is proven or refused.
#[test]
fn damaged_cards_never_panic() {
    let mut dice = Dice(0xdead_beef_1234_5678);
    let f: &[File] = &[("a", 5000, 1), ("b", 3000, 1)];
    let saves: Folders = &[("BASLUS-00001A", f), ("BASLUS-00002B", f), SYSTEM];
    let named = ["BASLUS-00001A".to_string()];
    let good = card(8, false, saves);
    let mut went = 0;
    for _ in 0..150 {
        let mut c = good.clone();
        for _ in 0..1 + dice.next(3) {
            let at = [dice.next(340), 8 * CLUSTER + dice.next(128), 9 * CLUSTER + dice.next(120)];
            let list = DATA * CLUSTER + dice.next(20 * CLUSTER);
            c[[at[0], at[1], at[2], list][dice.next(4)]] = dice.next(256) as u8;
        }
        for (here, backup) in [(&c, &good), (&good, &c)] {
            if let Ok(new) = put(here.clone(), backup.clone(), &named) {
                went += usize::from(proof::check(here, backup, &new, &named).is_ok());
            }
        }
    }
    assert!(went > 20, "{went}");
}
