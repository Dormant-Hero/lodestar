use super::*;

fn folder() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("autostart");
    (t, dir)
}

fn text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(FILE)).unwrap()
}

/// The `Exec=` line of the entry in `dir`, split into arguments.
fn argv(dir: &Path) -> Vec<String> {
    let e = DesktopEntry::parse(&text(dir)).unwrap();
    parse_exec(e.get("Exec").unwrap())
}

#[test]
fn turning_on_writes_the_entry_and_off_removes_it() {
    let (_t, dir) = folder();
    assert_eq!(read(&dir), State::Off, "no folder yet");
    let exe = Path::new("/home/u/.local/bin/lodestar");
    turn_on(&dir, exe, OpenIn::Desktop, false).unwrap();
    assert_eq!(
        text(&dir),
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Lodestar\n\
         Comment=Game library, started when you log in\nExec=/home/u/.local/bin/lodestar --desktop\n\
         Icon=lodestar\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-Lodestar-Autostart=true\n"
    );
    assert_eq!(read(&dir), State::On(OpenIn::Desktop));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary files left");
    turn_off(&dir).unwrap();
    assert!(!dir.join(FILE).exists());
    assert_eq!(read(&dir), State::Off);
    // Already off: nothing to do, no error.
    turn_off(&dir).unwrap();
}

#[test]
fn each_way_of_opening_has_its_option() {
    let (_t, dir) = folder();
    let exe = Path::new("/opt/lodestar");
    for (open_in, arg) in
        [(OpenIn::Desktop, "--desktop"), (OpenIn::Controller, "--controller"), (OpenIn::Tray, "--tray")]
    {
        turn_on(&dir, exe, open_in, false).unwrap();
        assert_eq!(argv(&dir), vec!["/opt/lodestar".to_string(), arg.to_string()]);
        assert_eq!(read(&dir), State::On(open_in));
    }
    // An entry edited by hand to start without an option opens desktop mode.
    std::fs::write(dir.join(FILE), "[Desktop Entry]\nExec=/opt/lodestar\nX-Lodestar-Autostart=true\n").unwrap();
    assert_eq!(read(&dir), State::On(OpenIn::Desktop));
}

#[test]
fn awkward_paths_are_quoted_per_the_spec() {
    let (_t, dir) = folder();
    for path in [
        "/home/u/My Games/Lodestar.AppImage",
        "/home/u/it's \"here\"/lodestar",
        "/home/u/100% done/lodestar",
        "/home/u/back\\slash/$HOME/`cmd`/lodestar",
    ] {
        turn_on(&dir, Path::new(path), OpenIn::Tray, false).unwrap();
        assert_eq!(argv(&dir), vec![path.to_string(), "--tray".to_string()], "{}", text(&dir));
        assert_eq!(read(&dir), State::On(OpenIn::Tray));
    }
    turn_on(&dir, Path::new("/home/u/My Games/Lodestar.AppImage"), OpenIn::Desktop, false).unwrap();
    assert!(text(&dir).contains("\nExec=\"/home/u/My Games/Lodestar.AppImage\" --desktop\n"));
    turn_on(&dir, Path::new("/a/100%/b\\c"), OpenIn::Desktop, false).unwrap();
    assert!(text(&dir).contains("\nExec=\"/a/100%%/b\\\\\\\\c\" --desktop\n"), "{}", text(&dir));
}

#[test]
fn a_path_that_is_not_text_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let (_t, dir) = folder();
    let odd = Path::new(std::ffi::OsStr::from_bytes(b"/home/u/\xff/lodestar"));
    assert!(matches!(turn_on(&dir, odd, OpenIn::Desktop, false), Err(Error::Path)));
    assert_eq!(read(&dir), State::Off);
}

#[test]
fn an_entry_turned_off_in_the_desktop_reads_as_off() {
    let (_t, dir) = folder();
    let exe = Path::new("/opt/lodestar");
    for (key, value) in [("Hidden", "true"), ("X-GNOME-Autostart-enabled", "false"), ("Hidden", "True")] {
        turn_on(&dir, exe, OpenIn::Controller, false).unwrap();
        let t = text(&dir).replace("X-GNOME-Autostart-enabled=true\n", "");
        std::fs::write(dir.join(FILE), format!("{t}{key}={value}\n")).unwrap();
        assert_eq!(read(&dir), State::Off, "{key}={value}");
        // Turned off there: the start-up refresh leaves it so.
        assert!(!refresh(&dir, Path::new("/elsewhere/lodestar")).unwrap());
        // Turning it on again from Lodestar writes a fresh entry.
        turn_on(&dir, exe, OpenIn::Controller, false).unwrap();
        assert_eq!(read(&dir), State::On(OpenIn::Controller));
    }
    // Removed by hand: off.
    std::fs::remove_file(dir.join(FILE)).unwrap();
    assert_eq!(read(&dir), State::Off);
}

