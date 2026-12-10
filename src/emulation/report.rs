//! `lodestar --emulation-report`: emulators found and how, ROM folders and their consoles, which
//! emulator each console would use (with the exact command for an example game, including the
//! Flatpak access it needs) and the BIOS state. Read-only: it never writes anything.

use super::bios::{self, BiosState};
use super::detect::{self, InstallKind};
use super::platforms::{self, Platform};
use super::registry::{self, Registry};
use crate::model::{EmuRef, LaunchSpec};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// A ROM folder for the report: its path and the consoles in it (sub-folder name → platform).
struct Root {
    id: String,
    path: PathBuf,
    from: String,
    consoles: Vec<(PathBuf, Option<&'static Platform>, String)>,
    /// A game the scan finds there, for the "will run" line (an emulator's own folder; other
    /// folders are looked at when their console's lines are written, and get a made-up example
    /// of the kind of file the emulator opens when they hold no game).
    example: Option<EmuRef>,
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    v.sort();
    v
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A folder whose sub-folders are consoles (≥ 2 of them map to a platform).
fn console_root(p: &Path) -> Option<Vec<(PathBuf, Option<&'static Platform>, String)>> {
    let subs = subdirs(p);
    let mapped: Vec<_> = subs.iter().map(|s| (s.clone(), platforms::by_folder_name(&name_of(s)), name_of(s))).collect();
    (mapped.iter().filter(|(_, p, _)| p.is_some()).count() >= 2).then_some(mapped)
}

/// A folder left on automatic whose sub-folders aren't consoles: the consoles of the games in it
/// by their content (RPCS3's dev_hdd0/game added by hand).
fn by_content(p: &Path) -> Vec<(PathBuf, Option<&'static Platform>, String)> {
    if subdirs(p).iter().any(|s| platforms::by_folder_name(&name_of(s)).is_some()) {
        return vec![];
    }
    crate::scan::emulation::consoles_by_content(p).into_iter().map(|c| (p.to_path_buf(), Some(c), name_of(p))).collect()
}

/// ROM folders: the configured ones, then (when finding folders automatically) a quick look at
/// the usual places, `/mnt/*`, `/mnt/*/*`, `/run/media/$USER/*(/*)` and `/media/*(/*)`, and the
/// emulators' own folders of installed games (`emus`: the emulators found).
fn rom_roots(ctx: &crate::scan::ScanContext, emus: &[detect::Emulator]) -> Vec<Root> {
    let cfg = &ctx.emulation;
    let mut out: Vec<Root> = vec![];
    for (id, f) in &cfg.rom_folders {
        if !f.enabled {
            continue;
        }
        let consoles = match platforms::by_id(f.platform.trim()) {
            Some(p) => vec![(f.path.clone(), Some(p), name_of(&f.path))],
            None => match platforms::by_folder_name(&name_of(&f.path)) {
                Some(p) => vec![(f.path.clone(), Some(p), name_of(&f.path))],
                None => console_root(&f.path).unwrap_or_else(|| by_content(&f.path)),
            },
        };
        out.push(Root {
            id: id.clone(),
            path: f.path.clone(),
            from: "set up in Settings".into(),
            consoles,
            example: None,
        });
    }
    if !cfg.auto_folders {
        return out;
    }
    let h = &ctx.home;
    let mut cands: Vec<PathBuf> =
        ["ROMs", "roms", "Emulation/roms", "RetroPie/roms", "retrodeck/roms"].iter().map(|d| h.join(d)).collect();
    let user = h.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for base in [PathBuf::from("/mnt"), Path::new("/run/media").join(&user), PathBuf::from("/media")] {
        for d in subdirs(&base) {
            cands.push(d.clone());
            cands.extend(subdirs(&d));
        }
    }
    for c in cands {
        if out.iter().any(|r| c.starts_with(&r.path)) || cfg.ignored_folders.contains(&c) {
            continue;
        }
        if let Some(consoles) = console_root(&c) {
            let id = format!("report-{}", out.len());
            out.push(Root { id, path: c, from: "found automatically".into(), consoles, example: None });
        }
    }
    emulator_roots(ctx, emus, &mut out);
    out
}

/// The game folders the emulators' settings list (RPCS3's games folder, Dolphin's) and their
/// folders of installed games (RPCS3's dev_hdd0/game, Vita3K's ux0/app), labelled as the scan
/// labels them: those that hold games, as Settings lists them.
fn emulator_roots(ctx: &crate::scan::ScanContext, emus: &[detect::Emulator], out: &mut Vec<Root>) {
    use crate::scan::emulation::roots::{emulator_dirs, installed_dirs};
    let ignored = &ctx.emulation.ignored_folders;
    for (p, plat, how) in emulator_dirs(ctx, emus).into_iter().chain(installed_dirs(ctx, emus)) {
        if !p.is_dir() || out.iter().any(|r| p.starts_with(&r.path)) || ignored.iter().any(|i| p.starts_with(i)) {
            continue;
        }
        let (consoles, example) = match console_root(&p) {
            Some(consoles) => (consoles, None),
            None => match crate::scan::emulation::first_game_in(&p, plat) {
                Some(game) => (vec![(p.clone(), platforms::by_id(plat), name_of(&p))], Some(game)),
                None => continue,
            },
        };
        out.push(Root {
            id: format!("report-{}", out.len()),
            path: p,
            from: label_for_report(&how),
            consoles,
            example,
        });
    }
}

/// The scan's label inside the report's own parentheses: "RPCS3's installed games
/// (rpcs3.AppImage)" reads "RPCS3's installed games, rpcs3.AppImage".
fn label_for_report(how: &str) -> String {
    match how.strip_suffix(')').and_then(|h| h.split_once(" (")) {
        Some((what, install)) => format!("{what}, {install}"),
        None => how.to_string(),
    }
}

/// An example game in a console folder that the profile opens (for the "Will run" line).
fn example_rom(dir: &Path, prof: &detect::Profile, p: &Platform) -> PathBuf {
    let entries: Vec<PathBuf> = {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    };
    if p.folder_games
        && let Some(d) = entries.iter().find(|e| {
            e.is_dir()
                && !name_of(e).contains("(Update)")
                && !name_of(e).contains("(DLC)")
                && !name_of(e).starts_with(['$', '＄'])
        })
    {
        return d.clone();
    }
    for ext in &prof.extensions {
        let mut all = entries.clone();
        for e in &entries {
            if e.is_dir() && !name_of(e).eq_ignore_ascii_case("bios") {
                all.extend(std::fs::read_dir(e).into_iter().flatten().flatten().map(|x| x.path()));
            }
        }
        all.sort();
        if let Some(f) = all.iter().find(|f| f.is_file() && f.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)))
        {
            return f.clone();
        }
    }
    if p.folder_games {
        return dir.join("Game");
    }
    dir.join(format!("Game.{}", prof.extensions.first().map(String::as_str).unwrap_or("rom")))
}

