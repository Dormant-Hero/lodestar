use super::*;
use crate::theme::parts::Part;

#[test]
fn closing_and_tray_settings_cycle() {
    use crate::config::WhenClosing;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let value = |st: &AppState, label: &str| {
        ControllerUi::launchers_items(st).into_iter().find(|i| i.label == label).and_then(|i| i.value).unwrap()
    };
    // No tray (tests never have one): automatic is "minimise while playing".
    assert_eq!(value(&st, "Closing Lodestar"), "Minimise while playing");
    assert_eq!(value(&st, "System tray icon"), "On");
    ui.menu_act(&mut st, Act::CycleCloseWhilePlaying, 0.0);
    assert_eq!(st.config.when_closing, Some(WhenClosing::Quit));
    ui.menu_act(&mut st, Act::CycleCloseWhilePlaying, 0.0);
    ui.menu_act(&mut st, Act::CycleCloseWhilePlaying, 0.0);
    assert_eq!(st.config.when_closing, Some(WhenClosing::TrayWhilePlaying), "wraps around");
    ui.menu_act(&mut st, Act::ToggleTrayIcon, 0.0);
    assert!(!st.config.tray_icon);
    assert_eq!(value(&st, "System tray icon"), "Off");
    // Saved.
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!((saved.when_closing, saved.tray_icon), (Some(WhenClosing::TrayWhilePlaying), false));
}

/// Settings → General has the app menu's row for an AppImage only, and it adds and removes the entry.
#[test]
fn the_app_menu_entry_in_controller_settings() {
    use crate::app_menu_app::{ADD, Do, REMOVE};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let rows = |st: &AppState| -> Vec<String> {
        let all = ControllerUi::settings_items(st, 0).into_iter();
        all.filter(|i| matches!(i.act, Some(Act::AppMenu(_)))).map(|i| i.label).collect()
    };
    ui.open_settings(&st, 0.0);
    assert!(rows(&st).is_empty(), "not an AppImage");
    st.app_menu.appimage = Some(dir.path().join("Lodestar.AppImage"));
    ui.open_settings(&st, 0.0);
    assert_eq!(rows(&st), [ADD]);
    ui.menu_act(&mut st, Act::AppMenu(Do::Add), 0.0);
    assert!(st.app_menu.places.own.join("lodestar.desktop").is_file());
    assert_eq!(rows(&st), [REMOVE]);
    ui.menu_act(&mut st, Act::AppMenu(Do::Remove), 0.0);
    assert!(!st.app_menu.places.own.join("lodestar.desktop").exists());
    assert_eq!(rows(&st), [ADD]);
}

#[test]
fn start_at_login_in_controller_settings() {
    use crate::autostart::{FILE, OpenIn, State};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let labels = |st: &AppState| -> Vec<(String, Option<String>)> {
        ControllerUi::settings_items(st, 0)
            .into_iter()
            .filter(|i| matches!(i.act, Some(Act::ToggleAutostart | Act::CycleAutostart | Act::ReplaceAutostart)))
            .map(|i| (i.label, i.value))
            .collect()
    };
    let row = |l: &str, v: &str| (l.to_string(), Some(v.to_string()));
    assert_eq!(labels(&st), vec![row("Start Lodestar when you log in", "Off")]);
    ui.menu_act(&mut st, Act::ToggleAutostart, 0.0);
    assert_eq!(st.autostart(), State::On(OpenIn::Desktop));
    assert_eq!(
        labels(&st),
        vec![row("Start Lodestar when you log in", "On"), row("At login, open in", "Desktop mode")]
    );
    // No tray in tests: desktop and controller mode only.
    ui.menu_act(&mut st, Act::CycleAutostart, 0.0);
    assert_eq!(st.autostart(), State::On(OpenIn::Controller));
    ui.menu_act(&mut st, Act::CycleAutostart, 0.0);
    assert_eq!(st.autostart(), State::On(OpenIn::Desktop));
    ui.menu_act(&mut st, Act::ToggleAutostart, 0.0);
    assert_eq!(st.autostart(), State::Off);
    // Someone else's entry: switching on keeps it and says so; Replace replaces it.
    std::fs::create_dir_all(dir.path().join("autostart")).unwrap();
    std::fs::write(dir.path().join("autostart").join(FILE), "[Desktop Entry]\nExec=mine\n").unwrap();
    ui.menu_act(&mut st, Act::ToggleAutostart, 0.0);
    assert_eq!(st.autostart(), State::Foreign);
    assert!(st.toasts.iter().any(|t| t.text.contains("didn't make")));
    assert_eq!(labels(&st).last().unwrap(), &("Replace it with Lodestar's".to_string(), None));
    ui.menu_act(&mut st, Act::ReplaceAutostart, 0.0);
    assert_eq!(st.autostart(), State::On(OpenIn::Desktop));
    // A test home: said under the switch, as in desktop mode.
    let notes = |st: &AppState| -> Vec<String> {
        ControllerUi::settings_items(st, 0).into_iter().filter(|i| i.info).filter_map(|i| i.value).collect()
    };
    assert!(!notes(&st).iter().any(|n| n == crate::autostart_app::TEST_HOME_NOTE));
    st.autostart.test_home = true;
    assert!(notes(&st).iter().any(|n| n == crate::autostart_app::TEST_HOME_NOTE));
}

#[test]
fn steam_settings_in_the_launchers_menu() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let value = |st: &AppState, label: &str| {
        ControllerUi::launchers_items(st).into_iter().find(|i| i.label == label).and_then(|i| i.value).unwrap()
    };
    assert_eq!(value(&st, "Minimise Steam while playing"), "On");
    assert_eq!(value(&st, "Close Steam when the game ends"), "Off");
    assert_eq!(value(&st, "Keep Steam for controllers"), "Off");
    ui.menu_act(&mut st, Act::ToggleHideSteam, 0.0);
    ui.menu_act(&mut st, Act::ToggleCloseSteam, 0.0);
    assert_eq!(value(&st, "Minimise Steam while playing"), "Off");
    assert_eq!(value(&st, "Close Steam when the game ends"), "On");
    // Keeping Steam for controllers turns closing it off.
    ui.menu_act(&mut st, Act::ToggleKeepSteam, 0.0);
    assert_eq!(value(&st, "Keep Steam for controllers"), "On");
    assert_eq!(value(&st, "Close Steam when the game ends"), "Off");
    let saved = crate::config::Config::load(&st.paths);
    assert!(
        !saved.launchers.hide_steam && saved.launchers.keep_steam_for_controller && !saved.launchers.close_steam_after
    );
}

#[test]
fn grid_and_carousel_steps() {
    let g = FocusKind::Grid { columns: 4 };
    assert_eq!(step(g, Nav::Right, 3, 10, 8, false), Some(4));
    assert_eq!(step(g, Nav::Down, 1, 10, 8, false), Some(5));
    assert_eq!(step(g, Nav::Down, 5, 10, 8, false), Some(9)); // partial last row
    assert_eq!(step(g, Nav::Down, 9, 10, 8, false), Some(9));
    assert_eq!(step(g, Nav::Up, 2, 10, 8, false), Some(2));
    assert_eq!(step(g, Nav::PageDown, 0, 10, 8, false), Some(8));
    let c = FocusKind::Carousel { vertical: false };
    assert_eq!(step(c, Nav::Left, 0, 5, 3, true), Some(4));
    assert_eq!(step(c, Nav::Left, 0, 5, 3, false), Some(0));
    assert_eq!(step(c, Nav::Up, 2, 5, 3, false), None);
    assert_eq!(step(FocusKind::List, Nav::Down, 4, 5, 3, false), Some(4));
    assert_eq!(step(FocusKind::List, Nav::Down, 0, 0, 3, false), None);
}

fn g(id: i64, name: &str) -> Game {
    Game { id, source: Source::Steam, source_id: id.to_string(), ..Game::blank(name) }
}

#[test]
fn letter_jumps() {
    let games =
        vec![g(1, "Alan Wake"), g(2, "Amnesia"), g(3, "Bastion"), g(4, "Celeste"), g(5, "Cuphead"), g(6, "2064")];
    let list = vec![5, 0, 1, 2, 3, 4]; // "2064" sorts first ('#')
    assert_eq!(jump_letter(&games, &list, 0, true), 1);
    assert_eq!(jump_letter(&games, &list, 1, true), 3);
    assert_eq!(jump_letter(&games, &list, 3, true), 4);
    assert_eq!(jump_letter(&games, &list, 5, true), 5);
    assert_eq!(jump_letter(&games, &list, 5, false), 4);
    assert_eq!(jump_letter(&games, &list, 4, false), 3);
    assert_eq!(jump_letter(&games, &list, 2, false), 1);
    assert_eq!(jump_letter(&games, &list, 1, false), 0);
    // An accented first letter belongs to its base letter.
    let games = vec![g(1, "Elden Ring"), g(2, "Élan Vital"), g(3, "Ōkami")];
    assert_eq!(letter_of(&games[1]), 'E');
    assert_eq!(jump_letter(&games, &[1, 0, 2], 0, true), 2);
}

fn lib_of(games: &[(i64, &str)]) -> Library {
    Library::new(games.iter().map(|&(id, n)| g(id, n)).collect())
}

fn open(ui: &mut ControllerUi, lib: &Library, key: &str) {
    ui.refresh_collections(lib);
    let i = ui.colls.iter().position(|c| c.collection.key() == key).expect("collection");
    ui.coll_sel = i;
    ui.coll_key = Some(key.into());
    ui.enter_collection(lib, i, 0.0);
}

fn sel_name(ui: &ControllerUi, lib: &Library) -> Option<String> {
    ui.sel_id().and_then(|id| lib.get(id)).map(|g| g.name.clone())
}

/// Lists, ids and selection always agree with the current library.
fn assert_consistent(ui: &ControllerUi, lib: &Library) {
    assert_eq!(ui.list.len(), ui.list_ids.len());
    for (&i, &id) in ui.list.iter().zip(&ui.list_ids) {
        assert_eq!(lib.games.get(i).map(|g| g.id), Some(id));
    }
    assert!(ui.list.is_empty() || ui.game_sel < ui.list.len());
    assert!(ui.colls.is_empty() || ui.coll_sel < ui.colls.len());
    assert!(ui.cur.is_none_or(|c| c < ui.colls.len()));
    for v in &ui.colls_games {
        assert!(v.iter().all(|&i| i < lib.games.len()));
    }
}

/// Regression: a rescan that removed games while a list was open indexed the new, shorter
/// `library.games` with the old list's indices and panicked.
#[test]
fn rescan_shrinking_library_under_open_list() {
    let mut lib = lib_of(&[(1, "Alpha"), (2, "Bravo"), (3, "Charlie")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "all");
    ui.game_sel = 2;
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"));
    lib.replace(vec![g(3, "Charlie")]);
    ui.refresh_list(&lib);
    assert_consistent(&ui, &lib);
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"));
    assert_eq!(ui.screen, Screen::Games);

    // The selected game itself disappears: the selection clamps to a game that exists.
    let mut lib2 = lib_of(&[(1, "Alpha"), (2, "Bravo"), (3, "Charlie"), (4, "Delta")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib2, "all");
    ui.game_sel = 3;
    lib2.replace(vec![g(1, "Alpha")]);
    ui.refresh_list(&lib2);
    assert_consistent(&ui, &lib2);
    assert_eq!(sel_name(&ui, &lib2).as_deref(), Some("Alpha"));

    // A search result list and the details page survive it too.
    let mut lib3 = lib_of(&[(1, "Alpha"), (2, "Alphabet"), (3, "Alpine")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib3, "all");
    ui.search = "alp".into();
    ui.refresh_list(&lib3);
    ui.game_sel = ui.list.len() - 1;
    let want = ui.sel_id();
    ui.screen = Screen::Details;
    lib3.replace(vec![g(3, "Alpine"), g(2, "Alphabet")]);
    ui.refresh_list(&lib3);
    assert_consistent(&ui, &lib3);
    if want.is_some_and(|id| lib3.get(id).is_some()) {
        assert_eq!(ui.sel_id(), want);
    }

    // Everything goes: back to the (empty) collections screen, nothing to index.
    lib3.replace(vec![]);
    ui.refresh_list(&lib3);
    assert_consistent(&ui, &lib3);
    assert!(ui.colls.is_empty() && ui.list.is_empty());
    assert_eq!(ui.screen, Screen::Collections);
    assert!(jump_letter(&lib3.games, &ui.list, ui.game_sel, true) == 0);
}

/// A search narrows the open collection and keeps its order (the chosen sort, or the
/// collection's own one); a new query starts at the top of the list.
#[test]
fn search_keeps_the_sort() {
    use crate::config::SortBy;
    let mut games = vec![g(1, "Doom"), g(2, "Doom Eternal"), g(3, "Final Doom"), g(4, "Quake")];
    for (g, (hours, played)) in games.iter_mut().zip([(1, 40), (30, 10), (5, 30), (50, 20)]) {
        g.playtime_secs = hours * 3600;
        g.last_played = Some(1_700_000_000 + played);
    }
    let lib = Library::new(games);
    let names = |ui: &ControllerUi| ui.list.iter().map(|&i| lib.games[i].name.as_str()).collect::<Vec<_>>();
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "all");
    ui.sort = Some(SortBy::Playtime);
    ui.search = "doom".into();
    ui.refresh_list(&lib);
    assert_eq!(names(&ui), ["Doom Eternal", "Final Doom", "Doom"]);
    assert_eq!(ui.game_sel, 0, "the top of the list, not the closest name further down");
    ui.descending = true;
    ui.refresh_list(&lib);
    assert_eq!(names(&ui), ["Doom", "Final Doom", "Doom Eternal"]);
    assert_eq!(ui.game_sel, 0, "reversed: the top of the list");
    // No sort picked: Recently played keeps its own order, newest first.
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "recent");
    ui.search = "doom".into();
    ui.refresh_list(&lib);
    assert_eq!(names(&ui), ["Doom", "Final Doom", "Doom Eternal"]);
    // A loose acronym match ("Dragon … Eternal … And … Doom") stays out while closer ones exist.
    let lib = lib_of(&[(1, "Dead Rising 2"), (2, "Dragon Eternal and Doom")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "all");
    ui.search = "dead".into();
    ui.refresh_list(&lib);
    let found: Vec<&str> = ui.list.iter().map(|&i| lib.games[i].name.as_str()).collect();
    assert_eq!(found, ["Dead Rising 2"]);
}

/// Changing or reversing the sort, or clearing a search, starts at the top of the list; a
/// library update keeps the selected game.
#[test]
fn a_new_order_starts_at_the_top() {
    use crate::config::SortBy;
    let mut lib = lib_of(&[(1, "Alpha"), (2, "Bravo"), (3, "Charlie"), (4, "Delta")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "all");
    ui.game_sel = 2;
    lib.update(1, |g| g.favorite = true);
    ui.refresh_list(&lib);
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"), "a library update keeps it");
    ui.sort = Some(SortBy::Name);
    ui.refresh_list(&lib);
    assert_eq!(ui.game_sel, 0, "a new sort");
    ui.game_sel = 2;
    ui.descending = true;
    ui.refresh_list(&lib);
    assert_eq!(ui.game_sel, 0, "reversed");
    ui.search = "a".into();
    ui.refresh_list(&lib);
    ui.game_sel = 1;
    ui.search.clear();
    ui.refresh_list(&lib);
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Delta"), "a cleared search: the top");
}

/// A rescan that adds a game sorting first and reorders `library.games` keeps the same
/// game (and collection) selected.
#[test]
fn selection_survives_rescan_adding_and_reordering() {
    let mut lib = lib_of(&[(1, "Bravo"), (2, "Charlie"), (3, "Delta")]);
    let mut ui = ControllerUi::new();
    open(&mut ui, &lib, "all");
    ui.game_sel = 1;
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"));
    lib.replace(vec![g(3, "Delta"), g(9, "Alpha"), g(1, "Bravo"), g(2, "Charlie")]);
    ui.refresh_list(&lib);
    assert_consistent(&ui, &lib);
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"));
    assert_eq!(ui.cur_key().as_deref(), Some("all"));

    // A new collection appearing before the open one keeps the open one by key.
    let mut fav = g(5, "Echo");
    fav.favorite = true;
    let mut games = lib.games.clone();
    games.push(fav);
    lib.replace(games);
    ui.refresh_list(&lib);
    assert_consistent(&ui, &lib);
    assert_eq!(ui.cur_key().as_deref(), Some("all"));
    assert_eq!(ui.colls[ui.coll_sel].collection.key(), "all");
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Charlie"));
}

/// Hidden games can be found again: the Hidden Games collection lists them (and only
/// them) while "Show hidden games" is on, and disappears when it is turned off.
#[test]
fn hidden_games_collection() {
    let mut games = vec![g(1, "Alpha"), g(2, "Bravo"), g(3, "Charlie")];
    games[1].hidden = true;
    let mut lib = Library::new(games);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&lib);
    let hkey = hidden_collection().key();
    assert!(ui.colls.iter().all(|c| c.collection.key() != hkey));
    ui.show_hidden = true;
    open(&mut ui, &lib, &hkey);
    assert!(ui.cur_is_hidden());
    assert_eq!(ui.colls[ui.cur.unwrap()].name, "Hidden Games");
    assert_eq!(sel_name(&ui, &lib).as_deref(), Some("Bravo"));
    assert_eq!(ui.list.len(), 1);
    // Unhide: the list empties, then the collection goes and the UI falls back.
    lib.update(2, |g| g.hidden = false);
    ui.refresh_list(&lib);
    assert_consistent(&ui, &lib);
    assert!(ui.cur.is_none());
    assert_eq!(ui.screen, Screen::Collections);
    // Off again: no Hidden collection even with hidden games.
    lib.update(1, |g| g.hidden = true);
    ui.show_hidden = false;
    ui.refresh_list(&lib);
    assert!(ui.colls.iter().all(|c| c.collection.key() != hkey));
}

#[test]
fn button_prompts_setting_cycles_and_wins_over_detection() {
    use crate::config::ButtonPrompts;
    use crate::input::ButtonStyle;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let value = |st: &AppState, ui: &ControllerUi| {
        let _ = ui;
        ControllerUi::settings_items(st, 1)
            .into_iter()
            .find(|i| i.label == "Button prompts")
            .and_then(|i| i.value)
            .unwrap()
    };
    assert_eq!(st.config.controller.button_prompts, ButtonPrompts::Auto);
    // Automatic names what it picked (whatever pad this machine has, if any).
    assert!(value(&st, &ui).starts_with("Automatic ("), "{}", value(&st, &ui));
    for (want, style) in [
        (ButtonPrompts::Xbox, ButtonStyle::Xbox),
        (ButtonPrompts::PlayStation, ButtonStyle::PlayStation),
        (ButtonPrompts::Nintendo, ButtonStyle::Nintendo),
    ] {
        ui.menu_act(&mut st, Act::CycleButtonPrompts, 0.0);
        assert_eq!(st.config.controller.button_prompts, want);
        assert_eq!(st.prompts().style, style, "manual choice wins");
        assert_eq!(value(&st, &ui), want.label());
    }
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!(saved.controller.button_prompts, ButtonPrompts::Nintendo);
    // Swap moves confirm to the east button: Nintendo calls that one A.
    ui.menu_act(&mut st, Act::ToggleSwapAb, 0.0);
    assert_eq!(st.prompts().name(Button::A), "A");
    ui.menu_act(&mut st, Act::CycleButtonPrompts, 0.0);
    assert_eq!(st.config.controller.button_prompts, ButtonPrompts::Auto);
}

#[test]
fn keyboard_prompts_follow_the_device_in_use_only_when_on() {
    use crate::input::ButtonStyle;
    use crate::ui::controller::settings::KEYBOARD_PROMPTS;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let pad = st.pad_prompts().style;
    let value = |st: &AppState| {
        ControllerUi::settings_items(st, 1).into_iter().find(|i| i.label == KEYBOARD_PROMPTS).and_then(|i| i.value)
    };
    // Off (the default): the keyboard changes nothing.
    assert_eq!(value(&st).as_deref(), Some("Off"));
    st.last_device.frame(false, true);
    assert_eq!(st.prompts().style, pad);
    // On, from the settings page: keys while the keyboard is in use, the pad from its first press.
    ui.menu_act(&mut st, Act::Setting(menu::Setting::KeyboardPrompts), 0.0);
    assert!(crate::config::Config::load(&st.paths).controller.prompts_follow_input, "saved");
    assert_eq!(value(&st).as_deref(), Some("On"));
    assert_eq!(st.prompts().style, ButtonStyle::Keyboard);
    assert_eq!(st.prompts().name(Button::A), "Enter");
    // The Button prompts line keeps naming the pad's style.
    assert!(
        !ControllerUi::button_prompts_value(&st).contains("Keyboard"),
        "{}",
        ControllerUi::button_prompts_value(&st)
    );
    st.last_device.frame(true, false);
    assert_eq!(st.prompts().style, pad);
    // Swapped confirm / back is a pad matter: Enter still confirms.
    ui.menu_act(&mut st, Act::ToggleSwapAb, 0.0);
    st.last_device.frame(false, true);
    assert_eq!(st.prompts().name(Button::A), "Enter");
    assert_eq!(st.prompts().name(Button::B), "Esc");
}

fn emulated(id: i64, name: &str, platform: &str) -> Game {
    Game {
        source: Source::Emulator,
        emu: Some(EmuRef { platform: platform.into(), emulator: "pcsx2".into(), ..Default::default() }),
        ..g(id, name)
    }
}

/// Consoles get their own collections after the sources, named without the maker.
#[test]
fn console_collections() {
    let lib = Library::new(vec![
        g(1, "Celeste"),
        emulated(2, "Tekken 5", "sony_playstation2"),
        emulated(3, "Gran Turismo 4", "sony_playstation2"),
        emulated(4, "Metroid Prime", "nintendo_gamecube"),
        emulated(5, "Mario Kart 8", "nintendo_wiiu"),
    ]);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&lib);
    let keys: Vec<String> = ui.colls.iter().map(|c| c.collection.key()).collect();
    let pos = |k: &str| keys.iter().position(|x| x == k).unwrap_or_else(|| panic!("{k} in {keys:?}"));
    // One PC game: no Steam collection of its own, but PC Games (there are emulated games too).
    assert!(!keys.iter().any(|k| k == "steam"), "{keys:?}");
    assert!(pos("pc") < pos("emulator") && pos("emulator") < pos("platform:nintendo_gamecube"));
    assert!(pos("platform:nintendo_gamecube") < pos("platform:nintendo_wiiu"));
    assert!(pos("platform:nintendo_wiiu") < pos("platform:sony_playstation2"));
    let item = |k: &str| &ui.colls[pos(k)];
    assert_eq!(item("platform:nintendo_gamecube").name, "GameCube");
    assert_eq!(item("platform:nintendo_wiiu").name, "Wii U");
    assert_eq!(
        (item("platform:sony_playstation2").name.as_str(), item("platform:sony_playstation2").count),
        ("PlayStation 2", 2)
    );
    // Short names stay whole when the maker is part of the name.
    assert_eq!(console_label("nintendo_switch"), "Switch");
    assert_eq!(console_label("unknown_console"), "unknown_console");
}

#[test]
fn emulated_games_quick_menu() {
    use crate::emulation::detect::{Emulator, InstallKind};
    use crate::emulation::registry::Registry;
    let pcsx2 = Emulator {
        id: "pcsx2".into(),
        def: "pcsx2".into(),
        name: "PCSX2".into(),
        kind: InstallKind::Flatpak { app_id: "net.pcsx2.PCSX2".into() },
        how: "Flatpak".into(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: false,
        blocked: false,
        missing: false,
        problem: None,
        replaces: vec![],
        launcher: None,
    };
    let reg = Registry {
        emulators: vec![pcsx2],
        config: crate::config::EmulationConfig::detect_nothing(),
        home: "/nonexistent".into(),
    };
    let game = emulated(2, "Tekken 5", "sony_playstation2");
    let labels = |reg: Option<&Registry>, g: &Game| -> Vec<(String, Option<Act>)> {
        super::emu::quick_items(reg, g, &reg.map(|r| r.config.clone()).unwrap_or_default())
            .into_iter()
            .map(|i| (i.label, i.act))
            .collect()
    };
    assert_eq!(
        labels(Some(&reg), &game),
        vec![
            ("Play in a window".to_string(), Some(Act::PlayWindowed(2))),
            ("PCSX2 settings…".to_string(), Some(Act::OpenEmulator(2))),
        ]
    );
    // A console no found emulator runs (scanned with one that isn't there), no registry yet, or
    // not emulated: nothing.
    let mut other = emulated(3, "Mario Kart 8", "nintendo_wiiu");
    other.emu.as_mut().unwrap().emulator = "cemu".into();
    assert!(labels(Some(&reg), &other).is_empty());
    assert!(labels(None, &game).is_empty());
    assert!(labels(Some(&reg), &g(1, "Celeste")).is_empty());
    assert_eq!(super::emu::source_label(&game), "Sony PlayStation 2");
    assert_eq!(super::emu::source_label(&g(1, "Celeste")), "Steam");
    // Without a registry the actions say what is missing instead of starting anything.
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![game]);
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::OpenEmulator(2), 0.0);
    ui.menu_act(&mut st, Act::PlayWindowed(2), 0.0);
}

