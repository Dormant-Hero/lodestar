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
    let mut c = Config::load(&path);
    // Not moved yet: saving keeps every key where it was.
    c.save(&path).unwrap();
    assert_eq!(mode(&path), 0o600);
    let again = Config::load(&path);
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
    let back = Config::load(&path);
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
    let c = Config::load(&path);
    assert_eq!(c.achievements.steam_web_api_key.as_deref(), Some("TESTKEY123"), "the keys are still used");
    let bak = dir.path().join("config.toml.bak");
    let text = std::fs::read_to_string(&bak).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ui_scale = \"big\"") && text.contains("ra_username"), "{text}");
    assert_eq!(mode(&bak), 0o600);
}

#[test]
fn keys_are_stripped_from_any_shape_of_config_text() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    // Not valid TOML at all: line by line, under its section.
    let broken = "[achievements]\nsteam_web_api_key = \"TESTKEY1\"\nshow = \nother = [\n[metadata]\n  steamgriddb_key=\"TESTKEY2\"\n# steamgriddb_key = \"comment\"\n";
    let out = strip_from_text(broken, &names);
    assert!(!out.contains("TESTKEY"), "{out}");
    assert!(out.contains("show =") && out.contains("# steamgriddb_key"), "{out}");
    // The same name in another section is someone else's.
    let other = "[desktop]\ntoken = \"keep\"\n[romm]\ntoken = \"TESTKEY3\"\n";
    assert_eq!(strip_from_text(other, &names), "[desktop]\ntoken = \"keep\"\n[romm]\n");
    // Dotted keys and an inline table.
    let dotted = "achievements.ra_api_key = \"TESTKEY4\"\nromm = { url = \"u\", password = \"TESTKEY5\" }\n";
    let out = strip_from_text(dotted, &names);
    assert!(!out.contains("TESTKEY") && out.contains("url"), "{out}");
    // Add-on secrets by their names.
    let addon = "[addons.settings.foo]\ntoken = \"TESTKEY6\"\nregion = \"eu\"\n";
    assert_eq!(strip_from_text(addon, &["addon/foo/token".into()]), "[addons.settings.foo]\nregion = \"eu\"\n");
    // An add-on id with dots is one quoted part, in a header or a dotted key.
    let names = ["addon/com.example.meta/token".to_string()];
    let quoted = "x = = 1\n[addons.settings.\"com.example.meta\"] # mine\ntoken = \"TESTKEY7\"\nregion = \"eu\"\n";
    assert_eq!(
        strip_from_text(quoted, &names),
        "x = = 1\n[addons.settings.\"com.example.meta\"] # mine\nregion = \"eu\"\n"
    );
    let dotted = "x = = 1\n[addons]\nsettings.'com.example.meta'.token = \"TESTKEY8\"\n";
    assert_eq!(strip_from_text(dotted, &names), "x = = 1\n[addons]\n");
    // A dot or `=` inside quotes in some other key is part of its name.
    let other = "x = = 1\n[romm]\n\"a.b=c\" = \"keep\"\n";
    assert_eq!(strip_from_text(other, &["romm-token".into()]), other);
}

/// A hand-written inline table in a config.toml that isn't valid TOML (check-4's probe): the
/// copy keeps the line without its secret fields, and the rest of the text as it was.
#[test]
fn inline_tables_in_a_broken_config_lose_their_keys() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/foo/token".into()]).collect();
    let broken = "ui_scale = = 2\n\
                  romm = { url = \"u\", password = \"TESTKEY1\" } # mine\n\
                  achievements = { show = true, steam_web_api_key = \"TESTKEY2\" }\n\
                  metadata = {steamgriddb_key = \"TESTKEY3\"}\n\
                  addons.settings.foo = { token = \"TESTKEY4\", region = \"eu\" }\n\
                  romm = { token = \"TESTKEY6\"\n\
                  [addons]\n\
                  settings = { foo = { token = \"TESTKEY5\" }, bar = { token = \"keep\" } }\n\
                  other = { a = 1 }\n";
    let out = strip_from_text(broken, &names);
    assert!(!out.contains("TESTKEY"), "{out}");
    assert_eq!(
        out,
        "ui_scale = = 2\n\
         romm = { url = \"u\" }\n\
         achievements = { show = true }\n\
         metadata = {}\n\
         addons.settings.foo = { region = \"eu\" }\n\
         romm = {\n\
         [addons]\n\
         settings = { bar = { token = \"keep\" }, foo = {} }\n\
         other = { a = 1 }\n"
    );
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
    st.config = Config::load(&file);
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
    assert!(bak.contains("ui_scale = = 2") && bak.contains("romm = { url = \"u\" }"), "{bak}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("TESTKEY"));
}

