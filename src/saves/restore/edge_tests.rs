//! Restores cut off in odd places: other programs writing the save folders, folders turned into
//! links or removed, very long names, save folders inside each other.

use super::*;
use crate::saves::archive::{GameRef, Plan, RootIn};
use std::collections::BTreeMap;
use std::fs;

fn game() -> GameRef {
    GameRef { source: "manual".into(), source_id: "7".into(), name: "Made-up Quest".into() }
}

fn put(p: &Path, b: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

type Files<'a> = &'a [(&'a str, &'a [u8])];

struct F {
    _t: tempfile::TempDir,
    home: PathBuf,
    roots: Vec<PathBuf>,
    folder: PathBuf,
    journal: PathBuf,
    backup: PathBuf,
    new: Vec<BTreeMap<String, Vec<u8>>>,
    old: Vec<BTreeMap<String, Vec<u8>>>,
}

/// A backup of `new` (one list per root `<home>/<rel>`), then the folders set to `old`.
fn fx_at(root_rels: &[&str], new: &[Files], old: &[Files]) -> F {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let folder = home.join("backups");
    let journal = home.join("data");
    fs::create_dir_all(&journal).unwrap();
    let roots: Vec<PathBuf> = root_rels.iter().map(|r| home.join(r)).collect();
    for (r, files) in roots.iter().zip(new) {
        for (rel, b) in *files {
            put(&r.join(rel), b);
        }
    }
    let plan = Plan {
        game: game(),
        kind: archive::Kind::Manual,
        created: 1_000,
        roots: roots
            .iter()
            .zip(new)
            .map(|(r, files)| RootIn {
                path: r.clone(),
                portable: String::new(),
                files: files.iter().map(|(rel, _)| PathBuf::from(rel)).collect(),
            })
            .collect(),
        skipped: vec![],
    };
    let dir = super::super::store::game_dir(&folder, &game());
    let backup = super::super::store::new_path(&dir, 1_000);
    archive::write(&backup, &plan).unwrap();
    for (r, files) in roots.iter().zip(new) {
        for (rel, _) in *files {
            let _ = fs::remove_file(r.join(rel));
        }
    }
    for (r, files) in roots.iter().zip(old) {
        for (rel, b) in *files {
            put(&r.join(rel), b);
        }
    }
    let map = |v: &[Files]| -> Vec<BTreeMap<String, Vec<u8>>> {
        v.iter().map(|fs| fs.iter().map(|(r, b)| (r.to_string(), b.to_vec())).collect()).collect()
    };
    F { _t: t, home, roots, folder, journal, backup, new: map(new), old: map(old) }
}

fn ok() -> Result<(), String> {
    Ok(())
}
fn ok_w(_: &Watched) -> Result<(), String> {
    Ok(())
}

fn req<'a>(f: &'a F, idle: &'a dyn Fn() -> Result<(), String>) -> Request<'a> {
    Request {
        backup: &f.backup,
        game: game(),
        split: Default::default(),
        store_name: String::new(),
        also: vec![],
        place: &|i| Ok(Placed { roots: i.roots.clone(), left: vec![] }),
        fits: &|_| true,
        shared: &|_| false,
        fits_file: &|_| false,
        watch_dirs: vec![],
        watch_names: vec![],
        steam_appid: None,
        windows: false,
        folder: &f.folder,
        there: false,
        journal_dir: &f.journal,
        allowed: vec![f.home.clone()],
        exact: vec![],
        never: vec![f.folder.clone(), f.journal.clone()],
        idle,
        turn: None,
        now: 2_000,
        out: &[],
        rest: None,
        other_pc: None,
    }
}

/// The backup's files are either all the restored ones or all as they were before.
fn one_set(f: &F) {
    let mut all_new = true;
    let mut all_old = true;
    for (i, r) in f.roots.iter().enumerate() {
        let names: std::collections::BTreeSet<&String> = f.new[i].keys().chain(f.old[i].keys()).collect();
        for n in names {
            let now = fs::read(r.join(n)).ok();
            if now.as_ref() != f.new[i].get(n) {
                all_new = false;
            }
            if now.as_ref() != f.old[i].get(n) {
                all_old = false;
            }
        }
    }
    let state: Vec<_> =
        f.roots
            .iter()
            .enumerate()
            .flat_map(|(i, r)| {
                f.new[i].keys().chain(f.old[i].keys()).map(move |n| {
                    (n.clone(), fs::read(r.join(n)).ok().map(|b| String::from_utf8_lossy(&b).into_owned()))
                })
            })
            .collect();
    assert!(all_new || all_old, "half-restored set: {state:?}");
}

fn files_under(d: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    fn go(d: &Path, v: &mut Vec<PathBuf>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                go(&p, v);
            } else {
                v.push(p);
            }
        }
    }
    go(d, &mut v);
    v.sort();
    v
}

fn journal_of(f: &F) -> Journal {
    serde_json::from_slice(&fs::read(journal_path(&f.journal)).unwrap()).unwrap()
}

const TWO: Files = &[("a.sav", b"NEW a"), ("sub/x/b.sav", b"NEW b")];
const TWO_OLD: Files = &[("a.sav", b"old a"), ("sub/x/b.sav", b"old b")];

