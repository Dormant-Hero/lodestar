//! Whether Steam is putting an update in place right now, from its `logs/content_log.txt`.
//!
//! Steam names each phase of an update as it begins: `AppID <id> App update changed : Running
//! Update,Staging,` (also `Shader update`, `Workshop update`), and `None` once it is over. While
//! it downloads, that is `Downloading,Staging`; an update whose download is there is put
//! together (`Staging`) and then moved into the game's folder (`Committing`), which can take
//! minutes when the two are on different drives. Cut off there, the game is left with files missing
//! (seen on the real machine on 23 December, by a shutdown). A client that starts says
//! `Client version: <n>`: what the one before was doing is over.
//!
//! Steam starts a new log at 4 MB, also in the middle of an update; the old one becomes
//! `content_log.previous.txt`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const PREVIOUS: &str = "content_log.previous.txt";

/// What a line says about the updates that run.
#[derive(Debug, PartialEq, Eq)]
enum Said<'a> {
    /// Steam started: no update runs yet.
    Starts,
    /// This update (AppId, "App" / "Shader" / "Workshop") is in these phases now.
    Update(u32, &'a str, &'a str),
}

fn said(line: &str) -> Option<Said<'_>> {
    let t = line.strip_prefix('[')?.split_once("] ")?.1.trim_end();
    if t.starts_with("Client version") {
        return Some(Said::Starts);
    }
    let (app, rest) = t.strip_prefix("AppID ")?.split_once(' ')?;
    let (kind, phases) = rest.split_once(" update changed : ")?;
    Some(Said::Update(app.parse().ok()?, kind, phases))
}

/// These phases put files in place. A download isn't one of them: it goes on where it was.
fn installs(phases: &str) -> bool {
    let is = |name: &str| phases.split(',').any(|p| p.trim() == name);
    is("Committing") || is("Verifying Staged") || is("Running Script") || (is("Staging") && !is("Downloading"))
}

/// An update that has begun and may put files in place next: there is nothing to download, or it
/// isn't known yet.
fn prepares(phases: &str) -> bool {
    let is = |name: &str| phases.split(',').any(|p| p.trim() == name);
    is("Running Update") && !is("Downloading") && !is("Stopping") && !installs(phases)
}

/// Steam's content log, followed from what it says when first looked at.
#[derive(Clone, Debug)]
pub struct Installs {
    logs: PathBuf,
    /// The log read (its inode) and how far; None before the first look.
    read: Option<(u64, u64)>,
    /// A line Steam hasn't finished writing yet.
    part: String,
    /// The updates being put in place.
    open: Vec<(u32, String)>,
    /// The updates that may be next.
    next: Vec<(u32, String)>,
}

impl Installs {
    pub fn new(logs: &Path) -> Installs {
        Installs { logs: logs.into(), read: None, part: String::new(), open: vec![], next: vec![] }
    }

    /// An update has begun that may put files in place next (as of the last look).
    pub fn prepares(&self) -> bool {
        !self.next.is_empty()
    }

    /// The apps Steam is installing an update of now, or was at some time since the last look (a
    /// small one is over in less than a second). The first look says only what goes on now, also
    /// when it began long before.
    pub fn look(&mut self) -> Vec<u32> {
        let mut seen: Vec<u32> = self.open.iter().map(|(a, _)| *a).collect();
        // Opened once: a new log that Steam starts now is for the next look.
        if let Ok(mut f) = File::open(self.logs.join(super::CONTENT_LOG))
            && let Ok(meta) = f.metadata()
        {
            let (ino, len) = (meta.ino(), meta.len());
            let at = match self.read {
                None => {
                    let (now, n) = read_from(&mut f, 0);
                    if !now.lines().any(|l| said(l) == Some(Said::Starts)) {
                        // This client's log goes back into the one before.
                        self.take(&self.previous(0), &mut vec![]);
                        self.part.clear();
                    }
                    self.take(&now, &mut vec![]);
                    seen.clear();
                    n
                }
                Some((i, at)) if i != ino || len < at => {
                    // A new log: first what the old one still got.
                    self.take(&self.previous(at), &mut seen);
                    self.part.clear();
                    let (now, n) = read_from(&mut f, 0);
                    self.take(&now, &mut seen);
                    n
                }
                Some((_, at)) => {
                    let (new, n) = read_from(&mut f, at);
                    self.take(&new, &mut seen);
                    at + n
                }
            };
            self.read = Some((ino, at));
        }
        seen.extend(self.open.iter().map(|(a, _)| *a));
        seen.sort_unstable();
        seen.dedup();
        seen
    }

