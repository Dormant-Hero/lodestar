//! Emulated games: ROMs in ROM folders (configured + found by themselves), one game per ROM /
//! disc set / game folder, launched through an emulator (`crate::emulation`).
//!
//! Pipeline: `roots` (which folders; remembered in `<data_dir>/emulation/roots.json`) → `walk`
//! (files grouped into games) → `identify` (header serials, CRCs — cached in
//! `<data_dir>/emulation/hash-cache.json` — and the embedded hash database) → `names` (tidy
//! display names) → one `ScannedGame` each, with the emulator chosen at scan time.

use super::ScanContext;
use crate::config::RomFolder;
use crate::emulation::platforms::{self, Platform};
use crate::emulation::registry::{self, Registry};
use crate::model::{Art, EmuRef, ScannedGame, Source};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) mod identify;
pub(crate) mod names;
pub(crate) mod roots;
pub(crate) mod walk;

#[cfg(test)]
mod installed_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod vita_tests;

use walk::Candidate;

/// An add-on that is not played on its own (hidden, attached to its game).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Update,
    Dlc,
}

pub fn scan(ctx: &ScanContext) -> anyhow::Result<Vec<ScannedGame>> {
    scan_env(ctx, &roots::Env::real(ctx))
}

/// What a scan of one folder would import (Add game → Emulated games… preview). Pure apart from
/// reading the folder (and Lodestar's CRC cache); call it off the UI thread. Same rules as
/// [`scan`] for that folder alone.
// Called by the ROM import dialog (Add game → Emulated games…).
pub fn preview_folder(ctx: &ScanContext, folder: &RomFolder) -> anyhow::Result<Vec<ScannedGame>> {
    let id = ctx
        .emulation
        .rom_folders
        .iter()
        .find(|(_, f)| f.path == folder.path)
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| roots::auto_id(&folder.path));
    if !folder.path.is_dir() {
        anyhow::bail!(roots::missing_message(&folder.path));
    }
    let root = roots::configured(&id, folder);
    let reg = scan_registry(ctx);
    let mut cache = identify::HashCache::load(state_file(ctx, "hash-cache.json"));
    Ok(scan_roots(ctx, &reg, &[root], &mut cache).0)
}

/// The consoles of the games a ROM folder holds by their content alone (left on automatic, no
/// sub-folder named like a console: RPCS3's dev_hdd0/game added by hand), for
/// `--emulation-report`. Walks it as a scan would (one level down), without hashing any ROM.
pub fn consoles_by_content(path: &Path) -> Vec<&'static Platform> {
    let root = roots::configured("report", &RomFolder { path: path.to_path_buf(), ..Default::default() });
    let (skip, extra) = (HashSet::new(), walk::ExtraExts::new());
    let mut w = walk::Walker::new(&skip, &extra);
    w.walk_root(0, &root);
    let mut out: Vec<&'static Platform> = vec![];
    for c in w.out {
        if !out.iter().any(|p| p.id == c.platform.id) {
            out.push(c.platform);
        }
    }
    out
}

/// The first game a scan finds in `path` as a folder of `platform`'s games, updates and DLC left
/// out (a game with its update merged in is a game; a Switch or 3DS file's header title id says
/// what it is): what is launched, its serial and category, for `--emulation-report`'s example.
/// Hashes no ROM. A PS Vita archive's title id and category
/// decide how Vita3K starts it, so its param.sfo is read, one archive after another only until a
/// game is found: an archive Vita3K takes for an update ("gp") is the example only when the
/// folder has nothing else, and only when the scan lists it (its name doesn't say it is an
/// update, see [`merged_game`]).
pub fn first_game_in(path: &Path, platform: &str) -> Option<EmuRef> {
    let folder = RomFolder { path: path.to_path_buf(), platform: platform.to_string(), ..Default::default() };
    let root = roots::configured("report", &folder);
    let (skip, extra) = (HashSet::new(), walk::ExtraExts::new());
    let mut w = walk::Walker::new(&skip, &extra);
    w.walk_root(0, &root);
    let mut update = None;
    let addon = |c: &Candidate| {
        c.role.is_some()
            || c.rom.file_name().is_some_and(|n| names::addon_by_name(c.platform.id, &n.to_string_lossy()).is_some())
            || (matches!(c.platform.id, "nintendo_switch" | "nintendo_3ds")
                && c.probe_file.as_ref().is_some_and(|f| identify::probe_file(&f.path, f.size).role.is_some()))
    };
    // A sheet none of whose files was found isn't an example.
    for c in w.out.into_iter().filter(|c| !c.unresolved && (!addon(c) || merged_game(c))) {
        let archive = c.platform.id == "sony_vita" && !c.folder_game;
        let probe = match c.probe.serial {
            None if archive => identify::vita_archive_probe(&c.rom).unwrap_or(c.probe),
            _ => c.probe,
        };
        let e = EmuRef {
            platform: c.platform.id.to_string(),
            rom: c.rom,
            files: c.files,
            serial: probe.serial,
            category: probe.category,
            ..Default::default()
        };
        if archive && e.category.as_deref() == Some("gp") {
            if !named_as_patch(&e.rom) {
                update.get_or_insert(e);
            }
            continue;
        }
        return Some(e);
    }
    update
}

