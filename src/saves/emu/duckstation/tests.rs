use super::super::ps1card::tests::card;
use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;

fn quest(rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("sony_playstation", rom, &[]);
    h.install("duckstation", "DuckStation", kind(&h.home));
    h.game.emu.as_mut().unwrap().serial = Some("SLUS-12345".into());
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/duckstation-qt") }
}

const OWN: &str = ".local/share/duckstation";

/// Cards in `dir`: this game's, others', one for all, one with nothing on it, and one of slot 2.
fn fill(h: &Home, dir: &str) -> Vec<String> {
    let cards = [
        ("Quest (USA)_1.mcd", &["BASLUS-12345QUEST", "BASLUS-12345QUEST2"][..]),
        ("Quest (USA)_2.mcd", &["BASLUS-12345QUEST"]),
        ("Quest II (USA)_1.mcd", &["BASLUS-54321QUEST2", "BASLUS-12345QUEST"]),
        ("Racer (Europe)_1.mcd", &["BESLES-54321RACER"]),
        ("New (USA)_1.mcd", &[]),
        ("shared_card_1.mcd", &["BASLUS-12345QUEST"]),
        ("old/Quest (USA)_1.mcd", &["BASLUS-12345QUEST"]),
    ];
    for (name, saves) in cards {
        write(&h.home.join(dir).join(name), &card(saves));
    }
    write(&h.home.join(dir).join("Other_1.mcd"), b"no card");
    vec![format!("{dir}/Quest (USA)_1.mcd")]
}

fn set(h: &Home, file: &str, text: &str) {
    write(&h.home.join(file), text.replace("~", h.home.to_str().unwrap()).as_bytes());
}

#[test]
fn a_games_own_card_is_told_by_its_saves() {
    type Kind = fn(&Path) -> InstallKind;
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/DuckStation.AppImage") };
    let kinds: [(Kind, &str, &str); 5] = [
        (native, "", OWN),
        (native, "bin/portable.txt", "bin"),
        (
            |_| InstallKind::Flatpak { app_id: "org.duckstation.DuckStation".into() },
            "",
            ".var/app/org.duckstation.DuckStation/config/duckstation",
        ),
        (appimage, "", OWN),
        (appimage, "Apps/portable.txt", "Apps"),
    ];
    for (kind, marker, own) in kinds {
        let h = quest("psx/Quest.chd", kind);
        if !marker.is_empty() {
            write(&h.home.join(marker), b"");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{own}: known, and nothing saved yet");
        let cards = fill(&h, &format!("{own}/memcards"));
        assert_eq!((h.found(), h.unplaced()), (cards, None), "{own}");
    }
}

#[test]
fn the_players_choice_of_cards_counts() {
    let h = quest("psx/Quest.chd", native);
    let title = fill(&h, &format!("{OWN}/memcards"));
    let at = |name: &str| format!("{OWN}/memcards/{name}");
    for name in ["SLUS-12345_1.mcd", "Quest_1.mcd"] {
        // (Named for the game: what is on it doesn't matter.)
        write(&h.home.join(at(name)), &card(&["BASLUS-12345QUEST", "BASLUS-54321OTHER"]));
    }
    let settings = format!("{OWN}/settings.ini");
    let of = |kind: &str| {
        set(&h, &settings, &format!("[MemoryCards]\nCard1Type = {kind}\n"));
        (h.found(), h.unplaced())
    };
    assert_eq!(of("PerGameTitle"), (title.clone(), None));
    assert_eq!(of("PerGame"), (vec![at("SLUS-12345_1.mcd")], None));
    assert_eq!(of("PerGameFileTitle"), (vec![at("Quest_1.mcd")], None));
    assert_eq!(of("Shared"), (vec![], Some(Unplaced::Shared("DuckStation".into()))));
    assert_eq!(of("None"), (vec![], None));
    assert_eq!(of("NonPersistent"), (vec![], None));
    // This game's own settings, and slot 2.
    let own = format!("{OWN}/gamesettings/SLUS-12345.ini");
    set(&h, &own, "[MemoryCards]\nCard1Type = PerGame\nCard2Type = PerGameTitle\n");
    assert_eq!((h.found(), h.unplaced()), (vec![at("Quest (USA)_2.mcd"), at("SLUS-12345_1.mcd")], None));
    // Another folder.
    std::fs::remove_file(h.home.join(own)).unwrap();
    let mine = fill(&h, "Saves/ps1");
    set(&h, &settings, "[MemoryCards]\nDirectory = ~/Saves/ps1\n");
    assert_eq!((h.found(), h.unplaced()), (mine, None));
    set(&h, &settings, "[MemoryCards]\nDirectory = /gone/away\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("DuckStation".into()))));
}

#[test]
fn what_cant_be_told_is_said() {
    let mut h = quest("psx/Quest.chd", native);
    // Its saves are only among another game's.
    let dir = h.home.join(OWN).join("memcards");
    write(&dir.join("Quest II (USA)_1.mcd"), &card(&["BASLUS-54321QUEST2", "BASLUS-12345QUEST"]));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Shared("DuckStation".into()))));
    fill(&h, &format!("{OWN}/memcards"));
    assert_eq!((h.found().len(), h.unplaced()), (1, None));
    let notes = |h: &Home| h.emu().saves(&[]).restore_notes().len();
    assert_eq!(notes(&h), 0);
    h.reg.emulators[0].args = "-resume".into();
    assert_eq!((h.found().len(), notes(&h)), (1, 1));
    h.reg.emulators[0].args = "-dataroot /x".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    h.reg.emulators[0].args.clear();
    for none in [None, Some("QUEST"), Some("SLUS_123.45")] {
        h.game.emu.as_mut().unwrap().serial = none.map(str::to_string);
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("DuckStation".into()))), "{none:?}");
    }
}

#[test]
fn another_games_card_is_never_written_over() {
    let h = quest("psx/Quest.chd", native);
    let dir = h.home.join(OWN).join("memcards");
    fill(&h, &format!("{OWN}/memcards"));
    let saves = h.emu().saves(&[]);
    // Its own, one that is gone, and one with nothing on it.
    for f in ["Quest (USA)_1.mcd", "Quest (Europe)_1.mcd", "New (USA)_1.mcd"] {
        assert!(saves.holds(&dir.join(f)), "{f}");
    }
    for f in ["Racer (Europe)_1.mcd", "Quest II (USA)_1.mcd", "shared_card_1.mcd", "Other_1.mcd", "Quest (USA)_2.mcd"] {
        assert!(!saves.holds(&dir.join(f)), "{f}");
    }
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest("psx/Quest.chd", native);
    fill(&h, &format!("{OWN}/memcards"));
    for file in ["settings.ini", "gamesettings/SLUS-12345.ini"] {
        unread_settings_are_said(&h, &format!("{OWN}/{file}"));
    }
}
