use super::super::guard::{Guard, Refused, Roms};
use super::super::pcsx2::tests::pcsx2 as install;
use super::super::ps2card::tests::card;
use super::super::tests::{home, write};
use super::super::{EmuGame, Saves, Unplaced};
use super::*;
use crate::emulation::detect::InstallKind;
use crate::saves::archive::{FileRec, RootRec};
use std::path::PathBuf;
use std::sync::Arc;

const CARDS: &str = ".config/PCSX2/memcards";
const CORE: &str = pcsx2::SAVER.name;

fn at(path: PathBuf) -> CardFile {
    CardFile { path, name: "PCSX2 memory card 1".into(), on: On::Nothing }
}

/// Card 1 of PCSX2 in a made-up home, where its BIOS files are in the same folder.
fn setup() -> (crate::saves::emu::tests::Home, EmuGame, PathBuf) {
    let mut h = home("sony_playstation2", "ps2/Quest.iso", &[]);
    h.reg.emulators = vec![install(InstallKind::Flatpak { app_id: "net.pcsx2.PCSX2".into() }, "Flatpak")];
    let file = write(&h.home.join(CARDS).join("Mcd001.ps2"), &card(8, true, &[]));
    let e = EmuGame {
        game: Arc::new(item(&at(file.clone()), &pcsx2::CARDS, &h.home)),
        reg: Some(Arc::new(h.reg.clone())),
        roms: Some(Arc::new(Roms::of([&h.game]))),
        alike: vec![],
    };
    (h, e, file)
}

#[test]
fn a_card_goes_by_its_place() {
    let home = Path::new("/home/x");
    let card = |p: &str| item(&at(p.into()), &pcsx2::CARDS, home);
    let one = card("/home/x/Cards/Mcd001.ps2");
    assert!(file(&one).is_some() && one.id < 0);
    assert_eq!(one.source_id, "card:<home>/Cards/Mcd001.ps2");
    assert_eq!((one.id, &one.source_id), (card("/home/x/Cards/Mcd001.ps2").id, &one.source_id));
    assert_ne!(one.id, card("/home/x/Other/Mcd001.ps2").id);
    assert!(is_key(&format!("{}-{}", one.source.key(), one.source_id)));
    for key in ["emulator-ps2/card:x", "steam-card:x", "emulator-auto-1/Quest.iso"] {
        assert!(!is_key(key), "{key}");
    }
    let mut game = home_game();
    assert!(file(&game).is_none());
    game.source = Source::Steam;
    game.source_id = one.source_id;
    assert!(file(&game).is_none());
}

fn home_game() -> Game {
    home("sony_playstation2", "ps2/Quest.iso", &[]).game
}

#[test]
fn only_that_file_and_only_a_card() {
    let (h, e, file) = setup();
    let g = Guard::of(&e, &Saves::default());
    assert_eq!(g.refuses(&file), None);
    write(&file, &card(64, true, &[]));
    assert_eq!(g.refuses(&file), None, "the largest there is");
    assert_eq!(g.refuses(&write(&file.with_file_name("Mcd002.ps2"), &card(8, true, &[]))), Some(Refused::NotTheCard));
    // Something else took its place: not backed up, and no restore writes over it.
    write(&file, &vec![0; 8_650_752]);
    assert_eq!(g.refuses(&file), Some(Refused::NotTheCard));
    write(&file, b"short");
    assert_eq!(g.refuses(&file), Some(Refused::NotTheCard));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(g.refuses(&file), None, "gone: a restore puts it back");
    // A zip changed by hand, with something else in it.
    let roots = [RootRec {
        path: file.parent().unwrap().to_str().unwrap().into(),
        portable: String::new(),
        added: Default::default(),
    }];
    let of = |rel: &str, size: u64| {
        g.allows_restore(&roots, &[FileRec { root: 0, rel: rel.into(), size, ..Default::default() }]).is_ok()
    };
    assert!(of("Mcd001.ps2", 8_650_752) && !of("Mcd001.ps2", 4_194_304) && !of("Mcd002.ps2", 8_650_752));
    // For a game, a card is still too large, and a ROM named like one is still a ROM.
    let game = Guard::of(&EmuGame { game: Arc::new(h.game.clone()), ..e.clone() }, &Saves::default());
    write(&file, &card(32, true, &[]));
    assert_eq!(game.refuses(&file), Some(Refused::TooLarge));
    let rom = EmuGame { roms: Some(Arc::new(Roms::of([&*e.game]))), ..e };
    assert_eq!(Guard::of(&rom, &Saves::default()).refuses(&file), Some(Refused::GameFile));
}

