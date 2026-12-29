//! For emulators that name a save after the file the game is started from, as RetroArch does: small helpers their own
//! files beside this one share.

use super::saver::Way;
use super::{SaveFile, Saves, Told, Unplaced, real};
use crate::emulation::detect::{self, InstallKind};
use crate::emulation::{roots, zipread};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Lodestar knows the emulator, but not where this install, or a game started like this, saves.
pub fn unknown(way: &Way) -> Unplaced {
    Unplaced::Emulator(way.emu.name.clone())
}

/// The files `<name><ending>` in `dir`, there or not.
pub fn add(out: &mut Saves, dir: &Path, name: &str, ends: &[&str], core: &'static str) {
    let dir = real(dir);
    out.files.extend(ends.iter().map(|end| SaveFile { dir: dir.clone(), file: format!("{name}{end}").into(), core }));
}

/// The files in `dir` with such a name and one of `ends`, there or not ([`Told::named`]).
pub fn like(dir: &Path, name: &str, ends: &[&str], core: &'static str) -> Vec<Told> {
    let dir = real(dir);
    ends.iter().filter_map(|end| Told::named(dir.clone(), &format!("{name}{end}"), core)).collect()
}

/// `name` in such a pattern: nothing in it stands for something else.
pub fn plainly(name: &str) -> String {
    name.replace('[', "[[]").replace('*', "[*]").replace('?', "[?]")
}

/// A file's name without its last ending.
pub fn stem(file: &Path) -> Option<&str> {
    file.file_stem()?.to_str().filter(|s| !s.is_empty())
}

