use super::super::desktop::test_support::*;
use super::*;
use crate::scan::heroic;

const SMORGE: &str = "370a1c8f9214401e9ee2d40a72c47d31";
const SMORGE_LINK: &str = "com.epicgames.launcher://apps/5767d4511da242749287f75ea85945dc%3A\
    2ce6f3a060634ff6a0b45f20144ce5b2%3A370a1c8f9214401e9ee2d40a72c47d31?action=launch&silent=true";

/// The owner's launcher data (installations, catalogue entry and size of one game; paths under
/// `/HOME`) in a test home, with the game's folder.
fn setup(home: &Path) -> PathBuf {
    let data = home.join(".local/share").join(DATA_FOLDER);
    copy_tree(&fixture("epic-launcher/eglv2"), &data);
    let list = data.join("installations.jsonl");
    let t = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, t.replace("/HOME", &home.to_string_lossy())).unwrap();
    std::fs::create_dir_all(home.join("Games/SmorgeAVJH5")).unwrap();
    data
}

fn line(id: &str, complete: bool, dir: &str, artifact: &str) -> String {
    serde_json::json!({
        "installationId": id, "complete": complete, "dir": dir, "platform": "Windows",
        "namespace": "ns", "itemId": format!("item{artifact}"), "artifactId": artifact,
        "launchExecutable": "Game.exe", "someNewField": {"x": 1}
    })
    .to_string()
}

#[test]
fn lists_the_installed_game_with_title_developer_and_size() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    setup(home);
    let games = heroic::scan(&ctx(home)).unwrap();
    assert_eq!(games.len(), 1, "{games:#?}");
    let g = &games[0];
    assert_eq!((g.source, g.source_id.as_str(), g.name.as_str()), (Source::Epic, SMORGE, "S'Morge"));
    assert!(g.installed);
    assert_eq!(g.install_dir, Some(home.join("Games/SmorgeAVJH5")));
    assert_eq!(g.launch, Some(LaunchSpec::Url(SMORGE_LINK.into())));
    assert_eq!(g.meta.developer.as_deref(), Some("Vancouver Film School"));
    assert_eq!(g.meta.description, None, "the description only repeats the title");
    assert_eq!(g.size_bytes, Some(891_657_662));
    assert_eq!(g.platform.as_deref(), Some("windows"));
    assert_eq!(g.art, Art::default(), "no picture is cached anywhere");
}

#[test]
fn the_last_line_of_an_install_decides() {
    let text = [
        r#"{"version":1,"writtenAt":"2026-12-03T14:36:49Z","entries":4}"#.to_string(),
        line("A", false, "/g/a", "a1"),
        line("A", true, "/g/a", "a1"),
        line("B", true, "/g/b", "b1"),
        line("B", false, "/g/b", "b1"),
        line("C", false, "/g/c", "c1"),
        // An uninstall, whatever its form: the install is no longer complete.
        r#"{"installationId":"D","complete":true,"dir":"/g/d","namespace":"ns","itemId":"i","artifactId":"d1"}"#
            .to_string(),
        r#"{"installationId":"D","removed":true}"#.to_string(),
        "{\"installationId\":\"E\",\"complete\":tr".to_string(),
        "not json".to_string(),
        line("F", true, "relative/path", "f1"),
        line("G", true, "/g/g", "../evil"),
        // An odd install id still lists the game (its size file isn't looked up).
        line("../../x", true, "/g/h", "h1"),
    ]
    .join("\n");
    let ids: Vec<String> = parse_installations(&text).into_iter().map(|i| i.artifact_id).collect();
    assert_eq!(ids, ["a1", "h1"]);
    let a = &parse_installations(&text)[0];
    assert_eq!((a.dir.as_path(), a.executable.as_deref()), (Path::new("/g/a"), Some("Game.exe")));
    assert!(parse_installations(r#"{"version":1,"writtenAt":"2026-12-03T14:36:49Z","entries":0}"#).is_empty());
    assert!(parse_installations("").is_empty());
}

/// The size file is named after the install's id: an id that isn't a plain file name is never
/// turned into a path to open.
#[test]
fn an_odd_install_id_opens_no_size_file() {
    let data = Path::new("/d");
    let summary = |id: &str| data.join("cache/manifest-summaries").join(format!("{id}.json"));
    assert_eq!(size_file(data, "D1515A83D8FCDE5B65ABAB1225BCBCF4"), Some(summary("D1515A83D8FCDE5B65ABAB1225BCBCF4")));
    for odd in ["../../x", "a/b", "", "..", "/etc/passwd"] {
        assert_eq!(size_file(data, odd), None, "{odd}");
    }
}

#[test]
fn games_whose_folder_is_gone_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    setup(home);
    std::fs::remove_dir(home.join("Games/SmorgeAVJH5")).unwrap();
    assert!(heroic::scan(&ctx(home)).unwrap().is_empty());
}

/// `/`, the home folder or a folder above it can't be one game's folder (a broken or hostile
/// line): such an install isn't listed.
#[test]
fn an_install_in_the_root_or_home_folder_is_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("u");
    let data = setup(&home);
    let game = home.join("Games/SmorgeAVJH5").to_string_lossy().into_owned();
    let home_s = home.to_string_lossy().into_owned();
    let lines = [
        line("R", true, "/", "root1"),
        line("H", true, &home_s, "home1"),
        line("S", true, &format!("{home_s}/"), "home2"),
        line("D", true, &format!("{game}/../.."), "home3"),
        line("P", true, &tmp.path().to_string_lossy(), "parent1"),
        line("G", true, &game, "game1"),
    ];
    std::fs::write(data.join("installations.jsonl"), lines.join("\n")).unwrap();
    let games = heroic::scan(&ctx(&home)).unwrap();
    assert_eq!(games.iter().map(|g| g.source_id.as_str()).collect::<Vec<_>>(), ["game1"]);
}

