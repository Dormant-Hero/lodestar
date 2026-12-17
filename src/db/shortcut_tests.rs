//! Rows of shortcuts that a scan now drops as duplicates (`Db::merge_scan_with_shortcuts`).
//! Before 0.17.2 a `.desktop` shortcut that starts a Faugus game was listed as a game of its own;
//! those rows must fold into the real game instead of staying behind as missing games.

use super::*;
use crate::library::user::{self, UserCollection};

fn sg(src: Source, id: &str, name: &str) -> ScannedGame {
    ScannedGame::new(src, id, name)
}

fn shortcut(id: &str, name: &str, into: (Source, &str)) -> ScannedGame {
    let mut g = sg(Source::Desktop, id, name);
    g.duplicate_of = Some((into.0, into.1.to_string()));
    g
}

fn row<'a>(all: &'a [Game], src: Source, sid: &str) -> Option<&'a Game> {
    all.iter().find(|g| g.source == src && g.source_id == sid)
}

/// What a scan hands the library: the scanned games with the duplicates dropped, and the
/// dropped shortcuts.
fn merge(db: &mut Db, mut games: Vec<ScannedGame>, ok: &[Source]) -> MergeStats {
    let dropped = crate::scan::dedupe(&mut games);
    db.merge_scan_with_shortcuts(&games, ok, &dropped).unwrap()
}

const BOTH: [Source; 2] = [Source::Faugus, Source::Desktop];

/// The library as the bug left it: the Faugus game and its shortcut, both as games.
fn bug_era(db: &mut Db) -> (GameId, GameId) {
    let scan = [
        sg(Source::Faugus, "fl-2026", "Football Life 2026"),
        sg(Source::Desktop, "fl-2026.desktop", "Football Life 2026"),
        sg(Source::Desktop, "runelite.desktop", "RuneLite"),
    ];
    db.merge_scan(&scan, &BOTH).unwrap();
    let all = db.load_all().unwrap();
    (row(&all, Source::Faugus, "fl-2026").unwrap().id, row(&all, Source::Desktop, "fl-2026.desktop").unwrap().id)
}

fn fixed_scan() -> Vec<ScannedGame> {
    vec![
        sg(Source::Faugus, "fl-2026", "Football Life 2026"),
        shortcut("fl-2026.desktop", "Football Life 2026", (Source::Faugus, "fl-2026")),
        sg(Source::Desktop, "runelite.desktop", "RuneLite"),
    ]
}

#[test]
fn shortcut_row_folds_into_the_game_it_starts() {
    let mut db = Db::open_memory().unwrap();
    let (game, dup) = bug_era(&mut db);
    db.set_play_stats(game, 3600, 3, Some(1_700_000_000)).unwrap();
    db.set_tags(game, &["sport".into()]).unwrap();
    // What the user did on the shortcut's row while it was listed.
    db.set_play_stats(dup, 600, 1, Some(1_700_500_000)).unwrap();
    db.set_favorite(dup, true).unwrap();
    db.set_tags(dup, &["sport".into(), "online".into()]).unwrap();
    db.set_rating(dup, Some(4)).unwrap();
    db.set_user_art_slot(dup, |a| a.hero = Some("/art/user/2/hero.jpg".into())).unwrap();
    db.set_edits(dup, &UserEdits { developer: Some("PES Patch Team".into()), ..Default::default() }).unwrap();
    user::save(&db, &[UserCollection { id: 1, name: "Football".into(), games: vec![dup], rule: None }]);

    let s = merge(&mut db, fixed_scan(), &BOTH);
    assert_eq!((s.removed, s.missing), (1, 0), "{s:?}");
    let all = db.load_all().unwrap();
    assert!(row(&all, Source::Desktop, "fl-2026.desktop").is_none(), "no missing copy left");
    let g = row(&all, Source::Faugus, "fl-2026").unwrap();
    assert_eq!(g.id, game);
    assert_eq!((g.playtime_secs, g.play_count, g.last_played), (4200, 4, Some(1_700_500_000)));
    assert!(g.favorite);
    assert_eq!(g.tags, ["sport", "online"]);
    assert_eq!(g.user_rating, Some(4));
    assert_eq!(g.art.hero.as_deref(), Some(std::path::Path::new("/art/user/2/hero.jpg")));
    assert_eq!(g.meta.developer.as_deref(), Some("PES Patch Team"));
    assert_eq!(user::load(&db)[0].games, [game], "the collection follows");
    assert!(row(&all, Source::Desktop, "runelite.desktop").is_some_and(|g| g.missing.is_none()));

    // The next scan finds nothing left to fold.
    let s = merge(&mut db, fixed_scan(), &BOTH);
    assert_eq!((s.removed, s.missing), (0, 0));
    assert_eq!(db.load_all().unwrap().len(), 2);
}