/// A card that is a folder: what is on it, and nothing beside it. A file there may be called anything.
#[test]
fn only_what_is_on_a_folder_card() {
    let (h, e, file) = setup();
    std::fs::remove_file(&file).unwrap();
    foldercard::tests::card(&file, "q1", "r1");
    let g = Guard::of(&e, &Saves::default());
    let on = |rel: &str| g.refuses(&write(&file.join(rel), b"x"));
    for ok in ["_pcsx2_superblock", "BASLUS-12345QUEST/save", "BASLUS-12345QUEST/setup.ini", "BASLUS-12345QUEST/a.iso"]
    {
        assert_eq!(on(ok), None, "{ok}");
    }
    assert_eq!(on("BASLUS-12345QUEST/prod.keys"), Some(Refused::Private));
    for no in ["notes.txt", "_pcsx2_deleted_BASLUS-1OLD/save", "../Mcd002.ps2/BASLUS-12345QUEST/save"] {
        assert_eq!(on(no), Some(Refused::NotTheCard), "{no}");
    }
    assert_eq!(g.refuses(&file), Some(Refused::NotPlain), "not the folder itself as a file");
    let game = file.join("BASLUS-12345QUEST/save");
    let rom = crate::model::Game { emu: Some(EmuRef { rom: game.clone(), ..Default::default() }), ..h.game.clone() };
    let e = EmuGame { roms: Some(Arc::new(Roms::of([&rom]))), ..e };
    assert_eq!(Guard::of(&e, &Saves::default()).refuses(&game), Some(Refused::GameFile));
    // … and then nothing of the card is backed up, rather than a part of it.
    let mut found = crate::saves::walk::Found::default();
    e.find(&e.saves(&[]), &[], &mut found);
    assert!(found.roots.is_empty() && found.unread == [file.clone()], "{found:?}");
}

#[test]
fn where_a_backup_goes() {
    let (h, e, file) = setup();
    let s = e.saves(&[]);
    assert_eq!((s.cores(), s.unplaced.clone()), (vec!["PCSX2".to_string()], None));
    // (What is among them is taken for RetroArch's: an open RetroArch would hold a card up.)
    assert!(s.files.is_empty());
    assert_eq!(s.programs, [h.home.join(".var/app/net.pcsx2.PCSX2")]);
    let dir = file.parent().unwrap();
    let place = |from: &str, file: &str, core: &str| s.place(&h.home.join(from), &[file.into()], &[core.into()]);
    assert_eq!(place(CARDS, "Mcd001.ps2", CORE).unwrap(), dir);
    // From another install: only a card of the same name.
    assert_eq!(place("elsewhere", "Mcd001.ps2", CORE).unwrap(), dir);
    assert!(place("elsewhere", "Mcd002.ps2", CORE).is_err() && place("elsewhere", "Mcd001.ps2", "mGBA").is_err());
    assert!(s.place(&h.home.join("elsewhere"), &["Mcd001.ps2".into(), "x".into()], &[CORE.into()]).is_err());
    let none = EmuGame { reg: None, ..e };
    assert_eq!(none.saves(&[]).unplaced, Some(Unplaced::NotLooked));
}

/// A backup is of a card's file or of a card's folder, and nothing else is in it.
#[test]
fn which_kind_of_card_a_backup_is_of() {
    let of = |files: &[&str]| Kept::of(Path::new("Mcd001.ps2"), &files.iter().map(PathBuf::from).collect::<Vec<_>>());
    assert_eq!(of(&["Mcd001.ps2"]), Some(Kept::File));
    let whole = ["Mcd001.ps2/_pcsx2_superblock", "Mcd001.ps2/BASLUS-12345QUEST/save"];
    assert_eq!(of(&whole), Some(Kept::Folder));
    for more in ["Mcd002.ps2", "Mcd002.ps2/BASLUS-12345QUEST/save", "Mcd001.ps2/notes.txt", "Mcd001.ps2"] {
        assert_eq!(of(&[whole[0], whole[1], more]), None, "{more}");
    }
    assert_eq!((of(&[]), of(&["Mcd002.ps2"])), (None, None));
}
