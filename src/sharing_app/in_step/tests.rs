use super::super::saves::tests::{GAMES, Two, id, pc};
use super::*;
use crate::library::UserCollection;

const QUEST: &str = "Made-up Quest";

fn both_on(t: &mut Two) {
    for st in [&mut t.desk, &mut t.lap] {
        let other = pc(st).id;
        st.keep_in_step(other, true);
    }
}

/// The desk's library is the older one. (Two that got a game in the same second are taken for copies.)
fn not_a_copy(t: &mut Two) {
    let db = rusqlite::Connection::open(t.desk.paths.db_file()).unwrap();
    db.execute("UPDATE games SET added = added - 1000", []).unwrap();
}

fn is_favourite(st: &AppState, name: &str) -> bool {
    st.library.get(id(st, name)).unwrap().favorite
}

fn star(st: &mut AppState, name: &str) {
    let id = id(st, name);
    st.toggle_favorite(id);
}

fn quiet(t: &Two) {
    let said: Vec<&str> = [&t.desk, &t.lap].iter().flat_map(|st| &st.toasts).map(|t| t.text.as_str()).collect();
    assert!(said.is_empty(), "{said:?}");
}

/// A few more rounds of asking.
fn a_while(t: &mut Two) {
    let begun = Instant::now();
    t.until(|_| begun.elapsed() > EVERY * 6);
}

fn put_in(st: &mut AppState, collection: &str, games: &[&str]) {
    let games = games.iter().map(|n| id(st, n)).collect();
    let all = vec![UserCollection { id: 1, name: collection.into(), games, rule: None }];
    crate::library::user::save(&st.db, &all);
    st.reload_library();
}

fn collections(st: &AppState) -> Vec<(String, Vec<String>)> {
    let name = |id: &GameId| st.library.get(*id).unwrap().name.clone();
    st.library.user.iter().map(|c| (c.name.clone(), c.games.iter().map(name).collect())).collect()
}

/// Nobody who didn't switch it on notices anything of it: nothing is asked, written or said.
#[test]
fn nothing_happens_with_the_switch_off() {
    let mut t = Two::new(GAMES, GAMES);
    star(&mut t.desk, QUEST);
    a_while(&mut t);
    for st in [&t.desk, &t.lap] {
        let s = &st.sharing.in_step;
        assert!(s.asks.is_empty() && s.told.is_empty() && s.wanted.is_empty());
        assert!(st.db.steps().unwrap().is_empty() && st.db.kv_get("sharing_steps").is_none());
        assert_eq!(st.in_step_with(&pc(st)), With::Off { wanted: false });
    }
    assert!(!is_favourite(&t.lap, QUEST));
    quiet(&t);
}

/// The switch on the other PC is that PC's word: until then nothing goes either way, and both pages say what is so.
#[test]
fn it_needs_both_pcs() {
    let mut t = Two::new(GAMES, GAMES);
    star(&mut t.desk, QUEST);
    star(&mut t.lap, "Racer");
    let desk = pc(&t.lap).id;
    t.lap.keep_in_step(desk, true);
    assert!(t.until(|t| {
        let desk = t.desk.in_step_with(&pc(&t.desk)) == With::Off { wanted: true };
        desk && t.lap.in_step_with(&pc(&t.lap)) == With::Waits
    }));
    a_while(&mut t);
    assert!(!is_favourite(&t.lap, QUEST) && !is_favourite(&t.desk, "Racer"));
    // Meanwhile the player takes a star away here. The other PC had none to keep.
    star(&mut t.lap, "Racer");
    let lap = pc(&t.desk).id;
    t.desk.keep_in_step(lap, true);
    assert!(t.until(|t| is_favourite(&t.lap, QUEST)));
    assert_eq!(t.lap.in_step_with(&pc(&t.lap)), With::On);
    a_while(&mut t);
    assert!(!is_favourite(&t.lap, "Racer") && !is_favourite(&t.desk, "Racer"));
    quiet(&t);
    // Off again: what came stays, and nothing more goes across.
    t.desk.keep_in_step(lap, false);
    star(&mut t.desk, QUEST);
    a_while(&mut t);
    assert!(is_favourite(&t.lap, QUEST) && t.lap.in_step_with(&pc(&t.lap)) == With::Waits);
}

