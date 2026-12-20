//! The gamer card's background pass: what the player has earned in every game, with how rare
//! each achievement is, without opening the games' pages.
//!
//! * Steam: the client's own files (one folder listing; a game is parsed again only when its
//!   files change), rarity from the library page cache when it has every achievement, else
//!   Steam's public global percentages (keyless), kept 30 days.
//! * RetroAchievements: the games the player's completion list shows as played (the library
//!   counts' pass keeps that list fresh), each game's saved progress answer while its award
//!   count is unchanged and it is under 30 days old, else asked again.
//!
//! Only games with at least one achievement earned are looked at, and requests go out one at a
//! time, [`NET_GAP`] apart, in the background. Nothing runs until the card is first opened
//! (`Hub::card_start`). Screenshot runs never go online.

use super::{Item, Record, Saved, load, save};
use crate::achievements::ra::{api::Client, bulk as ra_bulk, hash::HashCache, progress};
use crate::achievements::steam::{bulk as steam_bulk, local, web};
use crate::achievements::summary::Snapshot;
use crate::achievements::{Progress, Service};
use crate::config::AchievementsConfig;
use crate::model::GameId;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Requests go out at most this often.
pub const NET_GAP: Duration = Duration::from_secs(3);
/// Rarity and RetroAchievements answers are used for this long (seconds) before asking again.
pub const MAX_AGE: i64 = 30 * 24 * 3600;
/// The local files are looked at again this often (only changed games are parsed again).
const PASS_EVERY: Duration = Duration::from_secs(60);
/// After a game exits, the pass runs again this long after (Steam writes its files, and the
/// library counts ask RetroAchievements again, a little after the game closes).
pub const AFTER_EXIT: Duration = Duration::from_secs(35);
/// A request that failed, or that was answered without settling what the pass wanted, isn't
/// tried again for this long.
const RETRY_AFTER: Duration = Duration::from_secs(6 * 3600);
/// After an answer the pass runs again this soon, once for several answers.
const AFTER_ANSWER: Duration = Duration::from_secs(15);
/// Which library games are which RetroAchievements games is worked out again at least this
/// often (else only when the library or the ROM hashes change).
const RA_IDS_EVERY: Duration = Duration::from_secs(30 * 60);

/// Work for the card's thread.
pub enum Cmd {
    Library(Arc<Snapshot>),
    Config(AchievementsConfig),
    /// A game exited: look again soon.
    Refresh,
    Save(Saved),
}

/// Answers from the card's thread.
#[derive(Debug, PartialEq)]
pub enum Out {
    /// What `card.json` held at start.
    Loaded(Saved),
    /// Games whose record changed. RetroAchievements records are the account `ra_user`'s.
    Records { ra_user: String, games: Vec<(GameId, Record)> },
    /// A pass ended with `queued` requests still waiting (0: the card is up to date).
    PassDone { queued: usize },
}

/// Start the card's thread (None: no thread could be started).
pub fn spawn(
    ctx: &egui::Context,
    cache_dir: PathBuf,
    net: Arc<dyn crate::art::net::Net>,
) -> Option<(Sender<Cmd>, Receiver<Out>)> {
    let (tx, cmd_rx) = unbounded::<Cmd>();
    let (out_tx, rx) = unbounded::<Out>();
    let ctx = ctx.clone();
    let local_only = crate::art::net::local_only();
    let spawned = std::thread::Builder::new().name("gamer-card".into()).spawn(move || {
        // SAFETY: gettid / setpriority take no pointers; this lowers only this thread (it reads
        // files in the background and must never compete with the UI or a game).
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 15);
        }
        let send = |o: Out| {
            let ok = out_tx.send(o).is_ok();
            ctx.request_repaint();
            ok
        };
        Worker::new(cache_dir, net, local_only).run(&cmd_rx, &send);
    });
    match spawned {
        Ok(_) => Some((tx, rx)),
        Err(e) => {
            log::warn!("gamer card: no thread: {e}");
            None
        }
    }
}

/// A request waiting its turn.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Job {
    /// Steam's global percentages for a game.
    SteamRarity(u32),
    /// A game's RetroAchievements progress (library id, RetroAchievements id, how many the
    /// completion list says were earned).
    RaProgress(GameId, u32, u32),
}

/// A Steam game's record and what it was built from (the same `Arc`s: nothing to do again).
struct SteamBuilt {
    detail: Arc<steam_bulk::Detail>,
    library: Option<Arc<HashMap<String, f32>>>,
    global: Option<Arc<HashMap<String, f32>>>,
    record: Record,
}

