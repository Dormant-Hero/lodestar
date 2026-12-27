//! Launch-flow state both UIs show, read from the backend in one place:
//! * the status of a launch still on its way ("Starting Diablo IV via Battle.net… sign in there
//!   if asked"), shown in the desktop status bar / details panel and controller mode's overlay;
//! * the "another game is running" prompt (`one_game_at_a_time = Ask`);
//! * the "quit while a game runs?" prompt (`when_closing = Ask`);
//! * Pause game (Settings: off unless turned on): whether it's offered, paused or not.
//!
//! Screenshot runs can fake these for the selected game (`LODESTAR_DESKTOP_OPEN=starting`
//! / `switch` / `close` / `playing` / `paused`, controller mode: `LODESTAR_CONTROLLER_OPEN=…`
//! likewise); the fake never starts or stops anything and only exists in runs that can't launch
//! (`AppState::no_launch`).

use crate::app::AppState;
use crate::launch::heroic::Window as HeroicWindow;
use crate::model::GameId;
use std::sync::Mutex;

/// The "another game is running" prompt.
pub(crate) struct SwitchAsk {
    /// The game that runs now.
    pub running: String,
    /// The game the user wants to start.
    pub next: String,
    /// The game that runs now is paused (Pause game).
    pub paused: bool,
}

/// The pending "another game is running" prompt, if any (`AppState::switch_prompt`).
pub(crate) fn switch_ask(st: &AppState) -> Option<SwitchAsk> {
    if let Some(f) = fake(st)
        && f.kind == FakeKind::Switch
    {
        let running = st
            .library
            .games
            .iter()
            .find(|g| g.id != f.id && g.installed)
            .map(|g| g.display_name().to_string())
            .unwrap_or_else(|| "Another game".into());
        return Some(SwitchAsk { running, next: name(st, f.id), paused: false });
    }
    st.switch_prompt.map(|(running, next)| SwitchAsk {
        running: name(st, running),
        next: name(st, next),
        paused: is_paused(st, running),
    })
}

