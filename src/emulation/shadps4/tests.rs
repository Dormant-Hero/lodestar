use super::identify::{Answers, by_name, contains, holds_launcher};
use super::*;
use crate::test_support::write_file;
use std::time::Duration;

/// `qt_ui.ini` as the launcher writes it (window state first, then its version choice).
fn qt_ui_ini(selected: &str) -> String {
    format!(
        "[main_window]\n\
         dockWidgetSizes=@Variant(\\0\\0\\0\\x7f\\0\\0\\0\\vQList<int>\\0\\0\\0\\0\\x2\\0\\0\\x2\\x9a)\n\
         geometry=@ByteArray(\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0)\n\n\
         [version_manager]\n\
         versionSelected={selected}\n"
    )
}

/// One `versions.json` entry as the launcher writes it.
fn entry(name: &str, path: &str, kind: u8) -> String {
    format!(
        "    {{\n        \"codename\": \"{name}\",\n        \"date\": \"2026-10-30\",\n        \
         \"name\": \"{name}\",\n        \"path\": \"{path}\",\n        \"type\": {kind}\n    }}"
    )
}

fn versions_json(entries: &[String]) -> String {
    format!("[\n{}\n]\n", entries.join(",\n"))
}

fn emulator(kind: InstallKind) -> Emulator {
    Emulator {
        id: "shadps4".into(),
        def: "shadps4".into(),
        name: "shadPS4".into(),
        kind,
        how: String::new(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: true,
        blocked: false,
        missing: false,
        problem: None,
        replaces: vec![],
        launcher: None,
    }
}

/// A launcher data folder with two downloaded versions (one of them deleted since), a custom
/// one and the launcher's choice.
fn data_with_versions(data: &Path, selected: &str) -> (PathBuf, PathBuf) {
    let v21 = data.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    let pre = data.join("versions/Pre-release/Shadps4-sdl.AppImage");
    write_file(&v21, b"\x7fELF");
    write_file(&pre, b"\x7fELF");
    let gone = data.join("versions/v0.20.0 - 2026-09-01/Shadps4-sdl.AppImage");
    let json = versions_json(&[
        entry("v0.21.0", &v21.to_string_lossy(), 0),
        entry("Pre-release", &pre.to_string_lossy(), 1),
        entry("v0.20.0", &gone.to_string_lossy(), 0),
    ]);
    write_file(&data.join("versions.json"), json.as_bytes());
    let sel = match selected {
        "v21" => v21.to_string_lossy().into_owned(),
        "pre" => pre.to_string_lossy().into_owned(),
        "gone" => gone.to_string_lossy().into_owned(),
        other => other.to_string(),
    };
    write_file(&data.join("qt_ui.ini"), qt_ui_ini(&sel).as_bytes());
    (v21, pre)
}

#[test]
fn reads_the_versions_and_the_launchers_choice() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    let (v21, pre) = data_with_versions(&data, "pre");
    let l = read(&data, false);
    let names: Vec<(&str, bool)> = l.versions.iter().map(|v| (v.name.as_str(), v.present)).collect();
    assert_eq!(names, [("v0.21.0", true), ("Pre-release", true), ("v0.20.0", false)]);
    assert_eq!(l.versions[0].path, v21);
    assert_eq!(l.selected.as_deref(), Some(pre.as_path()));
    assert_eq!(l.launchers_choice().map(|v| v.name.as_str()), Some("Pre-release"));
    assert_eq!(l.usable().count(), 2);
}

#[test]
fn a_missing_or_broken_list_means_no_versions() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    assert!(read(&data, false).versions.is_empty());
    // What the launcher writes before anything is downloaded, and a half-written file.
    write_file(&data.join("versions.json"), b"[]");
    assert!(read(&data, false).versions.is_empty());
    write_file(&data.join("versions.json"), b"[ {\"name\": \"v0.21");
    let l = read(&data, false);
    assert!(l.versions.is_empty());
    assert_eq!(l.launchers_choice(), None);
}

#[test]
fn the_flatpaks_built_in_version_is_inside_the_flatpak() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    // The Flatpak's own list, as it ships.
    write_file(&data.join("versions.json"), versions_json(&[entry("built-in", "/app/bin/shadps4", 0)]).as_bytes());
    write_file(&data.join("qt_ui.ini"), qt_ui_ini("/app/bin/shadps4").as_bytes());
    let l = read(&data, true);
    let v = l.launchers_choice().expect("the built-in version");
    assert!(v.in_flatpak() && v.present);
    assert_eq!(v.path, Path::new("/app/bin/shadps4"));
    // The same list outside a Flatpak names nothing that is there.
    assert_eq!(read(&data, false).launchers_choice(), None);
}