/// Library games' RetroAchievements ids, with the library, the ROM hashes file's stamp and the
/// time they were worked out for.
type RaIds = (Arc<Snapshot>, Option<Stamp>, Instant, Arc<Vec<(GameId, u32)>>);

/// A RetroAchievements answer on disk, read: its stamp, when it was fetched, how many it says
/// were earned, and its record.
type RaBuilt = (Stamp, i64, u32, Option<Record>);

type Stamp = (u64, SystemTime);

pub(crate) struct Worker {
    cache_dir: PathBuf,
    net: Arc<dyn crate::art::net::Net>,
    local_only: bool,
    snapshot: Arc<Snapshot>,
    config: Option<AchievementsConfig>,
    steam_memo: steam_bulk::DetailMemo,
    /// Library page caches read, by path, with the stamp they were read at.
    library_rarity: HashMap<PathBuf, (Stamp, Arc<HashMap<String, f32>>)>,
    /// What was last sent per game (compared without its build time).
    sent: HashMap<GameId, Record>,
    queue: VecDeque<Job>,
    /// Requests that failed, and when.
    failed: HashMap<Job, Instant>,
    next_net: Instant,
    pass_at: Option<Instant>,
    /// Tests: the Steam installs to read (else every one on this machine).
    roots: Option<Vec<PathBuf>>,
    /// Saved global percentages read, by appid.
    global: HashMap<u32, (Stamp, Arc<HashMap<String, f32>>)>,
    steam_built: HashMap<GameId, SteamBuilt>,
    ra_built: HashMap<u32, RaBuilt>,
    /// RetroAchievements progress asked for: the completion count it was asked for, and when.
    ra_asked: HashMap<u32, (u32, Instant)>,
    /// Library games' RetroAchievements ids, for this library and ROM hashes file, and when.
    ra_ids: Option<RaIds>,
    /// The saved completion list read, with its file's stamp.
    completion: Option<(PathBuf, Stamp, Arc<ra_bulk::Completion>)>,
}

/// Same achievements, rarity and unlocks (the build time and names aside).
fn same(a: &Record, b: &Record) -> bool {
    a.service == b.service && a.rarity == b.rarity && a.unlocked == b.unlocked && a.shown.len() == b.shown.len()
}

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn now() -> i64 {
    crate::model::now_unix()
}

/// A saved answer with this stamp is under `MAX_AGE` old.
fn fresh(file: Option<Stamp>) -> bool {
    file.is_some_and(|(_, t)| t.elapsed().is_ok_and(|a| a.as_secs() < MAX_AGE as u64))
}

impl Worker {
    pub(crate) fn new(cache_dir: PathBuf, net: Arc<dyn crate::art::net::Net>, local_only: bool) -> Worker {
        Worker {
            cache_dir,
            net,
            local_only,
            snapshot: Arc::new(Snapshot::default()),
            config: None,
            steam_memo: Default::default(),
            library_rarity: HashMap::new(),
            sent: HashMap::new(),
            queue: VecDeque::new(),
            failed: HashMap::new(),
            next_net: Instant::now(),
            pass_at: None,
            roots: None,
            global: HashMap::new(),
            steam_built: HashMap::new(),
            ra_built: HashMap::new(),
            ra_asked: HashMap::new(),
            ra_ids: None,
            completion: None,
        }
    }

    pub(crate) fn run(mut self, rx: &Receiver<Cmd>, send: &dyn Fn(Out) -> bool) {
        self.work(rx, send);
        // The UI may have queued its last save while a pass or a request was under way: it is
        // still written (in order, so the newest one wins).
        for cmd in rx.try_iter() {
            if let Cmd::Save(s) = cmd {
                save(&self.cache_dir, &s);
            }
        }
    }

    /// Until the UI is gone.
    fn work(&mut self, rx: &Receiver<Cmd>, send: &dyn Fn(Out) -> bool) {
        let saved = load(&self.cache_dir);
        self.sent = saved.games.clone();
        if !send(Out::Loaded(saved)) {
            return;
        }
        loop {
            let net_at = (!self.queue.is_empty()).then_some(self.next_net);
            let next = match (self.pass_at, net_at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let first = match next.map(|t| t.saturating_duration_since(Instant::now())) {
                Some(w) => match rx.recv_timeout(w) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            };
            for cmd in first.into_iter().chain(rx.try_iter().collect::<Vec<_>>()) {
                self.take(cmd);
            }
            if self.pass_at.is_some_and(|t| t <= Instant::now()) {
                self.pass_at = Some(Instant::now() + PASS_EVERY);
                if !self.pass(send) {
                    return;
                }
            }
            if !self.queue.is_empty() && self.next_net <= Instant::now() && !self.one_request(send) {
                return;
            }
        }
    }

    fn take(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Library(s) => {
                self.snapshot = s;
                self.pass_at = Some(Instant::now());
            }
            Cmd::Config(c) => {
                let user = crate::achievements::summary::ra_user_key(&c);
                if self.config.as_ref().map(crate::achievements::summary::ra_user_key) != Some(user) {
                    // Another account: the UI dropped the RetroAchievements records, so they are
                    // all sent again.
                    self.sent.retain(|_, r| r.service != Service::RetroAchievements);
                    self.ra_asked.clear();
                }
                self.config = Some(c);
                self.queue.clear();
                self.pass_at = Some(Instant::now());
            }
            Cmd::Refresh => {
                let at = Instant::now() + AFTER_EXIT;
                self.pass_at = Some(self.pass_at.map_or(at, |t| t.min(at)));
            }
            Cmd::Save(s) => save(&self.cache_dir, &s),
        }
    }

