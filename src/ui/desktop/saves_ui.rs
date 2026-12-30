//! A game's saves in a window ("Save folders and choices…" and "All backups…" in its Saves menu, which it is named
//! after): where its saves are, this game's own choices, its backups newest first, Back up saves now, and Restore…, which always asks first and is refused while a game
//! runs; Leave out on a folder Lodestar found; Leave out on one the player added too, and Add folder… below them; all the player's own save folders
//! and files for it, and the folders they left out, under Advanced (open by itself when no saves were found, so adding
//! one is never hidden).

use super::add::{Pick, PickKind};
use super::dialogs::{Buttons, body_height, footer, hint_text, modal, modal_esc_only, title};
use super::emulation_ui::{ChipTone, card, empty_row, group_title, row, row_separator, row_short, tone};
use super::{Action, DesktopUi, Pal};
use crate::app::AppState;
use crate::model::GameId;
use crate::saves::find::InRegistry;
use crate::saves::store::{Backup, when_in_text, when_label};
use crate::saves::worker::View;
use crate::saves::{
    NO_STATES, NOT_PLAYED, NOT_PLAYED_ADD, REGISTRY_TOO, RESTORE_NOTE, SHARED_PREFIX_NOTE, UNKNOWN_GAME, cloud_note,
    short_path, size_label,
};
use crate::saves_app::{NUMBER_OTHER, NUMBER_SAME, cards};
use egui::{RichText, vec2};
use std::path::{Path, PathBuf};

const CLOSE_GAME_FIRST: &str = "Close the game first";
/// Why Restore waits a moment.
pub(super) const LOOKING: &str = AppState::LOOKING;

pub(crate) struct SavesDlg {
    pub id: GameId,
    name: String,
    /// Opened for its backups, which come first then; else for its folders and choices.
    all: bool,
    /// The player's own save folders and files for this game (read when the dialog opens and
    /// after Add folder… / Add file… / Remove).
    own: Vec<PathBuf>,
    /// The folders Lodestar found that the player left out (Leave out / Back up again).
    off: Vec<PathBuf>,
    /// Restore… was clicked on this backup: the question is open.
    confirm: Option<Backup>,
    /// … and what of a memory card was picked in it.
    part: Option<cards::Pick>,
    /// "Add folder…" / "Add file…": the picker.
    pick: Option<Pick>,
    /// Back up saves now was clicked and the backup thread hasn't finished yet.
    backing_up: bool,
    /// Right-click → Restore saves… (and the testing hook `save-backups-confirm`): ask about its
    /// newest backup once it is listed.
    pub ask_latest: bool,
    /// A game's Saves section: ask about this backup once it is listed.
    pub ask_backup: Option<PathBuf>,
}

impl SavesDlg {
    /// Opens on a game's save folders and choices, and starts looking for its saves and backups.
    pub fn open(st: &mut AppState, id: GameId) -> Option<SavesDlg> {
        Self::open_on(st, id, false)
    }

    /// … on its backups.
    pub fn open_all(st: &mut AppState, id: GameId) -> Option<SavesDlg> {
        Self::open_on(st, id, true)
    }

    fn open_on(st: &mut AppState, id: GameId, all: bool) -> Option<SavesDlg> {
        let name = st.saves_game(id)?.display_name().to_string();
        st.look_at_saves(id);
        Some(SavesDlg {
            id,
            name,
            all: all || cards::is_card_id(id),
            own: st.own_save_folders(id),
            off: st.left_out_save_folders(id),
            confirm: None,
            part: None,
            pick: None,
            backing_up: false,
            ask_latest: false,
            ask_backup: None,
        })
    }
}

/// What the dialog was asked to do this frame, done once it is drawn.
#[derive(Default)]
struct Asked {
    back_up: bool,
    open_folder: bool,
    add_folder: bool,
    add_file: bool,
    /// Remove one of the player's own folders.
    remove: Option<PathBuf>,
    /// Leave out a folder Lodestar found.
    leave_out: Option<PathBuf>,
    /// Back up a folder that was left out again.
    include: Option<PathBuf>,
    /// Restore… on a row: the question opens (nothing is restored until it is answered).
    confirm: Option<Backup>,
    /// Remove… on a row: likewise (`AppState::ask_remove`).
    remove_backup: Option<PathBuf>,
    /// The question was answered with Restore.
    restore: Option<Backup>,
    /// Whether the backups under its Lutris number, once another game's, are its own.
    number: Option<(String, bool)>,
    /// Backups restored to this game aren't its own after all (their key).
    take_back: Option<String>,
    /// The answer to the line that one of the player's folders may be the wrong one.
    doubt: Option<Action>,
    /// When it is backed up, and how long its backups are kept.
    choices: Vec<Action>,
    close: bool,
}

