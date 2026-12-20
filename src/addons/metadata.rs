//! Reply field mapping shared by the scanner and metadata look-ups, and the metadata look-up
//! through enabled metadata add-ons (`search` then `fetch`).
//!
//! `MetadataFetcher`'s worker calls [`lookup`] for a game after the built-in sources, fills the
//! missing `Metadata` fields and downloads `ArtRefs::urls` like its other art.

use super::AddonManager;
use crate::config::AddonsConfig;
use crate::model::{Art, GameLink, Metadata};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Art named by a reply: local files that exist, and http(s) URLs (left for a downloader).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtRefs {
    pub local: Art,
    pub urls: ArtUrls,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtUrls {
    pub cover: Option<String>,
    pub hero: Option<String>,
    pub logo: Option<String>,
    pub icon: Option<String>,
    pub banner: Option<String>,
}

pub fn str_field(v: &Value, key: &str, max: usize) -> Option<String> {
    let s = v.get(key)?.as_str()?.trim();
    (!s.is_empty()).then(|| super::run::clip(s, max))
}

pub fn u64_field(v: &Value, key: &str) -> Option<u64> {
    let x = v.get(key)?;
    x.as_u64()
        .or_else(|| x.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
        .or_else(|| x.as_str()?.trim().parse().ok())
}

pub fn i64_field(v: &Value, key: &str) -> Option<i64> {
    let x = v.get(key)?;
    x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)).or_else(|| x.as_str()?.trim().parse().ok())
}

/// A list of short strings (`genres`, `tags`): trimmed, empty ones dropped, each clipped to
/// `max_len`, the first `max_count` kept, case-insensitive doubles dropped.
fn str_list(v: &Value, key: &str, max_count: usize, max_len: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for x in v.get(key).and_then(|g| g.as_array()).into_iter().flatten() {
        let Some(s) = x.as_str().map(str::trim).filter(|s| !s.is_empty() && !s.chars().any(char::is_control)) else {
            continue;
        };
        let s = super::run::clip(s, max_len);
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
            out.push(s);
        }
        if out.len() == max_count {
            break;
        }
    }
    out
}

/// An https address (http is accepted and kept as given), without spaces or control characters.
fn web_url(s: &str) -> Option<String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
        && s.len() > 8
        && s.len() <= 2000
        && !s.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| s.to_string())
}

/// A release date as `"YYYY-MM-DD"` or `"YYYY-MM"`: (the full date when given, the year).
fn release(v: &Value) -> (Option<String>, Option<i32>) {
    let Some(s) = v.get("release_date").and_then(|d| d.as_str()).map(str::trim) else {
        return (None, None);
    };
    let parts: Vec<&str> = s.split('-').collect();
    let num = |p: &str, len: usize| {
        (p.len() == len && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u32>().ok()).flatten()
    };
    let year = parts.first().and_then(|p| num(p, 4)).filter(|y| (1950..=2200).contains(y)).map(|y| y as i32);
    let month = parts.get(1).and_then(|p| num(p, 2)).filter(|m| (1..=12).contains(m));
    let (Some(year), Some(_)) = (year, month) else { return (None, None) };
    match parts.len() {
        2 => (None, Some(year)),
        3 if parts[2].len() == 2 && num(parts[2], 2).is_some_and(|d| (1..=31).contains(&d)) => {
            (Some(s.to_string()), Some(year))
        }
        _ => (None, None),
    }
}

/// A `time_to_beat` of a `list` entry or a `fetch` reply: `{"main", "extra", "complete"}` in
/// hours (numbers, or numbers in strings; any may be left out), and an optional `source` to
/// credit ("HowLongToBeat"). Times out of range drop only themselves; none left is no time.
fn time_to_beat(v: &Value) -> Option<crate::model::TimeToBeat> {
    let t = v.get("time_to_beat")?;
    let secs = |k: &str| {
        let x = t.get(k)?;
        let h = x.as_f64().or_else(|| x.as_str()?.trim().parse::<f64>().ok())?;
        (h.is_finite() && h > 0.0).then(|| (h * 3600.0).round().min(u64::MAX as f64) as u64)
    };
    let mut out = crate::model::TimeToBeat::checked(secs("main"), secs("extra"), secs("complete"))?;
    out.source = str_field(t, "source", 40).filter(|s| creditable(s));
    Some(out)
}

