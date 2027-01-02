//! A frame's `Input`, gathered from the window's events.
//!
//! [`Events`] says what each of winit's events means; the engine's
//! [`Gatherer`] keeps them between two frames.

use ember_input::{Chord, Gatherer, Input, Key, MouseButton as Button, TouchPhase};
use glam::Vec2;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};

const KEYS: &[(KeyCode, Key)] = &[
    (KeyCode::Space, Key::Space),
    (KeyCode::Enter, Key::Enter),
    (KeyCode::NumpadEnter, Key::Enter),
    (KeyCode::Escape, Key::Escape),
    (KeyCode::Tab, Key::Tab),
    (KeyCode::Backspace, Key::Backspace),
    (KeyCode::Delete, Key::Delete),
    (KeyCode::Home, Key::Home),
    (KeyCode::End, Key::End),
    (KeyCode::PageUp, Key::PageUp),
    (KeyCode::PageDown, Key::PageDown),
    (KeyCode::ArrowUp, Key::Up),
    (KeyCode::ArrowDown, Key::Down),
    (KeyCode::ArrowLeft, Key::Left),
    (KeyCode::ArrowRight, Key::Right),
    (KeyCode::KeyA, Key::A),
    (KeyCode::KeyB, Key::B),
    (KeyCode::KeyC, Key::C),
    (KeyCode::KeyD, Key::D),
    (KeyCode::KeyE, Key::E),
    (KeyCode::KeyF, Key::F),
    (KeyCode::KeyG, Key::G),
    (KeyCode::KeyH, Key::H),
    (KeyCode::KeyI, Key::I),
    (KeyCode::KeyJ, Key::J),
    (KeyCode::KeyK, Key::K),
    (KeyCode::KeyL, Key::L),
    (KeyCode::KeyM, Key::M),
    (KeyCode::KeyN, Key::N),
    (KeyCode::KeyO, Key::O),
    (KeyCode::KeyP, Key::P),
    (KeyCode::KeyQ, Key::Q),
    (KeyCode::KeyR, Key::R),
    (KeyCode::KeyS, Key::S),
    (KeyCode::KeyT, Key::T),
    (KeyCode::KeyU, Key::U),
    (KeyCode::KeyV, Key::V),
    (KeyCode::KeyW, Key::W),
    (KeyCode::KeyX, Key::X),
    (KeyCode::KeyY, Key::Y),
    (KeyCode::KeyZ, Key::Z),
    (KeyCode::Digit0, Key::Num0),
    (KeyCode::Digit1, Key::Num1),
    (KeyCode::Digit2, Key::Num2),
    (KeyCode::Digit3, Key::Num3),
    (KeyCode::Digit4, Key::Num4),
    (KeyCode::Digit5, Key::Num5),
    (KeyCode::Digit6, Key::Num6),
    (KeyCode::Digit7, Key::Num7),
    (KeyCode::Digit8, Key::Num8),
    (KeyCode::Digit9, Key::Num9),
    (KeyCode::F1, Key::F1),
    (KeyCode::F2, Key::F2),
    (KeyCode::F3, Key::F3),
    (KeyCode::F4, Key::F4),
    (KeyCode::F5, Key::F5),
    (KeyCode::F6, Key::F6),
    (KeyCode::F7, Key::F7),
    (KeyCode::F8, Key::F8),
    (KeyCode::F9, Key::F9),
    (KeyCode::F10, Key::F10),
    (KeyCode::F11, Key::F11),
    (KeyCode::F12, Key::F12),
    (KeyCode::Semicolon, Key::Semicolon),
    (KeyCode::Backquote, Key::Backquote),
    (KeyCode::Equal, Key::Equal),
    (KeyCode::Minus, Key::Minus),
    (KeyCode::Comma, Key::Comma),
    (KeyCode::BracketLeft, Key::BracketLeft),
    (KeyCode::BracketRight, Key::BracketRight),
    (KeyCode::ShiftLeft, Key::LeftShift),
    (KeyCode::ShiftRight, Key::RightShift),
    (KeyCode::ControlLeft, Key::LeftControl),
    (KeyCode::ControlRight, Key::RightControl),
    (KeyCode::SuperLeft, Key::LeftSuper),
    (KeyCode::SuperRight, Key::RightSuper),
    (KeyCode::AltLeft, Key::LeftAlt),
    (KeyCode::AltRight, Key::RightAlt),
];

/// The engine's key for a key of the keyboard, by where it sits.
pub fn key_of(code: KeyCode) -> Option<Key> {
    KEYS.iter().find(|(c, _)| *c == code).map(|(_, k)| *k)
}

/// Whether an event of `key` is the player's. When the window gets the
/// focus on Windows or X11, winit makes up a press (`synthetic`) for each
/// key held at that moment: an Enter meant for another window is not for
/// the game. A Ctrl or a Shift held then does count, for the click or the
/// letter that follows.
fn is_ours(key: Option<Key>, synthetic: bool, state: ElementState) -> bool {
    let modifier = matches!(
        key,
        Some(
            Key::LeftShift
                | Key::RightShift
                | Key::LeftControl
                | Key::RightControl
                | Key::LeftAlt
                | Key::RightAlt
                | Key::LeftSuper
                | Key::RightSuper
        )
    );
    !synthetic || state == ElementState::Released || modifier
}

/// What one notch of a wheel counts for on each system: games
/// already scroll by these numbers.
const NOTCH: f32 = if cfg!(target_os = "windows") {
    120.0
} else {
    10.0
};

