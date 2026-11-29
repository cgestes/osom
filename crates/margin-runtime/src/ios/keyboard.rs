use dioxus_native::winit::{
    dpi::PhysicalPosition,
    event::{ButtonSource, PointerKind, PointerSource, WindowEvent},
};

/// Blitz focuses an input on finger-down, before it knows whether the finger
/// is tapping or scrolling. Apply that request only after a completed tap.
#[derive(Default)]
pub(super) struct Keyboard {
    press: Option<PhysicalPosition<f64>>,
    scrolling: bool,
    requested: bool,
    pending: bool,
    waiting_for_tap: bool,
    pub(super) enabled: bool,
}

impl Keyboard {
    pub(super) fn observe(&mut self, event: &WindowEvent, scale: f64) -> bool {
        // Blitz begins a pan after two CSS pixels along either axis.
        let panned = |from: PhysicalPosition<f64>, to: PhysicalPosition<f64>| {
            (from.x - to.x).abs().max((from.y - to.y).abs()) > 2.0 * scale
        };
        match event {
            WindowEvent::PointerButton {
                primary: true,
                button: ButtonSource::Touch { .. },
                state,
                position,
                ..
            } => {
                if state.is_pressed() {
                    self.press = Some(*position);
                    self.scrolling = false;
                } else if let Some(start) = self.press.take() {
                    self.scrolling |= panned(start, *position);
                    return true;
                }
            }
            WindowEvent::PointerMoved {
                primary: true,
                source: PointerSource::Touch { .. },
                position,
                ..
            } => {
                if let Some(start) = self.press {
                    self.scrolling |= panned(start, *position);
                }
            }
            WindowEvent::PointerLeft {
                primary: true,
                kind: PointerKind::Touch(_),
                ..
            } if self.press.take().is_some() => {
                self.scrolling = true;
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn request(&mut self, enabled: bool) {
        self.requested = enabled;
        self.pending = true;
    }

    pub(super) fn begin_touch(&mut self, editable: bool) {
        // Raising the keyboard after the first tap can put the next tap of a
        // double or triple tap on the keyboard instead of on the same word.
        self.waiting_for_tap = editable && !self.enabled;
    }

    pub(super) fn recognize_tap(&mut self) -> bool {
        let waiting = std::mem::take(&mut self.waiting_for_tap);
        self.pending |= waiting;
        waiting
    }

    pub(super) fn settle(
        &mut self,
        touch_ended: bool,
        editable: impl FnOnce() -> bool,
    ) -> Option<bool> {
        if self.press.is_some() || !(touch_ended || self.pending) {
            return None;
        }
        if self.scrolling {
            self.waiting_for_tap = false;
        }
        self.pending = false;
        let enabled = self.requested && editable();
        if self.enabled == enabled || (enabled && (self.scrolling || self.waiting_for_tap)) {
            return None;
        }
        self.enabled = enabled;
        Some(enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus_native::winit::event::{ElementState, FingerId};

    #[test]
    fn only_a_tap_opens_the_keyboard_when_the_renderer_focuses_on_touch_down() {
        let button = |state, x, y| WindowEvent::PointerButton {
            device_id: None,
            primary: true,
            button: ButtonSource::Touch {
                finger_id: FingerId::from_raw(1),
                force: None,
            },
            position: PhysicalPosition::new(x, y),
            state,
            is_macos_activation_click: false,
        };
        // Physical pixels at 3x scale. A diagonal inside Blitz's two-CSS-pixel
        // tolerance is a tap; crossing either axis is a pan.
        for (x, y, tap) in [(6., 6., true), (0., 18., false), (-7., 0., false)] {
            let mut keyboard = Keyboard::default();
            keyboard.observe(&button(ElementState::Pressed, 0., 0.), 3.);
            keyboard.request(true);
            assert_eq!(keyboard.settle(false, || true), None);
            assert!(keyboard.observe(&button(ElementState::Released, x, y), 3.));
            assert_eq!(keyboard.settle(true, || true), tap.then_some(true));
        }
    }

    #[test]
    fn programmatic_focus_honors_read_only_and_closes_an_open_keyboard() {
        let mut keyboard = Keyboard::default();
        keyboard.request(true);
        assert_eq!(keyboard.settle(false, || false), None);
        keyboard.request(true);
        assert_eq!(keyboard.settle(false, || true), Some(true));
        keyboard.request(true);
        assert_eq!(keyboard.settle(false, || false), Some(false));
    }

    #[test]
    fn an_unfocused_text_field_waits_for_the_recognized_tap_to_open_the_keyboard() {
        let mut keyboard = Keyboard::default();
        keyboard.begin_touch(true);
        keyboard.request(true);
        assert_eq!(keyboard.settle(true, || true), None);
        // A second finger-up arrives while UIKit is still counting taps.
        keyboard.begin_touch(true);
        assert_eq!(keyboard.settle(true, || true), None);
        assert!(keyboard.recognize_tap());
        assert_eq!(keyboard.settle(false, || true), Some(true));
        assert!(!keyboard.recognize_tap());
    }
}
