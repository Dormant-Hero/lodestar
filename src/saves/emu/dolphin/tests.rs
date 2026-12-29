use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;

fn quest(id: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_gamecube", "gc/Quest.iso", &[]);
    h.install("dolphin", "Dolphin", kind(&h.home));
    h.game.emu.as_mut().unwrap().serial = Some(id.into());
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/dolphin-emu") }
}

fn gci(code: &str) -> Vec<u8> {
    [code.as_bytes(), &[0; 0x3c], &[7; 0x2000]].concat()
}

/// Saves of the game GTSE and another's in `dir`; those that are its.
fn fill(h: &Home, dir: &str) -> Vec<String> {
    let own = ["01-GTSE-data.gci", "Finished.gci"].map(|f| format!("{dir}/{f}"));
    own.iter().for_each(|f| drop(write(&h.home.join(f), &gci("GTSE"))));
    // (Dolphin goes by what is in it: the last two are the other game's, or none.)
    for (f, is) in [("01-GOTE-data.gci", "GOTE"), ("02-GTSE-x.gci", "GOTE"), ("cut.gci", "GT")] {
        write(&h.home.join(dir).join(f), &if is.len() == 4 { gci(is) } else { is.into() });
    }
    for f in ["01-GTSE-data.gci.deleted", "MC_SYSTEM_AREA", "old/01-GTSE-data.gci"] {
        write(&h.home.join(dir).join(f), &gci("GTSE"));
    }
    own.to_vec()
}

#[test]
fn a_games_saves_are_the_files_with_its_code() {
    type Kind = fn(&Path) -> InstallKind;
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/Dolphin.AppImage") };
    let kinds: [(Kind, &str, &str); 5] = [
        (native, "", ".local/share/dolphin-emu"),
        (native, "bin/portable.txt", "bin/User"),
        (native, ".dolphin-emu/x", ".dolphin-emu"),
        (
            |_| InstallKind::Flatpak { app_id: "org.DolphinEmu.dolphin-emu".into() },
            "",
            ".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu",
        ),
        (appimage, "Apps/Dolphin.AppImage.home/x", "Apps/Dolphin.AppImage.home/.local/share/dolphin-emu"),
    ];
    for (kind, marker, user) in kinds {
        let h = quest("GTSE01", kind);
        if !marker.is_empty() {
            write(&h.home.join(marker), b"");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{user}: known, and nothing saved yet");
        let own = fill(&h, &format!("{user}/GC/USA/Card A"));
        // (Nothing is in slot B until the player puts it there.)
        fill(&h, &format!("{user}/GC/USA/Card B"));
        assert_eq!((h.found(), h.unplaced()), (own, None), "{user}");
    }
}

const CARDS: &str = ".local/share/dolphin-emu/GC";
const SETTINGS: &str = ".config/dolphin-emu/Dolphin.ini";

fn set(h: &Home, file: &str, text: &str) {
    write(&h.home.join(file), text.replace("~", h.home.to_str().unwrap()).as_bytes());
}

#[test]
fn a_games_region_has_a_folder_of_its_own() {
    for (id, dir) in [("GTSE01", "USA"), ("GTSJ01", "JAP"), ("GTSP01", "EUR"), ("GTSD01", "EUR"), ("GTSK01", "JAP")] {
        let h = quest(id, native);
        let dirs: Vec<PathBuf> = h.emu().saves(&[]).dirs().cloned().collect();
        assert_eq!(dirs, [h.home.join(CARDS).join(dir).join("Card A")], "{id}");
    }
    // A Korean game in English has the code of an American one.
    let h = quest("GTSE01", native);
    let own = fill(&h, &format!("{CARDS}/JAP/Card A"));
    assert_eq!(h.found(), own);
}

#[test]
fn the_players_own_folder_and_a_games_own_settings_count() {
    let h = quest("GTSE01", native);
    let usual = fill(&h, &format!("{CARDS}/USA/Card A"));
    let mine = fill(&h, "Saves/gc/USA");
    let exact = fill(&h, "Saves/exact");
    for path in ["~/Saves/gc", "~/Saves/gc/", "~/Saves/gc/USA", "~/Saves/gc/JPN", "\"~/Saves/gc/EUR/\""] {
        set(&h, SETTINGS, &format!("[General]\nx = 1\n[Core]\nSlotA = 8\nGCIFolderAPath = {path}\n"));
        assert_eq!((h.found(), h.unplaced()), (mine.clone(), None), "{path}");
    }
    let own = ".local/share/dolphin-emu/GameSettings";
    set(&h, &format!("{own}/G.ini"), "[Core]\nGCIFolderAPath =\n");
    assert_eq!(h.found(), usual);
    set(&h, &format!("{own}/GTSE01.ini"), "[Dolphin.Core]\nGCIFolderAPathOverride = ~/Saves/exact\n");
    assert_eq!(h.found(), exact);
    // Both slots.
    set(&h, &format!("{own}/GTSE01.ini"), "[Core]\nSlotB = 8\n");
    let both = [usual, fill(&h, &format!("{CARDS}/USA/Card B"))].concat();
    assert_eq!((h.found(), h.unplaced()), (both, None));
    set(&h, &format!("{own}/GTSE01.ini"), "[Core]\nSlotA = 255\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "it can't save at all");
    // One for a revision of the disc counts over them all, for that one.
    let one = format!("{own}/GTSE01r1.ini");
    set(&h, &one, "[Dolphin.Core]\nSlotA = 1\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Dolphin".into()))));
    // (What it says is so anyway.)
    set(&h, &format!("{own}/GTSE01.ini"), "");
    std::fs::remove_file(h.home.join(own).join("G.ini")).unwrap();
    set(&h, SETTINGS, "[Core]\nSlotB = 255\n");
    set(&h, &one, "[Core]\nCPUThread = True\nSlotA = 8\nSlotB = 255\nGCIFolderAPath =\n");
    assert_eq!((h.found().len(), h.unplaced()), (2, None));
    // The other slot alone.
    set(&h, &one, "[Core]\nSlotB = 8\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Dolphin".into()))));
}

