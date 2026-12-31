use super::*;
use crate::model::ScannedGame;

fn scanned(st: &mut AppState, games: &[ScannedGame], sources: &[Source]) {
    let mut db = Db::open(&st.paths.db_file()).unwrap();
    db.merge_scan(games, sources).unwrap();
    st.reload_library();
}

fn id_of(st: &AppState, name: &str) -> GameId {
    st.library.games.iter().find(|g| g.name == name).unwrap().id
}

/// Scripted screenshot runs must never start a real game (one once did, via a stray gamepad
/// press reaching a visible test window).
#[test]
fn screenshot_runs_never_launch_games() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let marker = dir.path().join("launched");
    let mut g = ScannedGame::new(Source::Desktop, "x.desktop", "X");
    g.launch = Some(LaunchSpec::Command {
        program: "sh".into(),
        args: vec!["-c".into(), format!("touch '{}'", marker.display())],
        cwd: None,
        env: vec![],
    });
    scanned(&mut st, &[g], &[Source::Desktop]);
    let id = id_of(&st, "X");
    st.no_launch = true;
    st.launch(id);
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert!(!marker.exists(), "a screenshot run launched a game");
    let g = st.library.get(id).unwrap();
    assert_eq!((g.play_count, g.last_played), (0, None));
}

#[test]
fn scan_done_keeps_ui_edits_made_during_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(&mut st, &[ScannedGame::new(Source::Steam, "1", "A")], &[Source::Steam]);
    let id = id_of(&st, "A");
    // What the scan thread does: merge on its own connection, then report.
    let mut scan_db = Db::open(&st.paths.db_file()).unwrap();
    let mut b = ScannedGame::new(Source::Steam, "2", "B");
    b.installed = true;
    scan_db.merge_scan(&[ScannedGame::new(Source::Steam, "1", "A"), b], &[Source::Steam]).unwrap();
    // The user stars A while the message is in flight.
    st.scan.running = true;
    st.toggle_favorite(id);
    st.bg_tx.send(BgMsg::ScanDone { report: ScanReport::default(), added: 1, only: None }).unwrap();
    st.poll_background();
    assert!(!st.scan.running);
    assert!(st.library.get(id).unwrap().favorite, "favourite reverted by ScanDone");
    assert!(st.library.games.iter().any(|g| g.name == "B"), "scan result missing");
}

/// Settings' "Last scan: N games" counts the games a failed part kept, as their library's row does.
#[test]
fn the_last_scans_total_has_the_games_a_failed_part_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let report = ScanReport { games: vec![ScannedGame::new(Source::Epic, "a", "A")], held: 1, ..Default::default() };
    st.scan.running = true;
    st.bg_tx.send(BgMsg::ScanDone { report, added: 0, only: None }).unwrap();
    st.poll_background();
    assert_eq!(st.scan.last.as_ref().unwrap().total, 2);
}

#[test]
fn new_games_count_survives_a_partial_reload_and_skips_excluded_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(&mut st, &[ScannedGame::new(Source::Lutris, "1", "A")], &[Source::Lutris]);
    // What a scan with library add-ons does: the scan starts, the built-in libraries are
    // merged and reported early (ScanPartial reloads), then ScanDone arrives.
    st.scan.running = true;
    st.scan.known_before = Some(st.library.games.iter().map(|g| g.id).collect());
    let games = [
        ScannedGame::new(Source::Lutris, "1", "A"),
        ScannedGame::new(Source::Lutris, "2", "B"),
        ScannedGame::new(Source::Lutris, "3", "Proton 9.0"),
    ];
    Db::open(&st.paths.db_file()).unwrap().merge_scan(&games, &[Source::Lutris]).unwrap();
    st.bg_tx
        .send(BgMsg::ScanPartial {
            per_source: vec![],
            elsewhere: vec![],
            part_errors: vec![],
            total: 3,
            elapsed: Duration::ZERO,
        })
        .unwrap();
    st.poll_background();
    st.bg_tx.send(BgMsg::ScanDone { report: ScanReport::default(), added: 2, only: None }).unwrap();
    st.poll_background();
    assert_eq!(st.scan.last.as_ref().unwrap().added, 1, "B is new; the Proton entry doesn't count");
}

/// A rescan of Steam alone (after the Steam name lookup) keeps the other libraries' counts.
#[test]
fn rescan_of_one_library_keeps_the_other_counts() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.scan.last = Some(ScanSummary {
        total: 30,
        added: 0,
        per_source: vec![(Source::Steam, 10, None), (Source::Lutris, 20, None)],
        elsewhere: vec![(Source::Lutris, vec![Source::Steam])],
        part_errors: vec![],
        elapsed: Duration::from_millis(80),
    });
    st.scan.running = true;
    let mut report = ScanReport::default();
    report.per_source.push((Source::Steam, crate::scan::SourceReport { found: 25, ..Default::default() }));
    st.bg_tx.send(BgMsg::ScanDone { report, added: 0, only: Some(vec![Source::Steam]) }).unwrap();
    st.poll_background();
    let last = st.scan.last.as_ref().unwrap();
    assert_eq!(last.per_source, vec![(Source::Steam, 25, None), (Source::Lutris, 20, None)]);
    assert_eq!(last.total, 45);
    assert_eq!(last.elsewhere, [(Source::Lutris, vec![Source::Steam])]);
    assert_eq!(last.elapsed, Duration::from_millis(80));
}

/// A part of a library that failed (Epic's own launcher) stays failed in Settings while
/// another library is rescanned on its own, and clears when its own library is.
#[test]
fn a_failed_part_stays_until_its_library_is_rescanned() {
    use crate::scan::{Part, PartError, SourceReport};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let failed = PartError { part: Part::EpicLauncher, error: "couldn't read it".into(), folder: None };
    st.scan.last = Some(ScanSummary {
        total: 30,
        added: 0,
        per_source: vec![(Source::Steam, 10, None), (Source::Epic, 20, None)],
        elsewhere: vec![],
        part_errors: vec![failed.clone()],
        elapsed: Duration::from_millis(80),
    });
    let rescan = |st: &mut AppState, only: Source| {
        st.scan.running = true;
        let mut report = ScanReport::default();
        report.per_source.push((only, SourceReport { found: 5, ..Default::default() }));
        st.bg_tx.send(BgMsg::ScanDone { report, added: 0, only: Some(vec![only]) }).unwrap();
        st.poll_background();
        st.scan.last.as_ref().unwrap().part_errors.clone()
    };
    assert_eq!(rescan(&mut st, Source::Steam), [failed]);
    assert_eq!(rescan(&mut st, Source::Epic), []);
}

