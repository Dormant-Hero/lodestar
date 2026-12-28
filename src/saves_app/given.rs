//! Backups of a game that isn't in the library, given to one that is: another name for the same
//! Minecraft instance, a game that comes from another launcher now. Only the player can tell, and may
//! take it back; the backups stay in their own folder.

use super::*;
use crate::saves::Given;

/// The button that takes a wrong pick for the game, or the memory card, `id` back, and what it does.
pub fn not_its(id: GameId) -> (&'static str, &'static str) {
    if cards::is_card_id(id) {
        ("Not this card's", "You restored these backups to this card. This lists them apart again: no save is changed.")
    } else {
        ("Not this game's", "You restored these backups to this game. This lists them apart again: no save is changed.")
    }
}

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
        // (Not while it isn't known whose number it is: they may be the game's that had it before.)
        let its = |key: &str| {
            let keys = c.linked(key);
            let g = self.library.games.iter().chain(self.card_items()).find(|g| keys.contains(&c.key(g)))?;
            (!self.saves.numbers_open.contains(&g.id)).then_some(g.id)
        };
        let given = c.given.iter().filter(|(k, _)| !owned.contains(*k));
        given.filter_map(|(k, g)| Some((k.clone(), its(&g.to)?))).collect()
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
        // (A memory card's: only onto a card, and one with the same file name.)
        if let Some(file) = crate::saves::emu::card::file_name(key) {
            let same = |g: &&Game| crate::saves::emu::card::file_name(&g.source_id).as_ref() == Some(&file);
            return self.card_items().filter(same).map(|g| g.id).collect();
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
        let (key, from) = self.stray(backup)?;
        let g = self.saves_game(id)?;
        let to = g.display_name();
        // (Two cards with the same file name: only where they are tells them apart.)
        if let Some((was, now)) = crate::saves::emu::card::place(&key).zip(crate::saves::emu::card::place(&g.source_id))
        {
            return Some(format!(
                "This backup is of another card with the same file name, {was}. It goes onto {now}. From then on, its \
                 backups are listed with this card's, where you can undo that."
            ));
        }
        Some(format!(
            "This backup is of {from}, not of {to}. From then on, the backups of {from} are listed with {to}'s, where \
             you can undo that."
        ))
    }

    /// `restore_part` of everything the backup holds.
    #[cfg(test)]
    pub fn restore_to(&mut self, id: GameId, backup: PathBuf) {
        self.restore_part(id, backup, &super::cards::Pick::Whole);
    }

    /// The question's Restore: backups of a game that isn't in the library are `id`'s from now on. `pick`: what
    /// was picked of a memory card's backup.
    pub fn restore_part(&mut self, id: GameId, backup: PathBuf, pick: &super::cards::Pick) {
        // (Refused below, saying why: nothing is given then.)
        let waits = self.saves.restoring.is_some() || self.restore_waits(id);
        if let Some((key, _)) = self.stray(&backup).filter(|(key, _)| !waits && self.give_targets(key).contains(&id))
            && let Some(g) = self.saves_game(id)
        {
            let (to, name) = (self.config.save_backups.key(g), g.name.clone());
            self.config.save_backups.given.insert(key.clone(), Given { to, name, ..Default::default() });
            self.save_config();
            self.name_backups();
            self.saves.giving = Some(key);
        }
        match pick.game() {
            Some(name) => self.restore_card_game(id, backup, name),
            None => self.restore_saves(id, backup),
        }
        // (Not even begun.)
        if self.saves.restoring.is_none() {
            self.given_if(false);
        }
    }

    /// The restore to a game just picked went ahead, or was refused: then the backups aren't its.
    pub(super) fn given_if(&mut self, went: bool) {
        if let Some(key) = self.saves.giving.take().filter(|_| !went) {
            self.config.save_backups.given.remove(&key);
            self.save_config();
            self.name_backups();
        }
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
        let folders = self.config.save_backups.given.remove(key).map(|g| g.folders).unwrap_or_default();
        let came_with = self.drop_folders(id, &folders);
        self.save_config();
        self.name_backups();
        self.look_again(id);
        let to = crate::ui::game_name(self, id);
        self.saves.restored = None;
        let folder = if came_with {
            format!(" The save folder that came with them isn't {to}'s any more.")
        } else {
            String::new()
        };
        self.notify_long(format!(
            "The backups of {from} are no longer listed with {to}'s.{folder} {to}'s saves stay as they are: to get back \
             those it had before, restore its \"Before a restore\" backup."
        ));
    }

    /// The save folders a restore of `backup` added to `id` are noted when the backup was given to it: they go
    /// when it is taken back.
    pub(super) fn note_given(&mut self, id: GameId, backup: &Path, added: Vec<PathBuf>) {
        let all = self.saves.totals.iter().flat_map(|t| t.all.iter().flatten());
        let Some(key) = all.into_iter().find(|b| b.path == backup).map(|b| b.game.key()) else { return };
        if added.is_empty() || self.saves.given.get(&key) != Some(&id) {
            return;
        }
        if let Some(g) = self.config.save_backups.given.get_mut(&key) {
            g.folders.extend(added);
            self.save_config();
        }
    }

    /// The player added this folder to the game themself: it stays, whatever it came with before.
    pub(super) fn own_not_given(&mut self, id: GameId, path: &Path) {
        for (key, g) in &mut self.config.save_backups.given {
            if self.saves.given.get(key) == Some(&id) {
                g.folders.retain(|p| p != path);
            }
        }
    }

    /// Whether any was the game's.
    fn drop_folders(&mut self, id: GameId, folders: &[PathBuf]) -> bool {
        let Some(g) = self.library.get(id).filter(|_| !folders.is_empty()) else { return false };
        let c = &mut self.config.save_backups;
        let key = c.key(g);
        let Some(its) = c.own.get_mut(&key) else { return false };
        let before = its.len();
        its.retain(|p| !folders.contains(p));
        let gone = its.len() < before;
        if its.is_empty() {
            c.own.remove(&key);
        }
        c.name_folders(g);
        gone
    }
}
