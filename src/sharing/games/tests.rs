use super::*;
use crate::model::{EmuRef, LaunchSpec};
use std::path::PathBuf;

fn game(id: GameId, source: Source, source_id: &str, name: &str) -> Game {
    Game { id, source, source_id: source_id.into(), installed: true, ..Game::blank(name) }
}

fn windows(g: Game) -> Game {
    Game { platform: Some("windows".into()), ..g }
}

fn linux(g: Game) -> Game {
    Game { platform: Some("linux".into()), ..g }
}

fn rom(id: GameId, name: &str, console: &str, crc: Option<&str>, serial: Option<&str>) -> Game {
    let emu = EmuRef {
        platform: console.into(),
        folder: format!("folder-{id}"),
        rom: PathBuf::from(format!("/roms-of-{id}/{name}.iso")),
        emulator: "retroarch-flatpak".into(),
        crc: crc.map(Into::into),
        serial: serial.map(Into::into),
        ..EmuRef::default()
    };
    Game { emu: Some(emu), ..game(id, Source::Emulator, &format!("folder-{id}/{name}.iso"), name) }
}

fn told(games: &[Game]) -> Vec<Told> {
    games.iter().filter_map(tell).collect()
}

/// What the one game here is there; the other PC has to come to the same answer.
fn one(here: &Game, there: &Game) -> Option<Match> {
    let (a, b) = (told(std::slice::from_ref(here)), told(std::slice::from_ref(there)));
    let back = matches(&b, &a).remove(&there.id);
    let turned = |m: Match| match m {
        Match::Same(_) => Match::Same(there.id),
        Match::OtherVersion(_) => Match::OtherVersion(there.id),
        Match::Ask(_) => Match::Ask(vec![there.id]),
    };
    let found = matches(&a, &b).remove(&here.id);
    assert_eq!(found, back.map(turned), "both PCs say the same");
    found
}

#[test]
fn how_a_launcher_is_installed_makes_no_difference() {
    let start = |program: &str, args: &[&str]| {
        Some(LaunchSpec::Command {
            program: program.into(),
            args: args.iter().map(ToString::to_string).collect(),
            cwd: None,
            env: vec![],
        })
    };
    for (source, id) in [(Source::Gog, "1207658924"), (Source::Epic, "Min"), (Source::Lutris, "12")] {
        let flatpak = Game {
            install_dir: Some("/home/a/Games/Heroic/Game".into()),
            launch: start("flatpak", &["run", "com.heroicgameslauncher.hgl"]),
            ..windows(game(1, source, id, "Some Game"))
        };
        // (Lutris counts its games on each PC by itself.)
        let id = if source == Source::Lutris { "40" } else { id };
        let appimage = Game {
            install_dir: Some("/mnt/games/Game".into()),
            launch: start("/home/b/Applications/Heroic.AppImage", &[]),
            ..windows(game(2, source, id, "Some Game"))
        };
        assert_eq!(one(&flatpak, &appimage), Some(Match::Same(2)), "{source:?}");
        let said = serde_json::to_string(&told(&[flatpak, appimage])).unwrap().to_lowercase();
        for word in ["flatpak", "appimage", "/", "home"] {
            assert!(!said.contains(word), "{word} in {said}");
        }
    }
    let (here, there) =
        (rom(1, "Ico", "sony_playstation2", None, None), rom(2, "Ico", "sony_playstation2", None, None));
    assert_eq!(one(&here, &there), Some(Match::Same(2)));
    let said = serde_json::to_string(&told(&[here])).unwrap();
    assert!(!said.contains("retroarch") && !said.contains("folder") && !said.contains(".iso"), "{said}");
}

#[test]
fn the_linux_and_the_windows_version_are_not_one_game() {
    let g = |id| game(id, Source::Gog, "77", "Some Game");
    assert_eq!(one(&linux(g(1)), &windows(g(2))), Some(Match::OtherVersion(2)));
    assert_eq!(one(&linux(g(1)), &linux(g(2))), Some(Match::Same(2)));
    // One doesn't know: asked. Not installed there yet: there is no version to differ.
    assert_eq!(one(&linux(g(1)), &g(2)), Some(Match::Ask(vec![2])));
    assert_eq!(one(&linux(g(1)), &Game { installed: false, ..windows(g(2)) }), Some(Match::Same(2)));
}

#[test]
fn the_stores_number_decides_not_the_name() {
    let g = |id, source, n: &str, name: &str| game(id, source, n, name);
    assert_eq!(
        one(&g(1, Source::Steam, "620", "Portal 2"), &g(2, Source::Steam, "620", "Portal II")),
        Some(Match::Same(2))
    );
    assert_eq!(one(&g(1, Source::Steam, "2280", "Doom"), &g(2, Source::Steam, "379720", "Doom")), None);
    // The same number in another store, the same name in another store.
    assert_eq!(one(&g(1, Source::Steam, "620", "Portal 2"), &g(2, Source::Gog, "620", "Portal 2")), None);
    // A second copy here, in another prefix.
    assert_eq!(
        one(&g(1, Source::Ubisoft, "635@ab12", "Siege"), &g(2, Source::Ubisoft, "635", "Siege")),
        Some(Match::Same(2))
    );
    // EA's two numbers.
    assert_eq!(
        one(&g(1, Source::Ea, "71", "Mirror's Edge"), &g(2, Source::Ea, "OFB:1", "Mirror's Edge")),
        Some(Match::Ask(vec![2]))
    );
}

