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

[sharing]
identity_key = "TESTKEY-pc"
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

/// A config.toml with a setting Lodestar can't read (a wrong type) and every key: the other
/// settings are kept, but no key is taken from it and, as it mentions keys, no copy of it is
/// kept either. Settings and the log name the keys to type again, never a value.
#[test]
fn a_config_with_a_setting_that_cant_be_read_gives_no_key_and_no_copy() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let old = OLD_CONFIG.replace("TESTKEY", NEVER_LOGGED);
    std::fs::write(&path, format!("ui_scale = \"big\"\n{old}")).unwrap();
    let c = Config::load_file(&path);
    assert!(in_config(&c).is_empty() && c.secrets_in_file.values().is_empty(), "{c:?}");
    assert_eq!(c.achievements.ra_username, "player", "the other settings are kept");
    assert!(!dir.path().join("config.toml.bak").exists());
    let every: BTreeSet<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    assert_eq!(c.keys_lost, KeysLost { no_copy: true, names: every, ..Default::default() });
    c.save(&path).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains(NEVER_LOGGED) && saved.contains("ra_username") && saved.contains("[keys_lost]"));
    let lines = secrets_log().lock().clone();
    assert!(lines.iter().all(|l| !l.contains(NEVER_LOGGED)), "{lines:?}");
    let said = "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it. \
                Type these again: igdb-client-id, igdb-client-secret, retroachievements-api-key, romm-password, \
                romm-token, romm-username, steam-web-api-key, steamgriddb-key and thegamesdb-key";
    assert!(lines.iter().any(|l| l.contains("ignored invalid `ui_scale`") && l.ends_with(said)), "{lines:?}");
}

/// A config.toml whose only problem is a game option this version can't read (a newer or older
/// version wrote it) is read as settings: the option drops only itself, the keys are taken as
/// from any config.toml (none is asked for), and its copy keeps the option without the keys.
#[test]
fn a_config_with_a_game_option_that_cant_be_read_keeps_its_keys() {
    secrets_log();
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon(&mut st, "foo", "api_key");
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    let option = "[game_options_by_source.steam]\ngs_sharpness = 300\nmangohud = \"on\"\n";
    let addon = "[addons.settings.foo]\napi_key = \"TESTKEY-addon\"\nregion = \"eu\"\n";
    crate::test_support::write_file(&file, format!("{OLD_CONFIG}\n{option}{addon}"));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    st.config = Config::load(&st.paths);
    let every: BTreeSet<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    assert_eq!(in_config(&st.config).into_keys().collect::<BTreeSet<_>>(), every);
    assert!(st.config.keys_lost.is_empty());
    assert_eq!(st.config.game_options_by_source["steam"].gs_sharpness, None);
    let copy = std::fs::read_to_string(&bak).unwrap();
    assert!(!copy.contains("TESTKEY") && copy.contains("gs_sharpness = 300") && copy.contains("region"), "{copy}");
    assert_eq!(mode(&bak), 0o600);
    // The log says it isn't the file as it was.
    let lines = secrets_log().lock().clone();
    let said = format!("kept the rest, a copy without its keys saved as {}", bak.display());
    assert!(lines.iter().any(|l| l.ends_with(&said)), "{lines:?}");
    // The keys move as from any config.toml: the add-on's too.
    st.start_secrets(None, false);
    assert!(
        st.poll_until(Duration::from_secs(20), |st| st.secrets.ready && st.config.secrets_in_file.values().is_empty())
    );
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(keys.len(), KNOWN.len() + 1, "{:?}", keys.keys());
    assert_eq!(st.keys_lost_text(), None);
    for f in [&file, &bak] {
        assert!(!std::fs::read_to_string(f).unwrap().contains("TESTKEY"), "{}", f.display());
    }
}

/// A config.toml whose only problem is a game option, with a key Lodestar doesn't read at its
/// place (a misspelt section, another case, a name of its own, an add-on that isn't installed):
/// the keys at their places are taken as before, but as the text still mentions a key, no copy
/// is kept. Settings names the keys it named that weren't taken; the log never has a value.
#[test]
fn a_config_with_a_game_option_and_a_key_elsewhere_keeps_no_copy() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), &[("bar", "pin")]);
    let path = config_dir.join("config.toml");
    let bak = config_dir.join("config.toml.bak");
    let option = "[game_options]\ngs_sharpness = \"x\"\n";
    let taken = "[romm]\nurl = \"http://r\"\ntoken = \"TESTKEY-taken\"\n";
    // The key elsewhere, the names Settings asks for, and whether config.toml keeps it after a
    // save (an add-on setting Lodestar doesn't know as secret stays an ordinary setting).
    let cases: &[(&str, &[&str], bool)] = &[
        ("[achievement]\nsteam_web_api_key = \"@\"\n", &["steam-web-api-key"], false),
        ("[Romm]\npassword = \"@\"\n", &["romm-password"], false),
        ("[metadata]\nsteamgriddb_api_key = \"@\"\n", &[], false),
        ("[desktop]\napiToken = \"@\"\n", &[], false),
        ("[game_options_by_source.steam]\nkey = \"@\"\n", &[], false),
        ("ra_api_key = \"@\"\n", &["retroachievements-api-key"], false),
        ("steam_web_api_key = \"@\"\n", &["steam-web-api-key"], false),
        ("[addons.settings.gone]\napi_key = \"@\"\n", &[], true),
        ("[addons.settings.bar]\nPIN = \"@\"\n", &["addon/bar/pin"], true),
        // Also at its place, where it was taken: not asked for.
        ("[Romm]\ntoken = \"@\"\n", &[], false),
    ];
    for (n, (elsewhere, names, stays)) in cases.iter().enumerate() {
        let value = format!("{NEVER_LOGGED}-gameopt{n}");
        let elsewhere = elsewhere.replace('@', &value);
        // A setting outside any table goes first.
        let text = match elsewhere.starts_with('[') {
            true => format!("{option}{taken}{elsewhere}"),
            false => format!("{elsewhere}{option}{taken}"),
        };
        let _ = std::fs::remove_file(&bak);
        std::fs::write(&path, &text).unwrap();
        let seen = secrets_log().lock().len();
        assert!(toml::from_str::<Config>(&text).is_ok() && !Config::parse_lenient(&text).1.is_empty(), "{text}");
        let c = Config::load_with(&path, Some(&addons));
        assert_eq!(c.romm.token.as_deref(), Some("TESTKEY-taken"), "{text}");
        assert!(!bak.exists(), "a copy was kept of:\n{text}");
        let names = names.iter().map(|n| n.to_string()).collect();
        assert_eq!(c.keys_lost, KeysLost { stale_option: true, names, ..Default::default() }, "{text}");
        c.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved.contains(&value), *stays, "{text}\n---\n{saved}");
        let lines = secrets_log().lock();
        assert!(lines[seen..].iter().all(|l| !l.contains(&value)), "logged, from:\n{text}");
        // It was read: said as a game option it couldn't read, in the log and in Settings.
        let said = "Lodestar couldn't read a game option in your settings file. The file mentioned keys, so \
                    Lodestar didn't keep a copy of it";
        let ours: Vec<&String> = lines[seen..].iter().filter(|l| l.contains(&*path.to_string_lossy())).collect();
        assert!(ours.iter().any(|l| l.contains(said)), "{text}");
        assert!(ours.iter().all(|l| !l.contains("couldn't be read")), "{ours:?}");
        assert!(lost_words(&c.keys_lost, &[]).starts_with(said), "{text}");
        drop(lines);
        // Kept in config.toml, so Settings says the same after a restart.
        assert_eq!(Config::load_with(&path, Some(&addons)).keys_lost, c.keys_lost, "{saved}");
    }
}

/// A game option that can't be read is logged by its path only: a flag of `gs_more` has a name
/// of the user's own, and its value may be a token.
#[test]
fn a_dropped_game_option_is_logged_without_its_value() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let value = format!("{NEVER_LOGGED}-flag");
    for (text, said) in [
        (
            "[game_options_by_source.steam]\ngs_more = { \"--api-token\" = \"@\", \"--fsr\" = \"on\" }\n",
            "ignored invalid `game_options_by_source.steam.gs_more.--api-token`",
        ),
        ("[game_options]\ngs_more = { \"--api-token\" = \"@\" }\n", "ignored invalid `game_options.gs_more`"),
        ("[game_options]\ngs_sharpness = \"@\"\n", "ignored invalid `game_options.gs_sharpness`"),
    ] {
        let text = text.replace('@', &value);
        std::fs::write(&path, &text).unwrap();
        let seen = secrets_log().lock().len();
        let _ = Config::load_file(&path);
        let lines = secrets_log().lock();
        assert!(lines[seen..].iter().all(|l| !l.contains(&value)), "logged, from:\n{text}");
        let ours: Vec<&String> = lines[seen..].iter().filter(|l| l.contains(&*path.to_string_lossy())).collect();
        assert!(ours.iter().any(|l| l.contains(said)), "{ours:?}");
    }
}

/// A config.toml that writes a section as an array of tables (`[[romm]]`) is valid TOML that
/// Lodestar can't read as settings: the same, no key taken and no copy kept.
#[test]
fn a_config_with_an_array_of_tables_gives_no_key_and_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let value = format!("{NEVER_LOGGED}-aot");
    for (text, name) in [
        (format!("[[romm]]\nurl = \"http://r\"\npassword = \"{value}\"\n"), "romm-password"),
        (format!("[desktop]\nui_scale = 1.0\n[[metadata]]\nsteamgriddb_key = \"{value}\"\n"), "steamgriddb-key"),
        (format!("[[achievements]]\r\nsteam_web_api_key = \"{value}\"\r\n"), "steam-web-api-key"),
    ] {
        std::fs::write(&path, &text).unwrap();
        let c = Config::load_file(&path);
        assert!(in_config(&c).is_empty(), "{text}");
        assert!(!dir.path().join("config.toml.bak").exists(), "{text}");
        assert_eq!(
            c.keys_lost,
            KeysLost { no_copy: true, names: [name.to_string()].into(), ..Default::default() },
            "{text}"
        );
        c.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&value));
    }
}

/// Keys the store holds keep working when config.toml can't be read: they aren't asked for,
/// and nothing of the file reaches the store, its copy or config.toml.
#[test]
fn keys_already_kept_keep_working_after_a_config_that_cant_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    KeysFile::in_dir(&st.paths.config_dir).put("romm-password", "kept-before").unwrap();
    let file = st.paths.config_file();
    let value = format!("{NEVER_LOGGED}-start");
    crate::test_support::write_file(
        &file,
        format!("ui_scale = = 2\n[romm]\npassword = \"{value}\"\n[achievements]\nsteam_web_api_key = \"{value}\"\n"),
    );
    st.config = Config::load(&st.paths);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    assert_eq!(st.config.romm.password.as_deref(), Some("kept-before"), "the stored key is used");
    let keys = KeysFile::in_dir(&st.paths.config_dir).read_all().unwrap();
    assert_eq!(keys, map(&[("romm-password", "kept-before")]));
    assert!(!file.with_extension("toml.bak").exists());
    let (line, _) = st.keys_place_text();
    let said = "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it. \
                Type it again: your Steam Web API key (Settings, Achievements)";
    assert!(line.ends_with(said), "{line}");
    st.save_config();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains(&value) && !saved.contains("kept-before"), "{saved}");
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
        dismissed: Default::default(),
        watch_for: Duration::ZERO,
        own_file: false,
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
/// No word of it is named like a credential: a config holding it mentions a key only by the
/// names around it.
const NEVER_LOGGED: &str = "Hidden-never-logged";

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
            if ["lodestar::secrets", "lodestar::app", "lodestar::config"].iter().any(|p| t.starts_with(p))
                || line.contains(NEVER_LOGGED)
            {
                if r.level() == log::Level::Warn {
                    secrets_warnings().lock().push(line.clone());
                }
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

/// The lines of [`secrets_log`] logged as warnings.
pub(super) fn secrets_warnings() -> &'static parking_lot::Mutex<Vec<String>> {
    static LINES: std::sync::OnceLock<parking_lot::Mutex<Vec<String>>> = std::sync::OnceLock::new();
    LINES.get_or_init(|| parking_lot::Mutex::new(vec![]))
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

/// A config.toml that isn't valid TOML: the settings fall back to the defaults. Its copy is kept
/// (byte for byte, private) when it mentions no key, also with Lodestar's own lists of key
/// names in it, and not at all when it mentions one anywhere.
#[test]
fn a_config_that_is_not_valid_toml_is_copied_only_without_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let bak = dir.path().join("config.toml.bak");
    let text = "# mine\r\nui_scale = = 2\nkeys_in_keyring = [\"romm-token\", \"addon/com.x/api_key\"]\n\
                keys_cleared = ['steam-web-api-key']\n[keys_lost]\nno_copy = true\nnames = [\"romm-password\"]\n\
                [desktop]\nlast = \"Doom\"\n[romm]\nurl = \"http://r\"\n";
    std::fs::write(&path, text).unwrap();
    let c = Config::load_file(&path);
    assert_eq!(c, Config::default());
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), text);
    assert_eq!(mode(&bak), 0o600);
    std::fs::remove_file(&bak).unwrap();
    for more in ["note = \"the secret door\"", "[auth]", "x = 'Monkey Island'", "[romm]\nusername = 1"] {
        std::fs::write(&path, format!("{text}{more}\n")).unwrap();
        let c = Config::load_file(&path);
        assert!(!bak.exists(), "{more}");
        assert!(c.keys_lost.no_copy, "{more}");
    }
}

