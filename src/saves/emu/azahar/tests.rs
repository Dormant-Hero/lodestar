use super::super::tests::{Home, home, write};
use super::*;
use crate::emulation::detect::InstallKind;
use std::path::Path;

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/azahar") }
}

/// A program for the 3DS with this title id.
fn program(id: u64) -> Vec<u8> {
    let mut b = vec![0; 0x200];
    b[0x100..0x104].copy_from_slice(b"NCCH");
    b[0x118..0x120].copy_from_slice(&id.to_le_bytes());
    b
}

fn quest(def: &str, name: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_3ds", "3ds/Quest.cxi", &[]);
    h.install(def, name, kind(&h.home));
    write(&h.home.join("roms/3ds/Quest.cxi"), &program(0x0004_0000_00AB_CD00));
    h
}

fn title(sd: &str) -> String {
    format!("{sd}/Nintendo 3DS/{0}/{0}/title/00040000", "0".repeat(32))
}

fn fill(h: &Home, sd: &str) -> Vec<String> {
    let own = ["00abcd00/data/00000001.metadata", "00abcd00/data/00000001/game.sav"];
    let beside = ["00abcd00/content/00000000.app", "00abcd000/data/00000001/a", "00abce00/data/00000001/a"];
    for f in own.iter().chain(&beside) {
        write(&h.home.join(title(sd)).join(f), b"save");
    }
    own.map(|f| format!("{}/{f}", title(sd))).to_vec()
}

#[test]
fn the_save_and_what_says_how_it_is_laid_out_are_found() {
    type Kind = fn(&Path) -> InstallKind;
    let flatpak: Kind = |_| InstallKind::Flatpak { app_id: "org.azahar_emu.Azahar".into() };
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/azahar.AppImage") };
    let all: [(&str, &str, Kind, &str); 5] = [
        ("azahar", "Azahar", native, ".local/share/azahar-emu"),
        ("azahar", "Azahar", flatpak, ".var/app/org.azahar_emu.Azahar/data/azahar-emu"),
        ("azahar", "Azahar", appimage, "Apps/azahar.AppImage.home/.local/share/azahar-emu"),
        ("lime3ds", "Lime3DS", native, ".local/share/lime3ds-emu"),
        ("citra", "Citra", native, ".local/share/citra-emu"),
    ];
    for (def, name, kind, data) in all {
        let h = quest(def, name, kind);
        std::fs::create_dir_all(h.home.join(data)).unwrap();
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let own = fill(&h, &format!("{data}/sdmc"));
        assert_eq!((h.found(), h.unplaced()), (own, None), "{data}");
    }
}

#[test]
fn a_moved_sd_card_and_a_game_that_doesnt_say_its_title() {
    let h = quest("azahar", "Azahar", native);
    fill(&h, ".local/share/azahar-emu/sdmc");
    let own = fill(&h, "card");
    let set = |dir: &Path| {
        let text = format!("[Data%20Storage]\nuse_custom_storage=true\nsdmc_directory={}/\n", dir.display());
        write(&h.home.join(".config/azahar-emu/qt-config.ini"), text.as_bytes());
    };
    set(&h.home.join("card"));
    assert_eq!((h.found(), h.unplaced()), (own, None));
    set(&h.home.join("gone"));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Azahar".into()))));
    set(&h.home.join("card"));
    // An update has no save of its own.
    for other in [program(0x0004_000E_00AB_CD00), b"3DSX".to_vec()] {
        write(&h.home.join("roms/3ds/Quest.cxi"), &other);
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Azahar".into()))));
    }
}
