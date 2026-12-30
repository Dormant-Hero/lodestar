//! The backup folder: one folder per game, `<name> (<source>-<source id>)`, holding one zip per
//! backup named by when it was made (`2026-12-17_20-15-04.zip`, local time). The folder describes
//! itself (every zip carries its index), so nothing else is needed to list or restore it.
//!
//! The limits (how long each game's are kept: `rules::Keep`, a size per game, a size in total) remove the oldest
//! backups first and say what they removed. Never removed: the backup just made, a game's newest
//! backup, its newest that isn't only settings, the newest from each place it kept saves in and one that held far more there than those
//! after it (`always_kept`: the game may have been started in a new, empty Wine prefix since), of a memory card the
//! newest with each game's saves (`card_kept`), the
//! one it was last restored from (`worker`), any
//! "before a restore" backup (it may hold the only copy of saves the player had; a restore never
//! keeps two the same, and only the player removes them; but those from when another of the player's
//! PCs' saves came unasked go once they are old and newer ones are there: `old_from_other_pcs`; sooner when a
//! game's take a lot of space: `spare_from_other_pcs`), and
//! anything that isn't a readable Lodestar backup of the game in its own folder (an unreadable zip is
//! never taken for an old one).

use super::archive::{self, GameRef, Index, Kind};
use super::emu::card;
use super::manifest::Manifest;
use super::rules::Keep;
use std::cell::OnceCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A backup on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    pub game: GameRef,
    pub created: i64,
    /// What the clock said then (`Index::clock`), mostly the same.
    pub clock: i64,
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
    /// It has only the game's settings: `Index::settings`, or all its files are settings or logs by
    /// their names (a backup from before that was told by them too). The list may know better
    /// ([`Backup::check_settings`]).
    pub settings: bool,
    /// A folder of its saves couldn't be read (`Index::partial`).
    pub partial: bool,
    /// The launcher's name for it, when the player gave it another (`Index::store_name`).
    pub store_name: String,
    /// An emulated game's console (`Index::console`).
    pub console: String,
    /// Its save folders, as they were when it was made, and the bytes it holds from each.
    pub roots: Vec<(PathBuf, u64)>,
    /// The same without the files that are settings or logs; none for one with only settings.
    pub save_roots: Vec<(PathBuf, u64)>,
    /// Its files that are settings or logs by their names alone.
    pub by_name: Vec<ByName>,
    /// The copy of the saves here from when another PC's came ([`archive::OtherPc`]).
    pub other_pc: bool,
    /// … without asking the player ([`archive::OtherPc`]): kept long, but not
    /// for good.
    pub may_go: bool,
}

/// A file told to be settings or a log by its name alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByName {
    pub path: PathBuf,
    pub bytes: u64,
    /// The player added its folder, or the file itself, to the game's save folders (not known in older
    /// backups).
    pub added: archive::Added,
}

impl Backup {
    /// Why it was made, for a list of backups.
    pub fn label(&self) -> &'static str {
        if self.other_pc { "Before saves from another PC" } else { self.kind.label() }
    }

    /// What is missing in it, for a list of backups (nothing for most).
    pub fn lacks(&self) -> &'static str {
        match (self.settings, self.partial) {
            (true, _) => " · only its settings",
            (_, true) => " · a folder couldn't be backed up",
            _ => "",
        }
    }

    /// How many Steam accounts it holds saves of (`…/userdata/<account>/…`, one for each).
    pub fn steam_accounts(&self) -> usize {
        let account = |p: &PathBuf| {
            let parts: Vec<_> = p.iter().map(|n| n.to_string_lossy()).collect();
            // (A folder above Steam's may have that name too.)
            let of = parts.windows(2).rfind(|w| {
                w[0].eq_ignore_ascii_case("userdata") && !w[1].is_empty() && w[1].bytes().all(|b| b.is_ascii_digit())
            })?;
            Some(of[1].to_string())
        };
        self.roots.iter().filter_map(|(r, _)| account(r)).collect::<std::collections::BTreeSet<_>>().len()
    }

    fn of(path: PathBuf, idx: &Index, size: u64) -> Backup {
        // (A folder none of whose files could go in the backup says nothing.)
        let held = |counts: &dyn Fn(&archive::FileRec) -> bool| -> Vec<(PathBuf, u64)> {
            let mut roots: Vec<Option<u64>> = vec![None; idx.roots.len()];
            for f in idx.files.iter().filter(|f| counts(f)) {
                if let Some(bytes) = roots.get_mut(f.root) {
                    *bytes = Some(bytes.unwrap_or(0).saturating_add(f.size));
                }
            }
            let roots = idx.roots.iter().zip(roots);
            roots.filter_map(|(r, bytes)| Some((PathBuf::from(&r.path), bytes?))).collect()
        };
        let settings = idx.settings || only_settings(idx);
        let no_save = |f: &archive::FileRec| idx.console.is_empty() && super::names::surely_no_save(file_name(&f.rel));
        Backup {
            path,
            game: idx.game.clone(),
            created: idx.created,
            clock: idx.clock.unwrap_or(idx.created),
            kind: idx.kind,
            size,
            files: idx.files.len(),
            saves_bytes: idx.bytes(),
            newer: idx.format > archive::FORMAT,
            list: idx.list.clone(),
            store_name: idx.store_name.clone(),
            console: idx.console.clone(),
            settings,
            partial: idx.partial,
            other_pc: idx.other_pc.is_some(),
            may_go: idx.kind == Kind::BeforeRestore && idx.other_pc.as_ref().is_some_and(|o| !o.asked),
            roots: held(&|_| true),
            save_roots: held(&|f| !settings && !no_save(f)),
            by_name: (idx.files.iter().filter(|f| no_save(f)))
                .filter_map(|f| {
                    let r = idx.roots.get(f.root)?;
                    Some(ByName { path: Path::new(&r.path).join(&f.rel), bytes: f.size, added: r.added })
                })
                .collect(),
        }
    }

    /// Told by the names of its files alone, it may be of the game's saves after all: where the list
    /// names such a file as one, and in the player's own folders (`own`), as they know best.
    pub fn check_settings(&mut self, own: &[PathBuf], m: Option<&Manifest>) {
        if !self.settings || self.newer {
            return;
        }
        let chosen = self.roots.iter().any(|(r, _)| own.iter().any(|o| o.starts_with(r) || r.starts_with(o)));
        let entry = self.entry(m);
        if (chosen || entry.is_some())
            && let Ok(idx) = archive::read_index(&self.path)
            && (chosen || idx.files.iter().any(|f| entry.is_some_and(|e| e.names_save(file_name(&f.rel)))))
        {
            self.settings = idx.settings;
        }
    }

    /// The list's entry for its game.
    fn entry<'a>(&self, m: Option<&'a Manifest>) -> Option<&'a super::manifest::Entry> {
        let names = [&self.list, &self.store_name, &self.game.name].map(String::as_str);
        let names: Vec<&str> = names.into_iter().filter(|n| !n.is_empty()).collect();
        m.and_then(|m| m.find(None, None, &names))
    }

    /// Of its files that are settings by their names, those that may be saves all the same, for the
    /// limits: named as one by the list, or in a folder a player added (`own`: every game's, as a game
    /// may have had another id then). Those of a game the list doesn't know, or while there is no list,
    /// too: nothing says they aren't. A log only when the list or the player names that very file.
    fn may_be_saves(&self, own: &[PathBuf], m: Option<&Manifest>) -> Vec<(PathBuf, u64)> {
        if self.by_name.is_empty() {
            return vec![];
        }
        let entry = self.entry(m);
        let may = |f: &&ByName| {
            let name = f.path.file_name().unwrap_or_default().to_string_lossy();
            entry.is_some_and(|e| e.names_save(&name))
                || f.added == archive::Added::Files
                || own.contains(&f.path)
                || !super::names::is_log(&name)
                    && (entry.is_none()
                        || f.added == archive::Added::Folder
                        || own.iter().any(|o| f.path.starts_with(o)))
        };
        self.by_name.iter().filter(may).map(|f| (f.path.clone(), f.bytes)).collect()
    }

    /// What a restore of it puts back.
    pub fn what(&self) -> &'static str {
        if self.settings { "settings" } else { "saves" }
    }

    /// The launcher's name for its game ([`launcher_name`]).
    pub fn launcher_name(&self) -> &str {
        launcher_name(&self.game, &self.store_name)
    }

    /// It holds saves from a folder `other` does too.
    pub fn shares_a_folder(&self, other: &Backup) -> bool {
        self.roots.iter().any(|(r, _)| other.roots.iter().any(|(o, _)| o == r))
    }
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// All its files are settings or logs by their names.
fn only_settings(idx: &Index) -> bool {
    !idx.files.is_empty()
        && idx.console.is_empty()
        && idx.files.iter().all(|f| super::names::surely_no_save(file_name(&f.rel)))
}

