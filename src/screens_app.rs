//! `AppState`'s side of the screen settings (screens.rs): the connected screens, kept up to date
//! from winit's monitors, which one Lodestar's window is on, putting the window on the chosen
//! screen at start and after a mode change, and the game's windows on theirs while a game
//! Lodestar started runs (the session script, `screens::kwin::session_script`, which asks
//! Lodestar about the game's processes, `screens::feed`).

use crate::app::{AppState, Mode};
use crate::model::GameId;
use crate::screens::{self, Placement, Screen, kwin};
use std::time::{Duration, Instant};

/// How often winit's monitor list is looked at (a cheap call; the files are read only when it
/// changed). Every [`BEAT_EVERY`] while covers are up, so a cover whose screen was unplugged
/// goes sooner.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// How often the covers are renamed while Lodestar runs, as a sign of life for the session
/// script (`kwin::cover_title`); it hides them when that stops.
pub const BEAT_EVERY: Duration = Duration::from_secs(1);

/// How long "Identify screens" shows the numbers.
pub const IDENTIFY_FOR: Duration = Duration::from_secs(4);

/// "Identify screens": each screen's number shown big on it, for a few seconds.
#[derive(Clone, Debug)]
pub struct Identify {
    pub since: Instant,
    pub screens: Vec<Screen>,
}

impl Identify {
    /// Time left at `now` (None: over, the windows close).
    pub fn left(&self, now: Instant) -> Option<Duration> {
        IDENTIFY_FOR.checked_sub(now.saturating_duration_since(self.since)).filter(|d| !d.is_zero())
    }
}

#[derive(Default)]
pub struct ScreensState {
    /// KDE Plasma 6: the settings work here (else they are greyed out and nothing runs).
    pub available: bool,
    /// Why not, when they don't (`why_not` is the line Settings shows).
    pub support: screens::Support,
    /// The connected screens, in KDE's number order.
    pub list: Vec<Screen>,
    /// The screen Lodestar's main window is on (connector name), when winit knows.
    pub here: Option<String>,
    /// winit's monitors as last seen (the files are read again when they change).
    seen: Vec<screens::list::Live>,
    looked: Option<Instant>,
    /// `LODESTAR_FAKE_SCREENS` (screenshot runs): this list instead of the real one.
    fake: Option<Vec<Screen>>,
    /// The main window is to be put on its screen at this time (start, a mode change).
    place_at: Option<Instant>,
    /// "Identify screens" is showing (ui/screen_windows.rs draws it).
    pub identify: Option<Identify>,
    /// The game Lodestar started last, while it runs.
    game: Option<GameRun>,
    /// Lodestar's answers to the session script (the game's processes, the windows it holds).
    feed: screens::feed::Handle,
    /// The session script: its worker, and what it was last told.
    worker: Option<screens::session::Worker>,
    sent: Option<kwin::Session>,
    /// The first script with the covers' rules for this game (its number, `Worker::set`).
    rules_from: Option<u64>,
    /// The covers (ui/screen_windows.rs draws them): the screens covered now, each with its window.
    /// Decided in `logic` (`decide_covers`), which also runs while Lodestar's window is hidden.
    pub covers: Vec<Cover>,
    /// Numbers the covers' windows: a cover made again gets a new window.
    cover_serial: u64,
    /// The next decision makes every cover anew (each game starts with fresh ones, never ones the
    /// script left minimised).
    renew_covers: bool,
    /// One of the covers had the focus last pass.
    pub cover_focused: bool,
    /// A Steam game Lodestar started is still starting and Steam hasn't named a step for it yet,
    /// asks the player something or couldn't start it, or the player asked to see Steam (the
    /// covers' titles say so: Steam's windows then uncover their screen, `kwin::cover_title`).
    steam_starting: bool,
    /// The covers' last sign of life (`cover_heartbeat`): its number and time.
    beat: u64,
    beat_at: Option<Instant>,
    /// When the UI last drew the covers.
    covers_drawn_at: Option<Instant>,
    /// Lodestar left the front at this time (a moment's grace: focus moving between its own
    /// windows passes through "none").
    unfocused_since: Option<Instant>,
    /// `LODESTAR_COVER_TEST` (screenshot runs only): covers on every made-up screen but the
    /// first (only the ticked ones under "Screens to black out"), all on monitor 0, to check
    /// they go with the process.
    pub cover_test: bool,
}

/// A cover: the screen (connector) it blacks out, and its window.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub output: String,
    pub id: egui::ViewportId,
    /// Its window was made (the UI drew it once). Commands go only to a cover with a window: one
    /// sent before would make egui's state for it ahead of the window, and eframe then fails to
    /// make the window (GLXBadWindow on X11).
    pub drawn: bool,
}

/// How long Lodestar may be out of the front before the covers close (focus passing between its
/// windows).
pub const FOCUS_GRACE: Duration = Duration::from_millis(300);

