use super::*;
use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);

fn app(dir: &std::path::Path) -> AppState {
    let mut st = AppState::for_test(dir);
    st.start_secrets(None, false);
    assert!(st.poll_until(SOON, AppState::keys_read));
    st
}

fn switch(st: &mut AppState, on: bool) {
    st.config.sharing.enabled = on;
    st.sharing_switched();
}

fn runs(st: &AppState) -> bool {
    matches!(st.sharing.status(), Some(Status { place: Place::On(..), .. }))
}

#[test]
fn nothing_runs_or_is_made_before_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    st.poll_sharing();
    assert!(st.sharing.status().is_none());
    assert_eq!(st.db.sharing_key().unwrap(), None);
    assert_eq!(st.config.sharing, Default::default());
    assert!(!toml::to_string(&st.config).unwrap().contains("[sharing]"));
}

#[test]
fn switched_on_it_makes_one_key_and_shares_where_the_pc_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    switch(&mut st, true);
    assert!(st.poll_until(SOON, runs));
    let key = st.db.sharing_key().unwrap().unwrap();
    assert_eq!(st.sharing.networks.len(), 1);
    // The private half is with the other keys, never in config.toml or the library.
    let private = st.config.sharing.identity_key.clone().unwrap();
    assert!(st.poll_until(SOON, |st| st.secrets.held.get(crate::secrets::SHARING_KEY) == Some(&private)));
    assert!(!std::fs::read_to_string(st.paths.config_file()).unwrap().contains(&private));
    // Off and on again: the same key, and no network is added by itself any more.
    switch(&mut st, false);
    assert!(st.sharing.status().is_none());
    let n = st.sharing.networks[0].clone();
    st.db.stop_sharing_on(&n.profile, &n.gateway).unwrap();
    st.db.share_on(&SharedNetwork { gateway: "elsewhere".into(), ..n }).unwrap();
    switch(&mut st, true);
    assert!(st.poll_until(SOON, |st| matches!(st.sharing.status().map(|s| s.place), Some(Place::Elsewhere(_)))));
    st.poll_sharing();
    assert!(!runs(&st));
    assert_eq!(st.db.sharing_key().unwrap(), Some(key));
}

/// A locked keyring gives no key: sharing waits for it, and never makes a new one by itself.
#[test]
fn a_key_that_is_missing_pauses_sharing_until_it_is_back_or_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    let text = Identity::new_key().unwrap();
    let public = Identity::read(&text).unwrap().public();
    st.db.set_sharing_key(&public).unwrap();
    st.db.add_paired_pc(&Identity::read(&Identity::new_key().unwrap()).unwrap().public(), "Laptop", "", 1).unwrap();
    switch(&mut st, true);
    assert_eq!(st.sharing.key, KeyState::Missing);
    assert!(place_line(&st).0.contains("Unlock your keyring"));
    // Another key than the one noted isn't taken either.
    st.config.sharing.identity_key = Some(Identity::new_key().unwrap());
    st.poll_sharing();
    assert_eq!((st.sharing.key, st.sharing.status()), (KeyState::Missing, None));
    st.config.sharing.identity_key = Some(text);
    assert!(st.poll_until(SOON, runs));
    // The player's click makes a new one, and the PCs that knew the old one go.
    st.replace_sharing_key();
    assert!(st.poll_until(SOON, runs));
    assert_ne!(st.db.sharing_key().unwrap(), Some(public));
    assert_eq!(st.sharing.pcs, []);
}

