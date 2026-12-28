use super::*;
use crate::emulation::detect::InstallKind;
use crate::model::EmuRef;
use std::fs;

fn write(p: &Path, content: &[u8]) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
    p.to_path_buf()
}

fn flatpak(def: &str, app: &str) -> Emulator {
    Emulator {
        id: def.into(),
        def: def.into(),
        name: def.into(),
        kind: InstallKind::Flatpak { app_id: app.into() },
        how: String::new(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: true,
        blocked: false,
        missing: false,
        replaces: vec![],
        problem: None,
        launcher: None,
    }
}

/// A library of one made-up game, `Quest` (a cue sheet with two tracks), and one that is a folder.
fn game(home: &Path) -> EmuGame {
    let roms = home.join("roms");
    let quest = EmuRef {
        platform: "sega_saturn".into(),
        rom: write(&roms.join("saturn/Quest.cue"), b"cue"),
        files: vec![
            write(&roms.join("saturn/Quest (Track 1).bin"), b"one"),
            write(&roms.join("saturn/Quest.srm"), b"2"),
        ],
        ..Default::default()
    };
    write(&roms.join("wiiu/Folder Game/code/game.rpx"), b"rpx");
    let folder = EmuRef { platform: "nintendo_wiiu".into(), rom: roms.join("wiiu/Folder Game"), ..Default::default() };
    let mut games = [quest, folder].map(|e| Game { emu: Some(e), ..Game::blank("Quest") });
    // One the player added to the game.
    let added = write(&roms.join("saturn/Quest (Demo).sav"), b"demo");
    games[0]
        .edits
        .roms
        .push(crate::model::GameRom { path: added.to_string_lossy().into_owned(), ..Default::default() });
    let emulators = vec![
        flatpak("dolphin", "org.DolphinEmu.dolphin-emu"),
        flatpak("eden", "dev.eden_emu.eden"),
        flatpak("rpcs3", "net.rpcs3.RPCS3"),
        flatpak("pcsx2", "net.pcsx2.PCSX2"),
    ];
    EmuGame {
        game: Arc::new(games[0].clone()),
        reg: Some(Arc::new(Registry { emulators, config: Default::default(), home: home.to_path_buf() })),
        roms: Some(Arc::new(Roms::of(&games))),
        alike: vec![],
    }
}

#[test]
fn a_games_own_files_are_refused_whatever_they_are_named() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    let roms = t.path().join("roms/saturn");
    for f in ["Quest.cue", "Quest (Track 1).bin", "Quest.srm", "Quest (Demo).sav"] {
        assert_eq!(g.refuses(&roms.join(f)), Some(Refused::GameFile), "{f}");
    }
    // In another case (a restore finds a file whatever its case), and one that isn't there.
    assert_eq!(g.refuses(&roms.join("QUEST.SRM")), Some(Refused::GameFile));
    fs::remove_file(roms.join("Quest.srm")).unwrap();
    assert_eq!(g.refuses(&roms.join("Quest.srm")), Some(Refused::GameFile));
    // Anything in a game that is a folder.
    assert_eq!(g.refuses(&t.path().join("roms/wiiu/Folder Game/code/x.srm")), Some(Refused::GameFile));
    // Through a link to the folder, and under another name for the same file.
    std::os::unix::fs::symlink(&roms, t.path().join("linked")).unwrap();
    assert_eq!(g.refuses(&t.path().join("linked/Quest.cue")), Some(Refused::GameFile));
    let hard = t.path().join("saves/Quest.srm");
    fs::create_dir_all(hard.parent().unwrap()).unwrap();
    fs::hard_link(roms.join("Quest.cue"), &hard).unwrap();
    assert_eq!(g.refuses(&hard), Some(Refused::GameFile));
    // A save of the same name elsewhere, or beside the ROM, is a save.
    fs::remove_file(&hard).unwrap();
    write(&hard, b"save");
    assert_eq!(g.refuses(&hard), None);
    assert_eq!(g.refuses(&write(&roms.join("Quest.bkr"), b"save")), None);
    // A ROM the library doesn't have, by its ending; `.sav` and `.srm` are saves' too.
    for f in ["Copy.gba", "Copy.SFC", "Copy.zip", "Copy.chd"] {
        assert_eq!(g.refuses(&t.path().join("saves").join(f)), Some(Refused::GameFile), "{f}");
    }
    assert_eq!(g.refuses(&t.path().join("saves/Copy.sav")), None);
}

