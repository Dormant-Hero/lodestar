//! Top-level application state (`AppState`): the library, background scans, mode switching and
//! notifications. The window that draws it frame by frame is `App` (app/window.rs).
//!
//! CONTRACT for UI code (`ui::desktop`, `ui::controller`): read `st.library`, `st.config`,
//! `st.images`, themes; act only through the `AppState` methods below (they keep the DB, the
//! in-memory library and the config file in sync). Never block the UI thread.

use crate::config::{Config, Paths, StartMode};
use crate::db::Db;
use crate::images::ImageCache;
use crate::input::{self, InputHub, Nav};
use crate::launch::{LaunchEvent, Launcher, ResolvedKind};
use crate::library::Library;
use crate::metadata::MetadataFetcher;
use crate::model::*;
use crate::scan::{self, ScanContext, ScanReport};
use crate::theme::fonts::FontRegistry;
use crate::theme::parts::Part;
use crate::theme::{Theme, ThemeManager};
use crate::ui::{controller::ControllerUi, desktop::DesktopUi};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::launch::play::records_own_playtime;

// The window (eframe's `App`) in its own file; AppState stays here.
mod window;
pub use window::App;
pub(crate) use window::is_wayland;
#[cfg(test)]
use window::{desktop_key_frames, desktop_pad_log, focus_left_for_game, just_ended, mode_key, toast_width};

/// See `AppState::rescan_at`.
const STEAM_FOLLOWUP_RESCAN: Duration = Duration::from_secs(20);
/// See `AppState::history_reload_at`: time for the other Lodestar to write the session.
const HISTORY_RELOAD_AFTER_FOREIGN: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Desktop,
    Controller,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
    /// A button on the toast (desktop mode).
    pub action: Option<ToastAction>,
}

/// What a toast's button does (`AppState::toast_action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// Lodestar's own update: "What's new" / Restart now (update_app.rs).
    Update,
    /// "Back up all" finished: Show opens the Save backups page (saves_app.rs).
    SaveBackups,
    /// A store app's set-up came to nothing: Show leads to its row, which says why
    /// (stores_app/set_up.rs).
    StoreApps,
}

#[derive(Clone, Debug, Default)]
pub struct ScanStatus {
    pub running: bool,
    pub last: Option<ScanSummary>,
    /// The built-in libraries are done (their counts are in `last`); library add-ons still run.
    pub addons_pending: bool,
    /// Every game id (shown or excluded) when the running scan started: what is "new" after it
    /// (a partial reload before ScanDone must not hide the built-in libraries' new games).
    pub(crate) known_before: Option<std::collections::HashSet<GameId>>,
    /// The art folder was tidied this session (`art::tidy`, before the first scan writes).
    pub(crate) art_tidied: bool,
}

impl ScanStatus {
    /// Is `source` still being scanned?
    pub fn scanning(&self, source: Source) -> bool {
        self.running && (!self.addons_pending || source == Source::Addon)
    }
}

#[derive(Clone, Debug)]
pub struct ScanSummary {
    pub total: usize,
    pub added: usize,
    pub per_source: Vec<(Source, usize, Option<String>)>,
    /// Libraries whose games another library listed as well, and those libraries
    /// (`SourceReport::elsewhere`: Lutris's Steam games are Steam's).
    pub elsewhere: Vec<(Source, Vec<Source>)>,
    /// Parts of libraries that failed while the rest scanned (Epic's own launcher).
    pub part_errors: Vec<crate::scan::PartError>,
    pub elapsed: Duration,
}

#[allow(clippy::enum_variant_names)] // all scan messages (the theme-import one moved to Add-ons)
enum BgMsg {
    /// The merge is committed; the UI reloads from its own connection (a snapshot loaded on the
    /// scan thread would undo UI edits made while it was in flight).
    ScanDone {
        report: ScanReport,
        added: usize,
        /// A rescan of some libraries only (the others weren't scanned).
        only: Option<Vec<Source>>,
    },
    /// The built-in scanners' games are merged; library add-ons (which may take up to their
    /// timeout) are still running. The UI reloads so new games show without waiting for them.
    ScanPartial {
        per_source: Vec<(Source, usize, Option<String>)>,
        elsewhere: Vec<(Source, Vec<Source>)>,
        part_errors: Vec<crate::scan::PartError>,
        total: usize,
        elapsed: Duration,
    },
    ScanFailed(String),
    /// One of an add-on's menu items answered (`addons::actions`).
    AddonAction(crate::addons::actions::Done),
}

/// Options from the command line.
#[derive(Clone, Debug, Default)]
pub struct LaunchOptions {
    pub force_mode: Option<Mode>,
    /// Save a PNG of the window after the UI settles, then exit.
    pub screenshot: Option<PathBuf>,
    /// Frames to wait (after images settle) before taking the screenshot.
    pub screenshot_frames: u32,
    /// Keys to inject (controller-mode navigation) before the screenshot, e.g. "down,down,accept".
    pub inject: Vec<Nav>,
    pub no_scan: bool,
    /// Command-line override: never go fullscreen this session (not saved to config).
    pub windowed: bool,
    /// Command-line override: never minimise on launch this session (not saved to config).
    pub no_minimize: bool,
    /// `--tray`: start hidden in the system tray.
    pub in_tray: bool,
}

/// A screen controller mode asks desktop mode to open (`AppState::desktop_open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopOpen {
    /// Add videos.
    AddVideos,
    /// Add videos, with ES-DE's videos already listed.
    ReviewFoundVideos,
    /// Add music.
    AddMusic,
    /// The gamer card's page with "Look and icons" open.
    GamerCardLook,
}

