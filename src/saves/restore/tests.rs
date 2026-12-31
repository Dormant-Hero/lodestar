//! Restore safety: every failure and every interruption leaves the saves exactly as they were.

use super::*;
use crate::saves::archive::{GameRef, Plan, RootIn};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;

/// A made-up game's home: saves in `<home>/.local/share/madeup`, backups in `<home>/backups`.
struct Fx {
    _t: tempfile::TempDir,
    home: PathBuf,
    saves: PathBuf,
    folder: PathBuf,
    journal: PathBuf,
    backup: PathBuf,
}

fn game() -> GameRef {
    GameRef { source: "manual".into(), source_id: "7".into(), name: "Made-up Quest".into() }
}

fn put(p: &Path, b: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

/// Every file and folder under `dir` (links as their target text), for exact before/after.
/// (Without the lock files, which say nothing.)
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn go(d: &Path, base: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.ends_with("data/turn") || p.ends_with("data/turn-files") {
                continue;
            }
            let rel = p.strip_prefix(base).unwrap().to_path_buf();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.file_type().is_symlink() {
                out.insert(rel, format!("link:{}", fs::read_link(&p).unwrap().display()).into_bytes());
            } else if m.is_dir() {
                out.insert(rel.join(""), b"dir".to_vec());
                go(&p, base, out);
            } else {
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    go(dir, dir, &mut out);
    out
}

/// The backup holds the "new" state; the saves are then put back to the "old" state, plus a
/// file the backup doesn't have.
fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let saves = home.join(".local/share/madeup");
    let folder = home.join("backups");
    let journal = home.join("data");
    fs::create_dir_all(&journal).unwrap();
    put(&saves.join("a.sav"), b"NEW slot A");
    put(&saves.join("sub/b.sav"), b"NEW slot B");
    put(&saves.join("c.sav"), b"NEW file C");
    put(&saves.join("deep/new/d.sav"), b"NEW deep D");
    put(&saves.join("same.sav"), b"unchanged");
    let plan = Plan {
        game: game(),
        kind: archive::Kind::Manual,
        created: 1_000,
        roots: vec![RootIn {
            path: saves.clone(),
            portable: "<home>/.local/share/madeup".into(),
            files: ["a.sav", "sub/b.sav", "c.sav", "deep/new/d.sav", "same.sav"].iter().map(PathBuf::from).collect(),
        }],
        skipped: vec![],
    };
    let dir = super::super::store::game_dir(&folder, &game());
    let backup = super::super::store::new_path(&dir, 1_000);
    archive::write(&backup, &plan).unwrap();
    // Now the "old" saves.
    fs::remove_dir_all(&saves).unwrap();
    put(&saves.join("a.sav"), b"old slot A");
    put(&saves.join("sub/b.sav"), b"old slot B");
    put(&saves.join("same.sav"), b"unchanged");
    put(&saves.join("extra.sav"), b"a newer slot the backup doesn't have");
    Fx { _t: t, home, saves, folder, journal, backup }
}

/// Where the first save file's bytes start in a backup (after the note for people, README.txt).
fn data_start(bytes: &[u8]) -> usize {
    let at = (0..bytes.len() - 36)
        .find(|&i| bytes[i..i + 4] == *b"PK\x03\x04" && bytes[i + 30..].starts_with(b"files/"))
        .unwrap();
    let n = u16::from_le_bytes([bytes[at + 26], bytes[at + 27]]) as usize;
    let m = u16::from_le_bytes([bytes[at + 28], bytes[at + 29]]) as usize;
    at + 30 + n + m
}

fn idle() -> Result<(), String> {
    Ok(())
}

fn req<'a>(f: &'a Fx, idle: &'a dyn Fn() -> Result<(), String>) -> Request<'a> {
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

fn undo_backups(f: &Fx) -> Vec<archive::Index> {
    super::super::store::list_game(&f.folder, &game(), &Default::default())
        .into_iter()
        .filter(|b| b.kind == archive::Kind::BeforeRestore)
        .map(|b| archive::verify(&b.path).unwrap())
        .collect()
}

fn no_leftovers(f: &Fx) {
    assert!(!journal_path(&f.journal).exists(), "journal left");
    let stages: Vec<_> =
        snapshot(&f.saves).into_keys().filter(|k| k.to_string_lossy().contains(STAGE_PREFIX)).collect();
    assert!(stages.is_empty(), "staging left: {stages:?}");
}

#[test]
fn restores_and_keeps_an_undo() {
    let f = fx();
    let r = restore(&req(&f, &idle), Faults::default()).unwrap();
    assert_eq!(r.written, 4, "the unchanged file isn't touched");
    assert_eq!(r.left_alone, 1);
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"NEW slot A");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"NEW slot B");
    assert_eq!(fs::read(f.saves.join("deep/new/d.sav")).unwrap(), b"NEW deep D");
    assert_eq!(fs::read(f.saves.join("extra.sav")).unwrap(), b"a newer slot the backup doesn't have");
    // The undo holds what was there.
    let undo = undo_backups(&f);
    assert_eq!(undo.len(), 1);
    assert_eq!(undo[0].files.len(), 3, "the files the backup has too: a, b and the unchanged one");
    assert!(undo[0].files.iter().any(|x| x.rel == "a.sav" && x.size == 10));
    no_leftovers(&f);
    // Restoring the undo brings the old saves back exactly (extra files from the backup stay).
    let before_undo = r.undo.unwrap();
    let f2 = Fx { backup: before_undo, ..f };
    restore(&req(&f2, &idle), Faults::default()).unwrap();
    assert_eq!(fs::read(f2.saves.join("a.sav")).unwrap(), b"old slot A");
    assert_eq!(fs::read(f2.saves.join("c.sav")).unwrap(), b"NEW file C");
}

#[test]
fn keeps_the_files_time() {
    let f = fx();
    let idx = archive::verify(&f.backup).unwrap();
    restore(&req(&f, &idle), Faults::default()).unwrap();
    let rec = idx.files.iter().find(|x| x.rel == "a.sav").unwrap();
    let m = fs::metadata(f.saves.join("a.sav")).unwrap();
    assert_eq!((m.mtime(), m.mtime_nsec() as u32), (rec.mtime, rec.mtime_nsec));
}

#[test]
fn the_same_saves_are_left_alone() {
    let f = fx();
    restore(&req(&f, &idle), Faults::default()).unwrap();
    let before = snapshot(&f.saves);
    let r = restore(&req(&f, &idle), Faults::default()).unwrap();
    assert!(r.same);
    assert_eq!(snapshot(&f.saves), before);
}

#[test]
fn refuses_while_the_game_runs() {
    let f = fx();
    let before = snapshot(&f.home);
    let running = || Err("Close Made-up Quest first.".to_string());
    assert_eq!(
        restore(&req(&f, &running), Faults::default()),
        Err(Error::Running("Close Made-up Quest first.".into()))
    );
    assert_eq!(snapshot(&f.home), before, "not even an undo backup");
}

#[test]
fn a_game_started_during_staging_stops_the_restore() {
    let f = fx();
    let before = snapshot(&f.saves);
    let calls = std::cell::Cell::new(0);
    let second_fails = || {
        calls.set(calls.get() + 1);
        if calls.get() > 1 { Err("It started.".to_string()) } else { Ok(()) }
    };
    assert!(matches!(restore(&req(&f, &second_fails), Faults::default()), Err(Error::Running(_))));
    assert_eq!(snapshot(&f.saves), before);
    no_leftovers(&f);
}

