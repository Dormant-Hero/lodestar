use super::super::by_itself::tests::{QUEST, news, stands};
use super::super::saves::Which;
use super::super::saves::tests::{GAMES, Two, id, pc, read, save, went};
use super::*;
use crate::config::OneGameAtATime;
use crate::db::sharing::SavesWith;

/// Two PCs with the switch on, and games that end as soon as they start.
fn two() -> Two {
    let mut t = Two::new(GAMES, GAMES);
    t.by_itself();
    for st in [&mut t.desk, &mut t.lap] {
        can_start(st);
    }
    t
}

fn can_start(st: &mut AppState) {
    // (What a first play changes reads the library anew, without these.)
    st.config.auto_playing = false;
    for g in st.library.games.iter().map(|g| g.id).collect::<Vec<_>>() {
        st.library.update(g, |g| g.launch = Some(program("true", &[])));
    }
}

fn program(name: &str, args: &[&str]) -> LaunchSpec {
    let args = args.iter().map(|a| a.to_string()).collect();
    LaunchSpec::Command { program: name.into(), args, cwd: None, env: vec![] }
}

/// How often `game` was started, which counts as over right after.
fn starts(st: &mut AppState, game: &str) -> u32 {
    let g = id(st, game);
    st.launcher.pretend_ended(g);
    st.library.get(g).unwrap().play_count as u32
}

fn play(st: &mut AppState, game: &str) {
    let g = id(st, game);
    st.launch(g);
}

fn asked(st: &AppState) -> Option<(String, Vec<String>)> {
    let q = st.before_play_question().filter(|q| !q.busy)?;
    Some((q.title, q.answers.into_iter().map(|a| a.0).collect()))
}

fn has(st: &AppState) -> Option<String> {
    read(st, "quest", "slot.sav")
}

/// The desktop's saves `text`, which the laptop doesn't hear of from a play.
fn on_desk(t: &Two, text: &str) {
    save(&t.desk, "quest", "slot.sav", text);
}

fn wait_for_question(t: &mut Two) -> (String, Vec<String>) {
    assert!(t.until(|t| asked(&t.lap).is_some()));
    asked(&t.lap).unwrap()
}

#[test]
fn newer_saves_are_got_first_when_the_player_says_so() {
    let mut t = two();
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    assert_eq!(starts(&mut t.lap, QUEST), 0);
    let (title, answers) = wait_for_question(&mut t);
    assert_eq!(title, "Desktop has saves of Made-up Quest");
    assert_eq!(answers, ["Get them and play", "Play without them"]);
    t.lap.answer_before_play(&Answer::Get);
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap)), (0, None));
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("one")));
    // The same on both: it starts, and nothing is asked.
    play(&mut t.lap, QUEST);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!(starts(&mut t.lap, QUEST), 2);
    // Newer than what both had.
    on_desk(&t, "two");
    play(&mut t.lap, QUEST);
    assert_eq!(wait_for_question(&mut t).0, "Desktop has newer saves of Made-up Quest");
    t.lap.answer_before_play(&Answer::Cancel);
    t.for_a_while(Duration::from_millis(300));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (2, Some("one")), "not started");
    // Without them, and those aren't asked about again; others are.
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!(starts(&mut t.lap, QUEST), 3);
    play(&mut t.lap, QUEST);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (4, Some("one")));
    on_desk(&t, "three");
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
}

#[test]
fn with_always_they_are_got_without_a_question() {
    let mut t = two();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("one")));
    // Both changed: always asked, and the answer is what the game starts with.
    on_desk(&t, "there");
    save(&t.lap, "quest", "slot.sav", "here");
    play(&mut t.lap, QUEST);
    let (title, answers) = wait_for_question(&mut t);
    assert_eq!(title, "Made-up Quest was played on both PCs");
    assert_eq!(answers, ["Use Desktop's", "Keep this PC's", "Play, decide later"]);
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("here")));
    t.lap.answer_before_play(&Answer::Whose(Answered::Later));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (2, Some("here")));
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    t.lap.answer_before_play(&Answer::Whose(Answered::Theirs));
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (3, Some("there")));
    on_desk(&t, "there 2");
    save(&t.lap, "quest", "slot.sav", "here 2");
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    t.lap.answer_before_play(&Answer::Whose(Answered::Ours));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (4, Some("here 2")));
}