pub struct AppState {
    pub paths: Paths,
    pub config: Config,
    pub db: Db,
    pub library: Library,
    pub images: ImageCache,
    pub launcher: Launcher,
    pub input: InputHub,
    /// The pad, or the keyboard and mouse, whichever was used last (for keyboard prompts).
    pub last_device: input::device::LastDevice,
    pub metadata: MetadataFetcher,
    /// Achievements on game pages (worker + answers so far).
    pub achievements: crate::achievements::Hub,
    /// Screenshot runs: the library generation the made-up counts were made for.
    achievements_fake_for: Option<u64>,
    /// The gamer card's numbers, worked out when its records change (ui/gamer_card.rs).
    pub card_cache: crate::ui::gamer_card::CardCache,
    /// The gamer card generation the level-up toast last looked at.
    card_level_checked: u64,
    /// The library's counts were handed to the theme bindings at least once.
    achievements_published: bool,
    /// Artwork search / download service (see art.rs) and the UI-facing state it feeds.
    pub art: crate::art::ArtService,
    pub art_state: crate::art_app::ArtState,
    /// The games' own videos being brought in (video_app.rs).
    pub videos: crate::video_app::VideoImports,
    /// Automatic artwork for games without any after a scan (art_app.rs).
    pub auto_art: crate::art_app::AutoArt,
    /// IGDB-only background lookups of games looked up before IGDB was set up.
    pub igdb_backfill: crate::metadata::backfill::Backfill<u64>,
    /// IGDB time-to-beat lookups of games looked up before without one (`queue_time_to_beat`).
    pub ttb_backfill: crate::metadata::backfill::Backfill<u64>,
    /// Wikipedia descriptions for games looked up before (metadata/wikipedia.rs).
    pub wiki_backfill: crate::metadata::backfill::Backfill<bool>,
    /// Exact-title matching switched on after games were looked up (`queue_title_backfill`).
    pub title_backfill: crate::metadata::backfill::Backfill<()>,
    /// Steam games asked for their store clip (store clips on, video_app.rs).
    pub clip_backfill: crate::metadata::backfill::Backfill<()>,
    /// Rich descriptions asked for this session and arrived (`AppState::rich_description`).
    pub rich: crate::metadata::RichDescriptions,
    /// Lookups the user asked for (Download metadata…) and their answers (metadata/lookup_app.rs).
    pub lookups: crate::metadata::Lookups,
    /// "Scan for games" import checklist (addgame.rs).
    pub import_state: crate::addgame::ImportState,
    /// Hand-added games that a scan has since found too (offer to merge).
    pub merge_suggestions: Vec<crate::addgame::MergeSuggestion>,
    pub themes: ThemeManager,
    pub fonts: FontRegistry,
    pub desktop_theme: Arc<Theme>,
    pub controller_theme: Arc<Theme>,
    /// User themes being loaded off the UI thread (app/themes.rs).
    pub(crate) theme_loads: themes::ThemeLoads,
    pub mode: Mode,
    pub scan: ScanStatus,
    pub toasts: Vec<Toast>,
    ctx: egui::Context,
    bg_tx: Sender<BgMsg>,
    bg_rx: Receiver<BgMsg>,
    pending_mode: Option<Mode>,
    quit: bool,
    /// Window minimised because a game is running.
    minimized_for_game: bool,
    /// When the last game ended: for a moment after, only the Home button reaches Lodestar
    /// (presses meant for the game's exit dialogs must not start it again).
    pub game_ended_at: Option<Instant>,
    /// Bumped when the desktop theme changes so the desktop UI re-applies its style.
    pub style_generation: u64,
    /// Finished scans this session (the first one does not toast "new games").
    scan_count: u32,
    /// A rescan was asked for while one was running (e.g. a Steam game exited mid-scan): run
    /// another one when it finishes, so that request's changes (playtime …) aren't lost.
    rescan_queued: bool,
    /// Session-only overrides from the command line.
    pub force_windowed: bool,
    pub no_minimize: bool,
    /// Scripted screenshot run (`--screenshot`): never start a real game (a stray injected
    /// Accept / Enter on a game would otherwise launch it through Steam).
    pub no_launch: bool,
    /// The window can be un-minimised and focused programmatically. False on Wayland, where
    /// winit ignores both (`set_minimized(false)` and `focus_window()` are no-ops): minimising for
    /// a game there would leave Lodestar minimised after the game exits.
    pub window_restorable: bool,
    /// Per launch this session: last played before it (stored, shown) so a launch that fails at
    /// once can be taken back (`LaunchEvent::Failed`).
    launch_undo: std::collections::HashMap<GameId, (Option<i64>, Option<i64>)>,
    /// A follow-up rescan after a Steam game exited, for a Steam client that writes the session's
    /// playtime to `localconfig.vdf` only some seconds later.
    rescan_at: Option<Instant>,
    /// Games whose launch failed and whose `Exited` (sent right after `Failed`, possibly in a
    /// later poll) is still to come.
    failed_launches: std::collections::HashSet<GameId>,
    /// Games running an action that isn't Play (no playtime for those sessions).
    non_play_sessions: std::collections::HashSet<GameId>,
    /// When each game started this session (unix seconds): its launch, or the moment it was
    /// seen running when that came later (a Steam update first). For its play history.
    session_starts: std::collections::HashMap<GameId, i64>,
    /// Every play session kept (`history.rs`), read with the library.
    pub history: crate::history::History,
    /// When to read the play history again: a game another Lodestar followed (a desktop
    /// shortcut's `--play`) ended, and that one keeps its session.
    pub(crate) history_reload_at: Option<Instant>,
    /// Background work of Edit Game Details (install size …), see edit_app.rs.
    pub(crate) edit_bg: crate::edit_app::EditBg,
    /// External add-ons in `<data_dir>/addons` (addons/mod.rs). `refresh_addons()` re-reads them.
    pub addons: crate::addons::AddonManager,
    /// "<A> is running. Close it and start <B>?" waiting for an answer: (running, new). The UIs
    /// show it as a dialog and answer with `confirm_switch()` / `cancel_switch()` (launch/switch.rs).
    pub switch_prompt: Option<(GameId, GameId)>,
    /// What desktop mode opens when it next shows (controller Settings → Visuals → Add videos).
    pub desktop_open: Option<DesktopOpen>,
    /// The songs added in Add music (Lodestar's own music folder).
    pub own_music: crate::media::music::OwnMusic,
    /// The song Add music is playing, numbered (`media::audio::Wanted::preview`).
    pub music_preview: Option<(u64, PathBuf)>,
    /// Songs being copied into the music folder (`add_songs`), and what the last batch did.
    pub(crate) music_copy: Option<crossbeam_channel::Receiver<crate::media::music::Added>>,
    /// Songs chosen while a batch was being copied: copied next.
    pub(crate) music_queue: Vec<PathBuf>,
    pub music_note: Option<String>,
    /// Where controller mode is, for the songs chosen per place (set by the controller once
    /// the player stays a moment).
    pub music_place: crate::media::music::Place,
    /// One game at a time: a launch waiting for the running game to close (launch/switch.rs).
    pub(crate) switch: crate::launch::switch::SwitchState,
    /// Game options: detected capabilities and the probe (game_options_app.rs).
    pub game_opts: crate::game_options_app::GameOptsState,
    /// Games running while Lodestar comes and goes: adopting them, closing while one plays
    /// (running_app.rs).
    pub(crate) running: crate::running_app::RunningState,
    /// Steam name / owned-games lookups after scans (steam_names_app.rs).
    pub steam_names: crate::steam_names_app::SteamNamesState,
    /// The stores' own apps, watched for new games (stores_app.rs).
    pub(crate) stores: crate::stores_app::StoresState,
    /// Games kept out of the library as not games (exclude_app.rs).
    pub excl: crate::exclude_app::ExclState,
    /// The system tray, hiding the window, later starts of the GUI (tray_app.rs).
    pub(crate) shell: crate::tray_app::ShellState,
    /// The connected screens and placing windows on them (screens_app.rs).
    pub screens: crate::screens_app::ScreensState,
    /// Save backups (saves_app.rs).
    pub saves: crate::saves_app::SavesState,
    /// Sharing between the player's own PCs (sharing_app.rs).
    pub sharing: crate::sharing_app::SharingState,
    /// OptiScaler per game (optiscaler_app.rs).
    pub optiscaler: crate::optiscaler_app::OptiState,
    /// Windows games from itch, before they start with Proton for the first time (itch_app/ask.rs).
    pub itch: crate::itch_app::ask::ItchState,
    /// RomM server: sync, test, downloads (romm_app.rs).
    pub romm: crate::romm_app::RommState,
    /// Lodestar's own updates (update_app.rs).
    pub update: crate::update_app::UpdateState,
    /// The first start's welcome step (welcome_app.rs).
    pub welcome: crate::welcome_app::WelcomeState,
    /// Starting at login (autostart_app.rs).
    pub autostart: crate::autostart_app::AutostartState,
    /// Where keys and passwords are kept (secrets_app.rs).
    pub secrets: crate::secrets_app::SecretsState,
    /// Detailed logging and Save logs (logs_app.rs).
    pub logs: crate::logs_app::LogsState,
    /// The app icon and the menu icon (app_icon_app.rs).
    pub app_icon: crate::app_icon_app::AppIconState,
    /// Lodestar's entry in the app menu (app_menu_app.rs).
    pub app_menu: crate::app_menu_app::AppMenuState,
}

/// After a game ends, only the Home button reaches Lodestar for this long.
const GAME_END_SETTLE: std::time::Duration = std::time::Duration::from_millis(1200);

impl AppState {
    /// The state before the first frame, its workers started. The window and the tests both start
    /// here, so the context is set up the same way for both: the saved interface scale, and
    /// egui's own zoom keys off (ui/desktop/zoom.rs). Automatic art, lookups and the window
    /// options start off; the window turns on what it uses. The message is for a theme in the
    /// config that couldn't be loaded, `mode`'s first.
    pub(crate) fn new(
        ctx: &egui::Context,
        paths: Paths,
        mut config: Config,
        db: Db,
        mode: Mode,
        autostart: crate::autostart_app::AutostartState,
    ) -> (AppState, Option<String>) {
        crate::ui::desktop::zoom::set_up(ctx, config.ui_scale);
        let themes = ThemeManager::new(paths.themes_dir());
        themes::resolve_saved(&themes, &mut config.desktop_theme, &mut config.desktop_theme_id);
        themes::resolve_saved(&themes, &mut config.controller.theme, &mut config.controller.theme_id);
        let (desktop_theme, desktop_problem) =
            themes.load_with_scheme(&config.desktop_theme, config.desktop_color_scheme.as_deref());
        let (controller_theme, controller_problem) =
            themes.load_with_scheme(&config.controller.theme, config.controller.color_scheme.as_deref());
        let problem = if mode == Mode::Controller {
            controller_problem.or(desktop_problem)
        } else {
            desktop_problem.or(controller_problem)
        };
        let (bg_tx, bg_rx) = unbounded();
        let repaint = ctx.clone();
        let theme_loads = themes::ThemeLoads::new(crate::theme::worker::Worker::thread(
            Box::new(crate::theme::load_info),
            Box::new(move || repaint.request_repaint()),
        ));
        let mut addons = crate::addons::AddonManager::new(paths.data_dir.join("addons"));
        let own_music = crate::media::music::OwnMusic::at(&paths.data_dir);
        addons.refresh();
        crate::theme::console_art::draws_on(ctx);
        let mut st = AppState {
            addons,
            images: ImageCache::new(ctx, paths.thumbs_dir()),
            launcher: Launcher::with_log_dir(ctx, paths.cache_dir.join("logs")),
            input: InputHub::new(ctx, &config.controller),
            last_device: input::device::LastDevice::starting(std::env::var("LODESTAR_LAST_INPUT").ok().as_deref()),
            metadata: MetadataFetcher::new(ctx, paths.art_dir(), &config.metadata),
            achievements: crate::achievements::Hub::new(ctx, paths.cache_dir.join("achievements")),
            achievements_fake_for: None,
            card_cache: Default::default(),
            card_level_checked: 0,
            achievements_published: false,
            art: crate::art::ArtService::new(
                ctx,
                paths.art_dir(),
                paths.cache_dir.join("art-thumbs"),
                &config.metadata,
            ),
            art_state: Default::default(),
            videos: Default::default(),
            auto_art: Default::default(),
            igdb_backfill: crate::metadata::backfill::Backfill::new(crate::igdb::BACKFILL_KV, "IGDB"),
            ttb_backfill: crate::metadata::backfill::Backfill::new(crate::igdb::TIME_TO_BEAT_KV, "IGDB time to beat"),
            wiki_backfill: crate::metadata::backfill::Backfill::new(
                crate::metadata::wikipedia::BACKFILL_KV,
                "Wikipedia",
            ),
            title_backfill: crate::metadata::backfill::Backfill::new(crate::metadata::TITLE_BACKFILL_KV, "Steam title"),
            clip_backfill: crate::metadata::backfill::Backfill::new(crate::metadata::CLIP_BACKFILL_KV, "Store clips")
                .for_every_game(),
            rich: Default::default(),
            lookups: Default::default(),
            import_state: Default::default(),
            merge_suggestions: vec![],
            library: Library::default(),
            excl: Default::default(),
            fonts: FontRegistry::new(),
            themes,
            desktop_theme,
            controller_theme,
            theme_loads,
            mode,
            scan: ScanStatus::default(),
            toasts: vec![],
            ctx: ctx.clone(),
            bg_tx,
            bg_rx,
            pending_mode: None,
            quit: false,
            minimized_for_game: false,
            game_ended_at: None,
            style_generation: 1,
            scan_count: 0,
            rescan_queued: false,
            force_windowed: false,
            no_minimize: false,
            no_launch: false,
            window_restorable: false,
            launch_undo: Default::default(),
            rescan_at: None,
            failed_launches: Default::default(),
            non_play_sessions: Default::default(),
            session_starts: Default::default(),
            history: Default::default(),
            history_reload_at: None,
            edit_bg: Default::default(),
            steam_names: Default::default(),
            stores: Default::default(),
            switch_prompt: None,
            desktop_open: None,
            own_music,
            music_preview: None,
            music_copy: None,
            music_queue: Vec::new(),
            music_note: None,
            music_place: Default::default(),
            switch: Default::default(),
            game_opts: Default::default(),
            running: Default::default(),
            shell: Default::default(),
            screens: Default::default(),
            saves: Default::default(),
            sharing: Default::default(),
            optiscaler: Default::default(),
            itch: Default::default(),
            romm: Default::default(),
            update: Default::default(),
            welcome: Default::default(),
            autostart,
            secrets: Default::default(),
            logs: Default::default(),
            app_menu: crate::app_menu_app::AppMenuState::new(&paths.home),
            app_icon: crate::app_icon_app::AppIconState::new(
                crate::icon::menu::user_hicolor(&paths.home),
                !cfg!(test) && std::env::var_os("LODESTAR_HOME").is_some(),
            ),
            paths,
            config,
            db,
        };
        st.rich_prune();
        (st, problem)
    }

