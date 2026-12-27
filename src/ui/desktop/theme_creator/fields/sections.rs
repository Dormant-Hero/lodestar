//! The theme's own sections: `[theme]`, `[palette]`, `[fonts]`, a view's own keys, the desktop
//! window (`[desktop]`), sounds and music, colour schemes, console pictures and the variants,
//! screen shapes and console looks.

use super::common::{FIT, GRADIENT, LENGTH, number, span};
use super::{Applies, Ghost, Group, Limit, Row, STATES_RELEASE, Unit, Widget};

/// A section row: states are per element, so none of these changes in one.
const fn row(path: &'static str, label: &'static str, group: Group, widget: Widget, help: &'static str) -> Row {
    Row::new(path, label, group, widget, help).section()
}

const fn written_by_lodestar(row: Row, reason: &'static str) -> Row {
    row.applies(Applies::ReadOnly(reason))
}

/// What the rows of the desktop window's frame say under them.
const FRAME_NOT_DRAWN: &str =
    "Lodestar doesn't draw the window's frame yet: what is set here is kept in the theme and shows nowhere for now.";

/// The first release that reads whether a region of the frame starts closed (`open`).
const OPEN_RELEASE: &str = "0.19.0";

/// Points, in the desktop window.
const fn points(path: &'static str, label: &'static str, help: &'static str, ghost: &'static str) -> Row {
    row(path, label, Group::Own, number(span(0.0, 400.0), 0.5), help).unit(LENGTH).ghost(Ghost::Absent(ghost))
}

const fn share(path: &'static str, label: &'static str, help: &'static str) -> Row {
    row(path, label, Group::Look, number(span(0.0, 1.0), 0.01), help).unit(Unit::Fraction)
}

const fn fill(path: &'static str, label: &'static str, help: &'static str, ghost: &'static str) -> Row {
    row(path, label, Group::Look, Widget::Brush, help).reference().ghost(Ghost::Absent(ghost))
}

const fn colour(path: &'static str, label: &'static str, help: &'static str, ghost: &'static str) -> Row {
    row(path, label, Group::Look, Widget::Color, help).reference().ghost(Ghost::Absent(ghost))
}

static SIDE: &[(&str, &str)] = &[("left", "Left"), ("right", "Right"), ("top", "Top"), ("bottom", "Bottom")];
static COVER_TITLE: &[(&str, &str)] =
    &[("none", "None"), ("under", "Under the cover"), ("overlay", "Over the cover"), ("hover", "Over it on hover")];

static GRADIENT_TABLE: Widget = Widget::Table(GRADIENT);
static PALETTE_VALUE: Widget = Widget::Shorthand(&Widget::Color, &Widget::Number { range: Limit::None, step: 0.001 });
static SELECTION_BORDER_TABLE: Widget = Widget::Table(SELECTION_BORDER);
static STATE_LOOK_TABLE: Widget = Widget::Table(STATE_LOOK);
static REGION_TABLE: Widget = Widget::Table(&REGION);
static CLOSABLE_REGION_TABLE: Widget = Widget::Table(CLOSABLE_REGION);
static CONTROL_LOOK_TABLE: Widget = Widget::Table(CONTROL_LOOK);
static VIEW_TABLE: Widget = Widget::Table(VIEW);
static SCHEME_TABLE: Widget = Widget::Table(COLOR_SCHEME);
static ART_TABLE: Widget = Widget::Table(COLLECTION_ART);
static BACKDROP_ORDER: Widget = Widget::List(&Widget::Choice(BACKDROP_PICKS));
static PATCH_SET_TABLE: Widget = Widget::Table(PATCH_SET);
static PATCHES: Widget = Widget::Map(&Widget::Children);