/// Started at any moment while the files are swapped: all are the old ones again.
#[test]
fn a_game_started_during_the_swap_stops_the_restore() {
    let mut stopped = 0;
    for nth in 3.. {
        let f = fx();
        let before = snapshot(&f.saves);
        let calls = std::cell::Cell::new(0);
        let fails = || {
            calls.set(calls.get() + 1);
            if calls.get() == nth { Err("It started.".to_string()) } else { Ok(()) }
        };
        let r = restore(&req(&f, &fails), Faults::default());
        if calls.get() < nth {
            assert!(r.is_ok(), "{r:?}");
            break;
        }
        assert_eq!(r, Err(Error::Running("It started.".into())));
        assert_eq!(snapshot(&f.saves), before, "{nth}");
        no_leftovers(&f);
        stopped += 1;
    }
    assert!(stopped > 1);
}

/// Every failure point: the saves are byte for byte what they were, nothing is left behind.
#[test]
fn any_failure_puts_everything_back() {
    let points = [
        Point::Stage(0),
        Point::Stage(3),
        Point::Aside(0),
        Point::Place(0),
        Point::Aside(1),
        Point::Place(2),
        Point::Place(3),
        Point::Commit,
    ];
    for p in points {
        let f = fx();
        let before = snapshot(&f.saves);
        let e = restore(&req(&f, &idle), Faults { fail: Some(p), crash: None }).unwrap_err();
        match p {
            Point::Stage(_) => assert!(matches!(e, Error::Stage(_)), "{p:?}: {e:?}"),
            _ => assert_eq!(e, Error::Swap(std::io::Error::from_raw_os_error(libc::ENOSPC).to_string(), true), "{p:?}"),
        }
        assert_eq!(snapshot(&f.saves), before, "{p:?}");
        no_leftovers(&f);
        assert!(e.to_string().contains("as they were") || e.to_string().contains("Nothing was changed"), "{e}");
    }
}

/// A power cut at any point: the next start puts the saves back as they were.
#[test]
fn an_interrupted_restore_is_put_back_at_start() {
    let points = [Point::Stage(2), Point::Aside(0), Point::Place(0), Point::Aside(1), Point::Place(3), Point::Commit];
    for p in points {
        let f = fx();
        let before = snapshot(&f.saves);
        assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(p) }).is_err());
        assert!(journal_path(&f.journal).exists(), "{p:?}: the journal says what to undo");
        let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
        assert!(r.settled, "{p:?}");
        assert!(r.unknown.is_empty());
        assert_eq!(snapshot(&f.saves), before, "{p:?}");
        no_leftovers(&f);
        assert!(recover(&f.journal, &|_: &Watched| Ok(())).is_none());
        // And a restore afterwards works.
        restore(&req(&f, &idle), Faults::default()).unwrap();
        assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"NEW slot A");
    }
}

#[test]
fn after_the_game_was_played_nothing_is_put_back() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(3)) }).is_err());
    // The player ran the game outside Lodestar meanwhile and it wrote a.sav anew.
    fs::write(f.saves.join("a.sav"), b"written after").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.played_since && r.settled && !journal_path(&f.journal).exists());
    // The saves stay one set, as the game left them: nothing put back, nothing removed.
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"written after");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"NEW slot B");
    assert_eq!(fs::read(f.saves.join("c.sav")).unwrap(), b"NEW file C");
    // Every original is kept beside its file.
    let kept_a = f.saves.join("a.sav.before-restore");
    let kept_b = f.saves.join("sub/b.sav.before-restore");
    assert_eq!(r.unknown, [kept_a.clone(), kept_b.clone()]);
    assert_eq!(fs::read(&kept_a).unwrap(), b"old slot A");
    assert_eq!(fs::read(&kept_b).unwrap(), b"old slot B");
    assert!(
        r.message().contains("wrote its saves since") && r.message().contains(".before-restore"),
        "{}",
        r.message()
    );
    no_leftovers(&f);
}

#[test]
fn recovery_waits_while_the_game_runs() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) }).is_err());
    let before = snapshot(&f.saves);
    let busy = |w: &Watched| -> Result<(), String> {
        assert_eq!(w.roots, std::slice::from_ref(&f.saves));
        Err("Made-up Quest runs".into())
    };
    let r = recover(&f.journal, &busy).unwrap();
    assert!(r.held.is_some() && !r.settled);
    assert_eq!(snapshot(&f.saves), before, "nothing touched while it runs");
    assert!(journal_path(&f.journal).exists());
    // A restore meanwhile is refused.
    let busy_idle = || Err("Made-up Quest runs".to_string());
    assert!(matches!(restore(&req(&f, &busy_idle), Faults::default()), Err(Error::Pending(_))));
    assert!(recover(&f.journal, &|_: &Watched| Ok(())).unwrap().settled);
}

#[test]
fn a_journal_from_another_computer_or_unreadable_is_set_aside() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) }).is_err());
    let before = snapshot(&f.saves);
    let mut j: Journal = serde_json::from_slice(&fs::read(journal_path(&f.journal)).unwrap()).unwrap();
    j.machine = "another-computer".into();
    write_journal(&f.journal, &j).unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.other_computer && r.settled);
    assert_eq!(snapshot(&f.saves), before);
    assert!(!journal_path(&f.journal).exists());
    // Unreadable: set aside too, and restores go on.
    fs::write(journal_path(&f.journal), b"{ not json").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.broken && r.settled);
    let kept: Vec<_> = fs::read_dir(&f.journal).unwrap().flatten().map(|e| e.file_name()).collect();
    let kept: Vec<_> = kept.into_iter().filter(|n| n != "turn" && n != "turn-files").collect();
    assert_eq!(kept.len(), 2, "both set aside, never removed: {kept:?}");
    assert!(recover(&f.journal, &|_: &Watched| Ok(())).is_none());
}

/// A start waited for long and went ahead: nothing is replaced then, also not by a restore that was cut off. Once files
/// are being replaced, nothing goes ahead.
#[test]
fn nothing_is_replaced_once_a_start_went_ahead() {
    let f = fx();
    let before = snapshot(&f.home);
    // (While the restore got ready, right after it looked for the last time.)
    for ended in [true, false] {
        let (looks, ahead) = (std::cell::Cell::new(0), std::cell::RefCell::new(None));
        let look = || {
            looks.set(looks.get() + 1);
            assert!(looks.get() <= 2, "no file was replaced");
            if looks.get() == 2 {
                let game = turn::going_ahead(&f.journal).expect("nothing is replaced yet");
                // (It may have been played and closed by now.)
                *ahead.borrow_mut() = (!ended).then_some(game);
            }
            Ok(())
        };
        let r = restore(&req(&f, &look), Faults::default());
        assert!(matches!(&r, Err(Error::Running(why)) if why == turn::TOO_LONG), "{r:?}");
        assert_eq!(snapshot(&f.home), before);
    }
    // One that begins while that game runs.
    let ahead = turn::going_ahead(&f.journal).unwrap();
    let r = restore(&req(&f, &|| panic!("refused at once")), Faults::default());
    assert!(matches!(r, Err(Error::Running(_))));
    drop(ahead);
    // One that was cut off.
    let looks = std::cell::Cell::new(0);
    let look = || {
        looks.set(looks.get() + 1);
        // (The first two are before it replaces anything.)
        assert!(looks.get() <= 2 || turn::going_ahead(&f.journal).is_none(), "not while files are replaced");
        Ok(())
    };
    assert!(restore(&req(&f, &look), Faults { fail: None, crash: Some(Point::Place(1)) }).is_err());
    assert!(looks.get() > 2);
    let half = snapshot(&f.saves);
    let ahead = turn::going_ahead(&f.journal).unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.held.is_some() && !r.settled);
    assert_eq!(snapshot(&f.saves), half);
    drop(ahead);
    assert!(recover(&f.journal, &|_: &Watched| Ok(())).unwrap().settled);
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"old slot A");
}

