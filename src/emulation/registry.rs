//! The emulation state published process-wide (emulators found + the `[emulation]` config) and
//! building an emulated game's launch command from it. `launch::resolve` calls [`spec_for`] on
//! every resolve, so nothing here touches the filesystem except [`refresh`] — the few facts a
//! command needs from the disk (is the ROM a folder, which file inside a folder game starts it,
//! the tracks a cue sheet lists, a Flatpak's permissions) are looked up once and cached until
//! the next refresh.
//!
//! Choosing an emulator for a game: the game's own choice (Edit → Installation) > the ROM
//! folder's > Settings → Emulation's per-console choice > the best one found: emulators the user
//! added first, then the built-in preference order (`defs::for_platform`: standalone emulators
//! first, except for the consoles where RetroArch is the usual choice), then how each was
//! installed (Flatpak, program, AppImage, Steam), then profile order. A profile that opens the
//! ROM's file type wins over one that only opens the tracks of its cue sheet (PCSX2 + .cue).
//! An AppImage that isn't allowed to run yet (`Emulator::blocked`) is never chosen.
//!
//! The disk facts are cached per path and never looked up again on the UI thread once known:
//! [`refresh`] re-reads every cached path on its own (background) thread and swaps the results
//! in, and [`warm`] (called after a refresh with the library's emulated games) fills them for
//! games not seen yet.

use super::detect::{self, Emulator, InstallKind, Profile};
use crate::config::{EmulationConfig, RomFolder};
use crate::model::{EmuRef, Game, LaunchSpec};
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Emulators found plus the settings, as of the last [`refresh`].
#[derive(Clone, Debug)]
pub struct Registry {
    pub emulators: Vec<Emulator>,
    pub config: EmulationConfig,
    pub home: PathBuf,
}

impl Registry {
    pub fn emulator(&self, id: &str) -> Option<&Emulator> {
        self.emulators.iter().find(|e| e.id == id)
    }

    /// The ROM folder root a path is in (configured folders, then roots the scanner noted).
    pub fn root_of(&self, folder: &str, path: &Path) -> Option<PathBuf> {
        if let Some(f) = self.config.rom_folders.get(folder)
            && path.starts_with(&f.path)
        {
            return Some(f.path.clone());
        }
        if let Some(p) = ROOTS.read().as_ref().and_then(|m| m.get(folder))
            && path.starts_with(p)
        {
            return Some(p.clone());
        }
        self.config.rom_folders.values().map(|f| &f.path).find(|p| path.starts_with(p)).cloned()
    }
}

static CURRENT: RwLock<Option<Arc<Registry>>> = RwLock::new(None);

/// Replace the published registry.
pub fn publish(reg: Registry) {
    *CURRENT.write() = Some(Arc::new(reg));
}

/// The published registry (None until the first publish: tests, early startup).
pub fn current() -> Option<Arc<Registry>> {
    CURRENT.read().clone()
}

/// Detect emulators and publish the result with `ctx.emulation`. Touches the filesystem: call
/// from a background thread (or headless). When refreshes overlap, the one that started last
/// wins. Detects again (the detection cache and the launch-file cache are dropped).
pub fn refresh(ctx: &crate::scan::ScanContext) {
    static STARTED: AtomicU64 = AtomicU64::new(0);
    static PUBLISHED: parking_lot::Mutex<u64> = parking_lot::Mutex::new(0);
    let ticket = STARTED.fetch_add(1, Ordering::SeqCst) + 1;
    let (reg, suggested) = look(ctx);
    let mut last = PUBLISHED.lock();
    if ticket > *last {
        *last = ticket;
        *SUGGESTED.write() = suggested;
        publish(reg);
    }
}

/// What [`refresh`] publishes: the registry, and the emulator folders to suggest.
fn look(ctx: &crate::scan::ScanContext) -> (Registry, Vec<PathBuf>) {
    detect::invalidate();
    rewarm_facts();
    note_remembered_roots(ctx);
    let roots = detect::ProbeRoots::system(&ctx.home);
    if !ctx.emulation.emulator_dirs_checked {
        let keep = detect::dirs_to_migrate(&ctx.emulation, &roots);
        log::info!("emulation: emulator folders kept from before: {keep:?} (drives {:?})", roots.drives);
        *MIGRATION.lock() = Some(keep);
    }
    let suggested = detect::suggested_dirs(&ctx.emulation, &roots);
    let emulators = super::detect::detect(ctx);
    (Registry { emulators, config: ctx.emulation.clone(), home: ctx.home.clone() }, suggested)
}

/// Folders named "Emulators" on the drives to offer as emulator folders (`detect::suggested_dirs`),
/// as of the last [`refresh`].
static SUGGESTED: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// The one-time check's result (`detect::dirs_to_migrate`), waiting for the app to save it.
static MIGRATION: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);

/// "Found emulators in <folder>" suggestions (Settings → Emulation).
pub fn suggested_dirs() -> Vec<PathBuf> {
    SUGGESTED.read().clone()
}

/// The emulator folders a config from before used (taken once; None = no check ran yet).
pub fn take_migration() -> Option<Vec<PathBuf>> {
    MIGRATION.lock().take()
}

/// ROM folder roots found automatically (`EmuRef.folder` id → path). The scanner notes them so
/// Flatpak access is granted for the whole root and BIOS folders inside it are found.
static ROOTS: RwLock<Option<HashMap<String, PathBuf>>> = RwLock::new(None);

/// Remember automatically found ROM folder roots (id, path); adds to / replaces earlier ones.
pub fn note_roots(roots: &[(String, PathBuf)]) {
    let mut g = ROOTS.write();
    let m = g.get_or_insert_with(HashMap::new);
    for (id, p) in roots {
        m.insert(id.clone(), p.clone());
    }
}

/// What the emulators' own ROM folders are ("RPCS3's installed games"), by path: Settings shows
/// it in place of "found automatically".
static LABELS: RwLock<Option<HashMap<PathBuf, String>>> = RwLock::new(None);

/// Note what the emulators' own ROM folders are (path, label); adds to / replaces earlier ones.
pub fn note_labels(labels: impl IntoIterator<Item = (PathBuf, String)>) {
    let mut g = LABELS.write();
    let m = g.get_or_insert_with(HashMap::new);
    m.extend(labels.into_iter().filter(|(_, l)| !l.is_empty()));
}

/// The label noted for a ROM folder with [`note_labels`].
pub fn root_label(path: &Path) -> Option<String> {
    LABELS.read().as_ref()?.get(path).cloned()
}

/// The ROM folders the scanner remembered (`<data_dir>/emulation/roots.json`) as noted roots, so
/// Play grants a Flatpak the whole folder and BIOS folders inside them are found before a scan.
fn note_remembered_roots(ctx: &crate::scan::ScanContext) {
    if !ctx.data_dir.is_absolute() {
        return;
    }
    let mem = crate::scan::emulation::remembered_roots(&ctx.data_dir);
    note_labels(mem.iter().map(|(_, p, l)| (p.clone(), l.clone())));
    let auto: Vec<(String, PathBuf)> = mem
        .into_iter()
        .filter(|(id, p, _)| {
            id.starts_with("auto-")
                && ctx.emulation.auto_folders
                && !ctx.emulation.ignored_folders.iter().any(|i| p.starts_with(i))
        })
        .map(|(id, p, _)| (id, p))
        .collect();
    note_roots(&auto);
}

/// The noted roots with their ids (`auto-…` → path), sorted by path.
pub fn noted() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> =
        ROOTS.read().iter().flat_map(|m| m.iter().map(|(k, p)| (k.clone(), p.clone()))).collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

/// The roots noted with [`note_roots`].
pub fn noted_roots() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ROOTS.read().iter().flat_map(|m| m.values().cloned()).collect();
    v.sort();
    v.dedup();
    v
}

// ---------------------------------------------------------------------------------------------
// Small disk facts, cached until the next refresh
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct FsFacts {
    is_dir: Option<bool>,
    /// Folder games: (pattern list, file found).
    folder_launch: Option<(Vec<String>, Option<PathBuf>)>,
    /// Cue sheet / m3u: the names it lists, each with the file found for it.
    sheet: Option<Vec<(String, Option<PathBuf>)>>,
    /// Wii U game folders: what keeps Cemu from opening it (Some(None) = nothing).
    wiiu: Option<Option<String>>,
    /// A file's size (0: not there).
    size: Option<u64>,
}

static FS: Mutex<Option<HashMap<PathBuf, FsFacts>>> = Mutex::new(None);

fn with_facts<T>(p: &Path, f: impl FnOnce(&mut FsFacts) -> T) -> T {
    let mut g = FS.lock();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 20_000 {
        m.clear();
    }
    f(m.entry(p.to_path_buf()).or_default())
}

/// Look every cached path up again (off the UI thread: `refresh`) and swap the new facts in,
/// so a changed disk is noticed while the UI keeps finding everything in the cache.
fn rewarm_facts() {
    let old: Vec<(PathBuf, FsFacts)> =
        FS.lock().as_ref().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    let mut fresh: HashMap<PathBuf, FsFacts> = HashMap::with_capacity(old.len());
    for (p, f) in old {
        let mut n = FsFacts::default();
        if f.is_dir.is_some() {
            n.is_dir = Some(p.is_dir());
        }
        if let Some((pats, _)) = &f.folder_launch {
            n.folder_launch = Some((pats.clone(), find_folder_launch(&p, pats)));
        }
        if f.sheet.is_some() {
            n.sheet = Some(crate::scan::emulation::walk::sheet_files(&p));
        }
        if f.wiiu.is_some() {
            n.wiiu = Some(wiiu_problem_uncached(&p));
        }
        if f.size.is_some() {
            n.size = Some(size_on_disk(&p));
        }
        fresh.insert(p, n);
    }
    // Vita3K's folders follow its settings: looked up again when next asked.
    *VITA3K_APPS.lock() = None;
    // Swap in the new facts; anything cached meanwhile (not in the snapshot) is kept.
    let mut g = FS.lock();
    let m = g.get_or_insert_with(HashMap::new);
    m.extend(fresh);
}

/// Tests: look the cached disk facts up again, as a refresh does.
#[cfg(test)]
pub fn rewarm_for_tests() {
    rewarm_facts();
}

