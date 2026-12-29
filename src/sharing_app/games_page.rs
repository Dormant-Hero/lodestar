//! "Games on <PC>": what is said of copying games, in the words both modes show.

use crate::emulation::{console_label, detect, platforms, registry};

/// Copies whose notes can't be read. None: there are none.
pub fn unread_line(n: usize) -> Option<String> {
    let games = if n == 1 { "a game".to_string() } else { format!("{n} games") };
    (n > 0).then(|| {
        format!(
            "Lodestar can't read its notes on {games} it was copying: they are damaged, or from a newer Lodestar. What \
             was copied is in hidden folders called .lodestar-copy-… in your ROM folders."
        )
    })
}

/// What is missing here to play a game of this console. (Looks into folders: not on the app's thread.)
pub(super) fn needs(console: &platforms::Platform) -> Option<String> {
    let reg = registry::current()?;
    let name = console_label(console);
    let plays = |e| detect::profiles(e, &reg.config).iter().any(|p| p.supports(console.id));
    if !reg.emulators.iter().any(plays) {
        return Some(format!("Needs an emulator for {name}"));
    }
    let bios = crate::emulation::bios::needs_bios(console.id)
        && !crate::emulation::bios::check(&reg, console.id).targets.iter().any(|t| t.ready);
    bios.then(|| format!("Needs a BIOS file for {name}"))
}
