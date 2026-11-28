use super::*;
use crate::test_support::{write_exe, write_file};

pub(crate) const SNIPER: u32 = 1_628_350;
pub(crate) const SLR4: u32 = 4_183_110;
pub(crate) const SCOUT_ID: u32 = SCOUT;

/// An installed app's manifest in library `lib`.
pub(crate) fn manifest(lib: &Path, appid: u32, installdir: &str) {
    write_file(
        &lib.join(format!("steamapps/appmanifest_{appid}.acf")),
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{appid}\"\n\t\"installdir\"\t\t\"{installdir}\"\n\t\"StateFlags\"\t\t\"4\"\n}}\n"
        ),
    );
}

/// A runtime installed in library `lib` as Steam lays it out (scout: `steam-runtime/run.sh`,
/// the others `run`): the file that runs things.
pub(crate) fn install_tool(lib: &Path, appid: u32, dir: &str) -> PathBuf {
    manifest(lib, appid, dir);
    let base = lib.join("steamapps/common").join(dir);
    let run = if appid == SCOUT { base.join("steam-runtime/run.sh") } else { base.join("run") };
    write_exe(&run, b"#!/bin/sh\nexec \"$@\"\n");
    run.canonicalize().unwrap()
}

/// A Steam root at `t/Steam` with `extra` more libraries (`t/lib1` …): (root, libraries).
pub(crate) fn steam_root(t: &Path, extra: usize) -> (PathBuf, Vec<PathBuf>) {
    let root = t.join("Steam");
    std::fs::create_dir_all(root.join("steamapps")).unwrap();
    let libs: Vec<PathBuf> = (1..=extra).map(|i| t.join(format!("lib{i}"))).collect();
    let mut vdf = String::from("\"libraryfolders\"\n{\n");
    for (i, l) in std::iter::once(&root).chain(&libs).enumerate() {
        std::fs::create_dir_all(l.join("steamapps")).unwrap();
        vdf.push_str(&format!(" \"{i}\" {{ \"path\" \"{}\" }}\n", l.display()));
    }
    vdf.push_str("}\n");
    write_file(&root.join("steamapps/libraryfolders.vdf"), vdf);
    (root, libs)
}

/// RetroArch's appinfo mappings (as on 28 Nov 2026).
pub(crate) fn retroarch_mappings() -> Vec<AppMapping> {
    let m =
        |tool: &str, branch: &str| AppMapping { platform: "linux".into(), tool: tool.into(), branch: branch.into() };
    vec![m("steamrt4-any", "nightly"), m("SteamLinuxRuntime_4", "testing"), m("SteamLinuxRuntime_sniper", "default")]
}

fn want<'a>(branch: &'a str, mappings: &'a [AppMapping], user: Option<&'a str>) -> Want<'a> {
    Want { branch, mappings, user, default_tool: "steamlinuxruntime_sniper" }
}

fn container(run: &Path, label: &'static str) -> SteamRun {
    SteamRun::Container { run: run.to_path_buf(), label }
}

#[test]
fn tool_names_and_aliases_in_any_case() {
    assert_eq!(tool_named("SteamLinuxRuntime_sniper").map(|t| t.appid), Some(SNIPER));
    assert_eq!(tool_named("sniper").map(|t| t.appid), Some(SNIPER));
    assert_eq!(tool_named("steamrt4-any").map(|t| t.appid), Some(SLR4));
    assert_eq!(tool_named("SteamLinuxRuntime_scout").map(|t| t.form), Some(Form::Scout));
    assert_eq!(tool_named("native").map(|t| t.label), Some("Steam Linux Runtime 1.0"));
    assert!(tool_named("proton_experimental").is_none());
    assert!(tool_named("legacysteamruntime").is_none(), "not one Lodestar knows how to run");
}

#[test]
fn the_installed_branch_picks_the_runtime() {
    let maps = retroarch_mappings();
    assert_eq!(mapped_tool(&maps, ""), Some("SteamLinuxRuntime_sniper"));
    assert_eq!(mapped_tool(&maps, "testing"), Some("SteamLinuxRuntime_4"));
    assert_eq!(mapped_tool(&maps, "nightly"), Some("steamrt4-any"));
    // A branch without its own entry runs as the default one.
    assert_eq!(mapped_tool(&maps, "preview"), Some("SteamLinuxRuntime_sniper"));
    // Only Linux entries count.
    let win = [AppMapping { platform: "windows".into(), tool: "proton_9".into(), branch: "default".into() }];
    assert_eq!(mapped_tool(&win, ""), None);
    assert_eq!(mapped_tool(&[], "testing"), None);
}

#[test]
fn sniper_in_a_third_library() {
    let t = tempfile::tempdir().unwrap();
    let (root, libs) = steam_root(t.path(), 2);
    let run = install_tool(&libs[1], SNIPER, "SteamLinuxRuntime_sniper");
    let maps = retroarch_mappings();
    assert_eq!(resolve(&root, &want("", &maps, None)), Ok(container(&run, "Steam Linux Runtime 3.0")));
    // Its folder comes from its manifest, whatever it is called.
    let t = tempfile::tempdir().unwrap();
    let (root, libs) = steam_root(t.path(), 1);
    let run = install_tool(&libs[0], SNIPER, "Sniper Renamed");
    assert_eq!(resolve(&root, &want("", &maps, None)), Ok(container(&run, "Steam Linux Runtime 3.0")));
}

