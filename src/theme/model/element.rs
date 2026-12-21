//! Theme elements: every kind an element can be (`Element`), the defaults of their keys, and
//! the walkers over nested elements. (Re-exported from model.rs.)

use super::{
    Align, BoxKeys, Brush, Chain, Color, Common, Direction, Fit, GridTiles, Orientation, Overflow, Ref, Shadow, Sides,
    StackAlign, TextStyle, Tile, Unread, is_false, is_zero, is_zero_u32,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Read and written through lenient.rs, which wraps these derived (de)serializers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", tag = "type", rename_all = "lowercase")]
pub enum Element {
    /// A picture: the first of `path`'s entries that gives one (each a binding such as
    /// `{art.cover}`, or a theme file), or the first video its leading `"video:<file>"` entries
    /// name that exists (the game's own, then a default), played when videos can play (ffmpeg
    /// installed, Settings → Visuals → Theme videos) as `video_delay` / `video_fade` /
    /// `video_plays` say.
    Image {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        path: Chain,
        #[serde(default)]
        fit: Fit,
        /// Multiply colour: one, or two changing across the picture (a gradient of two stops
        /// along an axis). A blurred or tiled picture takes the first colour only, and a
        /// changing tint leaves out the edge `mask`.
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        tint: Option<Brush>,
        /// Repeat the picture to fill the box (`Tile`).
        #[serde(default, with = "super::value::tile")]
        tile: Option<Tile>,
        /// Laid over the picture (a gradient, usually, to make text over it readable).
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "super::lenient::opt_brush")]
        overlay: Option<Brush>,
        /// Drawn in the image's box when none of its pictures exist, e.g. "{collection.name}"
        /// for a per-console logo the theme has no file for ("" = nothing).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_text: Option<String>,
        /// Style of `fallback_text` (its size is fitted to the box; None = the theme's text).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_style: Option<TextStyle>,
        /// Drawn by a later version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<Box<Shadow>>,
        /// Seconds the picture shows before the video starts, each time the video's game is
        /// selected (0 = at once).
        #[serde(default, skip_serializing_if = "is_zero")]
        video_delay: f32,
        /// Seconds the video takes to fade in over the picture (0 = at once).
        #[serde(default, skip_serializing_if = "is_zero")]
        video_fade: f32,
        /// Times the video plays before the picture shows again (0 = it loops).
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        video_plays: u32,
    },
    /// Text with bindings. Long text wraps inside `size`; `scroll` auto-scrolls overflow slowly.
    Text {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        text: String,
        #[serde(default)]
        style: TextStyle,
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
        #[serde(default)]
        overflow: Overflow,
        #[serde(default)]
        max_lines: Option<u32>,
    },
    /// Rectangle painted with `color`, a colour or a gradient, with an optional border.
    Rect {
        #[serde(flatten)]
        common: Common,
        #[serde(default = "default_rect_color", deserialize_with = "super::lenient::brush")]
        color: Brush,
        #[serde(default)]
        border_color: Option<Ref<Color>>,
        /// Fraction of screen height. Drawn with the left side's width until each side is
        /// drawn on its own.
        #[serde(default)]
        border_width: Sides,
        /// A progress bar: a binding giving 0..1 (`"{game.achievementspercent}"`); `color` fills
        /// that share of the box from the left (nothing when it resolves to nothing), a
        /// gradient as its average colour.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<String>,
        /// With `fill`: the colour of the rest of the bar (default: none).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<Ref<Color>>,
        /// Drawn by a later version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<Box<Shadow>>,
    },
    /// Scrolling strip of items (collections or games). Focusable.
    Carousel {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        orientation: Orientation,
        /// Item box, fraction of screen.
        #[serde(default = "default_item_size")]
        item_size: [f32; 2],
        /// How many items are visible (centre one selected).
        #[serde(default = "default_visible_items")]
        visible_items: f32,
        /// What each item shows: a picture chain (see `Image::path`) with bindings, e.g.
        /// "{art.cover}" for games or "{collection.logo}" for collections. Bindings resolve per
        /// *item*.
        #[serde(default)]
        item_image: Chain,
        /// Text drawn when no item image resolves.
        #[serde(default = "default_item_text")]
        item_text: String,
        #[serde(default)]
        item_text_style: TextStyle,
        #[serde(default = "default_selected_scale")]
        selected_scale: f32,
        #[serde(default = "default_unselected_opacity")]
        unselected_opacity: f32,
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
        /// Item alignment across the strip: 0 = start, 0.5 = centre, 1 = end.
        #[serde(default = "half")]
        item_align: f32,
        /// Where the selected item sits along the strip (0..1). 0.5 = centred.
        #[serde(default = "half")]
        selected_position: f32,
        /// Wheel only: degrees between items.
        #[serde(default = "default_wheel_angle")]
        wheel_angle: f32,
        #[serde(default)]
        selected_border: Option<Ref<Color>>,
        /// Wheels: the point the items turn around, in item coordinates (default
        /// [-3, 0.5]: three item widths to the left).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wheel_origin: Option<[f32; 2]>,
        /// Wheels: where the selection sits across the strip (0 = left / top edge,
        /// 0.5 = centre, 1 = right / bottom edge).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wheel_align: Option<f32>,
        /// Wheels: the selection moved across the strip by this fraction of its size.
        #[serde(default, skip_serializing_if = "is_zero")]
        cross_offset: f32,
        /// Wheels: items drawn before and after the selection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        items_around: Option<[u32; 2]>,
        /// Multiply colour for item pictures.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_tint: Option<Ref<Color>>,
        /// Room before and after the selected item along the strip (instead of the automatic
        /// push away from a scaled-up selection), fractions of the
        /// screen width (horizontal) or height (vertical); negative pulls the neighbour in.
        /// Not for wheels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected_margins: Option<[f32; 2]>,
    },
    /// 2D grid of items. Focusable.
    Grid {
        #[serde(flatten)]
        common: Common,
        /// Columns; rows follow from `item_aspect` and the box height.
        #[serde(default)]
        columns: Columns,
        /// Item height / width.
        #[serde(default = "default_item_aspect")]
        item_aspect: f32,
        /// Gap between items, fraction of screen height.
        #[serde(default = "default_spacing")]
        spacing: Ref<f32>,
        #[serde(default)]
        item_image: Chain,
        #[serde(default = "default_item_text")]
        item_text: String,
        #[serde(default)]
        item_text_style: TextStyle,
        /// Show `item_text` under every item (otherwise only when there is no image).
        #[serde(default)]
        show_labels: bool,
        #[serde(default = "default_grid_selected_scale")]
        selected_scale: f32,
        #[serde(default)]
        selected_border: Option<Ref<Color>>,
        #[serde(default = "default_unselected_opacity")]
        unselected_opacity: f32,
        /// Tiles: backgrounds behind the items, a selector, smaller pictures (see
        /// `GridTiles`). With them, `item_background` is only the card of items without a
        /// picture and `selected_border` is not drawn unless set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tiles: Option<Box<GridTiles>>,
    },
    /// Vertical list of text rows. Focusable.
    TextList {
        #[serde(flatten)]
        common: Common,
        #[serde(default = "default_item_text")]
        item_text: String,
        #[serde(default)]
        style: TextStyle,
        /// Colour of the selected row's text.
        #[serde(default)]
        selected_color: Option<Ref<Color>>,
        /// Selector bar colour (its corners: `corner_radius`).
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        selector_color: Option<Brush>,
        /// Selector image (stretched over the row) instead of / on top of the colour.
        #[serde(default)]
        selector_image: Option<String>,
        /// Row height as a multiple of the font size (about 1.5 reads well).
        #[serde(default = "default_row_height")]
        row_height: f32,
        /// Horizontal room inside rows, fraction of screen width.
        #[serde(default)]
        item_padding: Ref<f32>,
        /// Text colour for favourites; None = style.color.
        #[serde(default)]
        favorite_color: Option<Ref<Color>>,
        /// Selector width, fraction of screen width (None = the whole row). A small value
        /// gives a thin side marker.
        #[serde(default)]
        selector_width: Option<Ref<f32>>,
        /// Selector x offset from the list's left edge, fraction of screen width
        /// (`selectorHorizontalOffset`).
        #[serde(default)]
        selector_offset: Ref<f32>,
        /// A box behind the selected row's text, drawn over the selector bar, with the
        /// selector's `corner_radius`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected_background: Option<Ref<Color>>,
        /// How far that box reaches past the text on the left and right, fractions of the
        /// screen width (None = the whole row).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected_background_margins: Option<[f32; 2]>,
    },
    /// 0..5 stars from a 0..1 binding (default `{game.rating}`).
    Rating {
        #[serde(flatten)]
        common: Common,
        #[serde(default = "default_rating_value")]
        value: String,
        #[serde(default)]
        filled_path: Option<String>,
        #[serde(default)]
        unfilled_path: Option<String>,
        #[serde(default = "default_rating_color")]
        color: Ref<Color>,
    },
    /// Date/time of a binding (`{game.lastplayed}` style raw unix value) or the clock when `clock`.
    DateTime {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        value: String,
        #[serde(default)]
        style: TextStyle,
        #[serde(default)]
        clock: bool,
        /// strftime-like: %Y %m %d %H %M, or "relative" for "3 days ago".
        #[serde(default = "default_date_format")]
        format: String,
        /// Box behind the text, like `Text::background` (uses `padding` / `corner_radius`): a
        /// clock on a pill.
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
    },
    /// Navigation rail (Playnite Fullscreen's side menu): a vertical list of sections with
    /// icons and labels — Home, All games, Platforms, Sources, Collections, Filters. Moving
    /// left off the first column of the focused list (or B on the home page) puts the focus on
    /// it; sections without games are left out by the controller UI.
    Rail {
        #[serde(flatten)]
        common: Common,
        /// Sections in order. Empty = the default set (see `RailEntry::defaults`).
        #[serde(default)]
        entries: Vec<RailEntry>,
        /// Label style (`font_size` also sets the row height and icon size).
        #[serde(default)]
        style: TextStyle,
        /// Row height as a multiple of the font size.
        #[serde(default = "default_rail_row")]
        row_height: f32,
        /// Text / icon colour of the section that is open.
        #[serde(default)]
        current_color: Option<Ref<Color>>,
        /// Selector colour while the rail has the focus.
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        selector_color: Option<Brush>,
        /// Panel colour behind the rail (None = transparent).
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
        /// Show the labels only while the rail has the focus (icons only otherwise; the
        /// panel widens over the page then).
        #[serde(default)]
        compact: bool,
    },
    /// Rows of game covers, one row per collection (Playnite Fullscreen's home page: "Recently
    /// played", "Favourites", a console or two …). Up / Down move between rows, Left / Right
    /// within a row; the focused row scrolls to the top of the box. Focusable.
    Rows {
        #[serde(flatten)]
        common: Common,
        /// Which rows, in order: "recent", "favorites", "installed", "controller", "all",
        /// "platforms" (one row per console, most games first), "sources", "collections" (the
        /// user's own), or one collection by key ("platform:sony_playstation2", "steam",
        /// "tag:RPG" …). Empty rows are skipped, and so are categories the player hid; ones the
        /// player added (Settings → Categories) join the rows of their kind.
        #[serde(default = "default_rows")]
        rows: Vec<String>,
        /// At most this many rows.
        #[serde(default = "default_max_rows")]
        max_rows: u32,
        /// At most this many games per row.
        #[serde(default = "default_row_items")]
        row_items: u32,
        /// Item box [w, h], fractions of the screen.
        #[serde(default = "default_rows_item_size")]
        item_size: [f32; 2],
        /// Gap between items, fraction of screen width.
        #[serde(default = "default_spacing")]
        spacing: Ref<f32>,
        /// Gap between rows (below a row's items), fraction of screen height.
        #[serde(default = "default_spacing")]
        row_spacing: Ref<f32>,
        /// Row heading, e.g. "{collection.name}" ("" = none).
        #[serde(default = "default_row_title")]
        title: String,
        #[serde(default)]
        title_style: TextStyle,
        #[serde(default)]
        item_image: Chain,
        /// Text drawn when no item image resolves.
        #[serde(default = "default_item_text")]
        item_text: String,
        #[serde(default)]
        item_text_style: TextStyle,
        #[serde(default = "default_grid_selected_scale")]
        selected_scale: f32,
        #[serde(default)]
        selected_border: Option<Ref<Color>>,
        /// Opacity of the items of the rows that don't have the focus.
        #[serde(default = "default_unselected_opacity")]
        unselected_opacity: f32,
    },
    /// Small icons for what is true of the shown game: favourite, completed,
    /// controller support … Only the ones that apply are drawn, packed from the start.
    Badges {
        #[serde(flatten)]
        common: Common,
        /// Which badges, in order: "favorite", "completed", "controller"; other names
        /// are kept but never shown (Lodestar has no data for them).
        #[serde(default = "default_badge_slots")]
        slots: Vec<String>,
        /// Fill top to bottom, then the next column (default: left to right, then down).
        #[serde(default)]
        column: bool,
        /// Rows (or columns, with `column`).
        #[serde(default = "default_badge_lines")]
        lines: u32,
        /// Badges per row (or column).
        #[serde(default = "default_badge_per_line")]
        per_line: u32,
        /// Gap between badges [x, y], fractions of the screen.
        #[serde(default)]
        badge_gap: [Ref<f32>; 2],
        /// `Right`: rows start at the right edge.
        #[serde(default)]
        align: Align,
        /// Theme pictures per badge ("favorite" → path); badges without one are drawn.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        icons: BTreeMap<String, String>,
        /// Multiply colour for the pictures.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Ref<Color>>,
    },
    /// A container: its `children` (any elements, also stacks) flow one after the other,
    /// down (`direction = "vertical"`) or across (`"horizontal"`), `gap` apart (fraction of the
    /// screen height). Children that are hidden (`visible`, `visible_if`, `hidden_if`) or empty
    /// (text resolving to "", an image without a picture) take no space. A child's own `pos` /
    /// `origin` are ignored; its `size` is kept where set (0 = from its content: text is
    /// measured with the real font and wraps at the stack's width, images keep their aspect),
    /// `margin` adds room around it. `align` places children across the flow (start / center /
    /// end, or `stretch` = children without a size take the full width / height), `justify`
    /// along it when the stack is bigger than its content. A stack without a size is as big as
    /// its children (`origin` then anchors it: [0, 1] grows upwards from `pos`). It may draw a
    /// `background` (colour or gradient brush) with `corner_radius`, a border, and `padding`
    /// ([x, y], fractions of the screen height).
    Stack {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        direction: Direction,
        #[serde(default)]
        gap: Ref<f32>,
        #[serde(default)]
        align: StackAlign,
        #[serde(default = "stack_start")]
        justify: StackAlign,
        #[serde(default)]
        children: Vec<Element>,
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        border_color: Option<Ref<Color>>,
        /// Fraction of screen height (drawn as a rect's).
        #[serde(default, skip_serializing_if = "Sides::is_zero")]
        border_width: Sides,
        /// A horizontal stack without a width: the most it may take (fraction of the screen
        /// width; 0 = no limit). Wider children have their text drawn smaller until they fit,
        /// so a row of tabs never runs into what sits beside it.
        #[serde(default, skip_serializing_if = "super::is_ref_zero")]
        max_width: Ref<f32>,
        /// Drawn by a later version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<Box<Shadow>>,
    },
    /// Controller button hints for the current screen ("A Launch  B Back  X Favourite …").
    HelpBar {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        style: TextStyle,
        #[serde(default)]
        icon_color: Option<Ref<Color>>,
        /// Box behind the hints (with `corner_radius`, and `padding` around them).
        #[serde(default, deserialize_with = "super::lenient::opt_brush")]
        background: Option<Brush>,
        /// Only the hints of these buttons ("a", "b", "x", "y", "start", "select", "lb",
        /// "rb"), in the screen's order; empty = all. Several bars can share a screen's hints.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        buttons: Vec<String>,
        /// Room between hints and between a button and its label, fractions of the screen
        /// width (None = 1.5 and 0.45 times the font size).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_spacing: Option<Ref<f32>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_spacing: Option<Ref<f32>>,
        /// Button height as a multiple of the font size (None = 1.35).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button_scale: Option<f32>,
        /// Only the glyphs of `buttons`, without labels, shown whatever the screen's hints are:
        /// a theme's own button prompt drawn next to its own text ("Ⓐ Select").
        #[serde(default, skip_serializing_if = "is_false")]
        glyphs: bool,
    },
    /// Lays out its children (boxes.rs). Desktop views only, for now.
    Box {
        // Before `common`, so its keys are taken before Common's catch-all for unknown keys.
        #[serde(flatten)]
        keys: BoxKeys,
        #[serde(flatten)]
        common: Common,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<Element>,
    },
    /// A box whose content scrolls.
    Scroll {
        #[serde(flatten)]
        keys: BoxKeys,
        #[serde(flatten)]
        common: Common,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<Element>,
    },
    /// A place where Lodestar draws one of its own controls (`slot = "play"`, `"search"` …),
    /// in desktop views.
    Slot {
        #[serde(flatten)]
        common: Common,
        #[serde(default)]
        slot: String,
    },
    /// An element this Lodestar can't read: a kind it doesn't know, or none (lenient.rs). It
    /// isn't drawn and is written back from `raw` exactly as it was; `common` holds the keys
    /// every element has, as far as they read, so it keeps its place in the draw order and
    /// its outline in the creator. Never read from a file by this name.
    #[serde(skip)]
    Unknown { common: Common, raw: toml::Table, reason: String },
}

