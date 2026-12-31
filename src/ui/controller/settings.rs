//! The controller settings screen (quick menu → Settings): tabs General, Visuals, Menus,
//! Input and Audio, each a list of switches, and Lodestar (its update, going back to the version
//! before, About); LB / RB (or a click) change the tab, ← / → / A change a value. The same
//! settings are in desktop Settings → Controller.

use super::power::{self, Power};
use super::*;
use crate::config::StartMode;
use crate::theme::parts::Part;
use menu::Setting;

pub(super) const TABS: [&str; 6] = ["General", "Visuals", "Menus", "Input", "Audio", "Lodestar"];

/// Settings → Audio → Music folder: the folder picker's answer (it runs on its own thread so
/// the screen never waits for it). `Some(None)`: closed without a choice.
static PICKED_FOLDER: parking_lot::Mutex<Option<Option<std::path::PathBuf>>> = parking_lot::Mutex::new(None);
static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A folder's name for a settings value ("~/Music/Retro" → "Retro").
fn folder_label(f: &str) -> String {
    let p = std::path::Path::new(f);
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| f.to_string())
}

/// The verified path in Steam's own settings (Nov 2026 Steam client).
pub(crate) const STEAM_GUIDE_PATH: &str = "Steam → Settings → Controller → Show Advanced Settings → External Gamepad Settings → \"Guide button focuses Steam\"";

/// Where Steam's in-game overlay is turned off (Steam desktop client, Nov 2026, confirmed by the
/// user: In Game → section "The Steam Overlay").
pub(crate) const STEAM_OVERLAY_PATH: &str = "Steam → Settings → In Game → \"Enable the Steam Overlay while in-game\"";

/// What choosing Home means: Steam and some emulators react to it too, and where Steam's use of
/// it is turned off ("Which button opens Lodestar's menu?", Settings).
pub(crate) fn home_button_note() -> String {
    format!(
        "Steam also reacts to Home. To stop that, turn off {STEAM_GUIDE_PATH} and {STEAM_OVERLAY_PATH}. \
         Some emulators, such as PCSX2, have Big Picture modes that may react to Home too."
    )
}

/// What choosing the combination means. Only L3 + R3 is known to be left alone; Select + Start
/// in particular is RetroArch's usual menu combination and a reset in many emulated games.
pub(crate) fn combo_note(combo: crate::config::MenuCombo) -> String {
    let others = if combo == crate::config::MenuCombo::STICKS {
        "Steam and emulators leave it alone."
    } else {
        "Some emulators use this combination too."
    };
    format!("{} {others}", combo.how())
}

/// What Home does next to the combination: nothing once a button was chosen; until then it
/// still opens the menu (so the first press can ask "Which button opens Lodestar's menu?").
pub(crate) fn home_note(c: &crate::config::ControllerConfig) -> &'static str {
    if c.home_opens_menu() { "Until you choose a button, Home opens the menu too." } else { "Lodestar ignores Home." }
}

/// The menu button block's names, the same in controller Settings → Input and desktop
/// Settings → Controller.
pub(crate) const MENU_BUTTON_LABEL: &str = "Lodestar's menu button";
pub(crate) const MENU_COMBO_LABEL: &str = "Combination";
pub(crate) const MENU_BUTTON_IN_GAME: &str = "During a game it brings up Lodestar";
pub(crate) const MENU_BUTTON_DESKTOP: &str = "In desktop mode it switches to controller mode";
/// Pause game: the switch's name in controller Settings → Input and desktop Settings →
/// Controller, and what it can do to a game, said wherever it's offered.
pub(crate) const PAUSE_GAME_LABEL: &str = "Pause game in the in-game menu";
/// What a pause does to play time: Lodestar's own count leaves it out; a store that times the
/// game itself (Steam …) keeps counting.
pub(crate) const PAUSE_GAME_PLAY_TIME: &str =
    "Lodestar doesn't count the paused time as play (Steam and other stores keep their own count).";
pub(crate) const PAUSE_GAME_WARNING: &str = "Online games can lose their connection, anti-cheat may flag it, and sound can stutter or cut out when the game \
     continues.";

/// What the Pause game switch does, with its warning.
pub(crate) fn pause_game_help() -> String {
    format!(
        "Adds Pause game to the in-game menu: the game freezes until you resume it. {PAUSE_GAME_PLAY_TIME} \
         {PAUSE_GAME_WARNING}"
    )
}

/// The same switch in "Which button opens Lodestar's menu?", under the buttons it names.
pub(crate) const MENU_BUTTON_DESKTOP_ASK: &str = "In desktop mode, this button switches to controller mode";
/// Settings → Visuals: the games' own videos are added in desktop mode.
pub(crate) const ADD_VIDEOS: &str = "Add videos (opens desktop mode)";
pub(crate) const ADD_MUSIC: &str = "Add music (opens desktop mode)";
/// Settings → Audio: the song chosen for everywhere, and which song wins when they overlap.
pub(crate) const SONG_EVERYWHERE: &str = "Song for everywhere";
pub(crate) const SONG_PRIORITY: &str = "When songs overlap";
pub(crate) const THEME_MUSIC: &str = "Music for this theme";
pub(crate) const REVIEW_ESDE_VIDEOS: &str = "Review videos found in ES-DE (opens desktop mode)";
/// Steam store clips as the games' videos (also desktop Settings → Metadata).
pub(crate) const STORE_CLIPS: &str = "Steam store clips as game videos";
pub(crate) const STORE_CLIPS_NOW: &str = "Download store clips now";
pub(crate) const STORE_CLIP_PREFER: &str = "Preferred store clip";
/// Settings → Visuals: the selected game's own video is heard (also desktop Settings → Controller).
pub(crate) const GAME_VIDEO_SOUND: &str = "Game video sound";
pub(crate) const GAME_VIDEO_VOLUME: &str = "Game video volume";
/// Button prompts → keyboard keys, the same in both Settings.
pub(crate) const KEYBOARD_PROMPTS: &str = "Show keyboard keys when the keyboard or mouse is used";

/// What prompts call the menu button ("L3 + R3", "Home").
pub(crate) fn menu_button_name(st: &AppState) -> String {
    st.config.controller.menu_button_name()
}

/// The next way to open at login, among those Settings offers (`OpenIn::choices`).
fn next_open_in(o: crate::autostart::OpenIn, tray: bool) -> crate::autostart::OpenIn {
    let choices = crate::autostart::OpenIn::choices(tray, o);
    let at = choices.iter().position(|&c| c == o).unwrap_or(0);
    choices[(at + 1) % choices.len()]
}

pub(super) fn on(b: bool) -> &'static str {
    if b { "On" } else { "Off" }
}

fn shown(b: bool) -> &'static str {
    if b { "Show" } else { "Hide" }
}

impl ControllerUi {
    pub(super) fn open_settings(&mut self, st: &AppState, now: f64) {
        // Whether the app menu's icon is Lodestar's own (App icon's help says).
        st.check_menu_icon(false);
        st.look_at_app_menu();
        let m = Menu::new(MenuKind::Settings, "Settings", Self::settings_items(st, 0), now)
            .with_subtitle("Controller mode")
            .with_tabs(TABS.iter().map(|t| t.to_string()).collect(), 0);
        self.menus.push(m);
    }

    /// Settings → Visuals: adding the games' own videos, which happens in desktop mode.
    fn video_items(st: &AppState, v: &mut Vec<Item>) {
        v.push(Item::action(ADD_VIDEOS, Act::AddVideosInDesktop(false)));
        if !crate::art::video::esde_video_dirs(&st.paths.home).is_empty() {
            v.push(Item::action(REVIEW_ESDE_VIDEOS, Act::AddVideosInDesktop(true)));
        }
        let m = &st.config.metadata;
        if m.steam_store {
            v.push(Item::value(STORE_CLIPS, on(m.store_clips), Act::Setting(Setting::StoreClips)));
        }
        if m.steam_store && m.store_clips {
            v.push(Item::value(STORE_CLIP_PREFER, m.store_clip_prefer.label(), Act::Setting(Setting::StoreClipPrefer)));
            let n = st.store_clip_count();
            v.push(Item::value(STORE_CLIPS_NOW, format!("{n} so far"), Act::DownloadStoreClips));
        }
    }

