//! PS Vita games with their update applied: a game Vita3K has installed carries the update's
//! param.sfo (CATEGORY "gp") in ux0/app, and so does a copy of that folder kept in a ROM folder.
//! The layout is a tester's: an AppImage named just "Vita3K" with its own "Vita3K.home", and a
//! copy of the installed game in the ROM folder.

use super::roots::{self, Env};
use super::tests::sfo;
use super::*;
use crate::config::{EmulationConfig, RomFolder};
use crate::emulation::detect::{self, InstallKind, ProbeRoots};
use crate::model::LaunchSpec;
use crate::test_support::{chmod_exe, write_file};

const TITLE: &str = "EbiKore+ Amagami";
const ID: &str = "PCSG00291";

/// The game folder as Vita3K installs it with the game's update applied (the files a `find`
/// of the tester's folder listed). `category` is its param.sfo's: "gp" with the update in.
fn amagami(dir: &Path, category: &str) {
    for f in [
        "AMAGAMI.IMG",
        "graph/GRAPH.CPK",
        "sce_module/libc.suprx",
        "sce_module/libfios2.suprx",
        "sce_module/libult.suprx",
        "SCENARIO.CPK",
        "sce_sys/about/right.suprx",
        "sce_sys/changeinfo/changeinfo.xml",
        "sce_sys/clearsign",
        "sce_sys/keystone",
        "sce_sys/livearea/contents/template.xml",
        "sce_sys/manual/001.png",
        "sce_sys/pic0.png",
        "sce_sys/trophy/NPWR03950_00/TROPHY.TRP",
        "sound/AMAPSP.ACF",
        "sound/MUSIC.CPK",
        "sound/SOUND.CPK",
        "sound/VOICE.ACB",
        "sound/VOICE.IDX",
    ] {
        write_file(&dir.join(f), b"x");
    }
    write_file(&dir.join("eboot.bin"), b"SCE");
    write_file(&dir.join("sce_sys/icon0.png"), b"png");
    let entries =
        [("TITLE", TITLE), ("TITLE_ID", ID), ("CATEGORY", category), ("APP_VER", "01.01"), ("PSP2_DISP_VER", "03.150")];
    write_file(&dir.join("sce_sys/param.sfo"), sfo(&entries));
}

/// A program that is an AppImage by its content (ELF with the `AI\x02` mark), runnable.
fn appimage_file(path: &Path) {
    write_file(path, b"\x7fELF\x02\x01\x01\0AI\x02\0\0\0\0\0");
    chmod_exe(path);
}

struct Machine {
    _tmp: tempfile::TempDir,
    ctx: ScanContext,
    /// The Vita3K AppImage.
    program: PathBuf,
    /// Its ux0/app.
    app: PathBuf,
    /// The ROM folder for Vita games.
    roms: PathBuf,
    emulators: Vec<detect::Emulator>,
}

impl Machine {
    /// The tester's set-up: Vita3K in an emulator folder on one drive, the ROMs on another.
    fn new() -> Machine {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let emus = tmp.path().join("mnt/980Pro/Gaming/Emulation/Emulators");
        let program = emus.join("Vita3K/Vita3K");
        appimage_file(&program);
        let app = emus.join("Vita3K/Vita3K.home/.local/share/Vita3K/Vita3K/ux0/app");
        let roms = tmp.path().join("mnt/4TB/Gaming/Emulation/Games/Vita");
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let mut ctx = crate::scan::desktop::test_support::ctx(&home);
        ctx.data_dir = tmp.path().join("data");
        ctx.emulation = EmulationConfig {
            auto_emulators: true,
            auto_folders: true,
            emulator_dirs: vec![emus.clone()],
            ..EmulationConfig::detect_nothing()
        };
        let folder = RomFolder { path: roms.clone(), ..Default::default() };
        ctx.emulation.rom_folders.insert("vita".into(), folder);
        let emulators = detect::detect_with(&ctx, &ProbeRoots::under(tmp.path(), &home));
        Machine { _tmp: tmp, ctx, program, app, roms, emulators }
    }