/// A save written after the undo backup (by something the running check missed) is never
/// lost: the swap finds it isn't the file the undo backup holds, and stops.
#[test]
fn a_save_written_during_the_restore_stops_it() {
    let f = fx();
    let calls = std::cell::Cell::new(0);
    let idle = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
            // Right before the swap.
            fs::write(f.saves.join("sub/b.sav"), b"written meanwhile").unwrap();
        }
        Ok(())
    };
    let r = restore(&req(&f, &idle), Faults::default());
    assert!(matches!(r, Err(Error::Swap(_, true))), "{r:?}");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"written meanwhile");
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"old slot A");
    assert!(!f.saves.join("c.sav").exists());
    no_leftovers(&f);
    // A folder put where a save was: moved back, never removed.
    let f = fx();
    let calls = std::cell::Cell::new(0);
    let idle = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
            fs::remove_file(f.saves.join("a.sav")).unwrap();
            put(&f.saves.join("a.sav/inside.txt"), b"mine");
        }
        Ok(())
    };
    assert!(matches!(restore(&req(&f, &idle), Faults::default()), Err(Error::Swap(_, true))));
    assert_eq!(fs::read(f.saves.join("a.sav/inside.txt")).unwrap(), b"mine");
    no_leftovers(&f);
}

/// The undo of the saves the player had is never removed, however many restores follow.
#[test]
fn the_saves_you_had_stay_after_many_restores() {
    let f = fx();
    let had = snapshot(&f.saves);
    let limits = super::super::store::Limits {
        keep: super::super::rules::Keep::Last(1),
        per_game: Some(1),
        total: Some(1),
        ..Default::default()
    };
    for now in [2_000, 3_000, 4_000, 5_000] {
        let mut r = req(&f, &idle);
        r.now = now;
        let done = restore(&r, Faults::default()).unwrap();
        assert_eq!(done.same, now > 2_000);
        if done.same {
            assert_eq!(done.undo, None, "a restore that changes nothing keeps no undo");
        }
        super::super::store::enforce(&f.folder, None, &limits, done.undo.as_slice(), 9_000);
    }
    let undo = undo_backups(&f);
    assert_eq!(undo.len(), 1);
    assert!(
        undo[0]
            .files
            .iter()
            .any(|x| x.rel == "a.sav" && x.sha256 == archive::hex(&Sha256::digest(&had[Path::new("a.sav")])))
    );
    // The saves become what they were again (the player went back in the game); restoring once
    // more finds the same saves in the earlier undo and keeps no second copy.
    let first = super::super::store::list_game(&f.folder, &game(), &Default::default())
        .into_iter()
        .find(|b| b.kind == archive::Kind::BeforeRestore)
        .unwrap()
        .path;
    fs::write(f.saves.join("a.sav"), b"old slot A").unwrap();
    fs::write(f.saves.join("sub/b.sav"), b"old slot B").unwrap();
    fs::remove_file(f.saves.join("c.sav")).unwrap();
    fs::remove_file(f.saves.join("deep/new/d.sav")).unwrap();
    let mut again = req(&f, &idle);
    again.now = 7_000;
    let r = restore(&again, Faults::default()).unwrap();
    assert_eq!(undo_backups(&f).len(), 1, "the same saves aren't kept twice");
    assert_eq!(r.undo.as_deref(), Some(first.as_path()));
}

#[test]
fn only_this_games_backup_and_folders() {
    let f = fx();
    let before = snapshot(&f.home);
    let mut other = req(&f, &idle);
    other.game = GameRef { source_id: "8".into(), name: "Another".into(), ..game() };
    assert_eq!(restore(&other, Faults::default()), Err(Error::OtherGame("Made-up Quest".into())));
    assert_eq!(snapshot(&f.home), before);
    // The same game added to the library again (another id): its earlier backup is its own, and
    // the saves it replaces are kept with its backups now.
    other.also = vec![game().key()];
    restore(&other, Faults::default()).unwrap();
    let kept = super::super::store::list_game(&f.folder, &other.game, &Default::default());
    assert_eq!(kept.iter().map(|b| b.kind).collect::<Vec<_>>(), [archive::Kind::BeforeRestore]);
    let f = fx();
    let before = snapshot(&f.home);
    let not_its = |_: &Path| false;
    let mut r = req(&f, &idle);
    r.fits = &not_its;
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    assert_eq!(snapshot(&f.home), before);
}

/// Inside a Wine prefix a name is found whatever its case, as the game sees it.
#[test]
fn names_in_a_prefix_ignore_case() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let saves = home.join("pfx/drive_c/users/steamuser/Documents/My Games/MadeUp");
    let folder = home.join("backups");
    let journal = home.join("data");
    fs::create_dir_all(&journal).unwrap();
    put(&saves.join("Save1.sav"), b"from the backup");
    let plan = Plan {
        game: game(),
        kind: archive::Kind::Manual,
        created: 1_000,
        roots: vec![RootIn { path: saves.clone(), portable: String::new(), files: vec!["Save1.sav".into()] }],
        skipped: vec![],
    };
    let backup = super::super::store::new_path(&super::super::store::game_dir(&folder, &game()), 1_000);
    archive::write(&backup, &plan).unwrap();
    // The game now has it in other capitals, its folder too.
    fs::remove_dir_all(home.join("pfx/drive_c/users/steamuser/Documents/My Games")).unwrap();
    put(&home.join("pfx/drive_c/users/steamuser/Documents/my games/MADEUP/save1.sav"), b"current");
    let f = Fx { _t: t, home: home.clone(), saves: saves.clone(), folder, journal, backup };
    let r = restore(&req(&f, &idle), Faults::default()).unwrap();
    assert_eq!(r.written, 1);
    let there = home.join("pfx/drive_c/users/steamuser/Documents/my games/MADEUP");
    assert_eq!(fs::read(there.join("save1.sav")).unwrap(), b"from the backup");
    assert_eq!(fs::read_dir(&there).unwrap().count(), 1, "no second file in other capitals");
    assert!(!home.join("pfx/drive_c/users/steamuser/Documents/My Games").exists());
    // Two that differ only in capitals: refused.
    put(&there.join("SAVE1.SAV"), b"another");
    let before = snapshot(&home.join("pfx"));
    assert!(matches!(restore(&req(&f, &idle), Faults::default()), Err(Error::Ambiguous(_))));
    assert_eq!(snapshot(&home.join("pfx")), before);
}

#[test]
fn a_finished_restore_only_tidies() {
    let f = fx();
    restore(&req(&f, &idle), Faults::default()).unwrap();
    let after = snapshot(&f.saves);
    let stage = f.saves.join(format!("{STAGE_PREFIX}1-1"));
    put(&stage.join("0.old"), b"old");
    let j = Journal {
        whole: None,
        sets: vec![],
        same: vec![],
        had: vec![],
        windows: false,
        game: "Made-up Quest".into(),
        machine: machine_id(),
        backup: f.backup.clone(),
        state: State::Committed,
        stages: vec![stage.clone()],
        created: vec![],
        entries: vec![Entry {
            dest: f.saves.join("a.sav"),
            staged: stage.join("0"),
            aside: stage.join("0.old"),
            new_sha: String::new(),
            old_sha: Some(archive::hex(&Sha256::digest(b"old"))),
            had_original: true,
            over: false,
            played: false,
        }],
        watch_dirs: vec![],
        watch_names: vec![],
        roots: vec![],
        watch: vec![],
        steam_appid: None,
    };
    write_journal(&f.journal, &j).unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.was_done && r.settled);
    assert_eq!(snapshot(&f.saves), after);
}

