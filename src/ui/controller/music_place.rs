//! Songs per place: where controller mode is for them (the category shown or focused, the game
//! whose page is open), taken once the player stays a moment, so the music doesn't change with
//! every move along a row.

use super::{ControllerUi, Screen};
use crate::app::AppState;
use crate::media::music::{Place, game_key};

/// A category is taken after staying on it this long.
pub(super) const CATEGORY_SECS: f64 = 1.5;
/// A game page, and leaving it, sooner: opening one is a choice, not a move along a row.
pub(super) const GAME_SECS: f64 = 0.4;

/// The place last seen and since when.
#[derive(Debug, Default)]
pub(super) struct Settle {
    seen: Place,
    since: f64,
}

impl ControllerUi {
    /// The category and game page under the player now.
    fn place_now(&self, st: &AppState) -> Place {
        let category = match self.screen {
            Screen::Details | Screen::Games => self.cur,
            Screen::Home if !self.home.rail_focus => self.home.rows.get(self.home.row).map(|(ci, _)| *ci),
            Screen::Collections if !self.home.rail_focus => Some(self.coll_sel),
            _ => None,
        };
        let game = match self.screen {
            Screen::Details => self.details.as_ref().and_then(|d| st.library.get(d.game)).map(game_key),
            _ => None,
        };
        Place { category: category.and_then(|i| self.colls.get(i)).map(|c| c.collection.key()), game }
    }

    /// Bring `st.music_place` up to date (`frame_start`). Nothing to follow while no song is
    /// chosen for a place.
    pub(super) fn settle_music_place(&mut self, st: &mut AppState, now: f64) {
        if !st.config.controller.place_songs.any() {
            if st.music_place != Place::default() {
                st.music_place = Place::default();
            }
            return;
        }
        let p = self.place_now(st);
        if p != self.music_place.seen {
            self.music_place = Settle { seen: p, since: now };
        }
        let wait = if self.music_place.seen.game.is_some() || st.music_place.game.is_some() {
            GAME_SECS
        } else {
            CATEGORY_SECS
        };
        if self.music_place.seen != st.music_place && now - self.music_place.since >= wait {
            st.music_place = self.music_place.seen.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;
    use crate::model::{Game, Source};

    fn steam(id: i64, name: &str) -> Game {
        Game { id, source: Source::Steam, source_id: id.to_string(), installed: true, ..Game::blank(name) }
    }

    #[test]
    fn the_place_is_taken_once_the_player_stays_a_moment() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![steam(1, "Alan Wake"), steam(2, "Bastion")]);
        let mut ui = ControllerUi::new();
        ui.refresh_collections(&st.library);
        let at = |ui: &ControllerUi, key: &str| ui.colls.iter().position(|c| c.collection.key() == key).unwrap();
        // No song chosen for a place: nothing is followed.
        ui.settle_music_place(&mut st, 0.0);
        ui.settle_music_place(&mut st, 9.0);
        assert_eq!(st.music_place, Place::default());
        st.config.controller.place_songs.everywhere = Some("x.mp3".into());
        // Moving along the categories: none is taken until the player stays on one.
        let (all, installed) = (at(&ui, "all"), at(&ui, "installed"));
        for (t, i) in [(10.0, all), (11.0, installed), (12.0, all), (13.0, installed)] {
            ui.coll_sel = i;
            ui.settle_music_place(&mut st, t);
            assert_eq!(st.music_place, Place::default(), "at {t}");
        }
        ui.settle_music_place(&mut st, 13.0 + CATEGORY_SECS + 0.01);
        assert_eq!(st.music_place.category.as_deref(), Some("installed"));
        // A game's page: its game soon after it opens, and the category it was opened in.
        ui.enter_collection(&st.library, all, 20.0);
        ui.open_details(&st, 20.0);
        ui.settle_music_place(&mut st, 20.0);
        ui.settle_music_place(&mut st, 20.0 + GAME_SECS + 0.01);
        assert_eq!(st.music_place, Place { category: Some("all".into()), game: Some("steam:1".into()) });
        // Back to the list: the game's song goes as soon.
        ui.screen = Screen::Games;
        ui.settle_music_place(&mut st, 30.0);
        ui.settle_music_place(&mut st, 30.0 + GAME_SECS + 0.01);
        assert_eq!(st.music_place, Place { category: Some("all".into()), game: None });
    }
}