/// Switched off, a start is what it always was: made at once, with nothing sent.
#[test]
fn switched_off_a_start_takes_no_time_and_sends_nothing() {
    let mut t = Two::new(GAMES, GAMES);
    can_start(&mut t.lap);
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    assert_eq!(starts(&mut t.lap, QUEST), 1, "by the time Play returns");
    assert!(t.lap.sharing.before_play.start.is_none() && t.lap.sharing.before_play.late.is_empty());
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        t.lap.poll_sharing();
        assert!(t.desk.sharing.service.as_ref().unwrap().next_question().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The other PC doesn't answer: the game starts after a second, and what is said later is told.
#[test]
fn a_slow_pc_holds_nothing_up() {
    let mut t = two();
    on_desk(&t, "one");
    let begun = Instant::now();
    play(&mut t.lap, QUEST);
    while t.lap.sharing.before_play.start.is_some() {
        assert!(begun.elapsed() < Duration::from_secs(3));
        t.lap.poll_saves();
        t.lap.poll_sharing();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(begun.elapsed() >= MOST);
    let quest = id(&t.lap, QUEST);
    assert_eq!(t.lap.library.get(quest).unwrap().play_count, 1);
    let late = "Desktop has newer saves of Made-up Quest. You are playing with this PC's.";
    assert!(t.until(|t| t.lap.toasts.iter().any(|n| n.text == late)));
    assert!(t.until(|t| news(&t.lap) == [quest]));
    assert_eq!(has(&t.lap), None);
}

/// It told of newer saves and is off now.
#[test]
fn a_pc_that_is_off_and_has_newer_saves_is_named() {
    let mut t = two();
    on_desk(&t, "one");
    t.played(QUEST);
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    assert!(t.until(|t| t.lap.sharing.status().unwrap().pcs.values().all(|p| !p.connected)));
    t.for_a_while(Duration::from_millis(100));
    // (Another game: nothing is known of it.)
    play(&mut t.lap, "Racer");
    assert_eq!(starts(&mut t.lap, "Racer"), 1);
    play(&mut t.lap, QUEST);
    t.lap.poll_sharing();
    let (title, answers) = asked(&t.lap).unwrap();
    assert_eq!(title, "Desktop has newer saves of Made-up Quest");
    assert_eq!(answers, ["Play anyway", "Not now"]);
    t.lap.answer_before_play(&Answer::Cancel);
    assert_eq!(starts(&mut t.lap, QUEST), 0);
    play(&mut t.lap, QUEST);
    t.lap.poll_sharing();
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!(starts(&mut t.lap, QUEST), 1);
    // Said once.
    play(&mut t.lap, QUEST);
    assert_eq!(starts(&mut t.lap, QUEST), 2);
}

/// It told of newer saves, and they don't go by themselves there now, or not at all: that is said, not that it is away.
#[test]
fn a_pc_that_doesnt_share_by_itself_any_more_isnt_called_away() {
    type Off = fn(&mut AppState);
    let by_hand: Off = |st| {
        st.share_saves(pc(st).id, SavesWith::Ask);
    };
    let not_at_all: Off = |st| {
        st.share_saves(pc(st).id, SavesWith::Off);
    };
    let by_hand_said = "Saves don't go \"By themselves\" on Desktop. You can still get them on the game's page.";
    let not_at_all_said = "Desktop doesn't share saves now. Look there in Settings, Share between PCs.";
    for (off, said) in [(by_hand, by_hand_said), (not_at_all, not_at_all_said)] {
        let mut t = two();
        let quest = id(&t.lap, QUEST);
        on_desk(&t, "one");
        t.played(QUEST);
        assert!(t.until(|t| news(&t.lap) == [quest]));
        off(&mut t.desk);
        // Heard with the answer now, and known from before.
        for known in [false, true] {
            if known {
                save(&t.lap, "racer", "slot.sav", "one");
                let racer = id(&t.lap, "Racer");
                t.lap.saves_after_play(racer);
                assert!(t.until(|t| t.lap.by_itself_trouble(&pc(&t.lap)).is_some()));
            }
            play(&mut t.lap, QUEST);
            let (title, answers) = wait_for_question(&mut t);
            assert_eq!(title, "Desktop has newer saves of Made-up Quest");
            assert_eq!(answers, ["Play anyway", "Not now"]);
            assert_eq!(t.lap.before_play_question().unwrap().lines, [said]);
            t.lap.answer_before_play(&Answer::Cancel);
        }
        assert_eq!(starts(&mut t.lap, QUEST), 0);
    }
}

/// Saved there a moment ago: that is said, as what can be got now may be only a part.
#[test]
fn a_game_that_is_still_saving_there_is_told_of() {
    let mut t = two();
    on_desk(&t, "one");
    std::fs::write(t.desk.paths.home.join(".local/share/quest/slot.sav"), "half").unwrap();
    play(&mut t.lap, QUEST);
    let (title, answers) = wait_for_question(&mut t);
    assert_eq!(
        (title.as_str(), &answers[..]),
        ("Made-up Quest saved on Desktop just now", &["Play anyway".into(), "Not now".into()][..])
    );
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap)), (1, None));
}

