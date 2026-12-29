use super::super::tests::{Home, home, write};
use super::super::{Alike, Unplaced};
use crate::emulation::detect::InstallKind;
use crate::scan::emulation::identify::chd;
use std::path::Path;

const DATA: &str = ".local/share/flycast";

fn quest(platform: &str, rom: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home(platform, rom, &[]);
    h.install("flycast", "Flycast", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/flycast") }
}

/// A made-up disc with the number `T 12345`.
fn disc(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let h = quest("sega_dreamcast", "dc/Quest.gdi", kind);
    let mut track = b"SEGA SEGAKATANA ".to_vec();
    track.resize(2048, b' ');
    track[0x40..0x47].copy_from_slice(b"T 12345");
    write(&h.home.join("roms/dc/track03.iso"), &track);
    write(
        &h.home.join("roms/dc/Quest.gdi"),
        b"3\n1 0 4 2048 a.iso 0\n2 600 0 2352 b.raw 0\n3 45000 4 2048 track03.iso 0\n",
    );
    h
}

fn cards(h: &Home, dir: &str) -> Vec<String> {
    for f in
        ["T_12345_vmu_save_A1.bin", "T_123456_vmu_save_A1.bin", "vmu_save_A1.bin", "vmu_save_A2.bin", "dc_nvmem.bin"]
    {
        write(&h.home.join(dir).join(f), b"card");
    }
    vec![format!("{dir}/T_12345_vmu_save_A1.bin")]
}

fn cfg(h: &Home, text: &str) {
    write(&h.home.join(".config/flycast/emu.cfg"), text.as_bytes());
}

#[test]
fn a_dreamcast_game_has_a_card_of_its_own() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str); 3] = [
        (native, DATA),
        (
            |_| InstallKind::Flatpak { app_id: "org.flycast.Flycast".into() },
            ".var/app/org.flycast.Flycast/data/flycast",
        ),
        (|h| InstallKind::AppImage { path: h.join("Apps/flycast.AppImage") }, DATA),
    ];
    for (kind, dir) in kinds {
        let h = disc(kind);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{dir}: known, and nothing saved yet");
        let own = cards(&h, dir);
        assert_eq!((h.found(), h.unplaced()), (own, None), "{dir}");
    }
}

#[test]
fn its_settings_count() {
    let h = disc(native);
    let own = cards(&h, DATA);
    let shared = Some(Unplaced::Shared("Flycast".into()));
    cfg(&h, "[config]\nPerGameVmu = no\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], shared.clone()), "one card for every game");
    cfg(&h, "[config]\nPerGameVmu = no\n[T 12345]\nconfig.PerGameVmu = yes\n");
    assert_eq!((h.found(), h.unplaced()), (own.clone(), None), "the game's own setting");
    cfg(&h, "[config]\nPerGameVmu = yes\n[T 12345]\nconfig.PerGameVmu = no\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], shared));
    cfg(&h, &format!("[config]\nDreamcast.VMUPath = {}\n", h.home.join("cards").display()));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Flycast".into()))));
    let moved = cards(&h, "cards");
    assert_eq!((h.found(), h.unplaced()), (moved, None));
}

#[test]
fn no_number_or_an_argument_is_said() {
    let h = quest("sega_dreamcast", "dc/Quest.chd", native);
    cards(&h, DATA);
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Flycast".into()))));
    let mut h = disc(native);
    cards(&h, DATA);
    h.reg.emulators[0].args = "-config config:PerGameVmu=no".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
}

#[test]
fn an_arcade_games_files_have_its_whole_name() {
    let h = quest("arcade", "naomi/quest2.zip", native);
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "known, and nothing saved yet");
    let put = |dir: &str| {
        for f in ["quest2.zip.nvmem", "quest2.zip.eeprom", "quest2.zip-p1.card", "quest.zip.nvmem", "quest2.nvmem"] {
            write(&h.home.join(dir).join(f), b"x");
        }
        ["-p1.card", ".eeprom", ".nvmem"].map(|e| format!("{dir}/quest2.zip{e}")).to_vec()
    };
    assert_eq!(put(DATA), h.found());
    let own = put("arcade");
    cfg(&h, &format!("[config]\nDreamcast.SavePath = {}\n", h.home.join("arcade").display()));
    assert_eq!((h.found(), h.unplaced()), (own, None));
}

#[test]
fn the_card_that_is_there_tells_when_nothing_is_set() {
    // (Before 2.7 every game used the shared one.)
    let h = disc(native);
    write(&h.home.join(DATA).join("vmu_save_A1.bin"), b"card");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Shared("Flycast".into()))));
    cfg(&h, "[config]\nPerGameVmu = yes\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], None));
    let older = write(&h.home.join(DATA).join("Quest.gdi_vmu_save_A1.bin"), b"card");
    assert_eq!(h.found(), [format!("{DATA}/Quest.gdi_vmu_save_A1.bin")], "an older version's name");
    std::fs::remove_file(older).unwrap();
    let usual = cards(&h, DATA);
    std::fs::create_dir(h.home.join("cards")).unwrap();
    cfg(&h, &format!("[config]\nPerGameVmu = yes\nDreamcast.VMUPath = {}\n", h.home.join("cards").display()));
    assert_eq!(h.found(), usual, "still read from the usual folder");
    let moved = cards(&h, "cards");
    assert_eq!(h.found(), moved);
}

#[test]
fn a_chd_says_its_number_too() {
    let h = quest("sega_dreamcast", "dc/Quest.chd", native);
    write(&h.home.join("roms/dc/Quest.chd"), &chd::made::dreamcast("T 12345"));
    let own = cards(&h, DATA);
    assert_eq!((h.found(), h.unplaced()), (own, None));
}

/// Two copies of one game, whatever their files are called and packed as: only the discs say so.
#[test]
fn a_card_two_copies_of_a_game_share_is_said() {
    let mut h = disc(native);
    let save = h.home.join(&cards(&h, DATA)[0]);
    let mut games = vec![h.game.clone()];
    for (name, number) in [("Translated", "T 12345"), ("Racer", "T 54321"), ("Homebrew", "T0000")] {
        let mut g = h.game.clone();
        (g.id, g.name) = (h.game.id + games.len() as i64, name.into());
        g.emu.as_mut().unwrap().rom = write(&h.home.join(format!("roms/dc/{name}.chd")), &chd::made::dreamcast(number));
        games.push(g);
    }
    let mut elsewhere = games[1].clone();
    (elsewhere.id, elsewhere.name) = (h.game.id + 9, "Elsewhere".into());
    let e = elsewhere.emu.as_mut().unwrap();
    (e.platform, e.rom) = ("sony_playstation".into(), h.home.join("roms/psx/Elsewhere.chd"));
    games.push(elsewhere);
    for (g, other) in [(0, "Translated"), (1, "Quest")] {
        h.game = games[g].clone();
        h.alike = Alike::of(&games).others(&h.game).iter().map(|g| (**g).clone()).collect();
        assert_eq!(h.alike.len(), 3, "every other one of this console may be");
        let said = h.emu().shared_note(std::slice::from_ref(&save)).unwrap();
        assert!(said.contains(&format!("with {other} (")), "{said}");
    }
    h.game = games[2].clone();
    h.alike = Alike::of(&games).others(&h.game).iter().map(|g| (**g).clone()).collect();
    assert_eq!(h.emu().shared_note(&[save]), None);
}
