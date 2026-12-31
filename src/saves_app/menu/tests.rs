use super::*;
use crate::model::{Game, Source};
use crate::saves::emu::Unplaced;
use crate::saves::emu::added::Hint;
use crate::saves::worker::{Folder, View};
use std::path::Path;

fn state(dir: &Path) -> AppState {
    let mut st = AppState::for_test(dir);
    st.config.save_backups.enabled = true;
    st.library.replace(vec![Game { id: 1, play_count: 1, ..Game::blank("Made-up Quest") }]);
    st
}

fn backup(created: i64, settings: bool) -> Backup {
    Backup {
        path: format!("/b/{created}.zip").into(),
        game: Default::default(),
        created,
        clock: created,
        kind: crate::saves::archive::Kind::Manual,
        size: 1,
        files: 1,
        saves_bytes: 1,
        newer: false,
        list: String::new(),
        settings,
        partial: false,
        store_name: String::new(),
        console: String::new(),
        roots: vec![],
        save_roots: vec![],
        by_name: vec![],
        other_pc: false,
        may_go: false,
    }
}

fn found() -> Vec<Folder> {
    vec![Folder { path: "/p".into(), files: 1, bytes: 1 }]
}

/// The menu of a game that looks like this: its entries by group, and the one wanted.
fn menu(st: &mut AppState, view: View) -> (Vec<Vec<String>>, Option<String>) {
    st.saves.page_view = Some((1, Some(view)));
    said(&st.saves_menu(1))
}

fn said(m: &SavesMenu) -> (Vec<Vec<String>>, Option<String>) {
    let labels = |g: &Vec<Entry>| g.iter().map(|e| e.label.clone()).collect();
    (m.groups.iter().map(labels).collect(), m.wanted.as_ref().map(|e| e.label.clone()))
}

const CHOICES: &str = "Save folders and choices…";

#[test]
fn only_what_makes_sense_is_offered() {
    let t = tempfile::tempdir().unwrap();
    let mut st = state(t.path());
    let two = || vec![backup(9, false), backup(7, false)];
    let changed = |changed| View { folders: found(), backups: two(), changed: Some(changed), ..Default::default() };
    let all: &[&[&str]] = &[&["Back up now", "Restore latest…", "All backups (2)…"], &[CHOICES]];
    // Backed up; changed since, which the next play backs up.
    assert_eq!(menu(&mut st, changed(false)), (all.iter().map(|g| owned(g)).collect(), None));
    assert_eq!(menu(&mut st, changed(true)), (all.iter().map(|g| owned(g)).collect(), None));
    // Never backed up.
    let never = || View { folders: found(), ..Default::default() };
    assert_eq!(menu(&mut st, never()), (vec![owned(&["Back up now"]), owned(&[CHOICES])], None));
    // … and by nothing but the player: asked for.
    st.config.save_backups.set_when(When::ByHand);
    assert_eq!(menu(&mut st, changed(false)).1, None);
    assert_eq!(menu(&mut st, changed(true)).1.as_deref(), Some("Back up now"));
    assert_eq!(menu(&mut st, never()).1.as_deref(), Some("Back up now"));
    // Only in the backups: nothing to back up.
    let gone = |settings| View { known: true, backups: vec![backup(7, settings)], ..Default::default() };
    let bring = vec![owned(&["Restore latest…", "All backups (1)…"]), owned(&[CHOICES])];
    assert_eq!(menu(&mut st, gone(false)), (bring.clone(), Some("Restore saves".into())));
    assert_eq!(menu(&mut st, gone(true)), (bring, Some("Restore settings".into())));
    // It isn't known where it saves.
    let folder = (vec![owned(&[CHOICES])], Some("Add folder…".to_string()));
    assert_eq!(menu(&mut st, View::default()), folder);
    let unplaced = |hint| View { unplaced: Some(Unplaced::OtherNames("Made-up".into())), hint, ..Default::default() };
    assert_eq!(menu(&mut st, unplaced(None)), (folder.0.clone(), None), "nothing they could add");
    let hint = |file| Some(Hint { text: String::new(), file });
    assert_eq!(menu(&mut st, unplaced(hint(false))), folder);
    assert_eq!(menu(&mut st, unplaced(hint(true))).1.as_deref(), Some("Add file…"));
}