#[test]
fn both_pcs_have_the_same_without_a_word() {
    let mut t = Two::new(GAMES, GAMES);
    star(&mut t.desk, QUEST);
    put_in(&mut t.lap, "Sofa", &["Racer", QUEST]);
    both_on(&mut t);
    let sofa = |games: &[&str]| vec![("Sofa".to_string(), games.iter().map(|g| g.to_string()).collect::<Vec<_>>())];
    let same = |t: &Two, games: &[&str]| {
        let mut desk = collections(&t.desk);
        desk.iter_mut().for_each(|c| c.1.sort_unstable());
        desk == sofa(games)
    };
    assert!(t.until(|t| is_favourite(&t.lap, QUEST) && same(t, &[QUEST, "Racer"])));
    // Taken away, on the one it didn't come from.
    star(&mut t.lap, QUEST);
    put_in(&mut t.desk, "Sofa", &["Racer"]);
    assert!(t.until(|t| !is_favourite(&t.desk, QUEST) && collections(&t.lap) == sofa(&["Racer"])));
    a_while(&mut t);
    assert!(!is_favourite(&t.lap, QUEST) && same(&t, &["Racer"]));
    // Nothing changes any more: nothing is written, and only the short question goes across.
    let before = [&t.desk, &t.lap].map(|st| st.db.version().unwrap());
    a_while(&mut t);
    assert_eq!([&t.desk, &t.lap].map(|st| st.db.version().unwrap()), before);
    quiet(&t);
}

/// A hidden game, and one that is marked as none, are neither told of nor changed.
#[test]
fn a_game_that_is_out_of_sight_stays_apart() {
    let mut t = Two::new(GAMES, GAMES);
    let (quest, racer) = (id(&t.lap, QUEST), id(&t.lap, "Racer"));
    t.lap.set_hidden(quest, true);
    t.lap.exclude_games(&[racer]);
    let cards = id(&t.desk, "Cards");
    t.desk.set_hidden(cards, true);
    ["Racer", QUEST, "Cards"].iter().for_each(|n| star(&mut t.desk, n));
    both_on(&mut t);
    a_while(&mut t);
    let all = t.lap.db.load_all().unwrap();
    assert!(all.iter().all(|g| !g.favorite), "{all:?}");
    // In sight again, it gets what the other PC has. (That one has nothing new to tell.)
    t.lap.set_hidden(quest, false);
    assert!(t.until(|t| is_favourite(&t.lap, QUEST)));
}

/// Nothing is asked or taken in beside a game, nor while the player is at it.
#[test]
fn it_waits_for_the_player() {
    let mut t = Two::new(GAMES, GAMES);
    both_on(&mut t);
    assert!(
        t.until(|t| t.lap.in_step_with(&pc(&t.lap)) == With::On
            && t.lap.sharing.in_step.asks[&pc(&t.lap).id].known.is_some())
    );
    let racer = id(&t.lap, "Racer");
    t.lap.launcher.pretend_running(racer);
    star(&mut t.desk, QUEST);
    a_while(&mut t);
    assert!(!is_favourite(&t.lap, QUEST));
    t.lap.launcher.pretend_ended(racer);
    let begun = Instant::now();
    t.lap.sharing.in_step.changing = true;
    while begun.elapsed() < EVERY * 6 {
        t.lap.poll_sharing();
        t.desk.poll_sharing();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!is_favourite(&t.lap, QUEST) && !t.lap.sharing.in_step.heard.is_empty());
    // (Out of sight nothing is drawn, and what the player began is still there.)
    a_while(&mut t);
    assert!(!is_favourite(&t.lap, QUEST));
    t.lap.sharing.in_step.changing = false;
    // (The Undo of a message ends by itself.)
    t.lap.sharing.in_step.undo_until = Some(Instant::now() + EVERY * 3);
    assert!(t.until(|t| is_favourite(&t.lap, QUEST)));
    quiet(&t);
}

/// The player switched it off while what came was still on its way into the library.
#[test]
fn nothing_is_taken_in_after_it_was_switched_off() {
    let mut t = Two::new(GAMES, GAMES);
    star(&mut t.desk, QUEST);
    let (lap, desk) = (crate::sharing_app::saves::tests::key(&t.lap), pc(&t.lap));
    let said = tell(&t.desk.paths.db_file(), &lap, &HashSet::new()).unwrap();
    let take =
        |t: &Two| take(&t.lap.paths.db_file(), (desk.id, &desk.key), &said, &[], &HashSet::new(), || true).unwrap();
    assert_eq!(take(&t), None);
    t.lap.db.keep_in_step(desk.id, true).unwrap();
    assert_eq!(take(&t).unwrap().changed.values.len(), 1);
    // A PC that was removed, and another one paired since.
    t.lap.db.remove_paired_pc(&desk.key).unwrap();
    assert_eq!(take(&t), None);
}

