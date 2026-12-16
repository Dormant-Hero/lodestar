//! "Add music" (menu → Add music…, Settings → Controller, or controller mode's Settings →
//! Audio): songs for controller mode's background music. Picked or dropped songs (or every song
//! in a folder) are copied into Lodestar's music folder on a background thread (`media::music`);
//! the user's own files stay where they are. The list shows each song's length, plays one to
//! listen (through the app's mixer, stopped when the screen closes) and removes Lodestar's
//! copy. Below the list: which songs the controller theme in use plays, and songs for games,
//! categories and everywhere (places.rs).

use super::dialogs::{Buttons, body_height, footer, hint_text, modal, title};
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::config::YourSongs;
use crate::media::music;
use crate::ui::widgets::{Icon, lazy_spinner, mix, paint_icon, with_alpha};
use crossbeam_channel::{Receiver, TryRecvError};
use egui::{RichText, Sense, Stroke, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Songs and their lengths, read in the background.
type Lengths = Vec<(PathBuf, Option<f64>)>;

/// The screen's state while it is open. The copying itself is the app's (`AppState::add_songs`),
/// so songs copied after the screen closed still show and play.
#[derive(Default)]
pub(crate) struct AddMusicDlg {
    /// The file or folder picker's answer.
    picker: Option<Receiver<Vec<PathBuf>>>,
    /// Lengths read so far (None: the song doesn't say), and the ones being read.
    lengths: HashMap<PathBuf, Option<f64>>,
    reading: Option<Receiver<Lengths>>,
    /// The music folder's read (`OwnMusic::generation`) whose lengths were asked for.
    lengths_for: u64,
    /// What removing a song did.
    note: Option<String>,
    /// Places waiting for a song (a game's Song…, a category just added), and those games'
    /// names by key.
    pending: Vec<crate::config::SongFor>,
    names: HashMap<String, String>,
    /// Unfold "Songs for games and categories" on the next frame.
    open_places: Option<bool>,
    place_names: places::Names,
    /// "Songs for games and categories" was open last frame (the song list leaves it room).
    places_open: bool,
}

/// What the screen wants after this frame.
pub(crate) enum Outcome {
    Keep,
    Close,
}

impl AddMusicDlg {
    /// Copy the songs among `paths` into the music folder (in the background).
    pub fn add_paths(&mut self, st: &mut AppState, paths: Vec<PathBuf>) {
        self.note = None;
        st.add_songs(paths);
    }

    /// Answers from the background: picked files, lengths read.
    fn poll(&mut self, st: &mut AppState) {
        if let Some(rx) = &self.picker {
            match rx.try_recv() {
                Ok(paths) => {
                    self.picker = None;
                    self.add_paths(st, paths);
                }
                Err(TryRecvError::Disconnected) => self.picker = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Ok(got) => {
                    self.reading = None;
                    self.lengths.extend(got);
                }
                Err(TryRecvError::Disconnected) => self.reading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.reading.is_none() && self.lengths_for != st.own_music.generation {
            self.lengths_for = st.own_music.generation;
            let unknown: Vec<PathBuf> =
                st.own_music.songs.iter().filter(|s| !self.lengths.contains_key(*s)).cloned().collect();
            if unknown.is_empty() {
                return;
            }
            let (tx, rx) = crossbeam_channel::bounded(1);
            let started = std::thread::Builder::new().name("music-lengths".into()).spawn(move || {
                let _ = tx.send(
                    unknown.into_iter().map(|s| (s.clone(), crate::media::decode::length(&s))).collect::<Lengths>(),
                );
            });
            if started.is_ok() {
                self.reading = Some(rx);
            }
        }
    }

    fn pick(&mut self, ctx: &egui::Context, folder: bool) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        let start = dirs::audio_dir().or_else(dirs::home_dir);
        let started = std::thread::Builder::new().name("music-picker".into()).spawn(move || {
            let mut dlg = rfd::FileDialog::new();
            if let Some(d) = start {
                dlg = dlg.set_directory(d);
            }
            let picked = if folder {
                dlg.set_title("Choose a folder of songs").pick_folder().into_iter().collect()
            } else {
                dlg.set_title("Choose songs").add_filter("Songs", &music::EXTS).pick_files().unwrap_or_default()
            };
            let _ = tx.send(picked);
            ctx.request_repaint();
        });
        if started.is_ok() {
            self.picker = Some(rx);
        }
    }
}

/// Draw the screen.
pub(crate) fn add_music_dialog(
    ctx: &egui::Context,
    st: &mut AppState,
    d: &mut AddMusicDlg,
    pal: &Pal,
    fam: &egui::FontFamily,
) -> Outcome {
    d.poll(st);
    let dropped: Vec<PathBuf> = ctx.input(|i| {
        i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
    });
    if !dropped.is_empty() {
        d.add_paths(st, dropped);
    }
    if st.adding_songs() || d.reading.is_some() || st.music_preview.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    let screen = ctx.content_rect();
    let width = (screen.width() - 80.0).clamp(640.0, 900.0);
    let in_main = (screen.height() - 200.0).max(240.0);
    let mut out = Outcome::Keep;
    let (_, close) = modal(ctx, "ls_add_music", pal, width, |ui| {
        title(
            ui,
            "Add music",
            Some(
                "Songs for controller mode's background music. Lodestar keeps its own copy: \
                 your files stay where they are.",
            ),
            pal,
            fam,
        );
        drop_area(ui, st, d, pal);
        ui.add_space(10.0);
        let body_h = (body_height(ui, in_main) - 8.0).max(160.0);
        let top = ui.cursor().top();
        songs_list(ui, st, d, body_h * if d.places_open { 0.4 } else { 0.62 }, pal);
        ui.add_space(8.0);
        theme_choice(ui, st, pal);
        ui.add_space(4.0);
        // Songs per place get what is left of the body (less their heading); they scroll.
        let left = top + body_h - ui.cursor().top() - 30.0;
        places::places(ui, st, d, left.max(90.0), pal);
        let n = st.own_music.songs.len();
        // Done waits for an open file picker, so the songs chosen there aren't lost.
        let clicked = footer(ui, pal, Buttons::primary("Done", d.picker.is_none()), |ui| {
            let words = match n {
                0 => "No songs added yet".to_string(),
                1 => "1 song".to_string(),
                n => format!("{n} songs"),
            };
            ui.label(RichText::new(words).size(13.5));
        });
        if clicked.primary || clicked.cancel {
            out = Outcome::Close;
        }
    });
    if close && d.picker.is_none() {
        out = Outcome::Close;
    }
    if matches!(out, Outcome::Close) {
        st.preview_song(None);
    }
    out
}

/// The dashed area: drop here, or choose files / a folder.
fn drop_area(ui: &mut Ui, st: &AppState, d: &mut AddMusicDlg, pal: &Pal) {
    let frame = egui::Frame::new()
        .fill(mix(pal.surface_alt, pal.bg, 0.4))
        .corner_radius(6)
        .stroke(Stroke::new(1.0, with_alpha(pal.border, 230)))
        .inner_margin(egui::Margin::symmetric(14, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r, Icon::Download, pal.dim);
            ui.label(RichText::new("Drop songs or a folder here").size(14.0).color(pal.text));
            if st.adding_songs() {
                lazy_spinner(ui, 12.0, pal.accent);
                ui.label(RichText::new("Copying the songs…").size(12.0).color(pal.dim));
            } else if let Some(n) = d.note.as_ref().or(st.music_note.as_ref()) {
                ui.label(RichText::new(n).size(12.0).color(pal.dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = d.picker.is_some();
                if ui.add_enabled(!busy, egui::Button::new("Choose folder…").min_size(vec2(0.0, 28.0))).clicked() {
                    d.pick(ui.ctx(), true);
                }
                if ui.add_enabled(!busy, egui::Button::new("Choose files…").min_size(vec2(0.0, 28.0))).clicked() {
                    d.pick(ui.ctx(), false);
                }
            });
        });
    });
}

