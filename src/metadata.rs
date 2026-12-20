//! Optional online metadata/art (Steam store + CDN without a key; SteamGridDB with a user key).
//!
//! CONTRACT:
//!   MetadataFetcher::new(ctx, art_dir, &MetadataConfig) — one background worker thread, queue,
//!     polite rate limit, short timeouts; never blocks the UI; offline = silently nothing.
//!   set_config(&mut self, &MetadataConfig)
//!   request(&self, &Game) — queue a lookup (dedup by id). Only fills what is missing.
//!   lookup(&self, &Game, LookupReq) — a lookup the user asked for (Download metadata…): asks
//!     every source again with the name typed in the dialog, answers once (`FetchResult::lookup`),
//!     offers candidates for an ambiguous name; the app stores it with `Db::replace_fetched`.
//!   poll(&mut self) -> Vec<FetchResult>
//!   pending(&self) -> usize
//!
//! Behaviour:
//! - Steam games (when `steam_store`): missing art slots from the Steam CDN into
//!   `<art_dir>/steam/<appid>/`, and metadata from the store's `appdetails` API while Steam is
//!   on in the metadata source list (`sources`, Settings → Metadata → Metadata sources). Its
//!   categories become the game's features (modes, in IGDB's words) and, when IGDB gave no
//!   themes, the community's top tags its themes (one more store request). Fetched data only:
//!   the user's own Tags are never written.
//! - Other PC games are looked up on the Steam store by their exact title (one exact hit, a
//!   year in the name or known for the game must agree) only with `match_by_title` on or for a
//!   lookup the user asked for; such a match fills metadata, never art or ProtonDB.
//! - With a SteamGridDB key: non-Steam games are searched by name; Steam games whose art the CDN
//!   lacks are looked up by appid. Files go to `<art_dir>/sgdb/<gameid>/`.
//! - A `FetchResult` is sent for every definitive answer (success, 404, no match), possibly
//!   empty, so the app records `fetched_at` and doesn't ask again. Network errors, 5xx and rate
//!   limiting send nothing (next session retries) and pause the worker for a while.
//! - Files already downloaded are reused without a request (partially completed jobs resume).
//! - ProtonDB tiers for Steam games (keyless, same `steam_store` switch): asked along with a
//!   normal lookup, and by `AppState::queue_protondb` as a silent background refresh at most
//!   once per ~2 weeks per game (`protondb::REFRESH_SECS`, timestamps in `<art_dir>/protondb.json`).
//!   Background jobs wait behind every user-visible job and don't count in `pending()`.
//! - IGDB (with the user's Twitch client id + secret and `igdb_metadata` on): games missing a
//!   description, companies, genres or year, or every IGDB-only fact (scores, series, themes,
//!   modes), are matched by Steam appid (IGDB external games) or exact name, and IGDB's answer
//!   only fills what the Steam store left empty (`Metadata::fill_from`; user edits always win).
//!   A matched game's time to beat comes with it (`game_time_to_beats`, one more request); games
//!   looked up before without one get one quiet IGDB-only background lookup for it each
//!   (`MetadataFetcher::request_time_to_beat`, once per game and Twitch app).
//! - Metadata add-ons (`set_addons`): after the built-in sources, games still missing a
//!   description or art are looked up through the enabled metadata add-ons
//!   (`addons::metadata::lookup`). Their fields only fill gaps; their art URLs are downloaded
//!   into `<art_dir>/addon/<gameid>/`.
//! - Wikipedia (no key, `wikipedia` on): after the Steam store and IGDB, a game still without a
//!   description gets the lead section of its English Wikipedia article (confident matches only,
//!   see `wikipedia`); with `prefer_wikipedia` the article's text replaces the store's. The
//!   article's URL travels with the text (`Metadata::wikipedia`) so the game page can credit it.
//!   Games looked up before get one quiet Wikipedia-only background lookup each
//!   (`MetadataFetcher::request_wikipedia_backfill`).
//! - Rich descriptions (`rich_descriptions` on): the store's full description of a game whose
//!   page is opened is fetched once in the background (`MetadataFetcher::request_rich`), its
//!   pictures downloaded into `<art_dir>/desc/` (`rich::media`), and kept apart from the short
//!   one (`rich`).

pub mod backfill;
pub(crate) mod fixture;
mod lookup_app;
pub mod parse;
pub mod protondb;
pub mod rich;
mod sources;
pub mod store_clip;
pub mod wikipedia;
mod worker;
pub use lookup_app::Lookups;
pub use sources::{MetaList, MetaSource};
use worker::*;

use crate::config::MetadataConfig;
use crate::fsutil::write_atomic;
use crate::model::*;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::{Condvar, Mutex};
use parse::AppDetails;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct FetchResult {
    pub id: GameId,
    pub art: Art,
    pub meta: Metadata,
    /// The answer of a one-source background lookup (`OnlySource`), which the app marks done.
    pub only: Option<OnlySource>,
    /// Wikipedia was asked for this game (a Wikipedia-only background lookup,
    /// `request_wikipedia_backfill`, or a full lookup that reached it): it isn't asked again.
    pub wiki_backfill: bool,
    /// The answer to a lookup the user asked for (`MetadataFetcher::lookup`): its token. Such
    /// answers go back to Edit Game Details, not to the DB.
    pub lookup: Option<u64>,
    /// A lookup the user asked for whose name search was ambiguous: the games it could be
    /// (`meta` then holds only what the other sources found).
    pub candidates: Vec<Candidate>,
    /// A lookup the user asked for that failed (network trouble …), in plain words.
    pub error: Option<String>,
    /// The answer of a rich-description fetch (`OnlySource::Rich`): the description in
    /// `rich`'s subset, "" when the store has none.
    pub rich: Option<String>,
}

