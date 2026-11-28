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
