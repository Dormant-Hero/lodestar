//! Windows games installed with the itch app, as Lodestar starts them (`scan::itch`, `launch::itch`).

use crate::app::AppState;
use crate::db::Db;
use crate::model::{Game, GameId, Install, ItchProton};

impl AppState {
    /// The next of the ways to start game `id`, for a list with one row: Automatic, then each of them.
    pub fn next_launch_via(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let mut e = g.edits.clone();
        let vias = g.launch_vias();
        let next = match e.launch_via.as_deref().and_then(|v| vias.iter().position(|x| *x == v)) {
            None => 0,
            Some(n) => n + 1,
        };
        e.launch_via = vias.get(next).map(|v| v.to_string());
        self.set_edits(id, e);
    }

    /// Adds a session's time to `id`'s. The itch app doesn't know of the ones without it.
    pub(crate) fn count_playtime(&self, id: GameId, secs: u64) -> anyhow::Result<()> {
        count_playtime(&self.db, self.library.get(id), id, secs)
    }

    /// Before `id` starts with Proton for the first time: the prefix it gets stays its own from now on, also when
    /// the game is renamed on itch.io.
    pub(crate) fn itch_keep_prefix(&mut self, id: GameId) {
        let Some(g) = self.library.get(id).filter(|g| g.itch_with_proton() && g.edits.itch.prefix.is_none()) else {
            return;
        };
        let scan = g.installs.iter().find(|i| i.via == Install::PROTON).map(|i| ItchProton::of(&i.launch));
        let Some(prefix) = scan.and_then(|s| s.prefix) else { return };
        let mut e = g.edits.clone();
        e.itch.prefix = Some(prefix);
        self.set_edits(id, e);
    }
}

/// [`AppState::count_playtime`], for `--play` too.
pub(crate) fn count_playtime(db: &Db, game: Option<&Game>, id: GameId, secs: u64) -> anyhow::Result<()> {
    if game.is_some_and(Game::itch_with_proton) { db.add_own_playtime(id, secs) } else { db.add_playtime(id, secs) }
}

#[cfg(test)]
mod tests;
