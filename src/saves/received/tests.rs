use super::note::{Doubt, Here, Mine, Note, Stand, State, Theirs, put_away, stand};
use super::*;
use crate::saves::archive::{FileRec, RootRec};

fn here(files: &[(&str, &str)]) -> Vec<Here> {
    let one = |(n, sha): &(&str, &str)| Here {
        path: Path::new("/s").join(n),
        name: format!("<home>/s/{n}"),
        sha: sha.to_string(),
        size: 10,
    };
    files.iter().map(one).collect()
}

fn theirs(files: &[(&str, &str)]) -> Vec<Theirs> {
    files.iter().map(|(n, sha)| Theirs { path: Path::new("/s").join(n), sha: sha.to_string(), over: false }).collect()
}

fn state(files: &[(&str, &str)]) -> State {
    State::of(files.iter().map(|(n, sha)| (*n, *sha, 10)))
}

/// Both had `files` when last in step.
fn note(files: &[(&str, &str)]) -> Note {
    let mine = |(n, sha): &(&str, &str)| (format!("<home>/s/{n}"), Mine { sha: sha.to_string(), both: true });
    Note::next(None, files.iter().map(mine).collect(), state(files), 3, 1)
}

fn stands(n: Option<&Note>, h: &[(&str, &str)], t: &[(&str, &str)]) -> Stand {
    let (h, theirs) = (here(h), theirs(t));
    let away = put_away(n, &h, &theirs, false, |_| true);
    stand(n, &h, &theirs, &state(t), &away, None)
}

#[test]
fn who_has_the_newer_saves() {
    let ask = |d: Doubt| Stand::Ask(vec![d]);
    let (old, new, other) = ([("a", "1"), ("b", "1")], [("a", "2"), ("b", "1")], [("a", "3"), ("b", "1")]);
    let n = note(&old);
    // Never in step.
    assert_eq!(stands(None, &old, &old), Stand::Equal);
    assert_eq!(stands(None, &[], &new), Stand::Newer);
    assert_eq!(stands(None, &old, &new), ask(Doubt::NeverInStep));
    // In step before.
    assert_eq!(stands(Some(&n), &old, &old), Stand::Equal);
    assert_eq!(stands(Some(&n), &old, &new), Stand::Newer);
    assert_eq!(stands(Some(&n), &new, &old), Stand::NothingNewer(true));
    assert_eq!(stands(Some(&n), &new, &other), ask(Doubt::BothChanged));
    assert_eq!(stands(Some(&n), &new, &new), Stand::Equal, "both changed to the same");
    // Gone here: whatever the other PC has.
    assert_eq!(stands(Some(&n), &[], &old), ask(Doubt::GoneHere));
    assert_eq!(stands(Some(&n), &[], &new), ask(Doubt::GoneHere));
    // A file more here, or one less, is a change.
    let more = [("a", "1"), ("b", "1"), ("c", "1")];
    assert_eq!(stands(Some(&n), &more, &new), ask(Doubt::BothChanged));
    assert_eq!(stands(Some(&n), &old[..1], &new), ask(Doubt::BothChanged));
}

#[test]
fn a_change_there_that_looks_odd_is_asked_about() {
    let (old, new) = ([("a", "1"), ("b", "1"), ("c", "1")], [("a", "2"), ("b", "1"), ("c", "1")]);
    let n = note(&old);
    let with = |n: &Note, t: &[(&str, &str)], change: &dyn Fn(&mut State)| {
        let (h, th) = (here(&old), theirs(t));
        let mut s = state(t);
        change(&mut s);
        stand(Some(n), &h, &th, &s, &put_away(Some(n), &h, &th, false, |_| true), None)
    };
    assert_eq!(with(&n, &new, &|_| {}), Stand::Newer);
    let ask = |d: &[Doubt]| Stand::Ask(d.to_vec());
    assert_eq!(with(&n, &new, &|s| s.by_hand = Some(5)), ask(&[Doubt::PutBack]));
    assert_eq!(with(&n, &new, &|s| s.place = Some("x".into())), ask(&[Doubt::NewPlace]));
    assert_eq!(with(&n, &new, &|s| s.bytes = 7), ask(&[Doubt::FarLess]));
    // Two of three files would go.
    assert_eq!(with(&n, &[("a", "2")], &|_| {}), ask(&[Doubt::MostGo]));
    // It went back to what it was before.
    let later = Note::next(Some(&note(&new)), n.mine.clone(), state(&old), 3, 2);
    assert_eq!(later.earlier, [state(&new).digest]);
    assert_eq!(with(&later, &new, &|_| {}), ask(&[Doubt::Older]));
    // A file that only this PC had would be replaced.
    let mut apart = n.clone();
    apart.mine.get_mut("<home>/s/a").unwrap().both = false;
    assert_eq!(with(&apart, &new, &|_| {}), ask(&[Doubt::OnlyHere]));
}

/// Put back by hand here since the note was made, these are what the player wants, though the note has them too.
#[test]
fn saves_put_back_here_since_are_asked_about() {
    let (old, new) = ([("a", "1")], [("a", "2")]);
    let with = |at: i64, by_hand| {
        let n = Note { at, ..note(&old) };
        stand(Some(&n), &here(&old), &theirs(&new), &state(&new), &[], by_hand)
    };
    assert_eq!(with(10, None), Stand::Newer);
    assert_eq!(with(10, Some(9)), Stand::Newer, "settled since");
    for t in [10, 11, -1] {
        assert_eq!(with(10, Some(t)), Stand::Ask(vec![Doubt::PutBackHere]), "{t}");
    }
}

