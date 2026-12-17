//! Which screen Lodestar, controller mode and games open on, and blacking out the other screens
//! (Settings → Display → Screens). Optional, and only on KDE Plasma: KWin is the one desktop
//! that lets a program place windows on a screen (`kwin.rs`); everywhere else these settings are
//! shown greyed out and nothing here runs. Everything defaults to Automatic / off, which leaves
//! the window handling exactly as it was.
//!
//! * `list.rs`: the connected screens, named and numbered the way KDE's Display Configuration
//!   does (EDID model, connector, KDE's priority), joined with winit's monitors.
//! * `covers.rs`: when the other screens are blacked out, and which.
//! * `kwin.rs`: the KWin scripts that move windows to a screen and hide the covers when another
//!   program is in front; `session.rs` keeps the long-lived one loaded on a thread of its own.
//!
//! Where Lodestar's own window goes ([`placement`]): fullscreen controller mode asks for
//! fullscreen on the chosen monitor (`ViewportCommand::SetMonitor`, which on Wayland is the
//! protocol's own `xdg_toplevel.set_fullscreen(output)`); a normal window is sent there by a
//! KWin script.
//!
//! CONTRACT: `Support::detect(compositor)` says whether the settings work in this session;
//! `ScreenRef::resolve(screens)` finds a chosen screen among the connected ones (None: not
//! connected now, so Automatic); `Screen::label()` is the picker's text; `placement(..)` is
//! pure.

use serde::{Deserialize, Serialize};

pub mod covers;
pub mod feed;
pub mod kwin;
pub mod list;
pub mod session;

pub use list::Screen;

/// Whether the settings work in this session: KDE Plasma 6 or newer (KWin), on Wayland or X11.
/// The KWin scripts use KWin 6's names (`windowList`, `windowAdded`, `activeWindow`): in Plasma
/// 5's KWin the session script throws as it starts, so the settings stay greyed out there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Support {
    #[default]
    NotKde,
    Plasma5,
    Yes,
}

impl Support {
    /// `kde_session_version`: `KDE_SESSION_VERSION`, which Plasma's session sets (5, 6). A KWin
    /// session without it counts as Plasma 6: Lodestar checks that each script really loaded
    /// (`winhide_wayland::load_kwin_script`), so an older KWin still gets no covers.
    pub fn of(compositor: crate::launch::winhide_wayland::Compositor, kde_session_version: Option<&str>) -> Support {
        if compositor != crate::launch::winhide_wayland::Compositor::Kwin {
            return Support::NotKde;
        }
        match kde_session_version.and_then(|v| v.trim().parse::<u32>().ok()) {
            Some(v) if v < 6 => Support::Plasma5,
            _ => Support::Yes,
        }
    }

    /// This session's.
    pub fn detect(compositor: crate::launch::winhide_wayland::Compositor) -> Support {
        Support::of(compositor, std::env::var("KDE_SESSION_VERSION").ok().as_deref())
    }

    pub fn works(self) -> bool {
        self == Support::Yes
    }

    /// The line Settings shows in place of the greyed-out settings.
    pub fn why_not(self) -> &'static str {
        match self {
            Support::Plasma5 => NEEDS_PLASMA_6,
            _ => NOT_KDE,
        }
    }
}

/// What the settings say off KDE Plasma (desktop and controller Settings alike).
pub const NOT_KDE: &str = "These only work on KDE Plasma, not on GNOME or other desktops. To choose a \
                           screen there, set your primary display in your desktop's display settings.";

/// What they say on Plasma 5.
pub const NEEDS_PLASMA_6: &str = "These only work on KDE Plasma 6 or newer, not on Plasma 5, GNOME or other \
                                  desktops. To choose a screen there, set your primary display in your \
                                  desktop's display settings.";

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
    /// Black out the other screens in controller mode (covers.rs).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blackout_controller: bool,
    /// Black out the other screens while a game Lodestar started is in front.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blackout_playing: bool,
    /// "Screens to black out", for both switches: only the screens in `blackout_screens`
    /// (false: all the other screens, as before this choice existed).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blackout_chosen: bool,
    /// The screens ticked there, by the same identity as the screen pickers. Kept while "All other
    /// screens" is chosen, so going back to the ticks finds them as they were.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blackout_screens: Vec<ScreenRef>,
}