    // ----- game actions -----

    /// Play: the game's Play action when it has one, else its own launch.
    pub fn launch(&mut self, id: GameId) {
        self.switch.forget_choices();
        self.start_game(id, None);
    }

    /// Play ▾ → Play in a window (emulated games): Play, with the emulator's windowed command.
    pub fn launch_windowed(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let Some(spec) = g.emu.as_ref().and_then(|e| crate::emulation::registry::spec_windowed(g, e)) else {
            let why = crate::emulation::registry::missing_reason(g).unwrap_or_else(|| "Not an emulated game".into());
            self.notify_error(why);
            return;
        };
        // Remembered in case another game has to close first (launch/switch.rs starts it later).
        self.switch.windowed = Some(id);
        self.switch.play_with = None;
        self.switch.play_choice = None;
        self.start_game_as(id, None, Some(spec));
    }

    /// Start a game (`action` None = Play) or one of its actions (`edits.actions[i]`). Play
    /// launches (also an action marked as the Play action) count as plays: play count, last
    /// played, playtime, scripts, completion → Playing (`config.auto_playing`). Other actions
    /// (a settings tool, a benchmark …) only run, tracked per their tracking mode.
    pub(crate) fn start_game(&mut self, id: GameId, action: Option<usize>) {
        // A Play in a window that waited for another game to close stays in a window.
        let windowed = (action.is_none() && self.switch.windowed == Some(id))
            .then(|| self.library.get(id))
            .flatten()
            .and_then(|g| g.emu.as_ref().and_then(|e| crate::emulation::registry::spec_windowed(g, e)));
        self.start_game_as(id, action, windowed);
    }

    /// `start_game` with the game's command replaced by `spec` (Play in a window).
    pub(crate) fn start_game_as(&mut self, id: GameId, action: Option<usize>, spec: Option<LaunchSpec>) {
        let Some(mut game) = self.library.get(id).cloned() else { return };
        // Play ▾ → Play with ▸ <emulator>: this Play uses that emulator and profile.
        let play_with = self.switch.play_with.clone().filter(|(g, _, _)| *g == id && action.is_none());
        if let Some((_, emu, profile)) = &play_with {
            crate::emulation::options::with_choice(&mut game, emu, profile);
        }
        // "Choose what to play": the line picked, else the one remembered ("Always use this").
        if action.is_none() {
            crate::emu_app::apply_play_choice(
                &mut game,
                self.switch.play_choice.as_ref().filter(|(g, _)| *g == id).map(|(_, c)| c),
            );
        }
        let given = spec.clone();
        if let Some(spec) = spec {
            // The given command, not the one the emulation registry would build.
            game.launch = Some(spec);
            game.emu = None;
        }
        let act = match action {
            Some(i) => match game.edits.actions.get(i) {
                Some(a) => Some(a),
                None => return,
            },
            None => game.play_action(),
        };
        let play = act.is_none_or(|a| a.play);
        let what = match act.filter(|_| !play) {
            Some(a) if !a.name.trim().is_empty() => format!("{} ({})", game.display_name(), a.name.trim()),
            _ => game.display_name().to_string(),
        };
        if !self.saves_gate(id, action) {
            return;
        }
        // What is asked below was answered: the start only waited for its saves.
        let passed = self.sharing.before_play.passed(id);
        // OptiScaler's files changed since they were put in place: ask before starting
        // (screenshot runs too: it starts nothing).
        if play && !passed && !self.opti_launch_gate(id) {
            return;
        }
        // A Windows game from itch, for the first time with Proton: its saves so far are the itch app's.
        let itch = play && !passed && action.is_none() && game.play_action().is_none();
        if itch && !self.itch_launch_gate(id) {
            return;
        }
        if self.no_launch {
            // (The question is asked all the same: nothing starts.)
            if play && !passed && !self.newer_saves_gate(id, action, given) {
                return;
            }
            log::warn!("screenshot run: not launching {what}");
            self.notify(format!("Launch skipped (screenshot run): {what}"));
            return;
        }
        // Another game Lodestar launched still runs: ask / close it first / allow several.
        if !passed && !self.one_game_gate(id, action) {
            return;
        }
        // Another PC of the player's may have newer saves of it.
        if play && !passed && !self.newer_saves_gate(id, action, given) {
            return;
        }
        // Same game, a second Play (double click, A pressed twice).
        if self.launcher.active_games().contains(&id)
            && let Some(what) = crate::launch::second_play(
                self.launcher.is_started(id),
                self.launcher.is_waiting(id),
                self.launcher.launched_via(id),
            )
        {
            self.switch.forget_choices();
            self.notify(format!("{} {what}", game.display_name()));
            return;
        }
        // (Asked again: one may have begun just now.)
        self.no_restores_from_now(id);
        if play && !self.starts_with_these_saves(id, action) || !self.saves_gate(id, action) {
            return;
        }
        self.switch.forget_choices();
        // Right after startup the capability probe may still run: wait for it (bounded), or
        // Gamescope / MangoHud / GameMode would be dropped as "not installed".
        self.ensure_game_options_probed();
        let resolved = match action {
            Some(i) => crate::launch::resolve_action(&game, i),
            None => crate::launch::resolve(&game),
        };
        let mut plan = crate::launch::LaunchPlan::for_game(&game, act, &self.config.scripts, play);
        // Cloud games opening in a browser tab / an app or browser already open: not followed.
        let cloud_note = if play { crate::cloud::launch_note(&game, act, &mut plan) } else { None };
        let picks_screen = resolved.as_ref().is_ok_and(|r| crate::screens::user_picks_output(&r.program, &r.args));
        match resolved.and_then(|r| self.launcher.launch_planned(id, game.display_name(), &r, &plan)) {
            Ok(()) => {
                self.itch_started(&game, action.is_some() || game.play_action().is_some());
                // The game's screen and the covers while playing: Play only, not a game's
                // other actions (a settings tool, a mod manager).
                if play {
                    self.screens_game_launched(id, picks_screen);
                }
                if !play {
                    self.non_play_sessions.insert(id);
                    self.session_starts.remove(&id);
                    self.launch_undo.remove(&id);
                    self.notify(format!("Starting {what}"));
                    return;
                }
                self.non_play_sessions.remove(&id);
                let now = now_unix();
                self.session_starts.insert(id, now);
                self.learn_before_play(id, now);
                match self.db.record_launch(id, now) {
                    Ok(prev) => {
                        self.launch_undo.insert(id, (prev, game.last_played));
                        self.failed_launches.remove(&id);
                    }
                    Err(e) => log::warn!("record_launch: {e:#}"),
                }
                self.library.update(id, |g| {
                    g.play_count += 1;
                    g.last_played = Some(now);
                });
                // From the library's game: `game` may carry Play with's one-time choice.
                let auto = self.library.get(id).and_then(|g| crate::launch::play::auto_playing_edits(g, &self.config));
                if let Some(e) = auto {
                    self.set_edits(id, e);
                }
                let note = cloud_note.or_else(|| crate::itch_app::ask::back_with_app(&game));
                self.notify(note.unwrap_or_else(|| format!("Starting {what}")));
            }
            Err(e) => self.notify_error(format!("Couldn't start {what}: {e:#}")),
        }
    }