/// Values over several lines in a config.toml that isn't valid TOML: an inline table over
/// several lines (TOML 1.1) and multi-line strings. The copy keeps none of the keys, and the
/// rest of the text as it was.
#[test]
fn keys_over_several_lines_in_a_broken_config_are_taken_out() {
    let names: Vec<String> =
        KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/com.example.meta/api_key".into()]).collect();
    let cases = [
        // An inline table over several lines.
        (
            "ui_scale = = 2\nromm = {\n  url = \"u\",\n  password = \"TESTKEY1\",\n}\nshow = 1\n",
            "ui_scale = = 2\nromm = {\n  url = \"u\",\n}\nshow = 1\n",
        ),
        // Fields on its first line too, and the closing brace on the line of a key.
        (
            "ui_scale = = 2\nromm = { url = \"u\", token = \"TESTKEY2\",\n  password = \"TESTKEY3\" }\nx = 1\n",
            "ui_scale = = 2\nromm = { url = \"u\",\n}\nx = 1\n",
        ),
        // Tables inside it, and an add-on id with dots.
        (
            "x = = 1\naddons = {\n  settings = {\n    \"com.example.meta\" = { api_key = \"TESTKEY4\", region = \"eu\" },\n  },\n}\n",
            "x = = 1\naddons = {\n  settings = {\n    \"com.example.meta\" = { region = \"eu\" },\n  },\n}\n",
        ),
        // A multi-line basic string, and a literal one, under their sections.
        ("x = = 1\n[romm]\npassword = \"\"\"\nTESTKEY5\"\"\"\nurl = \"u\"\n", "x = = 1\n[romm]\nurl = \"u\"\n"),
        (
            "x = = 1\n[metadata]\nsteamgriddb_key = '''\nTESTKEY6\n'''\nsteam_store = true\n",
            "x = = 1\n[metadata]\nsteam_store = true\n",
        ),
        // A multi-line string inside an inline table over several lines.
        (
            "x = = 1\nachievements = {\n  ra_api_key = \"\"\"TESTKEY7\n  \"\"\",\n  show = true,\n}\n",
            "x = = 1\nachievements = {\n  show = true,\n}\n",
        ),
        // A table above that was never closed: the key still counts under its section.
        ("x = = 1\nother = {\n  a = 1,\nromm.password = \"TESTKEY8\"\n", "x = = 1\nother = {\n  a = 1,\n"),
        // A multi-line string that never closes, before a key: what follows is read as lines.
        (
            "x = = 1\n[romm]\nurl = \"\"\"\nu\n[achievements]\nsteam_web_api_key = \"TESTKEY9\"\nshow = true\n",
            "x = = 1\n[romm]\nurl = \"\"\"\nu\n[achievements]\nshow = true\n",
        ),
        // Text in a string that only looks like a key is left as it is.
        (
            "x = = 1\n[romm]\nurl = \"\"\"\npassword = \"keep\"\n\"\"\"\n",
            "x = = 1\n[romm]\nurl = \"\"\"\npassword = \"keep\"\n\"\"\"\n",
        ),
    ];
    for (text, want) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
    }
}

/// A key whose value over several lines can't be read is left out of the copy with the whole
/// entry it is in, and the log says which (never the value).
#[test]
fn a_key_that_cannot_be_read_is_left_out_of_the_copy_and_said() {
    secrets_log();
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        // A multi-line string that never closes: nothing after it can be told from the key.
        (
            "x = = 1\n[romm]\nurl = \"u\"\npassword = \"\"\"\nTESTKEY-never-closed\n[desktop]\nshow = 1\n",
            "x = = 1\n[romm]\nurl = \"u\"\n",
            "romm-password",
        ),
        // A broken line in an inline table over several lines.
        (
            "x = = 1\nachievements = {\n  ra_api_key = \"TESTKEY-broken\" x,\n  show = true,\n}\n",
            "x = = 1\nachievements = {\n  show = true,\n}\n",
            "retroachievements-api-key",
        ),
        // Two settings on a line of one, which can't be read.
        (
            "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-broken\" x,\n}\n",
            "x = = 1\nromm = {\n}\n",
            "romm-password",
        ),
        // The first line of one that can't be read, naming a key.
        (
            "x = = 1\nmetadata = { steamgriddb_key = \"TESTKEY-first\" x,\n  steam_store = true,\n}\n",
            "x = = 1\n  steam_store = true,\n}\n",
            "steamgriddb-key",
        ),
    ];
    for (text, want, name) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        // Loading it says the key can't move.
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert!(in_config(&c).is_empty(), "{name}");
        let lines = secrets_log().lock().clone();
        let left_out = format!("left {name} out of the copy of config.toml: its value couldn't be read");
        assert!(lines.contains(&left_out), "{lines:?}");
        let lost = format!("couldn't read {name} in config.toml, so it can't move: type it again in Settings");
        assert!(lines.contains(&lost), "{lines:?}");
    }
    let lines = secrets_log().lock().clone();
    assert!(lines.iter().all(|l| !l.contains("TESTKEY-never-closed") && !l.contains("TESTKEY-broken")), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("TESTKEY-first")), "{lines:?}");
}

