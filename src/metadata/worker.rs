//! The metadata worker: HTTP (mocked in tests), polite per-host throttling, and processing one
//! job through the sources (Steam store and CDN, SteamGridDB, IGDB, Wikipedia, ProtonDB,
//! metadata add-ons).

use super::*;

// ---------------------------------------------------------------------------------------------
// HTTP

/// A response with any status code.
pub(crate) struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Minimal HTTP GET used by the worker (mocked in tests).
pub(crate) trait Http {
    /// Err = network-level failure (DNS, connect, TLS, timeout, body too large).
    fn get(&mut self, url: &str, bearer: Option<&str>, limit: u64) -> Result<HttpResponse, String>;
    /// GET that doesn't follow a redirect: a 3xx answer comes back with its `Location`, for the
    /// caller to check before going on (a rich description's media, whose every hop must pass
    /// the store's allow-list). Otherwise like `get`, without a key.
    fn get_once(&mut self, url: &str, limit: u64) -> Result<(HttpResponse, Option<String>), String>;
    /// POST with extra headers (IGDB, Twitch). Body only read for 200.
    fn post(&mut self, url: &str, headers: &[(&str, String)], body: &str, limit: u64) -> Result<HttpResponse, String> {
        let _ = (url, headers, body, limit);
        Err("POST is not supported".into())
    }
}

pub(super) struct UreqHttp {
    agent: ureq::Agent,
    /// The same, following no redirect (`get_once`).
    once: ureq::Agent,
}

impl UreqHttp {
    pub(super) fn new() -> UreqHttp {
        let agent = |redirects| {
            let cfg = ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(5)))
                .timeout_global(Some(Duration::from_secs(20)))
                .user_agent(USER_AGENT)
                .http_status_as_error(false)
                .max_redirects(redirects)
                .build();
            ureq::Agent::new_with_config(cfg)
        };
        UreqHttp { agent: agent(5), once: agent(0) }
    }
}

/// The body of a 200 answer (others have none here), at most `limit` bytes (`TOO_BIG`).
fn read_body(resp: &mut ureq::http::Response<ureq::Body>, limit: u64) -> Result<Vec<u8>, String> {
    if resp.status().as_u16() != 200 {
        return Ok(Vec::new());
    }
    resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => TOO_BIG.to_string(),
        e => e.to_string(),
    })
}

impl Http for UreqHttp {
    fn get(&mut self, url: &str, bearer: Option<&str>, limit: u64) -> Result<HttpResponse, String> {
        crate::art::net::check_allowed(url)?;
        let mut req = self.agent.get(url);
        if let Some(k) = bearer {
            req = req.header("Authorization", format!("Bearer {k}"));
        }
        let mut resp = req.call().map_err(|e| e.to_string())?;
        let body = read_body(&mut resp, limit)?;
        Ok(HttpResponse { status: resp.status().as_u16(), body })
    }

    fn get_once(&mut self, url: &str, limit: u64) -> Result<(HttpResponse, Option<String>), String> {
        crate::art::net::check_allowed(url)?;
        let mut resp = self.once.get(url).call().map_err(|e| e.to_string())?;
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
        let body = read_body(&mut resp, limit)?;
        Ok((HttpResponse { status: resp.status().as_u16(), body }, location))
    }

    fn post(&mut self, url: &str, headers: &[(&str, String)], body: &str, limit: u64) -> Result<HttpResponse, String> {
        crate::art::net::check_allowed(url)?;
        let mut req = self.agent.post(url).header("Accept", "application/json");
        for (k, v) in headers {
            req = req.header(*k, v.as_str());
        }
        let mut resp = req.send(body).map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let body = if status == 200 {
            resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };
        Ok(HttpResponse { status, body })
    }
}

/// Minimum spacing between requests per host class.
pub(crate) struct Throttle {
    pub(super) store: Duration,
    cdn: Duration,
    sgdb: Duration,
    protondb: Duration,
    igdb: Duration,
    wikipedia: Duration,
    last: [Option<Instant>; 6],
}

#[derive(Clone, Copy)]
pub(super) enum Host {
    Store = 0,
    Cdn = 1,
    Sgdb = 2,
    ProtonDb = 3,
    /// api.igdb.com and id.twitch.tv (4 requests / s, through `igdb::wait_turn`).
    Igdb = 4,
    /// en.wikipedia.org (one request at a time, as Wikimedia asks).
    Wikipedia = 5,
}

impl Throttle {
    pub(super) fn polite() -> Throttle {
        Throttle {
            // The store's appdetails API allows about 200 requests per 5 minutes per IP;
            // 1.1 s spacing (~270 per 5 min) gets a big library rate limited (429) part way.
            store: Duration::from_millis(STORE_GAP_MS),
            cdn: Duration::from_millis(150),
            sgdb: Duration::from_millis(300),
            // No published limit; one request a second keeps a big library's first pass gentle.
            protondb: Duration::from_millis(1000),
            igdb: Duration::from_millis(500),
            // No hard limit for serial requests; a second apart keeps a big first pass gentle.
            wikipedia: Duration::from_millis(1000),
            last: [None; 6],
        }
    }
    #[cfg(test)]
    pub(crate) fn none() -> Throttle {
        Throttle {
            store: Duration::ZERO,
            cdn: Duration::ZERO,
            sgdb: Duration::ZERO,
            protondb: Duration::ZERO,
            igdb: Duration::ZERO,
            wikipedia: Duration::ZERO,
            last: [None; 6],
        }
    }
    pub(super) fn wait(&mut self, h: Host) {
        let gap = match h {
            Host::Store => self.store,
            Host::Cdn => self.cdn,
            Host::Sgdb => self.sgdb,
            Host::ProtonDb => self.protondb,
            Host::Igdb => self.igdb,
            Host::Wikipedia => self.wikipedia,
        };
        if matches!(h, Host::Igdb) && !gap.is_zero() {
            // One window for the whole process, shared with the artwork engine.
            crate::igdb::wait_turn(None);
            self.last[h as usize] = Some(Instant::now());
            return;
        }
        if let Some(t) = self.last[h as usize] {
            let since = t.elapsed();
            if since < gap {
                std::thread::sleep(gap - since);
            }
        }
        self.last[h as usize] = Some(Instant::now());
    }
}

// ---------------------------------------------------------------------------------------------
// Job processing

/// Network failure / server trouble / rate limit: retry next session.
#[derive(Debug)]
pub(crate) struct Transient(pub String);

pub(super) type R<T> = Result<T, Transient>;

