//! The rows shared by many kinds: the keys every element has (`COMMON`), a box's keys, a text
//! style, a shadow, a glow, a gradient, a transition and a grid's tiles.

use super::{Applies, Axis, Ghost, Group, Limit, Row, STATES_RELEASE, Test, Unit, Widget};
use crate::theme::limits::{self, Range};

/// A control's own ends, for a number the model doesn't hold to a range.
pub const fn span(min: f32, max: f32) -> Limit {
    Limit::Widget(Range { min, max })
}

pub const fn number(range: Limit, step: f32) -> Widget {
    Widget::Number { range, step }
}

pub const ACROSS_DOWN: Unit = Unit::Each(&[Unit::Length(Axis::X), Unit::Length(Axis::Y)]);
pub const LENGTH: Unit = Unit::Length(Axis::Any);
const SHARES: Unit = Unit::Each(&[Unit::Fraction, Unit::Fraction]);

pub static FIT: &[(&str, &str)] = &[("contain", "Whole picture"), ("cover", "Fill (crop)"), ("stretch", "Stretch")];
pub static ALIGN: &[(&str, &str)] = &[("left", "Left"), ("center", "Centre"), ("right", "Right")];
pub static VALIGN: &[(&str, &str)] = &[("top", "Top"), ("center", "Middle"), ("bottom", "Bottom")];
pub static DIRECTION: &[(&str, &str)] = &[("vertical", "Down"), ("horizontal", "Across")];
static CASE: &[(&str, &str)] = &[
    ("none", "As written"),
    ("upper", "CAPITALS"),
    ("lower", "small letters"),
    ("title", "Each Word Capital"),
    ("small_caps", "Small capitals"),
];
static EASING: &[(&str, &str)] = &[
    ("linear", "Steady"),
    ("quad_in", "Ease in"),
    ("quad_out", "Ease out"),
    ("quad_in_out", "Ease in and out"),
    ("cubic_in", "Ease in, more"),
    ("cubic_out", "Ease out, more"),
    ("cubic_in_out", "Ease in and out, more"),
    ("quart_in", "Ease in, strong"),
    ("quart_out", "Ease out, strong"),
    ("quart_in_out", "Ease in and out, strong"),
    ("quint_in", "Ease in, strongest"),
    ("quint_out", "Ease out, strongest"),
    ("quint_in_out", "Ease in and out, strongest"),
    ("sine_in", "Ease in, gentle"),
    ("sine_out", "Ease out, gentle"),
    ("sine_in_out", "Ease in and out, gentle"),
    ("expo_in", "Ease in, sharp"),
    ("expo_out", "Ease out, sharp"),
    ("expo_in_out", "Ease in and out, sharp"),
    ("circle_in", "Ease in, round"),
    ("circle_out", "Ease out, round"),
    ("circle_in_out", "Ease in and out, round"),
    ("back_in", "Back up, then go"),
    ("back_out", "Overshoot, then settle"),
    ("back_in_out", "Back up and overshoot"),
    ("elastic_in", "Spring in"),
    ("elastic_out", "Spring out"),
    ("elastic_in_out", "Spring in and out"),
    ("bounce_in", "Bounce in"),
    ("bounce_out", "Bounce out"),
    ("bounce_in_out", "Bounce in and out"),
];
static REPLAY: &[(&str, &str)] = &[("never", "Only when it starts showing"), ("select", "Also on each move")];
static BOX_LAYOUT: &[(&str, &str)] = &[
    ("stack", "In a line"),
    ("wrap", "In lines that wrap"),
    ("dock", "Pinned to the edges"),
    ("grid", "Rows and columns"),
    ("canvas", "Free positions"),
    ("overlay", "On top of each other"),
    ("viewbox", "One part, scaled to fit"),
];
static DOCK: &[(&str, &str)] =
    &[("top", "Top"), ("bottom", "Bottom"), ("left", "Left"), ("right", "Right"), ("fill", "The rest")];
