use super::*;
use crate::model::{Art, LaunchSpec};
use std::path::{Path, PathBuf};

fn game(source: Source, id: &str, name: &str) -> ScannedGame {
    ScannedGame::new(source, id, name)
}

fn lutris(id: &str, name: &str, service: Option<(&str, &str)>) -> ScannedGame {
    let mut g = game(Source::Lutris, id, name);
    g.launch = Some(LaunchSpec::Command {
        program: "lutris".into(),
        args: vec![format!("lutris:rungameid/{id}")],
        cwd: None,
        env: vec![],
    });
    g.service = service.map(|(s, i)| (s.into(), i.into()));
    g.install_dir = Some(PathBuf::from(format!("/games/{id}")));
    g.art = Art { cover: Some(PathBuf::from(format!("/art/{id}.jpg"))), ..Default::default() };
    g.playtime_secs = Some(3600);
    g.last_played = Some(1_700_000_000);
    g
}

fn addon_game(sid: &str, claim: Option<SameAs>) -> ScannedGame {
    let mut g = game(Source::Addon, sid, sid);
    g.installed = false;
    g.launch = Some(LaunchSpec::Command { program: "/addon/main".into(), args: vec![], cwd: None, env: vec![] });
    g.same_as = claim;
    g
}

fn claim(source: Source, id: &str, service: Option<&str>) -> Option<SameAs> {
    Some(SameAs { source, id: id.into(), service: service.map(String::from), own_launch: false })
}

fn kept(addon: &str, source: &str, id: &str) -> Kept {
    Kept { addon: addon.into(), source: source.into(), id: id.into() }
}

#[test]
fn set_aside_takes_only_the_games_of_switched_on_add_ons() {
    let mut games = vec![lutris("1", "One", None), lutris("2", "Two", None), game(Source::Steam, "1", "Steam One")];
    let held = [kept("on", "lutris", "1"), kept("off", "lutris", "2"), kept("on", "steam", "9")];
    let aside = set_aside(&mut games, &held, &["on".to_string()]);
    let ids = |v: &[ScannedGame]| v.iter().map(|g| format!("{}:{}", g.source.key(), g.source_id)).collect::<Vec<_>>();
    assert_eq!(ids(&aside), ["lutris:1"]);
    assert_eq!(ids(&games), ["lutris:2", "steam:1"], "an add-on switched off claims nothing");
    assert!(set_aside(&mut games, &[], &["on".to_string()]).is_empty());
}

#[test]
fn a_claimed_game_folds_into_the_add_on_game_and_lends_what_it_left_out() {
    let mut listed = vec![lutris("42", "Lutris Copy", Some(("dlsite", "RJ1"))), lutris("7", "Other", None)];
    let mut addons = vec![addon_game("shop:RJ1", claim(Source::Lutris, "RJ1", Some("dlsite")))];
    let r = resolve(&mut addons, &mut listed, vec![], &[Source::Lutris], &[], &[], &[]);
    let g = &addons[0];
    assert_eq!(listed.len(), 1, "the claimed game leaves the built-in games");
    assert_eq!(listed[0].source_id, "7");
    assert_eq!(g.absorbs, [(Source::Lutris, "42".to_string())], "its row folds into the add-on game's");
    assert!(g.installed);
    assert_eq!(g.launch, lutris("42", "", None).launch, "started through Lutris, as before");
    assert_eq!(g.install_dir.as_deref(), Some(Path::new("/games/42")));
    assert_eq!(g.art.cover.as_deref(), Some(Path::new("/art/42.jpg")));
    assert_eq!(g.playtime_secs, None, "the hours move with the row, once");
    assert_eq!(g.last_played, Some(1_700_000_000));
    assert_eq!(g.name, "shop:RJ1", "the add-on's own name stays");
    assert_eq!(r.kept, [kept("shop", "lutris", "42")], "kept by Lutris's own id");
    assert_eq!(r.claimed, [Source::Lutris]);
    assert!(r.leftovers.is_empty());
}

