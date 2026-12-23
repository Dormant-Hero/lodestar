//! Desktop-mode settings: the library view (grid / list / details), sorting, grouping, quick
//! filter presets, and the windows' remembered sizes.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DesktopView {
    #[default]
    Grid,
    List,
    Details,
}

/// Sort order of game lists. The normal (not reversed, `descending = false`) direction is the
/// useful one for each: A→Z for `Name`, `Source`, `InstallFolder` and `RomPath`, shortest first
/// for `TimeToBeat`, newest / most / biggest / best first for the others, `Completion` in its
/// status order (see `Library::sort`).
/// Games without the value (no size, no score …) stay at the end in both directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    Added,
    /// Release date (the full date when known, else the year). Kept as `release_year` in
    /// config files written before 0.9.
    ReleaseYear,
    Source,
    PlayCount,
    InstallSize,
    Completion,
    UserScore,
    /// Last time the game's data changed (edits, favourite, tags, metadata, artwork).
    Modified,
    InstallFolder,
    /// The ROM file of emulated games.
    RomPath,
    /// Share of achievements unlocked (games without any last).
    Achievements,
    /// How long the main story takes (`TimeToBeat::typical`), shortest first: what can I finish
    /// this weekend. Games without one last.
    TimeToBeat,
}

impl SortBy {
    /// In menu order.
    pub const ALL: [SortBy; 15] = [
        SortBy::Name,
        SortBy::LastPlayed,
        SortBy::Playtime,
        SortBy::PlayCount,
        SortBy::Added,
        SortBy::Modified,
        SortBy::ReleaseYear,
        SortBy::UserScore,
        SortBy::Completion,
        SortBy::Achievements,
        SortBy::TimeToBeat,
        SortBy::InstallSize,
        SortBy::Source,
        SortBy::InstallFolder,
        SortBy::RomPath,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::LastPlayed => "Last played",
            SortBy::Playtime => "Play time",
            SortBy::Added => "Recently added",
            SortBy::ReleaseYear => "Release date",
            SortBy::Source => "Source",
            SortBy::PlayCount => "Play count",
            SortBy::InstallSize => "Install size",
            SortBy::Completion => "Completion",
            SortBy::UserScore => "User score",
            SortBy::Modified => "Recently modified",
            SortBy::InstallFolder => "Install folder",
            SortBy::RomPath => "ROM file",
            SortBy::Achievements => "Achievements",
            SortBy::TimeToBeat => "Time to beat",
        }
    }
}

/// Group headers in the desktop views (Grid, List, Details list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    #[default]
    None,
    Source,
    Platform,
    Genre,
    Developer,
    Publisher,
    ReleaseYear,
    Installed,
    Completion,
    /// Today / This week / This month / Earlier / Never.
    LastPlayed,
    /// Play time buckets.
    Playtime,
    /// The drive (mount point) of the install folder / ROM.
    InstallDrive,
    Tag,
    /// The user's own collections.
    Collection,
}

impl GroupBy {
    /// In menu order.
    pub const ALL: [GroupBy; 14] = [
        GroupBy::None,
        GroupBy::Source,
        GroupBy::Platform,
        GroupBy::Genre,
        GroupBy::Developer,
        GroupBy::Publisher,
        GroupBy::ReleaseYear,
        GroupBy::Installed,
        GroupBy::Completion,
        GroupBy::LastPlayed,
        GroupBy::Playtime,
        GroupBy::InstallDrive,
        GroupBy::Tag,
        GroupBy::Collection,
    ];
    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => "None",
            GroupBy::Source => "Source",
            GroupBy::Platform => "Platform",
            GroupBy::Genre => "Genre",
            GroupBy::Developer => "Developer",
            GroupBy::Publisher => "Publisher",
            GroupBy::ReleaseYear => "Release year",
            GroupBy::Installed => "Installed",
            GroupBy::Completion => "Completion",
            GroupBy::LastPlayed => "Last played",
            GroupBy::Playtime => "Play time",
            GroupBy::InstallDrive => "Install drive",
            GroupBy::Tag => "Tag",
            GroupBy::Collection => "Collection",
        }
    }
    /// Stable short key (remembered collapsed groups, testing hooks).
    pub fn key(self) -> &'static str {
        match self {
            GroupBy::None => "none",
            GroupBy::Source => "source",
            GroupBy::Platform => "platform",
            GroupBy::Genre => "genre",
            GroupBy::Developer => "developer",
            GroupBy::Publisher => "publisher",
            GroupBy::ReleaseYear => "release_year",
            GroupBy::Installed => "installed",
            GroupBy::Completion => "completion",
            GroupBy::LastPlayed => "last_played",
            GroupBy::Playtime => "playtime",
            GroupBy::InstallDrive => "install_drive",
            GroupBy::Tag => "tag",
            GroupBy::Collection => "collection",
        }
    }
}

