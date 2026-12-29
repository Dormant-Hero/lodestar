use super::super::ps1card::tests::card;
use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;
use crate::scan::emulation::identify::chd;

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
    assert_eq!(of("Shared"), (vec![], Some(Unplaced::Card("DuckStation".into()))));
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
    // As DuckStation writes it with such a name, and with a remark behind it.
    let mine = fill(&h, "Saves #1; ps1");
    set(&h, &settings, "[MemoryCards]\nDirectory = \"~/Saves #1; ps1\"\nCard1Type = PerGameTitle # mine\n");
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
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Card("DuckStation".into()))));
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

/// The shared cards here: name, file's place, and whether something is on it.
fn shared(h: &Home) -> Vec<(String, String, bool)> {
    let all = super::super::card::cards(&h.reg).into_iter().map(|(c, m)| {
        assert_eq!(m.name, "DuckStation");
        let at = c.path.strip_prefix(&h.home).unwrap_or(&c.path).to_string_lossy().into_owned();
        (c.name, at, matches!(c.on, On::Saves(Some(v)) if !v.is_empty()))
    });
    all.collect()
}

fn row(name: &str, at: &str, on: bool) -> (String, String, bool) {
    (format!("DuckStation {name}"), at.into(), on)
}

#[test]
fn cards_that_games_share_are_items_of_their_own() {
    let h = quest("psx/Quest.chd", native);
    assert_eq!(shared(&h), []);
    let at = |name: &str| format!("{OWN}/memcards/{name}");
    fill(&h, &format!("{OWN}/memcards"));
    let mixed = row("memory card (Quest II (USA)_1)", &at("Quest II (USA)_1.mcd"), true);
    let one = row("shared memory card 1", &at("shared_card_1.mcd"), true);
    assert_eq!(shared(&h), [one.clone(), mixed.clone()]);
    // One that is chosen is listed before anything is on it; a game may have another.
    let settings = format!("{OWN}/settings.ini");
    set(&h, &settings, "[MemoryCards]\nCard2Type = Shared\nCard1Path = both.mcd\n");
    let two = row("shared memory card 2", &at("shared_card_2.mcd"), false);
    assert_eq!(shared(&h), [two.clone(), mixed.clone()]);
    write(&h.home.join(at("both.mcd")), &card(&["BESLES-54321RACER"]));
    let game = "[MemoryCards]\nCard1Type = Shared\nCard1Path = ~/Saves/racer.mcd\n";
    set(&h, &format!("{OWN}/gamesettings/SLES-54321.ini"), game);
    let both = row("shared memory card 1", &at("both.mcd"), true);
    assert_eq!(shared(&h), [both, two, row("memory card (racer)", "Saves/racer.mcd", false), mixed]);
}

#[test]
fn a_shared_card_is_backed_up_whole() {
    use super::super::{EmuGame, card::item};
    let h = quest("psx/Quest.chd", native);
    fill(&h, &format!("{OWN}/memcards"));
    let (c, m) = super::super::card::cards(&h.reg).remove(0);
    let e = EmuGame { game: std::sync::Arc::new(item(&c, m, &h.home)), ..h.emu() };
    let saves = e.saves(&[]);
    assert_eq!((saves.cores(), saves.called.clone()), (vec!["DuckStation".to_string()], vec!["duckstation"]));
    let mut found = crate::saves::walk::Found::default();
    e.find(&saves, &[], &mut found);
    let dir = c.path.parent().unwrap().to_path_buf();
    assert_eq!(found.roots, [(dir.clone(), [PathBuf::from("shared_card_1.mcd")].into())].into());
    // Back only onto the card with that name, and onto nothing that is no card.
    let to = |name: &str| saves.place(&h.home.join("else"), &[name.into()], &["DuckStation".into()]);
    assert!(to("shared_card_1.mcd").is_ok_and(|d| d == dir) && to("shared_card_2.mcd").is_err());
    let guard = super::super::guard::Guard::of(&e, &saves);
    assert_eq!(guard.refuses(&c.path), None);
    write(&c.path, b"something else");
    assert!(guard.refuses(&c.path).is_some());
}

#[test]
fn settings_that_cant_be_read_are_said() {
    let h = quest("psx/Quest.chd", native);
    fill(&h, &format!("{OWN}/memcards"));
    for file in ["settings.ini", "gamesettings/SLUS-12345.ini"] {
        unread_settings_are_said(&h, &format!("{OWN}/{file}"));
    }
}

#[test]
fn a_chd_says_its_number() {
    let mut h = quest("psx/Quest.chd", native);
    let own = fill(&h, &format!("{OWN}/memcards"));
    write(&h.home.join("roms/psx/Quest.chd"), &chd::made::playstation("SLUS-12345"));
    // (Guessed by its file's name, or not at all.)
    for serial in [None, Some("SLUS-54321".to_string())] {
        h.game.emu.as_mut().unwrap().serial = serial;
        assert_eq!((h.found(), h.unplaced()), (own.clone(), None));
    }
    // One of two discs in a list of them.
    let disc = h.home.join("roms/psx/Quest.chd");
    let e = h.game.emu.as_mut().unwrap();
    (e.serial, e.files) = (None, vec![disc]);
    e.rom = write(&h.home.join("roms/psx/Quest.m3u"), b"Quest.chd\n");
    assert_eq!((h.found(), h.unplaced()), (own, None));
}
