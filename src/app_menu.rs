//! Lodestar in the desktop's app menu when it runs from its AppImage, which no installer put
//! there: `$XDG_DATA_HOME/applications/lodestar.desktop` (`~/.local/share/applications`) with the
//! icons `icon::menu` writes beside it. On Wayland a window's icon comes from that entry too (its
//! name is the window's app id), unless the window brings its own, as the main one does on KDE
//! (`icon::wayland`): without either KDE shows a yellow W in the title bar.
//!
//! * Written only when the player asks ([`add`]), and only when nothing else put Lodestar in the
//!   menu ([`look`]): install.sh, an AppImage tool (AppImageLauncher, Gear Lever), a distribution's
//!   package or the player.
//! * Lodestar's entry is the one install.sh and the AppImage carry (packaging/lodestar.desktop)
//!   plus `X-Lodestar-AppImage`, the AppImage it starts, which marks it as Lodestar's own. Only an
//!   entry with it is ever changed or removed.
//! * The updater replaces the AppImage in place, so the entry stays right. When the file is gone
//!   from where the entry says (moved, renamed), the next start points the entry at the AppImage
//!   that runs ([`follow`]).
//! * What the player changed in the entry stays. One they hid, or made start something else, is only
//!   ever removed, when they ask.
//!
//! The folders are a parameter everywhere but [`Places::of_the_user`], so tests use temporary ones.

use crate::fsutil::write_atomic;
use crate::icon::{Art, menu};
use crate::scan::desktop::{
    DesktopEntry, collect_desktop_files, desktop_string, entry_launch, exec_value, read_entry_file, unescape_string,
};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The entry's file name: the window's app id (`with_app_id` in main.rs), which is how Wayland
/// desktops find the entry of a window. `StartupWMClass` in it says the same.
pub const FILE: &str = "lodestar.desktop";
/// Marks an entry as Lodestar's own and names the AppImage it starts.
const MARKER: &str = "X-Lodestar-AppImage";
/// The entry install.sh and the AppImage use; `@BIN@` is the program.
const TEMPLATE: &str = include_str!("../packaging/lodestar.desktop");
/// What `sh -c` runs to start its first argument with the others.
const RUN: &str = r#"exec "$0" "$@""#;

/// Where menu entries and their icons are.
#[derive(Clone, Debug)]
pub struct Places {
    /// The user's own `applications` folder: the only one Lodestar writes to.
    pub own: PathBuf,
    /// The system's `applications` folders.
    pub system: Vec<PathBuf>,
    /// The user's icon theme folder (`icon::menu::user_hicolor`).
    pub hicolor: PathBuf,
}

impl Places {
    /// The user's folders; those of the test home when there is one (`LODESTAR_HOME`), where no
    /// desktop looks. In tests everything is under `home`.
    pub fn of_the_user(home: &Path) -> Places {
        let hicolor = menu::user_hicolor(home);
        // `<data>/icons/hicolor`
        let data = hicolor.parent().and_then(Path::parent).unwrap_or(home);
        let own = data.join("applications");
        let mut system: Vec<PathBuf> = vec![];
        if !cfg!(test) {
            let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
            let usual = ["/usr/local/share", "/usr/share"];
            for d in dirs.split(':').chain(usual).filter(|d| d.starts_with('/')) {
                let d = Path::new(d).join("applications");
                if d != own && !system.contains(&d) {
                    system.push(d);
                }
            }
        }
        Places { own, system, hicolor }
    }

    fn entry(&self) -> PathBuf {
        self.own.join(FILE)
    }

    /// Every entry file, the user's first.
    fn entries(&self) -> Vec<(String, PathBuf)> {
        let mut all = vec![];
        for dir in std::iter::once(&self.own).chain(&self.system) {
            collect_desktop_files(dir, dir, 0, &mut all);
        }
        all
    }
}

/// How Lodestar is in the app menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// It isn't.
    Missing,
    /// By Lodestar's own entry, which starts this AppImage.
    Ours(PathBuf),
    /// By Lodestar's own entry, which the player hid or made start something else.
    Changed,
    /// By an entry Lodestar didn't write (this file).
    Theirs(PathBuf),
}

