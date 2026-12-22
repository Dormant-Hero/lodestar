//! Settings → Appearance → "Your choices for <controller theme>": what the player wants a
//! controller theme to show, kept apart from the theme so it stays when the theme updates.
//! Shown for a theme that names the game's background (`{game.backdrop}`).

use super::Pal;
use super::hint_text;
use crate::app::AppState;
use crate::config::GameBackground;
use crate::ui::desktop::DesktopUi;
use crate::ui::desktop::actions::Action;
use crate::ui::game_background as gb;
use egui::{RichText, Ui};

/// The box's title: the controller theme by name, so a theme called "Lodestar" doesn't read as
/// the app's own settings (the desktop's Game background row is just below).
fn title(name: &str) -> String {
    if name.is_empty() {
        return "Your choices for your controller theme".to_string();
    }
    format!("Your choices for the controller theme “{name}”")
}

/// The section's title, when the controller theme has choices for the player.
pub(super) fn title_shown(st: &AppState) -> Option<String> {
    gb::shown(st).then(|| title(st.controller_theme.file.theme.name.trim()))
}

/// The choices, in their section's card.
pub(super) fn show(ui: &mut Ui, st: &mut AppState, pal: &Pal, desk: &mut DesktopUi) {
    let theme = st.controller_theme.clone();
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        hint_text(ui, "Your own choices win over the theme's. They stay when the theme updates.", pal);
        ui.add_space(2.0);
        let cur = st.game_background();
        let mut set = None;
        egui::Grid::new("ls_your_choices").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            ui.label(gb::TITLE);
            egui::ComboBox::from_id_salt("ls_game_background")
                .width(300.0)
                .selected_text(gb::label(cur, &theme))
                .show_ui(ui, |ui| {
                    for g in GameBackground::ALL {
                        if ui.selectable_label(g == cur, gb::label(g, &theme)).clicked() {
                            set = Some(g);
                        }
                    }
                });
            ui.end_row();
        });
        if let Some(g) = set.filter(|g| *g != cur) {
            gb::set(st, g);
        }
        let videos = st.library.games.iter().filter(|g| g.art.video.is_some()).count();
        if !st.config.controller.theme_videos {
            hint_text(ui, "Theme videos are turned off in Settings → Controller, so themes show pictures.", pal);
        } else if !crate::media::videos_available() {
            hint_text(ui, &crate::media::deps::message(crate::media::deps::Need::Video), pal);
        }
        ui.horizontal(|ui| {
            let words = match videos {
                0 => "No game has a video yet.".to_string(),
                1 => "1 game has a video.".to_string(),
                n => format!("{n} games have a video."),
            };
            ui.label(RichText::new(words).size(12.0).color(pal.dim));
            if ui.link("Add videos…").clicked() {
                desk.push(Action::AddVideos(vec![]));
            }
        });
        hint_text(ui, "For one game: Edit Game Details → Media → Video.", pal);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_box_names_the_controller_theme() {
        assert_eq!(super::title("Lodestar"), "Your choices for the controller theme “Lodestar”");
        assert_eq!(super::title(""), "Your choices for your controller theme", "a theme without a name");
    }
}
