//! The store apps as the windows get them. Nothing is started: a test makes up its own list.

use super::*;
use crate::model::ScannedGame;
use crate::scan::winprefix::{Prefix, Runner};

/// A made-up Windows store app in `path`, a folder `origin` ("Lutris: x") made.
pub(crate) fn windows(store: Source, origin: &str, path: &str) -> StoreApp {
    let prefix = Prefix { path: path.into(), runner: Runner::Unknown, origin: origin.into() };
    StoreApp { store, place: Place::Windows { exe: format!("{path}/drive_c/app.exe").into(), prefix } }
}

pub(crate) fn steam() -> StoreApp {
    StoreApp { store: Source::Steam, place: Place::Linux { program: "steam".into(), args: vec![] } }
}

#[test]
fn a_change_in_a_store_app_waits_for_the_scan_under_way() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    assert!(!st.stores_changed());
    st.stores.changed.store(true, Ordering::Relaxed);
    st.scan.running = true;
    assert!(!st.stores_changed());
    st.scan.running = false;
    assert!(st.stores_changed(), "kept for later");
    assert!(!st.stores_changed(), "one scan for it");
}

#[test]
fn the_list_counts_each_apps_own_games() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    let (one, two) = (windows(Source::Ubisoft, "Lutris: u", "/h/one"), windows(Source::Ubisoft, "Faugus: u", "/h/two"));
    let game = |id: &str, app: &StoreApp, installed: bool| {
        let mut g = ScannedGame::new(Source::Ubisoft, id, id);
        g.installed = installed;
        g.launch = Some(app.open_spec());
        g
    };
    st.db
        .merge_scan(
            &[game("a", &one, true), game("b", &one, true), game("c", &two, true), game("gone", &two, false)],
            &[Source::Ubisoft],
        )
        .unwrap();
    st.reload_library();
    assert!(st.store_apps().is_none(), "not looked yet");
    st.set_store_apps(vec![(steam(), false), (one, true), (two, false)]);
    let said: Vec<(String, usize, bool)> =
        st.store_apps().unwrap().iter().map(|l| (l.name(), l.games, l.open)).collect();
    let want =
        [("Steam", 0, false), ("Ubisoft Connect (from Lutris)", 2, true), ("Ubisoft Connect (from Faugus)", 1, false)];
    assert_eq!(said, want.map(|(n, g, o)| (n.to_string(), g, o)));
    assert_eq!(st.apps_of(Source::Ubisoft).count(), 2);
}

#[test]
fn the_apps_are_looked_up_again_only_while_shown() {
    let mut s = StoresState::default();
    assert!(!s.look_due(true), "the first look waits for the scan at the start");
    assert!(s.look_due(false));
    s.shown.store(true, Ordering::Relaxed);
    assert!(s.look_due(true), "not when a window asks");
    s.looked = Some(Instant::now());
    assert!(!s.look_due(false), "just looked");
    s.looked = Instant::now().checked_sub(LOOK_AGAIN);
    assert!(s.look_due(false));
    s.shown.store(false, Ordering::Relaxed);
    assert!(!s.look_due(false), "nobody sees it");
    s.shown.store(true, Ordering::Relaxed);
    s.look = Some(channel().1);
    assert!(!s.look_due(false), "one at a time");
}

#[test]
fn a_game_from_a_store_app_is_named() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    assert_eq!(st.new_games_notice(&["Diablo IV"]), "1 new game found");
    st.stores.for_store = true;
    assert_eq!(st.new_games_notice(&["Diablo IV"]), "Diablo IV is in your library now");
    assert_eq!(st.new_games_notice(&["Diablo IV", "Hearthstone"]), "2 new games found");
    st.stores_after_scan();
    assert_eq!(st.new_games_notice(&["Diablo IV"]), "1 new game found", "that scan is over");
}