#[test]
fn steam_writing_its_own_config_never_leaves_a_half_restored_set() {
    let f = fx_at(
        &[".local/share/Steam/userdata"],
        &[&[("77/4242/remote/a.sav", b"NEW a"), ("77/4242/remote/b.sav", b"NEW b")]],
        &[&[("77/4242/remote/a.sav", b"old a"), ("77/4242/remote/b.sav", b"old b")]],
    );
    put(&f.roots[0].join("77/config/localconfig.vdf"), b"steam v1");
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Place(1)) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    fs::write(f.roots[0].join("77/config/localconfig.vdf"), b"steam v2, longer").unwrap();
    let rec = recover(&f.journal, &ok_w).unwrap();
    assert!(rec.settled && !rec.played_since, "{rec:?}");
    one_set(&f);
    assert_eq!(fs::read(f.roots[0].join("77/config/localconfig.vdf")).unwrap(), b"steam v2, longer");
}

#[test]
fn nested_roots_never_make_lodestars_own_swap_count_as_play() {
    let f = fx_at(
        &[".local/share/madeup", ".local/share/madeup/inner"],
        &[&[("a.sav", b"NEW a")], &[("b.sav", b"NEW b")]],
        &[&[("a.sav", b"old a")], &[("b.sav", b"old b")]],
    );
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Place(1)) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    let rec = recover(&f.journal, &ok_w).unwrap();
    assert!(!rec.played_since && rec.settled, "{rec:?}");
    one_set(&f);
}

fn link_sub(f: &F, elsewhere: &Path) {
    fs::create_dir_all(elsewhere).unwrap();
    fs::remove_dir_all(f.roots[0].join("sub")).unwrap();
    std::os::unix::fs::symlink(elsewhere, f.roots[0].join("sub")).unwrap();
}

#[test]
fn a_link_made_since_never_blocks_recovery_forever() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))));
    link_sub(&f, &f.home.join("elsewhere"));
    for _ in 0..3 {
        recover(&f.journal, &ok_w);
    }
    assert!(!journal_path(&f.journal).exists());
    assert_eq!(fs::read(f.roots[0].join("sub_x_b.sav.before-restore")).unwrap(), b"old b");
}

#[test]
fn keep_aside_never_writes_through_a_link_made_since() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))));
    let elsewhere = f.home.join("elsewhere");
    put(&elsewhere.join("x/b.sav"), b"another folder's own file");
    link_sub(&f, &elsewhere);
    recover(&f.journal, &ok_w);
    assert_eq!(files_under(&elsewhere), vec![elsewhere.join("x/b.sav")]);
    assert_eq!(fs::read(elsewhere.join("x/b.sav")).unwrap(), b"another folder's own file");
}

#[test]
fn undo_never_swaps_a_file_through_a_link_made_since() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))));
    let elsewhere = f.home.join("elsewhere");
    put(&elsewhere.join("x/b.sav"), b"NEW b");
    link_sub(&f, &elsewhere);
    recover(&f.journal, &ok_w).unwrap();
    assert_eq!(fs::read(elsewhere.join("x/b.sav")).unwrap(), b"NEW b");
    assert_eq!(files_under(&elsewhere), vec![elsewhere.join("x/b.sav")]);
}

#[test]
fn a_non_utf8_name_in_a_save_folder_never_blocks_restores() {
    use std::os::unix::ffi::OsStrExt as _;
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    fs::write(f.roots[0].join(std::ffi::OsStr::from_bytes(b"caf\xe9.ini")), b"left alone").unwrap();
    let r = restore(&req(&f, &ok), Faults::default());
    assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), b"NEW a".to_vec(), "{r:?}");
}

#[test]
fn kept_files_of_a_finished_restore_are_reported() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(r.is_err());
    let mut j = journal_of(&f);
    j.state = State::Committed;
    write_journal(&f.journal, &j).unwrap();
    fs::write(&j.entries[0].aside, b"written through an open handle after the move").unwrap();
    let rec = recover(&f.journal, &ok_w).unwrap();
    assert!(rec.message().contains(".before-restore"), "{}", rec.message());
    assert_eq!(fs::read(&rec.unknown[0]).unwrap(), b"written through an open handle after the move");
}

// ---- new attacks on bb83a4b3 ---------------------------------------------------------------

/// Cut off, and the drive with the save folder isn't there at the next start: nothing is said to be put back,
/// other restores go on, and it is finished once the drive is there.
#[test]
fn an_interrupted_restore_waits_for_its_drive() {
    for point in [Point::Aside(0), Point::Place(0), Point::Place(1), Point::Commit] {
        for empty in [false, true] {
            let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
            assert!(restore(&req(&f, &ok), Faults { fail: None, crash: Some(point) }).is_err());
            let away = f.home.join("unplugged");
            fs::rename(&f.roots[0], &away).unwrap();
            if empty {
                fs::create_dir(&f.roots[0]).unwrap(); // Where the drive goes.
            }
            let r = recover(&f.journal, &ok_w).unwrap();
            assert_eq!(r.away.as_deref(), Some(f.roots[0].as_path()), "{point:?}");
            assert!(!r.settled && !r.message().contains("were put back"), "{}", r.message());
            assert!(!journal_path(&f.journal).exists(), "it holds up no other restore");
            assert!(unfinished(&f.journal, &HashSet::new()), "looked at when Lodestar starts, with backups off too");
            for _ in 0..2 {
                assert!(
                    recover(&f.journal, &ok_w).is_none()
                        && recover_waiting(&f.journal, &HashSet::new(), &ok_w).is_empty(),
                    "once"
                );
            }
            if empty {
                fs::remove_dir(&f.roots[0]).unwrap();
            }
            fs::rename(&away, &f.roots[0]).unwrap();
            let r = recover_waiting(&f.journal, &HashSet::new(), &ok_w);
            assert!(r.len() == 1 && r[0].settled && r[0].message().contains("put back as they were"), "{r:?}");
            assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), b"old a");
            assert_eq!(fs::read(f.roots[0].join("sub/x/b.sav")).unwrap(), b"old b");
            assert_eq!(files_under(&f.roots[0]).len(), 2, "nothing left over");
            assert!(!unfinished(&f.journal, &HashSet::new()));
        }
    }
}

