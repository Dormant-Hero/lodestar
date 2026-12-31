//! In-memory library: the games, collections (for controller mode / sidebar) and filtered views.
//!
//! CONTRACT: UI code reads games only through `Library`. Views are `Vec<usize>` indices into
//! `Library::games`, recomputed only when inputs change (see `ViewCache`).

use crate::config::SortBy;
use crate::model::*;
use crate::names::cmp_names;
use crate::search;
use std::cmp::Reverse;
use std::collections::HashMap;

mod categories;
pub use categories::Category;
pub mod user;
pub use user::UserCollection;

#[derive(Default)]
pub struct Library {
    pub games: Vec<Game>,
    by_id: HashMap<GameId, usize>,
    /// The user's own collections (manual and smart), in their order (DB kv, see user.rs).
    pub user: Vec<UserCollection>,
    /// Bumped on every change; views compare it to know when to recompute.
    pub generation: u64,
    /// Per game (same index as `games`): the console its free-text `platform` names, if any.
    /// Resolving the name is a normalise-and-look-up, and the collection lists ask it for
    /// every game of every console collection after each change: at 20,000 games that alone
    /// took a whole frame. Kept in step by `replace` and `update`, the only ways games change.
    named_platform: Vec<Option<&'static str>>,
    /// Achievement counts the library shows (unlocked, total), for Sort → Achievements
    /// (`achievements::Hub::counts`; empty when switched off).
    pub achievements: std::sync::Arc<HashMap<GameId, (u32, u32)>>,
    /// Bumped when `achievements` changes (not `generation`: only lists sorted by achievements
    /// are sorted again, see `view_generation`).
    pub achievements_generation: u64,
    /// The account's owned Steam games (None: no list, nothing is marked; see steam_owned.rs).
    steam_owned: Option<crate::steam_owned::OwnedSet>,
}

fn named_platform(g: &Game) -> Option<&'static str> {
    g.platform.as_deref().and_then(platform_named).map(|p| p.id)
}

/// The platform a game's platform text names. A bare "PC" names none of the PC platforms:
/// stores say it of Linux and Windows games alike.
fn platform_named(name: &str) -> Option<&'static crate::emulation::platforms::Platform> {
    if name.trim().eq_ignore_ascii_case("pc") { None } else { crate::emulation::platforms::by_name(name) }
}

impl Library {
    #[cfg(test)]
    pub fn new(games: Vec<Game>) -> Library {
        let mut l = Library::default();
        l.replace(games);
        l
    }

    pub fn replace(&mut self, games: Vec<Game>) {
        self.by_id = games.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
        self.named_platform = games.iter().map(named_platform).collect();
        self.games = games;
        self.generation += 1;
    }

    pub fn get(&self, id: GameId) -> Option<&Game> {
        self.by_id.get(&id).map(|&i| &self.games[i])
    }

    pub fn index_of(&self, id: GameId) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    /// New achievement counts (Sort → Achievements).
    pub fn set_achievement_counts(&mut self, counts: std::sync::Arc<HashMap<GameId, (u32, u32)>>) {
        self.achievements = counts;
        self.achievements_generation += 1;
    }

    /// A new owned-games list. Bumps the generation when it changes what is marked.
    pub fn set_steam_owned(&mut self, owned: Option<crate::steam_owned::OwnedSet>) {
        if self.steam_owned != owned {
            self.steam_owned = owned;
            self.generation += 1;
        }
    }

    /// `g` played here but is not in the account's Steam library any more (steam_owned.rs).
    pub fn not_in_steam_library(&self, g: &Game) -> bool {
        crate::steam_owned::not_in_library(g, self.steam_owned.as_deref())
    }

    /// What a list sorted by `sort` depends on: the generation, and for Sort → Achievements also
    /// the counts (new counts don't re-sort a list sorted by name: 20,000 games take a frame).
    pub fn view_generation(&self, sort: SortBy) -> u64 {
        if sort == SortBy::Achievements {
            self.generation ^ self.achievements_generation.rotate_left(32)
        } else {
            self.generation
        }
    }

    /// Replace the user's collections (the caller saves them). Bumps the generation.
    pub fn set_user_collections(&mut self, colls: Vec<UserCollection>) {
        self.user = colls;
        self.generation += 1;
    }

    /// Games no longer in their library and not kept by the user (Settings → Libraries →
    /// Missing games), in library order.
    pub fn missing(&self) -> impl Iterator<Item = &Game> {
        self.games.iter().filter(|g| g.missing.is_some_and(|m| !m.kept))
    }

    pub fn user_collection(&self, id: u64) -> Option<&UserCollection> {
        self.user.iter().find(|c| c.id == id)
    }

    /// Mutate one game in memory (the caller also writes the DB). Bumps the generation.
    pub fn update(&mut self, id: GameId, f: impl FnOnce(&mut Game)) {
        if let Some(&i) = self.by_id.get(&id) {
            let g = &mut self.games[i];
            let before = UserData::of(g);
            f(g);
            // Like the DB trigger `games_modified` (Sort → Recently modified).
            if before != UserData::of(g) {
                g.modified = Some(now_unix());
            }
            self.named_platform[i] = named_platform(g);
            self.generation += 1;
        }
    }

