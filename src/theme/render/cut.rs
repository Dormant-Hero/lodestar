//! Where a desktop part is cut off: the limits that keep a theme from freezing the window, and
//! the element the drawing stopped at. The creator tells the theme's author; players see only
//! that the rest isn't there. One of the limits, `Ahead`, leaves nothing out.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// A box is repeated for the first items of its list only (`boxes::COPIES`).
    Copies,
    /// The part lays out no more elements (`boxes::NODES`).
    Elements,
    /// It reads no more texts, lists and conditions (`reading::READING`).
    Reading,
    /// The window's parts together draw no more letters of new sizes (`letters::LETTERS`).
    Letters,
    /// This control of Lodestar's has a slot in view already, so another slot for it stays empty.
    Control(&'static str),
    /// It draws no more looks from states (`states::LOOKS`).
    Looks,
    /// It makes no more looks for the pointer before they are needed (`states::AHEAD`).
    Ahead,
    /// Its tiles, list rows or group headers read no more in this frame (`reading::TILES`).
    Tiles,
}

/// The first place in a frame where `part` passed `limit`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub part: DeskPart,
    pub limit: Limit,
    /// The element: its kind, and its id (empty: it has none).
    pub kind: &'static str,
    pub id: String,
}

impl Output {
    pub(super) fn cut(&mut self, part: DeskPart, limit: Limit, kind: &'static str, id: &str) {
        if !self.cuts.iter().any(|c| (c.part, c.limit) == (part, limit)) {
            self.cuts.push(Cut { part, limit, kind, id: id.to_string() });
        }
    }
}
