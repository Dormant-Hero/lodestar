//! What the EA app's own log says of its games. Only the lines named here are read; the log has
//! others about the account, and none of its text is shown or kept.

use crate::scan::wine_launchers::PrefixData;
use std::path::PathBuf;

/// Where a game stands: the last `onGameStatusUpdated signal to SPA: [{…}]` line about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub offer: String,
    /// The game's folder, a Windows path.
    pub folder: String,
    pub installed: bool,
}

/// The app's log with those lines (`EADesktop.log` has only some of them).
pub fn path(p: &PrefixData) -> Option<PathBuf> {
    p.path_of("C:\\ProgramData\\EA Desktop\\Logs\\EADesktopVerbose.log").filter(|f| f.is_file())
}

/// Every game's last status in `text`.
pub fn statuses(text: &str) -> Vec<Status> {
    let mut v: Vec<Status> = vec![];
    for line in text.lines().rev() {
        for s in line.split_once("onGameStatusUpdated signal to SPA: ").map(|(_, j)| status(j)).unwrap_or_default() {
            if v.iter().all(|x| x.offer != s.offer) {
                v.push(s);
            }
        }
    }
    v
}

fn status(json: &str) -> Vec<Status> {
    let Ok(serde_json::Value::Array(games)) = serde_json::from_str(json.trim()) else { return vec![] };
    games
        .iter()
        .filter_map(|g| {
            let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            Some(Status {
                offer: text(&g["offerId"])?,
                folder: text(&g["installPath"]).unwrap_or_default(),
                installed: g["gameStatus"]["installed"].as_bool()?,
            })
        })
        .collect()
}
