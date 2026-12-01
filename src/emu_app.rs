//! Play ▾ → "Play with ▸ <emulator — kind · profile>" (desktop and controller mode): Play, this
//! once with another emulator / profile of the game's console; "Always use this for this game"
//! also makes it the game's own choice (Edit → Installation → Emulator).

use crate::app::AppState;
use crate::emulation::detect::{Emulator, Profile};
use crate::emulation::registry::{self, Registry};
use crate::model::{Game, GameId};
use std::collections::BTreeSet;

/// One "Play with" entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayWith {
    pub emulator: String,
    pub profile: String,
    /// "PCSX2 — Flatpak · Default".
    pub label: String,
    /// What Play uses now.
    pub current: bool,
    pub ready: Ready,
}

/// Can an emulator start games now? Those that can't are still listed, marked, so a choice is
/// never hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    Yes,
    /// An AppImage / program without the executable bit ("Allow it to run").
    NotAllowed,
    /// One added by hand whose program isn't there.
    NotFound,
    /// It can't start ([`Emulator::problem`]: Steam's runtime for it isn't there …).
    CantStart,
}

impl Ready {
    pub fn of(e: &Emulator) -> Ready {
        if e.blocked {
            Ready::NotAllowed
        } else if e.missing {
            Ready::NotFound
        } else if e.problem.is_some() {
            Ready::CantStart
        } else {
            Ready::Yes
        }
    }

    /// "Not allowed to run" / "Program not found" / "Can't start yet": a value beside a menu
    /// line, short enough to fit beside a long one (the help under the menu says the rest, as
    /// desktop mode's "not allowed to run yet" does).
    pub fn note(self) -> Option<&'static str> {
        match self {
            Ready::Yes => None,
            Ready::NotAllowed => Some("Not allowed to run"),
            Ready::NotFound => Some("Program not found"),
            Ready::CantStart => Some("Can't start yet"),
        }
    }
}

/// "PCSX2 — Flatpak · Default": the emulator, how it is installed, the profile.
pub fn choice_label(e: &Emulator, p: &Profile) -> String {
    format!("{} — {} · {}", e.name, e.kind_label(), p.name)
}

/// Every emulator + profile that runs `platform` and that `keep` lets through, the user's own
/// included, in the order found (none marked current). Copies of one emulator (an old AppImage
/// kept next to the new one) would read the same: they say their folder instead ("RPCS3 —
/// RPCS3_old · Default").
fn choices_of(reg: &Registry, platform: &str, keep: impl Fn(&Emulator, &Profile) -> bool) -> Vec<PlayWith> {
    let mut found: Vec<(&Emulator, Profile)> = vec![];
    for emu in &reg.emulators {
        for p in crate::emulation::detect::profiles(emu, &reg.config) {
            if p.supports(platform) && keep(emu, &p) {
                found.push((emu, p));
            }
        }
    }
    let labels: Vec<String> = found.iter().map(|(emu, p)| choice_label(emu, p)).collect();
    let mut out = vec![];
    for (i, (emu, p)) in found.iter().enumerate() {
        let label = if labels.iter().filter(|l| **l == labels[i]).count() > 1 {
            format!("{} · {}", emu.copy_label(), p.name)
        } else {
            labels[i].clone()
        };
        out.push(PlayWith {
            emulator: emu.id.clone(),
            profile: p.id.clone(),
            label,
            current: false,
            ready: Ready::of(emu),
        });
    }
    out
}

/// One emulator with its copies (an old AppImage next to the current one, a backup folder): the
/// same built-in emulator under the same name. Settings lists one row per group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The copy the row stands for: the one a console uses, else the first that doesn't look
    /// like an old one ("_old", "backup", "test").
    pub main: usize,
    pub copies: Vec<usize>,
}

