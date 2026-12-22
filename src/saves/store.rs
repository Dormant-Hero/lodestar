//! The backup folder: one folder per game, `<name> (<source>-<source id>)`, holding one zip per
//! backup named by when it was made (`2026-12-17_20-15-04.zip`, local time). The folder describes
//! itself (every zip carries its index), so nothing else is needed to list or restore it.
//!
//! The limits (how long each game's are kept: `rules::Keep`, a size per game, a size in total) remove the oldest
//! backups first and say what they removed. Never removed: the backup just made, a game's newest
//! backup, any "before a restore" backup (it may hold the only copy of saves the player had; a
//! restore never keeps two the same, and only the player removes them), and anything that isn't
//! a readable Lodestar backup of the game in its own folder (an unreadable zip is never taken for
//! an old one).

use super::archive::{self, GameRef, Index, Kind};
use super::rules::Keep;
use std::path::{Path, PathBuf};

/// A backup on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    pub game: GameRef,
    pub created: i64,
    pub kind: Kind,
    /// The zip's size on disk.
    pub size: u64,
    pub files: usize,
    /// The saves' own size.
    pub saves_bytes: u64,
    /// Made by a newer Lodestar (listed, not restored).
    pub newer: bool,
    /// The save-location list's name for the game (`Index::list`; empty in older backups).
    pub list: String,
    /// Its save folders, as they were when it was made.
    pub roots: Vec<String>,
}

impl Backup {
    fn of(path: PathBuf, idx: &Index, size: u64) -> Backup {
        Backup {
            path,
            game: idx.game.clone(),
            created: idx.created,
            kind: idx.kind,
            size,
            files: idx.files.len(),
            saves_bytes: idx.bytes(),
            newer: idx.format > archive::FORMAT,
            list: idx.list.clone(),
            roots: idx.roots.iter().map(|r| r.path.clone()).collect(),
        }
    }
}

/// How long ago `ts` was, in plain words ("2 hours ago", "yesterday"); past a month, the day
/// ("on 20 Dec").
pub fn ago_label(ts: i64, now: i64) -> String {
    match now - ts {
        s if s < 120 => "just now".into(),
        s if s < 3600 => format!("{} minutes ago", s / 60),
        s if s < 2 * 3600 => "an hour ago".into(),
        s if s < 86_400 => format!("{} hours ago", s / 3600),
        s if s < 2 * 86_400 => "yesterday".into(),
        s if s < 31 * 86_400 => format!("{} days ago", s / 86_400),
        _ => format!("on {}", day_label(ts)),
    }
}

/// Local time (year, month, day, hour, minute, second, weekday 0 = Sunday).
pub fn local(ts: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    // SAFETY: localtime_r only writes into the struct it is given.
    unsafe {
        let t: libc::time_t = ts as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return (1970, 1, 1, 0, 0, 0, 4);
        }
        (
            tm.tm_year as i64 + 1900,
            (tm.tm_mon + 1).clamp(1, 12) as u32,
            tm.tm_mday.max(1) as u32,
            tm.tm_hour.max(0) as u32,
            tm.tm_min.max(0) as u32,
            tm.tm_sec.clamp(0, 59) as u32,
            tm.tm_wday.clamp(0, 6) as u32,
        )
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// "Tue 17 Dec 2026 · 20:15".
pub fn when_label(ts: i64) -> String {
    let (y, mo, d, h, mi, _, wd) = local(ts);
    format!("{} {d} {} {y} · {h:02}:{mi:02}", DAYS[wd as usize], MONTHS[(mo - 1) as usize])
}

/// The same inside a sentence: "Tue 17 Dec 2026 at 20:15".
pub fn when_in_text(ts: i64) -> String {
    let (y, mo, d, h, mi, _, wd) = local(ts);
    format!("{} {d} {} {y} at {h:02}:{mi:02}", DAYS[wd as usize], MONTHS[(mo - 1) as usize])
}

/// "17 Dec", with the year when it isn't this one: "17 Dec 2024".
pub fn day_label(ts: i64) -> String {
    day_label_in(ts, local(crate::model::now_unix()).0)
}

fn day_label_in(ts: i64, this_year: i64) -> String {
    let (y, mo, d, ..) = local(ts);
    let year = if y == this_year { String::new() } else { format!(" {y}") };
    format!("{d} {}{year}", MONTHS[(mo - 1) as usize])
}

/// A name for files: no `/`, no control characters, no leading dot, not too long.
pub fn safe_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() || c == ':' { '_' } else { c })
        .collect::<String>()
        .trim()
        .trim_start_matches('.')
        .to_string();
    if out.chars().count() > 80 {
        out = out.chars().take(80).collect::<String>().trim_end().to_string();
    }
    if out.is_empty() { "Game".into() } else { out }
}

