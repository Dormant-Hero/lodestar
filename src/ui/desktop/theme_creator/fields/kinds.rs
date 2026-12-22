//! Each element kind's own keys, and which of the keys every element has it uses.

use super::common::{
    ACROSS_DOWN, ALIGN, BOX_KEYS, COMMON, DIRECTION, FIT, GRID_TILES, LENGTH, SHADOW_FORMS, STYLE_FORMS, TILE_FORMS,
    number, span,
};
use super::{Applies, Axis, Ghost, Group, Limit, Row, Test, Unit, Verdict, Widget};
use crate::theme::limits;

/// An element kind as the panel shows it.
pub struct Kind {
    /// The kind as the file names it (`type = "carousel"`).
    pub key: &'static str,
    /// The first group's heading.
    pub label: &'static str,
    pub own: &'static [Row],
    /// The box keys (box and scroll box).
    pub boxed: bool,
    /// The keys every element has that this kind uses; the rest do nothing on it.
    pub shared: &'static [&'static [&'static str]],
    /// The keys shown before "All settings" is opened.
    pub main: Main,
}

/// Which keys a kind shows before "All settings" is opened, besides the ones its element
/// sets: those a third or more of its elements set, in imported themes or in the built-in
/// ones (`id` aside, which is behind "All settings"); for a kind no theme uses yet, every
/// key of its own. When it shows is always there.
pub enum Main {
    Measured(&'static [&'static str]),
    EveryOwnKey,
}

impl Kind {
    /// Its rows in the panel's order: the shared rows of the first group (the name first), its
    /// own rows, the box keys, then the other shared rows.
    pub fn rows(&self) -> Vec<&'static Row> {
        let shared = || COMMON.iter().filter(|r| self.uses(r.path));
        let boxed: &'static [Row] = if self.boxed { BOX_KEYS } else { &[] };
        shared()
            .filter(|r| r.group == Group::Own && matches!(r.applies, Applies::BaseOnly))
            .chain(self.own)
            .chain(boxed)
            .chain(shared().filter(|r| !(r.group == Group::Own && matches!(r.applies, Applies::BaseOnly))))
            .collect()
    }
}

impl Kind {
    pub fn is_main(&self, row: &Row) -> bool {
        row.group == Group::WhenItShows
            || match self.main {
                Main::Measured(keys) => keys.contains(&row.path),
                Main::EveryOwnKey => {
                    self.own.iter().chain(if self.boxed { BOX_KEYS } else { &[] }).any(|r| r.path == row.path)
                }
            }
    }

    /// The row is drawn before "All settings" is opened: the element sets it, or it is one of
    /// the kind's main keys and does something now. An element's id is always behind it.
    pub fn shows_by_default(&self, row: &Row, set: bool, verdict: &Verdict) -> bool {
        row.path != "id"
            && match verdict {
                Verdict::Absent(_) => false,
                Verdict::Greyed(_) => set,
                Verdict::Applies => set || self.is_main(row),
            }
    }

    /// It uses `key`, one of the keys every element has.
    pub fn uses(&self, key: &str) -> bool {
        self.shared.iter().any(|keys| keys.contains(&key))
    }
}

/// The keys every element has that every kind uses: its name and id, its place, when it
/// shows, how it moves, and how a stack, a box or a desktop part uses it.
const ANY: &[&str] = &[
    "name",
    "id",
    "pos",
    "size",
    "origin",
    "z",
    "visible",
    "opacity",
    "rotation",
    "rotation_origin",
    "visible_if",
    "hidden_if",
    "transitions",
    "margin",
    "shrink",
    "action",
    "tooltip",
    "states",
    "active_if",
    "dock",
    "cell",
    "width",
    "height",
    "min",
    "max",
    "halign",
    "valign",
    "inherit_corners",
];

const LIST: &[&str] = &[
    "item_fit",
    "corner_radius",
    "item_background",
    "item_subtext",
    "item_caption",
    "controller_badge",
    "favorite_badge",
    "selected_border_width",
    "selected_radius",
    "selected_glow",
    "uninstalled_scrim",
    "caption_background",
    "item_elements",
    "brightness",
    "saturation",
];

const WHEELS: &[&str] = &["wheel", "vertical_wheel", "horizontal_wheel"];

