//! Memory cards that many games save on, as `AppState` handles them. Made-up cards and games in a test home;
//! no emulator is started.

use super::cards::{Now, OnCard, Pick, WHAT, count_line, is_card_id, names_of, not_here};
use super::restore_tests::{World, put, world};
use super::tests::settle;
use super::*;
use crate::emulation::detect::InstallKind;
use crate::emulation::registry::Registry;
use crate::model::EmuRef;
use crate::saves::emu::card;
use crate::saves::emu::foldercard::tests::{card as folder_card, save as save_on};
use crate::saves::emu::pcsx2::tests::pcsx2;
use crate::saves::emu::ps2card::tests::{File, card as made_card};
use crate::saves::rules::{Keep, When};
use std::sync::Arc;

const CARDS: &str = ".config/PCSX2/memcards";
const FLATPAK: &str = ".var/app/net.pcsx2.PCSX2/config/PCSX2/memcards";
const SYSTEM: (&str, &[File]) = ("BADATA-SYSTEM", &[("BXDATA-SYSTEM", 5, 1)]);

/// A card with Quest and Racer on it, each written on that day.
fn card_of(quest: u8, racer: u8) -> Vec<u8> {
    let (q, r) = ([("save", 10, quest)], [("save", 20, racer)]);
    made_card(8, true, &[SYSTEM, ("BASLUS-12345QUEST", &q), ("BESLES-54321RACER", &r)])
}

/// Five PlayStation 2 games and PCSX2, with these cards in its folder.
fn setup(cards: &[(&str, &[u8])]) -> World {
    let mut w = world(&[]);
    w.st.saves.started = true;
    let names = [("Quest", "SLUS-12345"), ("Racer", "SLES-54321"), ("Three", ""), ("Four", ""), ("Five", "")];
    for (i, (name, serial)) in names.into_iter().enumerate() {
        let rom = w.home.join(format!("roms/ps2/{name}.iso"));
        put(&rom, b"rom");
        let serial = Some(serial.to_string()).filter(|s| !s.is_empty());
        let emu = EmuRef { platform: "sony_playstation2".into(), rom, serial, ..Default::default() };
        let source_id = format!("ps2/{name}.iso");
        let id = i as GameId + 1;
        w.st.library.games.push(Game { id, source: Source::Emulator, source_id, emu: Some(emu), ..Game::blank(name) });
    }
    w.st.library = crate::library::Library::new(std::mem::take(&mut w.st.library.games));
    for (name, bytes) in cards {
        put(&w.home.join(CARDS).join(name), bytes);
    }
    let path = w.home.join("bin/pcsx2-qt");
    installed(&mut w, InstallKind::Binary { path });
    w
}

/// PCSX2 is installed as `kind`, and its cards were looked at.
fn installed(w: &mut World, kind: InstallKind) {
    let reg = Registry { emulators: vec![pcsx2(kind, "")], config: Default::default(), home: w.home.clone() };
    w.st.saves.cards.emulators = Some(Arc::new(reg));
    looked(w);
}

/// The cards are looked at now, and what that starts is done.
fn looked(w: &mut World) {
    w.st.cards_changed();
    for _ in 0..500 {
        w.st.poll_cards();
        if w.st.cards_known() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(w.st.cards_known());
    settle(&mut w.st);
}

fn cards(w: &World) -> Vec<GameId> {
    w.st.card_items().map(|g| g.id).collect()
}

fn listed(w: &mut World) {
    w.st.count_saves();
    settle(&mut w.st);
}

fn kinds(w: &mut World, id: GameId) -> Vec<Kind> {
    listed(w);
    w.st.backups_of(id).iter().map(|b| b.kind).collect()
}

fn play(w: &mut World, id: GameId) {
    w.st.saves_after_play(id);
    looked(w);
}

/// The question before the newest backup is put back, once all of it is known.
fn question(w: &mut World, id: GameId, backup: &Path) -> String {
    w.st.count_newer(id, backup);
    assert!(w.st.restore_looks());
    for _ in 0..500 {
        settle(&mut w.st);
        w.st.poll_cards();
        if !w.st.restore_looks() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!w.st.restore_looks());
    w.st.emulated_note(id, backup).unwrap()
}

#[test]
fn a_card_is_backed_up_once_however_many_games_were_played() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1)), ("Mcd002.ps2", &made_card(8, true, &[SYSTEM]))]);
    let ids = cards(&w);
    assert_eq!(ids.len(), 2);
    for id in 1..=2 {
        w.st.saves_after_play(id);
    }
    looked(&mut w);
    assert_eq!(kinds(&mut w, ids[0]), [Kind::AfterPlay], "two games, one copy");
    assert!(kinds(&mut w, ids[1]).is_empty(), "no game's saves on it");
    // Played without saving.
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, ids[0]).len(), 1);
    // Its backup is the whole file.
    let b = w.st.backups_of(ids[0]).remove(0);
    let mut zip = crate::saves::archive::Reader::open(&b.path).unwrap();
    let (index, mut out) = (zip.index().unwrap(), vec![]);
    zip.extract(&index.files[0], &mut out).unwrap();
    assert!(index.files.len() == 1 && out == card_of(1, 1));
    // "Back up all" has it too, and says of the games where their saves are.
    put(&w.home.join(CARDS).join("Mcd001.ps2"), &card_of(2, 1));
    looked(&mut w);
    w.st.back_up_all_saves();
    settle(&mut w.st);
    assert_eq!(kinds(&mut w, ids[0]), [Kind::Manual, Kind::AfterPlay]);
    let groups = w.st.left_out_groups().unwrap();
    assert_eq!(groups.iter().map(|(k, v)| (*k, v.len())).collect::<Vec<_>>(), [(LeftOut::OnCard, 5)]);
    assert!(w.st.toasts.last().unwrap().text.contains("5 with their saves on memory cards"));
}

