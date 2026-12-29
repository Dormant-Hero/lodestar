use super::*;
use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::atomic::AtomicBool;

/// A fake game: `<tmp>/games/Game` with a `Bin` folder holding the program and a game-shipped
/// `libxess.dll`, a mod payload staged in `<tmp>/stage`, and a store in `<tmp>/data`.
struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    bin: PathBuf,
    stage: PathBuf,
    store: Store,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("games/Game");
    let bin = root.join("Bin");
    std::fs::create_dir_all(bin.join("Data")).unwrap();
    std::fs::write(bin.join("Game.exe"), b"MZ game program").unwrap();
    std::fs::write(bin.join("libxess.dll"), b"the game's own xess").unwrap();
    std::fs::set_permissions(bin.join("libxess.dll"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::new(1_600_000_000, 123_000_000);
    std::fs::File::options()
        .write(true)
        .open(bin.join("libxess.dll"))
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(old))
        .unwrap();
    std::fs::write(bin.join("Data/level.pak"), b"level data").unwrap();
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(stage.join("D3D12_Optiscaler")).unwrap();
    std::fs::write(stage.join("OptiScaler.dll"), b"opti dll").unwrap();
    std::fs::write(stage.join("OptiScaler.ini"), b"[Upscalers]\nDx12Upscaler=auto\n").unwrap();
    std::fs::write(stage.join("libxess.dll"), b"newer xess").unwrap();
    std::fs::write(stage.join("D3D12_Optiscaler/D3D12Core.dll"), b"agility").unwrap();
    let store = Store::new(&tmp.path().join("data"), "optiscaler", "42");
    Fixture { _tmp: tmp, root, bin, stage, store }
}

impl Fixture {
    fn changes(&self) -> Vec<FileChange> {
        let c = |rel: &str, src: &str| FileChange {
            rel: rel.into(),
            source: self.stage.join(src),
            editable: rel.ends_with(".ini"),
        };
        vec![
            c("dxgi.dll", "OptiScaler.dll"),
            c("OptiScaler.ini", "OptiScaler.ini"),
            c("libxess.dll", "libxess.dll"),
            c("D3D12_Optiscaler/D3D12Core.dll", "D3D12_Optiscaler/D3D12Core.dll"),
        ]
    }
    fn install(&self, faults: &Faults) -> Result<Installed, Error> {
        self.install_with(faults, &AtomicBool::new(false))
    }
    fn install_with(&self, faults: &Faults, cancel: &AtomicBool) -> Result<Installed, Error> {
        let changes = self.changes();
        let req = Request {
            target: &self.bin,
            game_root: &self.root,
            changes: &changes,
            meta: BTreeMap::new(),
            expect: None,
        };
        install(&self.store, &req, cancel, faults)
    }
}