/// Each PC shows what both counted, however often they speak; switched off, it is its own again.
#[test]
fn the_hours_of_both_are_added_up_once() {
    let mut t = Two::new(GAMES, GAMES);
    not_a_copy(&mut t);
    let hours = |st: &mut AppState, secs| {
        let id = id(st, QUEST);
        st.set_play_stats(id, secs, 2, Some(now_unix() - 50));
    };
    hours(&mut t.desk, 3600);
    hours(&mut t.lap, 7200);
    both_on(&mut t);
    let shows = |st: &AppState| st.library.get(id(st, QUEST)).unwrap().total_secs();
    assert!(t.until(|t| shows(&t.desk) == 10_800 && shows(&t.lap) == 10_800));
    a_while(&mut t);
    assert_eq!((shows(&t.desk), shows(&t.lap)), (10_800, 10_800));
    let g = t.lap.library.get(id(&t.lap, QUEST)).unwrap();
    assert_eq!((g.playtime_secs, g.total_count()), (7200, 4), "its own stays its own");
    assert_eq!(g.hours_of_each().unwrap(), "2h 0m here, 1h 0m on Desktop");
    hours(&mut t.desk, 5400);
    assert!(t.until(|t| shows(&t.lap) == 12_600));
    let desk = pc(&t.lap).id;
    t.lap.keep_in_step(desk, false);
    assert_eq!(shows(&t.lap), 7200);
    t.lap.keep_in_step(desk, true);
    assert_eq!(shows(&t.lap), 12_600);
    quiet(&t);
}

/// Said once, on the PC where something came, and taken back there: the other one keeps all it has.
#[test]
fn what_came_first_is_said_once_and_can_be_undone() {
    let mut t = Two::new(GAMES, GAMES);
    star(&mut t.desk, QUEST);
    put_in(&mut t.desk, "Sofa", &["Racer", QUEST]);
    let (desk, lap) = (pc(&t.lap).id, pc(&t.desk).id);
    assert!(t.lap.in_step_says(&pc(&t.lap)).0.starts_with("Nothing is lost"));
    t.desk.keep_in_step(lap, true);
    assert!(t.until(|t| t.lap.in_step_says(&pc(&t.lap)).0 == "Desktop has this on already and waits for this PC."));
    assert!(t.until(|t| t.desk.in_step_says(&pc(&t.desk)).1), "it waits");
    t.lap.keep_in_step(desk, true);
    assert!(t.until(|t| t.lap.can_take_back(&pc(&t.lap))));
    let said = (desk, "1 favourite and 1 collection came from Desktop.".to_string());
    assert_eq!((t.lap.came_in_step(), t.lap.came_in_step()), (Some(said), None));
    let line = "1 favourite and 1 collection came. Undo removes them here and turns this off.";
    assert_eq!(t.lap.in_step_says(&pc(&t.lap)), (line.into(), false));
    a_while(&mut t);
    // Nothing came there, and nothing is said of what comes later.
    assert!(!t.desk.can_take_back(&pc(&t.desk)));
    star(&mut t.lap, "Cards");
    assert!(t.until(|t| is_favourite(&t.desk, "Cards")));
    assert_eq!((t.desk.came_in_step(), t.lap.came_in_step()), (None, None));
    quiet(&t);

    t.lap.undo_in_step(desk);
    assert!(!is_favourite(&t.lap, QUEST) && is_favourite(&t.lap, "Cards") && collections(&t.lap).is_empty());
    assert!(!pc(&t.lap).in_step && !t.lap.can_take_back(&pc(&t.lap)));
    a_while(&mut t);
    assert!(is_favourite(&t.desk, QUEST) && collections(&t.desk).len() == 1);
    assert!(!is_favourite(&t.lap, QUEST));
}

/// A PC is removed: its hours stay when the player says so, and all else that is here in any case.
#[test]
fn the_hours_of_a_removed_pc() {
    for keep in [true, false] {
        let mut t = Two::new(GAMES, GAMES);
        not_a_copy(&mut t);
        star(&mut t.desk, QUEST);
        for (st, secs) in [(&mut t.desk, 3600), (&mut t.lap, 7200)] {
            let id = id(st, QUEST);
            st.set_play_stats(id, secs, 1, Some(now_unix() - 50));
        }
        assert!(!t.lap.has_hours_of(&pc(&t.lap)));
        both_on(&mut t);
        assert!(t.until(|t| t.lap.has_hours_of(&pc(&t.lap)) && is_favourite(&t.lap, QUEST)));
        let desk = pc(&t.lap);
        t.lap.keep_hours_of(&desk, keep);
        t.lap.remove_paired_pc(&desk);
        let g = t.lap.library.get(id(&t.lap, QUEST)).unwrap();
        assert_eq!((g.total_secs(), g.favorite), (if keep { 10_800 } else { 7200 }, true));
    }
}

