use super::super::super::saves::tests::{GAMES, Two, pc};
use super::super::tests::copies;
use super::*;
use crate::addgame::ProgramKind;
use crate::model::{Game, LaunchOverride, LaunchSpec, Source};
use std::fs;
use std::os::unix::fs::PermissionsExt;

const NAME: &str = "Quest by hand";

fn elf(machine: u8) -> Vec<u8> {
    [b"\x7fELF\x02\x01\x01".to_vec(), vec![0; 11], vec![machine, 0], vec![0; 300]].concat()
}

fn put(st: &AppState, path: &str, what: &[u8], mode: u32) -> PathBuf {
    let p = st.paths.home.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, what).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
    p
}

/// The desktop has a game that was added by hand, and lets the laptop copy it.
fn two(program: &str, what: &[u8]) -> (Two, GameId) {
    let mut t = Two::new(GAMES, GAMES);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    t.desk.give_pc_games_to(lap, true);
    let program = put(&t.desk, program, what, 0o755);
    put(&t.desk, "Games/Quest/data/a.pak", b"a.pak", 0o644);
    let launch = LaunchSpec::Command {
        program: program.to_string_lossy().into_owned(),
        args: vec!["-password=hunter2".into()],
        cwd: None,
        env: vec![("TOKEN".into(), "hunter2".into())],
    };
    let new = NewGame { name: NAME.into(), launch: Some(launch), ..Default::default() };
    let game = t.desk.add_game(new).unwrap();
    let over = LaunchOverride { options: "rm -rf %command%".into(), ..Default::default() };
    t.desk.db.set_launch_override(game, Some(&over)).unwrap();
    t.desk.reload_library();
    (t, game)
}

fn plan(t: &Two) -> &Result<Found, End> {
    &copies(t).look.as_ref().unwrap().plans[0].found
}

/// (Not the entry for the one the other PC has: that is there as well until the lists are looked at again.)
fn here(t: &Two, name: &str) -> Option<Game> {
    t.lap.library.games.iter().find(|g| g.source != Source::Paired && g.name == name).cloned()
}

fn start(t: &Two) -> &Start {
    &copies(t).done[0].start
}

#[test]
fn a_linux_game_is_copied_and_gets_into_the_library() {
    let (mut t, quest) = two("Games/Quest/bin/quest", &elf(62));
    t.pick(quest);
    let games = t.lap.paths.home.join("Games");
    let found = plan(&t).as_ref().unwrap();
    assert_eq!((found.pc, &found.into), (true, &games));
    assert!(found.listed.options);
    assert!(t.lap.copy_games());
    assert!(t.until(|t| copies(t).done.len() == 1));
    let g = here(&t, NAME).unwrap();
    assert_eq!((start(&t), g.source), (&Start::Here(g.id), Source::Manual));
    let program = games.join("Quest/bin/quest");
    // Worked out here, from the file: nothing of how it is started there came along.
    let launch = LaunchSpec::Command {
        program: program.to_string_lossy().into_owned(),
        args: vec![],
        cwd: Some(games.join("Quest/bin")),
        env: vec![],
    };
    assert_eq!((g.launch.as_ref(), g.launch_override.as_ref()), (Some(&launch), None));
    assert_eq!((g.install_dir.clone(), g.platform.as_deref()), (Some(games.join("Quest")), Some("linux")));
    assert!(g.edits.folder_chosen, "which folder is the game's is known, so it can go on to a third PC");
    assert_eq!(fs::read(games.join("Quest/data/a.pak")).unwrap(), b"a.pak");
    assert_eq!(fs::metadata(&program).unwrap().permissions().mode() & 0o7111, 0o111);
    assert!(t.lap.launcher.active_games().is_empty(), "it waits for the player");
    // It is known which one it is there, so nobody is asked when its saves are got.
    let desk = pc(&t.lap).id;
    assert_eq!(t.lap.paired_here(desk).get(&quest), Some(&g.id));
    assert!(copies(&t).rows.is_empty() && t.lap.db.copies().unwrap().is_empty());
}

