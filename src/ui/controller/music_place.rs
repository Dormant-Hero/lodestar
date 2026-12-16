//! Songs per place: where controller mode is for them (the category shown or focused, the game
//! whose page is open), taken once the player stays a moment, so the music doesn't change with
//! every move along a row; and the "Song" menu that chooses one for a game, a category or
//! everywhere.

use super::lists::card_name;
use super::menu::{Act, Item, Menu, MenuKind};
use super::{ControllerUi, Screen};
use crate::app::AppState;
use crate::config::SongFor;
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
    /// The category the player is in or on, and its name (the Library menu's "Song for …").
    pub(super) fn song_category(&self, st: &AppState) -> Option<(String, String)> {
        let key = self.place_now(st).category?;
        let c = self.colls.iter().find(|c| c.collection.key() == key)?;
        Some((key, card_name(&c.collection)))
    }

    /// The "Song" menu of `place`: no song of its own, or one of the added songs. Without
    /// songs, the way to add some.
    pub(super) fn song_items(st: &AppState, place: &SongFor) -> Vec<Item> {
        let own = &st.own_music;
        if own.songs.is_empty() {
            return vec![
                Item::info("No songs added yet", "Add music in desktop mode, then choose a song here."),
                Item::action(super::settings::ADD_MUSIC, Act::AddMusicInDesktop),
            ];
        }
        let cur = st.config.controller.place_songs.get(place);
        let mark = |b: bool| if b { "Current" } else { "" };
        let none = if *place == SongFor::Everywhere { "None" } else { "No song of its own" };
        let mut v = vec![Item::value(none, mark(cur.is_none()), Act::SetSong(place.clone(), None))];
        for name in own.songs.iter().map(|p| own.name(p)) {
            let current = cur == Some(name.as_str());
            v.push(Item::value(name.clone(), mark(current), Act::SetSong(place.clone(), Some(name))));
        }
        v
    }

    /// Open the "Song" menu of `place` (`what`: the place's name, under the title).
    pub(super) fn open_song_menu(&mut self, st: &AppState, place: SongFor, what: String, now: f64) {
        let cur = st.config.controller.place_songs.get(&place).map(str::to_string);
        let mut m = Menu::new(MenuKind::Songs, "Song", Self::song_items(st, &place), now).with_subtitle(what);
        m.select_act(&Act::SetSong(place, cur));
        self.menus.push(m);
    }

    /// A song chosen in the "Song" menu: kept, and the menus under it show it.
    pub(super) fn set_song(&mut self, st: &mut AppState, place: &SongFor, song: Option<String>) {
        st.choose_song(place, song);
        self.menus.pop();
        self.refresh_quick(st);
        let games: Vec<_> = self
            .menus
            .iter()
            .filter_map(|m| match m.kind {
                MenuKind::GameOptions(id) => Some(id),
                _ => None,
            })
            .collect();
        for id in games {
            self.refresh_game_options(st, id);
        }
    }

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
        // Leaving a game's page for its category is as quick as opening it.
        let back = st.music_place.game.is_some() && self.music_place.seen.category == st.music_place.category;
        let wait = if self.music_place.seen.game.is_some() || back { GAME_SECS } else { CATEGORY_SECS };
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

    #[test]
    fn a_song_is_chosen_from_a_games_menu_the_library_menu_and_settings() {
        use crate::config::{Config, SongPriority};
        use crate::ui::controller::settings::{SONG_EVERYWHERE, SONG_PRIORITY, places_text};
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.library = Library::new(vec![steam(1, "Alan Wake"), steam(2, "Bastion")]);
        let mut ui = ControllerUi::new();
        ui.refresh_collections(&st.library);
        let value = |items: &[Item], l: &str| items.iter().find(|i| i.label == l).map(|i| i.value.clone());
        let game = SongFor::Game("steam:1".into());
        // No songs added: no Song in the game's menu, and its menu says how to add some.
        assert_eq!(value(&ui.game_option_items(&st, 1), "Song"), None);
        let items = ControllerUi::song_items(&st, &game);
        assert_eq!(items.last().and_then(|i| i.act.clone()), Some(Act::AddMusicInDesktop));
        for n in ["a.mp3", "b.mp3"] {
            crate::test_support::write_file(&st.own_music.dir.join(n), n.as_bytes());
        }
        st.own_music.refresh();
        assert_eq!(value(&ui.game_option_items(&st, 1), "Song"), Some(Some(String::new())));
        // The game's Song menu: none yet, then one chosen; kept in the settings file.
        ui.menu_act(&mut st, Act::SongMenu(game.clone(), "Alan Wake".into()), 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!(m.kind, MenuKind::Songs);
        let labels: Vec<_> = m.items.iter().map(|i| (i.label.as_str(), i.value.as_deref())).collect();
        assert_eq!(labels, [("No song of its own", Some("Current")), ("a.mp3", Some("")), ("b.mp3", Some(""))]);
        ui.menu_act(&mut st, Act::SetSong(game.clone(), Some("b.mp3".into())), 0.0);
        assert!(ui.menus.is_empty(), "back where it was opened");
        assert_eq!(Config::load(&st.paths).controller.place_songs.get(&game), Some("b.mp3"));
        assert_eq!(value(&ui.game_option_items(&st, 1), "Song"), Some(Some("b.mp3".into())));
        // The Library menu: the song of the category the player is on.
        ui.coll_sel = ui.colls.iter().position(|c| c.collection.key() == "installed").unwrap();
        assert_eq!(value(&ui.library_items(&st), "Song for Installed"), Some(Some(String::new())));
        // Settings → Audio: the song for everywhere; with it and another, which one wins.
        let audio = |ui: &mut ControllerUi, st: &AppState| {
            ui.open_settings(st, 0.0);
            ui.settings_tab(st, 4);
            ui.menus.last().unwrap().items.clone()
        };
        let items = audio(&mut ui, &st);
        assert_eq!(value(&items, SONG_EVERYWHERE), Some(Some("None".into())));
        assert_eq!(value(&items, SONG_PRIORITY), None, "only one song chosen: nothing overlaps");
        st.choose_song(&SongFor::Everywhere, Some("a.mp3".into()));
        let items = audio(&mut ui, &st);
        assert_eq!(value(&items, SONG_PRIORITY), Some(Some(SongPriority::Specific.label().into())));
        let text = value(&items, "Where the music comes from").flatten().unwrap();
        assert_eq!(text, "“a.mp3” plays everywhere, except where a game or category has a song of its own (1 game).");
        ui.menu_act(&mut st, Act::Setting(super::super::menu::Setting::SongPriority), 0.0);
        assert_eq!(Config::load(&st.paths).controller.place_songs.priority, SongPriority::Everywhere);
        assert_eq!(places_text(&st.config.controller.place_songs, &st.own_music).unwrap(), "“a.mp3” plays everywhere.");
        // None for everywhere: the others' own songs.
        st.choose_song(&SongFor::Everywhere, None);
        st.choose_song(&SongFor::Category("installed".into()), Some("a.mp3".into()));
        assert_eq!(
            places_text(&st.config.controller.place_songs, &st.own_music).unwrap(),
            "Songs of their own for 1 category and 1 game play there."
        );
        // Songs removed from the folder aren't counted.
        st.remove_song(&st.own_music.dir.join("a.mp3")).unwrap();
        assert_eq!(
            places_text(&st.config.controller.place_songs, &st.own_music).unwrap(),
            "Songs of their own for 1 game play there."
        );
        st.remove_song(&st.own_music.dir.join("b.mp3")).unwrap();
        assert_eq!(places_text(&st.config.controller.place_songs, &st.own_music), None, "none of them there now");
    }

    #[test]
    fn settings_mention_other_places_songs_where_none_plays() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        crate::test_support::write_file(&st.own_music.dir.join("a.mp3"), b"a");
        st.own_music.refresh();
        // A music folder chosen and none of the added songs picked for the theme: silent here.
        st.config.controller.music_folder = Some("/srv/music".into());
        let key = st.controller_theme.key.clone();
        st.pick_songs(&key, Some(vec![]));
        st.choose_song(&SongFor::Game("steam:1".into()), Some("a.mp3".into()));
        assert!(!st.music_enabled(), "no song for this place");
        let mut ui = ControllerUi::new();
        ui.open_settings(&st, 0.0);
        ui.settings_tab(&st, 4);
        let items = &ui.menus.last().unwrap().items;
        let info = items.iter().find(|i| i.label == "Where the music comes from").and_then(|i| i.value.clone());
        assert_eq!(info.as_deref(), Some("Songs of their own for 1 game play there."));
        assert!(!items.iter().any(|i| i.label == "Sounds and music are off"));
    }
}
