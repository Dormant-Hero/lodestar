//! Saves that go to another of the player's PCs, or come from one.
//!
//! What goes is a backup like any other, made of the game's saves as they are now ([`gather`]): never settings,
//! programs, BIOS files or keys, nor what a store's cloud or an online game's servers keep, nor a folder that
//! isn't known to hold saves. What comes is less trusted than a backup of this PC's own: its folders are only
//! looked up by their portable names ([`neutral`]), may only be ones the game is known to save in here
//! ([`narrow`]), and nothing in it may be a program ([`program_in`]). Who has the newer saves: [`note`].

pub mod note;

use super::archive::{self, Index, RootIn};
use super::find::{self, Env, GameInfo, Located, Places, sandbox};
use super::manifest::Manifest;
use crate::saves::CloudSource;
use note::{Here, Mine, State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// A save written this short (seconds) ago may be half of what the game is writing.
const SETTLED: i64 = 60;

/// Why a game's saves aren't sent, or can't be put in place. (Sent to the other PC: no paths.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum No {
    /// Save backups are off there.
    Off,
    /// The game isn't there (any more), or isn't installed.
    NotThere,
    /// An online game.
    Online,
    /// A store's cloud keeps them.
    Cloud,
    /// No saves were found.
    Empty,
    /// The player's folder for it isn't known to hold saves.
    NotSure,
    /// A save folder can't be read, or holds too many files.
    Unread,
    /// The save is a copy of the whole game.
    WholeGame,
    /// It saves on a memory card, beside other games.
    OnCard,
    /// The way its emulator keeps saves (a whole folder for each, or names that can't be worked out) isn't shared yet.
    NotYet,
    /// A program is among them.
    Program,
    /// The game, or something that writes its saves, runs.
    Running,
    /// They were written just now.
    JustChanged,
    /// They are being replaced, or another PC's are.
    Busy,
    /// Nothing goes by itself between that PC and this one.
    ByHand,
    /// The game is installed in an emulator, for that PC and its account: it can't be copied.
    Installed,
    /// What starts the game is a file that never leaves a PC: a key, a licence, a BIOS file.
    Private,
    /// The folder of a PC game: it isn't clear which that is,
    FolderUnclear,
    /// … it holds many other things,
    FolderWide,
    /// … it is in a Windows folder of Wine or Proton and not the game's alone, or holds one,
    FolderPrefix,
    /// … it is in one with a store's launcher,
    FolderBesideStore,
    /// … another game is in it,
    FolderShared,
    /// … or a store's launcher keeps it: the game comes from there.
    FolderStore,
    /// A PC game that Java runs: starting those on another PC isn't known yet.
    Java,
    /// … or another program that isn't a part of the game, like Python.
    Another,
    Failed,
    /// (What a newer Lodestar says.)
    #[serde(other)]
    Other,
}

/// A game's saves as they are now, ready to be sent or compared.
pub struct Gathered {
    pub plan: archive::Plan,
    pub about: archive::About,
    /// Files in the plan's folders that are left out of it, settings and what may hold a login: (folder, file).
    pub held: Vec<(usize, String)>,
    /// All of the game's files here, with what isn't sent.
    pub whole: Vec<RootIn>,
    /// Where they were found.
    pub at: Located,
}

/// `g`'s save files where `l` found them, under the names every PC has for their folders.
pub fn roots_in(g: &GameInfo, env: &Env, l: &Located) -> Vec<RootIn> {
    let folders = find::game_folders(l, env);
    let app = sandbox::of(g, env, l.prefix.as_deref());
    let base = |root: &Path| find::base_of(l.install.as_deref(), &folders, root);
    let roots = l.found.roots.iter().map(|(root, files)| RootIn {
        path: root.clone(),
        portable: find::portable_in(app, root, l.prefix.as_deref(), base(root).as_deref(), env),
        files: files.iter().cloned().collect(),
    });
    roots.collect()
}

