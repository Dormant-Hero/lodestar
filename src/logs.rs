//! Lodestar's own log: stderr exactly as before (`RUST_LOG`, env_logger), and for the window a
//! file as well, `~/.cache/lodestar/logs/lodestar.log`, so a user who has a problem can send it
//! (Settings → General → Troubleshooting → Save logs…, [`report`]).
//!
//! - The file keeps the last [`KEEP`] starts (`lodestar.log`, `lodestar.1.log`, …); a run whose
//!   file passes [`ROTATE_AT`] moves on to a new one the same way.
//! - Normal level in the file: Lodestar's info and everyone's warnings (what stderr shows by
//!   default). Detailed logging (Settings, off by default, off by itself after
//!   [`DETAILED_DAYS`] days) adds Lodestar's debug lines, at once.
//! - A panic is written to the file too (its message and place), then Rust's own report.
//! - Command-line runs (`--list`, `--scan` …) and screenshot runs never write the file
//!   ([`start_file`] is only called for the window). Lines logged before it starts are kept and
//!   written first.

pub mod mask;
pub mod report;

use log::{Level, LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering};

/// The file's name in the logs folder.
pub const FILE: &str = "lodestar.log";
/// Starts kept: this one and two before.
pub const KEEP: usize = 3;
/// A file this big moves on to a new one.
const ROTATE_AT: u64 = 5 * 1024 * 1024;
/// Lines kept from before the file starts (a command-line run never starts it).
const EARLY_LINES: usize = 500;
/// Detailed logging switches itself off after this many days.
pub const DETAILED_DAYS: i64 = 7;

struct FileState {
    /// The open file and its size, once [`start_file`] ran.
    file: Option<(File, u64)>,
    dir: Option<PathBuf>,
    /// Lines from before the file started.
    early: Vec<String>,
    /// Seconds east of UTC for the file's times (taken once, at start).
    offset: i64,
}

struct Logger {
    stderr: env_logger::Logger,
    state: Mutex<FileState>,
    /// Unix seconds detailed logging lasts until (0: off).
    detailed_until: AtomicI64,
}

static LOGGER: OnceLock<&'static Logger> = OnceLock::new();

/// Set up logging: call once, first thing in `main` (in place of env_logger's own init).
pub fn init() {
    let stderr = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("lodestar=info,warn"))
        .format_timestamp_millis()
        .build();
    let me: &'static Logger = Box::leak(Box::new(Logger {
        stderr,
        state: Mutex::new(FileState { file: None, dir: None, early: Vec::new(), offset: utc_offset() }),
        detailed_until: AtomicI64::new(0),
    }));
    if log::set_logger(me).is_ok() {
        let _ = LOGGER.set(me);
        update_max_level();
    }
}

fn logger() -> Option<&'static Logger> {
    LOGGER.get().copied()
}

/// The level the file takes for `target` (`detailed`: Lodestar's debug lines too).
fn file_level(target: &str, detailed: bool) -> LevelFilter {
    let ours = target == "lodestar" || target.starts_with("lodestar::");
    match (ours, detailed) {
        (true, true) => LevelFilter::Debug,
        (true, false) => LevelFilter::Info,
        (false, _) => LevelFilter::Warn,
    }
}

impl Logger {
    fn detailed(&self) -> bool {
        let until = self.detailed_until.load(Ordering::Relaxed);
        until > 0 && now() < until
    }

    fn file_wants(&self, m: &Metadata) -> bool {
        m.level() <= file_level(m.target(), self.detailed())
    }
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        self.stderr.enabled(m) || self.file_wants(m)
    }

    fn log(&self, record: &Record) {
        if self.stderr.matches(record) {
            self.stderr.log(record);
        }
        if self.file_wants(record.metadata()) {
            let mut st = self.state.lock();
            let line =
                format_line(now_millis(), st.offset, record.level(), record.target(), &record.args().to_string());
            st.write(&line);
        }
    }

    fn flush(&self) {
        self.stderr.flush();
    }
}

impl FileState {
    fn write(&mut self, line: &str) {
        let Some((file, size)) = &mut self.file else {
            if self.early.len() < EARLY_LINES {
                self.early.push(line.to_string());
            }
            return;
        };
        if file.write_all(line.as_bytes()).is_ok() {
            *size += line.len() as u64;
        }
        if *size > ROTATE_AT
            && let Some(dir) = self.dir.clone()
        {
            self.file = open_rotated(&dir);
        }
    }
}

