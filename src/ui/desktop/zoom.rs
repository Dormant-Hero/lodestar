//! Zoom keys in desktop mode: Ctrl + / Ctrl - / Ctrl + 0 (the main row's keys and the keypad's,
//! Ctrl + = too, where + needs Shift) and Ctrl + mouse wheel.
//! * The cover viewer zooms its picture with them (viewer.rs).
//! * Over the covers, Ctrl + wheel resizes the covers (grid.rs).
//! * Anywhere else they change the interface scale, the same setting as Settings → General →
//!   UI scale, in tenths within the slider's range, and a small note shows the new level.
//!   Text fields don't type these keys (egui-winit drops the text of a key pressed with Ctrl),
//!   so they zoom there too, as in a browser.
//!
//! egui's own handling of the keys is off in both modes: it changed the whole interface
//! wherever they were pressed, the cover viewer included, without saving the change.

use super::undo::toast_frame;
use super::{AppState, DesktopUi};
use egui::{Event, InputState, Key, Modifiers, MouseWheelUnit, ViewportId};
use std::time::{Duration, Instant};

/// The UI scale's range (Settings → General).
pub(super) const SCALE_MIN: f32 = 0.75;
pub(super) const SCALE_MAX: f32 = 2.0;
/// A touchpad's smooth scroll makes one step per this many points (a mouse's notch is one step).
const POINTS_PER_STEP: f32 = 120.0;
/// A scroll that stopped for this long starts counting again from zero.
const WHEEL_PAUSE: f64 = 0.6;
/// How long the new zoom level shows.
const NOTE_FOR: Duration = Duration::from_millis(1500);

/// The zoom keys pressed this frame, taken out of the input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ZoomKeys {
    /// Ctrl + presses less Ctrl - presses.
    pub steps: i32,
    /// Ctrl + 0: back to the start.
    pub reset: bool,
}

pub(super) fn take_keys(ctx: &egui::Context) -> ZoomKeys {
    ctx.input_mut(|i| {
        let count = |i: &mut InputState, key| i.count_and_consume_key(Modifiers::COMMAND, key) as i32;
        let steps = count(i, Key::Plus) + count(i, Key::Equals) - count(i, Key::Minus);
        ZoomKeys { steps, reset: count(i, Key::Num0) > 0 }
    })
}