    pub(super) fn settings_items(st: &AppState, tab: usize) -> Vec<Item> {
        let c = &st.config.controller;
        let mut v = vec![];
        match tab {
            0 => {
                v.push(Item::value("Show the clock", on(c.show_clock), Act::Setting(Setting::Clock)));
                v.push(Item::value("Show the battery level", on(c.show_battery), Act::Setting(Setting::Battery)));
                v.push(Item::value(
                    "Minimise Lodestar while playing",
                    on(st.config.minimize_on_launch),
                    Act::Setting(Setting::MinimiseOnLaunch),
                ));
                v.push(Item::value("Fullscreen", on(st.wants_fullscreen()), Act::ToggleFullscreen));
                Self::screen_items(st, &mut v);
                v.push(Item::value(
                    "Start Lodestar in",
                    match st.config.start_mode {
                        StartMode::Controller => "Controller mode",
                        StartMode::Desktop => "Desktop mode",
                    },
                    Act::Setting(Setting::StartMode),
                ));
                Self::autostart_items(st, &mut v);
                Self::app_menu_items(st, &mut v);
                v.push(Item::action("Launchers", Act::LaunchersMenu));
                v.push(Item::action("Store apps", Act::StoresMenu).with_help(super::store_apps::ABOUT));
                v.push(Item::value("Categories", Self::categories_summary(st), Act::CategoriesMenu));
                Self::saves_settings_items(st, &mut v);
                v.push(Item::heading("Your other PCs"));
                v.push(Self::sharing_settings_item(st));
            }
            1 => {
                v.push(Item::value("Theme", st.controller_theme.file.theme.name.clone(), Act::ThemeMenu));
                if !st.controller_theme.file.variants.is_empty() {
                    v.push(Item::value(
                        "Theme variant",
                        c.variant.clone().unwrap_or_else(|| "Default".into()),
                        Act::VariantMenu,
                    ));
                }
                if !st.controller_theme.file.color_schemes.is_empty() {
                    let f = &st.controller_theme.file;
                    let cur = c
                        .color_scheme
                        .as_ref()
                        .and_then(|k| f.color_schemes.get(k).map(|s| s.label_or(k).to_string()))
                        .unwrap_or_else(|| "Theme's own".into());
                    v.push(Item::value("Theme colours", cur, Act::SchemeMenu));
                }
                if crate::ui::game_background::shown(st) {
                    let cur = crate::ui::game_background::short(st.game_background());
                    v.push(Item::value(crate::ui::game_background::TITLE, cur, Act::Setting(Setting::GameBackground)));
                }
                if let Some((_, spec)) = crate::ui::theme_options::in_use(st, Part::Controller) {
                    let n = Self::controller_options(&spec).count();
                    if n > 0 {
                        v.push(Item::value("Theme options", format!("{n}"), Act::ThemeOptionsMenu));
                    }
                }
                v.push(Item::value(
                    crate::config::BlurredBackgrounds::TITLE,
                    c.blurred_backgrounds().label(),
                    Act::Setting(Setting::Blur),
                ));
                v.push(Item::value("Darken the background", on(c.darken_background), Act::Setting(Setting::Darken)));
                v.push(Item::value("Show game titles", on(c.show_titles), Act::Setting(Setting::Titles)));
                v.push(Item::value(
                    "Dim games that aren't installed",
                    on(c.darken_not_installed),
                    Act::Setting(Setting::DarkenNotInstalled),
                ));
                v.push(Item::value(
                    "Achievements on game pages",
                    on(st.config.achievements.show),
                    Act::Setting(Setting::Achievements),
                ));
                if st.config.achievements.show {
                    v.push(Item::value(
                        "Achievement counts in the library",
                        on(st.config.achievements.library_counts),
                        Act::Setting(Setting::AchievementCounts),
                    ));
                    v.push(Item::value("Gamer card", on(st.config.gamer_card.show), Act::Setting(Setting::GamerCard)));
                    if st.config.gamer_card.show {
                        v.push(Item::value(
                            "Level next to the clock",
                            on(st.config.gamer_card.home_chip),
                            Act::Setting(Setting::GamerCardChip),
                        ));
                        v.push(Item::value(
                            "Gamer card look",
                            crate::ui::gamer_card::style(&st.config.gamer_card.style).label,
                            Act::CardLooksMenu,
                        ));
                        v.push(Item::value(
                            "Gamer card icons",
                            crate::ui::gamer_card::icons::label(&st.config.gamer_card.icons, &st.paths.data_dir),
                            Act::CardIconsMenu,
                        ));
                    }
                }
                v.push(Item::value("Text size", c.text_size.label(), Act::Setting(Setting::TextSize)));
                v.push(Item::value("Theme videos", on(c.theme_videos), Act::Setting(Setting::Videos)));
                if c.theme_videos && !crate::media::videos_available() {
                    Self::missing_items(&mut v, crate::media::deps::Need::Video);
                }
                if c.theme_videos {
                    v.push(Item::value(GAME_VIDEO_SOUND, on(c.video_sound), Act::Setting(Setting::VideoSound)));
                }
                if c.theme_videos && c.video_sound {
                    let vol = format!("{} %", c.video_volume.min(100));
                    v.push(Item::value(GAME_VIDEO_VOLUME, vol, Act::Setting(Setting::VideoVolume(1))));
                }
                Self::video_items(st, &mut v);
                v.push(Item::value("Button prompts", Self::button_prompts_value(st), Act::CycleButtonPrompts));
                v.push(Item::value(
                    KEYBOARD_PROMPTS,
                    on(c.prompts_follow_input),
                    Act::Setting(Setting::KeyboardPrompts),
                ));
                v.push(
                    Item::value(APP_ICON, st.app_icon_choice().name, Act::Setting(Setting::AppIcon))
                        .with_help(app_icon_help(st)),
                );
            }
            2 => {
                v.push(Item::info(
                    "Power options",
                    "Which of these the menu offers: the power options under Power, each asking before it \
                     does anything, and Quit Lodestar.",
                ));
                for p in Power::ALL {
                    if power::available(p, power::has_tool) {
                        v.push(Item::value(p.label(), shown(p.shown(&c.power)), Act::Setting(Setting::ShowPower(p))));
                    }
                }
                v.push(Item::value("Quit Lodestar", shown(c.allow_quit), Act::Setting(Setting::AllowQuit)));
            }
            4 => Self::audio_items(st, &mut v),
            5 => {
                v.push(Self::update_item(st));
                v.extend(Self::go_back_item(st));
                v.extend(Self::logs_items(st));
                v.push(Item::action("About Lodestar", Act::Credits));
            }
            _ => {
                v.push(Item::value("Swap confirm / back buttons", on(c.swap_ab), Act::ToggleSwapAb));
                Self::menu_button_items(st, &mut v);
                let name = c.menu_button_name();
                v.push(
                    Item::value("Ask before a random game", on(c.random_asks), Act::Setting(Setting::RandomAsks))
                        .with_help(super::random::random_button_help(st)),
                );
                v.push(Item::value("Hide the mouse pointer", on(c.hide_cursor), Act::Setting(Setting::HideCursor)));
                v.push(Item::value(
                    "Only use the controller when Lodestar is the active window",
                    on(!c.background_input),
                    Act::Setting(Setting::ForegroundOnly),
                ));
                v.push(Item::info(
                    "While a game runs",
                    format!(
                        "Lodestar ignores the controller so your presses only reach the game. Only the menu \
                         button ({name}) gets through, to bring up Lodestar's menu."
                    ),
                ));
            }
        }
        v
    }