impl DesktopUi {
    pub(super) fn saves_dialog(&mut self, ctx: &egui::Context, st: &mut AppState) {
        let Some(mut d) = self.dlg.saves.take() else { return };
        // Backups switched off, or the game gone, while it was open.
        let left = st.saves_used() || !st.backups_of(d.id).is_empty();
        if !left || st.saves_game(d.id).is_none() {
            st.close_saves_view();
            return;
        }
        let pal = self.pal;
        let fam = self.fonts.bold.clone();
        if show(ctx, st, &mut d, &pal, &fam) {
            self.dlg.saves = Some(d);
        } else {
            st.close_saves_view();
        }
    }
}

/// True while open.
fn show(ctx: &egui::Context, st: &mut AppState, d: &mut SavesDlg, pal: &Pal, fam: &egui::FontFamily) -> bool {
    if let Some(picked) = d.pick.as_ref().and_then(Pick::poll) {
        d.pick = None;
        if let Some(dir) = picked.into_iter().next() {
            st.add_own_save_folder(d.id, dir);
            d.own = st.own_save_folders(d.id);
        }
    }
    // (Another folder was picked in the place of one, here or on the game's page.)
    d.own = st.own_save_folders(d.id);
    if d.backing_up && !st.saves.busy {
        d.backing_up = false;
    }
    let view = match &st.saves.view {
        Some((id, v)) if *id == d.id => v.clone(),
        _ => None,
    };
    // Asked once, when the backups are listed: with none to ask about, not later either (after a
    // backup made meanwhile). An answer to an earlier look may not have them yet.
    if let Some(v) = &view {
        let latest = crate::saves_app::latest_of(&v.backups).filter(|_| d.ask_latest);
        let one = v.backups.iter().find(|b| d.ask_backup.as_ref() == Some(&b.path));
        let found = one.or(latest).cloned();
        if found.is_some() || st.saves.looks == 0 {
            (d.ask_latest, d.ask_backup) = (false, None);
        }
        if found.is_some() {
            (d.confirm, d.part) = (found, None);
        }
    }
    // Nothing of it here now: nothing to keep first (the question says so).
    let none_here = view.as_ref().is_some_and(|v| v.folders.is_empty() && !v.left_out);
    let blocked = st.restore_waits(d.id);
    let mut asked = Asked::default();
    let (_, close) = modal(ctx, "ls_save_backups", pal, 600.0, |ui| {
        let head = if d.all { "All backups" } else { "Save folders and choices" };
        title(ui, head, Some(&d.name), pal, fam);
        let body_h = body_height(ui, 520.0);
        egui::ScrollArea::vertical()
            .id_salt("ls_save_backups_scroll")
            .max_height(body_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                match &view {
                    None => card(ui, pal, |ui| empty_row(ui, "Looking for its saves…", true, pal)),
                    Some(v) if v.locked => card(ui, pal, |ui| empty_row(ui, crate::saves::LOCKED_NOTE, false, pal)),
                    Some(v) => {
                        let card = cards::is_card_id(d.id);
                        if card {
                            let on = st.card_games(d.id, true);
                            let on = on.map_or_else(|| cards::NOTHING.to_string(), |on| cards::on_line(&on));
                            hint_text(ui, &format!("{on} {}", cards::ABOUT), pal);
                            ui.add_space(6.0);
                        }
                        number(ui, st, d.id, pal, &mut asked);
                        if d.all {
                            backups(ui, st, d.id, v, blocked, pal, &mut asked);
                            ui.add_space(8.0);
                        }
                        if !card {
                            folders(ui, st, d, v, pal, &mut asked);
                            own_folders(ui, st, d, v, pal, &mut asked);
                            ui.add_space(8.0);
                            group_title(ui, "THIS GAME'S CHOICES", pal);
                            super::details::saves::game_choices(ui, st, d.id, pal, &mut asked.choices);
                            ui.add_space(8.0);
                        }
                        if !d.all {
                            backups(ui, st, d.id, v, blocked, pal, &mut asked);
                        }
                    }
                }
            });
        let busy = st.saves.progress.is_some() || st.saves.restoring.is_some();
        let f = footer(ui, pal, Buttons::primary("Close", true), |ui| {
            asked.back_up = st.config.save_backups.enabled
                && ui
                    .add_enabled(
                        !busy && !d.backing_up,
                        egui::Button::new("Back up saves now").min_size(vec2(100.0, 30.0)),
                    )
                    .clicked();
            asked.open_folder = ui.add(egui::Button::new("Open folder").min_size(vec2(90.0, 30.0))).clicked();
        });
        asked.close = f.primary;
    });
    if let Some(b) = d.confirm.clone() {
        st.count_newer(d.id, &b.path);
        let notes = [
            st.accounts_note(d.id, &b.path),
            st.offers_note(d.id, &b.path),
            st.left_note(d.id, &b.path),
            st.emulated_note(d.id, &b.path).filter(|_| !cards::is_card_id(d.id)),
            st.newer_note(d.id, &b.path),
            st.fuller_backup_note(d.id, &b.path),
        ];
        let blocked = blocked.then_some(CLOSE_GAME_FIRST).or(st.restore_looks().then_some(LOOKING));
        let of_card = cards::is_card_id(d.id);
        let of_card = of_card.then(|| st.card_question(d.id, &b.path, b.created, d.part.as_ref()));
        let blocked = blocked.or_else(|| super::backups::not_picked(of_card.as_ref()));
        let (answer, picked) =
            confirm_restore(ctx, &b, &d.name, (none_here, &notes), of_card.as_ref(), blocked, pal, fam);
        d.part = picked.or(of_card.and_then(|q| q.pick)).or(d.part.take());
        if answer == Some(false) {
            st.saves.newer = None;
        }
        match answer {
            Some(true) => {
                d.confirm = None;
                asked.restore = Some(b);
            }
            Some(false) => d.confirm = None,
            None => {}
        }
    } else if close {
        asked.close = true;
    }
    if let Some(b) = asked.confirm.take() {
        (d.confirm, d.part) = (Some(b), None);
    }
    do_asked(st, d, asked)
}

