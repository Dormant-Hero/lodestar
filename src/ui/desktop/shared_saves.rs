//! Getting saves from a paired PC, in desktop mode: the question whose saves to use, on Settings → Share between
//! PCs and on the game's page, and the line of buttons on the latter. The words are `sharing_app/saves.rs`'s.

use super::emulation_ui::{ChipTone, tone};
use super::{Action, Pal};
use crate::app::AppState;
use crate::db::sharing::{PairedPc, SavesWith};
use crate::model::GameId;
use crate::sharing_app::saves::{Answered, CARDS, Shown, exchange_line};
use egui::{RichText, Ui};

/// The question and its answers: which was clicked.
pub(super) fn question(ui: &mut Ui, q: &Shown, pal: &Pal) -> Option<Answered> {
    let mut clicked = None;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add(egui::Label::new(RichText::new(&q.title).size(14.0).color(pal.text)).wrap());
        for line in &q.lines {
            ui.add(egui::Label::new(RichText::new(line).size(12.5).color(pal.dim)).wrap());
        }
        ui.horizontal_wrapped(|ui| {
            for (label, answer) in &q.answers {
                if ui.button(label).clicked() {
                    clicked = Some(answer.clone());
                }
            }
        });
    });
    clicked
}

/// What a game's page shows of sharing its saves, one for each paired PC.
pub(crate) struct WithPc {
    pc: i64,
    name: String,
    /// It is connected, and nothing is under way with it.
    ready: bool,
    /// How they stand, when saves go by themselves; true: that PC has others.
    stands: Option<(String, bool)>,
    line: Option<(String, bool)>,
    question: Option<Shown>,
}

#[cfg(test)]
impl WithPc {
    pub(super) fn asks(&self) -> bool {
        self.question.is_some()
    }
}

/// Only while sharing runs, for the PCs whose saves go here: nothing for those who don't use it.
pub(crate) fn of_game(st: &AppState, id: GameId) -> Vec<WithPc> {
    let Some(status) = st.sharing.status() else { return vec![] };
    let ex = &st.sharing.exchanges;
    let with = |pc: &PairedPc| {
        let connected = status.pcs.get(&pc.key).is_some_and(|p| p.connected);
        let its = ex.reports.get(&pc.id).is_some_and(|r| r.of == Some(id));
        WithPc {
            pc: pc.id,
            name: pc.name.clone(),
            ready: connected && !ex.busy(pc.id),
            stands: st.by_itself_line(pc, id),
            line: exchange_line(st, pc).filter(|_| its),
            question: ex.open.iter().find(|o| (o.pc(), o.game()) == (pc.id, id)).map(|o| st.open_shown(o)),
        }
    };
    st.sharing.pcs.iter().filter(|p| p.saves != SavesWith::Off).map(with).collect()
}

/// For a game whose saves are on a memory card: why there is nothing to click.
pub(crate) fn on_card(ui: &mut Ui, pcs: &[WithPc], size: f32, pal: &Pal) {
    if !pcs.is_empty() {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(CARDS).size(size).color(pal.dim)).wrap());
    }
}

pub(crate) fn rows(ui: &mut Ui, id: GameId, pcs: &[WithPc], size: f32, pal: &Pal) -> Vec<Action> {
    let mut acts = vec![];
    for p in pcs {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", p.name)).size(size).color(pal.dim));
            let away = format!("{} isn't connected, or is busy", p.name);
            let get = ui.add_enabled(p.ready, egui::Button::new("Get its saves"));
            let get = get.on_hover_text(format!("Get this game's saves from {}, if they are newer", p.name));
            if get.on_disabled_hover_text(&away).clicked() {
                acts.push(Action::GetSaves(p.pc, id));
            }
            let send = ui.add_enabled(p.ready, egui::Button::new("Send saves"));
            let send = send.on_hover_text(format!("Offer this game's saves to {}. It asks there first.", p.name));
            if send.on_disabled_hover_text(&away).clicked() {
                acts.push(Action::SendSaves(p.pc, id));
            }
        });
        for (line, warn) in p.stands.iter().chain(&p.line) {
            let color = if *warn { tone(ChipTone::Warn, pal) } else { pal.dim };
            ui.add(egui::Label::new(RichText::new(line).size(size).color(color)).wrap());
        }
        if let Some(q) = &p.question
            && let Some(a) = question(ui, q, pal)
        {
            acts.push(Action::AnswerSaves(p.pc, id, a));
        }
    }
    acts
}
