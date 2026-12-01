//! Games installed into the emulators themselves (RPCS3's dev_hdd0/game, Vita3K's ux0/app): found in the usual
//! folders and in those of the installs detection found, with fixture trees only. The PS3
//! PARAM.SFO in tests/fixtures/scanners/emulation/ps3 is a real one (echochrome, NPUA80134).

use super::roots::{self, Env, Layout};
use super::tests::sfo;
use super::*;
use crate::config::EmulationConfig;
use crate::emulation::detect::{Emulator, InstallKind};
use crate::test_support::write_file;

fn ctx(home: &Path, data: &Path, auto_folders: bool) -> ScanContext {
    let mut c = crate::scan::desktop::test_support::ctx(home);
    c.data_dir = data.to_path_buf();
    c.emulation = EmulationConfig { auto_folders, ..EmulationConfig::detect_nothing() };
    c
}

fn appimage(def: &str, path: &Path) -> Emulator {
    Emulator {
        id: def.into(),
        def: def.into(),
        name: def.into(),
        kind: InstallKind::AppImage { path: path.to_path_buf() },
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

/// RPCS3's echochrome as a PSN install leaves it: the real PARAM.SFO, a USRDIR with the game.
fn echochrome(dir: &Path) {
    let real = crate::scan::desktop::test_support::fixture("emulation/ps3/NPUA80134/PARAM.SFO");
    write_file(&dir.join("PARAM.SFO"), std::fs::read(real).unwrap());
    write_file(&dir.join("USRDIR/EBOOT.BIN"), b"SCE");
    write_file(&dir.join("ICON0.PNG"), b"png");
}

/// A PS3 HDD folder (PARAM.SFO + USRDIR) with these SFO values.
fn hdd_folder(dir: &Path, entries: &[(&str, &str)]) {
    write_file(&dir.join("PARAM.SFO"), sfo(entries));
    write_file(&dir.join("USRDIR/EBOOT.BIN"), b"SCE");
}

fn reg(c: &ScanContext) -> Registry {
    Registry { emulators: vec![], config: c.emulation.clone(), home: c.home.clone() }
}

#[test]
fn rpcs3_installed_games_are_found_in_its_own_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    // Native RPCS3 with no vfs.yml: dev_hdd0 is in its folder. RPCS3 keeps a TEST12345 folder
    // (no PARAM.SFO) and a ＄locks folder there too.
    let game = home.join(".config/rpcs3/dev_hdd0/game");
    echochrome(&game.join("NPUA80134"));
    std::fs::create_dir_all(game.join("TEST12345/USRDIR")).unwrap();
    std::fs::create_dir_all(game.join("＄locks")).unwrap();
    // A disc game in RPCS3's own games folder, its patch installed in dev_hdd0 (CATEGORY GD).
    let disc = home.join(".config/rpcs3/games/Disc Game");
    write_file(&disc.join("PS3_GAME/PARAM.SFO"), sfo(&[("TITLE", "Disc Game"), ("TITLE_ID", "BLZZ00001")]));
    write_file(&disc.join("PS3_GAME/USRDIR/EBOOT.BIN"), b"SCE");
    hdd_folder(&game.join("BLZZ00001"), &[("TITLE", "Disc Game"), ("TITLE_ID", "BLZZ00001"), ("CATEGORY", "GD")]);
    // A portable AppImage (its own home folder) whose vfs.yml moved dev_hdd0.
    let ai = home.join("Emulators/rpcs3.AppImage");
    write_file(&ai, b"\x7fELF");
    let cfg = home.join("Emulators/rpcs3.AppImage.home/.config/rpcs3");
    write_file(&cfg.join("config/vfs.yml"), "$(EmulatorDir): \"\"\n/dev_hdd0/: $(EmulatorDir)hdd/\n");
    hdd_folder(
        &cfg.join("hdd/game/NPZZ00002"),
        &[("TITLE", "Portable Game"), ("TITLE_ID", "NPZZ00002"), ("CATEGORY", "HG")],
    );
    std::fs::create_dir_all(cfg.join("games")).unwrap();

    let c = ctx(&home, &tmp.path().join("data"), true);
    let emus = [appimage("rpcs3", &ai)];
    let found = roots::collect_for_scan(&c, &Env::default(), &emus);
    let root = |p: &Path| found.iter().find(|r| r.path == p);
    // Labelled for Settings, with the install a folder only it has belongs to.
    let labels = [
        (game.clone(), "RPCS3's installed games"),
        (cfg.join("hdd/game"), "RPCS3's installed games (rpcs3.AppImage)"),
        (cfg.join("games"), "RPCS3's games folder (rpcs3.AppImage)"),
    ];
    for (p, label) in labels {
        let r = root(&p).unwrap_or_else(|| panic!("{} not found: {found:?}", p.display()));
        assert_eq!(r.layout.map_id(), "sony_playstation3");
        assert_eq!(r.how, label);
        assert!(r.in_emulator);
    }
    // Not where downloaded ROMs go.
    assert!(roots::collect(&c, &Env::default()).iter().all(|r| !r.path.ends_with("game")));

    let mut cache = identify::HashCache::load(None);
    let (games, _) = scan_roots(&c, &reg(&c), &found, &mut cache);
    let mut names: Vec<(String, String)> = games
        .iter()
        .map(|g| (g.name.clone(), g.emu.as_ref().and_then(|e| e.serial.clone()).unwrap_or_default()))
        .collect();
    names.sort();
    let want = [("Disc Game", "BLZZ00001"), ("Portable Game", "NPZZ00002"), ("echochrome", "NPUA80134")];
    assert_eq!(names, want.map(|(n, s)| (n.to_string(), s.to_string())), "the patch is part of its game");
    let echo = games.iter().find(|g| g.name == "echochrome").unwrap();
    assert_eq!(echo.platform.as_deref(), Some("Sony PlayStation 3"));
    assert_eq!(echo.emu.as_ref().unwrap().rom, game.join("NPUA80134"));
    let disc_game = games.iter().find(|g| g.name == "Disc Game").unwrap();
    assert!(disc_game.emu.as_ref().unwrap().files.contains(&game.join("BLZZ00001")));

    // Folders found automatically switched off: none of them.
    let off = ctx(&home, &tmp.path().join("data"), false);
    assert!(roots::collect_for_scan(&off, &Env::default(), &emus).is_empty());
}

/// A game moved from a ROM folder into RPCS3 (installed there) keeps its library entry.
#[test]
fn a_ps3_game_moved_into_rpcs3_keeps_its_library_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ps3 = home.join("Games/PS3");
    echochrome(&ps3.join("NPUA80134"));
    // Another game stays (an emptied folder that had games reads as a drive not connected).
    hdd_folder(&ps3.join("NPZZ00003"), &[("TITLE", "Other Game"), ("TITLE_ID", "NPZZ00003"), ("CATEGORY", "HG")]);
    let mut c = ctx(&home, &tmp.path().join("data"), true);
    c.emulation.rom_folders.insert("f1".into(), crate::config::RomFolder { path: ps3.clone(), ..Default::default() });
    let mut db = crate::db::Db::open(&tmp.path().join("library.db")).unwrap();
    db.merge_scan(&scan_env(&c, &Env::default()).unwrap(), &[Source::Emulator]).unwrap();
    let echo = |db: &crate::db::Db| db.load_all().unwrap().into_iter().find(|g| g.name == "echochrome").unwrap();
    let before = echo(&db);
    assert_eq!(before.source_id, "f1/NPUA80134");
    db.set_favorite(before.id, true).unwrap();

    let game = home.join(".config/rpcs3/dev_hdd0/game");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::rename(ps3.join("NPUA80134"), game.join("NPUA80134")).unwrap();
    db.merge_scan(&scan_env(&c, &Env::default()).unwrap(), &[Source::Emulator]).unwrap();
    assert_eq!(db.load_all().unwrap().len(), 2);
    let g = echo(&db);
    assert_eq!(g.id, before.id);
    assert!(g.installed && g.favorite);
    assert_eq!(g.source_id, format!("{}/NPUA80134", roots::auto_id(&game)));
    assert_eq!(g.emu.as_ref().unwrap().rom, game.join("NPUA80134"));
}

