//! Removing one backup: that file and nothing else, or nothing at all. Made-up saves in a test folder.

use super::super::tests::test_ctx;
use super::*;
use crate::saves::archive::Kind;
use crate::saves::store::{self, Split};
use std::fs;
use std::path::PathBuf;

struct World {
    dir: tempfile::TempDir,
    ctx: Ctx,
}

/// Two backups of one game, the newest first.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let w = World { ctx: test_ctx(dir.path()), dir };
    fs::create_dir_all(w.saves()).unwrap();
    for (n, day) in [("one", 1), ("two", 2)] {
        fs::write(w.saves().join("a.sav"), n).unwrap();
        w.made(n, Kind::Manual, day);
    }
    w
}

impl World {
    fn saves(&self) -> PathBuf {
        self.dir.path().join("home/saves")
    }
    fn made(&self, name: &str, kind: Kind, day: i64) {
        let plan = archive::tests::plan_of(&self.saves(), &["a.sav"]);
        let created = 1_766_000_000 + day * 86_400;
        let game = plan.game.clone();
        let of = self.ctx.folder.join(format!("Made-up ({}-{})", game.source, game.source_id));
        archive::write(&of.join(format!("{name}.zip")), &archive::Plan { kind, created, ..plan }).unwrap();
    }
    fn list(&self) -> Vec<Backup> {
        store::list_all(&self.ctx.folder, &Split::default()).into_iter().flatten().collect()
    }
    fn names(&self) -> Vec<String> {
        self.list().iter().map(|b| b.path.file_stem().unwrap().to_string_lossy().into_owned()).collect()
    }
}

#[test]
fn only_the_one_picked_goes() {
    let w = world();
    assert_eq!(w.names(), ["two", "one"]);
    let all = w.list();
    assert_eq!(remove(&w.ctx, &all[0]), Ok(()));
    assert_eq!(w.names(), ["one"]);
    assert_eq!(remove(&w.ctx, &all[0]), Err(GONE.into()), "twice");
    // The last one: its folder stays, so the backup folder never looks like one whose drive is away.
    assert_eq!(remove(&w.ctx, &all[1]), Ok(()));
    assert!(w.names().is_empty() && all[1].path.parent().unwrap().is_dir());
    assert_eq!(fs::read(w.saves().join("a.sav")).unwrap(), b"two", "the saves aren't touched");
}

/// Whatever else is at its place, or anywhere else, isn't what the player agreed to.
#[test]
fn nothing_but_a_listed_backup_is_removed() {
    let w = world();
    let b = w.list().remove(0);
    let refused = |b: &Backup| {
        assert!(b.path.symlink_metadata().is_ok());
        assert_eq!(remove(&w.ctx, b), Err(OTHER.into()), "{}", b.path.display());
        assert!(b.path.symlink_metadata().is_ok());
    };
    let at = |path: PathBuf| Backup { path, ..b.clone() };
    let game = b.path.parent().unwrap().to_path_buf();
    // Outside the backup folder, right in it, deeper, or by a way round.
    for to in ["elsewhere.zip", "backups/x.zip", "backups/Made-up (x-1)/deeper/x.zip"] {
        let to = w.dir.path().join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(&b.path, &to).unwrap();
        refused(&at(to));
    }
    refused(&at(game.join("../..").join("elsewhere.zip")));
    refused(&at(w.ctx.folder.join("..").join("elsewhere.zip")));
    // A link to one, or to a game's folder.
    std::os::unix::fs::symlink(&b.path, game.join("link.zip")).unwrap();
    refused(&at(game.join("link.zip")));
    std::os::unix::fs::symlink(&game, w.ctx.folder.join("Linked (x-2)")).unwrap();
    refused(&at(w.ctx.folder.join("Linked (x-2)").join(b.path.file_name().unwrap())));
    // Not a zip, one that can't be read, or another than was listed.
    fs::write(game.join("notes.txt"), b"mine").unwrap();
    refused(&at(game.join("notes.txt")));
    fs::write(game.join("broken.zip"), b"mine").unwrap();
    refused(&Backup { size: 4, ..at(game.join("broken.zip")) });
    refused(&Backup { size: b.size + 1, ..b.clone() });
    refused(&Backup { created: b.created + 1, ..b.clone() });
    refused(&Backup { kind: Kind::Timed, ..b.clone() });
    assert_eq!(w.names().len(), 2, "both are still there");
}

/// An interrupted restore puts its backup back later, or what was there before it.
#[test]
fn what_an_interrupted_restore_needs_stays() {
    let w = world();
    let two = w.list().remove(0).path;
    fs::write(w.saves().join("a.sav"), b"played on").unwrap();
    crate::saves::restore::cut_off(&two, &w.ctx.folder, &w.ctx.journal_dir(), &w.ctx.paths.home);
    let two = w.list().into_iter().find(|b| b.path == two).unwrap();
    // (With one copy of what was there before for sure.)
    w.made("before", Kind::BeforeRestore, 3);
    let before: Vec<Backup> = w.list().into_iter().filter(|b| b.kind == Kind::BeforeRestore).collect();
    assert!(!before.is_empty());
    for b in std::iter::once(&two).chain(&before) {
        assert_eq!(remove(&w.ctx, b), Err(NEEDED.into()));
    }
    let one = w.list().into_iter().find(|b| b.path.ends_with("one.zip")).unwrap();
    assert_eq!(remove(&w.ctx, &one), Ok(()));
    // A note of one that can't be read may be of any.
    fs::write(w.ctx.journal_dir().join("restore-journal.json"), b"{").unwrap();
    assert_eq!(remove(&w.ctx, &two), Err(NEEDED.into()));
    assert!(two.path.is_file());
}

#[test]
fn nothing_goes_while_the_backup_folder_is_away() {
    let w = world();
    let b = w.list().remove(0);
    let ctx = Ctx { chosen: true, ..w.ctx.clone() };
    ctx.note_folder();
    let kept = w.dir.path().join("kept");
    fs::rename(&ctx.folder, &kept).unwrap();
    assert_eq!(remove(&ctx, &b), Err(AWAY.into()));
    fs::rename(&kept, &ctx.folder).unwrap();
    assert_eq!(remove(&ctx, &b), Ok(()));
}
