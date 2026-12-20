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
//! * `logs/content_log.txt`: `AppID <id> update started : download <done>/<total>, …` while Steam
//!   updates the game before starting it.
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
    /// Steam's update of the game before it starts, this far (percent).
    Update(u8),
    /// Steam gave up starting the game (`AppError_<n>`).
    Failed(u32),
}

/// What `line` of console_log says about `appid`'s launch.
pub fn console(line: &str, appid: u32) -> Option<Said> {
    let rest = line.split_once(&format!("GameAction [AppID {appid}, "))?.1;
    let rest = rest.split_once("] : LaunchApp ")?.1;
    if let Some(step) = rest.strip_prefix("changed task to ") {
        return Some(Said::Step(step_of(word(step))));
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

/// What `line` of content_log says about `appid`'s update.
pub fn content(line: &str, appid: u32) -> Option<Said> {
    let rest = line.split_once(&format!("AppID {appid} update started : download "))?.1;
    let (done, total) = rest.split_once(',')?.0.split_once('/')?;
    let (done, total): (u64, u64) = (done.trim().parse().ok()?, total.trim().parse().ok()?);
    (total > 0).then(|| Said::Update((done.saturating_mul(100) / total).min(100) as u8))
}

/// The first word (Steam's step names are one word).
fn word(s: &str) -> &str {
    s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("")
}

/// Steam's step name as Lodestar says it.
fn step_of(name: &str) -> SteamStep {
    match name {
        "DownloadingDepots" => SteamStep::Updating(None),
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
}

impl Launch {
    /// Take in what a line said.
    pub fn take(&mut self, said: Said) {
        match said {
            Said::Step(s) => {
                self.step = Some(s);
                // A new step: whatever Steam asked was answered.
                self.asks = None;
            }
            Said::Asks(a) => self.asks = Some(a),
            Said::Answered => self.asks = None,
            Said::Shaders(p) => {
                if matches!(self.step, Some(SteamStep::Shaders(_))) {
                    self.step = Some(SteamStep::Shaders(Some(p)));
                }
            }
            Said::Update(p) => {
                if matches!(self.step, Some(SteamStep::Updating(_))) {
                    self.step = Some(SteamStep::Updating(Some(p)));
                }
            }
            Said::Failed(n) => self.failed = Some(n),
        }
    }

    /// What to show: that Steam gave up, else its question, else its step.
    pub fn shown(&self) -> Option<SteamStep> {
        self.failed.map(SteamStep::Failed).or(self.asks.map(SteamStep::Asks)).or(self.step)
    }
}

/// The three logs, followed from where they ended when the launch began.
#[derive(Debug, Default)]
pub struct Tail {
    files: Vec<Followed>,
}

#[derive(Debug)]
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
    Console,
    Shader,
    Content,
}

impl Tail {
    /// From the end of the logs of every Steam install among `roots` (each log folder once).
    pub fn new(roots: &[PathBuf]) -> Tail {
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
                ("console_log.txt", Kind::Console),
                ("shader_log.txt", Kind::Shader),
                ("content_log.txt", Kind::Content),
            ] {
                let path = d.join(name);
                let meta = std::fs::metadata(&path).ok();
                let at = meta.as_ref().map_or(0, |m| m.len());
                let ino = meta.map(|m| std::os::unix::fs::MetadataExt::ino(&m));
                files.push(Followed { path, kind, at, ino, part: String::new() });
            }
        }
        Tail { files }
    }

    /// What the lines written since the last look say about `appid`, in order (console_log's
    /// steps before the other logs' progress, which only counts within its step).
    pub fn read(&mut self, appid: u32) -> Vec<Said> {
        let mut out = vec![];
        for f in &mut self.files {
            for line in f.new_lines() {
                let said = match f.kind {
                    Kind::Console => console(&line, appid),
                    Kind::Shader => shader(&line, appid),
                    Kind::Content => content(&line, appid),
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
        assert_eq!(ga("changed task to DownloadingDepots with \"\""), Some(Said::Step(SteamStep::Updating(None))));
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
    fn shader_and_update_progress() {
        let s = |t: &str| shader(&line(t), APP);
        assert_eq!(s("Starting processing job for app 2679460!"), Some(Said::Shaders(0)));
        assert_eq!(s("Still replaying 2679460 (34%, 21872/31954)."), Some(Said::Shaders(34)));
        assert_eq!(s("Still replaying 2679460 (99%, 101757/102004)."), Some(Said::Shaders(99)));
        assert_eq!(s("Still replaying 1086940 (34%, 1/2)."), None);
        assert_eq!(s("Still replaying 26794601 (34%, 1/2)."), None);
        assert_eq!(s("[ App ID 2679460 ] fossilize_replay completed, remove from build queue."), None);
        let c = |t: &str| content(&line(t), APP);
        assert_eq!(
            c("AppID 2679460 update started : download 0/404499168, store 0/0, reuse 0/0, delta 0/0, stage 0/426"),
            Some(Said::Update(0))
        );
        assert_eq!(c("AppID 2679460 update started : download 101/404, store 0/0"), Some(Said::Update(25)));
        assert_eq!(c("AppID 2679460 update started : download 0/0, store 0/0"), None);
        assert_eq!(c("AppID 1086940 update started : download 1/2, store 0/0"), None);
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
        let mut t = Tail::new(&[root.clone(), link, dir.path().join("none")]);
        assert_eq!(t.files.len(), 3);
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