static ORIENTATION: &[(&str, &str)] = &[
    ("horizontal", "Across"),
    ("vertical", "Down"),
    ("wheel", "On a curve"),
    ("vertical_wheel", "Wheel, down"),
    ("horizontal_wheel", "Wheel, across"),
];
static OVERFLOW: &[(&str, &str)] = &[
    ("ellipsis", "One line"),
    ("wrap", "Wraps"),
    ("scroll", "Scrolls slowly"),
    ("clip", "Cut at the edge"),
    ("ticker", "Runs sideways"),
];
static STACK_ALIGN: &[(&str, &str)] =
    &[("start", "Start"), ("center", "Centre"), ("end", "End"), ("stretch", "Stretch")];
static DATE_FORMAT: &[(&str, &str)] = &[
    ("relative", "3 days ago"),
    ("%d %b %Y", "24 Nov 2026"),
    ("%Y-%m-%d", "2026-11-24"),
    ("%b %Y", "Nov 2026"),
    ("%H:%M", "13:45"),
    ("%I:%M %p", "1:45 PM"),
];
static RAIL_KEY: &[(&str, &str)] = &[
    ("home", "Home"),
    ("all", "All games"),
    ("platforms", "Platforms"),
    ("sources", "Sources"),
    ("collections", "Collections"),
    ("filters", "Filters"),
    ("search", "Search"),
    ("menu", "Menu"),
];
static BUTTON: &[(&str, &str)] = &[
    ("a", "A"),
    ("b", "B"),
    ("x", "X"),
    ("y", "Y"),
    ("start", "Start"),
    ("select", "Select"),
    ("lb", "LB"),
    ("rb", "RB"),
];
static COLUMN_WORD: &[(&str, &str)] = &[("fit", "As many as fit")];

static COLUMNS: Widget = Widget::Shorthand(
    &Widget::Number { range: Limit::Model(limits::COLUMNS), step: 1.0 },
    &Widget::Choice(COLUMN_WORD),
);
static ITEMS_AROUND: Widget = Widget::Number { range: Limit::Model(limits::ITEMS_AROUND), step: 1.0 };
static BUTTON_CHOICE: Widget = Widget::Choice(BUTTON);
static RAIL_ENTRY_TABLE: Widget = Widget::Table(RAIL_ENTRY);

static RAIL_ENTRY: &[Row] = &[
    Row::new("key", "Opens", Group::Own, Widget::Choice(RAIL_KEY), "What the section opens."),
    Row::new("label", "Label", Group::Own, Widget::Text, "Its label; empty for the usual one.")
        .ghost(Ghost::Absent("the usual label")),
    Row::new(
        "icon",
        "Icon",
        Group::Own,
        Widget::Text,
        "A drawn icon (home, grid, console, folder, filter, search, menu, star, clock) or a picture of the theme.",
    )
    .ghost(Ghost::Absent("the section's own")),
];

/// The selection grows by this much (carousel, grid, rows).
const fn selected_scale(help: &'static str) -> Row {
    Row::new("selected_scale", "Selected grows", Group::Own, number(Limit::Model(limits::SELECTED_SCALE), 0.01), help)
        .unit(Unit::Factor)
}

const fn unselected_opacity(label: &'static str, help: &'static str) -> Row {
    Row::new("unselected_opacity", label, Group::Own, number(span(0.0, 1.0), 0.01), help).unit(Unit::Fraction)
}

const fn selected_border() -> Row {
    Row::new("selected_border", "Focus colour", Group::Own, Widget::Color, "The border around the focused item.")
        .reference()
        // Drawn unset in render/items.rs.
        .ghost(Ghost::Drawn { value: "@selection" })
}

const fn item_image() -> Row {
    Row::new(
        "item_image",
        "Item picture",
        Group::Items,
        Widget::Chain,
        "Each item's picture, like {art.cover}; more than one are tried in order.",
    )
}

const fn item_text(label: &'static str) -> Row {
    Row::new(
        "item_text",
        label,
        Group::Items,
        Widget::Binding,
        "Drawn on an item that has no picture, like {game.name}, on this controller screen. The game names under \
         or over the covers in the desktop window's grid are Desktop window ▸ Game names.",
    )
}

const fn item_text_style() -> Row {
    Row::new(
        "item_text_style",
        "Item text style",
        Group::Items,
        STYLE_FORMS,
        "How the items' text looks: the names on covers without a picture, on this controller screen.",
    )
}

const fn item_size(help: &'static str) -> Row {
    Row::new("item_size", "Item size", Group::Own, Widget::Points2, help).unit(ACROSS_DOWN)
}

const fn spacing(label: &'static str, axis: Axis, help: &'static str) -> Row {
    Row::new("spacing", label, Group::Own, number(Limit::None, 0.001), help).unit(Unit::Length(axis)).reference()
}

