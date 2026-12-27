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
    /// Its width before the drag; none if it wasn't drawn yet.
    before: Option<f32>,
    /// Its edge was let go in this frame.
    let_go: bool,
    /// While its edge is dragged: the widest it can be made.
    pub stop: Option<f32>,
}

fn width(ui: &Ui, id: Id) -> Option<f32> {
    PanelState::load(ui, id).map(|s| s.size().x)
}

fn set_width(ui: &Ui, id: Id, width: f32) {
    let outer_rect = Rect::from_min_size(Pos2::ZERO, vec2(width, 0.0));
    ui.data_mut(|d| d.insert_persisted(id, PanelState { outer_rect }));
}

impl DesktopUi {
    /// Before the egui panel `salt` is drawn in `ui`: give it the width kept for `panel` in the
    /// theme drawn, or `widest` when the window has no room for more; what is kept stays as it
    /// is. A panel without a kept width is left to egui, and starts from its usual one again
    /// when it had one until now (another theme).
    pub(super) fn place_width(&mut self, ui: &Ui, st: &AppState, panel: SidePanel, salt: &str, widest: f32) -> Placed {
        let id = ui.scope_id().with(salt);
        let edge = ui.read_response(id.with("__resize"));
        let let_go = edge.as_ref().is_some_and(|r| r.drag_stopped());
        let held = let_go || edge.as_ref().is_some_and(|r| r.dragged());
        if !held {
            let kept = st.desktop_identity().and_then(|theme| st.config.desktop.panel_width(theme, panel));
            if let Some(w) = kept {
                set_width(ui, id, w.min(widest));
            } else if self.kept_widths[panel as usize] {
                ui.data_mut(|d| d.remove::<PanelState>(id));
            }
            self.kept_widths[panel as usize] = kept.is_some();
        }
        let before = width(ui, id);
        // A panel still sliding open goes by its stored width in the frame its edge is let go.
        if let Some(pointer) = edge.filter(|_| let_go).and_then(|r| r.interact_pointer_pos()) {
            let room = ui.available_rect_before_wrap();
            let across = if panel == SidePanel::Details { room.right() - pointer.x } else { pointer.x - room.left() };
            set_width(ui, id, across);
        }
        Placed { panel, id, before, let_go, stop: held.then(|| widest.max(before.unwrap_or(0.0))) }
    }

    /// After the panel was drawn, `now` wide or closed: keep the width it was dragged to, once
    /// its edge is let go. Until then, or dragged shut, it has the width from before the drag to
    /// go back to.
    pub(super) fn keep_width(&mut self, ui: &Ui, st: &mut AppState, placed: Placed, now: Option<f32>) {
        if placed.stop.is_none() {
            return;
        }
        let Some(now) = now.filter(|_| placed.let_go) else {
            match placed.before {
                Some(w) => set_width(ui, placed.id, w),
                None => ui.data_mut(|d| d.remove::<PanelState>(placed.id)),
            }
            return;
        };
        // A panel still sliding open has the pointer's place in egui, not yet held to its room.
        set_width(ui, placed.id, now);
        if Some(now) == placed.before {
            return;
        }
        if let Some(theme) = st.desktop_identity().map(str::to_string) {
            st.config.desktop.set_panel_width(&theme, placed.panel, now);
            self.kept_widths[placed.panel as usize] = true;
            self.mark_config_dirty();
        }
    }
}

#[cfg(test)]
mod tests;
