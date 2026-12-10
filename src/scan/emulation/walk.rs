//! Walking a ROM folder and grouping its files into games: playlists first (m3u, then cue / gdi
//! / ccd / mds, hiding the files they list), folder games (PS4, PS3, Wii U, extracted PSP), multi-disc
//! sets, and one game per remaining ROM file whose extension belongs to the console.
//!
//! The walk is bounded: depth ≤ [`MAX_DEPTH`] below the root, at most [`MAX_ENTRIES`] directory
//! entries per scan, hidden / BIOS / save / media folders skipped, other roots and ignored
//! folders skipped.

use super::Role;
use super::identify::{self, Probe};
use super::names;
use super::roots::{Layout, Root};
use crate::emulation::platforms::{self, Platform};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const MAX_DEPTH: u32 = 4;
pub const MAX_ENTRIES: usize = 200_000;

/// Folders that never hold games.
const SKIP_DIRS: &[&str] = &[
    "bios",
    "system",
    "firmware",
    "keys",
    "saves",
    "save",
    "savestates",
    "states",
    "screenshots",
    "cheats",
    "patches",
    "textures",
    "shaders",
    "media",
    "images",
    "videos",
    "manuals",
    "downloaded_images",
    "downloaded_media",
    "snap",
    "snaps",
    "boxart",
    "covers",
    "lost+found",
    "pc",
    // Inside game folders (PS4 sce_module / sce_sys, PS3 USRDIR, Wii U code / content / meta,
    // update / patch / DLC folders): never games of their own.
    "sce_module",
    "sce_sys",
    "usrdir",
    "code",
    "content",
    "meta",
    "update",
    "patch",
    "dlc",
    // Vita3K's system partition: vs0/app holds the Vita's own apps, laid out like games.
    "vs0",
];

/// File names that say how a game starts, not what it is called (`eboot.bin`, `default.xbe`,
/// `game.iso`, `disc.gdi` …): such a game is named after its folder.
const GENERIC_STEMS: &[&str] =
    &["eboot", "default", "game", "main", "boot", "start", "launcher", "index", "disc", "disk"];

/// Is this file stem a launch-file name rather than a title?
pub fn generic_stem(stem: &str) -> bool {
    GENERIC_STEMS.iter().any(|g| g.eq_ignore_ascii_case(stem.trim()))
}

/// Size of a PS1 BIOS dump (512 KiB): a `.bin` this size named like one is a BIOS, not a game.
const PS1_BIOS_SIZE: u64 = 512 * 1024;

/// Files that are never ROMs.
const IGNORED_EXTS: &[&str] = &[
    "sav", "srm", "eep", "fla", "mpk", "mcr", "mcd", "ps2", "state", "cht", "ips", "ups", "bps", "xdelta", "ppf",
    "aps", "txt", "nfo", "diz", "md", "pdf", "html", "htm", "jpg", "jpeg", "png", "gif", "bmp", "webp", "xml", "dat",
    "db", "ini", "cfg", "log", "sfv", "md5", "sha1", "torrent", "part", "tmp", "url", "lnk", "!qb", "h3", "tik",
    "cert", "json", "yml", "yaml", "sh", "exe", "dll", "lua",
];

const PATCH_EXTS: &[&str] = &["ips", "ups", "bps", "xdelta", "ppf", "aps"];

/// Extensions of disc images / disc playlists (a serial hit on them is trusted).
pub const DISC_EXTS: &[&str] = &[
    "iso", "bin", "img", "cue", "chd", "m3u", "gdi", "ccd", "mds", "mdf", "cso", "zso", "rvz", "wia", "gcm", "gcz",
    "wbfs", "ciso", "tgc", "wud", "wux", "wua", "pbp", "nrg", "ecm", "toc", "cdi",
];

#[derive(Clone, Debug)]
pub struct FileInfo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub mtime: i64,
}

/// One game found by the walk, before identification.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub root: usize,
    pub platform: &'static Platform,
    /// What is launched: a file, a playlist, or the game's folder.
    pub rom: PathBuf,
    /// The other files (bins, other discs, attached updates / DLC).
    pub files: Vec<PathBuf>,
    /// The file whose content identifies the game (None: folder game, probed already).
    pub probe_file: Option<FileInfo>,
    /// File names to try as database ROM names.
    pub rom_names: Vec<String>,
    pub folder_game: bool,
    /// The name it is called by when the database doesn't know it (file stem / folder name).
    pub name_src: String,
    /// Not directly in the console folder.
    pub nested: bool,
    /// The console folder it was found in (ES-DE media are per console folder).
    pub console_dir: PathBuf,
    pub size: Option<u64>,
    pub probe: Probe,
    pub role: Option<Role>,
    /// Other copies of the game, and its add-ons, listed with it (root, ROM): library entries
    /// an older scan made for them hand over to this one.
    pub copies: Vec<(usize, PathBuf)>,
    /// The updates and DLC among `files`.
    pub addons: Vec<(PathBuf, Role)>,
    /// A playlist or sheet none of whose files is there: it joins its game when the scan finds
    /// that, else it is listed with Play saying what is missing.
    pub unresolved: bool,
    /// File names its sheets list that aren't in the sheet's folder.
    pub missing: Vec<String>,
}

/// File extensions the console's emulators accept beyond the platform's own list.
pub type ExtraExts = HashMap<&'static str, HashSet<String>>;

pub fn accepts(p: &Platform, ext: &str, extra: &ExtraExts) -> bool {
    !ext.is_empty() && (p.extensions.contains(&ext) || extra.get(p.id).is_some_and(|s| s.contains(ext)))
}

