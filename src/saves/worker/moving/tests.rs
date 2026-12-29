//! Moving backups to another folder: whatever happens, each one is whole in one of the two. Made-up saves in a test
//! folder.

use super::super::tests::test_ctx;
use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;

struct World {
    dir: tempfile::TempDir,
    ctx: Ctx,
    way: Way,
}

/// Five backups of two games in "old", and an empty "new" that was chosen.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let way = Way::new(dir.path().join("old"), dir.path().join("new"));
    let ctx = Ctx { folder: way.to.clone(), chosen: true, ..test_ctx(dir.path()) };
    let w = World { ctx, way, dir };
    fs::create_dir_all(&w.way.to).unwrap();
    for (id, n) in [("1", 3), ("2", 2)] {
        for day in 0..n {
            w.made(&w.way.from, id, day, &format!("game {id}, day {day}"));
        }
    }
    w
}

impl World {
    fn made(&self, folder: &Path, id: &str, day: i64, save: &str) -> PathBuf {
        let saves = self.dir.path().join("home/saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), save).unwrap();
        let plan = archive::tests::plan_of(&saves, &["a.sav"]);
        let created = 1_766_000_000 + day * 86_400;
        let game = archive::GameRef { source: "steam".into(), source_id: id.into(), name: format!("Made-up {id}") };
        let zip = folder.join(format!("Made-up {id} (steam-{id})/day {day}.zip"));
        archive::write(&zip, &archive::Plan { game, created, ..plan }).unwrap();
        zip
    }
    fn go(&self, m: &mut Move, asked: bool) -> End {
        run(&self.ctx, m, &Default::default(), &|| asked, &|_, _| {})
    }
    /// A move that copies as between two drives, or gives second names.
    fn start(&self, links: bool) -> Move {
        Move { links, ..Move::new(self.way.clone()) }
    }
    fn note(&self) -> Option<Way> {
        unfinished(&self.ctx.journal_dir())
    }
}

/// What the zips in `folder` hold, by their paths in it.
fn zips(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let dirs = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    let files = dirs.flat_map(|d| fs::read_dir(d).unwrap().flatten().map(|e| e.path()));
    let zips = files.filter(|p| p.extension().is_some_and(|e| e == "zip"));
    zips.map(|p| (p.strip_prefix(folder).unwrap().to_path_buf(), fs::read(&p).unwrap())).collect()
}

#[test]
fn all_of_them_go_and_nothing_else() {
    for links in [true, false] {
        let w = world();
        let before = zips(&w.way.from);
        assert_eq!(before.len(), 5);
        // Files of the player's own, one that can't be read as a backup, and a folder that isn't a game's.
        let game = w.way.from.join("Made-up 1 (steam-1)");
        let theirs = [game.join("notes.txt"), game.join("broken.zip"), w.way.from.join("Holiday/photo.jpg")];
        for p in &theirs {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"mine").unwrap();
        }
        assert_eq!(earlier(&w.ctx, &mut w.way.clone()).unwrap().0, 5);
        assert_eq!(w.go(&mut w.start(links), false), End::Done { there: 5, old: 0, unread: 1 }, "{links}");
        assert_eq!(zips(&w.way.to), before);
        assert!(theirs.iter().all(|p| fs::read(p).unwrap() == b"mine"));
        assert!(!w.way.from.join("Made-up 2 (steam-2)").exists(), "an empty one goes");
        assert_eq!(w.note(), None);
        assert_eq!(earlier(&w.ctx, &mut w.way.clone()), None);
        let left = fs::read_dir(&w.way.to).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>();
        assert!(left.iter().all(|n| n.to_string_lossy().ends_with(')')), "nothing of the check stays: {left:?}");
    }
}

