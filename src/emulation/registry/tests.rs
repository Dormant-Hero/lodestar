use super::*;
use crate::config::{EmulationConfig, RomFolder};
use crate::emulation::detect::{self, Emulator, InstallKind};
use crate::test_support::{sv, write_file};

/// The fixture machine's registry (the user's 7 Flatpaks), with `/mnt/space1/games` set up as a
/// ROM folder `f1` whose sub-folders are consoles.
fn user_machine() -> (tempfile::TempDir, Registry) {
    let (t, roots, mut ctx) = detect::tests::machine();
    ctx.emulation.rom_folders.insert("f1".into(), RomFolder { path: "/mnt/space1/games".into(), ..Default::default() });
    let emulators = detect::detect_with(&ctx, &roots);
    (t, Registry { emulators, config: ctx.emulation.clone(), home: roots.home.clone() })
}

fn emu_ref(platform: &str, rom: &str, files: &[&str]) -> EmuRef {
    EmuRef {
        platform: platform.into(),
        folder: "f1".into(),
        rom: rom.into(),
        files: files.iter().map(PathBuf::from).collect(),
        ..Default::default()
    }
}

fn argv(spec: Option<LaunchSpec>) -> (String, Vec<String>) {
    match spec {
        // Programs start in their own folder (portable set-ups), system ones and Flatpaks as they are.
        Some(LaunchSpec::Command { program, args, cwd, env })
            if env.is_empty()
                && cwd.as_deref()
                    == std::path::Path::new(&program)
                        .parent()
                        .filter(|_| !program.starts_with("/usr/") && program != "flatpak") =>
        {
            (program, args)
        }
        other => panic!("{other:?}"),
    }
}

/// The command `reg` builds for a ROM with the emulator `choose` picks.
fn command(reg: &Registry, e: &EmuRef, fullscreen: bool) -> (String, Vec<String>) {
    let (emu, prof) =
        choose(reg, &e.platform, &e.rom, None, None, reg.config.rom_folders.get(&e.folder)).expect("an emulator");
    argv(build_spec_opts(reg, &emu, &prof, e, fullscreen))
}

#[test]
fn user_flatpaks_get_exactly_the_access_they_lack() {
    let (_t, reg) = user_machine();
    let g = "/mnt/space1/games";
    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "sony_playstation",
            "/mnt/space1/games/ps1/Crash Bandicoot (USA).cue",
            &["/mnt/space1/games/ps1/Crash Bandicoot (USA).bin"],
            &[
                "run",
                "--filesystem=/mnt/space1/games",
                "org.duckstation.DuckStation",
                "-batch",
                "-fullscreen",
                "--",
                "/mnt/space1/games/ps1/Crash Bandicoot (USA).cue",
            ],
        ),
        (
            "sony_playstation2",
            "/mnt/space1/games/ps2/Ico (USA)/Ico (USA).cue",
            &["/mnt/space1/games/ps2/Ico (USA)/Ico (USA).bin"],
            // PCSX2 can't open .cue: the .bin is started.
            &[
                "run",
                "--filesystem=/mnt/space1/games",
                "net.pcsx2.PCSX2",
                "-batch",
                "-fullscreen",
                "--",
                "/mnt/space1/games/ps2/Ico (USA)/Ico (USA).bin",
            ],
        ),
        (
            "sony_playstation3",
            "/mnt/space1/games/ps3/Demon's Souls (USA)",
            &[],
            &[
                "run",
                "--filesystem=/mnt/space1/games",
                "net.rpcs3.RPCS3",
                "--no-gui",
                "--fullscreen",
                "/mnt/space1/games/ps3/Demon's Souls (USA)",
            ],
        ),
        (
            "nintendo_switch",
            "/mnt/space1/games/switch/Fire Emblem Three Houses [010055D009F78000][v0].nsp",
            &[],
            &[
                "run",
                "--filesystem=/mnt/space1/games",
                "dev.eden_emu.eden",
                "-f",
                "-g",
                "/mnt/space1/games/switch/Fire Emblem Three Houses [010055D009F78000][v0].nsp",
            ],
        ),
        (
            "nintendo_gamecube",
            "/mnt/space1/games/gc/Fire Emblem - Path of Radiance (USA).rvz",
            &[],
            &[
                "run",
                "org.DolphinEmu.dolphin-emu",
                "-b",
                "-C",
                "Dolphin.Display.Fullscreen=True",
                "-e",
                "/mnt/space1/games/gc/Fire Emblem - Path of Radiance (USA).rvz",
            ],
        ),
        (
            "sony_psp",
            "/mnt/space1/games/psp/Patapon (USA).cso",
            &[],
            &[
                "run",
                "org.ppsspp.PPSSPP",
                "--fullscreen",
                "--pause-menu-exit",
                "/mnt/space1/games/psp/Patapon (USA).cso",
            ],
        ),
        (
            "nintendo_gameboyadvance",
            "/mnt/space1/games/gba/Pokemon - FireRed Version (USA, Europe).gba",
            &[],
            &["run", "io.mgba.mGBA", "-f", "/mnt/space1/games/gba/Pokemon - FireRed Version (USA, Europe).gba"],
        ),
    ];
    for (platform, rom, files, want) in cases {
        let e = emu_ref(platform, rom, files);
        let (program, args) = command(&reg, &e, true);
        assert_eq!(program, "flatpak", "{platform}");
        assert_eq!(args, sv(want), "{platform}");
        assert!(args.iter().filter(|a| a.starts_with("--filesystem")).all(|a| a == &format!("--filesystem={g}")));
    }
}

#[test]
fn windowed_drops_the_fullscreen_words() {
    let (_t, reg) = user_machine();
    let duck = emu_ref("sony_playstation", "/mnt/space1/games/ps1/Spyro.chd", &[]);
    assert_eq!(
        command(&reg, &duck, false).1,
        sv(&[
            "run",
            "--filesystem=/mnt/space1/games",
            "org.duckstation.DuckStation",
            "-batch",
            "-nofullscreen",
            "--",
            "/mnt/space1/games/ps1/Spyro.chd"
        ])
    );
    let gc = emu_ref("nintendo_wii", "/mnt/space1/games/wii/Zelda.rvz", &[]);
    assert_eq!(
        command(&reg, &gc, false).1,
        sv(&[
            "run",
            "org.DolphinEmu.dolphin-emu",
            "-b",
            "-C",
            "Dolphin.Display.Fullscreen=False",
            "-e",
            "/mnt/space1/games/wii/Zelda.rvz"
        ])
    );
    let gba = emu_ref("nintendo_gameboy", "/mnt/space1/games/gb/Tetris.gb", &[]);
    assert_eq!(command(&reg, &gba, false).1, sv(&["run", "io.mgba.mGBA", "/mnt/space1/games/gb/Tetris.gb"]));
    let psp = emu_ref("sony_psp", "/mnt/space1/games/psp/x.iso", &[]);
    assert_eq!(
        command(&reg, &psp, false).1,
        sv(&["run", "org.ppsspp.PPSSPP", "--windowed", "--pause-menu-exit", "/mnt/space1/games/psp/x.iso"])
    );
    // The setting decides for build_spec.
    let mut r2 = reg.clone();
    r2.config.fullscreen = false;
    let (emu, prof) = choose(&r2, "nintendo_switch", Path::new("/mnt/x.nsp"), None, None, None).unwrap();
    let e = emu_ref("nintendo_switch", "/mnt/space1/games/switch/x.nsp", &[]);
    assert_eq!(
        argv(build_spec(&r2, &emu, &prof, &e)).1,
        sv(&["run", "--filesystem=/mnt/space1/games", "dev.eden_emu.eden", "-g", "/mnt/space1/games/switch/x.nsp"])
    );
}

#[test]
fn without_a_rom_folder_the_games_own_folder_is_granted() {
    let (_t, mut reg) = user_machine();
    reg.config.rom_folders.clear();
    let e = EmuRef {
        platform: "sony_playstation".into(),
        folder: "auto-12345678".into(),
        rom: "/mnt/disk/psx/FF7/FF7.m3u".into(),
        files: vec!["/mnt/disk/psx/FF7/Disc 1.chd".into(), "/mnt/disk/psx/FF7/Disc 2.chd".into()],
        ..Default::default()
    };
    let (_, args) = command(&reg, &e, true);
    assert_eq!(args[1], "--filesystem=/mnt/disk/psx/FF7");
    assert_eq!(args.last().unwrap(), "/mnt/disk/psx/FF7/FF7.m3u");
    // A root the scanner noted wins.
    note_roots(&[("auto-12345678".into(), "/mnt/disk".into())]);
    assert_eq!(command(&reg, &e, true).1[1], "--filesystem=/mnt/disk");
    // Under the home folder RPCS3 (home:ro) needs nothing.
    let home_game = reg.home.join("ROMs/ps3/Game");
    let e = EmuRef { platform: "sony_playstation3".into(), rom: home_game.clone(), ..Default::default() };
    assert_eq!(
        command(&reg, &e, true).1,
        sv(&["run", "net.rpcs3.RPCS3", "--no-gui", "--fullscreen", home_game.to_str().unwrap()])
    );
}

