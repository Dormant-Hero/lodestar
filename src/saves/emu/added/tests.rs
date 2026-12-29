use super::super::tests::{Home, home, write};
use super::super::{Saves, saver};
use super::*;
use crate::emulation::detect::InstallKind;

/// A game of `platform` in the emulator `def` whose number can't be read.
fn quest(def: &str, platform: &str) -> Home {
    let mut h = home(platform, "roms/Quest.rom", &[]);
    if def != "retroarch" {
        h.install(def, def, InstallKind::Binary { path: h.home.join("bin/emulator") });
    }
    h
}

const LOW: &str = "00ab12cd";
const TITLE: &str = "0100ABCD12340000";
const USER: &str = "0123456789abcdef0123456789ABCDEF";

/// Each emulator with a folder for each game: one, and folders around it, in it or beside it that aren't.
fn folders() -> Vec<(&'static str, &'static str, String, Vec<String>)> {
    let around = |s: &str, more: &[&str]| more.iter().map(|m| format!("{s}{m}")).collect::<Vec<_>>();
    let title = "sd/Nintendo 3DS/0/0/title";
    let save = "nand/user/save";
    let (old, new) = (format!("{save}/0000000000000000"), format!("{save}/account"));
    let mut all = vec![];
    for def in ["azahar", "lime3ds", "citra"] {
        let not = around(
            title,
            &["", "/00040000", "/00040000/00ab12cd", "/00040000/00ab12cd/content", "/00040010/00ab12cd/data"],
        );
        all.push((def, "nintendo_3ds", format!("{title}/00040000/{LOW}/data"), not));
    }
    for def in ["eden", "citron", "sudachi"] {
        let its = format!("{old}/{USER}/{TITLE}");
        all.push((
            def,
            "nintendo_switch",
            its.clone(),
            vec![save.into(), old.clone(), format!("{old}/{USER}"), format!("{its}/a")],
        ));
        let its = format!("{new}/{USER}/{TITLE}");
        all.push((
            def,
            "nintendo_switch",
            format!("{its}/0"),
            vec![new.clone(), format!("{new}/{USER}"), its.clone(), format!("{its}/1")],
        ));
    }
    all.push((
        "ryujinx",
        "nintendo_switch",
        "bis/user/save/0000000000000001/0".into(),
        around(
            "bis",
            &[
                "",
                "/user",
                "/user/save",
                "/user/save/0000000000000001",
                "/user/save/0000000000000001/1",
                "/user/save/000000000000001F/0",
            ],
        ),
    ));
    let users = "home/1000/savedata";
    all.push((
        "shadps4",
        "sony_playstation4",
        format!("{users}/TEST12345"),
        around("home", &["", "/1000", "/1000/savedata", "/1000/savedata/x"]),
    ));
    all.push((
        "shadps4",
        "sony_playstation4",
        "user/savedata/1/TEST12345".into(),
        around("user/savedata", &["", "/1"]),
    ));
    let vita = "ux0/user/00/savedata";
    all.push((
        "vita3k",
        "sony_vita",
        format!("{vita}/TEST12345"),
        around("ux0/user", &["", "/00", "/00/savedata", "/00/trophy"]),
    ));
    let ps3 = "dev_hdd0/home/00000001/savedata";
    all.push((
        "rpcs3",
        "sony_playstation3",
        format!("{ps3}/TEST12345-AUTO"),
        around(
            "dev_hdd0/home",
            &["", "/00000001", "/00000001/savedata", "/00000001/savedata/.backup_TEST12345", "/00000001/trophy"],
        ),
    ));
    all.push((
        "ppsspp",
        "sony_psp",
        "psp/PSP/SAVEDATA/TEST12345DATA00".into(),
        around("psp", &["", "/PSP", "/PSP/SAVEDATA", "/PSP/SYSTEM"]),
    ));
    let wiiu = "mlc01/usr/save/00050000";
    all.push((
        "cemu",
        "nintendo_wiiu",
        format!("{wiiu}/{LOW}/user"),
        around(wiiu, &["", "/00ab12cd", "/00ab12cd/meta", "/00ab12cd/user/80000001"]),
    ));
    let wii = "Wii/title";
    all.push((
        "dolphin",
        "nintendo_wii",
        format!("{wii}/00010000/{LOW}/data"),
        around(wii, &["", "/00010000", "/00010000/00ab12cd", "/00000001/00000002/data"]),
    ));
    all.push((
        "mame",
        "arcade",
        "mame/nvram/Quest".into(),
        around("mame", &["", "/nvram", "/nvram/Quests", "/roms/Quest"]),
    ));
    all
}