pub struct Walker<'a> {
    pub entries: usize,
    pub capped: bool,
    /// Other roots and ignored folders.
    pub skip: &'a HashSet<PathBuf>,
    pub extra: &'a ExtraExts,
    pub out: Vec<Candidate>,
    root_idx: usize,
    root_path: PathBuf,
    /// The root's real folder (other roots in `skip` are real paths too).
    root_real: PathBuf,
    exclude: Vec<String>,
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Is `dir` an app folder of a PS Vita file system (`…/ux0/app/<TITLE_ID>`)? Vita3K, like the
/// Vita, keeps only installed apps there: patches go to `ux0/patch`, DLC to `ux0/addcont`.
pub fn in_vita_app_dir(dir: &Path) -> bool {
    let parent = dir.parent();
    parent.is_some_and(|p| file_name(p).eq_ignore_ascii_case("app"))
        && parent.and_then(Path::parent).is_some_and(|p| file_name(p).eq_ignore_ascii_case("ux0"))
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name.starts_with('$') || name.starts_with('＄')
}

/// Does one of a ROM folder's exclusions match this `/`-separated path relative to the folder?
/// Matched like `exclude::glob_match` (`*` = any run of characters, the whole text must match),
/// ignoring case; a pattern without `/` may also match any single part of the path
/// (`*(Beta)*` hides "ps2/Game (Beta).iso", `ps2/Unfinished/*` only that folder). The import
/// dialog and Settings use the same rule, so what they leave out is what the scan leaves out.
pub fn excluded_by(patterns: &[String], rel: &str) -> bool {
    let rel = rel.trim_matches('/').to_lowercase();
    patterns.iter().any(|pat| {
        let pat = pat.trim().trim_matches('/').to_lowercase();
        if pat.is_empty() || pat.chars().all(|c| c == '*') {
            return false;
        }
        crate::exclude::glob_match(&pat, &rel)
            || (!pat.contains('/') && rel.split('/').any(|c| crate::exclude::glob_match(&pat, c)))
    })
}

