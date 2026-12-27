//! What Steam says in its own logs while it gets a game ready, read as it writes them: the
//! Starting line names each stage as it happens, with Steam's own progress where it logs numbers.
//!
//! * `logs/console_log.txt`: each step of a launch, `GameAction [AppID <id>, ActionID <n>] :
//!   LaunchApp changed task to <Step> with ""` (CheckShaderDepotManifest, DownloadingDepots,
//!   ProcessingInstallScript, SynchronizingCloud, ProcessingShaderCache, CreatingProcess …), and
//!   `LaunchApp waiting for user response to <Step> "<detail>"` when Steam waits. Steam logs that
//!   wait for every launch at ShowInterstitials, ProcessingShaderCache and CreatingProcess without
//!   asking anything; any other step it waits on is a question in its window (the game's licence
//!   agreement, which launch option, cloud saves out of sync), until `continues with user
//!   response`. `LaunchApp failed with AppError_<n>` ends the launch.
//! * `logs/shader_log.txt`: `Still replaying <id> (34%, 21872/31954).` about every ten seconds
//!   while Steam processes the game's shaders.
//!
//! * `logs/bootstrap_log.txt`, only when Lodestar starts Steam: Steam updating itself before it
//!   starts (`Found pending update`, `Extracting package...`, `Cleaning up...`; or downloading the
//!   update first), in a small window of its own, until `Update complete, launching Steam...`.
//!   An error or anything that isn't the update ends it. Steam looks for updates while it runs too
//!   (`Background update loop …`): without a window, so that doesn't count.
//!
//! * `logs/webhelper_js.txt`: `LaunchGameAction: OnGameActionUserRequest: <id> LaunchApp
//!   ProcessingShaderCache`, written by Steam's interface as it opens its main window for the
//!   shaders. console_log says so up to a second later on a cold start (64 launches in October to
//!   December 2026: always there, in a quarter of them in the second before console_log's line).
//!
//! content_log.txt says an update's size only once, when it starts (`update started : download
//! 0/404499168`), so updates get no progress; at a launch Steam's download (DownloadingDepots) is
//! often the game's shader depot rather than a game update, so the line names neither.
//!
//! Only lines written after the launch are read ([`Tail::new`] starts at the files' ends), from
//! every Steam install found (native, Flatpak). No other log is read; Steam's login files never.
//! Found on the real machine (Metaphor: ReFantazio, 19 and 20 December): the lines above, in that
//! order, the shader progress logged every ten seconds.

use crate::launch::{SteamAsk, SteamStep};
use std::path::PathBuf;

/// What one log line says about game `appid`'s launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Steam moved on to this step.
    Step(SteamStep),
    /// Steam waits for the player in its window.
    Asks(SteamAsk),
    /// The player answered Steam's question.
    Answered,
    /// Steam's shader processing for the game, this far (percent).
    Shaders(u8),
    /// Steam gave up starting the game (`AppError_<n>`).
    Failed(u32),
    /// Steam updates itself before it starts (true), or no longer does.
    Updating(bool),
    /// Steam's interface opens its main window for the game's shaders.
    ShowsShaders,
}

/// What `line` of bootstrap_log says about Steam updating itself as it starts.
pub fn bootstrap(line: &str) -> Option<Said> {
    let t = line.strip_prefix('[')?.split_once("] ")?.1.trim_end();
    let low = t.to_ascii_lowercase();
    let goes_on = ["using defaults", "continuing anyway"].iter().any(|e| low.ends_with(e));
    // A full disk and a damaged package may be said without "Error: ".
    let bad = ["error", "corrupt"].iter().any(|b| low.starts_with(b))
        || ["failed", "disk space"].iter().any(|b| low.contains(b));
    if bad && !goes_on {
        return Some(Said::Updating(false));
    }
    const UPDATES: [&str; 6] = [
        "Checking for update on startup",
        "Found pending update",
        "Installing update...",
        "Extracting package...",
        "Cleaning up...",
        // Exactly this: while Steam runs, it logs its background download as "Downloading
        // update (1,234 of 260,542 KB)...".
        "Downloading update...",
    ];
    if UPDATES.contains(&t) {
        return Some(Said::Updating(true));
    }
    const OTHERS: [&str; 6] = [
        "Update complete",
        "Nothing to do",
        "Shutdown",
        "Startup - ",
        "Verifying installation",
        "Background update loop",
    ];
    OTHERS.iter().any(|o| t.starts_with(o)).then_some(Said::Updating(false))
}