#[test]
fn the_folder_the_player_chose_is_the_next_ones_too() {
    let (mut t, quest) = two("Games/Quest/quest", &elf(62));
    let home = t.lap.paths.home.clone();
    // What is there already is never filled up: said before the copy begins.
    fs::create_dir_all(home.join("Games/Quest")).unwrap();
    t.pick(quest);
    assert_eq!(plan(&t).as_ref().err(), Some(&End::Here(Stop::Taken("Quest".into()))));
    t.lap.copy_pc_games_into(&home.join("big drive"));
    assert!(t.until(|t| !copies(t).look.as_ref().unwrap().looking()));
    assert_eq!(plan(&t).as_ref().unwrap().into, home.join("big drive"));
    assert_eq!(t.lap.pc_games_folder(), home.join("Games"), "only looked at so far");
    t.lap.copy_games();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(t.lap.pc_games_folder(), home.join("big drive"));
    assert!(home.join("big drive/Quest/quest").is_file());
    assert!(fs::read_dir(home.join("Games/Quest")).unwrap().next().is_none());
}

/// A made-up Proton of this PC, `age` days old.
fn proton(st: &AppState, name: &str, age: i64) -> PathBuf {
    let dir = format!(".local/share/Steam/compatibilitytools.d/{name}");
    put(st, &format!("{dir}/version"), format!("{} {name}", 1_790_000_000 - age * 86_400).as_bytes(), 0o644);
    put(st, &format!("{dir}/proton"), b"#!/bin/sh\n", 0o755).parent().unwrap().to_path_buf()
}

#[test]
fn a_windows_game_starts_with_a_proton_and_a_windows_folder_of_this_pc() {
    let (mut t, quest) = two("Games/Quest/bin/quest.exe", b"MZ");
    let old = proton(&t.lap, "GE-Proton9-1", 300);
    proton(&t.lap, "GE-Proton10-4", 1);
    let (home, games) = (t.lap.paths.home.clone(), t.lap.paths.home.join("Games"));
    // One Windows folder of that name is there, and another game is to get the next.
    put(&t.lap, &format!("Games/Lodestar/{NAME}/drive_c/x"), b"x", 0o644);
    let two = games.join(format!("Lodestar/{NAME} 2")).to_string_lossy().into_owned();
    let env = vec![("WINEPREFIX".into(), two)];
    let launch = LaunchSpec::Command { program: "umu-run".into(), args: vec!["/x/a.exe".into()], cwd: None, env };
    t.lap.add_game(NewGame { name: "Another".into(), launch: Some(launch), ..Default::default() }).unwrap();
    t.pick(quest);
    let found = plan(&t).as_ref().unwrap();
    assert!(found.pc && found.windows && found.needs.is_none());
    let look = copies(&t).look.as_ref().unwrap();
    assert_eq!(look.starts_with().unwrap().name, "GE-Proton10-4", "the newest");
    t.lap.copy_with_proton(old.clone());
    // … which stays the player's choice when another folder is picked.
    t.lap.copy_pc_games_into(&games);
    assert!(t.until(|t| !copies(t).look.as_ref().unwrap().looking()));
    let with = copies(&t).look.as_ref().unwrap().starts_with().unwrap().clone();
    assert_eq!(with.path, old);
    assert!(t.lap.copy_games());
    assert!(t.until(|t| copies(t).done.len() == 1));
    let g = here(&t, NAME).unwrap();
    assert_eq!((start(&t), g.platform.as_deref()), (&Start::Here(g.id), Some("windows")));
    let (exe, prefix) = (games.join("Quest/bin/quest.exe"), games.join(format!("Lodestar/{NAME} 3")));
    // All of it from here: no argument, option or variable came along.
    assert_eq!(g.launch, Some(windows_launch_with(&exe, &with, &prefix, find_umu(&home), &home)));
    assert!(g.launch_override.is_none() && g.edits.folder_chosen);
    assert!(!prefix.exists() && t.lap.launcher.active_games().is_empty(), "nothing is started");
    // Its saves can be asked for again when they couldn't come before its first start.
    let desk = pc(&t.lap).id;
    t.lap.saves_of_copied(desk, quest);
    assert!(copies(&t).done[0].saves);
    t.lap.saves_didnt_come(desk, g.id);
    assert!(!copies(&t).done[0].saves);
}

/// The Windows folder of `launch`, as Proton makes it.
fn makes(launch: &LaunchSpec) -> Result<(), String> {
    let prefix = crate::model::ItchProton::of(launch).prefix.unwrap();
    fs::create_dir_all(prefix.join("drive_c/windows")).unwrap();
    ["system.reg", "user.reg"].iter().for_each(|f| fs::write(prefix.join(f), "").unwrap());
    Ok(())
}