/// Add-on settings of a config.toml with a setting Lodestar can't read: those named like a
/// credential or like an add-on's secret setting (also under an id no add-on has, a misspelt
/// one, say) are forgotten with the keys; the others are kept.
#[test]
fn addon_keys_of_a_config_that_cant_be_read_are_forgotten() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon(&mut st, "bar", "pin");
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = \"big\"\n[addons.settings.bar]\npin = \"1234\"\nregion = \"eu\"\n\
         [addons.settings.gone]\napiToken = \"x\"\nlanguage = \"en\"\n\
         [addons.settings.baar]\nPin = \"5678\"\nmode = \"x\"\n",
    );
    let c = Config::load(&st.paths);
    let kept: BTreeMap<String, BTreeMap<String, String>> =
        [("bar", map(&[("region", "eu")])), ("baar", map(&[("mode", "x")])), ("gone", map(&[("language", "en")]))]
            .map(|(id, m)| (id.to_string(), m))
            .into();
    assert_eq!(c.addons.settings, kept);
    assert_eq!(c.keys_lost.names, ["addon/bar/pin".to_string()].into());
    assert!(!file.with_extension("toml.bak").exists());
}

/// An add-on in the add-ons folder `addons` whose setting `key` is secret.
fn write_addon(addons: &Path, id: &str, key: &str) {
    let dir = addons.join(id);
    crate::test_support::write_file(
        &dir.join("addon.toml"),
        format!(
            "id = \"{id}\"\nkind = \"metadata\"\nexec = \"main.sh\"\n\n[[settings]]\nkey = \"{key}\"\nkind = \"secret\"\n"
        ),
    );
    crate::test_support::write_exe(&dir.join("main.sh"), "#!/bin/sh\n");
}

/// The same in the test home of `st`, which then knows it.
fn install_addon(st: &mut crate::app::AppState, id: &str, key: &str) {
    write_addon(&st.paths.data_dir.join("addons"), id, key);
    st.addons.refresh();
}

/// An older Lodestar's config.toml.bak (copied as it was, readable by everyone) loses every key
/// at the next start, also when config.toml has none left to move, and also keys config.toml
/// no longer has. A copy without keys is made private all the same.
#[test]
fn an_old_backup_loses_every_key_at_start() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon(&mut st, "foo", "api_key");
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