/// Fill the disk facts for these games (their launch commands, whether they can start) so the
/// UI never has to look at the disk for them. Call off the UI thread, after a refresh.
pub fn warm(games: &[Game]) {
    let Some(reg) = current() else { return };
    for g in games {
        if let Some(e) = &g.emu {
            let _ = unplayable_with(Some(&reg), g);
            let _ = spec_with(&reg, g, e, None);
            // The other ROMs of its list, and what its emulator actions start.
            for r in super::roms::list(g).iter().skip(1) {
                let _ = is_dir(&r.path);
            }
            for a in g.edits.actions.iter().filter(|a| a.kind == crate::model::ActionKind::Emulator) {
                let _ = action_spec(&reg, g, a, None);
            }
        }
    }
}

/// Where each Vita3K install keeps its installed apps (`<its files>/ux0/app`), by (home folder,
/// emulator id, program), cached until the next refresh: its `config.yml` may move them.
type Vita3kApps = HashMap<(PathBuf, String, Option<PathBuf>), Option<PathBuf>>;
static VITA3K_APPS: Mutex<Option<Vita3kApps>> = Mutex::new(None);

fn vita3k_apps(reg: &Registry, emu: &Emulator) -> Option<PathBuf> {
    let key = (reg.home.clone(), emu.id.clone(), emu.program_path().map(Path::to_path_buf));
    if let Some(v) = VITA3K_APPS.lock().as_ref().and_then(|m| m.get(&key)) {
        return v.clone();
    }
    let v = super::roots::vita3k_fs(emu, &reg.home).map(|fs| fs.join("ux0/app"));
    VITA3K_APPS.lock().get_or_insert_with(HashMap::new).insert(key, v.clone());
    v
}

/// Vita3K installs a .vpk / .zip it is given every time, and then starts it only when it is a
/// game ("gd"). Has this Vita3K installed the game of the archive `launch` already (its
/// `ux0/app/<TITLE_ID>`)? Then Play starts that, as for a game found installed.
fn vita3k_has_installed(reg: &Registry, emu: &Emulator, e: &EmuRef, launch: &Path) -> bool {
    matches!(ext_of(launch).as_str(), "vpk" | "zip") && vita3k_installed(reg, emu, e.serial.as_deref())
}

/// Has this Vita3K installed the game of a title id (its `ux0/app/<TITLE_ID>`)?
fn vita3k_installed(reg: &Registry, emu: &Emulator, title_id: Option<&str>) -> bool {
    let Some(id) = title_id.map(str::trim).filter(|id| !id.is_empty() && !id.contains(['/', '.'])) else {
        return false;
    };
    vita3k_apps(reg, emu).filter(|_| emu.def == "vita3k").is_some_and(|apps| is_dir(&apps.join(id)))
}

/// Vita3K takes a PS Vita archive whose param.sfo says "gp" (an update, or the game with its
/// update merged in) for an update: it installs one only over the game itself, into ux0/patch,
/// and starts nothing. So such an archive starts only once this Vita3K has the game installed
/// (then by its title id); until then, why not and what to do instead.
fn vita_update_archive(reg: &Registry, emu: &Emulator, e: &EmuRef, launch: &Path) -> Option<String> {
    if emu.def != "vita3k"
        || e.category.as_deref() != Some("gp")
        || !matches!(ext_of(launch).as_str(), "vpk" | "zip")
        || vita3k_has_installed(reg, emu, e, launch)
    {
        return None;
    }
    let id = e.serial.as_deref().map(str::trim).filter(|id| !id.is_empty() && !id.contains(['/', '.']));
    let into = match (vita3k_apps(reg, emu), id) {
        (Some(apps), Some(id)) => apps.join(id).display().to_string(),
        (None, Some(id)) => format!("Vita3K's ux0/app/{id}"),
        _ => "Vita3K's ux0/app, in a folder named by its title id".to_string(),
    };
    Some(format!(
        "Vita3K takes this archive for an update, and installs an update only over the game itself. If it holds \
         the whole game with its update merged in, unpack it into {into}. If it is only the update, install the \
         game in Vita3K first, then this archive over it. Then rescan the library: Play starts the installed game."
    ))
}

/// A PS Vita game folder with its update merged in (param.sfo "gp") outside Vita3K's ux0/app:
/// Vita3K takes it, or an archive made of it, for an update, which it installs only over the
/// game itself. Copied as it is into ux0/app, it is the installed game. `apps`: the ux0/app
/// folder of the Vita3K Play would use, when known.
fn vita_merged_folder(e: &EmuRef, apps: Option<&Path>) -> Option<String> {
    if e.platform != "sony_vita"
        || e.category.as_deref() != Some("gp")
        || crate::scan::emulation::walk::in_vita_app_dir(&e.rom)
        || !is_dir(&e.rom)
    {
        return None;
    }
    let id = e.serial.as_deref().map(str::trim).filter(|id| !id.is_empty());
    let into = match (apps, id) {
        (Some(apps), Some(id)) => format!("to {}", apps.join(id).display()),
        (None, Some(id)) => format!("into Vita3K's ux0/app folder, named {id}"),
        _ => "into Vita3K's ux0/app folder, named by its title id".to_string(),
    };
    Some(format!(
        "Vita3K only starts the PS Vita games it has installed, and this game folder isn't one of them. It holds \
         the game with its update merged in, which Vita3K takes for an update and installs only over the game \
         itself. Copy the folder as it is {into}, then rescan the library."
    ))
}

/// [`unplayable_ref`], knowing the emulator and profile Play uses: a copy of a PS Vita game
/// folder starts (by its title id) when that Vita3K has the game installed, wherever the copy
/// is; a sheet that lists its files by other names can't be opened. Cheap (cached facts only).
pub fn unplayable_for(reg: &Registry, chosen: Option<(&Emulator, &Profile)>, e: &EmuRef) -> Option<String> {
    let Some(why) = unplayable_ref(e) else {
        return chosen.and_then(|(emu, profile)| renamed_track_problem(reg, emu, profile, e));
    };
    let emu = chosen.map(|(x, _)| x);
    let Some(vita3k) = emu.filter(|x| x.def == "vita3k" && e.platform == "sony_vita" && is_dir(&e.rom)) else {
        return Some(why);
    };
    if vita3k_installed(reg, vita3k, e.serial.as_deref()) {
        return None;
    }
    Some(vita_merged_folder(e, vita3k_apps(reg, vita3k).as_deref()).unwrap_or(why))
}

/// Why this emulated game's files can't be started, in plain words (None: they can, or it isn't
/// an emulated game), by the emulator Play would use under `reg` (see [`unplayable_for`]; None =
/// nothing published yet: by the files alone). Cached; the disk is read once per game.
pub fn unplayable_with(reg: Option<&Registry>, game: &Game) -> Option<String> {
    let e = game.emu.as_ref()?;
    let chosen = game.edits.start_file.is_some().then(|| super::roms::with_start_file(game, e.clone()));
    let e = chosen.as_ref().unwrap_or(e);
    let Some(reg) = reg else { return unplayable_ref(e) };
    let chosen = choose_for(reg, Some(game), e);
    unplayable_for(reg, chosen.as_ref().map(|(x, p)| (x, p)), e)
}

/// [`unplayable_with`] against the published registry.
pub fn unplayable_now(game: &Game) -> Option<String> {
    unplayable_with(current().as_deref(), game)
}