pub(crate) fn emu(id: &str, def: &str, kind: InstallKind) -> Emulator {
    Emulator {
        id: id.into(),
        def: def.into(),
        name: def.into(),
        kind,
        how: String::new(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: false,
        blocked: false,
        missing: false,
        problem: None,
        replaces: vec![],
        launcher: None,
    }
}

fn bin(p: &str) -> InstallKind {
    InstallKind::Binary { path: p.into() }
}

fn retroarch(cores: &[&str]) -> Emulator {
    Emulator {
        cores: cores.iter().map(|c| PathBuf::from(format!("/usr/lib/libretro/{c}_libretro.so"))).collect(),
        ..emu("retroarch", "retroarch", bin("/usr/bin/retroarch"))
    }
}

pub(crate) fn reg_of(emulators: Vec<Emulator>) -> Registry {
    Registry { emulators, config: EmulationConfig::default(), home: "/home/u".into() }
}

fn chosen(reg: &Registry, platform: &str, rom: &str) -> Option<(String, String)> {
    choose(reg, platform, Path::new(rom), None, None, None).map(|(e, p)| (e.id, p.id))
}

#[test]
fn choose_precedence() {
    let mut reg = reg_of(vec![
        retroarch(&["mednafen_psx_hw", "snes9x", "pcsx2", "genesis_plus_gx"]),
        emu("duckstation", "duckstation", bin("/usr/bin/duckstation-qt")),
        emu("snes9x", "snes9x", bin("/usr/bin/snes9x-gtk")),
        emu("pcsx2", "pcsx2", bin("/usr/bin/pcsx2-qt")),
    ]);
    let ch = |r: &Registry, p: &str, rom: &str| chosen(r, p, rom).map(|(a, b)| format!("{a}/{b}"));
    // Standalone first for PlayStation, RetroArch first for the SNES.
    assert_eq!(ch(&reg, "sony_playstation", "/r/a.cue").as_deref(), Some("duckstation/default"));
    assert_eq!(ch(&reg, "nintendo_super_nes", "/r/a.sfc").as_deref(), Some("retroarch/snes9x"));
    // PCSX2 opens a .cue game through its .bin and still beats RetroArch's core that opens the .cue.
    assert_eq!(ch(&reg, "sony_playstation2", "/r/a.cue").as_deref(), Some("pcsx2/default"));
    assert_eq!(ch(&reg, "sega_genesis", "/r/a.md").as_deref(), Some("retroarch/genesis_plus_gx"));
    // Nothing for the platform.
    assert_eq!(ch(&reg, "nintendo_switch", "/r/a.nsp"), None);

    // Settings → Emulation's per-console choice beats the automatic one …
    reg.config.platform_emulator.insert("sony_playstation".into(), "retroarch/mednafen_psx_hw".into());
    assert_eq!(ch(&reg, "sony_playstation", "/r/a.cue").as_deref(), Some("retroarch/mednafen_psx_hw"));
    // … the ROM folder's beats that …
    let folder = RomFolder { path: "/r".into(), emulator: "duckstation".into(), ..Default::default() };
    let f = |ge: Option<&str>, gp: Option<&str>| {
        choose(&reg, "sony_playstation", Path::new("/r/a.cue"), ge, gp, Some(&folder))
            .map(|(e, p)| format!("{}/{}", e.id, p.id))
    };
    assert_eq!(f(None, None).as_deref(), Some("duckstation/default"));
    // … and the game's own choice beats everything (profile given or not).
    assert_eq!(f(Some("retroarch"), Some("mednafen_psx_hw")).as_deref(), Some("retroarch/mednafen_psx_hw"));
    assert_eq!(f(Some("retroarch"), None).as_deref(), Some("retroarch/mednafen_psx_hw"));
    // A chosen emulator that isn't installed falls through to the next choice.
    assert_eq!(f(Some("gone"), None).as_deref(), Some("duckstation/default"));
    // Only "emu" in platform_emulator: its best profile for the platform.
    reg.config.platform_emulator.insert("nintendo_super_nes".into(), "snes9x".into());
    assert_eq!(ch(&reg, "nintendo_super_nes", "/r/a.sfc").as_deref(), Some("snes9x/default"));

    // An emulator the user added comes first.
    let mut mine = emu("mine", "", bin("/opt/mine"));
    mine.user = true;
    let mut reg2 = reg_of(vec![emu("duckstation", "duckstation", bin("/d")), mine]);
    reg2.config.profiles.insert(
        "mine/psx".into(),
        crate::config::ProfileEntry {
            platforms: sv(&["sony_playstation"]),
            extensions: sv(&["cue"]),
            ..Default::default()
        },
    );
    assert_eq!(chosen(&reg2, "sony_playstation", "/r/a.cue"), Some(("mine".into(), "psx".into())));
    // … unless it can't open the file while another can.
    assert_eq!(chosen(&reg2, "sony_playstation", "/r/a.chd"), Some(("duckstation".into(), "default".into())));
}

#[test]
fn choose_for_reads_game_edits_and_folder() {
    let mut reg = reg_of(vec![retroarch(&["mednafen_psx_hw"]), emu("duckstation", "duckstation", bin("/d"))]);
    reg.config
        .rom_folders
        .insert("f1".into(), RomFolder { path: "/r".into(), emulator: "retroarch".into(), ..Default::default() });
    let e = EmuRef {
        platform: "sony_playstation".into(),
        folder: "f1".into(),
        rom: "/r/a.cue".into(),
        ..Default::default()
    };
    assert_eq!(choose_for(&reg, None, &e).unwrap().0.id, "retroarch");
    let mut g = Game::blank("A");
    g.edits.emulator = Some("duckstation".into());
    g.emu = Some(e.clone());
    assert_eq!(choose_for(&reg, Some(&g), &e).unwrap().0.id, "duckstation");
    let spec = spec_with(&reg, &g, &e, Some(false)).unwrap();
    assert_eq!(argv(Some(spec)), ("/d".into(), sv(&["-batch", "-nofullscreen", "--", "/r/a.cue"])));
}

#[test]
fn retroarch_and_templates() {
    let reg = reg_of(vec![retroarch(&["snes9x"])]);
    let (e, p) = choose(&reg, "nintendo_super_nes", Path::new("/r/a.sfc"), None, None, None).unwrap();
    let r = EmuRef {
        platform: "nintendo_super_nes".into(),
        rom: "/r/Super Metroid (Japan, USA).sfc".into(),
        ..Default::default()
    };
    assert_eq!(
        argv(build_spec_opts(&reg, &e, &p, &r, true)),
        (
            "/usr/bin/retroarch".into(),
            sv(&["-f", "-L", "/usr/lib/libretro/snes9x_libretro.so", "/r/Super Metroid (Japan, USA).sfc"])
        )
    );
    assert_eq!(argv(build_spec_opts(&reg, &e, &p, &r, false)).1[0], "-L");
    // The user's arguments replace the profile's; Playnite tokens work.
    let mut e2 = e.clone();
    e2.args =
        "--verbose -L {core} \"{ImagePath}\" {ImageName} {ImageNameNoExt} {ImageDir} {EmuDir} {fullscreen}".into();
    assert_eq!(
        argv(build_spec_opts(&reg, &e2, &p, &r, true)).1,
        sv(&[
            "--verbose",
            "-L",
            "/usr/lib/libretro/snes9x_libretro.so",
            "/r/Super Metroid (Japan, USA).sfc",
            "Super Metroid (Japan, USA).sfc",
            "Super Metroid (Japan, USA)",
            "/r",
            "/usr/bin"
        ])
    );
    // {core} without a core: no command.
    let mut p2 = p.clone();
    p2.core = None;
    assert!(build_spec_opts(&reg, &e, &p2, &r, true).is_none());
    // MAME starts the set by name from its folder.
    let mame = emu("mame", "mame", bin("/usr/bin/mame"));
    let reg = reg_of(vec![mame]);
    let (e, p) = choose(&reg, "arcade", Path::new("/a/sf2.zip"), None, None, None).unwrap();
    let r = EmuRef { platform: "arcade".into(), rom: "/a/sf2.zip".into(), ..Default::default() };
    assert_eq!(argv(build_spec_opts(&reg, &e, &p, &r, true)).1, sv(&["-rompath", "/a", "sf2"]));
    assert_eq!(argv(build_spec_opts(&reg, &e, &p, &r, false)).1, sv(&["-rompath", "/a", "-window", "sf2"]));
    // A ROM whose name looks like a token is passed as it is (one substitution pass).
    let r = EmuRef { platform: "arcade".into(), rom: "/a/{rom_dir} {x}.zip".into(), ..Default::default() };
    let mut e2 = e.clone();
    e2.args = "{rom} pre{rom_name}post".into();
    assert_eq!(argv(build_spec_opts(&reg, &e2, &p, &r, true)).1, sv(&["/a/{rom_dir} {x}.zip", "pre{rom_dir} {x}post"]));
}

#[test]
fn flatpak_command_for_shadps4_and_open() {
    let tmp = tempfile::tempdir().unwrap();
    let mut reg =
        reg_of(vec![emu("shadps4", "shadps4", InstallKind::Flatpak { app_id: "net.shadps4.shadPS4".into() })]);
    reg.home = tmp.path().to_path_buf();
    let game = tmp.path().join("ROMs/ps4/CUSA00001");
    write_file(&game.join("eboot.bin"), b"x");
    write_file(&game.join("sce_sys/param.sfo"), b"x");
    let r = EmuRef { platform: "sony_playstation4".into(), rom: game.clone(), ..Default::default() };
    let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
    let (prog, args) = argv(build_spec_opts(&reg, &e, &p, &r, true));
    assert_eq!(prog, "flatpak");
    let eboot = game.join("eboot.bin");
    assert_eq!(args[..3], sv(&["run", &format!("--filesystem={}", game.display()), "--command=shadps4"]));
    assert_eq!(args[3..], sv(&["net.shadps4.shadPS4", "-g", eboot.to_str().unwrap(), "--fullscreen", "true"]));
    // Opening the emulator: its own UI (default command); RetroArch opens its menu.
    assert_eq!(argv(Some(open_spec(&e))), ("flatpak".into(), sv(&["run", "net.shadps4.shadPS4"])));
    assert_eq!(argv(Some(open_spec(&retroarch(&[])))), ("/usr/bin/retroarch".into(), sv(&["--menu"])));
}

/// A shadPS4 install as detection sees it in `home` (its launcher's versions read).
fn shadps4(kind: InstallKind, home: &Path) -> Emulator {
    let mut e = emu("shadps4", "shadps4", kind);
    e.launcher = crate::emulation::shadps4::launcher_for(&e, home);
    e
}

/// A command as it starts: program, arguments, folder and environment.
type Started = (String, Vec<String>, Option<PathBuf>, Vec<(String, String)>);

fn started(spec: Option<LaunchSpec>) -> Started {
    match spec {
        Some(LaunchSpec::Command { program, args, cwd, env }) => (program, args, cwd, env),
        other => panic!("{other:?}"),
    }
}

/// A shadPS4 launcher data folder listing `versions` (name, program; the program is created
/// unless its name ends in "(deleted)"), with `selected` as the launcher's choice.
fn launcher_data(data: &Path, versions: &[(&str, &Path)], selected: &Path) {
    let entries: Vec<String> = versions
        .iter()
        .map(|(name, path)| {
            if !name.ends_with("(deleted)") && !path.starts_with("/app") {
                write_file(path, b"\x7fELF");
            }
            format!(
                "{{\"codename\": \"{name}\", \"date\": \"2026-10-30\", \"name\": \"{name}\", \"path\": \"{}\", \"type\": 0}}",
                path.display()
            )
        })
        .collect();
    write_file(&data.join("versions.json"), format!("[{}]", entries.join(", ")).as_bytes());
    let ini = format!(
        "[main_window]\ngeometry=@ByteArray(\\x1)\n\n[version_manager]\nversionSelected={}\n",
        selected.display()
    );
    write_file(&data.join("qt_ui.ini"), ini.as_bytes());
}

#[test]
fn shadps4_qt_launcher_without_versions_starts_the_game_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let game = tmp.path().join("CUSA00001");
    write_file(&game.join("eboot.bin"), b"x");
    let eboot = game.join("eboot.bin");
    let eboot = eboot.to_str().unwrap();
    let r = EmuRef { platform: "sony_playstation4".into(), rom: game.clone(), ..Default::default() };
    let args = |program: &str, fullscreen: bool| {
        let reg = reg_of(vec![shadps4(InstallKind::AppImage { path: program.into() }, &home)]);
        let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
        argv(build_spec_opts(&reg, &e, &p, &r, fullscreen)).1
    };
    // The emulator itself takes --fullscreen true|false.
    let sdl = "/a/Shadps4-sdl.AppImage";
    assert_eq!(args(sdl, true), sv(&["-g", eboot, "--fullscreen", "true"]));
    assert_eq!(args(sdl, false), sv(&["-g", eboot, "--fullscreen", "false"]));
    // The Qt launcher (also shipped as Shadps4-qt.AppImage) with nothing downloaded: it stops at
    // an unknown fullscreen flag and needs its core named (-d: the default one).
    for launcher in ["/a/shadPS4QtLauncher-x86_64.AppImage", "/a/Shadps4-qt.AppImage"] {
        assert_eq!(args(launcher, true), sv(&["-d", "-g", eboot]), "{launcher}");
        assert_eq!(args(launcher, false), sv(&["-d", "-g", eboot]), "{launcher}");
    }
    // "shadPS4 settings…": the emulator itself only shows a "use -b" message when started bare,
    // so it opens in its Big Picture mode; the launcher opens as it is.
    let open = |program: &str, kind: fn(PathBuf) -> InstallKind| {
        argv(Some(open_spec(&shadps4(kind(program.into()), &home)))).1
    };
    let appimage = |path| InstallKind::AppImage { path };
    let binary = |path| InstallKind::Binary { path };
    assert_eq!(open(sdl, appimage), sv(&["-b"]));
    assert_eq!(open("/a/shadps4", binary), sv(&["-b"]));
    for launcher in ["/a/shadPS4QtLauncher-x86_64.AppImage", "/a/Shadps4-qt.AppImage"] {
        assert_eq!(open(launcher, appimage), Vec::<String>::new(), "{launcher}");
    }
}

