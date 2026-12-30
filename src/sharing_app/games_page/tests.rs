use super::super::games::tests::{QUEST, rom_here};
use super::super::saves::tests::{GAMES, Two, pc};
use super::*;
use crate::model::ScannedGame;
use crate::sharing::copy::list::{Entry, What};
use crate::sharing::service::Listed;

/// A Steam game, in the library of `st`.
fn steam(st: &mut AppState, games: &[(&str, &str, bool)]) {
    let game = |(app, name, installed): &(&str, &str, bool)| {
        let mut g = ScannedGame::new(Source::Steam, *app, *name);
        g.installed = *installed;
        g
    };
    st.db.merge_scan(&games.iter().map(game).collect::<Vec<_>>(), &[Source::Steam]).unwrap();
    st.reload_library();
}

#[test]
fn each_game_says_what_can_be_done_with_it() {
    let mut t = Two::new(GAMES, &GAMES[..1]);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    steam(
        &mut t.desk,
        &[("10", "Ours", true), ("20", "Theirs", true), ("40", "On both", true), ("30", "Not installed there", false)],
    );
    steam(&mut t.lap, &[("10", "Ours", false), ("40", "Another name", true)]);
    let (desk, lap) = (pc(&t.lap), pc(&t.desk).id);
    let look = |t: &mut Two| {
        t.lap.look_at_games(desk.id);
        t.until(|t| !matches!(t.lap.sharing.copies.shelves[&desk.id], Shelf::Asked(_)));
        t.lap.games_on(desk.id)
    };
    assert!(look(&mut t).is_none());
    let why = t.lap.no_games_line(&desk).unwrap();
    assert!(why.starts_with("Desktop doesn't let this PC copy its games.") && why.contains(GIVES), "{why}");
    t.desk.give_games_to(lap, true);
    let rows = look(&mut t).unwrap();
    assert_eq!(t.lap.no_games_line(&desk), None);
    let of = |name: &str| rows.iter().find(|r| r.game.told.name == name).unwrap();
    assert_eq!(of(QUEST).can, Can::Copy);
    assert!(of(QUEST).line.starts_with("PlayStation"), "{}", of(QUEST).line);
    assert!(matches!(of("Ours").can, Can::Steam(id) if t.lap.library.get(id).unwrap().name == "Ours"));
    assert_eq!(of("Theirs").can, Can::SteamPage(20), "Steam knows whether the account has it");
    assert_eq!(of("On both").can, Can::Here);
    assert_eq!(of("Made-up Quest").can, Can::Here);
    assert!(matches!(&of("Racer").can, Can::Not(how) if how.contains("the same way as there")));
    assert!(rows.iter().all(|r| r.game.told.name != "Not installed there"));
    let names: Vec<_> = rows.iter().map(|r| r.game.told.name.to_lowercase()).collect();
    assert!(names.is_sorted());
}

