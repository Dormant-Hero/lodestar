//! Save backups (`saves`): the `AppState` side. Backing up a game, a category or everything,
//! after playing, restoring, a game's save folders and backups for the dialog / menu, and what
//! the toasts say. Every job runs on the save-backups thread (`saves::worker`).

use crate::app::AppState;
use crate::model::{Game, GameId, Source};
use crate::saves::aim::Offer;
use crate::saves::archive::Kind;
use crate::saves::find::GameInfo;
use crate::saves::manifest::{Checked, Meta};
use crate::saves::walk::Unread;
use crate::saves::worker::{Ctx, Done, Job, Offered, Outcome, Totals, View, Worker};
use std::path::{Path, PathBuf};

pub mod cards;
pub mod doubt;
mod given;
pub use given::{given_line, not_its};
mod learn;
mod numbers;
pub use numbers::{NUMBER_OTHER, NUMBER_SAME, NumberAsk};
pub mod menu;
pub mod moving;
pub mod remove;
mod schedule;

#[derive(Default)]
pub struct SavesState {
    worker: Option<Worker>,
    /// Jobs sent and not finished.
    pub busy: bool,
    /// Jobs sent in all (busy until the thread has done as many).
    sent: u64,
    /// "Back up all saves now": (done, of, the game now).
    pub progress: Option<(usize, usize, String)>,
    /// The game whose save folders and backups are open, and what was found (None while it looks).
    pub view: Option<(GameId, Option<View>)>,
    /// What the backups use in all (Settings), once asked.
    pub totals: Option<Totals>,
    /// The newest backup of each game name whose backups no library game owns by store and id
    /// (made under an id it no longer has), for the lists' mark; with `totals`.
    pub orphans: std::collections::HashMap<String, i64>,
    /// The backups the player gave to a game of the library (`SavesConfig::given`), by their key.
    given: std::collections::HashMap<String, GameId>,
    /// … the key of those being restored to the game they were just given to.
    giving: Option<String>,
    /// By cloud source, the games whose saves it keeps (Settings), once asked.
    pub cloud_counts: Option<Vec<(crate::saves::CloudSource, usize)>>,
    /// The last time the limits removed backups, or a game was over them (Settings shows it).
    pub notice: Option<String>,
    /// The save-location list's last check.
    pub list: Option<Meta>,
    /// A restore is running for this game.
    pub restoring: Option<GameId>,
    /// A start of this game waited for saves for long and went ahead: nothing is replaced until that restore is over.
    went_ahead: Option<(GameId, crate::saves::turn::Turn)>,
    /// … or waits for the jobs before it: from this backup.
    restoring_from: Option<PathBuf>,
    /// What to add when the backup being restored turns out to be the saves there already: an
    /// earlier one holds more.
    fuller: Option<String>,
    /// The last restore's outcome for the open view (Ok = done, Err = why not).
    pub restored: Option<(GameId, Result<String, String>)>,
    /// "Over your total limit" was said this session (it is said once).
    told_over: bool,
    /// The games said to be over the limit per game this session (each once).
    told_over_game: std::collections::HashSet<String>,
    /// Backups once a day or week, or every few plays (schedule.rs).
    timer: schedule::Timer,
    /// [`AppState::saves_used`], when it was last looked at.
    used: bool,
    /// Learning where games save (learn.rs).
    learning: learn::Learning,
    /// How long backups are kept and their space, as the thread reads them when a job is done.
    limits: std::sync::Arc<parking_lot::Mutex<crate::saves::store::Limits>>,
    pub(crate) started: bool,
    /// The games a backup of many games leaves out, with why: from the last "Back up all", or
    /// asked when the Save backups page opens (None while it looks).
    pub left_out: Option<Vec<(GameId, String, Outcome)>>,
    /// What the last backup of many games did (the Save backups page lists it).
    pub last_all: Option<LastAll>,
    /// What each backup holds, once asked (the Save backups page).
    pub contents: std::collections::HashMap<PathBuf, Result<crate::saves::contents::Holds, String>>,
    /// Restoring the newest backup of several games, one after the other.
    pub batch: Option<Batch>,
    /// The "Back up all" toast's Show was pressed: the Save backups page opens (desktop).
    pub show_page: bool,
    /// The game a game page's Saves section shows, and what was found (None while it looks).
    pub page_view: Option<(GameId, Option<View>)>,
    /// … an emulated game's emulators as they were then: looked at again when they change.
    page_emulators: PageEmulators,
    /// … and how the game started then, so where its prefix is.
    page_start: Option<PageStart>,
    /// The question before a restore: what it leaves as it is (None while that is looked up).
    pub newer: Option<(GameId, PathBuf, Option<crate::saves::worker::Beside>)>,
    /// The same for the newest backups of several games: which of them have folders to ask about.
    offers: Option<Offers>,
    /// … and what it says, by what that was worked out from ([`AppState::latest_notes`]).
    latest_notes: Option<(LatestOf, std::sync::Arc<LatestNotes>)>,
    /// How often the backups were sorted out by game ([`AppState::name_backups`]).
    named: u64,
    /// Looks asked for and not answered: what is shown may still change.
    pub looks: usize,
    /// The games whose Lutris number was looked into this session, by the name Lutris gives them.
    numbers_checked: std::collections::HashSet<(GameId, String)>,
    /// … those that wait for that ([`AppState::open_numbers`]).
    numbers_open: std::collections::HashSet<GameId>,
    /// … and what was just found and noted of some ([`AppState::numbers_noted`]).
    numbers_new: Vec<GameId>,
    /// Some of their backups were listed as another game's.
    numbers_recount: bool,
    /// … and those it is known of.
    numbers_known: std::collections::HashSet<(GameId, String)>,
    /// Lutris games whose name changed this session ([`AppState::note_renamed`]).
    renamed: std::collections::HashSet<GameId>,
    /// When the saves of the game on the open page were last looked at (None: being looked at now).
    page_looked: Option<std::time::Instant>,
    /// The folder picker for the backup folder is open.
    picking: Option<crossbeam_channel::Receiver<Option<PathBuf>>>,
    /// … for another folder in the place of one of a game's.
    choosing: Option<doubt::Choosing>,
    /// What is known of the folders the player added.
    known: doubt::Known,
    /// How many plays of its game the open page was looked up with.
    page_plays: usize,
    /// When it was last looked whether a backup folder that is away is back.
    away_looked: Option<std::time::Instant>,
    /// It was said after a game that the folder is away (once, until it is back).
    away_told: bool,
    /// An interrupted restore is still to be finished: when to try next.
    unfinished: Option<std::time::Instant>,
    /// … but not those that were tried and couldn't be ([`crate::saves::restore::Recovered::stuck`]), by
    /// their journals: only other jobs try them again.
    unfinished_stuck: std::collections::HashSet<PathBuf>,
    /// What was said of each, or logged (once, until it is finished).
    unfinished_told: std::collections::HashSet<(PathBuf, String)>,
    /// The last look found another Lodestar busy with save backups.
    pub locked_at: Option<std::time::Instant>,
    /// The memory cards here (cards.rs).
    cards: cards::Cards,
    /// A backup the player removes (remove.rs).
    removing: remove::Removing,
    /// The backups go to another folder (moving.rs).
    moving: moving::Moving,
}

/// While a game's page is open, how often it looks whether the saves changed (by sizes and times only).
const PAGE_AGAIN: std::time::Duration = std::time::Duration::from_secs(15);
/// How long after "another Lodestar is busy" a game's page looks again.
const LOCKED_AGAIN: std::time::Duration = std::time::Duration::from_secs(30);

/// A game with backups, as the Save backups page lists it.
#[derive(Clone, Debug)]
pub struct BackedUp {
    /// The library game's `<source>-<source id>`, or (not in the library) the backups' own key
    /// (`GameRef::key`).
    pub key: String,
    /// In the library (else it can't be restored from Lodestar).
    pub id: Option<GameId>,
    pub name: String,
    /// Newest first.
    pub backups: Vec<crate::saves::store::Backup>,
    pub newest: i64,
    pub bytes: u64,
}

impl BackedUp {
    /// None of its backups has its saves, only its settings.
    pub fn only_settings(&self) -> bool {
        only_settings(&self.backups)
    }

    /// Its newest backup this Lodestar can restore ([`latest_of`]).
    pub fn latest(&self) -> Option<&crate::saves::store::Backup> {
        latest_of(&self.backups)
    }

    /// "Restore latest" can put a backup of it back with others, so it can be ticked. Not a memory card: each
    /// has other games' saves too, so it is restored by itself.
    pub fn tickable(&self) -> bool {
        self.restorable() && !self.is_card()
    }

    /// It is a memory card, not a game.
    pub fn is_card(&self) -> bool {
        crate::saves::emu::card::is_key(&self.key)
    }

    /// It is in the library, and this Lodestar can read one of its backups.
    pub fn restorable(&self) -> bool {
        self.id.is_some() && self.latest().is_some()
    }
}

/// There are backups, and none has the game's saves, only its settings.
pub fn only_settings(backups: &[crate::saves::store::Backup]) -> bool {
    !backups.is_empty() && backups.iter().all(|b| b.settings)
}

/// The backup "Restore saves" and "Restore latest" put back: the newest this Lodestar can
/// restore, leaving out the copies a restore keeps of the saves it replaced ("Before a restore":
/// putting one back would undo that restore), unless a game has nothing else. Nor one of its settings
/// alone while another has its saves.
pub fn latest_of(backups: &[crate::saves::store::Backup]) -> Option<&crate::saves::store::Backup> {
    let usable = || backups.iter().filter(|b| !b.newer);
    let regular = || usable().filter(|b| b.kind != Kind::BeforeRestore);
    regular().find(|b| !b.settings).or_else(|| regular().next()).or_else(|| usable().next())
}

/// An earlier backup that holds clearly more than `b`, so a restore of `b` may not bring back the
/// saves the player is after: the game was started in a new, empty place (another Wine prefix), or
/// began again, and what it wrote there was backed up since. The newest of them; None for the
/// copies a restore kept.
pub fn fuller<'a>(
    backups: &'a [crate::saves::store::Backup],
    b: &crate::saves::store::Backup,
) -> Option<&'a crate::saves::store::Backup> {
    backups
        .iter()
        .filter(|o| {
            let real = !o.newer && o.kind != Kind::BeforeRestore && b.kind != Kind::BeforeRestore;
            // The same folders: saves grow and shrink, so only when most of it is gone. Another folder: when
            // it has clearly more.
            let times = if o.shares_a_folder(b) { crate::saves::store::FAR_MORE } else { 2 };
            let more = o.saves_bytes > b.saves_bytes.saturating_mul(times);
            // (A folder couldn't be read then.)
            let whole = b.partial && !o.partial && o.saves_bytes > b.saves_bytes;
            real && o.created < b.created && (more || whole)
        })
        .max_by_key(|o| o.created)
}

/// [`fuller`], as the question before a restore says it.
fn fuller_note(backups: &[crate::saves::store::Backup], b: &crate::saves::store::Backup) -> Option<String> {
    use crate::saves::{contents::files_label, size_label};
    let o = fuller(backups, b)?;
    let elsewhere =
        if o.shares_a_folder(b) { "" } else { " It is from when the game kept its saves in another folder." };
    Some(format!(
        "An earlier backup, from {}, holds more: {}, {} (this one: {}, {}).{elsewhere} If the saves you want aren't in this \
         one, restore the earlier one.",
        crate::saves::store::when_in_text(o.created),
        files_label(o.files),
        size_label(o.saves_bytes),
        files_label(b.files),
        size_label(b.saves_bytes),
    ))
}

/// Said after a backup made while the emulator of the games `open` was running (`name`: of one game, or of one
/// memory `card`).
fn open_note(open: &[GameId], name: Option<&str>, card: bool) -> Option<String> {
    Some(match (open.len(), name) {
        (0, _) => return None,
        (1, Some(n)) if card => format!(
            "{} is open, and may still write to {n}. Close it, then back up the card again to have the newest saves.",
            crate::saves::emu::card::maker_by_name(n).map_or("Its emulator", |m| m.name)
        ),
        (1, Some(n)) => format!(
            "{n}'s emulator is open, and may write a newer save when it closes. Close it, then back up again to have \
             that one too."
        ),
        (n, _) => format!(
            "An emulator is open, and may write newer saves of {} when it closes. Close it, then back up again to have \
             those too.",
            if n == 1 { "1 game".to_string() } else { format!("{n} games") }
        ),
    })
}

/// The folders of a game's saves that Lodestar can't read, for its page and after a backup.
pub fn unread_note(folders: &[Unread], home: &Path) -> Option<String> {
    let short = |u: &Unread| crate::saves::short_path(&u.at, home);
    let (whole, cant): (Vec<&Unread>, Vec<&Unread>) = folders.iter().partition(|u| u.why.is_some());
    let line = |u: &&Unread| {
        let but = if u.but { " The accounts in it that Lodestar knows are still backed up." } else { "" };
        Some(format!("{}{but}", u.why.as_ref()?.line(&short(u))))
    };
    let mut said: Vec<String> = whole.iter().filter_map(line).collect();
    let shown: Vec<String> = cant.iter().map(|u| short(u)).collect();
    let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
    said.extend(match shown.as_slice() {
        [] => None,
        // (A memory card.)
        [one] if cant[0].at.is_file() => Some(format!("Lodestar can't read {one}, so it isn't backed up.")),
        [one] => Some(format!("Lodestar can't read the folder {one}, so nothing in it is backed up.")),
        more => Some(format!("Lodestar can't read these folders, so nothing in them is backed up: {}.", names(more))),
    });
    (!said.is_empty()).then(|| said.join(" "))
}

/// … and the folders the player added that aren't backed up, with why: for its page.
pub fn page_note(v: &crate::saves::worker::View, home: &Path) -> Option<String> {
    let refused = v.not_its.iter().map(|(p, why)| format!("{}: {why}", crate::saves::short_path(p, home)));
    let said: Vec<String> = refused.chain(unread_note(&v.unread, home)).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// The emulators found (which look for them it was, 0: none yet), and the game's own choice of
/// emulator, profile and arguments.
type PageEmulators = Option<(usize, Option<String>, Option<String>, String)>;

fn page_emulators(g: &Game) -> PageEmulators {
    g.emu.as_ref()?;
    let found = crate::emulation::registry::current().map_or(0, |r| std::sync::Arc::as_ptr(&r) as usize);
    Some((found, g.edits.emulator.clone(), g.edits.emulator_profile.clone(), g.edits.emulator_args.clone()))
}

/// How a game is started, where it is installed, and the player's own launch options.
type PageStart = (Option<crate::model::LaunchSpec>, Option<PathBuf>, Option<crate::model::LaunchOverride>);

/// What a game page's Saves section says about a game, first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    /// Save backups are switched off.
    Off,
    /// An emulated game that isn't downloaded.
    NoRom,
    /// Streamed: its saves stay where it runs.
    Streamed,
    /// Looking for its saves.
    Looking,
    /// Another Lodestar is busy with save backups.
    Locked,
    /// Save backups are off, and saves go to another PC: it has some here.
    Synced,
    /// Backed up (its newest backup, how many), and the saves are as then.
    BackedUp { when: i64, count: usize },
    /// Backed up, by the backup folder's list: whether the saves changed since isn't known yet.
    Last { when: i64, count: usize },
    /// Backed up, and the saves changed since.
    Changed { when: i64, count: usize },
    /// Saves found here, never backed up.
    NotYet,
    /// Its store's cloud keeps them, and they aren't backed up here (left out of "Back up all").
    Cloud(&'static str),
    /// No saves here, and backups of them (from this game, or from when it had another id).
    InBackups { when: i64, settings: bool },
    /// No saves here yet: `shipped`, only the files the game came with.
    NoSaves { shipped: bool },
    /// A Minecraft instance without worlds.
    NoWorlds,
    /// The list doesn't know it and no folder was added; `shared`: its Wine prefix holds other
    /// games too.
    Unknown { shared: bool },
    /// There are saves, all in folders the player left out; `backups`: from before that.
    LeftOut { backups: bool },
    /// Only settings were found, no saves (they are backed up all the same); `registry`: its
    /// progress is in the Windows registry.
    OnlySettings { registry: bool },
    /// An online game: not backed up by itself.
    Online,
    /// The list doesn't know it, and it was never played as far as Lodestar knows.
    NotPlayed,
    /// It keeps its progress in the Windows registry, not in files.
    Registry,
    /// An emulated game whose emulator's save place can't be told.
    Unplaced(crate::saves::emu::Unplaced),
    /// Its saves are on a memory card, which is backed up on its own.
    OnCard(cards::OnCard),
    /// The backup folder isn't there, so nothing is known of its backups: that line, with its path.
    FolderAway(String),
}

/// Settings, while save backups are off and there are some.
pub const KEPT: &str = "The backups you have stay here. A sync still keeps a copy of what it replaces.";

/// What keeps the saves safe while only the sync between PCs is on.
pub const SYNC_KEEPS: &str = "A sync keeps a copy of what it replaces.";

impl SaveStatus {
    /// The line, in plain words.
    pub fn line(&self, now: i64) -> String {
        use crate::saves::store::{ago_label, when_in_text};
        let backups = |n: usize| if n == 1 { "1 backup".to_string() } else { format!("{n} backups") };
        match self {
            SaveStatus::Off => "Save backups are off (Settings → Save backups).".into(),
            SaveStatus::NoRom => "Not on this computer, so there are no saves here to back up.".into(),
            SaveStatus::Unplaced(why) => why.line(),
            SaveStatus::OnCard(c) => c.line(now),
            SaveStatus::FolderAway(line) => format!("{line}. {}", crate::saves::away::CONNECT),
            SaveStatus::Streamed => "A streamed game's saves stay where it runs.".into(),
            SaveStatus::Looking => "Looking for its saves…".into(),
            SaveStatus::Locked => crate::saves::LOCKED_NOTE.into(),
            SaveStatus::BackedUp { when, count } => {
                format!("Backed up {} · {}", ago_label(*when, now), backups(*count))
            }
            SaveStatus::Last { when, count } => {
                format!("Last backup {} · {}", ago_label(*when, now), backups(*count))
            }
            SaveStatus::Changed { when, .. } => {
                format!("Saves changed since the backup from {}", ago_label(*when, now))
            }
            SaveStatus::NotYet => "Not backed up yet".into(),
            SaveStatus::Synced => format!("Save backups are off. {SYNC_KEEPS}"),
            SaveStatus::OnlySettings { registry } => {
                format!("{} {}", crate::saves::ONLY_SETTINGS, crate::saves::only_settings_more(*registry))
            }
            SaveStatus::LeftOut { backups: false } => {
                "Not backed up: you left out every folder its saves are in.".into()
            }
            SaveStatus::LeftOut { backups: true } => {
                "No longer backed up: you left out every folder its saves are in. Its backups from before are kept."
                    .into()
            }
            SaveStatus::Online => crate::saves::online::NOTE.into(),
            SaveStatus::Cloud(c) => format!("Kept in {} (not backed up here)", crate::saves::cloud_name(c)),
            SaveStatus::InBackups { when, settings: true } => format!(
                "No saves on this computer. Your backup from {} has only this game's settings, not its saves.",
                when_in_text(*when)
            ),
            SaveStatus::InBackups { when, settings: false } => {
                format!("No saves on this computer. Saves from {} are in your backups.", when_in_text(*when))
            }
            SaveStatus::NoSaves { shipped: true } => "No saves yet: only the files the game came with. If you \
                                                      have saved in it, add its save folder."
                .into(),
            SaveStatus::NoSaves { shipped: false } => "No saves found yet".into(),
            SaveStatus::NoWorlds => crate::saves::NO_WORLDS.into(),
            SaveStatus::Unknown { shared: false } => "Lodestar doesn't know where this game saves.".into(),
            SaveStatus::Unknown { shared: true } => "Lodestar doesn't know where this game saves. It runs in a Wine \
                                                      prefix other games share, so Lodestar doesn't guess which \
                                                      files there are its: add its save folder."
                .into(),
            SaveStatus::NotPlayed => format!("{} {}", crate::saves::NOT_PLAYED, crate::saves::NOT_PLAYED_ADD),
            SaveStatus::Registry => crate::saves::REGISTRY_GAME.into(),
        }
    }

    /// The same, short (a menu's value, the controller game page's stats).
    pub fn short(&self, now: i64) -> String {
        use crate::saves::store::ago_label;
        match self {
            SaveStatus::Off => "Off".into(),
            SaveStatus::Synced => String::new(),
            SaveStatus::NotYet => "Not backed up yet".into(),
            SaveStatus::NoRom | SaveStatus::Streamed | SaveStatus::Looking | SaveStatus::Locked => String::new(),
            SaveStatus::BackedUp { when, .. } => format!("Backed up {}", ago_label(*when, now)),
            SaveStatus::Last { when, .. } => format!("Last backup {}", ago_label(*when, now)),
            SaveStatus::Changed { .. } => "Changed since the last backup".into(),
            SaveStatus::Online => "Online game".into(),
            SaveStatus::Cloud(c) => format!("In {}", crate::saves::cloud_name(c)),
            SaveStatus::InBackups { settings: true, .. } => "Only settings in your backups".into(),
            SaveStatus::InBackups { .. } => "In your backups".into(),
            SaveStatus::NoSaves { .. } => "No saves yet".into(),
            SaveStatus::NoWorlds => "No worlds yet".into(),
            SaveStatus::Unknown { .. } | SaveStatus::Unplaced(_) => "Folder not known".into(),
            SaveStatus::NotPlayed => "Not played yet".into(),
            SaveStatus::OnCard(_) => "On a memory card".into(),
            SaveStatus::FolderAway(_) => "Backup folder isn't there".into(),
            SaveStatus::Registry => "Can't be backed up yet".into(),
            SaveStatus::LeftOut { .. } => "Left out".into(),
            SaveStatus::OnlySettings { .. } => "Only settings found".into(),
        }
    }

    /// Its backups are in order: backed up, and nothing changed since.
    pub fn backed_up(&self) -> bool {
        matches!(self, SaveStatus::BackedUp { .. })
    }
}

/// Lodestar knows of no play of it (it may have been played outside Lodestar all the same).
pub fn never_played(g: &Game) -> bool {
    g.play_count == 0 && g.playtime_secs == 0 && g.last_played.is_none()
}

/// The game's mark in the lists (`SavesConfig::marks_list`): its newest backup's time, when it has one and save
/// backups are on. From the backup folder's counts (`Totals::per_game`), never a disk read.
pub fn mark_of(s: &SavesState, c: &crate::saves::SavesConfig, g: &Game) -> Option<i64> {
    if !c.marks_list() {
        return None;
    }
    let key = c.key(g);
    let totals = s.totals.as_ref()?;
    // (Its settings aren't its saves.)
    if totals.settings.contains(&key) {
        return None;
    }
    let newest = |key: &str| totals.per_game.get(key).filter(|(n, _)| *n > 0).map(|(_, newest)| *newest);
    if s.numbers_open.contains(&g.id) {
        return None;
    }
    let given = s.given.iter().filter(|(k, to)| **to == g.id && !totals.settings.contains(*k)).map(|(k, _)| k);
    let own = c.linked(&key).iter().chain(given).filter_map(|k| newest(k)).max();
    // Else its backups from when it had another id (found by its name).
    let when = own.or_else(|| c.names_of(g).iter().find_map(|n| s.orphans.get(&orphan_key(n, console_of(g))).copied()));
    // (A backup of an online game isn't its progress, and what is in a folder the player added may be no save.)
    when.filter(|_| !crate::saves::online::left_out(g, c) && doubt::folders(s, c, g) == doubt::Folders::Right)
}

/// A name as backups are matched by once a game's id has changed (it was removed from the
/// library and added again): its letters and digits, in lower case ("Rayman 2: The Great
/// Escape" and "Rayman 2 - The Great Escape" are one).
pub fn name_key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A name as [`SavesState::orphans`] has it: a game of that name on another console (`console`, empty
/// for a PC game) is another game.
fn orphan_key(name: &str, console: &str) -> String {
    match name_key(name) {
        k if k.is_empty() || console.is_empty() => k,
        k => format!("{k} ({console})"),
    }
}

/// An emulated game's console, empty for other games.
fn console_of(g: &Game) -> &str {
    g.emu.as_ref().map_or("", |e| &e.platform)
}

/// The console of a folder of backups: the copy a restore keeps doesn't say it.
fn console_in(bs: &[crate::saves::store::Backup]) -> &str {
    bs.iter().map(|b| b.console.as_str()).find(|c| !c.is_empty()).unwrap_or_default()
}

/// A library game's names, as [`name_key`]s.
fn game_names(c: &crate::saves::SavesConfig, g: &Game) -> Vec<String> {
    let mut v: Vec<String> = c.names_of(g).map(name_key).into_iter().filter(|k| !k.is_empty()).collect();
    v.dedup();
    v
}

/// Whether a game of these names (`name_key`s) is the one a folder of backups is of: by the
/// game's name in them, or the save-location list's (newer backups).
fn backups_named(bs: &[crate::saves::store::Backup], names: &[String]) -> bool {
    let has = |n: &str| {
        let k = name_key(n);
        !k.is_empty() && names.contains(&k)
    };
    bs.iter().any(|b| has(&b.game.name) || has(&b.store_name) || has(&b.list))
}

/// Why "Back up all" leaves games out, as the Save backups page groups them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// Their store keeps their saves in its cloud.
    Cloud(crate::saves::CloudSource),
    /// Online games: their progress is on their servers.
    Online,
    /// The save-location list doesn't know them (and no folder was added).
    Unknown,
    /// In a Wine prefix other games may share: nothing is guessed there.
    SharedPrefix,
    /// They keep their progress in the Windows registry, not in files.
    Registry,
    /// Emulated, and Lodestar can't tell where their emulator saves.
    Emulated,
    /// Emulated, and their saves are on memory cards, which are backed up on their own.
    OnCard,
    /// Minecraft instances without worlds.
    NoWorlds,
    /// No saves on this computer.
    NoSaves,
}

impl LeftOut {
    pub fn of(o: &Outcome) -> LeftOut {
        match o {
            Outcome::Cloud(_, s) => LeftOut::Cloud(*s),
            Outcome::Online => LeftOut::Online,
            Outcome::NoSaves { why: crate::saves::report::Why::NoEntry, .. } => LeftOut::Unknown,
            Outcome::NoSaves { why: crate::saves::report::Why::SharedPrefix, .. } => LeftOut::SharedPrefix,
            Outcome::NoSaves { why: crate::saves::report::Why::Registry, .. } => LeftOut::Registry,
            Outcome::NoSaves { why: crate::saves::report::Why::NoWorlds, .. } => LeftOut::NoWorlds,
            Outcome::NoSaves { why, .. } if cards::is_on_card(why) => LeftOut::OnCard,
            Outcome::NoSaves { why: crate::saves::report::Why::Unplaced(_), .. } => LeftOut::Emulated,
            _ => LeftOut::NoSaves,
        }
    }

    pub fn heading(self) -> String {
        match self {
            LeftOut::Cloud(s) => format!("{} keeps their saves in its cloud", s.name()),
            LeftOut::Online => "Online games".into(),
            LeftOut::Unknown => "Lodestar doesn't know where their saves are".into(),
            LeftOut::SharedPrefix => "In a Wine prefix other games may share".into(),
            LeftOut::Registry => "Their progress is in the Windows registry".into(),
            LeftOut::Emulated => "Emulated games whose saves Lodestar can't find yet".into(),
            LeftOut::OnCard => "Their saves are on memory cards, backed up on their own".into(),
            LeftOut::NoWorlds => "Minecraft instances without worlds yet".into(),
            LeftOut::NoSaves => "No saves found on this computer".into(),
        }
    }
}

/// The games of one kind of [`LeftOut`], by id and name.
pub type LeftOutGroup = (LeftOut, Vec<(GameId, String)>);

/// What the last backup of many games did, game by game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LastAll {
    /// When it finished (Unix seconds).
    pub when: i64,
    /// A new backup (its size).
    pub made: Vec<(GameId, String, u64)>,
    /// No changes since the game's last backup.
    pub same: Vec<(GameId, String)>,
    /// Left out, with why (`Outcome::Cloud` / `NoSaves`).
    pub left: Vec<(GameId, String, Outcome)>,
    /// Couldn't be backed up, with why.
    pub failed: Vec<(GameId, String, String)>,
    /// Backed up without the folders that couldn't be read, with which.
    pub unread: Vec<(GameId, String, String)>,
}