static HPLACE: &[(&str, &str)] = &[("left", "Left"), ("center", "Centre"), ("right", "Right"), ("stretch", "Stretch")];
static VPLACE: &[(&str, &str)] = &[("top", "Top"), ("center", "Middle"), ("bottom", "Bottom"), ("stretch", "Stretch")];
static TILE_LAYER: &[(&str, &str)] =
    &[("bottom", "Under the item"), ("middle", "Over its card"), ("top", "Over everything")];

/// A size in a box: a number, or a word (`"auto"`, `"*"`, `"2*"`, `"@gap"`).
static BOX_LENGTH: Widget = Widget::Shorthand(&Widget::Number { range: Limit::None, step: 0.001 }, &Widget::Text);
static TRACK_TABLE: Widget = Widget::Table(LIMITED_TRACK);
static TRACK: Widget = Widget::Shorthand(&BOX_LENGTH, &TRACK_TABLE);
static SHADOW_TABLE: Widget = Widget::Table(SHADOW);
static TEXT_SHADOW_TABLE: Widget = Widget::Table(TEXT_SHADOW);
/// A shadow: a colour, or a table of its colour, blur, offset and spread.
pub static SHADOW_FORMS: Widget = Widget::Shorthand(&Widget::Color, &SHADOW_TABLE);
static TEXT_SHADOW_FORMS: Widget = Widget::Shorthand(&Widget::Color, &TEXT_SHADOW_TABLE);
static TILE_TABLE: Widget = Widget::Table(TILE);
/// `tile`: on or off, or a table.
pub static TILE_FORMS: Widget = Widget::Shorthand(&Widget::Bool, &TILE_TABLE);
static TOOLTIP_TABLE: Widget = Widget::Table(TOOLTIP_VIEW);
static STATE_TABLE: Widget = Widget::Table(STATE);
static NUMBERS: Widget = Widget::Number { range: Limit::None, step: 1.0 };
/// A text style: the name of a style it is based on, or the whole table.
pub static STYLE_FORMS: Widget = Widget::Shorthand(&Widget::Text, &Widget::Table(TEXT_STYLE));

/// The key of a long form's table that takes the value of the short form.
pub static SHORT_FORM_KEYS: &[(&[Row], &str)] =
    &[(TEXT_STYLE, "based_on"), (SHADOW, "color"), (TEXT_SHADOW, "color"), (LIMITED_TRACK, "size")];

/// A gradient: the long form of a colour key that takes one (`Widget::Brush`).
pub static GRADIENT: &[Row] = &[
    Row::new(
        "stops",
        "Colours",
        Group::Look,
        Widget::List(&Widget::Color),
        "Each a colour and where it sits along the gradient (0 to 1).",
    )
    .reference(),
    Row::new(
        "angle",
        "Direction",
        Group::Look,
        number(span(-360.0, 360.0), 1.0),
        "Degrees clockwise from left to right: 90 runs top to bottom.",
    )
    .unit(Unit::Degrees)
    // Drawn unset in model/look.rs Gradient::angle.
    .ghost(Ghost::Drawn { value: "90" }),
    Row::new(
        "radial",
        "Round from",
        Group::Look,
        Widget::List(&Widget::Number { range: Limit::None, step: 0.01 }),
        "A round gradient instead: its centre and its two radii, shares of the box.",
    )
    .unit(Unit::Fraction)
    .ghost(Ghost::Absent("straight"))
    .adds("[0.5, 0.5, 0.5, 0.5]"),
];

/// A shadow's table.
pub static SHADOW: &[Row] = &[
    Row::new("color", "Colour", Group::Look, Widget::Color, "The shadow's colour; its transparency is its strength.")
        .reference()
        .ghost(Ghost::Absent("black, half see-through")),
    Row::new(
        "blur",
        "Softness",
        Group::Look,
        number(Limit::ModelByUnit(limits::SHADOW_BLUR), 0.001),
        "How far the shadow fades out.",
    )
    .unit(LENGTH)
    .reference()
    .ghost(Ghost::Absent("the kind's own")),
    Row::new(
        "offset",
        "Moved by",
        Group::Look,
        Widget::Points2,
        "How far the shadow sits from what casts it, across and down; 0, 0 makes it a glow.",
    )
    .unit(Unit::Each(&[LENGTH, LENGTH]))
    .reference()
    .ghost(Ghost::Absent("the kind's own")),
    Row::new(
        "spread",
        "Spread",
        Group::Look,
        number(Limit::ModelByUnit(limits::SHADOW_SPREAD), 0.001),
        "How much bigger than its box the shadow is before it fades.",
    )
    .unit(LENGTH)
    .reference()
    .ghost(Ghost::Absent("none")),
];

