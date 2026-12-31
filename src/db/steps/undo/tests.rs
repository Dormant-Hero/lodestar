use super::super::tests::{GAMES, collection, colls, game, had, library, told};
use super::*;
use crate::db::sharing::tests::key;

const DAY: i64 = 24 * 3600;

/// `a` tells `b`, which has it switched on for that PC (its number there is 1).
fn tell(a: &Db, b: &Db, now: i64) -> Changed {
    b.take_steps(Some(1), &told(a, now), now).unwrap()
}

fn two() -> (Db, Db, Vec<GameId>) {
    let ((a, ids), (b, _)) = (library(&GAMES), library(&GAMES));
    b.add_paired_pc(&key(), "Desktop", "", 1).unwrap();
    b.keep_in_step(1, true).unwrap();
    (a, b, ids)
}

#[test]
fn what_came_first_can_be_taken_back() {
    let (a, b, ids) = two();
    for id in &ids[..2] {
        a.set_favorite(*id, true).unwrap();
    }
    b.set_favorite(ids[1], true).unwrap();
    a.set_tags(ids[0], &["Sofa".into()]).unwrap();
    a.set_rating(ids[2], Some(4)).unwrap();
    b.set_tags(ids[0], &["Mine".into()]).unwrap();
    user::save(&a, &[collection(1, "Couch", &ids[..2]), collection(2, "Both", &ids[2..])]);
    user::save(&b, &[collection(7, "Both", &ids[..1])]);
    assert_eq!(b.came_first(1, 100).unwrap(), None);
    tell(&a, &b, 100);
    let came = Came { favourites: 1, collections: 1, games: 2, names: 0 };
    assert_eq!(b.came_first(1, 100).unwrap(), Some(came.clone()));
    // What comes later isn't part of it.
    a.set_favorite(ids[2], true).unwrap();
    tell(&a, &b, 200);
    assert_eq!(b.came_first(1, 200 + DAY).unwrap(), Some(came));

    assert!(b.take_back(1, 300).unwrap());
    let is = |n: usize| game(&b, ids[n]);
    assert!(!is(0).favorite && is(1).favorite && is(2).favorite);
    assert_eq!((is(0).tags, is(2).user_rating), (vec!["Mine".to_string()], None));
    assert_eq!(colls(&b), [had("Both", &ids[..1])]);
    assert!(!b.paired_pcs().unwrap()[0].in_step);
    assert_eq!(b.came_first(1, 300).unwrap(), None);
    assert!(!b.take_back(1, 300).unwrap(), "once");

    // The other PC loses nothing by it, also when it is switched on again: then all of it comes once more.
    b.keep_in_step(1, true).unwrap();
    assert!(a.take_steps(None, &told(&b, 400), 400).unwrap().values.iter().all(|v| v.3 != Value::Favourite(false)));
    assert!(game(&a, ids[0]).favorite);
    tell(&a, &b, 400);
    assert!(is(0).favorite);
    let mut all = colls(&b);
    all.sort_unstable();
    assert_eq!(all[1], had("Couch", &ids[..2]));
}

/// What the player did with it since then is theirs.
#[test]
fn what_was_changed_since_stays() {
    let (a, b, ids) = two();
    a.set_rating(ids[0], Some(4)).unwrap();
    a.set_rating(ids[1], Some(2)).unwrap();
    user::save(&a, &[collection(1, "Couch", &ids[..2])]);
    tell(&a, &b, 100);
    b.set_rating(ids[0], Some(5)).unwrap();
    let mut mine = user::load(&b);
    mine[0].games.push(ids[2]);
    user::save(&b, &mine);
    assert!(b.take_back(1, 200).unwrap());
    assert_eq!((game(&b, ids[0]).user_rating, game(&b, ids[1]).user_rating), (Some(5), None));
    assert_eq!(colls(&b), [had("Couch", &ids[2..])], "one the player put a game in");
}