impl FetchResult {
    fn empty(job: &Job) -> FetchResult {
        FetchResult {
            id: job.id,
            art: Art::default(),
            meta: Metadata::default(),
            only: job.only,
            wiki_backfill: job.only == Some(OnlySource::Wikipedia),
            lookup: job.lookup.as_ref().map(|l| l.token),
            candidates: vec![],
            error: None,
            rich: None,
        }
    }

    /// `self` (a game's own add-on's answer) over `other` (what the other sources found): its
    /// metadata and art first, theirs fill the gaps. When it answered, the other sources'
    /// guesses by title (candidates to pick from) aren't offered, except in a lookup the user
    /// asked for (they may want another game).
    fn over(self, mut other: FetchResult) -> FetchResult {
        let answered = self.meta != Metadata::default();
        let mut meta = self.meta;
        meta.fill_from(&other.meta);
        meta.looked_up = other.meta.looked_up;
        let mut art = self.art;
        art.fill_from(&other.art);
        other.meta = meta;
        other.art = art;
        if answered && other.lookup.is_none() {
            other.candidates.clear();
        }
        other
    }

    /// `self` (what the user chose) first, `own` (the game's own add-on's answer) in its gaps.
    fn filled_from(mut self, own: FetchResult) -> FetchResult {
        self.meta.fill_from(&own.meta);
        self.art.fill_from(&own.art);
        self
    }
}

/// A lookup the user asked for (Edit Game Details → Download metadata…): every source is asked
/// again whatever the game already has, with the name and platform typed in the dialog; the
/// answer goes back to the dialog (shown before Save), and an ambiguous name search comes back
/// as candidates to pick from instead of a guess.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookupReq {
    pub token: u64,
    /// The game the user picked from the candidates of an earlier answer.
    pub pick: Option<Pick>,
    /// Also fill empty art slots (a game already in the library).
    pub with_art: bool,
    /// The scanner has its own description (Wikipedia then only replaces it when preferred).
    pub scan_description: bool,
}

/// Which candidate the user picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// An IGDB game id.
    Igdb(u64),
    /// A Wikipedia article title.
    Wikipedia(String),
}

/// One game an ambiguous name search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub pick: Pick,
    pub name: String,
    pub year: Option<i32>,
    /// "PlayStation 3, PC" (may be empty).
    pub platforms: String,
    /// Where it was found ("IGDB", "Wikipedia").
    pub source: &'static str,
}

/// At most this many candidates are offered.
const MAX_CANDIDATES: usize = 8;

/// Descriptive, as Wikimedia's API etiquette asks (no personal data).
pub const USER_AGENT: &str = concat!("Lodestar/", env!("CARGO_PKG_VERSION"), " (game launcher)");
const STEAM_CDN: &str = "https://shared.steamstatic.com/store_item_assets/steam/apps";
const STEAM_STORE: &str = "https://store.steampowered.com/api/appdetails";
/// The store's hover popup for an app: the only keyless page that lists its community tags.
const STEAM_HOVER: &str = "https://store.steampowered.com/apphoverpublic";
const SGDB_API: &str = "https://www.steamgriddb.com/api/v2";
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 4 * 1024 * 1024;
/// Minimum spacing of Steam store API requests: 300 s / 200 requests.
const STORE_GAP_MS: u64 = 1500;
/// After a network error / 5xx / 429, drop jobs for this long (they are retried next session).
const OFFLINE_BACKOFF: Duration = Duration::from_secs(120);

/// Which art slots a job should fill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub cover: bool,
    pub hero: bool,
    pub logo: bool,
    pub banner: bool,
    pub meta: bool,
    /// ProtonDB tier (Steam games only; the worker skips it while the cache entry is fresh).
    pub protondb: bool,
    /// Facts only IGDB has (scores, series, themes, modes) are missing.
    pub extra: bool,
}

impl Wanted {
    pub fn for_game(g: &Game) -> Wanted {
        let m = &g.meta;
        Wanted {
            cover: g.art.cover.is_none(),
            hero: g.art.hero.is_none(),
            logo: g.art.logo.is_none(),
            banner: g.art.banner.is_none(),
            meta: m.description.is_none() || m.developer.is_none() || m.genres.is_empty() || m.release_year.is_none(),
            protondb: false,
            extra: m.critic_score.is_none() && m.series.is_none() && m.themes.is_empty() && m.features.is_empty(),
        }
    }
    fn any_art(&self) -> bool {
        self.cover || self.hero || self.logo || self.banner
    }
    /// Only the ProtonDB tier (a background refresh).
    fn protondb_only(&self) -> bool {
        self.protondb && !self.any_art() && !self.meta
    }
}

