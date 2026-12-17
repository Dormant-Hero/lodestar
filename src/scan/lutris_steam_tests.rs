//! Lutris's Steam games end to end: whole scans (`run_all`, `app::scan_into_library`) over a
//! home with Steam, Lutris's `pga.db` and desktop shortcuts. A Steam game Lutris lists is the
//! Steam library's game: it shows once, as the Steam game, and what the user set on its Lutris
//! copy moves to it. Nothing that isn't the same game merges, and nothing the user set is lost.

use super::desktop::test_support::{ctx, fixture};
use super::*;
use crate::db::Db;
use crate::model::{Art, CompletionStatus, ScannedGame, UserEdits};
use std::path::{Path, PathBuf};

/// Lutris 8 is Steam's Hades (the Steam runner, from Lutris's Steam source); Lutris 9 is a Steam
/// game Lutris runs through Wine, a second install of its own.
const LUTRIS: &str = "INSERT INTO games (id, name, slug, platform, runner, installed, service, service_id, playtime)
     VALUES (8, 'Hades', 'hades', 'Linux', 'steam', 1, 'steam', '100', 2.0),
            (9, 'Wine Game', 'wine-game', 'Windows', 'wine', 1, 'steam', '220', 1.0);";

/// Lutris's `pga.db` with the fixture's schema and `rows`.
fn pga(home: &Path, rows: &str) {
    let p = home.join(".local/share/lutris/pga.db");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&p);
    let conn = rusqlite::Connection::open(&p).unwrap();
    conn.execute_batch(&std::fs::read_to_string(fixture("lutris/schema.sql")).unwrap()).unwrap();
    conn.execute_batch(rows).unwrap();
}

fn steamapps(home: &Path) -> PathBuf {
    home.join(".local/share/Steam/steamapps")
}

fn set_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    if dir.exists() {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// Steam with Hades (app 100) installed.
fn steam_ok(home: &Path) {
    let sa = steamapps(home);
    set_mode(&sa, 0o755);
    let _ = std::fs::remove_dir_all(home.join(".local/share/Steam"));
    std::fs::create_dir_all(sa.join("common/Hades")).unwrap();
    std::fs::write(
        sa.join("appmanifest_100.acf"),
        "\"AppState\"\n{\n\"appid\" \"100\"\n\"name\" \"Hades\"\n\"installdir\" \"Hades\"\n\"StateFlags\" \"4\"\n}\n",
    )
    .unwrap();
}

/// Steam is there but `steamapps` can't be read: Steam's scan fails.
fn steam_failing(home: &Path) {
    steam_ok(home);
    set_mode(&steamapps(home), 0o000);
}

/// Makes `steamapps` readable again when a test ends, so its temporary home can be removed.
struct Readable(PathBuf);

impl Drop for Readable {
    fn drop(&mut self) {
        set_mode(&steamapps(&self.0), 0o755);
    }
}

/// Lutris's own menu shortcut into its game 8, and a Steam shortcut into Hades.
fn shortcuts(home: &Path) {
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(
        apps.join("net.lutris.hades-8.desktop"),
        "[Desktop Entry]\nType=Application\nName=Hades\nExec=env LUTRIS_SKIP_INIT=1 lutris lutris:rungameid/8\nCategories=Game;\n",
    )
    .unwrap();
    std::fs::write(
        apps.join("hades-steam.desktop"),
        "[Desktop Entry]\nType=Application\nName=Hades\nExec=steam steam://rungameid/100\nCategories=Game;\n",
    )
    .unwrap();
}

/// A home with Steam (working), Lutris and the shortcuts.
fn home() -> (tempfile::TempDir, Readable) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    pga(home, LUTRIS);
    steam_ok(home);
    shortcuts(home);
    let readable = Readable(home.to_path_buf());
    (tmp, readable)
}

/// Steam, Lutris and Desktop scan, except the libraries in `off`.
fn scan_ctx(home: &Path, off: &[Source]) -> ScanContext {
    let mut c = ctx(home);
    c.config.disabled_sources = Source::ALL
        .iter()
        .filter(|s| !matches!(s, Source::Steam | Source::Lutris | Source::Desktop) || off.contains(s))
        .map(|s| s.key().to_string())
        .collect();
    c
}

