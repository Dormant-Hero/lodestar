//! Lutris numbers that change hands. Lutris can give the number of a removed game to the next one
//! added, and a game's backups, added folders and choices are filed under it: the new game would
//! get the other's. So what is under a number is checked to be this game's
//! ([`settle`], by the name Lutris gives or the save-location list), and a game it isn't
//! of gets an id of its own (`12-3fa9c1`) until the player says otherwise. Nothing is deleted, and
//! the other game's backups stay as they are.
//!
//! Only Lutris: other launchers' ids are store ids, names or random, never given out twice.

use super::archive::GameRef;
use super::find::GameInfo;
use super::manifest::Manifest;
use super::store::{self, Backup};
use crate::model::Source;
use crate::saves_app::name_key;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Whose backups and choices a game has, when its Lutris number was another game's (settings).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holder {
    /// The name Lutris gives the game.
    pub name: String,
    /// The names under which backups kept under the number are its own (with `name`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// Its own id, for its backups from now on.
    pub id: String,
    /// What is asked about what games before it left under the number and under ids of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<Ask>,
}

impl Holder {
    /// The same game, now called `name`.
    fn now(&self, name: String) -> Holder {
        let mut names = self.names.clone();
        names.extend(Some(self.name.clone()).filter(|n| !names.contains(n)));
        Holder { name, names, ..self.clone() }
    }

    /// This takes the place of `was`, which has the same id: what the player said stays.
    pub fn keep_answers(&mut self, was: Holder) {
        for n in was.names.into_iter().chain([was.name]) {
            if name_key(&n) != name_key(&self.name) && !self.names.contains(&n) {
                self.names.push(n);
            }
        }
        for a in was.asks {
            match self.asks.iter_mut().find(|b| b.of == a.of) {
                Some(b) if a.answered || !b.answered => *b = a,
                Some(_) => {}
                None => self.asks.push(a),
            }
        }
        self.asks.retain(|a| a.of != self.id);
    }
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// Whether what another game left is this game's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// The id it is under: the number, or another game's own id.
    pub of: String,
    /// The other game's name.
    pub was: String,
    /// It is this game's after all (the player said so).
    pub same: bool,
    /// The player said whether it is.
    pub answered: bool,
    /// The added and left-out folders this game got with that.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gave: Vec<PathBuf>,
    /// When the last game was added before this was asked. Only one added later is surely a game that was
    /// removed and added again: any other may have been beside this one before that was renamed.
    #[serde(skip_serializing_if = "is_zero")]
    pub since: i64,
    /// Lodestar saw the name of the game that is asked change (it was renamed, or is another game now).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub renamed: bool,
}

/// A game that shared the number before, with what is kept for it in the settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Other {
    pub holder: Holder,
    /// Its added folders.
    pub own: Vec<PathBuf>,
    /// Those it left out.
    pub off: Vec<PathBuf>,
    /// It has choices of its own.
    pub chosen: bool,
}

/// For [`settle`]: a Lutris game not in the settings' list of holders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unsettled {
    /// The name Lutris gives it, never the player's own.
    pub name: String,
    /// Its added and left-out folders were set for a game of this name.
    pub its_folders: bool,
    /// It has such folders from before their names were kept.
    pub unnamed: bool,
    /// The added and left-out folders under the id of its own it would get: it had one before (an
    /// older Lodestar, used in between, drops what is settled).
    pub before: (Vec<PathBuf>, Vec<PathBuf>),
    /// The name its added and left-out folders were set for, when it is another one.
    pub folders_of: Option<String>,
    /// The games that shared the number before.
    pub others: Vec<Other>,
}

/// What [`settle`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The folders kept under the number are this game's: it was renamed, or their names weren't kept.
    Same,
    Holder(Holder, Unnamed),
}

/// The added folders under a number from before their names were kept, when it was another game's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unnamed {
    /// Only this game's backups have saves from these.
    pub its: Vec<PathBuf>,
    /// The other game's backups have saves from one of the rest.
    pub others: bool,
}

