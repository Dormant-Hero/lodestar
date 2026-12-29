pub(crate) use super::ryujinx::tests::{
    added as ryujinx_added, forgets as ryujinx_forgets, now as ryujinx_now, played as ryujinx_played,
};
use super::*;
use crate::emulation::detect::{Emulator, InstallKind};
use crate::model::GameRom;
use crate::saves::find::{self, Env, GameInfo, Located};
use std::fs;

pub(crate) fn write(p: &Path, content: &[u8]) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
    p.to_path_buf()
}

/// A made-up home with RetroArch and its cores, and one game.
pub(crate) struct Home {
    _t: tempfile::TempDir,
    pub(crate) home: PathBuf,
    /// RetroArch's own folder.
    pub(crate) ra: PathBuf,
    pub(crate) reg: Registry,
    pub(crate) game: Game,
    pub(crate) own: Vec<PathBuf>,
    pub(crate) off: Vec<PathBuf>,
    /// The library's other games with its file's name.
    pub(crate) alike: Vec<Game>,
}

pub(crate) fn home(platform: &str, rom: &str, cores: &[&str]) -> Home {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap().join("home");
    let ra = home.join(".config/retroarch");
    fs::create_dir_all(ra.join("saves")).unwrap();
    let emulator = Emulator {
        id: "retroarch".into(),
        def: "retroarch".into(),
        name: "RetroArch".into(),
        kind: InstallKind::Binary { path: home.join("bin/retroarch") },
        how: String::new(),
        user: false,
        cores: cores.iter().map(|c| ra.join(format!("cores/{c}_libretro.so"))).collect(),
        args: String::new(),
        auto: true,
        blocked: false,
        missing: false,
        replaces: vec![],
        problem: None,
        launcher: None,
    };
    let reg = Registry { emulators: vec![emulator], config: Default::default(), home: home.clone() };
    let emu =
        EmuRef { platform: platform.into(), rom: write(&home.join("roms").join(rom), b"rom"), ..Default::default() };
    let game = Game { emu: Some(emu), source: crate::model::Source::Emulator, ..Game::blank("Quest") };
    Home { _t: t, home, ra, reg, game, own: vec![], off: vec![], alike: vec![] }
}

impl Home {
    /// This emulator instead of RetroArch.
    pub(crate) fn install(&mut self, def: &str, name: &str, kind: InstallKind) {
        let e = &mut self.reg.emulators[0];
        (e.id, e.def, e.name, e.kind) = (def.into(), def.into(), name.into(), kind);
    }
    pub(crate) fn emu(&self) -> EmuGame {
        EmuGame {
            game: Arc::new(self.game.clone()),
            reg: Some(Arc::new(self.reg.clone())),
            roms: Some(Arc::new(guard::Roms::of([&self.game]))),
            alike: self.alike.iter().cloned().map(Arc::new).collect(),
        }
    }
    pub(crate) fn info(&self) -> GameInfo {
        let mut g = GameInfo::of(&self.game, &Default::default());
        (g.emu, g.own, g.off) = (Some(self.emu()), self.own.clone(), self.off.clone());
        g
    }
    pub(crate) fn env(&self) -> Env {
        Env { home: self.home.clone(), never: vec![self.home.join("backups")], ..Default::default() }
    }
    fn locate(&self) -> Located {
        find::locate(&self.info(), &self.env(), None)
    }
    /// The save files found, by their path in the home folder.
    pub(crate) fn found(&self) -> Vec<String> {
        let l = self.locate();
        let files = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)));
        let mut v: Vec<String> =
            files.map(|f| f.strip_prefix(&self.home).unwrap().to_str().unwrap().to_string()).collect();
        v.sort();
        v
    }
    pub(crate) fn unplaced(&self) -> Option<Unplaced> {
        self.locate().emu.unwrap().unplaced
    }
    pub(crate) fn save(&self, rel: &str) {
        write(&self.ra.join("saves").join(rel), b"save");
    }
}

#[test]
fn only_the_games_own_files_in_its_cores_folder() {
    let h = home("nintendo_gameboyadvance", "gba/Quest v1.1.gba", &["mgba"]);
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    for f in [
        "mGBA/Quest v1.1.srm",
        "mGBA/Quest v1.1.rtc",
        // Not its own, not a save, or not where this core's are.
        "mGBA/Quest v1.srm",
        "mGBA/Quest v1.1 (Hack).srm",
        "mGBA/Quest v1.1.state",
        "mGBA/Quest v1.1.sav",
        "Gambatte/Quest v1.1.srm",
        "Quest v1.1.srm",
    ] {
        h.save(f);
    }
    let saves = ".config/retroarch/saves/mGBA";
    assert_eq!(h.found(), [format!("{saves}/Quest v1.1.rtc"), format!("{saves}/Quest v1.1.srm")]);
}

