//! Emulators installed by Steam (its RetroArch): found by their app's manifest in every Steam
//! root (native, Flatpak, Snap) and library, and recognised by the files in the install folder.

use super::*;
use crate::emulation::defs::SteamApp;
use crate::scan::steam::{find_roots, tools::find_manifest};

/// Does the file start with the ELF magic (a Linux program)?
fn is_elf(p: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == *b"\x7fELF"
}

/// Steam's installs of `app`, one per install folder. An install whose files aren't all there
/// (an update or a download in progress) is left out.
pub(super) fn installs(ctx: &crate::scan::ScanContext, app: &SteamApp) -> Vec<InstallKind> {
    let mut out: Vec<InstallKind> = vec![];
    for root in find_roots(ctx) {
        let Some(install) = find_manifest(&root.path, app.appid).and_then(|m| m.install_path()) else { continue };
        let exe = install.join(app.linux_exe);
        if !(is_elf(&exe) && install.join(app.script).is_file()) {
            log::debug!("emulation: Steam app {} at {} isn't complete; skipped", app.appid, install.display());
            continue;
        }
        let kind = InstallKind::Steam { path: exe, appid: app.appid };
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    out
}

/// Steam's installs of every built-in emulator Steam sells.
pub(super) fn all_installs(ctx: &crate::scan::ScanContext) -> Vec<InstallKind> {
    defs::all().iter().filter_map(|d| d.steam.as_ref()).flat_map(|app| installs(ctx, app)).collect()
}
