//! Numbers as the panel shows them. A theme stores a length as a share of the screen (across
//! the screen, a share of its width; every other length, a share of its height) or, in the
//! desktop window's parts, in points. The panel shows a share in pixels at the preview's
//! screen size, or as the share itself, whichever the author picked; only the share is ever
//! written.

use super::super::fields::{Axis, Parent, Unit};
use super::super::geom::tidy;

/// The screen height a theme is laid out for: a share of the height times this is a pixel.
pub const SCREEN_HEIGHT: f32 = 1080.0;

/// What a length is measured against where the element sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Base {
    /// The screen, in pixels.
    Screen { width: f32, height: f32 },
    /// The desktop window: lengths are points already.
    Points,
    /// A box or a scroll box, whose size the creator doesn't work out yet.
    Box,
    /// A list's item, likewise.
    Item,
}

impl Base {
    /// For an element in `parent`, in a desktop part or on a screen `ratio` wide for its height.
    pub fn new(parent: Parent, desktop: bool, ratio: f32) -> Base {
        match parent {
            _ if desktop => Base::Points,
            Parent::Box => Base::Box,
            Parent::Item => Base::Item,
            Parent::Screen | Parent::Stack => Base::Screen { width: SCREEN_HEIGHT * ratio, height: SCREEN_HEIGHT },
        }
    }
}

/// How lengths read: in pixels, or as the shares the file holds. One choice for the whole
/// creator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reading {
    #[default]
    Pixels,
    #[cfg_attr(not(test), expect(dead_code, reason = "the reading can't be switched to shares yet"))]
    Shares,
}

/// How one number reads on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    /// What the stored number is multiplied by to be shown.
    factor: f32,
    /// The word after it ("px", "%", "pt").
    pub unit: &'static str,
    /// Its button flips between pixels and shares.
    pub flips: bool,
    /// Why it reads as it does, when that needs saying.
    pub why: Option<&'static str>,
}

const NOT_YET: &str = "Pixels for this need the size of the box it sits in, which the creator works out in a \
                       later version.";
const NOT_YET_ITEM: &str = "Pixels for this need the size of the item it is drawn over, which the creator works out \
                            in a later version.";

impl Scale {
    /// A number of `unit` (a `Unit::Each`'s entries one by one) for an element measured
    /// against `base`, read as `reading`.
    pub fn of(unit: Unit, base: Base, reading: Reading) -> Scale {
        let plain = |factor: f32, unit: &'static str| Scale { factor, unit, flips: false, why: None };
        let Unit::Length(axis) = unit else {
            return match unit {
                Unit::Fraction => plain(100.0, "%"),
                Unit::Factor => plain(1.0, "×"),
                Unit::FontSizes => plain(1.0, "× text"),
                Unit::Degrees => plain(1.0, "°"),
                Unit::Ms => plain(1.0, "ms"),
                Unit::Length(_) | Unit::Each(_) | Unit::None => plain(1.0, ""),
            };
        };
        match (base, reading) {
            (Base::Points, _) => plain(1.0, "pt"),
            (Base::Box, _) => Scale { why: Some(NOT_YET), ..plain(100.0, "% of box") },
            (Base::Item, _) => Scale { why: Some(NOT_YET_ITEM), ..plain(100.0, "% of item") },
            (Base::Screen { .. }, Reading::Shares) => Scale { flips: true, ..plain(100.0, "%") },
            (Base::Screen { width, height }, Reading::Pixels) => {
                let factor = if axis == Axis::X { width } else { height };
                Scale { flips: true, ..plain(factor, "px") }
            }
        }
    }

    /// The stored number as it is shown.
    pub fn shown(&self, stored: f32) -> f32 {
        stored * self.factor
    }

    /// The number to store for one typed as shown: a share, tidied, never a pixel count.
    pub fn stored(&self, shown: f32) -> f32 {
        tidy(shown / self.factor)
    }
}

#[cfg(test)]
mod tests;
