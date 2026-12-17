//! The songs added in Add music, as the app uses them: whether music plays with the controller
//! theme, adding (on a background thread, finished even when the screen closed meanwhile) and
//! removing songs, and the preview.

use crate::app::AppState;
use crate::config::{SongFor, ThemeMusic};
use crate::media::music;
use std::path::{Path, PathBuf};

impl AppState {
    /// The music chosen for the controller theme in use.
    pub fn theme_music(&self) -> ThemeMusic {
        self.config.controller.theme_music(&self.controller_theme.key)
    }

    /// The added songs play with the controller theme in use (a music folder chosen in
    /// Settings → Audio plays instead of them).
    pub fn own_songs_play(&self) -> bool {
        self.config.controller.chosen_music_folder().is_none()
            && self.own_music.play_with(&self.controller_theme, &self.theme_music())
    }

    /// Background music plays in controller mode (Automatic: the theme's music, added songs
    /// or the song chosen for where controller mode is).
    pub fn music_enabled(&self) -> bool {
        let yours = self.own_songs_play() || self.place_song_here();
        self.config.controller.music_enabled(&self.controller_theme.file, yours)
    }

    /// A song is chosen for where controller mode is (and still in the music folder). Asked on
    /// every logic pass: nothing to look up while no song is chosen for a place.
    pub fn place_song_here(&self) -> bool {
        music::place_song(&self.config.controller.place_songs, &self.own_music, &self.music_place).is_some()
    }

    /// Choose `song` (its name in the music folder) for `place`, or none, and save it.
    pub fn choose_song(&mut self, place: &SongFor, song: Option<String>) {
        self.config.controller.place_songs.choose(place, song);
        self.save_config();
    }

    /// Play `song` once now (Add music's preview), or stop the preview (None).
    pub fn preview_song(&mut self, song: Option<&Path>) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.music_preview = song.map(|s| (NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), s.to_path_buf()));
    }

    /// The song previewed, while it plays (it is let go once it played to its end).
    pub fn previewing(&mut self) -> Option<&Path> {
        let ended = crate::media::audio::global().status().preview_ended;
        if self.music_preview.as_ref().is_some_and(|(n, _)| *n == ended) {
            self.music_preview = None;
        }
        self.music_preview.as_ref().map(|(_, p)| p.as_path())
    }

    /// Copy the songs among `paths` into Lodestar's music folder on a background thread, one
    /// batch at a time: songs chosen while one is copying follow it.
    pub fn add_songs(&mut self, paths: Vec<PathBuf>) {
        self.music_queue.extend(paths);
        if self.music_copy.is_some() || self.music_queue.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut self.music_queue);
        let (tx, rx) = crossbeam_channel::bounded(1);
        let dir = self.own_music.dir.clone();
        let started = std::thread::Builder::new().name("music-add".into()).spawn(move || {
            let _ = tx.send(music::add(&dir, &paths));
        });
        if started.is_ok() {
            self.music_copy = Some(rx);
            self.music_note = None;
        }
    }

    /// Songs are being copied in (or wait for it).
    pub fn adding_songs(&self) -> bool {
        self.music_copy.is_some() || !self.music_queue.is_empty()
    }

    /// Per pass: a batch of songs copied in. The folder is read again, and when only some
    /// songs play with the controller theme in use, the new ones are ticked for it.
    pub(crate) fn poll_music(&mut self) {
        let Some(rx) = &self.music_copy else { return };
        let added = match rx.try_recv() {
            Ok(a) => a,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.music_copy = None;
                self.own_music.refresh();
                self.add_songs(vec![]);
                return;
            }
        };
        self.music_copy = None;
        self.own_music.refresh();
        let key = self.controller_theme.key.clone();
        let mut m = self.config.controller.theme_music(&key);
        if let Some(names) = &mut m.songs
            && !added.added.is_empty()
        {
            for n in added.added.iter().map(|p| self.own_music.name(p)) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            self.config.controller.set_theme_music(&key, m);
            self.save_config();
        }
        self.music_note = Some(added_text(&added));
        self.add_songs(vec![]); // the next batch, if any
    }

    /// Remove an added song (the copy in Lodestar's music folder; never the original). The
    /// theme choices naming it keep their other songs.
    pub fn remove_song(&mut self, song: &Path) -> std::io::Result<()> {
        if self.music_preview.as_ref().is_some_and(|(_, p)| p == song) {
            self.music_preview = None;
        }
        music::remove(&self.own_music.dir, song)?;
        self.own_music.refresh();
        Ok(())
    }

    /// Choose which added songs the controller theme `key` plays (None: all).
    pub fn pick_songs(&mut self, key: &str, songs: Option<Vec<PathBuf>>) {
        let mut m = self.config.controller.theme_music(key);
        m.songs = songs.map(|v| v.iter().map(|s| self.own_music.name(s)).collect());
        self.config.controller.set_theme_music(key, m);
        self.save_config();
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