/// The ROM folders the last scans remembered (`<data_dir>/emulation/roots.json`): (id, path,
/// label), including folders found automatically that have no games yet. The label says what an
/// emulator's own folder is ("RPCS3's installed games"); it is empty for the others.
pub fn remembered_roots(data_dir: &Path) -> Vec<(String, PathBuf, String)> {
    let mem = roots::RootsFile::load(Some(&data_dir.join("emulation/roots.json")));
    mem.roots.into_iter().map(|r| (r.id, r.path, r.label)).collect()
}

/// `<data_dir>/emulation/<name>` (None when the data folder isn't a real path, e.g. tests).
fn state_file(ctx: &ScanContext, name: &str) -> Option<PathBuf> {
    ctx.data_dir.is_absolute().then(|| ctx.data_dir.join("emulation").join(name))
}

fn scan_registry(ctx: &ScanContext) -> Registry {
    Registry { emulators: crate::emulation::detect::detect(ctx), config: ctx.emulation.clone(), home: ctx.home.clone() }
}

/// [`scan`] with the machine's drive roots given (tests inject their own).
pub(crate) fn scan_env(ctx: &ScanContext, env: &roots::Env) -> anyhow::Result<Vec<ScannedGame>> {
    // The emulators come first when folders are found automatically: an AppImage's `.home` or a
    // portable copy's folder holds its settings and the games installed into it (detection is
    // cached, so this costs a few `stat`s on a rescan).
    let emulators = ctx.emulation.auto_folders.then(|| crate::emulation::detect::detect(ctx));
    let found = roots::collect_for_scan(ctx, env, emulators.as_deref().unwrap_or_default());
    let roots_file = state_file(ctx, "roots.json");
    let mut mem = roots::RootsFile::load(roots_file.as_deref());
    let before = mem.clone();
    if let Err(msg) = roots::check(&found, &mut mem, &ctx.emulation, env) {
        mem.save(roots_file.as_deref());
        anyhow::bail!(msg);
    }
    if found.is_empty() {
        if mem != before {
            mem.save(roots_file.as_deref());
        }
        return Ok(vec![]);
    }
    let emulators = emulators.unwrap_or_else(|| crate::emulation::detect::detect(ctx));
    let reg = Registry { emulators, config: ctx.emulation.clone(), home: ctx.home.clone() };
    let mut cache = identify::HashCache::load(state_file(ctx, "hash-cache.json"));
    let t0 = std::time::Instant::now();
    let (games, per_root) = scan_roots(ctx, &reg, &found, &mut cache);
    log::info!(
        "emulation: {} games in {} folders ({} files from cache, {} read) in {:?}",
        games.len(),
        found.len(),
        cache.hits,
        cache.probed,
        t0.elapsed()
    );
    cache.save(&found.iter().map(|r| r.path.clone()).collect::<Vec<_>>());
    let counted: Vec<(roots::Root, usize)> = found.iter().cloned().zip(per_root).collect();
    roots::remember(&mut mem, &counted);
    // Settings names the emulators' own folders ("RPCS3's installed games") from the first scan.
    registry::note_labels(found.iter().filter(|r| r.in_emulator).map(|r| (r.path.clone(), r.how.clone())));
    if mem != before {
        mem.save(roots_file.as_deref());
    }
    Ok(games)
}

/// Extensions the detected emulators accept per console (beyond the platform table's).
fn extra_exts(reg: &Registry) -> walk::ExtraExts {
    let mut out: walk::ExtraExts = HashMap::new();
    for e in &reg.emulators {
        for p in crate::emulation::detect::profiles(e, &reg.config) {
            for plat in &p.platforms {
                if let Some(pl) = platforms::by_id(plat) {
                    out.entry(pl.id)
                        .or_default()
                        .extend(p.extensions.iter().map(|x| x.trim_start_matches('.').to_ascii_lowercase()));
                }
            }
        }
    }
    out
}