#[test]
fn someone_elses_entry_is_never_replaced_silently() {
    let (_t, dir) = folder();
    std::fs::create_dir_all(&dir).unwrap();
    let theirs = "[Desktop Entry]\nType=Application\nName=Lodestar (my script)\nExec=/home/u/bin/start-lodestar.sh\n";
    let exe = Path::new("/opt/lodestar");
    for other in [theirs, "not a desktop file", ""] {
        std::fs::write(dir.join(FILE), other).unwrap();
        assert_eq!(read(&dir), State::Foreign);
        assert!(matches!(turn_on(&dir, exe, OpenIn::Desktop, false), Err(Error::Foreign)));
        turn_off(&dir).unwrap();
        assert!(!refresh(&dir, exe).unwrap());
        assert_eq!(text(&dir), other, "left alone");
    }
    // Asked to replace it: Lodestar's entry takes its place.
    std::fs::write(dir.join(FILE), theirs).unwrap();
    turn_on(&dir, exe, OpenIn::Desktop, true).unwrap();
    assert_eq!(read(&dir), State::On(OpenIn::Desktop));
    assert_eq!(
        Error::Foreign.to_string(),
        "there is already a login entry called lodestar.desktop that Lodestar didn't make"
    );
}

#[test]
fn a_moved_lodestar_is_pointed_at_on_start() {
    let (_t, dir) = folder();
    let build = Path::new("/home/u/src/lodestar/target/release/lodestar");
    let appimage = Path::new("/home/u/Applications/Lodestar.AppImage");
    // Nothing to refresh without an entry.
    assert!(!refresh(&dir, appimage).unwrap());
    assert!(!dir.join(FILE).exists());
    turn_on(&dir, build, OpenIn::Tray, false).unwrap();
    assert!(!refresh(&dir, build).unwrap(), "same program: untouched");
    assert!(refresh(&dir, appimage).unwrap());
    assert_eq!(argv(&dir), vec![appimage.display().to_string(), "--tray".to_string()]);
    assert_eq!(read(&dir), State::On(OpenIn::Tray), "still opens the same way");
}

#[test]
fn the_appimage_file_is_started_rather_than_its_mount() {
    let file = Path::new("/home/u/Applications/Lodestar.AppImage");
    let mounted = PathBuf::from("/tmp/.mount_LodestXYZ/usr/bin/lodestar");
    assert_eq!(program_from(Some(file), Some(mounted.clone())).as_deref(), Some(file));
    assert_eq!(program_from(None, Some(mounted.clone())), Some(mounted));
    let rebuilt = PathBuf::from("/home/u/src/target/release/lodestar (deleted)");
    assert_eq!(program_from(None, Some(rebuilt)), Some(PathBuf::from("/home/u/src/target/release/lodestar")));
    assert_eq!(program_from(None, None), None);
}

#[test]
fn a_read_only_folder_gives_a_plain_error() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: plain libc call.
    if unsafe { libc::geteuid() } == 0 {
        return; // root writes anyway
    }
    let (_t, dir) = folder();
    let exe = Path::new("/opt/lodestar");
    turn_on(&dir, exe, OpenIn::Desktop, false).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let on = turn_on(&dir, exe, OpenIn::Controller, false).unwrap_err();
    let off = turn_off(&dir).unwrap_err();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    for e in [on, off] {
        assert_eq!(e.to_string(), format!("{} can't be changed (no permission to write there)", dir.display()));
    }
    assert_eq!(read(&dir), State::On(OpenIn::Desktop), "unchanged");
}

#[test]
fn the_tray_is_offered_only_where_there_is_one() {
    use OpenIn::*;
    assert_eq!(OpenIn::choices(true, Desktop), [Desktop, Controller, Tray]);
    assert_eq!(OpenIn::choices(false, Desktop), [Desktop, Controller]);
    assert_eq!(OpenIn::choices(false, Controller), [Desktop, Controller]);
    // Chosen already (the tray was there then): still shown, so the choice can be seen.
    assert_eq!(OpenIn::choices(false, Tray), [Desktop, Controller, Tray]);
}
