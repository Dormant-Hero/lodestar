use super::super::saves::tests::{GAMES, Two, id, key, pc, read, save};
use super::*;
use crate::sharing::identity::Identity;
use crate::sharing_app::saves::Which;

pub(crate) const QUEST: &str = "Made-up Quest";

impl Two {
    /// The switch, on both PCs.
    pub fn by_itself(&mut self) {
        for st in [&mut self.desk, &mut self.lap] {
            let pc = pc(st).id;
            st.share_by_itself(pc, true);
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
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
    assert!(t.until(|t| news(&t.lap).is_empty()));
    assert!(t.lap.db.news(from).unwrap().is_empty());
    assert_eq!(line(&t.lap, QUEST).as_deref(), Some("In step with Desktop (today)."));
    assert_eq!(line(&t.desk, QUEST).as_deref(), Some("In step with Laptop (today)."));
    // They came from there: that PC isn't told of them, nor the desktop's own ones again.
    t.for_a_while(Duration::from_millis(500));
    assert!(due(&t.lap).is_empty() && news(&t.desk).is_empty());
    // Played without saving: no news.
    t.played(QUEST);
    assert!(t.until(|t| due(&t.desk).is_empty()));
    t.for_a_while(Duration::from_millis(300));
    assert!(news(&t.lap).is_empty());
}

/// Switched off, as it is at first: not one new message, and nothing is kept or looked at.
#[test]
fn switched_off_nothing_is_sent_or_kept() {
    let mut t = Two::new(GAMES, GAMES);
    assert!(!pc(&t.desk).by_itself && !pc(&t.lap).by_itself, "off at first");
    save(&t.desk, "quest", "slot.sav", "one");
    // (Stage by hand still works, and leaves no word to tell either.)
    let from = pc(&t.lap).id;
    t.lap.get_saves(from, Which::All);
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
    t.desk.share_by_itself(to, true);
    save(&t.desk, "quest", "slot.sav", "one");
    t.played(QUEST);
    assert!(t.until(|t| with(&t.desk).is_some_and(|w| w.refused == Some(Refused::ByHand))));
    assert_eq!(
        t.desk.by_itself_trouble(&pc(&t.desk)).as_deref(),
        Some("Turn on \"Share saves by itself\" on Laptop too.")
    );
    t.for_a_while(Duration::from_millis(300));
    assert!(t.lap.db.news(pc(&t.lap).id).unwrap().is_empty());
    assert_eq!(due(&t.desk), [QUEST]);
    // Switched on there too: it hears what waited.
    let from = pc(&t.lap).id;
    t.lap.share_by_itself(from, true);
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
    t.lap.get_saves(from, Which::All);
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
    t.lap.share_by_itself(deck, true);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    let told = |pc| t.lap.db.tells(pc).unwrap().into_iter().map(|t| (t.name, t.due)).collect::<Vec<_>>();
    assert_eq!((told(deck), told(from)), (vec![(QUEST.to_string(), true)], vec![]));
}

/// Lies and leftovers: numbers of no game, cards, and what isn't a checksum are dropped.
#[test]
fn odd_news_does_nothing() {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    let from = pc(&t.lap);
    let digest = "ab".repeat(32);
    let odd = vec![(-3, digest.clone()), (0, digest.clone()), (2, "../x".into()), (9_999, digest)];
    assert_eq!(t.lap.heard_news(&from, odd), Ok(()));
    assert!(t.until(|t| t.lap.db.news(from.id).unwrap().is_empty()));
    t.settle();
    assert!(notices(&t.lap).is_empty() && !t.lap.sharing.exchanges.reports.contains_key(&from.id));
    assert_eq!(key(&t.desk), from.key);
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
