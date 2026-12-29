use super::*;
use crate::saves::emu::ps1card::put::put;
use crate::saves::emu::ps1card::put::tests::{QUEST, RACER, made};

struct Three {
    before: Vec<u8>,
    backup: Vec<u8>,
    after: Vec<u8>,
}

fn quest() -> Vec<String> {
    vec![QUEST.to_string()]
}

/// The game takes three of its four blocks again, and one more goes free.
fn three() -> Three {
    let before = made(&[(QUEST, &[1, 4, 7, 8], 5), (RACER, &[3, 2, 6], 9)]);
    let backup = made(&[(RACER, &[1], 2), (QUEST, &[7, 2, 9], 1)]);
    let after = put(before.clone(), backup.clone(), &quest()).unwrap();
    Three { before, backup, after }
}

impl Three {
    fn check(&self, after: &[u8]) -> Result<(), Wrong> {
        check(&self.before, &self.backup, after, &quest())
    }
}

fn finish(card: &mut [u8], i: usize) {
    let l = &mut card[i * LINE..(i + 1) * LINE];
    l[127] = l[..127].iter().fold(0, |a, b| a ^ b);
}

/// Any byte of the card, whosever it is, and the check byte put right too.
#[test]
fn any_other_byte_is_a_no() {
    let t = three();
    assert_eq!(t.check(&t.after), Ok(()));
    let mut c = t.after.clone();
    for at in (0..EACH).chain((EACH..WHOLE).step_by(509)) {
        for bit in [1, 0x80] {
            c[at] ^= bit;
            assert!(t.check(&c).is_err(), "{at}");
            if at < 16 * LINE {
                let (n, was) = (at / LINE, c[at / LINE * LINE + 127]);
                finish(&mut c, n);
                // (The check byte itself is put right by that.)
                assert!(at % LINE == 127 || t.check(&c).is_err(), "{at}, put right");
                c[n * LINE + 127] = was;
            }
            c[at] = t.after[at];
        }
    }
    assert!(c == t.after);
}

#[test]
fn other_cards_than_the_right_one_are_a_no() {
    let t = three();
    let no = |c: &[u8], why: &str| assert!(t.check(c).is_err(), "{why}");
    no(&t.before, "nothing was done");
    no(&t.backup, "the whole card went back");
    no(&t.after[..WHOLE - 1], "cut short");
    no(&[], "nothing");
    // Another game's save moved to other blocks, whole and well linked.
    let moved = made(&[(QUEST, &[1, 4, 5], 1), (RACER, &[3, 2, 9], 9)]);
    no(&moved, "another save lies elsewhere");
    // The game went back, and another save is gone, or new.
    no(&put(made(&[(QUEST, &[1, 4, 7, 8], 5)]), t.backup.clone(), &quest()).unwrap(), "one is gone");
    let more = made(&[(QUEST, &[1, 4, 7, 8], 5), (RACER, &[3, 2, 6], 9), ("BASLUS-77777NEW", &[12], 1)]);
    no(&put(more, t.backup.clone(), &quest()).unwrap(), "one is new");
    // Its blocks in another order.
    let mut c = t.after.clone();
    let (a, b) = (contents(&t.after, 1).to_vec(), contents(&t.after, 4).to_vec());
    c[EACH..2 * EACH].copy_from_slice(&b);
    c[4 * EACH..5 * EACH].copy_from_slice(&a);
    no(&c, "another order");
}

#[test]
fn it_goes_by_the_names_that_were_chosen() {
    let t = three();
    let of = |n: &[&str]| {
        check(&t.before, &t.backup, &t.after, &n.iter().map(|n| n.to_string()).collect::<Vec<_>>()).is_ok()
    };
    assert!(of(&[QUEST]) && !of(&[RACER]) && !of(&[QUEST, RACER]) && !of(&[]) && !of(&["BASLUS-00000NONE"]));
    let there = |a: &[u8], b: &[u8]| is_there(a, b, &quest());
    assert_eq!((there(&t.after, &t.backup), there(&t.before, &t.backup)), (Ok(true), Ok(false)));
    // The game isn't on one of them.
    let without = made(&[(RACER, &[1], 2)]);
    assert_eq!((there(&without, &t.backup), there(&t.backup, &without)), (Ok(false), Ok(false)));
    // One byte of its contents, or of what is said of it.
    for at in [7 * EACH + 100, 7 * LINE + 100] {
        let mut c = t.backup.clone();
        c[at] ^= 1;
        finish(&mut c, 7);
        assert_eq!(there(&t.after, &c), Ok(false), "{at}");
    }
}