/// The Flatpak keeps dev_hdd0 in its own folder: found too, walked as a PS3 folder.
#[test]
fn installed_folders_are_walked_as_their_console() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().to_path_buf();
    let game = home.join(".var/app/net.rpcs3.RPCS3/config/rpcs3/dev_hdd0/game");
    echochrome(&game.join("NPUA80134"));
    let c = ctx(&home, Path::new(""), true);
    let dirs = roots::installed_dirs(&c, &[]);
    assert!(dirs.iter().any(|(p, plat, _)| *p == game && *plat == "sony_playstation3"), "{dirs:?}");
    let found = roots::collect_for_scan(&c, &Env::default(), &[]);
    let r = found.iter().find(|r| r.path == game).expect("Flatpak dev_hdd0/game");
    assert!(matches!(r.layout, Layout::Platform(p) if p.id == "sony_playstation3"));
    assert!(!r.explicit && r.folder.is_none());
}

/// A game as Vita3K installs it: ux0/app/<TITLE_ID> with eboot.bin + sce_sys/param.sfo.
fn vita_app(dir: &Path, title: &str, id: &str) {
    write_file(&dir.join("eboot.bin"), b"SCE");
    let entries = [("TITLE", title), ("TITLE_ID", id), ("CATEGORY", "gd"), ("PSP2_DISP_VER", "03.600")];
    write_file(&dir.join("sce_sys/param.sfo"), sfo(&entries));
}

