//! The games each paired PC said it has, as long as they are shown in this library: one file for each PC, so that they
//! are there while that PC is off. Names, never a path ([`Shown`]).

use super::games::Shown;
use super::identity::PublicKey;
use crate::fsutil::write_atomic_private;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// Whose it is.
    key: String,
    games: Vec<Shown>,
}

fn folder(data: &Path) -> PathBuf {
    data.join("sharing").join("lists")
}

fn file(data: &Path, pc: i64) -> PathBuf {
    folder(data).join(format!("{pc}.json"))
}

#[cfg_attr(not(test), expect(dead_code, reason = "the switch comes next"))]
pub fn keep(data: &Path, pc: i64, key: &PublicKey, games: Vec<Shown>) -> io::Result<()> {
    write_atomic_private(&file(data, pc), &serde_json::to_vec(&Kept { key: key.text(), games })?)
}

/// The games of the PC `pc`. None: it didn't say yet, or that can't be read; then it is asked.
pub fn of(data: &Path, pc: i64, key: &PublicKey) -> Option<Vec<Shown>> {
    let text = std::fs::read(file(data, pc)).ok()?;
    let kept: Kept = serde_json::from_slice(&text).ok()?;
    (kept.key == key.text()).then_some(kept.games)
}

/// The PC `pc` has no games for this one any more.
pub fn forget(data: &Path, pc: i64) {
    let _ = std::fs::remove_file(file(data, pc));
}

/// Only those of the PCs `pcs` are still wanted.
#[expect(dead_code, reason = "the switch comes next")]
pub fn keep_only(data: &Path, pcs: &[i64]) {
    for f in std::fs::read_dir(folder(data)).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let pc = name.strip_suffix(".json").and_then(|n| n.parse().ok());
        if pc.is_some_and(|pc| !pcs.contains(&pc)) {
            forget(data, pc.unwrap_or_default());
        }
    }
}