    /// Settings → General: the screen settings (KDE Plasma; elsewhere one line saying so), as in
    /// desktop Settings → Display.
    fn screen_items(st: &AppState, v: &mut Vec<Item>) {
        const TITLE: &str = "Screens (KDE Plasma)";
        if !st.screens.available {
            v.push(Item::info(TITLE, st.screens.support.why_not()));
            return;
        }
        let (c, list) = (&st.config.screens, &st.screens.list);
        v.push(Item::heading(TITLE));
        v.push(
            Item::value(
                "Controller mode opens on",
                crate::screens::choice_label(&c.controller, list),
                Act::Setting(Setting::ControllerScreen),
            )
            .with_help("Automatic leaves it to KDE Plasma, as without this setting."),
        );
        v.push(
            Item::value(
                "Black out the other screens",
                on(c.blackout_controller),
                Act::Setting(Setting::BlackoutController),
            )
            .with_help("They go away as soon as another program is in front, and when you leave controller mode."),
        );
        v.push(
            Item::value(
                "Black out the other screens while playing",
                on(c.blackout_playing),
                Act::Setting(Setting::BlackoutPlaying),
            )
            .with_help("They go away as soon as another program is in front, and when the game ends."),
        );
        if c.blackout_controller || c.blackout_playing {
            v.push(
                Item::value("Screens to black out", c.blackout_choice_label(), Act::Setting(Setting::BlackoutChosen))
                    .with_help(if c.blackout_chosen {
                        crate::screens::BLACKOUT_CHOSEN_HELP
                    } else {
                        "Or choose them one by one, to leave a screen as it is (a touchscreen, say)."
                    }),
            );
            if c.blackout_chosen {
                for (i, row) in c.blackout_rows(list).into_iter().enumerate().take(u8::MAX as usize) {
                    v.push(Item::value(row.label, on(row.ticked), Act::Setting(Setting::BlackoutScreen(i as u8))));
                }
            }
        }
        if !list.is_empty() {
            v.push(Item::action("Identify screens", Act::Setting(Setting::IdentifyScreens)));
        }
    }

    /// Settings → General: start at login, and how Lodestar opens then (autostart.rs), as in
    /// desktop Settings → General.
    fn autostart_items(st: &AppState, v: &mut Vec<Item>) {
        use crate::autostart::State;
        let state = st.autostart();
        v.push(Item::value("Start Lodestar when you log in", on(matches!(state, State::On(_))), Act::ToggleAutostart));
        for note in st.autostart_notes() {
            v.push(Item::info("Start at login", note));
        }
        match state {
            State::On(open_in) => {
                v.push(Item::value("At login, open in", open_in.label(), Act::CycleAutostart));
                if let Some(note) = st.autostart_tray_note(open_in) {
                    v.push(Item::info("Hidden in the tray", note));
                }
            }
            State::Foreign => {
                v.push(Item::info(
                    "Login entry",
                    "There is already a login entry called lodestar.desktop that Lodestar didn't make, so it \
                     was left alone.",
                ));
                v.push(Item::action("Replace it with Lodestar's", Act::ReplaceAutostart));
            }
            State::Off => {}
        }
    }

    /// Settings → General: Lodestar in the app menu, for the AppImage (app_menu_app.rs), as in
    /// desktop Settings → General.
    fn app_menu_items(st: &AppState, v: &mut Vec<Item>) {
        use crate::app_menu::State;
        use crate::app_menu_app::{self, ADD, ADD_THIS, CHANGED, Do, IN_MENU, REMOVE, WHY};
        let Some(shown) = st.app_menu() else { return };
        let row = |label: &str, what: Do| match shown.busy {
            true => Item::value(label, "One moment…", Act::AppMenu(what)),
            false => Item::action(label, Act::AppMenu(what)),
        };
        match &shown.state {
            Some(State::Missing) => v.push(row(ADD, Do::Add).with_help(WHY)),
            Some(State::Ours(starts)) => {
                if Some(starts) != st.app_menu.appimage.as_ref() {
                    let help = app_menu_app::starts_other(&st.tilde(starts));
                    v.push(row(ADD_THIS, Do::Add).with_help(help));
                }
                v.push(row(REMOVE, Do::Remove).with_help(IN_MENU));
            }
            Some(State::Changed) => v.push(row(REMOVE, Do::Remove).with_help(CHANGED)),
            Some(State::Theirs(file)) => v.push(Item::info("App menu", app_menu_app::theirs(&st.tilde(file)))),
            None => {}
        }
        if let Some(text) = shown.last_text() {
            v.push(Item::info("App menu", text));
        }
    }

    /// One of the start-at-login rows: change it, redraw Settings.
    pub(super) fn step_autostart(&mut self, st: &mut AppState, act: &Act) {
        use crate::autostart::State;
        match (act, st.autostart()) {
            (Act::ToggleAutostart, State::On(_)) => st.set_autostart(None, false),
            // Someone else's entry is kept: the toast says so, and Replace is offered below.
            (Act::ToggleAutostart, _) => st.set_autostart(Some(st.autostart_default()), false),
            (Act::CycleAutostart, State::On(o)) => st.set_autostart(Some(next_open_in(o, st.tray_shown())), false),
            (Act::ReplaceAutostart, _) => st.set_autostart(Some(st.autostart_default()), true),
            _ => {}
        }
        self.refresh_settings(st);
    }

    /// Settings → Audio.
    fn audio_items(st: &AppState, v: &mut Vec<Item>) {
        let c = &st.config.controller;
        let theme = &st.controller_theme.file;
        let (sounds_on, music_on) = (c.sounds_enabled(theme), st.music_enabled());
        let yours = st.own_songs_play() || st.place_song_here();
        // Songs chosen for other places play there, even when none plays here.
        let places_note = places_text(&c.place_songs, &st.own_music);
        if !sounds_on && !music_on && places_note.is_none() {
            v.push(Item::info(
                "Sounds and music are off",
                "Automatic plays them when the controller theme brings its own, and music once you've \
                 added songs; this one has none. Choose On to hear Lodestar's soft clicks. They \
                 play only in controller mode, and never while a game runs.",
            ));
        }
        let themed = !theme.sounds.is_empty();
        v.push(Item::value("Navigation sounds", c.nav_sounds.label(themed), Act::Setting(Setting::NavSounds)));
        v.push(Item::value(
            "Background music",
            c.music.label(!theme.music.is_empty() || yours),
            Act::Setting(Setting::Music),
        ));
        v.push(Item::value("Volume", format!("{} %", c.volume.min(100)), Act::Setting(Setting::Volume(1))));
        let folder = c.music_folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
        v.push(Item::value(
            "Music folder",
            folder.map(folder_label).unwrap_or_else(|| "Automatic".into()),
            Act::Setting(Setting::MusicFolder),
        ));
        if folder.is_some() {
            v.push(Item::action("Use the automatic music folder", Act::Setting(Setting::MusicAuto)));
        }
        let choice = st.theme_music();
        if folder.is_none() && !theme.music.is_empty() && !st.own_music.songs.is_empty() {
            v.push(Item::value(THEME_MUSIC, choice.yours.label(), Act::Setting(Setting::ThemeMusic)));
        }
        let places = &c.place_songs;
        if places.everywhere.is_some() || !st.own_music.songs.is_empty() {
            let song = places.everywhere.clone().unwrap_or_else(|| "None".into());
            v.push(Item::value(
                SONG_EVERYWHERE,
                song,
                Act::SongMenu(crate::config::SongFor::Everywhere, "Everywhere".into()),
            ));
        }
        if places.everywhere.is_some() && (!places.categories.is_empty() || !places.games.is_empty()) {
            v.push(Item::value(SONG_PRIORITY, places.priority.label(), Act::Setting(Setting::SongPriority)));
        }
        v.push(Item::action(ADD_MUSIC, Act::AddMusicInDesktop));
        let status = crate::media::audio::global().status();
        if sounds_on {
            v.push(Item::info(
                "Navigation sounds",
                if themed {
                    "This theme brings its own sounds."
                } else {
                    "This theme has no sounds of its own, so Lodestar plays its soft built-in clicks."
                },
            ));
        }
        if !music_on && let Some(p) = &places_note {
            v.push(Item::info("Where the music comes from", p.clone()));
        }
        if music_on {
            let text = match folder {
                Some(f) => {
                    let mut t = format!("Songs (mp3, ogg, flac, wav) from {f} and its folders, in random order.");
                    match status.songs {
                        Some(0) => t.push_str(" No songs found there yet."),
                        Some(n) => t.push_str(&format!(" {n} song{} found.", if n == 1 { "" } else { "s" })),
                        None => {}
                    }
                    t
                }
                None => {
                    let added = !st.own_music.songs.is_empty();
                    music_text(!theme.music.is_empty(), &choice, st.own_songs_play(), added, status.songs)
                }
            };
            let text = match places_note {
                Some(p) if places.everywhere.as_ref().is_some_and(|s| st.own_music.song(s).is_some()) => p,
                Some(p) => format!("{text} {p}"),
                None => text,
            };
            v.push(Item::info("Where the music comes from", text));
        }
        if (sounds_on || music_on) && status.no_player {
            Self::missing_items(v, crate::media::deps::Need::Audio);
        }
    }