#[test]
fn the_add_ons_own_launch_art_and_larger_playtime_win() {
    let mut listed = vec![lutris("42", "Lutris Copy", None)];
    let mut a = addon_game("shop:1", claim(Source::Lutris, "42", None));
    a.same_as.as_mut().unwrap().own_launch = true;
    a.art.cover = Some(PathBuf::from("/addon/cover.png"));
    a.playtime_secs = Some(7200);
    a.last_played = Some(1_600_000_000);
    let own = a.launch.clone();
    let mut addons = vec![a];
    resolve(&mut addons, &mut listed, vec![], &[Source::Lutris], &[], &[], &[]);
    let g = &addons[0];
    assert_eq!(g.launch, own);
    assert!(g.installed, "installed through Lutris");
    assert_eq!(g.art.cover.as_deref(), Some(Path::new("/addon/cover.png")));
    assert_eq!(g.playtime_secs, Some(7200));
    assert_eq!(g.last_played, Some(1_700_000_000));

    // Lutris lists it but doesn't have it installed: the add-on starts it, as without a claim.
    let mut gone = lutris("42", "Lutris Copy", None);
    gone.installed = false;
    let mut addons = vec![addon_game("shop:1", claim(Source::Lutris, "42", None))];
    resolve(&mut addons, &mut vec![gone], vec![], &[Source::Lutris], &[], &[], &[]);
    assert!(!addons[0].installed);
    assert_eq!(addons[0].launch, addon_game("x", None).launch);
}

#[test]
fn games_set_aside_are_claimed_again_or_go_back() {
    let aside = vec![lutris("42", "Claimed", None), lutris("43", "Dropped", None)];
    let mut addons = vec![addon_game("shop:1", claim(Source::Lutris, "42", None)), addon_game("shop:2", None)];
    let r = resolve(&mut addons, &mut vec![], aside, &[Source::Lutris], &[], &[], &[]);
    assert_eq!(addons[0].absorbs, [(Source::Lutris, "42".to_string())]);
    assert_eq!(r.kept, [kept("shop", "lutris", "42")]);
    assert_eq!(r.leftovers.len(), 1, "nothing claims it now: back into the library");
    assert_eq!(r.leftovers[0].source_id, "43");
    assert!(r.claimed.is_empty(), "games set aside already left Lutris's count");
    assert_eq!(addons[0].playtime_secs, None, "folded this pass: its hours move with the row");

    // Folded in an earlier pass: Lutris's hours count when they are larger, and only then.
    let mut more = addon_game("shop:1", claim(Source::Lutris, "42", None));
    more.playtime_secs = Some(9000);
    let mut addons = vec![more];
    resolve(
        &mut addons,
        &mut vec![],
        vec![lutris("42", "x", None)],
        &[Source::Lutris],
        &[],
        &[],
        &[kept("shop", "lutris", "42")],
    );
    assert_eq!(addons[0].playtime_secs, Some(9000));
    let mut addons = vec![addon_game("shop:1", claim(Source::Lutris, "42", None))];
    resolve(
        &mut addons,
        &mut vec![],
        vec![lutris("42", "x", None)],
        &[Source::Lutris],
        &[],
        &[],
        &[kept("shop", "lutris", "42")],
    );
    assert_eq!(addons[0].playtime_secs, Some(3600));
}

#[test]
fn a_claim_on_a_library_that_did_not_scan_waits() {
    let mut addons = vec![addon_game("shop:1", claim(Source::Lutris, "RJ1", Some("dlsite"))), addon_game("x:2", None)];
    let old = [kept("shop", "lutris", "42"), kept("other", "lutris", "7")];
    let r = resolve(&mut addons, &mut vec![], vec![], &[Source::Steam], &[], &old, &[]);
    assert_eq!(r.kept, [kept("shop", "lutris", "42")], "its claim stays");
    assert_eq!(r.waiting, [0]);
    assert!(addons[0].absorbs.is_empty());
    let mut db = crate::db::Db::open_memory().unwrap();
    let mut row = lutris("42", "x", None);
    row.source = Source::Addon;
    row.source_id = "shop:1".into();
    db.merge_scan(&[row], &[Source::Addon]).unwrap();
    keep_stored(&mut addons[0], &db.load_all().unwrap()[0]);
    assert!(addons[0].installed);
    assert_eq!(addons[0].launch, lutris("42", "", None).launch, "still starts the way it did");
    assert_eq!(addons[0].install_dir.as_deref(), Some(Path::new("/games/42")));
}

