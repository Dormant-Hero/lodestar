//! Choosing and showing themes: the theme each mode uses, its colour scheme, and loading it
//! again when its files change.

use super::*;

impl AppState {
    /// The controller theme `key` with the colour scheme the user picked for it.
    pub fn load_controller_theme(&self, key: &str) -> (Arc<Theme>, Option<String>) {
        self.themes.load_with_scheme(key, self.config.controller.color_scheme.as_deref())
    }

    /// Switch `part`'s mode to listed theme `key`. When it can't be loaded the player is told
    /// why, and the theme shown and the saved choice stay as they were (no other theme is
    /// saved in its place). Whether it switched.
    pub fn use_theme(&mut self, part: Part, key: &str) -> bool {
        let scheme = match part {
            Part::Desktop => self.config.desktop_color_scheme.as_deref(),
            Part::Controller => self.config.controller.color_scheme.as_deref(),
        };
        match self.themes.try_load_with_scheme(key, scheme) {
            Ok(theme) => {
                self.show_theme(part, theme);
                true
            }
            Err(problem) => {
                self.notify_error(problem);
                false
            }
        }
    }

    /// Pick colour scheme `scheme` (None: the theme's own) for `part`'s mode and show it.
    pub fn set_color_scheme(&mut self, part: Part, scheme: Option<String>) {
        match part {
            Part::Desktop => self.config.desktop_color_scheme = scheme,
            Part::Controller => self.config.controller.color_scheme = scheme,
        }
        self.reshow_theme(part);
    }

    /// Load the theme `part`'s mode is set to again, with its colour scheme (the scheme or the
    /// theme's files changed). While that theme can't be loaded, Lodestar's own theme is drawn
    /// in its place, as at start, and the choice stays saved: a change to something else never
    /// swaps a broken theme for Lodestar.
    pub fn reshow_theme(&mut self, part: Part) {
        let (saved, scheme) = match part {
            Part::Desktop => (&self.config.desktop_theme, self.config.desktop_color_scheme.as_deref()),
            Part::Controller => (&self.config.controller.theme, self.config.controller.color_scheme.as_deref()),
        };
        let (theme, problem) = self.themes.load_with_scheme(saved, scheme);
        match problem {
            None => self.show_theme(part, theme),
            Some(p) => {
                self.notify_error(p);
                self.draw_theme(part, theme);
                self.save_config();
            }
        }
    }

    /// Show `theme` in `part`'s mode and save it as that mode's choice.
    fn show_theme(&mut self, part: Part, theme: Arc<Theme>) {
        match part {
            Part::Desktop => self.config.desktop_theme = theme.key.clone(),
            Part::Controller => self.config.controller.theme = theme.key.clone(),
        }
        self.draw_theme(part, theme);
        self.save_config();
    }

    /// Draw `part`'s mode with `theme`, leaving the saved choice as it is.
    fn draw_theme(&mut self, part: Part, theme: Arc<Theme>) {
        match part {
            Part::Desktop => {
                self.desktop_theme = theme;
                self.style_generation += 1;
            }
            Part::Controller => self.controller_theme = theme,
        }
    }

    /// The key of the theme `part`'s mode shows, as the theme list knows it (the pickers mark
    /// it chosen): the saved choice, also when it was saved under a theme's older name or in
    /// other case ("Playnite Classic", "meridian"). While that names no installed theme, or
    /// one that fails to load, Lodestar's own theme, which is drawn in its place. Never the
    /// theme a live preview shows.
    pub fn theme_key(&self, part: Part) -> &str {
        match self.set_to(part) {
            Some(key) if !self.themes.failed_to_load(key) => key,
            _ => crate::theme::builtin::SOURCES[0].0,
        }
    }

    /// The identity of the controller theme drawn, which the player's choices for it are kept
    /// by (`ControllerConfig::theme_choices`). None for a theme the list doesn't hold (the
    /// creator's test run).
    pub fn controller_identity(&self) -> Option<&str> {
        let key = &self.controller_theme.key;
        self.themes.list().iter().find(|i| i.key == *key).map(|i| i.identity.as_str())
    }

    /// The player's "Game background" for the controller theme drawn.
    pub fn game_background(&self) -> crate::config::GameBackground {
        self.controller_identity().map(|id| self.config.controller.game_background(id)).unwrap_or_default()
    }

    /// The listed theme `part`'s mode is set to, also when it fails to load (None: the saved
    /// choice names no installed theme). Removing, deleting and reloading a theme go by this.
    fn set_to(&self, part: Part) -> Option<&str> {
        let saved = match part {
            Part::Desktop => &self.config.desktop_theme,
            Part::Controller => &self.config.controller.theme,
        };
        self.themes.find(saved).map(|i| i.key.as_str())
    }

    /// Whether either mode is set to theme `key`.
    pub fn uses_theme(&self, key: &str) -> bool {
        [Part::Desktop, Part::Controller].into_iter().any(|p| self.set_to(p) == Some(key))
    }

    /// Before theme `key` goes: each mode set to it switches to Lodestar's own theme, so
    /// nothing is left pointing at a folder that is gone.
    pub fn leave_theme(&mut self, key: &str) {
        for part in [Part::Desktop, Part::Controller] {
            if self.set_to(part) == Some(key) {
                self.use_theme(part, "Lodestar");
            }
        }
    }

    /// Theme `key`'s files changed (installed again, options rebuilt): each mode set to it
    /// loads it again, so the change shows at once. When it no longer loads, the mode stays
    /// set to it (`reshow_theme`).
    pub fn reload_theme(&mut self, key: &str) {
        for part in [Part::Desktop, Part::Controller] {
            if self.set_to(part) == Some(key) {
                self.reshow_theme(part);
            }
        }
    }
}