/// Where a redirect from `from` to `location` goes: an absolute address as it is, one starting
/// with `//` over https, one starting with `/` on `from`'s host; anything else is left for the
/// allow-list to refuse.
fn redirect_target(from: &str, location: &str) -> String {
    let location = location.trim();
    if let Some(rest) = location.strip_prefix("//") {
        return format!("https://{rest}");
    }
    if location.starts_with('/')
        && let Some(after) = from.split_once("://")
    {
        let host = after.1.split(['/', '?', '#']).next().unwrap_or("");
        return format!("{}://{host}{location}", after.0);
    }
    location.to_string()
}

/// What `Http::get` answers for a body larger than its limit. It is still that large next
/// time, so a caller that can tell it apart remembers it as failed (`Worker::rich_get`).
pub(super) const TOO_BIG: &str = "the answer is larger than the size limit";

/// SteamGridDB said the key is invalid.
pub(super) enum SgdbOutcome {
    Done,
    BadKey,
}

pub(crate) struct Worker<H: Http> {
    pub http: H,
    pub art_dir: PathBuf,
    pub throttle: Throttle,
    /// Set after a 401/403 from SteamGridDB: don't use it again this session.
    pub sgdb_disabled: bool,
    /// ProtonDB answers (shared with `MetadataFetcher`); saved to `<art_dir>/protondb.json`.
    pub proton: Arc<Mutex<protondb::Cache>>,
    /// After a ProtonDB network error / 5xx / 429: skip it until then (other lookups go on).
    pub protondb_paused_until: Option<Instant>,
}

impl<H: Http> Worker<H> {
    pub(crate) fn process(&mut self, job: &Job, cfg: &MetadataConfig) -> R<FetchResult> {
        let mut res = FetchResult::empty(job);
        let mut want = job.want;
        // One source only, and only into what the game lacks (the DB merge lets new values win).
        match job.only {
            Some(OnlySource::Igdb) => {
                if let Some(m) = self.igdb(job, cfg)? {
                    res.meta.fill_from(&m);
                }
            }
            Some(OnlySource::IgdbTimeToBeat) => res.meta.time_to_beat = self.igdb_time_to_beat(job, cfg)?,
            Some(OnlySource::Wikipedia) => {
                if let Some((text, url)) = self.wikipedia(job)? {
                    res.meta.description = Some(text);
                    res.meta.wikipedia = Some(url);
                }
            }
            Some(OnlySource::Rich) => res.rich = self.rich_description(job)?,
            Some(OnlySource::StoreClip) => res.art.video = self.store_clip(job, cfg.store_clip_prefer)?,
            Some(OnlySource::SteamTitle) => {
                // (The tags only when the game has none: they would be dropped below.)
                if let Some(appid) = self.steam_by_title(job, &mut want, &mut res)?
                    && job.known.as_ref().is_none_or(|k| k.themes.is_empty())
                {
                    res.meta.themes = self.steam_tags(appid)?;
                }
            }
            None => {}
        }
        if job.only.is_some() {
            if let Some(known) = &job.known {
                res.meta.keep_only_missing(known);
            }
            return Ok(res);
        }
        let steam_meta = want.meta && job.store_allowed(cfg, MetaSource::Steam);
        // The Steam app whose store page filled the metadata: its community tags are asked
        // last, so IGDB's themes come first when IGDB knows the game.
        let mut steam_page: Option<u32> = None;
        if let (Some(appid), true) = (job.steam_appid, cfg.steam_store) {
            self.steam_art(appid, &mut want, &mut res)?;
            if steam_meta && self.steam_meta(appid, &mut want, &mut res)? {
                steam_page = Some(appid);
            }
        } else if steam_meta && title_search(job, cfg) {
            // Not a Steam game (or not known as one): the store may have it under this title.
            // Trouble there fails the job like trouble on a Steam game's page: retried later,
            // and the worker pauses instead of running into Steam's rate limit.
            steam_page = self.steam_by_title(job, &mut want, &mut res)?;
        }
        let steam_asked = steam_page.is_some() || (job.steam_appid.is_some() && cfg.steam_store);
        let key = sgdb_key(cfg).filter(|_| !self.sgdb_disabled).map(str::to_string);
        if let Some(key) = key
            && (want.cover || want.hero || want.logo)
            && let SgdbOutcome::BadKey = self.sgdb(job, &key, &mut want, &mut res)?
        {
            log::warn!("SteamGridDB rejected the API key; skipping it this session");
            self.sgdb_disabled = true;
            if job.steam_appid.is_none() || !cfg.steam_store {
                // Nothing definitive learned about this game.
                return Err(Transient("SteamGridDB key rejected".into()));
            }
        }
        let mut igdb_matched = false;
        if igdb_wanted(job, cfg) {
            match self.igdb_with(job, cfg, &mut res.candidates) {
                Ok(Some(m)) => {
                    igdb_matched = true;
                    res.meta.fill_from(&m);
                }
                Ok(None) => {}
                // Nothing else was asked: try the whole job again another time.
                Err(e) if !steam_asked => return Err(e),
                Err(Transient(e)) => log::info!("IGDB: {} ({}): {e}", job.name, job.id),
            }
        }
        if wikipedia_wanted(job, cfg) && (cfg.prefer_wikipedia || res.meta.description.is_none()) {
            // Ambiguous IGDB answers are offered first; Wikipedia's only when IGDB had none
            // and found no game either (a game IGDB settled isn't asked about again).
            let mut wiki_candidates = vec![];
            // A lookup the user asked for: the year of the game found (Steam / IGDB) tells
            // same-named articles apart (the user's own year comes first).
            let year = job.wiki.year.or(job.lookup.as_ref().and(res.meta.release_year));
            let found = self.wikipedia_with(job, year, &mut wiki_candidates);
            if res.candidates.is_empty() && !igdb_matched {
                res.candidates = wiki_candidates;
            }
            match found {
                Ok(found) => {
                    if let Some((text, url)) = found {
                        res.meta.description = Some(text);
                        res.meta.wikipedia = Some(url);
                    }
                    // Wikipedia answered: the game needs no background lookup later.
                    res.wiki_backfill = true;
                }
                // Nothing else was asked: try the whole job again another time.
                Err(e) if !steam_asked && !igdb_wanted(job, cfg) => {
                    return Err(e);
                }
                Err(Transient(e)) => log::info!("Wikipedia: {} ({}): {e}", job.name, job.id),
            }
        }
        if let Some(appid) = steam_page
            && res.meta.themes.is_empty()
        {
            res.meta.themes = self.steam_tags(appid)?;
        }
        if let (Some(appid), true, true) = (job.steam_appid, cfg.steam_store, want.protondb) {
            res.meta.protondb = self.protondb(appid, job.protondb_max_age);
        }
        Ok(res)
    }