#[test]
fn the_first_claim_wins_and_a_game_not_listed_folds_only_by_its_own_id() {
    let mut listed = vec![lutris("42", "One", None)];
    let mut addons = vec![
        addon_game("a:1", claim(Source::Lutris, "42", None)),
        addon_game("b:1", claim(Source::Lutris, "42", None)),
        addon_game("a:2", claim(Source::Lutris, "50", None)),
        addon_game("a:3", claim(Source::Lutris, "RJ9", Some("dlsite"))),
        addon_game("a:4", claim(Source::Steam, "60", None)),
    ];
    let r = resolve(&mut addons, &mut listed, vec![], &[Source::Lutris], &[], &[], &[]);
    assert_eq!(addons[0].absorbs.len(), 1);
    assert!(addons[1].absorbs.is_empty(), "already claimed by the first");
    assert!(!addons[1].installed);
    assert_eq!(
        addons[2].absorbs,
        [(Source::Lutris, "50".to_string())],
        "Lutris scanned fine without it: the row it left behind folds"
    );
    assert!(addons[3].absorbs.is_empty(), "a store id can only be matched to a listed game");
    assert!(addons[4].absorbs.is_empty(), "Steam didn't scan: its rows wait");
    assert_eq!(r.kept.len(), 1);
    assert_eq!(r.folded_now, [kept("a", "lutris", "50")], "remembered once its row folds");
    assert_eq!(r.waiting, [4]);

    // A library the user switched off: the claim ends instead of waiting.
    let mut addons = vec![addon_game("a:1", claim(Source::Lutris, "42", None))];
    let r = resolve(&mut addons, &mut vec![], vec![], &[], &[Source::Lutris], &[kept("a", "lutris", "42")], &[]);
    assert!(r.kept.is_empty() && r.waiting.is_empty() && addons[0].absorbs.is_empty());
    assert!(!addons[0].installed, "the add-on's own entry again");
}

// ----- the whole scan -----

/// A Lutris `pga.db` with games (id, name, service, service_id, playtime hours).
fn lutris_db(home: &Path, rows: &[(i64, &str, &str, &str, f64)]) {
    let path = home.join(".local/share/lutris/pga.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, runner TEXT, platform TEXT, \
         installed INTEGER, playtime REAL, lastplayed INTEGER, directory TEXT, service TEXT, service_id TEXT)",
    )
    .unwrap();
    for (id, name, service, sid, hours) in rows {
        conn.execute(
            "INSERT INTO games (id, name, slug, runner, installed, playtime, directory, service, service_id) \
             VALUES (?1, ?2, ?3, 'wine', 1, ?4, '/games/x', ?5, ?6)",
            rusqlite::params![id, name, format!("slug-{id}"), hours, service, sid],
        )
        .unwrap();
    }
}

/// A contract `contract` library add-on `shop` whose `list` prints `games`.
fn shop(data: &Path, contract: u32, games: &str) {
    let dir = data.join("addons/shop");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("addon.toml"),
        format!(
            "contract = {contract}\nid = \"shop\"\nname = \"Shop\"\nkind = \"library\"\n\
             capabilities = [\"library\"]\nexec = \"main.sh\"\n"
        ),
    )
    .unwrap();
    crate::test_support::write_exe(&dir.join("main.sh"), format!("#!/bin/sh\ncat <<'EOF'\n{games}\nEOF\n"));
}

const CLAIMING: &str = r#"{"games":[{"id":"RJ1","name":"Shop Game","installed":false,
  "same_as":{"source":"Lutris","service":"DLsite","id":"RJ1"}}]}"#;

fn scan(db: &mut crate::db::Db, home: &Path, data: &Path, on: bool) -> crate::scan::ScanReport {
    let mut ctx = crate::scan::desktop::test_support::ctx(home);
    ctx.data_dir = data.to_path_buf();
    if on {
        ctx.addons.enabled = vec!["shop".into()];
    }
    crate::app::scan_into_library(db, &ctx, |_| {}).unwrap().0
}

fn names(db: &crate::db::Db) -> Vec<String> {
    let mut v: Vec<String> =
        db.load_all().unwrap().into_iter().map(|g| format!("{}:{}", g.source.key(), g.source_id)).collect();
    v.sort();
    v
}