/// The id of a game called `name` that isn't the one whose number it has.
pub fn id_for(number: &str, name: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(name_key(name).as_bytes());
    format!("{number}-{:02x}{:02x}{:02x}", hash[0], hash[1], hash[2])
}

/// The ids of what is one game's as the player said: `id` first, then the others.
pub fn linked<'a>(holders: impl IntoIterator<Item = &'a Holder>, id: &str) -> Vec<String> {
    let one = |h: &'a Holder| h.asks.iter().filter(|a| a.same).map(move |a| (&h.id, &a.of));
    let pairs: Vec<(&String, &String)> = holders.into_iter().flat_map(one).collect();
    let mut v = vec![id.to_string()];
    let mut i = 0;
    while i < v.len() {
        for (a, b) in &pairs {
            let other = if **a == v[i] {
                b
            } else if **b == v[i] {
                a
            } else {
                continue;
            };
            if !v.contains(other) {
                v.push(other.to_string());
            }
        }
        i += 1;
    }
    v
}

/// Whether `source` gives a removed game's id to another.
pub fn reuses(source: Source) -> bool {
    source == Source::Lutris
}

/// Check that what is kept under the game's number is its own; when it isn't, `g` gets an id of its
/// own, with none of the other's folders. The backups are looked at by the name the launcher had for
/// their game: with some of its own among them, those are filed under its own id too. None: nothing
/// to note.
pub fn settle(g: &mut GameInfo, folder: &Path, m: Option<&Manifest>) -> Option<Found> {
    let n = g.number.take()?;
    let list = |g: &GameInfo, game: &GameRef| store::list_game(folder, game, &g.split);
    let backups = list(g, &g.game);
    let before = !n.before.0.is_empty() || !n.before.1.is_empty();
    // (A backup folder that isn't there now says nothing about folders without a name.)
    let unnamed = n.unnamed && folder.is_dir();
    if backups.is_empty() && n.folders_of.is_none() && n.others.is_empty() && !unnamed && !before {
        return None;
    }
    let same = (n.folders_of.is_some() || unnamed).then_some(Found::Same);
    let its = its_names(g, &n.name, &backups, m);
    let foreign = backups.iter().find(|b| !its.contains(&name_key(b.launcher_name())));
    // The number's own game, with another name for a time: it goes on with what it had last.
    let last =
        n.others.iter().rfind(|o| linked(n.others.iter().map(|o| &o.holder), &g.game.source_id).contains(&o.holder.id));
    if let Some(o) = last.filter(|_| !its.is_empty()) {
        g.game.source_id = o.holder.id.clone();
        (g.own, g.off) = (o.own.clone(), o.off.clone());
        return Some(Found::Holder(o.holder.now(n.name), Unnamed::default()));
    }
    if foreign.is_none() && !its.is_empty() && !before {
        return same;
    }
    // One of those that shared the number, renamed since; else each that left something is asked
    // about, the last one first.
    let mut asks: Vec<Ask> = vec![];
    // (Once for what is one game's.)
    let asked = |asks: &[Ask], id: &str| {
        let one = linked(n.others.iter().map(|o| &o.holder), id);
        asks.iter().any(|a| one.contains(&a.of))
    };
    for o in n.others.iter().rev() {
        let h = &o.holder;
        let game = GameRef { source_id: h.id.clone(), ..g.game.clone() };
        let theirs = list(g, &game);
        let had = h.names.iter().any(|o| name_key(o) == name_key(&n.name));
        let one = had || listed_as_one(g, &n.name, &h.name, m) || !its_names(g, &n.name, &theirs, m).is_empty();
        if its.is_empty() && one {
            g.game = game;
            (g.own, g.off) = (o.own.clone(), o.off.clone());
            return Some(Found::Holder(h.now(n.name), Unnamed::default()));
        }
        let left = !theirs.is_empty() || !o.own.is_empty() || !o.off.is_empty() || o.chosen;
        if left && !asked(&asks, &h.id) {
            asks.push(Ask { of: h.id.clone(), was: h.name.clone(), ..Ask::default() });
        }
    }
    let folders_its = || n.folders_of.as_deref().is_none_or(|of| listed_as_one(g, &n.name, of, m));
    if foreign.is_some() || !folders_its() {
        let number = &g.game.source_id;
        if !asked(&asks, number) {
            let was = foreign.map(|b| b.launcher_name().to_string()).or(n.folders_of).unwrap_or_default();
            asks.push(Ask { of: number.clone(), was, ..Ask::default() });
        }
    }
    if asks.is_empty() && !before {
        return same;
    }
    let mut names: Vec<String> = vec![];
    for b in &backups {
        let name = b.launcher_name().to_string();
        if its.contains(&name_key(&name)) && !names.contains(&name) {
            names.push(name);
        }
    }
    let mut rest = Unnamed::default();
    if n.unnamed {
        let has = |f: &PathBuf, its_own: bool| {
            // (Backups name a folder without links.)
            let real = std::fs::canonicalize(f).unwrap_or_else(|_| f.clone());
            let holds = |r: &Path| [f, &real].iter().any(|f| r.starts_with(f) || f.starts_with(r));
            let of = |b: &&Backup| its.contains(&name_key(b.launcher_name())) == its_own;
            backups.iter().filter(of).any(|b| b.roots.iter().any(|(r, _)| holds(r)))
        };
        rest.its = g.own.iter().filter(|f| has(f, true) && !has(f, false)).cloned().collect();
        rest.others = g.own.iter().chain(&g.off).any(|f| has(f, false));
    }
    if !n.its_folders {
        (g.own, g.off) = (rest.its.clone(), vec![]);
    }
    g.own.extend(n.before.0);
    g.off.extend(n.before.1);
    let number = g.game.key();
    g.game.source_id = id_for(&g.game.source_id, &n.name);
    let id = g.game.source_id.clone();
    g.split.add(&number, names.iter().chain([&n.name]).map(String::as_str), &id);
    Some(Found::Holder(Holder { name: n.name, names, id, asks }, rest))
}

