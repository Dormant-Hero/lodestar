use super::super::tests::{GAMES, Two, id, pc, read, save};
use super::*;
use crate::saves_app::menu::Do;

const QUEST: &str = "Made-up Quest";

/// Look from the desktop, and what the card says then.
fn look(t: &mut Two) -> CardShown {
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, QUEST));
    t.desk.look_with(to, quest);
    t.settle();
    t.desk.sync_card(to, quest)
}

fn choose(t: &mut Two, c: Choice) {
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, QUEST));
    t.desk.choose_on_card(to, quest, &c);
    t.settle();
}

fn choices(c: &CardShown) -> Vec<&str> {
    c.choices.iter().map(|c| c.0.as_str()).collect()
}

fn latest(c: &CardShown) -> Option<&str> {
    c.sides.iter().find(|s| s.latest).map(|s| s.name.as_str())
}

fn both(t: &Two) -> [Option<String>; 2] {
    [&t.desk, &t.lap].map(|st| read(st, "quest", "slot.sav"))
}

/// Nothing there yet, the same, newer on either side, played on both: what the card says, and that a look changes
/// nothing on either PC.
#[test]
fn the_card_says_who_has_the_latest_saves() {
    let mut t = Two::new(GAMES, GAMES);
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), choices(&c)), ("Neither PC has saves of it yet", vec!["Close"]));
    save(&t.desk, "quest", "slot.sav", "one");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), c.main.clone()), ("Laptop has no saves of it yet", Some(Choice::Send)));
    assert_eq!(choices(&c), ["Send to Laptop", "Not now"]);
    save(&t.lap, "quest", "slot.sav", "one");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), choices(&c), latest(&c)), ("Both have the same saves", vec!["Close"], None));
    // (That they were the same is known from now on, on both.)
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, QUEST));
    assert!(t.desk.game_note(to, quest, id(&t.lap, QUEST)).is_some());

    save(&t.lap, "quest", "slot.sav", "two");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), latest(&c)), ("Laptop has the latest saves", Some("Laptop")));
    assert_eq!((choices(&c), &c.main), (vec!["Get from Laptop", "Send to Laptop", "Not now"], &Some(Choice::Get)));
    assert_eq!(c.lines, [BACKED_UP_FIRST, "Sending would replace Laptop's newer saves."]);
    assert_eq!(both(&t), [Some("one".into()), Some("two".into())]);
    choose(&mut t, Choice::Get);
    assert_eq!(both(&t), [Some("two".into()), Some("two".into())]);

    save(&t.desk, "quest", "slot.sav", "three");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), latest(&c)), ("This PC has the latest saves", Some("This PC")));
    assert_eq!(c.main, Some(Choice::Send));
    assert_eq!(c.lines, [BACKED_UP_FIRST, "Getting would replace this PC's newer saves."]);

    save(&t.lap, "quest", "slot.sav", "four");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), latest(&c)), ("Played on both since they were last the same", None));
    assert_eq!((choices(&c), &c.main), (vec!["Use Laptop's on both", "Use this PC's on both", "Not now"], &None));
    assert_eq!(c.lines, [BACKED_UP_FIRST, LOOK_FIRST]);
    assert_eq!(both(&t), [Some("three".into()), Some("four".into())]);
    // Closed: nothing is left of it.
    t.desk.close_card(to, quest);
    assert!(t.desk.sharing.exchanges.card.is_none() && t.desk.sharing.exchanges.open.is_empty());
    let zips = std::fs::read_dir(folder(&t.desk.paths.data_dir).join("from").join(to.to_string())).unwrap();
    assert_eq!(zips.count(), 0);
}