    fn reg(&self) -> Registry {
        Registry { emulators: self.emulators.clone(), config: self.ctx.emulation.clone(), home: self.ctx.home.clone() }
    }

    fn scan(&self) -> Vec<ScannedGame> {
        let found = roots::collect_for_scan(&self.ctx, &Env::default(), &self.emulators);
        let mut cache = identify::HashCache::load(None);
        scan_roots(&self.ctx, &self.reg(), &found, &mut cache).0
    }
}

/// The PS Vita game `--emulation-report` shows for a folder: (what is launched, title id).
fn example(dir: &Path) -> Option<(PathBuf, Option<String>)> {
    first_game_in(dir, "sony_vita").map(|e| (e.rom, e.serial))
}

/// The program and arguments of a game's stored command.
fn argv(g: &ScannedGame) -> (String, Vec<String>) {
    match g.launch.as_ref() {
        Some(LaunchSpec::Command { program, args, .. }) => (program.clone(), args.clone()),
        other => panic!("{} has no command: {other:?}", g.name),
    }
}

#[test]
fn an_installed_vita_game_with_its_update_is_one_game_started_by_its_title_id() {
    let m = Machine::new();
    let vita3k = m.emulators.iter().find(|e| e.def == "vita3k").expect("Vita3K found");
    assert_eq!(vita3k.kind, InstallKind::AppImage { path: m.program.clone() });
    amagami(&m.app.join(ID), "gp");
    amagami(&m.roms.join(ID), "gp");

    let games = m.scan();
    let names: Vec<&str> = games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, [TITLE]);
    let g = &games[0];
    let e = g.emu.as_ref().unwrap();
    assert_eq!((e.platform.as_str(), e.serial.as_deref()), ("sony_vita", Some(ID)));
    assert_eq!(e.rom, m.app.join(ID), "started from the installed copy");
    assert_eq!(crate::emulation::registry::unplayable_ref(e), None);
    let (program, args) = argv(g);
    assert_eq!(program, m.program.to_string_lossy());
    assert!(args.ends_with(&["-r".to_string(), ID.to_string()]), "{args:?}");
    assert_eq!(g.art.icon.as_deref(), Some(m.app.join(ID).join("sce_sys/icon0.png").as_path()));
    // The ROM folder's copy is listed with it, and its library entry (if any) hands over.
    assert_eq!(e.files, [m.roms.join(ID)]);
    assert_eq!(g.absorbs, [(Source::Emulator, format!("vita/{ID}"))]);
}

#[test]
fn a_vita_game_folder_with_its_update_merged_in_is_a_game() {
    let m = Machine::new();
    amagami(&m.roms.join(ID), "gp");
    // Lone patches stay hidden: one named as an update, and Vita3K's own patch folder copied
    // along with the rest of a Vita's files.
    amagami(&m.roms.join("PCSG00292 Update"), "gp");
    amagami(&m.roms.join("Backup/ux0/patch/PCSG00293"), "gp");

    let games = m.scan();
    assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [TITLE]);
    let e = games[0].emu.as_ref().unwrap();
    assert_eq!((e.platform.as_str(), e.rom.as_path()), ("sony_vita", m.roms.join(ID).as_path()));
    // Not installed in Vita3K yet, and Vita3K takes it for an update: Play says to copy it in.
    let why = crate::emulation::registry::unplayable_ref(e).expect("says why");
    assert!(why.contains(&format!("Copy the folder as it is into Vita3K's ux0/app folder, named {ID}")), "{why}");
    // The report's example for the folder is the game too.
    assert_eq!(example(&m.roms), Some((m.roms.join(ID), Some(ID.to_string()))));
}

