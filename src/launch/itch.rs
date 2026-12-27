//! A Windows game installed with the itch app, started with Proton without that app (`scan::itch`): what may have
//! changed since the scan wrote its command.

use super::Host;
use super::action::cached_protons;
use crate::addgame::{ProtonVersion, proton_for_prefix};
use crate::model::{Game, ItchProton, LaunchSpec};
use anyhow::bail;
use std::path::{Path, PathBuf};

/// `spec`, `game`'s command, as it can run now.
pub(super) fn with_proton(
    game: &Game,
    spec: &LaunchSpec,
    host: &Host,
    notes: &mut Vec<String>,
) -> anyhow::Result<LaunchSpec> {
    let runs = ItchProton::of(spec);
    if !runs.program.as_deref().is_some_and(Path::is_file) {
        bail!("Lodestar can't find the game's program. Choose it in Edit → Installation, or pick the itch app there.");
    }
    let home = host.home.clone().unwrap_or_else(|| PathBuf::from("/"));
    let build = build(&runs, game.edits.itch.proton.is_some(), || cached_protons(&home));
    let Some(build) = build else {
        bail!("No Proton found. Install one in Steam, or GE-Proton with ProtonUp-Qt, to start this game.");
    };
    if Some(&build.path) == runs.proton.as_ref() {
        return Ok(spec.clone());
    }
    if !runs.proton.as_deref().is_some_and(there) {
        notes.push(format!("The Proton build it used is gone: it runs with {}.", build.name));
    }
    Ok(ItchProton { proton: Some(build.path), ..Default::default() }.over(spec))
}

/// The Proton build for `runs`: the one the player chose, else the one its prefix last ran with, so that a new
/// build never changes a game that works; another one only when that is gone.
fn build(runs: &ItchProton, chosen: bool, all: impl FnOnce() -> Vec<ProtonVersion>) -> Option<ProtonVersion> {
    let now = runs.proton.as_deref().filter(|p| there(p));
    let started = runs.prefix.as_deref().filter(|p| p.join("config_info").is_file());
    let keep = |p: &Path| ProtonVersion {
        name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        path: p.to_path_buf(),
    };
    match (now, started) {
        (Some(p), _) if chosen => Some(keep(p)),
        (Some(p), None) => Some(keep(p)),
        (now, _) => {
            let all = all();
            let found = proton_for_prefix(runs.prefix.as_deref().unwrap_or(Path::new("")), &all).cloned();
            found.or_else(|| now.map(keep))
        }
    }
}

fn there(proton: &Path) -> bool {
    proton.join("proton").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_game_keeps_the_build_it_ran_with_and_gets_another_when_that_is_gone() {
        let t = tempfile::tempdir().unwrap();
        let at = |p: &str| t.path().join(p);
        let version = |n: &str| {
            fs::create_dir_all(at(n)).unwrap();
            fs::write(at(n).join("proton"), "").unwrap();
            ProtonVersion { name: n.into(), path: at(n) }
        };
        let (new, old) = (version("new"), version("old"));
        let all = || vec![new.clone(), old.clone()];
        let runs =
            |proton: &str| ItchProton { proton: Some(at(proton)), prefix: Some(at("pfx")), ..Default::default() };
        let path = |r: &ItchProton, chosen| build(r, chosen, all).map(|b| b.path);
        assert_eq!(path(&runs("new"), false), Some(at("new")), "never started: the newest, as scanned");
        assert_eq!(path(&runs("gone"), false), Some(at("new")));
        fs::create_dir_all(at("pfx")).unwrap();
        fs::write(at("pfx/config_info"), format!("GE\n{}/files/share/fonts/\n", at("old").display())).unwrap();
        assert_eq!(path(&runs("new"), false), Some(at("old")), "the one it ran with");
        assert_eq!(path(&runs("new"), true), Some(at("new")), "chosen by hand");
        assert_eq!(path(&runs("gone"), true), Some(at("old")));
        assert!(build(&runs("gone"), false, Vec::new).is_none());
    }

    #[test]
    fn a_program_that_is_gone_is_said_not_started() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("a.exe");
        let proton = t.path().join("proton-one");
        fs::create_dir_all(&proton).unwrap();
        fs::write(proton.join("proton"), "").unwrap();
        let version = ProtonVersion { name: "one".into(), path: proton };
        let spec =
            crate::addgame::windows_launch_with(&exe, &version, &t.path().join("p"), Some("umu-run".into()), t.path());
        let host =
            Host { steam: super::super::SteamCmd::Native, home: Some(t.path().into()), vars: Default::default() };
        let g = Game::blank("Made-up Valley");
        let mut notes = vec![];
        assert!(with_proton(&g, &spec, &host, &mut notes).is_err());
        fs::write(&exe, "MZ").unwrap();
        assert_eq!(with_proton(&g, &spec, &host, &mut notes).unwrap(), spec);
        assert!(notes.is_empty());
    }
}