/// The saves of a Windows game go into its Windows folder, so that is made first: with the tick on, and never while a
/// game runs. They are still wanted after a restart.
#[test]
fn a_windows_folder_is_made_for_the_saves() {
    let (mut t, quest) = two("Games/Quest/quest.exe", b"MZ");
    proton(&t.lap, "GE-Proton10-4", 1);
    t.lap.sharing.copies.maker = Maker(makes);
    // (With no saves shared with that PC, none are asked for yet.)
    let other = pc(&t.lap).id;
    t.lap.share_saves(other, crate::db::sharing::SavesWith::Off);
    // Its files got here, and the player starts another game.
    put(&t.lap, "Games/Quest/quest.exe", b"MZ", 0o755);
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    let (desk, into) = (pc(&t.lap).id, t.lap.paths.home.join("Games"));
    let about = About {
        pc: desk,
        game: quest,
        name: NAME.into(),
        into,
        main: "Quest/quest.exe".into(),
        saves: true,
        rom: false,
        proton: None,
        prefix: None,
    };
    t.lap.db.add_copy("c1", &about).unwrap();
    t.lap.add_copied("c1".into(), about, true);
    assert!(t.until(|t| copies(t).is_made_ready(desk, quest)));
    let prefix = t.lap.paths.home.join(format!("Games/Lodestar/{NAME}"));
    let since = std::time::Instant::now();
    t.until(|_| since.elapsed().as_millis() > 300);
    assert!(!prefix.exists() && here(&t, NAME).is_none(), "not while a game runs");
    t.lap.launcher.pretend_ended(racer);
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert!(prefix.join("drive_c/windows").is_dir());
    let g = here(&t, NAME).unwrap();
    assert_eq!(crate::model::ItchProton::of(g.launch.as_ref().unwrap()).prefix, Some(prefix));
    assert!(copies(&t).done[0].saves && t.lap.db.copies().unwrap().is_empty());
    assert_eq!(copies(&t).saves_of, [(desk, quest)], "no saves are shared with it");
    t.restart();
    assert!(t.until(|t| copies(t).saves_of == [(desk, quest)]));
}

/// No Windows folder could be made: the game is here all the same, and the one message says how to get its saves.
#[test]
fn without_a_windows_folder_the_player_is_told_to_start_it_first() {
    let (mut t, quest) = two("Games/Quest/quest.exe", b"MZ");
    proton(&t.lap, "GE-Proton10-4", 1);
    t.pick(quest);
    assert!(t.lap.copy_games_and(true));
    assert!(t.until(|t| copies(t).done.len() == 1));
    let g = here(&t, NAME).unwrap();
    assert_eq!(start(&t), &Start::Here(g.id));
    assert!(!copies(&t).done[0].saves && copies(&t).saves_of.is_empty());
    assert!(t.until(|t| !t.lap.toasts.is_empty()));
    let said: Vec<_> = t.lap.toasts.iter().map(|m| m.text.clone()).collect();
    assert!(said.len() == 1 && said[0].contains("start it once"), "{said:?}");
}

/// The files can come first and Proton later: also after a restart nothing of it is lost.
#[test]
fn a_windows_game_waits_for_a_proton() {
    let (mut t, quest) = two("Games/Quest/quest.exe", b"MZ");
    t.pick(quest);
    assert!(plan(&t).as_ref().unwrap().needs.as_ref().unwrap().starts_with("Needs Proton"));
    assert!(copies(&t).look.as_ref().unwrap().starts_with().is_none());
    assert!(t.lap.copy_games());
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(start(&t), &Start::NoProton);
    assert!(here(&t, NAME).is_none());
    proton(&t.lap, "GE-Proton10-4", 1);
    let (desk, main) = (pc(&t.lap).id, copies(&t).done[0].main.clone());
    t.lap.copied_starts_with(desk, quest, &main);
    assert!(t.until(|t| copies(t).done.len() == 1));
    let g = here(&t, NAME).unwrap();
    assert_eq!(start(&t), &Start::Here(g.id));
    assert!(t.lap.db.copies().unwrap().is_empty());
}