/// While a cut-off restore waits for the drive of one save folder, the player restores a backup: once the drive is back,
/// what that one did stays, whichever backup it was. The folder on the drive, which it never reached, goes back.
/// (With its folder made again there, and that seen before the drive is back, it waits no more: `an_interrupted_restore_stops_waiting_for_a_deleted_folder`.)
#[test]
fn a_restore_that_waits_never_undoes_a_later_one() {
    use super::super::aim::{Left, Why};
    // The same backup, its folder made again where the drive was or left out; and an older one with less in it.
    for (same, made_again) in [(true, true), (true, false), (false, false)] {
        for point in (0..4).map(Point::Place) {
            let mut f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
            let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
            cut_off_at(&f, point);
            let (drive, away) = (f.roots[1].clone(), f.home.join("unplugged"));
            fs::rename(&drive, &away).unwrap();
            assert!(next_start(&f)[0].away.is_some());
            if !same {
                f.backup = other.backup.clone();
            }
            let place = |i: &Index| {
                let mut roots = i.roots.clone();
                roots.iter_mut().zip(&f.roots).for_each(|(r, at)| r.path = at.to_string_lossy().into_owned());
                let away = Left { root: 1, files: None, at: drive.clone(), why: Why::LeftOut };
                Ok(Placed { roots, left: if same && !made_again { vec![away] } else { vec![] } })
            };
            restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
            let mut here = contents(&[&f.roots[0]]);
            here.retain(|(p, _)| !p.iter().any(is_stage));
            let a: &[u8] = if same { b"NEW a" } else { b"older a" };
            assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), a);
            assert!(f.roots[0].join("sub/x/b.sav").is_file(), "never only set aside: {point:?}");
            // The drive is back. (What was restored in its place is under it, out of sight.)
            let _ = fs::remove_dir_all(&drive);
            fs::rename(&away, &drive).unwrap();
            let r = next_start(&f);
            assert!(r.len() == 1 && r[0].settled && r[0].later, "{r:?}");
            assert!(r[0].message().contains("Those saves stay"), "{}", r[0].message());
            assert_eq!(contents(&[&f.roots[0]]), here, "{same} {point:?}");
            assert_eq!(fs::read(drive.join("a.sav")).unwrap(), b"old a");
            assert_eq!(fs::read(drive.join("sub/x/b.sav")).unwrap(), b"old b");
            assert_eq!(files_under(&drive).len(), 2, "nothing left over");
            assert!(!unfinished(&f.journal, &HashSet::new()));
        }
    }
}

/// Cut off at `at`; its last folder is on a drive that is gone at the next start. Gives back what connects it again.
fn waits_for_a_drive(f: &F, r: &Request, at: Point) -> impl Fn() + use<> {
    assert!(restore(r, Faults { fail: None, crash: Some(at) }).is_err());
    let (drive, away) = (f.roots.last().unwrap().clone(), f.home.join("unplugged"));
    fs::rename(&drive, &away).unwrap();
    assert!(next_start(f)[0].away.is_some());
    move || {
        let _ = fs::remove_dir_all(&drive);
        fs::rename(&away, &drive).unwrap();
    }
}

/// The backup's folders are the first of `f`; the one on the drive is left out.
fn but_the_drive(f: &F) -> impl Fn(&Index) -> Result<Placed, Error> + use<> {
    let to = f.roots.clone();
    move |i| {
        let mut roots = i.roots.clone();
        roots.iter_mut().zip(&to).for_each(|(r, at)| r.path = at.to_string_lossy().into_owned());
        let why = super::super::aim::Why::LeftOut;
        let drive = super::super::aim::Left { root: to.len() - 1, files: None, at: to.last().unwrap().clone(), why };
        Ok(Placed { left: if roots.len() == to.len() { vec![drive] } else { vec![] }, roots })
    }
}

/// The saves in `root`, without what Lodestar has there while a restore waits.
fn saves_in(root: &Path) -> Vec<(String, String)> {
    let all = contents(&[root]).into_iter().filter(|(p, _)| !p.iter().any(is_stage));
    let name = |p: &Path| p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
    all.map(|(p, b)| (name(&p), String::from_utf8(b).unwrap())).collect()
}

fn are(root: &Path, all: &[(&str, &str)]) {
    let all: Vec<_> = all.iter().map(|(n, b)| (n.to_string(), b.to_string())).collect();
    assert_eq!(saves_in(root), all);
}

