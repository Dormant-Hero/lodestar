//! Lodestar theme format (`theme.toml`). This is the contract between the theme renderer,
//! the built-in themes and the Playnite theme importer.
//!
//! Layout model: a theme is a set of views, each a flat list of positioned elements whose
//! sizes are fractions of the screen, so one theme fits any resolution.
//!   * Views: `collections` (pick a collection), `games` (the game list / grid of one
//!     collection), `details` (one game, optional; the controller UI falls back to a built-in
//!     layout drawn with the palette when absent) and the optional `home` page (below).
//!   * Each view is a list of elements drawn in `z` order (ties: file order).
//!   * `pos`, `size` are fractions of the screen (0..1). `origin` is the anchor inside the
//!     element (0,0 = top-left, 0.5,0.5 = centre). A size component of 0 means "auto"
//!     (keep aspect ratio from the other component / natural text size).
//!   * `font_size` is a fraction of the screen height.
//!
//! Strings may contain bindings in braces, resolved at render time:
//!   game.name game.description game.developer game.publisher game.genre game.year
//!   game.playtime game.lastplayed game.playcount game.source game.rating (0..1)
//!   game.favorite ("true"/"") game.installed
//!   art.cover art.hero art.logo art.icon art.banner   (absolute paths; "" if missing)
//!   art.video   (the game's own clip, for an image's `video:{art.video}`; "" if it has none)
//!   collection.name collection.key collection.count
//!   theme.dir (absolute theme directory)
//! Added bindings (all optional to use):
//!   game.playtimelabel ("12h 30m played" / "")  game.lastplayedlabel ("Last played today" / "")
//!   game.favoritelabel ("★ Favourite" / "")  game.played ("true" when ever played)
//!   game.status game.platform game.tags game.size game.added game.id game.letter game.sourcekey
//!   collection.countlabel ("12 games")  collection.cover / .hero / .logo / .banner / .icon
//!     (art of a representative, recently played game of the collection)
//!   list.index (1-based selection) list.count
//!   game.controller ("full" / "partial" / "none" / "": unknown)  game.controllerlabel
//!     ("Full controller support" …)  game.controllershort ("Full support" / "Partial support" /
//!     "No support")  game.deck ("verified" / "playable" / "unsupported" / "")
//!     game.decklabel ("Deck Verified" …)  game.deckshort ("Verified" …)
//!   game.completion ("Beaten" / "": not set)  game.completionkey ("not_played" "plan_to_play"
//!     "playing" "on_hold" "beaten" "completed" "abandoned" / "")  game.score (user score
//!     "0".."100" / ""); game.rating falls back to score/100 when no star rating is set.
//!   In `chips` text, a part whose template uses a game.controller* binding gets a drawn gamepad
//!   icon and one using game.deck* the Steam Deck rating mark.
//!   game.genrelist (up to three genres separated by "|": one pill each in `chips` text)
//!   game.achievements ("12 / 40" / "": none or not known yet)  game.achievementsunlocked ("12")
//!     game.achievementstotal ("40")  game.achievementspercent (0..1, for bars)
//!     game.achievementslabel ("12 of 40 achievements" / ""); Steam and RetroAchievements
//!     progress, filled in once it has been looked up (Settings → Achievements)
//!   game.criticscore game.communityscore ("0".."100" / "")  game.scorelabel ("Critics 85",
//!     else "Players 78", else "Your score 90" / "")  list.countlabel ("283 games")
//!   section.name (the navigation rail's open section, "Platforms" …)
//!   system.battery ("82%" / "" without a battery)  system.charging ("true" / "")
//!   item.focused ("true" on the focused item; item templates, `Common::item_elements`)
//! A `rect` with `fill = "{game.achievementspercent}"` is a progress bar (`color` over that
//! share, `track` behind the rest); a stack child with `shrink = true` gives way to the
//! children after it (a title next to a badge).
//! `visible_if` / `hidden_if` (every element, also inside stacks and item templates) are
//! conditions, read as `theme/render/expr/cond.rs` describes.
//! Containers and motion: element `stack` (children flow down or across with a gap; hidden or
//! empty children take no space; see `Element::Stack`), `Common::item_elements` (item
//! templates over every item of a grid / carousel / rows), `Common::transitions` (focus /
//! unfocus of list items, appear / disappear of any element; model_motion.rs).
//! Optional `home` view (Playnite Fullscreen-style start page) with the `rows` element (cover
//! rows, one per collection) and the `rail` element (navigation rail: Home, All games,
//! Platforms, Sources, Collections, Filters), usable in every view.
//! Text resolution of game.lastplayed / game.added is human ("3 days ago"); DateTime elements
//! get unix seconds.
//! Optional element extras live in `Common` (item_fit, corner_radius, item_background, item_subtext,
//! item_caption, blur, mask, padding, chips, fade_ms, controller_badge, favorite_badge,
//! placeholder,
//! selected_border_width / selected_radius / selected_glow, uninstalled_scrim,
//! caption_background) and `TextStyle::shadow`. Gradients, brushes, shadows and the desktop style
//! (`DesktopStyle`) are in model_look.rs.
//! Lodestar's own console artwork (theme/console_art.rs: original drawings for every console,
//! store and built-in collection; none for the user's own collections and tags):
//!   collection.art.card (600x800 portrait card with the name)  collection.art.hero (16:9
//!   background, no text)  collection.art.mark (the name as a white wordmark)
//!   collection.art.device (the console alone, transparent)  — "" when there is none.
//!   game.consoleart.card / .hero / .mark / .device: the same for the selected game's console
//!   (its store's for PC games without a platform).
//!   A theme replaces any of them per collection with `[collection_art.<key>]` (see
//!   `CollectionArt`); `{collection.cover}` and friends stay the collection's game artwork.
//! An image's `path` may list several pictures (a chain); the first that exists wins.
//! Relative paths are relative to the theme directory.
//!
//! Choices for the player (all optional):
//!   * `[variants.<name>]`: alternative layouts ("Grid", "Wheel" …), patches of the views'
//!     elements by id (same shape as `overrides`); Settings → Visuals → Theme variant. A
//!     variant can't add elements: the base view holds them hidden (`visible = false`) and the
//!     variant shows them.
//!   * `[color_schemes.<name>]`: palette changes; element colours equal to a palette colour
//!     follow it (model/schemes.rs). Settings → Visuals → Theme colours.
//!   * `[aspects."16:10"]` …: layouts for other screen shapes, chosen automatically.
//!   * `[overrides.<collection key>]`: per-console / per-collection looks.
//!
//! Keys an element doesn't know are kept (`Common::extra`) and written back; `write.rs` writes
//! a whole theme (`ThemeFile::to_theme_toml`, the theme creator's save) so that it parses back
//! to the same `ThemeFile`.