#[test]
fn a_relative_path_is_under_the_versions_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    write_file(&data.join("versions/mine/shadps4"), b"x");
    write_file(&data.join("versions.json"), versions_json(&[entry("", "mine/shadps4", 2)]).as_bytes());
    let l = read(&data, false);
    assert_eq!(l.versions[0].path, data.join("versions/mine/shadps4"));
    assert!(l.versions[0].present);
    // No name saved: the version's folder names it.
    assert_eq!(l.versions[0].name, "mine");
}

#[test]
fn quoted_ini_values_are_unquoted() {
    let ini = "[version_manager]\nversionSelected=\"/home/a/v0.21.0, test/Shadps4-sdl.AppImage\"\n";
    assert_eq!(
        ini_value(ini, "version_manager", "versionSelected").as_deref(),
        Some("/home/a/v0.21.0, test/Shadps4-sdl.AppImage")
    );
    // Another section's key with the same name doesn't count.
    assert_eq!(ini_value("[other]\nversionSelected=/x\n", "version_manager", "versionSelected"), None);
}

#[test]
fn picks_go_most_specific_first_and_gone_ones_are_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    let (v21, pre) = data_with_versions(&data, "pre");
    let l = read(&data, false);
    let gone = data.join("versions/v0.20.0 - 2026-09-01/Shadps4-sdl.AppImage");
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let pick = |picks: &[&str]| {
        let c = l.choose(picks);
        (c.version.map(|v| v.name.clone()), c.skipped)
    };
    // Nothing picked: the launcher's choice.
    assert_eq!(pick(&["", ""]), (Some("Pre-release".into()), vec![]));
    // The game's pick beats the emulator's.
    assert_eq!(pick(&[&s(&v21), &s(&pre)]), (Some("v0.21.0".into()), vec![]));
    assert_eq!(pick(&["", &s(&v21)]), (Some("v0.21.0".into()), vec![]));
    // A version deleted since it was picked is passed over, and named.
    assert_eq!(pick(&[&s(&gone), ""]), (Some("Pre-release".into()), vec!["v0.20.0".to_string()]));
    assert_eq!(pick(&[&s(&gone), &s(&v21)]), (Some("v0.21.0".into()), vec!["v0.20.0".to_string()]));
    // One the launcher doesn't list any more: named after its folder.
    let other = "/home/a/.local/share/shadPS4QtLauncher/versions/v0.19.0 - 2026-06-01/Shadps4-sdl.AppImage";
    assert_eq!(pick(&[other, ""]), (Some("Pre-release".into()), vec!["v0.19.0 - 2026-06-01".to_string()]));
}

#[test]
fn the_launchers_choice_falls_back_when_its_version_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("shadPS4QtLauncher");
    data_with_versions(&data, "gone");
    assert_eq!(read(&data, false).launchers_choice().map(|v| v.name.as_str()), Some("v0.21.0"));
}

#[test]
fn which_installs_are_the_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let apps = home.join("Applications");
    data_with_versions(&home.join(".local/share/shadPS4QtLauncher"), "v21");
    let versions = |kind: InstallKind| launcher_for(&emulator(kind), &home).map(|l| l.usable().count());
    // Release names say which program it is.
    for name in ["shadPS4QtLauncher-qt.AppImage", "Shadps4-qt.AppImage"] {
        write_file(&apps.join(name), b"\x7fELF");
        assert_eq!(versions(InstallKind::AppImage { path: apps.join(name) }), Some(2), "{name}");
    }
    write_file(&apps.join("Shadps4-sdl.AppImage"), b"\x7fELF");
    assert_eq!(versions(InstallKind::AppImage { path: apps.join("Shadps4-sdl.AppImage") }), None);
    // A plain program named only "shadps4": the launcher's own message tells them apart.
    let mut launcher = b"\x7fELF....".to_vec();
    launcher.extend_from_slice(b"Error: Please provide a name or path for the emulator core.\n");
    write_file(&home.join("bin1/shadps4"), &launcher);
    write_file(&home.join("bin2/shadps4"), b"\x7fELF.... Usage: shadps4 [options] <elf or eboot.bin path>");
    assert_eq!(versions(InstallKind::Binary { path: home.join("bin1/shadps4") }), Some(2));
    assert_eq!(versions(InstallKind::Binary { path: home.join("bin2/shadps4") }), None);
    // An AppImage whose name says nothing and isn't a real AppImage: not looked into.
    write_file(&apps.join("shadPS4.AppImage"), b"#!/bin/sh\nexit 0\n");
    assert_eq!(versions(InstallKind::AppImage { path: apps.join("shadPS4.AppImage") }), None);
    // Another emulator never is.
    let mut other = emulator(InstallKind::AppImage { path: apps.join("shadPS4QtLauncher-qt.AppImage") });
    other.def = "rpcs3".into();
    assert_eq!(launcher_for(&other, &home), None);
}