#[test]
fn shadps4_qt_launcher_starts_its_selected_version() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data = home.join(".local/share/shadPS4QtLauncher");
    let v21 = data.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    let pre = data.join("versions/Pre-release/Shadps4-sdl.AppImage");
    launcher_data(&data, &[("v0.21.0", &v21), ("Pre-release", &pre)], &pre);
    let app = home.join("Applications/shadPS4QtLauncher-qt.AppImage");
    write_file(&app, b"\x7fELF");
    let game = tmp.path().join("ROMs/ps4/CUSA00001");
    write_file(&game.join("eboot.bin"), b"x");
    let eboot = game.join("eboot.bin");
    let r = EmuRef { platform: "sony_playstation4".into(), rom: game.clone(), ..Default::default() };
    let reg = reg_of(vec![shadps4(InstallKind::AppImage { path: app.clone() }, &home)]);
    let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
    // The version runs with the emulator's own arguments, from the launcher's folder: the
    // launcher starts it there, and a portable `user` folder beside the launcher is found.
    let (prog, args, cwd, env) = started(build_spec_opts(&reg, &e, &p, &r, true));
    assert_eq!(prog, pre.to_str().unwrap());
    assert_eq!(args, sv(&["-g", eboot.to_str().unwrap(), "--fullscreen", "true"]));
    assert_eq!(cwd.as_deref(), app.parent());
    assert_eq!(env, []);
    assert_eq!(started(build_spec_opts(&reg, &e, &p, &r, false)).1.last().unwrap(), "false");
    // "shadPS4 settings…" opens the launcher, not a version.
    assert_eq!(argv(Some(open_spec(&e))), (app.to_str().unwrap().to_string(), vec![]));
    // Arguments typed for the launcher earlier (the way round before versions): kept, so the
    // launcher starts the game.
    let mut typed = shadps4(InstallKind::AppImage { path: app.clone() }, &home);
    typed.args = "-d -g {rom}".into();
    let reg2 = reg_of(vec![typed]);
    let (e2, p2) = choose(&reg2, "sony_playstation4", &game, None, None, None).unwrap();
    assert_eq!(
        argv(build_spec_opts(&reg2, &e2, &p2, &r, true)),
        (app.to_str().unwrap().to_string(), sv(&["-d", "-g", eboot.to_str().unwrap()]))
    );
    // The launcher's choice deleted: its first version that is there.
    launcher_data(
        &data,
        &[("v0.21.0", &v21), ("Pre-release (deleted)", &data.join("versions/gone/x"))],
        &data.join("versions/gone/x"),
    );
    let reg = reg_of(vec![shadps4(InstallKind::AppImage { path: app }, &home)]);
    let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
    assert_eq!(started(build_spec_opts(&reg, &e, &p, &r, true)).0, v21.to_str().unwrap());
}

#[test]
fn shadps4_versions_get_the_home_of_an_appimage_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let app = home.join("Applications/shadPS4QtLauncher-qt.AppImage");
    write_file(&app, b"\x7fELF");
    // The AppImage's portable mode: its runtime gives the launcher this HOME, and the launcher
    // passes it on to the versions it starts (shadPS4 then keeps its files in
    // <file>.home/.local/share/shadPS4).
    let own_home = home.join("Applications/shadPS4QtLauncher-qt.AppImage.home");
    let data = own_home.join(".local/share/shadPS4QtLauncher");
    let v21 = data.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    launcher_data(&data, &[("v0.21.0", &v21)], &v21);
    let game = tmp.path().join("ROMs/ps4/CUSA00001");
    write_file(&game.join("eboot.bin"), b"x");
    let r = EmuRef { platform: "sony_playstation4".into(), rom: game.clone(), ..Default::default() };
    let env = || {
        let reg = reg_of(vec![shadps4(InstallKind::AppImage { path: app.clone() }, &home)]);
        let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
        let (program, _, _, env) = started(build_spec_opts(&reg, &e, &p, &r, true));
        assert_eq!(program, v21.to_str().unwrap());
        env
    };
    let own = |p: &Path| p.to_string_lossy().into_owned();
    assert_eq!(env(), [("HOME".to_string(), own(&own_home))]);
    // A <file>.config folder is its XDG_CONFIG_HOME as well.
    let own_config = home.join("Applications/shadPS4QtLauncher-qt.AppImage.config");
    std::fs::create_dir_all(&own_config).unwrap();
    assert_eq!(env(), [("HOME".to_string(), own(&own_home)), ("XDG_CONFIG_HOME".to_string(), own(&own_config))]);
}

#[test]
fn shadps4_version_picked_for_the_emulator_and_for_a_game() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data = home.join(".local/share/shadPS4QtLauncher");
    let v21 = data.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    let pre = data.join("versions/Pre-release/Shadps4-sdl.AppImage");
    let old = data.join("versions/v0.20.0 - 2026-09-01/Shadps4-sdl.AppImage");
    launcher_data(&data, &[("v0.21.0", &v21), ("Pre-release", &pre), ("v0.20.0 (deleted)", &old)], &v21);
    let app = home.join("Applications/shadPS4QtLauncher-qt.AppImage");
    write_file(&app, b"\x7fELF");
    let rom = tmp.path().join("ROMs/ps4/CUSA00001");
    write_file(&rom.join("eboot.bin"), b"x");
    let r = EmuRef { platform: "sony_playstation4".into(), rom: rom.clone(), ..Default::default() };
    let mut game = Game { emu: Some(r.clone()), ..Game::blank("Bloodborne") };
    let mut reg = reg_of(vec![shadps4(InstallKind::AppImage { path: app }, &home)]);
    let program = |reg: &Registry, game: &Game| match spec_with(reg, game, &r, Some(true)) {
        Some(LaunchSpec::Command { program, .. }) => program,
        other => panic!("{other:?}"),
    };
    let s = |p: &Path| p.to_string_lossy().into_owned();
    assert_eq!(program(&reg, &game), s(&v21));
    // Picked in shadPS4's Start options: every game.
    reg.config.emulator_settings.entry("shadps4".into()).or_default().version = s(&pre);
    assert_eq!(program(&reg, &game), s(&pre));
    // Picked for this game: wins.
    game.edits.emulator_version = Some(s(&v21));
    assert_eq!(program(&reg, &game), s(&v21));
    // The game's pick was deleted in the launcher: passed over.
    game.edits.emulator_version = Some(s(&old));
    assert_eq!(program(&reg, &game), s(&pre));
    // So was the emulator's: the launcher's choice.
    reg.config.emulator_settings.entry("shadps4".into()).or_default().version = s(&old);
    assert_eq!(program(&reg, &game), s(&v21));
}

#[test]
fn shadps4_version_settings_are_saved_only_when_picked() {
    let mut set = crate::emulation::options::EmuSettings::default();
    assert!(set.is_empty());
    set.version = "/home/u/.local/share/shadPS4QtLauncher/versions/Pre-release/Shadps4-sdl.AppImage".into();
    assert!(!set.is_empty());
    let text = toml::to_string(&set).unwrap();
    assert!(text.contains("version = "), "{text}");
    assert_eq!(toml::from_str::<crate::emulation::options::EmuSettings>(&text).unwrap(), set);
    // Settings saved before versions existed still read.
    let old: crate::emulation::options::EmuSettings = toml::from_str("extra_args = \"-x\"").unwrap();
    assert_eq!(old.version, "");
    let edits: crate::model::UserEdits = serde_json::from_str("{\"emulator_args\": \"-x\"}").unwrap();
    assert_eq!(edits.emulator_version, None);
    assert!(!serde_json::to_string(&edits).unwrap().contains("emulator_version"));
}

#[test]
fn shadps4_flatpak_starts_its_built_in_or_a_downloaded_version() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data = home.join(".var/app/net.shadps4.shadPS4/data/shadPS4QtLauncher");
    let built_in = Path::new("/app/bin/shadps4");
    let v21 = data.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    let game = tmp.path().join("ROMs/ps4/CUSA00001");
    write_file(&game.join("eboot.bin"), b"x");
    let eboot = game.join("eboot.bin");
    let eboot = eboot.to_str().unwrap();
    let r = EmuRef { platform: "sony_playstation4".into(), rom: game.clone(), ..Default::default() };
    let command = |selected: &Path| {
        launcher_data(&data, &[("built-in", built_in), ("v0.21.0", &v21)], selected);
        let mut reg = reg_of(vec![shadps4(InstallKind::Flatpak { app_id: "net.shadps4.shadPS4".into() }, &home)]);
        reg.home = home.clone();
        let (e, p) = choose(&reg, "sony_playstation4", &game, None, None, None).unwrap();
        let (program, args, cwd, env) = started(build_spec_opts(&reg, &e, &p, &r, true));
        assert_eq!((cwd, env), (None, vec![]));
        (program, args)
    };
    let access = format!("--filesystem={}", game.display());
    // The built-in version: inside the Flatpak, as before.
    assert_eq!(
        command(built_in),
        (
            "flatpak".into(),
            sv(&["run", &access, "--command=shadps4", "net.shadps4.shadPS4", "-g", eboot, "--fullscreen", "true"])
        )
    );
    // A version its launcher downloaded (into the Flatpak's folder): inside the Flatpak too, so
    // it keeps its settings and saves in the Flatpak's folder, not in ~/.local/share/shadPS4.
    let v21_command = format!("--command={}", v21.display());
    assert_eq!(
        command(&v21),
        (
            "flatpak".into(),
            sv(&["run", &access, &v21_command, "net.shadps4.shadPS4", "-g", eboot, "--fullscreen", "true"])
        )
    );
}

#[test]
fn folder_games_and_cue_tracks() {
    let tmp = tempfile::tempdir().unwrap();
    let reg = reg_of(vec![
        emu("cemu", "cemu", InstallKind::AppImage { path: "/apps/Cemu.AppImage".into() }),
        emu("rpcs3", "rpcs3", bin("/usr/bin/rpcs3")),
        emu("pcsx2", "pcsx2", bin("/usr/bin/pcsx2-qt")),
    ]);
    // Wii U NUS folder: title.tmd inside it.
    let wiiu = tmp.path().join("wiiu/Mario Kart 8 (USA)");
    write_file(&wiiu.join("title.tmd"), b"x");
    write_file(&wiiu.join("00000000.app"), b"x");
    let r = EmuRef { platform: "nintendo_wiiu".into(), rom: wiiu.clone(), ..Default::default() };
    let (e, p) = choose(&reg, "nintendo_wiiu", &wiiu, None, None, None).unwrap();
    assert_eq!(e.id, "cemu");
    assert_eq!(argv(build_spec(&reg, &e, &p, &r)).1, sv(&["-f", "-g", wiiu.join("title.tmd").to_str().unwrap()]));
    // Loadiine folder: code/*.rpx.
    let ld = tmp.path().join("wiiu/Game");
    write_file(&ld.join("code/game.rpx"), b"x");
    write_file(&ld.join("meta/meta.xml"), b"x");
    let r = EmuRef { platform: "nintendo_wiiu".into(), rom: ld.clone(), ..Default::default() };
    assert_eq!(argv(build_spec(&reg, &e, &p, &r)).1.last().unwrap(), ld.join("code/game.rpx").to_str().unwrap());
    // PS3 disc folder: PS3_GAME/USRDIR/EBOOT.BIN (case-insensitive).
    let ps3 = tmp.path().join("ps3/Demon's Souls");
    write_file(&ps3.join("PS3_GAME/USRDIR/eboot.bin"), b"x");
    let r = EmuRef { platform: "sony_playstation3".into(), rom: ps3.clone(), ..Default::default() };
    let (e, p) = choose(&reg, "sony_playstation3", &ps3, None, None, None).unwrap();
    assert_eq!(
        argv(build_spec(&reg, &e, &p, &r)).1.last().unwrap(),
        ps3.join("PS3_GAME/USRDIR/eboot.bin").to_str().unwrap()
    );
    // A cue sheet without its files listed: PCSX2 gets the track the sheet names.
    let cue = tmp.path().join("ps2/Ico.cue");
    write_file(&cue, "FILE \"Ico (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n");
    write_file(&tmp.path().join("ps2/Ico (Track 1).bin"), b"x");
    let r = EmuRef { platform: "sony_playstation2".into(), rom: cue.clone(), ..Default::default() };
    let (e, p) = choose(&reg, "sony_playstation2", &cue, None, None, None).unwrap();
    assert_eq!(e.id, "pcsx2");
    assert_eq!(
        argv(build_spec(&reg, &e, &p, &r)).1.last().unwrap(),
        tmp.path().join("ps2/Ico (Track 1).bin").to_str().unwrap()
    );
}

