use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;
use std::path::{Path, PathBuf};

const DATA: &str = ".local/share/Cemu";

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/Cemu") }
}

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_wiiu", "wiiu/Quest/code/quest.rpx", &[]);
    h.install("cemu", "Cemu", kind(&h.home));
    is(&h, "000500001010ab00");
    h
}

fn is(h: &Home, title: &str) {
    let xml = format!("<?xml version=\"1.0\"?><app><title_id type=\"hexBinary\">{title}</title_id></app>");
    write(&h.home.join("roms/wiiu/Quest/code/app.xml"), xml.as_bytes());
}

/// Saves of the first account, a second one and all together, with much that isn't the game's; those that are.
fn fill(h: &Home, mlc: &str, id: &str) -> Vec<String> {
    let own = ["80000001", "80000002", "common"].map(|a| format!("{mlc}/usr/save/00050000/{id}/user/{a}/game.sav"));
    let beside = [
        format!("save/00050000/{id}/meta/meta.xml"),
        "save/00050000/1010ab01/user/80000001/game.sav".into(),
        "save/0005000e/1010ab00/user/80000001/game.sav".into(),
        "save/system/act/80000001/account.dat".into(),
        "save/system/act/80000002/account.dat".into(),
        "title/00050000/1010ab00/code/quest.rpx".into(),
    ];
    for f in own.iter().cloned().chain(beside.map(|f| format!("{mlc}/usr/{f}"))) {
        write(&h.home.join(f), b"save");
    }
    own.to_vec()
}

#[test]
fn every_accounts_save_of_the_game_is_found() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str, &str); 4] = [
        (native, "", DATA),
        (native, "bin/portable/x", "bin/portable"),
        (|_| InstallKind::Flatpak { app_id: "info.cemu.Cemu".into() }, "", ".var/app/info.cemu.Cemu/data/Cemu"),
        (
            |h| InstallKind::AppImage { path: h.join("Apps/Cemu.AppImage") },
            "Apps/Cemu.AppImage.home/x",
            "Apps/Cemu.AppImage.home/.local/share/Cemu",
        ),
    ];
    for (kind, marker, data) in kinds {
        let h = quest(kind);
        if !marker.is_empty() {
            write(&h.home.join(marker), b"");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let own = fill(&h, &format!("{data}/mlc01"), "1010ab00");
        assert_eq!((h.found(), h.unplaced()), (own.clone(), None), "{data}");
        // An update's saves are its game's.
        is(&h, "0005000e1010ab00");
        assert_eq!(h.found(), own);
    }
}

#[test]
fn a_folder_in_capitals_isnt_read() {
    let h = quest(native);
    fill(&h, &format!("{DATA}/mlc01"), "1010AB00");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Moved("Cemu".into()))));
    let dir = h.home.join(DATA).join("mlc01/usr/save/00050000");
    // The game was started since: Cemu made the folders, and nothing is in them.
    for a in ["common", "80000001"] {
        std::fs::create_dir_all(dir.join("1010ab00/user").join(a)).unwrap();
    }
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Moved("Cemu".into()))));
    let old = PathBuf::from("1010AB00/user/80000001/game.sav");
    assert!(h.emu().saves(&[]).place(&dir, &[old], &["Cemu".into()]).unwrap_err().contains("another kind of folder"));
    let own = fill(&h, &format!("{DATA}/mlc01"), "1010ab00");
    assert_eq!((h.found(), h.unplaced()), (own, None));
}

#[test]
fn a_moved_storage_counts_and_one_that_is_away_is_said() {
    let mut h = quest(native);
    fill(&h, &format!("{DATA}/mlc01"), "1010ab00");
    let mine = fill(&h, "wiiu/mlc", "1010ab00");
    let set = |h: &Home, path: &str| {
        let xml = format!("<content><mlc_path>{path}</mlc_path><Account><token>made-up</token></Account></content>");
        write(&h.home.join(".config/Cemu/settings.xml"), xml.as_bytes());
    };
    set(&h, &h.home.join("wiiu/mlc").display().to_string());
    assert_eq!((h.found(), h.unplaced()), (mine, None));
    unread_settings_are_said(&h, ".config/Cemu/settings.xml");
    set(&h, "/gone/mlc");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Cemu".into()))));
    set(&h, "");
    assert_eq!(h.found().len(), 3);
    h.reg.emulators[0].args = "--cos-argstr x".into();
    assert_eq!(h.found().len(), 3);
    for args in ["-m /x", "-m/x", "--mlc=/x", "-MLC /x", "--cos-mounts /x:/vol/save/"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
}

#[test]
fn a_save_goes_back_to_its_account_or_nowhere() {
    let h = quest(native);
    let dir = h.home.join(DATA).join("mlc01/usr/save/00050000");
    let place = |account: &str| {
        let file = PathBuf::from(format!("1010ab00/user/{account}/game.sav"));
        h.emu().saves(&[]).place(&dir, &[file], &["Cemu".into()])
    };
    // (Cemu makes the first one when there is none.)
    assert_eq!((place("80000001"), place("common")), (Ok(dir.clone()), Ok(dir.clone())));
    assert!(place("80000002").unwrap_err().contains("isn't in Cemu any more"));
    let left = dir.join("1010ab00/user/80000002");
    write(&left.join("game.sav"), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Profile("Cemu".into()))));
    let shared = write(&dir.join("1010ab00/user/common/game.sav"), b"save");
    assert_eq!((h.found().len(), h.unplaced()), (1, None), "the one all accounts share");
    std::fs::remove_file(shared).unwrap();
    std::fs::create_dir_all(h.home.join(DATA).join("mlc01/usr/save/system/act/80000002")).unwrap();
    assert_eq!((h.found().len(), h.unplaced()), (1, None));
    // The first one was deleted.
    assert!(place("80000001").unwrap_err().contains("isn't in Cemu any more"));
    assert!(h.emu().saves(&[]).restore_notes().is_empty());
    write(&dir.join("1010ab00/user/80000001/game.sav"), b"save");
    assert_eq!((h.found().len(), h.unplaced()), (1, None), "those of the other one are found as before");
    assert_eq!(h.emu().saves(&[]).restore_notes(), [OLD_ACCOUNT]);
}

#[test]
fn a_game_that_doesnt_say_its_title_is_said() {
    let mut h = quest(native);
    fill(&h, &format!("{DATA}/mlc01"), "1010ab00");
    h.game.emu.as_mut().unwrap().rom = write(&h.home.join("roms/wiiu/Quest.wux"), b"WUX0");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Cemu".into()))));
}
