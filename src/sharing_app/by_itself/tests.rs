use super::super::saves::tests::{GAMES, Two, id, key, pc, read, save, went};
use super::*;
use crate::sharing::identity::Identity;
use crate::sharing_app::saves::{Answered, Open};

pub(crate) const QUEST: &str = "Made-up Quest";

impl Two {
    /// The switch, on both PCs.
    pub fn by_itself(&mut self) {
        for st in [&mut self.desk, &mut self.lap] {
            let pc = pc(st).id;
            st.share_saves(pc, SavesWith::Themselves);
        }
        // (And which game is which.)
        let ready = |st: &AppState| agreed(st) && with(st).is_some_and(|w| w.pairs.is_some());
        assert!(self.until(|t| ready(&t.desk) && ready(&t.lap)));
    }

    /// The game `name` was played on the desktop.
    pub fn played(&mut self, name: &str) {
        let game = id(&self.desk, name);
        self.desk.saves_after_play(game);
    }

    /// Go on for so long.
    pub fn for_a_while(&mut self, long: Duration) {
        let t = Instant::now();
        self.until(|_| t.elapsed() > long);
    }
}

fn with(st: &AppState) -> Option<&With> {
    st.sharing.by_itself.with.get(&pc(st).id)
}

fn agreed(st: &AppState) -> bool {
    with(st).is_some_and(|w| w.agreed)
}

pub(crate) fn news(st: &AppState) -> Vec<GameId> {
    with(st).map(|w| w.news.iter().map(|a| a.here).collect()).unwrap_or_default()
}

/// What is still to be told to its PC.
fn due(st: &AppState) -> Vec<String> {
    let tells = st.db.tells(pc(st).id).unwrap();
    tells.into_iter().filter(|t| t.due).map(|t| t.name).collect()
}

fn line(st: &AppState, game: &str) -> Option<String> {
    st.by_itself_line(&pc(st), id(st, game)).map(|l| l.0)
}

/// Where everything stands, for a test that failed.
pub(crate) fn stands(st: &AppState) -> String {
    let w = with(st).map(|w| (w.connected, w.agreed, &w.news, &w.tried, &w.stuck, w.tells.values().any(|t| t.due)));
    let here = read(st, "quest", "slot.sav");
    format!("{here:?}: {}; worker busy {}, {w:?}", st.sharing.exchanges.stands(), st.saves.busy)
}

fn notices(st: &AppState) -> Vec<&str> {
    st.toasts.iter().map(|t| t.text.as_str()).collect()
}

#[test]
fn after_a_play_the_other_pc_hears_of_the_saves_and_gets_them_with_a_click() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest] && due(&t.desk).is_empty()));
    // Only said: nothing is got.
    t.for_a_while(Duration::from_millis(500));
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None);
    assert_eq!(notices(&t.lap), ["Desktop has new saves of Made-up Quest. Get them on its page."]);
    assert_eq!(line(&t.lap, QUEST).as_deref(), Some("Desktop has new saves."));
    assert_eq!(line(&t.desk, QUEST).as_deref(), Some("Laptop doesn't have this PC's newest saves yet."));
    assert_eq!((line(&t.lap, "Racer"), line(&t.desk, "Racer")), (None, None));
    let from = pc(&t.lap).id;
    let waits = t.lap.new_saves_of(&pc(&t.lap)).unwrap();
    assert_eq!(waits, (vec![id(&t.desk, QUEST)], "Desktop has new saves of Made-up Quest".into()));
    let desk = pc(&t.lap);
    t.lap.answer_new_saves(&desk, true, false);
    t.settle();
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
    assert!(t.until(|t| news(&t.lap).is_empty()));
    assert!(t.lap.db.news(from).unwrap().is_empty());
    assert_eq!(line(&t.lap, QUEST).as_deref(), Some("In step with Desktop (today)."));
    assert_eq!(line(&t.desk, QUEST).as_deref(), Some("In step with Laptop (today)."));
    assert_eq!(t.lap.new_saves_of(&pc(&t.lap)), None);
    // They came from there: that PC isn't told of them, nor the desktop's own ones again.
    t.for_a_while(Duration::from_millis(500));
    assert!(due(&t.lap).is_empty() && news(&t.desk).is_empty());
    // Played without saving: no news.
    t.played(QUEST);
    assert!(t.until(|t| due(&t.desk).is_empty()));
    t.for_a_while(Duration::from_millis(300));
    assert!(news(&t.lap).is_empty());
}