#[test]
fn what_cant_be_told_is_said() {
    let mut h = quest("GTSE01", native);
    fill(&h, &format!("{CARDS}/USA/Card A"));
    for args in ["-u /x", "--user=/x", "-C Dolphin.Core.SlotA=1", "--config=Dolphin.Core.GCIFolderAPath=/x"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    // (The last moves only Wii games' saves.)
    for args in ["-C Dolphin.Core.EnableCheats=True", "-C Dolphin.General.NANDRootPath=/x"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found().len(), h.unplaced()), (2, None), "{args}");
    }
    set(&h, SETTINGS, "[Core]\nSlotA = 1\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Card("Dolphin".into()))));
    set(&h, SETTINGS, "[Core]\nGCIFolderAPath = /gone/away/USA\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Dolphin".into()))));
    set(&h, SETTINGS, "");
    h.game.emu.as_mut().unwrap().serial = Some("GTSE".into());
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Dolphin".into()))));
    let e = h.game.emu.as_mut().unwrap();
    (e.serial, e.platform) = (Some("GTSE01".into()), "arcade".into());
    (h.game.edits.emulator, h.game.edits.emulator_profile) = (Some("dolphin".into()), Some("default".into()));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Dolphin".into()))));
}

#[test]
fn another_games_save_is_never_written_over() {
    let h = quest("GTSE01", native);
    let dir = h.home.join(CARDS).join("USA/Card A");
    fill(&h, &format!("{CARDS}/USA/Card A"));
    let saves = h.emu().saves(&[]);
    // Those of the game, there or gone, and one the player gave a name of its own.
    for f in ["01-GTSE-data.gci", "01-GTSE-more.gci", "Finished.gci", "Before the end.gci"] {
        assert!(saves.holds(&dir.join(f)), "{f}");
    }
    for f in
        ["01-GOTE-data.gci", "01-GOTE-gone.gci", "02-GTSE-x.gci", "cut.gci", "../x.gci", "old/a.gci", "MC_SYSTEM_AREA"]
    {
        assert!(!saves.holds(&dir.join(f)), "{f}");
    }
}

/// The cards in one file that are here, by name and place.
fn cards(h: &Home) -> Vec<(String, String)> {
    let all = super::super::card::cards(&h.reg).into_iter().map(|(c, _)| {
        assert!(matches!(&c.on, On::Saves(Some(v)) if v.len() == 1), "{c:?}");
        (c.name, c.path.strip_prefix(&h.home).unwrap_or(&c.path).to_string_lossy().into_owned())
    });
    all.collect()
}