/// A secret's line with a slip where its `=` should be (`password: "…"`, `password "…"`) isn't
/// TOML, so its value isn't read: the line is left out of the copy, and the log says which key
/// to type again (never the value). Other settings' lines like it are kept.
#[test]
fn a_keys_line_without_its_equals_sign_is_left_out_of_the_copy_and_said() {
    secrets_log();
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        ("[romm]\npassword: \"TESTKEY-slip\"\nurl: \"u\"\n", "[romm]\nurl: \"u\"\n", "romm-password"),
        ("[romm]\nurl = \"u\"\npassword \"TESTKEY-slip\" # mine\n", "[romm]\nurl = \"u\"\n", "romm-password"),
        ("x = = 1\nmetadata.steamgriddb_key:\"TESTKEY-slip\"\n", "x = = 1\n", "steamgriddb-key"),
        (
            "x = = 1\nachievements = {\n  ra_api_key: \"TESTKEY-slip\",\n  show = true,\n}\n",
            "x = = 1\nachievements = {\n  show = true,\n}\n",
            "retroachievements-api-key",
        ),
    ];
    for (text, want, name) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert!(in_config(&c).is_empty(), "{name}");
        let lines = secrets_log().lock().clone();
        let left_out = format!("left {name} out of the copy of config.toml: its value couldn't be read");
        assert!(lines.contains(&left_out), "{lines:?}");
        let lost = format!("couldn't read {name} in config.toml, so it can't move: type it again in Settings");
        assert!(lines.contains(&lost), "{lines:?}");
    }
    assert!(secrets_log().lock().iter().all(|l| !l.contains("TESTKEY-slip")));
}

/// A config.toml saved as "UTF-8 with BOM" and broken further down: a section, a dotted key or
/// an inline table on its first line still counts, so the key moves and the copy keeps none.
#[test]
fn a_broken_config_that_starts_with_a_byte_order_mark_loses_its_keys() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        ("\u{feff}[romm]\npassword = \"TESTKEY-bom\"\nx = = 1\n", "[romm]\nx = = 1\n"),
        ("\u{feff}romm.password = \"TESTKEY-bom\"\nx = = 1\n", "x = = 1\n"),
        (
            "\u{feff}romm = {\n  url = \"u\",\n  password = \"TESTKEY-bom\",\n}\nx = = 1\n",
            "romm = {\n  url = \"u\",\n}\nx = = 1\n",
        ),
    ];
    for (text, want) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).unwrap();
        let c = Config::load(&path);
        assert_eq!(c.secrets_in_file.values(), &map(&[("romm-password", "TESTKEY-bom")]), "{text}");
        let bak = std::fs::read_to_string(dir.path().join("config.toml.bak")).unwrap();
        assert!(!bak.contains("TESTKEY") && bak.contains("x = = 1"), "{bak}");
    }
}

/// Key names written with escapes (`"pass\u0077ord"`, `["ro\u006dm"]`) in a config.toml that
/// isn't valid TOML: the names are read as TOML reads them, so the key moves and the copy keeps
/// none.
#[test]
fn escaped_key_names_in_a_broken_config_count() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        ("x = = 1\n[romm]\n\"pass\\u0077ord\" = \"TESTKEY-esc\"\nurl = \"u\"\n", "x = = 1\n[romm]\nurl = \"u\"\n"),
        ("x = = 1\n[\"ro\\u006dm\"]\npassword = \"TESTKEY-esc\"\n", "x = = 1\n[\"ro\\u006dm\"]\n"),
        ("x = = 1\nromm.\"pass\\U00000077ord\" = \"TESTKEY-esc\"\n", "x = = 1\n"),
    ];
    for (text, want) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert_eq!(in_config(&c), map(&[("romm-password", "TESTKEY-esc")]), "{text}");
    }
}

