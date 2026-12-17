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
        let req = Request { target: &self.bin, game_root: &self.root, changes: &changes, meta: BTreeMap::new() };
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
    let req = Request { target: &f.bin, game_root: &f.root, changes: &changes, meta: BTreeMap::new() };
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

#[test]
fn a_game_that_is_gone_is_forgotten() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    std::fs::remove_dir_all(&f.root).unwrap();
    assert_eq!(check(&f.store), Check::FolderGone);
    assert!(revert(&f.store, &Faults::default()).unwrap().folder_gone);
    assert!(!f.store.dir.exists());
}

#[test]
fn a_second_install_is_refused() {
    let f = fixture();
    f.install(&Faults::default()).unwrap();
    assert!(matches!(f.install(&Faults::default()), Err(Error::AlreadyInstalled)));
}

fn refused(f: &Fixture, target: &Path, changes: &[FileChange]) -> Error {
    let req = Request { target, game_root: &f.root, changes, meta: BTreeMap::new() };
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
    let req = Request { target: &sys, game_root: &root, changes: &changes, meta: BTreeMap::new() };
    assert!(matches!(install(&store, &req, &AtomicBool::new(false), &Faults::default()), Err(Error::Folder(_))));
}

#[test]
fn a_broad_game_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.dll"), b"x").unwrap();
    let store = Store::new(&tmp.path().join("data"), "m", "1");
    let changes = vec![FileChange { rel: "dxgi.dll".into(), source: tmp.path().join("a.dll"), editable: false }];
    let req =
        Request { target: Path::new("/tmp"), game_root: Path::new("/tmp"), changes: &changes, meta: BTreeMap::new() };
    assert!(matches!(install(&store, &req, &AtomicBool::new(false), &Faults::default()), Err(Error::Folder(_))));
}

#[test]
fn the_journal_keeps_the_mods_own_notes() {
    let f = fixture();
    let changes = f.changes();
    let meta = BTreeMap::from([("version".to_string(), "0.9.5".to_string())]);
    let req = Request { target: &f.bin, game_root: &f.root, changes: &changes, meta };
    install(&f.store, &req, &AtomicBool::new(false), &Faults::default()).unwrap();
    assert_eq!(f.store.installed().unwrap().meta["version"], "0.9.5");
}
