use super::parse::*;
use super::*;
use crate::config::SourceList;
use std::collections::HashMap;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/metadata/", $name)).as_slice()
    };
}

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

/// Canned responses by URL; unknown URLs → 404. `Err` entries simulate network failure.
#[derive(Default)]
struct FakeHttp {
    routes: HashMap<String, Result<(u16, Vec<u8>), String>>,
    calls: Vec<(String, Option<String>)>,
}

impl FakeHttp {
    fn ok(mut self, url: &str, body: &[u8]) -> Self {
        self.routes.insert(url.to_string(), Ok((200, body.to_vec())));
        self
    }
    fn status(mut self, url: &str, s: u16) -> Self {
        self.routes.insert(url.to_string(), Ok((s, vec![])));
        self
    }
    /// A 302 to `to` (kept as the route's body).
    fn redirect(mut self, url: &str, to: &str) -> Self {
        self.routes.insert(url.to_string(), Ok((302, to.as_bytes().to_vec())));
        self
    }
    fn net_err(mut self, url: &str) -> Self {
        self.routes.insert(url.to_string(), Err("connection refused".into()));
        self
    }
}

impl Http for FakeHttp {
    /// Like `UreqHttp`, a body larger than `limit` is `TOO_BIG`.
    fn get(&mut self, url: &str, bearer: Option<&str>, limit: u64) -> Result<HttpResponse, String> {
        self.calls.push((url.to_string(), bearer.map(str::to_string)));
        match self.routes.get(url) {
            Some(Ok((200, body))) if body.len() as u64 > limit => Err(worker::TOO_BIG.to_string()),
            Some(Ok((status, body))) => Ok(HttpResponse { status: *status, body: body.clone() }),
            Some(Err(e)) => Err(e.clone()),
            None => Ok(HttpResponse { status: 404, body: vec![] }),
        }
    }

    fn get_once(&mut self, url: &str, limit: u64) -> Result<(HttpResponse, Option<String>), String> {
        let r = self.get(url, None, limit)?;
        Ok(match r.status {
            300..400 => (HttpResponse { status: r.status, body: vec![] }, String::from_utf8(r.body).ok()),
            _ => (r, None),
        })
    }

    /// Routed as "POST <url>\n<body>" (the Authorization header goes in `calls`' second field).
    fn post(&mut self, url: &str, headers: &[(&str, String)], body: &str, limit: u64) -> Result<HttpResponse, String> {
        let auth = headers.iter().find(|(k, _)| *k == "Authorization").map(|(_, v)| v.clone());
        let key = format!("POST {url}\n{body}");
        let r = self.get(&key, None, limit);
        if let Some(last) = self.calls.last_mut() {
            last.1 = auth;
        }
        r
    }
}

fn igdb_cfg(id: &str, secret: &str) -> MetadataConfig {
    MetadataConfig {
        steam_store: false,
        igdb_client_id: Some(id.into()),
        igdb_client_secret: Some(secret.into()),
        ..Default::default()
    }
}

fn token_route(id: &str, secret: &str) -> String {
    format!("POST {}\n", crate::igdb::token_url(id, secret))
}

#[test]
fn igdb_fills_metadata_of_a_non_steam_game() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid", "md-secret-1");
    crate::igdb::forget_token(id, secret);
    let search = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("Celeste"));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&search, fixture!("igdb_games_celeste.json")),
        tmp.path(),
    );
    let job = Job {
        id: 3,
        name: "Celeste™".into(),
        steam_appid: None,
        want: Wanted { meta: true, extra: true, ..Default::default() },
        protondb_max_age: protondb::MANUAL_SECS,
        known_protondb: None,
        only: None,
        known: None,
        igdb_platform: None,
        wiki: Default::default(),
        lookup: None,
        pc_game: true,
        source_pref: None,
        source: (Source::Manual, String::new()),
    };
    let cfg = igdb_cfg(id, secret);
    assert!(eligible(&job, &cfg));
    let r = w.process(&job, &cfg).unwrap();
    let m = &r.meta;
    assert!(m.description.as_deref().unwrap().starts_with("Help Madeline"));
    assert_eq!(m.developer.as_deref(), Some("Maddy Makes Games"));
    assert_eq!(m.genres, vec!["Platform", "Adventure", "Indie"]);
    assert_eq!(m.release_date.as_deref(), Some("2018-01-25"));
    assert_eq!((m.critic_score, m.community_score), (Some(92), Some(87)));
    assert_eq!(m.series.as_deref(), Some("Celeste"));
    assert_eq!(m.features, vec!["Single player", "Side view"]);
    assert_eq!(w.http.calls.last().unwrap().1.as_deref(), Some("Bearer jostpf5q0uzmxmkba9iyug38kjtgh"));
    // Not exactly the name: nothing (a confident match only).
    let other = Job { name: "Celeste Classic".into(), ..job.clone() };
    let search2 = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("Celeste Classic"));
    w.http = std::mem::take(&mut w.http).ok(&search2, fixture!("igdb_games_celeste.json"));
    let r = w.process(&other, &cfg).unwrap();
    assert_eq!(r.meta, Metadata::default());
    // Without IGDB set up the job isn't the fetcher's.
    assert!(!eligible(&job, &MetadataConfig { steam_store: false, ..Default::default() }));
    let mut off = cfg.clone();
    off.igdb_metadata = false;
    assert!(!eligible(&job, &off));
    crate::igdb::forget_token(id, secret);
}

#[test]
fn igdb_fills_gaps_steam_left_by_appid() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid2", "md-secret-2");
    crate::igdb::forget_token(id, secret);
    let ext = format!("POST {}\n{}", crate::igdb::external_games_url(), crate::igdb::steam_body(1245620));
    let by_id = format!(
        "POST {}
{}",
        crate::igdb::games_url(),
        crate::igdb::by_ids_body(&[26226])
    );
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&ext, fixture!("igdb_external_steam.json"))
            .ok(&by_id, fixture!("igdb_games_celeste.json"))
            .ok(&format!("{STEAM_STORE}?appids=1245620&l=english"), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let job = Job { want: Wanted { meta: true, extra: true, ..Default::default() }, ..steam_job(1245620) };
    let mut cfg = igdb_cfg(id, secret);
    cfg.steam_store = true;
    let r = w.process(&job, &cfg).unwrap();
    // The Steam store's answer wins; IGDB (found by the appid) only adds what it lacked.
    assert!(!r.meta.description.as_deref().unwrap().starts_with("Help Madeline"));
    assert_ne!(r.meta.developer.as_deref(), Some("Maddy Makes Games"));
    assert_eq!(r.meta.series.as_deref(), Some("Celeste"));
    assert_eq!(r.meta.critic_score, Some(92));
    // IGDB's themes come first: Steam's community tags aren't even asked for then.
    assert_eq!(r.meta.themes, ["Action"]);
    assert!(w.http.calls.iter().all(|(u, _)| !u.starts_with(STEAM_HOVER)), "{:?}", w.http.calls);
    crate::igdb::forget_token(id, secret);
}

#[test]
fn igdb_backfill_asks_only_igdb_and_only_fills_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid5", "md-secret-5");
    crate::igdb::forget_token(id, secret);
    let mut g = steam_game_for_fetcher();
    g.source_id = "1245620".into();
    g.launch = Some(LaunchSpec::Steam { appid: 1245620 });
    g.meta = Metadata {
        description: Some("From the Steam store".into()),
        developer: Some("Extremely OK Games".into()),
        genres: vec!["Indie".into()],
        release_year: Some(2018),
        ..Default::default()
    };
    // Everything the store gave and nothing IGDB-only missing: nothing to do.
    let mut full = g.clone();
    full.meta.series = Some("x".into());
    assert!(Job::igdb_backfill(&full).is_none());
    let job = Job::igdb_backfill(&g).unwrap();
    assert!(!job.want.meta && job.want.extra && !job.want.protondb && !job.want.any_art());
    let ext = format!("POST {}\n{}", crate::igdb::external_games_url(), crate::igdb::steam_body(1245620));
    let by_id = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::by_ids_body(&[26226]));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&ext, fixture!("igdb_external_steam.json"))
            .ok(&by_id, fixture!("igdb_games_celeste.json")),
        tmp.path(),
    );
    let mut cfg = igdb_cfg(id, secret);
    cfg.steam_store = true;
    assert!(eligible(&job, &cfg));
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!(r.only, Some(OnlySource::Igdb));
    // The Steam store isn't asked again; what the game has is left out of the answer.
    assert!(w.http.calls.iter().all(|(u, _)| !u.contains("steampowered")), "{:?}", w.http.calls);
    assert_eq!((r.meta.description.as_ref(), r.meta.developer.as_ref()), (None, None));
    assert!(r.meta.genres.is_empty() && r.meta.release_year.is_none());
    assert_eq!(r.meta.series.as_deref(), Some("Celeste"));
    assert_eq!(r.meta.critic_score, Some(92));
    assert_eq!(r.meta.release_date.as_deref(), Some("2018-01-25"));
    assert_eq!(r.meta.publisher.as_deref(), Some("Maddy Makes Games"));
    // Without IGDB set up it isn't the fetcher's.
    assert!(!eligible(&job, &MetadataConfig::default()));
    crate::igdb::forget_token(id, secret);
}

fn ttb_route(game: u64) -> String {
    format!("POST {}\n{}", crate::igdb::time_to_beat_url(), crate::igdb::time_to_beat_body(game))
}

/// A game IGDB matches gets its time to beat with the rest; trouble asking for the time to beat
/// costs only that.
#[test]
fn igdb_brings_the_time_to_beat_along() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid-ttb", "md-secret-ttb");
    crate::igdb::forget_token(id, secret);
    let search = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("Celeste"));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&search, fixture!("igdb_games_celeste.json"))
            .ok(&ttb_route(26226), fixture!("igdb_time_to_beat_celeste.json")),
        tmp.path(),
    );
    let mut g = Game::blank("Celeste");
    g.id = 3;
    let mut job = Job::from_game(&g);
    job.want = Wanted { meta: true, extra: true, ..Default::default() };
    let cfg = igdb_cfg(id, secret);
    let r = w.process(&job, &cfg).unwrap();
    let t = r.meta.time_to_beat.clone().unwrap();
    assert_eq!((t.main, t.extra, t.complete), (Some(8 * 3600), Some(12 * 3600), Some(38 * 3600)));
    assert_eq!(t.source.as_deref(), Some("IGDB"));
    assert_eq!(r.meta.series.as_deref(), Some("Celeste"));
    // The time-to-beat request fails: the rest of IGDB's answer still comes.
    w.http = std::mem::take(&mut w.http).net_err(&ttb_route(26226));
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!((r.meta.time_to_beat, r.meta.series.as_deref()), (None, Some("Celeste")));
    // IGDB has no time for it: none, and nothing else changes.
    w.http = std::mem::take(&mut w.http).ok(&ttb_route(26226), b"[]");
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!((r.meta.time_to_beat, r.meta.critic_score), (None, Some(92)));
    crate::igdb::forget_token(id, secret);
}

/// A game looked up before without a time to beat gets one quiet IGDB lookup of only that.
#[test]
fn time_to_beat_lookup_asks_igdb_for_only_the_time() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid-ttb2", "md-secret-ttb2");
    crate::igdb::forget_token(id, secret);
    let mut g = steam_game_for_fetcher();
    g.source_id = "1245620".into();
    g.launch = Some(LaunchSpec::Steam { appid: 1245620 });
    g.meta = Metadata { description: Some("From the Steam store".into()), ..Default::default() };
    let job = Job::time_to_beat(&g).unwrap();
    assert_eq!(job.only, Some(OnlySource::IgdbTimeToBeat));
    assert!(!job.want.meta && !job.want.extra && !job.want.protondb && !job.want.any_art());
    let mut has = g.clone();
    has.meta.time_to_beat = Some(TimeToBeat { main: Some(60), ..Default::default() });
    assert!(Job::time_to_beat(&has).is_none(), "an add-on's time to beat is kept");
    let ext = format!("POST {}\n{}", crate::igdb::external_games_url(), crate::igdb::steam_body(1245620));
    let by_id = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::by_ids_body(&[26226]));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&ext, fixture!("igdb_external_steam.json"))
            .ok(&by_id, fixture!("igdb_games_celeste.json"))
            .ok(&ttb_route(26226), fixture!("igdb_time_to_beat_celeste.json")),
        tmp.path(),
    );
    let mut cfg = igdb_cfg(id, secret);
    cfg.steam_store = true;
    assert!(eligible(&job, &cfg));
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!(r.only, Some(OnlySource::IgdbTimeToBeat));
    assert_eq!(r.meta, Metadata { time_to_beat: r.meta.time_to_beat.clone(), ..Default::default() }, "only the time");
    assert_eq!(r.meta.time_to_beat.as_ref().and_then(|t| t.main), Some(8 * 3600));
    assert!(w.http.calls.iter().all(|(u, _)| !u.contains("steampowered")), "{:?}", w.http.calls);
    // Trouble, or no answer at all from the time-to-beat request: the job fails, so the game
    // is asked again another time (only IGDB's empty answer means it has none).
    w.http = std::mem::take(&mut w.http).net_err(&ttb_route(26226));
    assert!(w.process(&job, &cfg).is_err());
    w.http = std::mem::take(&mut w.http).status(&ttb_route(26226), 400);
    assert!(w.process(&job, &cfg).is_err());
    w.http = std::mem::take(&mut w.http).ok(&ttb_route(26226), b"[]");
    assert_eq!(w.process(&job, &cfg).unwrap().meta.time_to_beat, None);
    // Without IGDB set up (or switched off) it isn't the fetcher's.
    assert!(!eligible(&job, &MetadataConfig::default()));
    let mut off = cfg.clone();
    off.igdb_metadata = false;
    assert!(!eligible(&job, &off));
    crate::igdb::forget_token(id, secret);
}