#[test]
fn remove_sticks_for_scanned_games_and_deletes_manual_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let games = [ScannedGame::new(Source::Steam, "239140", "Dying Light"), ScannedGame::new(Source::Steam, "1", "X")];
    scanned(&mut st, &games, &[Source::Steam]);
    let id = id_of(&st, "Dying Light");
    st.set_tags(id, vec!["Zombies".into()]);
    st.remove_game(id);
    // Gone from the normal views at once…
    let visible = st.library.filter(&crate::library::Filter::default());
    assert!(!visible.iter().any(|&i| st.library.games[i].id == id));
    // …and the next scan doesn't bring it back (user data kept for a restore).
    scanned(&mut st, &games, &[Source::Steam]);
    let g = st.library.get(id).unwrap();
    assert!(g.hidden);
    assert_eq!(g.tags, vec!["Zombies".to_string()]);
    st.restore_game(id);
    assert!(!st.library.get(id).unwrap().hidden);
    // A game added by hand is really deleted.
    st.add_manual_game(
        "Mine",
        LaunchSpec::Command { program: "/bin/true".into(), args: vec![], cwd: None, env: vec![] },
        Art::default(),
    );
    let m = id_of(&st, "Mine");
    st.remove_game(m);
    assert!(st.library.get(m).is_none());
    assert!(st.db.get(m).unwrap().is_none());
}

#[test]
fn steam_game_with_custom_command_records_playtime_and_failed_launch_is_not_a_play() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(
        &mut st,
        &[ScannedGame::new(Source::Steam, "42", "Direct"), ScannedGame::new(Source::Steam, "43", "Broken")],
        &[Source::Steam],
    );
    let id = id_of(&st, "Direct");
    st.set_launch_override(id, Some(LaunchOverride { command: Some("/bin/sleep 1".into()), ..Default::default() }));
    st.launch(id);
    assert_eq!(st.launcher.launch_kind(id), Some(ResolvedKind::Process));
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "game never exited");
    let g = st.db.get(id).unwrap().unwrap();
    assert!(g.playtime_secs >= 1, "playtime not recorded: {}", g.playtime_secs);
    assert_eq!(g.play_count, 1);
    assert_eq!(st.library.get(id).unwrap().playtime_secs, g.playtime_secs);
    assert!(st.library.get(id).unwrap().last_played.is_some());
    // Not started through Steam: no rescan of the real Steam data was asked for.
    assert!(!st.scan.running && st.rescan_at.is_none());

    let bad = id_of(&st, "Broken");
    // Fails after a moment (crash at start): no play count, no playtime.
    st.set_launch_override(
        bad,
        Some(LaunchOverride { command: Some("sh -c 'sleep 1.2; exit 3'".into()), ..Default::default() }),
    );
    st.launch(bad);
    assert_eq!(st.library.get(bad).unwrap().play_count, 1);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "never exited");
    let g = st.db.get(bad).unwrap().unwrap();
    assert_eq!((g.play_count, g.last_played, g.playtime_secs), (0, None, 0));
    let g = st.library.get(bad).unwrap();
    assert_eq!((g.play_count, g.last_played), (0, None));
    assert!(st.toasts.iter().any(|t| t.error), "failure toast");
}

/// Every play session is kept in the play history: when it started, how long, how it ended.
/// A launch that fails at once and a game's other actions are not play.
#[test]
fn play_sessions_are_kept_with_how_they_ended() {
    use crate::history::Ended;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(
        &mut st,
        &[
            ScannedGame::new(Source::Steam, "42", "Short"),
            ScannedGame::new(Source::Steam, "43", "Broken"),
            ScannedGame::new(Source::Steam, "44", "Long"),
        ],
        &[Source::Steam],
    );
    let cmd = |st: &mut AppState, id, c: &str| {
        st.set_launch_override(id, Some(LaunchOverride { command: Some(c.into()), ..Default::default() }))
    };
    let (short, bad, long) = (id_of(&st, "Short"), id_of(&st, "Broken"), id_of(&st, "Long"));
    let kept = |st: &AppState, id| st.db.sessions().unwrap().into_iter().filter(|s| s.game == id).collect::<Vec<_>>();
    cmd(&mut st, short, "/bin/sleep 1");
    cmd(&mut st, bad, "sh -c 'sleep 1.2; exit 3'");
    cmd(&mut st, long, "/bin/sleep 30");
    let before = now_unix();
    st.launch(short);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "game never exited");
    let [s] = kept(&st, short)[..] else { panic!("{:?}", kept(&st, short)) };
    assert!(s.secs >= 1 && s.ended == Ended::Closed, "{s:?}");
    assert!((before..=before + 2).contains(&s.started), "{s:?} launched at {before}");

    st.launch(bad);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "never exited");
    assert!(kept(&st, bad).is_empty(), "a failed start is not play");

    st.launch(long);
    std::thread::sleep(Duration::from_millis(1200));
    st.launcher.stop_game(long);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "never stopped");
    let [s] = kept(&st, long)[..] else { panic!("{:?}", kept(&st, long)) };
    assert_eq!(s.ended, Ended::Stopped);
    // Stopped once is not stopped for good: the next run that closes by itself reads closed.
    cmd(&mut st, long, "/bin/sleep 1");
    st.launch(long);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()), "never exited");
    let ended: Vec<Ended> = kept(&st, long).iter().map(|s| s.ended).collect();
    assert_eq!(ended, [Ended::Stopped, Ended::Closed]);

    assert_eq!(st.db.sessions().unwrap().len(), 3);
    // Read again with the library (a fold may have moved some).
    let generation = st.history.generation;
    st.reload_library();
    assert!(st.history.generation > generation);
    assert_eq!(st.history.of_game(long), kept(&st, long).as_slice());
}

