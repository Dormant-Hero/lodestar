use super::*;
use crate::config::{EmulationConfig, ProfileEntry};
use crate::emulation::detect::{Emulator, InstallKind};
use crate::emulation::registry::{self, Registry};
use crate::model::{ActionKind, GameAction, LaunchSpec, TrackingMode};
use crate::test_support::write_file;

fn rpcs3() -> Emulator {
    Emulator {
        id: "rpcs3".into(),
        def: "rpcs3".into(),
        name: "RPCS3".into(),
        kind: InstallKind::Binary { path: "/apps/rpcs3/rpcs3".into() },
        how: String::new(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: true,
        blocked: false,
        missing: false,
        problem: None,
        replaces: vec![],
        launcher: None,
    }
}

/// RPCS3 with its Default profile and a tester's "SaveMGO": a forked RPCS3 of its own.
fn registry() -> Registry {
    let mut config = EmulationConfig::detect_nothing();
    config.fullscreen = false;
    config.profiles.insert(
        "rpcs3/savemgo".into(),
        ProfileEntry {
            name: "SaveMGO".into(),
            emulator: "rpcs3".into(),
            platforms: vec!["sony_playstation3".into()],
            args: "--no-gui {rom}".into(),
            program: "/apps/rpcs3-savemgo/rpcs3".into(),
            tracking: TrackingMode::Folder,
            ..Default::default()
        },
    );
    Registry { emulators: vec![rpcs3()], config, home: "/home/u".into() }
}

/// Metal Gear Solid 4 as a PS3 folder game, with Metal Gear Online inside it.
fn mgs4(dir: &Path) -> Game {
    let game = dir.join("MGS4");
    write_file(&game.join("PS3_GAME/USRDIR/EBOOT.BIN"), b"x");
    write_file(&game.join("o/MGO2.SELF"), b"x");
    let mut g = Game::blank("Metal Gear Solid 4");
    g.install_dir = Some(game.clone());
    g.emu = Some(EmuRef { platform: "sony_playstation3".into(), rom: game, ..Default::default() });
    g
}

fn with_mgo(mut g: Game) -> Game {
    g.edits.roms = vec![
        GameRom { name: "Metal Gear Solid 4".into(), path: SCANNED.into() },
        GameRom { name: "Metal Gear Online".into(), path: "{InstallDir}/o/MGO2.SELF".into() },
    ];
    g
}

fn argv(spec: LaunchSpec) -> (String, Vec<String>, Option<PathBuf>) {
    match spec {
        LaunchSpec::Command { program, args, cwd, .. } => (program, args, cwd),
        other => panic!("{other:?}"),
    }
}

fn emu_action(name: &str) -> GameAction {
    GameAction { name: name.into(), kind: ActionKind::Emulator, play: true, ..Default::default() }
}

#[test]
fn an_existing_game_has_its_scanned_rom_and_nothing_to_store() {
    let mut g = Game::blank("Pokémon Blue");
    g.install_dir = Some("/roms/gb".into());
    let base = EmuRef {
        platform: "nintendo_gameboy".into(),
        rom: "/roms/gb/Pokemon Blue (USA).gb".into(),
        ..Default::default()
    };
    g.emu = Some(base.clone());
    let l = list(&g);
    assert_eq!(l.len(), 1);
    assert_eq!((l[0].name.as_str(), l[0].key.as_str()), ("Pokémon Blue", SCANNED));
    assert_eq!(rom_ref(&g, &base, None).unwrap(), base);
    assert!(to_store(&effective(&g)).is_empty(), "existing libraries keep empty edits");
    assert!(entries(None, &g).is_empty(), "one way to play: no chooser");
    // Old edits (before ROM lists) still load, and a game with no ROM list saves none.
    let old: crate::model::UserEdits =
        serde_json::from_str(r#"{"emulator":"mgba","actions":[{"name":"Play","play":true}]}"#).unwrap();
    assert!(old.roms.is_empty() && old.play_default.is_none() && old.actions[0].rom.is_none());
    let json = serde_json::to_string(&old).unwrap();
    assert!(!json.contains("roms") && !json.contains("choose_profile") && !json.contains("play_default"), "{json}");
    // Not emulated: no ROMs at all.
    assert!(list(&Game::blank("x")).is_empty());
}

#[test]
fn paths_inside_the_game_folder_are_stored_relative() {
    let dir = Path::new("/roms/ps3/MGS4");
    assert_eq!(stored(&dir.join("o/MGO2.SELF"), Some(dir)), "{InstallDir}/o/MGO2.SELF");
    assert_eq!(expand("{InstallDir}/o/MGO2.SELF", Some(dir)), dir.join("o/MGO2.SELF"));
    assert_eq!(stored(Path::new("/other/x.gb"), Some(dir)), "/other/x.gb");
    assert_eq!(expand("/other/x.gb", Some(dir)), PathBuf::from("/other/x.gb"));
    // The game moved (another drive): {InstallDir} follows it.
    assert_eq!(
        expand("{InstallDir}/o/MGO2.SELF", Some(Path::new("/mnt/b/MGS4"))),
        PathBuf::from("/mnt/b/MGS4/o/MGO2.SELF")
    );
    assert_eq!(file_label(Path::new("/roms/gb/Pokemon Azul (Spain).gb")), "Pokémon Azul");
    assert_eq!(file_label(Path::new("/roms/ps3/MGS4/PS3_GAME/USRDIR/EBOOT.BIN")), "MGS4");
}

#[test]
fn several_roms_without_play_actions_give_one_choice_each() {
    let t = tempfile::tempdir().unwrap();
    let g = with_mgo(mgs4(t.path()));
    let e = entries(None, &g);
    let labels: Vec<&str> = e.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Metal Gear Solid 4", "Metal Gear Online"]);
    // Picking the second: it goes first in (a copy of) the game, so Play builds its command.
    let mut picked = g.clone();
    apply(&mut picked, &e[1].choice);
    let reg = registry();
    let base = g.emu.clone().unwrap();
    let (prog, args, _) = argv(registry::spec_with(&reg, &picked, &base, None).unwrap());
    assert_eq!(prog, "/apps/rpcs3/rpcs3");
    assert_eq!(args.last().unwrap(), &t.path().join("MGS4/o/MGO2.SELF").display().to_string());
    // Unchanged game: the default ROM (the folder's EBOOT.BIN).
    let (_, args, _) = argv(registry::spec_with(&reg, &g, &base, None).unwrap());
    assert!(args.last().unwrap().ends_with("PS3_GAME/USRDIR/EBOOT.BIN"), "{args:?}");
}

#[test]
fn a_deleted_extra_rom_is_no_longer_offered() {
    let t = tempfile::tempdir().unwrap();
    let g = with_mgo(mgs4(t.path()));
    assert_eq!(entries(None, &g).len(), 2);
    // The second copy's file is deleted: Play has one way again (no list), the stored ROM
    // list keeps it (an unplugged drive brings it back).
    std::fs::remove_file(t.path().join("MGS4/o/MGO2.SELF")).unwrap();
    assert!(entries(None, &g).is_empty(), "nothing to choose between");
    assert_eq!(playable(&g).len(), 1);
    assert_eq!(list(&g).len(), 2, "still stored");
}

#[test]
fn choose_profile_times_choose_rom_and_pinned_roms() {
    let t = tempfile::tempdir().unwrap();
    let reg = registry();
    // Playnite's way: one action, "Choose on startup" for profile and ROM → 4 choices.
    let mut g = with_mgo(mgs4(t.path()));
    g.edits.actions = vec![GameAction { choose_profile: true, choose_rom: true, ..emu_action("Play") }];
    let labels: Vec<String> = entries(Some(&reg), &g).into_iter().map(|e| e.label).collect();
    assert_eq!(
        labels,
        [
            "Play: Default · Metal Gear Solid 4",
            "Play: Default · Metal Gear Online",
            "Play: SaveMGO · Metal Gear Solid 4",
            "Play: SaveMGO · Metal Gear Online"
        ]
    );
    // A tester's setup: each action pins its ROM and profile → just the two.
    g.edits.actions = vec![
        GameAction {
            emulator: Some("rpcs3".into()),
            profile: Some("default".into()),
            ..emu_action("Metal Gear Solid 4")
        },
        GameAction {
            emulator: Some("rpcs3".into()),
            profile: Some("savemgo".into()),
            rom: Some("{InstallDir}/o/MGO2.SELF".into()),
            ..emu_action("Metal Gear Online")
        },
    ];
    let e = entries(Some(&reg), &g);
    assert_eq!(e.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Metal Gear Solid 4", "Metal Gear Online"]);
    // The second runs the fork from its own folder, with MGO2.SELF.
    let mut picked = g.clone();
    apply(&mut picked, &e[1].choice);
    let a = picked.play_action().unwrap().clone();
    assert_eq!(a.name, "Metal Gear Online");
    assert!(picked.edits.actions.iter().filter(|a| a.play).count() == 1);
    let (prog, args, cwd) = argv(registry::action_spec(&reg, &picked, &a, None).unwrap());
    assert_eq!(prog, "/apps/rpcs3-savemgo/rpcs3");
    assert_eq!(args, ["--no-gui".to_string(), t.path().join("MGS4/o/MGO2.SELF").display().to_string()]);
    assert_eq!(cwd, Some(PathBuf::from("/apps/rpcs3-savemgo")));
    // Its profile says how to follow it: any process in the fork's folder.
    assert_eq!(
        registry::profile_tracking(&reg, &picked, Some(&a)),
        Some((TrackingMode::Folder, Some(PathBuf::from("/apps/rpcs3-savemgo"))))
    );
    // The first: the stock RPCS3 with the game folder's EBOOT.BIN, followed the usual way.
    let first = g.edits.actions[0].clone();
    let (prog, args, cwd) = argv(registry::action_spec(&reg, &g, &first, None).unwrap());
    assert_eq!(
        (prog.as_str(), cwd.as_deref()),
        ("/apps/rpcs3/rpcs3", Some(std::path::Path::new("/apps/rpcs3"))),
        "starts in its own folder"
    );
    assert!(args.last().unwrap().ends_with("EBOOT.BIN"));
    assert_eq!(registry::profile_tracking(&reg, &g, Some(&first)), None);
    // A removed ROM: says so instead of starting another one.
    let mut gone = g.clone();
    gone.edits.roms.truncate(1);
    let err = registry::action_spec(&reg, &gone, &g.edits.actions[1], None).unwrap_err();
    assert!(err.contains("ROM list"), "{err}");
}

#[test]
fn choose_when_playing_offers_only_the_profiles_that_start_the_game() {
    let t = tempfile::tempdir().unwrap();
    let vita3k = Emulator {
        id: "vita3k".into(),
        def: "vita3k".into(),
        name: "Vita3K".into(),
        kind: InstallKind::Binary { path: "/usr/bin/Vita3K".into() },
        ..rpcs3()
    };
    let reg = Registry { emulators: vec![vita3k], config: EmulationConfig::detect_nothing(), home: t.path().into() };
    let game = |rom: PathBuf| {
        let mut g = Game::blank("Amagami");
        g.emu =
            Some(EmuRef { platform: "sony_vita".into(), rom, serial: Some("PCSG00291".into()), ..Default::default() });
        g.edits.actions = vec![GameAction { choose_profile: true, ..emu_action("Play") }];
        g
    };
    let profiles = |g: &Game| -> Vec<String> {
        let rom = &g.emu.as_ref().unwrap().rom;
        action_profiles(&reg, g, &g.edits.actions[0], rom).into_iter().map(|p| p.1).collect()
    };
    // Installed into Vita3K: only "Installed game" starts it, so Play just starts it.
    let installed = t.path().join(".local/share/Vita3K/Vita3K/ux0/app/PCSG00291");
    write_file(&installed.join("eboot.bin"), b"SCE");
    write_file(&installed.join("sce_sys/param.sfo"), b"PSF");
    let g = game(installed.clone());
    assert_eq!(profiles(&g), ["installed"]);
    assert!(entries(Some(&reg), &g).is_empty(), "nothing to choose between");
    // A .vpk: only Default opens it.
    let vpk = t.path().join("Vita/Amagami.vpk");
    write_file(&vpk, b"PK");
    assert_eq!(profiles(&game(vpk.clone())), ["default"]);
    // Both, choosing the profile and the ROM: each ROM line offers what starts that ROM.
    let mut both = game(vpk);
    both.edits.roms = vec![
        GameRom { name: "Package".into(), path: String::new() },
        GameRom { name: "Installed copy".into(), path: installed.to_string_lossy().into_owned() },
    ];
    both.edits.actions[0].choose_rom = true;
    let labels = |g: &Game| entries(Some(&reg), g).into_iter().map(|e| e.label).collect::<Vec<_>>();
    assert_eq!(labels(&both), ["Play: Default · Package", "Play: Installed game · Installed copy"]);
    // Set to the installed copy, choosing only the profile: nothing left to choose.
    both.edits.actions[0].choose_rom = false;
    both.edits.actions[0].rom = Some(installed.to_string_lossy().into_owned());
    assert_eq!(profiles(&both), ["default"], "the default ROM is the package");
    assert!(entries(Some(&reg), &both).is_empty(), "{:?}", labels(&both));
}

#[test]
fn several_play_actions_and_the_remembered_one() {
    let mut g = Game::blank("Portal");
    g.edits.actions = vec![
        GameAction { name: "Play".into(), path: "/games/portal".into(), play: true, ..Default::default() },
        GameAction {
            name: "Play (Vulkan)".into(),
            path: "/games/portal".into(),
            args: "-vulkan".into(),
            play: true,
            ..Default::default()
        },
        GameAction { name: "Settings".into(), path: "/games/cfg".into(), ..Default::default() },
    ];
    let e = entries(None, &g);
    assert_eq!(e.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Play", "Play (Vulkan)"]);
    assert_eq!(remembered(&g, &e), None);
    g.edits.play_default = Some(e[1].choice.clone());
    assert_eq!(remembered(&g, &e), Some(e[1].choice.clone()));
    let mut picked = g.clone();
    apply(&mut picked, &e[1].choice);
    assert_eq!(picked.play_action().unwrap().name, "Play (Vulkan)");
    assert!(!picked.edits.actions[2].play, "other actions stay as they were");
    // Renamed since: the remembered line no longer applies (Play asks again).
    g.edits.actions[1].name = "Vulkan".into();
    assert_eq!(remembered(&g, &entries(None, &g)), None);
    // One Play action: fast, no chooser.
    g.edits.actions[1].play = false;
    assert!(entries(None, &g).is_empty());
}

#[test]
fn reordering_makes_another_rom_the_default() {
    let t = tempfile::tempdir().unwrap();
    let mut g = with_mgo(mgs4(t.path()));
    g.edits.roms.swap(0, 1);
    let base = g.emu.clone().unwrap();
    assert!(default_ref(&g, &base).rom.ends_with("o/MGO2.SELF"));
    assert_eq!(list(&g)[1].key, SCANNED, "the scanned ROM keeps following rescans");
    // A rescan moved the game: the scanned ROM follows, the added one too ({InstallDir}).
    let moved = t.path().join("moved/MGS4");
    g.install_dir = Some(moved.clone());
    g.emu.as_mut().unwrap().rom = moved.clone();
    let l = list(&g);
    assert_eq!(l[0].path, moved.join("o/MGO2.SELF"));
    assert_eq!(l[1].path, moved);
}

/// Discs kept in folders named "CD1" / "CD2" say which disc they are, as files named so do.
#[test]
fn discs_in_folders_of_their_own_are_tagged_by_the_folder() {
    let dir = Path::new("/roms/psx/Parasite Eve (USA)");
    let file = |d: u32, ext: &str| dir.join(format!("CD{d}/Parasite Eve.{ext}"));
    let e = EmuRef {
        platform: "sony_playstation".into(),
        rom: file(1, "cue"),
        files: vec![file(1, "bin"), file(2, "cue"), file(2, "bin")],
        ..Default::default()
    };
    assert_eq!(file_role(&e, &file(1, "cue")), Some(FileRole::Disc(1)));
    assert_eq!(file_role(&e, &file(2, "bin")), Some(FileRole::Disc(2)));
}

#[test]
fn discs_an_emulator_cannot_swap_itself_are_chosen_when_playing() {
    use crate::emulation::registry::tests::{emu, reg_of};
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("ps2");
    let disc = |n: u32| dir.join(format!("Xenosaga Episode II (USA) (Disc {n}).iso"));
    write_file(&disc(1), b"one");
    write_file(&disc(2), b"two");
    let mut g = Game::blank("Xenosaga Episode II");
    g.install_dir = Some(dir.clone());
    g.emu =
        Some(EmuRef { platform: "sony_playstation2".into(), rom: disc(1), files: vec![disc(2)], ..Default::default() });
    let base = g.emu.clone().unwrap();
    let pcsx2 = reg_of(vec![emu("pcsx2", "pcsx2", InstallKind::Binary { path: "/usr/bin/pcsx2-qt".into() })]);
    let e = entries(Some(&pcsx2), &g);
    let labels: Vec<&str> = e.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["Disc 1", "Disc 2"]);
    assert!(is_disc_choice(&e));
    let started = |g: &Game| argv(registry::spec_with(&pcsx2, g, &base, None).unwrap()).1.last().cloned().unwrap();
    assert_eq!(started(&g), disc(1).to_string_lossy(), "Play without asking: disc 1");
    let mut picked = g.clone();
    apply(&mut picked, &e[1].choice);
    assert_eq!(started(&picked), disc(2).to_string_lossy());
    // The disc the user keeps in Edit → Installation starts without asking.
    g.edits.start_file = Some(stored(&disc(2), g.install_dir.as_deref()));
    assert!(entries(Some(&pcsx2), &g).is_empty());

    // An emulator that changes discs itself from a playlist: nothing to ask.
    let mut ps1 = Game::blank("Final Fantasy VII");
    let cue = |n: u32| t.path().join(format!("ps1/Final Fantasy VII (USA) (Disc {n}).cue"));
    ps1.emu =
        Some(EmuRef { platform: "sony_playstation".into(), rom: cue(1), files: vec![cue(2)], ..Default::default() });
    let duck =
        reg_of(vec![emu("duckstation", "duckstation", InstallKind::Binary { path: "/usr/bin/duckstation-qt".into() })]);
    assert!(entries(Some(&duck), &ps1).is_empty());
}