/// A game Lodestar started, for the session script.
struct GameRun {
    id: GameId,
    steam_appid: Option<u32>,
    /// A cloud game: the browser is the game.
    in_browser: bool,
    /// The screen its windows go to (None: Automatic, not connected, or the user's own
    /// gamescope picks it). Fixed when Play is pressed, never taken from the screen in front or
    /// under the mouse later.
    output: Option<String>,
    /// "Same screen as Lodestar": the screen Lodestar's window is on is read once more on the
    /// next pass after Play (the one remembered may be up to a look old), then never again.
    here_pending: bool,
}

impl GameRun {
    /// Lodestar's screen read again right after Play (`here`): taken for "Same screen as
    /// Lodestar" once; unknown now (a minimised window may name none) keeps the one from Play.
    fn take_launch_screen(&mut self, here: Option<&str>) {
        if std::mem::take(&mut self.here_pending)
            && let Some(h) = here
        {
            self.output = Some(h.to_string());
        }
    }
}

impl ScreensState {
    /// Cover the screens `wanted` (connectors): covers that stay keep their windows, new ones get
    /// new windows, and those that go (all of them when renewing) are minimised now.
    fn set_covers(&mut self, ctx: &egui::Context, wanted: &[String]) {
        let renew = std::mem::take(&mut self.renew_covers);
        if !renew && self.covers.iter().map(|c| &c.output).eq(wanted) {
            return;
        }
        log::info!("screens: covering {wanted:?}");
        let mut old = std::mem::take(&mut self.covers);
        for output in wanted {
            let kept = old.iter().position(|c| !renew && c.output == *output).map(|i| old.remove(i));
            let cover = kept.unwrap_or_else(|| {
                self.cover_serial += 1;
                Cover { output: output.clone(), id: cover_id(output, self.cover_serial), drawn: false }
            });
            self.covers.push(cover);
        }
        for gone in old.into_iter().filter(|c| c.drawn) {
            ctx.send_viewport_cmd_to(gone.id, egui::ViewportCommand::Minimized(true));
        }
    }

    /// The title cover `c` has now: its screen and the heartbeat's count.
    pub(crate) fn cover_title_now(&self, c: &Cover) -> String {
        kwin::cover_title(&c.output, (self.beat > 0).then_some(self.beat), self.steam_starting)
    }

    /// The UI drew cover `i` (its window exists).
    pub(crate) fn cover_drawn(&mut self, i: usize) {
        self.covers[i].drawn = true;
        self.covers_drawn_at = Some(Instant::now());
    }

    /// At start: whether the settings work in this session, and (screenshot runs only) a made-up
    /// screen list.
    pub fn new(compositor: crate::launch::winhide_wayland::Compositor, scripted: bool) -> ScreensState {
        let fake = scripted.then(|| std::env::var("LODESTAR_FAKE_SCREENS").ok()).flatten().map(|v| fake_screens(&v));
        let cover_test = scripted && std::env::var_os("LODESTAR_COVER_TEST").is_some();
        let support = screens::Support::detect(compositor);
        ScreensState {
            available: support.works(),
            support,
            fake,
            place_at: Some(Instant::now()),
            cover_test,
            ..Default::default()
        }
    }

    /// Whether Lodestar counts as in front for the covers (`now`: any of its windows is
    /// focused), with a moment's grace.
    pub fn in_front(&mut self, now: bool, at: Instant) -> bool {
        if now {
            self.unfocused_since = None;
            return true;
        }
        let since = *self.unfocused_since.get_or_insert(at);
        at.saturating_duration_since(since) < FOCUS_GRACE
    }

    /// The covers' situation this pass (covers.rs), but Lodestar's focus.
    pub fn cover_situation(&self, quitting: bool) -> screens::covers::Situation<'_> {
        let rules = self.rules_from.is_some_and(|n| self.worker.as_ref().is_some_and(|w| w.loaded() >= n));
        screens::covers::Situation {
            on: self.available,
            quitting,
            screens: &self.list,
            here: self.here.as_deref(),
            game: self.game.as_ref().map(|g| screens::covers::Game { output: g.output.as_deref() }),
            rules,
            ..Default::default()
        }
    }

    /// Put the main window on its screen in `after` (a mode change: once the compositor has
    /// applied it).
    pub fn place_after(&mut self, after: Duration) {
        self.place_at = Some(Instant::now() + after);
        // Where the window is now, read again first.
        self.looked = None;
    }
}