/// Sort emulators into [`Group`]s. `used`: ids a console starts its games with.
pub fn group<'a>(emus: impl IntoIterator<Item = &'a Emulator>, used: &BTreeSet<String>) -> Vec<Group> {
    let emus: Vec<&Emulator> = emus.into_iter().collect();
    let key = |e: &Emulator| -> (String, String) {
        if e.def.is_empty() {
            (format!("custom:{}", e.id), String::new())
        } else {
            (e.def.clone(), e.name.trim().to_lowercase())
        }
    };
    let mut keys: Vec<(String, String)> = vec![];
    let mut members: Vec<Vec<usize>> = vec![];
    for (i, e) in emus.iter().enumerate() {
        let k = key(e);
        match keys.iter().position(|x| *x == k) {
            Some(g) => members[g].push(i),
            None => {
                keys.push(k);
                members.push(vec![i]);
            }
        }
    }
    members
        .into_iter()
        .map(|m| {
            let main = *m
                .iter()
                .min_by_key(|&&i| {
                    let e = emus[i];
                    (!used.contains(&e.id), e.blocked || e.problem.is_some(), e.looks_old(), i)
                })
                .expect("a group has members");
            Group { main, copies: m.into_iter().filter(|&i| i != main).collect() }
        })
        .collect()
}

/// The ids of the copies Settings → Emulation lists each emulator by ([`group`]): with copies
/// of one emulator, the one a console uses, else the first that doesn't look kept aside.
pub fn main_copies(reg: &Registry) -> BTreeSet<String> {
    let mut plain = reg.clone();
    plain.config.platform_emulator.clear();
    let covered: BTreeSet<String> = reg
        .emulators
        .iter()
        .flat_map(|e| crate::emulation::detect::profiles(e, &reg.config))
        .flat_map(|p| p.platforms)
        .collect();
    let used: BTreeSet<String> = covered
        .iter()
        .filter_map(|p| {
            let saved = reg.config.platform_emulator.get(p).map(String::as_str);
            registry::console_pick(reg, p, saved)
                .map(|(e, _)| e)
                .or_else(|| registry::choose(&plain, p, std::path::Path::new(""), None, None, None).map(|(e, _)| e.id))
        })
        .collect();
    group(&reg.emulators, &used).into_iter().map(|g| reg.emulators[g.main].id.clone()).collect()
}

/// The emulators + profiles that can start this game (of its console, and able to open its
/// kind of files: [`registry::opens_kind`]), the one Play uses now first marked. Empty for
/// other games, and when there is nothing to choose between (one way only).
pub fn choices(reg: &Registry, g: &Game) -> Vec<PlayWith> {
    let Some(e) = g.emu.as_ref() else { return vec![] };
    if registry::unplayable_with(Some(reg), g).is_some() {
        return vec![];
    }
    // What Play uses: an emulator Play action's choice, else the game's.
    let now = match g.play_action() {
        Some(a) if a.kind == crate::model::ActionKind::Emulator => registry::action_choice(reg, g, a).ok(),
        Some(_) => None,
        None => registry::choose_for(reg, Some(g), e),
    };
    let mut out = choices_of(reg, &e.platform, |_, p| registry::opens_kind(p, &e.platform, &e.rom));
    for c in &mut out {
        c.current = now.as_ref().is_some_and(|(x, q)| x.id == c.emulator && q.id == c.profile);
    }
    out.sort_by_key(|c| !c.current);
    if out.len() < 2 { vec![] } else { out }
}

/// The emulator Play starts this game with: an emulator Play action's, else the game's.
pub fn play_emulator(reg: &Registry, g: &Game) -> Option<Emulator> {
    let e = g.emu.as_ref()?;
    match g.play_action() {
        Some(a) if a.kind == crate::model::ActionKind::Emulator => {
            registry::action_choice(reg, g, a).ok().map(|(x, _)| x)
        }
        _ => registry::choose_for(reg, Some(g), e).map(|(x, _)| x),
    }
}

/// Set the emulator a console's games start with (Settings → Emulation and controller mode
/// save the same setting): `Some("<emulator>/<profile>")` keeps that one whatever else is
/// installed later, None = automatic. Returns whether it changed.
pub fn set_console_emulator(cfg: &mut crate::config::EmulationConfig, platform: &str, pick: Option<String>) -> bool {
    match pick {
        None => cfg.platform_emulator.remove(platform).is_some(),
        Some(v) if cfg.platform_emulator.get(platform) == Some(&v) => false,
        Some(v) => {
            cfg.platform_emulator.insert(platform.to_string(), v);
            true
        }
    }
}

