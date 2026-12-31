//! The save-backups thread: one named thread does every backup, restore, look and list check in
//! turn (so a backup and a restore never run at once), and reports back over a channel.
//! Started on the first job.

use super::archive::{self, Kind};
use super::changes::{AllSeen, Seen};
use super::emu::{foldercard, users, whole};
use super::find::known::{self, Judged, Lists};
use super::find::{self, Env, GameInfo};
use super::learn::look as learn;
use super::manifest::{self, Checked, Manifest, Meta};
use super::restore::{self, Recovered, Restored};
use super::store::{self, Backup, Limits, Tidy};
use super::walk::Unread;
use crate::model::GameId;
use crate::saves::CloudSource;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

pub mod one_game;
pub mod pcs;

/// After a game closes, its saves are read this long after (the game or Steam may still be
/// writing them).
const AFTER_PLAY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// A backup is not started when it would leave less than this free on the backup folder's drive.
pub const KEEP_FREE: u64 = 1024 * 1024 * 1024;

/// The file, beside the restore's own notes, that says which backup each game was last restored from.
const RESTORED: &str = "last-restored.json";
/// When a backup of each game was last put back by the player ([`Ctx::by_hand`]).
const BY_HAND: &str = "restored-by-hand.json";

/// The settings one job runs with.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub folder: PathBuf,
    /// The player chose it: only they have it made (`away`).
    pub chosen: bool,
    /// As they are when the job is done: the player may change them while it waits or runs.
    pub limits: Arc<Mutex<Limits>>,
    pub paths: crate::config::Paths,
    pub scan: crate::config::ScanConfig,
    /// Save backups are on: the save-location list may be checked (when due).
    pub online: bool,
    /// The cloud sources whose games are backed up with the others too.
    pub cloud_backed: Vec<crate::saves::CloudSource>,
    /// A restore's, while it is done.
    pub turn: Option<Arc<super::turn::Restore>>,
}

impl Ctx {
    fn journal_dir(&self) -> PathBuf {
        self.paths.data_dir.join("save-backups")
    }
    /// The backup folder isn't there now: which.
    fn away(&self) -> Option<PathBuf> {
        (self.chosen && super::away::is_away(&self.paths.data_dir, &self.folder)).then(|| self.folder.clone())
    }
    /// There are backups in the folder.
    fn note_folder(&self) {
        if self.chosen {
            super::away::note(&self.paths.data_dir, &self.folder);
        }
    }
    /// Bring the backup folder within the limits. `stay` is kept whatever they say, and so is the
    /// backup each game was last restored from: a player who spoils the save once more goes back
    /// to it. `m`: the list.
    fn tidy(&self, m: Option<&Manifest>, stay: &[PathBuf]) -> Tidy {
        // (Not while only some of the backups are there.)
        let coming = moving::unfinished(&self.journal_dir()).is_some_and(|way| way.to == self.folder);
        if coming || self.away().is_some() {
            return Tidy::default();
        }
        let mut limits = self.limits.lock().clone();
        limits.wanted.extend(self.last_restored().values().map(|p| self.folder.join(p)));
        // (A restore that was interrupted isn't finished yet: what it needs may be among them.)
        if restore::unfinished(&self.journal_dir(), &HashSet::new()) {
            limits.from_pcs = None;
        }
        store::enforce(&self.folder, m, &limits, stay, now())
    }
    /// By game (`GameRef::key`): the backup last restored, by its path in the backup folder.
    fn last_restored(&self) -> BTreeMap<String, PathBuf> {
        let Ok(bytes) = std::fs::read(self.journal_dir().join(RESTORED)) else { return BTreeMap::new() };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            log::warn!("which backups were last restored can't be read: {e}");
            BTreeMap::new()
        })
    }
    fn remember_restored(&self, game: &archive::GameRef, backup: &Path) {
        let Ok(rel) = backup.strip_prefix(&self.folder) else { return };
        let mut all = self.last_restored();
        if all.insert(game.key(), rel.into()).as_deref() == Some(rel) {
            return;
        }
        let bytes = serde_json::to_vec_pretty(&all).unwrap_or_default();
        if let Err(e) = crate::fsutil::write_atomic(&self.journal_dir().join(RESTORED), &bytes) {
            log::warn!("which backup was restored couldn't be noted: {e}");
        }
    }
    /// By game: when the player last put a backup of it back. Its saves may be older ones since, which another of
    /// their PCs has to know.
    fn by_hand(&self) -> BTreeMap<String, i64> {
        std::fs::read(self.journal_dir().join(BY_HAND))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    /// When a backup of `game` was. A list that is there but can't be read counts as a time of its own: then the
    /// other PC asks once.
    fn put_back_at(&self, game: &archive::GameRef) -> Option<i64> {
        let all: BTreeMap<String, i64> = match std::fs::read(self.journal_dir().join(BY_HAND)) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(all) => all,
                Err(_) => return Some(-1),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => return Some(-1),
        };
        all.get(&game.key()).copied()
    }
    fn note_by_hand(&self, game: &archive::GameRef, now: i64) {
        let mut all = self.by_hand();
        // (Another time than the last, also when the clock was set back.)
        let last = all.get(&game.key()).copied();
        all.insert(game.key(), if last == Some(now) { now + 1 } else { now });
        let bytes = serde_json::to_vec_pretty(&all).unwrap_or_default();
        if let Err(e) = crate::fsutil::write_atomic(&self.journal_dir().join(BY_HAND), &bytes) {
            log::warn!("that a backup was put back couldn't be noted: {e}");
        }
    }
    fn never(&self) -> Vec<PathBuf> {
        // (Not the whole backup folder: a player may have chosen one with saves in it.)
        let mut never = store::game_dirs(&self.folder);
        never.extend([&self.paths.data_dir, &self.paths.config_dir, &self.paths.cache_dir].map(PathBuf::clone));
        never
    }
    /// This computer's folders, as the backups see them.
    pub fn env(&self) -> Env {
        let cfg = crate::config::Config { scan: self.scan.clone(), ..Default::default() };
        let mut ctx = crate::scan::ScanContext::from_config(&cfg);
        // Lodestar's own idea of home (a test's home in tests).
        ctx.home = self.paths.home.clone();
        let roots = crate::scan::steam::find_roots(&ctx).into_iter().map(|r| r.path).collect();
        let mut env = Env::detect(&ctx.home, roots, self.never());
        env.backups = Some(self.folder.clone());
        env.chosen = self.chosen;
        env.data = self.paths.data_dir.clone();
        // Epic's own launcher, also where the player said it is (Settings → Libraries).
        for d in crate::scan::epic_launcher::data_dirs(&ctx) {
            if !env.epic.contains(&d) {
                env.epic.push(d);
            }
        }
        env
    }
}

#[derive(Clone, Debug)]
pub enum Job {
    Backup {
        games: Vec<GameInfo>,
        kind: Kind,
        /// The player backs up this one game by hand: a game whose store's cloud keeps its saves
        /// is backed up too.
        by_hand: bool,
    },
    Restore {
        game: GameInfo,
        backup: PathBuf,
        /// The folders the player was asked about and agreed to (`aim::Offer`).
        agreed: Vec<PathBuf>,
    },
    /// One game's saves out of a memory card's backup, back on the card.
    OneGame(Box<one_game::Ask>),
    /// The player removes this backup.
    Remove(Box<Backup>),
    /// The backup folder was changed: are there backups in the one before?
    Earlier(moving::Way),
    /// They are moved to the new one, as far as nothing else waits.
    Move(Box<moving::Move>),
    /// A game's save folders and backups (the Save backups dialog / menu).
    Look { game: GameInfo },
    /// Which of these games' saves (by key) changed since they were last looked at in full, by their
    /// files' sizes and times (`changes`): those backed up when their saves change.
    Changes { keys: Vec<String> },
    /// Whether the saves of the game on the open game page are still as they were (`View::seen`).
    Differs { id: GameId, seen: Seen },
    /// What the backups use in all.
    /// `own`: the player's own folders, by game key.
    Totals { own: std::collections::BTreeMap<String, Vec<PathBuf>> },
    /// What the folders the player added to these games are: known to hold their saves or not, for the marks.
    Judge { games: Vec<GameInfo> },
    /// How many of these games each cloud source keeps the saves of (Settings).
    CloudCounts { games: Vec<GameInfo> },
    /// Which of these games a backup of many games leaves out, and why (the Save backups page). `all`: these
    /// are all there are, not some that changed.
    Survey { games: Vec<GameInfo>, all: bool },
    /// What a backup holds (the Save backups page): from its index, nothing unpacked.
    Contents { backup: PathBuf },
    /// The player chose this folder for the backups (`store::folder_in`), or to start again in it (`again`):
    /// it is made.
    Folder { dir: PathBuf, again: bool },
    /// How many saves here are newer than a backup's and not in it: a restore leaves them there.
    Newer { game: GameInfo, backup: PathBuf },
    /// What a restore of these backups (one for each game) asks about first.
    Offers { games: Vec<GameInfo>, backups: Vec<PathBuf> },
    /// Whether what is kept under these games' numbers is theirs (`number`), and nothing else.
    Numbers { games: Vec<GameInfo> },
    /// Check the save-location list (`force`: "Check now").
    CheckList { force: bool },
    /// Finish an interrupted restore, tidy half-written backups.
    Recover,
    /// An interrupted restore is still to be finished: its drive may be back, or the game closed. (Every job
    /// does that first; this one does nothing else.) `but`: the journals of those that can't be, by
    /// [`restore::Recovered::stuck`].
    Finish { but: HashSet<PathBuf> },
    /// A game whose saves aren't known was played: which folders changed (nothing is reported).
    Learn(Box<learn::Play>),
    /// A play of a game (all its entries) ended: what changes in its folders until then is its own.
    LearnEnd { games: Vec<super::archive::GameRef>, until: i64 },
    /// What the itch app's prefix has of a game's saves. `fetch`: get the save-location list first when there is
    /// none.
    ItchLook { ways: bring::Ways, fetch: bool },
    /// Copy them to the prefix Lodestar runs the game in, which `launch` makes.
    ItchCopy { ways: bring::Ways, launch: crate::model::LaunchSpec },
    /// It starts again: whether the folders noticed have changed since.
    LearnStart { game: super::archive::GameRef, now: i64 },
    /// A game's saves go to another of the player's PCs, or come from one.
    ForPc(Box<pcs::Ask>),
}

impl Job {
    /// The games it is about.
    pub fn games_mut(&mut self) -> &mut [GameInfo] {
        match self {
            Job::Backup { games, .. }
            | Job::Judge { games }
            | Job::CloudCounts { games }
            | Job::Survey { games, .. }
            | Job::Numbers { games }
            | Job::Offers { games, .. } => games,
            Job::Restore { game, .. } | Job::Look { game } | Job::Newer { game, .. } => std::slice::from_mut(game),
            Job::ForPc(ask) => std::slice::from_mut(&mut ask.game),
            Job::OneGame(ask) => std::slice::from_mut(&mut ask.card),
            Job::Totals { .. }
            | Job::Remove(_)
            | Job::Earlier(_)
            | Job::Move(_)
            | Job::Contents { .. }
            | Job::CheckList { .. }
            | Job::Recover
            | Job::Finish { .. }
            | Job::Folder { .. }
            | Job::Changes { .. }
            | Job::Differs { .. } => &mut [],
            Job::ItchLook { ways, .. } | Job::ItchCopy { ways, .. } => &mut ways.games[..],
            // (Never of emulated games.)
            Job::Learn(_) | Job::LearnEnd { .. } | Job::LearnStart { .. } => &mut [],
        }
    }
}

/// How one game's backup went.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// A new backup (its zip size).
    Made(u64),
    /// … of the game's settings alone: no saves of it were found.
    Settings(u64),
    /// The saves are the same as the newest backup: none made.
    Same,
    /// No saves found (`why`: the list doesn't know the game, its prefix wasn't found, or
    /// nothing is at its save paths).
    NoSaves {
        known: bool,
        why: super::report::Why,
    },
    /// Left out: this store's cloud keeps its saves (the list's name for it), and the source the
    /// player may back up anyway.
    Cloud(&'static str, crate::saves::CloudSource),
    /// Left out: an online game, its progress is on its servers.
    Online,
    Failed(String),
    /// A save file changed while it was read (the game still writing): tried once more, then
    /// reported as failed.
    Changing(String),
}

/// What a restore of `backup`, one of several games', asks about or says first.
#[derive(Clone, Debug)]
pub struct Offered {
    pub id: GameId,
    pub backup: PathBuf,
    /// The folders to ask about.
    pub offers: Vec<super::aim::Offer>,
    /// The saves in two places.
    pub two: Vec<super::aim::Two>,
    /// Of its emulator: the users whose saves it changes, and saves with another file name here.
    pub said: Vec<String>,
}

/// A game's save folders as the dialog shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

impl View {
    /// The store whose cloud keeps the saves found, when a backup of many games leaves the game
    /// out (`backed`: the sources the player backs up anyway; `own`: the player added a folder).
    /// Never with no saves found: those games are said to have none.
    pub fn left_out(&self, backed: &[CloudSource], own: bool) -> Option<&'static str> {
        let chosen = |c: &str| CloudSource::of(c, self.cloud_heroic).is_none_or(|s| backed.contains(&s));
        self.cloud.filter(|c| !chosen(c) && !own && !self.folders.is_empty())
    }
}

/// What Look found.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// How the saves were, to tell when they change while the page is open.
    pub seen: Seen,
    pub folders: Vec<Folder>,
    pub backups: Vec<Backup>,
    /// The list knows the game.
    pub known: bool,
    /// The store whose cloud keeps its saves too.
    pub cloud: Option<&'static str>,
    /// … synced by Heroic (when the game starts, with no question).
    pub cloud_heroic: bool,
    /// The store whose cloud keeps some of its saves (not all: it is backed up with the others).
    pub cloud_partly: Option<&'static str>,
    pub prefix: Option<PathBuf>,
    /// The player's own folders that have no files.
    pub own_missing: Vec<PathBuf>,
    /// Those in another Wine prefix than the game's, whose place in its own has saves too.
    pub own_before: Vec<PathBuf>,
    /// The folders were found in the game's own prefix (the list had nothing there).
    pub guessed: bool,
    /// Folders were found by the game's number (`find::numbered`).
    pub by_number: bool,
    /// … and those that may hold its saves but weren't taken.
    pub passed: Vec<(PathBuf, find::numbered::Passed)>,
    /// Save folders left to another copy of the game.
    pub theirs: Vec<(PathBuf, find::copies::Whose)>,
    /// The game has a Wine prefix other games use too: nothing is guessed in it.
    pub prefix_shared: bool,
    /// Links and special files skipped.
    pub skipped: usize,
    /// The list was there to look in.
    pub have_list: bool,
    /// Another Lodestar was busy with save backups: nothing was looked at.
    pub locked: bool,
    /// The backup folder isn't there now: nothing is known of its backups.
    pub away: bool,
    /// What was found is only what the game came with: no saves yet (`Located::shipped`).
    pub shipped: bool,
    /// Its progress, or part of it, is in the Windows registry.
    pub registry: Option<find::InRegistry>,
    /// Whether the saves found differ from its newest backup's (None: no backup, or no saves).
    pub changed: Option<bool>,
    /// … or that can't be told, as it isn't known where that backup's folders are now.
    pub untold: bool,
    /// The backup that holds the saves as they are here, by when it was made: not always the newest
    /// (after an earlier one was put back).
    pub held: Option<i64>,
    /// Nothing was found, and a folder or file the player left out is there (and its newest backup
    /// has no saves that were elsewhere).
    pub left_out: bool,
    /// Its newest backup (of its saves, when any is) has files that aren't here now, those in folders
    /// left out since aside.
    pub gone: bool,
    /// Only settings were found, no saves (`Located::only_settings`).
    pub only_settings: bool,
    /// An emulated game: why Lodestar can't tell where its emulator saves.
    pub unplaced: Option<super::emu::Unplaced>,
    /// … and how the player can add its saves.
    pub hint: Option<super::emu::added::Hint>,
    /// Those of [`View::own_missing`] that aren't one game's save folder, and what to say.
    pub not_its: Vec<(PathBuf, String)>,
    /// … and how many files were left out: too large, or not saves.
    pub refused: usize,
    /// Its folders that can't be read, or be backed up whole: what is in them isn't backed up.
    pub unread: Vec<Unread>,
    /// … and what else to know of its saves.
    pub emulated: Vec<String>,
    /// What the folders the player added are, and which those were (None: there is none).
    pub judged: Option<Box<(Vec<PathBuf>, Judged)>>,
    /// … and what each holds.
    pub holds: Vec<(PathBuf, known::Holds)>,
}

/// What a restore of a backup leaves as it is, for the question before it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Beside {
    /// How many saves here are newer than the backup and not in it.
    pub count: usize,
    /// The backup's folders that won't be put back, and why.
    pub left: Vec<(PathBuf, super::aim::Why)>,
    /// Its folders Lodestar doesn't know as the game's here: put back, and added to its save folders,
    /// with the player's yes.
    pub offers: Vec<super::aim::Offer>,
    /// Where the game has saves in another folder too.
    pub two: Vec<super::aim::Two>,
    /// What else to know of an emulated game's saves ([`super::emu::Saves::restore_notes`]).
    pub emulated: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub bytes: u64,
    pub backups: usize,
    pub games: usize,
    /// By game (`GameRef::key`): how many backups, and when the newest was made.
    pub per_game: std::collections::HashMap<String, (usize, i64)>,
    /// The games whose backups have only their settings.
    pub settings: HashSet<String>,
    /// Every game's backups, each newest first (the Save backups page).
    pub all: Vec<Vec<store::Backup>>,
    /// The backup folder isn't there now: nothing is known of its backups.
    pub away: Option<PathBuf>,
}

