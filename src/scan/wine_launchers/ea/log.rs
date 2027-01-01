//! What the EA app's own log says of its games. Only the lines named here are read; the log has
//! others about the account, and none of its text is shown or kept.

use crate::scan::wine_launchers::PrefixData;
use std::path::PathBuf;

/// Where a game stands: an `onGameStatusUpdated signal to SPA: [{…}]` line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub offer: String,
    /// The game's folder, a Windows path.
    pub folder: String,
    pub installed: bool,
    /// Being installed or updated, also while that is paused.
    pub installing: bool,
    pub paused: bool,
}

/// The app's log with those lines (`EADesktop.log` has only some of them).
pub fn path(p: &PrefixData) -> Option<PathBuf> {
    p.path_of("C:\\ProgramData\\EA Desktop\\Logs\\EADesktopVerbose.log").filter(|f| f.is_file())
}

/// Every game's last status in `text`.
pub fn statuses(text: &str) -> Vec<Status> {
    let mut v: Vec<Status> = vec![];
    for line in text.lines().rev() {
        for s in status(line) {
            if v.iter().all(|x| x.offer != s.offer) {
                v.push(s);
            }
        }
    }
    v
}

/// The games one line tells of.
pub fn status(line: &str) -> Vec<Status> {
    let Some((_, json)) = line.split_once("onGameStatusUpdated signal to SPA: ") else { return vec![] };
    let Ok(serde_json::Value::Array(games)) = serde_json::from_str(json.trim()) else { return vec![] };
    games
        .iter()
        .filter_map(|g| {
            let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            Some(Status {
                offer: text(&g["offerId"])?,
                folder: text(&g["installPath"]).unwrap_or_default(),
                installed: g["gameStatus"]["installed"].as_bool()?,
                installing: g["gameStatus"]["installing"].as_bool().unwrap_or(false),
                paused: g["installInfo"]["installStatusString"] == "PAUSED",
            })
        })
        .collect()
}

/// How far a download is: a `received download progress` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Far<'a> {
    pub offer: &'a str,
    /// In bytes.
    pub loaded: u64,
    /// It says what is loaded, how fast it goes and how long that will take: so all of it is this. None while nothing
    /// comes.
    pub total: Option<u64>,
}

/// `received download progress downloaded = [109186796], Kb/s = [104230.4], timeRemaining = [258.003], offer = [OFB-…]`
pub fn progress(line: &str) -> Option<Far<'_>> {
    let (_, said) = line.split_once("received download progress ")?;
    let field = |key: &str| {
        let (_, rest) = said.split_once(key)?;
        rest.strip_prefix(" = [")?.split_once(']').map(|(v, _)| v)
    };
    let loaded: u64 = field("downloaded")?.parse().ok()?;
    // (Its "Kb" are 1000 bytes.)
    let speed: f64 = field("Kb/s")?.parse().ok()?;
    let left: f64 = field("timeRemaining")?.parse().ok()?;
    let rest = speed * 1000.0 * left;
    let total = (speed > 0.0 && left > 0.0 && rest < 1e15).then(|| loaded + rest as u64);
    Some(Far { offer: field("offer")?, loaded, total })
}