/// Every file and folder under `dir`: contents, mode and modified time of files; folders by
/// name.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            let rel = p.strip_prefix(base).unwrap().to_path_buf();
            if m.is_dir() {
                out.insert(rel, "dir".into());
                walk(base, &p, out);
            } else if m.file_type().is_symlink() {
                out.insert(rel, format!("link to {:?}", std::fs::read_link(&p).unwrap()));
            } else {
                let bytes = std::fs::read(&p).unwrap();
                out.insert(
                    rel,
                    format!("{:?} {:o} {}.{}", bytes, m.permissions().mode() & 0o7777, m.mtime(), m.mtime_nsec()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn install_then_revert_leaves_the_folder_exactly_as_it_was() {
    let f = fixture();
    let before = snapshot(&f.root);
    let done = f.install(&Faults::default()).unwrap();
    assert_eq!(done, Installed { added: 3, replaced: 1 });
    assert_eq!(std::fs::read(f.bin.join("dxgi.dll")).unwrap(), b"opti dll");
    assert_eq!(std::fs::read(f.bin.join("libxess.dll")).unwrap(), b"newer xess");
    // The replaced file keeps its mode while it is ours.
    assert_eq!(std::fs::metadata(f.bin.join("libxess.dll")).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(check(&f.store), Check::Intact);
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert!(r.clean(), "{r:?}");
    assert_eq!(r.restored, [PathBuf::from("libxess.dll")]);
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.dir.exists(), "journal and backups are gone");
    assert_eq!(check(&f.store), Check::NotInstalled);
}

#[test]
fn preview_lists_added_replaced_and_new_folders() {
    let f = fixture();
    let changes = f.changes();
    let req = Request { target: &f.bin, game_root: &f.root, changes: &changes, meta: BTreeMap::new(), expect: None };
    let pv = preview(&req).unwrap();
    assert_eq!(pv.replaced, [PathBuf::from("libxess.dll")]);
    assert_eq!(pv.added.len(), 3);
    assert_eq!(pv.new_dirs, [PathBuf::from("D3D12_Optiscaler")]);
    assert_eq!(pv.target, std::fs::canonicalize(&f.bin).unwrap());
}

#[test]
fn a_crash_at_any_point_of_an_install_is_undone_by_recovery() {
    for n in 0..4 {
        let f = fixture();
        let before = snapshot(&f.root);
        let e = f.install(&Faults { crash_after_files: Some(n), ..Default::default() }).unwrap_err();
        assert!(matches!(e, Error::Crashed));
        assert_eq!(check(&f.store), Check::Unfinished);
        let r = recover(&f.store).expect("something to settle");
        assert!(r.clean(), "after {n} files: {r:?}");
        assert_eq!(snapshot(&f.root), before, "after {n} files");
        assert!(recover(&f.store).is_none());
    }
}

#[test]
fn a_half_written_file_is_removed_by_recovery() {
    for n in 0..4 {
        let f = fixture();
        let before = snapshot(&f.root);
        assert!(f.install(&Faults { partial_write_at: Some(n), ..Default::default() }).is_err());
        assert_ne!(snapshot(&f.root), before, "the half file is there");
        assert!(recover(&f.store).unwrap().clean());
        assert_eq!(snapshot(&f.root), before);
    }
}

#[test]
fn a_failed_write_undoes_everything_at_once() {
    let f = fixture();
    let before = snapshot(&f.root);
    let e = f.install(&Faults { fail_write_at: Some(3), ..Default::default() }).unwrap_err();
    let Error::Write { undone, .. } = &e else { panic!("{e:?}") };
    assert!(undone.clean());
    assert!(e.to_string().contains("Everything Lodestar had changed was put back"), "{e}");
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.journal_path().exists());
}

#[test]
fn a_cancelled_install_undoes_itself() {
    let f = fixture();
    let before = snapshot(&f.root);
    let e = f.install_with(&Faults::default(), &AtomicBool::new(true)).unwrap_err();
    assert!(matches!(e, Error::Cancelled { .. }));
    assert_eq!(snapshot(&f.root), before);
}

#[test]
fn a_failed_backup_changes_nothing() {
    let f = fixture();
    let before = snapshot(&f.root);
    let e = f.install(&Faults { fail_backup: true, ..Default::default() }).unwrap_err();
    assert!(matches!(e, Error::Backup(..)), "{e:?}");
    assert!(e.to_string().contains("nothing was changed"));
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.journal_path().exists() && !f.store.backups_dir().exists());
}

#[test]
fn a_revert_cut_off_halfway_is_finished_by_recovery() {
    for n in 0..4 {
        let f = fixture();
        let before = snapshot(&f.root);
        f.install(&Faults::default()).unwrap();
        let _ = revert(&f.store, &Faults { crash_revert_after: Some(n), ..Default::default() });
        assert_eq!(f.store.journal().unwrap().unwrap().state, State::Reverting);
        assert!(recover(&f.store).unwrap().clean());
        assert_eq!(snapshot(&f.root), before, "cut after {n}");
    }
}

#[test]
fn files_changed_since_are_left_alone_and_named() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    // A game update replaced the game's xess again, and the player edited the INI.
    std::fs::write(f.bin.join("libxess.dll"), b"xess from a game update").unwrap();
    std::fs::write(f.bin.join("OptiScaler.ini"), b"[Upscalers]\nDx12Upscaler=xess\n").unwrap();
    assert_eq!(check(&f.store), Check::Changed { missing: vec![], different: vec!["libxess.dll".into()] });
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert!(!r.clean());
    // Settled all the same: the game's newer file stays on purpose, and nothing is recorded.
    assert!(r.settled() && !f.store.journal_path().exists(), "{r:?}");
    assert_eq!(r.left, [(PathBuf::from("libxess.dll"), Left::Changed)]);
    // The settings file the player edited is ours to take out.
    assert!(!f.bin.join("OptiScaler.ini").exists());
    assert_eq!(std::fs::read(f.bin.join("libxess.dll")).unwrap(), b"xess from a game update");
    assert!(!f.bin.join("dxgi.dll").exists(), "unchanged files are still removed");
    // The original that couldn't go back is kept for the player.
    assert_eq!(r.kept_backups.len(), 1);
    assert_eq!(std::fs::read(&r.kept_backups[0]).unwrap(), b"the game's own xess");
    assert!(r.summary().contains("libxess.dll"));
}