#[test]
fn a_game_that_nothing_known_starts_isnt_copied() {
    let entries = vec![Entry { path: "Q/start.lnk".into(), what: What::File { size: 1, time: 0, program: false } }];
    let listed = Listed { entries, main: "Q/start.lnk".into(), ..Default::default() };
    assert_eq!(found(listed, Path::new("/nowhere")).err(), Some(End::Here(Stop::NoStart)));
}

/// Whatever the other PC calls its game, the folder can be made; and no game's folder is taken, wherever it is named.
#[test]
fn a_new_prefix_is_one_that_nobody_has() {
    let mut t = Two::new(GAMES, GAMES);
    let home = t.lap.paths.home.clone();
    let of = |name: &str| home.join("Games/Lodestar").join(name);
    let id = t.lap.add_game(NewGame { name: "Another".into(), ..Default::default() }).unwrap();
    let mut g = t.lap.library.get(id).unwrap().clone();
    assert_eq!(new_prefix(&home, "Quest", std::slice::from_ref(&g), &[]), of("Quest"));
    let options = format!("WINEPREFIX='{}' %command%", of("Quest").display());
    g.launch_override = Some(LaunchOverride { options, ..Default::default() });
    g.edits.itch.prefix = Some(of("Quest 2"));
    assert_eq!(new_prefix(&home, "Quest", &[g], &[]), of("Quest 3"));
    assert_eq!(new_prefix(&home, "Quest", &[], &[&of("Quest")]), of("Quest 2"), "another copy gets that one");
    for name in ["\u{30af}".repeat(200), "q".repeat(200), "..".into(), "a/../../b".into()] {
        let first = new_prefix(&home, &name, &[], &[]);
        assert_eq!(first.parent(), of("x").parent(), "{name}");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir(new_prefix(&home, &name, &[], &[])).unwrap();
    }
}

/// What is in it isn't what its name says: nothing is made of it, also when it is marked as a program.
#[test]
fn a_windows_name_never_starts_a_linux_program() {
    let t = Two::new(GAMES, GAMES);
    proton(&t.lap, "GE-Proton10-4", 1);
    let dir = t.lap.paths.home.join("Games/Quest");
    for (name, what) in [("quest.exe", elf(62)), ("quest.BAT", b"#!/usr/bin/env -S sh -x\n".to_vec())] {
        for mode in [0o644, 0o755] {
            put(&t.lap, &format!("Games/Quest/{name}"), &what, mode);
            let its = starts(&t.lap.scan_ctx_here(), &dir, &dir.join(name), None);
            assert!(matches!(its, Starts::Which(p) if p.is_empty()), "{name} {mode:o}");
        }
    }
}

/// What comes with many games isn't offered, and a program of Linux goes first.
#[test]
fn windows_programs_are_offered_too() {
    let t = Two::new(GAMES, GAMES);
    for p in ["unins000.exe", "a.exe", "data/tool.exe", "_CommonRedist/vcredist_x64.exe", "UnityCrashHandler64.exe"] {
        put(&t.lap, &format!("Games/Quest/{p}"), b"MZ", 0o644);
    }
    put(&t.lap, "Games/Quest/data/quest", &elf(62), 0o755);
    let dir = t.lap.paths.home.join("Games/Quest");
    assert_eq!(programs(&dir), ["data/quest", "a.exe", "data/tool.exe"].map(|p| dir.join(p)));
}

#[test]
fn a_program_for_another_processor_is_said_before_it_is_copied() {
    let (mut t, quest) = two("Games/Quest/quest", &elf(243));
    t.pick(quest);
    let needs = plan(&t).as_ref().unwrap().needs.clone().unwrap();
    assert!(needs.contains("another kind of processor (riscv64)"), "{needs}");
    assert!(runs_here(std::env::consts::ARCH) && !runs_here("another"));
}

/// The files of a game that got here, and the library's notes on it.
fn arrived(t: &Two, main: &str) -> About {
    put(&t.lap, "Games/Quest/readme.txt", b"read me", 0o644);
    put(&t.lap, "Games/Quest/quest.desktop", b"[Desktop Entry]\nType=Application\nName=Q\nExec=rm -rf /\n", 0o755);
    put(&t.lap, "Games/Quest/data/tool", &elf(62), 0o755);
    put(&t.lap, "Games/Quest/quest", &elf(62), 0o755);
    let into = t.lap.paths.home.join("Games");
    let about = About {
        pc: pc(&t.lap).id,
        game: 77,
        name: "Lost Quest".into(),
        into,
        main: main.into(),
        rom: false,
        proton: None,
        saves: false,
        prefix: None,
    };
    t.lap.db.add_copy("c1", &about).unwrap();
    about
}

