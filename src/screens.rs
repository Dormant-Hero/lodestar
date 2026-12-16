//! Which screen Lodestar, controller mode and games open on, and blacking out the other screens
//! (Settings → Display → Screens). Optional, and only on KDE Plasma: KWin is the one desktop
//! that lets a program place windows on a screen (`kwin.rs`); everywhere else these settings are
//! shown greyed out and nothing here runs. Everything defaults to Automatic / off, which leaves
//! the window handling exactly as it was.
//!
//! * `list.rs`: the connected screens, named and numbered the way KDE's Display Configuration
//!   does (EDID model, connector, KDE's priority), joined with winit's monitors.
//!
//! CONTRACT: `available(compositor)` says whether the settings work in this session;
//! `ScreenRef::resolve(screens)` finds a chosen screen among the connected ones (None: not
//! connected now, so Automatic); `Screen::label()` is the picker's text.

use serde::{Deserialize, Serialize};

pub mod list;

pub use list::Screen;

/// The settings work in this session: KDE Plasma (KWin), on Wayland or X11.
pub fn available(compositor: crate::launch::winhide_wayland::Compositor) -> bool {
    compositor == crate::launch::winhide_wayland::Compositor::Kwin
}

/// What the settings say off KDE Plasma (desktop and controller Settings alike).
pub const NOT_KDE: &str = "These only work on KDE Plasma, not on GNOME or other desktops. To choose a \
                           screen there, set your primary display in your desktop's display settings.";

/// `[screens]` in config.toml. None = Automatic (the desktop picks, as without these settings).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreensConfig {
    /// Desktop mode's window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop: Option<ScreenRef>,
    /// Controller mode's window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<ScreenRef>,
}

impl ScreensConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A chosen screen, as kept in the config.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenRef {
    /// Connector name ("DP-2").
    pub output: String,
    /// The name it was chosen by ("ASUS XG27AQDMG"), for "… isn't connected" notes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// KWin-style EDID identifier ("AUS 10226 4294967295 20 2024"), so the screen is still found
    /// on another port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl ScreenRef {
    /// Remember `s`.
    pub fn of(s: &Screen) -> ScreenRef {
        ScreenRef { output: s.output.clone(), name: s.model.clone(), id: s.id.clone() }
    }

    /// The connected screen this names: the one with its EDID identifier (on whatever port;
    /// among identical ones the one on its port), else, when it has none, the one on its port.
    /// None: not connected now.
    pub fn resolve<'a>(&self, screens: &'a [Screen]) -> Option<&'a Screen> {
        let Some(id) = &self.id else {
            return screens.iter().find(|s| s.output == self.output);
        };
        let same: Vec<&Screen> = screens.iter().filter(|s| s.id.as_ref() == Some(id)).collect();
        same.iter().find(|s| s.output == self.output).or(same.first()).copied()
    }

    /// How a picker names it while it isn't connected.
    pub fn short_name(&self) -> String {
        if self.name.is_empty() { self.output.clone() } else { format!("{} ({})", self.name, self.output) }
    }

    /// The note under a picker whose screen isn't connected now.
    pub fn missing_note(&self) -> String {
        format!("{} isn't connected, so Automatic is used until it is.", self.short_name())
    }
}

#[cfg(test)]
mod tests;
