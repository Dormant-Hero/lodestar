use super::super::sharing::tests::key;
use super::*;
use crate::library::user::UserCollection;
use crate::model::{Art, Metadata};
use crate::saves::archive::GameRef;
use crate::sharing::games::{Rom, Told};

fn game(id: GameId, name: &str) -> Shown {
    let version = Some("windows".into());
    let source = "manual".into();
    let told = Told { id, name: name.into(), source, store_id: None, installed: true, version, rom: None };
    Shown { told, size: Some(5 << 20), pc: None, ready: true }
}

fn rom(id: GameId, name: &str) -> Shown {
    let mut g = game(id, name);
    (g.told.source, g.told.version) = ("emulator".into(), None);
    g.told.rom = Some(Rom { console: "sega_dreamcast".into(), crc: None, serial: None, region: None });
    g
}

/// A library with two paired PCs, "Desktop" and "Tower".
fn library() -> (Db, Vec<PairedPc>) {
    let db = Db::open_memory().unwrap();
    for name in ["Desktop", "Tower"] {
        db.add_paired_pc(&key(), name, "", 1).unwrap();
    }
    let pcs = db.paired_pcs().unwrap();
    (db, pcs)
}

fn merge(db: &mut Db, lists: &[(&PairedPc, &[Shown])]) -> bool {
    let lists: Vec<_> = lists.iter().map(|(pc, games)| (*pc, games.iter().collect())).collect();
    db.merge_paired(&lists).unwrap()
}

fn entries(db: &Db) -> Vec<Game> {
    db.load_all().unwrap().into_iter().filter(|g| g.source == Source::Paired).collect()
}

fn names(db: &Db) -> Vec<String> {
    entries(db).into_iter().map(|g| g.name).collect()
}

fn here(db: &mut Db, name: &str, installed: bool) -> GameId {
    let mut g = ScannedGame::new(Source::Lutris, name.to_lowercase(), name);
    (g.installed, g.platform) = (installed, Some("windows".into()));
    db.merge_scan(&[g], &[]).unwrap();
    db.load_all().unwrap().iter().find(|g| g.name == name && g.source != Source::Paired).unwrap().id
}

