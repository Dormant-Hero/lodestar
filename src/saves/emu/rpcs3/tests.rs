use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;
use std::path::PathBuf;

const DATA: &str = ".config/rpcs3";

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/rpcs3") }
}

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("sony_playstation3", "ps3/Quest.iso", &[]);
    h.install("rpcs3", "RPCS3", kind(&h.home));
    h.game.emu.as_mut().unwrap().serial = Some("TEST-12345".into());
    h
}

/// Two saves of the game for the first user and one for another, with much that isn't its; those that are its.
fn fill(h: &Home, drive: &str) -> Vec<String> {
    let own = ["00000001/savedata/TEST12345-AUTO", "00000001/savedata/TEST12345SAVE01", "00000002/savedata/TEST12345"]
        .map(|f| format!("{drive}/home/{f}/PARAM.SFO"));
    let beside = [
        "00000001/savedata/TEST12346SAVE01/PARAM.SFO",
        "00000001/savedata/.backup_TEST12345SAVE01/PARAM.SFO",
        "00000001/savedata/.working_TEST12345SAVE01/PARAM.SFO",
        "00000001/exdata/TEST12345.rap",
        "00000001/trophy/TEST12345/TROPUSR.DAT",
        "00000001/localusername",
        "00000000/savedata/TEST12345/PARAM.SFO",
        "guest/savedata/TEST12345/PARAM.SFO",
    ];
    for f in own.iter().cloned().chain(beside.map(|f| format!("{drive}/home/{f}"))) {
        write(&h.home.join(f), b"save");
    }
    write(&h.home.join(drive).join("game/TEST12345/USRDIR/EBOOT.BIN"), b"game");
    own.to_vec()
}

#[test]
fn every_users_saves_of_the_game_are_found() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str, &str); 4] = [
        (native, "", DATA),
        (native, "bin/portable/x", "bin/portable"),
        (|_| InstallKind::Flatpak { app_id: "net.rpcs3.RPCS3".into() }, "", ".var/app/net.rpcs3.RPCS3/config/rpcs3"),
        (
            |h| InstallKind::AppImage { path: h.join("Apps/rpcs3.AppImage") },
            "Apps/rpcs3.AppImage.home/x",
            "Apps/rpcs3.AppImage.home/.config/rpcs3",
        ),
    ];
    for (kind, marker, data) in kinds {
        let h = quest(kind);
        if !marker.is_empty() {
            write(&h.home.join(marker), b"");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let own = fill(&h, &format!("{data}/dev_hdd0"));
        assert_eq!((h.found(), h.unplaced()), (own, None), "{data}");
    }
}

#[test]
fn a_moved_drive_counts_and_one_that_is_away_is_said() {
    let h = quest(native);
    let usual = fill(&h, &format!("{DATA}/dev_hdd0"));
    let mine = fill(&h, "ps3/dev_hdd0");
    let vfs = h.home.join(DATA).join("vfs.yml");
    let set = |text: &str| drop(write(&vfs, text.replace('~', h.home.to_str().unwrap()).as_bytes()));
    for text in [
        "$(EmulatorDir): \"\"\n/dev_hdd0/: ~/ps3/dev_hdd0/\n/dev_flash/: $(EmulatorDir)dev_flash/\n",
        "$(EmulatorDir): ~/ps3/\n/dev_hdd0/: $(EmulatorDir)dev_hdd0/\n",
        "\"$(EmulatorDir)\": \"~/ps3\"\n/dev_hdd0/: \"$(EmulatorDir)dev_hdd0/\"\n",
        "$(EmulatorDir): ~/ps3/\n/dev_hdd0/: \"\"\n",
        "$(EmulatorDir): ~/ps3/\n",
    ] {
        set(text);
        assert_eq!((h.found(), h.unplaced()), (mine.clone(), None), "{text}");
    }
    for text in ["$(EmulatorDir): \"\"\n/dev_hdd0/: $(EmulatorDir)dev_hdd0/\n", "/dev_hdd0/: \"\"\n", ""] {
        set(text);
        assert_eq!((h.found(), h.unplaced()), (usual.clone(), None), "{text}");
    }
    for text in ["/dev_hdd0/: /gone/dev_hdd0/\n", "$(EmulatorDir): /gone\n", "/dev_hdd0/: dev_hdd0/\n"] {
        set(text);
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("RPCS3".into()))), "{text}");
    }
    set("/dev_hdd0/: \"\\x2fmnt\"\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("RPCS3".into()))));
    std::fs::remove_file(&vfs).unwrap();
    unread_settings_are_said(&h, &format!("{DATA}/vfs.yml"));
}

#[test]
fn a_game_without_a_number_or_saves_under_it_is_said() {
    let mut h = quest(native);
    let users = h.home.join(DATA).join("dev_hdd0/home");
    write(&users.join("00000001/savedata/.backup_TEST99999-1/PARAM.SFO"), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "no save");
    // (Another game's, or this one's from another edition.)
    for other in ["TEST99999-1", "QUESTSAVE"] {
        let dir = users.join("00000001/savedata").join(other);
        write(&dir.join("PARAM.SFO"), b"save");
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::OtherNames("RPCS3".into()))), "{other}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    let card = h.home.join(DATA).join("dev_hdd0/savedata/vmc/TEST12345_mc1.VM1");
    write(&card, b"card");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("RPCS3 (PS1 Classics)".into()))));
    std::fs::remove_file(card).unwrap();
    let own = fill(&h, &format!("{DATA}/dev_hdd0"));
    assert_eq!((h.found(), h.unplaced()), (own, None));
    for number in ["Quest", "TEST1234", "TEST-1234*"] {
        h.game.emu.as_mut().unwrap().serial = Some(number.into());
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("RPCS3".into()))), "{number}");
    }
}

#[test]
fn a_save_state_at_the_start_is_said() {
    let mut h = quest(native);
    assert_eq!(h.emu().saves(&[]).restore_notes(), [GAME_DATA]);
    h.reg.emulators[0].args = "--savestate /x".into();
    let notes = h.emu().saves(&[]).restore_notes();
    assert!(notes.len() == 2 && notes.contains(&LOADS_STATE.to_string()), "{notes:?}");
}

#[test]
fn a_save_goes_back_to_its_user_or_nowhere() {
    let h = quest(native);
    let users = h.home.join(DATA).join("dev_hdd0/home");
    let place = |user: &str| {
        let file = PathBuf::from(format!("{user}/savedata/TEST12345SAVE01/PARAM.SFO"));
        h.emu().saves(&[]).place(&users, &[file], &["RPCS3".into()])
    };
    // (RPCS3 makes the first one when it first starts.)
    assert_eq!(place("00000001"), Ok(users.clone()));
    write(&users.join("00000002/localusername"), b"Eve\n");
    assert_eq!(place("00000002"), Ok(users.clone()));
    assert!(place("00000001").unwrap_err().contains("isn't in RPCS3 any more"));
    let saves = h.emu().saves(&[]);
    let whose = saves.set_of(&users.join("00000002/savedata/TEST12345SAVE01")).unwrap().who();
    assert_eq!(whose, "Eve (user 00000002)");
}
