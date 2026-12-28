//! The ways to start a Windows game installed with the itch app: with Proton, by Lodestar itself, or by the app.
//! The first one is what "Automatic" takes: Proton, unless something speaks for the app (`ItchHeld`).

use super::program::{self, Programs};
use crate::addgame::{self, ProtonVersion};
use crate::model::{Install, ItchGame, ItchHeld, LaunchSpec, ScannedGame};
use crate::scan::ScanContext;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) struct Ways<'a> {
    ctx: &'a ScanContext,
    /// The Proton builds here, newest first, and umu: looked for at the first Windows game.
    tools: Option<(Vec<ProtonVersion>, Option<String>)>,
    /// Prefixes given to games in this scan.
    taken: HashSet<PathBuf>,
    /// The itch app being read runs every game in its sandbox.
    isolate: bool,
}

impl<'a> Ways<'a> {
    pub(super) fn new(ctx: &'a ScanContext) -> Ways<'a> {
        Ways { ctx, tools: None, taken: HashSet::new(), isolate: false }
    }

    /// The games that follow are those of the itch app with its settings in `config`.
    pub(super) fn of_app(&mut self, config: &Path) {
        self.isolate = isolates(&config.join("preferences.json"));
    }

    /// Adds the ways to start `g`, an installed Windows game whose launch is the itch app's.
    pub(super) fn add(&mut self, g: &mut ScannedGame, verdict: &serde_json::Value, settings: &str, build: String) {
        let (Some(dir), Some(by_app)) = (g.install_dir.clone(), g.launch.clone()) else { return };
        let settings: serde_json::Value = serde_json::from_str(settings).unwrap_or_default();
        let set = |k: &str| settings.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let found = program::windows(&dir, &g.name, &listed(verdict), set("launchTarget"));
        // The game's own setting in the app comes before the app's, as it does there.
        let sandbox = settings.get("sandbox").and_then(|v| v.as_bool()).unwrap_or(self.isolate) || found.sandbox;
        let (protons, umu) = self
            .tools
            .get_or_insert_with(|| (addgame::proton_versions(self.ctx), addgame::find_umu(&self.ctx.home)))
            .clone();
        let held = match &found.programs {
            _ if protons.is_empty() => Some(ItchHeld::NoProton),
            _ if !self.ctx.config.itch_proton => Some(ItchHeld::Switch),
            Programs::None => Some(ItchHeld::NoProgram),
            _ if found.key => Some(ItchHeld::Key),
            _ if sandbox => Some(ItchHeld::Sandbox),
            _ if set("commandTemplate").is_some() => Some(ItchHeld::Command),
            Programs::Several(_) => Some(ItchHeld::Several),
            Programs::One { .. } => None,
        };
        let (exe, args, programs) = match found.programs {
            // Its folder stands in until the player says which program it is (`ItchProton::program`).
            Programs::None => (dir.clone(), vec![], vec![]),
            Programs::One { path, args } => (path, args, vec![]),
            Programs::Several(all) => (all[0].clone(), vec![], all),
        };
        let app = Install {
            via: Install::ITCH.into(),
            install_dir: Some(dir.clone()),
            launch: by_app,
            size_bytes: g.size_bytes,
            itch: Some(ItchGame { held, programs, played_secs: g.playtime_secs.unwrap_or(0), build }),
        };
        g.installs = vec![app];
        // (With no build here the entry stays, so that a game the player set to Proton says what is missing.)
        let none = ProtonVersion { name: String::new(), path: PathBuf::new() };
        let proton = protons.first().unwrap_or(&none);
        let prefix = self.prefix(&g.name);
        let mut launch = addgame::windows_launch_with(&exe, proton, &prefix, umu, &self.ctx.home);
        if let LaunchSpec::Command { args: all, cwd, .. } = &mut launch {
            all.extend(args);
            if exe == dir {
                *cwd = Some(dir.clone());
            }
        }
        let own = Install {
            via: Install::PROTON.into(),
            install_dir: Some(dir),
            launch,
            size_bytes: g.size_bytes,
            itch: None,
        };
        if held.is_none() {
            g.launch = Some(own.launch.clone());
            g.installs.insert(0, own);
        } else {
            g.installs.push(own);
        }
    }

    /// A prefix of its own for the game `name`: a folder nobody uses yet. (From its first start on the game keeps
    /// the one it was started in, `ItchProton::prefix`.)
    fn prefix(&mut self, name: &str) -> PathBuf {
        let first = addgame::default_prefix_in(&self.ctx.home, name);
        let more = (1..).map(|n| {
            let mut p = first.clone().into_os_string();
            p.push(if n == 1 { " (itch)".to_string() } else { format!(" (itch {n})") });
            PathBuf::from(p)
        });
        let free = |p: &PathBuf| std::fs::symlink_metadata(p).is_err() && !self.taken.contains(p);
        let p = std::iter::once(first.clone()).chain(more).find(free).unwrap_or(first);
        self.taken.insert(p.clone());
        p
    }
}

/// The Windows programs itch found in the game's folder, by their paths there; no installers.
fn listed(verdict: &serde_json::Value) -> Vec<String> {
    let all = verdict.get("candidates").and_then(|c| c.as_array()).map(Vec::as_slice).unwrap_or_default();
    all.iter()
        .filter(|c| matches!(c.get("flavor").and_then(|f| f.as_str()), Some("windows" | "windows-script")))
        .filter(|c| c.pointer("/windowsInfo/installerType").and_then(|t| t.as_str()).is_none_or(str::is_empty))
        .filter_map(|c| c.get("path").and_then(|p| p.as_str()).map(str::to_string))
        .collect()
}

/// The app's setting "isolate apps", the only thing read from its preferences.
fn isolates(preferences: &Path) -> bool {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Preferences {
        #[serde(default)]
        isolate_apps: bool,
    }
    std::fs::read(preferences)
        .ok()
        .and_then(|t| serde_json::from_slice::<Preferences>(&t).ok())
        .is_some_and(|p| p.isolate_apps)
}

#[cfg(test)]
mod tests;
