//! Tests for the desktop UI's pure logic (+ an ignored helper that writes a large fake library).

use super::*;
use crate::library::Library;

pub(crate) fn fake_game(id: GameId, name: &str, source: Source) -> Game {
    Game {
        id,
        source,
        source_id: id.to_string(),
        installed: id % 3 != 0,
        playtime_secs: (id as u64 % 17) * 3600,
        last_played: if id % 4 == 0 { Some(1_700_000_000 + id) } else { None },
        added: id,
        favorite: id % 7 == 0,
        hidden: id % 50 == 0,
        tags: if id % 5 == 0 { vec!["RPG".into()] } else { vec![] },
        ..Game::blank(name)
    }
}

#[test]
fn counts_skip_hidden_and_group() {
    let games: Vec<Game> = (1..=100)
        .map(|i| fake_game(i, &format!("Game {i}"), if i % 2 == 0 { Source::Steam } else { Source::Desktop }))
        .collect();
    let lib = Library::new(games);
    let c = Counts::compute(&lib);
    assert_eq!(c.hidden, 2);
    assert_eq!(c.all, 98);
    assert_eq!(c.sources.iter().map(|s| s.1).sum::<usize>(), 98);
    assert_eq!(c.tags.len(), 1);
    assert_eq!(c.tags[0].0, "RPG");
    assert_eq!(c.generation, lib.generation);
}

/// The explorer's SOURCES counts and controller mode's store collections count the same games:
/// everything that isn't hidden, installed or not (a missing game is a game that isn't
/// installed). Hidden games count only under Hidden.
#[test]
fn explorer_and_controller_count_sources_alike() {
    use crate::library::{Collection, CollectionKind};
    let mut games: Vec<Game> = (1..=60)
        .map(|i| fake_game(i, &format!("Game {i}"), if i % 4 == 0 { Source::Desktop } else { Source::Steam }))
        .collect();
    for g in games.iter_mut().filter(|g| g.id % 8 == 0) {
        g.installed = false;
        g.missing = Some(Missing { since: 1_700_000_000, kept: false });
    }
    let lib = Library::new(games);
    let c = Counts::compute(&lib);
    for (key, n) in &c.sources {
        let s = key.as_source().unwrap();
        let coll = Collection { kind: CollectionKind::Source(s), name: String::new() };
        assert_eq!(lib.collection_games(&coll).len(), *n, "{s:?}");
        let visible = lib.games.iter().filter(|g| g.source == s && !g.hidden);
        assert_eq!(visible.count(), *n, "{s:?}");
    }
    let missing = lib.games.iter().filter(|g| g.missing.is_some() && !g.hidden).count();
    assert!(missing > 0 && c.not_installed >= missing, "missing games count as not installed");
}

#[test]
fn strip_html_basic() {
    assert_eq!(strip_html("plain text"), "plain text");
    assert_eq!(strip_html("<p>Hello &amp; <b>welcome</b></p><p>Second</p>"), "Hello & welcome\nSecond");
    assert_eq!(strip_html("<ul><li>One</li><li>Two</li></ul>"), "• One\n• Two");
    assert_eq!(strip_html("a < b"), "a < b");
    assert_eq!(strip_html("x &unknown; y"), "x &unknown; y");
    assert_eq!(strip_html("<br><br><br><br>z"), "z");
}

#[test]
fn play_state_uses_the_store_caps() {
    use details::{PlayState, play_state};
    let mut g = fake_game(1, "A", Source::Steam);
    g.installed = false;
    let caps = |can_install| StoreCaps { id: 1, can_install, ..Default::default() };
    assert_eq!(play_state(&g, None, None), PlayState::NotInstalled);
    assert_eq!(play_state(&g, None, Some(&caps(false))), PlayState::NotInstalled);
    assert_eq!(play_state(&g, None, Some(&caps(true))), PlayState::Install);
    assert_eq!(play_state(&g, Some(1), Some(&caps(true))), PlayState::Running);
    let gone = StoreCaps { not_in_steam_library: true, ..caps(true) };
    let there = crate::sharing_app::in_library::FromPc::Copy("Desktop");
    let paired = StoreCaps { from_pc: Some(there), ..caps(false) };
    assert_eq!(play_state(&g, None, Some(&paired)), PlayState::FromPc(there));
    assert_eq!(play_state(&g, None, Some(&gone)), PlayState::OpenInSteam, "no longer in the Steam library");
    let epic = StoreCaps { in_epic_launcher: true, ..caps(true) };
    assert_eq!(play_state(&g, None, Some(&epic)), PlayState::OpenEpicLauncher, "only Epic's launcher had it");
    let loads = Game { downloading: true, source: Source::Ea, ..g.clone() };
    assert_eq!(play_state(&loads, None, Some(&caps(true))), PlayState::ShowStore(Source::Ea), "never Play or Install");
    g.installed = true;
    assert_eq!(play_state(&g, None, Some(&caps(true))), PlayState::Play);
}

/// The Play row's store state is worked out for the game shown, even when an arrow key moved
/// the selection after this frame's cache was made (that briefly showed "Not installed").
#[test]
fn the_play_row_never_uses_another_games_store_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut a = fake_game(1, "A", Source::Steam);
    a.installed = false;
    a.launch = Some(LaunchSpec::Steam { appid: 620 });
    let mut b = fake_game(2, "B", Source::Steam);
    b.installed = false;
    b.launch = Some(LaunchSpec::Steam { appid: 630 });
    st.library = Library::new(vec![a, b]);
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    ui.refresh_caps(&st);
    assert!(ui.caps_for(1).is_some_and(|c| c.can_install) && ui.caps_for(2).is_none());
    // The selection moved to B this frame: B's state is computed now, A's stays cached.
    assert_eq!(ui.caps_now(&st, 2), StoreCaps::compute(&st, 2));
    assert!(ui.caps_now(&st, 2).can_install, "B can be installed through Steam");
    assert_eq!(ui.caps_now(&st, 1), *ui.caps_for(1).unwrap());
}

/// A rich description is parsed once per game, not every frame: the same parsed copy comes back
/// until another one arrives, and nothing is read while rich descriptions are off.
#[test]
fn rich_descriptions_are_parsed_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let scanned = [crate::model::ScannedGame::new(Source::Steam, "1", "Game")];
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&scanned, &[Source::Steam]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    st.rich_answered(id, Some("## One\n\nText"));
    let mut ui = DesktopUi::new();
    assert!(ui.rich_doc(&mut st, id).is_none(), "switched off");
    st.config.metadata.rich_descriptions = true;
    let first = ui.rich_doc(&mut st, id).unwrap();
    assert!(std::rc::Rc::ptr_eq(&first, &ui.rich_doc(&mut st, id).unwrap()), "parsed once");
    st.rich_answered(id, Some("## Two"));
    assert!(!std::rc::Rc::ptr_eq(&first, &ui.rich_doc(&mut st, id).unwrap()), "the new one is parsed");
}

/// The right-click menu's first entry says what it does for a game only Epic's own launcher
/// had: Open in Epic, never Install.
#[test]
fn the_menus_first_entry_opens_epics_launcher() {
    let mut g = fake_game(1, "S'Morge", Source::Epic);
    g.installed = false;
    let lib = crate::library::Library::new(vec![g.clone()]);
    let caps = StoreCaps { id: 1, can_install: true, ..Default::default() };
    assert_eq!(menus::play_entry(&g, false, Some(&caps), &lib), ("Install", true));
    let epic = StoreCaps { in_epic_launcher: true, ..caps };
    assert_eq!(menus::play_entry(&g, false, Some(&epic), &lib), ("Open in Epic", true));
    assert_eq!(menus::play_entry(&g, true, Some(&epic), &lib), ("Running", false));
    g.installed = true;
    assert_eq!(menus::play_entry(&g, false, Some(&epic), &lib), ("Play", true));
}

/// The details page of a game only Epic's own launcher had says where to install it, in the
/// same words as the controller's page.
#[test]
fn the_details_page_says_to_install_it_in_epics_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut g = fake_game(1, "S'Morge", Source::Epic);
    g.installed = false;
    g.launch = Some(LaunchSpec::Url("com.epicgames.launcher://apps/ns%3Ai%3A370a?action=launch&silent=true".into()));
    st.library = Library::new(vec![g]);
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let mut frame = |ui: &mut DesktopUi| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
        out.textures_delta.clear();
        texts(&out.shapes)
    };
    for _ in 0..3 {
        frame(&mut ui);
    }
    let shown: Vec<String> = frame(&mut ui).iter().map(|(_, g)| g.text().to_string()).collect();
    assert!(shown.iter().any(|t| t == "Open in Epic"), "{shown:?}");
    assert!(shown.iter().any(|t| t == crate::store_app::EPIC_LAUNCHER_NOTE), "{shown:?}");
}

#[test]
fn every_library_source_has_a_settings_row() {
    let listed = libraries::listed_sources();
    for s in Source::ALL {
        // (Another PC's games are switched on for each PC: Settings → Share between PCs.)
        if matches!(s, Source::Manual | Source::Paired) {
            continue;
        }
        assert!(listed.contains(&s), "{s:?} has no row in Settings → Libraries");
    }
    // No duplicates.
    let mut keys: Vec<&str> = listed.iter().map(|s| s.key()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), listed.len());
    // Built-in cards in the Add-ons window: everything but the add-ons row itself.
    assert_eq!(libraries::builtin_libraries().count(), listed.len() - 1);
}

#[test]
fn library_row_status() {
    use libraries::{Status, status_for};
    let last = vec![(Source::Steam, 12, None), (Source::Epic, 0, None), (Source::Gog, 0, Some("bad json".to_string()))];
    let lib = vec![(Source::Lutris, 3)];
    assert_eq!(status_for(Source::Steam, false, false, Some(&last), &lib), Status::Off);
    assert_eq!(status_for(Source::Steam, true, true, Some(&last), &lib), Status::Scanning);
    assert_eq!(status_for(Source::Steam, true, false, Some(&last), &lib), Status::Found(12));
    assert_eq!(status_for(Source::Epic, true, false, Some(&last), &lib), Status::NotFound);
    assert_eq!(status_for(Source::Gog, true, false, Some(&last), &lib), Status::Error("bad json".into()));
    // Switched on after the last scan.
    assert_eq!(status_for(Source::Amazon, true, false, Some(&last), &lib), Status::NotScanned);
    // No scan this session: what the library holds.
    assert_eq!(status_for(Source::Lutris, true, false, None, &lib), Status::InLibrary(3));
    assert_eq!(status_for(Source::Riot, true, false, None, &lib), Status::NotScanned);
}

/// A library whose games all show under other libraries (Lutris listing only Steam games) says
/// so instead of suggesting the launcher isn't installed.
#[test]
fn a_library_whose_games_are_listed_elsewhere_says_where() {
    use libraries::{Status, listed_under, with_elsewhere};
    let elsewhere = vec![(Source::Lutris, vec![Source::Steam]), (Source::Desktop, vec![Source::Steam, Source::Heroic])];
    assert_eq!(
        with_elsewhere(Status::NotFound, Source::Lutris, &elsewhere),
        Status::ListedElsewhere(vec![Source::Steam])
    );
    assert_eq!(with_elsewhere(Status::Found(2), Source::Lutris, &elsewhere), Status::Found(2));
    assert_eq!(with_elsewhere(Status::NotFound, Source::Bottles, &elsewhere), Status::NotFound);
    assert_eq!(listed_under(&[Source::Steam]), "Its games are listed under Steam.");
    assert_eq!(listed_under(&[Source::Steam, Source::Heroic]), "Its games are listed under Steam and Heroic.");
    assert_eq!(
        listed_under(&[Source::Steam, Source::Epic, Source::Gog]),
        "Its games are listed under Steam, Epic Games and GOG."
    );
}

/// The Epic row's line about Epic's own launcher: how it was found, the folder it names.
#[test]
fn epic_launcher_line_says_how_it_was_found() {
    use crate::scan::epic_launcher::Detection;
    use libraries::epic_launcher_line;
    let home = std::path::Path::new("/home/u");
    let usual = home.join(".local/share/com.epicgames.eglv2");
    let found = Detection { data_dir: Some(usual), set_by_hand: false, app: None };
    assert_eq!(
        epic_launcher_line(Some(&found), home),
        "Epic Games Launcher: found automatically (~/.local/share/com.epicgames.eglv2)."
    );
    let mine = std::path::PathBuf::from("/mnt/games/Other/com.epicgames.eglv2");
    let by_hand = Detection { data_dir: Some(mine), set_by_hand: true, app: None };
    assert_eq!(
        epic_launcher_line(Some(&by_hand), home),
        "Epic Games Launcher: set by you (/mnt/games/Other/com.epicgames.eglv2)."
    );
    let app_only = Detection { app: Some("/x.desktop".into()), ..Default::default() };
    assert_eq!(
        epic_launcher_line(Some(&app_only), home),
        "Epic Games Launcher: found automatically. No games installed with it yet."
    );
    assert_eq!(
        epic_launcher_line(Some(&Detection::default()), home),
        "Epic Games Launcher: not found. If you use it, add its data folder below."
    );
    assert_eq!(epic_launcher_line(None, home), "Epic Games Launcher: looking for it…");
}

/// A folder too long for the Settings list loses its middle: its start and its end stay, so
/// two folders with the same start still look different.
#[test]
fn a_long_folder_keeps_its_start_and_end() {
    use libraries::fit_path;
    let room = |n: usize| move |t: &str| t.chars().count() <= n;
    let p = "~/Games/Launchers/Epic Games Launcher copied/com.epicgames.eglv2";
    assert_eq!(fit_path(p, room(100)), None, "fits whole");
    assert_eq!(fit_path(p, room(50)).as_deref(), Some("~/…/Epic Games Launcher copied/com.epicgames.eglv2"));
    assert_eq!(fit_path(p, room(26)).as_deref(), Some("~/…ied/com.epicgames.eglv2"), "as much of the end as fits");
    assert_eq!(fit_path(p, room(10)).as_deref(), Some("~/…s.eglv2"));
    assert_eq!(fit_path(p, room(2)).as_deref(), Some("…2"), "no room for the start");
    let long = "~/Games/Launchers/Epic Games Launcher copied from the old laptop/keep this folder";
    assert_eq!(
        fit_path(long, room(60)).as_deref(),
        Some("~/…ames Launcher copied from the old laptop/keep this folder"),
        "a long folder name keeps all the room"
    );
    assert_eq!(
        fit_path("/mnt/games/a/b/com.epicgames.eglv2", room(30)).as_deref(),
        Some("/mnt/…/a/b/com.epicgames.eglv2")
    );
}

/// Epic's own launcher failed while the rest of the Epic library scanned: the row says so.
#[test]
fn library_row_with_a_failed_part() {
    use crate::scan::{Part, PartError};
    use libraries::{Status, with_part_errors};
    let parts = [PartError { part: Part::EpicLauncher, error: "couldn't read x: too large".into(), folder: None }];
    let failed = |n| Status::PartFailed(n, "Epic Games Launcher: couldn't read x: too large".into());
    assert_eq!(with_part_errors(Status::Found(4), Source::Epic, &parts), failed(4));
    assert_eq!(with_part_errors(Status::NotFound, Source::Epic, &parts), failed(0));
    assert_eq!(with_part_errors(Status::Found(4), Source::Gog, &parts), Status::Found(4), "only its own library");
    assert_eq!(with_part_errors(Status::Off, Source::Epic, &parts), Status::Off);
    assert_eq!(with_part_errors(Status::Found(4), Source::Epic, &[]), Status::Found(4));
}

#[test]
fn protondb_tiers() {
    use details::ProtonTier;
    assert_eq!(ProtonTier::parse("platinum"), Some(ProtonTier::Platinum));
    assert_eq!(ProtonTier::parse(" Gold "), Some(ProtonTier::Gold));
    assert_eq!(ProtonTier::parse("BORKED"), Some(ProtonTier::Borked));
    assert_eq!(ProtonTier::parse("native"), Some(ProtonTier::Native));
    assert_eq!(ProtonTier::parse("pending"), None);
    assert_eq!(ProtonTier::parse(""), None);
    let pal = Pal::default();
    // Distinct medal colours.
    let all = [
        ProtonTier::Platinum,
        ProtonTier::Gold,
        ProtonTier::Silver,
        ProtonTier::Bronze,
        ProtonTier::Borked,
        ProtonTier::Native,
    ];
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert_ne!(a.colour(&pal), b.colour(&pal));
        }
    }
}

#[test]
fn explorer_sources_are_alphabetical() {
    let games = vec![
        fake_game(1, "A", Source::Steam),
        fake_game(2, "B", Source::Epic),
        fake_game(3, "C", Source::BattleNet),
        fake_game(4, "D", Source::Gog),
    ];
    let mut lib = Library::default();
    lib.replace(games);
    let c = Counts::compute(&lib);
    let names: Vec<&str> = c.sources.iter().map(|(s, _)| s.label()).collect();
    assert_eq!(names, ["Battle.net", "Epic Games", "GOG", "Steam"]);
}

#[test]
fn addons_sections_from_keys() {
    use crate::addons::AddonKind;
    use addons::Section;
    assert_eq!(Section::from_key("libraries"), Section::Kind(AddonKind::Library));
    assert_eq!(Section::from_key("metadata"), Section::Kind(AddonKind::Metadata));
    assert_eq!(Section::from_key("builtin"), Section::BuiltIn);
    assert_eq!(Section::from_key("browse"), Section::Browse);
    assert_eq!(Section::from_key(""), Section::All);
}

#[test]
fn view_follows_filter_and_keeps_selection() {
    let games: Vec<Game> = (1..=40).map(|i| fake_game(i, &format!("Game {i:02}"), Source::Steam)).collect();
    let mut st_lib = Library::new(games);
    let mut ui = DesktopUi::new();
    // select a game that survives the "installed only" filter
    ui.selected = Some(8);
    ui.refresh_view_for(&st_lib);
    assert_eq!(ui.selected, Some(8));
    let pos = ui.sel_pos.unwrap();
    assert_eq!(st_lib.games[ui.view[pos]].id, 8);
    ui.filter.installed_only = true;
    ui.refresh_view_for(&st_lib);
    assert_eq!(ui.selected, Some(8), "selection persists when still visible");
    // selected game filtered out -> falls back to the first visible game
    ui.filter.search = "Game 1".into();
    ui.refresh_view_for(&st_lib);
    assert!(ui.selected.is_some());
    assert!(ui.view.iter().all(|&i| st_lib.games[i].installed));
    // library change re-filters
    st_lib.update(10, |g| g.installed = false);
    ui.refresh_view_for(&st_lib);
    assert!(!ui.view.iter().any(|&i| st_lib.games[i].id == 10));
}

#[test]
fn empty_view_has_no_selected_position() {
    // The details panel relies on this: with no results it shows nothing instead of the
    // (still remembered) selected game that does not match the search.
    let games: Vec<Game> = (1..=10).map(|i| fake_game(i, &format!("Game {i:02}"), Source::Steam)).collect();
    let lib = Library::new(games);
    let mut ui = DesktopUi::new();
    ui.selected = Some(4);
    ui.refresh_view_for(&lib);
    assert!(ui.sel_pos.is_some());
    ui.filter.search = "no such game zzz".into();
    ui.refresh_view_for(&lib);
    assert!(ui.view.is_empty());
    assert_eq!(ui.sel_pos, None);
    assert_eq!(ui.selected, Some(4), "selection is remembered for when the search clears");
    ui.filter.search.clear();
    ui.refresh_view_for(&lib);
    assert_eq!(ui.selected, Some(4));
    assert_eq!(lib.games[ui.view[ui.sel_pos.unwrap()]].id, 4);
}

fn companies(s: &str) -> Vec<String> {
    let mut v = vec![];
    split_companies(Some(s), |c| v.push(c.to_string()));
    v
}

#[test]
fn split_companies_keeps_suffixes() {
    assert_eq!(companies("Larian Studios, Feral Interactive"), ["Larian Studios", "Feral Interactive"]);
    assert_eq!(companies("Square Enix, Inc., Eidos-Montréal"), ["Square Enix, Inc.", "Eidos-Montréal"]);
    assert_eq!(companies(" CD PROJEKT RED "), ["CD PROJEKT RED"]);
    assert_eq!(companies("A,,B,"), ["A", "B"]);
    assert!(companies("").is_empty());
}

fn facet_lib() -> Library {
    let mut games: Vec<Game> = (1..=6).map(|i| fake_game(i, &format!("Game {i}"), Source::Steam)).collect();
    for g in &mut games {
        g.hidden = false;
        g.installed = true;
    }
    games[0].meta.genres = vec!["RPG".into(), "Action".into(), "rpg".into()];
    games[1].meta.genres = vec!["rpg".into()];
    games[2].meta.genres = vec!["Strategy".into()];
    games[0].platform = Some("windows".into());
    games[1].platform = Some("linux".into());
    games[2].platform = Some("windows".into());
    games[0].meta.developer = Some("Larian Studios, Feral Interactive".into());
    games[1].meta.developer = Some("Larian Studios".into());
    games[3].meta.publisher = Some("ドラゴン社".into());
    Library::new(games)
}

#[test]
fn facet_counts_group_case_insensitively() {
    let lib = facet_lib();
    let c = Counts::compute(&lib);
    let genres = &c.facets[Facet::Genre.index()];
    assert_eq!(
        genres.iter().map(|(k, d, n)| (k.as_str(), d.as_str(), *n)).collect::<Vec<_>>(),
        [("action", "Action", 1), ("rpg", "RPG", 2), ("strategy", "Strategy", 1)]
    );
    let plats = &c.facets[Facet::Platform.index()];
    assert_eq!(plats.len(), 4);
    assert_eq!(plats[0], ("pc".to_string(), "PC".to_string(), 6), "every game here is a PC game");
    assert!(plats.iter().any(|(_, d, n)| d == "Other" && *n == 3), "the three PC games with no platform: {plats:?}");
    assert!(plats.iter().any(|(_, d, n)| d == "Windows" && *n == 2));
    assert!(plats.iter().any(|(_, d, n)| d == "Linux" && *n == 1));
    let devs = &c.facets[Facet::Developer.index()];
    assert!(devs.iter().any(|(_, d, n)| d == "Larian Studios" && *n == 2));
    assert!(devs.iter().any(|(_, d, n)| d == "Feral Interactive" && *n == 1));
    assert_eq!(c.facets[Facet::Publisher.index()][0].1, "ドラゴン社");
}

#[test]
fn facet_filter_any_within_all_across() {
    let lib = facet_lib();
    let mut ui = DesktopUi::new();
    let ids = |ui: &DesktopUi| {
        let mut v: Vec<GameId> = ui.view.iter().map(|&i| lib.games[i].id).collect();
        v.sort();
        v
    };
    ui.refresh_view_for(&lib);
    assert_eq!(ui.view.len(), 6);
    ui.facet_sel[Facet::Genre.index()] = vec!["rpg".into()];
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [1, 2], "genre matches case-insensitively");
    ui.facet_sel[Facet::Genre.index()].push("strategy".into());
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [1, 2, 3], "any value within a field");
    ui.facet_sel[Facet::Platform.index()] = vec!["windows".into()];
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [1, 3], "all fields together");
    ui.facet_sel = Default::default();
    ui.facet_sel[Facet::Publisher.index()] = vec!["ドラゴン社".into()];
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [4]);
    ui.set_lib_sel(LibSel::Installed);
    assert!(ui.no_extra_filters(), "picking a library entry clears facets");
}

#[test]
fn feature_facet_counts_and_filters() {
    let mut games: Vec<Game> = (1..=6).map(|i| fake_game(i, &format!("G{i}"), Source::Steam)).collect();
    for g in &mut games {
        g.hidden = false;
    }
    games[0].meta.controller = Some(ControllerSupport::Full);
    games[0].meta.deck = Some(DeckRating::Verified);
    games[1].meta.controller = Some(ControllerSupport::Partial);
    games[1].meta.deck = Some(DeckRating::Playable);
    games[2].meta.controller = Some(ControllerSupport::Full);
    games[2].controller_override = Some(ControllerSupport::None); // the user says no
    games[3].controller_override = Some(ControllerSupport::Full); // unknown to Steam
    games[4].meta.deck = Some(DeckRating::Unsupported);
    let lib = Library::new(games);
    let c = Counts::compute(&lib);
    let feats: Vec<(&str, usize)> = c.facets[Facet::Feature.index()].iter().map(|(_, d, n)| (d.as_str(), *n)).collect();
    assert_eq!(
        feats,
        [
            ("Full controller support", 2),
            ("Partial controller support", 1),
            ("Steam Deck Verified", 1),
            ("Steam Deck Playable", 1),
        ],
        "natural order, overrides respected, no Unsupported / None rows"
    );
    let mut ui = DesktopUi::new();
    ui.facet_sel[Facet::Feature.index()] = vec!["full controller support".into()];
    ui.refresh_view_for(&lib);
    let mut ids: Vec<GameId> = ui.view.iter().map(|&i| lib.games[i].id).collect();
    ids.sort();
    assert_eq!(ids, [1, 4]);
}

#[test]
fn controller_menu_labels() {
    let mut g = fake_game(1, "G", Source::Steam);
    assert_eq!(controller_auto_label(&g), "Automatic (not known)");
    g.meta.controller = Some(ControllerSupport::Full);
    assert_eq!(controller_auto_label(&g), "Automatic (Steam says: Full)");
    g.source = Source::Heroic;
    g.meta.controller = Some(ControllerSupport::Partial);
    assert_eq!(controller_auto_label(&g), "Automatic (Partial)");
}