#[test]
fn with_always_the_saves_come_without_a_click_once_nothing_is_played() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    save(&t.desk, "quest", "slot.sav", "one");
    let racer = id(&t.lap, "Racer");
    t.lap.launcher.pretend_running(racer);
    t.played(QUEST);
    assert!(t.until(|t| !news(&t.lap).is_empty()));
    t.for_a_while(Duration::from_millis(500));
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None, "a game runs");
    t.lap.launcher.pretend_ended(racer);
    assert!(t.until(|t| read(&t.lap, "quest", "slot.sav").as_deref() == Some("one")));
    t.settle();
    assert!(t.until(|t| news(&t.lap).is_empty()));
    assert_eq!(notices(&t.lap), ["Made-up Quest: got the saves from Desktop."]);
    // On and on, both ways.
    let to = pc(&t.desk).id;
    t.desk.take_from(to, true);
    save(&t.lap, "quest", "slot.sav", "two");
    let quest = id(&t.lap, QUEST);
    t.lap.saves_after_play(quest);
    assert!(t.until(|t| read(&t.desk, "quest", "slot.sav").as_deref() == Some("two")));
    t.settle();
    let quest = id(&t.desk, QUEST);
    assert_eq!(t.desk.backups_of(quest).iter().filter(|b| b.may_go).count(), 1, "what was there is kept");
}

/// The same while a game runs that was started from a desktop shortcut, however long.
#[test]
fn saves_that_come_by_themselves_wait_for_a_game_from_a_shortcut() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    save(&t.desk, "quest", "slot.sav", "one");
    let dir = t.lap.paths.data_dir.join("save-backups");
    let game = crate::saves::turn::playing(&dir, Duration::ZERO, || {}).unwrap();
    t.played(QUEST);
    assert!(t.until(|t| !news(&t.lap).is_empty()));
    t.for_a_while(TRIES[0] * 2);
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None);
    assert!(notices(&t.lap).is_empty(), "nothing went wrong");
    assert!(with(&t.lap).unwrap().tried.values().all(|(tries, _)| *tries == 0), "it is no try");
    drop(game);
    let game = crate::saves::turn::going_ahead(&dir).unwrap();
    assert!(crate::saves::turn::a_game_plays(&dir));
    drop(game);
    assert!(t.until(|t| read(&t.lap, "quest", "slot.sav").as_deref() == Some("one")));
    t.settle();
}

/// "Always" is no answer for when both PCs were played on.
#[test]
fn both_played_it_asks_once_and_replaces_nothing() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    save(&t.desk, "quest", "slot.sav", "there");
    save(&t.lap, "quest", "slot.sav", "here");
    t.played(QUEST);
    assert!(t.until(|t| !t.lap.sharing.exchanges.open.is_empty()));
    t.settle();
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("here"));
    assert!(matches!(t.lap.sharing.exchanges.open[..], [Open::Whose { .. }]));
    let asked = "Made-up Quest: whose saves to use? Your answer is needed on its page.";
    assert_eq!(notices(&t.lap), [asked]);
    // Later: it rests, also after a new start of Lodestar.
    let quest = id(&t.lap, QUEST);
    t.lap.answer_saves(from, quest, &Answered::Later);
    t.lap.sharing.by_itself.clear();
    assert!(t.until(|t| news(&t.lap) == [quest]));
    t.for_a_while(Duration::from_millis(500));
    assert!(t.lap.sharing.exchanges.open.is_empty());
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("here"));
    // Those of here: what the desktop said is settled, and the desktop hears that these are others.
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    t.lap.answer_saves(from, quest, &Answered::Ours);
    assert!(t.until(|t| news(&t.lap).is_empty()));
    let there = id(&t.desk, QUEST);
    assert!(t.until(|t| news(&t.desk) == [there]));
}

/// Played on there while the question about the saves of before is open: the answer isn't for those.
#[test]
fn still_newer_saves_arent_forgotten_with_an_answer_about_older_ones() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    save(&t.desk, "quest", "slot.sav", "there");
    save(&t.lap, "quest", "slot.sav", "here");
    t.played(QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    let digest = |t: &Two| t.lap.db.news(from).unwrap()[0].digest.clone();
    let before = digest(&t);
    save(&t.desk, "quest", "slot.sav", "there, further on");
    t.played(QUEST);
    assert!(t.until(|t| digest(t) != before));
    t.lap.answer_saves(from, quest, &Answered::Ours);
    t.for_a_while(Duration::from_millis(300));
    assert_eq!(news(&t.lap), [quest]);
    // Asked about those too: now it is over.
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    t.lap.answer_saves(from, quest, &Answered::Ours);
    assert!(t.until(|t| news(&t.lap).is_empty()));
}