#[test]
fn a_tools_name_says_it_isnt_the_launcher() {
    // Never mounted to find out: shadPS4's PKG extractor matches shadPS4's AppImage names.
    assert_eq!(by_name(Path::new("/a/ShadPs4Plus-PkgExtractor-1.1-linux.AppImage")), Some(false));
    assert_eq!(by_name(Path::new("/a/shadPS4-installer.AppImage")), Some(false));
    assert_eq!(by_name(Path::new("/a/shadPS4QtLauncher-qt.AppImage")), Some(true));
    assert_eq!(by_name(Path::new("/a/shadPS4.AppImage")), None);
}

#[test]
fn an_appimage_with_its_own_home_keeps_its_versions_there() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let app = home.join("Applications/shadPS4QtLauncher-qt.AppImage");
    write_file(&app, b"\x7fELF");
    data_with_versions(&home.join(".local/share/shadPS4QtLauncher"), "v21");
    let own = home.join("Applications/shadPS4QtLauncher-qt.AppImage.home/.local/share/shadPS4QtLauncher");
    let v = own.join("versions/v0.21.0 - 2026-10-30/Shadps4-sdl.AppImage");
    write_file(&v, b"\x7fELF");
    write_file(&own.join("versions.json"), versions_json(&[entry("v0.21.0", &v.to_string_lossy(), 0)]).as_bytes());
    let l = launcher_for(&emulator(InstallKind::AppImage { path: app }), &home).unwrap();
    assert_eq!(l.data_dir, own);
    assert_eq!(l.usable().map(|v| v.path.clone()).collect::<Vec<_>>(), [v]);
}

#[test]
fn a_flatpak_counts_once_its_launcher_lists_a_version() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let e = emulator(InstallKind::Flatpak { app_id: "net.shadps4.shadPS4".into() });
    assert_eq!(launcher_for(&e, home), None);
    let data = home.join(".var/app/net.shadps4.shadPS4/data/shadPS4QtLauncher");
    write_file(&data.join("versions.json"), b"[]");
    assert_eq!(launcher_for(&e, home), None);
    write_file(&data.join("versions.json"), versions_json(&[entry("built-in", "/app/bin/shadps4", 0)]).as_bytes());
    let l = launcher_for(&e, home).unwrap();
    assert_eq!(l.launchers_choice().map(|v| v.name.as_str()), Some("built-in"));
    assert_eq!(watched(&[e], home), [data.join("versions.json"), data.join("qt_ui.ini"), data.join("versions")]);
}

#[test]
fn a_file_is_looked_into_once_not_on_every_start() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("cache/shadps4-programs.json");
    let app = tmp.path().join("Applications/shadPS4.AppImage");
    write_file(&app, b"\x7fELF");
    let looks = std::cell::Cell::new(0);
    let ask = |answers: &mut Answers| {
        answers.answer(&app, &std::fs::metadata(&app).unwrap(), || {
            looks.set(looks.get() + 1);
            Some(true)
        })
    };
    let mut first = Answers::stored_in(Some(store.clone()));
    assert!(ask(&mut first) && ask(&mut first));
    assert_eq!(looks.get(), 1);
    // The next start of Lodestar remembers it.
    assert!(ask(&mut Answers::stored_in(Some(store.clone()))));
    assert_eq!(looks.get(), 1);
    // The file changed (an update): looked into again.
    write_file(&app, b"\x7fELF, newer");
    assert!(ask(&mut Answers::stored_in(Some(store.clone()))));
    assert_eq!(looks.get(), 2);
    // A file that is gone is forgotten when an answer is next kept.
    let other = tmp.path().join("bin/shadps4");
    write_file(&other, b"\x7fELF");
    std::fs::remove_file(&app).unwrap();
    Answers::stored_in(Some(store.clone())).answer(&other, &std::fs::metadata(&other).unwrap(), || Some(false));
    let kept = std::fs::read_to_string(&store).unwrap();
    assert!(kept.contains("bin/shadps4") && !kept.contains("shadPS4.AppImage"), "{kept}");
}