/// Vita3K's own folder isn't scanned (folders found automatically off, or its installed games
/// switched off), so the ROM folder's copy of a game Vita3K has installed is the game's only
/// entry: Play starts the installed game from it, by its title id.
#[test]
fn a_rom_folder_copy_starts_the_game_vita3k_has_installed_when_its_folder_isnt_scanned() {
    use crate::emulation::registry::{missing_reason_with, no_fallback_with, unplayable_with};
    for (category, auto_folders) in [("gp", false), ("gd", false), ("gp", true)] {
        let run = |installed: bool| {
            let mut m = Machine::new();
            m.ctx.emulation.auto_folders = auto_folders;
            if auto_folders {
                m.ctx.emulation.ignored_folders.push(m.app.clone());
            }
            std::fs::create_dir_all(&m.app).unwrap();
            amagami(&m.roms.join(ID), category);
            if installed {
                amagami(&m.app.join(ID), "gp");
            }
            let games = m.scan();
            assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [TITLE], "{category} {auto_folders}");
            assert_eq!(games[0].emu.as_ref().unwrap().rom, m.roms.join(ID));
            let g = game_of(&games[0]);
            (m, games.into_iter().next().unwrap(), g)
        };
        let (m, scanned, g) = run(true);
        let reg = m.reg();
        assert!(argv(&scanned).1.ends_with(&["-r".to_string(), ID.to_string()]), "{category} {auto_folders}");
        assert_eq!(unplayable_with(Some(&reg), &g), None);
        assert_eq!(missing_reason_with(Some(&reg), &g), None);
        assert!(!no_fallback_with(Some(&reg), &g));
        let spec = crate::emulation::registry::spec_with(&reg, &g, g.emu.as_ref().unwrap(), None);
        assert_eq!(spec, scanned.launch);

        // Not installed: Play says where to put it, and once it is there the copy starts.
        let (m, scanned, g) = run(false);
        assert_eq!(scanned.launch, None);
        let why = missing_reason_with(Some(&m.reg()), &g).expect("says why");
        if category == "gp" {
            let to = m.app.join(ID);
            assert!(why.contains(&format!("Copy the folder as it is to {}", to.display())), "{why}");
        }
        amagami(&m.app.join(ID), "gp");
        crate::emulation::registry::rewarm_for_tests();
        let games = m.scan();
        assert!(argv(&games[0]).1.ends_with(&["-r".to_string(), ID.to_string()]), "{category} {auto_folders}");
        assert_eq!(missing_reason_with(Some(&m.reg()), &game_of(&games[0])), None);
    }
}

/// A .vpk / .zip of a PS Vita app: (folder inside the archive, param.sfo category) per app.
fn vita_archive(path: &Path, apps: &[(&str, &str)]) {
    vita_archive_of(path, ID, apps);
}

/// [`vita_archive`] of another title id.
fn vita_archive_of(path: &Path, id: &str, apps: &[(&str, &str)]) {
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    for (dir, category) in apps {
        let entries = [("TITLE", TITLE), ("TITLE_ID", id), ("CATEGORY", *category), ("PSP2_DISP_VER", "03.150")];
        files.push((format!("{dir}eboot.bin"), b"SCE".to_vec()));
        files.push((format!("{dir}sce_sys/param.sfo"), sfo(&entries)));
    }
    let entries: Vec<(&str, &[u8], bool)> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice(), true)).collect();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::emulation::zipread::tests::write_zip(path, &entries);
}

#[test]
fn vita_archives_are_known_by_their_param_sfo() {
    let tmp = tempfile::tempdir().unwrap();
    let vpk = tmp.path().join("Amagami.vpk");
    vita_archive(&vpk, &[("", "gd")]);
    let size = std::fs::metadata(&vpk).unwrap().len();
    let p = identify::probe_file(&vpk, size);
    assert_eq!((p.serial.as_deref(), p.title.as_deref()), (Some(ID), Some(TITLE)));
    assert_eq!((p.category.as_deref(), p.crc), (Some("gd"), None));
    // A .zip of a game folder with its update merged in, and one holding the update and the
    // game: Vita3K starts the game ("gd") after installing, never the update alone.
    let zip = tmp.path().join("merged.zip");
    vita_archive(&zip, &[("PCSG00291/", "gp")]);
    let p = identify::probe_file(&zip, std::fs::metadata(&zip).unwrap().len());
    assert_eq!((p.serial.as_deref(), p.category.as_deref(), p.crc), (Some(ID), Some("gp"), None));
    let both = tmp.path().join("both.zip");
    vita_archive(&both, &[("patch/", "gp"), ("app/", "gd")]);
    let p = identify::probe_file(&both, std::fs::metadata(&both).unwrap().len());
    assert_eq!(p.category.as_deref(), Some("gd"));
    // Another console's .zip: its ROM's stored CRC as before.
    let gba = tmp.path().join("Game.zip");
    crate::emulation::zipread::tests::write_zip(&gba, &[("Game.gba", b"rom", true)]);
    let p = identify::probe_file(&gba, std::fs::metadata(&gba).unwrap().len());
    assert_eq!((p.serial, p.category, p.inner.as_deref()), (None, None, Some("Game.gba")));
    assert!(p.crc.is_some());
}