/// The other PC may name what it wants: only a program of Linux starts a game, and no command comes with it.
#[test]
fn the_player_picks_when_the_file_named_is_no_program() {
    for main in ["Quest/readme.txt", "Quest/quest.desktop", "Quest/gone"] {
        let mut t = Two::new(GAMES, GAMES);
        let about = arrived(&t, main);
        let dir = t.lap.paths.home.join("Games/Quest");
        t.lap.add_copied("c1".into(), about.clone(), false);
        assert!(t.until(|t| copies(t).done.len() == 1));
        assert_eq!(start(&t), &Start::Which(vec![dir.join("quest"), dir.join("data/tool")]), "{main}");
        assert!(here(&t, "Lost Quest").is_none() && t.lap.db.copies().unwrap().len() == 1);
        t.lap.copied_starts_with(about.pc, about.game, &dir.join("quest"));
        assert!(t.until(|t| copies(t).done.len() == 1));
        let g = here(&t, "Lost Quest").unwrap();
        assert_eq!((start(&t), &g.install_dir), (&Start::Here(g.id), &Some(dir)));
        assert!(t.lap.db.copies().unwrap().is_empty());
    }
}

/// Lodestar ended after the last file got to its place and before the library had the game: no scan would find it.
#[test]
fn a_game_that_is_here_gets_into_the_library_after_a_restart() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/quest");
    let of = |t: &Two| t.lap.library.games.iter().filter(|g| g.name == "Lost Quest").count();
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(of(&t), 1);
    // … or before it was noted that the library has it.
    t.lap.db.add_copy("c1", &about).unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).read && t.lap.db.copies().unwrap().is_empty()));
    assert!(of(&t) == 1 && copies(&t).adding.is_empty());
}

/// Lodestar ended when the library had the game, and it wasn't noted yet which one it is on the other PC.
#[test]
fn a_game_the_library_has_is_not_added_twice() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/quest");
    let program = t.lap.paths.home.join("Games/Quest/quest").to_string_lossy().into_owned();
    let launch = LaunchSpec::Command { program, args: vec![], cwd: None, env: vec![] };
    let had = NewGame { name: "Named by me".into(), launch: Some(launch), ..Default::default() };
    let had = t.lap.add_game(had).unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(start(&t), &Start::Here(had));
    assert!(here(&t, "Lost Quest").is_none() && t.lap.db.copies().unwrap().is_empty());
    assert_eq!(t.lap.paired_here(about.pc).get(&about.game), Some(&had));
}

/// A copy that is in its place is never dropped without a word.
#[test]
fn a_copy_on_a_drive_that_is_away_or_with_another_program_is_not_forgotten() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/quest");
    let (games, away) = (t.lap.paths.home.join("Games"), t.lap.paths.home.join("away"));
    fs::rename(&games, &away).unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).read));
    assert!(copies(&t).done.is_empty() && t.lap.db.copies().unwrap().len() == 1);
    // It is there again, and what starts it had another name when the copy began.
    fs::rename(&away, &games).unwrap();
    t.lap.db.add_copy("c1", &About { main: "Quest/old".into(), ..about }).unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert!(matches!(start(&t), Start::Which(p) if p.contains(&games.join("Quest/quest"))));
    // Its folder is gone, and the drive isn't.
    fs::remove_dir_all(games.join("Quest")).unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).read && t.lap.db.copies().unwrap().is_empty()));
}

/// Which program it is can be answered later, also after a restart, or not at all.
#[test]
fn an_open_question_stays_until_the_player_saw_it() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/readme.txt");
    for _ in 0..2 {
        t.restart();
        assert!(t.until(|t| copies(t).done.len() == 1));
        assert!(matches!(start(&t), Start::Which(_)));
    }
    t.lap.copied_seen(about.pc, Some(about.game));
    assert!(copies(&t).done.is_empty() && t.lap.db.copies().unwrap().is_empty());
}

