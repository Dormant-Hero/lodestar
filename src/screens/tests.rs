use super::list::{Live, edid_model, join};
use super::*;
use crate::game_options::caps::SysScreen;

/// A 128-byte EDID: maker `pnp`, product, serial, week 20, year 2024, and a display name
/// descriptor `name` (none when empty).
pub(super) fn edid(pnp: &str, product: u16, serial: u32, name: &str) -> Vec<u8> {
    let mut e = vec![0u8; 128];
    e[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
    let c: Vec<u16> = pnp.bytes().map(|b| u16::from(b - b'@')).collect();
    e[8..10].copy_from_slice(&((c[0] << 10) | (c[1] << 5) | c[2]).to_be_bytes());
    e[10..12].copy_from_slice(&product.to_le_bytes());
    e[12..16].copy_from_slice(&serial.to_le_bytes());
    e[16] = 20;
    e[17] = 34;
    if !name.is_empty() {
        let d = &mut e[72..90];
        d[3] = 0xfc;
        let mut text = name.as_bytes().to_vec();
        text.push(0x0a);
        text.resize(13, b' ');
        d[5..18].copy_from_slice(&text);
    }
    e
}

fn sys(name: &str, edid: Option<Vec<u8>>, mode: (u32, u32)) -> SysScreen {
    SysScreen { name: name.into(), edid, mode: Some(mode) }
}

/// The owner's three screens as /sys/class/drm shows them.
fn owners_sys() -> Vec<SysScreen> {
    vec![
        sys("DP-2", Some(edid("AUS", 10226, 0xffff_ffff, "XG27AQDMG")), (2560, 1440)),
        sys("DP-3", Some(edid("AOC", 45862, 219, "Q27G3XMN")), (2560, 1440)),
        sys("HDMI-A-1", Some(edid("JRY", 0, 0, "HDMI")), (1920, 1080)),
    ]
}

/// `kwinoutputconfig.json` in KWin 6's shape: the outputs it knows and the saved setups (the
/// owner's three-screen setup comes after a one-screen one and before one with a fourth screen).
const KWIN_CONFIG: &str = r#"[
  {"name": "outputs", "data": [
    {"connectorName": "DP-3", "edidIdentifier": "AOC 45862 219 20 2024 0"},
    {"connectorName": "DP-2", "edidIdentifier": "AUS 10226 4294967295 20 2024 0"},
    {"connectorName": "HDMI-A-1", "edidIdentifier": "JRY 0 0 20 2024 0"},
    {"connectorName": "DP-4", "edidIdentifier": "JRY 0 0 15 2025 0"}
  ]},
  {"name": "setups", "data": [
    {"lidClosed": false, "outputs": [{"enabled": true, "outputIndex": 1, "priority": 0}]},
    {"lidClosed": false, "outputs": [
      {"enabled": true, "outputIndex": 0, "priority": 2},
      {"enabled": true, "outputIndex": 1, "priority": 1},
      {"enabled": true, "outputIndex": 2, "priority": 3}
    ]},
    {"lidClosed": false, "outputs": [
      {"enabled": true, "outputIndex": 1, "priority": 1},
      {"enabled": true, "outputIndex": 0, "priority": 2},
      {"enabled": true, "outputIndex": 3, "priority": 3}
    ]}
  ]}
]"#;

fn labels(s: &[Screen]) -> Vec<String> {
    s.iter().map(Screen::label).collect()
}

#[test]
fn edid_names_the_maker_and_model() {
    assert_eq!(edid_model(&edid("AUS", 10226, 1, "XG27AQDMG")), "ASUS XG27AQDMG");
    assert_eq!(edid_model(&edid("DEL", 1, 1, "DELL U2723QE")), "DELL U2723QE", "the maker isn't said twice");
    assert_eq!(edid_model(&edid("JRY", 0, 0, "HDMI")), "HDMI", "an unknown maker is left out");
    assert_eq!(edid_model(&edid("GSM", 1, 1, "")), "", "no name descriptor: no name");
    assert_eq!(edid_model(&[0u8; 20]), "");
}