/// A Dreamcast game's own memory card ends in `.bin` as disc images do. Nothing else that does is let through.
#[test]
fn a_dreamcast_games_own_card_is_a_save() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    let saves = t.path().join("saves");
    assert_eq!(g.refuses(&write(&saves.join("T_12345M_vmu_save_A1.bin"), b"save")), None);
    for f in
        ["vmu_save_A1.bin", "_vmu_save_A1.bin", "T_12345M_vmu_save_A1.bin.bin", "T_12345M_vmu_save_A1.iso", "Copy.bin"]
    {
        assert_eq!(g.refuses(&write(&saves.join(f), b"x")), Some(Refused::GameFile), "{f}");
    }
    // One of the library's games is no save whatever it is called.
    let own = saves.join("T_54321M_vmu_save_A1.bin");
    fs::hard_link(t.path().join("roms/saturn/Quest.cue"), &own).unwrap();
    assert_eq!(g.refuses(&own), Some(Refused::GameFile));
}

#[test]
fn keys_and_settings_are_refused_by_name_alone() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    // None of them is there, so nothing was opened to tell.
    for f in ["prod.keys", "TITLE.KEYS", "keys.txt", "Game.rap", "boot9.bin", "retroarch.cfg", "secrets.ini"] {
        assert_eq!(g.refuses(&t.path().join("saves").join(f)), Some(Refused::Private), "{f}");
    }
}

#[test]
fn bios_files_are_refused_by_name_and_by_content() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    let saves = t.path().join("saves");
    assert_eq!(g.refuses(&saves.join("SCPH5501.bin")), Some(Refused::Bios));
    // A PS2 BIOS named like a save: told by what is in it. (Its list of files, at 1024, puts
    // ROMVER where the files start.)
    let mut dump = vec![0u8; 4 * 1024 * 1024];
    dump[..14].copy_from_slice(b"0230AC20080220");
    for (i, name) in ["RESET", "ROMDIR", "ROMVER"].iter().enumerate() {
        dump[1024 + i * 16..][..name.len()].copy_from_slice(name.as_bytes());
    }
    assert_eq!(bios::ps2_romver(&dump).as_deref(), Some("0230AC20080220"), "the made-up dump is one");
    assert_eq!(g.refuses(&write(&saves.join("Quest.srm"), &dump)), Some(Refused::Bios));
}

#[test]
fn firmware_and_key_folders_are_closed_and_a_save_folder_beside_them_isnt() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    let app = t.path().join(".var/app");
    for f in [
        "dev.eden_emu.eden/data/eden/keys/Quest.srm",
        "dev.eden_emu.eden/data/eden/nand/system/Contents/registered/a/Quest.srm",
        "net.rpcs3.RPCS3/config/rpcs3/dev_flash/vsh/Quest.srm",
        "net.pcsx2.PCSX2/config/PCSX2/bios/Quest.srm",
    ] {
        assert_eq!(g.refuses(&write(&app.join(f), b"x")), Some(Refused::SystemFolder), "{f}");
    }
    // Dolphin's BIOS folder is its whole folder: the saves there are saves.
    let dolphin = app.join("org.DolphinEmu.dolphin-emu/data/dolphin-emu/GC/USA/Card A/01-GAME-save.gci");
    assert_eq!(g.refuses(&write(&dolphin, b"x")), None);
    assert_eq!(g.refuses(&write(&app.join("dev.eden_emu.eden/data/eden/nand/user/save/0/a.sav"), b"x")), None);
}

#[test]
fn too_large_links_and_an_unknown_library_are_refused() {
    let t = tempfile::tempdir().unwrap();
    let mut e = game(t.path());
    let g = Guard::of(&e, &Saves::default());
    let save = write(&t.path().join("saves/Quest.srm"), b"save");
    assert_eq!(g.refuses(&save), None);
    let link = t.path().join("saves/Link.srm");
    std::os::unix::fs::symlink(&save, &link).unwrap();
    assert_eq!(g.refuses(&link), Some(Refused::NotPlain));
    let big = t.path().join("saves/Big.srm");
    fs::File::create(&big).unwrap().set_len(LARGEST + 1).unwrap();
    assert_eq!(g.refuses(&big), Some(Refused::TooLarge));
    e.roms = None;
    assert_eq!(Guard::of(&e, &Saves::default()).refuses(&save), Some(Refused::Unchecked));
}