#[test]
fn explorer_state_round_trips() {
    let mut ui = DesktopUi::new();
    ui.lib_sel = LibSel::Recent;
    ui.src_sel = vec![SrcKey::source(Source::Steam), SrcKey::source(Source::Heroic)];
    ui.filter.tags = vec!["Co-op".into()];
    ui.facet_sel[Facet::Genre.index()] = vec!["rpg".into()];
    ui.facet_sel[Facet::Platform.index()] = vec!["linux".into()];
    ui.facet_sel[Facet::Feature.index()] = vec!["steam deck verified".into()];
    ui.facet_sel[Facet::TimeToBeat.index()] = vec!["under 5 h".into()];
    ui.collapsed = vec!["tags".into()];
    let h = ui.explorer_hash();
    let json = serde_json::to_string(&ui.explorer_state()).unwrap();
    let mut back = DesktopUi::new();
    assert_ne!(back.explorer_hash(), h);
    back.apply_explorer_state(&serde_json::from_str(&json).unwrap());
    assert_eq!(back.lib_sel, LibSel::Recent);
    assert_eq!(back.src_sel, ui.src_sel);
    assert_eq!(back.filter.tags, ui.filter.tags);
    assert_eq!(back.facet_sel, ui.facet_sel);
    assert_eq!(back.collapsed, ui.collapsed);
    assert_eq!(back.explorer_hash(), h);
    // Unknown / old data degrades gracefully.
    let old: ExplorerState = serde_json::from_str(r#"{"lib":"bogus","sources":["nope"]}"#).unwrap();
    back.apply_explorer_state(&old);
    assert_eq!(back.lib_sel, LibSel::All);
    assert!(back.src_sel.is_empty());
}

#[test]
fn recently_played_reports_its_real_sort() {
    let mut ui = DesktopUi::new();
    let d = crate::config::DesktopConfig { sort: SortBy::Name, sort_descending: true, ..Default::default() };
    assert_eq!(ui.effective_sort(&d), (SortBy::Name, true, false));
    ui.lib_sel = LibSel::Recent;
    assert_eq!(ui.effective_sort(&d), (SortBy::LastPlayed, false, true));
    // The lock's reason names what applies: the Library entry wins over a preset.
    let most = crate::config::DesktopConfig { preset: crate::config::QuickPreset::MostPlayed, ..d };
    assert_eq!(ui.effective_sort(&most), (SortBy::LastPlayed, false, true));
    assert!(ui.sort_lock_tip(&most).starts_with("Recently played is always sorted by last played"));
    ui.lib_sel = LibSel::All;
    assert_eq!(ui.effective_sort(&most), (SortBy::Playtime, false, true));
    assert!(ui.sort_lock_tip(&most).starts_with("Most played is always sorted by play time"));
}

#[test]
fn offset_to_show_moves_minimally() {
    // Viewport 0..800 of 3000 px content.
    assert_eq!(offset_to_show(0.0, 800.0, 100.0, 400.0, 3000.0), None);
    // Below: bottom edge lands on the viewport bottom.
    assert_eq!(offset_to_show(0.0, 800.0, 1000.0, 1300.0, 3000.0), Some(500.0));
    // Above: top edge lands on the viewport top.
    assert_eq!(offset_to_show(1500.0, 800.0, 1000.0, 1300.0, 3000.0), Some(1000.0));
    // Clamped to the scrollable range; never past the end (the startup overshoot).
    assert_eq!(offset_to_show(0.0, 800.0, 2900.0, 3000.0, 3000.0), Some(2200.0));
    assert_eq!(offset_to_show(2200.0, 800.0, 2900.0, 3000.0, 3000.0), None);
    // Taller than the viewport: show its top.
    assert_eq!(offset_to_show(0.0, 200.0, 500.0, 900.0, 3000.0), Some(500.0));
    // Content shorter than the viewport: stays at 0.
    assert_eq!(offset_to_show(0.0, 800.0, 100.0, 200.0, 300.0), None);
}

/// Writes a synthetic library (default 3000 games, every source, some with real art paths
/// taken from `LODESTAR_FAKE_ART` dir if set) into `$LODESTAR_FAKE_DB`.
/// Run: LODESTAR_FAKE_DB=/tmp/x/data/library.db cargo test make_fake_library -- --ignored
#[test]
#[ignore]
fn make_fake_library() {
    let Some(db_path) = std::env::var_os("LODESTAR_FAKE_DB") else {
        return;
    };
    let n: usize = std::env::var("LODESTAR_FAKE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let covers: Vec<std::path::PathBuf> = std::env::var_os("LODESTAR_FAKE_ART")
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|rd| {
            rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png")).collect()
        })
        .unwrap_or_default();
    let words = [
        "Star", "Shadow", "Iron", "Last", "Crystal", "Dark", "Neon", "Lost", "Galactic", "Silent", "Broken", "Hollow",
        "Crimson",
    ];
    let nouns = [
        "Odyssey",
        "Frontier",
        "Legacy",
        "Knight",
        "Protocol",
        "Empire",
        "Saga",
        "Horizon",
        "Dungeon",
        "Racer",
        "Tactics",
        "Chronicles",
    ];
    let srcs =
        [Source::Steam, Source::Heroic, Source::Lutris, Source::Faugus, Source::Desktop, Source::Itch, Source::Bottles];
    let mut scanned = vec![];
    for i in 0..n {
        let name = format!(
            "{} {} {}",
            words[i % words.len()],
            nouns[(i / words.len()) % nouns.len()],
            i / (words.len() * nouns.len()) + 1
        );
        let src = srcs[i % srcs.len()];
        let mut sg = crate::model::ScannedGame::new(src, format!("fake{i}"), name);
        sg.installed = i % 4 != 0;
        sg.playtime_secs = Some((i as u64 * 7919) % 400_000);
        sg.last_played = if i % 3 == 0 { Some(1_760_000_000 - i as i64 * 3600) } else { None };
        if !covers.is_empty() && i % 5 != 0 {
            sg.art.cover = Some(covers[i % covers.len()].clone());
        }
        sg.meta.description = Some(format!("Synthetic test game number {i}."));
        sg.meta.release_year = Some(1990 + (i % 35) as i32);
        sg.launch = Some(LaunchSpec::Command {
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 1".into()],
            cwd: None,
            env: vec![],
        });
        scanned.push(sg);
    }
    let mut db = crate::db::Db::open(std::path::Path::new(&db_path)).expect("open db");
    let stats = db.merge_scan(&scanned, &srcs).expect("merge");
    eprintln!("fake library: {stats:?}");
}

#[test]
fn completion_and_year_facets_and_detail_filters() {
    let mut games: Vec<Game> = (1..=5).map(|i| fake_game(i, &format!("G{i}"), Source::Steam)).collect();
    for g in &mut games {
        g.hidden = false;
    }
    games[0].edits.completion = Some(CompletionStatus::Beaten);
    games[1].edits.completion = Some(CompletionStatus::Playing);
    games[2].edits.completion = Some(CompletionStatus::Playing);
    games[0].meta.release_year = Some(2017);
    games[1].meta.release_year = Some(2023);
    games[3].edits.features = Some(vec!["Co-op".into()]);
    let lib = Library::new(games);
    let c = Counts::compute(&lib);
    let comp: Vec<(&str, usize)> =
        c.facets[Facet::Completion.index()].iter().map(|(_, d, n)| (d.as_str(), *n)).collect();
    assert_eq!(comp, [("Playing", 2), ("Beaten", 1)], "natural status order");
    assert_eq!(c.facets[Facet::Year.index()][0].1, "2023", "newest year first");
    assert!(
        c.facets[Facet::Feature.index()].iter().any(|(_, d, n)| d == "Co-op" && *n == 1),
        "the user's own features are filterable"
    );

    let mut ui = DesktopUi::new();
    ui.counts = c;
    let ids = |ui: &DesktopUi| {
        let mut v: Vec<GameId> = ui.view.iter().map(|&i| lib.games[i].id).collect();
        v.sort();
        v
    };
    ui.filter_by(FilterValue::Facet(Facet::Completion, "Playing".into()), false);
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [2, 3]);
    ui.filter_by(FilterValue::Facet(Facet::Year, "2023".into()), true);
    ui.refresh_view_for(&lib);
    assert_eq!(ids(&ui), [2], "Ctrl+click adds to the filter");
    assert_eq!(ui.active_filters().len(), 2);
    ui.filter_by(FilterValue::Source(SrcKey::source(Source::Steam)), false);
    assert_eq!(ui.active_filters().len(), 1, "a plain click replaces the filter");
    ui.unfilter(&FilterValue::Source(SrcKey::source(Source::Steam)));
    assert!(ui.no_extra_filters());

    // Persisted with the explorer state.
    ui.facet_sel[Facet::Completion.index()] = vec!["playing".into()];
    ui.facet_sel[Facet::Year.index()] = vec!["2023".into()];
    let json = serde_json::to_string(&ui.explorer_state()).unwrap();
    let mut back = DesktopUi::new();
    back.apply_explorer_state(&serde_json::from_str(&json).unwrap());
    assert_eq!(back.facet_sel, ui.facet_sel);
}

#[test]
fn multi_selection_hide_and_not_a_game_keep_the_users_place() {
    use crate::db::Db;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let scanned: Vec<ScannedGame> = ["A", "B", "C", "D", "E"]
        .iter()
        .map(|n| ScannedGame::new(Source::Desktop, format!("{n}.desktop"), *n))
        .collect();
    Db::open(&st.paths.db_file()).unwrap().merge_scan(&scanned, &[Source::Desktop]).unwrap();
    st.reload_library();
    let id = |st: &AppState, n: &str| st.library.games.iter().chain(&st.excl.games).find(|g| g.name == n).unwrap().id;
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.selected = Some(id(&st, "B"));
    ui.refresh_view_for(&st.library);
    // Multi-selection B, C (focused C): Hide → C's place goes to D.
    ui.push(Action::SelectToggle(id(&st, "C")));
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(ui.multi.len(), 2);
    let ids = ui.multi_ids(&st);
    assert_eq!(ids, [id(&st, "B"), id(&st, "C")], "view order");
    ui.push(Action::HideMany(ids.clone()));
    ui.apply_actions(&ctx, &mut st);
    assert!(ui.multi.is_empty());
    assert_eq!(ui.selected, Some(id(&st, "D")));
    assert!(matches!(&ui.undo, Some(Undo { what: UndoWhat::Hidden(h), .. }) if *h == ids));
    assert!(ids.iter().all(|&i| st.library.get(i).unwrap().hidden));
    // Not a game on the last one: the selection steps back to the one before.
    ui.refresh_view_for(&st.library);
    let e = id(&st, "E");
    ui.push(Action::Select(e));
    ui.push(Action::NotAGame(vec![e]));
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(ui.selected, Some(id(&st, "D")));
    assert!(st.library.get(e).is_none(), "out of the library");
    let Some(Undo { what: UndoWhat::Marked(u), .. }) = &ui.undo else { panic!("undo") };
    st.undo_marks(&u.clone());
    assert!(st.library.get(e).is_some(), "Undo brings it back");
    // A rule that matches nothing yet still says it was added.
    let rule = crate::config::ExcludeRule { pattern: "Zzz*".into(), ..Default::default() };
    ui.rule_added(&ctx, &mut st, rule.clone(), e);
    assert!(matches!(&ui.undo, Some(u) if u.text.starts_with("Rule added")));
    // The same rule again: nothing added, so no Undo that would take the first one away.
    ui.undo = None;
    ui.rule_added(&ctx, &mut st, rule.clone(), e);
    assert!(ui.undo.is_none());
    assert_eq!(st.config.exclude.rules, [rule]);
}

#[test]
fn cloud_games_are_listed_by_service_under_sources() {
    let mut gfn = fake_game(1, "Cyberpunk 2077", Source::Manual);
    gfn.source_id = "cloud:gfn:auto:fs:1-a".into();
    let mut xbox = fake_game(2, "Forza Horizon 5", Source::Manual);
    xbox.source_id = "cloud:xbox:tab:fs:2-b".into();
    let own = fake_game(4, "My Game", Source::Manual);
    let steam = fake_game(5, "Celeste", Source::Steam);
    let lib = Library::new(vec![gfn, xbox, own, steam]);
    let c = Counts::compute(&lib);
    let labels: Vec<(&str, usize)> = c.sources.iter().map(|(k, n)| (k.label(), *n)).collect();
    assert_eq!(labels, [("GeForce NOW", 1), ("Manual", 1), ("Steam", 1), ("Xbox Cloud Gaming", 1)]);

    let mut ui = DesktopUi::new();
    ui.filter.show_hidden = true;
    let pick = |ui: &mut DesktopUi, key: &str| {
        ui.src_sel = vec![SrcKey::from_key(key).unwrap()];
        ui.refresh_view_for(&lib);
        ui.view.iter().map(|&i| lib.games[i].id).collect::<Vec<_>>()
    };
    assert_eq!(pick(&mut ui, "cloud-gfn"), [1]);
    assert_eq!(pick(&mut ui, "manual"), [4], "Manual no longer includes cloud games");
    // Saved and restored like any source.
    let json = serde_json::to_string(&ui.explorer_state()).unwrap();
    let mut back = DesktopUi::new();
    back.apply_explorer_state(&serde_json::from_str(&json).unwrap());
    assert_eq!(back.src_sel, [SrcKey("manual")]);
    assert_eq!(SrcKey::from_key("cloud-xbox").map(SrcKey::label), Some("Xbox Cloud Gaming"));
}

/// At start a remembered LIBRARY entry the user has taken out of the sidebar goes (it has no
/// chip, so it would narrow the games invisibly), while a pick in a hidden section stays: it
/// shows as a chip above the games and can be taken off there.
#[test]
fn start_forgets_a_hidden_entry_but_keeps_chip_filters() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut before = DesktopUi::new();
    before.lib_sel = LibSel::Favorites;
    before.facet_sel[Facet::Genre.index()] = vec!["strategy".into()];
    let json = serde_json::to_string(&before.explorer_state()).unwrap();
    st.db.kv_set(KV_EXPLORER, &json).unwrap();
    st.config.desktop.sidebar.set_entry("favorites", false);
    st.config.desktop.sidebar.set_section("genre", false);

    let mut ui = DesktopUi::new();
    ui.first_frame(&st);
    assert_eq!(ui.lib_sel, LibSel::All);
    assert_eq!(ui.facet_sel[Facet::Genre.index()], ["strategy"]);

    // Nothing hidden: the entry comes back as it was.
    st.config.desktop.sidebar = Default::default();
    let mut ui = DesktopUi::new();
    ui.first_frame(&st);
    assert_eq!(ui.lib_sel, LibSel::Favorites);
}

/// At start a collection that was open last time closes when COLLECTIONS is hidden: it has no
/// chip, so only the status bar would say the games are narrowed to it.
#[test]
fn start_closes_a_collection_whose_section_is_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut before = DesktopUi::new();
    before.coll_sel = Some(7);
    before.facet_sel[Facet::Genre.index()] = vec!["strategy".into()];
    let json = serde_json::to_string(&before.explorer_state()).unwrap();
    st.db.kv_set(KV_EXPLORER, &json).unwrap();
    st.config.desktop.sidebar.set_section("collections", false);

    let mut ui = DesktopUi::new();
    ui.first_frame(&st);
    assert_eq!(ui.coll_sel, None);
    assert_eq!(ui.facet_sel[Facet::Genre.index()], ["strategy"], "other picks stay");

    // COLLECTIONS shows: the collection opens again.
    st.config.desktop.sidebar = Default::default();
    let mut ui = DesktopUi::new();
    ui.first_frame(&st);
    assert_eq!(ui.coll_sel, Some(7));
}

/// Twelve games whose name, play time, last played and added orders all differ; one hidden, one
/// collection of ten.
fn sort_lib() -> AppState {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let names =
        ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "India", "Juliet", "Kilo", "Lima"];
    let games: Vec<Game> = names
        .iter()
        .zip(1..)
        .map(|(name, id)| {
            let mut g = fake_game(id, name, if id % 2 == 0 { Source::Steam } else { Source::Gog });
            g.hidden = id == 12;
            g.added = 100 - id;
            g.playtime_secs = (id as u64 * 7 % 11) * 3600;
            g.last_played = Some(1_700_000_000 + id * 5 % 13);
            g.meta.genres = vec![if id % 3 == 0 { "RPG".into() } else { "Action".into() }];
            g.tags = vec!["Mine".into(), format!("t{}", id % 2)];
            g
        })
        .collect();
    st.library = Library::new(games);
    let coll = crate::library::UserCollection { id: 7, name: "Ten".into(), games: (1..=10).collect(), rule: None };
    st.library.set_user_collections(vec![coll]);
    st
}

/// Whatever narrows the games (Library entries, a collection, sources, fields, tags, the top
/// bar's presets, the search), the games shown are in the chosen sort's order, in both
/// directions, grouped or not. The locked presets keep their own sort.
#[test]
fn the_shown_order_follows_the_sort_with_any_filter() {
    use crate::config::{GroupBy, QuickPreset, SortBy};
    let mut st = sort_lib();
    type Setup = fn(&mut DesktopUi, &mut AppState);
    let setups: [(&str, Setup); 16] = [
        ("nothing", |_, _| {}),
        ("Installed", |u, _| u.set_lib_sel(LibSel::Installed)),
        ("Favourites", |u, _| u.set_lib_sel(LibSel::Favorites)),
        ("Not installed", |u, _| u.set_lib_sel(LibSel::NotInstalled)),
        ("Hidden", |u, _| u.set_lib_sel(LibSel::Hidden)),
        ("Recently played", |u, _| u.set_lib_sel(LibSel::Recent)),
        ("a collection", |u, _| u.coll_sel = Some(7)),
        ("a source", |u, _| u.src_sel = vec![SrcKey::source(Source::Gog)]),
        ("a genre", |u, _| u.facet_sel[Facet::Genre.index()] = vec!["rpg".into()]),
        ("tags, Match all", |u, _| {
            u.match_all = true;
            u.filter.tags = vec!["Mine".into(), "t1".into()];
        }),
        ("preset Installed", |_, s| s.config.desktop.preset = QuickPreset::Installed),
        ("preset Favourites", |_, s| s.config.desktop.preset = QuickPreset::Favorites),
        ("preset Recent", |_, s| s.config.desktop.preset = QuickPreset::Recent),
        ("preset Most played", |_, s| s.config.desktop.preset = QuickPreset::MostPlayed),
        ("search", |u, _| u.filter.search = "a".into()),
        ("search and a source", |u, _| {
            u.filter.search = "o".into();
            u.src_sel = vec![SrcKey::source(Source::Steam)];
        }),
    ];
    for (what, setup) in setups {
        for group in [GroupBy::None, GroupBy::Genre] {
            let mut ui = DesktopUi::new();
            st.config.desktop.preset = QuickPreset::All;
            st.config.desktop.group_by = group;
            setup(&mut ui, &mut st);
            for sort in SortBy::ALL {
                for descending in [false, true] {
                    st.config.desktop.sort = sort;
                    st.config.desktop.sort_descending = descending;
                    ui.sync_filter(&st);
                    ui.refresh_view_for(&st.library);
                    let (sort, descending, _) = ui.effective_sort(&st.config.desktop);
                    let mut want = ui.view.clone();
                    st.library.sort(&mut want, sort, descending);
                    assert!(!want.is_empty(), "{what}: no games");
                    assert_eq!(ui.view, want, "{what}, {sort:?}, reversed {descending}, grouped by {group:?}");
                    if group == GroupBy::None {
                        assert_eq!(ui.groups.items, want, "{what}: the shown list");
                    }
                }
            }
        }
    }
}

/// A search keeps the sort's order, and when the selected game isn't found the selection
/// moves to the closest name (what Enter then opens), not to the first game.
#[test]
fn a_search_selects_its_closest_match() {
    use crate::config::SortBy;
    let mut st = sort_lib();
    st.config.desktop.sort = SortBy::Playtime;
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    ui.filter.search = "e".into();
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    let shown: Vec<&str> = ui.groups.items.iter().map(|&i| st.library.games[i].name.as_str()).collect();
    assert_eq!(shown[0], "Charlie", "most played first: {shown:?}");
    assert_eq!(ui.selected, Some(5), "Alpha has no e: Echo starts with it");
    ui.filter.search = "o".into();
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.selected, Some(5), "still found: kept");
}

/// Whether a search leaves out its loose acronym matches is decided on the games shown: a
/// closer match that the sidebar or the Show: preset hides doesn't take away the loose ones
/// that are on screen.
#[test]
fn loose_matches_are_judged_on_the_games_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let names =
        [(1, "Dead Rising 2", "Action"), (2, "DRAGON QUEST XI S: Echoes of an Elusive Age Definitive Edition", "RPG")];
    let games = names
        .iter()
        .map(|&(id, name, genre)| {
            let mut g = fake_game(id, name, Source::Steam);
            g.meta.genres = vec![genre.into()];
            g.playtime_secs = if id == 2 { 3600 } else { 0 };
            g.last_played = (id == 2).then_some(1_700_000_000);
            g
        })
        .collect();
    st.library = Library::new(games);
    let mut ui = DesktopUi::new();
    let shown = |ui: &mut DesktopUi, st: &AppState| {
        ui.sync_filter(st);
        ui.refresh_view_for(&st.library);
        let view: Vec<GameId> = ui.view.iter().map(|&i| st.library.games[i].id).collect();
        let listed: Vec<GameId> =
            ui.filtered_indices(&st.library, false).iter().map(|&i| st.library.games[i].id).collect();
        assert_eq!(view, listed, "the view and what Statistics counts agree");
        view
    };
    ui.filter.search = "dead".into();
    assert_eq!(shown(&mut ui, &st), [1], "Dead Rising leaves the loose match out");
    ui.facet_sel[Facet::Genre.index()] = vec!["rpg".into()];
    assert_eq!(shown(&mut ui, &st), [2], "Dead Rising is hidden: DRAGON QUEST is what matches");
    ui.facet_sel[Facet::Genre.index()].clear();
    st.config.desktop.preset = crate::config::QuickPreset::MostPlayed;
    assert_eq!(shown(&mut ui, &st), [2], "Most played hides the never-played Dead Rising");
}

/// The view dump of screenshot runs (`LODESTAR_DUMP_VIEW`) lists the shown games in order under
/// their group headers, with the sort's value and the selection marked.
#[test]
fn the_view_dump_lists_the_shown_order() {
    use crate::config::{GroupBy, SortBy};
    let mut st = sort_lib();
    st.config.desktop.sort = SortBy::Playtime;
    st.config.desktop.group_by = GroupBy::Source;
    let mut ui = DesktopUi::new();
    ui.selected = Some(3);
    ui.filter.search = "o".into();
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    let text = ui.dump_view(&st);
    assert!(text.contains("sort: Play time normal\n"), "{text}");
    assert!(text.contains("search: \"o\"\n"), "{text}");
    let lines: Vec<&str> = text.lines().skip_while(|l| !l.starts_with("## ")).collect();
    assert_eq!(lines[0], "## GOG (3)", "{text}");
    assert!(lines[1].contains("Golf  | 5h 0m"), "{text}");
    assert!(lines.iter().any(|l| l.starts_with("## Steam")), "{text}");
    assert_eq!(text.lines().filter(|l| l.starts_with("> ")).count(), 1, "the selection: {text}");
}

/// Reversing a sort reverses the groups too when they come in the sort's order (years under
/// Release date, sources under Source); other groupings keep their own order.
#[test]
fn reversing_the_sort_reverses_groups_that_follow_it() {
    use crate::config::{GroupBy, SortBy};
    let mut st = sort_lib();
    let headers = |ui: &DesktopUi| ui.groups.spans.iter().map(|s| s.label.clone()).collect::<Vec<_>>();
    let mut ui = DesktopUi::new();
    st.config.desktop.group_by = GroupBy::Source;
    st.config.desktop.sort = SortBy::Source;
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(headers(&ui), ["GOG", "Steam"]);
    st.config.desktop.sort_descending = true;
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(headers(&ui), ["Steam", "GOG"]);
    // Play time reversed says nothing about the sources' order.
    st.config.desktop.sort = SortBy::Playtime;
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(headers(&ui), ["GOG", "Steam"]);
}

/// A search opens collapsed groups, so a match is never hidden in one; closing a group during
/// the search lasts until the search is cleared and isn't saved.
#[test]
fn a_search_shows_matches_in_collapsed_groups() {
    use crate::config::GroupBy;
    let mut st = sort_lib();
    st.config.desktop.group_by = GroupBy::Source;
    st.config.desktop.collapsed_groups = vec!["source:steam".into()];
    let mut ui = DesktopUi::new();
    let steam_shown = |ui: &DesktopUi| ui.groups.spans.iter().find(|s| s.label == "Steam").map(|s| s.len);
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(steam_shown(&ui), Some(0), "collapsed");
    ui.filter.search = "o".into();
    ui.refresh_view_for(&st.library);
    assert!(steam_shown(&ui).is_some_and(|n| n > 0), "open while searching");
    ui.toggle_group(&mut st, "source:steam");
    ui.refresh_view_for(&st.library);
    assert_eq!(steam_shown(&ui), Some(0), "closed during the search");
    assert_eq!(st.config.desktop.collapsed_groups, ["source:steam"], "the saved state is untouched");
    ui.filter.search.clear();
    ui.refresh_view_for(&st.library);
    ui.filter.search = "o".into();
    ui.refresh_view_for(&st.library);
    assert!(steam_shown(&ui).is_some_and(|n| n > 0), "a new search opens it again");
}

/// Changing or reversing the sort keeps a multi-selection: the same games are shown.
#[test]
fn a_sort_change_keeps_the_multi_selection() {
    use crate::config::SortBy;
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    ui.multi = [1, 2, 3].into();
    st.config.desktop.sort = SortBy::Playtime;
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    st.config.desktop.sort_descending = true;
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.multi.len(), 3, "kept through a sort change and a reverse");
    ui.filter.search = "o".into();
    ui.refresh_view_for(&st.library);
    assert!(ui.multi.is_empty(), "a new filter still clears it");
}

/// Changing the sort, a filter or the search shows the list from its top; the selected game
/// stays selected but isn't scrolled to. The first view and a jump to a game do scroll to it,
/// and a library update moves nothing.
#[test]
fn a_new_sort_or_filter_starts_at_the_top() {
    use crate::config::SortBy;
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    ui.selected = Some(9);
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert!(ui.scroll_to_sel && !ui.scroll_to_top, "the first view shows the remembered game");
    ui.scroll_to_sel = false;
    for change in ["sort", "reverse", "search", "source"] {
        match change {
            "sort" => st.config.desktop.sort = SortBy::Playtime,
            "reverse" => st.config.desktop.sort_descending = true,
            "search" => ui.filter.search = "i".into(),
            _ => ui.src_sel = vec![SrcKey::source(Source::Gog)],
        }
        ui.sync_filter(&st);
        ui.refresh_view_for(&st.library);
        assert!(ui.scroll_to_top && !ui.scroll_to_sel, "{change}");
        assert_eq!(ui.selected, Some(9), "{change}: India stays selected");
        ui.scroll_to_top = false;
    }
    // A library update with the same filter moves nothing.
    st.library.update(3, |g| g.favorite = true);
    ui.refresh_view_for(&st.library);
    assert!(!ui.scroll_to_top && !ui.scroll_to_sel);
    // A jump to a game (Statistics) changes the filter and asks for the game: it wins.
    ui.filter.search.clear();
    ui.scroll_to_sel = true;
    ui.refresh_view_for(&st.library);
    assert!(ui.scroll_to_sel && !ui.scroll_to_top);
}

/// A sidebar pick that keeps the selected game shows the list from its top in every view,
/// although the chip bar coming or going changes the list's height (which otherwise brings
/// the selected game back into view).
#[test]
fn a_sidebar_pick_starts_at_the_top_when_the_chip_bar_comes_or_goes() {
    use crate::config::DesktopView;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let games = (1..=120)
        .map(|i| {
            let mut g = fake_game(i, &format!("Game {i}"), if i % 2 == 0 { Source::Steam } else { Source::Gog });
            g.hidden = false;
            g
        })
        .collect();
    st.library = Library::new(games);
    let ctx = st.ctx().clone();
    let frames = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |eui| ui.show(eui, st)).textures_delta.clear();
        }
    };
    for view in [DesktopView::Grid, DesktopView::List, DesktopView::Details] {
        st.config.desktop.view = view;
        let mut ui = DesktopUi::new();
        frames(&mut ui, &mut st);
        let p = ui.groups.items.iter().position(|&i| st.library.games[i].id == 118).unwrap();
        ui.select_pos(&st, p);
        frames(&mut ui, &mut st);
        assert!(ui.first_shown.is_some_and(|p| p > 0), "{view:?}: Game 118 shown");
        // A click in the sidebar changes the filter while that frame is drawn: the chip bar
        // comes in the same frame, before the view is rebuilt for the new filter.
        ui.src_sel = vec![SrcKey::source(Source::Steam)];
        ui.keep_in_view();
        frames(&mut ui, &mut st);
        assert_eq!(ui.first_shown, Some(0), "{view:?}: Steam picked, the chip bar came");
        assert_eq!(ui.selected, Some(118), "{view:?}");
        ui.src_sel.clear();
        ui.keep_in_view();
        frames(&mut ui, &mut st);
        assert_eq!(ui.first_shown, Some(0), "{view:?}: chip removed, the chip bar went");
    }
}

/// A game the selection left by itself (not found by a search, its group collapsed) is
/// selected again once it is shown, unless the user picked another game meanwhile.
#[test]
fn the_selection_comes_back_after_a_search_or_a_collapsed_group() {
    use crate::config::GroupBy;
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    ui.selected = Some(2); // Bravo
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    ui.filter.search = "ec".into();
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.selected, Some(5), "Echo while searching");
    ui.filter.search = "e".into();
    ui.refresh_view_for(&st.library);
    ui.filter.search.clear();
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.selected, Some(2), "Bravo again");
    // Picked another game during the search: that one stays.
    ui.filter.search = "ec".into();
    ui.refresh_view_for(&st.library);
    ui.selected = Some(3);
    ui.filter.search.clear();
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.selected, Some(3));
    // Collapsing the selected game's group and opening it again.
    st.config.desktop.group_by = GroupBy::Source;
    ui.selected = Some(2);
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    ui.toggle_group(&mut st, "source:steam");
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_ne!(ui.selected, Some(2), "moved out of the collapsed group");
    ui.toggle_group(&mut st, "source:steam");
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.selected, Some(2), "back once the group is open");
}

/// A collection is where you are, not a filter: it has no removable chip, chips are only for
/// filters added on top of it, and Clear all keeps you in the collection.
#[test]
fn a_collection_is_a_place_not_a_filter() {
    let st = sort_lib();
    let mut ui = DesktopUi::new();
    ui.counts = Counts::compute(&st.library);
    ui.coll_sel = Some(7);
    assert!(ui.active_filters().is_empty(), "no chip for the collection");
    ui.filter_by(FilterValue::Facet(Facet::Genre, "RPG".into()), true);
    let chips: Vec<String> = ui.active_filters().into_iter().map(|(label, _)| label).collect();
    assert_eq!(chips, ["Genre: RPG"]);
    ui.clear_filters_on_top();
    assert!(ui.active_filters().is_empty());
    assert_eq!(ui.coll_sel, Some(7), "Clear all keeps the collection");
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.view.len(), 10, "the whole collection again");
}