/// "Play now" at any moment starts it with what is here, whole, and nothing is replaced after.
#[test]
fn play_now_goes_on_without_them() {
    let mut t = two();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    for (n, wait) in [0, 1, 3, 10, 30, 60, 100, 200].into_iter().enumerate() {
        let (there, here) = (format!("there {n}"), has(&t.lap));
        on_desk(&t, &there);
        play(&mut t.lap, QUEST);
        t.for_a_while(Duration::from_millis(wait));
        t.lap.answer_before_play(&Answer::Play);
        // (Being put in their place just then: it starts right after.)
        assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
        let quest = id(&t.lap, QUEST);
        assert_eq!(t.lap.library.get(quest).unwrap().play_count as usize, n + 1);
        let at_start = has(&t.lap);
        assert!(at_start == here || at_start.as_deref() == Some(&there), "{at_start:?}");
        t.for_a_while(Duration::from_millis(300));
        assert_eq!(has(&t.lap), at_start, "nothing comes while it runs");
        t.lap.launcher.pretend_ended(quest);
        let came = t.until(|t| has(&t.lap).as_deref() == Some(&there));
        assert!(came, "{n}, it does after: {}\n{}", stands(&t.lap), stands(&t.desk));
        t.settle();
    }
}

/// Not wanted any more while they are being put in their place: they are, and the game doesn't start.
#[test]
fn cancel_counts_while_the_saves_are_put_in_their_place() {
    let mut t = two();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    ready_here(&mut t);
    assert!(t.lap.sharing.exchanges.swap_begins());
    assert_eq!(t.lap.sharing.exchanges.taking_for(quest), Some(from));
    // (Only that one: there is nothing to go on without.)
    t.lap.answer_before_play(&Answer::Play);
    assert!(t.lap.before_play_question().is_some_and(|q| q.busy && q.first() == Answer::Cancel));
    t.lap.answer_before_play(&Answer::Cancel);
    assert_eq!(t.lap.before_play_question(), None);
    t.settle();
    t.for_a_while(Duration::from_millis(200));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (0, Some("one")));
}

/// They came whole, and are only put in their place once the desktop says that its own are the same: it doesn't.
fn ready_here(t: &mut Two) {
    let quest = id(&t.lap, QUEST);
    assert!(t.until(|t| t.lap.sharing.exchanges.now_taking() == Some(quest)));
}