/// The quick presets next to the search box (they narrow whatever the sidebar shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuickPreset {
    #[default]
    All,
    Installed,
    Favorites,
    /// Played games, last played first.
    Recent,
    /// Played games, most play time first.
    MostPlayed,
}

impl QuickPreset {
    pub const ALL: [QuickPreset; 5] = [
        QuickPreset::All,
        QuickPreset::Installed,
        QuickPreset::Favorites,
        QuickPreset::Recent,
        QuickPreset::MostPlayed,
    ];
    pub fn label(self) -> &'static str {
        match self {
            QuickPreset::All => "All",
            QuickPreset::Installed => "Installed",
            QuickPreset::Favorites => "Favourites",
            QuickPreset::Recent => "Recent",
            QuickPreset::MostPlayed => "Most played",
        }
    }
    pub fn tip(self) -> &'static str {
        match self {
            QuickPreset::All => "Every game",
            QuickPreset::Installed => "Only installed games",
            QuickPreset::Favorites => "Only favourites",
            QuickPreset::Recent => "Recently played, newest first",
            QuickPreset::MostPlayed => "Played games, most play time first",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopConfig {
    pub view: DesktopView,
    pub sort: SortBy,
    pub sort_descending: bool,
    /// Cover width in the grid view, logical px.
    pub cover_width: f32,
    pub show_sidebar: bool,
    pub show_details_panel: bool,
    /// Old "Installed" toggle; kept in sync with `preset` (true = `QuickPreset::Installed`).
    pub installed_only: bool,
    pub show_hidden: bool,
    /// Quick preset next to the search box.
    pub preset: QuickPreset,
    /// Group headers in every view.
    pub group_by: GroupBy,
    /// Collapsed groups, as "<group by key>:<group key>".
    pub collapsed_groups: Vec<String>,
    /// Blurred game background behind the whole window: None = as the theme says.
    pub background_image: Option<bool>,
    /// Small gamepad badge on covers of games with full controller support.
    pub controller_badge: bool,
    /// Something over the background at the top of the Details view's game page (false: neither
    /// logo nor name). Kept for older versions, which read only this; `page_title` says which.
    pub show_page_logo: bool,
    /// What the game page shows over its background. None in files from before it was a
    /// choice: `show_page_logo` says (see [`DesktopConfig::page_title`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_title: Option<TitleShown>,
    /// What the Grid and List views' side panel shows over the game's background.
    pub panel_title: TitleShown,
    /// The Sessions list (play history) on the game page and in the side panel. Off by default:
    /// the page stays as it was until the player asks for it.
    pub show_sessions: bool,
    /// Settings, Add-ons, Edit game details, Emulated games… and the artwork editor open in their
    /// own windows (off: drawn inside the main window, as before).
    pub own_windows: bool,
    /// Those windows' and the main window's (`main`) last size and position, by window key
    /// ("main", "settings", "addons", "edit", …).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub windows: std::collections::BTreeMap<String, WindowGeom>,
    /// What the sidebar leaves out (Settings → Appearance → Sidebar).
    #[serde(skip_serializing_if = "SidebarChoice::is_empty")]
    pub sidebar: SidebarChoice,
    /// What the top bar leaves out (Settings → Appearance → Top bar).
    #[serde(skip_serializing_if = "TopBarChoice::is_empty")]
    pub topbar: TopBarChoice,
    /// Settings sections opened or closed by hand, by "<page>.<section>" ("controller.screen"):
    /// only the ones that differ from how the section starts.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings_open: std::collections::BTreeMap<String, bool>,
}

/// What shows over a game's background on its page or in the side panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TitleShown {
    /// The logo, or the game's name when it has no logo.
    #[default]
    LogoOrName,
    /// The logo; nothing for a game without one.
    LogoOnly,
    Neither,
}

