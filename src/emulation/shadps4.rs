//! shadPS4's Qt launcher and the shadPS4 versions it keeps.
//!
//! Since 0.20 shadPS4 is two programs: the emulator (`shadps4`, also called the core) and a Qt
//! launcher (`shadPS4QtLauncher`) for settings and picking games. The launcher starts a game
//! only with the core named (`-d -g <game>`), so Lodestar has to know which of the two a
//! shadPS4 program is.

mod identify;
pub use identify::is_launcher;

#[cfg(test)]
mod tests;
