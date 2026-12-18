//! OptiScaler per game: an opt-in, experimental way to swap a game's own upscaler (DLSS, FSR 2+,
//! XeSS) for FSR 3.1 / FSR 4. OptiScaler (GPL-3.0, <https://github.com/optiscaler/OptiScaler>)
//! is never part of Lodestar: the one pinned release is downloaded when a player turns it on,
//! checked by its SHA-256, and unpacked in Lodestar's cache.
//!
//! * `fetch` — the pinned release and its checked download;
//! * `extract` — unpacking it (paths checked, scripts never unpacked);
//! * `detect` — the game's main program folder, its graphics library, a free DLL name,
//!   anti-cheat;
//! * `ini` — the few settings Lodestar changes in `OptiScaler.ini`;
//! * `prereq` — what FSR 4 needs (GPU, Mesa, Proton), reported, never changed;
//! * this file — the per-game record in Lodestar's folder, the steps of turning it on and off
//!   (through `game_files`, so off leaves the game's folder as it was), the check before each
//!   launch, and the table `launch` reads.

use crate::game_files::{self, Check, FileChange, Reverted, Store};
use crate::game_options::OptiLaunch;
use crate::model::GameId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::AtomicBool;

pub mod detect;
pub mod extract;
pub mod fetch;
pub mod ini;
pub mod prereq;
#[cfg(test)]
pub(crate) mod tests;

pub use ini::{Choices, Upscaler};

// ---- what the player is told (both modes) ------------------------------------------------------

pub const WARNING: &[&str] = &[
    "OptiScaler changes files in this game's folder. Lodestar saves a copy of anything it replaces and puts it all back when you turn this off.",
    "It works by injecting code into the game. Anti-cheat systems can flag that, and your account can be banned. The OptiScaler authors say not to use it in online games.",
    "Only use it in single-player games, or games without anti-cheat.",
    "A game update or Steam's \"Verify\" can undo these changes. Lodestar checks each time you play and tells you if something changed.",
    "This is not made or supported by the OptiScaler team. Don't report problems with it to them.",
];
pub const ACCEPT: &str = "I understand this can get my account banned and that it changes the game's files.";
pub const WHAT: &str = "Swaps the game's own upscaler (DLSS, FSR 2 or newer, XeSS) for FSR 3.1 or FSR 4. Only helps games that already have one of these.";

/// The `game_files` store name.
pub const MOD_ID: &str = "optiscaler";

// ---- the record in Lodestar's folder ---------------------------------------------------------

/// A game's OptiScaler record: `<data>/optiscaler/<game>/settings.json` (and the player's saved
/// `OptiScaler.ini` beside it). Kept when OptiScaler is turned off, so turning it on again keeps
/// every choice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub choices: Choices,
    /// The game's main program, when the player chose it (else it is found again each time).
    pub exe: Option<PathBuf>,
}

fn own_dir(data: &Path, id: GameId) -> PathBuf {
    data.join("optiscaler").join(id.to_string())
}

pub fn store(data: &Path, id: GameId) -> Store {
    Store::new(data, MOD_ID, &id.to_string())
}

pub fn load_settings(data: &Path, id: GameId) -> Settings {
    std::fs::read(own_dir(data, id).join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_settings(data: &Path, id: GameId, s: &Settings) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
    crate::fsutil::write_atomic_private(&own_dir(data, id).join("settings.json"), &bytes)
}

/// The player's `OptiScaler.ini` as it was when OptiScaler was last turned off.
pub fn saved_ini(data: &Path, id: GameId) -> PathBuf {
    own_dir(data, id).join("OptiScaler.ini")
}

// ---- what launches read ----------------------------------------------------------------------

fn table() -> &'static RwLock<HashMap<GameId, OptiLaunch>> {
    static T: std::sync::OnceLock<RwLock<HashMap<GameId, OptiLaunch>>> = std::sync::OnceLock::new();
    T.get_or_init(Default::default)
}

/// The game has OptiScaler in its folder: what its launch adds (cheap: a table lookup).
pub fn launch_info(id: GameId) -> Option<OptiLaunch> {
    table().read().ok()?.get(&id).cloned()
}