pub fn ending(file: &Path) -> String {
    file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The folder a setting names. None: it names none, and the usual one counts. Err: not one that can be told, or it
/// isn't there now.
pub fn folder(way: &Way, setting: Option<String>, home: &Path) -> Result<Option<PathBuf>, Unplaced> {
    let Some(v) = setting.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else { return Ok(None) };
    let dir = detect::expand_home(&v, home);
    match (dir.is_absolute(), dir.is_dir()) {
        // (From whatever folder the emulator is started in.)
        (false, _) => Err(unknown(way)),
        (_, false) => Err(Unplaced::Away(way.emu.name.clone())),
        _ => Ok(Some(dir)),
    }
}

/// The settings file `file` as text. None: there is none. Err: there is one, but it can't be read, so it may name
/// another folder.
pub fn text(way: &Way, file: &Path) -> Result<Option<String>, Unplaced> {
    roots::saves::if_there(file).map(|t| Some(t).filter(|t| !t.is_empty())).ok_or_else(|| unknown(way))
}

/// [`saver::settings`](super::saver::settings) of a file that must be readable when it is there ([`text`]).
pub fn settings<const N: usize>(
    way: &Way,
    file: &Path,
    wanted: [(&str, &str); N],
) -> Result<[Option<String>; N], Unplaced> {
    text(way, file)?;
    Ok(super::saver::settings(file, wanted))
}

/// The folder of the program itself, links followed, where some look for a portable copy's files. None: a Flatpak, or
/// an AppImage, whose program isn't in the folder the AppImage is in.
pub fn beside(way: &Way) -> Option<PathBuf> {
    match &way.emu.kind {
        InstallKind::Binary { path } => real(path).parent().map(Path::to_path_buf),
        _ => None,
    }
}

/// The data folder `sub` of an emulator that takes the home folder from HOME.
pub fn data(way: &Way, sub: &str) -> PathBuf {
    let base = roots::base(way.emu, &way.reg.home);
    let usual = base.data.join(sub);
    // (An AppImage's own home, and a Flatpak's folder, are what they are.)
    if base.how == roots::Where::Usual { roots::saves::data_folder(usual, &way.reg.home, sub) } else { usual }
}

/// [`data`] of one that asks the system, not HOME, where the home folder is: an AppImage's own home doesn't count.
pub fn system_data(way: &Way, sub: &str) -> PathBuf {
    let home = &way.reg.home;
    match way.emu.kind {
        InstallKind::Flatpak { .. } => roots::base(way.emu, home).data.join(sub),
        _ => roots::saves::data_folder(home.join(".local/share").join(sub), home, sub),
    }
}

/// The folder `f` of an emulator's settings ([`roots::saves`]). Err: they can't be read, or it isn't there now.
pub fn there(way: &Way, f: Option<roots::saves::Folder>) -> Result<PathBuf, Unplaced> {
    let f = f.ok_or_else(|| unknown(way))?;
    if f.away() { Err(Unplaced::Away(way.emu.name.clone())) } else { Ok(f.path) }
}

/// Err when the player's own working folder, program or variables may send an emulator to other folders than the usual
/// ones, its data in `data` and its settings in `config`.
pub fn in_the_usual_folders(way: &Way, data: &str, config: &str) -> Result<(), Unplaced> {
    // (These look for a portable copy's folder where they are started, as a rule the program's. A program of the
    // player's own has its own.)
    let cwd = way.game.launch_override.as_ref().is_some_and(|o| o.cwd.is_some())
        || !["", "{EmulatorDir}"].contains(&way.profile.cwd.trim());
    if cwd || way.profile.program.is_some() {
        return Err(Unplaced::Arguments);
    }
    let b = roots::base(way.emu, &way.reg.home);
    let usual = self::data(way, data) == b.data.join(data)
        && roots::saves::config_folder(way.emu, &way.reg.home, config) == b.config.join(config);
    let portable = roots::user_dir(way.emu, &way.reg.home).is_some_and(|u| u.how == roots::Where::Portable);
    if usual || portable { Ok(()) } else { Err(unknown(way)) }
}

/// The folders in `dir` whose name `is` what it should be. Err: one is a link, or `dir` can't be read, so there may be
/// more than can be told.
pub fn folders(way: &Way, dir: &Path, is: impl Fn(&str) -> bool) -> Result<Vec<String>, Unplaced> {
    let all = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        all => all.and_then(|all| all.collect::<std::io::Result<Vec<_>>>()).map_err(|_| unknown(way))?,
    };
    let mut names = vec![];
    for (name, e) in all.iter().filter_map(|e| Some((e.file_name().into_string().ok().filter(|n| is(n))?, e))) {
        match e.file_type() {
            Ok(t) if t.is_dir() => names.push(name),
            Ok(t) if t.is_file() => {}
            _ => return Err(unknown(way)),
        }
    }
    names.sort();
    Ok(names)
}

/// A user's folder, in the emulators that number them.
pub fn is_number(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

type Seen<T> = HashMap<PathBuf, (u64, Option<SystemTime>, T)>;

/// What was read from game files, each once as long as it doesn't change.
pub struct Once<T>(Mutex<Option<Seen<T>>>);

impl<T: Clone> Once<T> {
    pub const fn new() -> Once<T> {
        Once(Mutex::new(None))
    }

    /// What `read` says of `file`. None: there is no such file.
    pub fn get(&self, file: &Path, read: impl Fn(&Path) -> T) -> Option<T> {
        let m = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
        let (size, time) = (m.len(), m.modified().ok());
        let lock = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, t, seen)) = lock().get_or_insert_default().get(file)
            && (*s, *t) == (size, time)
        {
            return Some(seen.clone());
        }
        let now = read(file);
        lock().get_or_insert_default().insert(file.to_path_buf(), (size, time, now.clone()));
        Some(now)
    }
}

/// The game files with one of `ends` in the zip `file`.
pub fn zipped(file: &Path, ends: &[String]) -> Vec<zipread::Entry> {
    let all = zipread::list(file).unwrap_or_default();
    all.into_iter().filter(|e| !zipread::junk(&e.name) && ends.contains(&ending(Path::new(e.base_name())))).collect()
}
