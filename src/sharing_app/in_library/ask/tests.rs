use super::super::super::games::tests::{QUEST, rom_here};
use super::super::super::saves::tests::{GAMES, Two, pc};
use super::*;
use crate::db::sharing::SavesWith;
use crate::edit_app::NewGame;
use crate::model::Source;

/// The desktop lets the laptop copy a game, which is in the laptop's library.
pub(in crate::sharing_app) fn two() -> (Two, GameId) {
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    rom_here(&mut t.lap, "Another", "sony_playstation", &["psx/another.chd"]);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    assert!(t.until(|t| entry(&t.lap).is_some()));
    let id = entry(&t.lap).unwrap();
    (t, id)
}

fn entry(st: &AppState) -> Option<GameId> {
    st.library.games.iter().find(|g| g.source == Source::Paired && g.name == QUEST).map(|g| g.id)
}

/// The button is pressed, and the other PC has said what the game consists of.
fn ask(t: &mut Two, id: GameId) -> Question {
    assert_eq!(t.lap.press_from_pc(id), None);
    let busy = t.lap.copy_question().unwrap();
    assert!(busy.busy.is_some() && !busy.can && busy.lines.is_empty());
    assert!(t.until(|t| t.lap.copy_question().unwrap().busy.is_none()));
    t.lap.copy_question().unwrap()
}

#[test]
fn a_game_of_the_library_is_copied_after_one_question() {
    let (mut t, id) = two();
    assert_eq!(t.lap.pc_button(id), Some(FromPc::Copy("Desktop")));
    assert!(t.lap.copy_question().is_none() && t.lap.games_coming().is_empty());
    let q = ask(&mut t, id);
    assert_eq!((q.title.as_str(), q.can, q.elsewhere), ("Copy Made-up Quest 2 from Desktop?", true, false));
    assert_eq!(q.lines.len(), 1, "{:?}", q.lines);
    assert!(q.lines[0].0.contains(" into ~/roms/psx") && !q.lines[0].1, "{:?}", q.lines);
    assert_eq!((q.saves, q.proton), (Some(true), None));
    // It goes by the choice for that PC, whether saves are backed up or not.
    t.lap.config.save_backups.enabled = false;
    assert_eq!(t.lap.copy_question().unwrap().saves, Some(true));
    let desk = pc(&t.lap).id;
    t.lap.share_saves(desk, SavesWith::Off);
    assert_eq!(t.lap.copy_question().unwrap().saves, None, "none go between the two");
    assert!(t.lap.answer_copy(true));
    assert_eq!(t.lap.pc_button(id), Some(FromPc::Busy("One moment…")));
    assert!(t.lap.copy_question().is_none());
    assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
    assert!(t.lap.paths.home.join("roms/psx/q.chd").is_file());
    assert!(!t.lap.sharing.copies.done[0].saves, "not asked, not wanted");
}

#[test]
fn no_is_an_answer_too() {
    let (mut t, id) = two();
    ask(&mut t, id);
    assert!(t.lap.answer_copy(false));
    assert!(t.lap.copy_question().is_none() && t.lap.sharing.copies.look.is_none());
    assert_eq!(t.lap.pc_button(id), Some(FromPc::Copy("Desktop")));
    assert!(t.lap.toasts.is_empty() && t.lap.sharing.copies.rows.is_empty());
}

/// A PC that is off is normal: the button says it, and nothing else does.
#[test]
fn the_button_says_when_the_other_pc_is_off() {
    let (mut t, id) = two();
    t.desk.config.sharing.enabled = false;
    t.desk.sharing_switched();
    assert!(t.until(|t| t.lap.pc_button(id) == Some(FromPc::Away("Desktop"))));
    assert_eq!((t.lap.press_from_pc(id), t.lap.copy_question()), (None, None));
    assert!(t.lap.toasts.is_empty());
}

#[test]
fn a_copy_is_paused_and_goes_on_with_the_same_button() {
    let (mut t, id) = two();
    ask(&mut t, id);
    let racer = t.lap.library.games.iter().find(|g| g.name == "Racer").unwrap().id;
    t.lap.launcher.pretend_running(racer);
    assert!(t.lap.answer_copy(true));
    assert!(t.until(|t| t.lap.pc_button(id) == Some(FromPc::Coming(0))));
    assert_eq!(t.lap.games_coming(), HashMap::from([(id, 0.0)]));
    assert_eq!(t.lap.press_from_pc(id), None);
    assert_eq!(t.lap.pc_button(id), Some(FromPc::Paused(0)));
    t.lap.launcher.pretend_ended(racer);
    assert_eq!(t.lap.press_from_pc(id), None);
    assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
}