fn key(s: Source, id: &str) -> String {
    format!("{}:{id}", s.key())
}

fn keys(games: &[ScannedGame]) -> Vec<String> {
    let mut v: Vec<String> = games.iter().map(|g| key(g.source, &g.source_id)).collect();
    v.sort();
    v
}

fn found(r: &ScanReport, s: Source) -> usize {
    r.per_source.iter().find(|(src, _)| *src == s).unwrap().1.found
}

fn left_alone(r: &ScanReport) -> Vec<String> {
    let mut v: Vec<String> = r.left_alone.iter().map(|(s, id)| key(*s, id)).collect();
    v.sort();
    v
}

fn scan_db(db: &mut Db, home: &Path, off: &[Source]) -> ScanReport {
    crate::app::scan_into_library(db, &scan_ctx(home, off), |_| {}).unwrap().0
}

/// The library's rows by key.
fn rows(db: &Db) -> Vec<(String, crate::model::Game)> {
    let mut v: Vec<_> = db.load_all().unwrap().into_iter().map(|g| (key(g.source, &g.source_id), g)).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn row_keys(db: &Db) -> Vec<String> {
    rows(db).into_iter().map(|(k, _)| k).collect()
}

fn game(db: &Db, s: Source, id: &str) -> crate::model::Game {
    let k = key(s, id);
    rows(db).into_iter().find(|(r, _)| *r == k).unwrap_or_else(|| panic!("no row {k}: {:?}", row_keys(db))).1
}

/// The library an older version left: Steam's Hades and Lutris's copy of it, both as games.
fn listed_twice(db: &mut Db) -> (i64, i64) {
    let mut lutris = ScannedGame::new(Source::Lutris, "8", "Hades");
    lutris.playtime_secs = Some(7_200);
    let steam = ScannedGame::new(Source::Steam, "100", "Hades");
    db.merge_scan(&[steam, lutris], &[Source::Steam, Source::Lutris]).unwrap();
    (game(db, Source::Steam, "100").id, game(db, Source::Lutris, "8").id)
}

#[test]
fn a_steam_game_lutris_lists_shows_once_as_the_steam_game() {
    let (tmp, _r) = home();
    let r = run_all(&scan_ctx(tmp.path(), &[]));
    assert_eq!(keys(&r.games), [key(Source::Lutris, "9"), key(Source::Steam, "100")]);
    let mut dropped: Vec<String> = r
        .dropped_shortcuts
        .iter()
        .map(|d| format!("{} > {}", key(d.shortcut.0, &d.shortcut.1), key(d.target.0, &d.target.1)))
        .collect();
    dropped.sort();
    assert_eq!(
        dropped,
        [
            "desktop:hades-steam.desktop > steam:100",
            "desktop:net.lutris.hades-8.desktop > steam:100",
            "lutris:8 > steam:100"
        ]
    );
    assert!(r.left_alone.is_empty());
    // Each library counts the games it lists as its own.
    assert_eq!((found(&r, Source::Steam), found(&r, Source::Lutris), found(&r, Source::Desktop)), (1, 1, 0));
}

/// Steam's scan fails: the entries that are Steam's games are left out (the Steam rows from
/// before stay), and they don't count for Lutris or Desktop either.
#[test]
fn while_steams_scan_fails_its_games_lutris_lists_are_left_out() {
    let (tmp, _r) = home();
    steam_failing(tmp.path());
    let r = run_all(&scan_ctx(tmp.path(), &[]));
    assert!(r.per_source.iter().any(|(s, x)| *s == Source::Steam && x.error.is_some()), "{:?}", r.per_source);
    assert_eq!(keys(&r.games), [key(Source::Lutris, "9")]);
    assert_eq!(left_alone(&r), ["desktop:hades-steam.desktop", "desktop:net.lutris.hades-8.desktop", "lutris:8"]);
    assert_eq!((found(&r, Source::Lutris), found(&r, Source::Desktop)), (1, 0));
}

/// Lutris holds only Steam's Hades and Steam's scan fails. Its row from before shows as a Lutris
/// game meanwhile, and Lutris counts it; with no row (a first scan) the game shows nowhere yet.
/// Either way Lutris doesn't say its games are listed under Steam.
#[test]
fn while_steams_scan_fails_lutris_doesnt_say_its_games_are_under_steam() {
    let (tmp, _r) = home();
    pga(
        tmp.path(),
        "INSERT INTO games (id, name, slug, platform, runner, installed, service, service_id, playtime)
         VALUES (8, 'Hades', 'hades', 'Linux', 'steam', 1, 'steam', '100', 2.0);",
    );
    steam_failing(tmp.path());
    let lutris = |r: &ScanReport| r.per_source.iter().find(|(s, _)| *s == Source::Lutris).unwrap().1.clone();

    let mut db = Db::open_memory().unwrap();
    listed_twice(&mut db);
    let r = scan_db(&mut db, tmp.path(), &[]);
    assert!(row_keys(&db).contains(&key(Source::Lutris, "8")));
    let l = lutris(&r);
    assert_eq!((l.found, l.elsewhere), (1, vec![]));

    let mut db = Db::open_memory().unwrap();
    let r = scan_db(&mut db, tmp.path(), &[]);
    assert!(row_keys(&db).is_empty());
    let l = lutris(&r);
    assert_eq!((l.found, l.elsewhere), (0, vec![]));
}

/// Lutris's menu shortcut into Hades starts the Steam game, which a fresh library lists nowhere
/// while Steam's scan fails: Desktop doesn't say it is listed under Lutris.
#[test]
fn while_steams_scan_fails_desktop_doesnt_say_its_games_are_under_lutris() {
    let (tmp, _r) = home();
    steam_failing(tmp.path());
    let mut db = Db::open_memory().unwrap();
    let r = scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9")]);
    let desktop = &r.per_source.iter().find(|(s, _)| *s == Source::Desktop).unwrap().1;
    assert_eq!((desktop.found, desktop.elsewhere.clone()), (0, vec![]));
}

/// The user hid Hades, then switched Lutris off for a while: Lutris's menu shortcut into its
/// Hades is listed as a Desktop game meanwhile, hidden, and the game stays hidden once Lutris is
/// back on.
#[test]
fn a_hidden_game_stays_hidden_while_lutris_is_off() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let steam = game(&db, Source::Steam, "100").id;
    db.set_hidden(steam, true).unwrap();

    scan_db(&mut db, tmp.path(), &[Source::Lutris]);
    assert!(game(&db, Source::Desktop, "net.lutris.hades-8.desktop").hidden);
    scan_db(&mut db, tmp.path(), &[]);
    assert!(!row_keys(&db).contains(&key(Source::Desktop, "net.lutris.hades-8.desktop")), "{:?}", row_keys(&db));
    assert!(game(&db, Source::Steam, "100").hidden);
}