/// Why `emu` can't start this ROM file as it is (None: nothing in the way): a PS Vita archive
/// Vita3K takes for an update. Cheap (cached facts only).
pub fn archive_problem(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Option<String> {
    vita_update_archive(reg, emu, e, &launch_file(profile, e))
}

/// [`archive_problem`] for a game's default ROM and the emulator Play would use.
fn archive_problem_for(reg: &Registry, game: &Game) -> Option<String> {
    let e = &super::roms::default_ref(game, game.emu.as_ref()?);
    if e.category.as_deref() != Some("gp") {
        return None;
    }
    let (emu, prof) = choose_for(reg, Some(game), e)?;
    archive_problem(reg, &emu, &prof, e)
}

/// [`archive_problem_for`] against the published registry.
pub fn archive_problem_now(game: &Game) -> Option<String> {
    archive_problem_for(&*current()?, game)
}

fn is_dir(p: &Path) -> bool {
    if let Some(d) = with_facts(p, |f| f.is_dir) {
        return d;
    }
    let d = p.is_dir();
    with_facts(p, |f| f.is_dir = Some(d));
    d
}

/// Is this file or folder there (cached like the other disk facts)?
pub fn on_disk(p: &Path) -> bool {
    is_dir(p) || file_size(p) > 0
}

fn size_on_disk(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn file_size(p: &Path) -> u64 {
    if let Some(s) = with_facts(p, |f| f.size) {
        return s;
    }
    let s = size_on_disk(p);
    with_facts(p, |f| f.size = Some(s));
    s
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The first file matching one of `patterns` inside a folder game (`*` in the last part).
fn folder_launch_file(dir: &Path, patterns: &[String]) -> Option<PathBuf> {
    if let Some((pats, found)) = with_facts(dir, |f| f.folder_launch.clone())
        && pats == patterns
    {
        return found;
    }
    let found = find_folder_launch(dir, patterns);
    with_facts(dir, |f| f.folder_launch = Some((patterns.to_vec(), found.clone())));
    found
}

fn find_folder_launch(dir: &Path, patterns: &[String]) -> Option<PathBuf> {
    let mut found = None;
    for pat in patterns {
        let (sub, last) = match pat.rsplit_once('/') {
            Some((s, l)) => (dir.join(s), l),
            None => (dir.to_path_buf(), pat.as_str()),
        };
        if !last.contains('*') && !last.contains('?') {
            // Exact name, but matched case-insensitively (EBOOT.BIN vs eboot.bin).
            let exact = sub.join(last);
            if exact.is_file() {
                found = Some(exact);
                break;
            }
        }
        let lower = last.to_lowercase();
        let mut names: Vec<PathBuf> =
            std::fs::read_dir(&sub).into_iter().flatten().flatten().map(|e| e.path()).collect();
        names.sort();
        if let Some(p) = names
            .into_iter()
            .find(|p| p.is_file() && p.file_name().is_some_and(|n| detect::glob_match(&lower, &n.to_string_lossy())))
        {
            found = Some(p);
            break;
        }
    }
    found
}

/// The files a cue sheet / m3u / gdi lists (cached).
pub fn tracks(sheet: &Path) -> Vec<PathBuf> {
    sheet_listing(sheet).into_iter().filter_map(|(_, p)| p).collect()
}

/// What a cue sheet / m3u lists ([`crate::scan::emulation::walk::sheet_files`]), cached.
pub fn sheet_listing(sheet: &Path) -> Vec<(String, Option<PathBuf>)> {
    if let Some(t) = with_facts(sheet, |f| f.sheet.clone()) {
        return t;
    }
    let out = crate::scan::emulation::walk::sheet_files(sheet);
    with_facts(sheet, |f| f.sheet = Some(out.clone()));
    out
}

/// Why Cemu can't open a Wii U game folder (None: it can). Cemu opens an NUS folder by its
/// `title.tmd` (with `title.tik` and the `.app` content files next to it), a decrypted copy
/// (`code`, `content`, `meta` folders), or a .wua / .wud / .wux file — not a folder of content
/// files without those names (some download tools keep `tmd.0` and bare content files).
fn wiiu_problem_uncached(dir: &Path) -> Option<String> {
    let names: Vec<String> =
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    if has("code") && has("content") && has("meta") {
        return None;
    }
    if names.iter().any(|n| n.ends_with(".wua") || n.ends_with(".wud") || n.ends_with(".wux") || n.ends_with(".rpx")) {
        return None;
    }
    let tmd = has("title.tmd");
    let tik = has("title.tik");
    let apps = names.iter().any(|n| n.ends_with(".app"));
    if tmd && tik && apps {
        return None;
    }
    let mut missing: Vec<&str> = vec![];
    if !tmd {
        missing.push("title.tmd");
    }
    if !tik {
        missing.push("title.tik");
    }
    if !apps {
        missing.push("the .app content files");
    }
    let what = match missing.as_slice() {
        [one] => format!("no {one}"),
        [a, b] => format!("no {a} and no {b}"),
        _ => format!("no {}, no {} and none of {}", missing[0], missing[1], missing[2]),
    };
    let extra = if has("tmd.0") || names.iter().any(|n| n.len() == 8 && n.chars().all(|c| c.is_ascii_hexdigit())) {
        " (this copy has tmd.0 and content files without the .app names)"
    } else {
        ""
    };
    Some(format!(
        "Cemu can't open this Wii U game folder: it has {what}{extra}. Cemu needs title.tmd, title.tik and the \
         .app files together, or the game as a .wua / .wud / .wux file, or a decrypted copy (code, content and meta \
         folders)."
    ))
}

/// [`wiiu_problem_uncached`], cached.
fn wiiu_problem(dir: &Path) -> Option<String> {
    if let Some(v) = with_facts(dir, |f| f.wiiu.clone()) {
        return v;
    }
    let v = if is_dir(dir) { wiiu_problem_uncached(dir) } else { None };
    with_facts(dir, |f| f.wiiu = Some(v.clone()));
    v
}

pub fn unplayable_ref(e: &EmuRef) -> Option<String> {
    if let Some(why) = vita_merged_folder(e, None) {
        return Some(why);
    }
    if let Some(why) = sheet_problem(e) {
        return Some(why);
    }
    if only_add_ons(e) {
        return Some(only_add_ons_reason(IN_EDIT));
    }
    match e.platform.as_str() {
        "nintendo_wiiu" => wiiu_problem(&e.rom),
        "sony_vita" if is_dir(&e.rom) => vita_problem(e, vita_finds(current().as_deref().map(|r| &r.config))),
        _ => None,
    }
}

/// Where the file Play starts is chosen, as Play's reasons say it.
pub const IN_EDIT: &str = "in Edit → Installation";

/// Play's reason for a game found as DLC or updates only; the file to start is chosen `place`.
pub fn only_add_ons_reason(place: &str) -> String {
    format!(
        "Only DLC or updates of this game were found: its game file isn't in your ROM folders. Add it and scan again, \
         or choose the file to start {place}."
    )
}

/// The scan found the game's add-ons only (named like them, its game not there).
pub fn only_add_ons(e: &EmuRef) -> bool {
    e.dlc.contains(&e.rom) || e.updates.contains(&e.rom)
}

/// A playlist or sheet Play would start that can't load: what it lists that isn't there. A
/// playlist or sheet started alone whose files are all missing, or a cue / gdi sheet with some
/// of its files missing (an emulator refuses those). One whose files the scan found elsewhere
/// starts from those.
fn sheet_problem(e: &EmuRef) -> Option<String> {
    let ext = ext_of(&e.rom);
    if !["cue", "gdi", "m3u"].contains(&ext.as_str()) {
        return None;
    }
    let listed = sheet_listing(&e.rom);
    let found = listed.iter().filter(|(_, f)| f.is_some()).count();
    let problem = match (found, ext.as_str()) {
        (0, _) => e.files.is_empty(),
        (_, "m3u") => false,
        _ => found < listed.len(),
    };
    if !problem {
        return None;
    }
    let names: Vec<String> = listed.into_iter().filter(|(_, f)| f.is_none()).map(|(n, _)| format!("\"{n}\"")).collect();
    let (first, rest) = names.split_first()?;
    let what = match rest.len() {
        0 => format!("{first}, which isn't there"),
        n => format!("{first} and {n} more, which aren't there"),
    };
    Some(format!(
        "Its .{ext} file lists {what}. Put the missing file next to the .{ext} file, or correct its name in the .{ext} \
         file, then scan again."
    ))
}

/// The files a cue or gdi sheet lists by a name that isn't the file's own (found in another
/// case, by another track tag or by the sheet's name): the name listed and the file. Emulators
/// open a sheet's files by the names it lists.
pub fn renamed_tracks(sheet: &Path) -> Vec<(String, PathBuf)> {
    if !["cue", "gdi"].contains(&ext_of(sheet).as_str()) {
        return vec![];
    }
    let dir = sheet.parent().unwrap_or(Path::new("/"));
    let own = |name: &str| crate::scan::emulation::walk::joined(dir, &name.replace('\\', "/"));
    sheet_listing(sheet)
        .into_iter()
        .filter_map(|(name, found)| found.filter(|f| *f != own(&name)).map(|f| (name, f)))
        .collect()
}

/// Why the emulator can't open a sheet Play starts with this profile: it lists a file by another
/// name than the file's own, and the emulator can't be given a corrected copy of a cue sheet
/// ([`super::discs::corrects_sheets`]).
fn renamed_track_problem(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Option<String> {
    let corrected = |p: &Path| ext_of(p) == "cue" && super::discs::corrects_sheets(reg, emu, profile);
    let (sheet, renamed) = disc_files(profile, e)
        .into_iter()
        .map(|(_, p)| (renamed_tracks(&p), p))
        .find(|(r, p)| !r.is_empty() && !corrected(p))
        .map(|(r, p)| (p, r))?;
    let ext = ext_of(&sheet);
    let (name, file) = &renamed[0];
    let file = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (more, names) = match renamed.len() - 1 {
        0 => (String::new(), "name"),
        1 => (" (and 1 more name like it)".to_string(), "names"),
        n => (format!(" (and {n} more names like it)"), "names"),
    };
    Some(format!(
        "Its .{ext} file lists \"{name}\", but the file is named \"{file}\"{more}. Correct the {names} in the .{ext} \
         file, then scan again."
    ))
}

/// Whether a scan finds the games installed into Vita3K (its `ux0/app`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VitaFinds {
    Yes,
    /// Find ROM folders automatically is off.
    AutoOff,
    /// Automatic folders are off, and a ux0/app is among the user's own ROM folders (what
    /// 0.18.4's hint said to add): the scan finds the games there, not by itself.
    OwnFolder,
    /// Vita3K's installed games folder is switched off in Settings → Emulation.
    FolderOff,
}

/// [`VitaFinds`] under `cfg` (None: nothing published yet, the default settings). A switched-off
/// folder is told by its name, without looking at the disk: the hint is drawn on the UI thread.
fn vita_finds(cfg: Option<&EmulationConfig>) -> VitaFinds {
    let Some(cfg) = cfg else { return VitaFinds::Yes };
    let ux0_app = |p: &Path| {
        let name = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_string_lossy().to_ascii_lowercase());
        name(Some(p)).as_deref() == Some("app") && name(p.parent()).as_deref() == Some("ux0")
    };
    if !cfg.auto_folders {
        // ux0/app added as the user's own ROM folder (what 0.18.4's hint said to do) is scanned
        // with automatic folders off too.
        let own = cfg.rom_folders.values().any(|f| f.enabled && ux0_app(&f.path));
        return if own { VitaFinds::OwnFolder } else { VitaFinds::AutoOff };
    }
    let taken_over = |p: &Path| cfg.rom_folders.values().any(|f| f.enabled && f.path == p);
    if cfg.ignored_folders.iter().any(|p| ux0_app(p) && !taken_over(p)) {
        return VitaFinds::FolderOff;
    }
    VitaFinds::Yes
}

/// Vita3K starts a game folder only when it has installed it: `-r <TITLE_ID>` runs
/// `<pref path>/ux0/app/<TITLE_ID>`. Any other copy of the folder can't be started from where it is.
fn vita_problem(e: &EmuRef, finds: VitaFinds) -> Option<String> {
    let name = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_string_lossy().to_ascii_lowercase());
    let dir = name(Some(&e.rom));
    let installed = name(e.rom.parent()).as_deref() == Some("app")
        && name(e.rom.parent().and_then(Path::parent)).as_deref() == Some("ux0")
        && e.serial.as_ref().is_some_and(|s| dir.as_deref() == Some(s.to_ascii_lowercase().as_str()));
    let then = match finds {
        VitaFinds::Yes => "then rescan the library: Lodestar finds Vita3K's installed games by itself.",
        VitaFinds::OwnFolder => {
            "then rescan the library: Lodestar finds it in the ux0/app folder you added to your \
             ROM folders."
        }
        VitaFinds::AutoOff => {
            "then switch on Find ROM folders automatically in Settings → Emulation and rescan the library: \
             Lodestar then finds Vita3K's installed games by itself."
        }
        VitaFinds::FolderOff => {
            "then switch Vita3K's installed games back on under ROM folders in Settings → Emulation and rescan \
             the library."
        }
    };
    (!installed).then(|| {
        format!(
            "Vita3K only starts the PS Vita games it has installed, and this game folder isn't one of them. Install \
             the game in Vita3K first (from its .vpk, .zip or .pkg), {then}"
        )
    })
}

const SHEETS: &[&str] = &["cue", "ccd", "toc", "m3u", "gdi", "mds"];
const TRACKS: &[&str] = &["bin", "img", "iso", "chd", "mdf", "cso"];

/// How well a profile opens a ROM: 0 = its file type, 1 = only the tracks of its cue sheet,
/// 2 = a folder game it starts from inside, None = it can't.
fn opens(profile: &Profile, rom: &Path, platform_folder_games: bool) -> Option<u8> {
    let ext = ext_of(rom);
    if !ext.is_empty() && profile.accepts_ext(&ext) {
        return Some(0);
    }
    if SHEETS.contains(&ext.as_str()) && TRACKS.iter().any(|t| profile.accepts_ext(t)) {
        return Some(1);
    }
    if (platform_folder_games || !profile.folder_launch.is_empty()) && is_dir(rom) {
        return Some(2);
    }
    None
}

/// Can the profile start this kind of game at all: a folder game needs a profile that starts
/// folders, a file one that opens files (not one that only starts installed folders). An unknown
/// ROM (none given) fits any.
pub fn opens_kind(profile: &Profile, platform: &str, rom: &Path) -> bool {
    if rom.as_os_str().is_empty() {
        return true;
    }
    if is_dir(rom) {
        platform_has_folder_games(platform) || !profile.folder_launch.is_empty()
    } else {
        profile.folder_launch.is_empty() || !profile.extensions.is_empty()
    }
}

fn platform_has_folder_games(platform: &str) -> bool {
    super::platforms::by_id(platform).is_some_and(|p| p.folder_games)
}

/// The "<emulator>/<profile>" value a per-console choice is saved as.
pub fn choice_value(emu: &str, profile: &str) -> String {
    format!("{emu}/{profile}")
}

/// "emu/profile" or "emu" → (emu, profile).
pub fn split_choice(s: &str) -> Option<(&str, Option<&str>)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    Some(match s.split_once('/') {
        Some((e, p)) if !p.trim().is_empty() => (e.trim(), Some(p.trim())),
        Some((e, _)) => (e.trim(), None),
        None => (s, None),
    })
}

