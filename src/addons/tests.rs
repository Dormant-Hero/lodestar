//! Add-on tests. Every add-on run here is a tiny sh script that only prints, sleeps or touches a
//! file inside its temp folder.

use super::*;
use crate::config::AddonsConfig;
use crate::model::{LaunchSpec, Source};
use crate::test_support::write_exe;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/addons")
}
fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/addons")
}

/// Write an add-on folder `<parent>/<id>` with `main.sh` = `script`.
fn make_addon(parent: &Path, id: &str, kind: &str, timeout: u64, script: &str) -> PathBuf {
    let dir = parent.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("addon.toml"),
        format!("id = \"{id}\"\nname = \"{id} name\"\nauthor = \"tests\"\nkind = \"{kind}\"\nexec = \"main.sh\"\ntimeout_secs = {timeout}\n"),
    )
    .unwrap();
    write_exe(&dir.join("main.sh"), format!("#!/bin/sh\n{script}\n"));
    dir
}

fn enabled(ids: &[&str]) -> AddonsConfig {
    AddonsConfig { enabled: ids.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

fn manager(tmp: &Path) -> AddonManager {
    let mut m = AddonManager::new(tmp.join("data/addons"));
    m.refresh();
    m
}

fn installed(tmp: &Path, id: &str, kind: &str, timeout: u64, script: &str) -> AddonManager {
    let src = tmp.join("src");
    let dir = make_addon(&src, id, kind, timeout, script);
    let mut m = manager(tmp);
    assert_eq!(m.install_from(&dir).unwrap(), id);
    m
}

// ----- manifest -----

#[test]
fn manifest_validation() {
    let ok = manifest::parse("id = \"my-addon.v2_x\"\nexec = \"bin/run\"\n").unwrap();
    assert_eq!(ok.name, "my-addon.v2_x", "name falls back to the id");
    assert_eq!(ok.timeout_secs, manifest::DEFAULT_TIMEOUT_SECS);
    assert_eq!(ok.kind, AddonKind::Library);
    let capped = manifest::parse("id = \"a\"\nexec = \"x\"\ntimeout_secs = 99999\nkind = \"metadata\"\n").unwrap();
    assert_eq!(capped.timeout_secs, manifest::MAX_TIMEOUT_SECS);
    assert_eq!(capped.kind, AddonKind::Metadata);

    for (bad, why) in [
        ("exec = \"x\"\n", "missing id"),
        ("id = \"My Addon\"\nexec = \"x\"\n", "uppercase / space"),
        ("id = \"../evil\"\nexec = \"x\"\n", "path in id"),
        ("id = \".hidden\"\nexec = \"x\"\n", "hidden id"),
        ("id = \"a\"\n", "missing exec"),
        ("id = \"a\"\nexec = \"/bin/sh\"\n", "absolute exec"),
        ("id = \"a\"\nexec = \"../x\"\n", "parent exec"),
        ("id = \"a\"\nexec = \"bin/../../x\"\n", "parent inside exec"),
        ("id = \"a\"\nexec = \"x\"\nkind = \"theme\"\n", "unknown kind"),
        ("id = \"a\"\nexec = \"x\"\n[[settings]]\nkey = \"k\"\n[[settings]]\nkey = \"k\"\n", "duplicate key"),
        ("id = \"a\"\nexec = \"x\"\n[[settings]]\nkey = \"bad key\"\n", "bad key"),
        (
            "id = \"a\"\nexec = \"x\"\n[[settings]]\nkey = \"t\"\nkind = \"toggle\"\ndefault = \"yes\"\n",
            "toggle default",
        ),
        ("id = [1]\n", "not toml for us"),
    ] {
        assert!(manifest::parse(bad).is_err(), "{why} should be refused");
    }
    assert!(manifest::valid_id("a-b_c.d9"));
    assert!(!manifest::valid_id(&"x".repeat(65)));
}

#[test]
fn exec_must_exist_be_executable_and_stay_inside() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_addon(tmp.path(), "a", "library", 5, "echo {}");
    assert!(manifest::resolve_exec(&dir, "main.sh").is_ok());
    assert!(manifest::resolve_exec(&dir, "nope.sh").is_err());
    // Not executable.
    std::fs::write(dir.join("plain.sh"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(dir.join("plain.sh"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(manifest::resolve_exec(&dir, "plain.sh").unwrap_err().to_string().contains("chmod"));
    // Symlink escaping the folder.
    std::os::unix::fs::symlink("/bin/sh", dir.join("escape")).unwrap();
    assert!(manifest::resolve_exec(&dir, "escape").unwrap_err().to_string().contains("outside"));
    // Symlink inside the folder is fine.
    std::os::unix::fs::symlink("main.sh", dir.join("alias")).unwrap();
    assert!(manifest::resolve_exec(&dir, "alias").is_ok());
}

#[test]
fn refresh_reports_broken_addons() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data/addons");
    make_addon(&root, "good", "library", 5, "echo {}");
    let wrong = make_addon(&root, "wrong-folder", "library", 5, "echo {}");
    std::fs::write(wrong.join("addon.toml"), "id = \"other\"\nexec = \"main.sh\"\n").unwrap();
    std::fs::create_dir_all(root.join("garbage")).unwrap();
    std::fs::write(root.join("garbage/addon.toml"), "this is = = not toml").unwrap();
    std::fs::create_dir_all(root.join(".staging-x-1")).unwrap();
    std::fs::write(root.join("stray-file"), "x").unwrap();
    let m = manager(tmp.path());
    let ids: Vec<&str> = m.list().iter().map(|a| a.manifest.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(m.get("good").unwrap().is_usable());
    assert!(m.get("wrong-folder").unwrap().error.as_deref().unwrap().contains("doesn't match"));
    assert!(m.get("garbage").unwrap().error.is_some());
    // A broken add-on is never run.
    let err = m.call("garbage", "list", serde_json::json!({}), &enabled(&["garbage"])).unwrap_err();
    assert!(err.to_string().contains("addon.toml"), "{err}");
}

// ----- manifest v2 -----

const V2: &str = "contract = 2\nid = \"v2\"\nname = \"Two\"\nexec = \"main.sh\"\n";

#[test]
fn v1_manifests_parse_as_before() {
    // The shipped examples are the compatibility test: contract 1, what `kind` always meant.
    let lib = manifest::load(&examples().join("example-library")).unwrap();
    assert_eq!(lib.contract, 1);
    assert_eq!(lib.kind, AddonKind::Library);
    assert_eq!(lib.capabilities, ["library"]);
    assert!(lib.v1_install_buttons && lib.offers_install(), "contract 1 library add-ons keep Install / Uninstall");
    assert_eq!(lib.label(), "Example Library", "the label is the name until `[library] label` says otherwise");
    assert!(lib.icon.is_none() && lib.homepage.is_empty() && lib.licence.is_empty());
    assert!(lib.library.fill_missing_by_name);
    let meta = manifest::load(&examples().join("example-metadata")).unwrap();
    assert_eq!(meta.capabilities, ["metadata"]);
    assert!(!meta.offers_install());
    let generic = manifest::parse("id = \"g\"\nexec = \"x\"\nkind = \"generic\"\n").unwrap();
    assert!(generic.capabilities.is_empty() && !generic.offers_install());
    // `capabilities` in a contract 1 manifest wins over `kind`, and says nothing about Install.
    let both =
        manifest::parse("id = \"b\"\nexec = \"x\"\nkind = \"metadata\"\ncapabilities = [\"library\"]\n").unwrap();
    assert_eq!(both.capabilities, ["library"]);
    assert!(!both.v1_install_buttons && !both.offers_install());
    assert_eq!(Manifest::default().contract, manifest::CONTRACT_MIN);
    // A contract 1 manifest that already used one of contract 2's key names in another shape
    // loads as it did then (those keys were ignored).
    let odd = manifest::parse(
        "id = \"o\"\nexec = \"x\"\nicon = 5\ncapabilities = \"all\"\nhomepage = [1]\nlibrary = \"yes\"\n",
    )
    .unwrap();
    assert_eq!((odd.icon, odd.capabilities.clone(), odd.homepage.as_str()), (None, vec!["library".to_string()], ""));
    let odd = manifest::parse("id = \"o\"\nexec = \"x\"\nicon = \"../up.png\"\n[library]\nlabel = 3\n").unwrap();
    assert_eq!((odd.icon.as_deref(), odd.label()), (None, "o"));
}

#[test]
fn v2_manifest_rules() {
    let m = manifest::parse(&format!(
        "{V2}capabilities = [\"Library\", \" install\", \"library\", \"\", \"achievements\"]\nicon = \"art/i.png\"\n\
         homepage = \"https://example.org/x\"\nlicence = \"MIT\"\n[library]\nlabel = \"  Demo Store \"\nfill_missing_by_name = false\n"
    ))
    .unwrap();
    assert_eq!(m.contract, 2);
    assert_eq!(m.capabilities, ["library", "install", "achievements"], "trimmed, lower-case, no doubles");
    assert!(m.has("library") && m.has("install") && !m.has("metadata"));
    assert_eq!(m.unsupported(), ["achievements"], "unknown words are kept, not an error");
    assert!(m.offers_install() && !m.v1_install_buttons);
    assert_eq!(m.icon.as_deref(), Some("art/i.png"));
    assert_eq!(m.homepage_url(), Some("https://example.org/x"));
    assert_eq!(m.label(), "Demo Store");
    assert!(!m.library.fill_missing_by_name);
    assert_eq!(manifest::contract_error(&m), None);

    let plain = manifest::parse(&format!("{V2}capabilities = [\"metadata\"]\nhomepage = \"ftp://x\"\n")).unwrap();
    assert_eq!(plain.label(), "Two");
    assert_eq!(plain.homepage_url(), None, "only web addresses become links");
    assert!(!plain.offers_install(), "a contract 2 add-on without `install` gets no Install buttons");
    let long =
        manifest::parse(&format!("{V2}capabilities = [\"library\"]\n[library]\nlabel = \"{}\"\n", "x".repeat(80)))
            .unwrap();
    assert_eq!(long.label().chars().count(), 61, "labels are clipped");

    for (bad, why) in [
        (V2.to_string(), "contract 2 without capabilities"),
        (format!("{V2}capabilities = []\n"), "contract 2 with an empty list"),
        (format!("{V2}capabilities = [\"library\"]\nicon = \"/etc/icon.png\"\n"), "absolute icon"),
        (format!("{V2}capabilities = [\"library\"]\nicon = \"../icon.png\"\n"), "icon outside the folder"),
        ("contract = \"two\"\nid = \"v2\"\nexec = \"x\"\n".to_string(), "contract is a number"),
    ] {
        assert!(manifest::parse(&bad).is_err(), "{why} should be refused");
    }
    let empty_icon = manifest::parse(&format!("{V2}capabilities = [\"library\"]\nicon = \" \"\n")).unwrap();
    assert_eq!(empty_icon.icon, None);
}

#[test]
fn newer_contract_loads_with_an_error_and_never_runs() {
    // Fields in shapes this Lodestar can't read don't hide why it can't run it.
    let three = manifest::parse(
        "contract = 3\nid = \"n\"\nname = \"New\"\nexec = 5\ncapabilities = \"everything\"\nnew_rule = true\n",
    )
    .unwrap();
    assert_eq!(three.name, "New");
    assert!(manifest::parse("contract = 3\nid = \"Bad Id\"\n").is_err(), "the id still names the folder");
    assert_eq!(three.contract, 3);
    let e = manifest::contract_error(&three).unwrap();
    assert_eq!(e, "Needs a newer Lodestar: it was written for add-on contract 3, this Lodestar speaks up to 2");

    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("ran");
    let dir =
        make_addon(&tmp.path().join("data/addons"), "future", "library", 5, &format!("touch '{}'", marker.display()));
    std::fs::write(dir.join("addon.toml"), "contract = 3\nid = \"future\"\nname = \"Future\"\nexec = \"main.sh\"\n")
        .unwrap();
    let m = manager(tmp.path());
    let info = m.get("future").unwrap();
    assert!(!info.is_usable());
    assert!(info.error.as_deref().unwrap().starts_with("Needs a newer Lodestar"), "{:?}", info.error);
    assert_eq!(info.manifest.name, "Future", "the manifest is still read, so the card can name it");
    let err = m.call("future", "list", serde_json::json!({}), &enabled(&["future"])).unwrap_err();
    assert!(err.to_string().contains("newer Lodestar"), "{err}");
    assert!(!marker.exists());
    assert!(m.enabled_with("library", &enabled(&["future"])).is_empty());
    assert!(registry::registered("future").unwrap().broken);
    // It can still be installed (from a folder or a .zip): it shows, and is never run.
    let src = tmp.path().join("src/future2");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("addon.toml"),
        "contract = 3\nid = \"future2\"\nname = \"Future Two\"\nentry = \"main.wasm\"\n",
    )
    .unwrap();
    let mut m = m;
    assert_eq!(m.install_from(&src).unwrap(), "future2");
    assert!(m.get("future2").unwrap().error.as_deref().unwrap().starts_with("Needs a newer Lodestar"));
}

#[test]
fn icons_are_checked_but_never_break_the_addon() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data/addons");
    let toml = |icon: &str| {
        format!("{}icon = \"{icon}\"\n", V2.replace("\"v2\"", "\"ic\"") + "capabilities = [\"library\"]\n")
    };
    let dir = make_addon(&root, "ic", "library", 5, "echo '{\"games\":[]}'");
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 64]].concat();
    type Case<'a> = (&'a str, &'a dyn Fn(), Option<&'a str>);
    let cases: [Case; 6] = [
        ("icon.png", &|| std::fs::write(dir.join("icon.png"), &png).unwrap(), None),
        (
            "icon.svg",
            &|| {
                std::fs::write(
                    dir.join("icon.svg"),
                    "\u{feff}<?xml version=\"1.0\"?>\n<!-- c -->\n<!DOCTYPE svg>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
                )
                .unwrap()
            },
            None,
        ),
        ("missing.png", &|| {}, Some("not found")),
        ("text.png", &|| std::fs::write(dir.join("text.png"), "hello").unwrap(), Some("not a PNG or SVG")),
        (
            "big.png",
            &|| std::fs::write(dir.join("big.png"), [png.clone(), vec![0u8; 512 * 1024]].concat()).unwrap(),
            Some("larger than 512 KB"),
        ),
        ("link.png", &|| std::os::unix::fs::symlink("/etc/hostname", dir.join("link.png")).unwrap(), Some("outside")),
    ];
    for (icon, prepare, want) in cases {
        prepare();
        std::fs::write(dir.join("addon.toml"), toml(icon)).unwrap();
        let m = manager(tmp.path());
        let info = m.get("ic").unwrap();
        assert!(info.is_usable(), "{icon}: a bad icon is not a broken add-on ({:?})", info.error);
        match want {
            None => {
                assert_eq!(info.icon_path.as_deref(), Some(dir.join(icon).canonicalize().unwrap().as_path()), "{icon}");
                assert_eq!(info.icon_note, None, "{icon}");
                assert_eq!(registry::registered("ic").unwrap().icon_path, info.icon_path);
            }
            Some(w) => {
                assert!(info.icon_path.is_none(), "{icon}");
                assert!(info.icon_note.as_deref().unwrap().contains(w), "{icon}: {:?}", info.icon_note);
            }
        }
    }
    assert!(manifest::is_png_or_svg(b"\x89PNG\r\n\x1a\nxxxx"));
    assert!(manifest::is_png_or_svg(b"  <svg viewBox=\"0 0 1 1\">"));
    assert!(manifest::is_png_or_svg(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><svg>"));
    assert!(!manifest::is_png_or_svg(b"<html><svg>"));
    assert!(!manifest::is_png_or_svg(b"GIF89a"));
    assert!(!manifest::is_png_or_svg(b""));
}

#[test]
fn setid_executables_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_addon(tmp.path(), "suid", "library", 5, "echo {}");
    std::fs::set_permissions(dir.join("main.sh"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    let err = manifest::resolve_exec(&dir, "main.sh").unwrap_err().to_string();
    assert!(err.contains("setuid"), "{err}");
    std::fs::set_permissions(dir.join("main.sh"), std::fs::Permissions::from_mode(0o2755)).unwrap();
    assert!(manifest::resolve_exec(&dir, "main.sh").is_err());
    std::fs::set_permissions(dir.join("main.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(manifest::resolve_exec(&dir, "main.sh").is_ok());
    assert!(manifest::is_setid(0o4755) && manifest::is_setid(0o2755) && !manifest::is_setid(0o1755));
}

#[test]
fn enabled_with_goes_by_capability() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data/addons");
    make_addon(&root, "lib1", "library", 5, "echo {}");
    make_addon(&root, "meta1", "metadata", 5, "echo {}");
    let both = make_addon(&root, "both", "library", 5, "echo {}");
    std::fs::write(
        both.join("addon.toml"),
        "contract = 2\nid = \"both\"\nexec = \"main.sh\"\ncapabilities = [\"library\", \"metadata\", \"install\"]\n",
    )
    .unwrap();
    let m = manager(tmp.path());
    let ids = |v: Vec<&AddonInfo>| v.iter().map(|a| a.manifest.id.clone()).collect::<Vec<_>>();
    let cfg = enabled(&["lib1", "meta1", "both"]);
    assert_eq!(ids(m.enabled_with("library", &cfg)), ["both", "lib1"]);
    assert_eq!(ids(m.enabled_with("metadata", &cfg)), ["both", "meta1"]);
    assert_eq!(ids(m.enabled_with("install", &cfg)), ["both"]);
    assert_eq!(ids(m.enabled_with("library", &enabled(&["meta1"]))), Vec::<String>::new());
    // One add-on can both list games and describe them.
    let r = registry::registered("both").unwrap();
    assert_eq!(r.capabilities, ["library", "metadata", "install"]);
    assert!(r.offers_install && !r.broken);
    assert!(!registry::registered("lib1").unwrap().capabilities.is_empty());
    assert_eq!(registry::registered("nope"), None);
}

#[test]
fn contract_is_passed_to_the_addon() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_addon(&tmp.path().join("src"), "c2", "library", 5, "printf '{\"c\":\"%s\"}' \"$LODESTAR_CONTRACT\"");
    std::fs::write(
        dir.join("addon.toml"),
        "contract = 2\nid = \"c2\"\nexec = \"main.sh\"\ncapabilities = [\"library\"]\n",
    )
    .unwrap();
    let mut m = manager(tmp.path());
    m.install_from(&dir).unwrap();
    let r = m.call("c2", "list", serde_json::json!({}), &enabled(&["c2"])).unwrap();
    assert_eq!(r["c"], "2");
    let spec = m.direct_launch(m.get("c2").unwrap(), "g", &enabled(&["c2"])).unwrap();
    let LaunchSpec::Command { env, .. } = spec else { panic!() };
    assert!(env.contains(&("LODESTAR_CONTRACT".into(), "2".into())));
}

// ----- registry: labels, icons and group keys of add-on games -----

fn addon_game(source_id: &str, label: Option<&str>) -> crate::model::Game {
    crate::model::Game {
        source: Source::Addon,
        source_id: source_id.into(),
        source_label: label.map(str::to_string),
        ..crate::model::Game::blank("G")
    }
}

#[test]
fn addon_games_carry_their_addons_label_and_key() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data/addons");
    let dir = make_addon(&root, "reg-store", "library", 5, "echo {}");
    std::fs::write(
        dir.join("addon.toml"),
        "contract = 2\nid = \"reg-store\"\nname = \"Store for Lodestar\"\nexec = \"main.sh\"\ncapabilities = [\"library\"]\n\
         [library]\nlabel = \"Reg Store\"\n",
    )
    .unwrap();
    let mut m = manager(tmp.path());
    assert_eq!(registry::registered("reg-store").unwrap().label, "Reg Store");

    // A row scanned by this version carries the label; it wins over the registry's.
    let g = addon_game("reg-store:1", Some("Reg Store"));
    assert_eq!(g.source_name(), "Reg Store");
    assert_eq!(g.source_group_key(), "addon:reg-store");
    assert_eq!(source_label(&g), Some("Reg Store"));
    assert_eq!(registry::group_label("addon:reg-store"), Some("Reg Store"));
    assert!(
        registry::is_group_key("addon:reg-store")
            && !registry::is_group_key("addon:Bad")
            && !registry::is_group_key("steam")
    );
    // Characters that show nothing or turn the text around never reach the label.
    let odd = addon_game("reg-store:3", Some("\u{202e}Reg\u{200b} Store\u{7}"));
    assert_eq!(source_label(&odd), Some("Reg Store"));
    let m2 = super::manifest::parse(
        "contract = 2\nid = \"odd\"\nname = \"Odd\"\nexec = \"main.sh\"\ncapabilities = [\"library\"]\n\
         [library]\nlabel = \"\u{2067}DL\u{200f}site\u{2069}\"\n",
    )
    .unwrap();
    assert_eq!(m2.label(), "DLsite");
    // A row from before labels were stored: the installed add-on's label.
    let old = addon_game("reg-store:2", None);
    assert_eq!(old.source_name(), "Reg Store");
    // Another add-on's game is its own group, labelled by its own row.
    let other = addon_game("other-store:9", Some("Other"));
    assert_eq!(other.source_name(), "Other");
    assert_eq!(other.source_group_key(), "addon:other-store");
    assert_eq!(registry::group_label("addon:other-store"), Some("Other"), "learnt from the game's row");
    assert_eq!(registry::group_label("addon:never-seen"), Some("never-seen"));
    assert_eq!(registry::group_label("steam"), None);
    // Not an add-on game: nothing changes.
    let steam = crate::model::Game { source: Source::Steam, source_id: "10".into(), ..crate::model::Game::blank("S") };
    assert_eq!(source_label(&steam), None);
    assert_eq!(steam.source_name(), "Steam");
    assert_eq!(steam.source_group_key(), "steam");
    // The plain "addon" of an older smart collection or saved filter still means every add-on's games.
    assert!(registry::source_key_matches("addon", &g) && registry::source_key_matches("addon", &other));
    assert!(
        registry::source_key_matches("addon:reg-store", &g) && !registry::source_key_matches("addon:reg-store", &other)
    );
    assert!(!registry::source_key_matches("addon", &steam) && registry::source_key_matches("steam", &steam));
    assert_eq!(source_icon_path(&steam), None);
    // An add-on game whose id can't be read falls back to the plain source.
    let odd = addon_game("noid", None);
    assert_eq!(odd.source_name(), "Add-on");
    assert_eq!(odd.source_group_key(), "addon");
    // Interned texts are shared.
    assert!(std::ptr::eq(registry::intern("Reg Store"), registry::intern("Reg Store")));

    // Removed add-on: its games keep their stored label; the group key stays stable.
    m.remove("reg-store").unwrap();
    assert_eq!(registry::registered("reg-store"), None);
    assert_eq!(g.source_name(), "Reg Store");
    assert_eq!(registry::group_label("addon:reg-store"), Some("Reg Store"), "remembered from the rows");
    assert_eq!(old.source_name(), "Reg Store", "remembered from the other row");
}

#[test]
fn scanner_sets_the_source_label() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    m.install_from(&fixtures().join("fixture-library")).unwrap();
    let games = crate::scan::addons::scan(&scan_ctx(tmp.path(), enabled(&["fixture-library"]))).unwrap();
    assert!(
        games.iter().all(|g| g.source_label.as_deref() == Some("Fixture Library")),
        "a contract 1 add-on's label is its name"
    );
    let dir = make_addon(
        &tmp.path().join("src"),
        "labelled",
        "library",
        5,
        "echo '{\"games\":[{\"id\":\"1\",\"name\":\"One\"}]}'",
    );
    std::fs::write(
        dir.join("addon.toml"),
        "contract = 2\nid = \"labelled\"\nexec = \"main.sh\"\ncapabilities = [\"library\"]\n[library]\nlabel = \"My Shop\"\n",
    )
    .unwrap();
    m.install_from(&dir).unwrap();
    let games = crate::scan::addons::scan(&scan_ctx(tmp.path(), enabled(&["labelled"]))).unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].source_label.as_deref(), Some("My Shop"));
}