#[test]
fn games_of_another_pc_are_listed_as_not_installed() {
    let (mut db, pcs) = library();
    assert!(merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze"), rom(8, "Star Garden")])]));
    let all = entries(&db);
    assert_eq!(names(&db), ["Paper Maze", "Star Garden"]);
    assert!(all.iter().all(|g| !g.installed && g.launch.is_none() && g.missing.is_none() && g.last_played.is_none()));
    assert!(all.iter().all(|g| g.added == 0), "they aren't new here");
    assert_eq!((all[0].platform.as_deref(), all[1].platform.as_deref()), (Some("windows"), Some("Sega Dreamcast")));
    assert_eq!((all[0].size_bytes, all[0].source_label.as_deref()), (Some(5 << 20), Some("On Desktop")));
    assert_eq!(all[0].source_id, source_id(&pcs[0].key, 7));
    // The same list again changes nothing; another name does.
    assert!(!merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze"), rom(8, "Star Garden")])]));
    assert!(merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze 2"), rom(8, "Star Garden")])]));
    assert_eq!(entries(&db)[0].id, all[0].id);
}

#[test]
fn without_such_a_pc_nothing_is_written() {
    let (mut db, _) = library();
    here(&mut db, "Quest", true);
    let writes = |db: &Db| db.conn.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).unwrap();
    let before = writes(&db);
    assert!(!merge(&mut db, &[]));
    assert_eq!(writes(&db), before);
}

/// Switched off, unpaired, or no longer on that PC: the entry goes at once, and what the player gave it comes back.
#[test]
fn what_the_player_gave_an_entry_is_there_when_its_pc_is_again() {
    let (mut db, pcs) = library();
    let games = [game(7, "Paper Maze"), game(8, "Long Road"), game(9, "Lantern Hill"), game(10, "Quest")];
    merge(&mut db, &[(&pcs[0], &games)]);
    let id = |db: &Db, name: &str| entries(db).iter().find(|g| g.name == name).map(|g| g.id);
    let (maze, road, hill) = ["Paper Maze", "Long Road", "Lantern Hill"].map(|n| id(&db, n).unwrap()).into();
    db.set_favorite(maze, true).unwrap();
    db.set_user_name(maze, Some("The Maze")).unwrap();
    db.set_user_art(maze, &Art { cover: Some("/art/user/maze.png".into()), ..Default::default() }).unwrap();
    db.set_hidden(road, true).unwrap();
    let coll = |games| UserCollection { id: 1, name: "Mine".into(), games, rule: None };
    user::save(&db, &[coll(vec![5_000, hill, 5_001])]);

    assert!(merge(&mut db, &[]));
    assert!(entries(&db).is_empty());
    assert_eq!(user::load(&db), [coll(vec![5_000, 5_001])]);
    let mut kept: Vec<GameId> = db.art_rows().unwrap().iter().map(|r| r.id).collect();
    kept.sort_unstable();
    assert_eq!(kept, [maze, road, hill], "their pictures aren't tidied away");
    // (The PC is paired anew: another number, the same key.)
    db.remove_paired_pc(&pcs[0].key).unwrap();
    db.add_paired_pc(&pcs[0].key, "Desktop", "", 2).unwrap();
    let again = db.paired_pcs().unwrap().remove(1);
    assert!(again.key == pcs[0].key && again.id != pcs[0].id);

    merge(&mut db, &[(&again, &games)]);
    let all = entries(&db);
    let of = |id| all.iter().find(|g| g.id == id).unwrap();
    assert_eq!((of(maze).favorite, of(maze).display_name()), (true, "The Maze"));
    assert_eq!(of(maze).art.cover.as_deref(), Some("/art/user/maze.png".as_ref()));
    assert!(of(road).hidden);
    assert_eq!(user::load(&db), [coll(vec![5_000, hill, 5_001])]);
    assert_eq!(all.len(), 4);
    let left: i64 = db.conn.query_row("SELECT COUNT(*) FROM sharing_aside", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn a_hidden_entry_stays_hidden_when_the_list_comes_again() {
    let (mut db, pcs) = library();
    merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze")])]);
    let id = entries(&db)[0].id;
    db.set_hidden(id, true).unwrap();
    merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze: Deluxe"), game(8, "Long Road")])]);
    assert_eq!(entries(&db).iter().map(|g| g.hidden).collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_game_that_is_here_already_isnt_listed_twice() {
    let (mut db, pcs) = library();
    for (name, installed) in [("Paper Maze", true), ("Long Road", false)] {
        here(&mut db, name, installed);
    }
    let mut on_server = ScannedGame::new(Source::Romm, "3", "Star Garden");
    (on_server.installed, on_server.platform) = (false, Some("Sega Dreamcast".into()));
    db.merge_scan(&[on_server], &[]).unwrap();
    let mut games = [game(7, "Paper Maze"), game(8, "Long Road"), rom(9, "Star Garden"), rom(10, "Quest")];
    // (By hand there and in Lutris here: it may be the same.)
    assert!(merge(&mut db, &[(&pcs[0], &games)]));
    assert_eq!(names(&db), ["Quest"]);
    (games[0].told.source, games[1].told.source) = ("lutris".into(), "lutris".into());
    assert!(!merge(&mut db, &[(&pcs[0], &games)]));
}

/// Copied, or got here in any other way.
#[test]
fn a_game_that_gets_here_takes_over_what_its_entry_had() {
    let (mut db, pcs) = library();
    let games = [game(7, "Paper Maze")];
    merge(&mut db, &[(&pcs[0], &games)]);
    let entry = entries(&db)[0].id;
    db.set_favorite(entry, true).unwrap();
    user::save(&db, &[UserCollection { id: 1, name: "Mine".into(), games: vec![entry], rule: None }]);
    let id = here(&mut db, "Paper Maze", true);
    let added = db.get(id).unwrap().unwrap().added;
    let it = GameRef { source: "lutris".into(), source_id: "paper maze".into(), name: "Paper Maze".into() };
    db.pick_game(pcs[0].id, &it, Some((7, "Paper Maze"))).unwrap();
    assert!(merge(&mut db, &[(&pcs[0], &games)]));
    assert!(entries(&db).is_empty());
    let g = db.get(id).unwrap().unwrap();
    assert!(g.favorite && added > 0);
    assert_eq!(g.added, added, "it is new here from now on");
    assert_eq!(user::load(&db)[0].games, [id]);
}

/// Its PC was switched off, and the game got here meanwhile: what was set aside is the game's, and seen at once.
#[test]
fn what_was_set_aside_goes_to_the_game_that_is_here_by_then() {
    let (mut db, pcs) = library();
    let mut maze = game(7, "Paper Maze");
    maze.told.source = "lutris".into();
    let games = [maze];
    let lists: [(&PairedPc, &[Shown]); 1] = [(&pcs[0], &games)];
    merge(&mut db, &lists);
    db.set_favorite(entries(&db)[0].id, true).unwrap();
    assert!(merge(&mut db, &[]));
    let maze = here(&mut db, "Paper Maze", true);
    assert!(merge(&mut db, &lists), "the library has to be read again");
    assert!(db.get(maze).unwrap().unwrap().favorite && entries(&db).is_empty());
    assert!(!merge(&mut db, &lists), "only once");
}

/// Those of a PC that is switched off, among others, and in more than one collection.
#[test]
fn collections_have_the_same_order_when_the_pc_is_back() {
    let (mut db, pcs) = library();
    let games: Vec<_> = (1..=6).map(|n| game(n, &format!("Game {n}"))).collect();
    let lists: [(&PairedPc, &[Shown]); 1] = [(&pcs[0], &games)];
    merge(&mut db, &lists);
    let id: Vec<GameId> = entries(&db).iter().map(|g| g.id).collect();
    let of = |n, games: &[GameId]| UserCollection { id: n, name: n.to_string(), games: games.to_vec(), rule: None };
    let had = [of(1, &[id[3], 900, id[0], id[1], 901, id[5]]), of(2, &[id[1], id[0]]), of(3, &[902])];
    user::save(&db, &had);
    merge(&mut db, &[]);
    assert_eq!(user::load(&db), [of(1, &[900, 901]), of(2, &[]), of(3, &[902])]);
    merge(&mut db, &lists);
    assert_eq!(user::load(&db), had);
}

/// By hand there, in Lutris here: only the player knows whether that is the same. The favourite isn't out of view until
/// then, but no game of this PC is hidden by it.
#[test]
fn a_game_that_may_be_the_same_has_the_favourite_too() {
    for (installed, was_off) in [(true, false), (true, true), (false, false)] {
        let (mut db, pcs) = library();
        let games = [game(7, "Paper Maze")];
        let lists: [(&PairedPc, &[Shown]); 1] = [(&pcs[0], &games)];
        merge(&mut db, &lists);
        let entry = entries(&db)[0].id;
        db.set_favorite(entry, true).unwrap();
        db.set_hidden(entry, true).unwrap();
        if was_off {
            merge(&mut db, &[]);
        }
        let id = here(&mut db, "Paper Maze", installed);
        assert!(merge(&mut db, &lists));
        let g = db.get(id).unwrap().unwrap();
        assert!(entries(&db).is_empty() && g.favorite && !g.hidden);
    }
}

/// Renamed here after the player said which one it is.
#[test]
fn a_new_name_doesnt_bring_the_entry_back() {
    let (mut db, pcs) = library();
    let id = here(&mut db, "Paper Maze Deluxe", true);
    let games = [game(7, "Paper Maze")];
    let it =
        GameRef { source: "lutris".into(), source_id: "paper maze deluxe".into(), name: "Paper Maze Deluxe".into() };
    db.pick_game(pcs[0].id, &it, Some((7, "Paper Maze"))).unwrap();
    db.set_user_name(id, Some("My maze")).unwrap();
    merge(&mut db, &[(&pcs[0], &games)]);
    assert!(entries(&db).is_empty());
}

#[test]
fn the_players_word_makes_it_a_game_of_its_own() {
    let (mut db, pcs) = library();
    here(&mut db, "Paper Maze", true);
    let games = [game(7, "Paper Maze")];
    assert!(!merge(&mut db, &[(&pcs[0], &games)]));
    let it = GameRef { source: "lutris".into(), source_id: "paper maze".into(), name: "Paper Maze".into() };
    db.pick_game(pcs[0].id, &it, None).unwrap();
    assert!(merge(&mut db, &[(&pcs[0], &games)]));
    assert_eq!(names(&db), ["Paper Maze"]);
}

/// … and what the player gave it stays with it while one of them has it.
#[test]
fn a_game_that_two_pcs_have_is_one_entry() {
    let (mut db, pcs) = library();
    let (desk, tower) = ([game(1, "Paper Maze")], [game(4, "Paper Maze"), game(5, "Long Road")]);
    merge(&mut db, &[(&pcs[0], &desk), (&pcs[1], &tower)]);
    assert_eq!(names(&db), ["Long Road", "Paper Maze"]);
    let label = |db: &Db| {
        let g = entries(db).remove(1);
        (g.source_label.unwrap(), g.favorite)
    };
    db.set_favorite(entries(&db)[1].id, true).unwrap();
    assert_eq!(label(&db), ("On Desktop".into(), true));
    merge(&mut db, &[(&pcs[1], &tower)]);
    assert_eq!(label(&db), ("On Tower".into(), true));
    merge(&mut db, &[(&pcs[0], &desk), (&pcs[1], &tower)]);
    assert_eq!(names(&db).len(), 2);
    assert_eq!(label(&db), ("On Desktop".into(), true));
}

/// "Include owned games that are not installed" off: its store doesn't list the game, so the other PC's entry is the only
/// one. On again, there is one still, and it is the store's.
#[test]
fn it_is_one_game_whether_or_not_its_store_lists_it() {
    let (mut db, pcs) = library();
    let mut games = [game(7, "Paper Maze")];
    games[0].told.source = "lutris".into();
    let lists: [(&PairedPc, &[Shown]); 1] = [(&pcs[0], &games)];
    let all = |db: &Db| {
        let its = db.load_all().unwrap().into_iter().filter(|g| g.name == "Paper Maze");
        its.map(|g| (g.source, g.favorite)).collect::<Vec<_>>()
    };
    here(&mut db, "Paper Maze", false);
    merge(&mut db, &lists);
    assert_eq!(all(&db), [(Source::Lutris, false)]);
    db.merge_scan(&[ScannedGame::new(Source::Lutris, "quest", "Quest")], &[Source::Lutris]).unwrap();
    merge(&mut db, &lists);
    assert_eq!(all(&db), [(Source::Paired, false)]);
    db.set_favorite(entries(&db)[0].id, true).unwrap();
    here(&mut db, "Paper Maze", false);
    merge(&mut db, &lists);
    assert_eq!(all(&db), [(Source::Lutris, true)]);
}

/// The same file, but each PC has its own name for it.
#[test]
fn a_favourite_stays_when_the_other_pc_has_another_name_for_it() {
    let (mut db, pcs) = library();
    let of = |id, name| {
        let mut g = rom(id, name);
        g.told.rom.as_mut().unwrap().crc = Some("ABCD1234".into());
        [g]
    };
    let (desk, tower) = (of(1, "Quest (USA)"), of(4, "Quest - Gold"));
    let both: [(&PairedPc, &[Shown]); 2] = [(&pcs[0], &desk), (&pcs[1], &tower)];
    merge(&mut db, &both);
    let id = entries(&db)[0].id;
    db.set_favorite(id, true).unwrap();
    user::save(&db, &[UserCollection { id: 1, name: "Mine".into(), games: vec![id], rule: None }]);
    for (lists, name) in [(&both[1..], "Quest - Gold"), (&both, "Quest (USA)"), (&both[..1], "Quest (USA)")] {
        merge(&mut db, lists);
        let e = entries(&db);
        assert_eq!((e.len(), &*e[0].name, e[0].favorite), (1, name, true));
        assert_eq!(user::load(&db)[0].games, [e[0].id]);
    }
}

/// The PC it was seen on is off, or gone for good, before another one has it.
#[test]
fn what_was_set_aside_is_for_the_next_pc_that_has_the_game() {
    let (mut db, pcs) = library();
    let (desk, tower) = ([game(1, "Paper Maze")], [game(4, "Paper Maze"), game(5, "Long Road")]);
    merge(&mut db, &[(&pcs[0], &desk)]);
    db.set_favorite(entries(&db)[0].id, true).unwrap();
    merge(&mut db, &[]);
    let has = |db: &Db| entries(db).into_iter().map(|g| (g.name, g.favorite)).collect::<Vec<_>>();
    merge(&mut db, &[(&pcs[1], &tower)]);
    assert_eq!(has(&db), [("Long Road".into(), false), ("Paper Maze".into(), true)]);
    merge(&mut db, &[(&pcs[0], &desk), (&pcs[1], &tower)]);
    assert_eq!(has(&db), [("Long Road".into(), false), ("Paper Maze".into(), true)]);
}

/// Whoever lists it: the other PC that has it, or a store of this one. Once it is installed here it is in view.
#[test]
fn a_hidden_game_stays_hidden() {
    for (installed, marked) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut db, pcs) = library();
        let (mut desk, tower) = ([game(1, "Paper Maze")], [game(4, "Paper Maze")]);
        desk[0].told.source = "lutris".into();
        merge(&mut db, &[(&pcs[0], &desk), (&pcs[1], &tower)]);
        let hide = |db: &Db| {
            let e = entries(db).remove(0);
            match marked {
                false => db.set_hidden(e.id, true).unwrap(),
                true => db.set_exclusions(&[(e.source, e.source_id, e.name)], crate::exclude::Mark::NotGame).unwrap(),
            }
        };
        let out_of_view = |db: &Db, g: &Game| match marked {
            false => g.hidden,
            true => db.exclusions().unwrap().iter().any(|m| (m.source, &m.source_id) == (g.source, &g.source_id)),
        };
        hide(&db);
        for lists in [&[(&pcs[1], &tower[..])][..], &[(&pcs[0], &desk), (&pcs[1], &tower)]] {
            merge(&mut db, lists);
            let e = entries(&db);
            assert!(e.len() == 1 && out_of_view(&db, &e[0]), "marked {marked}, {} lists", lists.len());
        }
        let id = here(&mut db, "Paper Maze", installed);
        merge(&mut db, &[(&pcs[0], &desk)]);
        assert!(entries(&db).is_empty());
        assert_eq!(out_of_view(&db, &db.get(id).unwrap().unwrap()), !installed, "marked {marked}");
    }
}

/// Also when a list was read before that.
#[test]
fn a_pc_that_was_switched_off_isnt_listed() {
    let (mut db, pcs) = library();
    let (desk, tower) = ([game(1, "Paper Maze")], [game(5, "Long Road")]);
    let both: [(&PairedPc, &[Shown]); 2] = [(&pcs[0], &desk), (&pcs[1], &tower)];
    merge(&mut db, &both);
    db.show_games_of(pcs[0].id, false).unwrap();
    assert!(merge(&mut db, &both));
    assert_eq!(names(&db), ["Long Road"]);
    db.list_paired(false).unwrap();
    assert!(merge(&mut db, &both));
    assert!(entries(&db).is_empty());
    db.list_paired(true).unwrap();
    assert!(merge(&mut db, &both));
    assert_eq!(names(&db), ["Long Road"]);
}

/// Scans, whatever they find, leave them alone: they are neither missing nor removed.
#[test]
fn a_scan_doesnt_touch_them() {
    let (mut db, pcs) = library();
    merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze")])]);
    let before = entries(&db);
    db.set_fetched(before[0].id, &Art::default(), &Metadata::default()).unwrap();
    let every: Vec<Source> = crate::scan::scanners().iter().flat_map(|s| s.sources).copied().collect();
    db.merge_scan(&[], &every).unwrap();
    let after = entries(&db);
    assert_eq!((after.len(), after[0].id, after[0].missing), (1, before[0].id, None));
}

fn offered(db: &Db) -> Vec<(String, i64, GameId, bool)> {
    let name = |id| db.get(id).unwrap().unwrap().name;
    db.offers().unwrap().into_iter().map(|o| (name(o.game), o.pc, o.theirs, o.maybe)).collect()
}

fn by_hand(db: &mut Db, name: &str, installed: bool) -> GameId {
    let mut g = ScannedGame::new(Source::Manual, name.to_lowercase(), name);
    (g.installed, g.platform) = (installed, Some("windows".into()));
    db.merge_scan(&[g], &[]).unwrap();
    db.load_all().unwrap().iter().find(|g| g.name == name && g.source == Source::Manual).unwrap().id
}

/// Also a game that was here once, and one that another PC has as well.
#[test]
fn it_is_known_where_each_missing_game_can_be_copied_from() {
    let (mut db, pcs) = library();
    by_hand(&mut db, "Long Road", false);
    by_hand(&mut db, "Quest", true);
    let mut other = game(4, "Lantern Hill");
    other.told.source = "lutris".into();
    by_hand(&mut db, "Lantern Hill", false);
    here(&mut db, "Star Garden", false);
    let desk = [game(1, "Paper Maze"), game(2, "Long Road"), game(3, "Quest"), other, game(6, "Star Garden")];
    let tower = [game(1, "Paper Maze")];
    let lists: [(&PairedPc, &[Shown]); 2] = [(&pcs[0], &desk), (&pcs[1], &tower)];
    assert!(merge(&mut db, &lists));
    let mut all = offered(&db);
    all.sort();
    let of = |name: &str, pc: usize, theirs, maybe| (name.to_string(), pcs[pc].id, theirs, maybe);
    let missing = [of("Lantern Hill", 0, 4, true), of("Long Road", 0, 2, false)];
    assert_eq!(all, [&missing[..], &[of("Paper Maze", 0, 1, false), of("Paper Maze", 1, 1, false)]].concat());
    assert_eq!(names(&db), ["Paper Maze"], "the others have an entry here");
    assert!(!merge(&mut db, &lists), "nothing new");
    assert!(merge(&mut db, &[]));
    assert!(offered(&db).is_empty());
}

#[test]
fn a_copied_game_has_all_that_its_entry_had() {
    let (mut db, pcs) = library();
    let old = by_hand(&mut db, "Long Road", false);
    merge(&mut db, &[(&pcs[0], &[game(7, "Paper Maze"), game(8, "Long Road")])]);
    let entry = entries(&db)[0].id;
    for id in [entry, old] {
        db.set_favorite(id, true).unwrap();
    }
    user::save(&db, &[UserCollection { id: 1, name: "Mine".into(), games: vec![entry, old], rule: None }]);
    let games = ["Paper Maze", "Long Road"].map(|n| ScannedGame::new(Source::Lutris, n, n));
    db.merge_scan(&games, &[]).unwrap();
    let [maze, road] = ["Paper Maze", "Long Road"]
        .map(|n| db.load_all().unwrap().iter().find(|g| g.name == n && g.source == Source::Lutris).unwrap().id);
    db.was_copied(entry, maze).unwrap();
    db.was_copied(old, road).unwrap();
    // (Again, or one that is gone: nothing.)
    db.was_copied(entry, road).unwrap();
    let all = db.load_all().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|g| g.favorite && g.installed && g.added > 0));
    assert_eq!(user::load(&db)[0].games, [maze, road]);
    assert!(db.offers().unwrap().is_empty());
}
