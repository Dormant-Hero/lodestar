//! Folding one row into another: what the user set on either row stays.

use super::*;
use crate::db::Db;
use crate::model::{GameId, ScannedGame, Source};

/// The library an older version left: one game listed by Steam and again by Lutris.
fn two_copies() -> (Db, GameId, GameId) {
    let db = {
        let mut db = Db::open_memory().unwrap();
        let scan = [ScannedGame::new(Source::Steam, "100", "Hades"), ScannedGame::new(Source::Lutris, "8", "Hades")];
        db.merge_scan(&scan, &[Source::Steam, Source::Lutris]).unwrap();
        db
    };
    let all = db.load_all().unwrap();
    let id = |s: Source| all.iter().find(|g| g.source == s).unwrap().id;
    let (steam, lutris) = (id(Source::Steam), id(Source::Lutris));
    (db, steam, lutris)
}

fn hidden(db: &Db, id: GameId) -> bool {
    db.get(id).unwrap().unwrap().hidden
}

/// The user tidied the two copies by hiding the Steam one: the game they kept in view stays in
/// view when the Lutris copy folds into the Steam game.
#[test]
fn a_row_in_view_brings_the_hidden_game_back_into_view() {
    let (db, steam, lutris) = two_copies();
    db.set_hidden(steam, true).unwrap();
    db.set_favorite(lutris, true).unwrap();
    fold_same_hours(&db.conn, lutris, steam).unwrap();
    assert!(db.get(lutris).unwrap().is_none());
    assert!(!hidden(&db, steam));
    assert!(db.get(steam).unwrap().unwrap().favorite);
}

/// Hiding the extra copy doesn't hide the game, and a game both copies of which were hidden stays
/// hidden.
#[test]
fn hidden_rows_fold_as_the_user_left_them() {
    let (db, steam, lutris) = two_copies();
    db.set_hidden(lutris, true).unwrap();
    fold_into(&db.conn, lutris, steam).unwrap();
    assert!(!hidden(&db, steam));

    let (db, steam, lutris) = two_copies();
    db.set_hidden_many(&[steam, lutris], true).unwrap();
    fold_into(&db.conn, lutris, steam).unwrap();
    assert!(hidden(&db, steam));
}

/// The user hid the game, and later a row of it came back for a scan (Steam left the game out
/// once, so Lutris's copy was listed again): that row being in view was no choice of the user's,
/// so the game stays hidden. The same for a game an add-on claims again.
#[test]
fn a_row_that_came_back_after_the_hide_leaves_the_game_hidden() {
    let (db, steam, lutris) = two_copies();
    db.set_hidden(steam, true).unwrap();
    db.conn.execute("UPDATE games SET modified = added - 3600 WHERE id = ?1", [steam]).unwrap();
    fold_same_hours(&db.conn, lutris, steam).unwrap();
    assert!(hidden(&db, steam));

    let (db, steam, lutris) = two_copies();
    db.set_hidden(steam, true).unwrap();
    db.conn.execute("UPDATE games SET modified = added - 3600 WHERE id = ?1", [steam]).unwrap();
    fold_claimed(&db.conn, lutris, steam).unwrap();
    assert!(hidden(&db, steam));
}
