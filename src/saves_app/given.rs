//! Backups of a game that isn't in the library, given to one that is: another name for the same
//! Minecraft instance, a game that comes from another launcher now. Only the player can tell, and may
//! take it back; the backups stay in their own folder.

use super::*;

/// The button that takes a wrong pick back, and what it does.
pub const NOT_ITS: &str = "Not this game's";
pub const NOT_ITS_MORE: &str =
    "You restored these backups to this game. This lists them apart again: no save is changed.";

/// Said where a game's backups are listed.
pub fn given_line(from: &str) -> String {
    format!("The backups of {from} are listed here too.")
}

impl AppState {
    /// Which game of the library each given folder of backups is of, by its key. (Not one whose own game
    /// is in the library, or may be.)
    pub(super) fn given_now(&self) -> std::collections::HashMap<String, GameId> {
        let c = &self.config.save_backups;
        if c.given.is_empty() {
            return Default::default();
        }
        let mut owned = self.library_keys();
        owned.extend(self.undecided());
        let its = |key: &str| {
            let keys = c.linked(key);
            self.library.games.iter().find(|g| keys.contains(&c.key(g))).map(|g| g.id)
        };
        let given = c.given.iter().filter(|(k, _)| !owned.contains(*k));
        given.filter_map(|(k, to)| Some((k.clone(), its(to)?))).collect()
    }

    /// The backups at `path` are of a game that isn't in the library: its key and name.
    fn stray(&self, path: &Path) -> Option<(String, String)> {
        let e = self.backed_up_games().into_iter().find(|e| e.backups.iter().any(|b| b.path == path))?;
        e.id.is_none().then_some((e.key, e.name))
    }

    /// The games the backups under `key` can be restored to: none while a game is asked whether they
    /// are its. Those of the same launcher first.
    pub fn give_targets(&self, key: &str) -> Vec<GameId> {
        let Some(e) = self.backed_up_games().into_iter().find(|e| e.key == key && e.id.is_none()) else {
            return vec![];
        };
        if e.latest().is_none() || self.undecided().contains(key) {
            return vec![];
        }
        let source = e.backups.first().map(|b| b.game.source.clone()).unwrap_or_default();
        let console = console_in(&e.backups);
        let can = |g: &&Game| can_back_up(g) && console_of(g) == console && !self.saves.numbers_open.contains(&g.id);
        let mut v: Vec<&Game> = self.library.games.iter().filter(can).collect();
        v.sort_by_cached_key(|g| (g.source.key() != source, g.display_name().to_lowercase(), g.id));
        v.into_iter().map(|g| g.id).collect()
    }

    /// What the question before a restore says when the backup is of a game that isn't in the library.
    pub fn given_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let (_, from) = self.stray(backup)?;
        let to = self.library.get(id)?.display_name();
        Some(format!(
            "This backup is of {from}, not of {to}. From then on, the backups of {from} are listed with {to}'s, where \
             you can undo that."
        ))
    }

    /// The question's Restore: backups of a game that isn't in the library are `id`'s from now on.
    pub fn restore_to(&mut self, id: GameId, backup: PathBuf) {
        // (Refused below, saying why: nothing is given then.)
        let waits = self.saves.restoring.is_some() || self.restore_waits(id);
        if let Some((key, _)) = self.stray(&backup).filter(|(key, _)| !waits && self.give_targets(key).contains(&id))
            && let Some(g) = self.library.get(id)
        {
            let to = self.config.save_backups.key(g);
            self.config.save_backups.given.insert(key, to);
            self.save_config();
            self.name_backups();
        }
        self.restore_saves(id, backup);
    }

    /// The backups given to a game: their key, and the name of the game they are of.
    pub fn given_to(&self, id: GameId) -> Vec<(String, String)> {
        let name = |key: &String| {
            let bs = self.saves.totals.as_ref()?.all.iter().find(|bs| bs.first().is_some_and(|b| b.game.key() == *key));
            Some((key.clone(), bs?.first()?.game.name.clone()))
        };
        let mut v: Vec<_> =
            self.saves.given.iter().filter(|(_, to)| **to == id).filter_map(|(key, _)| name(key)).collect();
        v.sort();
        v
    }

    /// The backups under `key` aren't of the game they were given to after all. No save is changed.
    pub fn take_back(&mut self, key: &str) {
        if self.saves.restoring.is_some() {
            self.notify("One restore at a time: wait for the one running.");
            return;
        }
        let Some(&id) = self.saves.given.get(key) else { return };
        let from = self.given_to(id).into_iter().find(|(k, _)| k == key).map(|(_, n)| n).unwrap_or_default();
        self.config.save_backups.given.remove(key);
        self.save_config();
        self.name_backups();
        self.look_again(id);
        let to = crate::ui::game_name(self, id);
        self.saves.restored = None;
        self.notify_long(format!(
            "The backups of {from} are no longer listed with {to}'s. {to}'s saves stay as they are: to get back those it \
             had before, restore its \"Before a restore\" backup."
        ));
    }
}