impl Totals {
    /// The copies made when saves came from another PC: how many, and their size.
    pub fn of_other_pcs(&self) -> (usize, u64) {
        let theirs = self.all.iter().flatten().filter(|b| b.may_go);
        theirs.fold((0, 0), |(n, bytes), b| (n + 1, bytes + b.size))
    }
}

/// The backup folder isn't there now, and what a backup didn't get to for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Away {
    pub folder: PathBuf,
    pub games: Vec<(GameId, String)>,
    /// They were just played, and have saves to back up once it is back: not a game whose store's cloud keeps
    /// them, or without any.
    pub later: bool,
}

#[derive(Clone, Debug)]
pub enum Done {
    Progress {
        done: usize,
        total: usize,
        name: String,
    },
    BackedUp {
        kind: Kind,
        results: Vec<(GameId, String, Outcome)>,
        /// The games whose emulator was still open then: it may hold a newer save in memory.
        open: Vec<GameId>,
        /// The folders of a game's saves that couldn't be read: what is in them isn't backed up.
        unread: Vec<(GameId, Vec<Unread>)>,
        tidy: Tidy,
        away: Option<Away>,
    },
    /// [`Job::Judge`]: what each game's folders, these, are. `all`: nothing else was asked for meanwhile, which
    /// leaves the rest for later.
    Judged {
        found: Vec<(GameId, Vec<PathBuf>, Judged)>,
        all: bool,
    },
    /// The folder the player picked, and the one for the backups; Err: it can't be made.
    Folder(Result<(PathBuf, PathBuf), String>),
    Restored {
        id: GameId,
        name: String,
        result: Result<Restored, String>,
        /// The folders agreed to that it put saves in: the game's from now on.
        added: Vec<PathBuf>,
        /// It was refused as the game has to be started once first (`restore::Error::StartFirst`).
        start_first: bool,
        tidy: Tidy,
    },
    /// [`Job::Remove`]; Err: it is still there, and why.
    Removed {
        backup: Box<Backup>,
        result: Result<(), String>,
    },
    /// [`Job::Earlier`]: how many, and their size.
    Earlier {
        way: moving::Way,
        found: Option<(usize, u64)>,
    },
    /// [`Job::Move`]: so many of so many are in the new folder; and how it ended for now.
    Moving(usize, usize),
    Moved(Box<moving::Move>, moving::End),
    Looked {
        id: GameId,
        view: View,
        /// Asked for by a `Job::Look` (else it follows a restore).
        asked: bool,
    },
    Totals(Totals),
    /// By cloud source, the games whose saves it keeps (none left out: only sources with games).
    CloudCounts(Vec<(CloudSource, usize)>),
    /// The games a backup of many games leaves out, with why (`Outcome::Cloud` / `NoSaves`). `of`: only these
    /// were looked at.
    Survey {
        found: Vec<(GameId, String, Outcome)>,
        of: Option<Vec<GameId>>,
    },
    /// What a backup holds, or why it couldn't be read.
    Contents {
        backup: PathBuf,
        holds: Result<super::contents::Holds, String>,
    },
    Newer {
        id: GameId,
        backup: PathBuf,
        found: Beside,
    },
    /// `asked`: every backup looked at.
    Offers {
        asked: Vec<(GameId, PathBuf)>,
        found: Vec<Offered>,
    },
    /// Whose what is kept under a game's number is (None: nothing to note).
    Number {
        id: GameId,
        found: Option<super::number::Found>,
    },
    ItchLooked {
        id: GameId,
        found: bring::ItchSaves,
    },
    /// How many files were copied, or why none.
    ItchCopied {
        id: GameId,
        result: Result<usize, String>,
    },
    /// [`Job::Learn`] made way for something else.
    NotLearned(Box<learn::Play>),
    /// The games whose saves changed ([`Job::Changes`]), by key.
    Changes(Vec<String>),
    /// [`Job::Differs`].
    Differs {
        id: GameId,
        yes: bool,
        away: bool,
    },
    ListChecked {
        checked: Checked,
        meta: Meta,
    },
    Recovered(Recovered),
    /// An interrupted restore is being finished from now on, or no longer ([`Worker::finishing`]).
    Finishing(bool),
    /// The job queue is empty, after this many jobs in all.
    Idle(u64),
}