#[test]
fn a_file_removed_by_a_verify_is_reported_and_its_original_put_back() {
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    std::fs::remove_file(f.bin.join("dxgi.dll")).unwrap();
    assert_eq!(check(&f.store), Check::Changed { missing: vec!["dxgi.dll".into()], different: vec![] });
    assert!(revert(&f.store, &Faults::default()).unwrap().clean());
    assert_eq!(snapshot(&f.root), before);
}

#[test]
fn a_folder_with_files_of_others_stays() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    std::fs::write(f.bin.join("D3D12_Optiscaler/other.dll"), b"x").unwrap();
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert_eq!(r.kept_dirs, [PathBuf::from("D3D12_Optiscaler")]);
    assert!(f.bin.join("D3D12_Optiscaler/other.dll").exists());
    assert!(!f.bin.join("D3D12_Optiscaler/D3D12Core.dll").exists());
}

/// Running as root, permissions don't stop writes: the read-only tests mean nothing there.
fn root() -> bool {
    // SAFETY: plain libc call.
    unsafe { libc::geteuid() == 0 }
}

fn set_mode(p: &Path, mode: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_moved_game_folder_keeps_the_record_and_the_originals() {
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    let journal = std::fs::read(f.store.journal_path()).unwrap();
    // Steam's "Move install folder" (or a drive that isn't mounted yet).
    let moved = f.root.parent().unwrap().parent().unwrap().join("other-library/Game");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&f.root, &moved).unwrap();
    assert_eq!(check(&f.store), Check::FolderGone);
    for _ in 0..2 {
        let r = revert(&f.store, &Faults::default()).unwrap();
        assert!(r.folder_gone && !r.settled() && !r.clean(), "{r:?}");
        assert!(r.summary().contains("nothing was changed"), "{}", r.summary());
        // Nothing forgotten: the record as it was, the game's original kept.
        assert_eq!(std::fs::read(f.store.journal_path()).unwrap(), journal);
        assert_eq!(std::fs::read(f.store.backups_dir().join("2")).unwrap(), b"the game's own xess");
    }
    // The game is found at its new place: the record follows it, and Off works there.
    relocate(&f.store, &moved.join("Bin"), &moved).unwrap();
    assert_eq!(check(&f.store), Check::Intact);
    assert!(revert(&f.store, &Faults::default()).unwrap().clean());
    assert_eq!(snapshot(&moved), before);
    assert!(!f.store.dir.exists());
}

#[test]
fn an_unreadable_game_folder_changes_nothing() {
    if root() {
        return;
    }
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    set_mode(&f.bin, 0o000);
    let r = revert(&f.store, &Faults::default()).unwrap();
    set_mode(&f.bin, 0o755);
    assert!(r.folder_gone, "{r:?}");
    assert_eq!(f.store.journal().unwrap().unwrap().state, State::Installed);
    assert!(f.store.backups_dir().join("2").exists());
    assert!(f.bin.join("dxgi.dll").exists());
}

