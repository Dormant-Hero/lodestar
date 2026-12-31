//! The question, the progress and what went wrong, as the windows get them. No installer is
//! loaded and nothing is started: what ended is made up.

use super::*;
use crate::stores_app::tests::windows;

fn proton(name: &str) -> ProtonVersion {
    ProtonVersion { name: name.into(), path: PathBuf::from("/p").join(name) }
}

fn app() -> (tempfile::TempDir, AppState) {
    let t = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(t.path());
    st.no_launch = true;
    st.set_store_apps(vec![]);
    (t, st)
}

/// The question about `store`, once this was found.
fn asked(st: &mut AppState, store: Source, free: Option<u64>, protons: Vec<ProtonVersion>) -> Question {
    st.ask_set_up(store);
    found(st, free, protons)
}

fn found(st: &mut AppState, free: Option<u64>, protons: Vec<ProtonVersion>) -> Question {
    let folder = st.paths.home.join("Games/Lodestar/It");
    let ask = st.stores.set_ups.ask.as_mut().unwrap();
    (ask.looking, ask.found) = (None, Found { folder, free, drives: vec![], protons });
    st.set_up_question().unwrap()
}

/// One that Lodestar set up, in `dir`.
fn own(st: &AppState, store: Source, dir: &str) -> (StoreApp, PathBuf) {
    let folder = st.paths.home.join(dir);
    std::fs::create_dir_all(&folder).unwrap();
    let record = Record { store: store.key().into(), proton: "/p/GE".into() };
    std::fs::write(folder.join("lodestar-store.json"), serde_json::to_vec(&record).unwrap()).unwrap();
    (windows(store, "", folder.to_str().unwrap()), folder)
}

/// A set-up of `store` in its usual folder, which ended like this.
fn ends(st: &mut AppState, store: Source, r: Result<PathBuf, Ended>) {
    let (tx, end) = channel();
    tx.send(r).unwrap();
    let folder = st.stores_base().join(name(store));
    let at = Arc::new(Mutex::new(Step::Window));
    st.stores.set_ups.jobs.push(Job { store, folder, again: false, knew: false, cancel: Default::default(), at, end });
    st.poll_set_ups();
}

#[test]
fn the_question_says_what_happens_and_where() {
    let (_t, mut st) = app();
    let q = asked(&mut st, Source::BattleNet, Some(361_500_000_000), vec![proton("GE-Proton10-1"), proton("Proton 9")]);
    assert_eq!(q.title, "Set up Battle.net?");
    let all = q.lines.join("\n");
    for says in ["Blizzard's own installer (about ", "loads the rest itself", "Lodestar never sees your password"] {
        assert!(all.contains(says), "{says}: {all}");
    }
    assert!(!all.contains("stays as it is"), "there is no other one");
    assert!(!format!("{q:?}").to_lowercase().contains("prefix"));
    assert_eq!(q.place.unwrap(), ("~/Games/Lodestar/It".to_string(), "361 GB free".to_string()));
    assert_eq!((q.too_small, q.can, q.yes), (None, true, "Set up"));
    assert_eq!(q.proton.unwrap().0, "GE-Proton10-1");
    assert!(q.note.unwrap().starts_with("Nobody has set up Battle.net with Lodestar yet"));
    st.set_up_with("/p/Proton 9".into());
    assert_eq!(st.set_up_question().unwrap().proton.unwrap().0, "Proton 9");
    // Little room is said before the click.
    let q = found(&mut st, Some(3_000_000_000), vec![proton("GE")]);
    assert_eq!(q.too_small.unwrap(), "That is too little for Battle.net and a small game.");
    // No: nothing was done, and nothing is left of it.
    assert!(st.answer_set_up(false));
    assert!(st.set_up_question().is_none() && st.set_up_progress(Source::BattleNet).is_none());
    assert!(!st.stores_base().exists());
}

#[test]
fn another_launchers_one_is_said_to_stay() {
    let (_t, mut st) = app();
    st.set_store_apps(vec![(windows(Source::Ea, "Lutris: e", "/h/e"), false)]);
    assert!(st.can_set_up(Source::Ea) && st.can_set_up(Source::BattleNet));
    assert!(!st.can_set_up(Source::Riot), "Lodestar has no installer of theirs");
    let q = asked(&mut st, Source::Ea, None, vec![proton("GE")]);
    let says = "The one from Lutris stays as it is, with its games. They aren't in the new one.";
    assert!(q.lines.iter().any(|l| l == says), "{:?}", q.lines);
    // (In a sentence it is "the EA app".)
    let all = q.lines.join(" ");
    assert!(
        all.contains("The EA app then loads the rest itself.") && all.contains("sign in in the EA app's own window")
    );
    assert_eq!(q.title, "Set up the EA app?");
    assert!(q.note.unwrap().starts_with("Nobody has set up the EA app with Lodestar yet"));
}