#[test]
fn an_older_scan_cache_reads_vita_archives_again_and_keeps_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let vpk = tmp.path().join("roms/psvita/PCSG00291.vpk");
    vita_archive(&vpk, &[("", "gd")]);
    let gba = tmp.path().join("roms/gba/Game.gba");
    write_file(&gba, b"rom");
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    // What version 1 stored: nothing for the archive, a CRC for the ROM.
    let old = serde_json::json!({
        "version": 1,
        "files": {
            vpk.to_string_lossy(): { "size": size(&vpk), "mtime": 7, "probe": {} },
            gba.to_string_lossy(): { "size": size(&gba), "mtime": 7, "probe": { "crc": 1234 } },
        }
    });
    let cache_file = tmp.path().join("hash-cache.json");
    write_file(&cache_file, serde_json::to_vec(&old).unwrap());
    let mut cache = identify::HashCache::load(Some(cache_file));
    assert_eq!(cache.probe(&gba, size(&gba), 7).crc, Some(1234), "kept");
    assert_eq!(cache.probe(&vpk, size(&vpk), 7).serial.as_deref(), Some(ID), "read again");
    assert_eq!((cache.hits, cache.probed), (1, 1));
}

#[test]
fn a_vita_archive_named_by_its_title_id_takes_the_games_title() {
    let m = Machine::new();
    vita_archive(&m.roms.join("PCSG00291.vpk"), &[("", "gd")]);
    let games = m.scan();
    assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [TITLE]);
    assert_eq!(games[0].emu.as_ref().unwrap().serial.as_deref(), Some(ID));
}

#[test]
fn two_copies_of_one_vita_archive_are_one_game() {
    let m = Machine::new();
    let (vpk, copy) = (m.roms.join("Amagami.vpk"), m.roms.join("more/Amagami.vpk"));
    vita_archive(&vpk, &[("", "gd")]);
    vita_archive(&copy, &[("", "gd")]);
    // Another game's archive of the same size stays its own game.
    let other = m.roms.join("Other.vpk");
    vita_archive_of(&other, "PCSG00292", &[("", "gd")]);
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    assert_eq!(size(&other), size(&vpk));
    let games = m.scan();
    assert_eq!(games.len(), 2, "{:?}", games.iter().map(|g| &g.emu.as_ref().unwrap().rom).collect::<Vec<_>>());
    let e = games.iter().find_map(|g| g.emu.as_ref().filter(|e| e.serial.as_deref() == Some(ID))).unwrap();
    assert_eq!(e.files.len(), 1, "the copy is kept with it");
}

#[test]
fn a_vita_dlc_archive_goes_with_its_game() {
    let m = Machine::new();
    vita_archive(&m.roms.join("Amagami.vpk"), &[("", "gd")]);
    let dlc = m.roms.join("Amagami DLC.vpk");
    vita_archive(&dlc, &[("", "ac")]);
    let games = m.scan();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].emu.as_ref().unwrap().files, [dlc]);
}

