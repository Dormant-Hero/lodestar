//! "Remove this backup?" (`saves_app::remove`), over whichever list of backups asked: the Save backups page, a game's
//! page, its Save backups window, Settings.

use super::Pal;
use super::dialogs::{Buttons, footer, modal_esc_only, title};
use crate::app::AppState;
use crate::saves_app::remove::{ASK, YES};
use egui::RichText;

pub(super) fn show(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) {
    let Some(q) = st.remove_question() else { return };
    let mut answer = None;
    // (Not answered by the second click of a double-click on the button.)
    let (_, close) = modal_esc_only(ctx, "ls_remove_backup", pal, 440.0, |ui| {
        title(ui, ASK, Some(&q.name), pal, fam);
        // (A card can have many games: the buttons stay in the window.)
        let room = (ctx.content_rect().height() - 220.0).max(120.0);
        egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
            for (i, text) in q.text.split("\n\n").enumerate() {
                ui.add_space(if i > 0 { 6.0 } else { 0.0 });
                ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
            }
        });
        let f = footer(ui, pal, Buttons::primary(YES, q.ready).danger().cancel("Cancel"), |_| {});
        answer = if f.primary { Some(true) } else { f.cancel.then_some(false) };
    });
    match answer.or(close.then_some(false)) {
        Some(true) => st.remove_asked(&q),
        Some(false) => st.keep_asked(),
        None => {}
    }
}