    /// Look at every game; send the records that changed. False: the UI is gone.
    pub(crate) fn pass(&mut self, send: &dyn Fn(Out) -> bool) -> bool {
        let Some(cfg) = self.config.clone() else { return true };
        if !cfg.show {
            return true;
        }
        let mut changed = vec![];
        if cfg.steam {
            changed.extend(self.steam_pass(&cfg));
        }
        if cfg.ra_ready() {
            changed.extend(self.ra_pass(&cfg));
        }
        self.publish(&cfg, changed, send) && send(Out::PassDone { queued: self.queue.len() })
    }

    fn publish(&mut self, cfg: &AchievementsConfig, recs: Vec<(GameId, Record)>, send: &dyn Fn(Out) -> bool) -> bool {
        let mut games = vec![];
        for (id, r) in recs {
            if self.sent.get(&id).is_some_and(|old| same(old, &r)) {
                continue;
            }
            self.sent.insert(id, r.clone());
            games.push((id, r));
        }
        games.is_empty() || send(Out::Records { ra_user: crate::achievements::summary::ra_user_key(cfg), games })
    }

    fn library_rarity(&mut self, p: &Path) -> Arc<HashMap<String, f32>> {
        let Some(s) = stamp(p) else { return Arc::default() };
        if let Some((k, m)) = self.library_rarity.get(p)
            && *k == s
        {
            return m.clone();
        }
        let m = Arc::new(local::read_library_rarity(p));
        self.library_rarity.insert(p.to_path_buf(), (s, m.clone()));
        m
    }

    fn steam_pass(&mut self, cfg: &AchievementsConfig) -> Vec<(GameId, Record)> {
        if self.snapshot.steam.is_empty() {
            return vec![];
        }
        let dirs: Vec<&Path> = self.snapshot.steam.iter().filter_map(|(_, _, d)| d.as_deref()).collect();
        let roots = self.roots.clone().unwrap_or_else(|| steam_bulk::roots(&dirs));
        let appids: Vec<u32> = self.snapshot.steam.iter().map(|(_, a, _)| *a).collect();
        let details = steam_bulk::details(&roots, &appids, local::language(), &mut self.steam_memo);
        let games: Vec<(GameId, u32)> = self.snapshot.steam.iter().map(|(id, a, _)| (*id, *a)).collect();
        let net = self.net.clone();
        let mut out = vec![];
        for (id, appid) in games {
            let Some(d) = details.get(&appid) else { continue };
            let library = d.library_json.as_deref().map(|p| self.library_rarity(p));
            let lib = library.clone().unwrap_or_default();
            let w = steam_web(net.as_ref(), &self.cache_dir, appid, self.local_only, cfg);
            let complete = d.list.iter().all(|i| lib.contains_key(&i.id));
            // The pass never asks the network: a missing or old answer is queued (`one_request`).
            let web = if complete {
                None
            } else {
                let file = stamp(&w.dir.join("global.json"));
                if !fresh(file) {
                    self.enqueue(Job::SteamRarity(appid));
                }
                self.global(appid, &w, file)
            };
            let same_arc = |a: &Option<Arc<HashMap<String, f32>>>, b: &Option<Arc<HashMap<String, f32>>>| match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if let Some(b) = self.steam_built.get(&id)
                && Arc::ptr_eq(&b.detail, d)
                && same_arc(&b.library, &library)
                && same_arc(&b.global, &web)
            {
                out.push((id, b.record.clone()));
                continue;
            }
            let items: Vec<Item> = d
                .list
                .iter()
                .map(|i| Item {
                    name: i.name.clone(),
                    icon: i
                        .icon
                        .as_deref()
                        .and_then(web::icon_file_name)
                        .map(|f| w.dir.join(f))
                        .filter(|p| p.is_file())
                        .map(|p| p.to_string_lossy().into_owned()),
                    rarity: lib.get(&i.id).or_else(|| web.as_ref().and_then(|m| m.get(&i.id))).copied(),
                    unlocked: i.unlocked_at,
                })
                .collect();
            let record = Record::build(Service::Steam, &items, now());
            self.steam_built.insert(id, SteamBuilt { detail: d.clone(), library, global: web, record: record.clone() });
            out.push((id, record));
        }
        out
    }