#[test]
fn a_games_own_folder_is_taken_as_it_is_and_no_other() {
    for (def, platform, its, not) in folders() {
        let mut h = quest(def, platform);
        assert!(matches!(of(def, platform), Add::Folder(_)), "{def}");
        let dir = h.home.join("x").join(&its);
        write(&dir.join("deep/a.bin"), b"save");
        write(&dir.join("settings.ini"), b"save");
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        assert!(h.found().is_empty() && h.unplaced().is_some(), "{def}");
        h.own = vec![dir.clone()];
        let saves = h.emu().saves(&h.own);
        assert_eq!(h.found(), ["deep/a.bin", "settings.ini"].map(|f| format!("x/{its}/{f}")), "{def}");
        assert!(saves.not_its.is_empty() && saves.holds(&dir.join("anything")), "{def}");
        // With a key in it, none of it.
        let key = write(&dir.join("deep/prod.keys"), b"key");
        assert!(h.found().is_empty(), "{def}");
        std::fs::remove_file(key).unwrap();
        // Folders of many games' saves, and others that can't be told to be one game's.
        for n in not {
            let at = h.home.join("x").join(&n);
            write(&at.join("b.bin"), b"others");
            h.own = vec![at.clone()];
            let saves = h.emu().saves(&h.own);
            assert_eq!(h.found(), Vec::<String>::new(), "{def}: {n}");
            assert!(!saves.holds(&at.join("b.bin")), "{def}: {n}");
            let [(d, why)] = &saves.not_its[..] else { panic!("{def}: {n}") };
            assert!(*d == at && why.contains("Choose"), "{def}: {why}");
        }
    }
}

/// A PlayStation 3 or PSP save may have any name: what the console writes with each one tells.
#[test]
fn a_save_of_any_name_is_told_by_what_is_in_it() {
    for (def, platform, all) in
        [("rpcs3", "sony_playstation3", "home/00000001/savedata"), ("ppsspp", "sony_psp", "PSP/SAVEDATA")]
    {
        let mut h = quest(def, platform);
        let dir = h.home.join(all).join("QUEST_SAVE");
        h.own = vec![dir.clone()];
        write(&dir.join("a.bin"), b"save");
        assert!(h.found().is_empty() && h.emu().saves(&h.own).not_its.len() == 1, "{def}");
        write(&dir.join("PARAM.SFO"), b"sfo");
        assert_eq!(h.found().len(), 2, "{def}");
        // One that is gone can come back.
        std::fs::remove_dir_all(&dir).unwrap();
        let saves = h.emu().saves(&h.own);
        assert!(saves.not_its.is_empty() && saves.holds(&dir.join("a.bin")), "{def}");
    }
}

/// What Lodestar finds by itself isn't taken twice, nor is a folder around it.
#[test]
fn a_folder_lodestar_finds_itself_stays_its_own() {
    let mut h = super::super::tests::madeup_home();
    let all = h.home.join("MadeUp/SAVES");
    let found = h.found();
    h.own = vec![all.join("TEST12345DATA00")];
    let saves = h.emu().saves(&h.own);
    assert_eq!((h.found(), saves.sets.len(), saves.not_its.len()), (found.clone(), 1, 0));
    h.own = vec![all];
    let saves = h.emu().saves(&h.own);
    assert_eq!((h.found(), saves.sets.len(), saves.not_its.len()), (found, 1, 1));
}

/// Where the emulator's folder is a link, or its settings name another, the folder above a save's own may have any name.
#[test]
fn a_folder_around_the_games_own_may_have_another_name() {
    let mut h = quest("ppsspp", "sony_psp");
    let (all, link) = (h.home.join("Sync/psp"), h.home.join("PSP/SAVEDATA"));
    for d in ["TEST12345DATA00", "TEST99999DATA00"] {
        write(&all.join(d).join("PARAM.SFO"), b"sfo");
    }
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&all, &link).unwrap();
    h.own = vec![link.join("TEST12345DATA00")];
    assert_eq!(h.found(), ["Sync/psp/TEST12345DATA00/PARAM.SFO"]);
    // Not where it says nothing, nor another's under the game's name.
    for d in [all.join("TEST12345DATA00"), link.clone(), all.clone()] {
        h.own = vec![d];
        assert!(h.found().is_empty() && h.emu().saves(&h.own).not_its.len() == 1);
    }
    std::os::unix::fs::symlink(all.join("TEST99999DATA00"), all.join("QUEST")).unwrap();
    h.own = vec![link.join("QUEST")];
    assert!(h.found().is_empty());

    let mut h = quest("shadps4", "sony_playstation4");
    let all = h.home.join("ps4");
    for d in ["1/TEST12345", "2/TEST12345", "1/other"] {
        write(&all.join(d).join("a.bin"), b"save");
    }
    h.own = vec![all.join("1/TEST12345")];
    assert!(h.found().is_empty());
    let set = format!("[GUI]\nsaveDataPath = \"{}\"\n", all.display());
    write(&h.home.join(".local/share/shadPS4/config.toml"), set.as_bytes());
    assert_eq!(h.found(), ["ps4/1/TEST12345/a.bin"]);
    for d in ["", "1", "1/other"] {
        h.own = vec![all.join(d)];
        assert!(h.found().is_empty() && h.emu().saves(&h.own).not_its.len() == 1, "{d}");
    }
}

