use super::*;
use crate::model::{Game, ItchProton, Source, UserEdits};
use crate::scan::desktop::test_support::ctx;
use std::fs;

/// Windows games in a test home with one Proton build, and what the scan makes of them.
struct Home {
    tmp: tempfile::TempDir,
    ctx: ScanContext,
}

impl Home {
    fn new() -> Home {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = ctx(tmp.path());
        ctx.config.itch_proton = true;
        Home { tmp, ctx }
    }
    fn at(&self, p: &str) -> PathBuf {
        self.tmp.path().join(p)
    }
    fn game(&self, name: &str, files: &[&str]) -> ScannedGame {
        let dir = self.at("itch").join(name);
        for f in files {
            let p = dir.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "MZ").unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        let mut g = ScannedGame::new(Source::Itch, name, name);
        g.launch = Some(LaunchSpec::Url(format!("itch://caves/{name}/launch")));
        g.install_dir = Some(dir);
        g.installed = true;
        g.playtime_secs = Some(47);
        g
    }
    fn proton(&self) -> ProtonVersion {
        ProtonVersion { name: "Made-up Proton 2".into(), path: self.at("protons/two") }
    }
    fn ways(&self) -> Ways<'_> {
        let mut w = Ways::new(&self.ctx);
        let old = ProtonVersion { name: "Made-up Proton 1".into(), path: self.at("protons/one") };
        w.tools = Some((vec![self.proton(), old], Some("umu-run".into())));
        w
    }
    fn add(&self, g: &mut ScannedGame, settings: &str) {
        self.ways().add(g, &serde_json::Value::Null, settings, "7:9".into());
    }
}

fn vias(g: &ScannedGame) -> Vec<&str> {
    g.installs.iter().map(|i| i.via.as_str()).collect()
}
fn held(g: &ScannedGame) -> Option<ItchHeld> {
    g.installs.iter().find_map(|i| i.itch.as_ref()).unwrap().held
}
fn env(l: Option<&LaunchSpec>, k: &str) -> PathBuf {
    let Some(LaunchSpec::Command { env, .. }) = l else { panic!("{l:?}") };
    env.iter().find(|(a, _)| a == k).map(|(_, v)| v.into()).unwrap()
}
/// The scanned game as the library holds it, with these edits.
fn game(g: &ScannedGame, edits: UserEdits) -> Game {
    let mut l = Game::blank(&g.name);
    (l.source, l.source_id) = (g.source, g.source_id.clone());
    l.launch = g.launch.clone();
    l.installs = g.installs.clone();
    l.edits = edits;
    l.with_edits_applied()
}