/// The 0.17.2 scan already marked the shortcut's row missing: the following scan folds it.
#[test]
fn shortcut_row_already_marked_missing_folds_too() {
    let mut db = Db::open_memory().unwrap();
    let (game, dup) = bug_era(&mut db);
    db.set_user_art_slot(dup, |a| a.logo = Some("/art/user/2/logo.png".into())).unwrap();
    // A scan that drops the shortcut but doesn't fold it (as 0.17.2 did).
    let mut games = fixed_scan();
    crate::scan::dedupe(&mut games);
    db.merge_scan(&games, &BOTH).unwrap();
    assert!(db.get(dup).unwrap().unwrap().missing.is_some());

    merge(&mut db, fixed_scan(), &BOTH);
    assert!(db.get(dup).unwrap().is_none());
    let g = db.get(game).unwrap().unwrap();
    assert_eq!(g.art.logo.as_deref(), Some(std::path::Path::new("/art/user/2/logo.png")));
}

/// Hiding the extra copy was how the user tidied the list: the real game stays visible.
#[test]
fn hiding_the_shortcut_does_not_hide_the_game() {
    let mut db = Db::open_memory().unwrap();
    let (game, dup) = bug_era(&mut db);
    db.set_hidden(dup, true).unwrap();
    merge(&mut db, fixed_scan(), &BOTH);
    assert!(db.get(dup).unwrap().is_none());
    assert!(!db.get(game).unwrap().unwrap().hidden);
}

/// A desktop game whose `.desktop` file is really gone stays a missing game (the user decides in
/// Settings → Libraries → Missing games), even when it was a shortcut once.
#[test]
fn shortcut_whose_file_is_gone_stays_missing() {
    let mut db = Db::open_memory().unwrap();
    let (game, dup) = bug_era(&mut db);
    db.set_favorite(dup, true).unwrap();
    let s = merge(
        &mut db,
        vec![sg(Source::Faugus, "fl-2026", "Football Life 2026"), sg(Source::Desktop, "runelite.desktop", "RuneLite")],
        &BOTH,
    );
    assert_eq!((s.removed, s.missing), (0, 1));
    let g = db.get(dup).unwrap().unwrap();
    assert!(g.missing.is_some() && g.favorite);
    assert!(!db.get(game).unwrap().unwrap().favorite, "nothing moved");
}

/// The game's library failed to scan: its old rows stay as they were and nothing is matched
/// against them, so the shortcut's row isn't folded.
#[test]
fn shortcut_into_a_library_that_failed_is_left_alone() {
    let mut db = Db::open_memory().unwrap();
    let (game, dup) = bug_era(&mut db);
    db.set_favorite(dup, true).unwrap();
    let dropped = [DroppedShortcut {
        shortcut: (Source::Desktop, "fl-2026.desktop".into()),
        target: (Source::Faugus, "fl-2026".into()),
    }];
    let games = [sg(Source::Desktop, "runelite.desktop", "RuneLite")];
    db.merge_scan_with_shortcuts(&games, &[Source::Desktop], &dropped).unwrap();
    assert!(db.get(dup).unwrap().is_some_and(|g| g.favorite));
    assert!(!db.get(game).unwrap().unwrap().favorite);
}

