//! A frame's `Input`, gathered from the window's events.
//!
//! winit hands events one by one between frames; the engine wants one
//! snapshot a frame. [`Events`] keeps what is held (keys, buttons, the
//! pointer) and what happened since the last frame, and
//! [`Events::take`] makes the snapshot and forgets the second kind.

use ember_input::{AppState, Input, Key, TouchPhase, TouchPoint};
use glam::Vec2;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, WindowEvent};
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

/// What one notch of a wheel counts for, as macroquad counted it on
/// each system: games already scroll by these numbers.
const NOTCH: f32 = if cfg!(target_os = "windows") {
    120.0
} else {
    10.0
};

/// One mouse button: held, and what it did since the last frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Button {
    down: bool,
    pressed: bool,
    released: bool,
}

impl Button {
    fn set(&mut self, down: bool) {
        if down && !self.down {
            self.pressed = true;
        }
        if !down && self.down {
            self.released = true;
        }
        self.down = down;
    }

    fn settle(&mut self) {
        self.pressed = false;
        self.released = false;
    }
}

/// The window's events, between two frames.
#[derive(Debug, Default)]
pub struct Events {
    /// Pixels to a unit: positions arrive in pixels.
    pub scale: f32,
    mouse: Vec2,
    wheel: Vec2,
    left: Button,
    right: Button,
    middle: Button,
    down: Vec<Key>,
    pressed: Vec<Key>,
    released: Vec<Key>,
    typed: Vec<char>,
    ctrl: Vec<char>,
    touches: Vec<TouchPoint>,
    /// A finger was seen: the screen is a touch screen, from then on.
    touched: bool,
    mods: ModifiersState,
    pub focused: bool,
    pub hidden: bool,
}

impl Events {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            focused: true,
            ..Self::default()
        }
    }

    fn units(&self, x: f64, y: f64) -> Vec2 {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        Vec2::new(x as f32, y as f32) / scale
    }

    /// Note one event of the window.
    pub fn note(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = self.units(position.x, position.y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = *state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.left.set(down),
                    MouseButton::Right => self.right.set(down),
                    MouseButton::Middle => self.middle.set(down),
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(x, y) => self.wheel += Vec2::new(*x, *y) * NOTCH,
                MouseScrollDelta::PixelDelta(p) => self.wheel += self.units(p.x, p.y),
            },
            WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                let key = match event.physical_key {
                    PhysicalKey::Code(code) => key_of(code),
                    PhysicalKey::Unidentified(_) => None,
                };
                if event.state == ElementState::Pressed {
                    if let Some(key) = key
                        && !event.repeat
                        && !self.down.contains(&key)
                    {
                        self.down.push(key);
                        self.pressed.push(key);
                    }
                    self.note_text(event.text.as_deref(), key);
                } else if let Some(key) = key {
                    self.release(key);
                }
            }
            WindowEvent::Touch(touch) => self.note_touch(touch),
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                if !focused {
                    // Key-ups go to the window that has the focus now:
                    // nothing stays held here.
                    for key in std::mem::take(&mut self.down) {
                        self.released.push(key);
                    }
                    for button in [&mut self.left, &mut self.right, &mut self.middle] {
                        button.set(false);
                    }
                }
            }
            WindowEvent::Occluded(hidden) => self.hidden = *hidden,
            _ => {}
        }
    }

    fn release(&mut self, key: Key) {
        if let Some(i) = self.down.iter().position(|k| *k == key) {
            self.down.remove(i);
            self.released.push(key);
        }
    }

    /// The text a key press made: letters to the typed characters, a
    /// Ctrl chord to the control characters (Ctrl+A is `\u{1}`), as
    /// macroquad's character events gave them.
    fn note_text(&mut self, text: Option<&str>, key: Option<Key>) {
        let chord = self.mods.control_key() || self.mods.super_key();
        if self.mods.control_key()
            && let Some(c) = key.and_then(letter)
        {
            self.ctrl.push(char::from(c as u8 - b'a' + 1));
            return;
        }
        for c in text.unwrap_or_default().chars() {
            if let Some(c) = typed(c).filter(|_| !chord) {
                self.typed.push(c);
            } else if let Some(c) = ctrl_char(c) {
                self.ctrl.push(c);
            }
        }
    }

    fn note_touch(&mut self, touch: &Touch) {
        use winit::event::TouchPhase as W;
        self.touched = true;
        let position = self.units(touch.location.x, touch.location.y);
        let known = self.touches.iter().position(|t| t.id == touch.id);
        let phase = match touch.phase {
            W::Started => TouchPhase::Started,
            // A finger that came and moved within one frame still came.
            W::Moved if known.is_some_and(|i| self.touches[i].phase == TouchPhase::Started) => {
                TouchPhase::Started
            }
            W::Moved => TouchPhase::Moved,
            W::Ended => TouchPhase::Ended,
            W::Cancelled => TouchPhase::Cancelled,
        };
        let point = TouchPoint::new(touch.id, position, phase);
        match known {
            Some(i) => self.touches[i] = point,
            None => self.touches.push(point),
        }
    }

    /// This frame's snapshot. What happened is forgotten; what is held
    /// stays.
    pub fn take(&mut self) -> Input {
        let input = Input {
            mouse_pos: self.mouse,
            mouse_wheel: std::mem::take(&mut self.wheel),
            mouse_left_pressed: self.left.pressed,
            mouse_left_down: self.left.down,
            mouse_left_released: self.left.released,
            mouse_right_pressed: self.right.pressed,
            mouse_right_down: self.right.down,
            mouse_right_released: self.right.released,
            mouse_middle_pressed: self.middle.pressed,
            mouse_middle_down: self.middle.down,
            mouse_middle_released: self.middle.released,
            keys_pressed: std::mem::take(&mut self.pressed),
            keys_down: self.down.clone(),
            keys_released: std::mem::take(&mut self.released),
            chars_typed: std::mem::take(&mut self.typed),
            ctrl_chars: std::mem::take(&mut self.ctrl),
            touch_points: self.touches.clone(),
            // A phone's own build is a touch screen. A desktop is not
            // known to be one until a finger touches it: winit has no
            // way to ask.
            touch_screen: self.touched || cfg!(any(target_os = "ios", target_os = "android")),
            app: AppState {
                hidden: self.hidden,
                focused: self.focused,
                quitting: false,
            },
            ..Input::default()
        };
        for button in [&mut self.left, &mut self.right, &mut self.middle] {
            button.settle();
        }
        // A finger lifted is told once; one resting is said to rest.
        self.touches
            .retain(|t| !matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled));
        for touch in &mut self.touches {
            touch.phase = TouchPhase::Stationary;
        }
        input
    }
}