#[test]
fn a_game_of_its_own_schedule_doesnt_hold_its_card_back() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    w.st.set_game_when(1, Some(When::ByHand));
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id), [Kind::AfterPlay]);
    // The card's own choice counts.
    w.st.set_game_when(id, Some(When::ByHand));
    put(&w.home.join(CARDS).join("Mcd001.ps2"), &card_of(2, 1));
    play(&mut w, 2);
    assert_eq!(kinds(&mut w, id).len(), 1);
    // A game on another console says nothing of these cards.
    w.st.set_game_when(id, None);
    w.st.library.games[2].emu.as_mut().unwrap().platform = "sony_playstation".into();
    play(&mut w, 3);
    assert_eq!(kinds(&mut w, id).len(), 1);
}

#[test]
fn a_daily_backup_of_five_games_makes_one_copy_of_their_card() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    w.st.config.save_backups.set_when(When::Daily);
    w.st.saves.timer.at = Some(std::time::Instant::now());
    w.st.saves_timer();
    settle(&mut w.st);
    assert_eq!(kinds(&mut w, id), [Kind::Timed]);
}

#[test]
fn a_restore_brings_the_whole_card_back_and_can_be_undone() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1)), ("Mcd002.ps2", &card_of(5, 5))]);
    let (id, other) = (cards(&w)[0], cards(&w)[1]);
    w.st.back_up_game_saves(id);
    settle(&mut w.st);
    listed(&mut w);
    let first = w.st.backups_of(id).remove(0).path;
    let said = question(&mut w, id, &first);
    assert!(said.contains("whole card") && said.contains("Nothing on the card has changed"), "{said}");
    // Racer was played on, and another game is new.
    let later = [
        SYSTEM,
        ("BASLUS-12345QUEST", &[("save", 10, 1)][..]),
        ("BESLES-54321RACER", &[("save", 20, 9)][..]),
        ("BASLUS-99999NEW", &[("save", 1, 9)][..]),
    ];
    let later = made_card(8, true, &later);
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &later);
    w.st.saves.newer = None;
    let said = question(&mut w, id, &first);
    assert!(said.contains("goes back too: Racer."), "{said}");
    assert!(said.contains("gone from the card: BASLUS-99999NEW."), "{said}");
    assert!(!said.contains("Quest") && said.contains("backed up first"), "{said}");
    w.st.restore_saves(id, first.clone());
    settle(&mut w.st);
    assert!(std::fs::read(&file).unwrap() == card_of(1, 1));
    assert!(std::fs::read(file.with_file_name("Mcd002.ps2")).unwrap() == card_of(5, 5), "the other card stays");
    // Undone: the same bytes as before.
    listed(&mut w);
    let undo = w.st.backups_of(id).into_iter().find(|b| b.kind == Kind::BeforeRestore).unwrap().path;
    w.st.restore_saves(id, undo);
    settle(&mut w.st);
    assert!(std::fs::read(&file).unwrap() == later);
    assert!(w.st.backups_of(other).is_empty());
}

#[test]
fn a_wiped_card_keeps_its_backups_the_newest() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    play(&mut w, 1);
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &vec![0xff; 8_650_752]);
    // (Also when Lodestar didn't look at it since.)
    w.st.back_up_game_saves(id);
    settle(&mut w.st);
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id).len(), 1);
    let b = w.st.backups_of(id).remove(0).path;
    let said = question(&mut w, id, &b);
    assert!(said.contains("no saves on the card here now"), "{said}");
    assert_eq!(w.st.cards_to_back_up().count(), 0);
    w.st.restore_saves(id, b);
    settle(&mut w.st);
    assert!(std::fs::read(&file).unwrap() == card_of(1, 1));
    // The page has its games again, and "Back up all" the card.
    w.st.poll_cards();
    while !w.st.cards_known() {
        w.st.poll_cards();
    }
    assert_eq!(w.st.cards_to_back_up().count(), 1);
    assert_eq!(w.st.card_games(id, true).as_deref(), Some("Quest, Racer"));
}