/// A folder however its path is spelled (through a link, or a drive mounted at two paths): the
/// deepest part of it that is there now (its device and number), and the rest of the path.
type Spot = (u64, u64, PathBuf);

fn spot(folder: &Path) -> Spot {
    use std::os::unix::fs::MetadataExt;
    for dir in folder.ancestors() {
        if let (Ok(m), Ok(rest)) = (std::fs::metadata(dir), folder.strip_prefix(dir)) {
            return (m.dev(), m.ino(), rest.to_path_buf());
        }
    }
    (0, 0, folder.to_path_buf())
}

/// A backup holding over this many times what a later one does may have saves the later one lost.
pub const FAR_MORE: u64 = 4;

/// Backups kept only for a save folder beside others the game had: at most so many for one place.
const BESIDE: usize = 3;

/// The bytes the backups kept so far hold from each folder, at most.
#[derive(Default)]
struct Most(std::collections::HashMap<Spot, u64>);

impl Most {
    /// `bytes` from `at` are the first from there, or far more than any kept.
    fn beaten(&self, at: &Spot, bytes: u64) -> bool {
        self.0.get(at).is_none_or(|m| bytes > m.saturating_mul(FAR_MORE))
    }

    fn add(&mut self, at: Spot, bytes: u64) {
        let m = self.0.entry(at).or_default();
        *m = bytes.max(*m);
    }
}

/// The regular backups of a game (`list`, newest first) no limit removes: its newest; the newest
/// from each place it kept saves in; and one that holds over [`FAR_MORE`] times what those kept
/// after it do from a place (the prefix was emptied, or made again at the same path).
///
/// A place is the folder a save folder is in: a game may make a folder for each save slot, and
/// would keep a backup for every slot ever deleted. Save folders beside each other can be places
/// too, though (`~/saves/old` and `~/saves/new`), so each counts as one as well, for up to
/// [`BESIDE`] backups of a place.
///
/// The same again for the saves alone: settings and logs, however many bytes, stand for no save that
/// was there before. And for each file that looks like settings but may be a save
/// ([`Backup::may_be_saves`]), as nothing beside it stands for it.
fn always_kept(list: &[Backup], own: &[PathBuf], m: Option<&Manifest>) -> Vec<PathBuf> {
    let mut kept = kept_by(list.iter().map(|b| (b, b.roots.clone())));
    let saves = list.iter().map(|b| (b, b.save_roots.clone()));
    kept.extend(kept_by(saves.filter(|(_, s)| !s.is_empty())));
    let unsure = list.iter().map(|b| (b, b.may_be_saves(own, m)));
    kept.extend(kept_by(unsure.filter(|(_, s)| !s.is_empty())));
    kept.sort_by(|a, b| b.cmp(a));
    kept.dedup();
    kept
}

/// Those no limit removes, going by the bytes each holds from its folders (or files).
fn kept_by<'a>(list: impl Iterator<Item = (&'a Backup, Vec<(PathBuf, u64)>)>) -> Vec<PathBuf> {
    let (mut places, mut folders) = (Most::default(), Most::default());
    let mut beside: HashMap<Spot, usize> = HashMap::new();
    let mut kept = vec![];
    for (b, held) in list.filter(|(b, _)| b.kind != Kind::BeforeRestore) {
        // By place: the bytes, and the save folders in it.
        let mut holds: HashMap<Spot, (u64, HashMap<Spot, u64>)> = HashMap::new();
        for (root, bytes) in &held {
            let (sum, folders) = holds.entry(spot(root.parent().unwrap_or(root))).or_default();
            *sum = sum.saturating_add(*bytes);
            let one = folders.entry(spot(root)).or_default();
            *one = one.saturating_add(*bytes);
        }
        let place = holds.iter().any(|(at, (bytes, _))| places.beaten(at, *bytes));
        let next_to: Vec<Spot> = holds
            .iter()
            .filter(|(at, (_, in_it))| {
                beside.get(at).is_none_or(|n| *n < BESIDE) && in_it.iter().any(|(f, bytes)| folders.beaten(f, *bytes))
            })
            .map(|(at, _)| at.clone())
            .collect();
        if !(kept.is_empty() || place || !next_to.is_empty()) {
            continue;
        }
        kept.push(b.path.clone());
        // One this Lodestar can't restore stands for no other.
        if b.newer {
            continue;
        }
        if !place {
            next_to.into_iter().for_each(|at| *beside.entry(at).or_default() += 1);
        }
        for (at, (bytes, in_it)) in holds {
            places.add(at, bytes);
            in_it.into_iter().for_each(|(f, bytes)| folders.add(f, bytes));
        }
    }
    kept
}

/// The regular backups of a memory card (`list`, newest first) no limit removes: for each save on them the newest that
/// has it, and one where it is far larger. A card is as large with one game on it as with fifty, so what
/// [`always_kept`] goes by says nothing of the games. Reads the cards in the backups.
fn card_kept(list: &[Backup]) -> HashSet<PathBuf> {
    let mut most: HashMap<(String, bool), u64> = HashMap::new();
    let mut kept = HashSet::new();
    for b in list.iter().filter(|b| b.kind != Kind::BeforeRestore && !b.newer) {
        let Some((card, _)) = card::saved::of_backup(&b.path, &b.game.key()) else { continue };
        for s in &card.saves {
            // (One that looks half written stands for no whole one.)
            let at = most.entry((s.folder.clone(), card.damage.saves.contains(&s.folder)));
            match at {
                Entry::Occupied(m) if s.bytes() <= m.get().saturating_mul(FAR_MORE) => {}
                at => {
                    at.insert_entry(s.bytes());
                    kept.insert(b.path.clone());
                }
            }
        }
    }
    kept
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

/// The day of `ts`, after "from": "today", "yesterday", "17 Dec".
pub fn day_word(ts: i64, now: i64) -> String {
    let day = |t: i64| {
        let (y, m, d, ..) = local(t);
        (y, m, d)
    };
    match day(ts) {
        d if d == day(now) => "today".into(),
        d if d == day(now - 86_400) => "yesterday".into(),
        _ => day_label_in(ts, local(now).0),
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
    if out.chars().count() > LONGEST {
        out = cut(&out, LONGEST, usize::MAX);
    }
    if out.is_empty() { "Game".into() } else { out }
}

/// The most characters of a game's name, or of its key, in a folder's name.
const LONGEST: usize = 80;
/// … and the most bytes of its key there: a folder's whole name may have 255.
const KEY_BYTES: usize = 120;

/// As much of the beginning of `s` as fits in both.
fn cut(s: &str, chars: usize, bytes: usize) -> String {
    let fits = |(i, c): &(usize, char)| i + c.len_utf8() <= bytes;
    s.char_indices().take(chars).take_while(fits).map(|(_, c)| c).collect::<String>().trim_end().to_string()
}

/// The end of a game's folder: its key. One too long is cut and gets a short checksum, as the keys of two
/// games may begin alike.
fn dir_suffix(key: &str) -> String {
    use sha2::Digest;
    if !is_long(key) {
        return plain_suffix(key);
    }
    let sum = archive::hex(&sha2::Sha256::digest(key.as_bytes())[..4]);
    format!(" ({} {sum})", cut(&safe_name(key), LONGEST - 9, KEY_BYTES - 9))
}

fn is_long(key: &str) -> bool {
    key.chars().count() > LONGEST || key.len() > KEY_BYTES
}

/// … as folders had it before that: a long key was only cut, and several games had one folder.
fn plain_suffix(key: &str) -> String {
    format!(" ({})", safe_name(key))
}

/// Backups in another game's folder that are a game's own: both had one Lutris number, before
/// Lodestar told such games apart ([`super::number`]). They stay where they are and count as made
/// under that game's own id, whatever their index says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split(Vec<Theirs>);

/// Of the backups made under `key`, those of the game the launcher calls one of `names`
/// (`name_key`s) are `id`'s.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Theirs {
    key: String,
    names: Vec<String>,
    id: String,
}

impl Split {
    pub fn add<'a>(&mut self, key: &str, names: impl IntoIterator<Item = &'a str>, id: &str) {
        let names = names.into_iter().map(crate::saves_app::name_key).filter(|n| !n.is_empty()).collect();
        let new = Theirs { key: key.to_string(), names, id: id.to_string() };
        if !self.0.contains(&new) {
            self.0.push(new);
        }
    }

    pub fn extend(&mut self, other: Split) {
        for t in other.0 {
            if !self.0.contains(&t) {
                self.0.push(t);
            }
        }
    }

    /// The game a backup is of, by its index: its game and the launcher's name for it.
    pub fn game(&self, game: &GameRef, store_name: &str) -> GameRef {
        let mut game = game.clone();
        if !self.0.is_empty() {
            let (key, name) = (game.key(), crate::saves_app::name_key(launcher_name(&game, store_name)));
            if let Some(t) = self.0.iter().find(|t| t.key == key && t.names.contains(&name)) {
                game.source_id = t.id.clone();
            }
        }
        game
    }

    fn apply(&self, list: &mut [Backup]) {
        for b in list.iter_mut().filter(|_| !self.0.is_empty()) {
            b.game = self.game(&b.game, &b.store_name);
        }
    }
}

