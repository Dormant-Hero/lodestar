//! Save backups: copies of games' save files, zipped into a folder the player chooses, and
//! restoring one of them without ever damaging the saves that are there now.
//!
//! * `walk`: a save-location pattern → the files on disk, never following a link.
//! * `archive`: one backup = one zip with an index (`lodestar-backup.json`: every file's size,
//!   time and SHA-256); written as `.part`, read back and checked, then renamed.
//! * `manifest`: Ludusavi's save-location list, fetched rarely and conditionally, cached.
//! * `find`: a game's save folders (the list's paths in its prefix / home, the player's own).
//! * `report`: `lodestar --save-backups-report`, every game's saves or why none were found.
//! * `store`: the backup folder's layout, listing, and the limits.
//! * `restore`: putting a backup back without ever damaging the current saves (stage, verify,
//!   journal, atomic swap, rollback, recovery after a crash).
//! * `worker`: the one thread that does all of it, in turn.
//!
//! Off until the player switches it on (Settings → Save backups).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod archive;
pub mod find;
pub mod lutris;
pub mod manifest;
pub mod report;
pub mod restore;
pub mod store;
pub mod walk;
pub mod worker;

/// A store's cloud by the list's name for it: "Steam Cloud", "GOG Galaxy" …
pub fn cloud_name(store: &str) -> &'static str {
    match store {
        "steam" => "Steam Cloud",
        "gog" | "gogGalaxy" => "GOG Galaxy",
        "epic" | "legendary" => "Epic Games' cloud",
        "origin" | "ea" => "The EA app",
        "uplay" => "Ubisoft Connect",
        "prime" => "Amazon Games",
        _ => "The store's cloud",
    }
}

/// Words both modes use: the note on a game whose store's cloud keeps its saves too (`heroic`:
/// Heroic syncs them, with no question when the game starts).
pub fn cloud_note(store: &str, heroic: bool) -> String {
    if heroic {
        return format!(
            "Heroic syncs this game's saves with {} when the game starts, and may put the cloud's copy back over a \
             restored older save. Before restoring one, turn off \"Sync saves\" for the game in Heroic.",
            cloud_name(store)
        );
    }
    format!(
        "{} also keeps this game's saves, and may put its own copy back when the game starts. If it asks which \
         saves to keep, choose the ones on this computer.",
        cloud_name(store)
    )
}

/// The setting that includes games whose store keeps their saves in its cloud, in both modes.
pub const INCLUDE_CLOUD: &str = "Include games with cloud saves";
/// The switch's line in desktop Settings (one line: the row shows no more).
pub const INCLUDE_CLOUD_SHORT: &str = "Also back up games whose store already keeps their saves in its cloud";
pub const INCLUDE_CLOUD_HELP: &str = "Steam Cloud, GOG Galaxy and other stores already keep these games' saves, so \
                                      they are left out of \"Back up all\" and after playing unless this is on. You \
                                      can always back one up from its Save backups.";
pub const UNKNOWN_GAME: &str = "Lodestar doesn't know where this game keeps its saves. Add its save folder.";
/// Said after [`UNKNOWN_GAME`] for a game whose Wine prefix other games use too.
pub const SHARED_PREFIX_NOTE: &str =
    "Its Wine prefix may hold other games too, so Lodestar doesn't guess which folders there are this game's.";
pub const LOCKED_NOTE: &str = "Another Lodestar is busy with save backups. Try again in a moment.";
pub const RESTORE_NOTE: &str = "Your current saves are backed up first: restoring that backup puts them back. Files \
                                 this backup adds stay.";

/// Settings → Save backups (`[save_backups]` in config.toml).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavesConfig {
    /// Save backups are on (off for everyone until switched on).
    pub enabled: bool,
    /// Back up a game's saves when it closes.
    pub after_play: bool,
    /// Also back up, with the others and after playing, games whose store keeps their saves in
    /// its cloud (Steam Cloud, GOG Galaxy …). Off: those are backed up only one by one, by hand.
    pub include_cloud: bool,
    /// The backup folder (None: [`default_folder`]).
    pub folder: Option<PathBuf>,
    /// Backups kept per game (0 = no limit).
    pub keep: u32,
    /// MB per game (None = no limit).
    pub game_limit_mb: Option<u64>,
    /// MB in total (None = no limit).
    pub total_limit_mb: Option<u64>,
    /// The player's own save folders, by game key (`<source>-<source id>`, as the backup
    /// folders are named), so they stay with the game as its backups do.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub own: std::collections::BTreeMap<String, Vec<PathBuf>>,
    /// Folders and files Lodestar found for a game that the player left out of its backups, by
    /// game key as `own`.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub off: std::collections::BTreeMap<String, Vec<PathBuf>>,
}

impl Default for SavesConfig {
    fn default() -> Self {
        SavesConfig {
            enabled: false,
            after_play: true,
            include_cloud: false,
            folder: None,
            keep: 5,
            game_limit_mb: Some(2048),
            total_limit_mb: Some(20 * 1024),
            own: Default::default(),
            off: Default::default(),
        }
    }
}

impl SavesConfig {
    pub fn is_default(&self) -> bool {
        *self == SavesConfig::default()
    }

    /// A game's key in `own` and `off` (`<source>-<source id>`).
    pub fn key(g: &crate::model::Game) -> String {
        format!("{}-{}", g.source.key(), g.source_id)
    }

    /// The folder backups go to.
    pub fn folder(&self, paths: &crate::config::Paths) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| default_folder(paths))
    }
}

/// `~/Lodestar Save Backups`: in the home folder, so it is easy to find and copy, and outlives
/// Lodestar's own data. A test home (`LODESTAR_HOME`) keeps it inside that home.
pub fn default_folder(paths: &crate::config::Paths) -> PathBuf {
    if std::env::var_os("LODESTAR_HOME").is_some()
        && let Some(root) = paths.data_dir.parent()
    {
        return root.join("save-backups");
    }
    paths.home.join("Lodestar Save Backups")
}

/// "12.4 MB", "980 KB", "2.1 GB".
/// A limit in MB as the settings show it: "20 GB", "500 MB".
pub fn mb_label(mb: u64) -> String {
    if mb >= 1024 && mb.is_multiple_of(1024) { format!("{} GB", mb / 1024) } else { format!("{mb} MB") }
}

pub fn size_label(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < K {
        format!("{bytes} bytes")
    } else if b < K * K {
        format!("{:.0} KB", b / K)
    } else if b < K * K * K {
        let mb = b / K / K;
        if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
    } else {
        format!("{:.1} GB", b / K / K / K)
    }
}

/// `p` relative to the home folder as `~/…` for showing.
pub fn short_path(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(size_label(512), "512 bytes");
        assert_eq!(size_label(2048), "2 KB");
        assert_eq!(size_label(13 * 1024 * 1024 / 10), "1.3 MB");
        assert_eq!(size_label(120 * 1024 * 1024), "120 MB");
        assert_eq!(size_label(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn off_by_default_with_the_agreed_limits() {
        let c = SavesConfig::default();
        assert!(!c.enabled);
        assert!(c.after_play);
        assert!(!c.include_cloud, "games whose store keeps their saves in its cloud are left out");
        assert_eq!((c.keep, c.game_limit_mb, c.total_limit_mb), (5, Some(2048), Some(20480)));
        let read: SavesConfig = toml::from_str("enabled = true").unwrap();
        assert!(read.enabled && read.after_play && read.keep == 5);
    }
}
