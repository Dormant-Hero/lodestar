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
    /// The player's own choices per desktop theme, by the theme's identity
    /// (`theme::identities`), as `ControllerConfig::theme_choices` keeps them for controller
    /// themes.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub theme_choices: std::collections::BTreeMap<String, DesktopThemeChoices>,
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
    /// The gamer card's level. Whether it shows is the gamer card's own choice
    /// (`gamer_card.bar_chip`); the layout says where.
    Card,
    /// The menu of the stores' own apps. Off the bar until the player puts it there
    /// ([`TopBarItem::starts_off`]).
    Stores,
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
            TopBarItem::Card => "card",
            TopBarItem::Stores => "stores",
        }
    }

    /// The item with this id, if this version knows it.
    pub fn from_key(key: &str) -> Option<TopBarItem> {
        TopBarItem::PLACED.into_iter().find(|i| i.key() == key)
    }

    /// Every item a layout can place, in the order they go back onto the bar: the controls, the
    /// gamer card's level and the stores' menu.
    pub const PLACED: [TopBarItem; 13] = [
        TopBarItem::Name,
        TopBarItem::Views,
        TopBarItem::Card,
        TopBarItem::CoverSize,
        TopBarItem::Search,
        TopBarItem::Show,
        TopBarItem::Stores,
        TopBarItem::Random,
        TopBarItem::Group,
        TopBarItem::Sort,
        TopBarItem::Reverse,
        TopBarItem::Sidebar,
        TopBarItem::Details,
    ];

    /// Not on the bar by default, so an update brings nobody a new button: the player puts it
    /// there. It isn't missed when it's off either (not "taken off", not in the More menu).
    pub fn starts_off(self) -> bool {
        self == TopBarItem::Stores
    }

    /// Where an item is in today's order, the default.
    pub fn default_lane(self) -> Lane {
        match self {
            TopBarItem::Name | TopBarItem::Views | TopBarItem::Card | TopBarItem::CoverSize => Lane::Left,
            _ => Lane::Right,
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
            TopBarItem::Card => "Gamer card level",
            TopBarItem::Stores => "Store apps",
        }
    }
}

/// A part of the top bar: after ☰ on the left, centred in the window, or at the right edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Left,
    Middle,
    Right,
}

/// What the top bar shows where, each part left to right. Only items this version knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lanes {
    pub left: Vec<TopBarItem>,
    pub middle: Vec<TopBarItem>,
    pub right: Vec<TopBarItem>,
}

impl Lanes {
    /// Today's order: the default for everyone who doesn't customise the bar.
    pub fn today() -> Lanes {
        let mut l = Lanes::order();
        for lane in [Lane::Left, Lane::Right] {
            l.lane_mut(lane).retain(|i| !i.starts_off());
        }
        l
    }

    /// Today's order with the items that start off the bar: where each goes when it is put there.
    pub fn order() -> Lanes {
        let lane = |l: Lane| TopBarItem::PLACED.into_iter().filter(|i| i.default_lane() == l).collect();
        Lanes { left: lane(Lane::Left), middle: vec![], right: lane(Lane::Right) }
    }

    pub fn lane(&self, l: Lane) -> &Vec<TopBarItem> {
        match l {
            Lane::Left => &self.left,
            Lane::Middle => &self.middle,
            Lane::Right => &self.right,
        }
    }

    pub fn lane_mut(&mut self, l: Lane) -> &mut Vec<TopBarItem> {
        match l {
            Lane::Left => &mut self.left,
            Lane::Middle => &mut self.middle,
            Lane::Right => &mut self.right,
        }
    }

    /// Which part `item` is in, if it is on the bar.
    pub fn find(&self, item: TopBarItem) -> Option<Lane> {
        [Lane::Left, Lane::Middle, Lane::Right].into_iter().find(|&l| self.lane(l).contains(&item))
    }

    fn remove(&mut self, item: TopBarItem) {
        for l in [Lane::Left, Lane::Middle, Lane::Right] {
            self.lane_mut(l).retain(|&i| i != item);
        }
    }
}