    /// One IGDB request (POST); Ok(None) for a definitive "no" (4xx) or rejected credentials.
    pub(super) fn igdb_post(&mut self, url: &str, body: &str, cfg: &MetadataConfig) -> R<Option<Vec<u8>>> {
        let Some((id, secret)) = cfg.igdb_credentials() else {
            return Ok(None);
        };
        let secrets = cfg.secrets();
        let token = crate::igdb::token(id, secret, |u| {
            self.throttle.wait(Host::Igdb);
            self.http.post(u, &[], "", MAX_JSON_BYTES).map(|r| (r.status, r.body))
        });
        let token = match token {
            Ok(t) => t,
            Err(crate::igdb::TokenErr::BadCredentials) => {
                log::warn!("Twitch rejected the IGDB client id / secret");
                return Ok(None);
            }
            Err(crate::igdb::TokenErr::Transient(e)) => {
                return Err(Transient(crate::config::redact(&e, &secrets)));
            }
        };
        self.throttle.wait(Host::Igdb);
        let r = self
            .http
            .post(url, &crate::igdb::headers(id, &token), body, MAX_JSON_BYTES)
            .map_err(|e| Transient(crate::config::redact(&e, &secrets)))?;
        match r.status {
            200 => Ok(Some(r.body)),
            401 => {
                // Token expired early: a new one next time.
                crate::igdb::forget_token(id, secret);
                Err(Transient("IGDB: token refused".into()))
            }
            403 => {
                log::warn!("IGDB rejected the client id");
                crate::igdb::mark_rejected(id, secret);
                Ok(None)
            }
            s if is_definitive(s) => Ok(None),
            s => Err(Transient(format!("IGDB: HTTP {s}"))),
        }
    }

    /// IGDB's metadata of the game: by Steam appid (IGDB's external games) or, failing that, by
    /// exact name. None = no confident match.
    pub(super) fn igdb(&mut self, job: &Job, cfg: &MetadataConfig) -> R<Option<Metadata>> {
        self.igdb_with(job, cfg, &mut vec![])
    }

    /// `igdb`; for a lookup the user asked for, the game they picked, and an ambiguous name
    /// search fills `candidates` instead of guessing. The game's time to beat comes with it
    /// (one more request); trouble there costs only the time to beat, asked again later
    /// (`OnlySource::IgdbTimeToBeat`).
    pub(super) fn igdb_with(
        &mut self,
        job: &Job,
        cfg: &MetadataConfig,
        candidates: &mut Vec<Candidate>,
    ) -> R<Option<Metadata>> {
        let Some(g) = self.igdb_game(job, cfg, candidates)? else {
            return Ok(None);
        };
        let mut m = crate::igdb::to_metadata(&g);
        match self.igdb_time_to_beat_of(g.id, cfg) {
            Ok(t) => m.time_to_beat = t,
            Err(Transient(e)) => log::info!("IGDB time to beat: {} ({}): {e}", job.name, job.id),
        }
        Ok(Some(m))
    }

    /// Only the game's time to beat, for a game looked up before (`OnlySource::IgdbTimeToBeat`).
    /// The game is the one its metadata came from: by its stored IGDB page when it has one (the
    /// game the user picked in Download metadata… included). A game the user looked up that has
    /// no IGDB page isn't guessed by name (its pick wasn't IGDB's); others are found the way
    /// `igdb` finds them. Trouble fails the job, so it is asked again another time.
    pub(super) fn igdb_time_to_beat(&mut self, job: &Job, cfg: &MetadataConfig) -> R<Option<TimeToBeat>> {
        use crate::igdb::*;
        let known = job.known.as_deref();
        let id = match known.and_then(|k| k.igdb_url.as_deref()).and_then(slug_of) {
            Some(slug) => match self.igdb_post(&games_url(), &by_slug_body(slug), cfg)? {
                Some(b) => parse_ids(&b).ok_or_else(|| Transient("IGDB: unexpected response".into()))?.first().copied(),
                None => None,
            },
            None if known.is_some_and(|k| k.looked_up) => None,
            None => self.igdb_game(job, cfg, &mut vec![])?.map(|g| g.id),
        };
        match id {
            // No answer at all (a refused request, rejected credentials) isn't "IGDB has none":
            // the job fails and the game is asked again another time.
            Some(id) => match self.igdb_post(&time_to_beat_url(), &time_to_beat_body(id), cfg)? {
                Some(b) => parse_time_to_beat(&b).ok_or_else(|| Transient("IGDB: unexpected response".into())),
                None => Err(Transient("IGDB: no time-to-beat answer".into())),
            },
            None => Ok(None),
        }
    }

    /// IGDB's time to beat of the IGDB game `id` (None: IGDB has none).
    fn igdb_time_to_beat_of(&mut self, id: u64, cfg: &MetadataConfig) -> R<Option<TimeToBeat>> {
        use crate::igdb::*;
        match self.igdb_post(&time_to_beat_url(), &time_to_beat_body(id), cfg)? {
            Some(b) => parse_time_to_beat(&b).ok_or_else(|| Transient("IGDB: unexpected response".into())),
            None => Ok(None),
        }
    }

    /// The IGDB game `igdb_with` describes (see there).
    fn igdb_game(
        &mut self,
        job: &Job,
        cfg: &MetadataConfig,
        candidates: &mut Vec<Candidate>,
    ) -> R<Option<crate::igdb::IgdbGame>> {
        use crate::igdb::*;
        let bad = || Transient("IGDB: unexpected response".into());
        let lookup = job.lookup.as_ref();
        if let Some(Pick::Igdb(id)) = lookup.and_then(|l| l.pick.as_ref()) {
            let Some(b) = self.igdb_post(&games_url(), &by_ids_body(&[*id]), cfg)? else {
                return Ok(None);
            };
            return Ok(parse_games(&b).ok_or_else(bad)?.into_iter().next());
        }
        if let Some(appid) = job.steam_appid {
            let ids = match self.igdb_post(&external_games_url(), &steam_body(appid), cfg)? {
                Some(b) => parse_external(&b).ok_or_else(bad)?,
                None => vec![],
            };
            if !ids.is_empty()
                && let Some(b) = self.igdb_post(&games_url(), &by_ids_body(&ids), cfg)?
                && let Some(g) = parse_games(&b).ok_or_else(bad)?.into_iter().next()
            {
                return Ok(Some(g));
            }
        }
        let name = parse::search_name(&job.name);
        if name.is_empty() {
            return Ok(None);
        }
        let Some(b) = self.igdb_post(&games_url(), &search_body_on(&name, job.igdb_platform), cfg)? else {
            return Ok(None);
        };
        let games = parse_games(&b).ok_or_else(bad)?;
        if lookup.is_none_or(|l| l.pick.is_some()) {
            return Ok(confident(&job.name, &games).cloned());
        }
        // The user asked: one game of that name is the answer; several (or only other names)
        // are offered to pick from.
        let mut same: Vec<&IgdbGame> =
            games.iter().filter(|g| crate::art::sources::same_name(&job.name, &g.name)).collect();
        if same.len() > 1
            && let Some(y) = job.wiki.year
        {
            let of_year: Vec<&IgdbGame> = same.iter().copied().filter(|g| igdb_year(g) == Some(y)).collect();
            if of_year.len() == 1 {
                same = of_year;
            }
        }
        if same.len() == 1 {
            return Ok(Some(same[0].clone()));
        }
        let offer: Vec<&IgdbGame> = if same.is_empty() { games.iter().collect() } else { same };
        candidates.extend(offer.into_iter().take(MAX_CANDIDATES).map(|g| Candidate {
            pick: Pick::Igdb(g.id),
            name: g.name.clone(),
            year: igdb_year(g),
            platforms: g.platforms.join(", "),
            source: "IGDB",
        }));
        Ok(None)
    }

