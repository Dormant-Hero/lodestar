//! User configuration (`~/.config/lodestar/config.toml`) and standard paths.
//!
//! CONTRACT: add fields with `#[serde(default)]` so old config files keep loading.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// Settings of one area each, in sibling files; their items are re-exported here.
mod controller;
mod desktop;
mod emulation;
mod menu_button;
mod panel_widths;
mod source_list;
pub use controller::*;
pub use desktop::*;
pub use emulation::*;
pub use menu_button::{MenuButton, MenuCombo, PadButton, SteamHome};
pub use panel_widths::{DesktopThemeChoices, SidePanel};
pub use source_list::{Named, SourceList};

/// Settings → Audio: navigation sounds / music.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioMode {
    /// On when the controller theme brings its own, else off.
    #[default]
    Auto,
    On,
    Off,
}

impl AudioMode {
    /// Plays, given whether the theme has its own sounds / music.
    pub fn enabled(self, theme_has: bool) -> bool {
        match self {
            AudioMode::Auto => theme_has,
            AudioMode::On => true,
            AudioMode::Off => false,
        }
    }

    /// Settings: Automatic → On → Off → Automatic.
    pub fn next(self) -> AudioMode {
        match self {
            AudioMode::Auto => AudioMode::On,
            AudioMode::On => AudioMode::Off,
            AudioMode::Off => AudioMode::Auto,
        }
    }

    /// "Automatic (on)" / "On" / "Off".
    pub fn label(self, theme_has: bool) -> &'static str {
        match (self, theme_has) {
            (AudioMode::Auto, true) => "Automatic (on)",
            (AudioMode::Auto, false) => "Automatic (off)",
            (AudioMode::On, _) => "On",
            (AudioMode::Off, _) => "Off",
        }
    }
}

// 0.13.0 saved these as booleans, `false` by default: that becomes Automatic (nobody chose
// "off" on purpose then — it was the only default), `true` stays On.
impl<'de> Deserialize<'de> for AudioMode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Bool(true) => AudioMode::On,
            Raw::Bool(false) => AudioMode::Auto,
            Raw::Text(t) => match t.to_ascii_lowercase().as_str() {
                "on" => AudioMode::On,
                "off" => AudioMode::Off,
                _ => AudioMode::Auto,
            },
        })
    }
}

pub const APP_ID: &str = "lodestar";

/// Standard locations. Override the root with `LODESTAR_HOME` (used by tests/screenshots):
/// then config/data/cache all live under that directory.
#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl Paths {
    pub fn detect() -> Paths {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
        if let Some(root) = std::env::var_os("LODESTAR_HOME") {
            let root = PathBuf::from(root);
            return Paths {
                home,
                config_dir: root.join("config"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
            };
        }
        let config = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
        let data = dirs::data_dir().unwrap_or_else(|| home.join(".local/share"));
        let cache = dirs::cache_dir().unwrap_or_else(|| home.join(".cache"));
        Paths { config_dir: config.join(APP_ID), data_dir: data.join(APP_ID), cache_dir: cache.join(APP_ID), home }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }
    /// User-installed and converted themes: `<themes_dir>/<name>/theme.toml`.
    pub fn themes_dir(&self) -> PathBuf {
        self.data_dir.join("themes")
    }
    /// Downloaded artwork (metadata fetcher).
    pub fn art_dir(&self) -> PathBuf {
        self.data_dir.join("art")
    }
    /// Decoded/downscaled thumbnails.
    pub fn thumbs_dir(&self) -> PathBuf {
        self.cache_dir.join("thumbs")
    }

    /// The folders every start needs. Not the themes folder: what writes a theme makes it, and
    /// one that has gone away has to stay missing, or the theme list takes it for an empty one.
    pub fn ensure(&self) {
        // The settings folder (config.toml, maybe the keys file) is private when Lodestar makes it.
        let _ = crate::fsutil::create_private_dir(&self.config_dir);
        for d in [&self.data_dir, &self.cache_dir, &self.art_dir(), &self.thumbs_dir()] {
            let _ = std::fs::create_dir_all(d);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartMode {
    #[default]
    Desktop,
    Controller,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanConfig {
    /// Scan automatically on startup.
    pub on_startup: bool,
    /// Sources to skip entirely (by `Source::key`).
    pub disabled_sources: Vec<String>,
    /// Extra Steam root directories to look in (besides the auto-detected native/Flatpak ones).
    pub extra_steam_roots: Vec<PathBuf>,
    /// Extra directories with `.desktop` files.
    pub extra_desktop_dirs: Vec<PathBuf>,
    /// Show Steam games that are owned but not installed (when the scanner can find them).
    pub include_uninstalled: bool,
    /// Desktop-entry names (case-insensitive substrings) to ignore, e.g. launchers themselves.
    pub desktop_ignore: Vec<String>,
    /// Extra Wine prefixes / folders holding prefixes to look in for store launchers and Windows games.
    pub extra_prefix_dirs: Vec<PathBuf>,
    /// Extra data folders of Epic's own launcher (`com.epicgames.eglv2`), for one kept somewhere
    /// other than `~/.local/share`.
    pub extra_epic_dirs: Vec<PathBuf>,
    /// Windows games installed with the itch app are started with Proton, without that app.
    pub itch_proton: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        ScanConfig {
            on_startup: true,
            disabled_sources: vec![],
            extra_steam_roots: vec![],
            extra_desktop_dirs: vec![],
            include_uninstalled: true,
            extra_prefix_dirs: vec![],
            extra_epic_dirs: vec![],
            itch_proton: true,
            desktop_ignore: vec![
                "settings".into(),
                "uninstall".into(),
                "launcher".into(),
                "steam".into(),
                "lutris".into(),
                "heroic".into(),
                "bottles".into(),
                "faugus".into(),
                "protonplus".into(),
                "protonup".into(),
                "winetricks".into(),
                "lsfg".into(),
                "lodestar".into(),
            ],
        }
    }
}

/// `Debug` never shows the keys (`set_or_none`).
/// The store clip tried first (`MetadataConfig::store_clip_prefer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoreClipPrefer {
    /// The short looping clip of the store description, else a part of the trailer.
    #[default]
    Loop,
    /// A part of the trailer, else the short loop.
    Trailer,
}

impl StoreClipPrefer {
    fn is_default(&self) -> bool {
        *self == StoreClipPrefer::Loop
    }

    pub fn label(self) -> &'static str {
        match self {
            StoreClipPrefer::Loop => "Short loop",
            StoreClipPrefer::Trailer => "Trailer",
        }
    }

    pub fn next(self) -> StoreClipPrefer {
        match self {
            StoreClipPrefer::Loop => StoreClipPrefer::Trailer,
            StoreClipPrefer::Trailer => StoreClipPrefer::Loop,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataConfig {
    /// Download missing covers/descriptions from the Steam store for Steam games (no key needed).
    pub steam_store: bool,
    /// Optional SteamGridDB API key (https://www.steamgriddb.com/profile/preferences/api)
    /// for art of non-Steam games. Like every secret here, read from config.toml (where older
    /// versions kept it) but never written there: secrets.rs keeps it.
    #[serde(skip_serializing)]
    pub steamgriddb_key: Option<String>,
    /// The metadata sources (the stores that supply descriptions, genres, companies …) in the
    /// order they are asked (names as `metadata::MetaSource::name`; Settings → Metadata →
    /// Metadata sources). Sources missing from the list follow in their built-in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub meta_source_order: Vec<String>,
    /// Metadata sources switched off. Steam's row here only stops its store page's text and
    /// facts: `steam_store` still decides whether Steam is asked for anything at all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub meta_sources_off: Vec<String>,
    /// Also look games the stores don't know by id (non-Steam games) up in them by their exact
    /// title. Off by default: a title is sent to a store only when the user asked for that game
    /// (Download metadata…, a store picked in Edit Game Details) or switched this on.
    pub match_by_title: bool,
    /// The game page shows a store's full description with its headings, pictures and clips
    /// (kept apart from `Metadata::description`, which stays the short plain text everything
    /// else shows). Off by default: it asks the store again and downloads pictures for every
    /// game page opened.
    pub rich_descriptions: bool,
    /// Steam games get a short silent clip from their store page as their video, for themes
    /// that play the game's video (`{art.video}`); the user's own video always wins. Off by
    /// default: it downloads a few MB per game.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub store_clips: bool,
    /// Which store clip is tried first (the other when the game has none of that kind).
    #[serde(skip_serializing_if = "StoreClipPrefer::is_default")]
    pub store_clip_prefer: StoreClipPrefer,
    /// Artwork sources in priority order (names as `art::SourceKind::name`). Sources missing
    /// from the list follow in their built-in order; unknown names are dropped on load.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source_order: Vec<String>,
    /// Artwork sources switched off in Settings → Metadata.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources_off: Vec<String>,
    /// The artwork source order for emulated / console games (Settings → Metadata → Emulated
    /// games), like `source_order`; empty = the built-in order for consoles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub emu_source_order: Vec<String>,
    /// Artwork sources switched off for emulated / console games. None = the built-in choice
    /// (the PC-only sources Steam, GOG, PCGamingWiki and Lutris.net off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emu_sources_off: Option<Vec<String>>,
    /// IGDB (https://api-docs.igdb.com): the user's own Twitch application client id + secret;
    /// Lodestar trades them for an app access token (kept in memory until it expires).
    #[serde(skip_serializing)]
    pub igdb_client_id: Option<String>,
    #[serde(skip_serializing)]
    pub igdb_client_secret: Option<String>,
    /// Fill missing descriptions, genres, dates, companies, scores and series from IGDB
    /// (when the client id + secret are set). Never replaces what a game already has.
    pub igdb_metadata: bool,
    /// Fill missing descriptions from the English Wikipedia (no key; after the Steam store and
    /// IGDB). The game page credits the article (CC BY-SA).
    pub wikipedia: bool,
    /// Descriptions: Wikipedia's lead section first, even when the Steam store / IGDB has one.
    pub prefer_wikipedia: bool,
    /// TheGamesDB API key (https://forums.thegamesdb.net → API key request).
    #[serde(skip_serializing)]
    pub thegamesdb_key: Option<String>,
}

impl Default for MetadataConfig {
    fn default() -> Self {
        MetadataConfig {
            steam_store: true,
            steamgriddb_key: None,
            meta_source_order: vec![],
            meta_sources_off: vec![],
            match_by_title: false,
            rich_descriptions: false,
            store_clips: false,
            store_clip_prefer: StoreClipPrefer::Loop,
            source_order: vec![],
            sources_off: vec![],
            emu_source_order: vec![],
            emu_sources_off: None,
            igdb_client_id: None,
            igdb_client_secret: None,
            igdb_metadata: true,
            wikipedia: true,
            prefer_wikipedia: false,
            thegamesdb_key: None,
        }
    }
}

impl std::fmt::Debug for MetadataConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MetadataConfig")
            .field("steam_store", &self.steam_store)
            .field("steamgriddb_key", &set_or_none(&self.steamgriddb_key))
            .field("meta_source_order", &self.meta_source_order)
            .field("meta_sources_off", &self.meta_sources_off)
            .field("match_by_title", &self.match_by_title)
            .field("rich_descriptions", &self.rich_descriptions)
            .field("store_clips", &self.store_clips)
            .field("store_clip_prefer", &self.store_clip_prefer)
            .field("source_order", &self.source_order)
            .field("sources_off", &self.sources_off)
            .field("emu_source_order", &self.emu_source_order)
            .field("emu_sources_off", &self.emu_sources_off)
            .field("igdb_client_id", &set_or_none(&self.igdb_client_id))
            .field("igdb_client_secret", &set_or_none(&self.igdb_client_secret))
            .field("igdb_metadata", &self.igdb_metadata)
            .field("wikipedia", &self.wikipedia)
            .field("prefer_wikipedia", &self.prefer_wikipedia)
            .field("thegamesdb_key", &set_or_none(&self.thegamesdb_key))
            .finish()
    }
}

/// How `Debug` shows a secret: whether it is set, never the value.
fn set_or_none(v: &Option<String>) -> &'static str {
    if secret(v).is_some() { "<set>" } else { "<none>" }
}

/// A trimmed, non-empty secret / id from the config.
pub fn secret(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

impl MetadataConfig {
    /// IGDB client id + secret, when both are set.
    pub fn igdb_credentials(&self) -> Option<(&str, &str)> {
        Some((secret(&self.igdb_client_id)?, secret(&self.igdb_client_secret)?))
    }
    /// Every secret value set (to scrub them from error texts and logs).
    pub fn secrets(&self) -> Vec<String> {
        [&self.steamgriddb_key, &self.igdb_client_secret, &self.thegamesdb_key]
            .into_iter()
            .filter_map(|v| secret(v).filter(|s| s.len() >= 4).map(str::to_string))
            .collect()
    }
    /// Is the metadata source `k` switched on in Settings → Metadata → Metadata sources? (For
    /// Steam, `steam_store` must be on as well.)
    pub fn meta_source_on(&self, k: crate::metadata::MetaSource) -> bool {
        crate::metadata::MetaList.is_on(self, k) && (k != crate::metadata::MetaSource::Steam || self.steam_store)
    }
    /// Why no metadata source can run, when none can: Settings and Edit Game Details grey their
    /// title-matching controls with it, naming the step to take.
    pub fn no_meta_source(&self) -> Option<NoMetaSource> {
        if crate::metadata::MetaSource::ALL.iter().any(|k| self.meta_source_on(*k)) {
            None
        } else if !self.steam_store {
            Some(NoMetaSource::SteamStoreOff)
        } else {
            Some(NoMetaSource::AllOff)
        }
    }
    /// Drop source names Lodestar doesn't have (a source that was removed, hand edits) from the
    /// order and on / off lists, so they aren't saved again.
    fn drop_unknown_sources(&mut self) {
        let known = |n: &String| crate::art::SourceKind::from_name(n).is_some();
        self.source_order.retain(known);
        self.sources_off.retain(known);
        self.emu_source_order.retain(known);
        if let Some(off) = &mut self.emu_sources_off {
            off.retain(known);
        }
        let known_meta = |n: &String| crate::metadata::MetaList.named(n).is_some();
        self.meta_source_order.retain(known_meta);
        self.meta_sources_off.retain(known_meta);
    }
}

/// Why no metadata source can run (`MetadataConfig::no_meta_source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoMetaSource {
    /// The Steam store checkbox is off, which rules out Steam whatever its row says.
    SteamStoreOff,
    /// Every store in the Metadata sources list is switched off.
    AllOff,
}

impl NoMetaSource {
    /// The step to take, said on the Settings → Metadata page itself.
    pub fn in_settings(self) -> &'static str {
        match self {
            NoMetaSource::SteamStoreOff => "Needs the Steam store checkbox at the top of this page.",
            NoMetaSource::AllOff => "Switch a store on in Metadata sources first.",
        }
    }
    /// The step to take, said anywhere else.
    pub fn elsewhere(self) -> &'static str {
        match self {
            NoMetaSource::SteamStoreOff => "Needs the Steam store switched on in Settings → Metadata.",
            NoMetaSource::AllOff => "No metadata source is switched on in Settings → Metadata.",
        }
    }
}