fn stack_start() -> StackAlign {
    StackAlign::Start
}
fn default_badge_slots() -> Vec<String> {
    vec!["favorite".into(), "completed".into(), "controller".into()]
}
fn default_badge_lines() -> u32 {
    1
}
fn default_badge_per_line() -> u32 {
    4
}
fn default_rail_row() -> f32 {
    2.4
}
fn default_rows() -> Vec<String> {
    vec!["recent".into(), "favorites".into(), "platforms".into()]
}
fn default_max_rows() -> u32 {
    6
}
fn default_row_items() -> u32 {
    30
}
fn default_rows_item_size() -> [f32; 2] {
    [0.1, 0.24]
}
fn default_row_title() -> String {
    "{collection.name}".into()
}

/// One section of a `rail`, read key by key (lenient.rs), always with its `key`: an entry
/// without one it can read leaves the rail's `entries` unread as a whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct RailEntry {
    /// What it opens: "home", "all", "platforms", "sources", "collections", "filters",
    /// "search", "menu".
    pub key: String,
    /// Label ("" = the default label for the key).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// A drawn icon ("home", "grid", "console", "monitor", "folder", "filter", "search",
    /// "menu", "star", "clock") or an image path (theme-relative). None = the key's icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(RailEntry, fixed["key"]);

