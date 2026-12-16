//! Lodestar's own windows on the other screens (screens.rs): "Identify screens" shows each
//! screen's number big on it, and the covers black out the screens not in use (when, decided in
//! screens/covers.rs). They are viewports of Lodestar's window, fullscreen on their monitor
//! (`ViewportBuilder::with_monitor`), so they go with the process.
//!
//! Never when egui would draw them inside the main window instead (`embed_viewports`).

use crate::app::{AppState, Mode};
use std::time::Instant;

/// Once per pass, after the UI.
pub(crate) fn show(ctx: &egui::Context, st: &mut AppState) {
    if ctx.embed_viewports() {
        st.screens.identify = None;
        st.screens.covers.clear();
        return;
    }
    covers(ctx, st);
    identify(ctx, st);
}

/// The covers: plain black. Shown only while `covers::wanted` says so: not shown in a pass, they
/// close. The session KWin script keeps them out of the taskbar and Alt+Tab and hands the focus
/// straight back when KWin gives it to one (as it maps, or on a click): Lodestar can't do either
/// itself on Wayland (`with_taskbar` only works on Windows, `ViewportCommand::Focus` does nothing
/// on Wayland and would raise Lodestar's window over the game on X11).
fn covers(ctx: &egui::Context, st: &mut AppState) {
    if !st.screens.available && !st.screens.cover_test {
        st.screens.covers.clear();
        return;
    }
    let now = Instant::now();
    let focused = st.screens.cover_focused
        || ctx.input(|i| {
            i.viewport().focused == Some(true)
                || i.raw.viewports.iter().any(|(id, v)| *id != egui::ViewportId::ROOT && v.focused == Some(true))
        });
    let in_front = st.screens.in_front(focused, now) && !st.shell.hidden;
    if in_front && !focused && !st.screens.covers.is_empty() {
        // Within the grace: look again once it's over.
        ctx.request_repaint_after(crate::screens_app::FOCUS_GRACE);
    }
    let wanted = if st.screens.cover_test {
        st.screens.list.iter().skip(1).map(|s| s.output.clone()).collect()
    } else {
        let mut sit = st.screens.cover_situation(st.quitting());
        sit.controller = st.mode == Mode::Controller;
        sit.focused = in_front;
        crate::screens::covers::wanted(&st.config.screens, &sit)
    };
    if wanted != st.screens.covers {
        log::info!("screens: covering {wanted:?}");
        st.screens.covers = wanted;
    }
    let mut cover_focused = false;
    let round = st.screens.cover_round;
    for output in st.screens.covers.clone() {
        let monitor = st.screens.list.iter().find(|s| s.output == output).and_then(|s| s.index);
        let Some(monitor) = monitor.or(st.screens.cover_test.then_some(0)) else { continue };
        // The title changes every second from `AppState::cover_heartbeat`, not here.
        let builder = egui::ViewportBuilder::default()
            .with_title(crate::screens::kwin::cover_title(&output, None))
            .with_decorations(false)
            .with_taskbar(false)
            .with_monitor(monitor);
        let vid = cover_id(&output, round);
        ctx.show_viewport_immediate(vid, builder, |ui, _class| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, egui::Color32::BLACK);
            cover_focused |= ui.input(|i| i.viewport().focused == Some(true));
        });
    }
    st.screens.cover_focused = cover_focused;
}

/// The viewport of the cover on `output` in cover round `round` (a new round, new windows).
pub(crate) fn cover_id(output: &str, round: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("ls_cover", output, round))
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
