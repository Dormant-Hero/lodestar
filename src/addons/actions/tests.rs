use super::*;
use crate::addons::manifest;
use crate::model::ScannedGame;
use std::path::Path;
use std::time::Duration;

const HEAD: &str = "contract = 2\nid = \"shop\"\nname = \"Shop\"\nexec = \"main.sh\"\n";

fn parse(text: &str) -> anyhow::Result<crate::addons::Manifest> {
    manifest::parse(&format!("{HEAD}{text}"))
}

#[test]
fn manifest_actions() {
    let m = parse(
        "capabilities = [\"library\", \"actions\"]\n\
         [[actions]]\nid = \"open-page\"\nlabel = \" Open on Shop \"\n\
         [[actions]]\nid = \"sign_in\"\nlabel = \"Sign in again\"\nscope = \"Addon\"\n\
         [[actions]]\nid = \"later\"\nscope = \"collection\"\n",
    )
    .unwrap();
    assert!(m.unsupported().is_empty(), "\"actions\" is a capability this Lodestar knows");
    let got: Vec<(&str, &str, &str)> =
        m.actions.iter().map(|a| (a.id.as_str(), a.label.as_str(), a.scope.as_str())).collect();
    assert_eq!(
        got,
        [
            ("open-page", "Open on Shop", "game"),
            ("sign_in", "Sign in again", "addon"),
            ("later", "later", "collection")
        ]
    );

    let bidi = parse("capabilities = [\"actions\"]\n[[actions]]\nid = \"a\"\nlabel = \"Open \\u202Eevil\"\n").unwrap();
    assert_eq!(bidi.actions[0].label, "a", "a label with direction characters falls back to the id");
    let long =
        parse(&format!("capabilities = [\"actions\"]\n[[actions]]\nid = \"a\"\nlabel = \"{}\"\n", "x".repeat(200)))
            .unwrap();
    assert_eq!(long.actions[0].label.chars().count(), 61, "60 characters and an ellipsis");

    for (bad, why) in [
        ("capabilities = [\"library\"]\n[[actions]]\nid = \"a\"\n", "without the capability"),
        ("capabilities = [\"actions\"]\n[[actions]]\nid = \"a b\"\n", "bad id"),
        ("capabilities = [\"actions\"]\n[[actions]]\nlabel = \"No id\"\n", "missing id"),
        ("capabilities = [\"actions\"]\n[[actions]]\nid = \"a\"\n[[actions]]\nid = \"a\"\n", "twice"),
    ] {
        assert!(parse(bad).is_err(), "{why} should be refused");
    }
    let many: String = (0..=manifest::MAX_ACTIONS).map(|i| format!("[[actions]]\nid = \"a{i}\"\n")).collect();
    assert!(parse(&format!("capabilities = [\"actions\"]\n{many}")).is_err(), "too many");

    // Contract 1 never read `actions`: whatever shape it has, the add-on loads as before.
    for v1 in ["[[actions]]\nid = \"a\"\n", "actions = \"yes\"\n", "actions = [1, 2]\n"] {
        let m = manifest::parse(&format!("id = \"old\"\nexec = \"x\"\n{v1}")).unwrap();
        assert!(m.actions.is_empty(), "{v1}");
    }
}