#[test]
fn the_record_only_follows_a_folder_holding_the_same_files() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    let journal = std::fs::read(f.store.journal_path()).unwrap();
    // A fresh copy of the game somewhere else, without what Lodestar put in.
    let other = f.root.parent().unwrap().join("Game2");
    std::fs::create_dir_all(other.join("Bin")).unwrap();
    std::fs::write(other.join("Bin/libxess.dll"), b"the game's own xess").unwrap();
    assert!(relocate(&f.store, &other.join("Bin"), &other).is_err());
    // A file changed at the new place is no match either.
    std::fs::remove_dir_all(&other).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    for e in walk_files(&f.root) {
        let to = other.join(&e);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(f.root.join(&e), &to).unwrap();
    }
    std::fs::write(other.join("Bin/dxgi.dll"), b"something else").unwrap();
    assert!(relocate(&f.store, &other.join("Bin"), &other).is_err());
    assert_eq!(std::fs::read(f.store.journal_path()).unwrap(), journal);
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
    snapshot(root).into_keys().filter(|p| root.join(p).is_file()).collect()
}

#[test]
fn forgetting_a_gone_game_keeps_its_originals() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    std::fs::remove_dir_all(&f.root).unwrap();
    let kept = forget_keeping(&f.store).unwrap().expect("originals kept");
    assert_eq!(std::fs::read(kept.join("originals/2")).unwrap(), b"the game's own xess");
    assert!(kept.join("record.json").is_file());
    assert_eq!(check(&f.store), Check::NotInstalled);
    assert!(!f.store.backups_dir().exists());
    // Nothing left to set aside.
    assert_eq!(forget_keeping(&f.store).unwrap(), None);
}

#[test]
fn an_unreadable_record_is_reported_and_can_be_set_aside() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    std::fs::write(f.store.journal_path(), b"{ not a record").unwrap();
    assert!(matches!(check(&f.store), Check::Unreadable(_)));
    assert!(revert(&f.store, &Faults::default()).is_err());
    let kept = forget_keeping(&f.store).unwrap().unwrap();
    assert_eq!(std::fs::read(kept.join("record.json")).unwrap(), b"{ not a record");
    assert!(kept.join("originals/2").is_file());
    assert_eq!(check(&f.store), Check::NotInstalled);
}

#[test]
fn a_revert_into_a_read_only_folder_keeps_the_record_of_what_is_left() {
    if root() {
        return;
    }
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    // The drive went read-only (an NTFS drive Windows left dirty), for the main folder only.
    set_mode(&f.bin, 0o555);
    let r = revert(&f.store, &Faults::default()).unwrap();
    set_mode(&f.bin, 0o755);
    assert!(r.record_kept && !r.settled(), "{r:?}");
    assert!(r.summary().contains("try again"), "{}", r.summary());
    // The file in the writable subfolder is out; the three in the main folder are recorded.
    assert_eq!(r.removed, [PathBuf::from("D3D12_Optiscaler/D3D12Core.dll")]);
    let j = f.store.journal().unwrap().unwrap();
    assert!(j.unfinished && j.state == State::Installed);
    let left: Vec<_> = j.entries.iter().map(|e| e.rel.clone()).collect();
    assert_eq!(left, [PathBuf::from("dxgi.dll"), "OptiScaler.ini".into(), "libxess.dll".into()]);
    assert_eq!(check(&f.store), Check::Partial);
    assert!(f.store.backups_dir().join("2").exists(), "the original stays with its record");
    // Once the folder can be written again, Off finishes.
    assert!(revert(&f.store, &Faults::default()).unwrap().clean());
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.dir.exists());
}

#[test]
fn a_damaged_backup_is_never_put_back() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    std::fs::write(f.store.backups_dir().join("2"), b"the game's own xesz").unwrap();
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert_eq!(r.left, [(PathBuf::from("libxess.dll"), Left::NoBackup)]);
    assert_eq!(std::fs::read(f.bin.join("libxess.dll")).unwrap(), b"newer xess");
    assert!(r.record_kept);
    assert_eq!(f.store.journal().unwrap().unwrap().entries.len(), 1);
}

#[test]
fn a_staged_file_that_changed_after_the_plan_is_never_written() {
    let f = fixture();
    let before = snapshot(&f.root);
    let e = f.install(&Faults { tamper_source_at: Some(0), ..Default::default() }).unwrap_err();
    assert!(matches!(e, Error::Write { .. }), "{e:?}");
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.journal_path().exists());
}