/// Switched off, as it is at first: not one new message, and nothing is kept or looked at.
#[test]
fn switched_off_nothing_is_sent_or_kept() {
    let mut t = Two::new(GAMES, GAMES);
    assert!([&t.desk, &t.lap].iter().all(|st| pc(st).saves != SavesWith::Themselves), "not at first");
    save(&t.desk, "quest", "slot.sav", "one");
    // (Stage by hand still works, and leaves no word to tell either.)
    let from = pc(&t.lap).id;
    t.lap.get_saves(from, Which::Offered(vec![]));
    t.settle();
    save(&t.desk, "quest", "slot.sav", "two");
    t.played(QUEST);
    // The laptop answers nothing by itself: whatever is asked of it stays.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        t.desk.poll_saves();
        t.desk.poll_sharing();
        assert!(t.lap.sharing.service.as_ref().unwrap().next_question().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    for st in [&t.desk, &t.lap] {
        assert!(st.sharing.by_itself.with.is_empty());
        assert!(st.db.tells(pc(st).id).unwrap().is_empty() && st.db.news(pc(st).id).unwrap().is_empty());
        assert_eq!(line(st, QUEST), None);
    }
}

/// On here and off there: asked once for each connection, and said.
#[test]
fn a_pc_where_it_is_off_is_left_alone() {
    let mut t = Two::new(GAMES, GAMES);
    let to = pc(&t.desk).id;
    t.desk.share_saves(to, SavesWith::Themselves);
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    assert!(t.until(|t| with(&t.desk).is_some_and(|w| w.refused == Some(Refused::ByHand))));
    assert_eq!(
        t.desk.by_itself_trouble(&pc(&t.desk)).as_deref(),
        Some("Choose \"By themselves\" for saves on Laptop too.")
    );
    t.for_a_while(Duration::from_millis(300));
    assert!(t.lap.db.news(pc(&t.lap).id).unwrap().is_empty());
    assert_eq!(due(&t.desk), [QUEST]);
    // Switched on there too: it hears what waited.
    let from = pc(&t.lap).id;
    t.lap.share_saves(from, SavesWith::Themselves);
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    assert_eq!(t.desk.by_itself_trouble(&pc(&t.desk)), None);
}

/// The other PC was off, and Lodestar was closed here right after the play.
#[test]
fn what_is_to_be_told_waits_for_the_other_pc_and_outlives_quit() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    t.lap.config.sharing.enabled = false;
    t.lap.sharing_switched();
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    t.desk.sharing.by_itself.clear();
    t.for_a_while(Duration::from_millis(300));
    assert_eq!(due(&t.desk), [QUEST]);
    t.lap.config.sharing.enabled = true;
    t.lap.sharing_switched();
    t.connect();
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest] && due(&t.desk).is_empty()));
}

/// Written a moment ago: they are told of later. While the game runs too.
#[test]
fn saves_that_are_still_written_are_told_of_later() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.desk, "quest", "slot.sav", "one");
    let file = t.desk.paths.home.join(".local/share/quest/slot.sav");
    std::fs::write(&file, "half").unwrap();
    t.played(QUEST);
    assert!(t.until(|t| with(&t.desk).is_some_and(|w| w.tries > 0 && w.next.is_some())));
    assert!(news(&t.lap).is_empty());
    assert_eq!(due(&t.desk), [QUEST]);
    save(&t.desk, "quest", "slot.sav", "whole");
    let to = pc(&t.desk).id;
    t.desk.sharing.by_itself.with.get_mut(&to).unwrap().next = Some(Instant::now());
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
}

/// Started from somewhere else than Lodestar: found when the PCs connect.
#[test]
fn saves_that_changed_without_a_play_from_here_are_told_of() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "one");
    let from = pc(&t.lap).id;
    t.lap.get_saves(from, Which::Offered(vec![]));
    t.settle();
    save(&t.desk, "quest", "slot.sav", "two");
    // (Never on both: that isn't told of without a play.)
    save(&t.desk, "racer", "slot.sav", "one");
    t.by_itself();
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    t.for_a_while(Duration::from_millis(300));
    assert_eq!(news(&t.lap), [quest]);
}