pub struct Worker {
    tx: Sender<(Ctx, Job)>,
    pub rx: Receiver<Done>,
    /// Games Lodestar is launching or running (kept up to date by the UI thread).
    pub running: Arc<Mutex<HashSet<GameId>>>,
    /// A restore that was cut off is being finished right now.
    pub finishing: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(repaint: impl Fn() + Send + Sync + 'static) -> Worker {
        let (tx, jobs) = unbounded::<(Ctx, Job)>();
        let (out, rx) = unbounded();
        let running: Arc<Mutex<HashSet<GameId>>> = Default::default();
        let run = running.clone();
        let finishing: Arc<AtomicBool> = Default::default();
        let finishes = finishing.clone();
        let spawned = std::thread::Builder::new().name("save-backups".into()).spawn(move || {
            let mut list: Option<(PathBuf, Manifest)> = None;
            let mut done = 0;
            while let Ok((ctx, job)) = jobs.recv() {
                let send = |d: Done| {
                    // (Known at once, not when the window looks next.)
                    if let Done::Finishing(on) = d {
                        finishes.store(on, SeqCst);
                    } else {
                        let _ = out.send(d);
                    }
                    repaint();
                };
                let waits = matches!(job, Job::Backup { kind: Kind::Timed, .. } | Job::Changes { .. } | Job::Learn(_));
                if waits || matches!(job, Job::Move(_)) {
                    // On a thread of its own: one that was made to give way can't be hurried again.
                    std::thread::scope(|s| {
                        s.spawn(|| {
                            give_way();
                            do_job(&ctx, job, &mut list, &run, &send, &|| !jobs.is_empty());
                        });
                    });
                } else {
                    do_job(&ctx, job, &mut list, &run, &send, &|| false);
                }
                done += 1;
                if jobs.is_empty() {
                    send(Done::Idle(done));
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("couldn't start the save-backups thread: {e}");
        }
        Worker { tx, rx, running, finishing }
    }

    pub fn send(&self, ctx: Ctx, job: Job) {
        let _ = self.tx.send((ctx, job));
    }
}

/// This thread works only while nothing else wants the processor or the drive.
pub(crate) fn give_way() {
    /// `ioprio_set`: this thread; the idle class.
    const WHO_PROCESS: libc::c_int = 1;
    const IDLE: libc::c_int = 3 << 13;
    // SAFETY: both calls take plain numbers and change only the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0, IDLE);
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The cached list for `cache_dir`, loaded once.
fn the_list<'a>(ctx: &Ctx, list: &'a mut Option<(PathBuf, Manifest)>) -> Option<&'a Manifest> {
    let dir = &ctx.paths.cache_dir;
    if list.as_ref().is_none_or(|(d, _)| d != dir) {
        *list = manifest::load(dir).map(|m| (dir.clone(), m));
    }
    list.as_ref().map(|(_, m)| m)
}

/// The save-backups lock (`<data>/save-backups/lock`): held for every job that reads or writes
/// saves or backups, so a second Lodestar never works on them at the same time. Released when
/// dropped.
struct Lock {
    _file: std::fs::File,
}

/// How long a job waits for another Lodestar's.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

fn lock(dir: &Path) -> Option<Lock> {
    use std::os::fd::AsRawFd;
    let _ = std::fs::create_dir_all(dir);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("lock")).ok()?;
    let start = std::time::Instant::now();
    loop {
        // SAFETY: flock on a file this function owns.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Some(Lock { _file: f });
        }
        if start.elapsed() > LOCK_WAIT {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// How long a backup after playing waits for the emulator to close: it writes the save as it does.
const EMULATOR_CLOSES: std::time::Duration = std::time::Duration::from_secs(10);

/// The game's emulator is open, also when Lodestar didn't start it: it holds the saves in memory
/// and writes them when it closes.
/// `last`: the answer for the game before, kept for a moment (a library may have thousands).
fn emulator_open(g: &GameInfo, home: &Path, last: &mut Option<(Vec<PathBuf>, bool, std::time::Instant)>) -> bool {
    let Some(e) = &g.emu else { return false };
    let saves = e.saves(&g.own);
    let named = Watch::named(&saves, home);
    let dirs = saves.programs;
    if let Some((of, open, at)) = last
        && *of == dirs
        && at.elapsed().as_millis() < 900
    {
        return *open;
    }
    let w = Watch { dirs, named, ..Default::default() };
    let open = !(w.dirs.is_empty() && w.named.is_none()) && process_in(Path::new("/proc"), &w).is_some();
    *last = Some((w.dirs, open, std::time::Instant::now()));
    open
}

pub mod bring;
pub mod moving;
mod remove;

const LOCKED: &str = "another Lodestar is busy with save backups; try again in a moment";

/// Err(why) while a game Lodestar runs, or anything that may write saves in `roots` (see
/// [`process_in`]).
fn busy_check(running: &Mutex<HashSet<GameId>>, w: &Watch) -> Result<(), String> {
    if !running.lock().is_empty() {
        return Err("Close the game that is running first: saves are never restored while a game runs.".into());
    }
    if let Some(name) = process_in(Path::new("/proc"), w) {
        return Err(format!(
            "Something that may write these saves is running ({name}). Close it first: saves are never restored \
             while it runs."
        ));
    }
    Ok(())
}

/// `asked`: another job waits (a timed backup of many games then leaves the rest for later).
fn do_job(
    ctx: &Ctx,
    mut job: Job,
    list: &mut Option<(PathBuf, Manifest)>,
    running: &Mutex<HashSet<GameId>>,
    send: &dyn Fn(Done),
    asked: &dyn Fn() -> bool,
) {
    let needs_lock = !matches!(
        job,
        Job::Totals { .. }
            | Job::CheckList { .. }
            | Job::Judge { .. }
            | Job::CloudCounts { .. }
            | Job::Survey { .. }
            | Job::Contents { .. }
            | Job::Folder { .. }
            | Job::Earlier(_)
            | Job::Newer { .. }
            | Job::Offers { .. }
            | Job::Numbers { .. }
            | Job::Changes { .. }
            | Job::Differs { .. }
    );
    let _lock = if needs_lock {
        match lock(&ctx.journal_dir()) {
            Some(l) => Some(l),
            None => {
                refuse(job, send);
                return;
            }
        }
    } else {
        None
    };
    // An interrupted restore is settled before anything else reads or writes saves (never while
    // anything may write them): not as a game starts, which may not be seen running yet.
    if needs_lock && !matches!(job, Job::LearnStart { .. }) {
        let idle = |w: &restore::Watched| {
            let mut watch = Watch::of(&w.roots, w.dirs.clone(), w.steam_appid, &ctx.paths.home);
            watch.named = Named::of(w.names.clone(), &ctx.paths.home);
            busy_check(running, &watch)
        };
        let dir = ctx.journal_dir();
        let but = if let Job::Finish { but } = &job { but.clone() } else { HashSet::new() };
        let due = restore::unfinished(&dir, &but);
        if due {
            send(Done::Finishing(true));
        }
        for r in restore::recover_all(&dir, &but, &idle) {
            send(Done::Recovered(r));
        }
        if due {
            send(Done::Finishing(false));
        }
        one_game::clean(&dir);
    }
    // A start that goes ahead of a restore is noted from here on, before the backup folder is looked at: that may hang.
    let restores = match &job {
        Job::Restore { game, .. } => Some(game),
        Job::OneGame(ask) => Some(&ask.card),
        _ => None,
    };
    let mut its = None;
    if let Some(game) = restores {
        let Some(turn) = super::turn::restoring(&ctx.journal_dir()) else {
            return send(not_restored(game, format!("{} Nothing was changed.", super::turn::PLAYED)));
        };
        its = Some(Ctx { turn: Some(Arc::new(turn)), ..ctx.clone() });
    }
    let ctx = its.as_ref().unwrap_or(ctx);
    // Before anything is read, written or restored under a game's number: whether it is its own.
    if job.games_mut().iter().any(|g| g.number.is_some()) {
        let m = the_list(ctx, list);
        let away = ctx.away().is_some();
        for g in job.games_mut() {
            if g.number.is_some() {
                let found = super::number::settle(g, &ctx.folder, m);
                // (The limits after this job go by it already.)
                ctx.limits.lock().split.extend(g.split.clone());
                // (A backup folder that isn't there now says nothing.)
                if !away && (found.is_some() || ctx.folder.is_dir()) {
                    send(Done::Number { id: g.id, found });
                }
            }
        }
    }
    match job {
        Job::Numbers { .. } => {}
        Job::ForPc(ask) => pcs::answer(ctx, *ask, list, running),
        Job::ItchLook { ways, fetch } => {
            let found = bring::caught(|| {
                if fetch && the_list(ctx, list).is_none() {
                    manifest::refresh(&ctx.paths.cache_dir, &manifest::Http, now(), false);
                }
                let to = ways.games[1].launch_prefix.as_ref();
                let unsettled = to.is_some_and(|p| restore::unfinished_in(&ctx.journal_dir(), p));
                bring::ItchSaves { unsettled, ..bring::look(&ways, &ctx.env(), the_list(ctx, list)) }
            });
            let found = found.unwrap_or(bring::ItchSaves { unsettled: true, ..Default::default() });
            send(Done::ItchLooked { id: ways.games[0].id, found });
        }
        Job::ItchCopy { ways, launch } => {
            let make = &crate::launch::itch::make_prefix;
            let result = bring::caught(|| bring::copy(ctx, &ways, &launch, make, the_list(ctx, list), running));
            let result = result.unwrap_or_else(|| Err("something went wrong in Lodestar".into()));
            send(Done::ItchCopied { id: ways.games[0].id, result });
        }
        Job::Changes { keys } => {
            let dir = ctx.journal_dir();
            let mut all = AllSeen::load(&dir);
            let had = all.0.len();
            // (Tests don't wait for what they just wrote to settle.)
            let settles = if cfg!(test) { 0 } else { super::changes::SETTLES };
            let changed = all.look(&keys, now(), settles, &|| asked() || !running.lock().is_empty());
            if all.0.len() != had {
                all.save(&dir);
            }
            send(Done::Changes(changed));
        }
        Job::Differs { id, seen } => {
            send(Done::Differs { id, yes: seen.differs(), away: ctx.away().is_some() });
        }
        Job::Folder { dir, again } => {
            let to = if again { dir.clone() } else { store::folder_in(&dir) };
            let made = super::away::make(&ctx.paths.data_dir, &to);
            moving::put_names_back(&to);
            send(Done::Folder(made.map(|()| (dir, to)).map_err(|e| e.to_string())));
        }
        Job::Remove(backup) => {
            let result = remove::remove(ctx, &backup);
            send(Done::Removed { backup, result });
        }
        Job::Earlier(mut way) => {
            let found = moving::earlier(ctx, &mut way);
            send(Done::Earlier { way, found });
        }
        Job::Move(mut m) => {
            let end = moving::run(ctx, &mut m, running, asked, &|done, of| send(Done::Moving(done, of)));
            send(Done::Moved(m, end));
        }
        Job::Recover => {
            store::clean_parts(&ctx.folder);
            moving::put_names_back(&ctx.folder);
        }
        Job::Finish { .. } => {}
        Job::CheckList { force } => {
            let checked = manifest::refresh(&ctx.paths.cache_dir, &manifest::Http, now(), force);
            if matches!(checked, Checked::Updated(_)) {
                *list = None;
            }
            send(Done::ListChecked { checked, meta: manifest::read_meta(&ctx.paths.cache_dir) });
        }
        Job::Learn(play) => {
            let mut env = ctx.env();
            env.read_steam_cloud(play.game.steam_appid);
            // A game started, or the player asked for something: not this time.
            let stopped = std::cell::Cell::new(false);
            let stop = || {
                let now = asked() || !running.lock().is_empty();
                stopped.set(stopped.get() || now);
                now
            };
            // Without the list, a game it knows would look like one it doesn't.
            let Some(m) = the_list(ctx, list) else { return };
            match learn::after_play(&play, &env, m, &ctx.journal_dir(), &stop) {
                // Not which folders.
                Some(n) => log::info!("save backups: {}: {n} folders may hold its saves", play.game.game.name),
                None if stopped.get() => send(Done::NotLearned(play)),
                None => {}
            }
        }
        Job::LearnEnd { games, until } => {
            let keys: Vec<String> = games.iter().map(archive::GameRef::key).collect();
            learn::play_ended(&keys, until, &ctx.journal_dir());
        }
        Job::LearnStart { game, now } => learn::before_play(&game.key(), now, &ctx.journal_dir()),
        Job::Totals { own } => {
            let away = ctx.away();
            if away.is_some() {
                send(Done::Totals(Totals { away, ..Totals::default() }));
                return;
            }
            let split = ctx.limits.lock().split.clone();
            let t = totals(&ctx.folder, &split, &own, the_list(ctx, list));
            if t.backups > 0 {
                ctx.note_folder();
            }
            send(Done::Totals(t));
        }
        Job::Judge { games } => {
            let mut env = ctx.env();
            env.read_steam_cloud(games.iter().filter_map(|g| g.steam_appid));
            let m = the_list(ctx, list);
            let (mut found, mut all) = (vec![], true);
            for mut g in games {
                // (What the player asked for meanwhile goes first; the rest is asked for again.)
                if asked() {
                    all = false;
                    break;
                }
                let busy = !running.lock().is_empty();
                g.check.iter_mut().for_each(|c| c.busy |= busy);
                if let Some(judged) = judge(&g, &env, m, &ctx.folder) {
                    found.push((g.id, g.own, judged));
                }
            }
            send(Done::Judged { found, all });
        }
        Job::CloudCounts { games } => {
            let mut env = ctx.env();
            env.read_steam_cloud(games.iter().filter_map(|g| g.steam_appid));
            send(Done::CloudCounts(cloud_counts(&games, &env, the_list(ctx, list))));
        }
        Job::Survey { games, all } => {
            let mut env = ctx.env();
            env.read_steam_cloud(games.iter().filter_map(|g| g.steam_appid));
            let found = survey(&games, &env, the_list(ctx, list), &ctx.cloud_backed);
            send(Done::Survey { found, of: (!all).then(|| games.iter().map(|g| g.id).collect()) });
        }
        Job::Contents { backup } => {
            // Only a backup in the backup folder (a zip's index, nothing unpacked): no `..` that
            // would climb out of it, and only a zip.
            let plain = !backup.components().any(|c| c == std::path::Component::ParentDir);
            let zip = backup.extension().is_some_and(|e| e == "zip");
            let holds = if plain && zip && backup.starts_with(&ctx.folder) {
                archive::read_index(&backup).map(|i| super::contents::of(&i)).map_err(|e| e.to_string())
            } else {
                Err("not in the backup folder".to_string())
            };
            send(Done::Contents { backup, holds });
        }
        Job::Newer { game, backup } => {
            let mut env = ctx.env();
            env.read_steam_cloud(game.steam_appid);
            let m = the_list(ctx, list);
            let mut found = Beside::default();
            if let Ok(idx) = archive::read_index(&backup) {
                let (game, aim) = with_offers(game.clone(), &env, m, &idx);
                let super::aim::Aim { roots, left, offers, two, places } = aim;
                found.offers = offers;
                let twins = match (&places.emu, &roots) {
                    (Some(e), Ok(at)) => super::emu::twins::of(e, &backup, &idx, at, &left, &game.off),
                    _ => Default::default(),
                };
                found.count = newer_beside(&game, &env, m, &backup, &twins.away);
                if let Ok(roots) = roots {
                    found.emulated = places.emu.iter().flat_map(|e| e.restore_notes()).collect();
                    if !idx.whole.is_empty() {
                        found.emulated.push(WHOLE_FOLDER.into());
                        let of = |e| users::stay(e, &idx, &roots, &game.off, &env.home);
                        found.emulated.extend(places.emu.as_ref().and_then(of));
                    }
                    found.emulated.extend(users_said(&places, &idx, &roots, &game.off));
                    found.emulated.extend(twins.said);
                    found.emulated.extend(shared_note(&game, idx, roots, &left));
                    found.two = two;
                    found.left = left.into_iter().map(|l| (l.at, l.why)).collect();
                }
            }
            send(Done::Newer { id: game.id, backup, found });
        }
        Job::Offers { games, backups } => {
            let env = ctx.env();
            let m = the_list(ctx, list);
            let of = |(g, b): (GameInfo, PathBuf)| {
                let idx = archive::read_index(&b).ok()?;
                let (g, aim) = with_offers(g, &env, m, &idx);
                let (two, mut said) = match &aim.roots {
                    Ok(roots) => (aim.two, users_said(&aim.places, &idx, roots, &g.off)),
                    Err(_) => Default::default(),
                };
                if let (Some(e), Ok(at)) = (&aim.places.emu, &aim.roots) {
                    said.extend(super::emu::twins::of(e, &b, &idx, at, &aim.left, &g.off).said);
                }
                let offered = Offered { id: g.id, backup: b, offers: aim.offers, two, said };
                (!offered.offers.is_empty() || !offered.two.is_empty() || !offered.said.is_empty()).then_some(offered)
            };
            let asked = games.iter().map(|g| g.id).zip(backups.iter().cloned()).collect();
            send(Done::Offers { asked, found: games.into_iter().zip(backups).filter_map(of).collect() });
        }
        Job::Look { mut game } => {
            // (No folder is said to be wrong while a game runs, and one may have started since.)
            game.check.iter_mut().for_each(|c| c.busy |= !running.lock().is_empty());
            let mut env = ctx.env();
            env.read_steam_cloud(game.steam_appid);
            let have_list = the_list(ctx, list).is_some();
            let mut view = look(&game, &env, the_list(ctx, list), &ctx.folder, have_list);
            view.away = ctx.away().is_some();
            send(Done::Looked { id: game.id, view, asked: true });
        }
        Job::Backup { games, kind, by_hand } => {
            if ctx.online
                && let Checked::Updated(_) = manifest::refresh(&ctx.paths.cache_dir, &manifest::Http, now(), false)
            {
                *list = None;
            }
            if kind == Kind::AfterPlay && ctx.away().is_none() {
                std::thread::sleep(AFTER_PLAY_WAIT);
            }
            let mut env = ctx.env();
            env.read_steam_cloud(games.iter().filter_map(|g| g.steam_appid));
            let total = games.len();
            let mut results = vec![];
            let mut made = vec![];
            let quiet = kind == Kind::Timed;
            let mut last = None;
            let mut open = vec![];
            let mut seen = vec![];
            let mut unread = vec![];
            let mut away = None;
            for (i, g) in games.iter().enumerate() {
                // (A game's folder made just now is Lodestar's too.)
                for d in made.iter().filter_map(|p: &PathBuf| p.parent()) {
                    if !env.never.iter().any(|n| d.starts_with(n)) {
                        env.never.push(d.to_path_buf());
                    }
                }
                // A game started, or the player asked for something: the rest another time.
                if quiet && (!running.lock().is_empty() || (i > 0 && asked())) {
                    break;
                }
                // Its save may be written any moment: its time stays up until the emulator closes.
                if quiet && emulator_open(g, &env.home, &mut last) {
                    continue;
                }
                if kind == Kind::AfterPlay && ctx.away().is_none() {
                    let until = std::time::Instant::now() + EMULATOR_CLOSES;
                    while emulator_open(g, &env.home, &mut last) && std::time::Instant::now() < until {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                }
                if total > 1 && !quiet {
                    send(Done::Progress { done: i, total, name: g.game.name.clone() });
                }
                // (Before each: a drive may go any time.)
                if let Some(folder) = ctx.away() {
                    away = Some(folder_away(folder, &games[i..], kind, &env, the_list(ctx, list), &ctx.cloud_backed));
                    break;
                }
                let m = the_list(ctx, list);
                // By hand: every source's games.
                let backed: &[CloudSource] = if by_hand { &CloudSource::ALL } else { &ctx.cloud_backed };
                if g.online && !by_hand {
                    results.push((g.id, g.game.name.clone(), Outcome::Online));
                    continue;
                }
                let mut r =
                    back_up_into(g, &env, m, &ctx.folder, kind, now(), backed, &mut made, &mut seen, &mut unread);
                if matches!(r, Outcome::Changing(_)) {
                    // The game (or Steam) was still writing: once more, a little later.
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if quiet && !running.lock().is_empty() {
                        break;
                    }
                    let m = the_list(ctx, list);
                    r = back_up_into(g, &env, m, &ctx.folder, kind, now(), backed, &mut made, &mut seen, &mut unread);
                }
                // (Backed up when its saves change: the next look has it.)
                if !(quiet && g.on_change)
                    && let Outcome::Changing(why) = r
                {
                    r = Outcome::Failed(why);
                }
                // The drive went while it was backed up: it is as the games not looked at yet.
                if matches!(r, Outcome::Failed(_))
                    && let Some(folder) = ctx.away()
                {
                    away = Some(folder_away(folder, &games[i..], kind, &env, the_list(ctx, list), &ctx.cloud_backed));
                    break;
                }
                match &r {
                    Outcome::Made(b) | Outcome::Settings(b) => {
                        log::info!("save backups: {}: backed up ({b} bytes)", g.game.name);
                        // (Now: the place its drive goes, empty, isn't taken for it by the next game.)
                        ctx.note_folder();
                    }
                    Outcome::Same => log::info!("save backups: {}: no changes since the last backup", g.game.name),
                    // Not why: it may name a file in a folder of the player's settings.
                    Outcome::Failed(_) => log::info!("save backups: {}: couldn't be backed up", g.game.name),
                    _ => {}
                }
                if !quiet
                    && !matches!(r, Outcome::NoSaves { .. } | Outcome::Cloud(..))
                    && emulator_open(g, &env.home, &mut last)
                {
                    open.push(g.id);
                }
                results.push((g.id, g.game.name.clone(), r));
            }
            keep_seen(&ctx.journal_dir(), seen);
            // This job's backups are kept whatever their time says (a clock set back).
            let tidy = ctx.tidy(the_list(ctx, list), &made);
            send(Done::BackedUp { kind, results, open, unread, tidy, away });
        }
        Job::Restore { game, .. } if ctx.away().is_some() => {
            let why = super::away::line(&ctx.folder, &ctx.paths.home);
            send(not_restored(&game, format!("Nothing was changed. {why}")));
        }
        Job::OneGame(ask) if ctx.away().is_some() => {
            let why = super::away::line(&ctx.folder, &ctx.paths.home);
            send(not_restored(&ask.card, format!("Nothing was changed. {why}")));
        }
        Job::OneGame(ask) => one_game::answer(ctx, the_list(ctx, list), &ask, running, send),
        Job::Restore { mut game, backup, agreed } => {
            let mut env = ctx.env();
            // (For what is said of Steam Cloud when the page looks again.)
            env.read_steam_cloud(game.steam_appid);
            let PutBack { result, added, start_first } =
                put_back(ctx, &mut game, &backup, &agreed, &env, the_list(ctx, list), running);
            // The limits never take the backup just restored, nor the undo.
            let mut stay: Vec<PathBuf> = result.as_ref().ok().and_then(|r| r.undo.clone()).into_iter().collect();
            stay.push(backup.clone());
            if result.is_ok() {
                ctx.remember_restored(&game.game, &backup);
            }
            let tidy = ctx.tidy(the_list(ctx, list), &stay);
            send(Done::Restored { id: game.id, name: game.game.name.clone(), result, added, start_first, tidy });
            // (Folders it made in the prefix weren't there when it was looked through.)
            env.numbered = Default::default();
            let view = look(&game, &env, the_list(ctx, list), &ctx.folder, true);
            send(Done::Looked { id: game.id, view, asked: false });
        }
    }
}

/// What came of a restore ([`put_back`]).
struct PutBack {
    result: Result<Restored, String>,
    /// The folders agreed to that it put saves in.
    added: Vec<PathBuf>,
    start_first: bool,
}

/// Puts the saves in `backup` where the game has them here. The folders the player agreed to become its own.
fn put_back(
    ctx: &Ctx,
    game: &mut GameInfo,
    backup: &Path,
    agreed: &[PathBuf],
    env: &Env,
    m: Option<&Manifest>,
    running: &Mutex<HashSet<GameId>>,
) -> PutBack {
    // Where the backup's save folders are now.
    let index = restore::peek(backup).unwrap_or_default();
    let mut aim = super::aim::aim(game, env, m, &index);
    // The folders the player agreed to: only those that would be asked about now.
    let added: Vec<PathBuf> = aim.offers.iter().flat_map(|o| &o.at).filter(|p| agreed.contains(p)).cloned().collect();
    if !added.is_empty() {
        game.own.extend(added.iter().cloned());
        aim = super::aim::aim(game, env, m, &index);
    }
    // (Before it: also one cut off in the middle counts.)
    ctx.note_by_hand(&game.game, now());
    let (result, start_first) = Restoring { ctx, game, env, backup, index: &index, pc: None }.now(m, running, aim);
    let added = if result.is_ok() { added } else { vec![] };
    PutBack { result, added, start_first }
}

/// A backup on its way to where the game has its saves here.
struct Restoring<'a> {
    ctx: &'a Ctx,
    game: &'a GameInfo,
    env: &'a Env,
    backup: &'a Path,
    index: &'a archive::Index,
    /// They are another PC's saves.
    pc: Option<pcs::Taking<'a>>,
}

impl Restoring<'_> {
    /// Restore it to where `aim` has its save folders now. With an error: whether the game has to be
    /// started once first.
    fn now(
        &self,
        m: Option<&Manifest>,
        running: &Mutex<HashSet<GameId>>,
        aim: super::aim::Aim,
    ) -> (Result<restore::Restored, String>, bool) {
        let Restoring { ctx, game, env, backup, index, ref pc } = *self;
        let super::aim::Aim { roots: now_at, left, two, places, .. } = aim;
        let located = find::locate(game, env, m);
        let mut allowed = vec![env.home.clone()];
        allowed.extend(located.prefix.clone());
        allowed.extend(game.install_dir.clone());
        // A Lutris game's .exe folder, wherever it is.
        let folders = find::game_folders(&located, env);
        allowed.extend(folders.iter().cloned());
        allowed.extend(env.steam_libraries.iter().cloned());
        allowed.extend(game.own.iter().filter_map(|p| p.parent().map(Path::to_path_buf)));
        // Its emulator's save folders, wherever they are (each file is checked).
        allowed.extend(places.emu.iter().flat_map(|e| e.dirs().cloned()));
        let mut dirs: Vec<PathBuf> = located.prefix.iter().cloned().collect();
        let folders_exact = folders.clone();
        dirs.extend(folders);
        // Its emulator would write the save it has in memory over the restored one.
        dirs.extend(places.emu.iter().flat_map(|e| e.programs.iter().cloned()));
        // The save folders are watched too (a program with a file open there). In a folder
        // others share (`~/.config`), only the game's files there.
        let mut roots: Vec<PathBuf> = vec![];
        let kept = |n: &usize| !left.iter().any(|l| l.root == *n && l.files.is_none());
        for (n, r) in now_at.iter().flatten().enumerate().filter(|(n, _)| kept(n)) {
            let root = PathBuf::from(&r.path);
            if places.shared_root(&root) {
                roots.extend(index.files.iter().filter(|f| f.root == n).map(|f| root.join(&f.rel)));
            } else {
                roots.push(root);
            }
        }
        let guard = game.emu.as_ref().map(|e| {
            let saves = places.emu.clone().unwrap_or_default();
            super::emu::guard::Guard::of(e, &saves)
        });
        // A memory card that is a folder becomes the backup's, and so does a folder that is one save.
        let card = places.emu.as_ref().and_then(|e| e.card_path());
        let mut skip: Vec<PathBuf> = game.off.iter().chain(&env.never).cloned().collect();
        if let (Some(saves), Ok(at)) = (&places.emu, &now_at) {
            let to = |f: &archive::FileRec| Some(Path::new(&at.get(f.root)?.path).join(archive::plain_rel(&f.rel)?));
            skip.extend(saves.others_inside(&index.files.iter().filter_map(to).collect::<Vec<_>>()));
            skip.extend(
                left.iter().filter(|l| matches!(l.why, super::aim::Why::NotAdded { .. })).map(|l| l.at.clone()),
            );
        }
        let together = match (card.as_deref(), &places.emu, &guard, &now_at) {
            (Some(c), ..) => whole_card(c, index),
            (None, Some(saves), Some(guard), Ok(at)) => whole_folders(saves, guard, &skip, at, index, &env.home),
            _ => Ok(None),
        };
        // A save that is here under another name too, which the emulator might go on using.
        let twins = match (&places.emu, &now_at) {
            (Some(saves), Ok(at)) => super::emu::twins::of(saves, backup, index, at, &left, &skip),
            _ => Default::default(),
        };
        let together = together.map(|t| with_twins(t, &twins.away));
        let (rest, as_seen) = match together {
            Ok(v) => v.map(|t| (t.rest, t.as_seen)).unzip(),
            Err(why) => return (Err(why), false),
        };
        roots.extend(card);
        roots.extend(rest.iter().flat_map(|r| r.sets.iter().cloned()));
        let mut watch = Watch::of(&roots, dirs.clone(), game.steam_appid, &env.home);
        watch.named = places.emu.as_ref().and_then(|e| Watch::named(e, &env.home));
        let idle = || -> Result<(), String> {
            #[cfg(test)]
            WHEN_LOOKED.with_borrow_mut(|f| f.as_mut().map(|f| f()));
            if running.lock().contains(&game.id) {
                return Err(format!("Close {} first: saves are never restored while the game runs.", game.game.name));
            }
            busy_check(running, &watch)?;
            match &as_seen {
                Some(holds) if !holds() => {
                    Err(match game.emu.as_ref().and_then(|e| super::emu::card::maker_of(&e.game)) {
                        Some(m) => one_game::changed(m),
                        None => "The save folder here was changed just now. Try again.".into(),
                    })
                }
                _ => Ok(()),
            }
        };
        // The backup is read again and checked by the restore: it must still be the same one.
        let place = |i: &archive::Index| {
            if i.roots != index.roots || i.files != index.files {
                return Err(restore::Error::Unreadable("it changed while it was read".into()));
            }
            let roots = now_at.clone()?;
            // An emulated game: never over a ROM, BIOS file or key, whatever the backup says.
            if let Some(guard) = &guard {
                // (Only what is put back.)
                let goes = |f: &&archive::FileRec| !left.iter().any(|l| l.has(f.root, &f.rel));
                guard.allows_restore(&roots, &i.files.iter().filter(goes).cloned().collect::<Vec<_>>())?;
            }
            Ok(restore::Placed { roots, left: left.clone() })
        };
        // Back to how it was before another PC's saves came: the files those added go.
        let ours = index.kind == Kind::BeforeRestore && backup.starts_with(&ctx.folder);
        let came = || index.other_pc.iter().filter(|_| ours).flat_map(|o| &o.came).map(PathBuf::from);
        let mut out: Vec<PathBuf> = came().filter(|p| places.hold(p) || places.holds_file(p)).collect();
        let still = |made: Option<&archive::Index>| pc.as_ref().map_or(Ok(()), |pc| pc.still(made));
        out.extend(pc.iter().flat_map(|pc| pc.away.iter().cloned()));
        let fits = |root: &Path| places.hold(root);
        let shared = |root: &Path| places.shared_root(root);
        let fits_file = |file: &Path| places.holds_file(file);
        // (The copy made for another PC's comes after the game's newest, also with the clock set back: only the last
        // ones are kept for sure.)
        let after = |b: store::Backup| b.created.saturating_add(1);
        let newest = pc
            .as_ref()
            .and_then(|_| store::list_game(&ctx.folder, &game.game, &game.split).into_iter().map(after).max());
        let at = newest.map_or(now(), |n| n.max(now()));
        let req = restore::Request {
            backup,
            game: game.game.clone(),
            // (Another PC's names its game by that PC's numbers: which game it is, is known by now.)
            split: if pc.is_some() { Default::default() } else { game.split.clone() },
            store_name: game.store_name(),
            also: pc.iter().map(|_| index.game.key()).chain(game.adopted.iter().map(archive::GameRef::key)).collect(),
            place: &place,
            fits: &fits,
            shared: &shared,
            fits_file: &fits_file,
            watch_dirs: dirs,
            watch_names: watch.names(),
            steam_appid: game.steam_appid,
            windows: game.ignores_case(located.prefix.is_some()),
            folder: &ctx.folder,
            there: pc.is_some() && env.chosen,
            journal_dir: &ctx.journal_dir(),
            allowed,
            exact: folders_exact,
            never: ctx.never(),
            idle: &idle,
            turn: ctx.turn.as_deref(),
            now: at,
            out: &out,
            rest: rest.as_ref(),
            other_pc: pc.as_ref().map(|pc| restore::OtherPc {
                whole: pc.whole.clone(),
                still: &still,
                asked: pc.asked,
            }),
        };
        let result = restore::restore(&req, restore::Faults::default());
        let start_first = matches!(result, Err(restore::Error::StartFirst(_)));
        let mut result = result.map_err(|e| match e {
            restore::Error::NotAllowed(p) => {
                let never = places.shared_root(&p) || env.never.iter().any(|n| p.starts_with(n));
                super::aim::not_its(&p, never).to_string()
            }
            e => e.to_string(),
        });
        if let Ok(r) = &mut result {
            r.two = two;
            // (Those in a folder that had no saves here, or that others share, aren't taken out.)
            r.from_other_pc = came().filter(|p| std::fs::symlink_metadata(p).is_ok()).count();
            r.emulated = places.emu.iter().flat_map(|e| e.restore_notes()).collect();
            r.emulated.extend(now_at.ok().and_then(|at| shared_note(game, index.clone(), at, &left)));
            r.unsure = twins.unsure;
        }
        (result, start_first)
    }
}

/// What else a restore does for folders that go back whole.
struct Together {
    rest: restore::Rest,
    /// Nothing is in them yet but what was there and what comes.
    as_seen: Box<dyn Fn() -> bool>,
}

/// … and the files `away` go.
fn with_twins(together: Option<Together>, away: &[PathBuf]) -> Option<Together> {
    if away.is_empty() {
        return together;
    }
    let none = || Together { rest: Default::default(), as_seen: Box::new(|| true) };
    let mut t = together.unwrap_or_else(none);
    t.rest.files.extend(away.iter().cloned());
    Some(t)
}

/// … for the memory card `card`, a folder, which becomes the one in the backup `index`. None: one of them is a file.
/// (`emu::Saves::place` sees that both are.)
fn whole_card(card: &Path, index: &archive::Index) -> Result<Option<Together>, String> {
    let Some(then) = foldercard::in_backup(card, index).filter(|_| !card.is_file()) else { return Ok(None) };
    let unread = |_| {
        "Something on the memory card here can't be read, so it can't be replaced. Nothing was changed.".to_string()
    };
    let now = foldercard::sums(card).map_err(unread)?;
    let go = foldercard::to_go(&foldercard::list(card).map_err(unread)?, &then);
    let at = |v: Vec<PathBuf>| v.into_iter().map(|p| card.join(p)).collect();
    let (dir, keep) = (Some(card.to_path_buf()), foldercard::block(card));
    let rest = restore::Rest { card: dir, keep, files: at(go.files), folders: at(go.folders), ..Default::default() };
    let expected = foldercard::Expected::new(card, &now, &then);
    Ok(Some(Together { rest, as_seen: Box::new(move || expected.holds()) }))
}

/// … for the folders of the backup `index`, in `roots` now, that are one save each. None: it has none. What is in
/// `skip` is left as it is.
fn whole_folders(
    saves: &super::emu::Saves,
    guard: &super::emu::guard::Guard,
    skip: &[PathBuf],
    roots: &[archive::RootRec],
    index: &archive::Index,
    home: &Path,
) -> Result<Option<Together>, String> {
    let bad = || "The backup doesn't say which of its folders belong together. Nothing was changed.".to_string();
    let at = |root: usize, rel: &str| Some(Path::new(&roots.get(root)?.path).join(archive::plain_rel(rel)?));
    let skipped = |p: &Path| skip.iter().any(|s| p.starts_with(s));
    let mut then: BTreeMap<PathBuf, (HashMap<PathBuf, String>, Vec<PathBuf>)> = BTreeMap::new();
    for w in &index.whole {
        let dir = at(w.root, &w.rel).ok_or_else(bad)?;
        if skipped(&dir) {
            continue;
        }
        if !saves.takes_whole(&dir) {
            return Err(super::aim::not_its(&dir, false).to_string());
        }
        let empty = w.empty.iter().map(|e| archive::plain_rel(e)).collect::<Option<Vec<_>>>().ok_or_else(bad)?;
        then.insert(dir, (HashMap::new(), empty));
    }
    for f in &index.files {
        let to = at(f.root, &f.rel).ok_or_else(bad)?;
        match then.iter_mut().find(|(d, _)| to.starts_with(d)) {
            _ if skipped(&to) => {}
            Some((d, (files, _))) => {
                files.insert(to.strip_prefix(d).unwrap_or(&to).to_path_buf(), f.sha256.clone());
            }
            None if saves.sets.iter().any(|s| s.has(&to)) => return Err(bad()),
            None => {}
        }
    }
    then.retain(|_, (files, _)| !files.is_empty());
    if then.is_empty() {
        return Ok(None);
    }
    let (mut rest, mut expected, mut bytes) = (restore::Rest::default(), whole::Expected::new(skip), 0u64);
    for (dir, (files, empty)) in then {
        let cant = |why: whole::NotWhole| {
            format!(
                "The save folder {} can't be backed up first, so it isn't replaced: {}. Nothing was changed.",
                super::short_path(&dir, home),
                why.why()
            )
        };
        let now = whole::allowed(&dir, skip, guard).map_err(cant)?;
        bytes = bytes.saturating_add(now.bytes);
        if bytes > whole::LARGEST {
            return Err(cant(whole::NotWhole::TooLarge));
        }
        expected.add(&dir, &now, &files).map_err(cant)?;
        let (gone, folders) = whole::to_go(&now, &files.into_keys().collect(), &empty);
        rest.files.extend(gone.iter().map(|f| dir.join(f)));
        rest.folders.extend(folders.iter().map(|f| dir.join(f)));
        rest.empty.extend(empty.iter().map(|f| dir.join(f)).filter(|f| !f.is_dir()));
        if !now.files.is_empty() {
            let who = saves.set_of(&dir).map(|s| s.who().to_string()).unwrap_or_default();
            rest.undo.push(archive::Whole { dir: dir.clone(), empty: now.empty, who });
        }
        rest.sets.push(dir);
    }
    Ok(Some(Together { rest, as_seen: Box::new(move || expected.holds()) }))
}

/// Which of the folders found are the player's own, for the backup to say so.
fn added_roots(g: &GameInfo, l: &find::Located) -> Vec<(PathBuf, archive::Added)> {
    let real = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
    let own: Vec<PathBuf> = g.own.iter().chain(l.moved.iter().map(|m| &m.now)).map(real).collect();
    let of = |(root, files): (&PathBuf, &std::collections::BTreeSet<PathBuf>)| {
        let at = real(root);
        if own.iter().any(|o| at.starts_with(o)) {
            return Some((root.clone(), archive::Added::Folder));
        }
        let each = !files.is_empty() && files.iter().all(|f| own.contains(&at.join(f)));
        each.then(|| (root.clone(), archive::Added::Files))
    };
    l.found.roots.iter().filter_map(of).collect()
}

/// The backup folder isn't there: these games weren't backed up.
fn folder_away(
    folder: PathBuf,
    games: &[GameInfo],
    kind: Kind,
    env: &Env,
    m: Option<&Manifest>,
    backed: &[CloudSource],
) -> Away {
    let later = kind == Kind::AfterPlay && survey(games, env, m, backed).is_empty();
    Away { folder, games: games.iter().map(|g| (g.id, g.game.name.clone())).collect(), later }
}

/// A restore that wasn't begun.
fn not_restored(game: &GameInfo, why: String) -> Done {
    Done::Restored {
        id: game.id,
        name: game.game.name.clone(),
        result: Err(why),
        added: vec![],
        start_first: false,
        tidy: Tidy::default(),
    }
}

/// A job that couldn't take the lock: said so, nothing done.
fn refuse(job: Job, send: &dyn Fn(Done)) {
    match job {
        // Tried again later; the player asked for nothing.
        Job::Backup { kind: Kind::Timed, .. } => {
            let (results, open, unread) = Default::default();
            send(Done::BackedUp { kind: Kind::Timed, results, open, unread, tidy: Tidy::default(), away: None });
        }
        Job::Backup { games, kind, .. } => {
            let results = games.iter().map(|g| (g.id, g.game.name.clone(), Outcome::Failed(LOCKED.into()))).collect();
            let (open, unread) = Default::default();
            send(Done::BackedUp { kind, results, open, unread, tidy: Tidy::default(), away: None });
        }
        Job::Restore { game, .. } => send(not_restored(&game, format!("Nothing was changed: {LOCKED}."))),
        Job::Remove(backup) => send(Done::Removed { backup, result: Err(LOCKED.into()) }),
        Job::Move(m) => {
            send(Done::Moved(m, moving::End::Stopped("Another Lodestar is busy with save backups.".into())))
        }
        Job::ForPc(ask) => pcs::busy(*ask),
        Job::OneGame(ask) => send(not_restored(&ask.card, format!("Nothing was changed: {LOCKED}."))),
        Job::ItchLook { ways, .. } => {
            let found = bring::ItchSaves { unsettled: true, ..Default::default() };
            send(Done::ItchLooked { id: ways.games[0].id, found });
        }
        Job::ItchCopy { ways, .. } => send(Done::ItchCopied { id: ways.games[0].id, result: Err(LOCKED.into()) }),
        Job::Look { game } => {
            send(Done::Looked { id: game.id, view: View { locked: true, ..View::default() }, asked: true })
        }
        _ => {}
    }
}

/// What the folders the player added to `g` are.
fn judge(g: &GameInfo, env: &Env, m: Option<&Manifest>, folder: &Path) -> Option<Judged> {
    let l = find::locate(g, env, m);
    let entry = l.entry.as_ref().and_then(|(name, _)| m?.find(None, None, &[name]));
    known::judge(g, env, entry, &l, &Lists::of(|| its_backups(g, folder)))
}

/// The backups of `g`, and those from when it had another id, newest first.
fn its_backups(g: &GameInfo, folder: &Path) -> Vec<Backup> {
    let games = std::iter::once(&g.game).chain(&g.adopted);
    let mut backups: Vec<Backup> = games.flat_map(|of| store::list_game(folder, of, &g.split)).collect();
    backups.sort_by(|a, b| b.created.cmp(&a.created).then(b.path.cmp(&a.path)));
    backups
}

/// By cloud source, how many of `games` it keeps the saves of: those a backup of many games
/// leaves out unless the source is chosen (never a game with a folder of the player's).
fn cloud_counts(games: &[GameInfo], env: &Env, m: Option<&Manifest>) -> Vec<(CloudSource, usize)> {
    let mut counts = std::collections::BTreeMap::<CloudSource, usize>::new();
    for g in games.iter().filter(|g| g.own.is_empty() && g.emu.is_none()) {
        let l = find::locate(g, env, m);
        if l.found.file_count() > 0
            && !l.shipped
            && let Some(s) = find::cloud_source(&l, g)
        {
            *counts.entry(s).or_default() += 1;
        }
    }
    counts.into_iter().collect()
}

/// The games of `games` a backup of many games leaves out, and why (as [`back_up_into`] decides).
fn survey(
    games: &[GameInfo],
    env: &Env,
    m: Option<&Manifest>,
    backed: &[CloudSource],
) -> Vec<(GameId, String, Outcome)> {
    games
        .iter()
        .filter_map(|g| {
            if g.online {
                return Some((g.id, g.game.name.clone(), Outcome::Online));
            }
            let l = find::locate(g, env, m);
            let why = super::report::Why::of(&l, g, backed);
            left_out(&l, g, backed, why).map(|o| (g.id, g.game.name.clone(), o))
        })
        .collect()
}

/// Why a backup of many games leaves a game out (none: it is backed up): no saves found, or its
/// store's cloud keeps them and the player doesn't back that source up.
fn left_out(l: &find::Located, g: &GameInfo, backed: &[CloudSource], why: super::report::Why) -> Option<Outcome> {
    if l.found.file_count() == 0 || l.shipped {
        return Some(Outcome::NoSaves { known: l.known, why });
    }
    find::left_out(l, g, backed).zip(find::cloud_source(l, g)).map(|(store, source)| Outcome::Cloud(store, source))
}

fn totals(
    folder: &Path,
    split: &store::Split,
    own: &std::collections::BTreeMap<String, Vec<PathBuf>>,
    m: Option<&Manifest>,
) -> Totals {
    let mut all = store::list_all(folder, split);
    for b in all.iter_mut().flatten() {
        b.check_settings(own.get(&b.game.key()).map_or(&[], Vec::as_slice), m);
    }
    let per_game = all
        .iter()
        .filter_map(|v| {
            // (Of those with saves in them, when any has.)
            let saves = v.iter().filter(|b| !b.settings).map(|b| b.created).max();
            let newest = saves.or_else(|| v.iter().map(|b| b.created).max())?;
            Some((v[0].game.key(), (v.len(), newest)))
        })
        .collect();
    let settings = all.iter().filter(|v| !v.is_empty() && v.iter().all(|b| b.settings)).map(|v| v[0].game.key());
    Totals {
        settings: settings.collect(),
        bytes: all.iter().flatten().map(|b| b.size).sum(),
        backups: all.iter().map(Vec::len).sum(),
        games: all.len(),
        per_game,
        all,
        away: None,
    }
}

fn look(g: &GameInfo, env: &Env, m: Option<&Manifest>, folder: &Path, have_list: bool) -> View {
    let l = find::locate(g, env, m);
    let seen = see(g, env, &l);
    let size = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut folders = vec![];
    let own_files = find::own_file_dirs(g.own.iter().chain(l.moved.iter().map(|m| &m.now)));
    for (root, files) in &l.found.roots {
        if g.emu.is_some() || find::shared_folder(env, root) || own_files.contains(root) {
            // A folder others share (`~/.config`): only the game's files there, each its own line,
            // so leaving one out leaves out that file, not the folder.
            folders.extend(files.iter().map(|f| Folder { path: root.join(f), files: 1, bytes: size(&root.join(f)) }));
        } else {
            folders.push(Folder {
                path: root.clone(),
                files: files.len(),
                bytes: files.iter().map(|f| size(&root.join(f))).sum(),
            });
        }
    }
    let mut backups = its_backups(g, folder);
    backups.iter_mut().for_each(|b| b.check_settings(&g.own, m));
    let newest = backups.iter().find(|b| b.kind != Kind::BeforeRestore && !b.newer);
    let read = Hashes::default();
    let windows = g.ignores_case(l.prefix.is_some());
    let owners: Vec<(PathBuf, &str)> = l.found.whole.iter().map(|w| (w.dir.clone(), w.who.as_str())).collect();
    // (None: it differs, or only its folders can't be told any more.)
    let told = |b: &Backup| {
        let Ok(idx) = archive::read_index(&b.path) else { return Some(false) };
        let (idx, known) = where_now(idx, &l, g, env, m);
        let theirs = users::same_owners(&owners, &users::owners(&idx));
        let same = theirs && !changed_since(&l.found, &idx, &g.off, windows, &read);
        (known || same).then_some(same)
    };
    let holds = |b: &Backup| told(b) == Some(true);
    // An earlier backup (or the saves from before a restore) put back: they are in that one.
    let (files, bytes) = (l.found.file_count(), folders.iter().map(|f| f.bytes).sum::<u64>());
    let earlier = |b: &&Backup| !b.newer && b.files == files && b.saves_bytes == bytes && holds(b);
    let newest_told = newest.map(told);
    let untold = newest_told == Some(None);
    let newest = newest.map(|n| (n, newest_told == Some(Some(true))));
    let held = newest.filter(|_| files > 0 && !l.shipped).and_then(|(n, same)| {
        let other = || backups.iter().filter(|b| b.path != n.path).find(earlier);
        if same { Some(n) } else { other() }
    });
    let changed = newest.filter(|_| files > 0 && !l.shipped).map(|_| held.is_none());
    let untold = untold && changed == Some(true);
    let changed = changed.filter(|_| !untold);
    let held = held.map(|b| b.created);
    // (One made since of its settings alone says nothing of its saves.)
    let gone = crate::saves_app::latest_of(&backups).is_some_and(|n| {
        let same = newest.is_some_and(|(b, same)| same && b.path == n.path);
        !same
            && archive::read_index(&n.path).is_ok_and(|idx| {
                let (idx, known) = where_now(idx, &l, g, env, m);
                let gone = |p: &PathBuf| super::walk::kind_of(p) == super::walk::Kind::Missing;
                let left = |p: &PathBuf| g.off.iter().any(|o| p.starts_with(o));
                known && idx.files.iter().filter_map(|f| file_now(&idx, f, windows)).any(|p| gone(&p) && !left(&p))
            })
    });
    let left = g.off.iter().any(|p| super::walk::kind_of(p) != super::walk::Kind::Missing);
    let found: Vec<PathBuf> = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f))).collect();
    let emulated = g.emu.iter().flat_map(|e| [e.shared_note(&found), e.whole_game_note(&found)]).flatten().collect();
    let has = |p: &Path| l.found.roots.iter().any(|(r, fs)| fs.iter().any(|f| r.join(f).starts_with(p)));
    let entry = l.entry.as_ref().and_then(|(name, _)| m?.find(None, None, &[name]));
    let judged = known::judge(g, env, entry, &l, &Lists::of(|| backups.clone()));
    let holds = known::holds(g, env, entry, &l, judged == Some(Judged::Right));
    let judged = judged.map(|j| Box::new((g.own.clone(), j)));
    let refused = |p: &PathBuf| {
        let at = super::emu::real(p);
        let (_, why) = l.emu.as_ref()?.not_its.iter().find(|(d, _)| *d == at)?;
        Some((p.clone(), why.clone()))
    };
    let not_its = l.own_missing.iter().filter_map(refused).collect();
    let own_before = l.moved.iter().filter(|m| has(&m.now)).map(|m| m.own.clone()).collect();
    View {
        judged,
        holds,
        seen,
        changed,
        untold,
        held,
        gone,
        shipped: l.shipped,
        only_settings: l.only_settings,
        registry: l.registry,
        folders,
        backups,
        known: l.known,
        cloud: l.cloud,
        cloud_partly: l.cloud_partly,
        cloud_heroic: g.syncs == find::Syncs::Heroic,
        prefix_shared: l.prefix.is_some() && !l.prefix_own,
        prefix: l.prefix,
        own_missing: l.own_missing,
        own_before,
        guessed: l.guessed,
        by_number: !l.numbered.found.is_empty(),
        passed: l.numbered.passed,
        theirs: l.theirs,
        skipped: l.found.skipped.len(),
        have_list,
        locked: false,
        away: false,
        left_out: files == 0 && left && !gone,
        hint: l.emu.as_ref().and_then(|s| s.hint.clone()),
        not_its,
        unplaced: l.emu.and_then(|s| s.unplaced),
        refused: l.found.refused,
        unread: l.found.left(),
        emulated,
    }
}