/// A yes / (other) / cancel question both UIs show over everything: the "another game is
/// running" prompt or the "quit while a game runs?" one.
pub(crate) struct Prompt {
    pub kind: PromptKind,
    pub title: String,
    pub body: String,
    pub hint: String,
    /// The primary answer (A / Enter).
    pub primary: &'static str,
    /// A second answer (X), if any.
    pub alt: Option<&'static str>,
    /// Cancel (B / Esc).
    pub cancel: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptKind {
    Switch,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptAnswer {
    Primary,
    Alt,
    Cancel,
}

/// The prompt to show, if any (the close one first: it answers the latest request).
pub(crate) fn prompt(st: &AppState) -> Option<Prompt> {
    let fake_close = fake(st).filter(|f| f.kind == FakeKind::Close).map(|f| name(st, f.id));
    let real = fake_close.is_none();
    if let Some(game) = fake_close.or_else(|| st.close_prompt_game()) {
        let tray = st.tray_shown();
        let place = if tray { "in the system tray" } else { "minimised" };
        // A paused game continues when Lodestar quits: said, so "paused" isn't taken for "running".
        let paused = real && st.close_guard_game().is_some_and(|g| is_paused(st, g));
        return Some(Prompt {
            kind: PromptKind::Close,
            title: "Quit Lodestar?".into(),
            body: if paused {
                format!(
                    "{game} is paused. Keep Lodestar running {place} to keep it paused and record the session, \
                     or quit now: the game continues where it stopped, and Lodestar picks it up again when it starts."
                )
            } else {
                format!(
                    "{game} is still running. Keep Lodestar running {place} to record the session, \
                     or quit now: the game keeps running and Lodestar picks it up again when it starts."
                )
            },
            hint: "Choose what closing does in Settings → General.".into(),
            primary: if tray { "Hide to the tray" } else { "Minimise" },
            alt: Some("Quit"),
            cancel: "Cancel",
        });
    }
    switch_ask(st).map(|ask| Prompt {
        kind: PromptKind::Switch,
        title: format!("Close {}?", ask.running),
        body: format!(
            "{} is {}. Close it and start {}?",
            ask.running,
            if ask.paused { "paused" } else { "still running" },
            ask.next
        ),
        hint: "Save your game first: Lodestar asks it to quit and closes it if it doesn't. \
               Choose what happens here in Settings → General → Launchers."
            .into(),
        primary: "Close & start",
        alt: None,
        cancel: "Cancel",
    })
}

/// Answer the prompt `kind` (see [`prompt`]).
pub(crate) fn answer_prompt(st: &mut AppState, kind: PromptKind, answer: PromptAnswer) {
    match kind {
        PromptKind::Switch => match answer {
            PromptAnswer::Primary => answer_switch(st, true),
            PromptAnswer::Cancel => answer_switch(st, false),
            PromptAnswer::Alt => {}
        },
        PromptKind::Close if fake(st).is_some_and(|f| f.kind == FakeKind::Close) => {
            log::info!("screenshot run: close prompt answered ({answer:?})");
            set_fake(None);
        }
        PromptKind::Close => st.answer_close_prompt(match answer {
            PromptAnswer::Primary => crate::running_app::CloseAnswer::KeepRunning,
            PromptAnswer::Alt => crate::running_app::CloseAnswer::Quit,
            PromptAnswer::Cancel => crate::running_app::CloseAnswer::Cancel,
        }),
    }
}

/// Answer the prompt: close the running game and start the new one, or cancel.
pub(crate) fn answer_switch(st: &mut AppState, close_and_start: bool) {
    if fake(st).is_some_and(|f| f.kind == FakeKind::Switch) {
        log::info!("screenshot run: switch prompt answered (close & start: {close_and_start})");
        set_fake(None);
        return;
    }
    if close_and_start {
        st.confirm_switch();
    } else {
        st.cancel_switch();
    }
}

/// The game the UIs show as launching / running: one waiting for another game to close first,
/// else the most recent one launched.
pub(crate) fn running(st: &AppState) -> Option<GameId> {
    st.switch_pending().or_else(|| st.running_game()).or_else(|| fake(st).filter(|f| f.kind.runs()).map(|f| f.id))
}

/// The Steam app id game `id` runs under, for finding its processes (Steam's reaper names it):
/// the launch's own (a non-Steam shortcut's too, and the one Steam was asked for); None for a
/// launch not through Steam (a Steam game's own Play action that starts its program directly).
/// Not launched (yet): the library's (`<appid>` or `shortcut:<appid>`).
pub(crate) fn steam_appid(st: &AppState, id: GameId) -> Option<u32> {
    use crate::launch::ResolvedKind;
    match st.launcher.launch_kind(id) {
        Some(ResolvedKind::Steam { appid } | ResolvedKind::SteamShortcut { appid }) => Some(appid),
        Some(_) => None,
        None => {
            let g = st.library.get(id).filter(|g| g.source == crate::model::Source::Steam)?;
            g.source_id.strip_prefix("shortcut:").unwrap_or(&g.source_id).parse().ok().filter(|&n: &u32| n != 0)
        }
    }
}

/// Lodestar knows the processes of game `id` for sure while it runs
/// ([`crate::launch::Launcher::follows_processes`]): no process found for it then means it ended.
pub(crate) fn processes_known(st: &AppState, id: GameId) -> bool {
    st.launcher.follows_processes(id)
}

/// `id` is being launched, runs, or waits for another game to close (several can, with
/// "Allow several").
pub(crate) fn is_active(st: &AppState, id: GameId) -> bool {
    st.launcher.active_games().contains(&id)
        || st.switch_pending() == Some(id)
        || fake(st).is_some_and(|f| f.kind.runs() && f.id == id)
}

/// `id` is on its way but not seen running yet (a store client may sit on a login, update or
/// "waiting for the client" step for minutes; or another game is closing first).
pub(crate) fn starting(st: &AppState, id: GameId) -> bool {
    status(st, id).is_some()
}

/// What a launch on its way waits for, one line ("Starting Diablo IV via Battle.net… sign in
/// there if asked", "Closing A to start B…"). None when `id` isn't starting.
pub(crate) fn status(st: &AppState, id: GameId) -> Option<String> {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        if let Some(step) = f.step {
            return Some(step.line(&name(st, id)));
        }
        if let Some(w) = f.heroic {
            return Some(w.line(&name(st, id)));
        }
        // The real line's wording, with the game's own store as the client.
        let via = st.library.get(id).map(|g| g.source.display()).unwrap_or("its launcher");
        return Some(format!("Starting {} via {via}… sign in there if asked", name(st, id)));
    }
    st.launch_status(id)
}

/// How far what the launch of `id` waits for is (0–1), when known: Steam's shader processing or
/// its update of the game, from Steam's logs.
pub(crate) fn progress(st: &AppState, id: GameId) -> Option<f32> {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        return f.step.and_then(|s| s.progress());
    }
    st.launch_progress(id)
}

