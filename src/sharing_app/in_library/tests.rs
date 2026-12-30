use super::super::games::tests::{QUEST, rom_here};
use super::super::saves::tests::{GAMES, Two, id, pc};
use super::*;
use crate::model::{GameId, Source};
use crate::scan::ScanContext;
use crate::sharing::games::Told;
use crate::sharing::identity::Identity;

fn game(id: GameId, name: &str, ready: bool) -> Shown {
    let source = "manual".into();
    let told = Told { id, name: name.into(), source, store_id: None, installed: true, version: None, rom: None };
    Shown { told, size: None, pc: None, ready }
}

fn names(db: &Db) -> Vec<String> {
    let all = db.load_all().unwrap().into_iter();
    all.filter(|g| g.source == Source::Paired).map(|g| g.name).collect()
}

/// The list is kept, so the other PC needn't be on. What it didn't look at yet, or doesn't give, isn't there.
#[test]
fn a_scan_lists_the_games_that_can_be_copied() {
    let home = tempfile::tempdir().unwrap();
    let mut db = Db::open_memory().unwrap();
    let key = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    db.add_paired_pc(&key, "Desktop", "", 1).unwrap();
    let pc = db.paired_pcs().unwrap().remove(0);
    let mut ctx = ScanContext::from_config(&Default::default());
    (ctx.home, ctx.data_dir, ctx.xdg_data_dirs) = (home.path().into(), home.path().join("data"), vec![]);
    ctx.config.disabled_sources = Source::ALL.iter().map(|s| s.key().to_string()).collect();
    let games = vec![game(1, "Paper Maze", true), game(2, "Long Road", false)];
    lists::keep(&ctx.data_dir, pc.id, &key, games.clone()).unwrap();
    db.show_games_of(pc.id, false).unwrap();
    let scan = |db: &mut Db| crate::app::scan_into_library(db, &ctx, |_| {}).unwrap();
    scan(&mut db);
    assert!(names(&db).is_empty(), "the player switched it off");
    db.show_games_of(pc.id, true).unwrap();
    let (report, stats) = scan(&mut db);
    assert_eq!(names(&db), ["Paper Maze"]);
    assert_eq!((report.total(), stats.added), (0, 0), "nothing new was found on this PC");
    // Another PC got its number? Then it isn't that one's list.
    let other = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    lists::keep(&ctx.data_dir, pc.id, &other, games).unwrap();
    scan(&mut db);
    assert!(names(&db).is_empty());
}

/// The player goes back to an older Lodestar while the other PC is switched off, and it tidies up.
#[test]
fn a_chosen_picture_outlives_an_older_lodestar() {
    let home = tempfile::tempdir().unwrap();
    let (mut db, data) = (Db::open_memory().unwrap(), home.path());
    let key = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    db.add_paired_pc(&key, "Desktop", "", 1).unwrap();
    let pc = db.paired_pcs().unwrap().remove(0).id;
    lists::keep(data, pc, &key, vec![game(1, "Paper Maze", true)]).unwrap();
    merge(&mut db, data).unwrap();
    let id = db.load_all().unwrap()[0].id;
    let cover = crate::art::user_art_dir(&data.join("art"), id).join("cover.png");
    std::fs::create_dir_all(cover.parent().unwrap()).unwrap();
    std::fs::write(&cover, "chosen").unwrap();
    db.set_user_art(id, &crate::model::Art { cover: Some(cover.clone()), ..Default::default() }).unwrap();
    db.show_games_of(pc, false).unwrap();
    merge(&mut db, data).unwrap();
    crate::art::tidy::remove_orphans(&data.join("art"), &[]);
    assert!(!cover.exists());
    db.show_games_of(pc, true).unwrap();
    merge(&mut db, data).unwrap();
    assert_eq!(db.load_all().unwrap()[0].art.cover.as_ref(), Some(&cover));
    assert!(cover.is_file());
}

/// The desktop has a game, and lets the laptop copy it. That is all it takes.
fn two() -> Two {
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    assert!(t.until(|t| theirs(&t.lap) == [QUEST]));
    t
}

fn theirs(st: &AppState) -> Vec<String> {
    st.library.games.iter().filter(|g| g.source == Source::Paired).map(|g| g.name.clone()).collect()
}

fn kept(st: &AppState, pc: &PairedPc) -> Option<Vec<Shown>> {
    lists::of(&st.paths.data_dir, pc.id, &pc.key)
}

fn quiet(t: &Two) {
    let said: Vec<&str> = [&t.desk, &t.lap].iter().flat_map(|st| &st.toasts).map(|t| t.text.as_str()).collect();
    assert!(said.is_empty(), "{said:?}");
}

/// A few more rounds of asking.
fn a_while(t: &mut Two) {
    let begun = Instant::now();
    t.until(|_| begun.elapsed() > EVERY * 4);
}

/// Two PCs that only share saves: neither copies games, so nothing is listed, kept or said.
#[test]
fn nothing_changes_while_no_pc_lets_its_games_be_copied() {
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    a_while(&mut t);
    assert!(theirs(&t.lap).is_empty() && theirs(&t.desk).is_empty());
    assert!(!t.lap.paths.data_dir.join("sharing/lists").exists());
    quiet(&t);
}

