//! A folder the player added that looks wrong, from its line to the two answers. Made-up games in a test
//! home.

use super::doubt::Folders;
use super::restore_tests::{World, put, world};
use super::tests::settle;
use super::*;
use crate::history::{Ended, Session};
use crate::saves::find::doubt::{Doubt, Why};
use crate::saves::find::known::Judged;

/// "Made-up Valley" with only settings in the folder the player added, backed up, and played for an hour
/// twice since.
fn odd_folder() -> (World, GameId, PathBuf) {
    let mut w = world(&["<winAppData>/Valley"]);
    let odd = w.home.join("Games/Odd");
    put(&odd.join("GameUserSettings.ini"), b"volume=3");
    let id = w.game(&w.home.join("prefix"), None);
    w.st.add_own_save_folder(id, odd.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    played(&mut w, id, 1);
    (w, id, odd)
}

fn played(w: &mut World, id: GameId, hours: i64) {
    let started = crate::model::now_unix() + hours * 3600;
    w.st.history.push(Session { game: id, started, secs: 3600, ended: Ended::Closed });
}

fn look(w: &mut World, id: GameId) -> Option<Doubt> {
    w.st.look_for_page(id);
    settle(&mut w.st);
    w.st.folder_doubt(id).cloned()
}

#[test]
fn the_page_says_it_once_the_game_was_played_enough() {
    let (mut w, id, odd) = odd_folder();
    assert_eq!(look(&mut w, id), None);
    // The page stays open: it looks again after the play.
    played(&mut w, id, 3);
    assert_eq!(look(&mut w, id), Some(Doubt { folder: odd, why: Why::Settings }));
    let backups = w.st.backups_of(id).len();
    w.back_up(id, Kind::AfterPlay);
    assert!(w.st.save_status(id).unwrap().backed_up(), "it is still backed up");
    assert_eq!(w.st.backups_of(id).len(), backups);
    // Not while a game runs, any game.
    w.st.launcher.pretend_running(id + 1);
    assert_eq!(w.st.folder_doubt(id), None);
    assert!(w.st.folder_check(w.st.library.get(id).unwrap()).busy);
}

/// Another game still runs when this one ends: its page says it once that one ends too.
#[test]
fn the_page_looks_once_nothing_runs() {
    let (mut w, id, _) = odd_folder();
    assert_eq!(look(&mut w, id), None);
    w.st.launcher.pretend_running(id + 1);
    played(&mut w, id, 3);
    assert_eq!(look(&mut w, id), None);
    w.st.launcher.pretend_ended(id + 1);
    assert!(look(&mut w, id).is_some());
}

#[test]
fn its_right_is_kept_until_the_folder_is_removed() {
    let (mut w, id, odd) = odd_folder();
    played(&mut w, id, 3);
    assert!(look(&mut w, id).is_some());
    w.st.folder_is_right(id, odd.clone());
    assert_eq!(w.st.folder_doubt(id), None);
    settle(&mut w.st);
    played(&mut w, id, 5);
    assert_eq!(look(&mut w, id), None);
    let kept = toml::to_string(&w.st.config).unwrap();
    let read: crate::config::Config = toml::from_str(&kept).unwrap();
    assert_eq!(read.save_backups.fine, std::slice::from_ref(&odd));
    assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&odd), "nothing else changes");
    w.st.remove_own_save_folder(id, &odd);
    assert!(w.st.config.save_backups.fine.is_empty());
    assert!(!toml::to_string(&w.st.config).unwrap().contains("fine"));
}

#[test]
fn another_folder_takes_its_place_and_nothing_is_lost() {
    let (mut w, id, odd) = odd_folder();
    played(&mut w, id, 3);
    assert!(look(&mut w, id).is_some());
    let backups = w.st.backups_of(id);
    let new = w.home.join("Games/Right");
    put(&new.join("slot.sav"), b"saved");
    // The same one again changes nothing.
    w.st.replace_own_save_folder(id, &odd, odd.clone());
    assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&odd));
    // Nor one that is never backed up.
    let backups_at = w.st.config.save_backups.folder(&w.st.paths);
    for never in [w.st.paths.home.clone(), "/".into(), backups_at, w.st.paths.data_dir.join("x")] {
        w.st.replace_own_save_folder(id, &odd, never);
        assert_eq!(w.st.own_save_folders(id), std::slice::from_ref(&odd));
    }
    w.st.replace_own_save_folder(id, &odd, new.clone());
    settle(&mut w.st);
    assert_eq!(w.st.own_save_folders(id), [new]);
    assert_eq!(look(&mut w, id), None);
    assert!(odd.join("GameUserSettings.ini").is_file() && backups.iter().all(|b| b.path.is_file()));
}

fn ticked(w: &World, id: GameId) -> bool {
    mark_of(&w.st.saves, &w.st.config.save_backups, w.st.library.get(id).unwrap()).is_some()
}