#[test]
fn numbers_of_one_pc_are_not_told_as_a_stores() {
    // Non-Steam games: Steam makes the number from the path. Two games can't be one for it.
    let (a, b) = (game(1, Source::Steam, "shortcut:9", "Celeste"), game(2, Source::Steam, "shortcut:9", "Tunic"));
    assert_eq!(told(std::slice::from_ref(&a))[0].store_id, None);
    assert_eq!(one(&a, &b), None);
    let (a, b) = (game(1, Source::Lutris, "12", "Celeste"), game(2, Source::Lutris, "12", "Tunic"));
    assert_eq!(one(&a, &b), None);
}

#[test]
fn the_same_game_through_another_launcher_is_asked_about() {
    let (a, b) = (game(1, Source::Gog, "77", "Some Game"), game(2, Source::Lutris, "12", "Some Game"));
    assert_eq!(one(&a, &b), Some(Match::Ask(vec![2])));
    assert_eq!(one(&game(1, Source::Manual, "x", "Some Game"), &b), Some(Match::Ask(vec![2])));
    // Instances named by the game's version.
    let (a, b) = (game(1, Source::Minecraft, "prism:1.21", "1.21"), game(2, Source::Minecraft, "prism:1.21", "1.21"));
    assert_eq!(one(&a, &b), Some(Match::Ask(vec![2])));
}

#[test]
fn emulated_games_go_by_console_and_checksum() {
    let n64 = "nintendo_64";
    let g = |id, name, console, crc| rom(id, name, console, crc, None);
    assert_eq!(one(&g(1, "Zelda", n64, Some("aa")), &g(2, "Ocarina", n64, Some("aa"))), Some(Match::Same(2)));
    assert_eq!(one(&g(1, "Zelda", n64, Some("aa")), &g(2, "Zelda", n64, Some("bb"))), Some(Match::Ask(vec![2])));
    assert_eq!(one(&g(1, "Zelda", n64, Some("aa")), &g(2, "Mario", n64, Some("bb"))), None);
    assert_eq!(one(&g(1, "Tetris", n64, None), &g(2, "Tetris", "nintendo_nes", None)), None);
    // Its PC version, too, is another game.
    assert_eq!(one(&g(1, "Tetris", n64, None), &game(2, Source::Steam, "5", "Tetris")), None);
    let ps2 = |id, serial| rom(id, "Ico", "sony_playstation2", None, serial);
    assert_eq!(one(&ps2(1, Some("SLUS-1")), &ps2(2, Some("SLUS-1"))), Some(Match::Same(2)));
    assert_eq!(one(&ps2(1, Some("SLUS-1")), &ps2(2, Some("SCES-2"))), None);
}

#[test]
fn two_that_could_be_it_are_asked_about() {
    let copy = |id, n: &str| game(id, Source::Lutris, n, "Some Game");
    let (here, there) = (told(&[copy(1, "1")]), told(&[copy(7, "1"), copy(8, "2")]));
    assert_eq!(matches(&here, &there)[&1], Match::Ask(vec![7, 8]));
    // Two here for one there: neither takes it by itself.
    let found = matches(&there, &here);
    assert_eq!((&found[&7], &found[&8]), (&Match::Ask(vec![1]), &Match::Ask(vec![1])));
}

#[test]
fn a_game_that_has_its_match_is_not_offered_to_another() {
    let here = told(&[game(1, Source::Gog, "77", "Some Game"), game(2, Source::Lutris, "3", "Some Game")]);
    let there = told(&[game(9, Source::Gog, "77", "Some Game")]);
    let found = matches(&here, &there);
    assert_eq!(found[&1], Match::Same(9));
    assert_eq!(found.get(&2), None);
}

#[test]
fn games_that_run_elsewhere_and_nameless_ones_are_left_out() {
    assert_eq!(tell(&game(1, Source::Moonlight, "h:1", "Desktop")), None);
    assert_eq!(tell(&game(1, Source::Romm, "4", "Zelda")), None);
    assert_eq!(one(&game(1, Source::Manual, "a", "???"), &game(2, Source::Manual, "b", "!!!")), None);
    // A number told twice counts once.
    let twice = told(&[game(5, Source::Gog, "77", "A"), game(5, Source::Gog, "78", "B")]);
    let here = told(&[game(1, Source::Gog, "77", "A"), game(2, Source::Gog, "78", "B")]);
    assert_eq!(matches(&here, &twice), HashMap::from([(1, Match::Same(5))]));
}
