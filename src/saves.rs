//! Save backups: copies of games' save files, zipped into a folder the player chooses, and
//! restoring one of them without ever damaging the saves that are there now.
//!
//! * `walk`: a save-location pattern → the files on disk, never following a link.
//! * `archive`: one backup = one zip with an index (`lodestar-backup.json`: every file's size,
//!   time and SHA-256); written as `.part`, read back and checked, then renamed.
//! * `manifest`: Ludusavi's save-location list, fetched rarely and conditionally, cached.
//! * `find`: a game's save folders (the list's paths in its prefix / home, the player's own).
//! * `report`: `lodestar --save-backups-report`, every game's saves or why none were found.
//! * `contents`: what a backup holds, from its index (the Save backups page).
//! * `store`: the backup folder's layout, listing, and the limits.
//! * `restore`: putting a backup back without ever damaging the current saves (stage, verify,
//!   journal, atomic swap, rollback, recovery after a crash).
//! * `received`: saves that go to another of the player's PCs, or come from one: what may, and who has the
//!   newer ones.
//! * `worker`: the one thread that does all of it, in turn.
//!
//! Off until the player switches it on (Settings → Save backups).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod aim;
pub mod archive;
pub mod away;
pub mod changes;
pub mod contents;
pub mod emu;
pub mod find;
pub mod learn;
pub mod lutris;
pub mod manifest;
pub mod names;
pub mod number;
pub mod online;
#[allow(dead_code)] // (Used once PCs ask each other for saves.)
pub mod received;
pub mod report;
pub mod restore;
pub mod rules;
pub mod store;
pub mod walk;
pub mod worker;

/// A store's cloud by the list's name for it: "Steam Cloud", "GOG Galaxy" …
pub fn cloud_name(store: &str) -> &'static str {
    match store {
        "steam" => "Steam Cloud",
        "gog" | "gogGalaxy" => "GOG Galaxy",
        "epic" | "legendary" => "Epic Games' cloud",
        "origin" | "ea" => "The EA app",
        "uplay" => "Ubisoft Connect",
        "prime" => "Amazon Games",
        _ => "The store's cloud",
    }
}

/// Words both modes use: the note on a game whose store's cloud keeps its saves too (`heroic`:
/// Heroic syncs them, with no question when the game starts).
pub fn cloud_note(store: &str, heroic: bool) -> String {
    if heroic {
        return format!(
            "Heroic syncs this game's saves with {} when the game starts, and may put the cloud's copy back over a \
             restored older save. Before restoring one, turn off \"Sync saves\" for the game in Heroic.",
            cloud_name(store)
        );
    }
    format!(
        "{} also keeps this game's saves, and may put its own copy back when the game starts. If it asks which \
         saves to keep, choose the ones on this computer.",
        cloud_name(store)
    )
}

/// The same before restoring, for a game (or several) not looked at yet: said when the store or
/// Heroic may keep its saves.
pub const CLOUD_MAYBE: &str = "If a store or Heroic keeps saves in its cloud too, it may put its own copy back when \
                               the game starts. If it asks which saves to keep, choose the ones on this computer.";

/// The heading over the cloud sources the player may back up anyway, in both modes.
pub const CLOUD_HEADING: &str = "Also back up games whose saves are kept in the cloud";
pub const CLOUD_HELP: &str = "These games' saves are already kept in the cloud, so they are left out of \"Back up \
                              all\" and backups after playing. Turn a source on to back its games up here too. \
                              Backing up one game from its Save backups always works.";

/// Said when no game in the library has its saves kept in a cloud.
pub const CLOUD_NONE: &str = "None of your games' saves are kept in a store's cloud here, so all are backed up.";
pub const CLOUD_COUNTING: &str = "Counting your games…";

/// The cloud sources Settings offers, with their games when counted (`counts`: by source, as the
/// backup thread counted them): those with games, and any the player turned on.
pub fn cloud_choices(c: &SavesConfig, counts: Option<&[(CloudSource, usize)]>) -> Vec<(CloudSource, Option<usize>)> {
    let backed = c.cloud_backed();
    CloudSource::ALL
        .into_iter()
        .filter_map(|s| {
            let n = counts.map(|v| v.iter().find(|(x, _)| *x == s).map_or(0, |(_, n)| *n));
            (backed.contains(&s) || n.is_some_and(|n| n > 0)).then_some((s, n))
        })
        .collect()
}

