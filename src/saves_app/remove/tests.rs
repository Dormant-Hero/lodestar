//! "Remove this backup?" as the pages ask it. Made-up games in a test home.

use super::super::tests::{game, settle};
use super::*;

/// "Made-up Quest" with two backups.
fn setup() -> (tempfile::TempDir, AppState, GameId) {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let id = game(&mut st);
    let saves = dir.path().join("home/quest-saves");
    let key = st.config.save_backups.key(&st.library.games[0]);
    st.config.save_backups.own.insert(key, vec![saves.clone()]);
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
    for n in ["one", "two, longer"] {
        crate::test_support::write_file(&saves.join("a.sav"), n.as_bytes());
        st.back_up_game_saves(id);
        settle(&mut st);
    }
    st.count_saves();
    settle(&mut st);
    assert_eq!(st.backups_of(id).len(), 2);
    (dir, st, id)
}

/// The question, once all it says is known.
fn asked(st: &mut AppState, path: &Path) -> Question {
    st.ask_remove(path);
    for _ in 0..500 {
        st.poll_saves();
        if let Some(q) = st.remove_question().filter(|q| q.ready) {
            return q;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the question isn't ready: {:?}", st.remove_question());
}

#[test]
fn it_is_asked_first_and_says_when_it_is_the_last() {
    let (_dir, mut st, id) = setup();
    st.look_at_saves(id);
    settle(&mut st);
    let b = st.backups_of(id).remove(0);
    let q = asked(&mut st, &b.path);
    assert_eq!(q.name, "Made-up Quest");
    assert!(q.text.contains("Made-up Quest") && q.text.contains(&when_in_text(b.created)), "{}", q.text);
    assert!(q.text.contains("can't be brought back") && !q.text.contains("only backup"), "{}", q.text);
    // No, and nothing was removed.
    st.keep_asked();
    settle(&mut st);
    assert!(st.remove_question().is_none() && b.path.is_file());
    st.remove_asked(&q);
    settle(&mut st);
    assert!(b.path.is_file(), "a question that was closed isn't answered");
    // Yes.
    let q = asked(&mut st, &b.path);
    st.remove_asked(&q);
    settle(&mut st);
    assert!(!b.path.exists());
    assert_eq!(st.backups_of(id).len(), 1, "the lists know");
    let shown = st.saves.view.as_ref().and_then(|(_, v)| v.as_ref()).unwrap();
    assert_eq!(shown.backups.len(), 1);
    // The last one says so.
    let last = st.backups_of(id).remove(0);
    let q = asked(&mut st, &last.path);
    assert!(q.text.contains("It is the only backup of this game."), "{}", q.text);
    st.remove_asked(&q);
    settle(&mut st);
    assert!(st.backups_of(id).is_empty() && !last.path.exists());
    assert!(st.backup_folder_away(None).is_none(), "the backup folder isn't taken for one that is away");
}

/// Two removed one right after the other: the second is the last by then, whatever the lists show still.
#[test]
fn the_second_of_two_is_known_to_be_the_last() {
    let (_dir, mut st, id) = setup();
    let all = st.backups_of(id);
    let q = asked(&mut st, &all[0].path);
    assert!(!q.text.contains("only backup"), "{}", q.text);
    st.remove_asked(&q);
    st.ask_remove(&all[1].path);
    assert!(st.remove_question().unwrap().text.contains("It is the only backup of this game."));
    st.keep_asked();
    settle(&mut st);
    assert_eq!(st.backups_of(id).len(), 1);
}

/// The one with the saves, when the others have only settings.
#[test]
fn the_last_with_the_saves_says_so() {
    let (_dir, st, id) = setup();
    let mut all = st.backups_of(id);
    assert_eq!(last_note(&all, &all[0], false), None);
    all[1].settings = true;
    assert!(last_note(&all, &all[0], false).unwrap().contains("only backup with this game's saves"));
    assert_eq!(last_note(&all, &all[1], false), None);
}

#[test]
fn a_backup_that_is_being_restored_cant_be_removed() {
    let (_dir, mut st, id) = setup();
    let all = st.backups_of(id);
    let q = asked(&mut st, &all[1].path);
    st.restore_saves(id, all[1].path.clone());
    st.remove_asked(&q);
    assert!(st.remove_question().is_none(), "the question asked before it");
    st.ask_remove(&all[1].path);
    assert!(st.remove_question().is_none());
    settle(&mut st);
    assert!(all[1].path.is_file());
    // Once it is back, it can.
    let q = asked(&mut st, &all[1].path);
    st.remove_asked(&q);
    settle(&mut st);
    assert!(!all[1].path.exists() && all[0].path.is_file());
}
