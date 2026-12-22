//! Controller-mode settings: theme, fullscreen, the side lists, text size, the power menu and
//! button prompts.

use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerConfig {
    /// Theme name used in controller mode.
    pub theme: String,
    /// The identity of that theme (`ThemeInfo::identity`), which finds it after its folder is
    /// renamed. `theme` decides when both name a theme.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub theme_id: String,
    /// Fullscreen when in controller mode.
    pub fullscreen: bool,
    /// Theme variant (themes can offer several).
    pub variant: Option<String>,
    /// The theme's colour scheme (`[color_schemes]`; None: its own colours).
    pub color_scheme: Option<String>,
    /// Swap A/B (Nintendo layout).
    pub swap_ab: bool,
    /// Initial repeat delay / repeat interval for held directions, ms.
    pub repeat_delay_ms: u64,
    pub repeat_interval_ms: u64,
    /// Show the quit option in the quick menu (disable for kiosk setups).
    pub allow_quit: bool,
    /// The menu button in desktop mode switches to controller mode. On for a new install
    /// (`Config::load` without a config file); settings from before it was on there read a
    /// missing line as off and keep it, since on their desktop the button may be meant for
    /// Steam. (In controller mode the menu button always opens and closes the quick menu; this
    /// switch doesn't apply there.)
    pub guide_opens_controller_mode: bool,
    /// Which controller's labels button prompts show. `auto` follows the pad last used.
    pub button_prompts: ButtonPrompts,
    /// Button prompts show keyboard keys while the keyboard or mouse is in use, the pad's
    /// buttons again from its first press. Off: always the pad's buttons.
    pub prompts_follow_input: bool,
    /// The menu button (Home or the combination) brings Lodestar to the front (from the tray,
    /// minimised or behind other windows); while a game runs it opens the in-game menu.
    pub guide_opens_lodestar: bool,
    /// The in-game menu offers "Pause game" (and the desktop's status bar a Pause button): the
    /// game's processes are stopped (SIGSTOP) until it is resumed, its play time with them.
    /// Off unless turned on (online games, anti-cheat and sound can take it badly); left out
    /// of config.toml while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pause_game: bool,
    /// The controller drives Lodestar even when another window is active (no game running).
    /// While a game runs this never applies: only the Guide button gets through then.
    /// Settings: "Only use the controller when Lodestar is the active window" = the opposite.
    pub background_input: bool,
    /// The controller moves around desktop mode too (library, menus, dialogs), only while
    /// Lodestar is the active window and no game runs (input/gate.rs `desktop_pad`).
    pub desktop_navigation: bool,
    /// Hide the mouse pointer in controller mode until the mouse moves.
    pub hide_cursor: bool,
    /// Controller mode shows the time / the battery level (laptops, handhelds).
    pub show_clock: bool,
    pub show_battery: bool,
    /// Controller mode visuals (the layout reads these).
    ///
    /// `blur_background` off reads as "Blurred backgrounds: Hidden"; it was "draw them sharp"
    /// before that choice went.
    pub blur_background: bool,
    /// "Blurred backgrounds: Hidden": a theme's blurred pictures aren't drawn at all. Kept
    /// with `blur_background` off, so an earlier Lodestar without this switch shows them sharp.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_blurred: bool,
    pub darken_background: bool,
    pub show_titles: bool,
    pub darken_not_installed: bool,
    pub text_size: TextSize,
    /// Power options shown in the controller menu.
    pub power: PowerItems,
    /// What opens Lodestar's menu: a button combination (`menu_combo`) or Home.
    pub menu_button: MenuButton,
    /// The button combination held to open Lodestar's menu (when `menu_button` is Combo).
    pub menu_combo: MenuCombo,
    /// "Which button opens Lodestar's menu?" was answered (asked once, on the first press).
    pub menu_button_asked: bool,
    /// Settings → Audio: navigation sounds (the theme's, else Lodestar's own clicks).
    /// Automatic = on when the controller theme brings its own sounds.
    pub nav_sounds: AudioMode,
    /// Settings → Audio: background music (the theme's, the automatic music folder or `music_folder`).
    /// Automatic = on when the controller theme brings its own music.
    pub music: AudioMode,
    /// Sound and music volume, percent.
    pub volume: u8,
    /// Music folder chosen in Settings → Audio (None = automatic).
    pub music_folder: Option<String>,
    /// The music each controller theme plays from the songs added in Add music (theme key →
    /// choice). A theme left out keeps the default: a theme with its own music plays it, one
    /// without plays all the added songs.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub theme_music: std::collections::BTreeMap<String, ThemeMusic>,
    /// Songs chosen for places in controller mode: everywhere, a category, a game (Add music →
    /// "Songs for games and categories"). Nothing chosen: the music above plays as before.
    #[serde(skip_serializing_if = "PlaceSongs::is_empty")]
    pub place_songs: PlaceSongs,
    /// Settings → Visuals: play theme videos (needs ffmpeg; otherwise the still picture shows).
    pub theme_videos: bool,
    /// Settings → Visuals: the selected game's own video is heard while it plays (controller
    /// mode, nothing else open). Off by default.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub video_sound: bool,
    /// Its volume, percent (apart from the sounds' and music's).
    #[serde(skip_serializing_if = "is_default_video_volume")]
    pub video_volume: u8,
    /// The Random button (the right stick pressed in, R) asks "Pick a random game?" first.
    /// Off from that box's "Don't ask again"; Settings → Input turns it on again.
    pub random_asks: bool,
    /// The games lists' Sort by (None: each list's own order) and Reverse order, kept between
    /// launches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<SortBy>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sort_descending: bool,
    /// Settings → Categories: which categories controller mode lists.
    #[serde(skip_serializing_if = "Categories::is_empty")]
    pub categories: Categories,
    /// Older versions: what the Home button did while a Steam game ran. Read once into
    /// `menu_button` (see `Config::sanitized`), never written.
    #[serde(skip_serializing)]
    pub steam_home: Option<SteamHome>,
    /// Theme animations (transitions) show their end state at once. None = follow the
    /// desktop's own "no animations" setting (KDE: animation speed "Instant").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    /// The player's own choices per controller theme ("Your choices for <theme>"), by the
    /// theme's identity (`theme::identities`), so they stay when the theme updates and a copy
    /// of it can't take them. Never in the theme's own folder.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub theme_choices: BTreeMap<String, ThemeChoices>,
}

