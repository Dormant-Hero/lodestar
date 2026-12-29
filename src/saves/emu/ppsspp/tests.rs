use super::super::Alike;
use super::super::tests::{Home, home, write};
use super::*;
use crate::emulation::detect::InstallKind;
use crate::scan::emulation::identify::chd;
use std::path::Path;

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("sony_psp", "psp/Quest.iso", &[]);
    h.install("ppsspp", "PPSSPP", kind(&h.home));
    h.game.emu.as_mut().unwrap().serial = Some("TEST-12345".into());
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/PPSSPPSDL") }
}

/// Two saves of the game's, one of another's, and what PPSSPP keeps beside them.
fn fill(h: &Home, user: &str) -> Vec<String> {
    let own = ["TEST12345DATA00/DATA.BIN", "TEST12345DATA00/PARAM.SFO", "TEST12345SYS/PARAM.SFO"];
    let own = own.map(|f| format!("{user}/PSP/SAVEDATA/{f}"));
    let beside = ["SAVEDATA/TEST54321DATA00/PARAM.SFO", "PPSSPP_STATE/TEST12345_1.00_0.ppst", "SYSTEM/ppsspp.ini"];
    for f in own.iter().cloned().chain(beside.map(|f| format!("{user}/PSP/{f}"))) {
        write(&h.home.join(f), b"x");
    }
    own.to_vec()
}

#[test]
fn a_games_saves_are_the_folders_with_its_number() {
    type Kind = fn(&Path) -> InstallKind;
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/ppsspp.AppImage") };
    let kinds: [(Kind, &str); 4] = [
        (native, ".config/ppsspp"),
        (|_| InstallKind::Flatpak { app_id: "org.ppsspp.PPSSPP".into() }, ".var/app/org.ppsspp.PPSSPP/config/ppsspp"),
        (appimage, ".config/ppsspp"),
        (appimage, "Apps/ppsspp.AppImage.home/.config/ppsspp"),
    ];
    for (kind, user) in kinds {
        let h = quest(kind);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{user}: known, and nothing saved yet");
        let own = fill(&h, user);
        assert_eq!((h.found(), h.unplaced()), (own, None), "{user}");
    }
}

#[test]
fn another_memory_stick_or_no_number_is_said() {
    let mut h = quest(native);
    fill(&h, ".config/ppsspp");
    for args in ["--memstick=/elsewhere", "--memstick /elsewhere"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    h.reg.emulators[0].args.clear();
    for none in [None, Some("X"), Some("*")] {
        h.game.emu.as_mut().unwrap().serial = none.map(str::to_string);
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("PPSSPP".into()))), "{none:?}");
    }
}

#[test]
fn a_save_state_loaded_at_the_start_is_said() {
    let mut h = quest(native);
    let notes = |h: &Home| h.emu().saves(&[]).restore_notes().len();
    let ini = |h: &Home, name: &str, v: &str| {
        let text = format!("[General]\nAutoLoadSaveState = {v}\n[Achievements]\nAchievementsUserName = made-up\n");
        write(&h.home.join(".config/ppsspp/PSP/SYSTEM").join(name), text.as_bytes());
    };
    assert_eq!(notes(&h), 0);
    ini(&h, "ppsspp.ini", "2");
    assert_eq!(notes(&h), 1);
    ini(&h, "TEST12345_ppsspp.ini", "0");
    assert_eq!(notes(&h), 0, "the game's own setting");
    h.reg.emulators[0].args = "--state=/x.ppst".into();
    assert_eq!(notes(&h), 1);
}

#[test]
fn a_chd_says_its_number() {
    let mut h = quest(native);
    let own = fill(&h, ".config/ppsspp");
    h.game.emu.as_mut().unwrap().rom = write(&h.home.join("roms/psp/Quest.chd"), &chd::made::psp("TEST-12345"));
    // (Guessed by its file's name, or not at all.)
    for serial in [None, Some("TEST-54321".to_string())] {
        h.game.emu.as_mut().unwrap().serial = serial;
        assert_eq!((h.found(), h.unplaced()), (own.clone(), None));
    }
    // Its other copy, which the library knows the number of.
    let mut other = h.game.clone();
    (other.id, other.name) = (h.game.id + 1, "Quest (translated)".into());
    (other.emu.as_mut().unwrap().serial, other.emu.as_mut().unwrap().rom) =
        (Some("TEST-12345".into()), write(&h.home.join("roms/psp/Quest T.iso"), b"rom"));
    let games = [h.game.clone(), other];
    let save = h.home.join(".config/ppsspp/PSP/SAVEDATA/TEST12345DATA00/DATA.BIN");
    for (g, other) in [(0, "Quest (translated)"), (1, "Quest (")] {
        h.game = games[g].clone();
        h.alike = Alike::of(&games).others(&h.game).iter().map(|g| (**g).clone()).collect();
        assert!(h.emu().shared_note(std::slice::from_ref(&save)).unwrap().contains(other), "{other}");
    }
}