/// What a console's games start with when the user picked nothing for it (Settings →
/// Emulation's "SkyEmu (automatic)").
pub fn console_automatic(reg: &Registry, platform: &str) -> Option<Emulator> {
    let mut plain = reg.clone();
    plain.config.platform_emulator.remove(platform);
    registry::choose(&plain, platform, std::path::Path::new(""), None, None, None).map(|(e, _)| e)
}

/// A console's emulator lines: every emulator + profile for it, of copies of one emulator only
/// the one Settings → Emulation lists it by ([`main_copies`], as desktop mode's picker). The one
/// its saved choice (`platform_emulator`) stands for is marked current, as Play resolves it
/// ([`registry::console_pick`]; added when it isn't one of them). None marked: its games start
/// with the automatic one.
pub fn console_lines(reg: &Registry, platform: &str, saved: Option<&str>) -> Vec<PlayWith> {
    let main = main_copies(reg);
    let mut lines = choices_of(reg, platform, |e, _| main.contains(&e.id));
    let Some((e, p)) = registry::console_pick(reg, platform, saved) else { return lines };
    match lines.iter_mut().find(|l| l.emulator == e && l.profile == p) {
        Some(l) => l.current = true,
        None => {
            let Some(emu) = reg.emulator(&e) else { return lines };
            let Some(prof) = crate::emulation::detect::profiles(emu, &reg.config).into_iter().find(|x| x.id == p)
            else {
                return lines;
            };
            // A copy that isn't listed otherwise says its folder when it would read the same.
            let mut label = choice_label(emu, &prof);
            if lines.iter().any(|l| l.label == label) {
                label = format!("{} · {}", emu.copy_label(), prof.name);
            }
            lines.push(PlayWith { label, emulator: e, profile: p, current: true, ready: Ready::of(emu) });
        }
    }
    lines
}

/// Play with's first line: what this game starts with without its own choice. It says where
/// that comes from: "SkyEmu (ROM folder's emulator)", "SkyEmu (console's emulator)" (picked for
/// the console, as the game's menu shows it) or "SkyEmu (automatic)" (the best one found). Only
/// for a game that has its own choice (with "Always use this" it goes back to that).
pub fn automatic_choice(reg: &Registry, g: &Game) -> Option<PlayWith> {
    let e = g.emu.as_ref()?;
    let own = [&g.edits.emulator, &g.edits.emulator_profile]
        .iter()
        .any(|s| s.as_deref().is_some_and(|s| !s.trim().is_empty()));
    if !own || registry::unplayable_with(Some(reg), g).is_some() {
        return None;
    }
    let mut plain = g.clone();
    plain.edits = crate::emulation::options::always_use(&g.edits, "", "");
    let (emu, p) = registry::choose_for(reg, Some(&plain), e)?;
    let folder = reg.config.rom_folders.get(&e.folder).map(|f| f.emulator.trim());
    let console =
        registry::console_pick(reg, &e.platform, reg.config.platform_emulator.get(&e.platform).map(|s| s.as_str()));
    let from = if folder == Some(emu.id.as_str()) {
        "ROM folder's emulator"
    } else if console.is_some_and(|(x, _)| x == emu.id) {
        "console's emulator"
    } else {
        "automatic"
    };
    Some(PlayWith {
        label: format!("{} ({from})", emu.name_among(&reg.emulators)),
        emulator: emu.id,
        profile: p.id,
        current: false,
        ready: Ready::Yes,
    })
}

/// The lines of "Choose what to play" for `g` against the published registry (empty: Play has
/// one way only).
pub fn play_entries_now(g: &Game) -> Vec<registry_roms::Entry> {
    registry_roms::entries(registry::current().as_deref(), g)
}

use crate::emulation::roms as registry_roms;