/// Walk, group, identify and build the games of `roots`; also returns games per root.
fn scan_roots(
    ctx: &ScanContext,
    reg: &Registry,
    roots: &[roots::Root],
    cache: &mut identify::HashCache,
) -> (Vec<ScannedGame>, Vec<usize>) {
    let extra = extra_exts(reg);
    let mut skip: HashSet<PathBuf> = roots.iter().flat_map(|r| [r.path.clone(), r.real.clone()]).collect();
    skip.extend(ctx.emulation.ignored_folders.iter().cloned());
    let mut cands: Vec<Candidate> = vec![];
    for (i, r) in roots.iter().enumerate() {
        log::debug!("emulation: scanning {} ({})", r.path.display(), r.how);
        let mut own = skip.clone();
        own.remove(&r.path);
        own.remove(&r.real);
        let mut w = walk::Walker::new(&own, &extra);
        w.walk_root(i, r);
        cands.extend(w.out);
    }
    // Content: header serials / CRCs (cached), and the console the content proves.
    for c in cands.iter_mut() {
        if let Some(f) = &c.probe_file {
            c.probe = cache.probe(&f.path, f.size, f.mtime);
            if c.role.is_none() {
                c.role = c.probe.role;
            }
        }
        if let Some(inner) = c.probe.inner.clone() {
            c.rom_names.push(inner);
        }
        if !roots[c.root].explicit
            && let Some(p) = c.probe.platform.as_deref().and_then(platforms::by_id)
            && p.id != c.platform.id
        {
            log::info!("emulation: {} is a {} game (found in a {} folder)", c.rom.display(), p.name, c.platform.name);
            c.platform = p;
        }
        if c.role.is_none()
            && c.platform.id == "nintendo_switch"
            && c.probe.title_id.is_none()
            && c.rom.file_name().is_some_and(|n| names::switch_update_version(names::stem(&n.to_string_lossy())))
        {
            c.role = Some(Role::Update);
        }
    }
    version_named_updates(&mut cands);
    let cands = same_file_once(cands, roots);
    let cands = installed_vita_copies(cands);
    let cands = attach_addons(cands);
    let cands = dedupe(cands);
    let media = roots::esde_media_dir(&ctx.home);
    let mut games: Vec<(ScannedGame, Option<String>)> = vec![];
    let mut per_root = vec![0usize; roots.len()];
    for c in cands {
        per_root[c.root] += 1;
        let root = &roots[c.root];
        // Lowest disc first: the first disc's entries keep the game's id and their name.
        let mut copies: Vec<&(usize, PathBuf)> = c.copies.iter().collect();
        copies.sort_by_key(|(_, rom)| names::disc_of(rom).unwrap_or(1));
        let absorbs: Vec<(Source, String)> =
            copies.into_iter().map(|(r, rom)| (Source::Emulator, source_id(&roots[*r], rom))).collect();
        let (mut g, region) = build(reg, root, c, media.as_deref());
        g.absorbs = absorbs;
        games.push((g, region));
    }
    // Two games with the same name on one console keep their region in the name.
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    for (g, _) in &games {
        *count.entry((g.platform.clone().unwrap_or_default(), g.name.to_lowercase())).or_default() += 1;
    }
    let mut out = Vec::with_capacity(games.len());
    for (mut g, region) in games {
        if count[&(g.platform.clone().unwrap_or_default(), g.name.to_lowercase())] > 1
            && let Some(r) = region
        {
            g.name = format!("{} ({r})", g.name);
        }
        out.push(g);
    }
    (out, per_root)
}

/// Switch files in one folder named alike but for an update's version, none with a title id,
/// are a game and its updates: "Celeste.nsp" + "Celeste v1.4.nsp", "Zelda v1.0.0.xci" +
/// "Zelda v1.2.1.nsp". The game is the one without a version, else the cartridge image (.xci,
/// .xcz), else the lowest version. A cartridge image is always a game.
fn version_named_updates(cands: &mut [Candidate]) {
    let plain = |c: &Candidate| c.platform.id == "nintendo_switch" && c.role.is_none() && c.probe.title_id.is_none();
    let cartridge = |c: &Candidate| matches!(names::ext(&walk_name(&c.rom)).as_str(), "xci" | "xcz");
    let mut sets: HashMap<(Option<PathBuf>, String), Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate().filter(|(_, c)| plain(c)) {
        sets.entry((c.rom.parent().map(Path::to_path_buf), versionless_key(&c.name_src))).or_default().push(i);
    }
    for idx in sets.into_values().filter(|v| v.len() > 1) {
        let version = |i: usize| without_update_version(&cands[i].name_src).map(|(_, v)| v);
        let game = idx.iter().copied().min_by_key(|&i| (version(i).is_some(), !cartridge(&cands[i]), version(i)));
        let updates: Vec<usize> =
            idx.into_iter().filter(|&i| Some(i) != game && version(i).is_some() && !cartridge(&cands[i])).collect();
        for i in updates {
            cands[i].role = Some(Role::Update);
        }
    }
}