/// Never the same before: only the dates speak, and that is said so. Neither is the main button.
#[test]
fn only_dates_make_it_seem_newer() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "here");
    save(&t.lap, "quest", "slot.sav", "there");
    let at = |st: &AppState, secs: u64| {
        let f = st.paths.home.join(".local/share/quest/slot.sav");
        let when = std::time::SystemTime::now() - Duration::from_secs(secs);
        std::fs::File::options().write(true).open(f).unwrap().set_modified(when).unwrap();
    };
    for (desk, lap, title) in [(900, 90, "Laptop's saves seem newer"), (90, 900, "This PC's saves seem newer")] {
        at(&t.desk, desk);
        at(&t.lap, lap);
        let c = look(&mut t);
        assert_eq!((c.title.as_str(), c.main.clone(), latest(&c)), (title, None, None));
    }
    // A clock was wrong: a date that is still to come says nothing.
    let f = t.lap.paths.home.join(".local/share/quest/slot.sav");
    let when = std::time::SystemTime::now() + Duration::from_secs(400 * 86400);
    std::fs::File::options().write(true).open(f).unwrap().set_modified(when).unwrap();
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), c.main.clone(), latest(&c)), ("Both PCs have saves of it", None, None));
}

/// The one click for all games shows which they are, and leaves out those the player unticks. With none left it does
/// nothing: an empty list would mean all games.
#[test]
fn a_game_can_be_left_out_of_the_one_click() {
    let mut t = Two::new(GAMES, GAMES);
    let to = pc(&t.desk).id;
    for f in ["quest", "racer", "cards"] {
        save(&t.desk, f, "slot.sav", "one");
        save(&t.lap, f, "slot.sav", "one");
    }
    let look_all = |t: &mut Two| {
        t.desk.get_saves(to, Which::LookAll);
        t.settle();
    };
    look_all(&mut t);
    for f in ["quest", "racer"] {
        save(&t.lap, f, "slot.sav", "two");
    }
    save(&t.desk, "cards", "slot.sav", "two");
    look_all(&mut t);
    let shown = |t: &Two| t.desk.clear_games(to).into_iter().map(|c| (c.name, c.get, c.picked)).collect::<Vec<_>>();
    let games = |quest, racer, cards| {
        [(QUEST, true, quest), ("Racer", true, racer), ("Cards", false, cards)].map(|(n, g, p)| (n.to_string(), g, p))
    };
    assert_eq!(shown(&t), games(true, true, true));
    let ids = [QUEST, "Racer", "Cards"].map(|n| id(&t.desk, n));
    for g in ids {
        t.desk.pick_clear(to, g, false);
    }
    assert_eq!(shown(&t), games(false, false, false));
    assert!(t.desk.sharing.exchanges.sum(to).unwrap().none_picked());
    let all =
        |t: &Two| ["quest", "racer", "cards"].map(|f| [&t.desk, &t.lap].map(|st| read(st, f, "slot.sav").unwrap()));
    let before = all(&t);
    t.desk.sync_the_clear(to);
    t.settle();
    assert_eq!((all(&t), shown(&t)), (before.clone(), games(false, false, false).to_vec()), "nothing was done");
    t.desk.pick_clear(to, ids[1], true);
    assert_eq!(t.desk.sharing.exchanges.sum(to).unwrap().does("Laptop"), "Get 1 from Laptop");
    t.desk.sync_the_clear(to);
    t.settle();
    assert_eq!(all(&t), [before[0].clone(), ["two", "two"].map(String::from), before[2].clone()]);
    assert!(t.lap.sharing.exchanges.offered.is_empty(), "nothing is sent");
}

