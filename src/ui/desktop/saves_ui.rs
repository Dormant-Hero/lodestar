//! A game's Save backups dialog (right-click → Save backups…): where its saves are, its backups
//! newest first, Back up saves now, and Restore…, which always asks first and is refused while a game
//! runs; the player's own save folders for it under Advanced (open by itself when no saves were
//! found, so adding one is never hidden).

use super::add::{Pick, PickKind};
use super::dialogs::{Buttons, body_height, footer, hint_text, modal, title};
use super::emulation_ui::{ChipTone, card, empty_row, group_title, row, row_separator, row_short, tone};
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::model::GameId;
use crate::saves::store::{Backup, when_in_text, when_label};
use crate::saves::worker::View;
use crate::saves::{RESTORE_NOTE, UNKNOWN_GAME, cloud_note, short_path, size_label};
use egui::{RichText, vec2};
use std::path::{Path, PathBuf};

const CLOSE_GAME_FIRST: &str = "Close the game first";

pub(crate) struct SavesDlg {
    pub id: GameId,
    name: String,
    /// The player's own save folders for this game (read when the dialog opens and after
    /// Add folder… / Remove).
    own: Vec<PathBuf>,
    /// Restore… was clicked on this backup: the question is open.
    confirm: Option<Backup>,
    /// "Add folder…": the folder picker.
    pick: Option<Pick>,
    /// Back up saves now was clicked and the backup thread hasn't finished yet.
    backing_up: bool,
    /// Testing hook (`save-backups-confirm`): ask about the newest backup once it is listed.
    pub debug_confirm: bool,
}

impl SavesDlg {
    /// Opens on a game and starts looking for its saves and backups.
    pub fn open(st: &mut AppState, id: GameId) -> Option<SavesDlg> {
        let name = st.library.get(id)?.display_name().to_string();
        st.look_at_saves(id);
        Some(SavesDlg {
            id,
            name,
            own: st.own_save_folders(id),
            confirm: None,
            pick: None,
            backing_up: false,
            debug_confirm: false,
        })
    }
}

/// What the dialog was asked to do this frame, done once it is drawn.
#[derive(Default)]
struct Asked {
    back_up: bool,
    open_folder: bool,
    add_folder: bool,
    remove: Option<PathBuf>,
    /// Restore… on a row: the question opens (nothing is restored until it is answered).
    confirm: Option<Backup>,
    /// The question was answered with Restore.
    restore: Option<Backup>,
    close: bool,
}

impl DesktopUi {
    pub(super) fn saves_dialog(&mut self, ctx: &egui::Context, st: &mut AppState) {
        let Some(mut d) = self.dlg.saves.take() else { return };
        // Backups switched off, or the game gone, while it was open.
        if !st.config.save_backups.enabled || st.library.get(d.id).is_none() {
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
    if d.backing_up && !st.saves.busy {
        d.backing_up = false;
    }
    let view = match &st.saves.view {
        Some((id, v)) if *id == d.id => v.clone(),
        _ => None,
    };
    if d.debug_confirm
        && let Some(b) = view.as_ref().and_then(|v| v.backups.first())
    {
        d.debug_confirm = false;
        d.confirm = Some(b.clone());
    }
    let blocked = st.restore_waits(d.id);
    let mut asked = Asked::default();
    let (_, close) = modal(ctx, "ls_save_backups", pal, 600.0, |ui| {
        title(ui, "Save backups", Some(&d.name), pal, fam);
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
                        folders(ui, st, d, v, pal, &mut asked.add_folder);
                        backups(ui, st, d.id, v, blocked, pal, &mut asked);
                        ui.add_space(8.0);
                        own_folders(ui, st, d, v, pal, &mut asked);
                    }
                }
            });
        let busy = st.saves.progress.is_some() || st.saves.restoring.is_some();
        let f = footer(ui, pal, Buttons::primary("Close", true), |ui| {
            asked.back_up = ui
                .add_enabled(!busy && !d.backing_up, egui::Button::new("Back up saves now").min_size(vec2(100.0, 30.0)))
                .clicked();
            asked.open_folder = ui.add(egui::Button::new("Open folder").min_size(vec2(90.0, 30.0))).clicked();
        });
        asked.close = f.primary;
    });
    if let Some(b) = d.confirm.clone() {
        match confirm_restore(ctx, &b, blocked, pal, fam) {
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
        d.confirm = Some(b);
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
    if asked.add_folder && d.pick.is_none() {
        let start = d.own.last().cloned();
        d.pick = Some(Pick::start(st.ctx(), PickKind::Folder, "Choose this game's save folder", start));
    }
    if let Some(p) = asked.remove {
        st.remove_own_save_folder(d.id, &p);
        d.own = st.own_save_folders(d.id);
    }
    if let Some(b) = asked.restore {
        st.restore_saves(d.id, b.path);
    }
    !asked.close
}

/// Where its saves are: the folders found (Add folder… right there when there are none).
fn folders(ui: &mut egui::Ui, st: &AppState, d: &SavesDlg, v: &View, pal: &Pal, add: &mut bool) {
    group_title(ui, "WHERE ITS SAVES ARE", pal);
    ui.add_space(4.0);
    let home = &st.paths.home;
    let prefix = v.prefix.as_deref();
    card(ui, pal, |ui| {
        if v.folders.is_empty() {
            let text = if !d.own.is_empty() {
                "No saves in your folders for it yet."
            } else if v.known {
                "No saves of this game were found on this computer."
            } else {
                UNKNOWN_GAME
            };
            row(ui, pal, text, &[], |ui| {
                // Right by the message (the same button is under Advanced).
                if ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                    .on_hover_text("A folder with this game's saves that Lodestar should back up")
                    .clicked()
                {
                    *add = true;
                }
            });
            return;
        }
        for (i, f) in v.folders.iter().enumerate() {
            if i > 0 {
                row_separator(ui, pal);
            }
            let mut sub = format!("{} · {}", files_word(f.files), size_label(f.bytes));
            if d.own.contains(&f.path) {
                sub.push_str(" · Your folder (Advanced)");
            }
            folder_row(ui, &f.path, (home, prefix), &[(sub, pal.dim)], false, pal, &mut Asked::default());
        }
    });
    if !v.known && !v.have_list {
        ui.add_space(4.0);
        hint_text(
            ui,
            "Lodestar hasn't downloaded the list of save locations yet: Settings → Save backups → Advanced → Check now.",
            pal,
        );
    }
    if v.skipped > 0 {
        ui.add_space(4.0);
        let text = format!("{} skipped (links and special files are never backed up)", files_word(v.skipped));
        hint_text(ui, &text, pal);
    }
    ui.add_space(8.0);
}

/// Advanced: the player's own save folders for this game, with Remove, and Add folder…. Open by
/// itself only when the player's own folders hold no saves (Add folder… is by the message when
/// none were found at all).
fn own_folders(ui: &mut egui::Ui, st: &AppState, d: &SavesDlg, v: &View, pal: &Pal, asked: &mut Asked) {
    let home = &st.paths.home;
    let prefix = v.prefix.as_deref();
    egui::CollapsingHeader::new(RichText::new("Advanced").strong().color(pal.text))
        .id_salt(("ls_save_backups_advanced", d.id))
        .default_open(v.folders.is_empty() && !d.own.is_empty())
        .show(ui, |ui| {
            if !d.own.is_empty() {
                card(ui, pal, |ui| {
                    for (i, p) in d.own.iter().enumerate() {
                        if i > 0 {
                            row_separator(ui, pal);
                        }
                        let sub = match v.folders.iter().find(|f| &f.path == p) {
                            Some(f) => format!("{} · {}", files_word(f.files), size_label(f.bytes)),
                            None if v.own_missing.contains(p) => "No saves in this folder yet".into(),
                            None => "Backed up with a folder above".into(),
                        };
                        folder_row(ui, p, (home, prefix), &[(sub, pal.dim)], true, pal, asked);
                    }
                });
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                asked.add_folder |= ui
                    .add_enabled(d.pick.is_none(), egui::Button::new("Add folder…"))
                    .on_hover_text("A folder with this game's saves that Lodestar should back up too")
                    .clicked();
                hint_text(ui, "Your own save folders for this game", pal);
            });
        });
}

