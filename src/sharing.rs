//! Sharing between the player's own PCs on their home network.
//!
//! * `copy`: copying a game from another PC.
//! * `entries`: which games of the paired PCs are listed in this library.
//! * `find`: finding the other PCs on the home network, and being found.
//! * `firewall`: the command that lets the other PC in.
//! * `games`: which game of the other PC is which game here.
//! * `home`: which network this PC is on, and whether it is the player's own.
//! * `identity`: this Lodestar's own key, and how a key is written.
//! * `link`: an encrypted connection to another Lodestar (TLS 1.3 with both keys checked).
//! * `in_step`: what two PCs say of their libraries, to have the same favourites, collections and the like.
//! * `lists`: the games each paired PC said it has.
//! * `service`: what runs while sharing is on: listening, calling the paired PCs, pairing.
//! * `values`: which of two PCs' changes stays.
//! * `wire`: the messages on it, each with its length and a limit.
//! * `pair`: making two PCs known to each other with a short code.
//!
//! Off until the player switches it on. Nothing here makes cryptography of its own: the
//! connection is rustls', the exchange behind the code is the `spake2` crate's, and what ties the
//! two together uses ring's HKDF and HMAC.

pub mod copy;
pub mod entries;
pub mod find;
pub mod firewall;
pub mod games;
pub mod home;
pub mod identity;
#[allow(dead_code)] // (Until the app uses it.)
pub mod in_step;
pub mod link;
pub mod lists;
pub mod pair;
pub mod service;
pub mod values;
pub mod wire;