impl ScreensConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the black-out may cover the connected screen `s` (`list`: the connected screens):
    /// any of them under "All other screens", else only a ticked one. A screen never ticked
    /// (one plugged in later too) stays uncovered then. The screen in use is left out by
    /// `covers::wanted`, whatever this says.
    pub fn blackout_covers(&self, s: &Screen, list: &[Screen]) -> bool {
        !self.blackout_chosen || self.blackout_ticked(s, list)
    }

    /// `s` is ticked under "Screens to black out".
    fn blackout_ticked(&self, s: &Screen, list: &[Screen]) -> bool {
        self.blackout_match(list).iter().flatten().any(|&i| list[i].output == s.output)
    }

    /// The connected screen (index in `list`) each ticked screen names, None: not connected now.
    /// Like [`ScreenRef::resolve`], but as a set: ticks that name a screen exactly (its EDID
    /// identifier on its port; its port when it has none) claim it first, then a tick whose
    /// monitor moved port takes a screen with its identifier that no tick has claimed. So of two
    /// identical monitors, unplugging the ticked one doesn't tick the other.
    fn blackout_match(&self, list: &[Screen]) -> Vec<Option<usize>> {
        let exact = |r: &ScreenRef| list.iter().position(|s| s.output == r.output && (r.id.is_none() || s.id == r.id));
        let mut found: Vec<Option<usize>> = self.blackout_screens.iter().map(exact).collect();
        for at in 0..found.len() {
            let Some(id) = self.blackout_screens[at].id.as_ref().filter(|_| found[at].is_none()) else { continue };
            found[at] = (0..list.len()).find(|&i| list[i].id.as_ref() == Some(id) && !found.contains(&Some(i)));
        }
        found
    }

    /// The tick-boxes under "Screens to black out": every connected screen in number order, then
    /// any ticked screen that isn't connected now (so it can be unticked).
    pub fn blackout_rows(&self, list: &[Screen]) -> Vec<BlackoutRow> {
        let found = self.blackout_match(list);
        let mut rows: Vec<BlackoutRow> = list
            .iter()
            .enumerate()
            .map(|(i, s)| BlackoutRow { label: s.label(), ticked: found.contains(&Some(i)), connected: true })
            .collect();
        rows.extend(self.blackout_screens.iter().zip(&found).filter(|(_, f)| f.is_none()).map(|(r, _)| BlackoutRow {
            label: format!("{} (not connected)", r.short_name()),
            ticked: true,
            connected: false,
        }));
        rows
    }

    /// Tick or untick row `i` of [`Self::blackout_rows`]. Unticking a screen that isn't connected
    /// forgets it.
    pub fn toggle_blackout_row(&mut self, i: usize, list: &[Screen]) {
        let found = self.blackout_match(list);
        let keep: Vec<bool> = if let Some(s) = list.get(i) {
            if !found.contains(&Some(i)) {
                self.blackout_screens.push(ScreenRef::of(s));
                return;
            }
            found.iter().map(|f| *f != Some(i)).collect()
        } else {
            let missing = i - list.len();
            let mut n = 0;
            found
                .iter()
                .map(|f| {
                    if f.is_some() {
                        return true;
                    }
                    n += 1;
                    n - 1 != missing
                })
                .collect()
        };
        let mut keep = keep.into_iter();
        self.blackout_screens.retain(|_| keep.next().unwrap_or(true));
    }

    /// Choose "All other screens" (false) or the ticked ones (true). With no screen ticked yet
    /// (the first time, or every tick taken off before), every connected screen starts ticked,
    /// so nothing changes until one is unticked.
    pub fn set_blackout_chosen(&mut self, chosen: bool, list: &[Screen]) {
        if chosen && self.blackout_screens.is_empty() {
            self.blackout_screens = list.iter().map(ScreenRef::of).collect();
        }
        self.blackout_chosen = chosen;
    }

    /// What "Screens to black out" reads as.
    pub fn blackout_choice_label(&self) -> &'static str {
        if self.blackout_chosen { BLACKOUT_CHOSEN } else { BLACKOUT_ALL }
    }
}

/// The two answers to "Screens to black out".
pub const BLACKOUT_ALL: &str = "All other screens";
pub const BLACKOUT_CHOSEN: &str = "Only the ones ticked";