/// Never a dead end: the page of that PC has the choice of folders, for the same game.
#[test]
fn what_is_in_the_way_leads_to_the_page() {
    let (mut t, id) = two();
    let there = t.lap.paths.home.join("roms/psx/q.chd");
    let q = ask(&mut t, id);
    assert!(q.can);
    // It got there while the player was asked.
    std::fs::write(&there, "mine").unwrap();
    assert!(t.lap.answer_copy(true));
    assert!(t.until(|t| t.lap.toasts.iter().any(|m| m.error && m.text.contains("isn't copied from Desktop"))
        || matches!(t.lap.pc_button(id), Some(FromPc::Stuck { .. }))));
    assert_eq!(std::fs::read(&there).unwrap(), b"mine");
    // A question that can't be answered with yes.
    let (mut t, id) = two();
    ask(&mut t, id);
    let desk = pc(&t.lap).id;
    if let Ok(f) = &mut t.lap.sharing.copies.look.as_mut().unwrap().plans[0].found {
        f.free = Some(1);
    }
    let q = t.lap.copy_question().unwrap();
    assert!(!q.can && q.elsewhere && q.lines[0].1, "{q:?}");
    assert_eq!(t.lap.ask_on_page(), Some(desk));
    assert!(t.lap.copy_question().is_none() && t.lap.sharing.copies.look.is_some());
}

/// The next game is asked about with what the player answered last.
#[test]
fn the_answers_are_remembered() {
    let (mut t, id) = two();
    t.lap.config.save_backups.enabled = false;
    assert_eq!(ask(&mut t, id).saves, Some(true));
    t.lap.copy_with_saves(false);
    assert_eq!(t.lap.copy_question().unwrap().saves, Some(false));
    // (Not one that was only looked at.)
    t.lap.answer_copy(false);
    assert_eq!(ask(&mut t, id).saves, Some(true));
    t.lap.copy_with_saves(false);
    assert!(t.lap.answer_copy(true));
    t.lap.sharing.copies.rows.clear();
    let asking = |st: &mut AppState| {
        st.ask_to_copy(id);
        st.sharing.in_library.offers.asking.as_ref().unwrap().saves
    };
    assert!(!asking(&mut t.lap));
}

/// Only the player knows whether it is the same: that is a line of the same question, not one more.
#[test]
fn a_game_that_may_be_the_same_is_asked_about_in_one_go() {
    let (mut t, _) = two();
    let new = NewGame { name: "By hand".into(), ..Default::default() };
    let mine = t.lap.add_game(new).unwrap();
    let there = entry(&t.lap).unwrap();
    let o = t.lap.offer_of(there).unwrap();
    let offers = &mut t.lap.sharing.in_library.offers;
    offers.by_game.insert(mine, vec![Offer { game: mine, maybe: true, ..o }]);
    let mut games = t.lap.library.games.clone();
    games.iter_mut().filter(|g| g.id == mine).for_each(|g| g.installed = false);
    t.lap.library = crate::library::Library::new(games);
    let q = ask(&mut t, mine);
    assert_eq!(q.title, "Copy By hand from Desktop?");
    assert!(
        q.lines.iter().any(|(l, warns)| *warns && l.ends_with("On Desktop it is called Made-up Quest 2.")),
        "{q:?}"
    );
}

/// Its PC is switched off while the question is open: that is gone, and doesn't come up again by itself.
#[test]
fn a_question_goes_with_its_game() {
    let (mut t, id) = two();
    ask(&mut t, id);
    let desk = pc(&t.lap).id;
    let goes = |t: &Two| t.lap.removing_says(&pc(&t.lap), true).contains("only Desktop has go from your library");
    assert!(goes(&t), "said before that PC is removed");
    t.lap.show_games_of(desk, false);
    assert!(!goes(&t));
    assert!(t.lap.copy_question().is_none() && t.lap.sharing.copies.look.is_none());
    t.lap.show_games_of(desk, true);
    assert!(t.until(|t| entry(&t.lap).is_some()));
    assert!(t.lap.copy_question().is_none() && t.lap.toasts.is_empty());
}