/// What Play changes in (a copy of) the game before starting it: the line picked in "Choose
/// what to play", else the one remembered with "Always use this" when it is still offered.
pub fn apply_play_choice(game: &mut Game, picked: Option<&crate::model::PlayChoice>) {
    let c = match picked {
        Some(c) => Some(c.clone()),
        None if game.edits.play_default.is_some() => registry_roms::remembered(game, &play_entries_now(game)),
        None => None,
    };
    if let Some(c) = c {
        registry_roms::apply(game, &c);
    }
}

impl AppState {
    /// Per frame: the one-time check of a config from before found the folders named
    /// "Emulators" on the drives its emulators came from — they become emulator folders
    /// (Settings → Emulation), so nothing disappears. Saved once.
    pub(crate) fn poll_emulator_dirs(&mut self) {
        let Some(dirs) = registry::take_migration() else { return };
        let e = &mut self.config.emulation;
        if e.emulator_dirs_checked {
            return;
        }
        for d in dirs {
            if !e.emulator_dirs.contains(&d) {
                e.emulator_dirs.push(d);
            }
        }
        e.emulator_dirs_checked = true;
        self.save_config();
        self.refresh_emulation(false);
    }

    /// Play from a UI: with several ways to play and none remembered, the lines to ask about
    /// (the UI shows "Choose what to play"); else the game starts (None).
    pub fn play_or_choose(&mut self, id: GameId) -> Option<Vec<registry_roms::Entry>> {
        let g = self.library.get(id)?;
        let entries = play_entries_now(g);
        if entries.len() >= 2 && registry_roms::remembered(g, &entries).is_none() {
            return Some(entries);
        }
        self.launch(id);
        None
    }

    /// Start one line of "Choose what to play" (`always`: from now on without asking).
    pub fn launch_choice(&mut self, id: GameId, choice: crate::model::PlayChoice, always: bool) {
        let Some(g) = self.library.get(id) else { return };
        if always {
            let label = play_entries_now(g).into_iter().find(|e| e.choice == choice).map(|e| e.label);
            let game = g.display_name().to_string();
            let mut e = g.edits.clone();
            e.play_default = Some(choice.clone());
            self.set_edits(id, e);
            if let Some(l) = label {
                self.notify(format!("Play starts “{l}” for {game} from now on (Play ▾ → Ask every time)"));
            }
        }
        self.switch.windowed = None;
        self.switch.play_with = None;
        self.switch.play_choice = Some((id, choice));
        self.start_game(id, None);
    }

    /// Fold the library entries of files game `id` lists as its ROMs into it (emu_app.rs,
    /// db/emu_roms.rs).
    pub fn fold_claimed_roms(&mut self, id: GameId, announce: bool) {
        match self.db.fold_claimed_roms(id) {
            Ok(0) => {}
            Ok(_) if !announce => self.reload_library(),
            Ok(n) => {
                self.reload_library();
                let name = self.library.get(id).map(|g| g.display_name().to_string()).unwrap_or_default();
                self.notify(if n == 1 {
                    format!("Its separate entry is now part of {name}")
                } else {
                    format!("{n} separate entries are now part of {name}")
                });
            }
            Err(e) => log::warn!("fold ROMs into {id}: {e:#}"),
        }
    }

    /// Right-click → "Add to another game as a ROM…": `from`'s file becomes one more ROM of
    /// `to` (its entry then folds into `to`).
    pub fn add_as_rom(&mut self, from: GameId, to: GameId) {
        let (Some(f), Some(t)) = (self.library.get(from), self.library.get(to)) else { return };
        let Some(fe) = f.emu.as_ref() else { return };
        let mut list = registry_roms::effective(t);
        let path = registry_roms::stored(&fe.rom, t.install_dir.as_deref());
        let already = registry_roms::list(t).iter().any(|r| r.path == fe.rom);
        let (fname, tname) = (f.display_name().to_string(), t.display_name().to_string());
        if !already {
            list.push(crate::model::GameRom { name: fname.clone(), path });
        }
        let mut e = t.edits.clone();
        e.roms = registry_roms::to_store(&list);
        self.save_edits(to, e, false);
        self.notify(format!("{fname} is now a ROM of {tname} (Edit → Installation)"));
    }

