//! What the controller menus' entries do (`menu_act`), and the theme preview.

use super::power::Power;
use super::*;
use crate::emulation::registry;
use crate::saves_app::cards::Pick;
use crate::theme::parts::Part;
use crate::ui::game_name;

/// A random number below `n` (xorshift seeded from the clock).
fn random_below(n: usize) -> usize {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    (x % n.max(1) as u64) as usize
}

impl ThemePreview {
    /// A preview from the theme drawn now, or while a switch from an earlier preview is read,
    /// from the theme that showed before that one.
    fn new(st: &mut AppState) -> ThemePreview {
        st.take_controller_drawn();
        ThemePreview {
            original: st.theme_before_switch(Part::Controller).unwrap_or_else(|| st.controller_theme.clone()),
            cache: HashMap::new(),
        }
    }

    /// A theme a switch or a load drew since the menu opened (one that was still being read)
    /// is the one backing out shows.
    fn follow(&mut self, st: &mut AppState) {
        if st.take_controller_drawn() {
            self.original = st.controller_theme.clone();
        }
    }
}

impl ControllerUi {
    /// Live preview of the theme under the cursor in the theme menu.
    pub(super) fn preview_theme(&mut self, st: &mut AppState) {
        let Some(Act::SetTheme(key)) = self.menus.last().and_then(|m| m.selected_act()).cloned() else {
            return;
        };
        let Some(pv) = &mut self.theme_preview else {
            return;
        };
        pv.follow(st);
        if st.controller_theme.key == key {
            return;
        }
        if !pv.cache.contains_key(&key) {
            let mut look = st.take_look(&key);
            if look.is_none() && !st.looking(&key) {
                st.request_look(&key);
                look = st.take_look(&key);
            }
            // A user theme is read on the theme worker; the theme shown stays until it is.
            let Some(t) = look else { return };
            pv.cache.insert(key.clone(), t);
        }
        st.controller_theme = pv.cache[&key].clone();
    }

    pub(super) fn end_theme_preview(&mut self, st: &mut AppState, keep: bool) {
        st.cancel_looks();
        if let Some(mut pv) = self.theme_preview.take()
            && !keep
        {
            pv.follow(st);
            st.controller_theme = pv.original;
        }
    }