/// The time to beat is of the game the metadata came from: by its stored IGDB page (the game
/// the user picked in Download metadata… included), never another game of the same name; a
/// game the user looked up without an IGDB page isn't guessed by name.
#[test]
fn time_to_beat_lookup_takes_the_game_the_metadata_came_from() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid-ttb3", "md-secret-ttb3");
    crate::igdb::forget_token(id, secret);
    let mut g = Game::blank("Doom");
    g.id = 5;
    g.meta.looked_up = true;
    g.meta.igdb_url = Some("https://www.igdb.com/games/doom--1".into());
    let slug = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::by_slug_body("doom--1"));
    let by_name = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("Doom"));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&slug, br#"[{"id":673}]"#)
            .ok(&by_name, fixture!("igdb_games_celeste.json"))
            .ok(&ttb_route(673), br#"[{"game_id":673,"hastily":25200}]"#),
        tmp.path(),
    );
    let cfg = igdb_cfg(id, secret);
    let job = Job::time_to_beat(&g).unwrap();
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!(r.meta.time_to_beat.and_then(|t| t.main), Some(25200));
    assert!(w.http.calls.iter().all(|(u, _)| *u != by_name), "never by name: {:?}", w.http.calls);
    // Picked by the user from another source (no IGDB page): nothing is guessed, nothing asked.
    g.meta.igdb_url = None;
    w.http.calls.clear();
    let r = w.process(&Job::time_to_beat(&g).unwrap(), &cfg).unwrap();
    assert_eq!(r.meta.time_to_beat, None);
    assert!(w.http.calls.iter().all(|(u, _)| !u.contains("api.igdb.com")), "{:?}", w.http.calls);
    crate::igdb::forget_token(id, secret);
}

#[test]
fn igdb_trouble_never_leaks_secrets_or_retries_bad_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid3", "md-secret-3");
    crate::igdb::forget_token(id, secret);
    let job = Job {
        id: 4,
        name: "Celeste".into(),
        steam_appid: None,
        want: Wanted { meta: true, ..Default::default() },
        protondb_max_age: protondb::MANUAL_SECS,
        known_protondb: None,
        only: None,
        known: None,
        igdb_platform: None,
        wiki: Default::default(),
        lookup: None,
        pc_game: true,
        source_pref: None,
        source: (Source::Manual, String::new()),
    };
    let cfg = igdb_cfg(id, secret);
    let mut w = worker(
        FakeHttp {
            routes: [(token_route(id, secret), Err(format!("timeout: {}", crate::igdb::token_url(id, secret))))].into(),
            calls: vec![],
        },
        tmp.path(),
    );
    match w.process(&job, &cfg) {
        Err(Transient(e)) => assert!(!e.contains(secret) && e.contains("***"), "{e}"),
        Ok(_) => panic!("a network error is retried later"),
    }
    // Rejected credentials: one token request, then never again this session.
    let mut w = worker(FakeHttp::default().status(&token_route(id, secret), 400), tmp.path());
    assert_eq!(w.process(&job, &cfg).unwrap().meta, Metadata::default());
    assert_eq!(w.process(&job, &cfg).unwrap().meta, Metadata::default());
    assert_eq!(w.http.calls.len(), 1);
}

fn worker(http: FakeHttp, dir: &Path) -> Worker<FakeHttp> {
    Worker {
        http,
        art_dir: dir.to_path_buf(),
        throttle: Throttle::none(),
        sgdb_disabled: false,
        proton: Default::default(),
        protondb_paused_until: None,
    }
}

fn steam_job(appid: u32) -> Job {
    Job {
        id: 7,
        name: "ELDEN RING".into(),
        steam_appid: Some(appid),
        want: Wanted { cover: true, hero: true, logo: true, banner: true, meta: true, protondb: false, extra: false },
        protondb_max_age: protondb::MANUAL_SECS,
        known_protondb: None,
        only: None,
        known: None,
        igdb_platform: None,
        wiki: Default::default(),
        lookup: None,
        pc_game: true,
        source_pref: None,
        source: (Source::Manual, String::new()),
    }
}

fn cfg(steam: bool, key: Option<&str>) -> MetadataConfig {
    MetadataConfig {
        steam_store: steam,
        steamgriddb_key: key.map(str::to_string),
        // Wikipedia has its own tests (below); here it would make every game eligible.
        wikipedia: false,
        ..Default::default()
    }
}

fn cdn(appid: u32, f: &str) -> String {
    format!("{STEAM_CDN}/{appid}/{f}")
}

#[test]
fn appdetails_full() {
    let AppDetails::Found(m) = parse_appdetails(fixture!("appdetails_1245620.json"), 1245620) else { panic!() };
    assert!(m.description.as_deref().unwrap().starts_with("THE NEW FANTASY ACTION RPG."));
    assert_eq!(m.developer.as_deref(), Some("FromSoftware, Inc."));
    assert_eq!(m.publisher.as_deref(), Some("FromSoftware, Inc., Bandai Namco Entertainment"));
    assert_eq!(m.genres, vec!["Action", "RPG"]);
    assert_eq!(m.release_year, Some(2022));
}

/// Steam's categories become the game's features in IGDB's words (one vocabulary in the
/// Features facet), and the hover page's community tags its themes, most voted first.
#[test]
fn steam_categories_become_features_and_community_tags_become_themes() {
    let body = |cats: &[u64]| {
        let cats: Vec<String> = cats.iter().map(|c| format!(r#"{{"id":{c},"description":"c{c}"}}"#)).collect();
        format!(
            r#"{{"10":{{"success":true,"data":{{"short_description":"A game.","categories":[{}]}}}}}}"#,
            cats.join(",")
        )
    };
    let features = |cats: &[u64]| match parse_appdetails(body(cats).as_bytes(), 10) {
        AppDetails::Found(m) => (m.features.clone(), m.players.clone()),
        other => panic!("{other:?}"),
    };
    assert_eq!(features(&[2, 22, 23]).0, ["Single player"], "achievements and cloud saves say nothing");
    assert_eq!(
        features(&[2, 1, 38, 39, 28]),
        (
            vec!["Single player".into(), "Multiplayer".into(), "Co-operative".into(), "Split screen".into()],
            Some("1+".into())
        )
    );
    assert_eq!(
        features(&[20]),
        (vec!["Multiplayer".into(), "Massively Multiplayer Online (MMO)".into()], Some("2+".into()))
    );
    assert_eq!(features(&[27]).0, ["Multiplayer"], "cross-platform multiplayer is multiplayer");
    assert!(features(&[]).0.is_empty());
    let tags = parse_hover_tags(fixture!("apphover_1245620.html"));
    assert_eq!(tags.len(), STEAM_TAGS_MAX, "the top {STEAM_TAGS_MAX} of Steam's 20");
    assert_eq!(&tags[..3], ["Souls-like", "Open World", "Dark Fantasy"]);
    assert!(parse_hover_tags(b"<html>no tags</html>").is_empty());
    assert_eq!(
        parse_hover_tags(b"<div class=\"app_tag\">A &amp; B</div><div class=\"app_tag\">A &amp; B</div>"),
        ["A & B"]
    );
}

#[test]
fn appdetails_about_fallback_and_html() {
    let AppDetails::Found(m) = parse_appdetails(fixture!("appdetails_about_only.json"), 440) else { panic!() };
    let d = m.description.unwrap();
    assert_eq!(
        d,
        "Welcome to Example & friends — it's \"great\" fun.\n\n• Feature one\n\n• Feature two\n\nLast © line &unknown; ok"
    );
    assert!(!d.contains("alert"));
    assert_eq!(m.developer, None);
    assert!(m.genres.is_empty());
    assert_eq!(m.release_year, None);
}

#[test]
fn appdetails_failures() {
    assert_eq!(parse_appdetails(fixture!("appdetails_fail.json"), 999999), AppDetails::NotFound);
    assert_eq!(parse_appdetails(b"null", 1), AppDetails::Invalid);
    assert_eq!(parse_appdetails(b"<html>", 1), AppDetails::Invalid);
    assert_eq!(parse_appdetails(fixture!("appdetails_1245620.json"), 1), AppDetails::Invalid);
}

/// Text full of bare `&` signs (no `;` anywhere) decodes in linear time: each `&` looks for its
/// `;` only as far as the longest entity name. Searching the whole rest took about 15 s for 1 MB.
#[test]
fn bare_ampersands_decode_quickly() {
    let text = "&amp".repeat(250_000);
    let start = std::time::Instant::now();
    assert_eq!(decode_entities(&text), text);
    assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
    assert_eq!(decode_entities("&amp;&verylongname;x"), "&&verylongname;x");
}

#[test]
fn html_and_text_helpers() {
    assert_eq!(strip_html("a<br>b<br/>c"), "a\nb\nc");
    assert_eq!(strip_html("1 &lt; 2 &amp;&amp; 3 &gt; 2"), "1 < 2 && 3 > 2");
    assert_eq!(strip_html("x &#8212; y &#x2014; z"), "x — y — z");
    assert_eq!(strip_html("  lots   of\t\tspace  "), "lots of space");
    assert_eq!(strip_html("a < b"), "a < b");
    assert_eq!(strip_html("<STYLE>p{}</style>ok"), "ok");
    assert_eq!(decode_entities("AT&T"), "AT&T");
    assert_eq!(decode_entities("&#0;"), "&#0;");
    let long = "word ".repeat(400);
    let t = truncate_words(&long, ABOUT_MAX_CHARS);
    assert!(t.chars().count() <= ABOUT_MAX_CHARS + 1);
    assert!(t.ends_with("word…"));
    assert_eq!(truncate_words("short", 10), "short");
    assert_eq!(parse_year("Feb 24, 2022"), Some(2022));
    assert_eq!(parse_year("Q3 1998"), Some(1998));
    assert_eq!(parse_year("12345 0042"), None);
    assert_eq!(encode_path_segment("Half-Life 2: Ep/1 ü"), "Half-Life%202%3A%20Ep%2F1%20%C3%BC");
    assert_eq!(search_name("DOOM™ (2016)"), "DOOM");
    assert_eq!(search_name("RuneScape ®"), "RuneScape");
    assert_eq!(image_ext(JPEG), Some("jpg"));
    assert_eq!(image_ext(PNG), Some("png"));
    assert_eq!(image_ext(b"<html>"), None);
}

#[test]
fn sgdb_parsers() {
    assert_eq!(parse_sgdb_search(fixture!("sgdb_search.json")), Some(Some(5247)));
    assert_eq!(parse_sgdb_search(fixture!("sgdb_search_empty.json")), Some(None));
    assert_eq!(parse_sgdb_search(fixture!("sgdb_unauthorized.json")), None);
    assert_eq!(
        parse_sgdb_assets(fixture!("sgdb_grids.json")),
        Some(Some("https://cdn2.steamgriddb.com/grid/abc123.png".into()))
    );
    assert_eq!(parse_sgdb_assets(fixture!("sgdb_logos_empty.json")), Some(None));
    assert_eq!(parse_sgdb_assets(b"garbage"), None);
}

#[test]
fn steam_job_fills_missing_with_fallbacks() {
    let tmp = tempfile::tempdir().unwrap();
    let id = 1245620;
    let http = FakeHttp::default()
        .status(&cdn(id, "library_600x900_2x.jpg"), 404)
        .ok(&cdn(id, "library_600x900.jpg"), JPEG)
        .ok(&cdn(id, "library_hero.jpg"), JPEG)
        // logo.png -> 404 by default
        .ok(&cdn(id, "header.jpg"), b"<html>not an image</html>")
        .ok(&format!("{STEAM_STORE}?appids={id}&l=english"), fixture!("appdetails_1245620.json"))
        .ok(&format!("{STEAM_HOVER}/{id}?l=english"), fixture!("apphover_1245620.html"));
    let mut w = worker(http, tmp.path());
    let r = w.process(&steam_job(id), &cfg(true, None)).unwrap();
    assert_eq!(r.meta.themes[0], "Souls-like", "the community's tags are the themes");
    let dir = tmp.path().join("steam/1245620");
    assert_eq!(r.art.cover, Some(dir.join("library_600x900.jpg")));
    assert_eq!(r.art.hero, Some(dir.join("library_hero.jpg")));
    assert_eq!(r.art.logo, None);
    assert_eq!(r.art.banner, None, "html body must not be saved as art");
    assert!(dir.join("library_600x900.jpg").exists());
    assert_eq!(std::fs::read(dir.join("library_hero.jpg")).unwrap(), JPEG);
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    assert!(w.http.calls.iter().all(|(_, b)| b.is_none()), "no auth header to Steam");
    // Leftover temp files?
    assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("part")));

    // Second run reuses the files on disk: only the missing ones are asked for again.
    let mut w2 = worker(FakeHttp::default(), tmp.path());
    let job = Job { want: Wanted { cover: true, hero: true, ..Default::default() }, ..steam_job(id) };
    let r2 = w2.process(&job, &cfg(true, None)).unwrap();
    assert_eq!(r2.art.cover, r.art.cover);
    assert!(w2.http.calls.is_empty(), "{:?}", w2.http.calls);
}

#[test]
fn steam_only_requests_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = worker(FakeHttp::default().ok(&cdn(10, "logo.png"), PNG), tmp.path());
    let job = Job { want: Wanted { logo: true, ..Default::default() }, ..steam_job(10) };
    let r = w.process(&job, &cfg(true, None)).unwrap();
    assert_eq!(r.art.logo, Some(tmp.path().join("steam/10/logo.png")));
    assert_eq!(w.http.calls.len(), 1);
}

fn storesearch_route(name: &str) -> String {
    crate::art::sources::storesearch_url(&search_name(name))
}