/// `text` with every occurrence of each secret replaced by `***`.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut s = text.to_string();
    for k in secrets.iter().filter(|k| !k.is_empty()) {
        if s.contains(k.as_str()) {
            s = s.replace(k.as_str(), "***");
        }
    }
    s
}

/// External add-ons: which are enabled and their settings (values as strings). `Debug` shows
/// the secret settings' names only.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddonsConfig {
    pub enabled: Vec<String>,
    pub settings: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// The values of settings an add-on marks as secret, per add-on: kept like Lodestar's own
    /// secrets (secrets.rs), never in config.toml (older versions kept them in `settings`).
    #[serde(skip)]
    pub secrets: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl std::fmt::Debug for AddonsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secrets: Vec<(&String, Vec<&String>)> =
            self.secrets.iter().map(|(id, m)| (id, m.keys().collect())).collect();
        f.debug_struct("AddonsConfig")
            .field("enabled", &self.enabled)
            .field("settings", &self.settings)
            .field("secrets", &secrets)
            .finish()
    }
}

impl AddonsConfig {
    /// Move the values of the secret settings `fields` ((add-on id, setting key) as their
    /// manifests say) from `settings` to `secrets`. Returns the secrets' names and values.
    pub fn split_secrets<'a>(&mut self, fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(String, String)> {
        let mut moved = vec![];
        for (id, key) in fields {
            let Some(v) = self.settings.get_mut(id).and_then(|m| m.remove(key)) else { continue };
            if self.settings.get(id).is_some_and(|m| m.is_empty()) {
                self.settings.remove(id);
            }
            moved.push((crate::secrets::addon_name(id, key), v.clone()));
            self.secrets.entry(id.to_string()).or_default().insert(key.to_string(), v);
        }
        moved
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub start_mode: StartMode,
    /// Theme name used in desktop mode (palette + fonts).
    pub desktop_theme: String,
    /// The identity of that theme (`ThemeInfo::identity`), which finds it after its folder is
    /// renamed. `desktop_theme` decides when both name a theme.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desktop_theme_id: String,
    /// The desktop theme's colour scheme (None: its own colours).
    pub desktop_color_scheme: Option<String>,
    /// UI scale multiplier on top of the display scale.
    pub ui_scale: f32,
    /// Minimise the window while a game runs, restore when it exits.
    pub minimize_on_launch: bool,
    /// What closing the window does (the menu's Quit, Ctrl+Q and the tray's Quit always quit).
    /// None = automatic: hide to the tray while a game runs when there is a system tray,
    /// else minimise while a game runs (`WhenClosing::effective`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when_closing: Option<WhenClosing>,
    /// Before 0.4: what closing did while a game ran. Read once and turned into `when_closing`
    /// (`sanitized`), never written back.
    #[serde(skip_serializing)]
    pub close_while_playing: Option<CloseWhilePlaying>,
    /// Show Lodestar's icon in the system tray (StatusNotifierItem) when the desktop has one.
    pub tray_icon: bool,
    /// "Lodestar is in the system tray" was shown once already.
    pub tray_hint_shown: bool,
    /// The app icon (Settings → Appearance → App icon): a built-in icon's id (`icon::BUILTINS`),
    /// "custom" for the user's own image (kept in the data folder), empty for the default.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app_icon: String,
    /// Set a game's completion status to Playing when it is launched and was unset / not played /
    /// plan to play (Playnite does the same).
    pub auto_playing: bool,
    /// Global scripts run around every game session (per-game scripts can opt out).
    pub scripts: crate::model::GameScripts,
    pub scan: ScanConfig,
    pub desktop: DesktopConfig,
    pub controller: ControllerConfig,
    pub metadata: MetadataConfig,
    pub addons: AddonsConfig,
    pub art: ArtConfig,
    /// Store clients (Heroic, Battle.net, EA app …) around games, and one game at a time.
    pub launchers: LaunchersConfig,
    /// "Not a game" rules (Settings → Libraries → Hidden & excluded).
    pub exclude: ExcludeConfig,
    /// Global game options: the defaults every game's options fall back to.
    /// Lenient: one invalid option drops only itself (reported by [`Config::parse_lenient`]).
    #[serde(deserialize_with = "crate::game_options::deserialize_lenient")]
    pub game_options: crate::game_options::GameOptions,
    /// Per library (`Source::key()`): options over the global ones (Settings → Games → Applies to).
    /// Lenient per library and per option, like `game_options`.
    #[serde(
        default,
        skip_serializing_if = "std::collections::BTreeMap::is_empty",
        deserialize_with = "crate::game_options::deserialize_lenient_map"
    )]
    pub game_options_by_source: std::collections::BTreeMap<String, crate::game_options::GameOptions>,
    /// Which screen Lodestar and controller mode open on (Settings → Display; KDE Plasma only).
    #[serde(skip_serializing_if = "crate::screens::ScreensConfig::is_default")]
    pub screens: crate::screens::ScreensConfig,
    /// Emulation (Settings → Emulation).
    pub emulation: EmulationConfig,
    /// The user's RomM server (Settings → Libraries → RomM server).
    pub romm: RommConfig,
    /// Achievements on game pages (Settings → Achievements).
    pub achievements: AchievementsConfig,
    /// The gamer card (Settings → Achievements → Gamer card).
    #[serde(skip_serializing_if = "crate::achievements::card::CardConfig::is_default")]
    pub gamer_card: crate::achievements::card::CardConfig,
    /// Save backups (Settings → Save backups; off until switched on).
    #[serde(skip_serializing_if = "crate::saves::SavesConfig::is_default")]
    pub save_backups: crate::saves::SavesConfig,
    /// Sharing between the player's own PCs (off until switched on).
    #[serde(skip_serializing_if = "SharingConfig::is_default")]
    pub sharing: SharingConfig,
    /// Ask GitHub once a day whether a newer Lodestar is out (Settings → General → Updates).
    pub check_updates: bool,
    /// The release the user chose to skip ("Skip this version"): automatic checks don't announce
    /// it; a newer one is announced again.
    pub skipped_update: Option<String>,
    /// Settings → General → Troubleshooting (logs.rs). Left out of config.toml while it holds
    /// nothing.
    #[serde(skip_serializing_if = "TroubleshootingConfig::is_default")]
    pub troubleshooting: TroubleshootingConfig,
    /// The first start's welcome step (a SteamGridDB key for artwork, welcome_app.rs) still waits
    /// for an answer. Only a fresh install sets it (`Config::load` without a config file), so
    /// configs from before it existed never show the step.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub welcome_pending: bool,
    /// The names of the keys Lodestar keeps in the desktop's keyring, never the keys themselves.
    /// A locked keyring may hide its items, so this is what says to ask to unlock it at start
    /// (secrets.rs).
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub keys_in_keyring: std::collections::BTreeSet<String>,
    /// The names of keys the user cleared while a copy stayed in the keyring (in a collection
    /// left locked), never the keys themselves: such a copy is never used again, and is removed
    /// once the keyring lets Lodestar (secrets.rs).
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub keys_cleared: std::collections::BTreeSet<String>,
    /// The names of keys the keyring didn't give back that the user chose not to be asked about
    /// again (Settings, "Dismiss"), never the keys themselves. They stay in `keys_in_keyring`: a
    /// copy may still be in the keyring, and clearing the key later removes it (secrets.rs).
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub keys_dismissed: std::collections::BTreeSet<String>,
    /// The desktop keyring Lodestar used last, as a plain word ("kde", "gnome", "keepassxc"), so
    /// Settings can name it when it is gone (secrets_app.rs, `secrets::provider_named`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet_program: Option<String>,
    /// The user chose to keep keys in Lodestar's own private file, not the desktop's keyring
    /// (Settings, under the keys). Off: the keyring when there is one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub private_file_only: bool,
    /// Secrets config.toml held when it was read that the secrets store hasn't taken over yet,
    /// by name (secrets.rs). `save` keeps writing them back where they were until the store has
    /// them, so a key is never lost on the way.
    #[serde(skip)]
    pub secrets_in_file: crate::secrets::Unmoved,
    /// Keys a config.toml Lodestar couldn't read lost, or an old copy of one it removed
    /// (secrets.rs), for Settings to ask for until they are typed again. Names only.
    #[serde(skip_serializing_if = "crate::secrets::KeysLost::is_empty")]
    pub keys_lost: crate::secrets::KeysLost,
}