/// What `line` of console_log says about `appid`'s launch.
pub fn console(line: &str, appid: u32) -> Option<Said> {
    let rest = line.split_once(&format!("GameAction [AppID {appid}, "))?.1;
    let rest = rest.split_once("] : LaunchApp ")?.1;
    if let Some(step) = rest.strip_prefix("changed task to ") {
        // "Failed" follows Steam's error line (`failed with AppError_<n>`), which says it all.
        let step = word(step);
        return (step != "Failed").then(|| Said::Step(step_of(step)));
    }
    if let Some(step) = rest.strip_prefix("waiting for user response to ") {
        let step = word(step);
        return match step {
            // Logged for every launch; Steam goes on by itself.
            "ShowInterstitials" | "CreatingProcess" | "ProcessingShaderCache" => None,
            "ShowEula" => Some(Said::Asks(SteamAsk::Licence)),
            "ShowLaunchOption" => Some(Said::Asks(SteamAsk::LaunchOption)),
            "SynchronizingCloud" => Some(Said::Asks(SteamAsk::CloudConflict)),
            _ => Some(Said::Asks(SteamAsk::Other)),
        };
    }
    if rest.starts_with("continues with user response") {
        return Some(Said::Answered);
    }
    if let Some(e) = rest.strip_prefix("failed with AppError_") {
        return Some(Said::Failed(word(e).parse().unwrap_or(0)));
    }
    None
}

/// What `line` of shader_log says about `appid`'s shaders.
pub fn shader(line: &str, appid: u32) -> Option<Said> {
    if line.contains(&format!("Starting processing job for app {appid}!")) {
        return Some(Said::Shaders(0));
    }
    let rest = line.split_once(&format!("Still replaying {appid} ("))?.1;
    let pct: u32 = rest.split_once('%')?.0.trim().parse().ok()?;
    Some(Said::Shaders(pct.min(100) as u8))
}

/// What `line` of webhelper_js says about `appid`'s launch.
pub fn interface(line: &str, appid: u32) -> Option<Said> {
    let rest = line.split_once(&format!("OnGameActionUserRequest: {appid} LaunchApp "))?.1;
    (word(rest) == "ProcessingShaderCache").then_some(Said::ShowsShaders)
}

/// The first word (Steam's step names are one word).
fn word(s: &str) -> &str {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("")
}

/// Steam's step name as Lodestar says it.
fn step_of(name: &str) -> SteamStep {
    match name {
        "DownloadingDepots" => SteamStep::Downloading,
        "VerifyingFiles" => SteamStep::Verifying,
        "SynchronizingCloud" => SteamStep::Cloud,
        "ProcessingShaderCache" => SteamStep::Shaders(None),
        "WaitingPrevProcess" => SteamStep::WaitingPrevious,
        "CreatingProcess" | "WaitingGameWindow" | "Completed" => SteamStep::Launching,
        // CheckShaderDepotManifest, ProcessingInstallScript, RunningInstallScript,
        // SynchronizingStats, ShowInterstitials, SynchronizingControllerConfig,
        // SiteLicenseSeatCheckout, DelayLaunch, UpdatingAppTicket … and any step Steam adds.
        _ => SteamStep::Setup,
    }
}

/// Where Steam stands with a game's launch, from its logs so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The step Steam is at, with its progress (None: no line about the game yet).
    pub step: Option<SteamStep>,
    /// Steam's question the player hasn't answered yet.
    pub asks: Option<SteamAsk>,
    /// Steam gave up (`AppError_<n>`).
    pub failed: Option<u32>,
    /// Steam updates itself before it starts.
    pub updating: bool,
}

impl Launch {
    /// Take in what a line said.
    pub fn take(&mut self, said: Said) {
        match said {
            Said::Step(s) => {
                self.step = Some(s);
                // A new step: whatever Steam asked was answered, and after an error the player
                // tried again (Steam runs that as a new action for the same game).
                self.asks = None;
                self.failed = None;
                self.updating = false;
            }
            Said::Asks(a) => self.asks = Some(a),
            Said::Answered => self.asks = None,
            Said::Shaders(p) => {
                if matches!(self.step, Some(SteamStep::Shaders(_))) {
                    self.step = Some(SteamStep::Shaders(Some(p)));
                }
            }
            Said::Failed(n) => self.failed = Some(n),
            Said::Updating(on) => self.updating = on,
            // Only about its window (`super::quiet`): the step itself is console_log's.
            Said::ShowsShaders => {}
        }
    }

