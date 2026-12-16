//! "Add music" (menu → Add music…, Settings → Controller, or controller mode's Settings →
//! Audio): songs for controller mode's background music. Picked or dropped songs (or every song
//! in a folder) are copied into Lodestar's music folder on a background thread (`media::music`);
//! the user's own files stay where they are. The list shows each song's length, plays one to
//! listen (through the app's mixer, stopped when the screen closes) and removes Lodestar's
//! copy. Below the list: which songs the controller theme in use plays.

use super::dialogs::{Buttons, body_height, footer, hint_text, modal, title};
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::config::YourSongs;
use crate::media::music;
use crate::ui::widgets::{Icon, lazy_spinner, mix, paint_icon, with_alpha};
use crossbeam_channel::{Receiver, TryRecvError};
use egui::{RichText, Sense, Stroke, Ui, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Songs and their lengths, read in the background.
type Lengths = Vec<(PathBuf, Option<f64>)>;

/// The screen's state while it is open.
#[derive(Default)]
pub(crate) struct AddMusicDlg {
    /// The file or folder picker's answer.
    picker: Option<Receiver<Vec<PathBuf>>>,
    /// Songs being copied in.
    copying: Option<Receiver<music::Added>>,
    /// Lengths read so far (None: the song doesn't say), and the ones being read.
    lengths: HashMap<PathBuf, Option<f64>>,
    reading: Option<Receiver<Lengths>>,
    /// What the last action did ("Added 3 songs").
    note: Option<String>,
}

/// What the screen wants after this frame.
pub(crate) enum Outcome {
    Keep,
    Close,
}

impl AddMusicDlg {
    /// Copy the songs among `paths` into the music folder (in the background).
    pub fn add_paths(&mut self, st: &AppState, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.copying.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        let dir = st.own_music.dir.clone();
        let started = std::thread::Builder::new().name("music-add".into()).spawn(move || {
            let _ = tx.send(music::add(&dir, &paths));
        });
        if started.is_ok() {
            self.copying = Some(rx);
            self.note = None;
        }
    }

    /// Answers from the background: picked files, copies made, lengths read.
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
        if let Some(rx) = &self.copying {
            match rx.try_recv() {
                Ok(added) => {
                    self.copying = None;
                    self.note = Some(added_text(&added));
                    st.songs_added(&added);
                }
                Err(TryRecvError::Disconnected) => self.copying = None,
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
        let unknown: Vec<PathBuf> =
            st.own_music.songs.iter().filter(|s| !self.lengths.contains_key(*s)).cloned().collect();
        if self.reading.is_none() && !unknown.is_empty() {
            let (tx, rx) = crossbeam_channel::bounded(1);
            let started = std::thread::Builder::new().name("music-lengths".into()).spawn(move || {
                let _ = tx.send(unknown.into_iter().map(|s| (s.clone(), music::length(&s))).collect::<Vec<_>>());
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

/// "Added 3 songs (1 already there)".
pub(crate) fn added_text(a: &music::Added) -> String {
    let mut t = match a.added.len() {
        0 if a.already > 0 || !a.failed.is_empty() => "No new songs".to_string(),
        0 => "No songs (mp3, ogg, flac, wav) found there".to_string(),
        1 => "Added 1 song".to_string(),
        n => format!("Added {n} songs"),
    };
    if a.already > 0 {
        t.push_str(&format!(" ({} already there)", a.already));
    }
    if !a.failed.is_empty() {
        t.push_str(&format!("; {} couldn't be copied", a.failed.len()));
    }
    t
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
    if d.copying.is_some() || d.reading.is_some() || st.music_preview.is_some() {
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
        drop_area(ui, d, pal);
        ui.add_space(10.0);
        let body_h = (body_height(ui, in_main) - 8.0).max(160.0);
        songs_list(ui, st, d, body_h * 0.62, pal);
        ui.add_space(8.0);
        theme_choice(ui, st, pal);
        let n = st.own_music.songs.len();
        let clicked = footer(ui, pal, Buttons::primary("Done", true), |ui| {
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
fn drop_area(ui: &mut Ui, d: &mut AddMusicDlg, pal: &Pal) {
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
            if d.copying.is_some() {
                lazy_spinner(ui, 12.0, pal.accent);
                ui.label(RichText::new("Copying the songs…").size(12.0).color(pal.dim));
            } else if let Some(n) = &d.note {
                ui.label(RichText::new(n).size(12.0).color(pal.dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = d.picker.is_some() || d.copying.is_some();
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
    let mut ticks: Option<Vec<PathBuf>> = picking.then(|| st.own_music.picked(&choice));
    let mut ticked_changed = false;
    egui::ScrollArea::vertical().id_salt("ls_add_music_songs").max_height(h).auto_shrink([false, true]).show(
        ui,
        |ui| {
            for song in st.own_music.songs.clone() {
                ui.horizontal(|ui| {
                    if let Some(t) = ticks.as_mut() {
                        let mut on = t.contains(&song);
                        if ui.checkbox(&mut on, "").on_hover_text("This theme plays it").changed() {
                            if on {
                                t.push(song.clone());
                            } else {
                                t.retain(|s| *s != song);
                            }
                            ticked_changed = true;
                        }
                    }
                    let is_playing = playing.as_ref() == Some(&song);
                    let (label, tip) = if is_playing { ("Stop", "Stop listening") } else { ("Play", "Listen to it") };
                    if ui.add(egui::Button::new(label).min_size(vec2(52.0, 0.0))).on_hover_text(tip).clicked() {
                        play = Some((!is_playing).then(|| song.clone()));
                    }
                    let name = st.own_music.name(&song);
                    ui.label(RichText::new(&name).size(13.5).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Remove").frame(false))
                            .on_hover_text("Removes Lodestar's copy; your own file stays where it is")
                            .clicked()
                        {
                            remove = Some(song.clone());
                        }
                        let len = match d.lengths.get(&song) {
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
        st.pick_songs(&key, Some(t));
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
    if !has_own || m.yours != YourSongs::No {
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
}

impl DesktopUi {
    /// Open Add music (on top of whatever was open; already open, it stays as it is).
    pub(super) fn open_add_music(&mut self, _st: &AppState) {
        self.dlg.add_music.get_or_insert_with(AddMusicDlg::default);
    }
}

#[cfg(test)]
mod tests;