fn shell_line(spec: &LaunchSpec) -> String {
    match spec {
        LaunchSpec::Command { program, args, .. } => {
            let q = |s: &str| {
                if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) {
                    s.to_string()
                } else {
                    format!("'{}'", s.replace('\'', "'\\''"))
                }
            };
            std::iter::once(q(program)).chain(args.iter().map(|a| q(a))).collect::<Vec<_>>().join(" ")
        }
        LaunchSpec::Url(u) => u.clone(),
        LaunchSpec::Steam { appid } => format!("steam://rungameid/{appid}"),
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub fn report(ctx: &crate::scan::ScanContext) -> String {
    let cfg = &ctx.emulation;
    let mut out = String::new();
    let _ = writeln!(out, "Lodestar emulation report");
    let _ = writeln!(
        out,
        "  find emulators automatically: {} · find ROM folders automatically: {} · start games fullscreen: {}",
        yes(cfg.auto_emulators),
        yes(cfg.auto_folders),
        yes(cfg.fullscreen)
    );

    let emulators = detect::detect(ctx);
    let roots = rom_roots(ctx, &emulators);
    registry::note_roots(&roots.iter().map(|r| (r.id.clone(), r.path.clone())).collect::<Vec<_>>());
    let reg = Registry { emulators, config: cfg.clone(), home: ctx.home.clone() };

    emulators_section(&mut out, &reg);
    rom_folders_section(&mut out, &roots);
    let consoles = consoles_in(&roots);
    let _ = writeln!(out, "\nConsoles: {}", consoles.len());
    for p in consoles {
        let _ = writeln!(out, "  {} ({})", p.name, p.id);
        let dirs: Vec<(&Root, &PathBuf)> = roots
            .iter()
            .flat_map(|r| {
                r.consoles.iter().filter(|(_, x, _)| x.is_some_and(|x| x.id == p.id)).map(move |(d, _, _)| (r, d))
            })
            .collect();
        for (_, d) in &dirs {
            let _ = writeln!(out, "    ROMs: {}", d.display());
        }
        emulator_lines(&mut out, &reg, p, &dirs);
        bios_lines(&mut out, &reg, p);
    }
    out
}

/// "Emulators found": each install, how it was found, its sandbox access and its own files.
fn emulators_section(out: &mut String, reg: &Registry) {
    let _ = writeln!(out, "\nEmulators found: {}", reg.emulators.len());
    for e in &reg.emulators {
        let what = match &e.kind {
            InstallKind::Flatpak { app_id } => format!("flatpak {app_id}"),
            InstallKind::AppImage { path } | InstallKind::Binary { path } => path.display().to_string(),
            InstallKind::Steam { path, appid, .. } => format!("{} (Steam app {appid})", path.display()),
        };
        let _ = writeln!(out, "  {:<20} {:<32} {} ({})", e.id, e.label(), what, e.how);
        if e.blocked {
            let _ = writeln!(
                out,
                "  {:<16} not allowed to run yet (no executable bit): never chosen automatically; Settings → Emulation → Allow it to run",
                ""
            );
        }
        if e.missing {
            let _ = writeln!(
                out,
                "  {:<16} program not found: never chosen automatically; Play says so when it is picked",
                ""
            );
        }
        match &e.kind {
            InstallKind::Steam { run: detect::SteamRun::Container { run, label }, .. } => {
                let _ = writeln!(out, "  {:<16} runs in {label} ({})", "", run.display());
            }
            InstallKind::Steam { run: detect::SteamRun::Scout { run_sh }, .. } => {
                let _ =
                    writeln!(out, "  {:<16} runs with Steam Linux Runtime 1.0's libraries ({})", "", run_sh.display());
            }
            _ => {}
        }
        if let Some(p) = &e.problem {
            let _ = writeln!(out, "  {:<16} can't start: {} Never chosen automatically.", "", p.message(&e.name, None));
        }
        if let Some(app) = e.flatpak_id() {
            let fs = detect::flatpak_access(&reg.home, app);
            let fs = if fs.is_empty() { "nothing outside its own folders".to_string() } else { fs.join(", ") };
            let _ = writeln!(out, "  {:<16} sandbox can see: {fs}", "");
        }
        if e.def == "retroarch" {
            let _ = writeln!(out, "  {:<16} cores: {}", "", e.cores.len());
        }
        if let Some(l) = &e.launcher {
            let _ = writeln!(out, "  {:<16} shadPS4's launcher; its versions ({}):", "", l.data_dir.display());
            // The version games start with: a pick in its Start options wins over the launcher's.
            let choice = super::shadps4::choice(e, &reg.config, None);
            // Custom arguments for the launcher itself (`-d`): it starts the games, as typed.
            let typed = crate::launch::split_command(&e.args).unwrap_or_default();
            let through_launcher = registry::for_launcher_itself(&typed);
            let chosen = choice.as_ref().and_then(|c| c.version).map(|v| v.path.clone()).filter(|_| !through_launcher);
            for v in &l.versions {
                let note = match () {
                    _ if !v.present => " (program not found)",
                    _ if Some(&v.path) == chosen.as_ref() => " (games start with this one)",
                    _ => "",
                };
                let _ = writeln!(out, "  {:<18} {} — {}{note}", "", v.name, v.path.display());
            }
            for name in choice.iter().flat_map(|c| &c.skipped) {
                let _ = writeln!(out, "  {:<18} picked in its Start options but not found: {name}", "");
            }
            if through_launcher {
                let _ = writeln!(
                    out,
                    "  {:<18} its custom arguments start games through the launcher: {}",
                    "",
                    e.args.trim()
                );
            } else if chosen.is_none() {
                let _ = writeln!(out, "  {:<18} none it can start: games start through the launcher (-d)", "");
            }
        }
        if let Some(u) = super::roots::user_dir(e, &reg.home) {
            // Vita3K's files follow the pref-path its settings set.
            let fs = (e.def == "vita3k").then(|| super::roots::vita3k_fs(e, &reg.home)).flatten();
            let (path, how) = match fs {
                Some(p) if p != u.path => (p, "moved in its settings"),
                _ => (u.path, u.how.label()),
            };
            let there = if path.is_dir() { "" } else { ", not created yet" };
            let _ = writeln!(out, "  {:<16} its files: {} ({how}{there})", "", path.display());
        }
    }
    if reg.emulators.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
}

/// "ROM folders": each folder and the console of each sub-folder.
fn rom_folders_section(out: &mut String, roots: &[Root]) {
    let _ = writeln!(out, "\nROM folders: {}", roots.len());
    for r in roots {
        let _ = writeln!(out, "  {} ({})", r.path.display(), r.from);
        for (dir, p, name) in &r.consoles {
            let what = match p {
                Some(p) => p.name.to_string(),
                None if name.eq_ignore_ascii_case("pc") => "not a console (PC games)".into(),
                None => "not a console".into(),
            };
            let _ = writeln!(out, "    {:<14} {what}", if dir == &r.path { "." } else { name.as_str() });
        }
    }
}

/// The consoles of the ROM folders, once each, by name.
fn consoles_in(roots: &[Root]) -> Vec<&'static Platform> {
    let mut ids: Vec<&'static Platform> = vec![];
    for r in roots {
        for (_, p, _) in &r.consoles {
            if let Some(p) = p
                && !ids.iter().any(|x| x.id == p.id)
            {
                ids.push(p);
            }
        }
    }
    ids.sort_by_key(|p| p.name);
    ids
}

