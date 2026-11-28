//! Programs started on their own from Lodestar, not as a game: an emulator opened by itself, a
//! firmware installer. Detached (own process group), no playtime, nothing tracked; started like a
//! game launch otherwise (none of Lodestar's own variables, none of its descriptors).
//!
//! Their output goes to `<log dir>/open-<name>.log`, its first [`LOG_CAP`] bytes. One that fails
//! at once (exits non-zero within the same window as a failed Play) is reported, with what its
//! log says, by [`take_failures`] (polled by the app, which shows it).

use super::track::{FAIL_WINDOW, log_tail, tilde};
use crate::model::LaunchSpec;
use parking_lot::Mutex;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

/// Failures not shown yet.
static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// How much of a program's output its log keeps: "Start it from Steam" while Steam isn't running
/// starts the Steam client, which would log its whole session into it.
const LOG_CAP: u64 = 4 * 1024 * 1024;

/// What failed since the last call ("RetroArch: exited with code 1: … (log: …)").
pub(crate) fn take_failures() -> Vec<String> {
    std::mem::take(&mut *FAILED.lock())
}

/// Where `name`'s output goes.
pub(crate) fn log_path(log_dir: &Path, name: &str) -> PathBuf {
    log_dir.join(format!("open-{}.log", super::spawn::slug(name)))
}

/// The log file, with a header like a game launch's (None: it can't be written; the output is
/// dropped then).
fn open_log(path: &Path, name: &str, program: &str, args: &[String]) -> Option<std::fs::File> {
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::File::create(path));
    match made {
        Ok(mut f) => {
            let line = std::iter::once(program).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
            let _ = writeln!(f, "# Lodestar: opening {name}\n# {line}\n");
            Some(f)
        }
        Err(e) => {
            log::warn!("log file {}: {e}", path.display());
            None
        }
    }
}

/// Copy `from` (a program's output) into `to` until it ends: the first `cap` bytes, then a line
/// saying the rest was left out. The rest is still read, so the program never waits on a full
/// pipe.
fn keep_output(mut from: impl Read, mut to: impl Write, cap: u64) {
    let mut buf = [0u8; 16 * 1024];
    let (mut kept, mut cut) = (0u64, false);
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let take = n.min(usize::try_from(cap - kept).unwrap_or(usize::MAX));
        if take > 0 && to.write_all(&buf[..take]).is_ok() {
            kept += take as u64;
        }
        if take < n && !cut {
            cut = true;
            let _ = writeln!(to, "\n# Lodestar: the rest of the output is left out (the log would grow too big)");
        }
    }
}

/// Start `spec` on a thread that waits for it (so it never lingers as a zombie), its output in
/// `log`. A failure at once is kept for [`take_failures`] and `ctx` woken. Err: it isn't a
/// command, or the thread couldn't start.
pub(crate) fn start(spec: LaunchSpec, name: &str, log: PathBuf, ctx: egui::Context) -> std::io::Result<()> {
    start_with(spec, name, log, move |f| {
        FAILED.lock().push(f);
        ctx.request_repaint();
    })
}

/// [`start`], a failure at once handed to `failed`.
fn start_with(
    spec: LaunchSpec,
    name: &str,
    log: PathBuf,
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
        // Its output comes through a pipe, so the log can stop growing.
        let piped = open_log(&log, &name, &program, &args)
            .and_then(|f| std::io::pipe().ok().map(|(r, w)| (f, r, w)))
            .and_then(|(f, r, w)| w.try_clone().ok().map(|w2| (f, r, w, w2)));
        let (out, err, copy) = match piped {
            Some((f, r, w, w2)) => (w.into(), w2.into(), Some((r, f))),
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
        let child = cmd.spawn();
        // Its copies of the pipe's writing end: the copy ends when the program's do.
        drop(cmd);
        let copied = copy.and_then(|(from, to)| {
            let (tx, rx) = std::sync::mpsc::channel();
            let copying = move || {
                keep_output(from, to, LOG_CAP);
                let _ = tx.send(());
            };
            std::thread::Builder::new().name("emulator-log".into()).spawn(copying).ok().map(|_| rx)
        });
        match child.and_then(|mut child| child.wait()) {
            Ok(st) if !st.success() && started.elapsed() < FAIL_WINDOW => {
                // The rest of its output first; not for long, as something it started may keep
                // the pipe open.
                if let Some(rx) = &copied {
                    let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
                }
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
        start_with(spec, "Fine", dir.path().join("open-fine.log"), move |f| tx.send(f).unwrap()).unwrap();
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
        start_with(spec, "TestEmu", log.clone(), move |f| tx.send(f).unwrap()).unwrap();
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("reported");
        assert!(got.contains("exited with code 1"), "{got}");
        assert!(got.contains("Your system blocks the sandbox it needs."), "{got}");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("# Lodestar: opening TestEmu"), "{text}");
        assert!(text.contains("starting"), "{text}");
    }

    #[test]
    fn a_log_keeps_the_first_part_of_a_long_output() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_path(dir.path(), "Chatty");
        // More than the log keeps, then a failure, so the report says when it is written.
        let script = format!("echo first; head -c {} /dev/zero; echo last; exit 1", LOG_CAP + 1_000_000);
        let spec =
            LaunchSpec::Command { program: "/bin/sh".into(), args: vec!["-c".into(), script], cwd: None, env: vec![] };
        let (tx, rx) = std::sync::mpsc::channel();
        start_with(spec, "Chatty", log.clone(), move |f| tx.send(f).unwrap()).unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10)).expect("reported");
        let text = std::fs::read(&log).unwrap();
        assert!(text.len() as u64 <= LOG_CAP + 1000, "{} bytes", text.len());
        let text = String::from_utf8_lossy(&text);
        // After the header (which names the command, words and all).
        let output = text.split_once("\n\n").map_or("", |(_, o)| o);
        assert!(output.starts_with("first\n"));
        assert!(!output.contains("last"));
        assert!(output.ends_with("# Lodestar: the rest of the output is left out (the log would grow too big)\n"));
    }

    #[test]
    fn output_that_fits_is_kept_whole() {
        let mut to = Vec::new();
        keep_output(&b"0123456789"[..], &mut to, 10);
        assert_eq!(to, b"0123456789");
        let mut to = Vec::new();
        keep_output(&b"0123456789ab"[..], &mut to, 10);
        assert_eq!(
            String::from_utf8(to).unwrap(),
            "0123456789\n# Lodestar: the rest of the output is left out (the log would grow too big)\n"
        );
    }
}