#[test]
fn without_a_proton_it_cant_be_answered_with_yes() {
    let (_t, mut st) = app();
    st.ask_set_up(Source::Ubisoft);
    let q = st.set_up_question().unwrap();
    assert!(q.looking && !q.can && !q.no_proton && !st.answer_set_up(true));
    let q = found(&mut st, Some(1 << 40), vec![]);
    assert!(q.no_proton && !q.can && q.place.is_none());
    assert!(q.lines[0].contains("needs Proton, which is free in Steam"));
    assert!(!st.answer_set_up(true) && st.set_up_question().is_some(), "it stays open");
}

#[test]
fn lodestars_own_gets_another_proton_or_its_installer_again() {
    let (_t, mut st) = app();
    let (mine, folder) = own(&st, Source::BattleNet, "Games/Lodestar/Battle.net");
    st.set_store_apps(vec![(mine, false), (windows(Source::BattleNet, "Lutris: b", "/h/b"), false)]);
    assert!(!st.can_set_up(Source::BattleNet));
    let list = st.store_apps().unwrap().to_vec();
    assert_eq!(
        list.iter().map(|l| (l.name(), l.ours)).collect::<Vec<_>>(),
        [("Battle.net".to_string(), true), ("Battle.net (from Lutris)".to_string(), false)]
    );
    // Never for another launcher's.
    st.ask_store_proton(&list[1]);
    st.ask_set_up_again(&list[1]);
    assert!(st.set_up_question().is_none());
    st.ask_set_up_again(&list[0]);
    let q = found(&mut st, Some(1), vec![proton("GE")]);
    assert_eq!(q.title, "Set up Battle.net again?");
    assert!(q.place.is_none() && q.lines.join(" ").contains("is up to the installer"));
    st.answer_set_up(false);
    st.ask_store_proton(&list[0]);
    let q = found(&mut st, None, vec![proton("GE"), proton("New")]);
    assert_eq!((q.title.as_str(), q.yes), ("Which Proton should run Battle.net?", "Use it"));
    st.set_up_with("/p/New".into());
    st.no_launch = false;
    assert!(st.answer_set_up(true));
    assert_eq!(Record::of(&folder).unwrap().proton, PathBuf::from("/p/New"));
}

#[test]
fn how_far_it_is_and_cancelling() {
    let (_t, mut st) = app();
    st.pretend_set_up(Source::BattleNet, "loading");
    let p = st.set_up_progress(Source::BattleNet).unwrap();
    assert!(p.says.starts_with("Getting the installer: ") && p.part.is_some_and(|x| x > 0.5 && x < 0.7), "{p:?}");
    assert!(!st.can_set_up(Source::BattleNet), "not twice");
    st.ask_set_up(Source::BattleNet);
    assert!(st.set_up_question().is_none());
    st.pretend_set_up(Source::Ea, "installer");
    let p = st.set_up_progress(Source::Ea).unwrap();
    assert_eq!((p.says.as_str(), p.part), ("The EA app's installer is open. Follow it there.", None));
    assert_eq!(p.lines.last().unwrap(), "Checked that it is EA's");
    st.cancel_set_up(Source::Ea);
    assert_eq!(st.set_up_progress(Source::Ea).unwrap().says, "Cancelling…");
    assert_ne!(st.set_up_progress(Source::BattleNet).unwrap().says, "Cancelling…");
}