#[test]
fn dlc_and_unreal_engine_are_not_games() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let data = home.join(".local/share").join(DATA_FOLDER);
    std::fs::create_dir_all(data.join("cache/prod")).unwrap();
    for d in ["Games/UE_5.6", "Games/Dlc", "Games/Game"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    let g = |d: &str| home.join("Games").join(d).to_string_lossy().into_owned();
    std::fs::write(
        data.join("installations.jsonl"),
        [line("U", true, &g("UE_5.6"), "ue1"), line("D", true, &g("Dlc"), "dlc1"), line("G", true, &g("Game"), "g1")]
            .join("\n"),
    )
    .unwrap();
    std::fs::write(
        data.join("cache/prod/catalog-cache.json"),
        serde_json::json!({"items": {
            "itemue1": {"item": {"title": "Unreal Engine", "namespace": "ue"}},
            "itemdlc1": {"item": {"title": "Extra Pack", "mainGameItem": {"id": "itemg1"}}},
            "itemg1": {"item": {"title": "The Game", "categories": [{"path": "games"}]}}
        }})
        .to_string(),
    )
    .unwrap();
    let games = heroic::scan(&ctx(home)).unwrap();
    let names: Vec<&str> = games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["The Game"]);
}

#[test]
fn without_a_catalogue_entry_the_program_names_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let data = setup(home);
    std::fs::remove_file(data.join("cache/prod/catalog-cache.json")).unwrap();
    let games = heroic::scan(&ctx(home)).unwrap();
    assert_eq!(games[0].name, "S'MORGE");
    assert_eq!(games[0].meta.developer, None);
}