/// What both put away on purpose stays away: a file, and one of a folder that is one save.
#[test]
fn a_file_put_away_twice_stays_away() {
    for whole in [false, true] {
        let one: Files = &[("S/a", b"NEW")];
        let f = fx_at(&["s/here", "s/drive"], &[one, one], &[&[("S/a", b"old"), ("S/x", b"came")], &[("S/a", b"old")]]);
        let set = f.roots[0].join("S");
        let x = [set.join("x")];
        let rest = |files: &[PathBuf]| Rest { sets: vec![set.clone()], files: files.to_vec(), ..Default::default() };
        let (first, then) = (rest(&x), rest(&[]));
        let with = |rest| if whole { (&[][..], Some(rest)) } else { (&x[..], None) };
        let (out, rest) = with(&first);
        let back = waits_for_a_drive(&f, &Request { out, rest, ..req(&f, &ok) }, Point::Commit);
        // (The second time only what is there is named of such a folder.)
        let ((out, rest), place) = (with(&then), but_the_drive(&f));
        restore(&Request { out, rest, place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
        are(&f.roots[0], &[("S/a", "NEW")]);
        back();
        assert!(next_start(&f)[0].settled);
        are(&f.roots[0], &[("S/a", "NEW")]);
        are(&f.roots[1], &[("S/a", "old")]);
    }
}

/// The power goes right after the later restore is noted as done: the next start tells the one that waits.
#[test]
fn a_later_restore_stays_after_a_power_cut_too() {
    for at in (0..3).map(Point::Place) {
        let f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
        let back = waits_for_a_drive(&f, &req(&f, &ok), at);
        let place = but_the_drive(&f);
        let later = Request { place: &place, now: 3_000, ..req(&f, &ok) };
        if restore(&later, Faults { fail: None, crash: Some(Point::Commit) }).is_err() {
            write_journal(&f.journal, &Journal { state: State::Committed, ..journal_of(&f) }).unwrap();
            assert!(next_start(&f)[0].was_done);
        }
        back();
        let r = next_start(&f);
        assert!(r.len() == 1 && r[0].settled, "{r:?}");
        are(&f.roots[0], &[("a.sav", "NEW a"), ("sub/x/b.sav", "NEW b")]);
        are(&f.roots[1], &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
    }
}

/// A folder the later backup doesn't have was half done: it goes back at once, or stays when the game wrote there.
#[test]
fn what_a_later_restore_doesnt_have_isnt_left_half_done() {
    for played in [false, true] {
        let mut f = fx_at(&["s/here", "s/more", "s/zdrive"], &[TWO, TWO, TWO], &[TWO_OLD, TWO_OLD, TWO_OLD]);
        let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
        let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(3));
        f.backup = other.backup.clone();
        let more = f.roots[1].clone();
        are(&more, &[("a.sav", "NEW a")]);
        if played {
            put(&more.join("a.sav"), b"played");
        }
        let place = but_the_drive(&f);
        restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
        if !played {
            are(&f.roots[0], &[("a.sav", "older a"), ("sub/x/b.sav", "old b")]);
            are(&more, &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
        }
        back();
        let r = next_start(&f);
        assert!(r.len() == 1 && r[0].settled && r[0].played_since == played, "{r:?}");
        assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), b"older a");
        if played {
            let kept = [("a.sav", "played"), ("a.sav.before-restore", "old a"), ("sub/x/b.sav", "old b")];
            are(&more, &kept);
        } else {
            are(&more, &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
        }
    }
}

/// In a Windows folder the later backup has the file by a name in other letters: never both.
#[test]
fn a_file_set_aside_isnt_put_beside_its_other_name() {
    let at = "p/drive_c/here";
    let mut f = fx_at(&[at, "s/drive"], &[&[("Save1.sav", b"NEW")], TWO], &[&[("Save1.sav", b"old")], TWO_OLD]);
    let other = fx_at(&[at], &[&[("save1.sav", b"older")]], &[&[]]);
    let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(0));
    f.backup = other.backup.clone();
    let place = but_the_drive(&f);
    restore(&Request { place: &place, windows: true, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    are(&f.roots[0], &[("save1.sav", "older")]);
    back();
    assert!(next_start(&f)[0].settled);
    are(&f.roots[0], &[("save1.sav", "older")]);
}

/// … but where the case of letters counts, those are two files.
#[test]
fn two_files_that_differ_in_capitals_stay_two() {
    let (both, one): (Files, Files) = (&[("Save", b"old S"), ("save", b"old s")], &[("Save", b"NEW S")]);
    let mut f = fx_at(&["s/here", "s/drive"], &[one, TWO], &[both, TWO_OLD]);
    let other = fx_at(&["s/here"], &[&[("save", b"older s")]], &[&[]]);
    let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(0));
    f.backup = other.backup.clone();
    let place = but_the_drive(&f);
    restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    back();
    assert!(next_start(&f)[0].settled);
    are(&f.roots[0], &[("Save", "old S"), ("save", "older s")]);
}

/// The game went on with what was restored, and only the file that tells was replaced by the later restore: the others
/// stay as the game had them, also once the drive is back.
#[test]
fn what_was_played_on_with_stays_when_a_later_restore_replaced_the_sign() {
    let mut f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
    let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(2));
    let here = f.roots[0].clone();
    put(&here.join("a.sav"), b"played");
    f.backup = other.backup.clone();
    let place = but_the_drive(&f);
    let r = restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    are(&here, &[("a.sav", "older a"), ("sub/x/b.sav", "NEW b")]);
    // (Undone, all is as the game left it.)
    f.backup = r.undo.unwrap();
    restore(&Request { place: &place, now: 4_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    are(&here, &[("a.sav", "played"), ("sub/x/b.sav", "NEW b")]);
    back();
    let r = next_start(&f);
    assert!(r.len() == 1 && r[0].settled && r[0].played_since, "{r:?}");
    let now = saves_in(&here);
    let of = |name: &str| now.iter().find(|(n, _)| n == name).map(|(_, b)| b.as_str());
    assert_eq!((of("a.sav"), of("sub/x/b.sav")), (Some("played"), Some("NEW b")), "{now:?}");
    assert_eq!(of("sub/x/b.sav.before-restore"), Some("old b"));
}

/// … and also when the power went right after the later one, and the game was played before Lodestar started again.
#[test]
fn what_was_played_on_with_after_a_power_cut_stays() {
    let mut f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
    let _back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(2));
    f.backup = other.backup.clone();
    let place = but_the_drive(&f);
    let cut = Faults { fail: None, crash: Some(Point::Commit) };
    assert!(restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, cut).is_err());
    write_journal(&f.journal, &Journal { state: State::Committed, ..journal_of(&f) }).unwrap();
    put(&f.roots[0].join("a.sav"), b"played");
    next_start(&f);
    are(&f.roots[0], &[("a.sav", "played"), ("sub/x/b.sav", "NEW b")]);
}

/// The later restore had all in reach: nothing of what the game wrote is left, and the drive goes back.
#[test]
fn a_later_restore_of_all_ends_what_was_played() {
    let f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(3));
    put(&f.roots[0].join("a.sav"), b"played");
    let place = but_the_drive(&f);
    restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    back();
    let r = next_start(&f);
    assert!(r.len() == 1 && r[0].settled && r[0].later && !r[0].played_since, "{r:?}");
    are(&f.roots[0], &[("a.sav", "NEW a"), ("sub/x/b.sav", "NEW b")]);
    are(&f.roots[1], &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
}

/// Two wait, each for a drive of its own, and a third finishes: what the second put there isn't taken for the game's.
#[test]
fn what_another_waiting_restore_wrote_isnt_the_game() {
    let mut f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let one = |a: &'static [u8]| -> &'static [(&'static str, &'static [u8])] { Box::leak(Box::new([("a.sav", a)])) };
    let second = fx_at(&["s/here", "s/other"], &[one(b"second a"), one(b"second a")], &[&[], &[]]);
    let third = fx_at(&["s/here"], &[one(b"third a")], &[&[]]);
    let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(2));
    let (other, away) = (f.home.join("s/other"), f.home.join("unplugged-2"));
    put(&other.join("a.sav"), b"old other");
    f.backup = second.backup.clone();
    let to = [f.roots[0].clone(), other.clone()];
    let place = |i: &Index| {
        let mut roots = i.roots.clone();
        roots.iter_mut().zip(&to).for_each(|(r, at)| r.path = at.to_string_lossy().into_owned());
        Ok(Placed { roots, left: vec![] })
    };
    let cut = Faults { fail: None, crash: Some(Point::Commit) };
    assert!(restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, cut).is_err());
    fs::rename(&other, &away).unwrap();
    next_start(&f);
    are(&f.roots[0], &[("a.sav", "second a"), ("sub/x/b.sav", "NEW b")]);
    f.backup = third.backup.clone();
    restore(&Request { place: &place, now: 4_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    back();
    fs::rename(&away, &other).unwrap();
    let r = next_start(&f);
    assert!(r.len() == 2 && r.iter().all(|r| r.settled && !r.played_since), "{r:?}");
    are(&f.roots[0], &[("a.sav", "third a"), ("sub/x/b.sav", "old b")]);
    are(&f.roots[1], &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
    are(&other, &[("a.sav", "old other")]);
}

/// Folders that are one save each: played on with in one, the other goes back at once.
#[test]
fn a_set_that_was_played_keeps_no_other_half_done() {
    let mut f = fx_at(&["s/one", "s/two", "s/zdrive"], &[TWO, TWO, TWO], &[TWO_OLD, TWO_OLD, TWO_OLD]);
    let one: Files = &[("a.sav", b"older a")];
    let other = fx_at(&["s/one", "s/two"], &[one, one], &[&[], &[]]);
    let _back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(5));
    let waits = waiting_path(&f.journal, 1);
    let mut j: Journal = serde_json::from_slice(&fs::read(&waits).unwrap()).unwrap();
    j.sets = f.roots.clone();
    fs::write(&waits, serde_json::to_vec_pretty(&j).unwrap()).unwrap();
    put(&f.roots[0].join("a.sav"), b"played");
    f.backup = other.backup.clone();
    let place = but_the_drive(&f);
    restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
    are(&f.roots[0], &[("a.sav", "older a"), ("sub/x/b.sav", "NEW b")]);
    are(&f.roots[1], &[("a.sav", "older a"), ("sub/x/b.sav", "old b")]);
}

/// The power goes when the later one's files are marked and the others aren't back yet, or only some.
#[test]
fn what_a_power_cut_left_half_done_goes_back_at_the_next_start() {
    for already in 0..3 {
        let mut f = fx_at(&["s/here", "s/more", "s/zdrive"], &[TWO, TWO, TWO], &[TWO_OLD, TWO_OLD, TWO_OLD]);
        let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
        let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(3));
        f.backup = other.backup.clone();
        let place = but_the_drive(&f);
        let cut = Faults { fail: None, crash: Some(Point::Commit) };
        assert!(restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, cut).is_err());
        write_journal(&f.journal, &Journal { state: State::Committed, ..journal_of(&f) }).unwrap();
        let waits = waiting_path(&f.journal, 1);
        let mut j: Journal = serde_json::from_slice(&fs::read(&waits).unwrap()).unwrap();
        let its = j.entries.iter_mut().find(|e| e.dest == f.roots[0].join("a.sav")).unwrap();
        its.over = true;
        fs::write(&waits, serde_json::to_vec_pretty(&j).unwrap()).unwrap();
        let roots = journal_roots(&j);
        let others = j.entries.iter().rev().filter(|e| !e.over && !e.dest.starts_with(&f.roots[2]));
        others.take(already).for_each(|e| assert!(undo_entry(e, &roots).is_ok()));
        let all_old = [("a.sav", "old a"), ("sub/x/b.sav", "old b")];
        next_start(&f);
        for drive_is_back in [false, true] {
            if drive_is_back {
                back();
                assert!(next_start(&f)[0].settled);
                are(&f.roots[2], &all_old);
            }
            are(&f.roots[0], &[("a.sav", "older a"), ("sub/x/b.sav", "old b")]);
            are(&f.roots[1], &all_old);
        }
    }
}