    /// The lead section of the game's English Wikipedia article and the article's URL. None =
    /// no confident match.
    pub(super) fn wikipedia(&mut self, job: &Job) -> R<Option<(String, String)>> {
        self.wikipedia_with(job, job.wiki.year, &mut vec![])
    }

    /// `wikipedia`; for a lookup the user asked for, the article they picked, and same-named
    /// articles it can't tell apart (or only other games' articles) fill `candidates`.
    /// `year` tells same-named articles apart.
    pub(super) fn wikipedia_with(
        &mut self,
        job: &Job,
        year: Option<i32>,
        candidates: &mut Vec<Candidate>,
    ) -> R<Option<(String, String)>> {
        let name = match job.lookup.as_ref().and_then(|l| l.pick.as_ref()) {
            Some(Pick::Wikipedia(title)) => title.clone(),
            _ => parse::search_name(&job.name),
        };
        if name.is_empty() {
            return Ok(None);
        }
        let r = self.get(&wikipedia::search_url(&name), Host::Wikipedia, None, MAX_JSON_BYTES)?;
        match r.status {
            200 => {}
            s if is_definitive(s) => return Ok(None),
            s => return Err(Transient(format!("Wikipedia: HTTP {s}"))),
        }
        let want = wikipedia::Want { name: &job.name, year, platform: job.wiki.platform.as_deref() };
        let Some(l) = job.lookup.as_ref() else {
            return wikipedia::description_from(&r.body, &want)
                .ok_or_else(|| Transient("Wikipedia: unexpected response".into()));
        };
        let pages =
            wikipedia::parse_search(&r.body).ok_or_else(|| Transient("Wikipedia: unexpected response".into()))?;
        let page = match &l.pick {
            Some(Pick::Wikipedia(title)) => pages.iter().find(|p| p.title == *title),
            Some(Pick::Igdb(_)) => wikipedia::pick(&pages, &want),
            None => {
                let page = wikipedia::pick(&pages, &want);
                if page.is_none() {
                    candidates.extend(wikipedia::candidates(&pages, &want).into_iter().take(MAX_CANDIDATES).map(|p| {
                        Candidate {
                            pick: Pick::Wikipedia(p.title.clone()),
                            name: p.title.clone(),
                            year: wikipedia::page_year(p),
                            platforms: String::new(),
                            source: "Wikipedia",
                        }
                    }));
                }
                page
            }
        };
        Ok(page.and_then(wikipedia::text_of))
    }

    /// The game's own add-on asked for it by its own id (`fetch` with `own: true`): its answer,
    /// art downloaded, as a result of its own (the caller puts it over the other sources').
    /// A failing add-on answers nothing (logged and kept as its last error).
    /// Err: it gave no answer (see `OwnError`).
    pub(super) fn ask_own_addon(
        &mut self,
        job: &Job,
        a: &AddonSources,
        addon: &str,
        game: &str,
    ) -> Result<FetchResult, crate::addons::metadata::OwnError> {
        let mut res = FetchResult::empty(job);
        let user_asked = job.lookup.is_some();
        if let Some(found) = crate::addons::metadata::fetch_own(&a.mgr, &a.cfg, addon, game, &job.name, user_asked)? {
            log::info!("metadata: {} ({}) from its add-on {addon}", job.name, job.id);
            self.take_addon_answer(job, &found, &mut res);
        }
        Ok(res)
    }

    /// Fill what the built-in sources left missing from the enabled metadata add-ons. Their
    /// failures never fail the job (logged and kept as the add-on's last error).
    /// `skip`: the game's own add-on (asked by id already).
    pub(super) fn ask_addons(&mut self, job: &Job, a: &AddonSources, res: &mut FetchResult, skip: Option<&str>) {
        let w = job.want;
        let need_meta = w.meta && res.meta.description.is_none();
        let need = |want: bool, have: &Option<PathBuf>| want && have.is_none();
        if !need_meta && !need(w.cover, &res.art.cover) && !need(w.hero, &res.art.hero) && !need(w.logo, &res.art.logo)
        {
            return;
        }
        let Some(found) = crate::addons::metadata::lookup(&a.mgr, &a.cfg, &job.name, None, skip) else {
            return;
        };
        log::info!("metadata: {} ({}) from add-on {}", job.name, job.id, found.addon);
        self.take_addon_answer(job, &found, res);
    }

    /// An add-on's answer into the gaps of `res`: its metadata (when the job wants metadata),
    /// its local art, and its art addresses downloaded into `<art_dir>/addon/<game id>/`.
    fn take_addon_answer(&mut self, job: &Job, found: &crate::addons::metadata::AddonMetadata, res: &mut FetchResult) {
        let w = job.want;
        if w.meta {
            res.meta.fill_from(&found.meta);
        }
        res.art.fill_from(&found.art.local);
        let dir = self.art_dir.join("addon").join(job.id.to_string());
        let urls = &found.art.urls;
        for (want, slot, url, stem) in [
            (w.cover, &mut res.art.cover, &urls.cover, "cover"),
            (w.hero, &mut res.art.hero, &urls.hero, "hero"),
            (w.logo, &mut res.art.logo, &urls.logo, "logo"),
            (w.banner, &mut res.art.banner, &urls.banner, "banner"),
        ] {
            if !want || slot.is_some() {
                continue;
            }
            let Some(url) = url.as_deref().filter(|u| u.starts_with("https://") || u.starts_with("http://")) else {
                continue;
            };
            match self.download(url, &dir, stem, Host::Cdn, None) {
                Ok(p) => *slot = p,
                Err(Transient(e)) => log::info!("metadata add-on art for {}: {e}", job.name),
            }
        }
    }