impl TitleShown {
    /// In menu order.
    pub const ALL: [TitleShown; 3] = [TitleShown::LogoOrName, TitleShown::LogoOnly, TitleShown::Neither];

    pub fn label(self) -> &'static str {
        match self {
            TitleShown::LogoOrName => "Logo, or the name when there's no logo",
            TitleShown::LogoOnly => "Logo only, never the name",
            TitleShown::Neither => "Neither",
        }
    }

    pub fn logo(self) -> bool {
        self != TitleShown::Neither
    }

    pub fn name(self) -> bool {
        self == TitleShown::LogoOrName
    }
}

impl DesktopConfig {
    /// What the game page shows: the choice, or for a file from before it, the old switch's
    /// (on: logo or name, off: neither).
    pub fn page_title(&self) -> TitleShown {
        self.page_title.unwrap_or(if self.show_page_logo { TitleShown::LogoOrName } else { TitleShown::Neither })
    }

    /// Choose what the game page shows; the old switch follows, for older versions.
    pub fn set_page_title(&mut self, t: TitleShown) {
        self.page_title = Some(t);
        self.show_page_logo = t.logo();
    }
}

/// Settings → Appearance → Sidebar: the LIBRARY entries ("installed", "favorites" …) and the
/// sections ("collections", "platform", "tags" …) the user took out of the sidebar. Only what
/// was taken out is kept, so everything shows by default, including sections added later. An
/// id this version doesn't know is kept and ignored. All games and the LIBRARY section always
/// show, so every game that isn't hidden stays one click away. Hidden games are there too
/// while Settings → Libraries shows them in the library; else they are under the Hidden
/// entry, or, with that taken out, listed in Settings → Libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarChoice {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_entries: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_sections: Vec<String>,
}

impl SidebarChoice {
    /// The All games entry, never taken out.
    pub const ALL_GAMES: &str = "all";
    /// The section holding All games, never hidden.
    pub const LIBRARY: &str = "library";

    pub fn is_empty(&self) -> bool {
        self.hidden_entries.is_empty() && self.hidden_sections.is_empty()
    }

    /// Does the sidebar show LIBRARY entry `id`?
    pub fn shows_entry(&self, id: &str) -> bool {
        id == Self::ALL_GAMES || !self.hidden_entries.iter().any(|x| x == id)
    }

    /// Does the sidebar show section `id`?
    pub fn shows_section(&self, id: &str) -> bool {
        id == Self::LIBRARY || !self.hidden_sections.iter().any(|x| x == id)
    }

    pub fn set_entry(&mut self, id: &str, shown: bool) {
        if id != Self::ALL_GAMES {
            set_listed(&mut self.hidden_entries, id, !shown);
        }
    }

    pub fn set_section(&mut self, id: &str, shown: bool) {
        if id != Self::LIBRARY {
            set_listed(&mut self.hidden_sections, id, !shown);
        }
    }
}

/// Put `id` in `list` once, or take it out.
fn set_listed(list: &mut Vec<String>, id: &str, listed: bool) {
    let present = list.iter().any(|x| x == id);
    if listed && !present {
        list.push(id.to_string());
    } else if !listed {
        list.retain(|x| x != id);
    }
}

/// A control of the desktop top bar that can be taken off it (Settings → Appearance → Top
/// bar). The ☰ menu always stays: it is the way to Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopBarItem {
    /// The LODESTAR name at the left (only in a wide window).
    Name,
    /// Details / Grid / List.
    Views,
    /// The Grid view's cover size slider.
    CoverSize,
    Search,
    /// The Show: choice (quick presets).
    Show,
    Random,
    Group,
    Sort,
    /// The sort direction button.
    Reverse,
    /// The button showing or hiding the sidebar.
    Sidebar,
    /// The button showing or hiding the details panel.
    Details,
}