/// Why the entry couldn't be written or removed.
#[derive(Debug)]
pub enum Error {
    /// There is an entry by now that Lodestar doesn't write over.
    Theirs,
    /// The AppImage's path can't be written into an entry (not valid UTF-8).
    Path,
    /// Writing or removing files in this folder failed (why, in words).
    Io(PathBuf, String),
}

impl Error {
    fn io(dir: &Path, e: &std::io::Error) -> Error {
        let why = match e.kind() {
            ErrorKind::PermissionDenied => "no permission".to_string(),
            ErrorKind::ReadOnlyFilesystem => "it is read-only".to_string(),
            ErrorKind::StorageFull => "the disk is full".to_string(),
            k => k.to_string(),
        };
        Error::Io(dir.to_path_buf(), why)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Theirs => write!(f, "it has an entry for Lodestar now that stays as it is"),
            Error::Path => write!(f, "the AppImage or its folder has a name a menu entry can't hold"),
            Error::Io(dir, why) => write!(f, "{} can't be written to ({why})", dir.display()),
        }
    }
}

/// The user's `lodestar.desktop`.
enum Own {
    Missing,
    /// Lodestar's: its text and the AppImage it starts.
    Ours(String, PathBuf),
    Theirs,
}

fn read_own(places: &Places) -> Own {
    let p = places.entry();
    match std::fs::symlink_metadata(&p) {
        // Not there, or not to be reached: writing says why it can't be.
        Err(_) => return Own::Missing,
        // A link (a dotfiles tool's) or anything else that isn't a plain file.
        Ok(m) if !m.is_file() => return Own::Theirs,
        _ => {}
    }
    let Ok(text) = std::fs::read_to_string(&p) else { return Own::Theirs };
    match DesktopEntry::parse(&text).and_then(|e| e.string(MARKER)) {
        Some(starts) => Own::Ours(text, starts.into()),
        None => Own::Theirs,
    }
}

/// How Lodestar, running from `appimage`, is in the app menu. Reads every entry when it has none of
/// its own, so not for the UI thread.
pub fn look(places: &Places, appimage: &Path) -> State {
    match read_own(places) {
        Own::Ours(text, starts) => {
            let as_written = DesktopEntry::parse(&text)
                .is_some_and(|e| !hidden(&e) && command(&e).iter().any(|word| Path::new(word) == starts));
            return if as_written { State::Ours(starts) } else { State::Changed };
        }
        Own::Theirs => return State::Theirs(places.entry()),
        Own::Missing => {}
    }
    // The first entry of a name is the one that counts: one the player hid hides the system's.
    let mut seen = HashSet::new();
    let theirs = places.entries().into_iter().find(|(id, p)| {
        seen.insert(id.clone()) && read_entry_file(p).is_some_and(|e| starts_lodestar(id, &e, appimage))
    });
    theirs.map_or(State::Missing, |(_, p)| State::Theirs(p))
}

/// Not shown in the menu.
fn hidden(e: &DesktopEntry) -> bool {
    e.bool("Hidden") || e.bool("NoDisplay")
}

/// Whether an entry is Lodestar's in the menu: by its name, its windows, or what it starts.
/// AppImageLauncher and Gear Lever keep the entry the AppImage carries, under names of their own.
/// One that is hidden, whose program is gone, or that starts a game doesn't count.
fn starts_lodestar(id: &str, e: &DesktopEntry, appimage: &Path) -> bool {
    let words = command(e);
    if hidden(e) || e.get("X-Lodestar-Game-Id").is_some() || words.iter().any(|w| w == "--play") {
        return false;
    }
    // Can't tell (no access): as if it were there.
    let gone = |p: &Path| p.is_absolute() && !p.try_exists().unwrap_or(true);
    let program = entry_launch(e).and_then(|(launch, _)| match launch {
        crate::model::LaunchSpec::Command { program, .. } => Some(program),
        _ => None,
    });
    if [e.string("TryExec"), program].iter().flatten().any(|p| gone(Path::new(p))) {
        return false;
    }
    let mut appimages = words.iter().map(Path::new).filter(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        *p == appimage
            || (name.starts_with("lodestar") && name.ends_with(".appimage"))
            || (p.is_absolute() && std::fs::canonicalize(p).is_ok_and(|p| p == appimage))
    });
    if let Some(p) = appimages.next() {
        return !gone(p);
    }
    let id = id.strip_suffix(".desktop").unwrap_or(id).to_lowercase();
    id == "lodestar"
        || id.ends_with(".lodestar")
        || e.get("StartupWMClass").is_some_and(|c| c.eq_ignore_ascii_case("lodestar"))
}

