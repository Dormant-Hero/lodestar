//! The KWin scripts that put windows on a screen (KDE Plasma 6, Wayland and X11 alike), loaded
//! over D-Bus the way launcher hygiene's are (`winhide_wayland::run_kwin_script`).
//!
//! Names used (KWin 6 scripting API): `workspace.windowList()`, `workspace.screens` (outputs,
//! `name` = connector), `workspace.sendClientToScreen(window, output)`, the `windowAdded`
//! signal; a window's `pid`, `normalWindow`, `caption` and `output`. Values from the config are
//! written into the scripts as JSON strings, so a name can't break out of its quotes.
//!
//! Screenshot runs and tests never run a script (`set_off`, `cfg(test)`): the session bus there
//! may be the real desktop's.

use std::sync::atomic::{AtomicBool, Ordering};

/// No KWin script runs in this process (screenshot runs).
static OFF: AtomicBool = AtomicBool::new(false);

pub fn set_off() {
    OFF.store(true, Ordering::SeqCst);
}

/// Scripts may run here.
pub fn allowed() -> bool {
    !cfg!(test) && !OFF.load(Ordering::SeqCst)
}

/// Run `script` once (it is unloaded a few seconds later), on a thread of its own.
pub fn run_soon(tag: &'static str, script: String) {
    if !allowed() {
        return;
    }
    let spawned = std::thread::Builder::new().name("kwin-screens".into()).spawn(move || {
        if !crate::launch::winhide_wayland::run_kwin_script(tag, &script) {
            log::warn!("KWin refused the {tag} script");
        }
    });
    if spawned.is_err() {
        log::warn!("couldn't start a thread for the {tag} script");
    }
}

/// After a crash: unload the scripts a Lodestar that is gone left loaded (on a thread).
pub fn clean_up_soon() {
    if !allowed() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("kwin-clean-up".into())
        .spawn(crate::launch::winhide_wayland::unload_stale_kwin_scripts);
}

/// `s` as a JavaScript string literal.
pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// The title of Lodestar's main window (main.rs), which tells it from its other windows.
pub const MAIN_TITLE: &str = "Lodestar";

/// Send Lodestar's main window (`pid`, titled [`MAIN_TITLE`]) to the screen `output`: at once
/// when it is there, else as soon as KWin adds it. A window already on that screen stays put.
pub fn place_script(pid: u32, output: &str) -> String {
    format!(
        "const me = {pid};\n\
         const target = {target};\n\
         function screen() {{\n\
         \x20   for (const o of workspace.screens) {{\n\
         \x20       if (o.name === target) {{\n\
         \x20           return o;\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   return null;\n\
         }}\n\
         function place(w) {{\n\
         \x20   if (w.pid !== me || !w.normalWindow || w.caption !== {title}) {{\n\
         \x20       return false;\n\
         \x20   }}\n\
         \x20   const o = screen();\n\
         \x20   if (o !== null && (w.output === null || w.output.name !== target)) {{\n\
         \x20       workspace.sendClientToScreen(w, o);\n\
         \x20   }}\n\
         \x20   return true;\n\
         }}\n\
         function onAdded(w) {{\n\
         \x20   if (place(w)) {{\n\
         \x20       workspace.windowAdded.disconnect(onAdded);\n\
         \x20   }}\n\
         }}\n\
         let there = false;\n\
         for (const w of workspace.windowList()) {{\n\
         \x20   there = place(w) || there;\n\
         }}\n\
         if (!there) {{\n\
         \x20   workspace.windowAdded.connect(onAdded);\n\
         }}\n",
        target = js_str(output),
        title = js_str(MAIN_TITLE),
    )
}

/// What the long-lived session script is told (loaded while a game Lodestar started runs with a
/// screen to open on; loaded again when the game's processes change).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// Lodestar's pid.
    pub me: u32,
    /// The game's processes (real and pid-namespace pids: XWayland windows of containerised games
    /// carry those).
    pub pids: Vec<u32>,
    /// Steam's window class for the game (`steam_app_<id>`), when it is a Steam game.
    pub class: Option<String>,
    /// The screen (connector) its new windows are sent to.
    pub output: Option<String>,
    /// Lodestar's covers are up while playing (covers.rs): hide them whenever neither the game
    /// nor Lodestar is in front.
    pub covers: bool,
}

