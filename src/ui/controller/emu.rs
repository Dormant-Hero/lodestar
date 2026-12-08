//! Emulated games in controller mode: the quick menu's "Play in a window", "Play with…" (another
//! emulator / profile, once or from now on) and "<Emulator> settings…" (the emulator's own
//! window, no game: controls, graphics, firmware).

use super::menu::{Act, Item, Menu, MenuKind};
use crate::app::AppState;
use crate::config::EmulationConfig;
use crate::emu_app::Ready;
use crate::emulation::detect::Emulator;
use crate::emulation::registry::{self, Registry};
use crate::model::{Game, GameId};

/// The emulator `g` starts with: the published choice (per game > per folder > per console >
/// first that runs it), else the one picked when the ROM was scanned.
pub(super) fn game_emulator(reg: &Registry, g: &Game) -> Option<Emulator> {
    let e = g.emu.as_ref()?;
    if let Some(x) = crate::emu_app::play_emulator(reg, g) {
        return Some(x);
    }
    let pick = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let (want_emu, want_profile) = (pick(&g.edits.emulator), pick(&g.edits.emulator_profile));
    let folder = reg.config.rom_folders.get(&e.folder);
    if let Some((emu, _)) =
        registry::choose(reg, &e.platform, &e.rom, want_emu.as_deref(), want_profile.as_deref(), folder)
    {
        return Some(emu);
    }
    let id = want_emu.as_deref().unwrap_or(&e.emulator);
    reg.emulators.iter().find(|x| !id.is_empty() && x.id == id).cloned()
}

/// Where a game comes from, for the menu subtitle and details line: an emulated game's console
/// ("Sony PlayStation 2") rather than "Emulators".
pub(super) fn source_label(g: &Game) -> String {
    match g.emu.as_ref().filter(|e| !e.platform.is_empty()) {
        Some(e) => crate::library::platform_label(&e.platform),
        None => g.source_name().to_string(),
    }
}

/// Quick-menu entries after Play for an emulated game (none for other games, or while no
/// emulator is found: Play then says what is missing). `cfg`: the settings as saved now (the
/// published registry follows them a moment later).
pub(super) fn quick_items(reg: Option<&Registry>, g: &Game, cfg: &EmulationConfig) -> Vec<Item> {
    let Some(emu) = reg.filter(|_| g.emu.is_some()).and_then(|r| game_emulator(r, g)) else {
        return vec![];
    };
    let mut v = vec![Item::action("Play in a window", Act::PlayWindowed(g.id))];
    if reg.is_some_and(|r| !crate::emu_app::choices(r, g).is_empty()) {
        v.push(Item::action("Play with…", Act::PlayWithMenu(g.id)));
    }
    // The console's emulator as the line for it names it, when that line is shown.
    let mut console = None;
    if let (Some(r), Some(e)) = (reg, g.emu.as_ref()) {
        let saved = cfg.platform_emulator.get(&e.platform).map(String::as_str);
        let lines = crate::emu_app::console_lines(r, &e.platform, saved);
        if lines.len() >= 2 {
            let now = match lines.iter().find(|l| l.current) {
                Some(l) => {
                    let name = listed_name(r, &lines, &l.emulator);
                    console = Some((l.emulator.clone(), name.clone()));
                    name
                }
                None => {
                    console = crate::emu_app::console_automatic(r, &e.platform)
                        .map(|a| (a.id.clone(), listed_name(r, &lines, &a.id)));
                    automatic_label(r, &e.platform, &lines)
                }
            };
            v.push(
                Item::value(format!("Emulator for {} games", console_name(&e.platform)), now, Act::ConsoleEmulatorMenu(g.id))
                    .with_help("Every game of this console starts with it, unless the game has its own (Play with… → Always use this for this game). Desktop mode shows the same choice in Settings → Emulation."),
            );
        }
    }
    // Named as the line above names it when it is the same emulator, else among all of them.
    let name = match console {
        Some((id, name)) if id == emu.id => name,
        _ => emu.name_among(reg.map(|r| r.emulators.as_slice()).unwrap_or_default()),
    };
    v.push(Item::action(format!("{name} settings…"), Act::OpenEmulator(g.id)));
    v
}

/// "Game Boy Advance" (the console's short name).
fn console_name(platform: &str) -> String {
    crate::emulation::platforms::by_id(platform)
        .map_or_else(|| platform.to_string(), |p| crate::emulation::console_label(p).to_string())
}

/// An emulator's name among the console picker's `lines`, as those lines name it: "mGBA" when no
/// other copy of it is listed, else its folder too ("mGBA — mGBA_old").
fn listed_name(reg: &Registry, lines: &[crate::emu_app::PlayWith], id: &str) -> String {
    let listed = reg.emulators.iter().filter(|o| lines.iter().any(|l| l.emulator == o.id));
    reg.emulator(id).map_or_else(|| id.to_string(), |e| e.name_among(listed))
}