/// Every place that shows the mark goes by the same: no tick until the folder is known to hold saves.
#[test]
fn a_folder_is_ticked_once_it_is_known_to_hold_saves() {
    let mut w = world(&["<winAppData>/Valley"]);
    let own = w.home.join("Games/Mine");
    put(&own.join("profile.dat"), b"one");
    let id = w.game(&w.home.join("prefix"), None);
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    assert_eq!(w.st.new_folders(id), ["Not sure yet that these are saves: 1 file, newest from today"]);
    assert_eq!(w.st.unsure_folder(id), None, "that is said of what is backed up");
    w.back_up(id, Kind::Manual);
    assert!(w.st.save_status(id).unwrap().backed_up(), "backed up all the same");
    assert!(w.st.new_folders(id).is_empty());
    assert_eq!((w.st.folders(id), w.st.unsure_folder(id)), (Folders::Unsure(Some(&own)), Some(own.as_path())));
    assert!(!ticked(&w, id));
    // Played for the last hour, and written then: by itself, with no page open.
    w.st.saves.page_view = None;
    w.st.saves.view = None;
    played(&mut w, id, -1);
    settle(&mut w.st);
    settle(&mut w.st);
    assert_eq!(w.st.folders(id), Folders::Right);
    assert!(ticked(&w, id) && w.st.unsure_folder(id).is_none());
}

/// After an update, or a restart: a folder added before is judged by the backups and plays there are.
#[test]
fn folders_added_before_are_judged_when_lodestar_starts() {
    let mut w = world(&["<winAppData>/Valley"]);
    let (own, id) = (w.home.join("Games/Mine"), w.game(&w.home.join("prefix"), None));
    put(&own.join("slot1.sav"), b"one");
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    w.st.saves = SavesState::default();
    assert!(!ticked(&w, id), "nothing is known yet");
    // Also while a game runs.
    w.st.launcher.pretend_running(id + 1);
    w.st.count_saves();
    settle(&mut w.st);
    settle(&mut w.st);
    assert!(ticked(&w, id));
    w.st.launcher.pretend_ended(id + 1);
    // The folder is gone (its drive is away): its backups say it.
    std::fs::rename(&own, w.home.join("Games/Away")).unwrap();
    w.st.saves = SavesState::default();
    w.st.count_saves();
    settle(&mut w.st);
    settle(&mut w.st);
    assert!(ticked(&w, id));
}

#[test]
fn its_right_ticks_at_once_and_a_folder_in_its_place_is_judged_anew() {
    let mut w = world(&["<winAppData>/Valley"]);
    let (own, id) = (w.home.join("Games/Mine"), w.game(&w.home.join("prefix"), None));
    put(&own.join("profile.dat"), b"one");
    w.st.add_own_save_folder(id, own.clone());
    settle(&mut w.st);
    w.back_up(id, Kind::Manual);
    assert!(!ticked(&w, id));
    w.st.folder_is_right(id, own.clone());
    assert!(ticked(&w, id), "at once");
    settle(&mut w.st);
    assert!(ticked(&w, id));
    let new = w.home.join("Games/Other");
    put(&new.join("other.dat"), b"one");
    w.st.replace_own_save_folder(id, &own, new.clone());
    assert!(!ticked(&w, id));
    settle(&mut w.st);
    assert_eq!(w.st.folders(id), Folders::Unsure(Some(&new)));
    // Removed: only what Lodestar finds itself is left.
    w.st.remove_own_save_folder(id, &new);
    assert_eq!(w.st.folders(id), Folders::Right);
}

/// One that looks wrong has no tick anywhere, not in the lists either.
#[test]
fn a_wrong_folder_is_never_ticked() {
    let (mut w, id, _) = odd_folder();
    played(&mut w, id, 3);
    assert!(look(&mut w, id).is_some());
    assert!(!ticked(&w, id));
    w.st.launcher.pretend_running(id + 1);
    assert_eq!(w.st.folders(id), Folders::Unsure(None), "nor while a game runs");
}

/// Judged while a game runs, a folder is only not known; that it looks wrong is found once none runs, though
/// the play that ended was another game's or none was noted.
#[test]
fn a_folder_judged_while_a_game_runs_is_judged_again() {
    let (mut w, id, _) = odd_folder();
    w.st.launcher.pretend_running(id + 1);
    played(&mut w, id, 3);
    settle(&mut w.st);
    settle(&mut w.st);
    assert!(matches!(w.st.folders(id), Folders::Unsure(Some(_))));
    w.st.launcher.pretend_ended(id + 1);
    w.st.poll_saves();
    settle(&mut w.st);
    assert!(matches!(w.st.folders(id), Folders::Wrong(_)));
}

/// An answer about other folders than the game has now doesn't count.
#[test]
fn an_old_answer_is_not_taken_for_a_new_folder() {
    let (mut w, id, odd) = odd_folder();
    let old = vec![(id, vec![odd.clone()], Judged::Right)];
    w.st.folders_judged(old.clone(), true);
    assert_eq!(w.st.folders(id), Folders::Right);
    let new = w.home.join("Games/Other");
    put(&new.join("other.dat"), b"one");
    w.st.replace_own_save_folder(id, &odd, new);
    w.st.folders_judged(old, true);
    assert_eq!(w.st.folders(id), Folders::Unsure(None));
}