#[test]
fn never_through_a_link() {
    let f = fx();
    let outside = f.home.join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    // `sub` becomes a link to a folder outside the save folder.
    fs::remove_dir_all(f.saves.join("sub")).unwrap();
    std::os::unix::fs::symlink(&outside, f.saves.join("sub")).unwrap();
    let before = snapshot(&f.home);
    assert_eq!(restore(&req(&f, &idle), Faults::default()), Err(Error::Link(f.saves.join("sub"))));
    assert_eq!(snapshot(&f.home), before);
    // A link as the save file itself.
    let g = fx();
    fs::remove_file(g.saves.join("a.sav")).unwrap();
    std::os::unix::fs::symlink(g.home.join(".bashrc"), g.saves.join("a.sav")).unwrap();
    assert_eq!(restore(&req(&g, &idle), Faults::default()), Err(Error::Link(g.saves.join("a.sav"))));
    // The save folder itself a link.
    let h = fx();
    let real = h.home.join("real");
    fs::rename(&h.saves, &real).unwrap();
    std::os::unix::fs::symlink(&real, &h.saves).unwrap();
    assert!(matches!(restore(&req(&h, &idle), Faults::default()), Err(Error::Link(_))));
}

/// … and the folders after the one left out are restored from their own files in the zip.
#[test]
fn a_folder_after_one_through_a_link_restores_its_own_files() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let user = home.join("pfx/drive_c/users/steamuser");
    let (real, other) = (user.join("Documents/MadeUp"), user.join("Saved Games/MadeUp"));
    put(&real.join("slot.sav"), b"NEW slot");
    put(&other.join("slot.sav"), b"NEW, other");
    put(&other.join("only.sav"), b"NEW, only there");
    std::os::unix::fs::symlink("./Documents", user.join("My Documents")).unwrap();
    let root = |path: &Path, files: &[&str]| RootIn {
        path: path.to_path_buf(),
        portable: String::new(),
        files: files.iter().map(PathBuf::from).collect(),
    };
    let plan = Plan {
        game: game(),
        kind: archive::Kind::Manual,
        created: 1_000,
        roots: vec![
            root(&real, &["slot.sav"]),
            root(&user.join("My Documents/MadeUp"), &["slot.sav"]),
            root(&other, &["only.sav", "slot.sav"]),
        ],
        skipped: vec![],
    };
    let folder = home.join("backups");
    let backup = super::super::store::new_path(&super::super::store::game_dir(&folder, &game()), 1_000);
    archive::write(&backup, &plan).unwrap();
    for f in [real.join("slot.sav"), other.join("slot.sav"), other.join("only.sav")] {
        put(&f, b"old");
    }
    let journal = home.join("data");
    fs::create_dir_all(&journal).unwrap();
    let f = Fx { _t: t, home: home.clone(), saves: real.clone(), folder, journal, backup };
    assert_eq!(restore(&req(&f, &idle), Faults::default()).unwrap().written, 3);
    let now = [real.join("slot.sav"), other.join("slot.sav"), other.join("only.sav")].map(|p| fs::read(p).unwrap());
    assert_eq!(now, [b"NEW slot".to_vec(), b"NEW, other".to_vec(), b"NEW, only there".to_vec()]);
}

/// A backup from 0.18.19 / 0.18.20 that holds a Proton save folder twice (once through the
/// `My Documents` link) restores, once, through the real folder.
#[test]
fn an_earlier_backup_with_a_folder_twice_through_a_link_restores_once() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let user = home.join("pfx/drive_c/users/steamuser");
    let real = user.join("Documents/My Games/MadeUp");
    put(&real.join("slot.sav"), b"NEW slot");
    put(&real.join("cfg/x.ini"), b"NEW cfg");
    std::os::unix::fs::symlink("./Documents", user.join("My Documents")).unwrap();
    let twin = user.join("My Documents/My Games/MadeUp");
    let files: Vec<PathBuf> = ["slot.sav", "cfg/x.ini"].iter().map(PathBuf::from).collect();
    let plan = Plan {
        game: game(),
        kind: archive::Kind::Manual,
        created: 1_000,
        roots: vec![
            RootIn { path: real.clone(), portable: String::new(), files: files.clone() },
            RootIn { path: twin.clone(), portable: String::new(), files },
        ],
        skipped: vec![],
    };
    let folder = home.join("backups");
    let backup = super::super::store::new_path(&super::super::store::game_dir(&folder, &game()), 1_000);
    archive::write(&backup, &plan).unwrap();
    put(&real.join("slot.sav"), b"old slot");
    let journal = home.join("data");
    fs::create_dir_all(&journal).unwrap();
    let f = Fx { _t: t, home: home.clone(), saves: real.clone(), folder, journal, backup };
    let r = restore(&req(&f, &idle), Faults::default()).unwrap();
    assert_eq!(r.written, 1);
    assert_eq!(fs::read(real.join("slot.sav")).unwrap(), b"NEW slot");
    let undo = undo_backups(&f);
    assert_eq!(undo[0].roots.len(), 1, "the undo holds the real folder only");
    assert_eq!(undo[0].roots[0].path, real.to_string_lossy());
    assert!(fs::symlink_metadata(user.join("My Documents")).unwrap().file_type().is_symlink(), "the link stays");
    no_leftovers(&f);

    // A folder through a link that isn't the same files as the real one is still refused.
    let plan2 = Plan {
        roots: vec![
            RootIn { path: real.clone(), portable: String::new(), files: vec![PathBuf::from("slot.sav")] },
            RootIn { path: twin.clone(), portable: String::new(), files: vec![PathBuf::from("cfg/x.ini")] },
        ],
        created: 3_000,
        ..plan
    };
    let b2 = super::super::store::new_path(&super::super::store::game_dir(&f.folder, &game()), 3_000);
    archive::write(&b2, &plan2).unwrap();
    let f2 = Fx { backup: b2, ..f };
    let before = snapshot(&home.join("pfx"));
    assert!(matches!(restore(&req(&f2, &idle), Faults::default()), Err(Error::Link(_))));
    assert_eq!(snapshot(&home.join("pfx")), before);
}

#[test]
fn a_folder_where_a_file_goes_is_refused() {
    let f = fx();
    fs::remove_file(f.saves.join("a.sav")).unwrap();
    fs::create_dir_all(f.saves.join("a.sav/inner")).unwrap();
    let before = snapshot(&f.home);
    assert_eq!(restore(&req(&f, &idle), Faults::default()), Err(Error::NotAFile(f.saves.join("a.sav"))));
    assert_eq!(snapshot(&f.home), before);
}

/// A save folder others share (the home folder, `.config`): restored file by file, each file one
/// of the game's; nothing else there is counted or touched.
#[test]
fn a_shared_save_folder_takes_only_the_games_files() {
    let f = fx();
    let before = snapshot(&f.home);
    let mut r = req(&f, &idle);
    r.allowed = vec![f.saves.clone()];
    // Not a shared one: the whole allowed folder itself is refused.
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    let shared = |p: &Path| p == f.saves;
    r.shared = &shared;
    // One file that isn't the game's: refused, nothing written.
    let all_but_c = |p: &Path| !p.ends_with("c.sav");
    r.fits_file = &all_but_c;
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    assert_eq!(snapshot(&f.home), before);
    // Each the game's: restored, and the other file there isn't counted as left alone.
    let every = |_: &Path| true;
    r.fits_file = &every;
    let done = restore(&r, Faults::default()).unwrap();
    assert_eq!(done.left_alone, 0);
    assert_eq!(fs::read(f.saves.join("c.sav")).unwrap(), b"NEW file C");
    assert_eq!(fs::read(f.saves.join("extra.sav")).unwrap(), b"a newer slot the backup doesn't have");
}