// ----- install / remove -----

#[test]
fn install_from_folder_copies_keeps_exec_bit_and_never_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("ran");
    let script = format!("touch '{}'\necho '{{}}'", marker.display());
    let mut m = installed(tmp.path(), "inst", "library", 5, &script);
    assert!(!marker.exists(), "install must never run the add-on");
    let info = m.get("inst").unwrap().clone();
    assert_eq!(info.dir, tmp.path().join("data/addons/inst"));
    let mode = std::fs::metadata(info.dir.join("main.sh")).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "executable bit kept");
    assert!(info.is_usable());

    // Updating the same add-on works; a different add-on with the same id is refused.
    let src = tmp.path().join("src/inst");
    std::fs::write(src.join("extra.txt"), "v2").unwrap();
    m.install_from(&src).unwrap();
    assert!(tmp.path().join("data/addons/inst/extra.txt").exists());
    let other = tmp.path().join("other");
    make_addon(&other, "inst", "library", 5, "echo {}");
    std::fs::write(other.join("inst/addon.toml"), "id = \"inst\"\nname = \"Impostor\"\nexec = \"main.sh\"\n").unwrap();
    let err = m.install_from(&other.join("inst")).unwrap_err().to_string();
    assert!(err.contains("remove it first"), "{err}");
    // Installing the installed folder itself is refused.
    assert!(m.install_from(&info.dir).is_err());
    // A folder wrapping exactly one add-on folder is accepted (like an unpacked zip).
    let wrapped = tmp.path().join("wrapped");
    make_addon(&wrapped, "wrapped-one", "metadata", 5, "echo {}");
    assert_eq!(m.install_from(&wrapped).unwrap(), "wrapped-one");
    assert!(!marker.exists());
    assert_eq!(m.list().len(), 2);
    // No work folders left behind.
    let hidden = std::fs::read_dir(m.addons_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .count();
    assert_eq!(hidden, 0);

    m.remove("inst").unwrap();
    assert!(m.get("inst").is_none());
    assert!(!tmp.path().join("data/addons/inst").exists());
    assert!(m.remove("inst").is_err());
    assert!(m.remove("../src").is_err(), "ids with paths are refused");
    assert!(src.exists());
}