/// Act on what was clicked; false when the dialog closes.
fn do_asked(st: &mut AppState, d: &mut SavesDlg, asked: Asked) -> bool {
    if asked.back_up {
        d.backing_up = true;
        st.back_up_game_saves(d.id);
    }
    if asked.open_folder {
        st.open_saves_folder(Some(d.id));
    }
    if (asked.add_folder || asked.add_file) && d.pick.is_none() {
        let start =
            d.own.last().and_then(|p| if p.is_dir() { Some(p.clone()) } else { p.parent().map(Path::to_path_buf) });
        d.pick = Some(if asked.add_file {
            Pick::start(st.ctx(), PickKind::File, "Choose a save file of this game", start)
        } else {
            Pick::start(st.ctx(), PickKind::Folder, "Choose this game's save folder", start)
        });
    }
    if let Some(path) = asked.remove_backup {
        st.ask_remove(&path);
    }
    if let Some(p) = asked.remove {
        st.remove_own_save_folder(d.id, &p);
        d.own = st.own_save_folders(d.id);
    }
    if let Some(p) = asked.leave_out {
        st.leave_out_save_folder(d.id, p);
        d.off = st.left_out_save_folders(d.id);
    }
    if let Some(p) = asked.include {
        st.include_save_folder(d.id, &p);
        d.off = st.left_out_save_folders(d.id);
    }
    if let Some(b) = asked.restore {
        st.restore_part(d.id, b.path, &d.part.take().unwrap_or(cards::Pick::Whole));
    }
    if let Some((of, same)) = asked.number {
        st.answer_number(d.id, &of, same);
        d.own = st.own_save_folders(d.id);
        d.off = st.left_out_save_folders(d.id);
    }
    match asked.doubt {
        Some(Action::AnotherSaveFolder(id, old)) => st.choose_another_folder(id, old),
        Some(Action::SaveFolderRight(id, folder)) => st.folder_is_right(id, folder),
        _ => {}
    }
    for a in asked.choices {
        match a {
            Action::SavesWhen(id, w) => st.set_game_when(id, w),
            Action::SavesKeep(id, k) => st.set_game_keep(id, k),
            _ => {}
        }
    }
    if let Some(key) = asked.take_back {
        st.take_back(&key);
    }
    !asked.close
}