    /// The saved global percentages of `appid` (`file`: the stamp of its file).
    fn global(&mut self, appid: u32, w: &web::Web, file: Option<Stamp>) -> Option<Arc<HashMap<String, f32>>> {
        let file = file?;
        if let Some((k, m)) = self.global.get(&appid)
            && *k == file
        {
            return Some(m.clone());
        }
        let m = Arc::new(web::saved_global_percentages(w)?);
        self.global.insert(appid, (file, m.clone()));
        Some(m)
    }

    fn enqueue(&mut self, job: Job) {
        if !self.local_only && !self.queue.contains(&job) && !self.failed_lately(&job) {
            self.queue.push_back(job);
        }
    }

    fn failed_lately(&self, job: &Job) -> bool {
        self.failed.get(job).is_some_and(|t| t.elapsed() < RETRY_AFTER)
    }

    fn ra_client<'a>(&'a self, cfg: &AchievementsConfig) -> Client<'a> {
        let key = cfg.ra_api_key.as_deref().unwrap_or("").trim().to_string();
        let mut c = Client::new(self.net.as_ref(), &key, cfg.secrets());
        c.local_only |= self.local_only;
        c
    }

    fn ra_pass(&mut self, cfg: &AchievementsConfig) -> Vec<(GameId, Record)> {
        if self.snapshot.emu.is_empty() {
            return vec![];
        }
        let dir = self.cache_dir.join("ra");
        let user = cfg.ra_user().to_string();
        let Some(done) = self.saved_completion(&dir, &user) else { return vec![] };
        let ids = self.ra_ids(&dir);
        let mut out = vec![];
        for &(id, ra) in ids.iter() {
            let Some(&(got, _)) = done.games.get(&ra) else { continue };
            if got == 0 {
                continue;
            }
            let Some((at, unlocked, record)) = self.ra_saved(&dir, &user, ra) else {
                self.ask_ra(id, ra, got);
                continue;
            };
            // Fresh: as new as the completion list, or showing at least as many earned.
            let fresh = (unlocked >= got || at >= done.fetched) && now() - at < MAX_AGE;
            if !fresh {
                self.ask_ra(id, ra, got);
            }
            if let Some(r) = record {
                out.push((id, r));
            }
        }
        out
    }

    /// The completion list the library counts saved (read again only when it changed).
    fn saved_completion(&mut self, dir: &Path, user: &str) -> Option<Arc<ra_bulk::Completion>> {
        let file = ra_bulk::completion_file(dir, user);
        let s = stamp(&file)?;
        if let Some((f, k, c)) = &self.completion
            && *f == file
            && *k == s
        {
            return Some(c.clone());
        }
        let c = Arc::new(ra_bulk::saved_completion(dir, user)?);
        self.completion = Some((file, s, c.clone()));
        Some(c)
    }

    /// Which library games are which RetroAchievements games, from what the library counts
    /// saved (game lists, ROM hashes): the card never asks for them. Worked out again when the
    /// library or the hashes change, or after `RA_IDS_EVERY`.
    fn ra_ids(&mut self, dir: &Path) -> Arc<Vec<(GameId, u32)>> {
        let hashes = stamp(&dir.join("rom-hashes.json"));
        if let Some((snap, h, at, ids)) = &self.ra_ids
            && Arc::ptr_eq(snap, &self.snapshot)
            && *h == hashes
            && at.elapsed() < RA_IDS_EVERY
        {
            return ids.clone();
        }
        let mut lists = ra_bulk::Lists::saved(dir);
        let mut cache = HashCache::load(dir);
        let mut ids: Vec<(GameId, u32)> =
            ra_bulk::library_ids(&self.snapshot.emu, dir, &mut lists, &mut cache).into_iter().collect();
        ids.sort();
        let ids = Arc::new(ids);
        self.ra_ids = Some((self.snapshot.clone(), hashes, Instant::now(), ids.clone()));
        ids
    }

    /// A game's saved RetroAchievements answer: (fetched, unlocked, record); read again only
    /// when its file changed.
    fn ra_saved(&mut self, dir: &Path, user: &str, ra: u32) -> Option<(i64, u32, Option<Record>)> {
        let file = stamp(&progress::cache_file(dir, user, ra))?;
        if let Some((k, at, unlocked, r)) = self.ra_built.get(&ra)
            && *k == file
        {
            return Some((*at, *unlocked, r.clone()));
        }
        let (at, v) = progress::saved(dir, user, ra)?;
        let p = progress::parse(&v);
        let unlocked = p.as_ref().map_or(0, |p| p.unlocked);
        let record = p.and_then(|p| ra_record(dir, p));
        self.ra_built.insert(ra, (file, at, unlocked, record.clone()));
        Some((at, unlocked, record))
    }

    /// Queue a game's progress, unless it was asked for this same completion count lately (an
    /// answer that still disagrees with the completion list isn't asked for every pass).
    fn ask_ra(&mut self, id: GameId, ra: u32, got: u32) {
        if self.ra_asked.get(&ra).is_some_and(|(g, t)| *g == got && t.elapsed() < RETRY_AFTER) {
            return;
        }
        self.enqueue(Job::RaProgress(id, ra, got));
    }

    /// Send the next queued request. False: the UI is gone.
    fn one_request(&mut self, send: &dyn Fn(Out) -> bool) -> bool {
        let Some(cfg) = self.config.clone() else { return true };
        let Some(job) = self.queue.pop_front() else { return true };
        self.next_net = Instant::now() + NET_GAP;
        match &job {
            Job::SteamRarity(appid) => {
                let w = steam_web(self.net.as_ref(), &self.cache_dir, *appid, self.local_only, &cfg);
                match web::global_percentages_aged(&w, MAX_AGE) {
                    // Answered but not kept (the cache can't be written): not asked again at once.
                    Ok(_) if !fresh(stamp(&w.dir.join("global.json"))) => {
                        log::info!("gamer card: Steam game {appid}'s rarity couldn't be saved");
                        self.failed.insert(job, Instant::now());
                    }
                    // A pass soon builds the game's record with it (one pass for several answers).
                    Ok(_) => {
                        let at = Instant::now() + AFTER_ANSWER;
                        self.pass_at = Some(self.pass_at.map_or(at, |t| t.min(at)));
                    }
                    Err(e) => {
                        log::info!("gamer card: no rarity for Steam game {appid} ({e:?})");
                        self.failed.insert(job, Instant::now());
                    }
                }
                true
            }
            Job::RaProgress(id, ra, got) => {
                self.ra_asked.insert(*ra, (*got, Instant::now()));
                let dir = self.cache_dir.join("ra");
                let user = cfg.ra_user().to_string();
                let asked = {
                    let client = self.ra_client(&cfg);
                    progress::fetch(&client, &dir, &user, *ra, true)
                };
                match asked.ok().and_then(|v| progress::parse(&v)).and_then(|p| ra_record(&dir, p)) {
                    Some(r) => {
                        let id = *id;
                        self.publish(&cfg, vec![(id, r)], send)
                    }
                    None => {
                        log::info!("gamer card: no RetroAchievements progress for game {ra}");
                        self.failed.insert(job, Instant::now());
                        true
                    }
                }
            }
        }
    }

    /// Requests waiting (tests).
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.queue.len()
    }

    #[cfg(test)]
    pub(crate) fn set(&mut self, snapshot: Snapshot, config: AchievementsConfig, roots: Vec<PathBuf>) {
        self.snapshot = Arc::new(snapshot);
        self.config = Some(config);
        self.roots = Some(roots);
    }

    /// Run every queued request now, ignoring the gap (tests).
    #[cfg(test)]
    pub(crate) fn drain(&mut self, send: &dyn Fn(Out) -> bool) {
        while !self.queue.is_empty() {
            self.one_request(send);
        }
    }
}

fn steam_web<'a>(
    net: &'a dyn crate::art::net::Net,
    cache_dir: &Path,
    appid: u32,
    local_only: bool,
    cfg: &AchievementsConfig,
) -> web::Web<'a> {
    web::Web { net, dir: cache_dir.join("steam").join(appid.to_string()), appid, local_only, secrets: cfg.secrets() }
}

/// The record of a parsed RetroAchievements answer, with the badge pictures already on disk.
fn ra_record(dir: &Path, mut p: Progress) -> Option<Record> {
    let badges = dir.join("badges");
    for a in &mut p.list {
        a.icon = a.icon.take().and_then(|b| {
            let f = badges.join(format!("{b}.png"));
            (b.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && f.is_file())
                .then(|| f.to_string_lossy().into_owned())
        });
    }
    Record::of(&p, now())
}
