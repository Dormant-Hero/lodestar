//! Backups after a play that weren't made, as the backup folder was away: caught up on once it is back.
//! Made-up games in a test home; the drive is a folder that is moved away and back.

use super::super::tests::settle;
use super::*;
use crate::model::{ScannedGame, Source};
use crate::saves::worker::{Away, Done};

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    st: AppState,
    ids: Vec<GameId>,
}

/// `n` games with a save each and a backup of it, on a drive that then goes.
fn world(n: usize) -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let mut st = AppState::for_test(&root);
    let names: Vec<String> = (0..n).map(|i| format!("Made-up Quest {i:02}")).collect();
    let games: Vec<_> = names.iter().map(|n| ScannedGame::new(Source::Desktop, n, n)).collect();
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&games, &[Source::Desktop]).unwrap();
    st.reload_library();
    let id = |n: &String| st.library.games.iter().find(|g| g.name == *n).unwrap().id;
    let ids: Vec<GameId> = names.iter().map(id).collect();
    st.saves.started = true;
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(root.join("usb/backups")));
    let mut w = World { _dir: dir, root, st, ids };
    for i in 0..n {
        let key = w.key(i);
        w.save(i, "first");
        w.st.config.save_backups.own.insert(key, vec![w.saves(i)]);
        w.st.back_up_game_saves(w.ids[i]);
    }
    settle(&mut w.st);
    w.go();
    w.st.toasts.clear();
    w
}

impl World {
    fn saves(&self, i: usize) -> PathBuf {
        self.root.join(format!("saves/{i}"))
    }
    fn save(&self, i: usize, text: &str) {
        crate::test_support::write_file(&self.saves(i).join("a.sav"), text.as_bytes());
    }
    fn key(&self, i: usize) -> String {
        self.st.config.save_backups.key(self.st.library.get(self.ids[i]).unwrap())
    }
    /// The drive is unplugged: the place it was at stays, empty.
    fn go(&mut self) {
        std::fs::rename(self.root.join("usb"), self.root.join("drive")).unwrap();
        std::fs::create_dir(self.root.join("usb")).unwrap();
        self.st.count_saves();
        settle(&mut self.st);
    }
    /// It is back, and that was seen.
    fn back(&mut self) {
        std::fs::remove_dir(self.root.join("usb")).unwrap();
        std::fs::rename(self.root.join("drive"), self.root.join("usb")).unwrap();
        self.st.count_saves();
        settle(&mut self.st);
    }
    /// … but nothing is caught up on yet.
    fn back_and_wait(&mut self) {
        self.back();
        self.st.saves.timer.at = Some(Instant::now() + EVERY);
    }
    /// The game is played, and saves this.
    fn play(&mut self, i: usize, text: &str) {
        self.save(i, text);
        self.st.saves_after_play(self.ids[i]);
        settle(&mut self.st);
    }
    /// All that is due by itself now.
    fn go_on(&mut self) {
        loop {
            self.st.poll_saves();
            settle(&mut self.st);
            // (Soon: other save-backup work was under way.)
            match &mut self.st.saves.timer.at {
                Some(t) if *t <= Instant::now() + SOON => *t = Instant::now(),
                _ => return,
            }
        }
    }
    /// … also what is looked at every few minutes.
    fn tick(&mut self) {
        self.st.saves.timer.at = Some(Instant::now());
        self.go_on();
    }
    fn missed(&mut self) -> usize {
        let kept = Schedule::load(&self.st.paths.data_dir).missed;
        assert_eq!(kept, self.st.schedule().missed, "kept for the next start");
        kept.len()
    }
    /// The kinds of the game's backups, newest first.
    fn kinds(&mut self, i: usize) -> Vec<Kind> {
        self.st.count_saves();
        settle(&mut self.st);
        self.st.backups_of(self.ids[i]).iter().map(|b| b.kind).collect()
    }
}

const ONE_MORE: [Kind; 2] = [Kind::Timed, Kind::Manual];

