//! The songs added in Add music, as the app uses them: whether music plays with the controller
//! theme.

use crate::app::AppState;
use crate::config::ThemeMusic;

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
}
