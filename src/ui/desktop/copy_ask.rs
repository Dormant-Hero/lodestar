//! A game that another PC of the player's has (`sharing_app::in_library`): the one question before it is copied, and how
//! far the copy is, on its own page.

use super::Pal;
use super::dialogs::{Buttons, footer, modal, title};
use super::emulation_ui::{ChipTone, tone};
use super::shared_games::files;
use crate::app::AppState;
use crate::model::GameId;
use crate::sharing_app::games_page::programs_line;
use crate::sharing_app::in_library::{ELSEWHERE, MAKES_FOLDER, SAVES_TOO};
use crate::ui::widgets::lazy_spinner;
use egui::{RichText, Ui};

/// Some: the player wants the page of this PC instead.
pub(super) fn question(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) -> Option<i64> {
    let q = st.copy_question()?;
    let mut elsewhere = false;
    let warn = tone(ChipTone::Warn, pal);
    let (mut answer, mut saves, mut proton) = (None, q.saves, None);
    let (_, close) = modal(ctx, "ls_copy_from_pc", pal, 500.0, |ui| {
        title(ui, &q.title, None, pal, fam);
        if let Some(busy) = &q.busy {
            ui.horizontal(|ui| {
                lazy_spinner(ui, 16.0, pal.accent);
                ui.label(RichText::new(busy).color(pal.text));
            });
        }
        for (n, (line, warns)) in q.lines.iter().enumerate() {
            let color = if *warns {
                warn
            } else if n == 0 {
                pal.text
            } else {
                pal.dim
            };
            ui.add(egui::Label::new(RichText::new(line).size(13.0).color(color)).wrap());
        }
        if let Some((now, all)) = &q.proton {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Starts with").size(13.0).color(pal.dim));
                egui::ComboBox::from_id_salt("ls_copy_ask_proton").width(200.0).selected_text(now).show_ui(ui, |ui| {
                    for (name, path) in all {
                        if ui.selectable_label(name == now, name).clicked() {
                            proton = Some(path.clone());
                        }
                    }
                });
            });
        }
        if let Some(on) = &mut saves {
            ui.add_space(4.0);
            ui.checkbox(on, SAVES_TOO);
        }
        if let Some(f) = st.files_in_question() {
            ui.add_space(2.0);
            files(ui, f, programs_line(f, &st.pc_in_question()).as_deref(), pal);
        }
        ui.add_space(8.0);
        let f = footer(ui, pal, Buttons::primary("Copy", q.can).cancel("Cancel"), |ui| {
            elsewhere = q.elsewhere && ui.button(ELSEWHERE).clicked();
        });
        if f.primary {
            answer = Some(true);
        } else if f.cancel {
            answer = Some(false);
        }
    });
    if elsewhere {
        return st.ask_on_page();
    }
    if let Some(p) = proton {
        st.copy_with_proton(p);
    }
    if saves != q.saves {
        st.copy_with_saves(saves.unwrap_or_default());
    }
    if close && answer.is_none() {
        answer = Some(false);
    }
    if let Some(copy) = answer {
        st.answer_copy(copy);
    }
    None
}

/// Under the button of a game that is being copied: how far it is, and Cancel. What Cancel is for: this copy.
pub(super) fn progress_line(ui: &mut Ui, st: &AppState, id: GameId, pal: &Pal) -> Option<String> {
    if st.is_made_ready(id) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            lazy_spinner(ui, 14.0, pal.accent);
            ui.add(egui::Label::new(RichText::new(MAKES_FOLDER).size(12.5).color(pal.text)).wrap());
        });
    }
    let copy = st.copy_of(id)?;
    let (line, trouble) = st.copy_line(copy);
    let mut drop = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let w = (ui.available_width() - 90.0).clamp(120.0, 320.0);
        ui.vertical(|ui| {
            let bar = egui::ProgressBar::new(st.copied_part(copy)).desired_width(w).desired_height(8.0);
            ui.add(bar.fill(pal.accent));
            let color = if trouble { tone(ChipTone::Warn, pal) } else { pal.text };
            ui.label(RichText::new(line).size(12.5).color(color));
        });
        if ui.button("Cancel").on_hover_text("Stop, and remove what was copied").clicked() {
            drop = Some(copy.id.clone());
        }
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    drop
}