/// `[theme]`: what the theme is and who made it.
pub static THEME: &[Row] = &[
    written_by_lodestar(
        row("format", "Format", Group::Own, Widget::Text, "The format the file is written in."),
        "Lodestar writes this when it saves.",
    ),
    row("name", "Name", Group::Own, Widget::Text, "The theme's name in lists."),
    row("author", "Author", Group::Own, Widget::Text, "Who made it."),
    row("version", "Version", Group::Own, Widget::Text, "The theme's own version, like 1.2.0."),
    row("description", "Description", Group::Own, Widget::Text, "What it looks like, in a few sentences."),
    row(
        "origin",
        "Comes from",
        Group::Own,
        Widget::Text,
        "lodestar for a theme made here, playnite for an imported one.",
    ),
    row(
        "aspect",
        "Made for",
        Group::Own,
        number(span(0.1, 10.0), 0.01),
        "The screen shape it was laid out on, width ÷ height.",
    )
    .unit(Unit::Factor),
    row(
        "controller_mode",
        "For controllers",
        Group::Own,
        Widget::Bool,
        "Offered as a controller theme, not only a desktop one.",
    ),
    row(
        "start",
        "Opens on",
        Group::Own,
        Widget::Text,
        "Without a start page: empty for the consoles, games for the game list.",
    )
    .ghost(Ghost::Absent("the consoles")),
    written_by_lodestar(
        row("id", "Id", Group::Own, Widget::Text, "The identity the theme claims."),
        "Written once, so choices stored for this theme survive renames and sharing.",
    ),
    row("summary", "Summary", Group::Own, Widget::Text, "One line for lists.").ghost(Ghost::Absent("none")),
    row("license", "Licence", Group::Own, Widget::Text, "Like CC-BY-4.0 or All rights reserved.")
        .ghost(Ghost::Absent("none")),
    row("tags", "Tags", Group::Own, Widget::List(&Widget::Text), "Words for finding it: dark, grid, wheel …"),
    row("previews", "Previews", Group::Own, Widget::List(&Widget::Picture), "Up to four pictures of the theme."),
    written_by_lodestar(
        row("made_with", "Made with", Group::Own, Widget::Text, "The Lodestar it was last saved with."),
        "Lodestar writes this when it saves.",
    ),
    row("needs", "Needs", Group::Own, Widget::Text, "The oldest Lodestar it works with.").ghost(Ghost::Absent("any")),
    row("homepage", "Homepage", Group::Own, Widget::Text, "A page about the theme, https://…")
        .ghost(Ghost::Absent("none")),
    row("repository", "Repository", Group::Own, Widget::Text, "Where the theme is published, https://…")
        .ghost(Ghost::Absent("none")),
    row("port_of", "Port of", Group::Own, Widget::Text, "For a port of someone else's design: its name and author.")
        .ghost(Ghost::Absent("none")),
    row("permission", "Permission", Group::Own, Widget::Text, "With a port: where its author allowed it.")
        .ghost(Ghost::Absent("none")),
];

/// `[palette]`: the theme's colours, and names of its own.
pub static PALETTE: &[Row] = &[
    row("dark", "Dark", Group::Own, Widget::Bool, "The theme is dark: Lodestar's own controls follow."),
    row("background", "Background", Group::Look, Widget::Color, "The window's background."),
    row("surface", "Surface", Group::Look, Widget::Color, "Panels and the side bar."),
    row("surface_alt", "Raised surface", Group::Look, Widget::Color, "Cards, fields and hovered rows."),
    row("text", "Text", Group::Look, Widget::Color, "Text."),
    row("text_dim", "Dim text", Group::Look, Widget::Color, "Text that matters less."),
    row("accent", "Accent", Group::Look, Widget::Color, "The theme's main colour."),
    row("accent_text", "On accent", Group::Look, Widget::Color, "Text drawn on the accent colour."),
    row(
        "selection",
        "Selection",
        Group::Look,
        Widget::Color,
        "What is selected: a focused cover's border, a selected row.",
    ),
    row("border", "Border", Group::Look, Widget::Color, "Borders and lines."),
    row("favorite", "Favourite", Group::Look, Widget::Color, "Favourite marks."),
    row("danger", "Danger", Group::Look, Widget::Color, "Warnings and things that can't be undone."),
    row(
        "*",
        "Own names",
        Group::Look,
        PALETTE_VALUE,
        "Names of the theme's own holding a colour or a number, which keys can name like @glass.",
    ),
];

