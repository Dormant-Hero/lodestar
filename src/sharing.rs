//! Sharing between the player's own PCs on their home network.
//!
//! * `identity`: this Lodestar's own key, and how a key is written.
//! * `link`: an encrypted connection to another Lodestar (TLS 1.3 with both keys checked).
//! * `wire`: the messages on it, each with its length and a limit.
//!
//! Off until the player switches it on. Nothing here makes cryptography of its own: the
//! connection is rustls'.

// (Until the app uses it.)
#![allow(dead_code)]

pub mod identity;
pub mod link;
pub mod wire;