/// Steam switched off: Lutris's copy is the game, and Lutris's shortcut into it starts it.
#[test]
fn without_the_steam_library_lutris_lists_the_game() {
    let (tmp, _r) = home();
    let r = run_all(&scan_ctx(tmp.path(), &[Source::Steam]));
    assert!(keys(&r.games).contains(&key(Source::Lutris, "8")), "{:?}", keys(&r.games));
    assert!(r.left_alone.is_empty());
    assert!(
        r.dropped_shortcuts
            .iter()
            .any(|d| d.shortcut.1 == "net.lutris.hades-8.desktop" && d.target == (Source::Lutris, "8".to_string()))
    );
    assert_eq!(found(&r, Source::Lutris), 2);
}

/// After the update Steam's scan fails at first: the Lutris row stays as it was, and the next
/// good scan folds it, with what the user set on it, into the Steam game.
#[test]
fn a_lutris_row_waits_for_a_good_steam_scan() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_favorite(lutris, true).unwrap();

    steam_failing(tmp.path());
    let r = scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(found(&r, Source::Lutris), 2, "the row left as it was shows as a Lutris game meanwhile");
    let g = game(&db, Source::Lutris, "8");
    assert!(g.favorite && g.installed && g.missing.is_none(), "{g:?}");

    steam_ok(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9"), key(Source::Steam, "100")]);
    let g = game(&db, Source::Steam, "100");
    assert_eq!(g.id, steam);
    assert!(g.favorite);
    assert_eq!(g.playtime_secs, 7_200);
}

