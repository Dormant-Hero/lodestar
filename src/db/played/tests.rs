use super::*;
use crate::db::sharing::tests::key;
use crate::model::{Art, LaunchSpec, Source};

const DAY: i64 = 1_790_000_000;

fn counted(secs: u64) -> Counted {
    Counted { secs, count: 1, last: Some(DAY), counter: None, added: 5 }
}

/// The number of the game on the other PCs.
const THERE: GameId = 77;

fn played(id: GameId, counted: Counted) -> Played {
    Played { games: vec![(id, THERE, counted)], told: [THERE].into() }
}

/// A library with a game that was played here for 100 seconds, and a PC it is in step with.
fn library() -> (Db, GameId, PublicKey) {
    let mut db = Db::open_memory().unwrap();
    let id = db.add_manual("Quest", LaunchSpec::Url("made-up://quest".into()), Art::default()).unwrap();
    db.set_play_stats(id, 100, 2, Some(DAY - 50)).unwrap();
    let desk = key();
    db.add_paired_pc(&desk, "Desktop", "", 1).unwrap();
    db.keep_in_step(1, true).unwrap();
    (db, id, desk)
}

fn game(db: &Db, id: GameId) -> Game {
    let all = db.load_all().unwrap();
    let g = all.into_iter().find(|g| g.id == id).unwrap();
    assert_eq!(db.get(id).unwrap().unwrap().elsewhere, g.elsewhere);
    g
}

#[test]
fn figures_are_replaced_and_never_added() {
    let (db, id, desk) = library();
    assert!(db.take_played(&desk, &played(id, counted(60))).unwrap());
    for _ in 0..5 {
        assert!(!db.take_played(&desk, &played(id, counted(60))).unwrap());
    }
    let g = game(&db, id);
    assert_eq!((g.playtime_secs, g.total_secs(), g.play_count, g.total_count()), (100, 160, 2, 3));
    assert_eq!((g.last_played, g.last_played_anywhere()), (Some(DAY - 50), Some(DAY)));
    db.take_played(&desk, &played(id, counted(90))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 190);
    // Another PC, with a name of its own.
    let tower = key();
    db.add_paired_pc(&tower, "Tower", "", 1).unwrap();
    db.keep_in_step(2, true).unwrap();
    db.take_played(&tower, &played(id, Counted { added: 6, ..counted(4000) })).unwrap();
    let g = game(&db, id);
    assert_eq!((g.total_secs(), g.hours_of_each().unwrap().as_str()), (4190, "1m here, 1m on Desktop, 1h 6m on Tower"));
    // It has the game no more, or the player hid it there: it was played all the same.
    assert!(!db.take_played(&tower, &Played::default()).unwrap());
    assert_eq!(game(&db, id).total_secs(), 4190);
    // It has it, and that isn't this one.
    assert!(db.take_played(&tower, &Played { games: vec![], told: [THERE].into() }).unwrap());
    assert_eq!(game(&db, id).total_secs(), 190);
    db.keep_in_step(1, false).unwrap();
    assert_eq!((game(&db, id).total_secs(), game(&db, id).hours_of_each()), (100, None));
}

/// Steam shows the same hours on every PC, and some launchers share theirs too.
#[test]
fn a_count_the_pcs_share_isnt_doubled() {
    let on = |counter: Option<&str>, secs| OnPc {
        pc: "Desktop".into(),
        counted: Counted { counter: counter.map(Into::into), ..counted(secs) },
        same_secs: 0,
        same_count: 0,
    };
    let steam = |secs, elsewhere| {
        let mut g = Game::blank("Quest");
        (g.source, g.source_id, g.playtime_secs, g.elsewhere) = (Source::Steam, "42".into(), secs, elsewhere);
        g
    };
    assert_eq!(steam(500, vec![on(Some("steam"), 500), on(Some("steam"), 480)]).total_secs(), 500);
    assert_eq!(steam(500, vec![on(Some("steam"), 520)]).total_secs(), 520);
    assert_eq!(steam(500, vec![on(Some("steam"), 520)]).hours_of_each(), None);
    // Added by hand on the other one: those are other hours.
    assert_eq!(steam(500, vec![on(None, 60), on(Some("steam"), 520)]).total_secs(), 580);
    assert_eq!(steam(0, vec![on(Some("gog"), 60), on(Some("gog"), 70)]).total_secs(), 70);
    let shortcut = Game { source_id: "shortcut:7".into(), ..steam(500, vec![on(None, 60)]) };
    assert_eq!(shortcut.total_secs(), 560);
    assert_eq!(steam(u64::MAX, vec![on(None, 60)]).total_secs(), u64::MAX);
}