/// Heroic shortcuts name the app; the game is stored as an Epic (GOG, Amazon) game.
#[test]
fn heroic_shortcut_folds_into_the_epic_game() {
    let mut db = Db::open_memory().unwrap();
    let stores = [Source::Epic, Source::Gog, Source::Amazon, Source::Heroic, Source::Desktop];
    db.merge_scan(&[sg(Source::Epic, "Hades", "Hades"), sg(Source::Desktop, "hades.desktop", "Hades")], &stores)
        .unwrap();
    let all = db.load_all().unwrap();
    let (epic, dup) =
        (row(&all, Source::Epic, "Hades").unwrap().id, row(&all, Source::Desktop, "hades.desktop").unwrap().id);
    db.set_favorite(dup, true).unwrap();

    merge(
        &mut db,
        vec![sg(Source::Epic, "Hades", "Hades"), shortcut("hades.desktop", "Hades", (Source::Heroic, "Hades"))],
        &stores,
    );
    assert!(db.get(dup).unwrap().is_none());
    assert!(db.get(epic).unwrap().unwrap().favorite);
}

/// A shortcut into a game its library knows only as not installed (left out of the scan): the
/// shortcut's row still folds into that game's row.
#[test]
fn shortcut_into_an_uninstalled_game_folds_into_its_row() {
    let mut db = Db::open_memory().unwrap();
    let stores = [Source::Epic, Source::Gog, Source::Amazon, Source::Heroic, Source::Desktop];
    db.merge_scan(
        &[
            sg(Source::Epic, "Hades", "Hades"),
            sg(Source::Epic, "Sugar", "Rocket League"),
            sg(Source::Desktop, "hades.desktop", "Hades"),
        ],
        &stores,
    )
    .unwrap();
    let all = db.load_all().unwrap();
    let (epic, dup) =
        (row(&all, Source::Epic, "Hades").unwrap().id, row(&all, Source::Desktop, "hades.desktop").unwrap().id);
    db.add_playtime(dup, 90).unwrap();
    // Hades was uninstalled: Heroic no longer lists it, the scan drops its shortcut as stale.
    let dropped = [DroppedShortcut {
        shortcut: (Source::Desktop, "hades.desktop".into()),
        target: (Source::Heroic, "Hades".into()),
    }];
    db.merge_scan_with_shortcuts(&[sg(Source::Epic, "Sugar", "Rocket League")], &stores, &dropped).unwrap();
    assert!(db.get(dup).unwrap().is_none());
    let g = db.get(epic).unwrap().unwrap();
    assert_eq!(g.playtime_secs, 90);
    assert!(!g.installed && g.missing.is_none());
}

fn steam_game(appid: &str, name: &str, playtime: u64) -> ScannedGame {
    let mut g = sg(Source::Steam, appid, name);
    g.playtime_secs = Some(playtime);
    g
}

/// A Steam game Lutris lists (its Steam source): Lutris starts it through Steam.
fn lutris_steam_game(id: &str, appid: &str, name: &str, playtime: u64) -> ScannedGame {
    let mut g = sg(Source::Lutris, id, name);
    g.duplicate_of = Some((Source::Steam, appid.into()));
    g.playtime_secs = Some(playtime);
    g
}

/// Older versions listed a Steam game Lutris lists twice. The next scan folds the Lutris row into
/// the Steam game: what the user set moves, and the hours aren't counted twice (Lutris started
/// the game through Steam, which counted them too), not even when Steam leaves the game out for a
/// scan, its Lutris row comes back, and the following scan folds it again.
#[test]
fn a_lutris_row_of_a_steam_game_folds_into_it_with_its_hours_once() {
    let ok = [Source::Steam, Source::Lutris, Source::Desktop];
    let mut db = Db::open_memory().unwrap();
    let mut listed_twice = lutris_steam_game("8", "100", "Hades", 36_000);
    listed_twice.duplicate_of = None;
    db.merge_scan(&[steam_game("100", "Hades", 36_000), listed_twice], &ok).unwrap();
    let all = db.load_all().unwrap();
    let (game, dup) = (row(&all, Source::Steam, "100").unwrap().id, row(&all, Source::Lutris, "8").unwrap().id);
    db.set_play_stats(dup, 36_000, 3, Some(1_700_500_000)).unwrap();
    db.set_favorite(dup, true).unwrap();
    db.set_tags(dup, &["roguelike".into()]).unwrap();
    db.set_rating(dup, Some(5)).unwrap();
    user::save(&db, &[UserCollection { id: 1, name: "Evenings".into(), games: vec![dup], rule: None }]);

    let both = || vec![steam_game("100", "Hades", 36_000), lutris_steam_game("8", "100", "Hades", 18_000)];
    let s = merge(&mut db, both(), &ok);
    assert_eq!((s.removed, s.missing), (1, 0), "{s:?}");
    assert!(db.get(dup).unwrap().is_none());
    let g = db.get(game).unwrap().unwrap();
    assert_eq!((g.playtime_secs, g.play_count, g.last_played), (36_000, 3, Some(1_700_500_000)));
    assert!(g.favorite);
    assert_eq!(g.tags, ["roguelike"]);
    assert_eq!(g.user_rating, Some(5));
    assert_eq!(user::load(&db)[0].games, [game], "the collection follows");

    for _ in 0..2 {
        // Steam's library drive isn't mounted for a scan: Lutris's entry stays for that scan.
        merge(&mut db, vec![lutris_steam_game("8", "100", "Hades", 18_000)], &ok);
        assert!(db.load_all().unwrap().iter().any(|g| g.source == Source::Lutris));
        merge(&mut db, both(), &ok);
        assert_eq!(db.load_all().unwrap().len(), 1);
        assert_eq!(db.get(game).unwrap().unwrap().playtime_secs, 36_000);
    }
}