fn owned(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Switched off, streamed or not here: nothing.
#[test]
fn a_game_with_nothing_to_do_has_no_menu() {
    let t = tempfile::tempdir().unwrap();
    let mut st = state(t.path());
    let view = View { folders: found(), backups: vec![backup(7, false)], ..Default::default() };
    assert!(!menu(&mut st, view.clone()).0.is_empty());
    st.config.save_backups.enabled = false;
    assert_eq!(menu(&mut st, view), (vec![], None));
    st.config.save_backups.enabled = true;
    st.library.replace(vec![Game { id: 1, source: Source::Moonlight, ..Game::blank("Made-up Quest") }]);
    st.saves.page_view = None;
    assert_eq!(st.save_status(1), Some(SaveStatus::Streamed));
    assert!(st.saves_menu(1).is_empty() && st.saves_menu(1).wanted.is_none());
    assert!(st.saves_menu(99).is_empty(), "a game that is gone");
}

/// While a backup or a restore runs, what can't be done is there with the reason.
#[test]
fn what_has_to_wait_says_why() {
    let t = tempfile::tempdir().unwrap();
    let mut st = state(t.path());
    let view = View { folders: found(), backups: vec![backup(7, false)], ..Default::default() };
    st.saves.page_view = Some((1, Some(view)));
    let waits = |st: &AppState| st.saves_menu(1).groups.concat().iter().map(|e| e.waits).collect::<Vec<_>>();
    assert_eq!(waits(&st), [None; 4]);
    st.launcher.pretend_running(1);
    assert_eq!(waits(&st), [None, Some(GAME_RUNS), None, None], "it can still be backed up");
    st.launcher.pretend_stopped(1);
    st.saves.restoring = Some(1);
    assert_eq!(waits(&st), [Some(BUSY), Some(BUSY), None, None]);
}

#[test]
fn a_backup_folder_that_isnt_there_can_be_changed() {
    let t = tempfile::tempdir().unwrap();
    let mut st = state(t.path());
    let away = View { away: true, folders: found(), ..Default::default() };
    let ways = owned(&["Choose another folder…", "Start again here"]);
    assert_eq!(menu(&mut st, away), (vec![ways, owned(&[CHOICES])], None));
}

/// The player uses save backups, the sync with another PC, both or neither, and switches them while the page is open.
#[test]
fn it_is_there_for_whoever_uses_backups_or_the_sync() {
    use crate::db::sharing::SavesWith;
    use crate::sharing::identity::Identity;
    let t = tempfile::tempdir().unwrap();
    let mut st = state(t.path());
    st.config.sharing.enabled = true;
    let key = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    st.db.add_paired_pc(&key, "Laptop", "", 1).unwrap();
    st.sharing.pcs = st.db.paired_pcs().unwrap();
    let seen = |st: &mut AppState, backups: bool, sync: SavesWith, made: Vec<Backup>| {
        st.config.save_backups.enabled = backups;
        st.sharing.pcs[0].saves = sync;
        let (groups, wanted) = menu(st, View { folders: found(), backups: made, ..View::default() });
        (groups.concat(), wanted, st.save_status(1).unwrap())
    };
    let made = || vec![backup(9, false)];
    // Neither: nothing, also where copies are left.
    assert_eq!(seen(&mut st, false, SavesWith::Off, made()), (vec![], None, SaveStatus::Off));
    let all = ["Back up now", "Restore latest…", "All backups (1)…", CHOICES].map(String::from);
    for sync in [SavesWith::Off, SavesWith::Ask, SavesWith::Themselves] {
        let (entries, _, status) = seen(&mut st, true, sync, made());
        assert_eq!(entries, all);
        assert!(matches!(status, SaveStatus::BackedUp { .. }));
    }
    // The sync alone: nothing backs up, and the copies it keeps are there.
    assert_eq!(seen(&mut st, false, SavesWith::Ask, made()), (all[1..].to_vec(), None, SaveStatus::Synced));
    assert_eq!(seen(&mut st, false, SavesWith::Themselves, vec![]).0, [CHOICES]);
    // Sharing is off altogether.
    st.config.sharing.enabled = false;
    assert_eq!(seen(&mut st, false, SavesWith::Ask, made()).2, SaveStatus::Off);
}