/// A text's shadow: no spread.
static TEXT_SHADOW: &[Row] = SHADOW.split_at(3).0;

/// The glow around a focused item.
pub static GLOW: &[Row] = &[
    Row::new("color", "Colour", Group::Items, Widget::Color, "The glow's colour; its transparency is its strength.")
        .reference(),
    Row::new(
        "blur",
        "Reach",
        Group::Items,
        number(Limit::ModelByUnit(limits::GLOW_BLUR), 0.001),
        "How far the glow reaches past the focus border.",
    )
    .unit(LENGTH)
    .reference(),
];

/// How text looks.
pub static TEXT_STYLE: &[Row] = &[
    Row::new("font", "Font", Group::Look, Widget::Font, "A font from the theme's fonts, or a font file of the theme.")
        // Drawn unset in theme/fonts.rs.
        .ghost(Ghost::Drawn { value: "regular" }),
    Row::new(
        "font_size",
        "Text size",
        Group::Look,
        number(Limit::ModelByUnit(limits::FONT_SIZE), 0.001),
        "How tall the text is.",
    )
    .ghost(Ghost::TextSize)
    .unit(LENGTH)
    .reference(),
    Row::new("color", "Colour", Group::Look, Widget::Color, "The text's colour.").reference(),
    Row::new("align", "Across", Group::Look, Widget::Choice(ALIGN), "Where lines sit across the box."),
    Row::new("valign", "Up and down", Group::Look, Widget::Choice(VALIGN), "Where the text sits in the box's height."),
    Row::new("case", "Letters", Group::Look, Widget::Choice(CASE), "The letter case it is drawn in."),
    Row::new(
        "line_spacing",
        "Line height",
        Group::Look,
        number(Limit::Model(limits::LINE_SPACING), 0.01),
        "Space from one line to the next, times the text size.",
    )
    .unit(Unit::Factor)
    .reference(),
    Row::new(
        "letter_spacing",
        "Letter spacing",
        Group::Look,
        number(Limit::Model(limits::LETTER_SPACING), 0.005),
        "Extra space between letters, in text sizes.",
    )
    .unit(Unit::FontSizes)
    .reference(),
    Row::new("shadow", "Shadow", Group::Look, TEXT_SHADOW_FORMS, "A soft shadow behind the letters.")
        .ghost(Ghost::Absent("none"))
        .adds("#0000008c"),
    Row::new(
        "based_on",
        "Based on",
        Group::Look,
        Widget::Text,
        "A named text style this one takes its settings from; its own settings win.",
    )
    .ghost(Ghost::Absent("none")),
];

/// One animation.
pub static TRANSITION: &[Row] = &[
    Row::new("scale", "Grow to", Group::Motion, number(span(0.0, 8.0), 0.01), "How big it gets, times its size.")
        .unit(Unit::Factor)
        .ghost(Ghost::Absent("unchanged"))
        .adds("1.08"),
    Row::new("opacity", "Fade to", Group::Motion, number(span(0.0, 1.0), 0.01), "How see-through it gets.")
        .unit(Unit::Fraction)
        .ghost(Ghost::Absent("unchanged"))
        .adds("0.0"),
    Row::new("translate", "Slide by", Group::Motion, Widget::Points2, "How far it moves, across and down.")
        .unit(ACROSS_DOWN)
        .ghost(Ghost::Absent("unchanged"))
        .adds("[0, 0.03]"),
    Row::new("duration_ms", "Takes", Group::Motion, number(span(0.0, 60_000.0), 5.0), "How long it lasts.")
        .unit(Unit::Ms),
    Row::new("delay_ms", "Waits", Group::Motion, number(span(0.0, 60_000.0), 5.0), "How long before it starts.")
        .unit(Unit::Ms),
    Row::new("easing", "Pace", Group::Motion, Widget::Choice(EASING), "How it speeds up and slows down."),
    Row::new("replay", "Plays", Group::Motion, Widget::Choice(REPLAY), "When it plays again (for when it appears)."),
];