/// The window's events, between two frames.
#[derive(Debug)]
pub struct Events {
    /// Pixels to a unit: positions arrive in pixels.
    pub scale: f32,
    seen: Gatherer,
    mods: ModifiersState,
}

impl Events {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            seen: Gatherer::new(),
            mods: ModifiersState::empty(),
        }
    }

    fn units(&self, x: f64, y: f64) -> Vec2 {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        Vec2::new(x as f32, y as f32) / scale
    }

    /// The system says nobody can see the window.
    pub fn hidden(&self) -> bool {
        self.seen.hidden()
    }

    /// Note one event of the window.
    pub fn note(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.seen.pointer(self.units(position.x, position.y));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return,
                };
                self.seen.button(button, *state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => self.seen.wheel(match delta {
                MouseScrollDelta::LineDelta(x, y) => Vec2::new(*x, *y) * NOTCH,
                MouseScrollDelta::PixelDelta(p) => self.units(p.x, p.y),
            }),
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let key = match event.physical_key {
                    PhysicalKey::Code(code) => key_of(code),
                    PhysicalKey::Unidentified(_) => None,
                };
                if !is_ours(key, *is_synthetic, event.state) {
                    return;
                }
                if event.state == ElementState::Pressed {
                    if let Some(key) = key.filter(|_| !event.repeat) {
                        self.seen.press(key);
                    }
                    let chord = Chord {
                        ctrl: self.mods.control_key(),
                        command: self.mods.super_key(),
                    };
                    let text = event.text.as_deref().unwrap_or_default();
                    self.seen.text(text, key, chord);
                } else if let Some(key) = key {
                    self.seen.release(key);
                }
            }
            WindowEvent::Touch(touch) => {
                use winit::event::TouchPhase as W;
                let phase = match touch.phase {
                    W::Started => TouchPhase::Started,
                    W::Moved => TouchPhase::Moved,
                    W::Ended => TouchPhase::Ended,
                    W::Cancelled => TouchPhase::Cancelled,
                };
                let at = self.units(touch.location.x, touch.location.y);
                self.seen.touch(touch.id, at, phase);
            }
            WindowEvent::Focused(focused) => self.seen.focus(*focused),
            WindowEvent::Occluded(hidden) => self.seen.hide(*hidden),
            _ => {}
        }
    }

    /// This frame's snapshot.
    pub fn take(&mut self) -> Input {
        let mut input = self.seen.take();
        // A phone's own build is a touch screen. A desktop is not known
        // to be one until a finger touches it: winit has no way to ask.
        input.touch_screen |= cfg!(any(target_os = "ios", target_os = "android"));
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_of_the_engine_is_reached_once_but_enter() {
        let mut seen = Vec::new();
        for (code, key) in KEYS {
            if *code == KeyCode::NumpadEnter {
                continue;
            }
            assert!(!seen.contains(key), "{key:?} twice");
            seen.push(*key);
            assert_eq!(key_of(*code), Some(*key));
        }
        assert_eq!(key_of(KeyCode::NumpadEnter), Some(Key::Enter));
        assert_eq!(key_of(KeyCode::Pause), None);
    }

    #[test]
    fn a_key_held_when_the_focus_comes_is_not_pressed() {
        use ElementState::{Pressed, Released};
        for key in [Some(Key::Enter), Some(Key::Right), Some(Key::A), None] {
            assert!(is_ours(key, false, Pressed), "{key:?}: the player's own");
            assert!(!is_ours(key, true, Pressed), "{key:?}");
            // A key let go while the focus was away is let go.
            assert!(is_ours(key, true, Released), "{key:?}");
        }
        for key in [
            Key::LeftControl,
            Key::RightShift,
            Key::LeftAlt,
            Key::LeftSuper,
        ] {
            assert!(is_ours(Some(key), true, Pressed), "{key:?}");
        }
    }

    #[test]
    fn positions_are_in_units_not_pixels() {
        let e = Events::new(2.0);
        assert_eq!(e.units(100.0, 50.0), Vec2::new(50.0, 25.0));
        assert_eq!(Events::new(0.0).units(8.0, 4.0), Vec2::new(8.0, 4.0));
    }

    #[test]
    fn losing_the_focus_lets_go_of_every_key() {
        let mut e = Events::new(1.0);
        e.seen.press(Key::Left);
        e.take();
        e.note(&WindowEvent::Focused(false));
        let i = e.take();
        assert!(i.keys_down.is_empty());
        assert_eq!(i.keys_released, vec![Key::Left]);
        assert!(!i.app.focused);
    }

    #[test]
    fn a_finger_seen_makes_the_screen_a_touch_screen_for_good() {
        use winit::dpi::PhysicalPosition;
        use winit::event::{DeviceId, Touch, TouchPhase as W};
        let phone = cfg!(any(target_os = "ios", target_os = "android"));
        let mut e = Events::new(2.0);
        assert_eq!(e.take().touch_screen, phone, "a mouse says nothing");
        let touch = |phase| {
            WindowEvent::Touch(Touch {
                device_id: DeviceId::dummy(),
                phase,
                location: PhysicalPosition::new(100.0, 50.0),
                force: None,
                id: 7,
            })
        };
        e.note(&touch(W::Started));
        let i = e.take();
        assert!(i.touch_screen);
        assert_eq!(i.touch_points.len(), 1);
        assert_eq!(i.touch_points[0].position, Vec2::new(50.0, 25.0));
        e.note(&touch(W::Ended));
        e.take();
        let later = e.take();
        assert!(later.touch_points.is_empty());
        assert!(later.touch_screen, "the finger left, the screen did not");
    }
}
