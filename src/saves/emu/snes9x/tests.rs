use super::super::Unplaced;
use super::super::tests::{Home, home, unread_settings_are_said, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_super_nes", "snes/Quest v1.1.sfc", &[]);
    h.install("snes9x", "Snes9x", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/snes9x-gtk") }
}

fn conf(h: &Home, folder: &str) {
    let text = format!("[Files]\nLastDirectory = /x\nSRAMDirectory = {folder}\n[Other]\nSRAMDirectory = /no\n");
    write(&h.home.join(".config/snes9x/snes9x.conf"), text.as_bytes());
}

#[test]
fn saves_are_beside_the_rom_or_in_the_folder_set() {
    let h = quest(native);
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    let put = |dir: &str| {
        for f in ["Quest v1.1.srm", "Quest v1.1.rtc", "Quest v1.srm", "Quest v1.1.000", "Other.srm"] {
            write(&h.home.join(dir).join(f), b"save");
        }
    };
    put("roms/snes");
    let own = |dir: &str| vec![format!("{dir}/Quest v1.1.rtc"), format!("{dir}/Quest v1.1.srm")];
    assert_eq!(h.found(), own("roms/snes"));
    conf(&h, "");
    assert_eq!(h.found(), own("roms/snes"), "a setting that names none");
    conf(&h, "\"~/my ##1 saves\"");
    assert_eq!(h.unplaced(), Some(Unplaced::Away("Snes9x".into())), "not there now");
    put("my #1 saves");
    assert_eq!((h.found(), h.unplaced()), (own("my #1 saves"), None));
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest(native);
    write(&h.home.join("roms/snes/Quest v1.1.srm"), b"save");
    unread_settings_are_said(&h, ".config/snes9x/snes9x.conf");
}

#[test]
fn every_install_reads_its_own_settings() {
    type Kind = fn(&Path) -> InstallKind;
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/snes9x.AppImage") };
    let kinds: [(Kind, &str); 3] = [
        (|_| InstallKind::Flatpak { app_id: "com.snes9x.Snes9x".into() }, ".var/app/com.snes9x.Snes9x/config"),
        (appimage, ".config"),
        (appimage, "Apps/snes9x.AppImage.home/.config"),
    ];
    for (kind, config) in kinds {
        let h = quest(kind);
        let saves = write(&h.home.join("saves/Quest v1.1.srm"), b"save");
        let text = format!("[Files]\nSRAMDirectory = {}\n", saves.parent().unwrap().display());
        write(&h.home.join(config).join("snes9x/snes9x.conf"), text.as_bytes());
        assert_eq!((h.found(), h.unplaced()), (vec!["saves/Quest v1.1.srm".into()], None), "{config}");
    }
}

#[test]
fn what_isnt_known_is_said() {
    let mut h = quest(native);
    write(&h.home.join("roms/snes/Quest v1.1.srm"), b"save");
    h.reg.emulators[0].args = "-conf /else.conf".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    let h = quest(|h| InstallKind::Binary { path: h.join("bin/snes9x") });
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Snes9x".into())), "the other program, with other settings");
}