/// Many people have a card for each game: only those written since their backup are read after a play.
#[test]
fn only_the_cards_written_since_are_backed_up_after_a_play() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1)), ("Mcd002.ps2", &card_of(2, 2))]);
    let ids = cards(&w);
    let written = |w: &World, name: &str, ago: u64| {
        let f = std::fs::File::options().write(true).open(w.home.join(CARDS).join(name)).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(ago)).unwrap();
    };
    written(&w, "Mcd001.ps2", 3600);
    written(&w, "Mcd002.ps2", 3600);
    looked(&mut w);
    assert_eq!(w.st.cards_written(), ids, "no backup yet");
    play(&mut w, 1);
    assert!(ids.iter().all(|id| kinds(&mut w, *id).len() == 1));
    assert!(w.st.cards_written().is_empty());
    put(&w.home.join(CARDS).join("Mcd002.ps2"), &card_of(3, 3));
    looked(&mut w);
    assert_eq!(w.st.cards_written(), [ids[1]]);
}

/// A game may have several saves on a card: one more is a change to it, not a game the backup doesn't have.
#[test]
fn the_question_speaks_of_games_not_of_saves() {
    const SLOT: &[File] = &[("save", 1, 1)];
    let of = |saves: &[&'static str]| {
        let saves: Vec<_> = saves.iter().map(|s| (*s, SLOT)).chain([SYSTEM]).collect();
        made_card(8, true, &saves)
    };
    let mut w = setup(&[("Mcd001.ps2", &of(&["BASLUS-12345SLOT1", "BASLUS-77777GONE"]))]);
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &of(&["BASLUS-12345SLOT1", "BASLUS-12345SLOT2"]));
    let said = question(&mut w, id, &b);
    assert!(said.contains("This game changed since then and goes back too: Quest."), "{said}");
    assert!(said.contains("isn't on the card now, and its saves come back: BASLUS-77777GONE."), "{said}");
    assert!(!said.contains("will be gone"), "{said}");
    std::fs::write(&b, b"cut off").unwrap();
    w.st.saves.newer = None;
    let said = question(&mut w, id, &b);
    assert!(said.contains("can't read which games are in this backup"), "{said}");
}

#[test]
fn a_card_that_may_not_be_opened_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let (id, file) = (cards(&w)[0], w.home.join(CARDS).join("Mcd001.ps2"));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&file).is_ok() {
        return; // (Run as root.)
    }
    w.st.back_up_game_saves(id);
    settle(&mut w.st);
    let said: Vec<&str> = w.st.toasts.iter().map(|t| t.text.as_str()).collect();
    assert!(said.iter().any(|t| t.contains("Lodestar can't read") && t.contains("Mcd001.ps2")), "{said:?}");
    assert!(kinds(&mut w, id).is_empty());
}

#[test]
fn a_card_that_cant_be_read_is_backed_up_and_the_question_says_so() {
    let mut damaged = card_of(1, 1);
    damaged[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut w = setup(&[("Mcd001.ps2", &damaged)]);
    let id = cards(&w)[0];
    assert!(w.st.card_games(id, true).unwrap().contains("can't tell"));
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id), [Kind::AfterPlay]);
    let b = w.st.backups_of(id).remove(0).path;
    assert!(question(&mut w, id, &b).contains("can't read which games are in this backup"));
}

#[test]
fn several_games_restored_at_once_leave_the_cards_alone() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    play(&mut w, 1);
    listed(&mut w);
    let e = w.st.backed_up_games().remove(0);
    assert!(e.id == Some(id) && e.is_card() && e.restorable() && !e.tickable());
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &card_of(7, 7));
    w.st.restore_latest(&[id, 1]);
    settle(&mut w.st);
    assert!(std::fs::read(&file).unwrap() == card_of(7, 7));
    assert!(w.st.latest_notes_now(&[1]).notes.iter().any(|n| n.contains("Memory cards aren't restored here")));
}

#[test]
fn a_game_page_says_which_card_has_its_saves() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1)), ("Mcd002.ps2", &made_card(8, true, &[SYSTEM]))]);
    let status = |w: &mut World, id: GameId| {
        w.st.saves.page_view = None;
        w.st.look_for_page(id);
        settle(&mut w.st);
        w.st.save_status(id).unwrap()
    };
    let line = |w: &mut World, id| status(w, id).line(crate::model::now_unix());
    assert_eq!(
        line(&mut w, 1),
        "Its saves are on PCSX2 memory card 1, shared with 1 other game. The card is backed up as a whole (not backed \
         up yet)."
    );
    play(&mut w, 1);
    listed(&mut w);
    assert!(line(&mut w, 2).contains("last backup"));
    let SaveStatus::OnCard(OnCard::Some(v, _)) = status(&mut w, 3) else { panic!() };
    assert_eq!(v.iter().map(|c| c.id).collect::<Vec<_>>(), [cards(&w)[0]], "it has no number: any may have them");
    // A card kept as a folder.
    std::fs::remove_file(w.home.join(CARDS).join("Mcd001.ps2")).unwrap();
    folder_card(&w.home.join(CARDS).join("Mcd001.ps2"), "q1", "r1");
    looked(&mut w);
    assert!(line(&mut w, 1).starts_with("Its saves are on PCSX2 memory card 1, shared with 1 other game."));
}