/// A `storesearch` answer with these (appid, title) apps.
fn store_hits(items: &[(u32, &str)]) -> Vec<u8> {
    let items: Vec<String> =
        items.iter().map(|(id, n)| format!(r#"{{"id":{id},"type":"app","name":"{n}"}}"#)).collect();
    format!(r#"{{"total":{},"items":[{}]}}"#, items.len(), items.join(",")).into_bytes()
}

fn appdetails_route(appid: u32) -> String {
    format!("{STEAM_STORE}?appids={appid}&l=english")
}

/// A game Steam doesn't know by id is looked up there by its exact title only when the user
/// switched that on (or asked for this lookup); the match fills metadata, never art or ProtonDB.
#[test]
fn non_steam_games_are_matched_by_exact_title_only_when_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let g = Game { id: 3, source: Source::Gog, source_id: "1".into(), ..Game::blank("ELDEN RING") };
    let job = Job::from_game(&g);
    assert!(job.pc_game && job.steam_appid.is_none());
    // Off by default: nothing to do for this game, and the worker sends nothing.
    assert!(!cfg(true, None).match_by_title);
    assert!(!eligible(&job, &cfg(true, None)));
    let mut on = cfg(true, None);
    on.match_by_title = true;
    assert!(eligible(&job, &on));
    let http = FakeHttp::default()
        .ok(
            &storesearch_route("ELDEN RING"),
            &store_hits(&[(1245620, "ELDEN RING"), (2622380, "ELDEN RING NIGHTREIGN")]),
        )
        .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json"))
        .ok(&cdn(1245620, "library_600x900_2x.jpg"), JPEG);
    let mut w = worker(http, tmp.path());
    let r = w.process(&job, &cfg(true, None)).unwrap();
    assert!(w.http.calls.is_empty(), "{:?}", w.http.calls);
    assert_eq!(r.meta, Metadata::default());
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    assert_eq!(r.meta.release_year, Some(2022));
    assert!(r.art.cover.is_none() && r.meta.protondb.is_none(), "a title match fills metadata only");
    assert_eq!(w.http.calls.len(), 3, "search, the store page, its tags: {:?}", w.http.calls);
    // Steam off in the source list: no search either.
    let mut no_steam = on.clone();
    MetaList.set_enabled(&mut no_steam, MetaSource::Steam, false);
    assert!(!eligible(&job, &no_steam));
    w.http.calls.clear();
    w.process(&job, &no_steam).unwrap();
    assert!(w.http.calls.is_empty());
    // Two games of exactly that title: no answer, and no store page is read.
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING"), (7, "Elden Ring")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.meta, Metadata::default());
    assert_eq!(w.http.calls.len(), 1);
    // An emulated game is never searched (console titles aren't in the PC stores).
    let emu = Game { source: Source::Emulator, ..Game::blank("ELDEN RING") };
    let j = Job::from_game(&emu);
    assert!(!j.pc_game && !eligible(&j, &on));
    // Download metadata… searches by title even with the switch off: the user asked.
    let lookup = Job::for_lookup(&g, lookup_req(None));
    assert!(eligible(&lookup, &cfg(true, None)));
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let r = w.process(&lookup, &cfg(true, None)).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    assert_eq!(r.lookup, Some(9));
}

/// A store picked for one game in Edit Game Details is asked for that game by exact title even
/// with the title switch off (the user asked for this game), and no other store is.
#[test]
fn a_store_picked_for_the_game_is_asked_even_with_the_switch_off() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = Game { id: 6, source: Source::Gog, source_id: "4".into(), ..Game::blank("ELDEN RING") };
    g.edits.metadata_source = Some(MetaSource::Steam);
    let job = Job::from_game(&g);
    assert_eq!(job.source_pref, Some(MetaSource::Steam));
    let off = cfg(true, None);
    assert!(!off.match_by_title && eligible(&job, &off));
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let r = w.process(&job, &off).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    // The picked store switched off in Settings: nothing to ask (its row says so).
    let mut no_steam = off.clone();
    MetaList.set_enabled(&mut no_steam, MetaSource::Steam, false);
    assert!(!eligible(&job, &no_steam));
    // The choice is saved with the game's own edits and read back by its key.
    let json = serde_json::to_string(&g.edits).unwrap();
    assert!(json.contains(r#""metadata_source":"steam""#), "{json}");
    let back: UserEdits = serde_json::from_str(&json).unwrap();
    assert_eq!(back.metadata_source, Some(MetaSource::Steam));
    assert!(!serde_json::to_string(&UserEdits::default()).unwrap().contains("metadata_source"));
}

/// Rate limiting or server trouble on the title search, the matched page or the tags page
/// fails the job (retried later, and the worker pauses), even when Wikipedia could still have
/// answered: a swallowed 429 would record the game as looked up without its match.
#[test]
fn steam_trouble_on_a_title_search_fails_the_job_even_with_wikipedia_on() {
    let tmp = tempfile::tempdir().unwrap();
    let g = Game { id: 8, source: Source::Gog, source_id: "5".into(), ..Game::blank("ELDEN RING") };
    let job = Job::from_game(&g);
    let mut on = cfg(true, None);
    on.match_by_title = true;
    on.wikipedia = true;
    assert!(wikipedia_wanted(&job, &on));
    let search = storesearch_route("ELDEN RING");
    let page = appdetails_route(1245620);
    let tags = format!("{STEAM_HOVER}/1245620?l=english");
    let mut w = worker(FakeHttp::default().status(&search, 429), tmp.path());
    assert!(w.process(&job, &on).is_err(), "429 on the search");
    assert_eq!(w.http.calls.len(), 1, "Wikipedia isn't asked once the job is failing");
    let mut w =
        worker(FakeHttp::default().ok(&search, &store_hits(&[(1245620, "ELDEN RING")])).status(&page, 503), tmp.path());
    assert!(w.process(&job, &on).is_err(), "503 on the page");
    let http = || {
        FakeHttp::default()
            .ok(&search, &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&page, fixture!("appdetails_1245620.json"))
    };
    let mut w = worker(http().status(&tags, 429), tmp.path());
    assert!(w.process(&job, &on).is_err(), "429 on the tags page");
    let mut w = worker(http().net_err(&tags), tmp.path());
    assert!(w.process(&job, &on).is_err(), "network trouble on the tags page");
    // No tags page for the app (4xx): the rest of the answer stands.
    let mut w = worker(http().status(&tags, 404), tmp.path());
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    assert!(r.meta.themes.is_empty());
}

/// Title matching switched on after a library was looked up (or Steam picked for a game): a game
/// that lacks details gets one Steam-by-title lookup that fills only what it lacks; games Steam
/// knows by id, games lacking nothing, and games the switch doesn't reach are left alone.
#[test]
fn title_backfill_asks_only_steam_and_only_fills_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let mut g = Game { id: 11, source: Source::Gog, source_id: "6".into(), ..Game::blank("ELDEN RING") };
    g.meta.developer = Some("Known dev".into());
    g.meta.genres = vec!["Known".into()];
    let job = Job::title_backfill(&g).unwrap();
    assert_eq!(job.only, Some(OnlySource::SteamTitle));
    assert!(job.want.meta && !job.want.cover);
    let mut on = cfg(true, None);
    on.match_by_title = true;
    on.wikipedia = true;
    assert!(eligible(&job, &on));
    assert!(!eligible(&job, &cfg(true, None)), "the switch is off and no store was picked");
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json"))
            .ok(&format!("{STEAM_HOVER}/1245620?l=english"), fixture!("apphover_1245620.html")),
        tmp.path(),
    );
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.only, Some(OnlySource::SteamTitle));
    assert!(r.meta.description.is_some() && r.meta.release_year == Some(2022));
    assert_eq!(r.meta.themes[0], "Souls-like");
    assert!(r.meta.developer.is_none() && r.meta.genres.is_empty(), "what the game had stays");
    assert!(w.http.calls.iter().all(|(u, _)| !u.contains("wikipedia")), "one source only");
    // A described game (Wikipedia's text) that lacks a developer is still asked, only for that;
    // a game that lacks nothing, a Steam game, or a game the switch doesn't reach is not.
    g.meta.description = Some("Has one".into());
    g.meta.developer = None;
    let job = Job::title_backfill(&g).unwrap();
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json"))
            .ok(&format!("{STEAM_HOVER}/1245620?l=english"), fixture!("apphover_1245620.html")),
        tmp.path(),
    );
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
    assert!(r.meta.description.is_none() && r.meta.genres.is_empty(), "what the game had stays");
    g.meta.developer = Some("Known dev".into());
    g.meta.release_year = Some(2022);
    assert!(Job::title_backfill(&g).is_none(), "lacks nothing the page fills");
    assert!(Job::title_backfill(&steam_game_for_fetcher()).is_none());
    // A game that has themes already isn't asked for the tags it would drop anyway.
    g.meta.release_year = None;
    g.meta.themes = vec!["Had".into()];
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("ELDEN RING"), &store_hits(&[(1245620, "ELDEN RING")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let r = w.process(&Job::title_backfill(&g).unwrap(), &on).unwrap();
    assert!(r.meta.themes.is_empty() && r.meta.release_year == Some(2022));
    assert!(w.http.calls.iter().all(|(u, _)| !u.starts_with(STEAM_HOVER)), "{:?}", w.http.calls);
    let emu = Game { source: Source::Emulator, ..Game::blank("ELDEN RING") };
    assert!(!eligible(&Job::title_backfill(&emu).unwrap(), &on));
    // Steam picked for the game: asked even with the switch off.
    let mut picked = Game { id: 12, source: Source::Gog, source_id: "7".into(), ..Game::blank("ELDEN RING") };
    picked.edits.metadata_source = Some(MetaSource::Steam);
    assert!(eligible(&Job::title_backfill(&picked).unwrap(), &cfg(true, None)));
}

/// A name the search can't find as typed ("Nioh 2 – The Complete Edition") is tried by its
/// plain words, as the artwork engine does.
#[test]
fn title_search_tries_plain_words() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on = cfg(true, None);
    on.match_by_title = true;
    let name = "Nioh 2 – The Complete Edition";
    let g = Game { id: 13, source: Source::Gog, source_id: "8".into(), ..Game::blank(name) };
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route(name), &store_hits(&[]))
            .ok(&storesearch_route("nioh 2 the complete edition"), &store_hits(&[(1245620, name)]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")),
        tmp.path(),
    );
    let r = w.process(&Job::from_game(&g), &on).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
}

/// A console game kept in a PC library (a Lutris game on a Nintendo 64 platform) is no PC game,
/// as the artwork lists already know, so it is never searched for its title.
#[test]
fn console_games_kept_in_pc_libraries_are_never_title_searched() {
    let mut on = cfg(true, None);
    on.match_by_title = true;
    let n64 = Game { source: Source::Lutris, platform: Some("Nintendo 64".into()), ..Game::blank("Super Mario 64") };
    let j = Job::from_game(&n64);
    assert!(!j.pc_game && !eligible(&j, &on));
    let pc = Game { source: Source::Lutris, platform: Some("Windows".into()), ..Game::blank("Prey") };
    assert!(Job::from_game(&pc).pc_game);
}

/// A same-titled game of another year is another game: "Prey (2006)" must not get the text of
/// Steam's Prey (2017). The year comes from the name's bracket, else from what the game knows.
#[test]
fn a_same_titled_game_of_another_year_is_not_taken() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on = cfg(true, None);
    on.match_by_title = true;
    // The fixture's app is from 2022; the search answers it for "Prey".
    let http = || {
        FakeHttp::default()
            .ok(&storesearch_route("Prey"), &store_hits(&[(1245620, "Prey")]))
            .ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json"))
    };
    let g = Game { id: 4, source: Source::Gog, source_id: "2".into(), ..Game::blank("Prey (2006)") };
    assert_eq!(title_year("Prey (2006)"), Some(2006));
    assert_eq!(title_year("Prey"), None);
    let mut w = worker(http(), tmp.path());
    let r = w.process(&Job::from_game(&g), &on).unwrap();
    assert_eq!(r.meta, Metadata::default(), "2022 is not 2006");
    assert!(w.http.calls.iter().any(|(u, _)| u.starts_with(STEAM_STORE)), "the page was read to learn the year");
    assert!(w.http.calls.iter().all(|(u, _)| !u.starts_with(STEAM_HOVER)), "no tags for a dropped match");
    // The scanner knows the year (no bracket in the name): the same check.
    let mut g = Game { id: 5, source: Source::Gog, source_id: "3".into(), ..Game::blank("Prey") };
    g.meta.release_year = Some(2006);
    let mut w = worker(http(), tmp.path());
    assert_eq!(w.process(&Job::from_game(&g), &on).unwrap().meta, Metadata::default());
    // A year off by one (a regional release) still counts; no year known: the title decides.
    g.meta.release_year = Some(2021);
    let mut w = worker(http(), tmp.path());
    assert_eq!(w.process(&Job::from_game(&g), &on).unwrap().meta.release_year, Some(2022));
    g.meta.release_year = None;
    let mut w = worker(http(), tmp.path());
    assert_eq!(w.process(&Job::from_game(&g), &on).unwrap().meta.release_year, Some(2022));
    // A hit titled with the game's own year is that game, whatever date Steam gives its
    // re-release ("DOOM (1993)" came to Steam in 2007).
    let doom = Game { id: 6, source: Source::Gog, source_id: "4".into(), ..Game::blank("Doom (1993)") };
    let page = br#"{"2280":{"success":true,"data":{"short_description":"The classic.","release_date":{"date":"3 Aug, 2007"}}}}"#;
    let mut w = worker(
        FakeHttp::default()
            .ok(&storesearch_route("Doom (1993)"), &store_hits(&[(379720, "DOOM"), (2280, "DOOM (1993)")]))
            .ok(&appdetails_route(2280), page),
        tmp.path(),
    );
    let r = w.process(&Job::from_game(&doom), &on).unwrap();
    assert_eq!((r.meta.description.as_deref(), r.meta.release_year), (Some("The classic."), Some(2007)));
}

/// Steam switched off in the metadata source list: a Steam game still gets its art and
/// ProtonDB tier (the Steam store switch is on), but its store page isn't read; a job that
/// wants only the description then has nothing to ask Steam for.
#[test]
fn the_steam_source_switch_stops_the_store_page_but_not_the_art() {
    let tmp = tempfile::tempdir().unwrap();
    let id = 1245620;
    let http = FakeHttp::default()
        .ok(&cdn(id, "library_600x900_2x.jpg"), JPEG)
        .ok(&cdn(id, "library_hero.jpg"), JPEG)
        .ok(&cdn(id, "logo.png"), PNG)
        .ok(&cdn(id, "header.jpg"), JPEG)
        .ok(&format!("{STEAM_STORE}?appids={id}&l=english"), fixture!("appdetails_1245620.json"));
    let mut w = worker(http, tmp.path());
    let mut off = cfg(true, None);
    MetaList.set_enabled(&mut off, MetaSource::Steam, false);
    assert!(!off.meta_source_on(MetaSource::Steam) && off.steam_store);
    let r = w.process(&steam_job(id), &off).unwrap();
    assert!(r.art.cover.is_some() && r.art.hero.is_some(), "art still comes from Steam");
    assert_eq!(r.meta, Metadata::default(), "the store page wasn't read");
    assert!(w.http.calls.iter().all(|(u, _)| !u.starts_with(STEAM_STORE)), "{:?}", w.http.calls);
    // Only the description missing: nothing to ask Steam (IGDB / Wikipedia may still fill it).
    let mut meta_only = steam_job(id);
    meta_only.want = Wanted { meta: true, ..Default::default() };
    assert!(!eligible(&meta_only, &off));
    assert!(eligible(&meta_only, &cfg(true, None)));
    assert!(eligible(&steam_job(id), &off), "art is wanted");
    // Switched on again: the page is read.
    let r = w.process(&steam_job(id), &cfg(true, None)).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
}