/// What a restore asks about the backup's folders that aren't known as the game's here.
fn offers_line(offers: &[Offer], home: &Path) -> Option<String> {
    let line = |o: &Offer| {
        let at: Vec<String> = o.at.iter().map(|p| crate::saves::short_path(p, home)).collect();
        let at = at.join(", ");
        match (o.added, o.files) {
            (true, false) => format!(
                "This backup has a save folder you added yourself. It goes to {at} and is added to this game's save folders."
            ),
            (true, true) => {
                format!(
                    "This backup has save files you added yourself. They go to {at} and are added to this game's saves."
                )
            }
            _ => format!(
                "Lodestar doesn't know one of this backup's folders as this game's. It goes to {at} and is added to this \
                 game's save folders. If that isn't where the game saves, cancel."
            ),
        }
    };
    let lines: Vec<String> = offers.iter().map(line).collect();
    (!lines.is_empty()).then(|| lines.join("\n\n"))
}

/// That the game has saves in another folder than the one a backup goes to, before it is restored or after
/// (`done`).
fn two_line(two: &[crate::saves::aim::Two], done: bool, home: &Path) -> Option<String> {
    let t = two.first()?;
    let short = |p: &Path| crate::saves::short_path(p, home);
    let (goes, other) = (short(&t.goes), short(&t.other));
    let more = match two.len() - 1 {
        0 => String::new(),
        1 => " The same goes for one more folder.".to_string(),
        n => format!(" The same goes for {n} more folders."),
    };
    Some(if done {
        format!(
            "This game has saves in two folders here. The backup's are in {goes}; those in {other} are as they were.{more}"
        )
    } else {
        format!("This game has saves in two folders here. The backup goes to {goes}; {other} stays as it is.{more}")
    })
}

/// What the question before a restore of several games says of their newest backups.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LatestNotes {
    pub notes: Vec<String>,
    /// That a store's cloud may put newer saves back.
    pub cloud: Option<String>,
}

/// What [`LatestNotes`] are worked out from: the games, the backups as sorted out, the library, and
/// whether the folders to ask about are known.
#[derive(PartialEq, Eq)]
struct LatestOf(Vec<GameId>, u64, u64, Option<bool>);

/// The question before a restore of several games.
#[derive(Clone, Debug, Default)]
struct Offers {
    /// The backups it is about.
    asked: Vec<(GameId, PathBuf)>,
    /// Those the question has something to ask or say about (None while they are looked at).
    found: Option<Vec<Offered>>,
}

/// "Restore latest for these": the games still to do and how each went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Batch {
    /// Still to restore, in order (the first is running).
    pub queue: Vec<(GameId, String, PathBuf)>,
    /// The folders the question named (`aim::Offer`), by game.
    pub agreed: std::collections::BTreeMap<GameId, Vec<PathBuf>>,
    /// How each game went.
    pub done: Vec<(GameId, String, Went)>,
}

impl Batch {
    /// The games that have to be started once before their saves can be restored: one line for all of
    /// them, and why, game by game.
    pub fn start_first(&self) -> Option<(String, String)> {
        let of = |(_, n, w): &(GameId, String, Went)| match w {
            Went::StartFirst(why) => Some((n.clone(), format!("{n}: {why}"))),
            _ => None,
        };
        let (names, why): (Vec<String>, Vec<String>) = self.done.iter().filter_map(of).unzip();
        let line = match names.as_slice() {
            [] => return None,
            [one] => format!("Start {one} once, close it, then restore again."),
            more => format!("Start these games once, close them, then restore again: {}.", more.join(", ")),
        };
        Some((line, why.join("\n\n")))
    }

    /// The same for a place with room for a few lines: only the first of many games are named.
    pub fn start_first_short(&self) -> Option<String> {
        let first = self.done.iter().filter(|(_, _, w)| matches!(w, Went::StartFirst(_)));
        let names: Vec<String> = first.map(|(_, n, _)| n.clone()).collect();
        if names.len() < 2 {
            return self.start_first().map(|(line, _)| line);
        }
        Some(format!("Start these games once, close them, then restore again: {}.", ticked_names(&names)))
    }

    /// The game being restored, and how many wait.
    pub fn running_line(&self) -> Option<String> {
        let (_, name, _) = self.queue.first()?;
        Some(match self.queue.len() - 1 {
            0 => format!("Restoring {name}…"),
            n => format!("Restoring {name}… · {n} more waiting"),
        })
    }

    /// How each other game went, those not restored first: what to say, and what else there is to know. One game alone has it all
    /// in what is said; of several, each has a short line ([`Went::short_line`]).
    pub fn others(&self) -> impl Iterator<Item = (&Went, String, Option<&str>)> {
        let alone = self.done.len() + self.queue.len() == 1;
        let not = |(_, _, w): &&(GameId, String, Went)| matches!(w, Went::Not(_));
        let rest = |(_, _, w): &&(GameId, String, Went)| !matches!(w, Went::Not(_) | Went::StartFirst(_));
        self.done.iter().filter(not).chain(self.done.iter().filter(rest)).map(move |(_, name, w)| {
            let (line, more) = if alone { (w.line(name), None) } else { w.short_line(name) };
            (w, line, more)
        })
    }
}

/// How one game of "Restore latest for these" went.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Went {
    /// Its latest backup is back; `notes`: what else to know ([`restore_notes`], may be empty), and
    /// `told`: what of it the list of games says too ([`notes_told`]). `settings`: that backup has only
    /// its settings.
    Restored { notes: String, told: String, settings: bool },
    /// It already had every save in its latest backup, but for those `notes` names (may be empty). `two`: that
    /// it has saves in another folder as well ([`two_line`], may be empty).
    Same { notes: String, two: String, settings: bool },
    /// Not restored, and why.
    Not(String),
    /// Not restored: the game has to be started once first, and why.
    StartFirst(String),
}

impl Went {
    /// The same for a list of several games: short, and the rest of it (None: that is all).
    pub fn short_line(&self, name: &str) -> (String, Option<&str>) {
        let Went::Restored { notes, told, settings } = self else { return (self.line(name), None) };
        let mut line =
            format!("{name}: {}", if *settings { "only settings restored, no saves" } else { "saves restored" });
        if !told.is_empty() {
            line = format!("{line}. {told}");
        }
        (line, Some(notes.as_str()).filter(|n| !n.is_empty() && n != told))
    }

    /// "Saves restored for X" and the like, in full.
    pub fn line(&self, name: &str) -> String {
        match self {
            Went::Restored { notes, settings, .. } => {
                let line = restored_line(name, *settings);
                if notes.is_empty() { line } else { format!("{line} {notes}") }
            }
            Went::Same { settings: true, .. } => {
                format!("{name}: already has everything in its latest backup, which has only its settings.")
            }
            Went::Same { notes, two, .. } => {
                let every = if notes.is_empty() { "every" } else { "every other" };
                let more: String = [notes, two].iter().filter(|n| !n.is_empty()).map(|n| format!(" {n}")).collect();
                format!("{name}: already has {every} save in its latest backup.{more}")
            }
            Went::Not(why) | Went::StartFirst(why) => format!("{name}: not restored ({why})."),
        }
    }
}

/// "Saves restored for X.", or what a backup of its settings alone put back.
fn restored_line(name: &str, settings: bool) -> String {
    if settings {
        format!("Settings restored for {name}. Its saves aren't in that backup.")
    } else {
        format!("Saves restored for {name}.")
    }
}

/// What a finished restore adds after "Saves restored": where they are when that isn't where they
/// were backed up, files that changed while it ran and files it left alone (empty when none).
pub fn restore_notes(r: &crate::saves::restore::Restored, home: &Path) -> String {
    let mut t = vec![];
    if let Some((then, now)) = r.moved.first() {
        let short = |p: &Path| crate::saves::short_path(p, home);
        let more = match r.moved.len() - 1 {
            0 => String::new(),
            1 => " (and one more folder)".to_string(),
            n => format!(" (and {n} more folders)"),
        };
        t.push(format!(
            "They were backed up from {} and are now in {}, where the game keeps them today{more}.",
            short(then),
            short(now)
        ));
    }
    t.extend(two_line(&r.two, true, home));
    t.extend(kept_note(r));
    t.extend(left_folders_note(r, home));
    t.extend(from_other_pc_note(r));
    t.extend(left_alone_note(r));
    t.join(" ")
}