/// A launcher whose window the player can bring up while it starts a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Client {
    Steam,
    /// Started without its window for this launch.
    Heroic,
}

impl Client {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Client::Steam => "Steam",
            Client::Heroic => "Heroic",
        }
    }

    /// The tooltip of its button.
    pub(crate) fn tip(self) -> &'static str {
        match self {
            Client::Steam => {
                "Steam's windows stay under Lodestar while it gets the game ready. Bring them to the front, to skip \
                 its shader processing for one."
            }
            Client::Heroic => "Bring Heroic's window to the front, to sign in or see what it is doing.",
        }
    }
}

/// The launcher the launch of `id` waits for, when its window can be shown.
pub(crate) fn offers_client(st: &AppState, id: GameId) -> Option<Client> {
    if heroic_window(st, id).is_some() {
        return Some(Client::Heroic);
    }
    offers_steam(st, id).then_some(Client::Steam)
}

/// That launcher's window is for the player now.
pub(crate) fn client_asks(st: &AppState, id: GameId) -> bool {
    heroic_window(st, id) == Some(HeroicWindow::NeedsYou) || steam_asks(st, id)
}

/// Bring that launcher's window to the front (the player asked).
pub(crate) fn show_client(st: &mut AppState, id: GameId) {
    match offers_client(st, id) {
        Some(Client::Heroic) if fake(st).is_none() && !st.no_launch => st.launcher.show_heroic(id),
        Some(Client::Heroic) => log::info!("screenshot run: not showing Heroic's window for game {id}"),
        _ => show_steam(st, id),
    }
}

/// The window of a Heroic Lodestar started without it, while `id` starts through it.
pub(crate) fn heroic_window(st: &AppState, id: GameId) -> Option<HeroicWindow> {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        return f.heroic;
    }
    st.heroic_window(id)
}

/// The launch of `id` goes through Steam and waits for it: offer to show Steam's windows.
pub(crate) fn offers_steam(st: &AppState, id: GameId) -> bool {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        return f.step.is_some_and(|s| s != crate::launch::SteamStep::Closing);
    }
    st.starting_via_steam(id)
}

/// Steam's window is for the player while `id` starts: it asks something (a licence agreement, a
/// launch option …) or says why it couldn't start the game.
pub(crate) fn steam_asks(st: &AppState, id: GameId) -> bool {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        return f.step.is_some_and(|s| s.needs_player());
    }
    st.starting_via_steam(id) && st.launcher.steam_step(id).is_some_and(|s| s.needs_player())
}