/// The names (`name_key`s) in these backups that are of the game the launcher now calls `name`: its
/// own, and those of a game that is the same one in the save-location list. The place says nothing:
/// another game may be in the first one's old prefix or folder. Nor does the name the player gave
/// it: it may have come from the other game.
fn its_names(g: &GameInfo, name: &str, backups: &[Backup], m: Option<&Manifest>) -> HashSet<String> {
    let (own, now) = (name_key(name), listed(g.steam_appid, g.gog_id, name, m));
    // (Backups from before the list's name was kept in them have only the game's.)
    let then = |b: &Backup| match b.list.is_empty() {
        true => listed(None, None, b.launcher_name(), m),
        false => Some(b.list.clone()),
    };
    let its = |b: &&Backup| name_key(b.launcher_name()) == own || now.is_some() && then(b) == now;
    backups.iter().filter(its).map(|b| name_key(b.launcher_name())).filter(|n| !n.is_empty()).collect()
}

/// The save-location list's name for a game.
fn listed(steam: Option<u64>, gog: Option<u64>, name: &str, m: Option<&Manifest>) -> Option<String> {
    let m = m?;
    let e = m.find(steam, gog, &[name]).or_else(|| m.find_registry_only(steam, gog, &[name]))?;
    Some(e.name.clone())
}