#[test]
fn a_card_kept_as_a_folder_is_backed_up_when_a_game_on_it_was_played() {
    let mut w = setup(&[]);
    let dir = w.home.join(CARDS).join("Mcd001.ps2");
    folder_card(&dir, "q1", "r1");
    looked(&mut w);
    let id = cards(&w)[0];
    assert_eq!(w.st.card_games(id, true).unwrap(), "Quest, Racer");
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id), [Kind::AfterPlay]);
    // Only a save's own file changed, so the card's folder looks as it did.
    put(&dir.join("BASLUS-12345QUEST/save"), b"q2");
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id).len(), 2);
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id).len(), 2, "nothing changed");
    // Wiped: its backups stay the newest.
    std::fs::remove_dir_all(dir.join("BASLUS-12345QUEST")).unwrap();
    std::fs::remove_dir_all(dir.join("BESLES-54321RACER")).unwrap();
    play(&mut w, 1);
    assert_eq!(kinds(&mut w, id).len(), 2);
}

/// The same card in another install of PCSX2: its backups are found by the player's pick, and only a card with
/// the same file name is offered, never a game.
#[test]
fn backups_of_a_card_from_another_install() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let old = cards(&w)[0];
    play(&mut w, 1);
    listed(&mut w);
    for n in ["Mcd001.ps2", "Mcd002.ps2"] {
        put(&w.home.join(FLATPAK).join(n), &card_of(4, 4));
    }
    std::fs::rename(w.home.join(".config/PCSX2"), w.home.join("old")).unwrap();
    installed(&mut w, InstallKind::Flatpak { app_id: "net.pcsx2.PCSX2".into() });
    let ids = cards(&w);
    assert!(ids.len() == 2 && !ids.contains(&old) && ids.iter().all(|id| is_card_id(*id)));
    let e = w.st.backed_up_games().remove(0);
    assert!(e.id.is_none() && card::is_key(&e.key));
    assert!(ids.iter().all(|id| w.st.backups_of(*id).is_empty()), "not by their name");
    assert_eq!(w.st.give_targets(&e.key), [ids[0]]);
    let said = w.st.given_note(ids[0], &e.latest().unwrap().path).unwrap();
    assert!(said.contains("name, ~/.config/PCSX2/memcards/Mcd001.ps2. It goes onto ~/.var/app/"), "{said}");
    assert!(!not_here(&e, true).contains("make a card"));
    let said = not_here(&e, false);
    assert!(said.contains("make a card called Mcd001.ps2 that is a file, not a folder"), "{said}");
    w.st.restore_to(ids[0], e.latest().unwrap().path.clone());
    settle(&mut w.st);
    assert!(std::fs::read(w.home.join(FLATPAK).join("Mcd001.ps2")).unwrap() == card_of(1, 1));
    assert_eq!(kinds(&mut w, ids[0]), [Kind::BeforeRestore, Kind::AfterPlay]);
}

#[test]
fn a_card_missed_while_the_folder_was_away_isnt_forgotten_before_it_is_looked_for() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    w.st.missed([id].into_iter());
    w.st.saves.cards = Default::default();
    w.st.saves.timer.at = Some(std::time::Instant::now());
    w.st.saves_timer();
    settle(&mut w.st);
    let path = w.home.join("bin/pcsx2-qt");
    installed(&mut w, InstallKind::Binary { path });
    w.st.saves.timer.at = Some(std::time::Instant::now());
    w.st.saves_timer();
    settle(&mut w.st);
    assert_eq!(kinds(&mut w, id), [Kind::Timed]);
}

/// Cards count apart from games, and only those that have a backup.
#[test]
fn games_and_cards_are_counted_apart() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1)), ("Mcd002.ps2", &card_of(2, 1))]);
    listed(&mut w);
    let line = |w: &World| {
        assert_eq!(w.st.games_and_cards().1.len(), 2);
        w.st.backed_up_count()
    };
    assert_eq!(line(&w), "0 games");
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    assert_eq!(line(&w), "1 memory card");
    assert_eq!(count_line(2, 1), "2 games and 1 memory card");
    let failed = Outcome::Failed("disk".into());
    let all = [(1, "Quest".to_string(), failed.clone()), (id, "PCSX2 memory card 1".to_string(), failed.clone())];
    let said = summary(&[&failed, &failed], 0, 0, 2, &last_all(&all, |_| false));
    assert!(said.contains("1 game and 1 memory card couldn't be backed up."), "{said}");
}

/// Which games are in `backup` and how those on the card are to them.
fn choices(w: &World, id: GameId, backup: &Path) -> Vec<(String, Now)> {
    w.st.card_question(id, backup, 0, None).of.iter().map(|g| (g.name.clone(), g.now)).collect()
}

