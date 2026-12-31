//! Game discovery. Each source has a `Scanner`; `run_all` runs them in parallel threads,
//! removes desktop-entry duplicates of games other sources already found, and returns one report.
//!
//! CONTRACT for scanner modules:
//!   * `pub fn scan(ctx: &ScanContext) -> anyhow::Result<Vec<ScannedGame>>`
//!   * Never panic, never block on the network, never prompt. Missing launcher = `Ok(vec![])`.
//!   * Return `Err` only when the launcher's data exists but could not be read (so the DB keeps
//!     the previous state of that source instead of marking everything uninstalled).
//!   * All paths absolute. Resolve art to files that exist.
//!   * Must be fast: no recursive walks of game directories.

use crate::config::{Config, ScanConfig};
use crate::model::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod addons;
pub mod bottles;
pub mod claims;
pub mod clients;
pub mod desktop;
pub mod emulation;
pub mod epic_launcher;
pub mod faugus;
pub mod heroic;
pub mod itch;
pub mod lutris;
pub mod minecraft;
pub mod moonlight;
pub mod romm;
pub mod steam;
pub mod vdf;
pub mod wine_launchers;
pub mod winprefix;

#[cfg(test)]
mod hostile_tests;
#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod lutris_steam_tests;

/// Everything a scanner may need. Built from config; tests point `home` at a fixture tree.
#[derive(Clone, Debug)]
pub struct ScanContext {
    /// User home (fixtures override this). Use `ctx.home.join(".local/share/...")`, never `dirs::`.
    pub home: PathBuf,
    /// `$XDG_DATA_DIRS` entries (system app dirs such as /usr/share, /var/lib/flatpak/exports/share).
    pub xdg_data_dirs: Vec<PathBuf>,
    /// `$XDG_CACHE_HOME`, when set (`~/.cache` otherwise).
    pub xdg_cache_home: Option<PathBuf>,
    pub config: ScanConfig,
    /// Lodestar's data folder (add-ons live in `<data_dir>/addons`).
    pub data_dir: PathBuf,
    /// Add-on settings / enabled list (for the add-ons scanner).
    pub addons: crate::config::AddonsConfig,
    /// Emulation settings (emulators, ROM folders; for the emulation scanner and registry).
    pub emulation: crate::config::EmulationConfig,
    /// Lodestar's cache of Steam app names / owned games, and what the Steam scanner found
    /// missing (see scan/steam/names.rs).
    pub steam_names: steam::names::Shared,
    /// Parts of a scanner that failed while the rest of it worked (`run_all` collects them).
    pub part_errors: PartErrors,
}

impl ScanContext {
    pub fn from_config(cfg: &Config) -> ScanContext {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let mut xdg: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS")
            .unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
            .split(':')
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        for extra in [PathBuf::from("/var/lib/flatpak/exports/share"), PathBuf::from("/usr/share")] {
            if !xdg.contains(&extra) {
                xdg.push(extra);
            }
        }
        ScanContext {
            home,
            xdg_data_dirs: xdg,
            xdg_cache_home: std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
            config: cfg.scan.clone(),
            data_dir: crate::config::Paths::detect().data_dir,
            // With the add-on source off no add-on lists games, and none claims any.
            addons: if cfg.source_enabled(Source::Addon) {
                cfg.addons.clone()
            } else {
                crate::config::AddonsConfig { enabled: vec![], ..cfg.addons.clone() }
            },
            emulation: cfg.emulation.clone(),
            steam_names: steam::names::Shared::new(crate::config::Paths::detect().cache_dir),
            part_errors: PartErrors::default(),
        }
    }

    /// `$XDG_DATA_HOME` equivalent under `home`.
    pub fn data_home(&self) -> PathBuf {
        self.home.join(".local/share")
    }
    pub fn config_home(&self) -> PathBuf {
        self.home.join(".config")
    }
    /// Flatpak per-app data root: `~/.var/app/<app_id>`.
    pub fn flatpak_app(&self, app_id: &str) -> PathBuf {
        self.home.join(".var/app").join(app_id)
    }
}

