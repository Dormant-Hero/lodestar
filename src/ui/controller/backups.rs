//! The Save backups page in controller mode (Menu → Library → Save backups; the work is
//! `saves_app.rs`'s, the desktop page is `desktop/backups.rs`): every game with backups, newest
//! first; a game's Restore saves (its newest backup, one question) and its backups, each with
//! what it holds (folders and files by name and size, from the backup's own list); "Restore
//! latest for several games" (tick games, one question); then what the last "Back up all" did
//! and the games it leaves out, with why.

use super::*;
use crate::saves::contents::files_label;
use crate::saves::store::{self, Backup};
use crate::saves::{short_path, size_label};
use crate::saves_app::{BackedUp, LatestNotes, Went, cards as card_text, remove};
use std::path::PathBuf;

fn backups_word(n: usize) -> String {
    if n == 1 { "1 backup".to_string() } else { format!("{n} backups") }
}

fn games_word(n: usize) -> String {
    if n == 1 { "1 game".to_string() } else { format!("{n} games") }
}

impl ControllerUi {
    /// Menu → Library → Save backups.
    pub(super) fn open_backups_page(&mut self, st: &mut AppState, now: f64) {
        st.open_backups_page();
        let m = Menu::new(MenuKind::BackupsPage, "Save backups", self.backups_page_items(st), now)
            .with_subtitle(crate::saves::EXPERIMENTAL)
            .wide();
        self.menus.push(m);
    }

    /// The page's lines: what the backups use, Back up all, Restore latest for several games,
    /// the games newest first, what the last "Back up all" did and what it leaves out.
    pub(super) fn backups_page_items(&self, st: &AppState) -> Vec<Item> {
        let s = &st.saves;
        let (games, cards) = st.games_and_cards();
        let mut v = vec![];
        let progress = s.progress.as_ref().filter(|(_, of, _)| *of > 0);
        let value = progress.map(|(done, of, _)| format!("{} of {of}", (done + 1).min(*of))).unwrap_or_default();
        if st.config.save_backups.enabled {
            v.push(Item::value("Back up all saves now", value, Act::BackUpAllSaves));
        }
        v.extend(moving_items(st));
        if games.iter().filter(|g| g.tickable()).count() > 1 {
            v.push(Item::action("Restore latest for several games", Act::RestorePickMenu).with_help(
                "After a reinstall or on a new computer: tick games, and each one's newest backup goes back.",
            ));
        }
        if let Some(b) = &s.batch {
            v.push(Item::info("Restore latest", batch_lines(b)));
        }
        if let Some(l) = &s.last_all {
            v.push(Item::info(format!("Last \"Back up all\" · {}", store::when_label(l.when)), last_all_lines(l)));
        }
        let listed = s.totals.as_ref().is_some_and(|t| t.away.is_none());
        if listed && !cards.is_empty() {
            v.push(Item::heading("Memory cards"));
            for c in &cards {
                let last = match c.backups.len() {
                    0 => "Not backed up yet".to_string(),
                    n => format!("{} · {}", store::day_label(c.newest), backups_word(n)),
                };
                let on = c.id.and_then(|id| st.card_games(id, true)).map(|on| card_text::on_line(&on));
                let help = [on.as_deref(), Some(card_text::ABOUT)].into_iter().flatten().collect::<Vec<_>>().join(" ");
                v.push(Item::value(&c.name, last, Act::BackupsGame(c.key.clone())).with_help(help));
            }
        }
        match s.totals.as_ref() {
            None => v.push(Item::info("Backups", "Reading the backup folder…")),
            Some(t) if t.away.is_some() => v.extend(super::saves::folder_away(st).into_iter().flatten()),
            Some(_) if games.is_empty() && !cards.is_empty() => {}
            Some(_) if games.is_empty() && !st.config.save_backups.enabled => v.push(Item::info("Backups", "None.")),
            Some(_) if games.is_empty() => {
                v.push(Item::info("Backups", "None yet. \"Back up all saves now\" makes the first ones."))
            }
            Some(t) => {
                v.push(Item::heading(format!(
                    "{} of {} · {}",
                    backups_word(t.backups),
                    card_text::count_listed(&games, &cards),
                    size_label(t.bytes)
                )));
                // Games no longer in the library last, under their own heading.
                let (mine, gone): (Vec<&BackedUp>, Vec<&BackedUp>) = games.iter().partition(|g| g.id.is_some());
                for (i, g) in mine.iter().chain(&gone).enumerate() {
                    if i == mine.len() {
                        // (Those a game is still asked about may be of one that is.)
                        let asked = gone.iter().any(|g| st.asked_about(&g.key).is_some());
                        let title = if asked { "Other backups" } else { "Backups for games not in your library" };
                        v.push(Item::heading(title));
                    }
                    let value = format!(
                        "{} · {} · {}",
                        store::day_label(g.newest),
                        backups_word(g.backups.len()),
                        size_label(g.bytes)
                    );
                    let value = if g.only_settings() { format!("Only its settings · {value}") } else { value };
                    v.push(Item::value(&g.name, value, Act::BackupsGame(g.key.clone())));
                }
            }
        }
        match st.left_out_groups() {
            None => v.push(Item::info("Left out of \"Back up all\"", "Looking…")),
            Some(groups) if groups.is_empty() => {}
            Some(groups) => {
                v.push(Item::heading("Left out of \"Back up all\""));
                for (k, games) in groups {
                    let names: Vec<&str> = games.iter().map(|(_, n)| n.as_str()).collect();
                    v.push(Item::info(format!("{} ({})", k.heading(), games.len()), names.join(", ")));
                }
            }
        }
        v
    }