#[test]
fn reasons_in_plain_words() {
    let mut g = Game::blank("Ico");
    assert_eq!(missing_reason_with(None, &g), None, "not emulated");
    g.emu = Some(EmuRef { platform: "sony_playstation2".into(), rom: "/r/ico.iso".into(), ..Default::default() });
    assert_eq!(
        missing_reason_with(None, &g).unwrap(),
        "No emulator for PlayStation 2 yet — set one up in Settings → Emulation."
    );
    let empty = reg_of(vec![]);
    assert_eq!(
        missing_reason_with(Some(&empty), &g).unwrap(),
        "No emulator for PlayStation 2 was found on this computer. Install PCSX2 (on Flathub: net.pcsx2.PCSX2), or set one up in Settings → Emulation."
    );
    let snes =
        Game { emu: Some(EmuRef { platform: "nintendo_super_nes".into(), ..Default::default() }), ..Game::blank("x") };
    assert!(
        missing_reason_with(Some(&empty), &snes).unwrap().contains("RetroArch (on Flathub: org.libretro.RetroArch)")
    );
    let ready = reg_of(vec![emu("pcsx2", "pcsx2", bin("/p"))]);
    assert_eq!(missing_reason_with(Some(&ready), &g), None);
}

#[test]
fn vita3k_starts_installed_vita_folders_by_title_id() {
    let tmp = tempfile::tempdir().unwrap();
    let emulators =
        vec![emu("shadps4", "shadps4", bin("/usr/bin/shadps4")), emu("vita3k", "vita3k", bin("/usr/bin/Vita3K"))];
    let reg = Registry { emulators, config: EmulationConfig::detect_nothing(), home: tmp.path().into() };
    let game = |dir: &Path| {
        write_file(&dir.join("eboot.bin"), b"SCE");
        write_file(&dir.join("sce_sys/param.sfo"), b"PSF");
        let mut g = Game::blank("Amagami");
        g.emu = Some(EmuRef {
            platform: "sony_vita".into(),
            rom: dir.to_path_buf(),
            serial: Some("PCSG00291".into()),
            ..Default::default()
        });
        g
    };
    let installed = game(&tmp.path().join(".local/share/Vita3K/Vita3K/ux0/app/PCSG00291"));
    let e = installed.emu.as_ref().unwrap();
    assert_eq!(unplayable_with(Some(&reg), &installed), None);
    assert_eq!(chosen(&reg, "sony_vita", e.rom.to_str().unwrap()), Some(("vita3k".into(), "installed".into())));
    let spec = spec_with(&reg, &installed, e, None).unwrap();
    let LaunchSpec::Command { program, args, .. } = spec else { panic!() };
    assert_eq!((program.as_str(), args), ("/usr/bin/Vita3K", sv(&["-F", "-r", "PCSG00291"])));
    // A copy of a game Vita3K hasn't installed, outside its ux0/app: Vita3K can't start it from
    // there, so it says what to do.
    let mut copy = game(&tmp.path().join("Games/Vita/PCSG00292"));
    copy.emu.as_mut().unwrap().serial = Some("PCSG00292".into());
    assert!(unplayable_with(Some(&reg), &copy).is_some());
    let why = vita_problem(copy.emu.as_ref().unwrap(), VitaFinds::Yes).unwrap();
    assert!(why.contains("Install the game in Vita3K first"), "{why}");
    assert!(why.contains("Lodestar finds Vita3K's installed games by itself"), "{why}");
    assert!(!why.contains("ux0/app"), "no folder to add by hand any more: {why}");
    assert_eq!(spec_with(&reg, &copy, copy.emu.as_ref().unwrap(), None), None);
    // A copy of the installed game starts the installed one.
    let copy = game(&tmp.path().join("Games/Vita/PCSG00291"));
    assert!(unplayable_with(None, &copy).is_some(), "not by its files alone");
    assert_eq!(unplayable_with(Some(&reg), &copy), None);
    let spec = spec_with(&reg, &copy, copy.emu.as_ref().unwrap(), None).unwrap();
    let LaunchSpec::Command { args, .. } = spec else { panic!() };
    assert_eq!(args, sv(&["-F", "-r", "PCSG00291"]));
    // A .vpk still opens with Vita3K's default profile.
    let vpk = tmp.path().join("Games/Vita/Amagami.vpk");
    assert_eq!(chosen(&reg, "sony_vita", vpk.to_str().unwrap()), Some(("vita3k".into(), "default".into())));
}

/// The Vita3K hint promises that Lodestar finds installed games only when a scan does, and
/// otherwise says which setting to switch on.
#[test]
fn the_vita3k_hint_says_how_installed_games_are_found() {
    let mut cfg = EmulationConfig::default();
    assert_eq!(vita_finds(None), VitaFinds::Yes);
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::Yes);
    let ux0 = PathBuf::from("/home/u/.local/share/Vita3K/Vita3K/ux0/app");
    cfg.ignored_folders = vec![PathBuf::from("/home/u/ROMs/psx"), ux0.clone()];
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::FolderOff);
    // Taken over as the user's own ROM folder: still scanned.
    cfg.rom_folders.insert("f1".into(), RomFolder { path: ux0.clone(), enabled: true, ..Default::default() });
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::Yes);
    // Automatic folders off: found only through the user's own ux0/app folder.
    cfg.auto_folders = false;
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::OwnFolder, "ux0/app added as the user's own ROM folder");
    cfg.rom_folders.get_mut("f1").unwrap().enabled = false;
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::AutoOff);
    cfg.rom_folders.clear();
    assert_eq!(vita_finds(Some(&cfg)), VitaFinds::AutoOff);
    let e = EmuRef {
        platform: "sony_vita".into(),
        rom: "/games/Vita/PCSG00291".into(),
        serial: Some("PCSG00291".into()),
        ..Default::default()
    };
    let off = vita_problem(&e, VitaFinds::AutoOff).unwrap();
    assert!(off.contains("switch on Find ROM folders automatically in Settings → Emulation"), "{off}");
    let folder = vita_problem(&e, VitaFinds::FolderOff).unwrap();
    assert!(folder.contains("switch Vita3K's installed games back on under ROM folders"), "{folder}");
    assert!(!folder.contains("by itself"), "{folder}");
    let own = vita_problem(&e, VitaFinds::OwnFolder).unwrap();
    assert!(own.contains("Lodestar finds it in the ux0/app folder you added to your ROM folders"), "{own}");
    assert!(!own.contains("by itself") && !own.contains("switch on"), "{own}");
}

/// Two copies of one emulator: a game installed into one of them (in an AppImage's own home
/// folder, or a portable copy's folder) starts with that one; others keep the usual order.
#[test]
fn a_game_installed_into_one_copy_starts_with_that_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path();
    let ai = t.join("Applications/Vita3K-x86_64.AppImage");
    let emulators = vec![
        emu("vita3k", "vita3k", bin(&t.join("bin/Vita3K").to_string_lossy())),
        emu("vita3k-2", "vita3k", InstallKind::AppImage { path: ai.clone() }),
        emu("vita3k-3", "vita3k", bin(&t.join("Emulators/Vita3K/Vita3K").to_string_lossy())),
    ];
    let reg = Registry { emulators, config: EmulationConfig::detect_nothing(), home: t.join("home") };
    let app = |dir: PathBuf| {
        write_file(&dir.join("eboot.bin"), b"SCE");
        write_file(&dir.join("sce_sys/param.sfo"), b"PSF");
        dir.to_string_lossy().into_owned()
    };
    let id = |rom: String| chosen(&reg, "sony_vita", &rom).map(|(e, _)| e);
    let usual = app(t.join("home/.local/share/Vita3K/Vita3K/ux0/app/PCSB00001"));
    assert_eq!(id(usual).as_deref(), Some("vita3k"));
    let in_home = app(t.join("Applications/Vita3K-x86_64.AppImage.home/.local/share/Vita3K/Vita3K/ux0/app/PCSB00001"));
    assert_eq!(id(in_home).as_deref(), Some("vita3k-2"));
    let portable = app(t.join("Emulators/Vita3K/portable/fs/ux0/app/PCSB00001"));
    assert_eq!(id(portable).as_deref(), Some("vita3k-3"));
}

#[test]
fn a_vita_choice_of_the_wrong_vita3k_profile_uses_the_one_that_opens_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let mut reg = Registry {
        emulators: vec![emu("vita3k", "vita3k", bin("/usr/bin/Vita3K"))],
        config: EmulationConfig::detect_nothing(),
        home: tmp.path().into(),
    };
    let installed = tmp.path().join(".local/share/Vita3K/Vita3K/ux0/app/PCSG00291");
    write_file(&installed.join("eboot.bin"), b"SCE");
    let vpk = tmp.path().join("ROMs/psvita/Some Game.vpk");
    write_file(&vpk, b"PK");
    let pick = |reg: &Registry, rom: &Path, game: Option<&str>, folder: Option<&RomFolder>| {
        choose(reg, "sony_vita", rom, game.map(|_| "vita3k"), game, folder).map(|(e, p)| (e.id, p.id))
    };
    let vita3k = |p: &str| Some(("vita3k".to_string(), p.to_string()));
    // Given an installed folder, Vita3K's .vpk profile would reinstall it over itself.
    assert_eq!(pick(&reg, &installed, Some("default"), None), vita3k("installed"));
    let folder = RomFolder { emulator: "vita3k".into(), profile: "default".into(), ..Default::default() };
    assert_eq!(pick(&reg, &installed, None, Some(&folder)), vita3k("installed"));
    reg.config.platform_emulator.insert("sony_vita".into(), "vita3k/default".into());
    assert_eq!(pick(&reg, &installed, None, None), vita3k("installed"));
    // A .vpk has no title id to start by.
    reg.config.platform_emulator.insert("sony_vita".into(), "vita3k/installed".into());
    assert_eq!(pick(&reg, &vpk, None, None), vita3k("default"));
    assert_eq!(pick(&reg, &vpk, Some("installed"), None), vita3k("default"));
    // The console's choice itself still reads as saved.
    assert_eq!(console_pick(&reg, "sony_vita", Some("vita3k/installed")), vita3k("installed"));
}