/// Where its saves are: the folders found, each with Leave out (Add folder… right there when
/// there are none), and why the game is left out of backups of all games when its store's cloud
/// keeps its saves.
fn folders(ui: &mut egui::Ui, st: &AppState, d: &SavesDlg, v: &View, pal: &Pal, asked: &mut Asked) {
    group_title(ui, "WHERE ITS SAVES ARE", pal);
    ui.add_space(4.0);
    let home = &st.paths.home;
    let prefix = v.prefix.as_deref();
    let new = !v.known && st.library.get(d.id).is_some_and(crate::saves_app::never_played);
    card(ui, pal, |ui| {
        if v.folders.is_empty() && v.registry == Some(InRegistry::All) && d.own.is_empty() && d.off.is_empty() {
            let more = [("Lodestar can't back that up yet.".to_string(), pal.dim)];
            row(ui, pal, "This game keeps its progress in the Windows registry, not in files.", &more, |_| {});
            return;
        }
        if v.folders.is_empty() {
            let mut more = vec![];
            let text = if !d.own.is_empty() {
                "No saves in your folders for it yet."
            } else if !d.off.is_empty() {
                "You left out every folder Lodestar found (Advanced)."
            } else if st.library.get(d.id).is_some_and(|g| g.source == crate::model::Source::Minecraft) {
                crate::saves::NO_WORLDS
            } else if v.known || v.unplaced.is_some() {
                "No saves of this game were found on this computer."
            } else if new {
                more.push((NOT_PLAYED_ADD.to_string(), pal.dim));
                NOT_PLAYED
            } else {
                UNKNOWN_GAME
            };
            row(ui, pal, text, &more, |ui| {
                // Right by the message (the same button is under Advanced). Not where it wouldn't help.
                let file = v.hint.as_ref().is_some_and(|h| h.file);
                if v.unplaced.is_some() && v.hint.is_none() {
                } else if file {
                    asked.add_file = ui
                        .add_enabled(d.pick.is_none(), egui::Button::new("Add file…"))
                        .on_hover_text("A save file of this game that Lodestar should back up")
                        .clicked();
                } else if ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                    .on_hover_text("A folder with this game's saves that Lodestar should back up")
                    .clicked()
                {
                    asked.add_folder = true;
                }
            });
            return;
        }
        if v.only_settings {
            let registry = v.registry == Some(InRegistry::All);
            let sub = (crate::saves::only_settings_more(registry).to_string(), pal.dim);
            row(ui, pal, crate::saves::ONLY_SETTINGS, &[sub], |ui| {
                asked.add_folder = !registry
                    && ui
                        .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                        .on_hover_text("A folder with this game's saves that Lodestar should back up")
                        .clicked();
            });
            row_separator(ui, pal);
        }
        for (i, f) in v.folders.iter().enumerate() {
            if i > 0 {
                row_separator(ui, pal);
            }
            let mut sub = holds_text(v, &f.path, f);
            let own = d.own.iter().any(|o| o == &f.path || o.parent() == Some(f.path.as_path()))
                // An emulated game's files are listed one by one.
                || st.library.get(d.id).is_some_and(|g| g.emu.is_some())
                    && d.own.iter().any(|o| std::fs::canonicalize(o).is_ok_and(|o| f.path.starts_with(o)));
            // (One that is part of a folder of theirs, or has more in it, is taken away under Advanced.)
            let button = match own {
                true if d.own.contains(&f.path) => RowButton::LeaveOutOwn,
                true => RowButton::None,
                false => RowButton::LeaveOut,
            };
            if own {
                sub.push_str(if button == RowButton::LeaveOutOwn {
                    " · Added by you"
                } else {
                    " · Yours (Advanced)"
                });
            }
            folder_row(ui, &f.path, (home, prefix), &[(sub, pal.dim)], button, pal, asked);
        }
        // (The same button is under Advanced. With only settings found it is in the row above.)
        if !v.only_settings {
            row_separator(ui, pal);
            row(ui, pal, "Not the right folder, or one is missing?", &[], |ui| {
                asked.add_folder = ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                    .on_hover_text("A folder with this game's saves that Lodestar should back up")
                    .clicked();
            });
        }
    });
    if let Some(doubt) = st.folder_doubt(d.id) {
        ui.add_space(6.0);
        let line = doubt.line(home);
        let (it, choosing) = ((doubt.folder.as_path(), line.as_str()), st.choosing_another_folder());
        asked.doubt = super::details::saves::doubt_line(ui, d.id, it, choosing, 13.0, pal);
        ui.add_space(4.0);
    }
    if !v.folders.is_empty() && v.registry.is_some() && !(v.only_settings && v.registry == Some(InRegistry::All)) {
        ui.add_space(4.0);
        hint_text(ui, REGISTRY_TOO, pal);
    }
    if st.library.get(d.id).is_some_and(|g| g.emu.is_some()) {
        ui.add_space(4.0);
        hint_text(ui, NO_STATES, pal);
    }
    for note in &v.emulated {
        ui.add_space(4.0);
        hint_text(ui, note, pal);
    }
    let registry = v.registry == Some(InRegistry::All);
    if v.folders.is_empty() && !v.known && !new && !registry && v.prefix_shared && d.own.is_empty() && d.off.is_empty()
    {
        // Said under the row: a row's text is cut to one line.
        ui.add_space(4.0);
        hint_text(ui, SHARED_PREFIX_NOTE, pal);
    }
    if let Some(why) = v.unplaced.as_ref().filter(|_| v.folders.is_empty()) {
        ui.add_space(4.0);
        let how = v.hint.as_ref().map(|h| h.text.as_str()).unwrap_or_default();
        hint_text(ui, format!("{} {how}", why.line()).trim_end(), pal);
    }
    if v.guessed {
        ui.add_space(4.0);
        hint_text(
            ui,
            "Lodestar's list of save locations doesn't name this game's saves, so these are the folders in its own \
             prefix. Leave out any that aren't saves.",
            pal,
        );
    }
    if v.by_number {
        ui.add_space(4.0);
        hint_text(
            ui,
            "A folder here was found by the game's number in its store. Leave out any that aren't its saves.",
            pal,
        );
    }
    for (p, why) in &v.passed {
        ui.add_space(4.0);
        hint_text(ui, &format!("{} {}", crate::saves::short_path(p, home), why.line()), pal);
    }
    for (p, whose) in &v.theirs {
        ui.add_space(4.0);
        let text = format!(
            "The saves in {} are those of {} of this game, and are looked after there.",
            crate::saves::short_path(p, home),
            whose.copy()
        );
        hint_text(ui, &text, pal);
    }
    if st.save_status(d.id) == Some(crate::saves_app::SaveStatus::Online) {
        ui.add_space(4.0);
        let text = format!(
            "{} Back up saves now still does, and so does a schedule of its own or a folder you add.",
            crate::saves::online::NOTE
        );
        hint_text(ui, &text, pal);
    }
    let on = st.config.save_backups.enabled;
    if let Some(c) = v.left_out(&st.config.save_backups.cloud_backed(), !d.own.is_empty()).filter(|_| on) {
        ui.add_space(4.0);
        let text = format!(
            "{} keeps this game's saves, so it is left out of \"Back up all\" and after playing. Back up saves now \
             still backs it up.",
            crate::saves::cloud_name(c)
        );
        hint_text(ui, &text, pal);
    }
    // (With neither backups nor a sync on, that isn't there.)
    if !v.known && !v.have_list && v.unplaced.is_none() && st.saves_used() {
        ui.add_space(4.0);
        hint_text(
            ui,
            "Lodestar hasn't downloaded the list of save locations yet: Settings → Save backups → Advanced → Check now.",
            pal,
        );
    }
    if let Some(note) = crate::saves_app::unread_note(&v.unread, home) {
        ui.add_space(4.0);
        hint_text(ui, &note, pal);
    }
    if v.refused > 0 {
        ui.add_space(4.0);
        let text = format!(
            "{} left out: larger than any save, or a game, BIOS or key file by its name or contents.",
            files_word(v.refused)
        );
        hint_text(ui, &text, pal);
    }
    if v.skipped > 0 {
        ui.add_space(4.0);
        let text = format!("{} skipped (links and special files are never backed up)", files_word(v.skipped));
        hint_text(ui, &text, pal);
    }
    ui.add_space(8.0);
}