/// Best emulator + profile for a platform: per-game edit > per-folder > `platform_emulator` >
/// the first found that supports it.
pub fn choose(
    reg: &Registry,
    platform: &str,
    rom: &Path,
    game_emu: Option<&str>,
    game_profile: Option<&str>,
    folder: Option<&RomFolder>,
) -> Option<(Emulator, Profile)> {
    let fg = platform_has_folder_games(platform);
    // The explicit choices, strongest first.
    let mut explicit: Vec<(String, Option<String>)> = vec![];
    if let Some(e) = game_emu.map(str::trim).filter(|e| !e.is_empty()) {
        explicit.push((e.to_string(), game_profile.map(str::trim).filter(|p| !p.is_empty()).map(str::to_string)));
    }
    if let Some(f) = folder.filter(|f| !f.emulator.trim().is_empty()) {
        explicit.push((f.emulator.trim().to_string(), Some(f.profile.trim().to_string()).filter(|p| !p.is_empty())));
    }
    if let Some((e, p)) = reg.config.platform_emulator.get(platform).and_then(|s| split_choice(s)) {
        explicit.push((e.to_string(), p.map(str::to_string)));
    }
    for (emu_id, prof_id) in explicit {
        let Some(emu) = reg.emulator(&emu_id) else { continue };
        // Picked by the user but not allowed to run yet, its program is gone, or it can't start
        // (Steam's runtime for it isn't there): never quietly another emulator (Play asks to
        // allow it, see `blocked_choice`, or says what is wrong).
        if emu.blocked || emu.missing || emu.problem.is_some() {
            return None;
        }
        let profs = detect::profiles(emu, &reg.config);
        if let Some(p) = picked_profile(&profs, prof_id.as_deref(), platform, rom) {
            return Some((emu.clone(), p.clone()));
        }
    }
    // Automatic.
    let order = super::defs::for_platform(platform);
    let rank_def = |e: &Emulator| -> usize { order.iter().position(|d| d.id == e.def).unwrap_or(order.len()) };
    // (can't open the file, the game isn't in its own folders (an AppImage's .home: a game
    // installed into that copy), not added by the user, preference, how well it opens it, an old
    // copy kept aside, order found, profile order)
    type Key = (bool, bool, bool, usize, u8, bool, usize, usize);
    let mut best: Option<(Key, &Emulator, Profile)> = None;
    for (ei, emu) in reg.emulators.iter().enumerate().filter(|(_, e)| !e.blocked && !e.missing && e.problem.is_none()) {
        for (pi, p) in detect::profiles(emu, &reg.config).into_iter().enumerate() {
            if !p.supports(platform) {
                continue;
            }
            let fit = opens(&p, rom, fg);
            let key: Key = (
                fit.is_none(),
                !super::roots::holds(emu, rom),
                !emu.user,
                rank_def(emu),
                fit.unwrap_or(9),
                emu.looks_old(),
                ei,
                pi,
            );
            if best.as_ref().is_none_or(|(k, _, _)| key < *k) {
                best = Some((key, emu, p));
            }
        }
    }
    best.map(|(_, e, p)| (e.clone(), p))
}

/// The profile a choice of one emulator stands for (`profs`: its profiles): the one it names
/// while that is still there, else the emulator's best one for the console (a choice saved
/// without a profile, or one whose profile went: a RetroArch core uninstalled, a profile
/// deleted). A named profile that can't start this kind of game ([`opens_kind`]: Vita3K's
/// .vpk one for an installed game folder) gives way to the emulator's best one when that can.
/// None: the emulator runs nothing of the console.
pub fn picked_profile<'a>(profs: &'a [Profile], id: Option<&str>, platform: &str, rom: &Path) -> Option<&'a Profile> {
    let fg = platform_has_folder_games(platform);
    let best = profs.iter().filter(|p| p.supports(platform)).min_by_key(|p| opens(p, rom, fg).unwrap_or(9));
    match id.and_then(|id| profs.iter().find(|p| p.id == id)) {
        Some(p) if !opens_kind(p, platform, rom) => best.filter(|b| opens_kind(b, platform, rom)).or(Some(p)),
        Some(p) => Some(p),
        None => best,
    }
}

/// The (emulator, profile) a console's saved choice (`platform_emulator`: "<emulator>/<profile>"
/// or "<emulator>") stands for, the way Play resolves it ([`choose`]), so both modes show what
/// Play uses. One that can't start yet still counts: it is the user's pick, and Play says why it
/// doesn't start. None: nothing saved, or the emulator isn't found or runs nothing of the
/// console (its games then start with the automatic one).
pub fn console_pick(reg: &Registry, platform: &str, saved: Option<&str>) -> Option<(String, String)> {
    let (id, prof) = split_choice(saved?)?;
    let emu = reg.emulator(id)?;
    let profs = detect::profiles(emu, &reg.config);
    let p = picked_profile(&profs, prof, platform, Path::new(""))?;
    Some((emu.id.clone(), p.id.clone()))
}

/// The emulator the user picked for this game (its own choice, else its ROM folder's, else its
/// console's — the strongest one that is set and found) when that one isn't allowed to run yet
/// (a downloaded AppImage without the executable bit). [`choose`] then gives nothing, and Play
/// offers to allow it.
pub fn blocked_choice(reg: &Registry, game: &Game) -> Option<Emulator> {
    picked(reg, game).filter(|x| x.blocked).cloned()
}

/// The emulator the user picked for this game (as for [`blocked_choice`]) when its program
/// isn't there any more. [`choose`] then gives nothing, and Play says so.
pub fn missing_choice(reg: &Registry, game: &Game) -> Option<Emulator> {
    picked(reg, game).filter(|x| x.missing).cloned()
}

/// The emulator the user picked for this game (as for [`blocked_choice`]) when it can't start
/// ([`Emulator::problem`]). [`choose`] then gives nothing, and Play says why.
pub fn problem_choice(reg: &Registry, game: &Game) -> Option<Emulator> {
    picked(reg, game).filter(|x| x.problem.is_some()).cloned()
}

/// The strongest choice the user made for this game that is set and found: its own, else its
/// ROM folder's, else its console's.
fn picked<'a>(reg: &'a Registry, game: &Game) -> Option<&'a Emulator> {
    let e = game.emu.as_ref()?;
    let folder = reg.config.rom_folders.get(&e.folder);
    let picks = [
        game.edits.emulator.as_deref().map(str::to_string),
        folder.map(|f| f.emulator.clone()),
        reg.config.platform_emulator.get(&e.platform).and_then(|s| split_choice(s)).map(|(e, _)| e.to_string()),
    ];
    picks.into_iter().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).find_map(|id| reg.emulator(&id))
}

/// [`blocked_choice`] against the published registry.
pub fn blocked_choice_now(game: &Game) -> Option<Emulator> {
    current().and_then(|r| blocked_choice(&r, game))
}

/// "Allow it to run" was clicked and worked: publish the registry with that emulator allowed
/// right away (the re-detection that follows confirms it), so Play can start it now.
pub fn mark_allowed(id: &str) {
    let Some(cur) = current() else { return };
    let mut reg = (*cur).clone();
    let mut changed = false;
    for e in reg.emulators.iter_mut().filter(|e| e.id == id && e.blocked) {
        e.blocked = false;
        e.how = e.how.replace(" — not allowed to run yet", "");
        changed = true;
    }
    if changed {
        publish(reg);
    }
}

/// A console's emulator was picked (controller mode): publish the registry with the consoles'
/// choices from `cfg` right away (the re-detection that follows confirms it), so the game's
/// menu and Play use the new one now, not the old one until detection is done.
pub fn publish_console_choices(cfg: &EmulationConfig) {
    let Some(cur) = current() else { return };
    publish(with_console_choices(&cur, cfg));
}

/// `reg` with the consoles' emulator choices of `cfg`.
pub fn with_console_choices(reg: &Registry, cfg: &EmulationConfig) -> Registry {
    let mut reg = reg.clone();
    reg.config.platform_emulator = cfg.platform_emulator.clone();
    reg
}

/// Play must not fall back to the command an earlier scan stored: the game's files can't be
/// opened, the emulator the user picked isn't allowed to run yet or its program is gone, or the
/// console's emulator can't start (an older scan stored Steam's RetroArch started bare).
pub fn no_fallback(game: &Game) -> bool {
    no_fallback_with(current().as_deref(), game)
}

/// [`no_fallback`] against a given registry (None = nothing published yet).
pub fn no_fallback_with(reg: Option<&Registry>, game: &Game) -> bool {
    unplayable_with(reg, game).is_some()
        || reg.is_some_and(|r| {
            picked(r, game).is_some_and(|x| x.blocked || x.missing || x.problem.is_some())
                || share_problem(r, game).is_some()
                || cant_start_for(r, game).is_some()
                || archive_problem_for(r, game).is_some()
        })
}

