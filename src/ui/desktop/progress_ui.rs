//! How far something long is ([`Progress`]), drawn the same wherever it is shown: what it does
//! now, a bar when that can be measured, and what happened so far when pointed at.

use super::Pal;
use crate::progress::Progress;
use egui::{RichText, Ui};

/// `w`: how wide the bar is.
pub(super) fn show(ui: &mut Ui, p: &Progress, w: f32, pal: &Pal) {
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if p.part.is_none() {
                crate::ui::widgets::lazy_spinner(ui, 13.0, pal.accent);
            }
            ui.add(egui::Label::new(RichText::new(&p.says).size(12.5).color(pal.text)).wrap());
        });
        if let Some(part) = p.part {
            ui.add(egui::ProgressBar::new(part).desired_width(w).desired_height(6.0).fill(pal.accent));
        }
    });
    if !p.lines.is_empty() {
        r.response.on_hover_text(p.lines.join("\n"));
    }
}
