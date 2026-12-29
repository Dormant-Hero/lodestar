//! Putting another PC's saves in place: everything here is backed up first, files that would mix two sets are put
//! away, and a failure or a cut at any step leaves the saves as they were.

use super::*;
use crate::saves::archive::{GameRef, Kind, Plan, RootIn};
use crate::saves::store;
use std::collections::BTreeMap;
use std::fs;

struct Fx {
    _t: tempfile::TempDir,
    home: PathBuf,
    saves: PathBuf,
    other: PathBuf,
    folder: PathBuf,
    journal: PathBuf,
    /// The other PC's: `auto_57.sav`, `slot.sav` (a program by its mode), and `new/deep.sav`.
    zip: PathBuf,
}

fn game() -> GameRef {
    GameRef { source: "manual".into(), source_id: "7".into(), name: "Made-up Quest".into() }
}

fn put(p: &Path, b: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

fn files(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.insert(p.clone(), String::from_utf8_lossy(&fs::read(&p).unwrap()).into_owned());
        }
    }
    out
}

fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap().join("home");
    let saves = home.join(".local/share/madeup");
    let other = home.join(".config/madeup");
    let (folder, journal) = (home.join("backups"), home.join("data"));
    fs::create_dir_all(&journal).unwrap();
    for (f, b) in [("auto_57.sav", "laptop 57"), ("slot.sav", "laptop slot"), ("new/deep.sav", "laptop deep")] {
        put(&saves.join(f), b);
    }
    fs::set_permissions(saves.join("slot.sav"), fs::Permissions::from_mode(0o755)).unwrap();
    let plan = Plan {
        game: game(),
        kind: Kind::Manual,
        created: 1_000,
        roots: vec![RootIn {
            path: saves.clone(),
            portable: "<home>/.local/share/madeup".into(),
            files: ["auto_57.sav", "slot.sav", "new/deep.sav"].iter().map(PathBuf::from).collect(),
        }],
        skipped: vec![],
    };
    let zip = journal.join("from/1/x.zip");
    archive::write(&zip, &plan).unwrap();
    fs::remove_dir_all(&saves).unwrap();
    put(&saves.join("auto_40.sav"), "desktop 40");
    put(&saves.join("slot.sav"), "desktop slot");
    put(&saves.join("mine.txt"), "only here");
    put(&other.join("profile.sav"), "desktop profile");
    Fx { _t: t, home, saves, other, folder, journal, zip }
}

impl Fx {
    fn whole(&self) -> Vec<RootIn> {
        let root = |path: &PathBuf, files: &[&str]| RootIn {
            path: path.clone(),
            portable: path.display().to_string(),
            files: files.iter().map(PathBuf::from).collect(),
        };
        vec![root(&self.saves, &["auto_40.sav", "slot.sav", "mine.txt"]), root(&self.other, &["profile.sav"])]
    }

    fn take(
        &self,
        out: &[PathBuf],
        still: &dyn Fn(Option<&Index>) -> Result<(), String>,
        f: Faults,
    ) -> Result<Restored, Error> {
        let pc = OtherPc { whole: self.whole(), still, asked: false };
        let req = Request {
            backup: &self.zip,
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
            folder: &self.folder,
            there: false,
            journal_dir: &self.journal,
            allowed: vec![self.home.clone()],
            exact: vec![],
            never: vec![self.folder.clone(), self.journal.clone()],
            idle: &|| Ok(()),
            turn: None,
            now: 2_000,
            out,
            rest: None,
            other_pc: Some(pc),
        };
        restore(&req, f)
    }

    fn undo(&self) -> Vec<store::Backup> {
        store::list_game(&self.folder, &game(), &Default::default())
    }

    fn saves_now(&self) -> BTreeMap<PathBuf, String> {
        files(&self.saves).into_iter().chain(files(&self.other)).collect()
    }
}

#[test]
fn everything_here_is_backed_up_and_the_sets_dont_mix() {
    let f = fx();
    let out = [f.saves.join("auto_40.sav")];
    let r = f.take(
        &out,
        &|i| if i.is_some_and(|i| i.files.len() == 4) { Ok(()) } else { Err("?".into()) },
        Faults::default(),
    );
    let r = r.unwrap();
    assert_eq!((r.written, r.put_away, r.left_alone), (3, 1, 1));
    let now = f.saves_now();
    let names: Vec<String> = now.keys().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["profile.sav", "auto_57.sav", "mine.txt", "deep.sav", "slot.sav"]);
    assert_eq!(now[&f.saves.join("slot.sav")], "laptop slot");
    let mode = fs::metadata(f.saves.join("slot.sav")).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0, "never a program");
    // The copy kept has all there was, and says what came.
    let undo = archive::verify(&r.undo.unwrap()).unwrap();
    assert_eq!(undo.files.len(), 4);
    let pc = undo.other_pc.unwrap();
    assert!(!pc.asked);
    let deep = f.saves.join("new/deep.sav").display().to_string();
    assert_eq!(pc.came, [f.saves.join("auto_57.sav").display().to_string(), deep]);
}

#[test]
fn saves_that_changed_since_they_were_compared_stay() {
    let f = fx();
    let before = f.saves_now();
    let r = f.take(&[f.saves.join("auto_40.sav")], &|_| Err("played meanwhile".into()), Faults::default());
    assert_eq!(r, Err(Error::Running("played meanwhile".into())));
    assert_eq!(f.saves_now(), before);
    assert!(f.undo().is_empty(), "the copy isn't needed");
}