/// An add-on's secret setting in a config.toml that isn't valid TOML counts as a key by its own
/// name, also one not named like a credential (`pin`), escaped, under an add-on id with dots:
/// no copy is kept, and Settings names it.
#[test]
fn an_addons_key_in_a_config_that_is_not_valid_toml_leaves_no_copy() {
    for (id, header) in [("bar", "bar"), ("com.example.meta", "\"com.example.meta\"")] {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = crate::app::AppState::for_test(tmp.path());
        install_addon(&mut st, id, "pin");
        let file = st.paths.config_file();
        let value = format!("{NEVER_LOGGED}-addon");
        let text = format!("ui_scale = = 2\n[addons.settings.{header}]\n\"p^u0069n\" = \"{value}\"\n");
        crate::test_support::write_file(&file, esc(&text));
        st.config = Config::load(&st.paths);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
        assert!(!file.with_extension("toml.bak").exists());
        let (line, _) = st.keys_place_text();
        assert!(line.ends_with(&format!("Type it again: the {id} add-on's pin (Add-ons window)")), "{line}");
        st.save_config();
        assert!(!std::fs::read_to_string(&file).unwrap().contains(&value));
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

/// Every shape of a config.toml with a key that Lodestar can't read the checks of the keys'
/// move tried (all but the last few aren't valid TOML): values over several lines, settings
/// side by side, commas first, slips for `=`, escapes, names with blanks or hidden characters,
/// byte order marks, line ends of every kind, tables that can't be named, arrays of tables.
const BROKEN_SHAPES: &[(&str, &str)] = &[
    ("dotted", "x = = 1\nromm.password = \"TESTKEY-d\"\n"),
    ("dotted-quoted", "x = = 1\n\"romm\".'password' = \"TESTKEY-dq\"\n"),
    ("dotted-spaces", "x = = 1\nromm . password=\"TESTKEY-ds\"\n"),
    (
        "dotted-under-section",
        "x = = 1\n[achievements]\nshow = true\n[romm]\nurl.x = 1\n[metadata]\nwikipedia = true\n\"steamgriddb_key\" = 'TESTKEY-dus'\n",
    ),
    ("comment-after", "x = = 1\n[romm]\npassword = \"TESTKEY-c\" # note\n"),
    ("comment-after-ml", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-cml\"\"\" # note\n"),
    ("comment-after-ml-table", "x = = 1\nromm = { # c\n  # c2 { [\n  password = \"TESTKEY-cmt\", # c3 }\n}\n"),
    ("crlf", "x = = 1\r\n[romm]\r\npassword = \"TESTKEY-crlf\"\r\n"),
    ("crlf-table", "x = = 1\r\nromm = {\r\n  url = \"u\",\r\n  password = \"TESTKEY-crlft\",\r\n}\r\n"),
    ("crlf-mlstring", "x = = 1\r\n[romm]\r\npassword = \"\"\"\r\nTESTKEY-crlfs\"\"\"\r\nurl = \"u\"\r\n"),
    ("crlf-mlliteral", "x = = 1\r\n[romm]\r\npassword = '''\r\nTESTKEY-crlfl\r\n'''\r\n"),
    ("bom-header-first", "\u{feff}[romm]\npassword = \"TESTKEY-bom\"\nx = = 1\n"),
    ("bom-dotted-first", "\u{feff}romm.password = \"TESTKEY-bomd\"\nx = = 1\n"),
    ("bom-table-first", "\u{feff}romm = {\n  password = \"TESTKEY-bomt\",\n}\nx = = 1\n"),
    ("repeated-key", "[romm]\npassword = \"TESTKEY-r1\"\npassword = \"TESTKEY-r2\"\n"),
    ("repeated-table", "[romm]\nurl = \"u\"\n[metadata]\nwikipedia = true\n[romm]\npassword = \"TESTKEY-rt\"\n"),
    ("header-spaces-comment", "x = = 1\n[ romm ] # c [x]\npassword = \"TESTKEY-hs\"\n"),
    ("header-quoted", "x = = 1\n[\"romm\"]\npassword = \"TESTKEY-hq\"\n"),
    ("header-addon", "x = = 1\n[ addons . settings . \"com.x\" ]\napi_key = \"TESTKEY-ha\"\n"),
    ("unicode-escaped-key", "x = = 1\n[romm]\n\"pass\\u0077ord\" = \"TESTKEY-ue\"\n"),
    ("unicode-escaped-header", "x = = 1\n[\"ro\\u006dm\"]\npassword = \"TESTKEY-ueh\"\n"),
    ("tabs-no-spaces", "x = = 1\n\t[romm]\n\tpassword=\"TESTKEY-tab\"\n"),
    ("brace-in-string", "x = = 1\nromm = {\n  url = \"}{\",\n  password = \"TESTKEY-bs\",\n}\n"),
    ("hash-in-string", "x = = 1\nromm = {\n  url = \"#\",\n  password = \"TESTKEY-hash\",\n}\n"),
    ("array-in-table", "x = = 1\nromm = {\n  tags = [\n    \"a\",\n  ],\n  password = \"TESTKEY-at\",\n}\n"),
    ("nested-array-in-table", "x = = 1\nromm = {\n  tags = [\n    [1],\n  ],\n  password = \"TESTKEY-nat\",\n}\n"),
    ("nested-array-in-section", "x = = 1\n[romm]\ntags = [\n  [1],\n]\npassword = \"TESTKEY-nas\"\n"),
    ("ml-string-escaped-quotes", "x = = 1\n[romm]\npassword = \"\"\"TEST\\\"\"\"KEY-esc\n\"\"\"\n"),
    ("ml-string-five-quotes", "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-five\"\"\"\"\"\nurl = \"u\"\n"),
    ("ml-backslash-continuation", "x = = 1\n[romm]\npassword = \"\"\"\\\n   TESTKEY-cont\\\n   \"\"\"\n"),
    ("literal-with-dquotes", "x = = 1\n[romm]\nurl = '\"\"\"'\npassword = \"TESTKEY-ld\"\n"),
    ("ml-literal-with-dquotes", "x = = 1\n[romm]\nurl = '''\"\"\"'''\npassword = \"TESTKEY-mld\"\n"),
    (
        "mispaired-ml",
        "[desktop]\nnote = \"\"\"hello\n[romm]\npassword = \"TESTKEY-mp\"\n[x]\nother = \"\"\"multi\nline\"\"\"\n",
    ),
    ("table-then-key-same-line", "x = = 1\nromm = { url = \"u\" }; password = \"TESTKEY-semi\"\n"),
    ("table-close-then-key", "x = = 1\nromm = {\n  url = \"u\"\n}\n[romm]\npassword = \"TESTKEY-tck\"\n"),
    ("addon-dotted-quoted-ml", "x = = 1\naddons.settings.\"com.x\" = {\n  api_key = \"\"\"\nTESTKEY-adm\n\"\"\",\n}\n"),
    ("nested-dotted-in-table", "x = = 1\nromm = {\n  a.b = 1,\n  password = \"TESTKEY-ndt\",\n}\n"),
    (
        "dotted-into-table",
        "x = = 1\nachievements = {\n  show = true }\nromm = { password.x = 1,\n password = \"TESTKEY-dit\" }\n",
    ),
    (
        "multiple-tables-one-line-open",
        "x = = 1\nmetadata = { wikipedia = true }, romm = {\n  password = \"TESTKEY-mto\",\n}\n",
    ),
    ("value-on-next-line-of-key", "x = = 1\n[romm]\npassword =\n\"TESTKEY-nl\"\n"),
    ("integer-not-string", "x = = 1\n[romm]\npassword = [\n\"TESTKEY-arr\"\n]\n"),
    ("secret-after-unclosed-ml-in-other-section", "[desktop]\nnote = '''\nabc\n[romm]\npassword = \"TESTKEY-ucl\"\n"),
    (
        "table-header-in-ml-table-string",
        "x = = 1\nromm = {\n  url = \"\"\"\n[x]\n\"\"\",\n  password = \"TESTKEY-thm\",\n}\n",
    ),
    ("only-key-garbage-after", "[romm]\npassword = \"TESTKEY-g\" ,\n"),
    ("deep-open-table", "x = = 1\naddons = { settings = { \"com.x\" = {\n  api_key = \"TESTKEY-deep\",\n} } }\n"),
    ("ml-secret-unclosed", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-u1\n"),
    ("ml-secret-unclosed-literal", "x = = 1\n[romm]\npassword = '''\nTESTKEY-u1l\n"),
    ("ml-secret-unclosed-sameline", "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-u2\nTESTKEY-u2b\n"),
    ("ml-secret-unclosed-then-section", "[romm]\npassword = \"\"\"\nTESTKEY-u3\n[desktop]\nx = = 1\n"),
    ("ml-secret-then-reopen", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-ro\nurl = \"\"\"x\"\"\"\n"),
    ("ml-secret-then-reopen-literal", "x = = 1\n[romm]\npassword = '''\nTESTKEY-rol\nurl = '''x'''\n"),
    ("ml-secret-closed-then-ml", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY-ok\n\"\"\"\nurl = \"\"\"x\"\"\"\n"),
    ("addon-ml-secret-unclosed", "x = = 1\n[addons.settings.\"com.x\"]\napi_key = \"\"\"\nTESTKEY-aml\n"),
    ("two-keys-one-line-ml-table", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-2k\",\n}\n"),
    ("two-keys-secret-first-ml-table", "x = = 1\nromm = {\n  password = \"TESTKEY-2kf\", url = \"u\",\n}\n"),
    (
        "array-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  tags = [\"a\",\n    \"b\"], password = \"TESTKEY-acs\",\n}\n",
    ),
    (
        "mlstring-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  note = \"\"\"\nx\"\"\", password = \"TESTKEY-mcs\",\n}\n",
    ),
    (
        "table-close-then-secret-ml-table",
        "x = = 1\nromm = {\n  sub = { a = 1,\n  b = 2 }, password = \"TESTKEY-tcs\",\n}\n",
    ),
    ("array-unclosed-stray-close", "x = = 1\nlist = [1, 2\n[romm]\npassword = \"TESTKEY-as\"\nother = 3]\n"),
    ("array-unclosed-in-table-line", "meta = { a = [1, 2 }\n[romm]\npassword = \"TESTKEY-aut\"\n"),
    ("array-comment-bracket", "x = = 1\n[romm]\ntags = [ \"a\", # ]\n \"b\" ]\npassword = \"TESTKEY-acb\"\n"),
    (
        "reopen-false-positive",
        "[desktop]\nnote = \"\"\"\nfoo = \"\"\"\n[romm]\npassword = \"TESTKEY-rf\"\n[x]\ndesc = \"\"\"\nabc\n\"\"\"\ny = = 1\n",
    ),
    (
        "bom-crlf-reopen",
        "\u{feff}[desktop]\r\nnote = \"\"\"hello\r\n[romm]\r\npassword = \"TESTKEY-bcr\"\r\n[x]\r\nother = \"\"\"multi\r\nline\"\"\"\r\n",
    ),
    ("bom-twice", "\u{feff}\u{feff}[romm]\npassword = \"TESTKEY-b2\"\nx = = 1\n"),
    ("bom-crlf-dotted", "\u{feff}romm.password = \"TESTKEY-bcd\"\r\nx = = 1\r\n"),
    ("escaped-key-x", "x = = 1\n[romm]\n\"pass\\x77ord\" = \"TESTKEY-ex\"\n"),
    ("escaped-key-in-ml-table", "x = = 1\nromm = {\n  \"pass\\u0077ord\" = \"TESTKEY-emt\",\n}\n"),
    ("escaped-header-addon", "x = = 1\n[addons.settings.\"com\\u002ex\"]\napi_key = \"TESTKEY-eha\"\n"),
    ("literal-quoted-key", "x = = 1\n[romm]\n'password' = \"TESTKEY-lqk\"\n"),
    ("array-of-tables-header", "x = = 1\n[[romm]]\npassword = \"TESTKEY-aot\"\n"),
    ("whitespace-before-eq-ml", "x = = 1\n[romm]\npassword\t=\t\"\"\"\nTESTKEY-wml\"\"\"\n"),
    ("secret-ml-with-reopen-inside", "x = = 1\n[romm]\npassword = \"\"\"TESTKEY-ri\nurl = \"\"\"\n"),
    ("comment-line-with-eq-in-ml", "x = = 1\n[romm]\n# a = \"\"\"\npassword = \"TESTKEY-cl\"\n"),
    ("steam-top-level-ml-unclosed", "steam_web_api_key = \"\"\"\nTESTKEY-sw\nx = = 1\n"),
    ("metadata-ml-unclosed", "x = = 1\n[metadata]\nsteamgriddb_key = '''\nTESTKEY-sg\n"),
    ("mk-romm", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-mk1\",\n}\n"),
    (
        "mk-romm-no-trailing-comma",
        "x = = 1\nromm = {\n  url = \"u\",\n  username = \"user\", password = \"TESTKEY-mk2\"\n}\n",
    ),
    ("mk-metadata", "x = = 1\nmetadata = {\n  wikipedia = true, steamgriddb_key = \"TESTKEY-mk3\",\n}\n"),
    ("mk-achievements", "x = = 1\nachievements = {\n  show = true, steam_web_api_key = \"TESTKEY-mk4\",\n}\n"),
    ("mk-addon", "x = = 1\naddons.settings.\"com.x\" = {\n  region = \"eu\", api_key = \"TESTKEY-mk5\",\n}\n"),
    (
        "mk-nested",
        "x = = 1\naddons = {\n  settings = { \"com.y\" = { a = 1 }, \"com.x\" = { api_key = \"TESTKEY-mk6\" } },\n}\n",
    ),
    ("mk-oneline-fine", "x = = 1\nromm = { url = \"u\", password = \"TESTKEY-mk7\" }\n"),
    ("typo-colon", "[romm]\npassword: \"TESTKEY-t1\"\n"),
    ("typo-no-eq", "[romm]\npassword \"TESTKEY-t2\"\n"),
    ("typo-double-eq", "[romm]\npassword == \"TESTKEY-t3\"\n"),
    ("typo-unquoted", "[romm]\npassword = TESTKEY-t4\n"),
    ("typo-unclosed-quote", "[romm]\npassword = \"TESTKEY-t5\nurl = \"u\"\n"),
    ("typo-unclosed-header", "[romm\npassword = \"TESTKEY-t6\"\n"),
    ("typo-section-typo", "[rom]\npassword = \"TESTKEY-t7\"\nx = = 1\n"),
    (
        "mk-in-table-comment-between",
        "x = = 1\nromm = {\n  url = \"u\", # c\n  token = \"t\", password = \"TESTKEY-t8\",\n}\n",
    ),
    ("mk-closing-line", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-t9\" }\n"),
    ("run-crlf", "x = = 1\r\nromm = {\r\n  url = \"u\", password = \"TESTKEY-rc\",\r\n}\r\n"),
    ("run-comment-after", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-rca\", # note }\n}\n"),
    ("run-bom", "\u{feff}romm = {\n  url = \"u\", password = \"TESTKEY-rb\",\n}\nx = = 1\n"),
    ("run-literal", "x = = 1\nromm = {\n  url = 'u', password = 'TESTKEY-rl',\n}\n"),
    ("run-quoted-key", "x = = 1\nromm = {\n  url = \"u\", \"password\" = \"TESTKEY-rq\",\n}\n"),
    ("run-escaped-key", "x = = 1\nromm = {\n  url = \"u\", \"pass\\u0077ord\" = \"TESTKEY-re\",\n}\n"),
    ("run-repeated", "x = = 1\nromm = {\n  password = \"TESTKEY-rr1\", password = \"TESTKEY-rr2\",\n}\n"),
    ("run-ml-secret", "x = = 1\nromm = {\n  url = \"u\", password = \"\"\"\nTESTKEY-rml\"\"\",\n}\n"),
    (
        "run-ml-secret-literal-tail",
        "x = = 1\nromm = {\n  url = \"u\", password = '''\nTESTKEY-rmlt\n''', token = \"t\",\n}\n",
    ),
    (
        "run-after-ml-note",
        "x = = 1\nromm = {\n  url = \"u\", note = \"\"\"\na, b = c\"\"\", password = \"TESTKEY-ran\",\n}\n",
    ),
    (
        "run-array-comment-brace",
        "x = = 1\nromm = {\n  url = \"u\", tags = [ # c }\n  \"a\" ], password = \"TESTKEY-rac\",\n}\n",
    ),
    ("run-escape-value", "x = = 1\nromm = {\n  url = \"u\\x41\", password = \"TESTKEY-rev\\e\",\n}\n"),
    ("run-datetime", "x = = 1\nromm = {\n  when = 1979-05-27T07:32:00Z, password = \"TESTKEY-rdt\",\n}\n"),
    (
        "run-inline-array-of-tables",
        "x = = 1\nromm = {\n  url = \"u\", extra = [{ a = 1 }, { b = 2 }], password = \"TESTKEY-raot\",\n}\n",
    ),
    (
        "run-deep-addon",
        "x = = 1\naddons = {\n  a = 1, settings = { \"com.x\" = { region = \"eu\", api_key = \"TESTKEY-rda\" } },\n}\n",
    ),
    (
        "run-deep-addon-open",
        "x = = 1\naddons = {\n  a = 1, settings = { \"com.x\" = {\n    api_key = \"TESTKEY-rdo\",\n  } },\n}\n",
    ),
    ("run-close-then-dotted", "x = = 1\nromm = {\n  url = \"u\" }, metadata.steamgriddb_key = \"TESTKEY-rctd\"\n"),
    (
        "run-close-then-table",
        "x = = 1\nromm = {\n  url = \"u\"\n}, achievements = { steam_web_api_key = \"TESTKEY-rctt\" }\n",
    ),
    ("run-open-secret-first", "x = = 1\nromm = {\n  password = \"TESTKEY-ros\", sub = {\n    a = 1,\n  },\n}\n"),
    ("run-tabs", "x = = 1\nromm = {\n\turl\t=\t\"u\",\tpassword\t=\t\"TESTKEY-rt\",\n}\n"),
    ("run-unicode-value", "x = = 1\nromm = {\n  url = \"\u{00e9}\u{4e2d}\", password = \"TESTKEY-ru\u{00e9}\",\n}\n"),
    (
        "run-three-secrets",
        "x = = 1\nromm = {\n  token = \"TESTKEY-r3a\", username = \"TESTKEY-r3b\", password = \"TESTKEY-r3c\" }\n",
    ),
    ("run-under-section-table", "x = = 1\n[romm]\nextra = {\n  a = 1, b = 2,\n}\npassword = \"TESTKEY-rust\"\n"),
    ("run-section-two-settings", "x = = 1\n[romm]\nurl = \"u\", password = \"TESTKEY-rsts\"\n"),
    ("typo-missing-comma-run", "x = = 1\nromm = {\n  url = \"u\" password = \"TESTKEY-tmc\",\n}\n"),
    ("typo-section-no-comma", "[romm]\nurl = \"u\" password = \"TESTKEY-tsnc\"\n"),
    ("typo-slip-in-run", "x = = 1\nromm = {\n  url = \"u\", password: \"TESTKEY-tsr\",\n}\n"),
    ("typo-quoted-slip", "[romm]\n\"password\": \"TESTKEY-tqs\"\n"),
    ("typo-colon-eq", "[romm]\npassword := \"TESTKEY-tce\"\n"),
    ("header-and-key-one-line", "[romm] password = \"TESTKEY-hk\"\n"),
    ("cr-only-lines", "[romm]\rpassword = \"TESTKEY-cr\"\rurl = \"u\"\r"),
    ("blind-table-two-keys", "x = = 1\n[romm]\nopts = { a = 1 }, {\n  url = \"u\", password = \"TESTKEY-btk\",\n}\n"),
    ("blind-table-one-key", "x = = 1\n[romm]\nopts = { a = 1 }, {\n  password = \"TESTKEY-bto\",\n}\n"),
    ("blind-array-unclosed-two", "x = = 1\n[romm]\nlist = [{\n  url = \"u\", password = \"TESTKEY-bau\",\n"),
    (
        "dotted-section-key",
        "x = = 1\n[metadata]\nwikipedia = true\n[romm]\nsub.x = 1\n\"password\" = \"TESTKEY-dsk\" # c\n",
    ),
    (
        "key-repeated-sections",
        "[romm]\npassword = \"TESTKEY-krs1\"\n[metadata]\nsteamgriddb_key = \"TESTKEY-krs2\"\n[romm]\npassword = \"TESTKEY-krs3\"\n",
    ),
    ("split-dotted-and-section", "romm.url = \"u\"\n[romm]\npassword = \"TESTKEY-sds\"\n"),
    ("crlf-slip", "x = = 1\r\n[romm]\r\npassword: \"TESTKEY-cs\"\r\n"),
    ("nul-byte", "x = = 1\n[romm]\npassword = \"TESTKEY-nul\"\0\n"),
    ("invalid-utf8-elsewhere-sim", "x = = 1\n[romm]\npassword = \"TESTKEY-iu\"\n"),
    ("indent-header-tab", "x = = 1\n\t [ romm ]\t\npassword=\"TESTKEY-iht\"\n"),
    ("run-close-led-comma", "x = = 1\nromm = {\n  url = \"u\"\n  , password = \"TESTKEY-rclc\"\n}\n"),
    ("line-led-comma-two", "x = = 1\nromm = {\n  url = \"u\"\n  , token = \"t\", password = \"TESTKEY-llc2\"\n}\n"),
    ("cl-romm", "x = = 1\nromm = {\n  url = \"u\"\n  , password = \"TESTKEY-cl1\"\n}\n"),
    ("cl-romm-nospace", "x = = 1\nromm = {\n  url = \"u\"\n  ,password = \"TESTKEY-cl2\" }\n"),
    ("cl-metadata", "x = = 1\nmetadata = {\n  wikipedia = true\n  , steamgriddb_key = \"TESTKEY-cl3\"\n}\n"),
    ("cl-addon", "x = = 1\naddons.settings.\"com.x\" = {\n  region = \"eu\"\n  , api_key = \"TESTKEY-cl4\"\n}\n"),
    ("cl-comment-between", "x = = 1\nromm = {\n  url = \"u\" # c\n  # c2\n  , password = \"TESTKEY-cl5\"\n}\n"),
    ("cl-comma-own-line", "x = = 1\nromm = {\n  url = \"u\"\n  ,\n  password = \"TESTKEY-cl6\"\n}\n"),
    ("cl-secret-first", "x = = 1\nromm = {\n  password = \"TESTKEY-cl7\"\n  , url = \"u\"\n}\n"),
    (
        "broken-lines",
        "[achievements]\nsteam_web_api_key = \"TESTKEY1\"\nshow = \nother = [\n[metadata]\n  steamgriddb_key=\"TESTKEY2\"\n# steamgriddb_key = \"comment\"\n",
    ),
    ("quoted-addon-header", "x = = 1\n[addons.settings.\"com.x\"] # mine\napi_key = \"TESTKEY7\"\nregion = \"eu\"\n"),
    ("quoted-addon-dotted", "x = = 1\n[addons]\nsettings.'com.x'.api_key = \"TESTKEY8\"\n"),
    (
        "inline-tables",
        "ui_scale = = 2\nromm = { url = \"u\", password = \"TESTKEY1\" } # mine\nachievements = { show = true, steam_web_api_key = \"TESTKEY2\" }\nmetadata = {steamgriddb_key = \"TESTKEY3\"}\naddons.settings.\"com.x\" = { api_key = \"TESTKEY4\", region = \"eu\" }\nromm = { token = \"TESTKEY6\"\n[addons]\nsettings = { \"com.x\" = { api_key = \"TESTKEY5\" }, bar = { token = \"keep\" } }\nother = { a = 1 }\n",
    ),
    ("ml-table", "ui_scale = = 2\nromm = {\n  url = \"u\",\n  password = \"TESTKEY1\",\n}\nshow = 1\n"),
    (
        "ml-table-first-line",
        "ui_scale = = 2\nromm = { url = \"u\", token = \"TESTKEY2\",\n  password = \"TESTKEY3\" }\nx = 1\n",
    ),
    (
        "ml-table-nested-addon",
        "x = = 1\naddons = {\n  settings = {\n    \"com.x\" = { api_key = \"TESTKEY4\", region = \"eu\" },\n  },\n}\n",
    ),
    ("ml-basic-section", "x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY5\"\"\"\nurl = \"u\"\n"),
    ("ml-literal-section", "x = = 1\n[metadata]\nsteamgriddb_key = '''\nTESTKEY6\n'''\nsteam_store = true\n"),
    (
        "ml-string-in-ml-table",
        "x = = 1\nachievements = {\n  ra_api_key = \"\"\"TESTKEY7\n  \"\"\",\n  show = true,\n}\n",
    ),
    ("table-never-closed-above", "x = = 1\nother = {\n  a = 1,\nromm.password = \"TESTKEY8\"\n"),
    ("table-never-closed-two-keys", "x = = 1\nother = {\n  a = 1,\nromm.url = \"u\", romm.password = \"TESTKEY-on\"\n"),
    (
        "ml-never-closed-before-key",
        "x = = 1\n[romm]\nurl = \"\"\"\nu\n[achievements]\nsteam_web_api_key = \"TESTKEY9\"\nshow = true\n",
    ),
    (
        "ml-never-closed-after-key",
        "x = = 1\n[romm]\nurl = \"u\"\npassword = \"\"\"\nTESTKEY-never-closed\n[desktop]\nshow = 1\n",
    ),
    ("broken-line-in-ml-table", "x = = 1\nachievements = {\n  ra_api_key = \"TESTKEY-broken\" x,\n  show = true,\n}\n"),
    ("broken-run-in-ml-table", "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-broken\" x,\n}\n"),
    (
        "broken-first-line-of-table",
        "x = = 1\nmetadata = { steamgriddb_key = \"TESTKEY-first\" x,\n  steam_store = true,\n}\n",
    ),
    ("slip-colon-section", "[romm]\npassword: \"TESTKEY-slip\"\nurl: \"u\"\n"),
    ("slip-space-comment", "[romm]\nurl = \"u\"\npassword \"TESTKEY-slip\" # mine\n"),
    ("slip-dotted-colon", "x = = 1\nmetadata.steamgriddb_key:\"TESTKEY-slip\"\n"),
    ("slip-in-ml-table", "x = = 1\nachievements = {\n  ra_api_key: \"TESTKEY-slip\",\n  show = true,\n}\n"),
    ("escaped-key-u", "x = = 1\n[romm]\n\"pass\\u0077ord\" = \"TESTKEY-esc\"\nurl = \"u\"\n"),
    ("escaped-key-dotted-U", "x = = 1\nromm.\"pass\\U00000077ord\" = \"TESTKEY-esc\"\n"),
    ("array-never-closed", "x = = 1\n[romm]\ntags = [\n  1,\npassword = \"TESTKEY-arr\"\n"),
    (
        "string-left-open-basic",
        "[desktop]\nnote = \"\"\"hello\n[romm]\npassword = \"TESTKEY-open\"\n[x]\nother = \"\"\"multi\nline\"\"\"\n",
    ),
    (
        "string-left-open-literal",
        "[desktop]\nnote = '''hello\n[romm]\npassword = \"TESTKEY-open\"\n[x]\nother = '''multi\nline'''\n",
    ),
    (
        "run-closing-line-two-secrets",
        "x = = 1\nromm = {\n  token = \"TESTKEY-on\", password = \"TESTKEY-on\" }\nshow = 1\n",
    ),
    (
        "run-tables-side-by-side",
        "x = = 1\naddons = { settings = {\n  bar = { region = \"eu\" }, \"com.x\" = { api_key = \"TESTKEY-on\" },\n} }\n",
    ),
    ("run-after-table-over-lines", "x = = 1\nromm = {\n  sub = {\n    a = 1,\n  }, password = \"TESTKEY-on\",\n}\n"),
    ("credential-1", "x = = 1\n[desktop]\ntoken = \"TESTKEY\"\nshow = 1\n"),
    ("credential-2", "x = = 1\napiKey: \"TESTKEY\"\nclientSecret = 'TESTKEY'\na = 1\n"),
    ("credential-3", "x = = 1\nurl = \"http://h/?token=TESTKEY\"\na = 1\n"),
    ("credential-4", "x = = 1\n# password = \"TESTKEY\"\n# a password note\na = 1\n"),
    ("credential-5", "x = = 1\n[auth]\nuser = \"TESTKEY\"\nlist = [\n[1],\n]\nsteam = \"TESTKEY\"\n[next]\na = 1\n"),
    ("credential-6", "x = = 1\ncredentials = {\n  user = \"TESTKEY\",\n}\na = 1\n"),
    ("credential-7", "x = = 1\napi_token =\n\n\"TESTKEY\"\na = 1\n"),
    ("credential-8", "x = = 1\ntokens = [\n  \"TESTKEY\",\n]\na = 1\n"),
    ("credential-9", "x = = 1\npasswd = \"\"\"\nTESTKEY\n\"\"\"\na = 1\n"),
    ("credential-10", "x = = 1\nsecret = '''\nTESTKEY\n[next]\na = 1\n"),
    ("credential-11", "x = = 1\nromm = { token = \"TESTKEY\"\n[desktop]\na = 1\n"),
    ("credential-12", "x = = 1\nromm = { url = \"u\",\n  password = {\n[desktop]\n  v = \"TESTKEY\" }\na = 1\n"),
    ("credential-13", "x = = 1\nsecret = {\n[auth]\n}\nuser = \"TESTKEY\"\n[next]\na = 1\n"),
    ("credential-14", "x = = 1\ntoken = \"TESTKEY\n[desktop]\na = 1\n"),
    ("value-at-1", "x = = 1\nromm = {\n  note = \"\"\"abc\n\"\"\", password = \"\"\"\nTESTKEY\n\"\"\"\n}\n"),
    ("value-at-2", "x = = 1\nromm = {\n  note = '''abc\n''', password = '''\nTESTKEY\n'''\n}\n"),
    (
        "value-at-3",
        "x = = 1\nromm = {\n  tags = [\"\"\"a\n\"\"\", \"\"\"b\"\"\"], password = \"\"\"\nTESTKEY\"\"\"\n}\n",
    ),
    ("value-at-4", "x = = 1\naddons.settings.foo = {\n  note = \"\"\"a\n\"\"\", api_key = \"\"\"\nTESTKEY\"\"\"\n}\n"),
    ("value-at-5", "x = = 1\nromm = {\n  a = [\n    1,\n  ], password = [\n    \"TESTKEY\",\n  ],\n}\n"),
    ("value-at-6", "x = = 1\nromm = {\n  sub = {\n    a = 1 }, password = {\n    v = \"TESTKEY\" },\n}\n"),
    ("value-at-7", "x = = 1\n[romm]\n\"password\"\n= \"TESTKEY\"\nshow = 1\n"),
    ("value-at-8", "x = = 1\n[romm]\n'password'\n\"TESTKEY\"\nshow = 1\n"),
    ("value-at-9", "x = = 1\n[romm]\n\"password\" # c\n= \"TESTKEY\"\nshow = 1\n"),
    ("value-at-10", "x = = 1\n[romm]\nurl = \"u\", password\n= \"TESTKEY\"\nshow = 1\n"),
    ("value-at-11", "x = = 1\nromm = { url = \"u\", \"password\"\n= \"TESTKEY\" }\nshow = 1\n"),
    ("blank-name-1", "x = = 1\n[romm]\n\"password \" = \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-2", "x = = 1\n[romm]\n\" password\" = \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-3", "x = = 1\n[romm]\n\"password\t\" = \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-4", "x = = 1\n[romm]\n'password ': \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-5", "x = = 1\n[romm]\npass\u{200b}word = \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-6", "x = = 1\n[romm]\n\u{feff}pass\u{ad}word = \"TESTKEY\"\nshow = 1\n"),
    ("blank-name-addon", "x = = 1\n[addons.settings.foo]\n\"api_key \" = \"TESTKEY\"\nshow = 1\n"),
    ("r6-1-nl-quoted-name", "x = = 1\n[romm]\n\"password\"\n= \"TESTKEY-b1\"\n"),
    ("r6-1-nl-name-after-comma", "x = = 1\n[romm]\nurl = \"u\", password\n= \"TESTKEY-b2\"\n"),
    ("r6-1-nl-quoted-in-inline", "x = = 1\nromm = { url = \"u\", \"password\"\n= \"TESTKEY-b3\" }\n"),
    ("r6-1-nl-quoted-blank-slip", "x = = 1\n[romm]\n'password'\n\"TESTKEY-b4\"\n"),
    ("r6-1-nl-quoted-comment", "x = = 1\n[romm]\n\"password\" # c\n= \"TESTKEY-b5\"\n"),
    ("r6-1-nl-bare-only", "x = = 1\n[romm]\npassword\n= \"TESTKEY-b6\"\n"),
    (
        "r6-1-close-array-open-array",
        "x = = 1\nromm = {\n  a = [\n    1,\n  ], password = [\n    \"TESTKEY-c1\",\n  ],\n}\n",
    ),
    (
        "r6-1-close-table-open-table",
        "x = = 1\nromm = {\n  sub = {\n    a = 1 }, password = {\n    v = \"TESTKEY-c2\" },\n}\n",
    ),
    (
        "r6-1-ml-close-then-ml-secret",
        "x = = 1\nromm = {\n  note = \"\"\"abc\n\"\"\", password = \"\"\"\nTESTKEY-m1\n\"\"\"\n}\n",
    ),
    ("r6-1-mll-close-then-mll-secret", "x = = 1\nromm = {\n  note = '''abc\n''', password = '''\nTESTKEY-m2\n'''\n}\n"),
    (
        "r6-1-ml-close-then-ml-metadata",
        "x = = 1\nmetadata = {\n  note = \"\"\"a\n\"\"\", steamgriddb_key = \"\"\"\nTESTKEY-m3\"\"\"\n}\n",
    ),
    (
        "r6-1-ml-array-close-then-ml-secret",
        "x = = 1\nromm = {\n  tags = [\"\"\"a\n\"\"\", \"\"\"b\"\"\"], password = \"\"\"\nTESTKEY-m4\"\"\"\n}\n",
    ),
    (
        "r6-1-ml-close-then-ml-addon",
        "x = = 1\naddons.settings.foo = {\n  note = \"\"\"a\n\"\"\", api_key = \"\"\"\nTESTKEY-m5\"\"\"\n}\n",
    ),
    ("r6-1-aot-metadata", "[desktop]\nui_scale = 1.0\n[[metadata]]\nsteamgriddb_key = \"TESTKEY-v10\"\n"),
    ("r6-1-aot-achievements-crlf", "[[achievements]]\r\nsteam_web_api_key = \"TESTKEY-v11\"\r\n"),
    ("r6-1-aot-addon", "[[addons.settings.foo]]\napi_key = \"TESTKEY-v12\"\n"),
    ("r6-1-aot-romm-broken", "x = = 1\n[[romm]]\npassword = \"TESTKEY-v13\"\n"),
    // A secret's name as a table's name, or a key's with its value on the next line.
    ("name-as-table", "x = = 1\n[\"romm-password\"]\nv = \"TESTKEY-nt\"\n"),
    ("addon-name-as-dotted-table", "x = = 1\n[a.\"addon/foo/api_key\"]\nv = \"TESTKEY-ndt\"\n"),
    ("name-as-array-of-tables", "x = = 1\n[[\"romm-token\"]]\nv = \"TESTKEY-nat\"\n"),
    ("literal-name-as-table-comment", "x = = 1\n['steam-web-api-key'] # c\nv = \"TESTKEY-nlc\"\n"),
    (
        "names-as-table-after-a-list",
        "keys_cleared = [\"romm-token\"]\nx = = 1\n[\"romm-token\", \"romm-password\"]\nv = \"TESTKEY-nal\"\n",
    ),
    ("name-then-value-on-next-line", "x = = 1\n\"romm-password\"\n= \"TESTKEY-nnl\"\n"),
];

/// `text` with each `^` made a backslash, for escapes in config text (`"p^u0069n"`).
fn esc(text: &str) -> String {
    text.replace('^', "\\")
}

/// An add-ons folder in `dir` with an add-on for each (id, secret setting).
fn addons_with_keys(dir: &Path, keys: &[(&str, &str)]) -> PathBuf {
    let addons = dir.join("addons");
    for (id, key) in keys {
        write_addon(&addons, id, key);
    }
    addons
}

/// Load config.toml `text` in `dir` as a start does (the add-ons in `addons` known), and check
/// that nothing of the key `value` it holds is kept: no key in the settings (Lodestar's own or
/// an add-on setting), no copy of the file, nothing in config.toml once it is saved again or in
/// any other file in the folder, nothing in the log. Settings is told no copy was kept.
/// `value` holds [`NEVER_LOGGED`], so any log line with it is caught.
fn assert_nothing_kept(dir: &Path, addons: Option<&Path>, text: &str, value: &str) {
    for f in std::fs::read_dir(dir).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let path = dir.join("config.toml");
    std::fs::write(&path, text).unwrap();
    let seen = secrets_log().lock().len();
    let c = Config::load_with(&path, addons);
    assert!(in_config(&c).is_empty() && c.secrets_in_file.values().is_empty(), "a key was taken from:\n{text}");
    let settings = c.addons.settings.values().flat_map(|m| m.values());
    assert!(settings.into_iter().all(|v| !v.contains(value)), "an add-on setting holds it:\n{text}");
    assert!(c.keys_lost.no_copy, "not said:\n{text}");
    assert!(!dir.join("config.toml.bak").exists(), "a copy was kept of:\n{text}");
    c.save(&path).unwrap();
    for f in std::fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        let kept = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
        assert!(!kept.contains(value), "{} holds it, from:\n{text}\n---\n{kept}", f.display());
    }
    let lines = secrets_log().lock();
    assert!(lines[seen..].iter().all(|l| !l.contains(value)), "logged, from:\n{text}");
}

/// The keys' values in [`BROKEN_SHAPES`] are written TESTKEY; in a test they become a value no
/// word of which is named like a credential, so only the names around it count.
fn planted(shape: &str, value: &str) -> String {
    shape.replace("TESTKEY", value)
}

/// Nothing of the key in any of them is kept.
#[test]
fn no_broken_shape_keeps_a_key() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), &[("com.x", "api_key"), ("foo", "api_key")]);
    for (label, shape) in BROKEN_SHAPES {
        let value = format!("{NEVER_LOGGED}-{label}");
        let text = planted(shape, &value);
        assert!(!Config::parse_lenient(&text).1.is_empty(), "{label} can be read");
        assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
    }
}

