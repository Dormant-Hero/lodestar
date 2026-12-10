//! Programs started on their own from Lodestar, not as a game: an emulator opened by itself, a
//! firmware installer. Detached (own process group), no playtime, nothing tracked; started like a
//! game launch otherwise (none of Lodestar's own variables, none of its descriptors).
//!
//! Their output goes straight into `<log dir>/open-<name>.log`, so they never depend on Lodestar
//! still running. While it runs, a log that grows past [`TRIM`]'s size loses its middle: the first
//! part stays, then a line saying output was left out, then what the program wrote since. A log
//! left growing by a program an earlier Lodestar started is trimmed the same way at start-up
//! ([`trim_left_logs`]); opening the program again starts it afresh.
//! Steam's own output is never kept: "Start it from Steam" while Steam isn't running starts the
//! Steam client, which would write to the log for as long as Steam runs (days), Lodestar or not.
//! One that fails at once (exits non-zero within the same window as a failed Play) is reported,
//! with what its log says, by [`take_failures`] (polled by the app, which shows it).

use super::scope::{self, Kind, Scope};
use super::track::{FAIL_WINDOW, log_tail, tilde};
use crate::model::LaunchSpec;
use parking_lot::Mutex;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Failures not shown yet.
static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// How a log is kept small while Lodestar runs.
#[derive(Clone, Copy)]
struct Trim {
    /// The log's first bytes, kept for good.
    keep: u64,
    /// How much may follow them before that is left out again.
    room: u64,
    /// How often the log's size is looked at.
    every: Duration,
    /// Not before this: a failure at once is reported by the log's real end.
    after: Duration,
}

const TRIM: Trim =
    Trim { keep: 4 * 1024 * 1024, room: 1024 * 1024, every: Duration::from_secs(30), after: FAIL_WINDOW };

/// Put in where output was left out.
const LEFT_OUT: &str = "\n# Lodestar: some of the output is left out here (the log would grow too big)\n";

/// What failed since the last call ("RetroArch: exited with code 1: … (log: …)").
pub(crate) fn take_failures() -> Vec<String> {
    std::mem::take(&mut *FAILED.lock())
}

/// Where `name`'s output goes.
pub(crate) fn log_path(log_dir: &Path, name: &str) -> PathBuf {
    log_dir.join(format!("open-{}.log", super::spawn::slug(name)))
}

/// Put in a Steam start's log instead of its output.
const STEAM_LEFT_OUT: &str = "# Steam's own output isn't kept here: it would grow for as long as Steam runs\n";

/// Whether `program` with `args` goes through Steam (`steam …`, Flatpak Steam, `xdg-open
/// steam://…`): it may become the Steam client.
fn starts_steam(program: &str, args: &[String]) -> bool {
    super::base::is_steam_program(program, args) || args.iter().any(|a| a.to_ascii_lowercase().starts_with("steam://"))
}

/// The log file, emptied, with a header like a game launch's: Lodestar's own handle (for
/// trimming) and one for the program, which appends, so its output lands at the end after a trim
/// (None: it can't be written; the output is dropped then).
fn open_log(path: &Path, name: &str, program: &str, args: &[String]) -> Option<(File, File)> {
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| File::create(path));
    let made = made.and_then(|mut f| {
        let line = std::iter::once(program).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        writeln!(f, "# Lodestar: opening {name}\n# {line}\n")?;
        let append = std::fs::OpenOptions::new().append(true).open(path)?;
        Ok((f, append))
    });
    made.map_err(|e| log::warn!("log file {}: {e}", path.display())).ok()
}

/// Trim every `open-*.log` in `log_dir` that grew too big, on a thread of its own. A program an
/// earlier Lodestar started may still be writing to one; it appends, so that is safe.
pub(crate) fn trim_left_logs(log_dir: PathBuf) {
    let trimming = move || trim_logs_in(&log_dir, TRIM);
    if let Err(e) = std::thread::Builder::new().name("log-trim".into()).spawn(trimming) {
        log::warn!("trimming old logs: {e}");
    }
}

fn trim_logs_in(dir: &Path, t: Trim) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let ours = name.to_str().is_some_and(|n| n.starts_with("open-") && n.ends_with(".log"));
        if ours && let Ok(f) = std::fs::OpenOptions::new().write(true).open(e.path()) {
            trim_log(&f, t);
        }
    }
}

