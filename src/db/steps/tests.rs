use super::*;
use crate::model::{Art, LaunchSpec};

pub(super) const GAMES: [&str; 3] = ["Quest", "Racer", "Puzzle"];

pub(super) fn library(names: &[&str]) -> (Db, Vec<GameId>) {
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

pub(super) fn collection(id: u64, name: &str, games: &[GameId]) -> UserCollection {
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

/// All that `db` has, as another PC with the same games hears it.
pub(super) fn told(db: &Db, now: i64) -> Theirs {
    db.settle_steps(now).unwrap();
    let colls: Vec<_> = db.shared_collections().unwrap().into_iter().filter(|c| !c.gone).collect();
    let place = |f| match f {
        Field::In(id) => TheirField::In(colls.iter().position(|c| c.id == id).unwrap()),
        f => TheirField::Its(f),
    };
    let steps = db.steps().unwrap();
    let values = steps.into_iter().flat_map(|(g, v)| v.into_iter().map(move |(f, k)| (g, f, k)));
    let values = values.map(|(g, f, k)| (g, place(f), k)).collect();
    let collections = colls.iter().map(|c| TheirCollection { ids: c.ids.clone(), name: c.name.clone(), at: c.at });
    let untold = db.shared_collections().unwrap().into_iter().filter(|c| c.gone).flat_map(|c| c.ids).collect();
    Theirs { collections: collections.collect(), values, met: false, untold }
}

/// Both ask the other, until nothing changes any more.
fn speak(a: &Db, b: &Db, now: i64) {
    for round in 0.. {
        let one = a.take_steps(None, &told(b, now), now).unwrap();
        let other = b.take_steps(None, &told(a, now), now).unwrap();
        if one.is_empty() && other.is_empty() {
            return;
        }
        assert!(round < 4, "{one:?} {other:?}");
    }
}

pub(super) fn game(db: &Db, id: GameId) -> crate::model::Game {
    db.load_all().unwrap().into_iter().find(|g| g.id == id).unwrap()
}

/// (Name, games) of each collection.
pub(super) fn colls(db: &Db) -> Vec<(String, Vec<GameId>)> {
    user::load(db).into_iter().map(|c| (c.name, c.games)).collect()
}

pub(super) fn had(name: &str, games: &[GameId]) -> (String, Vec<GameId>) {
    (name.into(), games.to_vec())
}

#[test]
fn two_libraries_agree() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    a.set_favorite(ids[0], true).unwrap();
    a.set_tags(ids[0], &["Sofa".into()]).unwrap();
    b.set_favorite(ids[1], true).unwrap();
    b.set_rating(ids[1], Some(5)).unwrap();
    let e = crate::model::UserEdits {
        completion: Some(CompletionStatus::Beaten),
        user_score: Some(90),
        notes: "Key: \"well\"".into(),
        description: Some("Mine".into()),
        ..Default::default()
    };
    b.set_edits(ids[0], &e).unwrap();
    speak(&a, &b, 100);
    for db in [&a, &b] {
        let (quest, racer) = (game(db, ids[0]), game(db, ids[1]));
        assert!(quest.favorite && racer.favorite && !game(db, ids[2]).favorite);
        assert_eq!((quest.tags, racer.user_rating), (vec!["Sofa".to_string()], Some(5)));
        assert_eq!((quest.edits.completion, quest.edits.user_score), (e.completion, e.user_score));
        assert_eq!(quest.edits.notes, e.notes);
    }
    assert_eq!(game(&a, ids[0]).edits.description, None, "a description stays where it was written");

    // Taken away again on either: it stays away on both, and nothing is left behind.
    a.set_favorite(ids[1], false).unwrap();
    a.set_edits(ids[0], &Default::default()).unwrap();
    speak(&a, &b, 200);
    speak(&b, &a, 300);
    assert!(!game(&a, ids[1]).favorite && !game(&b, ids[1]).favorite);
    let left = game(&b, ids[0]).edits;
    assert_eq!(left, crate::model::UserEdits { description: Some("Mine".into()), ..Default::default() });
    assert!(game(&a, ids[0]).edits.is_empty());
}

/// The star was taken away on both long ago: it doesn't come with the switch. Nor does a hidden game change.
#[test]
fn what_isnt_there_or_is_hidden_stays_so() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    for db in [&a, &b] {
        db.set_favorite(ids[0], true).unwrap();
        db.set_favorite(ids[0], false).unwrap();
    }
    a.set_favorite(ids[1], true).unwrap();
    b.set_hidden(ids[1], true).unwrap();
    speak(&a, &b, 100);
    assert!(!game(&a, ids[0]).favorite && !game(&b, ids[0]).favorite);
    let hidden = game(&b, ids[1]);
    assert!(hidden.hidden && !hidden.favorite);
}

