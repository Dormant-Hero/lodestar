//! "Move your earlier backups?" after the backup folder was changed (`saves_app::moving`), and the line on the Save
//! backups page and in Settings while they are moved or when that stopped.

use super::Pal;
use super::dialogs::{Buttons, footer, modal_esc_only, title};
use super::emulation_ui::{card, empty_row};
use crate::app::AppState;
use crate::saves_app::moving::{ASK, GO_ON, LEAVE, LEAVE_REST, MOVE, Says};
use egui::{RichText, Ui};

pub(super) fn show(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) {
    let Some(Says::Asks(text)) = st.moving_says() else { return };
    let mut answer = None;
    let (_, close) = modal_esc_only(ctx, "ls_move_backups", pal, 460.0, |ui| {
        title(ui, ASK, None, pal, fam);
        for (i, text) in text.split("\n\n").enumerate() {
            ui.add_space(if i > 0 { 6.0 } else { 0.0 });
            ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
        }
        let f = footer(ui, pal, Buttons::primary(MOVE, true).cancel(LEAVE), |_| {});
        answer = if f.primary { Some(true) } else { f.cancel.then_some(false) };
    });
    match answer.or(close.then_some(false)) {
        Some(true) => st.move_backups(),
        Some(false) => st.leave_backups(),
        None => {}
    }
}

/// How it goes, with what can be done once it stopped. Nothing when there is nothing to say.
pub(super) fn line(ui: &mut Ui, st: &mut AppState, pal: &Pal) {
    let answer = match st.moving_says() {
        Some(Says::Runs(text)) => {
            card(ui, pal, |ui| empty_row(ui, &text, true, pal));
            None
        }
        Some(Says::Stopped(text)) => {
            let mut answer = None;
            card(ui, pal, |ui| {
                empty_row(ui, &text, false, pal);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    let on = ui.button(GO_ON).clicked();
                    let leave = ui.button(LEAVE_REST).clicked();
                    answer = if on { Some(true) } else { leave.then_some(false) };
                });
                ui.add_space(8.0);
            });
            answer
        }
        Some(Says::Asks(_)) | None => return,
    };
    ui.add_space(8.0);
    match answer {
        Some(true) => st.move_backups(),
        Some(false) => st.leave_backups(),
        None => {}
    }
}