/// The emulator a console would use, and per ROM folder its sandbox access and the command an
/// example game would run.
fn emulator_lines(out: &mut String, reg: &Registry, p: &'static Platform, dirs: &[(&Root, &PathBuf)]) {
    let probe = dirs
        .iter()
        .find_map(|(r, _)| r.example.as_ref().map(|g| g.rom.clone()))
        .or_else(|| dirs.first().map(|(_, d)| d.join("game")))
        .unwrap_or_default();
    let Some((emu, prof)) = registry::choose(reg, p.id, &probe, None, None, None) else {
        let hint = registry::install_hint(p.id).map(|h| format!(" — install {h}")).unwrap_or_default();
        let _ = writeln!(out, "    emulator: none found{hint}");
        return;
    };
    let _ = writeln!(out, "    emulator: {} ({}, profile {})", emu.label(), emu.id, prof.id);
    for (root, d) in dirs {
        // A game found there starts as Play starts it (an installed PS Vita game by its title id).
        // A ROM folder's own example is looked up here (an emulator's folder has one already).
        let example = root.example.clone().or_else(|| crate::scan::emulation::first_game_in(d, p.id));
        let picked = example.and_then(|g| {
            let (emu, prof) = registry::choose(reg, p.id, &g.rom, None, None, None)?;
            Some((emu, prof, g))
        });
        let (emu, prof, game) = picked.unwrap_or_else(|| {
            let rom = example_rom(d, &prof, p);
            (emu.clone(), prof.clone(), EmuRef { rom, ..Default::default() })
        });
        let e = EmuRef {
            platform: p.id.to_string(),
            folder: root.id.clone(),
            emulator: emu.id.clone(),
            profile: prof.id.clone(),
            ..game
        };
        if emu.flatpak_id().is_some() {
            match registry::needs_filesystem(reg, &emu, &prof, &e) {
                Some(dir) => {
                    let _ =
                        writeln!(out, "    sandbox: can't see {} → adds --filesystem={}", d.display(), dir.display());
                }
                None => {
                    let _ = writeln!(out, "    sandbox: already sees {}", d.display());
                }
            }
        }
        if let Some(why) = registry::unplayable_for(reg, Some((&emu, &prof)), &e)
            .or_else(|| registry::archive_problem(reg, &emu, &prof, &e))
        {
            let _ = writeln!(out, "    can't start {}: {why}", e.rom.display());
        } else if let Some(spec) = registry::build_spec(reg, &emu, &prof, &e) {
            let _ = writeln!(out, "    will run: {}", shell_line(&spec));
        }
    }
}