#[test]
fn vita3k_installed_games_are_found_in_its_own_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    // The usual folder; the Vita's own apps in vs0 are not games.
    let fs = home.join(".local/share/Vita3K/Vita3K");
    vita_app(&fs.join("ux0/app/PCSZ00291"), "Usual Game", "PCSZ00291");
    vita_app(&fs.join("vs0/app/NPXS10000"), "Near", "NPXS10000");
    // An AppImage with its own home folder, its config.yml moving the Vita files.
    let ai = home.join("Apps/Vita3K.AppImage");
    write_file(&ai, b"\x7fELF");
    let moved = home.join("Vita files");
    let yml = format!("gdb-port: 2159\npref-path: {}/\n", moved.display());
    write_file(&home.join("Apps/Vita3K.AppImage.home/.config/Vita3K/config.yml"), yml);
    vita_app(&moved.join("ux0/app/PCSZ00001"), "Moved Game", "PCSZ00001");
    // A portable copy: portable/fs next to its program.
    let pa = home.join("Portable/Vita3K.AppImage");
    write_file(&pa, b"\x7fELF");
    let portable = home.join("Portable/portable/fs/ux0/app");
    vita_app(&portable.join("PCSZ00002"), "Portable Game", "PCSZ00002");

    let c = ctx(&home, &tmp.path().join("data"), true);
    let mut second = appimage("vita3k", &pa);
    second.id = "vita3k-2".into();
    let emus = [appimage("vita3k", &ai), second];
    let found = roots::collect_for_scan(&c, &Env::default(), &emus);
    let labels = [
        (fs.join("ux0/app"), "Vita3K's installed games"),
        (moved.join("ux0/app"), "Vita3K's installed games (Vita3K.AppImage)"),
        (portable.clone(), "Vita3K's installed games (Vita3K.AppImage)"),
    ];
    for (p, label) in labels {
        let r = found.iter().find(|r| r.path == p).unwrap_or_else(|| panic!("{} not found: {found:?}", p.display()));
        assert_eq!(r.layout.map_id(), "sony_vita");
        assert_eq!(r.how, label);
    }
    let mut cache = identify::HashCache::load(None);
    let (games, _) = scan_roots(&c, &reg(&c), &found, &mut cache);
    let mut names: Vec<(&str, &str)> =
        games.iter().map(|g| (g.name.as_str(), g.emu.as_ref().unwrap().platform.as_str())).collect();
    names.sort();
    assert_eq!(names, [("Moved Game", "sony_vita"), ("Portable Game", "sony_vita"), ("Usual Game", "sony_vita")]);
    // Installed games start in Vita3K (no "install it first" message).
    assert!(games.iter().all(|g| crate::emulation::registry::unplayable_ref(g.emu.as_ref().unwrap()).is_none()));

    // The whole Vita3K folder added by hand as PS Vita: still no system apps.
    let whole = crate::config::RomFolder { path: fs.clone(), platform: "sony_vita".into(), ..Default::default() };
    let games = preview_folder(&c, &whole).unwrap();
    assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Usual Game"]);
}