/// Played three times meanwhile: one backup, of the saves as they are now, as soon as the folder is back.
/// Those backed up once a day or when their saves change have their own way, and by hand none is made.
#[test]
fn each_choice_of_when() {
    for (when, missed, then) in [
        (When::AfterPlay, 1, &ONE_MORE[..]),
        (When::EveryPlays(2), 1, &ONE_MORE),
        (When::EveryPlays(4), 0, &[Kind::Manual]),
        (When::OnChange, 1, &ONE_MORE),
        (When::Daily, 0, &ONE_MORE),
        (When::ByHand, 0, &[Kind::Manual]),
    ] {
        let mut w = world(1);
        w.st.config.save_backups.set_when(when);
        for n in ["second", "the third", "and a fourth"] {
            w.play(0, n);
        }
        assert_eq!(w.missed(), missed, "{when:?}");
        w.tick();
        assert_eq!(w.missed(), if when == When::OnChange { 0 } else { missed }, "{when:?}: still away");
        assert!(std::fs::read_dir(w.root.join("usb")).unwrap().next().is_none(), "nothing is made there");
        w.back();
        w.go_on();
        assert_eq!(w.kinds(0), then, "{when:?}");
        assert_eq!(w.missed(), 0, "{when:?}");
        let plays = w.st.plays_since_backup(w.ids[0]);
        assert_eq!(plays, if when == When::EveryPlays(4) { 3 } else { 0 }, "{when:?}");
        w.tick();
        w.tick();
        assert_eq!(w.kinds(0), then, "{when:?}: only once");
        let timed = w.st.config.save_backups.timed();
        assert_eq!(w.st.saves.timer.at.is_some(), timed, "{when:?}: no timer is left");
    }
}

/// The choice counts as it is when the folder is back.
#[test]
fn another_choice_meanwhile() {
    for (when, then) in
        [(When::ByHand, &[Kind::Manual][..]), (When::Daily, &ONE_MORE), (When::EveryPlays(9), &ONE_MORE)]
    {
        let mut w = world(1);
        w.play(0, "second");
        w.st.set_game_when(w.ids[0], Some(when));
        w.back();
        w.go_on();
        assert_eq!((w.kinds(0), w.missed()), (then.to_vec(), 0), "{when:?}");
    }
}

/// Every way off the list, after which nothing more is made.
#[test]
fn a_game_leaves_the_list() {
    type Way = fn(&mut World);
    // (Whether it is off at once, or when it is looked at.)
    let ways: [(&str, Way, bool, &[Kind]); 7] = [
        ("nothing changed", |w| w.save(0, "first"), false, &[Kind::Manual]),
        ("no saves are found", |w| std::fs::remove_dir_all(w.saves(0)).unwrap(), false, &[Kind::Manual]),
        ("backed up by hand", |w| w.st.back_up_game_saves(w.ids[0]), true, &[Kind::Manual, Kind::Manual]),
        ("with all games", |w| w.st.back_up_all_saves(), true, &[Kind::Manual, Kind::Manual]),
        ("played again", |w| w.play(0, "the third"), true, &[Kind::AfterPlay, Kind::Manual]),
        ("no longer in the library", |w| w.st.library = Default::default(), false, &[]),
        (
            "an earlier backup put back",
            |w| {
                let first = w.st.backups_of(w.ids[0]).pop().unwrap().path;
                w.st.restore_saves(w.ids[0], first);
            },
            true,
            &[Kind::BeforeRestore, Kind::Manual, Kind::Manual],
        ),
    ];
    for (what, way, at_once, then) in ways {
        let mut w = world(1);
        if then.len() == 3 {
            // (Not the newest one: that is what the saves are compared with.)
            w.back();
            w.save(0, "one more");
            w.st.back_up_game_saves(w.ids[0]);
            settle(&mut w.st);
            w.go();
        }
        w.play(0, "second");
        w.back_and_wait();
        assert_eq!(w.missed(), 1, "{what}");
        way(&mut w);
        settle(&mut w.st);
        assert_eq!(w.missed(), usize::from(!at_once), "{what}");
        w.tick();
        w.tick();
        assert_eq!(w.missed(), 0, "{what}");
        // (Two made in the same second may be listed either way.)
        let mut kinds = w.kinds(0);
        kinds.sort_by_key(|k| *k == Kind::Manual);
        assert_eq!(kinds, then, "{what}");
    }
}

/// A backup whose saves were all there already put nothing back: the game may have others.
#[test]
fn a_restore_that_changed_nothing_isnt_one() {
    let mut w = world(1);
    crate::test_support::write_file(&w.saves(0).join("b.sav"), b"another slot");
    w.play(0, "first");
    w.back_and_wait();
    let first = w.st.latest_backup(w.ids[0]).unwrap().path;
    w.st.restore_saves(w.ids[0], first);
    settle(&mut w.st);
    assert_eq!(w.missed(), 1);
    w.tick();
    assert_eq!((w.kinds(0), w.missed()), (ONE_MORE.to_vec(), 0));
}