/// "SkyEmu (automatic)": what the console's games start with when nothing is picked for it,
/// named as the picker's `lines` name it.
fn automatic_label(reg: &Registry, platform: &str, lines: &[crate::emu_app::PlayWith]) -> String {
    match crate::emu_app::console_automatic(reg, platform) {
        Some(e) => format!("{} (automatic)", listed_name(reg, lines, &e.id)),
        None => "Automatic".to_string(),
    }
}

/// The console picker: "SkyEmu (automatic)", then every emulator + profile for the console
/// (the one its games start with says "Current"; ones that can't start say why).
pub(super) fn console_items(reg: &Registry, id: GameId, platform: &str, saved: Option<&str>) -> Vec<Item> {
    let lines = crate::emu_app::console_lines(reg, platform, saved);
    let automatic = !lines.iter().any(|l| l.current);
    let mark = |b: bool| if b { "Current" } else { "" };
    let mut v = vec![
        Item::value(automatic_label(reg, platform, &lines), mark(automatic), Act::SetConsoleEmulator(id, None))
            .with_help("The best one found; it follows what you install."),
    ];
    for c in lines {
        let value = if c.current { "Current" } else { c.ready.note().unwrap_or("") };
        let pick = registry::choice_value(&c.emulator, &c.profile);
        let item = Item::value(c.label, value, Act::SetConsoleEmulator(id, Some(pick)));
        v.push(match c.ready {
            Ready::Yes => item.with_help("Always this one, also when you install others."),
            Ready::NotAllowed => item.with_help("It's not allowed to run yet. A allows it to run and picks it."),
            Ready::NotFound => {
                item.with_help("Its program isn't where it was. Change it in desktop mode: Settings → Emulation.")
            }
            Ready::CantStart => item.with_help(cant_start_help(reg, &c.emulator)),
        });
    }
    v
}

/// What a line of an emulator that can't start says ([`Ready::CantStart`]): why, in plain words.
fn cant_start_help(reg: &Registry, emu: &str) -> String {
    reg.emulator(emu)
        .and_then(|e| e.problem.as_ref().map(|p| p.message(&e.name, None)))
        .unwrap_or_else(|| "It can't start yet. Settings → Emulation in desktop mode says why.".into())
}

/// Act::ConsoleEmulatorMenu (`reg`: the published registry).
pub(super) fn open_console_emulator(
    ui: &mut super::ControllerUi,
    st: &mut AppState,
    reg: Option<&Registry>,
    id: GameId,
    now: f64,
) {
    let Some(pf) = st.library.get(id).and_then(|g| g.emu.as_ref()).map(|e| e.platform.clone()) else { return };
    let Some(reg) = reg else { return };
    let saved = st.config.emulation.platform_emulator.get(&pf).cloned();
    let items = console_items(reg, id, &pf, saved.as_deref());
    let title = format!("Emulator for {} games", console_name(&pf));
    ui.menus.push(on_current(Menu::new(MenuKind::ConsoleEmulator(id), title, items, now)));
}

/// The cursor starts on the line that says "Current" (A straight away keeps what is used now).
fn on_current(mut m: Menu) -> Menu {
    if let Some(sel) = m.items.iter().position(|i| i.value.as_deref() == Some("Current")) {
        m.sel = sel;
    }
    m
}

/// Act::SetConsoleEmulator: save the console's emulator (the setting desktop mode's Settings →
/// Emulation shows), then back to the game's menu. One that isn't allowed to run yet is allowed
/// first; one whose program is gone says so, and nothing changes. `reg`: the published registry.
pub(super) fn set_console_emulator(
    ui: &mut super::ControllerUi,
    st: &mut AppState,
    reg: Option<&Registry>,
    id: GameId,
    pick: Option<String>,
) {
    set_console_emulator_with(ui, st, reg, id, pick, registry::publish_console_choices);
}