/// What counts as mentioning a key: a secret's own setting name as a word, however it is
/// written, and a credential word anywhere; Lodestar's own lists of key names don't.
#[test]
fn what_mentions_a_key() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/bar/pin".to_string()]).collect();
    let named = |text: &str| {
        let m = mentions(&esc(text), &names);
        assert!(m.any || m.names.is_empty(), "{text}");
        (m.any, m.names.into_iter().collect::<Vec<_>>())
    };
    let one = |n: &str| (true, vec![n.to_string()]);
    let none: (bool, Vec<String>) = (false, vec![]);
    let only_words: (bool, Vec<String>) = (true, vec![]);
    for (text, want) in [
        ("[romm]\npassword = 1", one("romm-password")),
        ("romm.Password: 1", one("romm-password")),
        ("\"password \" = 1", one("romm-password")),
        ("'pass^u0077ord'", one("romm-password")),
        ("\"pass^U00000077ord\" = 1", one("romm-password")),
        ("pass\u{200b}word = 1", one("romm-password")),
        ("\u{feff}pass\u{ad}word", one("romm-password")),
        ("[romm]\n\"password\"\n= 1", one("romm-password")),
        ("igdb_client_id = 1", one("igdb-client-id")),
        ("x = { pin = 1 }", one("addon/bar/pin")),
        // Control characters, NUL bytes and bytes that aren't text, inside a name or between two.
        ("pass\0word = 1", one("romm-password")),
        ("pass^u0000word = 1", one("romm-password")),
        ("pass\u{1}word = 1", one("romm-password")),
        ("pass\u{fffd}word = 1", one("romm-password")),
        ("pass^u200Bword = 1", one("romm-password")),
        ("x\u{200b}pin = 1", one("addon/bar/pin")),
        ("x\0pin = 1", one("addon/bar/pin")),
        // A word with a credential word in it, but not a secret's setting name.
        ("ra_username = \"player\"", none.clone()),
        ("[auth]\nuser = 1", only_words.clone()),
        ("apiKey = 1", only_words.clone()),
        ("last = \"The Secret of Monkey Island\"", only_words.clone()),
        ("spin = 1\npinned = 2", none.clone()),
        // Names only.
        ("keys_in_keyring = [\"romm-password\", \"steam-web-api-key\", \"addon/com.x/api_key\"]", none.clone()),
        ("keys_cleared = ['igdb-client-secret']\n[keys_lost]\nno_copy = true\nnames = [\"romm-token\"]", none.clone()),
        ("[desktop]\nui_scale = 1.25\nlast = \"Doom\"", none.clone()),
        ("keys_cleared = [ \"romm-password\" ,\n'addon/foo/api_key'\n]", none.clone()),
        ("keys_lost.names = [\"romm-token\"]", none.clone()),
        ("keys_in_keyring = [\"romm-token\"]\n[keys_lost]\nnames = [\n    \"romm-password\",\n]", none.clone()),
        // Named like them, but written another way: it may hold a key.
        ("romm-password = 1", only_words.clone()),
        ("\"romm-password\" = 1", only_words.clone()),
        ("\"addon/bar/pin\" = 1", one("addon/bar/pin")),
        ("addon/x.password = 1", one("romm-password")),
        ("KEYS_LOST = 1", only_words.clone()),
        ("keys_lost = 1", only_words.clone()),
        ("[[keys_lost]]\nv = 1", only_words.clone()),
        ("keys_cleared = \"x\"", only_words.clone()),
        ("\"keys_in_keyring\" = []", only_words.clone()),
        ("x = [\"ROMM-PASSWORD\"]", only_words.clone()),
        // A secret's name as a table's name, or a key's on a line of its own, may name a key.
        ("[\"romm-password\"]\nv = 1", only_words.clone()),
        ("[a.\"addon/foo/api_key\"]\nv = 1", only_words.clone()),
        ("[[\"romm-token\"]]\nv = 1", only_words.clone()),
        ("['steam-web-api-key'] # c\nv = 1", only_words.clone()),
        ("[ \"romm-password\" ]\nv = 1", only_words.clone()),
        ("[\"romm-token\", \"romm-password\"]\nv = 1", only_words.clone()),
        ("\"romm-password\"\n= 1", only_words.clone()),
        ("x = { \"romm-password\"\n= 1 }", only_words.clone()),
        ("x = [1, \"romm-password\"]", only_words.clone()),
        ("x = [[\"romm-password\"]]", only_words.clone()),
        // In one of those lists, on one line or many.
        ("keys_in_keyring = [\"romm-token\", 'romm-password']", none.clone()),
        ("keys_cleared = [\n    \"romm-token\",\n    \"addon/bar/pin\",\n]", none.clone()),
        // Only those lists, and each only at its own place: outside any table, or `names` under
        // `[keys_lost]`, at the start of a line.
        ("x = [\"romm-token\", 'romm-password']", only_words.clone()),
        ("x = [\n    \"romm-token\",\n    \"addon/bar/pin\",\n]", (true, vec!["addon/bar/pin".to_string()])),
        ("[x.y]\nkeys_cleared = [\"romm-password\"]", only_words.clone()),
        ("[keys_lost]\nkeys_lost.names = [\"romm-token\"]", only_words.clone()),
        ("[keys_lost]\nkeys_in_keyring = [\"romm-token\"]", only_words.clone()),
        ("[desktop]\nnames = [\"romm-token\"]", only_words.clone()),
        ("[[keys_lost]]\nnames = [\"romm-token\"]", only_words.clone()),
        ("[keys_lost] # c\nnames = [\"romm-token\"]", only_words.clone()),
        ("x = 1 keys_in_keyring = [\"romm-token\"]", only_words.clone()),
        ("names = [\"romm-token\"]", only_words.clone()),
        // An item that isn't a secret's name ends the names before it: what follows counts.
        ("keys_in_keyring = [\"v\", \"romm-password\"]", only_words.clone()),
    ] {
        assert_eq!(named(text), want, "{text}");
    }
    // An add-on's secret setting named like one of those lists.
    let names = ["addon/foo/keys_cleared".to_string()];
    assert_eq!(mentions("x = = 1\n[addons.settings.foo]\nkeys_cleared = \"x\"", &names).names, names.into());
}