/// A name split from the update version at its end: "Celeste v1.4" -> ("Celeste", [1, 4]),
/// "Celeste Update 2" -> ("Celeste", [2]). A number alone is part of a title ("Danganronpa
/// V3", "Kingdom Hearts 2.5").
fn without_update_version(name: &str) -> Option<(&str, Vec<u32>)> {
    let (head, last) = name.trim().rsplit_once(' ')?;
    let numbers = |w: &str| -> Option<Vec<u32>> { w.split('.').map(|n| n.parse().ok()).collect() };
    let head = head.trim_end();
    if let Some((title, word)) = head.rsplit_once(' ')
        && ["update", "upd", "patch"].contains(&word.to_lowercase().as_str())
        && let Some(v) = numbers(last.trim_start_matches(['v', 'V']))
    {
        return Some((title.trim_end(), v));
    }
    let dotted = last.strip_prefix(['v', 'V']).filter(|v| v.contains('.'))?;
    Some((head, numbers(dotted)?))
}

/// The key of a Switch file's name without its update version.
fn versionless_key(name: &str) -> String {
    names::key(without_update_version(name).map_or(name, |(title, _)| title))
}

/// Updates and DLC (Switch title ids, Wii U TMDs, PS3 patches, "(Update)" / "(DLC)" names) are
/// hidden and listed with their game. Those known by a title id or by their name whose game
/// isn't there are listed as one entry per title, so they don't go missing (or a name that is
/// wrong hides a game); Play doesn't start them until the user chooses a file.
fn attach_addons(cands: Vec<Candidate>) -> Vec<Candidate> {
    let (addons, mut games): (Vec<Candidate>, Vec<Candidate>) = cands.into_iter().partition(|c| c.role.is_some());
    let mut without_game: Vec<Candidate> = vec![];
    for a in addons {
        let id = a.probe.title_id.as_deref().and_then(|t| u64::from_str_radix(t, 16).ok());
        let base = games.iter().position(|g| {
            if g.platform.id != a.platform.id {
                return false;
            }
            let gid = g.probe.title_id.as_deref().and_then(|t| u64::from_str_radix(t, 16).ok());
            match (a.platform.id, id, gid) {
                ("nintendo_switch", Some(a), Some(g)) => names::switch_base(a) == g,
                ("nintendo_wiiu", Some(a), Some(g)) => a as u32 == g as u32,
                _ => match (&a.probe.serial, &g.probe.serial) {
                    (Some(x), Some(y))
                        if matches!(a.platform.id, "sony_playstation3" | "sony_playstation4" | "sony_vita") =>
                    {
                        x == y
                    }
                    _ => names::key(&a.name_src) == names::key(&g.name_src),
                },
            }
        });
        let base = base.or_else(|| if merged_game(&a) { None } else { game_nearby(&games, &a) });
        match base {
            // An older scan may have listed the add-on as a game of its own (a PS Vita update or
            // DLC archive, before its param.sfo was read): that entry hands over to its game.
            Some(i) => add_on_to(&mut games[i], a),
            // A PS4 or PS Vita game with its update merged in (the usual way PS4 dumps are kept,
            // and how a Vita game folder is copied out of a Vita with its update installed)
            // carries the update's param.sfo, CATEGORY "gp": with no separate base game it IS the game.
            None if merged_game(&a) => {
                log::info!("emulation: {} is a {} game with its update merged in", a.rom.display(), a.platform.name);
                let mut g = a;
                g.role = None;
                g.probe.role = None;
                games.push(g);
            }
            // Known only by its name or by its title id: listed with the others of its title
            // (by title id when both have one).
            None if a.probe.role.is_none() || base_title(&a).is_some() => {
                log::info!("emulation: {} is an update / DLC without its game", a.rom.display());
                let same = |g: &&mut Candidate| {
                    g.platform.id == a.platform.id
                        && match (base_title(g), base_title(&a)) {
                            (Some(x), Some(y)) => x == y,
                            _ => names::key(&g.name_src) == names::key(&a.name_src),
                        }
                };
                match without_game.iter_mut().find(|g| same(g)) {
                    Some(g) => add_on_to(g, a),
                    None => {
                        let role = a.role.unwrap_or(Role::Dlc);
                        let mut g = a;
                        let own: Vec<_> = std::iter::once(&g.rom).chain(&g.files).map(|f| (f.clone(), role)).collect();
                        g.addons.extend(own);
                        g.role = None;
                        without_game.push(g);
                    }
                }
            }
            None => log::info!("emulation: {} is an update without its game (left out)", a.rom.display()),
        }
    }
    games.extend(without_game);
    games
}