#[test]
fn collections_go_across() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    user::save(&a, &[collection(1, "Sofa", &ids[..2]), collection(2, "Winter", &ids[2..])]);
    // (The same, made on both before they met, and another with the number that one has there.)
    user::save(&b, &[collection(1, "Short", &ids[..1]), collection(2, "sofa", &ids[2..])]);
    speak(&a, &b, 100);
    let sofa = |db: &Db| {
        let all = colls(db);
        let mut games = all.iter().find(|c| c.0.to_lowercase() == "sofa").unwrap().1.clone();
        games.sort_unstable();
        (all.len(), games)
    };
    assert_eq!((sofa(&a), sofa(&b)), ((3, ids.clone()), (3, ids.clone())));

    // Another name, a game less, and one that is deleted here only.
    let mut mine = user::load(&a);
    mine.retain(|c| c.name != "Short");
    let one = mine.iter_mut().find(|c| c.name.to_lowercase() == "sofa").unwrap();
    one.name = "Couch".into();
    one.games.retain(|g| *g != ids[1]);
    user::save(&a, &mine);
    speak(&a, &b, 200);
    speak(&b, &a, 300);
    let names = |db: &Db| colls(db).into_iter().map(|c| c.0).collect::<Vec<_>>();
    assert_eq!(
        (names(&a), names(&b)),
        (vec!["Couch".into(), "Winter".into()], {
            let mut all = names(&b);
            all.sort_unstable();
            assert_eq!(all, ["Couch", "Short", "Winter"]);
            names(&b)
        })
    );
    for db in [&a, &b] {
        assert!(!colls(db).iter().find(|c| c.0 == "Couch").unwrap().1.contains(&ids[1]));
    }
}

/// The old name of one goes to a new one: they aren't mixed up, whichever is told first.
#[test]
fn a_new_collection_with_the_old_name_of_another() {
    for turned in [false, true] {
        let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
        user::save(&a, &[collection(1, "RPG", &ids[..1])]);
        speak(&a, &b, 100);
        let mut mine = vec![collection(1, "Role-playing", &ids[..1]), collection(2, "RPG", &ids[1..])];
        user::save(&a, &mine);
        let mut said = told(&a, 200);
        if turned {
            said.collections.reverse();
            for v in &mut said.values {
                if let TheirField::In(n) = &mut v.1 {
                    *n = 1 - *n;
                }
            }
            mine.reverse();
        }
        b.take_steps(None, &said, 200).unwrap();
        let mut all = colls(&b);
        all.sort_unstable();
        assert_eq!(all, [had("RPG", &ids[1..]), had("Role-playing", &ids[..1])]);
    }
}

/// A smart collection of the same name is another thing, and one without a game of this library isn't made.
#[test]
fn a_collection_that_has_no_place_here_stays_there() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES[..1]));
    let rule = Some(user::SmartRule { favorites: true, ..Default::default() });
    user::save(&b, &[UserCollection { id: 1, name: "Best".into(), games: vec![], rule: rule.clone() }]);
    user::save(&a, &[collection(1, "Best", &ids[..1]), collection(2, "Others", &ids[1..])]);
    b.take_steps(None, &told(&a, 100), 100).unwrap();
    let left = user::load(&b);
    assert!(left.len() == 1 && left[0].rule == rule);
}

/// The player goes back to an older Lodestar for a while, deletes a collection there and makes another one, which gets
/// its number. The other PC keeps the first and gets the second.
#[test]
fn the_number_of_a_deleted_collection_for_another_one() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    user::save(&a, &[collection(1, "Winter", &ids[..1]), collection(2, "Sofa", &ids[..2])]);
    speak(&a, &b, 100);
    user::save(&a, &[collection(1, "Winter", &ids[..1]), collection(2, "Loud", &ids[2..])]);
    speak(&a, &b, 200);
    speak(&b, &a, 300);
    let (winter, sofa, loud) = (had("Winter", &ids[..1]), had("Sofa", &ids[..2]), had("Loud", &ids[2..]));
    assert_eq!(colls(&b), [winter.clone(), sofa, loud.clone()]);
    assert_eq!(colls(&a), [winter, loud], "deleted here, and that is so");
}