    /// Every tag once, in case-insensitive order. Tags that differ only in case ("RPG", "rpg")
    /// are one tag everywhere (filters, collections, the explorer); the spelling shown is the
    /// one used by most games (ties: the first in sort order).
    pub fn all_tags(&self) -> Vec<String> {
        // Spelling -> games, grouped by the lower-case tag; a few distinct tags over thousands
        // of games, so count first and sort only the distinct spellings.
        let mut groups: HashMap<String, std::collections::BTreeMap<&str, usize>> = HashMap::new();
        let mut key = String::new();
        for t in self.games.iter().flat_map(|g| g.tags.iter()) {
            key.clear();
            if t.is_ascii() {
                key.push_str(t);
                key.make_ascii_lowercase();
            } else {
                key.push_str(&t.to_lowercase());
            }
            let group = match groups.get_mut(key.as_str()) {
                Some(g) => g,
                None => groups.entry(key.clone()).or_default(),
            };
            *group.entry(t.as_str()).or_default() += 1;
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        groups
            .into_iter()
            .map(|(_, spellings)| {
                // Most common spelling; ties: the first in sort order (BTreeMap order).
                let mut best: (&str, usize) = ("", 0);
                for (sp, n) in spellings {
                    if n > best.1 {
                        best = (sp, n);
                    }
                }
                best.0.to_string()
            })
            .collect()
    }

    /// Sources that have at least one visible game.
    pub fn sources_present(&self) -> Vec<Source> {
        let mut v: Vec<Source> =
            Source::ALL.into_iter().filter(|s| self.games.iter().any(|g| g.source == *s && !g.hidden)).collect();
        v.sort();
        v
    }

    /// Consoles (Playnite platform ids) of the visible emulated games, sorted by display name.
    pub fn platforms_present(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for g in self.games.iter().filter(|g| !g.hidden) {
            if let Some(e) = g.emu.as_ref().filter(|e| !e.platform.is_empty())
                && !v.contains(&e.platform)
            {
                v.push(e.platform.clone());
            }
        }
        v.sort_by_cached_key(|id| platform_label(id).to_lowercase());
        v
    }

    /// `c.contains(&self.games[i])`, using the resolved platform names for console collections.
    pub fn in_collection(&self, c: &Collection, i: usize) -> bool {
        let g = &self.games[i];
        match &c.kind {
            CollectionKind::Platform(id) => {
                g.emu.as_ref().is_some_and(|e| e.platform == *id)
                    || match self.named_platform.get(i) {
                        Some(p) => *p == Some(id.as_str()),
                        None => named_platform(g) == Some(id.as_str()),
                    }
            }
            _ => c.contains(g),
        }
    }

    /// Collections for controller mode, in display order, as listed when the player chose
    /// nothing (see [`Library::categories`]).
    pub fn collections(&self) -> Vec<Collection> {
        self.categories().into_iter().filter(|c| c.default).map(|c| c.collection).collect()
    }

    /// Indices of games in a collection (respecting hidden), sorted for that collection.
    pub fn collection_games(&self, c: &Collection) -> Vec<usize> {
        let mut v: Vec<usize> =
            (0..self.games.len()).filter(|&i| !self.games[i].hidden && self.in_collection(c, i)).collect();
        match c.kind {
            CollectionKind::Recent => {
                v.sort_by_key(|&i| std::cmp::Reverse(self.games[i].recently_played().unwrap_or(0)));
                v.truncate(30);
            }
            _ => self.sort(&mut v, SortBy::Name, false),
        }
        v
    }

    /// Sort `v` (indices into `games`) by `by`. Reversing flips only the chosen value: games with
    /// the same value stay in name order, and games without one (no size, no score …) stay at
    /// the end, in both directions.
    pub fn sort(&self, v: &mut [usize], by: SortBy, descending: bool) {
        let g = &self.games;
        v.sort_by(|&a, &b| cmp_names(&g[a].sort_name, &g[b].sort_name));
        let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
        match by {
            SortBy::Name => {
                if descending {
                    v.reverse();
                }
            }
            // Newest, most, biggest or best first in the normal direction.
            // Never-played games have no value for these three: last both ways.
            SortBy::LastPlayed => sort_by_value(v, descending, |i| g[i].last_played_anywhere().map(Reverse)),
            SortBy::Playtime => {
                sort_by_value(v, descending, |i| Some(g[i].total_secs()).filter(|&s| s > 0).map(Reverse))
            }
            SortBy::PlayCount => {
                sort_by_value(v, descending, |i| Some(g[i].total_count()).filter(|&n| n > 0).map(Reverse))
            }
            SortBy::Added => sort_by_value(v, descending, |i| g[i].added_here().map(Reverse)),
            SortBy::Modified => sort_by_value(v, descending, |i| g[i].modified.or(g[i].added_here()).map(Reverse)),
            SortBy::ReleaseYear => sort_by_value(v, descending, |i| release_key(&g[i]).map(Reverse)),
            SortBy::InstallSize => sort_by_value(v, descending, |i| g[i].size_bytes.map(Reverse)),
            // The stars the filter and the themes show; among the same stars the 0–100 score.
            SortBy::UserScore => sort_by_value(v, descending, |i| {
                let stars = g[i].user_stars()?;
                Some(Reverse((stars, g[i].edits.user_score.unwrap_or(stars * 20))))
            }),
            SortBy::Achievements => sort_by_value(v, descending, |i| {
                let (unlocked, total) = self.achievements.get(&g[i].id).copied().filter(|c| c.1 > 0)?;
                Some(Reverse((Share(unlocked, total), unlocked)))
            }),
            // Shortest first in the normal direction.
            SortBy::TimeToBeat => sort_by_value(v, descending, |i| g[i].meta.time_to_beat.as_ref()?.typical()),
            // In their own order (A to Z, the status order) in the normal direction.
            SortBy::Source => {
                sort_by_value(v, descending, |i| Some(crate::names::folded(g[i].source_name()).collect::<String>()))
            }
            SortBy::Completion => sort_by_value(v, descending, |i| g[i].completion().map(|c| completion_rank(Some(c)))),
            SortBy::InstallFolder => sort_by_value(v, descending, |i| g[i].install_dir.as_deref().map(lower)),
            SortBy::RomPath => sort_by_value(v, descending, |i| g[i].emu.as_ref().map(|e| lower(&e.rom))),
        }
    }

    /// Apply a filter + sort. A search query narrows the games like any other filter, loose
    /// acronym matches included (see `search::leave_out_loose`); the order stays the chosen
    /// sort's (see [`Library::best_match`] for the closest name).
    pub fn filter(&self, f: &Filter) -> Vec<usize> {
        let q = f.search.trim();
        let mut v: Vec<usize> = vec![];
        for (i, g) in self.games.iter().enumerate() {
            if g.hidden && !f.show_hidden {
                continue;
            }
            if f.installed_only && !g.installed {
                continue;
            }
            if f.favorites_only && !g.favorite {
                continue;
            }
            if !f.sources.is_empty() && !f.sources.contains(&g.source) {
                continue;
            }
            if !f.tags.is_empty() && !f.tags.iter().all(|t| has_tag(g, t)) {
                continue;
            }
            if let Some(c) = &f.collection
                && !self.in_collection(c, i)
            {
                continue;
            }
            v.push(i);
        }
        if !q.is_empty() {
            search::retain_matches(q, &mut v, |i| self.games[i].display_name());
        }
        self.sort(&mut v, f.sort, f.descending);
        v
    }

    /// The place in `among` (indices into `games`) of the game whose name matches `query` best;
    /// the first one of equally good matches. None for an empty query or no match.
    pub fn best_match(&self, query: &str, among: &[usize]) -> Option<usize> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        let mut best: Option<(i32, usize)> = None;
        for (pos, &i) in among.iter().enumerate() {
            let Some(s) = self.games.get(i).and_then(|g| search::score(q, g.display_name())) else { continue };
            if best.is_none_or(|(b, _)| s > b) {
                best = Some((s, pos));
            }
        }
        best.map(|(_, pos)| pos)
    }
}