#[test]
fn screens_are_numbered_like_kdes_display_configuration() {
    let s = join(&owners_sys(), &[], Some(KWIN_CONFIG.as_bytes()));
    assert_eq!(
        labels(&s),
        [
            "1 · ASUS XG27AQDMG (DP-2), 2560×1440",
            "2 · AOC Q27G3XMN (DP-3), 2560×1440",
            "3 · HDMI (HDMI-A-1), 1920×1080"
        ]
    );
    assert_eq!(s[0].id.as_deref(), Some("AUS 10226 4294967295 20 2024"));
}

#[test]
fn a_screen_winit_lists_twice_is_one_screen() {
    // The owner's 0.18.17: each monitor came twice from winit, so six screens were offered and,
    // no KDE setup having six, they were numbered in reading order instead of KDE's.
    let live = |index, name: &str, x| Live { index, name: Some(name.into()), size: (2560, 1440), position: (x, 0) };
    let once = [live(0, "DP-3", 0), live(1, "DP-2", 2560), live(2, "HDMI-A-1", 5120)];
    let twice: Vec<Live> =
        once.iter().cloned().chain(once.iter().map(|l| Live { index: l.index + 3, ..l.clone() })).collect();
    let s = join(&owners_sys(), &twice, Some(KWIN_CONFIG.as_bytes()));
    assert_eq!(
        labels(&s),
        [
            "1 · ASUS XG27AQDMG (DP-2), 2560×1440",
            "2 · AOC Q27G3XMN (DP-3), 2560×1440",
            "3 · HDMI (HDMI-A-1), 2560×1440"
        ]
    );
    let index: Vec<Option<usize>> = s.iter().map(|s| s.index).collect();
    assert_eq!(index, [Some(1), Some(0), Some(2)], "the first index winit gave places the window");
    assert_eq!(s, join(&owners_sys(), &once, Some(KWIN_CONFIG.as_bytes())));
    // Monitors winit can't name are never merged: nothing says they're the same screen.
    let unnamed = [Live { name: None, ..live(0, "", 0) }, Live { name: None, ..live(1, "", 2560) }];
    assert_eq!(join(&owners_sys(), &unnamed, None).len(), 2);
}