impl TopBarItem {
    /// Left to right, as the bar draws them.
    pub const ALL: [TopBarItem; 11] = [
        TopBarItem::Name,
        TopBarItem::Views,
        TopBarItem::CoverSize,
        TopBarItem::Search,
        TopBarItem::Show,
        TopBarItem::Random,
        TopBarItem::Group,
        TopBarItem::Sort,
        TopBarItem::Reverse,
        TopBarItem::Sidebar,
        TopBarItem::Details,
    ];

    /// The id kept in config.toml.
    pub fn key(self) -> &'static str {
        match self {
            TopBarItem::Name => "name",
            TopBarItem::Views => "views",
            TopBarItem::CoverSize => "cover_size",
            TopBarItem::Search => "search",
            TopBarItem::Show => "show",
            TopBarItem::Random => "random",
            TopBarItem::Group => "group",
            TopBarItem::Sort => "sort",
            TopBarItem::Reverse => "reverse",
            TopBarItem::Sidebar => "sidebar",
            TopBarItem::Details => "details",
        }
    }

    /// Its tick-box in Settings.
    pub fn label(self) -> &'static str {
        match self {
            TopBarItem::Name => "Lodestar name",
            TopBarItem::Views => "View buttons",
            TopBarItem::CoverSize => "Cover size",
            TopBarItem::Search => "Search",
            TopBarItem::Show => "Show: choice",
            TopBarItem::Random => "Random game",
            TopBarItem::Group => "Group",
            TopBarItem::Sort => "Sort",
            TopBarItem::Reverse => "Reverse order",
            TopBarItem::Sidebar => "Sidebar button",
            TopBarItem::Details => "Details panel button",
        }
    }
}

/// Settings → Appearance → Top bar: the controls the user took off the desktop top bar. Only
/// what was taken out is kept, so everything shows by default, including controls added later.
/// An id this version doesn't know is kept and ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TopBarChoice {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl TopBarChoice {
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }

    /// Does the top bar show `item`?
    pub fn shows(&self, item: TopBarItem) -> bool {
        !self.hidden.iter().any(|x| x == item.key())
    }

    pub fn set(&mut self, item: TopBarItem, shown: bool) {
        set_listed(&mut self.hidden, item.key(), !shown);
    }
}

/// A window's size (logical px) and, where the session tells (X11), its position.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowGeom {
    pub w: f32,
    pub h: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// Maximised (`w` / `h` are then the size from before).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maximized: bool,
    /// The desktop's scale (pixels per logical px) when it was saved: X11 monitors are read in
    /// pixels, the place above is logical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        DesktopConfig {
            view: DesktopView::Grid,
            sort: SortBy::Name,
            sort_descending: false,
            cover_width: 170.0,
            show_sidebar: true,
            show_details_panel: true,
            installed_only: false,
            show_hidden: false,
            preset: QuickPreset::All,
            group_by: GroupBy::None,
            collapsed_groups: vec![],
            background_image: None,
            controller_badge: true,
            show_page_logo: true,
            page_title: None,
            panel_title: TitleShown::LogoOrName,
            show_sessions: false,
            own_windows: true,
            windows: Default::default(),
            sidebar: SidebarChoice::default(),
            topbar: TopBarChoice::default(),
            settings_open: Default::default(),
        }
    }
}

impl DesktopConfig {
    /// Whether the Settings section `key` is open; `start` is how it starts.
    pub fn section_open(&self, key: &str, start: bool) -> bool {
        self.settings_open.get(key).copied().unwrap_or(start)
    }

    /// Open or close the Settings section `key` (`start`: how it starts). Back to how it starts
    /// leaves no trace.
    pub fn set_section_open(&mut self, key: &str, start: bool, open: bool) {
        if open == start {
            self.settings_open.remove(key);
        } else {
            self.settings_open.insert(key.to_string(), open);
        }
    }
}