/// At start-up: the interface at the saved scale, and egui's own Ctrl + / Ctrl - / Ctrl + 0 off.
pub(crate) fn set_up(ctx: &egui::Context, ui_scale: f32) {
    ctx.set_zoom_factor(ui_scale.clamp(0.5, 3.0));
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// `steps` tenths up (or down) from `scale`, the first step to the next tenth when it lies
/// between two (1.25 → 1.3 or 1.2), within the slider's range. A scale set past the range in
/// config.toml stays when the key points further out.
pub(super) fn step(scale: f32, steps: i32) -> f32 {
    if (steps > 0 && scale >= SCALE_MAX) || (steps < 0 && scale <= SCALE_MIN) {
        return scale;
    }
    let tenths = scale * 10.0;
    let from = match steps.signum() {
        1 => (tenths + 1e-3).floor(),
        -1 => (tenths - 1e-3).ceil(),
        _ => return scale,
    };
    ((from + steps as f32) / 10.0).clamp(SCALE_MIN, SCALE_MAX)
}

/// Ctrl + wheel counted in steps: a mouse's notch is one, a touchpad's smooth scroll one per
/// `POINTS_PER_STEP`, so a swipe doesn't run through the whole range.
#[derive(Default)]
pub(super) struct WheelSteps {
    /// Scrolled towards the next step, in steps.
    part: f32,
    /// When the last Ctrl + wheel came (input time).
    last: f64,
}

impl WheelSteps {
    pub(super) fn take(&mut self, i: &InputState) -> i32 {
        for e in &i.events {
            let Event::MouseWheel { unit, delta, modifiers, .. } = e else { continue };
            if !modifiers.command {
                continue;
            }
            let d = match unit {
                MouseWheelUnit::Point => delta.y / POINTS_PER_STEP,
                MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
            };
            // A new scroll, or the other way: no part step left from before.
            if i.time - self.last > WHEEL_PAUSE || d * self.part < 0.0 {
                self.part = 0.0;
            }
            self.last = i.time;
            self.part += d;
        }
        let whole = self.part.trunc();
        self.part -= whole;
        whole as i32
    }
}

/// The zoom level shown for a moment in the window it changed in.
pub(super) struct ZoomNote {
    viewport: ViewportId,
    scale: f32,
    until: Instant,
}

impl DesktopUi {
    /// The zoom keys and Ctrl + wheel change the interface scale (see the module notes), late in
    /// the frame so the cover viewer and the covers had their turn. `over_covers`: Ctrl + wheel
    /// resizes the covers there.
    pub(super) fn zoom_interface(&mut self, ctx: &egui::Context, st: &mut AppState, over_covers: bool) {
        if self.dlg.viewer.is_some() {
            return;
        }
        let keys = take_keys(ctx);
        let wheel = ctx.input(|i| self.zoom_wheel.take(i));
        let steps = keys.steps + if over_covers { 0 } else { wheel };
        if !keys.reset && steps == 0 {
            return;
        }
        let scale = if keys.reset { 1.0 } else { step(st.config.ui_scale, steps) };
        if scale != st.config.ui_scale {
            st.config.ui_scale = scale;
            ctx.set_zoom_factor(scale);
            self.mark_config_dirty();
        }
        // Also at either end of the range, so a press there still answers.
        self.zoom_note = Some(ZoomNote { viewport: ctx.viewport_id(), scale, until: Instant::now() + NOTE_FOR });
        ctx.request_repaint_after(NOTE_FOR);
    }

    /// "Zoom 110 %" at the bottom of the window, above the other notes there.
    pub(super) fn zoom_note(&mut self, ctx: &egui::Context) {
        let Some(n) = &self.zoom_note else { return };
        if Instant::now() >= n.until {
            self.zoom_note = None;
            return;
        }
        if n.viewport != ctx.viewport_id() {
            return;
        }
        let below = if n.viewport == ViewportId::ROOT {
            usize::from(self.undo.is_some()) + usize::from(self.random.is_some())
        } else {
            0
        };
        let text = format!("Zoom {:.0} %", n.scale * 100.0);
        let pal = self.pal;
        egui::Area::new(egui::Id::unique("ls_zoom_note"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0 - 52.0 * below as f32])
            // Above an open dialog too: the keys zoom while one is open.
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                // Never wrapped: the area keeps the width of the last, possibly narrower, note.
                toast_frame(ui, &pal)
                    .show(ui, |ui| ui.add(egui::Label::new(egui::RichText::new(text).color(pal.text)).extend()));
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};

    fn ctrl_key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }
    }

    /// One frame with these events; `during` runs inside it.
    fn frame(ctx: &egui::Context, events: Vec<Event>, during: impl FnOnce(&egui::Context)) {
        ctx.begin_pass(RawInput { events, ..Default::default() });
        during(ctx);
        ctx.end_pass().textures_delta.clear();
    }

    #[test]
    fn zoom_keys_are_counted_and_taken() {
        let ctx = egui::Context::default();
        let shift_plus = Event::Key {
            key: Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
        };
        let events = vec![ctrl_key(Key::Plus), shift_plus, ctrl_key(Key::Equals), ctrl_key(Key::Minus)];
        frame(&ctx, events, |ctx| {
            assert_eq!(take_keys(ctx), ZoomKeys { steps: 2, reset: false });
            assert!(ctx.input(|i| i.events.is_empty()), "nothing left for anything else");
        });
        frame(&ctx, vec![ctrl_key(Key::Num0), ctrl_key(Key::Plus)], |ctx| {
            assert_eq!(take_keys(ctx), ZoomKeys { steps: 1, reset: true });
        });
        let plain = Event::Key {
            key: Key::Minus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, vec![plain], |ctx| assert_eq!(take_keys(ctx), ZoomKeys::default(), "a minus without Ctrl"));
    }

    #[test]
    fn steps_go_by_tenths_within_the_sliders_range() {
        assert_eq!(step(1.0, 1), 1.1);
        assert_eq!(step(1.1, -1), 1.0);
        assert_eq!(step(1.0, 3), 1.3);
        assert_eq!((step(1.25, 1), step(1.25, -1)), (1.3, 1.2), "from between two tenths: the next one");
        assert_eq!((step(0.8, -1), step(0.75, -1), step(0.75, 1)), (0.75, 0.75, 0.8));
        assert_eq!((step(1.9, 1), step(2.0, 1), step(1.5, 9)), (2.0, 2.0, 2.0));
        assert_eq!(step(1.25, 0), 1.25);
    }

    #[test]
    fn a_scale_past_the_range_only_moves_back_towards_it() {
        assert_eq!((step(3.0, 1), step(3.0, -1)), (3.0, 2.0));
        assert_eq!((step(0.6, -1), step(0.6, 1)), (0.6, 0.75));
    }

    fn wheel(dy: f32, unit: MouseWheelUnit, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }
    }

    #[test]
    fn a_notch_is_one_step_and_a_touchpad_needs_a_longer_scroll() {
        let ctx = egui::Context::default();
        let mut w = WheelSteps::default();
        let mut at = |time: f64, events: Vec<Event>| {
            let mut n = 0;
            ctx.begin_pass(RawInput { events, time: Some(time), ..Default::default() });
            ctx.input(|i| n = w.take(i));
            ctx.end_pass().textures_delta.clear();
            n
        };
        let ctrl = Modifiers::COMMAND;
        assert_eq!(at(1.0, vec![wheel(1.0, MouseWheelUnit::Line, ctrl)]), 1);
        assert_eq!(at(1.1, vec![wheel(-1.0, MouseWheelUnit::Line, ctrl), wheel(-1.0, MouseWheelUnit::Line, ctrl)]), -2);
        assert_eq!(at(1.2, vec![wheel(1.0, MouseWheelUnit::Line, Modifiers::NONE)]), 0, "no Ctrl: a scroll");
        // A touchpad: one step per 120 points, however it is cut up.
        let pad = |dy| wheel(dy, MouseWheelUnit::Point, ctrl);
        assert_eq!(at(2.0, vec![pad(50.0), pad(50.0)]), 0);
        assert_eq!(at(2.02, vec![pad(50.0)]), 1);
        assert_eq!(at(2.04, vec![pad(100.0)]), 1, "250 points");
        assert_eq!(at(2.06, vec![pad(-30.0)]), 0, "the other way starts from zero");
        assert_eq!(at(2.08, vec![pad(-100.0)]), -1, "130 points down");
        assert_eq!(at(2.1, vec![pad(-90.0)]), 0);
        assert_eq!(at(3.0, vec![pad(-50.0)]), 0, "a pause forgets the part step");
    }

    #[test]
    fn egui_no_longer_zooms_the_interface_by_itself() {
        let ctx = egui::Context::default();
        // A new zoom factor applies from the next frame on.
        frame(&ctx, vec![ctrl_key(Key::Plus)], |_| {});
        frame(&ctx, vec![], |_| {});
        assert!(ctx.zoom_factor() > 1.05, "egui's own zoom, as it was");
        let ctx = egui::Context::default();
        set_up(&ctx, 1.0);
        for key in [Key::Plus, Key::Equals, Key::Minus, Key::Num0] {
            frame(&ctx, vec![ctrl_key(key)], |_| {});
            frame(&ctx, vec![], |_| {});
            assert_eq!(ctx.zoom_factor(), 1.0, "{key:?}");
        }
    }
}