/// What keeps a game's saves in its cloud, as the player may choose to back its games up anyway
/// (Settings → Save backups → Advanced).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CloudSource {
    Steam,
    Ea,
    Ubisoft,
    /// Epic's own launcher.
    Epic,
    /// Heroic, for its games with "Sync saves" on.
    Heroic,
}

impl CloudSource {
    pub const ALL: [CloudSource; 5] =
        [CloudSource::Steam, CloudSource::Ea, CloudSource::Ubisoft, CloudSource::Epic, CloudSource::Heroic];

    /// Its word in config.toml (`cloud_sources`).
    pub fn key(self) -> &'static str {
        match self {
            CloudSource::Steam => "steam",
            CloudSource::Ea => "ea_app",
            CloudSource::Ubisoft => "ubisoft",
            CloudSource::Epic => "epic",
            CloudSource::Heroic => "heroic",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CloudSource::Steam => "Steam",
            CloudSource::Ea => "EA app",
            CloudSource::Ubisoft => "Ubisoft Connect",
            CloudSource::Epic => "Epic Games Launcher",
            CloudSource::Heroic => "Heroic",
        }
    }

    /// Its line in Settings, with the games it keeps when they're counted: "Steam (30 games)",
    /// "Heroic (2 games with sync on)".
    pub fn label(self, games: Option<usize>) -> String {
        let sync = if self == CloudSource::Heroic { " with sync on" } else { "" };
        match games {
            Some(1) => format!("{} (1 game{sync})", self.name()),
            Some(n) => format!("{} ({n} games{sync})", self.name()),
            None if sync.is_empty() => self.name().to_string(),
            None => format!("{} (games{sync})", self.name()),
        }
    }

    /// The source of the list's store name `store` (`heroic`: Heroic runs the game and syncs it).
    pub fn of(store: &str, heroic: bool) -> Option<CloudSource> {
        if heroic {
            return Some(CloudSource::Heroic);
        }
        match store {
            "steam" => Some(CloudSource::Steam),
            "ea" | "origin" => Some(CloudSource::Ea),
            "uplay" => Some(CloudSource::Ubisoft),
            "epic" | "legendary" => Some(CloudSource::Epic),
            _ => None,
        }
    }
}
pub const UNKNOWN_GAME: &str = "Lodestar doesn't know where this game keeps its saves. Add its save folder.";
/// Said after [`UNKNOWN_GAME`] for a game whose Wine prefix other games use too.
pub const SHARED_PREFIX_NOTE: &str =
    "Its Wine prefix may hold other games too, so Lodestar doesn't guess which folders there are this game's.";
/// A Minecraft instance without worlds.
pub const NO_WORLDS: &str = "This Minecraft instance has no worlds yet.";
/// [`UNKNOWN_GAME`] for one Lodestar has never seen played: it may just have no saves yet.
pub const NOT_PLAYED: &str = "Lodestar hasn't seen this game played yet.";
pub const NOT_PLAYED_ADD: &str = "If you already have saves, add its save folder.";
pub const REGISTRY_GAME: &str =
    "This game keeps its progress in the Windows registry, not in files. Lodestar can't back that up yet.";
/// Said by the folders found of such a game.
pub const REGISTRY_TOO: &str = "Part of its progress is in the Windows registry and isn't in its backups.";
/// … and of an emulated game.
pub const NO_STATES: &str = "Save states aren't backed up, only the saves made in the game itself.";
/// The tag at Save backups' headings, and what it means.
pub const EXPERIMENTAL: &str = "Experimental";
pub const EXPERIMENTAL_NOTE: &str = "Save backups are new, and Lodestar may miss some games' saves. Keep a copy of your \
                                     own of any save you can't lose.";
pub const LOCKED_NOTE: &str = "Another Lodestar is busy with save backups. Try again in a moment.";
pub const RESTORE_NOTE: &str = "The save files it replaces are backed up first: restoring that backup puts them back. \
                                 Files it adds stay, and so do save files here that it doesn't have.";