/// The library of one PC was copied to the other: the hours from before are the same ones, what came since isn't.
#[test]
fn a_copied_library_isnt_counted_twice() {
    let (db, id, desk) = library();
    let added = game(&db, id).added;
    let there = |secs, count| Counted { secs, count, last: Some(DAY), counter: None, added };
    db.take_played(&desk, &played(id, there(130, 3))).unwrap();
    let g = game(&db, id);
    assert_eq!((g.total_secs(), g.total_count()), (130, 3));
    db.take_played(&desk, &played(id, there(190, 4))).unwrap();
    db.set_play_stats(id, 110, 3, Some(DAY)).unwrap();
    assert_eq!(game(&db, id).total_secs(), 200);
    // The same figures without the same date: a copy too.
    let (db, id, desk) = library();
    db.take_played(&desk, &played(id, Counted { count: 2, last: Some(DAY - 50), ..counted(100) })).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100);
}

/// One that is only installed on the other PC isn't among what the player goes on with here.
#[test]
fn what_was_played_elsewhere_is_recent_where_it_is_installed() {
    let (db, id, desk) = library();
    db.set_play_stats(id, 0, 0, None).unwrap();
    db.take_played(&desk, &played(id, counted(60))).unwrap();
    let g = game(&db, id);
    assert!(g.installed);
    assert_eq!(g.recently_played(), Some(DAY));
    assert_eq!(Game { installed: false, ..g }.recently_played(), None);
}

#[test]
fn hours_go_with_their_pc_or_stay() {
    let (db, id, desk) = library();
    db.take_played(&desk, &played(id, counted(60))).unwrap();
    db.keep_played(&desk, Some("Desktop")).unwrap();
    assert_eq!(game(&db, id).total_secs(), 160, "once, while it is still paired");
    db.remove_paired_pc(&desk).unwrap();
    assert_eq!(game(&db, id).hours_of_each().unwrap(), "1m here, 1m on Desktop");
    // Paired again: they stay as they are until its new figures take their place.
    db.add_paired_pc(&desk, "Desk", "", 2).unwrap();
    assert_eq!(game(&db, id).hours_of_each().unwrap(), "1m here, 1m on Desktop");
    db.keep_in_step(2, true).unwrap();
    db.take_played(&desk, &played(id, counted(70))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 170);
    db.keep_in_step(2, false).unwrap();
    assert_eq!(game(&db, id).total_secs(), 170, "the player kept them");
    db.keep_in_step(2, true).unwrap();
    assert_eq!(game(&db, id).total_secs(), 170);
    db.keep_played(&desk, None).unwrap();
    db.remove_paired_pc(&desk).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100);
}

