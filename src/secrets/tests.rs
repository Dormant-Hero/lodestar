use super::file::KeysFile;
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn map(v: &[(&str, &str)]) -> BTreeMap<String, String> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// A config.toml from before the keys moved out, with every built-in secret set.
pub(super) const OLD_CONFIG: &str = r#"
[metadata]
steam_store = true
steamgriddb_key = "TESTKEY-sgdb"
igdb_client_id = "TESTKEY-igdb-id"
igdb_client_secret = "TESTKEY-igdb-secret"
thegamesdb_key = "TESTKEY-tgdb"

[achievements]
steam_web_api_key = "TESTKEY123"
ra_username = "player"
ra_api_key = "TESTKEY-ra"

[romm]
url = "http://192.168.1.10:8080"
token = "TESTKEY-rmm"
username = "TESTKEY-user"
password = "TESTKEY-pass"
"#;

#[test]
fn every_secret_in_the_config_has_a_name_and_comes_back() {
    let (c, problems) = Config::parse_lenient(OLD_CONFIG);
    assert!(problems.is_empty(), "{problems:?}");
    let found = in_config(&c);
    assert_eq!(found.len(), KNOWN.len(), "{found:?}");
    assert_eq!(found["steam-web-api-key"], "TESTKEY123");
    assert_eq!(c.secrets_in_file.values(), &found, "what config.toml held is remembered until it moves");
    let mut empty = Config::default();
    fill_config(&mut empty, &found);
    assert_eq!(in_config(&empty), found);
    assert_eq!(empty.achievements.steam_web_api_key.as_deref(), Some("TESTKEY123"));
    assert_eq!(label("steam-web-api-key"), "Lodestar: Steam Web API key");
}

#[test]
fn debug_output_never_shows_a_key() {
    let (mut c, _) = Config::parse_lenient(OLD_CONFIG);
    c.addons.secrets.entry("foo".into()).or_default().insert("token".into(), "TESTKEY-addon".into());
    let shown = format!("{c:?}");
    assert!(!shown.contains("TESTKEY"), "{shown}");
    assert!(shown.contains("steam-web-api-key") && shown.contains("token"), "names only: {shown}");
    // What the secrets thread reports, too.
    let report = Report { holds: Some(in_config(&c)), ..Default::default() };
    let shown = format!("{report:?}");
    assert!(!shown.contains("TESTKEY") && shown.contains("steam-web-api-key"), "{shown}");
}

#[test]
fn a_key_typed_meanwhile_is_not_overwritten() {
    let mut c = Config::default();
    c.metadata.steamgriddb_key = Some("typed".into());
    c.metadata.thegamesdb_key = Some("  ".into());
    fill_config(&mut c, &map(&[("steamgriddb-key", "stored"), ("thegamesdb-key", "stored-tgdb")]));
    assert_eq!(c.metadata.steamgriddb_key.as_deref(), Some("typed"));
    assert_eq!(c.metadata.thegamesdb_key.as_deref(), Some("stored-tgdb"), "a blank field takes the stored one");
}

#[test]
fn addon_secrets_leave_the_ordinary_settings() {
    let (mut c, _) = Config::parse_lenient("[addons.settings.foo]\ntoken = \"TESTKEY-addon\"\nregion = \"eu\"\n");
    let moved = c.addons.split_secrets([("foo", "token"), ("bar", "token")]);
    assert_eq!(moved, vec![("addon/foo/token".to_string(), "TESTKEY-addon".to_string())]);
    assert_eq!(c.addons.settings["foo"].len(), 1);
    assert_eq!(in_config(&c)["addon/foo/token"], "TESTKEY-addon");
    assert_eq!(label("addon/foo/token"), "Lodestar: foo add-on, token");
    let text = toml::to_string_pretty(&c).unwrap();
    assert!(!text.contains("TESTKEY") && text.contains("region"), "{text}");
    // Stored ones come back where the add-on reads them.
    let mut fresh = Config::default();
    fill_config(&mut fresh, &map(&[("addon/foo/token", "x")]));
    assert_eq!(fresh.addons.secrets["foo"]["token"], "x");
}

#[test]
fn saving_writes_no_secret_once_moved_and_the_file_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, OLD_CONFIG).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut c = Config::load_file(&path);
    // Not moved yet: saving keeps every key where it was.
    c.save(&path).unwrap();
    assert_eq!(mode(&path), 0o600);
    let again = Config::load_file(&path);
    assert_eq!(in_config(&again), in_config(&c));
    // A key changed before it moved: the old one isn't written back.
    c.metadata.thegamesdb_key = Some("TESTKEY-new".into());
    c.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("TESTKEY-tgdb") && !text.contains("TESTKEY-new"), "{text}");
    // All moved: none of them is in the file, and every other setting is.
    c.secrets_in_file = Default::default();
    c.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ra_username = \"player\"") && text.contains("192.168.1.10"), "{text}");
    let back = Config::load_file(&path);
    assert!(in_config(&back).is_empty());
    assert_eq!(back.achievements.ra_username, "player");
}

#[test]
fn a_config_without_keys_loads_as_before() {
    let (c, problems) = Config::parse_lenient("[metadata]\nsteam_store = false\n[romm]\nurl = \"http://x\"\n");
    assert!(problems.is_empty());
    assert!(in_config(&c).is_empty() && c.secrets_in_file.values().is_empty());
    assert!(!c.metadata.steam_store);
    // An older Lodestar reads what this one writes: the same settings, no keys.
    let text = toml::to_string_pretty(&c).unwrap();
    assert_eq!(Config::parse_lenient(&text).0, c);
}

#[test]
fn the_backup_of_a_broken_config_has_no_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, format!("ui_scale = \"big\"\n{OLD_CONFIG}")).unwrap();
    let c = Config::load_file(&path);
    assert_eq!(c.achievements.steam_web_api_key.as_deref(), Some("TESTKEY123"), "the keys are still used");
    let bak = dir.path().join("config.toml.bak");
    let text = std::fs::read_to_string(&bak).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ui_scale = \"big\"") && text.contains("ra_username"), "{text}");
    assert_eq!(mode(&bak), 0o600);
}

/// The same config through a start: the keys in its inline tables move into the keys file, and
/// neither config.toml nor its copy keeps them.
#[test]
fn keys_in_inline_tables_of_a_broken_config_move_and_leave_no_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon_with_a_key(&mut st, "foo");
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\nromm = { url = \"u\", password = \"TESTKEY-pass\" }\n\
         achievements = { steam_web_api_key = \"TESTKEY-steam\" }\n\
         addons.settings.foo = { api_key = \"TESTKEY-addon\" }\n",
    );
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(
        keys,
        map(&[
            ("addon/foo/api_key", "TESTKEY-addon"),
            ("romm-password", "TESTKEY-pass"),
            ("steam-web-api-key", "TESTKEY-steam")
        ])
    );
    let bak = std::fs::read_to_string(file.with_extension("toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY"), "{bak}");
    assert_eq!(bak, "ui_scale = = 2\n");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
}

/// In an inline table over several lines, a line may start with the comma before its key
/// (`, password = "…"`, valid TOML 1.1). In a broken config.toml that key is still found, so it
/// moves and leaves the copy, and isn't read as a setting named `,password`.
#[test]
fn a_key_after_a_leading_comma_in_a_broken_config_moves() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    for (text, name) in [
        ("x = = 1\nromm = {\n  url = \"u\"\n  , password = \"TESTKEY-cl\"\n}\n", "romm-password"),
        ("x = = 1\nromm = {\n  url = \"u\" # c\n  # c2\n  ,password = \"TESTKEY-cl\" }\n", "romm-password"),
        ("x = = 1\nmetadata = {\n  wikipedia = true\n  , steamgriddb_key = \"TESTKEY-cl\"\n}\n", "steamgriddb-key"),
    ] {
        assert!(!strip_from_text(text, &names).text.contains("TESTKEY"), "{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert_eq!(in_config(&c), map(&[(name, "TESTKEY-cl")]), "{text}");
    }
    let mut c = Config::default();
    recover_from_text(&mut c, "x = = 1\naddons.settings.foo = {\n  region = \"eu\"\n  , api_key = \"TESTKEY-cl\"\n}\n");
    assert_eq!(c.addons.settings["foo"], map(&[("api_key", "TESTKEY-cl"), ("region", "eu")]));
}
/// The same through a start: the keys move into the keys file, and neither config.toml nor
/// its copy keeps them.
#[test]
fn keys_beside_other_settings_on_a_line_of_a_broken_config_move_and_leave_no_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon_with_a_key(&mut st, "foo");
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\n\
         romm = {\n  url = \"u\", password = \"TESTKEY-pass\",\n}\n\
         achievements = {\n  show = true,\n  ra_username = \"p\", steam_web_api_key = \"TESTKEY-steam\" }\n\
         addons = { settings = {\n  bar = { api_key = \"keep\" }, foo = { api_key = \"TESTKEY-addon\" },\n} }\n",
    );
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(
        keys,
        map(&[
            ("addon/foo/api_key", "TESTKEY-addon"),
            ("romm-password", "TESTKEY-pass"),
            ("steam-web-api-key", "TESTKEY-steam"),
        ])
    );
    let bak = std::fs::read_to_string(file.with_extension("toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY"), "{bak}");
    assert_eq!(bak, "ui_scale = = 2\nromm = {\n}\nachievements = {\n  show = true,\naddons = { settings = {\n} }\n");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
}

/// The same shapes through a start: keys over several lines move into the keys file, and
/// neither config.toml nor its copy keeps them.
#[test]
fn keys_over_several_lines_in_a_broken_config_move_and_leave_no_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon_with_a_key(&mut st, "foo");
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\n\
         romm = {\n  url = \"u\",\n  password = \"TESTKEY-pass\",\n}\n\
         addons = { settings = {\n  foo = { api_key = \"TESTKEY-addon\" },\n} }\n\
         [achievements]\nsteam_web_api_key = \"\"\"\nTESTKEY-steam\"\"\"\n\
         [metadata]\nsteamgriddb_key = '''TESTKEY-sgdb'''\n",
    );
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(
        keys,
        map(&[
            ("addon/foo/api_key", "TESTKEY-addon"),
            ("romm-password", "TESTKEY-pass"),
            ("steam-web-api-key", "TESTKEY-steam"),
            ("steamgriddb-key", "TESTKEY-sgdb"),
        ])
    );
    let bak = std::fs::read_to_string(file.with_extension("toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY"), "{bak}");
    assert!(bak.contains("ui_scale = = 2") && bak.contains("  url = \"u\",\n}"), "{bak}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
}

/// An older Lodestar's config.toml and .bak (0644, with keys), in a settings folder that is
/// read-only: nothing can be saved there, but both files are made private at start.
#[test]
fn a_config_in_a_read_only_folder_is_made_private_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    crate::test_support::write_file(&file, "ui_scale = 2.0\n[romm]\npassword = \"TESTKEY-pass\"\n");
    crate::test_support::write_file(&bak, "ui_scale = 2.0\n[romm]\npassword = \"TESTKEY-pass\"\n");
    for f in [&file, &bak] {
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let dir = st.paths.config_dir.clone();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let settled = st.poll_until(Duration::from_secs(20), |st| st.secrets.ready);
    let modes = (mode(&file), mode(&bak));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(settled);
    assert_eq!(modes, (0o600, 0o600));
    assert!(std::fs::read_to_string(&file).unwrap().contains("TESTKEY-pass"), "nothing could move");
}