/// A later restore that is put back, or cut off itself, has no say.
#[test]
fn a_later_restore_that_fails_ends_nothing() {
    let commit = Some(Point::Commit);
    for faults in [Faults { fail: commit, crash: None }, Faults { fail: None, crash: commit }] {
        let mut f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
        let other = fx_at(&["s/here"], &[&[("a.sav", b"older a")]], &[&[]]);
        let back = waits_for_a_drive(&f, &req(&f, &ok), Point::Place(1));
        let waits = fs::read(waiting_path(&f.journal, 1)).unwrap();
        f.backup = other.backup.clone();
        let place = but_the_drive(&f);
        assert!(restore(&Request { place: &place, now: 3_000, ..req(&f, &ok) }, faults).is_err());
        next_start(&f);
        assert_eq!(fs::read(waiting_path(&f.journal, 1)).unwrap(), waits);
        back();
        next_start(&f);
        for root in &f.roots {
            are(root, &[("a.sav", "old a"), ("sub/x/b.sav", "old b")]);
        }
    }
}

/// A later restore of something else changes nothing for the one that waits.
#[test]
fn a_restore_that_waits_isnt_ended_by_that_of_another_game() {
    let f = fx_at(&["s/here", "s/drive"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let other = fx_at(&["elsewhere"], &[TWO], &[TWO_OLD]);
    cut_off_at(&f, Point::Commit);
    let away = f.home.join("unplugged");
    fs::rename(&f.roots[1], &away).unwrap();
    assert!(next_start(&f)[0].away.is_some());
    restore(&Request { journal_dir: &f.journal, ..req(&other, &ok) }, Faults::default()).unwrap();
    fs::rename(&away, &f.roots[1]).unwrap();
    let r = next_start(&f);
    assert!(r.len() == 1 && r[0].settled && !r[0].later, "{r:?}");
    for root in &f.roots {
        assert_eq!(fs::read(root.join("a.sav")).unwrap(), b"old a");
    }
}

/// The player really deleted the folder, and the game made it again: it no longer waits, the saves there stay,
/// and the message says where the earlier ones were.
#[test]
fn an_interrupted_restore_stops_waiting_for_a_deleted_folder() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    assert!(restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    let stage = journal_of(&f).stages[0].clone();
    fs::remove_dir_all(&f.roots[0]).unwrap();
    assert!(recover(&f.journal, &ok_w).unwrap().away.is_some());
    put(&f.roots[0].join("a.sav"), b"a new game");
    let r = recover_waiting(&f.journal, &HashSet::new(), &ok_w);
    assert!(r.len() == 1 && r[0].settled, "{r:?}");
    assert_eq!(r[0].lost.as_ref(), Some(&stage));
    assert!(r[0].message().contains("Before a restore"), "{}", r[0].message());
    assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), b"a new game");
    assert!(recover_waiting(&f.journal, &HashSet::new(), &ok_w).is_empty());
}