/// The user tidied the two copies by hiding the Steam one: the game stays in view.
#[test]
fn hiding_the_steam_copy_doesnt_hide_the_game() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_hidden(steam, true).unwrap();
    db.set_favorite(lutris, true).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let g = game(&db, Source::Steam, "100");
    assert!(g.favorite && !g.hidden, "{g:?}");
    assert!(db.get(lutris).unwrap().is_none());
}

/// Steam's Hades and Lutris's copy, both hidden by a version before "modified" was kept
/// (`modified` empty): the fold keeps the game hidden. When Steam leaves the game out of a scan,
/// Lutris's copy is listed again, hidden as the game is, and folding it back on the next good
/// scan keeps the game hidden.
#[test]
fn a_hidden_game_stays_hidden_when_steam_leaves_it_out_once() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_hidden_many(&[steam, lutris], true).unwrap();
    db.exec_for_test("UPDATE games SET modified = NULL").unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    assert!(game(&db, Source::Steam, "100").hidden, "the fold keeps the game hidden");

    std::fs::remove_file(steamapps(tmp.path()).join("appmanifest_100.acf")).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    assert!(game(&db, Source::Lutris, "8").hidden, "the copy listed again doesn't show the game");

    steam_ok(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9"), key(Source::Steam, "100")]);
    assert!(game(&db, Source::Steam, "100").hidden);
}

/// The same with the game hidden a day ago, and Lodestar's background ProtonDB refresh writing
/// the Steam row in between: what Lodestar fetches on its own changes nothing about it.
#[test]
fn a_hidden_game_stays_hidden_after_a_protondb_refresh() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_hidden_many(&[steam, lutris], true).unwrap();
    db.exec_for_test("UPDATE games SET modified = modified - 86400, added = added - 864000").unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    assert!(game(&db, Source::Steam, "100").hidden);

    std::fs::remove_file(steamapps(tmp.path()).join("appmanifest_100.acf")).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let back = game(&db, Source::Lutris, "8");
    assert!(back.hidden);
    db.exec_for_test(&format!("UPDATE games SET added = added - 60 WHERE id = {}", back.id)).unwrap();
    let g = db.get(steam).unwrap().unwrap();
    let mut meta = g.meta.clone();
    meta.protondb = Some("gold".into());
    db.set_fetched(steam, &g.art, &meta).unwrap();

    steam_ok(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert!(db.get(back.id).unwrap().is_none());
    assert!(game(&db, Source::Steam, "100").hidden);
}

/// The user hid the Steam game long ago, and later played Lutris's copy and made it a favourite:
/// the game they had in view stays in view, a favourite.
#[test]
fn a_game_kept_in_view_through_lutris_stays_in_view() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_hidden(steam, true).unwrap();
    db.set_favorite(lutris, true).unwrap();
    db.exec_for_test(&format!(
        "UPDATE games SET added = added - 864000, modified = modified - 800000 WHERE id = {steam};
         UPDATE games SET added = added - 400000 WHERE id = {lutris};"
    ))
    .unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let g = game(&db, Source::Steam, "100");
    assert!(!g.hidden && g.favorite, "{g:?}");
}

/// Steam switched off while the game is hidden: Lutris's copy is listed, hidden as well, and the
/// game is still hidden once Steam is back on.
#[test]
fn a_hidden_game_stays_hidden_while_steam_is_off() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let steam = game(&db, Source::Steam, "100").id;
    db.set_hidden(steam, true).unwrap();
    scan_db(&mut db, tmp.path(), &[Source::Steam]);
    assert!(game(&db, Source::Lutris, "8").hidden);
    assert!(!game(&db, Source::Lutris, "9").hidden, "another game isn't hidden");
    scan_db(&mut db, tmp.path(), &[]);
    assert!(game(&db, Source::Steam, "100").hidden);
}