/// What the session script should know (`covers`: the covers' rules are needed,
/// `covers::rules_needed`). With a game: nothing when its windows have no screen to go to
/// (Automatic or not connected: KWin does as it always does) and no covers to look after.
/// Without a game: the covers' rules alone (controller mode). Loaded again only when this
/// changes: the game's processes are asked about, never written into the script.
fn wanted_session(game: Option<&GameRun>, me: u32, covers: bool) -> Option<kwin::Session> {
    let Some(g) = game else {
        return covers.then(|| kwin::Session { me, covers, ..Default::default() });
    };
    if g.output.is_none() && !covers {
        return None;
    }
    let class = g.steam_appid.map(|a| format!("steam_app_{a}"));
    Some(kwin::Session { me, game: Some(g.id), class, output: g.output.clone(), covers })
}

/// Whether something done every `every`, last at `last`, is due at `now`. A pass that comes a
/// little early counts: the wake-up asked for with `request_repaint_after(every)` can come a few
/// milliseconds before it, and waiting for those would cost a second pass.
fn due(last: Option<Instant>, every: Duration, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) + every / 8 >= every)
}

/// The window of the cover on `output` numbered `n`.
fn cover_id(output: &str, n: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("ls_cover", output, n))
}

/// `DP-2:ASUS XG27AQDMG:2560x1440,HDMI-A-1:LG TV:3840x2160` → screens numbered in that order.
fn fake_screens(spec: &str) -> Vec<Screen> {
    spec.split(',')
        .filter(|s| !s.trim().is_empty())
        .enumerate()
        .map(|(i, s)| {
            let mut parts = s.splitn(3, ':');
            let output = parts.next().unwrap_or_default().trim().to_string();
            let model = parts.next().unwrap_or_default().trim().to_string();
            let size = parts.next().and_then(|r| {
                let (w, h) = r.trim().split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            });
            Screen { id: Some(format!("FAKE {i}")), output, model, number: i as u32 + 1, size, ..Default::default() }
        })
        .collect()
}

impl AppState {
    /// Once per pass (`App::logic`): look at winit's monitors now and then (the screens' names
    /// are read again when they changed), and put the main window on its screen when that is
    /// due. Nothing at all off KDE Plasma.
    pub(crate) fn poll_screens(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.screens.available {
            self.look_at_screens(frame);
            self.manage_session(ctx);
        }
        self.decide_covers(ctx);
        self.cover_heartbeat(ctx);
        if !self.screens.available {
            self.screens.place_at = None;
            return;
        }
        if let Some(t) = self.screens.place_at {
            let now = Instant::now();
            if now < t {
                ctx.request_repaint_after(t - now);
            } else if self.screens.looked.is_some() {
                self.screens.place_at = None;
                self.place_main_window(ctx);
            }
        }
    }

    /// Which screens are covered now (`covers::wanted`). From `logic`, which eframe runs even while
    /// Lodestar's window gets no frames (minimised or hidden to the tray on Wayland: then it runs
    /// no `ui`, which draws the covers). A cover that goes is minimised at once, so it is gone
    /// even when no `ui` pass comes to close its window; the next pass that draws closes it.
    pub(crate) fn decide_covers(&mut self, ctx: &egui::Context) {
        let s = &self.screens;
        // "Identify screens" shows a number on every screen, the covered ones too: the covers
        // (above other windows) would hide it, so they go for those few seconds.
        let identifying = s.identify.as_ref().is_some_and(|i| i.left(Instant::now()).is_some());
        let wanted: Vec<String> = if ctx.embed_viewports() || !(s.available || s.cover_test) || identifying {
            vec![]
        } else if s.cover_test {
            let cfg = &self.config.screens;
            s.list.iter().skip(1).filter(|x| cfg.blackout_covers(x, &s.list)).map(|x| x.output.clone()).collect()
        } else {
            let focused = s.cover_focused
                || ctx.input(|i| {
                    i.viewport().focused == Some(true)
                        || i.raw
                            .viewports
                            .iter()
                            .any(|(id, v)| *id != egui::ViewportId::ROOT && v.focused == Some(true))
                });
            let hidden = self.shell.hidden;
            let in_front = self.screens.in_front(focused, Instant::now()) && !hidden;
            if in_front && !focused && !self.screens.covers.is_empty() {
                // Within the grace: look again once it's over.
                ctx.request_repaint_after(FOCUS_GRACE);
            }
            let mut sit = self.screens.cover_situation(self.quitting());
            sit.controller = self.mode == Mode::Controller;
            sit.focused = in_front;
            screens::covers::wanted(&self.config.screens, &sit)
        };
        self.screens.set_covers(ctx, &wanted);
    }

