use super::*;
use crate::model::{Art, LaunchSpec};

const GAMES: [&str; 3] = ["Quest", "Racer", "Puzzle"];

fn library(names: &[&str]) -> (Db, Vec<GameId>) {
    let mut db = Db::open_memory().unwrap();
    let ids = names
        .iter()
        .map(|n| db.add_manual(n, LaunchSpec::Url("made-up://quest".into()), Art::default()).unwrap())
        .collect();
    (db, ids)
}

fn kept(db: &Db, game: GameId, field: Field) -> Option<Kept> {
    db.steps().unwrap().get(&game).and_then(|v| v.get(&field)).cloned()
}

fn collection(id: u64, name: &str, games: &[GameId]) -> UserCollection {
    UserCollection { id, name: name.into(), games: games.to_vec(), rule: None }
}

/// What was there before has no time; what comes after has, whoever wrote it.
#[test]
fn every_change_gets_its_time() {
    let (db, ids) = library(&["Quest", "Racer"]);
    db.set_favorite(ids[0], true).unwrap();
    db.set_rating(ids[0], Some(4)).unwrap();
    assert!(db.settle_steps(100).unwrap());
    assert_eq!(kept(&db, ids[0], Field::Favourite), Some(Kept::before(Value::Favourite(true))));
    assert_eq!(kept(&db, ids[0], Field::Stars), Some(Kept::before(Value::Stars(Some(4)))));
    assert!(!db.steps().unwrap().contains_key(&ids[1]), "the player did nothing with it");
    assert!(!db.settle_steps(200).unwrap(), "nothing changed");

    db.set_favorite(ids[0], false).unwrap();
    db.set_tags(ids[1], &["Sofa".into()]).unwrap();
    let mut e = db.load_all().unwrap().into_iter().find(|g| g.id == ids[1]).unwrap().edits;
    (e.completion, e.user_score, e.notes) = (Some(CompletionStatus::OnHold), Some(85), "Key: well".into());
    db.set_edits(ids[1], &e).unwrap();
    assert!(db.settle_steps(300).unwrap());
    let at = |value| Some(Kept { at: 300, ..Kept::before(value) });
    assert_eq!(kept(&db, ids[0], Field::Favourite), at(Value::Favourite(false)));
    assert_eq!(kept(&db, ids[1], Field::Tags), at(Value::Tags(vec!["Sofa".into()])));
    assert_eq!(kept(&db, ids[1], Field::Completion), at(Value::Completion(Some(CompletionStatus::OnHold))));
    assert_eq!(kept(&db, ids[1], Field::Score), at(Value::Score(Some(85))));
    assert_eq!(kept(&db, ids[1], Field::Notes), at(Value::Notes("Key: well".into())));

    e.notes = "Key: found".into();
    db.set_edits(ids[1], &e).unwrap();
    // (This PC's clock went back.)
    db.settle_steps(50).unwrap();
    let notes = kept(&db, ids[1], Field::Notes).unwrap();
    assert_eq!((notes.value, notes.at, notes.after.len()), (Value::Notes("Key: found".into()), 301, 1));
}

#[test]
fn a_place_in_a_collection_is_a_value_too() {
    let (db, ids) = library(&GAMES);
    user::save(&db, &[collection(1, "Sofa", &ids[..2])]);
    db.settle_steps(100).unwrap();
    let sofa = db.shared_collections().unwrap().remove(0);
    assert_eq!((sofa.id, sofa.name.as_str(), sofa.at, sofa.gone, sofa.ids.len()), (1, "Sofa", 0, false, 1));
    assert_eq!(kept(&db, ids[0], Field::In(1)), Some(Kept::before(Value::Within(true))));

    user::save(&db, &[collection(1, "Couch", &ids[1..]), collection(2, "New", &[])]);
    assert!(db.settle_steps(200).unwrap());
    let at = |on| Some(Kept { at: 200, ..Kept::before(Value::Within(on)) });
    assert_eq!(kept(&db, ids[0], Field::In(1)), at(false));
    assert_eq!(kept(&db, ids[2], Field::In(1)), at(true));
    let both = db.shared_collections().unwrap();
    assert_eq!(both[0], SharedCollection { name: "Couch".into(), at: 200, ..sofa });
    assert_eq!((both[1].name.as_str(), both[1].at), ("New", 200));
    assert_ne!(both[0].ids, both[1].ids);
    assert!(!db.settle_steps(300).unwrap());

    // (A smart one is a rule, and isn't told of.)
    let rule = Some(user::SmartRule { favorites: true, ..Default::default() });
    let smart = UserCollection { id: 3, name: "Stars".into(), games: vec![], rule };
    user::save(&db, &[collection(1, "Couch", &ids[1..]), collection(2, "New", &[]), smart]);
    assert!(!db.settle_steps(400).unwrap());
}