const fn style(group: Group, help: &'static str) -> Row {
    Row::new("style", "Style", group, STYLE_FORMS, help)
}

const fn background(label: &'static str, help: &'static str) -> Row {
    Row::new("background", label, Group::Look, Widget::Brush, help).ghost(Ghost::Absent("none"))
}

const fn shadow(help: &'static str) -> Row {
    Row::new("shadow", "Shadow", Group::Look, SHADOW_FORMS, help).ghost(Ghost::Absent("none"))
}

const fn border_color(help: &'static str) -> Row {
    Row::new("border_color", "Border", Group::Look, Widget::Color, help).reference().ghost(Ghost::Absent("none"))
}

const fn border_width() -> Row {
    Row::new("border_width", "Border width", Group::Look, Widget::Sides4, "How thick the border is, per side.")
        .unit(LENGTH)
        .reference()
}

const fn children(help: &'static str) -> Row {
    Row::new("children", "Parts", Group::Own, Widget::Children, help)
}

static IMAGE: &[Row] = &[
    Row::new(
        "path",
        "Picture",
        Group::Own,
        Widget::Chain,
        "A theme file or a value like {art.hero}; more than one are tried in order. A first entry \
         \"video:<file>\" plays a video; more \"video:\" entries after it are tried when it's missing.",
    ),
    Row::new("fit", "Fit", Group::Own, Widget::Choice(FIT), "How the picture fills its box."),
    Row::new(
        "tint",
        "Tint",
        Group::Look,
        Widget::Brush,
        "Multiplies the picture: one colour, or two changing across it.",
    )
    .ghost(Ghost::Absent("none"))
    .adds("#ffffff"),
    Row::new("tile", "Repeat", Group::Own, TILE_FORMS, "Repeats the picture to fill its box."),
    Row::new(
        "overlay",
        "Shade over it",
        Group::Look,
        Widget::Brush,
        "Laid over the picture, often to make text readable.",
    )
    .ghost(Ghost::Absent("none"))
    .adds("{ stops = [[\"@background/00\", 0], [\"@background/e6\", 1]] }"),
    Row::new(
        "fallback_text",
        "No-picture text",
        Group::Own,
        Widget::Binding,
        "Drawn in the box when none of its pictures exist, like {collection.name}.",
    )
    .ghost(Ghost::Absent("nothing")),
    Row::new(
        "fallback_style",
        "No-picture style",
        Group::Look,
        STYLE_FORMS,
        "How that text looks; its size fits the box.",
    )
    .applies(Applies::While("fallback_text", Test::Set))
    .ghost(Ghost::Absent("the theme's text")),
    shadow("A shadow under the picture."),
    Row::new(
        "video_delay",
        "Video waits",
        Group::Own,
        number(Limit::Model(limits::VIDEO_DELAY), 0.1),
        "Seconds the picture shows first, each time the game is selected, before its video starts.",
    )
    .applies(Applies::While("path", Test::Video))
    .ghost(Ghost::Absent("starts at once"))
    .adds("1.5"),
    Row::new(
        "video_fade",
        "Video fades in",
        Group::Own,
        number(Limit::Model(limits::VIDEO_FADE), 0.1),
        "Seconds the video takes to fade in over the picture.",
    )
    .applies(Applies::While("path", Test::Video))
    .ghost(Ghost::Absent("at once"))
    .adds("1.0"),
    Row::new(
        "video_plays",
        "Video plays",
        Group::Own,
        number(Limit::Model(limits::VIDEO_PLAYS), 1.0),
        "How many times the video plays before the picture shows again; 0 loops it.",
    )
    .applies(Applies::While("path", Test::Video))
    .ghost(Ghost::Absent("loops"))
    .adds("1"),
];

static TEXT: &[Row] = &[
    Row::new(
        "text",
        "Says",
        Group::Own,
        Widget::Binding,
        "What it says; values like {game.name} are filled in for each game.",
    )
    .fixed_id("ls_creator_text_field"),
    style(Group::Own, "How the text looks: a named style, or its own settings."),
    background("Box behind", "A box behind the text, with its padding and corners.").adds("@surface/c8"),
    Row::new("overflow", "Long text", Group::Own, Widget::Choice(OVERFLOW), "What text too long for its box does."),
    Row::new(
        "max_lines",
        "Lines",
        Group::Own,
        number(Limit::Model(limits::MAX_LINES), 1.0),
        "Wrapped text stops after this many lines.",
    )
    .applies(Applies::While("overflow", Test::OneOf(&["wrap"])))
    .ghost(Ghost::Absent("as many as fit"))
    .adds("2"),
];

