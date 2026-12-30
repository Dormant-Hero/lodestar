use super::super::super::saves::tests::{GAMES, Two, id, pc};
use super::super::PcSays;
use super::super::pc::tests::{by_hand, put};
use super::super::tests::{QUEST, rom_here};
use super::*;

/// The desktop lets the laptop copy its games. It has a ROM, a PC game, and one that can't go.
fn two() -> (Two, [GameId; 3]) {
    let mut t = Two::new(GAMES, GAMES);
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let maze = by_hand(&mut t.desk, "Paper Maze", "Games/Maze/maze");
    let loose = by_hand(&mut t.desk, "Loose", "Games/Loose/loose");
    put(&t.desk, "Games/Loose/drive_c/windows/system32/x.dll", b"x");
    put(&t.desk, "Games/Loose/system.reg", b"x");
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    t.desk.give_pc_games_to(lap, true);
    (t, [quest, maze, loose])
}

fn says(t: &Two, game: GameId) -> Option<Result<(), No>> {
    t.desk.sharing.ahead.says(game)
}

/// What the laptop is told: whether it can be copied, and what the desktop says of it.
fn told(t: &Two, game: GameId) -> (bool, Option<PcSays>) {
    let all = t.desk.games_to_show(&pc(&t.desk)).unwrap().games;
    let g = all.into_iter().find(|s| s.told.id == game).unwrap();
    (g.ready, g.pc)
}

#[test]
fn only_what_was_found_to_fit_is_told_of_as_ready() {
    let (mut t, [quest, maze, loose]) = two();
    assert_eq!((told(&t, quest), told(&t, maze)), ((false, None), (false, Some(PcSays::Ask))), "not looked at yet");
    assert!(t.desk.games_to_show(&pc(&t.desk)).unwrap().looking);
    assert!(t.until(|t| [quest, maze, loose].iter().all(|g| says(t, *g).is_some())));
    assert_eq!((told(&t, quest), told(&t, maze)), ((true, None), (true, Some(PcSays::Ask))));
    let (ready, why) = told(&t, loose);
    assert!(!ready && matches!(why, Some(PcSays::Not(_))), "{why:?}");
    assert!(!t.desk.games_to_show(&pc(&t.desk)).unwrap().looking);
    // Its file is gone: found at the next look, without a scan.
    std::fs::remove_file(t.desk.paths.home.join("roms/ps1/q.chd")).unwrap();
    assert!(t.until(|t| says(t, quest).is_some_and(|s| s.is_err())));
    assert!(!told(&t, quest).0);
    // Without the permission for PC games none of them is ready.
    let lap = pc(&t.desk).id;
    t.desk.give_pc_games_to(lap, false);
    assert!(!told(&t, maze).0);
}

/// Nobody may copy anything: no folder is looked at, and nothing is written.
#[test]
fn nothing_is_looked_at_without_the_permission() {
    let (mut t, [quest, ..]) = two();
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, false);
    t.settle();
    std::thread::sleep(Duration::from_millis(300));
    t.settle();
    assert!(says(&t, quest).is_none() && t.desk.sharing.ahead.now.is_none());
    assert!(!file(&t.desk.paths.data_dir).exists());
}

#[test]
fn nothing_is_looked_at_while_a_game_runs() {
    let (mut t, [quest, ..]) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.settle();
    assert!(says(&t, quest).is_none() && t.desk.sharing.ahead.now.is_none());
    assert!(!t.desk.games_to_show(&pc(&t.desk)).unwrap().looking, "it needn't be asked again soon");
    t.desk.launcher.pretend_ended(racer);
    assert!(t.until(|t| says(t, quest) == Some(Ok(()))));
}

/// What was found holds, also after a restart, until something changes.
#[test]
fn a_game_is_looked_at_once() {
    let (mut t, [quest, maze, loose]) = two();
    let data = t.desk.paths.data_dir.clone();
    assert!(t.until(|t| [quest, maze, loose].iter().all(|g| says(t, *g).is_some()) && file(&data).exists()));
    let again = |t: &Two, known| {
        let rom = t.desk.library.get(quest).unwrap().emu.clone().unwrap();
        let look = |id| Game::Pc(Box::new(t.desk.look_at(t.desk.library.get(id).unwrap())));
        let games = vec![(quest, Game::Rom(Box::new(rom))), (maze, look(maze)), (loose, look(loose))];
        look_at_all(games, known, &t.desk.here_for_looks(), &data, &Arc::default(), &unbounded().0)
    };
    assert!(t.until(|_| kept(&data).len() == 3));
    assert_eq!(again(&t, kept(&data)), 0);
    put(&t.desk, "Games/Maze/new.pak", b"new");
    assert_eq!(again(&t, kept(&data)), 1);
    assert_eq!((again(&t, kept(&data)), again(&t, HashMap::new())), (0, 3));
}
