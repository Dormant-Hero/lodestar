//! Small helpers shared by the test modules (compiled for `cargo test` only).

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// `["a", "b"]` as owned strings.
pub(crate) fn sv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// `[("K", "v")]` as owned pairs.
pub(crate) fn ev(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// Write `bytes` at `p`, creating its parent folders.
pub(crate) fn write_file(p: &Path, bytes: impl AsRef<[u8]>) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// Make the file at `p` executable (0o755).
pub(crate) fn chmod_exe(p: &Path) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Write `body` at `p` (parent folders included) and make it executable (0o755).
pub(crate) fn write_exe(p: &Path, body: impl AsRef<[u8]>) {
    write_file(p, body);
    chmod_exe(p);
}

/// Run `f` on its own thread; it must finish within `secs` seconds (work that blocks or never
/// ends fails the test instead of hanging the suite).
pub(crate) fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(std::time::Duration::from_secs(secs)).expect("the work finished in time")
}

/// Set in a process [`run_alone`] started.
const ALONE_VAR: &str = "LODESTAR_TEST_ALONE";

/// Run the test `name` (its full path, "launch::detached::tests::…") by itself in a new process
/// of this test binary, so no other test changes the process-wide state it uses (the published
/// registry, the detection cache). Err: its output, when it failed. In that process
/// [`alone`] is true.
pub(crate) fn run_alone(name: &str) -> Result<(), String> {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--test-threads=1", "--nocapture"])
        .env(ALONE_VAR, name)
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // A name that matches no test runs nothing and passes.
    match out.status.success() && text.contains("1 passed") {
        true => Ok(()),
        false => Err(text),
    }
}

/// Whether this process is one [`run_alone`] started for the test `name`.
pub(crate) fn alone(name: &str) -> bool {
    std::env::var(ALONE_VAR).is_ok_and(|v| v == name)
}
