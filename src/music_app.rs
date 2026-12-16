//! The songs added in Add music, as the app uses them: whether music plays with the controller
//! theme, adding and removing songs on a background thread, and the preview.

use crate::app::AppState;
use crate::config::ThemeMusic;
use crate::media::music;
use std::path::{Path, PathBuf};

impl AppState {
    /// The music chosen for the controller theme in use.
    pub fn theme_music(&self) -> ThemeMusic {
        self.config.controller.theme_music(&self.controller_theme.key)
    }

    /// The added songs play with the controller theme in use.
    pub fn own_songs_play(&self) -> bool {
        self.own_music.play_with(&self.controller_theme, &self.theme_music())
    }

    /// Background music plays in controller mode (Automatic: the theme's music or added songs).
    pub fn music_enabled(&self) -> bool {
        self.config.controller.music_enabled(&self.controller_theme.file, self.own_songs_play())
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

    /// Songs were added (`music::add` on a background thread): read the folder again.
    pub fn songs_added(&mut self, added: &music::Added) {
        self.own_music.refresh();
        let n = added.added.len();
        let mut text = match n {
            0 => "No new songs were added".to_string(),
            1 => "Added 1 song".to_string(),
            n => format!("Added {n} songs"),
        };
        if added.already > 0 {
            text.push_str(&format!(" ({} already there)", added.already));
        }
        if !added.failed.is_empty() {
            text.push_str(&format!("; {} couldn't be copied", added.failed.len()));
        }
        self.notify(text);
    }

    /// Choose which added songs the controller theme `key` plays (None: all).
    pub fn pick_songs(&mut self, key: &str, songs: Option<Vec<PathBuf>>) {
        let mut m = self.config.controller.theme_music(key);
        m.songs = songs.map(|v| v.iter().map(|s| self.own_music.name(s)).collect());
        self.config.controller.set_theme_music(key, m);
        self.save_config();
    }
}