/// Switched off, the other PC isn't even asked.
#[test]
fn nothing_is_asked_with_the_switch_off() {
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let (lap, desk) = (pc(&t.desk).id, pc(&t.lap).id);
    t.lap.show_games_of(desk, false);
    t.desk.give_games_to(lap, true);
    a_while(&mut t);
    assert!(theirs(&t.lap).is_empty() && t.lap.sharing.in_library.asks.is_empty());
    assert!(!t.lap.paths.data_dir.join("sharing/lists").exists());
    quiet(&t);
}

#[test]
fn games_come_and_go_with_the_switch_without_a_word() {
    let mut t = two();
    let g = t.lap.library.games.iter().find(|g| g.source == Source::Paired).unwrap().clone();
    assert!(!g.installed && g.last_played.is_none() && g.added_here().is_none() && g.missing.is_none());
    // Those that both have aren't there twice.
    assert_eq!(t.lap.library.games.iter().filter(|g| g.name == "Racer").count(), 1);
    // A new one there, and one that is gone.
    rom_here(&mut t.desk, "Paper Maze", "sony_playstation", &["ps1/maze.chd"]);
    assert!(t.until(|t| theirs(&t.lap) == ["Paper Maze"]));
    // At once, not at the next look.
    let desk = pc(&t.lap).id;
    t.lap.show_games_of(desk, false);
    assert!(theirs(&t.lap).is_empty());
    assert!(kept(&t.lap, &pc(&t.lap)).is_none(), "the list isn't kept either");
    a_while(&mut t);
    assert!(theirs(&t.lap).is_empty());
    quiet(&t);
}

/// A PC that is off is nothing special: its games stay as they were told last.
#[test]
fn a_pc_that_is_off_keeps_its_place() {
    let mut t = two();
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    let desk = pc(&t.lap).id;
    assert!(t.until(|t| !t.lap.connected_to(desk)));
    a_while(&mut t);
    assert_eq!(theirs(&t.lap), [QUEST]);
    quiet(&t);
}

/// Sharing as a whole off and on: gone at once, and there again before the other PC is.
#[test]
fn all_go_with_sharing_and_come_back_with_it() {
    let mut t = two();
    let quest = id(&t.lap, QUEST);
    t.lap.toggle_favorite(quest);
    for on in [false, true, false, true] {
        t.lap.config.sharing.enabled = on;
        t.lap.poll_sharing();
        assert_eq!(theirs(&t.lap).len(), on as usize);
    }
    assert!(t.lap.library.get(quest).unwrap().favorite);
    quiet(&t);
}

#[test]
fn a_hidden_game_stays_hidden_when_the_list_comes_again() {
    let mut t = two();
    let quest = id(&t.lap, QUEST);
    t.lap.set_hidden(quest, true);
    rom_here(&mut t.desk, "Quest, the second", "sony_playstation", &["ps1/q.chd"]);
    assert!(t.until(|t| theirs(&t.lap) == ["Quest, the second"]));
    assert!(t.lap.library.get(quest).unwrap().hidden);
}

/// That PC doesn't let this one copy its games any more.
#[test]
fn what_isnt_given_any_more_isnt_offered() {
    let mut t = two();
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, false);
    assert!(t.until(|t| theirs(&t.lap).is_empty()));
    quiet(&t);
}

#[test]
fn nothing_is_asked_while_a_game_runs_here() {
    let mut t = two();
    let racer = id(&t.lap, "Racer");
    t.lap.launcher.pretend_running(racer);
    a_while(&mut t);
    rom_here(&mut t.desk, "Paper Maze", "sony_playstation", &["ps1/maze.chd"]);
    a_while(&mut t);
    assert_eq!(theirs(&t.lap), [QUEST]);
    t.lap.launcher.pretend_ended(racer);
    assert!(t.until(|t| theirs(&t.lap) == ["Paper Maze"]));
    quiet(&t);
}

#[test]
fn a_pc_that_isnt_paired_any_more_takes_its_games_along() {
    let mut t = two();
    let desk = pc(&t.lap);
    t.lap.remove_paired_pc(&desk);
    assert!(theirs(&t.lap).is_empty());
    assert!(kept(&t.lap, &desk).is_none());
}

/// It was asked for before the switch was turned.
#[test]
fn a_list_that_comes_too_late_isnt_kept() {
    let mut db = Db::open_memory().unwrap();
    let data = tempfile::tempdir().unwrap();
    let key = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    db.add_paired_pc(&key, "Desktop", "", 1).unwrap();
    let pc = db.paired_pcs().unwrap().remove(0);
    db.show_games_of(pc.id, false).unwrap();
    let list = || vec![(pc.id, key, Some(vec![game(1, "Paper Maze", true)]))];
    assert!(!take_in(&mut db, data.path(), list()).unwrap());
    assert!(lists::of(data.path(), pc.id, &key).is_none());
    db.show_games_of(pc.id, true).unwrap();
    assert!(take_in(&mut db, data.path(), list()).unwrap());
    assert_eq!(names(&db), ["Paper Maze"]);
    assert!(take_in(&mut db, data.path(), vec![(pc.id, key, None)]).unwrap());
    assert!(names(&db).is_empty());
}