/// What Settings says under "Screens to black out" while screens are ticked.
pub const BLACKOUT_CHOSEN_HELP: &str = "The screen showing Lodestar or the game is never blacked out, ticked \
                                        or not. A screen you connect later stays as it is until you tick it.";

/// One tick-box under "Screens to black out".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackoutRow {
    /// "1 · ASUS XG27AQDMG (DP-2), 2560×1440", or "<name> (not connected)".
    pub label: String,
    pub ticked: bool,
    pub connected: bool,
}

/// What to do with Lodestar's main window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Leave it where it is (Automatic, the screen isn't connected, or it is there already).
    Stay,
    /// Fullscreen on winit's monitor with this index.
    Fullscreen(usize),
    /// Send it to this screen (connector) with a KWin script.
    Send(String),
}

/// Where Lodestar's main window should go: `controller` mode or desktop mode, fullscreen or
/// not; `here` is the screen it is on now, when known.
pub fn placement(
    cfg: &ScreensConfig,
    controller: bool,
    fullscreen: bool,
    list: &[Screen],
    here: Option<&str>,
) -> Placement {
    let chosen = if controller { &cfg.controller } else { &cfg.desktop };
    let Some(s) = chosen.as_ref().and_then(|r| r.resolve(list)) else { return Placement::Stay };
    if here == Some(s.output.as_str()) {
        return Placement::Stay;
    }
    match (controller && fullscreen, s.index) {
        (true, Some(i)) => Placement::Fullscreen(i),
        // winit doesn't list it: a fullscreen window is moved by KWin like any other.
        _ => Placement::Send(s.output.clone()),
    }
}

/// A screen is chosen for desktop mode's window, it is connected (`list`), and this session can
/// place it there: the place it was left in isn't restored at start (X11), the chosen screen
/// decides. A chosen screen that isn't connected places nothing, so the remembered place stays.
pub fn places_desktop_window(cfg: &ScreensConfig, support: Support, controller_start: bool, list: &[Screen]) -> bool {
    support.works() && !controller_start && cfg.desktop.as_ref().is_some_and(|r| r.resolve(list).is_some())
}

/// The next choice after `cur` when a controller row steps through them: Automatic, then each
/// connected screen in number order, then Automatic again. A chosen screen that isn't connected
/// steps on to the first one.
pub fn next_choice(cur: &Option<ScreenRef>, list: &[Screen]) -> Option<ScreenRef> {
    let at = cur.as_ref().map(|r| r.resolve(list).and_then(|s| list.iter().position(|x| x.output == s.output)));
    let next = match at {
        None => 0,
        Some(None) => 0,
        Some(Some(i)) => i + 1,
    };
    list.get(next).map(ScreenRef::of)
}

/// What a screen choice reads as: "Automatic", the screen's label, or "<name> (not connected)".
pub fn choice_label(cur: &Option<ScreenRef>, list: &[Screen]) -> String {
    match cur {
        None => "Automatic".to_string(),
        Some(r) => r.resolve(list).map_or_else(|| format!("{} (not connected)", r.short_name()), Screen::label),
    }
}

/// The command runs the user's own gamescope with an output of their choosing (`-O`,
/// `--prefer-output`, `--display-index`): their choice wins, Lodestar doesn't move its window.
pub fn user_picks_output(program: &str, args: &[String]) -> bool {
    let words: Vec<&str> = std::iter::once(program).chain(args.iter().map(String::as_str)).collect();
    let is_gamescope = |w: &&str| std::path::Path::new(w).file_name().is_some_and(|n| n == "gamescope");
    let Some(at) = words.iter().position(is_gamescope) else { return false };
    words[at + 1..].iter().take_while(|w| **w != "--").any(|w| {
        let flag = w.split('=').next().unwrap_or(w);
        matches!(flag, "-O" | "--prefer-output" | "--display-index")
    })
}

/// The screen (connector) the game's windows go to: its Screen option resolved (Lodestar's own
/// screen is `here`). None: Automatic, or the chosen screen isn't connected.
pub fn game_output(choice: &crate::game_options::GameScreen, list: &[Screen], here: Option<&str>) -> Option<String> {
    use crate::game_options::GameScreen;
    match choice {
        GameScreen::Automatic => None,
        GameScreen::Lodestar => here.map(str::to_string),
        GameScreen::Screen(r) => r.resolve(list).map(|s| s.output.clone()),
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
