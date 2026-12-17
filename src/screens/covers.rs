//! Blacking out the other screens: plain black borderless windows of Lodestar's own, fullscreen
//! on every screen but the one in use (ui/screen_windows.rs draws them). They must never trap
//! anyone, so they exist only while all of this holds, and every pass decides afresh:
//!
//! * the route works (KDE Plasma) and Lodestar isn't quitting, with two screens or more;
//! * the session KWin script with the covers' rules is loaded (`kwin::session_script`): it
//!   keeps them out of the taskbar, Alt+Tab and Overview, never lets them keep the focus, hides
//!   them whenever neither the game nor Lodestar is in front, and hides them all when Lodestar
//!   stops answering. Without it (not loaded yet, refused, unloaded), no covers. [`rules_needed`]
//!   says when it is loaded;
//! * controller mode with its switch on, no game running, and Lodestar in front: another
//!   program brought forward (Alt+Tab, the panel) closes them, leaving controller mode too;
//! * or a game Lodestar started running, with the "while playing" switch on. The game ending
//!   closes them;
//! * the screen in use is known (Lodestar's own, or the game's chosen screen); unknown: none.
//!
//! Which screens: every other one, or under "Screens to black out" only the ticked ones
//! (`ScreensConfig::blackout_covers`); the screen in use never.
//!
//! They are windows of Lodestar's process, so they go with it when it quits or crashes.

use super::{Screen, ScreensConfig};

/// What the covers depend on, this pass.
#[derive(Clone, Debug, Default)]
pub struct Situation<'a> {
    /// The settings work here (KDE Plasma).
    pub on: bool,
    pub quitting: bool,
    pub screens: &'a [Screen],
    /// The screen Lodestar's window is on.
    pub here: Option<&'a str>,
    pub controller: bool,
    /// Lodestar (any of its windows, a cover too) has been in front, or left it only a moment ago.
    pub focused: bool,
    /// A game Lodestar started is running.
    pub game: Option<Game<'a>>,
    /// The session script with the covers' rules is loaded.
    pub rules: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Game<'a> {
    /// The screen its windows are sent to (None: it picks its own).
    pub output: Option<&'a str>,
}

/// Whether covers may be wanted now, so the session script with their rules should be loaded
/// (before the covers come, and until they can't come back without a mode change or the game
/// ending): KDE Plasma, two screens or more, and a running game with the "while playing" switch
/// or controller mode with its switch and no game; with screens ticked, one of them connected.
/// Lodestar's focus doesn't count here, so Alt+Tab away and back doesn't load the script again.
pub fn rules_needed(cfg: &ScreensConfig, on: bool, screens: &[Screen], controller: bool, game: bool) -> bool {
    on && screens.len() > 1
        && screens.iter().any(|x| cfg.blackout_covers(x, screens))
        && if game { cfg.blackout_playing } else { controller && cfg.blackout_controller }
}