/// Everything found of a game is what the save-location list calls settings.
pub const ONLY_SETTINGS: &str = "Only this game's settings were found, not its saves.";
/// … and of a backup.
pub const SETTINGS_BACKUP: &str = "This backup has only the game's settings, not its saves.";
/// … and what about its saves (`registry`: its progress is in the Windows registry).
pub fn only_settings_more(registry: bool) -> &'static str {
    if registry {
        "Its progress is in the Windows registry, which Lodestar can't back up yet."
    } else {
        "If you have saved in it, add its save folder."
    }
}

/// Settings → Save backups (`[save_backups]` in config.toml).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavesConfig {
    /// Save backups are on (off for everyone until switched on).
    pub enabled: bool,
    /// Back up a game's saves when it closes. On with `when` too: an older Lodestar, which
    /// knows only this, then backs up after playing.
    pub after_play: bool,
    /// When saves are backed up, when it isn't each time a game closes ([`rules::When::code`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub when: String,
    /// Mark the games whose saves are backed up (a floppy disk with a tick in the list, on the
    /// game page).
    pub show_mark: bool,
    /// … in the game list, and on the game's page (none there without `show_mark`).
    #[serde(skip_serializing_if = "Clone::clone")]
    pub mark_list: bool,
    #[serde(skip_serializing_if = "Clone::clone")]
    pub mark_page: bool,
    /// The cloud sources ([`CloudSource::key`]) whose games are backed up with the others and
    /// after playing too. Not named: those games are backed up only one by one, by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cloud_sources: Vec<String>,
    /// The backup folder (None: [`default_folder`]).
    pub folder: Option<PathBuf>,
    /// Backups kept per game (0 = no limit). With `keep_for`, 0: an older Lodestar, which knows
    /// only this, then removes none.
    pub keep: u32,
    /// How long backups are kept when it isn't a number of them ([`rules::Keep::code`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keep_for: String,
    /// MB per game (None = no limit).
    pub game_limit_mb: Option<u64>,
    /// MB in total (None = no limit).
    pub total_limit_mb: Option<u64>,
    /// Games with a choice of their own for when they're backed up and how long backups are kept,
    /// by game key as `own`.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub games: std::collections::BTreeMap<String, GameRules>,
    /// The player's own save folders, by game key (`<source>-<source id>`, as the backup
    /// folders are named), so they stay with the game as its backups do.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub own: std::collections::BTreeMap<String, Vec<PathBuf>>,
    /// Folders and files Lodestar found for a game that the player left out of its backups, by
    /// game key as `own`.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub off: std::collections::BTreeMap<String, Vec<PathBuf>>,
    /// The folders in `own` the player said are right: no line says they may not be ([`find::doubt`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fine: Vec<PathBuf>,
    /// Games whose Lutris number was another game's, by that number's key ([`number`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub numbers: std::collections::BTreeMap<String, Vec<number::Holder>>,
    /// The name Lutris gave the game `own` and `off` were set for, by their key: a number may
    /// become another game's, and a game added again has another number.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub names: std::collections::BTreeMap<String, String>,
    /// Backups of a game that isn't in the library which the player restored to one that is, by the key
    /// they are kept under.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub given: std::collections::BTreeMap<String, Given>,
}

/// The game backups were given to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Given {
    /// Its key, and the name its launcher had for it: a Lutris number can be another game's later.
    pub to: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The save folders it got with them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<PathBuf>,
}

/// One game's own choices (empty: the same as all games).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameRules {
    /// The game's name when they were chosen: a game added to the library again has another id,
    /// and still finds them by it (as it finds its backups).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// [`rules::When::code`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub when: String,
    /// [`rules::Keep::code`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keep: String,
}

impl GameRules {
    /// Nothing chosen.
    pub fn is_empty(&self) -> bool {
        self.when.is_empty() && self.keep.is_empty()
    }

    pub fn when(&self) -> Option<rules::When> {
        rules::When::parse(&self.when)
    }