/// The one game add-on `a` goes with when its title id or name doesn't say (a game file with no
/// title id, an update named "Game v1.3.0" or by its title id): the only game in the add-on's
/// folder or the folder above it (not the console's folder, where many games are) when the
/// add-on's name names no other game, else the one whose serial or title is the add-on's, else
/// the one named like the add-on without its version words. A game whose own title id is known
/// is never one of these.
fn game_nearby(games: &[Candidate], a: &Candidate) -> Option<usize> {
    let only = |hit: &dyn Fn(&Candidate) -> bool| -> Option<usize> {
        let mut hits = games
            .iter()
            .enumerate()
            .filter(|(_, g)| g.platform.id == a.platform.id && base_title(g).is_none() && hit(g))
            .map(|(i, _)| i);
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    };
    let dir = a.rom.parent();
    let own_folder = |g: &Candidate| {
        g.platform.id == a.platform.id
            && g.rom
                .parent()
                .is_some_and(|d| d != g.console_dir && (Some(d) == dir || Some(d) == dir.and_then(Path::parent)))
    };
    let own_name = without_version_words(&a.name_src);
    let versionless = names::key(own_name);
    // Tags and title ids alone ("[0100535012974800][v65536]", "0100535012974800") name no game.
    let ids_only = names::split_tags(own_name)
        .0
        .split_whitespace()
        .all(|w| w.len() == 16 && w.chars().all(|c| c.is_ascii_hexdigit()));
    let names_another =
        |g: &Candidate| !ids_only && !names::uninformative(own_name) && versionless != versionless_key(&g.name_src);
    let mut in_folder = games.iter().enumerate().filter(|(_, g)| own_folder(g)).map(|(i, _)| i);
    let by_folder = match (in_folder.next(), in_folder.next()) {
        (Some(i), None) if base_title(&games[i]).is_none() && !names_another(&games[i]) => Some(i),
        _ => None,
    };
    let serial4 = |c: &Candidate| c.probe.serial.as_deref().and_then(|s| s.get(..4)).map(str::to_string);
    let same_serial =
        |g: &Candidate| a.platform.id == "nintendo_wiiu" && serial4(a).is_some() && serial4(g) == serial4(a);
    let title = a.probe.title.as_deref().map(names::key);
    let same_title = |g: &Candidate| {
        title.as_ref().is_some_and(|t| {
            *t == names::key(&g.name_src) || g.probe.title.as_deref().map(names::key).as_ref() == Some(t)
        })
    };
    let same_name = |g: &Candidate| !versionless.is_empty() && versionless_key(&g.name_src) == versionless;
    by_folder.or_else(|| only(&|g| same_serial(g) || same_title(g))).or_else(|| only(&same_name))
}

/// A name without the version words at its end: "Super Mario Odyssey v1.3.0" -> "Super Mario
/// Odyssey", "Mario Kart 8 Update v64" -> "Mario Kart 8", "v1.3.0" -> "".
fn without_version_words(name: &str) -> &str {
    let mut rest = name.trim();
    while !rest.is_empty() {
        let (head, last) = rest.rsplit_once(' ').unwrap_or(("", rest));
        let digits = last.trim_start_matches(['v', 'V']);
        let version = !digits.is_empty()
            && digits.split('.').all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            && (digits.len() < last.len() || digits.contains('.'));
        if !version && !["update", "upd", "patch", "dlc"].contains(&last.to_lowercase().as_str()) {
            break;
        }
        rest = head.trim_end();
    }
    rest
}

/// The title an add-on belongs to by its title id: a Switch title's base program id, else the
/// title id's low half (Wii U, 3DS).
fn base_title(c: &Candidate) -> Option<u64> {
    let id = u64::from_str_radix(c.probe.title_id.as_deref()?, 16).ok()?;
    Some(if c.platform.id == "nintendo_switch" { names::switch_base(id) } else { id & 0xFFFF_FFFF })
}