    /// Play ▾ → "Ask every time": forget the remembered line.
    pub fn forget_play_choice(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        if g.edits.play_default.is_none() {
            return;
        }
        let mut e = g.edits.clone();
        e.play_default = None;
        self.set_edits(id, e);
        self.notify("Play asks what to play again");
    }

    /// "Allow it to run": mark the AppImage executable (the user clicked), then look again.
    /// Returns whether it can run now (false: the notification says why).
    pub fn allow_emulator_to_run(&mut self, e: &Emulator) -> bool {
        let Some(path) = e.program_path().map(std::path::Path::to_path_buf) else { return false };
        if self.no_launch {
            self.notify(format!("Skipped (screenshot run): allow {} to run", e.name));
            return false;
        }
        match crate::emulation::detect::allow_to_run(&path) {
            Ok(()) => {
                self.notify(format!("{} can run now", e.name));
                registry::mark_allowed(&e.id);
                self.refresh_emulation(true);
                true
            }
            Err(err) => {
                self.notify_error(format!("Couldn't allow {} to run: {err}", e.name));
                false
            }
        }
    }

    /// Play with's first line ([`automatic_choice`]): play with what the game starts with
    /// without its own choice (`always`: from now on, its own choice is forgotten).
    pub fn launch_automatic(&mut self, id: GameId, always: bool) {
        let Some(g) = self.library.get(id) else { return };
        if !always {
            if let Some(c) = registry::current().and_then(|r| automatic_choice(&r, g)) {
                self.launch_with(id, &c.emulator, &c.profile, false);
            }
            return;
        }
        let e = crate::emulation::options::always_use(&g.edits, "", "");
        let game = g.display_name().to_string();
        self.set_edits(id, e);
        self.notify(format!("{game} starts with its console's emulator again"));
        self.switch.windowed = None;
        self.switch.play_choice = None;
        self.switch.play_with = None;
        self.start_game(id, None);
    }