#[test]
fn two_lodestars_are_paired_and_one_is_removed() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut a, mut b) = (app(one.path()), app(two.path()));
    a.config.sharing.name = "Desktop".into();
    b.config.sharing.name = "Laptop".into();
    switch(&mut a, true);
    switch(&mut b, true);
    assert!(a.poll_until(SOON, runs) && b.poll_until(SOON, runs));
    a.pair_a_pc(Side::Shows);
    b.pair_a_pc(Side::Types);
    let pairing = |st: &AppState| st.sharing.status().and_then(|s| s.pairing);
    assert!(a.poll_until(SOON, |st| pairing(st).is_some()) && b.poll_until(SOON, |st| pairing(st).is_some()));
    let code = pairing(&a).unwrap().digits.unwrap();
    let Some(Place::On(_, at)) = a.sharing.status().map(|s| s.place) else { panic!() };
    assert!(b.pairing_address("8.8.8.8").is_err());
    let at = b.pairing_address(&at.to_string()).unwrap();
    assert!(b.type_pairing_code(at, "12").is_err());
    b.type_pairing_code(at, &code).unwrap();
    let connected = |st: &AppState| {
        st.sharing
            .pcs
            .first()
            .is_some_and(|p| p.seen.is_some() && pc_line(p, st.sharing.status().as_ref()).0 == "Connected")
    };
    assert!(b.poll_until(SOON, connected) && a.poll_until(SOON, connected));
    assert_eq!((a.sharing.pcs[0].name.as_str(), b.sharing.pcs[0].name.as_str()), ("Laptop", "Desktop"));
    let pc = a.sharing.pcs[0].clone();
    a.remove_paired_pc(&pc);
    assert_eq!(a.db.paired_pcs().unwrap(), []);
    assert!(b.poll_until(SOON, |st| {
        pc_line(&st.sharing.pcs[0], st.sharing.status().as_ref()).0.contains("no longer knows")
    }));
}

/// Compared without the case of letters, with this PC and with each other one.
#[test]
fn a_name_that_two_pcs_have_is_known() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    st.config.sharing.name = "Desktop".into();
    let add = |st: &mut AppState, name: &str| {
        let key = crate::sharing::identity::Identity::new_key().unwrap();
        let key = crate::sharing::identity::Identity::read(&key).unwrap().public();
        st.db.add_paired_pc(&key, name, "", 1).unwrap();
        st.reload_sharing();
    };
    let same =
        |st: &AppState| -> Vec<bool> { st.sharing.pcs.iter().map(|p| st.same_name_says(p, "").is_some()).collect() };
    add(&mut st, "Fedora");
    assert_eq!(same(&st), [false]);
    add(&mut st, "fedora");
    add(&mut st, "Deck");
    let named: Vec<_> = st.sharing.pcs.iter().map(|p| p.name.eq_ignore_ascii_case("fedora")).collect();
    assert_eq!((same(&st), named.iter().filter(|n| **n).count()), (named, 2));
    st.config.sharing.name = "DECK".into();
    assert_eq!(same(&st), [true; 3]);
}

/// The network meant by the switch is the one the PC is on then, not a café's an hour later.
#[test]
fn a_network_that_comes_later_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    st.config.sharing.enabled = true;
    st.sharing.here = Instant::now().checked_sub(HERE + Duration::from_secs(1));
    assert!(st.sharing.here.is_some());
    assert!(st.poll_until(SOON, |st| matches!(st.sharing.status().map(|s| s.place), Some(Place::Elsewhere(_)))));
    st.poll_sharing();
    assert_eq!((st.sharing.networks.len(), st.sharing.here), (0, None));
    assert!(place_line(&st).0.contains("yet"));
    let Some(Place::Elsewhere(n)) = st.sharing.status().map(|s| s.place) else { panic!() };
    st.share_on(&n);
    assert!(st.poll_until(SOON, runs));
}

/// Paired on this side only (the other never got the last word): a day later it is a stranger.
#[test]
fn a_pc_that_never_connected_is_forgotten_after_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = app(dir.path());
    switch(&mut st, true);
    let key = || Identity::read(&Identity::new_key().unwrap()).unwrap().public();
    let (old, new) = (key(), key());
    let now = now_unix();
    st.db.add_paired_pc(&old, "Old", "", now - HALF_PAIRED_SECS - 1).unwrap();
    st.db.add_paired_pc(&new, "New", "", now).unwrap();
    st.reload_sharing();
    for key in [old, new] {
        st.sharing_event(Event::Seen { key, name: "PC".into(), at: None });
    }
    st.reload_sharing();
    assert_eq!(st.sharing.pcs.iter().map(|p| p.key).collect::<Vec<_>>(), [new]);
}
