//! Whether a game's saves changed since they were last looked at, by the names, sizes and times in its
//! save folders alone: nothing is read, and no folder is searched for. For "When its saves change"
//! (`rules::When::OnChange`), which looks every few minutes, and for the game page while it is open.
//! What differs is looked at in full, which says whether the saves really changed.

use super::walk::Found;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A save changed this recently, in seconds, may still be being written: the next look has it.
pub const SETTLES: i64 = 60;

/// A game's save folders as they were at the last full look.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    /// The folders its saves are in: everything directly in them counts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    dirs: Vec<PathBuf>,
    /// Its files in folders other games share: only they count.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<PathBuf>,
    /// A checksum of the names, sizes and times ([`Seen::now`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    sum: String,
}

impl Seen {
    /// The saves in `found` as they are now. `shared`: a folder other games save in too.
    pub fn of(found: &Found, shared: impl Fn(&Path) -> bool) -> Seen {
        let (mut dirs, mut single) = (BTreeSet::new(), BTreeSet::new());
        for (root, files) in &found.roots {
            if shared(root) {
                single.extend(files.iter().map(|f| root.join(f)));
                continue;
            }
            dirs.insert(root.clone());
            for f in files {
                let inside = f.ancestors().skip(1).filter(|d| !d.as_os_str().is_empty());
                // (Folders further up were added with an earlier file.)
                for d in inside.map(|d| root.join(d)) {
                    if !dirs.insert(d) {
                        break;
                    }
                }
            }
        }
        // (A name that isn't text can't be kept, and is in no backup.)
        let text = |v: BTreeSet<PathBuf>| v.into_iter().filter(|p| p.to_str().is_some()).collect();
        let mut s = Seen { dirs: text(dirs), files: text(single), sum: String::new() };
        s.sum = s.now().map(|(sum, _)| sum).unwrap_or_default();
        s
    }

    /// The checksum as it is now, and when something last changed there. None: nothing is there (a drive
    /// that isn't connected, or saves that were deleted: neither is a change to back up).
    fn now(&self) -> Option<(String, i64)> {
        let (mut sum, mut newest, mut any) = (Sha256::new(), i64::MIN, false);
        let mut add = |name: &[u8], m: &std::fs::Metadata| {
            // (A folder's size says nothing. Its time does: something was added to it or removed.)
            let size = if m.is_dir() { u64::MAX } else { m.len() };
            sum.update((name.len() as u64).to_le_bytes());
            sum.update(name);
            sum.update(size.to_le_bytes());
            sum.update(m.mtime().to_le_bytes());
            sum.update(m.mtime_nsec().to_le_bytes());
            // (A copied file may have its old time: when it came here is the other one.)
            newest = newest.max(m.mtime()).max(m.ctime());
            any = true;
        };
        for d in &self.dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            let mut inside: Vec<_> = rd.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?))).collect();
            inside.sort_by(|a, b| a.0.cmp(&b.0));
            for (p, m) in inside {
                add(p.as_os_str().as_encoded_bytes(), &m);
            }
        }
        for f in &self.files {
            if let Ok(m) = std::fs::symlink_metadata(f) {
                add(f.as_os_str().as_encoded_bytes(), &m);
            }
        }
        any.then(|| (super::archive::hex(&sum.finalize()), newest))
    }

    /// Looked at again, in the same places: this is how they are now.
    pub fn again(&mut self) {
        if let Some((sum, _)) = self.now() {
            self.sum = sum;
        }
    }

    /// Something is different now. False too while a file may still be being written: something changed less
    /// than `settles` ago.
    pub fn changed(&self, now: i64, settles: i64) -> bool {
        self.now().is_some_and(|(sum, newest)| sum != self.sum && !(0..settles).contains(&(now - newest)))
    }

    /// … also when it is just being written.
    pub fn differs(&self) -> bool {
        self.now().is_some_and(|(sum, _)| sum != self.sum)
    }

    /// Something there changed less than `secs` ago.
    pub fn changed_within(&self, secs: i64, now: i64) -> bool {
        self.now().is_some_and(|(_, newest)| (0..secs).contains(&(now - newest)))
    }

    /// No saves were found.
    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty() && self.files.is_empty()
    }
}

/// Every game's, by its key (`GameRef::key`), between runs (`<data>/save-backups/seen.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllSeen(pub BTreeMap<String, Seen>);

impl AllSeen {
    fn file(dir: &Path) -> PathBuf {
        dir.join("seen.json")
    }

    /// `dir`: Lodestar's own folder for save backups. None kept, or unreadable: every game is looked at
    /// in full again.
    pub fn load(dir: &Path) -> AllSeen {
        let read = std::fs::read(Self::file(dir)).ok();
        AllSeen(read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let written = serde_json::to_vec(&self.0)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::fsutil::write_atomic(&Self::file(dir), &b).map_err(|e| e.to_string()));
        if let Err(e) = written {
            log::warn!("couldn't keep how the saves were: {e}");
        }
    }

    /// Those of `keys` whose saves changed since their last full look, or that had none yet. What is
    /// kept of other games is dropped.
    /// `settles`: as [`Seen::changed`]. `stop`: a game started, or the player asked for something: the rest at the next look.
    pub fn look(&mut self, keys: &[String], now: i64, settles: i64, stop: &dyn Fn() -> bool) -> Vec<String> {
        let wanted: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        self.0.retain(|k, _| wanted.contains(k.as_str()));
        let mut changed = vec![];
        for k in keys {
            if stop() {
                break;
            }
            if self.0.get(k).is_none_or(|s| s.changed(now, settles)) {
                changed.push(k.clone());
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests;