/// The parts of a game whose change counts as "modified" (same as the DB trigger
/// `games_modified`; play statistics and scans don't count).
#[derive(PartialEq)]
struct UserData {
    user_name: Option<String>,
    flags: (bool, bool, Option<u8>, Option<ControllerSupport>),
    tags: Vec<String>,
    art: Art,
    meta: Metadata,
    launch_override: Option<LaunchOverride>,
    edits: UserEdits,
}

impl UserData {
    fn of(g: &Game) -> UserData {
        UserData {
            user_name: g.user_name.clone(),
            flags: (g.favorite, g.hidden, g.user_rating, g.controller_override),
            tags: g.tags.clone(),
            art: g.art.clone(),
            meta: g.meta.clone(),
            launch_override: g.launch_override.clone(),
            edits: g.edits.clone(),
        }
    }
}

/// A console's display name ("Sony PlayStation 2") by Playnite platform id; the id itself when
/// it isn't known.
pub fn platform_label(id: &str) -> String {
    crate::emulation::platforms::by_id(id).map(|p| p.name.to_string()).unwrap_or_else(|| id.to_string())
}

/// Stable sort of `v` by each game's value (worked out once per game): ascending, or descending
/// when `descending`; games without a value (None) go last either way.
fn sort_by_value<K: Ord>(v: &mut [usize], descending: bool, value: impl Fn(usize) -> Option<K>) {
    let mut keyed: Vec<(Option<K>, usize)> = v.iter().map(|&i| (value(i), i)).collect();
    keyed.sort_by(|(a, _), (b, _)| match (a, b) {
        (Some(a), Some(b)) if descending => b.cmp(a),
        (Some(a), Some(b)) => a.cmp(b),
        (a, b) => a.is_none().cmp(&b.is_none()),
    });
    for (slot, (_, i)) in v.iter_mut().zip(keyed) {
        *slot = i;
    }
}

/// A share of achievements unlocked (unlocked, total; total > 0), compared exactly.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Share(u32, u32);

impl Ord for Share {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.0 as u64 * o.1 as u64).cmp(&(o.0 as u64 * self.1 as u64))
    }
}

impl PartialOrd for Share {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

/// Release date for sorting: (year, month, day) from the full date when known, else
/// (year, 0, 0); None without either.
pub fn release_key(g: &Game) -> Option<(i32, u32, u32)> {
    if let Some(d) = g.meta.release_date.as_deref() {
        let mut it = d.trim().splitn(3, '-').map(|p| p.trim().parse::<i64>().ok());
        if let (Some(Some(y)), m, day) = (it.next(), it.next().flatten(), it.next().flatten()) {
            let clamp = |v: Option<i64>, hi: i64| v.map_or(0, |v| v.clamp(0, hi) as u32);
            return Some((y as i32, clamp(m, 12), clamp(day, 31)));
        }
    }
    g.meta.release_year.map(|y| (y, 0, 0))
}

/// Order of completion statuses (as listed in menus); not set comes last.
pub fn completion_rank(c: Option<CompletionStatus>) -> usize {
    c.and_then(|c| CompletionStatus::ALL.iter().position(|x| *x == c)).unwrap_or(CompletionStatus::ALL.len())
}

/// Tags are compared case-insensitively ("RPG" == "rpg"), like the desktop explorer groups them.
pub fn tag_eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}

/// Whether `g` carries tag `t` (case-insensitive).
pub fn has_tag(g: &Game, t: &str) -> bool {
    g.tags.iter().any(|x| tag_eq(x, t))
}

/// Remove empty tags and duplicates that differ only in case, keeping the first spelling and order.
pub fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tags.len());
    for t in tags {
        let t = t.trim().to_string();
        if !t.is_empty() && !out.iter().any(|o| tag_eq(o, &t)) {
            out.push(t);
        }
    }
    out
}

/// Stores with fewer games than this get no controller-mode collection of their own.
pub const MIN_STORE_GAMES: usize = 3;

/// A PC game: not emulated, not from a ROM server, not streamed.
pub fn is_pc_game(g: &Game) -> bool {
    g.emu.is_none()
        && !matches!(g.source, Source::Emulator | Source::Romm)
        && g.platform.as_deref() != Some(crate::cloud::PLATFORM)
}

