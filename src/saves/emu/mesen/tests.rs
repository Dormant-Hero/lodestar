use super::super::Unplaced;
use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

use crate::emulation::zipread::tests::write_zip;

fn quest(platform: &str, rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home(platform, rom, &[]);
    h.install("mesen", "Mesen", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/Mesen") }
}

fn settings(h: &Home, dir: &str, on: bool, folder: &str) {
    let text = format!(
        "{{\"Version\": \"2.1\", \"Preferences\": {{\"OverrideSaveDataFolder\": {on}, \"SaveDataFolder\": \"{folder}\", \
         \"Theme\": \"Dark\"}}}}"
    );
    write(&h.home.join(dir).join("settings.json"), text.as_bytes());
}

#[test]
fn saves_go_by_the_console() {
    for (platform, rom, own) in [
        ("nintendo_nes", "nes/Quest.nes", &["Quest.eeprom128", "Quest.ips", "Quest.sav"][..]),
        ("nintendo_famicom_disk", "fds/Quest.fds", &["Quest.ips"]),
        ("nintendo_super_nes", "snes/Quest.sfc", &["Quest.srm"]),
        ("nintendo_gameboyadvance", "gba/Quest.gba", &["Quest.sav"]),
        ("bandai_wonderswan", "ws/Quest.ws", &["Quest.ieeprom", "Quest.sav"]),
    ] {
        let h = quest(platform, rom, native);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{platform}: known, and nothing saved yet");
        for f in ["Quest.sav", "Quest.srm", "Quest.ips", "Quest.eeprom128", "Quest.ieeprom", "Quest 2.sav", "Other.srm"]
        {
            write(&h.home.join(".config/Mesen2/Saves").join(f), b"save");
        }
        let own: Vec<String> = own.iter().map(|f| format!(".config/Mesen2/Saves/{f}")).collect();
        assert_eq!(h.found(), own, "{platform}");
    }
    let h = quest("nec_turbografx_16", "pce/Quest.pce", native);
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mesen".into())), "where a HuCard saves isn't known");
}

#[test]
fn a_portable_copy_and_a_folder_of_ones_own() {
    let h = quest("nintendo_nes", "nes/Quest.nes", native);
    write(&h.home.join(".config/Mesen2/Saves/Quest.sav"), b"save");
    write(&h.home.join("bin/Saves/Quest.sav"), b"save");
    settings(&h, "bin", false, "/not/used");
    assert_eq!(h.found(), ["bin/Saves/Quest.sav"]);
    settings(&h, "bin", true, "~/mine");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Mesen".into()))));
    write(&h.home.join("mine/Quest.sav"), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec!["mine/Quest.sav".into()], None));
    write(&h.home.join("bin/settings.json"), b"{ not finished");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Mesen".into()))));

    // Beside an AppImage it isn't portable: the program is elsewhere.
    let h = quest("nintendo_nes", "nes/Quest.nes", |h| InstallKind::AppImage { path: h.join("bin/Mesen.AppImage") });
    settings(&h, "bin", true, "/not/used");
    write(&h.home.join(".config/Mesen2/Saves/Quest.sav"), b"save");
    assert_eq!(h.found(), [".config/Mesen2/Saves/Quest.sav"]);
}

#[test]
fn from_a_zip_the_file_in_it_names_the_save() {
    let h = quest("nintendo_nes", "nes/Pack.zip", native);
    for f in ["Quest (Europe).sav", "Pack.sav", "readme.sav"] {
        write(&h.home.join(".config/Mesen2/Saves").join(f), b"save");
    }
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mesen".into())), "no zip that can be read");
    let zip = h.home.join("roms/nes/Pack.zip");
    write_zip(&zip, &[("readme.txt", b"x", false), ("a/Quest (Europe).nes", b"rom", true)]);
    assert_eq!((h.found(), h.unplaced()), (vec![".config/Mesen2/Saves/Quest (Europe).sav".into()], None));
}

#[test]
fn a_setting_given_as_an_argument_is_said() {
    let mut h = quest("nintendo_nes", "nes/Quest.nes", native);
    write(&h.home.join(".config/Mesen2/Saves/Quest.sav"), b"save");
    h.reg.emulators[0].args = "--preferences.saveDataFolder=/else".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
}