#[test]
fn play_with_is_offered_when_the_emulator_added_by_hand_cannot_start_yet() {
    let mut reg = crate::emu_app::tests::gba_registry();
    reg.emulators[1].blocked = true;
    let g = crate::emu_app::tests::gba_game();
    let labels: Vec<String> =
        super::emu::quick_items(Some(&reg), &g, &reg.config).into_iter().map(|i| i.label).collect();
    assert!(labels.contains(&"Play with…".to_string()), "{labels:?}");
    assert!(labels.contains(&"mGBA settings…".to_string()), "{labels:?}");
}

#[test]
fn controller_mode_shows_and_sets_the_console_emulator_desktop_mode_uses() {
    let reg = crate::emu_app::tests::gba_registry();
    let mut game = crate::emu_app::tests::gba_game();
    game.source = Source::Emulator;
    let pf = "nintendo_gameboyadvance";
    let item = |cfg: &crate::config::EmulationConfig| {
        super::emu::quick_items(Some(&reg), &game, cfg)
            .into_iter()
            .find(|i| i.act == Some(Act::ConsoleEmulatorMenu(7)))
            .map(|i| (i.label, i.value.unwrap_or_default()))
    };
    // Nothing picked: SkyEmu, added by hand, is what the console uses.
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    assert_eq!(
        item(&st.config.emulation),
        Some(("Emulator for Game Boy Advance games".to_string(), "SkyEmu (automatic)".to_string()))
    );
    // The list: automatic, then every emulator for the console, the one added by hand too.
    let rows = |saved: Option<&str>| -> Vec<(String, String)> {
        super::emu::console_items(&reg, 7, pf, saved)
            .into_iter()
            .map(|i| (i.label, i.value.unwrap_or_default()))
            .collect()
    };
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        rows(None),
        [
            s("SkyEmu (automatic)", "Current"),
            s("mGBA — installed program · Default", ""),
            s("SkyEmu — installed program · Default", ""),
        ]
    );
    // Picking SkyEmu saves the very setting desktop mode reads (Settings → Emulation).
    st.library.replace(vec![game.clone()]);
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::SetConsoleEmulator(7, Some("skyemu/default".into())), 0.0);
    let saved = st.config.emulation.platform_emulator.get(pf).cloned();
    assert_eq!(saved.as_deref(), Some("skyemu/default"));
    assert_eq!(item(&st.config.emulation).map(|x| x.1).as_deref(), Some("SkyEmu"));
    assert_eq!(rows(saved.as_deref())[2], s("SkyEmu — installed program · Default", "Current"));
    let mut both = reg.clone();
    both.config.platform_emulator = st.config.emulation.platform_emulator.clone();
    let e = game.emu.clone().unwrap();
    assert_eq!(
        crate::emulation::registry::choose_for(&both, Some(&game), &e).map(|(x, _)| x.id).as_deref(),
        Some("skyemu"),
        "Play uses it"
    );
    // mGBA, then back to automatic.
    ui.menu_act(&mut st, Act::SetConsoleEmulator(7, Some("mgba/default".into())), 0.0);
    assert_eq!(st.config.emulation.platform_emulator.get(pf).map(String::as_str), Some("mgba/default"));
    assert_eq!(item(&st.config.emulation).map(|x| x.1).as_deref(), Some("mGBA"));
    ui.menu_act(&mut st, Act::SetConsoleEmulator(7, None), 0.0);
    assert!(!st.config.emulation.platform_emulator.contains_key(pf));
}

/// The console line's value, the picker line marked Current and the emulator Play uses, for a
/// saved console choice.
fn console_choice_everywhere(saved: &str) -> (String, String, String) {
    let mut reg = crate::emu_app::tests::gba_registry();
    let pf = "nintendo_gameboyadvance";
    reg.config.platform_emulator.insert(pf.into(), saved.into());
    let game = crate::emu_app::tests::gba_game();
    let value = super::emu::quick_items(Some(&reg), &game, &reg.config)
        .into_iter()
        .find(|i| i.act == Some(Act::ConsoleEmulatorMenu(7)))
        .and_then(|i| i.value)
        .unwrap_or_default();
    let current = super::emu::console_items(&reg, 7, pf, Some(saved))
        .into_iter()
        .find(|i| i.value.as_deref() == Some("Current"))
        .map(|i| i.label)
        .unwrap_or_default();
    let e = game.emu.clone().unwrap();
    let play = crate::emulation::registry::choose_for(&reg, Some(&game), &e).map(|(x, _)| x.name).unwrap_or_default();
    (value, current, play)
}

#[test]
fn a_console_choice_whose_profile_is_gone_shows_the_emulator_play_uses() {
    let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    // The profile went (a RetroArch core uninstalled, a profile deleted): Play uses the
    // emulator's best profile for the console, and controller mode says that emulator.
    assert_eq!(console_choice_everywhere("mgba/gone"), s("mGBA", "mGBA — installed program · Default", "mGBA"));
    // Saved without a profile: the emulator's first profile for the console.
    assert_eq!(console_choice_everywhere("skyemu"), s("SkyEmu", "SkyEmu — installed program · Default", "SkyEmu"));
    // The emulator itself is gone: its games start with the automatic one, and both modes say so.
    assert_eq!(console_choice_everywhere("ghost/default"), s("SkyEmu (automatic)", "SkyEmu (automatic)", "SkyEmu"));
}

#[test]
fn the_registry_published_after_a_console_pick_has_the_new_emulator() {
    use crate::emulation::registry;
    let old = crate::emu_app::tests::gba_registry();
    let game = crate::emu_app::tests::gba_game();
    let mut cfg = old.config.clone();
    assert!(crate::emu_app::set_console_emulator(&mut cfg, "nintendo_gameboyadvance", Some("mgba/default".into())));
    let settings_line = |reg: &registry::Registry| -> Vec<String> {
        super::emu::quick_items(Some(reg), &game, &cfg)
            .into_iter()
            .map(|i| i.label)
            .filter(|l| l.ends_with("settings…"))
            .collect()
    };
    // Until detection is done the old registry still says SkyEmu: the game's menu and Play
    // would use it.
    assert_eq!(settings_line(&old), ["SkyEmu settings…"]);
    let new = registry::with_console_choices(&old, &cfg);
    assert_eq!(settings_line(&new), ["mGBA settings…"]);
    let e = game.emu.clone().unwrap();
    assert_eq!(registry::choose_for(&new, Some(&game), &e).map(|(x, _)| x.id).as_deref(), Some("mgba"));
}

#[test]
fn a_console_pick_in_controller_mode_is_published_at_once() {
    use crate::emulation::registry;
    let reg = crate::emu_app::tests::gba_registry();
    let game = crate::emu_app::tests::gba_game();
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![game.clone()]);
    let mut ui = ControllerUi::new();
    let mut published = None;
    let pick = || Some("mgba/default".to_string());
    super::emu::set_console_emulator_with(&mut ui, &mut st, Some(&reg), 7, pick(), |cfg| {
        published = Some(registry::with_console_choices(&reg, cfg));
    });
    let new = published.expect("published");
    let e = game.emu.clone().unwrap();
    assert_eq!(registry::choose_for(&new, Some(&game), &e).map(|(x, _)| x.id).as_deref(), Some("mgba"));
    // The same pick again changes nothing and publishes nothing.
    let mut again = false;
    super::emu::set_console_emulator_with(&mut ui, &mut st, Some(&reg), 7, pick(), |_| again = true);
    assert!(!again);
}

#[test]
fn a_console_pick_in_controller_mode_publishes_the_registry_play_reads() {
    use crate::emulation::registry;
    const NAME: &str = "ui::controller::tests::a_console_pick_in_controller_mode_publishes_the_registry_play_reads";
    // It publishes the registry every part of the app reads: alone, so no other test sees it.
    if !crate::test_support::alone(NAME) {
        crate::test_support::run_alone(NAME).unwrap_or_else(|out| panic!("{out}"));
        return;
    }
    registry::publish(crate::emu_app::tests::gba_registry());
    let game = crate::emu_app::tests::gba_game();
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![game.clone()]);
    let mut ui = ControllerUi::new();
    let reg = registry::current();
    super::emu::set_console_emulator(&mut ui, &mut st, reg.as_deref(), 7, Some("mgba/default".into()));
    let now = registry::current().unwrap();
    let e = game.emu.clone().unwrap();
    assert_eq!(registry::choose_for(&now, Some(&game), &e).map(|(x, _)| x.id).as_deref(), Some("mgba"));
}

#[test]
fn play_with_opens_on_the_emulator_play_uses_now() {
    let reg = crate::emu_app::tests::gba_registry();
    let mut game = crate::emu_app::tests::gba_game();
    // Its own choice: the first line goes back to automatic (SkyEmu), mGBA is what Play uses.
    game.edits.emulator = Some("mgba".into());
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![game]);
    let mut ui = ControllerUi::new();
    super::emu::open_play_with(&mut ui, &mut st, Some(&reg), 7, 0.0);
    let m = ui.menus.last().expect("Play with is open");
    assert_eq!(m.items[0].act, Some(Act::PlayWithAutomatic(7)));
    let at = &m.items[m.sel];
    assert_eq!((at.label.as_str(), at.value.as_deref()), ("mGBA — installed program · Default", Some("Current")));
}

/// The GBA test registry with SkyEmu's program at `program`, and a state with the GBA game.
fn gba_state(dir: &std::path::Path, program: &std::path::Path) -> (crate::emulation::registry::Registry, AppState) {
    let mut reg = crate::emu_app::tests::gba_registry();
    reg.emulators[1].kind = crate::emulation::detect::InstallKind::Binary { path: program.into() };
    let mut st = AppState::for_test(dir);
    st.library.replace(vec![crate::emu_app::tests::gba_game()]);
    (reg, st)
}

fn last_toast(st: &AppState) -> (String, bool) {
    st.toasts.last().map(|t| (t.text.clone(), t.error)).unwrap_or_default()
}

#[test]
fn a_on_a_console_emulator_that_cannot_start_allows_it_or_says_why() {
    use std::os::unix::fs::PermissionsExt;
    let pf = "nintendo_gameboyadvance";
    let pick = || Some("skyemu/default".to_string());
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("SkyEmu");
    crate::test_support::write_file(&program, "");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (mut reg, mut st) = gba_state(dir.path(), &program);
    let mut ui = ControllerUi::new();
    // Its program is gone: says where it was expected, and nothing is saved.
    reg.emulators[1].missing = true;
    let help = |reg: &crate::emulation::registry::Registry| {
        super::emu::console_items(reg, 7, pf, None).into_iter().find(|i| i.label.starts_with("SkyEmu —")).unwrap()
    };
    assert_eq!(help(&reg).value.as_deref(), Some("Program not found"));
    super::emu::set_console_emulator(&mut ui, &mut st, Some(&reg), 7, pick());
    let (text, error) = last_toast(&st);
    assert!(error && text.contains(&format!("isn't at {} any more", program.display())), "{text}");
    assert!(!st.config.emulation.platform_emulator.contains_key(pf));
    // Not allowed to run yet: A allows it (the user asked for it) and picks it.
    reg.emulators[1].missing = false;
    reg.emulators[1].blocked = true;
    let item = help(&reg);
    assert_eq!(item.value.as_deref(), Some("Not allowed to run"));
    assert!(item.help.as_deref().is_some_and(|h| h.contains("A allows it to run")), "{:?}", item.help);
    super::emu::set_console_emulator(&mut ui, &mut st, Some(&reg), 7, pick());
    assert!(std::fs::metadata(&program).unwrap().permissions().mode() & 0o100 != 0, "allowed to run");
    assert_eq!(st.config.emulation.platform_emulator.get(pf).map(String::as_str), Some("skyemu/default"));
    // When it can't be allowed (here: a screenshot run), nothing is saved.
    st.config.emulation.platform_emulator.clear();
    st.no_launch = true;
    super::emu::set_console_emulator(&mut ui, &mut st, Some(&reg), 7, pick());
    assert!(last_toast(&st).0.starts_with("Skipped (screenshot run)"), "{:?}", last_toast(&st));
    assert!(!st.config.emulation.platform_emulator.contains_key(pf));
}

#[test]
fn a_on_a_play_with_emulator_that_cannot_start_says_why_and_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // Not there: allowing it fails, and Play doesn't start the game with something else.
    let program = dir.path().join("gone").join("SkyEmu");
    let (mut reg, mut st) = gba_state(dir.path(), &program);
    let mut ui = ControllerUi::new();
    reg.emulators[1].missing = true;
    super::emu::open_play_with(&mut ui, &mut st, Some(&reg), 7, 0.0);
    let line = ui.menus.last().unwrap().items.iter().find(|i| i.label.starts_with("SkyEmu —")).cloned().unwrap();
    assert_eq!(line.value.as_deref(), Some("Program not found"));
    super::emu::play_with(&mut ui, &mut st, Some(&reg), 7, "skyemu", "default");
    let (text, error) = last_toast(&st);
    assert!(error && text.contains("isn't at") && text.contains("Settings → Emulation"), "{text}");
    assert_eq!(ui.menus.len(), 1, "the list stays open to pick another");
    assert!(st.switch.play_with.is_none(), "nothing started");
    // Not allowed to run yet, and allowing it fails: says why, nothing starts.
    reg.emulators[1].missing = false;
    reg.emulators[1].blocked = true;
    super::emu::play_with(&mut ui, &mut st, Some(&reg), 7, "skyemu", "default");
    let (text, error) = last_toast(&st);
    assert!(error && text.starts_with("Couldn't allow SkyEmu to run"), "{text}");
    assert!(st.switch.play_with.is_none(), "nothing started");
    assert!(st.library.get(7).unwrap().edits.emulator.is_none(), "nothing saved for the game");
}