static RECT: &[Row] = &[
    Row::new("color", "Colour", Group::Own, Widget::Brush, "Its colour, or a gradient."),
    border_color("A border around it.").adds("@border"),
    border_width(),
    Row::new(
        "fill",
        "Filled by",
        Group::Own,
        Widget::Binding,
        "A progress bar: a value from 0 to 1, like {game.achievementspercent}, fills that share from the left.",
    )
    .ghost(Ghost::Absent("all of it")),
    Row::new("track", "Track", Group::Own, Widget::Color, "A progress bar's colour for the rest of the bar.")
        .reference()
        .applies(Applies::While("fill", Test::Set))
        .ghost(Ghost::Absent("none"))
        .adds("@surface_alt"),
    shadow("A shadow under the shape."),
];

static CAROUSEL: &[Row] = &[
    Row::new("orientation", "Runs", Group::Own, Widget::Choice(ORIENTATION), "Which way the items run."),
    item_size("Each item's width and height."),
    Row::new(
        "visible_items",
        "Items shown",
        Group::Own,
        number(Limit::Model(limits::VISIBLE_ITEMS), 0.05),
        "How many items fit along the strip, the selected one in them.",
    ),
    item_image(),
    item_text("Item text"),
    item_text_style(),
    selected_scale("How much bigger the selected item is drawn."),
    unselected_opacity("Others", "How solid the items that aren't selected are."),
    background("Strip colour", "Drawn behind the whole strip.").adds("@surface"),
    Row::new(
        "item_align",
        "Items line up",
        Group::Own,
        number(span(0.0, 1.0), 0.01),
        "Where items sit across the strip: 0 the start, 0.5 the middle, 1 the end.",
    )
    .unit(Unit::Fraction),
    Row::new(
        "selected_position",
        "Selection at",
        Group::Own,
        number(span(0.0, 1.0), 0.01),
        "Where the selected item sits along the strip: 0.5 is the middle.",
    )
    .unit(Unit::Fraction),
    Row::new(
        "wheel_angle",
        "Wheel angle",
        Group::Own,
        number(span(-180.0, 180.0), 0.2),
        "Degrees from one item to the next on a wheel.",
    )
    .unit(Unit::Degrees)
    .applies(Applies::While("orientation", Test::OneOf(WHEELS))),
    selected_border(),
    Row::new(
        "wheel_origin",
        "Turns around",
        Group::Own,
        Widget::Points2,
        "The point a wheel's items turn around, in item widths and heights.",
    )
    .unit(Unit::Each(&[Unit::Factor, Unit::Factor]))
    .applies(Applies::While("orientation", Test::OneOf(WHEELS)))
    // Drawn unset in model/element.rs Carousel::wheel_origin.
    .ghost(Ghost::Drawn { value: "-3, 0.5" }),
    Row::new(
        "wheel_align",
        "Selection across",
        Group::Own,
        number(span(0.0, 1.0), 0.01),
        "Where a wheel's selection sits across the strip: 0 one edge, 1 the other.",
    )
    .unit(Unit::Fraction)
    .applies(Applies::While("orientation", Test::OneOf(WHEELS)))
    .ghost(Ghost::Absent("automatic")),
    Row::new(
        "cross_offset",
        "Moved across",
        Group::Own,
        number(span(-1.0, 1.0), 0.01),
        "Moves a wheel's selection across the strip by this share of its size.",
    )
    .unit(Unit::Fraction)
    .applies(Applies::While("orientation", Test::OneOf(WHEELS))),
    Row::new(
        "items_around",
        "Either side",
        Group::Own,
        Widget::List(&ITEMS_AROUND),
        "How many items a wheel draws before and after the selection. A straight strip draws as many as Items \
         shown says, the selected one in them.",
    )
    .applies(Applies::While("orientation", Test::OneOf(WHEELS)))
    .ghost(Ghost::Absent("what fits"))
    .adds("[2, 2]"),
    Row::new("item_tint", "Picture tint", Group::Items, Widget::Color, "Multiplies the items' pictures.")
        .reference()
        .ghost(Ghost::Absent("none")),
    Row::new(
        "selected_margins",
        "Room at focus",
        Group::Own,
        Widget::Points2,
        "Room before and after the selected item instead of the automatic push; negative pulls in.",
    )
    .unit(Unit::Each(&[Unit::Length(Axis::Any), Unit::Length(Axis::Any)]))
    .applies(Applies::While("orientation", Test::NoneOf(WHEELS)))
    .ghost(Ghost::Absent("automatic")),
];