/// An AppImage that didn't say where it mounted in time (a cold disk, a busy machine) is taken
/// for the emulator for now, and looked into again on the next start, not kept as that.
#[test]
fn a_look_without_an_answer_is_tried_again_next_start() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("cache/shadps4-programs.json");
    let app = tmp.path().join("Applications/shadPS4.AppImage");
    write_file(&app, b"\x7fELF");
    let looks = std::cell::Cell::new(0);
    let ask = |answers: &mut Answers, said: Option<bool>| {
        answers.answer(&app, &std::fs::metadata(&app).unwrap(), || {
            looks.set(looks.get() + 1);
            said
        })
    };
    let mut first = Answers::stored_in(Some(store.clone()));
    assert!(!ask(&mut first, None));
    assert!(!store.exists(), "nothing kept");
    // Not mounted again while Lodestar runs.
    assert!(!ask(&mut first, Some(true)));
    assert_eq!(looks.get(), 1);
    // The next start looks again, and keeps the answer it gets.
    assert!(ask(&mut Answers::stored_in(Some(store.clone())), Some(true)));
    assert!(ask(&mut Answers::stored_in(Some(store.clone())), None));
    assert_eq!(looks.get(), 2);
}

#[test]
fn the_marker_is_found_across_read_blocks() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("shadps4");
    // The text starts a few bytes before the first 1 MiB block ends.
    let mut bytes = vec![b'.'; (1 << 20) - 10];
    bytes.extend_from_slice(b"Please provide a name or path for the emulator core");
    bytes.extend_from_slice(&[b'.'; 100]);
    write_file(&f, &bytes);
    assert!(contains(&f, b"Please provide a name or path for the emulator core"));
    assert!(!contains(&f, b"Please provide a name or path for the emulator cores"));
}

/// A stand-in for an AppImage runtime: `--appimage-mount` prints `mount` and waits to be stopped.
fn fake_runtime(dir: &Path, mount: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("runtime");
    let script =
        format!("#!/bin/sh\n[ \"$1\" = --appimage-mount ] || exit 3\necho '{}'\nexec sleep 30\n", mount.display());
    write_file(&p, script.as_bytes());
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[test]
fn a_mounted_appimage_shows_which_program_it_holds() {
    let tmp = tempfile::tempdir().unwrap();
    let launcher = tmp.path().join("mnt-launcher");
    write_file(&launcher.join("usr/bin/shadPS4QtLauncher"), b"x");
    let core = tmp.path().join("mnt-core");
    write_file(&core.join("usr/bin/shadps4"), b"x");
    let wait = Duration::from_secs(5);
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    assert_eq!(holds_launcher(&fake_runtime(&a, &launcher), wait), Some(true));
    assert_eq!(holds_launcher(&fake_runtime(&b, &core), wait), Some(false));
}

#[test]
fn a_runtime_that_says_nothing_is_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("runtime");
    write_file(&p, b"#!/bin/sh\nexec sleep 30\n");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let t = std::time::Instant::now();
    assert_eq!(holds_launcher(&p, Duration::from_millis(200)), None);
    assert!(t.elapsed() < Duration::from_secs(5));
}

/// The launcher's versions are where it keeps them: an AppImage's in its own home folder (its
/// runtime sets HOME), a plain program's in the usual one, also with a `.home` beside it.
#[test]
fn a_plain_launcher_keeps_its_versions_in_the_usual_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let usual = home.join(".local/share/shadPS4QtLauncher");
    let bin = home.join("bin/shadPS4QtLauncher");
    std::fs::create_dir_all(home.join("bin/shadPS4QtLauncher.home")).unwrap();
    assert_eq!(data_dir(&emulator(InstallKind::Binary { path: bin }), home), usual);
    let ai = home.join("Applications/shadPS4QtLauncher-qt.AppImage");
    let side = home.join("Applications/shadPS4QtLauncher-qt.AppImage.home");
    std::fs::create_dir_all(&side).unwrap();
    assert_eq!(
        data_dir(&emulator(InstallKind::AppImage { path: ai }), home),
        side.join(".local/share/shadPS4QtLauncher")
    );
    // An AppImage found in PATH under a plain name is still an AppImage: its runtime gives it
    // the `.home`, so the versions are there and start with that HOME.
    let bare = home.join("bin/shadPS4QtLauncher");
    write_file(&bare, &b"\x7fELF\x02\x01\x01\0AI\x02\0\0\0\0\0rest"[..]);
    let bare_side = home.join("bin/shadPS4QtLauncher.home");
    let e = emulator(InstallKind::Binary { path: bare });
    assert_eq!(data_dir(&e, home), bare_side.join(".local/share/shadPS4QtLauncher"));
    let l = launcher_for(&e, home).expect("a launcher by its name");
    assert_eq!(l.env, vec![("HOME".to_string(), bare_side.to_string_lossy().into_owned())]);
}