/// What the player chose for one theme. Every choice left at the theme's own is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeChoices {
    #[serde(skip_serializing_if = "GameBackground::is_theme")]
    pub game_background: GameBackground,
}

impl ThemeChoices {
    pub fn is_empty(&self) -> bool {
        *self == ThemeChoices::default()
    }
}

/// "Blurred backgrounds": how a theme's blurred pictures show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurredBackgrounds {
    /// As the theme draws them.
    Blurred,
    /// Not drawn: the screen shows what is behind them.
    Hidden,
}

impl BlurredBackgrounds {
    /// The setting's name wherever it is listed. Experimental: still being tried out.
    pub const TITLE: &'static str = "Blurred backgrounds (experimental)";

    pub const ALL: [BlurredBackgrounds; 2] = [BlurredBackgrounds::Blurred, BlurredBackgrounds::Hidden];

    pub fn label(self) -> &'static str {
        match self {
            BlurredBackgrounds::Blurred => "Blurred",
            BlurredBackgrounds::Hidden => "Hidden",
        }
    }

    pub fn next(self) -> BlurredBackgrounds {
        let i = BlurredBackgrounds::ALL.iter().position(|b| *b == self).unwrap_or(0);
        BlurredBackgrounds::ALL[(i + 1) % BlurredBackgrounds::ALL.len()]
    }
}

/// "Game background": what a theme's `{game.backdrop}` shows first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GameBackground {
    /// As the theme says.
    #[default]
    Theme,
    /// The game's own video when it has one, then the theme's pictures.
    Video,
    /// The game's background picture (its hero), no video.
    Picture,
    /// The game's cover, no video.
    Cover,
}

impl GameBackground {
    pub const ALL: [GameBackground; 4] =
        [GameBackground::Theme, GameBackground::Video, GameBackground::Picture, GameBackground::Cover];

    pub fn is_theme(&self) -> bool {
        *self == GameBackground::Theme
    }

    pub fn next(self) -> GameBackground {
        let i = GameBackground::ALL.iter().position(|g| *g == self).unwrap_or(0);
        GameBackground::ALL[(i + 1) % GameBackground::ALL.len()]
    }
}

