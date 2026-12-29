use super::super::saves::tests::{GAMES, Two, id, pc};
use super::*;
use crate::config::{EmulationConfig, RomFolder};
use crate::model::{ScannedGame, Source};
use crate::sharing::copy::take::Want;
use crate::sharing::service::{Listed, Not};
use crossbeam_channel::Receiver;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) const QUEST: &str = "Made-up Quest 2";

/// `st` has a folder of ROMs, and in it these files, which are one game.
pub(crate) fn rom_here(st: &mut AppState, name: &str, platform: &str, files: &[&str]) -> GameId {
    let roms = st.paths.home.join("roms");
    for f in files {
        std::fs::create_dir_all(roms.join(f).parent().unwrap()).unwrap();
        std::fs::write(roms.join(f), f).unwrap();
    }
    st.config.emulation = EmulationConfig::detect_nothing();
    st.config.emulation.rom_folders.insert("f1".into(), RomFolder { path: roms.clone(), ..Default::default() });
    let mut g = ScannedGame::new(Source::Emulator, files[0], name);
    g.emu = Some(EmuRef {
        platform: platform.into(),
        folder: "f1".into(),
        rom: roms.join(files[0]),
        files: files[1..].iter().map(|f| roms.join(f)).collect(),
        ..Default::default()
    });
    st.db.merge_scan(&[g], &[Source::Emulator]).unwrap();
    st.reload_library();
    id(st, name)
}

impl Two {
    /// The laptop asks the desktop for the files of `game`.
    fn files(&mut self, game: GameId) -> Result<Listed, Not> {
        let said = self.lap.asker(pc(&self.lap).id).unwrap().game_files(game);
        self.wait(said)
    }

    /// What the other PC's app says.
    pub(super) fn wait<T>(&mut self, said: Receiver<Result<T, Not>>) -> Result<T, Not> {
        let t = Instant::now();
        let now = std::cell::RefCell::new(None);
        self.until(|_| {
            *now.borrow_mut() = said.try_recv().ok();
            now.borrow().is_some() || t.elapsed() > Duration::from_secs(20)
        });
        now.into_inner().expect("an answer")
    }
}

#[test]
fn a_pc_sees_the_installed_games_only_once_it_is_allowed() {
    let mut t = Two::new(GAMES, GAMES);
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let hidden = id(&t.desk, "Racer");
    t.desk.db.set_hidden(hidden, true).unwrap();
    t.desk.reload_library();
    let ask = |t: &mut Two| {
        let said = t.lap.asker(pc(&t.lap).id).unwrap().installed();
        t.wait(said)
    };
    assert_eq!(ask(&mut t), Err(Not::No(No::Off)));
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    let shown = ask(&mut t).unwrap();
    let rom = shown.iter().find(|s| s.told.id == quest).unwrap();
    assert_eq!(rom.told.rom.as_ref().unwrap().console, "sony_playstation");
    assert!(shown.iter().all(|s| s.told.id != hidden));
    assert!(!serde_json::to_string(&shown).unwrap().contains(&*t.desk.paths.home.to_string_lossy()), "no path");
}

#[test]
fn a_pc_gets_the_files_of_a_game_only_once_it_is_allowed() {
    let mut t = Two::new(GAMES, GAMES);
    let files = ["ps1/Quest/q.cue", "ps1/Quest/q.bin", "vpn/key.bin"];
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &files);
    assert!(!pc(&t.desk).gives);
    assert_eq!(t.files(quest), Err(Not::No(No::Off)));
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    let l = t.files(quest).unwrap();
    assert_eq!(l.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["Quest/q.cue", "Quest/q.bin"]);
    let given = t.desk.sharing.given.lock()[&lap].clone();
    assert_eq!((given.name.as_str(), given.files.len()), (QUEST, 2), "this PC's player sees what goes");
    assert_eq!((l.main.as_str(), l.left), ("Quest/q.cue", vec!["key.bin".to_string()]));
    // What isn't an emulated game, isn't there, or isn't shown.
    let other = id(&t.desk, "Racer");
    assert_eq!(t.files(other), Err(Not::No(No::NotThere)));
    assert_eq!(t.files(9_999), Err(Not::No(No::NotThere)));
    t.desk.give_games_to(lap, false);
    assert_eq!(t.files(quest), Err(Not::No(No::Off)));
}

/// The permission is told when sharing starts, not only when the switch is turned.
#[test]
fn the_permission_is_there_after_a_restart() {
    let mut t = Two::new(GAMES, GAMES);
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    t.desk.config.sharing.enabled = true;
    t.desk.sharing_switched();
    // (It is on another port then, in tests: the desktop calls.)
    let to = super::super::saves::tests::place(&t.lap).unwrap().to_string();
    let key = pc(&t.desk).key;
    t.desk.db.paired_pc_seen(&key, "Laptop", &to, crate::model::now_unix()).unwrap();
    t.connect();
    assert!(t.files(quest).is_ok());
}

/// A game that runs there holds pieces up, also one that ran before sharing was switched on.
#[test]
fn nothing_is_read_while_a_game_runs_there() {
    let mut t = Two::new(GAMES, GAMES);
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let (lap, racer) = (pc(&t.desk).id, id(&t.desk, "Racer"));
    t.desk.give_games_to(lap, true);
    let list = t.files(quest).unwrap().list;
    let piece = |t: &mut Two| {
        let first = Want { file: 0, from: 0, size: 3 };
        let said = t.lap.asker(pc(&t.lap).id).unwrap().pieces(list.clone(), vec![first]);
        said.recv_timeout(Duration::from_secs(20)).unwrap().unwrap().remove(0)
    };
    assert_eq!(piece(&mut t), Ok(Some(b"ps1".to_vec())));
    t.desk.launcher.pretend_running(racer);
    t.until(|_| true);
    assert_eq!(piece(&mut t), Err(Not::No(No::Running)));
}

#[test]
fn the_folder_of_a_console_is_found() {
    let t = tempfile::tempdir().unwrap();
    let root = |id: &str, path: &str, platform: &str| {
        let path = t.path().join(path);
        std::fs::create_dir_all(&path).unwrap();
        crate::scan::emulation::roots::configured(
            id,
            &RomFolder { path, platform: platform.into(), ..Default::default() },
        )
    };
    let roots = [
        root("a", "roms", ""),
        root("b", "mine", "sony_playstation"),
        root("c", "roms/psx/deep", "nintendo_gameboyadvance"),
    ];
    let of = |rom: &str, platform: &str| {
        let e = EmuRef { platform: platform.into(), rom: t.path().join(rom), ..Default::default() };
        console_folder(&e, &roots).strip_prefix(t.path()).map(Path::to_path_buf).unwrap()
    };
    for (rom, platform, folder) in [
        ("roms/psx/RPG/q.cue", "sony_playstation", "roms/psx"),
        ("roms/psx/psx games/q.cue", "sony_playstation", "roms/psx"),
        ("roms/RPG/q.cue", "sony_playstation", "roms/RPG"),
        ("mine/RPG/q.cue", "sony_playstation", "mine"),
        ("roms/psx/deep/x/q.gba", "nintendo_gameboyadvance", "roms/psx/deep"),
        ("elsewhere/q.cue", "sony_playstation", "elsewhere"),
    ] {
        assert_eq!(of(rom, platform), Path::new(folder), "{rom}");
    }
}