/// Opening one says so; a run that starts nothing (a test, a picture) starts nothing.
#[test]
fn opening_a_store_app_starts_nothing_in_a_picture_run() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    st.no_launch = true;
    st.set_store_apps(vec![(windows(Source::BattleNet, "Lutris: b", "/h/b"), false)]);
    let l = st.store_apps().unwrap()[0].clone();
    st.open_store_app(&l);
    assert_eq!(st.toasts.last().unwrap().text, "Skipped (screenshot run): Opening Battle.net…");
}

#[test]
fn a_store_app_that_didnt_start_says_why_until_it_is_opened_again() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    st.no_launch = true;
    let gone = t.path().join("GE-Proton9-20");
    let mut faugus = windows(Source::BattleNet, "Faugus: b", "/h/bnet");
    if let Place::Windows { prefix, .. } = &mut faugus.place {
        prefix.runner = Runner::Proton { path: gone.clone() };
    }
    let own = windows(Source::Ubisoft, "~/Games/ubi", "/h/ubi");
    st.set_store_apps(vec![(faugus.clone(), false), (own.clone(), false)]);
    let args = |a: &StoreApp| match a.open_spec() {
        LaunchSpec::Command { args, .. } => args,
        _ => unreachable!(),
    };
    let trouble = |st: &AppState, i: usize| st.store_trouble(&st.store_apps().unwrap()[i]).map(str::to_string);
    assert_eq!(trouble(&st, 0), None);

    // Its Proton was deleted: that is the reason, whatever the helper saw.
    st.store_app_not_opened(&args(&faugus), true);
    let why = "Battle.net can't start: GE-Proton9-20, which it runs with, isn't on this PC any more. Choose another one \
               in Faugus.";
    assert_eq!(trouble(&st, 0).as_deref(), Some(why));
    assert_eq!(trouble(&st, 1), None, "only its own row");
    std::fs::create_dir(&gone).unwrap();
    st.store_app_not_opened(&args(&faugus), true);
    let why = "Battle.net closed again before its window came up. Open it from Faugus to see why.";
    assert_eq!(trouble(&st, 0).as_deref(), Some(why));
    // One that Lodestar set up is put right in Lodestar.
    let mut ours = st.store_apps().unwrap()[0].clone();
    ours.ours = true;
    assert!(
        ours.why_not(true).ends_with("choose \"Set up again…\": Lodestar deletes nothing there."),
        "{}",
        ours.why_not(true)
    );
    st.store_app_not_opened(&args(&own), false);
    assert!(trouble(&st, 1).unwrap().starts_with("Couldn't open Ubisoft Connect."));

    // Running after all, or opened again: the line goes.
    st.set_store_apps(vec![(faugus.clone(), true), (own.clone(), false)]);
    assert_eq!(trouble(&st, 0), None);
    st.set_store_apps(vec![(faugus, false), (own, false)]);
    assert_eq!(trouble(&st, 0), None, "closed later: nothing went wrong then");
    let again = st.store_apps().unwrap()[1].clone();
    st.open_store_app(&again);
    assert_eq!(trouble(&st, 1), None);
}

/// While one opens, another click only says so; it is over once the app is up or gave up.
#[test]
fn a_store_app_is_opened_once() {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    let app = windows(Source::BattleNet, "Lutris: b", "/h/b");
    let LaunchSpec::Command { args, .. } = app.open_spec() else { unreachable!() };
    st.set_store_apps(vec![(app.clone(), false), (windows(Source::Ea, "Lutris: e", "/h/b"), false)]);
    let list = st.store_apps().unwrap().to_vec();
    for up in [true, false] {
        st.stores.opening.push((Source::BattleNet, "/h/b".into()));
        assert!(st.store_opening(&list[0]) && !st.store_opening(&list[1]));
        st.open_store_app(&list[0]);
        assert!(st.toasts.last().unwrap().text.starts_with("Battle.net is opening."));
        if up {
            st.store_app_opened(&args);
        } else {
            st.store_app_not_opened(&args, true);
        }
        assert!(!st.store_opening(&list[0]));
    }
}