/// [`super::emu::EmuGame::shared_note`] of the files a restore of `idx` puts in `roots`, but `left`.
fn shared_note(
    g: &GameInfo,
    idx: archive::Index,
    roots: Vec<archive::RootRec>,
    left: &[super::aim::Left],
) -> Option<String> {
    let emu = g.emu.as_ref().filter(|e| !e.alike.is_empty())?;
    let (idx, _) = restore::without_left(archive::Index { roots, ..idx }, left);
    let to = idx.files.iter().filter_map(|f| Some(Path::new(&idx.roots.get(f.root)?.path).join(&f.rel)));
    emu.shared_note(&to.collect::<Vec<_>>())
}

/// What the player is told of the users of a game's emulator before the backup `idx` goes to `roots`.
fn users_said(
    places: &find::Places,
    idx: &archive::Index,
    roots: &[archive::RootRec],
    skip: &[PathBuf],
) -> Vec<String> {
    let Some(e) = &places.emu else { return vec![] };
    users::line(e, idx, roots, skip).into_iter().chain(users::others(e, idx, roots, skip)).collect()
}

/// Where `idx` goes, and `g` with the folders to ask about as its own: none of them, when a restore
/// would be refused with them too (nothing is asked for nothing).
fn with_offers(mut g: GameInfo, env: &Env, m: Option<&Manifest>, idx: &archive::Index) -> (GameInfo, super::aim::Aim) {
    let mut aim = super::aim::aim(&g, env, m, idx);
    if !aim.offers.is_empty() {
        let own = std::mem::take(&mut g.own);
        g.own = own.iter().chain(aim.offers.iter().flat_map(|o| &o.at)).cloned().collect();
        let then = super::aim::aim(&g, env, m, idx);
        if then.roots.is_ok() {
            aim = super::aim::Aim { offers: aim.offers, ..then };
        } else {
            g.own = own;
            aim.offers.clear();
        }
    }
    (g, aim)
}

