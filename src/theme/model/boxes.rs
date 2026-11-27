//! Boxes: elements that lay out their children (`box`, `scroll`), and the keys that place an
//! element inside one. Sizes are in the view's unit: points in desktop views.

use super::{Brush, Color, Corners, Direction, Sides};
use serde::{Deserialize, Serialize};

/// How a box lays out its children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxLayout {
    /// Pinned to the box's edges (`dock`), the last child filling the rest.
    Dock,
    /// Rows and columns (`row_sizes`, `column_sizes`, each child's `cell`).
    Grid,
    /// One line, along `direction`.
    #[default]
    Stack,
    /// Lines that wrap.
    Wrap,
    /// Free positions (each child's `pos` and `size`, from the box's content edge).
    Canvas,
    /// On top of each other.
    Overlay,
    /// One child, scaled to fit.
    Viewbox,
}

/// A size: a number, or `"auto"` (as big as its content), `"*"` / `"2*"` (a share of the
/// rest), `"@name"` (a palette number) or a `{ui.…}` binding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Length {
    Fixed(f32),
    Word(String),
}

/// A row or column of a grid box: a size, or a size with limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Track {
    Size(Length),
    Limited(LimitedTrack),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitedTrack {
    pub size: Length,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    /// Grids of the view with the same share name line this track up (the widest wins).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
}

/// A shadow behind a box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    pub color: Color,
    #[serde(default)]
    pub blur: f32,
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default)]
    pub spread: f32,
}

/// The keys of a `box` (and of a `scroll`, which is a box whose content scrolls).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoxKeys {
    pub layout: BoxLayout,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub row_sizes: Vec<Track>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub column_sizes: Vec<Track>,
    /// `stack` and `wrap`: the line's direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Brush>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<Corners>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<Sides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// Children are cut at the box's edge.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// A list binding: the children are laid out once per item, `{each}` being the item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    /// A binding giving child ids: those children first, in that order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    /// Takes the focus while it shows (a dialog drawn by the theme).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub modal: bool,
}

/// Which edge of its box a child is pinned to (`layout = "dock"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dock {
    Top,
    Bottom,
    Left,
    Right,
    Fill,
}

/// Where an element's box sits across its cell. (A text's `style.align` places the text inside
/// that box; this places the box.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HPlace {
    Left,
    Center,
    Right,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VPlace {
    Top,
    Center,
    Bottom,
    Stretch,
}

/// What clicking an element does: one action, or several run in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Action {
    One(String),
    Many(Vec<String>),
}

/// The tip shown when the pointer rests on an element: text, or a tooltip view of the theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Tooltip {
    Text(String),
    View { view: String },
}
