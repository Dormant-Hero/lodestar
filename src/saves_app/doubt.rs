//! A save folder the player added that may be the wrong one ([`crate::saves::find::doubt`]): the line on
//! the game's page, and its two answers.

use super::*;
use crate::saves::find::doubt::{Check, Doubt};
use crate::saves::find::known::{Holds, Judged};

/// The two answers to the line.
pub const ANOTHER: &str = "Choose another folder";
pub const ANOTHER_HELP: &str = "Back up another folder in its place. The files in this one and the backups made stay.";
pub const RIGHT: &str = "It's right";
/// Of a folder that isn't known to hold saves yet, after "Backed up …".
pub const UNSURE: &str = "Not sure yet that these are saves.";
pub const SURE_HELP: &str = "The folder you added has this game's saves.";
pub const RIGHT_HELP: &str = "Lodestar won't ask about this folder again.";

/// What the save folders the player added to a game are, for its marks: the same wherever one is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folders<'a> {
    /// They hold its saves, or it has none of the player's: its mark is a tick.
    Right,
    /// Not known yet: a plain mark. The folder to ask about, once that was looked at.
    Unsure(Option<&'a Path>),
    /// One may be the wrong one: a plain mark, and its line.
    Wrong(&'a Doubt),
}

/// What is known of the folders the player added, by game: which those were, and what they are.
#[derive(Default)]
pub(super) struct Known {
    games: std::collections::HashMap<GameId, (Vec<PathBuf>, Judged)>,
    /// Something changed since that may tell more (the backups, the library, the list).
    pub(super) due: bool,
    /// How the plays were then (`History::generation`).
    plays: u64,
    /// … and whether a game ran: no folder is said to be wrong then.
    busy: bool,
    /// Asked for and not answered.
    asked: bool,
}

/// [`AppState::folders`], as far as it doesn't matter whether a game runs. What was found of other folders than
/// those there are now doesn't count.
pub(super) fn folders<'a>(s: &'a SavesState, c: &crate::saves::SavesConfig, g: &Game) -> Folders<'a> {
    let Some(own) = c.own.get(&c.key(g)).filter(|own| !own.is_empty() && judged(g)) else {
        return Folders::Right;
    };
    match s.known.games.get(&g.id).filter(|(of, _)| of == own).map(|(_, judged)| judged) {
        Some(Judged::Right) => Folders::Right,
        Some(Judged::Unsure(f) | Judged::Wrong(Doubt { folder: f, .. })) if c.fine.contains(f) => Folders::Right,
        Some(Judged::Unsure(f)) => Folders::Unsure(Some(f)),
        Some(Judged::Wrong(d)) => Folders::Wrong(d),
        None => Folders::Unsure(None),
    }
}

/// Whether what the player added to `g` is judged: not where the save may be the game itself, or its launcher
/// says where its saves are.
fn judged(g: &Game) -> bool {
    g.emu.is_none() && g.source != Source::Minecraft
}

/// The picker for a folder in the place of one of a game's.
pub(super) struct Choosing {
    id: GameId,
    old: PathBuf,
    rx: crossbeam_channel::Receiver<Option<PathBuf>>,
}

impl AppState {
    /// What the player's folders of a game are judged by.
    pub(super) fn folder_check(&self, g: &Game) -> Check {
        let secs = |s: &crate::history::Session| i64::try_from(s.secs).unwrap_or(i64::MAX);
        let plays = self.history.of_game(g.id).iter().map(|s| (s.started, secs(s))).collect();
        let busy = !self.launcher.active_games().is_empty();
        Check { plays, fine: self.config.save_backups.fine.clone(), busy }
    }