/// The sidebar's Not installed wins over the top bar's Show: Installed, and the Show: menu says
/// so instead of claiming to show installed games.
#[test]
fn the_show_menu_says_when_the_sidebar_overrides_it() {
    use crate::config::QuickPreset;
    let mut st = sort_lib();
    st.config.desktop.preset = QuickPreset::Installed;
    let mut ui = DesktopUi::new();
    ui.sync_filter(&st);
    assert_eq!(ui.preset_text(QuickPreset::Installed), "Show: Installed");
    assert!(ui.filter.installed_only);
    ui.set_lib_sel(LibSel::NotInstalled);
    ui.sync_filter(&st);
    assert!(!ui.filter.installed_only, "the sidebar wins");
    assert_eq!(ui.preset_text(QuickPreset::Installed), "Show: Installed (overridden)");
    assert!(ui.dump_view(&st).contains("\nshow: Installed (overridden)\n"), "the view dump says so too");
    assert!(ui.preset_overridden(QuickPreset::Installed).is_some_and(|why| why.contains("sidebar")));
    assert_eq!(ui.preset_text(QuickPreset::Favorites), "Show: Favourites", "the others still apply");
}

/// The sidebar's sources, tags and fields follow that rule too: Ctrl+click adds a value on
/// top of the Library entry or collection, a plain click shows the value alone.
#[test]
fn sidebar_values_follow_the_library_entry_rule() {
    let st = sort_lib();
    let picks = [
        FilterValue::Source(SrcKey::source(Source::Steam)),
        FilterValue::Tag("Mine".into()),
        FilterValue::Facet(Facet::Genre, "rpg".into()),
        FilterValue::Facet(Facet::Platform, "pc".into()),
    ];
    for v in picks {
        let mut ui = DesktopUi::new();
        ui.counts = Counts::compute(&st.library);
        ui.set_lib_sel(LibSel::Installed);
        ui.pick_value(v.clone(), true);
        assert_eq!(ui.lib_sel, LibSel::Installed, "{v:?}: Ctrl adds on top");
        assert_eq!(ui.active_filters().len(), 1, "{v:?}: with its chip");
        ui.pick_value(v.clone(), true);
        assert!(ui.active_filters().is_empty(), "{v:?}: Ctrl+click again takes it off");
        assert_eq!(ui.lib_sel, LibSel::Installed);
        ui.coll_sel = Some(7);
        ui.pick_value(v.clone(), true);
        assert_eq!(ui.coll_sel, Some(7), "{v:?}: Ctrl adds on top of the collection");
        ui.pick_value(v.clone(), false);
        assert_eq!((ui.lib_sel, ui.coll_sel), (LibSel::All, None), "{v:?}: a plain click shows it alone");
        assert_eq!(ui.active_filters().len(), 1, "{v:?}");
    }
}

/// One rule for a Library entry and the filters picked with it, in the sidebar and on the game
/// page alike: a plain click picks only the value (back to All games), Ctrl+click adds the
/// value on top of the entry, which stays highlighted.
#[test]
fn a_library_entry_follows_one_rule_with_other_filters() {
    let st = sort_lib();
    let steam = || FilterValue::Source(SrcKey::source(Source::Steam));
    let mut ui = DesktopUi::new();
    ui.counts = Counts::compute(&st.library);
    ui.set_lib_sel(LibSel::Installed);
    ui.filter_by(steam(), true);
    assert_eq!(ui.lib_sel, LibSel::Installed, "Ctrl: added on top");
    assert!(ui.lib_entry_shown(LibSel::Installed), "and the entry still shows it");
    assert_eq!(ui.active_filters().len(), 1, "the added filter has its chip");
    ui.filter_by(steam(), false);
    assert_eq!(ui.lib_sel, LibSel::All, "a plain click picks the value alone");
    assert!(!ui.lib_entry_shown(LibSel::All), "All games isn't highlighted under a source");
    ui.set_lib_sel(LibSel::NotInstalled);
    ui.filter_by(FilterValue::Facet(Facet::Genre, "RPG".into()), false);
    assert_eq!(ui.lib_sel, LibSel::All, "Not installed is no exception");
}

/// "No games match" because of the search alone: clearing the search keeps the Show: preset and
/// the sidebar entry; Clear filters is only offered when there is something to clear.
#[test]
fn clearing_an_empty_search_keeps_the_filters() {
    use crate::config::QuickPreset;
    let mut st = sort_lib();
    st.config.desktop.preset = QuickPreset::Installed;
    st.config.desktop.installed_only = true;
    let mut ui = DesktopUi::new();
    ui.set_lib_sel(LibSel::Favorites);
    ui.filter.search = "zzz".into();
    assert!(ui.filtered_besides_search(&st.config.desktop));
    ui.filter.search.clear();
    assert_eq!(st.config.desktop.preset, QuickPreset::Installed);
    let mut d = st.config.desktop.clone();
    ui.filter.search = "zzz".into();
    ui.clear_filters(&mut d);
    assert_eq!((d.preset, d.installed_only, ui.lib_sel), (QuickPreset::All, false, LibSel::All));
    assert_eq!(ui.filter.search, "zzz", "Clear filters leaves the search to its own button");
    assert!(!ui.filtered_besides_search(&d), "nothing left but the search");
    // In a collection, Clear filters keeps you there, like Clear all on the chips: it is
    // where you are, not a filter.
    ui.coll_sel = Some(7);
    ui.src_sel = vec![SrcKey::source(Source::Gog)];
    d.preset = QuickPreset::Installed;
    assert!(ui.filtered_besides_search(&d));
    ui.clear_filters(&mut d);
    assert_eq!((ui.coll_sel, ui.src_sel.len(), d.preset), (Some(7), 0, QuickPreset::All));
    assert!(!ui.filtered_besides_search(&d), "the collection alone isn't a filter to clear");
}

/// The status bar names the collection you are in: it has no chip, and the sidebar that
/// highlights it may be hidden.
#[test]
fn the_status_bar_names_the_collection() {
    let st = sort_lib();
    let mut ui = DesktopUi::new();
    ui.counts = Counts::compute(&st.library);
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.count_text(ui.view.len()), format!("11 games · {} installed", ui.view_installed));
    ui.coll_sel = Some(7);
    ui.sync_filter(&st);
    ui.refresh_view_for(&st.library);
    assert_eq!(ui.count_text(ui.view.len()), format!("10 of 11 games in Ten · {} installed", ui.view_installed));
}

/// Every text drawn in a frame's shapes, with where it was drawn.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(egui::Rect, std::sync::Arc<egui::Galley>)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.visual_bounding_rect(), t.galley.clone())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// On a narrow bar, a long collection name is shortened so that the count text ends before
/// "· 3 selected" instead of running under it.
#[test]
fn a_long_collection_name_is_shortened_in_the_status_bar() {
    let mut st = sort_lib();
    let long = "My very long weekend backlog of cosy games for the holidays";
    let coll = crate::library::UserCollection { id: 7, name: long.into(), games: (1..=10).collect(), rule: None };
    st.library.set_user_collections(vec![coll]);
    st.config.desktop.view = crate::config::DesktopView::List;
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.coll_sel = Some(7);
    let mut frame = |ui: &mut DesktopUi| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 373.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
        out.textures_delta.clear();
        out.shapes
    };
    for _ in 0..3 {
        frame(&mut ui);
    }
    ui.multi = [1, 2, 3].into();
    frame(&mut ui);
    let shown = texts(&frame(&mut ui));
    let on_bar: Vec<_> = shown.iter().filter(|(r, _)| r.top() > 373.0 - 24.0).collect();
    let count_at =
        |text: fn(&str) -> bool| on_bar.iter().find(|(_, g)| text(g.text())).map(|(r, _)| *r).expect("on the bar");
    let count = count_at(|t| t.starts_with("10 of 11 games")).union(count_at(|t| t.ends_with("installed")));
    let selected = count_at(|t| t == "· 3 selected");
    assert!(count.right() <= selected.left(), "{count:?} runs into {selected:?}");
    assert!(selected.right() <= 520.0, "{selected:?} is on the bar");
    assert!(!on_bar.iter().any(|(_, g)| g.text().contains(long) && !g.elided), "the name is shortened");
}

/// An empty collection is never a dead end: it says "No games here yet" and offers Show all
/// games (not Clear filters, as nothing is filtered), which goes to All games.
#[test]
fn an_empty_collection_offers_all_games() {
    let mut st = sort_lib();
    let empty = crate::library::UserCollection { id: 8, name: "Empty".into(), games: vec![], rule: None };
    st.library.set_user_collections(vec![empty]);
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.coll_sel = Some(8);
    let mut frame = |ui: &mut DesktopUi, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
        out.textures_delta.clear();
        texts(&out.shapes)
    };
    for _ in 0..3 {
        frame(&mut ui, vec![]);
    }
    let shown = frame(&mut ui, vec![]);
    let drawn = |text: &str| shown.iter().find(|(_, g)| g.text() == text).map(|(r, _)| *r);
    assert!(ui.view.is_empty());
    assert!(drawn("No games here yet").is_some());
    assert!(drawn("Clear filters").is_none(), "nothing to clear");
    let button = drawn("Show all games").expect("Show all games is offered");
    let press = |pressed| egui::Event::PointerButton {
        pos: button.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(&mut ui, vec![egui::Event::PointerMoved(button.center())]);
    frame(&mut ui, vec![press(true)]);
    frame(&mut ui, vec![press(false)]);
    frame(&mut ui, vec![]);
    assert_eq!((ui.lib_sel, ui.coll_sel), (LibSel::All, None));
    assert_eq!(ui.view.len(), 11, "every game but the hidden one");
}

/// Group by and Show: stay on a wide top bar and go into the More menu on a short one (600 px:
/// a 900 px window at 150 %), so they never run over the view buttons.
#[test]
fn group_and_show_move_into_the_more_menu_on_a_short_bar() {
    use crate::config::{GroupBy, QuickPreset};
    let mut st = sort_lib();
    st.config.desktop.group_by = GroupBy::Source;
    st.config.desktop.preset = QuickPreset::Installed;
    let ctx = st.ctx().clone();
    let mut texts_at = |width: f32| {
        let mut ui = DesktopUi::new();
        let mut shown = vec![];
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 560.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
            out.textures_delta.clear();
            shown = texts(&out.shapes);
        }
        shown.into_iter().map(|(_, g)| g.text().to_owned()).collect::<Vec<_>>()
    };
    let wide = texts_at(1400.0);
    assert!(wide.iter().any(|t| t == "Group: Source"), "on the bar: {wide:?}");
    let short = texts_at(600.0);
    assert!(!short.iter().any(|t| t.starts_with("Group:") || t.starts_with("Show:")), "in the menu: {short:?}");
}

/// Esc in the search box clears the search. (Scripted screenshot runs need `focus:on` first
/// to see this: under xvfb the window has no focus, so egui gives no widget the keyboard.)
#[test]
fn esc_in_the_search_box_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new((1..=20).map(|i| fake_game(i, &format!("Game {i}"), Source::Steam)).collect());
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    let frame = |ui: &mut DesktopUi, st: &mut AppState, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |eui| ui.show(eui, st)).textures_delta.clear();
    };
    let key =
        |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    for _ in 0..3 {
        frame(&mut ui, &mut st, vec![]);
    }
    ui.focus_search = true;
    frame(&mut ui, &mut st, vec![]);
    frame(&mut ui, &mut st, vec![egui::Event::Text("game 1".into())]);
    assert_eq!(ui.filter.search, "game 1");
    frame(&mut ui, &mut st, vec![key(egui::Key::Escape)]);
    frame(&mut ui, &mut st, vec![]);
    assert_eq!(ui.filter.search, "", "Esc cleared it");
}

/// On a bar too short for the search box (480 px, even with Group and Show in the More menu),
/// the box opens in a popup below a search button. Enter hands the keyboard back to the games
/// and closes the popup, so that it no longer covers them.
#[test]
fn the_search_popup_closes_on_enter() {
    use crate::config::{GroupBy, QuickPreset};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new((1..=20).map(|i| fake_game(i, &format!("Game {i}"), Source::Steam)).collect());
    st.config.desktop.group_by = GroupBy::Source;
    st.config.desktop.preset = QuickPreset::MostPlayed;
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    let frame = |ui: &mut DesktopUi, st: &mut AppState, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 560.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |eui| ui.show(eui, st)).textures_delta.clear();
    };
    // Popups are areas in the foreground.
    let popups =
        || ctx.memory(|m| m.areas().visible_layer_ids()).iter().filter(|l| l.order == egui::Order::Foreground).count();
    for _ in 0..3 {
        frame(&mut ui, &mut st, vec![]);
    }
    let before = popups();
    ui.focus_search = true;
    frame(&mut ui, &mut st, vec![]);
    frame(&mut ui, &mut st, vec![egui::Event::Text("game".into())]);
    assert_eq!(ui.filter.search, "game");
    assert_eq!(popups(), before + 1, "the search box is in its popup");
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    frame(&mut ui, &mut st, vec![enter]);
    frame(&mut ui, &mut st, vec![]);
    assert_eq!(popups(), before, "Enter closed it");
    assert_eq!(ui.filter.search, "game", "the search stays");
}

/// The meshes drawn in a frame: (bounds, has a texture, vertex count). Console icons are
/// textured; a ★ is an untextured mesh of 21 vertices (a fan with a soft edge).
fn meshes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Rect, bool, usize)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(egui::Rect, bool, usize)>) {
        match shape {
            egui::Shape::Mesh(m) => {
                out.push((m.calc_bounds(), m.texture_id != egui::TextureId::default(), m.vertices.len()))
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// A favourite's ★ sits by its name, so the console icons line up down the list whether a
/// game is a favourite or not: in the Details view's list and in the List view, also with a
/// name long enough to be shortened.
#[test]
fn a_favourites_star_never_moves_the_console_icon() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let long = "Castlevania: Aria of Sorrow (Europe) (En,Fr,De,Es,It) Fan Translation Patch Edition";
    let gba = |id, name: &str, favorite| Game {
        installed: true,
        hidden: false,
        favorite,
        platform: Some("Nintendo Game Boy Advance".into()),
        emu: Some(EmuRef { platform: "nintendo_gameboyadvance".into(), ..Default::default() }),
        ..fake_game(id, name, Source::Emulator)
    };
    st.library = Library::new(vec![
        gba(1, "Advance Wars", false),
        gba(2, "Pokemon Unbound", true),
        gba(3, "Metroid Fusion", false),
        gba(4, long, true),
    ]);
    let ctx = st.ctx().clone();
    for view in [DesktopView::Details, DesktopView::List] {
        st.config.desktop.view = view;
        let mut ui = DesktopUi::new();
        let mut frame = |ui: &mut DesktopUi| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
            out.textures_delta.clear();
            out.shapes
        };
        for _ in 0..3 {
            frame(&mut ui);
        }
        let shapes = frame(&mut ui);
        let (shown, drawn) = (texts(&shapes), meshes(&shapes));
        // Each row's name, and the nearest console icon and ★ right of it on the same row.
        let row = |name: &str| {
            let (r, g) = shown
                .iter()
                .filter(|(r, g)| {
                    // Not the icon's initial: the name, perhaps shortened.
                    let t = g.text().trim_end_matches('…');
                    r.left() > 150.0 && t.len() > 2 && name.starts_with(t)
                })
                .min_by(|a, b| a.0.left().total_cmp(&b.0.left()))
                .unwrap_or_else(|| panic!("{view:?}: {name} is drawn"));
            let on_row = |textured: bool, verts: Option<usize>| {
                drawn
                    .iter()
                    .filter(|(m, t, n)| {
                        *t == textured
                            && verts.is_none_or(|v| v == *n)
                            && (m.center().y - r.center().y).abs() < 4.0
                            && m.left() > r.left()
                            && (textured || m.width() < 16.0)
                    })
                    .map(|m| m.0)
                    .min_by(|a, b| a.left().total_cmp(&b.left()))
            };
            (*r, g.elided, on_row(true, None).filter(|m| m.width() < 20.0), on_row(false, Some(21)))
        };
        let plain = row("Advance Wars");
        let icon_x = plain.2.unwrap_or_else(|| panic!("{view:?}: a console icon")).center().x;
        assert!(plain.3.is_none(), "{view:?}: no star on a game that isn't a favourite");
        for name in ["Pokemon Unbound", "Metroid Fusion", long] {
            let (text, elided, icon, star) = row(name);
            let icon = icon.unwrap_or_else(|| panic!("{view:?}: {name} has its console icon"));
            assert!((icon.center().x - icon_x).abs() < 0.5, "{view:?}: {name}'s icon at {icon:?}, not x {icon_x}");
            if name != "Metroid Fusion" {
                let star = star.unwrap_or_else(|| panic!("{view:?}: {name} has its star"));
                assert!(
                    star.left() >= text.right() && star.left() - text.right() < 16.0,
                    "{view:?}: {name}'s star by its name"
                );
                assert!(star.right() < icon.left(), "{view:?}: {name}'s star before its icon");
            }
            if name != long {
                assert!(!elided, "{view:?}: {name} is shown whole");
            } else if view == DesktopView::Details {
                assert!(elided, "the long name is shortened to fit before the star and icon");
            }
        }
    }
}

/// Ctrl + / Ctrl - / Ctrl + 0 and Ctrl + wheel change the UI scale setting and show the level,
/// except over the covers (Ctrl + wheel resizes them) and while the cover viewer is open.
#[test]
fn zoom_keys_and_ctrl_wheel_change_the_ui_scale() {
    use egui::{Event, Key, Modifiers};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let cover = dir.path().join("cover.png");
    image::RgbImage::new(1200, 1800).save(&cover).unwrap();
    let mut games: Vec<Game> =
        (1..=12).map(|i| Game { installed: true, ..fake_game(i, &format!("Game {i}"), Source::Steam) }).collect();
    games[0].art.cover = Some(cover);
    let broken = dir.path().join("broken.png");
    std::fs::write(&broken, b"not a picture").unwrap();
    games[1].art.cover = Some(broken);
    st.library = Library::new(games);
    st.config.desktop.view = DesktopView::Grid;
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    let mut time = 0.0;
    let mut frame = |ui: &mut DesktopUi, st: &mut AppState, events: Vec<Event>| {
        time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, st));
        out.textures_delta.clear();
        texts(&out.shapes).into_iter().map(|(_, g)| g).collect::<Vec<_>>()
    };
    let note = |shown: &[std::sync::Arc<egui::Galley>]| {
        shown.iter().find(|g| g.text().starts_with("Zoom ")).map(|g| (g.text().to_string(), g.rows.len()))
    };
    let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    let ctrl_wheel = |at: egui::Pos2| {
        vec![
            Event::PointerMoved(at),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::COMMAND,
            },
        ]
    };
    for _ in 0..3 {
        frame(&mut ui, &mut st, vec![]);
    }
    frame(&mut ui, &mut st, vec![key(Key::Plus)]);
    assert_eq!(st.config.ui_scale, 1.1);
    // (A new note is laid out unseen in its first frame.)
    let shown = frame(&mut ui, &mut st, vec![]);
    assert_eq!(note(&shown), Some(("Zoom 110 %".to_string(), 1)));
    assert_eq!(ctx.zoom_factor(), 1.1, "the interface follows the setting");
    for _ in 0..3 {
        frame(&mut ui, &mut st, vec![key(Key::Minus)]);
    }
    assert_eq!(st.config.ui_scale, 0.8);
    frame(&mut ui, &mut st, vec![]);
    // A wider note after a narrower one stays on one line.
    frame(&mut ui, &mut st, vec![key(Key::Plus), key(Key::Plus)]);
    let shown = frame(&mut ui, &mut st, vec![]);
    assert_eq!(note(&shown), Some(("Zoom 100 %".to_string(), 1)));
    frame(&mut ui, &mut st, vec![key(Key::Minus), key(Key::Minus)]);
    frame(&mut ui, &mut st, vec![key(Key::Num0)]);
    assert_eq!(st.config.ui_scale, 1.0);
    frame(&mut ui, &mut st, vec![]);
    // The status bar: one notch is one step.
    frame(&mut ui, &mut st, ctrl_wheel(egui::pos2(700.0, 790.0)));
    assert_eq!(st.config.ui_scale, 1.1);
    frame(&mut ui, &mut st, vec![key(Key::Num0)]);
    frame(&mut ui, &mut st, vec![]);
    // Over the covers it is the covers' size.
    let width = st.config.desktop.cover_width;
    for _ in 0..3 {
        frame(&mut ui, &mut st, ctrl_wheel(egui::pos2(600.0, 300.0)));
    }
    for _ in 0..10 {
        frame(&mut ui, &mut st, vec![]);
    }
    assert_eq!(st.config.ui_scale, 1.0, "the interface stays");
    assert!(st.config.desktop.cover_width > width, "the covers grow");
    // The cover viewer zooms its picture: the interface stays as it is.
    let g = st.library.games[0].clone();
    ui.dlg.viewer = viewer::ViewerDlg::open(&ctx, &g, crate::art::ArtSlot::Cover);
    assert!(ui.dlg.viewer.is_some());
    // The viewer's own level, bottom right: "Fit · 37 %" at fit.
    let level = |shown: &[std::sync::Arc<egui::Galley>]| {
        shown.iter().map(|g| g.text()).find(|t| t.ends_with(" %") && !t.starts_with("Zoom ")).map(str::to_string)
    };
    let mut fit = None;
    for _ in 0..300 {
        fit = level(&frame(&mut ui, &mut st, vec![]));
        if fit.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let fit = fit.expect("the picture's size is read");
    assert!(fit.starts_with("Fit"), "{fit}");
    let steps = [
        ("Ctrl +", vec![key(Key::Plus)]),
        ("Ctrl + wheel over the picture", ctrl_wheel(egui::pos2(700.0, 400.0))),
        ("Ctrl + wheel over the bottom bar", ctrl_wheel(egui::pos2(700.0, 790.0))),
        ("Ctrl -", vec![key(Key::Minus)]),
    ];
    let mut before = fit.clone();
    for (what, events) in steps {
        frame(&mut ui, &mut st, events);
        let now = level(&frame(&mut ui, &mut st, vec![])).unwrap();
        assert!(!now.starts_with("Fit") && now != before, "{what} zooms the picture: {before} to {now}");
        before = now;
        assert_eq!((st.config.ui_scale, ctx.zoom_factor()), (1.0, 1.0), "{what}: the interface stays");
    }
    frame(&mut ui, &mut st, vec![key(Key::Num0)]);
    let shown = frame(&mut ui, &mut st, vec![]);
    assert_eq!(level(&shown), Some(fit), "Ctrl + 0 fits the picture again");
    assert_eq!((st.config.ui_scale, ctx.zoom_factor()), (1.0, 1.0));
    // A picture that can't be shown doesn't zoom, and the interface stays as it is too.
    let g = st.library.games.iter().find(|g| g.display_name() == "Game 2").unwrap().clone();
    ui.dlg.viewer = viewer::ViewerDlg::open(&ctx, &g, crate::art::ArtSlot::Cover);
    for events in [vec![key(Key::Plus)], vec![key(Key::Minus)], vec![key(Key::Plus)], vec![]] {
        frame(&mut ui, &mut st, events);
    }
    assert_eq!((st.config.ui_scale, ctx.zoom_factor()), (1.0, 1.0), "with a picture that can't be shown");
}

/// The cover viewer's hint names every way to zoom the picture, and still fits beside the chips
/// of all five kinds of art in a window of the default size.
#[test]
fn the_cover_viewers_hint_fits_beside_every_kind_of_art() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let art = |name: &str| {
        let pic = dir.path().join(format!("{name}.png"));
        image::RgbImage::new(64, 64).save(&pic).unwrap();
        Some(pic)
    };
    let mut g = fake_game(1, "Game 1", Source::Steam);
    g.art = crate::model::Art {
        cover: art("cover"),
        hero: art("hero"),
        logo: art("logo"),
        icon: art("icon"),
        banner: art("banner"),
        video: None,
    };
    st.library = Library::new(vec![g.clone()]);
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.dlg.viewer = viewer::ViewerDlg::open(&ctx, &g, crate::art::ArtSlot::Cover);
    let mut time = 0.0;
    // The default window at 100 %, a 1200 px window (or the default one at about 130 %), and a
    // narrow one: each still says how to zoom, in as many words as fit.
    for (width, hint) in [
        (
            crate::main_window::DEFAULT.x,
            "Scroll, Ctrl + / - or double-click to zoom · drag sideways for the next picture",
        ),
        (1200.0, "Scroll, Ctrl + / - or double-click to zoom"),
        (800.0, "Scroll or Ctrl + / - to zoom"),
    ] {
        let mut shown = vec![];
        for _ in 0..3 {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
            out.textures_delta.clear();
            shown = texts(&out.shapes).into_iter().map(|(_, g)| g.text().to_string()).collect::<Vec<_>>();
        }
        assert!(shown.iter().any(|t| t == "Banner"), "the five chips: {shown:?}");
        assert!(shown.iter().any(|t| t == hint), "{width} px: {shown:?}");
    }
}

