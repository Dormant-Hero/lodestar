//! A backup folder the player chose that isn't there now: its drive isn't connected. Nothing is backed up
//! then, as the folder would be made anew on another disk, and its backups aren't gone.
//!
//! Only the player's choice makes such a folder. An empty one may be where a drive goes, so which folders had
//! backups is noted (`<data>/save-backups/backup-folders.json`).

use std::path::{Path, PathBuf};

fn file(data: &Path) -> PathBuf {
    data.join("save-backups/backup-folders.json")
}

fn noted(data: &Path) -> Vec<PathBuf> {
    std::fs::read(file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn keep(data: &Path, all: &[PathBuf]) {
    let f = file(data);
    let _ = f.parent().map(std::fs::create_dir_all);
    let bytes = serde_json::to_vec(all).unwrap_or_default();
    if let Err(e) = crate::fsutil::write_atomic(&f, &bytes) {
        log::warn!("which backup folders were used couldn't be noted: {e}");
    }
}

/// The chosen `folder` isn't there, or can't be read, or is empty though it had backups. (May wait for a slow
/// or sleeping drive: never on the window's thread.)
pub fn is_away(data: &Path, folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Err(_) => true,
        Ok(mut rd) => rd.next().is_none() && noted(data).iter().any(|f| f == folder),
    }
}

/// There are backups in `folder`.
pub fn note(data: &Path, folder: &Path) {
    let mut all = noted(data);
    if !all.iter().any(|f| f == folder) {
        all.push(folder.to_path_buf());
        keep(data, &all);
    }
}

/// The player chose `folder`, or to start again there: it is made, and may be empty.
pub fn make(data: &Path, folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    forget(data, folder);
    Ok(())
}

/// `folder` may be empty from now on.
pub fn forget(data: &Path, folder: &Path) {
    let mut all = noted(data);
    let had = all.len();
    all.retain(|f| f != folder);
    if all.len() != had {
        keep(data, &all);
    }
}

/// The two ways on beside it, and what each does.
pub const ANOTHER: &str = "Choose another folder";
pub const ANOTHER_HELP: &str = "Backups go there from now on. The earlier ones stay where they are.";
pub const AGAIN: &str = "Start again here";
pub const AGAIN_HELP: &str = "Makes the folder again, without the earlier backups: for when you deleted it.";
/// What to do about it.
pub const CONNECT: &str = "If it is on a drive, connect the drive: your backups are in it.";

/// "The backup folder isn't there: ~/Drive/Backups".
pub fn line(folder: &Path, home: &Path) -> String {
    format!("The backup folder isn't there: {}", super::short_path(folder, home))
}