use lenient::lenient_section;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

pub mod allow;
pub mod backdrop;
pub use backdrop::{BACKDROP, Backdrop};
mod based;
pub use based::Own;
mod boxes;
pub use boxes::*;
mod desktop;
pub use desktop::*;
mod element;
pub use element::*;
pub mod ident;
mod lenient;
pub mod limits;
pub use lenient::Unread;
pub mod load;
mod look;
pub use look::*;
mod motion;
pub use motion::*;
pub mod states;
pub use states::{State, VarValue};
pub mod notes;
pub use notes::Note;
mod schemes;
pub use schemes::*;
mod text;
pub use text::*;
mod value;
pub use value::*;
pub mod upgrade;
pub use upgrade::{NAME_PATCH_BUDGET, name_patch_copies};
mod write;

/// The theme format this Lodestar reads and writes (`[theme] format`). A build that changes
/// the shape of any key raises this number, so a file an earlier build saved is upgraded by
/// the later one (upgrade.rs reads the marker, it doesn't just look for it). Format 2 was
/// written over the older key shapes, so a file that says 2 is upgraded like one that says
/// nothing.
pub const FORMAT: u32 = 3;

/// RGBA colour. Serialised as "#RRGGBB" or "#RRGGBBAA" (the same hex forms without
/// '#' are accepted when parsing).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const WHITE: Color = Color([255, 255, 255, 255]);
    pub const BLACK: Color = Color([0, 0, 0, 255]);
    pub const TRANSPARENT: Color = Color([0, 0, 0, 0]);

    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#').trim_start_matches("0x");
        let v = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
        match h.len() {
            6 => Some(Color([v(0)?, v(2)?, v(4)?, 255])),
            8 => Some(Color([v(0)?, v(2)?, v(4)?, v(6)?])),
            3 => {
                let d = |i: usize| u8::from_str_radix(h.get(i..i + 1)?, 16).ok().map(|x| x * 17);
                Some(Color([d(0)?, d(1)?, d(2)?, 255]))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.0;
        if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
    }

    pub fn to_egui(self) -> egui::Color32 {
        let [r, g, b, a] = self.0;
        egui::Color32::from_rgba_unmultiplied(r, g, b, a)
    }

    pub fn with_alpha(self, a: u8) -> Color {
        let [r, g, b, _] = self.0;
        Color([r, g, b, a])
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("bad colour {s:?}")))
    }
}

/// Colours used by the desktop UI and by controller-mode fallbacks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Palette {
    pub dark: bool,
    pub background: Color,
    /// Panels, sidebar.
    pub surface: Color,
    /// Cards, inputs, hovered rows.
    pub surface_alt: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    /// Text drawn on top of `accent`.
    pub accent_text: Color,
    /// Selection highlight (focused tile border, selected row).
    pub selection: Color,
    pub border: Color,
    pub favorite: Color,
    pub danger: Color,
    /// Names of the theme's own, holding a colour or a number its keys can name ("@glass").
    #[serde(flatten)]
    pub extra: BTreeMap<String, PaletteValue>,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(Palette);

