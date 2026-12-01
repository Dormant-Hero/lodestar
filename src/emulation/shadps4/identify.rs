//! Is a shadPS4 program the Qt launcher or the emulator? The file name says so for the usual
//! release files; otherwise a plain program is searched for a message only the launcher has,
//! and an AppImage's runtime is asked to mount it (`--appimage-mount`, which runs nothing of the
//! app) to see which program it holds. Answers are kept per file (path, size, modification
//! time) in Lodestar's cache folder, so each file is looked into once, not on every start.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The launcher's answer to being started with arguments but no emulator named.
const MARKER: &[u8] = b"Please provide a name or path for the emulator core";

/// The launcher's program inside its AppImage.
const LAUNCHER_IN_APPIMAGE: &str = "usr/bin/shadPS4QtLauncher";

/// How long an AppImage gets to say where it is mounted.
const MOUNT_WAIT: Duration = Duration::from_secs(3);

/// The file in Lodestar's cache folder that keeps the answers.
const STORE_FILE: &str = "shadps4-programs.json";

/// What was found out about one file, and the file as it was then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Answer {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    launcher: bool,
}

/// The answers so far, kept in `file` (when there is one) for the next start of Lodestar.
#[derive(Debug, Default)]
pub(super) struct Answers {
    file: Option<PathBuf>,
    loaded: bool,
    seen: Vec<Answer>,
    /// Looks that got no answer (an AppImage that didn't say where it mounted in time): taken
    /// as "not the launcher" until Lodestar starts again, never kept in `file`.
    unsure: Vec<Answer>,
}

impl Answers {
    pub(super) fn stored_in(file: Option<PathBuf>) -> Answers {
        Answers { file, ..Default::default() }
    }

    /// The answer for `path` (`meta`: its metadata now): the one kept while the file is
    /// unchanged, else `look`'s, which is then kept. `look` gives None when it got no answer:
    /// "not the launcher" for now, looked at again on the next start.
    pub(super) fn answer(
        &mut self,
        path: &Path,
        meta: &std::fs::Metadata,
        look: impl FnOnce() -> Option<bool>,
    ) -> bool {
        if !self.loaded {
            self.loaded = true;
            let text = self.file.as_ref().and_then(|f| std::fs::read(f).ok());
            self.seen = text.and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        }
        let (len, modified) = (meta.len(), meta.modified().ok());
        let same = |a: &&Answer| a.path == path && a.len == len && a.modified == modified;
        if let Some(a) = self.seen.iter().chain(&self.unsure).find(same) {
            return a.launcher;
        }
        let Some(launcher) = look() else {
            log::info!("{}: couldn't tell whether it is shadPS4's launcher; trying again next start", path.display());
            self.unsure.retain(|a| a.path != path);
            self.unsure.push(Answer { path: path.to_path_buf(), len, modified, launcher: false });
            return false;
        };
        self.seen.retain(|a| a.path != path);
        self.seen.push(Answer { path: path.to_path_buf(), len, modified, launcher });
        if let Some(f) = &self.file {
            self.seen.retain(|a| a.path.exists());
            let saved = serde_json::to_vec(&self.seen).map_err(std::io::Error::other);
            if let Err(e) = saved.and_then(|bytes| crate::fsutil::write_atomic(f, &bytes)) {
                log::warn!("{}: {e}", f.display());
            }
        }
        launcher
    }
}

static ANSWERS: Mutex<Option<Answers>> = Mutex::new(None);

/// Where the answers are kept: Lodestar's cache folder (none in tests).
fn store_file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::config::Paths::detect().cache_dir.join(STORE_FILE))
}

/// Is `path` shadPS4's Qt launcher? `appimage`: it is an AppImage.
pub fn is_launcher(path: &Path, appimage: bool) -> bool {
    if let Some(v) = by_name(path) {
        return v;
    }
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    // Held while looking: two detections at once mount an AppImage once.
    let mut answers = ANSWERS.lock();
    answers.get_or_insert_with(|| Answers::stored_in(store_file())).answer(path, &meta, || {
        if !appimage {
            Some(contains(path, MARKER))
        } else if is_type2_appimage(path) {
            holds_launcher(path, MOUNT_WAIT)
        } else {
            Some(false)
        }
    })
}

/// What the file name says: `shadPS4QtLauncher…` and the `Shadps4-qt.AppImage` its releases
/// ship are the launcher, `Shadps4-sdl…` the emulator, and a tool named after shadPS4
/// (`ShadPs4Plus-PkgExtractor…`) neither. None: the name doesn't say.
pub(super) fn by_name(path: &Path) -> Option<bool> {
    let file = path.file_name()?.to_string_lossy();
    let name = file.to_lowercase();
    if crate::emulation::program_check::tool_word(&file).is_some() {
        Some(false)
    } else if name.contains("qtlauncher") || name.starts_with("shadps4-qt") {
        Some(true)
    } else if name.contains("sdl") {
        Some(false)
    } else {
        None
    }
}

/// Does the file hold `needle`? Read in blocks, never all at once.
pub(super) fn contains(path: &Path, needle: &[u8]) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut buf = vec![0u8; 1 << 20];
    let keep = needle.len().saturating_sub(1);
    let mut filled = 0;
    loop {
        let n = match f.read(&mut buf[filled..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => n,
        };
        let end = filled + n;
        if buf[..end].windows(needle.len()).any(|w| w == needle) {
            return true;
        }
        // Keep the tail: the text may be split between two blocks.
        let from = end.saturating_sub(keep);
        buf.copy_within(from..end, 0);
        filled = end - from;
    }
}

/// A type 2 AppImage (`AI\x02` after the ELF magic): its runtime understands
/// `--appimage-mount`. Older ones would start the app instead, so they are never asked.
fn is_type2_appimage(path: &Path) -> bool {
    let mut head = [0u8; 11];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok()
        && head[..4] == *b"\x7fELF"
        && head[8..11] == *b"AI\x02"
}

/// Mount the AppImage `path` (its runtime prints the mount point and keeps it mounted until it
/// is stopped) and see whether the launcher's program is inside. None: it didn't say in `wait`.
pub(super) fn holds_launcher(path: &Path, wait: Duration) -> Option<bool> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(path);
    cmd.arg("--appimage-mount").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::addons::run::spawn_retrying(&mut cmd).ok()?;
    let out = child.stdout.take()?;
    let (tx, rx) = crossbeam_channel::bounded(1);
    let reader = std::thread::Builder::new().name("appimage-mount".into()).spawn(move || {
        let mut line = String::new();
        let _ = std::io::BufReader::new(out).read_line(&mut line);
        let _ = tx.send(line);
    });
    let mount = reader.ok().and_then(|_| rx.recv_timeout(wait).ok());
    let found = mount.map(|l| PathBuf::from(l.trim())).filter(|m| m.is_absolute() && m.is_dir());
    let answer = found.map(|m| m.join(LAUNCHER_IN_APPIMAGE).exists());
    stop(&mut child);
    answer
}

/// Stop the runtime politely (it unmounts on SIGTERM), then for good.
fn stop(child: &mut std::process::Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        // SAFETY: signals only the child started above, which hasn't been waited for yet.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    for _ in 0..20 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
}