#[test]
fn a_card_in_one_file_is_an_item_of_its_own() {
    let h = quest("GTSE01", native);
    let one = super::super::gccard::tests::card(&[("GTSE01", "data", 1)]);
    let at = |name: &str| format!("{CARDS}/{name}");
    for f in ["MemoryCardA.USA.raw", "MemoryCardA.EUR.raw", "MemoryCardA.JAP.251.raw", "MemoryCardB.USA.raw"] {
        write(&h.home.join(at(f)), &one);
    }
    // (Others' files.)
    for f in ["MemoryCardA.raw", "MemoryCardA.USA.raw.bak", "MemoryCardA.USA.old.raw", "MemoryCardA.XYZ.raw"] {
        write(&h.home.join(at(f)), &one);
    }
    assert_eq!(cards(&h), [], "Dolphin doesn't use them as it is set up");
    set(&h, SETTINGS, "[Core]\nSlotA = 1\n");
    let usual = |region: &str, file: &str| (format!("Dolphin memory card A ({region})"), at(file));
    let all = [
        usual("EUR", "MemoryCardA.EUR.raw"),
        usual("JAP, 251 blocks", "MemoryCardA.JAP.251.raw"),
        usual("USA", "MemoryCardA.USA.raw"),
    ];
    assert_eq!(cards(&h), all);
    assert_eq!(h.unplaced(), Some(Unplaced::Card("Dolphin".into())));
    // A path of the player's, whatever region it says, and one of a game's own.
    set(&h, SETTINGS, "[Core]\nSlotA = 1\nMemcardAPath = \"~/Saves/all.EUR.raw\"\n");
    write(&h.home.join("Saves/all.USA.raw"), &one);
    write(&h.home.join("Saves/racer.EUR.raw"), &one);
    let own = ".local/share/dolphin-emu/GameSettings/GOTP52.ini";
    set(&h, own, "[Core]\nMemcardAPath = ~/Saves/racer.raw\n");
    let mine = [
        ("Dolphin memory card A (USA)".to_string(), "Saves/all.USA.raw".to_string()),
        ("Dolphin memory card (racer.EUR)".into(), "Saves/racer.EUR.raw".into()),
    ];
    assert_eq!(cards(&h), mine);
    // Only for that game.
    set(&h, SETTINGS, "[Core]\nMemcardAPath = ~/Saves/all.raw\n");
    set(&h, own, "[Core]\nSlotA = 1\n");
    assert_eq!(cards(&h), mine[..1]);
    assert_eq!(h.unplaced(), None, "this one has files of its own");
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest("GTSE01", native);
    fill(&h, ".local/share/dolphin-emu/GC/USA/Card A");
    for file in [".config/dolphin-emu/Dolphin.ini", ".local/share/dolphin-emu/GameSettings/GTS.ini"] {
        unread_settings_are_said(&h, file);
    }
}

/// The Wii game RTSE01.
fn wii(rom: &str) -> Home {
    let mut h = quest("RTSE01", native);
    let e = h.game.emu.as_mut().unwrap();
    (e.platform, e.rom) = ("nintendo_wii".into(), write(&h.home.join("roms/wii").join(rom), b"rom"));
    h
}

/// Saves in a folder of the console's storage and much that isn't one; those that are.
fn fill_wii(h: &Home, storage: &str, first: &str) -> Vec<String> {
    // ("RTSE" in the numbers of its letters.)
    let its = format!("{storage}/title/{first}/52545345");
    let own = ["banner.bin", "nocopy/more.dat", "save__2f__1.bin"].map(|f| format!("{its}/data/{f}"));
    let beside = [
        format!("{its}/content/title.tmd"),
        format!("{storage}/title/{first}/52545350/data/banner.bin"),
        format!("{storage}/title/00010001/52545345/data/banner.bin"),
        format!("{storage}/ticket/{first}/52545345.tik"),
    ];
    own.iter().chain(&beside).for_each(|f| drop(write(&h.home.join(f), b"save")));
    own.to_vec()
}

const STORAGE: &str = ".local/share/dolphin-emu/Wii";

#[test]
fn a_wii_games_folder_is_found_by_its_code() {
    for first in ["00010000", "00010004"] {
        let h = wii("Quest.rvz");
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
        let own = fill_wii(&h, STORAGE, first);
        assert_eq!((h.found(), h.unplaced()), (own, None), "{first}");
    }
}

#[test]
fn a_wii_games_storage_can_be_moved() {
    let mut h = wii("Quest.rvz");
    fill_wii(&h, STORAGE, "00010000");
    let mine = fill_wii(&h, "Saves/wii", "00010000");
    set(&h, SETTINGS, "[General]\nNANDRootPath = ~/Saves/wii\n[Core]\nSlotA = 1\n");
    assert_eq!((h.found(), h.unplaced()), (mine, None));
    unread_settings_are_said(&h, SETTINGS);
    set(&h, SETTINGS, "[General]\nNANDRootPath = /gone/wii\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Dolphin".into()))));
    set(&h, SETTINGS, "");
    for args in ["-u /x", "-C Dolphin.General.NANDRootPath=/x"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    h.reg.emulators[0].args.clear();
    let own = ["RTSE01", "RTS", "R", "RTSE01r2"].map(|n| format!(".local/share/dolphin-emu/GameSettings/{n}.ini"));
    for file in &own {
        set(&h, file, "[Dolphin.General]\nNANDRootPath = /x\n");
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Dolphin".into()))), "{file}");
        set(&h, file, "[Core]\nSlotA = 1\n");
        assert_eq!((h.found().len(), h.unplaced()), (3, None), "{file}");
    }
    set(&h, ".local/share/dolphin-emu/GameSettings/RTSP01.ini", "[Dolphin.General]\nNANDRootPath = /x\n");
    set(&h, &own[0], "[Dolphin.General]\nNANDRootPath =\n");
    assert_eq!((h.found().len(), h.unplaced()), (3, None), "another game's, and one that names none");
    h.game.emu.as_mut().unwrap().serial = Some("RT".into());
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Dolphin".into()))));
}