/// The songs added: name, length, play / stop and remove; a tick for the ones the theme plays
/// when only some were picked for it.
fn songs_list(ui: &mut Ui, st: &mut AppState, d: &mut AddMusicDlg, h: f32, pal: &Pal) {
    if st.own_music.songs.is_empty() {
        ui.label(
            RichText::new("No songs yet. Drop mp3, ogg, flac or wav files here, or choose files or a folder.")
                .size(13.0)
                .color(pal.dim),
        );
        return;
    }
    let playing = st.previewing().map(Path::to_path_buf);
    let key = st.controller_theme.key.clone();
    let choice = st.theme_music();
    let yours = st.controller_theme.file.music.is_empty() || choice.yours != YourSongs::No;
    let picking = yours && choice.songs.is_some();
    let mut play = None;
    let mut remove = None;
    let mut ticks: Option<HashSet<PathBuf>> = picking.then(|| st.own_music.picked(&choice).into_iter().collect());
    let mut ticked_changed = false;
    let row_h = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let songs = &st.own_music.songs;
    egui::ScrollArea::vertical().id_salt("ls_add_music_songs").max_height(h).auto_shrink([false, true]).show_rows(
        ui,
        row_h,
        songs.len(),
        |ui, rows| {
            for song in &songs[rows] {
                ui.horizontal(|ui| {
                    if let Some(t) = ticks.as_mut() {
                        let mut on = t.contains(song);
                        if ui.checkbox(&mut on, "").on_hover_text("This theme plays it").changed() {
                            if on {
                                t.insert(song.clone());
                            } else {
                                t.remove(song);
                            }
                            ticked_changed = true;
                        }
                    }
                    let is_playing = playing.as_ref() == Some(song);
                    let (label, tip) = if is_playing { ("Stop", "Stop listening") } else { ("Play", "Listen to it") };
                    if ui.add(egui::Button::new(label).min_size(vec2(52.0, 0.0))).on_hover_text(tip).clicked() {
                        play = Some((!is_playing).then(|| song.clone()));
                    }
                    let name = st.own_music.name(song);
                    ui.label(RichText::new(&name).size(13.5).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Remove").frame(false))
                            .on_hover_text("Removes Lodestar's copy; your own file stays where it is")
                            .clicked()
                        {
                            remove = Some(song.clone());
                        }
                        let len = match d.lengths.get(song) {
                            Some(Some(s)) => music::length_text(*s),
                            Some(None) => "–".into(),
                            None => String::new(),
                        };
                        ui.label(RichText::new(len).size(12.5).color(pal.dim));
                    });
                });
            }
        },
    );
    if let Some(p) = play {
        st.preview_song(p.as_deref());
    }
    if let Some(s) = remove {
        match st.remove_song(&s) {
            Ok(()) => d.note = Some(format!("Removed {}", s.file_name().unwrap_or_default().to_string_lossy())),
            Err(e) => d.note = Some(format!("Couldn't remove it: {e}")),
        }
    }
    if ticked_changed && let Some(t) = ticks {
        st.pick_songs(&key, Some(t.into_iter().collect()));
    }
}