    /// The ProtonDB tier: from the cache while fresh, else asked online. Failures never fail
    /// the job (the art / store answers already gathered still count): they pause ProtonDB
    /// lookups for a while and leave the cache alone, so the next pass asks again.
    pub(super) fn protondb(&mut self, appid: u32, max_age: i64) -> Option<String> {
        let now = now_unix();
        {
            let c = self.proton.lock();
            if c.is_fresh(appid, max_age, now) {
                return c.get(appid).and_then(|e| e.tier.clone());
            }
        }
        if self.protondb_paused_until.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let fail = |w: &mut Self, why: String| {
            log::info!("ProtonDB {appid}: {why}; pausing ProtonDB lookups");
            w.protondb_paused_until = Some(Instant::now() + OFFLINE_BACKOFF);
            None
        };
        let r = match self.get(&protondb::url(appid), Host::ProtonDb, None, MAX_JSON_BYTES) {
            Ok(r) => r,
            Err(Transient(e)) => return fail(self, e),
        };
        let tier = match r.status {
            200 => match protondb::parse_summary(&r.body) {
                Some(t) => t,
                None => return fail(self, "unexpected response".into()),
            },
            // 404: no reports for this game yet.
            s if is_definitive(s) => None,
            s => return fail(self, format!("HTTP {s}")),
        };
        self.proton.lock().record(appid, tier.clone(), now);
        tier
    }

    /// Write the ProtonDB cache (atomic) when it changed.
    pub(crate) fn save_protondb(&mut self) {
        let bytes = {
            let mut c = self.proton.lock();
            if c.dirty == 0 {
                return;
            }
            c.dirty = 0;
            c.to_json()
        };
        let path = protondb::Cache::path(&self.art_dir);
        if let Err(e) = write_atomic(&path, &bytes) {
            log::warn!("{}: {e}", path.display());
        }
    }

    /// The missing art slots from Steam's CDN (`<art_dir>/steam/<appid>/`).
    pub(super) fn steam_art(&mut self, appid: u32, want: &mut Wanted, res: &mut FetchResult) -> R<()> {
        let dir = self.art_dir.join("steam").join(appid.to_string());
        let cdn = |f: &str| format!("{STEAM_CDN}/{appid}/{f}");
        if want.cover {
            let mut got = existing(&dir, "library_600x900_2x").or_else(|| existing(&dir, "library_600x900"));
            if got.is_none() {
                got = self.download(&cdn("library_600x900_2x.jpg"), &dir, "library_600x900_2x", Host::Cdn, None)?;
            }
            if got.is_none() {
                got = self.download(&cdn("library_600x900.jpg"), &dir, "library_600x900", Host::Cdn, None)?;
            }
            if got.is_some() {
                want.cover = false;
            }
            res.art.cover = got;
        }
        if want.hero {
            res.art.hero = self.download(&cdn("library_hero.jpg"), &dir, "library_hero", Host::Cdn, None)?;
            want.hero &= res.art.hero.is_none();
        }
        if want.logo {
            res.art.logo = self.download(&cdn("logo.png"), &dir, "logo", Host::Cdn, None)?;
            want.logo &= res.art.logo.is_none();
        }
        if want.banner {
            res.art.banner = self.download(&cdn("header.jpg"), &dir, "header", Host::Cdn, None)?;
            want.banner &= res.art.banner.is_none();
        }
        Ok(())
    }

    /// The metadata of the one Steam app titled exactly like the game (`exact_title`), when the
    /// release year agrees with the year the name carries (else the game's known year): a
    /// same-titled game of another year ("Prey (2006)" and Steam's Prey of 2017) is left alone.
    /// Metadata only: art and ProtonDB stay with games Steam knows by id. Returns the app whose
    /// page was taken.
    fn steam_by_title(&mut self, job: &Job, want: &mut Wanted, res: &mut FetchResult) -> R<Option<u32>> {
        use crate::art::sources::{exact_title, search_terms};
        let mut hit = None;
        for term in search_terms(&job.name) {
            hit = exact_title(&job.name, &self.store_search(&term)?).cloned();
            if hit.is_some() {
                break;
            }
        }
        let Some(hit) = hit else {
            return Ok(None);
        };
        let found = self.steam_meta(hit.appid, want, res)?;
        // A hit titled with the game's own year ("DOOM (1993)") is that game, whatever date
        // the store gives its re-release; otherwise the page's year has to agree with the
        // year in the name, else the year the game already has.
        let year = parse::title_year(&job.name).or(job.wiki.year);
        let dated = year.is_some() && parse::title_year(&hit.name) == year;
        if let (false, Some(y), Some(got)) = (dated, year, res.meta.release_year)
            && (got - y).abs() > 1
        {
            log::info!("Steam search: {} ({}): app {} is from {got}, not {y}; skipped", job.name, job.id, hit.appid);
            res.meta = Metadata::default();
            want.meta = true;
            return Ok(None);
        }
        Ok(found.then_some(hit.appid))
    }

    /// Steam's search hits for `term` (none for a definitive "nothing"; trouble is transient).
    fn store_search(&mut self, term: &str) -> R<Vec<crate::art::sources::StoreHit>> {
        use crate::art::sources::{parse_storesearch, storesearch_url};
        let r = self.get(&storesearch_url(term), Host::Store, None, MAX_JSON_BYTES)?;
        match r.status {
            200 => parse_storesearch(&r.body).ok_or_else(|| Transient("storesearch: unexpected response".into())),
            s if is_definitive(s) => Ok(vec![]),
            s => Err(Transient(format!("storesearch: HTTP {s}"))),
        }
    }

    /// The community's top tags of an app (`parse_hover_tags`); none when the store has no
    /// such page. Rate limiting and server trouble are transient, as on the store's other
    /// pages: the job is retried later and the worker pauses.
    fn steam_tags(&mut self, appid: u32) -> R<Vec<String>> {
        let url = format!("{STEAM_HOVER}/{appid}?l=english");
        let r = self.get(&url, Host::Store, None, MAX_JSON_BYTES)?;
        match r.status {
            200 => Ok(parse::parse_hover_tags(&r.body)),
            s if is_definitive(s) => Ok(vec![]),
            s => Err(Transient(format!("Steam tags: HTTP {s}"))),
        }
    }