/// The saves here that are newer than every file of `backup`, and not in it. But for those that go `away` with it.
fn newer_beside(g: &GameInfo, env: &Env, m: Option<&Manifest>, backup: &Path, away: &[PathBuf]) -> usize {
    let Ok(idx) = archive::read_index(backup) else { return 0 };
    let l = find::locate(g, env, m);
    let (idx, windows) = (where_now(idx, &l, g, env, m).0, g.ignores_case(l.prefix.is_some()));
    let Some(newest) = idx.files.iter().map(|f| f.mtime).max() else { return 0 };
    let its: HashSet<PathBuf> = idx.files.iter().filter_map(|f| file_now(&idx, f, windows)).collect();
    let time = |p: &Path| std::fs::symlink_metadata(p).map_or(0, |m| std::os::unix::fs::MetadataExt::mtime(&m));
    let here = l.found.roots.iter().flat_map(|(root, files)| files.iter().map(move |f| root.join(f)));
    here.filter(|p| !its.contains(p) && !away.contains(p) && time(p) > newest).count()
}

/// A backup's list with its folders where a restore would put them now (the game may run in another
/// prefix since), when they aren't all where they were; as it is, and false, when that can't be told.
fn where_now(
    idx: archive::Index,
    l: &find::Located,
    g: &GameInfo,
    env: &Env,
    m: Option<&Manifest>,
) -> (archive::Index, bool) {
    // (A folder in the home folder may go to its launcher's Flatpak now, and the other way round.)
    let apps = env.home.join(".var/app");
    let flatpak = l.found.roots.keys().any(|r| r.starts_with(&apps));
    if !flatpak && idx.roots.iter().all(|r| l.found.roots.contains_key(Path::new(&r.path))) {
        return (idx, true);
    }
    let super::aim::Aim { roots: Ok(roots), left, .. } = super::aim::aim(g, env, m, &idx) else { return (idx, false) };
    let mut now = restore::without_link_twins(restore::without_left(archive::Index { roots, ..idx }, &left).0);
    let windows = g.ignores_case(l.prefix.is_some());
    for r in &mut now.roots {
        if let Some(p) =
            restore::resolve_ci(Path::new(&r.path), windows).ok().and_then(|p| Some(p.to_str()?.to_string()))
        {
            r.path = p;
        }
    }
    (now, true)
}

/// Where a restore would put a backup's file, its folders as [`where_now`] has them: for a
/// `windows` game, over the file there whose name differs only in capitals.
fn file_now(idx: &archive::Index, f: &archive::FileRec, windows: bool) -> Option<PathBuf> {
    let p = Path::new(&idx.roots.get(f.root)?.path).join(&f.rel);
    Some(restore::resolve_ci(&p, windows).unwrap_or(p))
}

/// The SHA-256 of the saves here, each read once however many backups they are compared with.
type Hashes = std::cell::RefCell<std::collections::HashMap<PathBuf, Option<String>>>;

/// Whether the saves found differ from those in the backup `idx`: other files, a file of another size, or
/// one written since that holds something else. Files in `off`, the folders the player left out
/// since, don't count. Only the files of another time are read (many
/// games write the same save again when they close), and none when those are too big to read just
/// to know.
fn changed_since(
    found: &super::walk::Found,
    idx: &archive::Index,
    off: &[PathBuf],
    windows: bool,
    read: &Hashes,
) -> bool {
    use std::os::unix::fs::MetadataExt;
    const READ_AT_MOST: u64 = 256 * 1024 * 1024;
    let mut then = std::collections::HashMap::new();
    for f in &idx.files {
        let Some(p) = file_now(idx, f, windows) else { return true };
        then.insert(p, f);
    }
    let (mut touched, mut bytes) = (vec![], 0);
    for (root, files) in &found.roots {
        for f in files {
            // A name that isn't text is in no backup.
            if root.to_str().is_none() || f.to_str().is_none() {
                continue;
            }
            let p = root.join(f);
            let Ok(m) = std::fs::symlink_metadata(&p) else { return true };
            let Some(old) = then.remove(&p).filter(|old| old.size == m.len()) else { return true };
            if (old.mtime, i64::from(old.mtime_nsec)) != (m.mtime(), m.mtime_nsec()) {
                bytes += m.len();
                touched.push((p, &old.sha256));
            }
        }
    }
    then.keys().any(|p| !off.iter().any(|o| p.starts_with(o)))
        || bytes > READ_AT_MOST
        || touched.into_iter().any(|(p, sha)| {
            let mut read = read.borrow_mut();
            read.entry(p).or_insert_with_key(|p| archive::sha_file(p)).as_ref() != Some(sha)
        })
}

#[cfg(test)]
thread_local! {
    /// What a test does right before a backup is written.
    static BEFORE_WRITING: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
    /// … and right before a restore looks whether the game runs.
    static WHEN_LOOKED: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn before_writing() {
    BEFORE_WRITING.with_borrow_mut(|f| f.as_mut().map(|f| f()));
}

/// [`back_up_into`], for tests.
#[cfg(test)]
pub fn back_up(
    g: &GameInfo,
    env: &Env,
    m: Option<&Manifest>,
    folder: &Path,
    kind: Kind,
    now: i64,
    skip_cloud: bool,
) -> Outcome {
    let backed: &[CloudSource] = if skip_cloud { &[] } else { &CloudSource::ALL };
    back_up_into(g, env, m, folder, kind, now, backed, &mut vec![], &mut vec![], &mut vec![])
}

/// How the saves of the games looked at in full were then ([`Job::Changes`] compares with it).
fn keep_seen(dir: &Path, seen: Vec<(String, Seen)>) {
    if seen.is_empty() {
        return;
    }
    let mut all = AllSeen::load(dir);
    let before = all.clone();
    for (key, s) in seen {
        match all.0.get_mut(&key).filter(|_| s.is_empty()) {
            // No saves here now, and there were: their drive may be back later, with them as they were.
            Some(before) => before.again(),
            None => drop(all.0.insert(key, s)),
        }
    }
    if all != before {
        all.save(dir);
    }
}

/// How the saves found are now, to tell later whether they changed.
fn see(g: &GameInfo, env: &Env, l: &find::Located) -> Seen {
    Seen::of(&l.found, by_file(g, env, l))
}

/// Whether other files than the game's are in a save folder too: only its own files there are its.
fn by_file<'a>(g: &'a GameInfo, env: &'a Env, l: &find::Located) -> impl Fn(&Path) -> bool + use<'a> {
    let single = find::own_file_dirs(g.own.iter().chain(l.moved.iter().map(|m| &m.now)));
    move |root| g.emu.is_some() || find::shared_folder(env, root) || single.iter().any(|d| d == root)
}

/// The game, or something else that may write its saves, runs without Lodestar, and wrote some lately.
/// (A launcher left open in its prefix doesn't.)
fn played_elsewhere(g: &GameInfo, env: &Env, l: &find::Located, seen: &Seen) -> bool {
    const LATELY: i64 = 30 * 60;
    if !seen.changed_within(LATELY, now()) {
        return false;
    }
    let (mut roots, by_file) = (vec![], by_file(g, env, l));
    for (root, files) in &l.found.roots {
        if by_file(root) {
            roots.extend(files.iter().map(|f| root.join(f)));
        } else {
            roots.push(root.clone());
        }
    }
    let mut dirs: Vec<PathBuf> = l.prefix.iter().cloned().collect();
    dirs.extend(find::game_folders(l, env));
    process_in(Path::new("/proc"), &Watch::of(&roots, dirs, g.steam_appid, &env.home)).is_some()
}

/// Back up one game's saves (not when its store's cloud keeps them, unless the source is in
/// `backed`: see [`find::left_out`]), adding the backup it made to `made`, how its saves were to `seen`
/// (for a game backed up when they change), and its folders that can't be read to `unread`.
#[allow(clippy::too_many_arguments)]
fn back_up_into(
    g: &GameInfo,
    env: &Env,
    m: Option<&Manifest>,
    folder: &Path,
    kind: Kind,
    now: i64,
    backed: &[CloudSource],
    made: &mut Vec<PathBuf>,
    seen: &mut Vec<(String, Seen)>,
    unread: &mut Vec<(GameId, Vec<Unread>)>,
) -> Outcome {
    let l = find::locate(g, env, m);
    unread.retain(|(id, _)| *id != g.id);
    if !l.found.unread.is_empty() && find::left_out(&l, g, backed).is_none() {
        unread.push((g.id, l.found.left()));
    }
    if !g.on_change {
        return back_up_found(g, env, &l, folder, kind, now, backed, made, None);
    }
    // (Before they are read: what changes from here on is a change.)
    let as_now = see(g, env, &l);
    let r = back_up_found(g, env, &l, folder, kind, now, backed, made, Some(&as_now));
    if !matches!(r, Outcome::Failed(_) | Outcome::Changing(_)) {
        seen.push((g.game.key(), as_now));
    }
    r
}

/// … whose saves are at `l` (`seen`: for a game backed up when they change).
#[allow(clippy::too_many_arguments)]
fn back_up_found(
    g: &GameInfo,
    env: &Env,
    l: &find::Located,
    folder: &Path,
    kind: Kind,
    now: i64,
    backed: &[CloudSource],
    made: &mut Vec<PathBuf>,
    seen: Option<&Seen>,
) -> Outcome {
    // Why, for Save logs (the game's name and counts only: a folder may be a setting's value).
    let why = super::report::Why::of(l, g, backed);
    let mut said = format!("save backups: {}: {}", g.game.name, why.words());
    if let Some(c) = l.cloud {
        said.push_str(&format!(" ({} keeps them too)", super::cloud_name(c)));
    }
    if why == super::report::Why::Found {
        said.push_str(&format!(" ({} folder(s), {} file(s)", l.found.roots.len(), l.found.file_count()));
        said.push_str(if l.guessed { ", in its own prefix)" } else { ")" });
    }
    if l.found.refused > 0 {
        said.push_str(&format!(" ({} file(s) left out: too large, or not saves)", l.found.refused));
    }
    if !l.found.unread.is_empty() {
        said.push_str(&format!(" ({} folder(s) can't be read)", l.found.unread.len()));
    }
    // (Thousands of ROMs may never have been played.)
    if g.emu.is_some() && kind != Kind::Manual && l.found.file_count() == 0 {
        log::debug!("{said}");
    } else {
        log::info!("{said}");
    }
    // Over the limit, the folders were read only in part: such a backup could hold none of the
    // saves. Not made; the backups there are kept.
    if l.found.too_many && find::left_out(l, g, backed).is_none() {
        log::info!(
            "save backups: {}: more than {} files in its save folders, not backed up",
            g.game.name,
            super::walk::MAX_FILES
        );
        return Outcome::Failed(format!(
            "its save folders hold more than {} files, so it wasn't backed up (its earlier backups are kept). In its \
             Save backups, leave out the big folder and add the save folder inside it (Add folder…).",
            "50,000"
        ));
    }
    if let Some(o) = left_out(l, g, backed, why) {
        return o;
    }
    // A memory card that is a folder, with a restore that was cut off: some of its files are old and some new.
    // (So may a folder be that is one save.)
    let journals = env.data.join("save-backups");
    let card = l.emu.as_ref().and_then(|e| e.card_path()).filter(|c| c.is_dir());
    let sets = l.emu.iter().flat_map(|e| &e.sets).collect::<Vec<_>>();
    let half = |p: &Path| sets.iter().any(|s| s.has(p));
    if card.is_some_and(|c| restore::unfinished_in(&journals, &c))
        || !sets.is_empty() && restore::unfinished_for(&journals, half)
    {
        return Outcome::Failed(
            "a restore of it was interrupted and has to be finished first. Lodestar does that once no game is running"
                .into(),
        );
    }
    let bytes: u64 = l
        .found
        .roots
        .iter()
        .flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)))
        .filter_map(|p| std::fs::symlink_metadata(p).ok().map(|m| m.len()))
        .sum();
    if let Some(free) = restore::free_space(folder)
        && free < bytes.saturating_add(KEEP_FREE)
    {
        return Outcome::Failed(format!(
            "not enough room in the backup folder ({} free, {} needed plus 1 GB kept free)",
            super::size_label(free),
            super::size_label(bytes)
        ));
    }
    let listed = store::list_game(folder, &g.game, &g.split);
    // Never older than the game's newest backup (a clock set back): the newest stays the one
    // made last, so the backups-kept limit never takes it.
    let created = listed.iter().map(|b| b.created.saturating_add(1)).max().map_or(now, |c| now.max(c));
    let mut plan = archive::Plan {
        game: g.game.clone(),
        kind,
        created,
        roots: super::received::roots_in(g, env, l),
        skipped: l.found.skipped.iter().map(|p| format!("{} (a link)", p.display())).collect(),
    };
    // An emulated game: never a ROM, BIOS file or key, whatever found it.
    if let Some(e) = &g.emu {
        let saves = l.emu.clone().unwrap_or_default();
        let refused: usize = plan.roots.iter_mut().map(|r| e.keep_allowed(&saves, &r.path, &mut r.files)).sum();
        if refused > 0 {
            log::info!("save backups: {}: {refused} file(s) left out: not saves", g.game.name);
            // (When it was looked at, nothing in them was refused.)
            if !l.found.whole.is_empty() {
                return Outcome::Changing(CHANGED_FOLDER.into());
            }
        }
        plan.roots.retain(|r| !r.files.is_empty());
    }
    let dir = store::game_dir(folder, &g.game);
    // (One without a folder that couldn't be read then doesn't stand for the saves now that all can.)
    let as_whole = |b: &Backup| !b.partial || !l.found.unread.is_empty();
    let newest = listed.iter().find(|b| b.kind != Kind::BeforeRestore && !b.newer).filter(|b| as_whole(b));
    // (The same files, but another user's then: such a backup may not go back.)
    let owners: Vec<(PathBuf, &str)> = l.found.whole.iter().map(|w| (w.dir.clone(), w.who.as_str())).collect();
    let theirs = |idx: &archive::Index| users::same_owners(&owners, &users::owners(idx));
    let earlier = listed.iter().filter(|b| b.kind != Kind::BeforeRestore && !b.newer);
    if let Some(dir) = users::another_game(&owners, earlier.filter_map(|b| archive::read_index(&b.path).ok())) {
        return Outcome::Failed(format!(
            "the save folder {} that you added is another game's now. Choose this game's own instead",
            super::short_path(&dir, &env.home)
        ));
    }
    // On schedule: the files' sizes and times say whether anything changed.
    if kind == Kind::Timed
        && let Some(n) = newest
        && archive::read_index(&n.path).is_ok_and(|idx| {
            theirs(&idx) && !changed_since(&l.found, &idx, &[], g.ignores_case(l.prefix.is_some()), &Hashes::default())
        })
    {
        return Outcome::Same;
    }
    if kind == Kind::Timed
        && let Some(seen) = seen
    {
        // An earlier backup, or the saves from before a restore, was put back: they are in that one.
        let read = Hashes::default();
        let holds = |b: &&Backup| {
            !b.newer
                && as_whole(b)
                && b.files == l.found.file_count()
                && b.saves_bytes == bytes
                && archive::read_index(&b.path).is_ok_and(|idx| {
                    theirs(&idx) && !changed_since(&l.found, &idx, &[], g.ignores_case(l.prefix.is_some()), &read)
                })
        };
        if listed.iter().any(|b| holds(&b)) {
            return Outcome::Same;
        }
        if played_elsewhere(g, env, l, seen) {
            return Outcome::Changing("it is being played".into());
        }
    }
    // Nothing changed since the newest: found by hashing the files, before writing anything.
    if let Some(n) = newest
        && archive::read_index(&n.path).is_ok_and(|old| theirs(&old) && plan.same_as(&old))
    {
        return Outcome::Same;
    }
    let path = store::new_path(&dir, created);
    let about = archive::About {
        list: l.entry.as_ref().map(|e| e.0.clone()).unwrap_or_default(),
        console: g.emu.as_ref().map_or("", super::emu::EmuGame::console).to_string(),
        cores: l.emu.as_ref().map(super::emu::Saves::cores).unwrap_or_default(),
        settings: l.only_settings,
        store_name: g.store_name(),
        added: added_roots(g, l),
        partial: !l.found.unread.is_empty(),
        whole: l.found.whole.clone(),
        there: env.chosen,
        ..Default::default()
    };
    #[cfg(test)]
    before_writing();
    // (Reading the saves took a while. Where its drive goes, an empty folder may stay.)
    if env.chosen && super::away::is_away(&env.data, folder) {
        return Outcome::Failed("the backup folder isn't there".into());
    }
    match archive::write_about(&path, &plan, &about) {
        Ok(idx) => {
            if let Some(n) = newest
                && archive::read_index(&n.path).is_ok_and(|old| old.same_saves(&idx))
            {
                // Just made, the same as the newest: not kept.
                let _ = std::fs::remove_file(&path);
                return Outcome::Same;
            }
            // (A memory card that is a folder, or a save that is one: its files belong together, and each was read by itself.)
            let card = l.emu.as_ref().is_some_and(super::emu::Saves::is_card);
            if (card || !l.found.whole.is_empty()) && !as_found(g, env, &l.found.unread, &idx) {
                let _ = std::fs::remove_file(&path);
                let what = if card { "the memory card changed while it was copied" } else { CHANGED_FOLDER };
                return Outcome::Changing(what.into());
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            made.push(path);
            if l.only_settings { Outcome::Settings(size) } else { Outcome::Made(size) }
        }
        Err(e @ archive::Error::Changing(_)) => Outcome::Changing(e.to_string()),
        Err(e) => {
            // What went wrong, without the file (it may be in a folder of the player's settings).
            let what = match &e {
                archive::Error::Read(_, io) => format!("a save file couldn't be read ({:?})", io.kind()),
                archive::Error::Write(io) => format!("the backup couldn't be written ({:?})", io.kind()),
                archive::Error::Damaged(_) => "the backup didn't read back correctly".into(),
                archive::Error::Changing(_) => "a save file changed while it was copied".into(),
                archive::Error::Empty => "nothing to back up (no save file could go in)".into(),
            };
            log::info!("save backups: {}: {what}", g.game.name);
            Outcome::Failed(e.to_string())
        }
    }
}

