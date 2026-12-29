use super::super::Unplaced;
use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

fn quest(rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("arcade", rom, &[]);
    h.install("mame", "MAME", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/mame") }
}

fn flatpak(_: &Path) -> InstallKind {
    InstallKind::Flatpak { app_id: "org.mamedev.MAME".into() }
}

fn ini(h: &Home, name: &str, folder: &str) {
    let text = format!("# paths\nrompath                   /roms\nnvram_directory           {folder}\nvideo  opengl\n");
    write(&h.home.join(".mame").join(name), text.as_bytes());
}

fn unknown() -> Option<Unplaced> {
    Some(Unplaced::Emulator("MAME".into()))
}

/// The game's memory, with another BIOS too, and what other games have.
fn fill(h: &Home, dir: &str) -> Vec<String> {
    let own = ["quest2/nvram", "quest2/eeprom", "quest2_1/nvram", "quest2_12/nvram"].map(|f| format!("{dir}/{f}"));
    let others = ["quest/nvram", "quest2a/nvram", "quest2_hack/nvram"].map(|f| format!("{dir}/{f}"));
    for f in own.iter().chain(&others) {
        write(&h.home.join(f), b"x");
    }
    let mut own = own.to_vec();
    own.sort();
    own
}

#[test]
fn only_a_folder_its_settings_name_counts() {
    let h = quest("mame/quest2.zip", native);
    fill(&h, "nvram");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "the built-in one hangs on where it is started");
    ini(&h, "mame.ini", "nvram");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()));
    ini(&h, "mame.ini", "$HOME/.mame/nvram");
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    let own = fill(&h, ".mame/nvram");
    assert_eq!((h.found(), h.unplaced()), (own, None));
    ini(&h, "mame.ini", "~/elsewhere");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("MAME".into()))));
    let own = fill(&h, "elsewhere");
    assert_eq!((h.found(), h.unplaced()), (own, None));
    ini(&h, "quest2.ini", "~/elsewhere   # mine");
    assert_eq!(h.unplaced(), None);
    ini(&h, "quest2.ini", "~/third");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "a game's own settings");
}

#[test]
fn the_flatpak_brings_its_folder() {
    let h = quest("mame/quest2.zip", flatpak);
    let own = fill(&h, ".mame/nvram");
    assert_eq!((h.found(), h.unplaced()), (own, None));
    write(&h.home.join(".mame/mame.ini"), b"video opengl\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "settings of the player's that don't say");
}

#[test]
fn what_moves_them_or_isnt_sure_is_said() {
    let mut h = quest("mame/quest2.zip", flatpak);
    fill(&h, ".mame/nvram");
    h.reg.emulators[0].args = "-nvram_directory /else".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    let h = quest("mame/qix.zip", flatpak);
    write(&h.home.join(".mame/nvram/qix/nvram"), b"x");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "too short a name");
}

#[test]
fn settings_in_another_folder_count_too() {
    let h = quest("mame/quest2.zip", native);
    let own = fill(&h, ".mame/nvram");
    write(
        &h.home.join(".mame/mame.ini"),
        b"inipath \"$HOME/inis;ini\"\nnvram_directory /old\nnvram_directory $HOME/.mame/nvram\n",
    );
    assert_eq!((h.found(), h.unplaced()), (own, None), "the last of two counts");
    write(&h.home.join("inis/quest2.ini"), b"nvram_directory /else\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()));
}