#[test]
fn saves_beside_the_rom_come_without_the_rom() {
    // The save has the ending of a ROM the library lists, and the ROM is right there.
    let h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba"]);
    write(
        &h.ra.join("retroarch.cfg"),
        b"savefiles_in_content_dir = \"true\"\nsort_savefiles_enable = \"false\"\ncheevos_token = \"made-up\"\n",
    );
    write(&h.home.join("roms/gba/Quest.srm"), b"save");
    write(&h.home.join("roms/gba/Other.srm"), b"save");
    assert_eq!(h.found(), ["roms/gba/Quest.srm"]);
}

/// Cores name the changes to a disk like RetroArch names a patch, which it looks for beside the ROM.
#[test]
fn a_patch_beside_the_rom_isnt_a_save() {
    for (core, folder, patch) in [("mesen", "Mesen", "Quest.ips"), ("nestopia", "Nestopia", "Quest.ups")] {
        let h = home("nintendo_nes", "nes/Quest.nes", &[core]);
        h.save(&format!("{folder}/{patch}"));
        assert_eq!(h.found(), [format!(".config/retroarch/saves/{folder}/{patch}")], "in the save folder it is one");
        let cfg = "savefiles_in_content_dir = \"true\"\nsort_savefiles_enable = \"false\"\n";
        write(&h.ra.join("retroarch.cfg"), cfg.as_bytes());
        write(&h.home.join("roms/nes").join(patch), b"translation");
        assert_eq!((h.found(), h.unplaced()), (vec![], None));
        write(&h.home.join("roms/nes/Quest.srm"), b"save");
        assert_eq!(h.found(), ["roms/nes/Quest.srm"]);
    }
}

/// A disk's changes are what the player did, and the cores keep them beside it under a patch's name.
#[test]
fn a_disks_changes_beside_it_are_its_save() {
    for (platform, rom) in [("nintendo_famicom_disk", "fds/Quest.bin"), ("nintendo_nes", "nes/Quest.fds")] {
        for (core, save) in [("mesen", "Quest.ips"), ("nestopia", "Quest.ups")] {
            let h = home(platform, rom, &[core]);
            let cfg = "savefiles_in_content_dir = \"true\"\nsort_savefiles_enable = \"false\"\n";
            write(&h.ra.join("retroarch.cfg"), cfg.as_bytes());
            let beside = Path::new("roms").join(rom).with_file_name(save);
            write(&h.home.join(&beside), b"changes");
            assert_eq!(h.found(), [beside.display().to_string()], "{platform} {core}");
        }
    }
}

#[test]
fn a_core_that_makes_its_own_folder_or_uses_other_endings() {
    let h = home("sega_saturn", "saturn/Quest.cue", &["kronos"]);
    h.save("Kronos/kronos/saturn/Quest.ram");
    h.save("Kronos/kronos/saturn/Quest-ext1M.ram");
    h.save("Kronos/kronos/saturn/Quest 2.ram");
    let l = h.locate();
    let (root, files) = l.found.roots.first_key_value().unwrap();
    assert_eq!((root, files.len()), (&h.ra.join("saves/Kronos"), 2), "the folder is the core's");
    let h = home("sega_saturn", "saturn/Quest.cue", &["mednafen_saturn"]);
    for f in ["Quest.bkr", "Quest.bcr", "Quest.smpc", "Quest.txt"] {
        h.save(&format!("Beetle Saturn/{f}"));
    }
    assert_eq!(h.found().len(), 3);
}