/// A session starts when the game does: a later `Started` (a Steam update first, say) moves its
/// start. A game's other actions (a settings tool) are no play and keep no session.
#[test]
fn a_session_starts_with_the_game_and_other_actions_keep_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(&mut st, &[ScannedGame::new(Source::Steam, "42", "Updated")], &[Source::Steam]);
    let id = id_of(&st, "Updated");
    st.game_started(id);
    assert!(st.session_starts.is_empty(), "nothing launched: no start to move");
    st.session_starts.insert(id, 1_000);
    let before = now_unix();
    st.game_started(id);
    assert!(st.session_starts[&id] >= before, "{:?}", st.session_starts);
    st.game_exited(id, 60);
    let [s] = st.db.sessions().unwrap()[..] else { panic!("{:?}", st.db.sessions()) };
    assert!(s.started >= before && s.secs == 60, "{s:?}");
    assert_eq!(st.history.of_game(id), [s]);
    // Another action's run.
    st.session_starts.insert(id, before);
    st.non_play_sessions.insert(id);
    st.game_exited(id, 60);
    assert_eq!(st.db.sessions().unwrap().len(), 1, "not play");
    assert!(st.session_starts.is_empty());
}

/// A game another Lodestar followed (a desktop shortcut's `--play`) ended: that one keeps the
/// session, and this one reads the history again a moment later to show it.
#[test]
fn the_history_is_read_again_after_another_lodestars_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    scanned(&mut st, &[ScannedGame::new(Source::Steam, "42", "Elsewhere")], &[Source::Steam]);
    let id = id_of(&st, "Elsewhere");
    let s = crate::history::Session { game: id, started: 1_000, secs: 60, ended: crate::history::Ended::Closed };
    st.db.add_session(&s).unwrap();
    st.run_due_history_reload();
    assert!(st.history.of_game(id).is_empty(), "nothing due");
    st.history_reload_at = Some(Instant::now() + Duration::from_secs(60));
    st.run_due_history_reload();
    assert!(st.history.of_game(id).is_empty(), "not yet");
    st.history_reload_at = Some(Instant::now());
    st.run_due_history_reload();
    assert_eq!(st.history.of_game(id), [s]);
    assert!(st.history_reload_at.is_none());
}

#[test]
fn playtime_is_counted_by_how_the_game_ran() {
    assert!(records_own_playtime(Some(ResolvedKind::Process)));
    assert!(records_own_playtime(Some(ResolvedKind::SteamShortcut { appid: 1 })));
    assert!(!records_own_playtime(Some(ResolvedKind::Steam { appid: 1 })));
    // URL launches only end a session (and so count) when folder tracking followed them.
    assert!(records_own_playtime(Some(ResolvedKind::OpenUrl)));
    assert!(!records_own_playtime(None));
}

#[test]
fn toast_width_is_bounded() {
    assert_eq!(toast_width(50.0, 1600.0), 240.0);
    assert_eq!(toast_width(300.4, 1600.0), 301.0);
    assert_eq!(toast_width(2000.0, 1600.0), 460.0);
    // Narrow window: never wider than the screen.
    assert!(toast_width(2000.0, 360.0) <= 360.0 - 48.0);
}

#[test]
fn an_unknown_focus_counts_as_left_for_the_game() {
    assert!(focus_left_for_game(true, Some(true), Some(false)));
    assert!(focus_left_for_game(true, Some(true), None), "known → unknown: gone, as for the gate");
    assert!(!focus_left_for_game(true, Some(true), Some(true)));
    assert!(!focus_left_for_game(true, None, Some(false)), "never had it");
    assert!(!focus_left_for_game(false, Some(true), Some(false)), "no game: nothing to protect");
}

#[test]
fn the_player_is_told_when_a_themes_folder_is_made_while_themes_may_be_away() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    crate::theme::identities::make_themes_folder(st.themes.themes_dir()).unwrap();
    st.poll_background();
    st.poll_background();
    let told = st.toasts.iter().filter(|t| t.text == crate::theme::identities::AWAY_NOTICE).count();
    assert_eq!(told, 1);
}

fn with_themes_saved_as(dir: &std::path::Path, desktop: &str, controller: &str) -> AppState {
    let mut st = AppState::for_test(dir);
    st.config.desktop_theme = desktop.into();
    st.desktop_theme = st.themes.load(desktop);
    st.config.controller.theme = controller.into();
    st.controller_theme = st.themes.load(controller);
    st
}

/// A choice saved under a theme's older name or in other case is that theme: theme checks
/// (In use, Remove, Theme options, reloads) compare the list's own key.
#[test]
fn a_saved_choice_names_its_theme_by_the_lists_key() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = with_themes_saved_as(dir.path(), "Playnite Classic", "meridian");
    assert_eq!(st.theme_key(Part::Desktop), "Top Bar");
    assert_eq!(st.theme_key(Part::Controller), "Meridian");
    assert!(st.uses_theme("Top Bar") && st.uses_theme("Meridian") && !st.uses_theme("Lodestar"));
    // Controller mode's theme menu previews by swapping the loaded theme: still Meridian.
    st.controller_theme = st.themes.load("Shelf");
    assert_eq!(st.theme_key(Part::Controller), "Meridian");
    // A choice that names no installed theme: Lodestar, which is drawn in its place.
    st.config.desktop_theme = "Gone Theme".into();
    st.desktop_theme = st.themes.load("Gone Theme");
    assert_eq!(st.theme_key(Part::Desktop), "Lodestar");
    assert_eq!(st.config.desktop_theme, "Gone Theme", "nothing is written back");
    // Also while controller mode previews another theme.
    st.config.controller.theme = "Gone Theme".into();
    st.controller_theme = st.themes.load("Shelf");
    assert_eq!(st.theme_key(Part::Controller), "Lodestar");
}

/// A saved theme that is listed but fails to load shows Lodestar as chosen, as a missing one
/// does, since Lodestar is drawn in its place. It is still the theme set: removing it switches
/// away from it, and once it loads again it is chosen again.
#[test]
fn a_saved_theme_that_fails_to_load_shows_the_theme_drawn_instead() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let theme = st.themes.themes_dir().join("mine");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::write(theme.join("theme.toml"), "[theme]\nname = \"Mine\"\n").unwrap();
    st.themes.refresh();
    std::fs::write(theme.join("theme.toml"), "this is = = not toml").unwrap();
    st.config.desktop_theme = "MINE".into();
    st.desktop_theme = st.themes.load("MINE");
    assert_eq!(st.desktop_theme.key, "Lodestar");
    assert_eq!(st.theme_key(Part::Desktop), "Lodestar");
    assert!(st.uses_theme("mine"));
    std::fs::write(theme.join("theme.toml"), "[theme]\nname = \"Mine\"\n").unwrap();
    st.reload_theme("mine");
    assert_eq!((st.desktop_theme.key.as_str(), st.theme_key(Part::Desktop)), ("mine", "mine"));
    std::fs::write(theme.join("theme.toml"), "this is = = not toml").unwrap();
    st.desktop_theme = st.themes.load("mine");
    assert_eq!(st.theme_key(Part::Desktop), "Lodestar");
    st.leave_theme("mine");
    assert_eq!(st.config.desktop_theme, "Lodestar");
}