#[test]
fn only_inside_the_games_folders() {
    let f = fx();
    let mut r = req(&f, &idle);
    r.allowed = vec![f.home.join("Games")];
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    // A save folder that is one of the folders allowed is too broad (a library, a prefix)…
    r.allowed = vec![f.saves.clone()];
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    // … unless it is one of the game's own folders (its saves right in its install folder, on a
    // games drive outside home).
    r.exact = vec![f.saves.clone()];
    assert!(restore(&r, Faults::default()).is_ok());
    let mut r = req(&f, &idle);
    r.never.push(f.home.join(".local"));
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.clone())));
    // A save folder that holds one of Lodestar's (`~/.config` for a game's single file there):
    // restored, as long as no file goes into Lodestar's.
    let before = snapshot(&f.home);
    let mut r = req(&f, &idle);
    r.never.push(f.saves.join("sub"));
    assert_eq!(restore(&r, Faults::default()), Err(Error::NotAllowed(f.saves.join("sub/b.sav"))));
    assert_eq!(snapshot(&f.home), before);
    let mut r = req(&f, &idle);
    r.never.push(f.saves.join("lodestar"));
    assert!(restore(&r, Faults::default()).is_ok());
}

#[test]
fn a_damaged_or_tampered_backup_is_refused() {
    let f = fx();
    let before = snapshot(&f.home);
    let mut bytes = fs::read(&f.backup).unwrap();
    let at = data_start(&bytes) + 1;
    bytes[at] ^= 0x55;
    fs::write(&f.backup, &bytes).unwrap();
    assert!(matches!(restore(&req(&f, &idle), Faults::default()), Err(Error::Unreadable(_))));
    let after = snapshot(&f.home);
    assert_eq!(after.len(), before.len());
    // An index whose path climbs out of the save folder.
    let g = fx();
    let evil = g.folder.join("evil.zip");
    let file = fs::File::create(&evil).unwrap();
    let mut z = zip::ZipWriter::new(file);
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("files/0/../../.bashrc", o).unwrap();
    z.write_all(b"evil").unwrap();
    let idx = Index {
        format: 1,
        game: game(),
        roots: vec![archive::RootRec { path: g.saves.to_string_lossy().into(), ..Default::default() }],
        files: vec![archive::FileRec {
            root: 0,
            rel: "../../.bashrc".into(),
            size: 4,
            sha256: archive::hex(&Sha256::digest(b"evil")),
            ..Default::default()
        }],
        ..Default::default()
    };
    z.start_file(archive::INDEX_NAME, o).unwrap();
    z.write_all(&serde_json::to_vec(&idx).unwrap()).unwrap();
    z.finish().unwrap();
    let mut r = req(&g, &idle);
    r.backup = &evil;
    assert!(matches!(restore(&r, Faults::default()), Err(Error::Unreadable(_))));
    assert!(!g.home.join(".bashrc").exists() && !g.saves.parent().unwrap().parent().unwrap().join(".bashrc").exists());
}

#[test]
fn a_newer_format_is_not_restored() {
    let f = fx();
    let mut idx = archive::verify(&f.backup).unwrap();
    idx.format = archive::FORMAT + 1;
    // Rewrite the zip with the newer index.
    let mut r = Reader::open(&f.backup).unwrap();
    let newer = f.folder.join("newer.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&newer).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for rec in &idx.files {
        let mut b = vec![];
        r.extract(rec, &mut b).unwrap();
        z.start_file(archive::entry_name(rec), o).unwrap();
        z.write_all(&b).unwrap();
    }
    z.start_file(archive::INDEX_NAME, o).unwrap();
    z.write_all(&serde_json::to_vec(&idx).unwrap()).unwrap();
    z.finish().unwrap();
    let mut q = req(&f, &idle);
    q.backup = &newer;
    assert_eq!(restore(&q, Faults::default()), Err(Error::Newer));
}

#[test]
fn a_missing_save_folder_is_made_and_unmade() {
    let f = fx();
    fs::remove_dir_all(&f.saves).unwrap();
    let before = snapshot(&f.home);
    let e = restore(&req(&f, &idle), Faults { fail: Some(Point::Place(2)), crash: None }).unwrap_err();
    assert!(matches!(e, Error::Swap(_, true)));
    assert_eq!(snapshot(&f.home), before, "folders it made are gone again");
    let r = restore(&req(&f, &idle), Faults::default()).unwrap();
    assert!(r.undo.is_none(), "nothing was there to keep");
    assert_eq!(fs::read(f.saves.join("deep/new/d.sav")).unwrap(), b"NEW deep D");
}

#[test]
fn free_space_is_read_from_the_nearest_folder() {
    assert!(free_space(Path::new("/")).is_some());
    assert!(free_space(Path::new("/no/such/folder/at/all")).is_some(), "the nearest existing folder");
}

/// An undo is only reused when it reads back whole: a damaged earlier one never stands in for
/// the copy just made.
#[test]
fn a_damaged_earlier_undo_is_never_reused() {
    let f = fx();
    let r1 = restore(&req(&f, &idle), Faults::default()).unwrap();
    let u1 = r1.undo.unwrap();
    // The saves become what they were; U1 then gets damaged (its index still reads).
    fs::write(f.saves.join("a.sav"), b"old slot A").unwrap();
    fs::write(f.saves.join("sub/b.sav"), b"old slot B").unwrap();
    fs::remove_file(f.saves.join("c.sav")).unwrap();
    fs::remove_file(f.saves.join("deep/new/d.sav")).unwrap();
    let mut bytes = fs::read(&u1).unwrap();
    let at = data_start(&bytes);
    for b in &mut bytes[at..at + 4] {
        *b ^= 0xff;
    }
    fs::write(&u1, &bytes).unwrap();
    assert!(archive::read_index(&u1).is_ok() && archive::verify(&u1).is_err());
    let mut again = req(&f, &idle);
    again.now = 3_000;
    let r = restore(&again, Faults::default()).unwrap();
    let undo = r.undo.unwrap();
    assert_ne!(undo, u1);
    let held = archive::verify(&undo).unwrap();
    assert!(held.files.iter().any(|x| x.rel == "a.sav" && x.sha256 == archive::hex(&Sha256::digest(b"old slot A"))));
}

/// Something else in the save folders written after a cut-off restore (the game on a new slot,
/// Steam, a sync tool) never leaves a half-restored set: none of the restore's own files was
/// written, so they all go back as they were, and the other file stays as written.
#[test]
fn other_files_written_since_never_leave_a_half_restored_set() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) }).is_err());
    fs::write(f.saves.join("extra.sav"), b"written by the game since").unwrap();
    fs::write(f.saves.join("slot9.sav"), b"a new slot").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(!r.played_since && r.settled, "{r:?}");
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"old slot A");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"old slot B");
    assert!(!f.saves.join("c.sav").exists());
    assert_eq!(fs::read(f.saves.join("extra.sav")).unwrap(), b"written by the game since");
    assert_eq!(fs::read(f.saves.join("slot9.sav")).unwrap(), b"a new slot");
    no_leftovers(&f);
}

/// The game writing one of the restore's own files since: played, so nothing is put back and
/// the earlier version is kept beside it.
#[test]
fn a_restored_file_written_since_counts_as_play() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    fs::write(f.saves.join("c.sav"), b"written by the game since").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.played_since && r.settled, "{r:?}");
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"NEW slot A");
    assert_eq!(fs::read(f.saves.join("a.sav.before-restore")).unwrap(), b"old slot A");
    no_leftovers(&f);
}

/// A restore never settles an interrupted one itself: that waits for `recover` and its own
/// running check.
#[test]
fn a_restore_waits_for_an_interrupted_one() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    let before = snapshot(&f.saves);
    assert!(matches!(restore(&req(&f, &idle), Faults::default()), Err(Error::Pending(_))));
    assert_eq!(snapshot(&f.saves), before);
    assert!(recover(&f.journal, &|_: &Watched| Ok(())).unwrap().settled);
    restore(&req(&f, &idle), Faults::default()).unwrap();
}