/// A dotfiles folder with config.toml and its copy (0644, keys in both), linked into the
/// settings folder as stow does. The links stay, and the files they point to lose their keys
/// and become private.
#[test]
fn a_linked_config_keeps_its_link_and_loses_its_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dots = tmp.path().join("dotfiles").join("lodestar");
    let (target, target_bak) = (dots.join("config.toml"), dots.join("config.toml.bak"));
    crate::test_support::write_file(&target, OLD_CONFIG);
    crate::test_support::write_file(&target_bak, format!("ui_scale = \"big\"\n{OLD_CONFIG}"));
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    std::fs::create_dir_all(&st.paths.config_dir).unwrap();
    for (link, to) in [(&file, &target), (&bak, &target_bak)] {
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(to, link).unwrap();
    }
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    assert_eq!(KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap().len(), KNOWN.len());
    for (link, to) in [(&file, &target), (&bak, &target_bak)] {
        assert_eq!(std::fs::read_link(link).unwrap(), *to, "the link stays");
        let text = std::fs::read_to_string(to).unwrap();
        assert!(!text.contains("TESTKEY") && text.contains("ra_username"), "{text}");
        assert_eq!(mode(to), 0o600);
    }
    assert!(!st.keys_place_text().0.contains("link"), "{}", st.keys_place_text().0);
}

/// A config.toml linked to a file with keys that Lodestar can't write through (its folder is
/// read-only): Settings says so plainly, and Lodestar works on, saving a file of its own in
/// its place.
#[test]
fn a_link_lodestar_cannot_keep_private_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dots = tmp.path().join("dotfiles");
    let target = dots.join("config.toml");
    crate::test_support::write_file(&target, OLD_CONFIG);
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
    let file = st.paths.config_file();
    std::fs::create_dir_all(&st.paths.config_dir).unwrap();
    std::os::unix::fs::symlink(&target, &file).unwrap();
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o500)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let moved = st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty());
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(moved);
    let line = st.keys_place_text().0;
    let said = format!("Your config.toml is a link to {}, which Lodestar can't save to", target.display());
    assert!(line.contains(&said) && line.contains("remove them there by hand"), "{line}");
    assert!(line.contains("From its next save, Lodestar keeps a private config.toml of its own"), "{line}");
    assert!(!line.contains("TESTKEY"), "{line}");
    assert_eq!(KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap().len(), KNOWN.len());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(std::fs::symlink_metadata(&file).unwrap().is_file() && !text.contains("TESTKEY"), "{text}");
    assert_eq!((mode(&file), mode(&target)), (0o600, 0o600), "the user's own file is made private all the same");
}

/// The same link to a file without keys: nothing to remove by hand, so nothing is said, and with
/// nothing to save the link stays (it would be said again at every start otherwise).
#[test]
fn a_link_lodestar_cannot_save_to_is_not_said_without_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dots = tmp.path().join("dotfiles");
    let target = dots.join("config.toml");
    crate::test_support::write_file(&target, "ui_scale = 2.0\n[romm]\nurl = \"u\"\n");
    let file = st.paths.config_file();
    std::fs::create_dir_all(&st.paths.config_dir).unwrap();
    std::os::unix::fs::symlink(&target, &file).unwrap();
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o500)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let ready = st.poll_until(Duration::from_secs(20), |st| st.secrets.ready);
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(ready);
    let line = st.keys_place_text().0;
    assert!(!line.contains("link"), "{line}");
    assert_eq!(std::fs::read_link(&file).unwrap(), target, "nothing saved, so the link stays");
}

/// A config.toml that is also saved under another name (a hard link from a dotfiles folder):
/// saving gives config.toml a file of its own and the keys move, but the other name keeps the
/// old file, so Settings says where the keys still are.
#[test]
fn a_config_with_a_second_name_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let other = tmp.path().join("dotfiles").join("lodestar.toml");
    crate::test_support::write_file(&other, OLD_CONFIG);
    let file = st.paths.config_file();
    std::fs::create_dir_all(&st.paths.config_dir).unwrap();
    std::fs::hard_link(&other, &file).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let line = st.keys_place_text().0;
    assert!(line.contains("Your config.toml is also saved under another name (a hard link)"), "{line}");
    assert!(line.contains("remove them there by hand") && !line.contains("TESTKEY"), "{line}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
    assert_eq!(mode(&other), 0o600, "the other name's file is private all the same");
}

#[test]
fn the_keys_file_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let f = KeysFile::in_dir(&dir.path().join("lodestar"));
    assert!(f.read_all().unwrap().is_empty() && !f.exists());
    f.put("steam-web-api-key", "TESTKEY123").unwrap();
    f.put("addon/foo/token", "TESTKEY-2").unwrap();
    assert_eq!(mode(&f.path), 0o600);
    assert_eq!(mode(&dir.path().join("lodestar")), 0o700, "a folder Lodestar made is private too");
    assert_eq!(f.read_all().unwrap(), map(&[("addon/foo/token", "TESTKEY-2"), ("steam-web-api-key", "TESTKEY123")]));
    f.delete("addon/foo/token").unwrap();
    assert_eq!(f.read_all().unwrap().len(), 1);
    // One others could read (copied in by hand) is made private when read.
    std::fs::set_permissions(&f.path, std::fs::Permissions::from_mode(0o644)).unwrap();
    f.read_all().unwrap();
    assert_eq!(mode(&f.path), 0o600);
}

fn file_keeper(config_dir: &Path, from_config: BTreeMap<String, String>) -> Keeper {
    Keeper::start(Start {
        bus: None,
        config_dir: config_dir.to_path_buf(),
        application: "lodestar".into(),
        from_config,
        recorded: Default::default(),
        cleared: Default::default(),
        wake: Box::new(|| {}),
    })
}

fn next(k: &Keeper) -> Report {
    k.wait(Duration::from_secs(20)).expect("a report from the secrets thread")
}

#[test]
fn without_a_keyring_keys_move_to_the_private_file() {
    let dir = tempfile::tempdir().unwrap();
    let from_config = map(&[("steam-web-api-key", "TESTKEY123"), ("romm-token", "TESTKEY-rmm")]);
    let k = file_keeper(dir.path(), from_config.clone());
    let r = next(&k);
    assert_eq!(r.place, Some(Place::File(dir.path().join("secrets.toml"))));
    assert_eq!(r.holds.as_ref(), Some(&from_config));
    assert_eq!(r.moved, vec!["romm-token".to_string(), "steam-web-api-key".to_string()]);
    assert!(r.loaded && r.problems.is_empty() && !r.waiting);
    let f = KeysFile::in_dir(dir.path());
    assert_eq!(f.read_all().unwrap(), from_config);
    assert_eq!(mode(&f.path), 0o600);
}

#[test]
fn saved_settings_store_changes_and_remove_cleared_keys() {
    let dir = tempfile::tempdir().unwrap();
    let f = KeysFile::in_dir(dir.path());
    f.put("steam-web-api-key", "TESTKEY123").unwrap();
    f.put("romm-token", "TESTKEY-rmm").unwrap();
    // A newer Lodestar's secret: this one leaves it alone.
    f.put("some-later-key", "TESTKEY-later").unwrap();
    let k = file_keeper(dir.path(), BTreeMap::new());
    assert_eq!(next(&k).holds.unwrap().len(), 3);
    k.sync(map(&[("steam-web-api-key", "TESTKEY456"), ("thegamesdb-key", "TESTKEY-tgdb")]));
    assert!(next(&k).problems.is_empty());
    assert_eq!(
        f.read_all().unwrap(),
        map(&[
            ("some-later-key", "TESTKEY-later"),
            ("steam-web-api-key", "TESTKEY456"),
            ("thegamesdb-key", "TESTKEY-tgdb")
        ])
    );
}

#[test]
fn a_store_that_fails_says_so_without_the_value() {
    let dir = tempfile::tempdir().unwrap();
    // The keys file's place is taken by a folder: nothing can be written there.
    std::fs::create_dir_all(dir.path().join("secrets.toml/x")).unwrap();
    let k = file_keeper(dir.path(), map(&[("steam-web-api-key", "TESTKEY-secret-value")]));
    let r = next(&k);
    let problem = r.problems.join("; ");
    assert!(!problem.is_empty() && r.moved.is_empty(), "{problem}");
    assert!(!problem.contains("TESTKEY-secret-value"), "{problem}");
}

/// Values only the log tests use: a line with one of them anywhere is a leak.
const NEVER_LOGGED: &str = "TESTKEY-never-logged";

/// What the secrets code and the app (its notices) logged during this test run, and any line
/// from elsewhere that carries a value the log tests use.
pub(super) fn secrets_log() -> &'static parking_lot::Mutex<Vec<String>> {
    static LINES: std::sync::OnceLock<parking_lot::Mutex<Vec<String>>> = std::sync::OnceLock::new();
    struct Capture;
    impl log::Log for Capture {
        fn enabled(&self, m: &log::Metadata<'_>) -> bool {
            m.target().starts_with("lodestar")
        }
        fn log(&self, r: &log::Record<'_>) {
            let line = r.args().to_string();
            let t = r.target();
            if t.starts_with("lodestar::secrets") || t.starts_with("lodestar::app") || line.contains(NEVER_LOGGED) {
                secrets_log().lock().push(line);
            }
        }
        fn flush(&self) {}
    }
    LINES.get_or_init(|| {
        if log::set_boxed_logger(Box::new(Capture)).is_ok() {
            log::set_max_level(log::LevelFilter::Trace);
        }
        parking_lot::Mutex::new(vec![])
    })
}

#[test]
fn keys_never_reach_the_log() {
    secrets_log();
    const VALUE: &str = NEVER_LOGGED;
    // A store that fails …
    let broken = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(broken.path().join("secrets.toml/x")).unwrap();
    let k = file_keeper(broken.path(), map(&[("steam-web-api-key", VALUE)]));
    next(&k);
    // … and a start that moves a key out of config.toml.
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    crate::test_support::write_file(&file, format!("[achievements]\nsteam_web_api_key = \"{VALUE}\"\n"));
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let lines = secrets_log().lock().clone();
    assert!(lines.iter().any(|l| l.contains("reading the keys")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("moved 1 key(s)")), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains(VALUE)), "{lines:?}");
}