#[test]
fn wiiu_folders_cemu_cannot_open_explain_instead_of_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let cemu = emu("cemu", "cemu", bin("/usr/bin/cemu"));
    let reg = Registry { emulators: vec![cemu], config: EmulationConfig::detect_nothing(), home: tmp.path().into() };
    // The user's BotW: tmd.0 + bare content files, no title.tmd / title.tik / .app names.
    let bare = tmp.path().join("wiiu/BotW (USA)");
    write_file(&bare.join("tmd.0"), b"tmd");
    write_file(&bare.join("00000000"), b"c");
    write_file(&bare.join("00000003.h3"), b"h");
    let mut g = Game::blank("BotW");
    g.emu = Some(EmuRef { platform: "nintendo_wiiu".into(), rom: bare.clone(), ..Default::default() });
    let why = unplayable_with(Some(&reg), &g).unwrap();
    assert!(why.contains("no title.tmd, no title.tik and none of the .app content files"), "{why}");
    assert!(why.contains("tmd.0") && why.contains(".wua"), "{why}");
    assert_eq!(spec_with(&reg, &g, g.emu.as_ref().unwrap(), None), None, "never starts a folder Cemu can't open");
    assert_eq!(missing_reason_with(Some(&reg), &g), Some(why));
    // A proper NUS folder and a decrypted copy start.
    let nus = tmp.path().join("wiiu/Good (USA)");
    for f in ["title.tmd", "title.tik", "00000000.app", "00000001.app"] {
        write_file(&nus.join(f), b"x");
    }
    let mut ok = Game::blank("Good");
    ok.emu = Some(EmuRef { platform: "nintendo_wiiu".into(), rom: nus.clone(), ..Default::default() });
    assert_eq!(unplayable_with(Some(&reg), &ok), None);
    let spec = spec_with(&reg, &ok, ok.emu.as_ref().unwrap(), None).unwrap();
    let LaunchSpec::Command { args, .. } = spec else { panic!() };
    assert_eq!(args.last().unwrap(), nus.join("title.tmd").to_str().unwrap());
    let dec = tmp.path().join("wiiu/Dec");
    for f in ["code/a.rpx", "content/x", "meta/meta.xml"] {
        write_file(&dec.join(f), b"x");
    }
    assert_eq!(wiiu_problem_uncached(&dec), None);
    // A missing title.tik alone is named.
    let half = tmp.path().join("wiiu/Half");
    for f in ["title.tmd", "00000000.app"] {
        write_file(&half.join(f), b"x");
    }
    assert!(wiiu_problem_uncached(&half).unwrap().contains("it has no title.tik."));
}

#[test]
fn disk_facts_are_looked_up_again_off_the_ui_thread_on_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ps3/Game");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(is_dir(&dir));
    std::fs::remove_dir(&dir).unwrap();
    assert!(is_dir(&dir), "cached until the next refresh");
    rewarm_facts();
    assert!(!is_dir(&dir), "refresh re-reads every cached path");
}

#[test]
fn a_picked_emulator_not_allowed_to_run_is_never_swapped_for_another() {
    let mut ai =
        emu("duckstation-appimage", "duckstation", InstallKind::AppImage { path: "/apps/DuckStation.AppImage".into() });
    ai.name = "DuckStation".into();
    ai.blocked = true;
    let mut fp =
        emu("duckstation", "duckstation", InstallKind::Flatpak { app_id: "org.duckstation.DuckStation".into() });
    fp.name = "DuckStation".into();
    let mut reg = reg_of(vec![fp, ai]);
    let mut g = Game::blank("Crash");
    g.emu =
        Some(EmuRef { platform: "sony_playstation".into(), rom: "/roms/psx/Crash.chd".into(), ..Default::default() });
    let e = g.emu.clone().unwrap();
    // Nothing picked: the Flatpak.
    assert_eq!(choose_for(&reg, Some(&g), &e).map(|(e, _)| e.id).as_deref(), Some("duckstation"));
    assert!(blocked_choice(&reg, &g).is_none());
    // The console set to the AppImage that can't run yet: nothing (Play asks to allow it).
    reg.config.platform_emulator.insert("sony_playstation".into(), "duckstation-appimage/default".into());
    assert!(choose_for(&reg, Some(&g), &e).is_none());
    assert_eq!(blocked_choice(&reg, &g).map(|b| b.id).as_deref(), Some("duckstation-appimage"));
    let why = missing_reason_with(Some(&reg), &g).unwrap();
    assert!(why.contains("DuckStation (AppImage) isn't allowed to run yet"), "{why}");
    // The game's own pick (the Flatpak) wins over the console's.
    g.edits.emulator = Some("duckstation".into());
    assert_eq!(choose_for(&reg, Some(&g), &e).map(|(e, _)| e.id).as_deref(), Some("duckstation"));
    assert!(blocked_choice(&reg, &g).is_none());
}

#[test]
fn an_added_emulator_whose_program_is_gone_is_never_used_quietly() {
    let mut sky = emu("skyemu", "", bin("/mnt/not-mounted/SkyEmu"));
    (sky.name, sky.user, sky.missing) = ("SkyEmu".into(), true, true);
    let mut reg = reg_of(vec![emu("mgba", "mgba", bin("/usr/bin/mgba-qt")), sky]);
    reg.config.profiles.insert(
        "skyemu/default".into(),
        crate::config::ProfileEntry {
            name: "Default".into(),
            emulator: "skyemu".into(),
            platforms: vec!["nintendo_gameboyadvance".into()],
            extensions: vec!["gba".into()],
            args: "{rom}".into(),
            ..Default::default()
        },
    );
    let mut g = Game::blank("Test Quest");
    g.emu = Some(EmuRef {
        platform: "nintendo_gameboyadvance".into(),
        rom: "/roms/gba/Test Quest.gba".into(),
        ..Default::default()
    });
    let e = g.emu.clone().unwrap();
    // Not picked: the one that is there.
    assert_eq!(choose_for(&reg, Some(&g), &e).map(|(e, _)| e.id).as_deref(), Some("mgba"));
    assert!(missing_choice(&reg, &g).is_none());
    // Picked for the console: nothing, and Play says why (never quietly mGBA).
    reg.config.platform_emulator.insert("nintendo_gameboyadvance".into(), "skyemu/default".into());
    assert!(choose_for(&reg, Some(&g), &e).is_none());
    assert_eq!(missing_choice(&reg, &g).map(|m| m.id).as_deref(), Some("skyemu"));
    let why = missing_reason_with(Some(&reg), &g).unwrap();
    assert!(why.starts_with("SkyEmu's program isn't at /mnt/not-mounted/SkyEmu any more — pick another"), "{why}");
    // The game's own pick wins over the console's.
    g.edits.emulator = Some("mgba".into());
    assert_eq!(choose_for(&reg, Some(&g), &e).map(|(e, _)| e.id).as_deref(), Some("mgba"));
    assert!(missing_choice(&reg, &g).is_none());
}

// ---- 0.10: emulator actions, switches, extra arguments ---------------------------------------

fn ps2_game(rom: &str) -> Game {
    let mut g = Game::blank("Biohazard Outbreak");
    g.emu = Some(EmuRef {
        platform: "sony_playstation2".into(),
        folder: "f9".into(),
        rom: rom.into(),
        ..Default::default()
    });
    g
}

fn tail(spec: Result<LaunchSpec, String>) -> Vec<String> {
    let (_, args) = argv(Some(spec.expect("a command")));
    // After the Flatpak's own words.
    match args.iter().position(|a| a == "net.pcsx2.PCSX2") {
        Some(i) => args[i + 1..].to_vec(),
        None => args,
    }
}

/// A Play action of type Program with the program left empty and arguments
/// `-nofullscreen -- '<the iso>'` → PCSX2 with its usual words, windowed, the ROM once.
#[test]
fn program_action_without_a_program_runs_the_emulator() {
    let (_t, reg) = user_machine();
    let iso = "/mnt/Storage/Games/PS2/Biohazard Outbreak.iso";
    let g = ps2_game(iso);
    let a = crate::model::GameAction {
        name: "Play".into(),
        play: true,
        args: format!("-nofullscreen -- '{iso}'"),
        ..Default::default()
    };
    assert_eq!(tail(action_spec(&reg, &g, &a, None)), sv(&["-batch", "-nofullscreen", "--", iso]));
    // The same as an emulator action with only the extra word.
    let e = crate::model::GameAction {
        kind: crate::model::ActionKind::Emulator,
        args: "-nofullscreen".into(),
        ..Default::default()
    };
    assert_eq!(tail(action_spec(&reg, &g, &e, None)), sv(&["-batch", "-nofullscreen", "--", iso]));
    // {Rom} instead of the path, and no arguments at all.
    let r = crate::model::GameAction { args: "-nofullscreen -- {Rom}".into(), ..Default::default() };
    assert_eq!(tail(action_spec(&reg, &g, &r, None)), sv(&["-batch", "-nofullscreen", "--", iso]));
    let plain = crate::model::GameAction::default();
    assert_eq!(tail(action_spec(&reg, &g, &plain, None)), sv(&["-batch", "-fullscreen", "--", iso]));
}

#[test]
fn switches_at_every_level() {
    let (_t, mut reg) = user_machine();
    let iso = "/mnt/space1/games/ps2/Ico.iso";
    let mut g = ps2_game(iso);
    g.emu.as_mut().unwrap().folder = "f1".into();
    let play =
        |reg: &Registry, g: &Game| tail(spec_with(reg, g, g.emu.as_ref().unwrap(), None).ok_or_else(String::new));
    assert_eq!(play(&reg, &g), sv(&["-batch", "-fullscreen", "--", iso]));
    // The emulator: fast boot on, close-when-done off.
    let mut emu_set = crate::emulation::options::EmuSettings::default();
    emu_set.options.insert("fastboot".into(), true);
    emu_set.options.insert("batch".into(), false);
    reg.config.emulator_settings.insert("pcsx2".into(), emu_set);
    assert_eq!(play(&reg, &g), sv(&["-fullscreen", "-fastboot", "--", iso]));
    // The console: windowed, plus an extra argument.
    let mut con = crate::emulation::options::EmuSettings::default();
    con.options.insert("fullscreen".into(), false);
    con.extra_args = "-turbo".into();
    reg.config.console_settings.insert("sony_playstation2".into(), con);
    assert_eq!(play(&reg, &g), sv(&["-nofullscreen", "-fastboot", "-turbo", "--", iso]));
    // The game: slow boot (Off adds the other side) and fullscreen typed back in.
    g.edits.emulator_options.insert("fastboot".into(), false);
    g.edits.emulator_args = "-fullscreen".into();
    assert_eq!(play(&reg, &g), sv(&["-fullscreen", "-slowboot", "-turbo", "--", iso]));
    // Play in a window wins over everything.
    let w = spec_with(&reg, &g, g.emu.as_ref().unwrap(), Some(false)).unwrap();
    assert_eq!(tail(Ok(w)), sv(&["-nofullscreen", "-slowboot", "-turbo", "--", iso]));
    // An emulator action on top: Big Picture on, its own extra word last before the ROM.
    let a = crate::model::GameAction {
        kind: crate::model::ActionKind::Emulator,
        args: "-state 1".into(),
        options: [("bigpicture".to_string(), true)].into(),
        ..Default::default()
    };
    assert_eq!(
        tail(action_spec(&reg, &g, &a, None)),
        sv(&["-fullscreen", "-slowboot", "-bigpicture", "-turbo", "-state", "1", "--", iso])
    );
}