#[test]
fn an_emulator_that_cannot_start_says_why_in_both_lists_and_starts_nothing() {
    let pf = "nintendo_gameboyadvance";
    let dir = tempfile::tempdir().unwrap();
    let (mut reg, mut st) = gba_state(dir.path(), &dir.path().join("SkyEmu"));
    let mut ui = ControllerUi::new();
    // Steam's runtime for it isn't installed.
    reg.emulators[1].problem = Some(crate::emulation::detect::Problem::NeedsSteamRuntime {
        label: "Steam Linux Runtime 3.0",
        appid: 1_628_350,
    });
    let why =
        "Needs Steam Linux Runtime 3.0, which isn't installed. Start SkyEmu once from Steam and Steam installs it.";
    let line =
        super::emu::console_items(&reg, 7, pf, None).into_iter().find(|i| i.label.starts_with("SkyEmu —")).unwrap();
    assert_eq!((line.value.as_deref(), line.help.as_deref()), (Some("Can't start yet"), Some(why)));
    super::emu::open_play_with(&mut ui, &mut st, Some(&reg), 7, 0.0);
    let line = ui.menus.last().unwrap().items.iter().find(|i| i.label.starts_with("SkyEmu —")).cloned().unwrap();
    assert_eq!((line.value.as_deref(), line.help.as_deref()), (Some("Can't start yet"), Some(why)));
    // A on it: says why; nothing starts, nothing is saved.
    super::emu::play_with(&mut ui, &mut st, Some(&reg), 7, "skyemu", "default");
    let (text, error) = last_toast(&st);
    assert!(error && text.contains("needs Steam Linux Runtime 3.0"), "{text}");
    assert!(st.switch.play_with.is_none(), "nothing started");
    super::emu::set_console_emulator(&mut ui, &mut st, Some(&reg), 7, Some("skyemu/default".into()));
    assert!(!st.config.emulation.platform_emulator.contains_key(pf));
}

#[test]
fn the_console_picker_lists_one_copy_of_an_emulator_as_desktop_mode_does() {
    let pf = "nintendo_gameboyadvance";
    let mut reg = crate::emu_app::tests::gba_registry();
    // An old mGBA kept next to the one in use.
    let mut old = reg.emulators[0].clone();
    (old.id, old.kind) =
        ("mgba-2".into(), crate::emulation::detect::InstallKind::Binary { path: "/e/mGBA_old/mgba-qt".into() });
    reg.emulators.push(old);
    let labels = |reg: &crate::emulation::registry::Registry, saved: Option<&str>| -> Vec<(String, String)> {
        super::emu::console_items(reg, 7, pf, saved)
            .into_iter()
            .map(|i| (i.label, i.value.unwrap_or_default()))
            .collect()
    };
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        labels(&reg, None),
        [
            s("SkyEmu (automatic)", "Current"),
            s("mGBA — installed program · Default", ""),
            s("SkyEmu — installed program · Default", ""),
        ]
    );
    assert!(!crate::emu_app::main_copies(&reg).contains("mgba-2"));
    // The old copy picked for the console while the other one runs Game Boy games: it is
    // listed too, saying its folder (desktop mode adds it the same way).
    reg.config.platform_emulator.insert(pf.into(), "mgba-2/default".into());
    assert_eq!(
        labels(&reg, Some("mgba-2/default")),
        [
            s("SkyEmu (automatic)", ""),
            s("mGBA — installed program · Default", ""),
            s("SkyEmu — installed program · Default", ""),
            s("mGBA — mGBA_old · Default", "Current"),
        ]
    );
}

#[test]
fn the_console_picker_names_an_emulator_with_copies_as_its_line_does() {
    let pf = "nintendo_gameboyadvance";
    let mut reg = crate::emu_app::tests::gba_registry();
    let mut old = reg.emulators[0].clone();
    (old.id, old.kind) =
        ("mgba-2".into(), crate::emulation::detect::InstallKind::Binary { path: "/e/mGBA_old/mgba-qt".into() });
    reg.emulators.push(old);
    // mGBA picked for the console: the game's menu names it as its line in the picker does, not
    // by the folder of a copy that isn't listed.
    let mut game = crate::emu_app::tests::gba_game();
    game.source = Source::Emulator;
    let mut cfg = reg.config.clone();
    cfg.platform_emulator.insert(pf.into(), "mgba/default".into());
    let value = super::emu::quick_items(Some(&reg), &game, &cfg)
        .into_iter()
        .find(|i| i.act == Some(Act::ConsoleEmulatorMenu(7)))
        .and_then(|i| i.value);
    assert_eq!(value.as_deref(), Some("mGBA"));
    // mGBA as the automatic one (no SkyEmu): "mGBA (automatic)", as its line says "mGBA — …".
    reg.emulators.retain(|e| e.id != "skyemu");
    let labels: Vec<String> = super::emu::console_items(&reg, 7, pf, None).into_iter().map(|i| i.label).collect();
    assert_eq!(labels, ["mGBA (automatic)", "mGBA — installed program · Default"]);
}

#[test]
fn the_settings_line_names_the_consoles_emulator_as_the_line_above_does() {
    let pf = "nintendo_gameboyadvance";
    let mut reg = crate::emu_app::tests::gba_registry();
    let mut old = reg.emulators[0].clone();
    (old.id, old.kind) =
        ("mgba-2".into(), crate::emulation::detect::InstallKind::Binary { path: "/e/mGBA_old/mgba-qt".into() });
    reg.emulators.push(old);
    let mut game = crate::emu_app::tests::gba_game();
    game.source = Source::Emulator;
    let lines = |reg: &crate::emulation::registry::Registry, cfg: &crate::config::EmulationConfig| -> Vec<String> {
        super::emu::quick_items(Some(reg), &game, cfg)
            .into_iter()
            .filter(|i| i.act == Some(Act::ConsoleEmulatorMenu(7)) || i.act == Some(Act::OpenEmulator(7)))
            .map(|i| format!("{}: {}", i.label, i.value.unwrap_or_default()))
            .collect()
    };
    // Picked for the console.
    let mut cfg = reg.config.clone();
    cfg.platform_emulator.insert(pf.into(), "mgba/default".into());
    let reg_picked = crate::emulation::registry::with_console_choices(&reg, &cfg);
    assert_eq!(lines(&reg_picked, &cfg), ["Emulator for Game Boy Advance games: mGBA", "mGBA settings…: "]);
    // The automatic one, with a copy too.
    let mut sky = reg.emulators.iter().find(|e| e.id == "skyemu").unwrap().clone();
    (sky.id, sky.kind) =
        ("skyemu-2".into(), crate::emulation::detect::InstallKind::Binary { path: "/e/SkyEmu_old/SkyEmu".into() });
    reg.emulators.push(sky);
    let cfg = reg.config.clone();
    assert_eq!(lines(&reg, &cfg), ["Emulator for Game Boy Advance games: SkyEmu (automatic)", "SkyEmu settings…: "]);
}

#[test]
fn the_console_picker_is_left_out_when_one_emulator_runs_the_console() {
    let mut reg = crate::emu_app::tests::gba_registry();
    reg.emulators.truncate(1);
    let g = crate::emu_app::tests::gba_game();
    let acts: Vec<Option<Act>> =
        super::emu::quick_items(Some(&reg), &g, &reg.config).into_iter().map(|i| i.act).collect();
    assert!(!acts.contains(&Some(Act::ConsoleEmulatorMenu(7))), "{acts:?}");
}

#[test]
fn clock_corner_follows_the_view_on_screen() {
    use crate::theme::ViewKind;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Fullscreen");
    st.config.controller.show_clock = true;
    st.config.controller.show_battery = true;
    let clock = |st: &AppState, v| settings::status_text(st, None, v);
    // Its home / grid pages draw a clock: the corner leaves the time to them.
    assert_eq!(clock(&st, Some(ViewKind::Home)), None);
    assert_eq!(clock(&st, Some(ViewKind::Games)), None);
    // The built-in details page (no theme view) and the empty library show the corner's clock.
    assert!(clock(&st, None).is_some_and(|t| t.contains(':')));
    // Classic draws its clock on the collections screen only; its game list was laid out
    // without one (the corner holds "1 / 30"), so the corner stays empty there too.
    st.use_theme(Part::Controller, "Classic");
    assert_eq!(clock(&st, Some(ViewKind::Collections)), None);
    assert_eq!(clock(&st, Some(ViewKind::Games)), None);
    // The battery: every built-in theme shows it next to its clock (so the corner never
    // doubles it or covers the theme's top-right corner); the built-in details page gets it in
    // the corner.
    for t in ["Lodestar", "Shelf", "Classic", "Fullscreen"] {
        st.use_theme(Part::Controller, t);
        assert_eq!(settings::status_text(&st, Some((80, false)), Some(ViewKind::Collections)), None, "{t}");
    }
    let with_battery = settings::status_text(&st, Some((80, false)), None).unwrap();
    assert!(with_battery.contains("Battery 80 %"), "{with_battery}");
    st.config.controller.show_clock = false;
    st.config.controller.show_battery = false;
    assert_eq!(settings::status_text(&st, Some((80, false)), None), None);
}

#[test]
fn controller_theme_list_has_no_desktop_only_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::for_test(dir.path());
    let names: Vec<String> = ControllerUi::theme_items(&st).into_iter().map(|i| i.label).collect();
    for n in ["Lodestar", "Shelf", "Classic", "Fullscreen"] {
        assert!(names.iter().any(|x| x == n), "{n} missing from {names:?}");
    }
    assert!(!names.iter().any(|x| x == "Lodestar Ambient"), "identical to Lodestar in controller mode: {names:?}");
}

/// Controller mode set to a desktop-only theme before the pickers were split keeps it, marked
/// as the current one; it goes once another theme is picked.
#[test]
fn controller_theme_list_keeps_a_desktop_only_theme_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar Ambient");
    let items = ControllerUi::theme_items(&st);
    let ambient = items.iter().find(|i| i.label == "Lodestar Ambient").expect("the theme in use is listed");
    assert_eq!(ambient.value.as_deref(), Some("Current"));
    st.use_theme(Part::Controller, "Lodestar");
    assert!(!ControllerUi::theme_items(&st).iter().any(|i| i.label == "Lodestar Ambient"));
}

/// A choice saved in other case is the theme in use: the menu calls it Current.
#[test]
fn controller_theme_list_knows_a_choice_saved_in_other_case() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.controller.theme = "meridian".into();
    st.controller_theme = st.themes.load("meridian");
    let items = ControllerUi::theme_items(&st);
    let current: Vec<&str> =
        items.iter().filter(|i| i.value.as_deref() == Some("Current")).map(|i| i.label.as_str()).collect();
    assert_eq!(current, ["Meridian"]);
}

/// A controller theme whose files are broken ("mine"), saved as controller mode's choice and
/// drawn as Lodestar, as at start.
fn with_a_broken_controller_theme(dir: &std::path::Path) -> AppState {
    let mut st = AppState::for_test(dir);
    let theme = st.themes.themes_dir().join("mine");
    crate::test_support::write_file(&theme.join("theme.toml"), "[theme]\nname = \"Mine\"\n");
    st.themes.refresh();
    std::fs::write(theme.join("theme.toml"), "this is = = not toml").unwrap();
    st.config.controller.theme = "mine".into();
    st.controller_theme = st.themes.load("mine");
    assert_eq!(st.controller_theme.key, "Lodestar");
    st
}

/// Picking theme colours in controller mode while its saved theme fails to load keeps that
/// theme as the choice.
#[test]
fn theme_colours_keep_a_saved_theme_that_fails_to_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = with_a_broken_controller_theme(dir.path());
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::SchemeMenu, 0.0);
    ui.menu_act(&mut st, Act::SetScheme(Some("dark".into())), 0.0);
    assert_eq!(st.config.controller.theme, "mine");
    assert_eq!(st.config.controller.color_scheme.as_deref(), Some("dark"));
    assert_eq!(st.controller_theme.key, "Lodestar", "drawn in its place");
}

/// Picking a theme that can't be loaded in the theme menu says why and keeps the saved choice
/// and the theme shown before the preview, also while the saved theme is itself broken.
#[test]
fn the_theme_menu_keeps_the_saved_choice_when_a_theme_cant_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = with_a_broken_controller_theme(dir.path());
    let shown = st.controller_theme.clone();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    st.controller_theme = st.themes.load("mine");
    ui.menu_act(&mut st, Act::SetTheme("mine".into()), 0.0);
    assert_eq!(st.config.controller.theme, "mine");
    assert!(Arc::ptr_eq(&st.controller_theme, &shown), "the theme shown before the preview");
    assert!(ui.theme_preview.is_none() && ui.menus.is_empty());
    assert!(st.toasts.iter().any(|t| t.text.contains("couldn't be loaded")));

    // A theme that loads is used.
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    ui.menu_act(&mut st, Act::SetTheme("Meridian".into()), 0.0);
    assert_eq!((st.config.controller.theme.as_str(), st.controller_theme.key.as_str()), ("Meridian", "Meridian"));
}

/// The theme menu opens on the theme set, also when it was saved in other case.
#[test]
fn the_theme_menu_opens_on_a_choice_saved_in_other_case() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.controller.theme = "meridian".into();
    st.controller_theme = st.themes.load("meridian");
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    let m = ui.menus.last().expect("the theme menu is open");
    assert_eq!(m.kind, MenuKind::Themes);
    assert_eq!(m.selected_act(), Some(&Act::SetTheme("Meridian".into())));
}

/// Settings → Visuals → Theme options lists the options of the theme set, also when it was
/// saved in other case.
#[test]
fn theme_options_are_there_for_a_theme_saved_in_other_case() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    crate::ui::theme_options::imported_with_options(&mut st, "Opts");
    st.config.controller.theme = "opts".into();
    st.controller_theme = st.themes.load("opts");
    let items = ControllerUi::theme_option_items(&st);
    assert_eq!(items.first().map(|i| i.label.as_str()), Some("Show banners"));
    let visuals = ControllerUi::settings_items(&st, 1);
    let entry = visuals.iter().find(|i| i.label == "Theme options").expect("Visuals has the Theme options entry");
    assert_eq!(entry.act, Some(Act::ThemeOptionsMenu));
}

#[test]
fn hints_name_what_a_does_on_the_built_in_details_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar");
    st.library.replace(vec![Game { installed: true, ..g(1, "Alpha") }]);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    ui.screen = Screen::Details;
    ui.details = Some(details::DetailsState::new(1));
    let a =
        |ui: &ControllerUi, st: &AppState| ui.hints(st).into_iter().find(|h| h.button == Button::A).map(|h| h.label);
    assert_eq!(a(&ui, &st).as_deref(), Some("Play"));
    ui.details.as_mut().unwrap().focus = 2;
    assert_eq!(a(&ui, &st).as_deref(), Some("Artwork"), "A presses the focused button");
    ui.details.as_mut().unwrap().focus = 3;
    assert_eq!(a(&ui, &st).as_deref(), Some("Options"));
}

/// The Lodestar theme with filter tabs over its game list the way imported Playnite themes draw
/// them (each tab a text that a `{collection.key} == …` rule highlights), plus `extra` elements.
fn tabs_theme(st: &AppState, extra: &str) -> Arc<Theme> {
    let mut t = (*st.themes.load("Lodestar")).clone();
    t.key = "tabs".into();
    let mut tab = String::new();
    for (key, label) in [("all", "All Games"), ("recent", "Continue Playing"), ("favorites", "Favourites")] {
        tab += &format!(
            "[[children]]\ntype = \"text\"\ntext = \"{label}\"\nhidden_if = \"{{collection.key}} == {key}\"\n\
             [[children]]\ntype = \"text\"\ntext = \"{label}\"\nvisible_if = \"{{collection.key}} == {key}\"\n"
        );
    }
    tab += "[[children]]\ntype = \"text\"\ntext = \"Installed\"\nvisible_if = \"{collection.key} == installed\"\n";
    let stack = format!("type = \"stack\"\ndirection = \"horizontal\"\npos = [0.3, 0.05]\n{tab}");
    for src in [stack.as_str(), extra].into_iter().filter(|s| !s.is_empty()) {
        let el: crate::theme::model::Element = toml::from_str(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        t.file.games.elements.push(el);
    }
    Arc::new(t)
}

/// Alpha: installed, favourite, played; Bravo: played; Charlie: neither; Delta: installed.
fn tabs_setup(extra: &str) -> (tempfile::TempDir, AppState, ControllerUi) {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![
        Game { installed: true, favorite: true, last_played: Some(1_700_000_200), ..g(1, "Alpha") },
        Game { last_played: Some(1_700_000_100), ..g(2, "Bravo") },
        g(3, "Charlie"),
        Game { installed: true, ..g(4, "Delta") },
    ]);
    st.controller_theme = tabs_theme(&st, extra);
    let mut ui = ControllerUi::new();
    open(&mut ui, &st.library, "all");
    (dir, st, ui)
}

fn press(ui: &mut ControllerUi, st: &mut AppState, nav: Nav) -> String {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
    ui.handle_nav(st, nav, screen, 1.0, (false, false));
    ui.refresh_list(&st.library);
    ui.cur_key().unwrap_or_default()
}

#[test]
fn shoulder_buttons_walk_a_themes_filter_tabs_in_order_and_wrap() {
    let (_d, mut st, mut ui) = tabs_setup("");
    assert_eq!(ui.screen, Screen::Games);
    let mut seen = vec![];
    for _ in 0..4 {
        seen.push(press(&mut ui, &mut st, Nav::PageDown));
    }
    assert_eq!(seen, ["recent", "favorites", "installed", "all"], "RB: the tabs in the theme's order, round");
    assert_eq!(press(&mut ui, &mut st, Nav::PageUp), "installed", "LB from the first tab: the last");
    assert_eq!(press(&mut ui, &mut st, Nav::PageUp), "favorites");
    assert_eq!(ui.screen, Screen::Games);
    assert_consistent(&ui, &st.library);
}

/// LB / RB to another tab keep the search, as they keep the sort; B still clears it.
#[test]
fn shoulder_buttons_keep_the_search() {
    let (_d, mut st, mut ui) = tabs_setup("");
    ui.search = "a".into();
    ui.refresh_list(&st.library);
    assert_eq!(press(&mut ui, &mut st, Nav::PageDown), "recent");
    assert_eq!(ui.search, "a");
    let names: Vec<&str> = ui.list.iter().map(|&i| st.library.games[i].name.as_str()).collect();
    assert_eq!(names, ["Alpha", "Bravo"], "Recently played, narrowed by the search");
    press(&mut ui, &mut st, Nav::Back);
    assert!(ui.search.is_empty(), "B clears it");
    assert_eq!(ui.cur_key().as_deref(), Some("recent"), "and stays on the tab");
}