/// Steam named a step of its own for `id` (updating itself, getting the game ready, its shaders
/// …): from then on its windows are kept under Lodestar (while it doesn't need the player).
/// Before (a sign-in), and once the player asked to see Steam or opened it, they're left alone.
pub(crate) fn steam_working(st: &AppState, id: GameId) -> bool {
    if let Some(f) = fake(st).filter(|f| f.kind == FakeKind::Starting && f.id == id) {
        return f.step.is_some();
    }
    st.starting_via_steam(id) && st.launcher.steam_step(id).is_some() && !st.launcher.steam_shown(id)
}

/// Bring Steam's windows to the front for the launch of `id` (the player asked).
fn show_steam(st: &mut AppState, id: GameId) {
    if fake(st).is_some() || st.no_launch {
        log::info!("screenshot run: not showing Steam's windows for game {id}");
        return;
    }
    st.launcher.show_steam(id);
}

/// Stop / cancel `id`: a launch waiting for another game to close is dropped, a launching or
/// running game is asked to quit (asking again later forces it).
pub(crate) fn stop(st: &mut AppState, id: GameId) {
    if fake(st).is_some_and(|f| f.id == id) {
        set_fake(None);
        return;
    }
    if st.switch_pending() == Some(id) {
        st.cancel_switch();
    } else if st.no_launch {
        // Screenshot runs never signal anything (a game they picked up may be a real one).
        log::warn!("screenshot run: not stopping game {id}");
    } else {
        st.launcher.stop_game(id);
    }
}

/// Pause game is offered for `id`: turned on in Settings, and the game is seen running (not
/// still starting, and not closing since the player stopped it).
pub(crate) fn pause_offered(st: &AppState, id: GameId) -> bool {
    st.config.controller.pause_game
        && (st.launcher.is_started(id) || fake(st).is_some_and(|f| f.id == id && f.kind.playing()))
        && !starting(st, id)
        && !st.launcher.stop_asked(id)
}

/// The game the library marks as running: the launcher's latest, or in a screenshot run the
/// faked running or paused one.
pub(crate) fn running_game(st: &AppState) -> Option<GameId> {
    st.running_game().or_else(|| fake(st).filter(|f| f.kind.playing()).map(|f| f.id))
}

/// `id` is paused (Pause game).
pub(crate) fn is_paused(st: &AppState, id: GameId) -> bool {
    match fake(st) {
        Some(f) if f.id == id => f.kind == FakeKind::Paused,
        _ => st.launcher.is_paused(id),
    }
}

/// Paused games other than `id` (with "Allow several", or a game picked up while another was
/// paused): the UIs offer to resume each, as the menu and the status bar act on `id`.
pub(crate) fn paused_others(st: &AppState, id: GameId) -> Vec<GameId> {
    st.launcher.active_games().iter().copied().filter(|&g| g != id && st.launcher.is_paused(g)).collect()
}

/// How long `id` has been paused this session in all: its session time leaves that out.
pub(crate) fn paused_for(st: &AppState, id: GameId) -> std::time::Duration {
    st.launcher.paused_for(id)
}

/// Pause (`pause`) or continue `id`. A screenshot run only switches its fake.
pub(crate) fn set_paused(st: &mut AppState, id: GameId, pause: bool) -> Result<(), crate::launch::pause::PauseError> {
    if fake(st).is_some_and(|f| f.id == id && f.kind.playing()) {
        set_fake(Some(Fake {
            id,
            kind: if pause { FakeKind::Paused } else { FakeKind::Running },
            step: None,
            heroic: None,
        }));
        return Ok(());
    }
    if st.no_launch {
        // Screenshot runs never signal anything (a game they picked up may be a real one).
        log::warn!("screenshot run: not pausing game {id}");
        return Ok(());
    }
    if pause { st.launcher.pause_game(id) } else { st.launcher.resume_game(id) }
}

fn name(st: &AppState, id: GameId) -> String {
    st.library.get(id).map(|g| g.display_name().to_string()).unwrap_or_else(|| "the game".into())
}