/// A list of key names Lodestar keeps, written somewhere other than its own place (under another
/// table, or in `[keys_lost]` when it belongs outside), with a value as an item: it counts, so a
/// broken config.toml with it keeps no copy. The same config with the lists only at their
/// places mentions no key.
#[test]
fn a_list_of_key_names_away_from_its_place_mentions_a_key() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let own = Config {
        keys_in_keyring: ["romm-password", "steam-web-api-key"].map(String::from).into(),
        keys_cleared: ["igdb-client-secret".to_string()].into(),
        keys_dismissed: ["steam-web-api-key".to_string()].into(),
        keys_lost: KeysLost { no_copy: true, names: ["romm-token".to_string()].into(), ..Default::default() },
        ..Config::default()
    };
    let own = toml::to_string_pretty(&own).unwrap();
    assert_eq!(mentions(&format!("x = = 1\n{own}"), &names), Mentions::default(), "{own}");
    let mut r = Rng(0x6e32_6c69_7374_7321);
    for _ in 0..1000 {
        let list = r.pick(&["keys_in_keyring", "keys_cleared", "keys_dismissed", "keys_lost.names"]);
        let table = r.pick(&["[x.y]", "[keys_lost]", "[desktop]", "[[keys_lost]]", "[\"keys_lost\"]"]);
        let items = r.pick(&["\"v\"", "\"romm-token\", \"v\"", "\n    \"v\",\n"]);
        let at = r.below(2);
        let moved = format!("{table}\n{list} = [{items}]\n");
        let text = match at {
            0 => format!("x = = 1\n{own}{moved}"),
            _ => format!("x = = 1\n{moved}{own}"),
        };
        assert!(mentions(&text, &names).any, "{text}");
    }
}

/// An add-on's secret setting that its manifest names in capitals (`PIN`) counts in any case:
/// a broken config.toml naming it keeps no copy, and Settings asks for it by its own name.
#[test]
fn an_addons_key_named_in_capitals_counts_in_any_case() {
    let names = ["addon/caps/PIN".to_string()];
    for text in ["x = = 1\npin = 1", "PIN = 1", "[addons.settings.caps]\nPin = 1"] {
        assert_eq!(mentions(text, &names), Mentions { names: names.clone().into(), any: true }, "{text}");
    }
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), &[("caps", "PIN")]);
    let value = format!("{NEVER_LOGGED}-caps");
    let text = format!("ui_scale = = 2\n[addons.settings.caps]\npin = \"{value}\"\n");
    assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
    let c = Config::load_with(&config_dir.join("config.toml"), Some(&addons));
    assert_eq!(c.keys_lost.names, names.into());
}

/// config.toml as Lodestar writes it, with every list of key names it keeps, mentions no key:
/// when a broken line makes it a file that can't be read, its copy is kept.
#[test]
fn the_lists_of_key_names_lodestar_writes_mention_no_key() {
    let c = Config {
        keys_in_keyring: ["romm-password", "addon/com.x/api_key", "steam-web-api-key"].map(String::from).into(),
        keys_cleared: ["igdb-client-secret".to_string()].into(),
        keys_lost: KeysLost {
            no_copy: true,
            stale_option: true,
            old_copy_removed: true,
            names: ["romm-token", "addon/bar/pin"].map(String::from).into(),
        },
        ..Config::default()
    };
    let text = format!("x = = 1\n{}", toml::to_string_pretty(&c).unwrap());
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/bar/pin".to_string()]).collect();
    assert_eq!(mentions(&text, &names), Mentions::default(), "{text}");
    // Nor what it says of the keyring: the one used last, and the choice of the keys file.
    for program in ["kwalletd6", "gnome-keyring-daemon", "keepassxc"] {
        let name = service::provider_for(program).unwrap();
        let c = Config { wallet_program: provider_word(name).map(String::from), private_file_only: true, ..c.clone() };
        assert_eq!(c.wallet_program.as_deref().and_then(provider_named), Some(name));
        let text = format!("x = = 1\n{}", toml::to_string_pretty(&c).unwrap());
        assert_eq!(mentions(&text, &names), Mentions::default(), "{text}");
    }
}