#[test]
fn why_a_games_place_isnt_known() {
    // A core without a line in the table.
    let mut h = home("atari_2600", "2600/Quest.a26", &["stella"]);
    assert_eq!(h.unplaced(), Some(Unplaced::Core("Stella".into())));
    // Its saves in files all games share.
    let cd = home("sega_cd", "cd/Quest.cue", &["genesis_plus_gx"]);
    assert_eq!(cd.unplaced(), Some(Unplaced::Shared("Genesis Plus GX".into())));
    cd.save("Genesis Plus GX/Quest.brm");
    assert_eq!((cd.unplaced(), cd.found().len()), (None, 1), "set to keep one per game");
    // A `.srm` another core left there isn't what this one saves to.
    let cd = home("sega_cd", "cd/Quest.cue", &["genesis_plus_gx"]);
    cd.save("Genesis Plus GX/Quest.srm");
    assert_eq!((cd.unplaced(), cd.found()), (Some(Unplaced::Shared("Genesis Plus GX".into())), vec![]));
    // No emulator, or none looked for yet.
    h.reg.emulators.clear();
    assert_eq!(h.unplaced(), Some(Unplaced::NoEmulator));
    let mut g = h.info();
    g.emu.as_mut().unwrap().reg = None;
    assert_eq!(find::locate(&g, &h.env(), None).emu.unwrap().unplaced, Some(Unplaced::NotLooked));
    // Arguments of the player's that send saves elsewhere.
    let mut h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba"]);
    h.save("mGBA/Quest.srm");
    for args in ["--save /x", "--appendconfig=/x.cfg", "-c /x.cfg", "-c/x.cfg", "-L /other_libretro.so"] {
        h.game.edits.emulator_args = args.into();
        assert_eq!((h.unplaced(), h.found()), (Some(Unplaced::Arguments), vec![]), "{args}");
    }
    h.game.edits.emulator_args = "--verbose".into();
    assert_eq!((h.unplaced(), h.found().len()), (None, 1));
    // The game's own launch options.
    let set = |h: &mut Home, options: &str, command: Option<&str>| {
        let (options, command) = (options.to_string(), command.map(str::to_string));
        h.game.launch_override = Some(crate::model::LaunchOverride { options, command, cwd: None });
    };
    for o in ["%command% --appendconfig=/x.cfg", "XDG_CONFIG_HOME=/x %command%", "HOME=/x", "-s /x"] {
        set(&mut h, o, None);
        assert_eq!((h.unplaced(), h.found()), (Some(Unplaced::Arguments), vec![]), "{o}");
    }
    set(&mut h, "", Some("my-script"));
    assert_eq!(h.unplaced(), Some(Unplaced::Arguments));
    // (`-c` is the other program's here.)
    set(&mut h, "MANGOHUD=1 nice -c 3 %command% --verbose", None);
    assert_eq!((h.unplaced(), h.found().len()), (None, 1));
}

/// RetroArch falls back to its usual folder when the one in its settings isn't there, and what is
/// left there would pass for the newest save.
#[test]
fn a_save_folder_that_isnt_there_now_is_said() {
    let h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba"]);
    h.save("mGBA/Quest.srm");
    let card = h.home.join("card/saves");
    write(&h.ra.join("retroarch.cfg"), format!("savefile_directory = \"{}\"\n", card.display()).as_bytes());
    assert_eq!((h.unplaced(), h.found()), (Some(Unplaced::Away("RetroArch".into())), vec![]));
    write(&card.join("mGBA/Quest.srm"), b"save");
    assert_eq!((h.unplaced(), h.found()), (None, vec!["card/saves/mGBA/Quest.srm".to_string()]));
}

/// A copy of a ROM that isn't in the library, and another version's save, in a folder the player
/// added; which may be a link.
#[test]
fn a_folder_of_the_players_gives_only_saves_of_this_very_game() {
    let mut h = home("nintendo_gameboyadvance", "gba/Quest v1.gba", &["mgba"]);
    let card = h.home.join("card");
    for f in ["Quest v1.srm", "Quest v1.SAV", "Quest v1.1.srm", "Quest v1.gba", "Quest v1.zip", "Quest v1.ips"] {
        write(&card.join(f), b"x");
    }
    std::os::unix::fs::symlink(&card, h.home.join("linked")).unwrap();
    h.own = vec![h.home.join("linked")];
    assert_eq!(h.found(), ["card/Quest v1.SAV", "card/Quest v1.srm"]);
    // Also when no emulator starts the game here.
    h.reg.emulators.clear();
    assert_eq!((h.unplaced(), h.found().len()), (Some(Unplaced::NoEmulator), 2));
    // Even one they chose by itself is refused when it is a ROM, and that is counted.
    h.own = vec![card.join("Quest v1.gba")];
    assert_eq!((h.found(), h.locate().found.refused), (vec![], 1));
}

