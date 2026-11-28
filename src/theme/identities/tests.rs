use super::*;

/// A data folder with a themes folder in it.
struct Home {
    _dir: tempfile::TempDir,
    themes: PathBuf,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let themes = dir.path().join("themes");
        std::fs::create_dir(&themes).unwrap();
        Home { _dir: dir, themes }
    }

    fn folder(&self, key: &str, records: &[(&str, &str)]) {
        let d = self.themes.join(key);
        std::fs::create_dir_all(&d).unwrap();
        for (name, text) in records {
            std::fs::write(d.join(name), text).unwrap();
        }
    }

    /// Scan these folders: (key, claim, origin).
    fn assign(&self, folders: &[(&str, &str, &str)]) -> HashMap<String, Decided> {
        let list: Vec<Folder> = folders.iter().map(|(key, claim, origin)| Folder { key, claim, origin }).collect();
        assign(&self.themes, &list, &[]).by_key
    }
}

/// Folders laid out as the app's, for tests that start the way the app does.
fn app_paths(root: &Path) -> crate::config::Paths {
    crate::config::Paths {
        home: root.join("home"),
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    }
}

/// One start of the app: the folders it makes, the record, then the theme list.
fn app_start(paths: &crate::config::Paths) -> crate::theme::ThemeManager {
    paths.ensure();
    start(paths);
    crate::theme::ThemeManager::new(paths.themes_dir())
}

fn id(m: &HashMap<String, Decided>, key: &str) -> String {
    m[key].identity.clone()
}

const IMPORT: (&str, &str) = (IMPORT_RECORD, "playnite_id = \"Aniki_Lite_1f2e\"\nmode = \"desktop\"\n");

#[test]
fn the_first_run_grants_only_folders_lodestars_importer_wrote() {
    let h = Home::new();
    h.folder("aniki", &[IMPORT]);
    h.folder(
        "both",
        &[
            (IMPORT_RECORD, "playnite_id = \"MiXeD_Case\"\n"),
            (INSTALL_RECORD, "index = \"playnite\"\nid = \"other\"\n"),
        ],
    );
    h.folder(
        "browse",
        &[(IMPORT_RECORD, "playnite_id = \"\"\n"), (INSTALL_RECORD, "index = \"playnite\"\nid = \"From-List\"\n")],
    );
    h.folder("neither", &[]);
    // 0.18's "Edit a copy" kept the import record but wrote origin = "lodestar".
    h.folder("aniki-copy", &[IMPORT]);
    let m = h.assign(&[
        ("aniki", "", "playnite"),
        ("both", "", "playnite"),
        ("browse", "", "playnite"),
        ("neither", "", "playnite"),
        ("aniki-copy", "", "lodestar"),
    ]);
    assert_eq!(id(&m, "aniki"), "playnite.aniki-lite-1f2e");
    assert!(m["aniki"].imported);
    assert_eq!(id(&m, "both"), "playnite.mixed-case");
    assert_eq!(id(&m, "browse"), "playnite.from-list");
    assert_eq!(id(&m, "neither"), "dir.neither");
    assert_eq!(id(&m, "aniki-copy"), "dir.aniki-copy");
    assert!(!m["aniki-copy"].imported);
}

#[test]
fn of_two_folders_for_one_package_the_lower_key_holds_it() {
    let h = Home::new();
    h.folder("b-second", &[IMPORT]);
    h.folder("a-first", &[IMPORT]);
    let m = h.assign(&[("b-second", "", "playnite"), ("a-first", "", "playnite")]);
    assert_eq!(id(&m, "a-first"), "playnite.aniki-lite-1f2e");
    assert_eq!(id(&m, "b-second"), "dir.b-second");
    assert!(m["b-second"].note.as_deref().is_some_and(|n| n.contains("a-first")));
}

#[test]
fn after_the_first_run_records_in_a_folder_grant_nothing() {
    let h = Home::new();
    h.assign(&[]);
    // A clone that carries an import record.
    h.folder("clone", &[IMPORT]);
    let m = h.assign(&[("clone", "", "playnite")]);
    assert_eq!(id(&m, "clone"), "dir.clone");
    assert_eq!(import_grant(&h.themes, "clone"), None);
    // Only Lodestar's importer grants.
    h.folder("real", &[IMPORT]);
    grant_import(&h.themes, "real", "Aniki_Lite_1f2e", false);
    let m = h.assign(&[("clone", "", "playnite"), ("real", "", "playnite")]);
    assert_eq!(id(&m, "real"), "playnite.aniki-lite-1f2e");
    assert_eq!(import_grant(&h.themes, "real").as_deref(), Some("aniki-lite-1f2e"));
    // Importing the held package again into a second folder: the first keeps it.
    h.folder("real-2", &[IMPORT]);
    grant_import(&h.themes, "real-2", "Aniki_Lite_1f2e", false);
    let m = h.assign(&[("clone", "", "playnite"), ("real", "", "playnite"), ("real-2", "", "playnite")]);
    assert_eq!(id(&m, "real"), "playnite.aniki-lite-1f2e");
    assert_eq!(id(&m, "real-2"), "dir.real-2");
    // A grant holds only while the folder's record names the package.
    std::fs::write(h.themes.join("real").join(IMPORT_RECORD), "playnite_id = \"Something_Else\"\n").unwrap();
    assert_eq!(import_grant(&h.themes, "real"), None);
    let m = h.assign(&[("real", "", "playnite")]);
    assert_eq!(id(&m, "real"), "dir.real");
}