impl RailEntry {
    pub const KEYS: [&'static str; 8] =
        ["home", "all", "platforms", "sources", "collections", "filters", "search", "menu"];

    /// The default rail: every section that browses the library.
    pub fn defaults() -> Vec<RailEntry> {
        Self::KEYS[..6].iter().map(|k| RailEntry { key: (*k).into(), ..RailEntry::default() }).collect()
    }

    pub fn label(&self) -> &str {
        if !self.label.trim().is_empty() {
            return self.label.trim();
        }
        match self.key.as_str() {
            "home" => "Home",
            "all" => "All games",
            "platforms" => "Platforms",
            "sources" => "Sources",
            "collections" => "Collections",
            "filters" => "Filters",
            "search" => "Search",
            "menu" => "Menu",
            other => other,
        }
    }

    pub fn icon(&self) -> &str {
        if let Some(i) = self.icon.as_deref().filter(|i| !i.trim().is_empty()) {
            return i.trim();
        }
        match self.key.as_str() {
            "home" => "home",
            "all" => "grid",
            "platforms" => "console",
            "sources" => "monitor",
            "collections" => "folder",
            "filters" => "filter",
            "search" => "search",
            "menu" => "menu",
            _ => "grid",
        }
    }
}

fn default_rect_color() -> Brush {
    Brush::solid(Color([0, 0, 0, 160]))
}
fn default_item_size() -> [f32; 2] {
    [0.25, 0.15]
}
fn default_visible_items() -> f32 {
    5.0
}
fn default_item_text() -> String {
    "{game.name}".into()
}
fn default_selected_scale() -> f32 {
    1.2
}
fn default_grid_selected_scale() -> f32 {
    1.06
}
fn default_unselected_opacity() -> f32 {
    0.6
}
fn half() -> f32 {
    0.5
}
fn default_wheel_angle() -> f32 {
    12.0
}
/// A grid's columns: a number, or `"fit"`, as many as its items' size leaves room for. That is
/// worked out by a later version; until then `"fit"` lays out the default number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Columns {
    Count(u32),
    Fit,
}