/// While the saved theme fails to load, picking colours for its mode or rebuilding its files
/// keeps it as the choice, with Lodestar drawn in its place, as at start.
#[test]
fn colours_and_reloads_keep_a_saved_theme_that_fails_to_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let theme = st.themes.themes_dir().join("mine");
    crate::test_support::write_file(&theme.join("theme.toml"), "[theme]\nname = \"Mine\"\n");
    st.themes.refresh();
    std::fs::write(theme.join("theme.toml"), "this is = = not toml").unwrap();
    st.config.desktop_theme = "mine".into();
    st.config.controller.theme = "mine".into();
    st.desktop_theme = st.themes.load("mine");
    st.controller_theme = st.themes.load("mine");

    st.set_color_scheme(Part::Desktop, Some("dark".into()));
    st.set_color_scheme(Part::Controller, None);
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("mine", "mine"));
    assert_eq!(st.config.desktop_color_scheme.as_deref(), Some("dark"));
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("Lodestar", "Lodestar"));
    assert!(st.toasts.iter().any(|t| t.text.contains("couldn't be loaded")), "the player is told why");

    st.reload_theme("mine");
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("mine", "mine"));
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!((saved.desktop_theme.as_str(), saved.controller.theme.as_str()), ("mine", "mine"));

    // Once it loads again, it is drawn again.
    std::fs::write(theme.join("theme.toml"), "[theme]\nname = \"Mine\"\n").unwrap();
    st.reload_theme("mine");
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("mine", "mine"));
}

/// A theme that goes is left first by each mode set to it, also under another spelling.
#[test]
fn a_theme_saved_in_other_case_is_left_before_it_goes() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = with_themes_saved_as(dir.path(), "meridian", "MERIDIAN");
    st.leave_theme("Shelf");
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("meridian", "MERIDIAN"));
    st.leave_theme("Meridian");
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("Lodestar", "Lodestar"));
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("Lodestar", "Lodestar"));
}

/// A theme whose files changed (installed again, options rebuilt) loads again where it is
/// set, also under another spelling.
#[test]
fn a_changed_theme_saved_in_other_case_loads_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = with_themes_saved_as(dir.path(), "meridian", "Playnite Classic");
    let (desktop, controller) = (st.desktop_theme.clone(), st.controller_theme.clone());
    st.reload_theme("Shelf");
    assert!(Arc::ptr_eq(&desktop, &st.desktop_theme) && Arc::ptr_eq(&controller, &st.controller_theme));
    st.reload_theme("Meridian");
    assert!(!Arc::ptr_eq(&desktop, &st.desktop_theme), "the desktop loads Meridian again");
    st.reload_theme("Top Bar");
    assert!(!Arc::ptr_eq(&controller, &st.controller_theme), "controller mode loads Top Bar again");
}

/// A launch whose game never started is no play: the player stopped the wait while the store
/// client (or Steam, processing the game's shaders) got it ready. Its play count and last played
/// are taken back, it keeps no session, and it is none of the plays its saves are backed up after.
/// A game that ran still counts.
#[test]
fn a_launch_that_never_started_is_no_play() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let game_dir = dir.path().join("prefix/drive_c/Games/Overwatch");
    std::fs::create_dir_all(&game_dir).unwrap();
    let mut g = ScannedGame::new(Source::BattleNet, "Pro", "Overwatch");
    // A harmless stand-in for the client: never shows the game in its folder.
    g.launch = Some(LaunchSpec::Command { program: "sleep".into(), args: vec!["30".into()], cwd: None, env: vec![] });
    g.install_dir = Some(game_dir);
    g.installed = true;
    scanned(&mut st, &[g], &[Source::BattleNet]);
    let id = id_of(&st, "Overwatch");
    st.saves.started = true;
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
    st.config.save_backups.set_when(crate::saves::rules::When::EveryPlays(3));
    st.launch(id);
    assert_eq!(st.library.get(id).unwrap().play_count, 1, "counted at launch");
    assert!(crate::ui::launching::starting(&st, id));
    st.launcher.stop_game(id);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.active_games().is_empty()), "stopped");
    assert!(st.launcher.ended_unstarted(id));
    let g = st.library.get(id).unwrap();
    assert_eq!((g.play_count, g.last_played), (0, None), "taken back");
    assert!(st.db.sessions().unwrap().is_empty());
    assert_eq!(st.plays_since_backup(id), 0);
    // Nor is it backed up when that is after every play.
    st.config.save_backups.set_when(crate::saves::rules::When::AfterPlay);
    st.game_exited(id, 0);
    assert!(!st.saves.busy);
    st.config.save_backups.set_when(crate::saves::rules::When::EveryPlays(3));
    // Launched again: no longer a launch that ended unstarted.
    st.launch(id);
    assert!(!st.launcher.ended_unstarted(id));
    st.game_exited(id, 60);
    assert_eq!(st.plays_since_backup(id), 1, "one that ran is a play");
    st.launcher.stop_game(id);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.active_games().is_empty()));
    assert_eq!(st.plays_since_backup(id), 1);
}

/// A store's app that never starts the game, such as one that waits for a sign-in: once the wait
/// gives up, the player is told what to do. Not when they stopped it themselves.
#[test]
fn a_game_its_store_never_started_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let game_dir = dir.path().join("prefix/drive_c/Games/Far Cry");
    std::fs::create_dir_all(&game_dir).unwrap();
    let mut g = ScannedGame::new(Source::Ubisoft, "46", "Far Cry");
    g.launch = Some(LaunchSpec::Command { program: "sleep".into(), args: vec!["30".into()], cwd: None, env: vec![] });
    g.install_dir = Some(game_dir);
    g.installed = true;
    scanned(&mut st, &[g], &[Source::Ubisoft]);
    let id = id_of(&st, "Far Cry");
    let says = "Far Cry didn't start. Open Ubisoft Connect, sign in if it asks, and press Play again.";
    let told = |st: &AppState| st.toasts.iter().filter(|t| t.error && t.text == says).count();
    // The player stops the wait.
    st.launch(id);
    assert!(crate::ui::launching::starting(&st, id));
    st.launcher.stop_game(id);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.active_games().is_empty()), "stopped");
    assert!(st.launcher.ended_unstarted(id));
    assert_eq!(told(&st), 0);
    // The wait gives up.
    st.launch(id);
    st.launcher.pretend_gave_up(id);
    st.game_exited(id, 0);
    assert_eq!(told(&st), 1);
    assert_eq!(st.library.get(id).unwrap().play_count, 0);
    st.launcher.stop_game(id);
    assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.active_games().is_empty()));
    assert_eq!(told(&st), 1, "said once");
}