/// Rotate the files in `dir` (the oldest goes) and open a new `lodestar.log`.
fn open_rotated(dir: &Path) -> Option<(File, u64)> {
    rotate(dir);
    let path = dir.join(FILE);
    use std::os::unix::fs::OpenOptionsExt;
    // Only the user may read it: it names their folders and games.
    match std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path) {
        Ok(f) => Some((f, 0)),
        Err(e) => {
            eprintln!("lodestar: can't write the log file {}: {e}", path.display());
            None
        }
    }
}

/// `lodestar.log` → `lodestar.1.log` → … ; the one past [`KEEP`] is removed.
fn rotate(dir: &Path) {
    let name = |i: usize| if i == 0 { dir.join(FILE) } else { dir.join(format!("lodestar.{i}.log")) };
    let _ = std::fs::remove_file(name(KEEP - 1));
    for i in (0..KEEP - 1).rev() {
        let _ = std::fs::rename(name(i), name(i + 1));
    }
}

/// The log files in `dir`, oldest first (those that exist).
pub fn files(dir: &Path) -> Vec<PathBuf> {
    (0..KEEP)
        .rev()
        .map(|i| if i == 0 { dir.join(FILE) } else { dir.join(format!("lodestar.{i}.log")) })
        .filter(|p| p.is_file())
        .collect()
}

/// Start writing the file in `dir` (the window's runs only, once another Lodestar has been
/// ruled out, so a second start never moves the running one's file).
pub fn start_file(dir: &Path) {
    let Some(l) = logger() else { return };
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("lodestar: can't make the log folder {}: {e}", dir.display());
        return;
    }
    let mut st = l.state.lock();
    if st.file.is_some() {
        return;
    }
    st.file = open_rotated(dir);
    st.dir = Some(dir.to_path_buf());
    let head = format!(
        "# Lodestar {} log, started {} (UTC{})\n",
        env!("CARGO_PKG_VERSION"),
        stamp(now_millis(), st.offset),
        offset_words(st.offset)
    );
    st.write(&head);
    for line in std::mem::take(&mut st.early) {
        st.write(&line);
    }
    drop(st);
    install_panic_hook();
}

/// Detailed logging until `until` (unix seconds; None: off). Takes effect at once.
pub fn set_detailed(until: Option<i64>) {
    let Some(l) = logger() else { return };
    let was = l.detailed();
    l.detailed_until.store(until.unwrap_or(0), Ordering::Relaxed);
    update_max_level();
    let on = l.detailed();
    if on != was {
        log::info!("detailed logging {}", if on { "on" } else { "off" });
    }
}

fn update_max_level() {
    let Some(l) = logger() else { return };
    let file = if l.detailed() { LevelFilter::Debug } else { LevelFilter::Info };
    log::set_max_level(l.stderr.filter().max(file));
}

/// A panic goes into the file (message, thread, place), then to Rust's own report on stderr.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(l) = logger() {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("unnamed");
            let msg = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "(no message)".into());
            let place = info.location().map(|p| format!("{}:{}", p.file(), p.line())).unwrap_or_default();
            // try_lock: a panic while the file is being written must not wait for itself.
            if let Some(mut st) = l.state.try_lock() {
                let text = format!("PANIC in thread '{name}' at {place}: {msg}");
                let line = format_line(now_millis(), st.offset, Level::Error, "lodestar::panic", &text);
                st.write(&line);
            }
        }
        previous(info);
    }));
}

// ------------------------------------------------------------------------------- formatting

/// One line of the file: "2026-12-17 15:30:00.123 INFO  lodestar::scan: text".
fn format_line(millis: i64, offset: i64, level: Level, target: &str, text: &str) -> String {
    format!("{} {level:<5} {target}: {text}\n", stamp(millis, offset))
}

/// "2026-12-17 15:30:00.123" in local time (`offset` seconds east of UTC).
pub fn stamp(millis: i64, offset: i64) -> String {
    let local = millis + offset * 1000;
    let secs = local.div_euclid(1000);
    let (y, m, d) = crate::model::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{:03}", t / 3600, t / 60 % 60, t % 60, local.rem_euclid(1000))
}

fn offset_words(offset: i64) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let o = offset.abs();
    format!("{sign}{:02}:{:02}", o / 3600, o / 60 % 60)
}

/// Seconds east of UTC now (0 when the C library can't say).
pub fn utc_offset() -> i64 {
    let t = now() as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`, which lives for the call.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() { 0 } else { tm.tm_gmtoff }
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests;