fn dir_suffix(game: &GameRef) -> String {
    format!(" ({})", safe_name(&game.key()))
}

/// The game's folder in `folder`: the one already there for its key (the name may have
/// changed since), else a new name.
pub fn game_dir(folder: &Path, game: &GameRef) -> PathBuf {
    let suffix = dir_suffix(game);
    if let Ok(rd) = std::fs::read_dir(folder) {
        let mut found: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(&suffix))
            .map(|e| e.path())
            .filter(|p| super::walk::kind_of(p) == super::walk::Kind::Dir)
            .collect();
        found.sort();
        if let Some(p) = found.into_iter().next() {
            return p;
        }
    }
    folder.join(format!("{}{suffix}", safe_name(&game.name)))
}

/// A new backup's path in the game's folder (a second one in the same second gets `-2` …).
pub fn new_path(dir: &Path, created: i64) -> PathBuf {
    let (y, mo, d, h, mi, s, _) = local(created);
    let stem = format!("{y:04}-{mo:02}-{d:02}_{h:02}-{mi:02}-{s:02}");
    let mut p = dir.join(format!("{stem}.zip"));
    let mut n = 2;
    while p.exists() || archive::part_path(&p).exists() {
        p = dir.join(format!("{stem}-{n}.zip"));
        n += 1;
    }
    p
}

/// The game's backups, newest first.
pub fn list_game(folder: &Path, game: &GameRef) -> Vec<Backup> {
    let dir = game_dir(folder, game);
    let key = game.key();
    let mut v = list_dir(&dir);
    v.retain(|b| b.game.key() == key);
    v
}

/// The readable backups in one game folder, newest first.
fn list_dir(dir: &Path) -> Vec<Backup> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "zip") {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        match archive::read_index(&p) {
            Ok(idx) => v.push(Backup::of(p, &idx, meta.len())),
            Err(e) => log::info!("not a readable backup, left alone: {}: {e}", p.display()),
        }
    }
    v.sort_by(|a, b| b.created.cmp(&a.created).then(b.path.cmp(&a.path)));
    v
}

/// Every game's backups (each newest first).
pub fn list_all(folder: &Path) -> Vec<Vec<Backup>> {
    let Ok(rd) = std::fs::read_dir(folder) else { return vec![] };
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| super::walk::kind_of(p) == super::walk::Kind::Dir)
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(')')))
        .collect();
    dirs.sort();
    dirs.iter()
        .map(|d| {
            let mut v = list_dir(d);
            // A folder holds one game's backups; anything else in it is left alone.
            if let Some(key) = v.first().map(|b| b.game.key()) {
                let suffix = format!(" ({})", safe_name(&key));
                if d.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&suffix)) {
                    v.retain(|b| b.game.key() == key);
                } else {
                    v.clear();
                }
            }
            v
        })
        .filter(|v| !v.is_empty())
        .collect()
}

/// Whether `name` is one [`new_path`] gives, half-written: `2026-12-17_20-15-04[-N].zip.part`.
fn is_our_part(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".zip.part") else { return false };
    let (when, n) = match stem.get(19..) {
        Some(rest) => (&stem[..19], rest),
        None => return false,
    };
    let shape = when.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        10 => b == b'_',
        13 | 16 => b == b'-',
        _ => b.is_ascii_digit(),
    });
    shape
        && (n.is_empty() || n.strip_prefix('-').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
}

