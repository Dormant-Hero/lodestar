use super::*;
use std::fs;

fn write(p: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    p.to_path_buf()
}

fn emulator(kind: InstallKind) -> Emulator {
    Emulator {
        id: "retroarch".into(),
        def: "retroarch".into(),
        name: "RetroArch".into(),
        kind,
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

fn program(path: PathBuf) -> Emulator {
    emulator(InstallKind::Binary { path })
}

/// Steam's copy.
fn steams(path: PathBuf) -> Emulator {
    let run = crate::emulation::detect::SteamRun::WindowsBuild;
    emulator(InstallKind::Steam { path, appid: 1118310, root: "/steam".into(), run })
}

/// A home folder with a RetroArch started from PATH, its own folder and a ROM.
struct Home {
    _t: tempfile::TempDir,
    home: PathBuf,
    own: PathBuf,
    rom: PathBuf,
    emu: Emulator,
}

fn home() -> Home {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap().join("home");
    let own = home.join(".config/retroarch");
    fs::create_dir_all(own.join("saves")).unwrap();
    let rom = write(&home.join("roms/gba/Quest.gba"), "rom");
    Home { _t: t, own, rom, emu: program("/usr/bin/retroarch".into()), home }
}

impl Home {
    fn cfg(&self, text: &str) {
        write(&self.own.join("retroarch.cfg"), text);
    }
    fn filing(&self) -> Filing {
        Filing::of(&self.emu, &self.home, "mGBA", &self.rom)
    }
}

#[test]
fn without_settings_saves_are_in_its_own_folder_by_core() {
    let h = home();
    let f = h.filing();
    let usual = Filing {
        folder: h.own.join("saves"),
        beside_rom: false,
        by_rom_folder: false,
        by_core: true,
        away: false,
        loads_state: false,
    };
    assert_eq!(f, usual);
    // Its own folder too when the setting says "default" or nothing.
    for v in ["default", "", "~/.config/retroarch/saves"] {
        h.cfg(&format!("savefile_directory = \"{v}\"\n"));
        assert_eq!(h.filing(), f, "{v:?}");
    }
    // And when it names one that isn't there, but that is said: its drive may not be connected.
    for v in ["/not/there", "~/not/there"] {
        h.cfg(&format!("savefile_directory = \"{v}\"\n"));
        assert_eq!(h.filing(), Filing { away: true, ..f.clone() }, "{v:?}");
    }
    h.cfg("savefile_directory = \"/not/there\"\nsavefiles_in_content_dir = \"true\"\n");
    assert!(!h.filing().away, "not used");
}

/// RetroArch on Linux reads the settings in its config folder; Steam's copy, those beside it.
#[test]
fn settings_beside_the_program_count_only_for_steams_copy() {
    let h = home();
    let dir = h.home.join("src/RetroArch");
    let exe = write(&dir.join("retroarch"), "");
    fs::create_dir_all(dir.join("config")).unwrap();
    write(&dir.join("retroarch.cfg"), "sort_savefiles_enable = \"false\"\n");
    let built = Filing::of(&program(exe.clone()), &h.home, "mGBA", &h.rom);
    assert_eq!((built.folder, built.by_core), (h.own.join("saves"), true));
    write(&h.home.join(".retroarch.cfg"), "sort_savefiles_by_content_enable = \"true\"\n");
    assert!(Filing::of(&program(exe.clone()), &h.home, "mGBA", &h.rom).by_rom_folder, "the old place");
    h.cfg("");
    assert!(!Filing::of(&program(exe.clone()), &h.home, "mGBA", &h.rom).by_rom_folder);
    let steam = Filing::of(&steams(exe), &h.home, "mGBA", &h.rom);
    assert_eq!((steam.folder, steam.by_core), (dir.join("saves"), false), "its built-in folders are there too");
}

#[test]
fn every_way_of_filing_saves() {
    let h = home();
    let saves = h.home.join("My Saves");
    let roms = h.home.join("roms/gba");
    for d in ["mGBA", "gba/mGBA", "gba"] {
        fs::create_dir_all(saves.join(d)).unwrap();
        fs::create_dir_all(roms.join(d)).unwrap();
    }
    for (beside, by_rom, by_core, want) in [
        (false, false, false, saves.clone()),
        (false, false, true, saves.join("mGBA")),
        (false, true, false, saves.join("gba")),
        (false, true, true, saves.join("gba/mGBA")),
        (true, false, false, roms.clone()),
        (true, false, true, roms.join("mGBA")),
        (true, true, true, roms.join("gba/mGBA")),
    ] {
        h.cfg(&format!(
            "savefile_directory = \"~/My Saves\"\nsavefiles_in_content_dir = \"{beside}\"\n\
             sort_savefiles_by_content_enable = \"{by_rom}\"\nsort_savefiles_enable = \"{by_core}\"\n"
        ));
        assert_eq!(h.filing().dir("mGBA", &h.rom), Some(want), "{beside} {by_rom} {by_core}");
    }
    // One RetroArch hasn't made yet, and none of them there.
    h.cfg("savefile_directory = \"~/My Saves\"\n");
    assert_eq!(h.filing().dir("Gambatte", &h.rom), Some(saves.join("Gambatte")));
    let f = h.filing();
    fs::remove_dir_all(&saves).unwrap();
    assert_eq!(f.dir("mGBA", &h.rom), Some(saves.join("mGBA")));
}

#[test]
fn overrides_count_core_then_folder_then_game() {
    let h = home();
    let at = |n: &str| h.home.join(n);
    for d in ["main", "core", "folder", "game"] {
        fs::create_dir_all(at(d)).unwrap();
    }
    let set = |d: &str| format!("savefile_directory = \"~/{d}\"\n");
    h.cfg(&set("main"));
    let over = h.own.join("config/mGBA");
    write(&over.join("mGBA.cfg"), &format!("{}sort_savefiles_enable = \"false\"\n", set("core")));
    assert_eq!((h.filing().folder, h.filing().by_core), (at("core"), false));
    write(&over.join("gba.cfg"), &set("folder"));
    assert_eq!((h.filing().folder, h.filing().by_core), (at("folder"), false));
    write(&over.join("Quest.cfg"), &set("game"));
    assert_eq!(h.filing().folder, at("game"));
    // One naming a folder that isn't there leaves the one before.
    write(&over.join("Quest.cfg"), &set("gone"));
    assert_eq!(h.filing().folder, at("folder"));
    // Another core's, another game's: not this one's.
    assert_eq!(Filing::of(&h.emu, &h.home, "Gambatte", &h.rom).folder, at("main"));
    // Turned off.
    h.cfg(&format!("{}auto_overrides_enable = \"false\"\n", set("main")));
    assert_eq!(h.filing().folder, at("main"));
    // Kept elsewhere; "default" is the folder of the settings file itself.
    h.cfg(&format!("{}rgui_config_directory = \"~/overrides\"\n", set("main")));
    assert_eq!(h.filing().folder, at("main"));
    write(&at("overrides/mGBA/mGBA.cfg"), &set("core"));
    assert_eq!(h.filing().folder, at("core"));
    h.cfg(&format!("{}rgui_config_directory = \"default\"\n", set("main")));
    write(&h.own.join("mGBA/mGBA.cfg"), &set("game"));
    assert_eq!(h.filing().folder, at("game"));
}

#[test]
fn each_kind_of_install_has_its_own_folders() {
    let h = home();
    let started = &h.rom;
    // Flatpak.
    let app = h.home.join(".var/app/org.libretro.RetroArch/config/retroarch");
    let flatpak = emulator(InstallKind::Flatpak { app_id: "org.libretro.RetroArch".into() });
    write(&app.join("retroarch.cfg"), "savefile_directory = \":/saves\"\n");
    assert_eq!(Filing::of(&flatpak, &h.home, "mGBA", started).folder, app.join("saves"), "`:` is inside the Flatpak");
    // Steam's copy: everything beside the program, which `:` stands for.
    let dir = h.home.join("Steam/common/RetroArch");
    let exe = write(&dir.join("retroarch"), "");
    fs::create_dir_all(dir.join("saves")).unwrap();
    write(&dir.join("retroarch.cfg"), "savefile_directory = \":/saves\"\nrgui_config_directory = \":/config\"\n");
    write(&dir.join("config/mGBA/mGBA.cfg"), "sort_savefiles_enable = \"false\"\n");
    let steam = Filing::of(&steams(exe), &h.home, "mGBA", started);
    assert_eq!((steam.folder, steam.by_core), (dir.join("saves"), false));
    // An AppImage with a home folder of its own: `~` is that folder.
    let img = write(&h.home.join("Apps/RetroArch.AppImage"), "");
    let img_home = h.home.join("Apps/RetroArch.AppImage.home");
    fs::create_dir_all(img_home.join("saves here")).unwrap();
    let appimage = emulator(InstallKind::AppImage { path: img });
    let own = img_home.join(".config/retroarch");
    assert_eq!(Filing::of(&appimage, &h.home, "mGBA", started).folder, own.join("saves"));
    write(&own.join("retroarch.cfg"), "savefile_directory = \"~/saves here\"\n");
    assert_eq!(Filing::of(&appimage, &h.home, "mGBA", started).folder, img_home.join("saves here"));
}

#[test]
fn links_to_the_save_folder_are_followed_first() {
    let h = home();
    let real = h.home.join("Emulation/saves");
    fs::create_dir_all(real.join("mGBA")).unwrap();
    fs::remove_dir(h.own.join("saves")).unwrap();
    std::os::unix::fs::symlink(&real, h.own.join("saves")).unwrap();
    assert_eq!(h.filing().dir("mGBA", &h.rom), Some(real.join("mGBA")));
}

#[test]
fn settings_files_read_as_retroarch_reads_them() {
    let t = tempfile::tempdir().unwrap();
    let read_one = |text: &str| {
        let mut v = Values::new();
        read(&write(&t.path().join("a.cfg"), text), t.path(), 0, &mut v);
        v
    };
    let dir = |text: &str| read_one(text).get("savefile_directory").cloned();
    assert_eq!(dir("savefile_directory = \"/a # b\" # c").as_deref(), Some("/a # b"));
    assert_eq!(dir("  savefile_directory=/a b").as_deref(), Some("/a"));
    assert_eq!(dir("savefile_directory = /a#b").as_deref(), Some("/a"));
    assert_eq!(dir("# savefile_directory = \"/a\"\nsavefile_directory \"/a\"\nold_savefile_directory = \"/b\""), None);
    assert_eq!(dir("savefile_directory = \"/1\"\nsavefile_directory = \"/2\"").as_deref(), Some("/1"));
    // Another file read in at that place.
    write(&t.path().join("inc/b.cfg"), "savefile_directory = \"/inc\"\n");
    let inc = "#include \"inc/b.cfg\"\n";
    assert_eq!(dir(&format!("{inc}savefile_directory = \"/a\"")).as_deref(), Some("/inc"));
    assert_eq!(dir(&format!("savefile_directory = \"/a\"\n{inc}")).as_deref(), Some("/a"));
    // One that includes itself ends, and a broken one gives nothing.
    assert_eq!(dir("#include \"a.cfg\"\nsavefile_directory = \"/a\"").as_deref(), Some("/a"));
    fs::write(t.path().join("a.cfg"), b"\xff\xfe\x00=\n===\n\"").unwrap();
    let mut v = Values::new();
    read(&t.path().join("a.cfg"), t.path(), 0, &mut v);
    assert!(v.is_empty());
    for odd in ["yes", "TRUE", ""] {
        assert_eq!(flag(&read_one(&format!("sort_savefiles_enable = \"{odd}\"")), "sort_savefiles_enable"), None);
    }
}

#[test]
fn a_login_in_the_file_is_never_kept() {
    let h = home();
    h.cfg("cheevos_token = \"made-up-token\"\ncheevos_password = \"made-up-word\"\nsort_savefiles_enable = \"true\"\n");
    let mut v = Values::new();
    read(&h.own.join("retroarch.cfg"), &h.home, 0, &mut v);
    assert_eq!(v.keys().copied().collect::<Vec<_>>(), ["sort_savefiles_enable"]);
    assert!(!format!("{v:?} {:?}", h.filing()).contains("made-up"));
}