/// A PC with a new key is another one for Lodestar, with the same library: its hours count once, whether the old entry
/// is still there, was removed with its hours kept, or without them.
#[test]
fn a_pc_with_a_new_key_isnt_counted_twice() {
    let (db, id, desk) = library();
    db.take_played(&desk, &played(id, counted(3600))).unwrap();
    let new = key();
    db.add_paired_pc(&new, "Desktop", "", 1).unwrap();
    db.keep_in_step(2, true).unwrap();
    db.take_played(&new, &played(id, counted(3700))).unwrap();
    let shows = || (game(&db, id).total_secs(), game(&db, id).hours_of_each().unwrap());
    let once = (3800, "1m here, 1h 1m on Desktop".to_string());
    assert_eq!(shows(), once);
    db.keep_played(&desk, Some("Desktop")).unwrap();
    db.remove_paired_pc(&desk).unwrap();
    assert_eq!(shows(), once);
    db.keep_played(&desk, None).unwrap();
    assert_eq!(shows(), once);
    db.take_played(&new, &played(id, counted(4000))).unwrap();
    assert_eq!(shows().0, 4100);
}

/// Two other PCs, one of them made from the other.
#[test]
fn copies_of_each_other_are_counted_once() {
    let (db, id, desk) = library();
    let tower = key();
    db.add_paired_pc(&tower, "Tower", "", 1).unwrap();
    db.keep_in_step(2, true).unwrap();
    db.take_played(&desk, &played(id, counted(1000))).unwrap();
    db.take_played(&tower, &played(id, counted(1500))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100 + 1000 + 500);
    db.take_played(&desk, &played(id, counted(1200))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100 + 1200 + 500);
    // Without the one, the other has all of it.
    db.keep_in_step(1, false).unwrap();
    assert_eq!(game(&db, id).total_secs(), 1600);
    // The first is forgotten and told anew: they don't both leave it to the other.
    db.keep_in_step(1, true).unwrap();
    db.take_played(&desk, &Played { games: vec![], told: [THERE].into() }).unwrap();
    db.take_played(&desk, &played(id, counted(1200))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100 + 1500);
}

/// All that both had when they met is the same count, and it goes on on either.
#[test]
fn a_shared_count_goes_on_from_where_they_met() {
    let steam = |secs| Counted { counter: Some("steam".into()), count: 2, last: Some(DAY - 50), ..counted(secs) };
    let (db, id, desk) = library();
    db.conn.execute("UPDATE games SET source = 'steam', source_id = '42'", []).unwrap();
    db.take_played(&desk, &played(id, steam(100))).unwrap();
    assert_eq!(game(&db, id).total_secs(), 100);
    db.take_played(&desk, &played(id, steam(170))).unwrap();
    assert_eq!((game(&db, id).total_secs(), game(&db, id).hours_of_each()), (170, None));
}

#[test]
fn hours_follow_a_game_that_is_folded_into_another() {
    let (mut db, id, desk) = library();
    let other = db.add_manual("Quest", LaunchSpec::Url("made-up://quest".into()), Art::default()).unwrap();
    db.take_played(&desk, &played(id, counted(60))).unwrap();
    move_played(&db.conn, id, other).unwrap();
    assert_eq!((game(&db, id).total_secs(), game(&db, other).total_secs()), (100, 60));
    // Both were played there.
    db.take_played(
        &desk,
        &Played { games: vec![(id, 78, counted(5)), (other, THERE, counted(60))], ..Default::default() },
    )
    .unwrap();
    db.move_played(id, other).unwrap();
    assert_eq!(game(&db, other).total_secs(), 65);
}

/// Two entries of a game are one now, one of them with a count that both PCs share: that one doesn't count twice.
#[test]
fn a_shared_count_stays_one_when_games_are_merged() {
    for by_hand_first in [true, false] {
        let (db, steam, desk) = library();
        db.conn.execute("UPDATE games SET source = 'steam', source_id = '42', playtime_secs = 5000", []).unwrap();
        let other = steam + 1;
        let shared = Counted { counter: Some("steam".into()), added: 6, ..counted(5200) };
        let mut games = vec![(steam, 5, shared), (other, 6, counted(300))];
        if by_hand_first {
            games.reverse();
        }
        db.take_played(&desk, &Played { games, ..Default::default() }).unwrap();
        db.move_played(other, steam).unwrap();
        assert_eq!(game(&db, steam).total_secs(), 5500);
    }
}