    /// While covers are up, rename them every [`BEAT_EVERY`]: the session script hides them when
    /// that stops (Lodestar stuck). From `logic`, which also runs while every Lodestar window is
    /// hidden or minimised, so covers the script hid can come back.
    fn cover_heartbeat(&mut self, ctx: &egui::Context) {
        let s = &mut self.screens;
        if s.covers.is_empty() {
            s.beat_at = None;
            return;
        }
        let now = Instant::now();
        if let Some(t) = s.beat_at.filter(|t| !due(Some(*t), BEAT_EVERY, now)) {
            // A pass in between (input, an animation): the beat's own pass is asked for again
            // (each pass starts with none asked for).
            ctx.request_repaint_after((t + BEAT_EVERY).saturating_duration_since(now));
            return;
        }
        s.beat_at = Some(now);
        s.beat += 1;
        // While the UI draws the covers, it gives them the new title in their builder
        // (`cover_title_now`). A title sent as a command also asks for a pass of its own, a second
        // pass each second; it is sent only while no UI pass comes (Lodestar hidden).
        let ui_draws = s.covers_drawn_at.is_some_and(|t| now.saturating_duration_since(t) < BEAT_EVERY * 2);
        if !ui_draws {
            for c in s.covers.iter().filter(|c| c.drawn) {
                ctx.send_viewport_cmd_to(c.id, egui::ViewportCommand::Title(s.cover_title_now(c)));
            }
        }
        ctx.request_repaint_after(BEAT_EVERY);
    }

    /// The main window goes on its chosen screen (nothing when it is Automatic or not connected).
    fn place_main_window(&mut self, ctx: &egui::Context) {
        let controller = self.mode == Mode::Controller;
        let s = &self.screens;
        let p =
            screens::placement(&self.config.screens, controller, self.wants_fullscreen(), &s.list, s.here.as_deref());
        log::info!("screens: the main window {p:?}");
        match p {
            Placement::Stay => {}
            Placement::Fullscreen(i) => ctx.send_viewport_cmd(egui::ViewportCommand::SetMonitor(i)),
            Placement::Send(output) => {
                screens::kwin::run_soon("place", screens::kwin::place_script(std::process::id(), &output));
            }
        }
    }

    /// A game was just started (`user_output`: its command picks the screen itself): remember
    /// where its windows go.
    pub(crate) fn screens_game_launched(&mut self, id: GameId, user_output: bool) {
        if !self.screens.available {
            return;
        }
        let Some(g) = self.library.get(id) else { return };
        let defaults = crate::game_options::defaults_for(&crate::game_options::launch_env(), g.source.key());
        let eff = crate::game_options::effective(&defaults, &g.edits.game_options);
        let s = &self.screens;
        let output = (!user_output).then(|| screens::game_output(&eff.screen, &s.list, s.here.as_deref())).flatten();
        let steam_appid = crate::ui::launching::steam_appid(self, id);
        log::info!("screens: game {id} opens on {}", output.as_deref().unwrap_or("its own choice of screen"));
        let here_pending = output.is_some() && eff.screen == crate::game_options::GameScreen::Lodestar;
        let in_browser = g.is_cloud();
        self.screens.game = Some(GameRun { id, steam_appid, in_browser, output, here_pending });
        // Lodestar's screen read afresh on the next pass ("Same screen as Lodestar").
        self.screens.looked = None;
        self.screens.renew_covers = true;
    }

    /// Keep the session script in step with the running game (each pass).
    fn manage_session(&mut self, ctx: &egui::Context) {
        let running = self.launcher.running();
        let controller = self.mode == Mode::Controller;
        let s = &mut self.screens;
        if s.game.as_ref().is_some_and(|g| running != Some(g.id)) {
            s.game = None;
            s.renew_covers = true;
        }
        // Steam getting the game ready: its windows stay under the covers once it works on the
        // game, unless Steam asks the player something or says why it couldn't start the game
        // (its logs say), or the player asked to see them. Before Steam names a step its windows
        // stay uncovered: it may still be starting or asking for a sign-in.
        s.steam_starting = s.game.as_ref().is_some_and(|g| {
            self.launcher.launched_via(g.id) == Some(crate::launch::Via::Steam)
                && !self.launcher.is_started(g.id)
                && (self.launcher.steam_shown(g.id) || self.launcher.steam_step(g.id).is_none_or(|s| s.needs_player()))
        });
        let covers =
            screens::covers::rules_needed(&self.config.screens, s.available, &s.list, controller, s.game.is_some());
        s.feed.lock().set_game(s.game.as_ref().map(|g| screens::feed::Game {
            id: g.id,
            steam_appid: g.steam_appid,
            in_browser: g.in_browser,
        }));
        let want = wanted_session(s.game.as_ref(), std::process::id(), covers);
        if s.sent == want {
            return;
        }
        let script = want.as_ref().map(|w| {
            let mut f = s.feed.lock();
            let load = kwin::Load {
                place_existing: s.sent.as_ref().is_none_or(|x| x.game != w.game),
                known: f.known(),
                settled: f.settling(Instant::now()),
                steam_windows: f.steam_windows(Instant::now()),
            };
            kwin::session_script(w, &load)
        });
        let had_rules = s.sent.as_ref().is_some_and(|x| x.covers);
        let has_rules = want.as_ref().is_some_and(|x| x.covers);
        s.sent = want;
        if s.worker.is_none() && script.is_some() && kwin::allowed() {
            let c = ctx.clone();
            s.worker = screens::session::Worker::start(s.feed.clone(), move || c.request_repaint());
        }
        let n = s.worker.as_mut().map(|w| w.set(script));
        if !has_rules {
            s.rules_from = None;
        } else if !had_rules {
            s.rules_from = n;
        }
    }