#[test]
fn only_files_both_had_are_put_away_unasked() {
    let n = {
        let mut n = note(&[("a", "1"), ("b", "1"), ("mine", "1")]);
        n.mine.get_mut("<home>/s/mine").unwrap().both = false;
        n
    };
    let h = here(&[("a", "1"), ("b", "2"), ("mine", "1"), ("new", "1"), ("came", "1")]);
    let t = theirs(&[("came", "9")]);
    let names =
        |v: Vec<PathBuf>| v.iter().map(|p| p.file_name().unwrap().to_str().unwrap().into()).collect::<Vec<String>>();
    assert_eq!(names(put_away(Some(&n), &h, &t, false, |_| true)), ["a"]);
    assert_eq!(names(put_away(Some(&n), &h, &t, true, |_| true)), ["a", "b", "mine", "new"]);
    assert_eq!(names(put_away(Some(&n), &h, &t, true, |h| !h.name.ends_with("new"))), ["a", "b", "mine"]);
    assert!(put_away(None, &h, &t, false, |_| true).is_empty());
    // The same but for a file only this PC has, as noted: in step.
    let (h, t) = ([("a", "1"), ("b", "1"), ("mine", "1")], [("a", "1"), ("b", "1")]);
    assert_eq!(stands(Some(&n), &h, &t), Stand::Equal);
    assert_eq!(stands(None, &h, &t), Stand::Ask(vec![Doubt::NeverInStep]));
}

#[test]
fn a_state_is_of_names_and_contents() {
    let a = state(&[("a", "1"), ("b", "2")]);
    assert_eq!(a, state(&[("b", "2"), ("a", "1")]));
    assert_ne!(a.digest, state(&[("a", "2"), ("b", "1")]).digest);
    assert_ne!(state(&[("ab", "1")]).digest, state(&[("a", "b1")]).digest);
    assert_eq!((state(&[]).digest.as_str(), a.files, a.bytes), ("", 2, 20));
}

fn index(portable: &str, path: &str) -> Index {
    Index {
        roots: vec![RootRec { path: path.into(), portable: portable.into(), ..Default::default() }],
        files: vec![FileRec { rel: "a.sav".into(), ..Default::default() }],
        ..Default::default()
    }
}

#[test]
fn only_the_names_of_another_pcs_folders_count() {
    let home = Path::new("/home/me");
    let at = |portable: &str| neutral(&index(portable, "/etc/passwd"), home).map(|i| i.roots[0].path.clone());
    assert_eq!(at("<home>/.local/share/x").as_deref(), Some("/home/me/.local/share/x"));
    assert_eq!(at("<home>").as_deref(), Some("/home/me"));
    assert_eq!(at("<prefix>/drive_c/x").as_deref(), Some("/another-pc/prefix/drive_c/x"));
    assert_eq!(at("<base>").as_deref(), Some("/another-pc/base"));
    assert_eq!(at("/mnt/games/x").as_deref(), Some("/mnt/games/x"));
    for odd in ["", "saves", "<home>/../you", "<home>x", "<prefix>/a//b", "<../x>/y", "<home>/", "/mnt/../etc", "~/x"] {
        assert_eq!(at(odd), None, "{odd}");
    }
}

#[test]
fn programs_are_known_by_name_and_by_what_is_in_them() {
    for p in ["Game.EXE", "x.dll", "run.sh", "libfoo.so", "libfoo.so.1.2", "a.desktop", "mod.jar"] {
        assert!(is_program(p), "{p}");
    }
    for p in ["slot1.sav", "world.dat", "exe", "autosave", "save.json", "so"] {
        assert!(!is_program(p), "{p}");
    }
    let mut pe = vec![0u8; 0x90];
    pe[..2].copy_from_slice(b"MZ");
    pe[0x3c] = 0x80;
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    assert!(starts_as_program(&pe));
    assert!(starts_as_program(b"\x7fELF\x02\x01"));
    assert!(starts_as_program(b"#!/bin/sh\n"));
    // (A save may begin with any two letters.)
    for save in [&b"MZ, a hero's name"[..], b"#! a note", b"# made", b""] {
        assert_eq!(starts_as_program(save), save == b"#! a note", "{save:?}");
    }
}

#[test]
fn names_that_lodestar_puts_there_itself_never_come() {
    assert!(plain_name("a/b.sav"));
    for odd in ["", "/a", "../a", "a/../b", "a//b", ".lodestar-restore-1/x", "a/.lodestar-restore-2"] {
        assert!(!plain_name(odd), "{odd}");
    }
}

/// The player kept both PCs' saves as they are: what changes there didn't go on from these, whatever the files' names.
#[test]
fn what_was_kept_apart_is_never_taken_unasked() {
    let n = Note { apart: true, theirs: state(&[("b1", "2")]), ..note(&[("a1", "1")]) };
    let here = &[("a1", "1")];
    assert_eq!(stands(Some(&n), here, &[("b1", "2")]), Stand::NothingNewer(true));
    assert_eq!(stands(Some(&n), here, &[("b1", "2"), ("b2", "3")]), Stand::Ask(vec![Doubt::BothChanged]));
    assert_eq!(stands(Some(&n), here, here), Stand::Equal);
    // One is the same on both, one only here: still apart, so a later change of the first is asked about.
    let mine = |n: &str| (format!("<home>/s/{n}"), Mine { sha: "1".into(), both: false });
    let n = Note { mine: [mine("a1"), mine("b1")].into(), theirs: state(&[("a1", "1")]), ..n };
    let here = &[("a1", "1"), ("b1", "1")];
    assert_eq!(stands(Some(&n), here, &[("a1", "1")]), Stand::NothingNewer(true));
    assert_eq!(stands(Some(&n), here, &[("a1", "2")]), Stand::Ask(vec![Doubt::BothChanged]));
}