/// A collection that came goes with all that came to it since, whatever it is called by now.
#[test]
fn a_collection_that_came_goes_as_a_whole() {
    let (a, b, ids) = two();
    user::save(&a, &[collection(1, "Sofa", &ids[..2])]);
    tell(&a, &b, 100);
    user::save(&a, &[collection(1, "Couch", &ids)]);
    a.set_favorite(ids[0], true).unwrap();
    tell(&a, &b, 200);
    assert_eq!(colls(&b), [had("Couch", &ids)]);
    assert_eq!(b.came_first(1, 200).unwrap(), Some(Came { collections: 1, ..Default::default() }));
    assert!(b.take_back(1, 300).unwrap());
    assert!(colls(&b).is_empty() && game(&b, ids[0]).favorite, "a star that came later is none of it");
}

/// Only how it is written is different.
#[test]
fn another_name_is_counted_too() {
    let (a, b, ids) = two();
    user::save(&a, &[collection(1, "sofa", &ids[..1])]);
    user::save(&b, &[collection(1, "Sofa", &ids[..1])]);
    tell(&a, &b, 100);
    assert_eq!(b.came_first(1, 100).unwrap(), Some(Came { names: 1, ..Default::default() }));
}

/// The first time two PCs speak, what the new one has stays, also when the other one shared with others before. From
/// then on the later change counts.
#[test]
fn a_new_pc_loses_nothing_the_first_time() {
    let (a, b, ids) = two();
    a.set_favorite(ids[0], true).unwrap();
    a.settle_steps(100).unwrap();
    a.set_favorite(ids[0], false).unwrap();
    b.set_favorite(ids[0], true).unwrap();
    let desk = b.paired_pcs().unwrap().remove(0).key;
    assert!(!b.has_met(&desk).unwrap());
    assert!(tell(&a, &b, 200).is_empty() && b.has_met(&desk).unwrap());
    assert!(game(&b, ids[0]).favorite);
    a.take_steps(None, &told(&b, 300), 300).unwrap();
    assert!(game(&a, ids[0]).favorite);
    a.set_favorite(ids[0], false).unwrap();
    tell(&a, &b, 400);
    assert!(!game(&b, ids[0]).favorite);
    // An old copy of that library is put back: the other PC knows better.
    let (a, b, ids) = two();
    a.set_favorite(ids[0], true).unwrap();
    a.settle_steps(100).unwrap();
    a.set_favorite(ids[0], false).unwrap();
    b.set_favorite(ids[0], true).unwrap();
    b.take_steps(Some(1), &Theirs { met: true, ..told(&a, 200) }, 200).unwrap();
    assert!(!game(&b, ids[0]).favorite);
}

/// The window doesn't let it in now: nothing is different, and it can come later.
#[test]
fn it_comes_only_when_the_window_lets_it() {
    let (a, b, ids) = two();
    a.set_favorite(ids[0], true).unwrap();
    let theirs = told(&a, 100);
    assert_eq!(b.take_steps_when(Some(1), &theirs, None, 100, || false).unwrap(), None);
    assert!(!game(&b, ids[0]).favorite && b.came_first(1, 100).unwrap().is_none());
    assert_eq!(b.take_steps_when(Some(1), &theirs, None, 100, || true).unwrap().unwrap().0.values.len(), 1);
    assert!(b.take_steps_when(Some(1), &theirs, None, 100, || panic!("there is nothing to see")).unwrap().is_some());
}

#[test]
fn it_can_be_taken_back_for_a_week() {
    let (a, b, ids) = two();
    a.set_favorite(ids[0], true).unwrap();
    tell(&a, &b, 100);
    assert!(b.came_first(1, 100 + 7 * DAY).unwrap().is_some());
    assert!(b.came_first(1, 101 + 7 * DAY).unwrap().is_none());
    assert!(!b.take_back(1, 102 + 7 * DAY).unwrap());
    assert!(game(&b, ids[0]).favorite);
}