    /// A missing program: what it's for, how to install it on this Linux, and a Copy item.
    fn missing_items(v: &mut Vec<Item>, need: crate::media::deps::Need) {
        use crate::media::deps;
        let title = match need {
            deps::Need::Video => "Theme videos need ffmpeg",
            deps::Need::Audio => "No sound player found",
        };
        let h = deps::hint(deps::family(), need);
        v.push(Item::info(title, deps::message(need)));
        if let Some(c) = h.command {
            v.push(Item::action("Copy the install command", Act::CopyText(c)));
        }
    }

    /// Per frame: the App icon row's help follows the look at the app menu's icon, which ends
    /// after the row was drawn.
    pub(super) fn follow_menu_icon(&mut self, st: &AppState) {
        static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = st.menu_icon_answers();
        if SEEN.swap(n, std::sync::atomic::Ordering::Relaxed) != n {
            self.refresh_settings(st);
        }
    }

    /// The music folder picker's answer, once it has one (per frame; cheap).
    pub(super) fn poll_music_folder(&mut self, st: &mut AppState) {
        let Some(picked) = PICKED_FOLDER.lock().take() else { return };
        if let Some(p) = picked {
            st.config.controller.music_folder = Some(p.to_string_lossy().into_owned());
            st.save_config();
        }
        self.refresh_settings(st);
    }

    /// The theme options a controller can change (switches, choices, sliders; colours and
    /// labels are in desktop Settings → Appearance).
    fn controller_options(
        spec: &crate::theme::playnite::options::OptionsSpec,
    ) -> impl Iterator<Item = &crate::theme::playnite::options::ThemeOption> {
        use crate::theme::playnite::options::Kind;
        spec.effective().filter(|o| matches!(o.kind, Kind::Switch { .. } | Kind::Choice { .. } | Kind::Range { .. }))
    }

    /// Settings → Visuals → Theme options.
    pub(super) fn theme_option_items(st: &AppState) -> Vec<Item> {
        let Some((key, spec)) = crate::ui::theme_options::in_use(st, Part::Controller) else { return vec![] };
        let values = crate::ui::theme_options::values(&key, &spec);
        let mut v: Vec<Item> = Self::controller_options(&spec)
            .enumerate()
            .map(|(i, o)| Item::value(o.label.clone(), o.value_text(&values), Act::ThemeOption(i, 1)))
            .collect();
        let rest = spec.effective().count() - v.len();
        if rest > 0 {
            v.push(Item::info(
                "More options",
                if rest == 1 {
                    "One more (a colour or a label) is in desktop mode: Settings → Appearance.".to_string()
                } else {
                    format!("{rest} more (colours, labels) are in desktop mode: Settings → Appearance.")
                },
            ));
        }
        v
    }

    /// A theme option a step on / back.
    pub(super) fn step_theme_option(&mut self, st: &mut AppState, i: usize, dir: i8) {
        if let Some((key, spec)) = crate::ui::theme_options::in_use(st, Part::Controller)
            && let Some(o) = Self::controller_options(&spec).nth(i)
        {
            let v = o.stepped(&crate::ui::theme_options::values(&key, &spec), dir);
            crate::ui::theme_options::set_one(st, &key, &spec, &o.key, v);
        }
        let items = Self::theme_option_items(st);
        if let Some(m) = self.menus.last_mut().filter(|m| m.kind == MenuKind::ThemeOptions) {
            m.replace_items(items);
        }
    }

    /// Settings → Input: the menu button block. Which button, the combination, what that means,
    /// then what the button does besides opening the menu (desktop Settings → Controller uses
    /// the same names, `MENU_BUTTON_*`).
    fn menu_button_items(st: &AppState, v: &mut Vec<Item>) {
        let c = &st.config.controller;
        v.push(Item::value(MENU_BUTTON_LABEL, c.menu_button.label(), Act::Setting(Setting::MenuButton)));
        match c.active_menu_combo() {
            Some(combo) => {
                v.push(Item::value(MENU_COMBO_LABEL, combo.label(), Act::PickMenuCombo));
                v.push(Item::info(combo.label(), format!("{} {}", combo_note(combo), home_note(c))));
            }
            None => v.push(Item::info("Home button", home_button_note())),
        }
        v.push(Item::value(MENU_BUTTON_IN_GAME, on(c.guide_opens_lodestar), Act::Setting(Setting::GuideLodestar)));
        v.push(Item::value(
            MENU_BUTTON_DESKTOP,
            on(c.guide_opens_controller_mode),
            Act::Setting(Setting::GuideDesktop),
        ));
        v.push(
            Item::value(PAUSE_GAME_LABEL, on(c.pause_game), Act::Setting(Setting::PauseGame))
                .with_help(pause_game_help()),
        );
    }

    /// Settings → Lodestar: Detailed logging and Save logs (logs_app.rs).
    fn logs_items(st: &AppState) -> [Item; 2] {
        use crate::logs::report::WHAT_IN_SHORT;
        use crate::logs_app::Saved;
        let until = st.detailed_logging();
        let detail_help = match until {
            Some(t) => format!(
                "Lodestar writes more about what it does, until {}: then it switches itself off. Make the problem \
                 happen again, then Save logs.",
                crate::logs_app::until_words(t)
            ),
            None => "Something not working? Turn this on, make it happen again, then Save logs. It switches \
                     itself off after a week."
                .to_string(),
        };
        let (value, help) = match (&st.logs.last, st.logs.saving()) {
            (_, true) => ("Saving…".to_string(), String::new()),
            (Some(Saved::Done(p)), false) => (
                "Saved".to_string(),
                format!("Saved to {}. Attach it to your bug report or Discord message.\n\n", st.tilde(p)),
            ),
            (Some(Saved::Failed(e)), false) => ("Didn't save".to_string(), format!("{e}\n\n")),
            (None, false) => (String::new(), String::new()),
        };
        [
            Item::value("Detailed logging", on(until.is_some()), Act::DetailedLogging).with_help(detail_help),
            Item::value("Save logs", value, Act::SaveLogs).with_help(format!(
                "{help}Saves one text file in your Downloads folder for a bug report. {WHAT_IN_SHORT}"
            )),
        ]
    }

    /// Rebuild an open settings menu (after a value changed).
    pub(super) fn refresh_settings(&mut self, st: &AppState) {
        if let Some(m) = self.menus.iter_mut().rev().find(|m| m.kind == MenuKind::Settings) {
            let items = Self::settings_items(st, m.tab);
            m.replace_items(items);
        }
    }

    /// Per frame: Settings' screen rows follow a screen plugged in or out, so A on a "Screens to
    /// black out" row (which names its row by number) always changes the screen it shows.
    pub(super) fn follow_screens(&mut self, st: &AppState) {
        let list = &st.screens.list;
        let seen = &self.screens_seen;
        if seen.len() == list.len() && seen.iter().zip(list).all(|((o, id), s)| *o == s.output && *id == s.id) {
            return;
        }
        self.screens_seen = list.iter().map(|s| (s.output.clone(), s.id.clone())).collect();
        self.refresh_settings(st);
    }

    /// LB / RB or a click on a tab.
    pub(super) fn settings_tab(&mut self, st: &AppState, tab: usize) {
        if let Some(m) = self.menus.last_mut().filter(|m| m.kind == MenuKind::Settings) {
            let tab = tab % TABS.len();
            m.set_tab(tab, Self::settings_items(st, tab));
        }
    }