/// The screens (connectors) to cover: every screen winit can open a window on but the one in
/// use, and only the ticked ones when screens are ticked; empty when any condition above fails.
pub fn wanted(cfg: &ScreensConfig, s: &Situation) -> Vec<String> {
    if !s.on || s.quitting || s.screens.len() < 2 || !s.rules {
        return vec![];
    }
    let keep = match &s.game {
        Some(g) if cfg.blackout_playing => g.output.or(s.here),
        Some(_) => None,
        None if cfg.blackout_controller && s.controller && s.focused => s.here,
        None => None,
    };
    let Some(keep) = keep else { return vec![] };
    if !s.screens.iter().any(|x| x.output == keep) {
        return vec![];
    }
    s.screens
        .iter()
        .filter(|x| x.output != keep && x.index.is_some() && cfg.blackout_covers(x, s.screens))
        .map(|x| x.output.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screens() -> Vec<Screen> {
        ["DP-2", "DP-3", "HDMI-A-1"]
            .iter()
            .enumerate()
            .map(|(i, o)| Screen { output: o.to_string(), number: i as u32 + 1, index: Some(i), ..Default::default() })
            .collect()
    }

    fn both() -> ScreensConfig {
        ScreensConfig { blackout_controller: true, blackout_playing: true, ..Default::default() }
    }

    /// Controller mode in front on DP-2, no game.
    fn in_front(list: &[Screen]) -> Situation<'_> {
        Situation {
            on: true,
            screens: list,
            here: Some("DP-2"),
            controller: true,
            focused: true,
            rules: true,
            ..Default::default()
        }
    }

    #[test]
    fn controller_mode_covers_the_other_screens() {
        let list = screens();
        assert_eq!(wanted(&both(), &in_front(&list)), ["DP-3", "HDMI-A-1"]);
        // A screen winit can't open a window on is left alone.
        let mut part = screens();
        part[2].index = None;
        assert_eq!(wanted(&both(), &in_front(&part)), ["DP-3"]);
    }

    #[test]
    fn off_by_default_and_off_the_switch() {
        let list = screens();
        assert!(wanted(&ScreensConfig::default(), &in_front(&list)).is_empty());
        let playing_only = ScreensConfig { blackout_playing: true, ..Default::default() };
        assert!(wanted(&playing_only, &in_front(&list)).is_empty());
    }

    #[test]
    fn every_way_out_removes_them() {
        let list = screens();
        let cfg = both();
        let gone = |s: Situation| assert!(wanted(&cfg, &s).is_empty(), "{s:?}");
        gone(Situation { controller: false, ..in_front(&list) }); // leaving controller mode
        gone(Situation { focused: false, ..in_front(&list) }); // Alt+Tab, another program
        gone(Situation { quitting: true, ..in_front(&list) }); // quitting
        gone(Situation { on: false, ..in_front(&list) }); // not KDE Plasma
        gone(Situation { here: None, ..in_front(&list) }); // the screen in use is unknown
        gone(Situation { here: Some("DP-9"), ..in_front(&list) }); // or not in the list
        gone(Situation { screens: &list[..1], ..in_front(&list) }); // one screen
        // Without the session script's rules (not loaded yet, refused, unloaded): in controller
        // mode and while playing alike.
        gone(Situation { rules: false, ..in_front(&list) });
        gone(Situation { rules: false, game: Some(Game { output: Some("DP-3") }), ..in_front(&list) });
        let quit_playing = Situation { quitting: true, game: Some(Game { output: None }), ..in_front(&list) };
        gone(quit_playing);
    }

    #[test]
    fn while_playing_the_games_screen_stays_uncovered() {
        let list = screens();
        let playing = |output, focused| Situation { focused, game: Some(Game { output }), ..in_front(&list) };
        // Lodestar needn't be in front: the script hides them when neither it nor the game is.
        assert_eq!(wanted(&both(), &playing(Some("HDMI-A-1"), false)), ["DP-2", "DP-3"]);
        assert_eq!(wanted(&both(), &playing(None, false)), ["DP-3", "HDMI-A-1"], "Lodestar's screen");
        // Only the controller switch: a game running closes them.
        let controller_only = ScreensConfig { blackout_controller: true, ..Default::default() };
        assert!(wanted(&controller_only, &playing(None, true)).is_empty());
        // In desktop mode too, with the switch on.
        let desktop = Situation { controller: false, ..playing(None, false) };
        assert_eq!(wanted(&both(), &desktop), ["DP-3", "HDMI-A-1"]);
        // The game ends: back to controller mode's rule.
        assert_eq!(wanted(&both(), &Situation { game: None, ..playing(None, true) }), ["DP-3", "HDMI-A-1"]);
        let away = Situation { controller: false, game: None, ..playing(None, true) };
        assert!(wanted(&both(), &away).is_empty(), "desktop mode after the game: none");
    }

    #[test]
    fn the_rules_are_loaded_whenever_covers_may_come() {
        let cfg = both();
        let three = screens();
        let three = three.as_slice();
        let one = &three[..1];
        // Controller mode, no game: loaded whether Lodestar is in front or not.
        assert!(rules_needed(&cfg, true, three, true, false));
        // Desktop mode without a game: no covers, no script.
        assert!(!rules_needed(&cfg, true, three, false, false));
        // A game running, in either mode.
        assert!(rules_needed(&cfg, true, three, false, true));
        assert!(rules_needed(&cfg, true, three, true, true));
        // One screen, not KDE Plasma, or the switches off.
        assert!(!rules_needed(&cfg, true, one, true, false));
        assert!(!rules_needed(&cfg, false, three, true, true));
        assert!(!rules_needed(&ScreensConfig::default(), true, three, true, true));
        let controller_only = ScreensConfig { blackout_controller: true, ..Default::default() };
        assert!(!rules_needed(&controller_only, true, three, true, true), "a game running closes them");
        let playing_only = ScreensConfig { blackout_playing: true, ..Default::default() };
        assert!(!rules_needed(&playing_only, true, three, true, false));
    }

    /// Under "Screens to black out", only the screens `ticked`.
    fn chosen(ticked: &[&str]) -> ScreensConfig {
        let list = screens();
        let mut cfg = both();
        cfg.blackout_chosen = true;
        cfg.blackout_screens =
            list.iter().filter(|s| ticked.contains(&s.output.as_str())).map(super::super::ScreenRef::of).collect();
        cfg
    }

    #[test]
    fn an_old_config_covers_all_the_other_screens() {
        // A config.toml from before "Screens to black out": the switches alone.
        let text = "[screens]\nblackout_controller = true\nblackout_playing = true\n";
        let cfg: ScreensConfig = toml::from_str::<toml::Table>(text).unwrap()["screens"].clone().try_into().unwrap();
        assert!(!cfg.blackout_chosen && cfg.blackout_screens.is_empty());
        let list = screens();
        assert_eq!(wanted(&cfg, &in_front(&list)), ["DP-3", "HDMI-A-1"]);
    }

    #[test]
    fn only_the_ticked_screens_are_covered() {
        let list = screens();
        assert_eq!(wanted(&chosen(&["DP-3"]), &in_front(&list)), ["DP-3"]);
        let playing = Situation { game: Some(Game { output: Some("DP-3") }), ..in_front(&list) };
        assert_eq!(wanted(&chosen(&["DP-2", "HDMI-A-1"]), &playing), ["DP-2", "HDMI-A-1"]);
        // Nothing ticked: nothing covered, and no session script for covers.
        assert!(wanted(&chosen(&[]), &in_front(&list)).is_empty());
        assert!(!rules_needed(&chosen(&[]), true, &list, true, false));
        assert!(rules_needed(&chosen(&["DP-3"]), true, &list, true, false));
        // Back to "All other screens": the ticks are kept but every other screen is covered.
        let all = ScreensConfig { blackout_chosen: false, ..chosen(&["DP-3"]) };
        assert_eq!(wanted(&all, &in_front(&list)), ["DP-3", "HDMI-A-1"]);
    }

    #[test]
    fn the_screen_in_use_is_never_covered_even_when_ticked() {
        let list = screens();
        let every = chosen(&["DP-2", "DP-3", "HDMI-A-1"]);
        // Controller mode on DP-2.
        assert_eq!(wanted(&every, &in_front(&list)), ["DP-3", "HDMI-A-1"]);
        // The game's screen.
        let playing = Situation { game: Some(Game { output: Some("HDMI-A-1") }), ..in_front(&list) };
        assert_eq!(wanted(&every, &playing), ["DP-2", "DP-3"]);
        // Only Lodestar's own screen ticked: nothing to cover (the script's rules stay loaded:
        // Lodestar may move to another screen).
        assert!(wanted(&chosen(&["DP-2"]), &in_front(&list)).is_empty());
    }

    #[test]
    fn a_ticked_screen_that_isnt_connected_is_skipped() {
        let list = screens();
        let cfg = chosen(&["DP-3", "HDMI-A-1"]);
        // HDMI-A-1 unplugged.
        let left = &list[..2];
        assert_eq!(wanted(&cfg, &in_front(left)), ["DP-3"]);
        // DP-3 unplugged too: one screen left, nothing.
        assert!(wanted(&cfg, &in_front(&list[..1])).is_empty());
        // Only a ticked screen that isn't connected: no rules for covers either.
        let away = chosen(&["HDMI-A-1"]);
        assert!(!rules_needed(&away, true, left, true, false));
        assert!(rules_needed(&away, true, &list, true, false));
        // Plugged back in: covered again.
        assert_eq!(wanted(&cfg, &in_front(&list)), ["DP-3", "HDMI-A-1"]);
    }

    #[test]
    fn a_new_screen_stays_uncovered_unless_all_are_chosen() {
        let mut list = screens();
        list.push(Screen {
            output: "DP-4".into(),
            id: Some("NEW 1".into()),
            number: 4,
            index: Some(3),
            ..Default::default()
        });
        // Ticked before DP-4 was connected.
        let cfg = chosen(&["DP-3"]);
        assert_eq!(wanted(&cfg, &in_front(&list)), ["DP-3"]);
        // Under "All other screens", it is covered with the rest.
        assert_eq!(wanted(&both(), &in_front(&list)), ["DP-3", "HDMI-A-1", "DP-4"]);
    }
}