/// The metadata source list: order and switches are kept by name, like the artwork lists;
/// names Lodestar doesn't know are dropped when the settings are read.
#[test]
fn metadata_sources_order_and_switches() {
    let mut c = MetadataConfig::default();
    assert_eq!(MetaList.ordered(&c), [(MetaSource::Steam, true)]);
    assert!(c.meta_source_on(MetaSource::Steam));
    MetaList.set_enabled(&mut c, MetaSource::Steam, false);
    assert_eq!(c.meta_sources_off, ["Steam"]);
    assert!(!c.meta_source_on(MetaSource::Steam));
    MetaList.set_enabled(&mut c, MetaSource::Steam, false);
    assert_eq!(c.meta_sources_off, ["Steam"], "switched off once");
    MetaList.move_source(&mut c, MetaSource::Steam, true); // already first
    assert!(c.meta_source_order.is_empty());
    // The Steam store switch still rules Steam as a whole; the reason names the right step.
    use crate::config::NoMetaSource;
    assert_eq!(c.no_meta_source(), Some(NoMetaSource::AllOff));
    MetaList.set_enabled(&mut c, MetaSource::Steam, true);
    assert_eq!(c.no_meta_source(), None);
    c.steam_store = false;
    assert!(!c.meta_source_on(MetaSource::Steam));
    assert_eq!(c.no_meta_source(), Some(NoMetaSource::SteamStoreOff));
    assert_ne!(NoMetaSource::SteamStoreOff.elsewhere(), NoMetaSource::AllOff.elsewhere());
    // Saved and read back; unknown names (a removed source, hand edits) are dropped.
    let text = toml::to_string_pretty(&crate::config::Config { metadata: c.clone(), ..Default::default() }).unwrap();
    let back: crate::config::Config = toml::from_str(&text).unwrap();
    assert_eq!(back.metadata, c);
    let (lenient, problems) = crate::config::Config::parse_lenient(
        "[metadata]\nmeta_source_order = [\"nonsense\", \"steam\"]\nmeta_sources_off = [\"GOG\"]\n",
    );
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(lenient.metadata.meta_source_order, ["steam"]);
    assert!(lenient.metadata.meta_sources_off.is_empty());
    assert_eq!(MetaList.ordered(&lenient.metadata), [(MetaSource::Steam, true)]);
}

#[test]
fn network_error_is_transient() {
    let tmp = tempfile::tempdir().unwrap();
    let http = FakeHttp::default().net_err(&cdn(5, "library_600x900_2x.jpg"));
    let mut w = worker(http, tmp.path());
    assert!(w.process(&steam_job(5), &cfg(true, None)).is_err());
    // 5xx and 429 too; 404 for everything is definitive (empty result).
    let mut w = worker(FakeHttp::default().status(&cdn(5, "library_600x900_2x.jpg"), 503), tmp.path());
    assert!(w.process(&steam_job(5), &cfg(true, None)).is_err());
    let url = format!("{STEAM_STORE}?appids=5&l=english");
    let mut w = worker(FakeHttp::default().status(&url, 429), tmp.path());
    assert!(w.process(&steam_job(5), &cfg(true, None)).is_err());
    let mut w = worker(FakeHttp::default().ok(&url, b"null"), tmp.path());
    assert!(w.process(&steam_job(5), &cfg(true, None)).is_err());
    let mut w = worker(FakeHttp::default().ok(&url, fixture!("appdetails_fail.json")), tmp.path());
    let r = w.process(&Job { steam_appid: Some(999999), ..steam_job(5) }, &cfg(true, None)).unwrap();
    assert!(r.art.is_empty());
    assert_eq!(r.meta, Metadata::default());
}

fn sgdb_job() -> Job {
    Job {
        id: 42,
        name: "Old School RuneScape™".into(),
        steam_appid: None,
        want: Wanted { cover: true, hero: true, logo: true, banner: true, meta: true, protondb: false, extra: false },
        protondb_max_age: protondb::MANUAL_SECS,
        known_protondb: None,
        only: None,
        known: None,
        igdb_platform: None,
        wiki: Default::default(),
        lookup: None,
        pc_game: true,
        source_pref: None,
        source: (Source::Manual, String::new()),
    }
}

#[test]
fn sgdb_non_steam_game() {
    let tmp = tempfile::tempdir().unwrap();
    let http = FakeHttp::default()
        .ok(&format!("{SGDB_API}/search/autocomplete/Old%20School%20RuneScape"), fixture!("sgdb_search.json"))
        .ok(&format!("{SGDB_API}/grids/game/5247?dimensions=600x900&types=static"), fixture!("sgdb_grids.json"))
        .ok(&format!("{SGDB_API}/heroes/game/5247?types=static"), fixture!("sgdb_heroes.json"))
        .ok(&format!("{SGDB_API}/logos/game/5247?types=static"), fixture!("sgdb_logos_empty.json"))
        .ok("https://cdn2.steamgriddb.com/grid/abc123.png", PNG)
        .ok("https://cdn2.steamgriddb.com/hero/fff000.jpg", JPEG);
    let mut w = worker(http, tmp.path());
    let r = w.process(&sgdb_job(), &cfg(true, Some("KEY"))).unwrap();
    let dir = tmp.path().join("sgdb/42");
    assert_eq!(r.art.cover, Some(dir.join("cover.png")));
    assert_eq!(r.art.hero, Some(dir.join("hero.jpg")));
    assert_eq!(r.art.logo, None);
    // API calls carry the key; the image CDN downloads don't.
    for (url, bearer) in &w.http.calls {
        assert_eq!(bearer.is_some(), url.starts_with(SGDB_API), "{url}");
        if let Some(b) = bearer {
            assert_eq!(b, "KEY");
        }
    }
}

#[test]
fn sgdb_no_match_is_definitive_and_bad_key_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let search = format!("{SGDB_API}/search/autocomplete/Old%20School%20RuneScape");
    let mut w = worker(FakeHttp::default().ok(&search, fixture!("sgdb_search_empty.json")), tmp.path());
    let r = w.process(&sgdb_job(), &cfg(false, Some("KEY"))).unwrap();
    assert!(r.art.is_empty());

    let mut w = worker(FakeHttp::default().status(&search, 401), tmp.path());
    assert!(w.process(&sgdb_job(), &cfg(false, Some("KEY"))).is_err());
    assert!(w.sgdb_disabled);
    // Not asked again this session.
    let n = w.http.calls.len();
    let _ = w.process(&sgdb_job(), &cfg(false, Some("KEY")));
    assert_eq!(w.http.calls.len(), n);
}

#[test]
fn sgdb_fallback_for_steam_game_without_cdn_art() {
    let tmp = tempfile::tempdir().unwrap();
    let http = FakeHttp::default()
        .ok(&format!("{STEAM_STORE}?appids=77&l=english"), br#"{"77":{"success":false}}"#)
        .ok(&format!("{SGDB_API}/grids/steam/77?dimensions=600x900&types=static"), fixture!("sgdb_grids.json"))
        .ok("https://cdn2.steamgriddb.com/grid/abc123.png", PNG);
    let mut w = worker(http, tmp.path());
    let job = Job { id: 3, steam_appid: Some(77), ..sgdb_job() };
    let r = w.process(&job, &cfg(true, Some("KEY"))).unwrap();
    assert_eq!(r.art.cover, Some(tmp.path().join("sgdb/3/cover.png")));
    assert!(w.http.calls.iter().all(|(u, _)| !u.contains("search")), "steam games are addressed by appid");
}

#[test]
fn eligibility_and_wanted() {
    let mut g = Game {
        id: 1,
        source: Source::Steam,
        source_id: "620".into(),
        launch: Some(LaunchSpec::Steam { appid: 620 }),
        ..Game::blank("Portal 2")
    };
    let j = Job::from_game(&g);
    assert_eq!(j.steam_appid, Some(620));
    assert!(eligible(&j, &cfg(true, None)));
    assert!(!eligible(&j, &cfg(false, None)));
    g.source = Source::Desktop;
    g.launch = None;
    let j = Job::from_game(&g);
    assert_eq!(j.steam_appid, None);
    assert!(!eligible(&j, &cfg(true, None)));
    assert!(eligible(&j, &cfg(true, Some("k"))));
    assert!(!eligible(&j, &cfg(true, Some("  "))));
    // Everything present → nothing to do.
    g.art = Art {
        cover: Some("/a".into()),
        hero: Some("/b".into()),
        logo: Some("/c".into()),
        icon: None,
        banner: Some("/d".into()),
        video: None,
    };
    g.meta = Metadata {
        description: Some("x".into()),
        developer: Some("y".into()),
        publisher: None,
        genres: vec!["z".into()],
        release_year: Some(2000),
        ..Default::default()
    };
    assert!(!eligible(&Job::from_game(&g), &cfg(true, Some("k"))));
}

#[test]
fn fetcher_dedups_and_does_not_block() {
    // Real fetcher with networking disabled by config: requests are ignored, nothing pending.
    let tmp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut f = MetadataFetcher::new(&ctx, tmp.path().to_path_buf(), &cfg(false, None));
    let g = Game { id: 9, source: Source::Desktop, source_id: "x".into(), ..Game::blank("X") };
    f.request(&g);
    assert_eq!(f.pending(), 0);
    assert!(f.poll().is_empty());
    f.set_config(&cfg(true, None));
    f.request(&g); // still not eligible (not Steam, no key)
    assert_eq!(f.pending(), 0);
}

/// Live check against the real Steam store (run manually:
/// `cargo test metadata::tests::live -- --ignored --nocapture`).
#[test]
#[ignore]
fn live_steam_1245620() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = Worker {
        http: UreqHttp::new(),
        art_dir: tmp.path().to_path_buf(),
        throttle: Throttle::polite(),
        sgdb_disabled: false,
        proton: Default::default(),
        protondb_paused_until: None,
    };
    let t0 = Instant::now();
    let r = w.process(&steam_job(1245620), &cfg(true, None));
    eprintln!("took {:?}", t0.elapsed());
    match r {
        Ok(r) => {
            eprintln!("art: {:#?}", r.art);
            eprintln!("meta: {:#?}", r.meta);
            for p in [&r.art.cover, &r.art.hero, &r.art.logo, &r.art.banner].into_iter().flatten() {
                eprintln!("{} {} bytes", p.display(), std::fs::metadata(p).map(|m| m.len()).unwrap_or(0));
            }
        }
        Err(e) => eprintln!("transient: {e:?}"),
    }
}

/// Steam's appdetails API allows ~200 requests per 5 minutes; the polite throttle must stay
/// under that so a large library isn't cut off by 429s part way through.
#[test]
fn polite_store_spacing_respects_steam_rate_limit() {
    let t = Throttle::polite();
    assert!(t.store * 200 >= Duration::from_secs(300), "{:?}", t.store);
}

// ---------------------------------------------------------------------------------------------
// ProtonDB

fn proton_job(appid: u32) -> Job {
    Job {
        want: Wanted { protondb: true, extra: false, ..Default::default() },
        protondb_max_age: protondb::REFRESH_SECS,
        ..steam_job(appid)
    }
}