/// A silent background lookup that asks one source only: for games looked up before that source
/// was set up or switched on (`backfill::Backfill` queues each game once), it fills only what
/// the game still lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnlySource {
    /// IGDB set up later (`MetadataFetcher::request_igdb_backfill`).
    Igdb,
    /// Only the game's time to beat from IGDB, for a game looked up before without one
    /// (`MetadataFetcher::request_time_to_beat`). Nothing else about the game changes.
    IgdbTimeToBeat,
    /// Wikipedia switched on, or "Wikipedia first" (`request_wikipedia_backfill`).
    Wikipedia,
    /// Exact-title matching switched on, or Steam picked for the game in Edit Game Details
    /// (`request_title_backfill`).
    SteamTitle,
    /// The store's full description for the game page, rich descriptions on (`request_rich`).
    /// Only that: the game's metadata and when it was fetched stay as they are.
    Rich,
    /// A short clip of a Steam game's store trailer as its video, store clips on
    /// (`request_store_clip`, `store_clip.rs`). Only that, into `art.video`.
    StoreClip,
}

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub id: GameId,
    pub name: String,
    pub steam_appid: Option<u32>,
    pub want: Wanted,
    /// Ask ProtonDB again only when the last answer is older than this (seconds).
    pub protondb_max_age: i64,
    /// The tier the game already shows: a background refresh that learns nothing new sends
    /// no result (no DB write).
    pub known_protondb: Option<String>,
    /// A one-source background lookup (see `OnlySource`).
    pub only: Option<OnlySource>,
    /// With `only` (IGDB, Steam title): the game's metadata at queue time, so only what it lacks
    /// is sent back (the DB merge lets new values win).
    pub known: Option<Box<Metadata>>,
    /// IGDB platform id of a console game (emulated or a console platform): the IGDB name search
    /// only looks at games on it.
    pub igdb_platform: Option<u32>,
    /// What a Wikipedia lookup needs (default: Wikipedia isn't asked).
    pub wiki: WikiJob,
    /// A lookup the user asked for (see `LookupReq`).
    pub lookup: Option<LookupReq>,
    /// A PC game, as the artwork lists split them (`art_list`: not emulated and not on a console
    /// platform), and not on a RomM server: the PC stores may be searched for its title
    /// (`title_search`); console titles aren't in them.
    pub pc_game: bool,
    /// The store the user picked for this game's metadata (`UserEdits::metadata_source`): the
    /// only store asked, by exact title when it doesn't know the game by id.
    pub source_pref: Option<MetaSource>,
    /// The game's source and id: an add-on game's own add-on is asked first, by this id.
    pub source: (Source, String),
}

/// The Wikipedia side of a job.
#[derive(Clone, Debug, Default)]
pub(crate) struct WikiJob {
    /// Wikipedia may supply the description: the user didn't write their own and it isn't
    /// Wikipedia's already.
    pub allowed: bool,
    /// The game has no description at all.
    pub missing: bool,
    /// Release year and platform (tell same-named games apart).
    pub year: Option<i32>,
    pub platform: Option<String>,
}

impl WikiJob {
    fn of(g: &Game) -> WikiJob {
        WikiJob {
            allowed: g.edits.description.is_none() && g.meta.wikipedia.is_none(),
            missing: g.meta.description.is_none(),
            year: g.meta.release_year,
            platform: crate::art::sources::art_platform(g).or_else(|| g.platform.clone()),
        }
    }
}

impl Job {
    pub fn from_game(g: &Game) -> Job {
        let steam_appid = match &g.launch {
            Some(LaunchSpec::Steam { appid }) => Some(*appid),
            _ if g.source == Source::Steam => g.source_id.parse().ok(),
            _ => None,
        };
        let mut want = Wanted::for_game(g);
        want.protondb = steam_appid.is_some();
        Job {
            id: g.id,
            name: g.display_name().to_string(),
            steam_appid,
            want,
            protondb_max_age: protondb::MANUAL_SECS,
            known_protondb: g.meta.protondb.clone(),
            only: None,
            known: None,
            igdb_platform: crate::igdb::platform_of(g),
            wiki: WikiJob::of(g),
            lookup: None,
            pc_game: crate::art::sources::art_list(g) == crate::art::ArtList::Pc
                && !matches!(g.source, Source::Emulator | Source::Romm),
            source_pref: g.edits.metadata_source,
            source: (g.source, g.source_id.clone()),
        }
    }

    /// May store `k` supply this game's metadata? Switched on in Settings → Metadata, and the
    /// one picked for this game when the user picked one.
    fn store_allowed(&self, cfg: &MetadataConfig, k: MetaSource) -> bool {
        cfg.meta_source_on(k) && self.source_pref.is_none_or(|p| p == k)
    }

    /// A lookup the user asked for: `g` is the game as typed in Edit Game Details (name,
    /// platform and hand edits). Every metadata source is asked again, whatever the game has
    /// (its answer replaces what was fetched before); art only for empty slots.
    pub fn for_lookup(g: &Game, req: LookupReq) -> Job {
        let mut j = Job::from_game(g);
        j.want.meta = true;
        j.want.extra = true;
        if !req.with_art {
            j.want.cover = false;
            j.want.hero = false;
            j.want.logo = false;
            j.want.banner = false;
        }
        let own_description = g.edits.description.as_deref().is_some_and(|d| !d.trim().is_empty());
        j.wiki = WikiJob {
            allowed: !own_description,
            missing: !req.scan_description,
            // Only the user's own year tells same-named articles apart: a year fetched before
            // may belong to the wrong game this lookup is meant to replace.
            year: g.edits.release_year.filter(|y| *y != CLEARED_YEAR),
            ..j.wiki
        };
        j.lookup = Some(req);
        j
    }

    /// Wikipedia-only background lookup of a game looked up before (None when Wikipedia has
    /// nothing to add: it has a description and Wikipedia isn't preferred, or the user wrote
    /// their own).
    pub fn wikipedia_backfill(g: &Game, prefer: bool) -> Option<Job> {
        let mut j = Job::from_game(g);
        if !j.wiki.allowed || !(j.wiki.missing || prefer) {
            return None;
        }
        j.want = Wanted::default();
        j.only = Some(OnlySource::Wikipedia);
        Some(j)
    }

    /// IGDB-only background lookup of a game already looked up before IGDB was set up (None
    /// when it misses nothing IGDB could fill).
    pub fn igdb_backfill(g: &Game) -> Option<Job> {
        let mut j = Job::from_game(g);
        let w = Wanted::for_game(g);
        if !(w.meta || w.extra) {
            return None;
        }
        j.want = Wanted { meta: w.meta, extra: w.extra, ..Wanted::default() };
        j.only = Some(OnlySource::Igdb);
        j.known = Some(Box::new(g.meta.clone()));
        Some(j)
    }