/// Settings → General's UI scale slider shows what the zoom keys set while Settings is open,
/// inside the main window and in its own.
#[test]
fn the_scale_slider_follows_the_zoom_keys() {
    use egui::{Event, Key, Modifiers};
    for own_windows in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.desktop.own_windows = own_windows;
        let ctx = st.ctx().clone();
        let mut ui = DesktopUi::new();
        ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::General));
        let mut time = 0.0;
        let mut frame = |ui: &mut DesktopUi, st: &mut AppState, events: Vec<Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1600.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |eui| ui.show(eui, st));
            out.textures_delta.clear();
            texts(&out.shapes).into_iter().map(|(_, g)| g.text().to_string()).collect::<Vec<_>>()
        };
        let plus = Event::Key {
            key: Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        // Down the page to Interface.
        let scroll = || {
            vec![
                Event::PointerMoved(egui::pos2(700.0, 800.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -5.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        // The slider's value: a row draws its controls before its title, and a slider below the
        // visible part draws no value yet.
        let value = |shown: &[String]| {
            let at = shown.iter().position(|t| t == "UI scale")?;
            shown[..at].iter().rev().find(|t| t.contains('.') && t.parse::<f32>().is_ok()).cloned()
        };
        let mut shown = vec![];
        for _ in 0..40 {
            shown = frame(&mut ui, &mut st, scroll());
            if value(&shown).is_some() {
                break;
            }
        }
        assert_eq!(value(&shown).as_deref(), Some("1.00"), "own windows {own_windows}: {shown:?}");
        frame(&mut ui, &mut st, vec![plus.clone()]);
        frame(&mut ui, &mut st, vec![plus]);
        let shown = frame(&mut ui, &mut st, vec![]);
        assert_eq!(st.config.ui_scale, 1.2);
        assert_eq!(value(&shown).as_deref(), Some("1.20"), "own windows {own_windows}");
    }
}

#[test]
fn addon_trust_prompt_texts_and_changes() {
    use crate::addons::Manifest;
    use addons::{Ack, permission_text, prompt_title};
    let m = Manifest {
        name: "Shop".into(),
        author: "Someone".into(),
        version: "1.2".into(),
        permissions: vec!["network".into(), "keyring".into(), "reads ~/.shop".into()],
        capabilities: vec!["library".into()],
        ..Default::default()
    };
    assert_eq!(prompt_title(&m), "Switch on Shop by Someone, version 1.2?");
    assert_eq!(prompt_title(&Manifest { name: "Bare".into(), ..Default::default() }), "Switch on Bare?");
    assert_eq!(permission_text("network"), "Connects to the internet");
    assert_eq!(permission_text("Home"), "Reads files in your home folder");
    assert_eq!(permission_text("lutris"), "Reads Lutris's game list");
    assert_eq!(permission_text("steam"), "Reads Steam's files");
    assert_eq!(permission_text("keyring"), "Stores its own passwords in your keyring");
    assert_eq!(permission_text(" reads ~/.shop "), "reads ~/.shop");

    let now = Ack::of(&m);
    assert_eq!(now.permissions, ["keyring", "network", "reads ~/.shop"], "sorted");
    assert_eq!(now.capabilities.as_deref(), Some(&["library".to_string()][..]));
    assert_eq!(Ack::parse(&now.to_text()), now, "round trip");
    assert!(now.covers(&now));
    // What an older Lodestar stored: the permissions, one per line, no capabilities.
    let legacy = Ack::parse("reads ~/.shop\nnetwork\nkeyring");
    assert_eq!(legacy.capabilities, None);
    assert!(legacy.covers(&now), "an old acknowledgement still counts when the permissions match");
    assert!(legacy.changes(&now).is_empty());
    // An update that asks for more, drops something and starts installing games.
    let mut m2 = m.clone();
    m2.permissions = vec!["network".into(), "steam".into(), "reads ~/.shop".into()];
    m2.capabilities = vec!["library".into(), "install".into()];
    let next = Ack::of(&m2);
    assert!(!now.covers(&next));
    assert_eq!(
        now.changes(&next),
        [
            "Now asks for: Reads Steam's files",
            "No longer asks for: Stores its own passwords in your keyring",
            "Now does: installs and uninstalls its games (Install)",
        ]
    );
    assert!(legacy.covers(&Ack::of(&Manifest {
        capabilities: vec!["x".into()],
        permissions: m.permissions.clone(),
        ..Default::default()
    })));
    // Nothing asked for is still something to allow once.
    let none = Ack::of(&Manifest::default());
    assert!(none.permissions.is_empty());
    assert!(!Ack::parse("").covers(&now));
    assert!(Ack::parse("").covers(&none));
}

/// An add-on already switched on before every add-on was asked about keeps running: opening the
/// Add-ons window records it as allowed, so only a later change to it asks again.
#[test]
fn addons_switched_on_before_stay_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    for id in ["was-on", "was-off", "legacy"] {
        let d = st.addons.addons_dir().join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("addon.toml"),
            format!("id = \"{id}\"\nexec = \"main.sh\"\npermissions = [\"network\"]\n"),
        )
        .unwrap();
        crate::test_support::write_exe(&d.join("main.sh"), "#!/bin/sh\necho {}\n");
    }
    st.config.addons.enabled = vec!["was-on".into(), "legacy".into()];
    st.db.kv_set("addons.ack.legacy", "network").unwrap();
    st.refresh_addons();
    addons::keep_allowed(&mut st);
    let ack = |st: &AppState, id: &str| st.db.kv_get(&format!("addons.ack.{id}"));
    let stored = addons::Ack::parse(&ack(&st, "was-on").unwrap());
    assert_eq!(stored.permissions, ["network"]);
    assert_eq!(stored.capabilities.as_deref(), Some(&["library".to_string()][..]));
    assert_eq!(ack(&st, "was-off"), None, "an add-on that is off is asked when switched on");
    // What an older Lodestar stored (permissions only) is made complete when it still covers the
    // add-on, so a later change of its capabilities asks again.
    let legacy = addons::Ack::parse(&ack(&st, "legacy").unwrap());
    assert_eq!(legacy.permissions, ["network"]);
    assert_eq!(legacy.capabilities.as_deref(), Some(&["library".to_string()][..]));

    // An add-on that changed since it was allowed is switched off and asked about again.
    st.db
        .kv_set(
            "addons.ack.was-on",
            &addons::Ack { permissions: vec![], capabilities: Some(vec!["library".into()]) }.to_text(),
        )
        .unwrap();
    let off = addons::switch_off_changed(&mut st);
    assert_eq!(off, ["was-on"]);
    assert_eq!(st.config.addons.enabled, ["legacy"]);
    assert!(addons::switch_off_changed(&mut st).is_empty(), "once");
    st.db.kv_delete("addons.ack.legacy").unwrap();
    assert_eq!(ack(&st, "legacy"), None);

    // An older answer of an add-on that is off isn't made complete, and doesn't count when it
    // is switched on: it is asked about once more.
    st.db.kv_set("addons.ack.was-off", "network\nnetwork\n ").unwrap();
    addons::keep_allowed(&mut st);
    assert_eq!(ack(&st, "was-off").as_deref(), Some("network\nnetwork\n "));
    let info = st.addons.get("was-off").unwrap().clone();
    assert!(!addons::acknowledged(&st, &info));
    // Older and newer answers compare alike (doubles and blanks dropped).
    assert!(addons::Ack::parse("network\nnetwork\n ").covers(&addons::Ack::of(&info.manifest)));
    st.db.kv_set("addons.ack.was-off", &addons::Ack::of(&info.manifest).to_text()).unwrap();
    assert!(addons::acknowledged(&st, &info));
}

/// Settings → Libraries: switching one library add-on on while the whole add-on source was off
/// leaves the other library add-ons off, as their rows showed them; metadata add-ons stay on.
#[test]
fn libraries_switch_one_addon_on() {
    let mut cfg = crate::config::Config::default();
    cfg.addons.enabled = vec!["lib-a".into(), "lib-b".into(), "meta".into()];
    cfg.scan.disabled_sources = vec!["addon".into(), "steam".into()];
    let is_library = |a: &str| a.starts_with("lib-");
    super::libraries::set_addon_on(&mut cfg, "lib-b", true, is_library);
    assert_eq!(cfg.addons.enabled, ["meta", "lib-b"]);
    assert_eq!(cfg.scan.disabled_sources, ["steam"]);
    // With the source on, switching one on or off touches only that one.
    super::libraries::set_addon_on(&mut cfg, "lib-a", true, is_library);
    assert_eq!(cfg.addons.enabled, ["meta", "lib-b", "lib-a"]);
    super::libraries::set_addon_on(&mut cfg, "lib-b", false, is_library);
    assert_eq!(cfg.addons.enabled, ["meta", "lib-a"]);
}

#[test]
fn changed_off_text_for_one_or_several() {
    let one = addons::changed_off_text(&["Shop".into()], false);
    assert_eq!(one, "Shop changed since you allowed it, so it is off until you switch it on again.");
    let two = addons::changed_off_text(&["Shop".into(), "Other".into(), "Third".into()], true);
    assert_eq!(
        two,
        "Shop, Other and Third changed since you allowed them, so they are off. Switch them on again in desktop mode: menu → Add-ons."
    );
    assert_eq!(addons::changed_off_text(&[], true), "");
}

/// Write a switched-on add-on "shop" with one game menu item into the test app's add-ons folder.
fn actions_addon_on(st: &mut AppState) {
    let dir = st.addons.addons_dir().join("shop");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("addon.toml"),
        "contract = 2\nid = \"shop\"\nexec = \"main.sh\"\ncapabilities = [\"library\", \"actions\"]\n\
         [[actions]]\nid = \"open-page\"\nlabel = \"Open on Shop\"\n",
    )
    .unwrap();
    crate::test_support::write_exe(&dir.join("main.sh"), "#!/bin/sh\necho '{}'\n");
    st.config.addons.enabled = vec!["shop".into()];
    st.refresh_addons();
}

/// An add-on game's right-click menu gets its add-on's items; other games and a switched-off
/// add-on's games get none.
#[test]
fn add_on_menu_items_only_for_its_games_while_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    actions_addon_on(&mut st);
    let mut own = fake_game(1, "Shop Game", Source::Addon);
    own.source_id = "shop:RJ1".into();
    let mut other = fake_game(2, "Other Game", Source::Addon);
    other.source_id = "elsewhere:1".into();
    st.library = Library::new(vec![own, other, fake_game(3, "Steam Game", Source::Steam)]);
    let labels =
        |st: &AppState, id| StoreCaps::compute(st, id).addon_actions.into_iter().map(|a| a.label).collect::<Vec<_>>();
    assert_eq!(labels(&st, 1), ["Open on Shop"]);
    assert_eq!(StoreCaps::compute(&st, 1).addon_actions[0].game.as_deref(), Some("RJ1"));
    assert!(labels(&st, 2).is_empty() && labels(&st, 3).is_empty());
    st.config.addons.enabled.clear();
    assert!(labels(&st, 1).is_empty(), "switched off");
}

/// The input of a window `width` × 900 pt.
pub(super) fn window(width: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 900.0))),
        ..Default::default()
    }
}

/// One frame of the whole window with this input; the texts drawn.
pub(super) fn frame_of(
    ui: &mut DesktopUi,
    st: &mut AppState,
    input: egui::RawInput,
) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    let ctx = st.ctx().clone();
    let mut out = ctx.run_ui(input, |eui| ui.show(eui, st));
    out.textures_delta.clear();
    texts(&out.shapes)
}

/// One frame of a 1400 × 900 window with these events; the texts drawn.
fn frame_with(
    ui: &mut DesktopUi,
    st: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    frame_of(ui, st, egui::RawInput { events, ..window(1400.0) })
}

/// Where `text` was drawn in `shown`, if it was.
pub(super) fn drawn_at(shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], text: &str) -> Option<egui::Rect> {
    shown.iter().find(|(_, g)| g.text() == text).map(|(r, _)| *r)
}

/// Where `text` was drawn last (on top).
fn drawn_last_at(shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], text: &str) -> Option<egui::Rect> {
    shown.iter().rev().find(|(_, g)| g.text() == text).map(|(r, _)| *r)
}

/// Click the middle of `at`, then draw a few frames; the texts of the last one.
fn click_at(ui: &mut DesktopUi, st: &mut AppState, at: egui::Rect) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    let press = |pressed| egui::Event::PointerButton {
        pos: at.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(ui, st, vec![egui::Event::PointerMoved(at.center())]);
    frame_with(ui, st, vec![press(true)]);
    frame_with(ui, st, vec![press(false)]);
    frame_with(ui, st, vec![]);
    frame_with(ui, st, vec![])
}

/// Save backups switched on in a test home whose save-location list was just checked (and not
/// had), so the backup thread doesn't go online for it.
fn saves_on_offline(st: &mut AppState, folder: std::path::PathBuf) {
    let meta = crate::saves::manifest::Meta { checked: crate::model::now_unix(), failed: true, ..Default::default() };
    let dir = crate::saves::manifest::dir(&st.paths.cache_dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
    st.config.save_backups.enabled = true;
    st.config.save_backups.folder = Some(crate::test_support::made(folder));
}

/// Wait for the save-backups thread to finish what it was sent.
fn saves_settle(st: &mut AppState) {
    let until = Instant::now() + Duration::from_secs(20);
    while st.saves.busy {
        assert!(Instant::now() < until, "the save-backups thread didn't finish");
        st.poll_saves();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Save backups add nothing anywhere until they are switched on: no game menu item, no sidebar
/// item; once on, only games whose saves can be found get the game menu item.
#[test]
fn save_backups_appear_only_when_switched_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut emu = fake_game(2, "A ROM", Source::Emulator);
    emu.emu = None;
    st.library = Library::new(vec![fake_game(1, "Hades", Source::Steam), emu]);
    let menu_texts = |st: &AppState, id: GameId, saves_on: bool| {
        let ctx = egui::Context::default();
        let caps = StoreCaps::compute(st, id);
        let g = st.library.get(id).unwrap().clone();
        let mut acts = vec![];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                menus::game_menu(
                    ui,
                    &g,
                    false,
                    false,
                    Some(&caps),
                    (&st.library, None),
                    &DesktopUi::new().pal,
                    &mut acts,
                );
                explorer::games_menu_items(ui, 2, saves_on);
            });
        });
        out.textures_delta.clear();
        texts(&out.shapes).into_iter().map(|(_, g)| g.text().to_string()).collect::<Vec<_>>()
    };
    let off = menu_texts(&st, 1, st.config.save_backups.enabled);
    assert!(!off.iter().any(|t| t.starts_with("Saves") || t == "Back up saves of these games"), "{off:?}");
    st.config.save_backups.enabled = true;
    let on = menu_texts(&st, 1, true);
    assert!(on.iter().any(|t| t.starts_with("Saves")), "{on:?}");
    assert!(on.iter().any(|t| t == "Back up saves of these games"), "{on:?}");
    assert!(StoreCaps::compute(&st, 2).saves.is_empty(), "one that isn't downloaded");
}

/// Settings → Save backups shows only its switch while off; switched on, the folder, the
/// totals and Back up all saves now.
#[test]
fn the_save_backups_page_is_one_switch_until_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Hades", Source::Steam)]);
    let mut ui = DesktopUi::new();
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::SaveBackups));
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Back up game saves").is_some());
    let (title, tag) = (drawn_at(&shown, "Save backups").unwrap(), drawn_at(&shown, "Experimental"));
    assert!(tag.is_some(), "said before it is switched on: {title:?}");
    assert!(drawn_at(&shown, crate::saves::EXPERIMENTAL_NOTE).is_some());
    assert!(drawn_at(&shown, "Back up all saves now").is_none());
    assert!(drawn_at(&shown, "Backup folder").is_none());
    // (Only whether there are backups from before is looked at.)
    saves_settle(&mut st);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(!st.has_backups() && drawn_at(&shown, "Backup folder").is_none());
    assert!(!st.saves.started || !st.saves_ctx().online, "and no list is fetched");
    saves_on_offline(&mut st, dir.path().join("backups"));
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "When to back up").is_some());
    assert!(drawn_at(&shown, "Backup folder").is_some());
    assert!(drawn_at(&shown, "Back up all saves now").is_some());
    assert!(drawn_at(&shown, "Advanced").is_some());
    saves_settle(&mut st);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "No backups yet").is_some(), "the totals were asked when the page opened");
}

/// Restore… on a backup only asks; the saves change once Restore is clicked. While a game runs,
/// the dialog says to close it first and Restore… does nothing.
#[test]
fn a_restore_asks_first_and_waits_for_a_running_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves.clone());
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    std::fs::write(saves.join("slot.sav"), b"second").unwrap();

    let mut ui = DesktopUi::new();
    // A wrong folder: taken away and another one added right there, not only under Advanced.
    ui.push(Action::SaveBackups(1));
    frame_with(&mut ui, &mut st, vec![]);
    saves_settle(&mut st);
    (0..3).for_each(|_| drop(frame_with(&mut ui, &mut st, vec![])));
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let advanced = drawn_at(&shown, "Advanced").unwrap().top();
    assert!(["Leave out", "Add folder…"].iter().all(|b| drawn_at(&shown, b).is_some_and(|at| at.top() < advanced)));
    // Named after what was clicked, and that first.
    for (open, name, first) in [
        (Action::SaveBackups(1), "Save folders and choices", "THIS GAME'S CHOICES"),
        (Action::AllBackups(1), "All backups", "BACKUPS"),
    ] {
        ui.push(open);
        frame_with(&mut ui, &mut st, vec![]);
        saves_settle(&mut st);
        for _ in 0..3 {
            frame_with(&mut ui, &mut st, vec![]);
        }
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let at = |text: &str| drawn_last_at(&shown, text).unwrap_or_else(|| panic!("{name}: {text}")).top();
        let second = if first == "BACKUPS" { "THIS GAME'S CHOICES" } else { "BACKUPS" };
        assert!(at(name) < at(first) && at(first) < at(second), "{name}");
    }
    for _ in 0..4 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "~/.local/share/madeup").is_some(), "its own folder is listed");
    // The dialog's (drawn last, over the game page's Saves section and its own Restore…).
    let restore = drawn_last_at(&shown, "Restore…").expect("a backup to restore");
    let shown = click_at(&mut ui, &mut st, restore);
    assert!(drawn_at(&shown, "Restore saves?").is_some(), "it asks first");
    assert_eq!(st.saves.restoring, None);
    let cancel = drawn_at(&shown, "Cancel").unwrap();
    let shown = click_at(&mut ui, &mut st, cancel);
    assert!(drawn_at(&shown, "Restore saves?").is_none());
    assert_eq!(std::fs::read(saves.join("slot.sav")).unwrap(), b"second", "Cancel restores nothing");

    let shown = click_at(&mut ui, &mut st, restore);
    let yes = drawn_at(&shown, "Restore").expect("the question's Restore");
    // (Not before Lodestar knows all it has to ask.)
    click_at(&mut ui, &mut st, yes);
    assert_eq!(st.saves.restoring, None);
    saves_settle(&mut st);
    frame_with(&mut ui, &mut st, vec![]);
    click_at(&mut ui, &mut st, yes);
    saves_settle(&mut st);
    assert_eq!(std::fs::read(saves.join("slot.sav")).unwrap(), b"first", "restored once answered");

    st.launcher.pretend_running(1);
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let note = "Close the game first: saves are never restored while a game runs.";
    assert!(drawn_at(&shown, note).is_some(), "{:?}", shown.iter().map(|(_, g)| g.text()).collect::<Vec<_>>());
    let restore = drawn_last_at(&shown, "Restore…").unwrap();
    let shown = click_at(&mut ui, &mut st, restore);
    assert!(drawn_at(&shown, "Restore saves?").is_none(), "no question while a game runs");
}

/// The game's page has one button for its saves, with all of it in a menu; "All backups" opens them on the page.
#[test]
fn one_button_has_all_of_a_games_saves() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    crate::test_support::write_file(&saves.join("slot.sav"), b"first");
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let frames = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        frame_with(ui, st, vec![])
    };
    let menu = ["Back up now", "Restore latest…", "All backups (1)…", "Save folders and choices…"];
    let button = "Saves      ";
    let shown = frames(&mut ui, &mut st);
    assert_eq!(menu.map(|t| drawn_at(&shown, t).is_some()), [false; 4], "only the one button");
    let shown = click_at(&mut ui, &mut st, drawn_last_at(&shown, button).expect("the button"));
    assert_eq!(menu.map(|t| drawn_at(&shown, t).is_some()), [true; 4]);
    click_at(&mut ui, &mut st, drawn_at(&shown, menu[2]).unwrap());
    let shown = frames(&mut ui, &mut st);
    assert!(drawn_at(&shown, "All backups (1)").is_some() && drawn_at(&shown, menu[0]).is_none());
    click_at(&mut ui, &mut st, drawn_at(&shown, "Hide").unwrap());
    let shown = frames(&mut ui, &mut st);
    assert!(drawn_at(&shown, "All backups (1)").is_none());
    // When it is backed up is in the window behind the last entry.
    let shown = click_at(&mut ui, &mut st, drawn_last_at(&shown, button).unwrap());
    click_at(&mut ui, &mut st, drawn_at(&shown, menu[3]).unwrap());
    assert!(drawn_at(&frames(&mut ui, &mut st), "When to back up").is_some());
    // Switched off while the page is open: nothing of it stays.
    st.config.save_backups.enabled = false;
    let shown = frames(&mut ui, &mut st);
    assert!(drawn_at(&shown, "Saves").is_none() && drawn_at(&shown, button).is_none());
}

/// A folder the player added isn't known to hold saves: the page says so beside the backup, and "It's right"
/// ends it. Before the first backup it says what the folder holds.
#[test]
fn a_folder_not_known_to_hold_saves_is_said_on_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let own = st.paths.home.join("Games/Mine");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("profile.dat"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, own.clone());
    saves_settle(&mut st);
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let look = |ui: &mut DesktopUi, st: &mut AppState| {
        frame_with(ui, st, vec![]);
        saves_settle(st);
        for _ in 0..2 {
            frame_with(ui, st, vec![]);
        }
        frame_with(ui, st, vec![])
    };
    let holds = "Not sure yet that these are saves: 1 file, newest from today";
    let unsure = "Not sure yet that these are saves.";
    let shown = look(&mut ui, &mut st);
    assert!(drawn_at(&shown, holds).is_some() && drawn_at(&shown, unsure).is_none());
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    let shown = look(&mut ui, &mut st);
    assert!(drawn_at(&shown, holds).is_none() && drawn_at(&shown, unsure).is_some());
    let right = drawn_at(&shown, "It's right").unwrap();
    click_at(&mut ui, &mut st, right);
    let shown = look(&mut ui, &mut st);
    assert!(drawn_at(&shown, unsure).is_none() && drawn_at(&shown, "It's right").is_none());
    assert_eq!(st.config.save_backups.fine, [own]);
}

/// Whatever the mark on the game's page says, a click opens the menu of its saves, and so does the keyboard. Where there
/// is no mark, the Saves part of the page has the button.
#[test]
fn every_save_mark_opens_the_menu() {
    use crate::saves::worker::{Folder, View};
    let (_dir, mut st, _) = page_of_backups(1);
    let backup = |settings| crate::saves::store::Backup { settings, ..st.backups_of(1)[0].clone() };
    let (saves, copy) = (vec![backup(false)], vec![backup(true)]);
    let here = || vec![Folder { path: "/p".into(), files: 1, bytes: 1 }];
    let view = |folders: Vec<Folder>, backups: &[_], changed| View {
        folders,
        backups: backups.to_vec(),
        changed,
        known: true,
        ..View::default()
    };
    let states = [
        ("Backed up", view(here(), &saves, Some(false))),
        ("Has backups", View { untold: true, ..view(here(), &saves, None) }),
        ("Saves changed since backup", view(here(), &saves, Some(true))),
        ("Saves in your backups", view(vec![], &saves, None)),
        ("Only settings in your backups", view(vec![], &copy, None)),
        ("Not backed up yet", view(here(), &[], None)),
        ("Backup folder isn't there", View { away: true, ..view(here(), &[], None) }),
    ];
    st.config.save_backups.set_when(crate::saves::rules::When::ByHand);
    // (The first frame takes the selection of the last run, and the page looks once when it opens. What is made up here
    // comes after that.)
    let page = |st: &mut AppState| {
        let mut ui = DesktopUi::new();
        frame_with(&mut ui, st, vec![]);
        ui.selected = Some(1);
        frame_with(&mut ui, st, vec![]);
        saves_settle(st);
        ui
    };
    let menu = "Save folders and choices…";
    for (label, view) in states {
        for by_key in [false, true] {
            let mut ui = page(&mut st);
            st.saves.page_view = Some((1, Some(view.clone())));
            frame_with(&mut ui, &mut st, vec![]);
            let shown = frame_with(&mut ui, &mut st, vec![]);
            // (The page's line about it can have the same words: the mark is above.)
            let at = drawn_at(&shown, label).unwrap_or_else(|| panic!("no mark: {label}"));
            assert!(drawn_at(&shown, menu).is_none());
            let shown = if by_key {
                assert!(tab_to(&mut ui, &mut st, at), "{label}");
                press_key(&mut ui, &mut st, egui::Key::Enter)
            } else {
                click_at(&mut ui, &mut st, at)
            };
            assert!(drawn_at(&shown, menu).is_some(), "{label}, by key: {by_key}");
        }
    }
    // None of them: the button.
    for view in [View::default(), View { known: true, ..View::default() }] {
        let mut ui = page(&mut st);
        st.saves.page_view = Some((1, Some(view)));
        frame_with(&mut ui, &mut st, vec![]);
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let button = drawn_at(&shown, "Saves      ").expect("the button");
        assert!(drawn_at(&click_at(&mut ui, &mut st, button), menu).is_some());
    }
}

/// On the game's page, "Saves changed since backup" offers to back up now: two clicks. The switches under
/// "Mark games that are backed up" show with it, and the one for the page takes the chip away.
#[test]
fn the_saves_chip_offers_to_back_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves.clone());
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let look = |ui: &mut DesktopUi, st: &mut AppState| {
        st.saves.page_view = None;
        frame_with(ui, st, vec![]);
        saves_settle(st);
        for _ in 0..2 {
            frame_with(ui, st, vec![]);
        }
        frame_with(ui, st, vec![])
    };
    let not_yet = "Not backed up yet";
    let count = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], what: &str| {
        shown.iter().filter(|(_, g)| g.text() == what).count()
    };
    let before = count(&look(&mut ui, &mut st), not_yet);
    st.config.save_backups.set_when(crate::saves::rules::When::ByHand);
    assert_eq!(count(&look(&mut ui, &mut st), not_yet), before + 1, "only when nothing backs it up by itself");
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    let chip = "Saves changed since backup";
    assert!(drawn_at(&look(&mut ui, &mut st), chip).is_none());
    std::fs::write(saves.join("slot.sav"), b"second").unwrap();
    let shown = look(&mut ui, &mut st);
    let at = drawn_at(&shown, chip).expect("the chip");
    let buttons = count(&shown, "Back up now");
    click_at(&mut ui, &mut st, at);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert_eq!(count(&shown, "Back up now"), buttons + 1, "offered");
    let offer = drawn_last_at(&shown, "Back up now").unwrap();
    click_at(&mut ui, &mut st, offer);
    saves_settle(&mut st);
    assert_eq!(st.backups_of(1).len().max(st.page_saves(1).unwrap().backups.len()), 2);
    let shown = look(&mut ui, &mut st);
    assert!(drawn_at(&shown, chip).is_none() && drawn_at(&shown, "Backed up").is_some());
    st.config.save_backups.mark_page = false;
    assert!(drawn_at(&look(&mut ui, &mut st), "Backed up").is_none());

    ui.push(Action::Settings(settings::Tab::SaveBackups));
    let settings = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..4 {
            frame_with(ui, st, vec![]);
        }
        let shown = frame_with(ui, st, vec![]);
        let rows = ["Mark games that are backed up", "In the game list", "On the game's page"];
        (
            rows.map(|t| drawn_at(&shown, t).is_some()),
            shown.iter().map(|(_, g)| g.text().to_string()).collect::<Vec<_>>(),
        )
    };
    let (rows, shown) = settings(&mut ui, &mut st);
    assert_eq!(rows, [true; 3], "{shown:?}");
    st.config.save_backups.show_mark = false;
    assert_eq!(settings(&mut ui, &mut st).0, [true, false, false]);
}

/// A folder the player added may be the wrong one: one line on the game's page and in the Save folders
/// window, with its two answers; the tick waits, the wording stays. "It's right" ends it.
#[test]
fn a_save_folder_that_may_be_wrong_is_said() {
    use crate::history::{Ended, Session};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let odd = st.paths.home.join("Games/Odd");
    crate::test_support::write_file(&odd.join("GameUserSettings.ini"), b"volume=3");
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, odd);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let frames = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..4 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
        }
        frame_with(ui, st, vec![])
    };
    let line = "The folder ~/Games/Odd may not be where this game saves: it has only settings or logs.";
    let count = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], what: &str| {
        shown.iter().filter(|(_, g)| g.text() == what).count()
    };
    assert_eq!(count(&frames(&mut ui, &mut st), line), 0);
    for hours in [1, 3] {
        let started = crate::model::now_unix() + hours * 3600;
        st.history.push(Session { game: 1, started, secs: 3600, ended: Ended::Closed });
    }
    let shown = frames(&mut ui, &mut st);
    assert_eq!([line, "Choose another folder", "It's right", "Backed up"].map(|t| count(&shown, t)), [1; 4]);
    ui.push(Action::SaveBackups(1));
    let shown = frames(&mut ui, &mut st);
    assert_eq!([line, "Choose another folder", "It's right"].map(|t| count(&shown, t)), [2; 3], "in the window too");
    let right = drawn_last_at(&shown, "It's right").unwrap();
    click_at(&mut ui, &mut st, right);
    let shown = frames(&mut ui, &mut st);
    assert_eq!([line, "Choose another folder", "It's right"].map(|t| count(&shown, t)), [0; 3]);
}

/// The backup folder isn't there: said with its path on the game's page, the Save backups page and in Settings,
/// each with the ways on; none of them says that the game is backed up, or not yet.
#[test]
fn a_backup_folder_that_is_away_is_said() {
    use crate::saves::away::{AGAIN, ANOTHER};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    crate::test_support::write_file(&saves.join("slot.sav"), b"first");
    let folder = dir.path().join("drive/backups");
    saves_on_offline(&mut st, folder.clone());
    st.config.save_backups.set_when(crate::saves::rules::When::ByHand);
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    std::fs::rename(dir.path().join("drive"), dir.path().join("away")).unwrap();
    st.count_saves();
    saves_settle(&mut st);
    let frames = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..4 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        frame_with(ui, st, vec![])
    };
    let says = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], page: &str| {
        let all: Vec<&str> = shown.iter().map(|(_, g)| g.text()).collect();
        let line = |t: &&str| t.starts_with("The backup folder isn't there: ") && t.contains("drive/backups");
        assert!(all.iter().any(line), "{page}: {all:?}");
        for t in [ANOTHER, AGAIN] {
            assert!(all.iter().any(|a| a.trim_end_matches('…') == t), "{page}: {t}: {all:?}");
        }
        let wrong = ["Backed up", "Not backed up yet", "No backups yet", "Saves changed since backup"];
        assert!(!all.iter().any(|t| wrong.iter().any(|w| t.starts_with(w))), "{page}: {all:?}");
    };
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    let shown = frames(&mut ui, &mut st);
    let saves = drawn_last_at(&shown, "Saves      ").expect("its menu");
    says(&click_at(&mut ui, &mut st, saves), "the game's page");
    ui.push(Action::BackupsPage);
    says(&frames(&mut ui, &mut st), "the Save backups page");
    let mut ui = DesktopUi::new();
    ui.push(Action::Settings(settings::Tab::SaveBackups));
    let shown = frames(&mut ui, &mut st);
    says(&shown, "Settings");
    assert!(!folder.exists());
    click_at(&mut ui, &mut st, drawn_last_at(&shown, AGAIN).unwrap());
    saves_settle(&mut st);
    assert!(folder.is_dir());
    let shown = frames(&mut ui, &mut st);
    assert!(drawn_at(&shown, AGAIN).is_none() && drawn_at(&shown, "No backups yet").is_some());
}