/// … nor is one that left a save beside those it put back: that one is in no backup.
#[test]
fn a_restore_beside_another_save() {
    let mut w = world(1);
    crate::test_support::write_file(&w.saves(0).join("b.sav"), b"another slot");
    w.play(0, "second");
    w.back_and_wait();
    let first = w.st.latest_backup(w.ids[0]).unwrap().path;
    w.st.restore_saves(w.ids[0], first);
    settle(&mut w.st);
    assert_eq!(std::fs::read(w.saves(0).join("a.sav")).unwrap(), b"first");
    assert_eq!(w.missed(), 1);
    w.tick();
    assert_eq!(w.missed(), 0);
    assert_eq!(w.kinds(0).iter().filter(|k| **k == Kind::Timed).count(), 1);
}

/// What each outcome does to the list, and to the times played.
#[test]
fn the_list_by_outcome() {
    use crate::saves::CloudSource;
    let gone = Outcome::NoSaves { known: true, why: crate::saves::report::Why::NothingThere };
    for (r, stays, plays) in [
        (Outcome::Made(1), false, false),
        (Outcome::Settings(1), false, false),
        (Outcome::Same, false, false),
        (gone, false, true),
        (Outcome::Cloud("steam", CloudSource::Steam), false, true),
        (Outcome::Online, false, true),
        (Outcome::Failed("full".into()), true, true),
        (Outcome::Changing("played".into()), true, true),
    ] {
        let mut s = Schedule { missed: ["a".into(), "b".into()].into(), ..Default::default() };
        s.plays.insert("a".into(), 3);
        assert!(s.catch_up("a", 1_000) && !s.catch_up("c", 1_000));
        s.done("a".into(), When::AfterPlay, &r, 1_000);
        assert_eq!((s.missed.contains("a"), s.plays.contains_key("a")), (stays, plays), "{r:?}");
        assert!(s.missed.contains("b") && !s.catch_up("a", 1_001));
        assert_eq!(s.catch_up("a", 1_000 + FAILED), stays, "{r:?}: tried again in an hour");
    }
}

/// One that failed is tried again later, not over and over; played again meanwhile, at once.
#[test]
fn one_that_failed_is_tried_again_later() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = world(1);
    w.play(0, "second");
    w.back_and_wait();
    let own = w.st.latest_backup(w.ids[0]).unwrap().path.parent().unwrap().to_path_buf();
    let writable = |yes| {
        let mode = if yes { 0o755 } else { 0o555 };
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    w.tick();
    writable(true);
    assert!(w.st.toasts.last().unwrap().text.starts_with("Save backup failed: Made-up Quest 00"));
    w.tick();
    assert_eq!((w.kinds(0), w.missed()), (vec![Kind::Manual], 1), "not yet");
    w.go();
    w.play(0, "the third");
    w.back();
    w.go_on();
    assert_eq!((w.kinds(0), w.missed()), (ONE_MORE.to_vec(), 0));
}

/// More than go at once, and Lodestar started again while the drive was away.
#[test]
fn many_games_after_a_new_start() {
    let mut w = world(AT_ONCE + 2);
    for i in 1..w.ids.len() {
        w.play(i, "second");
    }
    w.st.saves.timer = Timer::default();
    assert_eq!(w.missed(), AT_ONCE + 1);
    w.st.saves_timer();
    let at = w.st.saves.timer.at.unwrap();
    assert!(!w.st.saves.busy && at > Instant::now() + FIRST / 2, "starting comes first");
    w.back();
    w.go_on();
    assert_eq!(w.missed(), 0);
    assert_eq!(w.kinds(0), [Kind::Manual], "it wasn't played");
    for i in 1..w.ids.len() {
        assert_eq!(w.kinds(i), ONE_MORE, "{i}");
    }
}

/// A game starts halfway, or the folder goes again: the others stay for the next time.
#[test]
fn what_wasnt_reached_stays() {
    let mut w = world(3);
    (0..3).for_each(|i| w.play(i, "second"));
    w.back_and_wait();
    let done = |w: &World, away| Done::BackedUp {
        kind: Kind::Timed,
        results: vec![(w.ids[1], "Made-up Quest 01".into(), Outcome::Made(1))],
        open: vec![],
        unread: vec![],
        tidy: Default::default(),
        away,
    };
    w.st.launcher.pretend_running(w.ids[1]);
    let first = done(&w, None);
    w.st.saves_done(first);
    settle(&mut w.st);
    w.tick();
    assert_eq!(w.missed(), 2, "not while a game runs");
    w.st.launcher.pretend_stopped(w.ids[1]);
    w.go();
    // (As it was before: that it went isn't known yet.)
    w.st.saves.totals.as_mut().unwrap().away = None;
    let folder = w.root.join("usb/backups");
    let games = vec![(w.ids[0], String::new()), (w.ids[2], String::new())];
    let then = done(&w, Some(Away { folder: folder.clone(), games, later: false }));
    w.st.saves_done(then);
    settle(&mut w.st);
    assert_eq!(w.missed(), 2);
    assert_eq!(w.st.saves.totals.as_ref().unwrap().away, Some(folder), "it is looked for from now on");
    w.back();
    w.go_on();
    assert_eq!(w.missed(), 0);
    assert_eq!([0, 1, 2].map(|i| w.kinds(i).len()), [2, 1, 2]);
}