/// A user theme "mine" with a "dark" colour scheme, saved as both modes' choice and drawn.
fn mine_in_use(dir: &std::path::Path) -> AppState {
    let mut st = AppState::for_test(dir);
    crate::test_support::write_file(
        &st.themes.themes_dir().join("mine/theme.toml"),
        "[theme]\nname = \"Mine\"\n[palette]\naccent = \"#123456\"\n\
         [color_schemes.dark]\npalette = { accent = \"#654321\" }\n",
    );
    st.themes.refresh();
    st.use_theme(Part::Desktop, "mine");
    st.use_theme(Part::Controller, "mine");
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("mine", "mine"));
    st
}

/// Picking a colour scheme and reloading a changed theme read it on the theme worker: the
/// theme drawn stays until the new one is ready, then it shows in one step, with one frame
/// asked for per theme loaded.
#[test]
fn a_colour_scheme_or_a_reload_reads_the_theme_off_the_ui_thread() {
    use crate::theme::full_loads_here;
    let dir = tempfile::tempdir().unwrap();
    let mut st = mine_in_use(dir.path());
    let held = st.hold_theme_loads();
    let read_here = full_loads_here();
    let (desktop, controller) = (st.desktop_theme.clone(), st.controller_theme.clone());

    st.set_color_scheme(Part::Desktop, Some("dark".into()));
    assert_eq!(held.started(), "mine");
    st.poll_background();
    assert!(Arc::ptr_eq(&st.desktop_theme, &desktop), "the old theme is drawn while the new one loads");
    assert_eq!(st.config.desktop_color_scheme.as_deref(), Some("dark"));
    assert!(st.theme_loads_pending());
    held.release();
    st.settle_theme_loads();
    assert_eq!(st.desktop_theme.file.palette.accent.to_hex(), "#654321");
    assert_eq!(held.woken(), 1);

    std::fs::write(
        st.themes.themes_dir().join("mine/theme.toml"),
        "[theme]\nname = \"Mine\"\n[palette]\naccent = \"#abcdef\"\n",
    )
    .unwrap();
    st.reload_theme("mine");
    // One load at a time: the desktop's, then controller mode's.
    assert_eq!(held.started(), "mine");
    held.release();
    assert_eq!(held.started(), "mine");
    st.poll_background();
    assert!(Arc::ptr_eq(&st.controller_theme, &controller));
    held.release();
    st.settle_theme_loads();
    assert_eq!(st.desktop_theme.file.palette.accent.to_hex(), "#abcdef");
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#abcdef");
    assert_eq!(held.woken(), 3);
    assert_eq!(full_loads_here(), read_here, "nothing was read on the UI thread");
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("mine", "mine"));
}

/// A theme folder deleted while its reload waits: Lodestar's own theme is drawn in its place,
/// the player is told, and the choice stays saved.
#[test]
fn a_theme_deleted_while_it_reloads_is_drawn_as_lodestar_and_stays_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = mine_in_use(dir.path());
    let held = st.hold_theme_loads();
    st.reload_theme("mine");
    held.started();
    std::fs::remove_dir_all(st.themes.themes_dir().join("mine")).unwrap();
    held.release();
    held.started();
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("Lodestar", "Lodestar"));
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("mine", "mine"));
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!((saved.desktop_theme.as_str(), saved.controller.theme.as_str()), ("mine", "mine"));
    assert!(st.toasts.iter().any(|t| t.text == "Theme “mine” couldn't be loaded, using Lodestar"));
}

/// A loader that panics ends like a theme that can't be read, never in a load that waits for
/// ever.
#[test]
fn a_theme_load_that_panics_ends_with_lodestar_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = mine_in_use(dir.path());
    st.load_themes_with(Box::new(|_, _| panic!("a broken loader")));
    st.reload_theme("mine");
    st.settle_theme_loads();
    assert_eq!(st.desktop_theme.key, "Lodestar");
    assert_eq!(st.config.desktop_theme, "mine");
    assert!(st.toasts.iter().any(|t| t.text.contains("couldn't be loaded")));
}

/// A built-in theme is shown at once, and a load of a user theme asked for that mode before
/// is dropped when it lands.
#[test]
fn a_built_in_theme_shows_at_once_and_drops_an_older_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = mine_in_use(dir.path());
    let held = st.hold_theme_loads();
    st.reload_theme("mine");
    assert_eq!(held.started(), "mine", "the desktop's");
    st.use_theme(Part::Desktop, "Meridian");
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("Meridian", "Meridian"));
    st.set_color_scheme(Part::Controller, None);
    held.release();
    assert_eq!(held.started(), "mine", "controller mode's newer load");
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("Meridian", "Meridian"));
    assert_eq!(st.controller_theme.key, "mine");
}

/// Two user themes, "a" (with a "dark" colour scheme) and "b"; both modes use Lodestar.
fn two_user_themes(dir: &std::path::Path) -> AppState {
    let mut st = AppState::for_test(dir);
    let themes = st.themes.themes_dir().to_path_buf();
    crate::test_support::write_file(
        &themes.join("a/theme.toml"),
        "[theme]\nname = \"A\"\n[palette]\naccent = \"#111111\"\n\
         [color_schemes.dark]\npalette = { accent = \"#222222\" }\n",
    );
    crate::test_support::write_file(&themes.join("b/theme.toml"), "[theme]\nname = \"B\"\n");
    st.themes.refresh();
    st
}