/// Bring the table in step with what is on disk for `id`.
pub fn refresh(data: &Path, id: GameId) {
    let info = store(data, id).installed().map(|j| OptiLaunch {
        dll: j.meta.get("dll").cloned().unwrap_or_else(|| "dxgi.dll".into()),
        fsr4: j.meta.get("fsr4").is_some_and(|v| v == "true"),
    });
    if let Ok(mut t) = table().write() {
        match info {
            Some(i) => t.insert(id, i),
            None => t.remove(&id),
        };
    }
}

/// At start: settle any install or revert a crash cut off (undoing it), then fill the table.
/// Returns what was settled, for a message.
pub fn start(data: &Path) -> Vec<(GameId, Reverted)> {
    let mut settled = vec![];
    let Ok(rd) = std::fs::read_dir(data.join("game-files").join(MOD_ID)) else { return settled };
    for e in rd.flatten() {
        let Some(id) = e.file_name().to_str().and_then(|s| s.parse::<GameId>().ok()) else { continue };
        // A folder that isn't there yet (a drive not mounted) is tried again next time.
        if let Some(r) = game_files::recover(&store(data, id)).filter(|r| !r.folder_gone) {
            settled.push((id, r));
        }
        refresh(data, id);
    }
    settled
}

/// Folders other games' OptiScaler went into (real paths).
pub fn targets_in_use(data: &Path, except: GameId) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(data.join("game-files").join(MOD_ID)) else { return vec![] };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|s| s.parse::<GameId>().ok()))
        .filter(|id| *id != except)
        .filter_map(|id| store(data, id).journal().ok().flatten().map(|j| j.target))
        .collect()
}

// ---- looking at a game -----------------------------------------------------------------------

/// What Lodestar found in a game before turning OptiScaler on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub game_root: Option<PathBuf>,
    /// Programs that may be the game, best first.
    pub candidates: Vec<detect::Candidate>,
    /// The program OptiScaler goes beside (the player's choice, else the best candidate).
    pub exe: Option<PathBuf>,
    pub info: Option<detect::ExeInfo>,
    /// The name OptiScaler would take there.
    pub dll: Option<&'static str>,
    pub anti_cheat: Vec<&'static str>,
    /// Why OptiScaler can't go in, in plain words (empty: it can).
    pub blockers: Vec<String>,
}

impl Survey {
    pub fn target(&self) -> Option<&Path> {
        self.exe.as_deref().and_then(Path::parent)
    }
}

