//! The controller menus' items: quick menu, launchers, sort, game options, completion,
//! controller support, launch options and themes.

use super::shared_games::GamesAct;
use super::*;

impl ControllerUi {
    /// The quick menu (Start), Playnite Fullscreen's right menu, short enough not to scroll:
    /// the running game, the theme, Library (library.rs's page), the store apps if there are any, the gamer card once it is on,
    /// Lodestar's update, Settings (settings.rs; its Lodestar tab has going back and About),
    /// desktop mode, Power (the power options' page) and quit.
    pub(super) fn quick_items(&self, st: &AppState) -> Vec<Item> {
        let c = &st.config.controller;
        let mut v = vec![];
        if let Some(id) = crate::ui::launching::running(st) {
            let name = crate::ui::game_name(st, id);
            v.push(Item::value(quit_label(st, id), name, Act::StopGame(id)).danger());
        }
        v.push(Item::value("Theme", st.controller_theme.file.theme.name.clone(), Act::ThemeMenu));
        v.push(Item::action("Library", Act::LibraryMenu));
        v.extend(super::store_apps::line(st));
        if crate::ui::gamer_card::shown(&st.config.gamer_card, &st.config.achievements) {
            let level = crate::ui::gamer_card::card(st).map(|c| format!("Level {}", c.level.level)).unwrap_or_default();
            v.push(Item::value("Gamer card", level, Act::GamerCard));
        }
        v.push(Self::update_item(st));
        v.push(Item::action("Settings", Act::SettingsMenu));
        // While the hints show the keyboard's keys, the row names its key too (with the pad's
        // buttons it doesn't: one device at a time).
        v.push(if st.prompts().style.is_keyboard() {
            Item::value("Switch to desktop mode", crate::input::MODE_KEY.name(), Act::SwitchDesktop)
        } else {
            Item::action("Switch to desktop mode", Act::SwitchDesktop)
        });
        if !super::power::menu_items(&c.power, super::power::has_tool).is_empty() {
            v.push(Item::action("Power", Act::PowerMenu));
        }
        if c.allow_quit {
            v.push(Item::action("Quit Lodestar", Act::Quit).danger());
        }
        v
    }

    /// Menu → Library: rescan, hide the focused category or sort the list on screen, hidden
    /// games, and a random game (also the Random button's, see random.rs).
    pub(super) fn library_items(&self, st: &AppState) -> Vec<Item> {
        let on = |b: bool| if b { "On" } else { "Off" };
        let mut v = vec![];
        v.push(Item::value("Rescan library", if st.scan.running { "Scanning…" } else { "" }, Act::Rescan));
        // Not first: a quick A after opening the page shouldn't hide what is under the focus.
        if let Some(c) = self.focused_category() {
            v.push(Item::value("Hide category", card_name(&c), Act::AskHideCategory(c.key())));
        }
        if self.sorts_a_list() {
            v.push(Item::value("Sort by", self.sort_label(), Act::SortMenu));
        }
        // Once songs are added (or one is chosen): the song of the category the player is in.
        if let Some((key, name)) = self.song_category(st) {
            let place = crate::config::SongFor::Category(key);
            let song = st.config.controller.place_songs.get(&place).map(str::to_string);
            if song.is_some() || !st.own_music.songs.is_empty() {
                v.push(Item::value(format!("Song for {name}"), song.unwrap_or_default(), Act::SongMenu(place, name)));
            }
        }
        if st.config.save_backups.enabled
            && let Some((name, _)) = self.saves_category(st)
        {
            v.push(Item::value("Back up saves", name, Act::BackUpCategorySaves));
        }
        if st.config.save_backups.enabled {
            let n = st.saves.totals.as_ref().map_or(0, |t| t.games);
            let value = if st.backup_folder_away(None).is_some() {
                "Folder isn't there".into()
            } else if n == 0 {
                String::new()
            } else {
                st.backed_up_count()
            };
            v.push(
                Item::value("Save backups", value, Act::BackupsPageMenu)
                    .with_help("Every game's backups: what each holds, and restore any of them."),
            );
        }
        let hidden = st.library.games.iter().filter(|g| g.hidden).count();
        if hidden > 0 || self.show_hidden {
            v.push(Item::value(format!("Show hidden games ({hidden})"), on(self.show_hidden), Act::ToggleShowHidden));
        }
        if !st.library.games.is_empty() {
            v.push(Item::action("Random game", Act::RandomGame));
        }
        v
    }

