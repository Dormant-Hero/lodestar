//! Starting Lodestar when the user logs in: an XDG autostart entry,
//! `$XDG_CONFIG_HOME/autostart/lodestar.desktop` (`~/.config/autostart`), which KDE, GNOME and
//! the other desktops start at login.
//!
//! * The file is the setting: [`read`] says what it does now, so an entry removed by hand or
//!   turned off in the desktop's own settings (`Hidden=true`, `X-GNOME-Autostart-enabled=false`)
//!   reads as off. Nothing about it is kept in config.toml.
//! * Lodestar's entry carries `X-Lodestar-Autostart=true`. A `lodestar.desktop` without it was
//!   made by someone else: [`turn_on`] replaces it only when asked to ([`State::Foreign`]).
//! * `Exec` starts the AppImage file when Lodestar runs from one (the updater replaces that file
//!   in place, so the path stays valid), else this program ([`program`]); [`refresh`] points the
//!   entry at the Lodestar that runs now when it was started from somewhere else.
//! * With `LODESTAR_HOME` (tests, screenshot runs) the folder is `$LODESTAR_HOME/autostart`, so
//!   a test never changes what starts when the user logs in; Settings says so under the switch.
//!
//! CONTRACT: `dir()`, `in_test_home()`, `program()`; `read(dir) -> State`; `turn_on(dir, program, OpenIn,
//! replace)`, `turn_off(dir)`; `refresh(dir, program) -> Result<bool, Error>`. The folder is a
//! parameter everywhere but `dir()`, so tests use temporary folders.

use crate::scan::desktop::{DesktopEntry, desktop_string, exec_value, parse_exec};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The entry's file name in the autostart folder.
pub const FILE: &str = "lodestar.desktop";
/// The key that marks an entry as Lodestar's own.
const MARKER: &str = "X-Lodestar-Autostart";

/// How Lodestar opens when it starts at login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenIn {
    Desktop,
    Controller,
    /// Hidden in the system tray (`--tray`).
    Tray,
}

impl OpenIn {
    pub const ALL: [OpenIn; 3] = [OpenIn::Desktop, OpenIn::Controller, OpenIn::Tray];

    pub fn label(self) -> &'static str {
        match self {
            OpenIn::Desktop => "Desktop mode",
            OpenIn::Controller => "Controller mode",
            OpenIn::Tray => "Hidden in the tray",
        }
    }

    /// The ways to open offered in Settings: hidden in the tray only where there is a tray
    /// (`tray`), or when it is the one `chosen` already.
    pub fn choices(tray: bool, chosen: OpenIn) -> Vec<OpenIn> {
        OpenIn::ALL.into_iter().filter(|&o| o != OpenIn::Tray || tray || chosen == OpenIn::Tray).collect()
    }

    /// The command-line option that opens Lodestar this way.
    fn arg(self) -> &'static str {
        match self {
            OpenIn::Desktop => "--desktop",
            OpenIn::Controller => "--controller",
            OpenIn::Tray => "--tray",
        }
    }

    /// From the options an entry starts Lodestar with (desktop mode when it names neither).
    fn from_args(args: &[String]) -> OpenIn {
        if args.iter().any(|a| a == "--tray") {
            OpenIn::Tray
        } else if args.iter().any(|a| a == "--controller") {
            OpenIn::Controller
        } else {
            OpenIn::Desktop
        }
    }
}

/// What the autostart folder says about Lodestar now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// No entry, or Lodestar's entry turned off.
    Off,
    On(OpenIn),
    /// A `lodestar.desktop` that Lodestar didn't write.
    Foreign,
}

/// Why the entry couldn't be changed.
#[derive(Debug)]
pub enum Error {
    /// Someone else's `lodestar.desktop` is in the way (and wasn't to be replaced).
    Foreign,
    /// Lodestar's path can't be written into a desktop entry (not valid UTF-8).
    Path,
    /// Writing or removing the file in this folder failed.
    Io(PathBuf, std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Foreign => write!(f, "there is already a login entry called {FILE} that Lodestar didn't make"),
            Error::Path => write!(f, "the folder Lodestar is in has a name a login entry can't hold"),
            Error::Io(dir, e) => match e.kind() {
                ErrorKind::PermissionDenied => write!(f, "no permission to write to {}", dir.display()),
                ErrorKind::ReadOnlyFilesystem => write!(f, "{} is read-only", dir.display()),
                k => write!(f, "writing to {} failed ({k})", dir.display()),
            },
        }
    }
}