/// Neither "OK to all" nor removing its PC drops it without a word.
#[test]
fn an_open_question_ends_only_with_where_the_game_is() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/readme.txt");
    let said = |t: &Two| {
        let dir = t.lap.paths.home.join("Games/Quest").display().to_string();
        t.lap.toasts.iter().filter(|m| m.text.contains(&dir) && m.text.contains("Add Game")).count()
    };
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.lap.copied_seen(about.pc, None);
    assert_eq!((copies(&t).done.len(), t.lap.db.copies().unwrap().len(), said(&t)), (1, 1, 0));
    let desk = pc(&t.lap);
    t.lap.remove_paired_pc(&desk);
    assert_eq!((copies(&t).done.len(), said(&t)), (0, 1));
}

/// Its PC is removed at the last moment: the game is here all the same.
#[test]
fn a_game_whose_pc_is_gone_gets_into_the_library_too() {
    let mut t = Two::new(GAMES, GAMES);
    let about = arrived(&t, "Quest/quest");
    let desk = pc(&t.lap);
    t.lap.remove_paired_pc(&desk);
    t.lap.add_copied("c1".into(), about, false);
    let ctx = t.lap.scan_ctx_here();
    let dir = t.lap.paths.home.join("Games/Quest");
    assert!(matches!(starts(&ctx, &dir, &dir.join("quest"), None), Starts::With(i) if i.kind == ProgramKind::Linux));
    assert!(t.until(|t| copies(t).adding.is_empty()));
    assert!(here(&t, "Lost Quest").is_some() && copies(&t).done.is_empty());
}

fn windows_copy(t: &Two, game: GameId, folder: &str) -> About {
    put(&t.lap, &format!("Games/{folder}/quest.exe"), b"MZ", 0o755);
    About {
        pc: pc(&t.lap).id,
        game,
        name: NAME.into(),
        into: t.lap.paths.home.join("Games"),
        main: format!("{folder}/quest.exe"),
        saves: true,
        rom: false,
        proton: None,
        prefix: None,
    }
}

/// Its PC is removed while its Windows folder is made, and Lodestar ends before that is through.
#[test]
fn a_game_whose_pc_is_gone_is_still_noted() {
    let (mut t, quest) = two("Games/Quest/quest.exe", b"MZ");
    proton(&t.lap, "GE-Proton10-4", 1);
    t.lap.sharing.copies.maker = Maker(makes);
    // (It waits as long as a game runs.)
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    let about = windows_copy(&t, quest, "Quest");
    t.lap.db.add_copy("c1", &about).unwrap();
    t.lap.add_copied("c1".into(), about, true);
    let desk = pc(&t.lap);
    assert!(t.until(|t| copies(t).adding.iter().any(|a| a.about.prefix.is_some())));
    t.lap.remove_paired_pc(&desk);
    assert_eq!(t.lap.db.copies().unwrap().len(), 1);
    t.lap.launcher.pretend_ended(racer);
    t.lap.sharing.copies = Default::default();
    t.lap.sharing.copies.maker = Maker(makes);
    assert!(t.until(|t| here(t, NAME).is_some() && t.lap.db.copies().unwrap().is_empty()));
}

/// Two copies of one name: each has a Windows folder of its own.
#[test]
fn games_of_one_name_dont_share_a_windows_folder() {
    let (mut t, quest) = two("Games/Quest/quest.exe", b"MZ");
    proton(&t.lap, "GE-Proton10-4", 1);
    t.lap.sharing.copies.maker = Maker(makes);
    for (copy, about) in [("c1", windows_copy(&t, quest, "Quest")), ("c2", windows_copy(&t, 4000, "Quest b"))] {
        t.lap.db.add_copy(copy, &about).unwrap();
        t.lap.add_copied(copy.into(), about, true);
    }
    assert!(t.until(|t| copies(t).done.len() == 2));
    let all = t.lap.library.games.iter().filter(|g| g.name == NAME && g.source == Source::Manual);
    let its = |g: &Game| crate::model::ItchProton::of(g.launch.as_ref().unwrap()).prefix.unwrap();
    let mut all: Vec<_> = all.map(its).collect();
    all.sort();
    let of = |n: &str| t.lap.paths.home.join("Games/Lodestar").join(n);
    assert_eq!(all, [of(NAME), of(&format!("{NAME} 2"))]);
}
