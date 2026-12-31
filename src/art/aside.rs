//! Pictures of the entries that are set aside (`db::paired`): a second name for each file, in a folder `<id>.aside`
//! beside the game's own. A Lodestar before 0.18.31 doesn't know what is set aside and removes the folders of games that
//! aren't in the library, but only those that are called by a number. (A picture the player chose can't be fetched again.)

use super::tidy::PER_GAME;
use crate::model::GameId;
use std::collections::HashSet;
use std::io;
use std::path::Path;

const ASIDE: &str = ".aside";

/// The entries `ids` are set aside now, and no others.
pub fn keep(art_dir: &Path, ids: &HashSet<GameId>) {
    for kind in PER_GAME {
        let dir = art_dir.join(kind);
        for id in ids {
            let (own, kept) = (dir.join(id.to_string()), dir.join(format!("{id}{ASIDE}")));
            if own.is_dir() && !kept.is_dir() {
                said(&own, link_all(&own, &kept));
            }
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let id = e.file_name().to_str().and_then(|n| n.strip_suffix(ASIDE)?.parse::<GameId>().ok());
            if let Some(id) = id.filter(|id| !ids.contains(id)) {
                let own = dir.join(id.to_string());
                said(&own, link_all(&e.path(), &own).and_then(|()| std::fs::remove_dir_all(e.path())));
            }
        }
    }
}

fn said(dir: &Path, done: io::Result<()>) {
    if let Err(e) = done {
        log::warn!("the pictures in {}: {e}", dir.display());
    }
}

/// `to` has all files of `from` that it doesn't have yet.
fn link_all(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let there = to.join(e.file_name());
        if !e.file_type()?.is_file() || there.symlink_metadata().is_ok() {
            continue;
        }
        // (Not every file system can give a file two names.)
        if std::fs::hard_link(e.path(), &there).is_err() {
            std::fs::copy(e.path(), &there)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_there_again_after_an_older_lodestar_removed_them() {
        let t = tempfile::tempdir().unwrap();
        let art = t.path();
        let (own, other) = (art.join("user/7"), art.join("user/8"));
        for d in [&own, &other] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("cover.png"), "chosen").unwrap();
        }
        keep(art, &HashSet::from([7]));
        // (What it does with a folder whose number no game has.)
        assert_eq!(super::super::tidy::remove_orphans(art, &[]), 2);
        assert!(!own.exists());
        keep(art, &HashSet::from([7]));
        assert!(art.join("user/7.aside/cover.png").is_file(), "it is still set aside");
        keep(art, &HashSet::new());
        assert_eq!(std::fs::read_to_string(own.join("cover.png")).unwrap(), "chosen");
        assert!(!art.join("user/7.aside").exists() && !other.exists());
        // Nothing was removed: the player's newer picture stays.
        keep(art, &HashSet::from([7]));
        std::fs::remove_file(own.join("cover.png")).unwrap();
        std::fs::write(own.join("cover.png"), "newer").unwrap();
        keep(art, &HashSet::new());
        assert_eq!(std::fs::read_to_string(own.join("cover.png")).unwrap(), "newer");
    }
}