    /// Menu → Power: the power options Settings → Menus shows; each asks first.
    pub(super) fn power_items(st: &AppState) -> Vec<Item> {
        super::power::menu_items(&st.config.controller.power, super::power::has_tool)
            .into_iter()
            .map(|p| Item::action(p.label(), Act::PowerAsk(p)))
            .collect()
    }

    /// "Automatic (PlayStation)" / "Nintendo": the setting, with what Automatic picked.
    pub(super) fn button_prompts_value(st: &AppState) -> String {
        use crate::config::ButtonPrompts;
        match st.config.controller.button_prompts {
            ButtonPrompts::Auto => format!("Automatic ({})", st.pad_prompts().style.label()),
            p => p.label().to_string(),
        }
    }

    /// Quick menu → Launchers: the same settings as desktop Settings → General → Launchers.
    pub(super) fn launchers_items(st: &AppState) -> Vec<Item> {
        use crate::config::OneGameAtATime;
        let l = &st.config.launchers;
        let on = |b: bool| if b { "On" } else { "Off" };
        vec![
            Item::info(
                "Store launchers",
                "Battle.net, EA app, Ubisoft Connect, Heroic … Lodestar only closes the ones it \
                 opened.",
            ),
            Item::value("Hide them while playing", on(l.hide_launchers), Act::ToggleHideLaunchers),
            Item::value("Close them when the game ends", on(l.close_launchers_after), Act::ToggleCloseLaunchers),
            Item::info(
                "Steam",
                "Started quietly in the background when it isn't open. Only a Steam Lodestar opened is \
                 closed, after it finished saving to the cloud.",
            ),
            Item::value("Minimise Steam while playing", on(l.hide_steam), Act::ToggleHideSteam),
            Item::value("Close Steam when the game ends", on(l.close_steam_after), Act::ToggleCloseSteam),
            Item::value("Keep Steam for controllers", on(l.keep_steam_for_controller), Act::ToggleKeepSteam),
            Item::value(
                "Another game running",
                match l.one_game_at_a_time {
                    OneGameAtATime::Ask => "Ask",
                    OneGameAtATime::CloseRunning => "Close it",
                    OneGameAtATime::AllowSeveral => "Allow several",
                },
                Act::CycleOneGame,
            ),
            Item::value("System tray icon", on(st.config.tray_icon), Act::ToggleTrayIcon),
            Item::value(
                "Closing Lodestar",
                crate::config::WhenClosing::effective(st.config.when_closing, st.tray_shown()).short_label(),
                Act::CycleCloseWhilePlaying,
            ),
        ]
    }

    /// "Sort by" changes something on screen: a game list, or the list a details page steps
    /// through with LB / RB (not the home page's rows, nor a details page opened from them).
    fn sorts_a_list(&self) -> bool {
        match self.screen {
            Screen::Games => true,
            Screen::Details => !self.home.details_from_home,
            Screen::Home | Screen::Collections => false,
        }
    }

    pub(super) fn sort_label(&self) -> String {
        let base = match self.sort {
            None => "Default".to_string(),
            Some(s) => s.label().to_string(),
        };
        if self.descending { format!("{base}, reversed") } else { base }
    }

    pub(super) fn sort_items(&self) -> Vec<Item> {
        let check = |b: bool| if b { "Active" } else { "" };
        let mut v = vec![Item::value("Default", check(self.sort.is_none()), Act::SetSort(None))];
        for s in SortBy::ALL {
            v.push(Item::value(s.label(), check(self.sort == Some(s)), Act::SetSort(Some(s))));
        }
        v.push(Item::value("Reverse order", if self.descending { "On" } else { "Off" }, Act::ToggleDescending));
        v
    }