/// A folder added by hand with its console left automatic: its sub-folders that are games by
/// their content count when none of them is named like a console (the folder names "game",
/// "app" and the title ids say nothing).
#[test]
fn hand_added_emulator_folders_find_games_by_their_content() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path(), &tmp.path().join("data"), false);
    let auto = |p: &Path| crate::config::RomFolder { path: p.to_path_buf(), ..Default::default() };
    let names = |games: &[ScannedGame]| {
        let mut v: Vec<(String, String)> =
            games.iter().map(|g| (g.name.clone(), g.emu.as_ref().unwrap().platform.clone())).collect();
        v.sort();
        v
    };
    let pair = |n: &str, p: &str| (n.to_string(), p.to_string());

    let game = tmp.path().join("rpcs3/dev_hdd0/game");
    echochrome(&game.join("NPUA80134"));
    std::fs::create_dir_all(game.join("TEST12345/USRDIR")).unwrap();
    assert_eq!(names(&preview_folder(&c, &auto(&game)).unwrap()), [pair("echochrome", "sony_playstation3")]);

    let app = tmp.path().join("Vita3K/ux0/app");
    vita_app(&app.join("PCSZ00291"), "Vita Game", "PCSZ00291");
    let ps4 = [("TITLE", "PS4 Game"), ("TITLE_ID", "CUSA99900"), ("CATEGORY", "gd")];
    write_file(&app.join("CUSA99900/eboot.bin"), b"SCE");
    write_file(&app.join("CUSA99900/sce_sys/param.sfo"), sfo(&ps4));
    assert_eq!(
        names(&preview_folder(&c, &auto(&app)).unwrap()),
        [pair("PS4 Game", "sony_playstation4"), pair("Vita Game", "sony_vita")]
    );

    // One level down only: the folder above is not searched for them.
    assert!(preview_folder(&c, &auto(&tmp.path().join("rpcs3/dev_hdd0"))).unwrap().is_empty());
    // A folder with console sub-folders keeps to them.
    let mixed = tmp.path().join("Mixed");
    echochrome(&mixed.join("NPUA80134"));
    write_file(&mixed.join("gba/Game (USA).gba"), b"x");
    assert_eq!(names(&preview_folder(&c, &auto(&mixed)).unwrap()), [pair("Game", "nintendo_gameboyadvance")]);
}

/// An RPCS3 AppImage the user added, kept at `ai`.
fn with_rpcs3_appimage(c: &mut ScanContext, ai: &Path) {
    let entry = crate::config::EmulatorEntry {
        kind: "appimage".into(),
        path: ai.to_path_buf(),
        follows: "rpcs3".into(),
        ..Default::default()
    };
    c.emulation.emulators.insert("rpcs3".into(), entry);
}