/// `text` as a file saved in UTF-16 or UTF-32 (little or big endian, with or without a byte
/// order mark), as some editors offer.
fn encoded(text: &str, encoding: &str) -> Vec<u8> {
    let units16 = || text.encode_utf16();
    let units32 = || text.chars().map(u32::from);
    match encoding {
        "utf-16le-bom" => [0xff, 0xfe].into_iter().chain(units16().flat_map(u16::to_le_bytes)).collect(),
        "utf-16be-bom" => [0xfe, 0xff].into_iter().chain(units16().flat_map(u16::to_be_bytes)).collect(),
        "utf-16le" => units16().flat_map(u16::to_le_bytes).collect(),
        "utf-16be" => units16().flat_map(u16::to_be_bytes).collect(),
        "utf-32le-bom" => [0xff, 0xfe, 0, 0].into_iter().chain(units32().flat_map(u32::to_le_bytes)).collect(),
        "utf-32be" => units32().flat_map(u32::to_be_bytes).collect(),
        _ => unreachable!("{encoding}"),
    }
}

const ENCODINGS: &[&str] = &["utf-16le-bom", "utf-16be-bom", "utf-16le", "utf-16be", "utf-32le-bom", "utf-32be"];

/// A config.toml saved as UTF-16 or UTF-32 reads as its letters with NUL bytes between them: it
/// isn't valid TOML, and its keys are still found by their names, so no copy is kept and Settings
/// names them. Nothing of the value is left in any file, in any of those encodings.
#[test]
fn a_config_saved_as_utf16_or_utf32_leaves_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let value = format!("{NEVER_LOGGED}-wide");
    let shapes = [
        (format!("[romm]\npassword = \"{value}\"\n"), "romm-password"),
        (format!("x = = 1\r\n[romm]\r\npassword = \"{value}\"\r\n"), "romm-password"),
        (format!("[achievements]\nsteam_web_api_key = \"{value}\"\n"), "steam-web-api-key"),
        (format!("[metadata]\nigdb_client_id = \"{value}\"\n"), "igdb-client-id"),
    ];
    let held = |bytes: &[u8]| {
        ENCODINGS
            .iter()
            .map(|e| encoded(&value, e))
            .chain([value.clone().into_bytes()])
            .any(|v| bytes.windows(v.len()).any(|w| w == v))
    };
    for (text, name) in &shapes {
        for encoding in ENCODINGS {
            let bytes = encoded(text, encoding);
            std::fs::write(&path, &bytes).unwrap();
            let c = Config::load_file(&path);
            assert!(in_config(&c).is_empty(), "{encoding}: {text}");
            assert!(!dir.path().join("config.toml.bak").exists(), "{encoding}: {text}");
            assert_eq!(
                c.keys_lost,
                KeysLost { no_copy: true, names: [name.to_string()].into(), ..Default::default() },
                "{encoding}: {text}"
            );
            c.save(&path).unwrap();
            for f in std::fs::read_dir(dir.path()).unwrap() {
                let f = f.unwrap().path();
                assert!(!held(&std::fs::read(&f).unwrap()), "{} holds it: {encoding}: {text}", f.display());
            }
        }
    }
}

/// A config.toml.bak that is valid TOML (an older Lodestar's copy) loses its keys, written out
/// again; one without keys, or that isn't valid TOML, is left as it is.
#[test]
fn a_valid_copy_loses_only_its_keys() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/foo/api_key".into()]).collect();
    let text = "# mine\n[romm]\nurl = \"u\" # home\npassword = \"TESTKEY\"\n[desktop]\ntoken = \"keep\"\n";
    assert_eq!(without_keys(text, &names).unwrap(), "[desktop]\ntoken = \"keep\"\n\n[romm]\nurl = \"u\"\n");
    let text = "romm = { url = \"u\", password = \"TESTKEY\" }\n";
    assert_eq!(without_keys(text, &names).unwrap(), "[romm]\nurl = \"u\"\n");
    // Every table of an array of tables.
    for text in [
        "[[romm]]\nurl = \"u\"\npassword = \"TESTKEY\"\n[[romm]]\npassword = \"TESTKEY\"\n",
        "[[addons.settings.foo]]\napi_key = \"TESTKEY\"\nregion = 1\n",
    ] {
        let kept = without_keys(text, &names).unwrap();
        assert!(!kept.contains("TESTKEY") && toml::from_str::<toml::Table>(&kept).is_ok(), "{kept}");
    }
    assert_eq!(without_keys("[romm]\nurl = \"u\"\n", &names), None);
    assert_eq!(without_keys("x = = 1\npassword = \"TESTKEY\"\n", &names), None);
}

/// An older Lodestar's copy of a config.toml that wasn't valid TOML can't be read for its keys:
/// when it mentions any, it is removed at start (also one saved as UTF-16, and one that is a
/// link to a file of the user's own, with that file), and Settings asks for the keys it named,
/// also after a restart. The log names them, never a value.
#[test]
fn an_old_copy_that_is_not_valid_toml_and_mentions_keys_is_removed() {
    secrets_log();
    let value = format!("{NEVER_LOGGED}-old-copy");
    let old = format!("x = = 1\n[romm]\npassword = \"{value}\"\n[metadata]\nsteamgriddb_key = \"{value}\"\n");
    let wide = encoded(&old, "utf-16le-bom");
    for (label, bytes, link) in
        [("plain", old.as_bytes().to_vec(), false), ("utf-16", wide, false), ("link", old.as_bytes().to_vec(), true)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let start = || {
            let mut st = crate::app::AppState::for_test(tmp.path());
            st.config = Config::load(&st.paths);
            st.start_secrets(None, false);
            assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
            st
        };
        let file = crate::app::AppState::for_test(tmp.path()).paths.config_file();
        let bak = file.with_extension("toml.bak");
        crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
        let dotfiles = tmp.path().join("dotfiles");
        if link {
            crate::test_support::write_file(&dotfiles.join("config.toml.bak"), &bytes);
            std::os::unix::fs::symlink(dotfiles.join("config.toml.bak"), &bak).unwrap();
        } else {
            std::fs::write(&bak, &bytes).unwrap();
            std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let st = start();
        assert!(std::fs::symlink_metadata(&bak).is_err(), "{label}");
        assert!(!dotfiles.join("config.toml.bak").exists(), "{label}");
        let names: BTreeSet<String> = ["romm-password", "steamgriddb-key"].map(String::from).into();
        assert_eq!(st.config.keys_lost, KeysLost { old_copy_removed: true, names, ..Default::default() }, "{label}");
        let said = "An old copy of your settings mentioned keys, so Lodestar removed it. Type these again: your RomM \
                    password (Settings, Libraries, RomM) and your SteamGridDB API key (Settings, Metadata)";
        assert_eq!(st.keys_lost_text().as_deref(), Some(said), "{label}");
        drop(st);
        // Kept in config.toml: asked for again at the next start.
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("[keys_lost]") && saved.contains("ra_username") && !saved.contains(&value), "{saved}");
        assert_eq!(start().keys_lost_text().as_deref(), Some(said), "{label}");
        let lines = secrets_log().lock().clone();
        assert!(
            lines.iter().any(|l| l.starts_with(&format!("{}: ", bak.display()))
                && l.ends_with(
                    said.replace("your RomM password (Settings, Libraries, RomM)", "romm-password")
                        .replace("your SteamGridDB API key (Settings, Metadata)", "steamgriddb-key")
                        .as_str()
                )),
            "{lines:?}"
        );
        assert!(lines.iter().all(|l| !l.contains(&value)), "{lines:?}");
    }
}

/// A config.toml that can't be read and an old copy of one, both mentioning keys: Settings says
/// what happened to each, and asks for the keys either named.
#[test]
fn a_config_and_an_old_copy_that_cant_be_read_are_both_said() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    crate::test_support::write_file(&file, "x = = 1\n[romm]\npassword = \"lost\"\n");
    crate::test_support::write_file(&bak, "x = = 1\n[metadata]\nsteamgriddb_key = \"lost\"\n");
    st.config = Config::load(&st.paths);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    assert!(!bak.exists());
    let names: BTreeSet<String> = ["romm-password", "steamgriddb-key"].map(String::from).into();
    assert_eq!(st.config.keys_lost, KeysLost { no_copy: true, old_copy_removed: true, names, ..Default::default() });
    let said = "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it. An \
                old copy of your settings mentioned keys, so Lodestar removed it. Type these again: your RomM \
                password (Settings, Libraries, RomM) and your SteamGridDB API key (Settings, Metadata)";
    assert_eq!(st.keys_lost_text().as_deref(), Some(said));
}

/// An older Lodestar's copy of a config.toml that wasn't valid TOML and mentions no key stays as
/// it is, private.
#[test]
fn an_old_copy_that_is_not_valid_toml_without_keys_is_made_private() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let file = st.paths.config_file();
    let bak = file.with_extension("toml.bak");
    crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
    let old = "x = = 1\nkeys_in_keyring = [\"romm-password\"]\n[desktop]\nlast = \"Doom\"\n";
    crate::test_support::write_file(&bak, old);
    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
    st.config = Config::load(&st.paths);
    st.start_secrets(None, false);
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), old);
    assert_eq!(mode(&bak), 0o600);
    assert!(st.config.keys_lost.is_empty());
}

/// An older Lodestar's copy that is valid TOML and keeps a key where Lodestar reads none (a
/// misspelt or capitalised section, an add-on that is gone or a misspelt add-on id, a name of
/// its own, a game option's table): once the keys at their places are out, what is left still
/// mentions a key, so the copy is removed at start and Settings names the keys it named. A copy
/// with keys only at their places, or none, is kept (private) without them.
#[test]
fn an_old_copy_that_is_valid_toml_and_mentions_a_key_elsewhere_is_removed() {
    secrets_log();
    let stale = "[game_options]\ngs_sharpness = \"x\"\n";
    // The old copy (`@` for the key), and the keys Settings asks for; None: the copy is kept.
    let cases: &[(&str, Option<&[&str]>)] = &[
        ("[desktop]\nui_scale = \"big\"\n[achievement]\nsteam_web_api_key = \"@\"\n", Some(&["steam-web-api-key"])),
        ("[[romm]]\nurl = \"u\"\npassword = \"@\"\n[Romm]\npassword = \"@\"\n", Some(&["romm-password"])),
        ("[addons.settings.gone]\napi_key = \"@\"\nregion = \"eu\"\n", Some(&[])),
        ("[romm]\nurl = \"u\"\napi_password = \"@\"\n", Some(&[])),
        (&format!("{stale}[achievement]\nsteam_web_api_key = \"@\"\n"), Some(&["steam-web-api-key"])),
        ("[romm]\nurl = \"u\"\npassword = \"@\"\n", None),
        ("token = \"@\"\n[desktop]\nui_scale = 1.0\n", Some(&["romm-token"])),
        ("[addons.settings.barr]\npin = \"@\"\n", Some(&["addon/bar/pin"])),
        ("[desktop]\nui_scale = \"big\"\n", None),
        ("[game_options_by_source.steam]\nkey = \"@\"\n", Some(&[])),
    ];
    for (n, (old, names)) in cases.iter().enumerate() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = crate::app::AppState::for_test(tmp.path());
        install_addon(&mut st, "bar", "pin");
        let file = st.paths.config_file();
        let bak = file.with_extension("toml.bak");
        let value = format!("{NEVER_LOGGED}-valid-old{n}");
        let old = old.replace('@', &value);
        assert!(toml::from_str::<toml::Table>(&old).is_ok(), "{old}");
        crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
        crate::test_support::write_file(&bak, &old);
        std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
        let seen = secrets_log().lock().len();
        st.config = Config::load(&st.paths);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready), "{old}");
        match names {
            None => {
                let kept = std::fs::read_to_string(&bak).unwrap();
                assert!(!kept.contains(&value) && mode(&bak) == 0o600, "{old}\n---\n{kept}");
                assert!(st.config.keys_lost.is_empty(), "{old}");
            }
            Some(names) => {
                assert!(std::fs::symlink_metadata(&bak).is_err(), "kept:\n{old}");
                let names = names.iter().map(|n| n.to_string()).collect();
                assert_eq!(
                    st.config.keys_lost,
                    KeysLost { old_copy_removed: true, names, ..Default::default() },
                    "{old}"
                );
                let line = st.keys_lost_text().unwrap_or_default();
                assert!(
                    line.starts_with("An old copy of your settings mentioned keys, so Lodestar removed it"),
                    "{line}"
                );
            }
        }
        let lines = secrets_log().lock();
        assert!(lines[seen..].iter().all(|l| !l.contains(&value)), "logged, from:\n{old}");
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(!saved.contains(&value), "{saved}");
    }
}