#[test]
fn install_refuses_symlinks_out_of_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_addon(&tmp.path().join("src"), "linky", "library", 5, "echo {}");
    std::fs::write(tmp.path().join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(tmp.path().join("secret"), dir.join("leak")).unwrap();
    let mut m = manager(tmp.path());
    let err = m.install_from(&dir).unwrap_err().to_string();
    assert!(err.contains("outside"), "{err}");
    assert!(!tmp.path().join("data/addons/linky").exists());
    // A link to a file inside is copied as a file.
    std::fs::remove_file(dir.join("leak")).unwrap();
    std::fs::write(dir.join("readme"), "r").unwrap();
    std::os::unix::fs::symlink("readme", dir.join("readme-link")).unwrap();
    m.install_from(&dir).unwrap();
    let copied = tmp.path().join("data/addons/linky/readme-link");
    assert!(!std::fs::symlink_metadata(&copied).unwrap().file_type().is_symlink());
}

#[test]
fn install_fixture_with_nested_exec() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    assert_eq!(m.install_from(&fixtures().join("fixture-library")).unwrap(), "fixture-library");
    let info = m.get("fixture-library").unwrap();
    assert!(info.is_usable(), "{:?}", info.error);
    assert!(info.exec_path.as_ref().unwrap().ends_with("bin/run.sh"));
    assert_eq!(info.manifest.permissions, vec!["reads its own folder".to_string()]);
}

