//! What a start waits for while another PC of the player's may have newer saves of the game
//! (`sharing_app::before_play`).

use super::Pal;
use super::dialogs::{Buttons, footer, modal_esc_only, title};
use crate::app::AppState;
use crate::sharing_app::before_play::Answer;
use crate::ui::widgets::lazy_spinner;
use egui::{RichText, vec2};

pub(super) fn question(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) {
    let Some(q) = st.before_play_question() else { return };
    let name = crate::ui::game_name(st, q.game);
    let mut answer = None;
    let (_, close) = modal_esc_only(ctx, "ls_before_play", pal, 540.0, |ui| {
        title(ui, &q.title, Some(&name), pal, fam);
        ui.horizontal(|ui| {
            if q.busy {
                lazy_spinner(ui, 16.0, pal.accent);
            }
            ui.vertical(|ui| {
                for line in &q.lines {
                    ui.add(egui::Label::new(RichText::new(line).color(pal.text)).wrap());
                }
            });
        });
        ui.add_space(8.0);
        // (Nothing is recommended while it goes on by itself.)
        let (first, rest) = if q.busy { (None, &q.answers[..]) } else { (q.answers.first(), &q.answers[1..]) };
        let buttons = first.map_or_else(Buttons::default, |(label, _)| Buttons::primary(label, true));
        let cancels = q.answers.iter().any(|(_, a)| *a == Answer::Cancel);
        let f = footer(ui, pal, buttons.cancel(if cancels { "Not now" } else { "Cancel" }), |ui| {
            for (label, a) in rest.iter().filter(|(_, a)| *a != Answer::Cancel) {
                if ui.add(egui::Button::new(label).min_size(vec2(110.0, 30.0))).clicked() {
                    answer = Some(a.clone());
                }
            }
        });
        if f.primary {
            answer = first.map(|(_, a)| a.clone());
        } else if f.cancel {
            answer = Some(Answer::Cancel);
        }
    });
    if close && answer.is_none() {
        answer = Some(Answer::Cancel);
    }
    if let Some(a) = answer {
        st.answer_before_play(&a);
    }
}