/// A keys file edited by hand into something that isn't valid: the parser's message quotes the
/// broken line, so only its number may reach a notice, the log or the command line.
#[test]
fn a_broken_keys_file_is_reported_by_its_line_only() {
    secrets_log();
    const VALUE: &str = "TESTKEY-never-logged-broken-file";
    let unclosed = format!("[keys]\nromm-token = \"x\"\nsteam-web-api-key = \"{VALUE}\n");
    // A key appended by hand that the file already has.
    let twice = format!("[keys]\nsteam-web-api-key = \"{VALUE}\"\nsteam-web-api-key = \"{VALUE}\"\n");
    for (text, line) in [(unclosed, 3), (twice, 3)] {
        let dir = tempfile::tempdir().unwrap();
        let f = KeysFile::in_dir(dir.path());
        std::fs::write(&f.path, &text).unwrap();
        let said = format!("{:#}", f.read_all().unwrap_err());
        assert!(said.starts_with(&format!("line {line} of ")) && !said.contains(VALUE), "{said}");
        // The same through the app: the notice, Settings' line and the log.
        let mut st = crate::app::AppState::for_test(dir.path());
        crate::test_support::write_file(&st.paths.config_dir.join("secrets.toml"), &text);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
        let notices: Vec<&str> = st.toasts.iter().map(|t| t.text.as_str()).collect();
        assert!(notices.iter().any(|n| n.contains(&format!("line {line}"))), "{notices:?}");
        assert!(notices.iter().all(|n| !n.contains(VALUE)), "{notices:?}");
        let (place, _) = st.keys_place_text();
        assert!(!place.contains(VALUE), "{place}");
        // A key typed meanwhile can't be kept: said, not lost without a word.
        st.config.achievements.ra_api_key = Some("TESTKEY-typed".into());
        st.save_config();
        assert!(
            st.toasts.iter().any(|t| t.text == NOT_KEPT),
            "{:?}",
            st.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
    }
    let lines = secrets_log().lock().clone();
    assert!(lines.iter().any(|l| l.contains("couldn't read its keys file")), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains(VALUE)), "{lines:?}");
}

/// A config.toml that isn't valid TOML at all: its settings fall back to the defaults (the .bak
/// keeps them), but its keys are found line by line and move like any others.
#[test]
fn keys_in_a_config_that_is_not_valid_toml_still_move() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let text = "ui_scale = = 2\n[achievements]\nsteam_web_api_key = \"TESTKEY123\" # mine\n[metadata]\nsteamgriddb_key = 'TESTKEY-sgdb'\n";
    std::fs::write(&path, text).unwrap();
    let mut c = Config::load_file(&path);
    let found = map(&[("steam-web-api-key", "TESTKEY123"), ("steamgriddb-key", "TESTKEY-sgdb")]);
    assert_eq!(in_config(&c), found);
    assert_eq!(c.secrets_in_file.values(), &found);
    let bak = std::fs::read_to_string(dir.path().join("config.toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY") && bak.contains("ui_scale = = 2"), "{bak}");
    // Until the store has them, saving keeps them in config.toml; once it has, they go.
    c.save(&path).unwrap();
    assert_eq!(in_config(&Config::load_file(&path)), found);
    c.secrets_in_file = Default::default();
    c.save(&path).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("TESTKEY"));
}

/// An add-on's secret setting in a config.toml that isn't valid TOML: which settings are secret
/// is known only once the add-ons are, so it comes back as an add-on setting, and saving keeps
/// it until the start moves it like any other key.
#[test]
fn addon_settings_in_a_config_that_is_not_valid_toml_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let text = "ui_scale = = 2\n[addons.settings.foo]\napi_key = \"TESTKEY-addon\"\nregion = 'eu'\n";
    std::fs::write(&path, text).unwrap();
    let mut c = Config::load_file(&path);
    assert_eq!(c.addons.settings["foo"], map(&[("api_key", "TESTKEY-addon"), ("region", "eu")]));
    c.save(&path).unwrap();
    assert_eq!(Config::load_file(&path).addons.settings["foo"]["api_key"], "TESTKEY-addon", "not lost on saving");
    let moved = c.addons.split_secrets([("foo", "api_key")]);
    assert_eq!(moved, vec![("addon/foo/api_key".to_string(), "TESTKEY-addon".to_string())]);
}

/// Broken text can make a name no add-on can have (`api_key:` out of `api_key := "…"`, an id
/// with `/`): it isn't read back as an add-on setting, which would keep the value in
/// config.toml as an ordinary setting.
#[test]
fn a_broken_line_never_makes_an_addon_setting_no_addon_can_have() {
    for text in [
        "x = = 1\n[addons.settings.foo]\napi_key := \"TESTKEY-bad\"\n",
        "x = = 1\n[addons.settings.foo]\n\"\\u0061pi_key\" := \"TESTKEY-bad\"\n",
        "x = = 1\n[addons.settings.\"../x\"]\napi_key = \"TESTKEY-bad\"\n",
    ] {
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert!(c.addons.settings.is_empty(), "{text}: {:?}", c.addons.settings);
    }
}
/// An add-on in the test home whose setting `api_key` is secret.
fn install_addon_with_a_key(st: &mut crate::app::AppState, id: &str) {
    let dir = st.paths.data_dir.join("addons").join(id);
    crate::test_support::write_file(
        &dir.join("addon.toml"),
        format!(
            "id = \"{id}\"\nkind = \"metadata\"\nexec = \"main.sh\"\n\n[[settings]]\nkey = \"api_key\"\nkind = \"secret\"\n"
        ),
    );
    crate::test_support::write_exe(&dir.join("main.sh"), "#!/bin/sh\n");
    st.addons.refresh();
}

/// An older Lodestar's config.toml.bak (copied as it was, readable by everyone) loses every key
/// at the next start, also when config.toml has none left to move, and also keys config.toml
/// no longer has. A copy without keys is made private all the same.
#[test]
fn an_old_backup_loses_every_key_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon_with_a_key(&mut st, "foo");
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
    let old = format!("{OLD_CONFIG}\n[addons.settings.foo]\napi_key = \"TESTKEY-addon\"\nregion = \"eu\"\n");
    crate::test_support::write_file(&bak, &old);
    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let text = std::fs::read_to_string(&bak).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ra_username") && text.contains("region"), "{text}");
    assert_eq!(mode(&bak), 0o600);
    // Nothing to take out: made private all the same.
    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), text);
    assert_eq!(mode(&bak), 0o600);
}

/// An older Lodestar copied config.toml to the .bak byte for byte, so a hand edit in an editor
/// that doesn't write UTF-8 can leave a copy that isn't: it loses its keys and is made private
/// all the same.
#[test]
fn an_old_backup_that_is_not_utf8_loses_its_keys_too() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
    let mut old = b"# caf\xe9\nui_scale = \"big\"\n".to_vec();
    old.extend_from_slice(OLD_CONFIG.as_bytes());
    std::fs::write(&bak, &old).unwrap();
    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let text = String::from_utf8_lossy(&std::fs::read(&bak).unwrap()).into_owned();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ui_scale = \"big\"") && text.contains("ra_username"), "{text}");
    assert_eq!(mode(&bak), 0o600);
}

/// An add-on's key in a config.toml that isn't valid TOML moves like any other, and neither
/// config.toml nor the backup copy of the broken file keeps it. An add-on id with dots in it is
/// written as a quoted key (`[addons.settings."com.example.meta"]`) and is found the same way.
#[test]
fn addon_keys_in_a_config_that_is_not_valid_toml_move_and_leave_no_copy() {
    for (id, header) in [("foo", "foo"), ("com.example.meta", "\"com.example.meta\"")] {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = crate::app::AppState::for_test(tmp.path());
        install_addon_with_a_key(&mut st, id);
        let file = st.paths.config_file();
        crate::test_support::write_file(
            &file,
            format!(
                "ui_scale = = 2\n[addons.settings.{header}]\napi_key = \"TESTKEY-addon\"\n[achievements]\nra_api_key = \"TESTKEY-ra\"\n"
            ),
        );
        st.config = Config::load_file(&file);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
        let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
        let addon = addon_name(id, "api_key");
        assert_eq!(keys, map(&[(addon.as_str(), "TESTKEY-addon"), ("retroachievements-api-key", "TESTKEY-ra")]));
        let bak = file.with_extension("toml.bak");
        for f in [&file, &bak] {
            let text = std::fs::read_to_string(f).unwrap();
            assert!(!text.contains("TESTKEY"), "{}: {text}", f.display());
            assert_eq!(mode(f), 0o600);
        }
        assert!(std::fs::read_to_string(&bak).unwrap().contains("ui_scale = = 2"));
    }
}

/// Two writers at once (the secrets thread and the quitting app) never lose each other's keys.
#[test]
fn two_writers_never_lose_each_others_keys() {
    let dir = tempfile::tempdir().unwrap();
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let writers: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|who| {
            let dir = dir.path().to_path_buf();
            let start = start.clone();
            std::thread::spawn(move || {
                let f = KeysFile::in_dir(&dir);
                start.wait();
                for n in 0..100 {
                    f.put(&format!("addon/{who}/key{n}"), "TESTKEY").unwrap();
                }
            })
        })
        .collect();
    for w in writers {
        w.join().unwrap();
    }
    assert_eq!(KeysFile::in_dir(dir.path()).read_all().unwrap().len(), 200);
}

/// A writer that has handed the file over changes it no more.
#[test]
fn a_handed_over_keys_file_takes_no_more_changes() {
    let dir = tempfile::tempdir().unwrap();
    let handed_over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f = KeysFile::in_dir(dir.path()).until(handed_over.clone());
    f.put("romm-token", "TESTKEY-rmm").unwrap();
    handed_over.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(f.put("romm-token", "TESTKEY-late").is_err());
    assert!(f.delete("romm-token").is_err());
    assert_eq!(KeysFile::in_dir(dir.path()).read_all().unwrap(), map(&[("romm-token", "TESTKEY-rmm")]));
}

/// A temporary copy of config.toml or the keys file that a crash left behind (written, never
/// renamed) goes at the next start.
#[test]
fn copies_a_crash_left_behind_go_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dir = st.paths.config_dir.clone();
    let left = [".config.toml.4194305.0.tmp", ".secrets.toml.4194305.2.tmp", ".config.toml.bak.4194305.1.tmp"];
    for f in left {
        crate::test_support::write_file(&dir.join(f), "steam-web-api-key = \"TESTKEY123\"\n");
    }
    st.start_secrets(None, false);
    for f in left {
        assert!(!dir.join(f).exists(), "{f}");
    }
}