/// Minimal zip writer (stored entries) so the test needs no `zip` program.
fn write_zip(path: &Path, entries: &[(&str, &[u8], u32)]) {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    let mut out = vec![];
    let mut central = vec![];
    for (name, data, mode) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let n = name.len() as u16;
        let len = data.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        for v in [20u16, 0, 0, 0, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&(0x0300u16 | 20).to_le_bytes()); // made by: Unix
        for v in [20u16, 0, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&n.to_le_bytes());
        for v in [0u16, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    for v in [0u16, 0, count, count] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    std::fs::write(path, out).unwrap();
}

#[test]
fn install_from_zip() {
    if install::which("unzip").is_none() {
        eprintln!("unzip not installed; skipping");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let zip = tmp.path().join("z.zip");
    write_zip(
        &zip,
        &[
            ("zipped/addon.toml", b"id = \"zipped\"\nname = \"Zipped\"\nexec = \"main.sh\"\n", 0o100644),
            ("zipped/main.sh", b"#!/bin/sh\necho '{\"games\":[]}'\n", 0o100755),
        ],
    );
    let mut m = manager(tmp.path());
    assert_eq!(m.install_from(&zip).unwrap(), "zipped");
    let info = m.get("zipped").unwrap();
    assert!(info.is_usable(), "{:?}", info.error);
    let reply = m.call("zipped", "list", serde_json::json!({}), &enabled(&["zipped"])).unwrap();
    assert_eq!(reply["games"], serde_json::json!([]));

    let evil = tmp.path().join("evil.zip");
    write_zip(&evil, &[("../escape/addon.toml", b"id = \"e\"\nexec = \"x\"\n", 0o100644)]);
    assert!(m.install_from(&evil).unwrap_err().to_string().contains("unsafe"));
    assert!(!tmp.path().join("data/escape").exists());
    let hidden = std::fs::read_dir(m.addons_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .count();
    assert_eq!(hidden, 0);
    // Not a zip, not a folder.
    std::fs::write(tmp.path().join("x.txt"), "x").unwrap();
    assert!(m.install_from(&tmp.path().join("x.txt")).is_err());
}

// ----- trust: install record, setuid files, the add-on's environment, its log -----

#[test]
fn install_records_where_the_addon_came_from() {
    let tmp = tempfile::tempdir().unwrap();
    let src = make_addon(&tmp.path().join("src"), "rec", "library", 5, "echo {}");
    let mut m = manager(tmp.path());
    m.install_from(&src).unwrap();
    let info = m.get("rec").unwrap();
    let r = info.install.clone().expect("install.toml written");
    assert_eq!(r.origin, src.to_string_lossy());
    assert_eq!(r.kind, "folder");
    assert_eq!(r.lodestar, env!("CARGO_PKG_VERSION"));
    assert_eq!(r.date.len(), 10, "{}", r.date);
    assert!(r.date.starts_with("20"));
    assert_eq!(r.origin_short(), r.origin);
    assert!(info.dir.join(install::RECORD_FILE).is_file());
    // A folder put there by hand has no record.
    make_addon(&tmp.path().join("data/addons"), "byhand", "library", 5, "echo {}");
    m.refresh();
    assert_eq!(m.get("byhand").unwrap().install, None);
    let zip =
        install::Record { origin: "/home/me/Downloads/thing.zip".into(), kind: "zip".into(), ..Default::default() };
    assert_eq!(zip.origin_short(), "thing.zip");
    assert_eq!(install::Record::read(tmp.path()), None);
}

#[test]
fn install_refuses_setid_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_addon(&tmp.path().join("src"), "sid", "library", 5, "echo {}");
    std::fs::write(dir.join("helper"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(dir.join("helper"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    let mut m = manager(tmp.path());
    let err = m.install_from(&dir).unwrap_err().to_string();
    assert!(err.contains("helper") && err.contains("setuid"), "{err}");
    assert!(!tmp.path().join("data/addons/sid").exists());
    std::fs::set_permissions(dir.join("helper"), std::fs::Permissions::from_mode(0o755)).unwrap();
    m.install_from(&dir).unwrap();
    // Set after the install: the add-on is refused at the next refresh.
    let installed = tmp.path().join("data/addons/sid/main.sh");
    std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o2755)).unwrap();
    m.refresh();
    assert!(m.get("sid").unwrap().error.as_deref().unwrap().contains("setgid"));
}

#[test]
fn lodestar_test_variables_are_kept_from_addons() {
    use std::ffi::OsString;
    let mut cmd = std::process::Command::new("sh");
    let vars =
        ["LODESTAR_HOME", "LODESTAR_DESKTOP_KEYS", "LODESTAR_IDLE_PROBE", "LODESTAR_VERSION", "PATH", "LODESTARX"]
            .map(OsString::from);
    run::strip_internal_env(&mut cmd, vars.into_iter());
    let removed: Vec<String> =
        cmd.get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    assert_eq!(removed, ["LODESTAR_DESKTOP_KEYS", "LODESTAR_HOME", "LODESTAR_IDLE_PROBE"]);
    for k in run::ADDON_ENV {
        assert!(!run::is_internal_var(std::ffi::OsStr::new(k)), "{k} is the add-on's own");
    }
    assert!(run::is_internal_var(std::ffi::OsStr::new("LODESTAR_FAKE_BATTERY")));
    assert!(!run::is_internal_var(std::ffi::OsStr::new("HOME")));
    // End to end: the add-on sees its own variables and not a test hook put in Lodestar's environment.
    let tmp = tempfile::tempdir().unwrap();
    let script =
        "printf '{\"home\":\"%s\",\"id\":\"%s\"}' \"${LODESTAR_TEST_ADDON_PROBE:-unset}\" \"$LODESTAR_ADDON_ID\"";
    let m = installed(tmp.path(), "envs", "library", 5, script);
    // SAFETY: tests only; a variable of Lodestar's naming that nothing reads.
    unsafe { std::env::set_var("LODESTAR_TEST_ADDON_PROBE", "not-for-addons") };
    let r = m.call("envs", "list", serde_json::json!({}), &enabled(&["envs"])).unwrap();
    unsafe { std::env::remove_var("LODESTAR_TEST_ADDON_PROBE") };
    assert_eq!(r["home"], "unset");
    assert_eq!(r["id"], "envs");
}

/// Text in any language is cut at a line (never inside a character), also past the limit.
#[test]
fn addon_log_cuts_between_characters() {
    let tmp = tempfile::tempdir().unwrap();
    // 4 + 3 × 9 bytes a line: the limit falls inside a character for most line counts.
    let m = installed(
        tmp.path(),
        "kanji",
        "library",
        10,
        "i=0; while [ $i -lt 4000 ]; do printf 'n %d 東方紅魔郷東方紅魔郷\\n' $i >&2; i=$((i+1)); done; \
         printf '\\377\\376 bad bytes\\n' >&2; echo '{}'",
    );
    m.call("kanji", "list", serde_json::json!({}), &enabled(&["kanji"])).unwrap();
    m.call("kanji", "list", serde_json::json!({}), &enabled(&["kanji"])).unwrap();
    let log = run::kept_log("kanji").unwrap();
    assert!(log.len() <= run::MAX_KEPT_LOG);
    assert!(log.starts_with("n "), "{:?}", &log[..20]);
    assert!(log.ends_with("bad bytes\n"));
}

#[test]
fn addon_log_keeps_the_newest_text() {
    let tmp = tempfile::tempdir().unwrap();
    let m = installed(tmp.path(), "logger", "library", 5, "echo 'first line' >&2\necho 'second line' >&2\necho '{}'");
    assert_eq!(run::kept_log("logger"), None);
    m.call("logger", "list", serde_json::json!({}), &enabled(&["logger"])).unwrap();
    assert_eq!(run::kept_log("logger").as_deref(), Some("first line\nsecond line\n"));
    m.call("logger", "list", serde_json::json!({}), &enabled(&["logger"])).unwrap();
    assert_eq!(run::kept_log("logger").unwrap().lines().count(), 4, "calls add up");
    // Past 64 KB the oldest lines go, whole lines at a time.
    let m2 = installed(
        &tmp.path().join("2"),
        "chatty",
        "library",
        10,
        "i=0; while [ $i -lt 3000 ]; do printf 'line %05d is thirty characters long\\n' $i >&2; i=$((i+1)); done; echo '{}'",
    );
    m2.call("chatty", "list", serde_json::json!({}), &enabled(&["chatty"])).unwrap();
    let log = run::kept_log("chatty").unwrap();
    assert!(log.len() <= run::MAX_KEPT_LOG, "{}", log.len());
    assert!(log.starts_with("line "), "cut at a line: {:?}", &log[..20]);
    assert!(log.ends_with("line 02999 is thirty characters long\n"));
    assert!(!log.contains("line 00000"));
    run::forget_log("chatty");
    assert_eq!(run::kept_log("chatty"), None);
}

// ----- calls -----

#[test]
fn call_passes_env_settings_request_and_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    m.install_from(&fixtures().join("fixture-library")).unwrap();
    let mut cfg = enabled(&["fixture-library"]);
    cfg.settings.entry("fixture-library".into()).or_default().insert("region".into(), "us".into());
    let r = m.call("fixture-library", "env", serde_json::json!({"hello": 1}), &cfg).unwrap();
    let dir = m.get("fixture-library").unwrap().dir.clone();
    assert_eq!(r["id"], "fixture-library");
    assert_eq!(r["cmd"], "env");
    assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(r["contract"], "1", "a manifest without `contract` is contract 1");
    assert_eq!(r["dir"], dir.to_string_lossy().as_ref());
    assert_eq!(r["pwd"], std::fs::canonicalize(&dir).unwrap().to_string_lossy().as_ref());
    assert_eq!(r["settings"], serde_json::json!({"token": "default-token", "region": "us"}));
    assert_eq!(r["request"], serde_json::json!({"hello": 1}));
    let data = PathBuf::from(r["data"].as_str().unwrap());
    assert_eq!(data, tmp.path().join("data/addon-data/fixture-library"));
    assert!(data.is_dir(), "data folder is created");
    assert!(m.last_error("fixture-library").is_none());

    // Unknown command → the add-on's {"error"} with exit 2.
    let err = m.call("fixture-library", "bogus", serde_json::json!({}), &cfg).unwrap_err().to_string();
    assert!(err.contains("unknown command bogus"), "{err}");
    assert!(m.last_error("fixture-library").unwrap().contains("unknown command"));
}

#[test]
fn disabled_and_missing_addons_are_not_run() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("ran");
    let m = installed(tmp.path(), "off", "library", 5, &format!("touch '{}'\necho '{{}}'", marker.display()));
    assert!(
        m.call("off", "list", serde_json::json!({}), &AddonsConfig::default())
            .unwrap_err()
            .to_string()
            .contains("disabled")
    );
    assert!(m.call("nope", "list", serde_json::json!({}), &enabled(&["nope"])).is_err());
    assert!(m.call("off", "../x", serde_json::json!({}), &enabled(&["off"])).is_err());
    assert!(!marker.exists());
    // Enabled: runs.
    m.call("off", "list", serde_json::json!({}), &enabled(&["off"])).unwrap();
    assert!(marker.exists());
}

#[test]
fn no_launch_refuses_launching_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("ran");
    let mut m =
        installed(tmp.path(), "nl", "library", 5, &format!("touch '{}'\necho '{{\"ok\":true}}'", marker.display()));
    m.set_no_launch(true);
    let cfg = enabled(&["nl"]);
    for c in ["install", "uninstall", "launch"] {
        assert!(m.call("nl", c, serde_json::json!({"id": "g"}), &cfg).is_err(), "{c}");
    }
    assert!(m.game_command("nl", "install", "g", &cfg).is_err());
    assert!(!marker.exists());
    m.set_no_launch(false);
    m.game_command("nl", "install", "g", &cfg).unwrap();
    assert!(marker.exists());
}

#[test]
fn timeout_kills_the_process_group() {
    let tmp = tempfile::tempdir().unwrap();
    let pids = tmp.path().join("pids");
    // A background child plus a foreground sleep: both must be gone after the timeout.
    let script = format!("sleep 30 &\necho $! > '{p}'\necho $$ >> '{p}'\nsleep 30\necho '{{}}'", p = pids.display());
    let m = installed(tmp.path(), "slow", "library", 1, &script);
    let t = Instant::now();
    let err = m.call("slow", "list", serde_json::json!({}), &enabled(&["slow"])).unwrap_err().to_string();
    let took = t.elapsed();
    assert!(err.contains("timed out"), "{err}");
    assert!(took < Duration::from_secs(5), "took {took:?}");
    std::thread::sleep(Duration::from_millis(100));
    let text = std::fs::read_to_string(&pids).unwrap();
    for pid in text.split_whitespace() {
        let pid: i32 = pid.parse().unwrap();
        // SAFETY: signal 0 only checks whether the process exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        // A zombie would still answer; the stat file tells the state.
        let zombie = crate::procfs::read_stat(pid).is_none_or(|p| p.zombie);
        assert!(!alive || zombie, "process {pid} survived the timeout");
    }
    assert!(m.last_error("slow").unwrap().contains("timed out"));
}

#[test]
fn big_output_is_capped() {
    let tmp = tempfile::tempdir().unwrap();
    // 9 MB of output, more than the 8 MB cap.
    let m = installed(tmp.path(), "big", "library", 10, "head -c 9000000 /dev/zero | tr '\\0' 'a'");
    let t = Instant::now();
    let err = m.call("big", "list", serde_json::json!({}), &enabled(&["big"])).unwrap_err().to_string();
    assert!(err.contains("larger than 8 MB"), "{err}");
    assert!(t.elapsed() < Duration::from_secs(5));
    // Just under the cap is fine (a JSON string of ~7 MB).
    let m = installed(
        &tmp.path().join("2"),
        "big2",
        "library",
        10,
        "printf '{\"x\":\"'; head -c 7000000 /dev/zero | tr '\\0' 'a'; printf '\"}'",
    );
    let r = m.call("big2", "list", serde_json::json!({}), &enabled(&["big2"])).unwrap();
    assert_eq!(r["x"].as_str().unwrap().len(), 7_000_000);
}

#[test]
fn bad_replies_are_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let cases = [
        ("notjson", "echo 'this is not json'", "not valid JSON"),
        ("empty", "true", "no reply"),
        ("array", "echo '[1,2]'", "not a JSON object"),
        ("err", "echo '{\"error\":\"login needed\"}'", "login needed"),
        ("crash", "echo 'boom: missing tool' >&2; exit 3", "boom: missing tool"),
        ("noread", "exec 0<&-; echo '{}'", ""),
    ];
    for (id, script, want) in cases {
        let m = installed(&tmp.path().join(id), id, "library", 5, script);
        let r = m.call(id, "list", serde_json::json!({"big": "x".repeat(200_000)}), &enabled(&[id]));
        if want.is_empty() {
            assert!(r.is_ok(), "{id}: {r:?}");
        } else {
            let e = r.unwrap_err().to_string();
            assert!(e.contains(want), "{id}: {e}");
        }
    }
}