/// "Music for the controller theme “Name”": the theme's own music or your songs, and all your
/// songs or only some.
fn theme_choice(ui: &mut Ui, st: &mut AppState, pal: &Pal) {
    let name = st.controller_theme.file.theme.name.clone();
    let key = st.controller_theme.key.clone();
    let has_own = !st.controller_theme.file.music.is_empty();
    let mut m = st.theme_music();
    let before = m.clone();
    ui.label(RichText::new(format!("Music for the controller theme “{name}”")).strong().color(pal.text));
    if has_own {
        ui.horizontal(|ui| {
            for y in YourSongs::ALL {
                ui.radio_value(&mut m.yours, y, y.label());
            }
        });
    }
    if (!has_own || m.yours != YourSongs::No) && !st.own_music.songs.is_empty() {
        ui.horizontal(|ui| {
            let mut some = m.songs.is_some();
            ui.radio_value(&mut some, false, "All your songs");
            ui.radio_value(&mut some, true, "Only the songs you tick");
            if some != m.songs.is_some() {
                m.songs = some.then(|| st.own_music.songs.iter().map(|s| st.own_music.name(s)).collect());
            }
        });
    }
    if m != before {
        st.config.controller.set_theme_music(&key, m);
        st.save_config();
    }
    hint_text(
        ui,
        "Controller mode plays them while Background music is Automatic or On (Settings → Controller). \
         Each theme keeps its own choice.",
        pal,
    );
    if st.config.controller.chosen_music_folder().is_some() {
        hint_text(
            ui,
            "A music folder is chosen in controller mode's Settings → Audio, so it plays that folder \
             instead. Choose \"Use the automatic music folder\" there to hear these songs.",
            pal,
        );
    }
}

impl DesktopUi {
    /// Open Add music (on top of whatever was open; already open, it stays as it is).
    pub(super) fn open_add_music(&mut self, st: &mut AppState) {
        if self.dlg.add_music.is_none() {
            st.music_note = None; // an earlier visit's
            self.dlg.add_music = Some(AddMusicDlg::default());
        }
    }

    /// A game's right-click menu → Song…: Add music, with the game's row ready for a song.
    pub(super) fn open_game_song(&mut self, st: &mut AppState, id: crate::model::GameId) {
        let Some(g) = st.library.get(id) else { return };
        let (key, name) = (music::game_key(g), g.display_name().to_string());
        self.open_add_music(st);
        if let Some(d) = self.dlg.add_music.as_mut() {
            let place = crate::config::SongFor::Game(key.clone());
            if !d.pending.contains(&place) {
                d.pending.push(place);
            }
            d.names.insert(key, name);
            d.open_places = Some(true);
        }
    }
}

mod places;
#[cfg(test)]
mod tests;