/// Every shape of a broken config.toml (one that isn't valid TOML) the checks of the keys' move
/// tried, with the keys that can still be read and move: values over several lines, settings
/// side by side, commas first, slips for `=`, escapes, byte order marks, line ends of every
/// kind, tables that can't be named.
const BROKEN_SHAPES: &[(&str, &str, &[&str])] = &[
    ("dotted", "x = = 1\nromm.password = \"TESTKEY-d\"\n", &["romm-password"]),
    ("dotted-quoted", "x = = 1\n\"romm\".'password' = \"TESTKEY-dq\"\n", &["romm-password"]),
    ("dotted-spaces", "x = = 1\nromm . password=\"TESTKEY-ds\"\n", &["romm-password"]),
    (
        "dotted-under-section",
        "x = = 1\n[achievements]\nshow = true\n[romm]\nurl.x = 1\n[metadata]\nwikipedia = true\n\"steamgriddb_key\" = 'TESTKEY-dus'\n",
        &["steamgriddb-key"],
    ),
    ("comment-after", "x = = 1\n[romm]\npassword = \"TESTKEY-c\" # note\n", &["romm-password"]),
    ("comment-after-ml", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-cml\"\"\" # note\n", &["romm-password"]),
    (
        "comment-after-ml-table",
        "x = = 1\nromm = { # c\n  # c2 { [\n  password = \"TESTKEY-cmt\", # c3 }\n}\n",
        &["romm-password"],
    ),
    ("crlf", "x = = 1\r\n[romm]\r\npassword = \"TESTKEY-crlf\"\r\n", &["romm-password"]),
    (
        "crlf-table",
        "x = = 1\r\nromm = {\r\n  url = \"u\",\r\n  password = \"TESTKEY-crlft\",\r\n}\r\n",
        &["romm-password"],
    ),
    (
        "crlf-mlstring",
        "x = = 1\r\n[romm]\r\npassword = \"\"\"\r\nTESTKEY-crlfs\"\"\"\r\nurl = \"u\"\r\n",
        &["romm-password"],
    ),
    ("crlf-mlliteral", "x = = 1\r\n[romm]\r\npassword = '''\r\nTESTKEY-crlfl\r\n'''\r\n", &["romm-password"]),
    ("bom-header-first", "\u{feff}[romm]\npassword = \"TESTKEY-bom\"\nx = = 1\n", &["romm-password"]),
    ("bom-dotted-first", "\u{feff}romm.password = \"TESTKEY-bomd\"\nx = = 1\n", &["romm-password"]),
    ("bom-table-first", "\u{feff}romm = {\n  password = \"TESTKEY-bomt\",\n}\nx = = 1\n", &["romm-password"]),
    ("repeated-key", "[romm]\npassword = \"TESTKEY-r1\"\npassword = \"TESTKEY-r2\"\n", &["romm-password"]),
    (
        "repeated-table",
        "[romm]\nurl = \"u\"\n[metadata]\nwikipedia = true\n[romm]\npassword = \"TESTKEY-rt\"\n",
        &["romm-password"],
    ),
    ("header-spaces-comment", "x = = 1\n[ romm ] # c [x]\npassword = \"TESTKEY-hs\"\n", &["romm-password"]),
    ("header-quoted", "x = = 1\n[\"romm\"]\npassword = \"TESTKEY-hq\"\n", &["romm-password"]),
    ("header-addon", "x = = 1\n[ addons . settings . \"com.x\" ]\napi_key = \"TESTKEY-ha\"\n", &[]),
    ("unicode-escaped-key", "x = = 1\n[romm]\n\"pass\\u0077ord\" = \"TESTKEY-ue\"\n", &["romm-password"]),
    ("unicode-escaped-header", "x = = 1\n[\"ro\\u006dm\"]\npassword = \"TESTKEY-ueh\"\n", &["romm-password"]),
    ("tabs-no-spaces", "x = = 1\n\t[romm]\n\tpassword=\"TESTKEY-tab\"\n", &["romm-password"]),
    ("brace-in-string", "x = = 1\nromm = {\n  url = \"}{\",\n  password = \"TESTKEY-bs\",\n}\n", &["romm-password"]),
    ("hash-in-string", "x = = 1\nromm = {\n  url = \"#\",\n  password = \"TESTKEY-hash\",\n}\n", &["romm-password"]),
    (
        "array-in-table",
        "x = = 1\nromm = {\n  tags = [\n    \"a\",\n  ],\n  password = \"TESTKEY-at\",\n}\n",
        &["romm-password"],
    ),
    (
        "nested-array-in-table",
        "x = = 1\nromm = {\n  tags = [\n    [1],\n  ],\n  password = \"TESTKEY-nat\",\n}\n",
        &["romm-password"],
    ),
    (
        "nested-array-in-section",
        "x = = 1\n[romm]\ntags = [\n  [1],\n]\npassword = \"TESTKEY-nas\"\n",
        &["romm-password"],
    ),
    ("ml-string-escaped-quotes", "x = = 1\n[romm]\npassword = \"\"\"TEST\\\"\"\"KEY-esc\n\"\"\"\n", &["romm-password"]),
    (
        "ml-string-five-quotes",
        "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-five\"\"\"\"\"\nurl = \"u\"\n",
        &["romm-password"],
    ),
    (
        "ml-backslash-continuation",
        "x = = 1\n[romm]\npassword = \"\"\"\\\n   TESTKEY-cont\\\n   \"\"\"\n",
        &["romm-password"],
    ),
    ("literal-with-dquotes", "x = = 1\n[romm]\nurl = '\"\"\"'\npassword = \"TESTKEY-ld\"\n", &["romm-password"]),
    (
        "ml-literal-with-dquotes",
        "x = = 1\n[romm]\nurl = '''\"\"\"'''\npassword = \"TESTKEY-mld\"\n",
        &["romm-password"],
    ),
    (
        "mispaired-ml",
        "[desktop]\nnote = \"\"\"hello\n[romm]\npassword = \"TESTKEY-mp\"\n[x]\nother = \"\"\"multi\nline\"\"\"\n",
        &["romm-password"],
    ),
    ("table-then-key-same-line", "x = = 1\nromm = { url = \"u\" }; password = \"TESTKEY-semi\"\n", &[]),
    (
        "table-close-then-key",
        "x = = 1\nromm = {\n  url = \"u\"\n}\n[romm]\npassword = \"TESTKEY-tck\"\n",
        &["romm-password"],
    ),
    (
        "addon-dotted-quoted-ml",
        "x = = 1\naddons.settings.\"com.x\" = {\n  api_key = \"\"\"\nTESTKEY-adm\n\"\"\",\n}\n",
        &[],
    ),
    ("nested-dotted-in-table", "x = = 1\nromm = {\n  a.b = 1,\n  password = \"TESTKEY-ndt\",\n}\n", &["romm-password"]),
    (
        "dotted-into-table",
        "x = = 1\nachievements = {\n  show = true }\nromm = { password.x = 1,\n password = \"TESTKEY-dit\" }\n",
        &["romm-password"],
    ),
    (
        "multiple-tables-one-line-open",
        "x = = 1\nmetadata = { wikipedia = true }, romm = {\n  password = \"TESTKEY-mto\",\n}\n",
        &["romm-password"],
    ),
    ("value-on-next-line-of-key", "x = = 1\n[romm]\npassword =\n\"TESTKEY-nl\"\n", &[]),
    ("integer-not-string", "x = = 1\n[romm]\npassword = [\n\"TESTKEY-arr\"\n]\n", &[]),
    (
        "secret-after-unclosed-ml-in-other-section",
        "[desktop]\nnote = '''\nabc\n[romm]\npassword = \"TESTKEY-ucl\"\n",
        &["romm-password"],
    ),
    (
        "table-header-in-ml-table-string",
        "x = = 1\nromm = {\n  url = \"\"\"\n[x]\n\"\"\",\n  password = \"TESTKEY-thm\",\n}\n",
        &["romm-password"],
    ),
    ("only-key-garbage-after", "[romm]\npassword = \"TESTKEY-g\" ,\n", &["romm-password"]),
    ("deep-open-table", "x = = 1\naddons = { settings = { \"com.x\" = {\n  api_key = \"TESTKEY-deep\",\n} } }\n", &[]),
    ("ml-secret-unclosed", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-u1\n", &[]),
    ("ml-secret-unclosed-literal", "x = = 1\n[romm]\npassword = '''\nTESTKEY-u1l\n", &[]),
    ("ml-secret-unclosed-sameline", "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-u2\nTESTKEY-u2b\n", &[]),
    ("ml-secret-unclosed-then-section", "[romm]\npassword = \"\"\"\nTESTKEY-u3\n[desktop]\nx = = 1\n", &[]),
    ("ml-secret-then-reopen", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-ro\nurl = \"\"\"x\"\"\"\n", &[]),
    ("ml-secret-then-reopen-literal", "x = = 1\n[romm]\npassword = '''\nTESTKEY-rol\nurl = '''x'''\n", &[]),
    (
        "ml-secret-closed-then-ml",
        "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-ok\n\"\"\"\nurl = \"\"\"x\"\"\"\n",
        &["romm-password"],
    ),
    ("addon-ml-secret-unclosed", "x = = 1\n[addons.settings.\"com.x\"]\napi_key = \"\"\"\nTESTKEY-aml\n", &[]),
    (
        "two-keys-one-line-ml-table",
        "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-2k\",\n}\n",
        &["romm-password"],
    ),
    (
        "two-keys-secret-first-ml-table",
        "x = = 1\nromm = {\n  password = \"TESTKEY-2kf\", url = \"u\",\n}\n",
        &["romm-password"],
    ),
    (
        "array-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  tags = [\"a\",\n    \"b\"], password = \"TESTKEY-acs\",\n}\n",
        &["romm-password"],
    ),
    (
        "mlstring-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  note = \"\"\"\nx\"\"\", password = \"TESTKEY-mcs\",\n}\n",
        &["romm-password"],
    ),
    (
        "table-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  sub = { a = 1,\n  b = 2 }, password = \"TESTKEY-tcs\",\n}\n",
        &["romm-password"],
    ),
    ("array-unclosed-stray-close", "x = = 1\nlist = [1, 2\n[romm]\npassword = \"TESTKEY-as\"\nother = 3]\n", &[]),
    ("array-unclosed-in-table-line", "meta = { a = [1, 2 }\n[romm]\npassword = \"TESTKEY-aut\"\n", &["romm-password"]),
    (
        "array-comment-bracket",
        "x = = 1\n[romm]\ntags = [ \"a\", # ]\n \"b\" ]\npassword = \"TESTKEY-acb\"\n",
        &["romm-password"],
    ),
    (
        "reopen-false-positive",
        "[desktop]\nnote = \"\"\"\nfoo = \"\"\"\n[romm]\npassword = \"TESTKEY-rf\"\n[x]\ndesc = \"\"\"\nabc\n\"\"\"\ny = = 1\n",
        &["romm-password"],
    ),
    (
        "bom-crlf-reopen",
        "\u{feff}[desktop]\r\nnote = \"\"\"hello\r\n[romm]\r\npassword = \"TESTKEY-bcr\"\r\n[x]\r\nother = \"\"\"multi\r\nline\"\"\"\r\n",
        &["romm-password"],
    ),
    ("bom-twice", "\u{feff}\u{feff}[romm]\npassword = \"TESTKEY-b2\"\nx = = 1\n", &[]),
    ("bom-crlf-dotted", "\u{feff}romm.password = \"TESTKEY-bcd\"\r\nx = = 1\r\n", &["romm-password"]),
    ("escaped-key-x", "x = = 1\n[romm]\n\"pass\\x77ord\" = \"TESTKEY-ex\"\n", &["romm-password"]),
    ("escaped-key-in-ml-table", "x = = 1\nromm = {\n  \"pass\\u0077ord\" = \"TESTKEY-emt\",\n}\n", &["romm-password"]),
    ("escaped-header-addon", "x = = 1\n[addons.settings.\"com\\u002ex\"]\napi_key = \"TESTKEY-eha\"\n", &[]),
    ("literal-quoted-key", "x = = 1\n[romm]\n'password' = \"TESTKEY-lqk\"\n", &["romm-password"]),
    ("array-of-tables-header", "x = = 1\n[[romm]]\npassword = \"TESTKEY-aot\"\n", &["romm-password"]),
    ("whitespace-before-eq-ml", "x = = 1\n[romm]\npassword\t=\t\"\"\"\nTESTKEY-wml\"\"\"\n", &["romm-password"]),
    ("secret-ml-with-reopen-inside", "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-ri\nurl = \"\"\"\n", &[]),
    ("comment-line-with-eq-in-ml", "x = = 1\n[romm]\n# a = \"\"\"\npassword = \"TESTKEY-cl\"\n", &["romm-password"]),
    ("steam-top-level-ml-unclosed", "steam_web_api_key = \"\"\"\nTESTKEY-sw\nx = = 1\n", &[]),
    ("metadata-ml-unclosed", "x = = 1\n[metadata]\nsteamgriddb_key = '''\nTESTKEY-sg\n", &[]),
    ("mk-romm", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-mk1\",\n}\n", &["romm-password"]),
    (
        "mk-romm-no-trailing-comma",
        "x = = 1\nromm = {\n  url = \"u\",\n  username = \"user\", password = \"TESTKEY-mk2\"\n}\n",
        &["romm-password", "romm-username"],
    ),
    (
        "mk-metadata",
        "x = = 1\nmetadata = {\n  wikipedia = true, steamgriddb_key = \"TESTKEY-mk3\",\n}\n",
        &["steamgriddb-key"],
    ),
    (
        "mk-achievements",
        "x = = 1\nachievements = {\n  show = true, steam_web_api_key = \"TESTKEY-mk4\",\n}\n",
        &["steam-web-api-key"],
    ),
    ("mk-addon", "x = = 1\naddons.settings.\"com.x\" = {\n  region = \"eu\", api_key = \"TESTKEY-mk5\",\n}\n", &[]),
    (
        "mk-nested",
        "x = = 1\naddons = {\n  settings = { \"com.y\" = { a = 1 }, \"com.x\" = { api_key = \"TESTKEY-mk6\" } },\n}\n",
        &[],
    ),
    ("mk-oneline-fine", "x = = 1\nromm = { url = \"u\", password = \"TESTKEY-mk7\" }\n", &["romm-password"]),
    ("typo-colon", "[romm]\npassword: \"TESTKEY-t1\"\n", &[]),
    ("typo-no-eq", "[romm]\npassword \"TESTKEY-t2\"\n", &[]),
    ("typo-double-eq", "[romm]\npassword == \"TESTKEY-t3\"\n", &[]),
    ("typo-unquoted", "[romm]\npassword = TESTKEY-t4\n", &[]),
    ("typo-unclosed-quote", "[romm]\npassword = \"TESTKEY-t5\nurl = \"u\"\n", &[]),
    ("typo-unclosed-header", "[romm\npassword = \"TESTKEY-t6\"\n", &["romm-password"]),
    ("typo-section-typo", "[rom]\npassword = \"TESTKEY-t7\"\nx = = 1\n", &[]),
    (
        "mk-in-table-comment-between",
        "x = = 1\nromm = {\n  url = \"u\", # c\n  token = \"t\", password = \"TESTKEY-t8\",\n}\n",
        &["romm-password", "romm-token"],
    ),
    ("mk-closing-line", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-t9\" }\n", &["romm-password"]),
    ("run-crlf", "x = = 1\r\nromm = {\r\n  url = \"u\", password = \"TESTKEY-rc\",\r\n}\r\n", &["romm-password"]),
    (
        "run-comment-after",
        "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-rca\", # note }\n}\n",
        &["romm-password"],
    ),
    ("run-bom", "\u{feff}romm = {\n  url = \"u\", password = \"TESTKEY-rb\",\n}\nx = = 1\n", &["romm-password"]),
    ("run-literal", "x = = 1\nromm = {\n  url = 'u', password = 'TESTKEY-rl',\n}\n", &["romm-password"]),
    ("run-quoted-key", "x = = 1\nromm = {\n  url = \"u\", \"password\" = \"TESTKEY-rq\",\n}\n", &["romm-password"]),
    (
        "run-escaped-key",
        "x = = 1\nromm = {\n  url = \"u\", \"pass\\u0077ord\" = \"TESTKEY-re\",\n}\n",
        &["romm-password"],
    ),
    ("run-repeated", "x = = 1\nromm = {\n  password = \"TESTKEY-rr1\", password = \"TESTKEY-rr2\",\n}\n", &[]),
    (
        "run-ml-secret",
        "x = = 1\nromm = {\n  url = \"u\", password = \"\"\"\nTESTKEY-rml\"\"\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-ml-secret-literal-tail",
        "x = = 1\nromm = {\n  url = \"u\", password = '''\nTESTKEY-rmlt\n''', token = \"t\",\n}\n",
        &["romm-password", "romm-token"],
    ),
    (
        "run-after-ml-note",
        "x = = 1\nromm = {\n  url = \"u\", note = \"\"\"\na, b = c\"\"\", password = \"TESTKEY-ran\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-array-comment-brace",
        "x = = 1\nromm = {\n  url = \"u\", tags = [ # c }\n  \"a\" ], password = \"TESTKEY-rac\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-escape-value",
        "x = = 1\nromm = {\n  url = \"u\\x41\", password = \"TESTKEY-rev\\e\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-datetime",
        "x = = 1\nromm = {\n  when = 1979-05-27T07:32:00Z, password = \"TESTKEY-rdt\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-inline-array-of-tables",
        "x = = 1\nromm = {\n  url = \"u\", extra = [{ a = 1 }, { b = 2 }], password = \"TESTKEY-raot\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-deep-addon",
        "x = = 1\naddons = {\n  a = 1, settings = { \"com.x\" = { region = \"eu\", api_key = \"TESTKEY-rda\" } },\n}\n",
        &[],
    ),
    (
        "run-deep-addon-open",
        "x = = 1\naddons = {\n  a = 1, settings = { \"com.x\" = {\n    api_key = \"TESTKEY-rdo\",\n  } },\n}\n",
        &[],
    ),
    (
        "run-close-then-dotted",
        "x = = 1\nromm = {\n  url = \"u\" }, metadata.steamgriddb_key = \"TESTKEY-rctd\"\n",
        &["steamgriddb-key"],
    ),
    (
        "run-close-then-table",
        "x = = 1\nromm = {\n  url = \"u\"\n}, achievements = { steam_web_api_key = \"TESTKEY-rctt\" }\n",
        &["steam-web-api-key"],
    ),
    (
        "run-open-secret-first",
        "x = = 1\nromm = {\n  password = \"TESTKEY-ros\", sub = {\n    a = 1,\n  },\n}\n",
        &["romm-password"],
    ),
    ("run-tabs", "x = = 1\nromm = {\n\turl\t=\t\"u\",\tpassword\t=\t\"TESTKEY-rt\",\n}\n", &["romm-password"]),
    (
        "run-unicode-value",
        "x = = 1\nromm = {\n  url = \"\u{00e9}\u{4e2d}\", password = \"TESTKEY-ru\u{00e9}\",\n}\n",
        &["romm-password"],
    ),
    (
        "run-three-secrets",
        "x = = 1\nromm = {\n  token = \"TESTKEY-r3a\", username = \"TESTKEY-r3b\", password = \"TESTKEY-r3c\" }\n",
        &["romm-password", "romm-token", "romm-username"],
    ),
    (
        "run-under-section-table",
        "x = = 1\n[romm]\nextra = {\n  a = 1, b = 2,\n}\npassword = \"TESTKEY-rust\"\n",
        &["romm-password"],
    ),
    ("run-section-two-settings", "x = = 1\n[romm]\nurl = \"u\", password = \"TESTKEY-rsts\"\n", &["romm-password"]),
    ("typo-missing-comma-run", "x = = 1\nromm = {\n  url = \"u\" password = \"TESTKEY-tmc\",\n}\n", &[]),
    ("typo-section-no-comma", "[romm]\nurl = \"u\" password = \"TESTKEY-tsnc\"\n", &[]),
    ("typo-slip-in-run", "x = = 1\nromm = {\n  url = \"u\", password: \"TESTKEY-tsr\",\n}\n", &[]),
    ("typo-quoted-slip", "[romm]\n\"password\": \"TESTKEY-tqs\"\n", &[]),
    ("typo-colon-eq", "[romm]\npassword := \"TESTKEY-tce\"\n", &[]),
    ("header-and-key-one-line", "[romm] password = \"TESTKEY-hk\"\n", &[]),
    ("cr-only-lines", "[romm]\rpassword = \"TESTKEY-cr\"\rurl = \"u\"\r", &[]),
    (
        "blind-table-two-keys",
        "x = = 1\n[romm]\nopts = { a = 1 }, {\n  url = \"u\", password = \"TESTKEY-btk\",\n}\n",
        &[],
    ),
    ("blind-table-one-key", "x = = 1\n[romm]\nopts = { a = 1 }, {\n  password = \"TESTKEY-bto\",\n}\n", &[]),
    ("blind-array-unclosed-two", "x = = 1\n[romm]\nlist = [{\n  url = \"u\", password = \"TESTKEY-bau\",\n", &[]),
    (
        "dotted-section-key",
        "x = = 1\n[metadata]\nwikipedia = true\n[romm]\nsub.x = 1\n\"password\" = \"TESTKEY-dsk\" # c\n",
        &["romm-password"],
    ),
    (
        "key-repeated-sections",
        "[romm]\npassword = \"TESTKEY-krs1\"\n[metadata]\nsteamgriddb_key = \"TESTKEY-krs2\"\n[romm]\npassword = \"TESTKEY-krs3\"\n",
        &["romm-password", "steamgriddb-key"],
    ),
    ("split-dotted-and-section", "romm.url = \"u\"\n[romm]\npassword = \"TESTKEY-sds\"\n", &["romm-password"]),
    ("crlf-slip", "x = = 1\r\n[romm]\r\npassword: \"TESTKEY-cs\"\r\n", &[]),
    ("nul-byte", "x = = 1\n[romm]\npassword = \"TESTKEY-nul\"\0\n", &[]),
    ("invalid-utf8-elsewhere-sim", "x = = 1\n[romm]\npassword = \"TESTKEY-iu\"\n", &["romm-password"]),
    ("indent-header-tab", "x = = 1\n\t [ romm ]\t\npassword=\"TESTKEY-iht\"\n", &["romm-password"]),
    (
        "run-close-led-comma",
        "x = = 1\nromm = {\n  url = \"u\"\n  , password = \"TESTKEY-rclc\"\n}\n",
        &["romm-password"],
    ),
    (
        "line-led-comma-two",
        "x = = 1\nromm = {\n  url = \"u\"\n  , token = \"t\", password = \"TESTKEY-llc2\"\n}\n",
        &["romm-password", "romm-token"],
    ),
    ("cl-romm", "x = = 1\nromm = {\n  url = \"u\"\n  , password = \"TESTKEY-cl1\"\n}\n", &["romm-password"]),
    ("cl-romm-nospace", "x = = 1\nromm = {\n  url = \"u\"\n  ,password = \"TESTKEY-cl2\" }\n", &["romm-password"]),
    (
        "cl-metadata",
        "x = = 1\nmetadata = {\n  wikipedia = true\n  , steamgriddb_key = \"TESTKEY-cl3\"\n}\n",
        &["steamgriddb-key"],
    ),
    ("cl-addon", "x = = 1\naddons.settings.\"com.x\" = {\n  region = \"eu\"\n  , api_key = \"TESTKEY-cl4\"\n}\n", &[]),
    (
        "cl-comment-between",
        "x = = 1\nromm = {\n  url = \"u\" # c\n  # c2\n  , password = \"TESTKEY-cl5\"\n}\n",
        &["romm-password"],
    ),
    (
        "cl-comma-own-line",
        "x = = 1\nromm = {\n  url = \"u\"\n  ,\n  password = \"TESTKEY-cl6\"\n}\n",
        &["romm-password"],
    ),
    ("cl-secret-first", "x = = 1\nromm = {\n  password = \"TESTKEY-cl7\"\n  , url = \"u\"\n}\n", &["romm-password"]),
    (
        "broken-lines",
        "[achievements]\nsteam_web_api_key = \"TESTKEY1\"\nshow = \nother = [\n[metadata]\n  steamgriddb_key=\"TESTKEY2\"\n# steamgriddb_key = \"comment\"\n",
        &["steam-web-api-key", "steamgriddb-key"],
    ),
    (
        "quoted-addon-header",
        "x = = 1\n[addons.settings.\"com.x\"] # mine\napi_key = \"TESTKEY7\"\nregion = \"eu\"\n",
        &[],
    ),
    ("quoted-addon-dotted", "x = = 1\n[addons]\nsettings.'com.x'.api_key = \"TESTKEY8\"\n", &[]),
    (
        "inline-tables",
        "ui_scale = = 2\nromm = { url = \"u\", password = \"TESTKEY1\" } # mine\nachievements = { show = true, steam_web_api_key = \"TESTKEY2\" }\nmetadata = {steamgriddb_key = \"TESTKEY3\"}\naddons.settings.\"com.x\" = { api_key = \"TESTKEY4\", region = \"eu\" }\nromm = { token = \"TESTKEY6\"\n[addons]\nsettings = { \"com.x\" = { api_key = \"TESTKEY5\" }, bar = { token = \"keep\" } }\nother = { a = 1 }\n",
        &["romm-password", "romm-token", "steam-web-api-key", "steamgriddb-key"],
    ),
    (
        "ml-table",
        "ui_scale = = 2\nromm = {\n  url = \"u\",\n  password = \"TESTKEY1\",\n}\nshow = 1\n",
        &["romm-password"],
    ),
    (
        "ml-table-first-line",
        "ui_scale = = 2\nromm = { url = \"u\", token = \"TESTKEY2\",\n  password = \"TESTKEY3\" }\nx = 1\n",
        &["romm-password", "romm-token"],
    ),
    (
        "ml-table-nested-addon",
        "x = = 1\naddons = {\n  settings = {\n    \"com.x\" = { api_key = \"TESTKEY4\", region = \"eu\" },\n  },\n}\n",
        &[],
    ),
    ("ml-basic-section", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY5\"\"\"\nurl = \"u\"\n", &["romm-password"]),
    (
        "ml-literal-section",
        "x = = 1\n[metadata]\nsteamgriddb_key = '''\nTESTKEY6\n'''\nsteam_store = true\n",
        &["steamgriddb-key"],
    ),
    (
        "ml-string-in-ml-table",
        "x = = 1\nachievements = {\n  ra_api_key = \"\"\"TESTKEY7\n  \"\"\",\n  show = true,\n}\n",
        &["retroachievements-api-key"],
    ),
    ("table-never-closed-above", "x = = 1\nother = {\n  a = 1,\nromm.password = \"TESTKEY8\"\n", &["romm-password"]),
    (
        "table-never-closed-two-keys",
        "x = = 1\nother = {\n  a = 1,\nromm.url = \"u\", romm.password = \"TESTKEY-on\"\n",
        &["romm-password"],
    ),
    (
        "ml-never-closed-before-key",
        "x = = 1\n[romm]\nurl = \"\"\"\nu\n[achievements]\nsteam_web_api_key = \"TESTKEY9\"\nshow = true\n",
        &["steam-web-api-key"],
    ),
    (
        "ml-never-closed-after-key",
        "x = = 1\n[romm]\nurl = \"u\"\npassword = \"\"\"\nTESTKEY-never-closed\n[desktop]\nshow = 1\n",
        &[],
    ),
    (
        "broken-line-in-ml-table",
        "x = = 1\nachievements = {\n  ra_api_key = \"TESTKEY-broken\" x,\n  show = true,\n}\n",
        &[],
    ),
    ("broken-run-in-ml-table", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-broken\" x,\n}\n", &[]),
    (
        "broken-first-line-of-table",
        "x = = 1\nmetadata = { steamgriddb_key = \"TESTKEY-first\" x,\n  steam_store = true,\n}\n",
        &[],
    ),
    ("slip-colon-section", "[romm]\npassword: \"TESTKEY-slip\"\nurl: \"u\"\n", &[]),
    ("slip-space-comment", "[romm]\nurl = \"u\"\npassword \"TESTKEY-slip\" # mine\n", &[]),
    ("slip-dotted-colon", "x = = 1\nmetadata.steamgriddb_key:\"TESTKEY-slip\"\n", &[]),
    ("slip-in-ml-table", "x = = 1\nachievements = {\n  ra_api_key: \"TESTKEY-slip\",\n  show = true,\n}\n", &[]),
    ("escaped-key-u", "x = = 1\n[romm]\n\"pass\\u0077ord\" = \"TESTKEY-esc\"\nurl = \"u\"\n", &["romm-password"]),
    ("escaped-key-dotted-U", "x = = 1\nromm.\"pass\\U00000077ord\" = \"TESTKEY-esc\"\n", &["romm-password"]),
    ("array-never-closed", "x = = 1\n[romm]\ntags = [\n  1,\npassword = \"TESTKEY-arr\"\n", &["romm-password"]),
    (
        "string-left-open-basic",
        "[desktop]\nnote = \"\"\"hello\n[romm]\npassword = \"TESTKEY-open\"\n[x]\nother = \"\"\"multi\nline\"\"\"\n",
        &["romm-password"],
    ),
    (
        "string-left-open-literal",
        "[desktop]\nnote = '''hello\n[romm]\npassword = \"TESTKEY-open\"\n[x]\nother = '''multi\nline'''\n",
        &["romm-password"],
    ),
    (
        "run-closing-line-two-secrets",
        "x = = 1\nromm = {\n  token = \"TESTKEY-on\", password = \"TESTKEY-on\" }\nshow = 1\n",
        &["romm-password", "romm-token"],
    ),
    (
        "run-tables-side-by-side",
        "x = = 1\naddons = { settings = {\n  bar = { region = \"eu\" }, \"com.x\" = { api_key = \"TESTKEY-on\" },\n} }\n",
        &[],
    ),
    (
        "run-after-table-over-lines",
        "x = = 1\nromm = {\n  sub = {\n    a = 1,\n  }, password = \"TESTKEY-on\",\n}\n",
        &["romm-password"],
    ),
];

/// `out` is `text` with whole lines left out: every line it keeps is as it was, in order.
fn only_lines_left_out(text: &str, out: &str) -> bool {
    let mut kept = broken::lines(out).into_iter();
    let mut next = kept.next();
    for line in broken::lines(text.strip_prefix('\u{feff}').unwrap_or(text)) {
        if next == Some(line) {
            next = kept.next();
        }
    }
    next.is_none()
}

/// The copy of any of them keeps no key and every other line as it was, says what it left
/// out, and loading the text still finds the keys that can be read.
#[test]
fn every_broken_shape_leaves_no_key_in_the_copy() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/com.x/api_key".into()]).collect();
    for (label, text, moves) in BROKEN_SHAPES {
        assert!(toml::from_str::<toml::Table>(text).is_err(), "{label} is valid TOML");
        let s = strip_from_text(text, &names);
        assert!(!s.text.contains("TESTKEY") && !s.text.contains("KEY-esc"), "{label}:\n{}", s.text);
        assert!(only_lines_left_out(text, &s.text), "{label}:\n{}", s.text);
        let left = s.left_out.unwrap_or_else(|| panic!("{label}: not read as broken"));
        assert!(!left.names.is_empty() || !left.like.is_empty(), "{label}: nothing said");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert_eq!(in_config(&c).into_keys().collect::<Vec<_>>(), *moves, "{label}");
        // An add-on's key comes back under its own name only, so the start splits it off.
        for (id, settings) in &c.addons.settings {
            for (key, v) in settings.iter().filter(|(_, v)| v.contains("TESTKEY")) {
                assert_eq!((id.as_str(), key.as_str()), ("com.x", "api_key"), "{label}: {v}");
            }
        }
    }
}