/// The letter of a letter key, lower case.
fn letter(key: Key) -> Option<char> {
    let i = [
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::V,
        Key::W,
        Key::X,
        Key::Y,
        Key::Z,
    ]
    .iter()
    .position(|k| *k == key)?;
    Some(char::from(b'a' + i as u8))
}

/// A typed character that is text: not a control character, and not one
/// of the private-use characters macOS gives arrows and function keys
/// (`U+F700` to `U+F8FF`), which are keys.
fn typed(c: char) -> Option<char> {
    (!c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&c)).then_some(c)
}

/// A control character a Ctrl chord made, but not Tab, Enter, Backspace
/// or Escape, which arrive as keys.
fn ctrl_char(c: char) -> Option<char> {
    let keys = ['\t', '\n', '\r', '\u{8}', '\u{1b}'];
    (u32::from(c) < 0x20 && !keys.contains(&c)).then_some(c)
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
    fn a_button_pressed_and_let_go_within_a_frame_is_told_both() {
        let mut b = Button::default();
        b.set(true);
        b.set(false);
        assert_eq!((b.down, b.pressed, b.released), (false, true, true));
        b.settle();
        assert_eq!(b, Button::default());
    }

    #[test]
    fn a_snapshot_forgets_what_happened_and_keeps_what_is_held() {
        let mut e = Events::new(2.0);
        e.down.push(Key::A);
        e.pressed.push(Key::A);
        e.wheel = Vec2::new(0.0, 3.0);
        e.left.set(true);
        e.note_text(Some("a"), Some(Key::A));
        let first = e.take();
        assert_eq!(first.keys_pressed, vec![Key::A]);
        assert_eq!(first.keys_down, vec![Key::A]);
        assert_eq!(first.chars_typed, vec!['a']);
        assert!(first.mouse_left_pressed && first.mouse_left_down);
        assert_eq!(first.mouse_wheel, Vec2::new(0.0, 3.0));
        assert!(first.app.focused && !first.app.hidden);
        let second = e.take();
        assert!(second.keys_pressed.is_empty() && second.chars_typed.is_empty());
        assert_eq!(second.keys_down, vec![Key::A]);
        assert!(!second.mouse_left_pressed && second.mouse_left_down);
        assert_eq!(second.mouse_wheel, Vec2::ZERO);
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
        e.down.extend([Key::Left, Key::Space]);
        e.left.set(true);
        e.take();
        e.note(&WindowEvent::Focused(false));
        let i = e.take();
        assert!(i.keys_down.is_empty());
        assert_eq!(i.keys_released, vec![Key::Left, Key::Space]);
        assert!(i.mouse_left_released && !i.mouse_left_down);
        assert!(!i.app.focused);
    }

    #[test]
    fn a_finger_seen_makes_the_screen_a_touch_screen_for_good() {
        use winit::dpi::PhysicalPosition;
        use winit::event::{DeviceId, TouchPhase as W};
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

    #[test]
    fn a_ctrl_chord_is_a_control_character_not_text() {
        let mut e = Events::new(1.0);
        e.mods = ModifiersState::CONTROL;
        e.note_text(Some("s"), Some(Key::S));
        let i = e.take();
        assert!(i.chars_typed.is_empty());
        assert_eq!(i.ctrl_chars, vec!['\u{13}']);
        assert_eq!(typed('\u{F700}'), None);
        assert_eq!(ctrl_char('\t'), None);
    }
}
