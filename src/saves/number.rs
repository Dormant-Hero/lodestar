//! Lutris numbers that change hands. Lutris can give the number of a removed game to the next one
//! added, and a game's backups, added folders and choices are filed under it: the new game would
//! get the other's. So what is under a number is checked to be this game's
//! ([`settle`], by the name Lutris gives, the save-location list, or the place), and a game it isn't
//! of gets an id of its own (`12-3fa9c1`) until the player says otherwise. Nothing is deleted, and
//! the other game's backups stay as they are.
//!
//! Only Lutris: other launchers' ids are store ids, names or random, never given out twice.

use super::find::{self, Env, GameInfo};
use super::manifest::Manifest;
use super::store::{self, Backup};
use crate::model::{GameId, Source};
use crate::saves_app::name_key;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Whose backups and choices a game has, when its Lutris number was another game's (settings).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holder {
    /// The name Lutris gives the game.
    pub name: String,
    /// Its own id, for its backups from now on.
    pub id: String,
    /// The other game's name.
    pub was: String,
    /// What was under the number is this game's after all (the player said so).
    pub same: bool,
    /// The player said whether it is.
    pub answered: bool,
}

/// For [`settle`]: a Lutris game not in the settings' list of holders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unsettled {
    /// The name Lutris gives it, never the player's own.
    pub name: String,
    /// The name its added and left-out folders were set for, when it is another one.
    pub folders_of: Option<String>,
    /// The games that shared the number before.
    pub others: Vec<Holder>,
}

/// What [`settle`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The folders kept under the number are this game's: it was renamed.
    Same,
    Holder(Holder),
}

/// The id of a game called `name` that isn't the one whose number it has.
fn id_for(number: &str, name: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(name_key(name).as_bytes());
    format!("{number}-{:02x}{:02x}{:02x}", hash[0], hash[1], hash[2])
}

/// Whether `source` gives a removed game's id to another.
pub fn reuses(source: Source) -> bool {
    source == Source::Lutris
}

/// Check that what is kept under the game's number is its own; when it isn't, `g` gets an id of its
/// own, with none of the other's folders. None: nothing to note.
pub fn settle(g: &mut GameInfo, folder: &Path, env: &Env, m: Option<&Manifest>) -> Option<(GameId, Found)> {
    let n = g.number.take()?;
    let backups = store::list_game(folder, &g.game);
    if backups.is_empty() && n.folders_of.is_none() && n.others.is_empty() {
        return None;
    }
    let same = n.folders_of.as_ref().map(|_| (g.id, Found::Same));
    if named(&n.name, &backups) {
        return same;
    }
    // One of those that shared the number, renamed since.
    for h in &n.others {
        let game = super::archive::GameRef { source_id: h.id.clone(), ..g.game.clone() };
        let theirs = store::list_game(folder, &game);
        if !theirs.is_empty() && belongs(g, &n.name, &theirs, env, m) {
            g.game = game;
            g.own.clear();
            g.off.clear();
            return Some((g.id, Found::Holder(Holder { name: n.name, ..h.clone() })));
        }
    }
    if backups.is_empty() && n.folders_of.is_none() || belongs(g, &n.name, &backups, env, m) {
        return same;
    }
    let was = backups.first().map(|b| b.game.name.clone()).or(n.folders_of).unwrap_or_default();
    g.own.clear();
    g.off.clear();
    g.game.source_id = id_for(&g.game.source_id, &n.name);
    let id = g.game.source_id.clone();
    Some((g.id, Found::Holder(Holder { name: n.name, id, was, ..Holder::default() })))
}

/// Whether a game the launcher calls `name` made some of these backups.
fn named(name: &str, backups: &[Backup]) -> bool {
    let name = name_key(name);
    !name.is_empty() && backups.iter().any(|b| name_key(&b.game.name) == name || name_key(&b.store_name) == name)
}