/// Another folder is chosen, or the same one made again: they are caught up on there.
#[test]
fn another_folder_meanwhile() {
    for again in [false, true] {
        let mut w = world(1);
        w.play(0, "second");
        if again {
            w.st.start_backups_again();
        } else {
            let other = w.root.join("other");
            w.st.choose_backup_folder(&other);
        }
        settle(&mut w.st);
        w.go_on();
        assert_eq!((w.kinds(0), w.missed()), (vec![Kind::Timed], 0), "again: {again}");
    }
}

/// After the play it is said that the backup follows, and once the folder is back that it was made: one notice
/// for all, and none when nothing was.
#[test]
fn what_is_said() {
    for (n, text, moved, then) in [
        (1, "second", false, Some("The backup folder is back: Made-up Quest 00 is backed up now.")),
        (3, "second", false, Some("The backup folder is back: 3 games are backed up now.")),
        (1, "second", true, Some("Made-up Quest 00 is backed up now.")),
        (2, "first", false, None),
    ] {
        let mut w = world(n);
        (0..n).for_each(|i| w.play(i, text));
        let said = |w: &World| w.st.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>();
        let [first] = &said(&w)[..] else { panic!("{:?}", said(&w)) };
        assert!(first.starts_with("Made-up Quest 00 wasn't backed up: the backup folder isn't there ("), "{first}");
        assert!(first.ends_with("usb/backups). It will be once the folder is back."), "{first}");
        w.st.toasts.clear();
        if moved {
            let other = w.root.join("other");
            w.st.choose_backup_folder(&other);
            settle(&mut w.st);
        } else {
            w.back();
        }
        w.go_on();
        w.tick();
        assert_eq!(said(&w), Vec::from_iter(then.map(String::from)));
    }
}

/// One with nothing to back up isn't promised a backup.
#[test]
fn no_promise_without_saves() {
    let mut w = world(1);
    std::fs::remove_dir_all(w.saves(0)).unwrap();
    w.st.saves_after_play(w.ids[0]);
    settle(&mut w.st);
    assert!(w.st.toasts.last().unwrap().text.ends_with("usb/backups)."));
}

/// A choice made for another game of that name, gone since, isn't taken for this one's: its backups are away,
/// which doesn't make it a new game.
#[test]
fn a_choice_of_another_game_isnt_taken_over_meanwhile() {
    let mut w = world(1);
    let rules = GameRules { name: "Made-up Quest 00".into(), when: When::ByHand.code(), ..Default::default() };
    w.st.config.save_backups.set_game_rules("desktop-gone", rules);
    w.play(0, "second");
    assert_eq!(w.missed(), 1);
    w.back();
    w.go_on();
    assert_eq!((w.kinds(0), w.missed()), (ONE_MORE.to_vec(), 0));
}

/// Backups switched off meanwhile: nothing until they are on again.
#[test]
fn nothing_while_backups_are_off() {
    let mut w = world(1);
    w.play(0, "second");
    w.st.config.save_backups.enabled = false;
    w.back();
    w.go_on();
    assert!(w.st.saves.timer.at.is_none());
    w.st.config.save_backups.enabled = true;
    assert_eq!((w.kinds(0), w.missed()), (vec![Kind::Manual], 1));
    w.tick();
    assert_eq!((w.kinds(0), w.missed()), (ONE_MORE.to_vec(), 0));
}

/// What an earlier Lodestar kept is read as it was.
#[test]
fn an_earlier_schedule_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let old = br#"{"looked":{"a":5},"again":{"b":6},"plays":{"c":2},"made":{"d":7}}"#;
    crate::test_support::write_file(&file(dir.path()), old);
    let s = Schedule::load(dir.path());
    assert!(s.missed.is_empty());
    assert_eq!((s.looked["a"], s.again["b"], s.plays["c"], s.made["d"]), (5, 6, 2, 7));
}