/// A third PC hears of what came from the second.
#[test]
fn a_third_pc_is_told_of_saves_that_came_from_another() {
    let mut t = Two::new(GAMES, GAMES);
    let third = Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    t.lap.db.add_paired_pc(&third, "Deck", "", now_unix()).unwrap();
    t.lap.sharing_switched();
    t.connect_first();
    let deck = t.lap.db.paired_pcs().unwrap().into_iter().find(|p| p.key == third).unwrap().id;
    t.lap.share_saves(deck, SavesWith::Themselves);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    let told = |pc| t.lap.db.tells(pc).unwrap().into_iter().map(|t| (t.name, t.due)).collect::<Vec<_>>();
    assert_eq!((told(deck), told(from)), (vec![(QUEST.to_string(), true)], vec![]));
}

/// Those that wait to be got aren't, once the player wants to be asked or switched it off.
#[test]
fn what_waits_isnt_got_once_it_is_switched_off() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.desk, "quest", "slot.sav", "one");
    save(&t.desk, "racer", "slot.sav", "one");
    let from = pc(&t.lap).id;
    let pairs = [QUEST, "Racer"].map(|g| (id(&t.lap, g), id(&t.desk, g)));
    let offs: [fn(&mut AppState, i64); 3] = [
        |st, pc| st.ask_before_taking(pc),
        |st, pc| {
            st.share_saves(pc, SavesWith::Ask);
        },
        |st, pc| {
            st.share_saves(pc, SavesWith::Off);
        },
    ];
    for off in offs {
        t.lap.share_saves(from, SavesWith::Themselves);
        t.lap.take_from(from, true);
        // (They wait while a game runs.)
        t.lap.launcher.pretend_running(pairs[1].0);
        for (here, there) in pairs {
            let pair = Pair { pc: from, here, there, one: false, by: By::News, again: 0 };
            t.lap.sharing.exchanges.add(Todo::Get(pair));
        }
        t.for_a_while(Duration::from_millis(100));
        assert!(pairs.iter().all(|p| t.lap.sharing.exchanges.has(from, p.0)));
        off(&mut t.lap, from);
        t.lap.poll_sharing();
        assert!(!pairs.iter().any(|p| t.lap.sharing.exchanges.has(from, p.0)));
        t.lap.launcher.pretend_ended(pairs[1].0);
        t.for_a_while(Duration::from_millis(300));
        assert_eq!((read(&t.lap, "quest", "slot.sav"), read(&t.lap, "racer", "slot.sav")), (None, None));
    }
}

/// Which saves are here, before a start on another PC: only between PCs where it is on.
#[test]
fn a_pc_says_which_saves_it_has_where_it_is_on() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, there) = (pc(&t.lap).id, id(&t.desk, QUEST));
    let ask = |t: &mut Two, known: Option<&str>| {
        let said = t.lap.asker(from).unwrap().newer(there, known.map(str::to_string));
        let got = std::cell::RefCell::new(None);
        assert!(t.until(|_| {
            *got.borrow_mut() = said.try_recv().ok();
            got.borrow().is_some()
        }));
        got.into_inner().unwrap()
    };
    assert_eq!(ask(&mut t, None), Err(Not::No(No::ByHand)));
    t.by_itself();
    let one = ask(&mut t, None).unwrap().unwrap().digest;
    assert_eq!(ask(&mut t, Some(&one)), Ok(None));
    save(&t.desk, "quest", "slot.sav", "two");
    assert_ne!(ask(&mut t, Some(&one)).unwrap().unwrap().digest, one);
}

/// Lies and leftovers: numbers of no game, cards, and what isn't a checksum are dropped.
#[test]
fn odd_news_does_nothing() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let from = pc(&t.lap);
    t.lap.take_from(from.id, true);
    let digest = "ab".repeat(32);
    let odd = vec![(-3, digest.clone()), (0, digest.clone()), (2, "../x".into()), (9_999, digest)];
    assert_eq!(t.lap.heard_news(&from, odd), Ok(()));
    assert!(t.until(|t| t.lap.db.news(from.id).unwrap().is_empty()));
    t.settle();
    // However much it says, there is an end to what is kept.
    let many = |from: i64| (from..from + HEAR_MOST as i64).map(|n| (n, "cd".repeat(32))).collect::<Vec<_>>();
    t.lap.sharing.by_itself.with.get_mut(&from.id).unwrap().pairs = None;
    assert_eq!(t.lap.heard_news(&from, many(10_000)), Ok(()));
    assert_eq!(t.lap.heard_news(&from, many(10_000 + HEAR_MOST as i64)), Ok(()));
    assert_eq!(t.lap.db.news(from.id).unwrap().len(), HEAR_MOST);
    assert!(!t.lap.keep_found(from.id, 1, "../x"));
    assert!(notices(&t.lap).is_empty() && !t.lap.sharing.exchanges.reports.contains_key(&from.id));
    assert_eq!(key(&t.desk), from.key);
}