#[test]
fn one_game_goes_back_and_the_others_stay_as_they_are() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &card_of(5, 9));
    w.st.count_newer(id, &b);
    let q = w.st.card_question(id, &b, 0, None);
    assert!(q.head == WHAT && q.pick.is_none() && q.text.starts_with("Looking at"), "{}", q.text);
    question(&mut w, id, &b);
    assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Changed), ("Racer".into(), Now::Changed)]);
    // Nothing is picked for the player, and what is said goes by the pick.
    assert!(w.st.card_question(id, &b, 0, None).pick.is_none());
    let none = Pick::Game("Four".into());
    assert!(w.st.card_question(id, &b, 0, Some(&none)).pick.is_none(), "it isn't in the backup");
    let whole = w.st.card_question(id, &b, 0, Some(&Pick::Whole));
    assert!(whole.pick == Some(Pick::Whole) && whole.text.contains("with every game on it"), "{}", whole.text);
    let quest = Pick::Game("Quest".into());
    let q = w.st.card_question(id, &b, 0, Some(&quest));
    assert!(q.text.starts_with("Only Quest goes back") && q.text.contains("backed up first"), "{}", q.text);
    assert!(q.pick.as_ref() == Some(&quest) && !q.text.contains("Racer"));
    w.st.restore_part(id, b.clone(), &none);
    assert!(w.st.saves.restoring.is_none());
    w.st.restore_part(id, b.clone(), &quest);
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert_eq!(
        said,
        "Saves restored for Quest. Every other game on PCSX2 memory card 1 is as it was. The card as it was is kept as \
         a \"Before a restore\" backup."
    );
    // Something still had the old card open: what it wrote is beside the new one, and that is said.
    let kept = crate::saves::restore::Restored { kept: vec![file.clone()], ..Default::default() };
    let said = w.st.one_game_line(id, "Quest", &kept).unwrap();
    assert!(said.contains("Every other game") && said.contains("beside it as \".before-restore\""), "{said}");
    // On the card now: Quest as in the backup, Racer as it was.
    question(&mut w, id, &b);
    assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Same), ("Racer".into(), Now::Changed)]);
    let all = kinds(&mut w, id);
    assert!(all.len() == 2 && all.contains(&Kind::BeforeRestore), "{all:?}");
    // Once more: there is nothing to do.
    w.st.restore_part(id, b, &quest);
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert!(said.contains("Quest's saves on PCSX2 memory card 1 are the same"), "{said}");
}

/// DuckStation's and Dolphin's cards ask the same, by the games' own names.
#[test]
fn one_game_goes_back_on_the_other_emulators_cards_too() {
    use crate::saves::emu::{gccard, ps1card};
    let ps1 = |quest: u8, racer: u8| {
        ps1card::put::tests::made(&[("BASLUS-12345QUEST", &[1, 2], quest), ("BESLES-54321RACER", &[4], racer)])
    };
    let gc = |quest: u8, racer: u8| {
        gccard::put::tests::made(&[("GTSE01", "quest", &[5, 6][..], quest), ("GOTP52", "racer", &[9], racer)])
    };
    type CardOf<'a> = &'a dyn Fn(u8, u8) -> Vec<u8>;
    let both: [(&str, &str, &str, CardOf); 2] = [
        ("duckstation", "sony_playstation", ".local/share/duckstation/memcards/shared_card_1.mcd", &ps1),
        ("dolphin", "nintendo_gamecube", ".local/share/dolphin-emu/GC/MemoryCardA.USA.raw", &gc),
    ];
    for (def, platform, at, of) in both {
        let mut w = setup(&[]);
        for (g, serial) in w.st.library.games.iter_mut().zip(["GTSE01", "GOTP52"]) {
            let e = g.emu.as_mut().unwrap();
            e.platform = platform.into();
            if def == "dolphin" {
                e.serial = Some(serial.into());
            }
        }
        put(&w.home.join(".config/dolphin-emu/Dolphin.ini"), b"[Core]\nSlotA = 1\n");
        let file = w.home.join(at);
        put(&file, &of(1, 1));
        let emu = crate::emulation::detect::Emulator {
            id: def.into(),
            def: def.into(),
            name: def.into(),
            ..pcsx2(InstallKind::Binary { path: w.home.join("bin").join(def) }, "")
        };
        let reg = Registry { emulators: vec![emu], config: Default::default(), home: w.home.clone() };
        w.st.saves.cards.emulators = Some(Arc::new(reg));
        looked(&mut w);
        let id = cards(&w)[0];
        w.st.back_up_game_saves(id);
        listed(&mut w);
        let b = w.st.backups_of(id).remove(0).path;
        put(&file, &of(5, 9));
        question(&mut w, id, &b);
        assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Changed), ("Racer".into(), Now::Changed)], "{def}");
        let quest = Pick::Game("Quest".into());
        let q = w.st.card_question(id, &b, 0, Some(&quest));
        assert!(q.text.starts_with("Only Quest goes back") && q.pick.as_ref() == Some(&quest), "{def}: {}", q.text);
        w.st.restore_part(id, b.clone(), &quest);
        settle(&mut w.st);
        let said = w.st.saves.restored.clone().unwrap().1.unwrap();
        assert!(said.starts_with("Saves restored for Quest. Every other game on "), "{def}: {said}");
        question(&mut w, id, &b);
        assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Same), ("Racer".into(), Now::Changed)], "{def}");
        assert!(kinds(&mut w, id).contains(&Kind::BeforeRestore));
    }
}