/// The name the launcher had for a backup's game (the player's own one in those from before that
/// was kept).
fn launcher_name<'a>(game: &'a GameRef, store_name: &'a str) -> &'a str {
    if store_name.is_empty() { &game.name } else { store_name }
}

/// The game's folder in `folder`: the one already there for its key (the name may have
/// changed since), else a new name.
pub fn game_dir(folder: &Path, game: &GameRef) -> PathBuf {
    let key = game.key();
    let holds = |d: &PathBuf| list_dir(d).iter().any(|b| b.game.key() == key);
    let suffix = dir_suffix(&key);
    let there = dir_of(folder, &suffix).or_else(|| dirs_of(folder, &key).into_iter().find(holds));
    // (255 bytes, less a few for a file system that allows fewer.)
    let name = || cut(&safe_name(&game.name), LONGEST, 250 - suffix.len());
    there.unwrap_or_else(|| folder.join(format!("{}{suffix}", name())))
}

/// The folder in `folder` whose name ends in `suffix` ([`dir_suffix`]).
fn dir_of(folder: &Path, suffix: &str) -> Option<PathBuf> {
    ending(folder, suffix).into_iter().next()
}

fn ending(folder: &Path, suffix: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(folder) else { return vec![] };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(suffix))
        .map(|e| e.path())
        .filter(|p| super::walk::kind_of(p) == super::walk::Kind::Dir)
        .collect();
    v.sort();
    v
}

/// The folders that may have backups of the game `key`: its own; and for a long key those from before it had a
/// checksum there, which other games may share.
fn dirs_of(folder: &Path, key: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = dir_of(folder, &dir_suffix(key)).into_iter().collect();
    if is_long(key) {
        v.extend(ending(folder, &plain_suffix(key)));
    }
    v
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
pub fn list_game(folder: &Path, game: &GameRef, split: &Split) -> Vec<Backup> {
    let key = game.key();
    let from = split.0.iter().filter(|t| t.id == game.source_id).map(|t| t.key.clone());
    let mut keys: Vec<String> = std::iter::once(key.clone()).chain(from).collect();
    keys.sort();
    keys.dedup();
    let mut v = vec![];
    for k in keys {
        let mut one: Vec<Backup> = dirs_of(folder, &k).iter().flat_map(|d| list_dir(d)).collect();
        one.retain(|b| b.game.key() == k);
        split.apply(&mut one);
        v.extend(one);
    }
    v.retain(|b| b.game.key() == key);
    newest_first(&mut v);
    v
}

fn newest_first(v: &mut [Backup]) {
    v.sort_by(|a, b| b.created.cmp(&a.created).then(b.path.cmp(&a.path)));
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
    newest_first(&mut v);
    v
}

/// Every game's backups (each newest first).
pub fn list_all(folder: &Path, split: &Split) -> Vec<Vec<Backup>> {
    let Ok(rd) = std::fs::read_dir(folder) else { return vec![] };
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| super::walk::kind_of(p) == super::walk::Kind::Dir)
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(')')))
        .collect();
    dirs.sort();
    // One list for each game, wherever its backups are. (Two folders of one game stay apart unless Lodestar made
    // them so: a long key's, or a game's that had another's number.)
    let mut at: std::collections::HashMap<(String, Option<usize>), usize> = Default::default();
    let mut all: Vec<Vec<Backup>> = vec![];
    for (n, d) in dirs.iter().enumerate() {
        let name = d.file_name().unwrap_or_default().to_string_lossy();
        let mut v = list_dir(d);
        // A folder holds the backups of the game it is named for (or several, by long keys that begin alike);
        // anything else in it is left alone.
        v.retain(|b| {
            let key = b.game.key();
            name.ends_with(&plain_suffix(&key)) || is_long(&key) && name.ends_with(&dir_suffix(&key))
        });
        split.apply(&mut v);
        for b in v {
            let key = b.game.key();
            let apart = (split.0.is_empty() && !is_long(&key)).then_some(n);
            let i = *at.entry((key, apart)).or_insert(all.len());
            if i == all.len() {
                all.push(vec![]);
            }
            all[i].push(b);
        }
    }
    all.iter_mut().for_each(|v| newest_first(v));
    all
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