/// A switch to a user theme reads it on the theme worker: until it lands, the theme drawn and
/// the saved choice are the old ones; then it shows, is saved and is said in one step.
#[test]
fn a_switch_shows_the_theme_and_saves_it_only_once_it_is_read() {
    use crate::theme::full_loads_here;
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let read_here = full_loads_here();
    let shown = st.desktop_theme.clone();

    let ticket = st.use_theme_then(Part::Desktop, "a", crate::app::Then::Say("Theme changed".into()));
    assert_eq!(held.started(), "a");
    st.poll_background();
    assert!(Arc::ptr_eq(&st.desktop_theme, &shown));
    assert_eq!(st.config.desktop_theme, "Lodestar");
    assert_eq!(crate::config::Config::load(&st.paths).desktop_theme, "Lodestar", "nothing saved yet");
    assert_eq!(st.theme_outcome(ticket), None);
    assert!(!st.toasts.iter().any(|t| t.text == "Theme changed"));
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("a", "a"));
    assert_eq!(crate::config::Config::load(&st.paths).desktop_theme, "a");
    assert_eq!(st.theme_outcome(ticket), Some(Ok(())));
    assert!(st.toasts.iter().any(|t| t.text == "Theme changed"));
    assert_eq!(held.woken(), 1);
    assert_eq!(full_loads_here(), read_here, "nothing was read on the UI thread");
}

/// A switch to a theme that turns out unreadable keeps the theme shown and the saved choice,
/// and says why.
#[test]
fn a_switch_to_a_theme_that_cant_be_read_keeps_the_theme_and_the_choice() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    std::fs::write(st.themes.themes_dir().join("b/theme.toml"), "this is = = not toml").unwrap();
    let held = st.hold_theme_loads();
    let shown = st.controller_theme.clone();
    let ticket = st.use_theme_then(Part::Controller, "b", crate::app::Then::Say("Theme changed".into()));
    held.started();
    held.release();
    st.settle_theme_loads();
    assert!(Arc::ptr_eq(&st.controller_theme, &shown));
    assert_eq!(st.config.controller.theme, "Lodestar");
    let why = "Theme “b” couldn't be loaded";
    assert_eq!(st.theme_outcome(ticket), Some(Err(why.to_string())));
    assert!(st.toasts.iter().any(|t| t.text == why) && !st.toasts.iter().any(|t| t.text == "Theme changed"));
    assert!(st.themes.failed_to_load("b"));
}

/// A second switch while the first is read: the second wins, and the first's result is
/// dropped when it lands.
#[test]
fn the_newest_switch_wins_over_one_still_being_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let first = st.use_theme_then(Part::Desktop, "a", crate::app::Then::Say("Theme changed".into()));
    assert_eq!(held.started(), "a");
    let second = st.use_theme_then(Part::Desktop, "b", crate::app::Then::Say("Theme changed".into()));
    held.release();
    assert_eq!(held.started(), "b");
    st.poll_background();
    assert_eq!(st.desktop_theme.key, "Lodestar", "a's result was dropped");
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("b", "b"));
    assert_eq!((st.theme_outcome(first), st.theme_outcome(second)), (None, Some(Ok(()))));
    assert_eq!(st.toasts.iter().filter(|t| t.text == "Theme changed").count(), 1);
}

/// A theme removed while a switch to it is read: the switch is dropped, and the theme shown
/// before a live preview of it comes back.
#[test]
fn leaving_a_theme_drops_a_switch_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let before = st.controller_theme.clone();
    let ticket = st.use_theme_then(Part::Controller, "a", crate::app::Then::RestoreOnFail(before.clone()));
    held.started();
    st.controller_theme = Arc::new(crate::theme::Theme::new("a", Default::default(), None));
    st.leave_theme("a");
    assert!(Arc::ptr_eq(&st.controller_theme, &before), "the preview of the theme going is put away");
    held.release();
    st.settle_theme_loads();
    assert!(Arc::ptr_eq(&st.controller_theme, &before));
    assert_eq!(st.config.controller.theme, "Lodestar");
    assert_eq!(st.theme_outcome(ticket), None);
}

/// A colour scheme picked while a switch is read applies to the theme it switches to.
#[test]
fn a_colour_scheme_picked_during_a_switch_keeps_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let ticket = st.use_theme(Part::Desktop, "a");
    assert_eq!(held.started(), "a");
    st.set_color_scheme(Part::Desktop, Some("dark".into()));
    held.release();
    assert_eq!(held.started(), "a", "asked again with the scheme");
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("a", "a"));
    assert_eq!(st.desktop_theme.file.palette.accent.to_hex(), "#222222");
    assert_eq!(st.theme_outcome(ticket), Some(Ok(())));
}

/// The saved theme's files changing while a switch to another is read never undo the
/// switch; the theme switched to changing is read again.
#[test]
fn a_reload_during_a_switch_never_undoes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    st.use_theme(Part::Desktop, "a");
    assert_eq!(st.desktop_theme.key, "a");
    let held = st.hold_theme_loads();
    st.use_theme(Part::Desktop, "b");
    assert_eq!(held.started(), "b");
    st.reload_theme("a");
    held.release();
    st.settle_theme_loads();
    assert!(held.none_started(), "a was not read again");
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("b", "b"));

    st.use_theme(Part::Desktop, "a");
    assert_eq!(held.started(), "a");
    std::fs::write(st.themes.themes_dir().join("a/theme.toml"), "[theme]\nname = \"A2\"\n").unwrap();
    st.reload_theme("a");
    held.release();
    assert_eq!(held.started(), "a", "read again");
    held.release();
    st.settle_theme_loads();
    assert_eq!(st.desktop_theme.file.theme.name, "A2");
}

/// A save in the theme creator of the theme a switch is reading, made after the worker read
/// its files, is read again: the switch lands with the saved change.
#[test]
fn a_save_of_the_theme_a_switch_reads_is_read_again() {
    for part in [Part::Desktop, Part::Controller] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = two_user_themes(dir.path());
        let (read_tx, read) = crossbeam_channel::unbounded::<String>();
        let (go, go_rx) = crossbeam_channel::unbounded::<()>();
        st.load_themes_with(Box::new(move |info, scheme| {
            let theme = crate::theme::load_info(info, scheme);
            let _ = read_tx.send(info.key.clone());
            go_rx.recv_timeout(crate::theme::worker::BACKSTOP).map_err(|_| "held past the backstop".to_string())?;
            theme
        }));
        st.use_theme(part, "b");
        assert_eq!(read.recv_timeout(crate::theme::worker::BACKSTOP).unwrap(), "b");
        std::fs::write(st.themes.themes_dir().join("b/theme.toml"), "[theme]\nname = \"B2\"\n").unwrap();
        st.reload_drawn("b");
        go.send(()).unwrap();
        assert_eq!(read.recv_timeout(crate::theme::worker::BACKSTOP).unwrap(), "b", "read again");
        go.send(()).unwrap();
        st.settle_theme_loads();
        let (drawn, saved) = match part {
            Part::Desktop => (&st.desktop_theme, &st.config.desktop_theme),
            Part::Controller => (&st.controller_theme, &st.config.controller.theme),
        };
        assert_eq!((drawn.file.theme.name.as_str(), saved.as_str()), ("B2", "b"), "{part:?}");
    }
}