#[test]
fn an_add_on_claims_a_game_lutris_installed_from_its_store() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, data) = (tmp.path().join("home"), tmp.path().join("data"));
    lutris_db(&home, &[(42, "Lutris Copy", "dlsite", "RJ1", 2.0), (7, "Other", "", "", 0.0)]);
    let mut db = crate::db::Db::open_memory().unwrap();

    // Before the add-on: Lutris's game, which the user made a favourite and played.
    scan(&mut db, &home, &data, false);
    assert_eq!(names(&db), ["lutris:42", "lutris:7"]);
    let id = |db: &crate::db::Db, key: &str| {
        db.load_all().unwrap().into_iter().find(|g| format!("{}:{}", g.source.key(), g.source_id) == key).unwrap()
    };
    let lutris_row = id(&db, "lutris:42");
    db.set_favorite(lutris_row.id, true).unwrap();
    db.record_launch(lutris_row.id, 1_700_000_000).unwrap();

    // The add-on claims it: one game, the add-on's, with what the user gave the Lutris row.
    shop(&data, 2, CLAIMING);
    let report = scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);
    let g = id(&db, "addon:shop:RJ1");
    assert!(g.favorite);
    assert_eq!(g.playtime_secs, 7200, "Lutris's hours, once");
    assert_eq!(g.play_count, 1);
    assert!(g.installed, "installed through Lutris");
    assert!(
        matches!(&g.launch, Some(LaunchSpec::Command { program, args, .. }) if program == "lutris" && args == &["lutris:rungameid/42"])
    );
    assert!(!report.games.iter().any(|g| g.source == Source::Lutris && g.source_id == "42"));
    let lutris_found = report.per_source.iter().find(|(s, _)| *s == Source::Lutris).unwrap().1.found;
    assert_eq!(lutris_found, 1);

    // Scanned again: the Lutris game stays out, and its hours aren't counted twice.
    scan(&mut db, &home, &data, true);
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);
    let again = id(&db, "addon:shop:RJ1");
    assert_eq!(again.playtime_secs, 7200);
    assert_eq!(again.id, g.id);

    // The add-on drops the claim: Lutris's game comes back; claiming it again counts nothing twice.
    shop(&data, 2, r#"{"games":[{"id":"RJ1","name":"Shop Game","installed":false}]}"#);
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:42", "lutris:7"]);
    shop(&data, 2, CLAIMING);
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);
    let back = id(&db, "addon:shop:RJ1");
    assert_eq!(back.playtime_secs, 7200, "claimed again: its hours aren't counted twice");
    assert_eq!(back.play_count, 1);

    // Lutris can't be read for a while: the game stays claimed, installed and started through
    // Lutris, and doesn't come back next to it once Lutris can be read again.
    let pga = home.join(".local/share/lutris/pga.db");
    let good = std::fs::read(&pga).unwrap();
    std::fs::write(&pga, "not a database").unwrap();
    scan(&mut db, &home, &data, true);
    let waiting = id(&db, "addon:shop:RJ1");
    assert!(waiting.installed);
    assert_eq!(waiting.launch, again.launch);
    std::fs::write(&pga, good).unwrap();
    let report = scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);
    assert_eq!(report.per_source.iter().find(|(s, _)| *s == Source::Lutris).unwrap().1.found, 1);

    // An older Lodestar listed Lutris's game again: a local rescan leaves its row as it is
    // (not missing), and the next full scan folds it without counting its hours twice.
    let mut row = crate::scan::lutris::scan(&crate::scan::desktop::test_support::ctx(&home)).unwrap();
    row.retain(|g| g.source_id == "42");
    db.merge_scan(&row, &[]).unwrap();
    let mut local = crate::scan::desktop::test_support::ctx(&home);
    local.data_dir = data.clone();
    local.addons.enabled = vec!["shop".into()];
    local.config.disabled_sources.push(Source::Addon.key().into());
    crate::app::scan_into_library(&mut db, &local, |_| {}).unwrap();
    let ghost = id(&db, "lutris:42");
    assert!(ghost.installed && ghost.missing.is_none(), "{ghost:?}");
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);
    assert_eq!(id(&db, "addon:shop:RJ1").playtime_secs, 7200);

    // A rescan of the local libraries only (add-ons left out) keeps it out too.
    let mut local = crate::scan::desktop::test_support::ctx(&home);
    local.data_dir = data.clone();
    local.addons.enabled = vec!["shop".into()];
    local.config.disabled_sources.push(Source::Addon.key().into());
    crate::app::scan_into_library(&mut db, &local, |_| {}).unwrap();
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:7"]);

    // Switched off: Lutris's game is back.
    scan(&mut db, &home, &data, false);
    assert!(names(&db).contains(&"lutris:42".to_string()), "{:?}", names(&db));
}

#[test]
fn a_contract_1_add_on_and_a_failed_add_on_pass_claim_nothing_new() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, data) = (tmp.path().join("home"), tmp.path().join("data"));
    lutris_db(&home, &[(42, "Lutris Copy", "dlsite", "RJ1", 0.0)]);
    let mut db = crate::db::Db::open_memory().unwrap();
    shop(&data, 1, CLAIMING);
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1", "lutris:42"], "contract 1: same_as was never read");

    shop(&data, 2, CLAIMING);
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1"]);
    // The add-on breaks: its game stays as it was, and so does its claim.
    crate::test_support::write_exe(&data.join("addons/shop/main.sh"), "#!/bin/sh\nexit 3\n");
    scan(&mut db, &home, &data, true);
    assert_eq!(names(&db), ["addon:shop:RJ1"]);
}