    /// A on a game of the page: its Restore saves and its backups.
    pub(super) fn open_backups_game(&mut self, st: &AppState, key: String, now: f64) {
        let Some(g) = listed(st).into_iter().find(|g| g.key == key) else { return };
        let m = Menu::new(MenuKind::BackupsGame(key), "Save backups", Self::backups_game_items(st, &g), now)
            .with_subtitle(g.name.clone())
            .wide();
        self.menus.push(m);
    }

    fn backups_game_items(st: &AppState, g: &BackedUp) -> Vec<Item> {
        let mut v = vec![];
        if let Some(id) = g.id.filter(|_| g.is_card()) {
            let on =
                st.card_games(id, true).map_or_else(|| card_text::NOTHING.to_string(), |on| card_text::on_line(&on));
            v.push(Item::info("Memory card", format!("{on} {}", card_text::ABOUT)));
            v.push(Item::action("Back up now", Act::BackUpSaves(id)));
        }
        match (g.id, g.latest()) {
            (Some(id), Some(b)) => {
                v.push(
                    Item::value(
                        if g.is_card() { "Restore…".into() } else { format!("Restore {}", b.what()) },
                        format!("from {}", store::when_in_text(b.created)),
                        Act::AskRestoreSaves(id, b.path.clone()),
                    )
                    .with_help("Puts its newest backup back. It asks first."),
                );
                restored_lines(st, id, &mut v);
            }
            (None, _) if let Some(ask) = st.asked_about(&g.key) => {
                v.push(Item::info("Whose backups are these?", ask.text()));
                for (label, same) in ask.answers() {
                    v.push(Item::action(label, Act::SavesNumber(ask.id, ask.of.clone(), same)));
                }
            }
            (None, _) if g.is_card() => {
                let can = !st.give_targets(&g.key).is_empty();
                v.push(Item::info("Memory card", card_text::not_here(g, can)));
                if can {
                    let help = "Puts its newest backup on a card with the same file name. It asks first.";
                    v.push(Item::action("Restore to another card…", Act::GivePick(g.key.clone())).with_help(help));
                }
            }
            (None, _) if st.give_targets(&g.key).is_empty() => {
                v.push(Item::info("Not in your library", "This game isn't in your library."));
            }
            (None, _) => {
                v.push(
                    Item::action("Restore to a game…", Act::GivePick(g.key.clone()))
                        .with_help("Restores its newest backup to a game of your library. It asks first."),
                );
                v.push(Item::info(
                    "Not in your library",
                    "If you have this game under another name, restore its saves to that game.",
                ));
            }
            _ => {}
        }
        if g.only_settings() {
            v.push(Item::info(crate::saves::ONLY_SETTINGS, "Its backups don't have them either."));
        }
        if let Some(id) = g.id {
            super::saves::given_items(st, id, &mut v);
        }
        if let Some(id) = g.id.filter(|_| g.is_card()) {
            super::saves::own_choices(st, id, "This card", &mut v);
        }
        v.push(Item::heading("Backups"));
        if g.backups.is_empty() {
            v.push(Item::info("Backups", "None yet."));
        }
        for b in &g.backups {
            let value = if b.newer {
                "Made by a newer Lodestar".to_string()
            } else {
                let what = b.lacks();
                format!("{} · {} · {}{what}", b.label(), files_label(b.files), size_label(b.size))
            };
            v.push(Item::value(store::when_label(b.created), value, Act::BackupContents(b.path.clone())));
        }
        v
    }