/// By the library alone, and by what the player said or copied before.
#[test]
fn a_pc_game_says_why_it_cant_be_copied() {
    let mut t = Two::new(GAMES, GAMES);
    let (desk, lap) = (pc(&t.lap), pc(&t.desk).id);
    let mut add = |name: &str, path: &str, platform: &str, jar: bool| {
        // (All of it is there: that PC looks beforehand what of it can be copied.)
        let program = t.desk.paths.home.join(path);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let elf = [b"\x7fELF\x02\x01\x01".to_vec(), vec![0; 11], vec![62, 0], vec![0; 300]].concat();
        std::fs::write(&program, if path.ends_with(".exe") { b"MZ".to_vec() } else { elf }).unwrap();
        let program = program.to_string_lossy().into_owned();
        let (program, args) = if jar { ("java".into(), vec!["-jar".into(), program]) } else { (program, vec![]) };
        let launch = crate::model::LaunchSpec::Command { program, args, cwd: None, env: vec![] };
        let platform = Some(platform.to_string());
        let new = crate::edit_app::NewGame { name: name.into(), launch: Some(launch), platform, ..Default::default() };
        t.desk.add_game(new).unwrap()
    };
    let linux = add("Linux game", "Games/Linux game/a", "linux", false);
    add("Windows game", "Games/Windows game/b.exe", "windows", false);
    add("Java game", "Games/Java game/c.jar", "linux", true);
    add("In Steam", "lib/steamapps/common/D/d", "linux", false);
    t.desk.give_games_to(lap, true);
    let rows = |t: &mut Two| {
        t.lap.look_at_games(desk.id);
        assert!(t.until(|t| t.lap.sharing.copies.has_games(desk.id)));
        t.lap.games_on(desk.id).unwrap()
    };
    let can = |rows: &[OnPage], name: &str| rows.iter().find(|r| r.game.told.name == name).unwrap().can.clone();
    let not = |can: Can| if let Can::Not(why) = can { why } else { panic!("{can:?}") };
    let off = rows(&mut t);
    assert!(not(can(&off, "Linux game")).contains("doesn't let this PC copy PC games"));
    assert!(t.lap.pc_games_off_line(&desk).unwrap().contains(GIVES_PC));
    t.desk.give_pc_games_to(lap, true);
    let on = rows(&mut t);
    assert_eq!((can(&on, "Linux game"), t.lap.pc_games_off_line(&desk)), (Can::Copy, None));
    assert!(not(can(&off, "Windows game")).contains("doesn't let this PC copy PC games"));
    assert_eq!(can(&on, "Windows game"), Can::Copy);
    assert_eq!(not(can(&on, "Java game")), "Java games can't be copied yet.");
    assert!(not(can(&on, "In Steam")).contains("store's launcher"));
    // The player said which one here it is.
    let here = super::super::saves::tests::id(&t.lap, "Cards");
    t.lap.pick_game(desk.id, here, Some((linux, "Linux game")));
    assert_eq!(can(&rows(&mut t), "Linux game"), Can::Here);
}

fn found(sizes: &[u64], left: &[&str], free: Option<u64>) -> Found {
    let file = |(n, size): (usize, &u64)| Entry {
        path: format!("{n}.bin"),
        what: What::File { size: *size, time: 0, program: false },
    };
    let left = left.iter().map(|l| l.to_string()).collect();
    let listed = Listed { entries: sizes.iter().enumerate().map(file).collect(), left, ..Default::default() };
    Found { listed, pc: false, windows: false, into: "/home/me/ROMs/psx".into(), free, needs: None }
}

#[test]
fn what_would_come_is_said_in_plain_words() {
    let f = found(&[1 << 20, 1 << 20], &["title.tik"], Some(1 << 30));
    let line = found_line(&f, "/home/me".as_ref());
    assert!(line.starts_with("2 files, ") && line.ends_with("into ~/ROMs/psx"), "{line}");
    let left = left_line(&f, "Desktop").unwrap();
    assert!(left.contains("title.tik") && left.ends_with("The game may not start without it."), "{left}");
    assert!(!left.contains("licence"));
    let both = left_line(&found(&[1], &["a.rap", "DLC.EDAT"], None), "Desktop").unwrap();
    assert_eq!(
        both,
        "Stays on Desktop, as it belongs to that PC: a.rap. Stays on Desktop, as it needs a licence, which Lodestar never \
         copies: DLC.EDAT. The game may not start without it."
    );
    assert_eq!(left_line(&found(&[1], &[], None), "Desktop"), None);
    // Together they don't fit, though each does.
    let big = found(&[700 << 20], &[], Some(2 << 30));
    assert!(!room_line([&big].into_iter()).1);
    assert!(room_line([&big, &big].into_iter()).1);
    // What has to stay free counts, as it does when the copy begins.
    let (line, full) = room_line([&found(&[700 << 20], &[], Some(1 << 30))].into_iter());
    assert!(full && line.contains("have to stay free"), "{line}");
    assert!(!room_line([&found(&[u64::MAX], &[], None)].into_iter()).1);
}