impl Serialize for Columns {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Columns::Count(n) => n.serialize(s),
            Columns::Fit => "fit".serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Columns {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "a number of columns or \"fit\"")]
        enum Form {
            Count(u32),
            Word(String),
        }
        match Form::deserialize(d)? {
            Form::Count(n) => Ok(Columns::Count(n)),
            Form::Word(w) if w == "fit" => Ok(Columns::Fit),
            Form::Word(w) => Err(serde::de::Error::custom(format!("“{w}” isn't a number of columns or \"fit\""))),
        }
    }
}

impl Default for Columns {
    fn default() -> Self {
        Columns::Count(6)
    }
}

impl Columns {
    /// The number laid out.
    pub fn count(self) -> usize {
        match self {
            Columns::Count(n) => n.max(1) as usize,
            Columns::Fit => Columns::default().count(),
        }
    }
}
fn default_item_aspect() -> f32 {
    1.5
}
fn default_spacing() -> Ref<f32> {
    Ref::new(0.02)
}
fn default_row_height() -> f32 {
    1.5
}
fn default_rating_value() -> String {
    "{game.rating}".into()
}
fn default_rating_color() -> Ref<Color> {
    Ref::new(Color::RATING_DEFAULT)
}

impl Color {
    /// `Element::Rating::color` when the theme sets none (vector stars only: image stars are
    /// tinted by `color` only when a theme sets one).
    pub const RATING_DEFAULT: Color = Color([0xff, 0xc8, 0x57, 0xff]);
}