/// The words of an `Exec` value as launchers split it (like a shell, also in single quotes, which
/// KDE's menu editor writes), with its field codes. None when a quote isn't closed.
fn words(value: &str) -> Option<Vec<String>> {
    crate::launch::split_command(&unescape_string(value)).ok()
}

/// A word without the escaping of field codes.
fn plain(word: &str) -> String {
    word.replace("%%", "%")
}

/// What an entry runs, word by word; those of a command inside a word (`sh -c "…"`) too.
fn command(e: &DesktopEntry) -> Vec<String> {
    let mut all: Vec<String> = e.get("Exec").and_then(words).unwrap_or_default().iter().map(|w| plain(w)).collect();
    let inner = all.iter().filter(|w| w.contains(' ')).filter_map(|w| crate::launch::split_command(w).ok());
    let inner: Vec<String> = inner.flatten().collect();
    all.extend(inner);
    all
}

/// `program` at the start of an `Exec` value. GLib (GNOME) and KDE look for a program with a `%` in
/// its path without reading `%%` as `%`, and KDE takes one with a `=` for a variable: both then start
/// nothing, however it is escaped (tried with GLib's and Plasma 6.8's launchers). As an argument it is
/// read right, so `sh` starts it there.
fn exec(program: &str) -> String {
    if program.contains(['%', '=']) { exec_value(&["sh", "-c", RUN, program]) } else { exec_value(&[program]) }
}

/// The entry that starts the AppImage `program`.
fn entry(program: &str) -> String {
    let main = "[Desktop Entry]\n";
    let marked = format!("{main}{MARKER}={}\n", desktop_string(program));
    TEMPLATE.replace("@BIN@", &exec(program)).replacen(main, &marked, 1)
}

/// Put Lodestar in the app menu: the icon `art`, then the entry that starts `appimage`. Its own
/// entry that starts another copy starts this one instead, and stays as it is otherwise. `known` are
/// the icons that are Lodestar's own (`icon::menu::check`). Returns whether the icon is there:
/// another program's icon under Lodestar's name stays. Nothing is left behind when it fails.
pub fn add(places: &Places, appimage: &Path, record: &menu::Record, art: &Art, known: &[Art]) -> Result<bool, Error> {
    let program = appimage.to_str().ok_or(Error::Path)?;
    if matches!(look(places, appimage), State::Theirs(_) | State::Changed) {
        return Err(Error::Theirs);
    }
    let had_icons = menu::check(&places.hicolor, record, known) != menu::Found::Missing;
    let done = menu::put(&places.hicolor, record, art, known)
        .map_err(|e| match e.downcast_ref::<std::io::Error>() {
            Some(io) => Error::io(&places.hicolor, io),
            None => Error::Io(places.hicolor.clone(), format!("{e:#}")),
        })
        .and_then(|icon| {
            // Read again: the icons took a moment, and someone else's entry is never written over.
            let text = match read_own(places) {
                Own::Missing => entry(program),
                Own::Ours(text, was) if was == appimage => text,
                Own::Ours(text, was) => {
                    was.to_str().and_then(|was| repoint(&text, was, program)).ok_or(Error::Theirs)?
                }
                Own::Theirs => return Err(Error::Theirs),
            };
            write_atomic(&places.entry(), text.as_bytes()).map_err(|e| Error::io(&places.own, &e))?;
            Ok(icon)
        });
    if done.is_err() && !had_icons {
        let _ = menu::remove(&places.hicolor, record, known);
    }
    menu::announce(&places.hicolor, record);
    done
}