/// Nothing is chosen for a game, and an emulator found for its console can't start: that one.
fn cant_start_for<'a>(reg: &'a Registry, game: &Game) -> Option<&'a Emulator> {
    let e = game.emu.as_ref()?;
    if choose_for(reg, Some(game), e).is_some() {
        return None;
    }
    reg.emulators
        .iter()
        .filter(|x| x.problem.is_some())
        .find(|x| detect::profiles(x, &reg.config).iter().any(|p| p.supports(&e.platform)))
}

/// [`choose`] for an emulated game (its edits and ROM folder).
pub fn choose_for(reg: &Registry, game: Option<&Game>, e: &EmuRef) -> Option<(Emulator, Profile)> {
    let folder = reg.config.rom_folders.get(&e.folder);
    let (ge, gp) =
        game.map(|g| (g.edits.emulator.as_deref(), g.edits.emulator_profile.as_deref())).unwrap_or((None, None));
    choose(reg, &e.platform, &e.rom, ge, gp, folder)
}

// ---------------------------------------------------------------------------------------------
// Building the command
// ---------------------------------------------------------------------------------------------

/// The file an emulator is started with: folder games → the profile's file inside the folder;
/// a game kept with its own playlist → that, when the profile opens one; multi-file games → the
/// first of the files Play may start ([`startable`]) of its first disc (+ the tracks of a cue
/// sheet) whose type the profile opens, in the profile's extension order.
pub fn launch_file(profile: &Profile, e: &EmuRef) -> PathBuf {
    if (!profile.folder_launch.is_empty() || platform_has_folder_games(&e.platform)) && is_dir(&e.rom) {
        return folder_launch_file(&e.rom, &profile.folder_launch).unwrap_or_else(|| e.rom.clone());
    }
    if let Some(own) = own_playlist(profile, e) {
        return own.clone();
    }
    by_disc(e).into_iter().next().and_then(|(_, files)| pick_file(profile, files)).unwrap_or_else(|| e.rom.clone())
}

/// The game's own .m3u, when the profile opens one.
pub fn own_playlist<'a>(profile: &Profile, e: &'a EmuRef) -> Option<&'a PathBuf> {
    profile.accepts_ext("m3u").then(|| startable(e).into_iter().find(|p| ext_of(p) == "m3u")).flatten()
}

/// For each disc of a multi-disc game, lowest first, the file the profile starts it from (one
/// entry for a game of one disc, none for a folder game).
pub fn disc_files(profile: &Profile, e: &EmuRef) -> Vec<(u32, PathBuf)> {
    if is_dir(&e.rom) {
        return vec![];
    }
    by_disc(e).into_iter().filter_map(|(n, files)| pick_file(profile, files).map(|p| (n, p))).collect()
}

/// The file of `cands` the profile opens first in its extension order, else one of the tracks
/// their sheets list. A file that is gone since the scan only when none of them is there.
fn pick_file(profile: &Profile, cands: Vec<&PathBuf>) -> Option<PathBuf> {
    let here: Vec<&PathBuf> = cands.iter().copied().filter(|p| on_disk(p)).collect();
    let cands = if here.is_empty() { cands } else { here };
    let pick = |c: &[&PathBuf]| -> Option<PathBuf> {
        profile.extensions.iter().find_map(|x| c.iter().find(|p| ext_of(p) == *x).map(|p| (*p).clone()))
    };
    if let Some(p) = pick(&cands) {
        return Some(p);
    }
    let sheets: Vec<&PathBuf> = cands.iter().copied().filter(|p| SHEETS.contains(&ext_of(p).as_str())).collect();
    let listed: Vec<PathBuf> = sheets.iter().flat_map(|s| tracks(s)).collect();
    let all: Vec<&PathBuf> = cands.into_iter().chain(listed.iter()).collect();
    pick(&all)
}

/// The files Play may start ([`startable`]) by disc, lowest disc first: the disc number in the
/// file's name (or its folder's), a file without one going with the ROM's disc (else disc 1). A
/// cue sheet, m3u or gdi on disk none of whose files is there is left out.
fn by_disc(e: &EmuRef) -> Vec<(u32, Vec<&PathBuf>)> {
    use crate::scan::emulation::names::disc_of;
    let usable =
        |p: &&PathBuf| !["cue", "gdi", "m3u"].contains(&ext_of(p).as_str()) || !on_disk(p) || !tracks(p).is_empty();
    let files: Vec<&PathBuf> = startable(e).into_iter().filter(usable).collect();
    let mut discs: Vec<(u32, Vec<&PathBuf>)> = vec![];
    let mut loose: Vec<&PathBuf> = vec![];
    for f in files {
        match disc_of(f) {
            Some(n) => match discs.iter_mut().find(|(d, _)| *d == n) {
                Some((_, v)) => v.push(f),
                None => discs.push((n, vec![f])),
            },
            None => loose.push(f),
        }
    }
    let home = disc_of(&e.rom).unwrap_or(1);
    match discs.iter_mut().find(|(d, _)| *d == home) {
        Some((_, v)) => {
            loose.append(v);
            *v = loose;
        }
        None if !loose.is_empty() => discs.push((home, loose)),
        None => {}
    }
    discs.sort_by_key(|(n, _)| *n);
    discs
}

/// The files of a game Play may start: its ROM (the scan's pick) and its other files, without
/// its updates and DLC (as the scan found them, else by their names: an older scan didn't keep
/// them apart). A Switch game left with several files starts its own title id ("…000"), else
/// its largest file.
fn startable(e: &EmuRef) -> Vec<&PathBuf> {
    use crate::scan::emulation::names;
    let addon = |p: &PathBuf| {
        e.updates.contains(p)
            || e.dlc.contains(p)
            || p.file_name().is_some_and(|n| names::addon_by_name(&e.platform, &n.to_string_lossy()).is_some())
    };
    let mut out: Vec<&PathBuf> = std::iter::once(&e.rom).chain(e.files.iter().filter(|p| !addon(p))).collect();
    if e.platform == "nintendo_switch" && out.len() > 1 {
        let own_id = |p: &PathBuf| {
            p.file_name()
                .and_then(|n| names::switch_title_id(names::stem(&n.to_string_lossy())))
                .is_some_and(|id| u64::from_str_radix(&id, 16).is_ok_and(|v| names::switch_role(v).is_none()))
        };
        let pick = match out.iter().position(|p| own_id(p)) {
            Some(i) => i,
            None => (0..out.len()).max_by_key(|&i| (file_size(out[i]), std::cmp::Reverse(i))).unwrap_or(0),
        };
        out = vec![out[pick]];
    }
    out
}

/// The folder a Flatpak must be allowed to see for this game: the ROM folder root it is in,
/// else the folder holding all of its files.
fn grant_dir(reg: &Registry, e: &EmuRef, launch: &Path) -> PathBuf {
    if let Some(r) = reg.root_of(&e.folder, &e.rom) {
        return r;
    }
    let base = if is_dir(&e.rom) { e.rom.clone() } else { e.rom.parent().map(Path::to_path_buf).unwrap_or_default() };
    let mut dir = base.clone();
    for f in e.files.iter().map(PathBuf::as_path).chain([launch]) {
        let fd = f.parent().unwrap_or(f);
        while !fd.starts_with(&dir) {
            match dir.parent() {
                Some(p) => dir = p.to_path_buf(),
                None => break,
            }
        }
    }
    if dir.parent().is_none() { base } else { dir }
}

