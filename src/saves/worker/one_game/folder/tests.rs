//! One game put back on a made-up card that is a folder.

use super::super::tests::{Setup, at_looks, setup_with};
use super::*;
use crate::saves::emu::foldercard::tests::{QUEST, RACER, card as folder_card, save, superblock};
use crate::saves::emu::ps2card::tests::card as file_card;
use crate::saves::emu::tests::write;
use std::fs;

/// Quest and Racer backed up, and both played since. Quest has a file more, Racer's save is a new one.
fn setup() -> Setup {
    let s = setup_with(|dir| folder_card(dir, "q1", "r1"));
    since(&s.file);
    s
}

fn since(dir: &Path) {
    save(dir, QUEST, &[("icon.sys", "icon"), ("save", "q2"), ("more/deep", "x")]);
    fs::create_dir_all(dir.join(QUEST).join("_pcsx2_meta")).unwrap();
    save(dir, RACER, &[("save", "r2")]);
    save(dir, "BASLUS-77777NEW", &[("save", "n")]);
    save(dir, "_pcsx2_deleted_BASLUS-1OLD", &[("save", "old")]);
}

fn all(s: &Setup) -> Sums {
    sums(&s.file).unwrap()
}

fn of(all: &Sums, folder: &str) -> Sums {
    all.iter().filter(|(rel, _)| rel.starts_with(folder)).map(own).collect()
}

fn others(all: &Sums, folder: &str) -> Sums {
    all.iter().filter(|(rel, _)| !rel.starts_with(folder)).map(own).collect()
}

#[test]
fn one_game_goes_back_and_the_others_stay() {
    let s = setup();
    let then = in_backup(&s.file, &archive::read_index(&s.backup).unwrap()).unwrap();
    let was = all(&s);
    let racer = s.file.join(RACER).join("save");
    let untouched = fs::metadata(&racer).unwrap();
    let r = s.restore(s.ask()).unwrap();
    let now = all(&s);
    assert_eq!((of(&now, QUEST), others(&now, QUEST)), (of(&then, QUEST), others(&was, QUEST)));
    let folders = list(&s.file).unwrap().folders;
    assert!(!folders.iter().any(|f| f.starts_with(Path::new(QUEST).join("more")) || f.ends_with("_pcsx2_meta")));
    let m = fs::metadata(&racer).unwrap();
    assert_eq!((m.ino(), m.mtime_nsec()), (untouched.ino(), untouched.mtime_nsec()), "not even written again");
    assert!(s.file.join("_pcsx2_deleted_BASLUS-1OLD/save").exists() && s.left() == 0);
    // (The save and PCSX2's note.)
    assert_eq!((r.written, r.put_away, r.same), (2, 1, false));
    // The copy made first is of the whole card, so it is no trap when it goes back whole.
    let undo = in_backup(&s.file, &archive::verify(&r.undo.clone().unwrap()).unwrap()).unwrap();
    assert_eq!(undo, was);
    // And again: nothing to do.
    assert!(s.restore(s.ask()).unwrap().same);
    // Back to before, by that copy.
    s.restore(Ask { backup: r.undo.unwrap(), ..s.ask() }).unwrap();
    assert_eq!(all(&s), was);
}

/// Who may read a file is kept, for those that go back too.
#[test]
fn files_keep_their_modes() {
    let mode = |p: &Path| fs::metadata(p).unwrap().mode() & 0o777;
    let set = |p: &Path, m: u32| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    let s = setup_with(|dir| {
        folder_card(dir, "q1", "r1");
        set(&dir.join(QUEST).join("save"), 0o640);
    });
    since(&s.file);
    let (quest, racer) = (s.file.join(QUEST).join("save"), s.file.join(RACER).join("save"));
    set(&quest, 0o600);
    set(&racer, 0o604);
    s.restore(s.ask()).unwrap();
    assert_eq!((fs::read(&quest).unwrap(), mode(&quest), mode(&racer)), (b"q1".to_vec(), 0o640, 0o604));
}

/// Once the new card is in place, something writes the old one back: it isn't said to be restored.
#[test]
fn the_old_card_back_in_place_is_no_restore() {
    let s = setup();
    let then = in_backup(&s.file, &archive::read_index(&s.backup).unwrap()).unwrap();
    let was = all(&s);
    let new: Sums = of(&then, QUEST).into_iter().chain(others(&was, QUEST)).collect();
    let old: Vec<(PathBuf, Vec<u8>)> =
        was.keys().map(|rel| s.file.join(rel)).map(|p| (p.clone(), fs::read(p).unwrap())).collect();
    let (dir, wrote) = (s.file.clone(), std::rc::Rc::new(std::cell::Cell::new(false)));
    let did = wrote.clone();
    at_looks(move |_| {
        if !did.get() && sums(&dir).unwrap() == new {
            old.iter().for_each(|(p, b)| drop(write(p, b)));
            did.set(true);
        }
    });
    let why = s.restore(s.ask()).unwrap_err();
    AT_LOOKS.set(None);
    assert!(wrote.get(), "the new one was there");
    assert!(why.contains("written to just now"), "{why}");
    assert!(all(&s) == was && s.left() == 0);
}

