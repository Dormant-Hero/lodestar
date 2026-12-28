//! The question before a Windows game from itch starts with Proton for the first time (`itch_app::ask`).

use super::Pal;
use super::dialogs::{Buttons, footer, modal_esc_only, title};
use crate::app::AppState;
use crate::itch_app::ask::{Answer, AskKind, place_of};
use crate::ui::widgets::lazy_spinner;
use egui::{RichText, vec2};

pub(super) fn launch_question(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) {
    let Some(ask) = st.itch.ask.clone() else { return };
    let name = crate::ui::game_name(st, ask.id);
    let dir = st.library.get(ask.id).and_then(|g| g.install_dir.clone());
    let mut answers = ask.kind.answers();
    let mut answer = None;
    let (_, close) = modal_esc_only(ctx, "ls_itch_launch_ask", pal, 540.0, |ui| {
        title(ui, ask.kind.title(), Some(&name), pal, fam);
        ui.horizontal(|ui| {
            if matches!(ask.kind, AskKind::Looking | AskKind::Copying) {
                lazy_spinner(ui, 16.0, pal.accent);
            }
            ui.add(egui::Label::new(RichText::new(ask.kind.text()).color(pal.text)).wrap());
        });
        ui.add_space(8.0);
        // Programs: one below the other, by their place in the game's folder.
        for (a, _) in answers.iter().filter(|(a, _)| matches!(a, Answer::Program(_))) {
            let Answer::Program(p) = a else { continue };
            let button = egui::Button::new(place_of(p, dir.as_deref())).min_size(vec2(ui.available_width(), 30.0));
            if ui.add(button).clicked() {
                answer = Some(a.clone());
            }
        }
        answers.retain(|(a, _)| !matches!(a, Answer::Program(_)));
        let several = matches!(ask.kind, AskKind::Program(_) | AskKind::Looking);
        let (first, rest) =
            if several { (None, &answers[..]) } else { (answers.first(), answers.get(1..).unwrap_or(&[])) };
        if first.is_none() && rest.is_empty() {
            return;
        }
        let buttons = match first {
            Some((_, label)) => Buttons::primary(label, true),
            None => Buttons::default(),
        };
        let f = footer(ui, pal, buttons.cancel("Cancel"), |ui| {
            for (a, label) in rest {
                if ui.add(egui::Button::new(label).min_size(vec2(110.0, 30.0))).clicked() {
                    answer = Some(a.clone());
                }
            }
        });
        if f.primary {
            answer = first.map(|(a, _)| a.clone());
        } else if f.cancel {
            answer = Some(Answer::Cancel);
        }
    });
    if close && answer.is_none() {
        answer = Some(Answer::Cancel);
    }
    if let Some(a) = answer {
        st.itch_answer(a);
    }
}