// A value a later Lodestar writes reads as the theme's own choice, so the settings still load.
impl<'de> Deserialize<'de> for GameBackground {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let t = String::deserialize(d)?;
        Ok(GameBackground::ALL.into_iter().find(|g| format!("{g:?}").eq_ignore_ascii_case(&t)).unwrap_or_default())
    }
}

/// Settings → Categories: the player's changes to the categories controller mode lists, by
/// collection key ("steam", "recent", "pc", "platform:pc_linux", "coll:7"). A key the library
/// doesn't have (a store that was removed) is simply not shown. All games is always listed.
/// Each library add-on is a category of its own ("addon:dlsite"); "addon" is the one category
/// earlier versions had for all of them, and a player who hid it still has every add-on's
/// category hidden until they show one (see [`Categories::shows`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Categories {
    /// Categories listed by default that the player hid.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// Categories not listed by default that the player asked for (PC, PC (Linux) …).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
}

impl Categories {
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty() && self.added.is_empty()
    }

    /// Is the category `key` listed? `default`: listed when the player chose nothing.
    pub fn shows(&self, key: &str, default: bool) -> bool {
        if self.default_for(key, default) {
            !self.hidden.iter().any(|k| k == key)
        } else {
            self.added.iter().any(|k| k == key)
        }
    }

    /// List the category `key` or not. Only differences from the default are kept, so a
    /// category back at its default leaves no trace.
    pub fn set(&mut self, key: &str, default: bool, show: bool) {
        let default = self.default_for(key, default);
        self.hidden.retain(|k| k != key);
        self.added.retain(|k| k != key);
        if show != default {
            let list = if default { &mut self.hidden } else { &mut self.added };
            list.push(key.to_string());
        }
    }

    /// The old all-add-ons category ("addon") still speaks for every add-on's category: while
    /// the player has it hidden, none is listed by default; while they have it added, each is.
    /// The choice stays as it was, so an earlier Lodestar still reads it.
    fn default_for(&self, key: &str, default: bool) -> bool {
        let old = |list: &[String]| key.starts_with("addon:") && list.iter().any(|k| k == "addon");
        if old(&self.hidden) { false } else { default || old(&self.added) }
    }
}

/// Controller settings → Visuals → Text size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
    Larger,
}

impl TextSize {
    pub const ALL: [TextSize; 4] = [TextSize::Small, TextSize::Normal, TextSize::Large, TextSize::Larger];

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Normal => "Normal",
            TextSize::Large => "Large",
            TextSize::Larger => "Extra large",
        }
    }

    /// Multiplier for controller-mode text.
    pub fn factor(self) -> f32 {
        match self {
            TextSize::Small => 0.88,
            TextSize::Normal => 1.0,
            TextSize::Large => 1.15,
            TextSize::Larger => 1.3,
        }
    }

    pub fn next(self) -> TextSize {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(1);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// Controller settings → Menus: which power options the controller menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerItems {
    pub shutdown: bool,
    pub restart: bool,
    pub suspend: bool,
    pub lock: bool,
    pub logout: bool,
}

impl Default for PowerItems {
    fn default() -> Self {
        PowerItems { shutdown: true, restart: true, suspend: true, lock: false, logout: false }
    }
}

/// Settings → Controller → Button prompts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonPrompts {
    /// The style of the gamepad used last (Xbox without one).
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Nintendo,
}

impl ButtonPrompts {
    pub const ALL: [ButtonPrompts; 4] =
        [ButtonPrompts::Auto, ButtonPrompts::Xbox, ButtonPrompts::PlayStation, ButtonPrompts::Nintendo];