/// An update archive next to its game's, named like neither an update nor a patch (its
/// param.sfo says "gp"): it goes with the game, as an update folder does.
#[test]
fn a_vita_update_archive_goes_with_its_game() {
    let m = Machine::new();
    let game = m.roms.join("Amagami.vpk");
    vita_archive(&game, &[("", "gd")]);
    let update = m.roms.join("Amagami v1.03.vpk");
    vita_archive(&update, &[("", "gp")]);
    let games = m.scan();
    assert_eq!(games.len(), 1, "{:?}", games.iter().map(|g| &g.name).collect::<Vec<_>>());
    let e = games[0].emu.as_ref().unwrap();
    assert_eq!((e.rom.as_path(), e.category.as_deref()), (game.as_path(), Some("gd")));
    assert_eq!(e.files, [update]);
}

/// An update archive whose name says so, alone: no game, and not the report's example either.
/// Named like a game, it may be the game with its update merged in, and both list it.
#[test]
fn a_lone_vita_update_archive_named_as_one_is_left_out() {
    let m = Machine::new();
    vita_archive(&m.roms.join("PCSG00291 Update.vpk"), &[("", "gp")]);
    assert!(m.scan().is_empty());
    assert_eq!(example(&m.roms), None);
    let merged = m.roms.join("Amagami v1.03.vpk");
    vita_archive(&merged, &[("", "gp")]);
    assert_eq!(m.scan().len(), 1);
    assert_eq!(example(&m.roms), Some((merged, Some(ID.to_string()))));
}

/// The library, as `merge_scan` leaves it after each scan.
fn merged(db: &mut crate::db::Db, games: &[ScannedGame]) -> Vec<crate::model::Game> {
    db.merge_scan(games, &[Source::Emulator]).unwrap();
    db.load_all().unwrap()
}

#[test]
fn a_rom_folder_copy_keeps_its_library_entry_once_vita3k_has_the_game_installed() {
    // The game as a .vpk, or as a folder copy (both listed today), then installed in Vita3K.
    for copy in ["Amagami.vpk", ID] {
        let m = Machine::new();
        let rom = m.roms.join(copy);
        if copy.ends_with(".vpk") {
            vita_archive(&rom, &[("", "gd")]);
        } else {
            amagami(&rom, "gd");
        }
        let mut db = crate::db::Db::open(&m.ctx.data_dir.join("library.db")).unwrap();
        let before = merged(&mut db, &m.scan());
        assert_eq!(before.len(), 1, "{copy}");
        let id = before[0].id;
        db.set_favorite(id, true).unwrap();
        db.add_playtime(id, 3600).unwrap();

        amagami(&m.app.join(ID), "gp");
        let after = merged(&mut db, &m.scan());
        assert_eq!(after.len(), 1, "{copy}: one game");
        let g = &after[0];
        assert!(g.favorite && g.installed, "{copy}");
        assert_eq!(g.playtime_secs, 3600, "{copy}");
        let e = g.emu.as_ref().unwrap();
        assert_eq!((e.rom.clone(), e.files.clone()), (m.app.join(ID), vec![rom.clone()]), "{copy}");
    }
}

#[test]
fn a_vpk_and_its_installed_game_listed_apart_before_become_one_entry() {
    let m = Machine::new();
    let vpk = m.roms.join("Amagami.vpk");
    vita_archive(&vpk, &[("", "gd")]);
    let from_vpk = m.scan();
    // Installed since, the .vpk put aside: what an older scan listed as a second game.
    let aside = m.ctx.data_dir.join("aside.vpk");
    std::fs::create_dir_all(&m.ctx.data_dir).unwrap();
    std::fs::rename(&vpk, &aside).unwrap();
    amagami(&m.app.join(ID), "gp");
    let from_app = m.scan();
    let mut db = crate::db::Db::open(&m.ctx.data_dir.join("library.db")).unwrap();
    let both = merged(&mut db, &[from_vpk, from_app].concat());
    assert_eq!(both.len(), 2);
    for (g, secs) in both.iter().zip([600, 60]) {
        db.add_playtime(g.id, secs).unwrap();
    }

    std::fs::rename(&aside, &vpk).unwrap();
    let all = merged(&mut db, &m.scan());
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].playtime_secs, 660, "playtime added up");
    assert_eq!(all[0].emu.as_ref().unwrap().rom, m.app.join(ID));
}