/// Deleted on one PC only: what gets its name there, an older one or a new one, isn't that.
#[test]
fn the_name_of_a_deleted_collection_for_another_one() {
    let both = |ids: &[GameId]| [collection(1, "Old", &ids[..1]), collection(2, "RPG", &ids[1..])];
    let (lap, desk) = (library(&GAMES).0, library(&GAMES).0);
    let ids = library(&GAMES).1;
    user::save(&lap, &both(&ids));
    speak(&lap, &desk, 100);
    // Another one gets a new title.
    user::save(&lap, &[collection(1, "RPG", &ids[..1])]);
    speak(&lap, &desk, 200);
    assert_eq!(colls(&lap), [had("RPG", &ids[..1])]);
    assert_eq!(colls(&desk), [had("Old", &ids[..1]), had("RPG", &ids[1..])]);
    // One is made anew.
    let (lap, desk) = (library(&GAMES).0, library(&GAMES).0);
    user::save(&lap, &both(&ids));
    speak(&lap, &desk, 100);
    user::save(&lap, &[collection(1, "Old", &ids[..1]), collection(3, "RPG", &ids[..1])]);
    speak(&lap, &desk, 200);
    assert_eq!(colls(&lap), [had("Old", &ids[..1]), had("RPG", &ids[..1])]);
    assert_eq!(colls(&desk), [had("Old", &ids[..1]), had("RPG", &ids[1..]), had("RPG 2", &ids[..1])]);
    // It goes on in step, under the name each PC has for it, …
    user::save(&lap, &[collection(1, "Old", &ids[..1]), collection(3, "RPG", &ids[..2])]);
    speak(&lap, &desk, 300);
    assert_eq!(colls(&lap)[1], had("RPG", &ids[..2]));
    assert_eq!(colls(&desk)[1..], [had("RPG", &ids[1..]), had("RPG 2", &ids[..2])]);
    // … and has the player's once it can be had.
    let left = user::load(&desk).into_iter().filter(|c| c.name != "RPG").collect::<Vec<_>>();
    user::save(&desk, &left);
    speak(&lap, &desk, 400);
    assert_eq!(colls(&desk), [had("Old", &ids[..1]), had("RPG", &ids[..2])]);
    assert_eq!(colls(&lap)[1], had("RPG", &ids[..2]));
}

/// Lodestar called it "RPG 2" on one PC only, as another one has its name there. The player's own "RPG 2" isn't that.
#[test]
fn a_name_the_player_never_gave_joins_nothing() {
    for apart in [false, true] {
        let ((lap, ids), (desk, _)) = (library(&GAMES), library(&GAMES));
        user::save(&lap, &[collection(1, "RPG", &ids[..1])]);
        speak(&lap, &desk, 100);
        user::save(&lap, &[collection(2, "RPG", &ids[1..2])]);
        if !apart {
            speak(&lap, &desk, 200);
        }
        user::save(&lap, &[collection(2, "RPG", &ids[1..2]), collection(3, "RPG 2", &ids[2..])]);
        speak(&lap, &desk, 300);
        assert_eq!(colls(&lap), [had("RPG", &ids[1..2]), had("RPG 2", &ids[2..])]);
        let three = [had("RPG", &ids[..1]), had("RPG 2", &ids[1..2]), had("RPG 2 2", &ids[2..])];
        assert_eq!(colls(&desk), three);
        // A third PC has an "RPG 2" of its own.
        let third = library(&GAMES).0;
        user::save(&third, &[collection(1, "RPG 2", &ids[..1])]);
        speak(&desk, &third, 400);
        assert!(colls(&third).contains(&had("RPG 2", &ids[..1])), "{:?}", colls(&third));
        assert_eq!((colls(&third).len(), colls(&desk).len()), (4, 4));
        speak(&lap, &desk, 500);
        assert!(colls(&lap).starts_with(&[had("RPG", &ids[1..2]), had("RPG 2", &ids[2..])]), "{:?}", colls(&lap));
        // They have the player's names once those can be had.
        let left = user::load(&desk).into_iter().filter(|c| c.games != ids[..1]).collect::<Vec<_>>();
        user::save(&desk, &left);
        speak(&lap, &desk, 600);
        assert_eq!(colls(&desk), [had("RPG", &ids[1..2]), had("RPG 2", &ids[2..])]);
    }
}