/// One folder: its path from the home folder on (the part in the game's prefix when the whole
/// path doesn't fit), with Remove for one of the player's own.
fn folder_row(
    ui: &mut egui::Ui,
    path: &Path,
    (home, prefix): (&Path, Option<&Path>),
    sub: &[(String, egui::Color32)],
    own: bool,
    pal: &Pal,
    asked: &mut Asked,
) {
    let full = short_path(path, home);
    let right = |ui: &mut egui::Ui| {
        if own && ui.small_button("Remove").on_hover_text("Stop backing up this folder").clicked() {
            asked.remove = Some(path.to_path_buf());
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

/// Its backups, newest first, each with Restore…; the Steam Cloud note, what a restore did, and
/// why a restore waits.
fn backups(ui: &mut egui::Ui, st: &AppState, id: GameId, v: &View, blocked: bool, pal: &Pal, asked: &mut Asked) {
    group_title(ui, "BACKUPS", pal);
    ui.add_space(4.0);
    if let Some(c) = v.cloud {
        ui.add(egui::Label::new(RichText::new(cloud_note(c)).size(12.0).color(pal.dim)).wrap());
        ui.add_space(4.0);
    }
    let restoring = st.saves.restoring == Some(id);
    // One restore at a time, of any game.
    let any_restoring = st.saves.restoring.is_some();
    card(ui, pal, |ui| {
        if v.backups.is_empty() {
            empty_row(ui, "No backups yet. Back up saves now makes the first one.", false, pal);
            return;
        }
        for (i, b) in v.backups.iter().enumerate() {
            if i > 0 {
                row_separator(ui, pal);
            }
            let sub = if b.newer {
                format!("{} · Made by a newer Lodestar: update Lodestar to restore it", size_label(b.size))
            } else {
                format!("{} · {}", size_label(b.size), b.kind.label())
            };
            row(ui, pal, &when_label(b.created), &[(sub, pal.dim)], |ui| {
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
/// it waits.
fn confirm_restore(ctx: &egui::Context, b: &Backup, blocked: bool, pal: &Pal, fam: &egui::FontFamily) -> Option<bool> {
    let mut answer = None;
    let (_, close) = modal(ctx, "ls_save_restore_confirm", pal, 440.0, |ui| {
        title(ui, "Restore saves?", None, pal, fam);
        let text = format!("Restore the backup from {}? {RESTORE_NOTE}", when_in_text(b.created));
        ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
        let buttons = Buttons::primary("Restore", !blocked).danger().disabled_hint(CLOSE_GAME_FIRST).cancel("Cancel");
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
    answer
}

fn files_word(n: usize) -> String {
    super::emulation_ui::plural(n, "file", "files")
}