#[test]
fn pictures_from_local_files_and_heroics_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let data = setup(home);
    let wide = "https://cdn1.epicgames.com/spt-assets/951e3d7f53334c7eab05cbda2a076d76/smorge-1lhv7.png";
    let heroic_cache = home.join(".config/heroic/images-cache");
    fake_png(&heroic_cache.join(common::sha256_hex(wide.as_bytes())), 1920, 1080);
    // Epic's cache names its pictures by hash, without an extension.
    let logo = home.join(".cache").join(DATA_FOLDER).join("3f9a0c");
    fake_png(&logo, 400, 100);
    let catalog = data.join("cache/prod/catalog-cache.json");
    let original = std::fs::read_to_string(&catalog).unwrap();
    let with_logo = |local: &Path| {
        let mut v: Value = serde_json::from_str(&original).unwrap();
        let images = v.pointer_mut("/items/2ce6f3a060634ff6a0b45f20144ce5b2/item/keyImages").unwrap();
        images.as_array_mut().unwrap().push(serde_json::json!({
            "type": "DieselGameBoxLogo", "url": "https://cdn1.epicgames.com/x/logo.png",
            "localUrl": format!("file://{}", local.display())
        }));
        std::fs::write(&catalog, v.to_string()).unwrap();
        heroic::scan(&ctx(home)).unwrap().remove(0)
    };
    let g = with_logo(&logo);
    assert_eq!(g.art.banner, Some(heroic_cache.join(common::sha256_hex(wide.as_bytes()))));
    assert_eq!(g.art.hero, g.art.banner);
    assert_eq!(g.art.logo, Some(logo.clone()));
    assert_eq!(g.art.cover, None, "the tall picture isn't cached");

    // Only an image inside Epic's cache counts: not a file elsewhere, not a cache file that
    // isn't a picture, not a link out of the cache.
    let elsewhere = home.join("pics/logo.png");
    fake_png(&elsewhere, 400, 100);
    let not_a_picture = logo.with_file_name("index");
    std::fs::write(&not_a_picture, "{}").unwrap();
    let link_out = logo.with_file_name("out");
    std::os::unix::fs::symlink(&elsewhere, &link_out).unwrap();
    for local in [&elsewhere, &not_a_picture, &link_out, &data.join("installations.jsonl")] {
        assert_eq!(with_logo(local).art.logo, None, "{}", local.display());
    }

    // Epic's cache where `$XDG_CACHE_HOME` says.
    let cache_home = home.join("fast-cache");
    let moved = cache_home.join(DATA_FOLDER).join("3f9a0c");
    fake_png(&moved, 400, 100);
    assert_eq!(with_logo(&moved).art.logo, None, "no XDG_CACHE_HOME: not Epic's cache");
    let c = ScanContext { xdg_cache_home: Some(cache_home), ..ctx(home) };
    assert_eq!(heroic::scan(&c).unwrap().remove(0).art.logo, Some(moved));
}

/// Heroic's (Legendary's) copy of the same game: one entry. Installed in Heroic, it stays
/// Heroic's; only owned there, the launcher's install is used.
#[test]
fn the_same_game_in_heroic_is_one_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    setup(home);
    let legendary = home.join(".config/heroic/legendaryConfig/legendary");
    std::fs::create_dir_all(&legendary).unwrap();
    let heroic_dir = home.join("Games/Heroic/Smorge");
    std::fs::create_dir_all(&heroic_dir).unwrap();
    let installed = serde_json::json!({SMORGE: {
        "app_name": SMORGE, "title": "S'Morge", "install_path": heroic_dir, "platform": "Windows",
        "install_size": 900
    }});
    std::fs::write(legendary.join("installed.json"), installed.to_string()).unwrap();
    let games = heroic::scan(&ctx(home)).unwrap();
    assert_eq!(games.len(), 1, "{games:#?}");
    assert_eq!(games[0].launch, Some(LaunchSpec::Url(heroic::launch_url(SMORGE, "legendary"))));
    assert_eq!(games[0].install_dir.as_ref(), Some(&heroic_dir));
    assert_eq!(games[0].meta.developer.as_deref(), Some("Vancouver Film School"), "gaps filled");
    let installs: Vec<(&str, Option<&Path>)> =
        games[0].installs.iter().map(|i| (i.label(), i.install_dir.as_deref())).collect();
    assert_eq!(
        installs,
        [
            ("Heroic", Some(heroic_dir.as_path())),
            ("Epic Games Launcher", Some(home.join("Games/SmorgeAVJH5").as_path()))
        ]
    );
    assert_eq!(games[0].installs[1].launch, LaunchSpec::Url(SMORGE_LINK.into()));

    // Owned in Heroic, not installed there.
    std::fs::remove_file(legendary.join("installed.json")).unwrap();
    let cache = home.join(".config/heroic/store_cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("legendary_library.json"),
        serde_json::json!({"library": [{"app_name": SMORGE, "title": "S'Morge", "developer": "VFS"}]}).to_string(),
    )
    .unwrap();
    let mut c = ctx(home);
    c.config.include_uninstalled = true;
    let games = heroic::scan(&c).unwrap();
    assert_eq!(games.len(), 1, "{games:#?}");
    let g = &games[0];
    assert!(g.installed);
    assert_eq!(g.launch, Some(LaunchSpec::Url(SMORGE_LINK.into())));
    assert_eq!(g.install_dir, Some(home.join("Games/SmorgeAVJH5")));
    assert_eq!(g.size_bytes, Some(891_657_662));
    assert_eq!(g.meta.developer.as_deref(), Some("VFS"), "Heroic's details stay");
    assert!(g.installs.is_empty(), "only one launcher has it installed");
}