/// … nor does it make another one part of the one that is called so here, or there.
#[test]
fn what_is_called_otherwise_here_stays_another_one() {
    let three = || {
        let (lap, desk) = (library(&GAMES).0, library(&GAMES).0);
        let ids = library(&GAMES).1;
        user::save(&lap, &[collection(1, "RPG", &ids[..1])]);
        speak(&lap, &desk, 100);
        user::save(&lap, &[collection(2, "RPG", &ids[1..2])]);
        speak(&lap, &desk, 200);
        assert_eq!(colls(&desk), [had("RPG", &ids[..1]), had("RPG 2", &ids[1..2])]);
        (lap, desk, ids)
    };
    // The one whose name it couldn't have is deleted, and a new one gets that name at once.
    let (lap, desk, ids) = three();
    let mut left = user::load(&desk);
    left[0] = collection(9, "RPG", &ids[2..]);
    user::save(&desk, &left);
    lap.take_steps(None, &told(&desk, 300), 300).unwrap();
    speak(&lap, &desk, 400);
    assert_eq!(colls(&lap), [had("RPG", &ids[1..2]), had("RPG 2", &ids[2..])]);
    let mut there = colls(&desk);
    there.sort_unstable();
    assert_eq!(there, [had("RPG", &ids[2..]), had("RPG 2", &ids[1..2])]);

    // A third PC only knows the later one, by the player's name for it.
    let (lap, desk, ids) = three();
    let tv = library(&GAMES).0;
    speak(&lap, &tv, 300);
    assert_eq!(colls(&tv), [had("RPG", &ids[1..2])]);
    speak(&desk, &tv, 400);
    speak(&desk, &lap, 500);
    assert_eq!(colls(&desk), [had("RPG", &ids[..1]), had("RPG 2", &ids[1..2])]);
    assert_eq!(colls(&tv), [had("RPG", &ids[1..2]), had("RPG 2", &ids[..1])]);
    assert_eq!(colls(&lap), [had("RPG", &ids[1..2])], "deleted here, and that is so");
}

/// One was deleted, another one has its name since, and a new one the name that one had: all stay what they are.
#[test]
fn a_name_that_went_on_twice_joins_nothing() {
    let ((lap, ids), (desk, _)) = (library(&GAMES), library(&GAMES));
    user::save(&lap, &[collection(1, "Winter", &ids[..1]), collection(2, "RPG", &ids[1..2])]);
    speak(&lap, &desk, 100);
    let now = [collection(1, "RPG", &ids[..1]), collection(3, "Winter", &ids[2..])];
    user::save(&lap, &now);
    speak(&lap, &desk, 200);
    assert_eq!(colls(&lap), [had("RPG", &ids[..1]), had("Winter", &ids[2..])]);
    assert_eq!(colls(&desk), [had("Winter", &ids[..1]), had("RPG", &ids[1..2]), had("Winter 2", &ids[2..])]);
}

/// Most of its games are the other PC's, and those aren't listed here any more: it is the same one all the same.
#[test]
fn a_collection_whose_games_were_set_aside_can_have_a_new_name() {
    let (db, ids) = library(&GAMES);
    user::save(&db, &[collection(1, "Sofa", &ids)]);
    db.settle_steps(100).unwrap();
    let was = db.shared_collections().unwrap().remove(0);
    for id in &ids[1..] {
        db.conn.execute("DELETE FROM games WHERE id = ?1", [id]).unwrap();
    }
    user::save(&db, &[collection(1, "Couch", &ids[..1])]);
    db.settle_steps(200).unwrap();
    assert_eq!(db.shared_collections().unwrap(), [SharedCollection { name: "Couch".into(), at: 200, ..was }]);
}

/// Apart, one PC gives a collection a new name, and the other makes one of that name: it is one, on both.
#[test]
fn two_that_get_the_same_name_are_one() {
    for first in [true, false] {
        let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
        user::save(&a, &[collection(1, "Old", &ids[..1])]);
        speak(&a, &b, 100);
        user::save(&a, &[collection(1, "RPG", &ids[..1])]);
        user::save(&b, &[collection(1, "Old", &ids[..1]), collection(2, "RPG", &ids[1..])]);
        for db in [&a, &b] {
            db.settle_steps(200).unwrap();
        }
        if first {
            speak(&a, &b, 300)
        } else {
            speak(&b, &a, 300)
        }
        for db in [&a, &b] {
            let mut all = colls(db);
            all[0].1.sort_unstable();
            assert_eq!(all, [had("RPG", &ids)]);
            assert_eq!(db.shared_collections().unwrap().len(), 1);
        }
        // Two that swap their names stay two.
        user::save(&a, &[collection(1, "RPG", &ids[..1]), collection(5, "Short", &ids[1..])]);
        speak(&a, &b, 400);
        user::save(&a, &[collection(1, "Short", &ids[..1]), collection(5, "RPG", &ids[1..])]);
        speak(&a, &b, 500);
        for db in [&a, &b] {
            let mut all = colls(db);
            all.sort_unstable();
            assert_eq!(all, [had("RPG", &ids[1..]), had("Short", &ids[..1])]);
        }
    }
}