fn default_date_format() -> String {
    "%d %b %Y".into()
}

impl Element {
    pub fn common(&self) -> &Common {
        match self {
            Element::Image { common, .. }
            | Element::Text { common, .. }
            | Element::Rect { common, .. }
            | Element::Carousel { common, .. }
            | Element::Grid { common, .. }
            | Element::TextList { common, .. }
            | Element::Rating { common, .. }
            | Element::DateTime { common, .. }
            | Element::Rail { common, .. }
            | Element::Rows { common, .. }
            | Element::Badges { common, .. }
            | Element::Stack { common, .. }
            | Element::HelpBar { common, .. }
            | Element::Box { common, .. }
            | Element::Scroll { common, .. }
            | Element::Slot { common, .. }
            | Element::Unknown { common, .. } => common,
        }
    }

    pub fn common_mut(&mut self) -> &mut Common {
        match self {
            Element::Image { common, .. }
            | Element::Text { common, .. }
            | Element::Rect { common, .. }
            | Element::Carousel { common, .. }
            | Element::Grid { common, .. }
            | Element::TextList { common, .. }
            | Element::Rating { common, .. }
            | Element::DateTime { common, .. }
            | Element::Rail { common, .. }
            | Element::Rows { common, .. }
            | Element::Badges { common, .. }
            | Element::Stack { common, .. }
            | Element::HelpBar { common, .. }
            | Element::Box { common, .. }
            | Element::Scroll { common, .. }
            | Element::Slot { common, .. }
            | Element::Unknown { common, .. } => common,
        }
    }

