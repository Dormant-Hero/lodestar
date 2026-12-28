use super::*;
use crate::emulation::detect::InstallKind;
use crate::emulation::registry::Registry;
use crate::saves::emu::ps2card::tests::card;
use crate::saves::emu::tests::{home, write};

/// PCSX2, installed in the made-up home `h` as `kind`.
pub(crate) fn pcsx2(kind: InstallKind, how: &str) -> Emulator {
    Emulator {
        id: format!("pcsx2-{how}"),
        def: ID.into(),
        name: "PCSX2".into(),
        how: how.into(),
        cores: vec![],
        kind,
        ..home("sony_playstation2", "x.iso", &[]).reg.emulators.remove(0)
    }
}

/// A made-up home with PCSX2, and the folder of its cards.
fn setup() -> (tempfile::TempDir, Registry, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(t.path()).unwrap();
    let emu = pcsx2(InstallKind::Binary { path: home.join("bin/pcsx2-qt") }, "Installed");
    let reg = Registry { emulators: vec![emu], config: Default::default(), home: home.clone() };
    std::fs::create_dir_all(home.join(".config/PCSX2/memcards")).unwrap();
    (t, reg, home.join(".config/PCSX2"))
}

fn quest() -> Vec<u8> {
    card(8, true, &[("BASLUS-12345QUEST", &[("save", 10, 1)])])
}

fn found(reg: &Registry, dir: &Path) -> Vec<(String, String)> {
    let v = cards(reg).into_iter();
    v.map(|c| (c.name, c.path.strip_prefix(dir).unwrap_or(&c.path).to_string_lossy().into_owned())).collect()
}

fn pair(name: &str, path: &str) -> (String, String) {
    (format!("PCSX2 memory card {name}"), path.into())
}

#[test]
fn the_usual_cards_without_settings() {
    let (_t, reg, dir) = setup();
    write(&dir.join("memcards/Mcd001.ps2"), &quest());
    write(&dir.join("memcards/Mcd002.ps2"), &vec![0xff; 8_650_752]);
    // Another card kept there, a card of a PlayStation 1 game, notes, and another file with a card's ending.
    write(&dir.join("memcards/Old.ps2"), &quest());
    write(&dir.join("memcards/One.mcr"), &[0; 131_072]);
    write(&dir.join("memcards/notes.txt"), b"x");
    write(&dir.join("memcards/No.ps2"), &vec![1; 8_650_752]);
    std::os::unix::fs::symlink(dir.join("memcards/Old.ps2"), dir.join("memcards/Link.ps2")).unwrap();
    let usual = [pair("1", "memcards/Mcd001.ps2"), pair("2", "memcards/Mcd002.ps2")];
    assert_eq!(found(&reg, &dir), [&usual[..], &[pair("(Old)", "memcards/Old.ps2")]].concat());
    let on: Vec<bool> = cards(&reg).iter().map(|c| matches!(&c.on, On::Saves(Some(v)) if v.len() == 1)).collect();
    assert_eq!(on, [true, false, true]);
    assert_eq!(cards(&reg)[1].on, On::Nothing);
}

#[test]
fn the_cards_its_settings_name() {
    let (_t, reg, dir) = setup();
    let ini = "[Achievements]\nToken = made-up\nSlot1_Filename = no.ps2\n[folders]\nMemoryCards = ../Cards\n\
               [MemoryCards]\n; Slot1_Filename = no.ps2\nslot1_enable = false\nSlot1_Filename = Mine.ps2\n\
               Slot1_Filename = second.ps2\nSlot2_Filename =\nMultitap1_Slot2_Filename = Tap.ps2\n";
    write(&dir.join("inis/PCSX2.ini"), ini.as_bytes());
    write(&dir.join("gamesettings/SLUS-12345_00AA11BB.ini"), b"[MemoryCards]\nSlot1_Filename = Quest.ps2\n");
    for n in ["Mine", "Tap", "Quest"] {
        write(&dir.join(format!("../Cards/{n}.ps2")), &quest());
    }
    write(&dir.join("memcards/Mcd001.ps2"), &quest());
    let names: Vec<String> = cards(&reg).into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["1", "(Tap)", "(Quest)"].map(|n| format!("PCSX2 memory card {n}")));
    // Another folder, given whole, behind a link: the card is where the link leads.
    let other = dir.join("Elsewhere");
    std::fs::rename(dir.join("../Cards"), &other).unwrap();
    std::os::unix::fs::symlink(&other, dir.join("link")).unwrap();
    let at = dir.join("link");
    write(&dir.join("inis/PCSX2.ini"), format!("[Folders]\nMemoryCards={}\n", at.display()).as_bytes());
    write(&other.join("Mcd001.ps2"), &quest());
    assert_eq!(found(&reg, &dir)[0], pair("1", "Elsewhere/Mcd001.ps2"));
}

#[test]
fn a_card_kept_as_a_folder() {
    let (_t, reg, dir) = setup();
    super::super::foldercard::tests::card(&dir.join("memcards/Mcd001.ps2"), "q1", "r1");
    std::fs::create_dir_all(dir.join("memcards/Folder.ps2")).unwrap();
    let c = cards(&reg);
    assert_eq!(c.len(), 2, "the card and card 2, which is not there; a folder with nothing of a card is none: {c:?}");
    let On::Saves(Some(on)) = &c[0].on else { panic!("{c:?}") };
    let on: Vec<&str> = on.iter().map(|s| s.folder.as_str()).collect();
    assert_eq!(on, ["BADATA-SYSTEM", "BASLUS-12345QUEST", "BESLES-54321RACER"]);
}

#[test]
fn two_installs() {
    let (_t, mut reg, dir) = setup();
    reg.emulators.push(pcsx2(InstallKind::Flatpak { app_id: "net.pcsx2.PCSX2".into() }, "Flatpak"));
    let theirs = reg.home.join(".var/app/net.pcsx2.PCSX2/config/PCSX2/memcards/Mcd001.ps2");
    write(&theirs, &quest());
    write(&dir.join("memcards/Mcd001.ps2"), &quest());
    let v = cards(&reg);
    let one = |c: &&CardFile| matches!(c.on, On::Saves(_));
    let v: Vec<(&str, &Path)> = v.iter().filter(one).map(|c| (c.name.as_str(), c.path.as_path())).collect();
    let mine = dir.join("memcards/Mcd001.ps2");
    assert_eq!(v, [("PCSX2 memory card 1", &*mine), ("PCSX2 memory card 1 (Flatpak)", &*theirs)]);
    // Both use the same folder: its cards count once.
    let ini = format!("[Folders]\nMemoryCards = {}\n", dir.join("memcards").display());
    write(&theirs.with_file_name("../inis/PCSX2.ini"), ini.as_bytes());
    assert_eq!(cards(&reg).iter().filter(one).count(), 1);
}

/// The cards of all installs.
fn cards(reg: &Registry) -> Vec<CardFile> {
    super::super::card::cards(reg).into_iter().map(|(c, _)| c).collect()
}