/// Half-written backups a crash left in the game folders (named as Lodestar names them, in
/// folders named `<name> (<source>-<id>)`): removed. Only call it while no backup is being
/// written (the worker holds the save-backups lock).
pub fn clean_parts(folder: &Path) {
    let Ok(rd) = std::fs::read_dir(folder) else { return };
    for d in rd.flatten().map(|e| e.path()) {
        let game_folder = d.file_name().is_some_and(|n| {
            let n = n.to_string_lossy();
            n.ends_with(')') && n.rsplit_once(" (").is_some_and(|(_, key)| key.contains('-'))
        });
        if !game_folder || super::walk::kind_of(&d) != super::walk::Kind::Dir {
            continue;
        }
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = f.path();
            let ours = is_our_part(&f.file_name().to_string_lossy());
            if ours && super::walk::kind_of(&p) == super::walk::Kind::File {
                log::info!("removing a half-written backup: {}", p.display());
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Limits in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// How long a game's regular backups are kept.
    pub keep: Keep,
    /// The games with a choice of their own for that, by `GameRef::key`.
    pub games: std::collections::HashMap<String, Keep>,
    /// The library's games, by the same key.
    pub owned: std::collections::HashSet<String>,
    /// Choices that may be meant for a game of the library without one of its own (by its key):
    /// made for a game of its name the library no longer has.
    pub maybe: std::collections::HashMap<String, Vec<Keep>>,
    /// Choices that may be meant for backups of a game the library no longer has, by its names
    /// (`saves_app::name_key`).
    pub named: std::collections::HashMap<String, Vec<Keep>>,
    pub per_game: Option<u64>,
    pub total: Option<u64>,
}

impl Limits {
    pub fn of(c: &super::SavesConfig) -> Limits {
        let mb = |v: Option<u64>| v.map(|m| m.saturating_mul(1024 * 1024));
        let games = c.games.iter().filter_map(|(k, g)| Some((k.clone(), g.keep()?))).collect();
        Limits {
            keep: c.keep_rule(),
            games,
            per_game: mb(c.game_limit_mb),
            total: mb(c.total_limit_mb),
            ..Default::default()
        }
    }

    /// How long one game's backups (`list`) are kept: a backup goes only when each of these
    /// lets it go. A choice found only by a name may be another game's, so it can keep more
    /// backups, never fewer.
    fn keeps(&self, list: &[Backup]) -> Vec<Keep> {
        use crate::saves_app::name_key;
        let Some(key) = list.first().map(|b| b.game.key()) else { return vec![self.keep] };
        let own = self.games.get(&key).copied();
        let mut v = vec![own.unwrap_or(self.keep)];
        if !self.owned.contains(&key) {
            let names: std::collections::HashSet<String> =
                list.iter().flat_map(|b| [name_key(&b.game.name), name_key(&b.list)]).collect();
            v.extend(names.iter().filter_map(|n| self.named.get(n)).flatten());
        } else if own.is_none() {
            v.extend(self.maybe.get(&key).into_iter().flatten());
        }
        v
    }
}

/// What the limits did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidy {
    /// Backups removed (game name, when it was made, its size).
    pub removed: Vec<(String, i64, u64)>,
    /// Games still over their limit after removing all they could (name, bytes).
    pub over_game: Vec<(String, u64)>,
    /// Bytes in total still over the total limit.
    pub over_total: Option<u64>,
}

impl Tidy {
    pub fn removed_bytes(&self) -> u64 {
        self.removed.iter().map(|r| r.2).sum()
    }

    /// One plain line for a toast / the notice in Settings, None when nothing happened.
    pub fn summary(&self) -> Option<String> {
        let mut parts = vec![];
        if !self.removed.is_empty() {
            let mut games: Vec<&str> = self.removed.iter().map(|r| r.0.as_str()).collect();
            games.dedup();
            let n = self.removed.len();
            let what = if n == 1 { "1 old save backup".to_string() } else { format!("{n} old save backups") };
            let of = if games.len() == 1 { format!(" of {}", games[0]) } else { String::new() };
            parts.push(format!(
                "Removed {what}{of} ({}) to stay within your limits.",
                super::size_label(self.removed_bytes())
            ));
        }
        for (name, bytes) in &self.over_game {
            parts.push(format!(
                "{name}'s saves ({}) are bigger than your limit per game; only its newest backup is kept.",
                super::size_label(*bytes)
            ));
        }
        if let Some(b) = self.over_total {
            parts.push(format!(
                "Your save backups ({}) are over your total limit; each game's newest backup is kept.",
                super::size_label(b)
            ));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

/// Bring the folder within the limits (see the module notes). `just_made` is never removed.
pub fn enforce(folder: &Path, limits: &Limits, just_made: &[PathBuf], now: i64) -> Tidy {
    let mut tidy = Tidy::default();
    let mut games = list_all(folder);
    let protected = |b: &Backup, list: &[Backup]| {
        just_made.contains(&b.path)
            || b.kind == Kind::BeforeRestore
            || list.iter().find(|x| x.kind != Kind::BeforeRestore).map(|x| &x.path) == Some(&b.path)
    };
    let remove = |b: &Backup, tidy: &mut Tidy| -> bool {
        match std::fs::remove_file(&b.path) {
            Ok(()) => {
                tidy.removed.push((b.game.name.clone(), b.created, b.size));
                true
            }
            Err(e) => {
                log::warn!("couldn't remove an old backup {}: {e}", b.path.display());
                false
            }
        }
    };
    for list in &mut games {
        // How long they are kept (regular ones; "before a restore" ones always stay).
        let regular: Vec<&Backup> = list.iter().filter(|b| b.kind != Kind::BeforeRestore).collect();
        let times: Vec<i64> = regular.iter().map(|b| b.created).collect();
        let mut stays = vec![false; times.len()];
        for keep in limits.keeps(list) {
            stays.iter_mut().zip(keep.stays(&times, now)).for_each(|(s, k)| *s |= k);
        }
        let gone: Vec<Backup> = regular
            .into_iter()
            .zip(stays)
            .filter(|(b, stays)| !stays && !protected(b, list))
            .map(|(b, _)| b.clone())
            .collect();
        for b in &gone {
            if remove(b, &mut tidy) {
                list.retain(|x| x.path != b.path);
            }
        }
        // The size per game: oldest first.
        if let Some(max) = limits.per_game {
            while list.iter().map(|b| b.size).sum::<u64>() > max {
                let Some(old) = list.iter().rev().find(|b| !protected(b, list)).cloned() else { break };
                if !remove(&old, &mut tidy) {
                    break;
                }
                list.retain(|x| x.path != old.path);
            }
            let left: u64 = list.iter().map(|b| b.size).sum();
            if left > max
                && let Some(b) = list.first()
            {
                tidy.over_game.push((b.game.name.clone(), left));
            }
        }
    }
    // The total: the oldest of all games first.
    if let Some(max) = limits.total {
        loop {
            let total: u64 = games.iter().flatten().map(|b| b.size).sum();
            if total <= max {
                break;
            }
            let oldest = games
                .iter()
                .enumerate()
                .flat_map(|(gi, list)| list.iter().filter(|b| !protected(b, list)).map(move |b| (gi, b.clone())))
                .min_by_key(|(_, b)| b.created);
            let Some((gi, b)) = oldest else {
                tidy.over_total = Some(total);
                break;
            };
            if !remove(&b, &mut tidy) {
                tidy.over_total = Some(total);
                break;
            }
            games[gi].retain(|x| x.path != b.path);
        }
    }
    tidy
}

#[cfg(test)]
mod tests {
    use super::archive::tests::plan_of;
    use super::*;
    use std::fs;

    struct Folder {
        _t: tempfile::TempDir,
        saves: PathBuf,
        folder: PathBuf,
    }

    fn folder() -> Folder {
        let t = tempfile::tempdir().unwrap();
        let saves = t.path().join("saves");
        fs::create_dir_all(&saves).unwrap();
        let folder = t.path().join("backups");
        Folder { _t: t, saves, folder }
    }

    /// A backup of `game` made at `when`, with `bytes` of incompressible saves.
    fn make(f: &Folder, game: &str, when: i64, kind: Kind, bytes: usize) -> PathBuf {
        let mut x = when as u64 | 1;
        let data: Vec<u8> = (0..bytes)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        fs::write(f.saves.join("s.sav"), data).unwrap();
        let mut plan = plan_of(&f.saves, &["s.sav"]);
        plan.game.source_id = game.into();
        plan.game.name = format!("Game {game}");
        plan.kind = kind;
        plan.created = when;
        let dir = game_dir(&f.folder, &plan.game);
        let p = new_path(&dir, when);
        archive::write(&p, &plan).unwrap();
        p
    }

    #[test]
    fn layout_and_listing() {
        let f = folder();
        let a = make(&f, "1", 1_000, Kind::Manual, 10);
        let b = make(&f, "1", 2_000, Kind::AfterPlay, 10);
        make(&f, "2", 1_500, Kind::Manual, 10);
        let g = plan_of(&f.saves, &[]).game;
        let g1 = GameRef { source_id: "1".into(), ..g };
        let list = list_game(&f.folder, &g1);
        assert_eq!(list.iter().map(|b| b.path.clone()).collect::<Vec<_>>(), [b.clone(), a.clone()]);
        assert!(a.parent().unwrap().file_name().unwrap().to_string_lossy().ends_with("(steam-1)"));
        // A renamed game keeps its folder.
        let renamed = GameRef { name: "New Name".into(), ..g1.clone() };
        assert_eq!(game_dir(&f.folder, &renamed), a.parent().unwrap());
        assert_eq!(list_all(&f.folder).len(), 2);
        // Two in the same second.
        let p = new_path(a.parent().unwrap(), 1_000);
        assert!(p.to_string_lossy().ends_with("-2.zip"));
    }

    #[test]
    fn keep_the_last_n_oldest_go_first() {
        let f = folder();
        let mut made = vec![];
        for i in 0..7 {
            made.push(make(&f, "1", 1_000 + i, Kind::AfterPlay, 10));
        }
        let undo = make(&f, "1", 500, Kind::BeforeRestore, 10);
        let undo2 = make(&f, "1", 600, Kind::BeforeRestore, 10);
        let undo3 = make(&f, "1", 700, Kind::BeforeRestore, 10);
        let t = enforce(&f.folder, &Limits { keep: Keep::Last(5), ..Default::default() }, &[], 10_000);
        assert_eq!(t.removed.len(), 2);
        assert!(!made[0].exists() && !made[1].exists() && made[2].exists());
        assert!(undo.exists() && undo2.exists() && undo3.exists(), "a restore's undo is never removed");
        assert!(t.summary().unwrap().starts_with("Removed 2 old save backups of Game 1"));
    }

    #[test]
    fn sizes_per_game_and_in_total() {
        let f = folder();
        let a1 = make(&f, "a", 1_000, Kind::Manual, 40_000);
        let a2 = make(&f, "a", 2_000, Kind::Manual, 40_000);
        let a3 = make(&f, "a", 3_000, Kind::Manual, 40_000);
        let t = enforce(
            &f.folder,
            &Limits { keep: Keep::Last(0), per_game: Some(90_000), total: None, ..Default::default() },
            &[],
            10_000,
        );
        assert!(!a1.exists() && a2.exists() && a3.exists(), "{t:?}");
        let b1 = make(&f, "b", 1_500, Kind::Manual, 40_000);
        let b2 = make(&f, "b", 4_000, Kind::Manual, 40_000);
        let t = enforce(
            &f.folder,
            &Limits { keep: Keep::Last(0), per_game: None, total: Some(90_000), ..Default::default() },
            &[],
            10_000,
        );
        // Oldest of all first: b1 (1500), then a2 (2000).
        assert!(!b1.exists() && !a2.exists() && a3.exists() && b2.exists(), "{t:?}");
        assert_eq!(t.removed.len(), 2);
    }

    #[test]
    fn the_newest_and_the_just_made_are_never_removed() {
        let f = folder();
        let old = make(&f, "a", 1_000, Kind::Manual, 50_000);
        let undo = make(&f, "a", 1_500, Kind::BeforeRestore, 50_000);
        let new = make(&f, "a", 2_000, Kind::Manual, 50_000);
        let t = enforce(
            &f.folder,
            &Limits { keep: Keep::Last(1), per_game: Some(10), total: Some(10), ..Default::default() },
            std::slice::from_ref(&new),
            10_000,
        );
        assert!(!old.exists() && undo.exists() && new.exists());
        assert!(!t.over_game.is_empty() && t.over_total.is_some());
        let s = t.summary().unwrap();
        assert!(s.contains("bigger than your limit per game") && s.contains("over your total limit"), "{s}");
    }

    /// By age, one backup a game keeps is always its newest, and a restore's undo never goes.
    #[test]
    fn old_backups_go_by_age_but_never_the_newest_or_an_undo() {
        let f = folder();
        let day = super::super::rules::DAY;
        let now = 1_800_000_000;
        let old = make(&f, "a", now - 40 * day, Kind::Manual, 10);
        let undo = make(&f, "a", now - 39 * day, Kind::BeforeRestore, 10);
        let new = make(&f, "a", now - 2 * day, Kind::AfterPlay, 10);
        let only = make(&f, "b", now - 90 * day, Kind::Manual, 10);
        let t = enforce(&f.folder, &Limits { keep: Keep::Days(30), ..Default::default() }, &[], now);
        assert!(!old.exists() && undo.exists() && new.exists() && only.exists(), "{t:?}");
        assert_eq!(t.removed.len(), 1);
    }

    /// A game told to keep every backup does, whatever the others keep.
    #[test]
    fn a_games_own_choice_stands_over_the_others() {
        let f = folder();
        let a: Vec<PathBuf> = (1..4).map(|i| make(&f, "a", i * 1_000, Kind::Manual, 10)).collect();
        let b: Vec<PathBuf> = (1..4).map(|i| make(&f, "b", i * 1_000, Kind::Manual, 10)).collect();
        let key = list_all(&f.folder).iter().map(|l| l[0].game.key()).find(|k| k.ends_with("-a")).unwrap();
        let limits = Limits { keep: Keep::Last(1), games: [(key, Keep::Last(0))].into(), ..Default::default() };
        let t = enforce(&f.folder, &limits, &[], 10_000);
        assert!(a.iter().all(|p| p.exists()), "{t:?}");
        assert_eq!(b.iter().map(|p| p.exists()).collect::<Vec<_>>(), [false, false, true]);
        // By its name, for backups of no game in the library (its id changed).
        let names: Vec<String> =
            list_all(&f.folder).iter().map(|l| crate::saves_app::name_key(&l[0].game.name)).collect();
        let key = list_all(&f.folder).iter().map(|l| l[0].game.key()).find(|k| k.ends_with("-a")).unwrap();
        let named = Limits {
            keep: Keep::Last(1),
            named: names.into_iter().map(|n| (n, vec![Keep::Last(0)])).collect(),
            ..Default::default()
        };
        assert!(enforce(&f.folder, &named, &[], 10_000).removed.is_empty());
        let owned = Limits { owned: [key].into(), ..named };
        assert_eq!(enforce(&f.folder, &owned, &[], 10_000).removed.len(), 2, "another game of that name");
    }

    /// A choice found only by the game's name keeps more backups than the certain one, or changes
    /// nothing; one made for the game itself is the only one asked.
    #[test]
    fn a_choice_found_by_name_never_removes_more() {
        let f = folder();
        for i in 1..5 {
            make(&f, "a", i * 1_000, Kind::Manual, 10);
        }
        let first = list_all(&f.folder)[0][0].clone();
        let (key, name) = (first.game.key(), crate::saves_app::name_key(&first.game.name));
        let removed = |l: &Limits| enforce(&f.folder, l, &[], 10_000).removed.len();
        let every = Limits::default();
        // The library has the game: a choice of a game of its name, now gone.
        let here = Limits { owned: [key.clone()].into(), ..every.clone() };
        let less = Limits { maybe: [(key.clone(), vec![Keep::Last(1)])].into(), ..here.clone() };
        assert_eq!(removed(&less), 0);
        let more = Limits {
            keep: Keep::Last(1),
            maybe: [(key.clone(), vec![Keep::Last(2), Keep::Last(0)])].into(),
            ..here.clone()
        };
        assert_eq!(removed(&more), 0);
        // It doesn't: its own choice stands, whatever a game of its name has.
        let gone = Limits {
            games: [(key.clone(), Keep::Last(0))].into(),
            named: [(name.clone(), vec![Keep::Last(1)])].into(),
            ..every.clone()
        };
        assert_eq!(removed(&gone), 0);
        assert_eq!(removed(&Limits { named: [(name, vec![Keep::Last(1)])].into(), ..every }), 0);
        // One made for the game itself.
        let own = Limits { games: [(key.clone(), Keep::Last(3))].into(), ..more };
        assert_eq!(removed(&own), 1);
    }

    #[test]
    fn how_long_ago_reads_plainly() {
        let now = 1_800_000_000;
        for (s, want) in [
            (0, "just now"),
            (119, "just now"),
            (120, "2 minutes ago"),
            (3_600, "an hour ago"),
            (7_200, "2 hours ago"),
            (90_000, "yesterday"),
            (3 * 86_400, "3 days ago"),
        ] {
            assert_eq!(ago_label(now - s, now), want);
        }
        assert_eq!(ago_label(now + 50, now), "just now", "a clock set back");
        let y = local(now).0;
        assert_eq!(day_label_in(now, y + 1), format!("{} {y}", day_label_in(now, y)));
    }

    /// With the clock set back, a backup just made has an earlier time than the ones before it:
    /// still never the one removed.
    #[test]
    fn a_backup_made_with_the_clock_set_back_is_kept() {
        let f = folder();
        let later = make(&f, "a", 3_000, Kind::Manual, 10);
        let earlier = make(&f, "a", 2_000, Kind::Manual, 10);
        let made = make(&f, "a", 1_000, Kind::Manual, 10);
        let t = enforce(
            &f.folder,
            &Limits { keep: Keep::Last(1), ..Default::default() },
            std::slice::from_ref(&made),
            10_000,
        );
        assert!(made.exists() && later.exists() && !earlier.exists(), "{t:?}");
    }

    #[test]
    fn strangers_in_the_folder_are_left_alone() {
        let f = folder();
        let mine = make(&f, "a", 1_000, Kind::Manual, 10);
        let dir = mine.parent().unwrap().to_path_buf();
        fs::write(dir.join("broken.zip"), b"not a zip").unwrap();
        fs::write(dir.join("notes.txt"), b"mine").unwrap();
        fs::create_dir_all(f.folder.join("Holiday photos (2019)")).unwrap();
        fs::write(f.folder.join("Holiday photos (2019)/a.zip"), b"x").unwrap();
        fs::write(dir.join("2026-01-02_03-04-05-2.zip.part"), b"half").unwrap();
        fs::write(dir.join("download.zip.part"), b"someone else's").unwrap();
        fs::write(f.folder.join("Holiday photos (2019)/2026-01-02_03-04-05.zip.part"), b"x").unwrap();
        for i in 0..5 {
            make(&f, "a", 2_000 + i, Kind::Manual, 10);
        }
        enforce(
            &f.folder,
            &Limits { keep: Keep::Last(1), per_game: Some(1), total: Some(1), ..Default::default() },
            &[],
            10_000,
        );
        clean_parts(&f.folder);
        assert!(dir.join("broken.zip").exists() && dir.join("notes.txt").exists());
        assert!(f.folder.join("Holiday photos (2019)/a.zip").exists());
        assert!(!dir.join("2026-01-02_03-04-05-2.zip.part").exists());
        assert!(dir.join("download.zip.part").exists());
        assert!(f.folder.join("Holiday photos (2019)/2026-01-02_03-04-05.zip.part").exists());
    }

    #[test]
    fn names_are_safe() {
        assert_eq!(safe_name("../Evil/Game: X"), "_Evil_Game_ X");
        assert_eq!(safe_name("   "), "Game");
        assert_eq!(safe_name(".hidden"), "hidden");
    }
}