#[test]
fn replies() {
    let p = |s: &str| parse_reply(&serde_json::from_str(s).unwrap());
    assert_eq!(p(r#"{"ok": true}"#).unwrap(), Outcome::default());
    assert_eq!(p("{}").unwrap(), Outcome::default());
    assert!(p(r#"{"ok": false}"#).is_err());
    let open = p(r#"{"open_url": " https://shop.example/game/RJ1 "}"#).unwrap();
    assert_eq!(open.open_url.as_deref(), Some("https://shop.example/game/RJ1"));
    assert!(p(r#"{"open_url": "HTTPS://shop.example/"}"#).is_ok());
    for bad in [
        "http://shop.example/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "steam://run/1",
        "https://",
        "https://a b",
        "/home/u/x",
    ] {
        assert!(p(&format!(r#"{{"open_url": "{bad}"}}"#)).is_err(), "{bad}");
    }
    assert!(p(r#"{"open_url": 5}"#).is_err());
    let msg = p(r#"{"message": "  Signed in\nagain  ", "open_url": "https://shop.example/"}"#).unwrap();
    assert_eq!(msg.message.as_deref(), Some("Signed in again"));
    assert!(msg.open_url.is_some());
    assert_eq!(p(r#"{"message": "   "}"#).unwrap().message, None);
    let hidden = p("{\"message\": \"Hi\\u001b[2J \\u202ethere\"}").unwrap();
    assert_eq!(hidden.message.as_deref(), Some("Hi[2J there"), "no control or direction characters");
    let long = p(&format!(r#"{{"message": "{}"}}"#, "y".repeat(1000))).unwrap();
    assert_eq!(long.message.unwrap().chars().count(), MAX_MESSAGE + 1);
}

/// Add-on `id` in `addons` with actions; its script records its command line and request in
/// `<addons>/<id>.log` and prints `reply`.
fn actions_addon(addons: &Path, id: &str, reply: &str) {
    let dir = addons.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("addon.toml"),
        format!(
            "contract = 2\nid = \"{id}\"\nname = \"{id} name\"\nexec = \"main.sh\"\n\
             capabilities = [\"library\", \"actions\"]\n\
             [[actions]]\nid = \"open-page\"\nlabel = \"Open on Shop\"\n\
             [[actions]]\nid = \"sign-in\"\nlabel = \"Sign in again\"\nscope = \"addon\"\n"
        ),
    )
    .unwrap();
    let log = addons.join(format!("{id}.log"));
    crate::test_support::write_exe(
        &dir.join("main.sh"),
        format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\ncat >> '{}'\necho >> '{}'\necho '{reply}'\n",
            log.display(),
            log.display(),
            log.display()
        ),
    );
}

fn cfg(ids: &[&str]) -> AddonsConfig {
    AddonsConfig { enabled: ids.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

fn addon_game(addon: &str, id: &str) -> Game {
    let mut db = crate::db::Db::open_memory().unwrap();
    db.merge_scan(&[ScannedGame::new(Source::Addon, format!("{addon}:{id}"), "G")], &[Source::Addon]).unwrap();
    db.load_all().unwrap().remove(0)
}

#[test]
fn items_only_for_the_add_ons_own_games_while_it_is_on() {
    let tmp = tempfile::tempdir().unwrap();
    let addons = tmp.path().join("addons");
    actions_addon(&addons, "shop", "{}");
    actions_addon(&addons, "other", "{}");
    let mut mgr = AddonManager::new(addons.clone());
    mgr.refresh();
    let on = cfg(&["shop", "other"]);
    let items = game_items(&mgr, &on, &addon_game("shop", "RJ1"));
    assert_eq!(
        items,
        [MenuItem {
            addon: "shop".into(),
            id: "open-page".into(),
            label: "Open on Shop".into(),
            game: Some("RJ1".into())
        }]
    );
    assert!(game_items(&mgr, &cfg(&["other"]), &addon_game("shop", "RJ1")).is_empty(), "switched off");
    assert!(game_items(&mgr, &on, &addon_game("gone", "RJ1")).is_empty(), "not installed");
    let mut steam = addon_game("shop", "RJ1");
    steam.source = Source::Steam;
    assert!(game_items(&mgr, &on, &steam).is_empty(), "not an add-on game");

    let info = mgr.get("shop").unwrap();
    let card = addon_items(info, &on);
    assert_eq!(card.len(), 1);
    assert_eq!((card[0].id.as_str(), card[0].game.as_deref()), ("sign-in", None));
    assert!(addon_items(info, &cfg(&[])).is_empty());

    // Broken (its program is gone): nothing to click.
    std::fs::remove_file(addons.join("shop/main.sh")).unwrap();
    mgr.refresh();
    assert!(game_items(&mgr, &on, &addon_game("shop", "RJ1")).is_empty());
}

#[test]
fn running_an_action_asks_the_add_on() {
    let tmp = tempfile::tempdir().unwrap();
    let addons = tmp.path().join("addons");
    actions_addon(&addons, "shop", r#"{"open_url": "https://shop.example/RJ1", "message": "Opened"}"#);
    let mut mgr = AddonManager::new(addons.clone());
    mgr.refresh();
    let on = cfg(&["shop"]);
    let item = game_items(&mgr, &on, &addon_game("shop", "RJ1")).remove(0);
    let out = mgr.run_action(&item, &on).unwrap();
    assert_eq!(out.open_url.as_deref(), Some("https://shop.example/RJ1"));
    assert_eq!(out.message.as_deref(), Some("Opened"));
    let card = addon_items(mgr.get("shop").unwrap(), &on).remove(0);
    mgr.run_action(&card, &on).unwrap();
    let log = std::fs::read_to_string(addons.join("shop.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines[0], "action");
    let req: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(req, serde_json::json!({"id": "open-page", "game": "RJ1"}));
    let req: Value = serde_json::from_str(lines[3]).unwrap();
    assert_eq!(req, serde_json::json!({"id": "sign-in"}), "an add-on action names no game");

    // Only what the add-on declares, in its own place, and only while it is on.
    let calls = || std::fs::read_to_string(addons.join("shop.log")).unwrap().lines().count();
    let before = calls();
    let made_up = MenuItem { id: "rm-rf".into(), ..item.clone() };
    assert!(mgr.run_action(&made_up, &on).is_err());
    let wrong_place = MenuItem { game: None, ..item.clone() };
    assert!(mgr.run_action(&wrong_place, &on).is_err());
    assert!(mgr.run_action(&item, &cfg(&[])).is_err());
    assert_eq!(calls(), before, "none of those ran the add-on");
}

#[test]
fn the_app_opens_https_and_shows_notices_and_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.no_launch = true; // opening the address is only logged
    let addons = st.addons.addons_dir().to_path_buf();
    actions_addon(&addons, "shop", r#"{"open_url": "https://shop.example/RJ1", "message": "Opened the page"}"#);
    actions_addon(&addons, "bad", r#"{"open_url": "file:///etc/passwd"}"#);
    st.config.addons.enabled = vec!["shop".into(), "bad".into()];
    st.refresh_addons();
    let item = |addon: &str| MenuItem {
        addon: addon.into(),
        id: "open-page".into(),
        label: "Open on Shop".into(),
        game: Some("RJ1".into()),
    };
    st.run_addon_action(item("shop"));
    st.run_addon_action(item("bad"));
    let has = |st: &crate::app::AppState, s: &str| st.toasts.iter().any(|t| t.text.contains(s));
    let done = st.poll_until(Duration::from_secs(10), |st| has(st, "Opened the page") && has(st, "isn't an https"));
    let texts: Vec<&str> = st.toasts.iter().map(|t| t.text.as_str()).collect();
    assert!(done, "{texts:?}");
    assert!(has(&st, "shop name: Opened the page"));
    assert!(has(&st, "Open skipped (screenshot run): https://shop.example/RJ1"));
    let err = st.toasts.iter().find(|t| t.text.contains("isn't an https")).unwrap();
    assert!(err.error && err.text.starts_with("Couldn't do “Open on Shop”"), "{}", err.text);
    assert!(!has(&st, "file:///etc/passwd"));
}