#[test]
fn a_game_that_isnt_on_the_card_now_comes_back() {
    let s = setup();
    fs::remove_dir_all(s.file.join(QUEST)).unwrap();
    let was = all(&s);
    s.restore(s.ask()).unwrap();
    let now = all(&s);
    assert_eq!(others(&now, QUEST), was);
    assert_eq!(fs::read(s.file.join(QUEST).join("save")).unwrap(), b"q1");
}

/// Whoever writes to the card at any moment, wherever on it: what is there is theirs, and nothing is mixed.
#[test]
fn a_card_written_to_meanwhile_is_left_alone() {
    let mut stopped = 0;
    for rel in [format!("{RACER}/save"), format!("{QUEST}/other"), "BASLUS-99999LATE/save".to_string()] {
        for nth in 1.. {
            let s = setup();
            let was = all(&s);
            let at = s.file.join(&rel);
            at_looks(move |n| {
                if n == nth {
                    write(&at, b"late");
                }
            });
            let got = s.restore(s.ask());
            AT_LOOKS.set(None);
            let mut late = all(&s);
            if late.get(Path::new(&rel)) == was.get(Path::new(&rel)) {
                got.unwrap();
                break;
            }
            if got.is_ok() {
                // (Once it was done.)
                assert_eq!(fs::read(s.file.join(QUEST).join("save")).unwrap(), b"q1");
                continue;
            }
            late.remove(Path::new(&rel));
            let mut was = was;
            was.remove(Path::new(&rel));
            assert_eq!(late, was, "{rel} at {nth}");
            assert_eq!(s.left(), 0);
            stopped += 1;
        }
    }
    assert!(stopped >= 12, "{stopped}");
}

#[test]
fn a_new_card_that_came_out_wrong_is_never_used() {
    let s = setup();
    let was = all(&s);
    SPOILT.set(true);
    let got = s.restore(s.ask());
    SPOILT.set(false);
    assert!(got.unwrap_err().contains("didn't pass its check"));
    assert_eq!((all(&s), s.left(), s.backups().len()), (was, 0, 1));
}

#[test]
fn the_check_finds_any_difference() {
    let of = |v: &[(&str, &str)]| -> Sums { v.iter().map(|(a, b)| (a.into(), b.to_string())).collect() };
    let before = of(&[("_pcsx2_superblock", "s"), ("Q/save", "2"), ("Q/more", "m"), ("QUEST/save", "o")]);
    let saved = of(&[("_pcsx2_superblock", "t"), ("Q/save", "1"), ("QUEST/save", "p")]);
    let right = [("_pcsx2_superblock", "s"), ("Q/save", "1"), ("QUEST/save", "o")];
    let q = ["Q".to_string()];
    assert_eq!(check(&before, &saved, &of(&right), &q), Ok(()));
    let but = |i: usize, sum: &'static str| {
        let mut v = right;
        v[i].1 = sum;
        of(&v)
    };
    for bad in [but(0, "t"), but(1, "2"), but(2, "p"), of(&right[..2]), of(&right[1..]), of(&[right[0], right[2]])] {
        assert!(check(&before, &saved, &bad, &q).is_err(), "{bad:?}");
    }
    let more = |rel: &'static str| of(&[&right[..], &[(rel, "m")]].concat());
    assert!(check(&before, &saved, &more("Q/more"), &q).is_err() && check(&before, &saved, &more("N/x"), &q).is_err());
    assert!(check(&before, &before, &before, &["N".to_string()]).is_err(), "it isn't there");
}

#[test]
fn refused_with_the_reason() {
    let s = setup();
    let was = all(&s);
    let why = |ask: Ask| s.restore(ask).unwrap_err();
    let none = why(Ask { folders: vec!["BASLUS-00000NONE".into()], ..s.ask() });
    assert!(none.ends_with("Nothing was changed."), "{none}");
    // What is on it can't be read.
    std::os::unix::fs::symlink("/dev/null", s.file.join(RACER).join("link")).unwrap();
    assert!(why(s.ask()).contains("can't be read"));
    fs::remove_file(s.file.join(RACER).join("link")).unwrap();
    // Games see no saves on it, so one more would be of no use.
    write(&s.file.join("_pcsx2_superblock"), b"");
    assert!(why(s.ask()).contains("The whole card can still be restored."));
    write(&s.file.join("_pcsx2_superblock"), &superblock());
    assert_eq!(all(&s), was);
    // The card is a file now, and the other way round.
    fs::remove_dir_all(&s.file).unwrap();
    let file = file_card(8, true, &[(QUEST, &[("save", 10, 1)])]);
    write(&s.file, &file);
    assert!(why(s.ask()).ends_with("Nothing was changed."));
    assert!(fs::read(&s.file).unwrap() == file);
    let s = setup_with(|at| drop(write(at, &file)));
    fs::remove_file(&s.file).unwrap();
    folder_card(&s.file, "q1", "r1");
    assert!(s.restore(s.ask()).unwrap_err().contains("kept as a file, and the card here is a folder"));
}