/// They were kept, and the PC is paired again and removed again, without the switch.
#[test]
fn kept_hours_are_asked_for_again() {
    for keep in [true, false] {
        let mut t = Two::new(GAMES, GAMES);
        not_a_copy(&mut t);
        let quest = id(&t.desk, QUEST);
        t.desk.set_play_stats(quest, 3600, 1, Some(now_unix() - 50));
        both_on(&mut t);
        assert!(t.until(|t| t.lap.has_hours_of(&pc(&t.lap))));
        let desk = pc(&t.lap);
        t.lap.keep_hours_of(&desk, true);
        t.lap.remove_paired_pc(&desk);
        t.lap.db.add_paired_pc(&desk.key, "Desk", "", 1).unwrap();
        t.lap.reload_sharing();
        let desk = pc(&t.lap);
        assert!(!desk.in_step && t.lap.has_hours_of(&desk));
        t.lap.keep_hours_of(&desk, keep);
        t.lap.remove_paired_pc(&desk);
        let hours = t.lap.library.get(id(&t.lap, QUEST)).unwrap().hours_of_each();
        assert_eq!(hours, keep.then(|| "Never played here, 1h 0m on Desk".to_string()));
    }
}

/// Both were changed while the other one was off. What was done last counts, not who is looked at last.
#[test]
fn changes_made_apart_have_their_own_time() {
    let mut t = Two::new(GAMES, GAMES);
    let score = |st: &mut AppState, n| {
        let id = id(st, QUEST);
        let mut e = st.library.get(id).unwrap().edits.clone();
        e.user_score = Some(n);
        st.set_edits(id, e);
    };
    let has = |st: &AppState| st.library.get(id(st, QUEST)).unwrap().edits.user_score;
    let known = |st: &AppState| {
        let of = st.db.steps().unwrap();
        of.get(&id(st, QUEST)).and_then(|v| v.get(&crate::db::steps::Field::Score)).map(|k| k.at)
    };
    // (Nobody has asked the other yet.)
    for st in [&mut t.desk, &mut t.lap] {
        let other = pc(st).id;
        st.db.keep_in_step(other, true).unwrap();
        st.db.settle_steps(now_unix()).unwrap();
    }
    score(&mut t.lap, 80);
    let alone = |st: &mut AppState| {
        st.sharing.pcs = st.db.paired_pcs().unwrap();
        let begun = Instant::now();
        while known(st).is_none() {
            st.give_changes_their_time(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
            assert!(begun.elapsed() < Duration::from_secs(20));
        }
    };
    alone(&mut t.lap);
    let first = known(&t.lap).unwrap();
    while now_unix() <= first {
        std::thread::sleep(Duration::from_millis(50));
    }
    score(&mut t.desk, 40);
    t.desk.sharing.pcs = t.desk.db.paired_pcs().unwrap();
    t.desk.leave_in_step();
    assert!(known(&t.desk).unwrap() > first, "as it closes, too");
    both_on(&mut t);
    assert!(t.until(|t| has(&t.lap) == Some(40)));
    a_while(&mut t);
    assert_eq!((has(&t.desk), has(&t.lap)), (Some(40), Some(40)));
}

/// Nothing came yet and nobody knows whether it is on there: the page doesn't say that all is well.
#[test]
fn it_says_so_until_the_two_have_spoken() {
    let mut t = Two::new(GAMES, GAMES);
    let desk = pc(&t.lap).id;
    t.lap.keep_in_step(desk, true);
    let line = "Starts once Desktop is running and has this on too.";
    assert_eq!(t.lap.in_step_says(&pc(&t.lap)), (line.into(), false));
    let lap = pc(&t.desk).id;
    t.desk.keep_in_step(lap, true);
    assert!(t.until(|t| t.lap.sharing.in_step.met.contains(&desk)));
    // Lodestar starts anew, with the other PC off.
    t.lap.sharing.in_step = Default::default();
    t.lap.reload_sharing();
    assert_eq!(t.lap.in_step_with(&pc(&t.lap)), With::On);
}

#[test]
fn what_came_is_said_in_full() {
    let came = |favourites, collections, games, names| came_words(&Came { favourites, collections, games, names });
    assert_eq!(came(0, 0, 0, 1), "a new name for 1 collection");
    assert_eq!(came(1, 2, 3, 2), "1 favourite, 2 collections, changes to 3 games and new names for 2 collections");
}