/// The question before a restore is drawn over the list of backups however often it is opened,
/// from the game's page or the list, with the backups listed before the window shows or after; and
/// the second click of a double-click doesn't answer it.
#[test]
fn the_restore_question_is_always_on_top() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    st.count_saves();
    saves_settle(&mut st);
    let backup = st.latest_backup(1).unwrap().path;
    let mut ui = DesktopUi::new();
    let on_top = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], when: &str| {
        let last = |t: &str| shown.iter().rposition(|(_, g)| g.text() == t);
        let list = last("Close").expect("the list of backups");
        assert!(last("Restore saves?").is_some_and(|q| q > list), "{when}: the question is on top");
    };
    for round in 0..12 {
        let early = round % 4 != 3;
        ui.push(if round % 2 == 0 { Action::RestoreSaves(1) } else { Action::RestoreBackup(1, backup.clone()) });
        frame_with(&mut ui, &mut st, vec![]);
        for _ in 0..if early { 0 } else { 3 } {
            frame_with(&mut ui, &mut st, vec![]);
        }
        saves_settle(&mut st);
        for _ in 0..3 {
            frame_with(&mut ui, &mut st, vec![]);
        }
        let shown = frame_with(&mut ui, &mut st, vec![]);
        on_top(&shown, &format!("round {round}, page"));
        let shown = click_at(&mut ui, &mut st, drawn_last_at(&shown, "Cancel").unwrap());
        assert!(drawn_at(&shown, "Restore saves?").is_none(), "round {round}: cancelled");
        let restore = drawn_last_at(&shown, "Restore…").unwrap();
        click_at(&mut ui, &mut st, restore);
        let shown = click_at(&mut ui, &mut st, restore);
        on_top(&shown, &format!("round {round}, a row, clicked twice"));
        let shown = click_at(&mut ui, &mut st, drawn_last_at(&shown, "Cancel").unwrap());
        let shown = click_at(&mut ui, &mut st, drawn_last_at(&shown, "Close").unwrap());
        assert!(drawn_at(&shown, "Restore saves?").is_none() && ui.dlg.saves.is_none(), "round {round}: closed");
    }
    assert_eq!(st.saves.restoring, None);
}

/// Restore… on a game with no backup to restore asks nothing, also not later, once one is made.
#[test]
fn a_restore_with_no_backup_never_asks_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves);
    saves_settle(&mut st);
    let mut ui = DesktopUi::new();
    let frames = |st: &mut AppState, ui: &mut DesktopUi| {
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
        }
        frame_with(ui, st, vec![])
    };
    ui.push(Action::RestoreSaves(1));
    let shown = frames(&mut st, &mut ui);
    assert!(drawn_at(&shown, "Restore saves?").is_none());
    let back_up = drawn_last_at(&shown, "Back up saves now").unwrap();
    click_at(&mut ui, &mut st, back_up);
    let shown = frames(&mut st, &mut ui);
    assert!(drawn_last_at(&shown, "Restore…").is_some(), "the backup is listed");
    assert!(drawn_at(&shown, "Restore saves?").is_none(), "and nothing is asked");
}

/// An answer to a look from before the window opened may lack the backup asked about (a game
/// added again): the question waits for the answers still to come.
#[test]
fn a_restore_waits_for_the_look_that_lists_its_backup() {
    use crate::saves::worker::View;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    st.count_saves();
    saves_settle(&mut st);
    let backup = st.latest_backup(1).unwrap();
    let mut ui = DesktopUi::new();
    ui.push(Action::RestoreBackup(1, backup.path.clone()));
    frame_with(&mut ui, &mut st, vec![]);
    saves_settle(&mut st);
    let full = st.saves.view.clone();
    ui.dlg.saves = None;
    // Again, with an older look's answer first.
    ui.push(Action::RestoreBackup(1, backup.path));
    frame_with(&mut ui, &mut st, vec![]);
    saves_settle(&mut st);
    (st.saves.looks, st.saves.view) = (1, Some((1, Some(View::default()))));
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Restore saves?").is_none());
    (st.saves.looks, st.saves.view) = (0, full);
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Restore saves?").is_some());
}

/// The Save backups page's question isn't answered by the second click of a double-click either.
#[test]
fn a_double_click_on_the_backups_page_leaves_its_question_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    let mut ui = DesktopUi::new();
    ui.push(Action::BackupsPage);
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
        saves_settle(&mut st);
    }
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let restore = drawn_last_at(&shown, "Restore saves").expect("the game's newest backup");
    let shown = click_at(&mut ui, &mut st, restore);
    assert!(drawn_at(&shown, "Restore saves?").is_some());
    let shown = click_at(&mut ui, &mut st, restore);
    assert!(drawn_at(&shown, "Restore saves?").is_some(), "still open");
}

/// With the keyboard alone: Tab to a game of the list, Enter shows it, Tab to its Restore saves, which asks.
#[test]
fn a_restore_is_reached_from_the_list_with_the_keyboard() {
    let (_dir, mut st, mut ui) = page_of_backups(3);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let times = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], what: &str| {
        shown.iter().filter(|(_, g)| g.text() == what).count()
    };
    let name = "Quest 002";
    assert_eq!(times(&shown, name), 1, "only its row");
    let row = drawn_at(&shown, name).unwrap();
    assert!(tab_to(&mut ui, &mut st, row));
    let shown = press_key(&mut ui, &mut st, egui::Key::Enter);
    assert_eq!(times(&shown, name), 2, "it is shown");
    let restore = drawn_last_at(&shown, "Restore saves").expect("its button");
    assert!(tab_to(&mut ui, &mut st, restore));
    let shown = press_key(&mut ui, &mut st, egui::Key::Enter);
    assert!(drawn_at(&shown, "Restore saves?").is_some(), "it asks");
}

/// A key pressed, and what is drawn after it.
fn press_key(ui: &mut DesktopUi, st: &mut AppState, key: egui::Key) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    let key = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    frame_with(ui, st, vec![key]);
    frame_with(ui, st, vec![]);
    frame_with(ui, st, vec![])
}

/// Tab until what is drawn at `at` has the focus: whether it can be reached.
fn tab_to(ui: &mut DesktopUi, st: &mut AppState, at: egui::Rect) -> bool {
    (0..100).any(|_| {
        press_key(ui, st, egui::Key::Tab);
        let focus = st.ctx().memory(|m| m.focused()).and_then(|id| st.ctx().read_response(id));
        focus.is_some_and(|r| r.rect.contains(at.center()))
    })
}

/// "Restore latest" in the right-click menu of a game that isn't shown: it is shown then, with how it went.
#[test]
fn restore_latest_on_a_row_shows_how_it_went() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let games = [(1, "Made-up Quest"), (2, "Pretend Hills")];
    st.library = Library::new(games.map(|(id, name)| fake_game(id, name, Source::Desktop)).to_vec());
    saves_on_offline(&mut st, dir.path().join("backups"));
    for (id, name) in games {
        let saves = st.paths.home.join(".local/share").join(name);
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"first").unwrap();
        st.add_own_save_folder(id, saves.clone());
        st.back_up_saves(&[id]);
        saves_settle(&mut st);
        std::fs::write(saves.join("slot.sav"), b"second").unwrap();
    }
    let mut ui = DesktopUi::new();
    ui.push(Action::BackupsPage);
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
        saves_settle(&mut st);
    }
    for (_, name) in games {
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let row = drawn_at(&shown, name).expect("its row").center();
        assert!(drawn_at(&shown, "Restore latest").is_none(), "in its right-click menu");
        let press = |pressed| egui::Event::PointerButton {
            pos: row,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(row)]);
        frame_with(&mut ui, &mut st, vec![press(true)]);
        frame_with(&mut ui, &mut st, vec![press(false)]);
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let button = drawn_at(&shown, "Restore latest").expect("the menu");
        click_at(&mut ui, &mut st, button);
        saves_settle(&mut st);
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let yes = drawn_last_at(&shown, "Restore").expect("the question's Restore");
        click_at(&mut ui, &mut st, yes);
        saves_settle(&mut st);
        st.toasts.clear();
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let said = shown.iter().filter(|(_, g)| g.text().starts_with(&format!("Saves restored for {name}."))).count();
        assert_eq!(said, 1, "{name}");
    }
}

/// Games with a made-up backup each on the Save backups page: `n` that can be restored, one with only a
/// newer Lodestar's, one that isn't in the library.
fn page_of_backups(n: i64) -> (tempfile::TempDir, AppState, DesktopUi) {
    use crate::saves::store::Backup;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut games: Vec<_> = (1..=n).map(|i| fake_game(i, &format!("Quest {i:03}"), Source::Desktop)).collect();
    games.push(fake_game(n + 1, "Newer Quest", Source::Desktop));
    st.library = Library::new(games);
    saves_on_offline(&mut st, dir.path().join("backups"));
    let mut ui = DesktopUi::new();
    ui.push(Action::BackupsPage);
    frame_with(&mut ui, &mut st, vec![]);
    saves_settle(&mut st);
    let backup = |name: &str, source_id: String, newer: bool| Backup {
        path: format!("/made-up/{name}.zip").into(),
        game: crate::saves::archive::GameRef {
            source: Source::Desktop.key().into(),
            source_id,
            name: name.to_string(),
        },
        created: 1_800_000_000,
        clock: 1_800_000_000,
        kind: crate::saves::archive::Kind::Manual,
        size: 1024,
        files: 1,
        saves_bytes: 1024,
        newer,
        list: String::new(),
        settings: false,
        partial: false,
        store_name: String::new(),
        console: String::new(),
        roots: vec![],
        save_roots: vec![],
        by_name: vec![],
        other_pc: false,
        may_go: false,
    };
    let its = |g: &crate::model::Game| vec![backup(&g.name, g.source_id.clone(), g.id > n)];
    let mut all: Vec<_> = st.library.games.iter().map(its).collect();
    all.push(vec![backup("Lost Quest", "lost".into(), false)]);
    st.saves.totals =
        Some(crate::saves::worker::Totals { backups: all.len(), games: all.len(), all, ..Default::default() });
    st.name_backups();
    (dir, st, ui)
}

/// "Tick all" ticks the games the search shows that can be restored, and leaves the rest as they are. It
/// asks and restores nothing, and changes no settings.
#[test]
fn tick_all_ticks_the_shown_games_that_can_be_restored() {
    let (_dir, mut st, mut ui) = page_of_backups(12);
    let settings = toml::to_string(&st.config).unwrap();
    let press = |ui: &mut DesktopUi, st: &mut AppState, what: &str| {
        let shown = frame_with(ui, st, vec![]);
        let at = drawn_at(&shown, what).unwrap_or_else(|| panic!("{what}"));
        (at, click_at(ui, st, at))
    };
    let counts = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], n: usize| {
        drawn_at(shown, &format!("Restore latest for these ({n})")).is_some()
    };
    let search = |ui: &mut DesktopUi, st: &mut AppState, text: &str| {
        let shown = frame_with(ui, st, vec![]);
        let field = drawn_at(&shown, "Search games with backups").expect("the search");
        click_at(ui, st, field);
        frame_with(ui, st, vec![egui::Event::Text(text.into())]);
    };
    // Quest 010, 011 and 012.
    search(&mut ui, &mut st, "quest 01");
    let (at, shown) = press(&mut ui, &mut st, "Tick all");
    assert!(counts(&shown, 3));
    // Its place is still its own: a second click ticks nothing more and asks nothing.
    assert_eq!(drawn_at(&shown, "Tick all"), Some(at));
    let shown = click_at(&mut ui, &mut st, at);
    assert!(counts(&shown, 3) && drawn_at(&shown, "Restore the latest saves of 3 games?").is_none());
    // Without the search: those too, not the newer Lodestar's nor the one not in the library.
    let shown = click_at(&mut ui, &mut st, drawn_at(&shown, "quest 01").expect("the search"));
    assert!(counts(&shown, 3));
    frame_with(&mut ui, &mut st, vec![key_with(egui::Key::A, Modifiers::COMMAND)]);
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Backspace)]);
    let (_, shown) = press(&mut ui, &mut st, "Tick all");
    assert!(counts(&shown, 12) && drawn_at(&shown, "9 of them not shown by this search").is_none());
    // Ticked games the search hides are still counted: said.
    search(&mut ui, &mut st, "quest 01");
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(counts(&shown, 12) && drawn_at(&shown, "9 of them not shown by this search").is_some());
    assert!(st.saves.progress.is_none() && st.saves.restoring.is_none() && st.saves.batch.is_none());
    assert_eq!(toml::to_string(&st.config).unwrap(), settings);
    let (_, shown) = press(&mut ui, &mut st, "Untick all");
    assert!(drawn_at(&shown, "Untick all").is_none() && drawn_at(&shown, "Tick all").is_some());
}

/// The question about hundreds of games still fits the window: it names the first ones, and its buttons
/// are there however much there is to say.
#[test]
fn the_question_about_many_games_fits_the_window() {
    let (_dir, mut st, mut ui) = page_of_backups(300);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let shown = click_at(&mut ui, &mut st, drawn_at(&shown, "Tick all").unwrap());
    click_at(&mut ui, &mut st, drawn_at(&shown, "Restore latest for these (300)").unwrap());
    for many_folders in [false, true] {
        if many_folders {
            st.pretend_offers(std::path::Path::new("/made-up/Odd Place"));
        }
        for _ in 0..3 {
            frame_with(&mut ui, &mut st, vec![]);
        }
        let shown = frame_with(&mut ui, &mut st, vec![]);
        assert!(drawn_at(&shown, "Restore the latest saves of 300 games?").is_some());
        assert!(shown.iter().any(|(_, g)| g.text().contains(" and 288 more: each game's newest backup goes back")));
        for button in ["Restore", "Cancel"] {
            let at = drawn_last_at(&shown, button).expect(button);
            assert!(at.top() > 0.0 && at.bottom() < 900.0, "{button}: {at:?}");
        }
    }
    // The pad goes through all of it: every paragraph comes by.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..320 {
        ui.take_pad(&[crate::input::Nav::Down]);
        for _ in 0..3 {
            let shown = frame_with(&mut ui, &mut st, vec![]);
            let head = drawn_at(&shown, "Restore the latest saves of 300 games?").unwrap();
            let foot = drawn_last_at(&shown, "Restore").unwrap();
            let named = shown.iter().filter(|(r, g)| {
                g.text().contains("Odd Place") && r.top() >= head.bottom() && r.bottom() <= foot.top()
            });
            seen.extend(named.map(|(_, g)| g.text().to_string()));
        }
    }
    assert_eq!(seen.len(), 300);
}

/// The rows of the Save backups page are apart, whether a game can be ticked or not.
#[test]
fn the_rows_of_the_backups_page_do_not_overlap() {
    let (_dir, mut st, mut ui) = page_of_backups(4);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    // (The game shown on the right has its name there too.)
    let rows: Vec<f32> = shown.iter().filter(|(_, g)| g.text().contains("Quest")).map(|(r, _)| r.top()).collect();
    let mut rows: Vec<f32> = rows.into_iter().filter(|y| *y > 190.0).collect();
    rows.sort_by(f32::total_cmp);
    assert!(rows.len() >= 5, "{rows:?}");
    assert!(rows.windows(2).all(|w| w[1] - w[0] >= 56.0), "{rows:?}");
}

/// How hundreds of games went leaves the list of games in sight: those not restored come first, and the
/// ones that wait share a line.
#[test]
fn how_many_games_went_leaves_the_list_in_sight() {
    use crate::saves_app::{Batch, Went};
    let (_dir, mut st, mut ui) = page_of_backups(3);
    let restored = || Went::Restored { notes: String::new(), told: String::new(), settings: false };
    let mut done: Vec<_> = (0..200).map(|i| (i, format!("Done {i}"), restored())).collect();
    done.extend((200..400).map(|i| (i, format!("A game to start {i}"), Went::StartFirst("no prefix".into()))));
    done.push((900, "Failed".into(), Went::Not("made up".into())));
    let queue = (0..200).map(|i| (i, format!("Later {i}"), "/made-up/x.zip".into())).collect();
    st.saves.batch = Some(Batch { done, queue, ..Default::default() });
    let shown = (0..3).map(|_| frame_with(&mut ui, &mut st, vec![])).last().unwrap();
    assert!(drawn_at(&shown, "Restoring Later 0… · 199 more waiting").is_some());
    let failed = drawn_at(&shown, "Failed: not restored (made up).").expect("in sight");
    let start = shown.iter().find(|(_, g)| g.text().starts_with("Start these games once")).expect("after it");
    assert!(failed.top() < start.0.top());
    assert!(drawn_at(&shown, "Quest 003").expect("the list").bottom() < 900.0);
}

/// Backups of an instance that isn't in the library: "Restore to a game…", the game, the question that
/// names both, and "Not this game's" for a wrong pick.
#[test]
fn backups_of_a_game_not_in_the_library_go_to_the_one_picked() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    saves_on_offline(&mut st, dir.path().join("backups"));
    let instance = |st: &AppState, id: i64, name: &str| {
        let at = st.paths.home.join("instances").join(name);
        std::fs::create_dir_all(at.join("minecraft")).unwrap();
        std::fs::write(at.join("instance.cfg"), "[General]").unwrap();
        let mut g = fake_game(id, name, Source::Minecraft);
        g.install_dir = Some(at.clone());
        (g, at.join("minecraft/saves/Castle/level.dat"))
    };
    let (old, was) = instance(&st, 1, "Old Pack");
    std::fs::create_dir_all(was.parent().unwrap()).unwrap();
    std::fs::write(&was, b"the castle").unwrap();
    st.library = Library::new(vec![old]);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    std::fs::remove_dir_all(st.paths.home.join("instances/Old Pack")).unwrap();
    let (new, level) = instance(&st, 2, "New Pack");
    st.library = Library::new(vec![fake_game(3, "Another Game", Source::Desktop), new]);

    let mut ui = DesktopUi::new();
    ui.push(Action::BackupsPage);
    let look = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        frame_with(ui, st, vec![])
    };
    let row = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], start: &str| {
        shown.iter().rev().find(|(_, g)| g.text().starts_with(start)).map(|(r, _)| *r)
    };
    let shown = look(&mut ui, &mut st);
    click_at(&mut ui, &mut st, drawn_at(&shown, "Restore to a game…").expect("the button"));
    let shown = look(&mut ui, &mut st);
    let (mine, other) = (row(&shown, "New Pack  ·").unwrap(), row(&shown, "Another Game  ·").unwrap());
    assert!(mine.top() < other.top(), "the launcher's own instances first");
    click_at(&mut ui, &mut st, mine);
    let shown = look(&mut ui, &mut st);
    let asked = shown.iter().any(|(_, g)| g.text().starts_with("This backup is of Old Pack, not of New Pack."));
    assert!(asked && !level.exists(), "asked first");
    click_at(&mut ui, &mut st, drawn_last_at(&shown, "Restore").expect("the question's Restore"));
    let shown = look(&mut ui, &mut st);
    assert_eq!(std::fs::read(&level).unwrap(), b"the castle");
    assert!(drawn_at(&shown, "The backups of Old Pack are listed here too.").is_some());
    click_at(&mut ui, &mut st, drawn_at(&shown, "Not this game's").expect("the way back"));
    let shown = look(&mut ui, &mut st);
    assert!(drawn_at(&shown, "Restore to a game…").is_some() || drawn_at(&shown, "Old Pack").is_some());
    assert!(st.given_to(2).is_empty() && level.exists());
}

/// A game of this name is in the library, but another has the Lutris number its backups were made under (a
/// second computer): the page asks whose they are, and doesn't say the game isn't there.
#[test]
fn backups_under_another_games_number_are_asked_about_on_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    saves_on_offline(&mut st, dir.path().join("backups"));
    let game = |id: i64, name: &str, number: &str| {
        let mut g = fake_game(id, name, Source::Lutris);
        g.source_id = number.into();
        g
    };
    let saves = st.paths.home.join(".local/share/quest");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    st.library = Library::new(vec![game(1, "Made-up Quest", "12")]);
    st.add_own_save_folder(1, saves);
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    st.library = Library::new(vec![game(2, "Another Quest", "12"), game(3, "Made-up Quest", "30")]);
    let mut ui = DesktopUi::new();
    ui.push(Action::BackupsPage);
    let look = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..4 {
            frame_with(ui, st, vec![]);
            saves_settle(st);
        }
        frame_with(ui, st, vec![])
    };
    let says = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], what: &str| {
        shown.iter().any(|(_, g)| g.text().to_lowercase().contains(&what.to_lowercase()))
    };
    let shown = look(&mut ui, &mut st);
    assert!(says(&shown, "made under the number Another Quest has in Lutris now"));
    assert!(!says(&shown, "in your library"), "both games are");
    assert!(drawn_at(&shown, "They're Another Quest's").is_some());
    click_at(&mut ui, &mut st, drawn_at(&shown, "Another game").expect("the other answer"));
    let shown = look(&mut ui, &mut st);
    assert_eq!(st.backed_up_games().iter().map(|e| e.id).collect::<Vec<_>>(), [Some(3)]);
    assert!(drawn_at(&shown, "Restore saves").is_some() && !says(&shown, "in Lutris now"));
}

/// With its save folders left out, the question before a restore doesn't say there are no saves here.
#[test]
fn the_restore_question_knows_of_saves_in_left_out_folders() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot.sav"), b"first").unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    // (Found by the list: a folder the player added is never left out.)
    let list = serde_json::json!({"games": [{"name": "Made-up Quest", "files": [{"path": "<xdgData>/madeup"}]}]});
    let at = st.paths.cache_dir.join("save-backups/manifest.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, list.to_string()).unwrap();
    st.back_up_saves(&[1]);
    saves_settle(&mut st);
    st.leave_out_save_folder(1, saves.clone());
    let mut ui = DesktopUi::new();
    for there in [true, false] {
        if !there {
            std::fs::remove_dir_all(&saves).unwrap();
        }
        ui.push(Action::RestoreSaves(1));
        for _ in 0..4 {
            frame_with(&mut ui, &mut st, vec![]);
            saves_settle(&mut st);
        }
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let text = shown.iter().map(|(_, g)| g.text()).find(|t| t.starts_with("Restore the backup from")).unwrap();
        assert_eq!(text.contains("There are no saves of it"), !there, "{text}");
        click_at(&mut ui, &mut st, drawn_last_at(&shown, "Cancel").unwrap());
        ui.dlg.saves = None;
        st.close_saves_view();
    }
}

/// A game's Save backups dialog says which of its backups have only its settings.
#[test]
fn the_dialog_says_which_backups_are_settings_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Made-up Quest", Source::Desktop)]);
    let saves = st.paths.home.join(".local/share/madeup");
    std::fs::create_dir_all(&saves).unwrap();
    saves_on_offline(&mut st, dir.path().join("backups"));
    let list = serde_json::json!({"games": [{"name": "Made-up Quest", "files": [{"path": "<xdgData>/madeup"}]}]});
    std::fs::write(st.paths.cache_dir.join("save-backups/manifest.json"), list.to_string()).unwrap();
    for name in ["UserSettings.ini", "slot.sav"] {
        std::fs::write(saves.join(name), name).unwrap();
        st.back_up_saves(&[1]);
        saves_settle(&mut st);
    }
    let mut ui = DesktopUi::new();
    ui.dlg.saves = super::saves_ui::SavesDlg::open(&mut st, 1);
    let mut shown = vec![];
    for _ in 0..4 {
        saves_settle(&mut st);
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    let rows: Vec<&str> = shown.iter().map(|(_, g)| g.text()).filter(|t| t.contains("· Backed up by you")).collect();
    let said: Vec<bool> = rows.iter().map(|t| t.ends_with(" · only its settings")).collect();
    assert_eq!(said, [false, true], "the newest first: {rows:?}");
}

/// The top bar's texts in a 1400 px window after a few frames.
fn top_bar_texts(ui: &mut DesktopUi, st: &mut AppState) -> Vec<String> {
    let mut shown = vec![];
    for _ in 0..4 {
        shown = frame_with(ui, st, vec![]);
    }
    shown.into_iter().filter(|(r, _)| r.center().y < 40.0).map(|(_, g)| g.text().to_owned()).collect()
}

/// By default every control is on the top bar; one taken off in Settings → Appearance → Top
/// bar is no longer drawn there.
#[test]
fn a_control_taken_off_the_top_bar_is_not_drawn() {
    use crate::config::TopBarItem;
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    let all = top_bar_texts(&mut ui, &mut st);
    for t in ["Grid", "Sort: Name", "Group: None", "Show: All", "Search library  (Ctrl+F)"] {
        assert!(all.iter().any(|s| s == t), "{t} by default: {all:?}");
    }
    for item in [TopBarItem::Views, TopBarItem::Sort, TopBarItem::Group, TopBarItem::Show, TopBarItem::Search] {
        st.config.desktop.topbar.set(item, false);
    }
    let fewer = top_bar_texts(&mut ui, &mut st);
    for t in ["Grid", "Sort: Name", "Group: None", "Show: All", "Search library  (Ctrl+F)"] {
        assert!(!fewer.iter().any(|s| s == t), "{t} taken off: {fewer:?}");
    }
    // Ctrl+F still opens the search box, which stays while a search is on.
    ui.focus_search = true;
    frame_with(&mut ui, &mut st, vec![]);
    frame_with(&mut ui, &mut st, vec![egui::Event::Text("al".into())]);
    assert_eq!(ui.filter.search, "al");
    let searching = top_bar_texts(&mut ui, &mut st);
    assert!(searching.iter().any(|s| s == "al"), "{searching:?}");
}

/// The library with a gamer card on, its level in the top bar when `chip`.
fn card_lib(chip: bool) -> AppState {
    let mut st = sort_lib();
    st.config.gamer_card.show = true;
    st.config.gamer_card.bar_chip = chip;
    let records = crate::ui::gamer_card::fake_records(&st.library.games);
    st.achievements.set_fake_card(records, 1);
    st
}

/// The top bar's texts in a window `width` wide, and where the gamer card's level is.
fn bar_at(st: &mut AppState, width: f32) -> (Vec<String>, Option<egui::Pos2>) {
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.targets.on = true;
    let mut shown = vec![];
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, st));
        out.textures_delta.clear();
        shown = texts(&out.shapes);
    }
    let bar = shown.into_iter().filter(|(r, _)| r.center().y < 40.0).map(|(_, g)| g.text().to_owned()).collect();
    (bar, ui.targets.centre(targets::Target::Feature("gamer_card")))
}

/// The gamer card's level is off until asked for, is never what pushes another control off the
/// bar, gets shorter before it goes, and stays put when the view changes.
#[test]
fn the_level_in_the_top_bar_gives_way_first_and_stays_put() {
    use crate::config::DesktopView;
    let (mut off, mut on) = (card_lib(false), card_lib(true));
    let level = crate::ui::gamer_card::card(&on).unwrap().level.level;
    let (full, short) = (format!("Level {level}"), level.to_string());
    let mut seen = vec![];
    for width in (620..=2060).step_by(40) {
        let mut places = vec![];
        for view in [DesktopView::Details, DesktopView::Grid, DesktopView::List] {
            (off.config.desktop.view, on.config.desktop.view) = (view, view);
            let (without, none) = bar_at(&mut off, width as f32);
            let (with, at) = bar_at(&mut on, width as f32);
            assert_eq!(none, None, "off by default");
            for t in &without {
                assert!(with.contains(t), "{t} stays on a {width} px bar in {view:?}: {with:?}");
            }
            let form = if with.contains(&full) { 2 } else { usize::from(with.contains(&short)) };
            assert_eq!(form > 0, at.is_some(), "{width} px, {view:?}: {with:?}");
            places.push((form, at));
        }
        assert!(places.iter().all(|p| *p == places[0]), "the same in every view at {width} px: {places:?}");
        seen.push(places[0].0);
    }
    assert!(seen.contains(&0) && seen.last() == Some(&2), "{seen:?}");
}