/// Look at a game's folder. `named` is the program its launch command names; `chosen` the one
/// the player picked; `in_use` the folders other games' OptiScaler went into
/// ([`targets_in_use`]). Reads the folder (a few thousand entries at most): run it off the UI
/// thread.
pub fn survey(game_root: Option<&Path>, named: Option<&Path>, chosen: Option<&Path>, in_use: &[PathBuf]) -> Survey {
    let mut s = Survey { game_root: game_root.map(Path::to_path_buf), ..Default::default() };
    let Some(root) = game_root.filter(|r| r.is_dir()) else {
        s.blockers.push("Lodestar doesn't know where this game is installed.".into());
        return s;
    };
    s.candidates = detect::candidates(root, named);
    s.exe = chosen
        .filter(|c| c.starts_with(root) && c.is_file())
        .map(Path::to_path_buf)
        .or_else(|| s.candidates.first().map(|c| c.exe.clone()));
    s.anti_cheat = detect::anti_cheat(root);
    let Some(exe) = s.exe.clone() else {
        s.blockers.push("No Windows program was found in the game's folder. OptiScaler is for Windows games run through Proton or Wine.".into());
        return s;
    };
    s.info = detect::read_exe(&exe);
    match &s.info {
        None => s.blockers.push(format!("{} isn't a Windows program.", file_name(&exe))),
        Some(i) if !i.bits64 => s
            .blockers
            .push(format!("{} is a 32-bit program; OptiScaler works only with 64-bit games.", file_name(&exe))),
        Some(i) if i.api == detect::Api::Vulkan => s.blockers.push(
            "This game draws with Vulkan. Lodestar offers OptiScaler for DirectX 11 and 12 games for now.".into(),
        ),
        Some(_) => {}
    }
    if let Some(dir) = exe.parent() {
        let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if in_use.contains(&real) {
            s.blockers.push(
                "Another game in Lodestar has OptiScaler in this same folder. Turn it off for that game first.".into(),
            );
        } else if detect::has_optiscaler(dir) {
            s.blockers.push(
                "OptiScaler is already in this game's folder, put there by hand or by another program. Lodestar \
                 only turns on a copy it puts in itself: take the other one out first (with its own instructions)."
                    .into(),
            );
        }
    }
    s.dll = exe.parent().and_then(detect::free_dll_name);
    if s.dll.is_none() {
        s.blockers.push("Every file name OptiScaler can use is already taken in the game's folder.".into());
    }
    s
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---- turning it on ---------------------------------------------------------------------------

/// The files that would go into the game's folder, for the list the player agrees to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub target: PathBuf,
    pub game_root: PathBuf,
    pub dll: &'static str,
    pub changes: Vec<FileChange>,
    pub preview: game_files::Preview,
    /// Choices this OptiScaler's settings file has no key for (not applied).
    pub ini_missing: Vec<&'static str>,
    /// The player asked for FSR 4 (the launch switches it on in Proton when it can).
    pub fsr4: bool,
}

/// Lay out the install: the payload's files under their names in the target folder, the DLL
/// under the free name, and the settings file with the player's choices written into it (into
/// `work`, a folder of Lodestar's own for this game). A settings file saved when OptiScaler was
/// last turned off is used instead of the release's own, so in-game changes are kept.
pub fn prepare(
    payload: &extract::Payload,
    survey: &Survey,
    choices: &Choices,
    saved_ini: Option<&Path>,
    work: &Path,
) -> Result<Prepared, String> {
    if let Some(b) = survey.blockers.first() {
        return Err(b.clone());
    }
    let (Some(game_root), Some(target), Some(dll)) = (&survey.game_root, survey.target(), survey.dll) else {
        return Err("Lodestar couldn't tell where OptiScaler would go.".into());
    };
    let mut changes = vec![FileChange { rel: dll.into(), source: payload.root.join(&payload.dll), editable: false }];
    let mut ini_missing = vec![];
    let base_ini = saved_ini
        .filter(|p| p.is_file())
        .map(Path::to_path_buf)
        .or_else(|| payload.ini.as_ref().map(|i| payload.root.join(i)));
    if let Some(base) = base_ini {
        let text = std::fs::read(&base).map_err(|e| format!("Couldn't read OptiScaler's settings file: {e}"))?;
        let text = String::from_utf8_lossy(&text);
        let (out, missing) = ini::apply(&text, &ini::edits(choices, &text));
        ini_missing = missing;
        let staged = work.join("OptiScaler.ini");
        crate::fsutil::write_atomic(&staged, out.as_bytes())
            .map_err(|e| format!("Couldn't prepare OptiScaler's settings file: {e}"))?;
        changes.push(FileChange { rel: "OptiScaler.ini".into(), source: staged, editable: true });
    }
    for f in &payload.files {
        changes.push(FileChange { rel: f.clone(), source: payload.root.join(f), editable: false });
    }
    let req = game_files::Request { target, game_root, changes: &changes, meta: BTreeMap::new(), expect: None };
    let preview = game_files::preview(&req).map_err(|e| e.to_string())?;
    Ok(Prepared {
        target: target.to_path_buf(),
        game_root: game_root.clone(),
        dll,
        changes,
        preview,
        ini_missing,
        fsr4: choices.fsr4,
    })
}