/// `g`'s saves here (none: the plan has no folders), or why they aren't shared.
pub fn gather(g: &GameInfo, env: &Env, m: Option<&Manifest>, backed: &[CloudSource], now: i64) -> Result<Gathered, No> {
    if g.online {
        return Err(No::Online);
    }
    let l = find::locate(g, env, m);
    if find::left_out(&l, g, backed).is_some() {
        return Err(No::Cloud);
    }
    // (Also when none are here yet: what comes would go there.)
    if l.emu.as_ref().is_some_and(|s| !s.sets.is_empty() || !s.told.is_empty()) {
        return Err(No::NotYet);
    }
    if l.found.too_many || !l.found.unread.is_empty() {
        return Err(No::Unread);
    }
    if l.found.roots.is_empty()
        && l.emu.as_ref().is_some_and(|s| matches!(s.unplaced, Some(super::emu::Unplaced::Card(_))))
    {
        return Err(No::OnCard);
    }
    let mut whole = roots_in(g, env, &l);
    if let Some(e) = &g.emu {
        let saves = l.emu.clone().unwrap_or_default();
        for r in &mut whole {
            e.keep_allowed(&saves, &r.path, &mut r.files);
        }
        whole.retain(|r| !r.files.is_empty());
        let files: Vec<PathBuf> = whole.iter().flat_map(|r| r.files.iter().map(|f| r.path.join(f))).collect();
        if e.whole_game_note(&files).is_some() {
            return Err(No::WholeGame);
        }
    }
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    let entry = m.and_then(|m| m.find(g.steam_appid, g.gog_id, &names));
    let is_setting = |p: &Path| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let by_name =
            g.emu.is_none() && super::names::surely_no_save(&name) && !entry.is_some_and(|e| e.names_save(&name));
        // (Never sent, unless it is a save by its name or the list's: that PC keeps its own.)
        let login = g.emu.is_none()
            && find::is_login(&name)
            && !super::names::save_stem(&super::names::split(&name).0)
            && !entry.is_some_and(|e| e.names_save(&name));
        by_name || login || l.settings.contains(p)
    };
    let mut roots = vec![];
    let mut held = vec![];
    // (Only what the game came with: no saves yet.)
    for r in whole.iter().filter(|_| !l.shipped) {
        let (out, files): (Vec<PathBuf>, Vec<PathBuf>) =
            r.files.iter().cloned().partition(|f| is_setting(&r.path.join(f)));
        if !files.is_empty() {
            held.extend(out.iter().map(|f| (roots.len(), f.to_string_lossy().into_owned())));
            roots.push(RootIn { path: r.path.clone(), portable: r.portable.clone(), files });
        }
    }
    let about = archive::About {
        list: l.entry.as_ref().map(|e| e.0.clone()).unwrap_or_default(),
        console: g.emu.as_ref().map_or("", super::emu::EmuGame::console).to_string(),
        cores: l.emu.as_ref().map(super::emu::Saves::cores).unwrap_or_default(),
        store_name: g.store_name(),
        ..Default::default()
    };
    let kind = archive::Kind::Manual;
    let plan = archive::Plan { game: g.game.clone(), kind, created: now, roots, skipped: vec![] };
    Ok(Gathered { plan, about, held, whole, at: l })
}

impl Gathered {
    fn files(&self) -> impl Iterator<Item = PathBuf> {
        self.plan.roots.iter().flat_map(|r| r.files.iter().map(|f| r.path.join(f)))
    }

    /// The saves' names for the notes, by where they are.
    pub fn names(&self) -> BTreeMap<PathBuf, String> {
        let all = self.plan.roots.iter().flat_map(|r| r.files.iter().map(move |f| (r, f)));
        all.filter_map(|(r, f)| Some((r.path.join(f), named(&r.portable, f.to_str()?)))).collect()
    }