#[test]
fn shoulder_buttons_skip_tabs_without_games_and_leave_other_collections_for_the_first_tab() {
    let (_d, mut st, mut ui) = tabs_setup("");
    // No favourites: that tab has no collection behind it.
    let mut games = st.library.games.clone();
    games.iter_mut().for_each(|g| g.favorite = false);
    st.library.replace(games);
    ui.refresh_list(&st.library);
    assert_eq!(press(&mut ui, &mut st, Nav::PageDown), "recent");
    assert_eq!(press(&mut ui, &mut st, Nav::PageDown), "installed");
    // A collection with no tab of its own (it shows as an extra tab after the theme's):
    // RB goes round to the first tab, LB back to the last.
    open(&mut ui, &st.library, "steam");
    assert_eq!(press(&mut ui, &mut st, Nav::PageDown), "all");
    open(&mut ui, &st.library, "steam");
    assert_eq!(press(&mut ui, &mut st, Nav::PageUp), "installed");
}

#[test]
fn shoulder_buttons_page_the_list_on_themes_without_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar");
    st.library.replace((1..=40).map(|i| Game { installed: true, ..g(i, &format!("Game {i:02}")) }).collect());
    let mut ui = ControllerUi::new();
    open(&mut ui, &st.library, "all");
    assert_eq!(press(&mut ui, &mut st, Nav::PageDown), "all", "no tabs: the collection stays");
    assert!(ui.game_sel > 0, "RB pages down the list");
    assert!(!ui.hints(&st).iter().any(|h| matches!(h.button, Button::LB | Button::RB)), "and no tab hint");
}

#[test]
fn the_hint_bar_names_the_tab_buttons_unless_the_theme_draws_them() {
    let lb =
        |ui: &ControllerUi, st: &AppState| ui.hints(st).into_iter().find(|h| h.button == Button::LB).map(|h| h.label);
    let (_d, st, ui) = tabs_setup("");
    assert_eq!(lb(&ui, &st).as_deref(), Some("Tabs"));
    // The theme's own LB / RB pictures beside its tabs say it already.
    let prompts = "type = \"helpbar\"\npos = [0.25, 0.05]\nbuttons = [\"lb\"]\nglyphs = true\n";
    let (_d, st, ui) = tabs_setup(prompts);
    assert_eq!(lb(&ui, &st), None);
}

/// A game list whose stack holds an element of a kind this Lodestar doesn't know, with
/// children of its own, beside a tab.
const UNKNOWN_IN_A_STACK: &str = r##"
[[games.elements]]
type = "stack"
id = "tabs"
[[games.elements.children]]
type = "hologram"
id = "future"
visible_if = "{collection.key} == steam"
[[games.elements.children.children]]
type = "text"
visible_if = "{collection.key} == gog"
[[games.elements.children]]
type = "text"
id = "all"
visible_if = "{collection.key} == all"
"##;

#[test]
fn an_unknown_element_is_a_leaf_to_the_tab_walker() {
    let theme = crate::theme::ThemeFile::parse(UNKNOWN_IN_A_STACK).unwrap();
    // What the unknown element holds isn't read, so its rule is no tab.
    let keys = lists::theme_tab_keys(&theme);
    assert!(keys.contains(&"all".to_string()) && !keys.contains(&"gog".to_string()), "{keys:?}");
    assert!(!lists::theme_prompts_shoulders(&theme));
}

/// Alpha (id 1) with three achievements, one unlocked.
fn achievements_setup() -> (tempfile::TempDir, AppState, ControllerUi) {
    use crate::achievements::{Achievement, Progress, Service, State};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar");
    st.library.replace(vec![Game { installed: true, ..g(1, "Alpha") }, g(2, "Bravo")]);
    let list: Vec<Achievement> = (0..3)
        .map(|i| Achievement {
            id: format!("A{i}"),
            name: format!("A{i}"),
            unlocked_at: (i == 0).then_some(5),
            ..Default::default()
        })
        .collect();
    let p = Progress {
        service: Service::Steam,
        unlocked: 1,
        total: 3,
        list,
        page_url: None,
        note: None,
        synced: true,
        probable: false,
    };
    st.achievements.set_state(1, State::Ready(Arc::new(p)));
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    (dir, st, ui)
}

#[test]
fn the_game_menu_opens_the_achievement_list_and_b_comes_back() {
    let (_dir, mut st, mut ui) = achievements_setup();
    let entry = |ui: &ControllerUi, st: &AppState, id| {
        ui.game_option_items(st, id).into_iter().find(|i| i.label == "Achievements").map(|i| (i.value, i.act))
    };
    assert_eq!(entry(&ui, &st, 2), None, "nothing known about Bravo: no line");
    let (value, act) = entry(&ui, &st, 1).expect("Alpha has some");
    assert_eq!(value.as_deref(), Some("1 of 3"));
    ui.screen = Screen::Details;
    ui.details = Some(details::DetailsState::new(1));
    ui.details.as_mut().unwrap().focus = 3;
    ui.menu_act(&mut st, act.unwrap(), 0.0);
    assert!(ui.menus.is_empty() && ui.achievements.as_ref().is_some_and(|l| l.game == 1));
    assert_eq!(ui.probe_where(), "Details/Achievements");
    // The list takes the pad; B goes back to the page as it was.
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    ui.handle_nav(&mut st, Nav::Down, screen, 0.0, (false, false));
    assert_eq!(ui.details.as_ref().map(|d| d.focus), Some(3));
    ui.handle_nav(&mut st, Nav::Back, screen, 0.0, (false, false));
    assert!(ui.achievements.is_none());
    assert_eq!((ui.screen, ui.details.as_ref().map(|d| d.focus)), (Screen::Details, Some(3)));
}

/// "Play history" is in a game's menu only once it has sessions: the menu of a game never
/// played since play history began stays as it was.
#[test]
fn the_game_menu_offers_play_history_only_for_played_games() {
    let (_dir, mut st, mut ui) = tabs_setup("");
    let entry = |ui: &ControllerUi, st: &AppState, id| {
        ui.game_option_items(st, id).into_iter().find(|i| i.label == "Play history").map(|i| (i.value, i.act))
    };
    assert_eq!(entry(&ui, &st, 1), None);
    let s = |started| crate::history::Session { game: 1, started, secs: 60, ended: crate::history::Ended::Closed };
    st.history.push(s(1_000));
    st.history.push(s(2_000));
    assert_eq!(entry(&ui, &st, 2), None, "only the game played");
    let (value, act) = entry(&ui, &st, 1).expect("Alpha was played");
    assert_eq!(value.as_deref(), Some("2"));
    ui.menu_act(&mut st, act.unwrap(), 0.0);
    assert!(ui.menus.is_empty() && ui.history.is_some());
}

#[test]
fn right_past_options_focuses_the_achievements_and_a_opens_them() {
    let (_dir, mut st, mut ui) = achievements_setup();
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    let a =
        |ui: &ControllerUi, st: &AppState| ui.hints(st).into_iter().find(|h| h.button == Button::A).map(|h| h.label);
    ui.screen = Screen::Details;
    ui.details = Some(details::DetailsState::new(1));
    for _ in 0..6 {
        ui.handle_nav(&mut st, Nav::Right, screen, 0.0, (false, false));
    }
    assert_eq!(ui.details.as_ref().map(|d| d.focus), Some(details::ACHIEVEMENTS), "stops on the column");
    assert_eq!(a(&ui, &st).as_deref(), Some("Achievements"));
    ui.handle_nav(&mut st, Nav::Accept, screen, 0.0, (false, false));
    assert!(ui.achievements.as_ref().is_some_and(|l| l.game == 1));
    ui.handle_nav(&mut st, Nav::Back, screen, 0.0, (false, false));
    assert!(ui.achievements.is_none());
    assert_eq!(ui.details.as_ref().map(|d| d.focus), Some(details::ACHIEVEMENTS), "focus kept");
    ui.handle_nav(&mut st, Nav::Left, screen, 0.0, (false, false));
    assert_eq!(ui.details.as_ref().map(|d| d.focus), Some(3));
    // A game without any: Options is the last stop.
    ui.details = Some(details::DetailsState::new(2));
    for _ in 0..6 {
        ui.handle_nav(&mut st, Nav::Right, screen, 0.0, (false, false));
    }
    assert_eq!(ui.details.as_ref().map(|d| d.focus), Some(3));
}

/// The controller's Sort by and Reverse order are saved and come back at the next launch.
#[test]
fn the_sort_is_remembered_between_launches() {
    use crate::config::SortBy;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::SortMenu, 0.0);
    ui.menu_act(&mut st, Act::SetSort(Some(SortBy::Playtime)), 0.0);
    ui.menu_act(&mut st, Act::SortMenu, 0.0);
    ui.menu_act(&mut st, Act::ToggleDescending, 0.0);
    let saved = crate::config::Config::load(&st.paths);
    assert_eq!((saved.controller.sort, saved.controller.sort_descending), (Some(SortBy::Playtime), true));

    let next = ControllerUi::new().with_saved_sort(&saved.controller);
    assert_eq!(next.sort_label(), "Play time, reversed");
}

/// The Sort by menu opens on the sort in use, so A pressed by reflex keeps it.
#[test]
fn the_sort_menu_opens_on_the_sort_in_use() {
    use crate::config::SortBy;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::SortMenu, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.items[m.sel].label.as_str()), Some("Default"));
    ui.menu_act(&mut st, Act::SetSort(Some(SortBy::LastPlayed)), 0.0);
    ui.menu_act(&mut st, Act::SortMenu, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.items[m.sel].label.as_str()), Some("Last played"));
}

/// A game only Epic's own launcher had, uninstalled there: A on its details page opens that
/// launcher (with the line saying to install it there).
#[test]
fn a_game_only_epics_launcher_had_opens_it_from_the_details_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut g = crate::model::ScannedGame::new(Source::Epic, "abc", "S'Morge");
    g.launch = Some(LaunchSpec::Url("com.epicgames.launcher://apps/ns%3Ai%3Aabc?action=launch&silent=true".into()));
    g.installed = false;
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Epic]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    assert_eq!(ControllerUi::primary(&st, id), details::Primary::OpenEpicLauncher);
    assert_eq!(details::Primary::OpenEpicLauncher.label(), "Open in Epic");
}

/// A game that Battle.net loads is there from the start, and A only shows Battle.net. The scan that
/// lists it says nothing of a new game; the one that finds it installed does.
#[test]
fn a_game_a_store_app_loads_shows_that_app() {
    use crate::scan::wine_launchers::Loading;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let scan = |st: &mut AppState, loading| {
        let env = vec![("WINEPREFIX".to_string(), "/x/pfx".to_string())];
        let mut g = crate::model::ScannedGame::new(Source::BattleNet, "S1", "StarCraft");
        g.launch = Some(LaunchSpec::Command { program: "/x/Battle.net.exe".into(), args: vec![], cwd: None, env });
        (g.loading, g.installed) = (loading, loading == Loading::No);
        let stats = crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::BattleNet]).unwrap();
        let said = st.toasts.len();
        st.scan_done_for_test(stats.added);
        st.toasts[said..].iter().map(|t| t.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(scan(&mut st, Loading::Yes), [""; 0]);
    let id = st.library.games[0].id;
    assert_eq!(ControllerUi::primary(&st, id), details::Primary::ShowStore(Source::BattleNet));
    assert_eq!(st.install_label(&st.library.games[0]), "Show Battle.net");
    st.no_launch = true;
    st.install_game(id);
    assert_eq!(st.toasts.last().unwrap().text, "Skipped (screenshot run): Opening Battle.net");
    assert_eq!(scan(&mut st, Loading::No), ["1 new game found"]);
    assert_eq!((st.library.games[0].id, ControllerUi::primary(&st, id)), (id, details::Primary::Play));
}

/// The texts on the page of the game `id`.
fn page_texts(st: &mut AppState, id: GameId) -> Vec<String> {
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    ui.screen = Screen::Details;
    ui.details = Some(details::DetailsState::new(id));
    fn walk(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let ctx = st.ctx().clone();
    let mut texts = vec![];
    for _ in 0..2 {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut full = ctx.run_ui(input, |eui| ui.show(eui, st, &[]));
        full.textures_delta.clear();
        texts.clear();
        full.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
    }
    texts
}

/// The page of a game that a store app loads: how far it is, and that app.
#[test]
fn the_details_page_shows_how_far_a_store_app_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar");
    st.library = lib_of(&[(1, "Quest")]);
    for (what, pill, button, line) in [
        ("battlenet-going", "DOWNLOADING", "Show Battle.net", "Battle.net is downloading it: 51 %"),
        ("ea-paused", "DOWNLOAD PAUSED", "Show the EA app", "Paused in the EA app (51 %, 12.8 GB of 25.1 GB)"),
        (
            "ubisoft-stopped",
            "DOWNLOAD STOPPED",
            "Show Ubisoft Connect",
            "Stopped (51 %, 12.8 GB of 25.1 GB). Open Ubisoft Connect to go on.",
        ),
    ] {
        st.pretend_download(1, what);
        let texts = page_texts(&mut st, 1);
        for t in [&format!("NOT INSTALLED · {pill}"), button, line, "Experimental"] {
            assert!(texts.iter().any(|x| x == t), "{what}: {t}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t == "Play"), "{what}");
    }
}

/// The controller details page of such a game says what the desktop page says under its
/// button, word for word.
#[test]
fn the_details_page_says_to_install_it_in_epics_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.use_theme(Part::Controller, "Lodestar");
    let mut g = crate::model::ScannedGame::new(Source::Epic, "abc", "S'Morge");
    g.launch = Some(LaunchSpec::Url("com.epicgames.launcher://apps/ns%3Ai%3Aabc?action=launch&silent=true".into()));
    g.installed = false;
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Epic]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    let texts = page_texts(&mut st, id);
    assert!(texts.iter().any(|t| t == crate::store_app::EPIC_LAUNCHER_NOTE), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Open in Epic"), "{texts:?}");
}

/// The game menu ends with the game's add-on's own items, after Lodestar's.
#[test]
fn the_game_menu_ends_with_the_add_ons_items() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let dir2 = st.addons.addons_dir().join("shop");
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::write(
        dir2.join("addon.toml"),
        "contract = 2\nid = \"shop\"\nexec = \"main.sh\"\ncapabilities = [\"library\", \"actions\"]\n\
         [[actions]]\nid = \"open-page\"\nlabel = \"Open on Shop\"\n",
    )
    .unwrap();
    crate::test_support::write_exe(&dir2.join("main.sh"), "#!/bin/sh\necho '{}'\n");
    st.config.addons.enabled = vec!["shop".into()];
    st.refresh_addons();
    let mut g = crate::model::ScannedGame::new(Source::Addon, "shop:RJ1", "Shop Game");
    g.launch = Some(LaunchSpec::Command { program: "true".into(), args: vec![], cwd: None, env: vec![] });
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Addon]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    let ui = ControllerUi::new();
    let items = ui.game_option_items(&st, id);
    let last = items.last().unwrap();
    assert_eq!(last.label, "Open on Shop");
    assert!(matches!(&last.act, Some(Act::AddonAction(a)) if a.game.as_deref() == Some("RJ1")));
    assert!(items.iter().any(|i| i.label == "Hide game"));
    st.config.addons.enabled.clear();
    assert!(!ui.game_option_items(&st, id).iter().any(|i| i.label == "Open on Shop"));
}

#[test]
fn a_key_switches_the_hints_to_keys_and_any_pad_press_back_but_not_in_screenshot_runs() {
    use crate::input::device::Device;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let ctx = egui::Context::default();
    let frame = |st: &mut AppState, events: Vec<egui::Event>, pad: bool, scripted: bool| {
        ctx.begin_pass(egui::RawInput { events, ..Default::default() });
        ctx.input(|i| st.note_input(pad, scripted, i));
        ctx.end_pass().textures_delta.clear();
        st.last_device.device()
    };
    let key = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    assert_eq!(frame(&mut st, vec![key], false, false), Device::Keyboard);
    // A real pad in a scripted screenshot run changes nothing.
    assert_eq!(frame(&mut st, vec![], true, true), Device::Keyboard);
    // Any pad press, the menu button too (`input::PadPass` counts it before taking it out).
    assert_eq!(frame(&mut st, vec![], true, false), Device::Pad);
}

#[test]
fn the_theme_menus_line_names_what_the_hints_show_after_a_switch() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.controller.prompts_follow_input = true;
    let mut ui = ControllerUi::new();
    ui.follow_prompts(&st);
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    let line = |ui: &ControllerUi| ui.menus.last().and_then(|m| m.subtitle.clone()).unwrap();
    assert!(!line(&ui).contains("Enter"), "{}", line(&ui));
    st.last_device.frame(false, true);
    ui.follow_prompts(&st);
    assert!(line(&ui).contains("Enter to keep · Esc to cancel"), "{}", line(&ui));
}

fn labels_of(items: &[Item]) -> Vec<String> {
    items.iter().map(|i| i.label.clone()).collect()
}

/// The main menu is short (it doesn't scroll), and everything it offered before has a place:
/// Library, Power, or Settings → Lodestar.
#[test]
fn the_menu_is_short_and_nothing_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut games = vec![g(1, "Alpha"), g(2, "Bravo"), g(3, "Charlie")];
    games[2].hidden = true;
    st.library.replace(games);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    ui.screen = Screen::Collections;
    ui.coll_sel = ui.colls.iter().position(|c| c.collection.kind != CollectionKind::All).unwrap();
    let power = ControllerUi::power_items(&st);
    let mut want = vec!["Theme", "Library", "Check for updates", "Settings", "Switch to desktop mode"];
    if !power.is_empty() {
        want.push("Power");
    }
    want.push("Quit Lodestar");
    assert_eq!(labels_of(&ui.quick_items(&st)), want);
    assert_eq!(
        labels_of(&ui.library_items(&st)),
        ["Rescan library", "Hide category", "Show hidden games (1)", "Random game"]
    );
    // The gamer card has a line once the player turns it on, right in the menu.
    st.config.gamer_card.show = true;
    want.insert(2, "Gamer card");
    assert_eq!(labels_of(&ui.quick_items(&st)), want);
    assert!(!labels_of(&ui.library_items(&st)).contains(&"Gamer card".to_string()));
    // Every line of the menu before, in its new place.
    let mut offered: Vec<Act> = ui.quick_items(&st).into_iter().filter_map(|i| i.act).collect();
    offered.extend(ui.library_items(&st).into_iter().filter_map(|i| i.act));
    offered.extend(power.iter().filter_map(|i| i.act.clone()));
    offered.extend(ControllerUi::settings_items(&st, 5).into_iter().filter_map(|i| i.act));
    let has = |f: &dyn Fn(&Act) -> bool| offered.iter().any(f);
    assert!(has(&|a| *a == Act::RandomGame));
    assert!(has(&|a| *a == Act::GamerCard));
    assert!(has(&|a| *a == Act::SwitchDesktop));
    assert!(has(&|a| *a == Act::Rescan));
    assert!(has(&|a| matches!(a, Act::AskHideCategory(_))));
    assert!(has(&|a| *a == Act::ToggleShowHidden));
    assert!(has(&|a| *a == Act::SettingsMenu));
    assert!(has(&|a| *a == Act::CheckUpdates));
    assert!(has(&|a| *a == Act::Credits));
    assert!(has(&|a| *a == Act::Quit));
    assert!(has(&|a| *a == Act::ThemeMenu));
    for p in crate::ui::controller::power::menu_items(&st.config.controller.power, power::has_tool) {
        assert!(has(&|a| *a == Act::PowerAsk(p)), "{p:?}");
    }
    // A game list sorts from the Library page.
    ui.enter_collection(&st.library, ui.coll_sel, 0.0);
    assert!(ui.library_items(&st).iter().any(|i| i.act == Some(Act::SortMenu)));
    // Hidden power options and quit: their lines go.
    let p = &mut st.config.controller.power;
    (p.shutdown, p.restart, p.suspend, p.lock, p.logout) = (false, false, false, false, false);
    st.config.controller.allow_quit = false;
    let labels = labels_of(&ui.quick_items(&st));
    assert!(!labels.iter().any(|l| l == "Power" || l == "Quit Lodestar"), "{labels:?}");
}