/// A broken config.toml as people write them: the copy leaves out the keys' lines and nothing
/// else, also lines that only look like keys in a value (a game's name, a sentence).
#[test]
fn the_copy_of_a_broken_config_keeps_every_other_line_as_it_was() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let text = "# my settings\r\nui_scale = = 2\n\
                keys_in_keyring = [\"romm-token\"]\n\
                [keys_lost]\nnames = [\"romm-password\"]\n\
                [desktop]\nnote = \"the secret door is behind the waterfall\"\n\
                last = \"The Secret of Monkey Island\"\n\
                [game_options.\"Keyforge: Tokens of Power\"]\nlaunch = \"x\"\n\
                [metadata]\nwikipedia = true\nsteamgriddb_key = \"TESTKEY-sgdb\" # mine\n\
                [romm]\nurl = \"http://r\"\npassword = \"TESTKEY-pass\"\nshow = true\n";
    let s = strip_from_text(text, &names);
    let want = "# my settings\r\nui_scale = = 2\n\
                keys_in_keyring = [\"romm-token\"]\n\
                [keys_lost]\nnames = [\"romm-password\"]\n\
                [desktop]\nnote = \"the secret door is behind the waterfall\"\n\
                last = \"The Secret of Monkey Island\"\n\
                [game_options.\"Keyforge: Tokens of Power\"]\nlaunch = \"x\"\n\
                [metadata]\nwikipedia = true\n\
                [romm]\nurl = \"http://r\"\nshow = true\n";
    assert_eq!(s.text, want);
    let left = s.left_out.unwrap();
    assert_eq!(left.names, ["romm-password", "steamgriddb-key"].map(String::from).into());
    assert!(left.like.is_empty() && !left.addons);
}