// ----- screenshot fakes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FakeKind {
    Starting,
    Switch,
    /// The "quit while a game runs?" prompt, `id` being the game.
    Close,
    /// The game runs (`resume-missed` / `resume-gone`: the in-game menu's message that Resume
    /// found none of its windows, or none of its processes either).
    Running,
    /// `id` runs and is paused (`paused`).
    Paused,
}

impl FakeKind {
    /// The game counts as launching or running.
    fn runs(self) -> bool {
        matches!(self, FakeKind::Starting | FakeKind::Running | FakeKind::Paused)
    }

    /// The game counts as seen running.
    fn playing(self) -> bool {
        matches!(self, FakeKind::Running | FakeKind::Paused)
    }
}

#[derive(Clone, Copy, Debug)]
struct Fake {
    id: GameId,
    kind: FakeKind,
    /// `starting-setup` / `starting-shaders` …: what Steam does for the game meanwhile.
    step: Option<crate::launch::SteamStep>,
    /// `starting-heroic` / `starting-heroic-asks`: Heroic's window meanwhile.
    heroic: Option<HeroicWindow>,
}

static FAKE: Mutex<Option<Fake>> = Mutex::new(None);

/// Tests that use the fake hold this: it is one for the whole process (tests run in parallel).
#[cfg(test)]
pub(crate) static FAKE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn fake(st: &AppState) -> Option<Fake> {
    if !st.no_launch {
        return None;
    }
    FAKE.lock().ok().and_then(|f| *f)
}

fn set_fake(f: Option<Fake>) {
    if let Ok(mut g) = FAKE.lock() {
        *g = f;
    }
}

/// Screenshot runs only: show `kind` for game `id` (`starting` / `switch` / `close`;
/// `starting-closing` / `starting-updating` / `starting-setup` / `starting-download` / `starting-shaders` / `starting-asks` /
/// `starting-launching`: Steam still closing, updating itself, getting the game ready, downloading for it, processing its
/// shaders with Steam's progress, asking the player, starting it; `starting-heroic` / `starting-heroic-asks`:
/// through a Heroic whose window is kept closed, then opened as the game didn't come; `running` (or `playing`) /
/// `paused`: the game runs, paused for `paused`; `resume-missed` / `resume-gone`: the game runs,
/// and the controller UI shows Resume's message). Returns false for another `what` or a run that
/// could launch.
pub(crate) fn debug_fake(st: &AppState, id: GameId, what: &str) -> bool {
    use crate::launch::SteamStep;
    let heroic = match what {
        "starting-heroic" => Some(HeroicWindow::Closed),
        "starting-heroic-asks" => Some(HeroicWindow::NeedsYou),
        _ => None,
    };
    let (kind, step) = match what {
        "starting" | "starting-heroic" | "starting-heroic-asks" => (FakeKind::Starting, None),
        "starting-closing" => (FakeKind::Starting, Some(SteamStep::Closing)),
        "starting-updating" => (FakeKind::Starting, Some(SteamStep::Updating)),
        "starting-setup" => (FakeKind::Starting, Some(SteamStep::Setup)),
        "starting-shaders" => (FakeKind::Starting, Some(SteamStep::Shaders(Some(34)))),
        "starting-download" => (FakeKind::Starting, Some(SteamStep::Downloading)),
        "starting-asks" => (FakeKind::Starting, Some(SteamStep::Asks(crate::launch::SteamAsk::Licence))),
        "starting-launching" => (FakeKind::Starting, Some(SteamStep::Launching)),
        "switch" => (FakeKind::Switch, None),
        "close" => (FakeKind::Close, None),
        "running" | "playing" | "resume-missed" | "resume-gone" => (FakeKind::Running, None),
        "paused" => (FakeKind::Paused, None),
        _ => return false,
    };
    if !st.no_launch {
        return false;
    }
    set_fake(Some(Fake { id, kind, step, heroic }));
    true
}
