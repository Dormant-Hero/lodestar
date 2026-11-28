//! Emulators installed by Steam (its RetroArch): found by their app's manifest in every Steam
//! root (native, Flatpak, Snap) and library, and recognised by the files in the install folder.

use super::*;
use crate::emulation::defs::SteamApp;
use crate::scan::steam::runtime::{self, Want};
use crate::scan::steam::{appinfo, compat_tools, find_roots, library_folders, tools::find_manifest};

/// Does the file start with the ELF magic (a Linux program)?
fn is_elf(p: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == *b"\x7fELF"
}

/// Does the file start with the "MZ" magic (a Windows program)?
fn is_pe(p: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 2];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == *b"MZ"
}

/// Steam's installs of `app`, one per install folder. Which version is installed is told by its
/// files (a `compatdata` folder stays behind after a switch back, so it says nothing): the Linux
/// program and its launch script, or the Windows program without the Linux one (Steam set to run
/// the app with Proton: listed, [`SteamRun::WindowsBuild`]). An install whose files aren't all
/// there (an update or a download in progress) is left out.
pub(super) fn installs(ctx: &crate::scan::ScanContext, app: &SteamApp) -> Vec<InstallKind> {
    let mut out: Vec<InstallKind> = vec![];
    for root in find_roots(ctx) {
        let Some(manifest) = find_manifest(&root.path, app.appid) else { continue };
        let Some(install) = manifest.install_path() else { continue };
        let exe = install.join(app.linux_exe);
        let (path, run) = if is_elf(&exe) && install.join(app.script).is_file() {
            (exe, runtime(&root.path, app, &manifest.beta_key))
        } else if !is_elf(&exe) && is_pe(&install.join(app.windows_exe)) {
            (install.join(app.windows_exe), SteamRun::WindowsBuild)
        } else {
            log::debug!("emulation: Steam app {} at {} isn't complete; skipped", app.appid, install.display());
            continue;
        };
        let kind = InstallKind::Steam { path, appid: app.appid, root: root.path.clone(), run };
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    out
}

/// The runtime Steam starts `app` in on the installed `branch` (see [`runtime::resolve`]).
fn runtime(root: &Path, app: &SteamApp, branch: &str) -> SteamRun {
    let wanted: std::collections::HashSet<u32> = [app.appid].into();
    let mappings = match appinfo::read_root(root, &wanted) {
        Ok(mut infos) => infos.remove(&app.appid).map(|i| i.app_mappings).unwrap_or_default(),
        Err(e) => {
            log::info!("emulation: Steam's app cache: {e:#}; {} for app {}", app.default_tool, app.appid);
            vec![]
        }
    };
    // Only the app's own entry: key 0 is the default for Windows games.
    let user = compat_tools(root).remove(&app.appid);
    let want = Want { branch, mappings: &mappings, user: user.as_deref(), default_tool: app.default_tool };
    runtime::resolve(root, &want).unwrap_or_else(|why| {
        log::warn!("emulation: Steam app {} {}", app.appid, why.describe());
        SteamRun::Unusable(why)
    })
}

/// Steam's installs of every built-in emulator Steam sells.
pub(super) fn all_installs(ctx: &crate::scan::ScanContext) -> Vec<InstallKind> {
    defs::all().iter().filter_map(|d| d.steam.as_ref()).flat_map(|app| installs(ctx, app)).collect()
}

/// Modification times of what Steam detection depends on: each Steam root's `config/config.vdf`
/// (the user's runtime choice; only its time is looked at here), each library's `steamapps`
/// (manifests of apps and runtimes come and go there), and each Steam install of `found` and its
/// `cores` (an update or a switch to the Windows version swaps files there).
pub(super) fn signature(ctx: &crate::scan::ScanContext, found: &[Emulator]) -> Vec<Option<SystemTime>> {
    let mut paths: Vec<PathBuf> = vec![];
    for root in find_roots(ctx) {
        paths.push(root.path.join("config/config.vdf"));
        paths.extend(library_folders(&root.path).into_iter().map(|l| l.join("steamapps")));
    }
    for e in found {
        if let InstallKind::Steam { path, .. } = &e.kind
            && let Some(dir) = path.parent()
        {
            paths.push(dir.to_path_buf());
            paths.push(dir.join("cores"));
        }
    }
    paths.iter().map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).collect()
}