    /// The log before this one, from `at` on.
    fn previous(&self, at: u64) -> String {
        File::open(self.logs.join(PREVIOUS)).map(|mut f| read_from(&mut f, at).0).unwrap_or_default()
    }

    fn take(&mut self, text: &str, seen: &mut Vec<u32>) {
        let text = std::mem::take(&mut self.part) + text;
        let (lines, part) = text.rsplit_once('\n').unwrap_or(("", &text));
        self.part = part.into();
        for line in lines.lines() {
            match said(line) {
                Some(Said::Starts) => {
                    self.open.clear();
                    self.next.clear();
                }
                Some(Said::Update(app, kind, phases)) => {
                    self.open.retain(|(a, k)| (*a, k.as_str()) != (app, kind));
                    self.next.retain(|(a, k)| (*a, k.as_str()) != (app, kind));
                    if installs(phases) {
                        self.open.push((app, kind.into()));
                        seen.push(app);
                    } else if prepares(phases) {
                        self.next.push((app, kind.into()));
                    }
                }
                None => {}
            }
        }
    }
}

/// The file from `at` on, and how many bytes that was (none when it is shorter or can't be read).
fn read_from(f: &mut File, at: u64) -> (String, u64) {
    let mut buf = vec![];
    // Steam's own limit is 4 MB; never more than this in one look.
    let read = f.seek(SeekFrom::Start(at)).and_then(|_| f.take(32 << 20).read_to_end(&mut buf));
    if read.is_err() {
        buf.clear();
    }
    (String::from_utf8_lossy(&buf).into_owned(), buf.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn add(dir: &Path, name: &str, lines: &[&str]) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)).unwrap();
        for l in lines {
            writeln!(f, "[2026-12-27 13:29:42] {l}").unwrap();
        }
    }

    fn log(dir: &Path, lines: &[&str]) {
        add(dir, super::super::CONTENT_LOG, lines);
    }

    #[test]
    fn phases_that_put_files_in_place() {
        for p in [
            "Running Update,Staging,",
            "Running Update,Committing,",
            "Running Update,Committing,Stopping,",
            "Running Update,Verifying Staged,",
            "Running Update,Running Script,",
        ] {
            assert!(installs(p), "{p}");
        }
        for p in [
            "None",
            "",
            "Running Update,",
            "Running Update,Reconfiguring,",
            "Running Update,Preallocating,",
            "Running Update,Downloading,Staging,",
            "Running Update,Downloading,Staging,Stopping,",
            "Running Update,Verifying Installed,",
            "Running Update,Stopping,",
        ] {
            assert!(!installs(p), "{p}");
        }
        for p in ["Running Update,", "Running Update,Reconfiguring,", "Running Update,Preallocating,"] {
            assert!(prepares(p), "{p}");
        }
        for p in [
            "None",
            "Running Update,Committing,",
            "Running Update,Downloading,Staging,",
            "Running Update,Stopping,",
            "Running Update,Reconfiguring,Stopping,",
        ] {
            assert!(!prepares(p), "{p}");
        }
    }

    #[test]
    fn an_install_is_followed_from_before_the_first_look_to_its_end() {
        let d = tempfile::tempdir().unwrap();
        log(
            d.path(),
            &[
                "Client version: 1798075442",
                "AppID 440 App update changed : Running Update,Committing,",
                "AppID 440 App update changed : None",
                "AppID 990080 App update changed : Running Update,Staging,",
                "Got 19 download sources and 0 caching proxies",
            ],
        );
        let mut i = Installs::new(d.path());
        assert_eq!(i.look(), [990080], "only what goes on now");
        assert_eq!(i.look(), [990080], "nothing new: it still goes on");
        log(d.path(), &["AppID 990080 App update changed : Running Update,"]);
        assert_eq!(i.look(), [990080], "until just now");
        assert!(i.prepares(), "its next phase isn't said yet");
        assert_eq!(i.look(), [0u32; 0]);
        log(d.path(), &["AppID 990080 App update changed : Running Update,Committing,"]);
        assert_eq!(i.look(), [990080]);
        log(d.path(), &["AppID 990080 App update changed : None"]);
        i.look();
        assert_eq!(i.look(), [0u32; 0]);
        assert!(!i.prepares());
    }

    #[test]
    fn a_small_install_between_two_looks_is_seen() {
        let d = tempfile::tempdir().unwrap();
        log(d.path(), &["Client version: 1"]);
        let mut i = Installs::new(d.path());
        assert_eq!(i.look(), [0u32; 0]);
        log(
            d.path(),
            &[
                "AppID 435150 Shader update changed : Running Update,Committing,",
                "AppID 435150 Shader update changed : None",
            ],
        );
        assert_eq!(i.look(), [435150]);
        assert_eq!(i.look(), [0u32; 0]);
    }

    #[test]
    fn one_apps_shaders_and_its_update_are_two_things() {
        let d = tempfile::tempdir().unwrap();
        log(
            d.path(),
            &[
                "AppID 570 App update changed : Running Update,Staging,",
                "AppID 570 Shader update changed : Running Update,Committing,",
                "AppID 570 Shader update changed : None",
            ],
        );
        assert_eq!(Installs::new(d.path()).look(), [570]);
    }

    #[test]
    fn a_client_that_starts_has_nothing_open() {
        let d = tempfile::tempdir().unwrap();
        log(d.path(), &["AppID 3564740 App update changed : Running Update,Committing,", "Client version: 1797911173"]);
        assert_eq!(Installs::new(d.path()).look(), [0u32; 0]);
    }

    #[test]
    fn a_new_log_in_the_middle_of_an_install() {
        let d = tempfile::tempdir().unwrap();
        let (now, before) = (d.path().join(super::super::CONTENT_LOG), d.path().join(PREVIOUS));
        log(d.path(), &["Client version: 1", "AppID 570 App update changed : Running Update,Staging,"]);
        let mut i = Installs::new(d.path());
        assert_eq!(i.look(), [570]);
        // The old log gets its last lines, then a new one begins.
        log(
            d.path(),
            &["AppID 570 App update changed : None", "AppID 440 App update changed : Running Update,Committing,"],
        );
        std::fs::rename(&now, &before).unwrap();
        log(d.path(), &["Got 19 download sources"]);
        assert_eq!(i.look(), [440, 570]);
        assert_eq!(i.look(), [440], "570's end was in the old log");
        // First looked at after that: the old log says what goes on.
        assert_eq!(Installs::new(d.path()).look(), [440]);
        log(d.path(), &["AppID 440 App update changed : None"]);
        assert_eq!(Installs::new(d.path()).look(), [0u32; 0]);
    }

    #[test]
    fn half_a_line_and_no_log_at_all() {
        let d = tempfile::tempdir().unwrap();
        let mut i = Installs::new(d.path());
        assert_eq!(i.look(), [0u32; 0]);
        let mut f = std::fs::File::create(d.path().join(super::super::CONTENT_LOG)).unwrap();
        write!(f, "[2026-12-27 13:29:42] AppID 570 App update changed : Running Update,Comm").unwrap();
        assert_eq!(i.look(), [0u32; 0]);
        writeln!(f, "itting,").unwrap();
        assert_eq!(i.look(), [570]);
    }
}