    /// One was written within the last minute.
    pub fn just_changed(&self, now: i64) -> bool {
        let times = self.files().filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.mtime()));
        times.into_iter().any(|t| (0..SETTLED).contains(&now.saturating_sub(t)))
    }

    /// Every file read. None: one couldn't be.
    pub fn here(&self) -> Option<Vec<Here>> {
        self.here_by(&mut archive::sha_file)
    }

    /// The same, with the files' checksums from `sha`.
    pub fn here_by(&self, sha: &mut dyn FnMut(&Path) -> Option<String>) -> Option<Vec<Here>> {
        let mut out = vec![];
        for r in &self.plan.roots {
            for f in &r.files {
                let path = r.path.join(f);
                let size = std::fs::symlink_metadata(&path).ok()?.len();
                out.push(Here { name: named(&r.portable, f.to_str()?), sha: sha(&path)?, size, path });
            }
        }
        Some(out)
    }
}

/// A save file's name for the notes: its folder's portable name and its own.
fn named(portable: &str, rel: &str) -> String {
    format!("{portable}/{rel}")
}

/// The state of the saves `here`.
pub fn state_of(here: &[Here]) -> State {
    State::of(here.iter().map(|h| (h.name.as_str(), h.sha.as_str(), h.size)))
}

/// The same of a backup, by the names its PC has for them: the digest is the one that PC gets.
pub fn state_in(index: &Index) -> State {
    let names = names_in(index);
    State::of(names.iter().zip(&index.files).map(|(n, f)| (n.as_str(), f.sha256.as_str(), f.size)))
}

/// The names for the notes of a backup's files, as its PC has them.
pub fn names_in(index: &Index) -> Vec<String> {
    let of = |f: &archive::FileRec| named(index.roots.get(f.root).map_or("", |r| r.portable.as_str()), &f.rel);
    index.files.iter().map(of).collect()
}

/// What this PC notes of the saves it sent (`index`), once the other PC has them.
pub fn sent(index: &Index) -> BTreeMap<String, Mine> {
    let files = names_in(index).into_iter().zip(&index.files);
    files.map(|(name, f)| (name, Mine { sha: f.sha256.clone(), both: true })).collect()
}

/// The Wine prefix at `prefix`, told apart from another made there later.
pub fn place(prefix: Option<&Path>) -> Option<String> {
    let p = prefix?;
    let m = std::fs::metadata(p.join("drive_c")).ok()?;
    // (When it was made: a number is used again once it is free. Not known on some drives.)
    let made = m.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let mark = made.map_or_else(|| m.ino().to_string(), |t| t.as_nanos().to_string());
    let id = format!("{}\n{mark}", p.display());
    Some(archive::hex(&<sha2::Sha256 as sha2::Digest>::digest(id))[..16].to_string())
}

/// Where another PC's folders are said to be, for [`super::aim`]: nowhere on this one.
const NOWHERE: &str = "/another-pc";

/// Another PC's backup, to look up where its folders are here: only what their names say counts, never where they
/// are there. None: one is named in a way no Lodestar does.
pub fn neutral(index: &Index, home: &Path) -> Option<Index> {
    let mut out = index.clone();
    for r in &mut out.roots {
        let plain = |s: &str| archive::plain_rel(s.trim_start_matches('/')).filter(|_| s.starts_with('/'));
        let under = |dir: &Path, rel: &str| match rel {
            "" => Some(dir.to_path_buf()),
            _ => Some(dir.join(plain(rel)?)),
        };
        // (An emulator's: by its core and the file's name, wherever this PC's keeps them.)
        if !index.console.is_empty() {
            let name = Path::new(&r.path).file_name().unwrap_or_default();
            r.path = Path::new(NOWHERE).join(name).to_string_lossy().into_owned();
            r.portable = String::new();
            continue;
        }
        let path = if let Some(rel) = r.portable.strip_prefix("<home>") {
            under(home, rel)?
        } else if let Some((name, rel)) = r.portable.strip_prefix('<').and_then(|s| s.split_once('>')) {
            let name = name.chars().all(|c| c.is_ascii_alphanumeric()).then_some(name)?;
            under(&Path::new(NOWHERE).join(name), rel)?
        } else {
            // (Outside its home folder and the game's: the same place here, or none.)
            Path::new("/").join(plain(&r.portable)?)
        };
        r.path = path.to_str()?.to_string();
    }
    Some(out)
}