/// `[fonts]`: font files under names the theme's text styles use.
pub static FONTS: &[Row] = &[
    row("regular", "Regular", Group::Own, Widget::Text, "The font most text is drawn in, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("bold", "Bold", Group::Own, Widget::Text, "The bold font, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("title", "Title", Group::Own, Widget::Text, "The font for titles, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("*", "Own names", Group::Own, Widget::Text, "More fonts under names of the theme's own."),
];

/// A view's own keys.
pub static VIEW: &[Row] = &[
    fill("background", "Background", "Drawn before any element.", "the palette's background"),
    row("elements", "Elements", Group::Own, Widget::Children, "What the view draws, in order."),
    row(
        "viewbox",
        "Scaled as one",
        Group::Place,
        Widget::Points2,
        "The screen size it was laid out on, to scale it as one piece on any screen shape.",
    )
    .ghost(Ghost::Absent("stretches with the screen")),
    row(
        "vars",
        "Variables",
        Group::DoesSomething,
        Widget::Map(&Widget::Text),
        "Names the parts' actions set, with their values as the part opens: true or false, a number or a text.",
    )
    .applies(Applies::DesktopView)
    .since(STATES_RELEASE)
    .ghost(Ghost::Absent("none")),
];

static SELECTION_BORDER: &[Row] = &[
    colour("color", "Colour", "The border's colour.", "the palette's selection"),
    row("width", "Width", Group::Look, number(span(0.0, 50.0), 0.5), "How thick it is.").unit(LENGTH),
];

static ROW_STYLE: &[Row] = &[
    colour("selected_fill", "Selected fill", "The selected row's fill.", "the palette's selection"),
    row(
        "selected_bar",
        "Selected bar",
        Group::Look,
        SELECTION_BORDER_TABLE,
        "A bar along the selected row's left edge.",
    )
    .ghost(Ghost::Absent("none")),
    colour("selected_text", "Selected text", "The selected row's text.", "the palette's text"),
    row("corner_radius", "Corners", Group::Look, Widget::Corners4, "The rows' corners.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("Lodestar's")),
    colour("text", "Text", "Installed games' text.", "the palette's text"),
    colour("text_uninstalled", "Not installed", "Text of games that aren't installed.", "the palette's dim text"),
];

static BACKGROUND_PICTURE: &[Row] = &[
    row("path", "Picture", Group::Own, Widget::Picture, "A file of the theme, put in the theme folder.").file_only(),
    row("fit", "Fit", Group::Own, Widget::Choice(FIT), "How it fills the window."),
    share("dim", "Darkened", "How much it is darkened: 0 not at all, 1 black."),
];

static FONT_SCALE: &[Row] = &[
    row("normal", "Normal", Group::Own, number(span(0.6, 2.0), 0.01), "Scales every text; 1 is Lodestar's 14 pt.")
        .unit(Unit::Factor),
    row("small", "Small", Group::Own, number(span(0.5, 4.0), 0.01), "Small print, times normal.").unit(Unit::Factor),
    row("large", "Large", Group::Own, number(span(0.5, 4.0), 0.01), "Slightly larger text, times normal.")
        .unit(Unit::Factor),
    row("larger", "Larger", Group::Own, number(span(0.5, 4.0), 0.01), "Headings, times normal.").unit(Unit::Factor),
    row("largest", "Largest", Group::Own, number(span(0.5, 4.0), 0.01), "A game's title on its page, times normal.")
        .unit(Unit::Factor),
];

static REGION: [Row; 4] = [
    row("side", "Side", Group::Place, Widget::Choice(SIDE), "The window edge it sits on.")
        .ghost(Ghost::Absent("its usual")),
    points("width", "Width", "Its width.", "its usual"),
    points("height", "Height", "Its height.", "its usual"),
    row("overlay", "On top", Group::Place, Widget::Bool, "Drawn over the rest instead of beside it.")
        .ghost(Ghost::Absent("beside")),
];

/// A region the player can open and close.
static CLOSABLE_REGION: &[Row] = &{
    let [side, width, height, overlay] = REGION;
    let open = row(
        "open",
        "Open at first",
        Group::Place,
        Widget::Bool,
        "Off: closed the first time the theme is used. After that the player's own choice counts.",
    )
    .since(OPEN_RELEASE)
    .ghost(Ghost::Absent("its usual"));
    [side, width, height, overlay, open]
};

static SEPARATORS: &[Row] = &[
    colour("color", "Colour", "The lines between regions.", "the palette's border"),
    points("width", "Width", "How thick they are.", "1"),
];

static INSET: &[Row] = &[
    row("margin", "Margins", Group::Place, Widget::Sides4, "Room between the window's edge and its content.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("none")),
    window_corners("corner_radius", "Corners", Group::Look, "The content's corners: Desktop window ▸ Window corners."),
    colour("border_color", "Border", "A border around the content.", "none"),
];

/// The corners of the window's content, set in from the window's edge.
const fn window_corners(path: &'static str, label: &'static str, group: Group, help: &'static str) -> Row {
    row(path, label, group, Widget::Corners4, help).unit(LENGTH).reference().ghost(Ghost::Absent("square"))
}

static FRAME: &[Row] = &[
    row("strip", "Strip", Group::Place, REGION_TABLE, "The strip of consoles.").ghost(Ghost::Absent("its usual")),
    row("topbar", "Top bar", Group::Place, REGION_TABLE, "The top bar.").ghost(Ghost::Absent("its usual")),
    row("explorer", "Explorer", Group::Place, CLOSABLE_REGION_TABLE, "The side list of consoles and filters.")
        .ghost(Ghost::Absent("its usual")),
    row("filters", "Filters", Group::Place, CLOSABLE_REGION_TABLE, "The filter panel.")
        .ghost(Ghost::Absent("its usual")),
    row("list", "Game list", Group::Place, REGION_TABLE, "The list of games.").ghost(Ghost::Absent("its usual")),
    row("panel", "Details", Group::Place, CLOSABLE_REGION_TABLE, "The game details panel.")
        .ghost(Ghost::Absent("its usual")),
    row("zoom_row", "Zoom row", Group::Place, Widget::Bool, "Shows the row with the cover size.")
        .ghost(Ghost::Absent("shown")),
    row("separators", "Separators", Group::Look, Widget::Table(SEPARATORS), "Lines between regions.")
        .ghost(Ghost::Absent("none")),
    row("inset", "Inset", Group::Place, Widget::Table(INSET), "The window's content set in from its edge.")
        .ghost(Ghost::Absent("none")),
];

static STATE_LOOK: &[Row] = &[
    fill("fill", "Fill", "Its fill.", "Lodestar's"),
    colour("text", "Text", "Its text.", "Lodestar's"),
    colour("border", "Border", "Its border.", "Lodestar's"),
];

pub static CONTROL_LOOK: &[Row] = &[
    points("height", "Height", "Its height.", "Lodestar's"),
    points("width", "Width", "Its width.", "Lodestar's"),
    row("padding", "Padding", Group::Look, Widget::Sides4, "Room inside it, per side.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("Lodestar's")),
    row("corner_radius", "Corners", Group::Look, Widget::Corners4, "Its corners.")
        .unit(LENGTH)
        .reference()
        .ghost(Ghost::Absent("Lodestar's")),
    points("gap", "Gap", "Room between its icon and its text.", "Lodestar's"),
    row("icon", "Icon", Group::Own, Widget::Bool, "Shows its icon.").ghost(Ghost::Absent("Lodestar's")),
    row("marker", "Marker", Group::Look, Widget::Choice(SIDE), "The side a selected marker is drawn on.")
        .ghost(Ghost::Absent("none")),
    row("normal", "Normal", Group::Look, STATE_LOOK_TABLE, "How it looks at rest.").ghost(Ghost::Absent("Lodestar's")),
    row("hover", "Hovered", Group::Look, STATE_LOOK_TABLE, "With the pointer on it.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("pressed", "Pressed", Group::Look, STATE_LOOK_TABLE, "While it is pressed.").ghost(Ghost::Absent("Lodestar's")),
    row("disabled", "Unavailable", Group::Look, STATE_LOOK_TABLE, "When it can't be used.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("selected", "Selected", Group::Look, STATE_LOOK_TABLE, "When it is selected or on.")
        .ghost(Ghost::Absent("Lodestar's")),
    colour("thumb", "Thumb", "A scroll bar's thumb.", "Lodestar's"),
    colour("thumb_hover", "Thumb hovered", "The thumb with the pointer on it.", "Lodestar's"),
    colour("track", "Track", "A scroll bar's or a slider's track.", "Lodestar's"),
];

/// `[desktop]`: how the desktop window uses the theme beyond its palette.
pub static DESKTOP: &[Row] = &[
    row(
        "background_image",
        "Game art behind",
        Group::Own,
        Widget::Bool,
        "The selected game's art, blurred, behind the window.",
    ),
    row(
        "background_image_details_only",
        "Art on pages only",
        Group::Own,
        Widget::Bool,
        "With the art behind: only on game pages.",
    ),
    share("background_image_opacity", "Art opacity", "How solid the game's art is drawn.")
        .ghost(Ghost::Absent("solid")),
    share("background_dim", "Art darkened", "How much the art is darkened: 0 not at all, 1 black."),
    colour(
        "background_dim_color",
        "Darkened to",
        "The colour the art is darkened towards.",
        "the palette's background",
    ),
    row(
        "background_image_masks",
        "Art fades",
        Group::Look,
        Widget::List(&GRADIENT_TABLE),
        "Gradients whose transparency fades the art out towards its edges; at most 16.",
    ),
    row(
        "background_image_layers",
        "Over the art",
        Group::Look,
        Widget::List(&Widget::Brush),
        "Colours or gradients laid over the art after the darkening; at most 16.",
    )
    .reference(),
    row("background_image_below_bar", "Art below bar", Group::Place, Widget::Bool, "The art starts under the top bar."),
    row(
        "background_picture_over_art",
        "Picture over art",
        Group::Look,
        Widget::Bool,
        "The window picture is drawn over the game's art instead of under it.",
    ),
    share("panel_opacity", "Panel opacity", "How solid the panels over the background are."),
    row(
        "see_through_panels",
        "See-through",
        Group::Look,
        Widget::Bool,
        "Panels without a fill of their own show the window background.",
    ),
    window_corners(
        "frame.inset.corner_radius",
        "Window corners",
        Group::Own,
        "Rounds the corners of the window's content, which Frame ▸ Inset sets in from the window's edge. The \
         window's outer edge is drawn by your system.",
    )
    .applies(Applies::NotDrawn(FRAME_NOT_DRAWN)),
    points("control_radius", "Control corners", "Buttons, fields and boxes' corners, in points.", "5"),
    points(
        "window_radius",
        "Menu corners",
        "The corners of menus, drop-down lists and tips: three quarters of this, in points. Not the window's: \
         Window corners.",
        "8",
    ),
    points("cover_radius", "Cover corners", "Covers' corners in the grid and on game pages, in points.", "6"),
    points("cover_gap", "Cover gap", "Room between grid covers, in points.", "a tenth of a cover"),
    row(
        "cover_title",
        "Game names",
        Group::Own,
        Widget::Choice(COVER_TITLE),
        "Where the desktop window's grid puts game names: under or over the covers, or none. They keep \
         Lodestar's size. On the controller screens, a strip's Item text and Caption draw names.",
    )
    .ghost(Ghost::Absent("under the cover")),
    fill("tile_fill", "Tile colour", "A tile behind each cover and its name in the desktop window's grid.", "none"),
    fill(
        "caption_fill",
        "Name strip",
        "A strip behind the name under each cover in the desktop window's grid.",
        "none",
    ),
    fill("list_fill", "List colour", "The game list, when the window shows through.", "Lodestar's"),
    fill("card_fill", "Facts box", "The box around the facts on a game page.", "Lodestar's"),
    row("card_border", "Facts border", Group::Look, SELECTION_BORDER_TABLE, "Its border.").ghost(Ghost::Absent("none")),
    points("card_radius", "Facts corners", "Its corners, in points.", "8"),
    row("rows", "List rows", Group::Look, Widget::Table(ROW_STYLE), "How the game lists draw a row.")
        .ghost(Ghost::Absent("Lodestar's")),
    row("selection_border", "Cover border", Group::Look, SELECTION_BORDER_TABLE, "The selected cover's border.")
        .ghost(Ghost::Absent("the selection colour, 3 pt")),
    share("hover_darken", "Hover darkens", "Hovered covers darken by this much instead of lightening.")
        .ghost(Ghost::Absent("lighten a little")),
    fill("window_gradient", "Window", "Behind everything.", "the palette's background"),
    fill("sidebar_fill", "Side panel", "The left panel.", "the palette's surface"),
    fill("topbar_fill", "Top bar", "The top bar and the status bar.", "a shade darker"),
    fill("details_fill", "Details panel", "The game details panel and page.", "the palette's surface"),
    row(
        "background_picture",
        "Window picture",
        Group::Look,
        Widget::Table(BACKGROUND_PICTURE),
        "A picture of the theme behind the whole window.",
    )
    .ghost(Ghost::Absent("none")),
    share("details_background_dim", "Page art dim", "Extra darkening of the art at the top of game pages.")
        .ghost(Ghost::Absent("none")),
    share("details_background_fade", "Page art fade", "How much of that art fades into the page, from the bottom.")
        .ghost(Ghost::Absent("0.65")),
    row(
        "font_scale",
        "Text sizes",
        Group::Own,
        Widget::Table(FONT_SCALE),
        "The desktop window's text sizes; the game names under the grid's covers keep Lodestar's size.",
    )
    .ghost(Ghost::Absent("Lodestar's")),
    row("frame", "Frame", Group::Place, Widget::Table(FRAME), "Where the window's regions are.")
        .applies(Applies::NotDrawn(FRAME_NOT_DRAWN)),
    row(
        "controls",
        "Controls",
        Group::Look,
        Widget::Map(&CONTROL_LOOK_TABLE),
        "How the window's controls look, by kind of control.",
    ),
    row("views", "Parts", Group::Own, Widget::Map(&VIEW_TABLE), "Parts of the window the theme draws itself."),
];

static COLOR_SCHEME: &[Row] = &[
    row("label", "Name", Group::Own, Widget::Text, "Shown to the player; empty for its key.")
        .ghost(Ghost::Absent("its key")),
    row("palette", "Colours", Group::Look, Widget::Table(PALETTE), "The palette colours that change."),
];

static COLLECTION_ART: &[Row] = &[
    row("card", "Card", Group::Own, Widget::Picture, "The console's card picture, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's"))
        .file_only(),
    row("hero", "Background", Group::Own, Widget::Picture, "Its wide background, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's"))
        .file_only(),
    row("mark", "Name badge", Group::Own, Widget::Picture, "Its name badge, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's"))
        .file_only(),
    row("device", "Device", Group::Own, Widget::Picture, "A picture of the device, a file of the theme.")
        .ghost(Ghost::Absent("Lodestar's"))
        .file_only(),
];

/// `[backdrop]`'s pictures, by the word the file writes.
static BACKDROP_PICKS: &[(&str, &str)] = &[
    ("video", "The game's video"),
    ("hero", "Background picture"),
    ("banner", "Banner"),
    ("cover", "Cover"),
    ("logo", "Logo"),
    ("icon", "Icon"),
    ("console", "Console picture"),
];

/// `[backdrop]`: the game's background (the Game background page).
static BACKDROP: &[Row] = &[
    row("order", "Every game", Group::Own, BACKDROP_ORDER, "The pictures tried, in order.")
        .ghost(Ghost::Absent("Lodestar's: background picture, banner, cover, console picture")),
    row("systems", "Per console", Group::Own, Widget::Map(&BACKDROP_ORDER), "A console's or store's own order."),
];

/// A variant, screen shape or console look: changes to elements, by view and element id.
static PATCH_SET: &[Row] = &[
    row("collections", "Consoles", Group::Own, PATCHES, "Changes to the consoles screen's elements."),
    row("games", "Games", Group::Own, PATCHES, "Changes to the games screen's elements."),
    row("details", "Game page", Group::Own, PATCHES, "Changes to the game page's elements."),
    row("home", "Start page", Group::Own, PATCHES, "Changes to the start page's elements."),
    row("display_name", "Shown as", Group::Own, Widget::Text, "The name the player sees.")
        .ghost(Ghost::Absent("its key")),
];

/// The whole file, by section.
pub static THEME_FILE: &[Row] = &[
    row("theme", "Details", Group::Own, Widget::Table(THEME), "What the theme is and who made it."),
    row("palette", "Palette", Group::Look, Widget::Table(PALETTE), "The theme's colours."),
    row("fonts", "Fonts", Group::Own, Widget::Table(FONTS), "Font files under names."),
    row("collections", "Consoles", Group::Own, VIEW_TABLE, "The consoles screen."),
    row("games", "Games", Group::Own, VIEW_TABLE, "The games screen."),
    row("details", "Game page", Group::Own, VIEW_TABLE, "The game page.").ghost(Ghost::Absent("none")),
    row("home", "Start page", Group::Own, VIEW_TABLE, "The start page.").ghost(Ghost::Absent("none")),
    row("overrides", "Console looks", Group::Own, Widget::Map(&PATCH_SET_TABLE), "Changes for one console or store."),
    row("variants", "Variants", Group::Own, Widget::Map(&PATCH_SET_TABLE), "Versions of the theme the player picks."),
    row("aspects", "Screen shapes", Group::Own, Widget::Map(&PATCH_SET_TABLE), "Changes for other screen shapes."),
    row("desktop", "Desktop window", Group::Own, Widget::Table(DESKTOP), "How the desktop window looks."),
    row(
        "sounds",
        "Sounds",
        Group::Own,
        Widget::Map(&Widget::Text),
        "Navigation sounds by name (scroll, collection_browse, jump, select, back, favorite, launch): files of the theme.",
    ),
    row("music", "Music", Group::Own, Widget::List(&Widget::Text), "Background music: files or folders of the theme."),
    row(
        "color_schemes",
        "Colour schemes",
        Group::Look,
        Widget::Map(&SCHEME_TABLE),
        "Colour schemes the player can pick.",
    ),
    row(
        "collection_art",
        "Console pictures",
        Group::Own,
        Widget::Map(&ART_TABLE),
        "The theme's own pictures per console.",
    ),
    row(
        "backdrop",
        "Background",
        Group::Own,
        Widget::Table(BACKDROP),
        "What pictures showing {game.backdrop} show, in order.",
    ),
];
