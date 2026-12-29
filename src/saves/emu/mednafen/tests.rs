use super::super::Unplaced;
use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;

const SUM: &str = "0123456789abcdef0123456789abcdef";

fn quest(platform: &str, rom: &str) -> Home {
    let mut h = home(platform, rom, &[]);
    h.install("mednafen", "Mednafen", InstallKind::Binary { path: h.home.join("bin/mednafen") });
    h
}

fn cfg(h: &Home, name: &str, text: &str) {
    write(&h.home.join(".mednafen").join(name), text.as_bytes());
}

#[test]
fn saves_have_the_sum_of_the_game_in_their_name_or_not() {
    let h = quest("sony_playstation", "psx/Quest.cue");
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    for f in ["0.mcr", "1.mcr"] {
        write(&h.home.join(format!(".mednafen/sav/Quest.{SUM}.{f}")), b"save");
    }
    write(&h.home.join(format!(".mednafen/sav/Quest 2.{SUM}.0.mcr")), b"save");
    write(&h.home.join(format!(".mednafen/sav/Quest.{SUM}.sav")), b"another console's");
    write(&h.home.join(format!(".mednafen/mcs/Quest.{SUM}.mc0")), b"state");
    let own = |f: &str| format!(".mednafen/sav/Quest.{f}");
    let summed = [own(&format!("{SUM}.0.mcr")), own(&format!("{SUM}.1.mcr"))];
    assert_eq!(h.found(), summed);
    write(&h.home.join(".mednafen/sav/Quest.0.mcr"), b"save");
    assert_eq!(h.found(), [vec![own("0.mcr")], summed.to_vec()].concat());
}

#[test]
fn a_backup_goes_back_when_the_save_is_gone() {
    let h = quest("nintendo_gameboy", "gb/Quest [!].gb");
    let dir = h.home.join(".mednafen/sav");
    let place = |f: String| h.emu().saves(&[]).place(&dir, &[f.into()], &["Mednafen".into()]);
    assert_eq!(place(format!("Quest [!].{SUM}.sav")), Ok(dir.clone()));
    assert!(place(format!("Quest !.{SUM}.sav")).is_err() && place(format!("Quest [!].v1.{SUM}.sav")).is_err());
}

#[test]
fn two_games_that_had_this_name_arent_told_apart() {
    let h = quest("nintendo_gameboy", "gb/Quest.gb");
    write(&h.home.join(format!(".mednafen/sav/Quest.{SUM}.sav")), b"save");
    assert_eq!(h.unplaced(), None);
    write(&h.home.join(format!(".mednafen/sav/Quest.{}.sav", SUM.replace('0', "f"))), b"save");
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mednafen".into())));
}

#[test]
fn its_settings_count() {
    let h = quest("nintendo_gameboy", "gb/Quest.gb");
    write(&h.home.join(".mednafen/sav/Quest.sav"), b"save");
    write(&h.home.join(".mednafen/mine/Quest.sav"), b"save");
    write(&h.home.join("saves/Quest.sav"), b"save");
    cfg(&h, "mednafen.cfg", ";comment\nfilesys.path_sav mine\nfilesys.fname_sav %f.%M%x\n");
    assert_eq!(h.found(), [".mednafen/mine/Quest.sav"]);
    cfg(&h, "mednafen.cfg", &format!("filesys.path_sav {}\n", h.home.join("saves").display()));
    assert_eq!(h.found(), ["saves/Quest.sav"]);
    cfg(&h, "mednafen.cfg", "filesys.path_sav /gone/away\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Mednafen".into()))));
    let unknown = Some(Unplaced::Emulator("Mednafen".into()));
    cfg(&h, "mednafen.cfg", "filesys.fname_sav %f.%x\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown.clone()), "other names");
    cfg(&h, "mednafen.cfg", "filesys.path_sav sav\n");
    cfg(&h, "gb.cfg", "gb.scanlines 1\nfilesys.path_sav sav\n");
    assert_eq!((h.found(), h.unplaced()), (vec![".mednafen/sav/Quest.sav".into()], None));
    cfg(&h, "gb.cfg", "filesys.path_sav mine\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown), "a console's own settings");
}

#[test]
fn what_moves_them_or_isnt_known_is_said() {
    let mut h = quest("nintendo_gameboy", "gb/Quest.gb");
    write(&h.home.join(".mednafen/sav/Quest.sav"), b"save");
    h.reg.emulators[0].args = "-filesys.path_sav /else".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    let h = quest("atari_lynx", "lynx/Quest.lnx");
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mednafen".into())));
    // Its Flatpak may use the home folder.
    let mut h = quest("nintendo_gameboy", "gb/Quest.gb");
    h.install("mednafen", "Mednafen", InstallKind::Flatpak { app_id: "com.github.AmatCoder.mednaffe".into() });
    write(&h.home.join(".mednafen/sav/Quest.sav"), b"save");
    assert_eq!(h.found(), [".mednafen/sav/Quest.sav"]);
}

#[test]
fn a_saturn_games_cartridge_counts() {
    let h = quest("sega_saturn", "saturn/Quest.cue");
    for f in ["bkr", "bcr", "smpc"] {
        write(&h.home.join(format!(".mednafen/sav/Quest.{SUM}.{f}")), b"save");
    }
    assert_eq!(h.found().len(), 3);
    let h = quest("nintendo_nes", "nes/Quest.fds");
    assert_eq!(h.unplaced(), Some(Unplaced::Emulator("Mednafen".into())), "a disk among the cartridges");
}

#[test]
fn the_save_of_a_game_with_the_same_file_name_isnt_taken() {
    let mut h = quest("nintendo_nes", "nes/Quest.nes");
    let summed = format!(".mednafen/sav/Quest.{SUM}.sav");
    write(&h.home.join(&summed), b"save");
    assert_eq!((h.found(), h.unplaced()), (vec![summed], None));
    let other = quest("nintendo_gameboy", "gb/Quest.gb").game;
    h.alike = vec![crate::model::Game { id: h.game.id + 1, ..other }];
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Namesake("Mednafen".into()))));
    // One named without a sum is what both would use: it is found, and the note on shared saves says so.
    write(&h.home.join(".mednafen/sav/Quest.sav"), b"save");
    assert_eq!(h.found(), [".mednafen/sav/Quest.sav"]);
}