/// [`set_console_emulator`], the saved choices handed to `publish` (the app publishes them at
/// once, so the game's menu and Play use the new emulator before detection is done).
pub(super) fn set_console_emulator_with(
    ui: &mut super::ControllerUi,
    st: &mut AppState,
    reg: Option<&Registry>,
    id: GameId,
    pick: Option<String>,
    publish: impl FnOnce(&EmulationConfig),
) {
    let Some(pf) = st.library.get(id).and_then(|g| g.emu.as_ref()).map(|e| e.platform.clone()) else { return };
    let picked = pick.as_deref().and_then(|v| reg?.emulator(v.split('/').next()?).cloned());
    if let Some(e) = picked.as_ref().filter(|e| e.missing) {
        st.notify_error(format!("{} — change it in desktop mode (Settings → Emulation)", registry::gone(e)));
        return;
    }
    if let Some(e) = &picked
        && let Some(p) = &e.problem
    {
        st.notify_error(p.message(&e.name, Some(&e.label_in_text())));
        return;
    }
    if let Some(e) = picked.as_ref().filter(|e| e.blocked)
        && !st.allow_emulator_to_run(e)
    {
        return;
    }
    if crate::emu_app::set_console_emulator(&mut st.config.emulation, &pf, pick) {
        st.save_config();
        publish(&st.config.emulation);
        let saved = st.config.emulation.platform_emulator.get(&pf).map(String::as_str);
        let lines = reg.map(|r| crate::emu_app::console_lines(r, &pf, saved)).unwrap_or_default();
        let name = match &picked {
            Some(e) => reg.map_or_else(|| e.name.clone(), |r| listed_name(r, &lines, &e.id)),
            None => reg.map_or_else(|| "Automatic".to_string(), |r| automatic_label(r, &pf, &lines)),
        };
        st.notify(format!("{} games start with {name}", console_name(&pf)));
    }
    ui.menus.pop();
    ui.refresh_game_options(st, id);
}

fn always_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_ctl_play_with_always", id))
}

/// Is "Always use this for this game" on in the Play with list?
pub(super) fn always(st: &AppState, id: GameId) -> bool {
    st.ctx().data(|d| d.get_temp::<bool>(always_id(id))).unwrap_or(false)
}

/// The Play with list: one line per emulator + profile (the current one says so), then the
/// "Always use this for this game" switch. `reg`: the published registry.
pub(super) fn play_with_items(st: &AppState, reg: Option<&Registry>, id: GameId) -> Vec<Item> {
    let Some(g) = st.library.get(id) else { return vec![] };
    let Some(reg) = reg else { return vec![] };
    let mut v: Vec<Item> = crate::emu_app::automatic_choice(reg, g)
        .map(|c| {
            Item::value(c.label, "", Act::PlayWithAutomatic(id)).with_help(
                "What this game starts with without its own choice. With “Always use this” on, it goes back to that.",
            )
        })
        .into_iter()
        .collect();
    v.extend(crate::emu_app::choices(reg, g).into_iter().map(|c| play_with_item(reg, id, c)));
    if !v.is_empty() {
        v.push(Item::value(
            "Always use this for this game",
            if always(st, id) { "On" } else { "Off" },
            Act::ToggleAlwaysUse(id),
        ));
    }
    v
}

/// One line of Play with: "Current", or why it can't start yet (A then says what to do).
fn play_with_item(reg: &Registry, id: GameId, c: crate::emu_app::PlayWith) -> Item {
    let value = if c.current { "Current" } else { c.ready.note().unwrap_or("") };
    let help = (c.ready == Ready::CantStart).then(|| cant_start_help(reg, &c.emulator));
    let item = Item::value(c.label, value, Act::PlayWith(id, c.emulator, c.profile));
    match c.ready {
        Ready::Yes => item,
        Ready::NotAllowed => item.with_help("It's not allowed to run yet. A allows it to run and plays the game."),
        Ready::NotFound => {
            item.with_help("Its program isn't where it was. Change it in desktop mode: Settings → Emulation.")
        }
        Ready::CantStart => item.with_help(help.unwrap_or_default()),
    }
}

/// Act::PlayWith: play with that emulator + profile (from now on when "Always" is on). One that
/// isn't allowed to run yet is allowed first; one whose program is gone says so, and nothing
/// changes. `reg`: the published registry.
pub(super) fn play_with(
    ui: &mut super::ControllerUi,
    st: &mut AppState,
    reg: Option<&Registry>,
    id: GameId,
    emu: &str,
    profile: &str,
) {
    let found = reg.and_then(|r| r.emulator(emu).cloned());
    if let Some(e) = found.as_ref().filter(|e| e.missing) {
        st.notify_error(format!("{} — change it in desktop mode (Settings → Emulation)", registry::gone(e)));
        return;
    }
    if let Some(e) = &found
        && let Some(p) = &e.problem
    {
        st.notify_error(p.message(&e.name, Some(&e.label_in_text())));
        return;
    }
    let always = always(st, id);
    ui.close_menus(st);
    // Not allowed after all (it failed, or a screenshot run): the notification says why.
    if let Some(e) = found.as_ref().filter(|e| e.blocked)
        && !st.allow_emulator_to_run(e)
    {
        return;
    }
    st.launch_with(id, emu, profile, always);
}