    /// Quitting: the session script is unloaded before Lodestar ends (waits a moment at most).
    pub(crate) fn screens_quit(&mut self) {
        if let Some(w) = self.screens.worker.take() {
            w.finish(Duration::from_secs(1));
        }
    }

    /// "Identify screens": every connected screen winit can open a window on shows its number.
    pub(crate) fn identify_screens(&mut self) {
        let s = &mut self.screens;
        if s.available {
            let screens: Vec<Screen> = s.list.iter().filter(|x| x.index.is_some()).cloned().collect();
            s.identify = Some(Identify { since: Instant::now(), screens });
        }
    }

    /// Controller mode going fullscreen: on its chosen screen when there is one.
    pub(crate) fn controller_fullscreen(&self) -> egui::ViewportCommand {
        let s = &self.screens;
        match screens::placement(&self.config.screens, true, true, &s.list, None) {
            Placement::Fullscreen(i) if s.available => egui::ViewportCommand::SetMonitor(i),
            _ => egui::ViewportCommand::Fullscreen(true),
        }
    }

    fn look_at_screens(&mut self, frame: &eframe::Frame) {
        let s = &mut self.screens;
        let every = if s.covers.is_empty() { LOOK_EVERY } else { BEAT_EVERY };
        if !due(s.looked, every, Instant::now()) {
            return;
        }
        s.looked = Some(Instant::now());
        let Some(window) = frame.winit_window() else { return };
        let live: Vec<screens::list::Live> = window
            .available_monitors()
            .enumerate()
            .map(|(index, m)| screens::list::Live {
                index,
                name: m.name(),
                size: (m.size().width, m.size().height),
                position: (m.position().x, m.position().y),
            })
            .collect();
        s.here = window.current_monitor().and_then(|m| m.name());
        if let Some(g) = &mut s.game {
            g.take_launch_screen(s.here.as_deref());
        }
        if let Some(fake) = &s.fake {
            s.list = fake.clone();
            return;
        }
        if live != s.seen || s.list.is_empty() {
            let r = crate::game_options::caps::ProbeRoots::real();
            s.list = screens::list::screens(&r, &live);
            s.seen = live;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_up_screens_for_screenshot_runs() {
        let s = fake_screens("DP-2:ASUS XG27AQDMG:2560x1440, HDMI-A-1:LG TV:3840x2160,");
        let labels: Vec<String> = s.iter().map(Screen::label).collect();
        assert_eq!(labels, ["1 · ASUS XG27AQDMG (DP-2), 2560×1440", "2 · LG TV (HDMI-A-1), 3840×2160"]);
        assert_eq!(fake_screens("DP-1")[0].label(), "1 · DP-1");
    }

    #[test]
    fn a_game_on_automatic_loads_no_script() {
        let run = |output: Option<&str>, appid| GameRun {
            id: 7,
            steam_appid: appid,
            in_browser: false,
            output: output.map(Into::into),
            here_pending: false,
        };
        assert_eq!(wanted_session(None, 1, false), None);
        assert_eq!(wanted_session(Some(&run(None, Some(570))), 1, false), None, "Automatic");
        let s = wanted_session(Some(&run(Some("DP-3"), Some(570))), 1, false).unwrap();
        assert_eq!((s.class.as_deref(), s.output.as_deref()), (Some("steam_app_570"), Some("DP-3")));
        // Loaded at once, before any of the game's processes is known: the script asks about them.
        let s = wanted_session(Some(&run(Some("DP-3"), None)), 1, false).unwrap();
        assert_eq!((s.me, s.game, s.covers), (1, Some(7), false));
        // Covers while playing: the script with their rules, even on Automatic.
        let s = wanted_session(Some(&run(None, None)), 1, true).unwrap();
        assert!(s.covers && s.output.is_none());
    }

    #[test]
    fn controller_mode_covers_load_their_rules_without_a_game() {
        // Out of the taskbar and Alt+Tab, never holding the focus, hidden when Lodestar stops
        // answering: the script with the covers' rules and nothing about a game.
        let s = wanted_session(None, 1, true).unwrap();
        assert_eq!(s, kwin::Session { me: 1, covers: true, ..Default::default() });
        let script = kwin::session_script(&s, &kwin::Load::default());
        assert!(script.contains("w.skipTaskbar = true;") && script.contains("w.skipSwitcher = true;"), "{script}");
        assert!(script.contains("w.skipPager = true;"), "{script}");
        assert_eq!(wanted_session(None, 1, false), None, "no covers, no game: no script");
    }

    #[test]
    fn the_session_script_stays_loaded_while_the_game_starts_its_processes() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        st.launcher.pretend_running(7);
        let ctx = egui::Context::default();
        let pass = |st: &mut AppState| {
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| st.manage_session(ctx));
        };
        // `playing` asked for its own stand-in script: the real one now.
        pass(&mut st);
        let first = st.screens.worker.as_ref().unwrap().asked();
        // The game's processes come and go (Lodestar answers the script about them): no reload.
        for _ in 0..5 {
            pass(&mut st);
        }
        assert_eq!(st.screens.sent.as_ref().and_then(|s| s.game), Some(7));
        assert_eq!(st.screens.worker.as_ref().unwrap().asked(), first, "loaded once");
        // A setting changed (no more covers): loaded again, keeping what the old one held.
        st.config.screens.blackout_playing = false;
        pass(&mut st);
        assert_eq!(st.screens.worker.as_ref().unwrap().asked(), first + 1);
        assert_eq!(st.screens.sent.as_ref().map(|s| s.covers), Some(false));
    }

