use super::*;

fn sg(src: Source, id: &str, name: &str) -> ScannedGame {
    ScannedGame::new(src, id, name)
}

#[test]
fn merge_preserves_user_data() {
    let mut db = Db::open_memory().unwrap();
    let s = db
        .merge_scan(
            &[sg(Source::Steam, "1", "Alpha"), sg(Source::Desktop, "d1", "Beta")],
            &[Source::Steam, Source::Desktop],
        )
        .unwrap();
    assert_eq!(s.added, 2);
    let games = db.load_all().unwrap();
    let alpha = games.iter().find(|g| g.name == "Alpha").unwrap().id;
    db.set_favorite(alpha, true).unwrap();
    db.set_user_name(alpha, Some("Alpha Custom")).unwrap();
    // Rescan: alpha renamed upstream, beta gone.
    let mut a2 = sg(Source::Steam, "1", "Alpha 2");
    a2.playtime_secs = Some(100);
    let s = db.merge_scan(&[a2, sg(Source::Desktop, "d2", "Gamma")], &[Source::Steam, Source::Desktop]).unwrap();
    assert_eq!(s.updated, 1);
    assert_eq!(s.removed, 1);
    let g = db.get(alpha).unwrap().unwrap();
    assert!(g.favorite);
    assert_eq!(g.display_name(), "Alpha Custom");
    assert_eq!(g.name, "Alpha 2");
    assert_eq!(g.playtime_secs, 100);
    // Steam game disappears -> uninstalled, not deleted.
    let s = db.merge_scan(&[], &[Source::Steam]).unwrap();
    assert_eq!(s.uninstalled, 1);
    assert!(!db.get(alpha).unwrap().unwrap().installed);
}

#[test]
fn heroic_rows_move_to_their_store_source() {
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(
        &[
            sg(Source::Heroic, "Fortnite", "Fortnite"),
            sg(Source::Heroic, "1207658924", "Rayman"),
            sg(Source::Heroic, "side1", "Side"),
        ],
        &[Source::Heroic],
    )
    .unwrap();
    let rayman = db.load_all().unwrap().into_iter().find(|g| g.name == "Rayman").unwrap().id;
    db.set_favorite(rayman, true).unwrap();
    db.add_playtime(rayman, 600).unwrap();
    // The new Heroic scanner reports per-store sources with the same ids.
    let s = db
        .merge_scan(
            &[
                sg(Source::Epic, "Fortnite", "Fortnite"),
                sg(Source::Gog, "1207658924", "Rayman"),
                sg(Source::Heroic, "side1", "Side"),
            ],
            &[Source::Heroic, Source::Epic, Source::Gog, Source::Amazon],
        )
        .unwrap();
    assert_eq!(s.added, 0);
    let all = db.load_all().unwrap();
    assert_eq!(all.len(), 3, "no duplicates: {all:?}");
    let r = db.get(rayman).unwrap().unwrap();
    assert_eq!(r.source, Source::Gog);
    assert!(r.favorite && r.installed);
    assert_eq!(r.playtime_secs, 600);
    assert!(all.iter().any(|g| g.source == Source::Epic && g.source_id == "Fortnite"));
    assert!(all.iter().any(|g| g.source == Source::Heroic && g.source_id == "side1" && g.installed));
}

#[test]
fn failed_source_untouched() {
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(&[sg(Source::Desktop, "d1", "Beta")], &[Source::Desktop]).unwrap();
    db.merge_scan(&[], &[Source::Steam]).unwrap();
    assert_eq!(db.load_all().unwrap().len(), 1);
}

#[test]
fn art_layers() {
    let mut db = Db::open_memory().unwrap();
    let mut g = sg(Source::Steam, "1", "A");
    g.art.cover = Some("/scan/cover.jpg".into());
    db.merge_scan(&[g], &[Source::Steam]).unwrap();
    let id = db.load_all().unwrap()[0].id;
    let fetched = Art { cover: Some("/f/c.jpg".into()), hero: Some("/f/h.jpg".into()), ..Default::default() };
    db.set_fetched(id, &fetched, &Metadata::default()).unwrap();
    let g = db.get(id).unwrap().unwrap();
    assert_eq!(g.art.cover.as_deref(), Some(Path::new("/scan/cover.jpg")));
    assert_eq!(g.art.hero.as_deref(), Some(Path::new("/f/h.jpg")));
    db.set_user_art(id, &Art { cover: Some("/u/c.png".into()), ..Default::default() }).unwrap();
    assert_eq!(db.get(id).unwrap().unwrap().art.cover.as_deref(), Some(Path::new("/u/c.png")));
}