    /// The game's full store description in `rich`'s subset ("" when the store has none). Only
    /// Steam supplies one so far: GOG and Epic join here, by the game's id in their store and
    /// with their hosts in `rich::hosts`, once they supply metadata.
    fn rich_description(&mut self, job: &Job) -> R<Option<String>> {
        let Some(appid) = job.steam_appid else {
            return Ok(None);
        };
        let url = format!("{STEAM_STORE}?appids={appid}&l=english");
        let r = self.get(&url, Host::Store, None, MAX_JSON_BYTES)?;
        let html = match r.status {
            200 => parse::appdetails_html(&r.body, appid)
                .ok_or_else(|| Transient("appdetails: unexpected response".into()))?,
            s if is_definitive(s) => String::new(),
            s => return Err(Transient(format!("appdetails: HTTP {s}"))),
        };
        // The text is the store's: should it still find a bug in the converter, that game has no
        // rich description, and the metadata thread (every later lookup) carries on.
        let md = std::panic::catch_unwind(|| rich::from_html(MetaSource::Steam, &html)).unwrap_or_else(|_| {
            log::warn!("metadata: the description of Steam app {appid} couldn't be converted");
            String::new()
        });
        self.rich_media(MetaSource::Steam, &md);
        Ok(Some(md))
    }

    /// Download the pictures and clips of a rich description (each once, at most
    /// `media::MAX_PICTURES` and `media::MAX_CLIPS`, only from the store's own hosts, clips only
    /// where ffmpeg can play them, together at most `media::PER_DESCRIPTION`) into the desc/
    /// folder, then keep the folder within its budget.
    /// Neither fails the job (the page shows a caption or the clip's still instead); trouble
    /// reaching the server stops the rest until the page is opened again.
    fn rich_media(&mut self, store: MetaSource, md: &str) {
        use rich::media;
        let dir = media::dir(&self.art_dir);
        let blocks = rich::parse(md);
        let ours = |u: &&str| rich::allowed(store, rich::Use::Media, u);
        let pictures = rich::picture_urls(&blocks).into_iter().filter(ours).take(media::MAX_PICTURES);
        let clips = rich::clip_urls(&blocks).into_iter().filter(ours).take(media::MAX_CLIPS);
        let clips = clips.filter(|_| media::clips_wanted());
        let mut kept: Vec<PathBuf> = vec![];
        let mut bytes = 0;
        for (url, clip) in pictures.map(|u| (u, false)).chain(clips.map(|u| (u, true))) {
            if bytes >= media::PER_DESCRIPTION {
                log::info!("metadata: description media: this description's share of the folder is full");
                break;
            }
            let got = if clip { self.rich_clip(store, url, &dir) } else { self.rich_picture(store, url, &dir) };
            match got {
                Ok(p) => {
                    bytes += p.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
                    kept.extend(p);
                }
                Err(Transient(e)) => {
                    log::info!("metadata: description media {url}: {e}");
                    break;
                }
            }
        }
        media::keep_within(&dir, media::BUDGET, &kept);
    }

    /// Download one picture or clip of a rich description, following at most `MAX_HOPS`
    /// redirects, each only to where the description itself may point (`rich::allowed`: https,
    /// the store's own hosts); a server can't send the download elsewhere. None, remembered as
    /// failed like a refused one, for a redirect elsewhere and for a file larger than `limit`: a
    /// trailer-sized clip would otherwise be asked for on every visit and stop the downloads
    /// after it.
    fn rich_get(
        &mut self,
        store: MetaSource,
        url: &str,
        dir: &Path,
        stem: &str,
        limit: u64,
    ) -> R<Option<HttpResponse>> {
        const MAX_HOPS: usize = 3;
        let mut at = url.to_string();
        for _ in 0..=MAX_HOPS {
            self.throttle.wait(Host::Cdn);
            let (r, location) = match self.http.get_once(&at, limit) {
                Ok(answer) => answer,
                Err(e) if e == TOO_BIG => {
                    log::info!("metadata: description media {url}: {e}");
                    rich::media::mark_failed(dir, stem);
                    return Ok(None);
                }
                Err(e) => return Err(Transient(e)),
            };
            if !(300..400).contains(&r.status) {
                return Ok(Some(r));
            }
            match location.map(|l| redirect_target(&at, &l)) {
                Some(next) if rich::allowed(store, rich::Use::Media, &next) => at = next,
                next => {
                    log::info!("metadata: description media {url}: not following a redirect to {next:?}");
                    break;
                }
            }
        }
        rich::media::mark_failed(dir, stem);
        Ok(None)
    }

    /// A Steam game's store clip (`store_clip.rs`): the kind the user prefers, else the other
    /// (the description's short loop, or a part of the store trailer), on disk or downloaded
    /// into the clips folder. A newly downloaded preferred clip replaces one of the other kind.
    /// None when the store has neither, which is remembered for a while like a refused picture.
    /// Every address is checked against the store's own hosts, redirects included.
    fn store_clip(&mut self, job: &Job, prefer: crate::config::StoreClipPrefer) -> R<Option<PathBuf>> {
        use store_clip::Kind;
        let Some(appid) = job.steam_appid else { return Ok(None) };
        let dir = crate::art::video::clips_dir(&self.art_dir);
        let [first, second] = store_clip::order(prefer);
        if let Some(p) = store_clip::on_disk(&dir, appid, first) {
            return Ok(Some(p));
        }
        let mut details: Option<Option<Vec<u8>>> = None;
        for kind in [first, second] {
            if kind == second
                && let Some(p) = store_clip::on_disk(&dir, appid, kind)
            {
                return Ok(Some(p));
            }
            let stem = store_clip::stem(appid, kind);
            if rich::media::failed_recently(&dir, &stem) {
                continue;
            }
            if details.is_none() {
                details = Some(self.store_details(appid)?);
            }
            let Some(Some(body)) = &details else { return Ok(None) };
            let body = body.clone();
            let got = match kind {
                Kind::Loop => self.store_loop(&body, appid, &dir)?,
                Kind::Trailer => self.store_trailer(&body, appid, &dir)?,
            };
            if let Some(p) = got {
                if kind == first
                    && let Some(old) = store_clip::on_disk(&dir, appid, second)
                {
                    let _ = std::fs::remove_file(old);
                }
                return Ok(Some(p));
            }
        }
        Ok(None)
    }

    /// The game's appdetails answer, None when the store has no page for it.
    fn store_details(&mut self, appid: u32) -> R<Option<Vec<u8>>> {
        let r = self.get(&format!("{STEAM_STORE}?appids={appid}&l=english"), Host::Store, None, MAX_JSON_BYTES)?;
        match r.status {
            200 => Ok(Some(r.body)),
            s if is_definitive(s) => Ok(None),
            s => Err(Transient(format!("appdetails: HTTP {s}"))),
        }
    }