    /// What to show: that Steam gave up, else its question, else that it updates itself, else
    /// its step.
    pub fn shown(&self) -> Option<SteamStep> {
        self.failed
            .map(SteamStep::Failed)
            .or(self.asks.map(SteamStep::Asks))
            .or(self.updating.then_some(SteamStep::Updating))
            .or(self.step)
    }
}

/// The logs, followed from where they ended when the launch began.
#[derive(Clone, Debug, Default)]
pub struct Tail {
    files: Vec<Followed>,
}

#[derive(Clone, Debug)]
struct Followed {
    path: PathBuf,
    kind: Kind,
    at: u64,
    /// The file read (its inode): Steam starts its logs anew (the old one moved aside).
    ino: Option<u64>,
    /// A line Steam hasn't finished writing yet.
    part: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bootstrap,
    Console,
    Shader,
    Interface,
}

impl Tail {
    /// From the end of the logs of every Steam install among `roots` (each log folder once).
    /// `starts_steam`: this launch starts Steam, so whether it updates itself first is read too.
    pub fn new(roots: &[PathBuf], starts_steam: bool) -> Tail {
        let mut dirs: Vec<PathBuf> = vec![];
        for r in roots {
            let d = r.join("logs");
            let real = std::fs::canonicalize(&d).unwrap_or(d);
            if real.is_dir() && !dirs.contains(&real) {
                dirs.push(real);
            }
        }
        let mut files = vec![];
        for d in dirs {
            for (name, kind) in [
                ("bootstrap_log.txt", Kind::Bootstrap),
                ("console_log.txt", Kind::Console),
                ("shader_log.txt", Kind::Shader),
                ("webhelper_js.txt", Kind::Interface),
            ] {
                if kind == Kind::Bootstrap && !starts_steam {
                    continue;
                }
                let path = d.join(name);
                let meta = std::fs::metadata(&path).ok();
                let at = meta.as_ref().map_or(0, |m| m.len());
                let ino = meta.map(|m| std::os::unix::fs::MetadataExt::ino(&m));
                files.push(Followed { path, kind, at, ino, part: String::new() });
            }
        }
        Tail { files }
    }

    /// The log folders followed.
    pub fn dirs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.files.iter().filter_map(|f| f.path.parent().map(PathBuf::from)).collect();
        out.dedup();
        out
    }

    /// What the lines written since the last look say about `appid`, in order (console_log's
    /// steps before the other logs' progress, which only counts within its step).
    pub fn read(&mut self, appid: u32) -> Vec<Said> {
        let mut out = vec![];
        for f in &mut self.files {
            for line in f.new_lines() {
                let said = match f.kind {
                    Kind::Bootstrap => bootstrap(&line),
                    Kind::Console => console(&line, appid),
                    Kind::Shader => shader(&line, appid),
                    Kind::Interface => interface(&line, appid),
                };
                out.extend(said);
            }
        }
        out
    }
}

/// At most this much of a log is read in one look (a log written very fast is caught up with
/// over a few looks).
const READ_AT_MOST: u64 = 256 * 1024;