/// A cut-off restore into a folder that had no saves, which was deleted since and got the same saves again:
/// there is nothing to put back, so it is finished, and they stay.
#[test]
fn an_interrupted_restore_into_an_empty_folder_ends_when_that_is_made_again() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[&[]]);
    assert!(restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    fs::remove_dir_all(&f.roots[0]).unwrap();
    assert!(recover(&f.journal, &ok_w).unwrap().away.is_some());
    for (rel, b) in TWO {
        put(&f.roots[0].join(rel), b);
    }
    let r = recover_waiting(&f.journal, &HashSet::new(), &ok_w);
    assert!(r.len() == 1 && r[0].settled && r[0].message().contains("left as they are"), "{r:?}");
    assert!(!unfinished(&f.journal, &HashSet::new()));
    assert_eq!(files_under(&f.roots[0]).len(), 2);
    assert_eq!(fs::read(f.roots[0].join("a.sav")).unwrap(), b"NEW a");
}

/// A flattened kept name colliding with a file already there: never replaced.
#[test]
fn a_flattened_name_never_replaces_anything() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    put(&f.roots[0].join("sub_x_b.sav.before-restore"), b"the player's own file of that name");
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))));
    link_sub(&f, &f.home.join("elsewhere"));
    let rec = recover(&f.journal, &ok_w).unwrap();
    assert!(rec.settled, "{rec:?}");
    assert_eq!(fs::read(f.roots[0].join("sub_x_b.sav.before-restore")).unwrap(), b"the player's own file of that name");
    assert_eq!(fs::read(f.roots[0].join("sub_x_b.sav.before-restore-2")).unwrap(), b"old b");
}