/// What is in the folder `f`: of one the player added, also whether it looks like saves.
fn holds_text(v: &View, p: &Path, f: &crate::saves::worker::Folder) -> String {
    let own = v.holds.iter().find(|(o, _)| o == p).map(|(_, h)| h.line(crate::model::now_unix()));
    format!("{} · {}", own.unwrap_or_else(|| files_word(f.files)), size_label(f.bytes))
}

/// Advanced: the player's own save folders and files for this game, with Remove; the folders
/// they left out, with Back up again; Add folder… and Add file…. Open by itself only when the
/// player's own folders hold no saves, or every folder found was left out (Add folder… is by the
/// message when none were found at all).
fn own_folders(ui: &mut egui::Ui, st: &AppState, d: &SavesDlg, v: &View, pal: &Pal, asked: &mut Asked) {
    let home = &st.paths.home;
    let prefix = v.prefix.as_deref();
    egui::CollapsingHeader::new(RichText::new("Advanced").strong().color(pal.text))
        .id_salt(("ls_save_backups_advanced", d.id))
        .default_open(v.folders.is_empty() && (!d.own.is_empty() || !d.off.is_empty()))
        .show(ui, |ui| {
            if !d.own.is_empty() {
                card(ui, pal, |ui| {
                    for (i, p) in d.own.iter().enumerate() {
                        if i > 0 {
                            row_separator(ui, pal);
                        }
                        let mut sub = match v.folders.iter().find(|f| &f.path == p) {
                            Some(f) => holds_text(v, p, f),
                            None if v.not_its.iter().any(|(d, _)| d == p) => "Not backed up".into(),
                            None if v.own_missing.contains(p) => "No saves here yet".into(),
                            None => "Backed up with a folder above".into(),
                        };
                        if v.own_before.contains(p) {
                            sub.push_str(" · In another Wine prefix than the game's");
                        }
                        folder_row(ui, p, (home, prefix), &[(sub, pal.dim)], RowButton::Remove, pal, asked);
                    }
                });
                for (p, why) in &v.not_its {
                    ui.add_space(4.0);
                    hint_text(ui, &format!("{}: {why}", short_path(p, home)), pal);
                }
                ui.add_space(6.0);
            }
            if !d.off.is_empty() {
                card(ui, pal, |ui| {
                    for (i, p) in d.off.iter().enumerate() {
                        if i > 0 {
                            row_separator(ui, pal);
                        }
                        let sub = [("Left out: not backed up".to_string(), pal.dim)];
                        folder_row(ui, p, (home, prefix), &sub, RowButton::Include, pal, asked);
                    }
                });
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                asked.add_folder |= ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                    .on_hover_text("A folder with this game's saves that Lodestar should back up too")
                    .clicked();
                asked.add_file |= ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add file…"))
                    .on_hover_text("One save file of this game that Lodestar should back up too")
                    .clicked();
                hint_text(ui, "Your own save folders and files for this game", pal);
            });
        });
}