/// The folders of games' backups in `folder`, by their names (`<name> (<source>-<id>)`): all of it that is
/// Lodestar's. The rest may be anything, games' saves too, when the player chose a folder that was in use.
pub fn game_dirs(folder: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(folder) else { return vec![] };
    let ours = |name: &str| {
        let source = |key: &str| key.split_once('-').is_some_and(|(s, _)| crate::model::Source::from_key(s).is_some());
        name.ends_with(')') && name.match_indices(" (").any(|(i, _)| source(&name[i + 2..]))
    };
    rd.flatten()
        .filter(|e| ours(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| super::walk::kind_of(p) == super::walk::Kind::Dir)
        .collect()
}

/// The folder a player's choice of `dir` for the backups means: `dir` itself when it is new, empty or has
/// backups already, else one of their own in it, as what else is there may be saves.
pub fn folder_in(dir: &Path) -> PathBuf {
    let empty = std::fs::read_dir(dir).map_or(!dir.exists(), |mut rd| rd.next().is_none());
    if empty || !game_dirs(dir).is_empty() { dir.to_path_buf() } else { dir.join("Lodestar save backups") }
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
    /// The choices of the library's games for their backups under another id (the player said those
    /// are theirs): by that id's key.
    pub linked: std::collections::HashMap<String, Vec<Keep>>,
    /// Choices that may be meant for backups of a game the library no longer has, by its names
    /// (`saves_app::name_key`).
    pub named: std::collections::HashMap<String, Vec<Keep>>,
    pub per_game: Option<u64>,
    pub total: Option<u64>,
    /// Backups in another game's folder.
    pub split: Split,
    /// Games (by key) whose number may have been another's, not looked into yet: with backups of
    /// several launcher names under it, none is removed.
    pub unsure: std::collections::HashSet<String>,
    /// Kept whatever the limits say: those the player is about to restore, and those last restored.
    pub wanted: std::collections::HashSet<PathBuf>,
    /// The save folders the player added, of every game.
    pub own: Vec<PathBuf>,
    /// What one game's copies from when another PC's saves came may take before they go sooner ([`FROM_PCS_MOST`]).
    /// None: none goes for its size.
    pub from_pcs: Option<u64>,
    /// Games (by key) whose saves are being restored, or are coming from another PC: none of those copies goes for
    /// its size meanwhile.
    pub busy: std::collections::HashSet<String>,
    /// Save backups are off: only those copies go, and every other backup stays as it is.
    pub only_copies: bool,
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
            own: c.own.values().flatten().cloned().collect(),
            from_pcs: Some(FROM_PCS_MOST),
            only_copies: !c.enabled,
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
        v.extend(self.linked.get(&key).into_iter().flatten());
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
    /// The same of the copies from when another PC's saves came that went for their size. Not said each time, as it
    /// may be after every play there: Settings tells the rule.
    pub thinned: Vec<(String, i64, u64)>,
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
                "{name}'s save backups ({}) are over your limit per game. Those left are always kept. To make room, \
                 remove the ones you don't need on the Save backups page.",
                super::size_label(*bytes)
            ));
        }
        if let Some(b) = self.over_total {
            parts.push(format!(
                "Your save backups ({}) are over your total limit. Those left are always kept. To make room, \
                 remove the ones you don't need on the Save backups page.",
                super::size_label(b)
            ));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

/// How many of the copies made when another PC's saves came ([`Backup::may_go`]) stay in any case, and how long.
const FROM_PCS_KEPT: usize = 5;
const FROM_PCS_DAYS: i64 = 30;

/// Those of a game's backups (`list`, newest first) that aren't needed any more: many newer ones are there, they
/// are old, and each week's newest stays (a run of bad saves can't push out the last good ones) as long as they all
/// together are within `most`, the player's own limit.
fn old_from_other_pcs(list: &[Backup], now: i64, most: Option<u64>) -> Vec<Backup> {
    let week = |b: &Backup| b.clock.div_euclid(7 * 86_400);
    let ours: Vec<&Backup> = list.iter().filter(|b| b.may_go).collect();
    let goes = |(i, b): &(usize, &&Backup)| {
        let old = now.saturating_sub(b.clock) > FROM_PCS_DAYS * 86_400;
        let so_far: u64 = ours[..=*i].iter().map(|b| b.size).sum();
        let spare = ours[..*i].iter().any(|x| week(x) == week(b)) || most.is_some_and(|m| so_far > m);
        *i >= FROM_PCS_KEPT && old && spare
    };
    ours.iter().enumerate().filter(goes).map(|(_, b)| (*b).clone()).collect()
}

/// Over this, a game's copies from when another PC's saves came go before they are old.
pub const FROM_PCS_MOST: u64 = 5 * 1024 * 1024 * 1024;

/// Those of a game's backups (`list`, newest first) that may go when such copies take too much space, oldest first:
/// all but the last ones and each week's newest (also its newest without a folder that couldn't be read). By their
/// order alone, whatever the clock says now.
fn spare_from_other_pcs(list: &[Backup]) -> Vec<Backup> {
    let week = |b: &Backup| b.clock.div_euclid(7 * 86_400);
    let ours: Vec<&Backup> = list.iter().filter(|b| b.may_go).collect();
    let newest = |i: usize, whole: bool| {
        !ours[..i].iter().any(|x| week(x) == week(ours[i]) && !(whole && x.partial)) && !(whole && ours[i].partial)
    };
    let goes = |i: &usize| *i >= FROM_PCS_KEPT && !newest(*i, false) && !newest(*i, true);
    (0..ours.len()).rev().filter(goes).map(|i| ours[i].clone()).collect()
}

/// What counts against the size limits. Not the copies from when another PC's saves came: they go by their own rule,
/// and would push out the player's backups.
fn counted(list: &[Backup]) -> u64 {
    list.iter().filter(|b| !b.may_go).map(|b| b.size).sum()
}

/// Bring the folder within the limits (see the module notes). `just_made` is never removed, nor one
/// that waits to be restored ([`Limits::wanted`]). `m`: the list, for what of a backup is saves.
pub fn enforce(folder: &Path, m: Option<&Manifest>, limits: &Limits, just_made: &[PathBuf], now: i64) -> Tidy {
    let mut tidy = Tidy::default();
    let mut games = list_all(folder, &limits.split);
    // (Backups name the folders without links in them.)
    let real = limits.own.iter().filter_map(|p| std::fs::canonicalize(p).ok());
    let own: Vec<PathBuf> = limits.own.iter().cloned().chain(real).collect();
    let mut kept: std::collections::HashSet<PathBuf> =
        games.iter().flat_map(|list| always_kept(list, &own, m)).collect();
    // A backup without a folder that couldn't be read stands for none that has all.
    for list in games.iter().filter(|l| l.iter().any(|b| b.partial)) {
        let whole: Vec<Backup> = list.iter().filter(|b| !b.partial).cloned().collect();
        kept.extend(always_kept(&whole, &own, m));
    }
    for list in games.iter().filter(|l| l.first().is_some_and(|b| limits.unsure.contains(&b.game.key()))) {
        let mut names: Vec<String> = list.iter().map(|b| crate::saves_app::name_key(b.launcher_name())).collect();
        names.sort();
        names.dedup();
        if names.len() > 1 {
            kept.extend(list.iter().map(|b| b.path.clone()));
        }
    }
    // (Read only when one of a card's would go.)
    let mut cards: HashMap<String, (Vec<Backup>, OnceCell<HashSet<PathBuf>>)> = HashMap::new();
    for b in games.iter().flatten().filter(|b| card::is_key(&b.game.key())) {
        cards.entry(b.game.key()).or_default().0.push(b.clone());
    }
    cards.values_mut().for_each(|(list, _)| newest_first(list));
    let on_card = |b: &Backup| {
        let its = cards.get(&b.game.key());
        its.is_some_and(|(list, kept)| kept.get_or_init(|| card_kept(list)).contains(&b.path))
    };
    let protected = |b: &Backup| {
        let asked = just_made.contains(&b.path) || limits.wanted.contains(&b.path);
        asked || b.kind == Kind::BeforeRestore || kept.contains(&b.path) || on_card(b)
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
    let stays = |b: &Backup| just_made.contains(&b.path) || limits.wanted.contains(&b.path) || kept.contains(&b.path);
    for list in &mut games {
        // Those from when another PC's saves came: one after every play there would pile up.
        for b in old_from_other_pcs(list, now, limits.per_game.or(limits.total)) {
            if !stays(&b) && remove(&b, &mut tidy) {
                list.retain(|x| x.path != b.path);
            }
        }
        // Sooner when they take a lot, and then no more than has to go.
        let most = limits.from_pcs.filter(|_| !list.iter().any(|b| limits.busy.contains(&b.game.key())));
        for b in most.map(|_| spare_from_other_pcs(list)).unwrap_or_default() {
            let all: u64 = list.iter().filter(|b| b.may_go).map(|b| b.size).sum();
            if most.is_none_or(|most| all <= most) {
                break;
            }
            if stays(&b) {
                continue;
            }
            // (One that can't be removed: no newer one goes in its place.)
            if !remove(&b, &mut tidy) {
                break;
            }
            tidy.thinned.extend(tidy.removed.pop());
            list.retain(|x| x.path != b.path);
        }
        if limits.only_copies {
            continue;
        }
        // How long they are kept (regular ones; "before a restore" ones always stay).
        let regular: Vec<&Backup> = list.iter().filter(|b| b.kind != Kind::BeforeRestore).collect();
        let mut stays = vec![false; regular.len()];
        // (The complete ones are counted without the others too: none goes because of those.)
        for whole in [false, true] {
            let of: Vec<usize> = (0..regular.len()).filter(|i| !whole || !regular[*i].partial).collect();
            let times: Vec<i64> = of.iter().map(|i| regular[*i].created).collect();
            for keep in limits.keeps(list) {
                of.iter().zip(keep.stays(&times, now)).for_each(|(i, k)| stays[*i] |= k);
            }
        }
        let gone: Vec<Backup> = regular
            .into_iter()
            .zip(stays)
            .filter(|(b, stays)| !stays && !protected(b))
            .map(|(b, _)| b.clone())
            .collect();
        for b in &gone {
            if remove(b, &mut tidy) {
                list.retain(|x| x.path != b.path);
            }
        }
        // The size per game: oldest first (those without a folder before the complete ones, which go only
        // when they are too big by themselves).
        if let Some(max) = limits.per_game {
            while counted(list) > max {
                let whole: u64 = list.iter().filter(|b| !b.partial && !b.may_go).map(|b| b.size).sum();
                let free = || list.iter().rev().filter(|b| !protected(b));
                let old = free().find(|b| b.partial).or_else(|| free().next().filter(|_| whole > max));
                let Some(old) = old.cloned() else { break };
                if !remove(&old, &mut tidy) {
                    break;
                }
                list.retain(|x| x.path != old.path);
            }
            let left = counted(list);
            if left > max
                && let Some(b) = list.first()
            {
                tidy.over_game.push((b.game.name.clone(), left));
            }
        }
    }
    // The total: the oldest of all games first.
    if let Some(max) = limits.total.filter(|_| !limits.only_copies) {
        loop {
            let total: u64 = games.iter().map(|l| counted(l)).sum();
            if total <= max {
                break;
            }
            let whole: u64 = games.iter().flatten().filter(|b| !b.partial && !b.may_go).map(|b| b.size).sum();
            let free = |b: &&Backup| !protected(b) && (b.partial || whole > max);
            let oldest = games
                .iter()
                .enumerate()
                .flat_map(|(gi, list)| list.iter().filter(free).map(move |b| (gi, b.clone())))
                .min_by_key(|(_, b)| (!b.partial, b.created));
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
        let list = list_game(&f.folder, &g1, &Split::default());
        assert_eq!(list.iter().map(|b| b.path.clone()).collect::<Vec<_>>(), [b.clone(), a.clone()]);
        assert!(a.parent().unwrap().file_name().unwrap().to_string_lossy().ends_with("(steam-1)"));
        // A renamed game keeps its folder.
        let renamed = GameRef { name: "New Name".into(), ..g1.clone() };
        assert_eq!(game_dir(&f.folder, &renamed), a.parent().unwrap());
        assert_eq!(list_all(&f.folder, &Split::default()).len(), 2);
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
        let t = enforce(&f.folder, None, &Limits { keep: Keep::Last(5), ..Default::default() }, &[], 10_000);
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
            None,
            &Limits { keep: Keep::Last(0), per_game: Some(90_000), total: None, ..Default::default() },
            &[],
            10_000,
        );
        assert!(!a1.exists() && a2.exists() && a3.exists(), "{t:?}");
        let b1 = make(&f, "b", 1_500, Kind::Manual, 40_000);
        let b2 = make(&f, "b", 4_000, Kind::Manual, 40_000);
        let t = enforce(
            &f.folder,
            None,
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
            None,
            &Limits { keep: Keep::Last(1), per_game: Some(10), total: Some(10), ..Default::default() },
            std::slice::from_ref(&new),
            10_000,
        );
        assert!(!old.exists() && undo.exists() && new.exists());
        assert!(!t.over_game.is_empty() && t.over_total.is_some());
        let s = t.summary().unwrap();
        assert!(s.contains("over your limit per game") && s.contains("over your total limit"), "{s}");
    }

    /// A backup of game "1" made at `when`, holding `(folder, portable name, bytes)`.
    fn from(f: &Folder, when: i64, kind: Kind, folders: &[(&Path, &str, usize)]) -> PathBuf {
        let mut plan = plan_of(&f.saves, &[]);
        plan.game.source_id = "1".into();
        plan.kind = kind;
        plan.created = when;
        plan.roots = folders
            .iter()
            .map(|(dir, portable, bytes)| {
                fs::create_dir_all(dir).unwrap();
                fs::write(dir.join("s.sav"), vec![when as u8; *bytes]).unwrap();
                archive::RootIn { path: dir.to_path_buf(), portable: portable.to_string(), files: vec!["s.sav".into()] }
            })
            .collect();
        let p = new_path(&game_dir(&f.folder, &plan.game), when);
        archive::write(&p, &plan).unwrap();
        p
    }

    /// Which of `made` are there still.
    fn there(made: &[PathBuf]) -> Vec<bool> {
        made.iter().map(|p| p.exists()).collect()
    }

    const DOCS: &str = "drive_c/users/steamuser/Documents/Made-up";

    fn last(n: u32) -> Limits {
        Limits { keep: Keep::Last(n), ..Default::default() }
    }

    /// Every limit leaves the newest backup from each place the game kept saves in, however many
    /// were made elsewhere since.
    #[test]
    fn the_newest_from_each_earlier_place_stays() {
        let day = super::super::rules::DAY;
        let now = 1_800_000_000;
        let limits = [
            last(5),
            last(1),
            Limits { keep: Keep::Days(7), ..Default::default() },
            Limits { keep: Keep::Thinned, ..Default::default() },
            Limits { per_game: Some(1), ..last(0) },
            Limits { total: Some(1), ..last(0) },
        ];
        for l in limits {
            let f = folder();
            let (old, new) = (f.saves.join("shared").join(DOCS), f.saves.join("own").join(DOCS));
            let at = |i: i64| now - 90 * day + i * day;
            let before: Vec<PathBuf> = (0..3).map(|i| from(&f, at(i), Kind::AfterPlay, &[(&old, "", 3_000)])).collect();
            let after: Vec<PathBuf> = (3..11).map(|i| from(&f, at(i), Kind::AfterPlay, &[(&new, "", 2_900)])).collect();
            let t = enforce(&f.folder, None, &l, &[], now);
            assert!(before[2].exists() && after[7].exists(), "{l:?}: {t:?}");
            assert!(!before[0].exists() && !before[1].exists() || l.keep == Keep::Thinned, "{l:?}: {t:?}");
            assert_eq!(t.over_game.is_empty(), l.per_game.is_none());
            assert_eq!(t.over_total.is_none(), l.total.is_none());
            // Again: nothing more goes.
            assert!(enforce(&f.folder, None, &l, &[], now).removed.is_empty(), "{l:?}");
        }
    }

    /// Only part of the saves moved: the folder that stayed doesn't stand for the one that didn't.
    #[test]
    fn a_folder_that_stayed_does_not_stand_for_one_that_moved() {
        let f = folder();
        let base = f.saves.join("Game");
        let (old, new) = (f.saves.join("a").join(DOCS), f.saves.join("b").join(DOCS));
        let real = from(&f, 1_000, Kind::Manual, &[(&base, "<base>", 9_000), (&old, "", 100)]);
        let later: Vec<PathBuf> = (2..6)
            .map(|i| from(&f, i * 1_000, Kind::AfterPlay, &[(&base, "<base>", 9_000), (&new, "", 100)]))
            .collect();
        enforce(&f.folder, None, &last(1), &[], 10_000);
        assert!(real.exists());
        assert_eq!(there(&later), [false, false, false, true]);
    }

    /// Save folders beside each other are places of their own: the player's folder changed, a
    /// game installed again next to where it was, one of two folders gone.
    #[test]
    fn a_folder_beside_the_old_one_does_not_stand_for_it() {
        let f = folder();
        let at = |name: &str| f.saves.join("saves").join(name);
        let old = from(&f, 1_000, Kind::Manual, &[(&at("old"), "<base>", 300)]);
        let both = from(&f, 2_000, Kind::Manual, &[(&at("Saves"), "", 300), (&at("Settings"), "", 900)]);
        let later: Vec<PathBuf> =
            (3..9).map(|i| from(&f, i * 1_000, Kind::AfterPlay, &[(&at("Settings"), "", 900)])).collect();
        enforce(&f.folder, None, &last(1), &[], 10_000);
        assert!(old.exists() && both.exists());
        assert_eq!(there(&later), [false, false, false, false, false, true]);
    }

    /// A backup this Lodestar can't restore (made by a newer one) stands for no other.
    #[test]
    fn a_newer_lodestars_backup_does_not_stand_for_one_that_can_be_restored() {
        let b =
            |path: &str, newer| Backup { path: path.into(), newer, ..Backup::of(PathBuf::new(), &Index::default(), 0) };
        let b = |path: &str, newer| Backup { roots: vec![("/s/a".into(), 9)], ..b(path, newer) };
        assert_eq!(
            always_kept(&[b("3", true), b("2", false), b("1", false)], &[], None),
            [PathBuf::from("3"), "2".into()]
        );
    }

    /// Backups made while a folder couldn't be read take no complete one's place, under any limit.
    #[test]
    fn a_backup_without_a_folder_pushes_out_no_complete_one() {
        let size = {
            let f = folder();
            fs::metadata(from(&f, 1_000, Kind::Manual, &[(&f.saves, "", 5_000)])).unwrap().len()
        };
        let limits = [
            last(2),
            Limits { keep: Keep::Thinned, ..Default::default() },
            Limits { keep: Keep::Last(0), per_game: Some(size * 5 / 2), ..Default::default() },
            Limits { keep: Keep::Last(0), total: Some(size * 5 / 2), ..Default::default() },
        ];
        for l in &limits {
            let f = folder();
            let mut paths = vec![];
            for i in 1..=6 {
                let when = 1_000 + i;
                // The two complete ones, then four without a folder.
                let p = from(&f, when, Kind::AfterPlay, &[(&f.saves, "", 5_000)]);
                if i > 2 {
                    let mut plan = plan_of(&f.saves, &["s.sav"]);
                    plan.game.source_id = "1".into();
                    (plan.kind, plan.created) = (Kind::AfterPlay, when);
                    fs::remove_file(&p).unwrap();
                    archive::write_about(&p, &plan, &archive::About { partial: true, ..Default::default() }).unwrap();
                }
                paths.push(p);
                enforce(&f.folder, None, l, &paths[i as usize - 1..], when);
            }
            assert!(paths[0].exists() || l.keep == Keep::Thinned, "{l:?}");
            assert!(paths[1].exists() && paths[5].exists(), "{l:?}");
            // (That one keeps every backup from the last day.)
            let some_gone = paths[2..].iter().any(|p| !p.exists());
            assert!(some_gone || l.keep == Keep::Thinned, "they have limits too: {l:?}");
        }
    }

    #[test]
    fn steam_accounts_are_counted_by_their_folders() {
        let b = |paths: &[&str]| Backup {
            roots: paths.iter().map(|p| (PathBuf::from(p), 1)).collect(),
            ..Backup::of(PathBuf::new(), &Index::default(), 0)
        };
        assert_eq!(b(&["/h/.local/share/madeup", "/h/userdata"]).steam_accounts(), 0);
        assert_eq!(b(&["/h/Steam/userdata/77/4242/remote", "/h/Steam/userdata/77/4242/local"]).steam_accounts(), 1);
        assert_eq!(b(&["/h/Steam/userdata/77/4242/remote", "/h/Steam/userdata/88/4242/remote"]).steam_accounts(), 2);
        // The game's own folder of that name.
        assert_eq!(b(&["/h/madeup/userdata/slots"]).steam_accounts(), 0);
        let there = ["/mnt/userdata/Steam/userdata/77/4242/remote", "/mnt/userdata/Steam/userdata/88/4242/remote"];
        assert_eq!(b(&there).steam_accounts(), 2);
    }

    /// One place by two spellings (a renamed prefix with a link at its old name) counts once.
    #[test]
    fn a_place_spelled_differently_counts_once() {
        let f = folder();
        let (old, new) = (f.saves.join("old"), f.saves.join("new"));
        let first = from(&f, 1_000, Kind::Manual, &[(&old.join(DOCS), "", 100)]);
        fs::rename(&old, &new).unwrap();
        let second = from(&f, 2_000, Kind::Manual, &[(&new.join(DOCS), "", 100)]);
        std::os::unix::fs::symlink(&new, &old).unwrap();
        // The link leads to a folder that is gone since: the part that is there tells.
        fs::remove_dir_all(new.join("drive_c/users/steamuser")).unwrap();
        enforce(&f.folder, None, &last(1), &[], 10_000);
        assert!(!first.exists() && second.exists());
        // Without the link they are two.
        fs::remove_file(&old).unwrap();
        let third = from(&f, 3_000, Kind::Manual, &[(&old.join(DOCS), "", 100)]);
        enforce(&f.folder, None, &last(1), &[], 10_000);
        assert!(second.exists() && third.exists());
    }

    /// The prefix was made again at the same path: the backup from before, far bigger than those
    /// after it, stays until the new saves hold a fair part of it.
    #[test]
    fn a_far_bigger_backup_from_the_same_place_stays() {
        let f = folder();
        let docs = f.saves.join("p").join(DOCS);
        let make = |when: i64, bytes: usize| from(&f, when, Kind::AfterPlay, &[(&docs, "", bytes)]);
        let real = [make(1_000, 40_000), make(2_000, 40_000)];
        let small: Vec<PathBuf> = (3..12).map(|i| make(i * 1_000, 500)).collect();
        enforce(&f.folder, None, &last(5), &[], 100_000);
        assert_eq!(there(&real), [false, true]);
        assert_eq!(small.iter().filter(|p| p.exists()).count(), 5);
        // Emptied twice: each time's stays, but not one in between with hardly more.
        let steps = [make(20_000, 200), make(21_000, 100)];
        enforce(&f.folder, None, &last(1), &[], 100_000);
        assert!(real[1].exists() && small[8].exists());
        assert_eq!(there(&steps), [false, true]);
        // A fair part of it again: the old one is one of many.
        let grown = make(30_000, 10_000);
        enforce(&f.folder, None, &last(1), &[], 100_000);
        assert!(!real[1].exists() && !small[8].exists() && grown.exists());
    }

    /// The saves are gone and the settings beside them go on changing, or are all there is in another
    /// folder: the last backup with each folder's saves stays, however small they are, by every limit.
    #[test]
    fn settings_do_not_stand_for_the_saves_that_were_there() {
        let limits = [
            last(5),
            last(1),
            Limits { keep: Keep::Days(1), ..Default::default() },
            Limits { per_game: Some(1), ..last(0) },
            Limits { total: Some(1), ..last(0) },
        ];
        let write = |f: &Folder, when: i64, held: &[(&str, &str, usize)]| {
            let mut plan = plan_of(&f.saves, &[]);
            plan.created = when;
            for (dir, file, bytes) in held {
                let path = f.saves.join(dir);
                fs::create_dir_all(&path).unwrap();
                fs::write(path.join(file), vec![when as u8; *bytes]).unwrap();
                match plan.roots.iter_mut().find(|r| r.path == path) {
                    Some(r) => r.files.push(file.into()),
                    None => {
                        plan.roots.push(archive::RootIn { path, portable: String::new(), files: vec![file.into()] })
                    }
                }
            }
            let p = new_path(&game_dir(&f.folder, &plan.game), when);
            archive::write(&p, &plan).unwrap();
            p
        };
        const SETTINGS: &str = "GameSettings.ini";
        for l in &limits {
            // One folder; then two, the saves of the other one go on.
            let f = folder();
            let saves: Vec<PathBuf> =
                (1..3).map(|i| write(&f, i * 1_000, &[("a", "1.dat", 200), ("a", SETTINGS, 40_000)])).collect();
            let later: Vec<PathBuf> = (3..12).map(|i| write(&f, i * 1_000, &[("a", SETTINGS, 40_000)])).collect();
            enforce(&f.folder, None, l, &[], 1_000_000);
            assert!(saves[1].exists() && later[8].exists() && !later[0].exists(), "{l:?}");
            assert!(!saves[0].exists(), "{l:?}");

            let f = folder();
            let both = write(&f, 1_000, &[("x/a", "1.dat", 200), ("x/a", SETTINGS, 40_000), ("y/b", "2.dat", 200)]);
            let later: Vec<PathBuf> =
                (2..12).map(|i| write(&f, i * 1_000, &[("x/a", SETTINGS, 40_000), ("y/b", "2.dat", 200)])).collect();
            enforce(&f.folder, None, l, &[], 1_000_000);
            assert!(both.exists() && later[9].exists() && !later[0].exists(), "{l:?}");
        }
    }

    /// A file that is settings by its name is kept as a save unless the list knows better: where it names the
    /// file, doesn't know the game, or isn't there. A folder the player added counts too, also in a backup from
    /// before that was kept with it. A log beside it doesn't, unless the player added that very file.
    #[test]
    fn what_looks_like_settings_is_kept_when_it_may_be_a_save() {
        use super::super::manifest::{Data, Entry, FileEntry};
        let entry = |game: &str, path: &str| Entry {
            name: game.into(),
            files: vec![FileEntry { path: path.into(), tags: vec!["save".into()], ..Default::default() }],
            ..Default::default()
        };
        let list = |e: Entry| Manifest::new(Data { games: vec![e], ..Default::default() });
        const FILE: &str = "GameSettings.ini";
        let game = plan_of(Path::new("/x"), &[]).game.name;
        let (names, folder_only) = (list(entry(&game, &format!("<base>/{FILE}"))), list(entry(&game, "<base>/saves")));
        let others = list(entry("Another", "<base>/saves"));
        // (The list, the player's own folder or file, the file that goes away, whether it is kept.)
        let cases: [(Option<&Manifest>, Option<&str>, &str, bool); 9] = [
            (Some(&names), None, FILE, true),
            (Some(&others), None, FILE, true),
            (None, None, FILE, true),
            (Some(&folder_only), None, FILE, false),
            (Some(&folder_only), Some(""), FILE, true),
            (Some(&folder_only), Some("elsewhere"), FILE, false),
            (Some(&folder_only), Some(""), "Player-prev.log", false),
            (Some(&folder_only), Some("Player-prev.log"), "Player-prev.log", true),
            (None, None, "Player-prev.log", false),
        ];
        for (i, (m, own, file, stays)) in cases.into_iter().enumerate() {
            let f = folder();
            let write = |when: i64, files: &[&str]| {
                files.iter().for_each(|n| fs::write(f.saves.join(n), vec![when as u8; 20_000]).unwrap());
                let mut plan = plan_of(&f.saves, files);
                plan.created = when;
                let p = new_path(&game_dir(&f.folder, &plan.game), when);
                archive::write(&p, &plan).unwrap();
                p
            };
            let real = write(1_000, &[file, "Player.log"]);
            let later: Vec<PathBuf> = (2..9).map(|i| write(i * 1_000, &["Player.log"])).collect();
            let own = own.iter().map(|o| if o.is_empty() { f.saves.clone() } else { f.saves.join(o) }).collect();
            enforce(&f.folder, m, &Limits { own, ..last(2) }, &[], 100_000);
            assert_eq!(real.exists(), stays, "case {i}");
            assert_eq!(later.iter().filter(|p| p.exists()).count(), 2, "case {i}");
        }
    }

    /// Two games whose long keys begin alike: each has its own folder, and those that share one from before are
    /// told apart by what the backups say, on the page and by the limits.
    #[test]
    fn long_names_that_begin_alike_are_two_games() {
        let long = "auto-1234abcd/Super Nintendo Entertainment System/Made-up Quest of the Longest Legend";
        let ids = ["Disc 1", "Disc 2"].map(|n| format!("{long} ({n}) (Europe).sfc"));
        let game = |i: usize| GameRef { source: "steam".into(), source_id: ids[i].clone(), name: format!("Quest {i}") };
        let f = folder();
        let at = |dir: &Path, i: usize, when: i64| {
            fs::write(f.saves.join("s.sav"), format!("{i} {when}")).unwrap();
            let plan = archive::Plan { game: game(i), created: when, ..plan_of(&f.saves, &["s.sav"]) };
            let p = new_path(dir, when);
            archive::write(&p, &plan).unwrap();
            p
        };
        let there = |i: usize| list_game(&f.folder, &game(i), &Split::default()).len();
        // As it was: one folder for both.
        let shared = f.folder.join(format!("Quest 0{}", plain_suffix(&game(0).key())));
        assert_eq!(plain_suffix(&game(0).key()), plain_suffix(&game(1).key()));
        at(&shared, 0, 1_000);
        // The second game has none yet: not in the first one's folder.
        assert_eq!(game_dir(&f.folder, &game(0)), shared);
        assert_ne!(game_dir(&f.folder, &game(1)), shared);
        (2..6).for_each(|n| drop(at(&shared, 1, n * 1_000)));
        assert_eq!(game_dir(&f.folder, &game(1)), shared, "its backups are there");
        let all = |f: &Folder| {
            let lists = list_all(&f.folder, &Split::default());
            let mut v: Vec<_> = lists.iter().map(|l| (l[0].game.name.clone(), l.len())).collect();
            v.sort();
            v
        };
        assert_eq!(all(&f), [("Quest 0".to_string(), 1), ("Quest 1".to_string(), 4)]);
        assert_eq!((there(0), there(1)), (1, 4));
        // A folder of its own beside the shared one: one game all the same.
        at(&f.folder.join(format!("Quest 1{}", dir_suffix(&game(1).key()))), 1, 7_000);
        assert_eq!(all(&f), [("Quest 0".to_string(), 1), ("Quest 1".to_string(), 5)]);
        enforce(&f.folder, None, &last(1), &[], 9_000);
        assert_eq!((there(0), there(1)), (1, 1));
        // New ones from the start.
        let f = folder();
        assert_ne!(game_dir(&f.folder, &game(0)), game_dir(&f.folder, &game(1)));
    }

    /// A folder's name may have 255 bytes, and Japanese letters have three each.
    #[test]
    fn long_japanese_names_can_be_backed_up() {
        let name = "不思議のダンジョンと時の探検隊".repeat(8);
        for (source_id, name) in [(format!("auto-1234abcd/{name}.nds"), name.clone()), ("12".into(), name)] {
            let f = folder();
            fs::write(f.saves.join("s.sav"), b"x").unwrap();
            let game = GameRef { source: "emulator".into(), source_id, name };
            let plan = archive::Plan { game: game.clone(), ..plan_of(&f.saves, &["s.sav"]) };
            archive::write(&new_path(&game_dir(&f.folder, &game), 1_000), &plan).unwrap();
            assert_eq!(list_game(&f.folder, &game, &Split::default()).len(), 1);
            assert_eq!(list_all(&f.folder, &Split::default()).len(), 1);
        }
    }

    /// A game with a folder for each save slot: backups don't pile up with the slots deleted.
    #[test]
    fn save_slot_folders_are_one_place() {
        let f = folder();
        let slots = f.saves.join("p").join(DOCS);
        let made: Vec<PathBuf> = (1..9)
            .map(|i| from(&f, i * 1_000, Kind::AfterPlay, &[(&slots.join(format!("slot{i}")), "", 100)]))
            .collect();
        enforce(&f.folder, None, &last(2), &[], 100_000);
        assert_eq!(made.iter().filter(|p| p.exists()).count(), 1 + BESIDE);
    }

    /// A copy kept before a restore always stays, and stands for no place.
    #[test]
    fn an_undo_does_not_stand_for_a_place() {
        let f = folder();
        let (old, new) = (f.saves.join("a").join(DOCS), f.saves.join("b").join(DOCS));
        let real = from(&f, 1_000, Kind::Manual, &[(&old, "", 100)]);
        let undo = from(&f, 2_000, Kind::BeforeRestore, &[(&old, "", 100)]);
        let now = from(&f, 3_000, Kind::Manual, &[(&new, "", 100)]);
        enforce(&f.folder, None, &last(1), &[], 10_000);
        assert!(real.exists() && undo.exists() && now.exists());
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
        let t = enforce(&f.folder, None, &Limits { keep: Keep::Days(30), ..Default::default() }, &[], now);
        assert!(!old.exists() && undo.exists() && new.exists() && only.exists(), "{t:?}");
        assert_eq!(t.removed.len(), 1);
    }

    /// A game told to keep every backup does, whatever the others keep.
    #[test]
    fn a_games_own_choice_stands_over_the_others() {
        let f = folder();
        let a: Vec<PathBuf> = (1..4).map(|i| make(&f, "a", i * 1_000, Kind::Manual, 10)).collect();
        let b: Vec<PathBuf> = (1..4).map(|i| make(&f, "b", i * 1_000, Kind::Manual, 10)).collect();
        let key =
            list_all(&f.folder, &Split::default()).iter().map(|l| l[0].game.key()).find(|k| k.ends_with("-a")).unwrap();
        let limits = Limits { keep: Keep::Last(1), games: [(key, Keep::Last(0))].into(), ..Default::default() };
        let t = enforce(&f.folder, None, &limits, &[], 10_000);
        assert!(a.iter().all(|p| p.exists()), "{t:?}");
        assert_eq!(b.iter().map(|p| p.exists()).collect::<Vec<_>>(), [false, false, true]);
        // By its name, for backups of no game in the library (its id changed).
        let names: Vec<String> = list_all(&f.folder, &Split::default())
            .iter()
            .map(|l| crate::saves_app::name_key(&l[0].game.name))
            .collect();
        let key =
            list_all(&f.folder, &Split::default()).iter().map(|l| l[0].game.key()).find(|k| k.ends_with("-a")).unwrap();
        let named = Limits {
            keep: Keep::Last(1),
            named: names.into_iter().map(|n| (n, vec![Keep::Last(0)])).collect(),
            ..Default::default()
        };
        assert!(enforce(&f.folder, None, &named, &[], 10_000).removed.is_empty());
        let owned = Limits { owned: [key].into(), ..named };
        assert_eq!(enforce(&f.folder, None, &owned, &[], 10_000).removed.len(), 2, "another game of that name");
    }

    /// A choice found only by the game's name keeps more backups than the certain one, or changes
    /// nothing; one made for the game itself is the only one asked.
    #[test]
    fn a_choice_found_by_name_never_removes_more() {
        let f = folder();
        for i in 1..5 {
            make(&f, "a", i * 1_000, Kind::Manual, 10);
        }
        let first = list_all(&f.folder, &Split::default())[0][0].clone();
        let (key, name) = (first.game.key(), crate::saves_app::name_key(&first.game.name));
        let removed = |l: &Limits| enforce(&f.folder, None, l, &[], 10_000).removed.len();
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
            None,
            &Limits { keep: Keep::Last(1), ..Default::default() },
            std::slice::from_ref(&made),
            10_000,
        );
        assert!(made.exists() && later.exists() && !earlier.exists(), "{t:?}");
    }

    const DAY: i64 = 86_400;

    /// A copy from when another PC's saves came (`asked`: the player chose them; None: before a restore by hand).
    fn copy(f: &Folder, when: i64, asked: Option<bool>) -> PathBuf {
        let p = make(f, "a", when, Kind::BeforeRestore, 900);
        let mut plan = plan_of(&f.saves, &["s.sav"]);
        (plan.game.source_id, plan.game.name) = ("a".into(), "Game a".into());
        (plan.kind, plan.created) = (Kind::BeforeRestore, when);
        let other_pc = asked.map(|asked| archive::OtherPc { asked, came: vec![] });
        fs::remove_file(&p).unwrap();
        archive::write_about(&p, &plan, &archive::About { other_pc, ..Default::default() }).unwrap();
        p
    }

    fn sizes(of: &[PathBuf]) -> u64 {
        of.iter().map(|p| fs::metadata(p).unwrap().len()).sum()
    }

    fn at_most(bytes: u64) -> Limits {
        Limits { from_pcs: Some(bytes), ..Default::default() }
    }

    #[test]
    fn copies_from_other_pcs_go_sooner_only_when_they_take_too_much() {
        let f = folder();
        // (Days 700 to 706 are one week. All are younger than 30 days.)
        let all: Vec<PathBuf> = (0..8).map(|n| copy(&f, 700 * DAY + n, Some(false))).collect();
        let now = 701 * DAY;
        let whole = sizes(&all);
        assert_eq!(enforce(&f.folder, None, &Limits::default(), &[], now), Tidy::default(), "no such limit");
        assert_eq!(enforce(&f.folder, None, &at_most(whole), &[], now), Tidy::default(), "just within");
        // Just over: one goes, the oldest, and it isn't said each time.
        let t = enforce(&f.folder, None, &at_most(whole - 1), &[], now);
        assert_eq!((t.thinned.len(), t.thinned[0].1, t.removed.len(), t.summary()), (1, 700 * DAY, 0, None));
        assert_eq!(there(&all), [false, true, true, true, true, true, true, true]);
        // However little they may take, the last five stay.
        enforce(&f.folder, None, &at_most(1), &[], now);
        assert_eq!(there(&all), [false, false, false, true, true, true, true, true]);
        assert_eq!(enforce(&f.folder, None, &at_most(1), &[], now), Tidy::default(), "still over, and nothing more");
    }

    #[test]
    fn each_weeks_newest_copy_from_another_pc_stays_whatever_they_take() {
        let f = folder();
        let weeks: Vec<PathBuf> =
            (0..3).flat_map(|w| [0, 1].map(|n| (693 + w * 7) * DAY + n)).map(|t| copy(&f, t, Some(false))).collect();
        let last: Vec<PathBuf> = (0..5).map(|n| copy(&f, 714 * DAY + n, Some(false))).collect();
        enforce(&f.folder, None, &at_most(1), &[], 715 * DAY);
        assert_eq!(there(&weeks), [false, true, false, true, false, true]);
        assert!(last.iter().all(|p| p.exists()));
    }

    #[test]
    fn only_copies_made_without_a_question_go_for_their_size() {
        let f = folder();
        let old = copy(&f, 700 * DAY, Some(false));
        let asked = copy(&f, 700 * DAY + 1, Some(true));
        let by_hand = copy(&f, 700 * DAY + 2, None);
        let own = make(&f, "a", 700 * DAY + 3, Kind::Manual, 900);
        let mut last: Vec<PathBuf> = vec![];
        for n in 0..5 {
            copy(&f, 700 * DAY + 10 + 2 * n, Some(true));
            last.push(copy(&f, 700 * DAY + 11 + 2 * n, Some(false)));
        }
        // The others don't count: these six are within the limit by themselves.
        let six = sizes(&last) + sizes(std::slice::from_ref(&old));
        assert_eq!(enforce(&f.folder, None, &at_most(six), &[], 701 * DAY), Tidy::default());
        let t = enforce(&f.folder, None, &at_most(1), &[], 701 * DAY);
        assert_eq!((t.thinned.len(), old.exists()), (1, false));
        assert!([asked, by_hand, own].iter().chain(&last).all(|p| p.exists()));
        assert_eq!(list_all(&f.folder, &Split::default())[0].len(), 13);
    }

    /// Save backups are off: the player's own backups stay whatever the limits say, and the copies still go.
    #[test]
    fn with_backups_off_only_copies_from_other_pcs_go() {
        let f = folder();
        let own: Vec<PathBuf> = (0..4).map(|n| make(&f, "a", 600 * DAY + n, Kind::Manual, 900)).collect();
        let copies: Vec<PathBuf> = (0..8).map(|n| copy(&f, 700 * DAY + n, Some(false))).collect();
        let mut limits =
            Limits { keep: Keep::Last(1), per_game: Some(1), total: Some(1), only_copies: true, ..at_most(1) };
        enforce(&f.folder, None, &limits, &[], 701 * DAY);
        assert!(own.iter().all(|p| p.exists()));
        assert_eq!(there(&copies)[..4], [false, false, false, true]);
        limits.only_copies = false;
        enforce(&f.folder, None, &limits, &[], 701 * DAY);
        assert!(!own[0].exists());
    }

    /// The clock was set back: which are the last ones goes by their own times, and what was just made stays.
    #[test]
    fn copies_from_other_pcs_go_by_their_order_with_the_clock_set_back() {
        let f = folder();
        let all: Vec<PathBuf> = (0..7).map(|n| copy(&f, 700 * DAY + n, Some(false))).collect();
        let made = copy(&f, 600 * DAY, Some(false));
        let same_week = copy(&f, 600 * DAY + 1, Some(false));
        enforce(&f.folder, None, &at_most(1), std::slice::from_ref(&made), 600 * DAY);
        assert_eq!(there(&all), [false, false, true, true, true, true, true]);
        assert!(made.exists() && same_week.exists());
    }

    /// The clock was far ahead once: all copies since are dated after that one, and yet each is of its own week.
    #[test]
    fn copies_dated_after_a_wrong_clock_keep_their_weeks() {
        let f = folder();
        let ahead = 40_000 * DAY;
        let made: Vec<PathBuf> = (0..10).map(|n| copy(&f, ahead + n, Some(false))).collect();
        let read = &list_all(&f.folder, &Split::default())[0];
        let today = crate::model::now_unix();
        assert!(read.iter().all(|b| b.created >= ahead && (today - 600..=today).contains(&b.clock)));
        // One each week, the oldest last.
        let weekly = |n: usize, b: &Backup| Backup { clock: (900 - 7 * n as i64) * DAY, ..b.clone() };
        let list: Vec<Backup> = read.iter().enumerate().map(|(n, b)| weekly(n, b)).collect();
        assert_eq!(spare_from_other_pcs(&list), []);
        assert_eq!(old_from_other_pcs(&list, 901 * DAY, None), []);
        // All of one week: the last five stay, and only the clock says which are old.
        let same = |days: i64| list.iter().map(|b| Backup { clock: days * DAY, ..b.clone() }).collect::<Vec<_>>();
        let of = |v: Vec<Backup>| v.into_iter().map(|b| b.path).collect::<Vec<_>>();
        assert_eq!(of(spare_from_other_pcs(&same(900))), made[..5]);
        assert_eq!(of(old_from_other_pcs(&same(900), 901 * DAY, None)).len(), 0);
        assert_eq!(of(old_from_other_pcs(&same(900), 931 * DAY, None)).len(), 5);
    }

    #[test]
    fn no_copy_goes_for_its_size_while_the_games_saves_change_or_it_is_wanted() {
        let f = folder();
        let all: Vec<PathBuf> = (0..7).map(|n| copy(&f, 700 * DAY + n, Some(false))).collect();
        let busy = Limits { busy: ["steam-a".to_string()].into(), ..at_most(1) };
        assert_eq!(enforce(&f.folder, None, &busy, &[], 701 * DAY), Tidy::default());
        let other = Limits { busy: ["steam-b".to_string()].into(), wanted: [all[0].clone()].into(), ..at_most(1) };
        enforce(&f.folder, None, &other, &[], 701 * DAY);
        assert_eq!(there(&all), [true, false, true, true, true, true, true]);
    }

    #[test]
    fn a_copy_that_cant_be_removed_costs_no_other_one() {
        use std::os::unix::fs::PermissionsExt;
        let f = folder();
        let all: Vec<PathBuf> = (0..8).map(|n| copy(&f, 700 * DAY + n, Some(false))).collect();
        let dir = all[0].parent().unwrap();
        let mode = |m: u32| fs::set_permissions(dir, fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let t = enforce(&f.folder, None, &at_most(1), &[], 701 * DAY);
        mode(0o755);
        assert!(t == Tidy::default() && all.iter().all(|p| p.exists()), "{t:?}");
        assert_eq!(enforce(&f.folder, None, &at_most(1), &[], 701 * DAY).thinned.len(), 3);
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
            None,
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