#[test]
fn an_original_that_changed_after_the_plan_is_never_overwritten() {
    let f = fixture();
    let e = f.install(&Faults { change_original_at: Some(2), ..Default::default() }).unwrap_err();
    assert!(e.to_string().contains("changed meanwhile"), "{e}");
    assert_eq!(std::fs::read(f.bin.join("libxess.dll")).unwrap(), b"the game's own update");
    assert!(!f.bin.join("dxgi.dll").exists() && !f.bin.join("OptiScaler.ini").exists());
}

#[test]
fn a_folder_that_changed_since_the_list_was_agreed_is_left_alone() {
    let f = fixture();
    let before = snapshot(&f.root);
    let changes = f.changes();
    let req = |expect| Request { target: &f.bin, game_root: &f.root, changes: &changes, meta: BTreeMap::new(), expect };
    let agreed = preview(&req(None)).unwrap();
    // A game update finished meanwhile and brought its own dxgi.dll.
    std::fs::write(f.bin.join("dxgi.dll"), b"the game's dxgi").unwrap();
    let e = install(&f.store, &req(Some(&agreed)), &AtomicBool::new(false), &Faults::default()).unwrap_err();
    assert!(matches!(e, Error::FolderChanged), "{e:?}");
    std::fs::remove_file(f.bin.join("dxgi.dll")).unwrap();
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.dir.exists());
    install(&f.store, &req(Some(&agreed)), &AtomicBool::new(false), &Faults::default()).unwrap();
}

#[test]
fn a_second_install_is_refused() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    assert!(matches!(f.install(&Faults::default()), Err(Error::AlreadyInstalled)));
}

fn refused(f: &Fixture, target: &Path, changes: &[FileChange]) -> Error {
    let req = Request { target, game_root: &f.root, changes, meta: BTreeMap::new(), expect: None };
    let before = snapshot(&f.root);
    let e = install(&f.store, &req, &AtomicBool::new(false), &Faults::default()).unwrap_err();
    assert_eq!(snapshot(&f.root), before);
    assert!(!f.store.journal_path().exists());
    e
}

#[test]
fn paths_outside_the_game_folder_are_refused() {
    let f = fixture();
    let one = |rel: &str| vec![FileChange { rel: rel.into(), source: f.stage.join("OptiScaler.dll"), editable: false }];
    // A target outside the game's folder, or reached through `..`.
    assert!(matches!(refused(&f, &f.stage, &one("dxgi.dll")), Error::Folder(_)));
    assert!(matches!(refused(&f, &f.bin.join("../../Other"), &one("dxgi.dll")), Error::Folder(_)));
    // File paths that climb out or are absolute.
    assert!(matches!(refused(&f, &f.bin, &one("../dxgi.dll")), Error::Unsafe(..)));
    assert!(matches!(refused(&f, &f.bin, &one("/etc/dxgi.dll")), Error::Unsafe(..)));
    // A folder where the file goes, and a file where a folder goes.
    assert!(matches!(refused(&f, &f.bin, &one("Data")), Error::Unsafe(..)));
    assert!(matches!(refused(&f, &f.bin, &one("Game.exe/x.dll")), Error::Unsafe(..)));
}

#[test]
fn links_are_never_written_through() {
    let f = fixture();
    let outside = f.stage.parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, f.bin.join("plugins")).unwrap();
    std::os::unix::fs::symlink(outside.join("victim.dll"), f.bin.join("dxgi.dll")).unwrap();
    let one = |rel: &str| vec![FileChange { rel: rel.into(), source: f.stage.join("OptiScaler.dll"), editable: false }];
    assert!(matches!(refused(&f, &f.bin, &one("plugins/x.asi")), Error::Unsafe(..)));
    assert!(matches!(refused(&f, &f.bin, &one("dxgi.dll")), Error::Unsafe(..)));
    // A target folder that is a link.
    assert!(matches!(refused(&f, &f.bin.join("plugins"), &one("x.dll")), Error::Folder(_)));
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn a_name_in_other_letters_is_a_conflict() {
    let f = fixture();
    std::fs::write(f.bin.join("DXGI.DLL"), b"another mod").unwrap();
    let one = vec![FileChange { rel: "dxgi.dll".into(), source: f.stage.join("OptiScaler.dll"), editable: false }];
    let e = refused(&f, &f.bin, &one);
    assert!(e.to_string().contains("DXGI.DLL"), "{e}");
}