    pub(super) fn menu_act(&mut self, st: &mut AppState, act: Act, now: f64) {
        match act {
            Act::SwitchDesktop => {
                self.close_menus(st);
                st.switch_mode(Mode::Desktop);
            }
            Act::DownloadStoreClips => {
                let n = st.download_store_clips_now();
                st.notify(crate::video_app::store_clips_queued_text(n));
                self.refresh_settings(st);
            }
            Act::AddVideosInDesktop(review) => {
                use crate::app::DesktopOpen;
                self.close_menus(st);
                st.desktop_open = Some(if review { DesktopOpen::ReviewFoundVideos } else { DesktopOpen::AddVideos });
                st.switch_mode(Mode::Desktop);
            }
            Act::AddMusicInDesktop => {
                self.close_menus(st);
                st.desktop_open = Some(crate::app::DesktopOpen::AddMusic);
                st.switch_mode(Mode::Desktop);
            }
            Act::SongMenu(place, what) => self.open_song_menu(st, place, what, now),
            Act::SetSong(place, song) => self.set_song(st, &place, song),
            Act::Rescan => {
                st.rescan();
                st.notify("Rescanning library…");
                self.close_menus(st);
            }
            Act::ThemeMenu => self.open_theme_menu(st, now),
            Act::SetTheme(key) => {
                // A theme that can't be loaded leaves the one shown before the preview.
                let then = match &mut self.theme_preview {
                    Some(pv) => {
                        pv.follow(st);
                        crate::app::Then::RestoreOnFail(pv.original.clone())
                    }
                    None => crate::app::Then::Quiet,
                };
                st.use_theme_then(Part::Controller, &key, then);
                self.end_theme_preview(st, true);
                self.menus.pop();
                self.renderer.reset_view(ViewKind::Collections);
                self.renderer.reset_view(ViewKind::Games);
                self.refresh_quick(st);
            }
            Act::CardLooksMenu => self.open_card_looks(st, now),
            Act::SetCardLook(id) => self.set_card_look(st, id),
            Act::CardIconsMenu => self.open_card_icons(st, now),
            Act::SetCardIcons(v) => self.set_card_icons(st, v),
            Act::VariantMenu => self.open_variant_menu(st, now),
            Act::SchemeMenu => self.open_scheme_menu(st, now),
            Act::SetScheme(s) => {
                st.set_color_scheme(Part::Controller, s);
                self.menus.pop();
                self.refresh_quick(st);
            }
            Act::ThemeOptionsMenu => {
                let items = Self::theme_option_items(st);
                self.menus.push(
                    Menu::new(MenuKind::ThemeOptions, "Theme options", items, now)
                        .with_subtitle("The theme's own choices · ← / → change"),
                );
            }
            Act::ThemeOption(i, dir) => self.step_theme_option(st, i, dir),
            Act::SetVariant(v) => {
                st.config.controller.variant = v;
                st.save_config();
                self.menus.pop();
                self.refresh_quick(st);
            }
            Act::CycleButtonPrompts => {
                let c = &mut st.config.controller;
                c.button_prompts = c.button_prompts.next();
                st.save_config();
                self.refresh_quick(st);
            }
            Act::ToggleSwapAb => {
                st.config.controller.swap_ab = !st.config.controller.swap_ab;
                st.save_config();
                self.refresh_quick(st);
            }
            Act::ToggleFullscreen => self.toggle_fullscreen(st),
            Act::Quit => {
                self.close_menus(st);
                st.quit();
            }
            Act::Play(id) => super::emu::play_or_choose(self, st, id, now),
            Act::PlayWindowed(id) => {
                self.close_menus(st);
                st.launch_windowed(id);
            }
            Act::OpenEmulator(id) => {
                self.close_menus(st);
                super::emu::open(st, id);
            }
            Act::PlayWithMenu(id) => super::emu::open_play_with(self, st, registry::current().as_deref(), id, now),
            Act::PlayWith(id, emu, profile) => {
                super::emu::play_with(self, st, registry::current().as_deref(), id, &emu, &profile)
            }
            Act::PlayWithAutomatic(id) => {
                let always = super::emu::always(st, id);
                self.close_menus(st);
                st.launch_automatic(id, always);
            }
            Act::ToggleAlwaysUse(id) => super::emu::toggle_always(self, st, id),
            Act::ConsoleEmulatorMenu(id) => {
                super::emu::open_console_emulator(self, st, registry::current().as_deref(), id, now)
            }
            Act::SetConsoleEmulator(id, pick) => {
                super::emu::set_console_emulator(self, st, registry::current().as_deref(), id, pick)
            }
            Act::PlayChoice(id, c) => {
                let always = super::emu::choose_always(st, id);
                self.close_menus(st);
                st.launch_choice(id, c, always);
            }
            Act::ToggleChooseAlways(id) => super::emu::toggle_choose_always(self, st, id),
            Act::Install(id) => {
                self.close_menus(st);
                Self::install(st, id);
            }
            Act::AddonAction(item) => {
                self.close_menus(st);
                st.run_addon_action(item);
            }
            Act::CancelDownload(id) => {
                self.close_menus(st);
                st.romm_cancel(id);
            }
            Act::Uninstall(id) => {
                self.close_menus(st);
                Self::uninstall(st, id);
            }
            Act::StopGame(id) => {
                self.close_menus(st);
                crate::ui::launching::stop(st, id);
            }
            Act::ViewArt(id) => {
                self.close_menus(st);
                self.open_viewer(st, id);
            }
            Act::Achievements(id) => {
                self.close_menus(st);
                self.open_achievements(id);
            }
            Act::PlayHistory(id) => {
                self.close_menus(st);
                self.history = Some(history::HistoryList::new(id));
            }
            Act::GamerCard => {
                self.close_menus(st);
                self.open_card(st);
            }
            Act::ShowDetails(id) => self.show_details_of(st, id, now),
            Act::ToggleFavorite(id) => {
                st.toggle_favorite(id);
                self.close_menus(st);
            }
            Act::Hide(id) => {
                if !self.hide_game(st, id, now) {
                    // Only armed: the menu stays as it is, showing the prompt.
                    return;
                }
            }
            Act::Unhide(id) => self.unhide_game(st, id, now),
            Act::ToggleShowHidden => self.toggle_show_hidden(st, now),
            Act::LaunchOptions(id) => {
                let m = Menu::new(MenuKind::LaunchOptions(id), "Launch options", Self::launch_items(st, id), now)
                    .with_subtitle(game_name(st, id));
                self.menus.push(m);
            }
            Act::EditOptions(id) => self.edit_launch_options(st, id, now),
            Act::EditCommand(id) => self.edit_launch_command(st, id, now),
            Act::UseSourceOptions(id) => {
                if let Some(g) = st.library.get(id) {
                    let mut ov = g.launch_override.clone().unwrap_or_default();
                    ov.options = g.source_launch_options.clone().unwrap_or_default();
                    st.set_launch_override(id, Some(ov));
                }
                self.refresh_launch_menu(st, id, now);
            }
            Act::StartsWith(id) => {
                st.next_launch_via(id);
                self.refresh_launch_menu(st, id, now);
            }
            Act::ClearOverride(id) => {
                st.set_launch_override(id, None);
                self.refresh_launch_menu(st, id, now);
            }
            Act::LaunchAction(id, i) => {
                self.close_menus(st);
                st.launch_action(id, i);
            }
            Act::CompletionMenu(id) => {
                let mut m =
                    Menu::new(MenuKind::Completion(id), "Completion status", Self::completion_items(st, id), now)
                        .with_subtitle(game_name(st, id));
                let cur = st.library.get(id).and_then(|g| g.completion());
                m.select_act(&Act::SetCompletion(id, cur));
                self.menus.push(m);
            }
            Act::SetCompletion(id, c) => {
                st.set_completion(id, c);
                self.menus.pop();
                self.refresh_game_options(st, id);
            }
            Act::ControllerMenu(id) => {
                let mut m =
                    Menu::new(MenuKind::Controller(id), "Controller support", Self::controller_items(st, id), now)
                        .with_subtitle(game_name(st, id));
                let cur = st.library.get(id).and_then(|g| g.controller_override);
                m.select_act(&Act::SetController(id, cur));
                self.menus.push(m);
            }
            Act::SetController(id, c) => {
                st.set_controller_override(id, c);
                self.menus.pop();
                self.refresh_game_options(st, id);
            }
            Act::SortMenu => {
                // Opens on the sort in use, so A by reflex doesn't pick another one.
                let mut m = Menu::new(MenuKind::Sort, "Sort by", self.sort_items(), now);
                m.select_act(&Act::SetSort(self.sort));
                self.menus.push(m);
            }
            Act::LaunchersMenu => {
                self.menus.push(Menu::new(MenuKind::Launchers, "Launchers", Self::launchers_items(st), now));
            }
            Act::StoresMenu => self.open_stores(st, now),
            Act::SetUpStore(a) => self.set_up_act(st, a, now),
            Act::OpenStoreApp(app) => self.open_store_app(st, &app),
            Act::CategoriesMenu => {
                let m = Menu::new(MenuKind::Categories, "Categories", Self::category_items(st), now)
                    .with_subtitle("What controller mode lists");
                self.menus.push(m);
            }
            Act::ToggleCategory(key) => self.toggle_category(st, &key),
            Act::AskHideCategory(key) => self.ask_hide_category(st, &key, now),
            Act::HideCategory(key) => self.hide_category(st, &key),
            Act::ToggleHideLaunchers
            | Act::ToggleCloseLaunchers
            | Act::ToggleHideSteam
            | Act::ToggleCloseSteam
            | Act::ToggleKeepSteam
            | Act::CycleOneGame
            | Act::CycleCloseWhilePlaying
            | Act::ToggleTrayIcon => self.step_launchers_setting(st, &act),
            Act::ToggleAutostart | Act::CycleAutostart | Act::ReplaceAutostart => self.step_autostart(st, &act),
            Act::AppMenu(what) => {
                st.change_app_menu(what);
                self.refresh_settings(st);
            }
            Act::SetSort(s) => self.set_sort(st, s),
            Act::ToggleDescending => {
                self.descending = !self.descending;
                self.save_sort(st);
                let items = self.sort_items();
                if let Some(m) = self.menus.last_mut() {
                    m.replace_items(items);
                }
            }
            Act::RandomGame => {
                self.close_menus(st);
                self.random_game(st, now);
            }
            Act::LibraryMenu => {
                let games = st.library.games.iter().filter(|g| !g.hidden).count();
                let m = Menu::new(MenuKind::Library, "Library", self.library_items(st), now)
                    .with_subtitle(format!("{games} games"));
                self.menus.push(m);
            }
            Act::PowerMenu => {
                self.menus.push(
                    Menu::new(MenuKind::Power, "Power", Self::power_items(st), now).with_subtitle("This computer"),
                );
            }
            Act::SettingsMenu => {
                st.count_saves(); // "Backups use …" in General
                if st.config.save_backups.enabled {
                    st.count_cloud_games();
                }
                self.open_settings(st, now)
            }
            Act::Setting(s) => self.apply_setting(st, s),
            Act::PowerAsk(p) => self.ask_power(st, p, now),
            Act::PowerDo(p) => {
                self.close_menus(st);
                if st.no_launch {
                    log::info!("screenshot run: not running {:?}", p.argv(None));
                    st.notify(format!("{} (skipped: screenshot run)", p.label()));
                } else if let Err(e) = super::power::run(p) {
                    st.notify_error(e);
                }
            }
            Act::CloseMenu => {
                self.menus.pop();
            }
            Act::Credits => self.open_credits(now),
            Act::Update => self.open_update(st, now),
            Act::CheckUpdates => st.check_updates_from_menu(),
            Act::UpdateSkip => {
                st.skip_update();
                self.menus.pop();
            }
            Act::UpdateNow => st.start_update(),
            Act::UpdateCancel => st.cancel_update(),
            Act::UpdateRestart => st.restart_after_update(),
            Act::GoBack => st.go_back(),
            Act::DetailedLogging => st.set_detailed_logging(st.detailed_logging().is_none()),
            Act::SaveLogs => st.save_logs(false),
            Act::CopyText(t) => {
                st.ctx().copy_text(t.clone());
                st.notify("Copied. Paste it in a terminal.");
            }
            Act::Read => {}
            Act::SaveBackupsMenu(id) => self.open_save_backups(st, id, now),
            Act::SavesAll(id) => self.open_saves_list(st, id, MenuKind::SavesAll(id), now),
            Act::SavesChoices(id) => self.open_saves_list(st, id, MenuKind::SavesChoices(id), now),
            Act::OptiScalerMenu(id) => self.open_optiscaler(st, id, now),
            Act::AskOptiOff(id) => self.ask_opti_off(id, now),
            Act::OptiOff(id) => self.opti_off(st, id),
            Act::OptiAnswer(a) => self.opti_answer(st, a),
            Act::BeforePlay(a) => {
                if self.before_play_just_changed(now) {
                    return;
                }
                self.menus.retain(|m| !matches!(m.kind, MenuKind::BeforePlay(..)));
                st.answer_before_play(&a);
            }
            Act::ItchAnswer(a) => {
                self.menus.retain(|m| !matches!(m.kind, MenuKind::ItchAsk(..)));
                st.itch_answer(a);
            }
            Act::SavesWhenMenu(id) => self.open_saves_when(st, id, now),
            Act::SavesWhen(id, w) => self.pick_saves_when(st, id, w),
            Act::SavesKeepMenu(id) => self.open_saves_keep(st, id, now),
            Act::SavesKeep(id, k) => self.pick_saves_keep(st, id, k),
            Act::BackUpSaves(id) => {
                st.back_up_game_saves(id);
                // (From the game's Saves menu it stays: the backup is listed there.)
                if matches!(self.menus.last().map(|m| &m.kind), Some(MenuKind::GameOptions(_))) {
                    self.close_menus(st);
                }
            }
            Act::SavesNumber(id, of, same) => self.answer_number(st, id, &of, same),
            Act::AskRestoreSaves(id, path) => self.ask_restore_saves(st, id, path, now),
            Act::RestoreSaves(id, path) => self.restore_saves(st, id, path, &Pick::Whole),
            Act::AskCardPart(id, path, pick) => self.ask_card_part(st, id, path, pick, now),
            Act::RestoreCardPart(id, path, pick) => self.restore_saves(st, id, path, &pick),
            Act::BackUpAllSaves => st.back_up_all_saves(),
            Act::ChooseBackupFolder => st.pick_backup_folder(),
            Act::StartBackupsAgain => st.start_backups_again(),
            Act::AnotherSaveFolder(id, old) => st.choose_another_folder(id, old),
            Act::SaveFolderRight(id, folder) => {
                st.folder_is_right(id, folder);
                self.refresh_save_backups(st);
            }
            Act::BackUpCategorySaves => self.back_up_category_saves(st),
            Act::Sharing(a) => self.sharing_act(st, a, now),
            Act::SharedGames(a) => self.games_act(st, a, now),
            Act::BackupsPageMenu => self.open_backups_page(st, now),
            Act::BackupsGame(key) => self.open_backups_game(st, key, now),
            Act::BackupContents(path) => self.open_backup_contents(st, path, now),
            Act::AskRemoveBackup(path) => self.ask_remove_backup(st, &path, now),
            Act::RemoveBackup => self.remove_backup(st),
            Act::MoveBackups(yes) => {
                if yes {
                    st.move_backups()
                } else {
                    st.leave_backups()
                }
                self.refresh_save_backups(st);
            }
            Act::GivePick(key) => self.open_give_pick(st, key, now),
            Act::TakeBack(key) => self.take_back(st, &key),
            Act::RestorePickMenu => self.open_restore_pick(st, now),
            Act::RestoreTick(id) => self.restore_tick(st, id),
            Act::RestoreTickAll => self.restore_tick_all(st),
            Act::AskRestoreLatest => self.ask_restore_latest(st, now),
            Act::RestoreLatest => self.restore_latest(st),
            // Settings → Input → Combination: its own panel on top (combo.rs).
            Act::PickMenuCombo => self.open_combo_picker(st, now),
            // In-game menu / menu button screen entries live in their own panels (ingame.rs,
            // combo.rs).
            Act::Resume
            | Act::PauseGame(_)
            | Act::ResumeOther(_)
            | Act::Screenshot
            | Act::Volume
            | Act::Library
            | Act::QuitGameAsk(_)
            | Act::ShowClient(_)
            | Act::ShowGameWindows(_)
            | Act::HideLodestar
            | Act::QuitGameDo(_)
            | Act::MenuButtonPick(_)
            | Act::MenuComboPreset(_)
            | Act::RecordMenuCombo
            | Act::RecordedComboUse(_)
            | Act::RecordComboAgain => {}
        }
        // Settings shown in the settings screen too (prompts, swap, fullscreen, theme …).
        self.refresh_settings(st);
    }