/// Whether these backups (or, with none, the folders kept for it) are of the game as it is now. The
/// name the player gave it says nothing: it may have come from the other game with the number.
fn belongs(g: &GameInfo, name: &str, backups: &[Backup], env: &Env, m: Option<&Manifest>) -> bool {
    if named(name, backups) {
        return true;
    }
    let bare = GameInfo { own: vec![], off: vec![], names: vec![name.to_string()], ..g.clone() };
    let l = find::locate(&bare, env, m);
    let mut listed = backups.iter().map(|b| b.list.as_str()).filter(|l| !l.is_empty()).peekable();
    if let Some((entry, _)) = &l.entry
        && listed.peek().is_some()
    {
        // The list says which game each is, whatever the place: another may be in its old prefix.
        return listed.any(|l| l == entry);
    }
    let kept: Vec<&PathBuf> = match backups {
        [] => g.own.iter().chain(&g.off).collect(),
        b => b.iter().flat_map(|b| b.roots.iter().map(|(r, _)| r)).collect(),
    };
    let mut places = find::game_folders(&l, env);
    places.extend(l.prefix.clone().filter(|_| l.prefix_own));
    // (Backups name a folder without links.)
    let real: Vec<PathBuf> = places.iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    kept.iter().any(|k| places.iter().chain(&real).any(|p| k.starts_with(p)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Game;
    use crate::saves::SavesConfig;
    use crate::saves::archive::{self, About, GameRef, Kind, Plan, RootIn};
    use crate::saves::manifest::{Data, Entry, FileEntry};

    /// A backup folder with one backup of "Made-up Quest", number 12, whose saves were in `Quest`.
    struct World {
        t: tempfile::TempDir,
        env: Env,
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
            World { env: Env::detect(&home, vec![], vec![]), t }
        }

        /// What is found for the game that has the number 12 now, and the id it goes by.
        fn settle(&self, g: Game, c: &SavesConfig, m: Option<&Manifest>) -> (Option<Found>, String) {
            let g = Game { id: 1, source: Source::Lutris, source_id: "12".into(), ..g };
            let mut info = GameInfo::of(&g, c);
            let found = settle(&mut info, &self.t.path().join("backups"), &self.env, m);
            (found.map(|f| f.1), info.game.source_id)
        }

        fn installed(&self, name: &str, dir: &str) -> Game {
            Game { install_dir: Some(self.t.path().join("home/Games").join(dir)), ..Game::blank(name) }
        }
    }

    fn list(names: &[&str]) -> Manifest {
        let files = vec![FileEntry { path: "<base>/saves".into(), tags: vec!["save".into()], when: vec![] }];
        let entry = |n: &&str| Entry { name: n.to_string(), files: files.clone(), ..Default::default() };
        Manifest::new(Data { games: names.iter().map(entry).collect(), ..Default::default() })
    }

    fn asked(f: &(Option<Found>, String)) -> bool {
        matches!(&f.0, Some(Found::Holder(h)) if !h.answered && !h.same && h.was == "Made-up Quest" && h.id == f.1)
            && f.1.starts_with("12-")
    }

    #[test]
    fn a_number_is_the_games_own_by_name_or_place() {
        let (w, c) = (World::new(About::default()), SavesConfig::default());
        let own = (None, "12".to_string());
        assert_eq!(w.settle(w.installed("Made-Up QUEST", "Elsewhere"), &c, None), own, "its name");
        assert_eq!(w.settle(w.installed("Quest Remade", "Quest"), &c, None), own, "renamed, in its folder");
        assert!(asked(&w.settle(w.installed("Another Quest", "Another"), &c, None)));
        // A name the player gave may have come with the library's row from the game before.
        let named = Game { user_name: Some("Made-up Quest".into()), ..w.installed("Another Quest", "Another") };
        assert!(asked(&w.settle(named, &c, None)));
        // Only Lutris gives a number again.
        let mut manual = GameInfo::of(&Game { source_id: "12".into(), ..Game::blank("Another Quest") }, &c);
        assert_eq!(settle(&mut manual, &w.t.path().join("backups"), &w.env, None), None);
    }

    #[test]
    fn the_launchers_name_is_kept_in_a_backup() {
        // Backed up while the player called it something else.
        let w = World::new(About { store_name: "Quest Original".into(), ..Default::default() });
        let g = w.installed("Quest Original", "Elsewhere");
        assert_eq!(w.settle(g, &SavesConfig::default(), None).0, None);
    }

    /// Another game installed in the first one's old place: the list tells them apart.
    #[test]
    fn two_entries_of_the_list_are_two_games_wherever_they_are() {
        let w = World::new(About { list: "Made-up Quest".into(), ..Default::default() });
        let (c, both) = (SavesConfig::default(), list(&["Made-up Quest", "Another Quest"]));
        assert!(asked(&w.settle(w.installed("Another Quest", "Quest"), &c, Some(&both))));
        // Not in the list, the place says it.
        let one = list(&["Made-up Quest"]);
        assert_eq!(w.settle(w.installed("Another Quest", "Quest"), &c, Some(&one)).0, None);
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
        assert_eq!(w.settle(w.installed("Quest Remade", "Quest"), &c, None).0, Some(Found::Same));
        assert!(asked(&w.settle(w.installed("Another Quest", "Another"), &c, None)));
    }

    /// The game asked about gets another name in Lutris: it keeps its id and its answer.
    #[test]
    fn a_game_with_its_own_id_keeps_it_when_renamed() {
        let w = World::new(About::default());
        let mut c = SavesConfig::default();
        let Some(Found::Holder(mut h)) = w.settle(w.installed("Another Quest", "Another"), &c, None).0 else {
            panic!("not asked")
        };
        h.answered = true;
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
        let (found, id) = w.settle(w.installed("Another Quest Deluxe", "Another"), &c, None);
        assert_eq!(id, h.id);
        assert_eq!(found, Some(Found::Holder(Holder { name: "Another Quest Deluxe".into(), ..h })));
        // The first game, added again under its number: its own.
        assert_eq!(w.settle(w.installed("Made-up Quest", "Quest"), &c, None), (None, "12".into()));
    }
}