/// Of [`restore_notes`], what isn't as the player would expect.
fn notes_told(r: &crate::saves::restore::Restored, home: &Path) -> String {
    let two = two_line(&r.two, true, home);
    two.into_iter()
        .chain(kept_note(r))
        .chain(left_folders_note(r, home))
        .chain(from_other_pc_note(r))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The files that changed while it ran, when there are any.
fn kept_note(r: &crate::saves::restore::Restored) -> Option<String> {
    let n = r.kept.len();
    (n > 0).then(|| {
        format!(
            "{n} file(s) changed while restoring; the earlier version of each is kept beside it as \
             \".before-restore\"."
        )
    })
}

/// What another PC's saves had added that is there still, when there is any.
fn from_other_pc_note(r: &crate::saves::restore::Restored) -> Option<String> {
    let n = r.from_other_pc;
    (n > 0).then(|| format!("{n} file(s) that came with the saves from the other PC are still there."))
}

/// The save folders of the backup that weren't put back, when there are any.
fn left_folders_note(r: &crate::saves::restore::Restored, home: &Path) -> Option<String> {
    let lines: Vec<String> = r.left.iter().map(|(p, why)| why.line(&crate::saves::short_path(p, home))).collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// The files in the save folders that the restored backup doesn't have, when there are any.
fn left_alone_note(r: &crate::saves::restore::Restored) -> Option<String> {
    let n = r.left_alone;
    (n > 0)
        .then(|| format!("{n} other file(s) in the save folders that the backup doesn't have were left as they are."))
}

impl Batch {
    /// The game being restored now.
    pub fn running(&self) -> Option<GameId> {
        self.queue.first().map(|(id, _, _)| *id)
    }
}

/// Games whose saves Lodestar can look for: not streamed or cloud games, nor a RomM game that isn't
/// downloaded.
pub fn can_back_up(g: &Game) -> bool {
    // (Those of a game that only another PC has are there.)
    !no_rom(g) && !matches!(g.source, Source::Moonlight | Source::Paired) && !g.is_cloud() && !g.downloading
}

/// An emulated game without its game file here.
fn no_rom(g: &Game) -> bool {
    matches!(g.source, Source::Emulator | Source::Romm) && g.emu.is_none()
}

impl AppState {
    /// The settings or the library changed: a job under way goes by them too.
    pub(crate) fn saves_limits_changed(&self) {
        if self.saves.busy {
            let limits = self.saves_limits();
            *self.saves.limits.lock() = limits;
        }
    }

    fn saves_limits(&self) -> crate::saves::store::Limits {
        let c = &self.config.save_backups;
        let mut limits = crate::saves::store::Limits::of(c);
        // The backup being restored, those of "Restore latest", and the one a question is about.
        let s = &self.saves;
        let queued = s.batch.iter().flat_map(|b| b.queue.iter().map(|(_, _, p)| p));
        let asked = s.newer.iter().map(|(_, p, _)| p);
        limits.wanted = s.restoring_from.iter().chain(queued).chain(asked).cloned().collect();
        let restored = s.restoring.into_iter().chain(s.batch.iter().flat_map(|b| b.queue.iter().map(|q| q.0)));
        let changing = restored.chain(self.sharing.exchanges.under_way).filter_map(|id| self.library.get(id));
        limits.busy = changing.flat_map(|g| c.linked(&c.key(g))).collect();
        // What the backup thread found and isn't in the settings yet stays.
        limits.split = c.split();
        limits.split.extend(self.saves.limits.lock().split.clone());
        let unsure = |g: &&Game| c.unsettled(g).is_some() && !s.numbers_known.contains(&(g.id, g.name.clone()));
        limits.unsure = self.library.games.iter().filter(unsure).map(|g| c.key(g)).collect();
        // A game's own choice may be for the backups from when it had another id too, and one made
        // then for its backups now (by its names, so it holds before the backup folder was listed
        // here).
        if !c.games.is_empty() {
            limits.owned = self.library_keys();
            for r in c.games.iter().filter(|(k, _)| !limits.owned.contains(*k)).map(|(_, r)| r) {
                if let Some(keep) = r.keep() {
                    limits.named.entry(name_key(&r.name)).or_default().push(keep);
                }
            }
            let gone = limits.named.clone();
            for g in &self.library.games {
                let key = c.key(g);
                let own = limits.games.get(&key).copied();
                if let Some(keep) = own {
                    for k in c.linked(&key).into_iter().skip(1) {
                        limits.linked.entry(k).or_default().push(keep);
                    }
                }
                for n in game_names(c, g) {
                    match own {
                        Some(keep) => limits.named.entry(n).or_default().push(keep),
                        None => {
                            if let Some(v) = gone.get(&n) {
                                limits.maybe.entry(key.clone()).or_default().extend(v);
                            }
                        }
                    }
                }
            }
        }
        limits
    }

    pub(crate) fn saves_ctx(&self) -> Ctx {
        let c = &self.config.save_backups;
        let limits = self.saves_limits();
        *self.saves.limits.lock() = limits;
        Ctx {
            folder: c.folder(&self.paths),
            chosen: c.folder.is_some(),
            limits: self.saves.limits.clone(),
            paths: self.paths.clone(),
            scan: self.config.scan.clone(),
            online: self.saves_used(),
            cloud_backed: c.cloud_backed(),
            turn: None,
        }
    }

    pub(crate) fn saves_send(&mut self, mut job: Job) {
        let ctx = self.saves_ctx();
        self.fill_emulated(job.games_mut());
        self.with_others(job.games_mut());
        if self.saves.worker.is_none() {
            let ui = self.ctx().clone();
            self.saves.worker = Some(Worker::start(move || ui.request_repaint()));
        }
        if let Some(w) = &self.saves.worker {
            w.send(ctx, job);
            self.saves.sent += 1;
        }
        self.saves.busy = true;
    }

    /// The library's games, for which folders may be another's.
    pub(crate) fn with_others(&self, infos: &mut [GameInfo]) {
        if infos.is_empty() {
            return;
        }
        let games = &self.library.games;
        let others = std::sync::Arc::new(crate::saves::find::others::Others::of(games, &self.config.save_backups));
        for g in infos {
            let copies = others.copies(g.id).into_iter().filter_map(|id| self.library.get(id));
            let copy = |c: &Game| crate::saves::find::copies::Copy {
                info: self.game_info(c),
                on: self.game_when(c) != crate::saves::rules::When::ByHand,
            };
            g.copies = copies.map(copy).collect();
            g.others = Some(others.clone());
        }
    }

    /// What the backup thread needs to know of the library for the emulated games among these.
    fn fill_emulated(&self, games: &mut [GameInfo]) {
        // Which files are games', for the last check of an emulated game's saves.
        let mut emulated = games.iter_mut().filter_map(|g| g.emu.as_mut()).peekable();
        if emulated.peek().is_some() {
            let roms = std::sync::Arc::new(crate::saves::emu::guard::Roms::of(&self.library.games));
            let alike = crate::saves::emu::Alike::of(&self.library.games);
            let reg = self.emulators();
            emulated.for_each(|e| {
                (e.roms, e.alike) = (Some(roms.clone()), alike.others(&e.game));
                e.reg = reg.clone().or(e.reg.take());
            });
        }
    }

    /// At start: an interrupted restore is finished (always, even with backups off since),
    /// half-written backups are tidied, and the list is checked when due.
    fn saves_start(&mut self) {
        self.saves.started = true;
        self.saves.used = self.saves_used();
        let journal = self.paths.data_dir.join("save-backups");
        let unfinished = crate::saves::restore::unfinished(&journal, &self.saves.unfinished_stuck);
        if unfinished {
            self.saves.unfinished = Some(std::time::Instant::now() + PAGE_AGAIN);
        }
        if self.saves.used || unfinished {
            self.saves_send(Job::Recover);
        }
        if self.saves.used {
            self.saves_send(Job::CheckList { force: false });
            self.count_saves();
            self.moving_start();
        }
    }

    pub(crate) fn game_info(&self, g: &Game) -> GameInfo {
        let on_change = self.game_when(g) == crate::saves::rules::When::OnChange;
        GameInfo { on_change, ..GameInfo::of(g, &self.config.save_backups) }
    }

    /// [`game_info`](Self::game_info), with the backups it made while it had another id
    /// ([`adopted_backups`](Self::adopted_backups)): for looking at one game, and restoring.
    pub(crate) fn game_info_adopting(&self, g: &Game) -> GameInfo {
        self.game_info_in(&self.owned_keys(), g)
    }

    fn game_info_in(&self, owned: &std::collections::HashSet<String>, g: &Game) -> GameInfo {
        let mut info = self.game_info(g);
        info.check = Some(self.folder_check(g));
        info.adopted = self.adopted_in(owned, g).iter().filter_map(|bs| bs.first()).map(|b| b.game.clone()).collect();
        info
    }

    /// The backup folder was listed, or the library changed: which backups are found by name.
    pub(crate) fn name_backups(&mut self) {
        // Nothing is concluded from backups that can't be seen.
        if self.saves.totals.as_ref().is_some_and(|t| t.away.is_some()) {
            self.saves.orphans.clear();
            return;
        }
        self.saves.named += 1;
        self.saves.known.due = true;
        self.forget_old_names();
        // (A game added since may be the one asked about.)
        if self.answer_anothers() {
            self.save_config();
        }
        self.follow_folders();
        self.saves.numbers_open = self.open_numbers();
        self.saves.given = self.given_now();
        self.saves_limits_changed();
        self.saves.orphans = self.orphan_names();
        self.check_numbers();
    }

    /// The newest backup of each name whose backups no game of the library owns by store and id
    /// (`SavesState::orphans`), by [`orphan_key`].
    fn orphan_names(&self) -> std::collections::HashMap<String, i64> {
        let mut v = std::collections::HashMap::new();
        let Some(t) = self.saves.totals.as_ref() else { return v };
        let mut owned = self.library_keys();
        owned.extend(self.undecided());
        owned.extend(self.saves.given.keys().cloned());
        let stray = |key: String| !owned.contains(&key) && !crate::saves::emu::card::is_key(&key);
        for bs in t.all.iter().filter(|bs| bs.first().is_some_and(|b| stray(b.game.key()))) {
            for b in self.linked_backups(&bs[0].game.key()).into_iter().flatten() {
                let keys = [&b.game.name, &b.store_name, &b.list].map(|n| orphan_key(n, console_in(bs)));
                for k in keys.into_iter().filter(|k| !k.is_empty()) {
                    let e = v.entry(k).or_insert(b.created);
                    *e = (*e).max(b.created);
                }
            }
        }
        v
    }

    /// The backups under a key, and those the player said are the same game's.
    fn linked_backups(&self, key: &str) -> Vec<&[crate::saves::store::Backup]> {
        let keys = self.config.save_backups.linked(key);
        let all = self.saves.totals.iter().flat_map(|t| &t.all);
        all.filter(|bs| bs.first().is_some_and(|b| keys.contains(&b.game.key()))).map(Vec::as_slice).collect()
    }

    /// The keys (`<source>-<source id>`) of the library's games and the memory cards.
    fn library_keys(&self) -> std::collections::HashSet<String> {
        let c = &self.config.save_backups;
        self.library.games.iter().chain(self.card_items()).flat_map(|g| c.linked(&c.key(g))).collect()
    }

    /// The folders of backups that are this game's though made under another id: no game of the
    /// library has their store and id, and they are of a game of its name (removed from the
    /// library and added again: Lutris gives such a game a new id).
    pub fn adopted_backups(&self, g: &Game) -> Vec<&[crate::saves::store::Backup]> {
        self.adopted_in(&self.owned_keys(), g)
    }

    /// The keys backups aren't found by name under: those of the library's games and of the ones still
    /// asked about. (Worked out once for several games: a library may have thousands.)
    fn owned_keys(&self) -> std::collections::HashSet<String> {
        let mut owned = self.library_keys();
        owned.extend(self.undecided());
        owned
    }

    fn adopted_in(&self, owned: &std::collections::HashSet<String>, g: &Game) -> Vec<&[crate::saves::store::Backup]> {
        let Some(t) = self.saves.totals.as_ref() else { return vec![] };
        let names = game_names(&self.config.save_backups, g);
        // Those games before it left under its Lutris number: only as the player said.
        let c = &self.config.save_backups;
        let (own, linked) = (c.key(g), c.linked(&c.key(g)));
        let asked = c.holder(g).into_iter().flat_map(|h| &h.asks).map(|a| format!("{}-{}", g.source.key(), a.of));
        let asked: Vec<String> = asked.collect();
        let its = |bs: &[crate::saves::store::Backup]| {
            let Some(key) = bs.first().map(|b| b.game.key()) else { return false };
            if key == own {
                return false;
            }
            if let Some(to) = self.saves.given.get(&key) {
                return *to == g.id;
            }
            // (A memory card is only ever itself.)
            if cards::is_card_id(g.id) || crate::saves::emu::card::is_key(&key) {
                return false;
            }
            let named = || self.linked_backups(&key).iter().any(|bs| backups_named(bs, &names));
            linked.contains(&key) || !asked.contains(&key) && !owned.contains(&key) && named()
        };
        t.all.iter().filter(|bs| its(bs)).filter(|bs| console_in(bs) == console_of(g)).map(Vec::as_slice).collect()
    }

    fn adopted_keys(&self, id: Option<GameId>) -> Vec<String> {
        let Some(g) = id.and_then(|id| self.saves_game(id)) else { return vec![] };
        self.adopted_backups(g).iter().filter_map(|bs| Some(bs.first()?.game.key())).collect()
    }

    /// A game's backups, its own and those from when it had another id, newest first.
    pub fn backups_of(&self, id: GameId) -> Vec<crate::saves::store::Backup> {
        self.backups_in(&self.owned_keys(), id)
    }

    /// The same for several games ([`owned_keys`](Self::owned_keys)).
    fn backups_in(&self, owned: &std::collections::HashSet<String>, id: GameId) -> Vec<crate::saves::store::Backup> {
        let Some(g) = self.saves_game(id) else { return vec![] };
        let Some(t) = self.saves.totals.as_ref() else { return vec![] };
        let key = self.config.save_backups.key(g);
        let open = self.saves.numbers_open.contains(&id);
        let mut v: Vec<crate::saves::store::Backup> = t
            .all
            .iter()
            .filter(|bs| bs.first().is_some_and(|b| b.game.key() == key))
            .flatten()
            // (Not another's, while that isn't settled.)
            .filter(|b| !open || name_key(b.launcher_name()) == name_key(&g.name))
            .chain(self.adopted_in(owned, g).into_iter().flatten())
            .cloned()
            .collect();
        v.sort_by(|a, b| b.created.cmp(&a.created).then(b.path.cmp(&a.path)));
        v
    }

    /// Whether a folder can be kept in the settings: one whose name isn't text (not UTF-8) can't,
    /// and keeping it would make every later save of the settings fail.
    pub(crate) fn keepable(&mut self, path: &Path) -> bool {
        if path.to_str().is_some() {
            return true;
        }
        self.notify_error(
            "Lodestar can't keep a folder or file whose name has characters it can't read: rename it, or choose \
             another.",
        );
        false
    }

    /// Folders and files Lodestar found for a game that the player left out.
    pub fn left_out_save_folders(&self, id: GameId) -> Vec<PathBuf> {
        let Some(g) = self.library.get(id).filter(|_| !self.saves.numbers_open.contains(&id)) else { return vec![] };
        self.config.save_backups.off.get(&self.config.save_backups.key(g)).cloned().unwrap_or_default()
    }

    /// Leave a folder (or file) Lodestar found out of a game's backups (and look again).
    pub fn leave_out_save_folder(&mut self, id: GameId, path: PathBuf) {
        if self.number_waits(id) {
            return;
        }
        if !self.keepable(&path) {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let key = self.config.save_backups.key(g);
        let v = self.config.save_backups.off.entry(key).or_default();
        if !v.contains(&path) {
            v.push(path);
        }
        self.config.save_backups.name_folders(g);
        self.save_config();
        self.look_at_saves(id);
    }

    /// Back up a folder the player left out again.
    pub fn include_save_folder(&mut self, id: GameId, path: &Path) {
        if self.number_waits(id) {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let key = self.config.save_backups.key(g);
        if let Some(v) = self.config.save_backups.off.get_mut(&key) {
            v.retain(|p| p != path);
            if v.is_empty() {
                self.config.save_backups.off.remove(&key);
            }
        }
        self.config.save_backups.name_folders(g);
        self.save_config();
        self.look_at_saves(id);
    }

    /// The player's own save folders for a game.
    pub fn own_save_folders(&self, id: GameId) -> Vec<PathBuf> {
        let Some(g) = self.library.get(id).filter(|_| !self.saves.numbers_open.contains(&id)) else { return vec![] };
        self.config.save_backups.own.get(&self.config.save_backups.key(g)).cloned().unwrap_or_default()
    }

    /// Add one of the player's own save folders to a game (and look again).
    pub fn add_own_save_folder(&mut self, id: GameId, path: PathBuf) {
        self.own_not_given(id, &path);
        self.add_save_folder(id, path);
    }

    /// Whether it is new to the game.
    fn add_save_folder(&mut self, id: GameId, path: PathBuf) -> bool {
        if self.number_waits(id) || !self.keepable(&path) {
            return false;
        }
        let Some(g) = self.library.get(id) else { return false };
        let key = self.config.save_backups.key(g);
        let v = self.config.save_backups.own.entry(key).or_default();
        let new = !v.contains(&path);
        if new {
            v.push(path);
        }
        self.config.save_backups.name_folders(g);
        self.saves.known.due = true;
        self.save_config();
        self.look_at_saves(id);
        new
    }

    pub fn remove_own_save_folder(&mut self, id: GameId, path: &Path) {
        if self.number_waits(id) {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let key = self.config.save_backups.key(g);
        if let Some(v) = self.config.save_backups.own.get_mut(&key) {
            v.retain(|p| p != path);
            if v.is_empty() {
                self.config.save_backups.own.remove(&key);
            }
        }
        self.config.save_backups.forget_fine();
        self.config.save_backups.name_folders(g);
        self.saves.known.due = true;
        self.save_config();
        self.look_at_saves(id);
    }

    /// Back up these games' saves now (a category, all games). Games whose store keeps their
    /// saves in its cloud are left out unless the settings include them.
    pub fn back_up_saves(&mut self, ids: &[GameId]) {
        self.back_up_as(ids, Kind::Manual, false);
    }

    /// Back up one game's saves now, by hand (its Save backups dialog / menu): also when its
    /// store's cloud keeps them.
    pub fn back_up_game_saves(&mut self, id: GameId) {
        self.back_up_as(&[id], Kind::Manual, true);
    }

    fn back_up_as(&mut self, ids: &[GameId], kind: Kind, by_hand: bool) {
        if !self.config.save_backups.enabled {
            return;
        }
        let games: Vec<GameInfo> = ids
            .iter()
            .filter_map(|id| self.saves_game(*id))
            .filter(|g| can_back_up(g))
            .map(|g| self.game_info(g))
            .collect();
        if games.is_empty() {
            if kind == Kind::Manual {
                self.notify(
                    "Saves of streamed and cloud games, and of games that aren't downloaded, can't be backed up.",
                );
            }
            return;
        }
        if games.len() > 1 && self.saves.progress.is_some() {
            self.notify("Already backing up saves…");
            return;
        }
        if games.len() > 1 {
            self.saves.progress = Some((0, games.len(), String::new()));
        }
        self.settle_game_rules(games.iter().map(|g| g.id).collect());
        self.saves_send(Job::Backup { games, kind, by_hand });
    }

    /// Back up every game's saves, and the memory cards.
    pub fn back_up_all_saves(&mut self) {
        let games = self.library.games.iter().filter(|g| can_back_up(g)).chain(self.cards_to_back_up());
        let ids: Vec<GameId> = games.map(|g| g.id).collect();
        self.back_up_saves(&ids);
    }

    /// A restore waits: this game, or any game started from Lodestar, runs.
    pub fn restore_waits(&self, id: GameId) -> bool {
        crate::ui::launching::is_active(self, id) || !self.launcher.active_games().is_empty()
    }

    /// Why the game `id` can't start yet: saves are being put back, by hand, from another PC, or by a restore that was
    /// cut off. (Not only its own: a memory card, or an entry for the same game, has them too.)
    pub(crate) fn waits_for_saves(&self, id: GameId) -> Option<String> {
        let what = match self.saves_going_back().filter(|_| self.saves.went_ahead.is_none())? {
            Some(of) if of == id => "its saves are in place".to_string(),
            Some(of) => {
                let of = self.saves_game(of).map_or("another game", |g| g.display_name());
                format!("the saves of {of} are in place")
            }
            None => "a restore that was cut off is finished".to_string(),
        };
        Some(format!("{} starts once {what}.", self.game_name(id)))
    }

    /// Saves are being put back: of this game, or (None) by a restore that was cut off.
    fn saves_going_back(&self) -> Option<Option<GameId>> {
        let finishing = |w: &Worker| w.finishing.load(std::sync::atomic::Ordering::SeqCst);
        let of = self.saves.restoring.or_else(|| self.replaced_from_a_pc());
        (of.is_some() || self.saves.worker.as_ref().is_some_and(finishing)).then_some(of)
    }

    /// A start didn't wait for saves any longer, and what puts them back hasn't answered yet.
    pub(crate) fn went_ahead_of_saves(&self) -> bool {
        self.saves.went_ahead.is_some()
    }

    /// The start of `id` has waited for long: it goes ahead with the saves that are here, unless some are being replaced
    /// right now (false). From here on none are.
    pub(crate) fn goes_ahead_of_saves(&mut self, id: GameId) -> bool {
        let Some(what) = self.saves_going_back() else { return true };
        let dir = self.paths.data_dir.join("save-backups");
        let Some(turn) = crate::saves::turn::going_ahead(&dir) else { return false };
        self.saves.went_ahead = Some((id, turn));
        let why = match what {
            Some(of) => {
                let of = self.saves_game(of).map_or("another game", |g| g.display_name());
                format!("Putting back those of {of} takes too long. From now on none are replaced.")
            }
            None => "Finishing a restore that was cut off takes too long, so some may be from the backup and some not."
                .into(),
        };
        self.notify_long(format!("{} starts with the saves that are here. {why}", self.game_name(id)));
        true
    }

    /// The game `id` starts now: no restore begins from here on.
    pub(crate) fn no_restores_from_now(&self, id: GameId) {
        if let Some(w) = &self.saves.worker {
            w.running.lock().insert(id);
        }
    }

    /// The restore a start waited for went wrong: the player may not want to play with the saves that are here.
    pub(crate) fn no_start_without(&mut self) {
        if let Some(id) = self.starts_after_saves() {
            self.cancel_switch();
            self.notify_error(format!("{} wasn't started: the saves weren't put back.", self.game_name(id)));
        }
    }

    /// Restore one of a game's backups (refused while it runs).
    ///
    /// The folders its question named ([`offers_note`](Self::offers_note)) are agreed to with it.
    pub fn restore_saves(&mut self, id: GameId, backup: PathBuf) {
        let question = self.saves.newer.take().filter(|(i, b, _)| (*i, b) == (id, &backup));
        let offers = question.and_then(|(_, _, found)| found).map(|f| f.offers).unwrap_or_default();
        let agreed = offers.into_iter().flat_map(|o| o.at).collect();
        let Some(game) = self.may_restore(id) else { return };
        self.saves.fuller = self.fuller_backup_note(id, &backup);
        self.saves.restoring = Some(id);
        self.saves.restoring_from = Some(backup.clone());
        self.saves.restored = None;
        self.saves_send(Job::Restore { game, backup, agreed });
    }

    /// The game, or card, a restore can begin for now. None: it is said why not.
    fn may_restore(&mut self, id: GameId) -> Option<GameInfo> {
        let g = self.saves_game(id)?;
        if self.saves.restoring.is_some() {
            self.notify("One restore at a time: wait for the one running.");
            return None;
        }
        if self.restore_waits(id) {
            let why = format!("Close {} first: saves are never restored while a game runs.", g.display_name());
            self.saves.restored = Some((id, Err(why.clone())));
            self.notify_error(why);
            return None;
        }
        Some(self.game_info_adopting(g))
    }

    /// The Save backups page opened: its backups are listed again, what a backup holds is read
    /// again when shown, and the games a backup of all of them leaves out are found (unless a
    /// "Back up all" said so in the last few minutes: then the page shows its answer).
    pub fn open_backups_page(&mut self) {
        self.count_saves();
        self.cards_changed();
        self.saves.contents.clear();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let fresh = self.saves.last_all.as_ref().is_some_and(|l| (0..300).contains(&(now - l.when)));
        if !(fresh && self.saves.left_out.is_some()) {
            self.survey_saves();
        }
    }

    /// Ask which games a backup of many games leaves out, and why (`saves.left_out`).
    pub fn survey_saves(&mut self) {
        let games: Vec<GameInfo> =
            self.library.games.iter().filter(|g| can_back_up(g)).map(|g| self.game_info(g)).collect();
        self.saves.left_out = None;
        self.saves_send(Job::Survey { games, all: true });
    }

    /// These games were restored: whether a backup of many games still leaves them out.
    fn survey_again(&mut self, ids: &[GameId]) {
        if self.saves.left_out.is_none() || ids.is_empty() {
            return;
        }
        let games = ids.iter().filter_map(|id| self.saves_game(*id));
        let games = games.map(|g| self.game_info(g)).collect();
        self.saves_send(Job::Survey { games, all: false });
    }

    /// Ask what a backup holds (`saves.contents`), once.
    pub fn backup_contents(&mut self, backup: &Path) {
        if !self.saves.contents.contains_key(backup) {
            // Asked once: "Reading…" until it is answered.
            self.saves.contents.insert(backup.to_path_buf(), Err(String::new()));
            self.saves_send(Job::Contents { backup: backup.to_path_buf() });
        }
    }

    /// Every game with backups, newest backup first (then by name).
    pub fn backed_up_games(&self) -> Vec<BackedUp> {
        let Some(t) = self.saves.totals.as_ref() else { return vec![] };
        // Each frame the page is open: the library by store and id, and by name, once.
        let c = &self.config.save_backups;
        let games = self.library.games.iter().filter(|g| !self.saves.numbers_open.contains(&g.id));
        let games = games.chain(self.card_items());
        let by_ref: std::collections::HashMap<String, GameId> =
            games.flat_map(|g| c.linked(&c.key(g)).into_iter().map(|k| (k, g.id))).collect();
        let mut by_name: std::collections::HashMap<String, GameId> = Default::default();
        // The installed one first (the same game from two stores), then the oldest in the library.
        let mut games: Vec<&Game> = self.library.games.iter().collect();
        games.sort_by_key(|g| (!g.installed, g.id));
        for g in games {
            let names = c.names_of(g).map(|n| orphan_key(n, console_of(g)));
            for n in names.into_iter().filter(|k| !k.is_empty()) {
                by_name.entry(n).or_insert(g.id);
            }
        }
        let undecided = self.undecided();
        let mut v: Vec<BackedUp> = vec![];
        let mut at: std::collections::HashMap<GameId, usize> = Default::default();
        for bs in &t.all {
            let Some(first) = bs.first() else { continue };
            // Its game by store and id, else (made under another id) by name.
            let given = self.saves.given.get(&first.game.key());
            let id = by_ref.get(&first.game.key()).or(given).copied().or_else(|| {
                let key = first.game.key();
                if undecided.contains(&key) || crate::saves::emu::card::is_key(&key) {
                    return None;
                }
                let bs = self.linked_backups(&first.game.key());
                bs.into_iter()
                    .flat_map(|bs| bs.iter().map(move |b| (b, console_in(bs))))
                    .flat_map(|(b, console)| [&b.game.name, &b.store_name, &b.list].map(|n| orphan_key(n, console)))
                    .find_map(|k| by_name.get(&k).copied().filter(|_| !k.is_empty()))
            });
            if let Some(i) = id.and_then(|id| at.get(&id).copied()) {
                let e = &mut v[i];
                e.backups.extend(bs.iter().cloned());
                e.backups.sort_by(|a, b| b.created.cmp(&a.created).then(b.path.cmp(&a.path)));
                e.newest = e.newest.max(bs.iter().map(|b| b.created).max().unwrap_or(0));
                e.bytes += bs.iter().map(|b| b.size).sum::<u64>();
                continue;
            }
            let g = id.and_then(|id| self.saves_game(id));
            if let Some(id) = id {
                at.insert(id, v.len());
            }
            v.push(BackedUp {
                key: g.map_or_else(|| first.game.key(), |g| self.config.save_backups.key(g)),
                id,
                name: g.map_or_else(|| first.game.name.clone(), |g| g.display_name().to_string()),
                newest: bs.iter().map(|b| b.created).max().unwrap_or(0),
                bytes: bs.iter().map(|b| b.size).sum(),
                backups: bs.clone(),
            });
        }
        v.sort_by(|a, b| b.newest.cmp(&a.newest).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        v
    }

    /// The games "Back up all" leaves out, by why (in the order first met), each by name; None
    /// while that is being found out.
    pub fn left_out_groups(&self) -> Option<Vec<LeftOutGroup>> {
        let mut groups: Vec<LeftOutGroup> = vec![];
        for (id, name, o) in self.saves.left_out.as_ref()? {
            let k = LeftOut::of(o);
            match groups.iter_mut().find(|g| g.0 == k) {
                Some(g) => g.1.push((*id, name.clone())),
                None => groups.push((k, vec![(*id, name.clone())])),
            }
        }
        Some(groups)
    }

    /// A game's newest backup this Lodestar can restore.
    pub fn latest_backup(&self, id: GameId) -> Option<crate::saves::store::Backup> {
        latest_of(&self.backups_of(id)).cloned()
    }

    /// The game's backups for a question about one: the open page's before the folder was listed.
    fn backups_asked(&self, id: GameId) -> Vec<crate::saves::store::Backup> {
        let list = self.backups_of(id);
        match self.saves.view.as_ref().filter(|(v, _)| *v == id && list.is_empty()) {
            Some((_, Some(v))) => v.backups.clone(),
            _ => list,
        }
    }

    /// What to say before restoring `backup` when it holds several Steam accounts' saves.
    pub fn accounts_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let n = match self.backups_asked(id).iter().find(|b| b.path == backup) {
            Some(b) => b.steam_accounts(),
            // (Another game's, to be restored to this one.)
            None => self.saves.totals.as_ref()?.all.iter().flatten().find(|b| b.path == backup)?.steam_accounts(),
        };
        (n > 1).then(|| format!("This backup has the saves of {n} Steam accounts. All of them are put back."))
    }

    /// What the open question before a restore of the newest backups of several games says. Asked each frame:
    /// worked out again only when something it goes by changed.
    pub fn latest_notes(&mut self, ids: &[GameId]) -> std::sync::Arc<LatestNotes> {
        let known = self.saves.latest_notes.as_ref();
        let of = |st: &Self| LatestOf(ids.to_vec(), st.saves.named, st.library.generation, st.offers_found());
        if let Some((_, notes)) = known.filter(|(k, _)| *k == of(self) && k.3.is_some()) {
            return notes.clone();
        }
        self.look_for_offers(ids);
        let notes = std::sync::Arc::new(self.latest_notes_now(ids));
        self.saves.latest_notes = Some((of(self), notes.clone()));
        notes
    }

    /// The same, worked out now.
    pub fn latest_notes_now(&self, ids: &[GameId]) -> LatestNotes {
        let lists = self.lists(ids);
        let notes = [
            self.offers_notes(),
            self.settings_backups_note(&lists),
            self.accounts_notes(&lists),
            self.fuller_backups_note(&lists),
            self.cards_left_note(),
        ];
        LatestNotes { notes: notes.into_iter().flatten().collect(), cloud: self.restore_cloud_note(ids) }
    }

    /// The backups of each of several games.
    fn lists(&self, ids: &[GameId]) -> Vec<(&Game, Vec<crate::saves::store::Backup>)> {
        let owned = self.owned_keys();
        let games = ids.iter().filter_map(|id| self.saves_game(*id));
        games.map(|g| (g, self.backups_in(&owned, g.id))).collect()
    }

    /// [`accounts_note`](Self::accounts_note) for the newest backup of several games.
    fn accounts_notes(&self, lists: &[(&Game, Vec<crate::saves::store::Backup>)]) -> Option<String> {
        let several = lists.iter().filter(|(_, list)| latest_of(list).is_some_and(|b| b.steam_accounts() > 1));
        let of: Vec<&str> = several.map(|(g, _)| g.display_name()).collect();
        (!of.is_empty()).then(|| {
            format!("{}: the backup has the saves of several Steam accounts. All of them are put back.", names(&of))
        })
    }

    /// Whether the backup at `path` has only its game's settings.
    pub fn settings_backup(&self, path: &Path) -> bool {
        let shown = [&self.saves.view, &self.saves.page_view].into_iter().flatten().filter_map(|(_, v)| v.as_ref());
        let listed = self.saves.totals.iter().flat_map(|t| t.all.iter().flatten());
        shown.flat_map(|v| &v.backups).chain(listed).any(|b| b.path == path && b.settings)
    }

    /// What to say before restoring the newest backups of several games when some have only settings.
    fn settings_backups_note(&self, lists: &[(&Game, Vec<crate::saves::store::Backup>)]) -> Option<String> {
        let only = lists.iter().filter(|(_, list)| latest_of(list).is_some_and(|b| b.settings));
        let of: Vec<&str> = only.map(|(g, _)| g.display_name()).collect();
        (!of.is_empty()).then(|| format!("{}: the backup has only settings, not the saves.", names(&of)))
    }

    /// What to say before restoring `backup` when an earlier backup of the game holds more.
    pub fn fuller_backup_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let list = self.backups_asked(id);
        let b = list.iter().find(|b| b.path == backup)?;
        fuller_note(&list, b)
    }

    /// The same for the newest backup of several games: which of them to look at first.
    fn fuller_backups_note(&self, lists: &[(&Game, Vec<crate::saves::store::Backup>)]) -> Option<String> {
        let more = lists.iter().filter(|(_, list)| latest_of(list).is_some_and(|b| fuller(list, b).is_some()));
        let of: Vec<&str> = more.map(|(g, _)| g.display_name()).collect();
        (!of.is_empty()).then(|| {
            format!(
                "{}: an earlier backup holds more than the newest one. If the saves you want are in that one, restore it \
                 from the game's own backups instead.",
                names(&of)
            )
        })
    }

    /// "Restore latest" for these games, one after the other: each game's newest backup goes back
    /// (the saves it has now are backed up first, as for any restore). A game with no backup, or
    /// while a game runs, is skipped and said so. Asked once, by the page, before this.
    pub fn restore_latest(&mut self, ids: &[GameId]) {
        if self.saves.restoring.is_some() || self.saves.batch.as_ref().is_some_and(|b| !b.queue.is_empty()) {
            self.notify("One restore at a time: wait for the one running.");
            return;
        }
        let mut batch = Batch::default();
        let offers = self.saves.offers.take().and_then(|o| o.found).unwrap_or_default();
        // (A memory card holds other games' saves too: one by one, each with its own question.)
        for &id in ids.iter().filter(|id| !cards::is_card_id(**id)) {
            let Some(g) = self.saves_game(id) else { continue };
            let name = g.display_name().to_string();
            match self.latest_backup(id) {
                None => batch.done.push((id, name, Went::Not("no backup this Lodestar can restore".into()))),
                Some(_) if self.restore_waits(id) => {
                    let why = match crate::ui::launching::running(self) {
                        Some(r) if r != id => format!("{} is running", crate::ui::game_name(self, r)),
                        _ => "it is running".to_string(),
                    };
                    batch.done.push((id, name, Went::Not(why)));
                }
                Some(b) => {
                    let its = offers.iter().filter(|o| (o.id, &o.backup) == (id, &b.path));
                    let agreed: Vec<PathBuf> = its.flat_map(|o| &o.offers).flat_map(|o| o.at.clone()).collect();
                    if !agreed.is_empty() {
                        batch.agreed.insert(id, agreed);
                    }
                    batch.queue.push((id, name, b.path));
                }
            }
        }
        self.saves.batch = Some(batch);
        self.restore_next();
    }

    /// The batch's next game, or its summary once all are done.
    fn restore_next(&mut self) {
        // (A game that waits to start goes first.)
        let first = self.starts_after_saves().or(self.saves.went_ahead.as_ref().map(|w| w.0));
        if let Some(first) = first.map(|id| self.game_name(id))
            && let Some(b) = self.saves.batch.as_mut()
        {
            let not = |(id, name, _)| (id, name, Went::Not(format!("{first} was started")));
            b.done.extend(b.queue.drain(..).map(not));
        }
        loop {
            let Some(b) = self.saves.batch.as_mut() else { return };
            let Some((id, _, path)) = b.queue.first().cloned() else { break };
            let agreed = b.agreed.remove(&id).unwrap_or_default();
            match self.library.get(id) {
                Some(g) => {
                    let game = self.game_info_adopting(g);
                    self.saves.restoring = Some(id);
                    self.saves.restoring_from = Some(path.clone());
                    self.saves_send(Job::Restore { game, backup: path, agreed });
                    return;
                }
                // Gone from the library meanwhile.
                None => {
                    let (id, name, _) = b.queue.remove(0);
                    b.done.push((id, name, Went::Not("no longer in your library".into())));
                }
            }
        }
        let Some(b) = self.saves.batch.take() else { return };
        let line = batch_summary(&b.done);
        let put_back = |w: &Went| matches!(w, Went::Restored { .. } | Went::Same { .. });
        let ids: Vec<GameId> = b.done.iter().filter(|(_, _, w)| put_back(w)).map(|(id, ..)| *id).collect();
        self.survey_again(&ids);
        self.saves.batch = Some(b);
        self.notify_long(line);
    }

    /// Look up a game's save folders and backups (`saves.view`).
    pub fn look_at_saves(&mut self, id: GameId) {
        let Some(g) = self.saves_game(id) else { return };
        let game = self.game_info_adopting(g);
        let keep = self.saves.view.take().filter(|(v, _)| *v == id).and_then(|(_, v)| v);
        self.saves.view = Some((id, keep));
        self.saves.looks += 1;
        self.saves_send(Job::Look { game });
    }

    /// A game page shows this game's Saves section: what is found, once (again after a backup or
    /// a restore of it, or a folder added).
    pub fn look_for_page(&mut self, id: GameId) {
        // Another Lodestar was busy then: asked again after a while.
        if let Some(at) = self.saves.locked_at.filter(|_| !self.saves.busy) {
            match LOCKED_AGAIN.checked_sub(at.elapsed()) {
                Some(left) => self.ctx().request_repaint_after(left),
                None => {
                    self.saves.locked_at = None;
                    self.look_again(id);
                }
            }
        }
        if !self.saves_used() {
            return;
        }
        let Some(g) = self.saves_game(id).filter(|g| can_back_up(g)) else { return };
        let emulators = page_emulators(g);
        let as_then =
            |(launch, dir, own): &PageStart| (launch, dir, own) == (&g.launch, &g.install_dir, &g.launch_override);
        if self.saves.page_view.as_ref().is_some_and(|(v, _)| *v == id)
            && self.saves.page_emulators == emulators
            && self.saves.page_start.as_ref().is_none_or(as_then)
        {
            // (Played since: that may say more of a folder the player added. Once nothing runs.)
            let plays = self.history.of_game(id).len();
            if plays != self.saves.page_plays
                && self.launcher.active_games().is_empty()
                && !self.own_save_folders(id).is_empty()
            {
                self.saves.page_plays = plays;
                self.look_again(id);
            }
            self.watch_page(id);
            return;
        }
        let start = (g.launch.clone(), g.install_dir.clone(), g.launch_override.clone());
        let game = self.game_info_adopting(g);
        self.saves.page_emulators = emulators;
        self.saves.page_start = Some(start);
        self.saves.page_plays = self.history.of_game(id).len();
        self.saves.page_view = Some((id, None));
        self.saves.looks += 1;
        self.saves_send(Job::Look { game });
    }

    /// The game's page is open: say soon when its saves change. Not while a game runs, nor while the
    /// player is in another window (once back, it looks at once).
    fn watch_page(&mut self, id: GameId) {
        let Some((_, Some(view))) = &self.saves.page_view else { return };
        let Some(at) = self.saves.page_looked.filter(|_| !view.seen.is_empty()) else { return };
        if !self.launcher.active_games().is_empty() || !self.ctx().input(|i| i.focused) {
            return;
        }
        match PAGE_AGAIN.checked_sub(at.elapsed()).filter(|left| !left.is_zero()) {
            Some(left) => self.ctx().request_repaint_after(left),
            None => {
                let seen = view.seen.clone();
                self.saves.page_looked = None;
                self.saves_send(Job::Differs { id, seen });
            }
        }
    }

    /// What a game page's Saves section says first about this game (`page_view`, else what the
    /// backup folder's list knows while it looks).
    pub fn save_status(&self, id: GameId) -> Option<SaveStatus> {
        use SaveStatus::*;
        // (Another PC's game: its saves are there, until it is here.)
        let g = self.saves_game(id).filter(|g| g.source != Source::Paired)?;
        if !self.saves_used() {
            return Some(Off);
        }
        let status = self.status_of(id, g)?;
        // (Nothing is backed up then, so nothing is said of what is and isn't.)
        let of_backups = matches!(status, BackedUp { .. } | Last { .. } | Changed { .. } | NotYet);
        Some(if of_backups && !self.config.save_backups.enabled { Synced } else { status })
    }

    fn status_of(&self, id: GameId, g: &Game) -> Option<SaveStatus> {
        use crate::saves::emu::Unplaced;
        if no_rom(g) {
            return Some(SaveStatus::NoRom);
        }
        if !can_back_up(g) {
            return Some(SaveStatus::Streamed);
        }
        if crate::saves::online::left_out(g, &self.config.save_backups) {
            return Some(SaveStatus::Online);
        }
        if let Some(line) = self.backup_folder_away(Some(id)) {
            return Some(SaveStatus::FolderAway(line));
        }
        let dialog = self.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let Some(v) = self.page_saves(id).or(dialog) else {
            // While it looks: what the backup folder says.
            return Some(match latest_of(&self.backups_of(id)).filter(|b| !b.settings) {
                Some(b) => SaveStatus::Last { when: b.created, count: self.backups_of(id).len() },
                None => SaveStatus::Looking,
            });
        };
        if v.locked {
            return Some(SaveStatus::Locked);
        }
        let latest = latest_of(&v.backups);
        let own = !self.own_save_folders(id).is_empty();
        // (Whatever its other actions saved, or its backups hold: what Play uses isn't backed up.)
        match &v.unplaced {
            Some(Unplaced::NotLooked) => return Some(SaveStatus::Looking),
            Some(Unplaced::Card(_)) if !own => {
                return Some(self.on_card(g).map_or(SaveStatus::Looking, SaveStatus::OnCard));
            }
            // (So it is for every game that has saved nothing yet: only what else is known is said then.)
            Some(Unplaced::OtherNames(_) | Unplaced::Unlisted(_)) if latest.is_some_and(|b| !b.settings) => {}
            Some(Unplaced::OtherNames(_) | Unplaced::Unlisted(_)) if !own && never_played(g) => {
                return Some(SaveStatus::NotPlayed);
            }
            Some(why) if !own => return Some(SaveStatus::Unplaced(why.clone())),
            _ => {}
        }
        if v.left_out {
            return Some(SaveStatus::LeftOut { backups: latest.is_some() });
        }
        // (Where its store's cloud keeps its saves, that is said.)
        if v.only_settings && v.cloud.is_none() {
            // Its saves were here once: they are in the backups, no folder is missing.
            if let Some(b) = latest.filter(|b| v.gone && !b.settings) {
                return Some(SaveStatus::InBackups { when: b.created, settings: false });
            }
            let registry = v.registry == Some(crate::saves::find::InRegistry::All);
            return Some(SaveStatus::OnlySettings { registry });
        }
        if let Some(c) = v.cloud.filter(|_| v.only_settings && latest.is_some_and(|b| b.settings)) {
            return Some(SaveStatus::Cloud(c));
        }
        let found = !v.folders.is_empty() && !v.shipped;
        // (Saves found since a backup of its settings alone aren't backed up yet.)
        Some(match (found, latest.filter(|b| !found || !b.settings || v.only_settings)) {
            (true, Some(b)) if v.changed == Some(true) => {
                SaveStatus::Changed { when: b.created, count: v.backups.len() }
            }
            (true, Some(b)) if v.untold => SaveStatus::Last { when: b.created, count: v.backups.len() },
            (true, Some(b)) => SaveStatus::BackedUp { when: v.held.unwrap_or(b.created), count: v.backups.len() },
            (true, None) => match v.left_out(&self.config.save_backups.cloud_backed(), own) {
                Some(c) => SaveStatus::Cloud(c),
                None => SaveStatus::NotYet,
            },
            (false, Some(b)) => SaveStatus::InBackups { when: b.created, settings: b.settings },
            (false, None) if v.registry == Some(crate::saves::find::InRegistry::All) && !own => SaveStatus::Registry,
            (false, None) if v.shipped => SaveStatus::NoSaves { shipped: true },
            (false, None) if !v.known && !own && never_played(g) => SaveStatus::NotPlayed,
            (false, None) if !v.known && !own => SaveStatus::Unknown { shared: v.prefix_shared },
            (false, None) if g.source == Source::Minecraft && !own => SaveStatus::NoWorlds,
            (false, None) => SaveStatus::NoSaves { shipped: false },
        })
    }

    /// A game's page has the mark: of its backups, or with those off of its sync with another PC.
    pub fn marks_page(&self) -> bool {
        let c = &self.config.save_backups;
        self.saves_used() && c.show_mark && c.mark_page
    }

    /// The game's page reminds the player to back it up: its saves changed since its newest backup, or,
    /// when it is only backed up by hand, it has saves and no backup.
    pub fn needs_backup(&self, id: GameId) -> bool {
        let by_hand = |g: &Game| self.game_when(g) == crate::saves::rules::When::ByHand;
        self.config.save_backups.marks_page()
            && match self.save_status(id) {
                Some(SaveStatus::Changed { .. }) => true,
                Some(SaveStatus::NotYet) => self.saves_game(id).is_some_and(by_hand),
                _ => false,
            }
    }

    /// What to say about cloud saves before restoring these games: the one game's own note when it
    /// was looked at, else that a cloud may put its copy back (None: none of them has one).
    pub fn restore_cloud_note(&self, ids: &[GameId]) -> Option<String> {
        if let [id] = ids {
            let dialog = self.saves.view.as_ref().filter(|(v, _)| v == id).and_then(|(_, v)| v.as_ref());
            if let Some(v) = dialog.or(self.page_saves(*id)) {
                return v.cloud.or(v.cloud_partly).map(|c| crate::saves::cloud_note(c, v.cloud_heroic));
            }
        }
        let games = ids.iter().filter_map(|id| self.saves_game(*id));
        let maybe = games.map(|g| self.game_info(g)).any(|g| g.syncs != crate::saves::find::Syncs::Never);
        maybe.then(|| crate::saves::CLOUD_MAYBE.to_string())
    }

    /// What a game page's Saves section knows of this game (None: not looked at yet, or looking).
    pub fn page_saves(&self, id: GameId) -> Option<&View> {
        self.saves.page_view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref())
    }

    /// Something changed for this game (backed up, restored, a folder added): what is shown of it
    /// is looked at again, keeping what is there until the answer.
    fn look_again(&mut self, id: GameId) {
        let shown = |s: &Option<(GameId, Option<View>)>| s.as_ref().is_some_and(|(v, _)| *v == id);
        if !shown(&self.saves.view) && !shown(&self.saves.page_view) {
            return;
        }
        if let Some(g) = self.saves_game(id) {
            let game = self.game_info_adopting(g);
            self.saves.looks += 1;
            self.saves_send(Job::Look { game });
        }
    }

    /// The question before a restore is open: count the newer saves here that `backup` doesn't have
    /// (once for each question, see [`newer_note`](Self::newer_note)).
    pub fn count_newer(&mut self, id: GameId, backup: &Path) {
        if self.saves.newer.as_ref().is_some_and(|(i, b, _)| *i == id && b == backup) {
            return;
        }
        let Some(g) = self.saves_game(id) else { return };
        let game = self.game_info_adopting(g);
        self.saves.newer = Some((id, backup.to_path_buf(), None));
        self.compare_card(id, backup);
        self.saves_send(Job::Newer { game, backup: backup.to_path_buf() });
    }

    /// What the question says of where the saves go: the game has some in another folder too, or some of the
    /// backup's won't be put back.
    pub fn left_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let (_, _, found) = self.saves.newer.as_ref().filter(|(i, b, _)| *i == id && b == backup)?;
        let line =
            |(p, why): &(PathBuf, crate::saves::aim::Why)| why.before(&crate::saves::short_path(p, &self.paths.home));
        let found = found.as_ref()?;
        let two = two_line(&found.two, false, &self.paths.home);
        let lines: Vec<String> = two.into_iter().chain(found.left.iter().map(line)).collect();
        (!lines.is_empty()).then(|| lines.join(" "))
    }

    /// The question before a restore of the newest backups of several games is open: look which of
    /// them have folders to ask about (once for each question).
    pub fn look_for_offers(&mut self, ids: &[GameId]) {
        let of = |(g, list): &(&Game, Vec<_>)| latest_of(list).map(|b| (g.id, b.path.clone()));
        let asked: Vec<(GameId, PathBuf)> = self.lists(ids).iter().filter_map(of).collect();
        if self.saves.offers.as_ref().is_some_and(|o| o.asked == asked) {
            return;
        }
        let games = asked.iter().filter_map(|(id, _)| self.saves_game(*id));
        let owned = self.owned_keys();
        let games: Vec<GameInfo> = games.map(|g| self.game_info_in(&owned, g)).collect();
        let backups = asked.iter().map(|(_, b)| b.clone()).collect();
        let found = asked.is_empty().then(Vec::new);
        let look = found.is_none();
        self.saves.offers = Some(Offers { asked, found });
        if look {
            self.saves_send(Job::Offers { games, backups });
        }
    }

    /// Whether that is known (it changes what the question says).
    pub fn offers_found(&self) -> Option<bool> {
        self.saves.offers.as_ref().map(|o| o.found.is_some())
    }

    /// As if the answer had come: one folder `at` to ask about for each game.
    #[cfg(test)]
    pub(crate) fn pretend_offers(&mut self, at: &Path) {
        let o = self.saves.offers.as_mut().expect("asked");
        let offer = Offer { at: vec![at.to_path_buf()], added: true, files: false };
        o.found = Some(
            o.asked
                .iter()
                .map(|(id, b)| Offered {
                    id: *id,
                    backup: b.clone(),
                    offers: vec![offer.clone()],
                    two: vec![],
                    said: vec![],
                })
                .collect(),
        );
    }

    /// The question about several games was answered with no.
    pub fn forget_offers(&mut self) {
        self.saves.offers = None;
    }

    /// What the question says while that is looked up.
    pub const LOOKING: &str = "Looking at the game's save folders…";
    /// Restore was pressed just as the question got more to say.
    pub const SAYS_MORE: &str = "The question says more now: read it, then choose Restore again.";

    /// The question before a restore is open and what it has to name isn't known yet: Restore waits.
    pub fn restore_looks(&self) -> bool {
        self.saves.newer.as_ref().is_some_and(|(_, _, found)| found.is_none())
            || self.saves.offers.as_ref().is_some_and(|o| o.found.is_none())
            || self.card_compares()
    }

    /// What the question says of the backup's folders Lodestar doesn't know as the game's here.
    pub fn offers_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let (_, _, found) = self.saves.newer.as_ref().filter(|(i, b, _)| *i == id && b == backup)?;
        offers_line(&found.as_ref()?.offers, &self.paths.home)
    }

    /// The same for several games.
    fn offers_notes(&self) -> Option<String> {
        let found = self.saves.offers.as_ref()?.found.as_ref()?;
        let line = |Offered { id, offers, two, said, .. }: &Offered| {
            let name = self.saves_game(*id)?.display_name();
            let home = &self.paths.home;
            let both =
                offers_line(offers, home).into_iter().chain(two_line(two, false, home)).chain(said.iter().cloned());
            Some(both.map(|l| format!("{name}: {l}")).collect::<Vec<_>>())
        };
        let lines: Vec<String> = found.iter().filter_map(line).flatten().collect();
        (!lines.is_empty()).then(|| lines.join("\n\n"))
    }

    /// A restore put saves in folders the player agreed to: they are the game's from now on.
    fn keep_added(&mut self, id: GameId, added: Vec<PathBuf>) {
        let new: Vec<PathBuf> = added.into_iter().filter(|p| self.add_save_folder(id, p.clone())).collect();
        if let Some(backup) = self.saves.restoring_from.clone() {
            self.note_given(id, &backup, new);
        }
    }

    /// What the question says of an emulated game's saves, once looked up.
    pub fn emulated_note(&self, id: GameId, backup: &Path) -> Option<String> {
        if cards::is_card_id(id) {
            return self.card_note(id, backup);
        }
        let (_, _, found) = self.saves.newer.as_ref().filter(|(i, b, _)| *i == id && b == backup)?;
        let notes = &found.as_ref()?.emulated;
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    /// What the question says of saves that will stay beside the restored ones, once counted.
    pub fn newer_note(&self, id: GameId, backup: &Path) -> Option<String> {
        // (A memory card's question names the games: on one that is a folder, none of their files stay.)
        if cards::is_card_id(id) {
            return None;
        }
        let (_, _, found) = self.saves.newer.as_ref().filter(|(i, b, _)| *i == id && b == backup)?;
        match found.as_ref()?.count {
            0 => None,
            1 => Some(
                "1 save file here is newer than this backup and not in it. It stays, and the game may carry on from it."
                    .into(),
            ),
            n => Some(format!(
                "{n} save files here are newer than this backup and not in it. They stay, and the game may carry on \
                 from one of them."
            )),
        }
    }

    /// The dialog / menu closed.
    pub fn close_saves_view(&mut self) {
        self.saves.view = None;
        self.saves.restored = None;
    }

    /// The player chose `dir` for the backups: a folder in it when it is in use ([`store::folder_in`]; in the
    /// home folder, the usual one). It is made then, on the backup thread.
    ///
    /// [`store::folder_in`]: crate::saves::store::folder_in
    pub fn choose_backup_folder(&mut self, dir: &Path) {
        if self.moving_holds() || !self.keepable(dir) {
            return;
        }
        if crate::saves::default_folder(&self.paths).parent() == Some(dir) {
            self.use_backup_folder(None);
        } else {
            self.saves_send(Job::Folder { dir: dir.to_path_buf(), again: false });
        }
    }

    /// The backup folder isn't there now: the line that says so, with its path. `id`: also as this game's own
    /// look found.
    pub fn backup_folder_away(&self, id: Option<GameId>) -> Option<String> {
        let c = &self.config.save_backups;
        let shown = self.saves.page_view.iter().chain(&self.saves.view);
        let looked = shown.filter(|(v, _)| Some(*v) == id).any(|(_, v)| v.as_ref().is_some_and(|v| v.away));
        let away = self.saves_used() && (looked || self.saves.totals.as_ref().is_some_and(|t| t.away.is_some()));
        away.then(|| crate::saves::away::line(&c.folder(&self.paths), &self.paths.home))
    }

    /// The player deleted the backup folder, or starts afresh: it is made again, empty.
    pub fn start_backups_again(&mut self) {
        self.saves_send(Job::Folder { dir: self.config.save_backups.folder(&self.paths), again: true });
    }

    /// Ask for the folder the backups go to, with the system's own folder picker.
    pub fn pick_backup_folder(&mut self) {
        if self.moving_holds() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (ctx, start) = (self.ctx().clone(), self.config.save_backups.folder(&self.paths));
        let spawned = std::thread::Builder::new().name("file-picker".into()).spawn(move || {
            let start = start.ancestors().find(|d| d.is_dir()).unwrap_or(Path::new("/")).to_path_buf();
            let dlg = rfd::FileDialog::new().set_title("Choose where save backups go").set_directory(start);
            let _ = tx.send(dlg.pick_folder());
            ctx.request_repaint();
        });
        self.saves.picking = spawned.is_ok().then_some(rx);
    }

    /// The picker is open.
    pub fn picking_backup_folder(&self) -> bool {
        self.saves.picking.is_some()
    }

    fn poll_folder_picker(&mut self) {
        let picked = match self.saves.picking.as_ref().map(crossbeam_channel::Receiver::try_recv) {
            None | Some(Err(crossbeam_channel::TryRecvError::Empty)) => return,
            Some(picked) => picked.ok().flatten(),
        };
        self.saves.picking = None;
        if let Some(dir) = picked {
            self.choose_backup_folder(&dir);
        }
    }

    fn use_backup_folder(&mut self, to: Option<PathBuf>) {
        let usual = crate::saves::default_folder(&self.paths);
        let before = self.config.save_backups.folder(&self.paths);
        self.config.save_backups.folder = to.filter(|to| *to != usual);
        self.saves.timer.moved = true;
        self.save_config();
        self.saves_folder_changed();
        self.look_for_earlier(before);
    }

    /// While the backup folder isn't there: look now and then whether it is back.
    fn look_for_folder(&mut self) {
        if !self.saves_used() || self.saves.totals.as_ref().is_none_or(|t| t.away.is_none()) {
            return;
        }
        if !self.launcher.active_games().is_empty() || !self.ctx().input(|i| i.focused) {
            return;
        }
        let at = *self.saves.away_looked.get_or_insert_with(std::time::Instant::now);
        let left = PAGE_AGAIN.checked_sub(at.elapsed()).filter(|left| !left.is_zero());
        if left.is_none() && !self.saves.busy {
            self.saves.away_looked = None;
            self.count_saves();
        }
        self.ctx().request_repaint_after(left.unwrap_or(PAGE_AGAIN));
    }

    /// While an interrupted restore is unfinished: try now and then, as its drive may be back or the program
    /// it waits for closed. With backups off too, and while another window is in front (the file manager,
    /// where the drive is connected); not while a game runs.
    fn finish_restore(&mut self) {
        let Some(due) = self.saves.unfinished else { return };
        if !self.launcher.active_games().is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        let left = due.checked_duration_since(now).filter(|left| !left.is_zero());
        if left.is_none() && !self.saves.busy {
            let but = self.saves.unfinished_stuck.clone();
            if !crate::saves::restore::unfinished(&self.paths.data_dir.join("save-backups"), &but) {
                self.saves.unfinished = None;
                return;
            }
            self.saves.unfinished = Some(now + PAGE_AGAIN);
            self.saves_send(Job::Finish { but });
        }
        self.ctx().request_repaint_after(left.unwrap_or(PAGE_AGAIN));
    }

    /// What became of an interrupted restore: said once, however often it is tried.
    fn restore_recovered(&mut self, r: &crate::saves::restore::Recovered) {
        if r.stuck() {
            self.saves.unfinished_stuck.insert(r.journal.clone());
        } else {
            self.saves.unfinished_stuck.remove(&r.journal);
        }
        if r.settled {
            self.saves.unfinished_told.retain(|(j, _)| *j != r.journal);
        } else {
            if !r.stuck() {
                self.saves.unfinished = Some(std::time::Instant::now() + PAGE_AGAIN);
            }
            if !self.saves.unfinished_told.insert((r.journal.clone(), r.message())) {
                return;
            }
        }
        // (Which folder isn't logged. Of a finished one, only leftovers wait there.)
        match &r.held {
            Some(why) => log::info!("an interrupted restore waits: {why}"),
            None if r.away.is_some() && r.was_done => log::info!("a restore's leftovers wait for its save folder"),
            None if r.settled && r.was_done && r.unknown.is_empty() => log::info!("{}", r.message()),
            None => self.notify_long(r.message()),
        }
    }

    /// The backup folder was changed (Settings): nothing known of the one before is shown.
    pub fn saves_folder_changed(&mut self) {
        self.saves.page_view = None;
        self.saves.contents.clear();
        self.count_saves();
    }

    /// Ask what the backups use (Settings).
    pub fn count_saves(&mut self) {
        self.saves_send(Job::Totals { own: self.config.save_backups.own.clone() });
    }

    /// Count the games each cloud source keeps the saves of (Settings → Save backups).
    pub fn count_cloud_games(&mut self) {
        let games: Vec<GameInfo> =
            self.library.games.iter().filter(|g| can_back_up(g)).map(|g| self.game_info(g)).collect();
        self.saves_send(Job::CloudCounts { games });
    }

    /// "Check now": the save-location list, asked at once (still a conditional request).
    pub fn check_save_list(&mut self) {
        self.saves_send(Job::CheckList { force: true });
    }

    /// The save-location list's last check (read from the cache once).
    pub fn save_list_meta(&mut self) -> Meta {
        self.saves.list.get_or_insert_with(|| crate::saves::manifest::read_meta(&self.paths.cache_dir)).clone()
    }

    /// Save backups switched on or off (Settings).
    pub fn saves_switched(&mut self) {
        self.save_config();
        // What was found before may have changed while they were off.
        self.saves.page_view = None;
        self.saves.used = self.saves_used();
        if self.saves.used {
            self.saves_begin();
        }
    }

    /// Lodestar looks after saves: save backups are on, or they go to another PC, which finds them the same way and
    /// keeps a copy of what it replaces in the backup folder.
    pub fn saves_used(&self) -> bool {
        self.config.save_backups.enabled || self.syncs_saves()
    }

    /// Whether that began or ended with a PC the player chose saves for, or one that is gone.
    pub(crate) fn saves_used_changed(&mut self) {
        let used = self.saves_used();
        if !self.saves.started || std::mem::replace(&mut self.saves.used, used) == used {
            return;
        }
        self.saves.page_view = None;
        if used {
            self.saves_begin();
        }
    }

    fn saves_begin(&mut self) {
        self.saves_send(Job::Recover);
        self.saves_send(Job::CheckList { force: false });
        self.count_saves();
        self.count_cloud_games();
        self.moving_start();
    }

    /// There are backups, whatever is switched on now: Settings shows them.
    pub fn has_backups(&self) -> bool {
        self.saves.totals.as_ref().is_some_and(|t| t.backups > 0)
    }

    /// Open the backup folder in the file manager (made first when missing).
    pub fn open_saves_folder(&mut self, id: Option<GameId>) {
        if let Some(p) = self.saves.totals.as_ref().and_then(|t| t.away.as_ref()) {
            self.notify_error_unlogged(crate::saves::away::line(p, &self.paths.home));
            return;
        }
        let c = &self.config.save_backups;
        let dir = c.folder(&self.paths);
        // (A chosen one is made when it is chosen, not here: its drive may be away.)
        if c.folder.is_none()
            && let Err(e) = std::fs::create_dir_all(&dir)
        {
            self.notify_error(format!("Couldn't open the backup folder: {e}"));
            return;
        }
        let of_game = id.and_then(|id| self.backups_of(id).first()?.path.parent().map(Path::to_path_buf));
        self.open_path(&of_game.unwrap_or(dir));
    }

    /// Each frame: keep the worker's list of running games current, and take its answers.
    pub(crate) fn poll_saves(&mut self) {
        if !self.saves.started {
            self.saves_start();
        }
        self.poll_cards();
        self.saves_timer();
        self.learn_timer();
        self.poll_folder_picker();
        self.poll_choosing();
        self.poll_removing();
        self.poll_moving();
        self.look_for_folder();
        self.finish_restore();
        // (What took so long is over.)
        if self.saves.went_ahead.is_some() && self.saves_going_back().is_none() {
            self.saves.went_ahead = None;
        }
        let Some(w) = &self.saves.worker else { return };
        {
            let active = self.launcher.active_games();
            let mut r = w.running.lock();
            if r.len() != active.len() || active.iter().any(|a| !r.contains(a)) {
                r.clear();
                r.extend(active.iter().copied());
            }
        }
        let done: Vec<Done> = w.rx.try_iter().collect();
        for d in done {
            self.saves_done(d);
        }
        self.numbers_noted();
        self.judge_folders();
    }

    fn saves_done(&mut self, d: Done) {
        match d {
            // An earlier job's "idle" can arrive after a new one was sent.
            Done::Idle(done) if done < self.saves.sent => {}
            Done::Idle(_) => {
                self.saves.busy = false;
                self.saves.progress = None;
            }
            Done::Progress { done, total, name } => self.saves.progress = Some((done, total, name)),
            Done::Looked { id, view, asked } => {
                self.saves.looks = self.saves.looks.saturating_sub(usize::from(asked));
                self.saves.locked_at = view.locked.then(std::time::Instant::now);
                let away = view.away;
                self.game_judged(id, view.judged.clone());
                if self.saves.page_view.as_ref().is_some_and(|(v, _)| *v == id) {
                    self.saves.page_looked = Some(std::time::Instant::now());
                    self.saves.page_view = Some((id, Some(view.clone())));
                }
                if self.saves.view.as_ref().is_some_and(|(v, _)| *v == id) {
                    self.saves.view = Some((id, Some(view)));
                }
                if self.saves.totals.as_ref().is_some_and(|t| t.away.is_some() != away) {
                    self.count_saves();
                }
            }
            // (The player said yes to moving the earlier ones meanwhile. The same folder may be made again.)
            Done::Folder(Ok((_, to))) if to != self.config.save_backups.folder(&self.paths) && self.moving_holds() => {}
            Done::Folder(Ok((dir, to))) => {
                if to != dir {
                    let shown = crate::saves::short_path(&to, &self.paths.home);
                    self.notify_long(format!(
                        "That folder has other things in it, so backups go to a folder in it: {shown}"
                    ));
                }
                self.use_backup_folder(Some(to));
            }
            Done::Folder(Err(e)) => self.notify_error(format!("The backup folder couldn't be made: {e}")),
            Done::Removed { backup, result } => self.backup_removed(&backup, result),
            Done::Earlier { way, found } => self.earlier_found(way, found),
            Done::Moving(done, of) => self.saves.moving.set_done(done, of),
            Done::Moved(m, end) => self.moving_done(m, end),
            Done::Totals(t) => {
                let was_away = self.saves.totals.as_ref().is_some_and(|t| t.away.is_some());
                let back = t.away.is_none() && was_away;
                if t.away.is_none() {
                    self.saves.away_told = false;
                }
                if back {
                    self.saves.numbers_checked.clear();
                    self.saves.timer.at = Some(std::time::Instant::now());
                }
                // A game looked at before the backup folder was listed: backups from when it had
                // another id may be its too.
                let shown = [&self.saves.page_view, &self.saves.view].map(|v| v.as_ref().map(|(id, _)| *id));
                let before = shown.map(|id| self.adopted_keys(id));
                self.saves.totals = Some(t);
                self.name_backups();
                let after = shown.map(|id| self.adopted_keys(id));
                if let Some(id) = shown[0].filter(|_| back || before[0] != after[0]) {
                    self.look_again(id);
                }
                if let Some(id) = shown[1].filter(|_| (back || before[1] != after[1]) && shown[0] != shown[1]) {
                    self.look_again(id);
                }
            }
            Done::Newer { id, backup, found } => {
                if let Some((i, b, n)) = &mut self.saves.newer
                    && (*i, &*b) == (id, &backup)
                {
                    *n = Some(found);
                }
            }
            Done::Offers { asked, found } => {
                if let Some(o) = self.saves.offers.as_mut().filter(|o| o.asked == asked) {
                    o.found = Some(found);
                }
            }
            Done::Number { id, found } => self.number_settled(id, found),
            Done::ItchLooked { id, found } => self.itch_looked(id, found),
            Done::ItchCopied { id, result } => self.itch_copied(id, result),
            Done::Changes(keys) => self.saves_changed(keys),
            Done::NotLearned(play) => self.learn_again(play),
            Done::Differs { id, yes, away } => {
                self.saves.page_looked = Some(std::time::Instant::now());
                if yes || self.page_saves(id).is_some_and(|v| v.away != away) {
                    self.look_again(id);
                }
            }
            Done::Judged { found, all } => self.folders_judged(found, all),
            Done::CloudCounts(c) => self.saves.cloud_counts = Some(c),
            Done::Survey { found, of: None } => self.saves.left_out = Some(found),
            Done::Survey { found, of: Some(of) } => {
                // (What the last "Back up all" left out is counted beside this list.)
                let last = self.saves.last_all.as_mut().map(|l| &mut l.left);
                for left in self.saves.left_out.as_mut().into_iter().chain(last) {
                    left.retain(|(id, ..)| !of.contains(id) || found.iter().any(|(f, ..)| f == id));
                    for f in &found {
                        if let Some(l) = left.iter_mut().find(|(id, ..)| *id == f.0) {
                            *l = f.clone();
                        }
                    }
                }
            }
            Done::Contents { backup, holds } => {
                self.saves.contents.insert(backup, holds);
            }
            Done::ListChecked { checked, meta } => self.save_list_checked(&checked, meta),
            Done::Recovered(r) => self.restore_recovered(&r),
            // (The worker's own.)
            Done::Finishing(_) => {}
            Done::Restored { id, name, result, added, start_first, tidy }
                if self.saves.batch.as_ref().and_then(Batch::running) == Some(id) =>
            {
                self.saves.restoring = None;
                self.restored_over(id, &result);
                self.keep_added(id, added);
                let settings = self.saves.restoring_from.take().is_some_and(|p| self.settings_backup(&p));
                let wrong = result.is_err();
                let went = match result {
                    Ok(r) if r.same => {
                        let left = left_folders_note(&r, &self.paths.home);
                        let two = two_line(&r.two, true, &self.paths.home);
                        let more: Vec<String> = r.unsure.into_iter().chain(two).collect();
                        Went::Same { notes: left.unwrap_or_default(), two: more.join(" "), settings }
                    }
                    // (For one game, its question said the rest.)
                    Ok(r) => {
                        let mut notes = vec![restore_notes(&r, &self.paths.home)];
                        notes.retain(|n| !n.is_empty());
                        let mut told = vec![notes_told(&r, &self.paths.home)];
                        told.retain(|n| !n.is_empty());
                        for all in [&mut notes, &mut told] {
                            all.extend(r.unsure.iter().chain(&r.emulated).cloned());
                        }
                        Went::Restored { notes: notes.join(" "), told: told.join(" "), settings }
                    }
                    Err(why) => {
                        log::info!("save backups: {name}: the restore didn't go ahead");
                        if start_first { Went::StartFirst(why) } else { Went::Not(why) }
                    }
                };
                // The game's own result follows (its page and menus show the last one).
                let line = match &went {
                    Went::Not(why) | Went::StartFirst(why) => Err(why.clone()),
                    w => Ok(w.line(&name)),
                };
                self.saves.restored = Some((id, line));
                if let Some(b) = self.saves.batch.as_mut() {
                    let (id, name, _) = b.queue.remove(0);
                    b.done.push((id, name, went));
                }
                if wrong {
                    self.no_start_without();
                }
                self.saves_tidied(tidy, false);
                self.count_saves();
                self.restore_next();
            }
            Done::Restored { id, name, result, added, tidy, .. } => {
                self.saves.restoring = None;
                self.restored_over(id, &result);
                self.given_if(result.is_ok());
                self.keep_added(id, added);
                let settings = self.saves.restoring_from.take().is_some_and(|p| self.settings_backup(&p));
                let one = result.as_ref().ok().and_then(|r| self.one_game_line(id, &name, r));
                let line = match &result {
                    Ok(_) if one.is_some() => Ok(one.unwrap_or_default()),
                    Ok(r) if r.same => {
                        let left = left_folders_note(r, &self.paths.home);
                        let every = if left.is_some() { "every other" } else { "every" };
                        let mut t = format!("Nothing to restore: {name} already has {every} save in this backup.");
                        if settings {
                            t = format!("Nothing to restore. {}", crate::saves::SETTINGS_BACKUP);
                        }
                        let two = two_line(&r.two, true, &self.paths.home);
                        let unsure = r.unsure.iter().cloned();
                        for note in
                            unsure.chain(two).chain(left).chain(left_alone_note(r)).chain(self.saves.fuller.take())
                        {
                            t.push(' ');
                            t.push_str(&note);
                        }
                        Ok(t)
                    }
                    Ok(r) => {
                        let mut t = restored_line(&name, settings);
                        r.unsure.iter().for_each(|u| t.push_str(&format!(" {u}")));
                        if r.undo.is_some() {
                            let added = if r.whole { "" } else { " (files this restore added stay)" };
                            t.push_str(&format!(
                                " The saves you had are kept as a \"Before a restore\" backup: restore it to put them \
                                 back{added}."
                            ));
                        }
                        let notes = restore_notes(r, &self.paths.home);
                        if !notes.is_empty() {
                            t.push(' ');
                            t.push_str(&notes);
                        }
                        Ok(t)
                    }
                    Err(why) => Err(why.clone()),
                };
                match &line {
                    Ok(t) => self.notify_long(t.clone()),
                    Err(t) => {
                        // Not the reason: it may name a save file in a folder from the settings.
                        log::info!("save backups: {name}: the restore didn't go ahead");
                        self.notify_error_unlogged(t.clone());
                        self.no_start_without();
                    }
                }
                self.saves.restored = Some((id, line));
                self.survey_again(&[id]);
                self.saves_tidied(tidy, false);
                self.count_saves();
            }
            Done::BackedUp { kind: Kind::Timed, results, tidy, away, .. } => {
                self.timed_done(&results, away.is_some());
                // (Known to be away, it is looked for more often: `look_for_folder`.)
                let went = away.is_some() && self.saves.totals.as_ref().is_some_and(|t| t.away.is_none());
                let changed = went
                    || !(tidy.removed.is_empty() && tidy.thinned.is_empty())
                    || results.iter().any(|r| matches!(r.2, Outcome::Made(_) | Outcome::Settings(_)));
                self.saves_tidied(tidy, true);
                if changed {
                    self.count_saves();
                }
            }
            Done::BackedUp { kind, results, open, unread, tidy, away } => {
                if let Some(crate::saves::worker::Away { folder, games, later }) = away {
                    if kind == Kind::AfterPlay {
                        self.missed(games.iter().map(|(id, _)| *id));
                    }
                    // (After games: once, until it is back.)
                    if kind == Kind::Manual || !std::mem::replace(&mut self.saves.away_told, true) {
                        let why = crate::saves::short_path(&folder, &self.paths.home);
                        let what = match (games.as_slice(), results.is_empty()) {
                            ([(_, one)], _) => format!("{one} wasn't backed up"),
                            (_, true) => "No saves were backed up".to_string(),
                            (more, false) => format!("{} games weren't backed up", more.len()),
                        };
                        let then = if later { " It will be once the folder is back." } else { "" };
                        self.notify_error_unlogged(format!("{what}: the backup folder isn't there ({why}).{then}"));
                    }
                    self.count_saves();
                    if results.is_empty() {
                        return;
                    }
                }
                let one = results.len() == 1;
                let mut made = 0;
                let mut bytes = 0;
                let mut failed = vec![];
                for (id, name, r) in &results {
                    match r {
                        Outcome::Made(b) => {
                            made += 1;
                            bytes += b;
                            if one {
                                self.notify(format!("Saves backed up: {name} ({})", crate::saves::size_label(*b)));
                            }
                        }
                        Outcome::Settings(b) => {
                            made += 1;
                            bytes += b;
                            if one {
                                let size = crate::saves::size_label(*b);
                                self.notify(format!("{name}: only its settings backed up ({size}), no saves found."));
                            }
                        }
                        Outcome::Same if one && kind == Kind::Manual => {
                            let settings = only_settings(&self.backups_of(*id));
                            let but = if settings { " It has only its settings, no saves were found." } else { "" };
                            self.notify(format!("{name}: no changes since the last backup.{but}"))
                        }
                        Outcome::Cloud(c, _) if one && kind == Kind::Manual => self.notify(format!(
                            "{name}: left out, {} keeps its saves. Back it up from its Saves menu to keep a copy \
                             here too.",
                            crate::saves::cloud_name(c)
                        )),
                        Outcome::NoSaves { why: crate::saves::report::Why::Shipped, .. }
                            if one && kind == Kind::Manual =>
                        {
                            self.notify(format!(
                                "{name}: nothing to back up yet, only the files the game came with. If you have saved in it, \
                                 add its save folder (Saves, on its page in desktop mode)."
                            ))
                        }
                        Outcome::NoSaves { why: crate::saves::report::Why::Registry, .. }
                            if one && kind == Kind::Manual =>
                        {
                            self.notify(format!("{name}: {}", crate::saves::REGISTRY_GAME))
                        }
                        Outcome::NoSaves { why: crate::saves::report::Why::Unplaced(u), .. }
                            if one && kind == Kind::Manual =>
                        {
                            self.notify(format!("{name}: nothing backed up. {}", u.line()))
                        }
                        Outcome::NoSaves { .. }
                            if one && kind == Kind::Manual && !self.left_out_save_folders(*id).is_empty() =>
                        {
                            self.notify(format!(
                                "{name}: nothing backed up. No saves were found outside the folders you left out."
                            ))
                        }
                        Outcome::NoSaves { known, .. } if one && kind == Kind::Manual => self.notify(if *known {
                            format!("No saves of {name} were found on this computer.")
                        } else if self.library.get(*id).is_some_and(never_played) {
                            format!(
                                "Lodestar hasn't seen {name} played yet. If you already have saves, add its save folder \
                                 in desktop mode: right-click it → Saves"
                            )
                        } else {
                            format!(
                                "Lodestar doesn't know where {name} keeps its saves. Add its save folder in desktop \
                                 mode: right-click it → Saves"
                            )
                        }),
                        Outcome::Failed(why) => failed.push(format!("{name}: {why}")),
                        _ => {}
                    }
                    // (With its emulator open, a newer save may follow.)
                    if matches!(r, Outcome::Made(_) | Outcome::Settings(_) | Outcome::Same) && !open.contains(id) {
                        self.plays_backed_up(*id);
                    }
                    if !matches!(r, Outcome::Failed(_) | Outcome::Changing(_)) && !open.contains(id) {
                        self.not_missed(*id);
                    }
                    self.look_again(*id);
                }
                // Backups were removed: the page's may be among them, or hold what is here now.
                if !(tidy.removed.is_empty() && tidy.thinned.is_empty()) {
                    let shown = [&self.saves.page_view, &self.saves.view].map(|v| v.as_ref().map(|(id, _)| *id));
                    let other = |id: &GameId| !results.iter().any(|(r, ..)| r == id);
                    if let Some(id) = shown.into_iter().flatten().find(other) {
                        self.look_again(id);
                    }
                }
                let of = |id: &GameId| unread.iter().find(|(i, _)| i == id).map(|(_, v)| v.as_slice()).unwrap_or(&[]);
                let without: Vec<(GameId, String, String)> = (results.iter())
                    .filter(|(_, _, r)| !matches!(r, Outcome::Failed(_) | Outcome::Changing(_)))
                    .filter_map(|(id, n, _)| Some((*id, n.clone(), unread_note(of(id), &self.paths.home)?)))
                    .collect();
                let one_unread = without.first().filter(|_| one).map(|(_, n, note)| format!("{n}: {note}"));
                if !one {
                    let outcomes: Vec<&Outcome> = results.iter().map(|(_, _, r)| r).collect();
                    let mut last = last_all(&results, |id| only_settings(&self.backups_of(id)));
                    last.unread = without;
                    let mut text = summary(&outcomes, made, bytes, failed.len(), &last);
                    self.saves.left_out = Some(last.left.clone());
                    self.saves.last_all = Some(last);
                    if self.mode == crate::app::Mode::Controller {
                        text.push_str(" Menu → Library → Save backups shows them.");
                        self.notify_long(text);
                    } else {
                        self.push_toast_with(
                            text,
                            Some(crate::app::ToastAction::SaveBackups),
                            std::time::Duration::from_secs(12),
                        );
                    }
                }
                if let Some(note) = one_unread {
                    self.notify_long(note);
                }
                let card = open.iter().all(|id| cards::is_card_id(*id));
                let note = open_note(&open, one.then(|| results[0].1.as_str()), card);
                if let Some(note) = note {
                    self.notify_long(note);
                }
                for f in failed.iter().take(3) {
                    // The worker logged each without the file it names.
                    self.notify_error_unlogged(format!("Save backup failed: {f}"));
                }
                self.saves_tidied(tidy, false);
                self.count_saves();
            }
        }
    }

    /// The save-location list was checked: a new one may leave other games out as cloud-saved, so
    /// the games each cloud source keeps are counted again (once counted, for Settings).
    fn save_list_checked(&mut self, checked: &Checked, meta: Meta) {
        if let Checked::Failed(why) = checked {
            log::info!("save-location list not checked: {why}");
        }
        self.saves.list = Some(meta);
        self.saves.known.due |= matches!(checked, Checked::Updated(_));
        if matches!(checked, Checked::Updated(_)) && self.saves.cloud_counts.is_some() {
            self.count_cloud_games();
        }
    }

    /// The limits removed something, or a game is over them: said (`quiet`: only in Settings).
    pub(crate) fn saves_tidied(&mut self, mut tidy: crate::saves::store::Tidy, quiet: bool) {
        // A game over its limit with what is always kept is so after every play: said once.
        let told = &mut self.saves.told_over_game;
        tidy.over_game.retain(|(name, _)| !told.contains(name));
        if !quiet {
            told.extend(tidy.over_game.iter().map(|(name, _)| name.clone()));
        }
        // Still over the total after removing all it may, as after every backup from then on: said
        // once a session (the backups left are those always kept: `store::enforce`).
        if tidy.over_total.is_some() {
            if self.saves.told_over {
                tidy.over_total = None;
            }
            self.saves.told_over |= !quiet;
        }
        if let Some(s) = tidy.summary() {
            if !quiet {
                self.notify_long(s.clone());
            }
            let day = crate::saves::store::day_label(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0),
            );
            self.saves.notice = Some(format!("{s} ({day})"));
        }
    }
}

/// A backup of many games, game by game.
fn last_all(results: &[(GameId, String, Outcome)], only_settings: impl Fn(GameId) -> bool) -> LastAll {
    let mut l = LastAll {
        when: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
        ..Default::default()
    };
    for (id, name, r) in results {
        let (id, name) = (*id, name.clone());
        match r {
            Outcome::Made(b) => l.made.push((id, name, *b)),
            Outcome::Settings(b) => l.made.push((id, format!("{name} (only its settings)"), *b)),
            Outcome::Same if only_settings(id) => l.same.push((id, format!("{name} (only its settings)"))),
            Outcome::Same => l.same.push((id, name)),
            Outcome::Cloud(..) | Outcome::Online | Outcome::NoSaves { .. } => l.left.push((id, name, r.clone())),
            Outcome::Failed(why) | Outcome::Changing(why) => l.failed.push((id, name, why.clone())),
        }
    }
    l
}

/// "Elden Ring, Hades and 3 more": the first few names.
pub(crate) fn names(v: &[&str]) -> String {
    const SHOWN: usize = 3;
    match v.len() {
        0 => String::new(),
        n if n <= SHOWN => match v.split_last() {
            Some((last, [])) => last.to_string(),
            Some((last, first)) => format!("{} and {last}", first.join(", ")),
            None => String::new(),
        },
        n => format!("{} and {} more", v[..SHOWN].join(", "), n - SHOWN),
    }
}

/// The games the question before "Restore latest for these" names: the first ones and how many more
/// (they are ticked in the list it is over, which says so when a search hides some).
pub(crate) fn ticked_names(v: &[String]) -> String {
    const SHOWN: usize = 12;
    let shown = v[..v.len().min(SHOWN)].join(", ");
    if v.len() > SHOWN { format!("{shown} and {} more", v.len() - SHOWN) } else { shown }
}

/// "Restore latest for these" in one short line: how many games were restored, already had those saves
/// or weren't restored. The Save backups page has the rest ([`Batch::start_first`], [`Went::line`]).
fn batch_summary(done: &[(GameId, String, Went)]) -> String {
    let mut parts: Vec<String> = vec![];
    // One game by its name, else how many.
    let mut say = |is: &dyn Fn(&Went) -> bool, line: &dyn Fn(&str, bool) -> String| {
        let of: Vec<&str> = done.iter().filter(|(_, _, w)| is(w)).map(|(_, n, _)| n.as_str()).collect();
        match of.as_slice() {
            [] => {}
            [one] => parts.push(line(one, true)),
            more => parts.push(line(&format!("{} games", more.len()), false)),
        }
    };
    say(&|w| matches!(w, Went::Restored { settings: false, .. }), &|who, _| format!("Saves restored for {who}."));
    say(&|w| matches!(w, Went::Restored { settings: true, .. }), &|who, _| {
        format!("Only settings restored for {who}, no saves.")
    });
    say(&|w| matches!(w, Went::Same { .. }), &|who, one| {
        format!("{who} already {} everything in the latest backup.", if one { "has" } else { "have" })
    });
    say(&|w| matches!(w, Went::StartFirst(_)), &|who, one| {
        format!("{who} {} to be started once first.", if one { "needs" } else { "need" })
    });
    say(&|w| matches!(w, Went::Not(_)), &|who, _| format!("Not restored: {who}."));
    if parts.is_empty() { "Nothing to restore.".to_string() } else { parts.join(" ") }
}

/// What a backup of many games did, in plain words: what was backed up (the first few games by
/// name), then each kind of game left out and why.
fn summary(results: &[&Outcome], made: usize, bytes: u64, failed: usize, last: &LastAll) -> String {
    use crate::saves::report::Why;
    let games = |n: usize| if n == 1 { "1 game".to_string() } else { format!("{n} games") };
    let count = |f: &dyn Fn(&Outcome) -> bool| results.iter().filter(|r| f(r)).count();
    let same = count(&|r| *r == Outcome::Same);
    let cloud = count(&|r| matches!(r, Outcome::Cloud(..)));
    // By source, in Settings' order: "Steam 30, EA app 3".
    let sources: Vec<String> = crate::saves::CloudSource::ALL
        .into_iter()
        .filter_map(|s| {
            let n = count(&|r| matches!(r, Outcome::Cloud(_, c) if *c == s));
            (n > 0).then(|| format!("{} {n}", s.name()))
        })
        .collect();
    let online = count(&|r| *r == Outcome::Online);
    let unknown = count(&|r| matches!(r, Outcome::NoSaves { why: Why::NoEntry, .. }));
    let shared = count(&|r| matches!(r, Outcome::NoSaves { why: Why::SharedPrefix, .. }));
    let registry = count(&|r| matches!(r, Outcome::NoSaves { why: Why::Registry, .. }));
    let on_card = count(&|r| matches!(r, Outcome::NoSaves { why, .. } if cards::is_on_card(why)));
    let emulated = count(&|r| matches!(r, Outcome::NoSaves { why: Why::Unplaced(_), .. })) - on_card;
    let none = count(&|r| matches!(r, Outcome::NoSaves { .. })) - unknown - shared - registry - emulated - on_card;
    let mut t = if made > 0 {
        let made_names: Vec<&str> = last.made.iter().map(|(_, n, _)| n.as_str()).collect();
        format!(
            "Save backups: saves of {} backed up ({}): {}.",
            // (Counted by name only where the list is known.)
            if last.made.len() == made { cards::count_of(last.made.iter().map(|(id, ..)| *id)) } else { games(made) },
            crate::saves::size_label(bytes),
            names(&made_names)
        )
    } else {
        "Save backups: nothing new to back up.".to_string()
    };
    if same > 0 {
        let same =
            if last.same.len() == same { cards::count_of(last.same.iter().map(|(id, _)| *id)) } else { games(same) };
        t.push_str(&format!(" {same} had no changes since the last backup."));
    }
    if failed > 0 {
        let failed = if last.failed.len() == failed {
            cards::count_of(last.failed.iter().map(|(id, ..)| *id))
        } else {
            games(failed)
        };
        t.push_str(&format!(" {failed} couldn't be backed up."));
    }
    if !last.unread.is_empty() {
        let who: Vec<&str> = last.unread.iter().map(|(_, n, _)| n.as_str()).collect();
        t.push_str(&format!(" Not complete, as Lodestar can't back up a folder of its saves: {}.", names(&who)));
    }
    let mut out = vec![];
    if cloud > 0 {
        out.push(format!(
            "{cloud} kept in their store's cloud ({}; Settings → Save backups → Advanced can include them)",
            sources.join(", ")
        ));
    }
    if online > 0 {
        let they = if online == 1 { "online game, whose progress is" } else { "online games, whose progress is" };
        out.push(format!("{online} {they} on servers"));
    }
    if none > 0 {
        out.push(format!("{none} with no saves on this computer"));
    }
    if unknown > 0 {
        out.push(format!(
            "{unknown} that Lodestar doesn't know where their saves are (add the folder under Saves on a game's page)"
        ));
    }
    if shared > 0 {
        out.push(format!(
            "{shared} in a Wine prefix that may hold other games, whose saves Lodestar doesn't know (add the folder \
             under Saves on a game's page)"
        ));
    }
    if registry > 0 {
        out.push(format!("{registry} that keep their progress in the Windows registry, not in files"));
    }
    if on_card > 0 {
        out.push(format!("{on_card} with their saves on memory cards, which are backed up on their own"));
    }
    if emulated > 0 {
        out.push(format!("{emulated} emulated whose saves Lodestar can't find yet"));
    }
    if !out.is_empty() {
        t.push_str(&format!(" Left out: {}.", out.join("; ")));
    }
    t
}

#[cfg(test)]
mod added_tests;
#[cfg(test)]
mod cards_tests;
#[cfg(test)]
mod doubt_tests;
#[cfg(test)]
mod given_tests;
#[cfg(test)]
mod online_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod store_app_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScannedGame;
    use std::time::{Duration, Instant};

    pub(super) fn game(st: &mut AppState) -> GameId {
        let g = ScannedGame::new(Source::Desktop, "madeup.desktop", "Made-up Quest");
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[g], &[Source::Desktop]).unwrap();
        st.reload_library();
        st.library.games.iter().find(|g| g.name == "Made-up Quest").unwrap().id
    }

    pub(super) fn settle(st: &mut AppState) {
        // (Longer than a job waits for another Lodestar's.)
        let until = Instant::now() + Duration::from_secs(150);
        while Instant::now() < until {
            st.poll_saves();
            if !st.saves.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the save-backups thread didn't finish; it waits in {:?}", save_threads());
    }

    /// Where this process's save-backups threads are in the kernel: state, function and system call.
    fn save_threads() -> Vec<String> {
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
        let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten().map(|t| t.path());
        let ours = tasks.filter(|t| read(t.join("comm")).starts_with("save-backups"));
        let state = |t: &Path| {
            let stat = read(t.join("stat"));
            stat.rsplit(") ").next().and_then(|s| s.chars().next()).unwrap_or('?')
        };
        ours.map(|t| format!("{} {} {}", state(&t), read(t.join("wchan")), read(t.join("syscall")))).collect()
    }

    #[test]
    fn back_up_all_says_what_it_left_out_and_why() {
        use crate::saves::report::Why;
        let r = [
            Outcome::Made(1024),
            Outcome::Same,
            Outcome::Cloud("steam", crate::saves::CloudSource::Steam),
            Outcome::Cloud("gog", crate::saves::CloudSource::Heroic),
            Outcome::Cloud("steam", crate::saves::CloudSource::Steam),
            Outcome::NoSaves { known: true, why: Why::NothingThere },
            Outcome::NoSaves { known: true, why: Why::NoPrefix },
            Outcome::NoSaves { known: false, why: Why::NoEntry },
            Outcome::NoSaves { known: false, why: Why::SharedPrefix },
            Outcome::NoSaves { known: false, why: Why::Registry },
            Outcome::NoSaves { known: false, why: Why::Unplaced(crate::saves::emu::Unplaced::NoEmulator) },
            Outcome::Failed("disk".into()),
        ];
        let all: Vec<&Outcome> = r.iter().collect();
        let results: Vec<(GameId, String, Outcome)> =
            r.iter().enumerate().map(|(i, o)| (i as GameId, format!("Game {i}"), o.clone())).collect();
        let last = last_all(&results, |_| false);
        assert_eq!(last.made, [(0, "Game 0".to_string(), 1024)]);
        assert_eq!(last.same, [(1, "Game 1".to_string())]);
        assert_eq!(last.left.len(), 9);
        assert_eq!(last.failed, [(11, "Game 11".to_string(), "disk".to_string())]);
        assert_eq!(
            summary(&all, 1, 1024, 1, &last),
            "Save backups: saves of 1 game backed up (1 KB): Game 0. 1 game had no changes since the last backup. 1 game \
             couldn't be backed up. Left out: 3 kept in their store's cloud (Steam 2, Heroic 1; Settings → Save \
             backups → Advanced can include them); 2 with no saves on this computer; 1 that Lodestar doesn't know \
             where their saves are (add the folder under Saves on a game's page); 1 in a Wine prefix that may hold \
             other games, whose saves Lodestar doesn't know (add the folder under Saves on a game's page); 1 that keep \
             their progress in the Windows registry, not in files; 1 emulated whose saves Lodestar can't find yet."
        );
        let same = [Outcome::Same, Outcome::Same];
        let all: Vec<&Outcome> = same.iter().collect();
        assert_eq!(
            summary(&all, 0, 0, 0, &LastAll::default()),
            "Save backups: nothing new to back up. 2 games had no changes since the last backup."
        );
    }

    /// "Restore saves" puts back the newest real backup, not the copy an earlier restore kept
    /// (that would undo it), nor one made by a newer Lodestar.
    #[test]
    fn the_latest_backup_is_never_a_restores_own_copy() {
        let b = |path: &str, kind, newer| crate::saves::store::Backup {
            path: path.into(),
            game: Default::default(),
            created: 0,
            clock: 0,
            kind,
            size: 0,
            files: 0,
            saves_bytes: 0,
            newer,
            list: String::new(),
            settings: false,
            partial: false,
            store_name: String::new(),
            console: String::new(),
            roots: vec![],
            save_roots: vec![],
            by_name: vec![],
            other_pc: false,
            may_go: false,
        };
        let v = [
            b("newer.zip", Kind::Manual, true),
            b("undo.zip", Kind::BeforeRestore, false),
            b("real.zip", Kind::AfterPlay, false),
        ];
        assert_eq!(latest_of(&v).map(|b| b.path.clone()), Some("real.zip".into()));
        assert_eq!(latest_of(&v[..2]).map(|b| b.path.clone()), Some("undo.zip".into()), "nothing else");
        assert_eq!(latest_of(&v[..1]), None);
    }

    /// A game whose saves can't be found is told why: they are in the registry.
    #[test]
    fn a_game_page_says_what_is_in_the_registry() {
        use crate::saves::find::InRegistry;
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.config.save_backups.enabled = true;
        st.library.replace(vec![Game { id: 1, playtime_secs: 60, ..Game::blank("Made-up Climb") }]);
        let folder = crate::saves::worker::Folder { path: "/p".into(), files: 1, bytes: 1 };
        let mut say = |registry, folders| {
            st.saves.page_view = Some((1, Some(View { registry, folders, ..Default::default() })));
            st.save_status(1).unwrap()
        };
        assert_eq!(say(Some(InRegistry::All), vec![]), SaveStatus::Registry);
        assert_eq!(say(Some(InRegistry::All), vec![folder]), SaveStatus::NotYet);
        assert_eq!(say(Some(InRegistry::Part), vec![]), SaveStatus::Unknown { shared: false });
        // Only settings found: the progress is still in the registry, so no folder is asked for.
        let settings = View { registry: Some(InRegistry::All), only_settings: true, ..Default::default() };
        st.saves.page_view = Some((1, Some(settings)));
        let said = st.save_status(1).unwrap().line(0);
        assert!(said.contains("registry") && !said.contains("add its save folder"), "{said}");
        assert!(SaveStatus::Registry.line(0).contains("Windows registry"));
    }

    /// Of a game the list doesn't know, only one that was played is said to save somewhere unknown.
    #[test]
    fn a_game_never_played_isnt_said_to_have_lost_its_saves() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.config.save_backups.enabled = true;
        let mut say = |g: Game, known| {
            st.library.replace(vec![Game { id: 1, ..g }]);
            st.saves.page_view = Some((1, Some(View { known, ..Default::default() })));
            st.save_status(1).unwrap()
        };
        let new = || Game::blank("Made-up Climb");
        assert_eq!(say(new(), false), SaveStatus::NotPlayed);
        assert_eq!(say(new(), true), SaveStatus::NoSaves { shipped: false });
        let unknown = SaveStatus::Unknown { shared: false };
        assert_eq!(say(Game { play_count: 1, ..new() }, false), unknown);
        assert_eq!(say(Game { playtime_secs: 60, ..new() }, false), unknown);
        assert_eq!(say(Game { last_played: Some(5), ..new() }, false), unknown);
    }

    /// An emulator with saves under other games' numbers alone: of a game played, they may be its. One that wasn't has
    /// none, and one with backups has those.
    #[test]
    fn saves_under_other_numbers_are_said_of_a_game_that_was_played() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.config.save_backups.enabled = true;
        let why = crate::saves::emu::Unplaced::OtherNames("RPCS3".into());
        let mut say = |play_count, backups: Vec<crate::saves::store::Backup>| {
            st.library.replace(vec![Game { id: 1, play_count, ..Game::blank("Made-up Climb") }]);
            let view = View { known: true, unplaced: Some(why.clone()), backups, ..Default::default() };
            st.saves.page_view = Some((1, Some(view)));
            st.save_status(1).unwrap()
        };
        assert_eq!(say(0, vec![]), SaveStatus::NotPlayed);
        assert_eq!(say(1, vec![]), SaveStatus::Unplaced(why.clone()));
        let backup = crate::saves::store::Backup {
            path: "/b/1.zip".into(),
            game: Default::default(),
            created: 7,
            clock: 7,
            kind: crate::saves::archive::Kind::Manual,
            size: 1,
            files: 1,
            saves_bytes: 1,
            newer: false,
            list: String::new(),
            settings: false,
            partial: false,
            store_name: String::new(),
            console: String::new(),
            roots: vec![],
            save_roots: vec![],
            by_name: vec![],
            other_pc: false,
            may_go: false,
        };
        assert_eq!(say(1, vec![backup.clone()]), SaveStatus::InBackups { when: 7, settings: false });
        assert_eq!(say(0, vec![backup]), SaveStatus::InBackups { when: 7, settings: false });
    }

    /// Backups found by name are another game's when that game is on another console or the PC.
    #[test]
    fn backups_found_by_name_are_of_the_same_console() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        (st.config.save_backups.enabled, st.config.save_backups.show_mark) = (true, true);
        let game = |id: GameId, console: &str| {
            let emu = crate::model::EmuRef { platform: console.into(), ..Default::default() };
            let (source, emu) = if console.is_empty() { (Source::Gog, None) } else { (Source::Emulator, Some(emu)) };
            Game { id, source, source_id: id.to_string(), emu, ..Game::blank("Made-up Blocks") }
        };
        st.library.replace(vec![game(1, "nintendo_gameboy"), game(2, "nintendo_nes"), game(3, "")]);
        let b = |id: &str, console: &str, kind, created| crate::saves::store::Backup {
            path: format!("/b/{id}/{created}.zip").into(),
            game: crate::saves::archive::GameRef {
                source: "gone".into(),
                source_id: id.into(),
                name: "Made-up Blocks".into(),
            },
            created,
            clock: created,
            kind,
            size: 0,
            files: 1,
            saves_bytes: 0,
            newer: false,
            list: String::new(),
            settings: false,
            partial: false,
            store_name: String::new(),
            console: console.into(),
            roots: vec![],
            save_roots: vec![],
            by_name: vec![],
            other_pc: false,
            may_go: false,
        };
        st.saves.totals = Some(crate::saves::worker::Totals {
            // The copy a restore keeps doesn't say the console; the others in its folder do.
            all: vec![
                vec![b("gb", "", Kind::BeforeRestore, 20), b("gb", "nintendo_gameboy", Kind::Manual, 10)],
                vec![b("pc", "", Kind::Manual, 30)],
            ],
            ..Default::default()
        });
        st.name_backups();
        let ids = |id| st.backups_of(id).iter().map(|b| b.game.source_id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(1), ids(2), ids(3)), (vec!["gb".into(), "gb".into()], vec![], vec!["pc".into()]));
        let mark = |id| mark_of(&st.saves, &st.config.save_backups, st.library.get(id).unwrap());
        assert_eq!((mark(1), mark(2), mark(3)), (Some(20), None, Some(30)));
        let listed: Vec<(Option<GameId>, usize)> =
            st.backed_up_games().iter().map(|b| (b.id, b.backups.len())).collect();
        assert_eq!(listed, [(Some(3), 1), (Some(1), 2)]);
    }

    #[test]
    fn names_say_the_first_few() {
        assert_eq!(names(&[]), "");
        assert_eq!(names(&["A"]), "A");
        assert_eq!(names(&["A", "B"]), "A and B");
        assert_eq!(names(&["A", "B", "C"]), "A, B and C");
        assert_eq!(names(&["A", "B", "C", "D", "E"]), "A, B, C and 2 more");
    }

    /// Of several games each has one short line: where the saves are now is for the hover, what the player
    /// has to know is said. One game alone has all of it.
    #[test]
    fn several_restored_games_have_a_short_line_each() {
        let moved = "They were backed up from ~/a and are now in ~/b, where the game keeps them today.";
        let kept = "1 file(s) changed while restoring.";
        let went =
            |notes: &str, told: &str, settings| Went::Restored { notes: notes.into(), told: told.into(), settings };
        let mut b = Batch {
            done: vec![
                (1, "Alpha".into(), went(moved, "", false)),
                (2, "Beta".into(), went("", "", false)),
                (3, "Gamma".into(), went(&format!("{moved} {kept}"), kept, false)),
                (4, "Delta".into(), went(kept, kept, true)),
            ],
            ..Default::default()
        };
        let said = |b: &Batch| b.others().map(|(_, l, m)| (l, m.map(str::to_string))).collect::<Vec<_>>();
        assert_eq!(
            said(&b),
            [
                ("Alpha: saves restored".to_string(), Some(moved.to_string())),
                ("Beta: saves restored".to_string(), None),
                (format!("Gamma: saves restored. {kept}"), Some(format!("{moved} {kept}"))),
                (format!("Delta: only settings restored, no saves. {kept}"), None),
            ]
        );
        b.done.truncate(1);
        assert_eq!(said(&b), [(format!("Saves restored for Alpha. {moved}"), None)]);
        // While others wait, it is one of several.
        b.queue = vec![(2, "Beta".into(), Default::default())];
        assert_eq!(said(&b)[0].0, "Alpha: saves restored");
    }

    #[test]
    fn restore_latest_says_how_each_game_went() {
        let done = vec![
            (1, "Alpha".to_string(), Went::Restored { notes: String::new(), told: String::new(), settings: false }),
            (2, "Beta".to_string(), Went::Same { notes: String::new(), two: String::new(), settings: false }),
            (3, "Gamma".to_string(), Went::Not("Delta is running".to_string())),
            (
                4,
                "Omega".to_string(),
                Went::Restored {
                    notes: "1 file(s) changed while restoring.".into(),
                    told: String::new(),
                    settings: false,
                },
            ),
        ];
        assert_eq!(
            batch_summary(&done),
            "Saves restored for 2 games. Beta already has everything in the latest backup. Not restored: Gamma."
        );
        // What the page has besides: every game but those to start once, which share a line.
        let first = |n: &str| (9, n.to_string(), Went::StartFirst(format!("no prefix at /p/{n}")));
        let settings =
            (5, "Sigma".to_string(), Went::Restored { notes: String::new(), told: String::new(), settings: true });
        let mut b = Batch { done: vec![done[0].clone(), first("Pi"), settings], ..Default::default() };
        assert_eq!(
            batch_summary(&b.done),
            "Saves restored for Alpha. Only settings restored for Sigma, no saves. Pi needs to be started once first."
        );
        assert_eq!(b.start_first().unwrap().0, "Start Pi once, close it, then restore again.");
        b.done.extend(["Rho", "Tau"].map(first));
        assert!(batch_summary(&b.done).ends_with("no saves. 3 games need to be started once first."));
        let (line, why) = b.start_first().unwrap();
        assert_eq!(line, "Start these games once, close them, then restore again: Pi, Rho, Tau.");
        assert_eq!(why, "Pi: no prefix at /p/Pi\n\nRho: no prefix at /p/Rho\n\nTau: no prefix at /p/Tau");
        assert_eq!(
            b.others().map(|(_, l, _)| l).collect::<Vec<_>>(),
            ["Alpha: saves restored", "Sigma: only settings restored, no saves"]
        );
        assert_eq!(done[0].2.line("Alpha"), "Saves restored for Alpha.");
        assert_eq!(done[2].2.line("Gamma"), "Gamma: not restored (Delta is running).");
        assert_eq!(batch_summary(&[]), "Nothing to restore.");
    }

    /// A restore of two files in `saves` is cut off, and Lodestar with it. The backup folder.
    fn cut_off_at(root: &Path, saves: &Path) -> PathBuf {
        let folder = crate::test_support::made(root.join("backups"));
        let mut st = AppState::for_test(root);
        let id = game(&mut st);
        let key = st.config.save_backups.key(&st.library.games[0]);
        st.config.save_backups.own.insert(key, vec![saves.to_path_buf()]);
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(folder.clone());
        for n in ["a", "b"] {
            crate::test_support::write_file(&saves.join(n), b"earlier");
        }
        st.back_up_game_saves(id);
        settle(&mut st);
        let backup = st.backups_of(id).pop().unwrap().path;
        for n in ["a", "b"] {
            std::fs::write(saves.join(n), b"played on").unwrap();
        }
        crate::saves::restore::cut_off(&backup, &folder, &st.paths.data_dir.join("save-backups"), &st.paths.home);
        folder
    }

    /// One whose files can't be put back is said once, and only other jobs try it again.
    #[test]
    fn an_interrupted_restore_that_cant_be_finished_is_said_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let saves = dir.path().join("home/saves");
        let folder = cut_off_at(dir.path(), &saves);
        let hidden = std::fs::read_dir(&saves).unwrap().flatten().map(|e| e.path()).find(|p| p.is_dir()).unwrap();
        let may_write = |yes: bool| {
            let mode = if yes { 0o755 } else { 0o555 };
            std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        may_write(false);
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.folder = Some(folder);
        let said = |st: &AppState, what: &str| st.toasts.iter().filter(|t| t.text.contains(what)).count();
        settle(&mut st);
        assert_eq!(said(&st, "not every file could be put back"), 1);
        st.saves.unfinished = Some(Instant::now());
        st.poll_saves();
        assert!(st.saves.unfinished.is_none() && !st.saves.busy, "not tried again by itself");
        for _ in 0..2 {
            st.saves_send(Job::Recover);
            settle(&mut st);
        }
        assert_eq!((said(&st, "not every file could be put back"), st.saves.unfinished), (1, None));
        may_write(true);
        st.saves_send(Job::Recover);
        settle(&mut st);
        assert_eq!(said(&st, "put back as they were"), 1);
        assert_eq!(std::fs::read(saves.join("a")).unwrap(), b"played on");
    }

    /// A restore was cut off, and the drive with the saves isn't there at the next start: it is finished once the
    /// drive is back, by nothing else than Lodestar being open, but not while a game runs.
    #[test]
    fn an_interrupted_restore_is_finished_when_its_drive_is_back() {
        for enabled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (saves, drive) = (dir.path().join("home/mnt/saves"), dir.path().join("drive"));
            let folder = cut_off_at(dir.path(), &saves);
            std::fs::rename(&saves, &drive).unwrap();

            let mut st = AppState::for_test(dir.path());
            st.config.save_backups.enabled = enabled;
            st.config.save_backups.folder = Some(folder.clone());
            let id = st.library.games[0].id;
            let said = |st: &AppState, what: &str| st.toasts.iter().filter(|t| t.text.contains(what)).count();
            settle(&mut st);
            // (As when the time has passed.)
            let look = |st: &mut AppState| {
                assert!(st.saves.unfinished.is_some());
                st.saves.unfinished = Some(Instant::now());
                st.poll_saves();
                settle(st);
            };
            for _ in 0..3 {
                look(&mut st);
            }
            assert_eq!((said(&st, "isn't there now"), said(&st, "put back as they were")), (1, 0), "{enabled}");

            // Back, while a game runs.
            std::fs::rename(&drive, &saves).unwrap();
            st.launcher.pretend_running(id);
            look(&mut st);
            assert_eq!(said(&st, "put back as they were"), 0);
            st.launcher.pretend_stopped(id);
            look(&mut st);
            assert_eq!((said(&st, "isn't there now"), said(&st, "put back as they were")), (1, 1), "{enabled}");
            for n in ["a", "b"] {
                assert_eq!(std::fs::read(saves.join(n)).unwrap(), b"played on");
            }
            assert_eq!(std::fs::read_dir(&saves).unwrap().count(), 2, "nothing left over");
            // Then there is nothing more to look for.
            st.saves.unfinished = Some(Instant::now());
            st.poll_saves();
            assert!(st.saves.unfinished.is_none() && !st.saves.busy);
        }
    }

    /// The drive with the chosen backup folder isn't connected: nothing is backed up or restored, the folder
    /// isn't made anew, and once it is back everything is there.
    #[test]
    fn a_backup_folder_that_is_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        {
            let a = ScannedGame::new(Source::Desktop, "madeup.desktop", "Made-up Quest");
            let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
            db.merge_scan(&[a], &[Source::Desktop]).unwrap();
            st.reload_library();
        }
        let id = st.library.games[0].id;
        let save = dir.path().join("saves/a.sav");
        crate::test_support::write_file(&save, b"one");
        let (mount, drive) = (dir.path().join("mnt/usb"), dir.path().join("drive"));
        let key = st.config.save_backups.key(&st.library.games[0]);
        st.config.save_backups.own.insert(key, vec![dir.path().join("saves")]);
        st.config.save_backups.enabled = true;
        let empty = |p: &Path| std::fs::read_dir(p).unwrap().next().is_none();
        let said = |st: &AppState| st.toasts.iter().filter(|t| t.text.contains("isn't there")).count();

        // In a folder of the drive, and right at the place it is mounted.
        for (n, folder) in [mount.join("backups"), mount.clone()].into_iter().enumerate() {
            std::fs::create_dir_all(&mount).unwrap();
            st.choose_backup_folder(&folder);
            settle(&mut st);
            assert!(folder.is_dir(), "made when it is chosen");
            std::fs::write(&save, b"one").unwrap();
            st.back_up_game_saves(id);
            settle(&mut st);
            let first = st.backups_of(id).pop().unwrap().path;

            std::fs::rename(&mount, &drive).unwrap();
            std::fs::create_dir(&mount).unwrap();
            std::fs::write(&save, b"two").unwrap();
            st.toasts.clear();
            for kind in [Kind::Timed, Kind::AfterPlay, Kind::AfterPlay] {
                st.back_up_as(&[id], kind, false);
                settle(&mut st);
            }
            assert_eq!(said(&st), 1, "once for the games played");
            st.back_up_game_saves(id);
            settle(&mut st);
            assert_eq!(said(&st), 2, "and when the player asks");
            assert!(empty(&mount), "nothing is made where the drive goes");
            assert_eq!(st.saves.totals.as_ref().unwrap().away, Some(folder.clone()));
            assert_eq!(st.latest_backup(id), None);
            st.restore_saves(id, first.clone());
            settle(&mut st);
            assert!(matches!(&st.saves.restored, Some((_, Err(why))) if why.contains("isn't there")));
            assert_eq!(std::fs::read(&save).unwrap(), b"two");

            std::fs::remove_dir(&mount).unwrap();
            st.back_up_game_saves(id);
            settle(&mut st);
            assert!(!mount.exists(), "nor when that place is gone");

            st.look_for_page(id);
            settle(&mut st);
            let status = st.save_status(id).unwrap();
            let line = status.line(0);
            assert!(line.contains("The backup folder isn't there: ") && line.contains("mnt/usb"), "{line}");
            assert!(!status.backed_up() && !st.needs_backup(id));
            assert_eq!(mark_of(&st.saves, &st.config.save_backups, &st.library.games[0]), None);

            // Connected again: nothing was lost, and backups go on.
            std::fs::rename(&drive, &mount).unwrap();
            st.count_saves();
            settle(&mut st);
            assert_eq!(st.saves.totals.as_ref().unwrap().away, None);
            assert_eq!(st.backups_of(id)[0].path, first);
            let status = st.save_status(id);
            assert!(matches!(status, Some(SaveStatus::Changed { .. })), "the page is right again: {status:?}");
            assert!(st.needs_backup(id), "and offers the backup");
            st.back_up_game_saves(id);
            settle(&mut st);
            assert_eq!(st.backups_of(id).len(), 2, "round {n}");
            std::fs::remove_dir_all(&mount).unwrap();
        }

        // One set before Lodestar noted any: away when it is missing, never made.
        let never = dir.path().join("elsewhere/backups");
        st.config.save_backups.folder = Some(never.clone());
        st.back_up_game_saves(id);
        settle(&mut st);
        assert!(!never.exists() && !never.parent().unwrap().exists());
        // The player starts afresh there.
        st.start_backups_again();
        settle(&mut st);
        assert!(never.is_dir());
        assert_eq!((st.backup_folder_away(Some(id)), &st.config.save_backups.folder), (None, &Some(never.clone())));
        st.back_up_game_saves(id);
        settle(&mut st);
        assert_eq!(st.backups_of(id).len(), 1);
        // One that had backups and was emptied, too.
        std::fs::remove_dir_all(&never).unwrap();
        std::fs::create_dir(&never).unwrap();
        st.count_saves();
        settle(&mut st);
        assert!(st.backup_folder_away(None).is_some_and(|l| l.contains("elsewhere/backups")));
        st.start_backups_again();
        settle(&mut st);
        assert_eq!(st.backup_folder_away(Some(id)), None);
        // The usual one is made when needed.
        st.config.save_backups.folder = None;
        st.back_up_game_saves(id);
        settle(&mut st);
        assert_eq!(st.backups_of(id).len(), 1);
    }

    /// Play while saves are being put back: the game starts once they are, with all of them. When that goes wrong it
    /// doesn't, and the rest of a "Restore latest" waits for another time.
    #[test]
    fn play_waits_for_a_restore_and_then_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        let saves = |n: &str| dir.path().join("saves").join(n);
        let mut add = |n: &str| {
            let spec = crate::model::LaunchSpec::Command {
                program: "sleep".into(),
                args: vec!["30".into()],
                cwd: None,
                env: vec![],
            };
            st.add_manual_game(n, spec, crate::model::Art::default());
            let id = st.library.games.iter().find(|g| g.name == n).unwrap().id;
            std::fs::create_dir_all(saves(n)).unwrap();
            let key = st.library.get(id).map(|g| st.config.save_backups.key(g)).unwrap();
            st.config.save_backups.own.insert(key, vec![saves(n)]);
            id
        };
        let (quest, racer) = (add("Made-up Quest"), add("Racer"));
        let set = |n: &str, to: &str| {
            (0..20).for_each(|i| std::fs::write(saves(n).join(format!("{i:02}.sav")), to).unwrap());
        };
        let all = |n: &str, is: &str| {
            (0..20).all(|i| std::fs::read(saves(n).join(format!("{i:02}.sav"))).unwrap() == is.as_bytes())
        };
        for (id, n) in [(quest, "Made-up Quest"), (racer, "Racer")] {
            set(n, "then");
            st.back_up_game_saves(id);
            settle(&mut st);
            set(n, "now");
        }
        st.count_saves();
        settle(&mut st);
        let wait = |st: &mut AppState, what: &str, done: &dyn Fn(&AppState) -> bool| {
            assert!(st.poll_until(Duration::from_secs(60), done), "timed out: {what}");
        };
        let stop = |st: &mut AppState, id: GameId| {
            st.launcher.stop_game(id);
            wait(st, "it ended", &|s| s.launcher.active_games().is_empty());
            settle(st);
        };

        // Of its own saves.
        let b = st.latest_backup(quest).unwrap().path;
        st.restore_saves(quest, b);
        st.launch(quest);
        assert!(st.launcher.active_games().is_empty() && st.saves.restoring == Some(quest), "not while they go back");
        assert_eq!(st.launch_status(quest).as_deref(), Some("Made-up Quest starts once its saves are in place."));
        wait(&mut st, "it started", &|s| s.launcher.active_games() == [quest]);
        assert!(all("Made-up Quest", "then"), "with all of the backup's saves");
        assert!(matches!(&st.saves.restored, Some((id, Ok(_))) if *id == quest));
        stop(&mut st, quest);

        // Of another game's, with more to restore after it: those wait for another time.
        set("Made-up Quest", "now");
        st.restore_latest(&[racer, quest]);
        assert_eq!(st.saves.restoring, Some(racer));
        st.launch(quest);
        let line = st.launch_status(quest).unwrap();
        assert_eq!(line, "Made-up Quest starts once the saves of Racer are in place.");
        wait(&mut st, "it started", &|s| s.launcher.active_games() == [quest]);
        assert!(all("Racer", "then") && all("Made-up Quest", "now"));
        let done = st.saves.batch.clone().unwrap().done;
        assert!(done.iter().any(|(id, _, w)| *id == quest && *w == Went::Not("Made-up Quest was started".into())));
        stop(&mut st, quest);

        // One that goes wrong, and one the player doesn't want any more.
        let gone = dir.path().join("gone.zip");
        st.restore_saves(quest, gone.clone());
        st.launch(quest);
        wait(&mut st, "the answer", &|s| s.saves.restoring.is_none());
        settle(&mut st);
        assert!(st.starts_after_saves().is_none() && st.launcher.active_games().is_empty());
        st.restore_saves(quest, gone);
        st.launch(racer);
        crate::ui::launching::stop(&mut st, racer);
        settle(&mut st);
        st.advance_switch();
        assert!(st.launcher.active_games().is_empty());
    }

    /// A restore that hangs, as when the drive of the backup folder doesn't answer, keeps no game from starting for good.
    #[test]
    fn a_start_goes_ahead_of_a_restore_that_hangs() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        for name in ["Made-up Quest", "Racer"] {
            let args = vec!["30".into()];
            let spec = crate::model::LaunchSpec::Command { program: "sleep".into(), args, cwd: None, env: vec![] };
            st.add_manual_game(name, spec, crate::model::Art::default());
        }
        let id = |st: &AppState, n: &str| st.library.games.iter().find(|g| g.name == n).unwrap().id;
        let (quest, racer) = (id(&st, "Made-up Quest"), id(&st, "Racer"));
        let saves = st.paths.data_dir.join("save-backups");
        // (Its thread never answers.)
        st.saves.restoring = Some(racer);
        st.launch(quest);
        st.advance_switch();
        assert_eq!(st.starts_after_saves(), Some(quest), "it waits");
        st.waited_long();
        let restore = crate::saves::turn::restoring(&saves).unwrap();
        let files = restore.replaces().unwrap();
        st.advance_switch();
        assert!(st.starts_after_saves().is_some() && st.launcher.active_games().is_empty(), "not half of each");
        drop(files);
        st.advance_switch();
        assert_eq!(st.launcher.active_games(), [quest]);
        assert!(st.toasts.iter().any(|t| t.text.contains("From now on none are replaced")));
        assert!(restore.replaces().is_none(), "nothing is replaced from here on");
        // Nor does the next start wait anew.
        st.launcher.stop_game(quest);
        assert!(st.poll_until(Duration::from_secs(60), |s| s.launcher.active_games().is_empty()));
        assert_eq!(st.waits_for_saves(racer), None);
        // Once that restore is over, the next one can begin.
        drop(restore);
        assert!(crate::saves::turn::restoring(&saves).unwrap().replaces().is_none());
        st.saves.restoring = None;
        st.poll_saves();
        assert!(crate::saves::turn::restoring(&saves).unwrap().replaces().is_some());
    }

    /// "Restore latest for these": each game's newest backup goes back, one after the other; a
    /// game with none is skipped and said so; the saves each had are kept first.
    #[test]
    fn restore_latest_restores_each_games_newest_backup() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        {
            let a = ScannedGame::new(Source::Desktop, "madeup.desktop", "Made-up Quest");
            let b = ScannedGame::new(Source::Desktop, "other.desktop", "Other Game");
            let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
            db.merge_scan(&[a, b], &[Source::Desktop]).unwrap();
            st.reload_library();
        }
        let named = |st: &AppState, n: &str| st.library.games.iter().find(|g| g.name == n).unwrap().id;
        let (id, other) = (named(&st, "Made-up Quest"), named(&st, "Other Game"));
        st.config.save_backups.enabled = true;
        let saves = dir.path().join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("a.sav"), b"old").unwrap();
        let key = st.library.get(id).map(|g| st.config.save_backups.key(g)).unwrap();
        st.config.save_backups.own.insert(key, vec![saves.clone()]);
        st.back_up_game_saves(id);
        settle(&mut st);
        std::fs::write(saves.join("a.sav"), b"new").unwrap();
        st.count_saves();
        settle(&mut st);
        assert!(st.latest_backup(id).is_some() && st.latest_backup(other).is_none());
        st.restore_latest(&[id, other]);
        settle(&mut st);
        assert_eq!(std::fs::read(saves.join("a.sav")).unwrap(), b"old");
        let b = st.saves.batch.clone().unwrap();
        assert!(b.queue.is_empty());
        assert_eq!(
            b.done,
            [
                (other, "Other Game".to_string(), Went::Not("no backup this Lodestar can restore".to_string())),
                (
                    id,
                    "Made-up Quest".to_string(),
                    Went::Restored { notes: String::new(), told: String::new(), settings: false }
                ),
            ]
        );
        assert_eq!(st.saves.restoring, None);
        // The game's own result says so too (its page shows it).
        assert_eq!(st.saves.restored, Some((id, Ok("Saves restored for Made-up Quest.".to_string()))));
        // One restore at a time: not while one runs.
        st.saves.restoring = Some(other);
        st.restore_latest(&[id]);
        assert_eq!(st.saves.batch, Some(b), "the finished batch stays as it was");
        st.saves.restoring = None;
        // A game gone from the library while it waited is said so.
        st.saves.batch =
            Some(Batch { queue: vec![(9_999, "Gone".to_string(), "/b/x.zip".into())], ..Default::default() });
        st.restore_next();
        let b = st.saves.batch.clone().unwrap();
        assert_eq!(b.done, [(9_999, "Gone".to_string(), Went::Not("no longer in your library".to_string()))]);
        assert!(b.queue.is_empty() && st.saves.restoring.is_none());
        // The saves it had are kept as a "Before a restore" backup.
        st.count_saves();
        settle(&mut st);
        assert_eq!(st.saves.totals.as_ref().unwrap().backups, 2);
    }

    /// A new save-location list counts the games each cloud source keeps again (Settings shows
    /// them), once they were counted.
    #[test]
    fn a_new_save_list_counts_cloud_games_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        game(&mut st);
        st.save_list_checked(&Checked::Updated(3), Meta::default());
        assert!(st.saves.cloud_counts.is_none() && !st.saves.busy, "never counted: nothing asked");
        st.saves.cloud_counts = Some(vec![(crate::saves::CloudSource::Steam, 9)]);
        st.save_list_checked(&Checked::Unchanged, Meta::default());
        assert!(!st.saves.busy, "the same list");
        st.save_list_checked(&Checked::Updated(3), Meta::default());
        settle(&mut st);
        assert_eq!(st.saves.cloud_counts, Some(vec![]));
    }

    /// A folder whose name isn't text is refused with a word, and the settings still save.
    #[test]
    fn a_folder_name_that_isnt_text_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let odd = dir.path().join(std::ffi::OsStr::from_bytes(b"saves-\xff"));
        st.leave_out_save_folder(id, odd.clone());
        st.add_own_save_folder(id, odd);
        assert!(st.config.save_backups.off.is_empty() && st.config.save_backups.own.is_empty());
        assert_eq!(st.toasts.iter().filter(|t| t.error).count(), 2);
        st.config.save_backups.enabled = true;
        st.save_config();
        assert!(std::fs::read_to_string(st.paths.config_file()).unwrap().contains("enabled = true"));
    }

    /// A game's single save files in folders others share (the home folder, `~/.config`) are
    /// backed up and restored, and a restore there writes only the game's files: another
    /// program's file in a backup (one altered or made by hand) is refused, and another program
    /// with a file open there doesn't hold the restore up.
    #[test]
    fn single_save_files_in_shared_folders_restore_only_themselves() {
        use crate::saves::{archive, store};
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let home = st.paths.home.clone();
        let cfg = home.join(".config");
        st.paths.config_dir = cfg.join("lodestar");
        std::fs::create_dir_all(&st.paths.config_dir).unwrap();
        std::fs::create_dir_all(cfg.join("otherapp")).unwrap();
        std::fs::write(cfg.join("otherapp/state"), b"another program's").unwrap();
        let in_cfg = cfg.join("madeup.cfg");
        let in_home = home.join("madeup.sav");
        std::fs::write(&in_cfg, b"first").unwrap();
        std::fs::write(&in_home, b"first").unwrap();
        let folder = dir.path().join("backups");
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(folder.clone()));
        st.add_own_save_folder(id, in_cfg.clone());
        st.add_own_save_folder(id, in_home.clone());
        st.back_up_game_saves(id);
        settle(&mut st);
        st.look_at_saves(id);
        settle(&mut st);
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.backups.len(), 1);
        assert!(view.own_missing.is_empty());
        // Shown as the files, never as all of home or `~/.config`.
        let mut shown: Vec<PathBuf> = view.folders.iter().map(|f| f.path.clone()).collect();
        shown.sort();
        assert_eq!(shown, [in_cfg.clone(), in_home.clone()]);
        std::fs::write(&in_cfg, b"second").unwrap();
        std::fs::write(&in_home, b"second").unwrap();
        // Another program has a file open in ~/.config.
        let mut other = std::process::Command::new("sh")
            .arg("-c")
            .arg("exec 3<\"$0\"; exec sleep 30")
            .arg(cfg.join("otherapp/state"))
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        let _ = other.kill();
        let _ = other.wait();
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(&in_cfg).unwrap(), b"first");
        assert_eq!(std::fs::read(&in_home).unwrap(), b"first");
        // Also once they were deleted.
        std::fs::remove_file(&in_cfg).unwrap();
        std::fs::remove_file(&in_home).unwrap();
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(&in_cfg).unwrap(), b"first");
        assert_eq!(std::fs::read(&in_home).unwrap(), b"first");
        // A backup with another program's file in ~/.config: refused, nothing written.
        let g = st.game_info(st.library.get(id).unwrap());
        let evil = cfg.join("autostart/evil.desktop");
        std::fs::create_dir_all(evil.parent().unwrap()).unwrap();
        std::fs::write(&evil, b"[Desktop Entry]").unwrap();
        let plan = archive::Plan {
            game: g.game.clone(),
            kind: Kind::Manual,
            created: 1_700_000_000,
            roots: vec![archive::RootIn {
                path: cfg.clone(),
                portable: "<home>/.config".into(),
                files: vec!["madeup.cfg".into(), "autostart/evil.desktop".into()],
            }],
            skipped: vec![],
        };
        let path = store::new_path(&store::game_dir(&folder, &g.game), 1_700_000_000);
        archive::write(&path, &plan).unwrap();
        std::fs::remove_file(&evil).unwrap();
        st.restore_saves(id, path);
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Err(_)))), "{:?}", st.saves.restored);
        assert!(!evil.exists());
        assert_eq!(std::fs::read(&in_cfg).unwrap(), b"first");
    }

    /// A save file the player added, on a games drive outside the home folder, is backed up and
    /// restored there, also once it was deleted; nothing else in its folder is touched.
    #[test]
    fn a_save_file_of_the_players_own_restores() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let saves = dir.path().join("mnt/games/madeup");
        assert!(!saves.starts_with(&st.paths.home));
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("save.dat"), b"first").unwrap();
        std::fs::write(saves.join("other.dat"), b"not the player's").unwrap();
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        st.add_own_save_folder(id, saves.join("save.dat"));
        st.back_up_game_saves(id);
        settle(&mut st);
        st.look_at_saves(id);
        settle(&mut st);
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.backups.len(), 1);
        std::fs::write(saves.join("save.dat"), b"second").unwrap();
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(saves.join("save.dat")).unwrap(), b"first");
        assert_eq!(std::fs::read(saves.join("other.dat")).unwrap(), b"not the player's");
        std::fs::remove_file(saves.join("save.dat")).unwrap();
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(saves.join("save.dat")).unwrap(), b"first");
    }

    /// Leave out / Back up again are kept in the settings by game, and a look follows them.
    #[test]
    fn a_folder_left_out_stays_out_until_backed_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let saves = st.paths.home.join(".local/share/madeup");
        std::fs::create_dir_all(saves.join("logs")).unwrap();
        std::fs::write(saves.join("slot.sav"), b"first").unwrap();
        std::fs::write(saves.join("logs/a.log"), b"log").unwrap();
        // The list knows where the game keeps its saves.
        let list = crate::saves::manifest::Data {
            games: vec![crate::saves::manifest::Entry {
                name: "Made-up Quest".into(),
                files: vec![crate::saves::manifest::FileEntry {
                    path: "<xdgData>/madeup".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let cache = st.paths.cache_dir.join("save-backups");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("manifest.json"), serde_json::to_vec(&list).unwrap()).unwrap();
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        st.leave_out_save_folder(id, saves.join("logs"));
        settle(&mut st);
        assert_eq!(st.left_out_save_folders(id), [saves.join("logs")]);
        let key = st.config.save_backups.key(st.library.get(id).unwrap());
        assert_eq!(crate::config::Config::load(&st.paths).save_backups.off[&key], [saves.join("logs")]);
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.folders.iter().map(|f| f.files).sum::<usize>(), 1);
        st.include_save_folder(id, &saves.join("logs"));
        settle(&mut st);
        assert!(st.left_out_save_folders(id).is_empty());
        assert!(crate::config::Config::load(&st.paths).save_backups.off.is_empty());
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.folders.iter().map(|f| f.files).sum::<usize>(), 2);
    }

    #[test]
    fn nothing_happens_until_switched_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.poll_saves();
        st.saves_after_play(id);
        st.back_up_saves(&[id]);
        assert!(st.saves.worker.is_none(), "no thread, no list check, no backup");
        assert!(!st.config.save_backups.enabled);
    }

    /// "Back up all" (or a category) while one runs: said, not queued again.
    #[test]
    fn a_second_back_up_of_many_waits_for_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        st.saves.progress = Some((3, 50, "Made-up Quest".into()));
        st.back_up_saves(&[id, id]);
        assert!(st.saves.worker.is_none(), "nothing queued");
        assert_eq!(st.saves.progress, Some((3, 50, "Made-up Quest".into())));
    }

    /// How long backups are kept, chosen while a backup is under way, is what it goes by.
    #[test]
    fn a_choice_made_during_a_backup_counts_for_it() {
        use crate::saves::rules::Keep;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.saves.started = true;
        st.config.save_backups.enabled = true;
        st.config.save_backups.set_keep_rule(Keep::Last(1));
        let job = st.saves_ctx();
        st.set_game_keep(id, Some(Keep::Last(0)));
        assert!(job.limits.lock().games.is_empty(), "nothing under way");
        st.saves.busy = true;
        st.set_game_keep(id, Some(Keep::Last(0)));
        assert_eq!(job.limits.lock().games.values().collect::<Vec<_>>(), [&Keep::Last(0)]);
        st.config.save_backups.set_keep_rule(Keep::Last(20));
        st.save_config();
        assert_eq!(job.limits.lock().keep, Keep::Last(20));
    }

    /// Two games of one name, and one leaves the library: the other isn't trimmed by its choice,
    /// nor are its backups trimmed by the other's.
    #[test]
    fn a_removed_games_choices_never_cost_another_of_its_name_a_backup() {
        use crate::saves::rules::{Keep, When};
        // (All games, the one that stays, the one that goes) and the backups left of the two. (The
        // one that goes is held to its own choice, as before.)
        let cases =
            [(Keep::Last(0), None, Keep::Last(3), (5, 3)), (Keep::Last(5), Some(Keep::Last(3)), Keep::Last(0), (3, 4))];
        for (all, stays, goes, left) in cases {
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            let scan = |st: &mut AppState, ids: &[&str]| {
                let g: Vec<_> = ids.iter().map(|i| ScannedGame::new(Source::Lutris, *i, "Made-up Quest")).collect();
                let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
                db.merge_scan(&g, &[Source::Lutris]).unwrap();
                st.reload_library();
            };
            let find = |st: &AppState, i: &str| st.library.games.iter().find(|g| g.source_id == i).cloned();
            let count = |st: &AppState, i: &str| {
                let key = format!("lutris-{i}");
                let all = &st.saves.totals.as_ref().unwrap().all;
                all.iter().filter(|l| l[0].game.key() == key).map(Vec::len).sum::<usize>()
            };
            scan(&mut st, &["12", "34"]);
            let (a, b) = (find(&st, "12").unwrap(), find(&st, "34").unwrap());
            st.config.save_backups.enabled = true;
            st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
            // Every backup until both have theirs.
            st.config.save_backups.set_keep_rule(Keep::Last(0));
            for g in [&a, &b] {
                let saves = dir.path().join(format!("saves-{}", g.source_id));
                std::fs::create_dir_all(&saves).unwrap();
                st.add_own_save_folder(g.id, saves.clone());
                for n in 0..4 {
                    std::fs::write(saves.join("slot.sav"), format!("save {n}")).unwrap();
                    st.back_up_game_saves(g.id);
                    settle(&mut st);
                }
            }
            st.config.save_backups.set_keep_rule(all);
            st.set_game_keep(a.id, stays);
            st.set_game_keep(b.id, Some(goes));
            st.set_game_when(b.id, Some(When::ByHand));
            scan(&mut st, &["12"]);
            assert!(find(&st, "34").is_none());
            st.count_saves();
            settle(&mut st);
            assert_eq!((count(&st, "12"), count(&st, "34")), (4, 4));
            assert_eq!((st.game_rules(&a).when(), st.game_rules(&a).keep()), (None, stays), "it shows its own");
            std::fs::write(dir.path().join("saves-12/slot.sav"), "one more").unwrap();
            st.back_up_game_saves(a.id);
            settle(&mut st);
            st.count_saves();
            settle(&mut st);
            assert_eq!((count(&st, "12"), count(&st, "34")), left);
            // Changing the one that stays leaves the other's choices when it has its own.
            st.set_game_when(a.id, Some(When::Daily));
            assert!(st.config.save_backups.games.contains_key("lutris-34"));
        }
    }

    /// An open game page says by itself that the saves changed, and so do they in the lists it is asked
    /// for; not while a game runs. Whether that is a reminder follows the switches.
    #[test]
    fn an_open_page_says_soon_that_the_saves_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.saves.started = true;
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let saves = dir.path().join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("a.sav"), b"one").unwrap();
        st.add_own_save_folder(id, saves.clone());
        // (The window has the keyboard.)
        let _ = st.ctx().clone().run_ui(egui::RawInput { focused: true, ..Default::default() }, |_| {});
        // The page is drawn, a while after it last looked.
        let drawn = |st: &mut AppState| {
            if st.saves.page_looked.is_some() {
                st.saves.page_looked = Instant::now().checked_sub(PAGE_AGAIN);
            }
            for _ in 0..2 {
                st.look_for_page(id);
                settle(st);
            }
            st.save_status(id).unwrap()
        };
        // Saves without a backup: said where backups are made by hand only.
        assert_eq!(drawn(&mut st), SaveStatus::NotYet);
        assert!(!st.needs_backup(id), "it is backed up when it closes");
        st.config.save_backups.set_when(crate::saves::rules::When::ByHand);
        assert!(st.needs_backup(id));
        st.back_up_game_saves(id);
        settle(&mut st);
        assert!(drawn(&mut st).backed_up() && !st.needs_backup(id));
        std::fs::write(saves.join("a.sav"), b"further on").unwrap();
        st.launcher.pretend_running(id);
        assert!(drawn(&mut st).backed_up(), "not looked at while a game runs");
        st.launcher.pretend_stopped(id);
        assert!(matches!(drawn(&mut st), SaveStatus::Changed { .. }) && st.needs_backup(id));
        // Nothing is asked again before its time.
        let sent = st.saves.sent;
        st.look_for_page(id);
        assert_eq!(st.saves.sent, sent);
        st.config.save_backups.mark_page = false;
        assert!(!st.needs_backup(id));
        std::fs::write(saves.join("a.sav"), b"one").unwrap();
        assert!(drawn(&mut st).backed_up(), "as in its backup again");
    }

    /// A page that found another Lodestar busy looks again after a while.
    #[test]
    fn a_page_that_found_another_lodestar_busy_looks_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        st.look_for_page(id);
        settle(&mut st);
        st.saves_done(Done::Looked { id, view: View { locked: true, ..Default::default() }, asked: true });
        assert_eq!(st.save_status(id), Some(SaveStatus::Locked));
        st.look_for_page(id);
        assert!(!st.saves.busy, "not at once");
        st.saves.locked_at = Instant::now().checked_sub(LOCKED_AGAIN);
        st.look_for_page(id);
        settle(&mut st);
        assert_ne!(st.save_status(id), Some(SaveStatus::Locked));
        assert!(st.saves.locked_at.is_none());
    }

    /// A folder of its saves can't be read: the result of a backup and the game's page name it.
    #[test]
    fn a_folder_that_cant_be_read_is_said() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let two = [("other.desktop", "Other Game"), ("madeup.desktop", "Made-up Quest")];
        let two = two.map(|(id, name)| ScannedGame::new(Source::Desktop, id, name));
        crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&two, &[Source::Desktop]).unwrap();
        st.reload_library();
        let id = st.library.games.iter().find(|g| g.name == "Made-up Quest").unwrap().id;
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let deep = st.paths.home.join("saves/deep");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(st.paths.home.join("saves/a.sav"), b"one").unwrap();
        st.add_own_save_folder(id, st.paths.home.join("saves"));
        std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_dir(&deep).is_ok() {
            return; // Root reads everything.
        }
        let note = "Lodestar can't read the folder ~/saves/deep, so nothing in it is backed up.";
        st.back_up_game_saves(id);
        settle(&mut st);
        assert!(st.toasts.iter().any(|t| t.text.ends_with(note)), "after a backup");
        st.look_for_page(id);
        settle(&mut st);
        let home = st.paths.home.clone();
        assert_eq!(unread_note(&st.page_saves(id).unwrap().unread, &home).as_deref(), Some(note));
        assert_eq!(st.latest_backup(id).unwrap().lacks(), " · a folder couldn't be backed up");
        st.back_up_all_saves();
        settle(&mut st);
        let toast = st.toasts.iter().last().unwrap().text.clone();
        assert!(toast.contains("Not complete, as Lodestar can't back up a folder of its saves"), "{toast}");
        assert_eq!(st.saves.last_all.as_ref().unwrap().unread.len(), 1);
        std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The question before a restore counts the saves that are newer than the backup and not in it.
    #[test]
    fn the_question_counts_newer_saves_the_backup_does_not_have() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let saves = st.paths.home.join(".local/share/madeup");
        std::fs::create_dir_all(&saves).unwrap();
        let at = |name: &str, secs: u64| {
            let f = std::fs::File::create(saves.join(name)).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        };
        at("auto_07.sav", 1_000);
        st.add_own_save_folder(id, saves.clone());
        st.back_up_game_saves(id);
        settle(&mut st);
        st.count_saves();
        settle(&mut st);
        let b = st.latest_backup(id).unwrap().path;
        for (name, secs, says) in [
            ("auto_06.sav", 900, None),
            ("auto_08.sav", 1_100, Some("1 save file")),
            ("auto_09.sav", 1_200, Some("2 save files")),
        ] {
            at(name, secs);
            st.saves.newer = None;
            st.count_newer(id, &b);
            assert_eq!(st.newer_note(id, &b), None, "not counted yet");
            settle(&mut st);
            let note = st.newer_note(id, &b);
            assert_eq!(note.is_some(), says.is_some(), "{note:?}");
            assert!(says.is_none_or(|s| note.unwrap().starts_with(s)));
        }
    }

    /// A backup folder chosen earlier that holds the game's saves (a games drive): they are backed up into it
    /// and restored, never the backups themselves. One chosen now gets a folder of its own in it.
    #[test]
    fn a_backup_folder_that_holds_the_saves() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        let drive = dir.path().join("drive");
        let save = drive.join("Some Game (Europe)/saves/slot.sav");
        std::fs::create_dir_all(save.parent().unwrap()).unwrap();
        std::fs::write(&save, b"one").unwrap();
        st.config.save_backups.folder = Some(drive.clone());
        st.add_own_save_folder(id, drive.clone());
        for (text, count) in [(b"one", 1), (b"two", 2)] {
            std::fs::write(&save, text).unwrap();
            st.back_up_game_saves(id);
            settle(&mut st);
            let b = st.backups_of(id);
            assert_eq!(b.len(), count);
            assert!(b.iter().all(|b| b.files == 1 && b.path.starts_with(&drive)), "never the backups: {b:?}");
        }
        let first = st.backups_of(id).pop().unwrap().path;
        st.restore_saves(id, first);
        settle(&mut st);
        assert_eq!(std::fs::read(&save).unwrap(), b"one", "{:?}", st.saves.restored);

        // It has backups: chosen again, it is the same one.
        st.choose_backup_folder(&drive);
        settle(&mut st);
        assert_eq!(st.config.save_backups.folder, Some(drive.clone()));
        let (used, empty) = (dir.path().join("used"), dir.path().join("empty"));
        std::fs::create_dir_all(used.join("prefix")).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        st.choose_backup_folder(&empty);
        settle(&mut st);
        assert_eq!(st.config.save_backups.folder, Some(empty));
        for _ in 0..2 {
            st.choose_backup_folder(&used);
            settle(&mut st);
            assert!(used.join("Lodestar save backups").is_dir(), "made when it is chosen");
            assert_eq!(st.config.save_backups.folder, Some(used.join("Lodestar save backups")));
        }
        assert!(st.toasts.iter().any(|t| t.text.contains("Lodestar save backups")), "it is said");
        // The home folder: the usual one.
        let usual = crate::saves::default_folder(&st.paths);
        st.choose_backup_folder(usual.parent().unwrap());
        assert_eq!(st.config.save_backups.folder, None);
        settle(&mut st);
    }

    /// Another backup folder: the page shows what is in that one.
    #[test]
    fn another_backup_folder_shows_its_own_backups() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let saves = st.paths.home.join(".local/share/madeup");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"one").unwrap();
        st.add_own_save_folder(id, saves);
        st.back_up_game_saves(id);
        settle(&mut st);
        st.look_for_page(id);
        settle(&mut st);
        assert_eq!(st.page_saves(id).unwrap().backups.len(), 1);
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("elsewhere")));
        st.saves_folder_changed();
        st.look_for_page(id);
        settle(&mut st);
        assert_eq!(st.save_status(id), Some(SaveStatus::NotYet));
        assert!(st.page_saves(id).unwrap().backups.is_empty());
    }

    /// A game added to the library again under a new id (Lutris gives a reinstalled game one)
    /// still finds the backups made under its old id, by its name: the page lists them as its
    /// own, its Saves section says they are there when it has no saves here, and they restore.
    #[test]
    fn a_game_added_again_under_a_new_id_finds_its_backups() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let scan = |st: &mut AppState, id: &str| {
            let g = ScannedGame::new(Source::Lutris, id, "Made-up Quest");
            let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
            db.merge_scan(&[g], &[Source::Lutris]).unwrap();
            st.reload_library();
            st.library.games.iter().find(|g| g.name == "Made-up Quest").unwrap().clone()
        };
        let old = scan(&mut st, "12");
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let saves = st.paths.home.join("Games/made-up-quest/save");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"first").unwrap();
        st.add_own_save_folder(old.id, saves.clone());
        settle(&mut st);
        st.back_up_game_saves(old.id);
        settle(&mut st);
        // A second backup. Neither has a list name (no save-location list knows the game), as
        // none made by 0.18.21 has: they are found by the game's name in their index.
        std::fs::write(saves.join("slot.sav"), b"second").unwrap();
        st.back_up_game_saves(old.id);
        settle(&mut st);

        // Reinstalled: Lutris lists it under another id, and its saves are gone.
        let new = scan(&mut st, "34");
        assert_eq!(new.source_id, "34");
        std::fs::remove_dir_all(&saves).unwrap();
        st.count_saves();
        settle(&mut st);
        assert_eq!(st.backups_of(new.id).len(), 2, "both backups are the game's");
        assert!(st.latest_backup(new.id).is_some());
        let listed = st.backed_up_games();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].id, listed[0].key.as_str()), (Some(new.id), "lutris-34"));
        assert!(mark_of(&st.saves, &st.config.save_backups, &new).is_some(), "its mark in the lists");
        st.look_for_page(new.id);
        settle(&mut st);
        assert!(matches!(st.save_status(new.id), Some(SaveStatus::InBackups { .. })), "{:?}", st.save_status(new.id));

        // How long it keeps its backups is for those too, also before the folder was listed.
        use crate::saves::rules::{Keep, When};
        assert!(st.saves_limits().named.is_empty());
        st.set_game_keep(new.id, Some(Keep::Last(0)));
        let totals = st.saves.totals.take();
        let limits = st.saves_limits();
        assert_eq!(limits.games.get("lutris-34"), Some(&Keep::Last(0)));
        assert_eq!(limits.named.get("madeupquest"), Some(&vec![Keep::Last(0)]));
        assert!(limits.owned.contains("lutris-34") && !limits.owned.contains("lutris-12"));
        st.saves.totals = totals;
        // Its own choices follow it to a new id as well; a new one then replaces the old entry.
        let rules = st.config.save_backups.games.remove("lutris-34").unwrap();
        st.config.save_backups.games.insert("lutris-12".into(), rules);
        assert_eq!(st.game_rules(&new).keep(), Some(Keep::Last(0)));
        st.set_game_when(new.id, Some(When::ByHand));
        assert_eq!(st.config.save_backups.games.keys().collect::<Vec<_>>(), ["lutris-34"]);
        assert_eq!((st.game_rules(&new).when(), st.game_rules(&new).keep()), (Some(When::ByHand), Some(Keep::Last(0))));
        st.set_game_when(new.id, None);
        st.set_game_keep(new.id, None);
        assert!(st.config.save_backups.games.is_empty());
        // So does when it is backed up, until it is: from then on it is the new id's.
        let weekly =
            crate::saves::GameRules { name: new.name.clone(), when: When::Weekly.code(), ..Default::default() };
        st.config.save_backups.games.insert("lutris-12".into(), weekly);
        assert_eq!(st.game_rules(&new).when(), Some(When::Weekly));
        st.settle_game_rules(vec![new.id]);
        assert_eq!(st.config.save_backups.games.keys().collect::<Vec<_>>(), ["lutris-34"]);
        assert_eq!(st.game_rules(&new).when(), Some(When::Weekly));
        st.set_game_when(new.id, None);

        // Restore puts its saves back where they were.
        st.add_own_save_folder(new.id, saves.clone());
        settle(&mut st);
        st.restore_saves(new.id, st.latest_backup(new.id).unwrap().path);
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(saves.join("slot.sav")).unwrap(), b"second");

        // A game of another name doesn't take them.
        let other = ScannedGame::new(Source::Lutris, "35", "Another Quest");
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[ScannedGame::new(Source::Lutris, "34", "Made-up Quest"), other], &[Source::Lutris]).unwrap();
        st.reload_library();
        let other = st.library.games.iter().find(|g| g.name == "Another Quest").unwrap().id;
        assert!(st.backups_of(other).is_empty());
    }

    #[test]
    fn backs_up_on_request_and_restores() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = game(&mut st);
        let saves = st.paths.home.join(".local/share/madeup");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"first").unwrap();
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        st.add_own_save_folder(id, saves.clone());
        st.back_up_saves(&[id]);
        settle(&mut st);
        st.look_at_saves(id);
        settle(&mut st);
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert_eq!(view.backups.len(), 1);
        assert_eq!(view.folders.len(), 1);
        std::fs::write(saves.join("slot.sav"), b"second").unwrap();
        st.restore_saves(id, view.backups[0].path.clone());
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(saves.join("slot.sav")).unwrap(), b"first");
        // The saves it replaced are kept.
        let view = st.saves.view.clone().unwrap().1.unwrap();
        assert!(view.backups.iter().any(|b| b.kind == Kind::BeforeRestore));
    }
}
