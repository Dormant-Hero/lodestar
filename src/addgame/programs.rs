//! The Windows programs in the folder of a game another launcher installed, ranked as "Scan folder" ranks what it
//! finds (`import`), for a scanner that has to tell which of them is the game (`scan::itch`).

pub use super::import::{Hit, score};
use super::import::{MAX_DEPTH, MAX_FILES, classify_file, skip_dir};
use super::{ProgramKind, detect::ext_lower};
use std::path::{Path, PathBuf};

/// `p` is a program Windows starts, by its name.
pub fn is_windows_program(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "exe" | "bat")
}

/// The game program `p` below `dir`; None for an installer, a crash reporter and the like.
pub fn windows_hit(dir: &Path, p: &Path) -> Option<Hit> {
    let meta = std::fs::metadata(p).ok()?;
    let kind = classify_file(p, &meta).filter(|k| *k == ProgramKind::Windows)?;
    let depth = p.strip_prefix(dir).ok()?.components().count().saturating_sub(1);
    Some(Hit { path: p.to_path_buf(), kind, size: meta.len(), depth })
}

/// The game programs highest up below `dir`: its folders are looked through level by level, down to the first
/// that has one. Links aren't followed.
pub fn shallowest_windows(dir: &Path) -> Vec<Hit> {
    let mut level: Vec<PathBuf> = vec![dir.to_path_buf()];
    let mut files = 0;
    for _ in 0..=MAX_DEPTH {
        let (mut hits, mut below) = (vec![], vec![]);
        for d in &level {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let Ok(t) = e.file_type() else { continue };
                if t.is_dir() && !skip_dir(&e.file_name().to_string_lossy(), d) {
                    below.push(e.path());
                } else if t.is_file() {
                    files += 1;
                    if is_windows_program(&e.path()) {
                        hits.extend(windows_hit(dir, &e.path()));
                    }
                }
            }
            if files > MAX_FILES {
                break;
            }
        }
        if !hits.is_empty() || below.is_empty() || files > MAX_FILES {
            return hits;
        }
        below.sort();
        level = below;
    }
    vec![]
}