#[test]
fn fetched_wikipedia_text_wins_over_the_launchers() {
    let mut db = Db::open_memory().unwrap();
    let mut g = sg(Source::Heroic, "h1", "Doom");
    g.meta.description = Some("Launcher text".into());
    db.merge_scan(&[g], &[Source::Heroic]).unwrap();
    let id = db.load_all().unwrap()[0].id;
    // A store description fetched later doesn't replace the launcher's.
    db.set_fetched(id, &Art::default(), &Metadata { description: Some("Store".into()), ..Default::default() }).unwrap();
    assert_eq!(db.get(id).unwrap().unwrap().meta.description.as_deref(), Some("Launcher text"));
    // Wikipedia's (fetched only when preferred) does, with its credit.
    let wiki = Metadata {
        description: Some("Wiki text".into()),
        wikipedia: Some("https://en.wikipedia.org/wiki/Doom".into()),
        ..Default::default()
    };
    db.set_fetched(id, &Art::default(), &wiki).unwrap();
    let g = db.get(id).unwrap().unwrap();
    assert_eq!((g.meta.description.as_deref(), g.meta.wikipedia.is_some()), (Some("Wiki text"), true));
}

#[test]
fn launch_and_playtime() {
    let mut db = Db::open_memory().unwrap();
    db.merge_scan(&[sg(Source::Faugus, "x", "X")], &[Source::Faugus]).unwrap();
    let id = db.load_all().unwrap()[0].id;
    db.record_launch(id, 1000).unwrap();
    db.add_playtime(id, 60).unwrap();
    let g = db.get(id).unwrap().unwrap();
    assert_eq!((g.play_count, g.last_played, g.playtime_secs), (1, Some(1000), 60));
    let o = LaunchOverride { options: "gamemoderun %command%".into(), ..Default::default() };
    db.set_launch_override(id, Some(&o)).unwrap();
    assert_eq!(db.get(id).unwrap().unwrap().launch_override, Some(o));
    db.set_launch_override(id, Some(&LaunchOverride::default())).unwrap();
    assert_eq!(db.get(id).unwrap().unwrap().launch_override, None);
    // Faugus game with playtime is kept as uninstalled when it disappears.
    db.merge_scan(&[], &[Source::Faugus]).unwrap();
    assert!(!db.get(id).unwrap().unwrap().installed);
}

#[test]
fn a_removed_games_id_is_never_given_to_a_new_game() {
    let mut db = Db::open_memory().unwrap();
    let launch = || LaunchSpec::Url("steam://rungameid/1".into());
    let a = db.add_manual("A", launch(), Art::default()).unwrap();
    let b = db.add_manual("B", launch(), Art::default()).unwrap();
    db.delete(b).unwrap();
    let c = db.add_manual("C", launch(), Art::default()).unwrap();
    assert!(c > b, "C got {c}, the id of the removed B was {b}");
    db.merge_scan(&[sg(Source::Steam, "10", "Scanned")], &[Source::Steam]).unwrap();
    let scanned = db.load_all().unwrap().into_iter().find(|g| g.name == "Scanned").unwrap().id;
    assert!(scanned > c && a < b);
}

/// Diagnostics read the library without touching it: no file is made where there is none, and a
/// library from another version (older or newer) is left alone, not migrated.
#[test]
fn read_only_open_never_creates_or_migrates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data/library.db");
    assert!(Db::open_read_only(&path).is_none());
    assert!(!dir.path().join("data").exists(), "nothing created");
    let mut db = Db::open(&path).unwrap();
    db.merge_scan(&[sg(Source::Steam, "10", "Celeste")], &[Source::Steam]).unwrap();
    drop(db);
    let names = |db: Db| db.load_all().unwrap().into_iter().map(|g| g.name).collect::<Vec<_>>();
    let files = || std::fs::read_dir(dir.path().join("data")).unwrap().count();
    let before = files();
    assert_eq!(names(Db::open_read_only(&path).expect("current version")), ["Celeste"]);
    assert_eq!(files(), before, "nothing made beside it");
    for other in [SCHEMA_VERSION - 1, SCHEMA_VERSION + 1] {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!("PRAGMA user_version = {other};")).unwrap();
        drop(conn);
        assert!(Db::open_read_only(&path).is_none(), "version {other}");
        let conn = Connection::open(&path).unwrap();
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, other, "left as it was");
    }
}