    /// Play with `emulator` / `profile` this once (`always`: from now on, saved as the game's
    /// choice). Goes through Play's usual path (one game at a time, scripts, playtime).
    pub fn launch_with(&mut self, id: GameId, emulator: &str, profile: &str, always: bool) {
        let Some(g) = self.library.get(id) else { return };
        if always {
            let e = crate::emulation::options::always_use(&g.edits, emulator, profile);
            let name = registry::current()
                .and_then(|r| r.emulator(emulator).map(|x| x.label_in_text()))
                .unwrap_or_else(|| emulator.to_string());
            let game = g.display_name().to_string();
            self.set_edits(id, e);
            self.notify(format!("{game} uses {name} from now on (Edit → Installation)"));
            // This Play uses it too (also when the Play action is the user's own program).
        }
        self.switch.windowed = None;
        self.switch.play_choice = None;
        self.switch.play_with = Some((id, emulator.to_string(), profile.to_string()));
        self.start_game(id, None);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::emulation::detect::InstallKind;
    use crate::model::EmuRef;

    fn emu(id: &str, kind: InstallKind) -> Emulator {
        Emulator {
            id: id.into(),
            def: "pcsx2".into(),
            name: "PCSX2".into(),
            kind,
            how: String::new(),
            user: false,
            cores: vec![],
            args: String::new(),
            auto: true,
            blocked: false,
            missing: false,
            problem: None,
            replaces: vec![],
            launcher: None,
        }
    }

    #[test]
    fn several_play_actions_ask_and_always_use_remembers() {
        use crate::edit_app::NewGame;
        use crate::model::{ActionKind, GameAction};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = st.add_game(NewGame { name: "Two ways".into(), ..Default::default() }).unwrap();
        let sh = |name: &str, file: &std::path::Path| GameAction {
            name: name.into(),
            kind: ActionKind::Command,
            path: "sh".into(),
            args: format!("-c {}", crate::launch::shell_quote(&format!("touch '{}'", file.display()))),
            play: true,
            ..Default::default()
        };
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let mut e = st.library.get(id).unwrap().edits.clone();
        e.actions = vec![sh("Normal", &a), sh("Online", &b)];
        st.set_edits(id, e);
        // Both stay Play actions (no "at most one" any more), and Play asks.
        assert_eq!(st.library.get(id).unwrap().edits.actions.iter().filter(|a| a.play).count(), 2);
        let entries = st.play_or_choose(id).expect("Play asks");
        assert_eq!(entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Normal", "Online"]);
        assert!(!a.exists() && !b.exists(), "nothing started while asking");
        let wait =
            |st: &mut AppState| assert!(st.poll_until(Duration::from_secs(15), |s| s.launcher.running().is_none()));
        st.launch_choice(id, entries[1].choice.clone(), true);
        wait(&mut st);
        assert!(b.exists() && !a.exists(), "the second one ran");
        assert_eq!(st.library.get(id).unwrap().play_count, 1, "it counts as play");
        std::fs::remove_file(&b).unwrap();
        // Remembered: Play starts it without asking, also from places without a UI (tray).
        assert!(st.play_or_choose(id).is_none());
        wait(&mut st);
        assert!(b.exists() && !a.exists());
        std::fs::remove_file(&b).unwrap();
        st.launch(id);
        wait(&mut st);
        assert!(b.exists() && !a.exists());
        // Ask every time: asks again; plain Play without a UI runs the first.
        st.forget_play_choice(id);
        assert!(st.play_or_choose(id).is_some());
        st.launch(id);
        wait(&mut st);
        assert!(a.exists());
    }

    /// mGBA found, and SkyEmu added by hand (no built-in it follows) with a profile for GBA.
    pub(crate) fn gba_registry() -> Registry {
        let mut mgba = emu("mgba", InstallKind::Binary { path: "/usr/bin/mgba-qt".into() });
        (mgba.def, mgba.name) = ("mgba".into(), "mGBA".into());
        let mut sky = emu("skyemu", InstallKind::Binary { path: "/e/gba/SkyEmu".into() });
        (sky.def, sky.name, sky.user, sky.auto) = (String::new(), "SkyEmu".into(), true, false);
        let mut config = crate::config::EmulationConfig::detect_nothing();
        config.profiles.insert(
            "skyemu/default".into(),
            crate::config::ProfileEntry {
                name: "Default".into(),
                emulator: "skyemu".into(),
                platforms: vec!["nintendo_gameboyadvance".into()],
                extensions: ["gba", "agb", "mb", "elf", "bin", "zip", "7z"].map(String::from).to_vec(),
                args: "{rom}".into(),
                ..Default::default()
            },
        );
        Registry { emulators: vec![mgba, sky], config, home: "/home/u".into() }
    }

    pub(crate) fn gba_game() -> Game {
        let mut g = Game::blank("Test Quest");
        g.id = 7;
        g.emu = Some(EmuRef {
            platform: "nintendo_gameboyadvance".into(),
            rom: "/roms/gba/Test Quest (Europe).gba".into(),
            ..Default::default()
        });
        g
    }

    #[test]
    fn an_emulator_added_by_hand_is_offered_also_when_it_cannot_start_yet() {
        let mut reg = gba_registry();
        let g = gba_game();
        let lines = |reg: &Registry| -> Vec<(String, bool)> {
            choices(reg, &g).into_iter().map(|c| (c.emulator, c.current)).collect()
        };
        // Added by hand: what Play uses (it ranks first), mGBA the other choice.
        assert_eq!(lines(&reg), [("skyemu".to_string(), true), ("mgba".to_string(), false)]);
        // Not allowed to run yet: Play uses mGBA, and SkyEmu is still there to pick.
        reg.emulators[1].blocked = true;
        assert_eq!(lines(&reg), [("mgba".to_string(), true), ("skyemu".to_string(), false)]);
        // Its program is gone: the same.
        reg.emulators[1].blocked = false;
        reg.emulators[1].missing = true;
        assert_eq!(lines(&reg), [("mgba".to_string(), true), ("skyemu".to_string(), false)]);
    }

    #[test]
    fn play_with_goes_back_to_the_automatic_emulator() {
        let reg = gba_registry();
        let mut g = gba_game();
        // No choice of its own: nothing to go back to.
        assert!(automatic_choice(&reg, &g).is_none());
        g.edits.emulator = Some("mgba".into());
        let c = automatic_choice(&reg, &g).expect("offered");
        assert_eq!((c.label.as_str(), c.emulator.as_str()), ("SkyEmu (automatic)", "skyemu"));
        // The console's choice: the line says so (the game's menu calls it plain "mGBA", not
        // "automatic").
        let mut reg2 = reg.clone();
        reg2.config.platform_emulator.insert("nintendo_gameboyadvance".into(), "mgba/default".into());
        g.edits.emulator = Some("skyemu".into());
        assert_eq!(automatic_choice(&reg2, &g).map(|c| c.label).as_deref(), Some("mGBA (console's emulator)"));
        // Also when the console's pick is the one that would be automatic anyway.
        reg2.config.platform_emulator.insert("nintendo_gameboyadvance".into(), "skyemu/default".into());
        g.edits.emulator = Some("mgba".into());
        assert_eq!(automatic_choice(&reg2, &g).map(|c| c.label).as_deref(), Some("SkyEmu (console's emulator)"));
        // A ROM folder's choice comes before the console's.
        let mut reg3 = reg2.clone();
        reg3.config.rom_folders.insert(
            "f1".into(),
            crate::config::RomFolder { emulator: "mgba".into(), path: "/roms".into(), ..Default::default() },
        );
        let mut in_folder = g.clone();
        in_folder.emu.as_mut().unwrap().folder = "f1".into();
        in_folder.edits.emulator = Some("skyemu".into());
        assert_eq!(
            automatic_choice(&reg3, &in_folder).map(|c| c.label).as_deref(),
            Some("mGBA (ROM folder's emulator)")
        );
        // With "Always use this": the game's own choice is forgotten.
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let id = st.add_game(crate::edit_app::NewGame { name: "Test Quest".into(), ..Default::default() }).unwrap();
        let mut e = st.library.get(id).unwrap().edits.clone();
        (e.emulator, e.emulator_profile) = (Some("mgba".into()), Some("default".into()));
        st.set_edits(id, e);
        st.launch_automatic(id, true);
        let e = &st.library.get(id).unwrap().edits;
        assert_eq!((e.emulator.as_deref(), e.emulator_profile.as_deref()), (None, None));
    }

    #[test]
    fn lines_that_cannot_start_say_why() {
        let mut reg = gba_registry();
        let g = gba_game();
        let ready = |reg: &Registry| -> Vec<Ready> { choices(reg, &g).into_iter().map(|c| c.ready).collect() };
        assert_eq!(ready(&reg), [Ready::Yes, Ready::Yes]);
        reg.emulators[1].blocked = true;
        assert_eq!(ready(&reg), [Ready::Yes, Ready::NotAllowed]);
        assert_eq!(Ready::NotAllowed.note(), Some("Not allowed to run"));
        reg.emulators[1].blocked = false;
        reg.emulators[1].missing = true;
        assert_eq!(ready(&reg), [Ready::Yes, Ready::NotFound]);
        assert_eq!(Ready::NotFound.note(), Some("Program not found"));
    }

    #[test]
    fn two_installs_side_by_side_are_both_offered() {
        let reg = Registry {
            emulators: vec![
                emu("pcsx2", InstallKind::Flatpak { app_id: "net.pcsx2.PCSX2".into() }),
                emu("pcsx2-appimage", InstallKind::AppImage { path: "/apps/pcsx2-nightly.AppImage".into() }),
            ],
            config: crate::config::EmulationConfig::detect_nothing(),
            home: "/home/u".into(),
        };
        let mut g = Game::blank("Biohazard Outbreak");
        g.emu = Some(EmuRef {
            platform: "sony_playstation2".into(),
            rom: "/roms/ps2/bio.iso".into(),
            ..Default::default()
        });
        let c = choices(&reg, &g);
        assert_eq!(c.len(), 2);
        assert!(c[0].current);
        assert_eq!(c[0].label, "PCSX2 — Flatpak · Default");
        assert_eq!(c[1].label, "PCSX2 — AppImage · Default");
        g.edits.emulator = Some("pcsx2-appimage".into());
        let c = choices(&reg, &g);
        assert_eq!(c[0].emulator, "pcsx2-appimage");
        assert!(c[0].current && !c[1].current);
        // Not emulated: nothing.
        assert!(choices(&reg, &Game::blank("x")).is_empty());
    }

    #[test]
    fn play_with_offers_only_the_profiles_that_open_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let vita3k = |id: &str, path: &str| {
            let mut e = emu(id, InstallKind::AppImage { path: path.into() });
            (e.def, e.name) = ("vita3k".into(), "Vita3K".into());
            e
        };
        let reg = Registry {
            emulators: vec![
                vita3k("vita3k", "/e/Vita3K/Vita3K.AppImage"),
                vita3k("vita3k-2", "/e/Old/Vita3K.AppImage"),
            ],
            config: crate::config::EmulationConfig::detect_nothing(),
            home: dir.path().into(),
        };
        let installed = dir.path().join(".local/share/Vita3K/Vita3K/ux0/app/PCSG00291");
        crate::test_support::write_file(&installed.join("eboot.bin"), b"SCE");
        let vpk = dir.path().join("ROMs/psvita/Some Game.vpk");
        crate::test_support::write_file(&vpk, b"PK");
        let mut g = Game::blank("Amagami");
        let profiles = |g: &Game| -> Vec<(String, String)> {
            choices(&reg, g).into_iter().map(|c| (c.emulator, c.profile)).collect()
        };
        let both = |p: &str| [("vita3k".to_string(), p.to_string()), ("vita3k-2".to_string(), p.to_string())];
        g.emu = Some(EmuRef {
            platform: "sony_vita".into(),
            rom: installed,
            serial: Some("PCSG00291".into()),
            ..Default::default()
        });
        assert_eq!(profiles(&g), both("installed"));
        g.emu = Some(EmuRef { platform: "sony_vita".into(), rom: vpk, ..Default::default() });
        assert_eq!(profiles(&g), both("default"));
    }

    #[test]
    fn copies_of_one_emulator_say_their_folder_and_names_are_the_ones_given() {
        let ai = |p: &str| InstallKind::AppImage { path: p.into() };
        let mut ryu = emu("eden", ai("/e/Ryujinx/Ryujinx.AppImage"));
        (ryu.def, ryu.name) = ("eden".into(), "Ryujinx".into());
        let reg = Registry {
            emulators: vec![
                emu("pcsx2", ai("/e/PCSX2/pcsx2.AppImage")),
                emu("pcsx2-appimage", ai("/e/PCSX2_old/pcsx2.AppImage")),
                ryu,
            ],
            config: crate::config::EmulationConfig::detect_nothing(),
            home: "/home/u".into(),
        };
        let mut g = Game::blank("Okami");
        g.emu = Some(EmuRef {
            platform: "sony_playstation2".into(),
            rom: "/roms/ps2/okami.iso".into(),
            ..Default::default()
        });
        let labels: Vec<String> = choices(&reg, &g).into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["PCSX2 — pcsx2.AppImage · Default", "PCSX2 — PCSX2_old · Default"]);
        // A Ryujinx added "based on" Eden is Ryujinx in Play with too.
        g.emu =
            Some(EmuRef { platform: "nintendo_switch".into(), rom: "/roms/switch/z.nsp".into(), ..Default::default() });
        let mut reg2 = reg.clone();
        let mut eden = emu("eden-2", ai("/e/Eden/Eden.AppImage"));
        (eden.def, eden.name) = ("eden".into(), "Eden".into());
        reg2.emulators.push(eden);
        let labels: Vec<String> = choices(&reg2, &g).into_iter().map(|c| c.label).collect();
        assert!(
            labels.iter().any(|l| l.starts_with("Ryujinx — ")) && labels.iter().any(|l| l.starts_with("Eden — ")),
            "{labels:?}"
        );
    }
}