/// A click isn't kept out by what waits until the game here ends: it is answered at once.
#[test]
fn a_click_goes_before_what_waits() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest, racer) = (pc(&t.lap).id, id(&t.lap, QUEST), id(&t.lap, "Racer"));
    t.lap.take_from(from, true);
    let there = id(&t.desk, QUEST);
    let pair = Pair { pc: from, here: quest, there, one: false, by: By::News, again: 0 };
    t.lap.sharing.exchanges.add(Todo::Get(pair));
    t.lap.launcher.pretend_running(racer);
    t.for_a_while(Duration::from_millis(300));
    assert!(t.lap.sharing.exchanges.has(from, quest) && !t.lap.sharing.exchanges.busy(from));
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None);
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    let said = went(&t.lap);
    assert!(matches!(&said[..], [(_, Went::Not(why))] if why.starts_with("Close the game")), "{said:?}");
    t.lap.launcher.pretend_ended(racer);
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    assert_eq!(went(&t.lap), [(QUEST.to_string(), Went::Got)]);
    assert!(!t.lap.sharing.exchanges.has(from, quest));
}

/// "Not now" counts for a day, "Always" at once and from then on.
#[test]
fn new_saves_are_put_off_or_always_got() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    let desk = pc(&t.lap);
    t.lap.answer_new_saves(&desk, false, false);
    assert_eq!((t.lap.new_saves_of(&desk), news(&t.lap)), (None, vec![quest]));
    save(&t.desk, "racer", "slot.sav", "one");
    t.played("Racer");
    assert!(t.until(|t| news(&t.lap).len() == 2));
    assert_eq!(t.lap.new_saves_of(&desk).unwrap().1, "Desktop has new saves of Racer");
    t.lap.answer_new_saves(&desk, true, true);
    assert!(t.until(|t| read(&t.lap, "racer", "slot.sav").as_deref() == Some("one")));
    t.settle();
    assert!(pc(&t.lap).takes);
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None, "put off a moment ago");
}

/// Never switched on by itself, and offered only to those who need it.
#[test]
fn lodestar_is_kept_running_by_a_click() {
    let mut t = Two::new(GAMES, GAMES);
    t.desk.fake_tray(true);
    assert_eq!(t.desk.could_keep_running(), None);
    t.by_itself();
    assert_eq!(t.desk.could_keep_running(), Some(KEEP_NOTE));
    assert_eq!((t.desk.config.when_closing, t.desk.autostart()), (None, autostart::State::Off));
    t.desk.keep_running();
    assert_eq!(t.desk.config.when_closing, Some(WhenClosing::TrayAlways));
    assert_eq!((t.desk.autostart(), t.desk.could_keep_running()), (autostart::State::On(OpenIn::Tray), None));
}

/// Played again while the other PC is being told: that isn't forgotten.
#[test]
fn a_play_while_it_is_told_counts_too() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let to = pc(&t.desk).id;
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    // (Up to the message, with nobody answering.)
    let telling = |st: &AppState| with(st).is_some_and(|w| w.telling.as_ref().is_some_and(|t| !t.0.is_empty()));
    let t0 = Instant::now();
    while !telling(&t.desk) {
        assert!(t0.elapsed() < Duration::from_secs(20));
        t.desk.poll_saves();
        t.desk.poll_sharing();
    }
    save(&t.desk, "quest", "slot.sav", "two");
    t.played(QUEST);
    assert!(t.until(|t| due(&t.desk).is_empty() && !t.lap.db.news(pc(&t.lap).id).unwrap().is_empty()));
    let there = with(&t.desk).unwrap().tells.values().next().unwrap().clone();
    assert!(!there.seen.unwrap().differs(), "told of the second");
    assert_eq!(to, pc(&t.desk).id);
}