/// Widening the window never takes the level away again; it is the number alone before it goes.
#[test]
fn the_level_in_the_top_bar_stays_as_the_window_grows() {
    let mut st = card_lib(true);
    let level = crate::ui::gamer_card::card(&st).unwrap().level.level.to_string();
    let seen: Vec<(i32, bool, bool)> = (900..=2060)
        .step_by(10)
        .map(|w| {
            let (bar, at) = bar_at(&mut st, w as f32);
            (w, at.is_some(), bar.contains(&level))
        })
        .collect();
    let first = seen.iter().position(|s| s.1).expect("shown in a wide window");
    assert!(first > 0 && seen[first].2, "the number alone first: {:?}", seen[first]);
    assert!(seen[first..].iter().all(|s| s.1), "gone again: {:?}", seen[first..].iter().find(|s| !s.1));
}

/// Showing the level never starts the card: before it was opened the bar only names it, and a
/// click opens it. Switched off, the card takes the level with it.
#[test]
fn the_top_bar_never_starts_the_gamer_card() {
    let mut st = sort_lib();
    st.config.gamer_card.show = true;
    st.config.gamer_card.bar_chip = true;
    let (bar, at) = bar_at(&mut st, 1600.0);
    assert!(bar.iter().any(|t| t == "Gamer card"), "{bar:?}");
    assert!(!st.achievements.card_started() && !st.config.gamer_card.started);
    let mut ui = DesktopUi::new();
    ui.targets.on = true;
    top_bar_texts(&mut ui, &mut st);
    let at = ui.targets.centre(targets::Target::Feature("gamer_card")).or(at).unwrap();
    click_at(&mut ui, &mut st, egui::Rect::from_center_size(at, egui::Vec2::ZERO));
    assert!(ui.card.is_some() && st.config.gamer_card.started, "the click opens it");
    st.config.gamer_card.show = false;
    assert_eq!(bar_at(&mut st, 1600.0).1, None);
}

/// A right-click on the top bar, on an empty part or on a control, offers "Customise top
/// bar…", which opens Settings → Appearance at the Top bar block.
#[test]
fn a_right_click_on_the_top_bar_opens_its_settings() {
    // Between the view buttons and the search box; on the ☰ menu button.
    for at in [egui::pos2(420.0, 18.0), egui::pos2(20.0, 18.0)] {
        let mut st = sort_lib();
        let mut ui = DesktopUi::new();
        top_bar_texts(&mut ui, &mut st);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(at)]);
        frame_with(&mut ui, &mut st, vec![press(true)]);
        frame_with(&mut ui, &mut st, vec![press(false)]);
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let item = drawn_at(&shown, "Customise top bar…").unwrap_or_else(|| panic!("menu at {at:?}"));
        assert!(ui.dlg.settings.is_none());
        click_at(&mut ui, &mut st, item);
        let d = ui.dlg.settings.as_ref().expect("Settings opened");
        assert_eq!(d.tab, settings::Tab::Appearance);
    }
}

/// "Playing on launch: Settings → General…" opens While playing even when it was folded,
/// for this visit only.
#[test]
fn the_playing_on_launch_link_opens_its_section() {
    let mut st = sort_lib();
    st.config.desktop.own_windows = false;
    st.config.desktop.set_section_open("general.playing", true, false);
    let mut ui = DesktopUi::new();
    ui.push(Action::SettingsAt(settings::Tab::General, "general.playing"));
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Set completion status to Playing when launching").is_some());
    assert_eq!(st.config.desktop.settings_open.get("general.playing"), Some(&false), "still folded next time");
}

/// A top bar arranged in three parts: `left` after ☰, `middle` centred, `right` at the edge.
fn arranged(
    st: &mut AppState,
    left: &[crate::config::TopBarItem],
    middle: &[crate::config::TopBarItem],
    right: &[crate::config::TopBarItem],
) {
    let lanes = crate::config::Lanes { left: left.to_vec(), middle: middle.to_vec(), right: right.to_vec() };
    st.config.desktop.topbar.set_lanes(&lanes);
}

/// The top bar in a window `width` wide after a few frames: its texts and the drawing's targets.
fn bar_ui(st: &mut AppState, width: f32) -> (Vec<String>, DesktopUi) {
    let ctx = st.ctx().clone();
    let mut ui = DesktopUi::new();
    ui.targets.on = true;
    let mut shown = vec![];
    for _ in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |eui| ui.show(eui, st));
        out.textures_delta.clear();
        shown = texts(&out.shapes);
    }
    let bar = shown.into_iter().filter(|(r, _)| r.center().y < 40.0).map(|(_, g)| g.text().to_owned()).collect();
    (bar, ui)
}

/// An arranged bar draws each part where it belongs: the middle search exactly in the window's
/// centre, the left part after ☰ and the right part at the edge, in the order given.
#[test]
fn an_arranged_bar_keeps_its_parts() {
    use crate::config::TopBarItem as I;
    use targets::Target::Feature as F;
    let mut st = sort_lib();
    arranged(&mut st, &[I::Views], &[I::Search], &[I::Sort, I::Reverse, I::Details]);
    let (bar, ui) = bar_ui(&mut st, 1480.0);
    let at = |name| ui.targets.centre(F(name)).unwrap_or_else(|| panic!("{name} on the bar: {bar:?}"));
    assert!((at("search").x - 740.0).abs() < 1.0, "centred: {:?}", at("search"));
    assert!(at("views").x < at("search").x && at("search").x < at("sort").x);
    assert!(at("sort").x < at("reverse").x && at("reverse").x < at("panel_toggle").x);
    for gone in ["group", "show", "random", "explorer_toggle"] {
        assert_eq!(ui.targets.centre(F(gone)), None, "{gone} is off the bar");
    }
    assert!(at("more").x > at("search").x && at("more").x < at("sort").x, "More holds them, before Sort");
    assert!(!bar.iter().any(|t| t.starts_with("Group:") || t.starts_with("Show:")), "{bar:?}");
}

/// The top bar's controls as the last frame drew them, by name (the view buttons as one).
fn bar_rects(ui: &DesktopUi) -> Vec<(&'static str, egui::Rect)> {
    ui.targets
        .last
        .iter()
        .filter_map(|(t, r)| match t {
            targets::Target::Feature(n) if r.center().y < 40.0 => Some((*n, *r)),
            _ => None,
        })
        .collect()
}

/// On a bar too narrow for everything, the middle search narrows, then joins the right part,
/// then the extras go into More, so that no two controls are drawn over each other, at any
/// width, narrowing or widening, wherever the search, the level and the chips are, on today's
/// bar too; a bar that stays the same width stays as it is; and a wider window brings it all
/// back.
#[test]
fn an_arranged_bar_gives_way_without_overlapping() {
    use crate::config::{GroupBy, QuickPreset, TopBarItem as I};
    use targets::Target::Feature as F;
    let all_right = [I::Show, I::Random, I::Group, I::Sort, I::Reverse, I::Sidebar, I::Details];
    type Layout<'a> = (&'a str, &'a [I], &'a [I], &'a [I]);
    let layouts: [Layout; 7] = [
        ("full", &[I::Name, I::Views, I::CoverSize], &[I::Search], &all_right),
        ("search left", &[I::Views, I::Search], &[], &[I::Show, I::Group, I::Sort, I::Details]),
        ("search in the right part", &[I::Views], &[], &[I::Sort, I::Search, I::Details]),
        ("level right", &[I::Views], &[I::Search], &[I::Card, I::Sort, I::Reverse, I::Details]),
        ("level in the middle", &[I::Views, I::CoverSize], &[I::Card, I::Search], &[I::Sort, I::Details]),
        ("chips", &[I::Views], &[I::Search], &[I::Random, I::Reverse, I::Details]),
        ("today's with chips", &[], &[], &[]),
    ];
    for (what, left, middle, right) in layouts {
        let mut st = card_lib(true);
        if what.contains("chips") {
            st.config.desktop.topbar.set(I::Show, false);
            st.config.desktop.topbar.set(I::Group, false);
            st.config.desktop.preset = QuickPreset::Installed;
            st.config.desktop.group_by = GroupBy::Source;
        }
        if what != "today's with chips" {
            arranged(&mut st, left, middle, right);
        }
        let narrowing = (640..=1600).rev().step_by(40);
        for width in narrowing.chain((640..=1600).step_by(40)) {
            let w = width as f32;
            let (_, ui) = bar_ui(&mut st, w);
            let rects = bar_rects(&ui);
            for (n, (a, ra)) in rects.iter().enumerate() {
                assert!(ra.left() >= -0.5 && ra.right() <= w + 0.5, "{what}: {a} off the bar at {width} px: {rects:?}");
                for (b, rb) in &rects[n + 1..] {
                    assert!(
                        !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                        "{what}: {a} and {b} drawn over each other at {width} px: {rects:?}"
                    );
                }
            }
            if !what.starts_with("today") {
                assert!(ui.targets.centre(F("search")).is_some(), "{what}: the search stays at {width} px");
            }
            // Drawn again at the same width: nothing moves.
            let (_, again) = bar_ui(&mut st, w);
            assert_eq!(bar_rects(&again), rects, "{what}: the bar changed by itself at {width} px");
        }
    }
    let mut st = sort_lib();
    arranged(&mut st, &[I::Name, I::Views, I::CoverSize], &[I::Search], &all_right);
    for width in [640.0, 1000.0, 1900.0] {
        bar_ui(&mut st, width);
    }
    let (_, ui) = bar_ui(&mut st, 1900.0);
    assert!((ui.targets.centre(F("search")).unwrap().x - 950.0).abs() < 1.0, "back in the middle");
    assert!(ui.targets.centre(F("group")).is_some(), "back on the bar");
}

/// A search outside the middle takes what the rest of the bar leaves it, up to its widest, and
/// on a short bar is a button.
#[test]
fn a_search_beside_other_controls_takes_the_room_they_leave() {
    use crate::config::TopBarItem as I;
    use targets::Target::Feature as F;
    let mut st = sort_lib();
    arranged(&mut st, &[I::Views, I::Search], &[], &[I::Sort, I::Details]);
    let (_, ui) = bar_ui(&mut st, 1480.0);
    let search = ui.targets.last.iter().find(|(t, _)| *t == F("search")).unwrap().1;
    assert!((search.width() - 292.0).abs() < 1.0, "its widest, 280 px and its frame: {search:?}");
    let (_, ui) = bar_ui(&mut st, 640.0);
    let search = ui.targets.last.iter().find(|(t, _)| *t == F("search")).unwrap().1;
    let more = ui.targets.last.iter().find(|(t, _)| *t == F("more")).unwrap().1;
    assert!(search.width() > 100.0 && search.width() < 280.0, "narrower: {search:?}");
    assert!(search.right() + 6.0 <= more.left() + 0.5, "clear of the right part: {search:?} {more:?}");
    let (_, ui) = bar_ui(&mut st, 420.0);
    let search = ui.targets.last.iter().find(|(t, _)| *t == F("search")).unwrap().1;
    assert!(search.width() < 100.0, "a button on a short bar: {search:?}");
}

/// A filter or grouping that is on while its control is off the bar shows as a chip by the
/// search; its ✕ switches it off. Sort never has one.
#[test]
fn a_filter_off_the_bar_shows_as_a_chip_by_the_search() {
    use crate::config::{GroupBy, QuickPreset, TopBarItem as I};
    use targets::Target::Feature as F;
    for customised in [false, true] {
        let mut st = sort_lib();
        for item in [I::Show, I::Group, I::Sort] {
            st.config.desktop.topbar.set(item, false);
        }
        if customised {
            arranged(&mut st, &[I::Views], &[I::Search], &[I::Reverse, I::Details]);
        }
        let (bar, _) = bar_ui(&mut st, 1480.0);
        assert!(!bar.iter().any(|t| t == "Installed" || t.starts_with("Grouped by")), "nothing on, no chip: {bar:?}");
        st.config.desktop.preset = QuickPreset::Installed;
        st.config.desktop.group_by = GroupBy::Source;
        let mut ui = DesktopUi::new();
        ui.targets.on = true;
        let bar = top_bar_texts(&mut ui, &mut st);
        assert!(bar.iter().any(|t| t == "Installed"), "{bar:?}");
        assert!(bar.iter().any(|t| t == "Grouped by Source"), "{bar:?}");
        let search = ui.targets.centre(F("search")).unwrap();
        let chip = ui.targets.centre(F("chip:show")).unwrap();
        if customised {
            assert!((search.x - 700.0).abs() < 1.0, "the chips leave the search in the centre: {search:?}");
        }
        assert!(chip.x > search.x && chip.x - search.x < 300.0, "by the search: {search:?} {chip:?}");
        // Its ✕, at its right end.
        let x = ui.targets.centre(F("chip:show")).unwrap();
        let shown = frame_with(&mut ui, &mut st, vec![]);
        let label = drawn_at(&shown, "Installed").unwrap();
        let close = egui::Rect::from_center_size(egui::pos2(label.right() + 16.0, x.y), egui::Vec2::ZERO);
        click_at(&mut ui, &mut st, close);
        assert_eq!(st.config.desktop.preset, QuickPreset::All, "✕ switches it off (customised: {customised})");
        assert_eq!(st.config.desktop.group_by, GroupBy::Source, "the other stays");
    }
}

/// With the More button switched off, the controls taken off the bar are still in the bar's
/// right-click menu and in ☰ → Top bar, with "Show the More button again".
#[test]
fn controls_off_the_bar_stay_in_reach_without_the_more_button() {
    use crate::config::TopBarItem as I;
    use targets::Target::Feature as F;
    let mut st = sort_lib();
    st.config.desktop.topbar.set(I::Sort, false);
    st.config.desktop.topbar.more = false;
    let (_, mut ui) = bar_ui(&mut st, 1480.0);
    assert_eq!(ui.targets.centre(F("more")), None, "switched off");
    let at = egui::pos2(420.0, 18.0);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(at)]);
    frame_with(&mut ui, &mut st, vec![press(true)]);
    frame_with(&mut ui, &mut st, vec![press(false)]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Sort: Name").is_some(), "{:?}", shown.iter().map(|(_, g)| g.text()).collect::<Vec<_>>());
    let again = drawn_at(&shown, "Show the More button again").expect("offered");
    click_at(&mut ui, &mut st, again);
    assert!(st.config.desktop.topbar.more);
    let (_, ui) = bar_ui(&mut st, 1480.0);
    assert!(ui.targets.centre(F("more")).is_some(), "back");
}

/// ☰ → Top bar lists "Customise top bar…".
#[test]
fn the_app_menu_has_the_top_bar() {
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    let shown = top_bar_texts(&mut ui, &mut st);
    assert!(!shown.is_empty());
    let menu = egui::Rect::from_center_size(egui::pos2(20.0, 18.0), egui::Vec2::ZERO);
    let shown = click_at(&mut ui, &mut st, menu);
    let top = drawn_at(&shown, "Top bar").expect("in the menu");
    frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(top.center())]);
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    let item = drawn_at(&shown, "Customise top bar…").expect("in the submenu");
    click_at(&mut ui, &mut st, item);
    assert_eq!(ui.dlg.settings.as_ref().map(|d| d.tab), Some(settings::Tab::Appearance));
}

/// The input of a 1400 × 900 window at `time` seconds.
fn window_at(time: f64) -> egui::RawInput {
    egui::RawInput { time: Some(time), ..window(1400.0) }
}

/// `LODESTAR_DESKTOP_SCAN=hold` in a scripted run: a scan shows as running in every frame, and
/// each pass's clock is a whole second, so the spinner keeps one step.
#[test]
fn a_held_scan_stays_on_and_its_spinner_keeps_one_step() {
    let mut st = sort_lib();
    st.no_launch = true;
    let mut ui = DesktopUi::new();
    frame_of(&mut ui, &mut st, window_at(100.0));
    ui.debug_scan_hold = true;
    for n in 0..10 {
        let shown = frame_of(&mut ui, &mut st, window_at(100.0 + f64::from(n) * 0.37));
        assert!(drawn_at(&shown, "Scanning library…").is_some(), "frame {n}");
        let time = st.ctx().input(|i| i.time);
        assert_eq!(time, time.floor(), "frame {n}");
    }
    assert!(st.scan.running);
}

/// The scan hold is for scripted runs only: anywhere else it changes nothing.
#[test]
fn a_held_scan_needs_a_scripted_run() {
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    frame_of(&mut ui, &mut st, window_at(100.0));
    ui.debug_scan_hold = true;
    for n in 0..10 {
        let shown = frame_of(&mut ui, &mut st, window_at(100.25 + f64::from(n) * 0.37));
        assert!(drawn_at(&shown, "Scanning library…").is_none(), "frame {n}");
        assert_eq!(st.ctx().input(|i| i.time), 100.25 + f64::from(n) * 0.37);
    }
    assert!(!st.scan.running);
}

/// A key press with these modifiers.
fn key_with(key: egui::Key, modifiers: Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// The library after a few frames, ready for keys.
fn settled_library() -> (DesktopUi, AppState) {
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    (ui, st)
}

#[test]
fn ctrl_q_quits_from_the_library() {
    let (mut ui, mut st) = settled_library();
    frame_with(&mut ui, &mut st, vec![key_with(Key::Q, Modifiers::COMMAND)]);
    assert!(st.quitting());
}

#[test]
fn ctrl_q_quits_with_a_dialog_open() {
    let (mut ui, mut st) = settled_library();
    ui.push(Action::Settings(settings::Tab::General));
    frame_with(&mut ui, &mut st, vec![]);
    assert!(ui.dlg.settings.is_some());
    frame_with(&mut ui, &mut st, vec![key_with(Key::Q, Modifiers::COMMAND)]);
    assert!(st.quitting());
}

#[test]
fn ctrl_q_quits_while_typing_in_the_search() {
    let (mut ui, mut st) = settled_library();
    ui.focus_search = true;
    frame_with(&mut ui, &mut st, vec![]);
    frame_with(&mut ui, &mut st, vec![egui::Event::Text("al".into())]);
    assert_eq!(ui.filter.search, "al");
    frame_with(&mut ui, &mut st, vec![key_with(Key::Q, Modifiers::COMMAND)]);
    assert!(st.quitting());
}

#[test]
fn ctrl_q_quits_with_the_app_menu_open() {
    let (mut ui, mut st) = settled_library();
    ui.open_add_menu = true;
    frame_with(&mut ui, &mut st, vec![]);
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Manually…").is_some(), "the menu is open");
    frame_with(&mut ui, &mut st, vec![key_with(Key::Q, Modifiers::COMMAND)]);
    assert!(st.quitting());
}

#[test]
fn insert_opens_the_add_game_menu() {
    let (mut ui, mut st) = settled_library();
    let shown = frame_with(&mut ui, &mut st, vec![key_with(Key::Insert, Modifiers::NONE)]);
    assert!(drawn_at(&shown, "Manually…").is_none());
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Manually…").is_some(), "Add game ▸ is open");
}

#[test]
fn insert_waits_while_typing() {
    let (mut ui, mut st) = settled_library();
    ui.focus_search = true;
    frame_with(&mut ui, &mut st, vec![]);
    frame_with(&mut ui, &mut st, vec![egui::Event::Text("a".into())]);
    frame_with(&mut ui, &mut st, vec![key_with(Key::Insert, Modifiers::NONE)]);
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(drawn_at(&shown, "Manually…").is_none());
    assert_eq!(ui.filter.search, "a");
}

#[test]
fn ctrl_f_puts_the_keys_in_the_search() {
    let (mut ui, mut st) = settled_library();
    frame_with(&mut ui, &mut st, vec![key_with(Key::F, Modifiers::COMMAND)]);
    frame_with(&mut ui, &mut st, vec![egui::Event::Text("ab".into())]);
    assert_eq!(ui.filter.search, "ab");
}

#[test]
fn ctrl_f_waits_while_a_dialog_has_the_keyboard() {
    let (mut ui, mut st) = settled_library();
    ui.push(Action::Settings(settings::Tab::General));
    frame_with(&mut ui, &mut st, vec![]);
    frame_with(&mut ui, &mut st, vec![key_with(Key::F, Modifiers::COMMAND)]);
    frame_with(&mut ui, &mut st, vec![egui::Event::Text("ab".into())]);
    assert!(ui.dlg.settings.is_some());
    assert_eq!(ui.filter.search, "");
    assert!(!ui.focus_search);
}

/// 40 games ("Game 1" … "Game 40") in `view`, with `inset` left at the top of the games, after
/// a few frames.
fn inset_library(dir: &std::path::Path, view: crate::config::DesktopView, inset: f32) -> (DesktopUi, AppState) {
    let mut st = AppState::for_test(dir);
    st.library = Library::new((1..=40).map(|i| fake_game(i, &format!("Game {i}"), Source::Steam)).collect());
    st.config.desktop.view = view;
    let mut ui = DesktopUi::new();
    ui.sizes.content_top = inset;
    for _ in 0..4 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    (ui, st)
}

/// The leftmost place `text` was drawn (in the games, not the page or the panel beside them).
fn leftmost(shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)], text: &str) -> egui::Rect {
    let found = shown.iter().filter(|(_, g)| g.text() == text).map(|(r, _)| *r);
    found.min_by(|a, b| a.left().total_cmp(&b.left())).unwrap_or_else(|| panic!("{text} is drawn"))
}

/// Press `key` and let the games scroll; the texts of the last frame.
fn press_and_settle(
    ui: &mut DesktopUi,
    st: &mut AppState,
    key: Key,
) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    frame_with(ui, st, vec![key_with(key, Modifiers::NONE)]);
    let mut shown = vec![];
    for _ in 0..4 {
        shown = frame_with(ui, st, vec![]);
    }
    shown
}

/// Where `text` is drawn in `view` without an inset and with a 40 pt one, after `keys`.
fn tops_with_and_without_inset(view: crate::config::DesktopView, keys: &[Key], text: &str) -> (f32, f32) {
    let top = |inset| {
        let dir = tempfile::tempdir().unwrap();
        let (mut ui, mut st) = inset_library(dir.path(), view, inset);
        let mut shown = frame_with(&mut ui, &mut st, vec![]);
        for &k in keys {
            shown = press_and_settle(&mut ui, &mut st, k);
        }
        leftmost(&shown, text).top()
    };
    (top(0.0), top(40.0))
}

#[test]
fn the_grid_starts_below_the_top_inset() {
    use crate::config::DesktopView;
    let (plain, inset) = tops_with_and_without_inset(DesktopView::Grid, &[], "Game 1");
    assert_eq!(inset - plain, 40.0, "the first tile");
    // Home after End scrolls back up to the first game: it is shown clear of the band.
    let (plain, inset) = tops_with_and_without_inset(DesktopView::Grid, &[Key::End, Key::Home], "Game 1");
    assert_eq!(inset - plain, 40.0, "back at the first game");
}

#[test]
fn the_list_header_goes_below_the_top_inset() {
    use crate::config::DesktopView;
    let (plain, inset) = tops_with_and_without_inset(DesktopView::List, &[], "Name");
    assert_eq!(inset - plain, 40.0, "the column header");
    let (plain, inset) = tops_with_and_without_inset(DesktopView::List, &[], "Game 1");
    assert_eq!(inset - plain, 40.0, "the first row, under the header");
}

#[test]
fn the_details_list_starts_below_the_top_inset() {
    use crate::config::DesktopView;
    let (plain, inset) = tops_with_and_without_inset(DesktopView::Details, &[], "Game 1");
    assert_eq!(inset - plain, 40.0, "the first row");
    // Home after End scrolls back up to the first game: it is shown clear of the band.
    let (plain, inset) = tops_with_and_without_inset(DesktopView::Details, &[Key::End, Key::Home], "Game 1");
    assert_eq!(inset - plain, 40.0, "back at the first game");
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, mut st) = inset_library(dir.path(), DesktopView::Details, 40.0);
    let shown = press_and_settle(&mut ui, &mut st, Key::End);
    let last = leftmost(&shown, "Game 40");
    let status = leftmost(&shown, "40 games");
    assert!(last.bottom() <= status.top(), "End keeps the last row in view: {last:?}");
}

#[test]
fn the_game_page_starts_below_the_top_inset() {
    use crate::config::DesktopView;
    let (plain, inset) = tops_with_and_without_inset(DesktopView::Details, &[], "Play");
    assert_eq!(inset - plain, 40.0);
}

#[test]
fn nothing_is_recorded_for_the_keys_unless_a_hook_asks() {
    let mut st = sort_lib();
    st.config.desktop.view = crate::config::DesktopView::Grid;
    let mut ui = DesktopUi::new();
    for _ in 0..4 {
        frame_of(&mut ui, &mut st, window(1480.0));
    }
    assert!(ui.targets.last.is_empty());
}

/// With a screenshot hook on, every item of the default top bar is recorded once.
#[test]
fn the_bar_is_recorded_for_the_keys() {
    use targets::Target;
    let mut st = sort_lib();
    st.config.desktop.view = crate::config::DesktopView::Grid;
    let mut ui = DesktopUi::new();
    frame_of(&mut ui, &mut st, window(1480.0));
    ui.targets.on = true;
    for _ in 0..5 {
        frame_of(&mut ui, &mut st, window(1480.0));
    }
    let features = [
        "menu",
        "name",
        "views",
        "zoom",
        "panel_toggle",
        "explorer_toggle",
        "reverse",
        "sort",
        "group",
        "random",
        "show",
        "search",
    ];
    for name in features {
        let rects: Vec<_> = ui.targets.last.iter().filter(|(t, _)| *t == Target::Feature(name)).collect();
        assert_eq!(rects.len(), 1, "{name}");
        assert!(rects[0].1.width() > 0.0 && rects[0].1.height() > 0.0, "{name}: {:?}", rects[0].1);
    }
    let recorded = ui.targets.last.iter().filter(|(t, _)| matches!(t, Target::Feature(_))).count();
    assert_eq!(recorded, features.len(), "nothing else: {:?}", ui.targets.last);
    for view in ["view:details", "view:grid", "view:list"] {
        assert!(ui.targets.centre(Target::Action(view)).is_some(), "{view}");
    }
}

/// With a screenshot hook on, each game's tile or row is recorded by its place in the shown
/// list, in every view.
#[test]
fn the_games_are_recorded_for_the_keys_in_every_view() {
    use crate::config::DesktopView;
    use targets::Target;
    for view in [DesktopView::Grid, DesktopView::List, DesktopView::Details] {
        let mut st = sort_lib();
        st.config.desktop.view = view;
        let mut ui = DesktopUi::new();
        ui.targets.on = true;
        let mut shown = vec![];
        for _ in 0..5 {
            shown = frame_of(&mut ui, &mut st, window(1480.0));
        }
        let first = ui.targets.last.iter().find(|(t, _)| *t == Target::Item(0));
        let first = first.unwrap_or_else(|| panic!("{view:?}: the first game")).1;
        let name = leftmost(&shown, "Alpha");
        assert!(first.contains_rect(name), "{view:?}: {first:?} holds {name:?}");
    }
}

/// A game only partly shown is recorded as the part that is shown, so that `hover:item:<n>`
/// lands on it: never under the status bar, nor in the band left at the top for a bar.
#[test]
fn a_game_partly_shown_is_recorded_as_its_shown_part() {
    use crate::config::DesktopView;
    use targets::Target;
    for view in [DesktopView::Grid, DesktopView::List, DesktopView::Details] {
        let mut cut = false;
        for (inset, key) in [(0.0, Key::Home), (40.0, Key::End)] {
            let dir = tempfile::tempdir().unwrap();
            let (mut ui, mut st) = inset_library(dir.path(), view, inset);
            ui.targets.on = true;
            let shown = press_and_settle(&mut ui, &mut st, key);
            let games: Vec<egui::Rect> =
                ui.targets.last.iter().filter(|(t, _)| matches!(t, Target::Item(_))).map(|(_, r)| *r).collect();
            let top = ui.sizes.topbar.height + inset;
            let bottom = leftmost(&shown, "40 games").top();
            let full = games.iter().map(|r| r.height()).fold(0.0, f32::max);
            cut |= games.iter().any(|r| r.height() < full);
            for r in &games {
                assert!(r.top() >= top && r.bottom() <= bottom, "{view:?} {inset}: {r:?} not in {top}..{bottom}");
            }
        }
        assert!(cut, "{view:?}: a game is shown in part");
    }
}

