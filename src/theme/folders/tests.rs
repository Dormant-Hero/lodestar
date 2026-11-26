use super::*;
use std::os::unix::ffi::OsStrExt;

fn theme(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("theme.toml"), format!("[theme]\nname = \"{name}\"\n")).unwrap();
}

fn keys(found: &[Found]) -> Vec<&str> {
    found.iter().map(|f| f.key.as_str()).collect()
}

#[test]
fn one_theme_per_folder_or_several_in_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    theme(&d.join("single"), "Single");
    theme(&d.join("pack/night"), "Night");
    theme(&d.join("pack/day"), "Day");
    std::fs::create_dir_all(d.join("pack/previews")).unwrap();
    std::fs::write(d.join("pack/README.md"), "two themes").unwrap();
    // Never deeper than one level.
    theme(&d.join("deep/a/b"), "Too deep");
    let (found, unreadable) = scan(d).unwrap();
    assert_eq!(keys(&found), ["pack/day", "pack/night", "single"]);
    assert_eq!(found[0].dir, d.join("pack/day"));
    assert_eq!(found[0].meta.name, "Day");
    assert_eq!(unreadable.len(), 1);
    assert_eq!(unreadable[0].key.as_deref(), Some("deep"));
    assert!(unreadable[0].reason.contains("no theme.toml"));
}

#[test]
fn hidden_folders_are_never_themes() {
    let dir = tempfile::tempdir().unwrap();
    theme(&dir.path().join(".shelf.old-1-2"), "Aside");
    theme(&dir.path().join(".git"), "Git");
    theme(&dir.path().join("repo/.hidden"), "Hidden");
    theme(&dir.path().join("repo/shown"), "Shown");
    let (found, unreadable) = scan(dir.path()).unwrap();
    assert_eq!(keys(&found), ["repo/shown"]);
    assert!(unreadable.is_empty());
}

#[test]
fn links_are_followed_at_the_top_only() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    theme(&elsewhere.path().join("mine"), "Mine");
    let themes = dir.path().join("themes");
    std::fs::create_dir(&themes).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("mine"), themes.join("mine")).unwrap();
    std::fs::create_dir(themes.join("repo")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), themes.join("repo/sneaky")).unwrap();
    let (found, unreadable) = scan(&themes).unwrap();
    assert_eq!(keys(&found), ["mine"]);
    assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    assert_eq!(unreadable[0].key.as_deref(), Some("repo/sneaky"));
    assert!(unreadable[0].reason.contains("is a link"), "{}", unreadable[0].reason);
}

#[test]
fn what_cant_be_read_is_listed_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::create_dir(d.join("zero")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", d.join("zero/theme.toml")).unwrap();
    std::fs::create_dir(d.join("broken")).unwrap();
    std::fs::write(d.join("broken/theme.toml"), "this is = = not toml").unwrap();
    let bad = std::ffi::OsStr::from_bytes(b"night\xff");
    theme(&d.join(bad), "Bad name");
    let (found, unreadable) = scan(d).unwrap();
    assert!(found.is_empty());
    let by_name = |n: &str| unreadable.iter().find(|u| u.name.starts_with(n)).unwrap();
    assert!(by_name("zero").reason.contains("outside the theme's folder"));
    assert_eq!(by_name("broken").key.as_deref(), Some("broken"));
    let named = by_name("night");
    assert_eq!(named.key, None);
    assert!(named.reason.contains("isn't valid text"));
}

#[test]
fn a_theme_whose_desktop_views_are_broken_is_still_listed() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("desk");
    std::fs::create_dir(&d).unwrap();
    std::fs::write(
        d.join("theme.toml"),
        "[theme]\nname = \"Desk\"\n[[desktop.views.page.elements]]\ntype = \"hologram\"\n[desktop.views.row]\nelements = 5\n",
    )
    .unwrap();
    let (found, unreadable) = scan(dir.path()).unwrap();
    assert_eq!(keys(&found), ["desk"]);
    assert!(unreadable.is_empty());
}

#[test]
fn a_themes_folder_that_cant_be_listed_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    // Gone: the data folder is there but the themes folder in it isn't.
    assert!(scan(&dir.path().join("missing")).is_err());
    // Not a folder at all.
    std::fs::write(dir.path().join("file"), "not a folder").unwrap();
    assert!(scan(&dir.path().join("file")).is_err());
}

#[test]
fn a_repository_folder_that_cant_be_listed_says_why() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("pack");
    theme(&pack.join("night"), "Night");
    std::fs::set_permissions(&pack, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&pack).is_ok() {
        return; // the mode doesn't bind this user, so there is nothing to see
    }
    let scanned = scan(dir.path());
    std::fs::set_permissions(&pack, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (found, unreadable) = scanned.unwrap();
    assert!(found.is_empty());
    assert_eq!(unreadable.len(), 1, "{unreadable:?}");
    assert_eq!(unreadable[0].key.as_deref(), Some("pack"));
    assert!(unreadable[0].reason.contains("can't be read"), "{}", unreadable[0].reason);
}