/// Library and Power are pages of the menu: A opens one, B comes back to the menu.
#[test]
fn library_and_power_open_from_the_menu_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library.replace(vec![g(1, "Alpha"), g(2, "Bravo")]);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    ui.menu_act(&mut st, Act::LibraryMenu, 0.0);
    assert_eq!(ui.menus.last().map(|m| (m.kind.clone(), m.title.clone())), Some((MenuKind::Library, "Library".into())));
    ui.menu_nav(&mut st, Nav::Back, 0.0);
    assert!(ui.menus.is_empty());
    ui.open_quick_menu(&st, 0.0);
    ui.menu_act(&mut st, Act::PowerMenu, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::Power));
    assert_eq!(labels_of(&ui.menus.last().unwrap().items), labels_of(&ControllerUi::power_items(&st)));
    ui.menu_nav(&mut st, Nav::Back, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::Quick));
}

/// The Random button's hint ends the home, category and game-list bars (extra: a narrow bar
/// leaves it out first), and only when there is a game to pick.
#[test]
fn the_random_hint_ends_the_library_bars() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    ui.screen = Screen::Collections;
    assert!(!ui.hints(&st).iter().any(|h| h.button == Button::R3), "no games: no hint");
    st.library.replace(vec![g(1, "Alpha"), g(2, "Bravo")]);
    ui.refresh_collections(&st.library);
    let last = |v: Vec<Hint>| v.last().map(|h| (h.button, h.label.clone(), h.extra));
    let random = Some((Button::R3, "Random".to_string(), true));
    assert_eq!(last(ui.hints(&st)), random, "categories");
    ui.enter_collection(&st.library, 0, 0.0);
    assert_eq!(last(ui.hints(&st)), random, "game list");
    ui.screen = Screen::Home;
    ui.home.rows = vec![(0, vec![0, 1])];
    assert_eq!(last(ui.hints(&st)), random, "home");
}

/// An open Library page follows what changes under it (Show hidden games' count and value).
#[test]
fn the_library_page_follows_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut games = vec![g(1, "Alpha"), g(2, "Bravo")];
    games[1].hidden = true;
    st.library.replace(games);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    // On takes the player to the hidden games (as before); off stays on the page.
    ui.show_hidden = true;
    ui.menu_act(&mut st, Act::LibraryMenu, 0.0);
    let value = |ui: &ControllerUi| {
        let m = ui.menus.last().unwrap();
        m.items.iter().find(|i| i.act == Some(Act::ToggleShowHidden)).and_then(|i| i.value.clone())
    };
    assert_eq!(value(&ui).as_deref(), Some("On"));
    ui.menu_act(&mut st, Act::ToggleShowHidden, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::Library));
    assert_eq!(value(&ui).as_deref(), Some("Off"));
}

/// F11 in controller mode: what is open over the library is put away the way B / the quick
/// menu's switch put it away, then desktop mode follows.
#[test]
fn the_mode_key_puts_away_what_is_open_and_goes_to_desktop_mode() {
    let (_d, mut st, mut ui) = tabs_setup("");
    let theme = st.controller_theme.key.clone();
    // The keyboard over a search: the search keeps its text, as B keeps it.
    ui.open_search(1.0);
    ui.osk.as_mut().unwrap().text = "alp ".into();
    // Menus over it, the theme menu previewing another theme.
    ui.open_quick_menu(&st, 1.0);
    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    for _ in 0..3 {
        ui.menu_nav(&mut st, Nav::Down, 1.0);
    }
    ui.open_achievements(1);
    ui.history = Some(history::HistoryList::new(1));
    ui.stop_armed = Some(1.0);
    ui.leave_for_desktop(&mut st, 2.0);
    assert!(ui.osk.is_none() && ui.menus.is_empty() && ui.theme_preview.is_none());
    assert!(ui.achievements.is_none() && ui.viewer.is_none() && ui.stop_armed.is_none());
    assert!(ui.history.is_none());
    assert_eq!(ui.search, "alp");
    assert_eq!(st.controller_theme.key, theme, "the previewed theme isn't kept");
    assert_eq!(st.pending_mode_for_test(), Some(Mode::Desktop));
    assert_eq!(ui.screen, Screen::Games, "back in controller mode, the same page");

    // Launch options half typed aren't saved.
    let mut ui = ControllerUi::new();
    ui.osk = Some(Osk::new(Purpose::LaunchOptions(1), "Launch options", String::new(), 0.0));
    ui.osk.as_mut().unwrap().text = "MANGOHUD=1 %command%".into();
    ui.leave_for_desktop(&mut st, 3.0);
    assert!(ui.osk.is_none());
    assert_eq!(st.library.get(1).unwrap().launch_override, None);

    // The welcome step's key goes to the step's field, which desktop mode shows.
    st.welcome.open = true;
    let mut ui = ControllerUi::new();
    ui.osk = Some(Osk::new(Purpose::ApiKey, "SteamGridDB API key", String::new(), 0.0));
    ui.osk.as_mut().unwrap().text = " abc123 ".into();
    ui.leave_for_desktop(&mut st, 4.0);
    assert!(ui.osk.is_none());
    assert_eq!(st.welcome.key, "abc123");
    assert!(st.welcome.open, "the step itself stays until it is answered");
}

/// The quick menu's "Switch to desktop mode" names F11 while the hints show the keyboard's
/// keys, never next to the pad's buttons; an open quick menu follows a switch of device.
#[test]
fn the_quick_menu_names_f11_only_with_keyboard_hints() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let row = |ui: &ControllerUi| {
        let m = ui.menus.iter().find(|m| m.kind == MenuKind::Quick).unwrap();
        m.items.iter().find(|i| i.act == Some(Act::SwitchDesktop)).unwrap().value.clone()
    };
    let mut ui = ControllerUi::new();
    ui.follow_prompts(&st);
    ui.open_quick_menu(&st, 0.0);
    assert_eq!(row(&ui), None, "the pad's buttons: no key named");
    st.config.controller.prompts_follow_input = true;
    st.last_device = crate::input::device::LastDevice::starting(Some("keyboard"));
    ui.follow_prompts(&st);
    assert_eq!(row(&ui).as_deref(), Some("F11"));
    st.last_device = crate::input::device::LastDevice::starting(None);
    ui.follow_prompts(&st);
    assert_eq!(row(&ui), None, "back to the pad");
}

#[test]
fn screen_settings_in_controller_general() {
    use crate::screens::Screen;
    use crate::ui::controller::menu::Setting;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    let rows = |st: &AppState| -> Vec<(String, Option<String>, bool)> {
        let items = ControllerUi::settings_items(st, 0);
        let at = items.iter().position(|i| i.label == "Screens (KDE Plasma)").unwrap();
        items[at..]
            .iter()
            .take_while(|i| i.label != "Start Lodestar in")
            .map(|i| (i.label.clone(), i.value.clone(), i.act.is_some()))
            .collect()
    };
    // Not KDE Plasma: one line saying so, nothing to change.
    let off = rows(&st);
    assert_eq!(off.len(), 1, "{off:?}");
    assert_eq!(off[0].1.as_deref(), Some(crate::screens::NOT_KDE));
    assert!(!off[0].2);
    st.screens.available = true;
    st.screens.list = ["DP-2", "HDMI-A-1"]
        .iter()
        .enumerate()
        .map(|(i, o)| Screen { output: o.to_string(), number: i as u32 + 1, index: Some(i), ..Default::default() })
        .collect();
    let value = |st: &AppState, l: &str| rows(st).into_iter().find(|r| r.0 == l).and_then(|r| r.1).unwrap();
    assert_eq!(value(&st, "Controller mode opens on"), "Automatic");
    assert_eq!(value(&st, "Black out the other screens"), "Off");
    assert_eq!(value(&st, "Black out the other screens while playing"), "Off");
    ui.menu_act(&mut st, Act::Setting(Setting::ControllerScreen), 0.0);
    assert_eq!(value(&st, "Controller mode opens on"), "1 · DP-2");
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutController), 0.0);
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutPlaying), 0.0);
    assert_eq!(value(&st, "Black out the other screens"), "On");
    let saved = crate::config::Config::load(&st.paths).screens;
    assert!(saved.blackout_controller && saved.blackout_playing);
    assert_eq!(saved.controller.map(|r| r.output).as_deref(), Some("DP-2"));
    ui.menu_act(&mut st, Act::Setting(Setting::IdentifyScreens), 0.0);
    assert_eq!(st.screens.identify.as_ref().map(|i| i.screens.len()), Some(2));
}

#[test]
fn choosing_the_screens_to_black_out_in_controller_mode() {
    use crate::screens::Screen;
    use crate::ui::controller::menu::Setting;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    st.screens.available = true;
    st.screens.list = ["DP-2", "DP-3", "HDMI-A-1"]
        .iter()
        .enumerate()
        .map(|(i, o)| Screen { output: o.to_string(), number: i as u32 + 1, index: Some(i), ..Default::default() })
        .collect();
    let rows = |st: &AppState| -> Vec<(String, Option<String>)> {
        let items = ControllerUi::settings_items(st, 0);
        let at = items.iter().position(|i| i.label == "Screens (KDE Plasma)").unwrap();
        items[at..]
            .iter()
            .take_while(|i| i.label != "Identify screens")
            .filter(|i| i.act.is_some())
            .map(|i| (i.label.clone(), i.value.clone()))
            .collect()
    };
    let labels = |st: &AppState| rows(st).into_iter().map(|r| r.0).collect::<Vec<_>>();
    // Both switches off: no choice to make.
    assert!(!labels(&st).contains(&"Screens to black out".to_string()));
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutController), 0.0);
    let value = |st: &AppState, l: &str| rows(st).into_iter().find(|r| r.0 == l).and_then(|r| r.1).unwrap();
    assert_eq!(value(&st, "Screens to black out"), "All other screens");
    assert!(!labels(&st).contains(&"3 · HDMI-A-1".to_string()), "no ticks under all");
    // A: only the ones ticked, every screen ticked to start with.
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutChosen), 0.0);
    assert_eq!(value(&st, "Screens to black out"), "Only the ones ticked");
    assert_eq!(value(&st, "3 · HDMI-A-1"), "On");
    // A on the touchscreen's row: off, and saved.
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutScreen(2)), 0.0);
    assert_eq!(value(&st, "3 · HDMI-A-1"), "Off");
    assert_eq!(value(&st, "2 · DP-3"), "On");
    let saved = crate::config::Config::load(&st.paths).screens;
    assert!(saved.blackout_chosen);
    assert_eq!(saved.blackout_screens.iter().map(|r| r.output.as_str()).collect::<Vec<_>>(), ["DP-2", "DP-3"]);
    // Back to all: the ticks hide but are kept.
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutChosen), 0.0);
    assert_eq!(value(&st, "Screens to black out"), "All other screens");
    assert_eq!(crate::config::Config::load(&st.paths).screens.blackout_screens.len(), 2);
}

/// A screen plugged in while Settings is open: the rows are rebuilt, so A on a row changes the
/// screen it names, not the one now at its place in the list.
#[test]
fn the_screen_rows_follow_a_screen_plugged_in_while_settings_is_open() {
    use crate::screens::Screen;
    use crate::ui::controller::menu::{MenuKind, Setting};
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = ControllerUi::new();
    st.screens.available = true;
    let screen = |o: &str, n: u32| Screen {
        output: o.to_string(),
        id: Some(format!("ID {o}")),
        number: n,
        index: Some(n as usize - 1),
        ..Default::default()
    };
    st.screens.list = vec![screen("DP-2", 1), screen("HDMI-A-1", 2)];
    st.config.screens.blackout_controller = true;
    st.config.screens.set_blackout_chosen(true, &st.screens.list);
    ui.open_settings(&st, 0.0);
    ui.follow_screens(&st);
    let act_of = |ui: &ControllerUi, label: &str| {
        let m = ui.menus.iter().rev().find(|m| m.kind == MenuKind::Settings).unwrap();
        m.items.iter().find(|i| i.label == label).and_then(|i| i.act.clone())
    };
    assert_eq!(act_of(&ui, "2 · HDMI-A-1"), Some(Act::Setting(Setting::BlackoutScreen(1))));
    // DP-3 comes in as KDE's number 2; HDMI-A-1 becomes 3.
    st.screens.list = vec![screen("DP-2", 1), screen("DP-3", 2), screen("HDMI-A-1", 3)];
    ui.follow_screens(&st);
    let Some(Act::Setting(Setting::BlackoutScreen(i))) = act_of(&ui, "3 · HDMI-A-1") else { panic!("no row") };
    assert_eq!(i, 2);
    ui.menu_act(&mut st, Act::Setting(Setting::BlackoutScreen(i)), 0.0);
    let rows = st.config.screens.blackout_rows(&st.screens.list);
    assert_eq!(
        rows.iter().map(|r| r.ticked).collect::<Vec<_>>(),
        [true, false, false],
        "HDMI-A-1 unticked, DP-3 never ticked"
    );
}

fn saves_setup() -> (tempfile::TempDir, AppState, ControllerUi) {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut emu = g(3, "Charlie");
    emu.source = Source::Emulator;
    st.library.replace(vec![g(1, "Alpha"), g(2, "Bravo"), emu]);
    let mut ui = ControllerUi::new();
    ui.refresh_collections(&st.library);
    (dir, st, ui)
}

fn a_backup(path: &str, created: i64, newer: bool) -> crate::saves::store::Backup {
    crate::saves::store::Backup {
        path: path.into(),
        game: Default::default(),
        created,
        clock: created,
        kind: crate::saves::archive::Kind::AfterPlay,
        size: 12 * 1024 * 1024,
        files: 3,
        saves_bytes: 0,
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
    }
}

/// Save backups are off until switched on: no game menu line, no Library line, only the switch.
#[test]
fn save_backups_show_nothing_until_switched_on() {
    let (_d, mut st, mut ui) = saves_setup();
    let has = |items: Vec<Item>, label: &str| items.iter().any(|i| i.label == label);
    assert!(!has(ui.game_option_items(&st, 1), "Saves"));
    ui.open(&st.library);
    assert!(!ui.library_items(&st).iter().any(|i| i.act == Some(Act::BackUpCategorySaves)));
    let general = labels_of(&ControllerUi::settings_items(&st, 0));
    assert!(general.iter().any(|l| l == "Back up game saves"));
    let switch = ControllerUi::settings_items(&st, 0).into_iter().find(|i| i.label == "Back up game saves");
    assert!(switch.and_then(|i| i.help).is_some_and(|h| h.contains(crate::saves::EXPERIMENTAL_NOTE)));
    assert!(!general.iter().any(|l| l == "When to back up" || l == "Back up all saves now"), "{general:?}");
    // Switched on (the switch's own step; `saves_switched` would also check the list online).
    settings::apply(&mut st.config, menu::Setting::SaveBackups);
    assert!(st.config.save_backups.enabled);
    let general = labels_of(&ControllerUi::settings_items(&st, 0));
    for l in ["Back up game saves", "When to back up", "How long to keep backups", "Back up all saves now"] {
        assert!(general.iter().any(|g| g == l), "{l}: {general:?}");
    }
    let line = ui.game_option_items(&st, 1).into_iter().find(|i| i.label == "Saves").expect("the line");
    assert_eq!((line.value.as_deref(), line.act), (Some(""), Some(Act::SaveBackupsMenu(1))), "none yet");
    // The count comes from the backup thread's last count, never from the folder on the spot.
    let key = st.library.get(1).map(|g| format!("{}-{}", g.source.key(), g.source_id)).unwrap();
    let mut totals = crate::saves::worker::Totals::default();
    totals.per_game.insert(key, (3, 1_800_000_000));
    st.saves.totals = Some(totals);
    let line = ui.game_option_items(&st, 1).into_iter().find(|i| i.label == "Saves").unwrap();
    let want = format!("3 · {}", crate::saves::store::day_label(1_800_000_000));
    assert_eq!(line.value.as_deref(), Some(want.as_str()));
    let emulated = ui.game_option_items(&st, 3).into_iter().any(|i| i.label == "Saves");
    assert!(!emulated, "nothing can be done about one that isn't downloaded");
    let menu = ControllerUi::save_backup_items(&st, 3);
    assert_eq!(labels_of(&menu), ["Saves"], "nothing to do yet");
    assert_eq!(menu[0].value.as_deref(), Some("Not on this computer, so there are no saves here to back up."));
    let cat = ui.library_items(&st).into_iter().find(|i| i.act == Some(Act::BackUpCategorySaves)).expect("line");
    assert_eq!(cat.label, "Back up saves");
    // When to back up and how long to keep are menus, the one in use selected; a pick is saved
    // and goes back to Settings, which shows it.
    use crate::saves::rules::{Keep, When};
    ui.open_settings(&st, 0.0);
    ui.menu_act(&mut st, Act::SavesWhenMenu(None), 0.0);
    assert_eq!(ui.menus.last().unwrap().selected_act(), Some(&Act::SavesWhen(None, Some(When::AfterPlay))));
    ui.menu_act(&mut st, Act::SavesWhen(None, Some(When::ByHand)), 0.0);
    ui.menu_act(&mut st, Act::SavesKeepMenu(None), 0.0);
    assert_eq!(ui.menus.last().unwrap().selected_act(), Some(&Act::SavesKeep(None, Some(Keep::Last(5)))));
    ui.menu_act(&mut st, Act::SavesKeep(None, Some(Keep::Thinned)), 0.0);
    let kept = crate::config::Config::load(&st.paths).save_backups;
    assert_eq!((kept.when(), kept.keep_rule()), (When::ByHand, Keep::Thinned));
    let settings = ui.menus.last().unwrap();
    assert_eq!(settings.kind, MenuKind::Settings);
    let shows = |l: &str| settings.items.iter().find(|i| i.label == l).unwrap().value.clone().unwrap();
    assert_eq!(shows("When to back up"), "Only when I press Back up");
    assert_eq!(shows("How long to keep backups"), "Fewer as they get older");
    // So is each cloud source the library has games of, under its heading (off at first), with
    // its count; until counted it says so.
    let heading = |ui: &ControllerUi| {
        ui.menus.last().unwrap().items.iter().find(|i| i.label == crate::saves::CLOUD_HEADING).cloned().unwrap()
    };
    assert_eq!(heading(&ui).value.as_deref(), Some(crate::saves::CLOUD_COUNTING));
    st.saves.cloud_counts = Some(vec![]);
    ui.refresh_saves(&mut st);
    assert_eq!(heading(&ui).value.as_deref(), Some(crate::saves::CLOUD_NONE));
    st.saves.cloud_counts = Some(vec![(crate::saves::CloudSource::Steam, 2)]);
    ui.refresh_saves(&mut st);
    let items = ui.menus.last().unwrap().items.clone();
    assert!(items.iter().any(|i| i.label == "Steam (2 games)"));
    assert!(!items.iter().any(|i| i.label.starts_with("EA app")), "no EA app game");
    let heading = items.iter().position(|i| i.label == crate::saves::CLOUD_HEADING).expect("the heading");
    let steam = crate::saves::CloudSource::Steam;
    let row = items[heading..].iter().find(|i| i.act == Some(Act::Setting(menu::Setting::SavesCloud(steam)))).cloned();
    assert_eq!(row.and_then(|r| r.value).as_deref(), Some(settings::on(false)));
    ui.menu_act(&mut st, Act::Setting(menu::Setting::SavesCloud(steam)), 0.0);
    assert_eq!(crate::config::Config::load(&st.paths).save_backups.cloud_backed(), [steam]);
    ui.menu_act(&mut st, Act::Setting(menu::Setting::SavesCloud(steam)), 0.0);
    assert!(crate::config::Config::load(&st.paths).save_backups.cloud_sources.is_empty());
}