// ----- scanner -----

fn scan_ctx(tmp: &Path, cfg: AddonsConfig) -> crate::scan::ScanContext {
    crate::scan::ScanContext {
        home: tmp.join("home"),
        xdg_data_dirs: vec![],
        xdg_cache_home: None,
        config: Default::default(),
        data_dir: tmp.join("data"),
        addons: cfg,
        emulation: crate::config::EmulationConfig::detect_nothing(),
        steam_names: Default::default(),
        part_errors: Default::default(),
    }
}

#[test]
fn scanner_maps_list_replies() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    m.install_from(&fixtures().join("fixture-library")).unwrap();
    let dir = m.get("fixture-library").unwrap().dir.clone();
    let games = crate::scan::addons::scan(&scan_ctx(tmp.path(), enabled(&["fixture-library"]))).unwrap();
    let names: Vec<&str> = games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Alpha Quest", "Numbered", "Beta Direct", "Relative Program"]);
    assert!(games.iter().all(|g| g.source == Source::Addon));

    let a = &games[0];
    assert_eq!(a.source_id, "fixture-library:alpha");
    assert_eq!(
        a.launch,
        Some(LaunchSpec::Command {
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 1".into()],
            cwd: Some("/tmp".into()),
            env: vec![("FOO".into(), "bar".into())],
        })
    );
    assert_eq!(a.art.cover.as_deref(), Some(dir.join("art/cover.png").as_path()));
    assert!(a.art.hero.is_none(), "URLs aren't downloaded by a scan");
    assert!(a.art.logo.is_none(), "missing files are dropped");
    assert_eq!(a.playtime_secs, Some(3600));
    assert_eq!(a.last_played, Some(1767225600));
    assert_eq!(a.size_bytes, Some(1000));
    assert_eq!(a.meta.genres, ["RPG", "Action"]);
    assert_eq!(a.meta.developer.as_deref(), Some("Dev A"));
    assert_eq!(a.meta.release_year, Some(2024));
    assert_eq!(a.platform.as_deref(), Some("linux"));
    // Its time to beat, in hours, credited to the add-on.
    let t = a.meta.time_to_beat.as_ref().unwrap();
    assert_eq!((t.main, t.extra, t.complete), (Some(9000), None, Some(36000)));
    assert_eq!(t.source.as_deref(), Some("Fixture Library"));

    let n = &games[1];
    assert_eq!(n.source_id, "fixture-library:42");
    assert_eq!(n.meta.time_to_beat.as_ref().and_then(|t| t.source.as_deref()), Some("HowLongToBeat"));
    assert!(!n.installed);
    assert_eq!(n.launch, Some(LaunchSpec::Url("fixture://launch/42".into())));

    // No launch: the add-on runs as the game, secrets left out of the stored env.
    let b = &games[2];
    assert!(b.installed);
    let Some(LaunchSpec::Command { program, args, cwd, env }) = &b.launch else { panic!("{:?}", b.launch) };
    assert!(program.ends_with("bin/run.sh"));
    assert_eq!(args, &["launch", "beta"]);
    assert_eq!(cwd.as_deref(), Some(dir.as_path()));
    assert!(env.contains(&("LODESTAR_ADDON_LAUNCH".into(), "1".into())));
    let settings = &env.iter().find(|(k, _)| k == "LODESTAR_ADDON_SETTINGS").unwrap().1;
    assert!(!settings.contains("default-token"), "{settings}");
    assert!(settings.contains("region"));

    let r = &games[3];
    let Some(LaunchSpec::Command { program, .. }) = &r.launch else { panic!() };
    assert_eq!(program, &dir.join("./bin/game.sh").to_string_lossy());
    assert!(r.art.cover.is_none());
    assert_eq!(r.meta.release_year, None, "absurd years are dropped");
}