/// A game Heroic only owns, started by Epic's launcher: Heroic's own launch options are for
/// its own launch and don't go along.
#[test]
fn heroics_launch_options_stay_with_heroic() {
    let mut owned = ScannedGame::new(Source::Epic, SMORGE, "S'Morge");
    owned.launch = Some(LaunchSpec::Url(heroic::launch_url(SMORGE, "legendary")));
    owned.source_launch_options = Some("-skipintro".into());
    owned.installed = false;
    let mut out = vec![owned.clone()];
    let mut egl = ScannedGame::new(Source::Epic, SMORGE, "S'Morge");
    egl.installed = true;
    egl.launch = Some(LaunchSpec::Url(SMORGE_LINK.into()));
    heroic::merge_epic_launcher(&mut out, vec![egl.clone()]);
    assert_eq!(out[0].launch, Some(LaunchSpec::Url(SMORGE_LINK.into())));
    assert_eq!(out[0].source_launch_options, None);
    // Installed in Heroic too: Heroic starts it by default, with its options.
    owned.installed = true;
    let mut out = vec![owned];
    heroic::merge_epic_launcher(&mut out, vec![egl]);
    assert_eq!(out[0].source_launch_options.as_deref(), Some("-skipintro"));
}

#[test]
fn no_launcher_no_games() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let c = ctx(home);
    assert!(heroic::scan(&c).unwrap().is_empty());
    // The launcher installed, no game yet.
    std::fs::create_dir_all(home.join(".local/share").join(DATA_FOLDER)).unwrap();
    assert!(heroic::scan(&c).unwrap().is_empty());
    assert!(c.part_errors.take().is_empty());
}

fn mkfifo(p: &Path) {
    let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a valid, NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
}

/// A list that can't be read (too large, a FIFO, a link to a device, a folder) fails the
/// launcher's part only, at once: Heroic's games are still listed.
#[test]
fn a_broken_list_fails_only_the_launchers_part() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let legendary = home.join(".config/heroic/legendaryConfig/legendary");
    std::fs::create_dir_all(&legendary).unwrap();
    let heroic_dir = home.join("Games/Heroic/Other");
    std::fs::create_dir_all(&heroic_dir).unwrap();
    let installed = serde_json::json!({"other": {
        "app_name": "other", "title": "Other Game", "install_path": heroic_dir, "platform": "Windows"
    }});
    std::fs::write(legendary.join("installed.json"), installed.to_string()).unwrap();
    let data = home.join(".local/share").join(DATA_FOLDER);
    std::fs::create_dir_all(&data).unwrap();
    let list = data.join("installations.jsonl");
    type Make = Box<dyn Fn(&Path)>;
    let broken: [(&str, Make); 4] = [
        ("too large", Box::new(|p| std::fs::File::create(p).unwrap().set_len(65 << 20).unwrap())),
        ("not a regular file", Box::new(mkfifo)),
        ("not a regular file", Box::new(|p| std::os::unix::fs::symlink("/dev/zero", p).unwrap())),
        ("not a regular file", Box::new(|p| std::fs::create_dir(p).unwrap())),
    ];
    for (why, make) in broken {
        let _ = std::fs::remove_file(&list).or_else(|_| std::fs::remove_dir(&list));
        make(&list);
        let c = ctx(home);
        let t = std::time::Instant::now();
        let games = heroic::scan(&c).expect("Heroic's part still scans");
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{why}: never blocks");
        assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Other Game"], "{why}");
        let errors = c.part_errors.take();
        assert_eq!(errors.len(), 1, "{why}: {errors:?}");
        assert_eq!(errors[0].part, crate::scan::Part::EpicLauncher);
        assert_eq!(errors[0].error, format!("couldn't read {}: {why}", list.display()));
    }
    // The whole scan: the Epic library scanned fine, the launcher's part is named apart.
    let report = crate::scan::run_all(&ctx(home));
    let epic = report.per_source.iter().find(|(s, _)| *s == Source::Epic).unwrap();
    assert_eq!((epic.1.found, epic.1.error.as_deref()), (1, None));
    assert!(report.ok_sources.contains(&Source::Epic));
    assert_eq!(report.part_errors.len(), 1);
    // Switched off, Epic's part isn't reported.
    let mut c = ctx(home);
    c.config.disabled_sources.push(Source::Epic.key().into());
    assert!(crate::scan::run_all(&c).part_errors.is_empty());
}