/// Add-on `a` goes with game `g`; the library entry an older scan made for `a` hands over.
fn add_on_to(g: &mut Candidate, a: Candidate) {
    let role = a.role.unwrap_or(Role::Dlc);
    g.addons.extend(std::iter::once(&a.rom).chain(&a.files).map(|f| (f.clone(), role)));
    g.addons.extend(a.addons);
    g.files.push(a.rom.clone());
    g.files.extend(a.files);
    g.copies.push((a.root, a.rom));
    g.copies.extend(a.copies);
}

/// A PS4 or PS Vita folder marked as an update ("gp") that is a whole game: its eboot.bin and
/// game data (not a lone patch folder whose name says so: "CUSA00900-UPDATE", "CUSA03173 Update",
/// "CUSA03173-UPDATE-1.09", "Game [Patch]"; the walker never enters a Vita's `ux0/patch`, where
/// patches are named by title id only). The word anywhere in the name, not only as an "-update"
/// ending; a name that also says "merged" is the merged game. A PS Vita .vpk / .zip marked as an
/// update counts too: with no game of its own it may well be the game.
fn merged_game(a: &Candidate) -> bool {
    let vita_archive = a.platform.id == "sony_vita" && a.probe.category.as_deref() == Some("gp");
    if !matches!(a.platform.id, "sony_playstation4" | "sony_vita")
        || a.role != Some(Role::Update)
        || !(a.folder_game || vita_archive)
    {
        return false;
    }
    !named_as_patch(&a.rom)
}

/// Its name says it is an update or patch alone ("CUSA03173 Update", "Game [Patch]"), not a game
/// with its update merged in ("Game (Update merged)").
fn named_as_patch(rom: &Path) -> bool {
    let name = rom.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    !has(&["merged"]) && has(&["update", "upd", "patch"])
}

/// A PS Vita game Vita3K has installed (ux0/app/<TITLE_ID>) is listed once: its copies elsewhere
/// with the same title id (its folder or .vpk / .zip in a ROM folder, a folder with its update
/// merged in) are kept with it as other files, and the library entries an older scan made for
/// them hand over to it. Play then starts the installed copy (`-r <TITLE_ID>`) instead of having
/// Vita3K install an archive again each time, or saying a folder copy isn't installed. Two
/// installed copies (two Vita3K installs, each with its own saves) stay two games.
fn installed_vita_copies(cands: Vec<Candidate>) -> Vec<Candidate> {
    let installed = |c: &Candidate| c.folder_game && c.role.is_none() && walk::in_vita_app_dir(&c.rom);
    let title_id = |c: &Candidate| {
        let id = c.probe.serial.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
        (c.platform.id == "sony_vita").then(|| id.to_ascii_uppercase())
    };
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        if installed(c)
            && let Some(id) = title_id(c)
        {
            by_id.entry(id).or_insert(i);
        }
    }
    if by_id.is_empty() {
        return cands;
    }
    let mut out: Vec<Candidate> = Vec::with_capacity(cands.len());
    // Index of each candidate in `out` (copies are folded away).
    let mut at: Vec<Option<usize>> = vec![None; cands.len()];
    let mut later: Vec<(usize, Candidate)> = vec![];
    for (i, c) in cands.into_iter().enumerate() {
        let copy_of = title_id(&c)
            .filter(|_| !installed(&c) && (c.role.is_none() || merged_game(&c)))
            .and_then(|id| by_id.get(&id).copied());
        match copy_of {
            Some(to) => later.push((to, c)),
            None => {
                at[i] = Some(out.len());
                out.push(c);
            }
        }
    }
    for (to, c) in later {
        let Some(j) = at[to] else {
            out.push(c);
            continue;
        };
        let g = &mut out[j];
        log::info!("emulation: {} is a copy of {}, which Vita3K has installed", c.rom.display(), g.rom.display());
        g.files.push(c.rom.clone());
        g.files.extend(c.files);
        g.copies.push((c.root, c.rom));
        g.copies.extend(c.copies);
    }
    out
}