    /// "Restore to a game…": the games these backups can go to, each with the question before a restore.
    pub(super) fn open_give_pick(&mut self, st: &AppState, key: String, now: f64) {
        let Some(e) = st.backed_up_games().into_iter().find(|g| g.key == key) else { return };
        let Some(b) = e.latest() else { return };
        let games = st.give_targets(&key).into_iter().filter_map(|id| st.saves_game(id));
        let item = |g: &crate::model::Game| {
            let of = match crate::saves::emu::card::file(g) {
                Some(p) => short_path(p, &st.paths.home),
                None => super::emu::source_label(g),
            };
            Item::value(g.display_name(), of, Act::AskRestoreSaves(g.id, b.path.clone()))
        };
        let title = if e.is_card() { "Restore to which card?" } else { "Restore to which game?" };
        let m =
            Menu::new(MenuKind::GivePick, title, games.map(item).collect(), now).with_subtitle(e.name.clone()).wide();
        self.menus.push(m);
    }

    /// The backups aren't of the game they were restored to: back to the page if it has no others.
    pub(super) fn take_back(&mut self, st: &mut AppState, key: &str) {
        st.take_back(key);
        self.leave_gone_backups(st);
    }

    /// Whether what is under `of` is the game's is answered: likewise, as the page may have shown them.
    pub(super) fn answer_number(&mut self, st: &mut AppState, id: GameId, of: &str, same: bool) {
        st.answer_number(id, of, same);
        self.leave_gone_backups(st);
    }

    fn leave_gone_backups(&mut self, st: &AppState) {
        let left = listed(st);
        let gone = |m: &Menu| matches!(&m.kind, MenuKind::BackupsGame(k) if left.iter().all(|g| g.key != *k));
        if self.menus.last().is_some_and(gone) {
            self.menus.pop();
        }
        self.refresh_save_backups(st);
    }

    /// A on a backup: what it holds, and Restore this backup.
    pub(super) fn open_backup_contents(&mut self, st: &mut AppState, path: PathBuf, now: f64) {
        st.backup_contents(&path);
        let Some((g, b)) = find_backup(st, &path) else { return };
        let m = Menu::new(
            MenuKind::BackupContents(path),
            store::when_label(b.created),
            Self::backup_contents_items(st, &g, &b),
            now,
        )
        .with_subtitle(g.name.clone())
        .wide();
        self.menus.push(m);
    }

    fn backup_contents_items(st: &AppState, g: &BackedUp, b: &Backup) -> Vec<Item> {
        let mut v = vec![];
        if let Some(id) = g.id.filter(|_| !b.newer) {
            v.push(Item::action("Restore this backup", Act::AskRestoreSaves(id, b.path.clone())));
            if b.settings {
                v.push(Item::info("Only settings", crate::saves::SETTINGS_BACKUP));
            }
            restored_lines(st, id, &mut v);
        } else if b.newer {
            v.push(Item::info("Made by a newer Lodestar", "Update Lodestar to restore it."));
        }
        match st.saves.contents.get(&b.path) {
            Some(Ok(h)) => {
                v.push(Item::heading(format!("What it holds · {} · {}", files_label(h.files), size_label(h.bytes))));
                for f in &h.folders {
                    // The counts on a line of their own: a long folder fills the heading.
                    let mut lines = vec![format!("{} · {}", files_label(f.files), size_label(f.bytes))];
                    lines.extend(
                        f.entries
                            .iter()
                            .map(|e| {
                                if e.dir {
                                    format!("{}/  ·  {} · {}", e.name, files_label(e.files), size_label(e.bytes))
                                } else {
                                    format!("{}  ·  {}", e.name, size_label(e.bytes))
                                }
                            })
                            .collect::<Vec<_>>(),
                    );
                    if let Some((n, files, bytes)) = f.more {
                        lines.push(format!("and {n} more ({}, {})", files_label(files), size_label(bytes)));
                    }
                    v.push(Item::info(short_path(&f.path, &st.paths.home), lines.join("\n")));
                }
                if h.skipped > 0 {
                    v.push(Item::info(
                        "Left out when it was made",
                        format!("{} (links or special files).", files_label(h.skipped)),
                    ));
                }
            }
            Some(Err(why)) if !why.is_empty() => {
                v.push(Item::info("What it holds", format!("Couldn't be read: {why}")))
            }
            _ => v.push(Item::info("What it holds", "Reading its list of files…")),
        }
        v.push(Item::action(remove::ACTION, Act::AskRemoveBackup(b.path.clone())).with_help("It asks first."));
        v
    }