/// Arrays over several lines in a config.toml that isn't valid TOML: a line of one that starts
/// with `[` is part of it, not a section, so the key after it still counts. One that never
/// closes is read as one line.
#[test]
fn keys_after_arrays_over_several_lines_in_a_broken_config_count() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    let cases = [
        (
            "x = = 1\n[romm]\ntags = [\n  [1],\n]\npassword = \"TESTKEY-arr\"\n",
            "x = = 1\n[romm]\ntags = [\n  [1],\n]\n",
        ),
        (
            "x = = 1\nromm = {\n  tags = [\n    [1],\n  ],\n  password = \"TESTKEY-arr\",\n}\n",
            "x = = 1\nromm = {\n  tags = [\n    [1],\n  ],\n}\n",
        ),
        ("x = = 1\n[romm]\ntags = [\n  1,\npassword = \"TESTKEY-arr\"\n", "x = = 1\n[romm]\ntags = [\n  1,\n"),
    ];
    for (text, want) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert_eq!(in_config(&c), map(&[("romm-password", "TESTKEY-arr")]), "{text}");
    }
}

/// A multi-line string left open in a broken config.toml, which a later key's own `"""` would
/// close: the string is read as one line, so a key between them still counts. A `"""` alone on
/// a line closes it as before (`keys_over_several_lines_in_a_broken_config_are_taken_out`
/// keeps such a string as it is).
#[test]
fn a_key_after_a_string_left_open_counts_when_another_string_follows() {
    let names: Vec<String> = KNOWN.iter().map(|k| k.name.to_string()).collect();
    for q in ["\"\"\"", "'''"] {
        let text = format!(
            "[desktop]\nnote = {q}hello\n[romm]\npassword = \"TESTKEY-open\"\n[x]\nother = {q}multi\nline{q}\n"
        );
        let want = format!("[desktop]\nnote = {q}hello\n[romm]\n[x]\nother = {q}multi\nline{q}\n");
        assert_eq!(strip_from_text(&text, &names), want);
        let mut c = Config::default();
        recover_from_text(&mut c, &text);
        assert_eq!(in_config(&c), map(&[("romm-password", "TESTKEY-open")]), "{text}");
    }
}