#[test]
fn files_named_like_the_game_still_count_in_retroarch() {
    let mut h = quest("retroarch", "nintendo_gameboyadvance");
    for f in ["Quest.srm", "Other.srm", "deep/Quest.sav"] {
        write(&h.home.join("mine").join(f), b"save");
    }
    h.own = vec![h.home.join("mine")];
    assert_eq!(h.found(), ["mine/Quest.srm", "mine/deep/Quest.sav"]);
    let saves: Saves = h.emu().saves(&h.own);
    assert!(saves.sets.is_empty() && saves.not_its.is_empty());
}

/// Every reason there is, with a name for the emulator. (A new one doesn't build before it is here.)
fn every() -> Vec<Unplaced> {
    use Unplaced::*;
    let e = || "Emulator".to_string();
    let all = vec![
        NotLooked,
        NoEmulator,
        Emulator(e()),
        Emulator(format!("RPCS3{}", rpcs3::CLASSICS)),
        Core(e()),
        Shared(e()),
        Card(e()),
        Number(e()),
        OtherNames(e()),
        Namesake(e()),
        Packed(e()),
        Settings(e()),
        Profile(e()),
        Moved(e()),
        Renumbered(e()),
        Unlisted(e()),
        HalfSaved(e()),
        LostUser(e()),
        Unread(e()),
        Arguments,
        Away(e()),
    ];
    for u in &all {
        match u {
            NotLooked | NoEmulator | Arguments => {}
            Emulator(_) | Core(_) | Shared(_) | Card(_) | Number(_) | OtherNames(_) | Namesake(_) => {}
            Packed(_) | Settings(_) | Profile(_) | Moved(_) | Away(_) => {}
            Renumbered(_) | Unlisted(_) | HalfSaved(_) | LostUser(_) | Unread(_) => {}
        }
    }
    all
}

/// The way each sentence names works for that emulator, or it names none.
#[test]
fn every_reason_names_a_way_that_works_or_none() {
    // What a save of its own is called where the player has to choose the file.
    let file = |def: &str, platform: &str| match (def, platform) {
        ("dolphin", _) => "01-GAME-quest.gci",
        ("flycast", "sega_dreamcast") => "T-12345_vmu_save_A1.bin",
        ("flycast", _) => "quest.zip.nvmem",
        ("duckstation", _) => "Quest (Europe)_1.mcd",
        ("supermodel", _) => "quest.nv",
        ("ares", _) => "Another.ram",
        ("mupen64plus" | "rmg" | "gopher64", _) => "QUEST-1A2B3C4D.eep",
        _ => "Another.sav",
    };
    let one = |def: &str| match def {
        "mame" | "supermodel" => vec!["arcade"],
        "flycast" => vec!["sega_dreamcast", "arcade"],
        "dolphin" => vec!["nintendo_wii", "nintendo_gamecube"],
        "duckstation" => vec!["sony_playstation"],
        "pcsx2" => vec!["sony_playstation2"],
        "mupen64plus" | "rmg" | "gopher64" => vec!["nintendo_64"],
        "melonds" => vec!["nintendo_ds"],
        "retroarch" | "mgba" | "snes9x" | "mesen" | "mednafen" | "ares" => vec!["nintendo_gameboyadvance"],
        d => folders().into_iter().filter(|f| f.0 == d).map(|f| f.1).take(1).collect(),
    };
    for id in saver::ids() {
        let platforms = one(id);
        assert!(!platforms.is_empty(), "{id}");
        for platform in platforms {
            let add = of(id, platform);
            assert!(!matches!(add, Add::Unsure), "{id} {platform}: say what its saves are");
            for why in every() {
                let line = why.line();
                let Some(hint) = hint(&why, add) else {
                    assert!(!line.contains("Add f"), "{line}");
                    continue;
                };
                let said = format!("{line} {}", hint.text);
                assert!(said.contains("Add file…") == hint.file && said.contains("Add folder…") != hint.file, "{said}");
                let mut h = quest(id, platform);
                if hint.file {
                    let f = write(&h.home.join("mine").join(file(id, platform)), b"save");
                    h.own = vec![f];
                    assert_eq!(h.found().len(), 1, "{id} {platform}: {said}");
                } else if let Some(f) = folders().into_iter().find(|f| f.0 == id && f.1 == platform) {
                    let dir = h.home.join(f.2);
                    write(&dir.join("a.bin"), b"save");
                    h.own = vec![dir];
                    assert_eq!(h.found().len(), 1, "{id} {platform}: {said}");
                } else if !matches!(why, Unplaced::OtherNames(_)) {
                    // (Only RPCS3 has that one.)
                    write(&h.home.join("mine/Quest.srm"), b"save");
                    h.own = vec![h.home.join("mine")];
                    assert_eq!(h.found().len(), 1, "{id} {platform}: {said}");
                }
            }
        }
    }
    // On memory cards, and in files of all games, nothing can be added.
    for (why, add) in [(Unplaced::Card("PCSX2".into()), Add::Nothing), (Unplaced::Shared("X".into()), Add::Named)] {
        assert_eq!(hint(&why, add), None);
    }
}