/// It is remembered that it is gone, and its number isn't given to another. Undo brings the same one back.
#[test]
fn a_deleted_collection_is_known_as_gone() {
    let (db, ids) = library(&["Quest"]);
    let sofa = [collection(1, "Sofa", &ids)];
    user::save(&db, &sofa);
    db.settle_steps(100).unwrap();
    let was = db.shared_collections().unwrap().remove(0);
    user::save(&db, &[]);
    assert!(db.settle_steps(200).unwrap());
    assert!(db.shared_collections().unwrap()[0].gone);
    assert_eq!(kept(&db, ids[0], Field::In(1)), None);
    assert_eq!(user::new_id(&db, &[]), 2);
    user::save(&db, &sofa);
    assert!(db.settle_steps(300).unwrap());
    assert_eq!(db.shared_collections().unwrap(), std::slice::from_ref(&was));
    assert_eq!(kept(&db, ids[0], Field::In(1)).unwrap().value, Value::Within(true));
    // (An older Lodestar gave the number to a new one.)
    user::save(&db, &[]);
    db.settle_steps(400).unwrap();
    user::save(&db, &[collection(1, "Winter", &[])]);
    db.settle_steps(500).unwrap();
    let mut both = db.shared_collections().unwrap();
    let (old, new) = (both.remove(1), both.remove(0));
    assert!(new.name == "Winter" && new.ids != was.ids && !new.gone);
    assert_eq!(old, SharedCollection { id: 2, gone: true, ..was }, "and the first one is still known as gone");
}

#[test]
fn values_go_with_their_game_unless_it_may_come_back() {
    let (db, ids) = library(&["Quest", "Racer"]);
    ids.iter().for_each(|id| db.set_favorite(*id, true).unwrap());
    db.settle_steps(100).unwrap();
    // (One of another PC, which is switched off now.)
    let row = format!(r#"{{"id":{}}}"#, ids[1]);
    db.conn.execute("INSERT INTO sharing_aside (source_id, row, places) VALUES ('x', ?1, '[]')", [row]).unwrap();
    ids.iter().for_each(|id| db.delete(*id).unwrap());
    db.settle_steps(200).unwrap();
    assert_eq!(db.steps().unwrap().into_keys().collect::<Vec<_>>(), [ids[1]]);
}

/// What a newer Lodestar keeps besides stays, and doesn't get in the way. Nor does a broken row of a game.
#[test]
fn what_isnt_known_is_left_alone() {
    let (db, ids) = library(&["Quest"]);
    db.settle_steps(100).unwrap();
    let new = "INSERT INTO sharing_values VALUES (?1, 'mood', '{\"is\":\"mood\",\"of\":7}', 9, '[]')";
    db.conn.execute(new, [ids[0]]).unwrap();
    db.conn.execute("UPDATE games SET edits_json = '{', tags_json = '7', user_rating = 900", []).unwrap();
    assert!(!db.settle_steps(200).unwrap());
    let there: i64 = db.conn.query_row("SELECT COUNT(*) FROM sharing_values", [], |r| r.get(0)).unwrap();
    assert_eq!((there, db.steps().unwrap().len()), (1, 0));
}
