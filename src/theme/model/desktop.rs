//! The desktop window's theme parts, under `[desktop]`: where its regions go
//! (`[desktop.frame]`) and how its controls look (`[desktop.controls]`). Everything is
//! optional; a region the theme says nothing about is drawn by Lodestar as it always was.

use super::{Brush, Color, Unread};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use toml::Table;

/// `[desktop.frame]`: where the window's regions are. A region left out is where Lodestar
/// puts it; sizes are in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct DesktopFrame {
    /// The icon strip (absent: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topbar: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer: Option<Region>,
    /// The filter panel, opened by its toggle (absent: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<Region>,
    /// The details view's game list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<Region>,
    /// The game panel beside the grid and the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Region>,
    /// The grid view's row with the cover size and the counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_row: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separators: Option<Separators>,
    /// Room around the whole content, with its own corners and border.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inset: Option<Inset>,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(DesktopFrame);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// One region of the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Region {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// Across the side it sits on (a bar's height).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Drawn over the content (art and lists run under it) instead of beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Separators {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inset {
    /// [left, top, right, bottom].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Color>,
}

/// `[desktop.controls]`: how each kind of control looks, by its name (`button`, `play`,
/// `play_menu`, `field`, `combo`, `check`, `slider`, `tab`, `list_item`, `scrollbar`, `menu`,
/// `tooltip`, `strip_item`, `bar_item`). A control left out looks as Lodestar draws it.
pub type ControlLooks = BTreeMap<String, ControlLook>;

/// The look of one kind of control. Every key is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct ControlLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// [x, y] inside the control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    /// Between the parts of a split control (0: joined).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    /// Show the control's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<bool>,
    /// Where a selected list item's marker sits (`left`, `right`, `top`, `bottom`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<StateLook>,
    /// A scroll bar's thumb and track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb_hover: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Color>,
    /// Kept as they are: keys of a newer Lodestar.
    #[serde(flatten)]
    pub extra: Table,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(ControlLook);

/// A control in one state; what is left out is the normal state's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StateLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Brush>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<Color>,
}

#[cfg(test)]
mod tests;