/// The title of Lodestar's covers (ui/screen_windows.rs); the session script knows them by it.
pub const COVER_TITLE: &str = "Lodestar screen cover";

/// A cover's title: [`COVER_TITLE`], its screen, and (`beat`) the number of Lodestar's last sign
/// of life. Lodestar renames its covers every [`crate::screens_app::BEAT_EVERY`] while it runs;
/// the session script hides them all when none was renamed for [`STALE_AFTER_MS`].
pub fn cover_title(output: &str, beat: Option<u64>) -> String {
    match beat {
        Some(n) => format!("{COVER_TITLE} {output} · {n}"),
        None => format!("{COVER_TITLE} {output}"),
    }
}

/// How long the covers may go without a new title before the session script takes Lodestar for
/// stuck and hides them (until a title changes again).
pub const STALE_AFTER_MS: u64 = 5000;

/// How long after a game window is placed a move of its own to another screen is undone, and how
/// often at most (`session_script`).
pub const SETTLE_MS: u64 = 10_000;
pub const SETTLE_TRIES: u32 = 2;

/// The session script: every window KWin adds from now on that belongs to the game (its pid is
/// one of the game's, or its class is the game's Steam class) is sent to the session's screen.
/// Windows already there are left where they are, except those of `new_pids` (processes the last
/// script didn't know yet), so a window the player moved isn't moved back when the script is
/// loaded again.
///
/// The screen is the session's, fixed when the game was started: never the screen in front or
/// under the mouse when the window opens. Sending a window there doesn't activate it (KWin's
/// `Window::sendToOutput` only moves it; an active window takes the active screen with it).
/// A fullscreen window is fullscreen on its new screen, and one that goes fullscreen later stays
/// there (KWin fullscreens a window on its own screen unless the game names another).
///
/// A game that puts itself on another screen right after (an SDL display index, a remembered
/// position) is sent back, at most [`SETTLE_TRIES`] times within [`SETTLE_MS`] of being placed:
/// enough for a game that moves once as it starts, never a tug of war, and a window the player
/// moves later stays where they put it.
pub fn session_script(s: &Session, new_pids: &[u32]) -> String {
    let list = |p: &[u32]| p.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    format!(
        "const me = {me};\n\
         const gamePids = [{pids}];\n\
         const newPids = [{new}];\n\
         const gameClass = {class};\n\
         const target = {target};\n\
         function isGame(w) {{\n\
         \x20   return w.pid !== me && (gamePids.includes(w.pid) || (gameClass !== \"\" && w.resourceClass === gameClass));\n\
         }}\n\
         function screenNamed(name) {{\n\
         \x20   for (const o of workspace.screens) {{\n\
         \x20       if (o.name === name) {{\n\
         \x20           return o;\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   return null;\n\
         }}\n\
         function send(w) {{\n\
         \x20   const o = screenNamed(target);\n\
         \x20   if (o !== null && (w.output === null || w.output.name !== target)) {{\n\
         \x20       workspace.sendClientToScreen(w, o);\n\
         \x20   }}\n\
         }}\n\
         const settleMs = {settle_ms};\n\
         const settling = new Map();\n\
         function settle(w) {{\n\
         \x20   const s = settling.get(w);\n\
         \x20   if (s === undefined) {{\n\
         \x20       return;\n\
         \x20   }}\n\
         \x20   if (Date.now() - s.at > settleMs || s.tries >= {settle_tries}) {{\n\
         \x20       settling.delete(w);\n\
         \x20       return;\n\
         \x20   }}\n\
         \x20   if (w.output !== null && w.output.name !== target) {{\n\
         \x20       s.tries += 1;\n\
         \x20       send(w);\n\
         \x20   }}\n\
         }}\n\
         function place(w) {{\n\
         \x20   if (target === \"\" || !w.normalWindow || !isGame(w)) {{\n\
         \x20       return;\n\
         \x20   }}\n\
         \x20   send(w);\n\
         \x20   if (!settling.has(w)) {{\n\
         \x20       settling.set(w, {{ at: Date.now(), tries: 0 }});\n\
         \x20       w.outputChanged.connect(function () {{\n\
         \x20           settle(w);\n\
         \x20       }});\n\
         \x20   }}\n\
         }}\n\
         workspace.windowAdded.connect(place);\n\
         workspace.windowRemoved.connect(function (w) {{\n\
         \x20   settling.delete(w);\n\
         }});\n\
         for (const w of workspace.windowList()) {{\n\
         \x20   if (newPids.includes(w.pid)) {{\n\
         \x20       place(w);\n\
         \x20   }}\n\
         }}\n\
         {covers}",
        me = s.me,
        pids = list(&s.pids),
        new = list(new_pids),
        class = js_str(s.class.as_deref().unwrap_or("")),
        target = js_str(s.output.as_deref().unwrap_or("")),
        settle_ms = SETTLE_MS,
        settle_tries = SETTLE_TRIES,
        covers = if s.covers { cover_rules() } else { String::new() },
    )
}