/// Random older copies that are valid TOML (an older Lodestar kept one for a game option it
/// couldn't read), with keys at their places and, half the time, one elsewhere: no copy left
/// holds a key, and one is kept exactly when there was none elsewhere.
#[test]
fn no_old_copy_that_is_valid_toml_keeps_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let bak = dir.path().join("config.toml.bak");
    let names: Vec<String> = KNOWN
        .iter()
        .map(|k| k.name.to_string())
        .chain(PLANTED_ADDONS.iter().map(|(id, key)| addon_name(id, key)))
        .collect();
    let mut r = Rng(0x01dc_0b1e_5a1d_00d0);
    let (mut kept, mut removed) = (0, 0);
    for n in 0..2000 {
        let value = format!("{NEVER_LOGGED}-oldvalid{n}");
        let elsewhere = r.below(2) == 0;
        let text = stale_option_config(&mut r, &value, elsewhere);
        std::fs::write(&bak, &text).unwrap();
        let said = crate::secrets_app::scrub_backup(&config, &names);
        match std::fs::read_to_string(&bak) {
            Ok(copy) => {
                kept += 1;
                assert!(!elsewhere && said.is_none(), "kept:\n{text}\n---\n{copy}");
                assert!(!copy.contains(&value), "{text}\n---\n{copy}");
            }
            Err(_) => {
                removed += 1;
                assert!(elsewhere && said.is_some_and(|s| s.any), "{text}");
            }
        }
    }
    assert!(kept > 500 && removed > 500, "{kept} kept, {removed} removed");
}

/// A copy that is a link to a file Lodestar can't save to, valid TOML with a key only where
/// Lodestar reads none: Settings says the key stays in that file.
#[test]
fn a_linked_old_copy_with_a_key_elsewhere_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    let dots = tmp.path().join("dotfiles");
    let target = dots.join("config.toml.bak");
    crate::test_support::write_file(&target, "[achievement]\nsteam_web_api_key = \"TESTKEY\"\n");
    let file = st.paths.config_file();
    crate::test_support::write_file(&file, "[achievements]\nra_username = \"player\"\n");
    std::os::unix::fs::symlink(&target, file.with_extension("toml.bak")).unwrap();
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o500)).unwrap();
    st.config = Config::load_file(&file);
    st.start_secrets(None, false);
    let ready = st.poll_until(Duration::from_secs(20), |st| st.secrets.ready);
    std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(ready);
    let line = st.keys_place_text().0;
    let said = format!("Your config.toml.bak is a link to {}, which Lodestar can't save to", target.display());
    assert!(line.contains(&said) && !line.contains("TESTKEY"), "{line}");
}

/// The keys a config.toml that couldn't be read named are asked for in Settings (never a
/// value), each until it is typed again. An add-on's key counts by its own name, also one not
/// named like a credential.
#[test]
fn keys_a_config_that_cant_be_read_named_are_asked_for_in_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    install_addon(&mut st, "foo", "api_key");
    install_addon(&mut st, "bar", "pin");
    let file = st.paths.config_file();
    crate::test_support::write_file(
        &file,
        "ui_scale = = 2\n[romm]\npassword: \"lost\"\n[addons.settings.foo]\napi_key = \"lost\n\
         [addons.settings.bar]\npin \"lost\"\n",
    );
    st.config = Config::load(&st.paths);
    st.start_secrets(None, false);
    assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
    assert!(!file.with_extension("toml.bak").exists());
    let lost = |st: &crate::app::AppState| {
        let (text, _) = st.keys_place_text();
        assert!(!text.contains("\"lost"), "{text}");
        text.split_once(". ").map(|(_, said)| said.to_string())
    };
    let said = "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it";
    assert_eq!(
        lost(&st),
        Some(format!(
            "{said}. Type these again: the bar add-on's pin (Add-ons window), the foo add-on's api_key \
             (Add-ons window) and your RomM password (Settings, Libraries, RomM)"
        ))
    );
    st.config.romm.password = Some("typed".into());
    st.config.addons.secrets.entry("bar".into()).or_default().insert("pin".into(), "typed".into());
    assert_eq!(lost(&st), Some(format!("{said}. Type it again: the foo add-on's api_key (Add-ons window)")));
    st.config.addons.secrets.entry("foo".into()).or_default().insert("api_key".into(), "typed".into());
    assert_eq!(lost(&st), None);
}

/// Settings says so at every start, not only the first (which may write config.toml again,
/// valid), until each key is typed again or the user dismisses it. config.toml keeps the names,
/// never a value. A file that mentioned keys but named none of Lodestar's is said until
/// dismissed.
#[test]
fn keys_a_config_that_cant_be_read_named_are_asked_for_until_typed_or_dismissed() {
    let tmp = tempfile::tempdir().unwrap();
    let start = || {
        let mut st = crate::app::AppState::for_test(tmp.path());
        st.config = Config::load(&st.paths);
        st.start_secrets(None, false);
        assert!(st.poll_until(Duration::from_secs(20), |st| st.secrets.ready));
        st
    };
    let lost = |st: &crate::app::AppState| st.keys_lost_text();
    let file = crate::app::AppState::for_test(tmp.path()).paths.config_file();
    let value = format!("{NEVER_LOGGED}-restart");
    crate::test_support::write_file(
        &file,
        format!("ui_scale = = 2\n[romm]\npassword = \"{value}\"\n[metadata]\nsteamgriddb_key = \"{value}\"\n"),
    );
    let said = "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it";
    let both = format!(
        "{said}. Type these again: your RomM password (Settings, Libraries, RomM) and your SteamGridDB API key \
         (Settings, Metadata)"
    );
    let mut st = start();
    assert_eq!(lost(&st), Some(both.clone()));
    st.save_config();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("[keys_lost]") && !saved.contains(&value), "{saved}");
    drop(st);
    // config.toml is valid now: the next start still asks.
    let mut st = start();
    assert_eq!(lost(&st), Some(both));
    // Typed and saved: asked no more, and its name leaves config.toml.
    st.config.romm.password = Some("typed".into());
    st.save_config();
    let one = format!("{said}. Type it again: your SteamGridDB API key (Settings, Metadata)");
    assert_eq!(lost(&st), Some(one.clone()));
    drop(st);
    let mut st = start();
    assert_eq!(st.config.keys_lost.names, ["steamgriddb-key".to_string()].into());
    assert_eq!(lost(&st), Some(one));
    // Dismissed: gone, also at the next start.
    st.dismiss_lost_keys();
    assert_eq!(lost(&st), None);
    drop(st);
    let st = start();
    assert_eq!(lost(&st), None);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("keys_lost"));
    drop(st);
    // Only a word like a credential: said, with nothing to type, until dismissed.
    crate::test_support::write_file(&file, "ui_scale = = 2\n[auth]\nuser = \"me\"\n");
    let mut st = start();
    assert_eq!(lost(&st).as_deref(), Some(said));
    st.save_config();
    drop(st);
    let mut st = start();
    assert_eq!(lost(&st).as_deref(), Some(said));
    st.dismiss_lost_keys();
    drop(st);
    assert_eq!(lost(&start()), None);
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
const PLANTED_AT: &[(&str, &[&str])] = &[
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
    let (table, keys) = r.pick(PLANTED_AT);
    let key = r.pick(keys);
    let key = match r.below(6) {
        0 => format!("\"{key}\""),
        1 => format!("'{key}'"),
        // An escape for its first letter.
        2 => format!("\"^u{:04x}{}\"", key.as_bytes()[0], &key[1..]),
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
        "last = \"Doom\"",
        "tags = [\n  \"a\",\n  [1],\n]",
        "note = \"\"\"\nline\n\"\"\"",
        "[game_options.\"Quake\"]\nlaunch = \"x\"",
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
    let mut text = esc(&if end == "\n" { text } else { text.replace('\n', end) });
    if toml::from_str::<toml::Table>(&text).is_ok() {
        text.push_str("x = = 1\n");
    }
    text
}

/// Random broken config.toml files with a secret planted in random shapes: nothing of it is
/// kept anywhere.
#[test]
fn no_broken_config_ever_keeps_a_key() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), PLANTED_ADDONS);
    let mut r = Rng(0x5eed_1e55_0fc0_ffee);
    for n in 0..3000 {
        let value = format!("{NEVER_LOGGED}-fuzz{n}");
        let text = broken_config(&mut r, &value);
        assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
    }
}

/// The random source of the second generator (a different xorshift, so it doesn't walk the
/// same cases).
struct XorShift(u64);

impl XorShift {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// The second generator (from a check of the keys' move, as it was written there): secrets in
/// arrays of inline tables, names on a line of their own or after other settings with the value
/// lines below, escapes in any letter, values that close and open again, junk lines.
fn checkers_config(r: &mut XorShift, v: &str) -> String {
    let tables =
        ["romm", "metadata", "achievements", "addons.settings.foo", "addons.settings.\"com.x\"", "desktop", "auth"];
    let keys: &[&str] = &[
        "password",
        "token",
        "username",
        "steamgriddb_key",
        "igdb_client_id",
        "igdb_client_secret",
        "thegamesdb_key",
        "steam_web_api_key",
        "ra_api_key",
        "api_key",
        "secretKey",
        "accessToken",
        "passwd",
        "client_secret",
        "Credentials",
    ];
    let t = r.pick(&tables);
    let k = r.pick(keys);
    let k: String = match r.below(5) {
        0 => {
            let i = r.below(k.len());
            format!("\"{}\\u{:04x}{}\"", &k[..i], k.as_bytes()[i], &k[i + 1..])
        }
        1 => format!("\"{k}\""),
        2 => format!("'{k}'"),
        _ => k.to_string(),
    };
    let sep = r.pick(&[" = ", "=", " =\n", " = # c\n", "\n= ", " : ", ":", " ", "\t", " =\n\n", " = \n# c\n\n"]);
    let val = match r.below(14) {
        0 => format!("\"{v}\""),
        1 => format!("'{v}'"),
        2 => format!("\"\"\"\n{v}\n\"\"\""),
        3 => format!("'''\n[x]\n{v}\n'''"),
        4 => format!("\"\"\"\\\n  {v}\\\n\"\"\""),
        5 => format!("[\n  # c ]\n  \"{v}\",\n]"),
        6 => format!("{{ a = \"{v}\" }}"),
        7 => format!("{{\n  a = \"{v}\",\n}}"),
        8 => format!("\"{v}"),
        9 => format!("'''{v}"),
        10 => format!("[[\"{v}\"]]"),
        11 => format!("\"a\" \"{v}\""),
        12 => format!("\"\"\"a\"\"\" \"\"\"\n{v}\"\"\""),
        _ => v.to_string(),
    };
    let set = format!("{k}{sep}{val}");
    let planted = match r.below(9) {
        0 => format!("{t}.{set}"),
        1 => format!("[{t}]\n{set}"),
        2 => format!("[{t}]\nother = 1, {set}"),
        3 => format!("{t} = {{\n  a = [\n    1,\n  ], {set}\n}}"),
        4 => format!("{t} = {{ b = {{ c = 1 }}\n  , {set} }}"),
        5 => format!("[{t}] # [x]\n# comment\n\n  {set} # tail"),
        6 => format!("[{t}]\n\"\"\"stray\n{set}"),
        7 => format!("{t} = [{{ {set} }}]"),
        _ => format!("[ {t} ]\n\t{set}\t"),
    };
    let ordinary = [
        "[desktop]\nui_scale = 1.25",
        "[romm]\nurl = \"http://r\"",
        "note = '''\nit's\n'''",
        "list = [\n  1,\n]",
        "[game_options.\"Doom\"]\nlaunch = \"x # y\"",
        "s = \"a \\\" b\"",
    ];
    let broken = [
        "x = = 1",
        "[open",
        "y = \"open",
        "}",
        "{",
        "]",
        "[",
        "\"\"\"",
        "'''",
        "= 3",
        "a.b. = 1",
        "c = [1,",
        "d = {",
        "#",
        "'",
        "\"",
    ];
    let mut parts = vec![planted, r.pick(&broken).to_string()];
    for _ in 0..r.below(4) {
        parts.push(r.pick(&ordinary).to_string());
    }
    for _ in 0..r.below(3) {
        parts.push(r.pick(&broken).to_string());
    }
    for i in (1..parts.len()).rev() {
        let j = r.below(i + 1);
        parts.swap(i, j);
    }
    let end = r.pick(&["\n", "\r\n", "\r", "\n"]);
    let text = parts.join("\n");
    let mut text = if end == "\n" { text } else { text.replace('\n', end) };
    if toml::from_str::<toml::Table>(&text).is_ok() {
        text.push_str("\nx = = 1\n");
    }
    text
}

/// The second generator's configs, as many and from the same start as in that check: nothing of
/// the key is kept anywhere.
#[test]
fn no_config_of_the_second_generator_keeps_a_key() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), PLANTED_ADDONS);
    let mut r = XorShift(0x9e37_79b9_7f4a_7c15);
    for n in 0..5000 {
        let value = format!("{NEVER_LOGGED}-second{n}");
        let text = checkers_config(&mut r, &value);
        assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
    }
}