/// A PC that means harm can't fill this library: notes don't grow without end, nor does the list of collections.
#[test]
fn what_comes_has_an_end() {
    let (db, ids) = library(&["Quest"]);
    for round in 0..20 {
        let of = |n: usize| TheirCollection {
            ids: vec![format!("{:032x}", round * 100 + n)],
            name: format!("{round}-{n}"),
            at: 5,
        };
        let collections: Vec<_> = (0..100).map(of).collect();
        let within = |n| (ids[0], TheirField::In(n), Kept::before(Value::Within(true)));
        let mut values: Vec<_> = (0..100).map(within).collect();
        let text = Value::Notes(format!("{round}").repeat(30_000));
        values.push((ids[0], TheirField::Its(Field::Notes), Kept { at: 10 + round as i64, ..Kept::before(text) }));
        db.take_steps(None, &Theirs { collections, values, met: true, ..Default::default() }, 100).unwrap();
    }
    assert_eq!(colls(&db).len(), 500);
    let notes = game(&db, ids[0]).edits.notes;
    assert!((30_000..=64 * 1024).contains(&notes.len()), "{}", notes.len());
}

/// One PC's library is put back from an old copy. What was changed on the other since isn't undone; what only that
/// library had since is told there, and comes back too.
#[test]
fn an_old_copy_of_the_library_undoes_nothing() {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    a.set_favorite(ids[0], true).unwrap();
    user::save(&a, &[collection(1, "Sofa", &ids[..1])]);
    speak(&a, &b, 100);
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("library.db");
    a.conn.execute("VACUUM INTO ?1", [copy.to_str().unwrap()]).unwrap();

    a.set_tags(ids[1], &["Loud".into()]).unwrap();
    speak(&a, &b, 200);
    b.set_favorite(ids[0], false).unwrap();
    let mut theirs = user::load(&b);
    theirs[0].games = vec![ids[2]];
    user::save(&b, &theirs);
    speak(&a, &b, 300);

    let old = Db::open(&copy).unwrap();
    assert!(game(&old, ids[0]).favorite && game(&old, ids[1]).tags.is_empty());
    speak(&old, &b, 400);
    for db in [&old, &b] {
        assert!(!game(db, ids[0]).favorite, "taken away since");
        assert_eq!(game(db, ids[1]).tags, ["Loud"]);
        assert_eq!(colls(db), [had("Sofa", &ids[2..])]);
    }
    // … and a copy from before the two ever spoke: what it has comes to what is there.
    let (new, _) = library(&GAMES);
    new.set_favorite(ids[0], true).unwrap();
    speak(&new, &b, 500);
    assert!(!game(&new, ids[0]).favorite && !game(&b, ids[0]).favorite);
}

/// Each speaks only with the next one, and all have the same in the end.
#[test]
fn three_libraries_agree() {
    let pcs: Vec<_> = (0..3).map(|_| library(&GAMES).0).collect();
    let ids: Vec<_> = pcs[0].load_all().unwrap().iter().map(|g| g.id).collect();
    for (n, db) in pcs.iter().enumerate() {
        db.set_favorite(ids[n], true).unwrap();
        user::save(db, &[collection(n as u64 + 1, "Sofa", &ids[n..=n])]);
    }
    for now in [100, 200] {
        speak(&pcs[0], &pcs[1], now);
        speak(&pcs[1], &pcs[2], now);
    }
    pcs[2].set_favorite(ids[0], false).unwrap();
    for now in [300, 400] {
        speak(&pcs[2], &pcs[1], now);
        speak(&pcs[1], &pcs[0], now);
        speak(&pcs[0], &pcs[2], now);
    }
    for db in &pcs {
        let on: Vec<bool> = ids.iter().map(|id| game(db, *id).favorite).collect();
        assert_eq!(on, [false, true, true]);
        assert_eq!((colls(db).len(), colls(db)[0].1.len()), (1, 3));
        assert_eq!(db.shared_collections().unwrap()[0].ids, pcs[0].shared_collections().unwrap()[0].ids);
    }
}
