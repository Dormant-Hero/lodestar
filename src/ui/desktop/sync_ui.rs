//! "Sync with …" from a game's Saves menu: which of the two PCs has the latest saves, and Get, Send or neither
//! (`sharing_app/saves/card.rs`). A click opens it, and it only looks until the player chooses.

use super::dialogs::{Buttons, footer, modal, title};
use super::emulation_ui::card;
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::db::sharing::SavesWith;
use crate::model::GameId;
use crate::sharing_app::saves::card::{Choice, SideShown};
use crate::ui::widgets::lazy_spinner;
use egui::{RichText, Ui, vec2};

pub(crate) struct SyncDlg {
    pub pc: i64,
    pub game: GameId,
}

impl DesktopUi {
    pub(super) fn open_sync(&mut self, st: &mut AppState, pc: i64, game: GameId) {
        st.look_with(pc, game);
        self.dlg.sync = Some(SyncDlg { pc, game });
    }

    pub(super) fn sync_dialog(&mut self, ctx: &egui::Context, st: &mut AppState) {
        let Some(d) = &self.dlg.sync else { return };
        let (pc, game) = (d.pc, d.game);
        // (Switched off, or the PC removed, while it was open.)
        let there = st.config.sharing.enabled
            && st.library.get(game).is_some()
            && st.sharing.pcs.iter().any(|p| p.id == pc && p.saves != SavesWith::Off);
        if !there || show(ctx, st, pc, game, &self.pal.clone(), &self.fonts.bold.clone()) {
            st.close_card(pc, game);
            self.dlg.sync = None;
        }
    }
}

fn side(ui: &mut Ui, s: &SideShown, pal: &Pal) {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&s.name).size(14.0).strong().color(pal.text));
            if s.latest {
                // (Painted: a frame here is as high as a button, over the line below.)
                let font = egui::FontId::proportional(11.5);
                let text = ui.painter().layout_no_wrap("Latest".into(), font, pal.accent_text);
                let (r, _) = ui.allocate_exact_size(text.size() + vec2(14.0, 2.0), egui::Sense::hover());
                ui.painter().rect_filled(r, r.height() / 2.0, pal.accent);
                ui.painter().galley(r.center() - text.size() / 2.0, text, pal.accent_text);
            }
        });
        ui.add(egui::Label::new(RichText::new(&s.when).size(12.5).color(pal.dim)).wrap());
    });
}

/// True: it is closed.
fn show(ctx: &egui::Context, st: &mut AppState, pc: i64, game: GameId, pal: &Pal, fam: &egui::FontFamily) -> bool {
    let c = st.sync_card(pc, game);
    let name = crate::ui::game_name(st, game);
    let mut chosen = None;
    let (_, close) = modal(ctx, "ls_sync_saves", pal, 520.0, |ui| {
        title(ui, &c.title, Some(&name), pal, fam);
        if !c.sides.is_empty() {
            card(ui, pal, |ui| {
                for (i, s) in c.sides.iter().enumerate() {
                    if i > 0 {
                        super::emulation_ui::row_separator(ui, pal);
                    }
                    side(ui, s, pal);
                }
            });
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            if c.works {
                lazy_spinner(ui, 16.0, pal.accent);
            }
            ui.vertical(|ui| {
                for line in &c.lines {
                    ui.add(egui::Label::new(RichText::new(line).size(13.0).color(pal.dim)).wrap());
                }
            });
        });
        ui.add_space(8.0);
        let main = c.choices.iter().find(|(_, a)| Some(a) == c.main.as_ref());
        let closes = c.choices.iter().find(|(_, a)| *a == Choice::Close);
        let mut buttons = main.map_or_else(Buttons::default, |(label, _)| Buttons::primary(label, true));
        if let Some((label, _)) = closes {
            buttons = buttons.cancel(label);
        }
        let f = footer(ui, pal, buttons, |ui| {
            for (label, a) in c.choices.iter().filter(|c| Some(*c) != main && Some(*c) != closes) {
                if ui.add(egui::Button::new(label).min_size(vec2(90.0, 30.0))).clicked() {
                    chosen = Some(a.clone());
                }
            }
        });
        if f.primary {
            chosen = main.map(|(_, a)| a.clone());
        } else if f.cancel {
            chosen = Some(Choice::Close);
        }
    });
    match chosen {
        Some(Choice::Close) => true,
        Some(c) => {
            st.choose_on_card(pc, game, &c);
            false
        }
        None => close,
    }
}