#[test]
fn protondb_summary_parsing() {
    use protondb::parse_summary;
    assert_eq!(parse_summary(fixture!("protondb_1245620.json")), Some(Some("gold".into())));
    assert_eq!(parse_summary(fixture!("protondb_pending.json")), Some(Some("pending".into())));
    // Unknown "tier" → the trending one, case-folded.
    assert_eq!(parse_summary(fixture!("protondb_odd.json")), Some(Some("silver".into())));
    assert_eq!(parse_summary(br#"{"total":0}"#), Some(None));
    assert_eq!(parse_summary(b"<html>Cloudflare</html>"), None);
    assert_eq!(parse_summary(b"[1,2]"), None);
    assert_eq!(protondb::tier_label("gold"), Some("Gold"));
    assert_eq!(protondb::tier_label("Borked"), Some("Borked"));
    assert_eq!(protondb::tier_label("shiny"), None);
    assert!(protondb::tier_rgb("platinum").is_some());
    for t in protondb::TIERS {
        assert!(protondb::tier_label(t).is_some() && protondb::tier_rgb(t).is_some());
    }
}

#[test]
fn protondb_fetch_cache_and_refresh_window() {
    let tmp = tempfile::tempdir().unwrap();
    let url = protondb::url(1245620);
    let mut w = worker(FakeHttp::default().ok(&url, fixture!("protondb_1245620.json")), tmp.path());
    let r = w.process(&proton_job(1245620), &cfg(true, None)).unwrap();
    assert_eq!(r.meta.protondb.as_deref(), Some("gold"));
    assert_eq!(w.http.calls.len(), 1);
    assert_eq!(w.http.calls[0], (url.clone(), None));
    // Fresh: answered from the cache, no request.
    let r = w.process(&proton_job(1245620), &cfg(true, None)).unwrap();
    assert_eq!(r.meta.protondb.as_deref(), Some("gold"));
    assert_eq!(w.http.calls.len(), 1);
    // Saved and loaded again.
    w.save_protondb();
    let c = protondb::Cache::load(&protondb::Cache::path(tmp.path()));
    let e = c.get(1245620).unwrap();
    assert_eq!(e.tier.as_deref(), Some("gold"));
    assert!(c.is_fresh(1245620, protondb::REFRESH_SECS, now_unix()));
    // ~2 weeks later it is asked again, but not after 13 days.
    let at = e.at;
    assert!(c.is_fresh(1245620, protondb::REFRESH_SECS, at + 13 * 86400));
    assert!(!c.is_fresh(1245620, protondb::REFRESH_SECS, at + 15 * 86400));
    // A timestamp from a wrong (future) clock doesn't block refreshes for good.
    assert!(!c.is_fresh(1245620, protondb::REFRESH_SECS, at - 3 * 86400));
    assert!(!c.is_fresh(1, protondb::REFRESH_SECS, at));
}

#[test]
fn protondb_no_report_is_definitive_and_errors_are_not() {
    let tmp = tempfile::tempdir().unwrap();
    // 404 = no reports yet: remembered (not asked again within the window), no tier.
    let mut w = worker(FakeHttp::default(), tmp.path());
    let r = w.process(&proton_job(5), &cfg(true, None)).unwrap();
    assert_eq!(r.meta.protondb, None);
    assert!(w.proton.lock().is_fresh(5, protondb::REFRESH_SECS, now_unix()));
    w.process(&proton_job(5), &cfg(true, None)).unwrap();
    assert_eq!(w.http.calls.len(), 1);

    // Server trouble: nothing remembered, ProtonDB paused, but the job's other results stand.
    let mut w = worker(FakeHttp::default().status(&protondb::url(6), 503).ok(&cdn(6, "logo.png"), PNG), tmp.path());
    let job = Job { want: Wanted { logo: true, protondb: true, extra: false, ..Default::default() }, ..steam_job(6) };
    let r = w.process(&job, &cfg(true, None)).unwrap();
    assert!(r.art.logo.is_some());
    assert_eq!(r.meta.protondb, None);
    assert!(w.proton.lock().get(6).is_none());
    assert!(w.protondb_paused_until.is_some());
    // While paused, no further ProtonDB requests.
    let n = w.http.calls.len();
    w.process(&proton_job(7), &cfg(true, None)).unwrap();
    assert_eq!(w.http.calls.len(), n);

    // Network failure and junk bodies behave the same.
    for http in [
        FakeHttp::default().net_err(&protondb::url(8)),
        FakeHttp::default().ok(&protondb::url(8), b"<html>"),
        FakeHttp::default().status(&protondb::url(8), 429),
    ] {
        let mut w = worker(http, tmp.path());
        let r = w.process(&proton_job(8), &cfg(true, None)).unwrap();
        assert_eq!(r.meta.protondb, None);
        assert!(w.proton.lock().get(8).is_none());
        assert!(w.protondb_paused_until.is_some());
    }

    // Steam store lookups switched off: ProtonDB isn't asked either.
    let mut w = worker(FakeHttp::default(), tmp.path());
    w.process(&proton_job(9), &cfg(false, None)).unwrap();
    assert!(w.http.calls.is_empty());
    assert!(!eligible(&proton_job(9), &cfg(false, None)));
    assert!(eligible(&proton_job(9), &cfg(true, None)));
}

#[test]
fn protondb_jobs_for_games() {
    let mut g = Game {
        id: 3,
        source: Source::Steam,
        source_id: "620".into(),
        launch: Some(LaunchSpec::Steam { appid: 620 }),
        art: Art {
            cover: Some("/a".into()),
            hero: Some("/b".into()),
            logo: Some("/c".into()),
            icon: None,
            banner: Some("/d".into()),
            video: None,
        },
        meta: Metadata {
            description: Some("x".into()),
            developer: Some("y".into()),
            genres: vec!["z".into()],
            release_year: Some(2011),
            protondb: Some("platinum".into()),
            ..Default::default()
        },
        ..Game::blank("Portal 2")
    };
    // Download metadata… on a complete Steam game still refreshes the tier (daily at most).
    let j = Job::from_game(&g);
    assert!(j.want.protondb && j.want.protondb_only());
    assert_eq!(j.protondb_max_age, protondb::MANUAL_SECS);
    assert_eq!(j.known_protondb.as_deref(), Some("platinum"));
    assert!(eligible(&j, &cfg(true, None)));
    let b = Job::protondb_refresh(&g).unwrap();
    assert!(b.want.protondb_only());
    assert_eq!(b.protondb_max_age, protondb::REFRESH_SECS);
    // Not a Steam game: no ProtonDB.
    g.source = Source::Gog;
    g.launch = None;
    assert!(Job::protondb_refresh(&g).is_none());
    assert!(!Job::from_game(&g).want.protondb);
}

#[test]
fn fetcher_background_refresh_is_silent_when_disabled() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut f = MetadataFetcher::new(&ctx, tmp.path().to_path_buf(), &cfg(false, None));
    let g = Game { meta: Metadata::default(), ..steam_game_for_fetcher() };
    f.request_protondb(&g);
    assert_eq!(f.pending(), 0);
    assert!(f.poll().is_empty());
    assert_eq!(f.protondb_cached(620), None);
}

fn steam_game_for_fetcher() -> Game {
    Game {
        id: 11,
        source: Source::Steam,
        source_id: "620".into(),
        installed: false,
        launch: Some(LaunchSpec::Steam { appid: 620 }),
        ..Game::blank("Portal 2")
    }
}

/// Live check against ProtonDB (run manually:
/// `cargo test metadata::tests::live_protondb -- --ignored --nocapture`).
#[test]
#[ignore]
fn live_protondb_1245620() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = Worker {
        http: UreqHttp::new(),
        art_dir: tmp.path().to_path_buf(),
        throttle: Throttle::polite(),
        sgdb_disabled: false,
        proton: Default::default(),
        protondb_paused_until: None,
    };
    let t0 = Instant::now();
    let r = w.process(&proton_job(1245620), &cfg(true, None)).unwrap();
    eprintln!("took {:?}: tier {:?}", t0.elapsed(), r.meta.protondb);
    assert!(r.meta.protondb.is_some(), "paused: {:?}", w.protondb_paused_until);
}

/// A non-Steam game with no built-in source: an enabled metadata add-on fills its description
/// and art (a local file and a downloaded URL); built-in answers are never overwritten.
#[test]
fn metadata_addons_fill_gaps() {
    use crate::test_support::write_exe;
    let tmp = tempfile::tempdir().unwrap();
    let addons_dir = tmp.path().join("addons");
    let dir = addons_dir.join("meta-test");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("addon.toml"),
        "id = \"meta-test\"\nname = \"Meta Test\"\nkind = \"metadata\"\nexec = \"run.sh\"\ntimeout_secs = 5\n",
    )
    .unwrap();
    std::fs::write(dir.join("hero.png"), PNG).unwrap();
    write_exe(
        &dir.join("run.sh"),
        "#!/bin/sh\ncat >/dev/null\ncase \"$1\" in\n\
         search) echo '{\"results\":[{\"id\":\"1\",\"name\":\"Diablo II: Resurrected\"}]}' ;;\n\
         fetch) echo '{\"description\":\"From the add-on.\",\"developer\":\"Blizzard\",\"cover\":\"https://img.test/c.png\",\"hero\":\"hero.png\"}' ;;\n\
         esac\n",
    );
    let mut mgr = crate::addons::AddonManager::new(addons_dir);
    mgr.refresh();
    let acfg = crate::config::AddonsConfig { enabled: vec!["meta-test".into()], ..Default::default() };
    let a = AddonSources { mgr, cfg: acfg };
    assert!(a.any());

    let art_dir = tmp.path().join("art");
    let mut w = worker(FakeHttp::default().ok("https://img.test/c.png", PNG), &art_dir);
    let job = Job {
        id: 42,
        name: "Diablo II: Resurrected".into(),
        steam_appid: None,
        want: Wanted { cover: true, hero: true, logo: false, banner: false, meta: true, protondb: false, extra: false },
        protondb_max_age: protondb::MANUAL_SECS,
        known_protondb: None,
        only: None,
        known: None,
        igdb_platform: None,
        wiki: Default::default(),
        lookup: None,
        pc_game: true,
        source_pref: None,
        source: (Source::Manual, String::new()),
    };
    assert!(!eligible(&job, &cfg(true, None)) && addon_eligible(&job));
    let mut res = FetchResult::empty(&job);
    res.meta.developer = Some("Built-in".into());
    w.ask_addons(&job, &a, &mut res, None);
    assert_eq!(res.meta.description.as_deref(), Some("From the add-on."));
    assert_eq!(res.meta.developer.as_deref(), Some("Built-in"), "built-in answers win");
    assert_eq!(res.art.hero, Some(dir.join("hero.png")));
    assert_eq!(res.art.cover, Some(art_dir.join("addon/42/cover.png")));
    assert!(res.art.cover.as_ref().unwrap().is_file());

    // Switched off: not asked.
    let off = AddonSources { mgr: a.mgr.clone(), cfg: Default::default() };
    assert!(!off.any());
}

#[test]
fn igdb_name_search_of_a_console_game_stays_on_its_platform() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("md-cid-plat", "md-secret-plat");
    crate::igdb::forget_token(id, secret);
    // Only the PlayStation 2 search is answered: an unfiltered one would find the PC game.
    let search = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body_on("Celeste", Some(8)));
    assert!(search.contains("where platforms = (8);"));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&search, fixture!("igdb_games_celeste.json")),
        tmp.path(),
    );
    let mut g = Game { id: 7, source: Source::Emulator, ..Game::blank("Celeste") };
    g.emu = Some(crate::model::EmuRef { platform: "sony_playstation2".into(), ..Default::default() });
    let mut job = Job::from_game(&g);
    assert_eq!(job.igdb_platform, Some(8));
    job.want = Wanted { meta: true, ..Default::default() };
    let r = w.process(&job, &igdb_cfg(id, secret)).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("Maddy Makes Games"));
    crate::igdb::forget_token(id, secret);
}

#[test]
fn igdb_platform_of_games() {
    let mut g = Game { source: Source::Lutris, ..Game::blank("X") };
    assert_eq!(crate::igdb::platform_of(&g), None);
    g.platform = Some("Linux".into());
    assert_eq!(crate::igdb::platform_of(&g), None, "PC games are not filtered");
    g.platform = Some("Nintendo 64".into());
    assert_eq!(crate::igdb::platform_of(&g), Some(4));
    // Emulated: the emulation platform wins over a hand-set library platform.
    g.platform = Some("Whatever".into());
    g.emu = Some(crate::model::EmuRef { platform: "nintendo_switch".into(), ..Default::default() });
    assert_eq!(crate::igdb::platform_of(&g), Some(130));
    assert_eq!(crate::igdb::search_body_on("Tekken 5", None), crate::igdb::search_body("Tekken 5"));
    // Japan-only NES games are IGDB "Family Computer" games.
    assert!(crate::igdb::search_body_on("Zelda no Densetsu", Some(18)).contains("where platforms = (18,99);"));
}

// ---------------------------------------------------------------------------------------------
// Wikipedia

fn wiki_cfg(steam: bool, prefer: bool) -> MetadataConfig {
    MetadataConfig { steam_store: steam, wikipedia: true, prefer_wikipedia: prefer, ..Default::default() }
}

fn doom_game(year: Option<i32>) -> Game {
    let mut g = Game { id: 21, source: Source::Desktop, source_id: "doom".into(), ..Game::blank("DOOM") };
    g.meta.release_year = year;
    g
}

#[test]
fn wikipedia_fills_a_missing_description_with_its_credit() {
    let tmp = tempfile::tempdir().unwrap();
    let url = wikipedia::search_url("DOOM");
    let mut w = worker(FakeHttp::default().ok(&url, fixture!("wikipedia_search_doom.json")), tmp.path());
    let job = Job::from_game(&doom_game(Some(1993)));
    let cfg = wiki_cfg(false, false);
    assert!(eligible(&job, &cfg), "Wikipedia alone makes a game without a description eligible");
    assert!(!eligible(&job, &MetadataConfig { wikipedia: false, ..cfg.clone() }));
    let r = w.process(&job, &cfg).unwrap();
    assert!(r.meta.description.as_deref().unwrap().starts_with("Doom is a 1993 first-person shooter"));
    assert_eq!(r.meta.wikipedia.as_deref(), Some("https://en.wikipedia.org/wiki/Doom_(1993_video_game)"));
    assert_eq!(w.http.calls.len(), 1, "one request per game");
    assert!(r.wiki_backfill, "asked once: no background lookup later");
    // Same name, no year: two games of that name → nothing (and no error).
    let r = w.process(&Job::from_game(&doom_game(None)), &cfg).unwrap();
    assert_eq!((r.meta.description, r.meta.wikipedia), (None, None));
}

#[test]
fn wikipedia_respects_existing_and_user_descriptions() {
    let mut g = doom_game(Some(1993));
    g.meta.description = Some("From the launcher.".into());
    let cfg = wiki_cfg(false, false);
    assert!(!eligible(&Job::from_game(&g), &cfg), "has a description, Wikipedia not preferred");
    assert!(eligible(&Job::from_game(&g), &wiki_cfg(false, true)), "Wikipedia first");
    // The user's own text is never replaced.
    g.edits.description = Some("Mine.".into());
    let g = g.with_edits_applied();
    assert!(!eligible(&Job::from_game(&g), &wiki_cfg(false, true)));
    // Already Wikipedia's: not asked again.
    let mut g = doom_game(Some(1993));
    g.meta.description = Some("Doom is …".into());
    g.meta.wikipedia = Some("https://en.wikipedia.org/wiki/Doom_(1993_video_game)".into());
    assert!(!eligible(&Job::from_game(&g), &wiki_cfg(false, true)));
    assert!(Job::wikipedia_backfill(&g, true).is_none());
}

#[test]
fn wikipedia_first_replaces_the_store_text() {
    let tmp = tempfile::tempdir().unwrap();
    let id = 1245620;
    let mut job = steam_job(id);
    job.name = "Doom".into();
    job.want = Wanted { meta: true, ..Default::default() };
    job.wiki = WikiJob { allowed: true, missing: true, year: Some(2016), ..Default::default() };
    let http = FakeHttp::default()
        .ok(&format!("{STEAM_STORE}?appids={id}&l=english"), fixture!("appdetails_1245620.json"))
        .ok(&wikipedia::search_url("Doom"), fixture!("wikipedia_search_doom.json"));
    let mut w = worker(http, tmp.path());
    // Not preferred: the store's description stays, Wikipedia isn't asked.
    let r = w.process(&job, &wiki_cfg(true, false)).unwrap();
    assert!(r.meta.wikipedia.is_none() && r.meta.description.is_some() && !r.wiki_backfill);
    assert!(!w.http.calls.iter().any(|(u, _)| u.contains("wikipedia")));
    // Preferred: Wikipedia's text, the store's other facts.
    let r = w.process(&job, &wiki_cfg(true, true)).unwrap();
    assert_eq!(r.meta.wikipedia.as_deref(), Some("https://en.wikipedia.org/wiki/Doom_(2016_video_game)"));
    assert!(r.meta.description.as_deref().unwrap().starts_with("Doom is a 2016"));
    assert_eq!(r.meta.developer.as_deref(), Some("FromSoftware, Inc."));
}

#[test]
fn wikipedia_backfill_asks_only_wikipedia_and_errors_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let g = doom_game(Some(1993));
    let job = Job::wikipedia_backfill(&g, false).unwrap();
    assert!(job.only == Some(OnlySource::Wikipedia) && !job.want.meta);
    let url = wikipedia::search_url("DOOM");
    let mut w = worker(FakeHttp::default().ok(&url, fixture!("wikipedia_search_doom.json")), tmp.path());
    let r = w.process(&job, &wiki_cfg(true, false)).unwrap();
    assert!(r.wiki_backfill && r.only == Some(OnlySource::Wikipedia));
    assert!(r.meta.wikipedia.is_some());
    assert_eq!(w.http.calls.len(), 1);
    // Off: nothing queued; a network error / 5xx → try again another time; 4xx → no match.
    assert!(!eligible(&job, &MetadataConfig { wikipedia: false, ..Default::default() }));
    let mut w = worker(FakeHttp::default().net_err(&url), tmp.path());
    assert!(w.process(&job, &wiki_cfg(false, false)).is_err());
    let mut w = worker(FakeHttp::default().status(&url, 503), tmp.path());
    assert!(w.process(&job, &wiki_cfg(false, false)).is_err());
    let mut w = worker(FakeHttp::default().status(&url, 404), tmp.path());
    assert_eq!(w.process(&job, &wiki_cfg(false, false)).unwrap().meta.description, None);
}