/// Cut off after each backup, and begun anew from the note alone, as after a crash.
#[test]
fn cut_off_anywhere_every_backup_is_whole_in_one_of_them() {
    for links in [true, false] {
        let w = world();
        let all = zips(&w.way.from);
        let whole = |w: &World| {
            let (old, new) = (zips(&w.way.from), zips(&w.way.to));
            all.iter().all(|(p, b)| old.get(p) == Some(b) || new.get(p) == Some(b))
        };
        for n in 1..5 {
            let mut m = Move { links, ..Move::new(w.note().unwrap_or(w.way.clone())) };
            for _ in 0..n {
                assert_eq!(w.go(&mut m, true), End::Waits);
                assert!(whole(&w));
            }
            assert_eq!(zips(&w.way.from), all, "the old ones stay until all are copied");
            assert_eq!(zips(&w.way.to).len(), n);
            assert_eq!(w.note().as_ref(), Some(&w.way));
        }
        // (Each new start finds those that are there and goes on after them.)
        fs::write(w.way.to.join("Made-up 1 (steam-1)/day 0.zip.part"), b"half").unwrap();
        // Cut off while the old ones go.
        let mut m = w.start(links);
        let first = w.way.from.join(all.keys().next().unwrap());
        assert!(matches!(w.go(&mut m, false), End::Done { there: 5, .. }));
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::write(&first, &all[all.keys().next().unwrap()]).unwrap();
        assert!(matches!(w.go(&mut w.start(links), false), End::Done { there: 1, old: 0, .. }));
        assert_eq!(zips(&w.way.to), all);
        assert!(zips(&w.way.from).is_empty());
    }
}

/// It makes way for a game, in the middle of a file too.
#[test]
fn it_waits_while_a_game_runs() {
    let w = world();
    let all = zips(&w.way.from);
    let running = Mutex::new(HashSet::from([1]));
    let mut m = w.start(false);
    assert_eq!(run(&w.ctx, &mut m, &running, &|| false, &|_, _| {}), End::Waits);
    running.lock().clear();
    let starts = |_: usize, _: usize| {
        running.lock().insert(1);
    };
    assert_eq!(run(&w.ctx, &mut m, &running, &|| false, &starts), End::Waits);
    assert_eq!(zips(&w.way.from), all);
    assert!(zips(&w.way.to).is_empty());
    let parts = fs::read_dir(w.way.to.join("Made-up 1 (steam-1)")).into_iter().flatten().count();
    assert_eq!(parts, 0, "no half copy stays");
    running.lock().clear();
    assert_eq!(run(&w.ctx, &mut m, &running, &|| false, &|_, _| {}), End::Done { there: 5, old: 0, unread: 0 });
}

/// The same name there, but another backup: both are kept.
#[test]
fn another_backup_of_that_name_isnt_replaced() {
    for links in [true, false] {
        let w = world();
        let theirs = w.made(&w.way.to, "1", 0, "made on another PC");
        let (was, before) = (fs::read(&theirs).unwrap(), zips(&w.way.from));
        assert_eq!(w.go(&mut w.start(links), false), End::Done { there: 5, old: 0, unread: 0 });
        assert_eq!(fs::read(&theirs).unwrap(), was);
        let there: Vec<Vec<u8>> = zips(&w.way.to).into_values().collect();
        assert_eq!(there.len(), 6);
        assert!(before.values().all(|b| there.contains(b)));
    }
}

/// A copy that is gone or changed again before the old ones go: those stay.
#[test]
fn an_old_backup_goes_only_while_its_copy_is_there() {
    for change in [None, Some(b"changed".as_slice())] {
        let w = world();
        let all = zips(&w.way.from);
        let mut m = w.start(false);
        assert_eq!(w.go(&mut m, true), End::Waits);
        let (old, copied) = m.copied.iter().next().map(|(o, c)| (o.clone(), c.copy.clone())).unwrap();
        match change {
            None => fs::remove_file(&copied).unwrap(),
            Some(b) => fs::write(&copied, b).unwrap(),
        }
        assert!(matches!(w.go(&mut m, false), End::Stopped(_)));
        assert!(old.is_file());
        let (from, to) = (zips(&w.way.from), zips(&w.way.to));
        assert!(all.iter().all(|(p, b)| from.get(p) == Some(b) || to.get(p) == Some(b)));
        assert!(w.note().is_some());
        // Gone on with: it is copied again.
        assert!(matches!(w.go(&mut m, false), End::Done { .. }));
        let to: Vec<Vec<u8>> = zips(&w.way.to).into_values().collect();
        assert!(all.values().all(|b| to.contains(b)));
    }
}

/// One folder by two ways: every "copy" would be the only one.
#[test]
fn a_folder_isnt_moved_to_itself() {
    let mut w = world();
    let all = zips(&w.way.from);
    let link = w.dir.path().join("link");
    std::os::unix::fs::symlink(&w.way.from, &link).unwrap();
    w.way.to = link;
    w.ctx.folder = w.way.to.clone();
    assert_eq!(earlier(&w.ctx, &mut w.way.clone()), None);
    assert_eq!(w.go(&mut w.start(true), false), End::Same);
    assert_eq!((zips(&w.way.from), w.note()), (all, None));
    // The last guard, by the file itself.
    let zip = listed(&w.way.from).remove(0).path;
    assert!(matches!(alike(&zip, &zip, &|| false), Err(Not::Same)));
}