/// A save file with a long name (over 240 bytes): `<name>.before-restore` is over the 255-byte
/// limit, so after play the original can't be kept and the journal never settles.
#[test]
fn a_long_file_name_never_blocks_recovery_forever() {
    let long = format!("{}.sav", "s".repeat(245));
    let new: &[(&str, &[u8])] = &[("a.sav", b"NEW a"), (long.as_str(), b"NEW long")];
    let old: &[(&str, &[u8])] = &[("a.sav", b"old a"), (long.as_str(), b"old long")];
    let f = fx_at(&[".local/share/madeup"], &[new], &[old]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    fs::write(f.roots[0].join("a.sav"), b"the game wrote a since").unwrap();
    let mut last = None;
    for _ in 0..3 {
        last = recover(&f.journal, &ok_w);
    }
    assert!(!journal_path(&f.journal).exists(), "stuck: {last:?}");
}

/// The same with a deep path under a folder that became a link: the flattened name is too long.
#[test]
fn a_long_flattened_name_never_blocks_recovery_forever() {
    let rel = format!("{}/{}/b.sav", "d".repeat(130), "e".repeat(130));
    let new: &[(&str, &[u8])] = &[("a.sav", b"NEW a"), (rel.as_str(), b"NEW b")];
    let old: &[(&str, &[u8])] = &[("a.sav", b"old a"), (rel.as_str(), b"old b")];
    let f = fx_at(&[".local/share/madeup"], &[new], &[old]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    let first = f.roots[0].join("d".repeat(130));
    let elsewhere = f.home.join("elsewhere");
    fs::rename(&first, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &first).unwrap();
    let mut last = None;
    for _ in 0..3 {
        last = recover(&f.journal, &ok_w);
    }
    assert!(!journal_path(&f.journal).exists(), "stuck: {last:?}");
}

/// Nested save folders (a backup not merged by Lodestar): the outer folder's file inside the
/// inner one, and the inner folder removed since. put_back would remake it under the outer root,
/// but place_of picks the inner root (gone) and refuses.
#[test]
fn nested_roots_with_the_inner_one_gone_never_block_forever() {
    let f = fx_at(
        &[".local/share/madeup", ".local/share/madeup/inner"],
        &[&[("a.sav", b"NEW a"), ("inner/x.sav", b"NEW x")], &[("y.sav", b"NEW y")]],
        &[&[("a.sav", b"old a"), ("inner/x.sav", b"old x")], &[("y.sav", b"old y")]],
    );
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Commit) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    fs::remove_dir_all(&f.roots[1]).unwrap();
    let mut last = None;
    for _ in 0..3 {
        last = recover(&f.journal, &ok_w);
    }
    assert!(!journal_path(&f.journal).exists(), "stuck: {last:?}");
}

/// The played check never misses a write to an entry: the game rewrote `b` with other bytes via
/// a temp file and rename, after a cut-off mid-swap.
#[test]
fn a_rename_over_an_entry_counts_as_play() {
    let f = fx_at(&[".local/share/madeup"], &[TWO], &[TWO_OLD]);
    let r = restore(&req(&f, &ok), Faults { fail: None, crash: Some(Point::Place(1)) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    // b.sav is missing now (aside, not placed). The game makes it anew.
    put(&f.roots[0].join("sub/x/b.tmp"), b"the game's new b");
    fs::rename(f.roots[0].join("sub/x/b.tmp"), f.roots[0].join("sub/x/b.sav")).unwrap();
    let rec = recover(&f.journal, &ok_w).unwrap();
    assert!(rec.played_since && rec.settled, "{rec:?}");
    assert_eq!(fs::read(f.roots[0].join("sub/x/b.sav")).unwrap(), b"the game's new b");
    assert_eq!(fs::read(f.roots[0].join("sub/x/b.sav.before-restore")).unwrap(), b"old b");
}

/// The files in `folders`, with their content (links to a folder, or to nothing, left out).
fn contents(folders: &[&Path]) -> Vec<(PathBuf, Vec<u8>)> {
    let files = folders.iter().flat_map(|d| files_under(d));
    files.filter(|p| p.is_file()).map(|p| (p.clone(), fs::read(p).unwrap())).collect()
}

/// Cut off in the middle, and then found by the next start.
fn cut_off_at(f: &F, at: Point) {
    assert!(restore(&req(f, &ok), Faults { fail: None, crash: Some(at) }).is_err());
    assert!(journal_path(&f.journal).exists());
}

fn next_start(f: &F) -> Vec<Recovered> {
    recover_all(&f.journal, &HashSet::new(), &ok_w)
}

/// The player moves `from` and leaves a link in its place.
fn move_and_link(from: &Path, to: &Path) {
    fs::rename(from, to).unwrap();
    std::os::unix::fs::symlink(to, from).unwrap();
}

/// Cut off, and the player moved a save folder since and left a link in its place, wherever that leads: nothing is
/// changed in any folder, it is said once and to the end, and no other restore waits for it.
#[test]
fn an_interrupted_restore_whose_folder_is_a_link_now_is_left_to_the_player() {
    for to in ["elsewhere", "another folder of it", "nowhere", "the folder above"] {
        let f = fx_at(&["s/up/one", "s/two"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
        cut_off_at(&f, Point::Commit);
        let moved = f.home.join("moved");
        let link = if to == "the folder above" { f.home.join("s/up") } else { f.roots[0].clone() };
        match to {
            "another folder of it" => move_and_link(&link, &f.roots[1].join("in")),
            "nowhere" => {
                fs::rename(&link, &moved).unwrap();
                std::os::unix::fs::symlink(f.home.join("not there"), &link).unwrap();
            }
            _ => move_and_link(&link, &moved),
        }
        let saves = || contents(&[&f.home.join("s"), &moved]);
        let all = saves();
        let r = next_start(&f).remove(0);
        assert_eq!((r.settled, r.stuck(), r.linked.as_deref()), (true, false, Some(link.as_path())), "{to}: {r:?}");
        let said = r.message();
        assert!(said.contains(&link.display().to_string()) && said.contains("it changed nothing"), "{said}");
        assert_eq!(saves(), all, "{to}");
        assert!(!unfinished(&f.journal, &HashSet::new()) && next_start(&f).is_empty(), "{to}");
        // Another game's restore goes on.
        let other = fx_at(&["s/other"], &[TWO], &[TWO_OLD]);
        restore(&Request { journal_dir: &f.journal, ..req(&other, &ok) }, Faults::default()).unwrap();
        // What the message says: the folder is put back, and "Before a restore" has the earlier saves.
        fs::remove_file(&link).unwrap();
        let from = if to == "another folder of it" { f.roots[1].join("in") } else { moved };
        fs::rename(&from, &link).unwrap();
        assert!(next_start(&f).is_empty(), "it doesn't act later: {to}");
        let list = super::super::store::list_game(&f.folder, &game(), &Default::default());
        let undo = list.into_iter().find(|b| b.kind == Kind::BeforeRestore).unwrap();
        restore(&Request { backup: &undo.path, now: 3_000, ..req(&f, &ok) }, Faults::default()).unwrap();
        for root in &f.roots {
            assert_eq!(fs::read(root.join("a.sav")).unwrap(), b"old a", "{to}");
            assert_eq!(fs::read(root.join("sub/x/b.sav")).unwrap(), b"old b", "{to}");
        }
    }
}

/// Two that waited for their drives, whose folders are links when they come back, end as well, and each keeps its note.
/// So does one that had finished, where something that can't be tidied is left.
#[test]
fn waiting_restores_and_leftovers_end_at_a_link_too() {
    let f = fx_at(&["s/one", "s/two"], &[TWO, TWO], &[TWO_OLD, TWO_OLD]);
    let g = fx_at(&["s/other"], &[TWO], &[TWO_OLD]);
    let moved = |f: &F| f.home.join("moved");
    for f in [&f, &g] {
        let crash = Faults { fail: None, crash: Some(Point::Commit) };
        assert!(restore(&Request { journal_dir: &f.journal, ..req(f, &ok) }, crash).is_err());
        fs::rename(&f.roots[0], moved(f)).unwrap();
        assert!(next_start(f)[0].away.is_some());
    }
    fs::rename(waiting_path(&g.journal, 1), waiting_path(&f.journal, 2)).unwrap();
    let saves = |f: &F| contents(&[&f.home.join("s"), &moved(f)]);
    let all = [saves(&f), saves(&g)];
    for f in [&f, &g] {
        std::os::unix::fs::symlink(moved(f), &f.roots[0]).unwrap();
    }
    let r = next_start(&f);
    assert!(r.len() == 2 && r.iter().all(|r| r.settled && r.linked.is_some()), "{r:?}");
    assert_eq!([saves(&f), saves(&g)], all);
    assert!(!unfinished(&f.journal, &HashSet::new()));
    let notes = fs::read_dir(&f.journal).unwrap().flatten();
    assert_eq!(notes.filter(|n| n.file_name().to_string_lossy().contains(".linked-")).count(), 2);

    let f = fx_at(&["s/one"], &[TWO], &[TWO_OLD]);
    cut_off_at(&f, Point::Commit);
    let mut j = journal_of(&f);
    j.state = State::Committed;
    write_journal(&f.journal, &j).unwrap();
    fs::write(&j.entries[0].aside, b"written later").unwrap();
    move_and_link(&f.roots[0], &moved(&f));
    let r = next_start(&f).remove(0);
    assert!(r.settled && r.was_done && r.linked.is_some(), "{r:?}");
    assert!(!unfinished(&f.journal, &HashSet::new()));
    assert_eq!(fs::read(&j.entries[0].aside).unwrap(), b"written later");
}