    /// The question before a backup is removed (Cancel selected).
    pub(super) fn ask_remove_backup(&mut self, st: &mut AppState, path: &std::path::Path, now: f64) {
        st.ask_remove(path);
        let Some(q) = st.remove_question().filter(|q| q.path == path) else { return };
        let mut m = Menu::new(MenuKind::RemoveBackup, remove::ASK, remove_items(&q), now)
            .with_subtitle(q.name)
            .centred()
            .wide();
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// Its Remove: back to the list the backup was in.
    pub(super) fn remove_backup(&mut self, st: &mut AppState) {
        let Some(q) = st.remove_question() else { return };
        if !q.ready {
            st.notify(AppState::LOOKING);
            return;
        }
        if !self.asked_as_shown(st, &MenuKind::RemoveBackup) {
            return;
        }
        self.menus.retain(|m| m.kind != MenuKind::RemoveBackup && m.kind != MenuKind::BackupContents(q.path.clone()));
        st.remove_asked(&q);
    }

    /// "Restore latest for several games": the games, each ticked or not, and the button.
    pub(super) fn open_restore_pick(&mut self, st: &AppState, now: f64) {
        self.restore_ticked.clear();
        let m = Menu::new(MenuKind::RestorePick, "Restore latest", self.restore_pick_items(st), now)
            .with_subtitle("Tick the games to restore")
            .wide();
        self.menus.push(m);
    }

    fn restore_pick_items(&self, st: &AppState) -> Vec<Item> {
        let games: Vec<BackedUp> = st.backed_up_games().into_iter().filter(|g| g.tickable()).collect();
        let n = games.iter().filter(|g| g.id.is_some_and(|id| self.restore_ticked.contains(&id))).count();
        let mut v = vec![];
        if n > 0 {
            v.push(Item::action(format!("Restore latest for these ({n})"), Act::AskRestoreLatest));
        } else {
            v.push(Item::info("Restore latest", "Tick the games whose newest backup should go back."));
        }
        // (One line for both, so the selection stays on it.)
        if !games.is_empty() {
            v.push(Item::action(if n < games.len() { "Tick all" } else { "Untick all" }, Act::RestoreTickAll));
        }
        v.push(Item::heading("Games"));
        for g in &games {
            let Some(id) = g.id else { continue };
            let on = self.restore_ticked.contains(&id);
            let latest = g.latest().map(|b| store::day_label(b.created)).unwrap_or_default();
            let latest = if g.only_settings() { format!("{latest} · only its settings") } else { latest };
            let value = if on { format!("✓ Ticked · {latest}") } else { latest };
            v.push(Item::value(&g.name, value, Act::RestoreTick(id)));
        }
        v
    }

    pub(super) fn restore_tick(&mut self, st: &AppState, id: GameId) {
        if !self.restore_ticked.remove(&id) {
            self.restore_ticked.insert(id);
        }
        self.show_ticks(st);
    }

    pub(super) fn restore_tick_all(&mut self, st: &AppState) {
        let all = st.backed_up_games().into_iter().filter(|g| g.tickable()).filter_map(|g| g.id).collect();
        // (Not what it holds besides: a game whose backups are gone since it was ticked.)
        self.restore_ticked = if self.restore_ticked.is_superset(&all) { Default::default() } else { all };
        self.show_ticks(st);
    }

    /// The ticked games that can be restored as things are now, and their names.
    fn ticked_now(&self, games: &[BackedUp]) -> (Vec<GameId>, Vec<String>) {
        let its = |g: &BackedUp| g.id.filter(|id| g.tickable() && self.restore_ticked.contains(id));
        games.iter().filter_map(|g| Some((its(g)?, g.name.clone()))).unzip()
    }

    fn show_ticks(&mut self, st: &AppState) {
        let items = self.restore_pick_items(st);
        if let Some(m) = self.menus.iter_mut().rev().find(|m| m.kind == MenuKind::RestorePick) {
            m.replace_items(items);
        }
    }

    /// The question before restoring several: names the games (Cancel selected).
    pub(super) fn ask_restore_latest(&mut self, st: &mut AppState, now: f64) {
        let (ids, names) = self.ticked_now(&st.backed_up_games());
        if names.is_empty() {
            return;
        }
        if !st.launcher.active_games().is_empty() {
            st.notify("Close the running game first: nothing is restored while a game runs.");
            return;
        }
        st.forget_offers();
        st.look_for_offers(&ids);
        let text = restore_latest_text(st, &names, &ids);
        let mut m = Menu::new(
            MenuKind::RestoreLatestAsk,
            format!("Restore the latest saves of {}?", games_word(names.len())),
            vec![
                Item::info("Games", text),
                Item::action("Restore", Act::RestoreLatest).danger(),
                Item::action("Cancel", Act::CloseMenu),
            ],
            now,
        )
        .centred()
        .wide();
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// The question's Restore: back to the page, which shows how each game goes.
    pub(super) fn restore_latest(&mut self, st: &mut AppState) {
        // (What it asks about isn't on screen yet.)
        if st.restore_looks() {
            st.notify(AppState::LOOKING);
            return;
        }
        if !self.asked_as_shown(st, &MenuKind::RestoreLatestAsk) {
            return;
        }
        let (ids, _) = self.ticked_now(&st.backed_up_games());
        while self.menus.last().is_some_and(|m| matches!(m.kind, MenuKind::RestoreLatestAsk | MenuKind::RestorePick)) {
            self.menus.pop();
        }
        self.restore_ticked.clear();
        st.restore_latest(&ids);
        self.refresh_backups_page(st);
    }

    /// The page's menus follow the backup thread's answers.
    pub(super) fn refresh_backups_page(&mut self, st: &AppState) {
        let games = st.backed_up_games();
        let all = listed(st);
        let page = self.backups_page_items(st);
        let pick = self.restore_pick_items(st);
        let (ticked, names) = self.ticked_now(&games);
        let removes = st.remove_question();
        for m in &mut self.menus {
            match &m.kind {
                MenuKind::BackupsPage => m.replace_items(page.clone()),
                MenuKind::RestorePick => m.replace_items(pick.clone()),
                // The folders to ask about are looked up while it asks.
                MenuKind::RestoreLatestAsk => {
                    let mut items = m.items.clone();
                    if let Some(first) = items.first_mut() {
                        *first = Item::info("Games", restore_latest_text(st, &names, &ticked));
                        m.replace_items(items);
                    }
                }
                MenuKind::RemoveBackup => {
                    if let Some(q) = &removes {
                        m.replace_items(remove_items(q));
                    }
                }
                MenuKind::BackupsGame(key) => {
                    if let Some(g) = all.iter().find(|g| &g.key == key) {
                        m.replace_items(Self::backups_game_items(st, g));
                    }
                }
                MenuKind::BackupContents(path) => {
                    if let Some((g, b)) = find_backup(st, path) {
                        m.replace_items(Self::backup_contents_items(st, &g, &b));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The backup folder was changed: whether the earlier backups are moved there, how that goes, or why it stopped.
pub(super) fn moving_items(st: &AppState) -> Vec<Item> {
    use crate::saves_app::moving::{ASK, GO_ON, LEAVE, LEAVE_REST, MOVE, Says};
    let answers = |yes, no| [Item::action(yes, Act::MoveBackups(true)), Item::action(no, Act::MoveBackups(false))];
    let (head, text, answers) = match st.moving_says() {
        None => return vec![],
        Some(Says::Runs(text)) => ("Your earlier backups", text, None),
        Some(Says::Asks(text)) => (ASK, text, Some(answers(MOVE, LEAVE))),
        Some(Says::Stopped(text)) => ("Your earlier backups", text, Some(answers(GO_ON, LEAVE_REST))),
    };
    std::iter::once(Item::info(head, text)).chain(answers.into_iter().flatten()).collect()
}

/// The question's lines and answers.
fn remove_items(q: &remove::Question) -> Vec<Item> {
    vec![
        Item::info("Remove", q.text.clone()),
        Item::action(remove::YES, Act::RemoveBackup).danger(),
        Item::action("Cancel", Act::CloseMenu),
    ]
}

/// What the question before "Restore latest for these" says.
fn restore_latest_text(st: &AppState, names: &[String], ids: &[GameId]) -> String {
    let head = format!(
        "{}.\n\nEach game's newest backup goes back, and the save files that replaces are backed up first. While a game is \
         running, nothing is restored.",
        crate::saves_app::ticked_names(names)
    );
    let LatestNotes { notes, cloud } = st.latest_notes_now(ids);
    std::iter::once(head).chain(notes).chain(cloud).collect::<Vec<_>>().join("\n\n")
}

/// Everything the page lists: the memory cards too, also those with no backup yet.
fn listed(st: &AppState) -> Vec<BackedUp> {
    let (games, cards) = st.games_and_cards();
    games.into_iter().chain(cards).collect()
}

/// The game and backup at `path`.
fn find_backup(st: &AppState, path: &std::path::Path) -> Option<(BackedUp, Backup)> {
    st.backed_up_games()
        .into_iter()
        .find_map(|g| g.backups.iter().find(|b| b.path == path).cloned().map(|b| (g.clone(), b)))
}

/// How the game's last restore went (or that it runs).
fn restored_lines(st: &AppState, id: GameId, v: &mut Vec<Item>) {
    let s = &st.saves;
    if s.restoring == Some(id) {
        v.push(Item::info("Restoring", "Putting the backup's saves in place…"));
    } else if let Some((_, r)) = s.restored.as_ref().filter(|(r, _)| *r == id) {
        match r {
            Ok(t) => v.push(Item::info("Restored", t.clone())),
            Err(t) => v.push(Item::info("Not restored", t.clone())),
        }
    } else if st.restore_waits(id) {
        v.push(Item::info("Close the game first", "Saves are never restored while a game runs."));
    }
}

/// "Restore latest for several games": how each went, and what still waits. Of many games only the first
/// lines are shown, so those to do something about come first.
fn batch_lines(b: &crate::saves_app::Batch) -> String {
    let not = |w: &Went| matches!(w, Went::Not(_));
    let mut lines: Vec<String> = b.running_line().into_iter().collect();
    lines.extend(b.others().filter(|(w, ..)| not(w)).map(|(_, line, _)| line));
    lines.extend(b.start_first_short());
    lines.extend(b.others().filter(|(w, ..)| !not(w)).map(|(_, line, _)| line));
    lines.join("\n")
}

/// What the last "Back up all" did: new backups, unchanged, failed, left out.
fn last_all_lines(l: &crate::saves_app::LastAll) -> String {
    let mut lines = vec![];
    if l.made.is_empty() {
        lines.push("No new backups.".to_string());
    } else {
        let bytes: u64 = l.made.iter().map(|(_, _, b)| b).sum();
        let names: Vec<&str> = l.made.iter().map(|(_, n, _)| n.as_str()).collect();
        lines.push(format!("New backups ({}, {}): {}", l.made.len(), size_label(bytes), names.join(", ")));
    }
    if !l.same.is_empty() {
        let names: Vec<&str> = l.same.iter().map(|(_, n)| n.as_str()).collect();
        lines.push(format!("Unchanged since their last backup ({}): {}", l.same.len(), names.join(", ")));
    }
    if !l.failed.is_empty() {
        let names: Vec<String> = l.failed.iter().map(|(_, n, why)| format!("{n} ({why})")).collect();
        lines.push(format!("Couldn't be backed up ({}): {}", l.failed.len(), names.join("; ")));
    }
    lines.extend(l.unread.iter().map(|(_, n, note)| format!("{n}: {note}")));
    if !l.left.is_empty() {
        lines.push(format!("Left out: {}, listed below with why.", games_word(l.left.len())));
    }
    lines.join("\n")
}
