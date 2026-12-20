//! The KWin scripts that put windows on a screen (KDE Plasma 6, Wayland and X11 alike), loaded
//! over D-Bus the way launcher hygiene's are (`winhide_wayland::run_kwin_script`).
//!
//! Names used (KWin 6 scripting API): `workspace.windowList()`, `workspace.screens` (outputs,
//! `name` = connector), `workspace.sendClientToScreen(window, output)`, the `windowAdded`
//! signal; a window's `pid`, `normalWindow`, `caption` and `output`. Values from the config are
//! written into the scripts as JSON strings, so a name can't break out of its quotes.
//!
//! The long-lived session script's code is in `kwin/session.js` and `kwin/covers.js`; Rust
//! writes the values it needs before it.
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

/// What the long-lived session script is told: loaded while a game Lodestar started runs with a
/// screen to open on or covers to look after, and in controller mode for its covers; loaded again
/// only when one of these changes, never for the game's new processes (it asks about those,
/// `feed.rs`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// Lodestar's pid.
    pub me: u32,
    /// The game (None: controller mode's covers only).
    pub game: Option<crate::model::GameId>,
    /// Steam's window class for the game (`steam_app_<id>`), when it is a Steam game.
    pub class: Option<String>,
    /// The screen (connector) its new windows are sent to.
    pub output: Option<String>,
    /// Lodestar's covers are up while playing (covers.rs): hide them whenever neither the game
    /// nor Lodestar is in front.
    pub covers: bool,
}

/// What a load of the session script starts from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    /// The game's first load: its windows already there are placed too (later loads leave every
    /// window where it is, so a window the player moved isn't moved back).
    pub place_existing: bool,
    /// The game's processes Lodestar found so far (`feed::Shared::known`).
    pub known: Vec<u32>,
    /// The game's windows being held to their screen: KWin's id, ms left, tries used
    /// (`feed::Shared::settling`).
    pub settled: Vec<(String, u64, u32)>,
    /// The Steam client's windows opened while a Steam game was starting, for the covers
    /// (`feed::Shared::steam_windows`): KWin's ids.
    pub steam_windows: Vec<String>,
}

/// How long the session script waits for Lodestar's answer about a process before it counts as
/// not the game's.
pub const ASK_FOR_MS: u64 = 2000;

/// The title of Lodestar's covers (ui/screen_windows.rs); the session script knows them by it.
pub const COVER_TITLE: &str = "Lodestar screen cover";

/// A cover's title: [`COVER_TITLE`], its screen, and (`beat`) the number of Lodestar's last sign
/// of life. Lodestar renames its covers every [`crate::screens_app::BEAT_EVERY`] while it runs;
/// the session script hides them all when none was renamed for [`STALE_AFTER_MS`]. While a
/// Steam game Lodestar started is still starting and Steam asks the player something, or the
/// player asked to see Steam (`steam`), it ends in [`STEAM_MARK`]: then a window Steam opens
/// uncovers its screen (`cover_rules`).
pub fn cover_title(output: &str, beat: Option<u64>, steam: bool) -> String {
    let mark = if steam { STEAM_MARK } else { "" };
    match beat {
        Some(n) => format!("{COVER_TITLE} {output} · {n}{mark}"),
        None => format!("{COVER_TITLE} {output}{mark}"),
    }
}

/// The end of the covers' titles while Steam, getting a game Lodestar started ready, needs the
/// player in its window, or the player asked to see it ([`cover_title`]).
///
/// Plain ASCII, and looked for anywhere in a cover's caption: KWin may add to a caption (" <2>",
/// "(Not Responding)").
pub const STEAM_MARK: &str = " - Steam is starting the game -";

/// How long the covers may go without a new title before the session script takes Lodestar for
/// stuck and hides them (until a title changes again). Counted in the script's timer ticks, so
/// time the computer slept doesn't count.
pub const STALE_AFTER_MS: u64 = 5000;