/// Leave out what follows a log's first `t.keep` bytes once more than `t.room` does: they stay,
/// then [`LEFT_OUT`]; the program appends, so what it writes next follows that. The same each
/// time, so a log trimmed again keeps one such line.
fn trim_log(f: &File, t: Trim) {
    let end = t.keep + LEFT_OUT.len() as u64;
    if f.metadata().is_ok_and(|m| m.len() > end + t.room) && f.set_len(end).is_ok() {
        let _ = f.write_all_at(LEFT_OUT.as_bytes(), t.keep);
    }
}

/// Start `spec` on a thread that waits for it (so it never lingers as a zombie), its output in
/// `log`. A failure at once is kept for [`take_failures`] and `ctx` woken. Err: it isn't a
/// command, or the thread couldn't start.
pub(crate) fn start(spec: LaunchSpec, name: &str, log: PathBuf, ctx: egui::Context) -> std::io::Result<()> {
    start_with(spec, name, log, TRIM, move |f| {
        FAILED.lock().push(f);
        ctx.request_repaint();
    })
}

/// [`start`], its log trimmed by `trim`, a failure at once handed to `failed`.
fn start_with(
    spec: LaunchSpec,
    name: &str,
    log: PathBuf,
    trim: Trim,
    failed: impl FnOnce(String) + Send + 'static,
) -> std::io::Result<()> {
    let LaunchSpec::Command { program, args, cwd, env } = spec else {
        return Err(std::io::Error::other("there is nothing to start"));
    };
    let name = name.to_string();
    std::thread::Builder::new().name("emulator-open".into()).spawn(move || {
        use std::os::unix::process::CommandExt as _;
        let mut cmd = std::process::Command::new(&program);
        // The controllers' evdev handles would stay open for as long as the program runs.
        for (k, _) in std::env::vars_os() {
            if k.to_str().is_some_and(super::strip_env_var) {
                cmd.env_remove(&k);
            }
        }
        let steam = starts_steam(&program, &args);
        let mut files = open_log(&log, &name, &program, &args);
        if steam && let Some((_, mut f)) = files.take() {
            let _ = f.write_all(STEAM_LEFT_OUT.as_bytes());
        }
        let (out, err, own) = match files {
            Some((own, f)) => match f.try_clone() {
                Ok(f2) => (f.into(), f2.into(), Some(own)),
                Err(_) => (f.into(), Stdio::null(), Some(own)),
            },
            None => (Stdio::null(), Stdio::null(), None),
        };
        cmd.args(&args).envs(env).stdin(Stdio::null()).stdout(out).stderr(err).process_group(0);
        // SAFETY: only async-signal-safe syscalls between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                super::mark_inherited_fds_cloexec();
                Ok(())
            });
        }
        if let Some(d) = cwd.filter(|d| d.is_dir()) {
            cmd.current_dir(d);
        }
        let started = Instant::now();
        let child = scope::spawn(cmd, &Scope::new(Kind::Open, &name));
        let ended = Arc::new(AtomicBool::new(false));
        let trimming = own.filter(|_| child.is_ok()).and_then(|f| {
            let ended = ended.clone();
            let trimming = move || {
                while !ended.load(Ordering::Relaxed) {
                    std::thread::park_timeout(trim.every);
                    if !ended.load(Ordering::Relaxed) && started.elapsed() >= trim.after {
                        trim_log(&f, trim);
                    }
                }
            };
            std::thread::Builder::new().name("emulator-log".into()).spawn(trimming).ok()
        });
        let waited = child.and_then(|mut child| child.wait());
        ended.store(true, Ordering::Relaxed);
        if let Some(t) = &trimming {
            t.thread().unpark();
        }
        match waited {
            Ok(st) if !st.success() && started.elapsed() < FAIL_WINDOW => {
                let how = match st.code() {
                    Some(c) => format!("exited with code {c}"),
                    None => format!("{st}"),
                };
                let tail = log_tail(&log).map(|t| format!(": {t}")).unwrap_or_default();
                let at = tilde(&log, dirs::home_dir().as_deref());
                failed(format!("{name}: {how}{tail} (log: {at})"));
            }
            Ok(_) => {}
            Err(e) => {
                log::warn!("open {program}: {e}");
                failed(format!("Couldn't open {name}: {e}"));
            }
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_ends_well_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        let spec = LaunchSpec::Command { program: "/bin/true".into(), args: vec![], cwd: None, env: vec![] };
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        start_with(spec, "Fine", dir.path().join("open-fine.log"), TRIM, move |f| tx.send(f).unwrap()).unwrap();
        // The sender goes with the thread: disconnected without a message.
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_err());
        assert!(dir.path().join("open-fine.log").is_file());
    }

    #[test]
    fn a_program_that_fails_at_once_is_reported_with_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Steam's RetroArch");
        assert_eq!(log, dir.path().join("open-steam-s-retroarch.log"));
        let spec = LaunchSpec::Command {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "echo starting; echo 'bwrap: setting up uid map: Permission denied' >&2; exit 1".into(),
            ],
            cwd: None,
            env: vec![],
        };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "TestEmu", log.clone(), TRIM, move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("reported");
        assert!(got.contains("exited with code 1"), "{got}");
        assert!(got.contains("Your system blocks the sandbox it needs."), "{got}");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("# Lodestar: opening TestEmu"), "{text}");
        assert!(text.contains("starting"), "{text}");
    }

    /// A trim that looks often and at once, around small logs.
    const QUICK: Trim = Trim { keep: 1000, room: 1000, every: Duration::from_millis(20), after: Duration::ZERO };

    #[test]
    fn a_long_output_keeps_its_first_part_and_what_came_last() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Chatty");
        // More than the log keeps, time to trim it, then a last line and a failure, so the report
        // says when it is over.
        let script = "echo first; head -c 50000 /dev/zero | tr '\\0' x; sleep 1; echo last; exit 1";
        let spec = LaunchSpec::Command {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: None,
            env: vec![],
        };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "Chatty", log.clone(), QUICK, move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(10)).expect("reported");
        assert!(got.contains("exited with code 1: last"), "{got}");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.len() as u64 <= QUICK.keep + LEFT_OUT.len() as u64 + QUICK.room, "{} bytes", text.len());
        // After the header (which names the command, words and all).
        let output = text.split_once("\n\n").map_or("", |(_, o)| o);
        assert!(output.starts_with("first\nxxx"), "{output}");
        assert_eq!(text.matches(LEFT_OUT).count(), 1, "{text}");
        assert!(text.ends_with(&format!("{LEFT_OUT}last\n")), "{text}");
    }

    #[test]
    fn a_long_output_that_fails_at_once_is_reported_by_its_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Chatty");
        let script = format!(
            "echo first; head -c {} /dev/zero; echo 'bwrap: setting up uid map: Permission denied' >&2; exit 1",
            TRIM.keep + TRIM.room + 1_000_000
        );
        let spec =
            LaunchSpec::Command { program: "/bin/sh".into(), args: vec!["-c".into(), script], cwd: None, env: vec![] };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "Chatty", log, TRIM, move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(10)).expect("reported");
        assert!(got.contains("Your system blocks the sandbox it needs."), "{got}");
    }

    #[test]
    fn a_log_is_not_trimmed_while_a_failure_could_be_reported() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Chatty");
        // The failure line past the part a trim keeps, more than the room after it.
        let script = "head -c 300 /dev/zero | tr '\\0' x; echo; \
                      echo 'bwrap: setting up uid map: Permission denied' >&2; \
                      head -c 2000 /dev/zero | tr '\\0' y; echo; sleep 0.3; exit 1";
        let spec = LaunchSpec::Command {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: None,
            env: vec![],
        };
        let trim = Trim { keep: 100, after: TRIM.after, ..QUICK };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "Chatty", log, trim, move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(10)).expect("reported");
        assert!(got.contains("Your system blocks the sandbox it needs."), "{got}");
    }

    #[test]
    fn a_trimmed_log_keeps_its_first_part_and_one_left_out_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("open-x.log");
        let (own, mut program) = open_log(&path, "X", "/bin/x", &[]).unwrap();
        let header = std::fs::metadata(&path).unwrap().len();
        let t = Trim { keep: header + 10, room: 5, ..QUICK };
        program.write_all(b"0123456789abcd").unwrap();
        // Not more than the room after the first part and the line: left as it is.
        trim_log(&own, t);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("\n\n0123456789abcd"));
        program.write_all(&[b'z'; 200]).unwrap();
        trim_log(&own, t);
        program.write_all(b"new").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with(&format!("\n\n0123456789{LEFT_OUT}new")), "{text}");
        program.write_all(&[b'z'; 200]).unwrap();
        trim_log(&own, t);
        program.write_all(b"newer").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with(&format!("\n\n0123456789{LEFT_OUT}newer")), "{text}");
    }

    /// `/bin/sh` under the name `steam`, in `dir`.
    fn fake_steam(dir: &Path) -> String {
        let steam = dir.join("steam");
        std::os::unix::fs::symlink("/bin/sh", &steam).unwrap();
        steam.display().to_string()
    }

    #[test]
    fn steam_s_own_output_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Steam");
        let script = "echo client output; echo more >&2; exit 0";
        let args = vec!["-c".to_string(), script.into(), "steam://rungameid/1118310".into()];
        let spec = LaunchSpec::Command { program: fake_steam(dir.path()), args, cwd: None, env: vec![] };
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        start_with(spec, "Steam", log.clone(), QUICK, move |f| tx.send(f).unwrap()).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err(), "not reported");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("# Lodestar: opening Steam"), "{text}");
        assert!(text.ends_with(STEAM_LEFT_OUT), "{text}");
        // Only the header (which names the command, words and all) and that line.
        assert!(text.lines().all(|l| l.is_empty() || l.starts_with("# ")), "{text}");
    }

    #[test]
    fn a_steam_start_that_fails_at_once_is_still_reported() {
        let dir = tempfile::tempdir().unwrap();
        let args = vec!["-c".to_string(), "echo nope >&2; exit 3".into()];
        let spec = LaunchSpec::Command { program: fake_steam(dir.path()), args, cwd: None, env: vec![] };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "Steam", log_path(dir.path(), "Steam"), QUICK, move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("reported");
        assert!(got.starts_with("Steam: exited with code 3 (log: "), "{got}");
    }

    #[test]
    fn steam_starts_are_told_apart() {
        let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(starts_steam("steam", &s(&["steam://rungameid/1118310"])));
        assert!(starts_steam("/usr/bin/steam", &s(&["-applaunch", "1118310"])));
        assert!(starts_steam("flatpak", &s(&["run", "com.valvesoftware.Steam", "steam://rungameid/1"])));
        assert!(starts_steam("xdg-open", &s(&["steam://rungameid/1118310"])));
        assert!(!starts_steam("flatpak", &s(&["run", "org.libretro.RetroArch", "--menu"])));
        assert!(!starts_steam("/opt/retroarch/retroarch", &s(&["--menu"])));
    }

    #[test]
    fn oversized_logs_left_by_an_earlier_lodestar_are_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let t = Trim { keep: 100, room: 50, ..QUICK };
        let write = |name: &str, len: usize| std::fs::write(dir.path().join(name), vec![b'x'; len]).unwrap();
        write("open-steam.log", 5000);
        write("open-retroarch.log", 120);
        write("game-1.log", 5000);
        trim_logs_in(dir.path(), t);
        let text = std::fs::read_to_string(dir.path().join("open-steam.log")).unwrap();
        assert_eq!(text, format!("{}{LEFT_OUT}", "x".repeat(100)));
        let len = |name: &str| std::fs::metadata(dir.path().join(name)).unwrap().len();
        assert_eq!(len("open-retroarch.log"), 120, "small enough already");
        assert_eq!(len("game-1.log"), 5000, "not one of these logs");
        // A folder that isn't there yet is no trouble.
        trim_logs_in(&dir.path().join("missing"), t);
    }

    /// Run by [`a_detached_program_outlives_lodestar`] as Lodestar: starts a program that writes
    /// after this process is gone. Does nothing as an ordinary test.
    #[test]
    fn outlive_helper() {
        let Ok(dir) = std::env::var("LODESTAR_TEST_OUTLIVE_DIR") else { return };
        let dir = PathBuf::from(dir);
        let script = format!("echo before; sleep 1; echo after; touch '{}/alive'", dir.display());
        let spec =
            LaunchSpec::Command { program: "/bin/sh".into(), args: vec!["-c".into(), script], cwd: None, env: vec![] };
        start_with(spec, "Outlive", dir.join("open-outlive.log"), TRIM, |_| {}).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        std::process::exit(0);
    }

    #[test]
    fn a_detached_program_outlives_lodestar() {
        let dir = tempfile::tempdir().unwrap();
        let st = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "launch::detached::tests::outlive_helper", "--test-threads=1"])
            .env("LODESTAR_TEST_OUTLIVE_DIR", dir.path())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success());
        let alive = dir.path().join("alive");
        let until = Instant::now() + Duration::from_secs(6);
        while !alive.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        let log = std::fs::read_to_string(dir.path().join("open-outlive.log")).unwrap_or_default();
        assert!(alive.exists(), "the program died after Lodestar quit; log:\n{log}");
        assert!(log.ends_with("\n\nbefore\nafter\n"), "{log}");
    }
}