/// An extra `[palette]` entry: a colour (`glass = "#ffffff14"`) or a number (`gap = 12`),
/// which a key of the format may name instead of holding its own value (§1.7). Palette
/// entries are literals; a reference in one is an entry that can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, expecting = "a colour or a number")]
pub enum PaletteValue {
    Color(Color),
    Number(f32),
}

impl Palette {
    /// The number the entry `name` holds. Only an extra entry holds one: the eleven slots
    /// are colours.
    pub fn number_named(&self, name: &str) -> Option<f32> {
        match self.extra.get(name) {
            Some(PaletteValue::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// The colour the entry `name` holds: one of the slots, or an extra colour.
    pub fn color_named(&self, name: &str) -> Option<Color> {
        match (palette_slot(self, name), self.extra.get(name)) {
            (Some(c), _) => Some(c),
            (None, Some(PaletteValue::Color(c))) => Some(*c),
            _ => None,
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            dark: true,
            background: Color::parse("#0f1218").unwrap(),
            surface: Color::parse("#161b24").unwrap(),
            surface_alt: Color::parse("#1f2632").unwrap(),
            text: Color::parse("#e8ecf2").unwrap(),
            text_dim: Color::parse("#8a94a6").unwrap(),
            accent: Color::parse("#4f8cff").unwrap(),
            accent_text: Color::WHITE,
            selection: Color::parse("#7fb0ff").unwrap(),
            border: Color::parse("#2a3240").unwrap(),
            favorite: Color::parse("#ffc857").unwrap(),
            danger: Color::parse("#ff5d5d").unwrap(),
            extra: BTreeMap::new(),
            unread: Unread::default(),
        }
    }
}

/// Font files (relative to the theme dir) registered under these names. Elements refer to a
/// font by name (`font = "title"`) or by relative path (`font = "fonts/Foo.ttf"`).
/// Missing/invalid fonts fall back to the built-in font.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Fonts {
    pub regular: Option<String>,
    pub bold: Option<String>,
    pub title: Option<String>,
    /// Additional named fonts.
    #[serde(flatten)]
    pub extra: BTreeMap<String, String>,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(Fonts);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct ThemeMeta {
    /// The format the file is written in (`FORMAT` for every file the writer writes; a file
    /// without it was written for an older Lodestar and is upgraded when it is read).
    #[serde(skip_serializing)]
    pub format: u32,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    /// Where the theme comes from: "lodestar" for native themes, "playnite" for imported ones.
    pub origin: String,
    /// Aspect ratio the layout was designed for (width / height). Informational.
    pub aspect: f32,
    /// Whether the theme is offered in controller mode (desktop-only themes just set a palette).
    pub controller_mode: bool,
    /// Where controller mode opens when the theme has no `[home]` view: "" = the collections,
    /// "games" = straight into the All games list (Playnite Fullscreen's main screen; B still
    /// goes to the collections).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub start: String,

    // ---- Sharing (all optional; the theme creator fills them in, a theme catalogue reads
    // them). See docs/theme-creator.md "Sharing a theme". ----
    /// The identity the theme claims (ident.rs): written once, as `<author>.<name>.<tag>`, and
    /// never changed, so choices stored for it survive renames, reinstalls and sharing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// One line for lists ("Big covers on a dark wall"); `description` is the long text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// "CC-BY-4.0", "All rights reserved" … (SPDX ids where there is one).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub license: String,
    /// Words for finding it: "dark", "light", "carousel", "grid", "wheel", "minimal" …
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Up to four pictures of the theme (theme files, "previews/games.png").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub previews: Vec<String>,
    /// The Lodestar version it was last saved with ("0.17.0").
    #[serde(skip_serializing_if = "String::is_empty")]
    pub made_with: String,
    /// The oldest Lodestar version it works with ("0.17").
    #[serde(skip_serializing_if = "String::is_empty")]
    pub needs: String,
    /// A page about the theme for people (`https://…`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    /// The repository the theme is published in (`https://…`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repository: String,
    /// For a port of someone else's design: the original's name and author.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub port_of: String,
    /// With `port_of`: where the original's author allowed it (a link or a note).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub permission: String,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(ThemeMeta);

impl Default for ThemeMeta {
    fn default() -> Self {
        ThemeMeta {
            format: FORMAT,
            name: "Untitled".into(),
            author: String::new(),
            version: "1.0.0".into(),
            description: String::new(),
            origin: "lodestar".into(),
            aspect: 16.0 / 9.0,
            controller_mode: true,
            start: String::new(),
            id: String::new(),
            summary: String::new(),
            license: String::new(),
            tags: Vec::new(),
            previews: Vec::new(),
            made_with: String::new(),
            needs: String::new(),
            homepage: String::new(),
            repository: String::new(),
            port_of: String::new(),
            permission: String::new(),
            unread: Unread::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewKind {
    Collections,
    Games,
    Details,
    /// Optional start page (Playnite Fullscreen style: navigation rail, hero, cover rows).
    /// Themes without one start on `collections`.
    Home,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Fit inside the box keeping aspect (letterbox).
    #[default]
    Contain,
    /// Fill the box keeping aspect (crop).
    Cover,
    /// Fill the box ignoring aspect.
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Horizontal,
    Vertical,
    /// Items on an arc around the strip's centre, laid along its longer side.
    Wheel,
    /// Vertical wheel: items above and below the selection, each turned by
    /// `wheel_angle` more around `wheel_origin` (a point in item coordinates, often far to one
    /// side, so the items run along an arc).
    #[serde(rename = "vertical_wheel")]
    VerticalWheel,
    /// Horizontal wheel: the same, with the items to the left and right.
    #[serde(rename = "horizontal_wheel")]
    HorizontalWheel,
}

impl Orientation {
    /// A wheel that turns its items around a point (`VerticalWheel` / `HorizontalWheel`).
    pub fn is_arc_wheel(self) -> bool {
        matches!(self, Orientation::VerticalWheel | Orientation::HorizontalWheel)
    }
}

/// Fields every element has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Common {
    /// Free text: the creator's label for the element. Nothing matches it.
    pub name: String,
    /// The element's address for patches (variants, screen shapes, consoles): unique within
    /// its scope (ident.rs). Empty: it can't be patched.
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "read_element_id")]
    pub id: String,
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub origin: [f32; 2],
    pub z: f32,
    pub visible: bool,
    /// 0..1
    pub opacity: Ref<f32>,
    /// Degrees, clockwise, around `rotation_origin` (fraction of the element box).
    pub rotation: f32,
    pub rotation_origin: [f32; 2],
    /// Only draw when this binding resolves to a non-empty string, e.g. "{art.logo}".
    #[serde(deserialize_with = "read_condition")]
    pub visible_if: Option<String>,
    /// Only draw when this binding resolves to an empty string.
    #[serde(deserialize_with = "read_condition")]
    pub hidden_if: Option<String>,

    // ---- Optional extras (added after v1; all default to "off"). Interpreted only by the
    // element types noted; other elements ignore them. ----
    /// Carousel / grid: how item images fill the item box (default `contain`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_fit: Option<Fit>,
    /// The element's own corners (its picture, box or background; on a list, each item's card
    /// and picture), fractions of the screen height. Unset: the kind's default, square but for
    /// chips, which are pills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<Box<Corners>>,
    /// Carousel / grid / rows: the card behind each item, drawn where it has no picture. A
    /// gradient is drawn as its average colour until lists draw gradients.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient::opt_brush")]
    pub item_background: Option<Box<Brush>>,
    /// Carousel / grid: second line on text-styled cards, e.g. "{collection.count} games".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_subtext: Option<String>,
    /// Image: blur radius (fraction of screen height). Blurred images load at thumbnail size.
    #[serde(skip_serializing_if = "is_ref_zero")]
    pub blur: Ref<f32>,
    /// Text, help bar, stack: room inside `background` (`Sides`), fractions of the screen
    /// height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<Box<Sides>>,
    /// Image: how long the cross-fade takes when the resolved path changes, in milliseconds.
    /// Default: 250 for paths with bindings, 0 for fixed paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade_ms: Option<u32>,
    /// Carousel / grid: caption drawn over the bottom of items that have an image
    /// (on a dark scrim), e.g. "{collection.name}". `item_subtext` goes under it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_caption: Option<String>,
    /// Text: split the text on "|" and draw each part that resolves non-empty as a pill
    /// (using `background`, `corner_radius`, `padding`), flowing left to right.
    #[serde(skip_serializing_if = "is_false")]
    pub chips: bool,
    /// Image: fade the picture itself to transparent towards its edges, as fractions of the
    /// element size [left, top, right, bottom] (reveals what is drawn underneath).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<[f32; 4]>,
    /// Carousel / grid / text list of games: mark games with full controller support (a small
    /// gamepad badge in the bottom-right corner of covers; a gamepad glyph at the end of list
    /// rows). Off unless a theme sets it (the built-in themes do).
    #[serde(skip_serializing_if = "is_false")]
    pub controller_badge: bool,
    /// Carousel / grid / text list of games: mark favourites (a small ★ badge in the top-right
    /// corner of covers, in the palette's accent colour on a dark disc; a ★ at the end of list
    /// rows). Off unless a theme sets it (the built-in themes do).
    #[serde(skip_serializing_if = "is_false")]
    pub favorite_badge: bool,
    /// Image bound to a game's artwork: when the game has none of the pictures asked for, draw
    /// a soft stand-in (a wash in a colour picked from its console / store, with the console's
    /// outline) instead of leaving the area empty.
    #[serde(skip_serializing_if = "is_false")]
    pub placeholder: bool,
    /// Carousel / grid / rows: width of the focused item's `selected_border`, fraction of the
    /// screen height (default 0.004, at least 2 px).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_border_width: Option<Ref<f32>>,
    /// Carousel / grid / rows: corner radius of the focused item's border and glow, fraction
    /// of the screen height (default the item's corner radius, which its picture keeps).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_radius: Option<Ref<f32>>,
    /// Carousel / grid / rows: glow around the focused item (default a soft glow in the
    /// `selected_border` colour; a fully transparent colour turns it off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_glow: Option<Box<Glow>>,
    /// Carousel / grid / rows: colour laid over games that aren't installed (when the user's
    /// "Darken not-installed games" is on) instead of the default grey dimming.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uninstalled_scrim: Option<Ref<Color>>,
    /// Carousel / grid / rows: background of the `item_caption` strip (default a dark fade
    /// from the bottom).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "lenient::opt_brush")]
    pub caption_background: Option<Box<Brush>>,
    /// Animations on focus / unfocus (grid, carousel and rows items) and when the element
    /// appears / disappears (any element). See model_motion.rs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transitions: Option<Box<Transitions>>,
    /// Inside a `stack`: room kept around the element (`Sides`), fractions of the screen
    /// height. Ignored elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin: Option<Box<Sides>>,
    /// Grid / carousel / rows: elements drawn over each item (Playnite's item template:
    /// overlays, badges, a title strip …). Their `pos` / `size` and font sizes are fractions
    /// of the item's box (it is their "screen"), their bindings resolve to that item, and
    /// `{item.focused}` is "true" on the focused one. Lists inside are not drawn.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub item_elements: Vec<Element>,
    /// Image: its picture's brightness; carousel / grid: the item pictures'
    /// (-2..2: every colour channel moves by 0.3 per unit, 0 = unchanged).
    #[serde(skip_serializing_if = "is_zero")]
    pub brightness: f32,
    /// Image / carousel / grid pictures: colour saturation (0 = grey, 1 = unchanged).
    #[serde(skip_serializing_if = "is_one")]
    pub saturation: f32,
    /// What clicking the element does (desktop views).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Box<Action>>,
    /// Shown when the pointer rests on the element (desktop views).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<Box<Tooltip>>,
    /// Looks the element takes while a condition holds, later ones over earlier ones (desktop
    /// views; `states.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub states: Option<Box<[State]>>,
    /// When the element counts as active (`{self.active}`): a tab whose page shows, say.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "read_boxed_condition")]
    pub active_if: Option<Box<str>>,
    /// Inside a box (boxes.rs): the edge it is pinned to (`layout = "dock"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock: Option<Dock>,
    /// Inside a grid box: [row, column] or [row, column, row span, column span].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<Vec<u32>>,
    /// Inside a box: its size (`pos` and `size` count only in a canvas box).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Length>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<Length>,
    /// Inside a box: the smallest and largest [width, height] it takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Box<[Ref<f32>; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Box<[Ref<f32>; 2]>>,
    /// Inside a box: where it sits across its cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub halign: Option<HPlace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valign: Option<VPlace>,
    /// Inside a box with round corners: whether it takes the box's corners where it touches
    /// them (default yes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherit_corners: Option<bool>,
    /// Inside a `stack`: this child gets only the room the children after it leave (a long
    /// title gives way to the badge next to it instead of pushing it off its line). Ignored
    /// elsewhere.
    #[serde(skip_serializing_if = "is_false")]
    pub shrink: bool,
    /// Keys this version of Lodestar doesn't know (a theme made for a newer version, a typo):
    /// kept as they are, so opening and saving a theme (the theme creator) never loses them.
    #[serde(flatten)]
    pub extra: toml::Table,
    /// Keys of this element's table that couldn't be read (see lenient.rs), its kind's keys
    /// included: Common is flattened into every kind, so this is the whole element's.
    #[serde(skip)]
    pub unread: Unread,
}

impl Common {
    /// The radius drawn at every corner (the top-left one's, until each corner is drawn on
    /// its own); None when the element leaves its kind's default.
    pub fn radius(&self) -> Option<f32> {
        self.corner_radius.as_ref().map(|c| c.top_left.get())
    }
}

fn read_element_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let id = String::deserialize(d)?;
    if id.is_empty() || ident::is_element_id(&id) {
        Ok(id)
    } else {
        Err(serde::de::Error::custom(format!("“{id}” isn't an id: use letters, digits, _ and - (at most 64)")))
    }
}

/// A condition is checked every frame: one longer than `limits::CONDITION_BYTES` isn't read.
fn read_condition<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let c = String::deserialize(d)?;
    if c.len() > limits::CONDITION_BYTES {
        return Err(serde::de::Error::custom(format!(
            "a condition is at most {} KB long",
            limits::CONDITION_BYTES >> 10
        )));
    }
    Ok(Some(c))
}

fn read_boxed_condition<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<str>>, D::Error> {
    Ok(read_condition(d)?.map(String::into_boxed_str))
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// A number that is left out when it is 0 and holds no palette name: a reference is always
/// written, so that the name isn't lost when the entry's value happens to be 0.
fn is_ref_zero(v: &Ref<f32>) -> bool {
    v.name().is_none() && v.get() == 0.0
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

impl Default for Common {
    fn default() -> Self {
        Common {
            name: String::new(),
            id: String::new(),
            pos: [0.0, 0.0],
            size: [0.0, 0.0],
            origin: [0.0, 0.0],
            z: 0.0,
            visible: true,
            opacity: Ref::new(1.0),
            rotation: 0.0,
            rotation_origin: [0.5, 0.5],
            visible_if: None,
            hidden_if: None,
            item_fit: None,
            corner_radius: None,
            item_background: None,
            item_subtext: None,
            blur: Ref::new(0.0),
            padding: None,
            fade_ms: None,
            item_caption: None,
            chips: false,
            mask: None,
            controller_badge: false,
            favorite_badge: false,
            placeholder: false,
            selected_border_width: None,
            selected_radius: None,
            selected_glow: None,
            uninstalled_scrim: None,
            caption_background: None,
            transitions: None,
            margin: None,
            item_elements: Vec::new(),
            brightness: 0.0,
            saturation: 1.0,
            shrink: false,
            action: None,
            tooltip: None,
            states: None,
            active_if: None,
            dock: None,
            cell: None,
            width: None,
            height: None,
            min: None,
            max: None,
            halign: None,
            valign: None,
            inherit_corners: None,
            extra: toml::Table::new(),
            unread: Unread::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct View {
    /// Background drawn before any element (a gradient as its average colour until views
    /// draw gradients).
    pub background: Option<Brush>,
    pub elements: Vec<Element>,
    /// The size of the screen the view was laid out on ([1920, 1080]), when it is to be scaled
    /// as one piece the way WPF's Viewbox scales Playnite's fullscreen views: one factor for
    /// both directions, centred, so texts keep the proportions of their boxes on any screen
    /// shape. Elements that span the view (backgrounds, full-width bars) extend into the
    /// spare room at the edges. None: positions and sizes stretch with the screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewbox: Option<[f32; 2]>,
    /// The view's variables and their values as it opens (`{var.<name>}`; desktop parts set
    /// them with actions).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, VarValue>,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(View, ["elements"] => |v: &mut View, _, raw| lenient::set_elements(&mut v.elements, raw));

impl View {
    /// The element that receives navigation: the first focusable one.
    #[cfg(test)]
    pub fn focus_index(&self) -> Option<usize> {
        self.elements.iter().position(Element::is_focusable)
    }

    /// The view's navigation rail, if it has one.
    pub fn rail_index(&self) -> Option<usize> {
        self.elements.iter().position(|e| matches!(e, Element::Rail { .. }) && e.common().visible)
    }
}

/// Per-collection tweaks. Keyed in `Theme::overrides` by a collection key ("all", "steam",
/// "platform:sony_playstation2", "tag:RPG" …); the renderer applies the one whose key matches
/// the collection's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct CollectionOverride {
    /// Element id -> replacement fields (a partial TOML table merged over the element).
    pub collections: BTreeMap<String, toml::Table>,
    pub games: BTreeMap<String, toml::Table>,
    pub details: BTreeMap<String, toml::Table>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub home: BTreeMap<String, toml::Table>,
    /// Display name for the collection.
    pub display_name: Option<String>,
    /// Kept as they are: keys of a newer Lodestar.
    #[serde(flatten)]
    pub extra: toml::Table,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(CollectionOverride);

/// Merge `patch` over `base` recursively (tables merge, everything else replaces).
pub fn merge_table(base: &mut toml::Table, patch: &toml::Table) {
    for (k, v) in patch {
        match (base.get_mut(k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(p)) => merge_table(b, p),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// A theme's own pictures for one collection, replacing Lodestar's console artwork in the
/// `{collection.art.*}` / `{game.consoleart.*}` bindings. Keyed in `ThemeFile::collection_art`
/// by the collection key ("all", "favorites", "recent", "installed", "controller", "pc", a store
/// key like "steam", "platform:sony_playstation2", "coll:<id>", "tag:RPG") or by the bare
/// platform id ("sony_playstation2"); the collection key is tried first. Each value is a file of
/// the theme's folder (`Theme::own_art` finds them); a picture left out, missing or outside the
/// folder keeps Lodestar's. A value with a binding in it is left out too, `{theme.user_dir}/…`
/// with a note that a later version shows it.
///
/// ```toml
/// [collection_art.sony_playstation2]
/// card = "images/ps2-card.png"
/// hero = "images/ps2-wide.jpg"
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct CollectionArt {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Kept as they are: keys of a newer Lodestar.
    #[serde(flatten)]
    pub extra: toml::Table,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(CollectionArt);

impl CollectionArt {
    /// The picture for `kind` ("card", "hero", "mark", "device"), if this theme sets one.
    pub fn get(&self, kind: &str) -> Option<&str> {
        match kind {
            "card" => self.card.as_deref(),
            "hero" => self.hero.as_deref(),
            "mark" => self.mark.as_deref(),
            "device" => self.device.as_deref(),
            _ => None,
        }
        .map(str::trim)
        .filter(|s| !s.is_empty())
    }
}

fn is_default_desktop(d: &DesktopStyle) -> bool {
    *d == DesktopStyle::default()
}

/// "16:10" → 1.6, "5:3_vertical" → 0.6 (aspect ratio names).
pub fn aspect_ratio(name: &str) -> Option<f32> {
    let core = name.split('_').next().unwrap_or(name);
    let (w, h) = core.split_once(':')?;
    let r = w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?;
    let r = if name.contains("vertical") { 1.0 / r } else { r };
    (r.is_finite() && r > 0.1 && r < 10.0).then_some(r)
}

/// A whole theme as stored in `theme.toml`. Read by load.rs, written by write.rs.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(remote = "Self")]
pub struct ThemeFile {
    pub theme: ThemeMeta,
    pub palette: Palette,
    pub fonts: Fonts,
    pub collections: View,
    pub games: View,
    pub details: Option<View>,
    /// Optional start page (see `ViewKind::Home`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<View>,
    pub overrides: BTreeMap<String, CollectionOverride>,
    /// Named variants: name -> per-view element overrides like CollectionOverride.
    pub variants: BTreeMap<String, CollectionOverride>,
    /// Layouts for other screen shapes ("16:10", "4:3" …), applied after
    /// the variant when the screen is closer to that shape than to `theme.aspect`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub aspects: BTreeMap<String, CollectionOverride>,
    /// Desktop-mode extras (ambient background).
    #[serde(skip_serializing_if = "is_default_desktop")]
    pub desktop: DesktopStyle,
    /// Navigation sounds: sound name ("scroll", "collection_browse", "jump", "select", "back",
    /// "favorite", "launch") → theme file. Played only when the user turns
    /// navigation sounds on.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, String>,
    /// Background music: theme files or folders (played only when the user turns music on).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub music: Vec<String>,
    /// Colour schemes the player can choose from (controller Settings → Visuals → Theme
    /// colours; desktop Settings → Appearance), see model/schemes.rs.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub color_schemes: BTreeMap<String, ColorScheme>,
    /// The theme's own pictures per collection (see `CollectionArt`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub collection_art: BTreeMap<String, CollectionArt>,
    /// What the theme calls the game's background (`{game.backdrop}`), see model/backdrop.rs.
    #[serde(skip_serializing_if = "Backdrop::is_empty")]
    pub backdrop: Backdrop,
    /// Top-level values that couldn't be read: a whole section by its name, or one entry of a
    /// map section (`[sounds]`, `[collection_art]` …) as `<section>.<entry>`.
    #[serde(skip)]
    pub unread: Unread,
}

impl ThemeFile {
    /// A controller screen's view, or a desktop part's when the theme has one it can use.
    pub fn view_ref(&self, view: ViewRef) -> Option<&View> {
        match view {
            ViewRef::Controller(kind) => self.view(kind),
            ViewRef::Desktop(part) => self.desktop.views.get(part),
        }
    }

    pub fn view(&self, kind: ViewKind) -> Option<&View> {
        match kind {
            ViewKind::Collections => Some(&self.collections),
            ViewKind::Games => Some(&self.games),
            ViewKind::Details => self.details.as_ref(),
            ViewKind::Home => self.home.as_ref(),
        }
    }

    /// Some picture of the theme plays the game's own video (`video:{art.video}`): Edit Game
    /// Details says whether a game's video shows in this theme.
    pub fn plays_game_videos(&self) -> bool {
        let mut yes = false;
        self.each_element(&mut |_, e| {
            if let Element::Image { path, .. } = e
                && path.videos().any(|v| v.contains("{art.video}"))
            {
                yes = true;
            }
        });
        yes
    }

    /// Some sharp picture of the theme shows the game's background, so it can play the game's
    /// video there: a blurred one shows it as pictures only.
    pub fn plays_backdrop_video(&self) -> bool {
        let mut yes = false;
        self.each_element(&mut |_, e| {
            if let Element::Image { path, common, .. } = e
                && common.blur.get() <= 0.0
                && path.0.iter().any(|p| p == BACKDROP)
            {
                yes = true;
            }
        });
        yes
    }

    /// Some picture of the theme shows the game's background as `[backdrop]` names it
    /// (`{game.backdrop}`), so the player's "Game background" changes what it shows.
    pub fn shows_backdrop(&self) -> bool {
        let mut yes = false;
        self.each_element(&mut |_, e| {
            if let Element::Image { path, .. } = e
                && path.0.iter().any(|p| p == BACKDROP)
            {
                yes = true;
            }
        });
        yes
    }

    /// The `aspects` layout that suits a screen of `screen` (width / height) best; None when
    /// the theme's own shape does.
    pub fn aspect_key(&self, screen: f32) -> Option<&str> {
        if self.aspects.is_empty() || !(screen.is_finite() && screen > 0.0) {
            return None;
        }
        let dist = |r: f32| (r.ln() - screen.ln()).abs();
        let own = if self.theme.aspect > 0.0 { self.theme.aspect } else { 16.0 / 9.0 };
        let mut best: (f32, Option<&str>) = (dist(own), None);
        for k in self.aspects.keys() {
            if let Some(r) = aspect_ratio(k) {
                let d = dist(r);
                if d + 1e-4 < best.0 {
                    best = (d, Some(k.as_str()));
                }
            }
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_plays_game_videos_only_when_a_picture_asks_for_them() {
        let with =
            |path: &str| ThemeFile::parse(&format!("[[details.elements]]\ntype = \"image\"\npath = {path}\n")).unwrap();
        assert!(with(r#"["video:{art.video}", "{art.hero}"]"#).plays_game_videos());
        assert!(!with(r#"["video:intro.mp4", "{art.hero}"]"#).plays_game_videos());
        assert!(!with(r#"["{art.hero}"]"#).plays_game_videos());
        assert!(with(r#"["video:videos/default.mp4", "video:{art.video}"]"#).plays_game_videos());
        // None of Lodestar's own themes does: nothing changes for anyone who adds no video.
        for (key, t) in crate::theme::builtin::all() {
            assert!(!t.plays_game_videos(), "{key}");
        }
    }

    #[test]
    fn a_video_waits_fades_and_plays_as_the_theme_says_and_writes_nothing_unset() {
        let text = "[[details.elements]]\ntype = \"image\"\npath = [\"video:{art.video}\", \"{art.hero}\"]\n";
        let t = ThemeFile::parse(&format!("{text}video_delay = 1.5\nvideo_fade = 1\nvideo_plays = 2\n")).unwrap();
        let Element::Image { video_delay, video_fade, video_plays, .. } = &t.details.as_ref().unwrap().elements[0]
        else {
            panic!()
        };
        assert_eq!((*video_delay, *video_fade, *video_plays), (1.5, 1.0, 2), "a whole number of seconds reads too");
        let written = t.to_theme_toml(None).unwrap();
        assert!(written.contains("video_delay = 1.5") && written.contains("video_plays = 2"), "{written}");
        // A theme that sets none of them writes none of them.
        let plain = ThemeFile::parse(text).unwrap().to_theme_toml(None).unwrap();
        assert!(!plain.contains("video_"), "{plain}");
    }

    #[test]
    fn colours() {
        assert_eq!(Color::parse("ff0000"), Some(Color([255, 0, 0, 255])));
        assert_eq!(Color::parse("#00ff0080"), Some(Color([0, 255, 0, 128])));
        assert_eq!(Color::parse("#fff"), Some(Color::WHITE));
        assert_eq!(Color::parse("nope"), None);
    }

    #[test]
    fn toml_roundtrip() {
        let src = r##"
[theme]
name = "T"
[palette]
accent = "#ff8800"
[games]
background = "#000000"
[[games.elements]]
type = "image"
name = "bg"
path = "{art.hero}"
pos = [0.0, 0.0]
size = [1.0, 1.0]
fit = "cover"
[[games.elements]]
type = "grid"
name = "list"
pos = [0.05, 0.2]
size = [0.9, 0.7]
columns = 5
item_image = "{art.cover}"
[[games.elements]]
type = "text"
name = "title"
text = "{game.name}"
style = { font_size = 0.05, align = "center" }
[overrides.steam.games.bg]
path = "steam-bg.jpg"
"##;
        let t = ThemeFile::parse(src).unwrap();
        assert_eq!(t.games.elements.len(), 3);
        assert_eq!(t.games.focus_index(), Some(1));
        assert_eq!(t.palette.accent, Color([255, 136, 0, 255]));
        let again = ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap();
        assert_eq!(t, again);
    }
}