#[test]
fn every_rom_and_disc_of_the_game_counts() {
    let mut h = home("nintendo_gameboy", "gb/Quest Red.gb", &["gambatte"]);
    let blue = write(&h.home.join("roms/gb/Quest Blue.gb"), b"rom");
    h.game.edits.roms =
        vec![GameRom::default(), GameRom { path: blue.to_string_lossy().into_owned(), ..Default::default() }];
    h.save("Gambatte/Quest Red.srm");
    h.save("Gambatte/Quest Blue.srm");
    h.save("Gambatte/Quest Green.srm");
    assert_eq!(h.found().len(), 2);
    // Two discs and a core that gets no playlist from Lodestar: a save for each. With one that
    // does, the playlist is named like the first disc.
    let discs = |core: &str| {
        let mut h = home("sega_cd", "cd/Quest (Disc 1).chd", &[core]);
        let two = write(&h.home.join("roms/cd/Quest (Disc 2).chd"), b"rom");
        h.game.emu.as_mut().unwrap().files = vec![two];
        h
    };
    let h = discs("picodrive");
    for n in 1..=3 {
        h.save(&format!("PicoDrive/Quest (Disc {n}).srm"));
    }
    assert_eq!(h.found().len(), 2);
}

#[test]
fn an_action_with_another_core_counts_too() {
    let mut h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba", "vbam"]);
    h.game.edits.emulator = Some("retroarch".into());
    h.game.edits.emulator_profile = Some("mgba".into());
    h.save("mGBA/Quest.srm");
    h.save("VBA-M/Quest.srm");
    assert_eq!(h.found(), [".config/retroarch/saves/mGBA/Quest.srm"]);
    h.game.edits.actions.push(GameAction {
        kind: ActionKind::Emulator,
        emulator: Some("retroarch".into()),
        profile: Some("vbam".into()),
        ..Default::default()
    });
    assert_eq!(h.found().len(), 2);
}

/// What is said of where the game saves is about what Play runs, not about the default emulator. (One of them is an
/// emulator whose saves aren't known.)
#[test]
fn an_action_marked_play_is_plays_own_way() {
    let mut h = home("nintendo_super_nes", "snes/Quest.sfc", &["snes9x"]);
    let other = h.home.join("bin/bsnes");
    let retroarch = h.reg.emulators[0].clone();
    let kind = InstallKind::Binary { path: other };
    let name = "bsnes".to_string();
    h.reg.emulators.push(Emulator { id: "bsnes".into(), def: "bsnes".into(), name, kind, cores: vec![], ..retroarch });
    h.save("Snes9x/Quest.srm");
    let not_found = Some(Unplaced::Emulator("bsnes".into()));
    for (default, action, unplaced) in [("retroarch", "bsnes", not_found.clone()), ("bsnes", "retroarch", None)] {
        h.game.edits.emulator = Some(default.into());
        let emulator = Some(action.to_string());
        h.game.edits.actions =
            vec![GameAction { kind: ActionKind::Emulator, emulator, play: true, ..Default::default() }];
        assert_eq!((h.found().len(), h.unplaced()), (1, unplaced), "Play runs {action}");
        h.game.edits.actions[0].play = false;
        assert_eq!(h.unplaced(), not_found.clone().filter(|_| default == "bsnes"), "Play runs {default}");
    }
}

/// An action whose arguments replace the profile's: they may name another core, whose saves aren't
/// in the profile's folder.
#[test]
fn replaced_arguments_must_name_the_profiles_own_core() {
    let mut h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba", "vbam"]);
    h.game.edits.emulator = Some("retroarch".into());
    h.game.edits.emulator_profile = Some("mgba".into());
    h.save("VBA-M/Quest.srm");
    let own = h.ra.join("cores/vbam_libretro.so").display().to_string();
    for (args, found) in [
        ("-L {core} {rom}".to_string(), 1),
        ("-f \"--libretro={core}\" {rom}".to_string(), 1),
        (format!("-L \"{own}\" {{rom}}"), 1),
        ("-L /x/snes9x2010_libretro.so {rom}".to_string(), 0),
        ("-L/x/snes9x2010_libretro.so {rom}".to_string(), 0),
        ("--libretro /x/snes9x2010_libretro.so {rom}".to_string(), 0),
        ("--libretro=/x/snes9x2010_libretro.so {rom}".to_string(), 0),
        ("-L {core} -L /x/snes9x2010_libretro.so {rom}".to_string(), 0),
        ("{rom}".to_string(), 0),
    ] {
        h.game.edits.actions = vec![GameAction {
            kind: ActionKind::Emulator,
            emulator: Some("retroarch".into()),
            profile: Some("vbam".into()),
            args: args.clone(),
            replace_args: true,
            ..Default::default()
        }];
        assert_eq!(h.found().len(), found, "{args}");
    }
    // For Play's own way, the page says why.
    h.game.edits.actions.clear();
    h.reg.emulators[0].args = "-L /x/snes9x2010_libretro.so {rom}".into();
    assert_eq!(h.unplaced(), Some(Unplaced::Arguments));
}

