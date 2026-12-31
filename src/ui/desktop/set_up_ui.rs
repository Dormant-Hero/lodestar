//! "Set up Battle.net?": the question before Lodestar sets up a store's app
//! (`stores_app::set_up`), over the window that asked.

use super::Pal;
use super::add::{Pick, PickKind};
use super::dialogs::{Buttons, footer, modal, title};
use super::emulation_ui::{ChipTone, experimental_tag, tone};
use crate::app::AppState;
use crate::stores_app::set_up::PROTON_IS;
use crate::ui::widgets::lazy_spinner;
use egui::{Align, Layout, RichText, Ui};

/// `pick`: the folder picker, while it is open.
pub(super) fn show(ctx: &egui::Context, st: &mut AppState, pick: &mut Option<Pick>, pal: &Pal, fam: &egui::FontFamily) {
    let Some(q) = st.set_up_question() else {
        *pick = None;
        return;
    };
    if let Some(picked) = pick.as_ref().and_then(Pick::poll) {
        *pick = None;
        if let Some(dir) = picked.into_iter().next() {
            st.set_up_into(dir);
        }
    }
    let (mut answer, mut change, mut proton, mut get, mut again) = (None, false, None, false, false);
    let (_, close) = modal(ctx, "ls_store_set_up", pal, 500.0, |ui| {
        let top = ui.cursor().top();
        title(ui, &q.title, None, pal, fam);
        let font = egui::FontId::new(19.0, fam.clone());
        let width = ui.painter().layout_no_wrap(q.title.clone(), font, pal.text).size().x;
        let heading = egui::Rect::from_min_size(egui::pos2(ui.min_rect().left(), top), egui::vec2(width, 24.0));
        experimental_tag(ui, heading, "New, and not fully tested yet", pal);
        for line in &q.lines {
            ui.add(egui::Label::new(RichText::new(line).size(13.5).color(pal.text)).wrap());
            ui.add_space(6.0);
        }
        if q.looking {
            ui.horizontal(|ui| {
                lazy_spinner(ui, 14.0, pal.accent);
                ui.label(RichText::new("Looking for room and for Proton…").size(13.0).color(pal.dim));
            });
        }
        if let Some((place, room)) = &q.place {
            change = place_row(ui, place, room, pal);
        }
        if let Some(small) = &q.too_small {
            ui.label(RichText::new(small).size(13.0).color(tone(ChipTone::Warn, pal)));
        }
        if let Some((now, all)) = &q.proton {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Runs with").size(13.0).color(pal.dim));
                let r = egui::ComboBox::from_id_salt("ls_set_up_proton").width(220.0).selected_text(now).show_ui(
                    ui,
                    |ui| {
                        for p in all {
                            if ui.selectable_label(p.name == *now, &p.name).clicked() {
                                proton = Some(p.path.clone());
                            }
                        }
                    },
                );
                r.response.on_hover_text(PROTON_IS);
            });
        }
        if let Some(note) = &q.note {
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(note).size(12.5).color(pal.dim)).wrap());
        }
        ui.add_space(8.0);
        let buttons = if q.no_proton { Buttons::default() } else { Buttons::primary(q.yes, q.can) }.cancel("Cancel");
        let f = footer(ui, pal, buttons, |ui| {
            if q.no_proton {
                get = ui.button("Get Proton in Steam").clicked();
                again = ui.button("Look again").clicked();
            }
        });
        answer = if f.primary { Some(true) } else { f.cancel.then_some(false) };
    });
    if get {
        st.get_proton();
    }
    if again {
        st.look_for_set_up();
    }
    if let Some(p) = proton {
        st.set_up_with(p);
    }
    if change && pick.is_none() {
        *pick = Some(Pick::start(ctx, PickKind::Folder, "Choose where to put it", st.set_up_base()));
    }
    // (Not closed by the picker's own window taking the clicks.)
    if let Some(yes) = answer.or((close && pick.is_none()).then_some(false)) {
        st.answer_set_up(yes);
    }
}

/// Where it goes, the room there, and Change. True: clicked.
fn place_row(ui: &mut Ui, place: &str, room: &str, pal: &Pal) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new("In").size(13.0).color(pal.dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let change = ui.button("Change…").on_hover_text("Choose another folder or drive").clicked();
            ui.label(RichText::new(room).size(13.0).color(pal.dim));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(place).size(13.0).color(pal.text)).truncate());
            });
            change
        })
        .inner
    })
    .inner
}