/// What the page says of newer saves there, and the mark in the same words: also with save backups on.
#[test]
fn the_page_and_the_mark_say_why_sync_is_there() {
    for backups in [true, false] {
        let mut t = Two::new(GAMES, GAMES);
        t.desk.config.save_backups.enabled = backups;
        for st in [&t.desk, &t.lap] {
            save(st, "quest", "slot.sav", "one");
        }
        look(&mut t);
        t.by_itself();
        let (quest, there) = (id(&t.desk, QUEST), id(&t.lap, QUEST));
        let said = |t: &Two| (t.desk.newer_lines(quest), t.desk.newer_mark(quest).map(|m| m.label));
        assert_eq!(said(&t), (vec![], None));
        save(&t.lap, "quest", "slot.sav", "two");
        t.lap.saves_after_play(there);
        assert!(t.until(|t| t.desk.newer_on(quest).is_some()));
        let newer = "Newer saves on Laptop".to_string();
        assert_eq!(said(&t), (vec![newer.clone()], Some(newer)));
        // This PC's went on as well.
        save(&t.desk, "quest", "slot.sav", "three");
        t.desk.saves_after_play(quest);
        let both = "Played on both PCs".to_string();
        assert!(t.until(|t| said(t) == (vec![both.clone()], Some(both.clone()))), "{:?}", said(&t));
        // … and so it is while it asks.
        look(&mut t);
        t.desk.get_saves(pc(&t.desk).id, Which::Game(quest));
        t.settle();
        assert!(t.desk.sharing.exchanges.open.iter().any(Open::both_went_on));
        assert_eq!(said(&t).1, Some(both));
    }
}

/// The older side is chosen: it is done, after a copy, and asked on the other PC.
#[test]
fn the_older_saves_can_be_chosen_on_either_side() {
    let mut t = Two::new(GAMES, GAMES);
    for st in [&t.desk, &t.lap] {
        save(st, "quest", "slot.sav", "one");
    }
    look(&mut t);
    save(&t.desk, "quest", "slot.sav", "newer here");
    assert_eq!(look(&mut t).main, Some(Choice::Send));
    choose(&mut t, Choice::Get);
    assert_eq!(both(&t)[0].as_deref(), Some("one"));
    let backups = crate::saves::store::list_all(&t.desk.saves_ctx().folder, &Default::default());
    assert!(backups.iter().flatten().any(|b| b.other_pc && b.saves_bytes == "newer here".len() as u64));

    save(&t.lap, "quest", "slot.sav", "newer there");
    assert_eq!(look(&mut t).main, Some(Choice::Get));
    choose(&mut t, Choice::Send);
    assert_eq!(both(&t)[1].as_deref(), Some("newer there"), "it asks there first");
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.answer_offer(from, true, false);
    t.settle();
    let q = t.lap.whose_shown(from, quest).expect("they aren't newer: asked");
    assert_eq!(q.title, "Desktop has nothing newer of Made-up Quest");
    t.lap.answer_saves(from, quest, &Answered::Theirs);
    t.settle();
    assert_eq!(both(&t)[1].as_deref(), Some("one"));
}

/// All games: a sum, one click for the clear ones both ways, and the unclear one stays a question.
#[test]
fn all_games_are_summed_up_and_only_the_clear_ones_go() {
    let mut t = Two::new(GAMES, GAMES);
    let to = pc(&t.desk).id;
    let files = ["quest", "racer", "cards"];
    for f in files {
        save(&t.desk, f, "slot.sav", "one");
        save(&t.lap, f, "slot.sav", "one");
    }
    let sum = |t: &mut Two| {
        t.desk.get_saves(to, Which::LookAll);
        t.settle();
        let line = exchange_line(&t.desk, &pc(&t.desk)).unwrap().0;
        (line, t.desk.sharing.exchanges.sum(to).cloned().unwrap())
    };
    let (line, s) = sum(&mut t);
    assert_eq!((line.as_str(), s.same, s.clear()), ("Both PCs have the same saves.", 3, false));
    save(&t.lap, "quest", "slot.sav", "two");
    save(&t.desk, "racer", "slot.sav", "two");
    save(&t.desk, "cards", "slot.sav", "this");
    save(&t.lap, "cards", "slot.sav", "that");
    let (line, s) = sum(&mut t);
    assert_eq!(line, "1 newer on Laptop, 1 newer here, 1 played on both.");
    assert_eq!(s.does("Laptop"), "Get 1, send 1");
    let all = |st: &AppState| files.map(|f| read(st, f, "slot.sav").unwrap());
    assert_eq!(
        (all(&t.desk), all(&t.lap)),
        (["one", "two", "this"].map(String::from), ["two", "one", "that"].map(String::from))
    );
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    t.desk.sync_the_clear(to);
    assert!(t.until(|t| read(&t.lap, "racer", "slot.sav").as_deref() == Some("two")));
    t.settle();
    assert_eq!(
        (all(&t.desk), all(&t.lap)),
        (["two", "two", "this"].map(String::from), ["two", "two", "that"].map(String::from))
    );
    let cards = id(&t.desk, "Cards");
    assert!(t.desk.whose_shown(to, cards).is_some(), "left to the player");
}