    /// IGDB time-to-beat lookup of a game looked up before (None when it has a time to beat
    /// already, from IGDB or an add-on). `known` carries the game's IGDB page: the time is of the
    /// game its metadata came from, the one the user picked included.
    pub fn time_to_beat(g: &Game) -> Option<Job> {
        if g.meta.time_to_beat.is_some() {
            return None;
        }
        let mut j = Job::from_game(g);
        j.want = Wanted::default();
        j.only = Some(OnlySource::IgdbTimeToBeat);
        j.known = Some(Box::new(g.meta.clone()));
        Some(j)
    }

    /// Steam-by-title background lookup of a game looked up before title matching was switched
    /// on, or before Steam was picked for it: None when it lacks nothing the store page fills
    /// (description, developer, genres, year), or Steam knows it by id (the ordinary lookup
    /// covers that). Only what it lacks is filled.
    pub fn title_backfill(g: &Game) -> Option<Job> {
        let mut j = Job::from_game(g);
        if j.steam_appid.is_some() || !Wanted::for_game(g).meta {
            return None;
        }
        j.want = Wanted { meta: true, ..Wanted::default() };
        j.only = Some(OnlySource::SteamTitle);
        j.known = Some(Box::new(g.meta.clone()));
        Some(j)
    }

    /// A rich-description fetch for the game's page (None when no store knows the game by id:
    /// only Steam's descriptions are fetched so far).
    pub fn rich(g: &Game) -> Option<Job> {
        let mut j = Job::from_game(g);
        j.steam_appid?;
        j.want = Wanted::default();
        j.only = Some(OnlySource::Rich);
        Some(j)
    }

    /// A store clip for a Steam game (None when it has no Steam appid).
    pub fn store_clip(g: &Game) -> Option<Job> {
        let mut j = Job::from_game(g);
        j.steam_appid?;
        j.want = Wanted::default();
        j.only = Some(OnlySource::StoreClip);
        Some(j)
    }

    /// Background ProtonDB refresh for one game (None when it has no Steam appid).
    pub fn protondb_refresh(g: &Game) -> Option<Job> {
        let mut j = Job::from_game(g);
        j.steam_appid?;
        j.want = Wanted { protondb: true, ..Wanted::default() };
        j.protondb_max_age = protondb::REFRESH_SECS;
        Some(j)
    }
}

struct Queue {
    jobs: VecDeque<Job>,
    /// Silent background jobs (ProtonDB refresh): run only when `jobs` is empty.
    background: VecDeque<Job>,
    /// Queued or in flight.
    ids: HashSet<GameId>,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    cfg: Mutex<MetadataConfig>,
    /// Foreground jobs in flight (background ones don't count in `pending`).
    in_flight: AtomicUsize,
    shutdown: AtomicBool,
    /// ProtonDB answers by appid; loaded by the worker at start.
    proton: Arc<Mutex<protondb::Cache>>,
    /// Metadata add-ons to ask after the built-in sources (None / none enabled: skipped).
    addons: Mutex<Option<AddonSources>>,
}

/// The add-on manager and settings the worker asks metadata add-ons with.
#[derive(Clone)]
struct AddonSources {
    mgr: crate::addons::AddonManager,
    cfg: crate::config::AddonsConfig,
}

impl AddonSources {
    fn any(&self) -> bool {
        !self.mgr.enabled_with(crate::addons::manifest::CAP_METADATA, &self.cfg).is_empty()
    }

    /// The game's own add-on, when it describes its own games: (add-on id, game id, may the
    /// other sources look the game up by title).
    fn own(&self, job: &Job) -> Option<crate::addons::metadata::OwnSource> {
        crate::addons::metadata::own_source(&self.mgr, &self.cfg, job.source.0, &job.source.1)
    }
}

pub struct MetadataFetcher {
    shared: Arc<Shared>,
    rx: Receiver<FetchResult>,
}

impl MetadataFetcher {
    pub fn new(ctx: &egui::Context, art_dir: PathBuf, cfg: &MetadataConfig) -> MetadataFetcher {
        // Screenshot runs may answer from local fixture files (never the network).
        MetadataFetcher::start(ctx, art_dir, cfg, fixture::from_env())
    }

    /// A fetcher that answers every request with "not found" (tests that queue lookups).
    #[cfg(test)]
    pub(crate) fn offline(ctx: &egui::Context, art_dir: PathBuf, cfg: &MetadataConfig) -> MetadataFetcher {
        MetadataFetcher::start(ctx, art_dir, cfg, Some(fixture::FixtureHttp::empty()))
    }

    fn start(
        ctx: &egui::Context,
        art_dir: PathBuf,
        cfg: &MetadataConfig,
        fixtures: Option<fixture::FixtureHttp>,
    ) -> MetadataFetcher {
        let shared = Arc::new(Shared {
            q: Mutex::new(Queue { jobs: VecDeque::new(), background: VecDeque::new(), ids: HashSet::new() }),
            cv: Condvar::new(),
            cfg: Mutex::new(cfg.clone()),
            in_flight: AtomicUsize::new(0),
            shutdown: AtomicBool::new(false),
            proton: Arc::new(Mutex::new(protondb::Cache::default())),
            addons: Mutex::new(None),
        });
        let (tx, rx) = unbounded();
        let (sh, ctx) = (shared.clone(), ctx.clone());
        let spawned = std::thread::Builder::new().name("metadata".into()).spawn(move || {
            // Load off the UI thread; swapped in whole so `request` never waits on disk.
            let loaded = protondb::Cache::load(&protondb::Cache::path(&art_dir));
            *sh.proton.lock() = loaded;
            fn run<H: Http>(http: H, art_dir: PathBuf, sh: &Shared, tx: &Sender<FetchResult>, ctx: &egui::Context) {
                let mut w = Worker {
                    http,
                    art_dir,
                    throttle: Throttle::polite(),
                    sgdb_disabled: false,
                    proton: sh.proton.clone(),
                    protondb_paused_until: None,
                };
                run_worker(sh, tx, ctx, &mut w);
                w.save_protondb();
            }
            match fixtures {
                Some(f) => run(f, art_dir, &sh, &tx, &ctx),
                None => run(UreqHttp::new(), art_dir, &sh, &tx, &ctx),
            }
        });
        if let Err(e) = spawned {
            log::error!("metadata worker spawn failed: {e}");
        }
        MetadataFetcher { shared, rx }
    }

