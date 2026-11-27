//! How text looks: `TextStyle`, held by every element that draws text. (Re-exported from
//! model.rs.)

use super::lenient::lenient_section;
use super::{Align, Color, Unread, VAlign};
use serde::{Deserialize, Serialize};

/// Text styling shared by text-bearing elements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct TextStyle {
    /// Font name from `[fonts]` or a relative font path. None = theme regular font.
    pub font: Option<String>,
    /// Fraction of screen height.
    pub font_size: f32,
    pub color: Color,
    pub align: Align,
    pub valign: VAlign,
    pub uppercase: bool,
    /// Line height multiplier.
    pub line_spacing: f32,
    /// Letter spacing in fractions of the font size.
    pub letter_spacing: f32,
    /// Soft drop shadow behind the glyphs (legibility over artwork).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Color>,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(TextStyle);

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font: None,
            font_size: 0.035,
            color: Color::WHITE,
            align: Align::Left,
            valign: VAlign::Top,
            uppercase: false,
            line_spacing: 1.2,
            letter_spacing: 0.0,
            shadow: None,
            unread: Unread::default(),
        }
    }
}
