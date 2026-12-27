//! A save folder the player added that may be the wrong one ([`crate::saves::find::doubt`]): the line on
//! the game's page, and its two answers.

use super::*;
use crate::saves::find::doubt::{Check, Doubt};

/// The two answers to the line.
pub const ANOTHER: &str = "Choose another folder";
pub const ANOTHER_HELP: &str = "Back up another folder in its place. The files in this one and the backups made stay.";
pub const RIGHT: &str = "It's right";
pub const RIGHT_HELP: &str = "Lodestar won't ask about this folder again.";

/// The picker for a folder in the place of one of a game's.
pub(super) struct Choosing {
    id: GameId,
    old: PathBuf,
    rx: crossbeam_channel::Receiver<Option<PathBuf>>,
}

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

    /// Whether the picker is open for another folder.
    pub fn choosing_another_folder(&self) -> bool {
        self.saves.choosing.is_some()
    }

    /// "Choose another folder": opens the picker in the one there is (picked again, nothing changes). That
    /// one stays until another is picked.
    pub fn choose_another_folder(&mut self, id: GameId, old: PathBuf) {
        if self.saves.choosing.is_some() || self.number_waits(id) {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (ctx, start) = (self.ctx().clone(), old.clone());
        let title = format!("Choose the folder {} saves in", crate::ui::game_name(self, id));
        let spawned = std::thread::Builder::new().name("file-picker".into()).spawn(move || {
            let start = start.ancestors().find(|d| d.is_dir()).unwrap_or(Path::new("/")).to_path_buf();
            let _ = tx.send(rfd::FileDialog::new().set_title(title).set_directory(start).pick_folder());
            ctx.request_repaint();
        });
        self.saves.choosing = spawned.is_ok().then_some(Choosing { id, old, rx });
    }

    pub(super) fn poll_choosing(&mut self) {
        let picked = match self.saves.choosing.as_ref().map(|c| c.rx.try_recv()) {
            None | Some(Err(crossbeam_channel::TryRecvError::Empty)) => return,
            Some(picked) => picked.ok().flatten(),
        };
        if let (Some(c), Some(new)) = (self.saves.choosing.take(), picked) {
            self.replace_own_save_folder(c.id, &c.old, new);
        }
    }

    /// Back up `new` for the game in place of `old`, one of the player's folders.
    pub(super) fn replace_own_save_folder(&mut self, id: GameId, old: &Path, new: PathBuf) {
        if new == old || !self.own_save_folders(id).iter().any(|p| p == old) {
            return;
        }
        // (Nothing would be backed up of these.)
        let home = &self.paths.home;
        let backups = self.config.save_backups.folder(&self.paths);
        let lodestars = [&self.paths.data_dir, &self.paths.config_dir, &self.paths.cache_dir, &backups];
        if new == *home || new.parent().is_none() || lodestars.iter().any(|d| new.starts_with(d)) {
            self.notify_error("Lodestar can't back up that folder for a game: choose the one the game saves in.");
            return;
        }
        self.add_own_save_folder(id, new.clone());
        // (Kept when the new one couldn't be added.)
        if self.own_save_folders(id).contains(&new) {
            self.remove_own_save_folder(id, old);
        }
        self.look_again(id);
    }
}
