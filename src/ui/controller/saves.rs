//! Save backups in controller mode (the work is `saves_app.rs`'s): the game menu's "Saves" line and its side
//! menu (what `saves_app/menu.rs` lists for the game; its backups newest first, and its save folders and
//! choices, are menus of their own), Settings → General's block and the Library menu's "Back up saves of this
//! category". Nothing shows while save backups are off, except the switch in Settings.

use super::sharing::SharingAct;
use super::*;
use crate::db::sharing::SavesWith;
use crate::saves::rules::{Keep, When};
use crate::saves::{RESTORE_NOTE, UNKNOWN_GAME, cloud_name, cloud_note, size_label, store};
use crate::saves_app::KEPT;
use crate::saves_app::cards::{self, Pick};
use crate::saves_app::menu::{Do, Entry, GAME_RUNS, NOT_CONNECTED};
use std::path::PathBuf;

/// The game menu's value: how many backups the game has and the newest one's day ("3 · 17 Dec";
/// "" without any). From what the backup thread last counted, so opening the menu never reads the
/// backup folder (it may be on a slow or sleeping drive).
pub(super) fn menu_value(st: &AppState, g: &Game) -> String {
    let key = st.config.save_backups.key(g);
    match st.saves.totals.as_ref().and_then(|t| t.per_game.get(&key)) {
        Some(&(n, newest)) if n > 0 => format!("{n} · {}", store::day_label(newest)),
        _ => String::new(),
    }
}

/// The ways on when the backup folder isn't there.
fn folder_away_items() -> [Item; 2] {
    use crate::saves::away::{AGAIN, AGAIN_HELP, ANOTHER, ANOTHER_HELP};
    [
        Item::action(ANOTHER, Act::ChooseBackupFolder).with_help(ANOTHER_HELP),
        Item::action(AGAIN, Act::StartBackupsAgain).with_help(AGAIN_HELP),
    ]
}

/// A line of the game's list (`saves_app/menu.rs`). One that has to wait says so, and why when it's chosen.
fn entry_item(st: &AppState, id: GameId, e: &Entry) -> Option<Item> {
    let act = match &e.what {
        Do::BackUp => Act::BackUpSaves(id),
        Do::RestoreLatest => Act::AskRestoreSaves(id, st.page_latest(id)?.path),
        Do::All => Act::SavesAll(id),
        Do::Sync(pc) => Act::Sharing(SharingAct::Sync(*pc, id)),
        Do::Card(key) => Act::BackupsGame(key.clone()),
        Do::Choices | Do::AddFolder => Act::SavesChoices(id),
        Do::AnotherBackupFolder => Act::ChooseBackupFolder,
        Do::StartAgain => Act::StartBackupsAgain,
    };
    let value = match (&e.what, e.waits) {
        (_, Some(GAME_RUNS)) => "Close the game first".to_string(),
        (_, Some(NOT_CONNECTED)) => "Not connected".to_string(),
        (_, Some(_)) => "Wait a moment".to_string(),
        (Do::RestoreLatest, None) => st.page_latest(id).map(|b| store::day_label(b.created)).unwrap_or_default(),
        _ => String::new(),
    };
    Some(Item::value(&e.label, value, act).with_help(e.waits.unwrap_or(e.help)))
}

/// How a restore goes, or went.
fn restoring(st: &AppState, id: GameId, v: &mut Vec<Item>) {
    if st.saves.restoring == Some(id) {
        v.push(Item::info("Restoring", "Putting the backup's saves in place…"));
    } else if let Some((_, r)) = st.saves.restored.as_ref().filter(|(r, _)| *r == id) {
        match r {
            Ok(t) => v.push(Item::info("Restored", t.clone())),
            Err(t) => v.push(Item::info("Not restored", t.clone())),
        }
    }
}

/// The same, with the line that says it isn't there.
pub(super) fn folder_away(st: &AppState) -> Option<Vec<Item>> {
    let line = st.backup_folder_away(None)?;
    let mut v = vec![Item::info("Backup folder", format!("{line}. {}", crate::saves::away::CONNECT))];
    v.extend(folder_away_items());
    Some(v)
}

impl ControllerUi {
    /// The game menu → Saves: its side menu, filled once the backup thread has looked.
    pub(super) fn open_save_backups(&mut self, st: &mut AppState, id: GameId, now: f64) {
        if st.library.get(id).is_some_and(crate::saves_app::can_back_up) {
            st.look_at_saves(id);
        }
        let m = Menu::new(MenuKind::SaveBackups(id), "Saves", Self::save_backup_items(st, id), now)
            .with_subtitle(crate::ui::game_name(st, id))
            .wide();
        self.menus.push(m);
    }

