//! Small helpers shared by the test modules (compiled for `cargo test` only).

mod guard;

pub(crate) use guard::only_temporary;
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

/// `body` as a theme file of the current format: `[theme]` with the format marker, then
/// `body`, whose first lines may go on with more `[theme]` keys.
pub(crate) fn current_theme(body: &str) -> String {
    format!("[theme]\nformat = {}\n{body}", crate::theme::model::FORMAT)
}

/// Write `bytes` at `p`, creating its parent folders.
pub(crate) fn write_file(p: &Path, bytes: impl AsRef<[u8]>) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// The folder `p`, made: a backup folder the player chose is there.
pub(crate) fn made(p: impl AsRef<Path>) -> std::path::PathBuf {
    std::fs::create_dir_all(&p).unwrap();
    p.as_ref().to_path_buf()
}

/// Make the file at `p` executable (0o755), and ready to be started.
///
/// A program that another test starts while `p` is written holds a copy of the open file for a moment, and until
/// that is gone Linux doesn't start `p` ("Text file busy"). So wait for it: a read lease is only given on a file that
/// nothing has open for writing.
pub(crate) fn chmod_exe(p: &Path) {
    use std::os::fd::AsRawFd;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let f = std::fs::File::open(p).unwrap();
    let start = std::time::Instant::now();
    // SAFETY: `f` is open for the whole call; closing it gives the lease back.
    while unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETLEASE, libc::F_RDLCK) } != 0
        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock
        && start.elapsed() < std::time::Duration::from_secs(10)
    {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// A program just written starts also when something else still has it open for writing for a moment.
#[test]
fn a_program_just_written_can_be_started() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("sleep");
    std::fs::copy("/bin/sleep", &exe).unwrap();
    let held = std::fs::OpenOptions::new().append(true).open(&exe).unwrap();
    let busy = std::process::Command::new(&exe).arg("0").status().unwrap_err();
    assert_eq!(busy.kind(), std::io::ErrorKind::ExecutableFileBusy);
    let held = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(held);
    });
    chmod_exe(&exe);
    assert!(std::process::Command::new(&exe).arg("0").status().unwrap().success());
    held.join().unwrap();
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

/// Every allocation of the test build goes through `Counting`, which counts the ones made on a
/// thread inside `allocations`: the tests that a piece of work makes no more than it needs to.
struct Counting;

thread_local! {
    static COUNTED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn count_one() {
    // A thread being torn down has no counter left; it isn't inside `allocations` either.
    let _ = COUNTED.try_with(|c| {
        if let Some(n) = c.get() {
            c.set(Some(n + 1));
        }
    });
}

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        count_one();
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        count_one();
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, p: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        count_one();
        unsafe { std::alloc::System.realloc(p, layout, new_size) }
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// What `f` returns, and how many times it allocated or grew an allocation on this thread.
pub(crate) fn allocations<R>(f: impl FnOnce() -> R) -> (R, usize) {
    COUNTED.with(|c| c.set(Some(0)));
    let out = f();
    (out, COUNTED.with(|c| c.replace(None)).unwrap_or(0))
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

/// A `dbus-daemon` of the test's own (never the user's session bus): nothing on it is
/// auto-started, and it stops when this is dropped. None when there is no `dbus-daemon`.
pub(crate) struct PrivateBus {
    pub address: String,
    daemon: std::process::Child,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    pub(crate) fn start() -> Option<PrivateBus> {
        PrivateBus::start_listing(None)
    }

    /// A bus that lists `name` as one it can start, with a program that fails to start (a
    /// service file left from a program that is gone, say). Nothing on it is ever started.
    pub(crate) fn listing_broken(name: &str) -> Option<PrivateBus> {
        PrivateBus::start_listing(Some(name))
    }

    fn start_listing(broken: Option<&str>) -> Option<PrivateBus> {
        use std::io::BufRead;
        let daemon = crate::launch::find_in_path("dbus-daemon")?;
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("bus");
        // No service dirs, but for the one listed that can't start: nothing on this bus is ever
        // auto-started.
        let services = match broken {
            Some(name) => {
                let at = dir.path().join("services");
                std::fs::create_dir(&at).unwrap();
                let missing = dir.path().join("no-such-program");
                std::fs::write(
                    at.join(format!("{name}.service")),
                    format!("[D-BUS Service]\nName={name}\nExec={}\n", missing.display()),
                )
                .unwrap();
                format!("<servicedir>{}</servicedir>", at.display())
            }
            None => String::new(),
        };
        let conf = dir.path().join("bus.conf");
        std::fs::write(
            &conf,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\"\n \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
                 <busconfig><type>session</type><listen>unix:path={}</listen>{services}\
                 <auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n",
                sock.display()
            ),
        )
        .unwrap();
        let mut daemon = std::process::Command::new(daemon)
            .arg(format!("--config-file={}", conf.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        std::io::BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = address.trim().to_string();
        assert!(address.starts_with("unix:"), "{address:?}");
        Some(PrivateBus { address, daemon, _dir: dir })
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