/// Go on for so long with a desktop that went to sleep.
fn desk_sleeps(t: &mut Two, long: Duration) {
    let begun = Instant::now();
    while begun.elapsed() < long {
        t.lap.poll_saves();
        t.lap.poll_sharing();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The other PC goes to sleep when they are all here: "Play now" starts the game at once, with what is here.
#[test]
fn a_pc_that_falls_asleep_at_the_end_holds_nothing_up() {
    let mut t = two();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    ready_here(&mut t);
    desk_sleeps(&mut t, Duration::from_millis(300));
    let q = t.lap.before_play_question().unwrap();
    assert!(q.busy && q.title.starts_with("Getting the saves") && q.answers == [("Play now".into(), Answer::Play)]);
    t.lap.answer_before_play(&Answer::Play);
    let quest = id(&t.lap, QUEST);
    assert_eq!(t.lap.library.get(quest).unwrap().play_count, 1);
    // It wakes, and says yes.
    t.for_a_while(Duration::from_millis(500));
    assert_eq!(has(&t.lap), None, "nothing comes while it runs");
    t.lap.launcher.pretend_ended(quest);
    assert!(t.until(|t| has(&t.lap).as_deref() == Some("one")), "{}", stands(&t.lap));
}

/// Play while saves that came by themselves wait for that word: the start waits too, instead of being refused.
#[test]
fn play_waits_for_saves_that_are_nearly_in_their_place() {
    let mut t = two();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    let pair = Pair { pc: from, here: quest, there: id(&t.desk, QUEST), one: false, by: By::News, again: 0 };
    t.lap.sharing.exchanges.add(Todo::Get(pair));
    ready_here(&mut t);
    play(&mut t.lap, QUEST);
    desk_sleeps(&mut t, Duration::from_millis(50));
    assert!(t.lap.before_play_question().is_some_and(|q| q.busy && q.first() == Answer::Cancel));
    assert_eq!(starts(&mut t.lap, QUEST), 0);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("one")));
}

/// Putting them in their place hangs, and the start went ahead: it doesn't wait for them once more, and they stay away.
#[test]
fn a_start_that_went_ahead_doesnt_wait_for_its_saves_again() {
    let mut t = two();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    let pair = Pair { pc: from, here: quest, there: id(&t.desk, QUEST), one: false, by: By::News, again: 0 };
    t.lap.sharing.exchanges.add(Todo::Get(pair));
    ready_here(&mut t);
    assert!(t.lap.sharing.exchanges.swap_begins());
    play(&mut t.lap, QUEST);
    assert_eq!(starts(&mut t.lap, QUEST), 0);
    assert!(t.lap.goes_ahead_of_saves(quest));
    play(&mut t.lap, QUEST);
    assert_eq!(starts(&mut t.lap, QUEST), 1);
    assert!(t.until(|t| t.lap.sharing.exchanges.now_taking().is_none()));
    assert_eq!(has(&t.lap), None);
}

/// The same with saves that the player clicked for, and the switch off: the game starts, and they stay away.
#[test]
fn a_start_ends_a_click_that_waits_for_the_other_pc() {
    let mut t = Two::new(GAMES, GAMES);
    can_start(&mut t.lap);
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    on_desk(&t, "one");
    t.lap.get_saves(from, Which::Game(quest));
    ready_here(&mut t);
    play(&mut t.lap, QUEST);
    assert_eq!(t.lap.library.get(quest).unwrap().play_count, 1);
    t.for_a_while(Duration::from_millis(500));
    assert_eq!(has(&t.lap), None);
    assert_eq!(went(&t.lap), [(QUEST.to_string(), Went::Not("Close it on this PC first.".into()))]);
}

/// Play on another game while a start waits for its saves: that start is given up, also when the new one has to wait.
#[test]
fn a_start_that_waits_replaces_the_one_before() {
    let mut t = two();
    let (from, racer) = (pc(&t.lap).id, id(&t.lap, "Racer"));
    t.lap.take_from(from, true);
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    assert!(t.lap.sharing.before_play.start.is_some());
    t.lap.saves.restoring = Some(racer);
    play(&mut t.lap, "Racer");
    assert!(t.lap.sharing.before_play.start.is_none());
    assert_eq!(t.lap.starts_after_saves(), Some(racer));
    t.lap.saves.restoring = None;
    t.settle();
    t.lap.advance_switch();
    // (It asks the other PC for newer saves first.)
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, "Racer"), starts(&mut t.lap, QUEST)), (1, 0));
}