impl<'a> Walker<'a> {
    pub fn new(skip: &'a HashSet<PathBuf>, extra: &'a ExtraExts) -> Walker<'a> {
        Walker {
            entries: 0,
            capped: false,
            skip,
            extra,
            out: vec![],
            root_idx: 0,
            root_path: PathBuf::new(),
            root_real: PathBuf::new(),
            exclude: vec![],
        }
    }

    fn excluded(&self, p: &Path) -> bool {
        if self.exclude.is_empty() {
            return false;
        }
        let rel = p.strip_prefix(&self.root_path).unwrap_or(p).to_string_lossy().into_owned();
        excluded_by(&self.exclude, &rel)
    }

    /// Walk one root.
    pub fn walk_root(&mut self, idx: usize, root: &Root) {
        self.root_idx = idx;
        self.root_path = root.path.clone();
        self.root_real = root.real.clone();
        self.exclude = root.folder.as_ref().map(|f| f.exclude.clone()).unwrap_or_default();
        match root.layout {
            Layout::Platform(p) => self.walk_dir(&root.path, Some(p), 0, &root.path.clone()),
            Layout::Consoles => {
                let Some((files, dirs)) = self.list(&root.path) else { return };
                let mut others = vec![];
                let mut consoles = 0;
                for d in dirs {
                    let n = file_name(&d);
                    if self.skip_dir(&d, &n) {
                        continue;
                    }
                    if let Some(p) = platforms::by_folder_name(&n) {
                        consoles += 1;
                        self.walk_dir(&d, Some(p), 1, &d.clone());
                    } else {
                        others.push(d);
                    }
                }
                // No sub-folder is named like a console (RPCS3's dev_hdd0/game or Vita3K's
                // ux0/app added by hand): sub-folders that are games by their content
                // (PARAM.SFO + USRDIR, eboot.bin + sce_sys …) are games, one level down only.
                if consoles == 0 {
                    for d in others {
                        if let Some((f, sub)) = self.list(&d)
                            && let Some(c) = self.folder_game(&d, &f, &sub, None, &root.path)
                        {
                            self.out.push(c);
                        }
                    }
                }
                // Loose files next to the console folders: only extensions that alone say the console.
                self.group(&root.path, files, None, &root.path.clone());
            }
        }
        find_moved_files(&mut self.out);
        drop_listed_files(&mut self.out);
        // Discs in folders of their own ("Game (Disc 1)/Game (Disc 1).cue").
        merge_disc_sets(&mut self.out);
    }

    fn skip_dir(&self, d: &Path, name: &str) -> bool {
        hidden(name)
            || SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
            || self.skip.contains(d)
            || self.skip.contains(&self.real_of(d))
            || self.excluded(d)
    }

    /// `d` (below the root) as a path below the root's real folder.
    fn real_of(&self, d: &Path) -> PathBuf {
        match d.strip_prefix(&self.root_path) {
            Ok(rest) if self.root_real != self.root_path => self.root_real.join(rest),
            _ => d.to_path_buf(),
        }
    }

    fn list(&mut self, dir: &Path) -> Option<(Vec<FileInfo>, Vec<PathBuf>)> {
        if self.capped {
            return None;
        }
        let rd = std::fs::read_dir(dir).ok()?;
        let (mut files, mut dirs) = (vec![], vec![]);
        for e in rd.flatten() {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                if !self.capped {
                    log::warn!("emulation: stopped after {MAX_ENTRIES} folder entries (in {})", dir.display());
                }
                self.capped = true;
                break;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if hidden(&name) {
                continue;
            }
            let Ok(mut ft) = e.file_type() else { continue };
            let path = e.path();
            let meta = if ft.is_symlink() {
                let Ok(m) = std::fs::metadata(&path) else { continue };
                ft = m.file_type();
                Some(m)
            } else {
                None
            };
            if ft.is_dir() {
                dirs.push(path);
            } else if ft.is_file() {
                let ext = names::ext(&name);
                if IGNORED_EXTS.contains(&ext.as_str()) && !name.eq_ignore_ascii_case("meta.xml") {
                    // Keep patch files visible to the patch-kit check.
                    if PATCH_EXTS.contains(&ext.as_str()) {
                        files.push(FileInfo { path, name, size: 0, mtime: 0 });
                    }
                    continue;
                }
                let Some(m) = meta.or_else(|| e.metadata().ok()) else { continue };
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as i64)
                    .unwrap_or(0);
                files.push(FileInfo { path, name, size: m.len(), mtime });
            }
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        dirs.sort();
        Some((files, dirs))
    }

    fn walk_dir(&mut self, dir: &Path, plat: Option<&'static Platform>, depth: u32, console_dir: &Path) {
        let Some((files, dirs)) = self.list(dir) else { return };
        if depth > 0
            && dir != console_dir
            && let Some(c) = self.folder_game(dir, &files, &dirs, plat, console_dir)
        {
            self.out.push(c);
            return;
        }
        // A ROM-hack patch kit (patch files next to a copy of the original ROM): not games,
        // except a ROM named like the patch or the folder (the patched result kept with its
        // patch: "Radical Red/Radical Red.gba" + "Radical Red.ups").
        if dir != console_dir && files.iter().any(|f| PATCH_EXTS.contains(&names::ext(&f.name).as_str())) {
            let keys: HashSet<String> = files
                .iter()
                .filter(|f| PATCH_EXTS.contains(&names::ext(&f.name).as_str()))
                .map(|f| names::key(names::stem(&f.name)))
                .chain(std::iter::once(names::key(&file_name(dir))))
                .collect();
            let kept: Vec<FileInfo> = files
                .into_iter()
                .filter(|f| {
                    !PATCH_EXTS.contains(&names::ext(&f.name).as_str())
                        && keys.contains(&names::key(names::stem(&f.name)))
                })
                .collect();
            self.group(dir, kept, plat, console_dir);
            return;
        }
        for d in dirs {
            let n = file_name(&d);
            if self.skip_dir(&d, &n) || depth + 1 > MAX_DEPTH {
                continue;
            }
            let before = self.out.len();
            self.walk_dir(&d, plat, depth + 1, console_dir);
            // A folder holding exactly one game (Name/Name.cue + Name.bin) is named after the
            // folder, unless the folder is named only for a disc ("CD1") or the game is a cue
            // whose files are all missing (it isn't the folder's game; it joins its own). A disc
            // set named as in a dump set ("Game (Europe) (Disc 1)") keeps that title.
            let disc_only = names::is_disc_tag(n.trim());
            if self.out.len() == before + 1
                && !disc_only
                && !self.out[before].folder_game
                && !self.out[before].unresolved
                && self.out[before].rom.parent() == Some(d.as_path())
            {
                let g = &mut self.out[before];
                let numbered = names::disc(&g.name_src).is_some() && !names::has_region_tag(&g.name_src);
                if names::key(&g.name_src) == names::key(&n) || numbered {
                    g.name_src = n;
                }
            }
        }
        self.group(dir, files, plat, console_dir);
    }

    /// PS4 and installed Vita game folders, PS3 disc / HDD folders, Wii U (extracted or NUS) and extracted PSP games.
    fn folder_game(
        &self,
        dir: &Path,
        files: &[FileInfo],
        dirs: &[PathBuf],
        plat: Option<&'static Platform>,
        console_dir: &Path,
    ) -> Option<Candidate> {
        let has_dir = |n: &str| dirs.iter().any(|d| file_name(d).eq_ignore_ascii_case(n));
        let file = |n: &str| files.iter().find(|f| f.name.eq_ignore_ascii_case(n));
        let pick = |id: &str| platforms::by_id(id).or(plat.filter(|p| p.folder_games && p.id == id));
        let mut probe = Probe::default();
        let platform;
        let sce_sfo = || {
            let sys = dirs.iter().find(|d| file_name(d).eq_ignore_ascii_case("sce_sys"))?;
            std::fs::read_dir(sys)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| file_name(p).eq_ignore_ascii_case("param.sfo"))
        };
        if file("eboot.bin").is_some()
            && let Some(sfo) = sce_sfo()
        {
            // PS4 (shadPS4) or an installed PS Vita app (Vita3K's ux0/app/<TITLE_ID>): both are
            // <folder>/eboot.bin + sce_sys/param.sfo; updates are CATEGORY "gp" (often a
            // "-UPDATE" / "-patch" folder next to the game).
            let v = identify::sfo_file(&sfo);
            let vita = identify::sfo_is_vita(&v);
            platform = pick(if vita { "sony_vita" } else { "sony_playstation4" })?;
            probe.serial = v.get("TITLE_ID").cloned().filter(|s| !s.trim().is_empty());
            probe.title = v.get("TITLE").map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
            let lower = file_name(dir).to_ascii_lowercase();
            let cat = v.get("CATEGORY").map(|c| c.trim().to_ascii_lowercase()).unwrap_or_default();
            // A Vita app Vita3K has installed is the game, whatever its param.sfo says: an
            // installed game whose update is installed too carries the update's ("gp").
            let installed_app = vita && in_vita_app_dir(dir);
            if vita {
                probe.category = Some(cat.clone()).filter(|c| !c.is_empty());
            }
            let patch_name = lower.ends_with("-update") || lower.ends_with("-patch") || lower.ends_with("_update");
            probe.role = match cat.as_str() {
                _ if installed_app => None,
                "gp" => Some(Role::Update),
                _ if patch_name => Some(Role::Update),
                "ac" => Some(Role::Dlc),
                _ => None,
            };
        } else if has_dir("PS3_GAME") && dir.join("PS3_GAME/PARAM.SFO").is_file()
            || file("PARAM.SFO").is_some() && has_dir("USRDIR")
        {
            platform = pick("sony_playstation3")?;
            let sfo = if has_dir("PS3_GAME") { dir.join("PS3_GAME/PARAM.SFO") } else { dir.join("PARAM.SFO") };
            let v = identify::sfo_file(&sfo);
            probe.serial = v.get("TITLE_ID").cloned();
            probe.title = v.get("TITLE").cloned();
            if v.get("CATEGORY").is_some_and(|c| c == "GD") {
                probe.role = Some(Role::Update);
            }
        } else if has_dir("code") && has_dir("content") && has_dir("meta") {
            platform = pick("nintendo_wiiu")?;
            probe = identify::wiiu_meta(&dir.join("meta/meta.xml"));
        } else if let Some(tmd) = files.iter().find(|f| {
            let l = f.name.to_ascii_lowercase();
            l == "title.tmd"
                || l.strip_prefix("tmd.").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        }) {
            platform = pick("nintendo_wiiu")?;
            if let Some((id, role)) = identify::wiiu_tmd(&tmd.path) {
                probe.title_id = Some(id);
                probe.role = role;
            }
        } else if has_dir("PSP_GAME") || file("EBOOT.PBP").is_some() && plat.is_none_or(|p| p.id == "sony_psp") {
            platform = pick("sony_psp")?;
            if has_dir("PSP_GAME") {
                let v = identify::sfo_file(&dir.join("PSP_GAME/PARAM.SFO"));
                probe.serial = v.get("DISC_ID").map(|s| identify::dash_serial(s));
                probe.title = v.get("TITLE").cloned();
            } else if let Some(f) = file("EBOOT.PBP") {
                probe = identify::probe_file(&f.path, f.size);
            }
        } else {
            return None;
        }
        let name = file_name(dir);
        Some(Candidate {
            root: self.root_idx,
            platform,
            rom: dir.to_path_buf(),
            files: vec![],
            probe_file: None,
            rom_names: vec![],
            folder_game: true,
            role: probe.role.or_else(|| names::addon_tag(&name)),
            name_src: name,
            nested: dir.parent() != Some(console_dir),
            console_dir: console_dir.to_path_buf(),
            size: None,
            probe,
            copies: vec![],
            addons: vec![],
            unresolved: false,
            missing: vec![],
        })
    }

    /// The files of a folder that can be (part of) a game: no BIOS dumps, ignored kinds or
    /// files the user excluded.
    fn game_files(&self, files: Vec<FileInfo>) -> Vec<FileInfo> {
        files
            .into_iter()
            .filter(|f| {
                let ext = names::ext(&f.name);
                let lower = f.name.to_ascii_lowercase();
                let bios = lower.contains("[bios]")
                    || ext == "bin"
                        && f.size == PS1_BIOS_SIZE
                        && ["scph", "ps-", "psx", "psone", "ps1"].iter().any(|p| lower.starts_with(p));
                !IGNORED_EXTS.contains(&ext.as_str()) && !bios && !self.excluded(&f.path)
            })
            .collect()
    }

    /// Group a folder's files into games.
    fn group(&mut self, dir: &Path, files: Vec<FileInfo>, plat: Option<&'static Platform>, console_dir: &Path) {
        let files = self.game_files(files);
        let by_name: HashMap<String, usize> =
            files.iter().enumerate().map(|(i, f)| (f.name.to_lowercase(), i)).collect();
        let mut used = vec![false; files.len()];
        let mut found: Vec<Candidate> = vec![];
        // Files an m3u lists in sub-folders (already walked): their games are the m3u's.
        let mut listed_elsewhere: HashSet<PathBuf> = HashSet::new();
        let names_here: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        let resolve = |n: &Named| -> Option<PathBuf> {
            let rel = n.text.trim().replace('\\', "/");
            if rel.is_empty() {
                return None;
            }
            if rel.contains('/') {
                let p = joined(dir, &rel);
                return p.exists().then_some(p);
            }
            find_named(&rel, n.sheet_stem, n.first, &names_here).map(|i| files[i].path.clone())
        };
        let mark = |used: &mut Vec<bool>, p: &Path| {
            if p.parent() == Some(dir)
                && let Some(&i) = by_name.get(&file_name(p).to_lowercase())
            {
                used[i] = true;
            }
        };
        // Playlists: m3u first, then the sheets (cue / gdi / ccd / mds).
        for pass in [&["m3u"][..], &["cue", "gdi", "ccd", "mds"][..]] {
            for i in 0..files.len() {
                let ext = names::ext(&files[i].name);
                if used[i] || !pass.contains(&ext.as_str()) {
                    continue;
                }
                used[i] = true;
                let mut children: Vec<PathBuf> = vec![];
                let mut data: Option<PathBuf> = None;
                let refs = sheet_refs(&files[i].path, &ext, &resolve);
                let unresolved = refs.found.is_empty() && !refs.missing.is_empty();
                for (child, is_data) in refs.found {
                    if children.contains(&child) {
                        continue;
                    }
                    mark(&mut used, &child);
                    if is_data && data.is_none() && ext != "m3u" {
                        data = Some(child.clone());
                    }
                    children.push(child.clone());
                    let cext = names::ext(&file_name(&child));
                    // An m3u that lists sheets: hide (and keep) the sheets' files too.
                    if ext == "m3u" && ["cue", "gdi", "ccd", "mds"].contains(&cext.as_str()) {
                        let cdir = child.parent().unwrap_or(dir).to_path_buf();
                        let sub = |n: &Named| -> Option<PathBuf> {
                            if cdir == dir { resolve(n) } else { find_in_folder(&cdir, n) }
                        };
                        for (gc, gdata) in sheet_refs(&child, &cext, &sub).found {
                            mark(&mut used, &gc);
                            if gdata && data.is_none() {
                                data = Some(gc.clone());
                            }
                            if !children.contains(&gc) {
                                children.push(gc);
                            }
                        }
                    } else if ext == "m3u" && data.is_none() {
                        data = Some(child.clone());
                    }
                }
                if ext == "m3u" {
                    listed_elsewhere.extend(children.iter().filter(|c| c.parent() != Some(dir)).cloned());
                }
                let lead = &files[i];
                let probe_path = data.clone().unwrap_or_else(|| lead.path.clone());
                let mut c = self.candidate(dir, lead, children, Some(probe_path), plat, console_dir, &files);
                // An older scan that didn't find them by these names listed them on their own.
                c.copies = c.files.iter().map(|f| (self.root_idx, f.clone())).collect();
                c.unresolved = unresolved;
                if ext != "m3u" {
                    c.missing = refs.missing.into_iter().filter(|n| !n.contains(['/', '\\'])).collect();
                }
                found.push(c);
            }
        }
        if !listed_elsewhere.is_empty() {
            self.out.retain(|c| !listed_elsewhere.contains(&c.rom));
        }
        for (i, f) in files.iter().enumerate() {
            if !used[i] && !PATCH_EXTS.contains(&names::ext(&f.name).as_str()) {
                found.push(self.candidate(dir, f, vec![], Some(f.path.clone()), plat, console_dir, &files));
            }
        }
        // Console per game: the folder's console when it takes the extension, else the one the
        // extension alone stands for (a stray .z64 in gc/ is an N64 game), else not a game.
        let mut games: Vec<Candidate> = found
            .into_iter()
            .filter_map(|mut c| {
                let ext = names::ext(&file_name(&c.rom));
                let p = match plat {
                    Some(p) if accepts(p, &ext, self.extra) => Some(p),
                    _ => platforms::by_unique_extension(&ext),
                }?;
                c.platform = p;
                Some(c)
            })
            .collect();
        merge_disc_sets(&mut games);
        self.out.extend(games);
    }

    #[allow(clippy::too_many_arguments)]
    fn candidate(
        &self,
        dir: &Path,
        lead: &FileInfo,
        children: Vec<PathBuf>,
        probe: Option<PathBuf>,
        plat: Option<&'static Platform>,
        console_dir: &Path,
        files: &[FileInfo],
    ) -> Candidate {
        let info = |p: &Path| files.iter().find(|f| f.path == p).cloned().or_else(|| file_info(p));
        let size: u64 = lead.size + children.iter().filter_map(|c| info(c)).map(|f| f.size).sum::<u64>();
        let mut rom_names = vec![lead.name.clone()];
        rom_names.extend(children.iter().map(|c| file_name(c)));
        let mut stem = names::stem(&lead.name).to_string();
        // "eboot.bin", "default.xbe", "game.iso" (and its "disc2.iso"): the folder says what it is.
        if dir != console_dir
            && let Some(folder) = dir.file_name().map(|f| f.to_string_lossy())
        {
            if names::is_disc_tag(folder.trim()) && names::disc(&stem).is_none() {
                // "Game (USA)/CD2/game.cue": disc 2 of the game the folder above names.
                let n = names::disc_folder(&folder).unwrap_or(1);
                let title = match dir.parent().filter(|up| *up != console_dir).map(file_name) {
                    Some(up) if generic_stem(&stem) || names::key(&up) == names::key(&stem) => up,
                    _ => stem,
                };
                stem = format!("{title} (Disc {n})");
            } else if generic_stem(&stem) {
                stem = folder.into_owned();
            } else if let Some(n) = names::disc_only(&stem) {
                stem = format!("{folder} (Disc {n})");
            }
        }
        Candidate {
            root: self.root_idx,
            platform: plat.unwrap_or(&platforms::all()[0]),
            rom: lead.path.clone(),
            files: children,
            probe_file: probe.as_deref().and_then(info),
            rom_names,
            folder_game: false,
            role: names::addon_tag(&stem),
            name_src: stem,
            nested: dir != console_dir,
            console_dir: console_dir.to_path_buf(),
            size: Some(size),
            probe: Probe::default(),
            copies: vec![],
            addons: vec![],
            unresolved: false,
            missing: vec![],
        }
    }
}