/// A restore that fails with the saves as they were keeps no undo backup.
#[test]
fn a_failed_restore_keeps_no_extra_undo() {
    let f = fx();
    let r = restore(&req(&f, &idle), Faults { fail: Some(Point::Place(1)), crash: None });
    assert!(matches!(r, Err(Error::Swap(_, true))), "{r:?}");
    assert!(undo_backups(&f).is_empty());
    // Cut off half-way, the undo stays (the saves are only in it until recovery).
    let r = restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) });
    assert!(matches!(r, Err(Error::Swap(_, false))), "{r:?}");
    assert_eq!(undo_backups(&f).len(), 1);
}

/// A file time ahead of the clock (a backup or a sync from a computer whose clock was ahead) is
/// never taken for play: cut off half-way with nothing played, everything goes back.
#[test]
fn file_times_ahead_never_count_as_play() {
    let f = fx();
    let ahead = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    let extra = fs::OpenOptions::new().write(true).open(f.saves.join("extra.sav")).unwrap();
    extra.set_times(fs::FileTimes::new().set_modified(ahead)).unwrap();
    drop(extra);
    let before = snapshot(&f.saves);
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) }).is_err());
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(!r.played_since && r.settled, "{r:?}");
    assert_eq!(snapshot(&f.saves), before);
}

/// A save folder removed after an interrupted restore is made again to put its file back; the
/// journal never blocks restores for good.
#[test]
fn a_removed_folder_is_made_again_on_recovery() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    fs::remove_dir_all(f.saves.join("sub")).unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.settled, "{r:?}");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"old slot B");
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"old slot A");
    no_leftovers(&f);
}

/// A restore that had to keep a changed file beside its place keeps its undo backup too, and
/// says so.
#[test]
fn a_failed_restore_that_kept_a_file_keeps_its_undo() {
    let f = fx();
    let calls = std::cell::Cell::new(0);
    let idle = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
            // Right before the swap: a placed file's staged copy and a later file both change.
            let stage = f.saves.join(format!("{STAGE_PREFIX}{}-2000", std::process::id()));
            fs::write(stage.join("0"), b"a: written after it was placed").unwrap();
            fs::write(f.saves.join("c.sav"), b"c: appeared meanwhile").unwrap();
        }
        Ok(())
    };
    let r = restore(&req(&f, &idle), Faults::default());
    assert!(r.is_err(), "{r:?}");
    let a = fs::read(f.saves.join("a.sav")).unwrap();
    if a != b"old slot A" {
        assert_eq!(fs::read(f.saves.join("a.sav.before-restore")).unwrap(), b"old slot A");
        assert_eq!(undo_backups(&f).len(), 1, "the undo stays");
        assert!(r.unwrap_err().to_string().contains(".before-restore"));
    }
    assert_eq!(fs::read(f.saves.join("c.sav")).unwrap(), b"c: appeared meanwhile");
}

/// A save file with a second name (a hard link) changes its inode time when the restore moves
/// it; that is never taken for play.
#[test]
fn a_hard_linked_save_never_counts_as_play() {
    let f = fx();
    fs::hard_link(f.saves.join("a.sav"), f.saves.join("a-link.sav")).unwrap();
    let before = snapshot(&f.saves);
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Place(2)) }).is_err());
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(!r.played_since && r.settled, "{r:?}");
    assert_eq!(snapshot(&f.saves), before);
}

/// After play, a save folder the game removed is made again for the original kept aside; the
/// journal never blocks restores for good.
#[test]
fn after_play_a_removed_folder_never_blocks_restores() {
    let f = fx();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    fs::remove_dir_all(f.saves.join("sub")).unwrap();
    fs::write(f.saves.join("c.sav"), b"written by the game since").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.played_since && r.settled, "{r:?}");
    assert_eq!(fs::read(f.saves.join("sub/b.sav")).unwrap(), b"old slot B");
    restore(&req(&f, &idle), Faults::default()).unwrap();
}

/// A folder turned into a link after an interrupted restore is never followed: nothing lands
/// in (or is moved out of) the link's target, the original is kept in the save folder itself,
/// and the restore settles.
#[test]
fn putting_back_never_follows_a_link_made_since() {
    let f = fx();
    let elsewhere = f.home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    assert!(restore(&req(&f, &idle), Faults { fail: None, crash: Some(Point::Commit) }).is_err());
    fs::remove_dir_all(f.saves.join("sub")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, f.saves.join("sub")).unwrap();
    fs::write(elsewhere.join("b.sav"), b"NEW slot B").unwrap();
    let r = recover(&f.journal, &|_: &Watched| Ok(())).unwrap();
    assert!(r.settled, "{r:?}");
    let there: Vec<_> = fs::read_dir(&elsewhere).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(there, vec![std::ffi::OsString::from("b.sav")], "nothing through the link");
    assert_eq!(fs::read(elsewhere.join("b.sav")).unwrap(), b"NEW slot B");
    assert_eq!(fs::read(f.saves.join("sub_b.sav.before-restore")).unwrap(), b"old slot B");
    assert!(r.message().contains(".before-restore"), "{}", r.message());
}

/// Stopped at any point while putting saves in another place than they were backed up from: they are
/// put back as they were there, and the old place is never touched.
#[test]
fn an_interrupted_restore_to_another_place_is_put_back_there() {
    let points = [Point::Stage(1), Point::Aside(0), Point::Place(0), Point::Place(2), Point::Commit];
    for crash in points {
        let f = fx();
        let new = f.home.join("elsewhere/madeup");
        put(&new.join("a.sav"), b"slot A in the new place");
        let (old_before, new_before) = (snapshot(&f.saves), snapshot(&f.home.join("elsewhere")));
        let place = |i: &Index| {
            let mut roots = i.roots.clone();
            roots[0].path = new.to_string_lossy().into_owned();
            Ok(Placed { roots, left: vec![] })
        };
        let mut r = req(&f, &idle);
        r.place = &place;
        assert!(restore(&r, Faults { crash: Some(crash), fail: None }).is_err(), "{crash:?}");
        assert!(journal_path(&f.journal).exists(), "{crash:?}");
        let done = recover(&f.journal, &|w| {
            assert_eq!(w.roots, std::slice::from_ref(&new), "what may write the new place is watched");
            Ok(())
        });
        assert!(done.is_some_and(|d| d.settled), "{crash:?}");
        assert_eq!(snapshot(&f.home.join("elsewhere")), new_before, "{crash:?}");
        assert_eq!(snapshot(&f.saves), old_before, "{crash:?}");
        // Then it goes through, and says where.
        let done = restore(&r, Faults::default()).unwrap();
        assert_eq!(done.moved, [(f.saves.clone(), new.clone())]);
        assert_eq!(fs::read(new.join("a.sav")).unwrap(), b"NEW slot A");
        assert_eq!(snapshot(&f.saves), old_before, "{crash:?}");
        let undo = undo_backups(&f);
        assert_eq!(undo.last().unwrap().roots[0].path, new.to_string_lossy(), "the undo is of the new place");
    }
}