/// Said before a restore of folders that are one save each.
const WHOLE_FOLDER: &str = "The save folder goes back whole, as it was then: files the game made in it since go too.";

/// Why no backup was made of a folder that is one save.
const CHANGED_FOLDER: &str = "its save folder changed while it was copied";

/// What is found of the game's saves now is what the backup `idx` has (`unread`: folders left out of it).
fn as_found(g: &GameInfo, env: &Env, unread: &[PathBuf], idx: &archive::Index) -> bool {
    let l = find::locate(g, env, None);
    l.found.unread == unread && !changed_since(&l.found, idx, &[], g.ignores_case(false), &Hashes::default())
}

/// What may be writing a game's saves: [`process_in`] looks for it.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// The game's own folders (prefix, install folder) and the prefixes the save folders are in.
    pub dirs: Vec<PathBuf>,
    /// The save folders.
    pub roots: Vec<PathBuf>,
    pub steam_appid: Option<u64>,
    /// Wine's default prefix (`~/.wine`), when a save folder is in it: Wine run without
    /// WINEPREFIX uses it.
    pub default_prefix: Option<PathBuf>,
    /// Emulators by their names, whatever started them, and the home folder their settings are in.
    pub named: Option<Named>,
}

/// [`Watch::named`].
#[derive(Clone, Debug)]
pub struct Named {
    /// How their programs' names start, in lower case.
    pub programs: Vec<String>,
    pub home: PathBuf,
}

impl Named {
    /// None: there are no names to look for.
    fn of(programs: Vec<String>, home: &Path) -> Option<Named> {
        (!programs.is_empty()).then(|| Named { programs, home: home.to_path_buf() })
    }
}

impl Watch {
    /// [`Watch::named`] for a game with these saves, when Lodestar knows its emulator's saves: a wrapper or a start
    /// script runs another file than the one Lodestar knows, and a Flatpak has no scope of its own without systemd.
    fn named(saves: &super::emu::Saves, home: &Path) -> Option<Named> {
        Named::of(saves.called.iter().map(|p| p.to_string()).collect(), home)
    }

    /// The names of [`Watch::named`].
    fn names(&self) -> Vec<String> {
        self.named.as_ref().map(|n| n.programs.clone()).unwrap_or_default()
    }

    pub fn of(roots: &[PathBuf], mut dirs: Vec<PathBuf>, steam_appid: Option<u64>, home: &Path) -> Watch {
        for r in roots {
            // A save folder in a Wine prefix: the prefix is the folder holding `drive_c`.
            let mut p = PathBuf::new();
            for c in r.components() {
                if c.as_os_str() == "drive_c" {
                    if !dirs.contains(&p) {
                        dirs.push(p.clone());
                    }
                    break;
                }
                p.push(c);
            }
        }
        let wine = home.join(".wine");
        let default_prefix = dirs.contains(&wine).then_some(wine);
        Watch { dirs, roots: roots.to_vec(), steam_appid, default_prefix, named: None }
    }
}

/// A process that may write the saves: its program or working folder is inside one of
/// `w.dirs`, its WINEPREFIX / Steam compat folder is one of them, it is Wine on the default prefix
/// when that is one of them, it is the Steam game (`SteamAppId` …), it is the AppImage or the
/// Flatpak (by its folder in `~/.var/app`) in `w.dirs`, it is called as `w.named` says and has the home
/// folder there, or it has a file open in a save folder. Its name.
pub fn process_in(proc_root: &Path, w: &Watch) -> Option<String> {
    let me = std::process::id().to_string();
    let rd = std::fs::read_dir(proc_root).ok()?;
    let appid = w.steam_appid.map(|i| i.to_string());
    let flatpaks: Vec<String> = w
        .dirs
        .iter()
        .filter(|d| d.parent().is_some_and(|p| p.ends_with(".var/app")))
        .filter_map(|d| Some(format!("/app-flatpak-{}-", d.file_name()?.to_str()?)))
        .collect();
    let under = |t: &Path, dirs: &[PathBuf]| t.is_absolute() && dirs.iter().any(|d| t.starts_with(d));
    for e in rd.flatten() {
        let name = e.file_name();
        let pid = name.to_string_lossy();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == me {
            continue;
        }
        // A test sees only the programs of its own session: the computer's owner may have a game open.
        #[cfg(test)]
        if proc_root == Path::new("/proc") && !tests::of_this_session(&pid) {
            continue;
        }
        let p = e.path();
        let comm = std::fs::read_to_string(p.join("comm")).unwrap_or_default().trim().to_string();
        let exe = std::fs::read_link(p.join("exe"));
        let called = |program: &str| {
            let exe = exe.as_deref().ok().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
            let is = |n: &str| n.trim_start_matches('.').to_lowercase().starts_with(program);
            is(&comm) || exe.is_some_and(|n| is(&n))
        };
        let by_name = w.named.as_ref().is_some_and(|n| n.programs.iter().any(|p| called(p)));
        let wine = w.default_prefix.is_some() && comm.starts_with("wine");
        // One that has ended keeps its name until its parent notices, but has no program any more.
        let ended = |exe: &std::io::Result<PathBuf>| {
            (by_name || wine) && exe.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        };
        if ended(&exe) {
            continue;
        }
        let inside = |link: &str| std::fs::read_link(p.join(link)).is_ok_and(|t| under(&t, &w.dirs));
        let mut env = std::fs::read(p.join("environ"));
        // One that is just being started has its name a moment before its environment, which says whose it is.
        for _ in 0..20 {
            if !(by_name || wine) || !env.as_ref().is_ok_and(Vec::is_empty) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            env = std::fs::read(p.join("environ"));
            if ended(&std::fs::read_link(p.join("exe"))) {
                break;
            }
        }
        if env.as_ref().is_ok_and(Vec::is_empty) && ended(&std::fs::read_link(p.join("exe"))) {
            continue;
        }
        let env = env.unwrap_or_default();
        let mut has_prefix = false;
        let mut other_home = false;
        let env_says = crate::procfs::env_entries(&env).any(|(k, v)| {
            let path = Path::new(std::ffi::OsStr::from_bytes(v));
            if k == b"WINEPREFIX" {
                has_prefix = true;
            }
            // (With another home it has other settings and saves. `/home` may be a link.)
            if k == b"HOME"
                && let Some(Named { home, .. }) = &w.named
            {
                let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                other_home = path != home && real(path) != real(home);
            }
            let prefix = (k == b"WINEPREFIX" || k == b"STEAM_COMPAT_DATA_PATH")
                && path.is_absolute()
                && path.components().count() > 2
                && w.dirs.iter().any(|d| path == d || d.starts_with(path));
            let steam = (k == b"SteamAppId" || k == b"SteamGameId" || k == b"STEAM_COMPAT_APP_ID")
                && appid.as_deref().is_some_and(|a| v == a.as_bytes());
            prefix || steam || (k == b"APPIMAGE" && w.dirs.iter().any(|d| d == path))
        });
        let flatpak = !flatpaks.is_empty()
            && std::fs::read_to_string(p.join("cgroup")).is_ok_and(|c| flatpaks.iter().any(|f| c.contains(f)));
        let by_name = by_name && !other_home;
        let default_wine = wine && !has_prefix;
        let open_file = !w.roots.is_empty()
            && std::fs::read_dir(p.join("fd"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| under(&t, &w.roots)));
        if inside("exe") || inside("cwd") || env_says || flatpak || by_name || default_wine || open_file {
            return Some(comm).filter(|s| !s.is_empty()).or(Some(format!("process {pid}")));
        }
    }
    None
}