/// A source an add-on's time to beat may be credited to: plain text, and never IGDB (whose
/// credit links to the game's IGDB page: only Lodestar's own IGDB lookup earns it).
fn creditable(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control) && !s.eq_ignore_ascii_case("igdb")
}

/// Credit an add-on's time to beat that names no source to the add-on itself.
pub fn credit(meta: &mut Metadata, addon_name: &str) {
    if let Some(t) = meta.time_to_beat.as_mut().filter(|t| t.source.is_none()) {
        t.source = Some(super::run::clip(addon_name.trim(), 40)).filter(|s| creditable(s));
    }
}

/// Metadata fields of a `list` entry or a `fetch` reply. The contract 2 fields (`tags`,
/// `release_date`, `series`, `store_url`, `links`, `extra`, `age_rating`, `can_install`) are read
/// for every add-on: a contract 1 add-on doesn't send them, and unknown fields were always ignored.
pub fn meta_from(v: &Value) -> Metadata {
    let (release_date, date_year) = release(v);
    let links = v
        .get("links")
        .and_then(|l| l.as_array())
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let name = str_field(l, "label", 60)?;
            let url = web_url(l.get("url")?.as_str()?)?;
            Some(GameLink { name, url })
        })
        .take(8)
        .collect();
    let extra = v
        .get("extra")
        .and_then(|e| e.as_object())
        .into_iter()
        .flatten()
        .filter(|(k, _)| {
            !k.is_empty() && k.len() <= 32 && k.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        })
        .filter_map(|(k, x)| {
            let s = x.as_str().map(str::trim).filter(|s| !s.is_empty() && !s.chars().any(char::is_control))?;
            Some((k.clone(), super::run::clip(s, 200)))
        })
        .take(32)
        .collect();
    Metadata {
        description: str_field(v, "description", 20_000),
        developer: str_field(v, "developer", 200),
        publisher: str_field(v, "publisher", 200),
        genres: str_list(v, "genres", 32, 64),
        release_year: i64_field(v, "release_year")
            .filter(|y| (1950..=2200).contains(y))
            .map(|y| y as i32)
            .or(date_year),
        release_date,
        series: str_field(v, "series", 200),
        tags: str_list(v, "tags", 64, 64),
        store_url: v.get("store_url").and_then(|u| u.as_str()).and_then(web_url),
        links,
        extra,
        age_rating: str_field(v, "age_rating", 40),
        can_install: v.get("can_install").and_then(|c| c.as_bool()),
        time_to_beat: time_to_beat(v),
        ..Default::default()
    }
}

/// The links of an add-on game's store: "<label> page" for its `store_url`, then its `links`
/// (other games: none). Shown first among the game's automatic links.
pub fn store_links(g: &crate::model::Game) -> Vec<GameLink> {
    let mut v = vec![];
    if let Some(url) = &g.meta.store_url {
        let label = super::source_label(g).unwrap_or("Store");
        v.push(GameLink { name: format!("{label} page"), url: url.clone() });
    }
    for l in &g.meta.links {
        if !v.iter().any(|o| o.url == l.url) {
            v.push(l.clone());
        }
    }
    v
}