    pub(super) fn game_option_items(&self, st: &AppState, id: GameId) -> Vec<Item> {
        let Some(g) = st.library.get(id) else {
            return vec![];
        };
        let running = crate::ui::launching::is_active(st, id);
        let mut items = vec![];
        let install = !running && !g.installed && st.can_install(id);
        if running {
            items.push(Item::action(quit_label(st, id), Act::StopGame(id)).danger());
        } else if let Some(p) = st.romm_progress(id) {
            // A RomM game downloading (the desktop shows a bar + Cancel under Download).
            let pct = p.fraction().map(|f| format!(" ({:.0} %)", f * 100.0)).unwrap_or_default();
            items.push(Item::action(format!("Cancel download{pct}"), Act::CancelDownload(id)).danger());
        } else if let Some(from) = st.pc_button(id) {
            // Another PC has it: the same button as on its page, and Cancel for a copy under way.
            if from.works() {
                let label = match from.stands() {
                    Some(s) => format!("{} ({s})", from.label()),
                    None => from.label().to_string(),
                };
                items.push(Item::action(label, Act::SharedGames(GamesAct::FromPc(id))));
            }
            if let Some(r) = st.copy_of(id) {
                items.push(Item::action("Cancel the copy", Act::SharedGames(GamesAct::Drop(r.id.clone()))).danger());
            }
        } else if install {
            // Not installed: Install leads (Play would only fail or open the store anyway).
            items.push(Item::action(st.install_label(g), Act::Install(id)));
        } else {
            // (Its page says so: this is one press away in Options, so it comes first.)
            if st.needs_backup(id) {
                let changed = matches!(st.save_status(id), Some(crate::saves_app::SaveStatus::Changed { .. }));
                let why = if changed { "Saves changed" } else { "Not backed up yet" };
                items.push(Item::value("Back up saves now", why, Act::BackUpSaves(id)));
            }
            items.push(Item::action("Play", Act::Play(id)));
            // The game's other actions ("Settings", "Launcher" …); the main one is what Play runs.
            for (i, a) in g.edits.actions.iter().enumerate() {
                if a.play {
                    continue;
                }
                let name = a.name.trim();
                let label = if name.is_empty() { format!("Play: Action {}", i + 1) } else { format!("Play: {name}") };
                items.push(Item::action(label, Act::LaunchAction(id, i)));
            }
            let reg = crate::emulation::registry::current();
            items.extend(super::emu::quick_items(reg.as_deref(), g, &st.config.emulation));
        }
        if self.screen != Screen::Details {
            items.push(Item::action("Show details", Act::ShowDetails(id)));
        }
        if !g.art.is_empty() {
            items.push(Item::action("View artwork", Act::ViewArt(id)));
        }
        if let Some(count) = crate::ui::achievements::menu_value(st, id) {
            items.push(Item::value("Achievements", count, Act::Achievements(id)));
        }
        // Only for games played since play history began.
        let sessions = st.history.of_game(id).len();
        if sessions > 0 {
            items.push(Item::value("Play history", sessions.to_string(), Act::PlayHistory(id)));
        }
        items.push(Item::action(
            if g.favorite { "Remove from favourites" } else { "Add to favourites" },
            Act::ToggleFavorite(id),
        ));
        items.push(Item::value(
            "Completion status",
            g.completion().map(|c| c.label()).unwrap_or(""),
            Act::CompletionMenu(id),
        ));
        items.push(Item::value("Controller support", controller_short(g.controller()), Act::ControllerMenu(id)));
        // Once songs are added (or one is chosen): the game's own song, on its page.
        let place = crate::config::SongFor::Game(crate::media::music::game_key(g));
        let song = st.config.controller.place_songs.get(&place).map(str::to_string);
        if song.is_some() || !st.own_music.songs.is_empty() {
            let what = g.display_name().to_string();
            items.push(Item::value("Song", song.unwrap_or_default(), Act::SongMenu(place, what)));
        }
        let lo = match &g.launch_override {
            Some(o) if !o.is_empty() => "Custom",
            _ => "",
        };
        items.push(Item::value("Launch options", lo, Act::LaunchOptions(id)));
        // Only once save backups are switched on (Settings). Every game but a streamed one has the
        // line (one that isn't downloaded says so).
        if st.config.save_backups.enabled
            && let Some(status) = st.save_status(id).filter(|s| *s != crate::saves_app::SaveStatus::Streamed)
        {
            let value = match status.short(crate::model::now_unix()) {
                _ if status.backed_up() && st.folder_doubt(id).is_some() => super::draw::CHECK_FOLDER.into(),
                v if v.is_empty() => super::saves::menu_value(st, g),
                v => v,
            };
            items.push(Item::value("Saves", value, Act::SaveBackupsMenu(id)));
        }
        if st.config.save_backups.enabled && crate::saves_app::can_back_up(g) {
            // The quick way back after losing a save: its newest backup, one question.
            if let Some(b) = st.latest_backup(id) {
                let value = format!("from {}", crate::saves::store::day_label(b.created));
                items.push(
                    Item::value(format!("Restore {}", b.what()), value, Act::AskRestoreSaves(id, b.path))
                        .with_help("Puts its newest backup back. It asks first."),
                );
            }
        }
        if crate::optiscaler_app::can_offer(g) {
            items.push(Item::value("OptiScaler", super::optiscaler::menu_value(st, id), Act::OptiScalerMenu(id)));
        }
        if self.sorts_a_list() {
            items.push(Item::value("Sort by", self.sort_label(), Act::SortMenu));
        }
        if !running && g.installed && st.can_uninstall(id) {
            items.push(Item::action("Uninstall", Act::Uninstall(id)));
        }
        if g.hidden {
            items.push(Item::action("Unhide game", Act::Unhide(id)));
        } else {
            items.push(Item::action("Hide game", Act::Hide(id)).danger());
        }
        // The add-on's own items, after Lodestar's.
        for a in st.addon_game_actions(id) {
            items.push(Item::action(a.label.clone(), Act::AddonAction(a)));
        }
        items
    }