#[test]
fn an_import_before_any_scan_keeps_the_first_runs_grants() {
    // Updated from 0.18 and importing from the command line before the app ever ran: the
    // themes 0.18 imported must still get their grants.
    let h = Home::new();
    let header = ("theme.toml", "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n");
    h.folder("aniki", &[IMPORT, header]);
    h.folder("row", &[(IMPORT_RECORD, "playnite_id = \"Row_1\"\n"), header]);
    grant_import(&h.themes, "row", "Row_1", false);
    assert_eq!(import_grant(&h.themes, "aniki").as_deref(), Some("aniki-lite-1f2e"));
    assert_eq!(import_grant(&h.themes, "row").as_deref(), Some("row-1"));
}

#[test]
fn a_grant_asked_for_before_any_scan_is_the_first_runs() {
    // Same machine, updated from 0.18, but the command line only asks a question —
    // `--theme-options --set` on a theme 0.18 imported. Reading the record has to make it too,
    // or the answer is "this theme wasn't made by Lodestar's importer".
    let h = Home::new();
    h.folder("aniki", &[IMPORT, ("theme.toml", "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n")]);
    assert_eq!(import_grant(&h.themes, "aniki").as_deref(), Some("aniki-lite-1f2e"));
    // And the grant is in the record, not just in that one answer.
    let m = h.assign(&[("aniki", "", "playnite")]);
    assert_eq!(id(&m, "aniki"), "playnite.aniki-lite-1f2e");
    assert!(m["aniki"].imported);
}

#[test]
fn the_first_run_waits_for_the_themes_folder() {
    // Updated from 0.18, which had a library, on a day the themes folder was away: that start
    // has nothing to list, and the folders 0.18 imported still get their grants when it is back.
    let root = tempfile::tempdir().unwrap();
    let paths = app_paths(root.path());
    let themes = paths.themes_dir();
    std::fs::create_dir_all(themes.join("aniki")).unwrap();
    std::fs::write(themes.join("aniki").join(IMPORT.0), IMPORT.1).unwrap();
    std::fs::write(themes.join("aniki/theme.toml"), "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n").unwrap();
    std::fs::write(paths.db_file(), b"").unwrap();
    let away = themes.with_file_name("themes-away");
    std::fs::rename(&themes, &away).unwrap();
    app_start(&paths);
    assert!(!record_path(&themes).exists(), "a start without the folder decides nothing");
    std::fs::rename(&away, &themes).unwrap();
    let m = app_start(&paths);
    assert!(m.list().iter().any(|i| i.key == "aniki" && i.imported && i.identity == "playnite.aniki-lite-1f2e"));
}

#[test]
fn a_record_that_cant_be_read_is_not_written_over() {
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new();
    h.assign(&[]);
    let path = record_path(&h.themes);
    h.folder("row", &[(IMPORT_RECORD, "playnite_id = \"Row_1\"\n")]);
    // Damaged: the next scan sets it aside for the player, so a grant written into it now
    // would be lost with it.
    let damaged = "this is = = not toml";
    std::fs::write(&path, damaged).unwrap();
    grant_import(&h.themes, "row", "Row_1", false);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), damaged);
    // Unreadable: it holds grants we can't see, and writing what we can see over them would
    // lose the rest.
    let held = "[folders]\n\n[grants]\nother = \"other-1\"\n";
    std::fs::write(&path, held).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_to_string(&path).is_ok() {
        return; // this user reads it whatever the mode says, so there is nothing to try
    }
    grant_import(&h.themes, "row", "Row_1", false);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), held);
}

#[test]
fn a_claim_is_held_by_one_folder_and_follows_a_rename() {
    let h = Home::new();
    let night = "marko.night-shelf.k3v9qa";
    let m = h.assign(&[("night", night, "lodestar")]);
    assert_eq!(id(&m, "night"), night);
    // A fork with the same id, in a folder that sorts first, doesn't take it.
    let m = h.assign(&[("night", night, "lodestar"), ("a-fork", night, "lodestar")]);
    assert_eq!((id(&m, "night"), id(&m, "a-fork")), (night.to_string(), "dir.a-fork".to_string()));
    // The original's folder renamed: it claims its id again, and the fork keeps what it has.
    let m = h.assign(&[("night-renamed", night, "lodestar"), ("a-fork", night, "lodestar")]);
    assert_eq!(id(&m, "a-fork"), "dir.a-fork");
    assert_eq!(id(&m, "night-renamed"), night);
    // Reserved namespaces can't be claimed.
    let m = h.assign(&[("sneaky", "lodestar.shelf", "lodestar"), ("imp", "playnite.aniki-lite", "lodestar")]);
    assert_eq!((id(&m, "sneaky"), id(&m, "imp")), ("dir.sneaky".to_string(), "dir.imp".to_string()));
    assert!(m["sneaky"].note.is_some());
}