#[test]
fn without_a_full_backup_nothing_changes() {
    let f = fx();
    fs::set_permissions(f.other.join("profile.sav"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(f.other.join("profile.sav")).is_ok() {
        fs::remove_file(f.other.join("profile.sav")).unwrap(); // (Run as root.)
    }
    let r = f.take(&[], &|_| Ok(()), Faults::default());
    assert!(matches!(r, Err(Error::Undo(_))), "{r:?}");
    assert_eq!(files(&f.saves).len(), 3);
    assert!(f.undo().is_empty());
}

#[test]
fn a_failure_or_a_cut_at_any_step_leaves_the_saves_as_they_were() {
    let mut points = vec![Point::Commit];
    points.extend((0..3).map(Point::Stage));
    points.extend([1, 3].map(Point::Aside));
    points.extend((0..4).map(Point::Place));
    for p in points {
        for crash in [false, true] {
            let f = fx();
            let before = f.saves_now();
            let faults =
                if crash { Faults { fail: None, crash: Some(p) } } else { Faults { fail: Some(p), crash: None } };
            assert!(f.take(&[f.saves.join("auto_40.sav")], &|_| Ok(()), faults).is_err(), "{p:?}");
            if crash {
                let r = recover(&f.journal, &|_| Ok(())).unwrap();
                assert!(r.settled && !r.played_since && r.unknown.is_empty(), "{p:?}: {r:?}");
            }
            assert_eq!(f.saves_now(), before, "{p:?}, crash: {crash}");
            assert!(!unfinished(&f.journal, &HashSet::new()));
        }
    }
}

#[test]
fn only_files_in_the_folders_that_came_are_put_away() {
    let f = fx();
    let out =
        [f.other.join("profile.sav"), f.home.join("elsewhere.txt"), f.saves.join("gone.sav"), f.saves.join("slot.sav")];
    put(&out[1], "x");
    let r = f.take(&out, &|_| Ok(()), Faults::default()).unwrap();
    assert_eq!(r.put_away, 0);
    assert!(out[0].exists() && out[1].exists());
    assert_eq!(fs::read_to_string(&out[3]).unwrap(), "laptop slot");
}

#[test]
fn these_copies_go_when_old_and_many_but_not_a_weeks_newest_nor_after_a_question() {
    const DAY: i64 = 86_400;
    let f = fx();
    let dir = store::game_dir(&f.folder, &game());
    let make = |day: i64, asked: Option<bool>, n: i64| {
        let created = day * DAY + n;
        let mut plan = Plan { game: game(), kind: Kind::BeforeRestore, created, roots: f.whole(), skipped: vec![] };
        plan.roots.truncate(1);
        put(&f.saves.join("slot.sav"), &format!("{day} {n}"));
        let other_pc = asked.map(|asked| archive::OtherPc { asked, came: vec![] });
        let p = store::new_path(&dir, created);
        archive::write_about(&p, &plan, &archive::About { other_pc, ..Default::default() }).unwrap();
        p
    };
    // (Days 700 to 706 are one week.)
    let old: Vec<PathBuf> = (0..3).map(|n| make(700, Some(false), n)).collect();
    let asked = make(700, Some(true), 10);
    let by_hand = make(700, None, 11);
    let new: Vec<PathBuf> = (0..5).map(|n| make(760, Some(false), n)).collect();
    let at = |now: i64| {
        store::enforce(&f.folder, None, &Default::default(), &[], now);
    };
    at(720 * DAY);
    assert!(old.iter().all(|p| p.exists()), "not old enough");
    at(761 * DAY);
    assert_eq!(old.iter().map(|p| p.exists()).collect::<Vec<_>>(), [false, false, true]);
    assert!(asked.exists() && by_hand.exists() && new.iter().all(|p| p.exists()));
}

#[test]
fn these_copies_dont_push_out_the_players_backups() {
    let f = fx();
    let dir = store::game_dir(&f.folder, &game());
    let make = |created: i64, kind: Kind, other_pc: Option<archive::OtherPc>| {
        let plan = Plan { game: game(), kind, created, roots: f.whole(), skipped: vec![] };
        let p = store::new_path(&dir, created);
        archive::write_about(&p, &plan, &archive::About { other_pc, ..Default::default() }).unwrap();
        p
    };
    let mine: Vec<PathBuf> = (0..3).map(|n| make(1_000 + n * 100, Kind::Manual, None)).collect();
    let size = fs::metadata(&mine[0]).unwrap().len();
    for n in 0..6 {
        make(2_000 + n * 100, Kind::BeforeRestore, Some(Default::default()));
    }
    let limits = store::Limits { per_game: Some(size * 4), total: Some(size * 4), ..Default::default() };
    let tidy = store::enforce(&f.folder, None, &limits, &[], 3_000);
    assert!(tidy.removed.is_empty() && mine.iter().all(|p| p.exists()), "{tidy:?}");
    // Old, and by themselves over the limit: each week's newest goes too, never the last five nor the player's.
    let old = make(500, Kind::BeforeRestore, Some(Default::default()));
    let late = 3_000 + 40 * 86_400;
    store::enforce(&f.folder, None, &Default::default(), &[], late);
    assert!(!old.exists(), "a newer one of its week is there");
    let old = make(-9 * 86_400, Kind::BeforeRestore, Some(Default::default()));
    store::enforce(&f.folder, None, &Default::default(), &[], late);
    assert!(old.exists(), "the newest of its week");
    let tidy = store::enforce(&f.folder, None, &limits, &[], late);
    assert!(!old.exists() && tidy.removed.len() == 1 && mine.iter().all(|p| p.exists()), "{tidy:?}");
}
