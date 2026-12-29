//! One game put back on a made-up card of DuckStation's and of Dolphin's, by whole jobs in a made-up home. No emulator
//! is started.

use super::tests::{Setup, at_looks, setup_of};
use super::*;
use crate::saves::emu::{gccard, ps1card};
use std::fs;

/// Quest and Racer on a card, each with something else in it by the day. Not in the same blocks each time.
type CardOf = fn(u8, u8) -> Vec<u8>;

fn playstation(quest: u8, racer: u8) -> Vec<u8> {
    let (q, r): (&[usize], &[usize]) = if quest == 1 { (&[1, 2, 3], &[4]) } else { (&[5], &[2, 9]) };
    ps1card::put::tests::made(&[("BASLUS-12345QUEST", q, quest), ("BESLES-54321RACER", r, racer)])
}

fn gamecube(quest: u8, racer: u8) -> Vec<u8> {
    let (q, r): (&[usize], &[usize]) = if quest == 1 { (&[5, 6, 7], &[8]) } else { (&[9], &[6, 20]) };
    gccard::put::tests::made(&[("GTSE01", "quest", q, quest), ("GOTE52", "racer", r, racer)])
}

/// Each emulator with one of its cards, how such a card is made, and what Quest's and Racer's saves are called on it.
fn both() -> [(&'static Maker, &'static str, CardOf, [&'static str; 2]); 2] {
    let ps1 = (".local/share/duckstation/memcards/shared_card_1.mcd", ["BASLUS-12345QUEST", "BESLES-54321RACER"]);
    let gc = (".local/share/dolphin-emu/GC/MemoryCardA.USA.raw", ["GTSE01 quest", "GOTE52 racer"]);
    [
        (card::maker("duckstation").unwrap(), ps1.0, playstation, ps1.1),
        (card::maker("dolphin").unwrap(), gc.0, gamecube, gc.1),
    ]
}

/// The card backed up on the first day, and as `now` since.
fn setup(m: &'static Maker, at: &str, of: CardOf, now: &[u8]) -> Setup {
    let s = setup_of(m, at, |file| drop(crate::saves::emu::tests::write(file, &of(1, 1))));
    fs::write(&s.file, now).unwrap();
    s
}

fn asked(s: &Setup, save: &str) -> Ask {
    Ask { folders: vec![save.to_string()], ..s.ask() }
}

#[test]
fn one_game_goes_back_and_the_others_stay() {
    for (m, at, of, [quest, racer]) in both() {
        let now = of(5, 9);
        let s = setup(m, at, of, &now);
        let beside = crate::saves::emu::tests::write(&s.file.with_file_name("other.bin"), b"mine");
        let r = s.restore(asked(&s, quest)).unwrap();
        assert!(!r.same && r.moved.is_empty() && r.left.is_empty() && r.left_alone == 0, "{m:?}: {r:?}");
        let after = fs::read(&s.file).unwrap();
        let same = |a: &[u8], b: &[u8], save: &str| {
            (m.one_game.as_ref().unwrap().is_there)(a, b, &[save.to_string()]).unwrap()
        };
        assert!(same(&after, &of(1, 1), quest) && !same(&after, &now, quest), "{m:?}");
        assert!(same(&after, &now, racer) && !same(&after, &of(1, 1), racer), "{m:?}");
        // Read as the pages do: both games are on it.
        let ps2card = (m.format.read)(&after).unwrap();
        let crate::saves::emu::ps2card::Card::Saves(Some(v)) = ps2card else { panic!("{m:?}") };
        let mut names = vec![quest, racer];
        names.sort();
        assert_eq!(v.iter().map(|s| s.folder.as_str()).collect::<Vec<_>>(), names);
        assert!(fs::read(beside).unwrap() == b"mine" && s.left() == 0);
        // Once more: nothing to do.
        assert!(s.restore(asked(&s, quest)).unwrap().same);
        // The card as it was can be had back, to the byte.
        let undo = r.undo.unwrap();
        s.job(Job::Restore { game: s.card.clone(), backup: undo, agreed: vec![] }, &[]);
        assert!(fs::read(&s.file).unwrap() == now, "{m:?}");
    }
}

#[test]
fn a_card_written_to_meanwhile_is_left_alone() {
    for (m, at, of, [quest, _]) in both() {
        for look in [1, 3] {
            let s = setup(m, at, of, &of(5, 9));
            let (file, then) = (s.file.clone(), of(6, 9));
            at_looks(move |n| {
                if n == look {
                    fs::write(&file, &then).unwrap();
                }
            });
            let why = s.restore(asked(&s, quest)).unwrap_err();
            assert!(why.contains(&format!("Close {} and try again", m.name)), "{look}: {why}");
            assert!(fs::read(&s.file).unwrap() == of(6, 9) && s.left() == 0, "{m:?} {look}");
        }
    }
}

#[test]
fn refused_with_the_reason() {
    for (m, at, of, [quest, _]) in both() {
        let s = setup(m, at, of, &of(5, 9));
        let refused = |now: Option<&[u8]>, save: &str, says: &str| {
            match now {
                Some(b) => fs::write(&s.file, b).unwrap(),
                None => fs::remove_file(&s.file).unwrap(),
            }
            let why = s.restore(asked(&s, save)).unwrap_err();
            assert!(why.contains(says) && !why.contains("PCSX2"), "{m:?}: {why}");
            assert!(fs::read(&s.file).ok().as_deref() == now && s.backups().len() == 1 && s.left() == 0);
        };
        let good = of(5, 9);
        refused(Some(&good), "BASLUS-00000NONE", "Nothing was changed");
        let mut hurt = good.clone();
        hurt[3] ^= 1;
        refused(Some(&hurt), quest, "The card here is damaged");
        refused(Some(&vec![0xff; good.len()]), quest, "The card here is damaged");
        refused(Some(b"notes"), quest, "isn't a memory card");
        // Almost full.
        let full = match m.saver.id {
            "dolphin" => {
                let all: Vec<usize> = (6..64).collect();
                gccard::put::tests::made(&[("GOTE52", "racer", &all, 9)])
            }
            _ => ps1card::put::tests::made(&[("BESLES-54321RACER", &(2..16).collect::<Vec<_>>(), 9)]),
        };
        refused(Some(&full), quest, &format!("first, in {} (Tools, ", m.name));
        refused(None, quest, "isn't on this computer now");
    }
}

/// While a game runs, or the emulator has the card open.
#[test]
fn not_while_a_game_runs() {
    for (m, at, of, [quest, _]) in both() {
        let s = setup(m, at, of, &of(5, 9));
        let got = s.job(Job::OneGame(Box::new(asked(&s, quest))), &[7]);
        let why = got.into_iter().find_map(|d| if let Done::Restored { result, .. } = d { result.err() } else { None });
        assert!(why.unwrap().contains("Close the game"));
        assert!(fs::read(&s.file).unwrap() == of(5, 9) && s.backups().len() == 1, "{m:?}");
    }
}