static GRID: &[Row] = &[
    Row::new("columns", "Columns", Group::Own, COLUMNS, "How many columns, or as many as fit; rows follow."),
    Row::new(
        "item_aspect",
        "Item shape",
        Group::Own,
        number(span(0.1, 10.0), 0.01),
        "Each item's height divided by its width: 1.5 is a cover, 1 a square.",
    )
    .unit(Unit::Factor),
    spacing("Gap", Axis::Any, "Room between items."),
    item_image(),
    item_text("Item text"),
    item_text_style(),
    Row::new(
        "show_labels",
        "Names",
        Group::Items,
        Widget::Bool,
        "Draws the item text under every item, not only without a picture.",
    ),
    selected_scale("How much bigger the selected item is drawn."),
    selected_border(),
    unselected_opacity("Others", "How solid the items that aren't selected are."),
    Row::new(
        "tiles",
        "Tiles",
        Group::Items,
        Widget::Table(GRID_TILES),
        "A back behind every item, a picture on the focused one, and smaller item pictures.",
    )
    .ghost(Ghost::Absent("none")),
];

static TEXT_LIST: &[Row] = &[
    Row::new("item_text", "Each row says", Group::Own, Widget::Binding, "What each row says, like {game.name}."),
    style(Group::Look, "How the rows' text looks."),
    Row::new("selected_color", "Selected text", Group::Own, Widget::Color, "The selected row's text colour.")
        .reference()
        .ghost(Ghost::Absent("the style's colour"))
        .adds("@accent_text"),
    Row::new("selector_color", "Selection bar", Group::Own, Widget::Brush, "The bar behind the selected row.")
        .ghost(Ghost::Absent("none"))
        .adds("@accent"),
    Row::new(
        "selector_image",
        "Bar picture",
        Group::Own,
        Widget::Picture,
        "A picture stretched over the selected row.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new(
        "row_height",
        "Row height",
        Group::Own,
        number(Limit::Model(limits::ROW_HEIGHT), 0.01),
        "Each row's height, times the text size.",
    )
    .unit(Unit::Factor),
    Row::new(
        "item_padding",
        "Inner margin",
        Group::Own,
        number(Limit::None, 0.001),
        "Room inside each row, left and right.",
    )
    .unit(Unit::Length(Axis::X))
    .reference(),
    Row::new("favorite_color", "Favourites", Group::Own, Widget::Color, "The text colour of favourite games.")
        .reference()
        .ghost(Ghost::Absent("the style's colour"))
        .adds("@favorite"),
    Row::new(
        "selector_width",
        "Bar width",
        Group::Own,
        number(Limit::None, 0.001),
        "The selection bar's width; a small one is a thin marker at the side.",
    )
    .unit(Unit::Length(Axis::X))
    .reference()
    .ghost(Ghost::Absent("the whole row"))
    .adds("0.006"),
    Row::new(
        "selector_offset",
        "Bar offset",
        Group::Own,
        number(Limit::None, 0.001),
        "Moves the bar from the list's left edge.",
    )
    .unit(Unit::Length(Axis::X))
    .reference(),
    Row::new(
        "selected_background",
        "Selected box",
        Group::Own,
        Widget::Color,
        "A box behind the selected row's text, over the bar.",
    )
    .reference()
    .ghost(Ghost::Absent("none")),
    Row::new(
        "selected_background_margins",
        "Box reaches",
        Group::Own,
        Widget::Points2,
        "How far that box reaches past the text, left and right.",
    )
    .unit(Unit::Each(&[Unit::Length(Axis::X), Unit::Length(Axis::X)]))
    .applies(Applies::While("selected_background", Test::Set))
    .ghost(Ghost::Absent("the whole row")),
];

static RATING: &[Row] = &[
    Row::new("value", "Value", Group::Own, Widget::Binding, "A value from 0 to 1, like {game.rating}."),
    Row::new("filled_path", "Filled star", Group::Own, Widget::Picture, "A picture for a filled star.")
        .ghost(Ghost::Absent("a drawn star")),
    Row::new("unfilled_path", "Empty star", Group::Own, Widget::Picture, "A picture for an empty star.")
        .ghost(Ghost::Absent("a drawn star")),
    Row::new("color", "Colour", Group::Own, Widget::Color, "The drawn stars' colour, or a filled picture's tint.")
        .reference(),
];