/// An Epic game both Heroic and Epic's launcher have: both installs are kept, the one the user
/// picks starts it (with its folder), and an uninstall forgets them.
#[test]
fn the_launcher_the_user_picks_starts_the_game() {
    let mut db = Db::open_memory().unwrap();
    let stores = [Source::Epic];
    let heroic = LaunchSpec::Url("heroic://launch?appName=abc&runner=legendary".into());
    let epic = LaunchSpec::Url("com.epicgames.launcher://apps/ns%3Ai%3Aabc?action=launch&silent=true".into());
    let mut g = sg(Source::Epic, "abc", "Game");
    g.launch = Some(heroic.clone());
    g.install_dir = Some("/g/heroic".into());
    g.installs = vec![
        Install {
            via: "heroic".into(),
            install_dir: Some("/g/heroic".into()),
            launch: heroic.clone(),
            size_bytes: None,
            itch: None,
        },
        Install {
            via: "epic-launcher".into(),
            install_dir: Some("/g/epic".into()),
            launch: epic.clone(),
            size_bytes: Some(7),
            itch: None,
        },
    ];
    db.merge_scan(std::slice::from_ref(&g), &stores).unwrap();
    let id = db.load_all().unwrap()[0].id;
    let loaded = db.get(id).unwrap().unwrap();
    assert_eq!(loaded.installs, g.installs);
    assert_eq!(loaded.launch, Some(heroic.clone()), "the scanner's pick by default");

    let mut e = loaded.edits.clone();
    e.launch_via = Some("epic-launcher".into());
    db.set_edits(id, &e).unwrap();
    let picked = db.get(id).unwrap().unwrap();
    assert_eq!(picked.launch, Some(epic));
    assert_eq!(picked.install_dir.as_deref(), Some(std::path::Path::new("/g/epic")));
    assert_eq!(picked.size_bytes, Some(7));

    // Only Heroic has it now: the pick no longer applies.
    g.installs.clear();
    db.merge_scan(std::slice::from_ref(&g), &stores).unwrap();
    let back = db.get(id).unwrap().unwrap();
    assert_eq!((back.launch.as_ref(), back.installs.len()), (Some(&heroic), 0));
    // Uninstalled everywhere: nothing is kept.
    db.set_edits(id, &e).unwrap();
    db.merge_scan(&[], &stores).unwrap();
    assert!(db.get(id).unwrap().unwrap().installs.is_empty());
}

/// A game gone from every launcher that had it: the installs it had are forgotten, so an old
/// pick can't start it through a launcher that no longer has it.
#[test]
fn a_game_uninstalled_everywhere_forgets_its_installs() {
    let mut db = Db::open_memory().unwrap();
    let mut g = sg(Source::Epic, "abc", "Game");
    let heroic = LaunchSpec::Url("heroic://launch?appName=abc&runner=legendary".into());
    let epic = LaunchSpec::Url("com.epicgames.launcher://apps/ns%3Ai%3Aabc?action=launch&silent=true".into());
    g.installed = true;
    g.launch = Some(heroic.clone());
    g.installs = vec![
        Install {
            via: "heroic".into(),
            install_dir: Some("/g/h".into()),
            launch: heroic,
            size_bytes: None,
            itch: None,
        },
        Install {
            via: "epic-launcher".into(),
            install_dir: Some("/g/e".into()),
            launch: epic,
            size_bytes: None,
            itch: None,
        },
    ];
    db.merge_scan(std::slice::from_ref(&g), &[Source::Epic]).unwrap();
    let id = db.load_all().unwrap()[0].id;
    assert_eq!(db.get(id).unwrap().unwrap().installs.len(), 2);
    // Not listed by the next scan at all.
    db.merge_scan(&[], &[Source::Epic]).unwrap();
    let gone = db.get(id).unwrap().unwrap();
    assert!(!gone.installed);
    assert!(gone.installs.is_empty());
}