/// A first scan while Steam's scan fails shows Lutris's Steam games nowhere; the first good one
/// shows them as Steam games.
#[test]
fn a_first_scan_with_steam_failing_waits_for_steam() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    steam_failing(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9")]);
    steam_ok(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9"), key(Source::Steam, "100")]);
}

/// Steam switched off and on again: the Lutris copy shows while Steam is off, and what the user
/// did with it meanwhile moves to the Steam game (its hours counted once).
#[test]
fn steam_off_and_on_again() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    scan_db(&mut db, tmp.path(), &[Source::Steam]);
    let lutris = game(&db, Source::Lutris, "8");
    assert!(game(&db, Source::Steam, "100").missing.is_none(), "a library switched off keeps its rows");
    db.set_favorite(lutris.id, true).unwrap();
    db.add_playtime(lutris.id, 600).unwrap();

    scan_db(&mut db, tmp.path(), &[]);
    assert_eq!(row_keys(&db), [key(Source::Lutris, "9"), key(Source::Steam, "100")]);
    let g = game(&db, Source::Steam, "100");
    assert!(g.favorite);
    assert_eq!(g.playtime_secs, 7_800);
}

/// A row of Lutris's menu shortcut (from when Lutris was off) keeps its favourite through a
/// failed Steam scan and folds into the Steam game on the next good one.
#[test]
fn a_lutris_shortcuts_row_ends_up_on_the_steam_game() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    scan_db(&mut db, tmp.path(), &[Source::Lutris]);
    let shortcut = game(&db, Source::Desktop, "net.lutris.hades-8.desktop");
    db.set_favorite(shortcut.id, true).unwrap();

    steam_failing(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert!(db.get(shortcut.id).unwrap().is_some_and(|g| g.favorite));

    steam_ok(tmp.path());
    scan_db(&mut db, tmp.path(), &[]);
    assert!(db.get(shortcut.id).unwrap().is_none());
    assert!(game(&db, Source::Steam, "100").favorite);
}

/// A new Lutris entry with the same name as the Steam game (a GOG install through Wine) is
/// another game: the Lutris copy's data goes to the Steam game, not to it.
#[test]
fn a_second_install_with_the_same_name_gets_none_of_the_steam_games_data() {
    let (tmp, _r) = home();
    pga(
        tmp.path(),
        &format!(
            "{LUTRIS} INSERT INTO games (id, name, slug, platform, runner, installed, service, service_id, playtime) \
             VALUES (12, 'Hades', 'hades-gog', 'Windows', 'wine', 1, 'gog', '1234', 0.0);"
        ),
    );
    let mut db = Db::open_memory().unwrap();
    let (_, lutris) = listed_twice(&mut db);
    db.set_favorite(lutris, true).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let gog = game(&db, Source::Lutris, "12");
    assert_ne!(gog.id, lutris);
    assert!(!gog.favorite);
    assert_eq!(gog.playtime_secs, 0);
    let steam = game(&db, Source::Steam, "100");
    assert!(steam.favorite);
    assert_eq!(steam.playtime_secs, 7_200);
}

/// Steam leaves the game out now and then (a library drive not mounted): Lutris's copy shows for
/// that scan and folds into the Steam game again after, its hours counted once each time.
#[test]
fn steam_leaving_the_game_out_now_and_then_counts_its_hours_once() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    for _ in 0..3 {
        std::fs::remove_file(steamapps(tmp.path()).join("appmanifest_100.acf")).unwrap();
        scan_db(&mut db, tmp.path(), &[]);
        assert!(row_keys(&db).contains(&key(Source::Lutris, "8")));
        steam_ok(tmp.path());
        scan_db(&mut db, tmp.path(), &[]);
        assert!(!row_keys(&db).contains(&key(Source::Lutris, "8")));
        assert_eq!(game(&db, Source::Steam, "100").playtime_secs, 7_200);
    }
}

/// Edits and pictures on both copies: each field the Steam copy left empty is filled from the
/// Lutris copy, and the notes are kept.
#[test]
fn edits_and_pictures_on_both_copies_are_kept() {
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    db.set_edits(steam, &UserEdits { completion: Some(CompletionStatus::Playing), ..Default::default() }).unwrap();
    db.set_edits(lutris, &UserEdits { notes: "my notes".into(), ..Default::default() }).unwrap();
    db.set_user_art(steam, &Art { cover: Some("/a/steam-cover.png".into()), ..Default::default() }).unwrap();
    db.set_user_art(lutris, &Art { hero: Some("/a/lutris-hero.png".into()), ..Default::default() }).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let g = db.get(steam).unwrap().unwrap();
    assert_eq!((g.edits.notes.as_str(), g.edits.completion), ("my notes", Some(CompletionStatus::Playing)));
    assert_eq!(g.art.cover.as_deref(), Some(Path::new("/a/steam-cover.png")));
    assert_eq!(g.art.hero.as_deref(), Some(Path::new("/a/lutris-hero.png")));
    assert!(db.get(lutris).unwrap().is_none());
}