/// They come already as Play is pressed: the start waits for them, and that PC isn't said to be away.
#[test]
fn a_start_waits_for_saves_that_are_on_their_way() {
    let mut t = two();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.take_from(from, true);
    for (n, by) in [By::News, By::Click].into_iter().enumerate() {
        let text = format!("there {n}");
        on_desk(&t, &text);
        let pair = Pair { pc: from, here: quest, there: id(&t.desk, QUEST), one: false, by, again: 0 };
        t.lap.sharing.exchanges.add(Todo::Get(pair));
        assert!(t.until(|t| t.lap.sharing.exchanges.sent_by(from) == Some(quest)));
        play(&mut t.lap, QUEST);
        t.lap.poll_sharing();
        assert!(t.lap.before_play_question().is_some_and(|q| q.busy && q.title.starts_with("Getting the saves")));
        assert_eq!(starts(&mut t.lap, QUEST) as usize, n);
        assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
        assert_eq!((starts(&mut t.lap, QUEST) as usize, has(&t.lap)), (n + 1, Some(text)));
        t.settle();
    }
}

/// That PC is sending another game's saves and can't answer in time. It told of this game's: they are offered.
#[test]
fn a_pc_that_sends_another_games_saves_isnt_away() {
    let mut t = two();
    let (from, quest, racer) = (pc(&t.lap).id, id(&t.lap, QUEST), id(&t.lap, "Racer"));
    on_desk(&t, "one");
    save(&t.desk, "racer", "slot.sav", "one");
    t.played(QUEST);
    assert!(t.until(|t| news(&t.lap) == [quest]));
    t.lap.get_saves(from, Which::Game(racer));
    assert!(t.until(|t| t.lap.sharing.exchanges.sent_by(from) == Some(racer)));
    play(&mut t.lap, QUEST);
    t.lap.poll_sharing();
    let (title, answers) = asked(&t.lap).unwrap();
    assert_eq!(title, "Desktop has saves of Made-up Quest");
    assert_eq!(answers, ["Get them and play", "Play without them"]);
    t.lap.answer_before_play(&Answer::Get);
    assert_eq!(t.lap.before_play_question().unwrap().lines, ["Those of Racer come first."]);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("one")));
    t.settle();
    assert_eq!(read(&t.lap, "racer", "slot.sav").as_deref(), Some("one"));
}

/// Whose saves to use is asked before the start, and they are got anew by a click meanwhile: the start goes on.
#[test]
fn a_question_that_is_asked_anew_keeps_the_start() {
    let mut t = two();
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, QUEST));
    t.lap.take_from(from, true);
    on_desk(&t, "there");
    save(&t.lap, "quest", "slot.sav", "here");
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    let q = t.lap.before_play_question().unwrap();
    assert!(!q.recommends() && q.first() == Answer::Whose(Answered::Later), "nothing is chosen by a second press");
    // (The same on both by now.)
    save(&t.lap, "quest", "slot.sav", "there");
    t.lap.get_saves(from, Which::Game(quest));
    assert!(t.lap.before_play_question().is_some_and(|q| q.busy));
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!(starts(&mut t.lap, QUEST), 1);
}

/// It is asked whose saves to use, and that PC sends another game's: the question stays.
#[test]
fn an_offer_of_another_game_keeps_the_question() {
    let mut t = two();
    let from = pc(&t.lap);
    t.lap.take_from(from.id, true);
    on_desk(&t, "there");
    save(&t.lap, "quest", "slot.sav", "here");
    save(&t.desk, "racer", "slot.sav", "one");
    play(&mut t.lap, QUEST);
    let asks = wait_for_question(&mut t);
    let racer = id(&t.desk, "Racer");
    t.desk.send_saves(pc(&t.desk).id, Some(racer));
    assert!(t.until(|t| read(&t.lap, "racer", "slot.sav").is_some()));
    t.settle();
    assert_eq!(asked(&t.lap), Some(asks.clone()));
    // Its own: it is asked anew.
    t.lap.get_saves(from.id, Which::Offered(vec![id(&t.desk, QUEST)]));
    assert!(t.lap.before_play_question().is_some_and(|q| q.busy));
    assert_eq!(wait_for_question(&mut t), asks);
    t.lap.answer_before_play(&Answer::Whose(Answered::Theirs));
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("there")));
}

