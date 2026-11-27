use super::*;
use crate::test_support::within;

fn refused(root: &Path, rel: &str, limit: u64) -> String {
    let (root, rel) = (root.to_path_buf(), rel.to_string());
    within(5, move || read_text(&root, &rel, limit)).expect_err("refused").to_string()
}

#[test]
fn links_out_of_the_folder_devices_and_fifos_are_refused_unread() {
    let dir = tempfile::tempdir().unwrap();
    let theme = dir.path().join("theme");
    std::fs::create_dir(&theme).unwrap();
    std::os::unix::fs::symlink("/dev/zero", theme.join("theme.toml")).unwrap();
    let e = refused(&theme, "theme.toml", THEME_FILE_LIMIT);
    assert!(e.contains("theme.toml") && e.contains("outside the theme's folder"), "{e}");
    std::fs::remove_file(theme.join("theme.toml")).unwrap();
    std::fs::write(dir.path().join("private.txt"), "secret = 1").unwrap();
    std::os::unix::fs::symlink(dir.path().join("private.txt"), theme.join("theme.toml")).unwrap();
    let e = refused(&theme, "theme.toml", THEME_FILE_LIMIT);
    assert!(e.contains("outside") && !e.contains("secret"), "{e}");
    std::fs::remove_file(theme.join("theme.toml")).unwrap();
    let fifo = std::ffi::CString::new(theme.join("theme.toml").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let e = refused(&theme, "theme.toml", THEME_FILE_LIMIT);
    assert!(e.contains("isn't a regular file"), "{e}");
    for rec in ["install.toml", "playnite-import.toml", "banners.toml"] {
        std::os::unix::fs::symlink("/dev/zero", theme.join(rec)).unwrap();
        assert!(refused(&theme, rec, RECORD_LIMIT).contains(rec));
    }
}

#[test]
fn paths_that_leave_the_folder_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for rel in ["../x.toml", "/etc/passwd", "~/x.toml", "a\\b.toml", "a/../../x.toml"] {
        assert!(read_text(dir.path(), rel, RECORD_LIMIT).is_err(), "{rel}");
    }
    assert!(read_text(dir.path(), "nothing.toml", RECORD_LIMIT).unwrap_err().to_string().contains("missing"));
}

#[test]
fn the_size_limit_holds_to_the_byte() {
    let dir = tempfile::tempdir().unwrap();
    let limit = THEME_FILE_LIMIT as usize;
    let mut text = String::from("# padding\n");
    text.push_str(&"#".repeat(limit - text.len()));
    std::fs::write(dir.path().join("theme.toml"), &text).unwrap();
    let ok = read_text(dir.path(), "theme.toml", THEME_FILE_LIMIT).unwrap();
    assert_eq!(ok.len(), limit);
    assert!(ThemeFile::parse(&ok).is_ok());
    text.push('#');
    std::fs::write(dir.path().join("theme.toml"), &text).unwrap();
    let e = refused(dir.path(), "theme.toml", THEME_FILE_LIMIT);
    assert!(e.contains("larger than 4 MB"), "{e}");
}

#[test]
fn a_theme_folder_that_is_itself_a_link_reads() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("elsewhere");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("theme.toml"), "[theme]\nname = \"Linked\"\n").unwrap();
    std::os::unix::fs::symlink(&real, dir.path().join("linked")).unwrap();
    let text = read_text(&dir.path().join("linked"), "theme.toml", THEME_FILE_LIMIT).unwrap();
    assert_eq!(header(&text).unwrap().name, "Linked");
}

#[test]
fn deep_nesting_fails_to_parse_without_a_crash() {
    // The toml crate's own limit, which keeps every later walk of a table safe.
    let arrays = format!("a = {}{}", "[".repeat(10_000), "]".repeat(10_000));
    let tables = format!("a = {}{}", "{ b = ".repeat(10_000), "}".repeat(10_000));
    let dotted = format!("{} = 1", vec!["k"; 10_000].join("."));
    for text in [arrays, tables, dotted] {
        assert!(within(5, move || read_table(&text).is_err()));
    }
    // And ours, below it.
    let deep = format!("a = {}1{}", "[".repeat(70), "]".repeat(70));
    assert!(read_table(&deep).unwrap_err().to_string().contains("64 deep"));
}

#[test]
fn the_header_reads_an_older_file_and_skips_what_it_cant_read() {
    let meta = header("[theme]\nname = \"Old\"\naspect = \"wide\"\n[games]\nelements = 5\n").unwrap();
    assert_eq!(meta.name, "Old");
    assert_eq!(meta.format, crate::theme::model::FORMAT);
    assert_eq!(meta.unread.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["aspect"]);
    // An older format's number is an older file to the header too, as it is to the full load.
    for older in ["[theme]\nname = \"One\"\nformat = 1\n", "[theme]\nname = \"Two\"\nformat = 2\n"] {
        assert_eq!(header(older).unwrap().format, ThemeFile::parse(older).unwrap().theme.format, "{older}");
    }
}

#[test]
fn a_desktop_only_theme_is_kept_out_of_controller_mode_by_its_header() {
    // What 0.18's importer and a format 2 build wrote for a desktop theme.
    for src in
        ["[theme]\nname = \"D\"\ncontroller = false\n", "[theme]\nname = \"D\"\nformat = 2\ncontroller = false\n"]
    {
        let meta = header(src).unwrap();
        assert!(!meta.controller_mode, "{src}");
        assert!(meta.unread.is_empty(), "{src}: {:?}", meta.unread);
    }
    assert!(header("[theme]\nname = \"C\"\n").unwrap().controller_mode);
}

#[test]
fn a_table_built_elsewhere_is_held_to_the_depth_limit_too() {
    let mut v = toml::Value::Integer(1);
    for _ in 0..70 {
        v = toml::Value::Array(vec![v]);
    }
    let mut t = Table::new();
    t.insert("a".into(), v);
    assert!(ThemeFile::deserialize_table(&t).unwrap_err().to_string().contains("64 deep"));
}

#[test]
fn the_header_reads_only_the_theme_table() {
    // The views are left to the full load, which holds them to the limits.
    let deep = format!("[theme]\nname = \"Deep\"\n[games]\nnote = {}1{}\n", "[".repeat(70), "]".repeat(70));
    assert_eq!(header(&deep).unwrap().name, "Deep");
    assert!(ThemeFile::parse(&deep).is_err());
    let big = format!("[theme]\nname = \"Big\"\n# {}\n", "x".repeat(THEME_FILE_LIMIT as usize));
    assert!(header(&big).unwrap_err().to_string().contains("larger than"));
}