    /// The theme menu's line under its title, naming the buttons (or keys) the hints show now.
    pub(super) fn theme_menu_subtitle(st: &AppState) -> String {
        let p = st.prompts();
        format!("Preview live · {} to keep · {} to cancel", p.name(Button::A), p.name(Button::B))
    }

    /// Menu → Controller theme: the themes, previewed live while the cursor moves. Looks read
    /// for something else before (the theme creator's start page) may be older than the
    /// themes' files: the preview reads its own.
    fn open_theme_menu(&mut self, st: &mut AppState, now: f64) {
        st.cancel_looks();
        self.theme_preview = Some(ThemePreview::new(st));
        let mut m = Menu::new(MenuKind::Themes, "Controller theme", Self::theme_items(st), now)
            .with_subtitle(Self::theme_menu_subtitle(st));
        let chosen = st.theme_switching_to(Part::Controller).unwrap_or(st.theme_key(Part::Controller));
        m.select_act(&Act::SetTheme(chosen.to_string()));
        self.menus.push(m);
    }

    fn open_variant_menu(&mut self, st: &AppState, now: f64) {
        let mut items = vec![Item::value(
            "Default",
            if st.config.controller.variant.is_none() { "Current" } else { "" },
            Act::SetVariant(None),
        )];
        for k in st.controller_theme.file.variants.keys() {
            let on = st.config.controller.variant.as_deref() == Some(k.as_str());
            items.push(Item::value(k.clone(), if on { "Current" } else { "" }, Act::SetVariant(Some(k.clone()))));
        }
        self.menus.push(Menu::new(MenuKind::Variants, "Theme variant", items, now));
    }

