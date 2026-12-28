use super::*;
use crate::saves::emu::tests::write;
use std::fs;
use std::os::unix::ffi::OsStrExt;

pub(crate) const QUEST: &str = "BASLUS-12345QUEST";
pub(crate) const RACER: &str = "BESLES-54321RACER";

/// The first block of a formatted card.
pub(crate) fn superblock() -> Vec<u8> {
    let mut b = ps2card::MAGIC.to_vec();
    b.resize(8192, 7);
    b
}

/// PCSX2's note of a folder with these files.
fn index(files: &[&str]) -> String {
    let mut out = "$ROOT:\n  timeCreated: 1\n  timeModified: 2\n".to_string();
    for (i, f) in files.iter().enumerate() {
        out += &format!("{f}: {{order: {},timeCreated: 1,timeModified: 2}}\n", i + 1);
    }
    out
}

/// A save on the card `dir`, as PCSX2 writes it: its files, by name and what is in them.
pub(crate) fn save(dir: &Path, folder: &str, files: &[(&str, &str)]) {
    for (name, text) in files {
        write(&dir.join(folder).join(name), text.as_bytes());
    }
    let names: Vec<&str> = files.iter().map(|f| f.0).collect();
    write(&dir.join(folder).join(NOTE), index(&names).as_bytes());
}

/// A formatted card with Quest's and Racer's saves, and the console's settings.
pub(crate) fn card(dir: &Path, quest: &str, racer: &str) {
    write(&dir.join(SUPERBLOCK), &superblock());
    save(dir, "BADATA-SYSTEM", &[("BXDATA-SYSTEM", "settings")]);
    save(dir, QUEST, &[("icon.sys", "icon"), ("save", quest)]);
    save(dir, RACER, &[("save", racer)]);
}

fn setup() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("Mcd001.ps2");
    card(&dir, "q1", "r1");
    (t, dir)
}

fn folders(saves: &[Save]) -> Vec<&str> {
    saves.iter().map(|s| s.folder.as_str()).collect()
}

#[test]
fn what_belongs_to_a_card() {
    let (_t, dir) = setup();
    save(&dir, "_pcsx2_deleted_BASLUS-99999OLD", &[("save", "x")]);
    write(&dir.join("notes.txt"), b"x");
    write(&dir.join("_pcsx2_other"), b"x");
    write(&dir.join(QUEST).join("_pcsx2_meta/save"), b"x");
    fs::create_dir_all(dir.join("BASLUS-00001NONE/sub")).unwrap();
    let l = list(&dir).unwrap();
    let files: Vec<String> = l.files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    assert_eq!(
        files,
        [
            "BADATA-SYSTEM/BXDATA-SYSTEM",
            "BADATA-SYSTEM/_pcsx2_index",
            "BASLUS-12345QUEST/_pcsx2_index",
            "BASLUS-12345QUEST/_pcsx2_meta/save",
            "BASLUS-12345QUEST/icon.sys",
            "BASLUS-12345QUEST/save",
            "BESLES-54321RACER/_pcsx2_index",
            "BESLES-54321RACER/save",
            "_pcsx2_superblock",
        ]
    );
    assert!(l.files.iter().all(|f| belongs(f)) && l.folders.contains(&"BASLUS-00001NONE/sub".into()));
    for no in ["", "notes.txt", "_pcsx2_other", "_pcsx2_deleted_BASLUS-99999OLD/save", "../x/y", "/x/y"] {
        assert!(!belongs(Path::new(no)), "{no}");
    }
    assert_eq!(folders(&read(&dir).unwrap()), ["BADATA-SYSTEM", QUEST, RACER], "an empty folder is no save");
    assert_eq!(folders(&names(&dir).unwrap()), ["BADATA-SYSTEM", QUEST, RACER]);
    assert_eq!(list(&dir.join("gone")).unwrap(), Listed::default());
}

/// Whole or not at all: a card with one file left out would lose it on a restore.
#[test]
fn a_card_with_something_else_in_it_isnt_read() {
    let (t, dir) = setup();
    let other = t.path().join("other");
    save(&other, QUEST, &[("save", "x")]);
    std::os::unix::fs::symlink(other.join(QUEST), dir.join("BASLUS-00002LINK")).unwrap();
    assert!(list(&dir).is_err() && read(&dir).is_err());
    fs::remove_file(dir.join("BASLUS-00002LINK")).unwrap();
    std::os::unix::fs::symlink(other.join(QUEST).join("save"), dir.join(QUEST).join("link")).unwrap();
    assert!(list(&dir).is_err());
    fs::remove_file(dir.join(QUEST).join("link")).unwrap();
    // (Right in the card, a file isn't the card's, so what it is doesn't matter.)
    std::os::unix::fs::symlink(other.join(QUEST).join("save"), dir.join("link")).unwrap();
    assert!(list(&dir).is_ok());
    let odd = std::ffi::OsStr::from_bytes(b"sa\xffve");
    fs::write(dir.join(RACER).join(odd), b"x").unwrap();
    assert!(list(&dir).is_err(), "a name no backup can hold");
    fs::remove_file(dir.join(RACER).join(odd)).unwrap();
    fs::create_dir_all(dir.join(RACER).join("1/2/3/4/5/6/7/8/9/10")).unwrap();
    assert!(list(&dir).is_err());
    assert!(list(&dir.join(SUPERBLOCK)).is_err(), "a file");
}

