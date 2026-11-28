//! Programs started on their own from Lodestar, not as a game: an emulator opened by itself, a
//! firmware installer. Detached (own process group), no playtime, nothing tracked; started like a
//! game launch otherwise (none of Lodestar's own variables, none of its descriptors).
//!
//! Their output goes to `<log dir>/open-<name>.log`. One that fails at once (exits non-zero
//! within the same window as a failed Play) is reported, with what its log says, by
//! [`take_failures`] (polled by the app, which shows it).

use super::track::{FAIL_WINDOW, log_tail, tilde};
use crate::model::LaunchSpec;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Failures not shown yet.
static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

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
    use std::io::Write;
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
        let (out, err) = match open_log(&log, &name, &program, &args) {
            Some(f) => match f.try_clone() {
                Ok(f2) => (f.into(), f2.into()),
                Err(_) => (f.into(), std::process::Stdio::null()),
            },
            None => (std::process::Stdio::null(), std::process::Stdio::null()),
        };
        cmd.args(&args).envs(env).stdin(std::process::Stdio::null()).stdout(out).stderr(err).process_group(0);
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
        match cmd.spawn().and_then(|mut child| child.wait()) {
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
        assert!(got.contains("Your system blocks the sandbox Steam's runtime needs"), "{got}");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("# Lodestar: opening TestEmu"), "{text}");
        assert!(text.contains("starting"), "{text}");
    }
}