#[test]
fn branches_testing_nightly_and_preview() {
    let t = tempfile::tempdir().unwrap();
    let (root, _) = steam_root(t.path(), 0);
    let sniper = install_tool(&root, SNIPER, "SteamLinuxRuntime_sniper");
    let four = install_tool(&root, SLR4, "SteamLinuxRuntime_4");
    let maps = retroarch_mappings();
    let slr4 = container(&four, "Steam Linux Runtime 4.0");
    assert_eq!(resolve(&root, &want("testing", &maps, None)), Ok(slr4.clone()));
    assert_eq!(resolve(&root, &want("nightly", &maps, None)), Ok(slr4));
    assert_eq!(resolve(&root, &want("preview", &maps, None)), Ok(container(&sniper, "Steam Linux Runtime 3.0")));
    // Steam's app cache unreadable (no mappings): the emulator's default.
    assert_eq!(resolve(&root, &want("testing", &[], None)), Ok(container(&sniper, "Steam Linux Runtime 3.0")));
}

#[test]
fn the_users_choice_wins_when_it_is_a_runtime() {
    let t = tempfile::tempdir().unwrap();
    let (root, _) = steam_root(t.path(), 0);
    let sniper = install_tool(&root, SNIPER, "SteamLinuxRuntime_sniper");
    install_tool(&root, SLR4, "SteamLinuxRuntime_4");
    let scout = install_tool(&root, SCOUT, "SteamLinuxRuntime");
    let maps = retroarch_mappings();
    assert_eq!(
        resolve(&root, &want("testing", &maps, Some("SteamLinuxRuntime_sniper"))),
        Ok(container(&sniper, "Steam Linux Runtime 3.0"))
    );
    // "Steam Linux Runtime 1.0" picked: scout's run.sh (that folder has no `run`).
    assert_eq!(resolve(&root, &want("", &maps, Some("steamlinuxruntime"))), Ok(SteamRun::Scout { run_sh: scout }));
    // A Proton name (left from the Windows build) isn't a runtime: appinfo's choice.
    assert_eq!(
        resolve(&root, &want("", &maps, Some("proton_experimental"))),
        Ok(container(&sniper, "Steam Linux Runtime 3.0"))
    );
}

#[test]
fn scout_stands_in_for_a_missing_runtime() {
    let t = tempfile::tempdir().unwrap();
    let (root, libs) = steam_root(t.path(), 1);
    let maps = retroarch_mappings();
    let sniper = tool_named("sniper").unwrap();
    assert_eq!(resolve(&root, &want("", &maps, None)), Err(NoRuntime::Missing(sniper)));
    let scout = install_tool(&libs[0], SCOUT, "SteamLinuxRuntime");
    assert_eq!(resolve(&root, &want("", &maps, None)), Ok(SteamRun::Scout { run_sh: scout }));
}

#[test]
fn a_runtime_without_its_run_file_is_not_usable() {
    let t = tempfile::tempdir().unwrap();
    let (root, _) = steam_root(t.path(), 0);
    let sniper = tool_named("sniper").unwrap();
    // Its manifest, no files yet (a download in progress).
    manifest(&root, SNIPER, "SteamLinuxRuntime_sniper");
    assert_eq!(usable(&root, sniper), None);
    // `run` that isn't executable.
    write_file(&root.join("steamapps/common/SteamLinuxRuntime_sniper/run"), b"#!/bin/sh\n");
    assert_eq!(usable(&root, sniper), None);
    assert_eq!(resolve(&root, &want("", &[], None)), Err(NoRuntime::Missing(sniper)));
    // Scout's folder has `run-in-scout-on-soldier` but no `steam-runtime/run.sh`: not usable.
    manifest(&root, SCOUT, "SteamLinuxRuntime");
    write_exe(&root.join("steamapps/common/SteamLinuxRuntime/run-in-scout-on-soldier"), b"#!/bin/sh\n");
    assert_eq!(usable(&root, tool_named("scout").unwrap()), None);
}

#[test]
fn an_unknown_runtime_is_not_guessed() {
    let t = tempfile::tempdir().unwrap();
    let (root, _) = steam_root(t.path(), 0);
    install_tool(&root, SNIPER, "SteamLinuxRuntime_sniper");
    let maps = [AppMapping { platform: "linux".into(), tool: "legacysteamruntime".into(), branch: String::new() }];
    assert_eq!(resolve(&root, &want("", &maps, None)), Err(NoRuntime::Unknown("legacysteamruntime".into())));
    assert!(NoRuntime::Unknown("x".into()).describe().contains("\"x\""));
    assert!(NoRuntime::Missing(tool_named("sniper").unwrap()).describe().contains("Steam Linux Runtime 3.0"));
}

#[test]
fn the_installed_branch_comes_from_the_mounted_config_first() {
    let text = |mounted: &str, user: &str| {
        format!(
            "\"AppState\"\n{{\n\"appid\" \"1\"\n\"UserConfig\" {{ \"BetaKey\" \"{user}\" }}\n\"MountedConfig\" {{ \"BetaKey\" \"{mounted}\" }}\n}}\n"
        )
    };
    let lib = Path::new("/l");
    let branch = |m: &str, u: &str| super::super::parse_manifest(&text(m, u), lib).unwrap().beta_key;
    // A switch to "testing" is pending: what is installed is still the default branch.
    assert_eq!(branch("", "testing"), "");
    assert_eq!(branch("nightly", "testing"), "nightly");
    assert_eq!(branch("", ""), "");
    // Only the picked one known (an older manifest).
    let picked = "\"AppState\" { \"appid\" \"1\" \"UserConfig\" { \"BetaKey\" \"testing\" } }";
    assert_eq!(super::super::parse_manifest(picked, lib).unwrap().beta_key, "testing");
    let none = super::super::parse_manifest("\"AppState\" { \"appid\" \"1\" }", lib).unwrap();
    assert_eq!(none.beta_key, "");
}