static DATE_TIME: &[Row] = &[
    Row::new("value", "Date of", Group::Own, Widget::Binding, "A date value, like {game.lastplayed}.")
        .applies(Applies::While("clock", Test::OneOf(&["false"]))),
    style(Group::Look, "How the text looks."),
    Row::new("clock", "Clock", Group::Own, Widget::Bool, "Shows the time now instead of a date."),
    Row::new(
        "format",
        "Format",
        Group::Own,
        Widget::Choice(DATE_FORMAT),
        "How it is written: %Y %m %d %H %M and the like, or \"relative\" for 3 days ago.",
    ),
    background("Box behind", "A box behind the text, with its padding and corners.").adds("@surface"),
];

static RAIL: &[Row] = &[
    Row::new("entries", "Sections", Group::Own, Widget::List(&RAIL_ENTRY_TABLE), "The sections, in order.")
        .ghost(Ghost::Absent("Home to Filters")),
    style(Group::Look, "How the labels look; the text size also sets the rows and icons."),
    Row::new(
        "row_height",
        "Row height",
        Group::Own,
        number(span(0.5, 10.0), 0.01),
        "Each row's height, times the text size.",
    )
    .unit(Unit::Factor),
    Row::new(
        "current_color",
        "Open section",
        Group::Own,
        Widget::Color,
        "The text and icon of the section that is open.",
    )
    .reference()
    .ghost(Ghost::Absent("the style's colour"))
    .adds("@accent"),
    Row::new(
        "selector_color",
        "Selection",
        Group::Own,
        Widget::Brush,
        "The bar behind the selection while the rail has the focus.",
    )
    .ghost(Ghost::Absent("none"))
    .adds("@accent/3c"),
    background("Panel", "The panel behind the rail.").adds("@surface"),
    Row::new("compact", "Labels", Group::Own, Widget::Bool, "Labels show only while the rail has the focus."),
];

static ROWS: &[Row] = &[
    Row::new(
        "rows",
        "Rows",
        Group::Own,
        Widget::List(&Widget::Text),
        "Which rows, in order: recent, favorites, installed, controller, all, platforms, sources, \
         collections, or one collection.",
    ),
    Row::new("max_rows", "At most", Group::Own, number(Limit::Model(limits::MAX_ROWS), 1.0), "The most rows drawn."),
    Row::new(
        "row_items",
        "Games each",
        Group::Own,
        number(Limit::Model(limits::ROW_ITEMS), 1.0),
        "The most games in a row.",
    ),
    item_size("Each cover's width and height."),
    spacing("Gap", Axis::X, "Room between covers."),
    Row::new("row_spacing", "Row gap", Group::Own, number(Limit::None, 0.001), "Room below each row's covers.")
        .unit(Unit::Length(Axis::Y))
        .reference(),
    Row::new("title", "Row title", Group::Own, Widget::Binding, "Each row's heading, like {collection.name}."),
    Row::new("title_style", "Title style", Group::Own, STYLE_FORMS, "How the headings look."),
    item_image(),
    item_text("Item text"),
    item_text_style(),
    selected_scale("How much bigger the selected cover is drawn."),
    selected_border(),
    unselected_opacity("Other rows", "How solid the rows without the focus are."),
];

static BADGES: &[Row] = &[
    Row::new(
        "slots",
        "Badges",
        Group::Own,
        Widget::List(&Widget::Text),
        "Which badges, in order: favorite, completed, controller.",
    ),
    Row::new("column", "Fills down", Group::Own, Widget::Bool, "Fills top to bottom, then the next column."),
    Row::new(
        "lines",
        "Lines",
        Group::Own,
        number(Limit::Model(limits::BADGE_LINES), 1.0),
        "How many rows (or columns).",
    ),
    Row::new(
        "per_line",
        "Per line",
        Group::Own,
        number(Limit::Model(limits::BADGES_PER_LINE), 1.0),
        "Badges in each row (or column).",
    ),
    Row::new("badge_gap", "Gap", Group::Own, Widget::Points2, "Room between badges, across and down.")
        .unit(ACROSS_DOWN)
        .reference(),
    Row::new("align", "Start at", Group::Own, Widget::Choice(ALIGN), "The side rows start from."),
    Row::new(
        "icons",
        "Pictures",
        Group::Own,
        Widget::Map(&Widget::Picture),
        "A picture of the theme's own for a badge; the others are drawn.",
    ),
    Row::new("color", "Tint", Group::Look, Widget::Color, "Multiplies the badges' pictures.")
        .reference()
        .ghost(Ghost::Absent("none"))
        .adds("#ffffff"),
];

