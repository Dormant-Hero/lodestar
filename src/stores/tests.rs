//! The list of store apps, against a made-up home folder.

use super::*;
use crate::scan::winprefix::tests::{ctx, fixture_home};

#[test]
fn finds_the_windows_store_apps_and_says_where_from() {
    let (_t, home) = fixture_home();
    let ctx = ctx(&home);
    let apps = windows_apps(&ctx);
    let list: Vec<(Source, String)> = apps.iter().map(|a| (a.store, a.where_from(&home).unwrap())).collect();
    let has = |s, w: &str| assert!(list.contains(&(s, w.to_string())), "{s:?} {w}: {list:#?}");
    has(Source::BattleNet, "From Faugus, in ~/Faugus/battlenet");
    has(Source::Ubisoft, "From Lutris, in ~/Games/ubisoft");
    has(Source::Rockstar, "From Lutris, in ~/Games/ubisoft");
    assert_eq!(apps, windows_apps(&ctx), "the same order every time");

    // Opened through Lodestar's helper, with what runs that folder and no game named.
    let bnet = apps.iter().find(|a| a.store == Source::BattleNet).unwrap();
    let LaunchSpec::Command { program, args, .. } = bnet.open_spec() else { panic!() };
    assert_eq!(program, crate::client_launch::SELF_PROGRAM);
    assert_eq!(args[..2], ["--client-launch", "open"]);
    assert!(args.windows(2).any(|w| w == ["--client", "battlenet"]), "{args:?}");
    assert!(!args.iter().any(|a| a == "--code" || a == "--arg"), "{args:?}");
    assert!(args.iter().any(|a| a.starts_with("proton:")), "{args:?}");

    // Open or not goes by the app's own program in its own folder.
    let Place::Windows { prefix, .. } = &bnet.place else { panic!() };
    let proc = |at: &Path| Proc {
        cmdline: vec!["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe".into()],
        env: vec![("WINEPREFIX".into(), at.display().to_string())],
        ..Default::default()
    };
    assert!(bnet.runs(&[proc(&prefix.path)]));
    assert!(!bnet.runs(&[proc(Path::new("/elsewhere"))]) && !bnet.runs(&[]));
}

#[test]
fn a_folder_says_who_made_it() {
    assert_eq!(maker("Lutris: battlenet"), Some("Lutris"));
    assert_eq!(maker("Steam shortcut: Battle.net"), Some("Steam"));
    assert_eq!(maker("Steam shortcut 3221225472"), Some("Steam"));
    assert_eq!(maker("~/Games/battlenet"), None);
}

#[test]
fn two_apps_of_one_store_are_told_apart() {
    let app = |store, origin: &str, path: &str| StoreApp {
        store,
        place: Place::Windows {
            prefix: Prefix { path: path.into(), runner: winprefix::Runner::Unknown, origin: origin.into() },
            exe: "/x.exe".into(),
        },
    };
    let steam = StoreApp { store: Source::Steam, place: Place::Linux { program: "steam".into(), args: vec![] } };
    let apps = [
        steam,
        app(Source::Ea, "Lutris: ea", "/h/Games/ea"),
        app(Source::BattleNet, "Lutris: bnet", "/h/Games/bnet"),
        app(Source::BattleNet, "Faugus: bnet", "/h/Faugus/bnet"),
        app(Source::Ubisoft, "Lutris: a", "/h/Games/one"),
        app(Source::Ubisoft, "Lutris: b", "/h/Games/two"),
        app(Source::Rockstar, "~/Games/r", "/h/Games/r"),
        app(Source::Rockstar, "~/Other/r", "/h/Other/r"),
    ];
    let said: Vec<Option<String>> = told_apart(&apps, Path::new("/h"));
    let said: Vec<Option<&str>> = said.iter().map(|s| s.as_deref()).collect();
    let want = [
        None,
        None,
        Some("from Lutris"),
        Some("from Faugus"),
        Some("one"),
        Some("two"),
        Some("~/Games/r"),
        Some("~/Other/r"),
    ];
    assert_eq!(said, want);
}

#[test]
fn a_game_that_still_loads_waits_and_an_installed_one_stays() {
    use crate::model::ScannedGame;
    use crate::scan::ScanReport;
    use crate::scan::wine_launchers::Loading;
    let t = tempfile::tempdir().unwrap();
    let mut db = crate::db::Db::open(&t.path().join("library.db")).unwrap();
    let game = |id: &str, loading: Loading| ScannedGame { loading, ..ScannedGame::new(Source::Ubisoft, id, id) };
    let mut gone = game("gone", Loading::No);
    gone.installed = false;
    db.merge_scan(&[game("had", Loading::No), game("wrong", Loading::No), gone], &[Source::Ubisoft]).unwrap();
    let mut report = ScanReport {
        games: vec![
            game("had", Loading::Maybe),
            game("wrong", Loading::Yes),
            game("gone", Loading::Maybe),
            game("new", Loading::Maybe),
            game("ready", Loading::No),
        ],
        ..Default::default()
    };
    hold_loading(&db, &mut report);
    let left: Vec<&str> = report.games.iter().map(|g| g.source_id.as_str()).collect();
    assert_eq!(
        left,
        ["had", "ready"],
        "installed before: as it was, unless the store says no. Not installed or new: waits"
    );
}

#[test]
fn a_stores_apps_are_listed_together() {
    let app = |store, name: &str| StoreApp { store, place: Place::Linux { program: name.into(), args: vec![] } };
    let list =
        [app(Source::Steam, "s"), app(Source::BattleNet, "1"), app(Source::Ea, "e"), app(Source::BattleNet, "2")];
    let names: Vec<String> = together(list.to_vec())
        .into_iter()
        .map(|a| match a.place {
            Place::Linux { program, .. } => program,
            Place::Windows { .. } => unreachable!(),
        })
        .collect();
    assert_eq!(names, ["s", "1", "2", "e"]);
}
