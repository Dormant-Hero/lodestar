//! Copying a game from another of the player's PCs.
//!
//! * `beneath`: a folder held open. Everything the other PC names is made and opened from there, and never leaves it.
//! * `journal`: what is remembered of a copy, so that it goes on after a cut.
//! * `list`: what the game consists of, checked before the first byte.
//! * `take`: the side it is copied to: filled beside its place, then moved there.

pub mod beneath;
pub mod journal;
pub mod list;
pub mod take;