    /// All backups, and Save folders and choices, over the game's Saves menu.
    pub(super) fn open_saves_list(&mut self, st: &AppState, id: GameId, kind: MenuKind, now: f64) {
        let (title, items) = match kind {
            MenuKind::SavesAll(_) => ("All backups", Self::all_backups_items(st, id)),
            _ => ("Save folders and choices", Self::saves_choices_items(st, id)),
        };
        self.menus.push(Menu::new(kind, title, items, now).with_subtitle(crate::ui::game_name(st, id)).wide());
    }

    /// The game's Saves menu (the desktop game page's Saves section): what is known of its saves, what the player is
    /// asked about them, then what can be done (`saves_menu`).
    pub(super) fn save_backup_items(st: &AppState, id: GameId) -> Vec<Item> {
        let mut v = vec![];
        let status = st.save_status(id);
        let menu = st.saves_menu(id);
        if let Some(status) = &status {
            let mut lines = st.newer_lines(id);
            // (That backups are off matters less then.)
            if lines.is_empty() || *status != crate::saves_app::SaveStatus::Synced {
                lines.insert(0, status.line(crate::model::now_unix()));
            }
            v.push(Item::info("Saves", lines.join("\n")));
        }
        // (The last group is where its folders and choices are: after all there is to say.)
        let last = menu.groups.last().filter(|g| g.iter().any(|e| e.what == Do::Choices));
        let first = &menu.groups[..menu.groups.len() - usize::from(last.is_some())];
        // (Newer saves on another PC: the menu opens on getting them.)
        let mut first: Vec<Entry> = first.iter().flatten().cloned().collect();
        let wanted = menu.wanted.as_ref().filter(|w| matches!(w.what, Do::Sync(_)) && w.waits.is_none());
        first.sort_by_key(|e| Some(e) != wanted);
        let item = |e: &Entry| entry_item(st, id, e);
        if last.is_none() {
            v.extend(first.iter().filter_map(item));
            return v;
        }
        if let Some(doubt) = st.folder_doubt(id) {
            use crate::saves_app::doubt::{ANOTHER, ANOTHER_HELP, RIGHT, RIGHT_HELP};
            v.push(Item::info("Is this the right folder?", doubt.line(&st.paths.home)));
            v.push(Item::action(ANOTHER, Act::AnotherSaveFolder(id, doubt.folder.clone())).with_help(ANOTHER_HELP));
            v.push(Item::action(RIGHT, Act::SaveFolderRight(id, doubt.folder.clone())).with_help(RIGHT_HELP));
        }
        v.extend(st.new_folders(id).into_iter().map(|line| Item::info("Its save folder", line)));
        let unsure = st.unsure_line(id);
        if let Some((_, line)) = &unsure {
            v.push(Item::info("Its save folder", line.clone()));
        }
        // Its Lutris number was another game's: whether what is under it is its own (asked first,
        // and the answer can be changed).
        for ask in st.number_asks(id) {
            use crate::saves_app::{NUMBER_OTHER, NUMBER_SAME};
            v.push(Item::info(
                if ask.answered { "Backups of another game" } else { "Are these its backups?" },
                ask.text(),
            ));
            for (label, same) in [(NUMBER_SAME, true), (NUMBER_OTHER, false)] {
                if !(ask.answered && ask.same == same) {
                    v.push(Item::action(label, Act::SavesNumber(id, ask.of.clone(), same)));
                }
            }
        }
        given_items(st, id, &mut v);
        let on_card = matches!(status, Some(crate::saves_app::SaveStatus::OnCard(_)));
        let blocked = st.restore_waits(id);
        if blocked && !on_card {
            let name = crate::ui::launching::running(st).map(|r| crate::ui::game_name(st, r));
            v.push(Item::info(
                "Close the game first",
                format!(
                    "Saves are never restored while {} runs. You can still back them up.",
                    name.as_deref().unwrap_or("a game")
                ),
            ));
        }
        v.extend(first.iter().filter_map(item));
        // (Not first: the menu opens on the first one.)
        if let Some((folder, _)) = unsure {
            use crate::saves_app::doubt::{RIGHT, SURE_HELP};
            v.push(Item::action(RIGHT, Act::SaveFolderRight(id, folder)).with_help(SURE_HELP));
        }
        restoring(st, id, &mut v);
        let view = st.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        if on_card {
            if st.sharing.status().is_some() && st.sharing.pcs.iter().any(|p| p.saves != SavesWith::Off) {
                v.push(Item::info("Your other PCs", crate::sharing_app::saves::CARDS));
            }
        } else if let Some(view) = view {
            if view.locked {
                v.push(Item::info("Backups", crate::saves::LOCKED_NOTE));
            } else {
                what_is_missing(st, view, &status, &mut v);
                super::sharing::game_items(st, id, &mut v);
            }
        } else {
            v.push(Item::info("Backups", "Looking…"));
        }
        v.extend(last.into_iter().flatten().filter_map(item));
        v
    }

