//! How far something long is ([`Progress`]), drawn the same wherever it is shown: what it does
//! now, a bar when that can be measured, and what happened so far when pointed at.

use super::Pal;
use crate::progress::Progress;
use egui::{RichText, Ui};

/// The download of a game, on its page. Its spinner turns only while something comes.
pub(super) fn download(ui: &mut Ui, st: &crate::app::AppState, g: &crate::model::Game, pal: &Pal) {
    use crate::stores::download::State;
    let Some(d) = st.download_of(g) else { return };
    ui.add_space(8.0);
    let w = ui.available_width().clamp(120.0, 320.0);
    let busy = matches!(d.state, Some(State::Loading));
    let line = show_line(ui, &d.progress, w, busy, pal);
    // (Beside the bar, where its line leaves no room.)
    let at = egui::Rect::from_min_size(line.left_bottom() + egui::vec2(-10.0, 7.0), egui::vec2(0.0, 20.0));
    super::emulation_ui::experimental_tag(ui, at, crate::stores_app::DOWNLOAD_NOTE, pal);
    ui.add_space(27.0);
}

/// `w`: how wide the bar is.
pub(super) fn show(ui: &mut Ui, p: &Progress, w: f32, pal: &Pal) {
    show_line(ui, p, w, true, pal);
}

/// `busy`: a spinner, where there is no bar. Where it was drawn.
fn show_line(ui: &mut Ui, p: &Progress, w: f32, busy: bool, pal: &Pal) -> egui::Rect {
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if busy && p.part.is_none() {
                crate::ui::widgets::lazy_spinner(ui, 13.0, pal.accent);
            }
            ui.add(egui::Label::new(RichText::new(&p.says).size(12.5).color(pal.text)).wrap());
        });
        if let Some(part) = p.part {
            ui.add(egui::ProgressBar::new(part).desired_width(w).desired_height(6.0).fill(pal.accent));
        }
    });
    let at = r.response.rect;
    if !p.lines.is_empty() {
        r.response.on_hover_text(p.lines.join("\n"));
    }
    at
}