#[test]
fn in_a_folder_of_the_players_only_files_named_like_the_game() {
    // For a core whose files aren't known.
    let mut h = home("atari_2600", "2600/Quest.a26", &["stella"]);
    let mine = h.home.join("My Saves");
    for f in ["Quest.sav", "deep/Quest.nv", "Quest 2.sav", "Quest.state1", "Quest.state.png", "quest.cfg", "Quest.key"]
    {
        write(&mine.join(f), b"save");
    }
    h.own = vec![mine.clone()];
    assert_eq!(h.found(), ["My Saves/Quest.sav", "My Saves/deep/Quest.nv"]);
    // One file they chose, whatever its name; and the folder with the ROM in it.
    write(&h.home.join("elsewhere/slot.dat"), b"save");
    write(&h.home.join("roms/2600/Quest.sav"), b"save");
    h.own = vec![h.home.join("elsewhere/slot.dat"), h.home.join("roms/2600"), h.home.join("gone")];
    assert_eq!(h.found(), ["elsewhere/slot.dat", "roms/2600/Quest.sav"]);
    assert_eq!(h.locate().own_missing, [h.home.join("gone")]);
}

/// The whole save folder of RetroArch, added because the game's place in it can't be told.
#[test]
fn a_namesake_of_another_console_is_left_alone() {
    let mut h = home("nintendo_gameboy", "handheld/Quest.gb", &["gambatte"]);
    h.game.edits.emulator_args = "--appendconfig=/x.cfg".into();
    let mine =
        ["Gambatte/Quest.srm", "mGBA/Quest.srm", "gb/Quest.srm", "handheld/Quest.srm", "old/Quest.srm", "Quest.srm"];
    let others = [
        "FCEUmm/Quest.srm",
        "Genesis Plus GX Wide/Quest.srm",
        // A core whose own files Lodestar doesn't know.
        "QuickNES/Quest.sav",
        "nes/Quest.srm",
        "Super Nintendo/deep/Quest.srm",
        // Another game of the library, in a folder whose name says nothing.
        "tv games/Quest.srm",
    ];
    for f in mine.iter().chain(&others) {
        h.save(f);
    }
    h.own = vec![h.ra.join("saves")];
    let emu = EmuRef {
        platform: "nintendo_nes".into(),
        rom: write(&h.home.join("roms/TV Games/Quest.nes"), b"rom"),
        ..Default::default()
    };
    let mut other = h.game.clone();
    other.emu = Some(emu);
    let mut info = h.info();
    info.emu.as_mut().unwrap().roms = Some(Arc::new(guard::Roms::of([&h.game, &other])));
    let l = find::locate(&info, &h.env(), None);
    let (root, files) = l.found.roots.first_key_value().unwrap();
    let mut want: Vec<PathBuf> = mine.iter().map(PathBuf::from).collect();
    want.sort();
    assert_eq!((root, files.iter().cloned().collect::<Vec<_>>()), (&h.own[0], want));
    // What a restore may write is the same.
    let saves = l.emu.unwrap();
    assert!(mine.iter().all(|f| saves.holds(&h.own[0].join(f))));
    assert!(others.iter().all(|f| !saves.holds(&h.own[0].join(f))));
    // A folder they chose by itself is theirs to choose.
    h.own = vec![h.ra.join("saves/FCEUmm")];
    assert_eq!(h.found(), [".config/retroarch/saves/FCEUmm/Quest.srm"]);
}

/// A colour game's save in a folder `gb` is its own, unless the library has a namesake there.
#[test]
fn consoles_people_keep_in_one_folder_arent_told_apart_by_its_name() {
    let mut h = home("nintendo_gameboycolor", "colour/Quest.gbc", &["gambatte"]);
    h.game.edits.emulator_args = "--appendconfig=/x.cfg".into();
    h.save("gb/Quest.srm");
    h.save("gba/Quest.srm");
    h.own = vec![h.ra.join("saves")];
    assert_eq!(h.found(), [".config/retroarch/saves/gb/Quest.srm"]);
    let mut other = h.game.clone();
    let rom = write(&h.home.join("roms/gb/Quest.gb"), b"rom");
    other.emu = Some(EmuRef { platform: "nintendo_gameboy".into(), rom, ..Default::default() });
    let mut info = h.info();
    info.emu.as_mut().unwrap().roms = Some(Arc::new(guard::Roms::of([&h.game, &other])));
    assert!(find::locate(&info, &h.env(), None).found.roots.is_empty(), "the namesake's");
}