#[test]
fn replace_arguments_and_the_insertion_point() {
    let (_t, reg) = user_machine();
    let iso = "/mnt/space1/games/ps2/Ico.iso";
    let mut g = ps2_game(iso);
    g.emu.as_mut().unwrap().folder = "f1".into();
    // The whole list: {Rom} filled in …
    let a = crate::model::GameAction {
        kind: crate::model::ActionKind::Emulator,
        replace_args: true,
        args: "-nogui {Rom}".into(),
        ..Default::default()
    };
    assert_eq!(tail(action_spec(&reg, &g, &a, None)), sv(&["-nogui", iso]));
    // … or added at the end when they don't name it.
    let b = crate::model::GameAction { args: "-nogui".into(), ..a.clone() };
    assert_eq!(tail(action_spec(&reg, &g, &b, None)), sv(&["-nogui", iso]));
    // Dolphin: extra arguments go before `-e <rom>` ({args} in its template).
    let rvz = "/mnt/space1/games/gc/Fire Emblem.rvz";
    let mut gc = Game::blank("FE");
    gc.emu = Some(emu_ref("nintendo_gamecube", rvz, &[]));
    gc.edits.emulator_args = "-d".into();
    let (_, args) = argv(spec_with(&reg, &gc, gc.emu.as_ref().unwrap(), None));
    let i = args.iter().position(|a| a == "-d").unwrap();
    assert_eq!(&args[i..], &sv(&["-d", "-e", rvz])[..]);
    // A missing emulator chosen by the action says so.
    let gone = crate::model::GameAction {
        kind: crate::model::ActionKind::Emulator,
        emulator: Some("nope".into()),
        ..Default::default()
    };
    assert!(action_spec(&reg, &g, &gone, None).unwrap_err().contains("isn't installed"));
    // A typo in typed arguments is an error, not a silent fallback.
    g.edits.emulator_args = "-x 'oops".into();
    assert!(
        action_spec(
            &reg,
            &g,
            &crate::model::GameAction { kind: crate::model::ActionKind::Emulator, ..Default::default() },
            None
        )
        .is_err()
    );
}

#[test]
fn templates_put_extra_arguments_before_value_flags() {
    // Every template whose game file follows a flag that takes it (`-e`, `-g`, `-conf` …) marks
    // where extra arguments go, so they never split the flag from its value.
    for d in super::super::defs::all() {
        for p in d.profiles {
            let w = crate::launch::split_command(p.args).unwrap();
            let Some(i) = w.iter().position(|x| super::super::options::is_rom_word(x)) else { continue };
            let before = if i > 0 { w[i - 1].trim_start_matches("{fs}").trim_start_matches("{win}") } else { "" };
            let takes_value = ["-e", "-g", "-r", "-L", "-dvd_path", "-rompath", "-conf", "-p", "--system"]
                .contains(&before)
                || before.starts_with("--system");
            if takes_value && d.id != "retroarch" && d.id != "ares" {
                assert!(w.iter().any(|x| x == "{args}"), "{}/{}: {}", d.id, p.id, p.args);
            }
        }
    }
}

#[test]
fn an_old_copy_kept_aside_is_never_the_automatic_choice() {
    let ds = |id: &str, path: &str| Emulator {
        id: id.into(),
        def: "duckstation".into(),
        name: "DuckStation".into(),
        kind: InstallKind::AppImage { path: path.into() },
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
    };
    // Found first (its folder sorts first), but a backup.
    let reg = Registry {
        emulators: vec![
            ds("duckstation", "/e/Duckstation.backup/DuckStation.AppImage"),
            ds("duckstation-2", "/e/DuckStation/DuckStation.AppImage"),
        ],
        config: EmulationConfig::detect_nothing(),
        home: "/home/u".into(),
    };
    let (e, _) = choose(&reg, "sony_playstation", Path::new("/r/crash.chd"), None, None, None).expect("an emulator");
    assert_eq!(e.id, "duckstation-2");
    // Picked by the user: theirs, old or not.
    let (e, _) = choose(&reg, "sony_playstation", Path::new("/r/crash.chd"), Some("duckstation"), None, None).unwrap();
    assert_eq!(e.id, "duckstation");
    assert!(reg.emulators[0].looks_old() && !reg.emulators[1].looks_old());
}

pub(crate) const STEAM_RA: &str = "/l/steamapps/common/RetroArch";
pub(crate) const SNIPER_RUN: &str = "/l/steamapps/common/SteamLinuxRuntime_sniper/run";

/// Steam's RetroArch with the snes9x core, starting with `run`.
pub(crate) fn steam_retroarch(run: detect::SteamRun) -> Emulator {
    let kind = InstallKind::Steam {
        path: format!("{STEAM_RA}/retroarch").into(),
        appid: 1_118_310,
        root: "/home/u/.local/share/Steam".into(),
        run,
    };
    Emulator {
        cores: vec![format!("{STEAM_RA}/cores/snes9x_libretro.so").into()],
        name: "RetroArch".into(),
        ..emu("retroarch-steam", "retroarch", kind)
    }
}

pub(crate) fn sniper() -> detect::SteamRun {
    detect::SteamRun::Container { run: SNIPER_RUN.into(), label: "Steam Linux Runtime 3.0" }
}

/// What Steam's RetroArch starts with: Steam's own variables.
fn steam_env() -> Vec<(String, String)> {
    crate::test_support::ev(&[
        ("SteamAppId", "1118310"),
        ("SteamGameId", "1118310"),
        ("STEAM_COMPAT_APP_ID", "1118310"),
        ("STEAM_COMPAT_INSTALL_PATH", STEAM_RA),
        ("STEAM_COMPAT_CLIENT_INSTALL_PATH", "/home/u/.local/share/Steam"),
    ])
}

fn snes(rom: &str) -> EmuRef {
    EmuRef { platform: "nintendo_super_nes".into(), rom: rom.into(), ..Default::default() }
}

#[test]
fn steams_retroarch_starts_in_its_runtime_from_its_folder() {
    let rom = "/home/u/ROMs/snes/It's a Game (USA).sfc";
    let core = format!("{STEAM_RA}/cores/snes9x_libretro.so");
    let script = format!("{STEAM_RA}/retroarch.sh");
    let spec = |emu: &Emulator, p: &Profile| build_spec_opts(&reg_of(vec![emu.clone()]), emu, p, &snes(rom), true);
    let ra = steam_retroarch(sniper());
    let reg = reg_of(vec![ra.clone()]);
    let (e, p) = choose(&reg, "nintendo_super_nes", Path::new(rom), None, None, None).unwrap();
    assert_eq!(
        spec(&e, &p),
        Some(LaunchSpec::Command {
            program: SNIPER_RUN.into(),
            args: sv(&["--", &script, "-f", "-L", &core, rom]),
            cwd: Some(STEAM_RA.into()),
            env: steam_env(),
        })
    );
    // Scout: its run.sh, no "--".
    let scout = "/l/steamapps/common/SteamLinuxRuntime/steam-runtime/run.sh";
    let e2 = steam_retroarch(detect::SteamRun::Scout { run_sh: scout.into() });
    assert_eq!(
        spec(&e2, &p),
        Some(LaunchSpec::Command {
            program: scout.into(),
            args: sv(&[&script, "-f", "-L", &core, rom]),
            cwd: Some(STEAM_RA.into()),
            env: steam_env(),
        })
    );
    // Opening it: its menu, the same way.
    assert_eq!(
        open_spec(&ra),
        LaunchSpec::Command {
            program: SNIPER_RUN.into(),
            args: sv(&["--", &script, "--menu"]),
            cwd: Some(STEAM_RA.into()),
            env: steam_env(),
        }
    );
    // A profile's working folder can't move it: the script starts ./retroarch.
    let mut p2 = p.clone();
    p2.cwd = "/x".into();
    let Some(LaunchSpec::Command { cwd, .. }) = spec(&e, &p2) else { panic!() };
    assert_eq!(cwd.as_deref(), Some(Path::new(STEAM_RA)));
    // Regression guard: a profile with its own program runs just that, as before.
    let mut own = p.clone();
    own.program = Some("/opt/ra-test/retroarch".into());
    let Some(LaunchSpec::Command { program, args, env, .. }) = spec(&e, &own) else { panic!() };
    assert_eq!((program.as_str(), args[0].as_str(), env.len()), ("/opt/ra-test/retroarch", "-f", 0));
}

/// Steam's RetroArch that can't start: its runtime `why`.
fn steam_retroarch_without(why: crate::scan::steam::runtime::NoRuntime) -> Emulator {
    let mut e = steam_retroarch(detect::SteamRun::Unusable(why));
    e.problem = detect::Problem::of(&e.kind);
    e
}

#[test]
fn steams_retroarch_without_its_runtime_is_never_used_quietly() {
    use crate::scan::steam::runtime::{NoRuntime, tool_named};
    let ra = steam_retroarch_without(NoRuntime::Missing(tool_named("sniper").unwrap()));
    assert_eq!(
        ra.problem,
        Some(detect::Problem::NeedsSteamRuntime { label: "Steam Linux Runtime 3.0", appid: 1_628_350 })
    );
    // A Flatpak RetroArch with the same core is chosen instead.
    let flatpak = Emulator {
        cores: vec!["/f/snes9x_libretro.so".into()],
        ..emu("retroarch-flatpak", "retroarch", InstallKind::Flatpak { app_id: "org.libretro.RetroArch".into() })
    };
    let mut reg = reg_of(vec![ra.clone(), flatpak]);
    assert_eq!(chosen(&reg, "nintendo_super_nes", "/r/a.sfc"), Some(("retroarch-flatpak".into(), "snes9x".into())));
    // Alone, nothing is chosen, and Play says why in plain words.
    reg.emulators.truncate(1);
    assert_eq!(chosen(&reg, "nintendo_super_nes", "/r/a.sfc"), None);
    let mut game = Game::blank("Super Metroid");
    game.emu = Some(snes("/r/a.sfc"));
    assert_eq!(
        missing_reason_with(Some(&reg), &game).as_deref(),
        Some(
            "RetroArch (Steam) needs Steam Linux Runtime 3.0, which isn't installed. Start RetroArch once from Steam and Steam installs it."
        )
    );
    // A command an older scan stored (Steam's RetroArch started bare) isn't used instead.
    game.launch = Some(LaunchSpec::Command {
        program: format!("{STEAM_RA}/retroarch"),
        args: vec!["/r/a.sfc".into()],
        cwd: None,
        env: vec![],
    });
    assert!(no_fallback_with(Some(&reg), &game));
    assert!(!no_fallback_with(None, &game), "nothing published yet: the stored one");
    // Picked for the console: still not swapped for another one.
    let mut reg = reg_of(vec![ra.clone(), reg.emulators[0].clone()]);
    reg.emulators[1].id = "other".into();
    reg.emulators[1].problem = None;
    reg.config.platform_emulator.insert("nintendo_super_nes".into(), "retroarch-steam".into());
    assert_eq!(chosen(&reg, "nintendo_super_nes", "/r/a.sfc"), None);
    assert!(missing_reason_with(Some(&reg), &game).unwrap().contains("needs Steam Linux Runtime 3.0"));
    // A runtime Lodestar doesn't know.
    let odd = steam_retroarch_without(NoRuntime::Unknown("steamrt9".into()));
    assert_eq!(
        odd.problem.as_ref().unwrap().message("RetroArch", None),
        "Needs a Steam runtime Lodestar doesn't know yet (steamrt9)."
    );
}