#[test]
fn a_folder_that_cant_be_read_keeps_its_identity() {
    let h = Home::new();
    let night = "marko.night.k3v9qa";
    h.assign(&[("night", night, "lodestar")]);
    let list = [Folder { key: "other", claim: night, origin: "lodestar" }];
    let a = assign(&h.themes, &list, &["night".to_string()]);
    assert_eq!(a.by_key["other"].identity, "dir.other");
    let m = h.assign(&[("night", night, "lodestar"), ("other", night, "lodestar")]);
    assert_eq!(id(&m, "night"), night);
}

#[test]
fn a_damaged_record_is_set_aside_without_first_run_grants() {
    let h = Home::new();
    h.folder("aniki", &[IMPORT]);
    let file = record_path(&h.themes);
    std::fs::write(&file, "this is = = not toml").unwrap();
    let list = [Folder { key: "aniki", claim: "", origin: "playnite" }];
    let a = assign(&h.themes, &list, &[]);
    assert!(a.rebuilt);
    assert_eq!(a.by_key["aniki"].identity, "dir.aniki");
    let kept = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("theme-identities.toml.damaged-"));
    assert!(kept, "the damaged file is kept for the player");
    // An entry of the wrong shape costs only that entry.
    std::fs::write(&file, "[folders.aniki]\nidentity = 5\n[folders.ok]\nidentity = \"dir.ok\"\n").unwrap();
    let a = assign(&h.themes, &[Folder { key: "ok", claim: "", origin: "lodestar" }], &[]);
    assert!(!a.rebuilt);
}

#[test]
fn a_themes_folder_that_cant_be_read_leaves_the_record_alone() {
    // A themes folder that can't be listed says nothing about the themes in it, so every
    // identity and every import grant has to survive it. Each start is the app's own, on a
    // home 0.18 left (a library and an import).
    let root = tempfile::tempdir().unwrap();
    let paths = app_paths(root.path());
    let start = || app_start(&paths);
    let themes = paths.themes_dir();
    let aniki = themes.join("aniki");
    std::fs::create_dir_all(&aniki).unwrap();
    std::fs::write(aniki.join(IMPORT.0), IMPORT.1).unwrap();
    std::fs::write(aniki.join("theme.toml"), "[theme]\nname = \"Aniki\"\norigin = \"playnite\"\n").unwrap();
    std::fs::write(paths.db_file(), b"").unwrap();
    start();
    let record = record_path(&themes);
    let written = std::fs::read(&record).unwrap();
    assert_eq!(import_grant(&themes, "aniki").as_deref(), Some("aniki-lite-1f2e"));

    // Moved aside: a rename works whoever the test runs as, unlike a mode change.
    let away = themes.with_file_name("themes-away");
    std::fs::rename(&themes, &away).unwrap();
    let m = start();
    assert!(!themes.exists(), "starting doesn't make the folder again");
    assert!(!m.list().is_empty() && m.list().iter().all(|i| i.dir.is_none()), "only the built-ins are listed");
    assert!(m.unreadable().is_empty(), "a themes folder that isn't there is just no themes");
    assert!(!m.identities_rebuilt, "the record was never damaged");
    assert_eq!(std::fs::read(&record).unwrap(), written, "the record is untouched");

    // There but unlistable — here a file in its place, which no mode change can fake away under
    // root: the player is told, and the record still isn't touched.
    std::fs::write(&themes, "not a folder").unwrap();
    let m = start();
    assert_eq!(m.unreadable().len(), 1, "{:?}", m.unreadable());
    assert_eq!(m.unreadable()[0].key, None, "there is no folder for Remove to delete");
    assert!(m.unreadable()[0].reason.contains("can't be read"), "{}", m.unreadable()[0].reason);
    assert_eq!(std::fs::read(&record).unwrap(), written, "the record is untouched");

    // Back again: the grant is still there and the theme is still Lodestar's own import.
    std::fs::remove_file(&themes).unwrap();
    std::fs::rename(&away, &themes).unwrap();
    let m = start();
    assert_eq!(import_grant(&themes, "aniki").as_deref(), Some("aniki-lite-1f2e"));
    assert!(m.list().iter().any(|i| i.key == "aniki" && i.imported));

    // A folder that is really gone is a different thing: a listing that succeeded without it is
    // evidence, and the grant goes with it.
    std::fs::remove_dir_all(&aniki).unwrap();
    start();
    assert_eq!(import_grant(&themes, "aniki"), None);
}