#[test]
fn the_picked_games_are_added_up_as_far_as_known() {
    let line = |sizes: &[Option<u64>]| picked_line(sizes.iter().copied());
    assert!(line(&[]).starts_with("Tick the games"));
    assert_eq!(line(&[None]), "Picked: size not known yet");
    assert!(line(&[Some(5 << 20), Some(3 << 20)]).starts_with("Picked: about 8"));
    assert!(line(&[Some(5 << 20), None]).starts_with("Picked: more than 5"));
    assert!(line(&[Some(u64::MAX), Some(9)]).starts_with("Picked: about"), "a made-up size");
}

#[test]
fn a_windows_game_says_what_it_needs() {
    let mut f = found(&[], &[], None);
    (f.pc, f.windows) = (true, true);
    let file = |path: &str| Entry { path: path.into(), what: What::File { size: 1, time: 0, program: false } };
    f.listed.entries = vec![file("Q/a.pak"), file("Q/tools/Setup.EXE"), file("Q/q.exe")];
    f.listed.main = "Q/q.exe".into();
    let programs = programs_line(&f, "Desktop").unwrap();
    assert!(programs.starts_with("Has 2 programs from Desktop: q.exe, Setup.EXE."), "{programs}");
    let said = stays_lines(&f, "Desktop");
    assert!(said.len() == 1 && said[0].1 && said[0].0.starts_with("It may not start here"));
    assert_eq!(needs_line(&f), None);
    f.needs = Some("Needs Proton".into());
    assert!(needs_line(&f).unwrap().ends_with("gets into your library once you have one."));
}

#[test]
fn what_stays_of_a_pc_game_and_its_programs_are_named() {
    use crate::sharing::copy::give::Kept;
    let mut f = found(&[], &[], None);
    f.pc = true;
    f.into = "/home/me/Games".into();
    let file = |path: &str, program| Entry { path: path.into(), what: What::File { size: 1 << 20, time: 0, program } };
    f.listed.entries = vec![file("Quest/a.pak", false), file("Quest/tool", true), file("Quest/bin/quest", true)];
    f.listed.main = "Quest/bin/quest".into();
    assert!(found_line(&f, "/home/me".as_ref()).ends_with("into ~/Games/Quest"));
    assert!(stays_lines(&f, "Desktop").is_empty());
    let line = programs_line(&f, "Desktop").unwrap();
    assert!(line.starts_with("Has 2 programs from Desktop: quest, tool. They can do anything you can."), "{line}");
    let kept = |path: &str, why| Kept { path: format!("Quest/{path}"), why };
    f.listed.kept = vec![kept("saves/1.sav", Why::Save), kept("net.ini", Why::Login), kept("fw.bin", Why::Private)];
    f.listed.maybe_saves = vec!["Quest/user.dat".into()];
    (f.listed.unnamed, f.listed.options) = (3, true);
    let lines = stays_lines(&f, "Desktop");
    let warns: Vec<bool> = lines.iter().map(|l| l.1).collect();
    assert_eq!(warns, [true, true, false, false, true, false]);
    let all: Vec<&str> = lines.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(all[0], "Stays on Desktop, as it may hold a login: net.ini.");
    assert!(all[1].contains("fw.bin") && all[1].ends_with("The game may not start without it."), "{}", all[1]);
    assert_eq!(all[2], "Its saves stay on Desktop: saves/1.sav.");
    assert_eq!(all[3], "Comes along, but may be a save: user.dat.");
    assert!(all[4].starts_with("3 more files") && all[5].contains("options on Desktop"));
    assert_eq!(needs_line(&f), None);
    f.needs = Some("It is made for another kind of processor (riscv64)".into());
    assert!(needs_line(&f).unwrap().ends_with("but it probably won't start here."));
}