/// How long after a game window is placed a move of its own to another screen is undone, and how
/// often at most (`session_script`).
pub const SETTLE_MS: u64 = 10_000;
pub const SETTLE_TRIES: u32 = 2;

/// The session script: every window KWin adds from now on that belongs to the game is sent to
/// the session's screen. A window is the game's when its class is the game's Steam class, or
/// when Lodestar says its process is the game's: the script asks (`IsGame` over D-Bus,
/// `feed.rs`) the first time it sees a window of a process it doesn't know, and places the
/// window on the answer, a few milliseconds later. So the script stays loaded for the whole
/// game however many processes it starts. Without an answer within [`ASK_FOR_MS`] (Lodestar
/// gone) the process isn't the game's. At the game's first load its windows already there are
/// placed too ([`Load::place_existing`]).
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
/// moves later stays where they put it. The script tells Lodestar which windows it holds
/// (`Settling`, by KWin's `internalId`), and a script loaded after it in that time (a setting
/// changed) is told them ([`Load::settled`]) and keeps holding them.
pub fn session_script(s: &Session, load: &Load) -> String {
    let feed = if s.game.is_some() { super::feed::bus_name(s.me) } else { String::new() };
    let known = load.known.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    let settled: serde_json::Map<String, serde_json::Value> =
        load.settled.iter().map(|(id, left, tries)| (id.clone(), serde_json::json!([left, tries]))).collect();
    let mut out = format!(
        "const me = {me};\n\
         const gameClass = {class};\n\
         const target = {target};\n\
         const feed = {feed};\n\
         const feedPath = {path};\n\
         const feedIface = {iface};\n\
         const knownPids = [{known}];\n\
         const placeExisting = {place};\n\
         const settled = {settled};\n\
         const settleMs = {SETTLE_MS};\n\
         const settleTries = {SETTLE_TRIES};\n\
         const askFor = {ASK_FOR_MS};\n",
        me = s.me,
        class = js_str(s.class.as_deref().unwrap_or("")),
        target = js_str(s.output.as_deref().unwrap_or("")),
        feed = js_str(&feed),
        path = js_str(super::feed::PATH),
        iface = js_str(super::feed::IFACE),
        place = load.place_existing && s.game.is_some(),
        settled = serde_json::Value::Object(settled),
    );
    out.push_str(SESSION_JS);
    if s.covers {
        out.push_str(&cover_rules(load));
    }
    out
}

/// The session script's code (the values go before it).
const SESSION_JS: &str = include_str!("kwin/session.js");
/// The covers' rules' code.
const COVERS_JS: &str = include_str!("kwin/covers.js");