/// The button at the end of a folder's row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowButton {
    None,
    /// One of the player's own: Remove.
    Remove,
    /// The same among all its folders: "Remove" would sound like deleting the saves.
    LeaveOutOwn,
    /// Found by Lodestar: Leave out.
    LeaveOut,
    /// Left out: Back up again.
    Include,
}

/// One folder: its path from the home folder on (the part in the game's prefix when the whole
/// path doesn't fit), with its button.
fn folder_row(
    ui: &mut egui::Ui,
    path: &Path,
    (home, prefix): (&Path, Option<&Path>),
    sub: &[(String, egui::Color32)],
    button: RowButton,
    pal: &Pal,
    asked: &mut Asked,
) {
    let full = short_path(path, home);
    let right = |ui: &mut egui::Ui| {
        let p = || Some(path.to_path_buf());
        match button {
            RowButton::None => {}
            RowButton::Remove | RowButton::LeaveOutOwn => {
                let label = if button == RowButton::Remove { "Remove" } else { "Leave out" };
                let tip = "Stop backing this up. Nothing in it is deleted.";
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    asked.remove = p();
                }
            }
            RowButton::LeaveOut => {
                if ui
                    .small_button("Leave out")
                    .on_hover_text("Don't back up this folder for this game. Nothing in it is deleted.")
                    .clicked()
                {
                    asked.leave_out = p();
                }
            }
            RowButton::Include => {
                if ui.small_button("Back up again").on_hover_text("Back up this folder again").clicked() {
                    asked.include = p();
                }
            }
        }
    };
    match in_prefix(path, prefix) {
        Some(short) => row_short(ui, pal, &full, &short, sub, right),
        None => row(ui, pal, &full, sub, right),
    }
}