#[test]
fn what_the_player_left_out_and_the_backup_folder_stay_out() {
    let mut h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba"]);
    h.save("mGBA/Quest.srm");
    h.save("mGBA/Quest.rtc");
    h.off = vec![h.ra.join("saves/mGBA/Quest.rtc")];
    assert_eq!(h.found(), [".config/retroarch/saves/mGBA/Quest.srm"]);
    h.off = vec![h.ra.join("saves")];
    assert_eq!(h.found(), Vec::<String>::new());
    let copy = write(&h.home.join("backups/Quest.srm"), b"save");
    h.own = vec![copy.parent().unwrap().to_path_buf()];
    assert_eq!(h.found(), Vec::<String>::new());
}

#[test]
fn the_save_location_list_is_never_used_for_an_emulated_game() {
    use crate::saves::manifest::{Data, Entry, FileEntry, Manifest};
    let h = home("nintendo_gameboyadvance", "gba/Quest.gba", &["mgba"]);
    write(&h.home.join(".local/share/quest/pc.sav"), b"save");
    let path = "<home>/.local/share/quest".to_string();
    let files = vec![FileEntry { path, ..Default::default() }];
    let m = Manifest::new(Data {
        games: vec![Entry { name: "Quest".into(), files, ..Default::default() }],
        ..Default::default()
    });
    assert_eq!(find::locate(&h.info(), &h.env(), Some(&m)).found.file_count(), 0);
}

#[test]
fn cores_are_found_by_their_files_name() {
    // Without a save file for each game, or named in a way that isn't sure.
    const NOT: &[&str] = &["stella", "prosystem", "mednafen_lynx", "fbneo", "mame2003_plus"];
    for c in NOT {
        assert!(cores::of(&format!("/x/{c}_libretro.so")).is_none(), "{c}");
    }
    let def = crate::emulation::defs::by_id("retroarch").unwrap();
    let ids: Vec<&str> = def.profiles.iter().filter_map(|p| p.core).collect();
    assert!(ids.len() > 40);
    for id in ["mgba_libretro", "snes9x_libretro", "mednafen_psx_hw_libretro", "mesen-s_libretro"] {
        assert!(ids.contains(&id) && cores::of(id).is_some(), "{id}");
    }
    assert_eq!(cores::of("/c/mgba_libretro.dll").map(|c| c.library), Some("mGBA"));
}

/// An emulator that keeps a folder for each save, named after the game's number. (In PPSSPP's place, which has a
/// profile for the game.)
fn made_up() -> saver::Saver {
    fn place(way: &saver::Way, out: &mut Saves) -> Result<(), Unplaced> {
        way.unmoved(|a| a.starts_with("--saves"))?;
        let id = way.e.serial.clone().unwrap_or_default();
        let dir = real(&way.reg.home.join("MadeUp/SAVES"));
        out.sets.push(SaveSet::new(dir, "{id}*", &id, "MadeUp").ok_or(Unplaced::Number("MadeUp".into()))?);
        Ok(())
    }
    saver::Saver { id: "ppsspp", name: "MadeUp", program: "madeup", place }
}

/// A game of [`made_up`]'s, with a save of its own and one of another game.
pub(crate) fn madeup_home() -> Home {
    saver::MADE_UP.set(Some(made_up()));
    let mut h = home("sony_psp", "psp/Quest.iso", &[]);
    h.install("ppsspp", "MadeUp", InstallKind::Binary { path: h.home.join("bin/madeup") });
    h.game.emu.as_mut().unwrap().serial = Some("TEST12345".into());
    h.game.source_id = "quest".into();
    for f in
        ["TEST12345DATA00/PARAM.SFO", "TEST12345DATA00/setup.ini", "TEST12345SYS/a.iso", "TEST54321DATA00/PARAM.SFO"]
    {
        write(&h.home.join("MadeUp/SAVES").join(f), b"save");
    }
    h
}

/// A game whose save's name has the game's sum in it, and a title only its emulator knows. Another game's is beside it.
pub(crate) fn told_home() -> Home {
    fn place(way: &saver::Way, out: &mut Saves) -> Result<(), Unplaced> {
        let dir = real(&way.reg.home.join("MadeUp/files"));
        out.told.push(Told::named(dir, "*-1A2B3C4D.eep", "MadeUp").unwrap());
        Ok(())
    }
    let mut h = madeup_home();
    saver::MADE_UP.set(Some(saver::Saver { place, ..made_up() }));
    h.game.emu.as_mut().unwrap().serial = None;
    for f in ["QUEST-1A2B3C4D.eep", "RACER-5E6F7A8B.eep", "QUEST-1A2B3C4D.cfg", "more/QUEST-1A2B3C4D.eep"] {
        write(&h.home.join("MadeUp/files").join(f), b"save");
    }
    h
}