/// Asked anew, and that PC doesn't even say which games it has: the start hears of it.
#[test]
fn a_list_that_doesnt_come_ends_the_wait() {
    let mut t = two();
    let from = pc(&t.lap).id;
    t.lap.take_from(from, true);
    on_desk(&t, "there");
    save(&t.lap, "quest", "slot.sav", "here");
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    // (It is still connected, as far as this one knows.)
    t.lap.get_saves(from, Which::Offered(vec![]));
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    assert!(t.lap.before_play_question().is_some_and(|q| q.busy));
    assert_eq!(wait_for_question(&mut t).0, "Couldn't get the saves from Desktop");
    assert_eq!(t.lap.before_play_question().unwrap().lines, ["Desktop isn't connected any more."]);
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap).as_deref()), (1, Some("here")));
}

/// How Play was asked for is kept over the question: here a command of its own, as for Play in a window.
#[test]
fn the_way_it_was_to_start_is_kept_and_nothing_is_asked_twice() {
    let mut t = two();
    t.lap.config.launchers.one_game_at_a_time = OneGameAtATime::Ask;
    let (quest, racer) = (id(&t.lap, QUEST), id(&t.lap, "Racer"));
    on_desk(&t, "one");
    let made = |n: u32| t.lap.paths.home.join(format!("windowed {n}"));
    let made = [made(1), made(2)];
    let spec = |n: usize| Some(program("touch", &[&made[n].to_string_lossy()]));
    t.lap.start_game_as(quest, None, spec(0));
    wait_for_question(&mut t);
    t.lap.answer_before_play(&Answer::Get);
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none()));
    assert_eq!(has(&t.lap).as_deref(), Some("one"));
    assert!(t.until(|_| made[0].exists()));
    t.lap.launcher.pretend_ended(quest);
    // Another game runs by now: whether two may was looked at when Play was pressed, and isn't again.
    on_desk(&t, "two");
    t.lap.start_game_as(quest, None, spec(1));
    wait_for_question(&mut t);
    t.lap.launcher.pretend_running(racer);
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!(t.lap.switch_prompt, None);
    assert!(t.until(|_| made[1].exists()));
}

/// The connection ends while they come: said, and the game can start with what is here.
#[test]
fn a_pc_that_goes_away_while_they_come_ends_the_wait() {
    let mut t = two();
    on_desk(&t, "one");
    play(&mut t.lap, QUEST);
    wait_for_question(&mut t);
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    t.lap.answer_before_play(&Answer::Get);
    let t0 = Instant::now();
    while asked(&t.lap).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(60));
        t.for_a_while(Duration::from_millis(100));
    }
    let (title, answers) = asked(&t.lap).unwrap();
    assert_eq!(title, "Couldn't get the saves from Desktop");
    assert_eq!(answers, ["Play anyway", "Not now"]);
    t.lap.answer_before_play(&Answer::Play);
    assert_eq!((starts(&mut t.lap, QUEST), has(&t.lap)), (1, None));
}

/// Play on both PCs in the same moment: neither waits for the other.
#[test]
fn both_pcs_can_start_at_once() {
    let mut t = two();
    on_desk(&t, "one");
    save(&t.lap, "quest", "slot.sav", "one");
    play(&mut t.lap, "Racer");
    play(&mut t.desk, "Racer");
    assert!(t.until(|t| t.lap.sharing.before_play.start.is_none() && t.desk.sharing.before_play.start.is_none()));
    assert_eq!((starts(&mut t.lap, "Racer"), starts(&mut t.desk, "Racer")), (1, 1));
}