/// Nothing came the first time: what the player does on the other PC later is no news to take back. And switched off by
/// the player, all stays.
#[test]
fn only_the_first_list_counts() {
    let (a, b, ids) = two();
    assert!(tell(&a, &b, 100).is_empty());
    a.set_favorite(ids[0], true).unwrap();
    assert!(!tell(&a, &b, 200).is_empty());
    assert_eq!(b.came_first(1, 200).unwrap(), None);
    b.keep_in_step(1, false).unwrap();
    b.keep_in_step(1, true).unwrap();
    a.set_favorite(ids[1], true).unwrap();
    tell(&a, &b, 300);
    assert_eq!(b.came_first(1, 300).unwrap(), Some(Came { favourites: 1, ..Default::default() }));
    b.keep_in_step(1, true).unwrap();
    assert!(b.came_first(1, 300).unwrap().is_some(), "it was on already");
    b.keep_in_step(1, false).unwrap();
    assert_eq!(b.came_first(1, 300).unwrap(), None);
    assert!(game(&b, ids[1]).favorite);
    // Off: nothing is taken in, however late it comes.
    a.set_favorite(ids[2], true).unwrap();
    assert!(tell(&a, &b, 400).is_empty() && !game(&b, ids[2]).favorite);
}

/// One that came, and one of the player's that got the same name, are one: Undo leaves what the player had.
#[test]
fn a_collection_of_the_players_own_stays() {
    let (a, b, ids) = two();
    user::save(&a, &[collection(1, "RPG", &ids[..2])]);
    tell(&a, &b, 100);
    let came = user::load(&b).remove(0);
    b.settle_steps(100).unwrap();
    user::save(&a, &[collection(1, "Adventures", &ids[..2])]);
    user::save(&b, &[came, collection(20, "Adventures", &ids[1..])]);
    b.settle_steps(150).unwrap();
    assert_eq!(tell(&a, &b, 200).joined.len(), 1);
    assert_eq!(colls(&b).len(), 1);
    assert!(b.take_back(1, 300).unwrap());
    let mut left = colls(&b);
    left[0].1.sort_unstable();
    assert_eq!(left, [had("Adventures", &ids[1..])]);
}

/// Two that changed names with each other do so again.
#[test]
fn names_go_back_together() {
    let (a, b, ids) = two();
    let (short, long) = (collection(1, "Short", &ids[..1]), collection(2, "Long", &ids[1..]));
    user::save(&a, &[short.clone(), long.clone()]);
    tell(&a, &b, 100);
    b.keep_in_step(1, false).unwrap();
    user::save(&a, &[collection(1, "Long", &ids[..1]), collection(2, "Short", &ids[1..])]);
    b.keep_in_step(1, true).unwrap();
    tell(&a, &b, 200);
    assert_eq!(colls(&b), [had("Long", &ids[..1]), had("Short", &ids[1..])]);
    b.take_back(1, 300).unwrap();
    assert_eq!(colls(&b), [had("Short", &ids[..1]), had("Long", &ids[1..])]);
}

/// Taken back before the other PC has asked: the next time is the first for both, and nothing goes there.
#[test]
fn after_undo_it_is_the_first_time_again() {
    let (a, b, ids) = two();
    a.add_paired_pc(&key(), "Laptop", "", 1).unwrap();
    a.keep_in_step(1, true).unwrap();
    b.set_favorite(ids[0], true).unwrap();
    b.settle_steps(50).unwrap();
    b.set_favorite(ids[0], false).unwrap();
    a.set_favorite(ids[0], true).unwrap();
    tell(&a, &b, 100);
    let desk = b.paired_pcs().unwrap()[0].key;
    assert!(game(&b, ids[0]).favorite && b.has_met(&desk).unwrap());
    b.take_back(1, 200).unwrap();
    assert!(!game(&b, ids[0]).favorite && !b.has_met(&desk).unwrap());
    b.keep_in_step(1, true).unwrap();
    a.take_steps(Some(1), &told(&b, 300), 300).unwrap();
    assert!(game(&a, ids[0]).favorite);
}