    /// One this Lodestar doesn't know (a newer one's) keeps every backup.
    pub fn keep(&self) -> Option<rules::Keep> {
        if self.keep.is_empty() {
            return None;
        }
        Some(rules::Keep::parse(&self.keep).unwrap_or(rules::Keep::Last(0)))
    }
}

impl Default for SavesConfig {
    fn default() -> Self {
        SavesConfig {
            enabled: false,
            after_play: true,
            when: String::new(),
            show_mark: true,
            mark_list: true,
            mark_page: true,
            cloud_sources: vec![],
            folder: None,
            keep: 5,
            keep_for: String::new(),
            game_limit_mb: Some(2048),
            total_limit_mb: Some(20 * 1024),
            games: Default::default(),
            own: Default::default(),
            fine: vec![],
            off: Default::default(),
            numbers: Default::default(),
            names: Default::default(),
            given: Default::default(),
        }
    }
}

impl SavesConfig {
    /// The cloud sources whose games are backed up with the others too.
    pub fn cloud_backed(&self) -> Vec<CloudSource> {
        CloudSource::ALL.into_iter().filter(|s| self.cloud_sources.iter().any(|k| k == s.key())).collect()
    }

    /// Back up `s`'s games with the others, or not.
    pub fn set_cloud(&mut self, s: CloudSource, on: bool) {
        self.cloud_sources.retain(|k| k != s.key());
        if on {
            self.cloud_sources.push(s.key().to_string());
            let order = |k: &String| CloudSource::ALL.iter().position(|s| s.key() == k);
            self.cloud_sources.sort_by_key(order);
        }
    }

    /// The game list marks the games that are backed up.
    pub fn marks_list(&self) -> bool {
        self.enabled && self.show_mark && self.mark_list
    }

    /// A game's page has the mark, and says when its saves changed since.
    pub fn marks_page(&self) -> bool {
        self.enabled && self.show_mark && self.mark_page
    }

    /// When games' saves are backed up on their own.
    pub fn when(&self) -> rules::When {
        if self.after_play { rules::When::parse(&self.when).unwrap_or_default() } else { rules::When::ByHand }
    }

    pub fn set_when(&mut self, w: rules::When) {
        self.after_play = w != rules::When::ByHand;
        let usual = matches!(w, rules::When::AfterPlay | rules::When::ByHand);
        self.when = if usual { String::new() } else { w.code() };
    }

    /// Some games are backed up once a day or a week, or when their saves change.
    pub fn timed(&self) -> bool {
        self.when().every().is_some() || self.games.values().any(|g| g.when().is_some_and(|w| w.every().is_some()))
    }

    /// Keep a game's own choices (`key`: [`SavesConfig::key`]); empty ones: the same as all games.
    pub fn set_game_rules(&mut self, key: &str, r: GameRules) {
        if r.is_empty() {
            self.games.remove(key);
        } else {
            self.games.insert(key.to_string(), r);
        }
        // How the rule for all games is written depends on whether a game has its own.
        self.set_keep_rule(self.keep_rule());
    }

    /// How long each game's backups are kept.
    pub fn keep_rule(&self) -> rules::Keep {
        rules::Keep::parse(&self.keep_for).unwrap_or(rules::Keep::Last(self.keep))
    }

    /// An older Lodestar knows only `keep`, for every game: it holds a number only while that is
    /// all there is to know, else 0 (no limit), so that one removes nothing this one would keep.
    pub fn set_keep_rule(&mut self, k: rules::Keep) {
        let own = self.games.values().any(|g| g.keep().is_some());
        (self.keep, self.keep_for) = match k {
            rules::Keep::Last(n) if !own || n == 0 => (n, String::new()),
            k => (0, k.code()),
        };
    }

    pub fn is_default(&self) -> bool {
        *self == SavesConfig::default()
    }

    /// A game's key in `own` and `off` (`<source>-<source id>`).
    pub fn key(&self, g: &crate::model::Game) -> String {
        format!("{}-{}", g.source.key(), self.id_of(g))
    }