    pub(super) fn apply_setting(&mut self, st: &mut AppState, s: Setting) {
        if s == Setting::MusicFolder {
            // A folder picker on its own thread (the screen keeps running).
            if !PICKING.swap(true, std::sync::atomic::Ordering::AcqRel) {
                let start = st
                    .config
                    .controller
                    .music_folder
                    .clone()
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| st.paths.home.clone());
                let spawned = std::thread::Builder::new().name("lodestar-pick-music".into()).spawn(move || {
                    let picked = rfd::FileDialog::new().set_title("Music folder").set_directory(start).pick_folder();
                    *PICKED_FOLDER.lock() = Some(picked);
                    PICKING.store(false, std::sync::atomic::Ordering::Release);
                });
                if spawned.is_err() {
                    PICKING.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            return;
        }
        match s {
            Setting::IdentifyScreens => {
                st.identify_screens();
                return;
            }
            Setting::BlackoutChosen | Setting::BlackoutScreen(_) => {
                let (c, list) = (&mut st.config.screens, &st.screens.list);
                match s {
                    Setting::BlackoutScreen(i) => c.toggle_blackout_row(i as usize, list),
                    _ => c.set_blackout_chosen(!c.blackout_chosen, list),
                }
                st.save_config();
                self.refresh_settings(st);
                return;
            }
            Setting::ControllerScreen => {
                let next = crate::screens::next_choice(&st.config.screens.controller, &st.screens.list);
                st.config.screens.controller = next;
                // Controller mode is on the screen now: there at once.
                st.screens.place_after(std::time::Duration::ZERO);
                st.save_config();
                self.refresh_settings(st);
                return;
            }
            Setting::ThemeMusic => {
                let key = st.controller_theme.key.clone();
                let mut m = st.config.controller.theme_music(&key);
                m.yours = m.yours.next();
                st.config.controller.set_theme_music(&key, m);
                st.save_config();
                self.refresh_settings(st);
                return;
            }
            _ => {}
        }
        if s == Setting::AppIcon {
            // The next icon: the built-in ones, then the picture chosen in desktop mode.
            let choices = st.app_icon_choices();
            let cur = st.app_icon_choice().id;
            let next = choices.iter().position(|c| c.id == cur).map_or(0, |i| (i + 1) % choices.len());
            if let Some(c) = choices.get(next) {
                st.set_app_icon(&c.id.clone());
            }
            self.refresh_settings(st);
            return;
        }
        if s == Setting::GameBackground {
            // Kept for the theme drawn, by its identity: not a switch `apply` can flip alone.
            crate::ui::game_background::set(st, st.game_background().next());
            self.refresh_settings(st);
            return;
        }
        apply(&mut st.config, s);
        if s == Setting::Achievements {
            // Answers so far followed the old setting.
            st.achievements.clear();
        }
        st.save_config();
        if s == Setting::SaveBackups {
            st.saves_switched();
        }
        self.refresh_settings(st);
        self.refresh_quick(st);
    }
}

/// "Where the music comes from" with Automatic's music: the theme's own (unless your songs
/// play instead) and the songs added in Add music it plays, with the number of songs `found`.
/// Songs in other apps' folders that Automatic also plays are counted but not named.
pub(crate) fn music_text(
    theme_has: bool,
    choice: &crate::config::ThemeMusic,
    yours: bool,
    added: bool,
    found: Option<usize>,
) -> String {
    use crate::config::YourSongs;
    let its = theme_has && choice.yours != YourSongs::Instead;
    let picked = if choice.songs.is_some() { "the songs you picked for this theme" } else { "the songs you've added" };
    let mut t = match (its, yours) {
        (true, true) => format!("The theme's own music and {picked}, in random order."),
        (true, false) => "The theme's own music, in random order.".to_string(),
        (false, true) => {
            let mut a = picked.to_string();
            a[..1].make_ascii_uppercase();
            format!("{a}, in random order.")
        }
        (false, false) if added && choice.songs.is_some() => {
            "No songs are picked for this theme yet: tick some in Add music in desktop mode.".to_string()
        }
        (false, false) => String::new(),
    };
    let n = found.unwrap_or(0);
    if n > 0 {
        let count = format!("{n} song{} in all.", if n == 1 { "" } else { "s" });
        t = if t.is_empty() { count } else { format!("{t} {count}") };
    }
    if !added {
        let tail = if t.is_empty() {
            "No songs added yet. Add music in desktop mode."
        } else {
            "Add your own songs in desktop mode: Add music."
        };
        t = if t.is_empty() { tail.to_string() } else { format!("{t} {tail}") };
    }
    t
}

/// "Where the music comes from" for the songs chosen per place: the ones still in the music
/// folder (None: none).
pub(crate) fn places_text(p: &crate::config::PlaceSongs, own: &crate::media::music::OwnMusic) -> Option<String> {
    use crate::config::SongPriority;
    let there = |m: &std::collections::BTreeMap<String, String>| m.values().filter(|s| own.song(s).is_some()).count();
    let (cats, games) = (there(&p.categories), there(&p.games));
    let everywhere = p.everywhere.as_ref().filter(|s| own.song(s).is_some());
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let theirs = match (cats, games) {
        (0, 0) => None,
        (c, 0) => Some(plural(c, "category", "categories")),
        (0, g) => Some(plural(g, "game", "games")),
        (c, g) => Some(format!("{} and {}", plural(c, "category", "categories"), plural(g, "game", "games"))),
    };
    Some(match (everywhere, theirs) {
        (Some(s), _) if p.priority == SongPriority::Everywhere => format!("“{s}” plays everywhere."),
        (Some(s), Some(o)) => {
            format!("“{s}” plays everywhere, except where a game or category has a song of its own ({o}).")
        }
        (Some(s), None) => format!("“{s}” plays everywhere."),
        (None, Some(o)) => format!("Songs of their own for {o} play there."),
        (None, None) => return None,
    })
}

/// Settings → Visuals: the app icon's row.
pub(crate) const APP_ICON: &str = "App icon";

/// The help of the App icon row: where the icon shows, what became of the app menu's icon, and
/// where a picture of one's own is chosen.
pub(crate) fn app_icon_help(st: &AppState) -> String {
    use crate::app_icon_app::MenuIcon;
    let menu = match st.menu_icon() {
        _ if st.missing_from_app_menu() => " Lodestar isn't in your app menu. You can add it in Settings → General.",
        MenuIcon::Shows(id) if id == st.app_icon_choice().id => " Your app menu shows it too.",
        MenuIcon::Missing => {
            " Lodestar found no icon of its own in your app menu, so that one stays as it is. An AppImage tool \
             keeps its own copy."
        }
        MenuIcon::Foreign => " The icon in your app menu wasn't put there by Lodestar, so it stays as it is.",
        MenuIcon::Failed(_) => " Lodestar couldn't change the app menu's icon.",
        MenuIcon::Checking | MenuIcon::Shows(_) | MenuIcon::Earlier => "",
    };
    let taskbar = st.taskbar_note().map(|n| format!(" {n}")).unwrap_or_default();
    format!(
        "{}{menu}{taskbar} To use a picture of your own, choose it in desktop mode: Settings → Appearance → App icon.",
        crate::app_icon_app::shown_where()
    )
}

/// Change one setting in the config (pure; saved by the caller).
pub(super) fn apply(cfg: &mut crate::config::Config, s: Setting) {
    let c = &mut cfg.controller;
    match s {
        Setting::Clock => c.show_clock = !c.show_clock,
        Setting::Battery => c.show_battery = !c.show_battery,
        Setting::MinimiseOnLaunch => cfg.minimize_on_launch = !cfg.minimize_on_launch,
        Setting::StartMode => {
            cfg.start_mode = match cfg.start_mode {
                StartMode::Controller => StartMode::Desktop,
                StartMode::Desktop => StartMode::Controller,
            }
        }
        Setting::Blur => c.set_blurred_backgrounds(c.blurred_backgrounds().next()),
        Setting::StoreClips => cfg.metadata.store_clips = !cfg.metadata.store_clips,
        Setting::StoreClipPrefer => cfg.metadata.store_clip_prefer = cfg.metadata.store_clip_prefer.next(),
        Setting::Darken => c.darken_background = !c.darken_background,
        Setting::Titles => c.show_titles = !c.show_titles,
        Setting::DarkenNotInstalled => c.darken_not_installed = !c.darken_not_installed,
        Setting::TextSize => c.text_size = c.text_size.next(),
        Setting::ShowPower(p) => p.toggle(&mut c.power),
        Setting::AllowQuit => c.allow_quit = !c.allow_quit,
        Setting::GuideLodestar => c.guide_opens_lodestar = !c.guide_opens_lodestar,
        Setting::PauseGame => c.pause_game = !c.pause_game,
        Setting::GuideDesktop => c.guide_opens_controller_mode = !c.guide_opens_controller_mode,
        Setting::HideCursor => c.hide_cursor = !c.hide_cursor,
        Setting::ForegroundOnly => c.background_input = !c.background_input,
        Setting::KeyboardPrompts => c.prompts_follow_input = !c.prompts_follow_input,
        Setting::Videos => c.theme_videos = !c.theme_videos,
        Setting::NavSounds => c.nav_sounds = c.nav_sounds.next(),
        Setting::Music => c.music = c.music.next(),
        Setting::Volume(d) => {
            c.volume = (c.volume.min(100) as i32 + d.signum() as i32 * 10).clamp(0, 100) as u8;
        }
        Setting::VideoSound => c.video_sound = !c.video_sound,
        Setting::VideoVolume(d) => {
            c.video_volume = (c.video_volume.min(100) as i32 + d.signum() as i32 * 10).clamp(0, 100) as u8;
        }
        // The picker runs in `apply_setting`.
        Setting::MusicFolder => {}
        Setting::MusicAuto => c.music_folder = None,
        // Per theme: `apply_setting` sets it.
        Setting::ThemeMusic => {}
        Setting::SongPriority => c.place_songs.priority = c.place_songs.priority.next(),
        // Chosen here: "Which button opens Lodestar's menu?" has nothing left to ask.
        Setting::MenuButton => (c.menu_button, c.menu_button_asked) = (c.menu_button.next(), true),
        Setting::Achievements => cfg.achievements.show = !cfg.achievements.show,
        Setting::AchievementCounts => cfg.achievements.library_counts = !cfg.achievements.library_counts,
        Setting::GamerCard => cfg.gamer_card.show = !cfg.gamer_card.show,
        Setting::GamerCardChip => cfg.gamer_card.home_chip = !cfg.gamer_card.home_chip,
        Setting::RandomAsks => c.random_asks = !c.random_asks,
        Setting::SaveBackups => cfg.save_backups.enabled = !cfg.save_backups.enabled,
        Setting::SavesMark => cfg.save_backups.show_mark = !cfg.save_backups.show_mark,
        Setting::SavesMarkPage => cfg.save_backups.mark_page = !cfg.save_backups.mark_page,
        Setting::SavesCloud(s) => {
            let on = cfg.save_backups.cloud_backed().contains(&s);
            cfg.save_backups.set_cloud(s, !on);
        }
        Setting::BlackoutController => cfg.screens.blackout_controller = !cfg.screens.blackout_controller,
        Setting::BlackoutPlaying => cfg.screens.blackout_playing = !cfg.screens.blackout_playing,
        // Per theme / with the screen list: `apply_setting` does them.
        Setting::GameBackground
        | Setting::AppIcon
        | Setting::ControllerScreen
        | Setting::IdentifyScreens
        | Setting::BlackoutChosen
        | Setting::BlackoutScreen(_) => {}
    }
}

// ------------------------------------------------------------------ mouse pointer

/// Controller mode hides the mouse pointer (setting) until the mouse moves; it hides again
/// after a few seconds without movement, or at once when the controller is used.
#[derive(Debug)]
pub(super) struct CursorHider {
    last_pos: Option<egui::Pos2>,
    /// Never moved yet: long ago (0.0 would count as a move when egui's clock starts, and
    /// schedule a frame 3 s after start for nothing).
    moved_at: f64,
}

impl Default for CursorHider {
    fn default() -> Self {
        CursorHider { last_pos: None, moved_at: f64::NEG_INFINITY }
    }
}

/// Seconds a still mouse pointer stays visible.
const CURSOR_IDLE_SECS: f64 = 3.0;

impl CursorHider {
    /// Per frame (controller mode). `navs`: the controller / keyboard was used this frame.
    pub fn frame(&mut self, ctx: &egui::Context, enabled: bool, navs: bool, now: f64) {
        let pos = ctx.input(|i| i.pointer.latest_pos());
        if pos.is_some() && pos != self.last_pos {
            if self.last_pos.is_some() {
                self.moved_at = now;
            }
            self.last_pos = pos;
        }
        if navs {
            self.moved_at = f64::NEG_INFINITY;
        }
        if !enabled {
            return;
        }
        let idle = now - self.moved_at;
        if idle >= CURSOR_IDLE_SECS {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(CURSOR_IDLE_SECS - idle + 0.05));
        }
    }
}

