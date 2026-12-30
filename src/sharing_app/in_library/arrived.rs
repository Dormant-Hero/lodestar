//! A game that was copied takes the place of its entry in the library: what the player gave that, and where the player
//! looks at it, go to the game.

use crate::app::AppState;
use crate::model::{GameId, LaunchSpec};
use crate::sharing_app::copies::Start;
use crate::sharing_app::saves::some_names;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Games that are here within this get one message.
const TOGETHER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Arrived {
    /// The entries that were here, and the games they are now.
    now: HashMap<GameId, GameId>,
    /// Names of games the player wasn't told of yet, and since when the first one is here.
    untold: Vec<String>,
    /// Those of them that have to be started once before their saves can come, and the PC that has these.
    start_first: Vec<(String, String)>,
    since: Option<Instant>,
}

impl AppState {
    /// The game that took the place of `game`, which isn't in the library any more.
    pub(crate) fn now_called(&self, game: GameId) -> Option<GameId> {
        let now = self.sharing.in_library.arrived.now.get(&game).copied()?;
        self.library.get(game).is_none().then_some(now)
    }

    /// The entry of the game `game` of the PC `pc`.
    pub(in crate::sharing_app) fn entry_of(&self, pc: i64, game: GameId) -> Option<GameId> {
        let id = self.sharing.in_library.offers.game_for(pc, game)?;
        self.library.get(id).filter(|g| !g.installed).map(|g| g.id)
    }

    /// The Windows folder that the entry had when its game was here once: its saves are in there.
    pub(in crate::sharing_app) fn prefix_of_entry(&self, entry: GameId) -> Option<PathBuf> {
        let LaunchSpec::Command { env, .. } = self.library.get(entry)?.launch.as_ref()? else { return None };
        let prefix = env.iter().find(|(k, _)| k == "WINEPREFIX").map(|(_, v)| PathBuf::from(v))?;
        (prefix.is_absolute() && prefix.is_dir()).then_some(prefix)
    }

    /// `game` is the one that `entry` stood for.
    pub(in crate::sharing_app) fn takes_the_place_of(&mut self, entry: GameId, game: GameId) {
        if entry == game {
            return;
        }
        match self.db.was_copied(entry, game) {
            Ok(()) => {
                self.sharing.in_library.arrived.now.insert(entry, game);
                self.history_reload_at = Some(Instant::now());
                self.reload_library();
            }
            Err(e) => log::warn!("sharing: a copied game couldn't take over its entry: {e:#}"),
        }
    }

    /// The game `id` was copied. The player had said in Edit that it isn't installed: that was before.
    pub(in crate::sharing_app) fn is_here_again(&mut self, id: GameId) {
        let Some(mut edits) = self.library.get(id).map(|g| g.edits.clone()).filter(|e| e.installed == Some(false))
        else {
            return;
        };
        edits.installed = None;
        match self.db.set_edits(id, &edits) {
            Ok(()) => self.reload_library(),
            Err(e) => log::warn!("sharing: a copied game stays as not installed: {e:#}"),
        }
    }

    /// The library was read: the emulated games that were copied may be in it by now.
    pub(crate) fn copied_are_found(&mut self) {
        let done = self.sharing.copies.done.iter_mut().filter(|d| d.start == Start::Rom && d.entry.is_some());
        let mut found = vec![];
        for d in done {
            let is_it = |g: &&crate::model::Game| {
                (g.installed || g.edits.installed == Some(false))
                    && g.emu.as_ref().is_some_and(|e| e.rom == d.main || e.files.contains(&d.main))
            };
            if let Some(id) = self.library.games.iter().find(is_it).map(|g| g.id) {
                found.extend(d.entry.take().map(|entry| (entry, id, d.pc, d.game, d.name.clone())));
            }
        }
        for (entry, id, pc, game, name) in found {
            self.takes_the_place_of(entry, id);
            self.is_here_again(id);
            // (Its name may differ here: nobody has to say which one it is.)
            self.pick_game(pc, id, Some((game, &name)));
        }
    }

    /// `start_first`: its saves of this PC can't come before its first start.
    pub(in crate::sharing_app) fn tell_it_is_here(&mut self, name: String, start_first: Option<String>) {
        let a = &mut self.sharing.in_library.arrived;
        a.start_first.extend(start_first.map(|pc| (name.clone(), pc)));
        a.untold.push(name);
        a.since.get_or_insert_with(Instant::now);
    }

    /// One message for all that got here together, once they are in the library, and never while a game runs.
    pub(in crate::sharing_app) fn tell_what_is_here(&mut self) {
        let Some(since) = self.sharing.in_library.arrived.since else { return };
        if self.sharing.copies.are_added() || self.scan.running || !self.launcher.active_games().is_empty() {
            return;
        }
        if self.sharing.copies.more_come(self.sharing.service.is_some()) {
            let left = TOGETHER.saturating_sub(since.elapsed());
            if !left.is_zero() {
                return self.ctx().request_repaint_after(left);
            }
        }
        let a = &mut self.sharing.in_library.arrived;
        a.since = None;
        let names = std::mem::take(&mut a.untold);
        let first = std::mem::take(&mut a.start_first);
        let mut line = match names.as_slice() {
            [one] => format!("{one} is copied, and in your library."),
            all => format!("{} games are copied, and in your library: {}.", all.len(), some_names(all)),
        };
        if let Some((_, pc)) = first.first() {
            let whose = if names.len() == 1 {
                "its saves, start it once and close it".to_string()
            } else {
                let games: Vec<String> = first.iter().map(|f| f.0.clone()).collect();
                format!("the saves of {}, start each once and close it", some_names(&games))
            };
            line += &format!(" To get {whose}, then go to the page Games on {pc}.");
        }
        self.notify_long(line);
    }
}

#[cfg(test)]
mod tests;
