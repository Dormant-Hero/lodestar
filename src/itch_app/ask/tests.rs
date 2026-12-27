use super::super::tests::{game, library};
use super::*;
use crate::saves::find::InRegistry;

fn found(files: usize) -> ItchSaves {
    ItchSaves { files, bytes: 10, ..Default::default() }
}

#[test]
fn only_what_could_be_lost_is_asked_about() {
    let none = found(0);
    assert_eq!(question(47, &none), None, "tried for a moment, no saves");
    assert_eq!(question(3600, &none), Some(AskKind::Unknown));
    assert_eq!(question(3600, &ItchSaves { beside: true, ..none }), None, "they are in the game's folder");
    assert_eq!(question(9, &ItchSaves { beside: true, elsewhere: true, ..none }), Some(AskKind::Unknown));
    let registry = ItchSaves { registry: Some(InRegistry::All), ..none };
    assert_eq!((question(47, &registry), question(3600, &registry)), (None, Some(AskKind::Registry)));
    let copy = |registry| Some(AskKind::Copy { files: 2, bytes: 10, registry });
    assert_eq!(question(0, &found(2)), copy(false), "however short it was played");
    assert_eq!(question(9, &ItchSaves { registry: Some(InRegistry::Part), ..found(2) }), copy(true));
    assert_eq!(question(3600, &ItchSaves { already: true, ..found(2) }), None);
    for kind in [AskKind::Unknown, AskKind::Registry] {
        assert_eq!(kind.answers()[0].0, Answer::App, "nothing to lose is the first answer");
    }
}

/// Play up to the look at its saves: nothing has started.
fn looking(held: Option<ItchHeld>) -> (tempfile::TempDir, AppState, GameId) {
    let (t, mut st, id) = library(held);
    st.no_launch = true;
    if held.is_none() {
        assert!(!st.itch_launch_gate(id));
        assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Looking }));
    }
    (t, st, id)
}

#[test]
fn a_game_with_nothing_to_lose_starts_and_isnt_looked_at_again() {
    let (_t, mut st, id) = looking(None);
    st.itch_looked(id, found(0));
    assert_eq!(st.itch.ask, None);
    assert!(game(&st, id).edits.itch.asked);
    assert!(game(&st, id).itch_with_proton() && game(&st, id).edits.launch_via.is_none(), "still Automatic");
    assert!(st.itch_launch_gate(id));
}

/// Installed again: itch counts from nothing, but its saves are where they were.
#[test]
fn a_game_installed_again_counts_as_played() {
    let (_t, mut st, id) = library(None);
    Db::open(&st.paths.db_file()).unwrap().add_playtime(id, 36_000).unwrap();
    st.reload_library();
    st.no_launch = true;
    assert_eq!(game(&st, id).itch_game().unwrap().played_secs, 0);
    assert!(!st.itch_launch_gate(id));
    st.itch_looked(id, found(0));
    assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Unknown }));
    assert!(!game(&st, id).edits.itch.asked);
}

/// What a copy that was cut off left there isn't taken for the game's saves.
#[test]
fn a_game_whose_saves_arent_settled_doesnt_start() {
    let (_t, mut st, id) = looking(None);
    st.itch_looked(id, ItchSaves { unsettled: true, already: true, ..found(3) });
    assert_eq!((&st.itch.ask, st.itch.pass, game(&st, id).edits.itch.asked), (&None, None, false));
    assert!(!st.itch_launch_gate(id), "looked at again next time");
}

/// Play itself waits for the question, whatever starts it.
#[test]
fn play_waits_for_the_answer() {
    let (_t, mut st, id) = looking(None);
    st.itch.ask = None;
    st.launch(id);
    assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Looking }));
}

#[test]
fn every_answer_does_what_it_says() {
    let asked = || {
        let (t, mut st, id) = looking(None);
        st.itch_looked(id, found(3));
        assert!(matches!(st.itch.ask, Some(Ask { kind: AskKind::Copy { files: 3, .. }, .. })));
        (t, st, id)
    };
    let (_t, mut st, id) = asked();
    st.itch_answer(Answer::Cancel);
    assert_eq!((&st.itch.ask, game(&st, id).edits.itch.asked), (&None, false));
    assert!(!st.itch_launch_gate(id), "asked again next time");

    let (_t, mut st, id) = asked();
    st.itch_answer(Answer::App);
    assert_eq!(game(&st, id).starts_with(), "itch app");
    assert!(matches!(game(&st, id).launch, Some(LaunchSpec::Url(_))) && st.itch_launch_gate(id));

    let (_t, mut st, id) = asked();
    st.itch_answer(Answer::Proton);
    assert!(game(&st, id).edits.itch.asked && game(&st, id).itch_with_proton());

    // The copy failed: not started, and asked again.
    let (_t, mut st, id) = asked();
    st.itch.ask = Some(Ask { id, kind: AskKind::Copying });
    st.itch_answer(Answer::Cancel);
    assert!(st.itch.ask.is_some(), "it goes on to the end");
    st.itch_copied(id, Err("no room".into()));
    assert_eq!((&st.itch.ask, game(&st, id).edits.itch.asked), (&None, false));
    st.itch.ask = Some(Ask { id, kind: AskKind::Copying });
    st.itch_copied(id, Ok(3));
    assert!(game(&st, id).edits.itch.asked);
}

/// With no Proton build there any more the copy isn't begun, but the prefix is the game's from then on.
#[test]
fn a_copy_that_cant_begin_says_so() {
    let (t, mut st, id) = looking(None);
    std::fs::remove_file(t.path().join("games/valley/a.exe")).unwrap();
    st.itch_looked(id, found(3));
    st.itch_answer(Answer::Copy);
    assert_eq!((&st.itch.ask, game(&st, id).edits.itch.asked), (&None, false));
    assert_eq!(game(&st, id).edits.itch.prefix, Some(t.path().join("prefix")));
}

