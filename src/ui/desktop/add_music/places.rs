//! Add music → "Songs for games and categories": a song for everywhere, for a category or for
//! a game, from the songs added; and which one plays when they overlap. A game's row also comes
//! from its right-click menu → Song….

use super::AddMusicDlg;
use crate::app::AppState;
use crate::config::{SongFor, SongPriority};
use crate::media::music::game_key;
use crate::ui::desktop::Pal;
use crate::ui::desktop::dialogs::hint_text;
use egui::{RichText, Ui};
use std::collections::HashMap;

/// The section, folded until a song is chosen for a place or a game's Song… opened the screen.
pub(super) fn places(ui: &mut Ui, st: &mut AppState, d: &mut AddMusicDlg, pal: &Pal) {
    if st.own_music.songs.is_empty() && !st.config.controller.place_songs.any() {
        return;
    }
    let open = st.config.controller.place_songs.any() || !d.pending.is_empty();
    egui::CollapsingHeader::new(RichText::new("Songs for games and categories").strong().color(pal.text))
        .id_salt("ls_add_music_places")
        .open(d.open_places.take())
        .default_open(open)
        .show(ui, |ui| section(ui, st, d, pal));
}

fn section(ui: &mut Ui, st: &mut AppState, d: &mut AddMusicDlg, pal: &Pal) {
    let names: Vec<String> = st.own_music.songs.iter().map(|p| st.own_music.name(p)).collect();
    let mut chosen: Vec<(SongFor, Option<String>)> = vec![];
    let places = st.config.controller.place_songs.clone();
    egui::Grid::new("ls_add_music_places_grid").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label("Everywhere");
        if let Some(s) = song_box(ui, "everywhere", places.everywhere.as_deref(), &names, "None") {
            chosen.push((SongFor::Everywhere, s));
        }
        ui.end_row();
        if places.everywhere.is_some() && (!places.categories.is_empty() || !places.games.is_empty()) {
            ui.label("When songs overlap");
            let mut p = places.priority;
            egui::ComboBox::from_id_salt("ls_song_priority").selected_text(p.label()).width(240.0).show_ui(ui, |ui| {
                for o in SongPriority::ALL {
                    ui.selectable_value(&mut p, o, o.label());
                }
            });
            if p != places.priority {
                st.config.controller.place_songs.priority = p;
                st.save_config();
            }
            ui.end_row();
        }
        // The categories and games with a song, then the ones waiting for one.
        let cats = category_names(st);
        let games = game_names(st, &places.games);
        let rows = places
            .categories
            .keys()
            .map(|k| SongFor::Category(k.clone()))
            .chain(places.games.keys().map(|k| SongFor::Game(k.clone())))
            .chain(d.pending.iter().filter(|p| places.get(p).is_none()).cloned());
        for place in rows.collect::<Vec<_>>() {
            let (key, name) = match &place {
                SongFor::Category(k) => (k, cats.get(k).cloned()),
                SongFor::Game(k) => (k, games.get(k).cloned().or_else(|| d.names.get(k).cloned())),
                SongFor::Everywhere => continue,
            };
            let gone = || format!("{key} (not in your library now)");
            ui.label(RichText::new(name.unwrap_or_else(gone)).color(pal.text));
            if let Some(s) = song_box(ui, key, places.get(&place), &names, "Choose a song") {
                chosen.push((place.clone(), s));
            }
            if ui.add(egui::Button::new("Remove").frame(false)).on_hover_text("No song of its own").clicked() {
                chosen.push((place.clone(), None));
                d.pending.retain(|p| *p != place);
            }
            ui.end_row();
        }
        ui.label("Add a category");
        if let Some(key) = category_box(ui, st, &places) {
            d.pending.push(SongFor::Category(key));
        }
        ui.end_row();
    });
    for (place, song) in chosen {
        st.choose_song(&place, song);
    }
    hint_text(
        ui,
        "A game's song plays on its page in controller mode, a category's while you're in it. \
         Choose a game's song from its right-click menu → Song….",
        pal,
    );
}

/// A song picker; Some(choice) when one was made (None inside: no song).
fn song_box(ui: &mut Ui, id: &str, cur: Option<&str>, names: &[String], none: &str) -> Option<Option<String>> {
    let mut pick = None;
    egui::ComboBox::from_id_salt(("ls_place_song", id)).selected_text(cur.unwrap_or(none)).width(240.0).show_ui(
        ui,
        |ui| {
            if ui.selectable_label(cur.is_none(), none).clicked() {
                pick = Some(None);
            }
            for n in names {
                if ui.selectable_label(cur == Some(n.as_str()), n).clicked() {
                    pick = Some(Some(n.clone()));
                }
            }
        },
    );
    pick.filter(|p| p.as_deref() != cur)
}

/// The categories without a song yet, by group (Platforms, Sources, Collections, Filters);
/// the key of the one chosen.
fn category_box(ui: &mut Ui, st: &AppState, places: &crate::config::PlaceSongs) -> Option<String> {
    let mut pick = None;
    egui::ComboBox::from_id_salt("ls_place_category").selected_text("Choose a category…").width(240.0).show_ui(
        ui,
        |ui| {
            for (heading, rows) in crate::ui::controller::categories::checklist(&st.library) {
                ui.label(RichText::new(heading).small().strong());
                for (c, label) in rows {
                    let key = c.collection.key();
                    if !places.categories.contains_key(&key) && ui.selectable_label(false, label).clicked() {
                        pick = Some(key);
                    }
                }
            }
        },
    );
    pick
}

/// Every category's name by key.
fn category_names(st: &AppState) -> HashMap<String, String> {
    crate::ui::controller::categories::checklist(&st.library)
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .map(|(c, _)| (c.collection.key(), crate::ui::controller::categories::name_of(&c.collection)))
        .collect()
}

/// The names of the games with a song, by key.
fn game_names(st: &AppState, songs: &std::collections::BTreeMap<String, String>) -> HashMap<String, String> {
    if songs.is_empty() {
        return HashMap::new();
    }
    st.library
        .games
        .iter()
        .filter_map(|g| {
            let k = game_key(g);
            songs.contains_key(&k).then(|| (k, g.display_name().to_string()))
        })
        .collect()
}