/// Put a prepared OptiScaler into the game's folder and record it.
pub fn install(data: &Path, id: GameId, p: &Prepared, version: &str, cancel: &AtomicBool) -> Result<(), String> {
    let meta = BTreeMap::from([
        ("dll".to_string(), p.dll.to_string()),
        ("version".to_string(), version.to_string()),
        ("fsr4".to_string(), p.fsr4.to_string()),
    ]);
    let req = game_files::Request {
        target: &p.target,
        game_root: &p.game_root,
        changes: &p.changes,
        meta,
        expect: Some(&p.preview),
    };
    not_in_use(&p.target)?;
    let r = game_files::install(&store(data, id), &req, cancel, &game_files::Faults::default());
    refresh(data, id);
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Refuses when a program has a file of `folder` open or loaded: the game started outside
/// Lodestar (from Steam, a desktop shortcut, or while another game runs), whose files must not
/// change under it.
fn not_in_use(folder: &Path) -> Result<(), String> {
    match folder_in_use(Path::new("/proc"), folder) {
        Some((pid, name)) => Err(format!(
            "{name} (process {pid}) is using the game's folder, so nothing was changed. Close the game first."
        )),
        None => Ok(()),
    }
}

/// The first process (pid, program name) with a file in `folder` open (`fd/`) or mapped
/// (`maps`: Wine loads the game's .exe and DLLs that way). Other users' processes can't be read
/// and are left out; so is Lodestar itself.
pub fn folder_in_use(proc_root: &Path, folder: &Path) -> Option<(i32, String)> {
    let folder = std::fs::canonicalize(folder).ok()?;
    let me = std::process::id() as i32;
    let inside = |p: &Path| p.starts_with(&folder);
    for ent in std::fs::read_dir(proc_root).ok()?.flatten() {
        let Some(pid) = ent.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        if pid == me {
            continue;
        }
        let dir = ent.path();
        let open = std::fs::read_dir(dir.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| inside(&t)));
        let mapped = || {
            std::fs::read_to_string(dir.join("maps")).is_ok_and(|maps| {
                maps.lines().any(|l| {
                    // address perms offset dev inode path: the path is everything from the first '/'.
                    l.find(" /").is_some_and(|i| inside(Path::new(l[i + 1..].trim_end_matches(" (deleted)"))))
                })
            })
        };
        if open || mapped() {
            let name = std::fs::read_to_string(dir.join("comm")).map(|s| s.trim().to_string()).unwrap_or_default();
            return Some((pid, name));
        }
    }
    None
}

// ---- turning it off --------------------------------------------------------------------------

/// Take OptiScaler out of the game's folder. Its settings file is saved in Lodestar's folder
/// first (the choices made in OptiScaler's own menu are kept for next time).
pub fn turn_off(data: &Path, id: GameId) -> Result<Reverted, String> {
    let st = store(data, id);
    if let Ok(Some(j)) = st.journal() {
        not_in_use(&j.target)?;
        let ini = j.target.join("OptiScaler.ini");
        if j.entries.iter().any(|e| e.editable && e.rel == Path::new("OptiScaler.ini"))
            && let Ok(m) = std::fs::symlink_metadata(&ini)
            && m.is_file()
            && let Ok(bytes) = std::fs::read(&ini)
            && let Err(e) = crate::fsutil::write_atomic_private(&saved_ini(data, id), &bytes)
        {
            log::warn!("optiscaler: couldn't keep the settings file: {e}");
        }
    }
    let r = game_files::revert(&st, &game_files::Faults::default());
    refresh(data, id);
    r
}

// ---- before each launch ----------------------------------------------------------------------

/// What stops a game with OptiScaler from starting as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// A game update or Steam's "Verify" replaced or removed some of its files.
    Changed,
    /// Turning it on or off was cut off (a crash, a power cut).
    CutOff,
    /// Turning it off couldn't finish; part of it is still in the folder.
    Partial,
    /// The folder isn't there, can't be read or isn't the same one; nothing was changed.
    FolderGone,
    /// Lodestar's record can't be read; nothing was changed.
    Unreadable,
}