/// A game with several saves goes back with all the backup has; one made since stays, and the question says so.
#[test]
fn a_save_made_since_stays_on_the_card() {
    const SLOT: &[File] = &[("save", 1, 1)];
    let of = |saves: &[&'static str]| {
        let saves: Vec<_> = saves.iter().map(|s| (*s, SLOT)).chain([SYSTEM]).collect();
        made_card(8, true, &saves)
    };
    let mut w = setup(&[("Mcd001.ps2", &of(&["BASLUS-12345SLOT1", "BASLUS-12345SLOT2", "BASLUS-77777GONE"]))]);
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &of(&["BASLUS-12345SLOT1", "BASLUS-12345SLOT3"]));
    question(&mut w, id, &b);
    assert_eq!(choices(&w, id, &b), [("BASLUS-77777GONE".into(), Now::Gone), ("Quest".into(), Now::Changed)]);
    let text = |w: &World, name: &str| w.st.card_question(id, &b, 0, Some(&Pick::Game(name.into()))).text;
    assert!(text(&w, "Quest").contains("A save of Quest on the card isn't in this backup. It stays."));
    let gone = text(&w, "BASLUS-77777GONE");
    assert!(gone.contains("They come back.") && !gone.contains("It stays"), "{gone}");
    w.st.restore_part(id, b.clone(), &Pick::Game("Quest".into()));
    settle(&mut w.st);
    assert!(w.st.saves.restored.as_ref().unwrap().1.is_ok());
    let crate::saves::emu::ps2card::Card::Saves(Some(on)) = crate::saves::emu::ps2card::read_file(&file).unwrap()
    else {
        panic!()
    };
    let mut on: Vec<&str> = on.iter().map(|s| s.folder.as_str()).collect();
    on.sort();
    assert_eq!(on, ["BADATA-SYSTEM", "BASLUS-12345SLOT1", "BASLUS-12345SLOT2", "BASLUS-12345SLOT3"]);
}

/// The same game sold in two countries is two games with saves of their own, whatever they are called.
#[test]
fn two_versions_of_a_game_go_back_one_by_one() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let mut games = std::mem::take(&mut w.st.library.games);
    games[1].name = "Quest".into();
    w.st.library = crate::library::Library::new(games);
    looked(&mut w);
    let id = cards(&w)[0];
    assert_eq!(w.st.card_games(id, true).unwrap(), "Quest (Europe), Quest (USA)");
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    put(&file, &card_of(5, 9));
    question(&mut w, id, &b);
    let (usa, europe) = ("Quest (USA)".to_string(), "Quest (Europe)".to_string());
    assert_eq!(choices(&w, id, &b), [(europe.clone(), Now::Changed), (usa.clone(), Now::Changed)]);
    let pick = Pick::Game(usa.clone());
    let text = w.st.card_question(id, &b, 0, Some(&pick)).text;
    assert!(text.starts_with("Only Quest (USA) goes back"), "{text}");
    w.st.restore_part(id, b.clone(), &pick);
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert!(said.starts_with("Saves restored for Quest (USA)."), "{said}");
    question(&mut w, id, &b);
    assert_eq!(choices(&w, id, &b), [(europe, Now::Changed), (usa, Now::Same)]);
}

/// One of them came on the card since the backup: it is told apart too, and would be gone with the whole card.
#[test]
fn a_second_version_of_a_game_since_the_backup() {
    let one = made_card(8, true, &[SYSTEM, ("BASLUS-12345QUEST", &[("save", 10, 1)])]);
    let mut w = setup(&[("Mcd001.ps2", &one)]);
    let mut games = std::mem::take(&mut w.st.library.games);
    games[1].name = "Quest".into();
    w.st.library = crate::library::Library::new(games);
    looked(&mut w);
    let id = cards(&w)[0];
    assert_eq!(w.st.card_games(id, true).unwrap(), "Quest");
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    put(&w.home.join(CARDS).join("Mcd001.ps2"), &card_of(1, 1));
    let said = question(&mut w, id, &b);
    assert!(said.contains("will be gone from the card: Quest (Europe)."), "{said}");
    assert_eq!(choices(&w, id, &b), [("Quest (USA)".into(), Now::Same)]);
}

#[test]
fn games_of_one_name_are_told_apart() {
    let name = |of: &[&str], titles: &[(&str, &str)]| {
        let titles = titles.iter().map(|(s, n)| (s.to_string(), n.to_string())).collect();
        let names = names_of(of.iter().copied(), &titles, &crate::saves::emu::pcsx2::CARDS);
        of.iter().map(|f| names.get(*f).cloned().unwrap_or_default()).collect::<Vec<_>>()
    };
    let (us, us2, eu, jp) = ("BASLUS-12345A", "BASCUS-97777A", "BESLES-54321A", "BISLPM-65432A");
    let titles = &[("SLUS12345", "Quest"), ("SCUS97777", "Quest"), ("SLES54321", "Quest"), ("SLPM65432", "Quest")];
    // Alone, or with more saves of its own, it is just called that.
    assert_eq!(name(&[us, "BASLUS-12345B", "BADATA-SYSTEM"], titles), ["Quest", "Quest", ""]);
    assert_eq!(name(&[us, eu, jp], titles), ["Quest (USA)", "Quest (Europe)", "Quest (Japan)"]);
    // Two from one country, or one that is called so already: by their numbers.
    assert_eq!(name(&[us, us2, eu], titles), ["Quest (SLUS-12345)", "Quest (SCUS-97777)", "Quest (Europe)"]);
    let titles = &[("SLUS12345", "Quest"), ("SCUS97777", "Quest (USA)"), ("SLES54321", "Quest")];
    assert_eq!(name(&[us, us2, eu], titles), ["Quest (SLUS-12345)", "Quest (USA)", "Quest (Europe)"]);
}