#[test]
fn wikipedia_credit_follows_the_description_through_merges() {
    let fetched = Metadata {
        description: Some("Wiki text".into()),
        wikipedia: Some("https://en.wikipedia.org/wiki/X".into()),
        ..Default::default()
    };
    // A scanner description wins, and the credit isn't carried over to it.
    let mut scanner = Metadata { description: Some("Launcher text".into()), ..Default::default() };
    scanner.fill_from(&fetched);
    assert_eq!(scanner.wikipedia, None);
    let mut empty = Metadata::default();
    empty.fill_from(&fetched);
    assert_eq!(empty.wikipedia, fetched.wikipedia);
    // A user edit drops the credit.
    let mut g = Game::blank("X");
    g.meta = fetched.clone();
    g.edits.description = Some("Mine".into());
    assert_eq!(g.with_edits_applied().meta.wikipedia, None);
    // keep_only_missing: a game that has a description gets neither.
    let mut m = fetched.clone();
    m.keep_only_missing(&Metadata { description: Some("x".into()), ..Default::default() });
    assert_eq!((m.description, m.wikipedia), (None, None));
    // Saved with the description (old rows without it read fine).
    let json = serde_json::to_string(&fetched).unwrap();
    assert!(json.contains("\"wikipedia\""));
    let old: Metadata = serde_json::from_str(
        r#"{"description":"d","developer":null,"publisher":null,"genres":[],"release_year":null}"#,
    )
    .unwrap();
    assert_eq!(old.wikipedia, None);
}

// ---------------------------------------------------------------------------------------------
// Lookups the user asks for (Edit Game Details → Download metadata…)

fn lookup_req(pick: Option<Pick>) -> LookupReq {
    LookupReq { token: 9, pick, with_art: false, scan_description: false }
}

#[test]
fn a_lookup_the_user_asked_for_asks_again_whatever_the_game_has() {
    // A game looked up before has everything: a background job wants nothing more …
    let mut g = Game::blank("PlayStation Home");
    g.id = 5;
    g.meta = Metadata {
        description: Some("Old match".into()),
        developer: Some("Old dev".into()),
        genres: vec!["Old".into()],
        release_year: Some(2001),
        critic_score: Some(50),
        ..Default::default()
    };
    let bg = Job::from_game(&g);
    assert!(!bg.want.meta && !bg.want.extra);
    // … the user's own lookup asks for everything again, with the name typed now.
    g.user_name = Some("Tomb Raider".into());
    let j = Job::for_lookup(&g, lookup_req(None));
    assert!(j.want.meta && j.want.extra && !j.want.cover, "no art for a lookup without with_art");
    assert_eq!(j.name, "Tomb Raider");
    assert_eq!(j.lookup.as_ref().map(|l| l.token), Some(9));
    assert!(j.wiki.allowed && j.wiki.missing, "Wikipedia may replace the old match's text");
    assert_eq!(j.wiki.year, None, "a fetched year (maybe the wrong game's) doesn't steer the match");
    // The user's own year does; their own description keeps Wikipedia out; a cleared one doesn't.
    g.edits.release_year = Some(1996);
    g.edits.description = Some("".into());
    let j = Job::for_lookup(&g, lookup_req(None));
    assert_eq!(j.wiki.year, Some(1996));
    assert!(j.wiki.allowed);
    g.edits.description = Some("Mine".into());
    g.edits.release_year = Some(CLEARED_YEAR);
    let j = Job::for_lookup(&g, LookupReq { scan_description: true, ..lookup_req(None) });
    assert!(!j.wiki.allowed && !j.wiki.missing);
    assert_eq!(j.wiki.year, None);
}

#[test]
fn an_ambiguous_igdb_name_is_offered_to_pick_only_when_the_user_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("lk-cid", "lk-secret-1");
    crate::igdb::forget_token(id, secret);
    let search = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("Tomb Raider"));
    let by_id = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::by_ids_body(&[912]));
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&search, fixture!("igdb_games_tomb_raider.json"))
            .ok(&by_id, fixture!("igdb_games_tomb_raider_1996.json")),
        tmp.path(),
    );
    let cfg = igdb_cfg(id, secret);
    let g = Game { id: 4, ..Game::blank("Tomb Raider") };
    // Background: the first game of that name, as before.
    let r = w.process(&Job::from_game(&g), &cfg).unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("Crystal Dynamics"));
    assert!(r.candidates.is_empty() && r.lookup.is_none());
    // Asked by the user: both games of that name to pick from (not the other-named hit).
    let r = w.process(&Job::for_lookup(&g, lookup_req(None)), &cfg).unwrap();
    assert_eq!(r.lookup, Some(9));
    assert_eq!(r.meta.developer, None, "nothing guessed");
    let c: Vec<(&str, Option<i32>, &str)> =
        r.candidates.iter().map(|c| (c.name.as_str(), c.year, c.platforms.as_str())).collect();
    assert_eq!(
        c,
        [
            ("Tomb Raider", Some(2013), "PC (Microsoft Windows), PlayStation 3, Xbox 360"),
            ("Tomb Raider", Some(1996), "PlayStation, Sega Saturn, DOS"),
        ]
    );
    assert_eq!(r.candidates[1].pick, Pick::Igdb(912));
    // The user's own year settles it without asking.
    let mut typed = g.clone();
    typed.edits.release_year = Some(1996);
    let r = w.process(&Job::for_lookup(&typed, lookup_req(None)), &cfg).unwrap();
    assert!(r.candidates.is_empty());
    assert_eq!(r.meta.developer.as_deref(), Some("Core Design"));
    // Picked: that game, by its id.
    let r = w.process(&Job::for_lookup(&g, lookup_req(Some(Pick::Igdb(912)))), &cfg).unwrap();
    assert!(r.candidates.is_empty());
    assert_eq!(r.meta.release_year, Some(1996));
    assert_eq!(r.meta.publisher.as_deref(), Some("Eidos Interactive"));
}

#[test]
fn an_ambiguous_wikipedia_name_is_offered_to_pick() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = wiki_cfg(false, false);
    let mut w = worker(
        FakeHttp::default()
            .ok(&wikipedia::search_url("DOOM"), fixture!("wikipedia_search_doom.json"))
            .ok(&wikipedia::search_url("Doom (1993 video game)"), fixture!("wikipedia_search_doom.json")),
        tmp.path(),
    );
    // A fetched year of 1993 would have picked one; the user's lookup ignores fetched years.
    let g = doom_game(Some(1993));
    let job = Job::for_lookup(&g, lookup_req(None));
    assert!(eligible(&job, &cfg));
    let r = w.process(&job, &cfg).unwrap();
    assert_eq!(r.meta.description, None);
    let titles: Vec<&str> = r.candidates.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(titles, ["Doom (1993 video game)", "Doom (2016 video game)"]);
    assert_eq!(r.candidates[0].year, Some(1993));
    let r = w
        .process(&Job::for_lookup(&g, lookup_req(Some(Pick::Wikipedia("Doom (1993 video game)".into())))), &cfg)
        .unwrap();
    assert!(r.candidates.is_empty());
    assert!(r.meta.description.as_deref().unwrap().starts_with("Doom is a 1993 first-person shooter"));
}

#[test]
fn a_lookup_no_source_can_answer_says_so_right_away() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let f = MetadataFetcher::new(&ctx, tmp.path().to_path_buf(), &cfg(false, None));
    let g = Game { id: 77, ..Game::blank("Nothing") };
    assert!(f.lookup(&g, lookup_req(None)).is_err());
    assert_eq!(f.pending(), 0);
}

#[test]
fn a_game_igdb_settled_picks_its_own_wikipedia_article_without_asking() {
    // "DOOM" asked by the user with Wikipedia preferred: IGDB knows one game of that name
    // (1993); Wikipedia has 1993 and 2016 articles. The year IGDB found picks the article, and
    // the user isn't asked which game it is (IGDB already said).
    let tmp = tempfile::tempdir().unwrap();
    let (id, secret) = ("lk-cid-doom", "lk-secret-doom");
    crate::igdb::forget_token(id, secret);
    let search = format!("POST {}\n{}", crate::igdb::games_url(), crate::igdb::search_body("DOOM"));
    let igdb = br#"[{"id":7,"name":"Doom","summary":"IGDB text about Doom.","first_release_date":755481600}]"#;
    let mut w = worker(
        FakeHttp::default()
            .ok(&token_route(id, secret), fixture!("twitch_token.json"))
            .ok(&search, igdb)
            .ok(&wikipedia::search_url("DOOM"), fixture!("wikipedia_search_doom.json")),
        tmp.path(),
    );
    let cfg = MetadataConfig { wikipedia: true, prefer_wikipedia: true, ..igdb_cfg(id, secret) };
    let r = w.process(&Job::for_lookup(&doom_game(None), lookup_req(None)), &cfg).unwrap();
    assert!(r.candidates.is_empty(), "{:?}", r.candidates);
    assert_eq!(r.meta.release_year, Some(1993));
    assert!(r.meta.wikipedia.as_deref().is_some_and(|u| u.ends_with("Doom_(1993_video_game)")), "{:?}", r.meta);
}