#[test]
fn a_file_is_told_by_part_of_its_name() {
    let named = |n: &str| Told::named("/s".into(), n, "MadeUp");
    for n in ["*.eep", "*-1A2B.eep", "a/1A2B3C4D.eep", "1A2B3C4D", "1A2B3C4D.*", "????.eep", "*-????????.eep"] {
        assert_eq!(named(n), None, "{n}");
    }
    let has = |n: &str, f: &str| named(n).unwrap().has(Path::new(f));
    assert!(has("*-1A2B3C4D.eep", "/s/A (Title)-1A2B3C4D.eep") && !has("*-1A2B3C4D.eep", "/s/a/x-1A2B3C4D.eep"));
    assert!(has("Q.????.sav", "/s/Q.0a1b.sav") && !has("Q.????.sav", "/s/Q.v1.0a1b.sav"));
    assert!(has("Q [[]a].??.sav", "/s/Q [a].01.sav"));
    let mut h = told_home();
    assert_eq!((h.found(), h.unplaced()), (vec!["MadeUp/files/QUEST-1A2B3C4D.eep".to_string()], None));
    h.off = vec![h.home.join("MadeUp/files/QUEST-1A2B3C4D.eep")];
    assert_eq!(h.found(), Vec::<String>::new());
}

#[test]
fn only_the_settings_asked_for_are_read() {
    let t = tempfile::tempdir().unwrap();
    let text = "\u{feff}[Login]\nToken = made-up\n[core]\nslota = 8\nSlotA = 1\n; SlotB = 2\n[Other]\nSlotB = 3\nPath=a = b \n";
    let f = write(&t.path().join("x.ini"), text.as_bytes());
    let got = saver::settings(&f, [("Core", "SlotA"), ("Core", "SlotB"), ("Other", "Path")]);
    assert_eq!(got, [Some("8".into()), None, Some("a = b".into())]);
    assert_eq!(saver::settings(&t.path().join("gone.ini"), [("Core", "SlotA")]), [None]);
}

#[test]
fn a_save_set_has_only_what_is_named_after_the_game() {
    let dir = || PathBuf::from("/s");
    let never = [("{id}*", ""), ("{id}*", "AB"), ("{id}", "*"), ("{id}", "../../a"), ("*", "TEST12345")];
    for (names, id) in never.into_iter().chain([("**/{id}", "TEST12345")]) {
        assert_eq!(SaveSet::new(dir(), names, id, "MadeUp"), None, "{names} {id}");
    }
    let set = |names| SaveSet::new(dir(), names, "TEST12345", "MadeUp").unwrap();
    let has = |names, f: &str| set(names).has(Path::new(f));
    assert!(has("{id}*", "/s/TEST12345DATA/x/y") && has("{id}*", "/s/TEST12345/x"));
    for f in ["/s/TEST12345", "/s/TEST1234/x", "/s/OTHER/TEST12345/x", "/s", "/TEST12345/x", "/s/TEST12345/../OTHER/x"]
    {
        assert!(!has("{id}*", f), "{f}");
    }
    assert!(has("*/{id}", "/s/user/TEST12345/x") && !has("*/{id}", "/s/user/OTHER/x"));
    let of = |f: &str| set("*/{id}*").folder_of(Path::new(f));
    let folder = Some(PathBuf::from("/s/user/TEST12345DATA"));
    assert!(of("/s/user/TEST12345DATA/x/y") == folder && of("/s/user/TEST12345DATA") == folder);
    assert_eq!(of("/s/user"), None);
}

