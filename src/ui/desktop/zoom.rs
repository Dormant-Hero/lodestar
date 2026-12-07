//! Zoom keys in desktop mode: Ctrl + / Ctrl - / Ctrl + 0 (the main row's keys and the keypad's,
//! Ctrl + = too, where + needs Shift). egui's own handling of them is off in both modes: it
//! changed the whole interface wherever they were pressed, the cover viewer included, without
//! saving the change. The cover viewer zooms its picture with them.

use egui::{InputState, Key, Modifiers};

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

/// Turn off egui's own Ctrl + / Ctrl - / Ctrl + 0 (once, at start-up).
pub(crate) fn turn_off_egui_zoom(ctx: &egui::Context) {
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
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
    fn egui_no_longer_zooms_the_interface_by_itself() {
        let ctx = egui::Context::default();
        // A new zoom factor applies from the next frame on.
        frame(&ctx, vec![ctrl_key(Key::Plus)], |_| {});
        frame(&ctx, vec![], |_| {});
        assert!(ctx.zoom_factor() > 1.05, "egui's own zoom, as it was");
        let ctx = egui::Context::default();
        turn_off_egui_zoom(&ctx);
        for key in [Key::Plus, Key::Equals, Key::Minus, Key::Num0] {
            frame(&ctx, vec![ctrl_key(key)], |_| {});
            frame(&ctx, vec![], |_| {});
            assert_eq!(ctx.zoom_factor(), 1.0, "{key:?}");
        }
    }
}