impl Trouble {
    /// Reinstalling (off, then on again) or taking it out can fix it.
    pub fn can_fix(self) -> bool {
        matches!(self, Trouble::Changed | Trouble::CutOff | Trouble::Partial)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub kind: Trouble,
    /// In plain words, for the player.
    pub why: String,
}

/// Whether a game with OptiScaler may start as it is. None: fine (or OptiScaler isn't on).
/// Some: the player must choose; Lodestar never reinstalls on its own.
pub fn problem(data: &Path, id: GameId) -> Option<Problem> {
    let (kind, why) = match game_files::check(&store(data, id)) {
        Check::NotInstalled | Check::Intact => return None,
        Check::Changed { missing, different } => {
            let n = missing.len() + different.len();
            (
                Trouble::Changed,
                format!(
                    "OptiScaler's files in this game's folder changed since Lodestar put them there ({n} file{}), \
                     probably by a game update or Steam's \"Verify\". Reinstall OptiScaler, or play without it.",
                    if n == 1 { "" } else { "s" }
                ),
            )
        }
        Check::Unfinished => (
            Trouble::CutOff,
            "Turning OptiScaler on or off was cut off. Lodestar puts the game's folder back first.".into(),
        ),
        Check::Partial => (
            Trouble::Partial,
            "Turning OptiScaler off didn't finish last time (the game's folder couldn't be written), so part of it \
             is still there. Take the rest out now, or reinstall it."
                .into(),
        ),
        Check::FolderGone => (
            Trouble::FolderGone,
            "The folder Lodestar put OptiScaler in isn't there, can't be read, or isn't the same folder any more \
             (the game moved, its drive isn't mounted, or it was uninstalled), so nothing was changed. If the game is uninstalled, open its \
             OptiScaler page to forget it."
                .into(),
        ),
        Check::Unreadable(e) => (
            Trouble::Unreadable,
            format!(
                "Lodestar can't read its record of OptiScaler for this game ({}: {e}), so nothing was changed. \
                 Open the game's OptiScaler page to set the record aside.",
                store(data, id).journal_path().display()
            ),
        ),
    };
    Some(Problem { kind, why })
}

/// [`problem`]'s words only.
pub fn launch_check(data: &Path, id: GameId) -> Option<String> {
    problem(data, id).map(|p| p.why)
}

/// Lodestar has a record of OptiScaler for this game (in place, cut off, unfinished or
/// unreadable): its page shows that, not the setup.
pub fn has_record(data: &Path, id: GameId) -> bool {
    store(data, id).journal_path().exists()
}

/// Right before a launch (the library window and `lodestar --play` alike): bring the launch
/// table in step with the record, follow the game when it moved (`install_dir`, as the library
/// knows it now, holds exactly the files Lodestar put in), and say what stops it.
pub fn before_launch(data: &Path, id: GameId, install_dir: Option<&Path>) -> Option<Problem> {
    refresh(data, id);
    let p = problem(data, id)?;
    if p.kind == Trouble::FolderGone && follow_move(data, id, install_dir) {
        refresh(data, id);
        return problem(data, id);
    }
    Some(p)
}

/// The record's folder is gone but the game is now at `install_dir`: point the record there
/// when the same files are in the same place under it.
fn follow_move(data: &Path, id: GameId, install_dir: Option<&Path>) -> bool {
    let st = store(data, id);
    let (Some(new_root), Some(j)) = (install_dir, st.installed()) else { return false };
    let Ok(inside) = j.target.strip_prefix(&j.game_root) else { return false };
    let new_root = std::fs::canonicalize(new_root).unwrap_or_else(|_| new_root.to_path_buf());
    if new_root == j.game_root {
        return false;
    }
    match game_files::relocate(&st, &new_root.join(inside), &new_root) {
        Ok(()) => true,
        Err(e) => {
            log::info!("optiscaler: game {id} moved, but its files there don't match: {e}");
            false
        }
    }
}

/// The player says the game is gone for good: set Lodestar's record aside. Its copies of the
/// game's original files are kept (the folder is returned), never deleted.
pub fn forget(data: &Path, id: GameId) -> Result<Option<PathBuf>, String> {
    let r = game_files::forget_keeping(&store(data, id));
    refresh(data, id);
    r
}