    /// The id its backups and choices are kept under.
    pub fn id_of<'a>(&'a self, g: &'a crate::model::Game) -> &'a str {
        self.holder(g).map_or(&g.source_id, |h| &h.id)
    }

    /// What is settled about the game's Lutris number, when it was another game's.
    pub fn holder(&self, g: &crate::model::Game) -> Option<&number::Holder> {
        if self.numbers.is_empty() || !number::reuses(g.source) {
            return None;
        }
        let name = crate::saves_app::name_key(&g.name);
        let all = self.numbers.get(&Self::number_key(g))?;
        let own = all.iter().rfind(|h| crate::saves_app::name_key(&h.name) == name)?;
        // (Renamed, and back: what it had last counts, when the player said that is its own.)
        let linked = number::linked(all, &own.id);
        all.iter().rfind(|h| linked.contains(&h.id))
    }

    /// Of what is one game's ([`linked`](Self::linked)), the key it had last.
    pub fn last_linked(&self, key: &str) -> String {
        let mut v = self.linked(key);
        let at = |k: &String| {
            let mut ids = self.numbers.iter().flat_map(|(n, v)| v.iter().map(move |h| (n, &h.id)));
            ids.position(|(n, id)| n.split_once('-').is_some_and(|(s, _)| k.split_once('-') == Some((s, id))))
        };
        v.sort_by_key(at);
        v.pop().unwrap_or_default()
    }

    /// The key by the game's id as its launcher has it (which may be another game's, [`number`]).
    pub fn number_key(g: &crate::model::Game) -> String {
        format!("{}-{}", g.source.key(), g.source_id)
    }