/// A scripted run of `keys` (`LODESTAR_DESKTOP_KEYS`) in a 1480 × 900 window, the pointer
/// events they make fed in as the app's input hook does, until they are all sent.
fn run_keys(ui: &mut DesktopUi, st: &mut AppState, keys: &str) {
    // The pointer events wait in one queue for the whole process: one run at a time.
    static ONE_RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _run = ONE_RUN.lock().unwrap_or_else(|e| e.into_inner());
    st.no_launch = true;
    ui.script_keys(keys);
    for _ in 0..40 {
        let events = take_debug_pointer(st.ctx()).unwrap_or_default();
        frame_of(ui, st, egui::RawInput { events, ..window(1480.0) });
    }
    assert!(!ui.debug_keys_pending(), "every key sent");
}

/// `click:action:view:list` clicks the List button where the top bar drew it.
#[test]
fn a_key_clicks_an_action_where_it_was_drawn() {
    let mut st = sort_lib();
    st.config.desktop.view = crate::config::DesktopView::Grid;
    let mut ui = DesktopUi::new();
    run_keys(&mut ui, &mut st, "click:action:view:list");
    assert_eq!(st.config.desktop.view, crate::config::DesktopView::List);
}

/// `ctrl+q` in the keys quits as the keyboard's Ctrl+Q does.
#[test]
fn a_scripted_ctrl_q_quits() {
    let mut st = sort_lib();
    let mut ui = DesktopUi::new();
    run_keys(&mut ui, &mut st, "ctrl+q");
    assert!(st.quitting());
}

/// `LODESTAR_DESKTOP_HOMES` in a scripted run: every feature of the default bar once, at home
/// on the top bar, and the view buttons' actions. The file is written again only when they
/// changed.
#[test]
fn the_homes_file_names_each_feature_once_and_follows_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("homes.json");
    let mut st = sort_lib();
    st.config.desktop.view = crate::config::DesktopView::Grid;
    let mut ui = DesktopUi::new();
    frame_of(&mut ui, &mut st, window(1480.0));
    ui.targets.on = true;
    ui.debug_homes = Some((file.clone(), String::new()));
    frame_of(&mut ui, &mut st, window(1480.0));
    assert!(!file.exists(), "only in a scripted run");
    st.no_launch = true;
    for _ in 0..4 {
        frame_of(&mut ui, &mut st, window(1480.0));
    }
    let read = || -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap() };
    let names = |homes: &serde_json::Value, list: &str| -> Vec<String> {
        let entries = homes[list].as_array().expect("a list");
        for e in entries {
            assert_eq!(e["home"], "topbar", "{e}");
            let r: Vec<f64> = e["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            assert!(r.len() == 4 && r[2] > r[0] && r[3] > r[1], "{e}");
        }
        let mut names: Vec<String> = entries.iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect();
        names.sort();
        names
    };
    let homes = read();
    assert_eq!(
        names(&homes, "features"),
        [
            "explorer_toggle",
            "group",
            "menu",
            "name",
            "panel_toggle",
            "random",
            "reverse",
            "search",
            "show",
            "sort",
            "views",
            "zoom"
        ]
    );
    assert_eq!(names(&homes, "actions"), ["view:details", "view:grid", "view:list"]);
    std::fs::remove_file(&file).unwrap();
    frame_of(&mut ui, &mut st, window(1480.0));
    assert!(!file.exists(), "nothing changed: not written again");
    // The List view has no cover size.
    st.config.desktop.view = crate::config::DesktopView::List;
    frame_of(&mut ui, &mut st, window(1480.0));
    assert!(!names(&read(), "features").contains(&"zoom".to_string()));
}

/// Statistics, the gamer card and Save backups take the games' place one at a time: opening one
/// closes the others, so Esc goes back to the games at once.
#[test]
fn a_page_over_the_games_closes_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.save_backups.enabled = true;
    let mut ui = DesktopUi::new();
    let ctx = egui::Context::default();
    let open = |ui: &DesktopUi| (ui.stats.is_some(), ui.card.is_some(), ui.backups.is_some());
    ui.push(Action::BackupsPage);
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(open(&ui), (false, false, true));
    ui.push(Action::GamerCard);
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(open(&ui), (false, true, false));
    ui.push(Action::BackupsPage);
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(open(&ui), (false, false, true));
    ui.push(Action::Statistics);
    ui.apply_actions(&ctx, &mut st);
    assert_eq!(open(&ui), (true, false, false));
}

#[test]
fn the_windows_headings_leave_a_font_that_is_too_slow() {
    use crate::theme::{Theme, ThemeFile, fonts, paths::ThemeFolder};
    use egui::FontFamily::Proportional;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("own.ttf"), fonts::font_of_squares(700)).unwrap();
    let mut st = AppState::for_test(dir.path());
    let file = ThemeFile::parse("[fonts]\nbold = \"own.ttf\"\ntitle = \"own.ttf\"\n").unwrap();
    let theme = Theme::new("t", file, Some(ThemeFolder::open(dir.path().into())));
    st.desktop_theme = std::sync::Arc::new(theme);
    st.fonts = fonts::FontRegistry::slowed(2_000);
    let ctx = st.ctx().clone();
    let frame = |st: &AppState, draw: &dyn Fn(&mut egui::Ui)| {
        ctx.run_ui(egui::RawInput::default(), |ui| draw(ui)).textures_delta.clear();
        let mut window = DesktopUi::new();
        window.refresh_look(&ctx, st);
        [window.fonts.bold == Proportional, window.fonts.title == Proportional]
    };
    let start = std::time::Instant::now();
    while frame(&st, &|_| {}) != [false; 2] {
        assert!(start.elapsed().as_secs() < 20, "the font never arrived");
        let theme = st.desktop_theme.clone();
        st.fonts.ensure(&ctx, &[&theme]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // A desktop part draws a text in it.
    let text = |ui: &mut egui::Ui| {
        st.fonts.lay_out(ui.painter(), &st.desktop_theme, Some("title"), |family| {
            let font = egui::FontId::new(10.0, family);
            egui::text::LayoutJob::simple_singleline("a".into(), font, egui::Color32::WHITE)
        });
    };
    assert_eq!(frame(&st, &text), [true; 2]);
}

/// With the gamer card shown, a click anywhere in the sidebar goes back to the games: to those
/// picked, also when they were picked already; Enter in the sidebar does too. A right-click, a
/// click that only closes its menu, the scroll bar and the card itself leave the card open.
#[test]
fn a_click_in_the_sidebar_leaves_the_gamer_card() {
    let on_card = |st: &mut AppState| {
        let mut ui = DesktopUi::new();
        ui.push(Action::GamerCard);
        let mut shown = vec![];
        for _ in 0..3 {
            shown = frame_with(&mut ui, st, vec![]);
        }
        assert!(ui.card.is_some());
        (ui, shown)
    };
    let mut st = card_lib(false);
    let coll = |id, name: &str| crate::library::UserCollection { id, name: name.into(), ..Default::default() };
    st.library.set_user_collections(vec![coll(7, "Picked")]);
    // Rows (All games is the one shown already), a heading, and the room beside the hint.
    for text in ["All games", "Favourites", "Steam", "Picked", "SOURCES", "Ctrl+click to pick several"] {
        let (mut ui, shown) = on_card(&mut st);
        let at = drawn_at(&shown, text).unwrap_or_else(|| panic!("{text} is drawn"));
        let shown = click_at(&mut ui, &mut st, at);
        assert!(ui.card.is_none(), "{text}");
        assert!(drawn_at(&shown, "Back to games").is_none(), "{text}");
    }
    // What is picked already stays picked.
    let (mut ui, shown) = on_card(&mut st);
    ui.coll_sel = Some(7);
    click_at(&mut ui, &mut st, drawn_at(&shown, "Picked").unwrap());
    assert!(ui.card.is_none() && ui.coll_sel == Some(7));
    let (mut ui, shown) = on_card(&mut st);
    let steam = SrcKey::source(Source::Steam);
    ui.src_sel = vec![steam];
    click_at(&mut ui, &mut st, drawn_at(&shown, "Steam").unwrap());
    assert!(ui.card.is_none() && ui.src_sel == [steam]);
    // The card itself, and a right-click with the click that closes its menu.
    let (mut ui, shown) = on_card(&mut st);
    click_at(&mut ui, &mut st, drawn_at(&shown, "Gamer card").unwrap());
    assert!(ui.card.is_some());
    let at = drawn_at(&shown, "Steam").unwrap().center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(at)]);
    frame_with(&mut ui, &mut st, vec![press(true)]);
    frame_with(&mut ui, &mut st, vec![press(false)]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(ui.card.is_some() && ui.menu_open);
    click_at(&mut ui, &mut st, drawn_at(&shown, "LIBRARY").unwrap());
    assert!(ui.card.is_some() && !ui.menu_open, "that click closed the menu");
    // The keyboard: into the sidebar, then Enter.
    ui.side_nav.active = true;
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Enter)]);
    assert!(ui.card.is_none());
}

fn key_press(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
}

/// Esc with a menu open closes the menu, not the page behind it; the next Esc closes the page.
#[test]
fn esc_closes_an_open_menu_before_the_page_behind_it() {
    let mut st = card_lib(false);
    let mut ui = DesktopUi::new();
    ui.push(Action::GamerCard);
    let mut shown = vec![];
    for _ in 0..3 {
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    let at = drawn_at(&shown, "Steam").unwrap().center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(&mut ui, &mut st, vec![egui::Event::PointerMoved(at)]);
    frame_with(&mut ui, &mut st, vec![press(true)]);
    frame_with(&mut ui, &mut st, vec![press(false)]);
    frame_with(&mut ui, &mut st, vec![]);
    assert!(ui.menu_open);
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);
    frame_with(&mut ui, &mut st, vec![]);
    assert!(!ui.menu_open && ui.card.is_some(), "only the menu is gone");
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);
    assert!(ui.card.is_none());
}

/// Pause game in the library: a paused game's cover says "Paused", not "Running", and its
/// right-click menu offers Resume instead of the greyed-out "Running". A running game that isn't
/// paused looks as it always did.
#[test]
fn a_paused_game_says_paused_on_its_cover_and_offers_resume_in_its_menu() {
    let cover_words = |paused: bool| {
        let mut st = sort_lib();
        st.config.desktop.view = crate::config::DesktopView::Grid;
        if paused {
            st.launcher.pretend_paused(1);
        } else {
            st.launcher.pretend_running(1);
        }
        let ctx = st.ctx().clone();
        let mut ui = DesktopUi::new();
        let mut shapes = vec![];
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |eui| ui.show(eui, &mut st));
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let words: Vec<String> = texts(&shapes).into_iter().map(|(_, g)| g.text().to_string()).collect();
        (words.iter().any(|w| w == "Running"), words.iter().any(|w| w == "Paused"))
    };
    assert_eq!(cover_words(false), (true, false), "running: the pill as before");
    assert_eq!(cover_words(true), (false, true), "paused: the pill says so");
    let menu_first = |running: bool, paused: bool| {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![fake_game(1, "Hades", Source::Steam)]);
        let g = st.library.get(1).unwrap().clone();
        let caps = StoreCaps::compute(&st, 1);
        let ctx = egui::Context::default();
        let mut acts = vec![];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let lib = (&st.library, None);
                menus::game_menu(ui, &g, running, paused, Some(&caps), lib, &DesktopUi::new().pal, &mut acts);
            });
        });
        out.textures_delta.clear();
        texts(&out.shapes).first().map(|(_, g)| g.text().to_string()).unwrap()
    };
    assert_eq!(menu_first(false, false), "Play");
    assert_eq!(menu_first(true, false), "Running");
    assert_eq!(menu_first(true, true), "Resume");
}

/// The game page's Pause / Resume button beside Stop shows by the status bar's rules: only with
/// Pause game on and once the game itself runs (not while it starts), and a paused game keeps
/// its Resume even with Pause game turned off since. Off and not paused: nothing new shows.
#[test]
fn the_game_pages_pause_button_follows_pause_games_rules() {
    use crate::launch::LaunchEvent;
    use details::{PlayState, pause_button};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Hades", Source::Steam)]);
    let g = st.library.get(1).unwrap().clone();
    st.config.controller.pause_game = true;
    assert_eq!(pause_button(&st, &g, PlayState::Play), None, "not running");
    st.launcher.pretend_running(1);
    assert_eq!(pause_button(&st, &g, PlayState::Starting), None, "still starting");
    assert_eq!(pause_button(&st, &g, PlayState::Running), None, "not seen running yet");
    st.launcher.pretend_event(LaunchEvent::Started { id: 1 });
    st.launcher.poll();
    assert_eq!(pause_button(&st, &g, PlayState::Running), Some(false), "Pause");
    st.launcher.pretend_stop_asked(1);
    assert_eq!(pause_button(&st, &g, PlayState::Running), None, "closing");
    st.launcher.pretend_stopped(1);
    st.launcher.pretend_running(1);
    st.launcher.pretend_event(LaunchEvent::Started { id: 1 });
    st.launcher.poll();
    st.config.controller.pause_game = false;
    assert_eq!(pause_button(&st, &g, PlayState::Running), None, "switched off: as before");
    st.launcher.pretend_stopped(1);
    st.launcher.pretend_paused(1);
    assert_eq!(pause_button(&st, &g, PlayState::Running), Some(true), "Resume stays while paused");
    st.config.controller.pause_game = true;
    assert_eq!(pause_button(&st, &g, PlayState::Running), Some(true));
}

/// With Pause game's button beside it, Stop gives up exactly that button's room, so the icons
/// after it keep their place; at the details panel's narrowest the row still fits on one line.
/// Without the button the Play button is as wide as it always was.
#[test]
fn the_pause_button_takes_its_room_from_stop() {
    use details::play_width;
    let (s, gap, label) = (36.0, 8.0, 40.0);
    // Before Pause game: Play fills what the icons leave, from its label + 60 up to 210.
    assert_eq!(play_width(600.0, label, s, gap, None), 210.0);
    assert_eq!(play_width(300.0, label, s, gap, None), 300.0 - 3.0 * (s + gap));
    assert_eq!(play_width(150.0, label, s, gap, None), label + 60.0);
    for avail in [268.0, 300.0, 400.0, 600.0, 900.0] {
        let without = play_width(avail, label, s, gap, None);
        let with = play_width(avail, label, s, gap, Some(s));
        assert_eq!(with + s + gap, without, "{avail}: the icons after it don't move");
    }
    // The details panel at its narrowest (300, 268 inside its margins): Stop, Pause and the
    // three icons fit on one line.
    let row = play_width(268.0, label, s, gap, Some(s)) + (s + gap) + 3.0 * (s + gap);
    assert!(row <= 268.0, "{row}");
    // Narrower still, Stop stays readable: its label and icon, closer together.
    assert_eq!(play_width(150.0, label, s, gap, Some(s)), label + 44.0);
}

/// In Settings → Appearance → Top bar a tile is picked up with Enter, carried with the arrows,
/// put down with Enter and taken off the bar with Delete; the bar follows.
#[test]
fn a_top_bar_tile_moves_with_the_keys() {
    use crate::config::TopBarItem as I;
    let mut st = sort_lib();
    st.config.desktop.own_windows = false;
    let mut ui = DesktopUi::new();
    ui.push(Action::SettingsAt(settings::Tab::Appearance, "appearance.topbar"));
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    frame_with(&mut ui, &mut st, vec![]);
    let d = ui.dlg.settings.as_ref().expect("Settings open");
    assert!(d.opened.contains("appearance.topbar"), "the Top bar section opened");
    // The Search tile (its id, as the editor gives it).
    let search = egui::Id::unique(("ls_topbar_tile", "search"));
    st.ctx().memory_mut(|m| m.request_focus(search));
    frame_with(&mut ui, &mut st, vec![]);
    let key = |k| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    for k in [egui::Key::Enter, egui::Key::ArrowLeft, egui::Key::Enter] {
        frame_with(&mut ui, &mut st, vec![key(k)]);
    }
    let tb = &st.config.desktop.topbar;
    assert!(tb.customised(), "{tb:?}");
    assert_eq!(tb.lanes().middle, [I::Search], "one step left: into the middle");
    let focus = st.ctx().memory(|m| m.focused());
    assert_eq!(focus, Some(search), "the focus stays on the tile");
    frame_with(&mut ui, &mut st, vec![key(egui::Key::Delete)]);
    assert!(!st.config.desktop.topbar.shows(I::Search), "Delete takes it off the bar");
    frame_with(&mut ui, &mut st, vec![key(egui::Key::Enter)]);
    assert!(st.config.desktop.topbar.shows(I::Search), "Enter off the bar puts it back");
    // Esc puts a carried tile down and leaves Settings open; Delete works while carried too.
    for k in [egui::Key::Enter, egui::Key::Escape] {
        frame_with(&mut ui, &mut st, vec![key(k)]);
    }
    assert!(ui.dlg.settings.is_some(), "Esc on a carried tile keeps Settings open");
    assert!(st.config.desktop.topbar.shows(I::Search));
    for k in [egui::Key::Enter, egui::Key::Delete] {
        frame_with(&mut ui, &mut st, vec![key(k)]);
    }
    assert!(!st.config.desktop.topbar.shows(I::Search), "Delete on a carried tile takes it off");
    assert!(ui.dlg.settings.is_some());
}

/// Off for everyone at first, and marked Experimental before it is switched on.
#[test]
fn sharing_between_pcs_is_off_and_marked_experimental() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = DesktopUi::new();
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    frame_with(&mut ui, &mut st, vec![]);
    let shown = frame_with(&mut ui, &mut st, vec![]);
    assert!(!st.config.sharing.enabled && st.sharing.status().is_none());
    for text in ["Share with my other PCs", "Experimental", crate::sharing_app::EXPERIMENTAL_NOTE] {
        assert!(drawn_at(&shown, text).is_some(), "{text}");
    }
    assert!(drawn_at(&shown, "Show a code").is_none());
}

/// Settings → Share between PCs: a click on the row of this PC, which opens it.
fn open_pc(ui: &mut DesktopUi, st: &mut AppState, name: &str) -> Vec<(egui::Rect, std::sync::Arc<egui::Galley>)> {
    frame_with(ui, st, vec![]);
    let page = frame_with(ui, st, vec![]);
    click_at(ui, st, drawn_at(&page, name).expect("its row"));
    frame_with(ui, st, vec![]);
    frame_with(ui, st, vec![])
}

/// A PC is one row that says how it is set up; all there is to do with it is under it, and nothing got lost. With one
/// paired, both ways to pair are behind one button.
#[test]
fn a_paired_pc_is_one_row_until_it_is_opened() {
    use crate::db::sharing::SavesWith;
    use crate::sharing_app::by_itself::{SHARE_SAVES, SYNC_ALL, takes_label};
    use crate::sharing_app::games_page::{GIVES_PC, gives_label};
    use crate::sharing_app::saves::tests::{GAMES, Two, pc};
    let mut t = Two::new(GAMES, GAMES);
    let id = pc(&t.desk).id;
    t.desk.share_saves(id, SavesWith::Themselves);
    t.desk.give_games_to(id, true);
    let mut ui = DesktopUi::new();
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    let st = &mut t.desk;
    let shown = |ui: &mut DesktopUi, st: &mut AppState| {
        frame_with(ui, st, vec![]);
        frame_with(ui, st, vec![])
    };
    let says = "Saves: by themselves · Favourites: off · May copy games: yes";
    let (takes, gives, shows) =
        (takes_label("Laptop"), gives_label("Laptop"), crate::sharing_app::in_library::shows_label("Laptop"));
    let inside =
        [SHARE_SAVES, SYNC_ALL, "By themselves", &takes, "Games", "Games on Laptop…", &shows, &gives, GIVES_PC];
    let has = |page: &[(egui::Rect, std::sync::Arc<egui::Galley>)], text: &str| {
        page.iter().any(|(_, g)| g.text() == text && !g.elided)
    };
    let page = shown(&mut ui, st);
    for text in ["Laptop", "Connected", says, "Pair a PC…"] {
        assert!(has(&page, text), "{text}");
    }
    // ("Games" is a page of Settings too.)
    let folded = inside.iter().filter(|t| **t != "Games");
    for text in folded.chain(&["Remove…", "Show a code", "Type a code"]) {
        assert!(!has(&page, text), "{text}");
    }
    // (The game's page behind has the label too.)
    let labels = |page: &[(egui::Rect, std::sync::Arc<egui::Galley>)]| {
        page.iter().filter(|(_, g)| g.text() == "Experimental").count()
    };
    let before = labels(&page);
    // Another PC of the same name can't be told from it: said under its row, until one has another name.
    let same = "Another of your PCs has this name too. Change it on one of them: Advanced, This PC's name.";
    st.config.sharing.name = "laptop".into();
    assert!(has(&shown(&mut ui, st), same));
    st.config.sharing.name = "Desktop".into();
    assert!(!has(&shown(&mut ui, st), same));
    let page = open_pc(&mut ui, st, "Laptop");
    for text in inside.iter().chain(&["Remove…"]) {
        assert!(has(&page, text), "{text}");
    }
    // The heading says it for the whole page, and the rows don't again.
    assert_eq!(labels(&page), before);
    assert!(has(&page, crate::sharing_app::games_page::GIVES_PC_NOTE));
    // (Each choice's line is drawn whole beside its buttons.)
    for how in [SavesWith::Off, SavesWith::Ask, SavesWith::Themselves] {
        st.share_saves(id, how);
        let page = shown(&mut ui, st);
        assert!(has(&page, &crate::sharing_app::by_itself::saves_note(&st.sharing.pcs[0])), "{how:?}");
    }
    // Folded again, the way to pair another is in view.
    let page = shown(&mut ui, st);
    let page = click_at(&mut ui, st, drawn_at(&page, "Laptop").unwrap());
    assert!(!has(&page, "Games on Laptop…"));
    click_at(&mut ui, st, drawn_at(&page, "Pair a PC…").unwrap());
    let page = shown(&mut ui, st);
    assert!(has(&page, "Show a code") && has(&page, "Type a code"));
    // By keyboard too.
    let row = drawn_at(&shown(&mut ui, st), "Laptop").unwrap();
    assert!(tab_to(&mut ui, st, row), "reached by keyboard");
    press_key(&mut ui, st, egui::Key::Enter);
    assert!(has(&shown(&mut ui, st), "Games on Laptop…"));
    // Removing asks first. (It is the last of them, so down the page.)
    let down = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -30.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    };
    frame_with(&mut ui, st, vec![egui::Event::PointerMoved(egui::pos2(700.0, 500.0)), down]);
    (0..20).for_each(|_| drop(frame_with(&mut ui, st, vec![])));
    let page = shown(&mut ui, st);
    click_at(&mut ui, st, drawn_at(&page, "Remove…").unwrap());
    let page = shown(&mut ui, st);
    assert!(has(&page, "Remove Laptop?") && st.sharing.pcs.len() == 1);
    click_at(&mut ui, st, drawn_at(&page, "Remove").unwrap());
    assert!(st.sharing.pcs.is_empty());
    let page = shown(&mut ui, st);
    assert!(has(&page, "No PC is paired yet.") && has(&page, "Show a code"), "nothing to unfold with none paired");
}

/// The only PC's row opens while something waits there; with two of them the row says so and stays folded.
#[test]
fn a_pc_where_something_waits_says_so() {
    use crate::sharing_app::saves::tests::{GAMES, Two, save};
    for two in [false, true] {
        let mut t = Two::new(GAMES, GAMES);
        save(&t.desk, "quest", "slot.sav", "here");
        save(&t.lap, "quest", "slot.sav", "there");
        if two {
            let other = crate::sharing::identity::Identity::new_key().unwrap();
            let key = crate::sharing::identity::Identity::read(&other).unwrap().public();
            t.desk.db.add_paired_pc(&key, "Attic", "192.168.1.31:28757", crate::model::now_unix()).unwrap();
            t.desk.reload_sharing();
        }
        let id = t.desk.sharing.pcs[0].id;
        t.desk.get_saves(id, crate::sharing_app::saves::Which::LookAll);
        t.settle();
        let mut ui = DesktopUi::new();
        ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
        frame_with(&mut ui, &mut t.desk, vec![]);
        let page = frame_with(&mut ui, &mut t.desk, vec![]);
        let said = drawn_at(&page, "1 game needs your answer").is_some();
        let open = drawn_at(&page, "Use Laptop's").is_some();
        assert_eq!((said, open), (two, !two));
        let page = open_pc(&mut ui, &mut t.desk, "Laptop");
        assert_eq!(drawn_at(&page, "Use Laptop's").is_some(), two, "the player has the last word");
    }
}

/// Saves are switched on for a PC and save backups are off: right under the choice it asks about those, once.
#[test]
fn turning_saves_on_asks_under_it_about_save_backups() {
    use crate::db::sharing::SavesWith;
    use crate::sharing_app::by_itself::{BACKUPS_TOO, EITHER_WAY};
    use crate::sharing_app::saves::tests::Two;
    for answer in ["Turn on backups", "No thanks"] {
        let mut t = Two::new(&[], &[]);
        let st = &mut t.desk;
        let pc = st.sharing.pcs[0].id;
        st.share_saves(pc, SavesWith::Off);
        st.config.save_backups.enabled = false;
        let mut ui = DesktopUi::new();
        ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
        open_pc(&mut ui, st, "Laptop");
        let pick = |ui: &mut DesktopUi, st: &mut AppState, from: &str, to: &str| {
            frame_with(ui, st, vec![]);
            let page = frame_with(ui, st, vec![]);
            let list = click_at(ui, st, drawn_at(&page, from).expect("the choice"));
            click_at(ui, st, drawn_last_at(&list, to).expect("in its list"))
        };
        let page = pick(&mut ui, st, "Off", "When I ask");
        assert_eq!(st.sharing.pcs[0].saves, SavesWith::Ask, "on, whatever is answered");
        assert!(drawn_at(&page, EITHER_WAY).is_some());
        let page = click_at(&mut ui, st, drawn_at(&page, answer).expect("the answer"));
        assert!(drawn_at(&page, BACKUPS_TOO).is_none());
        assert_eq!(st.config.save_backups.enabled, answer == "Turn on backups");
        st.config.save_backups.enabled = false;
        pick(&mut ui, st, "When I ask", "Off");
        let page = pick(&mut ui, st, "Off", "When I ask");
        assert!(drawn_at(&page, BACKUPS_TOO).is_none(), "asked once");
    }
}