/// `cover` / `hero` / `logo` / `icon` / `banner` of a reply. Paths may be absolute, `file://` or
/// relative to the add-on folder; only files that exist are kept.
pub fn art_from(v: &Value, addon_dir: &Path) -> ArtRefs {
    let mut out = ArtRefs::default();
    let slots: [(&str, &mut Option<PathBuf>, &mut Option<String>); 5] = [
        ("cover", &mut out.local.cover, &mut out.urls.cover),
        ("hero", &mut out.local.hero, &mut out.urls.hero),
        ("logo", &mut out.local.logo, &mut out.urls.logo),
        ("icon", &mut out.local.icon, &mut out.urls.icon),
        ("banner", &mut out.local.banner, &mut out.urls.banner),
    ];
    for (key, local, url) in slots {
        let Some(s) = v.get(key).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if s.starts_with("https://") || s.starts_with("http://") {
            *url = Some(s.to_string());
            continue;
        }
        let p = s.strip_prefix("file://").unwrap_or(s);
        let p = if p.starts_with('/') { PathBuf::from(p) } else { addon_dir.join(p) };
        *local = crate::scan::util::file_if_exists(&p);
    }
    out
}

/// A metadata add-on's answer for one game.
#[derive(Clone, Debug, Default)]
pub struct AddonMetadata {
    pub addon: String,
    pub meta: Metadata,
    pub art: ArtRefs,
}

/// Why a game's own add-on gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnError {
    /// It ran out of time (or is resting after doing so several times in a row): the game is asked
    /// again another time.
    Unreachable,
    /// It answered with an error (or failed to start): see `metadata::ask_all`.
    Failed,
}

/// How a game's own add-on has been answering by id this session.
#[derive(Default)]
struct Reach {
    /// Its games that ran out of time: not asked again this session (asked again next time).
    timed_out: std::collections::BTreeSet<String>,
    /// Time-outs in a row; after `REST_AFTER` the add-on rests a while.
    in_a_row: u32,
    resting_until: Option<std::time::Instant>,
}

const REST_AFTER: u32 = 3;
const REST: std::time::Duration = std::time::Duration::from_secs(600);

static REACH: parking_lot::Mutex<std::collections::BTreeMap<String, Reach>> =
    parking_lot::Mutex::new(std::collections::BTreeMap::new());

/// Forget how add-on `addon` answered (it was installed, updated, removed or switched).
pub fn forget_reach(addon: &str) {
    REACH.lock().remove(addon);
}

/// A game's own add-on asked for it by its own id: `fetch {"id": <game id>, "name", "own": true}`
/// (contract 2). Ok(None) when it knows nothing. Failures are logged and kept as its last error.
/// A game whose `fetch` ran out of time isn't asked again this session, and an add-on that ran out
/// of time for several games in a row rests a few minutes, so one slow game or a stuck add-on
/// can't hold up the others; a lookup the user asked for (`user_asked`) always asks. Blocks (up to
/// the add-on's timeout): worker thread only.
pub fn fetch_own(
    mgr: &AddonManager,
    cfg: &AddonsConfig,
    addon: &str,
    game_id: &str,
    name: &str,
    user_asked: bool,
) -> Result<Option<AddonMetadata>, OwnError> {
    if !user_asked
        && REACH.lock().get(addon).is_some_and(|r| {
            r.timed_out.contains(game_id) || r.resting_until.is_some_and(|t| std::time::Instant::now() < t)
        })
    {
        return Err(OwnError::Unreachable);
    }
    let info = mgr.get(addon).ok_or(OwnError::Failed)?;
    let res = mgr.call(addon, "fetch", serde_json::json!({ "id": game_id, "name": name, "own": true }), cfg);
    let found = {
        let mut reach = REACH.lock();
        let r = reach.entry(addon.to_string()).or_default();
        match res {
            Ok(v) => {
                r.in_a_row = 0;
                v
            }
            Err(e) if e.downcast_ref::<super::run::Unreachable>().is_some() => {
                r.timed_out.insert(game_id.to_string());
                r.in_a_row += 1;
                if r.in_a_row >= REST_AFTER {
                    r.in_a_row = 0;
                    r.resting_until = Some(std::time::Instant::now() + REST);
                }
                return Err(OwnError::Unreachable);
            }
            Err(_) => return Err(OwnError::Failed),
        }
    };
    let mut meta = meta_from(&found);
    credit(&mut meta, &info.manifest.name);
    let art = art_from(&found, &info.dir);
    Ok((meta != Metadata::default() || art != ArtRefs::default()).then(|| AddonMetadata {
        addon: addon.to_string(),
        meta,
        art,
    }))
}