    pub fn running_game(&self) -> Option<GameId> {
        self.launcher.running()
    }

    pub fn toggle_favorite(&mut self, id: GameId) {
        let Some(v) = self.library.get(id).map(|g| !g.favorite) else { return };
        if self.db.set_favorite(id, v).is_ok() {
            self.library.update(id, |g| g.favorite = v);
        }
    }

    pub fn set_hidden(&mut self, id: GameId, hidden: bool) {
        if self.db.set_hidden(id, hidden).is_ok() {
            self.library.update(id, |g| g.hidden = hidden);
        }
    }

    pub fn rename(&mut self, id: GameId, name: Option<String>) {
        let name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if self.db.set_user_name(id, name.as_deref()).is_ok() {
            self.library.update(id, |g| {
                g.sort_name = sort_key(name.as_deref().unwrap_or(&g.name));
                g.user_name = name;
            });
        }
    }

    pub fn set_tags(&mut self, id: GameId, tags: Vec<String>) {
        // Trimmed, no empties, no duplicates that differ only in case ("RPG", "rpg").
        let tags = crate::library::normalize_tags(tags);
        if self.db.set_tags(id, &tags).is_ok() {
            self.library.update(id, |g| g.tags = tags);
        }
    }

    /// Set or clear (None = follow Steam / the source) the user's controller-support setting.
    pub fn set_controller_override(&mut self, id: GameId, v: Option<ControllerSupport>) {
        match self.db.set_controller_override(id, v) {
            Ok(()) => self.library.update(id, |g| g.controller_override = v),
            Err(e) => self.notify_error(format!("Couldn't save controller support: {e:#}")),
        }
    }

    /// Set or clear the user's launch override for a game.
    pub fn set_launch_override(&mut self, id: GameId, o: Option<LaunchOverride>) {
        let o = o.filter(|o| !o.is_empty());
        match self.db.set_launch_override(id, o.as_ref()) {
            Ok(()) => self.library.update(id, |g| g.launch_override = o),
            Err(e) => self.notify_error(format!("Couldn't save launch options: {e:#}")),
        }
    }

    #[cfg(test)]
    pub fn add_manual_game(&mut self, name: &str, launch: LaunchSpec, art: Art) {
        match self.db.add_manual(name, launch, art) {
            Ok(_) => self.reload_library(),
            Err(e) => self.notify_error(format!("Couldn't add game: {e:#}")),
        }
    }

    /// Remove a game from the library. A game added by hand is deleted. A scanned game would
    /// come straight back with the next scan, so it is hidden instead: scans never unhide a game,
    /// and its favourite/tags/playtime are kept. It reappears under "Show hidden", where
    /// `restore_game` (or `set_hidden(id, false)`) brings it back.
    pub fn remove_game(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let name = g.display_name().to_string();
        if g.source == Source::Manual {
            // Its row is its only way back to OptiScaler's record: once gone, nothing in Lodestar
            // could take OptiScaler out of the game's folder again.
            if crate::optiscaler::has_record(&self.paths.data_dir, id) {
                self.notify_error(format!(
                    "Turn OptiScaler off for {name} first (on its OptiScaler page): Lodestar put files in its folder."
                ));
                return;
            }
            crate::library::user::replace_game(&self.db, id, None);
            match self.db.delete(id) {
                Ok(()) => self.reload_library(),
                Err(e) => self.notify_error(format!("Couldn't remove {name}: {e:#}")),
            }
            return;
        }
        match self.db.set_hidden(id, true) {
            Ok(()) => {
                self.library.update(id, |g| g.hidden = true);
                self.notify(format!("Removed {name} (it stays out on rescans; Show hidden games to restore it)"));
            }
            Err(e) => self.notify_error(format!("Couldn't remove {name}: {e:#}")),
        }
    }

    /// Undo `remove_game` for a scanned game (it was hidden).
    pub fn restore_game(&mut self, id: GameId) {
        self.set_hidden(id, false);
    }

    // ----- library -----

    pub fn rescan(&mut self) {
        self.rescan_only(None);
    }

    /// Rescan the libraries on this computer, without RomM and add-ons (they go online or run
    /// other programs): the Steam name lookup found names. All of them, not just Steam: a
    /// shortcut (Steam's or a menu entry) into Faugus, Heroic or Lutris is only recognised as
    /// that game while that library is scanned too; without it the shortcut became a second copy.
    pub(crate) fn rescan_local_libraries(&mut self) {
        let local = Source::ALL
            .iter()
            .copied()
            .filter(|s| !matches!(s, Source::Romm | Source::Addon | Source::Paired))
            .collect();
        self.rescan_only(Some(local));
    }

    fn rescan_only(&mut self, only: Option<Vec<Source>>) {
        if only.is_none() {
            self.romm_on_rescan();
        }
        if self.scan.running {
            self.rescan_queued = true;
            return;
        }
        self.scan.running = true;
        self.watch_stores();
        self.scan.known_before = Some(self.known_games());
        let tx = self.bg_tx.clone();
        let ctx = self.ctx.clone();
        let db_path = self.paths.db_file();
        let tidy_art = (!std::mem::replace(&mut self.scan.art_tidied, true)).then(|| self.paths.art_dir());
        let mut scan_ctx = ScanContext::from_config(&self.config);
        if let Some(keep) = &only {
            for s in Source::ALL.iter().filter(|s| !keep.contains(s)) {
                if !scan_ctx.config.disabled_sources.iter().any(|k| k == s.key()) {
                    scan_ctx.config.disabled_sources.push(s.key().to_string());
                }
            }
        }
        std::thread::Builder::new()
            .name("scan".into())
            .spawn(move || {
                let msg = (|| -> anyhow::Result<BgMsg> {
                    let mut db = Db::open(&db_path)?;
                    if let Some(art_dir) = &tidy_art {
                        match crate::art::tidy::run(&db, art_dir) {
                            Ok(t) if t != Default::default() => log::info!(
                                "art: removed {} folders of games that are gone, fetching art again for {} games",
                                t.folders_removed,
                                t.games_refetched
                            ),
                            Ok(_) => {}
                            Err(e) => log::warn!("art clean-up: {e:#}"),
                        }
                    }
                    let (report, stats) = scan_into_library(&mut db, &scan_ctx, |report| {
                        let _ = tx.send(BgMsg::ScanPartial {
                            per_source: report.per_source.iter().map(|(s, r)| (*s, r.found, r.error.clone())).collect(),
                            elsewhere: elsewhere(report),
                            part_errors: report.part_errors.clone(),
                            total: report.total(),
                            elapsed: report.elapsed,
                        });
                        ctx.request_repaint();
                    })?;
                    log::info!(
                        "scan: {} games from {} sources in {:?} ({stats:?}, {} duplicates dropped)",
                        report.games.len(),
                        report.ok_sources.len(),
                        report.elapsed,
                        report.duplicates_dropped
                    );
                    Ok(BgMsg::ScanDone { report, added: stats.added, only })
                })()
                .unwrap_or_else(|e| BgMsg::ScanFailed(format!("{e:#}")));
                let _ = tx.send(msg);
                ctx.request_repaint();
            })
            .ok();
    }

    /// A play session of `id` ended after `secs` of play: keep it in the play history. Steam
    /// games started through the Steam client too (Steam counts their playtime, Lodestar keeps
    /// when they were played). `launched`: when this run started it (`session_starts`).
    fn record_session(&mut self, id: GameId, secs: u64, launched: Option<i64>) -> i64 {
        let started = self
            .launcher
            .adopted_start(id)
            .map(|s| s.unix)
            .or(launched)
            .unwrap_or_else(|| now_unix() - secs.min(i64::MAX as u64) as i64);
        let ended =
            if self.launcher.stop_asked(id) { crate::history::Ended::Stopped } else { crate::history::Ended::Closed };
        let s = crate::history::Session { game: id, started, secs, ended };
        match self.db.add_session(&s) {
            Ok(true) => self.history.push(s),
            // Another Lodestar kept this play already: show its session.
            Ok(false) => self.history_reload_at = Some(Instant::now()),
            Err(e) => log::warn!("keeping the play session of game {id}: {e:#}"),
        }
        started
    }

    pub(crate) fn reload_library(&mut self) {
        match self.db.load_all() {
            Ok(games) => self.set_games(games),
            Err(e) => return self.notify_error(format!("Couldn't read library: {e:#}")),
        }
        self.copied_are_found();
    }

    // ----- modes, themes, config -----