/// Settings → General → Troubleshooting: detailed logging (logs.rs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TroubleshootingConfig {
    /// Detailed logging is on until this time (unix seconds); it switches itself off then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detailed_logging_until: Option<i64>,
}

impl TroubleshootingConfig {
    pub fn is_default(&self) -> bool {
        *self == TroubleshootingConfig::default()
    }
    /// Is detailed logging on at `now`?
    pub fn detailed_on(&self, now: i64) -> bool {
        self.detailed_logging_until.is_some_and(|t| t > now)
    }
    /// Switch detailed logging on (for [`crate::logs::DETAILED_DAYS`] from `now`) or off.
    pub fn set_detailed(&mut self, on: bool, now: i64) {
        self.detailed_logging_until = on.then(|| now + crate::logs::DETAILED_DAYS * 86_400);
    }
    /// Forget a time that has passed (at start), so config.toml goes back to saying nothing.
    pub fn expire(&mut self, now: i64) -> bool {
        let gone = self.detailed_logging_until.is_some_and(|t| t <= now);
        if gone {
            self.detailed_logging_until = None;
        }
        gone
    }
}

/// Achievements (achievements/mod.rs). Keys are kept like the other secrets (secrets.rs), never
/// in config.toml; there is no RetroAchievements password anywhere. `Debug` never shows
/// the keys (a request carrying this config may be logged).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementsConfig {
    /// Show the Achievements section on game pages (off: no achievements anywhere).
    pub show: bool,
    /// Show counts in the library too: on covers, as a List column and in controller themes'
    /// selected-game line ("31 / 54").
    pub library_counts: bool,
    /// Steam games' achievements (from the Steam client's files).
    pub steam: bool,
    /// Optional Steam Web API key (steamcommunity.com/dev/apikey) for games the Steam client has
    /// no files for yet.
    #[serde(skip_serializing)]
    pub steam_web_api_key: Option<String>,
    /// Emulated games' achievements from RetroAchievements.
    pub retroachievements: bool,
    /// RetroAchievements username ("" = not set up).
    pub ra_username: String,
    /// RetroAchievements Web API key (retroachievements.org → Settings → Keys).
    #[serde(skip_serializing)]
    pub ra_api_key: Option<String>,
    /// The account's permanent id (usernames can change), learned when the key is checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ra_ulid: Option<String>,
}

impl Default for AchievementsConfig {
    fn default() -> Self {
        AchievementsConfig {
            show: true,
            library_counts: true,
            steam: true,
            steam_web_api_key: None,
            retroachievements: true,
            ra_username: String::new(),
            ra_api_key: None,
            ra_ulid: None,
        }
    }
}

impl AchievementsConfig {
    /// The RetroAchievements account progress is asked for: its permanent id once checked,
    /// else the username ("" = not set up).
    pub fn ra_user(&self) -> &str {
        self.ra_ulid.as_deref().map(str::trim).filter(|u| !u.is_empty()).unwrap_or(self.ra_username.trim())
    }

    /// RetroAchievements can be asked: switched on, with a username and a Web API key.
    pub fn ra_ready(&self) -> bool {
        self.show
            && self.retroachievements
            && !self.ra_username.trim().is_empty()
            && self.ra_api_key.as_deref().is_some_and(|k| !k.trim().is_empty())
    }

    /// Every secret value set (to scrub them from error texts and logs), also as it appears
    /// percent-encoded in a request URL.
    pub fn secrets(&self) -> Vec<String> {
        let mut out = Vec::new();
        for v in [&self.steam_web_api_key, &self.ra_api_key] {
            let Some(k) = v.as_deref().map(str::trim).filter(|s| s.len() >= 4) else { continue };
            let encoded = crate::art::net::encode(k);
            if encoded != k {
                out.push(encoded);
            }
            out.push(k.to_string());
        }
        out
    }
}

impl std::fmt::Debug for AchievementsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AchievementsConfig")
            .field("show", &self.show)
            .field("library_counts", &self.library_counts)
            .field("steam", &self.steam)
            .field("steam_web_api_key", &set_or_none(&self.steam_web_api_key))
            .field("retroachievements", &self.retroachievements)
            .field("ra_username", &self.ra_username)
            .field("ra_api_key", &set_or_none(&self.ra_api_key))
            .field("ra_ulid", &self.ra_ulid)
            .finish()
    }
}

/// A RomM server (romm.rs): its address and how Lodestar signs in. The sign-in is kept like the
/// other secrets (secrets.rs), never in config.toml. `Debug` never shows them.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RommConfig {
    /// "http://192.168.1.10:8080" ("" = not set up).
    pub url: String,
    /// Client API token ("rmm_…", RomM → Administration → Client API Tokens).
    #[serde(skip_serializing)]
    pub token: Option<String>,
    /// Older servers without client tokens: user name and password (HTTP Basic).
    #[serde(skip_serializing)]
    pub username: Option<String>,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    /// Where downloads go for consoles that have no ROM folder yet (asked once).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<PathBuf>,
    /// Accept a self-signed HTTPS certificate (home servers).
    pub accept_invalid_certs: bool,
}

impl std::fmt::Debug for RommConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RommConfig")
            .field("url", &self.url)
            .field("token", &set_or_none(&self.token))
            .field("username", &set_or_none(&self.username))
            .field("password", &set_or_none(&self.password))
            .field("download_dir", &self.download_dir)
            .field("accept_invalid_certs", &self.accept_invalid_certs)
            .finish()
    }
}

/// Sharing between the player's own PCs (sharing.rs). The paired PCs and the networks it runs on
/// are in the library's database. `Debug` never shows the key.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharingConfig {
    /// Nothing listens, and nothing is looked for, before this is on.
    pub enabled: bool,
    /// What the other PCs call this one ("": its own name).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The private half of this Lodestar's key. Lodestar makes it, and it never leaves this PC.
    #[serde(skip_serializing)]
    pub identity_key: Option<String>,
    /// Saves were switched on for a PC while save backups were off, and Lodestar asked about those too: once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub backups_asked: bool,
}

impl SharingConfig {
    /// Nothing of it to write to config.toml.
    fn is_default(&self) -> bool {
        !self.enabled && self.name.is_empty() && !self.backups_asked
    }
}

impl std::fmt::Debug for SharingConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharingConfig")
            .field("enabled", &self.enabled)
            .field("name", &self.name)
            .field("identity_key", &set_or_none(&self.identity_key))
            .field("backups_asked", &self.backups_asked)
            .finish()
    }
}

/// Before 0.4: what closing the window did while a game Lodestar followed ran. Only read from
/// old config files (`Config::close_while_playing`); `WhenClosing` replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseWhilePlaying {
    Minimise,
    Quit,
    Ask,
}

/// What closing the window does (Settings → General → When closing Lodestar).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenClosing {
    /// Hide to the system tray while a game Lodestar follows runs (its session is recorded);
    /// quit otherwise.
    TrayWhilePlaying,
    /// Always hide to the tray; only Quit (menu, Ctrl+Q, the tray's menu) quits.
    TrayAlways,
    /// Minimise to the taskbar while a game runs; quit otherwise.
    MinimiseWhilePlaying,
    /// Quit; a running game keeps running and Lodestar picks it up again when it next starts.
    Quit,
    /// Ask while a game runs; quit otherwise.
    Ask,
}

impl WhenClosing {
    pub const ALL: [WhenClosing; 5] = [
        WhenClosing::TrayWhilePlaying,
        WhenClosing::TrayAlways,
        WhenClosing::MinimiseWhilePlaying,
        WhenClosing::Quit,
        WhenClosing::Ask,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WhenClosing::TrayWhilePlaying => "Hide to the tray while a game runs",
            WhenClosing::TrayAlways => "Always hide to the tray",
            WhenClosing::MinimiseWhilePlaying => "Minimise while a game runs",
            WhenClosing::Quit => "Quit",
            WhenClosing::Ask => "Ask",
        }
    }

    /// A short label (controller mode's settings list).
    pub fn short_label(self) -> &'static str {
        match self {
            WhenClosing::TrayWhilePlaying => "Tray while playing",
            WhenClosing::TrayAlways => "Always to the tray",
            WhenClosing::MinimiseWhilePlaying => "Minimise while playing",
            WhenClosing::Quit => "Quit",
            WhenClosing::Ask => "Ask",
        }
    }

    /// The setting in effect: the chosen one, else the tray while a game runs when there is a
    /// system tray (`tray`), else minimising while a game runs.
    pub fn effective(chosen: Option<WhenClosing>, tray: bool) -> WhenClosing {
        chosen.unwrap_or(if tray { WhenClosing::TrayWhilePlaying } else { WhenClosing::MinimiseWhilePlaying })
    }

    /// Uses the system tray.
    pub fn uses_tray(self) -> bool {
        matches!(self, WhenClosing::TrayWhilePlaying | WhenClosing::TrayAlways)
    }
}

/// Name rules that keep things that are not games out of the library (see exclude.rs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExcludeConfig {
    /// The user's own rules, in the order they were added.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ExcludeRule>,
    /// Built-in rules (`exclude::BUILTIN` ids) the user switched off. Built-ins are on unless
    /// listed here, so rules added in later versions reach existing configs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub builtin_off: Vec<String>,
}

/// One user rule: a whole-name pattern with `*` wildcards (case-insensitive).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExcludeRule {
    pub pattern: String,
    /// Only games of this library (`Source::key`); None = every library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub enabled: bool,
}

impl Default for ExcludeRule {
    fn default() -> Self {
        ExcludeRule { pattern: String::new(), source: None, enabled: true }
    }
}

/// What to do when a game is started while another game Lodestar launched still runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OneGameAtATime {
    /// Ask: "<A> is running. Close it and start <B>?"
    #[default]
    Ask,
    /// Close the running game (politely, then by force after a grace period) and start the new one.
    CloseRunning,
    /// Let several games run at once.
    AllowSeveral,
}

impl OneGameAtATime {
    pub const ALL: [OneGameAtATime; 3] =
        [OneGameAtATime::Ask, OneGameAtATime::CloseRunning, OneGameAtATime::AllowSeveral];
    pub fn label(self) -> &'static str {
        match self {
            OneGameAtATime::Ask => "Ask",
            OneGameAtATime::CloseRunning => "Close it automatically",
            OneGameAtATime::AllowSeveral => "Allow several",
        }
    }
}

/// Launcher hygiene (Settings → General → Launchers).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchersConfig {
    /// Minimise a store client's windows once the game it started is running (the game showing
    /// up means any login / update screen is done).
    pub hide_launchers: bool,
    /// Close store clients Lodestar itself started for a game when that game exits (never one
    /// that was already open).
    pub close_launchers_after: bool,
    /// Minimise the Steam client's windows while a Steam game starts (unless Steam asks the
    /// player something) and while it runs.
    pub hide_steam: bool,
    /// Close Steam when its game ends, only a Steam Lodestar started (cold start, `steam -silent`)
    /// and only once it is idle (cloud sync done, no update being installed), through `steam -shutdown`. Off by default:
    /// Steam is slow to start again and many keep it running for Steam Input, the overlay, friends.
    pub close_steam_after: bool,
    /// Keep Steam running for controller support (Steam Input layouts need it): never closed,
    /// only minimised. Turning it on turns `close_steam_after` off and the other way round.
    pub keep_steam_for_controller: bool,
    pub one_game_at_a_time: OneGameAtATime,
}

impl LaunchersConfig {
    /// "Close Steam when the game ends" (on turns "keep Steam running" off).
    pub fn set_close_steam(&mut self, on: bool) {
        self.close_steam_after = on;
        if on {
            self.keep_steam_for_controller = false;
        }
    }

