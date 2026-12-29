use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;
use std::io::Write;

fn quest(rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_ds", rom, &[]);
    h.install("melonds", "melonDS", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/melonDS") }
}

/// Saves of this game and others in `dir`; the one that is this game's.
fn fill(h: &Home, dir: &str) -> Vec<String> {
    for f in ["Quest v1.1.sav", "Quest v1.1.sav.2", "Quest v1.sav", "Quest v1.1.ml1", "Other.sav"] {
        write(&h.home.join(dir).join(f), b"save");
    }
    vec![format!("{dir}/Quest v1.1.sav")]
}

#[test]
fn a_save_is_beside_the_rom_until_a_folder_is_set() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str); 4] = [
        (native, ".config/melonDS"),
        (native, "bin/portable"),
        (
            |_| InstallKind::Flatpak { app_id: "net.kuribo64.melonDS".into() },
            ".var/app/net.kuribo64.melonDS/config/melonDS",
        ),
        (|h| InstallKind::AppImage { path: h.join("bin/melonDS.AppImage") }, ".config/melonDS"),
    ];
    for (kind, own) in kinds {
        let h = quest("nds/Quest v1.1.nds", kind);
        if own.starts_with("bin") {
            std::fs::create_dir_all(h.home.join(own)).unwrap();
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{own}");
        let beside = fill(&h, "roms/nds");
        assert_eq!(h.found(), beside, "{own}");
        let set = fill(&h, "Saves/ds");
        // The older file, then the newer one.
        let ini = format!("LastROMFolder=/x\nSaveFilePath={}\n", h.home.join("Saves/ds").display());
        write(&h.home.join(own).join("melonDS.ini"), ini.as_bytes());
        assert_eq!(h.found(), set, "{own}");
        write(&h.home.join(own).join("melonDS.toml"), b"LastROMFolder = \"/x\"\n");
        assert_eq!(h.found(), beside, "{own}");
        let toml = format!(
            "[Instance0]\nSaveFilePath = '{}/'\n[Instance1]\nSaveFilePath = '/other'\n",
            h.home.join("Saves/ds").display()
        );
        write(&h.home.join(own).join("melonDS.toml"), toml.as_bytes());
        assert_eq!((h.found(), h.unplaced()), (set, None), "{own}");
    }
}

#[test]
fn a_folder_that_isnt_there_is_said() {
    let h = quest("nds/Quest v1.1.nds", native);
    fill(&h, "roms/nds");
    for dir in ["/gone/away", "saves"] {
        let toml = format!("[Instance0]\nSaveFilePath = '{dir}'\n");
        write(&h.home.join(".config/melonDS/melonDS.toml"), toml.as_bytes());
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("melonDS".into()))), "{dir}");
    }
}

#[test]
fn a_rom_in_an_archive_goes_by_its_own_name() {
    let zip = |h: &Home, inside: &[&str]| {
        let f = std::fs::File::create(&h.game.emu.as_ref().unwrap().rom).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for n in inside {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"rom").unwrap();
        }
        z.finish().unwrap();
    };
    let packed = || Some(Unplaced::Packed("melonDS".into()));
    let h = quest("nds/Pack.zip", native);
    let own = fill(&h, "roms/nds");
    write(&h.home.join("roms/nds/Pack.sav"), b"other");
    zip(&h, &["readme.txt", "in/Quest v1.1.nds"]);
    assert_eq!((h.found(), h.unplaced()), (own, None));
    let h = quest("nds/Two.zip", native);
    zip(&h, &["a.nds", "b.nds"]);
    assert_eq!((h.found(), h.unplaced()), (vec![], packed()), "it asks which");
    let h = quest("nds/Quest.7z", native);
    assert_eq!((h.found(), h.unplaced()), (vec![], packed()));
    assert_eq!(rom_name(Path::new("/x/Quest v1.1.nds.zst")), Some(Some("Quest v1.1".into())));
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest("nds/Quest v1.1.nds", native);
    fill(&h, "roms/nds");
    for file in ["melonDS.ini", "melonDS.toml"] {
        unread_settings_are_said(&h, &format!(".config/melonDS/{file}"));
    }
}
