//! Boxes: elements that lay out their children (`box`, `scroll`), and the keys that place an
//! element inside one. Sizes are in the view's unit: points in desktop views.

use super::{Brush, Color, Direction, Ref, Shadow, Sides};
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

/// What a size says (`Length::size`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size<'a> {
    Points(f32),
    /// As big as its content.
    Auto,
    /// This many shares of the room left (`"*"` is one).
    Share(f32),
    /// The `[palette]` number of this name.
    Named(&'a str),
    /// A `{ui.…}` binding, whole: what it resolves to is read as a size in its turn.
    Setting(&'a str),
}

impl Length {
    /// What the size says; None for one Lodestar can't read (a negative or infinite number,
    /// `"3x"`, a binding that isn't one whole `{ui.…}`), which is laid out as if it weren't set.
    pub fn size(&self) -> Option<Size<'_>> {
        match self {
            Length::Fixed(v) => (v.is_finite() && *v >= 0.0).then_some(Size::Points(*v)),
            Length::Word(w) => Size::read(w),
        }
    }
}

impl<'a> Size<'a> {
    /// A size word, as `Length::size` reads it.
    pub fn read(word: &'a str) -> Option<Size<'a>> {
        let w = word.trim();
        if w == "auto" {
            return Some(Size::Auto);
        }
        if let Some(n) = w.strip_suffix('*') {
            let share = if n.is_empty() { 1.0 } else { n.parse::<f32>().ok()? };
            return (share.is_finite() && share > 0.0).then_some(Size::Share(share));
        }
        if let Some(name) = w.strip_prefix('@') {
            return (!name.is_empty()).then_some(Size::Named(name));
        }
        let inner = w.strip_prefix("{ui.")?.strip_suffix('}')?;
        (!inner.is_empty() && !inner.contains(['{', '}'])).then_some(Size::Setting(w))
    }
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
    pub gap: Option<Ref<f32>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "super::lenient::opt_brush")]
    pub background: Option<Brush>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Ref<Color>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<Sides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Box<Shadow>>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn word(w: &str) -> Option<Size<'_>> {
        Size::read(w)
    }

    #[test]
    fn size_words_read_only_what_they_can_mean() {
        assert_eq!(word("auto"), Some(Size::Auto));
        assert_eq!(word(" * "), Some(Size::Share(1.0)));
        assert_eq!(word("2.5*"), Some(Size::Share(2.5)));
        assert_eq!(word("@gap"), Some(Size::Named("gap")));
        assert_eq!(word("{ui.cover_width}"), Some(Size::Setting("{ui.cover_width}")));
        for unreadable in ["3x", "", "0*", "-1*", "inf*", "NaN*", "@", "{game.playtime}", "{ui.}", "{ui.a}{ui.b}", "12"]
        {
            assert_eq!(word(unreadable), None, "{unreadable}");
        }
        assert_eq!(Length::Fixed(12.5).size(), Some(Size::Points(12.5)));
        for bad in [-1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(Length::Fixed(bad).size(), None, "{bad}");
        }
    }
}
