//! How much a desktop part reads while it is laid out and drawn. A theme decides how often a
//! game's values are read (texts and conditions in thousands of repeated copies, lists read for
//! each of them), so each pass over a part (`boxes.rs`) has an allowance, and what is past it
//! isn't drawn. Everything a pass reads goes through a `Binder`, which carries what is left.
//! What takes more drawing than an element's one shape is counted there too.

use super::*;
use std::cell::Cell;

/// What a pass may read, about a byte each: far more than a part made to be looked at reads.
pub(super) const READING: usize = 4_000_000;
/// What the tiles, list rows or group headers drawn in one frame may read together: enough for
/// a 4K window full of the smallest covers, at the smallest interface size, whose tiles have
/// some 30 elements each.
pub(super) const TILES: usize = 16_000_000;
/// What showing an element's tip, or writing its actions when it is clicked, may read.
pub(super) const TIP: usize = READING / 8;

/// What reading each thing costs, by the time it takes: a value written, an item of a list
/// passed over, a pill, badge or star, a link, and an element on top of its texts.
pub(super) const VALUE: usize = 48;
pub(super) const ITEM: usize = 16;
pub(super) const PILL: usize = 256;
/// One of the game's links, which are put together each time they are read.
pub(super) const LINK: usize = 256;
pub(super) const ELEMENT: usize = 64;
/// A corner of a gradient's or a tiled picture's mesh.
pub(super) const VERTEX: usize = 8;
/// A byte of a text to show, which is measured and drawn too.
pub(super) const SHOWN: usize = 16;
/// The bytes of text a part may show at most, when it reads nothing else.
pub const TEXT_SHOWN: usize = READING / SHOWN;

/// What is left of an allowance.
#[derive(Debug, Default)]
pub struct Reading(Cell<usize>);

impl Reading {
    pub(super) fn new(allowance: usize) -> Reading {
        Reading(Cell::new(allowance))
    }

    pub(super) fn refill(&self, allowance: usize) {
        self.0.set(allowance);
    }

    pub(super) fn left(&self) -> usize {
        self.0.get()
    }
}

impl<'a> Binder<'a> {
    /// This binder reading from `reading`.
    pub(super) fn reading_from<'c>(&self, reading: &'c Reading) -> Binder<'c>
    where
        'a: 'c,
    {
        let desk = DeskValues { reading: Some(reading), ..self.desk.unwrap_or_default() };
        Binder { desk: Some(desk), ..*self }
    }

    /// Take `cost` from what may still be read.
    pub(super) fn charge(&self, cost: usize) {
        #[cfg(test)]
        CHARGED.with(|n| n.set(n.get() + cost));
        if let Some(Reading(left)) = self.desk.and_then(|d| d.reading) {
            left.set(left.get().saturating_sub(cost));
        }
    }

    /// The pass stops here: nothing more may be read, so values come out empty from here on, or a
    /// text's letters don't fit (letters.rs).
    pub(super) fn read_out(&self) -> bool {
        self.desk.and_then(|d| d.reading).is_some_and(|r| r.left() == 0) || self.letters_over()
    }

    /// The limit the pass stops at, `reading` when it has read all it may.
    pub(super) fn stopped_by(&self, reading: Limit) -> Option<Limit> {
        self.read_out().then(|| if self.letters_over() { Limit::Letters } else { reading })
    }

    fn letters_over(&self) -> bool {
        self.desk.and_then(|d| d.letters).is_some_and(|l| l.over.get())
    }
}

#[cfg(test)]
thread_local! {
    /// What this thread has read, whatever it might (tests only).
    pub(super) static CHARGED: Cell<usize> = const { Cell::new(0) };
}