/// ParaLLEl N64's save of a 64DD game holds the whole disk: larger than any other save.
#[test]
fn only_a_nintendo_64_save_may_be_as_large_as_a_64dd_disk() {
    const DISK_AND_SAVES: u64 = 0x0435_B0C0 + 0x800 + 4 * 0x8000 + 0x8000 + 0x2_0000;
    let t = tempfile::tempdir().unwrap();
    let mut e = game(t.path());
    let sized = |name: &str, size| {
        let p = write(&t.path().join("saves").join(name), b"");
        fs::File::create(&p).unwrap().set_len(size).unwrap();
        p
    };
    let root = RootRec { path: t.path().join("saves").to_string_lossy().into_owned(), ..Default::default() };
    let back = |g: &Guard, rel: &str, size| {
        g.allows_restore(std::slice::from_ref(&root), &[FileRec { rel: rel.into(), size, ..Default::default() }])
            .is_ok()
    };
    let srm = sized("Quest.srm", DISK_AND_SAVES);
    assert_eq!(Guard::of(&e, &Saves::default()).refuses(&srm), Some(Refused::TooLarge), "a Saturn game");
    assert!(!back(&Guard::of(&e, &Saves::default()), "New.srm", DISK_AND_SAVES));
    let mut n64 = (*e.game).clone();
    n64.emu.as_mut().unwrap().platform = "nintendo_64".into();
    e.game = Arc::new(n64);
    let g = Guard::of(&e, &Saves::default());
    assert_eq!(g.refuses(&srm), None);
    assert!(back(&g, "Quest.srm", DISK_AND_SAVES));
    assert_eq!(g.refuses(&sized("Quest.srm", LARGEST_N64 + 1)), Some(Refused::TooLarge));
    assert_eq!(g.refuses(&sized("Quest.sav", LARGEST + 1)), Some(Refused::TooLarge), "not a file of that core");
    assert!(!back(&g, "New.srm", LARGEST_N64 + 1) && !back(&g, "New.sav", LARGEST + 1));
}

#[test]
fn a_backup_that_would_write_over_a_game_or_key_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let g = Guard::of(&game(t.path()), &Saves::default());
    let root = |p: &str| RootRec { path: t.path().join(p).to_string_lossy().into_owned(), ..Default::default() };
    let file = |rel: &str, size| FileRec { rel: rel.into(), size, ..Default::default() };
    assert!(g.allows_restore(&[root("saves")], &[file("Quest.srm", 4)]).is_ok());
    for (dir, f) in [
        ("roms/saturn", file("Quest.cue", 4)),
        ("saves", file("prod.keys", 4)),
        ("saves", file("scph5501.bin", 4)),
        ("saves", file("Quest.srm", LARGEST + 1)),
    ] {
        let r = g.allows_restore(&[root(dir)], &[file("Other.srm", 4), f.clone()]);
        assert_eq!(r, Err(Error::NotAllowed(t.path().join(dir).join(&f.rel))));
    }
}

/// In a folder of its own a game names its files as it likes: only keys and licences are told by their names there.
#[test]
fn in_a_folder_of_the_games_own_only_keys_are_refused_by_name() {
    let t = tempfile::tempdir().unwrap();
    let e = game(t.path());
    let saves = t.path().join("saves");
    let set = SaveSet::new(saves.clone(), "{id}*", "TEST12345", "MadeUp").unwrap();
    let g = Guard::of(&e, &Saves { sets: vec![set], ..Default::default() });
    let names =
        ["save.bin", "a.iso", "disc.elf", "game.ini", "video.cfg", "x.token", "act.dat", "keys.txt", "scph5501.bin"];
    for f in names {
        assert_eq!(g.refuses(&write(&saves.join("TEST12345A").join(f), b"x")), None, "{f}");
        assert!(g.refuses(&write(&saves.join("OTHER").join(f), b"x")).is_some(), "{f}, a loose file");
    }
    for f in ["prod.keys", "title.keys", "a.rap", "b.EDAT", "c.rif", "idps"] {
        assert_eq!(g.refuses(&saves.join("TEST12345A/deep").join(f)), Some(Refused::Private), "{f}");
    }
    // By where it is, and what is in it.
    let own = t.path().join("roms/saturn/TEST12345");
    let set = SaveSet::new(t.path().join("roms/saturn"), "{id}", "TEST12345", "MadeUp").unwrap();
    let near = Guard::of(&e, &Saves { sets: vec![set], ..Default::default() });
    fs::create_dir_all(&own).unwrap();
    fs::hard_link(t.path().join("roms/saturn/Quest.cue"), own.join("a")).unwrap();
    assert_eq!(near.refuses(&own.join("a")), Some(Refused::GameFile));
    std::os::unix::fs::symlink(&own, saves.join("TEST12345A/link")).unwrap();
    assert_eq!(g.refuses(&saves.join("TEST12345A/link")), Some(Refused::NotPlain));
    // As large as a save of any kind may be, all of them together.
    let root = RootRec { path: saves.to_string_lossy().into_owned(), ..Default::default() };
    let file = |rel: &str, size| FileRec { rel: rel.into(), size, ..Default::default() };
    let half = whole::LARGEST / 2;
    assert!(
        g.allows_restore(std::slice::from_ref(&root), &[file("TEST12345A/a", half), file("TEST12345B/b", half)])
            .is_ok()
    );
    assert!(g.allows_restore(&[root], &[file("TEST12345A/a", half), file("TEST12345B/b", half + 1)]).is_err());
}