/// The covers' rules: out of the task switcher, taskbar and pager; hidden (minimised) whenever
/// the window in front is neither Lodestar's nor the game's, or is on the cover's screen, and
/// whenever one of the game's windows is on the cover's screen, in front or not: the game picks
/// its own screen on Automatic, or another than the one it was sent to, and it may open
/// without being activated. A game window moving or being minimised looks again.
///
/// While shown they stay above the player's other windows (`keepAbove`, set on every cover as soon
/// as the script sees it, and raised among the other windows above ordinary ones when shown
/// again): KWin keeps only the active window's fullscreen in front of the others, so a cover is
/// an ordinary window to it, and a browser or chat raised on its screen showed over the black.
/// Above them is safe because the cover goes whenever another program is in front, and whenever
/// the window in front, Lodestar's or the game's, is on its screen: the window in front moving to
/// another screen looks again, and while Lodestar is asked whether the window in front is the
/// game's, the cover on that window's screen goes at once.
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
/// A cover that isn't on the screen its title names is hidden: KWin moved it off a screen that was
/// unplugged, or it opened on another screen. So is one Lodestar stopped renaming while the others
/// go on (it dropped that cover, and its window closes only with Lodestar's next drawn frame,
/// which may be a long way off while Lodestar is hidden).
///
/// And they never hide Steam's questions while a Steam game starts (Steam's logs say when it asks,
/// `launch::steam::logs`; while it only gets the game ready its windows stay covered and
/// minimised, and Lodestar's Starting screen says how far it is): while their titles carry
/// [`STEAM_MARK`], a window of the Steam client (class `steam`, `steamwebhelper`) that opened
/// since the script was loaded, shown (a normal window or a dialog, not minimised), uncovers its
/// screen. The script tells Lodestar of them (`SteamWindow`), and a script loaded later (the
/// launch tried again, a setting changed) is told them ([`Load::steam_windows`]): the window
/// stays open across a retry. Steam opens its "Processing Vulkan shaders" window, an update or
/// the game's terms wherever it last was, often on another screen, without taking the focus:
/// found on the real machine, where it sat under a cover and the player saw only black screens.
/// Steam's windows that were already there (its library) stay covered, and once the game runs
/// the covers are as before.
fn cover_rules(load: &Load) -> String {
    format!(
        "const coverTitle = {title};\nconst staleAfter = {STALE_AFTER_MS};\nconst steamMark = {mark};\n\
         const steamKnown = {known};\n{COVERS_JS}",
        title = js_str(COVER_TITLE),
        mark = js_str(STEAM_MARK),
        known = serde_json::Value::from(load.steam_windows.clone()),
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

    fn game() -> Session {
        Session {
            me: 10,
            game: Some(7),
            class: Some("steam_app_570".into()),
            output: Some("HDMI-A-1".into()),
            covers: false,
        }
    }

    #[test]
    fn session_script_moves_the_games_new_windows() {
        let load = Load { place_existing: true, known: vec![200, 201], ..Load::default() };
        let t = session_script(&game(), &load);
        assert!(t.contains("const me = 10;"), "{t}");
        assert!(t.contains("const knownPids = [200, 201];"), "{t}");
        assert!(t.contains("const placeExisting = true;"), "{t}");
        assert!(t.contains("const gameClass = \"steam_app_570\";"), "{t}");
        assert!(t.contains("const target = \"HDMI-A-1\";"), "{t}");
        assert!(t.contains("const settled = {};"), "{t}");
        assert!(t.contains("workspace.windowAdded.connect(function (w) {\n    fresh.add(w);\n    place(w);"), "{t}");
        // A game moving itself off the screen as it starts is sent back, a few times at most.
        assert!(t.contains("const settleMs = 10000;"), "{t}");
        assert!(t.contains("const settleTries = 2;"), "{t}");
        assert!(t.contains("if (Date.now() - s.at > settleMs || s.tries >= settleTries)"), "{t}");
        assert!(t.contains("if (w.pid === me) {\n        return false;"), "never Lodestar's own windows");
        // Its splash and its dialogs of their own go too.
        assert!(t.contains("return w.normalWindow || w.splash || ((w.dialog || w.utility) && !w.transient);"));
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
        let none = session_script(&Session { me: 10, ..Default::default() }, &load);
        assert!(none.contains("const gameClass = \"\";") && none.contains("const target = \"\";"), "{none}");
        assert!(none.contains("const feed = \"\";"), "no game: nothing to ask");
        assert!(none.contains("const placeExisting = false;"), "{none}");
        assert!(!t.contains("coverRules") && !none.contains("coverRules"), "no covers, no rules");
    }

    #[test]
    fn the_script_asks_lodestar_about_new_processes_instead_of_being_loaded_again() {
        let t = session_script(&game(), &Load::default());
        assert!(t.contains("const feed = \"io.github.Dormant_Hero.Lodestar.Screens.p10\";"), "{t}");
        assert!(t.contains("const feedPath = \"/io/github/Dormant_Hero/Lodestar/Screens\";"), "{t}");
        assert!(t.contains("const feedIface = \"io.github.Dormant_Hero.Lodestar.Screens\";"), "{t}");
        assert!(t.contains("callDBus(feed, feedPath, feedIface, \"IsGame\", String(pid), function (yes) {"), "{t}");
        assert!(t.contains("const askFor = 2000;"), "{t}");
        assert!(t.contains("if (Date.now() - since > askFor) {"), "{t}");
        // A window whose process is being asked about is placed on the answer.
        assert!(t.contains("if (v === null) {\n        return;"), "{t}");
        assert!(t.contains(
            "for (const w of workspace.windowList()) {\n        if (w.pid === pid) {\n            place(w);"
        ));
    }

    #[test]
    fn a_script_loaded_again_keeps_holding_the_windows_the_last_one_held() {
        let load = Load { settled: vec![("{ab-12}".into(), 9000, 1)], ..Load::default() };
        let t = session_script(&game(), &load);
        assert!(t.contains("const settled = {\"{ab-12}\":[9000,1]};"), "{t}");
        assert!(t.contains("const placeExisting = false;"), "{t}");
        assert!(t.contains("const was = settled[String(w.internalId)];"), "{t}");
        assert!(t.contains("hold(w, Date.now() - (settleMs - was[0]), was[1]);"), "{t}");
        // Lodestar is told what is held.
        assert!(t.contains("callDBus(feed, feedPath, feedIface, \"Settling\", String(w.internalId), String(tries));"));
        // An id can't break out of its quotes.
        let odd = Load { settled: vec![("\"};x();{\"".into(), 1, 0)], ..Load::default() };
        assert!(session_script(&game(), &odd).contains(r#"const settled = {"\"};x();{\"":[1,0]};"#));
    }

    #[test]
    fn with_covers_the_script_hides_them_when_others_are_in_front() {
        let s = Session { me: 10, game: Some(7), covers: true, ..Default::default() };
        let t = session_script(&s, &Load::default());
        assert!(t.contains("const coverTitle = \"Lodestar screen cover\";"), "{t}");
        assert!(t.contains("const keep = !stale && !(gameSeen && !playing) && front === true;"), "{t}");
        // Lodestar being asked about the window in front: only the cover on its screen goes
        // until it answers.
        assert!(t.contains("waiting = front === null && !stale;"), "{t}");
        assert!(t.contains("if (isCover(w) && a !== w && sameScreen(a, w) && !w.minimized) {"), "{t}");
        assert!(t.contains("    if (waiting) {\n        coverRules();\n    }"), "and looks again without one");
        assert!(
            t.contains(
                "const hide = !keep || (a !== w && sameScreen(a, w)) || gameOn(w) || misplaced(w) || steamOn(w);"
            ),
            "{t}"
        );
        assert!(t.contains("workspace.windowActivated.connect(onActivated);"), "{t}");
        assert!(t.contains("workspace.windowAdded.connect(coverRules);"), "{t}");
        assert!(t.contains("workspace.windowRemoved.connect(onRemoved);"), "{t}");
        assert!(t.contains("w.skipSwitcher = true;"), "never in Alt+Tab");
        assert!(t.trim_end().ends_with("coverRules();"), "applied at once too");
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
    }

    #[test]
    fn the_covers_stay_above_the_players_other_windows() {
        let t =
            session_script(&Session { me: 10, game: Some(7), covers: true, ..Default::default() }, &Load::default());
        // KWin keeps only the active fullscreen window in front: a cover is kept above the
        // ordinary windows on its screen (covers only, even while Lodestar is being asked), and
        // raised among the windows above ordinary ones when shown again.
        let all = "    for (const w of workspace.windowList()) {\n        if (isCover(w)) {\n            \
                   w.skipTaskbar = true;\n";
        let above = "            if (!w.keepAbove) {\n                w.keepAbove = true;\n            }\n";
        let at = t.find(all).expect("every cover first");
        assert!(t[at..].find(above).is_some_and(|i| i < t[at..].find("const front").unwrap()), "{t}");
        assert!(t.matches("w.keepAbove = true;").count() == 1, "{t}");
        assert!(t.contains("if (!hide) {\n                raise(w);"), "{t}");
        // An older KWin without raiseWindow keeps the rest of the rules running.
        assert!(t.contains("if (typeof workspace.raiseWindow === \"function\") {\n        workspace.raiseWindow(w);"));
        // The window in front moving to another screen looks again (a cover there would hide it).
        assert!(t.contains("followed.add(w);\n        w.outputChanged.connect(coverRules);"), "{t}");
        assert!(t.contains("        last = a;\n        follow(a);"), "{t}");
        // A cover off its own screen, or one Lodestar stopped renaming, is hidden. Its screen is
        // read with the Steam mark left out (before the first beat the mark follows the name).
        assert!(
            t.contains("return w.caption.slice(coverTitle.length).replace(steamMark, \"\").trim().split(\" ·\")[0];"),
            "{t}"
        );
        assert!(t.contains("w.output.name !== coverScreen(w) || dropped(w);"));
        assert!(t.contains("return (quietOf.get(w) || 0) * beatMs > staleAfter;"));
    }

    #[test]
    fn a_screen_with_a_game_window_is_never_covered() {
        let t =
            session_script(&Session { me: 10, game: Some(7), covers: true, ..Default::default() }, &Load::default());
        // Any shown window of the game on the cover's screen, in front or not.
        assert!(t.contains("if (shown(g) && sameScreen(g, c) && isGame(g))"), "{t}");
        assert!(t.contains("|| gameOn(w) ||"), "{t}");
        // Looked at again when a game window moves to another screen or is minimised.
        assert!(t.contains("w.outputChanged.connect(coverRules);"), "{t}");
        assert!(t.contains("w.minimizedChanged.connect(coverRules);"), "{t}");
        // A cover KWin moved off an unplugged screen too.
        assert!(
            t.contains("        w.outputChanged.connect(coverRules);\n        quietOf.set(w, 0);\n        beat();"),
            "{t}"
        );
        assert!(t.contains("workspace.windowAdded.connect(watch);"), "{t}");
    }

    #[test]
    fn the_covers_go_as_soon_as_the_game_has_no_window_on_screen() {
        let t =
            session_script(&Session { me: 10, game: Some(7), covers: true, ..Default::default() }, &Load::default());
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
        assert_eq!(cover_title("DP-3", None, false), "Lodestar screen cover DP-3");
        assert_eq!(cover_title("DP-3", Some(12), false), "Lodestar screen cover DP-3 · 12");
        assert!(cover_title("DP-3", Some(12), false).starts_with(COVER_TITLE), "still known as a cover");
        let t = session_script(&Session { me: 10, covers: true, ..Default::default() }, &Load::default());
        assert!(t.contains("const staleAfter = 5000;"), "{t}");
        assert!(t.contains("w.captionChanged.connect(function () {"), "{t}");
        // Each cover's own count too: one Lodestar dropped (no new title) goes, the others stay.
        assert!(t.contains("        quietOf.set(w, n + 1);"), "{t}");
        assert!(t.contains("gone = gone || ((n + 1) * beatMs > staleAfter && n * beatMs <= staleAfter);"));
        assert!(t.contains("const heartbeat = new QTimer();"), "{t}");
        // Ticks counted, not the clock (set back, or a suspend in between).
        assert!(t.contains("    quiet += 1;\n    if (!stale && quiet * heartbeat.interval > staleAfter && "), "{t}");
        assert!(t.contains("function beat() {\n    quiet = 0;"), "{t}");
        assert!(!t.contains("lastBeat"), "{t}");
        assert!(t.contains("heartbeat.start();"), "{t}");
        // Lodestar renames them several times within the time allowed.
        assert!(crate::screens_app::BEAT_EVERY.as_millis() * 3 < u128::from(STALE_AFTER_MS));
    }

    /// While a Steam game Lodestar started is still starting, the covers' titles say so, and a
    /// window the Steam client opens meanwhile (its shaders, an update, the game's terms)
    /// uncovers its screen; Steam's windows that were there before don't, nor any once the game
    /// runs.
    #[test]
    fn steams_new_windows_uncover_their_screen_while_its_game_starts() {
        let title = cover_title("DP-3", Some(12), true);
        assert_eq!(title, "Lodestar screen cover DP-3 · 12 - Steam is starting the game -");
        assert!(STEAM_MARK.is_ascii());
        assert!(title.starts_with(COVER_TITLE) && title.ends_with(STEAM_MARK));
        assert!(cover_title("DP-3", None, true).ends_with(STEAM_MARK));
        let t =
            session_script(&Session { me: 10, game: Some(7), covers: true, ..Default::default() }, &Load::default());
        assert!(t.contains("const steamMark = \" - Steam is starting the game -\";"), "{t}");
        // A cover Lodestar dropped (no longer renamed) keeps its old title: its mark doesn't count,
        // and once it is taken for dropped the Steam rule looks again.
        assert!(t.contains("return isCover(c) && !dropped(c) && c.caption.includes(steamMark);"), "{t}");
        assert!(t.contains("    if (gone) {\n        steamAside = steamStarting();\n        coverRules();"), "{t}");
        // Steam's client by its class (`steam` / `steamwebhelper`), only windows added since.
        assert!(t.contains("String(w.resourceClass).toLowerCase() === \"steam\""), "{t}");
        assert!(t.contains("    if (isSteamClient(w)) {\n        steamAdd(w);"), "{t}");
        assert!(t.contains("for (const w of steamNew) {"), "{t}");
        // Shown, a dialog too (Steam's own windows may be dialogs).
        assert!(
            t.contains("return !w.deleted && !w.minimized && (w.normalWindow || w.dialog || w.utility || w.splash);")
        );
        assert!(t.contains("    if (!steamAside) {\n        return false;"), "{t}");
        // A new title (the mark on or off) looks again at once.
        assert!(t.contains("if (stale || aside !== steamAside) {"), "{t}");
        // Noticed before the covers look at the new window.
        let added = t.find("        steamAdd(w);").unwrap();
        assert!(added < t.find("workspace.windowAdded.connect(coverRules);").unwrap(), "{t}");
        assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
    }

    /// A Steam window opened while a launch was starting (its shader window) still uncovers its
    /// screen when the script is loaded again: the launch tried again, a setting changed.
    #[test]
    fn steams_windows_are_remembered_across_a_new_script() {
        let s = Session { me: 10, game: Some(7), covers: true, ..Default::default() };
        let t = session_script(&s, &Load::default());
        assert!(t.contains("const steamKnown = [];"), "{t}");
        // Lodestar is told of each, while the game starts.
        assert!(t.contains("callDBus(feed, feedPath, feedIface, \"SteamWindow\", String(w.internalId));"), "{t}");
        assert!(t.contains("        if (steamAside) {\n            steamTell(w);"), "{t}");
        let odd = Load { steam_windows: vec!["{s-1}".into(), "\"];x();[\"".into()], ..Load::default() };
        let t = session_script(&s, &odd);
        assert!(t.contains(r#"const steamKnown = ["{s-1}","\"];x();[\""];"#), "{t}");
        assert!(t.contains("if (isSteamClient(w) && steamKnown.includes(String(w.internalId))) {\n        steamAdd(w);\n        steamOld.push(w);"), "{t}");
        // Told again only when a Steam game starts (at load or later), and only while open.
        assert!(t.contains("if (steamAside) {\n    steamRetell();\n}"), "{t}");
        assert!(t.contains("        if (aside && !steamAside) {\n            steamRetell();"), "{t}");
        assert!(t.contains("        if (steamNew.has(w)) {\n            steamTell(w);"), "{t}");
        // Only with the covers.
        let bare = session_script(&Session { covers: false, ..s }, &odd);
        assert!(!bare.contains("steamKnown"), "{bare}");
    }

    #[test]
    fn a_cover_made_active_hands_the_focus_back() {
        let t = session_script(&Session { me: 10, covers: true, ..Default::default() }, &Load::default());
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