/// Where another PC's saves may go: a folder the game saves in here now, one the list names, the player's own, or in
/// its own prefix the Windows user's folders. Not all of its prefix or install folder, as for this PC's own backups.
pub fn narrow(places: &mut Places, g: &GameInfo, env: &Env, l: &Located) {
    let mut its: Vec<PathBuf> = find::game_folders(l, env);
    its.extend(l.prefix.clone());
    its.retain(|d| !g.own.contains(d) && !l.found.roots.contains_key(d));
    places.dirs.retain(|d| !its.contains(d));
    if let Some(p) = l.prefix.as_ref().filter(|_| l.prefix_own) {
        places.dirs.push(p.join("drive_c/users"));
    }
}

/// Endings of files that are run, or loaded by something that is (lower case).
const PROGRAMS: &[&str] = &[
    "appimage", "asi", "bat", "bash", "cmd", "com", "cpl", "desktop", "dll", "drv", "elf", "exe", "fish", "hta", "jar",
    "js", "jse", "lnk", "msi", "ocx", "ps1", "py", "pyc", "reg", "run", "scr", "sh", "so", "sys", "url", "vbe", "vbs",
    "wsf", "zsh",
];

/// `name` is a program's.
pub fn is_program(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains(".so.") || n.rsplit_once('.').is_some_and(|(_, e)| PROGRAMS.contains(&e))
}

/// `start`, the first bytes of a file, are a program's: Linux', Windows' or a script's.
pub fn starts_as_program(start: &[u8]) -> bool {
    let windows = || {
        let at = start.get(0x3c..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        start.starts_with(b"MZ") && at.is_some_and(|at| start.get(at..).is_some_and(|s| s.starts_with(b"PE\0\0")))
    };
    start.starts_with(b"\x7fELF") || start.starts_with(b"#!/") || start.starts_with(b"#! ") || windows()
}

/// Keeps the start of what is written to it.
struct Start(Vec<u8>);

impl Write for Start {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let room = 4096usize.saturating_sub(self.0.len());
        self.0.extend_from_slice(&b[..b.len().min(room)]);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The first program in the backup at `zip`, by its name or what is in it.
pub fn program_in(zip: &Path, index: &Index) -> std::io::Result<Option<String>> {
    let mut reader = archive::Reader::open(zip)?;
    for f in &index.files {
        let name = f.rel.rsplit('/').next().unwrap_or(&f.rel);
        let mut start = Start(vec![]);
        if !is_program(name) {
            reader.extract(f, &mut start)?;
        }
        if is_program(name) || starts_as_program(&start.0) {
            return Ok(Some(f.rel.clone()));
        }
    }
    Ok(None)
}

/// One of the files here is a program: such a game's saves aren't sent, the other PC wouldn't take them.
pub fn any_program(files: &[Here]) -> bool {
    use std::io::Read;
    let is = |h: &Here| {
        let mut start = vec![];
        let read = archive::open_nofollow(&h.path).and_then(|f| f.take(4096).read_to_end(&mut start));
        h.path.file_name().is_some_and(|n| is_program(&n.to_string_lossy()))
            || (read.is_ok() && starts_as_program(&start))
    };
    files.iter().any(is)
}

/// `rel` in a save folder is one plain name after another, and no file Lodestar puts there itself.
pub fn plain_name(rel: &str) -> bool {
    let ours = |c: Component| c.as_os_str().to_string_lossy().starts_with(".lodestar-");
    archive::plain_rel(rel).is_some_and(|p| !p.components().any(ours))
}

#[cfg(test)]
mod tests;