#[test]
fn what_went_wrong_is_told_whole() {
    let (_t, mut st) = app();
    let ended = |why, left: Option<&str>| Err(Ended { why, left: left.map(PathBuf::from) });
    // "Nothing was left behind" only when that is so.
    ends(&mut st, Source::BattleNet, ended(Stop::CANCELLED, None));
    assert_eq!(st.toasts.last().unwrap().text, "Cancelled. Nothing was left behind.");
    assert!(st.set_up_failed(Source::BattleNet).is_none() && st.can_set_up(Source::BattleNet));
    ends(&mut st, Source::BattleNet, ended(Stop::CANCELLED, Some("/x/Battle.net")));
    let f = st.set_up_failed(Source::BattleNet).unwrap();
    assert!(f.why.ends_with("Something is left in /x/Battle.net.") && f.left.is_some(), "{f:?}");
    // The store's page only where the download is to blame.
    ends(&mut st, Source::Ea, ended(Stop::Installer(Trouble::NotTheirs), None));
    assert!(st.set_up_failed(Source::Ea).unwrap().page);
    ends(&mut st, Source::Ubisoft, ended(Stop::Closed, None));
    let f = st.set_up_failed(Source::Ubisoft).unwrap();
    assert_eq!(f.why, "The installer was closed before it was done. Nothing was left behind.");
    assert!(!f.page);
    ends(&mut st, Source::Rockstar, ended(Stop::Closed, Some("/x/Rockstar")));
    let why = &st.set_up_failed(Source::Rockstar).unwrap().why;
    assert_eq!(why, "The installer was closed before it was done. Something is left in /x/Rockstar.");
    // Try again asks again.
    st.try_set_up_again(Source::Ubisoft);
    assert_eq!(st.set_up_question().unwrap().title, "Set up Ubisoft Connect?");
}

#[test]
fn what_is_left_can_be_removed() {
    let (_t, mut st) = app();
    let folder = st.stores_base().join("Battle.net");
    for d in [".lodestar-setup", "drive_c/half"] {
        std::fs::create_dir_all(folder.join(d)).unwrap();
    }
    ends(&mut st, Source::BattleNet, Err(Ended { why: Stop::Closed, left: Some(folder.clone()) }));
    st.no_launch = false;
    st.remove_left(Source::BattleNet);
    assert_eq!(st.set_up_progress(Source::BattleNet).unwrap().says, "Removing what was left…");
    let t0 = std::time::Instant::now();
    while st.set_up_progress(Source::BattleNet).is_some() && t0.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(10));
        st.poll_set_ups();
    }
    assert!(!folder.exists());
    assert!(st.set_up_failed(Source::BattleNet).is_none());
    assert_eq!(st.toasts.last().unwrap().text, "Removed. Nothing is left of it.");
}

/// The store is set up whether the player signs in or not; the row says what comes next until a
/// game is there.
#[test]
fn a_new_one_says_to_sign_in() {
    let (_t, mut st) = app();
    let (mine, folder) = own(&st, Source::Ubisoft, "Games/Lodestar/Ubisoft Connect");
    ends(&mut st, Source::Ubisoft, Ok(folder.join("drive_c/app.exe")));
    assert_eq!(
        st.toasts.last().unwrap().text,
        "Ubisoft Connect's installer has ended. Sign in in Ubisoft Connect's own window."
    );
    let next = |st: &mut AppState, open: bool, games: usize| {
        st.set_store_apps(vec![(mine.clone(), open)]);
        let mut l = st.store_apps().unwrap()[0].clone();
        l.games = games;
        st.next_after_set_up(&l)
    };
    assert_eq!(next(&mut st, true, 0).unwrap(), "Sign in in its window to install games.");
    // Closed without signing in: Open brings it back.
    assert_eq!(next(&mut st, false, 0).unwrap(), "Open it to sign in and install games.");
    assert_eq!(next(&mut st, true, 1), None);
}

/// Lodestar looks in ~/Games/Lodestar by itself; another place is written down, and crossed out when
/// nothing came of it.
#[test]
fn another_place_is_remembered() {
    let (_t, mut st) = app();
    st.know_folder(&st.stores_base().join("Battle.net"), true);
    assert!(st.config.scan.extra_prefix_dirs.is_empty());
    let there = PathBuf::from("/mnt/big/Battle.net");
    st.know_folder(&there, true);
    st.know_folder(&there, true);
    assert_eq!(st.config.scan.extra_prefix_dirs, std::slice::from_ref(&there));
    st.know_folder(&there, false);
    assert!(st.config.scan.extra_prefix_dirs.is_empty());
}

#[test]
fn a_proton_ge_is_picked_first() {
    let all = [proton("Proton 9.0"), proton("GE-Proton10-1")];
    assert_eq!(best(&all).unwrap().name, "GE-Proton10-1");
    assert_eq!(best(&all[..1]).unwrap().name, "Proton 9.0");
    assert!(best(&[]).is_none());
}
