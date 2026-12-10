//! Which kind of device drove Lodestar last: the pad, or the keyboard and mouse. Button prompts
//! can follow it (`controller.prompts_follow_input`): keys while the keyboard or mouse is in use,
//! the pad's buttons again from its first press.
//!
//! Pure (fed per frame from `App::collect_navs`), so it is unit-tested without a window.

/// The device used last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// A gamepad, or nothing yet (hints start with the pad's buttons, as before).
    #[default]
    Pad,
    /// A key was pressed, a mouse button clicked or the wheel turned.
    Keyboard,
}

/// Tracks [`Device`] frame by frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastDevice {
    device: Device,
}

impl LastDevice {
    /// `LODESTAR_LAST_INPUT=keyboard`: start as if the keyboard had been used (screenshot runs,
    /// which inject navigation rather than press keys).
    pub fn starting(env: Option<&str>) -> LastDevice {
        let device =
            if env.is_some_and(|v| v.trim().eq_ignore_ascii_case("keyboard")) { Device::Keyboard } else { Device::Pad };
        LastDevice { device }
    }

    pub fn device(self) -> Device {
        self.device
    }

    /// This frame's input: `pad` (a pad press, hold-repeats included), `keyboard` (a key
    /// press, click or wheel turn; a moving pointer alone doesn't count, so a nudged mouse
    /// doesn't flip the hints). The pad wins a frame with both. Returns the device now.
    pub fn frame(&mut self, pad: bool, keyboard: bool) -> Device {
        if pad {
            self.device = Device::Pad;
        } else if keyboard {
            self.device = Device::Keyboard;
        }
        self.device
    }
}

/// The keyboard or mouse was used this frame: a key went down, a mouse button was pressed or
/// the wheel turned. Read before `keyboard_nav` takes the mapped keys out of the events.
pub fn keyboard_or_mouse_used(i: &egui::InputState) -> bool {
    i.pointer.any_pressed()
        || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::MouseWheel { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_or_mouse_switch_and_the_first_pad_press_switches_back() {
        let mut d = LastDevice::default();
        assert_eq!(d.device(), Device::Pad, "nothing yet: the pad's buttons");
        assert_eq!(d.frame(false, false), Device::Pad);
        assert_eq!(d.frame(false, true), Device::Keyboard);
        // Idle frames keep it.
        assert_eq!(d.frame(false, false), Device::Keyboard);
        assert_eq!(d.frame(true, false), Device::Pad);
        assert_eq!(d.frame(false, false), Device::Pad);
        // Both in one frame: the pad.
        d.frame(false, true);
        assert_eq!(d.frame(true, true), Device::Pad);
    }

    #[test]
    fn starting_device_from_the_test_hook() {
        assert_eq!(LastDevice::starting(None).device(), Device::Pad);
        assert_eq!(LastDevice::starting(Some("")).device(), Device::Pad);
        assert_eq!(LastDevice::starting(Some("pad")).device(), Device::Pad);
        assert_eq!(LastDevice::starting(Some(" Keyboard ")).device(), Device::Keyboard);
    }

    #[test]
    fn a_moving_pointer_alone_is_not_use() {
        use egui::{Event, Modifiers, Pos2, RawInput, Vec2};
        let check = |events: Vec<Event>, want: bool| {
            let ctx = egui::Context::default();
            ctx.begin_pass(RawInput { events, ..Default::default() });
            assert_eq!(ctx.input(keyboard_or_mouse_used), want);
            ctx.end_pass().textures_delta.clear();
        };
        check(vec![], false);
        check(vec![Event::PointerMoved(Pos2::new(10.0, 10.0))], false);
        check(
            vec![Event::PointerButton {
                pos: Pos2::new(10.0, 10.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            true,
        );
        check(
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, -1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            }],
            true,
        );
        let key = |pressed| Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        check(vec![key(true)], true);
        check(vec![key(false)], false);
    }
}