    /// "Keep Steam running for controller support" (on turns closing Steam off).
    pub fn set_keep_steam(&mut self, on: bool) {
        self.keep_steam_for_controller = on;
        if on {
            self.close_steam_after = false;
        }
    }
}

impl Default for LaunchersConfig {
    fn default() -> Self {
        LaunchersConfig {
            hide_launchers: true,
            close_launchers_after: true,
            hide_steam: true,
            close_steam_after: false,
            keep_steam_for_controller: false,
            one_game_at_a_time: OneGameAtATime::Ask,
        }
    }
}

/// Automatic artwork (Settings → Metadata).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtConfig {
    /// After a scan, look up missing artwork of games that have never been looked up (Steam
    /// store name search; SteamGridDB too with a key). Confident matches only, once per game,
    /// never replacing art a game already has.
    pub auto_fill: bool,
}

impl Default for ArtConfig {
    fn default() -> Self {
        ArtConfig { auto_fill: true }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            start_mode: StartMode::Desktop,
            desktop_theme: "Lodestar".into(),
            desktop_theme_id: String::new(),
            desktop_color_scheme: None,
            ui_scale: 1.0,
            minimize_on_launch: true,
            when_closing: None,
            close_while_playing: None,
            tray_icon: true,
            tray_hint_shown: false,
            app_icon: String::new(),
            auto_playing: true,
            scripts: Default::default(),
            scan: ScanConfig::default(),
            desktop: DesktopConfig::default(),
            controller: ControllerConfig::default(),
            metadata: MetadataConfig::default(),
            addons: AddonsConfig::default(),
            art: ArtConfig::default(),
            launchers: LaunchersConfig::default(),
            exclude: ExcludeConfig::default(),
            game_options: Default::default(),
            game_options_by_source: Default::default(),
            screens: Default::default(),
            emulation: EmulationConfig::default(),
            romm: RommConfig::default(),
            achievements: AchievementsConfig::default(),
            gamer_card: Default::default(),
            save_backups: Default::default(),
            sharing: Default::default(),
            check_updates: true,
            skipped_update: None,
            troubleshooting: TroubleshootingConfig::default(),
            welcome_pending: false,
            keys_in_keyring: Default::default(),
            keys_cleared: Default::default(),
            keys_dismissed: Default::default(),
            wallet_program: None,
            private_file_only: false,
            secrets_in_file: Default::default(),
            keys_lost: Default::default(),
        }
    }
}

impl Config {
    /// Load, falling back to defaults on any error (a broken config must never stop the app).
    ///
    /// Loading is lenient per setting: a value with the wrong type or an unknown enum variant
    /// (hand edits, a config from a newer version) resets only that setting, not the whole file.
    /// When anything had to be dropped, the original file is copied to `config.toml.bak` first,
    /// because the next save would otherwise overwrite the user's settings for good.
    ///
    /// Such a file can't be read as a whole, so no key, token or password is taken from it:
    /// keys the store has keep working, and Settings asks for the ones it named. When it mentions
    /// any, it isn't copied either (see [`Config::load_with`]). A game option that can't be read
    /// drops only itself (the file is read as settings): the keys are taken as from any file, and
    /// the copy is kept without them, unless it still mentions a key elsewhere.
    pub fn load(paths: &Paths) -> Config {
        Config::load_with(&paths.config_file(), Some(&paths.data_dir.join("addons")))
    }

    /// [`Config::load`] from the settings file at `path`, with only Lodestar's own keys known.
    #[cfg(test)]
    pub fn load_file(path: &Path) -> Config {
        Config::load_with(path, None)
    }

    /// [`Config::load`] from the settings file at `path`; the secret settings of the add-ons in
    /// `addons` count as keys too.
    pub fn load_with(path: &Path, addons: Option<&Path>) -> Config {
        let text = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("config {}: {e}; using defaults", path.display());
                    return Config::default();
                }
                // A first start: nothing from before to keep (see `emulator_dirs_checked`), the
                // welcome step to show, and the menu button opening controller mode from the
                // desktop (settings from before keep theirs, see `guide_opens_controller_mode`).
                let mut c = Config::default();
                c.emulation.emulator_dirs_checked = true;
                c.welcome_pending = true;
                c.controller.guide_opens_controller_mode = true;
                return c;
            }
        };
        let (mut cfg, problems) = Config::parse_lenient(&text);
        if problems.is_empty() {
            return cfg;
        }
        let problems = problems.join("; ");
        let addons = addons.map(|dir| {
            let mut m = crate::addons::AddonManager::new(dir.to_path_buf());
            m.refresh();
            m
        });
        let names = crate::secrets::names(addons.as_ref().map_or(&[], |m| m.list()));
        // Read as settings: only game options were dropped, each by itself. Its keys are taken
        // as from any config.toml, so the copy that keeps those options is written without them.
        let read = toml::from_str::<Config>(&text).is_ok();
        let without = read.then(|| crate::secrets::without_keys(&text, &names)).flatten();
        let copy = without.as_deref().unwrap_or(&text);
        if !read {
            crate::secrets::forget_all(&mut cfg, &names);
        }
        // A copy would keep in plain text any key it mentions, wherever it is in it.
        let said = crate::secrets::mentions(copy, &names);
        if !said.any {
            let bak = path.with_extension("toml.bak");
            let what = if without.is_some() { "a copy without its keys" } else { "original" };
            log::warn!("config {}: {problems}; kept the rest, {what} saved as {}", path.display(), bak.display());
            if let Err(e) = crate::fsutil::write_private_keeping_link(&bak, copy.as_bytes()) {
                log::warn!("could not back up {}: {e}", path.display());
            }
            return cfg;
        }
        // Keys taken from it (read as settings) aren't asked for again.
        let taken = crate::secrets::in_config(&cfg);
        let lost: Vec<String> = said.names.into_iter().filter(|n| !taken.contains_key(n)).collect();
        // Read as settings but for a game option: said as that, not as a file that couldn't be read.
        let said = crate::secrets::KeysLost { no_copy: !read, stale_option: read, ..Default::default() };
        log::warn!("config {}: {problems}. {}", path.display(), crate::secrets::lost_words(&said, &lost));
        cfg.keys_lost.no_copy |= said.no_copy;
        cfg.keys_lost.stale_option |= said.stale_option;
        cfg.keys_lost.names.extend(lost);
        cfg
    }

    /// Parse config text, keeping every setting that is valid. Returns the config and a list of
    /// what was ignored (empty when the text was fully valid).
    pub fn parse_lenient(text: &str) -> (Config, Vec<String>) {
        let (cfg, mut problems) = Self::parse_settings(text);
        // The game options load leniently by themselves (one bad option drops only itself, see
        // `game_options::deserialize_lenient`); list what they dropped so the .bak is kept.
        problems.extend(game_option_problems(text));
        (cfg, problems)
    }

    /// [`Self::parse_lenient`] without the game-option report.
    fn parse_settings(text: &str) -> (Config, Vec<String>) {
        if let Ok(c) = toml::from_str::<Config>(text) {
            return (c.sanitized(), vec![]);
        }
        let user: toml::Table = match toml::from_str(text) {
            Ok(t) => t,
            Err(e) => {
                let msg = e.to_string();
                let first = msg.lines().next().unwrap_or("invalid TOML").to_string();
                return (Config::default(), vec![format!("not valid TOML ({first})")]);
            }
        };
        let mut base = match toml::Table::try_from(Config::default()) {
            Ok(t) => t,
            Err(_) => return (Config::default(), vec!["internal error".into()]),
        };
        let mut problems = vec![];
        // `base` is a valid config at every step; each user value is tried on a copy and kept
        // only if the whole config still deserializes.
        fn merge(root: &mut toml::Table, path: &mut Vec<String>, user: &toml::Table, problems: &mut Vec<String>) {
            for (k, v) in user {
                path.push(k.clone());
                let mut base_is_table = table_at(root, path).is_some();
                // A table the defaults leave out (`game_options_by_source`, `addons.settings.<id>`,
                // empty maps aren't serialized): start it empty when the config accepts that, then
                // merge into it per leaf, so one bad leaf doesn't drop its siblings.
                if let toml::Value::Table(_) = v
                    && !base_is_table
                    && !root_has(root, path)
                {
                    let mut trial = root.clone();
                    set_at(&mut trial, path, toml::Value::Table(toml::Table::new()));
                    if table_at(&mut trial, path).is_some() && trial.clone().try_into::<Config>().is_ok() {
                        *root = trial;
                        base_is_table = true;
                    }
                }
                match v {
                    toml::Value::Table(t) if base_is_table => merge(root, path, t, problems),
                    _ => {
                        let mut trial = root.clone();
                        set_at(&mut trial, path, v.clone());
                        if trial.clone().try_into::<Config>().is_ok() {
                            *root = trial;
                        } else {
                            problems.push(format!("ignored invalid `{}`", path.join(".")));
                        }
                    }
                }
                path.pop();
            }
        }
        fn table_at<'a>(root: &'a mut toml::Table, path: &[String]) -> Option<&'a mut toml::Table> {
            let mut t = root;
            for k in path {
                t = t.get_mut(k)?.as_table_mut()?;
            }
            Some(t)
        }
        /// Something (not necessarily a table) is at `path`.
        fn root_has(root: &mut toml::Table, path: &[String]) -> bool {
            let Some((last, parents)) = path.split_last() else {
                return true;
            };
            table_at(root, parents).is_some_and(|t| t.contains_key(last))
        }
        fn set_at(root: &mut toml::Table, path: &[String], v: toml::Value) {
            let Some((last, parents)) = path.split_last() else {
                return;
            };
            if let Some(t) = table_at(root, parents) {
                t.insert(last.clone(), v);
            }
        }
        merge(&mut base, &mut vec![], &user, &mut problems);
        let cfg = base.try_into::<Config>().unwrap_or_default();
        (cfg.sanitized(), problems)
    }

    /// Replace values that would break the UI (NaN / infinite / non-positive sizes) by defaults.
    /// Ranges are clamped where the values are used.
    fn sanitized(mut self) -> Config {
        let d = Config::default();
        // Before 0.4 closing while a game ran minimised by default (and every saved config has
        // that written out): that becomes "automatic" (the tray when there is one). A choice of
        // Quit or Ask is kept.
        if let Some(old) = self.close_while_playing.take()
            && self.when_closing.is_none()
        {
            self.when_closing = match old {
                CloseWhilePlaying::Minimise => None,
                CloseWhilePlaying::Quit => Some(WhenClosing::Quit),
                CloseWhilePlaying::Ask => Some(WhenClosing::Ask),
            };
        }
        self.controller.sanitize_menu_button();
        self.metadata.drop_unknown_sources();
        if !self.ui_scale.is_finite() || self.ui_scale <= 0.0 {
            self.ui_scale = d.ui_scale;
        }
        if !self.desktop.cover_width.is_finite() || self.desktop.cover_width <= 0.0 {
            self.desktop.cover_width = d.desktop.cover_width;
        }
        // Before 0.9 "Installed" was a toggle of its own; it is one of the quick presets now.
        if self.desktop.installed_only && self.desktop.preset == QuickPreset::All {
            self.desktop.preset = QuickPreset::Installed;
        }
        self.desktop.installed_only = self.desktop.preset == QuickPreset::Installed;
        self.secrets_in_file = crate::secrets::Unmoved::new(crate::secrets::in_config(&self));
        self
    }

    /// Atomic save (write temp + fsync + rename), so a crash or full disk never leaves a
    /// truncated config behind. The file is private to the user (0600). Secrets aren't written,
    /// except those not moved to the secrets store yet (`secrets_in_file`). A config.toml that
    /// is a link to a file of the user's own (dotfiles) is saved through the link.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let now = crate::secrets::in_config(self);
        let unmoved: Vec<(&String, &String)> =
            self.secrets_in_file.values().iter().filter(|(name, v)| now.get(*name) == Some(*v)).collect();
        let text = if unmoved.is_empty() {
            toml::to_string_pretty(self)?
        } else {
            let mut t = toml::Table::try_from(self)?;
            for (name, v) in unmoved {
                crate::secrets::put_in_table(&mut t, name, v);
            }
            toml::to_string_pretty(&t)?
        };
        let written = crate::fsutil::write_private_keeping_link(path, text.as_bytes())?;
        // The rename itself reaches the disk only with the folder.
        if let Some(dir) = written.parent()
            && let Ok(d) = std::fs::File::open(dir)
        {
            let _ = d.sync_all();
        }
        Ok(())
    }

    pub fn source_enabled(&self, s: crate::model::Source) -> bool {
        !self.scan.disabled_sources.iter().any(|k| k == s.key())
    }
}

