use super::identify::{contains, holds_launcher};
use super::*;
use crate::test_support::write_file;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn which_programs_are_the_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    let apps = tmp.path().join("Applications");
    // Release names say which program it is.
    for name in ["shadPS4QtLauncher-qt.AppImage", "Shadps4-qt.AppImage"] {
        write_file(&apps.join(name), b"\x7fELF");
        assert!(is_launcher(&apps.join(name), true), "{name}");
    }
    write_file(&apps.join("Shadps4-sdl.AppImage"), b"\x7fELF");
    assert!(!is_launcher(&apps.join("Shadps4-sdl.AppImage"), true));
    // A plain program named only "shadps4": the launcher's own message tells them apart.
    let mut launcher = b"\x7fELF....".to_vec();
    launcher.extend_from_slice(b"Error: Please provide a name or path for the emulator core.\n");
    write_file(&tmp.path().join("bin1/shadps4"), &launcher);
    write_file(&tmp.path().join("bin2/shadps4"), b"\x7fELF.... Usage: shadps4 [options] <elf or eboot.bin path>");
    assert!(is_launcher(&tmp.path().join("bin1/shadps4"), false));
    assert!(!is_launcher(&tmp.path().join("bin2/shadps4"), false));
    // An AppImage whose name says nothing and isn't a real AppImage: not looked into.
    write_file(&apps.join("shadPS4.AppImage"), b"#!/bin/sh\nexit 0\n");
    assert!(!is_launcher(&apps.join("shadPS4.AppImage"), true));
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
