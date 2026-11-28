//! Programs started on their own from Lodestar, not as a game: an emulator opened by itself, a
//! firmware installer. Detached (own process group), no playtime, nothing tracked; started like a
//! game launch otherwise (none of Lodestar's own variables, none of its descriptors).

use crate::model::LaunchSpec;

/// Start `spec` on a thread that waits for it (so it never lingers as a zombie). Err: it isn't
/// a command, or the thread couldn't start.
pub(crate) fn start(spec: LaunchSpec) -> std::io::Result<()> {
    let LaunchSpec::Command { program, args, cwd, env } = spec else {
        return Err(std::io::Error::other("there is nothing to start"));
    };
    std::thread::Builder::new().name("emulator-open".into()).spawn(move || {
        use std::os::unix::process::CommandExt as _;
        let mut cmd = std::process::Command::new(&program);
        // The controllers' evdev handles would stay open for as long as the program runs.
        for (k, _) in std::env::vars_os() {
            if k.to_str().is_some_and(super::strip_env_var) {
                cmd.env_remove(&k);
            }
        }
        cmd.args(&args)
            .envs(env)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0);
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
        match cmd.spawn() {
            Ok(mut child) => {
                let _ = child.wait();
            }
            Err(e) => log::warn!("open {program}: {e}"),
        }
    })?;
    Ok(())
}
