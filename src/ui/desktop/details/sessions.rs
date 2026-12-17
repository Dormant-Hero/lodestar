//! The Sessions section of a game's page (play history): how many and since when, the latest
//! sessions newest first, and "Show all". A game not played since play history began gets no
//! section, so its page looks as before.

use super::super::Pal;
use super::achievements::Look;
use crate::history::{self, Session, count_line, row_text};
use crate::model::GameId;
use egui::{Align, RichText, Sense, Ui};

/// "Show all" is open for this game (egui memory).
fn show_all_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_sessions_all", id))
}

/// Draw the section for `sessions` (oldest first; nothing when empty). Spacing above it is
/// added only when something is drawn.
pub(crate) fn section(ui: &mut Ui, id: GameId, sessions: &[Session], pal: &Pal, look: &Look, space_above: f32) {
    if sessions.is_empty() {
        return;
    }
    let tz = history::local;
    let now = crate::model::now_unix();
    ui.add_space(space_above);
    ui.label(RichText::new("Sessions").family(look.bold.clone()).size(look.heading_pt).strong().color(pal.text));
    ui.add_space(2.0);
    ui.label(RichText::new(count_line(sessions, tz)).size(look.text_pt - 1.0).color(pal.dim));
    ui.add_space(6.0);
    let all_id = show_all_id(id);
    let mut all = ui.data(|d| d.get_temp::<bool>(all_id)).unwrap_or(false);
    let shown = if all { sessions.len() } else { look.recent.min(sessions.len()) };
    // The lengths end where the achievement dates above do, clear of the side panel's scroll bar.
    let row_w = ui.available_width() - 12.0;
    for s in sessions.iter().rev().take(shown) {
        let (when, long) = row_text(s, now, tz);
        ui.horizontal(|ui| {
            ui.set_max_width(row_w);
            ui.label(RichText::new(when).size(look.text_pt - 0.5).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(long).size(look.text_pt - 0.5).color(pal.dim));
            });
        });
    }
    if sessions.len() > look.recent {
        let label = if all { "Show less".to_string() } else { format!("Show all {}", sessions.len()) };
        ui.add_space(2.0);
        let r = ui.add(
            egui::Label::new(RichText::new(label).size(look.text_pt - 1.0).color(pal.accent)).sense(Sense::click()),
        );
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            all = !all;
            ui.data_mut(|d| d.insert_temp(all_id, all));
        }
    }
}