/// A folder inside the game's Wine / Proton prefix, from its Windows user folder on
/// ("…/AppData/Roaming/Hades"), for when the whole path doesn't fit.
fn in_prefix(path: &Path, prefix: Option<&Path>) -> Option<String> {
    let users = prefix?.join("drive_c/users");
    let rest = path.strip_prefix(users).ok()?;
    let below_user: PathBuf = rest.components().skip(1).collect();
    (!below_user.as_os_str().is_empty()).then(|| format!("…/{}", below_user.display()))
}

/// The game's number in Lutris was another game's: whether what is kept under it is this game's
/// (the answer can be changed here).
fn number(ui: &mut egui::Ui, st: &AppState, id: GameId, pal: &Pal, asked: &mut Asked) {
    for ask in st.number_asks(id) {
        number_card(ui, &ask, pal, asked);
    }
    // Backups of another game the player restored to this one.
    let (label, more) = crate::saves_app::not_its(id);
    for (key, from) in st.given_to(id) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(crate::saves_app::given_line(&from)).size(12.5).color(pal.dim));
            let undo = egui::Button::new(RichText::new(label).size(12.5));
            let undo = ui.add_enabled(st.saves.restoring.is_none(), undo);
            if undo.on_hover_text(more).clicked() {
                asked.take_back = Some(key);
            }
        });
        ui.add_space(6.0);
    }
}

fn number_card(ui: &mut egui::Ui, ask: &crate::saves_app::NumberAsk, pal: &Pal, asked: &mut Asked) {
    card(ui, pal, |ui| {
        ui.add(egui::Label::new(RichText::new(ask.text()).color(pal.text)).wrap());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (label, same) in [(NUMBER_SAME, true), (NUMBER_OTHER, false)] {
                if !(ask.answered && ask.same == same) && ui.button(label).clicked() {
                    asked.number = Some((ask.of.clone(), same));
                }
            }
        });
    });
    ui.add_space(8.0);
}

