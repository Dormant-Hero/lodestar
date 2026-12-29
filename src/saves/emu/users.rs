//! An emulator with users, or profiles: a backup has the saves of each, and all are put back together. The question
//! before that names those whose saves aren't as in the backup, and those whose number was someone else's then.

use super::{SaveSet, Saves, whole};
use crate::saves::archive::{self, Index, RootRec, WholeRec};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// What the player is told of saves that aren't one user's.
pub const EVERYONES: &str = "all profiles together";

/// Whose saves a restore of the backup `idx`, its folders being `roots` now, changes. None: only one user has saves of the
/// game, here and in the backup, or nothing changes. `skip`: what the player left out.
pub fn line(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf]) -> Option<String> {
    let left_out = |p: &Path| skip.iter().any(|s| p.starts_with(s));
    // (Those whose saves are here are in it too, not changed so far.)
    let here = saves.sets.iter().filter(|s| !s.who.is_empty() && !s.folders().0.is_empty());
    let mut users: BTreeMap<&str, bool> = here.map(|s| (s.who.as_str(), false)).collect();
    for (_, dir) in folders(idx, roots, skip) {
        let Some(who) = saves.set_of(&dir).map(SaveSet::who).filter(|w| !w.is_empty()) else { continue };
        let then = idx.files.iter().filter_map(|f| Some((at(roots, f.root, &f.rel)?, (f.size, f.sha256.as_str()))));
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

/// The saves that go to someone else than they were of, where an emulator gives a new user the number of one that was
/// deleted, or that the backup doesn't say whose they were: a line for each. (The player may only have changed the name,
/// so it is said, not refused.)
pub fn others(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for (w, dir) in folders(idx, roots, skip) {
        let Some(set) = saves.set_of(&dir).filter(|s| s.reused && s.who != w.who) else { continue };
        // (The backup may be anyone's.)
        let then: String = w.who.chars().filter(|c| !c.is_control()).take(60).collect();
        let (now, emulator) = (&set.who, set.core);
        out.insert(if then.is_empty() {
            format!(
                "This backup doesn't say whose saves these were. They go to {now} in {emulator}. If they were someone \
                 else's, they take the place of any saves {now} has."
            )
        } else {
            format!(
                "The saves of {then} in this backup go to {now}, who has that number in {emulator} now. That is right if \
                 only the name was changed. If not, they take the place of any saves {now} has."
            )
        });
    }
    out.into_iter().collect()
}

fn at(roots: &[RootRec], root: usize, rel: &str) -> Option<PathBuf> {
    Some(Path::new(&roots.get(root)?.path).join(archive::plain_rel(rel)?))
}

/// The folders of the backup that are one save each, and where they go. Not what the player left out.
fn folders<'a>(idx: &'a Index, roots: &[RootRec], skip: &[PathBuf]) -> Vec<(&'a WholeRec, PathBuf)> {
    let all = idx.whole.iter().filter_map(|w| Some((w, at(roots, w.root, &w.rel)?)));
    all.filter(|(_, d)| !skip.iter().any(|s| d.starts_with(s))).collect()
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