    #[test]
    fn the_covers_heartbeat_takes_one_pass_a_second() {
        let t = Instant::now();
        assert!(due(None, BEAT_EVERY, t));
        assert!(!due(Some(t), BEAT_EVERY, t + Duration::from_millis(500)), "a pass in between");
        // The wake-up asked for a second on comes a few ms early: the beat is done in it.
        assert!(due(Some(t), BEAT_EVERY, t + Duration::from_millis(990)));
        assert!(due(Some(t), BEAT_EVERY, t + Duration::from_millis(1300)));
        // The screens are looked at in that same pass.
        assert!(due(Some(t), LOOK_EVERY, t + Duration::from_millis(1990)));
        // Another pass soon after (input) doesn't rename the covers again.
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let pass = |st: &mut AppState| {
            ctx.run_logic(&egui::RawInput::default(), |ctx| {
                st.decide_covers(ctx);
                st.cover_heartbeat(ctx);
            })
        };
        pass(&mut st);
        let beat = st.screens.beat;
        let _ = pass(&mut st);
        assert_eq!(st.screens.beat, beat, "not twice in one second");
        // While the UI draws the covers, the new title goes in their builder: no command, which
        // would ask for a pass of its own.
        for c in &mut st.screens.covers {
            c.drawn = true;
        }
        st.screens.covers_drawn_at = Some(Instant::now());
        st.screens.beat_at = None;
        let out = pass(&mut st);
        assert_eq!(st.screens.beat, beat + 1);
        assert!(out.viewport_commands.is_empty(), "{:?}", out.viewport_commands);
        assert!(st.screens.cover_title_now(&st.screens.covers[0]).ends_with(&format!(" · {}", beat + 1)));
        // Lodestar hidden (no UI pass for a while): sent as commands.
        st.screens.covers_drawn_at = None;
        st.screens.beat_at = None;
        let out = pass(&mut st);
        assert!(st.screens.covers.iter().all(|c| out.viewport_commands.contains_key(&c.id)));
    }

    #[test]
    fn same_screen_as_lodestar_is_the_screen_at_play() {
        let mut g =
            GameRun { id: 7, steam_appid: None, in_browser: false, output: Some("DP-2".into()), here_pending: true };
        // Read again on the pass after Play: Lodestar's window is on DP-3 now.
        g.take_launch_screen(Some("DP-3"));
        assert_eq!(g.output.as_deref(), Some("DP-3"));
        // Never again: Lodestar's window moving later (or the player clicking another screen,
        // which Lodestar doesn't even look at) doesn't move where the game's windows go.
        g.take_launch_screen(Some("HDMI-A-1"));
        assert_eq!(g.output.as_deref(), Some("DP-3"));
        // Lodestar's screen unknown on that pass (a minimised window may name none): the one
        // from Play stays.
        let mut g = GameRun { here_pending: true, ..g };
        g.take_launch_screen(None);
        assert_eq!(g.output.as_deref(), Some("DP-3"));
        assert!(!g.here_pending);
        // A chosen screen is never replaced by Lodestar's.
        let mut chosen = GameRun { here_pending: false, output: Some("HDMI-A-1".into()), ..g };
        chosen.take_launch_screen(Some("DP-2"));
        assert_eq!(chosen.output.as_deref(), Some("HDMI-A-1"));
    }

    #[test]
    fn lodestar_out_of_the_front_closes_covers_after_a_moment() {
        let mut s = ScreensState::default();
        let t = Instant::now();
        assert!(s.in_front(true, t));
        assert!(s.in_front(false, t + Duration::from_millis(100)), "focus moving between its windows");
        assert!(s.in_front(false, t + Duration::from_millis(350)));
        assert!(!s.in_front(false, t + Duration::from_millis(450)));
        assert!(s.in_front(true, t + Duration::from_millis(500)), "back in front");
        assert!(s.in_front(false, t + Duration::from_millis(600)), "a new grace");
    }