fn file_info(p: &Path) -> Option<FileInfo> {
    let m = std::fs::metadata(p).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64;
    Some(FileInfo { path: p.to_path_buf(), name: file_name(p), size: m.len(), mtime })
}

/// One file name a playlist / sheet line gives, with what is needed to find it leniently.
pub struct Named<'a> {
    pub text: &'a str,
    /// The sheet's own file name without its extension.
    pub sheet_stem: &'a str,
    /// The sheet's first file (a renamed bin is looked for by the sheet's name only for it).
    pub first: bool,
}

/// What a playlist / sheet lists: the files found, with "is a data track" (the serial
/// source), and the names of those that aren't there.
#[derive(Default)]
pub struct Refs {
    pub found: Vec<(PathBuf, bool)>,
    pub missing: Vec<String>,
}

/// The file of `names` (a folder's file names) a sheet's line names: the exact name, else the
/// name in another case, else the one file that differs from it only in its track tag
/// ("(Track 1)" or none, "(Track 2)" or "(Track 02)"), else, for the sheet's first file, the
/// one file named like the sheet itself (a renamed bin whose cue still names the old file:
/// DuckStation finds it that way too).
pub fn find_named(named: &str, sheet_stem: &str, first: bool, names: &[&str]) -> Option<usize> {
    if let Some(i) = names.iter().position(|n| *n == named) {
        return Some(i);
    }
    let lower = named.to_lowercase();
    if let Some(i) = names.iter().position(|n| n.to_lowercase() == lower) {
        return Some(i);
    }
    let ext = names::ext(named);
    let only = |keep: &dyn Fn(&str) -> bool| -> Option<usize> {
        let mut hits = names.iter().enumerate().filter(|(_, n)| names::ext(n) == ext && keep(n)).map(|(i, _)| i);
        let first_hit = hits.next()?;
        hits.next().is_none().then_some(first_hit)
    };
    let bare = track_key(names::stem(named));
    if let Some(i) = only(&|n| track_key(names::stem(n)) == bare) {
        return Some(i);
    }
    let sheet = sheet_stem.to_lowercase();
    if first { only(&|n| names::stem(n).to_lowercase() == sheet) } else { None }
}

