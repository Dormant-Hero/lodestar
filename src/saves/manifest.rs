//! Ludusavi's save-location list (github.com/mtkennerly/ludusavi-manifest, MIT; compiled from
//! PCGamingWiki): where ~22 000 games keep their saves.
//!
//! Traffic stays small: the list is fetched only while save backups are on, at most once every
//! [`CHECK_EVERY`] (or when the player presses "Check now"), always as a conditional request
//! (`If-None-Match` with the last ETag: GitHub answers 304 with no body when nothing changed),
//! gzip-compressed, never per game, and never in screenshot runs (`net::check_allowed`). A failed
//! check waits a day before the next try.
//!
//! The 18 MB YAML is read event by event once per download, and only what backups use (the games
//! with save paths, their ids, install folder names and aliases) is kept in a compact JSON cache,
//! which the backup thread loads when it needs it.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use yaml_rust2::parser::{Event, EventReceiver, Parser};

pub const URL: &str =
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/manifest.yaml";
/// The list is asked about at most this often.
pub const CHECK_EVERY: i64 = 7 * 24 * 3600;
/// After a failed check, the next try waits this long.
const RETRY_AFTER: i64 = 24 * 3600;
const MAX_BYTES: u64 = 128 * 1024 * 1024;

/// One path of a game's saves, as the list writes it (`<winAppData>/Game/*.sav`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    /// "save", "config".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// When it applies (any one is enough; none = always).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<When>,
}

impl FileEntry {
    /// It holds progress, not only settings.
    pub fn is_save(&self) -> bool {
        self.tags.is_empty() || self.tags.iter().any(|t| t == "save")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct When {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
}

/// A game of the list that has save paths.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub files: Vec<FileEntry>,
    /// Folder names under a store's library (`<game>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub install_dirs: Vec<String>,
    /// Steam app ids (`steam.id` and `id.steamExtra`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steam: Vec<u64>,
    /// The game's own one of them (`steam.id`): the others may be of a demo or another edition,
    /// which has saves of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_main: Option<u64>,
    /// GOG ids (`gog.id` and `id.gogExtra`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gog: Vec<u64>,
    /// Steam Cloud keeps its saves too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steam_cloud: bool,
    /// The stores whose cloud keeps its saves (the list's names: steam, gog, epic, origin,
    /// uplay …). Lists cached before this was read have only [`Entry::steam_cloud`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cloud: Vec<String>,
    /// Keys of the Windows registry the game keeps its progress in (not those with only settings).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registry: Vec<FileEntry>,
}

impl Entry {
    /// The numbers a store files its saves under: its own Steam id, and those its paths in a store's
    /// folder name (`<root>/savegames/<storeUserId>/<number>`).
    pub fn numbers(&self) -> impl Iterator<Item = u64> + '_ {
        let in_path = |f: &FileEntry| {
            let after = f.path.strip_prefix("<root>")?.split_once("<storeUserId>/")?.1;
            let n = after.split(['/', '\\']).next().filter(|n| !n.starts_with('0'))?;
            n.bytes().all(|b| b.is_ascii_digit()).then(|| n.parse().ok())?
        };
        self.steam_main.into_iter().chain(self.files.iter().filter_map(in_path))
    }

    /// Whether the cloud of one of `stores` (the list's names) keeps its saves: that store.
    pub fn cloud_of(&self, stores: &[&str]) -> Option<&'static str> {
        let has = |s: &str| self.cloud.iter().any(|c| c == s) || (s == "steam" && self.steam_cloud);
        stores.iter().find(|s| has(s)).map(|s| CLOUDS.iter().find(|c| c == &s).copied().unwrap_or("other"))
    }
}

/// The stores with a cloud the list names.
const CLOUDS: &[&str] = &["steam", "gog", "gogGalaxy", "epic", "legendary", "origin", "ea", "uplay", "prime"];

/// The cache's format: lists cached in an older one are fetched again in full, once.
pub const FORMAT: u32 = 4;

/// The compact cache.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub games: Vec<Entry>,
    /// (alias, the title it stands for).
    #[serde(default)]
    pub aliases: Vec<(String, String)>,
    /// Games without save paths that keep their progress in the Windows registry (no `files`).
    /// Apart from `games`, so none of them is ever taken for a game whose files are known.
    #[serde(default)]
    pub registry_only: Vec<Entry>,
    /// The Steam ids of the games kept in neither (no save path is known): another game's number
    /// that is one of these isn't its alone.
    #[serde(default)]
    pub other_ids: Vec<u64>,
}