/// A folder that isn't there is never made, and nothing is taken for moved.
#[test]
fn a_folder_that_is_away_stops_it() {
    for away_is_new in [true, false] {
        for empty in [false, true] {
            let w = world();
            let all = zips(&w.way.from);
            let (it, other) = if away_is_new { (&w.way.to, &w.way.from) } else { (&w.way.from, &w.way.to) };
            away::note(&w.ctx.paths.data_dir, it);
            let kept = w.dir.path().join("kept");
            fs::rename(it, &kept).unwrap();
            if empty {
                fs::create_dir(it).unwrap();
            }
            let End::Stopped(why) = w.go(&mut w.start(false), false) else { panic!() };
            assert!(why.contains("isn't there"), "{why}");
            assert_eq!(it.exists(), empty, "it isn't made");
            assert!(w.note().is_some());
            assert_eq!(zips(if away_is_new { other } else { &kept }), all);
            // Back again.
            let _ = fs::remove_dir(it);
            fs::rename(&kept, it).unwrap();
            away::forget(&w.ctx.paths.data_dir, it);
            assert_eq!(w.go(&mut w.start(false), false), End::Done { there: 5, old: 0, unread: 0 });
        }
    }
}

/// The new folder is where a drive is connected, and it goes: the empty folder in its place isn't filled.
#[test]
fn what_is_in_a_drives_place_isnt_taken_for_it() {
    // It was one when the player was asked.
    let w = world();
    let all = zips(&w.way.from);
    let mut m = Move::new(Way { drive: true, ..w.way.clone() });
    let End::Stopped(why) = w.go(&mut m, false) else { panic!() };
    assert!(why.contains("The new backup folder isn't there"), "{why}");
    assert_eq!((zips(&w.way.from), zips(&w.way.to).len()), (all.clone(), 0));
    assert!(is_mount(Path::new("/proc")) && !is_mount(&w.way.to) && !is_mount(&w.dir.path().join("none")));
    // Asked again at the next start, without the drive: not now, and not forgotten.
    let mut way = Way { drive: true, ..w.way.clone() };
    note(&w.ctx.journal_dir(), &way, true).unwrap();
    assert_eq!(earlier(&w.ctx, &mut way), None);
    assert_eq!(unanswered(&w.ctx.journal_dir()), Some(way));
    // Some are there already, and Lodestar starts anew.
    let w = world();
    assert_eq!(w.go(&mut w.start(false), true), End::Waits);
    let kept = w.dir.path().join("kept");
    fs::rename(&w.way.to, &kept).unwrap();
    fs::create_dir(&w.way.to).unwrap();
    let way = w.note().unwrap();
    assert!(matches!(w.go(&mut Move { links: false, ..Move::new(way) }, false), End::Stopped(_)));
    assert_eq!((zips(&w.way.from).len(), zips(&w.way.to).len(), zips(&kept).len()), (5, 0, 1));
}

/// The two folders show one file, and nothing tells before it goes: it comes back.
#[test]
fn an_old_backup_whose_copy_goes_with_it_stays() {
    let w = world();
    let zip = listed(&w.way.from).remove(0).path;
    let was = fs::read(&zip).unwrap();
    let shown = w.way.to.join("a.zip");
    std::os::unix::fs::symlink(&zip, &shown).unwrap();
    assert!(matches!(take_away(&zip, &shown), Err(Not::Same)));
    assert_eq!(fs::read(&zip).unwrap(), was);
    // One that isn't whole isn't a copy either.
    let half = w.way.to.join("half.zip");
    fs::write(&half, b"half").unwrap();
    assert!(matches!(take_away(&zip, &half), Err(Not::Read)));
    assert_eq!(fs::read(&zip).unwrap(), was);
    // Cut off in it: the next start finds it.
    let all = zips(&w.way.from);
    fs::rename(&zip, zip.with_extension("zip.moving")).unwrap();
    assert_eq!(w.go(&mut w.start(false), false), End::Done { there: 5, old: 0, unread: 0 });
    assert_eq!(zips(&w.way.to), all);
}