    #[test]
    fn only_play_gets_the_games_screen_and_covers() {
        use crate::model::{ActionKind, GameAction};
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.screens.available = true;
        let id = st.add_game(crate::edit_app::NewGame { name: "Acts".into(), ..Default::default() }).unwrap();
        let sh = |name: &str, play| GameAction {
            name: name.into(),
            kind: ActionKind::Command,
            path: "sh".into(),
            args: "-c 'sleep 0.2'".into(),
            play,
            ..Default::default()
        };
        let mut e = st.library.get(id).unwrap().edits.clone();
        e.actions = vec![sh("Settings", false), sh("Play", true)];
        st.set_edits(id, e);
        let exited = |st: &mut AppState| st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none());
        st.launch_action(id, 0);
        assert!(st.screens.game.is_none(), "a game's settings tool isn't sent to the game's screen");
        assert!(exited(&mut st));
        st.launch(id);
        assert_eq!(st.screens.game.as_ref().map(|g| g.id), Some(id), "Play is");
        assert!(exited(&mut st));
    }

    /// Lodestar playing a game on HDMI-A-1 with "…while playing", its rules loaded (a stand-in
    /// worker), three screens.
    fn playing(dir: &std::path::Path) -> AppState {
        let mut st = AppState::for_test(dir);
        st.screens.available = true;
        st.screens.list = ["DP-2", "DP-3", "HDMI-A-1"]
            .iter()
            .enumerate()
            .map(|(i, o)| Screen { output: o.to_string(), number: i as u32 + 1, index: Some(i), ..Default::default() })
            .collect();
        st.screens.here = Some("DP-2".into());
        st.config.screens.blackout_playing = true;
        let s = &mut st.screens;
        s.game = Some(GameRun {
            id: 7,
            steam_appid: None,
            in_browser: false,
            output: Some("HDMI-A-1".into()),
            here_pending: false,
        });
        s.worker = screens::session::Worker::start_with(|_| Some("s".into()), |_| {}, || {});
        let n = s.worker.as_mut().unwrap().set(Some("rules".into()));
        s.rules_from = Some(n);
        let t = Instant::now();
        while s.worker.as_ref().unwrap().loaded() < n && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        st
    }

    /// While a Steam game Lodestar started is still starting and Steam hasn't named a step yet,
    /// asks the player something or couldn't start it, or the player asked to see Steam, the
    /// covers' titles say so (Steam's windows then uncover their screen); while Steam works on
    /// the game, once it runs, or for a game not through Steam, they don't.
    #[test]
    fn covers_say_when_a_steam_game_is_starting() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        let ctx = egui::Context::default();
        let marked = |st: &mut AppState| {
            st.manage_session(&ctx);
            let c = Cover { output: "DP-3".into(), id: cover_id("DP-3", 1), drawn: true };
            let marked = st.screens.cover_title_now(&c).ends_with(kwin::STEAM_MARK);
            assert_eq!(marked, st.screens.steam_starting);
            marked
        };
        st.launcher.pretend_running(7);
        assert!(!marked(&mut st), "not through Steam");
        st.launcher.pretend_via(7, crate::launch::Via::Steam);
        assert!(marked(&mut st), "Steam hasn't named a step yet: it may ask for a sign-in");
        let step = |st: &mut AppState, step| {
            st.launcher.pretend_event(crate::launch::LaunchEvent::Preparing { id: 7, step: Some(step) });
            st.launcher.poll();
        };
        use crate::launch::{SteamAsk, SteamStep};
        step(&mut st, SteamStep::Updating);
        assert!(!marked(&mut st), "Steam updates itself: its small window stays covered");
        step(&mut st, SteamStep::Setup);
        assert!(!marked(&mut st), "Steam gets it ready: its windows stay covered");
        step(&mut st, SteamStep::Shaders(Some(40)));
        assert!(!marked(&mut st), "its shaders: covered too");
        step(&mut st, SteamStep::Asks(SteamAsk::Licence));
        assert!(marked(&mut st), "Steam asks the player");
        step(&mut st, SteamStep::Launching);
        assert!(!marked(&mut st), "answered");
        step(&mut st, SteamStep::Failed(18));
        assert!(marked(&mut st), "Steam says why it couldn't start it");
        step(&mut st, SteamStep::Launching);
        st.launcher.show_steam(7);
        assert!(marked(&mut st), "the player asked to see Steam");
        st.launcher.pretend_event(crate::launch::LaunchEvent::Started { id: 7 });
        st.launcher.poll();
        assert!(!marked(&mut st), "the game runs");
    }

    #[test]
    fn covers_go_after_the_game_while_lodestar_is_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        // Hidden to the tray (or minimised): on Wayland eframe then runs only `logic`, no `ui`.
        st.shell.hidden = true;
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let logic_only = |st: &mut AppState| {
            ctx.run_logic(&egui::RawInput::default(), |ctx| {
                st.decide_covers(ctx);
                st.cover_heartbeat(ctx);
            })
        };
        let titled = |out: &egui::LogicOutput, c: &Cover| {
            out.viewport_commands
                .get(&c.id)
                .is_some_and(|v| v.iter().any(|x| matches!(x, egui::ViewportCommand::Title(_))))
        };
        let out = logic_only(&mut st);
        assert_eq!(st.screens.covers.iter().map(|c| c.output.as_str()).collect::<Vec<_>>(), ["DP-2", "DP-3"]);
        assert!(out.viewport_commands.is_empty(), "nothing for covers without a window yet");
        // The UI drew them (before Lodestar was hidden): renamed from then on.
        for c in &mut st.screens.covers {
            c.drawn = true;
        }
        st.screens.beat_at = None;
        let out = logic_only(&mut st);
        let covers = st.screens.covers.clone();
        assert!(covers.iter().all(|c| titled(&out, c)), "a sign of life for KWin's script");
        // The game ends, Lodestar still hidden: the covers are minimised by that same kind of pass.
        st.screens.game = None;
        let out = logic_only(&mut st);
        assert!(st.screens.covers.is_empty());
        for c in &covers {
            let cmds = out.viewport_commands.get(&c.id).cloned().unwrap_or_default();
            assert!(cmds.contains(&egui::ViewportCommand::Minimized(true)), "{c:?}: {cmds:?}");
            assert!(!titled(&out, c), "no more renaming");
        }
        // Nothing more for them after that.
        let out = logic_only(&mut st);
        assert!(covers.iter().all(|c| !out.viewport_commands.contains_key(&c.id)));
    }

    #[test]
    fn covers_that_stay_keep_their_windows_and_a_new_game_gets_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let pass = |st: &mut AppState| ctx.run_logic(&egui::RawInput::default(), |ctx| st.decide_covers(ctx));
        pass(&mut st);
        for c in &mut st.screens.covers {
            c.drawn = true; // as the UI does
        }
        let first = st.screens.covers.clone();
        // Lodestar's window moves to DP-3: DP-2's cover stays, DP-3's goes, nothing else changes.
        st.screens.game.as_mut().unwrap().output = None;
        st.screens.here = Some("DP-3".into());
        let out = pass(&mut st);
        assert_eq!(st.screens.covers[0], first[0], "the same window");
        assert_eq!(st.screens.covers[1].output, "HDMI-A-1");
        assert_ne!(st.screens.covers[1].id, first[1].id);
        assert!(
            out.viewport_commands
                .get(&first[1].id)
                .is_some_and(|v| v.contains(&egui::ViewportCommand::Minimized(true)))
        );
        assert!(!out.viewport_commands.contains_key(&first[0].id));
        // Each game starts with fresh windows, never ones KWin's script left minimised.
        let before = st.screens.covers.clone();
        st.screens.renew_covers = true;
        pass(&mut st);
        let after = &st.screens.covers;
        assert_eq!(
            after.iter().map(|c| &c.output).collect::<Vec<_>>(),
            before.iter().map(|c| &c.output).collect::<Vec<_>>()
        );
        assert!(after.iter().zip(&before).all(|(a, b)| a.id != b.id));
    }

    #[test]
    fn no_covers_while_the_screens_show_their_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = playing(dir.path());
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let pass = |st: &mut AppState| ctx.run_logic(&egui::RawInput::default(), |ctx| st.decide_covers(ctx));
        pass(&mut st);
        assert!(!st.screens.covers.is_empty());
        let screens = st.screens.list.clone();
        st.screens.identify = Some(Identify { since: Instant::now(), screens });
        pass(&mut st);
        assert!(st.screens.covers.is_empty(), "Identify: the numbers aren't hidden");
        // Its time over (even before a UI pass clears it): back.
        st.screens.identify.as_mut().unwrap().since = Instant::now() - IDENTIFY_FOR;
        pass(&mut st);
        assert!(!st.screens.covers.is_empty());
    }

    #[test]
    fn identify_closes_after_a_few_seconds() {
        let t = Instant::now();
        let id = Identify { since: t, screens: vec![] };
        assert_eq!(id.left(t), Some(IDENTIFY_FOR));
        assert_eq!(id.left(t + Duration::from_secs(3)), Some(Duration::from_secs(1)));
        assert_eq!(id.left(t + IDENTIFY_FOR), None);
        assert_eq!(id.left(t + Duration::from_secs(60)), None);
    }
}