/// The list in memory, with lookups.
#[derive(Default)]
pub struct Manifest {
    pub data: Data,
    files: Index,
    registry_only: Index,
    other_ids: HashSet<u64>,
}

/// Where each game is in a list of them.
#[derive(Default)]
struct Index {
    by_steam: HashMap<u64, usize>,
    by_gog: HashMap<u64, usize>,
    by_name: HashMap<String, usize>,
    /// Each number of a game (all its Steam ids, and [`Entry::numbers`]), with the only game it is
    /// of (None: of several).
    by_number: HashMap<u64, Option<usize>>,
}

impl Index {
    fn new(games: &[Entry], aliases: &[(String, String)]) -> Index {
        let mut m = Index::default();
        for (i, g) in games.iter().enumerate() {
            for id in &g.steam {
                m.by_steam.entry(*id).or_insert(i);
            }
            for id in &g.gog {
                m.by_gog.entry(*id).or_insert(i);
            }
            m.by_name.entry(fold(&g.name)).or_insert(i);
            for n in g.steam.iter().copied().chain(g.numbers()) {
                m.by_number.entry(n).and_modify(|of| *of = of.filter(|of| *of == i)).or_insert(Some(i));
            }
        }
        for (alias, target) in aliases {
            if let Some(&i) = m.by_name.get(&fold(target)) {
                m.by_name.entry(fold(alias)).or_insert(i);
            }
        }
        m
    }

    /// By Steam id, else GOG id, else by name (case, punctuation and ™ ignored).
    fn find(&self, steam: Option<u64>, gog: Option<u64>, names: &[&str]) -> Option<(usize, Match)> {
        steam
            .and_then(|id| self.by_steam.get(&id))
            .map(|i| (*i, Match::SteamId))
            .or_else(|| gog.and_then(|id| self.by_gog.get(&id)).map(|i| (*i, Match::GogId)))
            .or_else(|| names.iter().filter_map(|n| self.by_name.get(&fold(n))).next().map(|i| (*i, Match::Title)))
    }
}

/// Smaller numbers say nothing as a folder's name.
pub const SHORTEST_NUMBER: u64 = 10_000;

impl Manifest {
    pub fn new(data: Data) -> Manifest {
        let files = Index::new(&data.games, &data.aliases);
        let registry_only = Index::new(&data.registry_only, &data.aliases);
        let other_ids = data.other_ids.iter().copied().collect();
        Manifest { data, files, registry_only, other_ids }
    }

    /// The numbers of `e` that a folder of its saves may have for a name, wherever it is: those no
    /// other game of the list has, one with its progress in the registry or no known saves included.
    /// Not a short one: sizes, languages, years and versions are folder names too.
    pub fn numbers_of(&self, e: &Entry) -> Vec<String> {
        let mut v: Vec<u64> = e
            .numbers()
            .filter(|n| *n >= SHORTEST_NUMBER)
            .filter(|n| !self.registry_only.by_number.contains_key(n) && !self.other_ids.contains(n))
            .filter(|n| {
                self.files.by_number.get(n).is_some_and(|of| of.is_some_and(|i| self.data.games[i].name == e.name))
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v.iter().map(u64::to_string).collect()
    }

    /// Whether `n` is a number of any game of the list.
    pub fn numbered(&self, n: u64) -> bool {
        self.files.by_number.contains_key(&n)
            || self.registry_only.by_number.contains_key(&n)
            || self.other_ids.contains(&n)
    }

    /// The game by Steam id, else GOG id, else by name (case, punctuation and ™ ignored).
    pub fn find(&self, steam: Option<u64>, gog: Option<u64>, names: &[&str]) -> Option<&Entry> {
        self.find_how(steam, gog, names).map(|(e, _)| e)
    }

    /// [`Manifest::find`], and what matched.
    pub fn find_how(&self, steam: Option<u64>, gog: Option<u64>, names: &[&str]) -> Option<(&Entry, Match)> {
        let (i, how) = self.files.find(steam, gog, names)?;
        Some((self.data.games.get(i)?, how))
    }

    /// [`Manifest::find`] among the games that have no save paths, only registry keys.
    pub fn find_registry_only(&self, steam: Option<u64>, gog: Option<u64>, names: &[&str]) -> Option<&Entry> {
        self.data.registry_only.get(self.registry_only.find(steam, gog, names)?.0)
    }
}

impl Entry {
    /// One of its save paths names a file such as `name` (`…/config.cfg`, `…/*.ini`), so that is a
    /// save whatever its name looks like. A path that names only a folder says nothing of the files
    /// in it.
    pub fn names_save(&self, name: &str) -> bool {
        self.files.iter().filter(|f| f.is_save()).any(|f| {
            let last = f.path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
            let ending = last.rsplit_once('.').map_or("", |(_, e)| e);
            !ending.is_empty() && !super::walk::has_glob(ending) && super::walk::glob_match(last, name, true)
        })
    }

    /// One of its save paths ends in this very name.
    pub fn names_save_itself(&self, name: &str) -> bool {
        let last = |p: &str| p.rsplit(['/', '\\']).next().is_some_and(|l| l.eq_ignore_ascii_case(name));
        self.files.iter().any(|f| f.is_save() && last(&f.path))
    }
}

/// How a game was matched with the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    SteamId,
    GogId,
    Title,
}

impl Match {
    pub fn label(self) -> &'static str {
        match self {
            Match::SteamId => "Steam id",
            Match::GogId => "GOG id",
            Match::Title => "title",
        }
    }
}

