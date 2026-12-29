use super::super::Unplaced;
use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

fn quest(platform: &str, rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home(platform, rom, &[]);
    h.install("ares", "ares", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/ares") }
}

fn settings(h: &Home, dir: &str, folder: &str) {
    let text =
        format!("Video\n  Driver: OpenGL\n  Saves: /no\nPaths\n  Home\n  Saves: {folder}\n  Screenshots\nBoot\n");
    write(&h.home.join(dir).join("settings.bml"), text.as_bytes());
}

#[test]
fn saves_are_beside_the_rom_or_in_a_folder_for_the_console() {
    let h = quest("nintendo_64", "n64/Quest.z64", native);
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    for f in ["Quest.eeprom", "Quest.pak", "Quest.sav", "Quest.bs1", "Quest 2.pak"] {
        write(&h.home.join("roms/n64").join(f), b"save");
        write(&h.home.join("saves/Nintendo 64").join(f), b"save");
        write(&h.home.join("saves/Super Famicom").join(f), b"save");
    }
    assert_eq!(h.found(), ["roms/n64/Quest.eeprom", "roms/n64/Quest.pak"]);
    settings(&h, ".local/share/ares", "");
    assert_eq!(h.found(), ["roms/n64/Quest.eeprom", "roms/n64/Quest.pak"]);
    settings(&h, ".local/share/ares", &format!("{}/", h.home.join("saves").display()));
    assert_eq!(h.found(), ["saves/Nintendo 64/Quest.eeprom", "saves/Nintendo 64/Quest.pak"]);
    settings(&h, ".local/share/ares", "/gone/away/");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("ares".into()))));
    // One beside the program comes first.
    settings(&h, "bin", "");
    assert_eq!((h.found().len(), h.unplaced()), (2, None));
}

#[test]
fn a_colour_game_boy_shares_a_folder_with_the_other() {
    let h =
        quest("nintendo_gameboycolor", "gbc/Quest.gbc", |_| InstallKind::Flatpak { app_id: "dev.ares.ares".into() });
    settings(&h, ".var/app/dev.ares.ares/data/ares", &format!("{}/", h.home.join("saves").display()));
    write(&h.home.join("saves/Game Boy/Quest.ram"), b"save");
    write(&h.home.join("saves/Game Boy Color/Quest.ram"), b"save");
    assert_eq!(h.found(), ["saves/Game Boy/Quest.ram"]);
}

#[test]
fn an_appimages_own_home_doesnt_count() {
    let h = quest("nintendo_64", "n64/Quest.z64", |h| InstallKind::AppImage { path: h.join("Apps/ares.AppImage") });
    settings(&h, "Apps/ares.AppImage.home/.local/share/ares", "/gone/away/");
    write(&h.home.join("roms/n64/Quest.ram"), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec!["roms/n64/Quest.ram".into()], None));
}

#[test]
fn what_moves_them_or_is_shared_is_said() {
    let mut h = quest("nintendo_64", "n64/Quest.z64", native);
    write(&h.home.join("roms/n64/Quest.ram"), b"save");
    for args in ["--settings-file /else.bml", "--setting Paths/Saves=/else/"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    let h = quest("sony_playstation", "psx/Quest.cue", native);
    assert_eq!(h.unplaced(), Some(Unplaced::Shared("ares".into())));
}

#[test]
fn a_link_to_a_program_elsewhere_and_settings_that_cant_be_read() {
    let h = quest("nintendo_64", "n64/Quest.z64", native);
    write(&h.home.join("roms/n64/Quest.ram"), b"save");
    write(&h.home.join("opt/ares/ares"), b"program");
    std::fs::create_dir_all(h.home.join("bin")).unwrap();
    std::os::unix::fs::symlink(h.home.join("opt/ares/ares"), h.home.join("bin/ares")).unwrap();
    settings(&h, "opt/ares", "/gone/away/");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("ares".into()))));
    std::fs::remove_file(h.home.join("opt/ares/settings.bml")).unwrap();
    std::fs::create_dir(h.home.join("opt/ares/settings.bml")).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("ares".into()))));
}
