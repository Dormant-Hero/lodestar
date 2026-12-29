use super::*;
use crate::saves::emu::gccard::put::put;
use crate::saves::emu::gccard::put::tests::{Made, finish, made, made_of};

const NAMED: &str = "GTSE01 quest";

fn quest(blocks: &[usize], of: u8) -> Made<'_> {
    ("GTSE01", "quest", blocks, of)
}

fn racer(blocks: &[usize], of: u8) -> Made<'_> {
    ("GOTE52", "racer", blocks, of)
}

fn chosen() -> Vec<String> {
    vec![NAMED.to_string()]
}

struct Three {
    before: Vec<u8>,
    backup: Vec<u8>,
    after: Vec<u8>,
}

/// The game takes three of its four blocks again, and one goes free.
fn three() -> Three {
    let before = made(&[quest(&[5, 9, 12, 13], 5), racer(&[8, 7, 11], 9)]);
    let backup = made(&[racer(&[5], 2), quest(&[60, 6, 30], 1)]);
    let after = put(before.clone(), backup.clone(), &chosen()).unwrap();
    Three { before, backup, after }
}

impl Three {
    fn check(&self, after: &[u8]) -> Result<(), Wrong> {
        check(&self.before, &self.backup, after, &chosen())
    }
}

/// The check numbers of the block `n` put right, when it has some.
fn right(card: &mut [u8], n: usize) {
    let b = &mut card[n * KB8..(n + 1) * KB8];
    match n {
        0 => finish(b, 0..0x1fc, 0x1fc),
        1 | 2 => finish(b, 0..0x1ffc, 0x1ffc),
        3 | 4 => finish(b, 4..KB8, 0),
        _ => {}
    }
}

/// Any byte of the card, whosever it is; and the check numbers put right too.
#[test]
fn any_other_byte_is_a_no() {
    let t = three();
    assert_eq!(t.check(&t.after), Ok(()));
    let mut c = t.after.clone();
    let all = (0..FRONT * KB8).step_by(37).chain(3 * KB8..3 * KB8 + 160).chain(KB8..KB8 + 256);
    for at in all.chain((FRONT * KB8..c.len()).step_by(1021)) {
        c[at] ^= 1;
        assert!(t.check(&c).is_err(), "{at}");
        let (n, was) = (at / KB8, c[at / KB8 * KB8..(at / KB8 + 1) * KB8].to_vec());
        if n < FRONT {
            right(&mut c, n);
            // (The check numbers themselves are put right by that; a count that is one more says as much.)
            let its = match n {
                0 => (0x1fc..0x200).contains(&(at % KB8)),
                1 | 2 => at % KB8 >= 0x1ffa,
                _ => at % KB8 < 6,
            };
            assert!(its || t.check(&c).is_err(), "{at}, put right");
            c[n * KB8..(n + 1) * KB8].copy_from_slice(&was);
        }
        c[at] ^= 1;
    }
    assert!(c == t.after);
}

/// The same made in both lists, or both maps, and well added up.
#[test]
fn a_change_in_both_lists_is_a_no() {
    let t = three();
    for (first, at) in (0..0x1ffa)
        .step_by(64)
        .flat_map(|p| [p, p + 0x28, p + 0x36, p + 0x39])
        .map(|a| (1, a))
        .chain((6..260).chain((260..KB8).step_by(31)).map(|a| (3, a)))
    {
        if first == 1 && at >= 0x1ffa || first == 3 && (8..10).contains(&at) {
            continue;
        }
        let mut c = t.after.clone();
        for n in [first, first + 1] {
            c[n * KB8 + at] ^= 1;
            right(&mut c, n);
        }
        assert!(t.check(&c).is_err(), "{first} {at}");
    }
}

#[test]
fn other_cards_than_the_right_one_are_a_no() {
    let t = three();
    let no = |c: &[u8], why: &str| assert!(t.check(c).is_err(), "{why}");
    no(&t.before, "nothing was done");
    no(&t.backup, "the whole card went back");
    no(&t.after[..t.after.len() - 1], "cut short");
    no(&[], "nothing");
    let same = |v: &[Made]| made_of(4, v, v, [8, 9]);
    // (That way to make one is right when the saves are.)
    assert_eq!(
        t.check(&{
            let mut c = same(&[quest(&[5, 6, 9], 1), racer(&[8, 7, 11], 9)]);
            // (What is in the blocks that went free stays.)
            for n in [12, 13] {
                c[n * KB8..(n + 1) * KB8].copy_from_slice(part(&t.before, n));
            }
            c
        }),
        Ok(())
    );
    no(&same(&[quest(&[5, 6, 9], 1), racer(&[8, 7, 14], 9)]), "another save lies elsewhere");
    no(&same(&[quest(&[5, 6, 9], 1)]), "one is gone");
    no(&same(&[quest(&[5, 6, 9], 1), racer(&[8, 7, 11], 9), ("GNNE01", "new", &[20], 3)]), "one is new");
    no(&same(&[quest(&[5, 6, 9], 1), racer(&[8, 7, 11], 9)]), "freed ones differ");
    no(&same(&[racer(&[8, 7, 11], 9), quest(&[5, 6, 9], 1)]), "places in the list are others");
}

#[test]
fn it_goes_by_the_names_that_were_chosen() {
    let t = three();
    let of = |n: &[&str]| {
        check(&t.before, &t.backup, &t.after, &n.iter().map(|n| n.to_string()).collect::<Vec<_>>()).is_ok()
    };
    assert!(of(&[NAMED]) && !of(&["GOTE52 racer"]) && !of(&[NAMED, "GOTE52 racer"]) && !of(&[]) && !of(&["GTSE01 x"]));
    let there = |a: &[u8], b: &[u8]| is_there(a, b, &chosen());
    assert_eq!((there(&t.after, &t.backup), there(&t.before, &t.backup)), (Ok(true), Ok(false)));
    let without = made(&[racer(&[5], 2)]);
    assert_eq!((there(&without, &t.backup), there(&t.backup, &without)), (Ok(false), Ok(false)));
    // One byte of its contents, or of what is said of it.
    let mut c = t.backup.clone();
    c[30 * KB8 + 9] ^= 1;
    assert_eq!(there(&t.after, &c), Ok(false));
    let mut c = t.backup.clone();
    c[KB8 + 128 + 0x30] ^= 1;
    right(&mut c, 1);
    assert_eq!(there(&t.after, &c), Ok(false));
}