/// Epic's own launcher couldn't be read (`ScanReport::part_errors`): the games it had a hand in
/// keep their rows as they were, while Heroic's other games update.
#[test]
fn a_failed_part_keeps_its_games_and_the_rest_updates() {
    use crate::scan::{Part, PartError, ScanReport};
    let mut db = Db::open_memory().unwrap();
    let link =
        |id: &str| LaunchSpec::Url(format!("com.epicgames.launcher://apps/ns%3Ai%3A{id}?action=launch&silent=true"));
    let heroic = |id: &str| LaunchSpec::Url(format!("heroic://launch?appName={id}&runner=legendary"));
    let installed = |id: &str, name: &str, launch: LaunchSpec| {
        let mut g = sg(Source::Epic, id, name);
        g.installed = true;
        g.install_dir = Some(format!("/g/{id}").into());
        g.launch = Some(launch);
        g
    };
    // Only in Epic's launcher; in both (installs kept); owned in Heroic, installed in the
    // launcher; Heroic's alone.
    let only = installed("only", "Only", link("only"));
    let mut both = installed("both", "Both", heroic("both"));
    both.installs = vec![
        Install {
            via: "heroic".into(),
            install_dir: Some("/g/both".into()),
            launch: heroic("both"),
            size_bytes: None,
            itch: None,
        },
        Install {
            via: "epic-launcher".into(),
            install_dir: Some("/g/b2".into()),
            launch: link("both"),
            size_bytes: None,
            itch: None,
        },
    ];
    let owned = installed("owned", "Owned", link("owned"));
    let plain = installed("plain", "Plain", heroic("plain"));
    db.merge_scan(&[only, both.clone(), owned, plain], &[Source::Epic]).unwrap();

    // The launcher's list can't be read: Heroic reports what it knows. It uninstalled Plain.
    let mut owned_in_heroic = sg(Source::Epic, "owned", "Owned");
    owned_in_heroic.launch = Some(heroic("owned"));
    owned_in_heroic.installed = false;
    let mut both_in_heroic = both.clone();
    both_in_heroic.installs.clear();
    let report = ScanReport {
        games: vec![both_in_heroic, owned_in_heroic],
        ok_sources: vec![Source::Epic],
        part_errors: vec![PartError { part: Part::EpicLauncher, error: "couldn't read it".into(), folder: None }],
        ..Default::default()
    };
    let stats = db.merge_report(&report).unwrap();
    assert_eq!(stats.held, [(Source::Epic, 1)], "Only: kept, and not in this scan");
    let games = db.load_all().unwrap();
    let get = |id: &str| games.iter().find(|g| g.source_id == id).unwrap();
    assert!(get("only").installed && get("only").launch == Some(link("only")), "kept");
    assert_eq!(get("both").installs, both.installs, "both installs kept");
    assert!(get("owned").installed && get("owned").launch == Some(link("owned")), "kept");
    assert!(!get("plain").installed, "Heroic's own games update");

    // Shortcuts: into a kept game (by Epic id, or a Heroic app name) they are left out, into
    // anything else they are games of their own.
    let shortcut = |file: &str, into: Source, id: &str| {
        let mut g = sg(Source::Desktop, file, file);
        g.duplicate_of = Some((into, id.into()));
        g
    };
    let with_shortcuts = ScanReport {
        games: [
            report.games.clone(),
            vec![
                shortcut("only.desktop", Source::Epic, "only"),
                shortcut("only-heroic.desktop", Source::Heroic, "only"),
                shortcut("gone.desktop", Source::Heroic, "gone"),
                shortcut("gwent.desktop", Source::Gog, "only"),
            ],
        ]
        .concat(),
        ..report.clone()
    };
    assert_eq!(db.merge_report(&with_shortcuts).unwrap().held_shortcuts.len(), 2);
    let mut desktop: Vec<String> =
        db.load_all().unwrap().into_iter().filter(|g| g.source == Source::Desktop).map(|g| g.source_id).collect();
    desktop.sort();
    assert_eq!(desktop, ["gone.desktop", "gwent.desktop"]);

    // Read again: the scan decides as usual.
    let report = ScanReport { part_errors: vec![], ..report };
    assert!(db.merge_report(&report).unwrap().held.is_empty());
    let games = db.load_all().unwrap();
    let get = |id: &str| games.iter().find(|g| g.source_id == id).unwrap();
    assert!(!get("only").installed);
    assert!(get("both").installs.is_empty());
    assert!(!get("owned").installed);
}