/// Anything named like a credential leaves a broken config.toml's copy too, whoever's it is:
/// as a key anywhere on a line, in a comment that still holds one, as a table with all it
/// holds, and with the lines its value runs on to.
#[test]
fn anything_named_like_a_credential_leaves_a_broken_configs_copy() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        // Another section's token, a camel-case key, a URL holding a token, a comment holding a key.
        ("x = = 1\n[desktop]\ntoken = \"TESTKEY\"\nshow = 1\n", "x = = 1\n[desktop]\nshow = 1\n"),
        ("x = = 1\napiKey: \"TESTKEY\"\nclientSecret = 'TESTKEY'\na = 1\n", "x = = 1\na = 1\n"),
        ("x = = 1\nurl = \"http://h/?token=TESTKEY\"\na = 1\n", "x = = 1\na = 1\n"),
        ("x = = 1\n# password = \"TESTKEY\"\n# a password note\na = 1\n", "x = = 1\n# a password note\na = 1\n"),
        // A table named like one, up to the next header.
        (
            "x = = 1\n[auth]\nuser = \"TESTKEY\"\nlist = [\n[1],\n]\nsteam = \"TESTKEY\"\n[next]\na = 1\n",
            "x = = 1\n[next]\na = 1\n",
        ),
        ("x = = 1\ncredentials = {\n  user = \"TESTKEY\",\n}\na = 1\n", "x = = 1\na = 1\n"),
        // A value on the next line, a list, a multi-line string, one never closed.
        ("x = = 1\napi_token =\n\n\"TESTKEY\"\na = 1\n", "x = = 1\na = 1\n"),
        ("x = = 1\ntokens = [\n  \"TESTKEY\",\n]\na = 1\n", "x = = 1\na = 1\n"),
        ("x = = 1\npasswd = \"\"\"\nTESTKEY\n\"\"\"\na = 1\n", "x = = 1\na = 1\n"),
        ("x = = 1\nsecret = '''\nTESTKEY\n[next]\na = 1\n", "x = = 1\n"),
        // An inline table left open runs over headers (it may run over lines), up to its end.
        ("x = = 1\nromm = { token = \"TESTKEY\"\n[desktop]\na = 1\n", "x = = 1\n"),
        (
            "x = = 1\nromm = { url = \"u\",\n  password = {\n[desktop]\n  v = \"TESTKEY\" }\na = 1\n",
            "x = = 1\nromm = { url = \"u\",\na = 1\n",
        ),
        // A header named like a credential in it takes all it holds.
        ("x = = 1\nsecret = {\n[auth]\n}\nuser = \"TESTKEY\"\n[next]\na = 1\n", "x = = 1\n[next]\na = 1\n"),
        // A string left open ends at a header, which can't be the rest of it.
        ("x = = 1\ntoken = \"TESTKEY\n[desktop]\na = 1\n", "x = = 1\n[desktop]\na = 1\n"),
        // Names only: the lists of keys config.toml keeps.
        ("x = = 1\nkeys_cleared = [\"romm-token\"]\n", "x = = 1\nkeys_cleared = [\"romm-token\"]\n"),
    ];
    for (text, want) in cases {
        let s = strip_from_text(text, &names);
        assert_eq!(s.text, want, "from:\n{text}");
    }
}

