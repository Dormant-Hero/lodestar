//! A save folder the player added that may be the wrong one ([`crate::saves::find::doubt`]): the line on
//! the game's page, and its answer.

use super::*;
use crate::saves::find::doubt::{Check, Doubt};

/// The answer to the line that ends it.
pub const RIGHT: &str = "It's right";
pub const RIGHT_HELP: &str = "Lodestar won't ask about this folder again.";

impl AppState {
    /// What the player's folders of a game are judged by. None while a game runs: nothing is told then.
    pub(super) fn folder_check(&self, g: &Game) -> Option<Check> {
        if !self.launcher.active_games().is_empty() {
            return None;
        }
        let secs = |s: &crate::history::Session| i64::try_from(s.secs).unwrap_or(i64::MAX);
        let plays = self.history.of_game(g.id).iter().map(|s| (s.started, secs(s))).collect();
        Some(Check { plays, fine: self.config.save_backups.fine.clone() })
    }

    /// The folder the player added to a game that may be the wrong one, as last looked at. Not while a game
    /// runs.
    pub fn folder_doubt(&self, id: GameId) -> Option<&Doubt> {
        let dialog = self.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let d = self.page_saves(id).or(dialog)?.doubt.as_ref()?;
        let its = || self.own_save_folders(id).contains(&d.folder);
        let fine = || self.config.save_backups.fine.contains(&d.folder);
        (self.launcher.active_games().is_empty() && !fine() && its()).then_some(d)
    }

    /// "It's right": the folder is never doubted again.
    pub fn folder_is_right(&mut self, id: GameId, folder: PathBuf) {
        if !self.config.save_backups.fine.contains(&folder) {
            self.config.save_backups.fine.push(folder);
            self.save_config();
        }
        // (Another one of its folders may be doubted.)
        self.look_again(id);
    }
}