#[cfg(test)]
mod emu_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_process_in_the_games_folders_is_seen() {
        let t = tempfile::tempdir().unwrap();
        let proc_root = t.path().join("proc");
        let game = t.path().join("games/MadeUp");
        let pfx = t.path().join("pfx");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&pfx).unwrap();
        let p1 = proc_root.join("100");
        fs::create_dir_all(&p1).unwrap();
        std::os::unix::fs::symlink("/usr/bin/bash", p1.join("exe")).unwrap();
        std::os::unix::fs::symlink("/home", p1.join("cwd")).unwrap();
        fs::write(p1.join("comm"), "bash\n").unwrap();
        let watch = |dirs: Vec<PathBuf>| Watch { dirs, ..Default::default() };
        assert_eq!(process_in(&proc_root, &watch(vec![game.clone(), pfx.clone()])), None);
        let p2 = proc_root.join("200");
        fs::create_dir_all(&p2).unwrap();
        std::os::unix::fs::symlink(game.join("game.x86_64"), p2.join("exe")).unwrap();
        fs::write(p2.join("comm"), "game.x86_64\n").unwrap();
        assert_eq!(process_in(&proc_root, &watch(vec![game.clone()])).as_deref(), Some("game.x86_64"));
        let p3 = proc_root.join("300");
        fs::create_dir_all(&p3).unwrap();
        fs::write(p3.join("environ"), format!("A=1\0WINEPREFIX={}\0", pfx.display())).unwrap();
        fs::write(p3.join("comm"), "wineserver\n").unwrap();
        assert_eq!(process_in(&proc_root, &watch(vec![pfx.clone()])).as_deref(), Some("wineserver"));
    }

    /// An emulator, however it is installed and whoever started it.
    #[test]
    fn an_open_emulator_is_seen() {
        let t = tempfile::tempdir().unwrap();
        let proc_root = t.path().join("proc");
        let mk = |pid: &str, exe: &str, environ: &str, cgroup: &str| {
            let p = proc_root.join(pid);
            fs::create_dir_all(&p).unwrap();
            std::os::unix::fs::symlink(exe, p.join("exe")).unwrap();
            fs::write(p.join("comm"), format!("c{pid}\n")).unwrap();
            fs::write(p.join("environ"), environ).unwrap();
            fs::write(p.join("cgroup"), cgroup).unwrap();
        };
        let scope = |id: &str| format!("0::/user.slice/user@1000.service/app.slice/app-flatpak-{id}-4242.scope\n");
        mk("10", "/usr/bin/retroarch", "A=1\0", "0::/\n");
        mk("20", "/tmp/.mount_x/usr/bin/retroarch", "APPIMAGE=/home/x/Apps/RetroArch.AppImage\0", "0::/\n");
        mk("30", "/app/bin/retroarch", "", &scope("org.libretro.RetroArch"));
        let seen = |d: &str| process_in(&proc_root, &Watch { dirs: vec![d.into()], ..Default::default() });
        assert_eq!(seen("/usr/bin/retroarch").as_deref(), Some("c10"));
        assert_eq!(seen("/home/x/Apps/RetroArch.AppImage").as_deref(), Some("c20"));
        assert_eq!(seen("/home/x/.var/app/org.libretro.RetroArch").as_deref(), Some("c30"));
        for d in ["/usr/bin/retro", "/home/x/Apps", "/home/x/.var/app/org.libretro.Retro"] {
            assert_eq!(seen(d), None, "{d}");
        }
    }

    pub(super) fn of_this_session(pid: &str) -> bool {
        // SAFETY: getsid is a plain system call.
        let mine = unsafe { libc::getsid(0) };
        pid.parse().ok().and_then(crate::procfs::read_stat).is_some_and(|p| p.sid == mine)
    }

    /// A game the owner plays while the tests run is none of theirs; a stand-in of the test's own is seen.
    #[test]
    fn tests_see_only_their_own_programs() {
        use std::os::unix::process::CommandExt;
        let t = tempfile::tempdir().unwrap();
        let w = Watch { dirs: vec![t.path().into()], ..Default::default() };
        let seen = |apart: bool| {
            let mut c = std::process::Command::new("sleep");
            c.arg("60").current_dir(t.path());
            if apart {
                // SAFETY: setsid is async-signal-safe and touches no memory.
                unsafe {
                    c.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) })
                };
            }
            let mut open = c.spawn().unwrap();
            wait_for_name(&open, "sleep");
            let seen = process_in(Path::new("/proc"), &w);
            open.kill().unwrap();
            open.wait().unwrap();
            seen
        };
        assert_eq!(seen(false).as_deref(), Some("sleep"));
        assert_eq!(seen(true), None);
    }

    /// Wait until `program` is the program called `name`: for a moment after `spawn` came back, `/proc` still shows the
    /// one that started it.
    pub(super) fn wait_for_name(program: &std::process::Child, name: &str) {
        let start = std::time::Instant::now();
        let comm = format!("/proc/{}/comm", program.id());
        // (Linux keeps 15 letters of it.)
        let name = &name[..name.len().min(15)];
        while fs::read_to_string(&comm).unwrap().trim() != name {
            assert!(start.elapsed().as_secs() < 20, "{name} doesn't start");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// One that has ended says nothing of its home folder or prefix any more, but keeps its name until its parent
    /// notices.
    #[test]
    fn a_retroarch_or_wine_that_has_ended_is_not_seen() {
        let t = tempfile::tempdir().unwrap();
        let named = Named { programs: vec!["retroarch".into()], home: t.path().into() };
        let w = Watch { named: Some(named), default_prefix: Some(t.path().into()), ..Default::default() };
        for name in ["retroarch", "wineserver"] {
            let exe = t.path().join(name);
            fs::copy("/bin/sleep", &exe).unwrap();
            crate::test_support::chmod_exe(&exe);
            let mut its = std::process::Command::new(&exe);
            let mut open = its.arg("60").env("HOME", t.path()).spawn().unwrap();
            wait_for_name(&open, name);
            // (Only this process: others run on the computer.)
            let proc_root = t.path().join(format!("proc-{name}"));
            fs::create_dir(&proc_root).unwrap();
            std::os::unix::fs::symlink(format!("/proc/{}", open.id()), proc_root.join("10")).unwrap();
            assert_eq!(process_in(&proc_root, &w).as_deref(), Some(name));
            open.kill().unwrap();
            let start = std::time::Instant::now();
            while crate::procfs::read_stat(open.id() as i32).is_some_and(|p| !p.zombie) {
                assert!(start.elapsed().as_secs() < 20, "{name} doesn't end");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(process_in(&proc_root, &w), None, "{name}");
            open.wait().unwrap();
        }
    }

    /// The program that runs isn't always the file Lodestar knows: a wrapper's, a start script's, or
    /// a Flatpak's without systemd.
    #[test]
    fn an_open_retroarch_is_seen_by_its_name() {
        let t = tempfile::tempdir().unwrap();
        let mk = |n: &str, comm: &str, exe: &str, home: &str| {
            let proc_root = t.path().join(n);
            let p = proc_root.join("10");
            fs::create_dir_all(&p).unwrap();
            std::os::unix::fs::symlink(exe, p.join("exe")).unwrap();
            fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(p.join("environ"), format!("A=1\0HOME={home}\0")).unwrap();
            fs::write(p.join("cgroup"), "0::/\n").unwrap();
            proc_root
        };
        let home = PathBuf::from("/home/x");
        let w = Watch { dirs: vec!["/nix/store/a-with-cores/bin/retroarch".into()], ..Default::default() };
        let named = Watch { named: Some(Named { programs: vec!["retroarch".into()], home }), ..w.clone() };
        for (n, comm, exe) in [
            ("wrapper", "retroarch", "/nix/store/b-bare/bin/retroarch"),
            ("wrapped", ".retroarch-wrap", "/nix/store/c/bin/.retroarch-wrapped"),
            ("flatpak", "retroarch", "/app/bin/retroarch"),
            ("appimage", "AppRun", "/tmp/.mount_y/usr/bin/RetroArch"),
        ] {
            let root = mk(n, comm, exe, "/home/x");
            assert_eq!(process_in(&root, &w), None, "{n}: not by its path");
            assert_eq!(process_in(&root, &named).as_deref(), Some(comm), "{n}");
        }
        let other = mk("other home", "retroarch", "/opt/retroarch", "/home/y");
        assert_eq!(process_in(&other, &named), None);
        let else_ = mk("another program", "retro", "/usr/bin/retro", "/home/x");
        assert_eq!(process_in(&else_, &named), None);
        // PCSX2, for its memory cards.
        let pcsx2 = mk("pcsx2", "AppRun", "/tmp/.mount_z/usr/bin/pcsx2-qt", "/home/x");
        assert_eq!(process_in(&pcsx2, &named), None);
        let of = Named { programs: vec!["melonds".into(), "pcsx2".into()], home: "/home/x".into() };
        assert_eq!(process_in(&pcsx2, &Watch { named: Some(of), ..w }).as_deref(), Some("AppRun"));
    }

    #[test]
    fn a_steam_game_wine_on_the_default_prefix_and_open_files_are_seen() {
        let t = tempfile::tempdir().unwrap();
        let proc_root = t.path().join("proc");
        let home = t.path().join("home");
        let saves = home.join(".wine/drive_c/users/me/Documents/MadeUp");
        let other = home.join(".local/share/Other");
        let mk = |pid: &str, comm: &str, env: &str| {
            let p = proc_root.join(pid);
            fs::create_dir_all(p.join("fd")).unwrap();
            std::os::unix::fs::symlink(format!("/usr/bin/{comm}"), p.join("exe")).unwrap();
            fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(p.join("environ"), env).unwrap();
            p
        };
        mk("10", "bash", "HOME=/x\0");
        // Nothing yet.
        let w = Watch::of(std::slice::from_ref(&saves), vec![], Some(4242), &home);
        assert_eq!(w.dirs, [home.join(".wine")]);
        assert_eq!(process_in(&proc_root, &w), None);
        // The Steam game (a native one: no prefix, no install folder known).
        mk("20", "madeup", "SteamAppId=4242\0");
        assert_eq!(process_in(&proc_root, &w).as_deref(), Some("madeup"));
        fs::remove_dir_all(proc_root.join("20")).unwrap();
        // Another Steam game isn't.
        mk("21", "other", "SteamAppId=999\0");
        assert_eq!(process_in(&proc_root, &w), None);
        // Wine without WINEPREFIX uses ~/.wine.
        mk("30", "wineserver", "HOME=/x\0");
        assert_eq!(process_in(&proc_root, &w).as_deref(), Some("wineserver"));
        let w2 = Watch::of(std::slice::from_ref(&other), vec![], None, &home);
        assert_eq!(process_in(&proc_root, &w2), None, "~/.wine isn't watched for saves outside it");
        fs::remove_dir_all(proc_root.join("30")).unwrap();
        // A program with a save file open.
        let p = mk("40", "editor", "");
        std::os::unix::fs::symlink(other.join("slot.sav"), p.join("fd/3")).unwrap();
        assert_eq!(process_in(&proc_root, &w2).as_deref(), Some("editor"));
    }

    pub(super) fn test_ctx(root: &Path) -> Ctx {
        Ctx {
            folder: root.join("backups"),
            chosen: false,
            limits: Arc::new(Mutex::new(Limits { keep: super::super::rules::Keep::Last(10), ..Default::default() })),
            paths: crate::config::Paths {
                home: root.join("home"),
                config_dir: root.join("config"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
            },
            scan: Default::default(),
            online: false,
            cloud_backed: vec![],
            turn: None,
        }
    }

    fn env_at(home: &Path) -> Env {
        Env {
            home: home.to_path_buf(),
            xdg_data: home.join(".local/share"),
            xdg_config: home.join(".config"),
            never: vec![home.join("backups")],
            ..Default::default()
        }
    }

    /// While a restore replaces the files, some are the backup's and some still those it replaces: a game that started
    /// then would read both. (It is seen, and all go back to what they were, but only after it may have read them.)
    #[test]
    fn a_game_started_during_a_restore_would_read_two_sets_of_saves() {
        let t = tempfile::tempdir().unwrap();
        let ctx = test_ctx(t.path());
        let saves = ctx.paths.home.join("my-saves");
        fs::create_dir_all(&saves).unwrap();
        let file = |n: usize| saves.join(format!("{n}.sav"));
        let all = move |saves: &Path| -> Vec<String> {
            (0..6).filter_map(|n| fs::read_to_string(saves.join(format!("{n}.sav"))).ok()).collect()
        };
        let g = GameInfo {
            id: 7,
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        (0..6).for_each(|n| fs::write(file(n), "then").unwrap());
        let env = env_at(&ctx.paths.home);
        assert!(matches!(back_up(&g, &env, None, &ctx.folder, Kind::Manual, 100, true), Outcome::Made(_)));
        let backup = store::list_game(&ctx.folder, &g.game, &g.split).remove(0).path;
        (0..6).for_each(|n| fs::write(file(n), "now, longer").unwrap());
        let (mut mixed, mut nth) = (0, 0);
        loop {
            nth += 1;
            let running = Arc::new(Mutex::new(HashSet::new()));
            let read = std::rc::Rc::new(std::cell::RefCell::new(None));
            let (mut n, game, had, at) = (0, running.clone(), read.clone(), saves.clone());
            WHEN_LOOKED.set(Some(Box::new(move || {
                n += 1;
                if n == nth {
                    game.lock().insert(7);
                    *had.borrow_mut() = Some(all(&at));
                }
            })));
            let got = std::cell::RefCell::new(None);
            let job = Job::Restore { game: g.clone(), backup: backup.clone(), agreed: vec![] };
            let send = |d| {
                if let Done::Restored { result, .. } = d {
                    *got.borrow_mut() = Some(result.is_ok());
                }
            };
            do_job(&ctx, job, &mut None, &running, &send, &|| false);
            WHEN_LOOKED.set(None);
            let Some(read) = read.take() else {
                assert_eq!(got.take(), Some(true));
                break;
            };
            mixed += usize::from(read.iter().any(|f| f == "then") && read.iter().any(|f| f != "then"));
            assert_eq!(got.take(), Some(false), "{nth}");
            assert_eq!(all(&saves), vec!["now, longer"; 6], "{nth}: all as they were");
        }
        assert!(mixed > 0, "at one of {nth} moments");
        assert_eq!(all(&saves), vec!["then"; 6]);
    }

    /// A save written again with the same bytes isn't a change (its page would say "changed since
    /// the last backup" for good, as no new backup is made of it); other bytes of that size are.
    #[test]
    fn a_save_written_again_unchanged_is_not_a_change() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join("my-saves");
        fs::create_dir_all(&saves).unwrap();
        let file = saves.join("a.sav");
        let write = |text: &str, time: u64| {
            fs::write(&file, text).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(time);
            fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
        };
        let g = GameInfo {
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        let changed = || look(&g, &env, None, &folder, false).changed;
        write("one", 1_000);
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 5_000, true), Outcome::Made(_)));
        assert_eq!(changed(), Some(false));
        write("one", 9_000);
        assert_eq!(changed(), Some(false));
        write("two", 9_500);
        assert_eq!(changed(), Some(true));
        write("longer", 1_000);
        assert_eq!(changed(), Some(true));
        write("one", 1_000);
        fs::write(saves.join("b.sav"), b"new").unwrap();
        assert_eq!(changed(), Some(true));
        fs::remove_file(saves.join("b.sav")).unwrap();
        // One with a name no backup can hold doesn't count.
        let odd = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"bad\xff.sav");
        if fs::write(saves.join(odd), b"x").is_ok() {
            assert_eq!(changed(), Some(false));
        }
    }

    #[test]
    fn unchanged_saves_make_no_new_backup() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join("my-saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let g = GameInfo {
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 100, true), Outcome::Made(_)));
        let dir = store::game_dir(&folder, &g.game);
        let names = |d: &Path| {
            let mut v: Vec<_> = fs::read_dir(d).unwrap().flatten().map(|e| e.file_name()).collect();
            v.sort();
            v
        };
        let before = names(&dir);
        assert_eq!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 200, true), Outcome::Same);
        assert_eq!(names(&dir), before, "nothing written, not even for a moment's check");
        // A file added, or the same file with other bytes: a change.
        fs::write(saves.join("b.sav"), b"new").unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 250, true), Outcome::Made(_)));
        fs::remove_file(saves.join("b.sav")).unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 260, true), Outcome::Made(_)));
        fs::write(saves.join("a.sav"), b"two").unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::AfterPlay, 300, true), Outcome::Made(_)));
        assert_eq!(store::list_game(&folder, &g.game, &g.split).len(), 4);
        let nothing = GameInfo { game: g.game.clone(), ..Default::default() };
        assert_eq!(
            back_up(&nothing, &env, None, &folder, Kind::Manual, 400, true),
            Outcome::NoSaves { known: false, why: super::super::report::Why::NoEntry }
        );
        // The game's files are as they were.
        assert_eq!(fs::read(saves.join("a.sav")).unwrap(), b"two");
    }

    /// An emulated game's backup never takes a ROM, key or BIOS file, whatever found it (here a
    /// folder of the player's holding all of them); a PC game's takes its folder whole, as ever.
    #[test]
    fn an_emulated_games_backup_leaves_out_roms_and_keys() {
        use crate::saves::emu::{EmuGame, guard::Roms};
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let all = home.join("all");
        fs::create_dir_all(&all).unwrap();
        for f in ["Quest.gba", "Quest.srm", "keys.txt", "prod.keys", "scph5501.bin"] {
            fs::write(all.join(f), f).unwrap();
        }
        let rom = crate::model::EmuRef { rom: all.join("Quest.gba"), ..Default::default() };
        let game = Arc::new(crate::model::Game { emu: Some(rom), ..crate::model::Game::blank("Quest") });
        let info = |source: &str, emu| GameInfo {
            game: archive::GameRef { source: source.into(), source_id: "1".into(), name: "Quest".into() },
            own: vec![all.clone()],
            emu,
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        let backed_up = |g: &GameInfo| {
            assert!(matches!(back_up(g, &env, None, &folder, Kind::Manual, 100, true), Outcome::Made(_)));
            let made = store::list_game(&folder, &g.game, &g.split).remove(0);
            let mut v: Vec<String> =
                archive::read_index(&made.path).unwrap().files.into_iter().map(|f| f.rel).collect();
            v.sort();
            v
        };
        let roms = Some(Arc::new(Roms::of([&*game])));
        assert_eq!(
            backed_up(&info("emulator", Some(EmuGame { game: game.clone(), reg: None, roms, alike: vec![] }))),
            ["Quest.srm"]
        );
        assert_eq!(
            backed_up(&info("manual", None)),
            ["Quest.gba", "Quest.srm", "keys.txt", "prod.keys", "scph5501.bin"]
        );
        // The library's game files not given: nothing is taken for a save.
        let unknown = info("emulator", Some(EmuGame { game, reg: None, roms: None, alike: vec![] }));
        let before = store::list_all(&folder, &Default::default());
        assert!(matches!(back_up(&unknown, &env, None, &folder, Kind::Manual, 200, true), Outcome::NoSaves { .. }));
        assert_eq!(store::list_all(&folder, &Default::default()), before);
    }

    /// What a game came with isn't a save: Rayman 2 (GOG, through Heroic, never played) ships an
    /// empty `dummy.txt` in its save and options folders and its default `ubi.ini`, which the list
    /// calls settings. No backup is kept until it has a save; then it is backed up as before.
    #[test]
    fn a_game_with_only_the_files_it_came_with_has_no_saves_yet() {
        use super::super::manifest::{Data, Entry, FileEntry, When};
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let base = home.join("Games/Heroic/Rayman 2");
        fs::create_dir_all(base.join("Data/Options")).unwrap();
        fs::create_dir_all(base.join("Data/SaveGame")).unwrap();
        fs::write(base.join("Data/Options/dummy.txt"), b"").unwrap();
        fs::write(base.join("Data/SaveGame/dummy.txt"), b"").unwrap();
        fs::write(base.join("ubi.ini"), vec![b'x'; 141]).unwrap();
        fs::write(base.join("Rayman2.exe"), b"MZ").unwrap();
        let win = vec![When { os: Some("windows".into()), store: None }];
        let file = |path: &str, tag: &str| FileEntry { path: path.into(), tags: vec![tag.into()], when: win.clone() };
        let m = Manifest::new(Data {
            games: vec![Entry {
                name: "Rayman 2: The Great Escape".into(),
                files: vec![
                    file("<base>/Data/Options", "config"),
                    file("<base>/Data/SaveGame", "save"),
                    file("<base>/ubi.ini", "config"),
                    file("<winDir>/Ubisoft/ubi.ini", "config"),
                ],
                install_dirs: vec!["Rayman 2 - The Great Escape".into()],
                steam: vec![15060],
                gog: vec![1207658940],
                ..Default::default()
            }],
            ..Default::default()
        });
        let g = GameInfo {
            game: archive::GameRef {
                source: "heroic".into(),
                source_id: "gog-1207658940".into(),
                name: "Rayman 2: The Great Escape".into(),
            },
            names: vec!["Rayman 2: The Great Escape".into()],
            gog_id: Some(1207658940),
            install_dir: Some(base.clone()),
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        let l = find::locate(&g, &env, Some(&m));
        assert_eq!((l.found.file_count(), l.shipped), (3, true), "{:?}", l.found.roots);
        let shipped = Outcome::NoSaves { known: true, why: super::super::report::Why::Shipped };
        assert_eq!(back_up(&g, &env, Some(&m), &folder, Kind::Manual, 100, true), shipped);
        assert_eq!(back_up(&g, &env, Some(&m), &folder, Kind::AfterPlay, 100, true), shipped);
        assert!(store::list_game(&folder, &g.game, &g.split).is_empty(), "no backup kept");
        assert_eq!(survey(std::slice::from_ref(&g), &env, Some(&m), &[]), [(0, g.game.name.clone(), shipped)]);
        // Only the settings it came with, no placeholder: backed up as before (a game may keep
        // nothing else).
        fs::remove_file(base.join("Data/Options/dummy.txt")).unwrap();
        fs::remove_file(base.join("Data/SaveGame/dummy.txt")).unwrap();
        assert!(!find::locate(&g, &env, Some(&m)).shipped);
        fs::write(base.join("Data/SaveGame/dummy.txt"), b"").unwrap();
        // The first save: backed up, placeholder and settings with it.
        fs::write(base.join("Data/SaveGame/Slot1.sav"), b"level 3").unwrap();
        assert!(!find::locate(&g, &env, Some(&m)).shipped);
        assert!(matches!(back_up(&g, &env, Some(&m), &folder, Kind::AfterPlay, 200, true), Outcome::Made(_)));
        // A folder of the player's is theirs: what is in it is backed up, empty or not.
        fs::remove_file(base.join("Data/SaveGame/Slot1.sav")).unwrap();
        let mine = GameInfo { own: vec![base.join("Data/SaveGame")], ..g.clone() };
        assert!(!find::locate(&mine, &env, Some(&m)).shipped);
    }

    /// A game whose store keeps its saves in its cloud is left out of backups of many games and
    /// after playing; backed up by hand, with its source chosen, or with a folder of the player's.
    #[test]
    fn cloud_saved_games_are_left_out_unless_chosen() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join(".local/share/cloudy");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let m = Manifest::new(super::super::manifest::Data {
            games: vec![super::super::manifest::Entry {
                name: "Cloudy".into(),
                files: vec![super::super::manifest::FileEntry {
                    path: "<xdgData>/cloudy".into(),
                    ..Default::default()
                }],
                cloud: vec!["origin".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let g = GameInfo {
            game: archive::GameRef { source: "ea".into(), source_id: "1".into(), name: "Cloudy".into() },
            names: vec!["Cloudy".into()],
            stores: find::list_stores(crate::model::Source::Ea),
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        let after = |backed: &[CloudSource], now| {
            let (mut made, mut seen, mut unread) = Default::default();
            back_up_into(&g, &env, Some(&m), &folder, Kind::AfterPlay, now, backed, &mut made, &mut seen, &mut unread)
        };
        assert_eq!(after(&[], 100), Outcome::Cloud("origin", CloudSource::Ea));
        // Another source chosen: still left out.
        assert_eq!(after(&[CloudSource::Steam, CloudSource::Heroic], 150), Outcome::Cloud("origin", CloudSource::Ea));
        assert!(store::list_game(&folder, &g.game, &g.split).is_empty());
        assert!(matches!(back_up(&g, &env, Some(&m), &folder, Kind::Manual, 200, false), Outcome::Made(_)));
        // Its source chosen: backed up with the others.
        fs::write(saves.join("a.sav"), b"two").unwrap();
        assert!(matches!(after(&[CloudSource::Ea], 250), Outcome::Made(_)));
        // Settings count it under its source, not a game with a folder of the player's nor one
        // bought elsewhere.
        let own = GameInfo { own: vec![saves.clone()], ..g.clone() };
        let other = GameInfo { stores: &[], ..g.clone() };
        assert_eq!(cloud_counts(&[g.clone(), own, other], &env, Some(&m)), [(CloudSource::Ea, 1)]);
        // The player's own folder for it: chosen, so backed up with the others too.
        let own = GameInfo { own: vec![saves.clone()], ..g.clone() };
        assert_eq!(back_up(&own, &env, Some(&m), &folder, Kind::AfterPlay, 300, true), Outcome::Same);
        // Bought elsewhere (no store's cloud keeps it): backed up.
        let other = GameInfo { stores: &[], ..g };
        assert_eq!(back_up(&other, &env, Some(&m), &folder, Kind::AfterPlay, 400, true), Outcome::Same);
    }

    /// A game added to Lutris by hand has only its program's folders: its save folder is named by the outer one,
    /// so that it is found where the game is on another computer.
    #[test]
    fn a_save_folder_beside_a_hand_added_program_is_named_by_the_games_folder() {
        use super::super::manifest::{Data, Entry, FileEntry};
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let own = home.join("Games/Valley");
        for f in ["bin/valley", "saves/a.sav"] {
            fs::create_dir_all(own.join(f).parent().unwrap()).unwrap();
            fs::write(own.join(f), b"one").unwrap();
        }
        let files = vec![FileEntry { path: "<base>/saves".into(), ..Default::default() }];
        let games = vec![Entry { name: "Valley".into(), files, ..Default::default() }];
        let m = Manifest::new(Data { games, ..Default::default() });
        let g = GameInfo {
            game: archive::GameRef { source: "lutris".into(), source_id: "1".into(), name: "Valley".into() },
            names: vec!["Valley".into()],
            bases: vec![own.join("bin"), own],
            ..Default::default()
        };
        let folder = home.join("backups");
        assert!(matches!(back_up(&g, &env_at(&home), Some(&m), &folder, Kind::Manual, 100, false), Outcome::Made(_)));
        let made = store::list_game(&folder, &g.game, &g.split);
        let idx = archive::read_index(&made[0].path).unwrap();
        assert_eq!(idx.roots.iter().map(|r| r.portable.as_str()).collect::<Vec<_>>(), ["<base>/saves"]);
    }

    /// The Save backups page's list of games a backup of many games leaves out: the same games
    /// and reasons the backup gives, and nothing made.
    #[test]
    fn the_survey_names_the_games_back_up_all_leaves_out() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join(".local/share/cloudy");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let entry = |name: &str, dir: &str, cloud: &str| super::super::manifest::Entry {
            name: name.into(),
            files: vec![super::super::manifest::FileEntry { path: format!("<xdgData>/{dir}"), ..Default::default() }],
            cloud: if cloud.is_empty() { vec![] } else { vec![cloud.into()] },
            ..Default::default()
        };
        let m = Manifest::new(super::super::manifest::Data {
            games: vec![
                entry("Cloudy", "cloudy", "origin"),
                entry("Nothing", "nothing", ""),
                entry("Plain", "cloudy", ""),
            ],
            ..Default::default()
        });
        let game = |id: i64, name: &str, source: &str, stores| GameInfo {
            id,
            game: archive::GameRef { source: source.into(), source_id: id.to_string(), name: name.into() },
            names: vec![name.into()],
            stores,
            ..Default::default()
        };
        let ea = find::list_stores(crate::model::Source::Ea);
        let games = [
            game(1, "Cloudy", "ea", ea),
            game(2, "Nothing", "ea", ea),
            game(3, "Unknown", "ea", ea),
            game(4, "Plain", "ea", ea),
        ];
        let env = env_at(&home);
        let s = survey(&games, &env, Some(&m), &[]);
        use super::super::report::Why;
        assert_eq!(
            s,
            [
                (1, "Cloudy".to_string(), Outcome::Cloud("origin", CloudSource::Ea)),
                (2, "Nothing".to_string(), Outcome::NoSaves { known: true, why: Why::NothingThere }),
                (3, "Unknown".to_string(), Outcome::NoSaves { known: false, why: Why::NoEntry }),
            ]
        );
        // Its source chosen: backed up, so not listed.
        assert_eq!(survey(&games, &env, Some(&m), &[CloudSource::Ea]).len(), 2);
        assert!(!home.join("backups").exists());
    }

    /// The drive goes between two games, or right before a backup is written: nothing is made where it goes,
    /// no backup counts as failed, and the games left are named.
    #[test]
    fn a_drive_that_goes_while_games_are_backed_up() {
        for (at_write, stays) in [(1, true), (1, false), (0, false)] {
            let t = tempfile::tempdir().unwrap();
            // The folder is the very place the drive is mounted.
            let (mount, drive) = (t.path().join("usb"), t.path().join("drive"));
            fs::create_dir(&mount).unwrap();
            let ctx = Ctx { folder: mount.clone(), chosen: true, ..test_ctx(t.path()) };
            let games = ["One", "Two", "Three"].into_iter().zip(1..).map(|(name, id)| {
                let own = t.path().join("saves").join(name);
                fs::create_dir_all(&own).unwrap();
                fs::write(own.join("a.sav"), name).unwrap();
                let game = archive::GameRef { source: "manual".into(), source_id: name.into(), name: name.into() };
                GameInfo { id, game, own: vec![own], ..Default::default() }
            });
            let job = Job::Backup { games: games.collect(), kind: Kind::Timed, by_hand: false };
            let (mut n, from, to) = (0, mount.clone(), drive.clone());
            BEFORE_WRITING.set(Some(Box::new(move || {
                if n == at_write {
                    fs::rename(&from, &to).unwrap();
                    if stays {
                        fs::create_dir(&from).unwrap();
                    }
                }
                n += 1;
            })));
            let got = std::cell::RefCell::new(vec![]);
            do_job(&ctx, job, &mut None, &Default::default(), &|d| got.borrow_mut().push(d), &|| false);
            BEFORE_WRITING.set(None);
            let Some(Done::BackedUp { results, away, .. }) = got.into_inner().pop() else { panic!() };
            assert_eq!(results.len(), at_write, "{results:?}");
            assert!(results.iter().all(|r| matches!(r.2, Outcome::Made(_))));
            let games = (1..).zip(["One", "Two", "Three"].map(String::from)).skip(at_write).collect();
            assert_eq!(away, Some(Away { folder: mount.clone(), games, later: false }));
            assert_eq!(mount.exists(), stays);
            assert!(!stays || fs::read_dir(&mount).unwrap().next().is_none(), "nothing is made there");
            assert_eq!(store::game_dirs(&drive).len(), at_write);
        }
    }

    /// A backup's contents are read from its index, only in the backup folder.
    #[test]
    fn a_backups_contents_are_read_only_in_the_backup_folder() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.sav"), b"slot").unwrap();
        fs::write(root.join("sub/b.sav"), b"bb").unwrap();
        let folder = t.path().join("backups");
        let zip = folder.join("Made-up (steam-1)/2026.zip");
        archive::write(&zip, &archive::tests::plan_of(&root, &["a.sav", "sub/b.sav"])).unwrap();
        let ctx = Ctx { folder: folder.clone(), ..test_ctx(t.path()) };
        let got = std::cell::RefCell::new(vec![]);
        let send = |d: Done| got.borrow_mut().push(d);
        let mut list = None;
        do_job(&ctx, Job::Contents { backup: zip.clone() }, &mut list, &Default::default(), &send, &|| false);
        let elsewhere = t.path().join("elsewhere.zip");
        fs::copy(&zip, &elsewhere).unwrap();
        do_job(&ctx, Job::Contents { backup: elsewhere }, &mut list, &Default::default(), &send, &|| false);
        // Climbing out through the folder's name, or not a zip: refused too.
        let climbs = folder.join("..").join("elsewhere.zip");
        do_job(&ctx, Job::Contents { backup: climbs }, &mut list, &Default::default(), &send, &|| false);
        let not_zip = folder.join("notes.txt");
        fs::write(&not_zip, b"x").unwrap();
        do_job(&ctx, Job::Contents { backup: not_zip }, &mut list, &Default::default(), &send, &|| false);
        let got = got.into_inner();
        let Done::Contents { holds: Ok(h), .. } = &got[0] else { panic!("{got:?}") };
        assert_eq!((h.files, h.bytes, h.folders.len()), (2, 6, 1));
        assert_eq!(h.folders[0].entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["sub", "a.sav"]);
        assert!(got[1..].iter().all(|d| matches!(d, Done::Contents { holds: Err(_), .. })), "{got:?}");
        assert_eq!(got.len(), 4);
    }

    /// The cloud note says what syncs the saves: Heroic does with no question when the game
    /// starts, so it tells the player to turn its sync off before restoring an older save.
    #[test]
    fn the_cloud_note_says_heroic_syncs_with_no_question() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join(".local/share/cloudy");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let cfg = home.join(".config/heroic/GamesConfig");
        fs::create_dir_all(&cfg).unwrap();
        let json = format!(
            r#"{{"111": {{"autoSyncSaves": true, "gogSaves": [{{"name": "a", "location": "{}"}}]}}}}"#,
            saves.display()
        );
        fs::write(cfg.join("111.json"), json).unwrap();
        let m = Manifest::new(super::super::manifest::Data {
            games: vec![super::super::manifest::Entry {
                name: "Cloudy".into(),
                files: vec![super::super::manifest::FileEntry {
                    path: "<xdgData>/cloudy".into(),
                    ..Default::default()
                }],
                cloud: vec!["gog".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let g = GameInfo {
            game: archive::GameRef { source: "gog".into(), source_id: "111".into(), name: "Cloudy".into() },
            names: vec!["Cloudy".into()],
            heroic_app: Some("111".into()),
            stores: find::list_stores(crate::model::Source::Gog),
            syncs: find::Syncs::Heroic,
            ..Default::default()
        };
        let env = Env { heroic: vec![home.join(".config/heroic")], ..env_at(&home) };
        let v = look(&g, &env, Some(&m), &home.join("backups"), true);
        assert_eq!((v.cloud, v.cloud_heroic), (Some("gog"), true));
        // Said left out unless Heroic's games are chosen, or a folder of the player's is added.
        assert_eq!(v.left_out(&[CloudSource::Steam], false), Some("gog"));
        assert_eq!(v.left_out(&[CloudSource::Heroic], false), None);
        assert_eq!(v.left_out(&[], true), None);
        // With no saves found it is one with no saves, not one left out.
        assert_eq!(View { folders: vec![], ..v.clone() }.left_out(&[], false), None);
        assert!(super::super::cloud_note("gog", v.cloud_heroic).contains("turn off \"Sync saves\""));
        let store = GameInfo { syncs: find::Syncs::Store, ..g };
        let v = look(&store, &env, Some(&m), &home.join("backups"), true);
        assert_eq!((v.cloud, v.cloud_heroic), (Some("gog"), false));
    }

    /// With the clock set back, a new backup still comes after the game's newest: a later tidy
    /// (of any job) keeps it as the newest.
    #[test]
    fn a_backup_made_with_the_clock_set_back_comes_after_the_newest() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let saves = home.join("my-saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        let g = GameInfo {
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 5_000, true), Outcome::Made(_)));
        fs::write(saves.join("a.sav"), b"two").unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 1_000, true), Outcome::Made(_)));
        let list = store::list_game(&folder, &g.game, &g.split);
        assert_eq!(list.iter().map(|b| b.created).collect::<Vec<_>>(), [5_001, 5_000]);
        store::enforce(
            &folder,
            None,
            &store::Limits { keep: super::super::rules::Keep::Last(1), ..Default::default() },
            &[],
            now(),
        );
        let kept = store::list_game(&folder, &g.game, &g.split);
        assert_eq!(kept.len(), 1);
        let idx = archive::read_index(&kept[0].path).unwrap();
        assert_eq!(idx.created, 5_001);
    }

    /// A save folder that can't be read: the rest is backed up, it is named, and the backup says it isn't
    /// complete. Once it can be read, one that is complete is made.
    #[test]
    fn a_folder_that_cant_be_read_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let saves = home.join("saves");
        let deep = saves.join("deep");
        fs::create_dir_all(&deep).unwrap();
        fs::write(saves.join("a.sav"), b"one").unwrap();
        fs::write(deep.join("b.sav"), b"two").unwrap();
        let mode = |m| fs::set_permissions(&deep, fs::Permissions::from_mode(m)).unwrap();
        let g = GameInfo {
            game: archive::GameRef { source: "manual".into(), source_id: "1".into(), name: "Made-up".into() },
            own: vec![saves.clone()],
            ..Default::default()
        };
        let (env, folder) = (env_at(&home), home.join("backups"));
        let list = || store::list_game(&folder, &g.game, &g.split);
        // (0o400: its names can be read, what is behind them can't.)
        for (m, now) in [(0o000, 5_000), (0o400, 6_000)] {
            mode(m);
            if fs::metadata(deep.join("b.sav")).is_ok() {
                return mode(0o755); // Root reads everything.
            }
            let (mut made, mut seen, mut unread) = Default::default();
            let r = back_up_into(&g, &env, None, &folder, Kind::Manual, now, &[], &mut made, &mut seen, &mut unread);
            assert!(if now == 5_000 { matches!(r, Outcome::Made(_)) } else { r == Outcome::Same }, "{r:?}");
            let left = [Unread { at: deep.clone(), why: None, but: false }];
            assert_eq!(unread, [(g.id, left.to_vec())]);
            assert_eq!(look(&g, &env, None, &folder, false).unread, left);
            assert_eq!(list().iter().map(|b| (b.files, b.partial)).collect::<Vec<_>>(), [(1, true)]);
        }
        mode(0o755);
        // Nothing in it after all: complete all the same.
        fs::remove_file(deep.join("b.sav")).unwrap();
        assert!(matches!(back_up(&g, &env, None, &folder, Kind::Manual, 7_000, true), Outcome::Made(_)));
        assert_eq!(list().iter().map(|b| (b.files, b.partial)).collect::<Vec<_>>(), [(1, false), (1, true)]);
        assert!(look(&g, &env, None, &folder, false).unread.is_empty());
        // Folders in folders without end.
        let last = (0..40).fold(saves.clone(), |d, i| d.join(format!("d{i}")));
        fs::create_dir_all(&last).unwrap();
        fs::write(last.join("c.sav"), b"three").unwrap();
        assert_eq!(look(&g, &env, None, &folder, false).unread.len(), 1);
    }

    /// Save folders over the file limit are read only in part: no backup is made from them, and
    /// the ones there are kept.
    #[test]
    fn too_many_files_make_no_backup() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let mods = home.join(".local/share/madeup/Mods");
        fs::create_dir_all(&mods).unwrap();
        for i in 0..=crate::saves::walk::MAX_FILES {
            fs::write(mods.join(format!("{i}.package")), b"").unwrap();
        }
        let saves = home.join(".local/share/madeup/saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("slot.save"), b"one").unwrap();
        let m = Manifest::new(super::super::manifest::Data {
            games: vec![super::super::manifest::Entry {
                name: "Made-up Quest".into(),
                files: vec![
                    super::super::manifest::FileEntry { path: "<xdgData>/madeup".into(), ..Default::default() },
                    super::super::manifest::FileEntry { path: "<xdgData>/madeup/saves".into(), ..Default::default() },
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        let g = GameInfo {
            game: archive::GameRef { source: "desktop".into(), source_id: "a".into(), name: "Made-up Quest".into() },
            names: vec!["Made-up Quest".into()],
            ..Default::default()
        };
        let env = env_at(&home);
        let folder = home.join("backups");
        let r = back_up(&g, &env, Some(&m), &folder, Kind::Manual, 100, false);
        assert!(matches!(&r, Outcome::Failed(why) if why.contains("more than 50,000 files")), "{r:?}");
        assert!(store::list_game(&folder, &g.game, &g.split).is_empty());
        // Leaving out the big folder: backed up, without it.
        let made = |g: &GameInfo, at: i64| {
            let r = back_up(g, &env, Some(&m), &folder, Kind::Manual, at, false);
            assert!(matches!(r, Outcome::Made(_)), "{r:?}");
            let b = store::list_game(&folder, &g.game, &g.split).into_iter().find(|b| b.created == at).unwrap();
            archive::read_index(&b.path).unwrap().files.len()
        };
        assert_eq!(made(&GameInfo { off: vec![mods.clone()], ..g.clone() }, 200), 1);
        // Leaving out the whole folder and adding the saves inside it: the same.
        fs::write(saves.join("slot.save"), b"two").unwrap();
        let own = GameInfo { off: vec![home.join(".local/share/madeup")], own: vec![saves.clone()], ..g.clone() };
        assert_eq!(made(&own, 300), 1);
    }

    /// A look while another Lodestar holds the lock says so, never "unknown game, no backups".
    #[test]
    fn a_refused_look_says_another_lodestar_is_busy() {
        let got = std::cell::RefCell::new(vec![]);
        let g = GameInfo::default();
        refuse(Job::Look { game: g }, &|d| got.borrow_mut().push(d));
        assert!(matches!(&got.borrow()[..], [Done::Looked { view, .. }] if view.locked));
    }
}