/// Settings → Share between PCs and the game's page: get saves, the question, its answer.
#[test]
fn saves_are_got_from_another_pc_with_a_few_clicks() {
    use crate::sharing_app::saves::tests::{GAMES, Two, id, read, save};
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "here");
    save(&t.lap, "quest", "slot.sav", "there");
    save(&t.lap, "racer", "slot.sav", "new");
    let mut ui = DesktopUi::new();
    let shown = |ui: &mut DesktopUi, st: &mut AppState| {
        frame_with(ui, st, vec![]);
        frame_with(ui, st, vec![])
    };
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    let page = open_pc(&mut ui, &mut t.desk, "Laptop");
    click_at(&mut ui, &mut t.desk, drawn_at(&page, crate::sharing_app::by_itself::SYNC_ALL).expect("the button"));
    t.settle();
    let page = shown(&mut ui, &mut t.desk);
    let line = "1 newer on Laptop, 1 for you to look at. The one for you to choose is listed here. It stays as it is until then.";
    // (Drawn, and not cut off at the end.)
    let whole = |page: &[(egui::Rect, std::sync::Arc<egui::Galley>)], text: &str| {
        page.iter().any(|(_, g)| g.text() == text && !g.elided)
    };
    assert!(whole(&page, line), "{:?}", page.iter().map(|p| p.1.text()).collect::<Vec<_>>());
    assert!(drawn_at(&page, "Both PCs have saves of Made-up Quest").is_some());
    assert_eq!(read(&t.desk, "racer", "slot.sav"), None, "only looked");
    // Which one it is can be seen, and left out.
    click_at(&mut ui, &mut t.desk, drawn_last_at(&page, "Racer").expect("its name"));
    let page = shown(&mut ui, &mut t.desk);
    assert!(drawn_at(&page, "None picked").is_some() && drawn_at(&page, "Get 1 from Laptop").is_none());
    click_at(&mut ui, &mut t.desk, drawn_last_at(&page, "Racer").unwrap());
    let page = shown(&mut ui, &mut t.desk);
    click_at(&mut ui, &mut t.desk, drawn_at(&page, "Get 1 from Laptop").expect("the clear one"));
    t.settle();
    assert_eq!(read(&t.desk, "racer", "slot.sav").as_deref(), Some("new"));
    // The same question on the game's page.
    ui.dlg.settings = None;
    let quest = id(&t.desk, "Made-up Quest");
    let its = shared_saves::of_game(&t.desk, quest);
    assert!(its[0].asks() && !shared_saves::of_game(&t.desk, id(&t.desk, "Racer"))[0].asks());
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    let page = shown(&mut ui, &mut t.desk);
    click_at(&mut ui, &mut t.desk, drawn_at(&page, "Use Laptop's").expect("an answer"));
    t.settle();
    assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some("there"));
    // One game, from its Saves menu. Offered: the laptop's page asks.
    save(&t.desk, "quest", "slot.sav", "went on");
    ui.dlg.settings = None;
    ui.push(Action::SyncSaves(t.desk.sharing.pcs[0].id, quest));
    shown(&mut ui, &mut t.desk);
    t.settle();
    let page = shown(&mut ui, &mut t.desk);
    for text in ["This PC has the latest saves", "Latest", "Get from Laptop", "Not now"] {
        assert!(drawn_at(&page, text).is_some(), "{text}");
    }
    click_at(&mut ui, &mut t.desk, drawn_last_at(&page, "Send to Laptop").expect("the button"));
    t.settle();
    let page = shown(&mut ui, &mut t.desk);
    click_at(&mut ui, &mut t.desk, drawn_last_at(&page, "Close").expect("a way out"));
    assert!(ui.dlg.sync.is_none());
    let mut other = DesktopUi::new();
    other.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    let page = shown(&mut other, &mut t.lap);
    assert!(whole(&page, "Desktop wants to send its saves"));
    assert!(whole(&page, "They are only used where they are newer. What is here is backed up first."));
    click_at(&mut other, &mut t.lap, drawn_at(&page, "Not now").expect("a no"));
    assert!(drawn_at(&shown(&mut other, &mut t.lap), "Desktop wants to send its saves").is_none());
}

/// A PC's games are in the library of the other one, and the desktop view shows them.
fn theirs_in_the_library() -> (crate::sharing_app::saves::tests::Two, DesktopUi) {
    use crate::sharing_app::games::tests::{QUEST, rom_here};
    use crate::sharing_app::saves::tests::{GAMES, Two, pc};
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    assert!(t.until(|t| t.lap.library.games.iter().any(|g| g.source == Source::Paired)));
    let mut ui = DesktopUi::new();
    frame_with(&mut ui, &mut t.lap, vec![]);
    (t, ui)
}

/// "Your other PCs" in the sidebar, right-click: its games can be hidden from there, and there are no saves to back up.
#[test]
fn another_pcs_games_are_hidden_where_they_are_listed() {
    let (mut t, mut ui) = theirs_in_the_library();
    t.lap.config.save_backups.enabled = true;
    let page = frame_with(&mut ui, &mut t.lap, vec![]);
    let row = drawn_at(&page, "Your other PCs").expect("the row").center();
    let press = |pressed| egui::Event::PointerButton {
        pos: row,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    frame_with(&mut ui, &mut t.lap, vec![egui::Event::PointerMoved(row)]);
    frame_with(&mut ui, &mut t.lap, vec![press(true)]);
    frame_with(&mut ui, &mut t.lap, vec![press(false)]);
    let menu = frame_with(&mut ui, &mut t.lap, vec![]);
    assert!(drawn_at(&menu, "Back up saves of these games").is_none());
    let hide = drawn_at(&menu, "Hide these games").expect("the entry");
    ui.src_sel = vec![SrcKey::source(Source::Paired)];
    click_at(&mut ui, &mut t.lap, hide);
    assert!(t.lap.sharing.pcs.iter().all(|p| !p.shows));
    assert!(t.lap.library.games.iter().all(|g| g.source != Source::Paired));
    assert!(ui.src_sel.is_empty(), "the library isn't left empty");
}

/// A game that can't be copied isn't in the library: from there it is one click to the page that says why.
#[test]
fn the_other_pcs_games_lead_to_those_that_are_missing() {
    let (mut t, mut ui) = theirs_in_the_library();
    let link = "Is one missing? See all games on Desktop";
    let page = frame_with(&mut ui, &mut t.lap, vec![]);
    assert!(drawn_at(&page, link).is_none(), "only where one looks at them");
    ui.src_sel = vec![SrcKey::source(Source::Paired)];
    frame_with(&mut ui, &mut t.lap, vec![]);
    let page = frame_with(&mut ui, &mut t.lap, vec![]);
    let page = click_at(&mut ui, &mut t.lap, drawn_at(&page, link).expect("the way there"));
    assert!(drawn_at(&page, "Games on Desktop").is_some());
}

/// The page asks for the saves in the same go as the question of the library does, with the answer given last.
#[test]
fn a_game_copied_on_the_page_gets_its_saves_too() {
    use crate::db::sharing::SavesWith;
    use crate::sharing_app::in_library::SAVES_TOO;
    let (mut t, mut ui) = theirs_in_the_library();
    let desk = t.lap.sharing.pcs[0].id;
    t.lap.share_saves(desk, SavesWith::Off);
    ui.push(Action::GamesOn(desk));
    // (The page asks for the games when it is drawn the first time.)
    frame_with(&mut ui, &mut t.lap, vec![]);
    let look = |t: &mut crate::sharing_app::saves::tests::Two, ui: &mut DesktopUi| {
        frame_with(ui, &mut t.lap, vec![]);
        assert!(t.until(|t| t.lap.sharing.copies.has_games(desk)));
        let games = t.lap.games_on(desk).unwrap();
        let game = games.iter().find(|g| g.can == crate::sharing_app::games_page::Can::Copy).unwrap().game.clone();
        t.lap.look_into(desk, vec![game]);
        assert!(t.until(|t| t.lap.sharing.copies.look.as_ref().is_some_and(|l| !l.looking())));
        frame_with(ui, &mut t.lap, vec![]);
        frame_with(ui, &mut t.lap, vec![])
    };
    let page = look(&mut t, &mut ui);
    assert!(
        drawn_at(&page, "Copy these?").is_some() && drawn_at(&page, SAVES_TOO).is_none(),
        "none go between the two"
    );
    // (It goes by the choice for that PC, whether saves are backed up or not.)
    t.lap.config.save_backups.enabled = false;
    t.lap.share_saves(desk, SavesWith::Ask);
    frame_with(&mut ui, &mut t.lap, vec![]);
    let page = frame_with(&mut ui, &mut t.lap, vec![]);
    let page = click_at(&mut ui, &mut t.lap, drawn_at(&page, SAVES_TOO).expect("the tick"));
    assert_eq!(t.lap.saves_too(), Some(false));
    let page = click_at(&mut ui, &mut t.lap, drawn_at(&page, SAVES_TOO).unwrap());
    assert_eq!(t.lap.saves_too(), Some(true));
    click_at(&mut ui, &mut t.lap, drawn_at(&page, "Copy").expect("the button"));
    assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
    let done = &t.lap.sharing.copies.done[0];
    assert!(done.saves && done.main.starts_with(&t.lap.paths.home), "{:?}", done.main);
}

/// While a game is copied, the bottom bar says so wherever one is in the library, and leads to all copies.
#[test]
fn the_bottom_bar_says_how_far_a_copy_is() {
    let (mut t, mut ui) = theirs_in_the_library();
    let says = |page: &[(egui::Rect, std::sync::Arc<egui::Galley>)]| {
        page.iter().find(|(_, g)| g.text().starts_with("Copying ")).map(|(r, g)| (*r, g.text().to_string()))
    };
    // (Where its line begins, not its ink: a "p" and a "y" hang lower than "installed".)
    let line = |(r, g): &(egui::Rect, std::sync::Arc<egui::Galley>)| r.min.y - g.mesh_bounds.min.y;
    assert!(says(&frame_with(&mut ui, &mut t.lap, vec![])).is_none(), "nothing is copied");
    let theirs = t.lap.library.games.iter().find(|g| g.source == Source::Paired).unwrap().id;
    let count = |page: &[(egui::Rect, std::sync::Arc<egui::Galley>)]| {
        page.iter().find(|(_, g)| g.text().starts_with(" · ") && g.text().ends_with(" installed")).map(line)
    };
    let before = count(&frame_with(&mut ui, &mut t.lap, vec![])).expect("how many games there are");
    crate::sharing_app::in_library::pretend(&mut t.lap, "-coming", theirs);
    frame_with(&mut ui, &mut t.lap, vec![]);
    let page = frame_with(&mut ui, &mut t.lap, vec![]);
    assert_eq!(count(&page), Some(before), "the bar stays as high as it was");
    let copy = page.iter().find(|(_, g)| g.text().starts_with("Copying ")).map(line).expect("the copy");
    assert!((copy - before).abs() < 0.5, "{copy} beside {before}");
    ui.filter.search = "no such game".into();
    frame_with(&mut ui, &mut t.lap, vec![]);
    let (at, text) = says(&frame_with(&mut ui, &mut t.lap, vec![])).expect("the copy");
    assert!(text.ends_with(" %"), "{text}");
    let page = click_at(&mut ui, &mut t.lap, at);
    assert!(drawn_at(&page, "Games on Desktop").is_some());
}

/// Settings → Share between PCs → Games on <PC>: pick, read what would come, and only then copy.
#[test]
fn a_game_is_copied_from_another_pc_with_a_few_clicks() {
    use crate::sharing_app::games::tests::{QUEST, rom_here};
    use crate::sharing_app::saves::tests::{GAMES, Two, pc};
    let mut t = Two::new(GAMES, GAMES);
    rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
    rom_here(&mut t.lap, "Another", "sony_playstation", &["psx/a.chd"]);
    let (desk, lap) = (pc(&t.lap).id, pc(&t.desk).id);
    let shown = |ui: &mut DesktopUi, st: &mut AppState| {
        frame_with(ui, st, vec![]);
        frame_with(ui, st, vec![])
    };
    // Off for each PC at first, and said to need testing.
    let mut other = DesktopUi::new();
    other.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Sharing));
    let page = open_pc(&mut other, &mut t.desk, "Laptop");
    assert!(drawn_at(&page, &crate::sharing_app::games_page::gives_label("Laptop")).is_some() && !pc(&t.desk).gives);
    t.desk.give_games_to(lap, true);
    let mut ui = DesktopUi::new();
    ui.push(Action::GamesOn(desk));
    shown(&mut ui, &mut t.lap);
    assert!(t.until(|t| t.lap.sharing.copies.has_games(desk)));
    let page = shown(&mut ui, &mut t.lap);
    for text in ["Games on Desktop", crate::sharing_app::games_page::COPY_NOTE, "Experimental", QUEST] {
        assert!(drawn_at(&page, text).is_some(), "{text}");
    }
    // (Those that are here already are left out, and counted.)
    assert!(drawn_at(&page, "On this PC").is_none());
    assert!(page.iter().any(|(_, g)| g.text().starts_with("Show games I already have (")));
    let tick = drawn_at(&page, "Copy").expect("the box");
    let page = click_at(&mut ui, &mut t.lap, tick);
    assert_eq!(drawn_at(&page, "Copy"), Some(tick), "the list stays where it is");
    click_at(&mut ui, &mut t.lap, drawn_at(&page, "Copy these (1)").expect("the button"));
    assert!(t.until(|t| t.lap.sharing.copies.look.as_ref().is_some_and(|l| !l.looking())));
    let page = shown(&mut ui, &mut t.lap);
    for text in ["Copy these?", "Show the files", crate::sharing_app::games_page::STAYS] {
        assert!(drawn_at(&page, text).is_some(), "{text}");
    }
    let there = t.lap.paths.home.join("roms/psx/q.chd");
    assert!(!there.exists(), "nothing before the player said so");
    click_at(&mut ui, &mut t.lap, drawn_at(&page, "Copy").expect("the button"));
    assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
    assert!(there.is_file());
    let page = shown(&mut ui, &mut t.lap);
    assert!(drawn_at(&page, "Made-up Quest 2 is copied").is_some());
    click_at(&mut ui, &mut t.lap, drawn_at(&page, "OK").expect("the button"));
    assert!(t.lap.sharing.copies.done.is_empty());
}

/// The one line in the menus that leads to setting a store app up; the button itself is in Settings.
fn leads_to_a_set_up(shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)]) -> bool {
    assert!(drawn_at(shown, "Set up…").is_none());
    drawn_at(shown, "Set up a store app…").is_some()
}

/// The store apps where one looks for them: ☰ → Store apps, a source's right-click menu and, once
/// the player put it there, the bar's own menu. Without a store app ☰ has no such line.
#[test]
fn a_store_app_opens_from_the_menus() {
    use crate::stores_app::tests::{steam, windows};
    let mut st = sort_lib();
    st.no_launch = true;
    let mut ui = DesktopUi::new();
    ui.targets.on = true;
    let draw = |ui: &mut DesktopUi, st: &mut AppState| {
        for _ in 0..3 {
            frame_with(ui, st, vec![]);
        }
        frame_with(ui, st, vec![])
    };
    let feature = |ui: &DesktopUi, name: &'static str| {
        let at = ui.targets.centre(targets::Target::Feature(name))?;
        Some(egui::Rect::from_center_size(at, egui::vec2(2.0, 2.0)))
    };
    draw(&mut ui, &mut st);
    let menu = feature(&ui, "menu").expect("the menu button");
    let shown = click_at(&mut ui, &mut st, menu);
    assert!(drawn_at(&shown, "Statistics").is_some() && drawn_at(&shown, "Store apps").is_none());
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);

    let bnet = windows(Source::BattleNet, "Faugus: Battle.net", "/h/bnet");
    st.set_store_apps(vec![(steam(), false), (bnet, false)]);
    let shown = click_at(&mut ui, &mut st, menu);
    let line = drawn_at(&shown, "Store apps").expect("☰ → Store apps");
    let shown = click_at(&mut ui, &mut st, line);
    assert!(leads_to_a_set_up(&shown));
    assert!(drawn_at(&shown, "Blizzard").is_some(), "whose games it has");
    let item = drawn_at(&shown, "Battle.net").expect("the store app in the menu");
    click_at(&mut ui, &mut st, item);
    assert!(st.toasts.last().unwrap().text.ends_with("Opening Battle.net…"));
    st.toasts.clear();
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);

    // Where somebody looks who wants a game: Add game.
    let shown = click_at(&mut ui, &mut st, menu);
    let line = drawn_at(&shown, "Add game").expect("☰ → Add game");
    let shown = click_at(&mut ui, &mut st, line);
    let line = drawn_at(&shown, "From a store").expect("Add game → From a store");
    let shown = click_at(&mut ui, &mut st, line);
    assert!(drawn_at(&shown, "Battle.net").is_some() && leads_to_a_set_up(&shown));
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);

    // A search that finds nothing leads there too.
    ui.filter.search = "overwatch".into();
    let shown = draw(&mut ui, &mut st);
    assert!(drawn_at(&shown, "Clear filters").is_none(), "it isn't their doing");
    let line = drawn_at(&shown, "From a store").expect("under \"No games match\"");
    let shown = click_at(&mut ui, &mut st, line);
    assert!(drawn_at(&shown, "Blizzard").is_some() && leads_to_a_set_up(&shown));
    frame_with(&mut ui, &mut st, vec![key_press(egui::Key::Escape)]);
    // A game that is here and only filtered out isn't sent for to a store.
    ui.filter.search = "Alpha".into();
    ui.src_sel = vec![SrcKey::source(Source::Riot)];
    let shown = draw(&mut ui, &mut st);
    let texts: Vec<&str> = shown.iter().map(|(_, g)| g.text()).collect();
    assert!(texts.contains(&"1 game fits the search, but the filters hide it."), "{texts:?}");
    assert!(drawn_at(&shown, "From a store").is_none());
    ui.src_sel.clear();
    // Nor one the player hid.
    let id = st.library.games.iter().find(|g| g.name.contains("Alpha")).unwrap().id;
    st.set_hidden(id, true);
    let shown = draw(&mut ui, &mut st);
    let texts: Vec<&str> = shown.iter().map(|(_, g)| g.text()).collect();
    assert!(texts.contains(&"1 game fits the search, but it's hidden."), "{texts:?}");
    assert!(drawn_at(&shown, "From a store").is_none());
    st.set_hidden(id, false);
    ui.filter.search.clear();

    // A right-click on the source.
    let shown = draw(&mut ui, &mut st);
    let at = drawn_at(&shown, "Steam").expect("the Steam source").center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    for e in [egui::Event::PointerMoved(at), press(true), press(false)] {
        frame_with(&mut ui, &mut st, vec![e]);
    }
    let item = drawn_at(&draw(&mut ui, &mut st), "Open Steam").expect("in its menu");
    click_at(&mut ui, &mut st, item);
    assert!(st.toasts.last().unwrap().text.ends_with("Opening Steam…"));

    // On the bar only once the player puts it there.
    assert!(feature(&ui, "stores").is_none());
    st.config.desktop.topbar.set(crate::config::TopBarItem::Stores, true);
    draw(&mut ui, &mut st);
    let bag = feature(&ui, "stores").expect("the button on the bar");
    let shown = click_at(&mut ui, &mut st, bag);
    assert!(drawn_at(&shown, "Battle.net").is_some() && leads_to_a_set_up(&shown));
}

/// ☰ → Store apps → "Set up a store app…" leads to the rows with "Set up…"; that asks first, and the
/// question's Cancel does nothing.
#[test]
fn setting_a_store_app_up_begins_with_a_question() {
    let mut st = sort_lib();
    st.no_launch = true;
    st.set_store_apps(vec![]);
    let mut ui = DesktopUi::new();
    ui.push(Action::SetUpStores);
    let mut shown = vec![];
    for _ in 0..40 {
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    let first = shown.iter().filter(|(_, g)| g.text() == "Set up…").map(|(r, _)| *r);
    let first = first.min_by(|a, b| a.top().total_cmp(&b.top())).expect("Battle.net's, in sight");
    click_at(&mut ui, &mut st, first);
    assert_eq!(st.set_up_question().unwrap().title, "Set up Battle.net?");
    for _ in 0..3 {
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    assert!(drawn_at(&shown, "Set up Battle.net?").is_some());
    let cancel = drawn_at(&shown, "Cancel").expect("its Cancel");
    click_at(&mut ui, &mut st, cancel);
    assert!(st.set_up_question().is_none());
    // Under way: the bar's words and Cancel instead of the button; then why it came to nothing.
    st.pretend_set_ups("battlenet=loading,ea=left,ubisoft=failed");
    for _ in 0..3 {
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    let count = |t: &str| shown.iter().filter(|(_, g)| g.text() == t).count();
    assert!(shown.iter().any(|(_, g)| g.text().starts_with("Getting the installer: ")));
    assert_eq!((count("Cancel"), count("Try again"), count("Remove what is left")), (1, 2, 1));
    assert_eq!(count("Ubisoft's page"), 1);
}

/// A set-up that came to nothing says so in a message while the player is elsewhere, which leads to
/// the row; with the row on the screen there is no message.
#[test]
fn a_failed_set_up_is_said_once() {
    let mut st = sort_lib();
    st.no_launch = true;
    st.set_store_apps(vec![]);
    let mut ui = DesktopUi::new();
    st.pretend_set_ups("ea=left");
    for _ in 0..3 {
        frame_with(&mut ui, &mut st, vec![]);
    }
    let t = st.toasts.last().unwrap();
    assert!(t.error && t.text.starts_with("EA app: The installer was closed"), "{}", t.text);
    st.toast_action(t.action.expect("a button"));
    let mut shown = vec![];
    for _ in 0..10 {
        shown = frame_with(&mut ui, &mut st, vec![]);
    }
    assert!(shown.iter().any(|(_, g)| g.text() == "Remove what is left"), "its row");
    assert!(st.toasts.is_empty());
    st.pretend_set_ups("ubisoft=failed");
    assert_eq!(st.toasts.len(), 1);
    frame_with(&mut ui, &mut st, vec![]);
    assert!(st.toasts.is_empty(), "gone before it is drawn");
}

/// The row of a store app that was just set up says what comes next, and all of it can be read
/// beside its buttons and a number of games.
#[test]
fn what_comes_after_a_set_up_fits_its_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = sort_lib();
    st.no_launch = true;
    st.paths.home = dir.path().to_path_buf();
    let folder = dir.path().join("Games/Lodestar/Battle.net");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("lodestar-store.json"), r#"{"store":"battlenet","proton":"/p/GE"}"#).unwrap();
    let app = crate::stores_app::tests::windows(Source::BattleNet, "", folder.to_str().unwrap());
    st.pretend_set_up(Source::BattleNet, "done");
    for (open, says) in
        [(true, "Sign in in its window to install games."), (false, "Open it to sign in and install games.")]
    {
        st.set_store_apps(vec![(app.clone(), open)]);
        let mut ui = DesktopUi::new();
        ui.push(Action::SetUpStores);
        let mut shown = vec![];
        for _ in 0..40 {
            shown = frame_with(&mut ui, &mut st, vec![]);
        }
        let (at, line) = shown.iter().find(|(_, g)| g.text() == says).expect(says);
        assert!(!line.elided, "{says}");
        // (With room to spare for "99 games in library" there.)
        let beside = |r: &egui::Rect| (r.center().y - at.center().y).abs() < 20.0;
        let games = shown.iter().find(|(r, g)| g.text() == "No games yet" && beside(r)).map(|(r, _)| *r);
        let games = games.expect("in the same row");
        assert!(at.right() + 40.0 < games.left(), "{says} {at:?} {games:?}");
    }
}

/// Settings → Libraries → More stores: where each is, how many games, Open or Show; a
/// store that is here twice has a row for each; Lodestar can set up its own beside any.
#[test]
fn the_settings_list_the_windows_store_apps() {
    use crate::stores_app::tests::windows;
    let mut st = sort_lib();
    st.no_launch = true;
    st.set_store_apps(vec![
        (windows(Source::BattleNet, "Faugus: b", "/h/bnet"), false),
        (windows(Source::Ea, "Lutris: e", "/h/ea"), true),
        (windows(Source::Ubisoft, "Lutris: u", "/h/one"), false),
        (windows(Source::Ubisoft, "Bottles: u", "/h/two"), false),
    ]);
    let mut ui = DesktopUi::new();
    ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Library));
    // (Tall enough for the whole page.)
    let tall = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 3000.0))),
        ..Default::default()
    };
    let mut shown = vec![];
    for _ in 0..4 {
        shown = frame_of(&mut ui, &mut st, tall());
    }
    // The page is longer than its window: the group goes to the top of it.
    let up = drawn_at(&shown, "More stores").unwrap().top() - drawn_at(&shown, "Libraries").unwrap().top();
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 40.0 - up),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    };
    let over = egui::Event::PointerMoved(egui::pos2(700.0, 1500.0));
    frame_of(&mut ui, &mut st, egui::RawInput { events: vec![over, wheel], ..tall() });
    for _ in 0..40 {
        shown = frame_of(&mut ui, &mut st, tall());
    }
    // Two apps of a store, and those that aren't here and can't be set up, are folded at first.
    let count = |t: &str| shown.iter().filter(|(_, g)| g.text() == t).count();
    assert_eq!((count("Installed 2 times"), count("Others"), count("Riot Client, HoYoPlay")), (1, 1, 1));
    let absent = |shown: &[(egui::Rect, std::sync::Arc<egui::Galley>)]| {
        shown.iter().filter(|(_, g)| g.text().ends_with(". Not on this PC")).count()
    };
    assert_eq!((count("Open"), count("Show"), absent(&shown)), (2, 1, 1), "only Rockstar isn't here");
    assert_eq!((count("Bottles: u"), count("HoYoPlay")), (0, 0));
    assert_eq!(count("Set up…"), 4, "each store that Lodestar has an installer of");
    // Folded, its button asks which one.
    let at = shown.iter().filter(|(_, g)| g.text() == "Open").map(|(r, _)| r.center());
    let at = at.max_by(|a, b| a.y.total_cmp(&b.y)).expect("Ubisoft Connect's Open");
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    for e in [egui::Event::PointerMoved(at), press(true), press(false)] {
        frame_of(&mut ui, &mut st, egui::RawInput { events: vec![e], ..tall() });
    }
    frame_of(&mut ui, &mut st, tall());
    shown = frame_of(&mut ui, &mut st, tall());
    assert!(
        ["from Lutris", "from Bottles"].iter().all(|w| drawn_at(&shown, &format!("Ubisoft Connect ({w})")).is_some())
    );
    assert!(st.toasts.is_empty(), "nothing opened yet");
    let dlg = ui.dlg.settings.as_mut().unwrap();
    dlg.expanded.push(Source::Ubisoft);
    dlg.other_stores = true;
    for _ in 0..4 {
        shown = frame_of(&mut ui, &mut st, tall());
    }
    let count = |t: &str| shown.iter().filter(|(_, g)| g.text() == t).count();
    let texts: Vec<&str> = shown.iter().map(|(_, g)| g.text()).collect();
    for t in ["More stores", "Experimental", "From Faugus, in /h/bnet", "Installed 2 times"] {
        assert!(count(t) >= 1, "{t}: {texts:#?}");
    }
    assert_eq!((count("Ubisoft Connect (from Lutris)"), count("Ubisoft Connect (from Bottles)")), (1, 1));
    assert_eq!(count(crate::stores_app::EXPERIMENTAL_NOTE), 1, "said once, not on every row");
    assert_eq!(count("Open. What you install there appears in Lodestar by itself."), 1);
    assert_eq!((count("Open"), count("Show")), (3, 1), "Battle.net and both Ubisoft Connects; EA app runs");
    assert_eq!(absent(&shown), 3, "Rockstar, Riot, HoYoPlay");
    assert_eq!(count("Set up…"), 4, "not Riot, not HoYoPlay");
    // One of each kind didn't start: the whole reason is under its row, where it can be read.
    for name in ["Battle.net", "Ubisoft Connect (from Bottles)"] {
        let l = st.store_apps().unwrap().iter().find(|l| l.name() == name).unwrap().clone();
        let crate::model::LaunchSpec::Command { args, .. } = l.app.open_spec() else { panic!() };
        st.store_app_not_opened(&args, true);
    }
    for _ in 0..4 {
        shown = frame_of(&mut ui, &mut st, tall());
    }
    for why in ["Battle.net closed again", "Ubisoft Connect (from Bottles) closed again"] {
        let (_, g) = shown.iter().find(|(r, g)| g.text().starts_with(why) && r.left() < 900.0).expect(why);
        assert!(!g.elided && g.text().ends_with(" to see why."), "{}", g.text());
    }
}

/// The page of a game that a store app loads: how far it is, and that app; never Play, Install or a percentage
/// nobody gave.
#[test]
fn the_page_shows_how_far_a_store_app_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![fake_game(1, "Quest", Source::BattleNet)]);
    let mut ui = DesktopUi::new();
    ui.selected = Some(1);
    for (what, button, line) in [
        ("battlenet-going", "Show Battle.net", "Battle.net is downloading it: 51 %"),
        ("battlenet-stopped", "Show Battle.net", "Stopped (51 %). Open Battle.net to go on."),
        ("ea-paused", "Show the EA app", "Paused in the EA app (51 %, 12.8 GB of 25.1 GB)"),
        ("ubisoft-far", "Show Ubisoft Connect", "Ubisoft Connect is downloading it: 12.8 GB so far"),
    ] {
        st.pretend_download(1, what);
        let mut shown = vec![];
        for _ in 0..4 {
            shown = frame_with(&mut ui, &mut st, vec![]);
        }
        let texts: Vec<&str> = shown.iter().map(|(_, g)| g.text()).collect();
        for t in [button, line, "Experimental"] {
            assert!(texts.contains(&t), "{what}: {t}: {texts:#?}");
        }
        assert!(!texts.contains(&"Play") && !texts.contains(&"Install"), "{what}: {texts:#?}");
        let below = |t: &str| drawn_at(&shown, t).unwrap().top();
        assert!(below("Experimental") > below(line) && below(line) > below(button), "{what}");
    }
}