#[test]
fn a_prefix_windows_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("pfx/drive_c");
    let sys = root.join("windows/system32");
    std::fs::create_dir_all(&sys).unwrap();
    std::fs::write(tmp.path().join("a.dll"), b"x").unwrap();
    let store = Store::new(&tmp.path().join("data"), "m", "1");
    let changes = vec![FileChange { rel: "dxgi.dll".into(), source: tmp.path().join("a.dll"), editable: false }];
    let req = Request { target: &sys, game_root: &root, changes: &changes, meta: BTreeMap::new(), expect: None };
    assert!(matches!(install(&store, &req, &AtomicBool::new(false), &Faults::default()), Err(Error::Folder(_))));
}

#[test]
fn a_broad_game_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.dll"), b"x").unwrap();
    let store = Store::new(&tmp.path().join("data"), "m", "1");
    let changes = vec![FileChange { rel: "dxgi.dll".into(), source: tmp.path().join("a.dll"), editable: false }];
    let req = Request {
        target: Path::new("/tmp"),
        game_root: Path::new("/tmp"),
        changes: &changes,
        meta: BTreeMap::new(),
        expect: None,
    };
    assert!(matches!(install(&store, &req, &AtomicBool::new(false), &Faults::default()), Err(Error::Folder(_))));
}

#[test]
fn the_journal_keeps_the_mods_own_notes() {
    let f = fixture();
    let changes = f.changes();
    let meta = BTreeMap::from([("version".to_string(), "0.9.5".to_string())]);
    let req = Request { target: &f.bin, game_root: &f.root, changes: &changes, meta, expect: None };
    install(&f.store, &req, &AtomicBool::new(false), &Faults::default()).unwrap();
    assert_eq!(f.store.installed().unwrap().meta["version"], "0.9.5");
}

#[test]
fn an_empty_folder_in_the_games_place_never_takes_its_originals() {
    // The game's folder is itself a mount point whose drive isn't mounted yet: an empty folder
    // of the system drive stands in its place.
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    let journal = std::fs::read(f.store.journal_path()).unwrap();
    let real = f.root.join("Bin.on-the-drive");
    std::fs::rename(&f.bin, &real).unwrap();
    std::fs::create_dir(&f.bin).unwrap();
    assert_eq!(check(&f.store), Check::FolderGone);
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert!(r.folder_gone && !r.settled(), "{r:?}");
    assert_eq!(walk_files(&f.bin), Vec::<PathBuf>::new(), "nothing was written into the stand-in");
    assert_eq!(std::fs::read(f.store.journal_path()).unwrap(), journal);
    assert_eq!(std::fs::read(f.store.backups_dir().join("2")).unwrap(), b"the game's own xess");
    // The drive is back: Off works.
    std::fs::remove_dir(&f.bin).unwrap();
    std::fs::rename(&real, &f.bin).unwrap();
    assert!(revert(&f.store, &Faults::default()).unwrap().clean());
    assert_eq!(snapshot(&f.root), before);
}

#[test]
fn another_drive_at_the_games_place_counts_only_with_every_file_the_same() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    // As if another filesystem were mounted at the same place now.
    let mut j = f.store.journal().unwrap().unwrap();
    j.fs = Some("/elsewhere ext4 UUID=another /".into());
    std::fs::write(f.store.journal_path(), serde_json::to_vec(&j).unwrap()).unwrap();
    assert_eq!(check(&f.store), Check::Intact, "the same files: the same folder");
    std::fs::write(f.bin.join("libxess.dll"), b"a file of another game").unwrap();
    assert_eq!(check(&f.store), Check::FolderGone);
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert!(r.folder_gone, "{r:?}");
    assert!(f.bin.join("dxgi.dll").exists() && f.store.backups_dir().join("2").exists());
}