static TRANSITION_TABLE: Widget = Widget::Table(TRANSITION);

/// The four moments an element can animate at: the Motion group's rows.
pub static TRANSITIONS: &[Row] = &[
    Row::new("appear", "When it appears", Group::Motion, TRANSITION_TABLE, "Plays when it starts being drawn.")
        .ghost(Ghost::Absent("none"))
        .adds("{ opacity = 0, duration_ms = 220, easing = \"cubic_out\" }"),
    Row::new("disappear", "When it leaves", Group::Motion, TRANSITION_TABLE, "Plays when it stops being drawn.")
        .ghost(Ghost::Absent("none"))
        .adds("{ opacity = 0, duration_ms = 220, easing = \"cubic_out\" }"),
    Row::new("focus", "When focused", Group::Motion, TRANSITION_TABLE, "Lists: plays on an item as it gets the focus.")
        .ghost(Ghost::Absent("none"))
        .adds("{ scale = 1.08, duration_ms = 220, easing = \"cubic_out\" }"),
    Row::new(
        "unfocus",
        "When unfocused",
        Group::Motion,
        TRANSITION_TABLE,
        "Lists: plays on an item as it loses the focus.",
    )
    .ghost(Ghost::Absent("none"))
    .adds("{ scale = 1.08, duration_ms = 220, easing = \"cubic_out\" }"),
];

/// A track of a grid box with limits.
pub static LIMITED_TRACK: &[Row] = &[
    Row::new("size", "Size", Group::Own, BOX_LENGTH, "A length, \"auto\" or a share of the rest (\"*\", \"2*\")."),
    Row::new("min", "At least", Group::Own, number(Limit::None, 0.001), "The smallest it gets.")
        .unit(LENGTH)
        .ghost(Ghost::Absent("no limit")),
    Row::new("max", "At most", Group::Own, number(Limit::None, 0.001), "The largest it gets.")
        .unit(LENGTH)
        .ghost(Ghost::Absent("no limit")),
    Row::new(
        "share",
        "Lines up as",
        Group::Own,
        Widget::Text,
        "Grids with the same name here line this track up; the widest wins.",
    )
    .ghost(Ghost::Absent("on its own")),
];