/// The autostart folder: `$LODESTAR_HOME/autostart` for tests ([`in_test_home`]), else the
/// user's (`$XDG_CONFIG_HOME/autostart`, `~/.config/autostart`).
pub fn dir() -> PathBuf {
    if let Some(root) = std::env::var_os("LODESTAR_HOME") {
        return PathBuf::from(root).join("autostart");
    }
    let home = dirs::home_dir().unwrap_or_default();
    dirs::config_dir().unwrap_or_else(|| home.join(".config")).join("autostart")
}

/// `LODESTAR_HOME` is set: the entry goes into the test home, where no desktop looks.
pub fn in_test_home() -> bool {
    std::env::var_os("LODESTAR_HOME").is_some()
}

/// The program the entry starts: the AppImage file when Lodestar runs from one, else this binary.
pub fn program() -> Option<PathBuf> {
    let install = crate::update::Install::from_env();
    program_from(install.appimage(), std::env::current_exe().ok())
}

fn program_from(appimage: Option<&Path>, exe: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(file) = appimage {
        return Some(file.to_path_buf());
    }
    // A binary rebuilt while it runs: Linux names the old one "<path> (deleted)".
    let exe = exe?;
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(path) => Some(PathBuf::from(path)),
        None => Some(exe),
    }
}

/// A `lodestar.desktop` as read.
enum Entry {
    Missing,
    Foreign,
    /// Lodestar's: whether the desktop starts it, and its `Exec` split into arguments.
    Ours {
        enabled: bool,
        argv: Vec<String>,
    },
}

fn read_entry(dir: &Path) -> Entry {
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Entry::Missing,
        Err(_) => return Entry::Foreign,
    };
    let Some(e) = DesktopEntry::parse(&text).filter(|e| e.bool(MARKER)) else {
        return Entry::Foreign;
    };
    let gnome_off = e.get("X-GNOME-Autostart-enabled").is_some_and(|v| v.eq_ignore_ascii_case("false"));
    Entry::Ours { enabled: !e.bool("Hidden") && !gnome_off, argv: parse_exec(e.get("Exec").unwrap_or("")) }
}

/// What the autostart folder `dir` says about Lodestar now.
pub fn read(dir: &Path) -> State {
    match read_entry(dir) {
        Entry::Missing | Entry::Ours { enabled: false, .. } => State::Off,
        Entry::Foreign => State::Foreign,
        Entry::Ours { enabled: true, argv } => State::On(OpenIn::from_args(argv.get(1..).unwrap_or_default())),
    }
}

/// The entry's text: start `program` opened as `open_in`.
fn entry(program: &str, open_in: OpenIn) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Lodestar\nComment={}\nExec={}\nIcon=lodestar\n\
         Terminal=false\nX-GNOME-Autostart-enabled=true\n{MARKER}=true\n",
        desktop_string("Game library, started when you log in"),
        exec_value(&[program, open_in.arg()]),
    )
}

fn write(dir: &Path, program: &Path, open_in: OpenIn) -> Result<(), Error> {
    let program = program.to_str().ok_or(Error::Path)?;
    crate::fsutil::write_atomic(&dir.join(FILE), entry(program, open_in).as_bytes())
        .map_err(|e| Error::Io(dir.to_path_buf(), e))
}

/// Start `program` at login, opened as `open_in`. Someone else's `lodestar.desktop` is kept
/// ([`Error::Foreign`]) unless `replace` is set.
pub fn turn_on(dir: &Path, program: &Path, open_in: OpenIn, replace: bool) -> Result<(), Error> {
    if !replace && matches!(read_entry(dir), Entry::Foreign) {
        return Err(Error::Foreign);
    }
    write(dir, program, open_in)
}

/// Don't start Lodestar at login: its entry is removed. Someone else's file is left alone.
pub fn turn_off(dir: &Path) -> Result<(), Error> {
    if !matches!(read_entry(dir), Entry::Ours { .. }) {
        return Ok(());
    }
    match std::fs::remove_file(dir.join(FILE)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(Error::Io(dir.to_path_buf(), e)),
        _ => Ok(()),
    }
}

/// Lodestar's entry, turned on, starts another program than `program` (a build that moved,
/// the AppImage instead of a build): rewritten to start `program`, opened the same way.
/// Returns whether it was.
pub fn refresh(dir: &Path, program: &Path) -> Result<bool, Error> {
    let Entry::Ours { enabled: true, argv } = read_entry(dir) else { return Ok(false) };
    if argv.first().is_some_and(|p| Path::new(p) == program) {
        return Ok(false);
    }
    write(dir, program, OpenIn::from_args(argv.get(1..).unwrap_or_default()))?;
    Ok(true)
}

#[cfg(test)]
mod tests;