    /// What the save folders the player added to a game are, as last looked at.
    pub fn folders(&self, id: GameId) -> Folders<'_> {
        let Some(g) = self.library.get(id) else { return Folders::Right };
        match folders(&self.saves, &self.config.save_backups, g) {
            // (Its line isn't said while a game runs.)
            Folders::Wrong(_) if !self.launcher.active_games().is_empty() => Folders::Unsure(None),
            f => f,
        }
    }

    /// The folder the player added to a game that may be the wrong one. Not while a game runs.
    pub fn folder_doubt(&self, id: GameId) -> Option<&Doubt> {
        match self.folders(id) {
            Folders::Wrong(d) => Some(d),
            _ => None,
        }
    }

    /// The folder that isn't known to hold a game's saves yet, where its page says that they are backed up.
    pub fn unsure_folder(&self, id: GameId) -> Option<&Path> {
        use SaveStatus::{BackedUp, InBackups, Last};
        let marked = |s| matches!(s, BackedUp { .. } | Last { .. } | InBackups { settings: false, .. });
        match self.folders(id) {
            Folders::Unsure(f) if self.save_status(id).is_some_and(marked) => f,
            _ => None,
        }
    }

    /// … and the line that says so: with its name where the player added more.
    pub fn unsure_line(&self, id: GameId) -> Option<(PathBuf, String)> {
        let folder = self.unsure_folder(id)?.to_path_buf();
        let line = match self.own_save_folders(id).len() {
            0 | 1 => UNSURE.to_string(),
            _ => format!(
                "Not sure yet that the files in {} are saves.",
                crate::saves::short_path(&folder, &self.paths.home)
            ),
        };
        Some((folder, line))
    }

    /// What the folders the player added to a game hold, for those no backup of it has yet: said as soon as
    /// one is added.
    pub fn new_folders(&self, id: GameId) -> Vec<String> {
        let dialog = self.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let Some(v) = self.page_saves(id).or(dialog).filter(|v| !v.locked && !v.away) else { return vec![] };
        let own = self.own_save_folders(id);
        let backed =
            |p: &Path| v.backups.iter().flat_map(|b| &b.roots).any(|(r, _)| r.starts_with(p) || p.starts_with(r));
        let new = v.holds.iter().filter(|(p, _)| own.contains(p) && !backed(p));
        let line = |(p, h): &(PathBuf, Holds)| {
            let line = h.line(crate::model::now_unix());
            if own.len() > 1 { format!("{}: {line}", crate::saves::short_path(p, &self.paths.home)) } else { line }
        };
        new.map(line).collect()
    }

    #[cfg(test)]
    pub fn pretend_judged(&mut self, id: GameId, judged: Judged) {
        self.saves.known.games.insert(id, (self.own_save_folders(id), judged));
    }

    /// What the player's folders of a game are was found out.
    pub(super) fn folders_judged(&mut self, found: Vec<(GameId, Vec<PathBuf>, Judged)>, all: bool) {
        self.saves.known.games.extend(found.into_iter().map(|(id, of, judged)| (id, (of, judged))));
        self.saves.known.asked = false;
        self.saves.known.due |= !all;
    }

    pub(super) fn game_judged(&mut self, id: GameId, judged: Option<Box<(Vec<PathBuf>, Judged)>>) {
        if let Some(judged) = judged {
            self.saves.known.games.insert(id, *judged);
            // (Once nothing runs, it may be found to look wrong.)
            self.saves.known.busy |= !self.launcher.active_games().is_empty();
        }
    }

    /// Finds out what the player's folders are once the backups are listed, and again after a play and when
    /// something changed: on the backup thread.
    pub(super) fn judge_folders(&mut self) {
        let (plays, k) = (self.history.generation, &self.saves.known);
        let c = &self.config.save_backups;
        let listed = self.saves.totals.as_ref().is_some_and(|t| t.away.is_none());
        let busy = !self.launcher.active_games().is_empty();
        if !(k.due || k.plays != plays || k.busy && !busy) || k.asked || !listed || !self.saves_used() {
            return;
        }
        let added = |g: &&Game| judged(g) && c.own.get(&c.key(g)).is_some_and(|own| !own.is_empty());
        let games: Vec<&Game> = if c.own.is_empty() {
            vec![]
        } else {
            self.library.games.iter().filter(|g| can_back_up(g)).filter(added).collect()
        };
        let owned = self.owned_keys();
        let games: Vec<GameInfo> = games.into_iter().map(|g| self.game_info_in(&owned, g)).collect();
        self.saves.known.due = false;
        self.saves.known.plays = plays;
        self.saves.known.busy = busy;
        if !games.is_empty() {
            self.saves.known.asked = true;
            self.saves_send(Job::Judge { games });
        }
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