#[test]
fn scanner_tolerates_one_failing_addon_but_not_all() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let mut m = manager(tmp.path());
    for (id, script) in [
        ("lib-ok", r#"echo '{"games":[{"id":"1","name":"Fine Game"}]}'"#),
        ("lib-bad", "echo nope"),
        ("lib-slow", "sleep 30"),
    ] {
        m.install_from(&make_addon(&src, id, "library", 1, script)).unwrap();
    }
    m.install_from(&make_addon(&src, "meta-only", "metadata", 1, "echo '{\"games\":[{\"id\":\"x\",\"name\":\"X\"}]}'"))
        .unwrap();

    // Nothing enabled → nothing run, no error.
    assert!(crate::scan::addons::scan(&scan_ctx(tmp.path(), AddonsConfig::default())).unwrap().is_empty());

    let t = Instant::now();
    let games =
        crate::scan::addons::scan(&scan_ctx(tmp.path(), enabled(&["lib-ok", "lib-bad", "lib-slow", "meta-only"])))
            .unwrap();
    assert!(t.elapsed() < Duration::from_secs(4), "add-ons run in parallel");
    assert_eq!(games.len(), 1, "metadata add-ons aren't asked for games");
    assert_eq!(games[0].source_id, "lib-ok:1");
    assert!(m.last_error("lib-bad").unwrap().contains("JSON"));
    assert!(m.last_error("lib-slow").unwrap().contains("timed out"));
    assert!(m.last_error("lib-ok").is_none());
    m.refresh();
    assert!(m.get("lib-bad").unwrap().last_error.is_some(), "refresh picks up the scan's errors");

    let err = crate::scan::addons::scan(&scan_ctx(tmp.path(), enabled(&["lib-bad", "lib-slow"]))).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("lib-bad name") && msg.contains("lib-slow name"), "{msg}");
}