/// Its backups, newest first, each with Restore…; the Steam Cloud note, what a restore did, and
/// why a restore waits.
fn backups(ui: &mut egui::Ui, st: &AppState, id: GameId, v: &View, blocked: bool, pal: &Pal, asked: &mut Asked) {
    group_title(ui, "BACKUPS", pal);
    ui.add_space(4.0);
    if let Some(c) = v.cloud.or(v.cloud_partly) {
        ui.add(egui::Label::new(RichText::new(cloud_note(c, v.cloud_heroic)).size(12.0).color(pal.dim)).wrap());
        ui.add_space(4.0);
    }
    let restoring = st.saves.restoring == Some(id);
    // One restore at a time, of any game.
    let any_restoring = st.saves.restoring.is_some();
    card(ui, pal, |ui| {
        if v.backups.is_empty() {
            // A game with nothing but registry keys: no backup can be made of it.
            let away = st.backup_folder_away(Some(id));
            let none = if let Some(line) = &away {
                line.as_str()
            } else if v.folders.is_empty() && v.registry == Some(InRegistry::All) {
                "No backups."
            } else if !st.config.save_backups.enabled {
                "No backups yet. A sync keeps one of what it replaces."
            } else {
                "No backups yet. Back up saves now makes the first one."
            };
            empty_row(ui, none, false, pal);
            return;
        }
        for (i, b) in v.backups.iter().enumerate() {
            if i > 0 {
                row_separator(ui, pal);
            }
            let sub = if b.newer {
                format!("{} · Made by a newer Lodestar: update Lodestar to restore it", size_label(b.size))
            } else {
                let what = b.lacks();
                format!("{} · {}{what}", size_label(b.size), b.label())
            };
            row(ui, pal, &when_label(b.created), &[(sub, pal.dim)], |ui| {
                if ui.button("Remove…").on_hover_text("Delete this backup (asks first)").clicked() {
                    asked.remove_backup = Some(b.path.clone());
                }
                if b.newer {
                    return;
                }
                let r = ui
                    .add_enabled(!blocked && !any_restoring, egui::Button::new("Restore…"))
                    .on_disabled_hover_text(if blocked { CLOSE_GAME_FIRST } else { "Restoring…" });
                if r.clicked() {
                    asked.confirm = Some(b.clone());
                }
            });
        }
    });
    ui.add_space(6.0);
    if restoring {
        ui.horizontal(|ui| {
            crate::ui::widgets::lazy_spinner(ui, 14.0, pal.dim);
            ui.label(RichText::new("Restoring…").size(12.5).color(pal.dim));
        });
    } else if let Some((_, result)) = st.saves.restored.as_ref().filter(|(r, _)| *r == id) {
        let (text, colour) = match result {
            Ok(t) => (t, tone(ChipTone::Good, pal)),
            Err(t) => (t, pal.danger),
        };
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(colour)).wrap());
    }
    if blocked {
        let text = format!("{CLOSE_GAME_FIRST}: saves are never restored while a game runs.");
        ui.label(RichText::new(text).size(12.5).color(tone(ChipTone::Warn, pal)));
    }
}

/// "Restore the backup from …?": Some(true) for Restore, Some(false) for Cancel, None while
/// it waits. With it, what else of a memory card (`of_card`) was picked just now.
#[allow(clippy::too_many_arguments)]
fn confirm_restore(
    ctx: &egui::Context,
    b: &Backup,
    name: &str,
    (none_here, notes): (bool, &[Option<String>]),
    of_card: Option<&cards::Question>,
    blocked: Option<&str>,
    pal: &Pal,
    fam: &egui::FontFamily,
) -> (Option<bool>, Option<cards::Pick>) {
    let (mut answer, mut picked) = (None, None);
    // (Not answered by the second click of a double-click on Restore….)
    let (_, close) = modal_esc_only(ctx, "ls_save_restore_confirm", pal, 440.0, |ui| {
        let head = of_card.map_or_else(|| format!("Restore {}?", b.what()), |q| q.head.to_string());
        title(ui, &head, Some(name), pal, fam);
        let note = if none_here {
            "There are no saves of it on this computer now, so there is nothing to keep first."
        } else {
            RESTORE_NOTE
        };
        let only = if b.settings { format!("{} ", crate::saves::SETTINGS_BACKUP) } else { String::new() };
        let text = format!("Restore the backup from {}? {only}{note}", when_in_text(b.created));
        let text = of_card.map_or(text, |q| q.text.clone());
        if let Some(q) = of_card {
            picked = super::backups::card_choice(ui, q, pal);
        }
        for (i, text) in text.split("\n\n").enumerate() {
            ui.add_space(if i > 0 { 6.0 } else { 0.0 });
            ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
        }
        for note in notes.iter().flatten() {
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(note).color(pal.text)).wrap());
        }
        let hint = blocked.unwrap_or_default();
        let buttons = Buttons::primary("Restore", blocked.is_none()).danger().disabled_hint(hint).cancel("Cancel");
        let f = footer(ui, pal, buttons, |_| {});
        if f.primary {
            answer = Some(true);
        } else if f.cancel {
            answer = Some(false);
        }
    });
    if close && answer.is_none() {
        answer = Some(false);
    }
    (answer, picked)
}

fn files_word(n: usize) -> String {
    super::emulation_ui::plural(n, "file", "files")
}