#[test]
fn which_folder_is_a_card() {
    let (t, dir) = setup();
    assert!(is_card(&dir));
    fs::remove_file(dir.join(SUPERBLOCK)).unwrap();
    assert!(is_card(&dir), "its first block was lost, the saves are there");
    let other = t.path().join("Other.ps2");
    write(&other.join("sub/file"), b"x");
    assert!(!is_card(&other) && !is_card(&t.path().join("gone")));
    save(&other, "_pcsx2_deleted_BASLUS-99999OLD", &[("save", "x")]);
    assert!(!is_card(&other));
    write(&other.join(SUPERBLOCK), b"");
    assert!(is_card(&other), "a new one, not formatted yet");
}

#[test]
fn a_save_that_changed_is_told_apart() {
    let (_t, dir) = setup();
    let was = read(&dir).unwrap();
    write(&dir.join(QUEST).join("save"), b"q2");
    save(&dir, "BASLUS-77777NEW", &[("save", "x")]);
    let c = ps2card::compare(&was, &read(&dir).unwrap());
    assert_eq!((folders(&c.changed), folders(&c.new)), (vec![QUEST], vec!["BASLUS-77777NEW"]));
}

#[test]
fn when_it_was_written() {
    let (_t, dir) = setup();
    let at = |s: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
    let set = |p: &Path, s: u64| {
        let f = fs::File::open(p).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(at(s))).unwrap();
    };
    let l = list(&dir).unwrap();
    l.files.iter().chain(&l.folders).for_each(|f| set(&dir.join(f), 1000));
    // (A folder's own time doesn't change with what is written into its files.)
    set(&dir.join(QUEST).join("save"), 2000);
    assert_eq!(written(&dir), Some(at(2000)));
    assert_eq!(written(&dir.join("gone")), None);
}

#[test]
fn what_is_half_written_shows() {
    let (_t, dir) = setup();
    let now = || damage_here(&dir).unwrap();
    assert_eq!(now(), Damage::default());
    let of = |saves: &[&str]| Damage { card: false, saves: saves.iter().map(|s| s.to_string()).collect() };
    // A file its folder's list names isn't there; the list is cut off, empty, or something else.
    fs::remove_file(dir.join(QUEST).join("save")).unwrap();
    assert_eq!(now(), of(&[QUEST]));
    write(&dir.join(QUEST).join("save"), b"q1");
    for bad in ["", "$ROOT: {timeCr", "- a\n- b\n", "\u{1}"] {
        write(&dir.join(RACER).join(NOTE), bad.as_bytes());
        assert_eq!(now(), of(&[RACER]), "{bad:?}");
    }
    write(&dir.join(RACER).join(NOTE), b"\xff\xfe");
    assert_eq!(now(), of(&[RACER]));
    // Without one PCSX2 goes by the files themselves.
    fs::remove_file(dir.join(RACER).join(NOTE)).unwrap();
    assert_eq!(now(), Damage::default());
    for bad in [&superblock()[..512], b"", &[0xff; SUPERBLOCK_LEN]] {
        write(&dir.join(SUPERBLOCK), bad);
        assert_eq!(now(), Damage { card: true, ..Default::default() });
    }
    fs::remove_file(dir.join(SUPERBLOCK)).unwrap();
    assert!(now().card);
}

/// Names a folder can't have are written another way there, and a list may be written in one line.
#[test]
fn a_whole_list_is_never_taken_for_a_damaged_one() {
    let (_t, dir) = setup();
    let lists = [
        "{$ROOT: {timeCreated: 1,timeModified: 2},save: {order: 1}}".to_string(),
        "'$ROOT':\n  timeCreated: 1\n'a:b?. ':\n  order: 1\nsave: {order: 2}\nsub: {order: 3}\n".to_string(),
        "\"a%b\": {order: 1}\nsave: 3\n".to_string(),
    ];
    write(&dir.join(RACER).join("a_b?__"), b"x");
    write(&dir.join(RACER).join("a_b"), b"x");
    write(&dir.join(RACER).join("sub/x"), b"x");
    for l in lists {
        write(&dir.join(RACER).join(NOTE), l.as_bytes());
        assert_eq!(damage_here(&dir).unwrap(), Damage::default(), "{l}");
    }
}