#[test]
fn example_addons_work() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    assert_eq!(m.install_from(&examples().join("example-library")).unwrap(), "example-library");
    assert_eq!(m.install_from(&examples().join("example-metadata")).unwrap(), "example-metadata");
    let mut cfg = enabled(&["example-library", "example-metadata"]);
    cfg.settings.entry("example-library".into()).or_default().insert("prefix".into(), "Demo".into());

    let games = crate::scan::addons::scan(&scan_ctx(tmp.path(), cfg.clone())).unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].name, "Demo Tiny Game");
    assert_eq!(
        games[0].launch,
        Some(LaunchSpec::Command {
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 2".into()],
            cwd: None,
            env: vec![]
        })
    );
    assert!(games[0].art.cover.is_some());
    // The second game is started through the add-on itself.
    let Some(LaunchSpec::Command { args, .. }) = &games[1].launch else { panic!() };
    assert_eq!(args, &["launch", "tiny-two"]);
    cfg.settings.get_mut("example-library").unwrap().insert("show_second".into(), "false".into());
    assert_eq!(crate::scan::addons::scan(&scan_ctx(tmp.path(), cfg.clone())).unwrap().len(), 1);

    // Protocol launch: the add-on says what to run (nothing is started here).
    let spec = m.resolve_launch("example-library", "tiny-one", &cfg).unwrap();
    assert!(matches!(spec, Some(LaunchSpec::Command { ref program, .. }) if program == "sh"));

    // Metadata add-on.
    let found = metadata::lookup(&m, &cfg, "Celeste", None, None).unwrap();
    assert_eq!(found.addon, "example-metadata");
    assert_eq!(found.meta.developer.as_deref(), Some("Example Studio"));
    assert_eq!(found.meta.genres, ["Adventure", "Demo"]);
    assert_eq!(found.meta.release_year, Some(2026));
    // Disabled → not asked.
    assert!(metadata::lookup(&m, &enabled(&["example-library"]), "Celeste", None, None).is_none());
}

#[test]
fn example_full_addon_works() {
    let tmp = tempfile::tempdir().unwrap();
    let mut m = manager(tmp.path());
    assert_eq!(m.install_from(&examples().join("example-full")).unwrap(), "example-full");
    let info = m.get("example-full").unwrap();
    assert!(info.is_usable(), "{:?}", info.error);
    let man = &info.manifest;
    assert_eq!(man.contract, 2);
    assert_eq!(man.capabilities, ["library", "metadata", "actions"]);
    assert_eq!(man.label(), "Demo Store");
    let acts: Vec<(&str, &str)> = man.actions.iter().map(|a| (a.id.as_str(), a.scope.as_str())).collect();
    assert_eq!(acts, [("open-page", "game"), ("hello", "addon")]);
    assert!(!man.offers_install(), "no `install` capability: no Install / Uninstall buttons");
    assert!(man.homepage_url().is_some());
    assert!(info.icon_path.as_ref().is_some_and(|p| p.ends_with("icon.svg")), "{:?}", info.icon_note);
    assert_eq!(info.install.as_ref().map(|r| r.kind.as_str()), Some("folder"));
    let cfg = enabled(&["example-full"]);
    let games = crate::scan::addons::scan(&scan_ctx(tmp.path(), cfg.clone())).unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].name, "Demo Store Game");
    assert!(games.iter().all(|g| g.source_label.as_deref() == Some("Demo Store")));
    assert_eq!(games[0].meta.developer.as_deref(), Some("Demo Studio"));
    assert_eq!(games[0].meta.tags, ["Cosy", "Short", "Relaxing"]);
    assert_eq!(games[0].meta.release_date.as_deref(), Some("2026-03-05"));
    assert_eq!(games[0].meta.release_year, Some(2026));
    assert_eq!(games[0].meta.extra.get("product_code").map(String::as_str), Some("DS-0001"));
    assert_eq!(games[1].meta.release_year, Some(2025), "a month gives the year");
    assert_eq!(games[1].meta.can_install, Some(false));
    let claim = games[0].same_as.as_ref().unwrap();
    assert_eq!(
        (claim.source, claim.service.as_deref(), claim.id.as_str()),
        (Source::Lutris, Some("demo-store"), "store-one")
    );
    assert!(claim.own_launch);
    assert!(games[1].same_as.is_none());
    // Its menu items answer.
    let item = actions::MenuItem {
        addon: "example-full".into(),
        id: "open-page".into(),
        label: "Open on Demo Store".into(),
        game: Some("store-one".into()),
    };
    let out = m.run_action(&item, &cfg).unwrap();
    assert_eq!(out.open_url.as_deref(), Some("https://example.org/demo-store/store-one"));
    let hello = actions::addon_items(m.get("example-full").unwrap(), &cfg).remove(0);
    assert_eq!(m.run_action(&hello, &cfg).unwrap().message.as_deref(), Some("Hello from the example add-on"));
    // Asked about its own game by id: it fills what the list entry left out.
    let own = metadata::fetch_own(&m, &cfg, "example-full", "store-two", "Demo Store Puzzle", false).unwrap().unwrap();
    assert_eq!(own.meta.publisher.as_deref(), Some("Demo Store"));
    assert_eq!(own.meta.tags, ["Puzzle", "Short"]);
    assert!(
        metadata::fetch_own(&m, &cfg, "example-full", "nope", "Nope", false).unwrap().is_none(),
        "an empty answer is none"
    );
    assert!(metadata::fetch_own(&m, &enabled(&[]), "example-full", "store-two", "x", false).is_err(), "switched off");
    assert!(run::kept_log("example-full").unwrap().contains("fetch store-two"));
    let Some(LaunchSpec::Command { args, .. }) = &games[1].launch else { panic!() };
    assert_eq!(args, &["launch", "store-two"]);
    assert!(run::kept_log("example-full").unwrap().contains("contract 2"), "the add-on saw LODESTAR_CONTRACT");
    // A library row made from it names and groups by the add-on, with its icon.
    let g = addon_game("example-full:store-one", Some("Demo Store"));
    assert_eq!(g.source_name(), "Demo Store");
    assert_eq!(g.source_group_key(), "addon:example-full");
    assert_eq!(source_icon_path(&g), info.icon_path);
    assert!(metadata::lookup(&m, &cfg, "Celeste", None, None).is_none(), "it describes only its own games");
}