impl ControllerUi {
    /// Tests: the Games screen on the "All" collection.
    fn open(&mut self, lib: &Library) {
        let i = self.colls.iter().position(|c| c.collection.kind == CollectionKind::All).unwrap();
        self.coll_sel = i;
        self.enter_collection(lib, i, 0.0);
    }
}

/// One line in a game's Options has all of its saves, with how they stand; what is behind it is the list the desktop
/// has. No list has the mark here, so that switch isn't offered.
#[test]
fn one_line_in_options_has_all_of_a_games_saves() {
    use crate::saves::worker::{Folder, View};
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    let view = |changed| View {
        backups: vec![a_backup("/b/new.zip", 1_800_000_000, false)],
        folders: vec![Folder { path: "/s".into(), files: 1, bytes: 1 }],
        known: true,
        changed: Some(changed),
        ..Default::default()
    };
    let offered = |ui: &ControllerUi, st: &AppState| -> Vec<Option<String>> {
        let saves = |i: &Item| ["save", "backup", "Back up"].iter().any(|w| i.label.to_lowercase().contains(w));
        ui.game_option_items(st, 1).into_iter().filter(saves).map(|i| i.value).collect()
    };
    for changed in [false, true] {
        st.saves.page_view = Some((1, Some(view(changed))));
        let said = st.save_status(1).unwrap().short(crate::model::now_unix());
        assert_eq!(offered(&ui, &st), [Some(said)]);
    }
    ui.open_game_options(&st, 1, 0.0);
    ui.menus.push(Menu::new(MenuKind::SaveBackups(1), "Saves", ControllerUi::save_backup_items(&st, 1), 0.0));
    let shown: Vec<String> =
        ui.menus.last().unwrap().items.iter().filter(|i| i.act.is_some()).map(|i| i.label.clone()).collect();
    let list: Vec<String> = st.saves_menu(1).groups.into_iter().flatten().map(|e| e.label).collect();
    assert_eq!(shown, list);
    assert_eq!(list, ["Back up now", "Restore latest…", "All backups (1)…", "Save folders and choices…"]);
    // Each of the two lists is over it, and B goes back to it.
    for (act, kind) in [(Act::SavesAll(1), MenuKind::SavesAll(1)), (Act::SavesChoices(1), MenuKind::SavesChoices(1))] {
        ui.menu_act(&mut st, act, 0.0);
        assert_eq!(ui.menus.last().unwrap().kind, kind);
        assert!(ui.menus.last().unwrap().items.iter().any(|i| i.act.is_some()));
        ui.menu_nav(&mut st, Nav::Back, 0.0);
        assert_eq!(ui.menus.last().unwrap().kind, MenuKind::SaveBackups(1));
    }
    ui.menu_act(&mut st, Act::BackUpSaves(1), 0.0);
    assert!(st.saves.busy && ui.menus.last().unwrap().kind == MenuKind::SaveBackups(1), "it stays, and shows it");
    st.config.save_backups.enabled = false;
    assert!(offered(&ui, &st).is_empty(), "nothing of it while save backups are off");
    st.config.save_backups.enabled = true;
    let marks = |st: &AppState| {
        let on = |i: Item| (i.label.clone(), i.value.clone().unwrap_or_default());
        let v: Vec<_> = ControllerUi::settings_items(st, 0).into_iter().map(on).collect();
        ["Mark games that are backed up", "On the game's page", "In the game list"]
            .map(|l| v.iter().find(|(label, _)| label == l).map(|(_, v)| v.clone()))
    };
    let on = Some("On".to_string());
    assert_eq!(marks(&st), [on.clone(), on.clone(), None]);
    settings::apply(&mut st.config, menu::Setting::SavesMarkPage);
    assert_eq!(marks(&st)[1].as_deref(), Some("Off"));
    settings::apply(&mut st.config, menu::Setting::SavesMark);
    assert_eq!(marks(&st), [Some("Off".into()), None, None]);
}

/// A folder the player added may be the wrong one: the page and Options say to check it, the Saves menu
/// says why, with its two answers.
#[test]
fn a_save_folder_that_may_be_wrong_is_said() {
    use crate::saves::find::doubt::{Doubt, Why};
    use crate::saves::find::known::Judged;
    use crate::saves::worker::{Folder, View};
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    let odd = std::path::PathBuf::from("/made-up/Odd");
    let key = st.config.save_backups.key(st.library.get(1).unwrap());
    st.config.save_backups.own.insert(key, vec![odd.clone()]);
    let view = View {
        backups: vec![a_backup("/b/new.zip", 1_800_000_000, false)],
        folders: vec![Folder { path: odd.clone(), files: 1, bytes: 1 }],
        changed: Some(false),
        ..Default::default()
    };
    st.saves.page_view = Some((1, Some(view.clone())));
    st.saves.view = Some((1, Some(view)));
    st.pretend_judged(1, Judged::Wrong(Doubt { folder: odd.clone(), why: Why::Install }));
    let option = |ui: &ControllerUi, st: &AppState| {
        ui.game_option_items(st, 1).into_iter().find(|i| i.label == "Saves").and_then(|i| i.value).unwrap()
    };
    assert_eq!(option(&ui, &st), "Check its folder");
    // Something else to know comes first.
    st.saves.page_view.as_mut().unwrap().1.as_mut().unwrap().changed = Some(true);
    assert_ne!(option(&ui, &st), "Check its folder");
    st.saves.page_view.as_mut().unwrap().1.as_mut().unwrap().changed = Some(false);
    ui.menus.push(Menu::new(MenuKind::SaveBackups(1), "Saves", ControllerUi::save_backup_items(&st, 1), 0.0));
    let m = ui.menus.last().unwrap();
    let at = m.items.iter().position(|i| i.label == "Is this the right folder?").unwrap();
    let line = "The folder /made-up/Odd may not be where this game saves: it is the folder the game is installed in.";
    assert_eq!(m.items[at].value.as_deref(), Some(line));
    assert_eq!(m.items[at + 1].act, Some(Act::AnotherSaveFolder(1, odd.clone())));
    let right = m.items[at + 2].act.clone().unwrap();
    assert_eq!(right, Act::SaveFolderRight(1, odd));
    ui.menu_act(&mut st, right, 0.0);
    assert!(!labels_of(&ui.menus.last().unwrap().items).iter().any(|l| l == "Is this the right folder?"));
    assert_ne!(option(&ui, &st), "Check its folder");
}

/// The Library menu backs up the category the player is in: its games.
#[test]
fn the_category_line_backs_up_the_category_on_screen() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    ui.open(&st.library);
    let (name, mut ids) = ui.saves_category(&st).unwrap();
    ids.sort();
    assert_eq!(ids, [1, 2, 3], "{name}: its games (the emulated one is left out when backing up)");
    let cat = ui.library_items(&st).into_iter().find(|i| i.act == Some(Act::BackUpCategorySaves)).unwrap();
    assert_eq!(cat.value, Some(name));
}

/// The game's Save backups menu: "Looking…" until the backup thread answers, then the backups
/// newest first; A on one asks first, with Cancel selected; B closes the view.
#[test]
fn restoring_a_backup_asks_first() {
    use crate::saves::worker::View;
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    st.saves.view = Some((1, None));
    ui.menus.push(Menu::new(MenuKind::SaveBackups(1), "Save backups", ControllerUi::save_backup_items(&st, 1), 0.0));
    let items = ControllerUi::save_backup_items(&st, 1);
    assert_eq!(labels_of(&items), ["Saves", "Back up now", "Backups", "Save folders and choices…"]);
    assert_eq!(items[2].value.as_deref(), Some("Looking…"));
    let view = View {
        backups: vec![a_backup("/b/new.zip", 1_800_000_000, false), a_backup("/b/newer-format.zip", 1, true)],
        known: true,
        cloud: Some("steam"),
        ..Default::default()
    };
    st.saves.view = Some((1, Some(view)));
    ui.refresh_saves(&mut st);
    let latest = ui.menus.last().unwrap().items.iter().find(|i| i.label == "Restore latest…").unwrap().act.clone();
    assert_eq!(latest, Some(Act::AskRestoreSaves(1, "/b/new.zip".into())));
    ui.menu_act(&mut st, Act::SavesAll(1), 0.0);
    let m = ui.menus.last().unwrap();
    let when = crate::saves::store::when_label(1_800_000_000);
    let row = m.items.iter().find(|i| i.label == when).expect("the backup");
    assert_eq!(row.value.as_deref(), Some("12 MB · After playing"));
    assert_eq!(row.act, Some(Act::BackupContents("/b/new.zip".into())), "what it holds, and Restore this backup");
    let newer = m.items.iter().find(|i| i.value.as_deref() == Some("Made by a newer Lodestar")).unwrap();
    assert_eq!(newer.act, None, "shown, not restorable");
    ui.menu_nav(&mut st, Nav::Back, 0.0);
    ui.menu_act(&mut st, Act::SavesChoices(1), 0.0);
    let m = ui.menus.last().unwrap();
    assert!(
        m.items.iter().any(|i| i.info && i.value.as_deref() == Some(crate::saves::cloud_note("steam", false).as_str()))
    );
    // Before a restore: what was seen of its cloud saves, else (Steam runs it) that it may have some.
    assert!(st.restore_cloud_note(&[1]).is_some_and(|n| n.contains("Steam Cloud")));
    assert_eq!(st.restore_cloud_note(&[2]).as_deref(), Some(crate::saves::CLOUD_MAYBE));
    // Its own choices: the same as all games until one is picked, and again once that is.
    use crate::saves::rules::When;
    let value = |ui: &ControllerUi| {
        let m = ui.menus.last().unwrap();
        m.items.iter().find(|i| i.label == "When to back up").and_then(|i| i.value.clone()).unwrap()
    };
    assert_eq!(value(&ui), "Same as all games");
    for (pick, says) in [(Some(When::Weekly), "Every week"), (None, "Same as all games")] {
        ui.menu_act(&mut st, Act::SavesWhenMenu(Some(1)), 0.0);
        assert_eq!(ui.menus.last().unwrap().items[0].label, "Same as all games (After every play)");
        ui.menu_act(&mut st, Act::SavesWhen(Some(1), pick), 0.0);
        assert_eq!((ui.menus.last().unwrap().kind.clone(), value(&ui).as_str()), (MenuKind::SavesChoices(1), says));
    }
    ui.menu_nav(&mut st, Nav::Back, 0.0);
    assert_eq!(st.config.save_backups.when(), When::AfterPlay, "all games' choice stays");
    ui.menu_act(&mut st, Act::AskRestoreSaves(1, "/b/new.zip".into()), 0.0);
    let c = ui.menus.last().unwrap();
    assert_eq!(c.kind, MenuKind::RestoreSaves(1));
    assert!(c.centred);
    assert_eq!(c.title, format!("Restore the backup from {}?", crate::saves::store::when_in_text(1_800_000_000)));
    assert!(c.items[0].value.as_deref().unwrap().starts_with(crate::saves::RESTORE_NOTE));
    assert_eq!(c.selected_act(), Some(&Act::CloseMenu), "a double press doesn't restore");
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::SaveBackups(1)), "Cancel: back");
    assert!(st.saves.restoring.is_none());
    ui.menu_nav(&mut st, Nav::Back, 0.0);
    assert!(ui.menus.is_empty());
    assert!(st.saves.view.is_none(), "closing the menu closes the view");
}

/// While a game runs a restore is refused with the reason, and the menu says why first.
#[test]
fn restoring_is_refused_while_a_game_runs() {
    use crate::saves::worker::View;
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    st.saves.view = Some((1, Some(View { backups: vec![a_backup("/b/x.zip", 5, false)], ..Default::default() })));
    st.launcher.pretend_running(2);
    let items = ControllerUi::save_backup_items(&st, 1);
    let close = items.iter().find(|i| i.label == "Close the game first").expect("why first");
    assert!(close.value.as_deref().unwrap().contains("Bravo"), "{:?}", close.value);
    ui.menus.push(Menu::new(MenuKind::SaveBackups(1), "Save backups", items, 0.0));
    ui.menu_act(&mut st, Act::AskRestoreSaves(1, "/b/x.zip".into()), 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::SaveBackups(1)), "no question");
    assert!(st.saves.restoring.is_none());
    assert!(matches!(&st.saves.restored, Some((1, Err(why))) if why.contains("Close")), "{:?}", st.saves.restored);
    let m = ui.menus.last().unwrap();
    assert!(m.items.iter().any(|i| i.label == "Not restored"), "the menu says so too");
    // The confirm's Restore, should a game start meanwhile: refused the same way.
    st.saves.restored = None;
    ui.menu_act(&mut st, Act::RestoreSaves(1, "/b/x.zip".into()), 0.0);
    assert!(st.saves.restoring.is_none() && matches!(&st.saves.restored, Some((1, Err(_)))));
}

/// A game the list doesn't know, with no folders of the player's: said, with the way on (no dead
/// end in controller mode).
#[test]
fn an_unknown_game_points_to_desktop_mode() {
    use crate::saves::worker::View;
    let (_d, mut st, _ui) = saves_setup();
    st.config.save_backups.enabled = true;
    st.saves.view = Some((1, Some(View::default())));
    let items = ControllerUi::save_backup_items(&st, 1);
    let says = |l: &str| items.iter().find(|i| i.label == l).and_then(|i| i.value.clone()).unwrap_or_default();
    // (Alpha was never played.)
    assert!(says("Saves").starts_with("Lodestar hasn't seen this game played yet."), "{}", says("Saves"));
    assert!(says("Add its save folder").starts_with("In desktop mode:"), "why is said once");
    assert!(items.iter().any(|i| i.act == Some(Act::SwitchDesktop)));
    assert!(!items.iter().any(|i| i.label.starts_with("All backups")), "it has none");
}

/// Picking a theme in the theme menu ends the preview at once; the theme is saved once it is
/// read, and one that can't be read puts back the theme shown before the preview.
#[test]
fn the_theme_menu_saves_a_theme_once_it_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let themes = st.themes.themes_dir().to_path_buf();
    crate::test_support::write_file(&themes.join("good/theme.toml"), "[theme]\nname = \"Good\"\n");
    crate::test_support::write_file(&themes.join("bad/theme.toml"), "[theme]\nname = \"Bad\"\n");
    st.themes.refresh();
    std::fs::write(themes.join("bad/theme.toml"), "this is = = not toml").unwrap();
    let held = st.hold_theme_loads();
    let mut ui = ControllerUi::new();
    let before = st.controller_theme.clone();

    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    st.controller_theme = Arc::new(crate::theme::Theme::new("bad", Default::default(), None));
    ui.menu_act(&mut st, Act::SetTheme("bad".into()), 0.0);
    assert!(ui.theme_preview.is_none() && ui.menus.is_empty());
    assert_eq!(held.started(), "bad");
    held.release();
    st.settle_theme_loads();
    assert!(Arc::ptr_eq(&st.controller_theme, &before), "the theme shown before the preview");
    assert_eq!(st.config.controller.theme, "Lodestar");

    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    ui.menu_act(&mut st, Act::SetTheme("good".into()), 0.0);
    assert_eq!(held.started(), "good");
    assert_eq!(st.config.controller.theme, "Lodestar", "saved once read");
    held.release();
    st.settle_theme_loads();
    assert_eq!((st.config.controller.theme.as_str(), st.controller_theme.key.as_str()), ("good", "good"));
}

/// Reopening the theme menu while the theme chosen in it is read puts the cursor on that theme;
/// once it lands, backing out shows it as it was chosen, with the colour scheme picked.
#[test]
fn a_theme_menu_reopened_while_its_choice_is_read_backs_out_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    crate::test_support::write_file(
        &st.themes.themes_dir().join("good/theme.toml"),
        "[theme]\nname = \"Good\"\n[palette]\naccent = \"#111111\"\n\
         [color_schemes.dark]\npalette = { accent = \"#222222\" }\n",
    );
    st.themes.refresh();
    st.config.controller.color_scheme = Some("dark".into());
    let held = st.hold_theme_loads();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    cursor_to(&mut ui, &mut st, "good");
    assert_eq!(held.started(), "good");
    held.release();
    st.settle_theme_loads();
    ui.preview_theme(&mut st);
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#111111", "the preview has no scheme");
    ui.menu_nav(&mut st, Nav::Accept, 1.0);
    assert_eq!(held.started(), "good");

    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    assert_eq!(ui.menus.last().and_then(|m| m.selected_act()), Some(&Act::SetTheme("good".into())));
    held.release();
    st.settle_theme_loads();
    ui.preview_theme(&mut st);
    ui.menu_nav(&mut st, Nav::Back, 2.0);
    assert!(ui.theme_preview.is_none());
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#222222");
    assert_eq!(st.config.controller.theme, "good");
}