/// The keys of a box and a scroll box.
pub static BOX_KEYS: &[Row] = &[
    Row::new("layout", "Lays out", Group::Own, Widget::Choice(BOX_LAYOUT), "How it arranges what is inside it."),
    Row::new("row_sizes", "Rows", Group::Own, Widget::List(&TRACK), "Rows and columns: the height of each row.")
        .unit(Unit::Length(Axis::Y))
        .applies(Applies::While("layout", Test::OneOf(&["grid"])))
        .ghost(Ghost::Absent("one row")),
    Row::new(
        "column_sizes",
        "Columns",
        Group::Own,
        Widget::List(&TRACK),
        "Rows and columns: the width of each column.",
    )
    .unit(Unit::Length(Axis::X))
    .applies(Applies::While("layout", Test::OneOf(&["grid"])))
    .ghost(Ghost::Absent("one column")),
    Row::new("direction", "Runs", Group::Own, Widget::Choice(DIRECTION), "Which way a line runs.")
        .applies(Applies::While("layout", Test::OneOf(&["stack", "wrap"])))
        // Drawn unset in render/boxes.rs.
        .ghost(Ghost::Drawn { value: "vertical" }),
    Row::new("gap", "Gap", Group::Own, number(Limit::None, 0.001), "Room between the parts.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("none")),
    Row::new("background", "Background", Group::Look, Widget::Brush, "Drawn behind the parts.")
        .ghost(Ghost::Absent("none")),
    Row::new("border_color", "Border", Group::Look, Widget::Color, "The border's colour.")
        .reference()
        .ghost(Ghost::Absent("none")),
    Row::new("border_width", "Border width", Group::Look, Widget::Sides4, "How thick the border is, per side.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("none")),
    Row::new("shadow", "Shadow", Group::Look, SHADOW_FORMS, "A shadow under the box.").ghost(Ghost::Absent("none")),
    Row::new("clip", "Cuts off", Group::Own, Widget::Bool, "Parts are cut at the box's edge."),
    Row::new(
        "repeat",
        "Repeat for",
        Group::Own,
        Widget::Binding,
        "Lays its parts out once for each item of a list such as {game.genres}, at most 500 times; {each} \
         inside is the item and {each.index} its place from 0. A text with something in it is one item.",
    )
    .ghost(Ghost::Absent("once")),
    Row::new("order", "Order", Group::Own, Widget::Text, "The id of the part to lay out first; the rest follow.")
        .ghost(Ghost::Absent("as the file has them")),
    Row::new("modal", "Holds focus", Group::Own, Widget::Bool, "While it shows, nothing behind it can be used."),
];

/// One of an element's states.
static STATE: &[Row] = &[
    Row::new("when", "When", Group::Own, Widget::Condition, "The condition, such as {self.hovered}.")
        .since(STATES_RELEASE),
    Row::new(
        "set",
        "Changes",
        Group::Own,
        Widget::Map(&Widget::Text),
        "The element's own keys with the values they take: how it looks and where it is.",
    )
    .since(STATES_RELEASE),
];

/// A grid's tiles.
pub static GRID_TILES: &[Row] = &[
    Row::new(
        "background_image",
        "Back picture",
        Group::Items,
        Widget::Picture,
        "A picture behind every item, stretched over its box.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new(
        "background_color",
        "Back colour",
        Group::Items,
        Widget::Color,
        "A box behind every item; with a back picture, its tint.",
    )
    .reference()
    .ghost(Ghost::Absent("none")),
    Row::new(
        "background_scale",
        "Back size",
        Group::Items,
        number(span(0.0, 4.0), 0.01),
        "The back's size, times the item box.",
    )
    .unit(Unit::Factor),
    Row::new(
        "selector_image",
        "Focus picture",
        Group::Items,
        Widget::Picture,
        "A picture on the focused item; without one, a box in the focus colour.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new("selector_color", "Focus colour", Group::Items, Widget::Brush, "The box on the focused item.")
        .ghost(Ghost::Absent("none")),
    Row::new(
        "selector_scale",
        "Focus size",
        Group::Items,
        number(span(0.0, 4.0), 0.01),
        "The focus box's size, times the item box.",
    )
    .unit(Unit::Factor),
    Row::new(
        "selector_layer",
        "Focus drawn",
        Group::Items,
        Widget::Choice(TILE_LAYER),
        "Where the focus box is drawn.",
    ),
    Row::new("corner_radius", "Corners", Group::Items, Widget::Corners4, "Corners of the back and focus boxes.")
        .unit(LENGTH)
        .reference(),
    Row::new(
        "image_scale",
        "Picture size",
        Group::Items,
        number(span(0.0, 4.0), 0.01),
        "The item's picture size, times the item box.",
    )
    .unit(Unit::Factor),
    Row::new("image_color", "Picture tint", Group::Items, Widget::Color, "Multiplies the items' pictures.")
        .reference()
        .ghost(Ghost::Absent("none")),
    Row::new(
        "selected_image_color",
        "Focused tint",
        Group::Items,
        Widget::Color,
        "Multiplies the focused item's picture.",
    )
    .reference()
    .ghost(Ghost::Absent("none")),
    Row::new(
        "selected_text_color",
        "Focused name",
        Group::Items,
        Widget::Color,
        "The focused item's name; the others use the item text style.",
    )
    .reference()
    .ghost(Ghost::Absent("the item text style's")),
    Row::new(
        "selected_text_background",
        "Focused card",
        Group::Items,
        Widget::Color,
        "Behind the focused item's name when it has no picture.",
    )
    .reference()
    .ghost(Ghost::Absent("the card colour")),
];

/// A tiled picture's table.
pub static TILE: &[Row] = &[
    Row::new("size", "Tile size", Group::Look, Widget::Points2, "Each tile's width and height.")
        .unit(ACROSS_DOWN)
        .ghost(Ghost::Absent("the picture's own")),
    Row::new("anchor", "Starts at", Group::Look, Widget::Points2, "Where the first tile sits, shares of the box.")
        .unit(SHARES)
        .ghost(Ghost::Absent("top left")),
];

/// A tooltip that shows a view of the theme's own.
pub static TOOLTIP_VIEW: &[Row] =
    &[Row::new("view", "View", Group::DoesSomething, Widget::Text, "The name of the view shown as the tooltip.")];

/// The keys every element has. A kind lists the ones it uses (`kinds`).
pub static COMMON: &[Row] = &[
    Row::new(
        "name",
        "Name",
        Group::Own,
        Widget::Text,
        "Shown in the element list and on the Check page. Variants, screen shapes and console looks \
         find the element by its id, so renaming it keeps their changes.",
    )
    .applies(Applies::BaseOnly),
    Row::new(
        "id",
        "Id",
        Group::Own,
        Widget::Text,
        "How variants, screen shapes and console looks find this element: letters, digits, _ and -.",
    )
    .applies(Applies::BaseOnly)
    .ghost(Ghost::Absent("none")),
    Row::new("pos", "Position", Group::Place, Widget::Points2, "Where it sits: from the left, from the top.")
        .unit(ACROSS_DOWN)
        .applies(Applies::Placed),
    Row::new("size", "Size", Group::Place, Widget::Points2, "Its width and height (0 = from what it holds).")
        .unit(ACROSS_DOWN),
    Row::new(
        "origin",
        "Anchor",
        Group::Place,
        Widget::Points2,
        "The point of the element that sits at its position, shares of its box.",
    )
    .unit(SHARES)
    .applies(Applies::Placed),
    Row::new("z", "Layer (z)", Group::Place, number(Limit::None, 0.1), "Higher is drawn in front.")
        .applies(Applies::Placed),
    Row::new("visible", "Shown", Group::WhenItShows, Widget::Bool, "Unticked, it is never drawn."),
    Row::new("opacity", "Opacity", Group::Place, number(span(0.0, 1.0), 0.01), "0 is invisible, 1 solid.")
        .unit(Unit::Fraction)
        .reference(),
    Row::new("rotation", "Turn", Group::Place, number(span(-360.0, 360.0), 0.5), "Degrees, clockwise.")
        .unit(Unit::Degrees),
    Row::new(
        "rotation_origin",
        "Turns around",
        Group::Place,
        Widget::Points2,
        "The point it turns around, shares of its box.",
    )
    .unit(SHARES),
    Row::new(
        "visible_if",
        "Shows when",
        Group::WhenItShows,
        Widget::Condition,
        "Drawn only when this gives something, like {art.logo} or {game.year} > 2010.",
    )
    .ghost(Ghost::Absent("always"))
    .adds("{art.logo}"),
    Row::new("hidden_if", "Hidden when", Group::WhenItShows, Widget::Condition, "Not drawn when this gives something.")
        .ghost(Ghost::Absent("never"))
        .adds("{art.logo}"),
    Row::new("item_fit", "Pictures", Group::Items, Widget::Choice(FIT), "How each item's picture fills its box.")
        // Drawn unset in render/lists.rs (cover in rows, render/rows.rs).
        .ghost(Ghost::Drawn { value: "contain" }),
    Row::new(
        "corner_radius",
        "Corners",
        Group::Look,
        Widget::Corners4,
        "Rounds its corners; on a list, each item's card and picture. Saved as one number when all four \
         are the same.",
    )
    .unit(LENGTH)
    .reference()
    .ghost(Ghost::Absent("square"))
    .adds("0.01"),
    Row::new(
        "item_background",
        "Card colour",
        Group::Items,
        Widget::Brush,
        "The card behind each item, seen where it has no picture.",
    )
    .ghost(Ghost::Absent("none"))
    .adds("@surface_alt"),
    Row::new(
        "item_subtext",
        "Second line",
        Group::Items,
        Widget::Binding,
        "A second line on items drawn as text, like {collection.count} games.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new(
        "blur",
        "Blur",
        Group::Look,
        number(Limit::ModelByUnit(limits::BLUR), 0.001),
        "Blurs the picture; a blurred picture loads small.",
    )
    .unit(LENGTH)
    .reference(),
    Row::new(
        "padding",
        "Padding",
        Group::Look,
        Widget::Sides4,
        "Room inside its background, per side. Saved as one number when all four are the same.",
    )
    .unit(LENGTH)
    .reference()
    .ghost(Ghost::Absent("none")),
    Row::new(
        "fade_ms",
        "Cross-fade",
        Group::Own,
        number(span(0.0, 10_000.0), 10.0),
        "How long a new picture takes to fade in.",
    )
    .unit(Unit::Ms)
    // Drawn unset in render/elements.rs.
    .ghost(Ghost::Drawn { value: "250 with values, 0 for a file" })
    .adds("300"),
    Row::new(
        "item_caption",
        "Caption",
        Group::Items,
        Widget::Binding,
        "Drawn over the bottom of items that have a picture, like {collection.name}, on this controller screen. \
         The game names under or over the covers in the desktop window's grid are Desktop window ▸ Game names.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new("chips", "As pills", Group::Own, Widget::Bool, "Each part of the text between | is drawn as a pill."),
    Row::new(
        "mask",
        "Fade edges",
        Group::Look,
        Widget::Sides4,
        "Fades the picture out towards its edges: left, top, right, bottom, shares of its box.",
    )
    .unit(Unit::Fraction)
    .ghost(Ghost::Absent("none"))
    .adds("[0, 0, 0, 0]"),
    Row::new("controller_badge", "Pad badge", Group::Items, Widget::Bool, "Marks games with full controller support."),
    Row::new("favorite_badge", "Favourite badge", Group::Items, Widget::Bool, "Marks favourite games with a star."),
    Row::new(
        "placeholder",
        "Stand-in",
        Group::Own,
        Widget::Bool,
        "When the game has none of the pictures asked for, draws a soft stand-in.",
    ),
    Row::new(
        "selected_border_width",
        "Focus border",
        Group::Items,
        number(span(0.0, 0.05), 0.001),
        "How thick the focused item's border is.",
    )
    .unit(LENGTH)
    .reference()
    // Drawn unset in render/items.rs.
    .ghost(Ghost::Drawn { value: "0.004" }),
    Row::new(
        "selected_radius",
        "Focus corners",
        Group::Items,
        number(span(0.0, 0.2), 0.001),
        "Corners of the focused item's border and glow.",
    )
    .unit(LENGTH)
    .reference()
    .ghost(Ghost::Absent("the item's corners")),
    Row::new(
        "selected_glow",
        "Focus glow",
        Group::Items,
        Widget::Table(GLOW),
        "A glow around the focused item; a see-through colour turns it off.",
    )
    .ghost(Ghost::Absent("a soft glow in the focus colour"))
    .adds("{ color = \"@selection/80\" }"),
    Row::new(
        "uninstalled_scrim",
        "Not installed",
        Group::Items,
        Widget::Color,
        "Laid over games that aren't installed, when the player asks for it.",
    )
    .reference()
    .ghost(Ghost::Absent("grey dimming")),
    Row::new("caption_background", "Caption strip", Group::Items, Widget::Brush, "Behind the caption.")
        .ghost(Ghost::Absent("a dark fade")),
    Row::new(
        "transitions",
        "Motion",
        Group::Motion,
        Widget::Table(TRANSITIONS),
        "Animations when it appears and leaves, and on list items as they get and lose the focus.",
    )
    .ghost(Ghost::Absent("none")),
    Row::new("margin", "Room around", Group::Place, Widget::Sides4, "Room kept around it in its stack, per side.")
        .unit(LENGTH)
        .reference()
        .applies(Applies::InStack)
        .ghost(Ghost::Absent("none")),
    Row::new(
        "item_elements",
        "Item parts",
        Group::Items,
        Widget::Children,
        "Elements drawn over each item; their places and sizes are shares of the item.",
    ),
    Row::new(
        "brightness",
        "Brightness",
        Group::Look,
        number(span(-2.0, 2.0), 0.01),
        "Lighter or darker pictures: 0 leaves them as they are.",
    ),
    Row::new(
        "saturation",
        "Colourfulness",
        Group::Look,
        number(span(0.0, 4.0), 0.01),
        "0 is grey, 1 leaves pictures as they are.",
    )
    .unit(Unit::Factor),
    Row::new(
        "action",
        "Click does",
        Group::DoesSomething,
        Widget::Shorthand(&Widget::Text, &Widget::List(&Widget::Text)),
        "What clicking it does, or several things in order.",
    )
    .applies(Applies::DesktopView)
    .ghost(Ghost::Absent("nothing")),
    Row::new(
        "tooltip",
        "Tooltip",
        Group::DoesSomething,
        Widget::Shorthand(&Widget::Binding, &TOOLTIP_TABLE),
        "Shown when the pointer rests on it.",
    )
    .applies(Applies::DesktopView)
    .ghost(Ghost::Absent("none")),
    Row::new(
        "states",
        "Looks when",
        Group::DoesSomething,
        Widget::List(&STATE_TABLE),
        "Other looks it takes while a condition holds, such as under the pointer; later ones win.",
    )
    .applies(Applies::DesktopView)
    .since(STATES_RELEASE)
    .ghost(Ghost::Absent("none")),
    Row::new(
        "active_if",
        "Active when",
        Group::DoesSomething,
        Widget::Condition,
        "When it counts as active, such as a tab whose page shows: {self.active} reads it.",
    )
    .applies(Applies::DesktopView)
    .since(STATES_RELEASE)
    .ghost(Ghost::Absent("never")),
    Row::new("dock", "Pinned to", Group::Place, Widget::Choice(DOCK), "The box edge it is pinned to.")
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("left; the last part takes the rest")),
    Row::new(
        "cell",
        "Cell",
        Group::Place,
        Widget::List(&NUMBERS),
        "Row and column, and how many rows and columns it spans.",
    )
    .applies(Applies::InBox)
    .ghost(Ghost::Absent("the first cell")),
    Row::new("width", "Width", Group::Place, BOX_LENGTH, "Its width in the box: a length, \"auto\" or a share.")
        .unit(Unit::Length(Axis::X))
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("automatic")),
    Row::new("height", "Height", Group::Place, BOX_LENGTH, "Its height in the box: a length, \"auto\" or a share.")
        .unit(Unit::Length(Axis::Y))
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("automatic")),
    Row::new("min", "At least", Group::Place, Widget::Points2, "The smallest width and height it takes.")
        .unit(ACROSS_DOWN)
        .reference()
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("no limit")),
    Row::new("max", "At most", Group::Place, Widget::Points2, "The largest width and height it takes.")
        .unit(ACROSS_DOWN)
        .reference()
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("no limit")),
    Row::new("halign", "Across", Group::Place, Widget::Choice(HPLACE), "Where it sits across its cell.")
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("stretch")),
    Row::new("valign", "Up and down", Group::Place, Widget::Choice(VPLACE), "Where it sits in its cell's height.")
        .applies(Applies::InBox)
        .ghost(Ghost::Absent("stretch")),
    Row::new(
        "inherit_corners",
        "Box corners",
        Group::Place,
        Widget::Bool,
        "Takes the round corners of its box where it touches them.",
    )
    .applies(Applies::InBox)
    // Drawn unset in model.rs Common::inherit_corners.
    .ghost(Ghost::Drawn { value: "true" }),
    Row::new(
        "shrink",
        "Gives way",
        Group::Place,
        Widget::Bool,
        "Gets only the room the parts after it leave, so a long title gives way to a badge.",
    )
    .applies(Applies::InStack),
];
