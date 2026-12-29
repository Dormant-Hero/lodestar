//! An emulator with users, or profiles: a backup has the saves of each, and all are put back together. The question
//! before that names those whose saves aren't as in the backup.

use super::{Saves, whole};
use crate::saves::archive::{self, Index, RootRec};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What the player is told of saves that aren't one user's.
pub const EVERYONES: &str = "all profiles together";

/// Whose saves a restore of the backup `idx`, its folders being `roots` now, changes. None: only one user has saves of the
/// game, here and in the backup, or nothing changes. `skip`: what the player left out.
pub fn line(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf]) -> Option<String> {
    let at = |root: usize, rel: &str| Some(Path::new(&roots.get(root)?.path).join(archive::plain_rel(rel)?));
    let left_out = |p: &Path| skip.iter().any(|s| p.starts_with(s));
    // (Those whose saves are here are in it too, not changed so far.)
    let here = saves.sets.iter().filter(|s| !s.who.is_empty() && !s.folders().0.is_empty());
    let mut users: BTreeMap<&str, bool> = here.map(|s| (s.who.as_str(), false)).collect();
    for dir in idx.whole.iter().filter_map(|w| at(w.root, &w.rel)).filter(|d| !left_out(d)) {
        let its = saves.sets.iter().find(|s| s.folder_of(&dir).as_ref() == Some(&dir));
        let Some(who) = its.map(|s| s.who.as_str()).filter(|w| !w.is_empty()) else { continue };
        let then = idx.files.iter().filter_map(|f| Some((at(f.root, &f.rel)?, (f.size, f.sha256.as_str()))));
        let then: HashMap<PathBuf, _> = then.filter(|(f, _)| f.starts_with(&dir) && !left_out(f)).collect();
        *users.entry(who).or_default() |= !is_as(&dir, &then, skip);
    }
    let count = users.keys().filter(|w| **w != EVERYONES).count();
    let other: Vec<&str> = users.into_iter().filter(|(_, differs)| *differs).map(|(who, _)| who).collect();
    (count > 1 && !other.is_empty()).then(|| {
        format!(
            "Several users have saves of this game. Those whose saves aren't as in the backup now, and are replaced: {}.",
            other.join(", ")
        )
    })
}

/// The files in `dir` are these (by size and checksum).
fn is_as(dir: &Path, then: &HashMap<PathBuf, (u64, &str)>, skip: &[PathBuf]) -> bool {
    let Ok(now) = whole::list(dir, skip) else { return false };
    let same = |f: &PathBuf| {
        let f = dir.join(f);
        let size = std::fs::metadata(&f).ok().map(|m| m.len());
        then.get(&f).is_some_and(|(s, sum)| size == Some(*s) && archive::sha_file(&f).as_deref() == Some(*sum))
    };
    now.files.len() == then.len() && now.files.iter().all(same)
}