/// A key's value goes with its name's line whatever the line closes first (a multi-line
/// string, a list or an inline table of the setting before it), and also when it is on the
/// next line after a quoted name or a name after other settings.
#[test]
fn a_keys_value_leaves_a_broken_configs_copy_wherever_it_starts() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/foo/api_key".into()]).collect();
    let cases = [
        (
            "x = = 1\nromm = {\n  note = \"\"\"abc\n\"\"\", password = \"\"\"\nTESTKEY\n\"\"\"\n}\n",
            "x = = 1\nromm = {\n  note = \"\"\"abc\n}\n",
        ),
        (
            "x = = 1\nromm = {\n  note = '''abc\n''', password = '''\nTESTKEY\n'''\n}\n",
            "x = = 1\nromm = {\n  note = '''abc\n}\n",
        ),
        (
            "x = = 1\nromm = {\n  tags = [\"\"\"a\n\"\"\", \"\"\"b\"\"\"], password = \"\"\"\nTESTKEY\"\"\"\n}\n",
            "x = = 1\nromm = {\n  tags = [\"\"\"a\n}\n",
        ),
        (
            "x = = 1\naddons.settings.foo = {\n  note = \"\"\"a\n\"\"\", api_key = \"\"\"\nTESTKEY\"\"\"\n}\n",
            "x = = 1\naddons.settings.foo = {\n  note = \"\"\"a\n}\n",
        ),
        (
            "x = = 1\nromm = {\n  a = [\n    1,\n  ], password = [\n    \"TESTKEY\",\n  ],\n}\n",
            "x = = 1\nromm = {\n  a = [\n    1,\n}\n",
        ),
        (
            "x = = 1\nromm = {\n  sub = {\n    a = 1 }, password = {\n    v = \"TESTKEY\" },\n}\n",
            "x = = 1\nromm = {\n  sub = {\n}\n",
        ),
        // The value on the next line.
        ("x = = 1\n[romm]\n\"password\"\n= \"TESTKEY\"\nshow = 1\n", "x = = 1\n[romm]\nshow = 1\n"),
        ("x = = 1\n[romm]\n'password'\n\"TESTKEY\"\nshow = 1\n", "x = = 1\n[romm]\nshow = 1\n"),
        ("x = = 1\n[romm]\n\"password\" # c\n= \"TESTKEY\"\nshow = 1\n", "x = = 1\n[romm]\nshow = 1\n"),
        ("x = = 1\n[romm]\nurl = \"u\", password\n= \"TESTKEY\"\nshow = 1\n", "x = = 1\n[romm]\nshow = 1\n"),
        ("x = = 1\nromm = { url = \"u\", \"password\"\n= \"TESTKEY\" }\nshow = 1\n", "x = = 1\nshow = 1\n"),
    ];
    for (text, want) in cases {
        assert_eq!(strip_from_text(text, &names).text, want, "from:\n{text}");
    }
    // Through a start: the key moves, and neither config.toml nor the copy keeps it.
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    let (text, want) = cases[0];
    crate::test_support::write_file(&file, text);
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert!(keys.get("romm-password").is_some_and(|v| v.contains("TESTKEY")), "{:?}", keys.keys());
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
    assert_eq!(std::fs::read_to_string(file.with_extension("toml.bak")).unwrap(), want);
}

/// A name with blanks inside its quotes, or a character that shows as nothing inside it, is
/// still the name it reads as.
#[test]
fn a_name_with_blanks_or_hidden_characters_leaves_a_broken_configs_copy() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/foo/api_key".into()]).collect();
    for text in [
        "x = = 1\n[romm]\n\"password \" = \"TESTKEY\"\nshow = 1\n",
        "x = = 1\n[romm]\n\" password\" = \"TESTKEY\"\nshow = 1\n",
        "x = = 1\n[romm]\n\"password\t\" = \"TESTKEY\"\nshow = 1\n",
        "x = = 1\n[romm]\n'password ': \"TESTKEY\"\nshow = 1\n",
        "x = = 1\n[romm]\npass\u{200b}word = \"TESTKEY\"\nshow = 1\n",
        "x = = 1\n[romm]\n\u{feff}pass\u{ad}word = \"TESTKEY\"\nshow = 1\n",
    ] {
        assert_eq!(strip_from_text(text, &names).text, "x = = 1\n[romm]\nshow = 1\n", "from:\n{text}");
    }
    let text = "x = = 1\n[addons.settings.foo]\n\"api_key \" = \"TESTKEY\"\nshow = 1\n";
    assert_eq!(strip_from_text(text, &names).text, "x = = 1\n[addons.settings.foo]\nshow = 1\n");
    // A sentence in a string keeps its line, blanks and all.
    let text = "x = = 1\nlast = \"Keyforge: Tokens of Power\"\nnote = \"a secret \"\n";
    assert_eq!(strip_from_text(text, &names).text, text);
}

/// A config.toml that is valid TOML loses only its keys' lines, comments and all else kept;
/// when that isn't all a line holds, the table is written out again without them.
#[test]
fn a_valid_config_loses_only_its_keys() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let text = "# mine\n[romm]\nurl = \"u\" # home\npassword = \"TESTKEY\"\n[desktop]\ntoken = \"keep\"\n";
    let s = strip_from_text(text, &names);
    assert_eq!(s.text, "# mine\n[romm]\nurl = \"u\" # home\n[desktop]\ntoken = \"keep\"\n");
    assert!(s.left_out.is_none());
    let text = "romm = { url = \"u\", password = \"TESTKEY\" }\n[desktop]\ntoken = \"keep\"\n";
    let s = strip_from_text(text, &names);
    assert!(!s.text.contains("TESTKEY") && s.text.contains("url = \"u\"") && s.text.contains("token = \"keep\""));
    assert_eq!(strip_from_text("[romm]\nurl = \"u\"\n", &names).text, "[romm]\nurl = \"u\"\n");
}

/// A config.toml that is valid TOML but writes a section as an array of tables (`[[romm]]`)
/// can't be read as settings, so its keys are read line by line and move: the copy loses
/// them too, from every table of the array.
#[test]
fn keys_in_an_array_of_tables_leave_a_valid_configs_copy() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/foo/api_key".into()]).collect();
    let cases = [
        ("[[romm]]\nurl = \"u\"\npassword = \"TESTKEY\"\n", "[[romm]]\nurl = \"u\"\n"),
        (
            "[desktop]\nui_scale = 1.0\n[[metadata]]\nsteamgriddb_key = \"TESTKEY\"\n[[metadata]]\nsteamgriddb_key = \"TESTKEY\"\n",
            "[desktop]\nui_scale = 1.0\n[[metadata]]\n[[metadata]]\n",
        ),
        ("[[achievements]]\r\nsteam_web_api_key = \"TESTKEY\"\r\n", "[[achievements]]\r\n"),
        ("[[addons.settings.foo]]\napi_key = \"TESTKEY\"\nregion = 1\n", "[[addons.settings.foo]]\nregion = 1\n"),
    ];
    for (text, want) in cases {
        let s = strip_from_text(text, &names);
        assert_eq!(s.text, want, "from:\n{text}");
        assert!(s.left_out.is_none());
    }
    // Through a start: the key moves, and neither config.toml nor the copy keeps it.
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    crate::test_support::write_file(&file, "[[romm]]\nurl = \"http://r\"\npassword = \"TESTKEY-aot\"\n");
    st.config = Config::load_file(&file);
    assert_eq!(in_config(&st.config), map(&[("romm-password", "TESTKEY-aot")]));
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.config.secrets_in_file.values().is_empty()));
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(keys, map(&[("romm-password", "TESTKEY-aot")]));
    let bak = file.with_extension("toml.bak");
    for f in [&file, &bak] {
        let text = std::fs::read_to_string(f).unwrap();
        assert!(!text.contains("TESTKEY"), "{}: {text}", f.display());
    }
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), "[[romm]]\nurl = \"http://r\"\n");
}

/// The log says what a broken config's copy left out by name, never with a value.
#[test]
fn the_copy_of_a_broken_config_is_said_by_name_only() {
    secrets_log();
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let text =
        "x = = 1\n[romm]\npassword: \"TESTKEY-never-logged-r6\"\n[desktop]\napi_token = \"TESTKEY-never-logged-r6\"\n";
    strip_from_text(text, &names);
    let lines = secrets_log().lock().clone();
    let said = "config.toml isn't valid TOML, so its copy leaves out every line naming a key: romm-password, \
                settings named like a token";
    assert!(lines.iter().any(|l| l == said), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("TESTKEY-never-logged-r6")), "{lines:?}");
}