/// An add-on game whose add-on describes its own games (contract 2, `metadata`): that add-on is
/// asked first, by the game's own id with `own: true`; a metadata add-on asked by name only fills
/// what it left empty, and not at all when the add-on says `fill_missing_by_name = false`.
#[test]
fn own_addon_is_asked_first_by_id() {
    use crate::test_support::write_exe;
    let tmp = tempfile::tempdir().unwrap();
    let addons_dir = tmp.path().join("addons");
    let make = |id: &str, toml: &str, script: &str| {
        let dir = addons_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("addon.toml"), toml).unwrap();
        write_exe(
            &dir.join("run.sh"),
            format!("#!/bin/sh\nreq=$(cat)\necho \"$1 $req\" >> \"$LODESTAR_ADDON_DATA/asked.log\"\n{script}\n"),
        );
    };
    let own_toml = |by_name: bool| {
        format!(
            "contract = 2\nid = \"own-shop\"\nexec = \"run.sh\"\ntimeout_secs = 5\ncapabilities = [\"library\", \"metadata\"]\n\
             [library]\nlabel = \"Own Shop\"\nfill_missing_by_name = {by_name}\n"
        )
    };
    make(
        "own-shop",
        &own_toml(true),
        "case \"$1\" in\nfetch) echo '{\"developer\":\"Own Dev\",\"tags\":[\"Own\"],\"cover\":\"https://img.test/o.png\"}' ;;\n\
         search) echo '{\"results\":[]}' ;;\nesac",
    );
    make(
        "name-meta",
        "id = \"name-meta\"\nkind = \"metadata\"\nexec = \"run.sh\"\ntimeout_secs = 5\n",
        "case \"$1\" in\nsearch) echo '{\"results\":[{\"id\":\"n1\",\"name\":\"Demo Thing\"}]}' ;;\n\
         fetch) echo '{\"description\":\"By name.\",\"developer\":\"Name Dev\"}' ;;\nesac",
    );
    let asked = |id: &str| {
        std::fs::read_to_string(tmp.path().join("addon-data").join(id).join("asked.log")).unwrap_or_default()
    };
    let clear = || {
        for id in ["own-shop", "name-meta"] {
            let _ = std::fs::remove_file(tmp.path().join("addon-data").join(id).join("asked.log"));
        }
    };
    let sources = |enabled: &[&str]| {
        let mut mgr = crate::addons::AddonManager::new(addons_dir.clone());
        mgr.refresh();
        let cfg = crate::config::AddonsConfig {
            enabled: enabled.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        AddonSources { mgr, cfg }
    };
    let game = Game {
        id: 42,
        source: Source::Addon,
        source_id: "own-shop:7".into(),
        source_label: Some("Own Shop".into()),
        ..Game::blank("Demo Thing")
    };
    let mut job = Job::from_game(&game);
    job.want = Wanted { cover: true, meta: true, ..Default::default() };
    assert_eq!(job.source, (Source::Addon, "own-shop:7".to_string()));
    let art_dir = tmp.path().join("art");
    let mut w = worker(FakeHttp::default().ok("https://img.test/o.png", PNG), &art_dir);
    let cfg = cfg(true, None);

    // Both on: its own add-on first (by id), the other fills the description it left empty.
    let a = sources(&["own-shop", "name-meta"]);
    let r = ask_all(&mut w, &job, &cfg, Some(&a), false).unwrap().unwrap();
    let own = asked("own-shop");
    assert!(own.starts_with("fetch ") && own.contains("\"own\":true") && own.contains("\"id\":\"7\""), "{own}");
    assert!(!own.contains("search"), "its own add-on isn't searched by name: {own}");
    assert_eq!(r.meta.developer.as_deref(), Some("Own Dev"), "its own add-on's answer wins");
    assert_eq!(r.meta.tags, ["Own"]);
    assert_eq!(r.meta.description.as_deref(), Some("By name."), "the gap is filled by name");
    assert_eq!(r.art.cover, Some(art_dir.join("addon/42/cover.png")));
    assert!(asked("name-meta").contains("search"));

    // fill_missing_by_name = false: nothing else looks the game up by its title.
    clear();
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(false)).unwrap();
    let a = sources(&["own-shop", "name-meta"]);
    let r = ask_all(&mut w, &job, &cfg, Some(&a), false).unwrap().unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("Own Dev"));
    assert_eq!(r.meta.description, None);
    assert_eq!(asked("name-meta"), "", "not asked by name");
    // … nor in a background lookup by title (Wikipedia, IGDB, Steam by title), which is done
    // with nothing, nor in a lookup for IGDB's facts alone.
    clear();
    let backfill = Job { only: Some(OnlySource::Wikipedia), ..job.clone() };
    let r = ask_all(&mut w, &backfill, &cfg, Some(&a), true).unwrap().unwrap();
    assert_eq!((r.meta, r.only), (Metadata::default(), Some(OnlySource::Wikipedia)));
    let extra_only = Job { want: Wanted { extra: true, ..Default::default() }, ..job.clone() };
    let r = ask_all(&mut w, &extra_only, &cfg, Some(&a), false).unwrap().unwrap();
    assert_eq!(r.meta, Metadata::default(), "done, with nothing");
    assert_eq!(asked("own-shop") + &asked("name-meta"), "", "nobody asked");
    // A store the user picked for the game is asked even so (and name-searched add-ons too);
    // the add-on's answer fills what the picked store left.
    let picked = Job { source_pref: Some(MetaSource::Steam), ..job.clone() };
    let r = ask_all(&mut w, &picked, &cfg, Some(&a), false).unwrap().unwrap();
    assert_eq!(r.meta.developer.as_deref(), Some("Own Dev"), "the picked store had nothing: the add-on fills it");
    assert_eq!(r.meta.tags, ["Own"]);
    assert!(asked("name-meta").contains("search"));

    // Its add-on answers with an error: the other sources carry on.
    clear();
    write_exe(
        &addons_dir.join("own-shop/run.sh"),
        "#!/bin/sh\ncat >/dev/null\necho \"fetch\" >> \"$LODESTAR_ADDON_DATA/asked.log\"\necho '{\"error\":\"not found\"}'\n",
    );
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(true)).unwrap();
    let a = sources(&["own-shop", "name-meta"]);
    let r = ask_all(&mut w, &job, &cfg, Some(&a), false).unwrap().unwrap();
    assert!(asked("own-shop").contains("fetch"));
    assert_eq!(r.meta.developer.as_deref(), Some("Name Dev"));

    // … and with nothing else allowed to look the game up, an error answer leaves it to be
    // asked again another time instead of marking it done with nothing.
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(false)).unwrap();
    let a = sources(&["own-shop", "name-meta"]);
    assert!(ask_all(&mut w, &job, &cfg, Some(&a), false).is_none());
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(true)).unwrap();

    // It runs out of time: nothing is recorded, so the game is asked again another time; that
    // game isn't asked by id again this session, its other games are. After three in a row the
    // add-on rests a while. A lookup the user waits for always asks it, and goes on with the
    // other sources when it runs out of time again.
    clear();
    crate::addons::metadata::forget_reach("own-shop");
    write_exe(
        &addons_dir.join("own-shop/run.sh"),
        "#!/bin/sh\ncat >/dev/null\necho \"fetch\" >> \"$LODESTAR_ADDON_DATA/asked.log\"\nsleep 5\n",
    );
    std::fs::write(
        addons_dir.join("own-shop/addon.toml"),
        own_toml(true).replace("timeout_secs = 5", "timeout_secs = 1"),
    )
    .unwrap();
    let a = sources(&["own-shop", "name-meta"]);
    let game_job = |n: u32| {
        let mut j = job.clone();
        j.source = (Source::Addon, format!("own-shop:{n}"));
        j
    };
    assert!(ask_all(&mut w, &job, &cfg, Some(&a), false).is_none());
    assert!(ask_all(&mut w, &job, &cfg, Some(&a), false).is_none());
    assert_eq!(asked("own-shop").lines().count(), 1, "that game: asked once this session");
    assert!(ask_all(&mut w, &game_job(8), &cfg, Some(&a), false).is_none());
    assert_eq!(asked("own-shop").lines().count(), 2, "another game is still asked");
    assert!(ask_all(&mut w, &game_job(9), &cfg, Some(&a), false).is_none());
    assert!(ask_all(&mut w, &game_job(10), &cfg, Some(&a), false).is_none());
    assert_eq!(asked("own-shop").lines().count(), 3, "after three in a row it rests");
    let lookup = Job { lookup: Some(LookupReq { token: 9, ..Default::default() }), ..job.clone() };
    let r = ask_all(&mut w, &lookup, &cfg, Some(&a), false).unwrap().unwrap();
    assert_eq!(asked("own-shop").lines().count(), 4, "a lookup the user asked for asks it");
    assert_eq!(r.meta.developer.as_deref(), Some("Name Dev"));
    assert_eq!(r.lookup, Some(9));
    crate::addons::metadata::forget_reach("own-shop");
    assert!(ask_all(&mut w, &game_job(10), &cfg, Some(&a), false).is_none());
    assert_eq!(asked("own-shop").lines().count(), 5, "asked again once it was updated or switched");

    // Describing its games but switched off, keeping its titles to itself: asked another time
    // (not marked done), so it answers once it is on again.
    clear();
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(false)).unwrap();
    let a = sources(&["name-meta"]);
    assert!(ask_all(&mut w, &job, &cfg, Some(&a), false).is_none());
    assert_eq!(asked("own-shop") + &asked("name-meta"), "");
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(true)).unwrap();

    // A library-only add-on that keeps its titles to itself: nothing looks them up, whether or
    // not it is switched on.
    clear();
    std::fs::write(
        addons_dir.join("own-shop/addon.toml"),
        own_toml(false).replace("\"library\", \"metadata\"", "\"library\""),
    )
    .unwrap();
    for enabled in [&["own-shop", "name-meta"][..], &["name-meta"][..]] {
        let a = sources(enabled);
        let r = ask_all(&mut w, &job, &cfg, Some(&a), false).unwrap().unwrap();
        assert_eq!(r.meta, Metadata::default(), "done, with nothing");
        assert!(ask_all(&mut w, &backfill, &cfg, Some(&a), true).unwrap().is_ok());
        assert_eq!(asked("own-shop") + &asked("name-meta"), "");
    }
    std::fs::write(addons_dir.join("own-shop/addon.toml"), own_toml(true)).unwrap();

    // Its add-on switched off: only the name search, as before contract 2.
    clear();
    let a = sources(&["name-meta"]);
    let r = ask_all(&mut w, &job, &cfg, Some(&a), false).unwrap().unwrap();
    assert_eq!(asked("own-shop"), "");
    assert_eq!(r.meta.developer.as_deref(), Some("Name Dev"));

    // A game of another source never asks an add-on by id.
    clear();
    let steamless = Job { source: (Source::Manual, String::new()), ..job.clone() };
    let a = sources(&["own-shop"]);
    assert!(ask_all(&mut w, &steamless, &cfg, Some(&a), false).unwrap().is_ok());
    assert!(!asked("own-shop").contains("\"own\":true"));
    // Nothing applies: no answer at all.
    assert!(ask_all(&mut w, &steamless, &cfg, None, false).is_none());
}

/// Rich descriptions are fetched only with their switch on, only for a game a store knows by
/// id, and the answer carries the store page's full description and nothing else (the game's
/// metadata and art stay as they are).
#[test]
fn rich_descriptions_are_fetched_only_when_switched_on() {
    let tmp = tempfile::tempdir().unwrap();
    let g = Game { id: 7, source: Source::Steam, source_id: "1245620".into(), ..Game::blank("ELDEN RING") };
    let job = Job::rich(&g).unwrap();
    assert!(!eligible(&job, &cfg(true, None)), "off by default");
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    assert!(eligible(&job, &on));
    assert!(!eligible(&job, &MetadataConfig { rich_descriptions: true, ..cfg(false, None) }), "Steam store off");
    let row_off = MetadataConfig { meta_sources_off: vec!["Steam".into()], ..on.clone() };
    assert!(!eligible(&job, &row_off), "Steam's metadata switched off");
    assert!(Job::rich(&Game { id: 8, source: Source::Gog, ..Game::blank("Other") }).is_none());

    let mut w =
        worker(FakeHttp::default().ok(&appdetails_route(1245620), fixture!("appdetails_1245620.json")), tmp.path());
    let r = w.process(&job, &on).unwrap();
    assert_eq!(r.rich.as_deref(), Some("# Long text\n\nignored when short_description exists"));
    assert_eq!((r.meta, r.art), (Metadata::default(), Art::default()));
    // No page for it: "" (stored, so it isn't asked again). Trouble: tried again later.
    w.http = FakeHttp::default().status(&appdetails_route(1245620), 404);
    assert_eq!(w.process(&job, &on).unwrap().rich.as_deref(), Some(""));
    w.http = FakeHttp::default().status(&appdetails_route(1245620), 429);
    assert!(w.process(&job, &on).is_err());
    w.http = FakeHttp::default().ok(&appdetails_route(1245620), b"null");
    assert!(w.process(&job, &on).is_err());
}

#[test]
fn appdetails_full_description() {
    let html = appdetails_html(fixture!("appdetails_1245620.json"), 1245620).unwrap();
    assert_eq!(html, "<h1>Long text</h1><p>ignored when short_description exists</p>");
    // No detailed description: the "about" text.
    let about = appdetails_html(fixture!("appdetails_about_only.json"), 440).unwrap();
    assert!(about.starts_with("<p><img src="), "{about}");
    assert_eq!(appdetails_html(fixture!("appdetails_fail.json"), 999999).as_deref(), Some(""));
    assert_eq!(appdetails_html(b"null", 1), None);
    // The converted text keeps nothing from an address that isn't Steam's.
    assert!(!rich::from_html(MetaSource::Steam, &about).contains("example.invalid"));
}

/// The game page's rich description: only with the switch on, never over the user's own
/// description or Wikipedia's, and one that arrives is stored and announced.
#[test]
fn rich_descriptions_show_only_when_switched_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(dir.path());
    let scanned = [ScannedGame::new(Source::Steam, "1245620", "ELDEN RING")];
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&scanned, &[Source::Steam]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    let fetched_at = st.db.fetched_at(id).unwrap();
    // (The Steam store is off in test states: nothing is asked online.)
    assert_eq!(st.rich_description(id), None);
    st.rich_answered(id, Some("## Rise\n\nText"));
    assert_eq!(st.rich.generation, 1);
    assert_eq!(st.rich_description(id), None, "switched off");
    st.config.metadata.rich_descriptions = true;
    assert_eq!(st.rich_description(id).as_deref(), Some("## Rise\n\nText"));
    assert_eq!(st.db.fetched_at(id).unwrap(), fetched_at, "the metadata's fetch time stays");
    st.rich_answered(id, Some(""));
    assert_eq!(st.rich_description(id), None, "the store has none");
    st.rich_answered(id, Some("Text"));
    st.library.update(id, |g| g.meta.wikipedia = Some("https://en.wikipedia.org/wiki/Elden_Ring".into()));
    assert_eq!(st.rich_description(id), None, "Wikipedia's text is shown");
    st.library.update(id, |g| {
        g.meta.wikipedia = None;
        g.edits.description = Some("Mine".into());
    });
    assert_eq!(st.rich_description(id), None, "the user's own text wins");
    // A description fetched over a month ago is shown, and asked for again (once).
    st.library.update(id, |g| g.edits.description = None);
    assert_eq!(st.rich_description(id).as_deref(), Some("Text"));
    assert!(!st.rich.asked.contains(&id), "fetched lately");
    let conn = rusqlite::Connection::open(st.paths.db_file()).unwrap();
    conn.execute("UPDATE games SET rich_desc_at = 1 WHERE id = ?1", [id]).unwrap();
    assert_eq!(st.rich_description(id).as_deref(), Some("Text"));
    assert!(st.rich.asked.contains(&id), "asked for again");
    // Download metadata… replaces what was fetched: the rich text is fetched again too, this
    // session (it was asked for once already).
    st.db.replace_fetched(id, &Art::default(), &Metadata::default()).unwrap();
    assert_eq!(st.rich_description(id), None, "not fetched yet");
    assert!(st.rich.asked.contains(&id));
    st.rich_answered(id, Some("Text"));
    let generation = st.rich.generation;
    let g = st.library.get(id).unwrap().clone();
    st.store_lookup(id, &FetchResult::empty(&Job::from_game(&g)));
    assert_eq!(st.db.rich_description(id).unwrap(), None);
    assert!(!st.rich.asked.contains(&id), "asked for again");
    assert!(st.rich.generation > generation, "the page lets go of the old text");
}

/// A rich description's pictures: downloaded once each from Steam's own hosts only, a refused
/// or broken one remembered (not asked for again at once), trouble on the server not.
#[test]
fn rich_description_pictures_are_downloaded_from_the_store_only() {
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";
    let html = format!(
        r#"<img src="{cdn}/a.jpg?t=1"><img src="{cdn}/a.jpg?t=2"><img src="http://{}/b.jpg">
        <img src="https://192.168.1.2/c.jpg"><img src="{cdn}/gone.png"><img src="{cdn}/page.png">
        <img src="{cdn}/busy.png"><img src="{cdn}/odd.avif">"#,
        &cdn["https://".len()..]
    );
    let body = serde_json::json!({ "1": { "success": true, "data": { "detailed_description": html } } }).to_string();
    let mut w = worker(
        FakeHttp::default()
            .ok(&appdetails_route(1), body.as_bytes())
            .ok(&format!("{cdn}/a.jpg?t=1"), JPEG)
            .status(&format!("{cdn}/gone.png"), 404)
            .ok(&format!("{cdn}/page.png"), b"<html>")
            .status(&format!("{cdn}/busy.png"), 503)
            .ok(&format!("{cdn}/odd.avif"), b"\0\0\0\x1cftypavif not really"),
        tmp.path(),
    );
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    let job = Job::rich(&g).unwrap();
    let md = w.process(&job, &on).unwrap().rich.unwrap();
    assert!(!md.contains("192.168") && !md.contains("http://"), "{md}");
    let asked: Vec<&str> = w.http.calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(
        asked[1..],
        [format!("{cdn}/a.jpg?t=1"), format!("{cdn}/gone.png"), format!("{cdn}/page.png"), format!("{cdn}/busy.png")],
        "each picture once, nothing after the server's trouble"
    );
    let dir = rich::media::dir(tmp.path());
    assert!(rich::media::picture(&dir, &format!("{cdn}/a.jpg")).is_some());
    for gone in ["gone.png", "page.png"] {
        assert!(!rich::media::wanted(&dir, &format!("{cdn}/{gone}")), "{gone} is remembered");
    }
    assert!(rich::media::wanted(&dir, &format!("{cdn}/busy.png")), "tried again next time");
    // Next time: the picture on disk and the failed ones aren't asked for again.
    w.http.calls.clear();
    w.http.routes.insert(format!("{cdn}/busy.png"), Ok((200, PNG.to_vec())));
    w.process(&job, &on).unwrap();
    let asked: Vec<&str> = w.http.calls.iter().map(|c| c.0.as_str()).collect();
    if crate::media::ffmpeg().is_some() {
        assert_eq!(asked[1..], [format!("{cdn}/busy.png"), format!("{cdn}/odd.avif")]);
        assert!(rich::media::failed_recently(&dir, &rich::media::cache_stem(&format!("{cdn}/odd.avif"))));
    } else {
        assert_eq!(asked[1..], [format!("{cdn}/busy.png")], "an AVIF waits for ffmpeg");
    }
    assert!(!rich::media::wanted(&dir, &format!("{cdn}/odd.avif")), "an AVIF that won't convert isn't asked again");
}