// ------------------------------------------------------------------ clock and battery

/// The theme shows a clock (then the status corner leaves the time to it). On a page the theme
/// draws, a clock in any of its views counts: a view without one was laid out without it (its
/// top-right corner may hold something else, like Shelf's "1 of 30"). `None`: a screen the
/// theme doesn't draw (the built-in details page, the empty library), which gets the corner.
pub(super) fn theme_has_clock(t: &crate::theme::model::ThemeFile, view: Option<ViewKind>) -> bool {
    use crate::theme::model::Element;
    view_has(t, view, |e| matches!(e, Element::DateTime { clock: true, .. }))
}

/// The theme shows the battery level itself (then the status corner leaves it to the theme);
/// views as for `theme_has_clock`.
pub(super) fn theme_has_battery(t: &crate::theme::model::ThemeFile, view: Option<ViewKind>) -> bool {
    use crate::theme::model::Element;
    view_has(
        t,
        view,
        |e| matches!(e, Element::Text { text, .. } if text.contains("system.battery") || text.contains("system.charging")),
    )
}

fn view_has(
    t: &crate::theme::model::ThemeFile,
    view: Option<ViewKind>,
    pred: impl Fn(&crate::theme::model::Element) -> bool,
) -> bool {
    view.is_some()
        && [Some(&t.collections), Some(&t.games), t.details.as_ref(), t.home.as_ref()]
            .into_iter()
            .flatten()
            .any(|v| v.elements.iter().any(|e| e.any_nested(&pred)))
}