static STACK: &[Row] = &[
    Row::new("direction", "Flows", Group::Own, Widget::Choice(DIRECTION), "Which way its parts follow each other."),
    Row::new("gap", "Gap", Group::Own, number(Limit::None, 0.001), "Room between its parts.").unit(LENGTH).reference(),
    Row::new("align", "Parts across", Group::Own, Widget::Choice(STACK_ALIGN), "Where parts sit across the flow."),
    Row::new(
        "justify",
        "Parts along",
        Group::Own,
        Widget::Choice(STACK_ALIGN.split_at(3).0),
        "Where parts sit along the flow when there is room.",
    ),
    children("Its parts, in order; empty ones take no room."),
    background("Background", "Drawn behind its parts, with its padding and corners.").adds("@surface/c8"),
    border_color("A border around it."),
    border_width(),
    Row::new(
        "max_width",
        "Widest",
        Group::Own,
        number(Limit::None, 0.001),
        "Across, with no width: the most it may take; wider text is drawn smaller.",
    )
    .unit(Unit::Length(Axis::X))
    .reference()
    .ghost(Ghost::Absent("no limit"))
    .adds("0.3"),
    shadow("A shadow under its background."),
];

static HELP_BAR: &[Row] = &[
    style(Group::Look, "How the hints' text looks."),
    Row::new("icon_color", "Button colour", Group::Own, Widget::Color, "The buttons' colour.")
        .reference()
        .ghost(Ghost::Absent("the style's colour"))
        .adds("@text"),
    background("Box behind", "A box behind the hints, with its padding and corners.").adds("@surface"),
    Row::new(
        "buttons",
        "Buttons",
        Group::Own,
        Widget::List(&BUTTON_CHOICE),
        "Only the hints of these buttons; none for all.",
    ),
    Row::new("entry_spacing", "Hint gap", Group::Own, number(Limit::None, 0.001), "Room between hints.")
        .unit(Unit::Length(Axis::X))
        .reference()
        .ghost(Ghost::Absent("1.5 text sizes")),
    Row::new(
        "label_spacing",
        "Label gap",
        Group::Own,
        number(Limit::None, 0.001),
        "Room between a button and its label.",
    )
    .unit(Unit::Length(Axis::X))
    .reference()
    .ghost(Ghost::Absent("0.45 text sizes")),
    Row::new(
        "button_scale",
        "Button size",
        Group::Own,
        number(span(0.1, 10.0), 0.01),
        "The buttons' height, times the text size.",
    )
    .unit(Unit::Factor)
    // Drawn unset in model/element.rs HelpBar::button_scale.
    .ghost(Ghost::Drawn { value: "1.35" }),
    Row::new(
        "glyphs",
        "Buttons only",
        Group::Own,
        Widget::Bool,
        "Only the buttons, without labels, whatever the screen's hints.",
    ),
];

static BOX: &[Row] = &[children("What it lays out.")];

static SLOT: &[Row] = &[Row::new(
    "slot",
    "Control",
    Group::Own,
    Widget::Text,
    "Which of Lodestar's own controls is drawn here, like play or search.",
)];

