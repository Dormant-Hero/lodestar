use super::*;
use std::collections::BTreeMap;

const HOME: &str = "/home/planteduser";

fn input(config: Config, logs_dir: &Path) -> Input {
    let secrets = crate::secrets::in_config(&config).into_values().collect();
    Input {
        config,
        secrets,
        mode: "desktop",
        desktop_theme: "Lodestar".into(),
        controller_theme: "Lodestar".into(),
        counts: vec![("steam".into(), 3)],
        addons: vec!["example 1.0 (on)".into()],
        logs_dir: logs_dir.to_path_buf(),
        home: Some(PathBuf::from(HOME)),
        now: 1_765_981_800,
        offset: 0,
    }
}

fn system() -> System {
    System {
        lines: vec![("Linux".into(), "Test OS".into())],
        user: Some("planteduser".into()),
        host: Some("planted-host".into()),
        accounts: vec!["1412031950".into(), "76561199372297678".into()],
    }
}

/// The guard for the report (as secrets/guard_tests.rs is for config.toml, issue #5): fake
/// keys planted in every secret Lodestar keeps, in add-on secrets and settings, in the accounts
/// it knows, and written into Lodestar's log and a game's log in every way they could be
/// written, never reach the file. Every planted value has "planted" in it.
#[test]
fn no_planted_secret_reaches_the_report() {
    let mut c = Config::default();
    let mut values = BTreeMap::new();
    for k in crate::secrets::KNOWN {
        values.insert(k.name.to_string(), format!("Planted-{}-Zq9", k.name));
    }
    crate::secrets::fill_config(&mut c, &values);
    c.addons.secrets.entry("example".into()).or_default().insert("api_key".into(), "PlantedAddonKey77".into());
    c.addons.settings.entry("example".into()).or_default().insert("username".into(), "PlantedAddonUser".into());
    c.addons.settings.entry("example".into()).or_default().insert("region".into(), "eu".into());
    c.achievements.ra_username = "PlantedRaUser".into();
    c.romm.url = "https://planted-romm.example.net:8443/".into();
    c.scripts.before_start = "export PLANTED_SCRIPT=1".into();
    c.scan.extra_desktop_dirs = vec![PathBuf::from(format!("{HOME}/Games"))];
    let all: Vec<String> = values.values().cloned().chain(["PlantedAddonKey77".to_string()]).collect();

    let dir = tempfile::tempdir().unwrap();
    let mut log = String::from("2026-12-17 15:30:00.000 INFO  lodestar: started\n");
    for v in &all {
        let enc = crate::art::net::encode(v);
        log.push_str(&format!("WARN  lodestar::x: request failed: {v}\n"));
        log.push_str(&format!("WARN  lodestar::x: GET https://x.org/a?key={enc}&q=1\n"));
    }
    for line in [
        "DEBUG lodestar::ach: GET https://retroachievements.org/API/x.php?u=PlantedRaUser&y=PlantedRaQuery&g=1",
        "DEBUG lodestar::net: Authorization: Bearer PlantedBearer",
        "DEBUG lodestar::net: {\"access_token\": \"PlantedJsonToken\"}",
        "INFO  lodestar::launch: X_API_TOKEN=PlantedEnvToken /home/planteduser/game.exe --password PlantedFlag",
        "INFO  lodestar::romm: https://bob:PlantedUrlPass@planted-romm.example.net:8443/api",
        "INFO  lodestar::romm: planted-romm.example.net answered",
        "INFO  lodestar: on planted-host as planteduser, mail planted@example.org",
        r"INFO  lodestar: wine C:\users\PlantedUser\AppData",
        "INFO  lodestar::addon: example: user PlantedAddonUser",
        "INFO  lodestar::scan::steam: steam: library of account 1412031950 (userdata/1412031950/config)",
        "INFO  lodestar::ach: profile 76561199372297678 has 3 games",
    ] {
        log.push_str(line);
        log.push('\n');
    }
    std::fs::write(dir.path().join("lodestar.log"), &log).unwrap();
    std::fs::write(dir.path().join("lodestar.1.log"), &log).unwrap();
    std::fs::write(dir.path().join("7-some-game.log"), format!("# Lodestar: Some Game\n{log}")).unwrap();

    let inp = input(c, dir.path());
    let sys = system();
    let text = build(&inp, &sys, &masker(&inp, &sys));
    for (i, line) in text.lines().enumerate() {
        assert!(!line.to_lowercase().contains("planted"), "line {i} leaks: {line}");
        assert!(!line.contains("1412031950") && !line.contains("76561199372297678"), "line {i} leaks: {line}");
    }
    // What should be there, is.
    for want in [
        "~/Games",
        "~/game.exe",
        "<ra-user>",
        "<romm-server>",
        "<user>",
        "<host>",
        "<email>",
        "<steam-account>",
        "Some Game",
    ] {
        assert!(text.contains(want), "no {want} in\n{text}");
    }
    assert!(text.contains("addons.settings = <set>") || text.contains("addons.settings.example = <set>"), "{text}");
    assert!(text.contains("scripts.before_start = <set>") || text.contains("scripts = <set>"), "{text}");
}