/// "Always use this" on the Lutris copy, with an action of the same name on both copies: after
/// the scan folds it, Play still starts the Lutris copy's action.
#[test]
fn always_use_this_on_the_lutris_copy_starts_the_same_action() {
    use crate::model::{GameAction, PlayChoice};
    let (tmp, _r) = home();
    let mut db = Db::open_memory().unwrap();
    let (steam, lutris) = listed_twice(&mut db);
    let modded = |p: &str| GameAction { name: "Modded".into(), path: p.into(), ..Default::default() };
    db.set_edits(steam, &UserEdits { actions: vec![modded("/steam/mod.sh")], ..Default::default() }).unwrap();
    let choice = PlayChoice { action: Some(0), action_name: "Modded".into(), ..Default::default() };
    let theirs =
        UserEdits { actions: vec![modded("/lutris/mod.sh")], play_default: Some(choice), ..Default::default() };
    db.set_edits(lutris, &theirs).unwrap();
    scan_db(&mut db, tmp.path(), &[]);
    let e = db.get(steam).unwrap().unwrap().edits;
    let i = e.play_default.as_ref().and_then(|c| c.action).unwrap();
    assert_eq!(e.actions[i].path, "/lutris/mod.sh");
}

/// How dedupe resolves entries naming other entries.
#[test]
fn entries_naming_entries() {
    let entry = |s: Source, id: &str, into: Option<(Source, &str)>| {
        let mut g = ScannedGame::new(s, id, id);
        g.duplicate_of = into.map(|(s, i)| (s, i.to_string()));
        g
    };
    let target_of = |d: &[DroppedShortcut], s: Source, id: &str| {
        d.iter().find(|x| x.shortcut == (s, id.to_string())).map(|x| key(x.target.0, &x.target.1))
    };
    // A game of its own and an entry with the same key: the game wins, and a shortcut naming
    // that key starts it.
    let mut v = vec![
        entry(Source::Desktop, "d", Some((Source::Lutris, "8"))),
        entry(Source::Lutris, "8", Some((Source::Steam, "100"))),
        entry(Source::Lutris, "8", None),
        entry(Source::Steam, "100", None),
    ];
    let d = dedupe(&mut v);
    assert_eq!(keys(&v), [key(Source::Lutris, "8"), key(Source::Steam, "100")]);
    assert_eq!(target_of(&d, Source::Desktop, "d"), Some(key(Source::Lutris, "8")));

    // A circle off the start (x > a > b > a): nothing is dropped.
    let mut v = vec![
        entry(Source::Desktop, "x", Some((Source::Lutris, "a"))),
        entry(Source::Lutris, "a", Some((Source::Faugus, "b"))),
        entry(Source::Faugus, "b", Some((Source::Lutris, "a"))),
    ];
    assert_eq!(dedupe(&mut v), []);
    assert_eq!(v.len(), 3);

    // A chain of six entries into a game: all six go into the game.
    let srcs = [Source::Desktop, Source::Lutris, Source::Faugus, Source::Bottles, Source::Itch, Source::Heroic];
    let mut v: Vec<ScannedGame> = (0..6)
        .map(|i| entry(srcs[i], "g", Some(if i < 5 { (srcs[i + 1], "g") } else { (Source::Steam, "100") })))
        .collect();
    v.push(entry(Source::Steam, "100", None));
    let d = dedupe(&mut v);
    assert_eq!(keys(&v), [key(Source::Steam, "100")]);
    assert_eq!(d.len(), 6);
    assert!(d.iter().all(|x| x.target == (Source::Steam, "100".to_string())));

    // A heroic:// shortcut names the app, which is an Epic game now.
    let mut v = vec![entry(Source::Desktop, "h", Some((Source::Heroic, "Sugar"))), entry(Source::Epic, "Sugar", None)];
    let d = dedupe(&mut v);
    assert_eq!(keys(&v), [key(Source::Epic, "Sugar")]);
    assert_eq!(target_of(&d, Source::Desktop, "h"), Some(key(Source::Epic, "Sugar")));
}