/// The add-on an add-on game belongs to, as far as its metadata goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSource {
    pub addon: String,
    pub game: String,
    /// May other sources look the game up by its title (`fill_missing_by_name`)? The add-on's
    /// wish holds whether or not it describes its games itself or is switched on.
    pub by_name: bool,
    /// It describes its own games (`metadata` capability), on or off.
    pub describes: bool,
    /// … and it is switched on and valid: it is asked first.
    pub answers: bool,
}

/// The installed add-on a game belongs to (None: not an add-on game, or its add-on is gone).
pub fn own_source(
    mgr: &AddonManager,
    cfg: &AddonsConfig,
    source: crate::model::Source,
    source_id: &str,
) -> Option<OwnSource> {
    if source != crate::model::Source::Addon {
        return None;
    }
    let (addon, game) = super::split_source_id(source_id)?;
    let info = mgr.get(addon)?;
    Some(OwnSource {
        addon: addon.to_string(),
        game: game.to_string(),
        by_name: info.manifest.library.fill_missing_by_name,
        describes: info.manifest.has(super::manifest::CAP_METADATA),
        answers: info.is_usable() && super::is_enabled(addon, cfg) && info.manifest.has(super::manifest::CAP_METADATA),
    })
}

/// Ask the enabled metadata add-ons (in name order) about `name`: `search`, pick the best result,
/// `fetch` it. The first add-on with an answer wins; failures are logged (and kept as the add-on's
/// `last_error`) and the next one is asked. Blocks (each call up to its timeout): worker thread only.
/// `skip`: an add-on not to ask (the game's own, already asked by id).
pub fn lookup(
    mgr: &AddonManager,
    cfg: &AddonsConfig,
    name: &str,
    year: Option<i32>,
    skip: Option<&str>,
) -> Option<AddonMetadata> {
    for info in mgr.enabled_with(super::manifest::CAP_METADATA, cfg) {
        if skip == Some(info.manifest.id.as_str()) {
            continue;
        }
        let id = &info.manifest.id;
        let Ok(reply) = mgr.call(id, "search", serde_json::json!({ "name": name, "year": year }), cfg) else {
            continue;
        };
        let results = reply.get("results").and_then(|r| r.as_array()).cloned().unwrap_or_default();
        // Automatic fills take only a result with the game's own name: a wrong game's details
        // would be worse than none (the user can still edit the game by hand).
        let named: Vec<Value> = results.into_iter().filter(|r| same_name(r, name)).collect();
        let Some(best) = best_match(&named, name, year) else {
            continue;
        };
        let Ok(found) = mgr.call(id, "fetch", serde_json::json!({ "id": best, "name": name }), cfg) else {
            continue;
        };
        let mut meta = meta_from(&found);
        credit(&mut meta, &info.manifest.name);
        return Some(AddonMetadata { addon: id.clone(), meta, art: art_from(&found, &info.dir) });
    }
    None
}

/// The result's `name` equals `name`, ignoring case and punctuation.
fn same_name(r: &Value, name: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    r.get("name").and_then(|n| n.as_str()).is_some_and(|n| norm(n) == norm(name))
}

/// Result id whose name matches best: exact (normalised) name and year, exact name, else the first.
pub fn best_match(results: &[Value], name: &str, year: Option<i32>) -> Option<String> {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let want = norm(name);
    let id_of = |r: &Value| -> Option<String> {
        match r.get("id")? {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let named = |r: &&Value| r.get("name").and_then(|n| n.as_str()).is_some_and(|n| norm(n) == want);
    let year_ok = |r: &&Value| year.is_some() && i64_field(r, "year") == year.map(i64::from);
    results
        .iter()
        .filter(named)
        .find(year_ok)
        .or_else(|| results.iter().find(named))
        .or_else(|| results.first())
        .and_then(id_of)
}