/// A rich description's clips are downloaded only where ffmpeg can play them, kept only when
/// they are video files, and never from another host.
#[test]
fn rich_description_clips_need_ffmpeg() {
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://video.akamai.steamstatic.com/store_trailers/1";
    let html = format!(
        r#"<video poster="{cdn}/p.jpg"><source src="{cdn}/a.webm?t=1"></video>
        <video><source src="{cdn}/b.mp4"></video><video><source src="https://example.com/c.webm"></video>"#
    );
    let body = serde_json::json!({ "1": { "success": true, "data": { "detailed_description": html } } }).to_string();
    let mut w = worker(
        FakeHttp::default()
            .ok(&appdetails_route(1), body.as_bytes())
            .ok(&format!("{cdn}/p.jpg"), JPEG)
            .ok(&format!("{cdn}/a.webm?t=1"), &[0x1A, 0x45, 0xDF, 0xA3, 0, 0])
            .ok(&format!("{cdn}/b.mp4"), b"<html>"),
        tmp.path(),
    );
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    let md = w.process(&Job::rich(&g).unwrap(), &on).unwrap().rich.unwrap();
    assert!(!md.contains("example.com"), "{md}");
    let asked: Vec<&str> = w.http.calls.iter().map(|c| c.0.as_str()).collect();
    let dir = rich::media::dir(tmp.path());
    if rich::media::clips_wanted() {
        assert_eq!(asked[1..], [format!("{cdn}/p.jpg"), format!("{cdn}/a.webm?t=1"), format!("{cdn}/b.mp4")]);
        assert!(rich::media::clip(&dir, &format!("{cdn}/a.webm")).is_some());
        assert!(!rich::media::clip_wanted(&dir, &format!("{cdn}/b.mp4")), "not a video: remembered");
    } else {
        assert_eq!(asked[1..], [format!("{cdn}/p.jpg")], "no ffmpeg: the still only");
    }
}

/// A picture larger than the download cap is not kept, is remembered like a refused one (it is
/// still that large next time), and doesn't stop the pictures after it.
#[test]
fn rich_description_pictures_over_the_cap_are_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";
    let html = format!(r#"<img src="{cdn}/huge.png"><img src="{cdn}/a.jpg">"#);
    let body = serde_json::json!({ "1": { "success": true, "data": { "detailed_description": html } } }).to_string();
    let mut huge = PNG.to_vec();
    huge.resize(MAX_IMAGE_BYTES as usize + 1, 0);
    let mut w = worker(
        FakeHttp::default()
            .ok(&appdetails_route(1), body.as_bytes())
            .ok(&format!("{cdn}/huge.png"), &huge)
            .ok(&format!("{cdn}/a.jpg"), JPEG),
        tmp.path(),
    );
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    let job = Job::rich(&g).unwrap();
    w.process(&job, &on).unwrap();
    let dir = rich::media::dir(tmp.path());
    assert!(rich::media::picture(&dir, &format!("{cdn}/huge.png")).is_none());
    assert!(!rich::media::wanted(&dir, &format!("{cdn}/huge.png")), "remembered");
    assert!(rich::media::picture(&dir, &format!("{cdn}/a.jpg")).is_some(), "the next one still comes");
    w.http.calls.clear();
    w.process(&job, &on).unwrap();
    assert_eq!(w.http.calls.len(), 1, "only the description: {:?}", w.http.calls);
}

/// A description's picture is followed through a redirect only to where the description itself
/// may point: https on the store's hosts. A redirect elsewhere is not followed and remembered.
#[test]
fn rich_description_redirects_stay_on_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";
    let html =
        format!(r#"<img src="{cdn}/a.jpg"><img src="{cdn}/b.jpg"><img src="{cdn}/c.jpg"><img src="{cdn}/d.jpg">"#);
    let body = serde_json::json!({ "1": { "success": true, "data": { "detailed_description": html } } }).to_string();
    let mut w = worker(
        FakeHttp::default()
            .ok(&appdetails_route(1), body.as_bytes())
            .redirect(&format!("{cdn}/a.jpg"), "https://192.168.1.2/a.jpg")
            .redirect(&format!("{cdn}/b.jpg"), "http://shared.akamai.steamstatic.com/b.jpg")
            .redirect(&format!("{cdn}/c.jpg"), "/store_item_assets/c2.jpg")
            .ok("https://shared.akamai.steamstatic.com/store_item_assets/c2.jpg", JPEG)
            .redirect(&format!("{cdn}/d.jpg"), &format!("{cdn}/d.jpg")),
        tmp.path(),
    );
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    w.process(&Job::rich(&g).unwrap(), &on).unwrap();
    let asked: Vec<&str> = w.http.calls.iter().map(|c| c.0.as_str()).collect();
    assert!(!asked.iter().any(|u| u.contains("192.168") || u.starts_with("http:")), "{asked:?}");
    let dir = rich::media::dir(tmp.path());
    for (name, kept) in [("a", false), ("b", false), ("c", true), ("d", false)] {
        assert_eq!(rich::media::picture(&dir, &format!("{cdn}/{name}.jpg")).is_some(), kept, "{name}");
        assert!(!rich::media::wanted(&dir, &format!("{cdn}/{name}.jpg")), "{name} isn't asked for again");
    }
    assert_eq!(asked.iter().filter(|u| u.ends_with("/d.jpg")).count(), 4, "a redirect loop ends");
}

/// The real client's `get_once` hands a redirect back instead of following it.
#[test]
fn get_once_never_follows_a_redirect() {
    use std::io::{Read, Write};
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let to = format!("http://{}/elsewhere", other.local_addr().unwrap());
    let first = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/start", first.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut s, _) = first.accept().unwrap();
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf);
        let answer = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        s.write_all(answer.as_bytes()).unwrap();
    });
    let (r, location) = worker::UreqHttp::new().get_once(&url, 1024).unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 302);
    assert!(location.is_some_and(|l| l.ends_with("/elsewhere")));
    assert!(other.accept().is_err(), "the other host was never asked");
}

/// One description's pictures take at most their share of the folder: the downloads stop once
/// it is reached.
#[test]
fn rich_description_media_have_a_share_of_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";
    let html: String = (0..4).map(|i| format!(r#"<img src="{cdn}/{i}.png">"#)).collect();
    let body = serde_json::json!({ "1": { "success": true, "data": { "detailed_description": html } } }).to_string();
    let mut big = PNG.to_vec();
    big.resize((rich::media::PER_DESCRIPTION / 3 + 1) as usize, 0);
    let mut http = FakeHttp::default().ok(&appdetails_route(1), body.as_bytes());
    for i in 0..4 {
        http = http.ok(&format!("{cdn}/{i}.png"), &big);
    }
    let mut w = worker(http, tmp.path());
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let on = MetadataConfig { rich_descriptions: true, ..cfg(true, None) };
    w.process(&Job::rich(&g).unwrap(), &on).unwrap();
    let dir = rich::media::dir(tmp.path());
    let got: Vec<bool> = (0..4).map(|i| rich::media::picture(&dir, &format!("{cdn}/{i}.png")).is_some()).collect();
    assert_eq!(got, [true, true, true, false]);
}

/// With rich descriptions off, their pictures and clips leave the disk; the stored text stays,
/// and switched on again the page fetches the pictures again.
#[test]
fn rich_description_pictures_go_when_switched_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = crate::app::AppState::for_test(dir.path());
    st.config.metadata.rich_descriptions = true;
    let desc = rich::media::dir(&st.paths.art_dir());
    std::fs::create_dir_all(&desc).unwrap();
    std::fs::write(desc.join("0123456789abcdef.png"), b"x").unwrap();
    st.rich.asked.insert(7);
    st.rich_prune();
    assert!(desc.exists(), "kept while on");
    st.config.metadata.rich_descriptions = false;
    let generation = st.rich.generation;
    st.rich_prune();
    assert!(!desc.exists());
    assert!(st.rich.asked.is_empty() && st.rich.generation > generation, "asked again once on");
    st.rich_prune();
    assert!(!desc.exists(), "nothing there: nothing to do");
}

/// A store clip of a game without a short loop is the init segment and 30 s of chunks of the
/// trailer's ~720p variant after its opening, joined into one file in the clips folder; asked
/// once, and never from another host.
#[test]
fn a_store_clip_is_a_part_of_the_trailer() {
    let tmp = tempfile::tempdir().unwrap();
    let base = "https://video.akamai.steamstatic.com/store_trailers/1/2/abc/3";
    let master = format!("{base}/hls_264_master.m3u8?t=9");
    let body = serde_json::json!({ "1": { "success": true, "data": { "movies": [
        { "id": 5, "highlight": true, "hls_h264": master }
    ] } } })
    .to_string();
    let master_text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=5800000,RESOLUTION=1920x1080\nhls_264_0_video.m3u8\n\
                       #EXT-X-STREAM-INF:BANDWIDTH=2600000,RESOLUTION=1280x720\nhls_264_1_video.m3u8\n";
    let mut media = "#EXTM3U\n#EXT-X-MAP:URI=\"dash_h264/init.m4s\"\n".to_string();
    for i in 1..=12 {
        media.push_str(&format!("#EXTINF:3,\ndash_h264/c{i}.m4s\n"));
    }
    media.push_str("#EXT-X-ENDLIST\n");
    let init = b"\0\0\0\x18ftypiso6\0\0\0\0iso6mp41";
    let mut http = FakeHttp::default()
        .ok(&appdetails_route(1), body.as_bytes())
        .ok(&master, master_text.as_bytes())
        .ok(&format!("{base}/hls_264_1_video.m3u8"), media.as_bytes())
        .ok(&format!("{base}/dash_h264/init.m4s"), init);
    for i in 1..=12 {
        http = http.ok(&format!("{base}/dash_h264/c{i}.m4s"), format!("<chunk {i}>").as_bytes());
    }
    let mut w = worker(http, tmp.path());
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let job = Job::store_clip(&g).unwrap();
    let on = MetadataConfig { store_clips: true, ..cfg(true, None) };
    let got = w.process(&job, &on).unwrap().art.video.expect("a clip");
    assert_eq!(got, crate::art::video::clips_dir(tmp.path()).join("steam-1.mp4"));
    let mut want = init.to_vec();
    for i in 4..=12 {
        want.extend_from_slice(format!("<chunk {i}>").as_bytes());
    }
    assert_eq!(std::fs::read(&got).unwrap(), want, "the init segment and the chunks after the first 9 s");
    assert!(!w.http.calls.iter().any(|c| c.0.contains("hls_264_0") || c.0.ends_with("/c1.m4s")));
    // Asked again: the copy on disk, no download.
    let asked = w.http.calls.len();
    assert_eq!(w.process(&job, &on).unwrap().art.video, Some(got));
    assert_eq!(w.http.calls.len(), asked);
}

/// A game without a trailer, or one whose playlist points off the store's hosts, gets no clip
/// and isn't asked again for a while.
#[test]
fn no_store_clip_without_a_trailer_from_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let job = Job::store_clip(&g).unwrap();
    let on = MetadataConfig { store_clips: true, ..cfg(true, None) };
    let none = serde_json::json!({ "1": { "success": true, "data": { "name": "Game" } } }).to_string();
    let mut w = worker(FakeHttp::default().ok(&appdetails_route(1), none.as_bytes()), tmp.path());
    assert_eq!(w.process(&job, &on).unwrap().art.video, None);
    assert_eq!(w.process(&job, &on).unwrap().art.video, None);
    assert_eq!(w.http.calls.len(), 1, "remembered");
    let away = serde_json::json!({ "2": { "success": true, "data": { "movies": [
        { "hls_h264": "https://example.com/hls_264_master.m3u8" }
    ] } } })
    .to_string();
    let g2 = Game { id: 2, source: Source::Steam, source_id: "2".into(), ..Game::blank("Other") };
    let mut w = worker(FakeHttp::default().ok(&appdetails_route(2), away.as_bytes()), tmp.path());
    assert_eq!(w.process(&Job::store_clip(&g2).unwrap(), &on).unwrap().art.video, None);
    assert!(!w.http.calls.iter().any(|c| c.0.contains("example.com")));
}

/// The store's short loop is taken first by default, as it is; preferring the trailer (and
/// asking again) replaces it with a part of the trailer.
#[test]
fn the_short_loop_comes_first_unless_the_trailer_is_preferred() {
    use crate::config::StoreClipPrefer;
    let tmp = tempfile::tempdir().unwrap();
    let cdn = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/extras";
    let base = "https://video.akamai.steamstatic.com/store_trailers/1/2/abc/3";
    let master = format!("{base}/hls_264_master.m3u8");
    let html = format!(r#"<p>Hi</p><video><source src="{cdn}/loop.webm?t=1" type="video/webm"></video>"#);
    let body = serde_json::json!({ "1": { "success": true, "data": {
        "detailed_description": html, "movies": [ { "hls_h264": master } ] } } })
    .to_string();
    let webm = b"\x1a\x45\xdf\xa3 a loop";
    let media = "#EXTM3U\n#EXT-X-MAP:URI=\"init.m4s\"\n#EXTINF:3,\nc1.m4s\n#EXT-X-ENDLIST\n";
    let init = b"\0\0\0\x18ftypiso6\0\0\0\0iso6mp41";
    let http = FakeHttp::default()
        .ok(&appdetails_route(1), body.as_bytes())
        .ok(&format!("{cdn}/loop.webm?t=1"), webm)
        .ok(&master, b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2600000\nv.m3u8\n")
        .ok(&format!("{base}/v.m3u8"), media.as_bytes())
        .ok(&format!("{base}/init.m4s"), init)
        .ok(&format!("{base}/c1.m4s"), b"<chunk>");
    let mut w = worker(http, tmp.path());
    let g = Game { id: 1, source: Source::Steam, source_id: "1".into(), ..Game::blank("Game") };
    let job = Job::store_clip(&g).unwrap();
    let on = MetadataConfig { store_clips: true, ..cfg(true, None) };
    let clips = crate::art::video::clips_dir(tmp.path());
    let looped = w.process(&job, &on).unwrap().art.video.expect("the loop");
    assert_eq!(looped, clips.join("steam-1-loop.webm"));
    assert_eq!(std::fs::read(&looped).unwrap(), webm);
    assert!(!w.http.calls.iter().any(|c| c.0.contains("m3u8")), "the trailer isn't asked");
    // The trailer preferred: the loop on disk is kept until the trailer is in.
    let trailer = MetadataConfig { store_clip_prefer: StoreClipPrefer::Trailer, ..on.clone() };
    let got = w.process(&job, &trailer).unwrap().art.video.expect("the trailer");
    assert_eq!(got, clips.join("steam-1.mp4"));
    assert!(!looped.exists(), "the loop it replaces is gone");
    // The loop preferred again with the trailer on disk and the loop failing: the trailer stays.
    let mut w = worker(FakeHttp::default().net_err(&appdetails_route(1)), tmp.path());
    assert!(w.process(&job, &on).is_err(), "the store out of reach is tried again later");
    assert!(got.exists());
}