#[test]
fn a_folder_of_the_games_own_is_taken_whole() {
    let mut h = madeup_home();
    let its = ["DATA00/PARAM.SFO", "DATA00/setup.ini", "SYS/a.iso"].map(|f| format!("MadeUp/SAVES/TEST12345{f}"));
    assert_eq!((h.found(), h.unplaced()), (its.to_vec(), None));
    // One with a key in it isn't backed up at all, nor one that is a link. The others are.
    let saves = h.home.join("MadeUp/SAVES");
    let key = write(&saves.join("TEST12345SYS/deep/prod.keys"), b"key");
    let link = saves.join("TEST12345LINK");
    std::os::unix::fs::symlink(h.home.join("roms"), &link).unwrap();
    write(&saves.join("TEST12345.txt"), b"beside them");
    let l = h.locate().found;
    assert_eq!(h.found(), its[..2]);
    let refused = NotWhole::Refused("prod.keys".into(), guard::Refused::Private);
    let not = |at: &Path, why| walk::Unread { at: at.into(), why: Some(why), but: false };
    let link_too = not(&link, NotWhole::NotPlain("TEST12345LINK".into()));
    assert_eq!(l.left(), [link_too, not(&saves.join("TEST12345SYS"), refused)]);
    assert_eq!(l.whole.iter().map(|w| w.dir.clone()).collect::<Vec<_>>(), [saves.join("TEST12345DATA00")]);
    // Left out by the player: one of them, and a file in one.
    h.off = vec![saves.join("TEST12345DATA00"), key, link];
    assert_eq!((h.found(), h.locate().found.left()), (its[2..].to_vec(), vec![]));
    h.off.clear();
    fs::remove_dir_all(saves.join("TEST12345SYS/deep")).unwrap();
    // Too large together, though none is by itself.
    for dir in ["DATA00", "SYS"] {
        let f = fs::File::create(saves.join(format!("TEST12345{dir}/big"))).unwrap();
        f.set_len(whole::LARGEST / 2).unwrap();
    }
    let l = h.locate().found;
    assert!(l.roots.is_empty() && l.whole.is_empty());
    assert!(l.left().contains(&not(&saves, NotWhole::TooLarge)), "{:?}", l.left());
    // Its number isn't known, or the saves are somewhere else.
    h.reg.emulators[0].args = "--saves=/elsewhere".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    h.reg.emulators[0].args.clear();
    h.game.emu.as_mut().unwrap().serial = None;
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("MadeUp".into()))));
}

/// A whole save with a file that can't be read, and one whose own name isn't text: each is left out and said, and the
/// game's other save is still backed up.
#[test]
fn a_whole_save_a_backup_cant_have_is_said() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
    let h = madeup_home();
    let saves = h.home.join("MadeUp/SAVES");
    let odd = saves.join(std::ffi::OsStr::from_bytes(b"TEST12345\xff"));
    write(&odd.join("PARAM.SFO"), b"save");
    let closed = saves.join("TEST12345DATA00/setup.ini");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let l = h.locate().found;
    let not = |at: &Path, why| walk::Unread { at: at.into(), why: Some(why), but: false };
    let (named, unread) = (not(&odd, NotWhole::Name), not(&saves.join("TEST12345DATA00"), NotWhole::Unread));
    if fs::File::open(&closed).is_err() {
        assert_eq!(l.left(), [unread, named]);
        assert_eq!(h.found(), ["MadeUp/SAVES/TEST12345SYS/a.iso"]);
    } else {
        assert_eq!(l.left(), [named]);
    }
    assert!(NotWhole::Unread.line("~/a").contains("something in it can't be read"));
    assert!(NotWhole::Name.line("~/a").contains("its name, or that of a file in it, can't be stored"));
}

/// A settings file that is there but can't be read (here: far too large) may name another save folder: the game's saves
/// aren't taken from the usual one then, and the page says why.
pub(crate) fn unread_settings_are_said(h: &Home, file: &str) {
    let name = h.reg.emulators[0].name.clone();
    assert!(!h.found().is_empty() && h.unplaced().is_none(), "{file}");
    let path = h.home.join(file);
    let before = std::fs::read(&path).ok();
    let f = write(&path, b"");
    std::fs::File::options().write(true).open(&f).unwrap().set_len(5 * 1024 * 1024).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Settings(name))), "{file}");
    match before {
        Some(b) => std::fs::write(&path, b).unwrap(),
        None => std::fs::remove_file(&path).unwrap(),
    }
}

#[test]
fn discs_with_one_code_share_their_saves_whoever_made_them() {
    let numbers = |platform: &str, serial: &str| {
        let mut g = home(platform, "a/Quest.iso", &[]).game;
        g.emu.as_mut().unwrap().serial = Some(serial.into());
        stems(&g)
    };
    for platform in ["nintendo_wii", "nintendo_wiiu"] {
        assert_eq!(numbers(platform, "RTSE01"), numbers(platform, "RTSE02"));
        assert_ne!(numbers(platform, "RTSE01"), numbers(platform, "RTSP01"));
    }
    assert_ne!(numbers("sony_playstation3", "TEST-12345"), numbers("sony_playstation3", "TEST-12346"));
}
