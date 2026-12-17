use super::*;
use crate::config::{Config, TroubleshootingConfig};

#[test]
fn rotation_keeps_the_last_starts() {
    let dir = tempfile::tempdir().unwrap();
    for start in 0..5 {
        let (mut f, _) = open_rotated(dir.path()).unwrap();
        writeln!(f, "start {start}").unwrap();
    }
    let files = files(dir.path());
    let names: Vec<String> = files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["lodestar.2.log", "lodestar.1.log", "lodestar.log"]);
    let texts: Vec<String> = files.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert_eq!(texts, ["start 2\n", "start 3\n", "start 4\n"]);
    let mode = std::fs::metadata(dir.path().join(FILE)).unwrap().permissions();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777, 0o600);
}

#[test]
fn a_big_file_moves_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut st =
        FileState { file: open_rotated(dir.path()), dir: Some(dir.path().to_path_buf()), early: vec![], offset: 0 };
    let line = "x".repeat(1024) + "\n";
    for _ in 0..(ROTATE_AT / 1024 + 2) {
        st.write(&line);
    }
    assert_eq!(files(dir.path()).len(), 2);
    assert!(std::fs::metadata(dir.path().join(FILE)).unwrap().len() < ROTATE_AT);
}

#[test]
fn early_lines_wait_and_are_capped() {
    let mut st = FileState { file: None, dir: None, early: vec![], offset: 0 };
    for i in 0..EARLY_LINES + 10 {
        st.write(&format!("{i}\n"));
    }
    assert_eq!(st.early.len(), EARLY_LINES);
}

#[test]
fn levels_for_the_file() {
    assert_eq!(file_level("lodestar::scan", false), LevelFilter::Info);
    assert_eq!(file_level("lodestar", true), LevelFilter::Debug);
    assert_eq!(file_level("zbus::conn", true), LevelFilter::Warn);
    assert_eq!(file_level("lodestarish", true), LevelFilter::Warn);
}

#[test]
fn lines_and_times() {
    // 2026-12-17 14:30:00.123 UTC, shown at UTC+01:00.
    let ms = 1_765_981_800_123;
    assert_eq!(stamp(ms, 3600), "2025-12-17 15:30:00.123");
    assert_eq!(
        format_line(ms, 0, Level::Warn, "lodestar::x", "hello"),
        "2025-12-17 14:30:00.123 WARN  lodestar::x: hello\n"
    );
    assert_eq!(offset_words(-(5 * 3600 + 1800)), "-05:30");
}

#[test]
fn detailed_logging_is_off_by_default_and_ends_by_itself() {
    let c = Config::default();
    assert!(!c.troubleshooting.detailed_on(1000));
    // Off writes nothing to config.toml.
    assert!(!toml::to_string(&c).unwrap().contains("troubleshooting"));
    let mut t = TroubleshootingConfig::default();
    t.set_detailed(true, 1000);
    assert!(t.detailed_on(1000 + DETAILED_DAYS * 86_400 - 1));
    assert!(!t.detailed_on(1000 + DETAILED_DAYS * 86_400));
    assert!(!t.expire(1000));
    assert!(t.expire(1000 + DETAILED_DAYS * 86_400));
    assert!(t.is_default());
    t.set_detailed(true, 5);
    t.set_detailed(false, 6);
    assert!(t.is_default());
}
