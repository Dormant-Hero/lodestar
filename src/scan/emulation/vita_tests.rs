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
    let (program, args) = argv(g);
    assert_eq!(program, m.program.to_string_lossy());
    assert!(args.ends_with(&["-r".to_string(), ID.to_string()]), "{args:?}");
    assert_eq!(g.art.icon.as_deref(), Some(m.app.join(ID).join("sce_sys/icon0.png").as_path()));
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
    // Not installed in Vita3K yet: Play says to install it first.
    assert!(crate::emulation::registry::unplayable_ref(e).is_some());
    // The report's example for the folder is the game too.
    assert_eq!(games_in(&m.roms, "sony_vita"), [(m.roms.join(ID), Some(ID.to_string()))]);
}