#[test]
fn contract_2_reply_fields() {
    let v = serde_json::json!({
        "tags": ["Cute", " cute ", "", "Puzzle", "x\u{7}y", "A".repeat(80)],
        "release_date": "2024-03-05",
        "series": "Demo Saga",
        "store_url": "https://shop.example/game/1",
        "links": [
            {"label": "Forum", "url": "https://forum.example/1"},
            {"label": "Bad", "url": "javascript:alert(1)"},
            {"label": "", "url": "https://x.example"},
            {"label": "Spaces", "url": "https://x.example/a b"}
        ],
        "extra": {"rj_code": "RJ01234", "Bad-Key": "x", "circle": "  Team  ", "empty": "", "n": 5},
        "age_rating": "PEGI 18",
        "can_install": false,
        "description_rich": {"format": "markdown", "text": "ignored"}
    });
    let m = metadata::meta_from(&v);
    assert_eq!(
        m.tags,
        ["Cute".to_string(), "Puzzle".into(), format!("{}…", "A".repeat(64))],
        "trimmed, no doubles or control characters, clipped"
    );
    assert_eq!(m.release_date.as_deref(), Some("2024-03-05"));
    assert_eq!(m.release_year, Some(2024), "the year follows the date");
    assert_eq!(m.series.as_deref(), Some("Demo Saga"));
    assert_eq!(m.store_url.as_deref(), Some("https://shop.example/game/1"));
    let links: Vec<(&str, &str)> = m.links.iter().map(|l| (l.name.as_str(), l.url.as_str())).collect();
    assert_eq!(links, [("Forum", "https://forum.example/1")]);
    let extra: Vec<(&str, &str)> = m.extra.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(extra, [("circle", "Team"), ("rj_code", "RJ01234")]);
    assert_eq!(m.age_rating.as_deref(), Some("PEGI 18"));
    assert_eq!(m.can_install, Some(false));

    // A month gives the year only; an explicit release_year wins; nonsense gives nothing.
    for (date, year, want_date, want_year) in [
        ("2023-11", None, None, Some(2023)),
        ("2023-11-30", Some(2020), Some("2023-11-30"), Some(2020)),
        ("2023-13-01", None, None, None),
        ("23-11-01", None, None, None),
        ("1900-01-01", None, None, None),
        ("2023-11-1", None, None, None),
        ("soon", None, None, None),
    ] {
        let mut v = serde_json::json!({ "release_date": date });
        if let Some(y) = year {
            v["release_year"] = y.into();
        }
        let m = metadata::meta_from(&v);
        assert_eq!((m.release_date.as_deref(), m.release_year), (want_date, want_year), "{date}");
    }
    // Caps: 64 tags, 8 links, 32 extra values.
    let many = serde_json::json!({
        "tags": (0..100).map(|i| format!("t{i}")).collect::<Vec<_>>(),
        "links": (0..20).map(|i| serde_json::json!({"label": format!("L{i}"), "url": format!("https://l.example/{i}")})).collect::<Vec<_>>(),
        "extra": (0..50).map(|i| (format!("k{i:02}"), serde_json::Value::from("v"))).collect::<serde_json::Map<_, _>>(),
    });
    let m = metadata::meta_from(&many);
    assert_eq!((m.tags.len(), m.links.len(), m.extra.len()), (64, 8, 32));
    // A time to beat in hours; nonsense times drop only themselves, and none left is none.
    let m = metadata::meta_from(&serde_json::json!({
        "time_to_beat": {"main": "1.5", "extra": -2, "complete": 20000, "source": "  Big\u{7}Data "}
    }));
    let t = m.time_to_beat.unwrap();
    assert_eq!(
        (t.main, t.extra, t.complete, t.source),
        (Some(5400), None, None, None),
        "a control character: no credit"
    );
    for none in [
        serde_json::json!({"time_to_beat": {"main": 0, "extra": "soon"}}),
        serde_json::json!({"time_to_beat": 12}),
        serde_json::json!({"time_to_beat": {"main": f64::MAX}}),
    ] {
        assert_eq!(metadata::meta_from(&none).time_to_beat, None, "{none}");
    }
    let mut m = metadata::meta_from(&serde_json::json!({"time_to_beat": {"main": 2}}));
    metadata::credit(&mut m, "My Add-on");
    assert_eq!(m.time_to_beat.unwrap().source.as_deref(), Some("My Add-on"));
    // IGDB's credit (and its link) is only Lodestar's own lookup's: an add-on gets "add-on".
    let mut m = metadata::meta_from(&serde_json::json!({"time_to_beat": {"main": 2, "source": "igdb"}}));
    assert_eq!(m.time_to_beat.as_ref().unwrap().source, None);
    metadata::credit(&mut m, " IGDB ");
    assert_eq!(m.time_to_beat.unwrap().source, None);
    // A contract 1 reply: nothing new is set.
    let m = metadata::meta_from(&serde_json::json!({"description": "x"}));
    assert!(m.tags.is_empty() && m.store_url.is_none() && m.links.is_empty() && m.extra.is_empty());
    assert!(m.age_rating.is_none() && m.can_install.is_none() && m.release_date.is_none());
    assert!(m.time_to_beat.is_none());
}

#[test]
fn store_links_come_first_among_a_games_links() {
    let mut g = addon_game("link-shop:1", Some("Link Shop"));
    assert!(g.links().is_empty());
    g.meta.store_url = Some("https://shop.example/1".into());
    g.meta.links = vec![
        crate::model::GameLink { name: "Forum".into(), url: "https://forum.example".into() },
        crate::model::GameLink { name: "Again".into(), url: "https://shop.example/1".into() },
    ];
    g.edits.links = vec![crate::model::GameLink { name: "Mine".into(), url: "https://mine.example".into() }];
    let names: Vec<String> = g.links().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["Link Shop page", "Forum", "Mine"], "the store's page, its links (no doubles), the user's");
    g.edits.hide_auto_links = true;
    let names: Vec<String> = g.links().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ["Mine"], "hidden with the other automatic links");
}

#[test]
fn new_fields_fill_gaps_like_the_others() {
    use crate::model::Metadata;
    let scanned = metadata::meta_from(&serde_json::json!({
        "tags": ["A"], "store_url": "https://s.example", "age_rating": "18+",
        "extra": {"k": "v"}, "links": [{"label": "L", "url": "https://l.example"}], "can_install": false
    }));
    let fetched = metadata::meta_from(&serde_json::json!({
        "tags": ["B"], "store_url": "https://other.example", "age_rating": "12", "extra": {"k": "w", "z": "1"},
        "links": [{"label": "M", "url": "https://m.example"}], "can_install": true
    }));
    let mut m = scanned.clone();
    m.fill_from(&fetched);
    assert_eq!(m, scanned, "what the game has is kept");
    let mut empty = Metadata::default();
    empty.fill_from(&fetched);
    assert_eq!(empty, fetched, "every new field fills a gap");
    let mut only_missing = fetched.clone();
    only_missing.keep_only_missing(&scanned);
    assert!(only_missing.tags.is_empty() && only_missing.store_url.is_none() && only_missing.age_rating.is_none());
    assert!(only_missing.links.is_empty() && only_missing.extra.is_empty());
    // Stored as JSON: an older Lodestar reads around them, a row without them reads as empty.
    let json = serde_json::to_string(&scanned).unwrap();
    let back: Metadata = serde_json::from_str(&json).unwrap();
    assert_eq!(back, scanned);
    assert!(!serde_json::to_string(&Metadata::default()).unwrap().contains("tags"));
}

#[test]
fn install_buttons_follow_the_addon_and_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data/addons");
    make_addon(&root, "v1-lib", "library", 5, "echo {}");
    let v2 = make_addon(&root, "v2-lib", "library", 5, "echo {}");
    std::fs::write(
        v2.join("addon.toml"),
        "contract = 2\nid = \"v2-lib\"\nexec = \"main.sh\"\ncapabilities = [\"library\"]\n",
    )
    .unwrap();
    let inst = make_addon(&root, "v2-inst", "library", 5, "echo {}");
    std::fs::write(
        inst.join("addon.toml"),
        "contract = 2\nid = \"v2-inst\"\nexec = \"main.sh\"\ncapabilities = [\"library\", \"install\"]\n",
    )
    .unwrap();
    let m = manager(tmp.path());
    let mut g = addon_game("x:1", None);
    assert!(offers_install_for(m.get("v1-lib").unwrap(), &g), "contract 1: as before");
    assert!(!offers_install_for(m.get("v2-lib").unwrap(), &g), "contract 2 without `install`");
    assert!(offers_install_for(m.get("v2-inst").unwrap(), &g));
    g.meta.can_install = Some(false);
    assert!(!offers_install_for(m.get("v2-inst").unwrap(), &g), "this game can't be installed");
    assert!(!offers_install_for(m.get("v1-lib").unwrap(), &g));
    g.meta.can_install = Some(true);
    assert!(!offers_install_for(m.get("v2-lib").unwrap(), &g), "a game can't add what the add-on can't do");
}

#[test]
fn best_match_prefers_name_and_year() {
    let r = serde_json::json!([
        {"id": "a", "name": "Doom", "year": 1993},
        {"id": 7, "name": "DOOM", "year": 2016},
        {"id": "c", "name": "Doom Eternal"}
    ]);
    let r = r.as_array().unwrap();
    assert_eq!(metadata::best_match(r, "doom", Some(2016)).as_deref(), Some("7"));
    assert_eq!(metadata::best_match(r, "Doom", None).as_deref(), Some("a"));
    assert_eq!(metadata::best_match(r, "Quake", None).as_deref(), Some("a"));
    assert_eq!(metadata::best_match(&[], "Quake", None), None);
}

#[test]
fn split_source_ids() {
    assert_eq!(split_source_id("my-addon:game:1"), Some(("my-addon", "game:1")));
    assert_eq!(split_source_id("Bad:1"), None);
    assert_eq!(split_source_id("a:"), None);
    assert_eq!(split_source_id("plain"), None);
}