    pub fn label(self) -> &'static str {
        match self {
            ButtonPrompts::Auto => "Automatic",
            ButtonPrompts::Xbox => "Xbox",
            ButtonPrompts::PlayStation => "PlayStation",
            ButtonPrompts::Nintendo => "Nintendo",
        }
    }

    /// The style to draw: a manual choice always wins; `auto` uses `detected()` (the pad in
    /// use), Xbox without one.
    pub fn resolve(self, detected: impl FnOnce() -> Option<crate::input::ButtonStyle>) -> crate::input::ButtonStyle {
        use crate::input::ButtonStyle as S;
        match self {
            ButtonPrompts::Auto => detected().unwrap_or_default(),
            ButtonPrompts::Xbox => S::Xbox,
            ButtonPrompts::PlayStation => S::PlayStation,
            ButtonPrompts::Nintendo => S::Nintendo,
        }
    }

    pub fn next(self) -> ButtonPrompts {
        let i = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

impl ControllerConfig {
    /// The player's "Game background" for the theme with this identity.
    pub fn game_background(&self, identity: &str) -> GameBackground {
        self.theme_choices.get(identity).map(|c| c.game_background).unwrap_or_default()
    }

    /// Set it; the theme's own choice leaves no entry behind.
    pub fn set_game_background(&mut self, identity: &str, g: GameBackground) {
        let c = self.theme_choices.entry(identity.to_string()).or_default();
        c.game_background = g;
        if c.is_empty() {
            self.theme_choices.remove(identity);
        }
    }

    /// "Blurred backgrounds", from the two switches that keep it. Either one says Hidden: the
    /// old "Blur the background" off, and the "Sharp" choice it became, read as Hidden now.
    pub fn blurred_backgrounds(&self) -> BlurredBackgrounds {
        if self.hide_blurred || !self.blur_background {
            BlurredBackgrounds::Hidden
        } else {
            BlurredBackgrounds::Blurred
        }
    }

    /// A theme's blurred pictures (and those of Lodestar's own pages) are left out.
    pub fn hides_blurred(&self) -> bool {
        self.blurred_backgrounds() == BlurredBackgrounds::Hidden
    }

    pub fn set_blurred_backgrounds(&mut self, b: BlurredBackgrounds) {
        self.blur_background = b == BlurredBackgrounds::Blurred;
        self.hide_blurred = b == BlurredBackgrounds::Hidden;
    }

    /// Navigation sounds play with this theme.
    pub fn sounds_enabled(&self, theme: &crate::theme::model::ThemeFile) -> bool {
        self.nav_sounds.enabled(!theme.sounds.is_empty())
    }

    /// Background music plays with this theme. `yours`: songs added in Add music play with it
    /// (so Automatic plays them too).
    pub fn music_enabled(&self, theme: &crate::theme::model::ThemeFile, yours: bool) -> bool {
        self.music.enabled(!theme.music.is_empty() || yours)
    }

    /// The music folder chosen in Settings → Audio, if one is.
    pub fn chosen_music_folder(&self) -> Option<&str> {
        self.music_folder.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    /// The music chosen for the controller theme `key` (the default when none was).
    pub fn theme_music(&self, key: &str) -> ThemeMusic {
        self.theme_music.get(key).cloned().unwrap_or_default()
    }

    /// Choose the music for the theme `key`; the default is left out of the settings file.
    pub fn set_theme_music(&mut self, key: &str, m: ThemeMusic) {
        if m == ThemeMusic::default() {
            self.theme_music.remove(key);
        } else {
            self.theme_music.insert(key.to_string(), m);
        }
    }
}

/// For a theme with its own music: whether the songs added in Add music play too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YourSongs {
    /// Only the theme's own music.
    #[default]
    No,
    /// Your songs instead of the theme's music.
    Instead,
    /// The theme's music and your songs.
    AsWell,
}

/// The music a controller theme plays (Add music → "Music for the theme").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeMusic {
    /// A theme with its own music: whether your songs play instead of it or as well.
    #[serde(skip_serializing_if = "is_default_yours")]
    pub yours: YourSongs,
    /// The added songs it plays (their file names); absent = all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub songs: Option<Vec<String>>,
}

impl YourSongs {
    pub const ALL: [YourSongs; 3] = [YourSongs::No, YourSongs::Instead, YourSongs::AsWell];

    /// "Music for this theme" (a theme with its own music).
    pub fn label(self) -> &'static str {
        match self {
            YourSongs::No => "Its own music",
            YourSongs::Instead => "Your songs instead",
            YourSongs::AsWell => "Its music and your songs",
        }
    }

    /// Settings: its own → yours instead → both → its own.
    pub fn next(self) -> YourSongs {
        match self {
            YourSongs::No => YourSongs::Instead,
            YourSongs::Instead => YourSongs::AsWell,
            YourSongs::AsWell => YourSongs::No,
        }
    }
}

fn is_default_yours(y: &YourSongs) -> bool {
    *y == YourSongs::No
}