    /// Rebuild an open game-options menu after one of its values changed.
    pub(super) fn refresh_game_options(&mut self, st: &AppState, id: GameId) {
        let items = self.game_option_items(st, id);
        for m in self.menus.iter_mut().filter(|m| m.kind == MenuKind::GameOptions(id)) {
            m.replace_items(items.clone());
        }
    }

    pub(super) fn completion_items(st: &AppState, id: GameId) -> Vec<Item> {
        let cur = st.library.get(id).and_then(|g| g.completion());
        let mark = |b: bool| if b { "Current" } else { "" };
        let mut v = vec![Item::value("Not set", mark(cur.is_none()), Act::SetCompletion(id, None))];
        for c in CompletionStatus::ALL {
            v.push(Item::value(c.label(), mark(cur == Some(c)), Act::SetCompletion(id, Some(c))));
        }
        v
    }

    pub(super) fn controller_items(st: &AppState, id: GameId) -> Vec<Item> {
        let Some(g) = st.library.get(id) else {
            return vec![];
        };
        let cur = g.controller_override;
        let mark = |b: bool| if b { "Current" } else { "" };
        // "Automatic" names what the source says, so the user sees what they'd get back.
        let auto = match g.meta.controller {
            Some(c) => format!("Automatic ({})", controller_short(Some(c))),
            None => "Automatic (unknown)".to_string(),
        };
        let mut v = vec![Item::value(auto, mark(cur.is_none()), Act::SetController(id, None))];
        for c in [ControllerSupport::Full, ControllerSupport::Partial, ControllerSupport::None] {
            v.push(Item::value(controller_short(Some(c)), mark(cur == Some(c)), Act::SetController(id, Some(c))));
        }
        v
    }