/// In the Saves menu for each PC it is on for; it waits while a game runs or the PC is away.
#[test]
fn the_saves_menu_has_it_for_each_pc_it_is_on_for() {
    let mut t = Two::new(GAMES, GAMES);
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, QUEST));
    let entry = |st: &AppState| {
        let m = st.saves_menu(quest);
        m.groups.into_iter().flatten().find(|e| e.what == Do::Sync(to)).map(|e| (e.label, e.waits.is_some()))
    };
    assert_eq!(entry(&t.desk), Some(("Sync with Laptop…".into(), false)));
    t.desk.launcher.pretend_running(quest);
    assert_eq!(entry(&t.desk).map(|e| e.1), Some(true));
    t.desk.launcher.pretend_ended(quest);
    t.desk.share_saves(to, SavesWith::Off);
    assert_eq!(entry(&t.desk), None);
}

/// Newer ones there are known without a look when saves go by themselves: then it is the button beside the menu.
#[test]
fn newer_ones_there_make_it_the_button_beside() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.lap, "quest", "slot.sav", "one");
    let (quest, there) = (id(&t.desk, QUEST), id(&t.lap, QUEST));
    assert!(!t.desk.saves_menu(quest).wanted.is_some_and(|w| w.what == Do::Sync(pc(&t.desk).id)));
    t.lap.saves_after_play(there);
    assert!(t.until(|t| t.desk.newer_on(quest).is_some()));
    t.settle();
    // It says what it is for, and is the first of the menu.
    let menu = t.desk.saves_menu(quest);
    assert_eq!(menu.wanted.as_ref().map(|w| &w.label[..]), Some("Get saves from Laptop…"));
    assert_eq!(menu.groups[0].first(), menu.wanted.as_ref());
    // Played here too since: neither is the one to get.
    save(&t.desk, "quest", "slot.sav", "another");
    t.desk.saves_after_play(quest);
    let label = |t: &Two| t.desk.saves_menu(quest).wanted.map(|w| w.label);
    assert!(t.until(|t| label(t).as_deref() == Some("Compare with Laptop…")), "{:?}", label(&t));
}

/// Save backups are off: the mark on the game's page says how its saves stand with the other PC.
#[test]
fn without_save_backups_the_mark_is_of_the_sync() {
    let mut t = Two::new(GAMES, GAMES);
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, QUEST));
    t.desk.config.save_backups.enabled = false;
    let mark = |t: &Two| t.desk.sync_mark(quest).map(|m| (m.label, m.how));
    assert!(t.desk.marks_page() && mark(&t).is_none(), "nothing is known yet");
    for st in [&t.desk, &t.lap] {
        save(st, "quest", "slot.sav", "one");
    }
    look(&mut t);
    assert_eq!(mark(&t), Some(("Synced with Laptop".into(), Marked::Plain)));
    t.by_itself();
    assert_eq!(mark(&t), Some(("In step with Laptop".into(), Marked::InStep)));
    save(&t.lap, "quest", "slot.sav", "two");
    let there = id(&t.lap, QUEST);
    t.lap.saves_after_play(there);
    assert!(t.until(|t| t.desk.newer_on(quest).is_some()));
    assert_eq!(mark(&t), Some(("Newer saves on Laptop".into(), Marked::Wants)));
    t.desk.share_saves(to, SavesWith::Off);
    assert!(!t.desk.marks_page() && mark(&t).is_none());
}