#[test]
fn a_folder_that_goes_away_during_off_keeps_the_record_and_every_original() {
    for n in 1..=3 {
        let f = fixture();
        let before = snapshot(&f.root);
        f.install(&Faults::default()).unwrap();
        let r = revert(&f.store, &Faults { vanish_revert_after: Some(n), ..Default::default() }).unwrap();
        assert!(r.folder_gone && !r.settled() && !r.clean(), "after {n}: {r:?}");
        assert!(r.summary().contains("went away partway"), "{}", r.summary());
        assert_eq!(f.store.journal().unwrap().unwrap().state, State::Reverting, "after {n}");
        assert!(f.store.backups_dir().join("2").exists(), "after {n}");
        // The drive is back: the next start finishes it.
        std::fs::rename(f.bin.with_extension("away"), &f.bin).unwrap();
        assert!(recover(&f.store).unwrap().clean(), "after {n}");
        assert_eq!(snapshot(&f.root), before, "after {n}");
        assert!(!f.store.dir.exists(), "after {n}");
    }
}

#[test]
fn a_file_that_cant_be_read_is_never_taken_for_gone() {
    if root() {
        return;
    }
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    let dxgi = f.bin.join("dxgi.dll");
    let mode = std::fs::metadata(&dxgi).unwrap().permissions().mode();
    // A read error (a failing disk), stood in for by no read permission.
    set_mode(&dxgi, 0o000);
    let r = revert(&f.store, &Faults::default()).unwrap();
    set_mode(&dxgi, mode);
    assert!(r.left.iter().any(|(p, why)| p == Path::new("dxgi.dll") && matches!(why, Left::Failed(_))), "{r:?}");
    assert!(r.record_kept && !r.clean());
    let j = f.store.journal().unwrap().unwrap();
    assert_eq!(j.entries.iter().map(|e| e.rel.clone()).collect::<Vec<_>>(), [PathBuf::from("dxgi.dll")]);
    assert!(revert(&f.store, &Faults::default()).unwrap().clean());
    assert_eq!(snapshot(&f.root), before);
}

fn renumbered(f: &Fixture) {
    // After a restart (btrfs) or a replug the drive's device number is another one; the
    // filesystem is the same.
    let mut j = f.store.journal().unwrap().unwrap();
    assert!(j.fs.is_some(), "the filesystem is recorded");
    j.dev = j.dev.map(|d| d + 1);
    std::fs::write(f.store.journal_path(), serde_json::to_vec(&j).unwrap()).unwrap();
}

#[test]
fn a_renumbered_drive_is_still_the_games_folder() {
    // Steam's "Verify" put the game's own file back: Off still works.
    let f = fixture();
    let before = snapshot(&f.root);
    f.install(&Faults::default()).unwrap();
    renumbered(&f);
    std::fs::write(f.bin.join("libxess.dll"), b"the game's own xess").unwrap();
    assert!(matches!(check(&f.store), Check::Changed { .. }), "{:?}", check(&f.store));
    let r = revert(&f.store, &Faults::default()).unwrap();
    assert!(r.settled() && !f.bin.join("dxgi.dll").exists(), "{r:?}");
    // A game update replaced a file: still "changed", not gone.
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    renumbered(&f);
    std::fs::write(f.bin.join("libxess.dll"), b"xess from an update").unwrap();
    assert!(matches!(check(&f.store), Check::Changed { .. }));
    // A cut-off Off whose drive came back under a new number is finished at the next start.
    let g = fixture();
    g.install(&Faults::default()).unwrap();
    assert!(revert(&g.store, &Faults { crash_revert_after: Some(2), ..Default::default() }).is_ok());
    renumbered(&g);
    assert!(recover(&g.store).unwrap().clean());
    assert!(!g.bin.join("dxgi.dll").exists() && !g.store.dir.exists());
    let _ = before;
}