/// With nothing on the card here to keep, or nothing known of it, only the whole card is offered.
#[test]
fn a_blank_or_damaged_card_takes_only_the_whole_card() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    play(&mut w, 1);
    let b = w.st.backups_of(id).remove(0).path;
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    let mut damaged = card_of(1, 1);
    damaged[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    for now in [vec![0xff; 8_650_752], damaged] {
        put(&file, &now);
        w.st.saves.newer = None;
        question(&mut w, id, &b);
        let q = w.st.card_question(id, &b, 0, None);
        assert!(q.of.is_empty() && q.pick == Some(Pick::Whole), "{}", q.text);
        assert_eq!(q.head, super::cards::ASK);
    }
}

/// A card kept as a folder, with one backup, and the place of the card.
fn folder_backup() -> (World, GameId, PathBuf, PathBuf) {
    let mut w = setup(&[]);
    let dir = w.home.join(CARDS).join("Mcd001.ps2");
    folder_card(&dir, "q1", "r1");
    looked(&mut w);
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    (w, id, b, dir)
}

#[test]
fn a_folder_cards_question_is_as_a_files() {
    let (mut w, id, b, dir) = folder_backup();
    let said = question(&mut w, id, &b);
    assert!(said.contains("Nothing on the card has changed") && !said.contains("half written"), "{said}");
    put(&dir.join("BASLUS-12345QUEST/save"), b"q2");
    std::fs::remove_dir_all(dir.join("BESLES-54321RACER")).unwrap();
    w.st.saves.newer = None;
    save_on(&dir, "BASLUS-77777NEW", &[("save", "n")]);
    let said = question(&mut w, id, &b);
    assert!(said.contains("goes back too: Quest.") && said.contains("come back: Racer."), "{said}");
    assert!(said.contains("gone from the card: BASLUS-77777NEW."), "{said}");
    assert_eq!(w.st.newer_note(id, &b), None, "it doesn't stay beside the restored ones");
    assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Changed), ("Racer".into(), Now::Gone)]);
    w.st.restore_part(id, b.clone(), &Pick::Game("Racer".into()));
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert!(said.starts_with("Saves restored for Racer. Every other game"), "{said}");
    question(&mut w, id, &b);
    assert_eq!(choices(&w, id, &b), [("Quest".into(), Now::Changed), ("Racer".into(), Now::Same)]);
    w.st.restore_part(id, b, &Pick::Whole);
    settle(&mut w.st);
    let said = w.st.saves.restored.clone().unwrap().1.unwrap();
    assert!(said.contains("restore it to put them back.") && !said.contains("added stay"), "{said}");
    assert_eq!(std::fs::read(dir.join("BASLUS-12345QUEST/save")).unwrap(), b"q1");
    assert!(!dir.join("BASLUS-77777NEW").exists());
}

/// A backup made of a card that was only half written says so, for the whole card and for the game.
#[test]
fn a_half_written_folder_card_is_told() {
    let mut w = setup(&[]);
    let dir = w.home.join(CARDS).join("Mcd001.ps2");
    folder_card(&dir, "q1", "r1");
    put(&dir.join("BASLUS-12345QUEST/_pcsx2_index"), b"$ROOT: {timeCr");
    looked(&mut w);
    let id = cards(&w)[0];
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let b = w.st.backups_of(id).remove(0).path;
    let said = question(&mut w, id, &b);
    assert!(said.contains("look only half written: Quest."), "{said}");
    let of = |w: &World, name: &str| w.st.card_question(id, &b, 0, Some(&Pick::Game(name.into()))).text;
    assert!(of(&w, "Quest").contains("look only half written") && !of(&w, "Racer").contains("half written"));
    // Games would see an empty card.
    put(&dir.join("_pcsx2_superblock"), b"");
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let bad = w.st.backups_of(id).into_iter().map(|b| b.path).find(|p| *p != b).unwrap();
    let said = question(&mut w, id, &bad);
    assert!(said.contains("This backup looks damaged"), "{said}");
    // The card here is such a one: one game more on it would be of no use.
    let q = w.st.card_question(id, &bad, 0, None);
    assert!(q.of.is_empty() && q.pick == Some(Pick::Whole));
}

/// Games see a card without its first block, or with a broken one, as empty. The question goes by the one the card
/// would have then.
#[test]
fn a_folder_card_without_its_first_block() {
    let (mut w, id, whole, dir) = folder_backup();
    let block = dir.join("_pcsx2_superblock");
    let good = std::fs::read(&block).unwrap();
    // The saves are the same, but the card is broken: the restore puts that right.
    put(&block, b"");
    let said = question(&mut w, id, &whole);
    assert!(said.contains("This puts that right.") && !said.contains("Nothing on the card"), "{said}");
    // A backup of a card without one says what games would see …
    std::fs::remove_file(&block).unwrap();
    w.st.back_up_game_saves(id);
    listed(&mut w);
    let without = w.st.backups_of(id).into_iter().map(|b| b.path).find(|p| *p != whole).unwrap();
    w.st.saves.newer = None;
    assert!(question(&mut w, id, &without).contains("This backup looks damaged"));
    // … unless the card here has a good one, which stays.
    put(&block, &good);
    w.st.saves.newer = None;
    let said = question(&mut w, id, &without);
    assert!(!said.contains("looks damaged") && said.contains("Nothing on the card has changed"), "{said}");
}