/// The covers' rules: out of the task switcher, taskbar and pager; hidden (minimised) whenever
/// the window in front is neither Lodestar's nor the game's, or is on the cover's screen, and
/// whenever one of the game's windows is on the cover's screen, in front or not: the game picks
/// its own screen on Automatic, or another than the one it was sent to, and it may open
/// without being activated. A game window moving or being minimised looks again.
///
/// They never keep the focus. KWin activates every window as it maps (at the default
/// focus-stealing prevention) and on a click, and the toolkit can't open a window without
/// activation on Wayland nor hand the focus back there (winit's `focus_window` does nothing on
/// Wayland). So the script does it: when a cover becomes the active window it activates the
/// window that was in front before (`last`), else a game window, else one of Lodestar's own,
/// none of them minimised or closing (activating a minimised window would un-minimise it, and
/// KWin ignores a closing one), trying the next when one doesn't take the focus. With none, the
/// cover is left as it is.
///
/// And they go as soon as the game has no window on screen any more: once one of its windows was
/// shown, none shown (closed or minimised) hides them all, at once rather than when Lodestar counts
/// the game as over (Steam's games: up to half a minute later). A window of the game shown again
/// brings them back. KWin closes a window in this order: it is marked deleted, the next window in
/// the focus chain (often a cover) is activated while the closing one is still listed, then it
/// is removed; `shown` leaves out a deleted window.
///
/// And they never outlast a stuck Lodestar: only Lodestar's UI thread takes them away, so the
/// script watches their titles ([`cover_title`]) and hides them all once none changed for
/// [`STALE_AFTER_MS`] (a `QTimer` checks every second); a new title brings them back.
///
/// A cover KWin moves to another screen (its own was unplugged) is looked at again at once: on
/// the game's screen or the one in front it is hidden until Lodestar closes it.
fn cover_rules() -> String {
    format!(
        "const coverTitle = {title};\n\
         const staleAfter = {stale};\n\
         let lastBeat = Date.now();\n\
         let stale = false;\n\
         function isCover(w) {{\n\
         \x20   return w.pid === me && w.caption.startsWith(coverTitle);\n\
         }}\n\
         function sameScreen(a, b) {{\n\
         \x20   return a.output !== null && b.output !== null && a.output.name === b.output.name;\n\
         }}\n\
         function shown(w) {{\n\
         \x20   return !w.deleted && w.normalWindow && !w.minimized;\n\
         }}\n\
         function gameShown() {{\n\
         \x20   return workspace.windowList().some(function (g) {{\n\
         \x20       return isGame(g) && shown(g);\n\
         \x20   }});\n\
         }}\n\
         let gameSeen = gameShown();\n\
         function gameOn(c) {{\n\
         \x20   for (const g of workspace.windowList()) {{\n\
         \x20       if (isGame(g) && shown(g) && sameScreen(g, c)) {{\n\
         \x20           return true;\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   return false;\n\
         }}\n\
         function coverRules() {{\n\
         \x20   const a = workspace.activeWindow;\n\
         \x20   const playing = gameShown();\n\
         \x20   gameSeen = gameSeen || playing;\n\
         \x20   const keep = !stale && !(gameSeen && !playing) && a !== null && (a.pid === me || isGame(a));\n\
         \x20   for (const w of workspace.windowList()) {{\n\
         \x20       if (!isCover(w)) {{\n\
         \x20           continue;\n\
         \x20       }}\n\
         \x20       w.skipTaskbar = true;\n\
         \x20       w.skipSwitcher = true;\n\
         \x20       w.skipPager = true;\n\
         \x20       const hide = !keep || (a !== w && sameScreen(a, w)) || gameOn(w);\n\
         \x20       if (w.minimized !== hide) {{\n\
         \x20           w.minimized = hide;\n\
         \x20       }}\n\
         \x20   }}\n\
         }}\n\
         let last = workspace.activeWindow !== null && !isCover(workspace.activeWindow) ? workspace.activeWindow : null;\n\
         function candidates() {{\n\
         \x20   const list = workspace.windowList();\n\
         \x20   const out = [];\n\
         \x20   if (last !== null && list.includes(last) && shown(last)) {{\n\
         \x20       out.push(last);\n\
         \x20   }}\n\
         \x20   for (const w of list) {{\n\
         \x20       if (isGame(w) && shown(w) && !out.includes(w)) {{\n\
         \x20           out.push(w);\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   for (const w of list) {{\n\
         \x20       if (w.pid === me && !isCover(w) && shown(w) && !out.includes(w)) {{\n\
         \x20           out.push(w);\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   return out;\n\
         }}\n\
         let bouncing = false;\n\
         function onActivated() {{\n\
         \x20   const a = workspace.activeWindow;\n\
         \x20   if (a !== null && isCover(a)) {{\n\
         \x20       if (!bouncing) {{\n\
         \x20           bouncing = true;\n\
         \x20           for (const b of candidates()) {{\n\
         \x20               workspace.activeWindow = b;\n\
         \x20               if (workspace.activeWindow === b) {{\n\
         \x20                   break;\n\
         \x20               }}\n\
         \x20           }}\n\
         \x20           bouncing = false;\n\
         \x20           if (workspace.activeWindow !== a) {{\n\
         \x20               return;\n\
         \x20           }}\n\
         \x20       }}\n\
         \x20   }} else if (a !== null) {{\n\
         \x20       last = a;\n\
         \x20   }}\n\
         \x20   coverRules();\n\
         }}\n\
         function onRemoved(w) {{\n\
         \x20   if (w === last) {{\n\
         \x20       last = null;\n\
         \x20   }}\n\
         \x20   coverRules();\n\
         }}\n\
         function beat() {{\n\
         \x20   lastBeat = Date.now();\n\
         \x20   if (stale) {{\n\
         \x20       stale = false;\n\
         \x20       coverRules();\n\
         \x20   }}\n\
         }}\n\
         function watch(w) {{\n\
         \x20   if (isCover(w)) {{\n\
         \x20       w.captionChanged.connect(beat);\n\
         \x20       w.outputChanged.connect(coverRules);\n\
         \x20       beat();\n\
         \x20   }} else if (isGame(w)) {{\n\
         \x20       w.outputChanged.connect(coverRules);\n\
         \x20       w.minimizedChanged.connect(coverRules);\n\
         \x20   }}\n\
         }}\n\
         for (const w of workspace.windowList()) {{\n\
         \x20   watch(w);\n\
         }}\n\
         workspace.windowActivated.connect(onActivated);\n\
         workspace.windowAdded.connect(watch);\n\
         workspace.windowAdded.connect(coverRules);\n\
         workspace.windowRemoved.connect(onRemoved);\n\
         const heartbeat = new QTimer();\n\
         heartbeat.interval = 1000;\n\
         heartbeat.timeout.connect(function () {{\n\
         \x20   if (!stale && Date.now() - lastBeat > staleAfter && workspace.windowList().some(isCover)) {{\n\
         \x20       stale = true;\n\
         \x20       coverRules();\n\
         \x20   }}\n\
         }});\n\
         heartbeat.start();\n\
         coverRules();\n",
        title = js_str(COVER_TITLE),
        stale = STALE_AFTER_MS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_script_names_the_window_and_screen() {
        let s = place_script(4321, "HDMI-A-1");
        assert!(s.contains("const me = 4321;"), "{s}");
        assert!(s.contains("const target = \"HDMI-A-1\";"), "{s}");
        assert!(s.contains("w.pid !== me || !w.normalWindow || w.caption !== \"Lodestar\""), "{s}");
        assert!(s.contains("workspace.sendClientToScreen(w, o)"), "{s}");
        assert!(s.contains("workspace.windowAdded.connect(onAdded)"), "{s}");
        assert_eq!(s.matches('{').count(), s.matches('}').count(), "{s}");
    }

    #[test]
    fn names_cant_break_out_of_their_quotes() {
        let s = place_script(1, "DP-1\"; workspace.activeWindow.closeWindow(); \"");
        assert!(s.contains(r#"const target = "DP-1\"; workspace.activeWindow.closeWindow(); \"";"#), "{s}");
        assert_eq!(js_str("a\nb\\"), r#""a\nb\\""#);
    }

    #[test]
    fn session_script_moves_the_games_new_windows() {
        let s = Session {
            me: 10,
            pids: vec![200, 201],
            class: Some("steam_app_570".into()),
            output: Some("HDMI-A-1".into()),
            covers: false,
        };
        let t = session_script(&s, &[201]);
        assert!(t.contains("const me = 10;"), "{t}");
        assert!(t.contains("const gamePids = [200, 201];"), "{t}");
        assert!(t.contains("const newPids = [201];"), "{t}");
        assert!(t.contains("const gameClass = \"steam_app_570\";"), "{t}");
        assert!(t.contains("const target = \"HDMI-A-1\";"), "{t}");
        assert!(t.contains("workspace.windowAdded.connect(place);"), "{t}");
        // A game moving itself off the screen as it starts is sent back, a few times at most.
        assert!(t.contains("const settleMs = 10000;"), "{t}");
        assert!(t.contains("if (Date.now() - s.at > settleMs || s.tries >= 2)"), "{t}");
        assert!(t.contains("settling.set(w, { at: Date.now(), tries: 0 });"), "{t}");
        assert!(t.contains("if (newPids.includes(w.pid))"), "only new processes' windows already there");
        assert!(t.contains("w.pid !== me &&"), "never Lodestar's own windows");
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
        let none = session_script(&Session { me: 10, ..Default::default() }, &[]);
        assert!(none.contains("const gameClass = \"\";") && none.contains("const target = \"\";"), "{none}");
        assert!(none.contains("const gamePids = [];") && none.contains("const newPids = [];"), "{none}");
        assert!(!t.contains("coverRules") && !none.contains("coverRules"), "no covers, no rules");
    }

    #[test]
    fn with_covers_the_script_hides_them_when_others_are_in_front() {
        let s = Session { me: 10, pids: vec![200], covers: true, ..Default::default() };
        let t = session_script(&s, &[]);
        assert!(t.contains("const coverTitle = \"Lodestar screen cover\";"), "{t}");
        assert!(
            t.contains("const keep = !stale && !(gameSeen && !playing) && a !== null && (a.pid === me || isGame(a));"),
            "{t}"
        );
        assert!(t.contains("const hide = !keep || (a !== w && sameScreen(a, w)) || gameOn(w);"), "{t}");
        assert!(t.contains("workspace.windowActivated.connect(onActivated);"), "{t}");
        assert!(t.contains("workspace.windowAdded.connect(coverRules);"), "{t}");
        assert!(t.contains("workspace.windowRemoved.connect(onRemoved);"), "{t}");
        assert!(t.contains("w.skipSwitcher = true;"), "never in Alt+Tab");
        assert!(t.trim_end().ends_with("coverRules();"), "applied at once too");
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
    }

    #[test]
    fn a_screen_with_a_game_window_is_never_covered() {
        let t = session_script(&Session { me: 10, pids: vec![200], covers: true, ..Default::default() }, &[]);
        // Any shown window of the game on the cover's screen, in front or not.
        assert!(t.contains("if (isGame(g) && shown(g) && sameScreen(g, c))"), "{t}");
        assert!(t.contains("|| gameOn(w);"), "{t}");
        // Looked at again when a game window moves to another screen or is minimised.
        assert!(t.contains("w.outputChanged.connect(coverRules);"), "{t}");
        assert!(t.contains("w.minimizedChanged.connect(coverRules);"), "{t}");
        // A cover KWin moved off an unplugged screen too.
        assert!(t.contains("w.captionChanged.connect(beat);\n        w.outputChanged.connect(coverRules);"), "{t}");
        assert!(t.contains("workspace.windowAdded.connect(watch);"), "{t}");
    }

    #[test]
    fn the_covers_go_as_soon_as_the_game_has_no_window_on_screen() {
        let t = session_script(&Session { me: 10, pids: vec![200], covers: true, ..Default::default() }, &[]);
        assert!(t.contains("let gameSeen = gameShown();"), "{t}");
        assert!(t.contains("gameSeen = gameSeen || playing;"), "{t}");
        assert!(t.contains("!(gameSeen && !playing)"), "{t}");
        // Looked at again when a game window closes (and the focus moves on as it does).
        assert!(t.contains("workspace.windowRemoved.connect(onRemoved);"), "{t}");
        assert!(t.contains("workspace.windowActivated.connect(onActivated);"), "{t}");
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
    }

    #[test]
    fn covers_a_stuck_lodestar_stops_renaming_are_hidden() {
        assert_eq!(cover_title("DP-3", None), "Lodestar screen cover DP-3");
        assert_eq!(cover_title("DP-3", Some(12)), "Lodestar screen cover DP-3 · 12");
        assert!(cover_title("DP-3", Some(12)).starts_with(COVER_TITLE), "still known as a cover");
        let t = session_script(&Session { me: 10, covers: true, ..Default::default() }, &[]);
        assert!(t.contains("const staleAfter = 5000;"), "{t}");
        assert!(t.contains("w.captionChanged.connect(beat);"), "{t}");
        assert!(t.contains("const heartbeat = new QTimer();"), "{t}");
        assert!(
            t.contains("if (!stale && Date.now() - lastBeat > staleAfter && workspace.windowList().some(isCover))")
        );
        assert!(t.contains("heartbeat.start();"), "{t}");
        // Lodestar renames them several times within the time allowed.
        assert!(crate::screens_app::BEAT_EVERY.as_millis() * 3 < u128::from(STALE_AFTER_MS));
    }

    #[test]
    fn a_cover_made_active_hands_the_focus_back() {
        let t = session_script(&Session { me: 10, covers: true, ..Default::default() }, &[]);
        // Activated as it maps or by a click: the window in front before gets it back at once.
        assert!(t.contains("if (a !== null && isCover(a)) {"), "{t}");
        assert!(t.contains("workspace.activeWindow = b;"), "{t}");
        // Never a minimised or closing window (activating it would un-minimise it; KWin ignores
        // a closing one), never a loop; the next one when a window doesn't take the focus.
        assert!(t.contains("if (last !== null && list.includes(last) && shown(last))"), "{t}");
        assert!(t.contains("return !w.deleted && w.normalWindow && !w.minimized;"), "{t}");
        assert!(t.contains("if (!bouncing) {"), "{t}");
        assert!(t.contains("for (const b of candidates()) {"), "{t}");
        assert!(t.contains("if (workspace.activeWindow === b) {\n                    break;"), "{t}");
        // Lodestar's covers only.
        assert!(t.contains("return w.pid === me && w.caption.startsWith(coverTitle);"), "{t}");
    }

    #[test]
    fn tests_never_run_a_script() {
        assert!(!allowed());
    }
}