#[test]
fn a_windows_game_starts_with_proton_unless_something_speaks_for_the_app() {
    let h = Home::new();
    let mut g = h.game("Valley", &["Valley.exe"]);
    let by_app = g.launch.clone();
    h.add(&mut g, "{}");
    assert_eq!((vias(&g), held(&g)), (vec!["proton", "itch"], None));
    assert_eq!(g.launch.as_ref(), Some(&g.installs[0].launch));
    assert_eq!(by_app.as_ref(), Some(&g.installs[1].launch));
    let itch = g.installs[1].itch.clone().unwrap();
    assert_eq!((itch.played_secs, itch.build.as_str()), (47, "7:9"));
    let Some(LaunchSpec::Command { program, args, cwd, .. }) = &g.launch else { panic!() };
    let exe = h.at("itch/Valley/Valley.exe");
    assert_eq!((program.as_str(), args), ("umu-run", &vec![exe.display().to_string()]));
    assert_eq!(cwd.as_deref(), exe.parent());
    assert_eq!(env(g.launch.as_ref(), "PROTONPATH"), h.proton().path);
    assert_eq!(env(g.launch.as_ref(), "WINEPREFIX"), h.at("Games/Lodestar/Valley"));

    let with = |name: &str, files: &[&str], settings: &str, manifest: &str| {
        let mut g = h.game(name, files);
        if !manifest.is_empty() {
            fs::write(g.install_dir.as_ref().unwrap().join(".itch.toml"), manifest).unwrap();
        }
        let by_app = g.launch.clone();
        h.add(&mut g, settings);
        if held(&g).is_some() {
            assert_eq!((vias(&g), &g.launch), (vec!["itch", "proton"], &by_app), "{name}");
        }
        g
    };
    let play = "[[actions]]\nname = \"play\"\npath = \"a.exe\"\n";
    let one: &[&str] = &["a.exe"];
    let why = |g: ScannedGame| held(&g);
    assert_eq!(why(with("Key", one, "", &format!("{play}scope = \"profile:me\"\n"))), Some(ItchHeld::Key));
    assert_eq!(why(with("Box", one, "", &format!("{play}sandbox = true\n"))), Some(ItchHeld::Sandbox));
    assert_eq!(why(with("Box 2", one, r#"{"sandbox":true}"#, "")), Some(ItchHeld::Sandbox));
    assert_eq!(why(with("Own", one, r#"{"commandTemplate":"x %command%"}"#, "")), Some(ItchHeld::Command));
    assert_eq!(why(with("Own 2", one, r#"{"commandTemplate":" "}"#, "")), None);
    assert_eq!(why(with("None", &["read.me"], "", "")), Some(ItchHeld::NoProgram));
    let two = with("Two", &["a.exe", "b.exe"], "", "");
    let programs = &two.installs[0].itch.as_ref().unwrap().programs;
    assert_eq!((held(&two), programs.len()), (Some(ItchHeld::Several), 2));
    assert_eq!(why(with("Two 2", &["a.exe", "b.exe"], r#"{"launchTarget":"b.exe"}"#, "")), None);
    let args = with("Args", one, "", &format!("{play}args = [\"-x\", \"y z\"]\n"));
    assert!(matches!(&args.launch, Some(LaunchSpec::Command { args, .. }) if args[1..] == ["-x", "y z"]));
}

#[test]
fn the_apps_sandbox_the_switch_and_a_missing_proton_leave_it_to_the_app() {
    let mut h = Home::new();
    fs::create_dir_all(h.at("itch-config")).unwrap();
    let isolated = |text: &str| {
        fs::write(h.at("itch-config/preferences.json"), text).unwrap();
        let mut w = h.ways();
        w.of_app(&h.at("itch-config"));
        w.isolate
    };
    assert!(isolated(r#"{"isolateApps":true,"lang":"x"}"#));
    for text in [r#"{"isolateApps":false}"#, "{}", "broken", ""] {
        assert!(!isolated(text), "{text}");
    }
    let mut w = h.ways();
    w.isolate = true;
    let mut g = h.game("A", &["a.exe"]);
    w.add(&mut g, &serde_json::Value::Null, "", String::new());
    assert_eq!(held(&g), Some(ItchHeld::Sandbox));
    let mut g = h.game("A", &["a.exe"]);
    w.add(&mut g, &serde_json::Value::Null, r#"{"sandbox":false}"#, String::new());
    assert_eq!(held(&g), None, "the game's own setting comes first");

    w.tools = Some((vec![], None));
    let mut g = h.game("A", &["a.exe"]);
    w.add(&mut g, &serde_json::Value::Null, "", String::new());
    assert_eq!((vias(&g), held(&g)), (vec!["itch", "proton"], Some(ItchHeld::NoProton)));
    assert!(matches!(g.launch, Some(LaunchSpec::Url(_))));
    assert_eq!(game(&g, UserEdits::default()).launch_vias(), ["itch"], "nothing to choose");
    let own = game(&g, UserEdits { launch_via: Some("proton".into()), ..Default::default() });
    assert!(own.itch_with_proton() && own.launch_vias().len() == 2, "chosen while there was one");

    h.ctx.config.itch_proton = false;
    let mut g = h.game("A", &["a.exe"]);
    h.add(&mut g, "");
    assert_eq!((vias(&g), held(&g)), (vec!["itch", "proton"], Some(ItchHeld::Switch)));
}

#[test]
fn every_game_gets_a_prefix_nobody_uses() {
    let h = Home::new();
    fs::create_dir_all(h.at("Games/Lodestar/Taken")).unwrap();
    let mut w = h.ways();
    let mut prefix = |name: &str| {
        let mut g = h.game(name, &["a.exe"]);
        w.add(&mut g, &serde_json::Value::Null, "", String::new());
        env(g.launch.as_ref(), "WINEPREFIX")
    };
    assert_eq!(prefix("Taken"), h.at("Games/Lodestar/Taken (itch)"));
    assert_eq!(prefix("Free"), h.at("Games/Lodestar/Free"));
    assert_eq!(prefix("Free"), h.at("Games/Lodestar/Free (itch)"), "two games of one name");
    assert_eq!(prefix("Free"), h.at("Games/Lodestar/Free (itch 2)"));
}

#[test]
fn what_itch_found_is_used_but_no_installer() {
    let v = serde_json::json!({"candidates": [
        {"path": "setup-game.exe", "flavor": "windows", "windowsInfo": {"installerType": "inno"}},
        {"path": "sub/a.exe", "flavor": "windows", "windowsInfo": {"gui": true}},
        {"path": "go.bat", "flavor": "windows-script"},
        {"path": "game.sh", "flavor": "script"},
    ]});
    assert_eq!(listed(&v), ["sub/a.exe", "go.bat"]);
    assert!(listed(&serde_json::json!({"candidates": null})).is_empty());
}

#[test]
fn the_players_choices_are_laid_over_the_scans() {
    let h = Home::new();
    let mut g = h.game("Two", &["a.exe", "b.exe"]);
    h.add(&mut g, "");
    let itch = ItchProton {
        program: Some(h.at("itch/Two/b.exe")),
        proton: Some(h.at("protons/one")),
        prefix: Some(h.at("pfx")),
        ..Default::default()
    };
    // On Automatic this game stays with the app, whatever else is set for Proton, until its program is chosen.
    let unknown = ItchProton { program: None, ..itch.clone() };
    let auto = game(&g, UserEdits { itch: unknown, ..Default::default() });
    assert!(!auto.itch_with_proton() && matches!(auto.launch, Some(LaunchSpec::Url(_))));
    let auto = game(&g, UserEdits { itch: itch.clone(), ..Default::default() });
    assert!(auto.itch_with_proton() && matches!(auto.launch, Some(LaunchSpec::Command { .. })));
    let own = game(&g, UserEdits { itch, launch_via: Some("proton".into()), ..Default::default() });
    assert!(own.itch_with_proton());
    assert_eq!(own.itch_game().unwrap().held, Some(ItchHeld::Several));
    assert_eq!(env(own.launch.as_ref(), "WINEPREFIX"), h.at("pfx"));
    assert_eq!(env(own.launch.as_ref(), "PROTONPATH"), h.at("protons/one"));
    let Some(LaunchSpec::Command { args, cwd, .. }) = &own.launch else { panic!() };
    assert_eq!(args, &[h.at("itch/Two/b.exe").display().to_string()]);
    assert_eq!(cwd.as_deref(), Some(h.at("itch/Two").as_path()));

    // Without umu Proton's own script runs it: that follows the build too.
    let two = h.proton();
    let own = addgame::windows_launch_with(&h.at("a.exe"), &two, &h.at("p"), None, h.tmp.path());
    let over = ItchProton { proton: Some(h.at("protons/one")), program: Some(h.at("b.exe")), ..Default::default() };
    let l = over.over(&own);
    let LaunchSpec::Command { program, args, .. } = &l else { panic!() };
    assert_eq!(Path::new(program), h.at("protons/one/proton"));
    assert_eq!(args, &["run".to_string(), h.at("b.exe").display().to_string()]);
    assert_eq!(env(Some(&l), "STEAM_COMPAT_DATA_PATH"), h.at("p"));
    assert_eq!(ItchProton::default().over(&own), own);
}
