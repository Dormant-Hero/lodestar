//! A folder the player added that looks wrong, from its line to the two answers. Made-up games in a test
//! home.

use super::restore_tests::{World, put, world};
use super::tests::settle;
use super::*;
use crate::history::{Ended, Session};
use crate::saves::find::doubt::{Doubt, Why};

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
    assert_eq!(w.st.folder_check(w.st.library.get(id).unwrap()), None);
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