/// A game of the PC category (desktop PLATFORMS → PC, controller "PC Games"): a PC game whose
/// platform, when set, is a PC one (Linux, Windows, macOS, PC, a browser), not a console name.
pub fn in_pc_category(g: &Game) -> bool {
    is_pc_game(g)
        && g.platform
            .as_deref()
            .is_none_or(|p| crate::ui::platform_icons::is_pc_label(crate::emulation::platforms::display_name(p)))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CollectionKind {
    All,
    Installed,
    /// Games with full or partial controller support (Steam data or the user's setting).
    Controller,
    /// Every PC game ([`in_pc_category`]), whatever store it came from: one home for a
    /// theme's "pc" art instead of a dozen store collections all borrowing it.
    Pc,
    Favorites,
    Recent,
    Source(Source),
    /// One library add-on's games (its add-on id): each add-on is a store of its own, named by
    /// its source label ("DLsite"), not one "Add-on" store for all of them.
    Addon(String),
    Tag(String),
    /// One console's games (Playnite platform id, e.g. "sony_playstation2"): emulated games of
    /// that platform and games whose platform is set to its name.
    Platform(String),
    /// One of the user's own collections (a snapshot: compare by value).
    User(UserCollection),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Collection {
    pub kind: CollectionKind,
    pub name: String,
}

impl Collection {
    pub fn contains(&self, g: &Game) -> bool {
        match &self.kind {
            CollectionKind::All => true,
            CollectionKind::Installed => g.installed,
            CollectionKind::Controller => g.controller().is_some_and(|c| c.is_playable()),
            CollectionKind::Pc => in_pc_category(g),
            CollectionKind::Favorites => g.favorite,
            // `last_played` is already None for games that don't count as played (see
            // `db::trusted_last_played`).
            CollectionKind::Recent => g.recently_played().is_some(),
            CollectionKind::Source(s) => g.source == *s,
            CollectionKind::Addon(id) => crate::addons::registry::addon_of(g) == Some(id.as_str()),
            CollectionKind::Tag(t) => has_tag(g, t),
            CollectionKind::Platform(id) => {
                g.emu.as_ref().is_some_and(|e| e.platform == *id) || named_platform(g) == Some(id.as_str())
            }
            CollectionKind::User(u) => u.contains(g),
        }
    }

    /// Stable short key (theme art lookup, remembering selection).
    pub fn key(&self) -> String {
        match &self.kind {
            CollectionKind::All => "all".into(),
            CollectionKind::Installed => "installed".into(),
            CollectionKind::Controller => "controller".into(),
            CollectionKind::Pc => "pc".into(),
            CollectionKind::Favorites => "favorites".into(),
            CollectionKind::Recent => "recent".into(),
            CollectionKind::Source(s) => s.key().into(),
            CollectionKind::Addon(id) => format!("addon:{id}"),
            CollectionKind::Tag(t) => format!("tag:{t}"),
            CollectionKind::Platform(id) => format!("platform:{id}"),
            CollectionKind::User(u) => format!("coll:{}", u.id),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub search: String,
    pub sources: Vec<Source>,
    pub tags: Vec<String>,
    pub installed_only: bool,
    pub favorites_only: bool,
    pub show_hidden: bool,
    pub collection: Option<Collection>,
    pub sort: SortBy,
    pub descending: bool,
}

/// Memoises `Library::filter` so the UI can call it every frame for free.
#[derive(Default)]
pub struct ViewCache {
    key: Option<(u64, Filter)>,
    pub indices: Vec<usize>,
}

impl ViewCache {
    pub fn get<'a>(&'a mut self, lib: &Library, f: &Filter) -> &'a [usize] {
        let gen_ = lib.view_generation(f.sort);
        let fresh = matches!(&self.key, Some((g, kf)) if *g == gen_ && kf == f);
        if !fresh {
            self.indices = lib.filter(f);
            self.key = Some((gen_, f.clone()));
        }
        &self.indices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    /// Names from a real library (Steam + Faugus + desktop).
    const REAL: &[&str] = &[
        "Baldur's Gate 3",
        "Baldur's Gate II: Enhanced Edition",
        "Baldur's Gate: Enhanced Edition",
        "Beyond: Two Souls",
        "Black Myth: Wukong",
        "Bully: Scholarship Edition",
        "CHRONO TRIGGER",
        "Clair Obscur: Expedition 33",
        "CODE VEIN",
        "Control Ultimate Edition",
        "Crash Bandicoot™ N. Sane Trilogy",
        "Cyberpunk 2077",
        "Dead Island Definitive Edition",
        "Dead Island Riptide Definitive Edition",
        "Detroit: Become Human",
        "Devil May Cry 4 Special Edition",
        "Divinity: Original Sin 2",
        "Divinity: Original Sin Enhanced Edition",
        "DOOM",
        "DOOM Eternal",
        "Dragon's Dogma 2",
        "Dragon's Dogma: Dark Arisen",
        "Dying Light",
        "Echoes of the End: Enhanced Edition",
        "ELDEN RING",
        "The Elder Scrolls IV: Oblivion Remastered",
        "The Elder Scrolls V: Skyrim Special Edition",
        "EvoCreo",
        "Fallout: New Vegas",
        "FINAL FANTASY VII",
        "FINAL FANTASY VII (2013)",
        "Football Life 2026",
        "Football Life 2026 Settings",
        "Football Life 2027",
        "Football Life 2027 Settings",
        "Halo: The Master Chief Collection",
        "Heavy Rain",
        "Hellblade: Senua's Sacrifice",
        "HITMAN World of Assassination",
        "Hogwarts Legacy",
        "Icewind Dale: Enhanced Edition",
        "Kingdom Rush 6: Genesis TD",
        "Metaphor: ReFantazio",
        "mgo2.exe",
        "Middle-earth™: Shadow of Mordor™",
        "Mirror's Edge™ Catalyst",
        "Neverwinter Nights: Enhanced Edition",
        "Nioh 3",
        "Old School RuneScape",
        "ONE PIECE ODYSSEY",
        "Pathfinder: Wrath of the Righteous - Enhanced Edition",
        "Planescape: Torment: Enhanced Edition",
        "Rise of the Tomb Raider",
        "RuneLite",
        "RuneScape",
        "Sacred 2 Remaster",
        "SCARLET NEXUS",
        "Sekiro™: Shadows Die Twice",
        "Shadow of the Tomb Raider",
        "Solasta: Crown of the Magister",
        "STAR WARS Jedi: Fallen Order™",
        "STAR WARS Jedi: Survivor™",
        "Tales of ARISE",
        "Tomb Raider",
        "Warhammer 40,000: Rogue Trader",
        "Where Winds Meet",
        "The Witcher 3: Wild Hunt — Remastered",
    ];

    fn lib(names: &[&str]) -> (Db, Library) {
        let mut db = Db::open_memory().unwrap();
        let scanned: Vec<ScannedGame> =
            names.iter().enumerate().map(|(i, n)| ScannedGame::new(Source::Steam, i.to_string(), *n)).collect();
        db.merge_scan(&scanned, &[Source::Steam]).unwrap();
        let l = Library::new(db.load_all().unwrap());
        (db, l)
    }

    fn search<'a>(l: &'a Library, q: &str) -> Vec<&'a str> {
        let f = Filter { search: q.into(), ..Default::default() };
        l.filter(&f).into_iter().map(|i| l.games[i].display_name()).collect()
    }

    #[test]
    fn search_ranking_on_real_names() {
        let (_db, l) = lib(REAL);
        let top = |q: &str| {
            let f = Filter { search: q.into(), ..Default::default() };
            let found = l.filter(&f);
            l.best_match(q, &found).map_or("<none>", |p| l.games[found[p]].display_name()).to_string()
        };
        assert_eq!(top("doom"), "DOOM");
        assert_eq!(top("tomb"), "Tomb Raider");
        assert_eq!(top("witcher"), "The Witcher 3: Wild Hunt — Remastered");
        assert_eq!(top("skyrim"), "The Elder Scrolls V: Skyrim Special Edition");
        assert_eq!(top("bg3"), "Baldur's Gate 3");
        assert_eq!(top("dos2"), "Divinity: Original Sin 2");
        assert_eq!(top("ff7"), "<none>"); // VII, not 7: no loose match into unrelated titles
        assert_eq!(top("elden"), "ELDEN RING");
        assert_eq!(top("runescape"), "RuneScape");
        assert_eq!(top("osrs"), "Old School RuneScape");
        assert_eq!(top("jedi survivor"), "STAR WARS Jedi: Survivor™");
        assert_eq!(top("baldurs"), "Baldur's Gate 3");
        assert_eq!(top("football 2027"), "Football Life 2027");
        assert_eq!(top("  Hogwarts  "), "Hogwarts Legacy");
        // The games found stay in the sort's order (here by name).
        let tr = search(&l, "tomb raider");
        assert_eq!(tr, vec!["Rise of the Tomb Raider", "Shadow of the Tomb Raider", "Tomb Raider"]);
        let dead = search(&l, "dead");
        assert_eq!(dead.len(), 2, "{dead:?}");
        // Loose acronym matches are kept here: the view decides on them once it knows the games
        // it shows (`search::leave_out_loose`).
        let (_db, l2) = lib(&["Dead Rising 2", "DRAGON QUEST XI S: Echoes of an Elusive Age Definitive Edition"]);
        assert_eq!(search(&l2, "dead").len(), 2);
        assert_eq!(search(&l2, "dqxi"), ["DRAGON QUEST XI S: Echoes of an Elusive Age Definitive Edition"]);
        assert!(search(&l, "zzzz").is_empty());
        assert!(search(&l, "e").len() > 20);
    }

    #[test]
    fn platform_collections_follow_sources() {
        let mut games = vec![];
        for (i, (name, platform)) in
            [("Gran", "sony_playstation2"), ("Zelda", "nintendo_gamecube"), ("Kart", "nintendo_gamecube")]
                .iter()
                .enumerate()
        {
            let mut g = Game::blank(name);
            g.id = i as GameId + 1;
            g.source = Source::Emulator;
            g.emu = Some(EmuRef { platform: platform.to_string(), ..Default::default() });
            games.push(g);
        }
        // A game whose platform was set by hand to a console name counts too.
        let mut hand = Game::blank("Hand");
        hand.id = 10;
        hand.platform = Some("Sony PlayStation 2".into());
        games.push(hand);
        let l = Library::new(games);
        assert_eq!(l.platforms_present(), vec!["nintendo_gamecube".to_string(), "sony_playstation2".to_string()]);
        let cs = l.collections();
        let names: Vec<&str> = cs.iter().map(|c| c.name.as_str()).collect();
        let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
        assert!(
            at("Emulators") < at("Nintendo GameCube") && at("Nintendo GameCube") < at("Sony PlayStation 2"),
            "{names:?}"
        );
        let ps2 = &cs[at("Sony PlayStation 2")];
        assert_eq!(ps2.key(), "platform:sony_playstation2");
        let in_ps2: Vec<&str> = l.collection_games(ps2).into_iter().map(|i| l.games[i].name.as_str()).collect();
        assert_eq!(in_ps2, vec!["Gran", "Hand"]);
    }

    #[test]
    fn user_collections_are_controller_collections() {
        let (_db, mut l) = lib(&["A", "B", "C"]);
        let ids: Vec<GameId> = l.games.iter().map(|g| g.id).collect();
        let g0 = l.generation;
        l.set_user_collections(vec![
            UserCollection { id: 4, name: "Picks".into(), games: vec![ids[2], ids[0]], rule: None },
            UserCollection { id: 5, name: "Empty".into(), ..Default::default() },
            UserCollection {
                id: 6,
                name: "Bs".into(),
                rule: Some(user::SmartRule { search: "b".into(), ..Default::default() }),
                ..Default::default()
            },
        ]);
        assert!(l.generation > g0);
        let cs = l.collections();
        let picks = cs.iter().find(|c| c.name == "Picks").unwrap();
        assert_eq!(picks.key(), "coll:4");
        let names: Vec<&str> = l.collection_games(picks).into_iter().map(|i| l.games[i].name.as_str()).collect();
        assert_eq!(names, ["A", "C"]);
        assert!(!cs.iter().any(|c| c.name == "Empty"), "empty collections are left out");
        let bs = cs.iter().find(|c| c.name == "Bs").unwrap();
        assert_eq!(l.collection_games(bs).len(), 1);
        // A filter on a collection value is just a filter.
        let f = Filter { collection: Some(picks.clone()), ..Default::default() };
        assert_eq!(l.filter(&f).len(), 2);
    }

    #[test]
    fn tags_are_deduped_and_collections_unique() {
        let (db, mut l) = lib(&["A", "B", "C"]);
        let ids: Vec<GameId> = l.games.iter().map(|g| g.id).collect();
        for (id, tags) in ids.iter().zip([vec!["RPG"], vec!["rpg"], vec!["RPG", "Co-op"]]) {
            let tags: Vec<String> = tags.into_iter().map(String::from).collect();
            db.set_tags(*id, &tags).unwrap();
            l.update(*id, |g| g.tags = tags.clone());
        }
        // "RPG" and "rpg" are one tag (the spelling most games use), like the explorer shows it.
        let tags = l.all_tags();
        assert_eq!(tags, vec!["Co-op", "RPG"]);
        // Filtering by either spelling finds all three RPGs, and so does the tag collection.
        for t in ["RPG", "rpg", "Rpg"] {
            let f = Filter { tags: vec![t.into()], ..Default::default() };
            assert_eq!(l.filter(&f).len(), 3, "{t}");
        }
        let f = Filter { tags: vec!["rpg".into(), "CO-OP".into()], ..Default::default() };
        assert_eq!(l.filter(&f).len(), 1);
        let rpg = l.collections().into_iter().find(|c| c.name == "RPG").unwrap();
        assert_eq!(l.collection_games(&rpg).len(), 3);
        assert_eq!(normalize_tags(vec![" RPG ".into(), "rpg".into(), "".into(), "Co-op".into()]), vec!["RPG", "Co-op"]);
        assert!(tag_eq("Ärger", "äRGER"));
        let keys: Vec<String> = l.collections().iter().map(|c| c.key()).collect();
        let mut uniq = keys.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(keys.len(), uniq.len(), "{keys:?}");
    }

    #[test]
    fn sorting_by_achievements_puts_the_most_complete_first_and_games_without_last() {
        let mut games = vec![];
        for (i, name) in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta"].into_iter().enumerate() {
            let mut g = Game::blank(name);
            g.id = i as GameId + 1;
            g.sort_name = name.to_lowercase();
            games.push(g);
        }
        let mut l = Library::new(games);
        // Beta 50 %, Gamma 100 %, Delta 50 % with more unlocked, Epsilon 0 %; Alpha and Zeta: none.
        let counts: HashMap<GameId, (u32, u32)> = [(2, (5, 10)), (3, (4, 4)), (4, (20, 40)), (5, (0, 30))].into();
        let g0 = l.generation;
        let v0 = l.view_generation(SortBy::Achievements);
        l.set_achievement_counts(std::sync::Arc::new(counts));
        assert_ne!(l.view_generation(SortBy::Achievements), v0, "views sorted by achievements recompute");
        assert_eq!((l.generation, l.view_generation(SortBy::Name)), (g0, g0), "others don't");
        let names = |v: &[usize]| v.iter().map(|&i| l.games[i].name.clone()).collect::<Vec<_>>();
        let mut v: Vec<usize> = (0..l.games.len()).collect();
        l.sort(&mut v, SortBy::Achievements, false);
        assert_eq!(names(&v), ["Gamma", "Delta", "Beta", "Epsilon", "Alpha", "Zeta"]);
        l.sort(&mut v, SortBy::Achievements, true);
        assert_eq!(names(&v), ["Epsilon", "Beta", "Delta", "Gamma", "Alpha", "Zeta"], "without a count: still last");
    }

    #[test]
    fn sorting_by_time_to_beat_puts_the_shortest_first_and_games_without_last() {
        let h = 3600;
        let mut games = vec![];
        // Main story, or the next time known when it is missing.
        let times = [
            None,
            Some((Some(10 * h), None)),
            Some((None, Some(3 * h))),
            Some((Some(3 * h), None)),
            Some((Some(50 * h), None)),
        ];
        for (i, (name, t)) in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"].into_iter().zip(times).enumerate() {
            let mut g = Game::blank(name);
            g.id = i as GameId + 1;
            g.sort_name = name.to_lowercase();
            g.meta.time_to_beat = t.map(|(main, extra)| crate::model::TimeToBeat { main, extra, ..Default::default() });
            games.push(g);
        }
        let l = Library::new(games);
        let names = |v: &[usize]| v.iter().map(|&i| l.games[i].name.clone()).collect::<Vec<_>>();
        let mut v: Vec<usize> = (0..l.games.len()).collect();
        l.sort(&mut v, SortBy::TimeToBeat, false);
        assert_eq!(names(&v), ["Delta", "Gamma", "Beta", "Epsilon", "Alpha"], "same time: by name");
        l.sort(&mut v, SortBy::TimeToBeat, true);
        assert_eq!(names(&v), ["Epsilon", "Beta", "Delta", "Gamma", "Alpha"], "without one: still last");
    }

    /// `all_tags`: one entry per tag whatever its case, in case-insensitive order; the spelling
    /// most games use, ties going to the first spelling in sort order.
    #[test]
    fn all_tags_order_and_spelling_ties() {
        let mut games = vec![];
        for (i, tags) in
            [vec!["zed", "Beta"], vec!["Zed"], vec!["beta"], vec!["ärger", "Alpha"], vec!["Ärger"], vec!["Beta"]]
                .into_iter()
                .enumerate()
        {
            let mut g = Game::blank(&format!("G{i}"));
            g.id = i as GameId + 1;
            g.tags = tags.into_iter().map(String::from).collect();
            games.push(g);
        }
        let l = Library::new(games);
        // "Beta" ×2 beats "beta"; "Zed"/"zed" and "Ärger"/"ärger" tie: the first in byte order.
        assert_eq!(l.all_tags(), vec!["Alpha", "Beta", "Zed", "Ärger"]);
    }

    #[test]
    fn new_sorts_keep_missing_values_last() {
        let (_db, mut l) = lib(&["A", "B", "C", "D"]);
        let ids: Vec<GameId> = l.games.iter().map(|g| g.id).collect();
        l.update(ids[0], |g| g.size_bytes = Some(10));
        l.update(ids[1], |g| g.size_bytes = Some(30));
        l.update(ids[2], |g| g.edits.user_score = Some(90));
        l.update(ids[3], |g| g.edits.user_score = Some(40));
        l.update(ids[0], |g| g.meta.release_date = Some("2020-05-02".into()));
        l.update(ids[1], |g| g.meta.release_year = Some(2020));
        l.update(ids[2], |g| g.meta.release_date = Some("2021-01-01".into()));
        l.update(ids[3], |g| g.edits.completion = Some(CompletionStatus::Beaten));
        l.update(ids[2], |g| g.edits.completion = Some(CompletionStatus::Playing));
        let order = |l: &Library, by: SortBy, desc: bool| {
            let mut v: Vec<usize> = (0..l.games.len()).collect();
            l.sort(&mut v, by, desc);
            v.into_iter().map(|i| l.games[i].name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(&l, SortBy::InstallSize, false), ["B", "A", "C", "D"]);
        assert_eq!(order(&l, SortBy::InstallSize, true), ["A", "B", "C", "D"], "no size: last both ways");
        assert_eq!(order(&l, SortBy::UserScore, false), ["C", "D", "A", "B"]);
        assert_eq!(order(&l, SortBy::ReleaseYear, false), ["C", "A", "B", "D"], "full date beats the year");
        assert_eq!(order(&l, SortBy::Completion, false), ["C", "D", "A", "B"], "status order, not set last");
        assert_eq!(order(&l, SortBy::Completion, true), ["D", "C", "A", "B"]);
        // Every change above counts as modified; the last one touched C.
        assert!(l.games.iter().all(|g| g.modified.is_some()));
        l.update(ids[1], |g| g.playtime_secs = 99);
        let before = l.get(ids[1]).unwrap().modified;
        l.update(ids[1], |g| g.playtime_secs = 100);
        assert_eq!(l.get(ids[1]).unwrap().modified, before, "play time is not a modification");
    }

    #[test]
    fn the_db_remembers_when_a_game_changed() {
        let (db, _) = lib(&["A", "B"]);
        let all = db.load_all().unwrap();
        assert!(all.iter().all(|g| g.modified.is_none()));
        db.set_favorite(all[0].id, true).unwrap();
        db.set_play_stats(all[1].id, 60, 1, None).unwrap();
        let all = db.load_all().unwrap();
        assert!(all[0].modified.is_some_and(|t| t > 1_700_000_000));
        assert!(all[1].modified.is_none(), "play statistics don't count");
        // Writing the same value again isn't a change either.
        let t = all[0].modified;
        db.set_favorite(all[0].id, true).unwrap();
        assert_eq!(db.load_all().unwrap()[0].modified, t);
    }

    #[test]
    fn filters_and_sorts() {
        let (db, mut l) = lib(&["The Beta", "alpha", "Gamma"]);
        let id = |l: &Library, n: &str| l.games.iter().find(|g| g.name == n).unwrap().id;
        let beta = id(&l, "The Beta");
        let gamma = id(&l, "Gamma");
        db.set_hidden(gamma, true).unwrap();
        db.set_favorite(beta, true).unwrap();
        db.set_user_name(id(&l, "alpha"), Some("Zeta")).unwrap();
        l.replace(db.load_all().unwrap());
        let names = |v: Vec<usize>, l: &Library| {
            v.into_iter().map(|i| l.games[i].display_name().to_string()).collect::<Vec<_>>()
        };
        let f = Filter::default();
        assert_eq!(names(l.filter(&f), &l), vec!["The Beta", "Zeta"]);
        let f = Filter { show_hidden: true, ..Default::default() };
        assert_eq!(names(l.filter(&f), &l), vec!["The Beta", "Gamma", "Zeta"]);
        let f = Filter { show_hidden: true, descending: true, ..Default::default() };
        assert_eq!(names(l.filter(&f), &l), vec!["Zeta", "Gamma", "The Beta"]);
        let f = Filter { favorites_only: true, ..Default::default() };
        assert_eq!(names(l.filter(&f), &l), vec!["The Beta"]);
        // Searching finds games by their custom name, not the hidden one.
        let f = Filter { search: "zeta".into(), ..Default::default() };
        assert_eq!(names(l.filter(&f), &l), vec!["Zeta"]);
        let f = Filter { search: "gamma".into(), ..Default::default() };
        assert!(l.filter(&f).is_empty());
        // Collections skip hidden games; a store with fewer than MIN_STORE_GAMES games gets no
        // collection of its own (its games are in All Games).
        assert!(!l.collections().iter().any(|c| c.kind == CollectionKind::Source(Source::Steam)));
        let all = Collection { kind: CollectionKind::All, name: String::new() };
        assert_eq!(l.collection_games(&all).len(), 2);
    }

    /// Accented names sort with their base letter (sort keys keep the accents).
    #[test]
    fn accented_names_sort_among_their_letter() {
        let (_db, l) = lib(&["Yakuza 0", "Ōkami HD", "Outer Wilds", "Élan Vital", "Elden Ring", "Okami"]);
        let mut v: Vec<usize> = (0..l.games.len()).collect();
        l.sort(&mut v, SortBy::Name, false);
        let names: Vec<&str> = v.iter().map(|&i| l.games[i].name.as_str()).collect();
        assert_eq!(names, ["Élan Vital", "Elden Ring", "Okami", "Ōkami HD", "Outer Wilds", "Yakuza 0"]);
    }

    /// Reversing a sort flips its value only: games with the same value stay A to Z.
    #[test]
    fn reversing_keeps_equal_values_in_name_order() {
        let (_db, mut l) = lib(&["Tales", "Solasta", "Scarlet", "Mass Effect", "Doom"]);
        for g in l.games.clone() {
            let year = if g.name == "Doom" { 2016 } else { 2021 };
            l.update(g.id, |g| g.meta.release_year = Some(year));
        }
        let order = |l: &Library, by: SortBy, desc: bool| {
            let mut v: Vec<usize> = (0..l.games.len()).collect();
            l.sort(&mut v, by, desc);
            v.into_iter().map(|i| l.games[i].name.clone()).collect::<Vec<_>>()
        };
        let newest = ["Mass Effect", "Scarlet", "Solasta", "Tales", "Doom"];
        assert_eq!(order(&l, SortBy::ReleaseYear, false), newest);
        assert_eq!(order(&l, SortBy::ReleaseYear, true), ["Doom", "Mass Effect", "Scarlet", "Solasta", "Tales"]);
        // The same with every game equal (one scan: the same added time).
        assert_eq!(order(&l, SortBy::Added, true), order(&l, SortBy::Added, false));
    }

    /// Another PC's games weren't added here at any time: no "Recently added" begins or ends with them.
    #[test]
    fn games_of_another_pc_are_never_the_newest_nor_the_oldest() {
        let game = |id, name: &str, added| Game { id, added, source_id: name.into(), ..Game::blank(name) };
        let l = Library::new(vec![game(1, "Theirs", 0), game(2, "Old", 5), game(3, "New", 9)]);
        for (by, desc) in [SortBy::Added, SortBy::Modified].into_iter().flat_map(|by| [(by, false), (by, true)]) {
            let mut v = vec![0, 1, 2];
            l.sort(&mut v, by, desc);
            assert_eq!(v, if desc { [1, 2, 0] } else { [2, 1, 0] });
        }
    }

    /// Sort by Source is A to Z by the names the sidebar shows, not the order sources were added
    /// to Lodestar in.
    #[test]
    fn sources_sort_by_their_name() {
        let games: Vec<Game> =
            [(Source::Steam, "A"), (Source::Gog, "B"), (Source::Epic, "C"), (Source::BattleNet, "D")]
                .into_iter()
                .zip(1..)
                .map(|((source, name), id)| Game { id, source, source_id: name.into(), ..Game::blank(name) })
                .collect();
        let l = Library::new(games);
        let mut v: Vec<usize> = (0..l.games.len()).collect();
        l.sort(&mut v, SortBy::Source, false);
        let names: Vec<&str> = v.iter().map(|&i| l.games[i].source_name()).collect();
        assert_eq!(names, ["Battle.net", "Epic Games", "GOG", "Steam"]);
    }

    /// Sort by User score goes by the stars the User score filter shows: a star rating counts
    /// like a score.
    #[test]
    fn user_score_counts_star_ratings() {
        let (_db, mut l) = lib(&["Rated five", "Score 95", "Score 70", "Rated two", "Unrated"]);
        for g in l.games.clone() {
            l.update(g.id, |g| match g.name.as_str() {
                "Rated five" => g.user_rating = Some(5),
                "Rated two" => g.user_rating = Some(2),
                "Unrated" => {}
                n => g.edits.user_score = n[6..].parse().ok(),
            });
        }
        let order = |desc: bool| {
            let mut v: Vec<usize> = (0..l.games.len()).collect();
            l.sort(&mut v, SortBy::UserScore, desc);
            v.into_iter().map(|i| l.games[i].name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(order(false), ["Rated five", "Score 95", "Score 70", "Rated two", "Unrated"]);
        assert_eq!(order(true), ["Rated two", "Score 70", "Score 95", "Rated five", "Unrated"]);
    }

    /// Games never played stay at the end of Last played, Play time and Play count, also when
    /// the sort is reversed.
    #[test]
    fn never_played_games_stay_last() {
        let (_db, mut l) = lib(&["Never A", "Old", "New", "Never B"]);
        for g in l.games.clone() {
            let (last, secs, count) = match g.name.as_str() {
                "Old" => (Some(100), 60, 1),
                "New" => (Some(200), 600, 3),
                _ => (None, 0, 0),
            };
            l.update(g.id, |g| (g.last_played, g.playtime_secs, g.play_count) = (last, secs, count));
        }
        for by in [SortBy::LastPlayed, SortBy::Playtime, SortBy::PlayCount] {
            let order = |desc: bool| {
                let mut v: Vec<usize> = (0..l.games.len()).collect();
                l.sort(&mut v, by, desc);
                v.into_iter().map(|i| l.games[i].name.as_str()).collect::<Vec<_>>()
            };
            assert_eq!(order(false), ["New", "Old", "Never A", "Never B"], "{by:?}");
            assert_eq!(order(true), ["Old", "New", "Never A", "Never B"], "{by:?} reversed");
        }
    }

    /// Numbers in names sort by their value ("Crystal Sky 44" before "Crystal Sky 120").
    #[test]
    fn numbers_in_names_sort_by_value() {
        let (_db, l) = lib(&["Crystal Sky 120", "Crystal Sky 44", "Crystal Sky 11", "Dark Star 9"]);
        let mut v: Vec<usize> = (0..l.games.len()).collect();
        l.sort(&mut v, SortBy::Name, true);
        let names: Vec<&str> = v.iter().map(|&i| l.games[i].name.as_str()).collect();
        assert_eq!(names, ["Dark Star 9", "Crystal Sky 120", "Crystal Sky 44", "Crystal Sky 11"]);
    }

    /// A search narrows the games; it doesn't replace the chosen sort with its own ranking.
    #[test]
    fn search_keeps_the_chosen_sort() {
        let (_db, mut l) = lib(&["Doom", "Doom Eternal", "Final Doom", "Quake"]);
        for (n, hours) in [("Doom", 1), ("Doom Eternal", 30), ("Final Doom", 5), ("Quake", 50)] {
            let id = l.games.iter().find(|g| g.name == n).unwrap().id;
            l.update(id, |g| g.playtime_secs = hours * 3600);
        }
        let names = |f: &Filter| l.filter(f).into_iter().map(|i| l.games[i].name.as_str()).collect::<Vec<_>>();
        let f = Filter { search: "doom".into(), sort: SortBy::Playtime, ..Default::default() };
        assert_eq!(names(&f), ["Doom Eternal", "Final Doom", "Doom"]);
        let f = Filter { descending: true, ..f };
        assert_eq!(names(&f), ["Doom", "Final Doom", "Doom Eternal"]);
        let f = Filter { sort: SortBy::Name, descending: false, ..f };
        assert_eq!(names(&f), ["Doom", "Doom Eternal", "Final Doom"]);
        let f = Filter { descending: true, ..f };
        assert_eq!(names(&f), ["Final Doom", "Doom Eternal", "Doom"]);
        // The closest name is still known, wherever the sort puts it.
        let f = Filter { sort: SortBy::Playtime, descending: false, ..f };
        let found = l.filter(&f);
        assert_eq!(l.best_match("doom", &found).map(|p| l.games[found[p]].name.as_str()), Some("Doom"));
        assert_eq!(l.best_match("  ", &found), None);
        assert_eq!(l.best_match("zzzz", &found), None);
    }

    /// Console collections match games whose platform is only a name ("PlayStation 2"), also
    /// after an edit changes it: the resolved name is kept per game and must follow `update`.
    #[test]
    fn console_collections_follow_a_platform_changed_by_update() {
        let mut a = Game::blank("A");
        a.id = 1;
        a.platform = Some("PlayStation 2".into());
        let mut b = Game::blank("B");
        b.id = 2;
        b.platform = Some("windows".into());
        let mut l = Library::new(vec![a, b]);
        let ps2 = Collection { kind: CollectionKind::Platform("sony_playstation2".into()), name: "PS2".into() };
        let ids = |l: &Library| l.collection_games(&ps2).into_iter().map(|i| l.games[i].id).collect::<Vec<_>>();
        assert_eq!(ids(&l), [1]);
        l.update(2, |g| g.platform = Some("Sony PlayStation 2".into()));
        assert_eq!(ids(&l), [1, 2]);
        l.update(1, |g| g.platform = None);
        assert_eq!(ids(&l), [2]);
        let f = Filter { collection: Some(ps2.clone()), ..Default::default() };
        assert_eq!(l.filter(&f).into_iter().map(|i| l.games[i].id).collect::<Vec<_>>(), [2], "the filtered view too");
    }
}