/// One ROM reached through two roots (a folder and a link to it, or a Flatpak's document-portal
/// path to a folder of another root) is one game: the first root's copy is kept (configured
/// folders come first, then the folders found automatically, outer ones before inner ones).
/// Compared by real path, and — for files in different roots — by console, file name and size
/// (a document-portal copy of a file has its own inode, but the same name and size).
fn same_file_once(cands: Vec<Candidate>, roots: &[roots::Root]) -> Vec<Candidate> {
    let mut by_real: HashSet<PathBuf> = HashSet::new();
    let mut by_file: HashMap<(&'static str, String, u64), usize> = HashMap::new();
    let mut out: Vec<Candidate> = Vec::with_capacity(cands.len());
    for c in cands {
        let r = &roots[c.root];
        let real = match c.rom.strip_prefix(&r.path) {
            Ok(rest) => r.real.join(rest),
            Err(_) => c.rom.clone(),
        };
        let real = std::fs::canonicalize(&real).unwrap_or(real);
        if !by_real.insert(real) {
            log::info!("emulation: {} is already listed (same file through another folder)", c.rom.display());
            continue;
        }
        if !c.folder_game
            && let Some(size) = c.size.filter(|s| *s > 0)
        {
            let key = (c.platform.id, walk_name(&c.rom).to_lowercase(), size);
            match by_file.get(&key) {
                Some(&i) if out[i].root != c.root && crc_agrees(&out[i], &c) => {
                    log::info!(
                        "emulation: {} is already listed (same file in {})",
                        c.rom.display(),
                        roots[out[i].root].path.display()
                    );
                    continue;
                }
                Some(_) => {}
                None => {
                    by_file.insert(key, out.len());
                }
            }
        }
        out.push(c);
    }
    out
}

/// Two candidates' contents don't contradict each other (no CRCs, or the same one).
fn crc_agrees(a: &Candidate, b: &Candidate) -> bool {
    match (a.probe.crc, b.probe.crc) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// What tells two copies of one ROM file apart from other files.
#[derive(PartialEq, Eq, Hash)]
enum SameFile {
    /// Its CRC, on one console.
    Crc(&'static str, u32),
    /// A PS Vita archive, which isn't hashed: its title id, category and size.
    VitaArchive(String, Option<String>, u64),
}

fn same_file_key(c: &Candidate) -> Option<SameFile> {
    if c.folder_game {
        return None;
    }
    if let Some(crc) = c.probe.crc {
        return Some(SameFile::Crc(c.platform.id, crc));
    }
    let id = c.probe.serial.clone().filter(|_| c.platform.id == "sony_vita" && c.probe.category.is_some())?;
    Some(SameFile::VitaArchive(id, c.probe.category.clone(), c.size?))
}

/// The same ROM twice on one console (same CRC, or for a PS Vita archive the same title id,
/// category and size): one game, the other copy kept as an alternate with all its files. The
/// copy with more files leads (a disc set over a second cue of its first disc), then the one
/// less deep, then one with a region in its name.
fn dedupe(cands: Vec<Candidate>) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::with_capacity(cands.len());
    let mut seen: HashMap<SameFile, usize> = HashMap::new();
    for c in cands {
        let Some(key) = same_file_key(&c) else {
            out.push(c);
            continue;
        };
        match seen.get(&key) {
            Some(&i) => {
                let better =
                    |x: &Candidate| (std::cmp::Reverse(x.files.len()), x.nested, !names::has_region_tag(&x.name_src));
                let copy = if better(&c) < better(&out[i]) { std::mem::replace(&mut out[i], c) } else { c };
                let g = &mut out[i];
                for f in std::iter::once(&copy.rom).chain(&copy.files) {
                    if *f != g.rom && !g.files.contains(f) {
                        g.files.push(f.clone());
                    }
                }
                g.addons.extend(copy.addons);
                g.copies.push((copy.root, copy.rom));
                g.copies.extend(copy.copies);
            }
            None => {
                seen.insert(key, out.len());
                out.push(c);
            }
        }
    }
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned()
}

/// The library's id of the game started from `rom` in `root`.
fn source_id(root: &roots::Root, rom: &Path) -> String {
    format!("{}/{}", root.id, rel(&root.path, rom))
}

/// Box art next to the ROM (`<stem>.png`) or in ES-DE's downloaded media.
fn local_art(c: &Candidate, platform: &Platform, media: Option<&Path>) -> Art {
    let mut art = Art::default();
    // PS4 and Vita folders carry their own art: sce_sys/icon0.png, pic1.png (or pic0.png) as the
    // background.
    if c.folder_game && matches!(platform.id, "sony_playstation4" | "sony_vita") {
        let sys = c.rom.join("sce_sys");
        let img = |n: &str| Some(sys.join(n)).filter(|p| p.is_file());
        art.icon = img("icon0.png");
        art.hero = img("pic1.png").or_else(|| img("pic0.png"));
    }
    let parent = c.rom.parent().unwrap_or(Path::new("/"));
    let stem = if c.folder_game { walk_name(&c.rom) } else { names::stem(&walk_name(&c.rom)).to_string() };
    art.cover = super::util::image_with_stem(parent, &stem);
    if let Some(media) = media {
        let console = walk_name(&c.console_dir);
        let sub =
            c.rom.strip_prefix(&c.console_dir).ok().and_then(|r| r.parent()).map(Path::to_path_buf).unwrap_or_default();
        for sys in std::iter::once(console.as_str()).chain(platform.es.iter().copied()) {
            let base = media.join(sys);
            if !base.is_dir() {
                continue;
            }
            let find = |kind: &str| super::util::image_with_stem(&base.join(kind).join(&sub), &stem);
            if art.cover.is_none() {
                art.cover = find("covers");
            }
            art.logo = art.logo.take().or_else(|| find("marquees"));
            art.hero = art.hero.take().or_else(|| find("fanart"));
            break;
        }
    }
    art
}

fn walk_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// One candidate → the scanned game (and its region, for same-name disambiguation).
fn build(reg: &Registry, root: &roots::Root, c: Candidate, media: Option<&Path>) -> (ScannedGame, Option<String>) {
    let platform = c.platform;
    let disc = walk::is_disc(&c);
    // Folder games: the content's own title is a better fallback than an odd folder name.
    let name_src = c.name_src.clone();
    let ident = identify::identify(platform, &name_src, &c.rom_names, &c.probe, disc);
    let (name, region) = match &ident.entry {
        Some(e) => (names::tidy(&e.name, true), ident.region.clone()),
        None => {
            // Dump-set names (region tags, a Switch title id) are official titles.
            let official = names::has_region_tag(&name_src) || names::switch_title_id(&name_src).is_some();
            let from_file = names::tidy(&name_src, official);
            let name = match (&c.probe.title, c.folder_game) {
                // PS4 and Vita folders are named by serial or by hand: the game's own title is better.
                (Some(t), true)
                    if names::uninformative(&name_src) || matches!(platform.id, "sony_playstation4" | "sony_vita") =>
                {
                    t.clone()
                }
                // A ROM file named only by its serial or title id ("PCSG00291.vpk", "ULUS10041.pbp"):
                // the title its own header gives.
                (Some(t), false) if names::uninformative(&name_src) => t.clone(),
                _ => from_file,
            };
            let region = names::region(&name_src).or_else(|| ident.region.clone());
            (name, region)
        }
    };
    let serial = c.probe.serial.clone().or_else(|| c.probe.title_id.clone());
    let mut emu = EmuRef {
        platform: platform.id.to_string(),
        folder: root.id.clone(),
        rom: c.rom.clone(),
        files: c.files.clone(),
        emulator: String::new(),
        profile: String::new(),
        serial,
        crc: c.probe.crc.map(|v| format!("{v:08x}")),
        dat_name: ident.dat_name.clone(),
        region: region.clone(),
        category: c.probe.category.clone(),
        updates: c.addons.iter().filter(|(_, r)| *r == Role::Update).map(|(p, _)| p.clone()).collect(),
        dlc: c.addons.iter().filter(|(_, r)| *r == Role::Dlc).map(|(p, _)| p.clone()).collect(),
    };
    let chosen = registry::choose(reg, platform.id, &c.rom, None, None, root.folder.as_ref());
    let launch = chosen.as_ref().and_then(|(e, p)| {
        emu.emulator = e.id.clone();
        emu.profile = p.id.clone();
        registry::build_spec(reg, e, p, &emu)
    });
    // A Wii U folder Cemu can't open, a PS Vita folder Vita3K hasn't installed: listed, but Play
    // explains instead of starting it.
    let launch =
        if registry::unplayable_for(reg, chosen.as_ref().map(|(x, p)| (x, p)), &emu).is_some() { None } else { launch };
    let mut g = ScannedGame::new(Source::Emulator, source_id(root, &c.rom), name);
    g.installed = true;
    g.install_dir = if c.folder_game { Some(c.rom.clone()) } else { c.rom.parent().map(Path::to_path_buf) };
    g.size_bytes = if c.folder_game { None } else { c.size };
    g.platform = Some(platform.name.to_string());
    g.meta.release_year = ident.year;
    g.art = local_art(&c, platform, media);
    g.launch = launch;
    g.emu = Some(emu);
    (g, region)
}
