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

/// A library, and scans of a Battle.net folder.
struct Lib {
    t: tempfile::TempDir,
    db: crate::db::Db,
}

impl Lib {
    fn new() -> Lib {
        let t = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&t.path().join("library.db")).unwrap();
        let app = t.path().join("pfx/drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(app, "").unwrap();
        Lib { t, db }
    }

    fn game(&self, id: &str, loading: Loading) -> ScannedGame {
        let folder = self.t.path().join("pfx");
        let env = vec![("WINEPREFIX".to_string(), folder.display().to_string())];
        let launch = LaunchSpec::Command { program: "x".into(), args: vec![], cwd: None, env };
        let install_dir = Some(folder.join("drive_c").join(id));
        ScannedGame { loading, launch: Some(launch), install_dir, ..ScannedGame::new(Source::BattleNet, id, id) }
    }

    /// Scan. How many games are new.
    fn scan(&mut self, games: &[(&str, Loading)]) -> usize {
        self.scan_with(games, vec![])
    }

    fn scan_with(&mut self, games: &[(&str, Loading)], part_errors: Vec<crate::scan::PartError>) -> usize {
        let mut report = ScanReport {
            games: games.iter().map(|(id, l)| self.game(id, *l)).collect(),
            ok_sources: vec![Source::BattleNet],
            part_errors,
            ..Default::default()
        };
        settle_loading(&self.db, &mut report).unwrap();
        self.db.merge_report(&report).unwrap().added
    }

    /// The game `id`, and whether it is installed and still downloading.
    fn has(&self, id: &str) -> Option<(crate::model::Game, bool, bool)> {
        let g = self.db.load_all().unwrap().into_iter().find(|g| g.source_id == id)?;
        let (i, d) = (g.installed, g.downloading);
        Some((g, i, d))
    }

    fn is(&self, id: &str) -> Option<(bool, bool)> {
        self.has(id).map(|(_, i, d)| (i, d))
    }
}

const THERE: Option<(bool, bool)> = Some((true, false));
const LOADS: Option<(bool, bool)> = Some((false, true));

#[test]
fn a_loading_game_is_listed_as_not_installed_and_keeps_its_entry() {
    let mut l = Lib::new();
    assert_eq!(l.scan(&[("had", Loading::No), ("s1", Loading::Yes)]), 1, "what loads isn't new yet");
    assert_eq!((l.is("had"), l.is("s1")), (THERE, LOADS));
    let (g, ..) = l.has("s1").unwrap();
    assert_eq!(g.added_here(), None, "nor recently added");
    assert!(!crate::saves_app::can_back_up(&g) && crate::store_app::uninstall_plan(&g).is_none());
    l.db.set_favorite(g.id, true).unwrap();
    // The store app is closed halfway, whatever its files say then.
    for closed in [Loading::Closed, Loading::Left, Loading::Yes, Loading::Maybe] {
        assert_eq!(l.scan(&[("had", Loading::No), ("s1", closed)]), 0);
        assert_eq!(l.is("s1"), LOADS, "{closed:?}");
    }
    assert_eq!(l.scan(&[("had", Loading::No), ("s1", Loading::No)]), 1, "now it is new");
    let (now, installed, downloading) = l.has("s1").unwrap();
    assert!(installed && !downloading && now.id == g.id && now.favorite && now.added_here().is_some());
    assert_eq!(l.scan(&[("had", Loading::No), ("s1", Loading::No)]), 0);
}

#[test]
fn an_installed_game_stays_unless_its_store_says_no() {
    let mut l = Lib::new();
    l.scan(&[("maybe", Loading::No), ("closed", Loading::No), ("wrong", Loading::No)]);
    l.scan(&[("maybe", Loading::Maybe), ("closed", Loading::Closed), ("wrong", Loading::Yes)]);
    assert_eq!((l.is("maybe"), l.is("closed"), l.is("wrong")), (THERE, THERE, LOADS));
    // Never seen loading: with the app closed it counts as it is; one that isn't there isn't listed.
    l.scan(&[("maybe", Loading::No), ("a", Loading::Closed), ("b", Loading::Left)]);
    assert_eq!((l.is("a"), l.is("b")), (THERE, None));
}

#[test]
fn a_cancelled_download_goes_unless_the_player_set_something() {
    let mut l = Lib::new();
    l.scan(&[("s1", Loading::Yes), ("fav", Loading::Yes)]);
    l.db.set_favorite(l.has("fav").unwrap().0.id, true).unwrap();
    // Its list couldn't be read, or the Windows folder has no Battle.net just now: it stays.
    let folder = l.t.path().join("pfx");
    let unread = crate::scan::PartError {
        part: crate::scan::Part::BattleNetList,
        error: String::new(),
        folder: Some(folder.clone()),
    };
    l.scan_with(&[], vec![unread]);
    assert_eq!((l.is("s1"), l.is("fav")), (LOADS, LOADS));
    let (c, away) = (folder.join("drive_c"), folder.join("away"));
    std::fs::rename(&c, &away).unwrap();
    l.scan(&[]);
    assert_eq!((l.is("s1"), l.is("fav")), (LOADS, LOADS), "in doubt it stays");
    std::fs::rename(&away, &c).unwrap();
    // The store names it no more, though it was the only game.
    l.scan(&[]);
    assert_eq!((l.is("s1"), l.is("fav")), (None, Some((false, false))));
    // Loaded again, it is the same entry.
    let id = l.has("fav").unwrap().0.id;
    l.scan(&[("fav", Loading::Yes)]);
    assert_eq!((l.is("fav"), l.has("fav").unwrap().0.id), (LOADS, id));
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