/// The scan the app and `--scan` run: while the launcher's list can't be read, its game keeps
/// its row as the last good scan found it, and Heroic's games still update.
#[test]
fn the_library_keeps_the_launchers_game_while_its_list_cant_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let list = setup(home).join("installations.jsonl");
    let mut db = crate::db::Db::open_memory().unwrap();
    let smorge = |db: &crate::db::Db| db.load_all().unwrap().into_iter().find(|g| g.source_id == SMORGE).unwrap();
    crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    assert!(smorge(&db).installed);
    std::fs::remove_file(&list).unwrap();
    mkfifo(&list);
    let (report, _) = crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    assert_eq!(report.part_errors.len(), 1, "{:?}", report.part_errors);
    let epic = report.per_source.iter().find(|(s, _)| *s == Source::Epic).unwrap();
    assert_eq!(epic.1.found, 1, "the library's count has the game it kept");
    assert_eq!(report.total(), 1, "and so has the whole scan's");
    let g = smorge(&db);
    assert!(g.installed, "kept as the last good scan found it");
    assert_eq!(g.launch, Some(LaunchSpec::Url(SMORGE_LINK.into())));
}

/// `--scan` runs the app's scan: while the list can't be read it names the launcher's error and
/// the game keeps its row. Without a library to update, the scan is still printed.
#[test]
fn scan_on_the_command_line_keeps_the_launchers_game() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let list = setup(home).join("installations.jsonl");
    let db_path = home.join("library.db");
    let run = |db: anyhow::Result<crate::db::Db>| {
        let (mut out, mut err) = (vec![], vec![]);
        crate::cli::scan_report(db, &ctx(home), &mut out, &mut err);
        (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let epic_line = |out: &str| out.lines().find(|l| l.starts_with("epic ")).unwrap_or_default().to_string();
    run(crate::db::Db::open(&db_path));
    std::fs::remove_file(&list).unwrap();
    mkfifo(&list);
    let (out, err) = run(crate::db::Db::open(&db_path));
    assert_eq!(err, "");
    assert!(epic_line(&out).contains(" 1 games"), "{out}");
    assert!(
        out.contains("epic     ERROR in Epic Games Launcher, its games keep the last scan: couldn't read"),
        "{out}"
    );
    assert!(out.contains("total 1 in"), "{out}");
    let g = crate::db::Db::open(&db_path).unwrap().load_all().unwrap().remove(0);
    assert_eq!((g.source_id.as_str(), g.installed), (SMORGE, true), "kept as the last good scan found it");

    let (out, err) = run(Err(anyhow::anyhow!("the library is locked")));
    assert!(epic_line(&out).contains(" 0 games"), "the scan alone: {out}");
    assert!(out.contains("ERROR in Epic Games Launcher"), "{out}");
    assert_eq!(err, "library update failed: the library is locked\n");
}

/// A menu shortcut into the launcher's game folds into it, and while the list can't be read
/// it isn't listed as a second game either (the library keeps the game from before).
#[test]
fn a_shortcut_into_the_launchers_game_never_lists_it_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let list = setup(home).join("installations.jsonl");
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let exec = SMORGE_LINK.replace('%', "%%");
    let entry = format!("[Desktop Entry]\nType=Application\nName=S'Morge\nCategories=Game;\nExec=xdg-open {exec}\n");
    std::fs::write(apps.join("smorge.desktop"), entry).unwrap();
    let mut db = crate::db::Db::open_memory().unwrap();
    let names = |db: &crate::db::Db| {
        let mut v: Vec<_> = db.load_all().unwrap().into_iter().map(|g| (g.source, g.source_id)).collect();
        v.sort();
        v
    };
    let (report, _) = crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    assert_eq!(report.duplicates_dropped, 1);
    assert_eq!(names(&db), [(Source::Epic, SMORGE.to_string())]);
    std::fs::remove_file(&list).unwrap();
    mkfifo(&list);
    let (report, _) = crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    assert_eq!(report.part_errors.len(), 1);
    assert_eq!(names(&db), [(Source::Epic, SMORGE.to_string())], "one row while the list can't be read");
}

