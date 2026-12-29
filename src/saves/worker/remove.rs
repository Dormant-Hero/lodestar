//! One backup the player picked is removed for good. Only that file, and only while it is what the list showed: a zip
//! right in a game's folder of the backup folder, with the same game, time and size.

use super::{Ctx, restore};
use crate::saves::store::Backup;
use crate::saves::{archive, walk};
use std::path::{Component, Path};

/// Why it isn't.
const AWAY: &str = "the backup folder isn't there";
const GONE: &str = "it isn't there any more";
const OTHER: &str = "it isn't the backup that was listed any more";
const NEEDED: &str = "a restore that was interrupted still needs it";

/// It is where Lodestar's backups are: `<folder>/<a game's folder>/<name>.zip`, neither of them a link.
fn in_its_place(folder: &Path, path: &Path) -> bool {
    let plain = !path.components().any(|c| c == Component::ParentDir);
    let zip = path.extension().is_some_and(|e| e == "zip");
    let Some(dir) = path.parent() else { return false };
    plain && zip && dir.parent() == Some(folder) && walk::kind_of(dir) == walk::Kind::Dir
}

/// Remove `b`. The save-backups lock is held, so no other Lodestar here makes or restores one meanwhile.
pub fn remove(ctx: &Ctx, b: &Backup) -> Result<(), String> {
    if ctx.away().is_some() {
        return Err(AWAY.into());
    }
    if !in_its_place(&ctx.folder, &b.path) {
        return Err(OTHER.into());
    }
    let meta = match std::fs::symlink_metadata(&b.path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(GONE.into()),
        r => r.map_err(|e| e.to_string())?,
    };
    // (The game may be listed under another id than the backup says: `store::Split`.)
    let same = |i: archive::Index| i.created == b.created && i.kind == b.kind && i.game.source == b.game.source;
    if !meta.is_file() || meta.len() != b.size || !archive::read_index(&b.path).is_ok_and(same) {
        return Err(OTHER.into());
    }
    if restore::needs(&ctx.journal_dir(), &b.path, b.kind) {
        return Err(NEEDED.into());
    }
    std::fs::remove_file(&b.path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