/// A part of a scanner that can fail on its own: the scanner's other libraries still update,
/// and the part's games keep what an earlier scan found (`Db::merge_report`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Epic's own launcher, read by the Heroic scanner (`epic_launcher.rs`).
    EpicLauncher,
    /// Battle.net's own list of its games, read by the Wine-prefix scanner: Battle.net may be
    /// writing it (`wine_launchers/battlenet.rs`).
    BattleNetList,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::EpicLauncher => "Epic Games Launcher",
            Part::BattleNetList => "Battle.net's list of games",
        }
    }

    /// The library its games are listed under.
    pub fn source(self) -> Source {
        match self {
            Part::EpicLauncher => Source::Epic,
            Part::BattleNetList => Source::BattleNet,
        }
    }
}

impl PartError {
    /// Whether a library entry has something of what failed: its launch, or one of its installs.
    pub fn has(&self, installed: bool, launch: Option<&LaunchSpec>, installs: &[Install]) -> bool {
        match self.part {
            Part::EpicLauncher => {
                matches!(launch, Some(LaunchSpec::Url(u)) if epic_launcher::is_link(u))
                    || installs.iter().any(|i| i.via == epic_launcher::VIA)
            }
            // Those of the folder whose list it is. One that isn't installed has nothing to lose.
            Part::BattleNetList => {
                installed
                    && self
                        .folder
                        .as_deref()
                        .is_some_and(|f| launch.and_then(wine_launchers::folder_of).is_some_and(|of| of == f))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartError {
    pub part: Part,
    pub error: String,
    /// The Windows folder whose games those are, when the part is one per folder.
    pub folder: Option<PathBuf>,
}

/// Where scanners put the parts that failed (shared by the clones of one `ScanContext`).
#[derive(Clone, Debug, Default)]
pub struct PartErrors(Arc<parking_lot::Mutex<Vec<PartError>>>);

impl PartErrors {
    pub fn push(&self, part: Part, error: String) {
        self.0.lock().push(PartError { part, error, folder: None });
    }

    pub fn push_in(&self, folder: &std::path::Path, part: Part, error: String) {
        self.0.lock().push(PartError { part, error, folder: Some(folder.to_path_buf()) });
    }

    pub fn take(&self) -> Vec<PartError> {
        std::mem::take(&mut *self.0.lock())
    }
}

#[derive(Clone, Debug, Default)]
pub struct SourceReport {
    /// Games found; after `app::scan_into_library`, with those a failed part of it kept.
    pub found: usize,
    pub error: Option<String>,
    pub elapsed: Duration,
    /// The libraries whose games this one listed and the scan left out as theirs (Lutris's
    /// Steam games), so a library with none of its own can say where its games are.
    pub elsewhere: Vec<Source>,
}

#[derive(Clone, Debug, Default)]
pub struct ScanReport {
    pub games: Vec<ScannedGame>,
    /// Sources whose scanner succeeded (pass to `Db::merge_scan`).
    pub ok_sources: Vec<Source>,
    pub per_source: Vec<(Source, SourceReport)>,
    /// Parts of scanners that failed while their scanner worked (pass to `Db::merge_report`).
    pub part_errors: Vec<PartError>,
    pub duplicates_dropped: usize,
    /// Shortcuts left out as duplicates of a game another library reported (or knows as not
    /// installed); pass to `Db::merge_scan_with_shortcuts` so their old rows fold into that game.
    /// Never lists shortcuts into a library that failed to scan.
    pub dropped_shortcuts: Vec<DroppedShortcut>,
    /// Entries left out because the library whose game they are failed to scan: the rows an
    /// earlier scan gave them stay as they are (pass to `Db::merge_report`).
    pub left_alone: Vec<(Source, String)>,
    /// Games a failed part kept that this scan didn't list (`app::scan_into_library` sets it):
    /// they are in the library, so [`ScanReport::total`] counts them.
    pub held: usize,
    pub elapsed: Duration,
    /// Steam apps the scanner couldn't name (for the background name lookup).
    pub steam_needs: steam::names::Needs,
}

impl ScanReport {
    /// The games this scan leaves in the library: those it found and those a failed part kept.
    pub fn total(&self) -> usize {
        self.games.len() + self.held
    }
}

type ScanFn = fn(&ScanContext) -> anyhow::Result<Vec<ScannedGame>>;

/// A scanner and the sources it reports (one scanner may report several stores, e.g. Heroic →
/// Epic / GOG / Amazon / sideloaded, or the Wine-prefix scanner → Battle.net / EA / Ubisoft …).
#[derive(Clone, Copy)]
pub struct ScannerDef {
    pub name: &'static str,
    pub sources: &'static [Source],
    pub scan: ScanFn,
}

pub fn scanners() -> Vec<ScannerDef> {
    use Source::*;
    let d = |name, sources, scan| ScannerDef { name, sources, scan };
    vec![
        d("steam", &[Steam], steam::scan as ScanFn),
        d("faugus", &[Faugus], faugus::scan),
        // Heroic also reads Epic's own launcher (the same Epic game in both is one entry).
        d("heroic", &[Epic, Gog, Amazon, Heroic], heroic::scan),
        d("lutris", &[Lutris], lutris::scan),
        d("bottles", &[Bottles], bottles::scan),
        d("itch", &[Itch], itch::scan),
        d("wine-launchers", &[BattleNet, Ea, Ubisoft, Rockstar, Riot, HoYoPlay], wine_launchers::scan),
        d("minecraft", &[Minecraft], minecraft::scan),
        d("moonlight", &[Moonlight], moonlight::scan),
        d("addons", &[Addon], addons::scan),
        d("emulation", &[Emulator], emulation::scan),
        d("romm", &[Romm], romm::scan),
        d("desktop", &[Desktop], desktop::scan),
    ]
}

/// Run every enabled scanner concurrently (one thread each; they are I/O bound and tiny).
pub fn run_all(ctx: &ScanContext) -> ScanReport {
    let t0 = Instant::now();
    let disabled = |s: Source| ctx.config.disabled_sources.iter().any(|k| k == s.key());
    // A scanner runs when at least one of its sources is enabled.
    let enabled: Vec<ScannerDef> = scanners().into_iter().filter(|d| d.sources.iter().any(|s| !disabled(*s))).collect();
    let results: Vec<(ScannerDef, anyhow::Result<Vec<ScannedGame>>, Duration)> = std::thread::scope(|sc| {
        let handles: Vec<_> = enabled
            .iter()
            .map(|&d| {
                sc.spawn(move || {
                    let t = Instant::now();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (d.scan)(ctx)))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("scanner panicked")));
                    (d, r, t.elapsed())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("scanner thread")).collect()
    });

    let mut report = ScanReport { part_errors: ctx.part_errors.take(), ..Default::default() };
    report.part_errors.retain(|e| !disabled(e.part.source()));
    for (d, res, elapsed) in results {
        let wanted: Vec<Source> = d.sources.iter().copied().filter(|s| !disabled(*s)).collect();
        match res {
            Ok(mut games) => {
                games.retain(|g| wanted.contains(&g.source) && !g.name.trim().is_empty() && !g.source_id.is_empty());
                for src in &wanted {
                    let found = games.iter().filter(|g| g.source == *src).count();
                    report.per_source.push((*src, SourceReport { found, elapsed, ..Default::default() }));
                    report.ok_sources.push(*src);
                }
                report.games.extend(games);
            }
            Err(e) => {
                log::warn!("scan {}: {e:#}", d.name);
                for src in &wanted {
                    let error = Some(format!("{e:#}"));
                    report.per_source.push((*src, SourceReport { error, elapsed, ..Default::default() }));
                }
            }
        }
    }
    report.dropped_shortcuts = dedupe(&mut report.games);
    report.duplicates_dropped = report.dropped_shortcuts.len();
    report.duplicates_dropped += drop_shortcuts_into_failed(&mut report);
    // RomM games downloaded into a ROM folder are emulated games now.
    report.duplicates_dropped += romm::dedupe_with_emulation(ctx, &mut report.games);
    // Leftover shortcuts into a source that scanned fine but doesn't have the game installed
    // (e.g. Steam .desktop files of uninstalled games) are noise unless the user wants uninstalled games.
    if !ctx.config.include_uninstalled {
        let ok = &report.ok_sources;
        let (stale, games): (Vec<ScannedGame>, Vec<ScannedGame>) = std::mem::take(&mut report.games)
            .into_iter()
            .partition(|g| g.duplicate_of.as_ref().is_some_and(|(s, _)| ok.contains(s)) && !g.installed);
        report.games = games;
        report.duplicates_dropped += stale.len();
        report.dropped_shortcuts.extend(
            stale
                .into_iter()
                .filter_map(|g| Some(DroppedShortcut { target: g.duplicate_of?, shortcut: (g.source, g.source_id) })),
        );
    }
    // A library's count is of the games it lists as its own: an entry that is another library's
    // game (a desktop shortcut, a Steam game Lutris lists) counts for that library only.
    for d in &report.dropped_shortcuts {
        count_elsewhere(&mut report.per_source, d.shortcut.0, d.target.0);
    }
    report.elapsed = t0.elapsed();
    report.steam_needs = ctx.steam_names.needs.lock().clone();
    report
}

/// Drop shortcuts into a library whose scan failed. They can't be matched to its games, and the
/// library keeps that source's games from before, so keeping them would list a game twice. Rows
/// they have from earlier scans are left alone too (`ScanReport::left_alone`): a Lutris row of a
/// Steam game stays as it was while Steam's scan fails. (A failed part of a library keeps only
/// some of its games: `Db::merge_report` leaves out the shortcuts into those.)
fn drop_shortcuts_into_failed(report: &mut ScanReport) -> usize {
    let failed: Vec<Source> = report.per_source.iter().filter(|(_, r)| r.error.is_some()).map(|(s, _)| *s).collect();
    if failed.is_empty() {
        return 0;
    }
    let into_failed = |s: Source| failed.iter().any(|l| shortcut_may_be_in(s, *l));
    let (dropped, games): (Vec<ScannedGame>, Vec<ScannedGame>) = std::mem::take(&mut report.games)
        .into_iter()
        .partition(|g| g.duplicate_of.as_ref().is_some_and(|(s, _)| into_failed(*s)));
    report.games = games;
    // Not listed under the failed library either: its rows from before, if any, show as they
    // were (`app::scan_into_library` counts those).
    for g in &dropped {
        uncount(&mut report.per_source, g.source);
    }
    report.left_alone.extend(dropped.iter().map(|g| (g.source, g.source_id.clone())));
    // A shortcut into one of those entries (a Lutris desktop shortcut into a Steam game Lutris
    // lists) starts a game this scan lists nowhere: left alone as well, not counted as listed
    // under the entry's library.
    loop {
        let (into, rest): (Vec<DroppedShortcut>, Vec<DroppedShortcut>) = std::mem::take(&mut report.dropped_shortcuts)
            .into_iter()
            .partition(|d| report.left_alone.contains(&d.target));
        report.dropped_shortcuts = rest;
        if into.is_empty() {
            break;
        }
        for d in into {
            uncount(&mut report.per_source, d.shortcut.0);
            report.left_alone.push(d.shortcut);
        }
    }
    dropped.len()
}

/// An entry of `library` left out as a game of `target`'s: it doesn't count as `library`'s.
fn count_elsewhere(per_source: &mut [(Source, SourceReport)], library: Source, target: Source) {
    uncount(per_source, library);
    if let Some((_, r)) = per_source.iter_mut().find(|(s, _)| *s == library)
        && !r.elsewhere.contains(&target)
    {
        r.elsewhere.push(target);
    }
}

/// An entry of `library` the scan left out: it doesn't count as `library`'s.
fn uncount(per_source: &mut [(Source, SourceReport)], library: Source) {
    if let Some((_, r)) = per_source.iter_mut().find(|(s, _)| *s == library) {
        r.found = r.found.saturating_sub(1);
    }
}

/// Whether a shortcut into `target` may start a game of `library`. Heroic shortcuts name the
/// app, not the store: any of Heroic's stores may hold it.
pub fn shortcut_may_be_in(target: Source, library: Source) -> bool {
    target == library || (target == Source::Heroic && matches!(library, Source::Epic | Source::Gog | Source::Amazon))
}

/// Drop entries that duplicate a game from a real source (desktop shortcuts, Lutris's Steam
/// games), lending their art to it if it lacks some. Returns what was dropped, each with the
/// game it was matched to.
pub fn dedupe(games: &mut Vec<ScannedGame>) -> Vec<DroppedShortcut> {
    // Every entry by its key: a game of its own wins over a shortcut with the same key.
    let mut index: HashMap<(Source, String), usize> = HashMap::new();
    for (i, g) in games.iter().enumerate().filter(|(_, g)| g.duplicate_of.is_some()) {
        index.entry((g.source, g.source_id.clone())).or_insert(i);
    }
    for (i, g) in games.iter().enumerate().filter(|(_, g)| g.duplicate_of.is_none()) {
        index.insert((g.source, g.source_id.clone()), i);
    }
    let named = |key: &(Source, String)| {
        index.get(key).copied().or_else(|| {
            // Heroic shortcuts name the app, not the store: it may be an Epic, GOG or Amazon game now.
            (key.0 == Source::Heroic).then(|| {
                [Source::Epic, Source::Gog, Source::Amazon]
                    .into_iter()
                    .find_map(|s| index.get(&(s, key.1.clone())).copied())
            })?
        })
    };
    // The game entry `i` starts. When the entry it names is itself another library's game, it is
    // that game (a Lutris desktop shortcut into a Steam game Lutris lists starts the Steam game).
    // An entry that names nothing listed stays, and so does a circle of entries naming each other.
    let target_of = |i: usize| -> Option<usize> {
        let mut path = vec![i];
        let mut at = named(games[i].duplicate_of.as_ref()?)?;
        while let Some(next) = games[at].duplicate_of.as_ref().and_then(named) {
            if path.contains(&at) {
                return None;
            }
            path.push(at);
            at = next;
        }
        Some(at)
    };
    let mut donations: Vec<(usize, Art)> = vec![];
    let mut dropped = vec![];
    let mut drop = vec![false; games.len()];
    for (i, g) in games.iter().enumerate() {
        if let Some(target) = target_of(i) {
            let mut art = g.art.clone();
            // A desktop entry's "cover" is just its (square) icon; don't pass it off as box art.
            if art.cover.is_some() && art.cover == art.icon {
                art.cover = None;
            }
            donations.push((target, art));
            dropped.push(DroppedShortcut {
                shortcut: (g.source, g.source_id.clone()),
                target: (games[target].source, games[target].source_id.clone()),
            });
            drop[i] = true;
        }
    }
    for (target, art) in donations {
        games[target].art.fill_from(&art);
    }
    let mut i = 0;
    games.retain(|_| {
        let keep = !drop[i];
        i += 1;
        keep
    });
    dropped
}

/// Helpers shared by scanners.
pub mod util {
    use std::path::{Path, PathBuf};

    /// First path that exists.
    pub fn first_existing<I: IntoIterator<Item = PathBuf>>(paths: I) -> Option<PathBuf> {
        paths.into_iter().find(|p| p.exists())
    }

    /// `Some(path)` if it is a non-empty file.
    pub fn file_if_exists(p: impl AsRef<Path>) -> Option<PathBuf> {
        let p = p.as_ref();
        match std::fs::metadata(p) {
            Ok(m) if m.is_file() && m.len() > 0 => Some(p.to_path_buf()),
            _ => None,
        }
    }

    /// Find `<dir>/<stem>.{png,jpg,jpeg,webp}`.
    pub fn image_with_stem(dir: &Path, stem: &str) -> Option<PathBuf> {
        ["png", "jpg", "jpeg", "webp"].iter().find_map(|ext| file_if_exists(dir.join(format!("{stem}.{ext}"))))
    }

    /// Largest launcher data file the scanners read whole (localconfig.vdf of a big account is
    /// a few MB; Heroic's store cache tens of MB).
    pub const MAX_TEXT_FILE: u64 = 64 << 20;

    /// Read a launcher's file defensively: regular files only (a FIFO or device would block or
    /// never end) and at most `MAX_TEXT_FILE` bytes.
    pub fn read_bytes(p: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let p = p.as_ref();
        let err = |what: &str| std::io::Error::other(format!("{}: {what}", p.display()));
        let meta = std::fs::metadata(p)?;
        if !meta.is_file() {
            return Err(err("not a regular file"));
        }
        if meta.len() > MAX_TEXT_FILE {
            return Err(err("too large"));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::fs::File::open(p)?.take(MAX_TEXT_FILE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_TEXT_FILE {
            return Err(err("too large"));
        }
        Ok(bytes)
    }

    /// [`read_bytes`] as text, invalid UTF-8 replaced instead of failing the whole file (one odd
    /// byte in localconfig.vdf must not cost every game its playtime).
    pub fn read_text(p: impl AsRef<Path>) -> std::io::Result<String> {
        Ok(match String::from_utf8(read_bytes(p)?) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        })
    }

    /// Modification time as unix seconds.
    pub fn mtime(p: &Path) -> Option<i64> {
        let m = std::fs::metadata(p).ok()?.modified().ok()?;
        Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_drops_shortcuts_and_lends_art() {
        let steam = ScannedGame::new(Source::Steam, "10", "Game");
        let mut shortcut = ScannedGame::new(Source::Desktop, "game.desktop", "Game");
        shortcut.duplicate_of = Some((Source::Steam, "10".into()));
        shortcut.art.icon = Some("/icons/g.png".into());
        let mut orphan = ScannedGame::new(Source::Desktop, "other.desktop", "Other");
        orphan.duplicate_of = Some((Source::Steam, "99".into()));
        let mut v = vec![steam, shortcut, orphan];
        let dropped = dedupe(&mut v);
        assert_eq!(
            dropped,
            [DroppedShortcut {
                shortcut: (Source::Desktop, "game.desktop".into()),
                target: (Source::Steam, "10".into())
            }]
        );
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].art.icon.as_deref(), Some(std::path::Path::new("/icons/g.png")));
    }

    /// Lutris's own desktop shortcut (`lutris:rungameid/8`) into a Steam game Lutris lists starts
    /// the Steam game when Steam lists it, and the Lutris game when Steam doesn't.
    #[test]
    fn a_shortcut_into_a_game_that_is_another_librarys_game_follows_it() {
        let steam = ScannedGame::new(Source::Steam, "100", "Hades");
        let mut lutris = ScannedGame::new(Source::Lutris, "8", "Hades");
        lutris.duplicate_of = Some((Source::Steam, "100".into()));
        let mut desktop = ScannedGame::new(Source::Desktop, "net.lutris.hades-8.desktop", "Hades");
        desktop.duplicate_of = Some((Source::Lutris, "8".into()));
        desktop.art.icon = Some("/icons/hades.png".into());
        let key = |g: &ScannedGame| (g.source, g.source_id.clone());
        let into = |shortcut: &ScannedGame, target: &ScannedGame| DroppedShortcut {
            shortcut: key(shortcut),
            target: key(target),
        };

        let mut v = vec![desktop.clone(), lutris.clone(), steam.clone()];
        let dropped = dedupe(&mut v);
        assert_eq!(v.iter().map(key).collect::<Vec<_>>(), [key(&steam)]);
        assert_eq!(dropped, [into(&desktop, &steam), into(&lutris, &steam)]);
        assert_eq!(v[0].art.icon.as_deref(), Some(std::path::Path::new("/icons/hades.png")));

        let mut v = vec![desktop.clone(), lutris.clone()];
        let dropped = dedupe(&mut v);
        assert_eq!(v.iter().map(key).collect::<Vec<_>>(), [key(&lutris)]);
        assert_eq!(dropped, [into(&desktop, &lutris)]);
    }

    /// Entries naming each other start no game: both stay.
    #[test]
    fn shortcuts_naming_each_other_both_stay() {
        let mut a = ScannedGame::new(Source::Desktop, "a.desktop", "A");
        a.duplicate_of = Some((Source::Lutris, "1".into()));
        let mut b = ScannedGame::new(Source::Lutris, "1", "A");
        b.duplicate_of = Some((Source::Desktop, "a.desktop".into()));
        let mut v = vec![a, b];
        assert_eq!(dedupe(&mut v), []);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn shortcuts_into_a_library_that_failed_to_scan_are_left_out() {
        let shortcut = |name: &str, into: Source| {
            let mut g = ScannedGame::new(Source::Desktop, format!("{name}.desktop"), name);
            g.duplicate_of = Some((into, name.into()));
            g
        };
        let mut report = ScanReport {
            games: vec![
                shortcut("fl-2026", Source::Faugus),
                shortcut("hades", Source::Heroic),
                shortcut("osu", Source::Lutris),
                ScannedGame::new(Source::Desktop, "runelite.desktop", "RuneLite"),
            ],
            per_source: vec![
                (Source::Faugus, SourceReport { error: Some("games.json: bad JSON".into()), ..Default::default() }),
                (Source::Gog, SourceReport { error: Some("unreadable".into()), ..Default::default() }),
                (Source::Lutris, SourceReport::default()),
                (Source::Desktop, SourceReport { found: 4, ..Default::default() }),
            ],
            ..Default::default()
        };
        assert_eq!(drop_shortcuts_into_failed(&mut report), 2);
        assert_eq!(report.per_source[3].1.found, 2, "the shortcuts left out don't count for Desktop");
        let left: Vec<&str> = report.games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(left, ["osu", "RuneLite"], "Lutris scanned fine: its shortcut is still matched (or kept) by dedupe");
        assert_eq!(
            report.left_alone,
            [(Source::Desktop, "fl-2026.desktop".into()), (Source::Desktop, "hades.desktop".into())]
        );
    }
}