    fn open_scheme_menu(&mut self, st: &AppState, now: f64) {
        let cur = st.config.controller.color_scheme.clone();
        let mut items =
            vec![Item::value("Theme's own", if cur.is_none() { "Current" } else { "" }, Act::SetScheme(None))];
        for (k, s) in &st.controller_theme.file.color_schemes {
            let on = cur.as_deref() == Some(k.as_str());
            items.push(Item::value(
                s.label_or(k).to_string(),
                if on { "Current" } else { "" },
                Act::SetScheme(Some(k.clone())),
            ));
        }
        self.menus.push(Menu::new(MenuKind::Schemes, "Theme colours", items, now));
    }

    fn toggle_fullscreen(&mut self, st: &mut AppState) {
        // Toggle what the window is now (a `--windowed` session shows Off), and make the
        // session follow the new setting.
        let fs = !st.wants_fullscreen();
        st.config.controller.fullscreen = fs;
        if fs {
            st.force_windowed = false;
        }
        st.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(fs));
        st.save_config();
        self.refresh_quick(st);
    }

    /// A game menu's "Details": its details page (from a home-page cover, B goes back home).
    pub(super) fn show_details_of(&mut self, st: &mut AppState, id: GameId, now: f64) {
        self.close_menus(st);
        if self.screen == Screen::Home {
            self.open_home_game(st, id, now);
        } else if let Some(pos) = self.list_ids.iter().position(|&g| g == id) {
            self.game_sel = pos;
            self.open_details(st, now);
        }
    }

    /// "Hide game" takes two presses: the first arms it, a second one within
    /// HIDE_CONFIRM_SECS hides. Returns whether the game was hidden.
    fn hide_game(&mut self, st: &mut AppState, id: GameId, now: f64) -> bool {
        if !self.hide_armed.is_some_and(|(g, t)| g == id && now - t < HIDE_CONFIRM_SECS) {
            self.hide_armed = Some((id, now));
            self.set_hide_prompt(id, Some("Press again to hide"));
            return false;
        }
        self.hide_armed = None;
        let name = game_name(st, id);
        st.set_hidden(id, true);
        st.notify(format!("Hid {name} · to undo: Menu → Library → Show hidden games"));
        self.close_menus(st);
        if self.screen == Screen::Details {
            self.go(self.details_back(), now);
        }
        true
    }

    fn unhide_game(&mut self, st: &mut AppState, id: GameId, now: f64) {
        let name = game_name(st, id);
        st.set_hidden(id, false);
        st.notify(format!("{name} is visible again"));
        self.close_menus(st);
        if self.screen == Screen::Details && self.cur_is_hidden() {
            self.go(self.details_back(), now);
        }
    }

    fn toggle_show_hidden(&mut self, st: &mut AppState, now: f64) {
        self.show_hidden = !self.show_hidden;
        if self.show_hidden {
            // Take the user straight to the Hidden Games collection.
            self.close_menus(st);
            self.coll_key = Some(hidden_collection().key());
            self.remember();
            self.details = None;
            self.go(Screen::Collections, now);
            self.refresh_list(&st.library);
        } else {
            self.refresh_quick(st);
        }
    }

    /// The on-screen keyboard on the game's launch options.
    fn edit_launch_options(&mut self, st: &AppState, id: GameId, now: f64) {
        let text =
            st.library.get(id).and_then(|g| g.launch_override.as_ref()).map(|o| o.options.clone()).unwrap_or_default();
        let mut o = Osk::new(
            Purpose::LaunchOptions(id),
            "Launch options  (%command% = the game; VAR=value sets env)",
            text,
            now,
        );
        o.nav(Nav::PageUp, false, false); // start with capitals: env vars are upper case
        self.osk = Some(o);
    }

    /// The on-screen keyboard on the game's custom command (starting from the source's).
    fn edit_launch_command(&mut self, st: &AppState, id: GameId, now: f64) {
        let g = st.library.get(id);
        let text = g
            .and_then(|g| g.launch_override.as_ref())
            .and_then(|o| o.command.clone())
            .or_else(|| g.and_then(crate::launch::command_template))
            .unwrap_or_default();
        self.osk =
            Some(Osk::new(Purpose::Command(id), "Custom command (replaces the source's launch command)", text, now));
    }

    /// One of the Launchers menu's switches / choices: change it, save, redraw the menu.
    fn step_launchers_setting(&mut self, st: &mut AppState, act: &Act) {
        use crate::config::{OneGameAtATime, WhenClosing};
        let l = &mut st.config.launchers;
        match act {
            Act::ToggleTrayIcon => st.config.tray_icon = !st.config.tray_icon,
            Act::ToggleHideLaunchers => l.hide_launchers = !l.hide_launchers,
            Act::ToggleCloseLaunchers => l.close_launchers_after = !l.close_launchers_after,
            Act::ToggleHideSteam => l.hide_steam = !l.hide_steam,
            Act::ToggleCloseSteam => l.set_close_steam(!l.close_steam_after),
            Act::ToggleKeepSteam => l.set_keep_steam(!l.keep_steam_for_controller),
            Act::CycleCloseWhilePlaying => {
                let all = WhenClosing::ALL;
                let now = WhenClosing::effective(st.config.when_closing, st.tray_shown());
                let i = all.iter().position(|v| *v == now).unwrap_or(0);
                st.config.when_closing = Some(all[(i + 1) % all.len()]);
            }
            _ => {
                let all = OneGameAtATime::ALL;
                let i = all.iter().position(|v| *v == l.one_game_at_a_time).unwrap_or(0);
                l.one_game_at_a_time = all[(i + 1) % all.len()];
            }
        }
        st.save_config();
        let items = Self::launchers_items(st);
        if let Some(m) = self.menus.iter_mut().rev().find(|m| m.kind == MenuKind::Launchers) {
            m.replace_items(items);
        }
    }

    /// Sort by …: back to the menu that opened it, which shows the new sort.
    fn set_sort(&mut self, st: &mut AppState, s: Option<SortBy>) {
        self.sort = s;
        self.save_sort(st);
        self.menus.pop();
        let label = self.sort_label();
        for m in &mut self.menus {
            for it in &mut m.items {
                if it.act == Some(Act::SortMenu) {
                    it.value = Some(label.clone());
                }
            }
        }
    }

    /// Keep the sort for the next launch.
    fn save_sort(&self, st: &mut AppState) {
        let c = &mut st.config.controller;
        if (c.sort, c.sort_descending) != (self.sort, self.descending) {
            c.sort = self.sort;
            c.sort_descending = self.descending;
            st.save_config();
        }
    }

    /// Lock / suspend / restart / power off: a confirmation first (Cancel focused).
    fn ask_power(&mut self, st: &AppState, p: Power, now: f64) {
        let mut text = match p {
            Power::Lock => "The screen locks; your games and Lodestar keep running.".to_string(),
            Power::Suspend => "Everything stays as it is; press the power button to wake it.".to_string(),
            _ => "Lodestar and all programs close.".to_string(),
        };
        if let Some(id) = crate::ui::launching::running(st)
            && !matches!(p, Power::Lock | Power::Suspend)
        {
            let name = game_name(st, id);
            text.push_str(&format!(" {name} is still running: unsaved progress is lost."));
        }
        let mut m = Menu::new(
            MenuKind::Confirm,
            p.question(),
            vec![
                Item::info(p.label(), text),
                Item::action(p.label(), Act::PowerDo(p)).danger(),
                Item::action("Cancel", Act::CloseMenu),
            ],
            now,
        )
        .centred();
        // A stray double press must not shut the computer down.
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// A random game: of the list on screen (Games / Details), else of all games; its details
    /// page opens.
    pub(super) fn random_game(&mut self, st: &mut AppState, now: f64) {
        let from_home = self.random_from_home();
        if !self.random_from_list() {
            let Some(i) = self.colls.iter().position(|c| c.collection.kind == CollectionKind::All) else {
                st.notify("No games to pick from");
                return;
            };
            self.coll_sel = i;
            self.coll_key = Some(self.colls[i].collection.key());
            self.enter_collection(&st.library, i, now);
        }
        // (Not what only another PC has, or a store app still loads.)
        let here = |id: &GameId| st.library.get(*id).is_some_and(|g| g.source != Source::Paired && !g.downloading);
        let of: Vec<usize> = (0..self.list_ids.len()).filter(|&i| here(&self.list_ids[i])).collect();
        let n = of.len();
        if n == 0 {
            st.notify("No games to pick from");
            return;
        }
        let cur = if self.screen == Screen::Details { self.details.as_ref().map(|d| d.game) } else { None };
        let mut pick = random_below(n);
        if n > 1 && Some(self.list_ids[of[pick]]) == cur {
            pick = (pick + 1 + random_below(n - 1)) % n;
        }
        let pick = of[pick];
        self.game_sel = pick;
        self.remember();
        self.open_details(st, now);
        self.home.details_from_home = from_home && Self::has_home(st);
        if let Some(name) = st.library.get(self.list_ids[pick]).map(|g| g.display_name().to_string()) {
            st.notify(format!("Random pick: {name}"));
        }
    }

    /// The home page has no list of its own (the one left over from an earlier grid isn't
    /// what's on screen): a random game comes from all games then, and B goes back home.
    pub(super) fn random_from_home(&self) -> bool {
        self.screen == Screen::Home || (self.screen == Screen::Details && self.home.details_from_home)
    }

    /// A random game comes from the game list on screen (else from all games).
    pub(super) fn random_from_list(&self) -> bool {
        matches!(self.screen, Screen::Games | Screen::Details) && !self.random_from_home() && !self.list_ids.is_empty()
    }

    /// Show (or clear, with `None`) the confirmation prompt on a game's "Hide game" item.
    pub(super) fn set_hide_prompt(&mut self, id: GameId, prompt: Option<&str>) {
        for m in &mut self.menus {
            for it in &mut m.items {
                if it.act == Some(Act::Hide(id)) {
                    it.value = prompt.map(str::to_string);
                }
            }
        }
    }

    pub(super) fn disarm_hide(&mut self) {
        if let Some((id, _)) = self.hide_armed.take() {
            self.set_hide_prompt(id, None);
        }
    }
}
