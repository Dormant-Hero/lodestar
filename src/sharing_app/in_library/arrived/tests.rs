use super::super::ask::tests::two;
use super::*;
use crate::library::user::{self, UserCollection};
use crate::model::Source;
use crate::sharing_app::copies::tests::copies;
use crate::sharing_app::games::tests::{QUEST, rom_here};
use crate::sharing_app::saves::tests::{GAMES, Two, pc};
use std::os::unix::fs::PermissionsExt;

/// The desktop lets the laptop copy these PC games, which are in the laptop's library.
fn with_pc_games(names: &[&str]) -> (Two, Vec<GameId>) {
    let mut t = Two::new(GAMES, GAMES);
    let lap = pc(&t.desk).id;
    for name in names {
        let program = t.desk.paths.home.join("Games").join(name).join("run");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let elf = [b"\x7fELF\x02\x01\x01".to_vec(), vec![0; 11], vec![62, 0], vec![0; 300]].concat();
        std::fs::write(&program, elf).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let program = program.to_string_lossy().into_owned();
        let launch = LaunchSpec::Command { program, args: vec![], cwd: None, env: vec![] };
        let new = crate::edit_app::NewGame { name: name.to_string(), launch: Some(launch), ..Default::default() };
        t.desk.add_game(new).unwrap();
    }
    t.desk.give_games_to(lap, true);
    t.desk.give_pc_games_to(lap, true);
    let its = |t: &Two| {
        let of = |n: &&str| t.lap.library.games.iter().find(|g| g.source == Source::Paired && g.name == **n);
        names.iter().filter_map(|n| of(n).map(|g| g.id)).collect::<Vec<_>>()
    };
    assert!(t.until(|t| its(t).len() == names.len()));
    let ids = its(&t);
    (t, ids)
}

fn copy(t: &mut Two, id: GameId) {
    assert_eq!(t.lap.press_from_pc(id), None);
    assert!(t.until(|t| t.lap.copy_question().is_some_and(|q| q.can)));
    assert!(t.lap.answer_copy(true));
    assert!(t.until(|t| !copies(t).beginning()));
}

fn told(t: &Two) -> Vec<&str> {
    t.lap.toasts.iter().map(|m| m.text.as_str()).collect()
}

#[test]
fn a_copied_pc_game_is_the_entry_from_then_on() {
    let (mut t, ids) = with_pc_games(&["Paper Maze"]);
    let entry = ids[0];
    t.lap.toggle_favorite(entry);
    t.lap.db.set_user_name(entry, Some("My Maze")).unwrap();
    user::save(&t.lap.db, &[UserCollection { id: 1, name: "Mine".into(), games: vec![entry], rule: None }]);
    t.lap.reload_library();
    copy(&mut t, entry);
    assert!(t.until(|t| t.lap.now_called(entry).is_some()));
    let game = t.lap.now_called(entry).unwrap();
    let g = t.lap.library.get(game).unwrap();
    assert_eq!((g.source, g.display_name(), g.favorite, g.installed), (Source::Manual, "My Maze", true, true));
    assert_eq!(user::load(&t.lap.db)[0].games, [game]);
    assert!(t.lap.library.games.iter().all(|g| g.source != Source::Paired) && t.lap.pc_button(game).is_none());
    // It is still known which one it is there, under the name the player gave it.
    let desk = pc(&t.lap).id;
    assert_eq!(t.lap.paired_here(desk).values().collect::<Vec<_>>(), [&game]);
    assert_eq!(told(&t), ["Paper Maze is copied, and in your library."]);
}

#[test]
fn games_that_get_here_together_get_one_message() {
    let (mut t, ids) = with_pc_games(&["Lantern Hill", "Long Road", "Paper Maze"]);
    // (They wait, so that all of them are there when the first one begins.)
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    ids.iter().for_each(|id| copy(&mut t, *id));
    t.lap.launcher.pretend_ended(racer);
    assert!(t.until(|t| copies(t).done.len() == 3));
    assert!(t.until(|t| !t.lap.toasts.is_empty()));
    assert_eq!(told(&t), ["3 games are copied, and in your library: Lantern Hill, Long Road, Paper Maze."]);
}

/// Nothing is said over a game that runs.
#[test]
fn the_message_waits_until_the_player_is_done() {
    let (mut t, _) = with_pc_games(&[]);
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    t.lap.tell_it_is_here("Paper Maze".into(), None);
    t.lap.tell_what_is_here();
    assert!(told(&t).is_empty());
    t.lap.launcher.pretend_ended(racer);
    t.lap.tell_what_is_here();
    assert_eq!(told(&t).len(), 1);
}