/// The theme a mode shows is saved in the creator, or installed again, while a switch of that
/// mode to another theme is read, and the switch fails: the mode shows the changed theme, also
/// when the switch was chosen from a live preview of another theme, or its theme was saved too.
#[test]
fn a_change_to_the_theme_kept_by_a_failing_switch_shows_when_it_fails() {
    let cases = [
        (Part::Desktop, "save"),
        (Part::Controller, "save"),
        (Part::Desktop, "install"),
        (Part::Controller, "install"),
        (Part::Controller, "save during a preview"),
        (Part::Desktop, "save of both"),
    ];
    for (part, change) in cases {
        let dir = tempfile::tempdir().unwrap();
        let mut st = two_user_themes(dir.path());
        st.use_theme(part, "a");
        let held = st.hold_theme_loads();
        let themes = st.themes.themes_dir().to_path_buf();
        std::fs::write(themes.join("b/theme.toml"), "not = = toml").unwrap();
        let then = if change == "save during a preview" {
            let before = st.controller_theme.clone();
            st.controller_theme = crate::theme::default_theme(None);
            crate::app::Then::RestoreOnFail(before)
        } else {
            crate::app::Then::Quiet
        };
        st.use_theme_then(part, "b", then);
        assert_eq!(held.started(), "b");
        std::fs::write(themes.join("a/theme.toml"), "[theme]\nname = \"A2\"\n").unwrap();
        if change == "install" {
            st.reload_theme("a");
        } else {
            st.reload_drawn("a");
        }
        if change == "save of both" {
            st.reload_drawn("b");
            held.release();
            assert_eq!(held.started(), "b", "read again");
        }
        held.release();
        held.release();
        st.settle_theme_loads();
        let (drawn, saved) = match part {
            Part::Desktop => (&st.desktop_theme, &st.config.desktop_theme),
            Part::Controller => (&st.controller_theme, &st.config.controller.theme),
        };
        assert_eq!((drawn.file.theme.name.as_str(), saved.as_str()), ("A2", "a"), "{part:?} {change}");
    }
}

/// A colour scheme picked while a switch is read that then fails: the theme the mode keeps
/// shows with that scheme, also when the switch was chosen from a live preview.
#[test]
fn a_scheme_picked_during_a_failing_switch_shows_on_the_theme_kept() {
    for (part, from_preview) in [(Part::Desktop, false), (Part::Controller, false), (Part::Controller, true)] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = two_user_themes(dir.path());
        st.use_theme(part, "a");
        let held = st.hold_theme_loads();
        std::fs::write(st.themes.themes_dir().join("b/theme.toml"), "not = = toml").unwrap();
        let then = if from_preview {
            let before = st.controller_theme.clone();
            st.controller_theme = crate::theme::default_theme(None);
            crate::app::Then::RestoreOnFail(before)
        } else {
            crate::app::Then::Quiet
        };
        st.use_theme_then(part, "b", then);
        assert_eq!(held.started(), "b");
        st.set_color_scheme(part, Some("dark".into()));
        for _ in 0..3 {
            held.release();
        }
        st.settle_theme_loads();
        let (drawn, saved) = match part {
            Part::Desktop => (&st.desktop_theme, &st.config.desktop_theme),
            Part::Controller => (&st.controller_theme, &st.config.controller.theme),
        };
        assert_eq!((drawn.file.palette.accent.to_hex().as_str(), saved.as_str()), ("#222222", "a"), "{part:?}");
    }
}

/// A screenshot run waits while a theme is read, so its shot shows the theme once it is in use.
#[test]
fn a_screenshot_waits_for_a_theme_being_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let held = st.hold_theme_loads();
    assert!(!st.screenshot_waits());
    st.use_theme(Part::Desktop, "b");
    assert_eq!(held.started(), "b");
    assert!(st.screenshot_waits());
    held.release();
    st.settle_theme_loads();
    assert!(!st.screenshot_waits());
    assert_eq!(st.desktop_theme.key, "b");
}

/// Settings saved by a Lodestar from before the saved themes had identities, beside a theme
/// folder "mine" and a theme folder "night" claiming the id "maker.night".
fn saved_before_identities(dir: &std::path::Path, desktop: &str, controller: &str) -> std::path::PathBuf {
    let st = AppState::for_test(dir);
    let themes = st.themes.themes_dir().to_path_buf();
    crate::test_support::write_file(&themes.join("mine/theme.toml"), "[theme]\nname = \"Mine\"\n");
    crate::test_support::write_file(
        &themes.join("night/theme.toml"),
        "[theme]\nname = \"Night Shelf\"\nid = \"maker.night\"\n",
    );
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        format!("desktop_theme = \"{desktop}\"\n\n[controller]\ntheme = \"{controller}\"\n"),
    );
    file
}

/// Settings from before: each mode shows the theme its key names, and learns that theme's
/// identity in memory, with nothing written at start.
#[test]
fn settings_from_before_show_their_themes_and_learn_their_identities_without_a_write() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved_before_identities(dir.path(), "mine", "shelf");
    let before = std::fs::read(&file).unwrap();
    let st = AppState::for_test_from_saved(dir.path());
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("mine", "Shelf"));
    assert_eq!((st.config.desktop_theme.as_str(), st.config.desktop_theme_id.as_str()), ("mine", "dir.mine"));
    assert_eq!(
        (st.config.controller.theme.as_str(), st.config.controller.theme_id.as_str()),
        ("shelf", "lodestar.shelf")
    );
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing is written at start");
}