    /// Its Saves menu → All backups: newest first, each opening what it holds and Restore this backup.
    pub(super) fn all_backups_items(st: &AppState, id: GameId) -> Vec<Item> {
        let mut v = vec![];
        restoring(st, id, &mut v);
        let backups = st.page_backups(id);
        if backups.is_empty() {
            v.push(Item::info("Backups", "None yet."));
        }
        for b in &backups {
            let label = store::when_label(b.created);
            if b.newer {
                // Listed, never restored: this Lodestar can't read all of it.
                v.push(Item { act: None, ..Item::value(label, "Made by a newer Lodestar", Act::Read) });
                continue;
            }
            let what = b.lacks();
            let value = format!("{} · {}{what}", size_label(b.size), b.label());
            // What it holds, and Restore this backup (asked first).
            v.push(Item::value(label, value, Act::BackupContents(b.path.clone())));
        }
        v
    }

    /// Its Saves menu → Save folders and choices.
    pub(super) fn saves_choices_items(st: &AppState, id: GameId) -> Vec<Item> {
        let mut v = vec![];
        own_choices(st, id, "This game", &mut v);
        let status = st.save_status(id);
        let view = st.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let Some(view) = view else {
            v.push(Item::info("Where its saves are", "Looking…"));
            return v;
        };
        if let Some(c) = view.cloud.or(view.cloud_partly) {
            v.push(Item::info(cloud_name(c), cloud_note(c, view.cloud_heroic)));
        }
        if !view.folders.is_empty() {
            let lines: Vec<String> = view
                .folders
                .iter()
                .map(|f| {
                    let files = if f.files == 1 { "1 file".to_string() } else { format!("{} files", f.files) };
                    format!("{} · {files} · {}", crate::saves::short_path(&f.path, &st.paths.home), size_label(f.bytes))
                })
                .collect();
            v.push(Item::info("Where its saves are", lines.join("\n")));
            if view.registry.is_some()
                && !matches!(status, Some(crate::saves_app::SaveStatus::OnlySettings { registry: true }))
            {
                v.push(Item::info("Windows registry", crate::saves::REGISTRY_TOO));
            }
        }
        if st.library.get(id).is_some_and(|g| g.emu.is_some()) {
            v.push(Item::info("Save states", crate::saves::NO_STATES));
        }
        if !view.emulated.is_empty() {
            v.push(Item::info("Its save file", view.emulated.join(" ")));
        }
        v.push(Item::info("Add or leave out a folder", IN_DESKTOP));
        v.push(Item::action("Switch to desktop mode", Act::SwitchDesktop));
        v
    }

