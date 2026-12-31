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