/// The new place goes through the same checks as any: the folders allowed, no links.
#[test]
fn a_new_place_is_checked_like_any() {
    let f = fx();
    let before = snapshot(&f.home);
    let outside = f._t.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, f.home.join("link")).unwrap();
    let mut with = snapshot(&f.home);
    for (to, want) in [
        (outside.join("x"), Error::NotAllowed(outside.join("x"))),
        (f.folder.join("x"), Error::NotAllowed(f.folder.join("x"))),
        (f.home.join("a/../../x"), Error::NotAllowed(f.home.join("a/../../x"))),
        (f.home.join("link/x"), Error::Link(f.home.join("link"))),
    ] {
        let place = |i: &Index| {
            let mut roots = i.roots.clone();
            roots[0].path = to.to_string_lossy().into_owned();
            Ok(Placed { roots, left: vec![] })
        };
        let mut r = req(&f, &idle);
        r.place = &place;
        assert_eq!(restore(&r, Faults::default()), Err(want));
    }
    with.remove(Path::new("link"));
    let mut after = snapshot(&f.home);
    after.remove(Path::new("link"));
    assert_eq!((&with, after), (&before, before.clone()));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn an_unfinished_restore_is_known_by_the_folder_it_puts_saves_in() {
    let t = tempfile::tempdir().unwrap();
    let j = Journal {
        game: "Made-up Valley".into(),
        machine: String::new(),
        backup: "/b.zip".into(),
        state: State::Swapping,
        stages: vec![],
        created: vec![],
        entries: vec![],
        watch_dirs: vec![],
        watch_names: vec![],
        roots: vec!["/games/valley/drive_c/saves".into()],
        watch: vec![],
        steam_appid: None,
        whole: None,
        sets: vec![],
        same: vec![],
        had: vec![],
        windows: false,
    };
    let is = |folder: &str| unfinished_in(t.path(), Path::new(folder));
    assert!(!is("/games/valley"));
    std::fs::write(waiting_path(t.path(), 3), serde_json::to_vec(&j).unwrap()).unwrap();
    assert!(is("/games/valley") && !is("/games/val") && !is("/games/other"));
    std::fs::write(journal_path(t.path()), "cut o").unwrap();
    assert!(is("/games/other"), "nobody knows whose it is");
}

/// A folder that goes back whole, in one that others share: what else is in it goes with the restore, and its
/// folders once they are empty. Cut off or failing anywhere, all of it is there again.
#[test]
fn the_rest_of_a_whole_folder_goes_or_nothing_does() {
    let rest = |f: &Fx| Rest {
        card: Some(f.saves.clone()),
        files: ["extra.sav", "more/x/one", "more/two", "a.sav"].iter().map(|p| f.saves.join(p)).collect(),
        folders: ["more", "more/x", "more/none", "kept"].iter().map(|p| f.saves.join(p)).collect(),
        ..Default::default()
    };
    let setup = || {
        let f = fx();
        put(&f.saves.join("more/x/one"), b"1");
        put(&f.saves.join("more/two"), b"2");
        put(&f.saves.join("kept/other"), b"not named");
        fs::create_dir_all(f.saves.join("more/none")).unwrap();
        f
    };
    let f = setup();
    let rest_of = rest(&f);
    let whole = |f: &Fx, rest: &Rest, faults| {
        restore(&Request { rest: Some(rest), shared: &|_| true, fits_file: &|_| true, ..req(f, &idle) }, faults)
    };
    let r = whole(&f, &rest_of, Faults::default()).unwrap();
    assert_eq!(r.put_away, 3, "a file the backup has is restored, not put away");
    assert_eq!(fs::read(f.saves.join("a.sav")).unwrap(), b"NEW slot A");
    assert!(!f.saves.join("more").exists() && !f.saves.join("extra.sav").exists());
    assert!(f.saves.join("kept/other").exists());
    no_leftovers(&f);
    let undo = undo_backups(&f).remove(0);
    assert!(["extra.sav", "more/x/one", "more/two"].iter().all(|n| undo.files.iter().any(|x| x.rel == *n)));
    // Four files change and three go.
    let points = (0..7).flat_map(|n| [Point::Aside(n), Point::Place(n)]).chain([Point::Commit]);
    for p in points {
        for crash in [false, true] {
            let f = setup();
            let before = snapshot(&f.saves);
            let (fail, crash) = if crash { (None, Some(p)) } else { (Some(p), None) };
            let got = whole(&f, &rest(&f), Faults { fail, crash });
            // (A file that is new isn't put aside first.)
            if got.is_ok() {
                assert!(matches!(p, Point::Aside(_)), "{p:?}");
                continue;
            }
            if crash.is_some() {
                assert!(recover(&f.journal, &|_| Ok(())).unwrap().settled, "{p:?}");
            }
            assert_eq!(snapshot(&f.saves), before, "{p:?} {crash:?}");
            no_leftovers(&f);
        }
    }
}

/// A memory card kept as a folder, whose restore is cut off, and one game saves on it before that is settled: its
/// save stays as it left it, and no other is left part old and part new. Nothing is put beside a save's files.
#[test]
fn a_game_that_saved_since_doesnt_keep_the_others_half_restored() {
    let points = (0..8).flat_map(|n| [Point::Aside(n), Point::Place(n)]).chain([Point::Commit]);
    for p in points {
        let f = fx();
        let its = ["one/a", "one/b", "two/a", "two/b"];
        its.iter().for_each(|file| put(&f.saves.join(file), file.as_bytes()));
        let root = RootIn {
            path: f.saves.clone(),
            portable: "<home>/.local/share/madeup".into(),
            files: its.map(PathBuf::from).into(),
        };
        let kind = archive::Kind::Manual;
        let made = Plan { game: game(), kind, created: 1_500, roots: vec![root], skipped: vec![] };
        let backup = f.home.join("card.zip");
        archive::write(&backup, &made).unwrap();
        for file in its.iter().chain(&["three/a", "three/b"]) {
            put(&f.saves.join(file), format!("since {file}").as_bytes());
        }
        let rest = Rest {
            card: Some(f.saves.clone()),
            files: ["three/a", "three/b"].map(|p| f.saves.join(p)).into(),
            folders: vec![f.saves.join("three")],
            ..Default::default()
        };
        let before = snapshot(&f.saves);
        let r = restore(
            &Request { backup: &backup, rest: Some(&rest), shared: &|_| true, fits_file: &|_| true, ..req(&f, &idle) },
            Faults { fail: None, crash: Some(p) },
        );
        if r.is_ok() {
            continue;
        }
        put(&f.saves.join("two/b"), b"played");
        let two = |all: BTreeMap<PathBuf, Vec<u8>>| -> Vec<_> {
            all.into_iter().filter(|(p, _)| p.starts_with("two")).collect()
        };
        let left = two(snapshot(&f.saves));
        let r = recover(&f.journal, &|_| Ok(())).unwrap();
        assert!(r.settled && r.played_since && r.in_part && r.unknown.is_empty(), "{p:?} {r:?}");
        assert!(r.message().contains("others put back as they were"), "{}", r.message());
        assert_eq!(two(snapshot(&f.saves)), left, "{p:?}: also without a file the game went on without");
        let others = |all: BTreeMap<PathBuf, Vec<u8>>| -> Vec<_> {
            all.into_iter().filter(|(p, _)| !p.starts_with("two")).collect()
        };
        assert_eq!(others(snapshot(&f.saves)), others(before), "{p:?}");
        assert!(!f.saves.join("two").read_dir().unwrap().flatten().any(|e| e.path().extension().is_some()));
        no_leftovers(&f);
    }
}