/// A `.desktop` file that starts a Steam game starts it through Steam: the hours Lodestar
/// counted on the shortcut's row are among Steam's own.
#[test]
fn a_steam_shortcuts_row_brings_no_extra_hours() {
    let ok = [Source::Steam, Source::Desktop];
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(&[steam_game("100", "Hades", 7_200), sg(Source::Desktop, "hades.desktop", "Hades")], &ok).unwrap();
    let all = db.load_all().unwrap();
    let (game, dup) =
        (row(&all, Source::Steam, "100").unwrap().id, row(&all, Source::Desktop, "hades.desktop").unwrap().id);
    db.add_playtime(dup, 3_600).unwrap();
    db.set_favorite(dup, true).unwrap();
    merge(
        &mut db,
        vec![steam_game("100", "Hades", 7_200), shortcut("hades.desktop", "Hades", (Source::Steam, "100"))],
        &ok,
    );
    assert!(db.get(dup).unwrap().is_none());
    let g = db.get(game).unwrap().unwrap();
    assert_eq!(g.playtime_secs, 7_200);
    assert!(g.favorite);
}

/// Lutris's own desktop shortcut (`lutris:rungameid/8`) into a Steam game Lutris lists starts the
/// Steam game. A row it has from an earlier scan folds into the Steam game, also when the scan
/// names the Lutris game as its target and the Lutris game's row is gone already.
#[test]
fn a_lutris_shortcut_into_a_steam_game_folds_into_the_steam_game() {
    let ok = [Source::Steam, Source::Lutris, Source::Desktop];
    let lutris_shortcut = || shortcut("net.lutris.hades-8.desktop", "Hades", (Source::Lutris, "8"));
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(
        &[steam_game("100", "Hades", 7_200), sg(Source::Desktop, "net.lutris.hades-8.desktop", "Hades")],
        &ok,
    )
    .unwrap();
    let all = db.load_all().unwrap();
    let (game, dup) = (
        row(&all, Source::Steam, "100").unwrap().id,
        row(&all, Source::Desktop, "net.lutris.hades-8.desktop").unwrap().id,
    );
    db.set_favorite(dup, true).unwrap();

    let s = merge(
        &mut db,
        vec![steam_game("100", "Hades", 7_200), lutris_steam_game("8", "100", "Hades", 0), lutris_shortcut()],
        &ok,
    );
    assert_eq!((s.removed, s.missing), (1, 0), "{s:?}");
    assert!(db.get(dup).unwrap().is_none());
    assert!(db.get(game).unwrap().unwrap().favorite);

    // The same through the Lutris game's own dropped entry (the shortcut's target as such).
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(
        &[steam_game("100", "Hades", 7_200), sg(Source::Desktop, "net.lutris.hades-8.desktop", "Hades")],
        &ok,
    )
    .unwrap();
    let all = db.load_all().unwrap();
    let (game, dup) = (
        row(&all, Source::Steam, "100").unwrap().id,
        row(&all, Source::Desktop, "net.lutris.hades-8.desktop").unwrap().id,
    );
    db.set_favorite(dup, true).unwrap();
    let dropped = [
        DroppedShortcut {
            shortcut: (Source::Desktop, "net.lutris.hades-8.desktop".into()),
            target: (Source::Lutris, "8".into()),
        },
        DroppedShortcut { shortcut: (Source::Lutris, "8".into()), target: (Source::Steam, "100".into()) },
    ];
    db.merge_scan_with_shortcuts(&[steam_game("100", "Hades", 7_200)], &ok, &dropped).unwrap();
    assert!(db.get(dup).unwrap().is_none());
    assert!(db.get(game).unwrap().unwrap().favorite);
}