    pub fn switch_mode(&mut self, mode: Mode) {
        self.pending_mode = Some(mode);
        self.ctx.request_repaint();
    }

    /// Quit Lodestar (the menu's Quit: always quits, also while a game runs).
    pub fn quit(&mut self) {
        self.quit = true;
        self.ctx.request_repaint();
    }

    /// A library scan or a theme read is still running: a screenshot run waits for it before
    /// its shot.
    pub(crate) fn screenshot_waits(&self) -> bool {
        self.scan.running || self.theme_loads_pending()
    }

    /// `quit()` was asked for.
    pub(crate) fn quitting(&self) -> bool {
        self.quit
    }

    pub fn save_config(&mut self) {
        self.saves_limits_changed();
        self.apply_launcher_settings();
        self.apply_tray_setting();
        self.publish_game_option_defaults();
        self.input.set_config(&self.config.controller);
        self.metadata.set_config(&self.config.metadata);
        self.metadata.set_addons(&self.addons, &self.config.addons);
        self.art.set_config(&self.config.metadata);
        self.rich_prune();
        self.queue_igdb_backfill();
        self.queue_time_to_beat();
        self.queue_wikipedia_backfill();
        self.queue_title_backfill();
        self.store_clips_switched();
        self.queue_store_clips();
        if !self.config.art.auto_fill {
            self.stop_auto_art();
        }
        self.forget_typed_lost_keys();
        if let Err(e) = self.config.save(&self.paths.config_file()) {
            self.notify_error(format!("Couldn't save settings: {e:#}"));
        }
        self.store_secrets();
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false);
    }

    pub fn notify_error(&mut self, text: impl Into<String>) {
        let t = text.into();
        log::warn!("{t}");
        self.push_toast(t, true);
    }

    /// An error notice that isn't written to the log: its text may name a file in a folder from
    /// the player's settings (a save backup's error). Log what happened without it.
    pub(crate) fn notify_error_unlogged(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true);
    }

    /// A notice that stays up longer (10 s), for one the user may only see a little later.
    pub(crate) fn notify_long(&mut self, text: impl Into<String>) {
        self.push_toast_for(text.into(), false, Duration::from_secs(10));
    }

    fn push_toast(&mut self, text: String, error: bool) {
        self.push_toast_for(text, error, Duration::from_secs(if error { 6 } else { 3 }));
    }

    fn push_toast_for(&mut self, text: String, error: bool, shown: Duration) {
        self.toasts.push(Toast { text, error, until: Instant::now() + shown, action: None });
        self.trim_toasts();
    }

    /// A toast with a button (`action`), shown for `shown`.
    pub(crate) fn push_toast_with(&mut self, text: String, action: Option<ToastAction>, shown: Duration) {
        self.toasts.push(Toast { text, error: false, until: Instant::now() + shown, action });
        self.trim_toasts();
    }

    /// An error notice with a button (desktop mode).
    pub(crate) fn notify_error_with(&mut self, text: String, action: ToastAction) {
        log::warn!("{text}");
        let until = Instant::now() + Duration::from_secs(12);
        self.toasts.push(Toast { text, error: true, until, action: Some(action) });
        self.trim_toasts();
    }

    fn trim_toasts(&mut self) {
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        self.ctx.request_repaint();
    }

    pub fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// Launcher hygiene from the settings; never in screenshot runs (nothing is minimised or
    /// closed there).
    fn apply_launcher_settings(&mut self) {
        let cfg = if self.no_launch {
            crate::launch::hygiene::HygieneConfig::default()
        } else {
            crate::launch::hygiene::HygieneConfig::from_settings(&self.config.launchers)
        };
        self.launcher.set_hygiene(cfg);
    }

    /// Controller mode should be fullscreen (config, unless `--windowed`/screenshot this session).
    pub fn wants_fullscreen(&self) -> bool {
        self.config.controller.fullscreen && !self.force_windowed
    }

    /// This frame's input, for the hints that follow the device in use: `pad`, a pad button
    /// went down (the menu button too; pad presses count whatever the safety gate then does
    /// with them, the pad was in the hand). A scripted screenshot run ignores real pads. `i`:
    /// what egui saw, read before `keyboard_nav` takes the mapped keys out of it.
    pub fn note_input(&mut self, pad: bool, scripted: bool, i: &egui::InputState) {
        self.last_device.frame(pad && !scripted, input::device::keyboard_or_mouse_used(i));
    }

    /// Button prompts to draw: the pad's (`pad_prompts`), or the keys while the keyboard or
    /// mouse is in use and the setting asks for them.
    pub fn prompts(&self) -> input::Prompts {
        let keyboard =
            self.config.controller.prompts_follow_input && self.last_device.device() == input::device::Device::Keyboard;
        if keyboard { input::Prompts::new(input::ButtonStyle::Keyboard, false) } else { self.pad_prompts() }
    }

    /// The pad's button prompts: the manual choice, else the style of the pad used last
    /// (`LODESTAR_FAKE_PAD` stands in for it; screenshot runs never look at real pads). The
    /// theme creator's preview always shows these: a controller theme is designed for the pad.
    pub fn pad_prompts(&self) -> input::Prompts {
        let c = &self.config.controller;
        input::Prompts::new(c.button_prompts.resolve(|| self.detected_button_style()), c.swap_ab)
    }

    /// Style of the pad in use, as Automatic would pick it (None: no pad, or a screenshot run).
    pub fn detected_button_style(&self) -> Option<input::ButtonStyle> {
        static FAKE: std::sync::OnceLock<Option<input::ButtonStyle>> = std::sync::OnceLock::new();
        let fake = *FAKE
            .get_or_init(|| std::env::var("LODESTAR_FAKE_PAD").ok().and_then(|v| input::style::fake_pad_style(&v)));
        fake.or_else(|| (!self.no_launch).then(|| self.input.pad_style()).flatten())
    }

    // ----- per-frame plumbing -----

    /// Where a worker thread hands an add-on menu item's answer to this app (`addons::actions`).
    pub(crate) fn addon_action_sender(&self) -> impl Fn(crate::addons::actions::Done) + Send + 'static {
        let tx = self.bg_tx.clone();
        let ctx = self.ctx.clone();
        move |done| {
            let _ = tx.send(BgMsg::AddonAction(done));
            ctx.request_repaint();
        }
    }

    fn poll_background(&mut self) {
        if crate::theme::identities::take_away_notice(self.themes.themes_dir()) {
            self.notify_long(crate::theme::identities::AWAY_NOTICE);
        }
        self.poll_theme_loads();
        self.achievements.poll();
        self.sync_achievement_counts();
        self.poll_art();
        self.poll_videos();
        self.poll_music();
        self.poll_addgame();
        self.poll_store();
        self.poll_romm();
        self.poll_emulator_dirs();
        self.poll_steam_names();
        self.poll_updates();
        self.poll_secrets();
        self.poll_saves();
        self.poll_sharing();
        self.poll_optiscaler();
        self.poll_logs();
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMsg::ScanDone { report, added, only } => self.scan_done(&report, added, only),
                BgMsg::ScanPartial { per_source, elsewhere, part_errors, total, elapsed } => {
                    self.reload_library();
                    self.scan.addons_pending = true;
                    self.scan.last = Some(ScanSummary { total, added: 0, per_source, elsewhere, part_errors, elapsed });
                }
                BgMsg::AddonAction(done) => self.addon_action_done(done),
                BgMsg::ScanFailed(e) => {
                    self.scan.running = false;
                    self.scan.known_before = None;
                    self.scan.addons_pending = false;
                    self.notify_error(format!("Scan failed: {e}"));
                    self.run_queued_rescan();
                }
            }
        }
        self.poll_running_scan();
        for f in crate::launch::detached::take_failures() {
            self.notify_error(f);
        }
        for ev in self.launcher.poll() {
            match ev {
                LaunchEvent::Started { id } => self.game_started(id),
                LaunchEvent::Exited { id, secs } => {
                    self.game_exited(id, secs);
                    self.itch_ended(id);
                }
                LaunchEvent::Failed { id, error } => {
                    self.launch_failed(id, &error);
                    self.itch.errored = Some(id);
                }
                LaunchEvent::EndedInError { id } => self.itch.errored = Some(id),
                // Read through `Launcher::steam_step` for the Starting line.
                LaunchEvent::Preparing { .. } => self.ctx.request_repaint(),
            }
        }
        self.advance_switch();
        self.poll_stores();
        for n in self.launcher.script_notices() {
            if n.should_report() {
                let text = n.text();
                if n.outcome.ok() {
                    self.notify(text);
                } else {
                    self.notify_error(text);
                }
            }
        }
        self.poll_edit();
        self.poll_metadata();
        // After the metadata results above: it waits for the fetcher to be idle.
        self.run_auto_art();
    }

    /// The gamer card's level went up (a game was played): say so once. Nothing is said until
    /// the card has gathered everything it had to, and only soon after a game exits: opening
    /// the card, switching a service on or rarity filled in later raise the level quietly. The
    /// level seen is only ever raised.
    fn card_level_up(&mut self) {
        let generation = self.achievements.card_generation();
        if generation == self.card_level_checked || !self.achievements.card_settled() {
            return;
        }
        self.card_level_checked = generation;
        let Some(card) = crate::ui::gamer_card::card(self) else { return };
        let (level, seen) = (card.level.level, self.achievements.card_level_seen());
        if level <= seen {
            return;
        }
        if seen > 0
            && self.achievements.card_played_lately()
            && crate::ui::gamer_card::shown(&self.config.gamer_card, &self.config.achievements)
        {
            self.notify(format!("Gamer card: you reached level {level}"));
        }
        self.achievements.set_card_level_seen(level);
    }

    /// The library's achievement counts follow the library and the settings; controller themes
    /// get them through the `{game.achievements…}` bindings.
    fn sync_achievement_counts(&mut self) {
        if let Some(kind) = crate::ui::achievements::fake_kind()
            && self.achievements_fake_for != Some(self.library.generation)
        {
            self.achievements_fake_for = Some(self.library.generation);
            let fake = crate::ui::achievements::fake_counts(&self.library.games, &kind);
            self.achievements.set_fake_counts(fake);
            if kind.split(',').any(|k| k.trim() == "card") {
                let level_seen =
                    std::env::var("LODESTAR_FAKE_CARD_SEEN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                self.achievements.set_fake_card(crate::ui::gamer_card::fake_records(&self.library.games), level_seen);
            }
        }
        // The gamer card keeps up from the start once it was opened, and stops when switched off.
        let running = self.config.gamer_card.running(&self.config.achievements);
        if running && !self.achievements.card_started() {
            self.achievements.card_start();
        } else if !running && self.achievements.card_started() && !self.achievements.card_fake() {
            self.achievements.card_stop();
        }
        let before = self.achievements.counts_generation();
        self.achievements.sync(&self.library.games, self.library.generation, &self.config.achievements);
        self.card_level_up();
        if self.achievements.counts_generation() != before || !self.achievements_published {
            self.achievements_published = true;
            crate::theme::render::bind::set_library_achievements(self.achievements.counts().clone());
            self.library.set_achievement_counts(self.achievements.counts().clone());
        }
    }

    /// The games a scan doesn't find new. (One that a store app loads is new when it is there.)
    fn known_games(&self) -> std::collections::HashSet<GameId> {
        self.library.games.iter().chain(&self.excl.games).filter(|g| !g.downloading).map(|g| g.id).collect()
    }

    /// A library scan finished: show the new library and start what follows a scan.
    fn scan_done(&mut self, report: &ScanReport, added: usize, only: Option<Vec<Source>>) {
        self.scan.running = false;
        self.scan.addons_pending = false;
        let known = self.scan.known_before.take().unwrap_or_else(|| self.known_games());
        // Every UI write goes to the DB at once, so the DB (after the scan's commit)
        // has both the scan's and the user's changes. ~1 ms for a few hundred games.
        self.reload_library();
        self.refresh_steam_owned();
        // New rows that a "Not a game" rule keeps out don't count as new games.
        let added = if added == 0 { 0 } else { new_here(&self.library.games, &known) };
        let mut summary = ScanSummary {
            total: report.total(),
            added,
            per_source: report.per_source.iter().map(|(s, r)| (*s, r.found, r.error.clone())).collect(),
            elsewhere: elsewhere(report),
            part_errors: report.part_errors.clone(),
            elapsed: report.elapsed,
        };
        // One library rescanned: the other libraries' rows of the last full scan stay.
        if only.is_some()
            && let Some(old) = &self.scan.last
        {
            let mut rows = old.per_source.clone();
            let mut total = old.total;
            for row in &summary.per_source {
                match rows.iter_mut().find(|r| r.0 == row.0) {
                    Some(r) => {
                        total = (total + row.1).saturating_sub(r.1);
                        *r = row.clone();
                    }
                    None => {
                        total += row.1;
                        rows.push(row.clone());
                    }
                }
            }
            // A part's error stays until its library is scanned again.
            let rescanned = |s: Source| summary.per_source.iter().any(|r| r.0 == s);
            let kept: Vec<_> = old.part_errors.iter().filter(|e| !rescanned(e.part.source())).cloned().collect();
            summary.part_errors.extend(kept);
            let kept: Vec<_> = old.elsewhere.iter().filter(|e| !rescanned(e.0)).cloned().collect();
            summary.elsewhere.extend(kept);
            summary.total = total;
            summary.per_source = rows;
            summary.elapsed = old.elapsed;
            summary.added += old.added;
        }
        self.scan.last = Some(summary);
        if added > 0 && self.scan_count > 0 {
            let new = self.library.games.iter().filter(|g| !g.downloading && !known.contains(&g.id));
            let new: Vec<&str> = new.map(|g| g.display_name()).collect();
            let notice = self.new_games_notice(&new);
            self.notify(notice);
        }
        self.scan_count += 1;
        // Emulators installed since the last scan count for Play right away. Started
        // here (not in the scan thread) so it uses the settings as they are now: a
        // scan started before a Settings → Emulation change must not publish the old ones.
        self.refresh_emulation(true);
        // Art files that appeared since startup (e.g. Steam's library cache) get another chance.
        self.images.forget_failed();
        self.queue_metadata();
        self.auto_art_after_scan();
        self.steam_names_after_scan(&report.steam_needs);
        self.stores_after_scan();
        self.run_queued_rescan();
    }

    fn game_started(&mut self, id: GameId) {
        log::info!("game {id} started");
        if let Some(at) = self.session_starts.get_mut(&id) {
            *at = now_unix();
        }
        if self.config.minimize_on_launch && !self.no_minimize && self.window_restorable && self.mode == Mode::Desktop {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            self.minimized_for_game = true;
        }
    }

    /// A game ended: count its playtime (when Lodestar is the one counting) and bring the window back.
    fn game_exited(&mut self, id: GameId, secs: u64) {
        // Launched but never seen running (the wait stopped while Steam got the game ready or
        // processed its shaders, or a store client never started it): no play. It isn't
        // counted, keeps no session and makes no backup.
        if self.launcher.ended_unstarted(id) {
            log::info!("game {id}: its launch ended before the game started");
            // (A failure said so itself.)
            let gave_up = !self.launcher.stop_asked(id) && !self.failed_launches.contains(&id);
            let store = self.launcher.launched_via(id) == Some(crate::launch::Via::StoreClient);
            self.launch_never_started(id);
            if gave_up
                && store
                && let Some(g) = self.library.get(id)
            {
                // The player may be busy in the store's window: it stays a while.
                let text = crate::launch::switch::store_didnt_start(g.display_name(), g.source);
                log::warn!("{text}");
                self.push_toast_for(text, true, Duration::from_secs(30));
            }
            return;
        }
        log::info!("game {id} exited after {secs}s");
        self.learn_game_ended(id);
        // New unlocks show when the player comes back to the game's page.
        if let Some(g) = self.library.get(id) {
            let g = g.clone();
            self.achievements.game_exited(&g, &self.config.achievements);
        }
        self.launch_undo.remove(&id);
        // Who counts the playtime depends on how the game was started, not on its
        // source: the Steam client counts what it ran (picked up by a rescan); a
        // Steam game started with a custom command never reaches Steam's counter.
        let kind = self.launcher.launch_kind(id);
        let via_steam_client = matches!(kind, Some(ResolvedKind::Steam { .. }));
        // A launch that failed (`Failed` comes just before its `Exited`) isn't play.
        let failed = self.failed_launches.remove(&id);
        let play = !self.non_play_sessions.remove(&id);
        // Picked up from another Lodestar that still runs: that one records it.
        let foreign = self.launcher.is_foreign(id);
        if play
            && !foreign
            && records_own_playtime(kind)
            && !failed
            && secs > 0
            && self.count_playtime(id, secs).is_ok()
        {
            self.library.update(id, |g| g.playtime_secs += secs);
        }
        let started = self.session_starts.remove(&id);
        if play && !foreign && !failed && secs > 0 {
            let started = self.record_session(id, secs, started);
            self.learn_after_play(id, started, secs);
        }
        if foreign {
            self.history_reload_at = Some(Instant::now() + HISTORY_RELOAD_AFTER_FOREIGN);
            self.ctx.request_repaint_after(HISTORY_RELOAD_AFTER_FOREIGN);
        }
        // Hidden to the tray meanwhile: it stays there.
        if std::mem::take(&mut self.minimized_for_game) && !self.shell.hidden {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        // Closed (minimised) by the user while the game ran: it stays down. A game
        // only picked up (started from Steam, or before this run) doesn't pull
        // Lodestar to the front either.
        self.game_ended_at = Some(Instant::now());
        // Another game still running ("Allow several"): Lodestar stays behind it, or
        // presses meant for that game would land on the Playing overlay.
        if !self.running.minimised_for_close
            && self.launcher.adopted_start(id).is_none()
            && self.launcher.started().is_none()
        {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if via_steam_client {
            // Steam writes playtime to localconfig.vdf; pick it up now, and once
            // more a little later in case Steam hadn't flushed it yet.
            self.rescan();
            self.rescan_at = Some(Instant::now() + STEAM_FOLLOWUP_RESCAN);
            self.ctx.request_repaint_after(STEAM_FOLLOWUP_RESCAN);
        }
        if !failed {
            self.saves_after_play(id);
        }
    }

    /// A launch whose game never started ended: the play count and last played it took back,
    /// Lodestar's window back as after a game, nothing else.
    fn launch_never_started(&mut self, id: GameId) {
        self.undo_launch_count(id);
        self.failed_launches.remove(&id);
        self.non_play_sessions.remove(&id);
        self.session_starts.remove(&id);
        if std::mem::take(&mut self.minimized_for_game) && !self.shell.hidden {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        self.game_ended_at = Some(Instant::now());
    }

    /// Take back what launching `id` counted (its play count and last played).
    fn undo_launch_count(&mut self, id: GameId) {
        if let Some((prev_db, prev_mem)) = self.launch_undo.remove(&id)
            && self.db.undo_launch(id, prev_db).is_ok()
        {
            self.library.update(id, |g| {
                g.play_count = g.play_count.saturating_sub(1);
                g.last_played = prev_mem;
            });
        }
    }

    fn launch_failed(&mut self, id: GameId, error: &str) {
        self.failed_launches.insert(id);
        // Failed at once (bad command, crash on start): not a play.
        self.undo_launch_count(id);
        let name = self.library.get(id).map(|g| g.display_name().to_string()).unwrap_or_default();
        self.notify_error(format!("{name}: {error}"));
    }

    /// Fetched metadata: stored, then the library row refreshed. A lookup the user asked for goes
    /// back to Edit Game Details instead (stored on Save).
    fn poll_metadata(&mut self) {
        for r in self.metadata.poll() {
            if r.lookup.is_some() {
                self.lookups.answered(r);
                continue;
            }
            match r.only {
                Some(crate::metadata::OnlySource::Igdb) => {
                    self.igdb_backfill_done(r.id);
                    self.time_to_beat_answered(&r);
                }
                Some(crate::metadata::OnlySource::IgdbTimeToBeat) => {
                    self.time_to_beat_answered(&r);
                    if r.meta.time_to_beat.is_none() {
                        continue; // nothing learned: no DB write
                    }
                }
                Some(crate::metadata::OnlySource::SteamTitle) => self.title_backfill_done(r.id),
                Some(crate::metadata::OnlySource::Rich) => {
                    self.rich_answered(r.id, r.rich.as_deref());
                    continue;
                }
                Some(crate::metadata::OnlySource::StoreClip) => {
                    self.store_clip_arrived(r.id, r.art.video);
                    continue;
                }
                Some(crate::metadata::OnlySource::Wikipedia) | None => {}
            }
            if r.wiki_backfill {
                self.wikipedia_backfill_done(r.id);
            }
            if self.db.set_fetched(r.id, &r.art, &r.meta).is_ok()
                && let Ok(Some(g)) = self.db.get(r.id)
            {
                self.library.update(r.id, |old| *old = g);
            }
        }
    }

    /// Read the play history again once `history_reload_at` is due.
    pub(crate) fn run_due_history_reload(&mut self) {
        let Some(at) = self.history_reload_at else { return };
        let now = Instant::now();
        if now < at {
            self.ctx.request_repaint_after(at - now);
            return;
        }
        self.history_reload_at = None;
        match self.db.sessions() {
            Ok(all) => self.history.replace(all),
            Err(e) => log::warn!("reading the play history: {e:#}"),
        }
    }

    fn run_due_rescan(&mut self) {
        let Some(at) = self.rescan_at else { return };
        let now = Instant::now();
        if now >= at {
            self.rescan_at = None;
            self.rescan();
        } else {
            self.ctx.request_repaint_after(at - now);
        }
    }

    fn run_queued_rescan(&mut self) {
        if std::mem::take(&mut self.rescan_queued) {
            self.rescan();
        }
    }

    /// After a scan: ask the fetcher for games never looked up that lack art or a description.
    pub(crate) fn queue_metadata(&mut self) {
        if self.lookups_wait_for_welcome() {
            return;
        }
        self.queue_protondb();
        let m = &self.config.metadata;
        let want_steam = m.steam_store;
        // Non-Steam games are looked up on Steam by their exact title only when asked for.
        let want_title = m.match_by_title && m.meta_source_on(crate::metadata::MetaSource::Steam);
        let want_sgdb = m.steamgriddb_key.as_deref().is_some_and(|k| !k.is_empty());
        let want_addons = self.metadata.has_addon_sources();
        let want_igdb = m.igdb_metadata && m.igdb_credentials().is_some();
        let want_wiki = m.wikipedia && crate::metadata::wikipedia::allowed();
        if !want_steam && !want_sgdb && !want_addons && !want_igdb && !want_wiki {
            return;
        }
        for g in &self.library.games {
            let needs = g.art.cover.is_none() || g.art.hero.is_none() || g.meta.description.is_none();
            let eligible = (g.source == Source::Steam && want_steam)
                || want_title
                || want_sgdb
                || want_addons
                || want_igdb
                || want_wiki;
            if needs && eligible && matches!(self.db.fetched_at(g.id), Ok(None)) {
                self.metadata.request(g);
            }
        }
        self.queue_igdb_backfill();
        self.queue_time_to_beat();
        self.queue_wikipedia_backfill();
        self.queue_title_backfill();
        // A clip that arrived after store clips were switched off goes now.
        self.store_clips_switched();
        self.queue_store_clips();
    }

    /// IGDB was set up (or its credentials changed) after games were looked up: give every game
    /// that misses something IGDB could fill one IGDB-only background lookup (only gaps are
    /// filled; once per game and Twitch app; never-looked-up games go through `queue_metadata`).
    fn queue_igdb_backfill(&mut self) {
        let m = &self.config.metadata;
        if !m.igdb_metadata {
            return;
        }
        let Some((id, secret)) = m.igdb_credentials() else {
            return;
        };
        if crate::igdb::is_rejected(id, secret) {
            return;
        }
        // Other credentials: a new list (each game is asked once per Twitch app).
        let key = crate::igdb::cache_key(id, secret);
        for g in self.igdb_backfill.games_to_ask(&self.db, key, &self.library.games, false) {
            self.metadata.request_igdb_backfill(g);
        }
    }

    fn igdb_backfill_done(&mut self, id: GameId) {
        self.igdb_backfill.mark_done(&self.db, id);
    }

    /// IGDB is set up: give every game looked up before that has no time to beat one quiet
    /// IGDB lookup of only that (once per game and Twitch app; games never looked up get theirs
    /// with their first lookup). Runs after `queue_igdb_backfill`, whose lookups bring the time
    /// to beat along.
    fn queue_time_to_beat(&mut self) {
        let m = &self.config.metadata;
        if !m.igdb_metadata {
            return;
        }
        let Some((id, secret)) = m.igdb_credentials() else {
            return;
        };
        if crate::igdb::is_rejected(id, secret) {
            return;
        }
        let key = crate::igdb::cache_key(id, secret);
        for g in self.ttb_backfill.games_to_ask(&self.db, key, &self.library.games, false) {
            self.metadata.request_time_to_beat(g);
        }
    }

    /// A background IGDB answer came: the game's time-to-beat lookups end when it settles them
    /// (`time_to_beat_settled`).
    fn time_to_beat_answered(&mut self, r: &crate::metadata::FetchResult) {
        let m = &self.config.metadata;
        let unusable = m.igdb_credentials().is_none_or(|(id, secret)| crate::igdb::is_rejected(id, secret));
        if time_to_beat_settled(r.only, r.meta.time_to_beat.is_some(), unusable) {
            self.ttb_backfill.mark_done(&self.db, r.id);
        }
    }

    fn expire_toasts(&mut self) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if let Some(next) = self.toasts.iter().map(|t| t.until).min() {
            self.ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }
}

/// Does a background IGDB answer end a game's time-to-beat lookups (for this Twitch app)? Yes
/// when a time came, or a time-to-beat-only lookup found none (IGDB has none for the game, or
/// doesn't know it). Not when the time was missing from an IGDB metadata lookup (its request may
/// have failed: the time-to-beat lookup asks once more), nor while the Twitch app is rejected or
/// gone (nothing could be asked).
pub(crate) fn time_to_beat_settled(only: Option<crate::metadata::OnlySource>, has_time: bool, unusable: bool) -> bool {
    !unusable && (has_time || only == Some(crate::metadata::OnlySource::IgdbTimeToBeat))
}

#[cfg(test)]
impl AppState {
    /// A scan that found `added` new games is done, not the first one.
    pub(crate) fn scan_done_for_test(&mut self, added: usize) {
        self.scan_count += 1;
        self.scan_done(&ScanReport::default(), added, None);
    }

    /// A full state on a temporary root (no window, no scan). Spawns the usual worker threads.
    pub(crate) fn for_test(root: &std::path::Path) -> AppState {
        let mut config = Config::default();
        config.metadata.steam_store = false;
        config.metadata.steamgriddb_key = None;
        AppState::for_test_with(root, config)
    }

    /// `for_test` starting from the settings saved in `root`, as the app starts.
    pub(crate) fn for_test_from_saved(root: &std::path::Path) -> AppState {
        let config = Config::load(&AppState::test_paths(root));
        AppState::for_test_with(root, config)
    }

    fn test_paths(root: &std::path::Path) -> Paths {
        Paths {
            home: root.join("home"),
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
        }
    }

    fn for_test_with(root: &std::path::Path, config: Config) -> AppState {
        let paths = AppState::test_paths(root);
        let db = Db::open(&paths.db_file()).unwrap();
        let autostart = crate::autostart_app::AutostartState::new(root.join("autostart"), false);
        let (mut st, _) = AppState::new(&egui::Context::default(), paths, config, db, Mode::Desktop, autostart);
        // Theme loads finish before the call that asks for them returns.
        st.theme_loads = themes::ThemeLoads::new(crate::theme::worker::Worker::inline(
            Box::new(crate::theme::load_info),
            Box::new(|| {}),
        ));
        st.force_windowed = true;
        st.no_minimize = true;
        let games = st.db.load_all().unwrap();
        st.set_games(games);
        st
    }

    pub(crate) fn pending_mode_for_test(&self) -> Option<Mode> {
        self.pending_mode
    }

    /// Poll until `done` or the timeout; returns whether `done` became true.
    pub(crate) fn poll_until(&mut self, timeout: Duration, mut done: impl FnMut(&AppState) -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < timeout {
            self.poll_background();
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

mod probe;
mod themes;
pub use themes::{ThemeTicket, Then};

/// [`ScanSummary::elsewhere`] of a scan.
fn elsewhere(report: &ScanReport) -> Vec<(Source, Vec<Source>)> {
    report.per_source.iter().filter(|(_, r)| !r.elsewhere.is_empty()).map(|(s, r)| (*s, r.elsewhere.clone())).collect()
}

/// Scan the libraries `scan_ctx` lets through and merge the result into `db` (the app's scan
/// and `--scan`). Library add-ons run last, in a pass of their own: a slow or hanging one (up
/// to its timeout) must not hold back the built-in libraries' games, which are in the library
/// when `built_in_done` is called. A part of a library that failed keeps its games as an
/// earlier scan found them (`Db::merge_report`).
pub(crate) fn scan_into_library(
    db: &mut Db,
    scan_ctx: &ScanContext,
    mut built_in_done: impl FnMut(&ScanReport),
) -> anyhow::Result<(ScanReport, crate::db::MergeStats)> {
    let addon_key = Source::Addon.key();
    let addons_on =
        !scan_ctx.addons.enabled.is_empty() && !scan_ctx.config.disabled_sources.iter().any(|k| k == addon_key);
    let mut first_ctx = scan_ctx.clone();
    if addons_on {
        first_ctx.config.disabled_sources.push(addon_key.to_string());
    }
    // Games add-ons claimed in the last scan stay out of the built-in pass (`scan::claims`),
    // also in a rescan that leaves the add-ons out.
    let mut kept = scan::claims::load(db);
    if kept.iter().any(|k| !scan_ctx.addons.enabled.contains(&k.addon)) {
        // Switched off (or the add-on source is): its claims go, its claimed games come back.
        kept.retain(|k| scan_ctx.addons.enabled.contains(&k.addon));
        if let Err(e) = scan::claims::save(db, &kept) {
            log::warn!("library: keeping the add-ons' claims: {e:#}");
        }
    }
    let mut report = scan::run_all(&first_ctx);
    db.keep_folders(&mut report)?;
    crate::stores::settle_loading(db, &mut report)?;
    let mut aside = scan::claims::set_aside(&mut report.games, &kept, &scan_ctx.addons.enabled);
    // A claimed game whose row is back (an older Lodestar listed it again) stays listed, so the
    // row isn't marked missing; the add-on pass folds it.
    if !aside.is_empty() {
        let (back, still): (Vec<_>, Vec<_>) =
            std::mem::take(&mut aside).into_iter().partition(|g| db.has_game(g.source, &g.source_id));
        aside = still;
        report.games.extend(back);
    }
    for g in &aside {
        if let Some((_, r)) = report.per_source.iter_mut().find(|(s, _)| *s == g.source) {
            r.found = r.found.saturating_sub(1);
        }
    }
    let mut stats = db.merge_report(&report)?;
    report.games.retain(|g| !stats.held_shortcuts.iter().any(|(s, id)| *s == g.source && *id == g.source_id));
    report.duplicates_dropped += stats.held_shortcuts.len();
    report.held = stats.held.iter().map(|(_, n)| n).sum();
    // A failed part's games are still in the library: its library's count has them.
    for (src, n) in &stats.held {
        if let Some((_, r)) = report.per_source.iter_mut().find(|(s, _)| s == src) {
            r.found += n;
        }
    }
    // So are the rows of entries left alone while the library whose game they are failed to scan
    // (Lutris's copy of a Steam game): they show as their own library's games meanwhile.
    for (src, id) in &report.left_alone {
        if db.has_game(*src, id)
            && let Some((_, r)) = report.per_source.iter_mut().find(|(s, _)| s == src)
        {
            r.found += 1;
        }
    }
    list_other_pcs(db, scan_ctx);
    if addons_on {
        built_in_done(&report);
        let mut addon_ctx = scan_ctx.clone();
        addon_ctx.config.disabled_sources =
            Source::ALL.iter().filter(|s| **s != Source::Addon).map(|s| s.key().to_string()).collect();
        let mut more = scan::run_all(&addon_ctx);
        // The add-ons' claims (a failed add-on pass keeps its games and the games they claimed).
        let mut folded_now = vec![];
        if more.ok_sources.contains(&Source::Addon) {
            // A library with a failed part may hold a claimed game without listing it: its
            // claims wait as for a library that didn't scan.
            let scanned: Vec<Source> = report
                .ok_sources
                .iter()
                .copied()
                .filter(|s| !report.part_errors.iter().any(|e| e.part.source() == *s))
                .collect();
            // (The add-on pass only runs in a full scan: the libraries left out are the ones the
            // user switched off.)
            let off: Vec<Source> =
                scan_ctx.config.disabled_sources.iter().filter_map(|k| Source::from_key(k)).collect();
            let folded = scan::claims::load_folded(db);
            let claims =
                scan::claims::resolve(&mut more.games, &mut report.games, aside, &scanned, &off, &kept, &folded);
            folded_now = claims.folded_now.iter().filter(|k| db.has_game_key(&k.source, &k.id)).cloned().collect();
            if let Err(e) = scan::claims::save(db, &claims.kept) {
                log::warn!("library: keeping the add-ons' claims: {e:#}");
            }
            if !claims.waiting.is_empty() {
                let stored = db.load_all()?;
                for &i in &claims.waiting {
                    let g = &mut more.games[i];
                    if let Some(row) = stored.iter().find(|r| r.source == g.source && r.source_id == g.source_id) {
                        scan::claims::keep_stored(g, row);
                    }
                }
            }
            for src in &claims.claimed {
                if let Some((_, r)) = report.per_source.iter_mut().find(|(s, _)| s == src) {
                    r.found = r.found.saturating_sub(1);
                }
            }
            report.duplicates_dropped += claims.claimed.len();
            if !claims.leftovers.is_empty() {
                let back = db.merge_scan(&claims.leftovers, &[])?;
                stats.added += back.added;
                stats.updated += back.updated;
                for g in &claims.leftovers {
                    if let Some((_, r)) = report.per_source.iter_mut().find(|(s, _)| *s == g.source) {
                        r.found += 1;
                    }
                }
                report.games.extend(claims.leftovers);
            }
        }
        let st2 = db.merge_scan(&more.games, &more.ok_sources)?;
        if more.ok_sources.contains(&Source::Addon)
            && let Err(e) = scan::claims::remember_folded(db, &[scan::claims::load(db), folded_now].concat())
        {
            log::warn!("library: remembering claimed games: {e:#}");
        }
        stats.added += st2.added;
        stats.updated += st2.updated;
        stats.removed += st2.removed;
        stats.uninstalled += st2.uninstalled;
        stats.missing += st2.missing;
        report.games.extend(more.games);
        report.ok_sources.extend(more.ok_sources);
        report.per_source.extend(more.per_source);
        report.duplicates_dropped += more.duplicates_dropped;
        report.elapsed += more.elapsed;
        list_other_pcs(db, scan_ctx);
    }
    Ok((report, stats))
}

/// How many of `games` the library didn't have when the scan began. (What another PC has isn't found here, and what a
/// store app still loads isn't there yet.)
fn new_here(games: &[Game], known: &std::collections::HashSet<GameId>) -> usize {
    games.iter().filter(|g| g.source != Source::Paired && !g.downloading && !known.contains(&g.id)).count()
}

/// The games of the paired PCs, but for those that are here since the last time. (No library of this PC's: not in the
/// report.)
fn list_other_pcs(db: &mut Db, scan_ctx: &ScanContext) {
    if let Err(e) = crate::sharing_app::in_library::merge(db, &scan_ctx.data_dir) {
        log::warn!("library: the other PCs' games: {e:#}");
    }
}

#[cfg(test)]
mod state_tests;

#[cfg(test)]
mod tests;