    /// The description's short loop, downloaded as it is.
    fn store_loop(&mut self, details: &[u8], appid: u32, dir: &Path) -> R<Option<PathBuf>> {
        use store_clip::Kind;
        let stem = store_clip::stem(appid, Kind::Loop);
        let found = parse::appdetails_html(details, appid).and_then(|html| store_clip::loop_url(&html));
        let Some((url, ext)) = found else {
            rich::media::mark_failed(dir, &stem);
            return Ok(None);
        };
        let Some(clip) = self.clip_part(&url, dir, &stem, store_clip::MAX_CLIP_BYTES)? else {
            return Ok(None);
        };
        self.keep_clip(&clip, &store_clip::clip_path(dir, appid, Kind::Loop, ext), dir, &stem)
    }

    /// A part of the store trailer: the init segment and the chunks `store_clip::plan` names.
    fn store_trailer(&mut self, details: &[u8], appid: u32, dir: &Path) -> R<Option<PathBuf>> {
        use store_clip::Kind;
        let stem = store_clip::stem(appid, Kind::Trailer);
        let Some(master) = store_clip::trailer_playlist(details, appid) else {
            rich::media::mark_failed(dir, &stem);
            return Ok(None);
        };
        let Some(text) = self.clip_part(&master, dir, &stem, store_clip::MAX_PLAYLIST_BYTES)? else {
            return Ok(None);
        };
        let variants = store_clip::variants(&String::from_utf8_lossy(&text), &master);
        let Some(variant) = store_clip::pick(&variants).map(|v| v.uri.clone()) else {
            rich::media::mark_failed(dir, &stem);
            return Ok(None);
        };
        let Some(text) = self.clip_part(&variant, dir, &stem, store_clip::MAX_PLAYLIST_BYTES)? else {
            return Ok(None);
        };
        let Some(plan) = store_clip::plan(&String::from_utf8_lossy(&text), &variant) else {
            rich::media::mark_failed(dir, &stem);
            return Ok(None);
        };
        let mut clip = vec![];
        let mut chunks = 0;
        for (i, url) in std::iter::once(&plan.init).chain(&plan.chunks).enumerate() {
            let left = store_clip::MAX_CLIP_BYTES.saturating_sub(clip.len() as u64);
            match self.clip_part(url, dir, &stem, left)? {
                Some(body) => clip.extend_from_slice(&body),
                // Over the size cap (or refused) partway: the seconds so far make the clip.
                None if i > 1 => break,
                None => return Ok(None),
            }
            chunks = i;
        }
        if chunks == 0 {
            rich::media::mark_failed(dir, &stem);
            return Ok(None);
        }
        self.keep_clip(&clip, &store_clip::clip_path(dir, appid, Kind::Trailer, "mp4"), dir, &stem)
    }

    /// Write a downloaded clip to `dest`, unless it isn't a video.
    fn keep_clip(&mut self, clip: &[u8], dest: &Path, dir: &Path, stem: &str) -> R<Option<PathBuf>> {
        if !rich::media::is_video(clip) {
            rich::media::mark_failed(dir, stem);
            return Ok(None);
        }
        match write_atomic(dest, clip) {
            Ok(()) => Ok(Some(dest.to_path_buf())),
            Err(e) => Err(Transient(format!("writing {}: {e}", dest.display()))),
        }
    }

    /// One playlist or piece of a store clip: its body, or None (remembered as failed) for an
    /// address off the store's hosts, a refusal or one larger than `limit`.
    fn clip_part(&mut self, url: &str, dir: &Path, stem: &str, limit: u64) -> R<Option<Vec<u8>>> {
        if !rich::allowed(MetaSource::Steam, rich::Use::Media, url) {
            log::info!("metadata: store clip: not asking {url}");
            rich::media::mark_failed(dir, stem);
            return Ok(None);
        }
        let Some(r) = self.rich_get(MetaSource::Steam, url, dir, stem, limit)? else {
            return Ok(None);
        };
        match r.status {
            200 => Ok(Some(r.body)),
            s if is_definitive(s) => {
                rich::media::mark_failed(dir, stem);
                Ok(None)
            }
            s => Err(Transient(format!("store clip: HTTP {s}"))),
        }
    }

    /// One clip of a rich description (`rich_media`), like `rich_picture`: kept as it comes
    /// when it is a WebM / MP4 file the player can open.
    fn rich_clip(&mut self, store: MetaSource, url: &str, dir: &Path) -> R<Option<PathBuf>> {
        use rich::media;
        let Some(dest) = media::clip_path(dir, url) else {
            return Ok(None);
        };
        let stem = media::cache_stem(url);
        if media::clip(dir, url).is_some() {
            return Ok(Some(dest));
        }
        if media::failed_recently(dir, &stem) {
            return Ok(None);
        }
        let Some(r) = self.rich_get(store, url, dir, &stem, media::MAX_CLIP_BYTES)? else {
            return Ok(None);
        };
        match r.status {
            200 if media::is_video(&r.body) => match write_atomic(&dest, &r.body) {
                Ok(()) => Ok(Some(dest)),
                Err(e) => Err(Transient(format!("writing {}: {e}", dest.display()))),
            },
            s if s == 200 || is_definitive(s) => {
                media::mark_failed(dir, &stem);
                Ok(None)
            }
            s => Err(Transient(format!("HTTP {s}"))),
        }
    }

    /// One picture of a rich description (`rich_media`): the copy on disk, else downloaded
    /// (AVIF converted to PNG). None for one that failed lately or fails now, which is then
    /// not asked for again for a while.
    fn rich_picture(&mut self, store: MetaSource, url: &str, dir: &Path) -> R<Option<PathBuf>> {
        use rich::media;
        let stem = media::cache_stem(url);
        if let Some(p) = existing(dir, &stem) {
            return Ok(Some(p));
        }
        if media::failed_recently(dir, &stem) || media::waits_for_ffmpeg(url) {
            return Ok(None);
        }
        let Some(r) = self.rich_get(store, url, dir, &stem, MAX_IMAGE_BYTES)? else {
            return Ok(None);
        };
        match r.status {
            200 => {}
            s if is_definitive(s) => {
                media::mark_failed(dir, &stem);
                return Ok(None);
            }
            s => return Err(Transient(format!("HTTP {s}"))),
        }
        let saved = if media::is_avif(&r.body) {
            let dest = dir.join(format!("{stem}.png"));
            media::avif_to_png(&r.body, &dest).map(|()| dest)
        } else if let Some(ext) = parse::image_ext(&r.body) {
            let dest = dir.join(format!("{stem}.{ext}"));
            match write_atomic(&dest, &r.body) {
                Ok(()) => Ok(dest),
                // A local disk problem, not the picture's: tried again next time.
                Err(e) => return Err(Transient(format!("writing {}: {e}", dest.display()))),
            }
        } else {
            Err("not a picture".to_string())
        };
        match saved {
            Ok(p) => Ok(Some(p)),
            Err(e) => {
                log::info!("metadata: description picture {url}: {e}");
                media::mark_failed(dir, &stem);
                Ok(None)
            }
        }
    }