    /// A on a backup: a centred question first (Cancel selected). While a game runs it is
    /// refused at once, with the reason (`restore_saves` says it).
    pub(super) fn ask_restore_saves(&mut self, st: &mut AppState, id: GameId, path: PathBuf, now: f64) {
        if st.restore_waits(id) || st.saves.restoring.is_some() {
            st.restore_saves(id, path);
            self.refresh_save_backups(st);
            return;
        }
        let view = st.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        // From the game's own menu, or from the Save backups page (any backup listed there).
        let listed = st.saves.totals.as_ref().and_then(|t| t.all.iter().flatten().find(|b| b.path == path));
        let Some(b) = view.and_then(|v| v.backups.iter().find(|b| b.path == path)).or(listed).cloned() else {
            return;
        };
        st.saves.newer = None;
        st.count_newer(id, &b.path);
        if cards::is_card_id(id) {
            let title = format!("The backup from {}", store::when_in_text(b.created));
            let m = Menu::new(MenuKind::CardPick(id, path.clone()), title, card_items(st, id, &path), now)
                .with_subtitle(crate::ui::game_name(st, id))
                .wide();
            self.menus.push(m);
            return;
        }
        let text = restore_text(st, id, &b.path);
        let mut m = Menu::new(
            MenuKind::RestoreSaves(id),
            format!("Restore the backup from {}?", store::when_in_text(b.created)),
            vec![
                Item::info("Restore", text),
                Item::action("Restore", Act::RestoreSaves(id, path)).danger(),
                Item::action("Cancel", Act::CloseMenu),
            ],
            now,
        )
        .with_subtitle(crate::ui::game_name(st, id))
        .centred()
        .wide();
        // A stray double press must not replace the saves.
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// One game of a memory card's backup was picked, or the whole card: the question before that.
    pub(super) fn ask_card_part(&mut self, st: &mut AppState, id: GameId, path: PathBuf, pick: Pick, now: f64) {
        let title = match pick.game() {
            Some(name) => format!("Restore {name}?"),
            None => cards::ASK.to_string(),
        };
        let items = vec![
            Item::info("Restore", card_text(st, id, &path, &pick)),
            Item::action("Restore", Act::RestoreCardPart(id, path, pick)).danger(),
            Item::action("Cancel", Act::CloseMenu),
        ];
        let mut m = Menu::new(MenuKind::RestoreSaves(id), title, items, now)
            .with_subtitle(crate::ui::game_name(st, id))
            .centred()
            .wide();
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// The confirm's Restore: back to the Save backups menu, which shows how it goes.
    pub(super) fn restore_saves(&mut self, st: &mut AppState, id: GameId, path: PathBuf, pick: &Pick) {
        // (What it asks about isn't on screen yet.)
        if st.restore_looks() {
            st.notify(AppState::LOOKING);
            return;
        }
        if !self.asked_as_shown(st, &MenuKind::RestoreSaves(id)) {
            return;
        }
        if self.menus.last().is_some_and(|m| m.kind == MenuKind::RestoreSaves(id)) {
            self.menus.pop();
        }
        if self.menus.last().is_some_and(|m| matches!(m.kind, MenuKind::CardPick(..))) {
            self.menus.pop();
        }
        // (Backups restored to another game: that game's own from now on, so back to the page.)
        while self.menus.last().is_some_and(|m| m.kind == MenuKind::GivePick) {
            self.menus.pop();
            if self.menus.last().is_some_and(|m| matches!(m.kind, MenuKind::BackupsGame(_))) {
                self.menus.pop();
            }
        }
        st.restore_part(id, path, pick);
        self.refresh_save_backups(st);
    }

    /// The question `kind` on screen said all there is to say. Else it does from now on, and Restore has to
    /// be chosen again: only what it said is agreed to.
    pub(super) fn asked_as_shown(&mut self, st: &mut AppState, kind: &MenuKind) -> bool {
        let text = |ui: &Self| {
            let m = ui.menus.last().filter(|m| m.kind == *kind)?;
            m.items.first()?.value.clone()
        };
        let shown = text(self);
        self.refresh_save_backups(st);
        let same = text(self) == shown;
        if !same {
            st.notify(AppState::SAYS_MORE);
        }
        same
    }

    pub(super) fn refresh_save_backups(&mut self, st: &AppState) {
        self.refresh_backups_page(st);
        for m in &mut self.menus {
            match m.kind.clone() {
                MenuKind::SaveBackups(id) => m.replace_items(Self::save_backup_items(st, id)),
                MenuKind::SavesAll(id) => m.replace_items(Self::all_backups_items(st, id)),
                MenuKind::SavesChoices(id) => m.replace_items(Self::saves_choices_items(st, id)),
                MenuKind::CardPick(id, path) => m.replace_items(card_items(st, id, &path)),
                // The saves that will stay are counted while it asks.
                MenuKind::RestoreSaves(id) => {
                    let mut items = m.items.clone();
                    let asked = items.iter().find_map(|i| match &i.act {
                        Some(Act::RestoreSaves(_, path)) => Some(restore_text(st, id, path)),
                        Some(Act::RestoreCardPart(_, path, pick)) => Some(card_text(st, id, path, pick)),
                        _ => None,
                    });
                    if let (Some(text), Some(first)) = (asked, items.first_mut()) {
                        *first = Item::info("Restore", text);
                        m.replace_items(items);
                    }
                }
                _ => {}
            }
        }
    }

    /// Settings → General: the switch, and once on, after playing and "Back up all saves now".
    pub(super) fn saves_settings_items(st: &AppState, v: &mut Vec<Item>) {
        let c = &st.config.save_backups;
        v.push(Item::heading("Save backups"));
        v.push(
            Item::value("Back up game saves", settings::on(c.enabled), Act::Setting(menu::Setting::SaveBackups))
                .with_help(format!(
                    "Lodestar keeps copies of your games' saves, so you can go back to an earlier one. {}: {}",
                    crate::saves::EXPERIMENTAL,
                    crate::saves::EXPERIMENTAL_NOTE
                )),
        );
        if !c.enabled {
            // (Those of before, and what a sync replaced.)
            if st.has_backups() {
                let value = st.backed_up_count();
                v.push(Item::value("Your backups", value, Act::BackupsPageMenu).with_help(KEPT));
            }
            return;
        }
        let when = c.when();
        v.push(Item::value("When to back up", when.label(), Act::SavesWhenMenu(None)).with_help(when.says()));
        let keep = c.keep_rule();
        v.push(Item::value("How long to keep backups", keep.label(), Act::SavesKeepMenu(None)).with_help(keep.says()));
        v.push(
            Item::value(
                "Mark games that are backed up",
                settings::on(c.show_mark),
                Act::Setting(menu::Setting::SavesMark),
            )
            .with_help("A floppy disk with a tick on games whose saves are backed up."),
        );
        // (No list has the mark in controller mode: that switch is in desktop mode.)
        if c.show_mark {
            v.push(
                Item::value(
                    "On the game's page",
                    settings::on(c.mark_page),
                    Act::Setting(menu::Setting::SavesMarkPage),
                )
                .with_help("The page also says when the saves changed since the last backup."),
            );
        }
        let progress = st.saves.progress.as_ref().filter(|(_, of, _)| *of > 0);
        let value = progress.map(|(done, of, _)| format!("{} of {of}", (done + 1).min(*of))).unwrap_or_default();
        v.push(Item::value("Back up all saves now", value, Act::BackUpAllSaves));
        let away = folder_away(st);
        let mut text = String::new();
        if let Some(t) = st.saves.totals.as_ref().filter(|_| away.is_none()) {
            text = format!("Backups use {}", size_label(t.bytes));
            if let Some(mb) = c.total_limit_mb {
                text.push_str(&format!(" (of {})", crate::saves::mb_label(mb)));
            }
            text.push_str(". ");
            if let Some(line) = crate::sharing_app::saves::copies_line(t) {
                text.push_str(&line);
                text.push(' ');
            }
        }
        if let Some(n) = &st.saves.notice {
            text.push_str(n);
            text.push(' ');
        }
        text.push_str(
            "The backup folder, the space for backups and a game's own save folders are in desktop mode: Settings → Save \
             backups.",
        );
        v.extend(away.into_iter().flatten());
        v.extend(super::backups::moving_items(st));
        v.push(Item::info("Backups", text));
        // Every game's backups: the newest ten here, all on the Save backups page.
        let games = st.backed_up_games();
        if !games.is_empty() {
            v.push(Item::heading("Your backups"));
            for g in games.iter().take(10) {
                let n =
                    if g.backups.len() == 1 { "1 backup".to_string() } else { format!("{} backups", g.backups.len()) };
                let what = if g.only_settings() { " · only its settings" } else { "" };
                let value = format!("{} · {n} · {}{what}", store::day_label(g.newest), size_label(g.bytes));
                v.push(Item::value(&g.name, value, Act::BackupsGame(g.key.clone())));
            }
            if games.len() > 10 {
                v.push(Item::action(format!("Show all {}", games.len()), Act::BackupsPageMenu));
            }
        }
        Self::cloud_source_items(st, v);
    }

    /// "When to back up", for all games or one: the choices, the one in use selected.
    pub(super) fn open_saves_when(&mut self, st: &AppState, id: Option<GameId>, now: f64) {
        let all = st.config.save_backups.when();
        let cur = if id.is_some() { game_rules(st, id).when() } else { Some(all) };
        let row = |w: Option<When>| {
            let says = w.unwrap_or(all).says();
            (w.map_or_else(|| same(&all.label()), When::label), Act::SavesWhen(id, w), says)
        };
        let m = choice_menu(MenuKind::SavesWhen, "When to back up", cur, &When::CHOICES, id.is_some(), row, now);
        self.menus.push(m);
    }

    /// "How long to keep backups", likewise.
    pub(super) fn open_saves_keep(&mut self, st: &AppState, id: Option<GameId>, now: f64) {
        let all = st.config.save_backups.keep_rule();
        let cur = if id.is_some() { game_rules(st, id).keep() } else { Some(all) };
        let row = |k: Option<Keep>| {
            let k_used = k.unwrap_or(all);
            let says = if id.is_some() { k_used.says_of_one() } else { k_used.says() };
            (k.map_or_else(|| same(&all.label()), Keep::label), Act::SavesKeep(id, k), says)
        };
        let title = "How long to keep backups";
        self.menus.push(choice_menu(MenuKind::SavesKeep, title, cur, &Keep::CHOICES, id.is_some(), row, now));
    }

    /// One picked: kept, and back to where it was asked.
    pub(super) fn pick_saves_when(&mut self, st: &mut AppState, id: Option<GameId>, w: Option<When>) {
        match (id, w) {
            (Some(id), w) => st.set_game_when(id, w),
            (None, w) => st.config.save_backups.set_when(w.unwrap_or_default()),
        }
        self.saves_choice_made(st);
    }

    pub(super) fn pick_saves_keep(&mut self, st: &mut AppState, id: Option<GameId>, k: Option<Keep>) {
        match (id, k) {
            (Some(id), k) => st.set_game_keep(id, k),
            (None, Some(k)) => st.config.save_backups.set_keep_rule(k),
            (None, None) => {}
        }
        self.saves_choice_made(st);
    }

    fn saves_choice_made(&mut self, st: &mut AppState) {
        st.save_config();
        self.menus.retain(|m| !matches!(m.kind, MenuKind::SavesWhen | MenuKind::SavesKeep));
        self.refresh_settings(st);
        self.refresh_save_backups(st);
    }

    /// "Also back up games whose saves are kept in the cloud": a switch per source.
    fn cloud_source_items(st: &AppState, v: &mut Vec<Item>) {
        let backed = st.config.save_backups.cloud_backed();
        let counts = st.saves.cloud_counts.as_deref();
        let choices = crate::saves::cloud_choices(&st.config.save_backups, counts);
        // Not counted yet, or no game's saves in a cloud: said under the heading.
        if counts.is_none() {
            v.push(Item::info(crate::saves::CLOUD_HEADING, crate::saves::CLOUD_COUNTING));
        } else if choices.is_empty() {
            v.push(Item::info(crate::saves::CLOUD_HEADING, crate::saves::CLOUD_NONE));
        } else {
            v.push(Item::heading(crate::saves::CLOUD_HEADING));
        }
        for (s, n) in choices.iter().copied() {
            v.push(
                Item::value(s.label(n), settings::on(backed.contains(&s)), Act::Setting(menu::Setting::SavesCloud(s)))
                    .with_help(crate::saves::CLOUD_HELP),
            );
        }
    }

    /// The category the player is in or on (as the Library menu's "Song for …" finds it), its
    /// name and its games.
    pub(super) fn saves_category(&self, st: &AppState) -> Option<(String, Vec<GameId>)> {
        let i = match self.screen {
            Screen::Details | Screen::Games => self.cur,
            Screen::Home if !self.home.rail_focus => self.home.rows.get(self.home.row).map(|(ci, _)| *ci),
            Screen::Collections if !self.home.rail_focus => Some(self.coll_sel),
            _ => None,
        }?;
        let c = self.colls.get(i)?;
        let ids = self.colls_games.get(i)?.iter().filter_map(|&k| st.library.games.get(k)).map(|g| g.id).collect();
        Some((card_name(&c.collection), ids))
    }

    /// Menu → Library → "Back up saves" (of the category on screen).
    pub(super) fn back_up_category_saves(&mut self, st: &mut AppState) {
        if let Some((_, ids)) = self.saves_category(st) {
            st.back_up_saves(&ids);
        }
        self.close_menus(st);
    }

    /// Per frame: the menus showing save backups follow the backup thread's answers (and a
    /// game starting or closing).
    pub(super) fn refresh_saves(&mut self, st: &mut AppState) {
        // (However the question was closed.)
        if st.remove_question().is_some() && !self.menus.iter().any(|m| m.kind == MenuKind::RemoveBackup) {
            st.keep_asked();
        }
        let shows = |k: &MenuKind| {
            matches!(
                k,
                MenuKind::SaveBackups(_)
                    | MenuKind::SavesAll(_)
                    | MenuKind::SavesChoices(_)
                    | MenuKind::RestoreSaves(_)
                    | MenuKind::CardPick(..)
                    | MenuKind::Settings
                    | MenuKind::GameOptions(_)
                    | MenuKind::Library
                    | MenuKind::BackupsPage
                    | MenuKind::BackupsGame(_)
                    | MenuKind::BackupContents(_)
                    | MenuKind::RemoveBackup
                    | MenuKind::RestorePick
                    | MenuKind::GivePick
            )
        };
        if !self.menus.iter().any(|m| shows(&m.kind)) {
            return;
        }
        let s = &st.saves;
        let view = s.view.as_ref().map(|(id, v)| {
            let v = v.as_ref().map(|v| {
                (
                    v.backups.len(),
                    v.backups.first().map(|b| (b.created, b.path.clone())),
                    v.folders.len(),
                    v.known,
                    v.away,
                )
            });
            (*id, v)
        });
        let sig = hash_of((
            s.busy,
            &s.progress,
            view,
            s.restoring,
            &s.restored,
            s.totals.as_ref().map(|t| (t.bytes, t.backups, t.games, t.all.len(), t.away.is_some())),
            (
                // The page names games: a renamed or removed one shows at once.
                (hash_of((&s.batch, &s.last_all, &s.left_out)), st.library.generation),
                s.contents.len(),
                s.contents.values().filter(|r| !matches!(r, Err(w) if w.is_empty())).count(),
            ),
            (&s.notice, &s.newer, st.offers_found(), st.remove_question(), st.moving_says()),
            (st.config.save_backups.enabled, &st.config.save_backups.cloud_sources),
            &s.cloud_counts,
            st.launcher.active_games(),
            crate::ui::launching::running(st),
        ));
        if self.saves_sig == sig {
            return;
        }
        self.saves_sig = sig;
        self.refresh_save_backups(st);
        let games: Vec<GameId> = self
            .menus
            .iter()
            .filter_map(|m| if let MenuKind::GameOptions(id) = m.kind { Some(id) } else { None })
            .collect();
        for id in games {
            self.refresh_game_options(st, id);
        }
        self.refresh_quick(st);
    }
}

/// What isn't in its backups, or not known of its saves, and the way on.
fn what_is_missing(
    st: &AppState,
    view: &crate::saves::worker::View,
    status: &Option<crate::saves_app::SaveStatus>,
    v: &mut Vec<Item>,
) {
    if let Some(note) = crate::saves_app::page_note(view, &st.paths.home) {
        v.push(Item::info("Not complete", note));
    }
    if !view.known && view.folders.is_empty() && !view.left_out {
        let how = ADD_FOLDER;
        let by_hand = |h: &crate::saves::emu::added::Hint| format!("{} {IN_DESKTOP}", h.text).trim().to_string();
        let by_hand = view.hint.as_ref().map(by_hand);
        // Why it isn't known is in the status line above, unless that has something else to say
        // (its backups).
        use crate::saves_app::SaveStatus::{NotPlayed, Unknown, Unplaced};
        v.extend(if let Some(u) = &view.unplaced {
            match by_hand {
                how if !matches!(status, Some(Unplaced(_))) => {
                    let text = format!("{} {}", u.line(), how.unwrap_or_default());
                    Some(Item::info("Where are its saves?", text.trim_end()))
                }
                how => how.map(|how| Item::info("Add its saves", how)),
            }
        } else if matches!(status, Some(Unknown { .. } | NotPlayed)) {
            Some(Item::info("Add its save folder", how))
        } else {
            let shared =
                if view.prefix_shared { format!(" {}", crate::saves::SHARED_PREFIX_NOTE) } else { String::new() };
            Some(Item::info("Where are its saves?", format!("{UNKNOWN_GAME}{shared} {how}")))
        });
        if view.unplaced.is_none() || view.hint.is_some() {
            v.push(Item::action("Switch to desktop mode", Act::SwitchDesktop));
        }
    }
    if matches!(status, Some(crate::saves_app::SaveStatus::OnlySettings { registry: false })) {
        v.push(Item::info("Add its save folder", ADD_FOLDER));
        v.push(Item::action("Switch to desktop mode", Act::SwitchDesktop));
    }
}

/// Where the player adds saves of an emulated game.
const IN_DESKTOP: &str = "In desktop mode: right-click the game → Saves → Save folders and choices… → Advanced.";
const ADD_FOLDER: &str = "In desktop mode: right-click the game → Saves → Save folders and choices… → Add folder…";

/// When the backup at `path` was made.
fn created(st: &AppState, path: &std::path::Path) -> i64 {
    let listed = st.saves.totals.iter().flat_map(|t| t.all.iter().flatten());
    let shown = st.saves.view.iter().filter_map(|(_, v)| v.as_ref()).flat_map(|v| &v.backups);
    listed.chain(shown).find(|b| b.path == path).map(|b| b.created).unwrap_or_default()
}

/// What can be picked of a memory card's backup.
fn card_items(st: &AppState, id: GameId, path: &std::path::Path) -> Vec<Item> {
    let q = st.card_question(id, path, created(st, path), None);
    let act = |pick: Pick| Act::AskCardPart(id, path.to_path_buf(), pick);
    if q.of.is_empty() && q.pick.is_none() {
        return vec![Item::info("Restore", q.text)];
    }
    let game = |g: &cards::InBackup| Item::value(&g.name, g.now.label(), act(Pick::Game(g.name.clone())));
    let mut v = vec![Item::heading(cards::WHAT)];
    v.extend(q.of.iter().map(game));
    v.push(Item::value(cards::WHOLE_CARD, cards::WHOLE_CARD_HELP, act(Pick::Whole)));
    v
}

/// What the question before that says.
fn card_text(st: &AppState, id: GameId, path: &std::path::Path, pick: &Pick) -> String {
    let said = st.card_question(id, path, created(st, path), Some(pick)).text;
    let notes = [
        Some(said),
        st.fuller_backup_note(id, path),
        st.given_note(id, path),
        st.offers_note(id, path),
        st.left_note(id, path),
        st.newer_note(id, path),
    ];
    notes.into_iter().flatten().collect::<Vec<_>>().join("\n\n")
}

/// What the question before a restore says.
fn restore_text(st: &AppState, id: GameId, backup: &std::path::Path) -> String {
    let notes = [
        st.settings_backup(backup).then(|| crate::saves::SETTINGS_BACKUP.to_string()),
        st.fuller_backup_note(id, backup),
        st.given_note(id, backup),
        st.offers_note(id, backup),
        Some(RESTORE_NOTE.to_string()),
        st.accounts_note(id, backup),
        st.left_note(id, backup),
        st.emulated_note(id, backup),
        st.newer_note(id, backup),
        st.restore_cloud_note(&[id]),
    ];
    notes.into_iter().flatten().collect::<Vec<_>>().join("\n\n")
}

/// When a game, or a memory card, is backed up and how long its backups are kept.
pub(super) fn own_choices(st: &AppState, id: GameId, head: &str, v: &mut Vec<Item>) {
    let (all, own) = (&st.config.save_backups, game_rules(st, Some(id)));
    let or_same = |own: Option<String>| own.unwrap_or_else(|| "Same as all games".into());
    v.push(Item::heading(head));
    let when = all.enabled.then(|| {
        Item::value("When to back up", or_same(own.when().map(When::label)), Act::SavesWhenMenu(Some(id)))
            .with_help(own.when().unwrap_or(all.when()).says())
    });
    v.extend(when);
    v.push(
        Item::value("How long to keep backups", or_same(own.keep().map(Keep::label)), Act::SavesKeepMenu(Some(id)))
            .with_help(own.keep().unwrap_or(all.keep_rule()).says_of_one()),
    );
}

/// The game's own choices.
fn game_rules(st: &AppState, id: Option<GameId>) -> crate::saves::GameRules {
    let g = id.and_then(|id| st.saves_game(id));
    g.map(|g| st.game_rules(g)).unwrap_or_default()
}

fn same(all: &str) -> String {
    format!("Same as all games ({all})")
}

/// A menu of `choices` with the one in use (first, when it isn't among them) selected; `game`:
/// with "Same as all games" (None) above them. `row`: a choice's label, act and help.
fn choice_menu<T: Copy + PartialEq>(
    kind: MenuKind,
    title: &str,
    cur: Option<T>,
    choices: &[T],
    game: bool,
    row: impl Fn(Option<T>) -> (String, Act, String),
    now: f64,
) -> Menu {
    let same = game.then_some(None);
    let other = cur.filter(|c| !choices.contains(c)).map(Some);
    let items = same
        .into_iter()
        .chain(other)
        .chain(choices.iter().copied().map(Some))
        .map(|c| {
            let (label, act, help) = row(c);
            Item::value(label, if c == cur { "In use" } else { "" }, act).with_help(help)
        })
        .collect();
    let mut m = Menu::new(kind, title, items, now).wide();
    m.select_act(&row(cur).1);
    m
}

/// The backups of another game the player restored to this one, with the way to take that back.
pub(super) fn given_items(st: &AppState, id: GameId, v: &mut Vec<Item>) {
    let (label, more) = crate::saves_app::not_its(id);
    for (key, from) in st.given_to(id) {
        let head = if cards::is_card_id(id) { "Backups of another card" } else { "Backups of another game" };
        v.push(Item::info(head, crate::saves_app::given_line(&from)));
        v.push(Item::action(label, Act::TakeBack(key)).with_help(more));
    }
}