/// Settings → Appearance → Top bar: the controls the user took off the desktop top bar and,
/// once the bar was customised, where each one is. Only what was taken out is kept in `hidden`,
/// so everything shows by default, including controls added later. An id this version doesn't
/// know is kept in `hidden`; in the layout it is ignored, and left out once this version
/// arranges the bar again.
///
/// The layout (`left`, `middle`, `right`) is written only once the user arranges the bar; until
/// then the bar keeps today's order. `hidden` stays in step with it, so a Lodestar from before
/// the layout still leaves off what the user took off. (A control such a Lodestar puts back
/// stays off an arranged bar: the layout doesn't have it.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TopBarChoice {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// The ids after ☰, left to right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<Vec<String>>,
    /// The ids centred in the window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub middle: Option<Vec<String>>,
    /// The ids at the right edge, left to right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<Vec<String>>,
    /// The More button (•••) for the controls off the bar. Off, they are in the bar's
    /// right-click menu and ☰ → Top bar; the button still comes back while the bar is too short
    /// for what it holds.
    #[serde(skip_serializing_if = "is_true")]
    pub more: bool,
}

fn is_true(b: &bool) -> bool {
    *b
}

impl Default for TopBarChoice {
    fn default() -> Self {
        TopBarChoice { hidden: vec![], left: None, middle: None, right: None, more: true }
    }
}

impl TopBarChoice {
    pub fn is_empty(&self) -> bool {
        *self == TopBarChoice::default()
    }

    /// Has the user arranged the bar (Customise top bar)? Else it keeps today's order.
    pub fn customised(&self) -> bool {
        self.left.is_some() || self.middle.is_some() || self.right.is_some()
    }

    /// What the bar shows where: the user's layout, or today's order without what was taken
    /// off.
    pub fn lanes(&self) -> Lanes {
        let off = |i: &TopBarItem| self.hidden.iter().any(|x| x == i.key());
        if !self.customised() {
            let mut l = Lanes::today();
            for lane in [Lane::Left, Lane::Middle, Lane::Right] {
                l.lane_mut(lane).retain(|i| !off(i));
            }
            return l;
        }
        let mut seen = vec![];
        let mut read = |ids: &Option<Vec<String>>| -> Vec<TopBarItem> {
            ids.iter()
                .flatten()
                .filter_map(|k| TopBarItem::from_key(k))
                .filter(|i| {
                    let new = !seen.contains(i) && !off(i);
                    seen.push(*i);
                    new
                })
                .collect()
        };
        Lanes { left: read(&self.left), middle: read(&self.middle), right: read(&self.right) }
    }

    /// Does the top bar show `item` (on its bar, room allowing)? The same as finding it in
    /// `lanes()`, without building them: it is asked many times a frame.
    pub fn shows(&self, item: TopBarItem) -> bool {
        let key = item.key();
        if self.hidden.iter().any(|x| x == key) {
            return false;
        }
        if !self.customised() {
            return !item.starts_off();
        }
        [&self.left, &self.middle, &self.right].into_iter().flatten().flatten().any(|k| k == key)
    }

    /// Put `item` on the bar or take it off. Back on a customised bar, it goes to the part it is
    /// in by default, where today's order puts it among what is there. An item that starts off
    /// the bar has no place in the standard one: putting it there arranges the bar.
    pub fn set(&mut self, item: TopBarItem, shown: bool) {
        if !self.customised() && !(item.starts_off() && shown) {
            if item.starts_off() {
                return;
            }
            set_listed(&mut self.hidden, item.key(), !shown);
            return;
        }
        let mut lanes = self.lanes();
        lanes.remove(item);
        if shown {
            let home = item.default_lane();
            let order = Lanes::order();
            let rank = |i: &TopBarItem| order.lane(home).iter().position(|x| x == i);
            let lane = lanes.lane_mut(home);
            let at = lane.iter().take_while(|i| rank(i).is_some_and(|r| Some(r) < rank(&item))).count();
            lane.insert(at, item);
        }
        self.set_lanes(&lanes);
    }

    /// Back to the standard bar: today's order, every control of this version on it and the More
    /// button on. What a newer Lodestar took off stays off.
    pub fn reset(&mut self) {
        self.hidden.retain(|k| TopBarItem::from_key(k).is_none());
        (self.left, self.middle, self.right) = (None, None, None);
        self.more = true;
    }

    /// Keep `lanes` as the user's layout. What isn't in it is off the bar, and listed in
    /// `hidden` too for a Lodestar from before the layout.
    pub fn set_lanes(&mut self, lanes: &Lanes) {
        let ids = |v: &Vec<TopBarItem>| Some(v.iter().map(|i| i.key().to_string()).collect());
        self.left = ids(&lanes.left);
        self.middle = ids(&lanes.middle);
        self.right = ids(&lanes.right);
        for i in TopBarItem::PLACED {
            set_listed(&mut self.hidden, i.key(), lanes.find(i).is_none() && !i.starts_off());
        }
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
            theme_choices: Default::default(),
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