/// Steam's scan fails: the Steam games Lutris lists can't be matched, so the scan leaves them out,
/// and the rows older versions gave them stay as they were (not marked missing, not deleted)
/// until a scan can fold them into the Steam game.
#[test]
fn a_lutris_row_of_a_steam_game_stays_while_steams_scan_fails() {
    let mut db = Db::open_memory().unwrap();
    let all_ok = [Source::Steam, Source::Lutris];
    let listed_twice = |id: &str, name: &str| sg(Source::Lutris, id, name);
    db.merge_scan(
        &[
            steam_game("100", "Hades", 0),
            listed_twice("8", "Hades"),
            listed_twice("9", "Celeste"),
            listed_twice("10", "Osu"),
        ],
        &all_ok,
    )
    .unwrap();
    let all = db.load_all().unwrap();
    let (fav, plain) = (row(&all, Source::Lutris, "8").unwrap().id, row(&all, Source::Lutris, "9").unwrap().id);
    db.set_favorite(fav, true).unwrap();

    let report = crate::scan::ScanReport {
        games: vec![sg(Source::Lutris, "10", "Osu")],
        ok_sources: vec![Source::Lutris],
        left_alone: vec![(Source::Lutris, "8".into()), (Source::Lutris, "9".into())],
        ..Default::default()
    };
    let s = db.merge_report(&report).unwrap();
    assert_eq!((s.removed, s.missing, s.uninstalled), (0, 0, 0), "{s:?}");
    for id in [fav, plain] {
        let g = db.get(id).unwrap().unwrap();
        assert!(g.installed && g.missing.is_none(), "{g:?}");
    }
    assert!(db.get(fav).unwrap().unwrap().favorite);
}

/// The scan folds an older Lutris row of a Steam game into the Steam game. A new Lutris entry with
/// the same name in that scan (a second install, through Wine) is another game: it gets a row of
/// its own and none of the user's data, which goes to the Steam game.
#[test]
fn a_new_lutris_entry_with_the_same_name_doesnt_take_the_steam_games_lutris_row() {
    let ok = [Source::Steam, Source::Lutris];
    let mut db = Db::open_memory().unwrap();
    let mut listed_twice = lutris_steam_game("8", "100", "Hades", 7_200);
    listed_twice.duplicate_of = None;
    db.merge_scan(&[steam_game("100", "Hades", 0), listed_twice], &ok).unwrap();
    let all = db.load_all().unwrap();
    let (game, dup) = (row(&all, Source::Steam, "100").unwrap().id, row(&all, Source::Lutris, "8").unwrap().id);
    db.set_favorite(dup, true).unwrap();

    let wine_install = sg(Source::Lutris, "12", "Hades");
    let s = merge(
        &mut db,
        vec![steam_game("100", "Hades", 0), lutris_steam_game("8", "100", "Hades", 7_200), wine_install],
        &ok,
    );
    assert_eq!((s.added, s.removed, s.missing), (1, 1, 0), "{s:?}");
    assert!(db.get(dup).unwrap().is_none());
    let all = db.load_all().unwrap();
    let steam = row(&all, Source::Steam, "100").unwrap();
    assert_eq!(steam.id, game);
    assert!(steam.favorite);
    assert_eq!(steam.playtime_secs, 7_200);
    let wine = row(&all, Source::Lutris, "12").unwrap();
    assert_ne!(wine.id, dup, "a new row, not the Steam game's old Lutris row");
    assert!(!wine.favorite);
    assert_eq!(wine.playtime_secs, 0);
}