/// A console's BIOS / firmware: its state and the files found, the firmware packages, what each
/// emulator has or lacks, and what "Set up everything" would do.
fn bios_lines(out: &mut String, reg: &Registry, p: &'static Platform) {
    let st = bios::check(reg, p.id);
    let _ = writeln!(out, "{}", bios_state_line(reg, p, &st));
    package_lines(out, reg, &st);
    for t in &st.targets {
        if t.ready {
            let fw = t
                .firmware
                .as_deref()
                .filter(|v| *v != "installed")
                .map(|v| format!(" (firmware {v})"))
                .unwrap_or_default();
            let _ = writeln!(out, "    ready in {}{fw}: has what it needs in {}", t.emulator, t.dir.display());
        } else if t.firmware.is_some() {
            let _ = writeln!(out, "    firmware in {}: installed", t.emulator);
        }
        if !t.missing.is_empty() {
            let names: Vec<String> = t
                .missing
                .iter()
                .map(|m| m.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                .collect();
            let _ = writeln!(
                out,
                "    BIOS for {}: {} file(s) not yet in {} (Settings → Emulation can copy them): {}",
                t.emulator,
                t.missing.len(),
                t.dir.display(),
                names.join(", ")
            );
        }
    }
    let plan = bios::setup_plan(reg, &st, reg.config.platform_emulator.get(p.id).and_then(|v| v.split('/').next()));
    if !plan.is_empty() {
        let name = |id: &str| reg.emulator(id).map_or(id.to_string(), |e| e.name.clone());
        let _ = writeln!(out, "    Set up everything would:");
        for s in &plan {
            let _ = writeln!(out, "      {}", bios::step_line(s, &name, &reg.home));
        }
    }
}

/// "BIOS: OK — scph5501.bin ✓ (…)": the state, the files found and the check's note.
fn bios_state_line(reg: &Registry, p: &Platform, st: &bios::BiosStatus) -> String {
    let state = match st.state {
        BiosState::Ok => "OK",
        BiosState::Missing => "missing",
        BiosState::Wrong => "wrong file (not a known good dump)",
        BiosState::NotNeeded => "not needed",
        BiosState::Optional => "optional, none found",
    };
    // Firmware that is found but goes in through the emulator: say so instead of "missing".
    let waiting = st.state == BiosState::Missing
        && st.files.iter().filter(|(b, s, _)| b.required && *s == BiosState::Missing).all(|(b, _, _)| {
            (b.file == "firmware" && st.packages.iter().any(|p| p.kind == bios::PackageKind::SwitchFirmware))
                || (b.file == "PS3UPDAT.PUP" && st.packages.iter().any(|p| p.kind == bios::PackageKind::Ps3Firmware))
        });
    let state = if waiting { "found, not installed in the emulator yet" } else { state };
    let what = match p.id {
        "nintendo_switch" => "Keys & firmware",
        "sony_playstation3" => "Firmware",
        _ => "BIOS",
    };
    let mut line = format!("    {what}: {state}");
    let found: Vec<String> = st
        .files
        .iter()
        .filter(|(_, s, _)| *s == BiosState::Ok)
        .filter_map(|(b, _, path)| {
            path.as_ref().map(|pa| format!("{} ✓ ({})", b.label(), bios::describe(pa, &reg.home)))
        })
        .collect();
    if !found.is_empty() {
        line.push_str(&format!(" — {}", found.join("; ")));
    }
    if !st.note.is_empty() {
        line.push_str(&format!(" ({})", st.note));
    }
    line
}

/// The firmware packages found and whether each emulator has them installed.
fn package_lines(out: &mut String, reg: &Registry, st: &bios::BiosStatus) {
    for pk in &st.packages {
        let mut line = format!("    {} ✓ found ({})", pk.label(), bios::describe(&pk.path, &reg.home));
        if pk.kind == bios::PackageKind::SwitchFirmware {
            line.push_str(&format!(", {} files", pk.files));
        }
        let _ = writeln!(out, "{line}");
        for t in &pk.targets {
            let name = reg.emulator(&t.emulator).map_or(t.emulator.as_str(), |e| e.name.as_str());
            let what = match (&t.installed, pk.kind) {
                (None, bios::PackageKind::SwitchFirmware) => format!(
                    "not installed yet → Settings → Emulation: Install firmware into {name} (copies the files into {})",
                    t.dir.display()
                ),
                (None, bios::PackageKind::Ps3Firmware) => {
                    format!("not installed yet → Settings → Emulation: Install into {name} (runs rpcs3 --installfw)")
                }
                (Some(v), _) => format!("{v} installed"),
            };
            let _ = writeln!(out, "      in {}: {what}", t.emulator);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulation::registry::tests::{emu, reg_of, sniper, steam_retroarch};
    use crate::scan::steam::runtime::{NoRuntime, tool_named};
    use crate::test_support::write_file;

    /// echochrome as RPCS3 installs it (the real PARAM.SFO).
    fn ps3_game(dir: &Path) {
        let sfo = crate::scan::desktop::test_support::fixture("emulation/ps3/NPUA80134/PARAM.SFO");
        write_file(&dir.join("PARAM.SFO"), std::fs::read(sfo).unwrap());
        write_file(&dir.join("USRDIR/EBOOT.BIN"), b"SCE");
    }

    /// Games found by their content and the emulators' own folders are in the report, as the
    /// scan finds them.
    #[test]
    fn the_report_shows_games_found_by_content_and_in_the_emulators() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        let hand = home.join("Backup/dev_hdd0/game");
        ps3_game(&hand.join("NPUA80134"));
        ps3_game(&home.join(".config/rpcs3/dev_hdd0/game/NPUA80134"));
        let mut ctx = crate::scan::desktop::test_support::ctx(&home);
        ctx.emulation = crate::config::EmulationConfig::detect_nothing();
        let folder = crate::config::RomFolder { path: hand.clone(), ..Default::default() };
        ctx.emulation.rom_folders.insert("f1".into(), folder);
        let roots = rom_roots(&ctx, &[]);
        assert_eq!(roots.len(), 1, "automatic folders off: only the folder set up");
        assert_eq!(roots[0].consoles, [(hand.clone(), platforms::by_id("sony_playstation3"), "game".to_string())]);
        // Automatic folders on: the emulators' own folders too (and whatever the machine's
        // drives hold, left out here).
        ctx.emulation.auto_folders = true;
        let mut roots = rom_roots(&ctx, &[]);
        roots.retain(|r| r.path.starts_with(&home));
        let mut out = String::new();
        rom_folders_section(&mut out, &roots);
        let rpcs3 = home.join(".config/rpcs3/dev_hdd0/game");
        assert!(out.contains(&format!("{} (RPCS3's installed games)", rpcs3.display())), "{out}");
        assert_eq!(consoles_in(&roots).iter().map(|p| p.id).collect::<Vec<_>>(), ["sony_playstation3"]);
    }

    /// An emulator's own folders are in the report only when they hold games (as in Settings),
    /// and their "will run" lines start a game that is there, the way Play starts it.
    #[test]
    fn the_report_lists_an_emulators_own_folders_with_games_only() {
        use crate::scan::emulation::tests::sfo;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        // A fresh RPCS3 (its TEST12345 and ＄locks folders, its note in games/) and an empty
        // ux0/app an old Vita3K left behind.
        let hdd = home.join(".config/rpcs3/dev_hdd0/game");
        std::fs::create_dir_all(hdd.join("TEST12345/USRDIR")).unwrap();
        std::fs::create_dir_all(hdd.join("＄locks")).unwrap();
        write_file(&home.join(".config/rpcs3/games/Disc Games Can Be Put Here For Automatic Detection.txt"), b"");
        let ux0 = home.join(".local/share/Vita3K/Vita3K/ux0/app");
        std::fs::create_dir_all(&ux0).unwrap();
        let mut ctx = crate::scan::desktop::test_support::ctx(&home);
        ctx.emulation = crate::config::EmulationConfig { auto_folders: true, ..Default::default() };
        ctx.emulation.auto_emulators = false;
        let mut roots = vec![];
        emulator_roots(&ctx, &[], &mut roots);
        assert!(roots.is_empty(), "{:?}", roots.iter().map(|r| &r.path).collect::<Vec<_>>());

        // Games: a disc game with its patch installed (CATEGORY GD), a PSN game, a Vita game.
        let disc = home.join(".config/rpcs3/games/Disc Game");
        write_file(&disc.join("PS3_GAME/PARAM.SFO"), sfo(&[("TITLE", "Disc Game"), ("TITLE_ID", "BLZZ00001")]));
        write_file(&disc.join("PS3_GAME/USRDIR/EBOOT.BIN"), b"SCE");
        write_file(&hdd.join("BLZZ00001/PARAM.SFO"), sfo(&[("TITLE_ID", "BLZZ00001"), ("CATEGORY", "GD")]));
        write_file(&hdd.join("BLZZ00001/USRDIR/EBOOT.BIN"), b"SCE");
        ps3_game(&hdd.join("NPUA80134"));
        write_file(&ux0.join("PCSG00291/eboot.bin"), b"SCE");
        write_file(&ux0.join("PCSG00291/sce_sys/param.sfo"), sfo(&[("TITLE", "Amagami"), ("TITLE_ID", "PCSG00291")]));
        let ai = home.join("Applications/rpcs3-v0.0.38-x86_64.AppImage");
        let rpcs3 = emu("rpcs3", "rpcs3", detect::InstallKind::AppImage { path: ai.clone() });
        let ai_hdd = PathBuf::from(format!("{}.home", ai.display())).join(".config/rpcs3/dev_hdd0/game");
        ps3_game(&ai_hdd.join("NPUA80134"));
        let vita3k = emu("vita3k", "vita3k", detect::InstallKind::Binary { path: "/usr/bin/Vita3K".into() });
        let emus = vec![rpcs3, vita3k];
        emulator_roots(&ctx, &emus, &mut roots);
        let mut out = String::new();
        rom_folders_section(&mut out, &roots);
        for (dir, label) in [
            (home.join(".config/rpcs3/games"), "RPCS3's games folder".to_string()),
            (hdd.clone(), "RPCS3's installed games".to_string()),
            (ai_hdd.clone(), "RPCS3's installed games, rpcs3-v0.0.38-x86_64.AppImage".to_string()),
            (ux0.clone(), "Vita3K's installed games".to_string()),
        ] {
            assert!(out.contains(&format!("{} ({label})", dir.display())), "{label}:\n{out}");
        }
        assert!(!out.contains("(("), "{out}");
        let mut reg = reg_of(emus);
        reg.home = home.clone();
        let mut out = String::new();
        for p in consoles_in(&roots) {
            let dirs: Vec<(&Root, &PathBuf)> = roots
                .iter()
                .flat_map(|r| r.consoles.iter().filter(|c| c.1.is_some_and(|x| x.id == p.id)).map(move |c| (r, &c.0)))
                .collect();
            emulator_lines(&mut out, &reg, p, &dirs);
        }
        let runs: Vec<&str> = out.lines().filter(|l| l.contains("will run")).collect();
        assert!(runs.iter().any(|l| l.contains("Disc Game/PS3_GAME/USRDIR/EBOOT.BIN")), "{out}");
        assert!(
            runs.iter().any(|l| l.contains(&hdd.join("NPUA80134/USRDIR/EBOOT.BIN").display().to_string())),
            "{out}"
        );
        assert!(runs.iter().any(|l| l.contains("/usr/bin/Vita3K") && l.ends_with("-r PCSG00291")), "{out}");
        assert!(!out.contains("TEST12345") && !out.contains("BLZZ00001/USRDIR") && !out.contains(".vpk"), "{out}");
    }

    /// A ROM folder's line starts a game that is there: a PS Vita game folder copied out of
    /// Vita3K (its update in it) next to Vita3K's installed games isn't run by an empty title id.
    #[test]
    fn a_rom_folders_line_starts_a_game_found_there() {
        use crate::scan::emulation::tests::sfo;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        let entries = [("TITLE", "Amagami"), ("TITLE_ID", "PCSG00291"), ("CATEGORY", "gp")];
        let ux0 = home.join(".local/share/Vita3K/Vita3K/ux0/app");
        let roms = home.join("Games/Vita");
        for dir in [ux0.join("PCSG00291"), roms.join("PCSG00291")] {
            write_file(&dir.join("eboot.bin"), b"SCE");
            write_file(&dir.join("sce_sys/param.sfo"), sfo(&entries));
        }
        let mut ctx = crate::scan::desktop::test_support::ctx(&home);
        ctx.emulation = crate::config::EmulationConfig { auto_folders: true, ..Default::default() };
        let vita = platforms::by_id("sony_vita");
        let mut roots = vec![Root {
            id: "vita".into(),
            path: roms.clone(),
            from: String::new(),
            consoles: vec![(roms.clone(), vita, ".".into())],
            example: None,
        }];
        let vita3k = emu("vita3k", "vita3k", detect::InstallKind::Binary { path: "/usr/bin/Vita3K".into() });
        emulator_roots(&ctx, std::slice::from_ref(&vita3k), &mut roots);
        let mut reg = reg_of(vec![vita3k]);
        reg.home = home.clone();
        let dirs: Vec<(&Root, &PathBuf)> = roots.iter().map(|r| (r, &r.consoles[0].0)).collect();
        let mut out = String::new();
        emulator_lines(&mut out, &reg, vita.unwrap(), &dirs);
        assert!(!out.contains("-r ''"), "{out}");
        // The ROM folder's copy goes with the installed game, as in the library.
        assert!(!out.contains("can't start"), "{out}");
        let runs = out.lines().filter(|l| l.contains("will run: /usr/bin/Vita3K") && l.ends_with("-r PCSG00291"));
        assert_eq!(runs.count(), 2, "{out}");
    }

    /// A PS Vita archive with its update merged in, which Vita3K takes for an update: the line
    /// says so instead of a command that does nothing.
    #[test]
    fn a_rom_folders_line_says_vita3k_takes_a_merged_archive_for_an_update() {
        use crate::scan::emulation::tests::sfo;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_path_buf();
        let roms = home.join("Games/Vita");
        let vpk = roms.join("Amagami.vpk");
        std::fs::create_dir_all(&roms).unwrap();
        let param = sfo(&[("TITLE", "Amagami"), ("TITLE_ID", "PCSG00291"), ("CATEGORY", "gp")]);
        crate::emulation::zipread::tests::write_zip(
            &vpk,
            &[("eboot.bin", b"SCE", true), ("sce_sys/param.sfo", &param, true)],
        );
        let vita = platforms::by_id("sony_vita");
        let roots = [Root {
            id: "vita".into(),
            path: roms.clone(),
            from: String::new(),
            consoles: vec![(roms.clone(), vita, ".".into())],
            example: None,
        }];
        let vita3k = emu("vita3k", "vita3k", detect::InstallKind::Binary { path: "/usr/bin/Vita3K".into() });
        let mut reg = reg_of(vec![vita3k]);
        reg.home = home.clone();
        let dirs: Vec<(&Root, &PathBuf)> = roots.iter().map(|r| (r, &r.consoles[0].0)).collect();
        let mut out = String::new();
        emulator_lines(&mut out, &reg, vita.unwrap(), &dirs);
        assert!(out.contains(&format!("can't start {}: Vita3K takes this archive", vpk.display())), "{out}");
        assert!(!out.contains("will run"), "{out}");
    }

    /// The Vita3K lines for a ROM folder of PS Vita archives, (file name, param.sfo category) each,
    /// and the folder.
    fn vita_archive_lines(archives: &[(&str, &str)]) -> (String, PathBuf, tempfile::TempDir) {
        use crate::scan::emulation::tests::sfo;
        let tmp = tempfile::tempdir().unwrap();
        let roms = tmp.path().join("Games/Vita");
        std::fs::create_dir_all(&roms).unwrap();
        for (name, category) in archives {
            let param = sfo(&[("TITLE", "Amagami"), ("TITLE_ID", "PCSG00291"), ("CATEGORY", category)]);
            let files: [(&str, &[u8], bool); 2] = [("eboot.bin", b"SCE", true), ("sce_sys/param.sfo", &param, true)];
            crate::emulation::zipread::tests::write_zip(&roms.join(name), &files);
        }
        let vita = platforms::by_id("sony_vita");
        let roots = [Root {
            id: "vita".into(),
            path: roms.clone(),
            from: String::new(),
            consoles: vec![(roms.clone(), vita, ".".into())],
            example: None,
        }];
        let vita3k = emu("vita3k", "vita3k", detect::InstallKind::Binary { path: "/usr/bin/Vita3K".into() });
        let mut reg = reg_of(vec![vita3k]);
        reg.home = tmp.path().to_path_buf();
        let dirs: Vec<(&Root, &PathBuf)> = roots.iter().map(|r| (r, &r.consoles[0].0)).collect();
        let mut out = String::new();
        emulator_lines(&mut out, &reg, vita.unwrap(), &dirs);
        (out, roms, tmp)
    }

    /// A game's archive next to its update's (named first): the line shows the game starting.
    #[test]
    fn a_rom_folders_line_shows_a_vita_game_not_its_update_archive() {
        let (out, roms, _tmp) = vita_archive_lines(&[("Amagami v1.03.vpk", "gp"), ("Amagami.vpk", "gd")]);
        assert!(!out.contains("can't start"), "{out}");
        assert!(out.lines().any(|l| l.contains("will run: /usr/bin/Vita3K") && l.ends_with("Amagami.vpk")), "{out}");
        assert!(out.contains(&roms.join("Amagami.vpk").display().to_string()), "{out}");
    }

    /// An update archive named as one, alone in its folder: the scan doesn't list it, so the
    /// line doesn't say Vita3K can't start it.
    #[test]
    fn a_rom_folders_line_leaves_out_an_archive_named_as_an_update() {
        let (out, _, _tmp) = vita_archive_lines(&[("PCSG00291 Update.vpk", "gp")]);
        assert!(!out.contains("can't start"), "{out}");
    }

    #[test]
    fn vita3ks_files_follow_its_pref_path() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let moved = tmp.path().join("Vita files");
        write_file(&home.join(".config/Vita3K/config.yml"), format!("pref-path: {}/\n", moved.display()));
        std::fs::create_dir_all(&moved).unwrap();
        let mut reg =
            reg_of(vec![emu("vita3k", "vita3k", detect::InstallKind::Binary { path: "/usr/bin/Vita3K".into() })]);
        reg.home = home;
        let mut out = String::new();
        emulators_section(&mut out, &reg);
        assert!(out.contains(&format!("its files: {} (moved in its settings)", moved.display())), "{out}");
    }

    #[test]
    fn shadps4s_report_marks_the_version_games_start_with() {
        use crate::emulation::shadps4::{Launcher, Version};
        let data = PathBuf::from("/home/me/.local/share/shadPS4QtLauncher");
        let v = |name: &str, present: bool| Version {
            name: name.into(),
            path: data.join("versions").join(name).join("Shadps4-sdl.AppImage"),
            present,
        };
        let versions = vec![v("v0.20.0", true), v("v0.21.0", true), v("v0.19.0", false)];
        let launcher = Launcher { selected: Some(versions[0].path.clone()), data_dir: data, versions, env: vec![] };
        let pick = launcher.versions[1].path.to_string_lossy().into_owned();
        let gone = launcher.versions[2].path.to_string_lossy().into_owned();
        let app = "/home/me/Applications/shadPS4QtLauncher-qt.AppImage";
        let mut e = emu("shadps4", "shadps4", detect::InstallKind::AppImage { path: app.into() });
        e.launcher = Some(launcher);
        let mut reg = reg_of(vec![e]);
        let lines = |reg: &Registry| {
            let mut out = String::new();
            emulators_section(&mut out, reg);
            out.lines()
                .filter(|l| l.contains("v0.") || l.contains("not found"))
                .map(str::trim)
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let marked = |reg: &Registry| {
            lines(reg).into_iter().filter(|l| l.ends_with("(games start with this one)")).collect::<Vec<_>>()
        };
        // Nothing picked: the launcher's choice.
        assert_eq!(marked(&reg).len(), 1);
        assert!(marked(&reg)[0].starts_with("v0.20.0 — "), "{:?}", lines(&reg));
        // Picked in shadPS4's Start options: that one, as Play starts it.
        reg.config.emulator_settings.entry("shadps4".into()).or_default().version = pick;
        assert!(marked(&reg)[0].starts_with("v0.21.0 — "), "{:?}", lines(&reg));
        assert_eq!(marked(&reg).len(), 1);
        // A pick whose program is gone is named, and the launcher's choice runs.
        reg.config.emulator_settings.entry("shadps4".into()).or_default().version = gone;
        assert!(marked(&reg)[0].starts_with("v0.20.0 — "), "{:?}", lines(&reg));
        assert!(
            lines(&reg).contains(&"picked in its Start options but not found: v0.19.0".to_string()),
            "{:?}",
            lines(&reg)
        );
        // Arguments typed for the launcher itself: it starts the games, no version is marked.
        reg.emulators[0].args = "-d -g {rom}".into();
        assert!(marked(&reg).is_empty(), "{:?}", lines(&reg));
        let mut out = String::new();
        emulators_section(&mut out, &reg);
        assert!(out.contains("its custom arguments start games through the launcher: -d -g {rom}"), "{out}");
    }

    #[test]
    fn steam_installs_say_how_they_start_or_why_they_cant() {
        let mut gone = steam_retroarch(detect::SteamRun::Unusable(NoRuntime::Missing(tool_named("sniper").unwrap())));
        gone.id = "retroarch-steam-2".into();
        gone.problem = detect::Problem::of(&gone.kind);
        let reg = reg_of(vec![steam_retroarch(sniper()), gone]);
        let mut out = String::new();
        emulators_section(&mut out, &reg);
        assert!(out.contains("RetroArch — Steam"), "{out}");
        assert!(out.contains("(Steam app 1118310)"), "{out}");
        assert!(
            out.contains("runs in Steam Linux Runtime 3.0 (/l/steamapps/common/SteamLinuxRuntime_sniper/run)"),
            "{out}"
        );
        assert!(
            out.contains(
                "can't start: Needs Steam Linux Runtime 3.0, which isn't installed. Start RetroArch once from Steam and Steam installs it. Never chosen automatically."
            ),
            "{out}"
        );
    }
}