/// Two folders that are one save each. Cut off anywhere, a restore leaves each as it was, or both as in the backup: no
/// folder is part old and part new, its empty folders neither. One the game wrote to since stays as the game left it.
#[test]
fn a_save_that_is_a_folder_is_the_old_or_the_new_one() {
    let points = (0..8).flat_map(|n| [Point::Aside(n), Point::Place(n)]).chain((0..4).map(Point::Stage));
    for p in points.chain([Point::Commit]) {
        for since in [false, true] {
            let f = fx();
            let its = ["one/a", "one/b", "two/a", "two/b"];
            its.iter().for_each(|file| put(&f.saves.join(file), file.as_bytes()));
            let files = its.map(PathBuf::from).into();
            let root = RootIn { path: f.saves.clone(), portable: String::new(), files };
            let plan =
                Plan { game: game(), kind: archive::Kind::Manual, created: 1_500, roots: vec![root], skipped: vec![] };
            let backup = f.home.join("whole.zip");
            archive::write(&backup, &plan).unwrap();
            for file in its.iter().chain(&["one/new", "two/more/new"]) {
                put(&f.saves.join(file), format!("since {file}").as_bytes());
            }
            fs::create_dir_all(f.saves.join("two/none")).unwrap();
            let at = |v: &[&str]| v.iter().map(|p| f.saves.join(p)).collect::<Vec<_>>();
            let rest = Rest {
                sets: at(&["one", "two"]),
                files: at(&["one/new", "two/more/new"]),
                folders: at(&["two/more", "two/none"]),
                empty: at(&["one/slots/empty"]),
                undo: vec![archive::Whole { dir: f.saves.join("two"), empty: vec!["none".into()], who: String::new() }],
                ..Default::default()
            };
            let before = snapshot(&f.saves);
            let whole = |faults| {
                let shared = &|_: &Path| true;
                restore(
                    &Request { backup: &backup, rest: Some(&rest), shared, fits_file: shared, ..req(&f, &idle) },
                    faults,
                )
            };
            if whole(Faults { fail: None, crash: Some(p) }).is_ok() {
                assert!(matches!(p, Point::Stage(_) | Point::Aside(_) | Point::Place(_)), "{p:?}");
                let now = snapshot(&f.saves);
                assert!(now.contains_key(Path::new("one/slots/empty/")) && !now.contains_key(Path::new("two/none/")));
                assert!(its.iter().all(|i| now[Path::new(i)] == i.as_bytes()));
                no_leftovers(&f);
                let undo = &undo_backups(&f)[0];
                assert_eq!((undo.format, undo.whole[0].rel.as_str()), (2, "two"));
                continue;
            }
            if since {
                put(&f.saves.join("one/a"), b"played");
            }
            let r = recover(&f.journal, &|_| Ok(())).unwrap();
            assert!(r.settled && r.unknown.is_empty(), "{p:?} {r:?}");
            let now = snapshot(&f.saves);
            let two = |m: &BTreeMap<PathBuf, Vec<u8>>| {
                m.iter().filter(|(k, _)| k.starts_with("two")).map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>()
            };
            if since {
                assert_eq!((now[Path::new("one/a")].as_slice(), two(&now)), (&b"played"[..], two(&before)), "{p:?}");
                if r.played_since {
                    assert!(r.some_folders && r.message().contains("some of its save folders since"), "{p:?}");
                }
            } else {
                assert_eq!(now, before, "{p:?}");
            }
            no_leftovers(&f);
        }
    }
}

/// `one` and `two` are one save each, and a backup of both is put back over newer ones; `same` in them stays.
fn whole_folders(f: &Fx, idle: &dyn Fn() -> Result<(), String>, faults: Faults) -> Result<Restored, Error> {
    let its = ["one/a", "one/b", "one/same", "two/a", "two/same"];
    its.iter().for_each(|file| put(&f.saves.join(file), file.as_bytes()));
    let files = its.map(PathBuf::from).into();
    let root = RootIn { path: f.saves.clone(), portable: String::new(), files };
    let kind = archive::Kind::Manual;
    let backup = f.home.join("whole.zip");
    archive::write(&backup, &Plan { game: game(), kind, created: 1_500, roots: vec![root], skipped: vec![] }).unwrap();
    for file in its.iter().filter(|file| !file.ends_with("same")) {
        put(&f.saves.join(file), format!("since {file}").as_bytes());
    }
    let rest = Rest { sets: vec![f.saves.join("one"), f.saves.join("two")], ..Default::default() };
    let shared = &|_: &Path| true;
    restore(&Request { backup: &backup, rest: Some(&rest), shared, fits_file: shared, ..req(f, idle) }, faults)
}

/// After a cut-off, a change to a file the restore left alone is play too: nothing older goes beside it. A file that
/// is only new isn't: the save goes back as it was, and the file stays.
#[test]
fn a_file_the_restore_left_alone_tells_of_play_too() {
    for p in [Point::Place(0), Point::Aside(1), Point::Place(2), Point::Commit] {
        for (file, played) in [("one/same", true), ("one/.directory", false)] {
            let f = fx();
            whole_folders(&f, &idle, Faults { fail: None, crash: Some(p) }).unwrap_err();
            put(&f.saves.join(file), b"written since");
            let left = snapshot(&f.saves);
            let r = recover(&f.journal, &|_| Ok(())).unwrap();
            assert!(r.settled && r.unknown.is_empty() && r.played_since == played, "{p:?} {file} {r:?}");
            let now = snapshot(&f.saves);
            assert_eq!(now[Path::new(file)], b"written since");
            for one in ["one/a", "one/b"].map(Path::new) {
                let was = format!("since {}", one.display()).into_bytes();
                assert_eq!(now.get(one), if played { left.get(one) } else { Some(&was) }, "{p:?} {file}");
            }
            assert_eq!(now[Path::new("two/a")], b"since two/a", "{p:?}: the other save goes back all the same");
            no_leftovers(&f);
        }
    }
}

/// The game starts and saves while its save folder is put back: no copy is left in there beside the file it wrote, and
/// what was there before is in the backup made first.
#[test]
fn a_restore_the_game_breaks_off_leaves_nothing_in_a_whole_folder() {
    let (f, looks) = (fx(), std::cell::Cell::new(0));
    let one = f.saves.join("one/a");
    let started = || {
        looks.set(looks.get() + 1);
        // (Once it is in its place.)
        if looks.get() < 3 || fs::read(&one).unwrap() != b"one/a" {
            return Ok(());
        }
        put(&one, b"played");
        Err("the game runs".into())
    };
    let why = whole_folders(&f, &started, Faults::default()).unwrap_err().to_string();
    assert!(why.contains("\"Before a restore\" backup has it") && !why.contains(".before-restore"), "{why}");
    let now = snapshot(&f.saves);
    assert_eq!(now[Path::new("one/a")], b"played");
    for other in ["one/b", "two/a"] {
        assert_eq!(now[Path::new(other)], format!("since {other}").as_bytes());
    }
    assert!(!now.keys().any(|k| k.to_string_lossy().contains("before-restore")), "{now:?}");
    let undo = undo_backups(&f);
    let has = |i: &archive::Index| i.files.iter().any(|x| x.rel == "one/a" && x.size == b"since one/a".len() as u64);
    assert!(undo.len() == 1 && has(&undo[0]));
    no_leftovers(&f);
}

/// After a cut-off, a save folder that was deleted since stays so: the files that were set aside would be part of one.
#[test]
fn a_whole_save_deleted_since_isnt_put_back_in_part() {
    for p in [Point::Aside(0), Point::Place(0), Point::Aside(1), Point::Place(2), Point::Commit] {
        let f = fx();
        whole_folders(&f, &idle, Faults { fail: None, crash: Some(p) }).unwrap_err();
        fs::remove_dir_all(f.saves.join("one")).unwrap();
        let r = recover(&f.journal, &|_| Ok(())).unwrap();
        assert!(r.settled && r.unknown.is_empty(), "{p:?} {r:?}");
        let now = snapshot(&f.saves);
        assert!(!now.keys().any(|k| k.starts_with("one") && now[k] != b""), "{p:?} {now:?}");
        assert_eq!(now[Path::new("two/a")], b"since two/a", "{p:?}");
        no_leftovers(&f);
    }
}