/// Where a key's value goes in [`WRITTEN`].
const KEY: &str = "@";

/// A config.toml as an older Lodestar wrote it, keys and all, by section.
const WRITTEN: &[(&str, &[(&str, &str)])] = &[
    ("", &[("ui_scale", "1.25"), ("check_updates", "true")]),
    ("desktop", &[("cover_width", "180.0"), ("installed_only", "false")]),
    (
        "metadata",
        &[
            ("steam_store", "true"),
            ("steamgriddb_key", KEY),
            ("igdb_client_id", KEY),
            ("igdb_client_secret", KEY),
            ("thegamesdb_key", KEY),
        ],
    ),
    ("achievements", &[("steam_web_api_key", KEY), ("ra_username", "\"player\""), ("ra_api_key", KEY)]),
    ("romm", &[("url", "\"http://r\""), ("token", KEY), ("username", KEY), ("password", KEY)]),
    ("addons.settings.foo", &[("api_key", KEY), ("region", "\"eu\"")]),
    ("addons.settings.bar", &[("pin", KEY), ("language", "\"en\"")]),
];

/// A config.toml an older Lodestar wrote, with some of its sections and keys (each set to
/// `value`), damaged at random the way hand edits and bad disks do: a section written as an
/// array of tables, a setting given a value of the wrong kind, characters dropped, doubled or
/// put in anywhere but in a key's own line, line ends of every kind. Keys' lines are left whole,
/// so whatever else happens to the file, it still names them.
fn damaged_config(r: &mut Rng, value: &str) -> String {
    let mut text = String::new();
    // Where damage must not go: each key's line, and the line end before it.
    let mut whole: Vec<std::ops::Range<usize>> = vec![];
    for (header, settings) in WRITTEN {
        if r.below(4) == 0 {
            continue;
        }
        if !header.is_empty() {
            let array = r.below(16) == 0;
            text.push_str(&if array { format!("[[{header}]]\n") } else { format!("[{header}]\n") });
        }
        for (name, v) in *settings {
            let key = *v == KEY;
            if key && r.below(3) == 0 {
                continue;
            }
            let v = match (key, r.below(40)) {
                (true, _) => format!("\"{value}\""),
                (false, 0) => "\"of the wrong kind\"".to_string(),
                (false, 1) => "[1]".to_string(),
                _ => v.to_string(),
            };
            let start = text.len();
            text.push_str(&format!("{name} = {v}\n"));
            if key {
                whole.push(start.saturating_sub(1)..text.len());
            }
        }
    }
    if whole.is_empty() {
        let start = text.len();
        text.push_str(&format!("[romm]\npassword = \"{value}\"\n"));
        whole.push(start.saturating_sub(1)..text.len());
    }
    let junk = [
        "=",
        "\"",
        "'",
        "[",
        "]",
        "{",
        "}",
        ",",
        "#",
        "\n",
        "x = = 1\n",
        "\"\"\"",
        "[[romm]]\n",
        "\\",
        "ui_scale = \"big\"\n",
    ];
    // Some files are left whole but for the kinds of value above.
    let damages = if r.below(3) == 0 { 0 } else { 1 + r.below(4) };
    for _ in 0..damages {
        let at = loop {
            let at = r.below(text.len() + 1);
            if !whole.iter().any(|w| w.contains(&at)) {
                break at;
            }
        };
        let (removed, added) = match r.below(3) {
            0 if at < text.len() => {
                text.remove(at);
                (1, 0)
            }
            1 if at < text.len() => {
                let c = text.as_bytes()[at] as char;
                text.insert(at, c);
                (0, 1)
            }
            _ => {
                let j = r.pick(&junk);
                text.insert_str(at, j);
                (0, j.len())
            }
        };
        for w in whole.iter_mut().filter(|w| w.start > at) {
            *w = w.start + added - removed..w.end + added - removed;
        }
    }
    let end = r.pick(&["\n", "\n", "\r\n", "\r"]);
    let bom = if r.below(10) == 0 { "\u{feff}" } else { "" };
    format!("{bom}{}", text.replace('\n', end))
}

/// Damaged configs as an older Lodestar wrote them: when one can't be read as settings, nothing
/// of its keys is kept; when it still can, its keys are read as from any other and no copy is
/// made.
#[test]
fn no_damaged_config_keeps_a_key() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), PLANTED_ADDONS);
    let mut r = Rng(0xda4a_9ed0_c0f1_9000);
    let (mut unreadable, mut readable) = (0, 0);
    for n in 0..3000 {
        let value = format!("{NEVER_LOGGED}-damaged{n}");
        let text = damaged_config(&mut r, &value);
        if !Config::parse_lenient(&text).1.is_empty() {
            unreadable += 1;
            assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
            continue;
        }
        readable += 1;
        let path = config_dir.join("config.toml");
        std::fs::write(&path, &text).unwrap();
        let c = Config::load_with(&path, Some(&addons));
        assert!(!config_dir.join("config.toml.bak").exists() && c.keys_lost.is_empty(), "{text}");
        assert!(in_config(&c).values().all(|v| *v == value), "{text}");
    }
    // Both kinds come up often enough to count.
    assert!(unreadable > 500 && readable > 500, "{unreadable} unreadable, {readable} readable");
}

/// Where [`stale_option_config`] plants a key Lodestar doesn't read, by table ("" outside any):
/// misspelt or capitalised sections, names of their own, a game option's table, an add-on that
/// isn't installed, an installed add-on's secret in another case.
const ELSEWHERE: &[(&str, &[&str])] = &[
    ("", &["steam_web_api_key", "password", "apiToken", "auth"]),
    ("achievement", &["steam_web_api_key", "ra_api_key"]),
    ("Romm", &["password", "token"]),
    ("ROMM", &["username"]),
    ("romm", &["api_password", "Password", "credentials"]),
    ("metadata", &["steamgriddb_api_key", "igdb_secret", "passwd"]),
    ("desktop", &["Secret", "token"]),
    ("game_options_by_source.steam", &["key", "password"]),
    ("addons.settings.gone", &["api_key", "pin"]),
    ("addons.settings.foo", &["API_KEY", "token"]),
    ("addons.settings.bar", &["PIN"]),
];

/// Game options this version can't read: each drops only itself.
const STALE_OPTIONS: &[(&str, &str)] = &[
    ("game_options", "gs_sharpness = \"x\""),
    ("game_options", "gs_sharpness = 300"),
    ("game_options_by_source.steam", "mangohud = 5"),
    ("game_options_by_source.heroic", "gs_sharpness = \"sharp\""),
];

/// A config.toml an older Lodestar wrote (some of [`WRITTEN`], keys set to `value`) with a game
/// option this version can't read, and maybe (`elsewhere`) `value` under a name Lodestar
/// doesn't read as a key ([`ELSEWHERE`]). Valid TOML that reads as settings.
fn stale_option_config(r: &mut Rng, value: &str, elsewhere: bool) -> String {
    let mut tables: Vec<(String, Vec<String>)> = vec![];
    let mut put = |table: &str, line: String| match tables.iter_mut().find(|(t, _)| t == table) {
        Some((_, lines)) => lines.push(line),
        None => tables.push((table.to_string(), vec![line])),
    };
    for (table, settings) in WRITTEN {
        for (name, v) in settings.iter().filter(|_| r.below(4) != 0) {
            put(table, format!("{name} = {}", if *v == KEY { format!("\"{value}\"") } else { v.to_string() }));
        }
    }
    let (table, option) = r.pick(STALE_OPTIONS);
    put(table, option.to_string());
    if elsewhere {
        let (table, names) = r.pick(ELSEWHERE);
        put(table, format!("{} = \"{value}\"", r.pick(names)));
    }
    // Settings outside any table first.
    tables.sort_by_key(|(t, _)| !t.is_empty());
    let mut text = String::new();
    for (table, lines) in tables {
        if !table.is_empty() {
            text.push_str(&format!("[{table}]\n"));
        }
        for line in lines {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

/// Configs that read as settings but for a game option: the keys at their places are taken,
/// and the copy kept for the game option never holds a key. With a key anywhere else, no copy
/// is kept at all, and Settings says so.
#[test]
fn no_config_with_a_stale_game_option_keeps_a_key_in_its_copy() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), PLANTED_ADDONS);
    let path = config_dir.join("config.toml");
    let bak = config_dir.join("config.toml.bak");
    let mut r = Rng(0x57a1_e0b7_10e5_0f11);
    let (mut copied, mut not_copied) = (0, 0);
    for n in 0..2000 {
        let value = format!("{NEVER_LOGGED}-stale{n}");
        let elsewhere = r.below(2) == 0;
        let text = stale_option_config(&mut r, &value, elsewhere);
        assert!(toml::from_str::<Config>(&text).is_ok() && !Config::parse_lenient(&text).1.is_empty(), "{text}");
        let _ = std::fs::remove_file(&bak);
        std::fs::write(&path, &text).unwrap();
        let seen = secrets_log().lock().len();
        let c = Config::load_with(&path, Some(&addons));
        assert!(in_config(&c).values().all(|v| *v == value), "{text}");
        match bak.exists() {
            true => {
                copied += 1;
                assert!(!elsewhere, "a copy was kept of:\n{text}");
                assert_eq!(mode(&bak), 0o600);
                let copy = std::fs::read_to_string(&bak).unwrap();
                assert!(!copy.contains(&value), "{text}\n---\n{copy}");
                assert!(c.keys_lost.is_empty(), "{text}");
            }
            false => {
                not_copied += 1;
                assert!(elsewhere && c.keys_lost.stale_option && !c.keys_lost.no_copy, "{text}");
            }
        }
        let lines = secrets_log().lock();
        assert!(lines[seen..].iter().all(|l| !l.contains(&value)), "logged, from:\n{text}");
    }
    assert!(copied > 500 && not_copied > 500, "{copied} copied, {not_copied} not");
}

/// A secret's name written where a key's name goes, in a random shape: as a table's name (also
/// dotted, an array of tables, a list of names, with a comment), or a key's with its value on
/// the next line or in an inline table. Each may hold a key, so no copy is kept. The same names
/// in a list value, as Lodestar writes them, still leave the copy.
#[test]
fn no_secrets_name_used_as_a_keys_name_keeps_a_copy() {
    secrets_log();
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let addons = addons_with_keys(dir.path(), PLANTED_ADDONS);
    let path = config_dir.join("config.toml");
    // Those a name says is a key (not `igdb-client-id` or `romm-username`, which name no key's
    // setting and no credential word).
    let secrets: Vec<String> = KNOWN
        .iter()
        .map(|k| k.name.to_string())
        .filter(|n| looks_like_a_credential(n))
        .chain(PLANTED_ADDONS.iter().map(|(id, key)| addon_name(id, key)))
        .collect();
    let mut r = Rng(0x4e41_4d45_5f4b_4559);
    let (mut kept, mut not_kept) = (0, 0);
    for n in 0..1500 {
        let value = format!("{NEVER_LOGGED}-named{n}");
        let q = r.pick(&["\"", "'"]);
        let name = format!("{q}{}{q}", secrets[r.below(secrets.len())]);
        let other = format!("{q}{}{q}", secrets[r.below(secrets.len())]);
        let s = r.pick(&["", " ", "\t"]);
        let end = r.pick(&["", " # c", "\t#[x]"]);
        let shape = r.below(10);
        let text = match shape {
            0 => format!("[{s}{name}{s}]{end}\nv = \"{value}\""),
            1 => format!("[a.{name}]{end}\nv = \"{value}\""),
            2 => format!("[{name}.b]\nv = \"{value}\""),
            3 => format!("[[{s}{name}{s}]]{end}\nv = \"{value}\""),
            4 => format!("[{other},{s}{name}]{end}\nv = \"{value}\""),
            5 => format!("{name}{s}\n{s}= \"{value}\""),
            6 => format!("x = {{ {name}{s}\n= \"{value}\" }}"),
            7 => format!("x = [{{ {name} = \"{value}\" }}]"),
            // Names only, as in Lodestar's lists of key names: the copy is kept.
            8 => format!("keys_in_keyring = [{s}{other},{s}{name}{s}]\nv = \"{value}\""),
            _ => format!("keys_cleared = [\n    {other},\n    {name},\n]\nv = \"{value}\""),
        };
        let text = format!("x = = 1\n{text}\n");
        if shape >= 8 {
            kept += 1;
            std::fs::write(&path, &text).unwrap();
            let _ = Config::load_with(&path, Some(&addons));
            assert!(config_dir.join("config.toml.bak").exists(), "no copy of:\n{text}");
            std::fs::remove_file(config_dir.join("config.toml.bak")).unwrap();
            continue;
        }
        not_kept += 1;
        assert_nothing_kept(&config_dir, Some(&addons), &text, &value);
    }
    assert!(kept > 200 && not_kept > 1000, "{kept} kept, {not_kept} not");
}