#[test]
fn what_to_do_without_a_folder_card() {
    let (w, ..) = folder_backup();
    let e = w.st.backed_up_games().remove(0);
    let said = not_here(&e, false);
    assert!(said.contains("make a card called Mcd001.ps2 that is a folder in PCSX2"), "{said}");
}

#[test]
fn a_backup_of_a_card_kept_the_other_way_cant_be_restored() {
    let (mut w, id, b, dir) = folder_backup();
    std::fs::remove_dir_all(&dir).unwrap();
    put(&dir, &card_of(1, 1));
    w.st.count_newer(id, &b);
    question(&mut w, id, &b);
    for pick in [None, Some(&Pick::Whole), Some(&Pick::Game("Quest".into()))] {
        let q = w.st.card_question(id, &b, 0, pick);
        assert!(q.of.is_empty() && q.pick.is_none(), "{}", q.text);
        assert!(q.text.contains("kept as a folder, and the card here is a file"), "{}", q.text);
        assert!(q.text.contains("move or rename Mcd001.ps2"), "{}", q.text);
    }
    w.st.restore_part(id, b, &Pick::Whole);
    settle(&mut w.st);
    assert!(w.st.saves.restored.clone().unwrap().1.is_err());
    assert!(std::fs::read(&dir).unwrap() == card_of(1, 1));
}

/// The whole card in each of its backups, newest first, by the saves of games on it.
fn on_each(w: &mut World, id: GameId) -> Vec<Vec<String>> {
    listed(w);
    let key = w.st.card_items().find(|g| g.id == id).map(|g| w.st.config.save_backups.key(g)).unwrap();
    let on = |b: &crate::saves::store::Backup| {
        let saves = card::saved::of_backup(&b.path, &key).unwrap().0.saves;
        saves.into_iter().map(|s| s.folder).filter(|f| f != "BADATA-SYSTEM").collect()
    };
    w.st.backups_of(id).iter().map(on).collect()
}

/// A full card, then a new one of the same size in its place: with only so many backups kept, those of the full card
/// go, but never the last one with a game's saves.
#[test]
fn a_new_card_doesnt_push_out_the_last_backup_of_a_games_saves() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    w.st.config.save_backups.set_keep_rule(Keep::Last(2));
    let id = cards(&w)[0];
    let file = w.home.join(CARDS).join("Mcd001.ps2");
    play(&mut w, 1);
    // Racer was deleted on the card then …
    let quest = [("save", 10, 2)];
    put(&file, &made_card(8, true, &[SYSTEM, ("BASLUS-12345QUEST", &quest)]));
    play(&mut w, 1);
    // … and the card is a new one since, with another game's saves.
    for day in 1..=4 {
        put(&file, &made_card(8, true, &[SYSTEM, ("BASLUS-77777NEW", &[("save", 10, day)])]));
        play(&mut w, 1);
    }
    let (new, quest, racer) = ("BASLUS-77777NEW", "BASLUS-12345QUEST", "BESLES-54321RACER");
    let all: Vec<Vec<&str>> = vec![vec![new], vec![new], vec![quest], vec![quest, racer]];
    assert_eq!(on_each(&mut w, id), all);
    // One that has all of them again stands for those before it.
    let day = [("save", 10, 9)];
    put(&file, &made_card(8, true, &[SYSTEM, (new, &day), (quest, &day), (racer, &day)]));
    for _ in 0..2 {
        play(&mut w, 1);
    }
    assert_eq!(on_each(&mut w, id).len(), 2);
}

/// The question before a card's backup is removed names every game on it, and those with no other backup.
#[test]
fn removing_a_cards_backup_names_the_games_on_it() {
    let mut w = setup(&[("Mcd001.ps2", &card_of(1, 1))]);
    let id = cards(&w)[0];
    play(&mut w, 1);
    let quest = [("save", 10, 2)];
    put(&w.home.join(CARDS).join("Mcd001.ps2"), &made_card(8, true, &[SYSTEM, ("BASLUS-12345QUEST", &quest)]));
    play(&mut w, 1);
    listed(&mut w);
    let says = |w: &mut World, path: &Path| {
        w.st.ask_remove(path);
        for _ in 0..500 {
            w.st.poll_saves();
            if let Some(q) = w.st.remove_question().filter(|q| q.ready) {
                return q.text;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("not ready: {:?}", w.st.remove_question());
    };
    let all = w.st.backups_of(id);
    assert_eq!(all.len(), 2);
    let text = says(&mut w, &all[1].path);
    assert!(text.contains("with the saves of: Quest, Racer."), "{text}");
    assert!(text.contains("No other backup of this card has the saves of: Racer."), "{text}");
    let text = says(&mut w, &all[0].path);
    assert!(text.contains("with the saves of: Quest.") && !text.contains("No other backup"), "{text}");
}