/// Songs from Lodestar's music folder chosen for places in controller mode, each by its name in
/// the folder (`OwnMusic::name`). A song no longer in the folder is passed over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaceSongs {
    /// Plays everywhere a game or category has no song of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub everywhere: Option<String>,
    /// By category (`Collection::key`: "installed", "steam", "platform:sony_playstation2", …).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<String, String>,
    /// By game (`music::game_key`: its store and the store's id for it, which stay the same
    /// across scans).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<String, String>,
    /// Which song plays when more than one fits.
    #[serde(skip_serializing_if = "SongPriority::is_default")]
    pub priority: SongPriority,
}

impl PlaceSongs {
    pub fn is_empty(&self) -> bool {
        *self == PlaceSongs::default()
    }

    /// Any song chosen for a place (the priority alone isn't one).
    pub fn any(&self) -> bool {
        self.everywhere.is_some() || !self.categories.is_empty() || !self.games.is_empty()
    }

    /// The song chosen for `place`.
    pub fn get(&self, place: &SongFor) -> Option<&str> {
        match place {
            SongFor::Everywhere => self.everywhere.as_deref(),
            SongFor::Category(k) => self.categories.get(k).map(String::as_str),
            SongFor::Game(k) => self.games.get(k).map(String::as_str),
        }
    }

    /// Choose `song` for `place` (None: no song of its own; left out of the settings file).
    pub fn choose(&mut self, place: &SongFor, song: Option<String>) {
        let (map, key) = match place {
            SongFor::Everywhere => {
                self.everywhere = song;
                return;
            }
            SongFor::Category(k) => (&mut self.categories, k),
            SongFor::Game(k) => (&mut self.games, k),
        };
        match song {
            Some(s) => {
                map.insert(key.clone(), s);
            }
            None => {
                map.remove(key);
            }
        }
    }
}

/// A place a song can be chosen for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SongFor {
    Everywhere,
    /// `Collection::key`.
    Category(String),
    /// `music::game_key`.
    Game(String),
}

/// When a game, its category and everywhere all have a song: which one plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SongPriority {
    /// The game's, else the category's, else the one for everywhere.
    #[default]
    Specific,
    /// The one for everywhere, whatever the game or category.
    Everywhere,
}

impl SongPriority {
    pub const ALL: [SongPriority; 2] = [SongPriority::Specific, SongPriority::Everywhere];

    fn is_default(&self) -> bool {
        *self == SongPriority::Specific
    }

    /// "When songs overlap".
    pub fn label(self) -> &'static str {
        match self {
            SongPriority::Specific => "The game's or category's song",
            SongPriority::Everywhere => "The song for everywhere",
        }
    }

    pub fn next(self) -> SongPriority {
        match self {
            SongPriority::Specific => SongPriority::Everywhere,
            SongPriority::Everywhere => SongPriority::Specific,
        }
    }
}

/// "Game video volume" until changed.
pub const DEFAULT_VIDEO_VOLUME: u8 = 70;

fn is_default_video_volume(v: &u8) -> bool {
    *v == DEFAULT_VIDEO_VOLUME
}

impl Default for ControllerConfig {
    fn default() -> Self {
        ControllerConfig {
            theme: "Lodestar".into(),
            theme_id: String::new(),
            fullscreen: true,
            variant: None,
            color_scheme: None,
            swap_ab: false,
            repeat_delay_ms: 380,
            repeat_interval_ms: 70,
            allow_quit: true,
            guide_opens_controller_mode: false,
            button_prompts: ButtonPrompts::Auto,
            prompts_follow_input: false,
            guide_opens_lodestar: true,
            pause_game: false,
            background_input: true,
            desktop_navigation: true,
            hide_cursor: true,
            show_clock: true,
            show_battery: true,
            blur_background: true,
            hide_blurred: false,
            darken_background: true,
            show_titles: true,
            darken_not_installed: true,
            text_size: TextSize::Normal,
            power: PowerItems::default(),
            menu_button: MenuButton::Combo,
            menu_combo: MenuCombo::STICKS,
            menu_button_asked: false,
            nav_sounds: AudioMode::Auto,
            music: AudioMode::Auto,
            volume: 70,
            music_folder: None,
            theme_music: Default::default(),
            place_songs: Default::default(),
            theme_videos: true,
            video_sound: false,
            video_volume: DEFAULT_VIDEO_VOLUME,
            random_asks: true,
            sort: None,
            sort_descending: false,
            categories: Categories::default(),
            steam_home: None,
            reduce_motion: None,
            theme_choices: BTreeMap::new(),
        }
    }
}
