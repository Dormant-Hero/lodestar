//! How text looks: `TextStyle`, held by every element that draws text, and what a text
//! element does with text too long for its box (`Overflow`). (Re-exported from model.rs.)

use super::lenient::lenient_section;
use super::{Align, Color, Ref, Shadow, Unread, VAlign};
use serde::{Deserialize, Deserializer, Serialize};

/// Text styling shared by text-bearing elements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct TextStyle {
    /// Font name from `[fonts]` or a relative font path. None = theme regular font.
    pub font: Option<String>,
    /// Fraction of screen height.
    pub font_size: Ref<f32>,
    pub color: Ref<Color>,
    pub align: Align,
    pub valign: VAlign,
    /// Letter case it is drawn in.
    pub case: Case,
    /// Line height multiplier.
    pub line_spacing: Ref<f32>,
    /// Letter spacing in fractions of the font size.
    pub letter_spacing: Ref<f32>,
    /// Soft drop shadow behind the glyphs (legibility over artwork). Its `blur` and `offset`
    /// are drawn by a later version.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "text_shadow")]
    pub shadow: Option<Shadow>,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(TextStyle);

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font: None,
            font_size: Ref::new(0.035),
            color: Ref::new(Color::WHITE),
            align: Align::Left,
            valign: VAlign::Top,
            case: Case::None,
            line_spacing: Ref::new(1.2),
            letter_spacing: Ref::new(0.0),
            shadow: None,
            unread: Unread::default(),
        }
    }
}

/// What a text does when it doesn't fit its box's width. A text with no width (`size[0] = 0`)
/// is one whole line whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overflow {
    /// One line, ending in "…" when cut.
    #[default]
    Ellipsis,
    /// The lines that fit (the box's height, at most `max_lines`), the last one ending in "…"
    /// when cut.
    Wrap,
    /// Every line, moving slowly upwards when they don't fit.
    Scroll,
    /// One line cut at the box's edge. Drawn as `ellipsis` until a later version.
    Clip,
    /// One line moving sideways. Drawn as `ellipsis` until a later version.
    Ticker,
}

impl Overflow {
    /// It breaks into lines (`wrap` and `scroll`).
    pub fn wraps(self) -> bool {
        matches!(self, Overflow::Wrap | Overflow::Scroll)
    }
}

/// The letter case a text is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    /// As the text has it.
    #[default]
    None,
    Upper,
    /// Drawn as `none` until a later version.
    Lower,
    /// Each word starting with a capital. Drawn as `none` until a later version.
    Title,
    /// Small letters as small capitals. Drawn as `none` until a later version.
    SmallCaps,
}

/// A text's shadow: any shadow but one with a `spread`, which only boxes and pictures have.
fn text_shadow<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Shadow>, D::Error> {
    let s = Option::<Shadow>::deserialize(d)?;
    if s.as_ref().is_some_and(|s| s.spread.is_some()) {
        return Err(serde::de::Error::custom("text has no spread: a shadow's spread is for boxes and pictures"));
    }
    Ok(s)
}

impl TextStyle {
    /// The colour of the soft shadow behind the glyphs, when there is one.
    pub fn shadow_color(&self) -> Option<Color> {
        self.shadow.as_ref().map(|s| s.color.as_ref().map_or(Shadow::TEXT_COLOR, Ref::get))
    }

    /// It is drawn in capitals.
    pub fn upper(&self) -> bool {
        self.case == Case::Upper
    }
}