    /// The names a game's backups are found by. Not the one the player gave it when its number was
    /// another game's: that name may be the other's.
    pub fn names_of<'a>(&self, g: &'a crate::model::Game) -> [&'a str; 2] {
        let own = self.holder(g).is_none_or(|h| h.asks.iter().all(|a| a.same));
        [if own { g.display_name() } else { &g.name }, &g.name]
    }

    /// Which backups under a Lutris number are of a game that has an id of its own.
    pub fn split(&self) -> store::Split {
        let mut split = store::Split::default();
        for (key, h) in self.numbers.iter().flat_map(|(k, v)| v.iter().map(move |h| (k, h))) {
            split.add(key, h.names.iter().chain([&h.name]).map(String::as_str), &h.id);
        }
        split
    }

    /// Keep the name the game's added and left-out folders are for ([`names`](Self::names)).
    pub fn name_folders(&mut self, g: &crate::model::Game) {
        let key = self.key(g);
        if !number::reuses(g.source) || !(self.own.contains_key(&key) || self.off.contains_key(&key)) {
            self.names.remove(&key);
        } else {
            self.names.insert(key, g.name.clone());
        }
    }

    /// A folder no game has any more is doubted again if it is added again ([`fine`](Self::fine)).
    pub fn forget_fine(&mut self) {
        let own = &self.own;
        self.fine.retain(|p| own.values().any(|v| v.contains(p)));
    }

    /// What is kept for a game that shared a number, for [`number::settle`].
    fn other(&self, source: crate::model::Source, h: &number::Holder) -> number::Other {
        let key = format!("{}-{}", source.key(), h.id);
        let [own, off] = [&self.own, &self.off].map(|all| all.get(&key).cloned().unwrap_or_default());
        number::Other { holder: h.clone(), own, off, chosen: self.games.contains_key(&key) }
    }

    /// The keys of what is one game's as the player said: `key` first, then the others.
    pub fn linked(&self, key: &str) -> Vec<String> {
        let mut v = vec![key.to_string()];
        // (`lutris-12-3fa9c1` and `lutris-12` are under `lutris-12`.)
        let Some((source, id)) = key.split_once('-').filter(|_| !self.numbers.is_empty()) else { return v };
        let number = format!("{source}-{}", id.split('-').next().unwrap_or(id));
        let Some(all) = self.numbers.get(&number) else { return v };
        let own = v.remove(0).split_off(source.len() + 1);
        number::linked(all, &own).into_iter().map(|id| format!("{source}-{id}")).collect()
    }

    /// The names of what is one game as the player said, `name`'s among them (`name_key`s).
    pub fn one_by_name(&self, name: &str) -> Vec<String> {
        let name_key = crate::saves_app::name_key;
        let name = name_key(name);
        let mut v = vec![name.clone()];
        for all in self.numbers.values() {
            let names = |h: &number::Holder| -> Vec<String> {
                let was = h.asks.iter().filter(|a| a.same).map(|a| &a.was);
                h.names.iter().chain([&h.name]).chain(was).map(|n| name_key(n)).filter(|n| !n.is_empty()).collect()
            };
            for h in all.iter().filter(|h| names(h).contains(&name)) {
                let one = number::linked(all, &h.id);
                v.extend(all.iter().filter(|o| one.contains(&o.id)).flat_map(names));
            }
        }
        v
    }

    /// The added and left-out folders under `from` are from now on those under `to`, for the game `name`.
    pub fn move_folders(&mut self, from: &str, to: &str, name: &str) {
        for all in [&mut self.own, &mut self.off] {
            for p in all.remove(from).unwrap_or_default() {
                let its = all.entry(to.to_string()).or_default();
                if !its.contains(&p) {
                    its.push(p);
                }
            }
        }
        self.names.remove(from);
        self.names.insert(to.to_string(), name.to_string());
    }

    /// Backups given to the game under `key`.
    pub fn given_to(&self, key: &str) -> Option<&Given> {
        self.given.values().find(|g| g.to == key)
    }

    /// What still has to be settled about it: nothing for a game that is in the list.
    pub fn unsettled(&self, g: &crate::model::Game) -> Option<number::Unsettled> {
        if !number::reuses(g.source) || self.holder(g).is_some() {
            return None;
        }
        let key = self.key(g);
        let folders = self.own.contains_key(&key) || self.off.contains_key(&key);
        let of = self.names.get(&key).filter(|_| folders).or_else(|| self.games.get(&key).map(|r| &r.name));
        let of = of.or_else(|| self.given_to(&key).map(|g| &g.name));
        let name_key = crate::saves_app::name_key;
        let unnamed = folders && !self.names.contains_key(&key);
        let before = match self.own.is_empty() && self.off.is_empty() {
            true => Default::default(),
            false => {
                let id = number::id_for(&g.source_id, &g.name);
                let key = format!("{}-{id}", g.source.key());
                [&self.own, &self.off].map(|all| all.get(&key).cloned().unwrap_or_default()).into()
            }
        };
        let of = of.filter(|n| !n.is_empty() && name_key(n) != name_key(&g.name)).cloned();
        Some(number::Unsettled {
            name: g.name.clone(),
            its_folders: folders && of.is_none() && self.names.contains_key(&key),
            unnamed,
            before,
            folders_of: of,
            others: self.numbers.get(&key).into_iter().flatten().map(|h| self.other(g.source, h)).collect(),
        })
    }

    /// The folder backups go to.
    pub fn folder(&self, paths: &crate::config::Paths) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| default_folder(paths))
    }
}

/// `~/Lodestar Save Backups`: in the home folder, so it is easy to find and copy, and outlives
/// Lodestar's own data. A test home (`LODESTAR_HOME`) keeps it inside that home.
pub fn default_folder(paths: &crate::config::Paths) -> PathBuf {
    if std::env::var_os("LODESTAR_HOME").is_some()
        && let Some(root) = paths.data_dir.parent()
    {
        return root.join("save-backups");
    }
    paths.home.join("Lodestar Save Backups")
}

/// "12.4 MB", "980 KB", "2.1 GB".
/// A limit in MB as the settings show it: "20 GB", "500 MB".
pub fn mb_label(mb: u64) -> String {
    if mb >= 1024 && mb.is_multiple_of(1024) { format!("{} GB", mb / 1024) } else { format!("{mb} MB") }
}

pub fn size_label(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < K {
        format!("{bytes} bytes")
    } else if b < K * K {
        format!("{:.0} KB", b / K)
    } else if b < K * K * K {
        let mb = b / K / K;
        if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
    } else {
        format!("{:.1} GB", b / K / K / K)
    }
}

