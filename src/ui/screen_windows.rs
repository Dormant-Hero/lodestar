//! Lodestar's own windows on the other screens (screens.rs): "Identify screens" shows each
//! screen's number big on it. They are viewports of Lodestar's window, fullscreen on their
//! monitor (`ViewportBuilder::with_monitor`), so they go with the process.
//!
//! Never when egui would draw them inside the main window instead (`embed_viewports`).

use crate::app::AppState;
use std::time::Instant;

/// Once per pass, after the UI.
pub(crate) fn show(ctx: &egui::Context, st: &mut AppState) {
    if ctx.embed_viewports() {
        st.screens.identify = None;
        return;
    }
    identify(ctx, st);
}

fn identify(ctx: &egui::Context, st: &mut AppState) {
    let Some(id) = &st.screens.identify else { return };
    let Some(left) = id.left(Instant::now()) else {
        st.screens.identify = None;
        return;
    };
    ctx.request_repaint_after(left);
    let mut done = false;
    for s in id.screens.clone() {
        let Some(index) = s.index else { continue };
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("Lodestar screen {}", s.number))
            .with_decorations(false)
            .with_taskbar(false)
            .with_monitor(index);
        let vid = egui::ViewportId::from_hash_of(("ls_identify", &s.output));
        ctx.show_viewport_immediate(vid, builder, |ui, _class| {
            let rect = ui.max_rect();
            let p = ui.painter();
            p.rect_filled(rect, 0.0, egui::Color32::from_rgb(16, 18, 24));
            let white = egui::Color32::from_rgb(240, 242, 248);
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                s.number.to_string(),
                egui::FontId::proportional(240.0),
                white,
            );
            let name = if s.model.is_empty() { s.output.clone() } else { format!("{} ({})", s.model, s.output) };
            p.text(
                rect.center() + egui::vec2(0.0, 170.0),
                egui::Align2::CENTER_CENTER,
                name,
                egui::FontId::proportional(32.0),
                egui::Color32::from_rgb(170, 176, 190),
            );
            // A click or a key closes them all.
            done |= ui.input(|i| {
                i.pointer.any_click() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            });
        });
    }
    if done {
        st.screens.identify = None;
    }
}