/// A game's folder that is shown in the new one too, or where that can't be tried: nothing is removed.
#[test]
fn nothing_goes_from_a_folder_that_may_be_the_same() {
    use std::os::unix::fs::PermissionsExt;
    let w = world();
    let all = zips(&w.way.from);
    let game = w.way.from.join("Made-up 1 (steam-1)");
    let there = w.way.to.join("shown");
    std::os::unix::fs::symlink(&game, &there).unwrap();
    assert!(shows(&game, &there).unwrap() && !shows(&game, &w.way.to).unwrap());
    fs::remove_file(&there).unwrap();
    fs::set_permissions(&game, fs::Permissions::from_mode(0o555)).unwrap();
    // (Root writes all the same.)
    if shows(&game, &w.way.to).is_err() {
        assert_eq!(w.go(&mut w.start(false), false), End::Done { there: 5, old: 3, unread: 0 });
        assert_eq!((zips(&w.way.from).len(), zips(&w.way.to)), (3, all));
    }
    fs::set_permissions(&game, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Its folder there has another name, as the game got a new one: one folder has all of them.
#[test]
fn a_game_with_a_new_name_has_one_folder_there() {
    let w = world();
    w.made(&w.way.to, "1", 9, "made there");
    let game = w.way.to.join("Its new name (steam-1)");
    fs::rename(w.way.to.join("Made-up 1 (steam-1)"), &game).unwrap();
    let last = listed(&w.way.from).into_iter().find(|b| b.game.key() == "steam-1").unwrap();
    Ctx { folder: w.way.from.clone(), ..test_ctx(w.dir.path()) }.remember_restored(&last.game, &last.path);
    assert_eq!(w.go(&mut w.start(false), false), End::Done { there: 5, old: 0, unread: 0 });
    assert_eq!(fs::read_dir(&game).unwrap().count(), 4);
    assert_eq!(fs::read_dir(&w.way.to).unwrap().count(), 2);
    // The one it was last restored from is still known.
    let at = w.ctx.last_restored()["steam-1"].clone();
    assert!(at.starts_with("Its new name (steam-1)") && w.way.to.join(at).is_file());
}

/// A game's folder that can't be read is said, not taken for empty.
#[test]
fn a_folder_that_cant_be_read_is_counted() {
    use std::os::unix::fs::PermissionsExt;
    let w = world();
    let game = w.way.from.join("Made-up 1 (steam-1)");
    fs::set_permissions(&game, fs::Permissions::from_mode(0o000)).unwrap();
    // (Root reads it all the same.)
    if fs::read_dir(&game).is_err() {
        assert_eq!(w.go(&mut w.start(false), false), End::Done { there: 2, old: 0, unread: 1 });
    }
    fs::set_permissions(&game, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The backups go to another folder by now: not to one that isn't in use.
#[test]
fn they_only_go_to_the_folder_in_use() {
    let mut w = world();
    let all = zips(&w.way.from);
    w.ctx.folder = w.dir.path().join("third");
    assert!(matches!(w.go(&mut w.start(false), false), End::Stopped(_)));
    assert_eq!((zips(&w.way.from), zips(&w.way.to).len()), (all, 0));
}

/// An interrupted restore may name one of them by where it is.
#[test]
fn an_unfinished_restore_goes_first() {
    let w = world();
    let zip = listed(&w.way.from).remove(0).path;
    let (ctx, before) = (&w.ctx, zips(&w.way.from));
    fs::write(w.dir.path().join("home/saves/a.sav"), b"played on").unwrap();
    restore::cut_off(&zip, &w.way.from, &ctx.journal_dir(), &ctx.paths.home);
    assert_eq!(w.go(&mut w.start(true), false), End::Stopped(RESTORE.into()));
    assert!(before.iter().all(|(p, b)| zips(&w.way.from).get(p) == Some(b)));
}

/// "Keep the last N" doesn't judge by the part that is there.
#[test]
fn no_limit_removes_any_meanwhile() {
    let w = world();
    let mut m = w.start(false);
    let done = Cell::new(0);
    w.ctx.limits.lock().keep = crate::saves::rules::Keep::Last(1);
    let gone = || w.ctx.tidy(None, &[]).removed.len();
    while w.go(&mut m, true) == End::Waits {
        assert_eq!(gone(), 0);
        done.set(done.get() + 1);
    }
    assert_eq!(done.get(), 4);
    assert_eq!(zips(&w.way.to).len(), 5);
    assert!(gone() > 0, "and does again after it");
}