/// Every setting filled with text of the user's own (the guard test's filler) shows as hidden:
/// a setting added later can't put such text into the report either.
#[test]
fn no_setting_text_of_the_users_own_reaches_the_report() {
    let (c, _, _) = crate::secrets::guard_tests::fill::<Config>("");
    let lines = settings_lines(&c);
    assert!(!lines.is_empty());
    for l in &lines {
        assert!(!l.contains("FILLED"), "{l}");
    }
}

#[test]
fn settings_show_only_what_changed() {
    let mut c = Config::default();
    assert!(settings_lines(&c).is_empty(), "{:?}", settings_lines(&c));
    c.start_mode = crate::config::StartMode::Controller;
    c.ui_scale = 1.25;
    c.desktop_theme = "My Own Theme".into();
    let lines = settings_lines(&c);
    assert!(lines.contains(&"start_mode = \"controller\"".to_string()), "{lines:?}");
    assert!(lines.contains(&"ui_scale = 1.25".to_string()), "{lines:?}");
    assert!(lines.contains(&"desktop_theme = <text>".to_string()), "{lines:?}");
    assert_eq!(lines.len(), 3, "{lines:?}");
}

#[test]
fn logs_are_cut_from_the_oldest_end() {
    let text = "one\ntwo\nthree\nfour\n";
    assert_eq!(tail_bytes(text, 100), (text, 0));
    assert_eq!(tail_bytes(text, 12), ("three\nfour\n", 2));
    assert_eq!(tail_bytes(text, 10), ("four\n", 3));
    assert_eq!(tail_bytes("é\néé\n", 5), ("éé\n", 1));
    assert_eq!(tail_bytes("é\néé\n", 4), ("", 2));
}

#[test]
fn newest_start_is_last_and_the_header_says_what_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lodestar.1.log"), "older\n").unwrap();
    std::fs::write(dir.path().join("lodestar.log"), "newer\n").unwrap();
    let inp = input(Config::default(), dir.path());
    let text = build(&inp, &system(), &Masker::default());
    assert!(text.find("older").unwrap() < text.find("newer").unwrap());
    assert!(text.contains(WHAT_IS_IN_IT) && text.contains(WHAT_IS_LEFT_OUT));
    assert!(text.contains("No game started yet."));
    assert!(text.contains("Detailed logging: off."));
}

#[test]
fn names() {
    assert_eq!(file_name(1_765_981_800, 3600), "lodestar-logs-2025-12-17-1530.txt");
    let ids = "# c\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t744c  Navi 31 [Radeon RX 7900 XT]\n\t\t1 2  sub\n10de  NVIDIA\n";
    assert_eq!(
        pci_name(ids, 0x1002, 0x744c).unwrap(),
        "Advanced Micro Devices, Inc. [AMD/ATI] Navi 31 [Radeon RX 7900 XT]"
    );
    assert_eq!(pci_name(ids, 0x1002, 0x1111).unwrap(), "Advanced Micro Devices, Inc. [AMD/ATI]");
    assert_eq!(pci_name(ids, 0x8086, 1), None);
    assert_eq!(os_value("NAME=x\nPRETTY_NAME=\"CachyOS Linux\"\n", "PRETTY_NAME").unwrap(), "CachyOS Linux");
}