/// When a Flatpak emulator can't see the game's files: the folder to grant with
/// `--filesystem=<dir>` (None: not a Flatpak, or its permissions already cover it).
pub fn needs_filesystem(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Option<PathBuf> {
    let app = emu.flatpak_id()?;
    let launch = launch_file(profile, e);
    let dir = grant_dir(reg, e, &launch);
    let access = detect::flatpak_access(&reg.home, app);
    let seen = |p: &Path| detect::fs_covers(&access, &reg.home, p);
    (!(seen(&dir) || seen(&launch) && e.files.iter().all(|f| seen(f)) && seen(&e.rom))).then_some(dir)
}

/// Fill one template word; None = the word is left out.
fn fill(word: &str, v: &Vars, fullscreen: bool) -> Result<Option<String>, ()> {
    let w = if let Some(r) = word.strip_prefix("{fs}") {
        if !fullscreen {
            return Ok(None);
        }
        r
    } else if let Some(r) = word.strip_prefix("{win}") {
        if fullscreen {
            return Ok(None);
        }
        r
    } else {
        word
    };
    if w == "{fullscreen}" || w == "{args}" || w.is_empty() {
        return Ok(None);
    }
    if (w.contains("{core}")) && v.core.is_none() {
        return Err(());
    }
    let empty = String::new();
    let tokens: [(&str, &String); 16] = [
        ("{rom}", &v.rom),
        ("{ImagePath}", &v.rom),
        ("{Rom}", &v.rom),
        ("{rom_dir}", &v.rom_dir),
        ("{ImageDir}", &v.rom_dir),
        ("{RomDir}", &v.rom_dir),
        ("{rom_name}", &v.rom_name),
        ("{ImageNameNoExt}", &v.rom_name),
        ("{RomName}", &v.rom_name),
        ("{ImageName}", &v.file_name),
        ("{emu_dir}", &v.emu_dir),
        ("{EmuDir}", &v.emu_dir),
        ("{Platform}", &v.platform),
        ("{Emulator}", &v.emulator),
        ("{core}", v.core.as_ref().unwrap_or(&empty)),
        ("{serial}", &v.serial),
    ];
    // One pass over the template word: a value (a ROM path with "{…}" in its name) is never
    // substituted again.
    let mut out = String::with_capacity(w.len() + v.rom.len());
    let mut rest = w;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tokens.iter().find(|(t, _)| tail.starts_with(t)) {
            Some((t, val)) => {
                out.push_str(val);
                rest = &tail[t.len()..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(Some(out))
}

struct Vars {
    rom: String,
    rom_dir: String,
    rom_name: String,
    file_name: String,
    emu_dir: String,
    platform: String,
    emulator: String,
    core: Option<String>,
    serial: String,
}

/// What goes into one command besides the emulator and profile ([`build`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct BuildOpts<'a> {
    /// Some = fullscreen or not whatever the switches say (Play in a window = Some(false)).
    pub fullscreen: Option<bool>,
    /// The game: its own switches and extra arguments (Edit → Installation).
    pub game: Option<&'a Game>,
    /// An emulator action: its switches, extra arguments, "replace the profile's arguments".
    pub action: Option<&'a crate::model::GameAction>,
}

type LevelData = (std::collections::BTreeMap<String, bool>, Vec<String>);

/// The switches of this emulator + profile and every level's (switches, extra words).
fn switch_levels(
    reg: &Registry,
    emu: &Emulator,
    profile: &Profile,
    platform: &str,
    o: &BuildOpts,
) -> Result<(Vec<super::options::Switch>, Vec<LevelData>), String> {
    let words = |s: &str, what: &str| crate::launch::split_command(s).map_err(|e| format!("{what}: {e}"));
    let tpl = match o.action.filter(|a| a.replace_args) {
        Some(a) => a.args.clone(),
        None => super::options::template(emu, profile).to_string(),
    };
    let tpl_words = words(&tpl, "arguments")?;
    let defs = emu.definition().map(|d| d.options).unwrap_or(&[]);
    let sws = super::options::switches_for(&tpl_words, defs, &emu.name, reg.config.fullscreen);
    let mut levels: Vec<LevelData> = vec![];
    if let Some(a) = o.action {
        let w = if a.replace_args { vec![] } else { words(&a.args, "extra arguments")? };
        levels.push((a.options.clone(), w));
    }
    if let Some(g) = o.game {
        levels.push((g.edits.emulator_options.clone(), words(&g.edits.emulator_args, "the game's extra arguments")?));
    }
    for set in [reg.config.console_settings.get(platform), reg.config.emulator_settings.get(&emu.id)] {
        let set = set.cloned().unwrap_or_default();
        let w = words(&set.extra_args, "extra arguments (Settings → Emulation)")?;
        levels.push((set.options, w));
    }
    Ok((sws, levels))
}

/// The command for a ROM: the profile's arguments (or the user's), the switches and extra
/// arguments of every level (see [`super::options`]), `flatpak run --filesystem=<dir> …` when
/// the sandbox can't see the ROM. Err says why it can't be built (a typo in typed arguments,
/// a RetroArch core that isn't there).
pub fn build(
    reg: &Registry,
    emu: &Emulator,
    profile: &Profile,
    e: &EmuRef,
    o: &BuildOpts,
) -> Result<LaunchSpec, String> {
    use super::options;
    let (sws, levels) = switch_levels(reg, emu, profile, &e.platform, o)?;
    let replace = o.action.filter(|a| a.replace_args).map(|a| a.args.as_str());
    let template = replace.unwrap_or_else(|| options::template(emu, profile));
    let mut words = crate::launch::split_command(template).map_err(|e| format!("arguments: {e}"))?;
    // The user's own arguments that name no game file: the game goes at the end.
    if replace.is_some() && !words.iter().any(|w| options::is_rom_word(w) || w.starts_with('/') || w.starts_with("~/"))
    {
        words.push("{rom}".into());
    }
    let corrected = |p: PathBuf| {
        if !needs_corrected_sheet(reg, emu, profile, &p) {
            return p;
        }
        super::discs::corrected_sheet(e, &p).unwrap_or_else(|err| {
            log::warn!("emulation: no corrected copy of {}: {err}", p.display());
            p
        })
    };
    let playlist = match super::discs::plan(reg, emu, profile, e) {
        super::discs::Plan::Playlist(files) => {
            let files: Vec<PathBuf> = files.into_iter().map(corrected).collect();
            super::discs::write_playlist(e, &files)
                .map_err(|err| log::warn!("emulation: no playlist for {}: {err}", e.rom.display()))
                .ok()
        }
        _ => None,
    };
    let launch = playlist.unwrap_or_else(|| corrected(launch_file(profile, e)));
    if let Some(why) = vita_update_archive(reg, emu, e, &launch) {
        return Err(why);
    }
    // An archive whose game Vita3K has installed: `-r <TITLE_ID>` in place of the archive (the
    // extra arguments go where they went, before it).
    if replace.is_none()
        && vita3k_has_installed(reg, emu, e, &launch)
        && let Some(i) = words.iter().position(|w| matches!(w.as_str(), "{rom}" | "{Rom}" | "{ImagePath}"))
    {
        words.splice(i..=i, ["{args}", "-r", "{serial}"].map(String::from));
    }
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let version = if for_launcher_itself(&words) { None } else { launcher_version(reg, emu, o.game) };
    let vars = Vars {
        rom: s(&launch),
        rom_dir: launch.parent().map(s).unwrap_or_default(),
        rom_name: launch.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        file_name: launch.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        emu_dir: emu.program_path().and_then(Path::parent).map(s).unwrap_or_default(),
        platform: e.platform.clone(),
        emulator: emu.name.clone(),
        core: profile.core.clone(),
        serial: e.serial.clone().unwrap_or_default(),
    };
    let lv: Vec<options::Level> = levels.iter().map(|(opts, w)| options::Level { options: opts, words: w }).collect();
    let decided: Vec<(options::Switch, bool)> =
        sws.iter().filter_map(|sw| options::decide(sw, &lv).map(|v| (sw.clone(), v))).collect();
    let fs_default = sws.iter().find(|s| s.id == options::FULLSCREEN).map_or(reg.config.fullscreen, |s| s.default);
    let fullscreen = o
        .fullscreen
        .unwrap_or_else(|| decided.iter().find(|(s, _)| s.id == options::FULLSCREEN).map_or(fs_default, |(_, v)| *v));
    // A forced fullscreen choice (Play in a window) decides that switch, typed words included.
    let decided: Vec<(options::Switch, bool)> = decided
        .into_iter()
        .filter(|(s, _)| s.id != options::FULLSCREEN)
        .chain(sws.iter().find(|s| s.id == options::FULLSCREEN).map(|s| (s.clone(), fullscreen)))
        .collect();
    let no_core = || format!("the RetroArch core for “{}” isn't installed", profile.name);
    let mut args: Vec<String> = vec![];
    let mut insert_at: Option<usize> = None;
    for w in &words {
        if w == "{args}" {
            insert_at.get_or_insert(args.len());
            continue;
        }
        if insert_at.is_none() && options::is_rom_word(w) {
            let at = args.len();
            insert_at = Some(if at > 0 && args[at - 1] == "--" { at - 1 } else { at });
        }
        if let Some(a) = fill(w, &vars, fullscreen).map_err(|_| no_core())? {
            args.push(a);
        }
    }
    let mut at = insert_at.unwrap_or(args.len());
    // Extra arguments: the emulator's, the console's, the game's, the action's.
    let mut extra: Vec<String> = vec![];
    for (_, ws) in levels.iter().rev() {
        for w in ws {
            if let Some(a) = fill(w, &vars, fullscreen).map_err(|_| no_core())? {
                extra.push(a);
            }
        }
    }
    options::apply(&mut args, &mut at, &mut extra, &decided);
    let at = at.min(args.len());
    args.splice(at..at, extra);
    let emu_dir = vars.emu_dir.clone();
    let expand_dirs = |s: &str| -> String {
        let mut out = s.trim().to_string();
        for t in ["{EmulatorDir}", "{EmuDir}", "{emu_dir}"] {
            out = out.replace(t, &emu_dir);
        }
        let install = o.game.and_then(|g| g.install_dir.as_ref()).map(|d| s_of(d)).unwrap_or_default();
        out = out.replace("{InstallDir}", &install);
        for t in ["{RomDir}", "{rom_dir}", "{ImageDir}"] {
            out = out.replace(t, &vars.rom_dir);
        }
        match (out.strip_prefix("~/"), dirs::home_dir()) {
            (Some(rest), Some(h)) => s_of(&h.join(rest)),
            _ => out,
        }
    };
    // A profile with its own program (a fork, a test build): that one runs, as it is.
    if let Some(own) = &profile.program {
        let program = expand_dirs(&own.to_string_lossy());
        if program.is_empty() {
            return Err(format!("the profile “{}” has no program", profile.name));
        }
        let cwd = match profile.cwd.trim() {
            "" => Path::new(&program).parent().filter(|p| p.is_absolute()).map(Path::to_path_buf),
            c => Some(PathBuf::from(expand_dirs(c))),
        };
        return Ok(LaunchSpec::Command { program, args, cwd, env: vec![] });
    }
    if let Some(mut steam) = steam_start(&emu.kind) {
        if !profile.cwd.trim().is_empty() {
            log::debug!("emulation: {} starts in its install folder, not {:?}", emu.name, profile.cwd);
        }
        if let Some(dir) = steam_share(reg, emu, profile, e)? {
            steam.env.push(("PRESSURE_VESSEL_FILESYSTEMS_RW".to_string(), dir));
        }
        return Ok(steam.with(args));
    }
    let cwd = match profile.cwd.trim() {
        // Like Playnite ({EmulatorDir}): the emulator's own folder, so portable set-ups that look
        // for their files in the folder they're started from (mGBA's portable.ini) keep working.
        // A version of shadPS4's launcher starts there too, as the launcher starts it: a `user`
        // folder beside the launcher holds its settings and saves.
        "" => program_dir(&emu.kind),
        c => Some(PathBuf::from(expand_dirs(c))).filter(|p| !p.as_os_str().is_empty()),
    };
    let (program, args, env) = match (&emu.kind, version) {
        // A Flatpak runs every version inside it, as its launcher does: the version then keeps
        // its settings and saves in the Flatpak's folder (`~/.var/app/<id>`).
        (InstallKind::Flatpak { app_id }, _) => {
            let mut a = vec!["run".to_string()];
            if let Some(dir) = needs_filesystem(reg, emu, profile, e) {
                a.push(format!("--filesystem={}", dir.display()));
            }
            let root = super::discs::playlist_root();
            if launch.starts_with(&root)
                && !detect::fs_covers(&detect::flatpak_access(&reg.home, app_id), &reg.home, &root)
            {
                a.push(format!("--filesystem={}:ro", root.display()));
            }
            let command = match version {
                Some(v) => Some(flatpak_command_of(&v.path)),
                // Its launcher (the default command) starts the game itself.
                None if emu.launcher.is_some() => None,
                None => super::defs::flatpak_command(&emu.def).map(str::to_string),
            };
            if let Some(cmd) = command {
                a.push(format!("--command={cmd}"));
            }
            a.push(app_id.clone());
            a.extend(args);
            ("flatpak".to_string(), a, vec![])
        }
        // A version shadPS4's launcher keeps: run it directly, with the folders the launcher
        // would give it (an AppImage launcher's own `.home`).
        (_, Some(v)) => (s(&v.path), args, emu.launcher.as_ref().map(|l| l.env.clone()).unwrap_or_default()),
        // Steam's install without a runtime: its program, as before.
        (InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. }, None) => {
            (s(path), args, vec![])
        }
    };
    Ok(LaunchSpec::Command { program, args, cwd, env })
}

/// A cue sheet that lists its files by other names than theirs starts from a corrected copy.
fn needs_corrected_sheet(reg: &Registry, emu: &Emulator, profile: &Profile, p: &Path) -> bool {
    ext_of(p) == "cue" && !renamed_tracks(p).is_empty() && super::discs::corrects_sheets(reg, emu, profile)
}

/// The files [`build`] starts `e` with (one; each disc's when Play asks for the disc), nothing
/// written: an emulator may name its saves after them.
pub fn started_files(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Vec<PathBuf> {
    use super::discs::{self, Plan};
    let corrected = |p: PathBuf| {
        if needs_corrected_sheet(reg, emu, profile, &p) { discs::corrected_path(e, &p) } else { p }
    };
    match discs::plan(reg, emu, profile, e) {
        Plan::One => vec![corrected(launch_file(profile, e))],
        Plan::Playlist(files) => vec![discs::playlist_path(e, &files)],
        Plan::Ask(discs) => discs.into_iter().map(|(_, p)| corrected(p)).collect(),
    }
}

/// Every argument typed for a game's command: the profile's, and the extra ones of the emulator,
/// the console, the game and the action. None: one of them can't be read.
pub fn typed_words(
    reg: &Registry,
    emu: &Emulator,
    profile: &Profile,
    platform: &str,
    o: &BuildOpts,
) -> Option<Vec<String>> {
    let (_, levels) = switch_levels(reg, emu, profile, platform, o).ok()?;
    let template = match o.action.filter(|a| a.replace_args) {
        Some(a) => a.args.as_str(),
        None => super::options::template(emu, profile),
    };
    let mut words = crate::launch::split_command(template).ok()?;
    words.extend(levels.into_iter().flat_map(|(_, w)| w));
    Some(words)
}

/// Arguments typed for shadPS4's launcher itself (`-d -g {rom}`, the way round before Lodestar
/// knew its versions): the launcher starts the game, as typed, not a version of its own.
pub fn for_launcher_itself(words: &[String]) -> bool {
    words.iter().any(|w| matches!(w.as_str(), "-d" | "-e" | "--emulator"))
}

/// The shadPS4 version a launcher install starts `game` with (None: not a launcher, or it has no
/// version Lodestar can start). A picked version whose program is gone is passed over.
fn launcher_version<'a>(reg: &Registry, emu: &'a Emulator, game: Option<&Game>) -> Option<&'a super::shadps4::Version> {
    let c = super::shadps4::choice(emu, &reg.config, game)?;
    if !c.skipped.is_empty() {
        log::warn!("emulation: {} isn't there any more; using another version", c.skipped.join(", "));
    }
    c.version
}

/// `flatpak run --command` for a program run inside the Flatpak: its name when it is in
/// `/app/bin` (`/app/bin/shadps4` → `shadps4`), else its path (a version the launcher
/// downloaded into `~/.var/app/<id>`, which the Flatpak sees at the same path).
fn flatpak_command_of(p: &Path) -> String {
    match p.strip_prefix("/app/bin") {
        Ok(name) if name.components().count() == 1 => name.to_string_lossy().into_owned(),
        _ => p.to_string_lossy().into_owned(),
    }
}

/// How Steam's install of an emulator starts, the way Steam starts it: its launch script
/// (`retroarch.sh`) in the runtime it runs in, from its install folder — the script runs
/// `./retroarch` and adds that folder to the library path, and RetroArch finds its Steam helper
/// (`mist`) there. The working folder is always the install folder, whatever the profile says.
struct SteamStart {
    program: String,
    /// The words before the emulator's arguments (`--`, the script).
    lead: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
}

impl SteamStart {
    fn with(self, args: Vec<String>) -> LaunchSpec {
        let mut all = self.lead;
        all.extend(args);
        LaunchSpec::Command { program: self.program, args: all, cwd: Some(self.cwd), env: self.env }
    }
}

/// The folder Steam's runtime container must be given for this game
/// (`PRESSURE_VESSEL_FILESYSTEMS_RW`, read-write: RetroArch may save beside the game). The
/// container shares the home folder by itself (and /mnt, /run/media, /opt, /srv, but sharing
/// one of those again does no harm), so only a ROM folder outside the home folder is given.
/// Err: a folder whose name contains ':' can't be (the variable is a ':'-separated list).
fn steam_share(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Result<Option<String>, String> {
    if !matches!(&emu.kind, InstallKind::Steam { run: detect::SteamRun::Container { .. }, .. })
        || profile.program.is_some()
    {
        return Ok(None);
    }
    let dir = grant_dir(reg, e, &launch_file(profile, e));
    // Whole folder names: /home/marko2 isn't in /home/marko.
    if !dir.is_absolute() || dir.starts_with(&reg.home) {
        return Ok(None);
    }
    let d = s_of(&dir);
    if d.contains(':') {
        return Err(format!("Steam's runtime can't be given a folder whose name contains ':' ({d})"));
    }
    Ok(Some(d))
}

/// Why the emulator chosen for a game can't be given the game's folder ([`steam_share`]).
fn share_problem(reg: &Registry, game: &Game) -> Option<String> {
    let e = &super::roms::default_ref(game, game.emu.as_ref()?);
    let (emu, prof) = choose_for(reg, Some(game), e)?;
    steam_share(reg, &emu, &prof, e).err()
}

/// [`SteamStart`] for a Steam install with a runtime (None: not Steam's, or no runtime found).
fn steam_start(kind: &InstallKind) -> Option<SteamStart> {
    let InstallKind::Steam { path, appid, root, run } = kind else { return None };
    let app = super::defs::all().iter().filter_map(|d| d.steam).find(|a| a.appid == *appid)?;
    let install = path.parent()?.to_path_buf();
    let script = s_of(&install.join(app.script));
    let (program, lead) = match run {
        detect::SteamRun::Container { run, .. } => (s_of(run), vec!["--".to_string(), script]),
        detect::SteamRun::Scout { run_sh } => (s_of(run_sh), vec![script]),
        detect::SteamRun::Unusable(_) | detect::SteamRun::WindowsBuild => return None,
    };
    let id = appid.to_string();
    let env = vec![
        ("SteamAppId".to_string(), id.clone()),
        ("SteamGameId".to_string(), id.clone()),
        ("STEAM_COMPAT_APP_ID".to_string(), id),
        ("STEAM_COMPAT_INSTALL_PATH".to_string(), s_of(&install)),
        ("STEAM_COMPAT_CLIENT_INSTALL_PATH".to_string(), s_of(root)),
    ];
    Some(SteamStart { program, lead, cwd: install, env })
}

fn s_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// How Play follows an emulated game when its emulator profile says (Settings → Emulation →
/// profile → Tracking): (mode, folder for "Any process in the folder": the profile's own
/// program's, else the emulator's). None = the action's / the usual way.
pub fn profile_tracking(
    reg: &Registry,
    game: &Game,
    action: Option<&crate::model::GameAction>,
) -> Option<(crate::model::TrackingMode, Option<PathBuf>)> {
    let base = game.emu.as_ref()?;
    let (emu, prof) = match action {
        Some(a) if a.kind == crate::model::ActionKind::Emulator => action_choice(reg, game, a).ok()?,
        Some(_) => return None,
        None => choose_for(reg, Some(game), &super::roms::default_ref(game, base))?,
    };
    if prof.tracking == crate::model::TrackingMode::Default {
        return None;
    }
    let folder = match &prof.program {
        Some(p) => Path::new(p).parent().filter(|d| d.is_absolute()).map(Path::to_path_buf),
        None => emu.program_path().and_then(Path::parent).map(Path::to_path_buf),
    };
    Some((prof.tracking, folder))
}

/// [`build_spec`] with an explicit fullscreen choice ("Play in a window" = false).
#[cfg(test)]
pub fn build_spec_opts(
    reg: &Registry,
    emu: &Emulator,
    profile: &Profile,
    e: &EmuRef,
    fullscreen: bool,
) -> Option<LaunchSpec> {
    build(reg, emu, profile, e, &BuildOpts { fullscreen: Some(fullscreen), ..Default::default() }).ok()
}

/// The command for a ROM with a given emulator / profile (`flatpak run --filesystem=<dir> …`
/// when the sandbox can't see the ROM), with the switches of Settings → Emulation.
pub fn build_spec(reg: &Registry, emu: &Emulator, profile: &Profile, e: &EmuRef) -> Option<LaunchSpec> {
    build(reg, emu, profile, e, &BuildOpts::default()).ok()
}

/// A game's command from a given registry (`fullscreen` None = the switches / setting).
/// `e` is the scanned ROM; the game's default ROM (the first of its ROM list) is started.
pub fn spec_with(reg: &Registry, game: &Game, e: &EmuRef, fullscreen: Option<bool>) -> Option<LaunchSpec> {
    let e = &super::roms::with_start_file(game, super::roms::default_ref(game, e));
    let (emu, prof) = choose_for(reg, Some(game), e)?;
    if unplayable_for(reg, Some((&emu, &prof)), e).is_some() {
        return None;
    }
    build(reg, &emu, &prof, e, &BuildOpts { fullscreen, game: Some(game), action: None }).ok()
}

/// The file Play starts for the game's scanned ROM with the published registry, and whether
/// it starts the game with all its discs (through a playlist); None: no emulator for it yet.
/// Edit → Installation marks it in the ROM files list.
pub fn play_file_now(game: &Game) -> Option<(PathBuf, bool)> {
    play_file_with(&*current()?, game)
}

fn play_file_with(reg: &Registry, game: &Game) -> Option<(PathBuf, bool)> {
    let e = super::roms::with_start_file(game, game.emu.clone()?);
    let (emu, prof) = choose_for(reg, Some(game), &e)?;
    if unplayable_for(reg, Some((&emu, &prof)), &e).is_some() {
        return None;
    }
    let all_discs = matches!(super::discs::plan(reg, &emu, &prof, &e), super::discs::Plan::Playlist(_));
    Some((launch_file(&prof, &e), all_discs))
}

/// The emulator + profile an emulator action starts: its own choice, else the game's.
pub fn action_choice(reg: &Registry, game: &Game, a: &crate::model::GameAction) -> Result<(Emulator, Profile), String> {
    let base = game.emu.as_ref().ok_or("this isn't an emulated game")?;
    let e = &super::roms::rom_ref(game, base, a.rom.as_deref())?;
    let some = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    if let Some(id) = some(&a.emulator) {
        let Some(emu) = reg.emulator(&id) else {
            return Err(format!("the emulator it uses ({id}) isn't installed any more — pick another one"));
        };
        if emu.blocked {
            return Err(format!(
                "{} isn't allowed to run yet (Settings → Emulation → Allow it to run)",
                emu.label_in_text()
            ));
        }
        if emu.missing {
            return Err(format!("{} — pick another one", gone(emu)));
        }
        if let Some(p) = &emu.problem {
            return Err(p.message(&emu.name, Some(&emu.label_in_text())));
        }
        let folder = reg.config.rom_folders.get(&e.folder);
        return choose(reg, &e.platform, &e.rom, Some(&id), some(&a.profile).as_deref(), folder)
            .filter(|(x, _)| x.id == id)
            .ok_or_else(|| format!("{} has no profile for this console", emu.name));
    }
    let mut g = game.clone();
    if let Some(p) = some(&a.profile) {
        g.edits.emulator_profile = Some(p);
    }
    choose_for(reg, Some(&g), e)
        .ok_or_else(|| missing_reason_with(Some(reg), game).unwrap_or_else(|| "no emulator for it was found".into()))
}

/// An emulator action's command (Edit → Actions, type Emulator). Also a Program action with an
/// empty program on an emulated game: its arguments are the extra ones, the ROM (and its `--`)
/// it names is left out (Lodestar adds it) — unless it names another file, then its arguments
/// replace the profile's.
pub fn action_spec(
    reg: &Registry,
    game: &Game,
    a: &crate::model::GameAction,
    fullscreen: Option<bool>,
) -> Result<LaunchSpec, String> {
    let base = game.emu.as_ref().ok_or("this isn't an emulated game")?;
    let e = &super::roms::with_start_file(game, super::roms::rom_ref(game, base, a.rom.as_deref())?);
    let a = if a.kind == crate::model::ActionKind::Emulator { a.clone() } else { program_as_emulator(e, a)? };
    let choice = action_choice(reg, game, &a);
    if let Some(why) = unplayable_for(reg, choice.as_ref().ok().map(|(x, p)| (x, p)), e) {
        return Err(why);
    }
    let (emu, prof) = choice?;
    build(reg, &emu, &prof, e, &BuildOpts { fullscreen, game: Some(game), action: Some(&a) })
}

/// [`action_spec`] against the published registry.
pub fn action_spec_now(game: &Game, a: &crate::model::GameAction) -> Result<LaunchSpec, String> {
    let reg = current().ok_or("emulators are still being looked for")?;
    action_spec(&reg, game, a, None)
}

/// A Program action without a program on an emulated game, as an emulator action.
fn program_as_emulator(e: &EmuRef, a: &crate::model::GameAction) -> Result<crate::model::GameAction, String> {
    let words = crate::launch::split_command(&a.args).map_err(|err| format!("arguments: {err}"))?;
    let home = dirs::home_dir();
    let norm = |w: &str| -> PathBuf {
        match (w.strip_prefix("~/"), &home) {
            (Some(rest), Some(h)) => h.join(rest),
            _ => PathBuf::from(w),
        }
    };
    let ours: Vec<PathBuf> = std::iter::once(e.rom.clone()).chain(e.files.iter().cloned()).collect();
    let is_ours = |w: &str| {
        ["{Rom}", "{rom}", "{ImagePath}"].contains(&w) || {
            let p = norm(w);
            ours.contains(&p) || (p.is_absolute() && ours.iter().any(|o| p.starts_with(o) && is_dir(o)))
        }
    };
    let mut kept: Vec<String> = vec![];
    let mut other_file = false;
    for w in &words {
        if is_ours(w) {
            if kept.last().is_some_and(|l| l == "--") {
                kept.pop();
            }
            continue;
        }
        if (w.starts_with('/') || w.starts_with("~/")) && !w.contains('{') {
            other_file = true;
        }
        kept.push(w.clone());
    }
    let mut out = crate::model::GameAction { kind: crate::model::ActionKind::Emulator, ..a.clone() };
    if other_file {
        // Another file: the user's arguments are the whole command.
        out.replace_args = true;
    } else {
        out.args = kept.iter().map(|w| crate::launch::shell_quote(w)).collect::<Vec<_>>().join(" ");
    }
    Ok(out)
}

fn spec_from_current(game: &Game, e: &EmuRef, fullscreen: Option<bool>) -> Option<LaunchSpec> {
    spec_with(&*current()?, game, e, fullscreen)
}

/// Play time: the game's command rebuilt from the published registry (None = keep
/// `game.launch`).
pub fn spec_for(game: &Game, e: &EmuRef) -> Option<LaunchSpec> {
    spec_from_current(game, e, None)
}

/// Play-time, windowed: like [`spec_for`] without the fullscreen words (Play ▾ → "Play in a window").
pub fn spec_windowed(game: &Game, e: &EmuRef) -> Option<LaunchSpec> {
    spec_from_current(game, e, Some(false))
}

/// Start the emulator itself with no game (its own settings / controller setup / firmware
/// install). RetroArch opens its menu.
pub fn open_spec(emu: &Emulator) -> LaunchSpec {
    let extra: Vec<String> = match emu.def.as_str() {
        "retroarch" => vec!["--menu".into()],
        // shadPS4's emulator itself (not its Qt launcher, not the Flatpak, which opens the
        // launcher) has no window of its own: started bare it only says to use `-b`, its Big
        // Picture mode, which has the game list and settings.
        "shadps4"
            if emu.launcher.is_none()
                && matches!(emu.kind, InstallKind::AppImage { .. } | InstallKind::Binary { .. }) =>
        {
            vec!["-b".into()]
        }
        _ => vec![],
    };
    if let Some(steam) = steam_start(&emu.kind) {
        return steam.with(extra);
    }
    let (program, args) = match &emu.kind {
        InstallKind::Flatpak { app_id } => {
            let mut a = vec!["run".to_string(), app_id.clone()];
            a.extend(extra);
            ("flatpak".to_string(), a)
        }
        InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. } => {
            (path.to_string_lossy().into_owned(), extra)
        }
    };
    LaunchSpec::Command { program, args, cwd: program_dir(&emu.kind), env: vec![] }
}

/// The folder of an AppImage / program install (None for Flatpaks): emulators start there.
fn program_dir(kind: &InstallKind) -> Option<PathBuf> {
    match kind {
        InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. } => path
            .parent()
            .filter(|p| p.is_absolute())
            // System-wide programs (/usr/bin/retroarch …) aren't portable: leave them be.
            .filter(|p| {
                !["/usr", "/bin", "/sbin", "/nix/store", "/run/current-system", "/app"].iter().any(|s| p.starts_with(s))
            })
            .map(Path::to_path_buf),
        InstallKind::Flatpak { .. } => None,
    }
}