/// Every kind a theme can name, in the order the creator offers them.
pub static KINDS: &[Kind] = &[
    Kind {
        key: "image",
        label: "Picture",
        own: IMAGE,
        boxed: false,
        shared: &[ANY, &["corner_radius", "blur", "brightness", "saturation", "mask", "placeholder", "fade_ms"]],
        main: Main::Measured(&["size", "path", "fit", "name", "z", "fade_ms", "pos", "opacity", "origin", "blur"]),
    },
    Kind {
        key: "text",
        label: "Text",
        own: TEXT,
        boxed: false,
        shared: &[ANY, &["corner_radius", "padding", "chips"]],
        main: Main::Measured(&["text", "style", "name", "pos", "z", "size", "origin", "max_lines"]),
    },
    Kind {
        key: "rect",
        label: "Shape",
        own: RECT,
        boxed: false,
        shared: &[ANY, &["corner_radius"]],
        main: Main::Measured(&["size", "color", "name", "z", "pos"]),
    },
    Kind {
        key: "carousel",
        label: "Carousel",
        own: CAROUSEL,
        boxed: false,
        shared: &[ANY, LIST],
        main: Main::Measured(&[
            "visible_items",
            "item_image",
            "item_size",
            "pos",
            "size",
            "selected_scale",
            "item_text_style",
            "name",
            "z",
            "unselected_opacity",
            "item_fit",
            "selected_border",
            "item_background",
            "corner_radius",
            "selected_position",
            "item_text",
            "item_subtext",
            "orientation",
            "item_align",
            "favorite_badge",
            "controller_badge",
            "item_caption",
        ]),
    },
    Kind {
        key: "grid",
        label: "Grid",
        own: GRID,
        boxed: false,
        shared: &[ANY, LIST],
        main: Main::Measured(&[
            "item_image",
            "pos",
            "size",
            "selected_scale",
            "item_text_style",
            "name",
            "z",
            "unselected_opacity",
            "item_fit",
            "selected_border",
            "item_background",
            "corner_radius",
            "item_text",
            "item_subtext",
            "favorite_badge",
            "controller_badge",
            "item_caption",
            "columns",
            "spacing",
            "item_aspect",
            "selected_glow",
            "selected_border_width",
            "selected_radius",
        ]),
    },
    Kind {
        key: "textlist",
        label: "List",
        own: TEXT_LIST,
        boxed: false,
        shared: &[ANY, &["corner_radius", "controller_badge", "favorite_badge"]],
        main: Main::Measured(&[
            "controller_badge",
            "corner_radius",
            "favorite_badge",
            "favorite_color",
            "item_padding",
            "item_text",
            "name",
            "pos",
            "row_height",
            "selected_color",
            "selector_color",
            "size",
            "style",
            "z",
        ]),
    },
    Kind {
        key: "rating",
        label: "Stars",
        own: RATING,
        boxed: false,
        shared: &[ANY],
        main: Main::Measured(&["color", "name", "pos", "size", "value", "visible_if", "z"]),
    },
    Kind {
        key: "datetime",
        label: "Date",
        own: DATE_TIME,
        boxed: false,
        shared: &[ANY, &["corner_radius", "padding"]],
        main: Main::Measured(&["format", "z", "style", "pos", "clock", "name", "origin"]),
    },
    Kind {
        key: "rail",
        label: "Navigation rail",
        own: RAIL,
        boxed: false,
        shared: &[ANY, &["corner_radius"]],
        main: Main::Measured(&[
            "background",
            "compact",
            "current_color",
            "name",
            "pos",
            "selector_color",
            "size",
            "style",
            "z",
        ]),
    },
    Kind {
        key: "rows",
        label: "Cover rows",
        own: ROWS,
        boxed: false,
        shared: &[ANY, LIST],
        main: Main::Measured(&[
            "controller_badge",
            "corner_radius",
            "favorite_badge",
            "item_background",
            "item_fit",
            "item_image",
            "item_size",
            "item_text",
            "item_text_style",
            "max_rows",
            "name",
            "pos",
            "row_items",
            "row_spacing",
            "rows",
            "selected_border",
            "selected_scale",
            "size",
            "spacing",
            "title",
            "title_style",
            "unselected_opacity",
            "z",
        ]),
    },
    Kind { key: "badges", label: "Badges", own: BADGES, boxed: false, shared: &[ANY], main: Main::EveryOwnKey },
    Kind {
        key: "stack",
        label: "Stack",
        own: STACK,
        boxed: false,
        shared: &[ANY, &["corner_radius", "padding"]],
        main: Main::Measured(&[
            "children",
            "name",
            "align",
            "direction",
            "size",
            "pos",
            "z",
            "gap",
            "origin",
            "visible_if",
            "justify",
            "margin",
        ]),
    },
    Kind {
        key: "helpbar",
        label: "Button hints",
        own: HELP_BAR,
        boxed: false,
        shared: &[ANY, &["corner_radius", "padding"]],
        main: Main::Measured(&["z", "style", "pos", "name", "size", "origin", "icon_color"]),
    },
    Kind {
        key: "box",
        label: "Box",
        own: BOX,
        boxed: true,
        shared: &[ANY, &["corner_radius", "padding"]],
        main: Main::EveryOwnKey,
    },
    Kind {
        key: "scroll",
        label: "Scroll box",
        own: BOX,
        boxed: true,
        shared: &[ANY, &["corner_radius", "padding"]],
        main: Main::EveryOwnKey,
    },
    Kind { key: "slot", label: "Lodestar control", own: SLOT, boxed: false, shared: &[ANY], main: Main::EveryOwnKey },
];

/// The kind the file names `key`.
pub fn kind(key: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.key == key)
}