/// An update or DLC archive an older scan listed as a game of its own, before its param.sfo was
/// read: now one of its game's files, its library entry hands over to the game instead of
/// staying behind as a missing one.
#[test]
fn an_update_or_dlc_archive_listed_as_a_game_before_hands_its_entry_to_the_game() {
    for (file, category) in [("Amagami v1.03.vpk", "gp"), ("Amagami DLC.vpk", "ac")] {
        let m = Machine::new();
        let game = m.roms.join("Amagami.vpk");
        vita_archive(&game, &[("", "gd")]);
        let addon = m.roms.join(file);
        vita_archive(&addon, &[("", category)]);
        let now = m.scan();
        assert_eq!(now.len(), 1, "{file}");
        // The entry the older scan made for the add-on.
        let mut old = now[0].clone();
        old.source_id = now[0].source_id.replace("Amagami.vpk", file);
        old.name = file.trim_end_matches(".vpk").into();
        old.emu.as_mut().unwrap().rom = addon.clone();
        old.emu.as_mut().unwrap().files.clear();
        old.absorbs.clear();
        let mut db = crate::db::Db::open(&m.ctx.data_dir.join("library.db")).unwrap();
        let before = merged(&mut db, &[now[0].clone(), old]);
        assert_eq!(before.len(), 2, "{file}");
        for g in &before {
            let addon_row = g.emu.as_ref().unwrap().rom == addon;
            db.add_playtime(g.id, if addon_row { 700 } else { 300 }).unwrap();
            db.set_favorite(g.id, addon_row).unwrap();
        }

        let after = merged(&mut db, &m.scan());
        assert_eq!(after.len(), 1, "{file}: no entry left behind");
        let g = &after[0];
        assert_eq!((g.playtime_secs, g.favorite, g.installed), (1000, true, true), "{file}");
        assert_eq!(g.emu.as_ref().unwrap().rom, game, "{file}");
    }
}

#[test]
fn a_vpk_starts_the_game_vita3k_has_installed_from_it() {
    // Vita3K's own folder isn't scanned (folders found automatically switched off), so the .vpk
    // is the game's only copy in the library.
    let run = |installed: bool| {
        let mut m = Machine::new();
        m.ctx.emulation.auto_folders = false;
        let vpk = m.roms.join("Amagami.vpk");
        vita_archive(&vpk, &[("", "gd")]);
        if installed {
            amagami(&m.app.join(ID), "gd");
        }
        let games = m.scan();
        assert_eq!(games.len(), 1);
        // --emulation-report's example for the folder knows the archive's title id too.
        assert_eq!(example(&m.roms), Some((vpk.clone(), Some(ID.to_string()))));
        (vpk, argv(&games[0]).1)
    };
    // Not installed yet: Vita3K installs it from the archive, then starts it.
    let (vpk, args) = run(false);
    assert_eq!(args.last().map(String::as_str), Some(vpk.to_string_lossy().as_ref()));
    // Installed: started from there, not installed again.
    let (vpk, args) = run(true);
    assert!(args.ends_with(&["-r".to_string(), ID.to_string()]), "{args:?}");
    assert!(!args.contains(&vpk.to_string_lossy().into_owned()), "{args:?}");
}

/// The library's game for a scanned one.
fn game_of(scanned: &ScannedGame) -> crate::model::Game {
    let mut g = crate::model::Game::blank(&scanned.name);
    g.emu = scanned.emu.clone();
    g.launch = scanned.launch.clone();
    g
}

