use super::super::Unplaced;
use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

use super::*;

/// A made-up ROM in the console's order.
fn rom(name: &str) -> Vec<u8> {
    let mut r = vec![0u8; 0x1000];
    r[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    r[0x20..0x34].fill(b' ');
    r[0x20..0x20 + name.len()].copy_from_slice(name.as_bytes());
    r
}

fn swapped(mut r: Vec<u8>, by: usize) -> Vec<u8> {
    r.chunks_exact_mut(by).for_each(|c| c.reverse());
    r
}

fn quest(def: &str, name: &str, kind: InstallKind) -> Home {
    let mut h = home("nintendo_64", "n64/Quest.z64", &[]);
    write(&h.home.join("roms/n64/Quest.z64"), &rom("QUEST: 64"));
    h.install(def, name, kind);
    h
}

fn native(program: &str) -> InstallKind {
    InstallKind::Binary { path: Path::new("/nowhere/bin").join(program) }
}

fn md5() -> String {
    hex(&Md5::digest(rom("QUEST: 64")))[..8].to_string()
}

#[test]
fn a_rom_is_the_same_in_any_order_and_in_a_zip() {
    let t = tempfile::tempdir().unwrap();
    let r = rom("QUEST: 64");
    let first = read(&write(&t.path().join("a.z64"), &r)).unwrap();
    assert_eq!(first.sha256, hex(&Sha256::digest(&r)));
    for (n, by) in [("b.v64", 2), ("c.n64", 4)] {
        let other = read(&write(&t.path().join(n), &swapped(r.clone(), by))).unwrap();
        assert_eq!(other.md5, first.md5, "{n}");
    }
    let zip = t.path().join("d.zip");
    zipread::tests::write_zip(&zip, &[("readme.txt", b"x", false), ("Quest.v64", &swapped(r, 2), true)]);
    assert_eq!(read(&zip).unwrap().md5, first.md5);
    assert_eq!(read(&write(&t.path().join("e.z64"), b"not a rom")), None);
}

#[test]
fn mupen64plus_and_rmg_name_saves_by_title_and_sum() {
    for (def, name, program, dir) in [
        ("mupen64plus", "Mupen64Plus", "mupen64plus", ".local/share/mupen64plus/save"),
        ("rmg", "Rosalie's Mupen GUI", "RMG", ".local/share/RMG/Save/Game"),
    ] {
        let h = quest(def, name, native(program));
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{def}: known, and nothing saved yet");
        let sum = md5();
        let own = [
            format!("Quest 64 (E) [!]-{sum}.eep"),
            format!("Quest 64 (E) [!]-{sum}.mpk"),
            "Quest 64 (E) [!].sra".into(),
        ];
        let others = ["Quest 64 (E) [!]-00000000.eep", "Quest 64 (U) [!].eep", "Other.fla"];
        for f in own.iter().map(String::as_str).chain(others) {
            write(&h.home.join(dir).join(f), b"save");
        }
        write(&h.home.join(dir).join(format!("Quest 64 (E) [!]-{sum}.st0")), b"state");
        let mut own: Vec<String> = own.iter().map(|f| format!("{dir}/{f}")).collect();
        own.sort();
        assert_eq!((h.found(), h.unplaced()), (own, None), "{def}");
        // A backup of a save that is gone goes back where it was.
        let dir = h.home.join(dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let files = [format!("Quest 64 (E) [!]-{sum}.eep").into()];
        let saves = h.emu().saves(&[]);
        let made = saves.cores();
        assert_eq!(saves.place(&dir, &files, &made), Ok(dir), "{def}");
    }
}

#[test]
fn a_long_title_of_an_older_version_isnt_guessed() {
    let h = quest("mupen64plus", "Mupen64Plus", native("mupen64plus"));
    let save = |f: String| write(&h.home.join(".local/share/mupen64plus/save").join(f), b"save");
    let title = "Quest of the Sixty-Four, The - A";
    assert_eq!(title.len(), 32);
    save(format!("{title}-{}.eep", md5()));
    assert_eq!((h.found().len(), h.unplaced()), (1, None));
    save(format!("{title} Tale (U).eep"));
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mupen64Plus".into())));
}

#[test]
fn mupen64plus_settings_count() {
    let h = quest("mupen64plus", "Mupen64Plus", native("mupen64plus"));
    let file = format!("Quest-{}.eep", md5());
    write(&h.home.join(".local/share/mupen64plus/save").join(&file), b"save");
    let cfg = |text: String| write(&h.home.join(".config/mupen64plus/mupen64plus.cfg"), text.as_bytes());
    cfg("[Core]\nSaveSRAMPath = \"\"\nSaveFilenameFormat = 1\n".into());
    assert_eq!(h.found(), [format!(".local/share/mupen64plus/save/{file}")]);
    cfg("[Core]\nSaveSRAMPath = \"/gone/away\"\n".into());
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Mupen64Plus".into()))));
    write(&h.home.join("mine").join(&file), b"save");
    cfg(format!("[Core]\nSaveSRAMPath = \"{}\"\n", h.home.join("mine").display()));
    assert_eq!((h.found(), h.unplaced()), (vec![format!("mine/{file}")], None));
    cfg("[Core]\nSaveFilenameFormat = 0\n".into());
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mupen64Plus".into())), "names other versions have too");
}

#[test]
fn arguments_and_a_portable_rmg_are_said() {
    let mut h = quest("mupen64plus", "Mupen64Plus", native("mupen64plus"));
    h.reg.emulators[0].args = "--set Core[SaveSRAMPath]=/else".into();
    assert_eq!(h.unplaced(), Some(Unplaced::Arguments));
    let mut h = quest("rmg", "RMG", native("RMG"));
    h.reg.emulators[0].kind = InstallKind::Binary { path: h.home.join("rmg/RMG") };
    assert_eq!(h.unplaced(), None);
    write(&h.home.join("rmg/portable.txt"), b"");
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("RMG".into())));
}

#[test]
fn gopher64_names_saves_by_the_whole_sum() {
    let mut h = quest("gopher64", "Gopher64", native("gopher64"));
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    let file = format!("QUEST 64-{}", hex(&Sha256::digest(rom("QUEST: 64"))));
    for dir in [".local/share/gopher64/saves", "gopher/portable_data/data/saves"] {
        for f in [format!("{file}.eep"), format!("{file}.mpk"), format!("{file}.state0"), "QUEST 64-AB.eep".into()] {
            write(&h.home.join(dir).join(f), b"save");
        }
    }
    let own = |dir: &str| vec![format!("{dir}/{file}.eep"), format!("{dir}/{file}.mpk")];
    assert_eq!(h.found(), own(".local/share/gopher64/saves"));
    h.reg.emulators[0].kind = InstallKind::Binary { path: h.home.join("gopher/gopher64") };
    write(&h.home.join("gopher/portable.txt"), b"");
    assert_eq!(h.found(), own("gopher/portable_data/data/saves"));
    // A backup of a save that is gone goes back where it was.
    let dir = h.home.join("gopher/portable_data/data/saves");
    std::fs::remove_dir_all(&dir).unwrap();
    let files = [format!("{file}.eep").into()];
    assert_eq!(h.emu().saves(&[]).place(&dir, &files, &[GOPHER.into()]), Ok(dir));
}

#[test]
fn only_older_saves_are_said() {
    let h = quest("mupen64plus", "Mupen64Plus", native("mupen64plus"));
    write(&h.home.join(".local/share/mupen64plus/save/Quest 64 (E) [!].eep"), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Mupen64Plus".into()))));
}