    pub fn set_config(&mut self, cfg: &MetadataConfig) {
        *self.shared.cfg.lock() = cfg.clone();
    }

    /// The add-ons to ask for metadata (a snapshot: call again after add-ons or their settings
    /// change). Cheap.
    pub fn set_addons(&mut self, mgr: &crate::addons::AddonManager, cfg: &crate::config::AddonsConfig) {
        *self.shared.addons.lock() = Some(AddonSources { mgr: mgr.clone(), cfg: cfg.clone() });
    }

    /// Any metadata add-on switched on (the app queues non-Steam games for them too).
    pub fn has_addon_sources(&self) -> bool {
        self.shared.addons.lock().as_ref().is_some_and(AddonSources::any)
    }

    /// Queue a lookup for `game` (ignored when already queued, when nothing is missing, or when
    /// no enabled provider applies to it).
    pub fn request(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        let cfg = self.shared.cfg.lock().clone();
        let mut job = Job::from_game(game);
        self.drop_fresh_protondb(&mut job);
        if !eligible(&job, &cfg) && !(addon_eligible(&job) && self.has_addon_sources()) {
            return;
        }
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.jobs.push_back(job);
            self.shared.cv.notify_one();
        } else if let Some(i) = q.background.iter().position(|j| j.id == job.id) {
            // Waiting as a background refresh: the user asked, so move it to the front queue.
            q.background.remove(i);
            q.jobs.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    /// Start a lookup the user asked for (see `LookupReq`); its answer comes back from `poll`
    /// with `lookup == Some(req.token)` — always exactly one answer. Err (in plain words) when
    /// no source could look this game up.
    pub fn lookup(&self, game: &Game, req: LookupReq) -> Result<(), String> {
        if crate::art::net::local_only() && !fixture::active() {
            return Err("Online lookups are off in this test run".into());
        }
        let cfg = self.shared.cfg.lock().clone();
        let mut job = Job::for_lookup(game, req);
        if game.display_name().trim().is_empty() && job.steam_appid.is_none() {
            return Err("Type the game's name first".into());
        }
        self.drop_fresh_protondb(&mut job);
        if !eligible(&job, &cfg) && !(addon_eligible(&job) && self.has_addon_sources()) {
            return Err(no_source_text(&cfg));
        }
        // Not deduplicated by game (a background job of the same game may be queued): the user
        // waits for this one, so it goes first.
        self.shared.q.lock().jobs.push_front(job);
        self.shared.cv.notify_one();
        Ok(())
    }

    /// Queue a silent IGDB-only background lookup for a game looked up before IGDB was set up
    /// (no-op when IGDB isn't set up, nothing is missing, or the game is already queued).
    pub fn request_igdb_backfill(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::igdb_backfill(game).filter(|j| igdb_wanted(j, &cfg)) else {
            return;
        };
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    /// Queue a silent IGDB lookup of only the time to beat of a game looked up before (no-op when
    /// IGDB isn't set up, the game has a time to beat, or it is already queued).
    pub fn request_time_to_beat(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::time_to_beat(game).filter(|j| eligible(j, &cfg)) else {
            return;
        };
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    /// Queue a silent Wikipedia-only background lookup for a game looked up before (no-op when
    /// Wikipedia is off, has nothing to add, or the game is already queued).
    pub fn request_wikipedia_backfill(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::wikipedia_backfill(game, cfg.prefer_wikipedia).filter(|j| wikipedia_wanted(j, &cfg))
        else {
            return;
        };
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    /// Queue a silent Steam-by-title background lookup for a game looked up before (no-op when
    /// no title search applies to it, it has a description, or it is already queued).
    pub fn request_title_backfill(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::title_backfill(game).filter(|j| title_wanted(j, &cfg)) else {
            return;
        };
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    /// Queue a background fetch of the game's full store description (no-op when rich
    /// descriptions are off or no store knows the game by id). It replaces a rich fetch still
    /// waiting for another game and goes ahead of the other background jobs: the page on screen
    /// is the one that matters, so paging through games asks for one or two, not each one passed.
    pub fn request_rich(&self, game: &Game) {
        if crate::art::net::local_only() && !fixture::active() {
            return; // screenshot runs never go online
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::rich(game).filter(|j| rich_wanted(j, &cfg)) else {
            return;
        };
        let mut q = self.shared.q.lock();
        q.background.retain(|j| j.only != Some(OnlySource::Rich));
        q.background.push_front(job);
        self.shared.cv.notify_one();
    }

    /// Queue a background download of a Steam game's store clip (no-op when store clips are
    /// off, the game isn't a Steam game, or its clip is already queued). Behind the other
    /// background jobs; it doesn't hold the game's place in the queue, so its ordinary lookup
    /// still goes ahead.
    /// Returns whether the game is in the queue (now or already).
    pub fn request_store_clip(&self, game: &Game) -> bool {
        if crate::art::net::local_only() && !fixture::active() {
            return false; // screenshot runs never go online
        }
        let cfg = self.shared.cfg.lock().clone();
        let Some(job) = Job::store_clip(game).filter(|j| clip_wanted(j, &cfg)) else {
            return false;
        };
        let mut q = self.shared.q.lock();
        if !q.background.iter().any(|j| j.id == job.id && j.only == Some(OnlySource::StoreClip)) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
        true
    }

    /// Queue a silent background ProtonDB refresh for a Steam game whose tier wasn't asked for
    /// in ~2 weeks (no-op otherwise, when disabled, or when the game is already queued).
    pub fn request_protondb(&self, game: &Game) {
        if crate::art::net::local_only() {
            return; // screenshot runs never go online (nor show "Fetching metadata")
        }
        if !self.shared.cfg.lock().steam_store {
            return;
        }
        let Some(mut job) = Job::protondb_refresh(game) else {
            return;
        };
        self.drop_fresh_protondb(&mut job);
        if !job.want.protondb {
            return;
        }
        let mut q = self.shared.q.lock();
        if q.ids.insert(job.id) {
            q.background.push_back(job);
            self.shared.cv.notify_one();
        }
    }

    fn drop_fresh_protondb(&self, job: &mut Job) {
        if let (true, Some(appid)) = (job.want.protondb, job.steam_appid) {
            let fresh = self.shared.proton.lock().is_fresh(appid, job.protondb_max_age, now_unix());
            if fresh {
                job.want.protondb = false;
            }
        }
    }

    pub fn poll(&mut self) -> Vec<FetchResult> {
        self.rx.try_iter().collect()
    }

    /// Jobs queued or in flight.
    pub fn pending(&self) -> usize {
        self.shared.q.lock().jobs.len() + self.shared.in_flight.load(Ordering::Relaxed)
    }

    /// The cached ProtonDB answer for a Steam appid (tier, unix time asked), if any.
    #[cfg(test)]
    pub fn protondb_cached(&self, appid: u32) -> Option<(Option<String>, i64)> {
        self.shared.proton.lock().get(appid).map(|e| (e.tier.clone(), e.at))
    }
}

impl Drop for MetadataFetcher {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        let mut q = self.shared.q.lock();
        q.jobs.clear();
        q.background.clear();
        drop(q);
        self.shared.cv.notify_all();
    }
}

impl crate::app::AppState {
    /// Silent background ProtonDB refresh for the library's Steam games (each asked at most once
    /// per ~2 weeks; nothing happens offline or with Steam store lookups switched off). Cheap:
    /// meant to run after every scan.
    pub fn queue_protondb(&self) {
        if !self.config.metadata.steam_store {
            return;
        }
        for g in &self.library.games {
            self.metadata.request_protondb(g);
        }
    }

    /// "Also match non-Steam games by exact title" switched on after games were looked up: give
    /// every PC game without a Steam id that lacks details one Steam-by-title lookup (once per
    /// game, ever: `title_backfill`).
    pub(crate) fn queue_title_backfill(&mut self) {
        let m = &self.config.metadata;
        if !m.match_by_title || !m.meta_source_on(MetaSource::Steam) {
            return;
        }
        for g in self.title_backfill.games_to_ask(&self.db, (), &self.library.games, true) {
            self.metadata.request_title_backfill(g);
        }
    }

    pub(crate) fn title_backfill_done(&mut self, id: GameId) {
        self.title_backfill.mark_done(&self.db, id);
    }

    /// The rich description the game page shows for a game instead of its plain one: None
    /// while rich descriptions are off, when the user wrote their own description or
    /// Wikipedia's is shown (those win over the store's), or when the store has none. One never
    /// fetched is asked for (once a session; a failed fetch is tried again next session) and
    /// arrives later: `RichDescriptions::generation` changes. One older than `RICH_REFRESH` is
    /// shown and asked for again, so a store page edited later is picked up.
    pub(crate) fn rich_description(&mut self, id: GameId) -> Option<String> {
        let g = self.library.get(id)?;
        let own = g.edits.description.as_deref().is_some_and(|d| !d.trim().is_empty());
        if !self.config.metadata.rich_descriptions || own || g.meta.wikipedia.is_some() {
            return None;
        }
        match self.db.rich_description(id) {
            Ok(Some(md)) => {
                let at = self.db.rich_description_at(id).ok().flatten().unwrap_or(0);
                if crate::model::now_unix() - at > RICH_REFRESH && self.rich.asked.insert(id) {
                    self.metadata.request_rich(g);
                }
                (!md.is_empty()).then_some(md)
            }
            Ok(None) => {
                if self.rich.asked.insert(id) {
                    self.metadata.request_rich(g);
                }
                None
            }
            Err(e) => {
                log::warn!("rich description of {id}: {e}");
                None
            }
        }
    }

    /// The page shows a rich description some of whose pictures or clips aren't on disk (the
    /// folder's budget removed them, or a download was cut off): fetched again, once a session.
    pub(crate) fn rich_media_missing(&mut self, id: GameId) {
        if let Some(g) = self.library.get(id)
            && self.rich.asked.insert(id)
        {
            self.metadata.request_rich(g);
        }
    }

    /// Rich descriptions are off: their pictures and clips are removed from disk, as nothing
    /// shows them (at start and when the switch goes off). The stored texts stay, a few
    /// kilobytes each; switched on again, a page shows its text at once and fetches the
    /// pictures again, as it is told the folder changed.
    pub(crate) fn rich_prune(&mut self) {
        if self.config.metadata.rich_descriptions {
            return;
        }
        let dir = rich::media::dir(&self.paths.art_dir());
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {
                log::info!("metadata: rich descriptions are off: removed {}", dir.display());
                self.rich.asked.clear();
                self.rich.generation += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("metadata: removing {}: {e}", dir.display()),
        }
    }

    /// The game's stored rich description was cleared (`Db::replace_fetched`): asked for again
    /// the next time its page shows, this session too.
    pub(crate) fn rich_forget(&mut self, id: GameId) {
        self.rich.asked.remove(&id);
        self.rich.generation += 1;
    }

    /// A rich-description fetch answered: stored ("" = the store has none, so it isn't asked
    /// again), and the game page told.
    pub(crate) fn rich_answered(&mut self, id: GameId, md: Option<&str>) {
        if let Some(md) = md
            && self.db.set_rich_description(id, md).is_ok()
        {
            self.rich.generation += 1;
        }
    }
}

/// How old a stored rich description may get (seconds) before its page asks for it again.
const RICH_REFRESH: i64 = 30 * 24 * 3600;

/// Rich descriptions on the app's side: the games asked for this session, and a counter the
/// game page compares with its own to know when one arrived.
#[derive(Default)]
pub struct RichDescriptions {
    asked: HashSet<GameId>,
    pub generation: u64,
}

/// The DB `kv` key of the title backfill's list (`backfill`).
pub const TITLE_BACKFILL_KV: &str = "title_backfill";
/// The DB `kv` key of the Steam games asked for their store clip.
pub const CLIP_BACKFILL_KV: &str = "store_clip_backfill";

fn sgdb_key(cfg: &MetadataConfig) -> Option<&str> {
    cfg.steamgriddb_key.as_deref().map(str::trim).filter(|k| !k.is_empty())
}

/// Why a lookup the user asked for can't run: no source applies to the game.
fn no_source_text(cfg: &MetadataConfig) -> String {
    if !cfg.wikipedia && cfg.igdb_credentials().is_none() {
        "No metadata source can look this game up: switch Wikipedia on or set up IGDB in Settings → Metadata".into()
    } else {
        "No metadata source can look this game up: set up IGDB in Settings → Metadata".into()
    }
}

fn eligible(job: &Job, cfg: &MetadataConfig) -> bool {
    match job.only {
        Some(OnlySource::Igdb) => return igdb_wanted(job, cfg),
        Some(OnlySource::IgdbTimeToBeat) => return igdb_set_up(cfg),
        Some(OnlySource::Wikipedia) => return wikipedia_wanted(job, cfg),
        Some(OnlySource::SteamTitle) => return title_wanted(job, cfg),
        Some(OnlySource::Rich) => return rich_wanted(job, cfg),
        Some(OnlySource::StoreClip) => return clip_wanted(job, cfg),
        None => {}
    }
    let w = job.want;
    if !w.any_art() && !w.meta && !w.protondb {
        return false;
    }
    // Steam's store page is only asked while Steam is on in the metadata source list.
    let steam_meta = w.meta && job.store_allowed(cfg, MetaSource::Steam);
    let steam = job.steam_appid.is_some() && cfg.steam_store && (w.any_art() || w.protondb || steam_meta);
    let sgdb = sgdb_key(cfg).is_some() && (w.cover || w.hero || w.logo);
    steam || title_wanted(job, cfg) || sgdb || igdb_wanted(job, cfg) || wikipedia_wanted(job, cfg)
}

/// Steam may be searched for this game's exact title: it misses metadata, Steam doesn't know
/// it by id, Steam's store page is allowed for it, and a title search applies (`title_search`).
fn title_wanted(job: &Job, cfg: &MetadataConfig) -> bool {
    job.want.meta && job.steam_appid.is_none() && job.store_allowed(cfg, MetaSource::Steam) && title_search(job, cfg)
}

/// May the stores be searched for this game's exact title (a game they don't know by id)?
/// Only when the user switched title matching on (PC games only: console titles aren't in the
/// PC stores), asked for this very lookup (Download metadata…) or picked a store for this game:
/// a title is never sent to a store unasked.
fn title_search(job: &Job, cfg: &MetadataConfig) -> bool {
    !job.name.trim().is_empty()
        && (job.source_pref.is_some() || (job.pc_game && (cfg.match_by_title || job.lookup.is_some())))
}

/// The game's full store description may be fetched: rich descriptions are on and a store that
/// knows the game by id may supply its metadata.
fn rich_wanted(job: &Job, cfg: &MetadataConfig) -> bool {
    cfg.rich_descriptions && job.steam_appid.is_some() && job.store_allowed(cfg, MetaSource::Steam)
}

/// Store clips are on for a Steam game, the store may be asked, and ffmpeg is there to play
/// the clip.
fn clip_wanted(job: &Job, cfg: &MetadataConfig) -> bool {
    cfg.store_clips
        && cfg.steam_store
        && job.store_allowed(cfg, MetaSource::Steam)
        && job.steam_appid.is_some()
        && rich::media::clips_wanted()
}

/// Wikipedia is on and could supply this game's description.
fn wikipedia_wanted(job: &Job, cfg: &MetadataConfig) -> bool {
    cfg.wikipedia && wikipedia::allowed() && job.wiki.allowed && (job.wiki.missing || cfg.prefer_wikipedia)
}

/// IGDB is set up for metadata and the game misses something it could fill.
fn igdb_wanted(job: &Job, cfg: &MetadataConfig) -> bool {
    igdb_set_up(cfg) && (job.want.meta || job.want.extra)
}

/// IGDB is switched on for metadata with the user's Twitch app.
fn igdb_set_up(cfg: &MetadataConfig) -> bool {
    cfg.igdb_metadata && cfg.igdb_credentials().is_some()
}

/// Something an add-on could fill (description or art).
fn addon_eligible(job: &Job) -> bool {
    let w = job.want;
    w.meta || w.cover || w.hero || w.logo
}

/// Ask every source that applies to `job` (None: none does, or the game's own add-on failed
/// and the game is asked again another time). An add-on game whose add-on describes its own games
/// (`metadata`): that add-on first, by the game's own id, like a Steam game's store page; the other
/// sources fill what it left empty, and only when the add-on lets them look the game up by title
/// (`fill_missing_by_name`), whatever the job is for (background lookups by title included). What
/// the user chose comes first: a store picked for the game, or a game picked from a lookup's
/// candidates; the add-on then fills the gaps. Metadata add-ons asked by name come last.
fn ask_all(
    w: &mut Worker<impl Http>,
    job: &Job,
    cfg: &MetadataConfig,
    sources: Option<&AddonSources>,
    background: bool,
) -> Option<R<FetchResult>> {
    let own = sources.and_then(|a| Some((a, a.own(job)?)));
    let user_choice = job.source_pref.is_some() || job.lookup.as_ref().is_some_and(|l| l.pick.is_some());
    let by_title = user_choice || own.as_ref().is_none_or(|(_, o)| o.by_name);
    if !by_title && job.only.is_some() {
        // A background lookup by title for a game its add-on keeps to itself: done, with nothing.
        return Some(Ok(FetchResult::empty(job)));
    }
    let foreground = addon_eligible(job) && !background;
    let ask_own = own.as_ref().filter(|(_, o)| foreground && o.answers);
    let addons = sources.filter(|a| foreground && by_title && a.any());
    let builtin = by_title && eligible(job, cfg);
    if !builtin && addons.is_none() && ask_own.is_none() {
        // Its add-on describes its games but is off or broken now: asked another time. Otherwise
        // nothing may be asked about a game its add-on keeps to itself: done, with nothing.
        if own.as_ref().is_some_and(|(_, o)| o.describes && !o.answers) {
            return None;
        }
        return (!by_title).then(|| Ok(FetchResult::empty(job)));
    }
    use crate::addons::metadata::OwnError;
    let own_answer = match ask_own {
        Some((a, o)) => match w.ask_own_addon(job, a, &o.addon, &o.game) {
            Ok(r) => Some(r),
            // It ran out of time: nothing is recorded, so the game is asked again another time.
            // A lookup the user waits for goes on with the other sources.
            Err(OwnError::Unreachable) if job.lookup.is_none() => return None,
            // It answered with an error and nothing else may be asked: asked again another time.
            Err(OwnError::Failed) if job.lookup.is_none() && !by_title => return None,
            // It answered with an error: the other sources carry on.
            Err(_) => None,
        },
        None => None,
    };
    let r = if builtin { w.process(job, cfg) } else { Ok(FetchResult::empty(job)) };
    let r = match (r, own_answer) {
        (Ok(r), Some(own)) if user_choice => Ok(r.filled_from(own)),
        (Ok(r), Some(own)) => Ok(own.over(r)),
        // The others couldn't be reached: the whole job is tried again later.
        (r, _) => r,
    };
    let own_id = ask_own.map(|(_, o)| o.addon.as_str());
    Some(match (r, addons) {
        (Ok(mut r), Some(a)) => {
            w.ask_addons(job, a, &mut r, own_id);
            Ok(r)
        }
        (r, _) => r,
    })
}

fn run_worker(sh: &Shared, tx: &Sender<FetchResult>, ctx: &egui::Context, w: &mut Worker<impl Http>) {
    let mut offline_until: Option<Instant> = None;
    loop {
        let job = {
            let mut q = sh.q.lock();
            loop {
                if sh.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(j) = q.jobs.pop_front() {
                    sh.in_flight.fetch_add(1, Ordering::Relaxed);
                    break (j, false);
                }
                if let Some(j) = q.background.pop_front() {
                    break (j, true);
                }
                sh.cv.wait(&mut q);
            }
        };
        let (job, background) = job;
        let cfg = sh.cfg.lock().clone();
        // The user waits for their own lookup: it is tried even while background lookups pause.
        let offline = job.lookup.is_none() && offline_until.is_some_and(|t| Instant::now() < t);
        let sources = sh.addons.lock().clone();
        if let Some(r) = if offline { None } else { ask_all(w, &job, &cfg, sources.as_ref(), background) } {
            match r {
                Ok(r)
                    if job.want.protondb_only()
                        && (r.meta.protondb.is_none() || r.meta.protondb == job.known_protondb) =>
                {
                    // Nothing new (same tier, no report, paused): no DB write.
                }
                Ok(r) => {
                    let _ = tx.send(r);
                    ctx.request_repaint();
                }
                Err(Transient(e)) => {
                    log::info!("metadata: {} ({}): {e}; pausing online lookups", job.name, job.id);
                    offline_until = Some(Instant::now() + OFFLINE_BACKOFF);
                    if job.lookup.is_some() {
                        let mut r = FetchResult::empty(&job);
                        r.error =
                            Some("Couldn't reach the metadata sources. Check the connection and try again.".into());
                        let _ = tx.send(r);
                        ctx.request_repaint();
                    }
                }
            }
        } else if job.lookup.is_some() {
            // Nothing could be asked: still answer, so the dialog doesn't wait forever.
            let _ = tx.send(FetchResult::empty(&job));
            ctx.request_repaint();
        }
        if !background {
            sh.in_flight.fetch_sub(1, Ordering::Relaxed);
        }
        let idle = {
            let mut q = sh.q.lock();
            if job.lookup.is_none() && !matches!(job.only, Some(OnlySource::Rich | OnlySource::StoreClip)) {
                // (A lookup the user asked for, a rich-description fetch and a store clip never
                // hold the game's place in the queue.)
                q.ids.remove(&job.id);
            }
            q.jobs.is_empty() && q.background.is_empty()
        };
        // Save the ProtonDB timestamps now and then (and when the queue runs dry), not per job.
        let dirty = w.proton.lock().dirty;
        if dirty > 0 && (idle || dirty >= 25) {
            w.save_protondb();
        }
    }
}

#[cfg(test)]
mod tests;