    /// The app's metadata from the store's `appdetails` page (true when the store has the app;
    /// the caller adds `steam_tags` once it keeps the answer). A definitive answer, found or
    /// not, settles `want.meta`; a transient one is returned.
    pub(super) fn steam_meta(&mut self, appid: u32, want: &mut Wanted, res: &mut FetchResult) -> R<bool> {
        let url = format!("{STEAM_STORE}?appids={appid}&l=english");
        let r = self.get(&url, Host::Store, None, MAX_JSON_BYTES)?;
        let found = match r.status {
            200 => match parse::parse_appdetails(&r.body, appid) {
                AppDetails::Found(m) => {
                    res.meta = *m;
                    true
                }
                AppDetails::NotFound => false,
                AppDetails::Invalid => {
                    return Err(Transient("appdetails: unexpected response".into()));
                }
            },
            s if is_definitive(s) => false,
            s => return Err(Transient(format!("appdetails: HTTP {s}"))),
        };
        want.meta = false;
        Ok(found)
    }

    pub(super) fn sgdb(&mut self, job: &Job, key: &str, want: &mut Wanted, res: &mut FetchResult) -> R<SgdbOutcome> {
        // Steam games are addressed by appid; others are searched by name.
        let target = match job.steam_appid {
            Some(appid) => format!("steam/{appid}"),
            None => {
                let name = parse::search_name(&job.name);
                if name.is_empty() {
                    return Ok(SgdbOutcome::Done);
                }
                let url = format!("{SGDB_API}/search/autocomplete/{}", parse::encode_path_segment(&name));
                let r = self.get(&url, Host::Sgdb, Some(key), MAX_JSON_BYTES)?;
                match r.status {
                    200 => match parse::parse_sgdb_search(&r.body) {
                        Some(Some(id)) => format!("game/{id}"),
                        Some(None) => return Ok(SgdbOutcome::Done),
                        None => {
                            return Err(Transient("SteamGridDB search: unexpected response".into()));
                        }
                    },
                    401 | 403 => return Ok(SgdbOutcome::BadKey),
                    s if is_definitive(s) => return Ok(SgdbOutcome::Done),
                    s => return Err(Transient(format!("SteamGridDB search: HTTP {s}"))),
                }
            }
        };
        let dir = self.art_dir.join("sgdb").join(job.id.to_string());
        let kinds: [(bool, &str, &str, &str); 3] = [
            (want.cover, "grids", "?dimensions=600x900&types=static", "cover"),
            (want.hero, "heroes", "?types=static", "hero"),
            (want.logo, "logos", "?types=static", "logo"),
        ];
        for (wanted, kind, query, stem) in kinds {
            if !wanted {
                continue;
            }
            // Reuse a file from an earlier, interrupted run without asking the API again.
            let path = match existing(&dir, stem) {
                Some(p) => Some(p),
                None => {
                    let url = format!("{SGDB_API}/{kind}/{target}{query}");
                    let r = self.get(&url, Host::Sgdb, Some(key), MAX_JSON_BYTES)?;
                    let asset = match r.status {
                        200 => parse::parse_sgdb_assets(&r.body)
                            .ok_or_else(|| Transient(format!("SteamGridDB {kind}: unexpected response")))?,
                        401 | 403 => return Ok(SgdbOutcome::BadKey),
                        s if is_definitive(s) => None,
                        s => return Err(Transient(format!("SteamGridDB {kind}: HTTP {s}"))),
                    };
                    match asset {
                        Some(u) => self.download(&u, &dir, stem, Host::Cdn, None)?,
                        None => None,
                    }
                }
            };
            match stem {
                "cover" => res.art.cover = res.art.cover.take().or(path),
                "hero" => res.art.hero = res.art.hero.take().or(path),
                _ => res.art.logo = res.art.logo.take().or(path),
            }
        }
        want.cover &= res.art.cover.is_none();
        want.hero &= res.art.hero.is_none();
        want.logo &= res.art.logo.is_none();
        Ok(SgdbOutcome::Done)
    }

    pub(super) fn get(&mut self, url: &str, host: Host, bearer: Option<&str>, limit: u64) -> R<HttpResponse> {
        self.throttle.wait(host);
        self.http.get(url, bearer, limit).map_err(Transient)
    }

    /// Download an image to `<dir>/<stem>.<ext>` (atomic). Ok(None) when the server definitively
    /// has no such file (4xx) or returned something that isn't an image.
    pub(super) fn download(
        &mut self,
        url: &str,
        dir: &Path,
        stem: &str,
        host: Host,
        bearer: Option<&str>,
    ) -> R<Option<PathBuf>> {
        if let Some(p) = existing(dir, stem) {
            return Ok(Some(p));
        }
        let r = self.get(url, host, bearer, MAX_IMAGE_BYTES)?;
        match r.status {
            200 => {}
            s if is_definitive(s) => return Ok(None),
            s => return Err(Transient(format!("{url}: HTTP {s}"))),
        }
        let Some(ext) = parse::image_ext(&r.body) else {
            log::debug!("metadata: {url} is not an image");
            return Ok(None);
        };
        let dest = dir.join(format!("{stem}.{ext}"));
        match write_atomic(&dest, &r.body) {
            Ok(()) => Ok(Some(dest)),
            Err(e) => {
                // A local disk problem: not the server's fault, but don't record "no art" either.
                Err(Transient(format!("writing {}: {e}", dest.display())))
            }
        }
    }
}

/// The release year of an IGDB game.
pub(super) fn igdb_year(g: &crate::igdb::IgdbGame) -> Option<i32> {
    g.first_release.map(|t| crate::igdb::ymd(t).0)
}

/// 4xx (except 408/429) is a definitive "no"; 5xx / 408 / 429 / anything else is transient.
pub(super) fn is_definitive(status: u16) -> bool {
    (400..500).contains(&status) && status != 408 && status != 429
}

/// A previously downloaded `<dir>/<stem>.{jpg,png,webp,gif}`.
pub(super) fn existing(dir: &Path, stem: &str) -> Option<PathBuf> {
    ["jpg", "png", "webp", "gif"]
        .iter()
        .map(|e| dir.join(format!("{stem}.{e}")))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0))
}
