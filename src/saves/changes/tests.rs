use super::*;

fn put(p: &Path, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

fn found(root: &Path, files: &[&str]) -> Found {
    Found { roots: [(root.to_path_buf(), files.iter().map(PathBuf::from).collect())].into(), ..Default::default() }
}

/// Now, once what was just written has settled.
fn later() -> i64 {
    crate::model::now_unix() + 2 * SETTLES
}

#[test]
fn a_change_shows_by_names_sizes_and_times() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("saves");
    put(&root.join("a.sav"), b"one");
    put(&root.join("slots/1/b.sav"), b"two");
    std::fs::create_dir_all(root.join("empty")).unwrap();
    let see = || Seen::of(&found(&root, &["a.sav", "slots/1/b.sav"]), |_| false);
    let same = |s: &Seen| assert!(!s.changed(later(), SETTLES) && !s.differs());
    let s = see();
    same(&s);
    // Written over with as many bytes, in a folder below.
    put(&root.join("slots/1/b.sav"), b"2.0");
    assert!(s.changed(later(), SETTLES));
    assert!(!s.changed(crate::model::now_unix(), SETTLES) && s.differs(), "just written: the next look has it");
    let s = see();
    // A copied file that keeps its old time, in a folder no save was in.
    put(&root.join("empty/c.sav"), b"three");
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::File::options().write(true).open(root.join("empty/c.sav")).unwrap().set_modified(old).unwrap();
    assert!(s.changed(later(), SETTLES));
    let s = see();
    std::fs::remove_file(root.join("a.sav")).unwrap();
    assert!(s.changed(later(), SETTLES), "one of several is gone");
    // All of it gone, as with a drive that isn't connected: nothing to back up. And back as it was.
    let s = see();
    std::fs::rename(&root, t.path().join("away")).unwrap();
    same(&s);
    std::fs::rename(t.path().join("away"), &root).unwrap();
    same(&s);
    assert!(!Seen::default().changed(later(), SETTLES) && Seen::default().is_empty());
}

/// In a folder other games save in, only the game's own files count.
#[test]
fn another_games_save_is_no_change() {
    let t = tempfile::tempdir().unwrap();
    put(&t.path().join("mine.srm"), b"one");
    let s = Seen::of(&found(t.path(), &["mine.srm"]), |_| true);
    put(&t.path().join("theirs.srm"), b"one");
    assert!(!s.differs());
    put(&t.path().join("mine.srm"), b"two!");
    assert!(s.differs());
}

#[test]
fn kept_between_runs_for_the_games_looked_at() {
    let t = tempfile::tempdir().unwrap();
    let (saves, data) = (t.path().join("saves"), t.path().join("data"));
    put(&saves.join("a.sav"), b"one");
    let keys = |k: &[&str]| k.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    let mut all = AllSeen::load(&data);
    assert_eq!(all.look(&keys(&["a", "b"]), later(), SETTLES, &|| false), keys(&["a", "b"]), "never looked at");
    for k in ["a", "b", "gone"] {
        all.0.insert(k.into(), Seen::of(&found(&saves, &["a.sav"]), |_| false));
    }
    all.0.insert("none".into(), Seen::default());
    all.save(&data);
    let mut all = AllSeen::load(&data);
    assert!(all.look(&keys(&["a", "b", "none"]), later(), SETTLES, &|| false).is_empty());
    assert_eq!(all.0.keys().collect::<Vec<_>>(), ["a", "b", "none"], "not of a game that isn't looked at");
    put(&saves.join("a.sav"), b"two!");
    assert!(all.look(&keys(&["a", "b"]), later(), SETTLES, &|| true).is_empty(), "a game started");
    assert_eq!(all.look(&keys(&["a", "b"]), later(), SETTLES, &|| false), keys(&["a", "b"]));
    std::fs::write(data.join("seen.json"), b"{ not").unwrap();
    assert_eq!(AllSeen::load(&data), AllSeen::default());
}

/// How long one look takes: `LODESTAR_LOOK_DIR=<empty folder on a drive> cargo test --release -- --ignored
/// one_look_at_a_big_library --nocapture`. 5000 games: most with a few files, some with hundreds or
/// thousands.
#[test]
#[ignore]
fn one_look_at_a_big_library() {
    let Some(dir) = std::env::var_os("LODESTAR_LOOK_DIR").map(PathBuf::from) else { return };
    let files_of = |i: usize| match i {
        0..10 => 5_000,
        10..200 => 300,
        _ => 6,
    };
    let games = || {
        (0..5_000).map(|i| {
            let files = (0..files_of(i)).map(|f| format!("slot{}/file{f}.sav", f / 100)).collect::<Vec<_>>();
            (format!("steam-{i}"), dir.join(format!("game{i}/saves")), files)
        })
    };
    if !dir.join("game0").exists() {
        for (_, root, files) in games() {
            files.iter().for_each(|f| put(&root.join(f), b"a made-up save"));
        }
    }
    let mut all = AllSeen::default();
    for (key, root, files) in games() {
        let names: Vec<&str> = files.iter().map(String::as_str).collect();
        all.0.insert(key, Seen::of(&found(&root, &names), |_| false));
    }
    let keys: Vec<String> = all.0.keys().cloned().collect();
    let data = dir.join("data");
    all.save(&data);
    println!("{} games, {} files", keys.len(), (0..5_000).map(files_of).sum::<usize>());
    println!("kept: {} KB", std::fs::metadata(data.join("seen.json")).unwrap().len() / 1024);
    for n in 0..5 {
        let cpu = || {
            let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: the call fills in the struct it is given.
            unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
            t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 / 1e6
        };
        let (at, work) = (std::time::Instant::now(), cpu());
        let changed = AllSeen::load(&data).look(&keys, later(), SETTLES, &|| false);
        println!(
            "look {n}: {:.0} ms, {:.0} ms of work, {} changed",
            at.elapsed().as_secs_f64() * 1e3,
            cpu() - work,
            changed.len()
        );
    }
}