/// Act::PlayWithMenu (`reg`: the published registry).
pub(super) fn open_play_with(
    ui: &mut super::ControllerUi,
    st: &mut AppState,
    reg: Option<&Registry>,
    id: GameId,
    now: f64,
) {
    st.ctx().data_mut(|d| d.remove::<bool>(always_id(id)));
    let name = crate::ui::game_name(st, id);
    let items = play_with_items(st, reg, id);
    if items.is_empty() {
        st.notify("No other emulator for this game");
        return;
    }
    ui.menus.push(on_current(Menu::new(MenuKind::PlayWith(id), "Play with", items, now).with_subtitle(name)));
}

/// Act::ToggleAlwaysUse: flip the switch and redraw the list (the cursor stays).
pub(super) fn toggle_always(ui: &mut super::ControllerUi, st: &mut AppState, id: GameId) {
    let on = !always(st, id);
    st.ctx().data_mut(|d| d.insert_temp(always_id(id), on));
    let items = play_with_items(st, registry::current().as_deref(), id);
    for m in ui.menus.iter_mut().filter(|m| m.kind == MenuKind::PlayWith(id)) {
        m.replace_items(items.clone());
    }
}

fn choose_always_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_ctl_choose_always", id))
}

/// Is "Always use this for this game" on in "Choose what to play"?
pub(super) fn choose_always(st: &AppState, id: GameId) -> bool {
    st.ctx().data(|d| d.get_temp::<bool>(choose_always_id(id))).unwrap_or(false)
}

fn choose_items(st: &AppState, id: GameId, entries: &[crate::emulation::roms::Entry]) -> Vec<Item> {
    let mut v: Vec<Item> =
        entries.iter().map(|e| Item::action(e.label.clone(), Act::PlayChoice(id, e.choice.clone()))).collect();
    if crate::emulation::roms::is_disc_choice(entries) {
        return v;
    }
    v.push(Item::value(
        "Always use this for this game",
        if choose_always(st, id) { "On" } else { "Off" },
        Act::ToggleChooseAlways(id),
    ));
    v
}

/// Play (A on a game, the game menu's Play): start it, or, when it has several ways to play
/// and none is remembered, "Choose what to play" or "Choose disc" (A starts a line, B goes back).
pub(super) fn play_or_choose(ui: &mut super::ControllerUi, st: &mut AppState, id: GameId, now: f64) {
    ui.close_menus(st);
    if let Some(entries) = st.play_or_choose(id) {
        st.ctx().data_mut(|d| d.remove::<bool>(choose_always_id(id)));
        let name = crate::ui::game_name(st, id);
        let items = choose_items(st, id, &entries);
        let title =
            if crate::emulation::roms::is_disc_choice(&entries) { "Choose disc" } else { "Choose what to play" };
        ui.menus.push(Menu::new(MenuKind::ChoosePlay(id), title, items, now).with_subtitle(name));
    }
}

/// Act::ToggleChooseAlways: flip the switch and redraw the list (the cursor stays).
pub(super) fn toggle_choose_always(ui: &mut super::ControllerUi, st: &mut AppState, id: GameId) {
    let on = !choose_always(st, id);
    st.ctx().data_mut(|d| d.insert_temp(choose_always_id(id), on));
    let Some(g) = st.library.get(id) else { return };
    let items = choose_items(st, id, &crate::emu_app::play_entries_now(g));
    for m in ui.menus.iter_mut().filter(|m| m.kind == MenuKind::ChoosePlay(id)) {
        m.replace_items(items.clone());
    }
}

/// Act::OpenEmulator: start the game's emulator on its own, as a plain detached program (no
/// playtime, nothing tracked).
pub(super) fn open(st: &mut AppState, id: GameId) {
    let Some(g) = st.library.get(id).cloned() else { return };
    let Some(emu) = registry::current().and_then(|r| game_emulator(&r, &g)) else {
        let why = registry::missing_reason(&g).unwrap_or_else(|| "No emulator found for this game".into());
        st.notify_error(why);
        return;
    };
    if let Some(p) = &emu.problem {
        st.notify_error(p.message(&emu.name, Some(&emu.label_in_text())));
        return;
    }
    if st.no_launch {
        log::warn!("screenshot run: not opening {}", emu.name);
        st.notify(format!("Open skipped (screenshot run): {}", emu.name));
        return;
    }
    let name = emu.name.clone();
    let log = crate::launch::detached::log_path(&st.paths.cache_dir.join("logs"), &name);
    let spawned = crate::launch::detached::start(registry::open_spec(&emu), &name, log, st.ctx().clone());
    match spawned {
        Ok(_) => st.notify(format!("Opening {name}")),
        Err(e) => st.notify_error(format!("Couldn't open {name}: {e}")),
    }
}