/// The game options `text` has that the lenient loader drops (`game_options` and every
/// `game_options_by_source.<library>`), as `parse_lenient` problems. Empty for invalid TOML
/// (reported elsewhere).
fn game_option_problems(text: &str) -> Vec<String> {
    use crate::game_options::{GameOptions, lenient_from_value};
    let Ok(user) = toml::from_str::<toml::Table>(text) else {
        return vec![];
    };
    let mut sections: Vec<(String, &toml::Value)> = vec![];
    if let Some(v) = user.get("game_options") {
        sections.push(("game_options".into(), v));
    }
    if let Some(toml::Value::Table(by)) = user.get("game_options_by_source") {
        sections.extend(by.iter().map(|(k, v)| (format!("game_options_by_source.{k}"), v)));
    }
    sections
        .into_iter()
        .filter_map(|(prefix, v)| Some((prefix, serde_json::to_value(v).ok()?)))
        .flat_map(|(prefix, v)| lenient_from_value::<GameOptions>(v, &prefix).1)
        // The path only: a value may be a token.
        .map(|(path, _)| format!("ignored invalid `{path}`"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each mode's chosen theme is saved as its key, as before, with the theme's identity
    /// beside it; an identity that isn't known is left out.
    #[test]
    fn the_chosen_themes_are_saved_by_key_with_their_identities_beside_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let mut c = Config::default();
        c.save(&file).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("theme_id"));
        c.desktop_theme = "night".into();
        c.desktop_theme_id = "maker.night".into();
        c.controller.theme = "Shelf".into();
        c.controller.theme_id = "lodestar.shelf".into();
        c.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("desktop_theme = \"night\"\ndesktop_theme_id = \"maker.night\"\n"), "{text}");
        assert!(text.contains("\ntheme = \"Shelf\"\ntheme_id = \"lodestar.shelf\"\n"), "{text}");
        assert_eq!(Config::load_with(&file, None), c);
    }

    #[test]
    fn source_credentials_and_redaction() {
        let mut m = MetadataConfig::default();
        assert!(m.igdb_metadata && m.igdb_credentials().is_none());
        m.igdb_client_id = Some(" cid ".into());
        m.igdb_client_secret = Some("  ".into());
        assert!(m.igdb_credentials().is_none(), "blank secret");
        m.igdb_client_secret = Some("s3cr3t-value".into());
        assert_eq!(m.igdb_credentials(), Some(("cid", "s3cr3t-value")));
        m.thegamesdb_key = Some("pw-12345".into());
        let secrets = m.secrets();
        assert_eq!(redact("GET x?client_secret=s3cr3t-value&p=pw-12345", &secrets), "GET x?client_secret=***&p=***");
        // Round trip: empty lists aren't written, nor the keys (secrets.rs keeps them); the
        // rest is.
        let text = toml::to_string_pretty(&Config { metadata: m.clone(), ..Default::default() }).unwrap();
        assert!(!text.contains("source_order") && !text.contains("s3cr3t") && !text.contains("cid"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        let keys =
            |m: &MetadataConfig| (m.igdb_client_id.clone(), m.igdb_client_secret.clone(), m.thegamesdb_key.clone());
        assert_eq!(keys(&back.metadata), (None, None, None));
        assert_eq!(
            MetadataConfig { igdb_client_id: None, igdb_client_secret: None, thegamesdb_key: None, ..m },
            back.metadata
        );
    }

    /// "Game video sound" is off and not written until changed, like its volume.
    #[test]
    fn game_video_sound_is_off_and_unwritten_until_changed() {
        let c = Config::default();
        assert!(!c.controller.video_sound);
        assert_eq!(c.controller.video_volume, 70);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("video_sound") && !text.contains("video_volume"));
        let (on, problems) = Config::parse_lenient("[controller]\nvideo_sound = true\nvideo_volume = 40\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(on.controller.video_sound);
        assert_eq!(on.controller.video_volume, 40);
        let text = toml::to_string_pretty(&on).unwrap();
        assert!(text.contains("video_sound = true") && text.contains("video_volume = 40"));
    }

    /// Pause game is off for everyone, new and existing settings alike, and not written until
    /// turned on.
    #[test]
    fn pause_game_is_off_and_unwritten_until_turned_on() {
        let c = Config::default();
        assert!(!c.controller.pause_game);
        assert!(!toml::to_string_pretty(&c).unwrap().contains("pause_game"));
        let (old, problems) = Config::parse_lenient("[controller]\nguide_opens_lodestar = true\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!old.controller.pause_game);
        let (on, problems) = Config::parse_lenient("[controller]\npause_game = true\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(on.controller.pause_game);
        assert!(toml::to_string_pretty(&on).unwrap().contains("pause_game = true"));
    }

    /// "Your choices for <theme>": kept by the theme's identity, nothing written for a theme
    /// left at its own, and a choice a later Lodestar writes loads as the theme's own.
    #[test]
    fn game_background_is_kept_per_theme_identity() {
        let mut c = Config::default();
        c.controller.set_game_background("lodestar.shelf", GameBackground::Video);
        c.controller.set_game_background("dir.night", GameBackground::Cover);
        let text = toml::to_string_pretty(&c).unwrap();
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.controller.game_background("lodestar.shelf"), GameBackground::Video);
        assert_eq!(back.controller.game_background("dir.night"), GameBackground::Cover);
        assert_eq!(back.controller.game_background("lodestar.atlas"), GameBackground::Theme);
        // Back to the theme's own: its entry goes.
        c.controller.set_game_background("dir.night", GameBackground::Theme);
        c.controller.set_game_background("lodestar.shelf", GameBackground::Theme);
        assert!(!toml::to_string_pretty(&c).unwrap().contains("theme_choices"));
        let later = "[controller.theme_choices.\"lodestar.shelf\"]\ngame_background = \"slideshow\"\n";
        let (back, problems) = Config::parse_lenient(later);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.controller.game_background("lodestar.shelf"), GameBackground::Theme);
        assert_eq!(GameBackground::Cover.next(), GameBackground::Theme);
    }

    /// "Blurred backgrounds: Hidden" is written only when chosen, reads back, and keeps the old
    /// blur switch off for an earlier Lodestar. A file from when "Sharp" was a choice (or "Blur
    /// the background" was off) reads as Hidden, and saving it again keeps it as it was.
    #[test]
    fn hidden_blurred_backgrounds_round_trip() {
        use crate::config::BlurredBackgrounds;
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("hide_blurred"));
        let mut c = Config::default();
        c.controller.set_blurred_backgrounds(BlurredBackgrounds::Hidden);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("blur_background = false") && text.contains("hide_blurred = true"), "{text}");
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.controller.blurred_backgrounds(), BlurredBackgrounds::Hidden);
        c.controller.set_blurred_backgrounds(BlurredBackgrounds::Blurred);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("blur_background = true") && !text.contains("hide_blurred"), "{text}");
        assert_eq!(Config::parse_lenient(&text).0.controller.blurred_backgrounds(), BlurredBackgrounds::Blurred);
        let sharp = text.replace("blur_background = true", "blur_background = false");
        let (old, problems) = Config::parse_lenient(&sharp);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(old.controller.blurred_backgrounds(), BlurredBackgrounds::Hidden);
        assert!(old.controller.hides_blurred());
        assert_eq!(toml::to_string_pretty(&old).unwrap(), sharp, "read as Hidden, not rewritten");
    }

    /// Settings → Appearance → Sidebar round trip: nothing is written while everything shows,
    /// an older file (without the choice) shows everything, and ids this version doesn't know
    /// load without a problem and change nothing.
    #[test]
    fn desktop_sidebar_choice_round_trip() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("sidebar]") && !text.contains("hidden_sections"), "{text}");
        let mut c = Config::default();
        c.desktop.sidebar.set_entry("favorites", false);
        c.desktop.sidebar.set_section("platform", false);
        c.desktop.sidebar.set_section("tags", false);
        let text = toml::to_string_pretty(&c).unwrap();
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.desktop.sidebar, c.desktop.sidebar);
        assert!(!back.desktop.sidebar.shows_entry("favorites") && !back.desktop.sidebar.shows_section("tags"));

        let (old, problems) = Config::parse_lenient("[desktop]\nview = \"list\"\nshow_sidebar = true\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(old.desktop.sidebar.is_empty() && old.desktop.view == DesktopView::List);

        let future = "[desktop]\nview = \"list\"\n[desktop.sidebar]\nhidden_sections = [\"badges\", \"tags\"]\n\
                      hidden_entries = [\"all\", \"wishlist\"]\nsomething_new = 1\n";
        let (f, problems) = Config::parse_lenient(future);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!f.desktop.sidebar.shows_section("tags") && f.desktop.sidebar.shows_section("platform"));
        assert!(f.desktop.sidebar.shows_entry("all"), "All games always shows");
        assert_eq!(f.desktop.view, DesktopView::List);

        // Only one of the two lists written (the other is left out while empty).
        let (one, problems) = Config::parse_lenient("[desktop.sidebar]\nhidden_sections = [\"tags\"]\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!one.desktop.sidebar.shows_section("tags") && one.desktop.sidebar.hidden_entries.is_empty());
    }

    /// The choice's rules: All games and LIBRARY can't be hidden, setting twice keeps one id,
    /// showing again leaves no trace.
    #[test]
    fn desktop_sidebar_choice_set() {
        let mut s = SidebarChoice::default();
        s.set_entry("all", false);
        s.set_section("library", false);
        assert!(s.is_empty());
        s.set_section("genre", false);
        s.set_section("genre", false);
        assert_eq!(s.hidden_sections, ["genre"]);
        s.set_section("genre", true);
        assert!(s.is_empty());
    }

    /// The top bar shows every control by default, and nothing about it is written then.
    #[test]
    fn desktop_topbar_shows_everything_by_default() {
        let c = Config::default();
        assert!(TopBarItem::ALL.iter().all(|&i| c.desktop.topbar.shows(i)));
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("topbar"), "{text}");
    }

    /// Hidden top-bar controls survive a save and a load; a file from before the choice reads
    /// as everything shown; an id this version doesn't know is kept and ignored.
    #[test]
    fn desktop_topbar_choice_round_trip() {
        let mut c = Config::default();
        c.desktop.topbar.set(TopBarItem::Random, false);
        c.desktop.topbar.set(TopBarItem::Group, false);
        let text = toml::to_string_pretty(&c).unwrap();
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.desktop.topbar, c.desktop.topbar);
        assert!(!back.desktop.topbar.shows(TopBarItem::Random) && !back.desktop.topbar.shows(TopBarItem::Group));
        assert!(back.desktop.topbar.shows(TopBarItem::Search));

        let (old, problems) = Config::parse_lenient("[desktop]\nview = \"list\"\nshow_sidebar = true\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(old.desktop.topbar.is_empty());
        assert!(TopBarItem::ALL.iter().all(|&i| old.desktop.topbar.shows(i)));

        let future = "[desktop.topbar]\nhidden = [\"sort\", \"badges\"]\nsomething_new = 1\n";
        let (f, problems) = Config::parse_lenient(future);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!f.desktop.topbar.shows(TopBarItem::Sort) && f.desktop.topbar.shows(TopBarItem::Reverse));
        assert_eq!(f.desktop.topbar.hidden, ["sort", "badges"]);
    }

    /// Settings sections opened or closed by hand survive a save and a load; back to how they
    /// start, nothing is written; a file from before reads as every section as it starts.
    #[test]
    fn settings_sections_round_trip() {
        let mut c = Config::default();
        assert!(!toml::to_string_pretty(&c).unwrap().contains("settings_open"));
        c.desktop.set_section_open("controller.screen", false, true);
        c.desktop.set_section_open("general.startup", true, false);
        let text = toml::to_string_pretty(&c).unwrap();
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(back.desktop.section_open("controller.screen", false));
        assert!(!back.desktop.section_open("general.startup", true));
        assert!(back.desktop.section_open("general.updates", true), "untouched: as it starts");
        let mut c = back;
        c.desktop.set_section_open("controller.screen", false, false);
        c.desktop.set_section_open("general.startup", true, true);
        assert!(!toml::to_string_pretty(&c).unwrap().contains("settings_open"));
        let (old, problems) = Config::parse_lenient("[desktop]\nview = \"list\"\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(old.desktop.settings_open.is_empty());
    }

    /// Until the bar is arranged it keeps today's order, without what was taken off; the
    /// gamer card's level has its place after the view buttons.
    #[test]
    fn desktop_topbar_keeps_todays_order_until_arranged() {
        use crate::config::{Lanes, TopBarItem as I};
        let mut t = TopBarChoice::default();
        assert!(!t.customised());
        let today = Lanes::today();
        assert_eq!(today.left, [I::Name, I::Views, I::Card, I::CoverSize]);
        assert!(today.middle.is_empty());
        assert_eq!(today.right, [I::Search, I::Show, I::Random, I::Group, I::Sort, I::Reverse, I::Sidebar, I::Details]);
        assert_eq!(t.lanes(), today);
        t.set(I::Random, false);
        assert!(!t.customised(), "taking a control off doesn't arrange the bar");
        assert!(!t.lanes().right.contains(&I::Random));
        assert_eq!(t.hidden, ["random"]);
    }

    /// An arranged bar survives a save and a load; what isn't on it is listed as hidden too, so
    /// a Lodestar from before the layout leaves it off as well; the More switch is written only
    /// when off.
    #[test]
    fn desktop_topbar_layout_round_trip() {
        use crate::config::{Lanes, TopBarItem as I};
        let mut c = Config::default();
        let lanes = Lanes { left: vec![I::Sidebar], middle: vec![I::Search], right: vec![I::Details] };
        c.desktop.topbar.set_lanes(&lanes);
        c.desktop.topbar.more = false;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("more = false"), "{text}");
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.desktop.topbar, c.desktop.topbar);
        assert_eq!(back.desktop.topbar.lanes(), lanes);
        let off: Vec<&str> = back.desktop.topbar.hidden.iter().map(String::as_str).collect();
        assert_eq!(off, ["name", "views", "card", "cover_size", "show", "random", "group", "sort", "reverse"]);
        assert!(TopBarItem::ALL.iter().all(|&i| back.desktop.topbar.shows(i) == !off.contains(&i.key())));
        // What a Lodestar from before the layout reads: `hidden` alone, the rest unknown to it.
        #[derive(serde::Deserialize)]
        struct OldBar {
            #[serde(default)]
            hidden: Vec<String>,
        }
        #[derive(serde::Deserialize)]
        struct OldDesktop {
            topbar: OldBar,
        }
        #[derive(serde::Deserialize)]
        struct Old {
            desktop: OldDesktop,
        }
        let old: Old = toml::from_str(&text).unwrap();
        assert_eq!(old.desktop.topbar.hidden, back.desktop.topbar.hidden);
    }

    /// The stores' menu came with an update: nobody finds a new button on the bar, standard or
    /// arranged, and nothing says it was taken off. Put there by the player it stays; off again
    /// it leaves no trace.
    #[test]
    fn desktop_topbar_stores_only_when_asked_for() {
        use crate::config::{Lanes, TopBarItem as I};
        let mut t = TopBarChoice::default();
        assert!(!t.shows(I::Stores) && t.lanes().find(I::Stores).is_none());
        t.set(I::Stores, false);
        assert!(t.is_empty(), "{t:?}");
        t.set(I::Random, false);
        assert!(!t.shows(I::Stores), "a control taken off changes nothing about it");
        // Arranged before the update.
        let mut old = TopBarChoice {
            left: Some(vec!["views".into()]),
            right: Some(vec!["show".into(), "sort".into()]),
            ..Default::default()
        };
        assert!(!old.shows(I::Stores) && old.lanes().find(I::Stores).is_none());
        // Put on the bar: after Show, and kept over a save.
        for bar in [&mut t, &mut old] {
            bar.set(I::Stores, true);
            assert!(bar.shows(I::Stores) && bar.customised());
            let mut c = Config::default();
            c.desktop.topbar = bar.clone();
            let (back, problems) = Config::parse_lenient(&toml::to_string_pretty(&c).unwrap());
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(back.desktop.topbar.lanes().right[..2].last(), bar.lanes().right[..2].last());
            assert!(back.desktop.topbar.shows(I::Stores));
        }
        assert_eq!(old.lanes().right, [I::Show, I::Stores, I::Sort]);
        assert_eq!(t.lanes().right[..4], [I::Search, I::Show, I::Stores, I::Group]);
        assert!(!t.shows(I::Random), "what was off stays off");
        old.set(I::Stores, false);
        assert!(!old.shows(I::Stores) && !old.hidden.contains(&"stores".to_string()), "{old:?}");
        t.reset();
        assert!(!t.shows(I::Stores) && t.lanes() == Lanes::today());
    }

    /// Reset brings the standard bar back: no layout, everything on it, More on; a newer
    /// Lodestar's choices stay.
    #[test]
    fn desktop_topbar_reset() {
        use crate::config::{Lanes, TopBarItem as I};
        let mut t = TopBarChoice { hidden: vec!["badges".into()], ..Default::default() };
        t.set_lanes(&Lanes { left: vec![I::Views], middle: vec![I::Search], right: vec![I::Sort] });
        t.more = false;
        t.reset();
        assert!(!t.customised() && t.more);
        assert_eq!(t.hidden, ["badges"]);
        assert_eq!(t.lanes(), Lanes::today());
    }

    /// On an arranged bar a control put back goes to its own part, where today's order puts it;
    /// an id this version doesn't know, or one listed twice, is left out of the layout.
    #[test]
    fn desktop_topbar_put_back_goes_home() {
        use crate::config::{Lanes, TopBarItem as I};
        let mut t = TopBarChoice::default();
        t.set_lanes(&Lanes { left: vec![I::Views], middle: vec![I::Search], right: vec![I::Sort, I::Details] });
        t.set(I::Reverse, true);
        assert_eq!(t.lanes().right, [I::Sort, I::Reverse, I::Details]);
        t.set(I::Name, true);
        assert_eq!(t.lanes().left, [I::Name, I::Views]);
        t.set(I::Search, false);
        assert!(t.lanes().middle.is_empty());
        assert!(t.hidden.contains(&"search".to_string()));
        t.right = Some(vec!["sort".into(), "badges".into(), "sort".into()]);
        assert_eq!(t.lanes().right, [I::Sort]);
    }

    /// Hiding twice keeps one id; showing again leaves no trace.
    #[test]
    fn desktop_topbar_choice_set() {
        let mut t = TopBarChoice::default();
        t.set(TopBarItem::Search, false);
        t.set(TopBarItem::Search, false);
        assert_eq!(t.hidden, ["search"]);
        t.set(TopBarItem::Search, true);
        assert!(t.is_empty());
    }

    /// Settings → Categories round trip: nothing is written while nothing was chosen; a wrong
    /// value drops only itself.
    #[test]
    fn controller_categories_round_trip() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("categories"), "{text}");
        let mut c = Config::default();
        c.controller.categories.set("steam", true, false);
        c.controller.categories.set("pc", false, true);
        let text = toml::to_string_pretty(&c).unwrap();
        let back = Config::parse_lenient(&text).0;
        assert_eq!(back.controller.categories, c.controller.categories);
        let (bad, problems) = Config::parse_lenient("[controller]\ntheme = \"Shelf\"\ncategories = 5\n");
        assert!(bad.controller.categories.is_empty() && !problems.is_empty());
        assert_eq!(bad.controller.theme, "Shelf");
    }

    #[test]
    fn config_of_a_removed_source_still_loads() {
        // A config from 0.16.2 and before: ScreenScraper's credentials and its place in the
        // artwork source lists. Everything else is kept, the old source silently goes.
        let old = r#"
[metadata]
thegamesdb_key = "tgdb-key"
screenscraper_dev_id = "dev"
screenscraper_dev_password = "devpass"
screenscraper_user = "me"
screenscraper_password = "secret"
source_order = ["Steam", "ScreenScraper", "IGDB"]
sources_off = ["ScreenScraper", "Lutris"]
emu_source_order = ["libretro", "GameTDB", "ScreenScraper", "SteamGridDB"]
emu_sources_off = ["ScreenScraper", "Steam"]
"#;
        let (c, problems) = Config::parse_lenient(old);
        assert!(problems.is_empty(), "{problems:?}");
        let m = &c.metadata;
        assert_eq!(m.thegamesdb_key.as_deref(), Some("tgdb-key"));
        assert_eq!(m.source_order, ["Steam", "IGDB"]);
        assert_eq!(m.sources_off, ["Lutris"]);
        assert_eq!(m.emu_source_order, ["libretro", "GameTDB", "SteamGridDB"]);
        assert_eq!(m.emu_sources_off.as_deref(), Some(&["Steam".to_string()][..]));
        let rows = SourceList::ordered(crate::art::ArtList::Emulated, m);
        let names: Vec<&str> = rows.iter().map(|(k, _)| k.name()).collect();
        assert_eq!(&names[..4], ["libretro", "GameTDB", "SteamGridDB", "IGDB"], "no gap where it was");
        assert_eq!(rows.len(), crate::art::SourceKind::ALL.len());
        let saved = toml::to_string_pretty(&c).unwrap();
        assert!(!saved.to_lowercase().contains("screenscraper"), "{saved}");
    }

    #[test]
    fn roundtrip_and_partial() {
        let c = Config::default();
        let s = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(c, back);
        let partial: Config = toml::from_str("start_mode = \"controller\"\n[desktop]\nview = \"list\"\n").unwrap();
        assert_eq!(partial.start_mode, StartMode::Controller);
        assert_eq!(partial.desktop.view, DesktopView::List);
        assert_eq!(partial.desktop.cover_width, 170.0);
    }

    #[test]
    fn page_logo_shows_unless_turned_off() {
        assert!(Config::default().desktop.show_page_logo);
        let old: Config = toml::from_str("[desktop]\nview = \"details\"\n").unwrap();
        assert!(old.desktop.show_page_logo);
        let mut c = Config::default();
        c.desktop.show_page_logo = false;
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert!(!back.desktop.show_page_logo);
    }

    /// A file from before the game page's title was a choice reads its old switch: on is the
    /// logo or the name, off is neither.
    #[test]
    fn page_title_from_the_old_switch() {
        assert_eq!(Config::default().desktop.page_title(), TitleShown::LogoOrName);
        for (text, want) in [
            ("[desktop]\nview = \"details\"\n", TitleShown::LogoOrName),
            ("[desktop]\nshow_page_logo = true\n", TitleShown::LogoOrName),
            ("[desktop]\nshow_page_logo = false\n", TitleShown::Neither),
        ] {
            let (c, problems) = Config::parse_lenient(text);
            assert!(problems.is_empty(), "{text}: {problems:?}");
            assert_eq!(c.desktop.page_title, None, "{text}");
            assert_eq!(c.desktop.page_title(), want, "{text}");
        }
        // A choice this version can't read drops only itself: the old switch says.
        let (c, problems) = Config::parse_lenient("[desktop]\nshow_page_logo = false\npage_title = \"maybe\"\n");
        assert_eq!(c.desktop.page_title(), TitleShown::Neither);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    /// Each choice is saved and read back, and the old switch is written beside it so an older
    /// Lodestar, which reads only that, shows the logo (or name) or nothing as near as it can.
    #[test]
    fn page_title_choice_roundtrips_and_keeps_the_old_switch() {
        for (t, key, old) in [
            (TitleShown::LogoOrName, "logo_or_name", true),
            (TitleShown::LogoOnly, "logo_only", true),
            (TitleShown::Neither, "neither", false),
        ] {
            let mut c = Config::default();
            c.desktop.set_page_title(t);
            let saved = toml::to_string_pretty(&c).unwrap();
            let table: toml::Table = toml::from_str(&saved).unwrap();
            let desk = table["desktop"].as_table().unwrap();
            assert_eq!(desk["show_page_logo"].as_bool(), Some(old), "{saved}");
            assert_eq!(desk["page_title"].as_str(), Some(key), "{saved}");
            let (back, problems) = Config::parse_lenient(&saved);
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(back.desktop.page_title(), t);
            assert_eq!(back.desktop.show_page_logo, old);
            // Written by hand or by a newer Lodestar: the choice wins over the old switch.
            let text = format!("[desktop]\nshow_page_logo = {}\npage_title = \"{key}\"\n", !old);
            assert_eq!(Config::parse_lenient(&text).0.desktop.page_title(), t, "{text}");
        }
    }

    /// The side panel shows the logo or name unless chosen otherwise, in files from before too.
    #[test]
    fn panel_title_choice() {
        assert_eq!(Config::default().desktop.panel_title, TitleShown::LogoOrName);
        let old: Config = toml::from_str("[desktop]\nshow_page_logo = false\n").unwrap();
        assert_eq!(old.desktop.panel_title, TitleShown::LogoOrName);
        for t in TitleShown::ALL {
            let mut c = Config::default();
            c.desktop.panel_title = t;
            let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
            assert_eq!(back.desktop.panel_title, t);
            assert!(back.desktop.show_page_logo, "the page's switch stays as it was");
        }
        let (bad, problems) = Config::parse_lenient("[desktop]\npanel_title = \"maybe\"\nview = \"list\"\n");
        assert_eq!(bad.desktop.panel_title, TitleShown::LogoOrName);
        assert_eq!(bad.desktop.view, DesktopView::List);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn desktop_navigation_defaults_on() {
        let old: Config = toml::from_str("[controller]\nswap_ab = true\n").unwrap();
        assert!(old.controller.desktop_navigation);
        let off: Config = toml::from_str("[controller]\ndesktop_navigation = false\n").unwrap();
        assert!(!off.controller.desktop_navigation);
        let (bad, problems) = Config::parse_lenient("[controller]\ndesktop_navigation = \"maybe\"\nswap_ab = true\n");
        assert!(bad.controller.desktop_navigation && bad.controller.swap_ab);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn store_clips_are_off_and_unwritten_until_switched_on() {
        assert!(!Config::default().metadata.store_clips);
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("store_clips"));
        let on: Config = toml::from_str("[metadata]\nstore_clips = true\n").unwrap();
        assert!(on.metadata.store_clips);
        assert!(toml::to_string_pretty(&on).unwrap().contains("store_clips = true"));
        assert!(!toml::to_string_pretty(&on).unwrap().contains("store_clip_prefer"), "the default isn't written");
        let t: Config = toml::from_str("[metadata]\nstore_clip_prefer = \"trailer\"\n").unwrap();
        assert_eq!(t.metadata.store_clip_prefer, StoreClipPrefer::Trailer);
        assert!(toml::to_string_pretty(&t).unwrap().contains("store_clip_prefer = \"trailer\""));
    }

    #[test]
    fn rich_descriptions_default_off() {
        let old: Config = toml::from_str("[metadata]\nwikipedia = true\n").unwrap();
        assert!(!old.metadata.rich_descriptions);
        assert!(!Config::default().metadata.rich_descriptions);
        let on: Config = toml::from_str("[metadata]\nrich_descriptions = true\n").unwrap();
        assert!(on.metadata.rich_descriptions);
        let table: toml::Table = toml::from_str(&toml::to_string_pretty(&on).unwrap()).unwrap();
        assert_eq!(table["metadata"]["rich_descriptions"].as_bool(), Some(true));
        // An older Lodestar reads it as a key it doesn't know, which the metadata table skips
        // (as this one skips a newer version's key) without losing its other settings.
        let newer: Config = toml::from_str("[metadata]\nnewer_key = true\nwikipedia = false\n").unwrap();
        assert!(!newer.metadata.wikipedia);
        let (back, problems) = Config::parse_lenient("[metadata]\nrich_descriptions = \"maybe\"\nwikipedia = false\n");
        assert!(!back.metadata.rich_descriptions && !back.metadata.wikipedia);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn button_prompts_setting() {
        use crate::input::ButtonStyle as S;
        // Old configs (no key) load as Automatic.
        let old: Config = toml::from_str("[controller]\nswap_ab = true\n").unwrap();
        assert_eq!(old.controller.button_prompts, ButtonPrompts::Auto);
        assert!(old.controller.swap_ab);
        for (p, word) in [
            (ButtonPrompts::Auto, "auto"),
            (ButtonPrompts::Xbox, "xbox"),
            (ButtonPrompts::PlayStation, "playstation"),
            (ButtonPrompts::Nintendo, "nintendo"),
        ] {
            let mut c = Config::default();
            c.controller.button_prompts = p;
            let text = toml::to_string_pretty(&c).unwrap();
            assert!(text.contains(&format!("button_prompts = \"{word}\"")), "{text}");
            let back: Config = toml::from_str(&text).unwrap();
            assert_eq!(back.controller.button_prompts, p);
        }
        // A manual choice wins over the detected pad; Automatic follows it, Xbox without one.
        assert_eq!(ButtonPrompts::Nintendo.resolve(|| Some(S::PlayStation)), S::Nintendo);
        assert_eq!(ButtonPrompts::Xbox.resolve(|| Some(S::PlayStation)), S::Xbox);
        assert_eq!(ButtonPrompts::Auto.resolve(|| Some(S::PlayStation)), S::PlayStation);
        assert_eq!(ButtonPrompts::Auto.resolve(|| None), S::Xbox);
        // Cycling visits every choice.
        let mut p = ButtonPrompts::Auto;
        for want in [ButtonPrompts::Xbox, ButtonPrompts::PlayStation, ButtonPrompts::Nintendo, ButtonPrompts::Auto] {
            p = p.next();
            assert_eq!(p, want);
        }
    }

    #[test]
    fn keyboard_prompts_setting() {
        // Off for everyone until asked for: old configs and new ones alike.
        let old: Config = toml::from_str("[controller]\nswap_ab = true\n").unwrap();
        assert!(!old.controller.prompts_follow_input);
        assert!(!Config::default().controller.prompts_follow_input);
        let mut c = Config::default();
        c.controller.prompts_follow_input = true;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("prompts_follow_input = true"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.controller.prompts_follow_input);
    }

    #[test]
    fn emulation_defaults_and_lenient_rom_folders() {
        let e = EmulationConfig::default();
        assert!(e.auto_emulators && e.auto_folders && e.fullscreen);
        assert!(RomFolder::default().enabled);
        // A missing section and missing fields use the defaults.
        let c: Config = toml::from_str("[emulation.rom_folders.f1]\npath = \"/roms\"\n").unwrap();
        assert!(c.emulation.fullscreen && c.emulation.rom_folders["f1"].enabled);
        // One broken folder entry (and one bad field of another) drops only that.
        let text = r#"
[emulation]
fullscreen = false
[emulation.rom_folders]
f2 = "not a table"
[emulation.rom_folders.f1]
path = "/mnt/games/ps2"
platform = "sony_playstation2"
[emulation.rom_folders.f3]
path = "/mnt/games"
enabled = "yes"
[emulation.platform_emulator]
sony_playstation2 = "pcsx2/default"
"#;
        let (c, problems) = Config::parse_lenient(text);
        assert!(!problems.is_empty());
        let e = &c.emulation;
        assert!(!e.fullscreen);
        assert_eq!(e.rom_folders.len(), 2, "{:?}", e.rom_folders);
        assert_eq!(e.rom_folders["f1"].path, PathBuf::from("/mnt/games/ps2"));
        assert_eq!(e.rom_folders["f1"].platform, "sony_playstation2");
        assert_eq!(e.rom_folders["f3"].path, PathBuf::from("/mnt/games"));
        assert!(e.rom_folders["f3"].enabled);
        assert_eq!(e.platform_emulator["sony_playstation2"], "pcsx2/default");
        // And it round-trips.
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back.emulation, c.emulation);
    }

    #[test]
    fn one_bad_value_does_not_reset_everything() {
        let text = r#"
start_mode = "controller"
ui_scale = "huge"
future_setting = 3

[desktop]
view = "carousel"
cover_width = 220.0
sort = "playtime"

[metadata]
steamgriddb_key = "abc123"

[scan]
disabled_sources = ["itch"]
include_uninstalled = "yes"
"#;
        let (c, problems) = Config::parse_lenient(text);
        assert_eq!(c.start_mode, StartMode::Controller);
        assert_eq!(c.ui_scale, 1.0);
        assert_eq!(c.desktop.view, DesktopView::Grid);
        assert_eq!(c.desktop.cover_width, 220.0);
        assert_eq!(c.desktop.sort, SortBy::Playtime);
        assert_eq!(c.metadata.steamgriddb_key.as_deref(), Some("abc123"));
        assert_eq!(c.scan.disabled_sources, vec!["itch".to_string()]);
        // The bad value falls back to the default, whatever that is.
        assert_eq!(c.scan.include_uninstalled, ScanConfig::default().include_uninstalled);
        assert_eq!(problems.len(), 3, "{problems:?}");
        // Old configs with a whole section of the wrong shape.
        let (c, p) = Config::parse_lenient(
            "desktop = 5
ui_scale = 1.5
",
        );
        assert_eq!((c.ui_scale, c.desktop.cover_width, p.len()), (1.5, 170.0, 1));
        // NaN would poison the zoom factor.
        let (c, _) = Config::parse_lenient(
            "ui_scale = nan
[desktop]
cover_width = -inf
",
        );
        assert_eq!((c.ui_scale, c.desktop.cover_width), (1.0, 170.0));
    }

    #[test]
    fn one_bad_game_option_drops_only_itself() {
        use crate::game_options::{FlagSetting, Tri};
        let text = r#"
[game_options]
hdr = "on"
gs_filter = "bicubic"

[game_options.gs_more]
"--rt" = "on"
"--hdr-itm-enabled" = 5

[game_options_by_source.steam]
gs_sharpness = 300
mangohud = "on"

[game_options_by_source.heroic]
gs_sharpness = 5
"#;
        let (c, problems) = Config::parse_lenient(text);
        assert_eq!(c.game_options.hdr, Tri::On);
        assert_eq!(c.game_options.gs_filter, None);
        assert_eq!(c.game_options.gs_more.get("--rt"), Some(&FlagSetting::On));
        assert!(!c.game_options.gs_more.contains_key("--hdr-itm-enabled"));
        let steam = &c.game_options_by_source["steam"];
        assert_eq!((steam.mangohud, steam.gs_sharpness), (Tri::On, None));
        assert_eq!(c.game_options_by_source["heroic"].gs_sharpness, Some(5), "other libraries survive");
        // Reported, so Config::load keeps a .bak of the original.
        let joined = problems.join("\n");
        assert_eq!(problems.len(), 3, "{joined}");
        for p in [
            "game_options.gs_filter",
            "game_options.gs_more.--hdr-itm-enabled",
            "game_options_by_source.steam.gs_sharpness",
        ] {
            assert!(joined.contains(p), "{p}: {joined}");
        }
        // The strict loader agrees (it is what parse_lenient tries first).
        let strict: Config = toml::from_str(text).unwrap();
        assert_eq!(strict, c);
        // With another bad setting (the per-leaf merge path), each problem is listed once.
        let (c, p) = Config::parse_lenient(&format!("ui_scale = \"big\"\n{text}"));
        assert_eq!((c.ui_scale, c.game_options.hdr), (1.0, Tri::On));
        assert_eq!(c.game_options_by_source["heroic"].gs_sharpness, Some(5));
        assert_eq!(p.len(), 4, "{p:?}");
        // A non-table where a library's options belong drops only that library.
        let (c, p) = Config::parse_lenient(
            "[game_options_by_source]\nsteam = 5\n[game_options_by_source.heroic]\nmangohud = \"on\"\n",
        );
        assert_eq!(c.game_options_by_source["heroic"].mangohud, Tri::On);
        assert_eq!(p.len(), 1, "{p:?}");
        // A valid config reports nothing.
        let (_, p) =
            Config::parse_lenient("[game_options]\nhdr = \"on\"\n[game_options_by_source.steam]\nmangohud = \"off\"\n");
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    fn tables_missing_from_the_defaults_merge_per_leaf() {
        let (c, p) = Config::parse_lenient("[addons.settings.foo]\nkey = \"x\"\nbad = 5\n");
        assert_eq!(c.addons.settings["foo"].get("key").map(String::as_str), Some("x"));
        assert!(!c.addons.settings["foo"].contains_key("bad"));
        assert_eq!(p, vec!["ignored invalid `addons.settings.foo.bad`".to_string()]);
        // A table where a non-table belongs is still rejected whole.
        let (c, p) = Config::parse_lenient("ui_scale = 1.5\n[scan.disabled_sources]\na = 1\n");
        assert_eq!(c.ui_scale, 1.5);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn launcher_settings_default_and_parse() {
        let c = Config::default();
        assert!(c.launchers.hide_launchers && c.launchers.close_launchers_after);
        assert_eq!(c.launchers.one_game_at_a_time, OneGameAtATime::Ask);
        // Old configs without the section keep the defaults.
        let (c, p) = Config::parse_lenient("ui_scale = 1.25\n");
        assert_eq!((c.launchers, p.len()), (LaunchersConfig::default(), 0));
        let (c, p) =
            Config::parse_lenient("[launchers]\nhide_launchers = false\none_game_at_a_time = \"close_running\"\n");
        assert!(p.is_empty(), "{p:?}");
        assert!(!c.launchers.hide_launchers && c.launchers.close_launchers_after);
        assert_eq!(c.launchers.one_game_at_a_time, OneGameAtATime::CloseRunning);
        let (c, p) = Config::parse_lenient("[launchers]\none_game_at_a_time = \"sometimes\"\n");
        assert_eq!((c.launchers.one_game_at_a_time, p.len()), (OneGameAtATime::Ask, 1));
        let s = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(s.contains("one_game_at_a_time = \"ask\""), "{s}");
    }

    #[test]
    fn when_closing_defaults_and_migrates_the_old_setting() {
        let d = Config::default();
        assert_eq!((d.when_closing, d.tray_icon, d.tray_hint_shown), (None, true, false));
        assert_eq!(WhenClosing::effective(None, true), WhenClosing::TrayWhilePlaying);
        assert_eq!(WhenClosing::effective(None, false), WhenClosing::MinimiseWhilePlaying);
        assert_eq!(WhenClosing::effective(Some(WhenClosing::Ask), true), WhenClosing::Ask);
        // Older configs don't have it.
        let (c, p) = Config::parse_lenient("ui_scale = 1.25\n");
        assert_eq!((c.when_closing, c.tray_icon, p.len()), (None, true, 0));
        // 0.3's setting: minimise (the old default) becomes automatic; quit and ask stay.
        for (old, new) in [("minimise", None), ("quit", Some(WhenClosing::Quit)), ("ask", Some(WhenClosing::Ask))] {
            let (c, p) = Config::parse_lenient(&format!("close_while_playing = \"{old}\"\n"));
            assert_eq!((c.when_closing, c.close_while_playing, p.len()), (new, None, 0), "{old}");
        }
        // A new value wins over an old one left in the file.
        let (c, _) = Config::parse_lenient("close_while_playing = \"quit\"\nwhen_closing = \"tray_always\"\n");
        assert_eq!(c.when_closing, Some(WhenClosing::TrayAlways));
        let (c, p) = Config::parse_lenient("when_closing = \"explode\"\n");
        assert_eq!((c.when_closing, p.len()), (None, 1));
        let (c, p) = Config::parse_lenient("close_while_playing = \"explode\"\nui_scale = 2.0\n");
        assert_eq!((c.when_closing, c.ui_scale, p.len()), (None, 2.0, 1));
        // Saved: the new key only; automatic isn't written at all.
        let s = toml::to_string_pretty(&Config { when_closing: Some(WhenClosing::MinimiseWhilePlaying), ..c }).unwrap();
        assert!(s.contains("when_closing = \"minimise_while_playing\"") && !s.contains("close_while_playing"), "{s}");
        assert_eq!(Config::parse_lenient(&s).0.when_closing, Some(WhenClosing::MinimiseWhilePlaying));
        let s = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!s.contains("when_closing") && s.contains("tray_icon = true"), "{s}");
    }

    /// The app icon: unset (the default) is left out of config.toml; a choice is kept; a key a
    /// Lodestar doesn't know is passed over, as an older one passes over this one.
    #[test]
    fn app_icon_default_and_round_trip() {
        let d = Config::default();
        assert_eq!(d.app_icon, "");
        let s = toml::to_string_pretty(&d).unwrap();
        assert!(!s.contains("app_icon"), "{s}");
        let (c, p) = Config::parse_lenient("ui_scale = 1.25\n");
        assert_eq!((c.app_icon.as_str(), p.len()), ("", 0), "configs from before it");
        for id in ["star-chart", "custom"] {
            let s = toml::to_string_pretty(&Config { app_icon: id.into(), ..Config::default() }).unwrap();
            assert!(s.contains(&format!("app_icon = \"{id}\"")), "{s}");
            let (back, p) = Config::parse_lenient(&s);
            assert_eq!((back.app_icon.as_str(), p.len()), (id, 0));
        }
        let (c, p) = Config::parse_lenient("app_icon = \"star-chart\"\nsome_later_setting = 3\n");
        assert_eq!((c.app_icon.as_str(), p.len()), ("star-chart", 0));
    }

    #[test]
    fn broken_file_is_backed_up_and_save_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "start_mode = \"controller\"\n[desktop\nview = ").unwrap();
        let c = Config::load_file(&path);
        assert_eq!(c, Config::default());
        let bak = dir.path().join("config.toml.bak");
        assert!(std::fs::read_to_string(&bak).unwrap().contains("[desktop"));
        c.save(&path).unwrap();
        assert!(!dir.path().join("config.toml.tmp").exists());
        assert_eq!(Config::load_file(&path), c);
        // A valid file is never backed up.
        std::fs::remove_file(&bak).unwrap();
        let _ = Config::load_file(&path);
        assert!(!bak.exists());
        // Missing file: defaults, no backup; a first start has nothing from before to check,
        // and shows the welcome step.
        let mut first = Config::default();
        first.emulation.emulator_dirs_checked = true;
        first.welcome_pending = true;
        first.controller.guide_opens_controller_mode = true;
        assert_eq!(Config::load_file(&dir.path().join("nope.toml")), first);
        // Configs from before don't have the flags: they get the one-time check, never the step.
        let old = Config::parse_lenient("[emulation]\nauto_emulators = false\n").0;
        assert!(!old.emulation.emulator_dirs_checked && !old.welcome_pending);
    }

    /// A new install's menu button opens controller mode from the desktop; settings from before
    /// keep what they had, whether the line is there or not.
    #[test]
    fn only_a_new_install_switches_to_controller_mode_with_the_menu_button() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let fresh = Config::load_file(&path);
        assert!(fresh.controller.guide_opens_controller_mode, "a new install");
        fresh.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("guide_opens_controller_mode = true"));
        assert!(Config::load_file(&path).controller.guide_opens_controller_mode, "saved, and kept");
        // Settings as an earlier version wrote them, with and without the line.
        let old = "start_mode = \"desktop\"\nui_scale = 1.0\n\n[controller]\ntheme = \"Shelf\"\nfullscreen = true\n\
                   swap_ab = false\nallow_quit = true\n";
        for (line, on) in [
            ("", false),
            ("guide_opens_controller_mode = false\n", false),
            ("guide_opens_controller_mode = true\n", true),
        ] {
            std::fs::write(&path, format!("{old}{line}")).unwrap();
            assert_eq!(Config::load_file(&path).controller.guide_opens_controller_mode, on, "{line:?}");
        }
        assert!(!Config::default().controller.guide_opens_controller_mode, "a missing line reads as off");
    }

    #[test]
    fn welcome_flag_is_saved_only_while_pending() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut c = Config::load_file(&path);
        c.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("welcome_pending = true"));
        assert!(Config::load_file(&path).welcome_pending, "unanswered: shown again next start");
        c.welcome_pending = false;
        c.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("welcome_pending"));
        assert!(!Config::load_file(&path).welcome_pending);
    }

    #[test]
    fn exclude_rules_roundtrip_and_old_configs_load() {
        // A config from before 4e has no [exclude]: no user rules, every built-in on.
        let (c, p) = Config::parse_lenient("start_mode = \"desktop\"\n[scan]\non_startup = false\n");
        assert!(p.is_empty());
        assert_eq!(c.exclude, ExcludeConfig::default());
        let mut c = Config::default();
        c.exclude.rules.push(ExcludeRule { pattern: "Proton *".into(), source: Some("lutris".into()), enabled: false });
        c.exclude.rules.push(ExcludeRule { pattern: "*Redist*".into(), ..Default::default() });
        c.exclude.builtin_off.push("setup".into());
        let s = toml::to_string_pretty(&c).unwrap();
        let (back, p) = Config::parse_lenient(&s);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(back.exclude, c.exclude);
        // A rule without `enabled` is on.
        let (c, _) = Config::parse_lenient("[[exclude.rules]]\npattern = \"Foo*\"\n");
        assert_eq!(c.exclude.rules, vec![ExcludeRule { pattern: "Foo*".into(), source: None, enabled: true }]);
    }

    /// Settings that no longer exist (the controller's "extra lists" switch) are ignored without
    /// resetting anything else or asking for a backup.
    #[test]
    fn removed_settings_still_load() {
        let (c, problems) = Config::parse_lenient("[controller]\nextra_lists = \"hide\"\nswap_ab = true\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert!(c.controller.swap_ab);
    }
}