#[test]
fn a_rom_folder_outside_home_is_given_to_steams_runtime() {
    let ra = steam_retroarch(sniper());
    let reg = reg_of(vec![ra.clone()]);
    let share = |rom: &str| -> Result<Option<String>, String> {
        let e = snes(rom);
        let (emu, p) = choose(&reg, "nintendo_super_nes", Path::new(rom), None, None, None).unwrap();
        build(&reg, &emu, &p, &e, &BuildOpts::default()).map(|s| match s {
            LaunchSpec::Command { env, .. } => {
                env.into_iter().find(|(k, _)| k == "PRESSURE_VESSEL_FILESYSTEMS_RW").map(|(_, v)| v)
            }
            other => panic!("{other:?}"),
        })
    };
    // Another drive (the container shares /mnt itself; sharing it again does no harm).
    assert_eq!(share("/var/tmp/SteamLibrary/roms/a.sfc"), Ok(Some("/var/tmp/SteamLibrary/roms".into())));
    // In the home folder: the container sees it already.
    assert_eq!(share("/home/u/ROMs/snes/a.sfc"), Ok(None));
    // Another user's folder that only starts with the same letters.
    assert_eq!(share("/home/u2/ROMs/a.sfc"), Ok(Some("/home/u2/ROMs".into())));
    // A ':' can't go into the variable: a plain reason instead of a launch that can't see it.
    let why = share("/srv/Games: Best Of/a.sfc").unwrap_err();
    assert_eq!(why, "Steam's runtime can't be given a folder whose name contains ':' (/srv/Games: Best Of)");
    let mut game = Game::blank("A");
    game.emu = Some(snes("/srv/Games: Best Of/a.sfc"));
    assert_eq!(missing_reason_with(Some(&reg), &game), Some(format!("{why}.")));
    game.emu = Some(snes("/home/u/ROMs/a.sfc"));
    assert_eq!(missing_reason_with(Some(&reg), &game), None);
    // Scout runs no container: nothing to share.
    let scout = steam_retroarch(detect::SteamRun::Scout { run_sh: "/s/run.sh".into() });
    let reg = reg_of(vec![scout.clone()]);
    let (emu, p) = choose(&reg, "nintendo_super_nes", Path::new("/var/tmp/a.sfc"), None, None, None).unwrap();
    let Ok(LaunchSpec::Command { env, .. }) = build(&reg, &emu, &p, &snes("/var/tmp/a.sfc"), &BuildOpts::default())
    else {
        panic!()
    };
    assert!(!env.iter().any(|(k, _)| k == "PRESSURE_VESSEL_FILESYSTEMS_RW"));
}

/// Settings names an emulator's own folders from what the last scan remembered, read when the
/// emulators are looked for (`look`, what `refresh` publishes): a start without a scan still
/// shows them.
#[test]
fn labels_of_remembered_folders_are_known_without_a_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let folder = home.join("Applications/rpcs3-labels-test.AppImage.home/.config/rpcs3/dev_hdd0/game");
    let label = "RPCS3's installed games (rpcs3-labels-test.AppImage)";
    let remembered = serde_json::json!({ "version": 1, "roots": [
        { "path": folder, "id": "auto-labels-test", "auto": true, "games": 1, "in_emulator": true, "label": label }
    ]});
    write_file(&tmp.path().join("data/emulation/roots.json"), remembered.to_string());
    let mut ctx = crate::scan::desktop::test_support::ctx(&home);
    ctx.data_dir = tmp.path().join("data");
    ctx.emulation.emulator_dirs_checked = true;
    assert_eq!(root_label(&folder), None);
    let (reg, _) = look(&ctx);
    assert!(reg.emulators.is_empty(), "nothing looked for on this machine");
    assert_eq!(root_label(&folder).as_deref(), Some(label));
}

#[test]
fn a_file_the_user_chose_starts_until_it_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("ps2");
    let (d1, d2) = (dir.join("Game (USA) (Disc 1).iso"), dir.join("Game (USA) (Disc 2).iso"));
    write_file(&d1, b"disc one");
    write_file(&d2, b"disc two");
    // PCSX2 opens no playlist: Play starts disc 1 unless told otherwise.
    let reg = reg_of(vec![emu("pcsx2", "pcsx2", bin("/usr/bin/pcsx2-qt"))]);
    let mut g = Game::blank("Game");
    g.install_dir = Some(dir.clone());
    g.emu = Some(EmuRef {
        platform: "sony_playstation2".into(),
        rom: d1.clone(),
        files: vec![d2.clone()],
        ..Default::default()
    });
    let e = g.emu.clone().unwrap();
    let last = |g: &Game| argv(spec_with(&reg, g, &e, None)).1.last().cloned().unwrap();
    assert_eq!(last(&g), d1.to_string_lossy());
    // Stored inside the game's folder as {InstallDir}/…, like the ROM list.
    g.edits.start_file = Some(crate::emulation::roms::stored(&d2, g.install_dir.as_deref()));
    assert_eq!(g.edits.start_file.as_deref(), Some("{InstallDir}/Game (USA) (Disc 2).iso"));
    assert_eq!(last(&g), d2.to_string_lossy());
    // A file that isn't one of the game's is never started.
    g.edits.start_file = Some("/elsewhere/Other.iso".into());
    assert_eq!(last(&g), d1.to_string_lossy());
    // The chosen file is gone: Lodestar picks again.
    g.edits.start_file = Some(d2.to_string_lossy().into_owned());
    std::fs::remove_file(&d2).unwrap();
    rewarm_facts();
    assert_eq!(last(&g), d1.to_string_lossy());
}

/// A cue sheet with one of its files missing doesn't load in the emulator: Play says which.
/// A user's playlist missing a disc still starts, as it is.
#[test]
fn a_sheet_missing_some_of_its_files_says_which() {
    let tmp = tempfile::tempdir().unwrap();
    let (cue, t1) = (tmp.path().join("Wipeout XL (USA).cue"), tmp.path().join("Wipeout XL (USA) (Track 01).bin"));
    write_file(
        &cue,
        "FILE \"Wipeout XL (USA) (Track 01).bin\" BINARY\nFILE \"Wipeout XL (USA) (Track 02).bin\" BINARY\n",
    );
    write_file(&t1, b"data");
    let e = EmuRef { platform: "sony_playstation".into(), rom: cue, files: vec![t1.clone()], ..Default::default() };
    let why = unplayable_ref(&e).expect("a reason");
    assert!(why.starts_with("Its .cue file lists \"Wipeout XL (USA) (Track 02).bin\", which isn't there."), "{why}");
    let m3u = tmp.path().join("Wipeout XL (USA).m3u");
    write_file(&m3u, "Wipeout XL (USA) (Track 01).bin\nWipeout XL (USA) (Disc 2).cue\n");
    let e = EmuRef { platform: "sony_playstation".into(), rom: m3u, files: vec![t1], ..Default::default() };
    assert_eq!(unplayable_ref(&e), None);
}

/// A game the scan found only DLC of doesn't start, saying why, until the user chooses a file.
#[test]
fn only_add_ons_start_once_the_user_chooses_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("switch");
    let (a, b) = (dir.join("Splatoon 3 [DLC Side Order].nsp"), dir.join("Splatoon 3 [DLC Expansion Pass].nsp"));
    write_file(&a, b"dlc");
    write_file(&b, b"dlc");
    let reg = reg_of(vec![emu("ryujinx", "ryujinx", bin("/usr/bin/ryujinx"))]);
    let mut g = Game::blank("Splatoon 3");
    g.emu = Some(EmuRef {
        platform: "nintendo_switch".into(),
        rom: a.clone(),
        files: vec![b.clone()],
        dlc: vec![a.clone(), b.clone()],
        ..Default::default()
    });
    let e = g.emu.clone().unwrap();
    assert!(spec_with(&reg, &g, &e, None).is_none());
    assert!(unplayable_with(Some(&reg), &g).is_some_and(|why| why.starts_with("Only DLC")));
    assert_eq!(play_file_with(&reg, &g), None, "no file is marked as the one Play starts");
    g.edits.start_file = Some(b.to_string_lossy().into_owned());
    assert_eq!(unplayable_with(Some(&reg), &g), None);
    assert_eq!(argv(spec_with(&reg, &g, &e, None)).1.last().cloned().unwrap(), b.to_string_lossy());
    // The game file found later: Play starts it, not the DLC chosen before.
    let game = dir.join("Splatoon 3 (USA).xci");
    write_file(&game, b"game");
    g.emu = Some(EmuRef { rom: game.clone(), files: vec![a.clone(), b.clone()], ..e });
    let e = g.emu.clone().unwrap();
    assert_eq!(crate::emulation::roms::start_file(&g, &e), None);
    assert_eq!(argv(spec_with(&reg, &g, &e, None)).1.last().cloned().unwrap(), game.to_string_lossy());
    assert_eq!(play_file_with(&reg, &g).map(|(f, _)| f), Some(game));
}

/// The user's own m3u starts with an emulator that opens one; one that doesn't starts disc 1.
#[test]
fn an_m3u_starts_only_with_emulators_that_open_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dc");
    let m3u = dir.join("Shenmue (USA).m3u");
    let mut files = vec![];
    for d in 1..=2 {
        let gdi = dir.join(format!("Shenmue (USA) (Disc {d}).gdi"));
        let track = dir.join(format!("Shenmue (USA) (Disc {d}) (Track 01).bin"));
        write_file(&gdi, format!("1\n1 0 4 2352 \"{}\" 0\n", track.file_name().unwrap().to_string_lossy()));
        write_file(&track, b"x");
        files.extend([gdi, track]);
    }
    write_file(&m3u, "Shenmue (USA) (Disc 1).gdi\nShenmue (USA) (Disc 2).gdi\n");
    let e = EmuRef { platform: "sega_dreamcast".into(), rom: m3u.clone(), files: files.clone(), ..Default::default() };
    let started = |emulator: Emulator| {
        let reg = reg_of(vec![emulator]);
        let (x, p) = choose(&reg, "sega_dreamcast", &m3u, None, None, None).unwrap();
        argv(build_spec(&reg, &x, &p, &e)).1.last().cloned().unwrap()
    };
    assert_eq!(started(emu("flycast", "flycast", bin("/usr/bin/flycast"))), files[0].to_string_lossy());
    assert_eq!(started(retroarch(&["flycast"])), m3u.to_string_lossy());
}

/// Cue sheets with their bins, on disk.
fn cue_discs(dir: &Path, stem: &str, discs: std::ops::RangeInclusive<u32>) {
    for d in discs {
        let name = format!("{stem} (Disc {d})");
        write_file(&dir.join(format!("{name}.bin")), b"data");
        write_file(&dir.join(format!("{name}.cue")), format!("FILE \"{name}.bin\" BINARY\n").as_bytes());
    }
}