/// Whether the list has the game now called `name` and one called `other` as one game.
fn listed_as_one(g: &GameInfo, name: &str, other: &str, m: Option<&Manifest>) -> bool {
    listed(g.steam_appid, g.gog_id, name, m).is_some_and(|l| listed(None, None, other, m) == Some(l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Game;
    use crate::saves::SavesConfig;
    use crate::saves::archive::{self, About, Kind, Plan, RootIn};
    use crate::saves::manifest::{Data, Entry, FileEntry};

    /// A backup folder with one backup of "Made-up Quest", number 12, whose saves were in `Quest`.
    struct World {
        t: tempfile::TempDir,
    }

    impl World {
        fn new(about: About) -> World {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().join("home");
            let root = home.join("Games/Quest/saves");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("a.sav"), b"one").unwrap();
            let game = GameRef { source: "lutris".into(), source_id: "12".into(), name: "Made-up Quest".into() };
            let plan = Plan {
                game: game.clone(),
                kind: Kind::Manual,
                created: 1_700_000_000,
                roots: vec![RootIn { path: root, portable: String::new(), files: vec!["a.sav".into()] }],
                skipped: vec![],
            };
            let path = store::new_path(&store::game_dir(&t.path().join("backups"), &game), 1_700_000_000);
            archive::write_about(&path, &plan, &about).unwrap();
            World { t }
        }

        /// What is found for the game that has the number 12 now, and the id it goes by.
        fn settle(&self, g: Game, c: &SavesConfig, m: Option<&Manifest>) -> (Option<Found>, String) {
            let g = Game { id: 1, source: Source::Lutris, source_id: "12".into(), ..g };
            let mut info = GameInfo::of(&g, c);
            let found = settle(&mut info, &self.t.path().join("backups"), m);
            (found, info.game.source_id)
        }

        fn installed(&self, name: &str, dir: &str) -> Game {
            Game { install_dir: Some(self.t.path().join("home/Games").join(dir)), ..Game::blank(name) }
        }
    }

    /// (With "MQ Remade", another name of "Made-up Quest".)
    fn list(names: &[&str]) -> Manifest {
        let files = vec![FileEntry { path: "<base>/saves".into(), tags: vec!["save".into()], when: vec![] }];
        let entry = |n: &&str| Entry { name: n.to_string(), files: files.clone(), ..Default::default() };
        let aliases = vec![("MQ Remade".to_string(), "Made-up Quest".to_string())];
        Manifest::new(Data { games: names.iter().map(entry).collect(), aliases, ..Default::default() })
    }

    fn asked(f: &(Option<Found>, String)) -> bool {
        matches!(&f.0, Some(Found::Holder(h, _)) if h.id == f.1
            && h.asks == [Ask { of: "12".into(), was: "Made-up Quest".into(), ..Ask::default() }])
            && f.1.starts_with("12-")
    }

    #[test]
    fn a_number_is_the_games_own_by_name_never_by_place() {
        let (w, c) = (World::new(About::default()), SavesConfig::default());
        let own = (None, "12".to_string());
        assert_eq!(w.settle(w.installed("Made-Up QUEST", "Elsewhere"), &c, None), own, "its name");
        // Renamed where it is, or another game put in its place: that can't be told.
        assert!(asked(&w.settle(w.installed("Quest Remade", "Quest"), &c, None)));
        assert!(asked(&w.settle(w.installed("Another Quest", "Another"), &c, None)));
        // A name the player gave may have come with the library's row from the game before.
        let named = Game { user_name: Some("Made-up Quest".into()), ..w.installed("Another Quest", "Another") };
        assert!(asked(&w.settle(named, &c, None)));
        // Only Lutris gives a number again.
        let mut manual = GameInfo::of(&Game { source_id: "12".into(), ..Game::blank("Another Quest") }, &c);
        assert_eq!(settle(&mut manual, &w.t.path().join("backups"), None), None);
    }

    #[test]
    fn the_launchers_name_is_kept_in_a_backup() {
        // Backed up while the player called it something else.
        let w = World::new(About { store_name: "Quest Original".into(), ..Default::default() });
        let g = w.installed("Quest Original", "Elsewhere");
        assert_eq!(w.settle(g, &SavesConfig::default(), None).0, None);
    }

    /// Another game in the first one's old place: the list tells them apart, or
    /// the player does.
    #[test]
    fn only_the_list_says_that_two_names_are_one_game() {
        let c = SavesConfig::default();
        let both = list(&["Made-up Quest", "Another Quest"]);
        let one = list(&["Made-up Quest"]);
        // (An older Lodestar didn't keep the list's name in a backup.)
        for kept in ["Made-up Quest", ""] {
            let w = World::new(About { list: kept.into(), ..Default::default() });
            for m in [&both, &one] {
                assert!(asked(&w.settle(w.installed("Another Quest", "Quest"), &c, Some(m))), "{kept:?}");
            }
            let own = (None, "12".to_string());
            assert_eq!(w.settle(w.installed("MQ Remade", "Elsewhere"), &c, Some(&one)), own, "{kept:?}");
        }
    }

    #[test]
    fn folders_kept_for_another_game_are_noticed_without_backups() {
        let w = World::new(About::default());
        std::fs::remove_dir_all(w.t.path().join("backups")).unwrap();
        let folder = w.t.path().join("home/Games/Quest/saves");
        let mut c = SavesConfig::default();
        c.own.insert("lutris-12".into(), vec![folder]);
        c.names.insert("lutris-12".into(), "Made-up Quest".into());
        assert_eq!(w.settle(w.installed("Made-up Quest", "Else"), &c, None).0, None);
        let one = list(&["Made-up Quest"]);
        assert_eq!(w.settle(w.installed("MQ Remade", "Else"), &c, Some(&one)).0, Some(Found::Same));
        for (name, dir) in [("Quest Remade", "Quest"), ("Another Quest", "Another")] {
            assert!(asked(&w.settle(w.installed(name, dir), &c, Some(&one))));
        }
    }

    /// A copy of a game looks after a save folder by its own backup, never by another game's that is
    /// under the same number.
    #[test]
    fn another_copys_backups_are_its_own_only() {
        use crate::saves::find::copies::newest;
        let (w, mut c) = (World::new(About::default()), SavesConfig::default());
        let folder = w.t.path().join("backups");
        let game = |name: &str| Game { source: Source::Lutris, source_id: "12".into(), ..Game::blank(name) };
        let of = |c: &SavesConfig, name: &str| newest(&GameInfo::of(&game(name), c), &folder).map(|b| b.game.name);
        assert_eq!(of(&c, "Made-up Quest").as_deref(), Some("Made-up Quest"));
        assert_eq!(of(&c, "Another Quest"), None, "not settled yet");
        // Its own is in the first game's folder, and older.
        let it = GameRef { source: "lutris".into(), source_id: "12".into(), name: "Another Quest".into() };
        let root = w.t.path().join("home/Games/Quest/saves");
        let roots = vec![RootIn { path: root, portable: String::new(), files: vec!["a.sav".into()] }];
        let path = store::new_path(&store::game_dir(&folder, &it), 1_600_000_000);
        let plan = Plan { game: it, kind: Kind::Manual, created: 1_600_000_000, roots, skipped: vec![] };
        archive::write_about(&path, &plan, &About::default()).unwrap();
        assert_eq!(of(&c, "Another Quest").as_deref(), Some("Another Quest"));
        let h = Holder { name: "Another Quest".into(), id: "12-abc".into(), ..Holder::default() };
        c.numbers.insert("lutris-12".into(), vec![h]);
        assert_eq!(of(&c, "Another Quest").as_deref(), Some("Another Quest"));
        assert_eq!(of(&c, "Made-up Quest").as_deref(), Some("Made-up Quest"));
    }

    /// What the player said isn't lost with an entry that takes the place of one with the same id.
    #[test]
    fn an_entry_keeps_the_answers_of_the_one_before() {
        let ask = |of: &str, answered| Ask { of: of.into(), same: answered, answered, ..Ask::default() };
        let was = Holder {
            name: "Made-up Quest".into(),
            names: vec!["Another Quest".into()],
            id: "12-abc".into(),
            asks: vec![ask("12", true), ask("12-def", false)],
        };
        let asks = vec![ask("12-abc", false), ask("12-def", true)];
        let mut h = Holder { name: "Another Quest".into(), id: "12-abc".into(), asks, ..Holder::default() };
        h.keep_answers(was);
        assert_eq!(h.names, ["Made-up Quest"]);
        assert_eq!(h.asks, [ask("12-def", true), ask("12", true)]);
    }

    /// A game gets back a name it had before, and nothing says so but its entry: it keeps its id and
    /// its answers.
    #[test]
    fn a_game_with_a_name_it_had_before_keeps_its_id() {
        let w = World::new(About::default());
        let mut c = SavesConfig::default();
        let Some(Found::Holder(mut h, _)) = w.settle(w.installed("Another Quest", "Another"), &c, None).0 else {
            panic!("not asked")
        };
        (h.asks[0].answered, h.names) = (true, vec!["Third Quest".into()]);
        c.numbers.insert("lutris-12".into(), vec![h.clone()]);
        let (found, id) = w.settle(w.installed("Third Quest", "Another"), &c, None);
        assert_eq!(id, h.id);
        let names = vec!["Third Quest".into(), "Another Quest".into()];
        let now = Holder { name: "Third Quest".into(), names, ..h };
        assert_eq!(found, Some(Found::Holder(now, Unnamed::default())));
    }

    /// The game asked about gets another name in Lutris: it keeps its id and its answer.
    #[test]
    fn a_game_with_its_own_id_keeps_it_when_renamed() {
        let w = World::new(About::default());
        let mut c = SavesConfig::default();
        let Some(Found::Holder(mut h, _)) = w.settle(w.installed("Another Quest", "Another"), &c, None).0 else {
            panic!("not asked")
        };
        h.asks[0].answered = true;
        c.numbers.insert("lutris-12".into(), vec![h.clone()]);
        let another =
            Game { source: Source::Lutris, source_id: "12".into(), ..w.installed("Another Quest", "Another") };
        assert_eq!(c.key(&another), format!("lutris-{}", h.id));
        // It has a backup of its own by then.
        let saves = w.t.path().join("home/Games/Another/saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("b.sav"), b"two").unwrap();
        let game = GameRef { source: "lutris".into(), source_id: h.id.clone(), name: "Another Quest".into() };
        let path = store::new_path(&store::game_dir(&w.t.path().join("backups"), &game), 1_700_000_100);
        let roots = vec![RootIn { path: saves, portable: String::new(), files: vec!["b.sav".into()] }];
        let plan = Plan { game, kind: Kind::Manual, created: 1_700_000_100, roots, skipped: vec![] };
        archive::write_about(&path, &plan, &About::default()).unwrap();
        let mut data = list(&["Another Quest"]).data;
        data.aliases = vec![("AQ Deluxe".into(), "Another Quest".into())];
        let m = Manifest::new(data);
        let (found, id) = w.settle(w.installed("AQ Deluxe", "Another"), &c, Some(&m));
        assert_eq!(id, h.id);
        assert_eq!(
            found,
            Some(Found::Holder(
                Holder { name: "AQ Deluxe".into(), names: vec!["Another Quest".into()], ..h.clone() },
                Unnamed::default()
            ))
        );
        // Not in the list: its own backups are asked about first, then the first game's.
        let (found, id) = w.settle(w.installed("Another Quest Deluxe", "Another"), &c, None);
        let Some(Found::Holder(new, _)) = found else { panic!("not asked") };
        assert!(new.id == id && id != h.id);
        let about: Vec<_> = new.asks.iter().map(|a| (a.of.as_str(), a.was.as_str(), a.answered)).collect();
        assert_eq!(about, [(h.id.as_str(), "Another Quest", false), ("12", "Made-up Quest", false)]);
        // The first game, added again under its number: its own.
        assert_eq!(w.settle(w.installed("Made-up Quest", "Quest"), &c, None), (None, "12".into()));
    }
}