impl Followed {
    fn new_lines(&mut self) -> Vec<String> {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(meta) = std::fs::metadata(&self.path) else { return vec![] };
        let (len, ino) = (meta.len(), std::os::unix::fs::MetadataExt::ino(&meta));
        if len < self.at || self.ino.is_some_and(|i| i != ino) {
            // Steam started a new log (the old one moved to *.previous.txt).
            self.at = 0;
            self.part.clear();
        }
        self.ino = Some(ino);
        if len == self.at {
            return vec![];
        }
        let Ok(mut file) = std::fs::File::open(&self.path) else { return vec![] };
        if file.seek(SeekFrom::Start(self.at)).is_err() {
            return vec![];
        }
        let mut buf = vec![];
        let n = file.take(READ_AT_MOST).read_to_end(&mut buf).unwrap_or(0);
        self.at += n as u64;
        self.part.push_str(&String::from_utf8_lossy(&buf[..n]));
        let mut lines: Vec<String> = self.part.split('\n').map(str::to_string).collect();
        self.part = lines.pop().unwrap_or_default();
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const APP: u32 = 2679460;

    fn line(s: &str) -> String {
        format!("[2026-12-19 21:02:18] {s}")
    }

    #[test]
    fn console_steps_and_questions() {
        let c = |s: &str| console(&line(s), APP);
        let ga = |rest: &str| c(&format!("GameAction [AppID 2679460, ActionID 1] : LaunchApp {rest}"));
        assert_eq!(ga("changed task to CheckShaderDepotManifest with \"\""), Some(Said::Step(SteamStep::Setup)));
        assert_eq!(ga("changed task to ProcessingInstallScript with \"\""), Some(Said::Step(SteamStep::Setup)));
        assert_eq!(ga("changed task to DownloadingDepots with \"\""), Some(Said::Step(SteamStep::Downloading)));
        assert_eq!(ga("changed task to SynchronizingCloud with \"\""), Some(Said::Step(SteamStep::Cloud)));
        assert_eq!(ga("changed task to ProcessingShaderCache with \"\""), Some(Said::Step(SteamStep::Shaders(None))));
        assert_eq!(ga("changed task to WaitingPrevProcess with \"\""), Some(Said::Step(SteamStep::WaitingPrevious)));
        assert_eq!(ga("changed task to CreatingProcess with \"\""), Some(Said::Step(SteamStep::Launching)));
        assert_eq!(ga("changed task to SomethingNew with \"\""), Some(Said::Step(SteamStep::Setup)));
        // Waits Steam logs for every launch: no question.
        for s in ["ShowInterstitials", "ProcessingShaderCache", "CreatingProcess"] {
            assert_eq!(ga(&format!("waiting for user response to {s} \"\"")), None, "{s}");
        }
        assert_eq!(ga("waiting for user response to ShowEula \"\""), Some(Said::Asks(SteamAsk::Licence)));
        assert_eq!(ga("waiting for user response to ShowLaunchOption \"\""), Some(Said::Asks(SteamAsk::LaunchOption)));
        assert_eq!(
            ga("waiting for user response to SynchronizingCloud \"syncfailed\""),
            Some(Said::Asks(SteamAsk::CloudConflict))
        );
        assert_eq!(ga("waiting for user response to ShowCDKey \"\""), Some(Said::Asks(SteamAsk::Other)));
        assert_eq!(ga("continues with user response \"skip\""), Some(Said::Answered));
        assert_eq!(ga("failed with AppError_18 with \"\""), Some(Said::Failed(18)));
        // Another game's launch, or another line: nothing.
        assert_eq!(
            console(&line("GameAction [AppID 4259190, ActionID 1] : LaunchApp changed task to CreatingProcess"), APP),
            None
        );
        assert_eq!(
            console(&line("GameAction [AppID 26794600, ActionID 1] : LaunchApp changed task to CreatingProcess"), APP),
            None
        );
        assert_eq!(c("ExecuteSteamURL: \"steam://rungameid/2679460\""), None);
    }

    #[test]
    fn the_interface_says_it_opens_its_window() {
        let i = |t: &str| interface(&line(&format!("SteamUI: INFO: LaunchGameAction: {t}")), APP);
        assert_eq!(i("OnGameActionUserRequest: 2679460 LaunchApp ProcessingShaderCache "), Some(Said::ShowsShaders));
        assert_eq!(i("OnGameActionUserRequest: 2679460 LaunchApp ShowInterstitials "), None);
        assert_eq!(i("OnGameActionUserRequest: 26794600 LaunchApp ProcessingShaderCache "), None);
        assert_eq!(i("OnGameActionUserRequest: 1086940 LaunchApp ProcessingShaderCache "), None);
        let mut l = Launch { step: Some(SteamStep::Cloud), ..Default::default() };
        l.take(Said::ShowsShaders);
        assert_eq!(l.shown(), Some(SteamStep::Cloud), "the step comes from console_log");
    }

    #[test]
    fn shader_progress() {
        let s = |t: &str| shader(&line(t), APP);
        assert_eq!(s("Starting processing job for app 2679460!"), Some(Said::Shaders(0)));
        assert_eq!(s("Still replaying 2679460 (34%, 21872/31954)."), Some(Said::Shaders(34)));
        assert_eq!(s("Still replaying 2679460 (99%, 101757/102004)."), Some(Said::Shaders(99)));
        assert_eq!(s("Still replaying 1086940 (34%, 1/2)."), None);
        assert_eq!(s("Still replaying 26794601 (34%, 1/2)."), None);
        assert_eq!(s("[ App ID 2679460 ] fossilize_replay completed, remove from build queue."), None);
    }

    /// The real launch of 19 December, step by step: what the Starting line says at each.
    #[test]
    fn a_launch_as_steam_logged_it() {
        let ga = |rest: &str| format!("GameAction [AppID 2679460, ActionID 1] : LaunchApp {rest}");
        let mut l = Launch::default();
        let feed = |l: &mut Launch, said: Option<Said>| {
            if let Some(s) = said {
                l.take(s);
            }
        };
        feed(&mut l, console(&line(&ga("changed task to CheckShaderDepotManifest with \"\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Setup));
        feed(&mut l, console(&line(&ga("changed task to ProcessingShaderCache with \"\"")), APP));
        feed(&mut l, console(&line(&ga("waiting for user response to ProcessingShaderCache \"\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Shaders(None)));
        feed(&mut l, shader(&line("Still replaying 2679460 (15%, 9641/31843)."), APP));
        assert_eq!(l.shown(), Some(SteamStep::Shaders(Some(15))));
        feed(&mut l, console(&line(&ga("changed task to CreatingProcess with \"\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Launching));
        // Shader progress outside the shader step (Steam's background work) doesn't count.
        feed(&mut l, shader(&line("Still replaying 2679460 (50%, 0/120730)."), APP));
        assert_eq!(l.shown(), Some(SteamStep::Launching));
        // A question, then its answer.
        feed(&mut l, console(&line(&ga("waiting for user response to ShowEula \"\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Asks(SteamAsk::Licence)));
        feed(&mut l, console(&line(&ga("continues with user response \"0\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Launching));
        feed(&mut l, console(&line(&ga("failed with AppError_18 with \"\"")), APP));
        assert_eq!(l.failed, Some(18));
        assert_eq!(l.shown(), Some(SteamStep::Failed(18)));
        feed(&mut l, console(&line(&ga("changed task to Failed with \"\"")), APP));
        assert_eq!(l.shown(), Some(SteamStep::Failed(18)), "Steam's Failed step says nothing more");
        // The player tried again: Steam's new action for the game.
        let retry = "GameAction [AppID 2679460, ActionID 2] : LaunchApp changed task to SynchronizingCloud with \"\"";
        feed(&mut l, console(&line(retry), APP));
        assert_eq!((l.failed, l.shown()), (None, Some(SteamStep::Cloud)));
    }

    /// Steam updating itself, as its log said on the real machine (23 and 24 November and
    /// December): a waiting update installed, one downloaded first, and one that failed.
    #[test]
    fn steam_updating_itself() {
        let run = |lines: &[&str]| -> Vec<bool> {
            let mut l = Launch::default();
            lines
                .iter()
                .map(|t| {
                    if let Some(s) = bootstrap(&line(t)) {
                        l.take(s);
                    }
                    assert_eq!(l.shown(), l.updating.then_some(SteamStep::Updating), "{t}");
                    l.updating
                })
                .collect()
        };
        let waiting = [
            ("Startup - updater built Dec 20 2026 22:58:11", false),
            ("Opted in to client beta 'publicbeta' via beta file", false),
            ("Found pending update", true),
            ("Installing update...", true),
            ("Extracting package...", true),
            ("Installing update...", true),
            ("Cleaning up...", true),
            ("Update complete, launching Steam...", false),
            ("Shutdown", false),
            ("Startup - updater built Dec 21 2026 22:00:29", false),
            ("Verifying installation...", false),
            ("Verification complete", false),
        ];
        assert_eq!(run(&waiting.map(|x| x.0)), waiting.map(|x| x.1));
        let downloaded = [
            ("Checking for update on startup", true),
            ("Checking for available updates...", true),
            ("Manifest download: send request", true),
            ("Downloading update (14,076 of 260,542 KB)...", true),
            ("Download complete.", true),
            ("Extracting package...", true),
            ("Update complete, launching Steam...", false),
        ];
        assert_eq!(run(&downloaded.map(|x| x.0)), downloaded.map(|x| x.1));
        assert_eq!(run(&["Checking for update on startup", "Nothing to do"]), [true, false]);
        let failed = ["Downloading update...", "Error: Download failed: http error 0"];
        assert_eq!(run(&failed), [true, false], "its window may say so: left alone");
        for t in [
            "Failed to apply update, reverting...",
            "Failed to unzip package (steam_client.zip)",
            "failed to load manifest from buffer.",
            "ERROR: no space left",
            "Not enough free disk space",
            "Steam needs at least 250MB of free disk space to update.",
            "Corrupt package file (steam_client.zip)",
        ] {
            assert_eq!(run(&["Extracting package...", t]), [true, false], "{t}");
        }
        // Steam goes on after these.
        for t in [
            "Failed to load cached hosts file (File 'update_hosts_cached.vdf' not found), using defaults",
            "Failed to remove temporary unzip folder, continuing anyway",
            "Cache miss for steam_client.zip - file 'steam_client.zip' corrupt",
        ] {
            assert_eq!(run(&["Extracting package...", t]), [true, true], "{t}");
        }
        // While Steam runs it looks for updates and downloads them without a window.
        let background = [
            "Background update loop checking for update. . .",
            "Checking for available updates...",
            "Downloading update (137,967 of 223,700 KB)...",
            "Download complete.",
        ];
        assert_eq!(run(&background), [false; 4]);
        assert_eq!(bootstrap("Found pending update"), None, "not a whole line");
    }

    /// The updater's log counts only for a launch that starts Steam, and Steam working on the
    /// game ends the update.
    #[test]
    fn the_updaters_log_is_read_when_the_launch_starts_steam() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let mut cold = Tail::new(std::slice::from_ref(&root), true);
        let mut warm = Tail::new(std::slice::from_ref(&root), false);
        std::fs::write(root.join("logs/bootstrap_log.txt"), line("Found pending update\n")).unwrap();
        assert_eq!(cold.read(APP), vec![Said::Updating(true)]);
        assert!(warm.read(APP).is_empty());
        let mut l = Launch { updating: true, ..Default::default() };
        l.take(Said::Step(SteamStep::Setup));
        assert_eq!(l.shown(), Some(SteamStep::Setup));
    }

    #[test]
    fn the_tail_reads_only_new_whole_lines_of_each_log() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Steam");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let console_log = root.join("logs/console_log.txt");
        std::fs::write(
            &console_log,
            line("GameAction [AppID 2679460, ActionID 1] : LaunchApp changed task to Completed\n"),
        )
        .unwrap();
        // The same install twice (a link to it): read once.
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let mut t = Tail::new(&[root.clone(), link, dir.path().join("none")], false);
        assert_eq!(t.files.len(), 3);
        assert_eq!(t.dirs(), [std::fs::canonicalize(root.join("logs")).unwrap()]);
        assert!(t.read(APP).is_empty(), "what was there before the launch isn't read");
        let mut f = std::fs::OpenOptions::new().append(true).open(&console_log).unwrap();
        let half = "[2026-12-19 21:02:19] GameAction [AppID 2679460, ActionID 2] : LaunchApp changed task to Proc";
        write!(
            f,
            "{}\n{half}",
            line("GameAction [AppID 2679460, ActionID 2] : LaunchApp changed task to SynchronizingCloud with \"\"")
        )
        .unwrap();
        assert_eq!(t.read(APP), vec![Said::Step(SteamStep::Cloud)], "the half-written line waits");
        writeln!(f, "essingShaderCache with \"\"").unwrap();
        assert_eq!(t.read(APP), vec![Said::Step(SteamStep::Shaders(None))]);
        // shader_log appears later: read from its start.
        std::fs::write(root.join("logs/shader_log.txt"), line("Still replaying 2679460 (40%, 4/10).\n")).unwrap();
        assert_eq!(t.read(APP), vec![Said::Shaders(40)]);
        // A new console_log (shorter than where the old one was read to): read from its start.
        std::fs::write(
            &console_log,
            line("GameAction [AppID 2679460, ActionID 3] : LaunchApp changed task to CreatingProcess\n"),
        )
        .unwrap();
        assert_eq!(t.read(APP), vec![Said::Step(SteamStep::Launching)]);
        // The old one moved aside and a new one started, already longer than where the old one
        // was read to: read from its start too.
        std::fs::rename(&console_log, root.join("logs/console_log.previous.txt")).unwrap();
        let long = format!(
            "{}{}",
            line(&"x".repeat(300)) + "\n",
            line("GameAction [AppID 2679460, ActionID 4] : LaunchApp changed task to SynchronizingCloud\n")
        );
        std::fs::write(&console_log, long).unwrap();
        assert_eq!(t.read(APP), vec![Said::Step(SteamStep::Cloud)]);
    }
}