    pub(super) fn launch_items(st: &AppState, id: GameId) -> Vec<Item> {
        let Some(g) = st.library.get(id) else {
            return vec![];
        };
        let ov = g.launch_override.clone().unwrap_or_default();
        let mut v = vec![];
        if g.installs.len() > 1 {
            v.push(Item::value("Starts with", g.starts_with(), Act::StartsWith(id)));
            if let Some(note) = g.starts_with_note() {
                v.push(Item::info("About this", note));
            }
        }
        let src_name = g.source_name();
        let src_opts = g.source_launch_options.as_deref().map(str::trim).filter(|s| !s.is_empty());
        v.push(Item::info(
            format!("Set in {src_name}"),
            src_opts.map(str::to_string).unwrap_or_else(|| "(none)".into()),
        ));
        v.push(Item::info(
            "Lodestar launch options",
            if ov.options.trim().is_empty() { "(none)".to_string() } else { ov.options.clone() },
        ));
        if let Some(c) = ov.command.as_deref().filter(|c| !c.trim().is_empty()) {
            v.push(Item::info("Custom command (replaces the source's)", c.to_string()));
        }
        let will = match st.launch_preview(id) {
            Some(Ok(r)) => {
                let mut s = r.display.clone();
                for n in r.notes.iter().take(2) {
                    s.push_str("\n• ");
                    s.push_str(n);
                }
                s
            }
            Some(Err(e)) => format!("Can't launch: {e:#}"),
            None => String::new(),
        };
        v.push(Item::info("Will run", will));
        v.push(Item::action("Edit launch options…", Act::EditOptions(id)));
        v.push(Item::action(
            if ov.command.is_some() { "Edit custom command…" } else { "Use a custom command…" },
            Act::EditCommand(id),
        ));
        if let Some(s) = src_opts
            && ov.options.trim() != s
        {
            v.push(Item::action(format!("Copy options from {src_name}"), Act::UseSourceOptions(id)));
        }
        if !ov.is_empty() {
            v.push(Item::action("Reset to source defaults", Act::ClearOverride(id)).danger());
        }
        v
    }

    pub(super) fn refresh_launch_menu(&mut self, st: &AppState, id: GameId, _now: f64) {
        if let Some(m) = self.menus.iter_mut().rev().find(|m| m.kind == MenuKind::LaunchOptions(id)) {
            m.replace_items(Self::launch_items(st, id));
        }
        // The parent game-options entry shows "Custom" when an override exists.
        let custom = st.library.get(id).and_then(|g| g.launch_override.as_ref()).is_some_and(|o| !o.is_empty());
        for m in self.menus.iter_mut().filter(|m| m.kind == MenuKind::GameOptions(id)) {
            for it in &mut m.items {
                if it.act == Some(Act::LaunchOptions(id)) {
                    it.value = Some(if custom { "Custom".into() } else { String::new() });
                }
            }
        }
    }

    /// The controller themes, and the theme in use even when it isn't one (`parts::offered`).
    pub(super) fn theme_items(st: &AppState) -> Vec<Item> {
        use crate::theme::parts::{Part, offered};
        let in_use = st.theme_key(Part::Controller);
        offered(st.themes.list(), Part::Controller, in_use)
            .into_iter()
            .map(|t| {
                let tag = if t.dir.is_none() { "Built-in" } else { "" };
                let mut it = Item::value(t.meta.name.clone(), tag, Act::SetTheme(t.key.clone()));
                if t.key == in_use {
                    it.value = Some("Current".into());
                }
                it
            })
            .collect()
    }
}

/// One verb for stopping a game everywhere in controller mode: "Quit game", or "Cancel launch"
/// while it is still starting.
pub(super) fn quit_label(st: &AppState, id: GameId) -> &'static str {
    if crate::ui::launching::starting(st, id) { "Cancel launch" } else { "Quit game" }
}
