use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;

fn quest(rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_gameboyadvance", rom, &[]);
    h.install("mgba", "mGBA", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/mgba-qt") }
}

/// Saves of this game and others in `dir`; the one that is this game's.
fn fill(h: &Home, dir: &str) -> Vec<String> {
    for f in ["Quest v1.1.sav", "Quest v1.1.sa2", "Quest v1.sav", "Quest v1.1.ss1", "Quest v1.1.ips", "Other.sav"] {
        write(&h.home.join(dir).join(f), b"save");
    }
    vec![format!("{dir}/Quest v1.1.sav")]
}

#[test]
fn a_save_is_beside_the_rom_until_a_folder_is_set() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str, &str); 5] = [
        (native, ".config/mgba", "qt"),
        (|h| InstallKind::Binary { path: h.join("bin/mgba") }, ".config/mgba", "sdl"),
        (native, "bin", "qt"),
        (|_| InstallKind::Flatpak { app_id: "io.mgba.mGBA".into() }, ".var/app/io.mgba.mGBA/config/mgba", "qt"),
        (|h| InstallKind::AppImage { path: h.join("bin/mGBA.appimage") }, ".config/mgba", "qt"),
    ];
    for (kind, own, port) in kinds {
        // (A zip's game goes by the zip's name.)
        for rom in ["gba/Quest v1.1.gba", "gba/Quest v1.1.zip"] {
            let h = quest(rom, kind);
            if own == "bin" {
                write(&h.home.join("bin/portable.ini"), b"");
            }
            assert_eq!((h.found(), h.unplaced()), (vec![], None), "{own}");
            let beside = fill(&h, "roms/gba");
            assert_eq!(h.found(), beside, "{own}");
            let set = fill(&h, "Saves/gba");
            let dir = h.home.join("Saves/gba").display().to_string();
            let config = |text: String| write(&h.home.join(own).join("config.ini"), text.as_bytes());
            config(format!("savegamePath={dir}\n[ports.other]\nsavegamePath=/other\n"));
            assert_eq!(h.found(), set, "{own}");
            config(format!("savegamePath=/other\n[ports.{port}]\nautoload=1\nsavegamePath={dir}\n"));
            assert_eq!((h.found(), h.unplaced()), (set, None), "{own}");
            config(format!("savegamePath={dir}\n[ports.{port}]\nsavegamePath=\n"));
            assert_eq!(h.found(), beside, "{own}");
            // From its own folder on, and there as soon as it is needed.
            config(format!("[ports.{port}]\nsavegamePath=saves\n"));
            assert_eq!((h.found(), h.unplaced()), (vec![], None), "{own}");
            let its = fill(&h, &format!("{own}/saves"));
            assert_eq!(h.found(), its, "{own}");
        }
    }
}

#[test]
fn what_moves_its_saves_or_isnt_there_is_said() {
    let mut h = quest("gba/Quest v1.1.gba", native);
    fill(&h, "roms/gba");
    for args in ["-C savegamePath=/x", "-CsavegamePath=/x", "--config savegamePath=/x"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    h.reg.emulators[0].args = "-f --cheats /x".into();
    assert_eq!((h.found().len(), h.unplaced()), (1, None));
    write(&h.home.join(".config/mgba/config.ini"), b"[ports.qt]\nsavegamePath=/gone/away\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("mGBA".into()))));
}

#[test]
fn a_state_it_would_load_is_said() {
    let mut h = quest("gba/Quest v1.1.gba", native);
    let notes = |h: &Home| h.emu().saves(&[]).restore_notes().len();
    fill(&h, "roms/gba");
    assert_eq!(notes(&h), 0, "it loads only the state it made by itself");
    write(&h.home.join("roms/gba/Quest v1.1.ss0"), b"state");
    assert_eq!(notes(&h), 1);
    write(&h.home.join(".config/mgba/config.ini"), b"[ports.qt]\nautoload=0\n");
    assert_eq!(notes(&h), 0);
    h.reg.emulators[0].args = "-t /x.ss1".into();
    assert_eq!(notes(&h), 1);
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest("gba/Quest v1.1.gba", native);
    fill(&h, "roms/gba");
    unread_settings_are_said(&h, ".config/mgba/config.ini");
}