#[test]
fn a_cut_off_off_never_puts_originals_into_a_stand_in() {
    // The folder went away mid-Off and an empty folder of the same filesystem stands in its
    // place (a bind mount not made yet).
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    let r = revert(&f.store, &Faults { vanish_revert_after: Some(1), ..Default::default() }).unwrap();
    assert!(r.folder_gone);
    std::fs::create_dir(&f.bin).unwrap();
    let r = recover(&f.store).unwrap();
    assert!(r.folder_gone && !r.settled(), "{r:?}");
    assert_eq!(walk_files(&f.bin), Vec::<PathBuf>::new(), "nothing was written into the stand-in");
    assert!(f.store.backups_dir().join("2").exists());
    // The real folder is back: finished.
    std::fs::remove_dir(&f.bin).unwrap();
    std::fs::rename(f.bin.with_extension("away"), &f.bin).unwrap();
    assert!(recover(&f.store).unwrap().clean());
}

#[test]
fn the_mount_table_tells_a_drive_from_the_folder_it_is_mounted_on() {
    let info = "\
22 1 0:21 / / rw - btrfs /dev/nvme0n1p2 rw,subvol=/@
40 22 0:65 /@games /mnt/games rw - btrfs /dev/nvme0n1p2 rw,subvol=/@games
41 40 8:17 / /mnt/games/Big\\040Game rw - ntfs3 /dev/sdb1 rw
42 41 8:33 / /mnt/games/Big\\040Game rw - ext4 /dev/sdc1 rw
";
    let m = |p: &str| apply::mount_of(info, Path::new(p)).map(|(a, b, c, d)| format!("{a} {b} {c} {d}"));
    // Stacked on the same point: the last hides the others.
    assert_eq!(m("/mnt/games/Big Game/Bin").as_deref(), Some("/mnt/games/Big Game ext4 /dev/sdc1 /"));
    // A folder beside it: the subvolume.
    assert_eq!(m("/mnt/games/Other").as_deref(), Some("/mnt/games btrfs /dev/nvme0n1p2 /@games"));
    // The drive not mounted: the same path is on another filesystem.
    let unmounted: String = info.lines().take(2).map(|l| format!("{l}\n")).collect();
    let u = apply::mount_of(&unmounted, Path::new("/mnt/games/Big Game/Bin")).unwrap();
    assert_eq!(u.0, "/mnt/games");
    assert_eq!(m("/elsewhere").as_deref(), Some("/ btrfs /dev/nvme0n1p2 /"));
}

/// What another PC isn't given of a game, or gets as it was.
#[test]
fn what_is_lodestars_in_a_folder_is_known() {
    let f = fixture();
    let (data, root) = (f._tmp.path().join("data"), f.root.canonicalize().unwrap());
    let bin = root.join("Bin");
    let ours = || ours_in(&data, &root).unwrap();
    assert!(ours().is_empty(), "nothing was ever installed");
    f.install(&Faults::default()).unwrap();
    let Ours::Replaced(kept) = ours()[&bin.join("libxess.dll")].clone() else { panic!() };
    assert_eq!(std::fs::read(kept).unwrap(), b"the game's own xess");
    for added in ["dxgi.dll", "OptiScaler.ini", "D3D12_Optiscaler/D3D12Core.dll"] {
        assert_eq!(ours().get(&bin.join(added)), Some(&Ours::Added), "{added}");
    }
    assert_eq!(ours().len(), 4);
    assert!(ours_in(&data, &root.join("Bin/Data")).unwrap().is_empty(), "another folder");
    // An update of the game put its own there; settings are the player's to change.
    std::fs::write(bin.join("libxess.dll"), b"an update's").unwrap();
    std::fs::write(bin.join("OptiScaler.ini"), b"[Mine]\n").unwrap();
    assert_eq!(ours().get(&bin.join("libxess.dll")), None);
    assert_eq!(ours().get(&bin.join("OptiScaler.ini")), Some(&Ours::Added));
    // A newer one the player put there is still the mod's, not the game's.
    std::fs::write(bin.join("dxgi.dll"), b"newer opti").unwrap();
    assert_eq!(ours().get(&bin.join("dxgi.dll")), Some(&Ours::AddedAndChanged));
    std::fs::write(f.store.journal_path(), b"{").unwrap();
    assert!(ours_in(&data, &root).is_err(), "nothing is guessed");
}