/// Several settings on one line of an inline table over several lines (TOML 1.1), in a
/// config.toml that isn't valid TOML: every key on the line counts, also after a value that
/// closes on it (an array, a string, a table) and on the line that closes the table. The copy
/// keeps the other settings and none of the keys, and loading it finds the key.
#[test]
fn keys_beside_other_settings_on_a_line_of_a_broken_config_are_taken_out() {
    let names: Vec<String> =
        KNOWN.iter().map(|k| k.name.to_string()).chain(["addon/com.example.meta/api_key".into()]).collect();
    let cases = [
        (
            "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-on\",\n}\n",
            "x = = 1\nromm = {\n  url = \"u\",\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nromm = {\n  password = \"TESTKEY-on\", url = \"u\",\n}\n",
            "x = = 1\nromm = {\n  url = \"u\",\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nmetadata = {\n  wikipedia = true, steamgriddb_key = \"TESTKEY-on\"\n}\n",
            "x = = 1\nmetadata = {\n  wikipedia = true\n}\n",
            ("steamgriddb-key", "TESTKEY-on"),
        ),
        (
            "x = = 1\nachievements = {\n  show = true, steam_web_api_key = \"TESTKEY-on\", # mine\n}\n",
            "x = = 1\nachievements = {\n  show = true, # mine\n}\n",
            ("steam-web-api-key", "TESTKEY-on"),
        ),
        (
            "x = = 1\naddons.settings.\"com.example.meta\" = {\n  region = \"eu\", api_key = \"TESTKEY-on\",\n}\n",
            "x = = 1\naddons.settings.\"com.example.meta\" = {\n  region = \"eu\",\n}\n",
            ("", ""),
        ),
        // Tables side by side, one holding the key.
        (
            "x = = 1\naddons = { settings = {\n  bar = { region = \"eu\" }, \"com.example.meta\" = { api_key = \"TESTKEY-on\" },\n} }\n",
            "x = = 1\naddons = { settings = {\n  bar = { region = \"eu\" }, \"com.example.meta\" = {},\n} }\n",
            ("", ""),
        ),
        // After an array, a string and a table that close on the line.
        (
            "x = = 1\nromm = {\n  tags = [\"a\",\n    \"b\"], password = \"TESTKEY-on\",\n}\n",
            "x = = 1\nromm = {\n  tags = [\"a\", \"b\"],\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nromm = {\n  note = \"\"\"\nx\"\"\", password = \"TESTKEY-on\",\n}\n",
            "x = = 1\nromm = {\n  note = \"x\",\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nromm = {\n  sub = { a = 1,\n  b = 2 }, password = \"TESTKEY-on\",\n}\n",
            "x = = 1\nromm = {\n  sub = { a = 1,\n  b = 2 },\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nromm = {\n  sub = {\n    a = 1,\n  }, password = \"TESTKEY-on\",\n}\n",
            "x = = 1\nromm = {\n  sub = {\n    a = 1,\n  },\n}\n",
            ("romm-password", "TESTKEY-on"),
        ),
        // On the line that closes the table.
        (
            "x = = 1\nromm = {\n  url = \"u\", password = \"TESTKEY-on\" }\n",
            "x = = 1\nromm = {\n  url = \"u\" }\n",
            ("romm-password", "TESTKEY-on"),
        ),
        (
            "x = = 1\nromm = {\n  token = \"TESTKEY-on\", password = \"TESTKEY-on\" }\nshow = 1\n",
            "x = = 1\nromm = {\n  }\nshow = 1\n",
            ("romm-password", "TESTKEY-on"),
        ),
    ];
    for (text, want, (name, value)) in cases {
        assert_eq!(strip_from_text(text, &names), want, "from:\n{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        if name.is_empty() {
            assert_eq!(c.addons.settings["com.example.meta"]["api_key"], "TESTKEY-on");
        } else {
            assert_eq!(in_config(&c).get(name).map(String::as_str), Some(value), "{text}");
        }
    }
    // A table above that was never closed: the keys count under their section, so they move
    // too (TOML would put them in that table, where they are no setting of Lodestar's).
    for text in [
        "x = = 1\nother = {\n  a = 1,\nromm.password = \"TESTKEY-on\"\n",
        "x = = 1\nother = {\n  a = 1,\nromm.url = \"u\", romm.password = \"TESTKEY-on\"\n",
    ] {
        assert!(!strip_from_text(text, &names).contains("TESTKEY"), "{text}");
        let mut c = Config::default();
        recover_from_text(&mut c, text);
        assert_eq!(in_config(&c), map(&[("romm-password", "TESTKEY-on")]), "{text}");
    }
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
        assert!(!strip_from_text(text, &names).contains("TESTKEY"), "{text}");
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
    st.config = Config::load(&file);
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
    assert!(bak.contains("ui_scale = = 2") && bak.contains("  url = \"u\",\n}"), "{bak}");
    assert!(
        bak.contains("ra_username = \"p\" }") && bak.contains("  bar = { api_key = \"keep\" }, foo = {},\n"),
        "{bak}"
    );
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
    let mut c = Config::load(&path);
    let found = map(&[("steam-web-api-key", "TESTKEY123"), ("steamgriddb-key", "TESTKEY-sgdb")]);
    assert_eq!(in_config(&c), found);
    assert_eq!(c.secrets_in_file.values(), &found);
    let bak = std::fs::read_to_string(dir.path().join("config.toml.bak")).unwrap();
    assert!(!bak.contains("TESTKEY") && bak.contains("ui_scale = = 2"), "{bak}");
    // Until the store has them, saving keeps them in config.toml; once it has, they go.
    c.save(&path).unwrap();
    assert_eq!(in_config(&Config::load(&path)), found);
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
    let mut c = Config::load(&path);
    assert_eq!(c.addons.settings["foo"], map(&[("api_key", "TESTKEY-addon"), ("region", "eu")]));
    c.save(&path).unwrap();
    assert_eq!(Config::load(&path).addons.settings["foo"]["api_key"], "TESTKEY-addon", "not lost on saving");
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
    st.config = Config::load(&file);
    st.start_secrets(None, false);
    let text = std::fs::read_to_string(&bak).unwrap();
    assert!(!text.contains("TESTKEY"), "{text}");
    assert!(text.contains("ra_username") && text.contains("region"), "{text}");
    assert_eq!(mode(&bak), 0o600);
    // Nothing to take out: made private all the same.
    std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut st = crate::app::AppState::for_test(tmp.path());
    st.config = Config::load(&file);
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
    st.config = Config::load(&file);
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
        st.config = Config::load(&file);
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