/// The games installed into an AppImage's own home folder are found by a scan, and when the
/// AppImage and its `.home` move, the old folder is forgotten at once (it went with the emulator:
/// no "is the drive connected?"), and the game keeps its library entry at its new place.
#[test]
fn an_emulators_own_folder_moves_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ai = home.join("Applications/rpcs3-v0.0.38-x86_64.AppImage");
    write_file(&ai, b"\x7fELF");
    echochrome(&home.join("Applications/rpcs3-v0.0.38-x86_64.AppImage.home/.config/rpcs3/dev_hdd0/game/NPUA80134"));
    let mut c = ctx(&home, &tmp.path().join("data"), true);
    with_rpcs3_appimage(&mut c, &ai);
    let mut db = crate::db::Db::open(&tmp.path().join("library.db")).unwrap();
    let games = scan_env(&c, &Env::default()).unwrap();
    assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["echochrome"]);
    db.merge_scan(&games, &[Source::Emulator]).unwrap();
    // Settings says what the folder is, and whose (the path is cut short there).
    let first = home.join("Applications/rpcs3-v0.0.38-x86_64.AppImage.home/.config/rpcs3/dev_hdd0/game");
    let label = "RPCS3's installed games (rpcs3-v0.0.38-x86_64.AppImage)";
    let data = tmp.path().join("data");
    assert!(remembered_roots(&data).contains(&(roots::auto_id(&first), first.clone(), label.to_string())));
    assert_eq!(crate::emulation::registry::root_label(&first).as_deref(), Some(label));
    let before = db.load_all().unwrap().remove(0);
    db.set_favorite(before.id, true).unwrap();

    std::fs::create_dir_all(home.join("AppImages")).unwrap();
    for name in ["rpcs3-v0.0.38-x86_64.AppImage", "rpcs3-v0.0.38-x86_64.AppImage.home"] {
        std::fs::rename(home.join("Applications").join(name), home.join("AppImages").join(name)).unwrap();
    }
    let moved = home.join("AppImages/rpcs3-v0.0.38-x86_64.AppImage");
    with_rpcs3_appimage(&mut c, &moved);
    let games = scan_env(&c, &Env::default()).expect("the old folder went with the emulator");
    db.merge_scan(&games, &[Source::Emulator]).unwrap();
    let all = db.load_all().unwrap();
    assert_eq!(all.len(), 1);
    let g = &all[0];
    assert_eq!(g.id, before.id);
    assert!(g.installed && g.favorite);
    let game = home.join("AppImages/rpcs3-v0.0.38-x86_64.AppImage.home/.config/rpcs3/dev_hdd0/game");
    assert_eq!(g.emu.as_ref().unwrap().rom, game.join("NPUA80134"));

    // Switched off in Settings: not scanned, but Settings can still say whose folder it is.
    let label_now = "RPCS3's installed games (rpcs3-v0.0.38-x86_64.AppImage)";
    let entry = (roots::auto_id(&game), game.clone(), label_now.to_string());
    c.emulation.ignored_folders.push(game.clone());
    assert!(scan_env(&c, &Env::default()).unwrap().is_empty());
    assert!(remembered_roots(&data).contains(&entry));
    c.emulation.ignored_folders.clear();
    assert_eq!(scan_env(&c, &Env::default()).unwrap().len(), 1);
    assert!(remembered_roots(&data).contains(&entry));

    // Deleted along with its games: forgotten too, the game "not installed".
    std::fs::remove_dir_all(home.join("AppImages")).unwrap();
    assert!(scan_env(&c, &Env::default()).unwrap().is_empty());
}

/// An emulator's own folders are listed in Settings (remembered) only while they hold games:
/// every RPCS3 has an empty dev_hdd0/game and a games folder with RPCS3's own note in it, and
/// an old Vita3K can leave an empty ux0/app behind.
#[test]
fn an_emulators_own_folders_are_remembered_only_with_games() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data = tmp.path().join("data");
    let rpcs3 = home.join(".config/rpcs3");
    std::fs::create_dir_all(rpcs3.join("dev_hdd0/game/TEST12345")).unwrap();
    write_file(&rpcs3.join("games/Disc Games Can Be Put Here For Automatic Detection.txt"), b"");
    std::fs::create_dir_all(home.join(".local/share/Vita3K/Vita3K/ux0/app")).unwrap();
    std::fs::create_dir_all(home.join("ROMs/gba")).unwrap();
    std::fs::create_dir_all(home.join("ROMs/ps2")).unwrap();
    let c = ctx(&home, &data, true);
    assert!(scan_env(&c, &Env::default()).unwrap().is_empty());
    let paths = || remembered_roots(&data).into_iter().map(|(_, p, _)| p).collect::<Vec<_>>();
    assert_eq!(paths(), [std::fs::canonicalize(home.join("ROMs")).unwrap()], "other folders as before");

    echochrome(&rpcs3.join("dev_hdd0/game/NPUA80134"));
    assert_eq!(scan_env(&c, &Env::default()).unwrap().len(), 1);
    assert!(paths().contains(&rpcs3.join("dev_hdd0/game")));
    // The game deleted in RPCS3: no longer listed, and no error.
    std::fs::remove_dir_all(rpcs3.join("dev_hdd0/game/NPUA80134")).unwrap();
    assert!(scan_env(&c, &Env::default()).unwrap().is_empty());
    assert!(!paths().contains(&rpcs3.join("dev_hdd0/game")));
}

/// Vita3K not found (or not installed yet): its usual config.yml still says where its files are.
#[test]
fn vita3k_usual_settings_move_its_installed_games_without_it_found() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().to_path_buf();
    write_file(&home.join(".config/Vita3K/config.yml"), "pref-path: ~/Vita files/\n");
    let dirs = roots::installed_dirs(&ctx(&home, Path::new(""), true), &[]);
    let vita: Vec<&PathBuf> = dirs.iter().filter(|(_, plat, _)| *plat == "sony_vita").map(|(p, _, _)| p).collect();
    assert_eq!(vita, [&home.join("Vita files/ux0/app")]);
}