    /// The element's kind as the file names it (`type = "…"`).
    pub fn kind(&self) -> &'static str {
        match self {
            Element::Image { .. } => "image",
            Element::Text { .. } => "text",
            Element::Rect { .. } => "rect",
            Element::Carousel { .. } => "carousel",
            Element::Grid { .. } => "grid",
            Element::TextList { .. } => "textlist",
            Element::Rating { .. } => "rating",
            Element::DateTime { .. } => "datetime",
            Element::Rail { .. } => "rail",
            Element::Rows { .. } => "rows",
            Element::Badges { .. } => "badges",
            Element::Stack { .. } => "stack",
            Element::HelpBar { .. } => "helpbar",
            Element::Box { .. } => "box",
            Element::Scroll { .. } => "scroll",
            Element::Slot { .. } => "slot",
            Element::Unknown { .. } => "unknown",
        }
    }

    /// The elements laid out inside this one (a stack's or a box's).
    pub fn children(&self) -> &[Element] {
        match self {
            Element::Stack { children, .. } | Element::Box { children, .. } | Element::Scroll { children, .. } => {
                children
            }
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> &mut [Element] {
        match self {
            Element::Stack { children, .. } | Element::Box { children, .. } | Element::Scroll { children, .. } => {
                children
            }
            _ => &mut [],
        }
    }

    /// A copy without its children: a box's own keys.
    pub fn without_children(&self) -> Element {
        match self {
            Element::Box { keys, common, .. } => {
                Element::Box { keys: keys.clone(), common: common.clone(), children: vec![] }
            }
            Element::Scroll { keys, common, .. } => {
                Element::Scroll { keys: keys.clone(), common: common.clone(), children: vec![] }
            }
            e => e.clone(),
        }
    }

    /// A box or scroll whose children are laid out once per item of a list (`repeat`). Its
    /// children are a scope of their own (ident.rs), like an item template.
    pub fn repeats(&self) -> bool {
        matches!(self, Element::Box { keys, .. } | Element::Scroll { keys, .. } if keys.repeat.is_some())
    }

    /// This element and every element nested in it (children, item templates), depth first.
    pub fn for_each_nested(&self, f: &mut dyn FnMut(&Element)) {
        f(self);
        for c in self.children() {
            c.for_each_nested(f);
        }
        for c in &self.common().item_elements {
            c.for_each_nested(f);
        }
    }

    /// `pred` holds for this element or one nested in it (`for_each_nested`).
    pub fn any_nested(&self, pred: &dyn Fn(&Element) -> bool) -> bool {
        pred(self)
            || self.children().iter().any(|c| c.any_nested(pred))
            || self.common().item_elements.iter().any(|c| c.any_nested(pred))
    }

    /// A list of items (carousel, grid, text list, rows, rail).
    pub fn is_list(&self) -> bool {
        self.is_focusable() || matches!(self, Element::Rail { .. })
    }

    /// Carousel / Grid / TextList / Rows receive navigation. (A `Rail` gets the focus only
    /// when the user moves onto it, so it is not the view's focus element.)
    pub fn is_focusable(&self) -> bool {
        matches!(
            self,
            Element::Carousel { .. } | Element::Grid { .. } | Element::TextList { .. } | Element::Rows { .. }
        )
    }
}

#[cfg(test)]
mod tests;