#[test]
fn without_a_matching_kde_setup_screens_count_in_reading_order() {
    let live = vec![
        Live { index: 0, name: Some("HDMI-A-1".into()), size: (2608, 720), position: (2512, 1440) },
        Live { index: 1, name: Some("DP-3".into()), size: (2560, 1440), position: (0, 0) },
        Live { index: 2, name: Some("DP-2".into()), size: (2560, 1440), position: (2560, 0) },
    ];
    for config in [None, Some(&b"not json"[..]), Some(&br#"[{"name": "setups", "data": []}]"#[..])] {
        let s = join(&owners_sys(), &live, config);
        assert_eq!(
            labels(&s),
            [
                "1 · AOC Q27G3XMN (DP-3), 2560×1440",
                "2 · ASUS XG27AQDMG (DP-2), 2560×1440",
                "3 · HDMI (HDMI-A-1), 2608×720"
            ],
            "{config:?}"
        );
    }
    // winit's index is kept with each screen, and its size wins over the preferred mode.
    let s = join(&owners_sys(), &live, Some(KWIN_CONFIG.as_bytes()));
    assert_eq!(s[0].output, "DP-2");
    assert_eq!(s[0].index, Some(2));
    assert_eq!(s[2].size, Some((2608, 720)));
}

#[test]
fn a_kde_setup_for_another_monitor_on_the_same_port_doesnt_number() {
    // A different monitor on HDMI-A-1 than the one KDE's setup saw: no setup fits.
    let mut other = owners_sys();
    other[2] = sys("HDMI-A-1", Some(edid("GSM", 7, 7, "LG TV")), (3840, 2160));
    let s = join(&other, &[], Some(KWIN_CONFIG.as_bytes()));
    assert_eq!(s.iter().map(|s| s.output.as_str()).collect::<Vec<_>>(), ["DP-2", "DP-3", "HDMI-A-1"]);
    assert_eq!(s[2].label(), "3 · LG TV (HDMI-A-1), 3840×2160");
}

#[test]
fn a_monitor_winit_names_but_sys_doesnt_still_lists() {
    let live = vec![Live { index: 0, name: None, size: (1920, 1080), position: (0, 0) }];
    let s = join(&[], &live, None);
    assert_eq!(labels(&s), ["1 · Screen 1, 1920×1080"]);
}

#[test]
fn a_chosen_screen_is_found_by_its_monitor_then_its_port() {
    let s = join(&owners_sys(), &[], Some(KWIN_CONFIG.as_bytes()));
    let asus = ScreenRef::of(&s[0]);
    assert_eq!(asus, ScreenRef { output: "DP-2".into(), name: "ASUS XG27AQDMG".into(), id: s[0].id.clone() });
    assert_eq!(asus.resolve(&s).map(|x| x.output.as_str()), Some("DP-2"));
    // Plugged into another port: still found.
    let mut moved = s.clone();
    moved[0].output = "DP-1".into();
    assert_eq!(asus.resolve(&moved).map(|x| x.output.as_str()), Some("DP-1"));
    // Not connected: None, even with another monitor on its old port.
    let mut gone = s.clone();
    gone[0].id = Some("GSM 1 1 1 2020".into());
    assert_eq!(asus.resolve(&gone), None);
    assert_eq!(asus.missing_note(), "ASUS XG27AQDMG (DP-2) isn't connected, so Automatic is used until it is.");
    // Two identical monitors (same identifier): the one on its port.
    let mut twins = s.clone();
    twins[1].id = twins[0].id.clone();
    let on_dp3 = ScreenRef { output: "DP-3".into(), ..asus.clone() };
    assert_eq!(on_dp3.resolve(&twins).map(|x| x.output.as_str()), Some("DP-3"));
    // No EDID identifier remembered: by port.
    let by_port = ScreenRef { output: "HDMI-A-1".into(), name: String::new(), id: None };
    assert_eq!(by_port.resolve(&s).map(|x| x.number), Some(3));
    assert_eq!(by_port.short_name(), "HDMI-A-1");
    assert_eq!(ScreenRef { output: "DP-9".into(), ..by_port }.resolve(&s), None);
}

#[test]
fn only_kde_plasma_6_offers_the_settings() {
    use crate::launch::winhide_wayland::Compositor;
    assert_eq!(Support::of(Compositor::Kwin, Some("6")), Support::Yes);
    assert_eq!(Support::of(Compositor::Kwin, Some("7")), Support::Yes);
    // Plasma 5's KWin names things differently (`clientList`, `activeClient`): the session
    // script would throw there, so the settings are greyed out with their own line.
    assert_eq!(Support::of(Compositor::Kwin, Some("5")), Support::Plasma5);
    assert!(!Support::Plasma5.works());
    assert!(Support::Plasma5.why_not().contains("Plasma 6"), "{}", Support::Plasma5.why_not());
    // Unset: taken as Plasma 6 (each script is checked for having loaded).
    assert_eq!(Support::of(Compositor::Kwin, None), Support::Yes);
    assert_eq!(Support::of(Compositor::Kwin, Some("")), Support::Yes);
    for c in [Compositor::Hyprland, Compositor::Sway, Compositor::Other] {
        assert_eq!(Support::of(c, Some("6")), Support::NotKde, "{c:?}");
    }
    assert_eq!(Support::NotKde.why_not(), NOT_KDE);
    assert_eq!(Support::default(), Support::NotKde);
}

#[test]
fn screen_settings_are_written_only_once_set() {
    use crate::config::Config;
    let text = toml::to_string(&Config::default()).unwrap();
    assert!(!text.contains("screens"), "an unset choice changes nothing in config.toml");
    let mut c = Config::default();
    c.screens.controller = Some(ScreenRef { output: "HDMI-A-1".into(), name: "LG TV".into(), id: None });
    let text = toml::to_string(&c).unwrap();
    assert!(text.contains("[screens.controller]\noutput = \"HDMI-A-1\"\nname = \"LG TV\"\n"), "{text}");
    let (back, problems) = Config::parse_lenient(&text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(back.screens, c.screens);
    // A bad value drops only itself.
    let bad = format!("tray_icon = false\n{}\n[screens]\ndesktop = 5\n", text.replace("tray_icon = true\n", ""));
    let (back, problems) = Config::parse_lenient(&bad);
    assert!(!problems.is_empty());
    assert_eq!(back.screens.desktop, None);
    assert_eq!(back.screens.controller, c.screens.controller);
    assert!(!back.tray_icon);
}

#[test]
fn automatic_leaves_the_window_where_it_is() {
    let s = join(&owners_sys(), &[], Some(KWIN_CONFIG.as_bytes()));
    let cfg = ScreensConfig::default();
    for (controller, fullscreen) in [(false, false), (false, true), (true, false), (true, true)] {
        for here in [None, Some("DP-3")] {
            assert_eq!(placement(&cfg, controller, fullscreen, &s, here), Placement::Stay);
        }
    }
}

#[test]
fn the_window_goes_to_the_chosen_screen() {
    let live = vec![
        Live { index: 0, name: Some("DP-3".into()), size: (2560, 1440), position: (0, 0) },
        Live { index: 1, name: Some("DP-2".into()), size: (2560, 1440), position: (2560, 0) },
    ];
    let s = join(&owners_sys()[..2], &live, None);
    let tv = ScreenRef { output: "HDMI-A-1".into(), name: "HDMI".into(), id: None };
    let cfg = ScreensConfig {
        desktop: Some(ScreenRef::of(&s[1])),
        controller: Some(ScreenRef::of(&s[0])),
        ..Default::default()
    };
    assert_eq!(s[1].output, "DP-2");
    // Desktop mode: a KWin script sends the window.
    assert_eq!(placement(&cfg, false, false, &s, Some("DP-3")), Placement::Send("DP-2".into()));
    assert_eq!(placement(&cfg, false, false, &s, None), Placement::Send("DP-2".into()));
    // Already there: nothing.
    assert_eq!(placement(&cfg, false, false, &s, Some("DP-2")), Placement::Stay);
    // Controller mode, fullscreen: fullscreen on winit's monitor; not fullscreen: the script.
    assert_eq!(placement(&cfg, true, true, &s, Some("DP-2")), Placement::Fullscreen(0));
    assert_eq!(placement(&cfg, true, false, &s, Some("DP-2")), Placement::Send("DP-3".into()));
    // A monitor winit doesn't list is sent by the script even when fullscreen.
    let mut unlisted = s.clone();
    unlisted[0].index = None;
    assert_eq!(placement(&cfg, true, true, &unlisted, None), Placement::Send("DP-3".into()));
    // Not connected now: Automatic.
    let away = ScreensConfig { desktop: Some(tv.clone()), controller: Some(tv), ..Default::default() };
    assert_eq!(placement(&away, false, false, &s, None), Placement::Stay);
    assert_eq!(placement(&away, true, true, &s, None), Placement::Stay);
}

#[test]
fn the_remembered_place_is_skipped_only_for_a_chosen_screen_on_kde() {
    let chosen = ScreensConfig {
        desktop: Some(ScreenRef { output: "DP-2".into(), ..Default::default() }),
        ..Default::default()
    };
    let s = join(&owners_sys(), &[], None);
    assert!(places_desktop_window(&chosen, Support::Yes, false, &s));
    assert!(!places_desktop_window(&chosen, Support::Yes, true, &s), "controller mode starts fullscreen");
    assert!(!places_desktop_window(&chosen, Support::NotKde, false, &s));
    assert!(!places_desktop_window(&chosen, Support::Plasma5, false, &s));
    assert!(!places_desktop_window(&ScreensConfig::default(), Support::Yes, false, &s));
    // The chosen screen isn't connected: nothing places the window, so the remembered place stays.
    let away = ScreensConfig {
        desktop: Some(ScreenRef { output: "DP-9".into(), name: "LG TV".into(), ..Default::default() }),
        ..Default::default()
    };
    assert!(!places_desktop_window(&away, Support::Yes, false, &s));
    assert!(!places_desktop_window(&chosen, Support::Yes, false, &[]), "no screens found");
}

#[test]
fn the_users_own_gamescope_output_wins() {
    let w = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert!(user_picks_output("gamescope", &w("-O DP-2 -f -- %command%")));
    assert!(user_picks_output("/usr/bin/gamescope", &w("--prefer-output=HDMI-A-1 -- game")));
    assert!(user_picks_output("env", &w("X=1 gamescope --display-index 1 -- game")));
    // After `--` it is the game's argument; no gamescope at all; another flag.
    assert!(!user_picks_output("gamescope", &w("-f -- game -O x")));
    assert!(!user_picks_output("game", &w("-O DP-2")));
    assert!(!user_picks_output("gamescope", &w("-o 30 -- game")));
}

#[test]
fn a_games_screen_resolves_to_a_connector() {
    use crate::game_options::GameScreen;
    let s = join(&owners_sys(), &[], Some(KWIN_CONFIG.as_bytes()));
    assert_eq!(game_output(&GameScreen::Automatic, &s, Some("DP-2")), None);
    assert_eq!(game_output(&GameScreen::Lodestar, &s, Some("DP-3")).as_deref(), Some("DP-3"));
    assert_eq!(game_output(&GameScreen::Lodestar, &s, None), None);
    let tv = ScreenRef::of(&s[2]);
    assert_eq!(game_output(&GameScreen::Screen(tv), &s, None).as_deref(), Some("HDMI-A-1"));
    let gone = ScreenRef { output: "DP-9".into(), ..Default::default() };
    assert_eq!(game_output(&GameScreen::Screen(gone), &s, None), None);
}

#[test]
fn a_controller_row_steps_through_the_screens() {
    let s = join(&owners_sys(), &[], Some(KWIN_CONFIG.as_bytes()));
    let outputs: Vec<&str> = s.iter().map(|x| x.output.as_str()).collect();
    let mut cur = None;
    let mut seen = vec![];
    for _ in 0..4 {
        cur = next_choice(&cur, &s);
        seen.push(cur.as_ref().map_or("Automatic".to_string(), |r| r.output.clone()));
    }
    assert_eq!(seen, [outputs[0], outputs[1], outputs[2], "Automatic"]);
    let gone = Some(ScreenRef { output: "DP-9".into(), name: "Old".into(), id: None });
    assert_eq!(choice_label(&gone, &s), "Old (DP-9) (not connected)");
    assert_eq!(next_choice(&gone, &s).map(|r| r.output), Some(outputs[0].to_string()));
    assert_eq!(choice_label(&None, &s), "Automatic");
    assert_eq!(next_choice(&None, &[]), None, "no screens: Automatic stays");
}

/// Three connected screens with EDID identifiers.
fn three() -> Vec<Screen> {
    [("DP-2", "ASUS XG27AQDMG"), ("DP-3", "AOC Q27G3XMN"), ("HDMI-A-1", "HDMI")]
        .iter()
        .enumerate()
        .map(|(i, (o, m))| Screen {
            output: o.to_string(),
            model: m.to_string(),
            id: Some(format!("ID {i}")),
            number: i as u32 + 1,
            index: Some(i),
            ..Default::default()
        })
        .collect()
}

#[test]
fn the_screens_to_black_out_round_trip() {
    use crate::config::Config;
    let list = three();
    let mut c = Config::default();
    c.screens.controller = Some(ScreenRef::of(&list[0]));
    c.screens.blackout_controller = true;
    c.screens.set_blackout_chosen(true, &list);
    c.screens.toggle_blackout_row(2, &list);
    let text = toml::to_string(&c).unwrap();
    assert!(text.contains("blackout_chosen = true"), "{text}");
    let (back, problems) = Config::parse_lenient(&text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(back.screens, c.screens);
    assert_eq!(back.screens.blackout_screens.len(), 2);
    // "All other screens" again: the ticks are kept.
    c.screens.set_blackout_chosen(false, &list);
    let (back, _) = Config::parse_lenient(&toml::to_string(&c).unwrap());
    assert!(!back.screens.blackout_chosen);
    assert_eq!(back.screens.blackout_screens, c.screens.blackout_screens);
    // Never chosen: nothing new written, so an older Lodestar reads the same file.
    let mut plain = Config::default();
    plain.screens.blackout_playing = true;
    let text = toml::to_string(&plain).unwrap();
    assert!(!text.contains("blackout_chosen") && !text.contains("blackout_screens"), "{text}");
    assert!(text.contains("[screens]\nblackout_playing = true\n"), "{text}");
}

#[test]
fn ticking_the_screens_to_black_out() {
    let list = three();
    let mut cfg = ScreensConfig::default();
    // Choosing the ticks starts with every connected screen ticked: nothing changes yet.
    cfg.set_blackout_chosen(true, &list);
    let ticks = |cfg: &ScreensConfig, list: &[Screen]| -> Vec<bool> {
        cfg.blackout_rows(list).iter().map(|r| r.ticked).collect()
    };
    assert_eq!(ticks(&cfg, &list), [true, true, true]);
    assert_eq!(cfg.blackout_rows(&list)[0].label, "1 · ASUS XG27AQDMG (DP-2)");
    // Untick the touchscreen (HDMI-A-1).
    cfg.toggle_blackout_row(2, &list);
    assert_eq!(ticks(&cfg, &list), [true, true, false]);
    assert!(!cfg.blackout_covers(&list[2], &list));
    // The same monitor on another port is still ticked (EDID identity, not the list's order).
    let mut moved = list.clone();
    moved[1].output = "DP-1".into();
    moved.swap(0, 1);
    assert!(cfg.blackout_covers(&moved[0], &moved), "AOC on DP-1");
    // DP-3 unplugged: it is listed last as not connected, still ticked; unticking forgets it.
    let left = vec![list[0].clone(), list[2].clone()];
    let rows = cfg.blackout_rows(&left);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].label, "AOC Q27G3XMN (DP-3) (not connected)");
    assert!(rows[2].ticked && !rows[2].connected);
    cfg.toggle_blackout_row(2, &left);
    assert_eq!(cfg.blackout_screens.len(), 1);
    assert_eq!(ticks(&cfg, &list), [true, false, false]);
    // Tick it again.
    cfg.toggle_blackout_row(1, &list);
    assert_eq!(ticks(&cfg, &list), [true, true, false]);
    // Back to all and to the ticks again: they are as they were.
    cfg.set_blackout_chosen(false, &list);
    assert!(cfg.blackout_covers(&list[2], &list));
    cfg.set_blackout_chosen(true, &list);
    assert_eq!(ticks(&cfg, &list), [true, true, false]);
    assert_eq!(cfg.blackout_choice_label(), BLACKOUT_CHOSEN);
}

/// Two identical monitors (the same EDID identifier, no serial): each tick stays with its own.
#[test]
fn identical_monitors_keep_their_own_ticks() {
    let twin = |o: &str, n: u32| Screen {
        output: o.to_string(),
        model: "Twin".into(),
        id: Some("TWN 1 0".into()),
        number: n,
        index: Some(n as usize - 1),
        ..Default::default()
    };
    let both = vec![twin("DP-1", 1), twin("DP-2", 2)];
    let mut cfg = ScreensConfig { blackout_chosen: true, ..Default::default() };
    cfg.blackout_screens = vec![ScreenRef::of(&both[0])];
    assert!(cfg.blackout_covers(&both[0], &both) && !cfg.blackout_covers(&both[1], &both));
    // Moved to another port (it can't be told from its twin then, as for the screen pickers).
    let moved = vec![twin("DP-3", 1)];
    assert!(cfg.blackout_covers(&moved[0], &moved));
    // Both moved: one tick, one screen covered.
    let swapped = vec![twin("DP-3", 1), twin("DP-4", 2)];
    let rows = cfg.blackout_rows(&swapped);
    assert_eq!(rows.iter().map(|r| r.ticked).collect::<Vec<_>>(), [true, false]);
    // Both ticked, DP-2 unplugged: unticking DP-1 keeps DP-2's tick.
    cfg.blackout_screens = both.iter().map(ScreenRef::of).collect();
    let only_first = vec![twin("DP-1", 1)];
    cfg.toggle_blackout_row(0, &only_first);
    assert_eq!(cfg.blackout_screens.iter().map(|r| r.output.as_str()).collect::<Vec<_>>(), ["DP-2"]);
    assert!(!cfg.blackout_covers(&both[0], &both) && cfg.blackout_covers(&both[1], &both));
}