/// "14:32" / "83 %" for the status corner of `view` (None: nothing to show).
pub(super) fn status_text(st: &AppState, battery: Option<(u8, bool)>, view: Option<ViewKind>) -> Option<String> {
    let c = &st.config.controller;
    let t = &st.controller_theme.file;
    let mut parts = vec![];
    if c.show_battery
        && !theme_has_battery(t, view)
        && let Some((pct, charging)) = battery
    {
        parts.push(if charging { format!("Charging {pct} %") } else { format!("Battery {pct} %") });
    }
    if c.show_clock && !theme_has_clock(t, view) {
        parts.push(crate::theme::render::bind::format_date(now_unix(), "%H:%M"));
    }
    (!parts.is_empty()).then(|| parts.join("   "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_battery_inside_a_stack_count() {
        let t = crate::theme::model::ThemeFile::parse(
            r#"
[[games.elements]]
type = "stack"
[[games.elements.children]]
type = "datetime"
clock = true
[[games.elements.children]]
type = "text"
text = "{system.battery}"
"#,
        )
        .unwrap();
        assert!(theme_has_clock(&t, Some(ViewKind::Games)));
        assert!(theme_has_battery(&t, Some(ViewKind::Games)));
        let plain = crate::theme::model::ThemeFile::parse("[[games.elements]]\ntype = \"stack\"").unwrap();
        assert!(!theme_has_clock(&plain, Some(ViewKind::Games)));
    }

    #[test]
    fn opening_at_login_cycles_through_the_tray_only_where_there_is_one() {
        use crate::autostart::OpenIn::*;
        assert_eq!(
            [next_open_in(Desktop, true), next_open_in(Controller, true), next_open_in(Tray, true)],
            [Controller, Tray, Desktop]
        );
        assert_eq!(
            [next_open_in(Desktop, false), next_open_in(Controller, false), next_open_in(Tray, false)],
            [Controller, Desktop, Desktop]
        );
    }

    #[test]
    fn every_setting_toggles_and_back() {
        let mut cfg = crate::config::Config::default();
        // Choosing the menu button in Settings also answers "Which button opens Lodestar's menu?".
        apply(&mut cfg, Setting::MenuButton);
        assert!(cfg.controller.menu_button_asked);
        assert_eq!(cfg.controller.menu_button, crate::config::MenuButton::Home);
        apply(&mut cfg, Setting::MenuButton);
        let before = format!("{cfg:?}");
        let all = [
            Setting::Clock,
            Setting::Battery,
            Setting::MinimiseOnLaunch,
            Setting::StartMode,
            Setting::Blur,
            Setting::StoreClips,
            Setting::StoreClipPrefer,
            Setting::Darken,
            Setting::Titles,
            Setting::DarkenNotInstalled,
            Setting::ShowPower(Power::Lock),
            Setting::AllowQuit,
            Setting::GuideLodestar,
            Setting::PauseGame,
            Setting::GuideDesktop,
            Setting::HideCursor,
            Setting::ForegroundOnly,
            Setting::KeyboardPrompts,
            Setting::Videos,
            Setting::MenuButton,
            Setting::Achievements,
            Setting::AchievementCounts,
            Setting::GamerCard,
            Setting::GamerCardChip,
            Setting::RandomAsks,
        ];
        for s in all {
            let a = format!("{cfg:?}");
            apply(&mut cfg, s);
            assert_ne!(format!("{cfg:?}"), a, "{s:?} changes something");
            apply(&mut cfg, s);
            assert_eq!(format!("{cfg:?}"), a, "{s:?} twice is a no-op");
        }
        // Sounds and music: Automatic → On → Off → Automatic.
        for s in [Setting::NavSounds, Setting::Music] {
            let a = format!("{cfg:?}");
            for _ in 0..2 {
                apply(&mut cfg, s);
                assert_ne!(format!("{cfg:?}"), a, "{s:?} changes something");
            }
            apply(&mut cfg, s);
            assert_eq!(format!("{cfg:?}"), a, "{s:?} three times goes round");
        }
        for _ in crate::config::TextSize::ALL {
            apply(&mut cfg, Setting::TextSize);
        }
        assert_eq!(format!("{cfg:?}"), before, "text size cycles round");
        // "Only use the controller when Lodestar is the active window" is the opposite of
        // background input (on by default).
        assert!(cfg.controller.background_input);
        apply(&mut cfg, Setting::ForegroundOnly);
        assert!(!cfg.controller.background_input);
        use crate::config::BlurredBackgrounds::*;
        let mut seen = vec![cfg.controller.blurred_backgrounds()];
        for _ in 0..2 {
            apply(&mut cfg, Setting::Blur);
            seen.push(cfg.controller.blurred_backgrounds());
        }
        assert_eq!(seen, [Blurred, Hidden, Blurred], "Blurred backgrounds: Blurred → Hidden → Blurred");
        apply(&mut cfg, Setting::Blur);
        // Hidden keeps the old switch off, so an earlier Lodestar shows them sharp.
        assert!(!cfg.controller.blur_background && cfg.controller.hide_blurred);
    }

    #[test]
    fn settings_tabs_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = ControllerUi::new();
        ui.open_settings(&st, 0.0);
        let labels =
            |ui: &ControllerUi| ui.menus.last().unwrap().items.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        assert!(labels(&ui).contains(&"Show the clock".to_string()));
        ui.settings_tab(&st, 3);
        assert!(labels(&ui).contains(&"Only use the controller when Lodestar is the active window".to_string()));
        let value = |ui: &ControllerUi, l: &str| {
            ui.menus.last().unwrap().items.iter().find(|i| i.label == l).and_then(|i| i.value.clone()).unwrap()
        };
        assert_eq!(value(&ui, "Only use the controller when Lodestar is the active window"), "Off");
        ui.menu_act(&mut st, Act::Setting(Setting::ForegroundOnly), 0.0);
        assert_eq!(value(&ui, "Only use the controller when Lodestar is the active window"), "On");
        let saved = crate::config::Config::load(&st.paths);
        assert!(!saved.controller.background_input);
        // LB / RB wrap around the tabs: LB from the first one goes to Lodestar's.
        ui.menu_nav(&mut st, Nav::PageDown, 0.0);
        assert_eq!(ui.menus.last().unwrap().tab, 4);
        ui.menu_nav(&mut st, Nav::PageDown, 0.0);
        assert_eq!(ui.menus.last().unwrap().tab, 5);
        assert!(labels(&ui).contains(&"About Lodestar".to_string()));
        ui.menu_nav(&mut st, Nav::PageDown, 0.0);
        assert_eq!(ui.menus.last().unwrap().tab, 0);
        ui.menu_nav(&mut st, Nav::PageUp, 0.0);
        assert_eq!(ui.menus.last().unwrap().tab, 5);
        ui.menu_nav(&mut st, Nav::PageUp, 0.0);
        ui.menu_nav(&mut st, Nav::PageUp, 0.0);
        assert_eq!(ui.menus.last().unwrap().tab, 3);
        // ← / → change values in the settings too.
        assert!(!st.config.controller.swap_ab);
        ui.menu_nav(&mut st, Nav::Right, 0.0);
        assert!(st.config.controller.swap_ab, "the first Input row is the swap switch");
        assert_eq!(value(&ui, "Swap confirm / back buttons"), "On");
    }

    #[test]
    fn audio_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = ControllerUi::new();
        ui.open_settings(&st, 0.0);
        ui.settings_tab(&st, 4);
        let labels =
            |ui: &ControllerUi| ui.menus.last().unwrap().items.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        let l = labels(&ui);
        assert_eq!(l[0], "Sounds and music are off", "says that both are off by default");
        assert!(l.contains(&"Navigation sounds".to_string()) && l.contains(&"Background music".to_string()));
        let value = |ui: &ControllerUi, l: &str| {
            ui.menus.last().unwrap().items.iter().find(|i| i.label == l).and_then(|i| i.value.clone()).unwrap()
        };
        assert_eq!(value(&ui, "Volume"), "70 %");
        assert_eq!(value(&ui, "Music folder"), "Automatic");
        // Move to Volume, → louder, ← ← quieter.
        let row = ui.menus.last().unwrap().items.iter().position(|i| i.label == "Volume").unwrap();
        ui.menus.last_mut().unwrap().sel = row;
        ui.menu_nav(&mut st, Nav::Right, 0.0);
        assert_eq!(st.config.controller.volume, 80);
        ui.menu_nav(&mut st, Nav::Left, 0.0);
        ui.menu_nav(&mut st, Nav::Left, 0.0);
        assert_eq!(value(&ui, "Volume"), "60 %");
        for _ in 0..12 {
            ui.menu_nav(&mut st, Nav::Left, 0.0);
        }
        assert_eq!(st.config.controller.volume, 0, "stops at 0");
        // A chosen folder shows by name and can go back to automatic.
        st.config.controller.music_folder = Some("/home/u/Music/Retro".into());
        ui.refresh_settings(&st);
        assert_eq!(value(&ui, "Music folder"), "Retro");
        assert!(labels(&ui).contains(&"Use the automatic music folder".to_string()));
        apply(&mut st.config, Setting::MusicAuto);
        assert_eq!(st.config.controller.music_folder, None);
        assert_eq!(st.config.controller.music, crate::config::AudioMode::Auto, "unchanged by the folder");
    }

    /// Settings → Audio with songs added in Add music: Automatic plays them, "Where the music
    /// comes from" says so without naming another app's folder, and a theme with music of its
    /// own offers them instead or as well.
    #[test]
    fn audio_tab_with_songs_added() {
        use crate::config::YourSongs;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = ControllerUi::new();
        let open = |ui: &mut ControllerUi, st: &AppState| {
            ui.open_settings(st, 0.0);
            ui.settings_tab(st, 4);
        };
        let info = |ui: &ControllerUi, l: &str| {
            ui.menus.last().unwrap().items.iter().find(|i| i.label == l).and_then(|i| i.value.clone())
        };
        let has = |ui: &ControllerUi, l: &str| ui.menus.last().unwrap().items.iter().any(|i| i.label == l);
        // Nothing added and music on: it says how to add some.
        st.config.controller.music = crate::config::AudioMode::On;
        open(&mut ui, &st);
        let text = info(&ui, "Where the music comes from").unwrap();
        assert_eq!(text, "No songs added yet. Add music in desktop mode.");
        let row = ui.menus.last().unwrap().items.iter().find(|i| i.label == ADD_MUSIC).expect("listed");
        assert_eq!(row.act, Some(Act::AddMusicInDesktop));
        assert!(!has(&ui, THEME_MUSIC), "the theme has no music of its own: nothing to choose");
        // Songs added: Automatic plays them with a theme without music.
        st.config.controller.music = crate::config::AudioMode::Auto;
        crate::test_support::write_file(&st.own_music.dir.join("a.mp3"), b"x");
        st.own_music.refresh();
        open(&mut ui, &st);
        assert_eq!(info(&ui, "Background music").as_deref(), Some("Automatic (on)"));
        let text = info(&ui, "Where the music comes from").unwrap();
        assert!(text.starts_with("The songs you've added, in random order."), "{text}");
        assert!(!text.contains("ES-DE"), "{text}");
        // A theme with its own music: it keeps it, and offers your songs instead or as well.
        assert_eq!(
            music_text(true, &Default::default(), false, true, Some(3)),
            "The theme's own music, in random order. 3 songs in all."
        );
        assert_eq!(
            music_text(true, &Default::default(), false, false, Some(3)),
            "The theme's own music, in random order. 3 songs in all. Add your own songs in desktop mode: Add music."
        );
        let both = crate::config::ThemeMusic { yours: YourSongs::AsWell, songs: None };
        assert_eq!(
            music_text(true, &both, true, true, None),
            "The theme's own music and the songs you've added, in random order."
        );
        let none = crate::config::ThemeMusic { yours: YourSongs::No, songs: Some(vec![]) };
        assert!(music_text(false, &none, false, true, Some(0)).starts_with("No songs are picked"), "never blank");
        let mut file = st.controller_theme.file.clone();
        file.music.push("music".into());
        st.controller_theme = std::sync::Arc::new(crate::theme::Theme::new("musical", file, None));
        open(&mut ui, &st);
        assert_eq!(info(&ui, THEME_MUSIC).as_deref(), Some("Its own music"));
        let row = ui.menus.last().unwrap().items.iter().position(|i| i.label == THEME_MUSIC).unwrap();
        ui.menus.last_mut().unwrap().sel = row;
        ui.menu_nav(&mut st, Nav::Right, 0.0);
        assert_eq!(st.config.controller.theme_music("musical").yours, YourSongs::Instead);
        assert_eq!(info(&ui, THEME_MUSIC).as_deref(), Some("Your songs instead"));
        assert_eq!(
            st.config.controller.theme_music(&crate::config::ControllerConfig::default().theme).yours,
            YourSongs::No,
            "kept per theme"
        );
        // The shortcut opens Add music in desktop mode.
        ui.menu_act(&mut st, Act::AddMusicInDesktop, 0.0);
        assert_eq!(st.desktop_open, Some(crate::app::DesktopOpen::AddMusic));
    }

    /// Settings → Visuals: "Game video sound" is off, its volume shows once on and goes up and
    /// down a step with → / ←; with theme videos off there is nothing to hear and no row.
    #[test]
    fn game_video_sound_in_visuals() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = ControllerUi::new();
        ui.open_settings(&st, 0.0);
        ui.settings_tab(&st, 1);
        let labels =
            |ui: &ControllerUi| ui.menus.last().unwrap().items.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        let value = |ui: &ControllerUi, l: &str| {
            ui.menus.last().unwrap().items.iter().find(|i| i.label == l).and_then(|i| i.value.clone()).unwrap()
        };
        let l = labels(&ui);
        let at = |l: &[String], s: &str| l.iter().position(|x| x == s).unwrap();
        let sound = at(&l, GAME_VIDEO_SOUND);
        assert!(at(&l, "Theme videos") < sound && sound < at(&l, ADD_VIDEOS), "with the other video rows: {l:?}");
        assert_eq!(value(&ui, GAME_VIDEO_SOUND), "Off");
        assert!(!l.contains(&GAME_VIDEO_VOLUME.to_string()), "no volume while off");
        let row = at(&l, GAME_VIDEO_SOUND);
        ui.menus.last_mut().unwrap().sel = row;
        ui.menu_nav(&mut st, Nav::Accept, 0.0);
        assert!(st.config.controller.video_sound);
        assert_eq!(value(&ui, GAME_VIDEO_SOUND), "On");
        assert_eq!(value(&ui, GAME_VIDEO_VOLUME), "70 %");
        ui.menus.last_mut().unwrap().sel = at(&labels(&ui), GAME_VIDEO_VOLUME);
        ui.menu_nav(&mut st, Nav::Right, 0.0);
        assert_eq!(st.config.controller.video_volume, 80);
        ui.menu_nav(&mut st, Nav::Left, 0.0);
        ui.menu_nav(&mut st, Nav::Left, 0.0);
        assert_eq!(value(&ui, GAME_VIDEO_VOLUME), "60 %");
        assert_eq!(st.config.controller.volume, 70, "the sounds' volume stays");
        let saved = crate::config::Config::load(&st.paths);
        assert!(saved.controller.video_sound && saved.controller.video_volume == 60, "saved");
        st.config.controller.theme_videos = false;
        ui.refresh_settings(&st);
        let l = labels(&ui);
        assert!(!l.contains(&GAME_VIDEO_SOUND.to_string()) && !l.contains(&GAME_VIDEO_VOLUME.to_string()));
    }

    /// Settings → Visuals → App icon goes round the built-in icons, then the picture chosen in
    /// desktop mode, and back to the default; its help says where a picture is chosen.
    #[test]
    fn app_icon_goes_round_the_choices() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let row = |st: &AppState| {
            let items = ControllerUi::settings_items(st, 1);
            let i = items.into_iter().find(|i| i.label == APP_ICON).expect("listed");
            assert_eq!(i.act, Some(Act::Setting(Setting::AppIcon)));
            (i.value.unwrap_or_default(), i.help.unwrap_or_default())
        };
        let (value, help) = row(&st);
        assert_eq!(value, "Aurora");
        assert!(help.contains("desktop mode"), "{help}");
        let mut ui = ControllerUi::new();
        let mut seen = vec![];
        for _ in crate::icon::BUILTINS {
            ui.apply_setting(&mut st, Setting::AppIcon);
            seen.push(row(&st).0);
        }
        assert_eq!(seen[..3], ["Star chart", "Star chart bold", "Dusk"]);
        assert_eq!(seen.last().map(String::as_str), Some("Aurora"), "round to the first");
        assert_eq!(st.config.app_icon, "aurora", "the default again");
        let src = dir.path().join("mine.png");
        image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 9, 200, 255])).save(&src).unwrap();
        st.use_own_app_icon(crate::icon::custom::read(&src).unwrap()).unwrap();
        assert_eq!(row(&st).0, "Your image");
        ui.apply_setting(&mut st, Setting::AppIcon);
        assert_eq!(row(&st).0, "Aurora", "after the picture, the first again");
    }

    /// Settings → Visuals → Add videos switches to desktop mode and asks it to open the screen.
    #[test]
    fn add_videos_opens_in_desktop_mode() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let items = ControllerUi::settings_items(&st, 1);
        let row = items.iter().find(|i| i.label == ADD_VIDEOS).expect("listed");
        assert_eq!(row.act, Some(Act::AddVideosInDesktop(false)));
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut st, Act::AddVideosInDesktop(true), 0.0);
        assert_eq!(st.desktop_open, Some(crate::app::DesktopOpen::ReviewFoundVideos));
        assert_eq!(st.pending_mode_for_test(), Some(crate::app::Mode::Desktop));
    }

    /// "Game background" is listed for a theme that names the game's background, and each
    /// press keeps the next choice for that theme, by its identity.
    #[test]
    fn game_background_is_kept_for_the_theme_drawn() {
        use crate::config::GameBackground;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let row = |st: &AppState| {
            ControllerUi::settings_items(st, 1)
                .into_iter()
                .find(|i| i.act == Some(Act::Setting(Setting::GameBackground)))
                .and_then(|i| i.value)
        };
        let key = crate::theme::builtin::SOURCES[0].0;
        let plain =
            crate::theme::model::ThemeFile::parse("[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\n");
        st.controller_theme = std::sync::Arc::new(crate::theme::Theme::new(key, plain.unwrap(), None));
        assert_eq!(row(&st), None, "a theme that doesn't name it offers no choice");
        let named =
            crate::theme::model::ThemeFile::parse("[[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\n");
        st.controller_theme = std::sync::Arc::new(crate::theme::Theme::new(key, named.unwrap(), None));
        assert_eq!(row(&st).as_deref(), Some("Theme's choice"));
        // Both new look choices say they are still being tried out.
        let labels: Vec<String> = ControllerUi::settings_items(&st, 1).into_iter().map(|i| i.label).collect();
        for name in ["Game background (experimental)", "Blurred backgrounds (experimental)"] {
            assert!(labels.iter().any(|l| l == name), "{name} in {labels:?}");
        }
        let mut ui = ControllerUi::new();
        ui.apply_setting(&mut st, Setting::GameBackground);
        assert_eq!(row(&st).as_deref(), Some("Video"));
        let identity = crate::theme::model::ident::builtin_identity(key);
        assert_eq!(st.config.controller.game_background(&identity), GameBackground::Video);
        let saved = crate::config::Config::load(&st.paths);
        assert_eq!(saved.controller.game_background(&identity), GameBackground::Video, "saved");
        // The renderer gets it with the controller's other view options.
        assert_eq!(ui.view_opts(&st).game_background, GameBackground::Video);
    }
}