/// Reopening the theme menu while the theme chosen in it is read, and that theme can't be
/// read: backing out, or choosing another theme that can't be read either, leaves the theme
/// from before the first preview, which is still the saved choice.
#[test]
fn a_theme_menu_reopened_during_a_failing_switch_keeps_the_theme_from_before() {
    for choose_again in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let themes = st.themes.themes_dir().to_path_buf();
        for key in ["bad", "worse"] {
            crate::test_support::write_file(&themes.join(key).join("theme.toml"), "[theme]\nname = \"Bad\"\n");
        }
        st.themes.refresh();
        for key in ["bad", "worse"] {
            std::fs::write(themes.join(key).join("theme.toml"), "this is = = not toml").unwrap();
        }
        let held = st.hold_theme_loads();
        let mut ui = ControllerUi::new();
        let before = st.controller_theme.clone();
        ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
        cursor_to(&mut ui, &mut st, "bad");
        assert_eq!(held.started(), "bad");
        held.release();
        st.settle_theme_loads();
        ui.preview_theme(&mut st);
        assert!(!Arc::ptr_eq(&st.controller_theme, &before), "the preview of a theme that can't be read");
        ui.menu_nav(&mut st, Nav::Accept, 1.0);
        assert_eq!(held.started(), "bad");

        ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
        if choose_again {
            ui.menu_act(&mut st, Act::SetTheme("worse".into()), 1.0);
            held.release();
            assert_eq!(held.started(), "worse");
            held.release();
            st.settle_theme_loads();
        } else {
            held.release();
            st.settle_theme_loads();
            ui.preview_theme(&mut st);
            ui.menu_nav(&mut st, Nav::Back, 2.0);
        }
        assert!(ui.theme_preview.is_none());
        assert!(Arc::ptr_eq(&st.controller_theme, &before), "drawn {}", st.controller_theme.key);
        assert_eq!(st.config.controller.theme, "Lodestar");
    }
}

/// A switch chosen in the theme menu lands in the frame the reopened menu is backed out of, or
/// a theme that can't be read is chosen in it, before the menu previews anything: what shows
/// is the theme that landed, with the colour scheme picked.
#[test]
fn a_theme_menu_used_in_the_frame_its_switch_lands_goes_back_to_that_theme() {
    for choose_bad in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let themes = st.themes.themes_dir().to_path_buf();
        crate::test_support::write_file(
            &themes.join("good/theme.toml"),
            "[theme]\nname = \"Good\"\n[palette]\naccent = \"#111111\"\n\
             [color_schemes.dark]\npalette = { accent = \"#222222\" }\n",
        );
        crate::test_support::write_file(&themes.join("bad/theme.toml"), "[theme]\nname = \"Bad\"\n");
        st.themes.refresh();
        std::fs::write(themes.join("bad/theme.toml"), "this is = = not toml").unwrap();
        st.config.controller.color_scheme = Some("dark".into());
        let held = st.hold_theme_loads();
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
        ui.menu_act(&mut st, Act::SetTheme("good".into()), 0.0);
        assert_eq!(held.started(), "good");
        ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
        held.release();
        st.settle_theme_loads();
        if choose_bad {
            ui.menu_act(&mut st, Act::SetTheme("bad".into()), 2.0);
            assert_eq!(held.started(), "bad");
            held.release();
            st.settle_theme_loads();
        } else {
            ui.menu_nav(&mut st, Nav::Back, 2.0);
        }
        assert!(ui.theme_preview.is_none());
        assert_eq!((st.controller_theme.key.as_str(), st.config.controller.theme.as_str()), ("good", "good"));
        assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#222222");
    }
}

/// A look read for the theme creator's start page and never taken there is not what the theme
/// menu previews: the theme's files changed since, and the menu reads them again.
#[test]
fn the_theme_menu_reads_its_own_previews() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = five_user_themes(dir.path());
    let file = st.themes.themes_dir().join("u1/theme.toml");
    std::fs::write(&file, "[theme]\nname = \"U1\"\n[palette]\naccent = \"#111111\"\n").unwrap();
    st.request_look("u1");
    std::fs::write(&file, "[theme]\nname = \"U1\"\n[palette]\naccent = \"#abcdef\"\n").unwrap();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    cursor_to(&mut ui, &mut st, "u1");
    st.settle_theme_loads();
    ui.preview_theme(&mut st);
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#abcdef");
}

/// Five user themes, "u1" to "u5", for the theme menu.
fn five_user_themes(dir: &std::path::Path) -> AppState {
    let mut st = AppState::for_test(dir);
    for i in 1..=5 {
        let theme = st.themes.themes_dir().join(format!("u{i}/theme.toml"));
        crate::test_support::write_file(&theme, format!("[theme]\nname = \"U{i}\"\n"));
    }
    st.themes.refresh();
    st
}

/// Moves the theme menu's cursor down to theme `key`.
fn cursor_to(ui: &mut ControllerUi, st: &mut AppState, key: &str) {
    for _ in 0..40 {
        if ui.menus.last().and_then(|m| m.selected_act()) == Some(&Act::SetTheme(key.into())) {
            return;
        }
        ui.menu_nav(st, Nav::Down, 1.0);
    }
    panic!("{key} isn't in the theme menu");
}

/// Moving through user themes in the theme menu reads each one on the theme worker: the theme
/// shown stays while the cursor's theme is read, and is drawn as soon as it is.
#[test]
fn the_theme_menu_previews_user_themes_as_they_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = five_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let read_here = crate::theme::full_loads_here();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    cursor_to(&mut ui, &mut st, "u1");
    let shown = st.controller_theme.clone();
    assert_eq!(held.started(), "u1");
    for _ in 0..4 {
        ui.menu_nav(&mut st, Nav::Down, 1.0);
        assert!(Arc::ptr_eq(&st.controller_theme, &shown), "the shown theme stays while one is read");
    }
    assert_eq!(ui.menus.last().and_then(|m| m.selected_act()), Some(&Act::SetTheme("u5".into())));
    held.release();
    assert_eq!(held.started(), "u5", "the cursor's theme next");
    st.poll_theme_loads();
    ui.preview_theme(&mut st);
    assert!(Arc::ptr_eq(&st.controller_theme, &shown), "u1 landed, but the cursor is on u5");
    held.release();
    assert_eq!(held.started(), "u4");
    st.poll_theme_loads();
    ui.preview_theme(&mut st);
    assert_eq!(st.controller_theme.key, "u5");
    for _ in 0..3 {
        held.release();
    }
    st.settle_theme_loads();
    assert_eq!(crate::theme::full_loads_here(), read_here, "nothing was read on the UI thread");
    assert_eq!(st.config.controller.theme, "Lodestar", "a preview saves nothing");
}

/// A preview read after the theme menu closed changes nothing: the theme shown before it
/// stays.
#[test]
fn a_preview_read_after_the_theme_menu_closed_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = five_user_themes(dir.path());
    let held = st.hold_theme_loads();
    let original = st.controller_theme.clone();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    cursor_to(&mut ui, &mut st, "u1");
    assert_eq!(held.started(), "u1");
    ui.menu_nav(&mut st, Nav::Back, 1.0);
    assert!(ui.theme_preview.is_none());
    assert!(Arc::ptr_eq(&st.controller_theme, &original));
    held.release();
    st.settle_theme_loads();
    assert!(Arc::ptr_eq(&st.controller_theme, &original));
    assert!(st.take_look("u1").is_none() && !st.looking("u1"));
}

/// The theme menu reopened while its switch is read, the switch lands, two built-ins are
/// previewed (each drawn at once), and B backs out: the landed theme shows, with its scheme.
/// Reading the drawn mark clears it, so the previews never count as the theme to go back to.
#[test]
fn a_theme_menu_reopened_after_its_switch_lands_backs_out_to_the_landed_theme() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    crate::test_support::write_file(
        &st.themes.themes_dir().join("good/theme.toml"),
        "[theme]\nname = \"Good\"\n[palette]\naccent = \"#111111\"\n\
         [color_schemes.dark]\npalette = { accent = \"#222222\" }\n",
    );
    st.themes.refresh();
    st.config.controller.color_scheme = Some("dark".into());
    let held = st.hold_theme_loads();
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    ui.menu_act(&mut st, Act::SetTheme("good".into()), 0.0);
    assert_eq!(held.started(), "good");
    ui.menu_act(&mut st, Act::ThemeMenu, 1.0);
    held.release();
    st.settle_theme_loads();
    for key in ["Shelf", "Classic"] {
        ui.menus.last_mut().unwrap().select_act(&Act::SetTheme(key.into()));
        assert_eq!(ui.menus.last().and_then(|m| m.selected_act()), Some(&Act::SetTheme(key.into())));
        ui.preview_theme(&mut st);
        assert_eq!(st.controller_theme.key, key);
    }
    ui.menu_nav(&mut st, Nav::Back, 2.0);
    assert!(ui.theme_preview.is_none());
    assert_eq!((st.controller_theme.key.as_str(), st.config.controller.theme.as_str()), ("good", "good"));
    assert_eq!(st.controller_theme.file.palette.accent.to_hex(), "#222222");
}

/// A switch from Settings lands (leaving the drawn mark set), then the theme menu opens, two
/// built-ins are previewed and B backs out: the theme from before the menu shows.
#[test]
fn a_theme_menu_opened_after_a_switch_backs_out_past_two_previews() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    crate::test_support::write_file(&st.themes.themes_dir().join("good/theme.toml"), "[theme]\nname = \"Good\"\n");
    st.themes.refresh();
    st.use_theme(Part::Controller, "good");
    let mut ui = ControllerUi::new();
    ui.menu_act(&mut st, Act::ThemeMenu, 0.0);
    for key in ["Shelf", "Classic"] {
        ui.menus.last_mut().unwrap().select_act(&Act::SetTheme(key.into()));
        assert_eq!(ui.menus.last().and_then(|m| m.selected_act()), Some(&Act::SetTheme(key.into())));
        ui.preview_theme(&mut st);
        assert_eq!(st.controller_theme.key, key);
    }
    ui.menu_nav(&mut st, Nav::Back, 2.0);
    assert_eq!((st.controller_theme.key.as_str(), st.config.controller.theme.as_str()), ("good", "good"));
}

/// Backups of Alpha (two) and Bravo (one), as the backup thread lists them.
fn backups_listed(st: &mut AppState) {
    let of = |id: i64, path: &str, created: i64| crate::saves::store::Backup {
        game: crate::saves::archive::GameRef {
            source: Source::Steam.key().into(),
            source_id: id.to_string(),
            name: String::new(),
        },
        ..a_backup(path, created, false)
    };
    st.saves.totals = Some(crate::saves::worker::Totals {
        all: vec![
            vec![of(1, "/b/a-new.zip", 1_800_000_000), of(1, "/b/a-old.zip", 1_700_000_000)],
            vec![of(2, "/b/b.zip", 1_850_000_000)],
        ],
        backups: 3,
        games: 2,
        ..Default::default()
    });
}

/// The backup folder isn't there: said with its path in the game's Saves menu, on the Save backups page and in
/// Settings, each with the ways on.
#[test]
fn a_backup_folder_that_is_away_is_said() {
    let (dir, mut st, ui) = saves_setup();
    st.config.save_backups.enabled = true;
    let folder = dir.path().join("drive/backups");
    st.config.save_backups.folder = Some(folder.clone());
    let away = crate::saves::worker::Totals { away: Some(folder), ..Default::default() };
    st.saves.totals = Some(away);
    let mut settings = vec![];
    ControllerUi::saves_settings_items(&st, &mut settings);
    let game = ControllerUi::save_backup_items(&st, 1);
    for (page, items) in [("game", game), ("page", ui.backups_page_items(&st)), ("settings", settings)] {
        let line = |v: &str| v.starts_with("The backup folder isn't there: ") && v.contains("drive/backups");
        assert_eq!(items.iter().filter(|i| i.value.as_deref().is_some_and(line)).count(), 1, "{page}");
        for act in [Act::ChooseBackupFolder, Act::StartBackupsAgain] {
            assert!(items.iter().any(|i| i.act.as_ref() == Some(&act)), "{page}: {act:?}");
        }
        assert!(!items.iter().any(|i| i.value.as_deref().is_some_and(|v| v.contains("None yet"))), "{page}");
    }
    let line = ui.library_items(&st).into_iter().find(|i| i.label == "Save backups").expect("the Library line");
    assert_eq!(line.value.as_deref(), Some("Folder isn't there"));
}

/// Menu → Library → Save backups: the games with backups, newest first; a game's Restore saves
/// (its newest backup) asks first, naming the game; each backup shows what it holds.
#[test]
fn the_save_backups_page_lists_games_and_restores_the_newest() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    ui.open(&st.library);
    let line = ui.library_items(&st).into_iter().find(|i| i.label == "Save backups").expect("the Library line");
    assert_eq!((line.value.as_deref(), line.act), (Some("2 games"), Some(Act::BackupsPageMenu)));
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    let m = ui.menus.last().unwrap();
    assert_eq!(m.kind, MenuKind::BackupsPage);
    let games: Vec<&str> =
        m.items.iter().filter(|i| matches!(i.act, Some(Act::BackupsGame(_)))).map(|i| i.label.as_str()).collect();
    assert_eq!(games, ["Bravo", "Alpha"], "newest backup first");
    assert!(m.items.iter().any(|i| i.act == Some(Act::RestorePickMenu)));
    // Only its settings are in Bravo's: said in the list and beside each backup.
    let bravo = |st: &AppState, ui: &mut ControllerUi| {
        ui.open_backups_game(st, format!("{}-2", Source::Steam.key()), 0.0);
        let says = |v: &[Item]| v.iter().any(|i| i.value.as_deref().is_some_and(|v| v.contains("nly its settings")));
        let said = says(&ui.menus.pop().unwrap().items);
        (says(&ui.backups_page_items(st)), said)
    };
    assert_eq!(bravo(&st, &mut ui), (false, false));
    st.saves.totals.as_mut().unwrap().all[1][0].settings = true;
    assert_eq!(bravo(&st, &mut ui), (true, true));
    let key = format!("{}-1", Source::Steam.key());
    ui.menu_act(&mut st, Act::BackupsGame(key), 0.0);
    let m = ui.menus.last().unwrap();
    assert_eq!(m.items[0].label, "Restore saves");
    assert_eq!(m.items[0].act, Some(Act::AskRestoreSaves(1, "/b/a-new.zip".into())));
    let rows: Vec<_> = m.items.iter().filter_map(|i| i.act.clone()).skip(1).collect();
    assert_eq!(rows, [Act::BackupContents("/b/a-new.zip".into()), Act::BackupContents("/b/a-old.zip".into())]);
    ui.menu_act(&mut st, Act::AskRestoreSaves(1, "/b/a-new.zip".into()), 0.0);
    let c = ui.menus.last().unwrap();
    assert_eq!(c.kind, MenuKind::RestoreSaves(1));
    assert_eq!(c.title, format!("Restore the backup from {}?", crate::saves::store::when_in_text(1_800_000_000)));
    assert_eq!(c.subtitle.as_deref(), Some("Alpha"));
    assert_eq!(c.selected_act(), Some(&Act::CloseMenu), "a double press doesn't restore");
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    // A backup: what it holds once its list is read (names and sizes only).
    ui.menu_act(&mut st, Act::BackupContents("/b/a-old.zip".into()), 0.0);
    let m = ui.menus.last().unwrap();
    assert_eq!(m.items[0].act, Some(Act::AskRestoreSaves(1, "/b/a-old.zip".into())));
    assert!(m.items.iter().any(|i| i.value.as_deref() == Some("Reading its list of files…")));
    let holds = crate::saves::contents::Holds {
        folders: vec![crate::saves::contents::Folder {
            path: "/h/.local/share/Alpha".into(),
            files: 2,
            bytes: 3072,
            entries: vec![
                crate::saves::contents::Entry { name: "slots".into(), dir: true, files: 1, bytes: 2048 },
                crate::saves::contents::Entry { name: "prefs.ini".into(), dir: false, files: 1, bytes: 1024 },
            ],
            more: None,
        }],
        files: 2,
        bytes: 3072,
        skipped: 0,
    };
    st.saves.contents.insert("/b/a-old.zip".into(), Ok(holds));
    ui.refresh_saves(&mut st);
    let m = ui.menus.last().unwrap();
    let folder = m.items.iter().find(|i| i.label == "/h/.local/share/Alpha").expect("the folder");
    assert_eq!(folder.value.as_deref(), Some("2 files · 3 KB\nslots/  ·  1 file · 2 KB\nprefs.ini  ·  1 KB"));
}

/// Backups of a game that isn't in the library: "Restore to a game…" lists the games, picking one asks
/// with both names, and the answer leads back to the page; a wrong pick can be taken back there.
#[test]
fn backups_of_a_game_not_in_the_library_are_restored_to_one() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    let gone = |b: &mut crate::saves::store::Backup| {
        b.game.source_id = "77".into();
        b.game.name = "Old Name".into();
    };
    st.saves.totals.as_mut().unwrap().all[0].iter_mut().for_each(gone);
    st.name_backups();
    let key = st.backed_up_games().into_iter().find(|g| g.id.is_none()).unwrap().key;
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    ui.menu_act(&mut st, Act::BackupsGame(key.clone()), 0.0);
    let to = |m: &Menu, act: &Act| m.items.iter().any(|i| i.act.as_ref() == Some(act));
    assert!(to(ui.menus.last().unwrap(), &Act::GivePick(key.clone())));
    ui.menu_act(&mut st, Act::GivePick(key.clone()), 0.0);
    let pick = ui.menus.last().unwrap();
    assert_eq!(pick.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Alpha", "Bravo"]);
    let newest = std::path::PathBuf::from("/b/a-new.zip");
    ui.menu_act(&mut st, Act::AskRestoreSaves(1, newest.clone()), 0.0);
    let c = ui.menus.last().unwrap();
    assert_eq!((&c.kind, c.selected_act()), (&MenuKind::RestoreSaves(1), Some(&Act::CloseMenu)));
    let text = c.items[0].value.as_deref().unwrap();
    assert!(text.contains("This backup is of Old Name, not of Alpha."), "{text}");
    assert!(st.config.save_backups.given.is_empty(), "only asked");
    // (What the backup holds is looked up first: Restore waits for it.)
    st.saves.newer = None;
    ui.menu_act(&mut st, Act::RestoreSaves(1, newest), 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::BackupsPage));
    assert_eq!(st.given_to(1), [(key.clone(), "Old Name".to_string())]);
    st.saves.restoring = None;
    let its = st.backed_up_games().into_iter().find(|g| g.id == Some(1)).unwrap().key;
    ui.menu_act(&mut st, Act::BackupsGame(its), 0.0);
    assert!(to(ui.menus.last().unwrap(), &Act::TakeBack(key.clone())));
    ui.menu_act(&mut st, Act::TakeBack(key), 0.0);
    assert!(st.given_to(1).is_empty());
    // (It has no other backups.)
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::BackupsPage));
}