/// A file stem lower-case, with the track number of a "(Track N)" tag at its end written
/// without leading zeros, and "(Track 1)" taken out (a one-track disc's bin often has none).
fn track_key(stem: &str) -> String {
    let lower = stem.trim().to_lowercase();
    let Some((rest, tag)) = lower.rsplit_once("(track ") else { return lower };
    let Some(n) = tag.strip_suffix(')').and_then(|n| n.parse::<u32>().ok()) else { return lower };
    let rest = rest.trim_end();
    if n == 1 { rest.to_string() } else { format!("{rest} (track {n})") }
}

/// `dir` joined with a sheet's relative path, "../" and "./" taken out (so the file is known by
/// the same path as when its own folder is walked).
pub fn joined(dir: &Path, rel: &str) -> PathBuf {
    let mut out = dir.to_path_buf();
    for part in Path::new(rel).components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// [`find_named`] in a folder on disk (a sheet outside the folder being grouped).
fn find_in_folder(dir: &Path, n: &Named) -> Option<PathBuf> {
    let rel = n.text.trim().replace('\\', "/");
    if rel.is_empty() {
        return None;
    }
    if rel.contains('/') {
        let p = joined(dir, &rel);
        return p.exists().then_some(p);
    }
    let listed: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let names: Vec<&str> = listed.iter().map(String::as_str).collect();
    find_named(&rel, n.sheet_stem, n.first, &names).map(|i| dir.join(&listed[i]))
}

/// The files a playlist or cue / gdi sheet on disk names, each with the file found for it the
/// way a scan finds it (None: not there). For launching and for the ROM files list.
pub fn sheet_files(sheet: &Path) -> Vec<(String, Option<PathBuf>)> {
    let ext = names::ext(&file_name(sheet));
    if !["m3u", "cue", "gdi"].contains(&ext.as_str()) {
        return vec![];
    }
    let dir = sheet.parent().unwrap_or(Path::new("/"));
    let seen = std::cell::RefCell::new(vec![]);
    sheet_refs(sheet, &ext, &|n: &Named| {
        let found = find_in_folder(dir, n);
        seen.borrow_mut().push((n.text.trim().to_string(), found.clone()));
        found
    });
    seen.into_inner()
}

/// What follows `FILE` on a cue sheet's line (after a space or a tab, as emulators read it).
pub fn cue_file_line(line: &str) -> Option<&str> {
    let rest = line.get(4..).filter(|_| line[..4].eq_ignore_ascii_case("FILE"))?;
    rest.starts_with(char::is_whitespace).then(|| rest.trim_start())
}

/// Files a playlist / cue sheet lists (see [`Refs`]).
fn sheet_refs(path: &Path, ext: &str, resolve: &dyn Fn(&Named) -> Option<PathBuf>) -> Refs {
    let Ok(text) = crate::scan::util::read_text(path) else { return Refs::default() };
    if text.len() > 256 * 1024 {
        return Refs::default();
    }
    let text = text.trim_start_matches('\u{feff}');
    let sheet_stem = names::stem(&file_name(path)).to_string();
    let mut out = Refs::default();
    let mut look = |text: &str, first: bool| -> Option<PathBuf> {
        let found = resolve(&Named { text, sheet_stem: &sheet_stem, first });
        if found.is_none() && !text.trim().is_empty() {
            out.missing.push(text.trim().to_string());
        }
        found
    };
    let mut found: Vec<(PathBuf, bool)> = vec![];
    match ext {
        "m3u" => {
            for l in text.lines().map(|l| l.trim().trim_start_matches('\u{feff}')) {
                if l.is_empty() || l.starts_with('#') {
                    continue;
                }
                match look(l, false) {
                    Some(p) => found.push((p, true)),
                    None => log::info!("emulation: {} lists a missing file {l}", path.display()),
                }
            }
        }
        "cue" => {
            let mut current: Option<usize> = None;
            let mut files = 0;
            for l in text.lines().map(str::trim) {
                let upper = l.to_ascii_uppercase();
                if let Some(raw) = cue_file_line(l) {
                    let name = if let Some(q) = raw.strip_prefix('"') {
                        q.split('"').next().unwrap_or("")
                    } else {
                        raw.rsplit_once(char::is_whitespace).map(|(n, _)| n.trim_end()).unwrap_or(raw)
                    };
                    current = look(name, files == 0).map(|p| {
                        found.push((p, false));
                        found.len() - 1
                    });
                    files += 1;
                } else if upper.starts_with("TRACK ")
                    && upper.contains("MODE")
                    && let Some(i) = current
                    && !found.iter().any(|(_, d)| *d)
                {
                    found[i].1 = true;
                }
            }
        }
        "gdi" => {
            for l in text.lines().skip(1) {
                let parts = shell_words(l);
                if parts.len() >= 5
                    && let Some(p) = look(&parts[4], false)
                {
                    let data = parts[2] == "4";
                    let first_data = data && !found.iter().any(|(_, d)| *d);
                    found.push((p, first_data));
                }
            }
        }
        _ => {}
    }
    // ccd / mds: their companions share the stem.
    if ext == "ccd" || ext == "mds" {
        let comps: &[&str] = if ext == "ccd" { &["img", "sub"] } else { &["mdf"] };
        for (i, c) in comps.iter().enumerate() {
            if let Some(p) =
                resolve(&Named { text: &format!("{sheet_stem}.{c}"), sheet_stem: &sheet_stem, first: false })
            {
                found.push((p, i == 0));
            }
        }
    }
    out.found = found;
    out
}

fn shell_words(l: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    for c in l.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn is_disc(c: &Candidate) -> bool {
    c.folder_game || DISC_EXTS.contains(&names::ext(&file_name(&c.rom)).as_str())
}

/// Multi-disc sets without an m3u become one game, led by its first disc: "(Disc 1)" (or the
/// one file without a disc number) + "(Disc 2)" … with the same title and the same release
/// (region, version …). Other tags may differ ("Gran Turismo 2 (Gran Turismo Mode) (Disc 1)" +
/// "(Arcade Mode) (Disc 2)") as long as the disc numbers do; else only discs with all the same
/// tags. A version on only some discs ("(Disc 1) (Rev 1)" + "(Disc 2)") is one release too. The discs are in one folder, or each in a folder of its own next to the others. A
/// sheet whose files are all missing joins the game with a disc of its title and release (in
/// its folder, else the only one in the console's folder) instead of being a broken game of its
/// own.
fn merge_disc_sets(games: &mut Vec<Candidate>) {
    let set_key = |g: &Candidate| (g.platform.id, set_dir(g).to_path_buf(), names::disc_set_key(&g.name_src));
    let mut loose: HashMap<(&str, PathBuf, String), Vec<usize>> = HashMap::new();
    let mut untagged: HashMap<(&str, PathBuf, String), Vec<usize>> = HashMap::new();
    for (i, g) in games.iter().enumerate() {
        if !g.unresolved && names::ext(&file_name(&g.rom)) != "m3u" {
            match names::disc(&g.name_src) {
                Some(_) => loose.entry(set_key(g)).or_default().push(i),
                None if !g.folder_game => untagged.entry(set_key(g)).or_default().push(i),
                None => {}
            }
        }
    }
    // Disc 1 is often named without its number ("Game (USA).iso" + "Game (USA) (Disc 2).iso").
    let disc_no = |g: &Candidate| names::disc(&g.name_src).unwrap_or(1);
    for (k, idx) in loose.iter_mut() {
        if let Some([first]) = untagged.get(k).map(Vec::as_slice)
            && !idx.iter().any(|&i| disc_no(&games[i]) == 1)
        {
            idx.push(*first);
        }
    }
    let mut sets: Vec<Vec<usize>> = vec![];
    for idx in loose.into_values().filter(|v| v.len() > 1) {
        let mut nums: Vec<u32> = idx.iter().map(|&i| disc_no(&games[i])).collect();
        nums.sort_unstable();
        nums.dedup();
        if nums.len() == idx.len() {
            sets.push(idx);
            continue;
        }
        let mut strict: HashMap<String, Vec<usize>> = HashMap::new();
        for i in idx {
            strict.entry(names::disc_group_key(&games[i].name_src)).or_default().push(i);
        }
        sets.extend(strict.into_values().filter(|v| v.len() > 1));
    }
    let mut drop = vec![false; games.len()];
    for idx in sets {
        join_set(games, &mut drop, idx);
    }
    // Discs in folders named for the game and the disc ("FF7 (Disc 1)", "FF7 (Disc 2)") whose
    // files are named differently are one set when their numbers differ and their releases don't.
    let mut by_folder: HashMap<(&str, PathBuf, String), Vec<usize>> = HashMap::new();
    for (i, g) in games.iter().enumerate() {
        let dir = g.rom.parent().unwrap_or(Path::new("/"));
        let title = names::disc_set_key(&file_name(dir));
        if !drop[i]
            && !g.unresolved
            && set_dir(g) != dir
            && !title.starts_with('|')
            && names::ext(&file_name(&g.rom)) != "m3u"
        {
            by_folder.entry((g.platform.id, set_dir(g).to_path_buf(), title)).or_default().push(i);
        }
    }
    for idx in by_folder.into_values().filter(|v| v.len() > 1) {
        let numbers: Vec<HashSet<u32>> = idx.iter().map(|&i| disc_numbers(&games[i])).collect();
        let releases: HashSet<String> = idx
            .iter()
            .flat_map(|&i| disc_names(&games[i]))
            .filter_map(|n| names::disc_set_key(&n).split_once('|').map(|(_, r)| r.to_string()))
            .filter(|r| !r.is_empty())
            .collect();
        let apart =
            numbers.iter().map(HashSet::len).sum::<usize>() == numbers.iter().flatten().collect::<HashSet<_>>().len();
        if apart && releases.len() <= 1 {
            join_set(games, &mut drop, idx);
        }
    }
    for i in 0..games.len() {
        if !games[i].unresolved || drop[i] {
            continue;
        }
        // A game with a disc of the sheet's title and release: in the same folder, else the one
        // such game anywhere in the console's folder (a stray copy of a cue next to, in or
        // beside the game's folder).
        let release = names::disc_release_key(&games[i].name_src);
        let joins = |j: usize| {
            !drop[j]
                && !games[j].unresolved
                && !games[j].folder_game
                && games[j].platform.id == games[i].platform.id
                && disc_names(&games[j]).any(|n| names::disc_release_key(&n) == release)
        };
        let elsewhere: Vec<usize> =
            (0..games.len()).filter(|&j| joins(j) && games[j].console_dir == games[i].console_dir).collect();
        let to =
            (0..games.len()).find(|&j| joins(j) && set_dir(&games[j]) == set_dir(&games[i])).or(match elsewhere[..] {
                [j] => Some(j),
                _ => None,
            });
        if let Some(j) = to {
            join(games, j, i);
            drop[i] = true;
        }
    }
    let mut k = 0;
    games.retain(|_| {
        k += 1;
        !drop[k - 1]
    });
}

/// The games `idx` become one, led by its lowest disc.
fn join_set(games: &mut [Candidate], drop: &mut [bool], mut idx: Vec<usize>) {
    idx.sort_by_key(|&i| own_disc(&games[i]));
    for &i in &idx[1..] {
        join(games, idx[0], i);
        drop[i] = true;
    }
}

/// The disc number in a game's name, else in its file's or folder's (1 without one).
fn own_disc(g: &Candidate) -> u32 {
    names::disc(&g.name_src).or_else(|| names::disc_of(&g.rom)).unwrap_or(1)
}

/// The numbers of the discs game `g` is made of.
fn disc_numbers(g: &Candidate) -> HashSet<u32> {
    std::iter::once(own_disc(g)).chain(g.copies.iter().filter_map(|(_, p)| names::disc_of(p))).collect()
}

/// The names of the discs game `g` is made of: its own and those of the files that joined it.
fn disc_names(g: &Candidate) -> impl Iterator<Item = String> + '_ {
    std::iter::once(g.name_src.clone()).chain(g.copies.iter().map(|(_, p)| names::stem(&file_name(p)).to_string()))
}

/// The folder a disc set is in: the disc's folder, or the one above it when the disc has a
/// folder of its own.
fn set_dir(g: &Candidate) -> &Path {
    let dir = g.rom.parent().unwrap_or(Path::new("/"));
    match dir.parent() {
        Some(up) if g.nested && !g.folder_game && names::disc_folder(&file_name(dir)).is_some() => up,
        _ => dir,
    }
}

/// Game `i`'s files go to game `to`; the library entry an older scan made for `i` hands over.
fn join(games: &mut [Candidate], to: usize, i: usize) {
    let (root, rom, files, size, copies, missing) = {
        let g = &games[i];
        (g.root, g.rom.clone(), g.files.clone(), g.size, g.copies.clone(), g.missing.clone())
    };
    let g = &mut games[to];
    for f in std::iter::once(rom.clone()).chain(files) {
        if f != g.rom && !g.files.contains(&f) {
            g.files.push(f);
        }
    }
    g.missing.extend(missing);
    g.size = g.size.zip(size).map(|(a, b)| a + b);
    g.copies.push((root, rom));
    g.copies.extend(copies);
}

/// A file a sheet names that isn't in the sheet's folder: the one file of that name (in any
/// case) found as a game of its own elsewhere in the console's folder. It goes with the
/// sheet's game, and [`drop_listed_files`] then folds its entry in.
fn find_moved_files(games: &mut [Candidate]) {
    let mut by_name: HashMap<(PathBuf, String), Vec<PathBuf>> = HashMap::new();
    for g in games.iter().filter(|g| !g.folder_game && g.files.is_empty()) {
        by_name.entry((g.console_dir.clone(), file_name(&g.rom).to_lowercase())).or_default().push(g.rom.clone());
    }
    for g in games.iter_mut() {
        for name in std::mem::take(&mut g.missing) {
            let Some([found]) = by_name.get(&(g.console_dir.clone(), name.to_lowercase())).map(Vec::as_slice) else {
                continue;
            };
            if *found == g.rom || g.files.contains(found) {
                continue;
            }
            let info = file_info(found);
            if g.unresolved {
                g.unresolved = false;
                g.probe_file.clone_from(&info);
            }
            g.files.push(found.clone());
            g.size = g.size.zip(info.map(|f| f.size)).map(|(a, b)| a + b);
        }
    }
}

/// A file another game lists (a bin its cue in another folder names) is not a game of its own.
fn drop_listed_files(games: &mut Vec<Candidate>) {
    let owner: HashMap<&Path, usize> =
        games.iter().enumerate().flat_map(|(i, g)| g.files.iter().map(move |f| (f.as_path(), i))).collect();
    let moves: Vec<(usize, usize)> = games
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.folder_game)
        .filter_map(|(i, g)| owner.get(g.rom.as_path()).filter(|&&j| j != i).map(|&j| (j, i)))
        .collect();
    if moves.is_empty() {
        return;
    }
    let mut drop = vec![false; games.len()];
    for (to, i) in moves {
        if drop[to] {
            continue;
        }
        let (root, rom, copies) = (games[i].root, games[i].rom.clone(), games[i].copies.clone());
        let g = &mut games[to];
        g.copies.push((root, rom));
        g.copies.extend(copies);
        drop[i] = true;
    }
    let mut k = 0;
    games.retain(|_| {
        k += 1;
        !drop[k - 1]
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_globs() {
        let p = |x: &str| vec![x.to_string()];
        assert!(excluded_by(&p("*.txt"), "a.TXT"));
        assert!(excluded_by(&p("hacks/*"), "hacks/x.gba"));
        assert!(!excluded_by(&p("*.gba"), "x.gb"));
    }
}
