use super::*;
use crate::saves::emu::tests::write;
use std::fs;

/// A made-up save folder.
fn save() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("TEST12345DATA");
    write(&dir.join("main.bin"), b"four");
    write(&dir.join("slots/one/data"), b"12");
    fs::create_dir_all(dir.join("slots/two")).unwrap();
    fs::create_dir_all(dir.join("cache")).unwrap();
    (t, dir)
}

fn paths(v: &[&str]) -> Vec<PathBuf> {
    v.iter().map(PathBuf::from).collect()
}

#[test]
fn all_of_a_folder_is_listed_with_what_is_empty() {
    let (t, dir) = save();
    let l = list(&dir, &[]).unwrap();
    assert_eq!(l.files, paths(&["main.bin", "slots/one/data"]));
    assert_eq!(l.folders, paths(&["cache", "slots", "slots/one", "slots/two"]));
    assert_eq!((l.empty, l.bytes), (paths(&["cache", "slots/two"]), 6));
    // What the player left out isn't looked at, nor is its folder empty for it.
    let l = list(&dir, &[dir.join("slots/one/data"), dir.join("cache")]).unwrap();
    assert_eq!((l.files, l.empty), (paths(&["main.bin"]), paths(&["slots/two"])));
    assert_eq!(list(&t.path().join("gone"), &[]), Ok(Listed::default()));
}

#[test]
fn a_folder_with_something_that_cant_be_stored_isnt_listed() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt, fs::symlink};
    let (t, dir) = save();
    let link = dir.join("slots/link");
    symlink(t.path(), &link).unwrap();
    assert_eq!(list(&dir, &[]), Err(NotWhole::NotPlain("link".into())));
    fs::remove_file(&link).unwrap();
    let odd = dir.join(std::ffi::OsStr::from_bytes(b"\xff"));
    fs::write(&odd, b"x").unwrap();
    assert_eq!(list(&dir, &[]), Err(NotWhole::Name));
    fs::remove_file(&odd).unwrap();
    // The folder itself is a link, or a file.
    let to = t.path().join("to");
    symlink(&dir, &to).unwrap();
    assert_eq!(list(&to, &[]), Err(NotWhole::NotPlain("to".into())));
    assert_eq!(list(&dir.join("main.bin"), &[]), Err(NotWhole::NotPlain("main.bin".into())));
    let closed = dir.join("slots/two");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&closed).is_err() {
        assert_eq!(list(&dir, &[]), Err(NotWhole::Unread));
    }
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn what_the_backup_doesnt_have_goes() {
    let (_t, dir) = save();
    let here = list(&dir, &[]).unwrap();
    let files = |v: &[&str]| paths(v).into_iter().collect::<HashSet<_>>();
    // Its empty folders stay, those only here go.
    let (gone, folders) = to_go(&here, &files(&["main.bin"]), &paths(&["slots/two"]));
    assert_eq!((gone, folders), (paths(&["slots/one/data"]), paths(&["cache", "slots/one"])));
    let (gone, folders) = to_go(&here, &files(&["main.bin", "slots/one/data", "new"]), &here.empty);
    assert!(gone.is_empty() && folders.is_empty());
}

#[test]
fn only_the_old_and_the_new_files_are_expected() {
    let (_t, dir) = save();
    let mut e = Expected::new(&[dir.join("cache")]);
    let then = HashMap::from([(PathBuf::from("main.bin"), archive::sha_file(&dir.join("slots/one/data")).unwrap())]);
    e.add(&dir, &list(&dir, &[]).unwrap(), &then).unwrap();
    assert!(e.holds());
    fs::write(dir.join("main.bin"), b"12").unwrap();
    fs::remove_file(dir.join("slots/one/data")).unwrap();
    write(&dir.join("cache/x"), b"left out");
    assert!(e.holds(), "the backup's file is there, another is on its way");
    fs::write(dir.join("main.bin"), b"five!").unwrap();
    assert!(!e.holds());
    fs::write(dir.join("main.bin"), b"four").unwrap();
    write(&dir.join("new"), b"x");
    assert!(!e.holds());
}

#[test]
fn why_a_folder_isnt_backed_up_is_said() {
    let key = NotWhole::Refused("a.rap".into(), Refused::Private).line("~/saves/TEST12345");
    assert_eq!(
        key,
        "Lodestar doesn't back up the save folder ~/saves/TEST12345: a.rap in it is a key or a licence. Such a folder is \
         only backed up whole."
    );
    let large = NotWhole::TooLarge.line("~/saves");
    assert_eq!(large, "This game's saves in ~/saves are larger than 2.0 GB together, so they aren't backed up.");
}
