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
    assert!(c.lines.iter().any(|l| l.starts_with("Send to Laptop replaces its newer saves.")), "{:?}", c.lines);
    assert_eq!(both(&t), [Some("one".into()), Some("two".into())]);
    choose(&mut t, Choice::Get);
    assert_eq!(both(&t), [Some("two".into()), Some("two".into())]);

    save(&t.desk, "quest", "slot.sav", "three");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), latest(&c)), ("This PC has the latest saves", Some("This PC")));
    assert_eq!(c.main, Some(Choice::Send));
    assert!(c.lines.iter().any(|l| l.contains("replaces this PC's newer saves")), "{:?}", c.lines);

    save(&t.lap, "quest", "slot.sav", "four");
    let c = look(&mut t);
    assert_eq!((c.title.as_str(), latest(&c)), ("Played on both since they were last the same", None));
    assert_eq!((c.main, c.choices.len()), (None, 3));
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
    assert_ne!(t.desk.saves_menu(quest).wanted.map(|w| w.label).as_deref(), Some("Sync with Laptop…"));
    t.lap.saves_after_play(there);
    assert!(t.until(|t| t.desk.newer_on(quest).is_some()));
    t.settle();
    assert_eq!(t.desk.saves_menu(quest).wanted.map(|w| w.label).as_deref(), Some("Sync with Laptop…"));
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
