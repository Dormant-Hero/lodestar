//! A Windows game installed with the itch app, started with Proton without that app (`scan::itch`): what may have
//! changed since the scan wrote its command.

use super::Host;
use super::action::cached_protons;
use crate::addgame::{ProtonVersion, proton_for_prefix};
use crate::model::{Game, Install, ItchProton, LaunchSpec};
use anyhow::bail;
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    if runs.prefix.as_deref().is_some_and(|p| not_its_own(p, &home, game.install_dir.as_deref())) {
        bail!(NOT_ITS_OWN);
    }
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

const NOT_ITS_OWN: &str =
    "The Wine prefix set for this game is in or around the itch app's folders. Choose another in Edit → Installation.";

/// Why a game installed in `install` can't have the prefix `prefix`.
pub(crate) fn prefix_problem(prefix: &Path, install: Option<&Path>) -> Option<&'static str> {
    let home = super::host().home.as_deref()?;
    not_its_own(prefix, home, install).then_some(NOT_ITS_OWN)
}

/// Whether `prefix` is one of the itch app's folders (the Windows folder all its games share, too) or the game's
/// `install` folder, is in one, or has one in it: Proton would write there.
fn not_its_own(prefix: &Path, home: &Path, install: Option<&Path>) -> bool {
    let at = real(prefix);
    let its = [".wine", ".config/itch", ".var/app/io.itch.itch"].map(|p| home.join(p));
    its.iter().map(PathBuf::as_path).chain(install).map(real).any(|x| at.starts_with(&x) || x.starts_with(&at))
}

/// `p` with its links followed, as far as it is there.
fn real(p: &Path) -> PathBuf {
    match (std::fs::canonicalize(p), p.parent(), p.file_name()) {
        (Ok(p), ..) => p,
        (_, Some(up), Some(name)) => real(up).join(name),
        _ => p.to_path_buf(),
    }
}

/// How `game` is started with Proton now, for making its prefix before that.
pub(crate) fn command(game: &Game) -> anyhow::Result<LaunchSpec> {
    let own = game.installs.iter().find(|i| i.via == Install::PROTON).map(|i| game.edits.itch.over(&i.launch));
    let Some(own) = own else { bail!("No Proton found.") };
    with_proton(game, &own, super::host(), &mut vec![])
}

/// How long making a prefix may take: umu may have to download its runtime first.
const PREFIX_WAIT: Duration = Duration::from_secs(600);

/// Makes the prefix that `launch` runs in, as its first start would, but with no display: nothing it might want to
/// show can appear. (umu's own command for it may end with an error although the prefix is there: it goes on to
/// start a program with no name.)
pub(crate) fn make_prefix(launch: &LaunchSpec) -> Result<(), String> {
    let Some((script, env, prefix)) = prefix_script(launch) else { return Err("this game has none".into()) };
    // (Proton wants the folder there; umu makes it.)
    std::fs::create_dir_all(&prefix).map_err(|e| format!("its folder couldn't be made ({e})"))?;
    log::info!("itch: making a prefix for a game");
    let r = super::scripts::run_blocking(&script, &env, None, PREFIX_WAIT);
    match (r.error, r.timed_out, r.code) {
        (None, false, code) if code == Some(0) || complete(&prefix) => Ok(()),
        (None, true, _) => Err("making the game's own Windows folder took too long".into()),
        (e, _, code) => {
            log::warn!("itch: making the prefix failed: {code:?} {e:?} {:?}", r.first_line);
            Err("Proton couldn't make the game's own Windows folder".into())
        }
    }
}

/// Whether Wine has set up all of `prefix` (Proton's script alone keeps it in a folder below).
fn complete(prefix: &Path) -> bool {
    let set_up =
        |p: &Path| p.join("drive_c/windows").is_dir() && ["system.reg", "user.reg"].iter().all(|f| p.join(f).is_file());
    set_up(prefix) || set_up(&prefix.join("pfx"))
}

type Script = (String, Vec<(String, String)>, PathBuf);

fn prefix_script(launch: &LaunchSpec) -> Option<Script> {
    let LaunchSpec::Command { program, env, .. } = launch else { return None };
    let prefix = ItchProton::of(launch).prefix?;
    // umu's own word for it; Proton's script runs Wine's own program for that.
    let by_proton = Path::new(program).file_name().is_some_and(|n| n == "proton");
    let how = if by_proton { "run wineboot -u" } else { "createprefix" };
    // (Unset, Wayland's own library would try the usual name.)
    let hidden = "unset DISPLAY; export WAYLAND_DISPLAY=lodestar-none";
    let script = format!("{hidden}; exec {} {how}", super::shell_quote(program));
    Some((script, env.clone(), prefix))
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

    /// With a stand-in for umu that notes what it is given.
    #[test]
    fn a_prefix_is_made_with_no_display() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let umu = t.path().join("umu run");
        let prefix = t.path().join("Games/Made-up Valley");
        let build = ProtonVersion { name: "one".into(), path: t.path().join("one") };
        let launch = |umu: Option<String>| {
            crate::addgame::windows_launch_with(Path::new("/g/a.exe"), &build, &prefix, umu, t.path())
        };
        let own = launch(Some(umu.display().to_string()));
        let fake = |last: &str| {
            let text = format!(
                "#!/bin/sh\necho \"$*|$PROTONPATH|${{DISPLAY-none}}|${{WAYLAND_DISPLAY-none}}\" > \"$WINEPREFIX/said\"\n{last}\n"
            );
            fs::write(&umu, text).unwrap();
            fs::set_permissions(&umu, fs::Permissions::from_mode(0o755)).unwrap();
        };
        fake("exit 0");
        make_prefix(&own).unwrap();
        let said = fs::read_to_string(prefix.join("said")).unwrap();
        assert_eq!(said.trim(), format!("createprefix|{}|none|lodestar-none", build.path.display()));
        fake("exit 3");
        assert!(make_prefix(&own).is_err());
        fake("mkdir -p \"$WINEPREFIX/drive_c/windows\"; cd \"$WINEPREFIX\"; touch system.reg user.reg; exit 3");
        make_prefix(&own).unwrap();
        let (script, ..) = prefix_script(&launch(None)).unwrap();
        assert!(script.ends_with("/one/proton run wineboot -u"), "{script}");
    }

    #[test]
    fn a_prefix_is_never_one_of_the_itch_apps_folders() {
        let t = tempfile::tempdir().unwrap();
        let at = |p: &str| t.path().join(p);
        fs::create_dir_all(at(".wine/drive_c")).unwrap();
        fs::create_dir_all(at("games/valley")).unwrap();
        std::os::unix::fs::symlink(at(".wine"), at("linked")).unwrap();
        let bad = |p: &str| not_its_own(&at(p), t.path(), Some(&at("games/valley")));
        for p in [
            ".wine",
            ".wine/drive_c",
            "linked",
            "linked/new",
            "",
            ".var",
            ".var/app/io.itch.itch/data",
            ".config/itch/prefix",
            "games",
            "games/valley/pfx",
        ] {
            assert!(bad(p), "{p}");
        }
        for p in ["Games/Lodestar/Valley", "games/valley 2", ".wine-valley", ".var/app/other"] {
            assert!(!bad(p), "{p}");
        }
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
