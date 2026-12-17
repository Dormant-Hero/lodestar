//! Add music → "Songs for games and categories": a song for everywhere, for a category or for
//! a game, from the songs added; and which one plays when they overlap. A game's row also comes
//! from its right-click menu → Song….

use super::AddMusicDlg;
use crate::app::AppState;
use crate::config::{PlaceSongs, SongFor, SongPriority};
use crate::media::music::game_key;
use crate::ui::controller::categories::card_name;
use crate::ui::desktop::Pal;
use crate::ui::desktop::dialogs::hint_text;
use egui::{RichText, Ui};
use std::collections::HashMap;

/// The names of the categories and games with a song, by key; worked out again when the
/// library or the places with a song change (reading them takes a pass over the library).
#[derive(Default)]
pub(super) struct Names {
    /// Library generation and the keys they were read for.
    read_for: Option<(u64, Vec<String>)>,
    categories: HashMap<String, String>,
    games: HashMap<String, String>,
}

/// The section is shown: songs are added, or a place still has one chosen.
pub(super) fn shown(st: &AppState) -> bool {
    !st.own_music.songs.is_empty() || st.config.controller.place_songs.any()
}

/// The section, folded until a song is chosen for a place or a game's Song… opened the screen;
/// at most `max_h` tall (it scrolls past that).
pub(super) fn places(ui: &mut Ui, st: &mut AppState, d: &mut AddMusicDlg, max_h: f32, pal: &Pal) {
    d.places_open = false;
    if !shown(st) {
        // Song… of a game with no songs added yet: say what comes first.
        if let Some(name) = d.pending.iter().find_map(|p| match p {
            SongFor::Game(k) => d.names.get(k),
            _ => None,
        }) {
            hint_text(ui, &format!("Add songs above, then choose one for {name} here."), pal);
        }
        return;
    }
    let open = st.config.controller.place_songs.any() || !d.pending.is_empty();
    let r = egui::CollapsingHeader::new(RichText::new("Songs for games and categories").strong().color(pal.text))
        .id_salt("ls_add_music_places")
        .open(d.open_places.take())
        .default_open(open)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("ls_add_music_places_scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| section(ui, st, d, pal));
        });
    d.places_open = r.openness > 0.0;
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
        refresh_names(&mut d.place_names, st, &places, &d.pending);
        let rows = places
            .categories
            .keys()
            .map(|k| SongFor::Category(k.clone()))
            .chain(places.games.keys().map(|k| SongFor::Game(k.clone())))
            .chain(d.pending.iter().filter(|p| places.get(p).is_none()).cloned());
        for place in rows.collect::<Vec<_>>() {
            let (key, name) = match &place {
                SongFor::Category(k) => (k, d.place_names.categories.get(k).cloned()),
                SongFor::Game(k) => (k, d.place_names.games.get(k).or_else(|| d.names.get(k)).cloned()),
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
        if let Some(key) = category_box(ui, st, &places, &d.pending) {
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

/// The categories without a song or a row yet, by group (Platforms, Sources, Collections,
/// Filters); the key of the one chosen. Listed only while the box is open.
fn category_box(ui: &mut Ui, st: &AppState, places: &PlaceSongs, pending: &[SongFor]) -> Option<String> {
    let mut pick = None;
    egui::ComboBox::from_id_salt("ls_place_category").selected_text("Choose a category…").width(240.0).show_ui(
        ui,
        |ui| {
            for (heading, rows) in crate::ui::controller::categories::checklist(&st.library) {
                ui.label(RichText::new(heading).small().strong());
                for (c, label) in rows {
                    let key = c.collection.key();
                    let listed = places.categories.contains_key(&key)
                        || pending.iter().any(|p| matches!(p, SongFor::Category(k) if *k == key));
                    if !listed && ui.selectable_label(false, label).clicked() {
                        pick = Some(key);
                    }
                }
            }
        },
    );
    pick
}

/// Read the names of the places with rows again when the library or those places changed.
fn refresh_names(n: &mut Names, st: &AppState, places: &PlaceSongs, pending: &[SongFor]) {
    let keys: Vec<String> = places
        .categories
        .keys()
        .chain(places.games.keys())
        .chain(pending.iter().filter_map(|p| match p {
            SongFor::Category(k) | SongFor::Game(k) => Some(k),
            SongFor::Everywhere => None,
        }))
        .cloned()
        .collect();
    let read_for = Some((st.library.generation, keys));
    if n.read_for == read_for {
        return;
    }
    let wanted = |k: &String| read_for.as_ref().is_some_and(|(_, keys)| keys.contains(k));
    n.categories = st
        .library
        .categories()
        .into_iter()
        .map(|c| (c.collection.key(), card_name(&c.collection)))
        .filter(|(k, _)| wanted(k))
        .collect();
    n.games = if places.games.is_empty() {
        HashMap::new()
    } else {
        st.library
            .games
            .iter()
            .filter_map(|g| {
                let k = game_key(g);
                places.games.contains_key(&k).then(|| (k, g.display_name().to_string()))
            })
            .collect()
    };
    n.read_for = read_for;
}