/// Take Lodestar's own entry out of the app menu, and its icons unless another entry shows them.
/// An entry Lodestar didn't write stays, with the icons. The entry goes last: while it is there,
/// Settings offers to remove it, so a removal that failed or was cut off can be finished.
pub fn remove(places: &Places, record: &menu::Record, known: &[Art]) -> Result<(), Error> {
    if !matches!(read_own(places), Own::Ours(..)) {
        return Ok(());
    }
    let own = places.entry();
    let used = places
        .entries()
        .iter()
        .any(|(_, p)| *p != own && read_entry_file(p).is_some_and(|e| e.get("Icon").is_some_and(|i| i == menu::NAME)));
    let icons = if used { Ok(false) } else { menu::remove(&places.hicolor, record, known) };
    let done = icons.map_err(|e| Error::io(&places.hicolor, &e)).and_then(|_| match std::fs::remove_file(&own) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(Error::io(&places.own, &e)),
        _ => Ok(()),
    });
    menu::announce(&places.hicolor, record);
    done
}

/// At a start: Lodestar's own entry whose AppImage is gone starts `appimage`, the one that runs.
/// Returns whether it was changed. An entry that starts another copy that is still there stays.
/// Not for the UI thread: the old place may be on a network drive that doesn't answer.
pub fn follow(places: &Places, appimage: &Path) -> Result<bool, Error> {
    let Own::Ours(text, was) = read_own(places) else { return Ok(false) };
    // Can't tell (no access): as if it were there.
    if was == appimage || was.try_exists().unwrap_or(true) {
        return Ok(false);
    }
    let (Some(old), Some(new)) = (was.to_str(), appimage.to_str()) else { return Err(Error::Path) };
    let Some(text) = repoint(&text, old, new) else {
        log::info!("app menu: the entry starts something else than {old} now, so it stays");
        return Ok(false);
    };
    write_atomic(&places.entry(), text.as_bytes()).map_err(|e| Error::io(&places.own, &e))?;
    Ok(true)
}

/// An entry's text with the program `new` for `old` in what it starts, and everything else as it
/// is. None when it doesn't start `old` (the player made it start something else).
fn repoint(text: &str, old: &str, new: &str) -> Option<String> {
    let mut main = false;
    let mut found = false;
    let mut out = String::with_capacity(text.len() + new.len());
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let end = &line[bare.len()..];
        if bare.trim_start().starts_with('[') {
            main = bare.trim() == "[Desktop Entry]";
        }
        let new_value = match bare.split_once('=').map(|(k, v)| (k.trim(), v)) {
            Some((MARKER, _)) if main => Some((MARKER, desktop_string(new))),
            Some(("TryExec", v)) if unescape_string(v.trim()) == old => Some(("TryExec", desktop_string(new))),
            Some(("Exec", v)) => replace_program(v, old, new).map(|v| {
                found |= main;
                ("Exec", v)
            }),
            _ => None,
        };
        match new_value {
            Some((key, v)) => out.extend([key, "=", &v, end]),
            None => out.push_str(line),
        }
    }
    found.then_some(out)
}

/// An `Exec` value that starts `new` where it starts `old`; None when it doesn't. Quoted anew when a
/// menu editor quoted it another way than Lodestar does.
fn replace_program(value: &str, old: &str, new: &str) -> Option<String> {
    let words = words(value)?;
    if !words.iter().any(|w| plain(w) == old) {
        return None;
    }
    let (was, now) = (exec(old), exec(new));
    let v = value.trim();
    let at = v.match_indices(&was).map(|(i, _)| i).find(|&i| {
        let after = &v[i + was.len()..];
        (i == 0 || v[..i].ends_with(' ')) && (after.is_empty() || after.starts_with(' '))
    });
    if let Some(i) = at {
        return Some(format!("{}{now}{}", &v[..i], &v[i + was.len()..]));
    }
    let mut out: Vec<String> = vec![];
    for (i, w) in words.iter().enumerate() {
        if plain(w) != old {
            // Its field codes stay what they are.
            out.push(exec_value(&[w]).replace("%%", "%"));
            continue;
        }
        // The `sh` that started it goes with it ([`exec`]).
        if words[..i].ends_with(&["sh".into(), "-c".into(), RUN.into()]) {
            out.truncate(out.len() - 3);
        }
        out.push(now.clone());
    }
    Some(out.join(" "))
}

#[cfg(test)]
mod tests;