/// What to install for a console, in plain words: "PCSX2 (on Flathub: net.pcsx2.PCSX2)".
pub fn install_hint(platform: &str) -> Option<String> {
    let d = super::defs::suggest(platform)?;
    Some(match d.flathub {
        Some(id) => format!("{} (on Flathub: {id})", d.name),
        None => format!("{} ({})", d.name, d.website),
    })
}

/// "SkyEmu's program isn't at /mnt/games/SkyEmu any more".
pub fn gone(emu: &Emulator) -> String {
    let at = emu.program_path().map(|p| format!(" at {}", p.display())).unwrap_or_default();
    format!("{}'s program isn't{at} any more", emu.name)
}

/// Why an emulated game can't start, in plain words (None: not an emulated game, or an
/// emulator is ready for it).
pub fn missing_reason(game: &Game) -> Option<String> {
    missing_reason_with(current().as_deref(), game)
}

/// [`missing_reason`] against a given registry (None = nothing published yet).
pub fn missing_reason_with(reg: Option<&Registry>, game: &Game) -> Option<String> {
    let e = game.emu.as_ref()?;
    if let Some(why) = unplayable_with(reg, game) {
        return Some(why);
    }
    let console = super::platforms::by_id(&e.platform)
        .map(|p| super::console_label(p).to_string())
        .or_else(|| game.platform.clone())
        .unwrap_or_else(|| "this console".into());
    let setup = "set one up in Settings → Emulation";
    let Some(reg) = reg else {
        return Some(format!("No emulator for {console} yet — {setup}."));
    };
    if let Some(b) = blocked_choice(reg, game) {
        return Some(format!(
            "{} isn't allowed to run yet — allow it (Play asks, or Settings → Emulation → Allow it to run), or pick another emulator.",
            b.label_in_text()
        ));
    }
    if let Some(m) = missing_choice(reg, game) {
        return Some(format!("{} — pick another emulator, or change its program in Settings → Emulation.", gone(&m)));
    }
    if let Some(x) = problem_choice(reg, game)
        && let Some(p) = &x.problem
    {
        return Some(p.message(&x.name, Some(&x.label_in_text())));
    }
    if let Some(why) = share_problem(reg, game) {
        return Some(format!("{why}."));
    }
    if let Some(why) = archive_problem_for(reg, game) {
        return Some(why);
    }
    if choose_for(reg, Some(game), e).is_some() {
        return None;
    }
    if let Some(chosen) = game.edits.emulator.as_deref().filter(|s| !s.is_empty())
        && reg.emulator(chosen).is_none()
    {
        return Some(format!(
            "The emulator chosen for this game ({chosen}) isn't installed any more — pick another in Edit → Installation or {setup}."
        ));
    }
    // Found, but not allowed to run yet (a downloaded AppImage without the executable bit).
    if let Some(b) = reg
        .emulators
        .iter()
        .find(|x| x.blocked && detect::profiles(x, &reg.config).iter().any(|p| p.supports(&e.platform)))
    {
        return Some(format!(
            "{} was found but isn't allowed to run yet — click “Allow it to run” next to it in Settings → Emulation.",
            b.name
        ));
    }
    // Found, but it can't start (Steam's runtime for it isn't there).
    if let Some(x) = cant_start_for(reg, game)
        && let Some(p) = &x.problem
    {
        return Some(p.message(&x.name, Some(&x.label_in_text())));
    }
    Some(match install_hint(&e.platform) {
        Some(h) => format!("No emulator for {console} was found on this computer. Install {h}, or {setup}."),
        None => format!("No emulator for {console} was found on this computer — {setup}."),
    })
}

#[cfg(test)]
pub(crate) mod tests;
