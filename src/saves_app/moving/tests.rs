//! The backup folder is changed: what the player is asked and told. Made-up games in a test home.

use super::super::tests::{game, settle};
use super::*;

/// "Made-up Quest" with two backups in "one"; "two" isn't there yet.
fn setup() -> (tempfile::TempDir, AppState, GameId, [PathBuf; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let id = game(&mut st);
    let folders = ["one", "two"].map(|n| dir.path().join(n));
    let saves = dir.path().join("home/quest-saves");
    let key = st.config.save_backups.key(&st.library.games[0]);
    st.config.save_backups.own.insert(key, vec![saves.clone()]);
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(folders[0].clone()));
    for n in ["one", "two, longer"] {
        crate::test_support::write_file(&saves.join("a.sav"), n.as_bytes());
        st.back_up_game_saves(id);
        settle(&mut st);
    }
    st.choose_backup_folder(&folders[1]);
    settle(&mut st);
    (dir, st, id, folders)
}

fn zips(folder: &Path) -> usize {
    crate::saves::store::list_all(folder, &Default::default()).iter().flatten().count()
}

/// Until it is over, however often it made way.
fn moved(st: &mut AppState) {
    for _ in 0..1000 {
        settle(st);
        if st.saves.moving.way.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{:?}", st.moving_says());
}

fn told(st: &AppState, what: &str) -> bool {
    st.toasts.iter().any(|t| t.text.contains(what))
}

#[test]
fn the_backups_move_when_the_player_says_so() {
    let (_dir, mut st, id, [one, two]) = setup();
    let Some(Says::Asks(text)) = st.moving_says() else { panic!("{:?}", st.moving_says()) };
    assert!(text.contains("There are 2 backups (") && text.contains("change the folder back"), "{text}");
    assert_eq!((zips(&one), zips(&two)), (2, 0), "nothing moves before the answer");
    st.move_backups();
    moved(&mut st);
    assert_eq!((zips(&one), zips(&two)), (0, 2));
    assert_eq!(st.moving_says(), None);
    assert!(told(&st, "Your earlier backups are in"));
    settle(&mut st);
    assert!(st.backups_of(id).len() == 2 && st.backups_of(id).iter().all(|b| b.path.starts_with(&two)));
}

#[test]
fn they_stay_when_the_player_says_no_and_it_is_said() {
    let (_dir, mut st, _, [one, two]) = setup();
    st.leave_backups();
    settle(&mut st);
    assert_eq!((zips(&one), zips(&two)), (2, 0));
    assert!(told(&st, "Your earlier backups stay in"));
    assert_eq!(st.moving_says(), None);
    // The first folder chosen again: they are listed, and there is nothing to ask.
    st.choose_backup_folder(&one);
    settle(&mut st);
    assert_eq!(st.moving_says(), None);
}

/// Lodestar was closed meanwhile: it can go on, or the rest is left. No third folder until then.
#[test]
fn one_that_was_interrupted_can_go_on_or_be_left() {
    let (_dir, mut st, _, [one, two]) = setup();
    let Some((way, ..)) = st.saves.moving.asked.take() else { panic!() };
    let note = st.paths.data_dir.join("save-backups/moving-backups.json");
    crate::test_support::write_file(&note, serde_json::to_vec(&way).unwrap());
    st.moving_start();
    assert!(matches!(st.moving_says(), Some(Says::Stopped(_))));
    st.choose_backup_folder(&one);
    settle(&mut st);
    assert_eq!(st.config.save_backups.folder.as_ref(), Some(&two));
    assert!(told(&st, "aren't all moved yet"));
    // The rest is left …
    st.leave_backups();
    assert!(!note.exists() && st.moving_says().is_none() && zips(&one) == 2);
    // … or it goes on.
    crate::test_support::write_file(&note, serde_json::to_vec(&way).unwrap());
    st.moving_start();
    st.move_backups();
    moved(&mut st);
    assert_eq!((zips(&one), zips(&two)), (0, 2));
    assert!(!note.exists());
}

/// Closed with the question open: it comes again, until it is answered.
#[test]
fn the_question_comes_again_after_a_restart() {
    let (_dir, mut st, _, [one, _]) = setup();
    for _ in 0..2 {
        assert!(st.asks_to_move());
        st.saves.moving = Moving::default();
        st.moving_start();
        settle(&mut st);
    }
    st.leave_backups();
    st.moving_start();
    settle(&mut st);
    assert!(st.moving_says().is_none() && zips(&one) == 2);
}

/// Another folder was chosen, and before that is done the question about this one gets its yes.
#[test]
fn they_dont_go_to_a_folder_that_isnt_used_any_more() {
    let (dir, mut st, id, [one, two]) = setup();
    st.choose_backup_folder(&dir.path().join("three"));
    st.move_backups();
    moved(&mut st);
    assert_eq!(st.config.save_backups.folder.as_ref(), Some(&two), "it is said, and stays");
    assert!(told(&st, "aren't all moved yet"));
    assert_eq!((zips(&one), zips(&two)), (0, 2));
    settle(&mut st);
    assert_eq!(st.backups_of(id).len(), 2);
}

/// The earlier folder is on a drive that isn't there: nothing is asked, and nothing made.
#[test]
fn nothing_is_asked_about_a_folder_that_is_away() {
    let (dir, mut st, _, [one, two]) = setup();
    st.leave_backups();
    std::fs::rename(&two, dir.path().join("kept")).unwrap();
    st.choose_backup_folder(&dir.path().join("three"));
    settle(&mut st);
    assert!(st.moving_says().is_none() && !two.exists() && zips(&one) == 2);
}