/// Memory cards have lines of their own on the page: what is on each, Back up now, and a restore that says it
/// puts every game on it back. "Restore latest for several games" doesn't have them.
#[test]
fn memory_cards_on_the_save_backups_page() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    let one = st.pretend_card("cards/Mcd001.ps2", "PCSX2 memory card 1", &["Quest", "Racer"]);
    st.pretend_card("cards/Mcd002.ps2", "PCSX2 memory card 2", &["Three"]);
    let (key, games) = (st.config.save_backups.key(st.saves_game(one).unwrap()), st.backed_up_games().len());
    // The first has the second game's backups.
    let t = st.saves.totals.as_mut().unwrap();
    let mut its = t.all[0].clone();
    its.iter_mut().for_each(|b| {
        (b.game.source, b.game.source_id) = ("emulator".into(), key.split_once('-').unwrap().1.into());
        b.path = std::path::Path::new("/b/card").join(b.path.file_name().unwrap());
    });
    let newest = its[0].path.clone();
    t.all.push(its);
    st.name_backups();
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    let line = |m: &Menu, l: &str| m.items.iter().find(|i| i.label == l).cloned();
    let page = ui.menus.last().unwrap();
    assert_eq!(line(page, "PCSX2 memory card 2").unwrap().value.as_deref(), Some("Not backed up yet"));
    let first = line(page, "PCSX2 memory card 1").unwrap();
    assert!(first.help.as_deref().unwrap().contains("Has saves of: Quest, Racer."), "{:?}", first.help);
    assert_eq!(page.items.iter().filter(|i| i.label == "PCSX2 memory card 1").count(), 1, "not among the games");
    ui.menu_act(&mut st, Act::RestorePickMenu, 0.0);
    let ticks = ui.menus.pop().unwrap().items.iter().filter(|i| matches!(i.act, Some(Act::RestoreTick(_)))).count();
    assert_eq!(ticks, games);
    ui.menu_act(&mut st, Act::BackupsGame(key), 0.0);
    let m = ui.menus.last().unwrap();
    assert!(line(m, "Restore…").is_some() && line(m, "Back up now").is_some());
    assert!(line(m, "When to back up").is_some());
    ui.menu_act(&mut st, Act::AskRestoreSaves(one, newest.clone()), 0.0);
    let m = ui.menus.last().unwrap();
    assert!(matches!(m.kind, MenuKind::CardPick(..)), "{:?}", m.kind);
    assert!(m.items[0].value.as_deref().unwrap().starts_with("Looking at which games"), "nothing to pick yet");
    // Which games are in the backup is known.
    st.pretend_backup_of_card(one, &newest, &["Quest", "Racer"]);
    ui.refresh_save_backups(&st);
    let m = ui.menus.last().unwrap();
    let shown: Vec<&str> = m.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(shown, ["What do you want to restore?", "Quest", "Racer", "The whole card"]);
    let ask = |ui: &mut ControllerUi, st: &mut AppState, l: &str| {
        let act = line(ui.menus.last().unwrap(), l).unwrap().act.unwrap();
        ui.menu_act(st, act, 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!((&m.kind, m.selected_act()), (&MenuKind::RestoreSaves(one), Some(&Act::CloseMenu)));
        (m.title.clone(), m.items[0].value.clone().unwrap())
    };
    let (title, text) = ask(&mut ui, &mut st, "Quest");
    assert!(title == "Restore Quest?" && text.starts_with("Only Quest goes back"), "{title} {text}");
    ui.menus.pop();
    let (title, text) = ask(&mut ui, &mut st, "The whole card");
    assert_eq!(title, "Restore the whole memory card?");
    assert!(text.contains("This puts the whole card back, with every game on it"), "{text}");
    assert!(!text.contains("Files it adds stay"), "{text}");
}

/// Backups another game of the library is asked about: the page asks beside them, and the answer leads back
/// to the list, where they are the right game's.
#[test]
fn backups_under_another_games_number_are_asked_about_there() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    let game = |id: i64, name: &str, number: &str| {
        let mut g = g(id, name);
        g.source = Source::Lutris;
        g.source_id = number.into();
        g
    };
    st.library.replace(vec![game(1, "Alpha", "12"), game(2, "Bravo", "30")]);
    backups_listed(&mut st);
    let made = |b: &mut crate::saves::store::Backup| {
        b.game.source = "lutris".into();
        b.game.source_id = "12".into();
        b.game.name = "Bravo".into();
    };
    let t = st.saves.totals.as_mut().unwrap();
    t.all.truncate(1);
    t.all[0].iter_mut().for_each(made);
    t.per_game.insert("lutris-12".into(), (2, 1_800_000_000));
    let ask = crate::saves::number::Ask { of: "12".into(), was: "Bravo".into(), ..Default::default() };
    let its = crate::saves::number::Holder {
        name: "Alpha".into(),
        id: "12-abc".into(),
        asks: vec![ask],
        ..Default::default()
    };
    st.config.save_backups.numbers.insert("lutris-12".into(), vec![its]);
    st.name_backups();
    let page = st.backed_up_games();
    assert_eq!(page.iter().map(|e| e.id).collect::<Vec<_>>(), [None]);
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    ui.menu_act(&mut st, Act::BackupsGame(page[0].key.clone()), 0.0);
    let m = ui.menus.last().unwrap();
    assert!(!m.items.iter().any(|i| i.label == "Not in your library"));
    let no = Act::SavesNumber(1, "12".into(), false);
    assert!(m.items.iter().any(|i| i.label == "They're Alpha's"));
    assert!(m.items.iter().any(|i| i.act.as_ref() == Some(&no)));
    ui.menu_act(&mut st, no, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::BackupsPage));
    assert_eq!(st.backed_up_games().iter().map(|e| e.id).collect::<Vec<_>>(), [Some(2)]);
}

/// A list that gets shorter while one of its last lines is picked: the last one left is, not a line that only
/// says something.
#[test]
fn a_menu_that_gets_shorter_keeps_a_line_picked() {
    let line = |n: &str| Item::action(n, Act::BackupsGame(n.into()));
    let said = || Item::info("Left out", "One game");
    let items = vec![line("a"), line("b"), Item::heading("Other"), line("c"), said()];
    let mut m = Menu::new(MenuKind::BackupsPage, "Save backups", items, 0.0);
    m.select_act(&Act::BackupsGame("c".into()));
    m.replace_items(vec![line("a"), line("b"), Item::heading("Other"), said()]);
    assert_eq!(m.selected_act(), Some(&Act::BackupsGame("b".into())));
}

/// "Restore latest for several games": tick games, one question naming them; a game running
/// skips every game, and the page says how each went.
#[test]
fn restore_latest_for_several_games_asks_once_and_reports_each() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    ui.menu_act(&mut st, Act::RestorePickMenu, 0.0);
    let m = ui.menus.last().unwrap();
    assert_eq!(m.kind, MenuKind::RestorePick);
    assert!(!m.items.iter().any(|i| i.act == Some(Act::AskRestoreLatest)), "nothing ticked yet");
    ui.menu_act(&mut st, Act::RestoreTick(1), 0.0);
    ui.menu_act(&mut st, Act::RestoreTick(2), 0.0);
    let m = ui.menus.last().unwrap();
    assert_eq!(m.items[0].label, "Restore latest for these (2)");
    let alpha = m.items.iter().find(|i| i.label == "Alpha").unwrap();
    assert!(alpha.value.as_deref().unwrap().starts_with("✓ Ticked"), "{:?}", alpha.value);
    // While a game runs it isn't asked: nothing would be restored.
    st.launcher.pretend_running(2);
    ui.menu_act(&mut st, Act::AskRestoreLatest, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::RestorePick), "not asked");
    st.launcher.pretend_stopped(2);
    ui.menu_act(&mut st, Act::AskRestoreLatest, 0.0);
    let c = ui.menus.last().unwrap();
    assert_eq!(c.kind, MenuKind::RestoreLatestAsk);
    assert_eq!(c.title, "Restore the latest saves of 2 games?");
    assert!(c.items[0].value.as_deref().unwrap().starts_with("Bravo, Alpha."), "{:?}", c.items[0].value);
    assert_eq!(c.selected_act(), Some(&Act::CloseMenu));
    // What it has to ask about is looked up first: Restore waits for it.
    ui.menu_act(&mut st, Act::RestoreLatest, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::RestoreLatestAsk), "still asking");
    st.forget_offers();
    // A game started while the question was open: every game is skipped, and said so.
    st.launcher.pretend_running(2);
    ui.menu_act(&mut st, Act::RestoreLatest, 0.0);
    assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::BackupsPage), "back on the page");
    assert!(st.saves.restoring.is_none());
    let page = ui.menus.last().unwrap();
    let report = page.items.iter().find(|i| i.label == "Restore latest").expect("how each went");
    assert_eq!(
        report.value.as_deref(),
        Some("Bravo: not restored (it is running).\nAlpha: not restored (Bravo is running).")
    );
}

/// How several games went: only the first lines of many are shown, so those not restored come first.
#[test]
fn games_not_restored_are_told_first() {
    use crate::saves_app::{Batch, Went};
    let (_d, mut st, ui) = saves_setup();
    let restored = Went::Restored { notes: String::new(), told: String::new(), settings: false };
    let done = vec![
        (1, "Alpha".into(), restored),
        (2, "Bravo".into(), Went::StartFirst("no prefix".into())),
        (3, "Coral".into(), Went::Not("made up".into())),
    ];
    let queue = [4, 5, 6].map(|i| (i, format!("Later {i}"), "/made-up/x.zip".into())).to_vec();
    st.saves.batch = Some(Batch { done, queue, ..Default::default() });
    let page = ui.backups_page_items(&st);
    let said = page.iter().find(|i| i.label == "Restore latest").and_then(|i| i.value.clone()).unwrap();
    let starts = ["Restoring Later 4… · 2 more waiting", "Coral: not restored", "Start Bravo once", "Alpha"];
    assert_eq!(said.lines().count(), starts.len(), "{said}");
    assert!(said.lines().zip(starts).all(|(l, s)| l.starts_with(s)), "{said}");
    // Of many to start first, only some are named.
    let b = st.saves.batch.as_mut().unwrap();
    b.done.extend((20..60).map(|i| (i, format!("Start {i}"), Went::StartFirst("no prefix".into()))));
    let line = b.start_first_short().unwrap();
    assert!(line.starts_with("Start these games once") && line.ends_with("Start 30 and 29 more."), "{line}");
}

/// "Tick all": every game there that can be restored; once all are ticked the same line unticks them. It
/// asks and restores nothing, and changes no settings.
#[test]
fn tick_all_ticks_every_game_that_can_be_restored() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    st.library
        .replace((1..=5).map(|id| g(id, ["Alpha", "Bravo", "Coral", "Delta", "Echo"][id as usize - 1])).collect());
    backups_listed(&mut st);
    let all = &mut st.saves.totals.as_mut().unwrap().all;
    let of = |all: &Vec<Vec<crate::saves::store::Backup>>, id: &str| {
        let mut b = all[1][0].clone();
        b.path = format!("/b/{id}.zip").into();
        b.game.source_id = id.into();
        b
    };
    // Only backups of a newer Lodestar, and a game that isn't in the library.
    let newer = crate::saves::store::Backup { newer: true, ..of(all, "3") };
    let gone = of(all, "77");
    let fifth = of(all, "5");
    all.extend([vec![newer], vec![gone], vec![fifth]]);
    let settings = toml::to_string(&st.config).unwrap();
    ui.menu_act(&mut st, Act::BackupsPageMenu, 0.0);
    ui.menu_act(&mut st, Act::RestorePickMenu, 0.0);
    let line = |ui: &ControllerUi| {
        let m = ui.menus.last().unwrap();
        assert_eq!(m.kind, MenuKind::RestorePick);
        assert_eq!(m.selected_act(), Some(&Act::RestoreTickAll), "it stays picked");
        m.items[m.sel].label.clone()
    };
    let ticked = |ui: &ControllerUi| ui.restore_ticked.iter().copied().collect::<Vec<_>>();
    assert_eq!((line(&ui).as_str(), ticked(&ui)), ("Tick all", vec![]));
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    assert_eq!((line(&ui).as_str(), ticked(&ui)), ("Untick all", vec![1, 2, 5]));
    assert_eq!(ui.menus.last().unwrap().items[0].label, "Restore latest for these (3)");
    // With one unticked by hand it ticks the rest again.
    ui.restore_tick(&st, 2);
    assert_eq!((line(&ui).as_str(), ticked(&ui)), ("Tick all", vec![1, 5]));
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    assert_eq!((line(&ui).as_str(), ticked(&ui)), ("Untick all", vec![1, 2, 5]));
    assert!(st.saves.progress.is_none() && st.saves.restoring.is_none() && st.saves.batch.is_none());
    assert_eq!(toml::to_string(&st.config).unwrap(), settings);
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    assert_eq!((line(&ui).as_str(), ticked(&ui)), ("Tick all", vec![]));
    // One whose backups can't be restored any more since it was ticked isn't asked about.
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    for b in st.saves.totals.as_mut().unwrap().all.iter_mut().flatten().filter(|b| b.game.source_id == "5") {
        b.newer = true;
    }
    ui.menu_act(&mut st, Act::AskRestoreLatest, 0.0);
    assert_eq!(ui.menus.last().unwrap().title, "Restore the latest saves of 2 games?");
}

/// The backup's folders to ask about are found while the question is open: it names them at once, and a
/// Restore pressed just before that agrees to nothing.
#[test]
fn restore_agrees_only_to_what_the_question_said() {
    use crate::saves::aim::Offer;
    let at = std::path::PathBuf::from("/made-up/Odd Place");
    let said = |ui: &ControllerUi| ui.menus.last().unwrap().items[0].value.clone().unwrap().contains("Odd Place");
    // Several games.
    for drawn in [true, false] {
        let (_d, mut st, mut ui) = saves_setup();
        st.config.save_backups.enabled = true;
        backups_listed(&mut st);
        for a in [Act::BackupsPageMenu, Act::RestorePickMenu, Act::RestoreTick(1), Act::AskRestoreLatest] {
            ui.menu_act(&mut st, a, 0.0);
        }
        ui.refresh_saves(&mut st);
        assert!(!said(&ui));
        st.pretend_offers(&at);
        if drawn {
            ui.refresh_saves(&mut st);
        } else {
            ui.menu_act(&mut st, Act::RestoreLatest, 0.0);
            assert_eq!(ui.menus.last().map(|m| m.kind.clone()), Some(MenuKind::RestoreLatestAsk), "asked again");
            assert!(st.saves.restoring.is_none());
        }
        assert!(said(&ui), "drawn: {drawn}");
        ui.menu_act(&mut st, Act::RestoreLatest, 0.0);
        assert_eq!(st.saves.restoring, Some(1));
    }
    // One.
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    let b = std::path::PathBuf::from("/b/a-new.zip");
    ui.menu_act(&mut st, Act::AskRestoreSaves(1, b.clone()), 0.0);
    ui.refresh_saves(&mut st);
    let offers = vec![Offer { at: vec![at], added: true, files: false }];
    st.saves.newer.as_mut().unwrap().2 = Some(crate::saves::worker::Beside { offers, ..Default::default() });
    ui.menu_act(&mut st, Act::RestoreSaves(1, b.clone()), 0.0);
    assert!(st.saves.restoring.is_none() && said(&ui), "asked again");
    ui.menu_act(&mut st, Act::RestoreSaves(1, b), 0.0);
    assert_eq!(st.saves.restoring, Some(1));
}

/// A click on the level chip is the chip's alone (the theme and the top menu don't take it), and
/// only while nothing is open over the screen.
#[test]
fn a_click_on_the_level_chip_is_the_chips_alone() {
    let chip = Some(egui::Rect::from_min_size(pos2(1100.0, 20.0), vec2(120.0, 30.0)));
    let on = Some((pos2(1150.0, 30.0), true));
    assert!(super::chip_clicked(chip, on, false));
    assert!(!super::chip_clicked(chip, on, true), "a menu or page is open over the screen");
    assert!(!super::chip_clicked(chip, Some((pos2(1150.0, 30.0), false)), false), "only hovered");
    assert!(!super::chip_clicked(chip, Some((pos2(900.0, 30.0), true)), false), "beside the chip");
    assert!(!super::chip_clicked(None, on, false), "no chip drawn");
}

/// A folder the player added isn't known to hold saves yet: no tick, and the Saves menu says so, with
/// "It's right" after what it opens on.
#[test]
fn a_save_folder_that_isnt_known_yet_is_said() {
    use crate::saves::find::known::{Holds, Judged};
    use crate::saves::worker::{Folder, View};
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    let own = std::path::PathBuf::from("/made-up/Mine");
    let key = st.config.save_backups.key(st.library.get(1).unwrap());
    st.config.save_backups.own.insert(key, vec![own.clone()]);
    let mut view = View {
        folders: vec![Folder { path: own.clone(), files: 1, bytes: 1 }],
        holds: vec![(own.clone(), Holds::Settings)],
        ..Default::default()
    };
    st.saves.view = Some((1, Some(view.clone())));
    st.pretend_judged(1, Judged::Unsure(own.clone()));
    let items = |st: &AppState| ControllerUi::save_backup_items(st, 1);
    let said = |st: &AppState, what: &str| items(st).iter().any(|i| i.value.as_deref() == Some(what));
    let right = |st: &AppState| items(st).iter().position(|i| i.label == "It's right");
    assert!(said(&st, "Only settings or logs in it so far"), "before its first backup");
    assert_eq!(right(&st), None);
    view.backups = vec![crate::saves::store::Backup {
        roots: vec![(own.clone(), 1)],
        ..a_backup("/b/new.zip", 1_800_000_000, false)
    }];
    view.changed = Some(false);
    st.saves.view = Some((1, Some(view)));
    assert!(said(&st, "Not sure yet that these are saves.") && !said(&st, "Only settings or logs in it so far"));
    let at = right(&st).unwrap();
    assert!(items(&st)[..at].iter().any(|i| i.act == Some(Act::BackUpSaves(1))));
    ui.menus.push(Menu::new(MenuKind::SaveBackups(1), "Saves", items(&st), 0.0));
    ui.menu_act(&mut st, Act::SaveFolderRight(1, own.clone()), 0.0);
    assert_eq!(st.config.save_backups.fine, [own]);
    assert!(right(&st).is_none() && !said(&st, "Not sure yet that these are saves."));
}

/// Remove this backup, at the end of what a backup holds: asked first, Cancel selected.
#[test]
fn removing_a_backup_is_asked_first() {
    let (_d, mut st, mut ui) = saves_setup();
    st.config.save_backups.enabled = true;
    backups_listed(&mut st);
    ui.open(&st.library);
    let path = std::path::PathBuf::from("/b/a-old.zip");
    ui.menu_act(&mut st, Act::BackupContents(path.clone()), 0.0);
    let last = ui.menus.last().unwrap().items.last().unwrap().act.clone();
    assert_eq!(last, Some(Act::AskRemoveBackup(path.clone())));
    let ask = |ui: &mut ControllerUi, st: &mut AppState| {
        ui.menu_act(st, Act::AskRemoveBackup(path.clone()), 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!((&m.kind, m.selected_act()), (&MenuKind::RemoveBackup, Some(&Act::CloseMenu)));
        assert_eq!(m.subtitle.as_deref(), Some("Alpha"));
    };
    // Cancel: nothing is asked any more.
    ask(&mut ui, &mut st);
    ui.menu_nav(&mut st, Nav::Accept, 0.0);
    ui.refresh_saves(&mut st);
    assert!(st.remove_question().is_none());
    assert_eq!(ui.menus.last().unwrap().kind, MenuKind::BackupContents(path.clone()));
    // Remove: back to the list, what the backup holds is closed too.
    ask(&mut ui, &mut st);
    for _ in 0..500 {
        st.poll_saves();
        if st.remove_question().is_some_and(|q| q.ready) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ui.refresh_saves(&mut st);
    ui.menu_act(&mut st, Act::RemoveBackup, 0.0);
    assert!(st.remove_question().is_none());
    assert!(!ui.menus.iter().any(|m| matches!(m.kind, MenuKind::RemoveBackup | MenuKind::BackupContents(_))));
}