#[test]
fn a_vpk_with_its_update_merged_in_starts_once_vita3k_has_the_game() {
    // Vita3K takes such an archive for an update and installs it only over the game itself.
    let run = |installed: bool| {
        let mut m = Machine::new();
        m.ctx.emulation.auto_folders = false;
        vita_archive(&m.roms.join("Amagami.vpk"), &[("", "gp")]);
        // Vita3K has been used: its own home folder holds its files.
        std::fs::create_dir_all(&m.app).unwrap();
        if installed {
            amagami(&m.app.join(ID), "gd");
        }
        let scanned = m.scan().remove(0);
        assert_eq!(scanned.emu.as_ref().unwrap().category.as_deref(), Some("gp"));
        (m, scanned)
    };
    let (m, scanned) = run(false);
    assert_eq!(scanned.launch, None, "never handed to Vita3K, which would do nothing");
    let g = game_of(&scanned);
    let reg = m.reg();
    use crate::emulation::registry::{missing_reason_with, no_fallback_with};
    let why = missing_reason_with(Some(&reg), &g).expect("says why");
    assert!(why.contains("takes this archive for an update"), "{why}");
    assert!(why.contains(&m.app.join(ID).display().to_string()), "where to unpack it: {why}");
    assert!(why.contains("If it is only the update, install the game in Vita3K first"), "{why}");
    assert!(no_fallback_with(Some(&reg), &g));

    let (m, scanned) = run(true);
    assert!(argv(&scanned).1.ends_with(&["-r".to_string(), ID.to_string()]));
    assert_eq!(missing_reason_with(Some(&m.reg()), &game_of(&scanned)), None);
}

/// The AppImage renamed to "Vita3K" in a "Vita3K" folder of ~/Applications (where unpacked
/// programs are looked for by that name) is an AppImage too, so its own home folder is where its
/// games are.
#[test]
fn a_vita3k_appimage_in_a_folder_of_its_own_is_an_appimage() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let program = home.join("Applications/Vita3K/Vita3K");
    appimage_file(&program);
    let app = home.join("Applications/Vita3K/Vita3K.home/.local/share/Vita3K/Vita3K/ux0/app");
    amagami(&app.join(ID), "gp");
    let mut ctx = crate::scan::desktop::test_support::ctx(&home);
    ctx.data_dir = tmp.path().join("data");
    ctx.emulation = EmulationConfig { auto_emulators: true, auto_folders: true, ..EmulationConfig::detect_nothing() };
    let emulators = detect::detect_with(&ctx, &ProbeRoots::under(tmp.path(), &home));
    let vita3k = emulators.iter().find(|e| e.def == "vita3k").expect("Vita3K found");
    assert_eq!(vita3k.kind, InstallKind::AppImage { path: program.clone() });
    let found = roots::collect_for_scan(&ctx, &Env::default(), &emulators);
    let reg = Registry { emulators: emulators.clone(), config: ctx.emulation.clone(), home: home.clone() };
    let games = scan_roots(&ctx, &reg, &found, &mut identify::HashCache::load(None)).0;
    assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [TITLE]);
    assert!(argv(&games[0]).1.ends_with(&["-r".to_string(), ID.to_string()]));
}

/// A second Vita3K, an AppImage in a folder named like the program, keeps the id it had when
/// such a file was taken for a plain program, so what was picked for a game still matches.
#[test]
fn a_second_vita3k_in_a_folder_of_its_own_keeps_its_id() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let system = tmp.path().join("usr/bin/Vita3K");
    write_file(&system, b"\x7fELF");
    chmod_exe(&system);
    let program = home.join("Applications/Vita3K/Vita3K");
    appimage_file(&program);
    let mut ctx = crate::scan::desktop::test_support::ctx(&home);
    ctx.emulation = EmulationConfig { auto_emulators: true, ..EmulationConfig::detect_nothing() };
    let emulators = detect::detect_with(&ctx, &ProbeRoots::under(tmp.path(), &home));
    let ids: Vec<(&str, &InstallKind)> =
        emulators.iter().filter(|e| e.def == "vita3k").map(|e| (e.id.as_str(), &e.kind)).collect();
    assert_eq!(
        ids,
        [
            ("vita3k", &InstallKind::Binary { path: system.clone() }),
            ("vita3k-program", &InstallKind::AppImage { path: program.clone() })
        ]
    );
}