#[test]
fn every_disc_is_reached_through_a_playlist_or_play_asks() {
    use crate::emulation::discs::{self, Plan};
    let (t, reg) = user_machine();
    let games = t.path().join("games");
    cue_discs(&games.join("ps1"), "Final Fantasy VII (USA)", 1..=3);
    let ff = |d: u32, ext: &str| {
        games.join(format!("ps1/Final Fantasy VII (USA) (Disc {d}).{ext}")).to_string_lossy().into_owned()
    };
    let mut e = emu_ref("sony_playstation", &ff(1, "cue"), &[&ff(1, "bin"), &ff(2, "cue"), &ff(2, "bin")]);
    e.files.extend([PathBuf::from(ff(3, "cue")), PathBuf::from(ff(3, "bin"))]);
    // A disc whose files are gone isn't listed (Dolphin starts no playlist with a missing file).
    e.files.push(PathBuf::from(ff(4, "cue")));
    let (program, args) = command(&reg, &e, true);
    assert_eq!(program, "flatpak");
    let root = discs::playlist_root();
    assert!(args.contains(&format!("--filesystem={}:ro", root.display())), "{args:?}");
    let m3u = PathBuf::from(args.last().unwrap());
    assert!(m3u.starts_with(&root));
    assert_eq!(m3u.file_name().unwrap(), "Final Fantasy VII (USA) (Disc 1).m3u", "named like disc 1 (its saves)");
    let text = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert_eq!(text(&m3u), format!("{}\n{}\n{}\n", ff(1, "cue"), ff(2, "cue"), ff(3, "cue")));
    // The set changes: the playlist follows.
    e.files.truncate(3);
    let two = Plan::Playlist(vec![ff(1, "cue").into(), ff(2, "cue").into()]);
    let (emu, prof) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(discs::plan(&reg, &emu, &prof, &e), two);
    // Edit > Installation says the first disc starts with all the others.
    let game = |e: &EmuRef| Game { emu: Some(e.clone()), ..Game::blank("x") };
    assert_eq!(play_file_with(&reg, &game(&e)), Some((ff(1, "cue").into(), true)));
    assert_eq!(PathBuf::from(command(&reg, &e, true).1.last().unwrap()), m3u);
    assert_eq!(text(&m3u), format!("{}\n{}\n", ff(1, "cue"), ff(2, "cue")));

    // PCSX2 opens no playlist: Play starts disc 1 and asks.
    let x = |d: u32| games.join(format!("ps2/Xenosaga Episode II (USA) (Disc {d}).iso")).to_string_lossy().into_owned();
    for d in 1..=2 {
        write_file(Path::new(&x(d)), b"iso");
    }
    let e = emu_ref("sony_playstation2", &x(1), &[&x(2)]);
    assert_eq!(command(&reg, &e, true).1.last().unwrap(), &x(1));
    let (emu, prof) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(discs::plan(&reg, &emu, &prof, &e), Plan::Ask(vec![(1, x(1).into()), (2, x(2).into())]));

    // Disc 1 named without its number is the first disc.
    let re = |s: &str| games.join(format!("gc/Resident Evil 4 (USA){s}.iso")).to_string_lossy().into_owned();
    for s in ["", " (Disc 2)"] {
        write_file(Path::new(&re(s)), b"iso");
    }
    let e = emu_ref("nintendo_gamecube", &re(""), &[&re(" (Disc 2)")]);
    let (emu, prof) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(discs::plan(&reg, &emu, &prof, &e), Plan::Playlist(vec![re("").into(), re(" (Disc 2)").into()]));
    // A USB loader's folder: game.iso and disc2.iso.
    let tos = |f: &str| games.join("gc/Tales of Symphonia [GQSE01]").join(f).to_string_lossy().into_owned();
    for f in ["game.iso", "disc2.iso"] {
        write_file(Path::new(&tos(f)), b"iso");
    }
    let e = emu_ref("nintendo_gamecube", &tos("game.iso"), &[&tos("disc2.iso")]);
    assert_eq!(
        discs::plan(&reg, &emu, &prof, &e),
        Plan::Playlist(vec![tos("game.iso").into(), tos("disc2.iso").into()])
    );

    // A game kept with its own playlist starts that, as it is.
    let own = games.join("ps1/Final Fantasy VII (USA).m3u").to_string_lossy().into_owned();
    write_file(Path::new(&own), format!("{}\n{}\n", ff(1, "cue"), ff(2, "cue")));
    let e = emu_ref("sony_playstation", &own, &[&ff(1, "cue"), &ff(2, "cue")]);
    assert_eq!(command(&reg, &e, true).1.last().unwrap(), &own);
    let xenosaga = emu_ref("sony_playstation2", &x(1), &[&x(2)]);
    assert_eq!(play_file_with(&reg, &game(&xenosaga)), Some((x(1).into(), false)));
    // Also where the emulator lists .m3u after its disc images.
    let bk = |d: u32| games.join(format!("gc/Baten Kaitos (USA) (Disc {d}).iso")).to_string_lossy().into_owned();
    let own = games.join("gc/Baten Kaitos (USA).m3u").to_string_lossy().into_owned();
    for d in 1..=2 {
        write_file(Path::new(&bk(d)), b"iso");
    }
    write_file(Path::new(&own), format!("{}\n{}\n", bk(1), bk(2)));
    let e = emu_ref("nintendo_gamecube", &own, &[&bk(1), &bk(2)]);
    assert_eq!(command(&reg, &e, true).1.last().unwrap(), &own);
}

#[test]
fn a_disc_whose_cue_is_gone_since_the_scan_starts_from_its_bin() {
    use crate::emulation::discs::{self, Plan};
    let (t, reg) = user_machine();
    let dir = t.path().join("games/ps1");
    cue_discs(&dir, "Final Fantasy VII (USA)", 1..=2);
    let ff = |d: u32, ext: &str| dir.join(format!("Final Fantasy VII (USA) (Disc {d}).{ext}"));
    std::fs::remove_file(ff(2, "cue")).unwrap();
    let s = |p: PathBuf| p.to_string_lossy().into_owned();
    let e = emu_ref("sony_playstation", &s(ff(1, "cue")), &[&s(ff(1, "bin")), &s(ff(2, "cue")), &s(ff(2, "bin"))]);
    let (emu, prof) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(discs::plan(&reg, &emu, &prof, &e), Plan::Playlist(vec![ff(1, "cue"), ff(2, "bin")]));
}

/// RetroArch cores read Lodestar's playlist only where RetroArch keeps saves in its own folders:
/// next to the playlist they would not be found.
#[test]
fn retroarch_gets_a_playlist_only_when_it_keeps_saves_in_its_own_folders() {
    use crate::emulation::discs::{self, Plan};
    let cfg = |text: &str| {
        let tmp = tempfile::tempdir().unwrap();
        write_file(&tmp.path().join(".config/retroarch/retroarch.cfg"), text);
        let reg = Registry {
            emulators: vec![retroarch(&["mednafen_psx_hw"])],
            config: EmulationConfig::default(),
            home: tmp.path().into(),
        };
        cue_discs(&tmp.path().join("g"), "X (USA)", 1..=2);
        let disc = |d: u32| tmp.path().join(format!("g/X (USA) (Disc {d}).cue")).to_string_lossy().into_owned();
        let e = emu_ref("sony_playstation", &disc(1), &[&disc(2)]);
        let (emu, prof) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
        matches!(discs::plan(&reg, &emu, &prof, &e), Plan::Playlist(_))
    };
    let own =
        "savefile_directory = \"~/.config/retroarch/saves\"\nsavestate_directory = \"~/.config/retroarch/states\"\n";
    assert!(cfg(own));
    assert!(!cfg("savefile_directory = \"default\"\n"));
    assert!(!cfg(&format!("{own}savefiles_in_content_dir = \"true\"\n")));
    assert!(!cfg(&format!("{own}sort_savefiles_by_content_enable = \"true\"\n")));
}

#[test]
fn a_cue_listing_its_files_by_other_names_starts_corrected_or_says_which() {
    let tmp = tempfile::tempdir().unwrap();
    let psx = tmp.path().join("psx");
    let rr = "Ridge Racer Type 4 (USA)";
    let cue = psx.join(format!("{rr}.cue"));
    let bins = [psx.join(format!("{rr} (Track 01).bin")), psx.join(format!("{rr} (Track 02).bin"))];
    for b in &bins {
        write_file(b, b"bin");
    }
    write_file(&cue, format!("FILE \"{rr} (Track 1).bin\" BINARY\nFILE\t\"{rr} (Track 2).bin\"\tBINARY\n"));
    let e =
        EmuRef { platform: "sony_playstation".into(), rom: cue.clone(), files: bins.to_vec(), ..Default::default() };
    assert_eq!(renamed_tracks(&cue).len(), 2);
    // Mednafen opens a sheet's files by the names it lists only.
    let reg = reg_of(vec![emu("mednafen", "mednafen", bin("/usr/bin/mednafen"))]);
    let (x, p) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(unplayable_ref(&e), None, "the files are all there");
    assert_eq!(
        unplayable_for(&reg, Some((&x, &p)), &e).as_deref(),
        Some(
            "Its .cue file lists \"Ridge Racer Type 4 (USA) (Track 1).bin\", but the file is named \"Ridge Racer \
             Type 4 (USA) (Track 01).bin\" (and 1 more name like it). Correct the names in the .cue file, then scan \
             again."
        )
    );
    // DuckStation opens full paths: it starts a corrected copy in Lodestar's cache.
    let reg = reg_of(vec![emu("duckstation", "duckstation", bin("/usr/bin/duckstation-qt"))]);
    let (x, p) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    assert_eq!(unplayable_for(&reg, Some((&x, &p)), &e), None);
    let copy = PathBuf::from(argv(build_spec(&reg, &x, &p, &e)).1.last().unwrap());
    assert!(copy.starts_with(crate::emulation::discs::playlist_root()), "{copy:?}");
    assert_eq!(copy.file_name(), cue.file_name());
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        format!("FILE \"{}\" BINARY\nFILE \"{}\" BINARY\n", bins[0].display(), bins[1].display())
    );
    assert_eq!(std::fs::read_to_string(&cue).unwrap().lines().count(), 2, "the user's own cue is left as it is");
    // A cue whose names are the files' own starts as it is.
    let tr = psx.join("Tomb Raider (USA).cue");
    write_file(&psx.join("Tomb Raider (USA).bin"), b"bin");
    write_file(&tr, "FILE \"Tomb Raider (USA).bin\" BINARY\n");
    let e = EmuRef { rom: tr.clone(), files: vec![psx.join("Tomb Raider (USA).bin")], ..e };
    assert!(renamed_tracks(&tr).is_empty());
    assert_eq!(unplayable_for(&reg, Some((&x, &p)), &e), None);
    assert_eq!(argv(build_spec(&reg, &x, &p, &e)).1.last().map(PathBuf::from), Some(tr));
}

/// Discs kept as `CD1/Game.cue` and `CD2/Game.cue` each get a corrected copy of their own: the
/// playlist lists both discs, each copy its own disc's file.
#[test]
fn discs_whose_cues_share_a_name_keep_their_own_corrected_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let set = tmp.path().join("psx/Parasite Eve (USA)");
    let (cues, bins): (Vec<PathBuf>, Vec<PathBuf>) = (1..=2)
        .map(|d| (set.join(format!("CD{d}/Parasite Eve.cue")), set.join(format!("CD{d}/Parasite Eve.bin"))))
        .unzip();
    for (cue, bin) in cues.iter().zip(&bins) {
        write_file(bin, b"bin");
        write_file(cue, "FILE \"PARASITE EVE.BIN\" BINARY\n");
    }
    let e = EmuRef {
        platform: "sony_playstation".into(),
        rom: cues[0].clone(),
        files: vec![bins[0].clone(), cues[1].clone(), bins[1].clone()],
        ..Default::default()
    };
    let reg = reg_of(vec![emu("duckstation", "duckstation", bin("/usr/bin/duckstation-qt"))]);
    let (x, p) = choose(&reg, &e.platform, &e.rom, None, None, None).unwrap();
    let playlist = PathBuf::from(argv(build_spec(&reg, &x, &p, &e)).1.last().unwrap());
    let copies: Vec<PathBuf> = std::fs::read_to_string(&playlist).unwrap().lines().map(PathBuf::from).collect();
    assert_eq!(copies.len(), 2);
    assert_ne!(copies[0], copies[1]);
    for (copy, bin) in copies.iter().zip(&bins) {
        assert_eq!(copy.file_name(), cues[0].file_name());
        assert_eq!(std::fs::read_to_string(copy).unwrap(), format!("FILE \"{}\" BINARY\n", bin.display()));
    }
}