/// While the list can't be read, a Heroic menu shortcut to a game no library lists stays a
/// game of its own: Heroic scanned fine, and the launcher never kept it. One into the game the
/// launcher kept is left out.
#[test]
fn a_heroic_shortcut_to_another_game_stays_while_the_list_cant_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let list = setup(home).join("installations.jsonl");
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let entry = |id: &str| {
        format!(
            "[Desktop Entry]\nType=Application\nName={id}\nCategories=Game;\n\
             Exec=xdg-open heroic://launch?appName={id}&runner=legendary\n"
        )
    };
    std::fs::write(apps.join("gonegame.desktop"), entry("GoneGame123")).unwrap();
    let mut db = crate::db::Db::open_memory().unwrap();
    let rows = |db: &crate::db::Db| {
        let mut v: Vec<_> =
            db.load_all().unwrap().into_iter().map(|g| (g.source, g.source_id, g.missing.is_none())).collect();
        v.sort();
        v
    };
    crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    let good = rows(&db);
    assert_eq!(good, [(Source::Desktop, "gonegame.desktop".into(), true), (Source::Epic, SMORGE.into(), true)]);
    // A shortcut into the kept game, made while the list is unreadable.
    std::fs::write(apps.join("smorge-heroic.desktop"), entry(SMORGE)).unwrap();
    std::fs::remove_file(&list).unwrap();
    mkfifo(&list);
    let (report, stats) = crate::app::scan_into_library(&mut db, &ctx(home), |_| {}).unwrap();
    assert_eq!(report.part_errors.len(), 1);
    assert_eq!(stats.held_shortcuts, [(Source::Desktop, "smorge-heroic.desktop".to_string())]);
    assert_eq!(report.total(), 2, "the menu game and the kept S'Morge, not the shortcut");
    assert_eq!(rows(&db), good, "the menu game stays, the shortcut into S'Morge isn't a second S'Morge");
}

/// Why the list couldn't be read, in plain words: never the system's error number.
#[test]
fn an_unreadable_list_says_why_in_plain_words() {
    use std::io::Error;
    let list = Path::new("/x/installations.jsonl");
    let why = |e: Error| why_unreadable(&e, list);
    assert_eq!(why(Error::from_raw_os_error(libc::EACCES)), "you don't have permission to read it");
    assert_eq!(why(Error::from_raw_os_error(libc::ELOOP)), "it is a link that leads back to itself");
    assert_eq!(why(Error::from_raw_os_error(libc::EIO)), "input/output error");
    assert_eq!(why(Error::other(format!("{}: too large", list.display()))), "too large");
}

/// Epic's picture cache is looked for where `$XDG_CACHE_HOME` says too.
#[test]
fn epics_picture_cache_follows_xdg_cache_home() {
    let home = Path::new("/home/u");
    let data = home.join(".local/share").join(DATA_FOLDER);
    let usual = [home.join(".cache").join(DATA_FOLDER), data.join("cache")];
    assert_eq!(epic_caches(home, None, &data), usual);
    assert_eq!(epic_caches(home, Some(Path::new("relative")), &data), usual, "only a full path counts");
    assert_eq!(epic_caches(home, Some(Path::new("/home/u/.cache")), &data), usual, "listed once");
    let fast = epic_caches(home, Some(Path::new("/fast/cache")), &data);
    assert_eq!(fast[0], Path::new("/fast/cache").join(DATA_FOLDER));
    assert_eq!(fast[1..], usual);
}