/// A library from before 0.18.10 has no `source_label` column: it is added on open, its rows read
/// with no label, and an add-on game scanned now stores its add-on's label.
#[test]
fn source_label_column_is_added_to_older_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    {
        let mut db = Db::open(&path).unwrap();
        let mut old = sg(Source::Addon, "shop:1", "Old Add-on Game");
        old.source_label = Some("Shop".into());
        db.merge_scan(&[old, sg(Source::Steam, "1", "Steam Game")], &[Source::Addon, Source::Steam]).unwrap();
        // Turn it into a 0.18 library: the column is gone, the version is the same.
        db.conn.execute_batch("ALTER TABLE games DROP COLUMN source_label;").unwrap();
    }
    let mut db = Db::open(&path).unwrap();
    let games = db.load_all().unwrap();
    assert_eq!(games.len(), 2);
    assert!(games.iter().all(|g| g.source_label.is_none()), "no label survives the old schema");
    let mut fresh = sg(Source::Addon, "shop:1", "Old Add-on Game");
    fresh.source_label = Some("Shop".into());
    let mut second = sg(Source::Addon, "shop:2", "New Add-on Game");
    second.source_label = Some("Shop".into());
    db.merge_scan(&[fresh, second], &[Source::Addon]).unwrap();
    let games = db.load_all().unwrap();
    let mut labels: Vec<(&str, Option<&str>)> =
        games.iter().map(|g| (g.source_id.as_str(), g.source_label.as_deref())).collect();
    labels.sort();
    assert_eq!(labels, [("1", None), ("shop:1", Some("Shop")), ("shop:2", Some("Shop"))]);
    // An empty label stored by hand reads as none.
    db.conn.execute("UPDATE games SET source_label = '' WHERE source_id = 'shop:2'", []).unwrap();
    assert!(db.load_all().unwrap().iter().find(|g| g.source_id == "shop:2").unwrap().source_label.is_none());
}

/// A library from before rich descriptions has no `rich_desc` column: it is added on open, and
/// the games read as never fetched.
#[test]
fn rich_desc_column_is_added_to_older_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    {
        let mut db = Db::open(&path).unwrap();
        db.merge_scan(&[sg(Source::Steam, "1", "Steam Game")], &[Source::Steam]).unwrap();
        db.conn
            .execute_batch("ALTER TABLE games DROP COLUMN rich_desc; ALTER TABLE games DROP COLUMN rich_desc_at;")
            .unwrap();
    }
    let db = Db::open(&path).unwrap();
    let id = db.load_all().unwrap()[0].id;
    let modified = || -> Option<i64> {
        db.conn.query_row("SELECT modified FROM games WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    };
    let before = modified();
    assert_eq!(db.rich_description(id).unwrap(), None);
    assert_eq!(db.rich_description_at(id).unwrap(), None);
    db.set_rich_description(id, "# Text").unwrap();
    assert_eq!(db.rich_description(id).unwrap().as_deref(), Some("# Text"));
    assert!(db.rich_description_at(id).unwrap().is_some_and(|t| t > 0), "when it was fetched");
    assert_eq!(db.rich_description(id + 1000).unwrap(), None, "no such game");
    // Not the user's data: storing one doesn't count as a change to the game.
    assert_eq!(modified(), before);
}

/// A game its launcher counts the time of, but not of the sessions Lodestar starts without that launcher.
#[test]
fn time_a_launcher_cant_know_of_comes_on_top_of_its_count() {
    let mut db = Db::open_memory().unwrap();
    let scan = |db: &mut Db, secs: u64| {
        let mut g = sg(Source::Itch, "cave", "Made-up Valley");
        g.playtime_secs = Some(secs);
        db.merge_scan(&[g], &[Source::Itch]).unwrap();
        let g = db.load_all().unwrap().remove(0);
        (g.id, g.playtime_secs)
    };
    let (id, _) = scan(&mut db, 100);
    db.add_own_playtime(id, 50).unwrap();
    assert_eq!(scan(&mut db, 100).1, 150);
    assert_eq!(scan(&mut db, 100).1, 150, "every scan the same");
    // Played with the launcher again: both counts are in it.
    assert_eq!(scan(&mut db, 400).1, 450);
    // One that Lodestar counted too isn't counted twice.
    db.add_playtime(id, 30).unwrap();
    assert_eq!(scan(&mut db, 430).1, 480);
    // Set by hand to less than the time without the launcher: no more than that comes on top.
    db.set_play_stats(id, 20, 1, None).unwrap();
    assert_eq!(scan(&mut db, 430).1, 450);
}

#[test]
fn games_of_one_name_can_be_added_together() {
    let mut db = Db::open_memory().unwrap();
    let launch = || LaunchSpec::Command { program: "/bin/true".into(), args: vec![], cwd: None, env: vec![] };
    let ids: Vec<_> = (0..3).map(|_| db.add_manual("Quest", launch(), Art::default()).unwrap()).collect();
    assert_eq!(db.load_all().unwrap().len(), 3, "{ids:?}");
}