/// A choice saved with its theme's identity finds the theme after its folder is renamed, and
/// takes the folder's new key, in memory until the next save.
#[test]
fn a_chosen_theme_with_an_id_is_found_after_its_folder_is_renamed() {
    let dir = tempfile::tempdir().unwrap();
    saved_before_identities(dir.path(), "Lodestar", "Lodestar");
    let mut st = AppState::for_test_from_saved(dir.path());
    st.use_theme(Part::Desktop, "night");
    st.use_theme(Part::Controller, "night");
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!((saved.desktop_theme.as_str(), saved.desktop_theme_id.as_str()), ("night", "maker.night"));
    assert_eq!((saved.controller.theme.as_str(), saved.controller.theme_id.as_str()), ("night", "maker.night"));
    let text = std::fs::read_to_string(st.paths.config_file()).unwrap();
    assert!(text.contains("desktop_theme = \"night\"\n"), "the key is still saved: {text}");
    drop(st);

    let themes = dir.path().join("data/themes");
    std::fs::rename(themes.join("night"), themes.join("night-2")).unwrap();
    let file = dir.path().join("config/config.toml");
    let before = std::fs::read(&file).unwrap();
    let st = AppState::for_test_from_saved(dir.path());
    assert_eq!((st.desktop_theme.key.as_str(), st.controller_theme.key.as_str()), ("night-2", "night-2"));
    assert_eq!((st.config.desktop_theme.as_str(), st.config.controller.theme.as_str()), ("night-2", "night-2"));
    assert_eq!(st.theme_key(Part::Desktop), "night-2");
    assert_eq!(st.controller_identity(), Some("maker.night"), "its choices stay with it");
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing is written at start");
}

/// A key and an identity that name two themes (a hand edit): the key wins, as an older
/// Lodestar, which reads only the key, shows that theme too.
#[test]
fn a_saved_key_wins_over_an_identity_that_names_another_theme() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved_before_identities(dir.path(), "mine", "Lodestar");
    std::fs::write(&file, "desktop_theme = \"mine\"\ndesktop_theme_id = \"maker.night\"\n").unwrap();
    let st = AppState::for_test_from_saved(dir.path());
    assert_eq!(st.desktop_theme.key, "mine");
    assert_eq!((st.config.desktop_theme.as_str(), st.config.desktop_theme_id.as_str()), ("mine", "dir.mine"));
    assert_eq!(st.theme_key(Part::Desktop), "mine");
    assert!(st.uses_theme("mine") && !st.uses_theme("night"));
}

/// "a" is shown, a switch to "b" is read, and "a" is saved in the creator meanwhile (which marks
/// the switch to show "a" again if it fails). A newer switch to "c" replaces it before it lands,
/// and both fail to read: the mode shows the saved "a", not "a" as it was before the save.
#[test]
fn a_saved_change_shows_when_a_newer_switch_replaces_a_marked_one_and_fails() {
    for part in [Part::Desktop, Part::Controller] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = two_user_themes(dir.path());
        let themes = st.themes.themes_dir().to_path_buf();
        crate::test_support::write_file(&themes.join("c/theme.toml"), "[theme]\nname = \"C\"\n");
        st.themes.refresh();
        st.use_theme(part, "a");
        let held = st.hold_theme_loads();
        std::fs::write(themes.join("b/theme.toml"), "not = = toml").unwrap();
        std::fs::write(themes.join("c/theme.toml"), "not = = toml").unwrap();
        st.use_theme(part, "b");
        assert_eq!(held.started(), "b");
        std::fs::write(themes.join("a/theme.toml"), "[theme]\nname = \"A2\"\n").unwrap();
        st.reload_drawn("a");
        st.use_theme(part, "c");
        for _ in 0..5 {
            held.release();
        }
        st.settle_theme_loads();
        let (drawn, saved) = match part {
            Part::Desktop => (&st.desktop_theme, &st.config.desktop_theme),
            Part::Controller => (&st.controller_theme, &st.config.controller.theme),
        };
        assert_eq!((drawn.file.theme.name.as_str(), saved.as_str()), ("A2", "a"), "{part:?}");
    }
}

/// As above with a colour scheme picked while the first switch is read: the mode shows "a" with
/// that scheme once the newer switch fails.
#[test]
fn a_scheme_picked_shows_when_a_newer_switch_replaces_a_marked_one_and_fails() {
    for part in [Part::Desktop, Part::Controller] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = two_user_themes(dir.path());
        let themes = st.themes.themes_dir().to_path_buf();
        crate::test_support::write_file(&themes.join("c/theme.toml"), "[theme]\nname = \"C\"\n");
        st.themes.refresh();
        st.use_theme(part, "a");
        let held = st.hold_theme_loads();
        std::fs::write(themes.join("b/theme.toml"), "not = = toml").unwrap();
        std::fs::write(themes.join("c/theme.toml"), "not = = toml").unwrap();
        st.use_theme(part, "b");
        assert_eq!(held.started(), "b");
        st.set_color_scheme(part, Some("dark".into()));
        st.use_theme(part, "c");
        for _ in 0..5 {
            held.release();
        }
        st.settle_theme_loads();
        let (drawn, saved) = match part {
            Part::Desktop => (&st.desktop_theme, &st.config.desktop_theme),
            Part::Controller => (&st.controller_theme, &st.config.controller.theme),
        };
        assert_eq!((drawn.file.palette.accent.to_hex().as_str(), saved.as_str()), ("#222222", "a"), "{part:?}");
    }
}

/// A switch is read again (a scheme picked) after its theme's folder was renamed to other case:
/// the switch waits for the theme found, under its own key.
#[test]
fn a_switch_asked_again_waits_for_the_theme_under_the_key_found() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = two_user_themes(dir.path());
    let themes = st.themes.themes_dir().to_path_buf();
    let held = st.hold_theme_loads();
    st.use_theme(Part::Desktop, "b");
    assert_eq!(held.started(), "b");
    assert_eq!(st.theme_switching_to(Part::Desktop), Some("b"));
    std::fs::rename(themes.join("b"), themes.join("B")).unwrap();
    st.themes.refresh();
    st.set_color_scheme(Part::Desktop, Some("dark".into()));
    assert_eq!(st.theme_switching_to(Part::Desktop), Some("B"));
    for _ in 0..3 {
        held.release();
    }
    st.settle_theme_loads();
    assert_eq!((st.desktop_theme.key.as_str(), st.config.desktop_theme.as_str()), ("B", "B"));
}