#[test]
fn data_kept_elsewhere_is_read_from_the_folder_set_by_hand() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let elsewhere = home.join("other");
    copy_tree(&fixture("epic-launcher/eglv2"), &elsewhere.join(DATA_FOLDER));
    let list = elsewhere.join(DATA_FOLDER).join("installations.jsonl");
    let t = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, t.replace("/HOME", &home.to_string_lossy())).unwrap();
    std::fs::create_dir_all(home.join("Games/SmorgeAVJH5")).unwrap();
    assert!(heroic::scan(&ctx(home)).unwrap().is_empty());
    // The data folder itself, or the folder holding it.
    for extra in [elsewhere.clone(), elsewhere.join(DATA_FOLDER)] {
        let mut c = ctx(home);
        c.config.extra_epic_dirs = vec![extra];
        assert_eq!(data_dirs(&c), [elsewhere.join(DATA_FOLDER)]);
        let d = detect(&c);
        assert_eq!((d.data_dir, d.set_by_hand), (Some(elsewhere.join(DATA_FOLDER)), true));
        let games = heroic::scan(&c).unwrap();
        assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["S'Morge"]);
    }
}

#[test]
fn links() {
    assert_eq!(launch_url("5767d4511da242749287f75ea85945dc", "2ce6f3a060634ff6a0b45f20144ce5b2", SMORGE), SMORGE_LINK);
    assert_eq!(artifact_of_link(SMORGE_LINK).as_deref(), Some(SMORGE));
    assert_eq!(artifact_of_link("com.epicgames.launcher://apps/fn%3Aitem?action=launch"), None);
    assert_eq!(
        artifact_of_link("com.epicgames.launcher://apps/fn%3Aitem%3AFortnite?action=launch").as_deref(),
        Some("Fortnite")
    );
    assert_eq!(artifact_of_link("com.epicgames.launcher://store/p/fortnite"), None);
    assert_eq!(artifact_of_link("heroic://launch?appName=x"), None);
    assert!(is_link(SMORGE_LINK) && is_link("COM.EPICGAMES.LAUNCHER://apps"));
    assert!(!is_link("heroic://launch?appName=x"));
}

/// Opening the launcher runs its menu entry's program, without the link argument.
#[test]
fn opens_through_its_menu_entry() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let appimage = home.join("my apps/Epic Launcher.AppImage");
    std::fs::create_dir_all(appimage.parent().unwrap()).unwrap();
    std::fs::write(&appimage, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o755)).unwrap();
    let entry = format!(
        "[Desktop Entry]\nName=Epic Games Launcher\nExec=\"{}\" --quiet %u\nStartupWMClass=EpicGamesLauncher\n",
        appimage.display()
    );
    std::fs::write(apps.join("epic.desktop"), entry).unwrap();
    assert_eq!(open_command(&ctx(home)), Some((appimage.to_string_lossy().into_owned(), vec!["--quiet".to_string()])));
    // The entry's program is gone: not that one.
    std::fs::remove_file(&appimage).unwrap();
    assert_ne!(open_command(&ctx(home)).map(|c| c.0), Some(appimage.to_string_lossy().into_owned()));
}

#[test]
fn found_by_its_menu_entry_or_its_data_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    assert_eq!(detect(&ctx(home)), Detection::default());
    let apps = home.join(".local/share/applications");
    copy_tree(&fixture("epic-launcher/applications"), &apps);
    let d = detect(&ctx(home));
    assert_eq!((d.app, d.data_dir), (Some(apps.join("epicgameslauncher-x86_64.desktop")), None));
    // Only a link handler (another packaging) counts too.
    std::fs::remove_file(apps.join("epicgameslauncher-x86_64.desktop")).unwrap();
    std::fs::write(
        apps.join("egl.desktop"),
        "[Desktop Entry]\nName=Epic\nExec=/opt/egl %u\nMimeType=text/html;x-scheme-handler/com.epicgames.launcher;\n",
    )
    .unwrap();
    assert_eq!(detect(&ctx(home)).app, Some(apps.join("egl.desktop")));
    // With its data folder found, the menu entries aren't read at all.
    let data = setup(home);
    assert_eq!(detect(&ctx(home)), Detection { data_dir: Some(data), set_by_hand: false, app: None });
}