/// What was in the saves of the quest in each of its backups.
fn kept(st: &AppState) -> HashSet<String> {
    let read = |path: &std::path::Path| {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let name = zip.file_names().filter_map(|n| Some(n.ok()?.into_owned())).find(|n| n.ends_with("slot.sav"))?;
        std::io::read_to_string(zip.by_name(&name).unwrap()).ok()
    };
    // (As they are in the folder now.)
    let all = crate::saves::store::list_all(&st.config.save_backups.folder(&st.paths), &Default::default());
    all.iter().flatten().filter_map(|b| read(&b.path)).collect()
}

/// Played here and there, cut off, closed and answered at random: whatever is replaced was backed up first, and once
/// all is quiet both PCs have the same. `ROUNDS`: how many (more by hand).
#[test]
fn whatever_happens_no_progress_is_lost() {
    let rounds = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(25);
    let seed = std::env::var("SEED").ok().and_then(|r| r.parse().ok()).unwrap_or(20_261_228_u64);
    let mut dice = seed;
    let mut roll = move |of: u64| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        dice % of
    };
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    for st in [&mut t.desk, &mut t.lap] {
        let pc = pc(st).id;
        st.take_from(pc, true);
        // (No backups after a play: each waits five seconds, and only the copies made on the way are looked for.)
        st.config.save_backups.set_when(crate::saves::rules::When::ByHand);
    }
    let now = |st: &AppState| read(st, "quest", "slot.sav");
    let mut had = [None, None];
    /// Nothing was replaced that isn't in a backup.
    fn check(t: &Two, had: &mut [Option<String>; 2], what: &str) {
        for (st, had) in [&t.desk, &t.lap].into_iter().zip(had) {
            let now = read(st, "quest", "slot.sav");
            if let Some(before) = had.as_ref().filter(|_| *had != now) {
                assert!(kept(st).contains(before), "{what}: {before} is gone, {now:?} is there");
            }
            *had = now;
        }
    }
    for n in 0..rounds {
        let what = format!("seed {seed}, round {n}");
        let on_desk = roll(2) == 0;
        // A play goes on from what is there.
        let st = if on_desk { &mut t.desk } else { &mut t.lap };
        let text = format!("{} {n}", now(st).unwrap_or_default());
        save(st, "quest", "slot.sav", &text);
        had[usize::from(!on_desk)] = Some(text);
        let quest = id(st, QUEST);
        st.saves_after_play(quest);
        t.for_a_while(Duration::from_millis(roll(400)));
        check(&t, &mut had, &what);
        let st = if roll(2) == 0 { &mut t.desk } else { &mut t.lap };
        match roll(5) {
            // Lodestar closes and opens.
            0 => {
                st.config.sharing.enabled = false;
                st.sharing_switched();
                st.config.sharing.enabled = true;
                st.sharing_switched();
            }
            // Its network goes for a while.
            1 => {
                st.config.sharing.enabled = false;
                st.sharing_switched();
                t.for_a_while(Duration::from_millis(roll(300)));
                for st in [&mut t.desk, &mut t.lap] {
                    if !st.config.sharing.enabled {
                        st.config.sharing.enabled = true;
                        st.sharing_switched();
                    }
                }
            }
            _ => {}
        }
        t.for_a_while(Duration::from_millis(roll(400)));
        check(&t, &mut had, &what);
        for st in [&mut t.desk, &mut t.lap] {
            let open = st.sharing.exchanges.open.iter().map(|o| (o.pc(), o.game())).next();
            let answer = [Answered::Theirs, Answered::Ours, Answered::Later][roll(3) as usize].clone();
            if let Some((pc, game)) = open {
                st.answer_saves(pc, game, &answer);
            }
        }
    }
    // One last play, once both are connected, and the desktop's word counts.
    t.connect();
    let what = format!("seed {seed}, the end");
    let same = |t: &Two| read(&t.desk, "quest", "slot.sav") == read(&t.lap, "quest", "slot.sav");
    let t0 = Instant::now();
    while !same(&t) {
        if t0.elapsed() > Duration::from_secs(60) {
            panic!("{what}\ndesktop {}\nlaptop {}\n{:?}", stands(&t.desk), stands(&t.lap), notices(&t.lap));
        }
        let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
        t.lap.get_saves(from, Which::Game(quest));
        t.for_a_while(Duration::from_millis(500));
        t.lap.answer_saves(from, quest, &Answered::Theirs);
        t.for_a_while(Duration::from_millis(500));
        check(&t, &mut had, &what);
    }
}