/// A title for matching: lower case, letters and digits only.
pub fn fold(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

// ---- reading the YAML ----------------------------------------------------------------------

#[derive(Debug)]
enum Node {
    Str(String),
    Seq(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Node {
    fn get(&self, k: &str) -> Option<&Node> {
        match self {
            Node::Map(v) => v.iter().find(|(kk, _)| kk == k).map(|(_, n)| n),
            _ => None,
        }
    }
    fn str(&self) -> Option<&str> {
        match self {
            Node::Str(s) => Some(s),
            _ => None,
        }
    }
    fn items(&self) -> &[Node] {
        match self {
            Node::Seq(v) => v,
            _ => &[],
        }
    }
    fn pairs(&self) -> &[(String, Node)] {
        match self {
            Node::Map(v) => v,
            _ => &[],
        }
    }
    fn num(&self) -> Option<u64> {
        self.str()?.trim().parse().ok()
    }
}

/// The paths of a game under `key` ("files", "registry").
fn paths(game: &Node, key: &str) -> Vec<FileEntry> {
    let one = |(path, info): &(String, Node)| {
        let tags = info.get("tags").map(Node::items).unwrap_or(&[]).iter().filter_map(Node::str);
        let when = info.get("when").map(Node::items).unwrap_or(&[]).iter().map(|w| When {
            os: w.get("os").and_then(Node::str).map(str::to_string),
            store: w.get("store").and_then(Node::str).map(str::to_string),
        });
        FileEntry { path: path.clone(), tags: tags.map(str::to_string).collect(), when: when.collect() }
    };
    game.get(key).map(Node::pairs).unwrap_or(&[]).iter().map(one).collect()
}

/// Builds one top-level entry at a time, turning it into an [`Entry`] and dropping the tree.
#[derive(Default)]
struct Reader {
    /// Open containers; a map keeps its pending key.
    stack: Vec<(Node, Option<String>)>,
    depth_top: bool,
    pending_top: Option<String>,
    out: Data,
    error: Option<String>,
}

impl Reader {
    fn push_value(&mut self, n: Node) {
        match self.stack.last_mut() {
            None => {}
            Some((Node::Seq(v), _)) => v.push(n),
            Some((Node::Map(v), key)) => match key.take() {
                Some(k) => v.push((k, n)),
                None => {
                    // A key: only scalars are keys here.
                    *key = Some(match n {
                        Node::Str(s) => s,
                        _ => String::new(),
                    });
                }
            },
            Some(_) => {}
        }
    }

    fn top_value(&mut self, name: String, n: Node) {
        if let Some(target) = n.get("alias").and_then(Node::str) {
            self.out.aliases.push((name, target.to_string()));
            return;
        }
        let mut e = Entry { name, ..Default::default() };
        e.files = paths(&n, "files");
        e.registry = paths(&n, "registry");
        e.registry.retain(FileEntry::is_save);
        let ids = n.get("id");
        e.steam_main = n.get("steam").and_then(|s| s.get("id")).and_then(Node::num);
        let extra = ids.and_then(|i| i.get("steamExtra")).map(Node::items).unwrap_or(&[]).iter().filter_map(Node::num);
        e.steam = e.steam_main.into_iter().chain(extra).collect();
        if e.files.is_empty() && e.registry.is_empty() {
            self.out.other_ids.extend(e.steam);
            return;
        }
        e.install_dirs = n.get("installDir").map(Node::pairs).unwrap_or(&[]).iter().map(|(k, _)| k.clone()).collect();
        e.gog = n.get("gog").and_then(|s| s.get("id")).and_then(Node::num).into_iter().collect();
        e.gog.extend(ids.and_then(|i| i.get("gogExtra")).map(Node::items).unwrap_or(&[]).iter().filter_map(Node::num));
        e.steam_cloud = n.get("cloud").and_then(|c| c.get("steam")).and_then(Node::str) == Some("true");
        e.cloud = n
            .get("cloud")
            .map(Node::pairs)
            .unwrap_or(&[])
            .iter()
            .filter(|(_, v)| v.str() == Some("true"))
            .map(|(k, _)| k.clone())
            .collect();
        if e.files.is_empty() { self.out.registry_only.push(e) } else { self.out.games.push(e) }
    }
}

impl EventReceiver for Reader {
    fn on_event(&mut self, ev: Event) {
        if self.error.is_some() {
            return;
        }
        match ev {
            Event::MappingStart(..) if !self.depth_top && self.stack.is_empty() => self.depth_top = true,
            Event::SequenceStart(..) if !self.depth_top && self.stack.is_empty() => {
                self.error = Some("the list isn't a mapping of games".into());
            }
            Event::MappingEnd if self.stack.is_empty() => self.depth_top = false,
            Event::Scalar(s, ..) if self.stack.is_empty() => {
                if !self.depth_top {
                    self.error = Some("the list isn't a mapping of games".into());
                } else if self.pending_top.take().is_none() {
                    self.pending_top = Some(s);
                }
                // Otherwise a game with a plain value: nothing to keep.
            }
            Event::MappingStart(..) => self.stack.push((Node::Map(vec![]), None)),
            Event::SequenceStart(..) => self.stack.push((Node::Seq(vec![]), None)),
            Event::MappingEnd | Event::SequenceEnd => {
                let Some((n, _)) = self.stack.pop() else { return };
                if self.stack.is_empty() {
                    if let Some(name) = self.pending_top.take() {
                        self.top_value(name, n);
                    }
                } else {
                    self.push_value(n);
                }
            }
            Event::Scalar(s, ..) => self.push_value(Node::Str(s)),
            Event::Alias(_) => self.push_value(Node::Str(String::new())),
            _ => {}
        }
    }
}

/// Read the list's YAML into the compact form.
pub fn parse(text: &str) -> Result<Data, String> {
    let mut r = Reader::default();
    Parser::new_from_str(text).load(&mut r, false).map_err(|e| format!("the save-location list didn't read: {e}"))?;
    if let Some(e) = r.error {
        return Err(e);
    }
    Ok(r.out)
}

// ---- the cache and its traffic -------------------------------------------------------------

/// What Lodestar remembers about the list's last check (`manifest.meta.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub etag: Option<String>,
    /// Unix seconds of the last check (also a failed one, see [`RETRY_AFTER`]).
    pub checked: i64,
    /// Unix seconds when the cached list last changed.
    pub updated: i64,
    /// Games with save paths in it.
    #[serde(default)]
    pub games: usize,
    /// The last check failed (shown in Advanced).
    #[serde(default)]
    pub failed: bool,
    /// The cache's format ([`FORMAT`]; 0 before it was written).
    #[serde(default)]
    pub format: u32,
}

pub fn dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("save-backups")
}
fn data_path(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("manifest.json")
}
fn meta_path(cache_dir: &Path) -> PathBuf {
    dir(cache_dir).join("manifest.meta.json")
}

pub fn read_meta(cache_dir: &Path) -> Meta {
    std::fs::read(meta_path(cache_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_meta(cache_dir: &Path, m: &Meta) {
    if let Ok(b) = serde_json::to_vec(m) {
        let _ = crate::fsutil::write_atomic(&meta_path(cache_dir), &b);
    }
}

/// The cached list, when there is one.
pub fn load(cache_dir: &Path) -> Option<Manifest> {
    let b = std::fs::read(data_path(cache_dir)).ok()?;
    let data: Data = serde_json::from_slice(&b).ok()?;
    Some(Manifest::new(data))
}

/// A conditional GET's answer.
pub struct Fetched {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

/// The transport (mocked in tests).
pub trait Fetch {
    fn fetch(&self, url: &str, etag: Option<&str>) -> Result<Fetched, String>;
}

/// The real one: ureq (gzip, a polite User-Agent), only where going online is allowed.
pub struct Http;

impl Fetch for Http {
    fn fetch(&self, url: &str, etag: Option<&str>) -> Result<Fetched, String> {
        if cfg!(test) {
            // Tests never go online; they pass their own fetcher.
            return Err("tests stay offline".into());
        }
        crate::art::net::check_allowed(url)?;
        let cfg = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(10)))
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .user_agent(crate::art::net::USER_AGENT)
            .http_status_as_error(false)
            .max_redirects(3)
            .build();
        let agent = ureq::Agent::new_with_config(cfg);
        let mut req = agent.get(url);
        if let Some(e) = etag {
            req = req.header("If-None-Match", e);
        }
        let mut resp = req.call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        let body = if status == 200 {
            resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())?
        } else {
            vec![]
        };
        Ok(Fetched { status, etag, body })
    }
}

/// What a check did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked {
    /// Not asked: checked recently.
    NotDue,
    /// Asked; unchanged (304).
    Unchanged,
    /// A new list (games with save paths).
    Updated(usize),
    /// Asked and failed (the cached list stays).
    Failed(String),
}

/// Check the list if it is due (or `force`): a conditional request, the cache replaced only by a
/// list that reads.
pub fn refresh(cache_dir: &Path, net: &dyn Fetch, now: i64, force: bool) -> Checked {
    let mut meta = read_meta(cache_dir);
    // A list cached in an older format is fetched again in full (once), as if there were none.
    let have = data_path(cache_dir).is_file() && meta.format >= FORMAT;
    let wait = if meta.failed { RETRY_AFTER } else { CHECK_EVERY };
    if have && !force && now - meta.checked < wait && now >= meta.checked {
        return Checked::NotDue;
    }
    if !have && !force && meta.failed && now - meta.checked < RETRY_AFTER && now >= meta.checked {
        return Checked::NotDue;
    }
    let etag = if have { meta.etag.clone() } else { None };
    let fail = |meta: &mut Meta, why: String| {
        meta.checked = now;
        meta.failed = true;
        write_meta(cache_dir, meta);
        log::info!("save-location list: {why}");
        Checked::Failed(why)
    };
    let got = match net.fetch(URL, etag.as_deref()) {
        Ok(g) => g,
        Err(e) => return fail(&mut meta, e),
    };
    match got.status {
        304 if have => {
            meta.checked = now;
            meta.failed = false;
            write_meta(cache_dir, &meta);
            Checked::Unchanged
        }
        200 => {
            let text = match std::str::from_utf8(&got.body) {
                Ok(t) => t,
                Err(_) => return fail(&mut meta, "the list wasn't text".into()),
            };
            let data = match parse(text) {
                Ok(d) if !d.games.is_empty() => d,
                Ok(_) => return fail(&mut meta, "the list had no games".into()),
                Err(e) => return fail(&mut meta, e),
            };
            let n = data.games.len();
            let bytes = match serde_json::to_vec(&data) {
                Ok(b) => b,
                Err(e) => return fail(&mut meta, e.to_string()),
            };
            if let Err(e) = crate::fsutil::write_atomic(&data_path(cache_dir), &bytes) {
                return fail(&mut meta, e.to_string());
            }
            meta = Meta { etag: got.etag, checked: now, updated: now, games: n, failed: false, format: FORMAT };
            write_meta(cache_dir, &meta);
            Checked::Updated(n)
        }
        s => fail(&mut meta, format!("the server answered {s}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    pub const SAMPLE: &str = r#"---
"Made-up Quest":
  cloud:
    epic: true
    gog: false
    steam: true
  files:
    "<winAppData>/MadeUp/Saves":
      tags:
        - save
      when:
        - os: windows
    "<home>/.local/share/madeup":
      when:
        - os: linux
          store: steam
  id:
    steamExtra:
      - 999
  installDir:
    Made-up Quest: {}
  launch:
    "<base>/game.exe":
      - when:
          - os: windows
  steam:
    id: 123
No Saves Game:
  registry:
    HKEY_CURRENT_USER/Software/NoSaves/Settings:
      tags:
        - config
  steam:
    id: 5
Made-up Climb:
  registry:
    HKEY_CURRENT_USER/Software/Climb/Settings:
      tags:
        - config
    HKEY_CURRENT_USER/Software/Climb/Progress:
      tags:
        - save
      when:
        - store: steam
  steam:
    id: 77
"MC":
  alias: Made-up Climb
"MQ":
  alias: Made-up Quest
"Gog Thing™":
  files:
    "<base>/save":
      tags:
        - save
  gog:
    id: 1207658924
"#;

    #[test]
    fn reads_what_backups_need() {
        let d = parse(SAMPLE).unwrap();
        assert_eq!(d.games.len(), 2, "games without save paths aren't kept");
        let g = &d.games[0];
        assert_eq!(g.name, "Made-up Quest");
        assert_eq!(g.steam, [123, 999]);
        assert_eq!(g.install_dirs, ["Made-up Quest"]);
        assert!(g.steam_cloud);
        assert_eq!(g.cloud, ["epic", "steam"]);
        assert_eq!(g.cloud_of(&["gog", "gogGalaxy"]), None);
        assert_eq!(g.cloud_of(&["epic", "legendary"]), Some("epic"));
        assert_eq!(d.games[1].cloud_of(&["steam"]), None);
        assert_eq!(g.files[0].path, "<winAppData>/MadeUp/Saves");
        assert_eq!(g.files[0].tags, ["save"]);
        assert_eq!(g.files[0].when, [When { os: Some("windows".into()), store: None }]);
        assert_eq!(g.files[1].when[0].store.as_deref(), Some("steam"));
        let alias = |a: &str, of: &str| (a.to_string(), of.to_string());
        assert_eq!(d.aliases, [alias("MC", "Made-up Climb"), alias("MQ", "Made-up Quest")]);
        // One with only registry keys is kept apart, with the keys that hold progress.
        assert_eq!(d.registry_only.len(), 1);
        assert_eq!(d.registry_only[0].registry.len(), 1);
        assert_eq!(d.registry_only[0].registry[0].path, "HKEY_CURRENT_USER/Software/Climb/Progress");
        let m = Manifest::new(d);
        assert_eq!(m.find(Some(999), None, &[]).unwrap().name, "Made-up Quest");
        assert_eq!(m.find(None, Some(1207658924), &[]).unwrap().name, "Gog Thing™");
        assert_eq!(m.find(None, None, &["gog thing"]).unwrap().name, "Gog Thing™");
        assert_eq!(m.find(None, None, &["mq"]).unwrap().name, "Made-up Quest");
        assert!(m.find(Some(5), None, &["Nothing"]).is_none());
        assert!(m.find(Some(77), None, &["Made-up Climb"]).is_none(), "no files of it are known");
        for (steam, name) in [(Some(77), ""), (None, "made-up climb"), (None, "MC")] {
            assert_eq!(m.find_registry_only(steam, None, &[name]).unwrap().name, "Made-up Climb");
        }
        assert!(m.find_registry_only(Some(5), None, &["Made-up Quest"]).is_none());
    }

    #[test]
    fn broken_yaml_is_an_error() {
        assert!(parse("a: [b").is_err());
        assert!(parse("- just\n- a list\n").is_err());
    }

    struct Fake {
        answers: RefCell<Vec<Result<Fetched, String>>>,
        asked: RefCell<Vec<Option<String>>>,
    }
    impl Fake {
        fn new(answers: Vec<Result<Fetched, String>>) -> Fake {
            Fake { answers: RefCell::new(answers), asked: RefCell::new(vec![]) }
        }
    }
    impl Fetch for Fake {
        fn fetch(&self, _url: &str, etag: Option<&str>) -> Result<Fetched, String> {
            self.asked.borrow_mut().push(etag.map(str::to_string));
            self.answers.borrow_mut().remove(0)
        }
    }
    fn ok(body: &str, etag: &str) -> Result<Fetched, String> {
        Ok(Fetched { status: 200, etag: Some(etag.into()), body: body.as_bytes().to_vec() })
    }

    #[test]
    fn asks_rarely_and_conditionally() {
        let t = tempfile::tempdir().unwrap();
        let c = t.path();
        let day = 24 * 3600;
        let net = Fake::new(vec![
            ok(SAMPLE, "\"v1\""),
            Ok(Fetched { status: 304, etag: None, body: vec![] }),
            Err("offline".into()),
            ok("not: [valid", "\"v2\""),
            ok(SAMPLE, "\"v3\""),
        ]);
        assert_eq!(refresh(c, &net, 1000, false), Checked::Updated(2));
        assert_eq!(load(c).unwrap().data.games.len(), 2);
        // Within the week: not asked at all, however often backups run.
        for d in 1..7 {
            assert_eq!(refresh(c, &net, 1000 + d * day, false), Checked::NotDue);
        }
        assert_eq!(net.asked.borrow().len(), 1);
        // A week on: asked with the ETag, unchanged.
        assert_eq!(refresh(c, &net, 1000 + 7 * day, false), Checked::Unchanged);
        assert_eq!(net.asked.borrow()[1].as_deref(), Some("\"v1\""));
        // A failed check keeps the list and waits a day.
        let t2 = 1000 + 14 * day;
        assert!(matches!(refresh(c, &net, t2, false), Checked::Failed(_)));
        assert_eq!(refresh(c, &net, t2 + day / 2, false), Checked::NotDue);
        // A list that doesn't read never replaces the cached one.
        assert!(matches!(refresh(c, &net, t2 + day, false), Checked::Failed(_)));
        assert_eq!(load(c).unwrap().data.games.len(), 2);
        assert_eq!(read_meta(c).etag.as_deref(), Some("\"v1\""));
        // "Check now" asks at once.
        assert_eq!(refresh(c, &net, t2 + day + 10, true), Checked::Updated(2));
        assert_eq!(read_meta(c).etag.as_deref(), Some("\"v3\""));
        assert_eq!(net.asked.borrow().len(), 5);
    }

    /// A list cached before every store's cloud was read is fetched again in full, once; a cache
    /// from then on still reads, with its Steam Cloud flag.
    #[test]
    fn a_list_cached_in_an_older_format_is_fetched_again_once() {
        let t = tempfile::tempdir().unwrap();
        let c = t.path();
        let old =
            r#"{"games":[{"name":"Made-up Quest","files":[{"path":"<base>/s"}],"steam":[123],"steam_cloud":true}]}"#;
        std::fs::create_dir_all(dir(c)).unwrap();
        std::fs::write(data_path(c), old).unwrap();
        write_meta(
            c,
            &Meta { etag: Some("\"v1\"".into()), checked: 1000, updated: 1000, games: 1, ..Default::default() },
        );
        let m = load(c).unwrap();
        assert_eq!(m.find(Some(123), None, &[]).unwrap().cloud_of(&["steam"]), Some("steam"));
        let net = Fake::new(vec![ok(SAMPLE, "\"v2\""), Ok(Fetched { status: 304, etag: None, body: vec![] })]);
        assert_eq!(refresh(c, &net, 1010, false), Checked::Updated(2), "due at once");
        assert_eq!(net.asked.borrow()[0], None, "in full, without the old ETag");
        assert_eq!(read_meta(c).format, FORMAT);
        assert_eq!(refresh(c, &net, 1020, false), Checked::NotDue);
        assert_eq!(net.asked.borrow().len(), 1);
    }

    #[test]
    fn the_real_list_reads_when_there_is_a_copy() {
        // A one-off copy for checking the reader against the real format (not in the repo).
        let Some(p) = std::env::var_os("LODESTAR_TEST_MANIFEST") else { return };
        let text = std::fs::read_to_string(p).unwrap();
        let t = std::time::Instant::now();
        let d = parse(&text).unwrap();
        eprintln!(
            "{} games with saves, {} only in the registry, {} aliases, {:?}",
            d.games.len(),
            d.registry_only.len(),
            d.aliases.len(),
            t.elapsed()
        );
        assert!(d.games.len() > 10_000);
        // And a cache of it, as a download would write it, for a test home (LODESTAR_TEST_MANIFEST_OUT:
        // its cache folder), so checks there use this reader without going online.
        let Some(out) = std::env::var_os("LODESTAR_TEST_MANIFEST_OUT") else { return };
        struct Local(String);
        impl Fetch for Local {
            fn fetch(&self, _url: &str, _etag: Option<&str>) -> Result<Fetched, String> {
                Ok(Fetched { status: 200, etag: None, body: self.0.clone().into_bytes() })
            }
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!(matches!(refresh(Path::new(&out), &Local(text), now, true), Checked::Updated(_)));
    }
}
