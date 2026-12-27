//! The widths of the side panels. egui remembers a dragged one only while Lodestar runs, and
//! for every theme alike; here it is kept in the settings for the theme it was dragged in.

use super::DesktopUi;
use crate::app::AppState;
use crate::config::SidePanel;
use egui::{Id, PanelState, Pos2, Rect, Ui, vec2};

/// A side panel about to be drawn (see [`DesktopUi::place_width`]).
pub(super) struct Placed {
    panel: SidePanel,
    id: Id,
    /// Its width before this frame.
    before: Option<f32>,
    /// Its edge was let go in this frame.
    let_go: bool,
}

fn width(ui: &Ui, id: Id) -> Option<f32> {
    PanelState::load(ui, id).map(|s| s.size().x)
}

impl DesktopUi {
    /// Before the egui panel `salt` is drawn in `ui`: give it the width kept for `panel` in the
    /// theme drawn. egui holds that within what the window has room for, each frame anew, so a
    /// small window doesn't change it. A panel without a kept width is left to egui, and starts
    /// from its usual one again when it had one until now (another theme).
    pub(super) fn place_width(&mut self, ui: &Ui, st: &AppState, panel: SidePanel, salt: &str) -> Placed {
        let id = ui.scope_id().with(salt);
        let edge = ui.read_response(id.with("__resize"));
        let let_go = edge.as_ref().is_some_and(|r| r.drag_stopped());
        if !let_go && !edge.is_some_and(|r| r.dragged()) {
            let kept = st.desktop_identity().and_then(|theme| st.config.desktop.panel_width(theme, panel));
            if let Some(w) = kept {
                let outer_rect = Rect::from_min_size(Pos2::ZERO, vec2(w, 0.0));
                ui.data_mut(|d| d.insert_persisted(id, PanelState { outer_rect }));
            } else if self.kept_widths[panel as usize] {
                ui.data_mut(|d| d.remove::<PanelState>(id));
            }
            self.kept_widths[panel as usize] = kept.is_some();
        }
        Placed { panel, id, before: width(ui, id), let_go }
    }

    /// After the panel was drawn, open: keep the width it was dragged to, once its edge is let
    /// go.
    pub(super) fn keep_width(&mut self, ui: &Ui, st: &mut AppState, placed: Placed) {
        let Some(now) = width(ui, placed.id).filter(|_| placed.let_go) else { return };
        if Some(now) == placed.before {
            return;
        }
        if let Some(theme) = st.desktop_identity().map(str::to_string) {
            st.config.desktop.set_panel_width(&theme, placed.panel, now);
            self.mark_config_dirty();
        }
    }
}

#[cfg(test)]
mod tests;