#[test]
fn the_program_is_asked_for_once() {
    let (t, mut st, id) = looking(Some(ItchHeld::Several));
    let all: Vec<PathBuf> = ["a.exe", "b.exe"].map(|p| t.path().join("games/valley").join(p)).into();
    assert!(!st.itch_launch_gate(id));
    assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Program(all.clone()) }));
    st.itch_answer(Answer::Program(all[1].clone()));
    assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Looking }));
    assert_eq!(game(&st, id).edits.itch.program, None, "not before it starts");
    st.itch_looked(id, found(0));
    let g = game(&st, id);
    assert_eq!((g.edits.itch.program.as_ref(), g.starts_with().as_str()), (Some(&all[1]), "Proton"));
    assert!(st.itch_launch_gate(id));
}

/// Chosen in Edit instead: Automatic is Proton then, and only the saves are left to ask about.
#[test]
fn a_program_chosen_in_edit_is_not_asked_for() {
    let (t, mut st, id) = looking(Some(ItchHeld::Several));
    let g = game(&st, id);
    assert_eq!(
        (g.starts_with().as_str(), g.starts_with_note()),
        ("Automatic (itch app)", Some(ItchHeld::Several.why()))
    );
    let mut e = g.edits.clone();
    e.itch.program = Some(t.path().join("games/valley/b.exe"));
    st.set_edits(id, e);
    st.reload_library();
    let g = game(&st, id);
    assert_eq!(g.starts_with(), "Automatic (Proton)");
    assert_ne!(g.starts_with_note(), Some(ItchHeld::Several.why()));
    assert!(g.itch_saves_by_app(), "not started with Proton yet");
    st.itch.ask = None;
    assert!(!st.itch_launch_gate(id));
    assert_eq!(st.itch.ask, Some(Ask { id, kind: AskKind::Looking }));
}

#[test]
fn a_start_that_cant_ask_uses_the_itch_app_until_its_answered() {
    let (_t, mut st, id) = library(None);
    let mut g = game(&st, id).clone();
    let u = unasked(&g);
    assert!(matches!(u.launch, Some(LaunchSpec::Url(_))) && !u.itch_with_proton());
    g.edits.itch.asked = true;
    assert_eq!(unasked(&g).launch, g.launch);
    // Proton chosen by the player: nothing to ask.
    st.next_launch_via(id);
    assert_eq!(game(&st, id).starts_with(), "Proton");
    assert!(unasked(game(&st, id)).itch_with_proton() && st.itch_launch_gate(id));
    // A command of the player's own starts as it is.
    g.edits.itch.asked = false;
    g.launch_override = Some(crate::model::LaunchOverride { command: Some("x".into()), ..Default::default() });
    assert_eq!(unasked(&g).launch, g.launch);
}

#[test]
fn an_error_with_proton_offers_the_itch_app_until_that_was_tried_too() {
    let (_t, mut st, id) = library(None);
    st.no_launch = true;
    st.itch_ended(id);
    assert_eq!(st.itch.ask, None, "no error");
    let fails = |st: &mut AppState| {
        let g = game(st, id).clone();
        st.itch_started(&g, false);
        st.itch.errored = Some(id);
        st.itch_ended(id);
        st.itch.ask.as_ref().map(|a| a.kind.clone())
    };
    assert_eq!(fails(&mut st), Some(AskKind::Failed));
    st.itch_answer(Answer::Cancel);
    assert!(game(&st, id).itch_with_proton());
    assert_eq!(fails(&mut st), Some(AskKind::Failed), "not tried with the app yet");
    st.itch_answer(Answer::App);
    assert_eq!(game(&st, id).starts_with(), "itch app");
    assert_eq!(fails(&mut st), None, "an error with the app offers nothing");

    // Back to Proton, and it fails again: said, not asked.
    st.next_launch_via(id);
    assert!(game(&st, id).itch_with_proton());
    let said = st.toasts.len();
    assert_eq!((fails(&mut st), st.toasts.len()), (None, said + 1));
    // The game was updated.
    let mut e = game(&st, id).edits.clone();
    e.itch.failed = Some("an earlier build".into());
    st.set_edits(id, e);
    assert_eq!(fails(&mut st), Some(AskKind::Failed));
}

/// A settings tool of the game's that ends in an error says nothing about the game. But it runs in the game's prefix.
#[test]
fn a_games_tool_keeps_its_prefix_and_offers_nothing() {
    let (t, mut st, id) = library(None);
    let mut g = game(&st, id).clone();
    st.itch_started(&g, true);
    st.itch.errored = Some(id);
    st.itch_ended(id);
    assert_eq!(st.itch.ask, None);
    let e = &game(&st, id).edits.itch;
    assert_eq!((e.prefix.clone(), e.asked), (Some(t.path().join("prefix")), false), "Play still asks");
    // Nor does a command of the player's own.
    g.launch_override = Some(crate::model::LaunchOverride { command: Some("x".into()), ..Default::default() });
    st.itch_started(&g, false);
    st.itch.errored = Some(id);
    st.itch_ended(id);
    assert_eq!(st.itch.ask, None);
}

/// The time counts as how the game was started, whatever is chosen meanwhile.
#[test]
fn a_choice_made_while_it_runs_changes_nothing_for_that_session() {
    let (_t, mut st, id) = library(None);
    let g = game(&st, id).clone();
    st.itch_started(&g, false);
    let mut e = game(&st, id).edits.clone();
    e.launch_via = Some(Install::ITCH.into());
    st.set_edits(id, e);
    assert!(st.itch_played_without_app(id));
    st.itch_ended(id);
    assert!(!st.itch_played_without_app(id));
}