/// `p` relative to the home folder as `~/…` for showing.
pub fn short_path(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(size_label(512), "512 bytes");
        assert_eq!(size_label(2048), "2 KB");
        assert_eq!(size_label(13 * 1024 * 1024 / 10), "1.3 MB");
        assert_eq!(size_label(120 * 1024 * 1024), "120 MB");
        assert_eq!(size_label(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn off_by_default_with_the_agreed_limits() {
        let c = SavesConfig::default();
        assert!(!c.enabled);
        assert!(c.after_play);
        assert!(c.cloud_backed().is_empty(), "games whose store keeps their saves in its cloud are left out");
        assert_eq!((c.keep, c.game_limit_mb, c.total_limit_mb), (5, Some(2048), Some(20480)));
        let read: SavesConfig = toml::from_str("enabled = true").unwrap();
        assert!(read.enabled && read.after_play && read.keep == 5);
        assert_eq!(c.keep_rule(), rules::Keep::Last(5));
        assert_eq!(c.when(), rules::When::AfterPlay);
        // Nothing written for no cloud source, nor for the usual time and way to keep backups.
        let text = toml::to_string(&c).unwrap();
        assert!(!text.contains("keep_for") && !text.contains("when"), "{text}");
        assert!(!toml::to_string(&c).unwrap().contains("cloud"));
    }

    /// Any other time than after playing is written so that an older Lodestar, which reads only
    /// `after_play`, still backs up; one this Lodestar doesn't know is after playing here too.
    #[test]
    fn when_saves_are_backed_up_is_safe_in_other_versions() {
        use rules::When;
        let mut c = SavesConfig::default();
        for w in When::CHOICES {
            c.set_when(w);
            assert_eq!(c.after_play, w != When::ByHand);
            let read: SavesConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
            assert_eq!((read.when(), &read), (w, &c));
        }
        // "When its saves change" is after playing for a Lodestar that doesn't know it, before and after
        // there was a choice of when: for all games, and for one with a choice of its own.
        c.set_when(When::OnChange);
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("after_play = true") && text.contains("when = \"change\""), "{text}");
        assert!(c.timed());
        c.set_when(When::Daily);
        assert!(c.timed());
        // Turned off there: off here too.
        c.after_play = false;
        assert_eq!(c.when(), When::ByHand);
        c = toml::from_str("after_play = true\nwhen = \"before-play\"").unwrap();
        assert_eq!(c.when(), When::AfterPlay);
    }

    /// Both places have the mark until one is switched off, and neither does without the main switch.
    #[test]
    fn where_the_mark_shows() {
        let of = |t: &str| {
            let c: SavesConfig = toml::from_str(t).unwrap();
            assert_eq!(toml::from_str::<SavesConfig>(&toml::to_string(&c).unwrap()).unwrap(), c);
            (c.marks_list(), c.marks_page())
        };
        assert_eq!(of("enabled = true"), (true, true));
        assert_eq!(of("enabled = true\nmark_list = false"), (false, true));
        assert_eq!(of("enabled = true\nmark_page = false"), (true, false));
        assert_eq!(of("enabled = true\nshow_mark = false\nmark_list = true"), (false, false));
        assert_eq!(of(""), (false, false));
        assert!(!toml::to_string(&SavesConfig::default()).unwrap().contains("mark_"), "written once switched off");
    }

    /// A game's own choices stand over the ones for all games; without any it isn't written.
    #[test]
    fn a_game_can_have_its_own_choices() {
        use rules::{Keep, When};
        let mut c = SavesConfig::default();
        let own = |w: Option<When>, k: Option<Keep>| GameRules {
            name: "Made-up Quest".into(),
            when: w.map(When::code).unwrap_or_default(),
            keep: k.map(Keep::code).unwrap_or_default(),
        };
        c.set_game_rules("steam-1", own(Some(When::Weekly), None));
        c.set_game_rules("steam-2", own(None, Some(Keep::Last(0))));
        let read: SavesConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(read, c);
        assert!(c.timed(), "one game is enough");
        assert_eq!((c.games["steam-1"].when(), c.games["steam-2"].when()), (Some(When::Weekly), None));
        assert_eq!((c.games["steam-1"].keep(), c.games["steam-2"].keep()), (None, Some(Keep::Last(0))));
        // An older Lodestar, which would hold steam-2 to the number for all games, has none.
        assert_eq!((c.keep, c.keep_rule()), (0, Keep::Last(5)));
        c.set_keep_rule(Keep::Last(10));
        assert_eq!((c.keep, c.keep_rule()), (0, Keep::Last(10)));
        c.set_keep_rule(Keep::Last(5));
        // How long, as only a newer Lodestar knows: all of them, and it stays in the settings.
        let newer = GameRules { keep: "size:5".into(), ..Default::default() };
        assert_eq!(newer.keep(), Some(Keep::Last(0)));
        assert!(toml::to_string(&newer).unwrap().contains("size:5"));
        c.set_game_rules("steam-1", own(None, None));
        c.set_game_rules("steam-2", own(None, None));
        assert!(c.games.is_empty() && !toml::to_string(&c).unwrap().contains("games"));
        assert_eq!((c.keep, c.keep_for.as_str()), (5, ""), "as it was");
    }

    /// Keeping by age is written so that an older Lodestar, which reads only `keep`, removes no
    /// backup by number; a way to keep them this one doesn't know keeps them all too.
    #[test]
    fn how_long_backups_are_kept_is_safe_in_other_versions() {
        let mut c = SavesConfig::default();
        c.set_keep_rule(rules::Keep::Thinned);
        assert_eq!((c.keep, c.keep_for.as_str(), c.keep_rule()), (0, "thinned", rules::Keep::Thinned));
        let mut read: SavesConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(read, c);
        read.keep_for = "by-moon-phase".into();
        assert_eq!(read.keep_rule(), rules::Keep::Last(0));
        read.set_keep_rule(rules::Keep::Last(10));
        assert_eq!((read.keep, read.keep_for.as_str()), (10, ""));
    }

    /// The cloud sources chosen are kept by their names, in their order; a name Lodestar doesn't
    /// know (a later version's) is kept, and counts for nothing.
    #[test]
    fn cloud_sources_are_kept_by_name() {
        let mut c = SavesConfig::default();
        c.set_cloud(CloudSource::Heroic, true);
        c.set_cloud(CloudSource::Steam, true);
        c.set_cloud(CloudSource::Steam, true);
        assert_eq!(c.cloud_sources, ["steam", "heroic"]);
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("cloud_sources = [\"steam\", \"heroic\"]"), "{text}");
        let read: SavesConfig = toml::from_str("cloud_sources = [\"heroic\", \"gamepass\"]").unwrap();
        assert_eq!(read.cloud_backed(), [CloudSource::Heroic]);
        c.set_cloud(CloudSource::Steam, false);
        assert_eq!(c.cloud_backed(), [CloudSource::Heroic]);
        assert_eq!(CloudSource::Steam.label(Some(30)), "Steam (30 games)");
        assert_eq!(CloudSource::Heroic.label(Some(1)), "Heroic (1 game with sync on)");
        assert_eq!(CloudSource::of("origin", false), Some(CloudSource::Ea));
        assert_eq!(CloudSource::of("gog", true), Some(CloudSource::Heroic));
    }

    /// Settings offer the sources the library has games of, with their counts, and any turned on.
    #[test]
    fn cloud_choices_are_the_librarys_sources_and_those_on() {
        let mut c = SavesConfig::default();
        assert!(cloud_choices(&c, None).is_empty(), "nothing on, not counted yet");
        let counts = [(CloudSource::Steam, 30), (CloudSource::Ea, 3)];
        assert_eq!(cloud_choices(&c, Some(&counts)), [(CloudSource::Steam, Some(30)), (CloudSource::Ea, Some(3))]);
        c.set_cloud(CloudSource::Heroic, true);
        assert_eq!(cloud_choices(&c, None), [(CloudSource::Heroic, None)]);
        assert_eq!(
            cloud_choices(&c, Some(&counts)),
            [(CloudSource::Steam, Some(30)), (CloudSource::Ea, Some(3)), (CloudSource::Heroic, Some(0))]
        );
    }
}