/// Keys a config.toml that isn't valid TOML held but that couldn't be read are lost: Settings
/// names them and asks for them again (never a value), until they are typed. Keys that moved
/// aren't asked for.
#[test]
fn keys_a_broken_config_lost_are_asked_for_in_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon_with_a_key(&mut st, "foo");
    // An add-on whose secret setting isn't named like one.
    let dir = st.paths.data_dir.join("addons").join("bar");
    crate::test_support::write_file(
        &dir.join("addon.toml"),
        "id = \"bar\"\nkind = \"metadata\"\nexec = \"main.sh\"\n\n[[settings]]\nkey = \"pin\"\nkind = \"secret\"\n",
    );
    crate::test_support::write_exe(&dir.join("main.sh"), "#!/bin/sh\n");
    st.addons.refresh();
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\n[romm]\npassword: \"TESTKEY-lost\"\n[achievements]\nsteam_web_api_key = \"TESTKEY-moves\"\n\
         [addons.settings.foo]\napi_key = \"TESTKEY-lost\n[addons.settings.bar]\npin \"TESTKEY-lost\"\n",
    );
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    assert!(
        st.poll_until(Duration::from_secs(20), |st| st.secrets.ready && st.config.secrets_in_file.values().is_empty())
    );
    let bak = std::fs::read_to_string(file.with_extension("toml.bak")).unwrap();
    assert_eq!(bak, "ui_scale = = 2\n[romm]\n[achievements]\n[addons.settings.foo]\n[addons.settings.bar]\n");
    let lost = |st: &crate::app::AppState| {
        let (text, _) = st.keys_place_text();
        assert!(!text.contains("TESTKEY"), "{text}");
        text.split_once(". ").map(|(_, said)| said.to_string())
    };
    assert_eq!(
        lost(&st).as_deref(),
        Some(
            "Lodestar couldn't read your config.toml, so it couldn't keep the bar add-on's pin (Add-ons window), \
             your RomM password (Settings, Libraries, RomM) and keys in your add-ons' settings (Add-ons window): \
             type them again"
        )
    );
    st.config.romm.password = Some("typed".into());
    st.config.addons.secrets.entry("bar".into()).or_default().insert("pin".into(), "typed".into());
    assert_eq!(
        lost(&st).as_deref(),
        Some(
            "Lodestar couldn't read your config.toml, so it couldn't keep keys in your add-ons' settings (Add-ons \
             window): type them again"
        )
    );
    st.config.addons.secrets.entry("foo".into()).or_default().insert("api_key".into(), "typed".into());
    assert_eq!(lost(&st), None);
}

/// The keys a broken config.toml lost are asked for at every start, not only the first (which
/// writes config.toml again, valid), until each is typed again or the user says not to ask.
/// config.toml keeps their names, never a value.
#[test]
fn keys_a_broken_config_lost_are_asked_for_until_typed_or_dismissed() {
    let tmp = tempfile::tempdir().unwrap();
    let start = || {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready
            && st.config.secrets_in_file.values().is_empty()));
        st
    };
    let lost = |st: &crate::app::AppState| st.keys_lost_text();
    let st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\n[romm]\npassword: \"TESTKEY-lost\"\n[metadata]\nsteamgriddb_key: \"TESTKEY-lost\"\n\
         [achievements]\nsteam_web_api_key = \"TESTKEY-moves\"\n",
    );
    let both = "Lodestar couldn't read your config.toml, so it couldn't keep your RomM password (Settings, \
                Libraries, RomM) and your SteamGridDB API key (Settings, Metadata): type them again";
    let st = start();
    assert_eq!(lost(&st).as_deref(), Some(both));
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("[keys_lost]") && !saved.contains("TESTKEY"), "{saved}");
    drop(st);
    // config.toml is valid now: the next start still asks.
    let mut st2 = start();
    assert_eq!(lost(&st2).as_deref(), Some(both));
    // Typed and saved: asked no more, and its name leaves config.toml.
    st2.config.romm.password = Some("typed".into());
    st2.save_config();
    let one = "Lodestar couldn't read your config.toml, so it couldn't keep your SteamGridDB API key (Settings, \
               Metadata): type it again";
    assert_eq!(lost(&st2).as_deref(), Some(one));
    drop(st2);
    let mut st3 = start();
    assert_eq!(st3.config.keys_lost.names, ["steamgriddb-key".to_string()].into());
    assert_eq!(lost(&st3).as_deref(), Some(one));
    // "Don't ask again": gone, also at the next start.
    st3.stop_asking_for_lost_keys();
    assert_eq!(lost(&st3), None);
    drop(st3);
    let st4 = start();
    assert_eq!(lost(&st4), None);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("keys_lost"));
}

/// A small random number source with a fixed start, so a failing case comes back.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// Where a planted secret goes, and its setting's name: Lodestar's own keys, add-ons' secret
/// settings (`bar`'s isn't named like one), and anything named like a credential elsewhere.
const PLANTED: &[(&str, &[&str])] = &[
    ("metadata", &["steamgriddb_key", "igdb_client_id", "igdb_client_secret", "thegamesdb_key"]),
    ("achievements", &["steam_web_api_key", "ra_api_key"]),
    ("romm", &["token", "username", "password"]),
    ("addons.settings.foo", &["api_key"]),
    ("addons.settings.\"com.x\"", &["api_key"]),
    ("addons.settings.bar", &["pin"]),
    ("desktop", &["token", "api_token", "apiKey", "PASSWORD", "client_secret", "passwd", "credentials", "Auth"]),
    ("auth", &["user", "steam"]),
];

/// The add-ons' secret settings among them.
const PLANTED_ADDONS: &[(&str, &str)] = &[("foo", "api_key"), ("com.x", "api_key"), ("bar", "pin")];

/// A random config.toml that isn't valid TOML, with `value` planted as a secret in a random
/// shape among ordinary settings and broken lines, and random line ends.
fn broken_config(r: &mut Rng, value: &str) -> String {
    let (table, keys) = r.pick(PLANTED);
    let key = r.pick(keys);
    let key = match r.below(6) {
        0 => format!("\"{key}\""),
        1 => format!("'{key}'"),
        // An escape for its first letter.
        2 => format!("\"\\u{:04x}{}\"", key.as_bytes()[0], &key[1..]),
        _ => key.to_string(),
    };
    let sep = r.pick(&[" = ", "=", "\t=\t", ": ", " ", " := ", " == ", " =\n"]);
    let v = match r.below(11) {
        0 => format!("'{value}'"),
        1 => format!("\"\"\"{value}\"\"\""),
        2 => format!("\"\"\"\n{value}\n\"\"\""),
        3 => format!("'''\n{value}'''"),
        4 => format!("\"{value}"),
        5 => value.to_string(),
        6 => format!("[ \"{value}\" ]"),
        7 => format!("[\n  \"{value}\",\n]"),
        8 => format!("\"\"\"\n{value}"),
        _ => format!("\"{value}\""),
    };
    let comment = r.pick(&["", "", " # mine", " # a } ] {"]);
    let set = format!("{key}{sep}{v}{comment}");
    let planted = match r.below(7) {
        0 => format!("{table}.{set}"),
        1 => format!("{table} = {{ url = \"u\", {set} }}"),
        2 => format!("{table} = {{\n  url = \"u\",\n  {set},\n}}"),
        3 => format!("{table} = {{\n  url = \"u\", {set},\n}}"),
        4 => format!("{table} = {{\n  url = \"u\"\n  , {set}\n}}"),
        5 => format!("[{table}] {set}"),
        _ => format!("[{table}]\nurl = \"u\"\n{set}"),
    };
    let ordinary: &[&str] = &[
        "[desktop]\nui_scale = 1.25",
        "[metadata]\nwikipedia = true",
        "[romm]\nurl = \"http://r\"",
        "last = \"The Secret of Monkey Island\"",
        "tags = [\n  \"a\",\n  [1],\n]",
        "note = \"\"\"\nline\n\"\"\"",
        "[game_options.\"Keyforge: Tokens of Power\"]\nlaunch = \"x\"",
        "keys_in_keyring = [\"romm-token\"]",
    ];
    let broken: &[&str] =
        &["x = = 1", "[unclosed", "y = \"open", "}", "{", ",", "= 3", "z = \"\"\"never closed", "list = [1, 2"];
    let mut parts = vec![planted, r.pick(broken).to_string()];
    for _ in 0..r.below(5) {
        parts.push(r.pick(ordinary).to_string());
    }
    for _ in 0..r.below(3) {
        parts.push(r.pick(broken).to_string());
    }
    // Shuffled, so the secret sits anywhere.
    for i in (1..parts.len()).rev() {
        let j = r.below(i + 1);
        parts.swap(i, j);
    }
    let end = r.pick(&["\n", "\r\n", "\r"]);
    let bom = if r.below(8) == 0 { "\u{feff}" } else { "" };
    let text = format!("{bom}{}{end}", parts.join("\n"));
    let mut text = if end == "\n" { text } else { text.replace('\n', end) };
    if toml::from_str::<toml::Table>(&text).is_ok() {
        text.push_str("x = = 1\n");
    }
    text
}

/// Random broken config.toml files with a secret planted in random shapes: the value never
/// stays in the copy, never reaches config.toml (once the keys that could be read have moved)
/// and never reaches the log, and cleaning the copy again changes nothing.
#[test]
fn no_broken_config_ever_leaves_a_key_behind() {
    secrets_log();
    let names: Vec<String> = KNOWN
        .iter()
        .map(|k| k.name.to_string())
        .chain(PLANTED_ADDONS.iter().map(|(id, key)| addon_name(id, key)))
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let bak = dir.path().join("config.toml.bak");
    let mut r = Rng(0x5eed_1e55_0fc0_ffee);
    let mut seen = secrets_log().lock().len();
    for n in 0..3000 {
        let value = format!("{NEVER_LOGGED}-fuzz{n}");
        let text = broken_config(&mut r, &value);
        let s = strip_from_text(&text, &names);
        assert!(!s.text.contains(&value), "case {n}:\n{text}\n--- copy:\n{}", s.text);
        assert_eq!(strip_from_text(&s.text, &names).text, s.text, "case {n}: cleaned again:\n{text}");
        // Through loading, as a start does: the copy, and config.toml once the keys moved.
        std::fs::write(&path, &text).unwrap();
        let mut c = Config::load_file(&path);
        // The start cleans the copy again once the add-ons' secret settings are known.
        let copy = strip_from_text(&std::fs::read_to_string(&bak).unwrap(), &names).text;
        assert!(!copy.contains(&value), "case {n}:\n{text}\n--- config.toml.bak:\n{copy}");
        c.addons.split_secrets(PLANTED_ADDONS.iter().copied());
        c.secrets_in_file = Default::default();
        c.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains(&value), "case {n}:\n{text}\n--- config.toml:\n{saved}");
        let lines = secrets_log().lock();
        let new = &lines[seen..];
        assert!(new.iter().all(|l| !l.contains(&value)), "case {n}:\n{text}\n--- log: {new:?}");
        seen = lines.len();
    }
}