/// Without their Windows folders the saves can't come yet: that is in the same message.
#[test]
fn the_message_says_which_games_have_to_be_started_first() {
    let (mut t, _) = with_pc_games(&[]);
    let desk = Some("Desktop".to_string());
    t.lap.tell_it_is_here("Paper Maze".into(), desk.clone());
    t.lap.tell_what_is_here();
    t.lap.tell_it_is_here("Paper Maze".into(), None);
    t.lap.tell_it_is_here("Long Road".into(), desk);
    t.lap.tell_what_is_here();
    let page = "then go to the page Games on Desktop.";
    let one =
        format!("Paper Maze is copied, and in your library. To get its saves, start it once and close it, {page}");
    let all = "2 games are copied, and in your library: Paper Maze, Long Road.";
    let two = format!("{all} To get the saves of Long Road, start each once and close it, {page}");
    assert_eq!(told(&t), [one, two]);
}

/// The scan finds an emulated game, perhaps under another name: by its file it is known which one it is.
#[test]
fn a_copied_rom_takes_over_its_entry_when_a_scan_finds_it() {
    let (mut t, entry) = two();
    t.lap.toggle_favorite(entry);
    copy(&mut t, entry);
    assert!(t.until(|t| copies(t).done.len() == 1));
    let game = rom_here(&mut t.lap, "Quest the Second", "sony_playstation", &["psx/q.chd"]);
    assert_eq!(t.lap.now_called(entry), Some(game));
    let g = t.lap.library.get(game).unwrap();
    assert!(g.favorite && g.source == Source::Emulator);
    let desk = pc(&t.lap).id;
    let there = t.desk.library.games.iter().find(|g| g.name == QUEST).unwrap().id;
    assert_eq!(t.lap.paired_here(desk).get(&there), Some(&game));
}

/// A game that was here once goes on with the Windows folder it had: the player's saves are in there.
#[test]
fn the_windows_folder_a_game_had_is_used_again() {
    let (mut t, _) = with_pc_games(&[]);
    let prefix = t.lap.paths.home.join("Games/Lodestar/Paper Maze");
    let env = vec![("WINEPREFIX".to_string(), prefix.to_string_lossy().into_owned())];
    let launch = LaunchSpec::Command { program: "umu-run".into(), args: vec!["/gone/a.exe".into()], cwd: None, env };
    let new = crate::edit_app::NewGame { name: "Paper Maze".into(), launch: Some(launch), ..Default::default() };
    let old = t.lap.add_game(new).unwrap();
    assert_eq!(t.lap.prefix_of_entry(old), None, "it is gone too");
    std::fs::create_dir_all(&prefix).unwrap();
    assert_eq!(t.lap.prefix_of_entry(old), Some(prefix));
}

/// Switched off, its entry goes at once. The copy the player asked for goes on, and nothing the entry had is lost.
#[test]
fn a_copy_goes_on_when_its_entry_is_switched_off() {
    let (mut t, entry) = two();
    let desk = pc(&t.lap).id;
    t.lap.toggle_favorite(entry);
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    copy(&mut t, entry);
    t.lap.show_games_of(desk, false);
    assert!(t.lap.library.get(entry).is_none() && t.lap.games_coming().is_empty());
    assert_eq!(copies(&t).rows.len(), 1, "it is on the page of that PC");
    t.lap.launcher.pretend_ended(racer);
    assert!(t.until(|t| copies(t).done.len() == 1));
    let game = rom_here(&mut t.lap, QUEST, "sony_playstation", &["psx/q.chd"]);
    t.lap.show_games_of(desk, true);
    assert!(t.until(|t| t.lap.library.get(game).is_some_and(|g| g.favorite)));
    let all = t.lap.library.games.iter().filter(|g| g.name == QUEST);
    assert_eq!(all.map(|g| g.source).collect::<Vec<_>>(), [Source::Emulator]);
}

/// It was here once: its files were deleted, and the player said in Edit that it isn't installed.
#[test]
fn a_game_that_is_copied_again_is_installed() {
    let (mut t, ids) = with_pc_games(&["Paper Maze"]);
    copy(&mut t, ids[0]);
    assert!(t.until(|t| t.lap.now_called(ids[0]).is_some()));
    let game = t.lap.now_called(ids[0]).unwrap();
    std::fs::remove_dir_all(t.lap.paths.home.join("Games/Paper Maze")).unwrap();
    let mut edits = t.lap.library.get(game).unwrap().edits.clone();
    edits.installed = Some(false);
    edits.notes = "mine".into();
    t.lap.db.set_edits(game, &edits).unwrap();
    crate::sharing_app::in_library::merge(&mut t.lap.db, &t.lap.paths.data_dir.clone()).unwrap();
    t.lap.reload_library();
    t.lap.sharing.copies.done.clear();
    copy(&mut t, game);
    assert!(t.until(|t| copies(t).done.len() == 1));
    let all: Vec<_> = t.lap.library.games.iter().filter(|g| g.name == "Paper Maze").collect();
    assert_eq!(all.len(), 1);
    assert!(all[0].installed && all[0].edits.notes == "mine" && t.lap.pc_button(all[0].id).is_none());
}
