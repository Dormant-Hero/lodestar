//! OptiScaler per game: an opt-in, experimental way to swap a game's own upscaler (DLSS, FSR 2+,
//! XeSS) for FSR 3.1 / FSR 4. OptiScaler (GPL-3.0, <https://github.com/optiscaler/OptiScaler>)
//! is never part of Lodestar: the one pinned release is downloaded when a player turns it on,
//! checked by its SHA-256, and unpacked in Lodestar's cache.
//!
//! * `fetch` — the pinned release and its checked download;
//! * `extract` — unpacking it (paths checked, scripts never unpacked);
//! * `detect` — the game's main program folder, its graphics library, a free DLL name,
//!   anti-cheat;
//! * `ini` — the few settings Lodestar changes in `OptiScaler.ini`;
//! * `prereq` — what FSR 4 needs (GPU, Mesa, Proton), reported, never changed.

pub mod detect;
pub mod extract;
pub mod fetch;
pub mod ini;
pub mod prereq;
