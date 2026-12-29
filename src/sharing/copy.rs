//! Copying a game from another of the player's PCs.
//!
//! * `beneath`: a folder held open. Everything the other PC names is made and opened from there, and never leaves it.
//! * `edat`: which of a PS3 game's `.edat` files are data like any other, and which need a licence.
//! * `folder`: which folder a PC game is, or why that can't be told.
//! * `give`: the side it is copied from: which files may leave, and reading them.
//! * `journal`: what is remembered of a copy, so that it goes on after a cut.
//! * `list`: what the game consists of, checked before the first byte.
//! * `logins`: what may hold a login or a key, and so stays where it is.
//! * `pc`: the files of a PC game, on the side it is copied from.
//! * `run`: copying from start to end, or until something is in the way.
//! * `take`: the side it is copied to: filled beside its place, then moved there.

pub mod beneath;
pub mod edat;
#[cfg_attr(not(test), expect(dead_code, reason = "used once PC games are given"))]
pub mod folder;
pub mod give;
pub mod journal;
pub mod list;
pub mod logins;
#[cfg_attr(not(test), expect(dead_code, reason = "used once PC games are given"))]
pub mod pc;
pub mod run;
pub mod take;
