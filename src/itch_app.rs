//! Windows games installed with the itch app, as Lodestar starts them (`scan::itch`, `launch::itch`).

use crate::app::AppState;
use crate::db::Db;
use crate::model::{Game, GameId, Install, ItchProton, UserEdits};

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
        if let Some(e) = self.library.get(id).and_then(prefix_kept) {
            self.set_edits(id, e);
        }
    }
}

pub mod ask;

/// `g`'s edits with the prefix the scan has for it, when it has none of its own yet.
pub(crate) fn prefix_kept(g: &Game) -> Option<UserEdits> {
    let scan = g.installs.iter().find(|i| i.via == Install::PROTON).map(|i| ItchProton::of(&i.launch))?;
    let mut e = g.edits.clone();
    e.itch.prefix = Some(scan.prefix.filter(|_| e.itch.prefix.is_none())?);
    Some(e)
}

/// [`AppState::count_playtime`], for `--play` too.
pub(crate) fn count_playtime(db: &Db, game: Option<&Game>, id: GameId, secs: u64) -> anyhow::Result<()> {
    if game.is_some_and(Game::itch_with_proton) { db.add_own_playtime(id, secs) } else { db.add_playtime(id, secs) }
}

#[cfg(test)]
pub(crate) mod tests;
