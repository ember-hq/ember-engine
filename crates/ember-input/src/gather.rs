//! A frame's [`Input`], gathered from a window's events (ADR-136).
//!
//! A window library, or a page, hands events one by one between frames;
//! the engine wants one snapshot a frame. A [`Gatherer`] keeps what is
//! held (keys, buttons, fingers, the pointer) and what happened since
//! the last frame, and [`Gatherer::take`] makes the snapshot and forgets
//! the second kind. A host only says what each of its events means.

use crate::{AppState, Input, Key, MouseButton, TouchPhase, TouchPoint};
use glam::Vec2;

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

/// The modifier keys that make a key press a shortcut, not text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Chord {
    pub ctrl: bool,
    /// Cmd on a Mac, the Windows key elsewhere.
    pub command: bool,
}

/// A window's events, between two frames. Positions are in the window's
/// logical pixels.
#[derive(Debug, Default)]
pub struct Gatherer {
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
    focused: bool,
    hidden: bool,
}

impl Gatherer {
    /// Of a window that is shown and has the focus.
    pub fn new() -> Self {
        Self {
            focused: true,
            ..Self::default()
        }
    }

    pub fn pointer(&mut self, at: Vec2) {
        self.mouse = at;
    }

    pub fn button(&mut self, button: MouseButton, down: bool) {
        match button {
            MouseButton::Left => self.left.set(down),
            MouseButton::Right => self.right.set(down),
            MouseButton::Middle => self.middle.set(down),
        }
    }

    /// The wheel turned by `by`, as `Input::mouse_wheel` counts it.
    pub fn wheel(&mut self, by: Vec2) {
        self.wheel += by;
    }

    /// `key` went down. A key held down repeats its text, not its press.
    pub fn press(&mut self, key: Key) {
        if !self.down.contains(&key) {
            self.down.push(key);
            self.pressed.push(key);
        }
    }

    /// `key` came up.
    pub fn release(&mut self, key: Key) {
        if let Some(i) = self.down.iter().position(|k| *k == key) {
            self.down.remove(i);
            self.released.push(key);
        }
    }

    /// The text a key press made: letters to the typed characters, a
    /// Ctrl or Cmd chord to the control characters (Ctrl+A is `\u{1}`).
    /// The letter is the one the key types (Ctrl+Z on AZERTY is the key
    /// right of Tab), or the physical key's where it types no Latin
    /// letter (Cyrillic).
    pub fn text(&mut self, text: &str, key: Option<Key>, chord: Chord) {
        if (chord.ctrl || chord.command)
            && let Some(physical) = key.and_then(letter)
        {
            let c = shortcut_letter(text).unwrap_or(physical);
            self.ctrl.push(char::from(c as u8 - b'a' + 1));
            return;
        }
        for c in text.chars() {
            if let Some(c) = typed(c).filter(|_| !chord.ctrl && !chord.command) {
                self.typed.push(c);
            } else if let Some(c) = ctrl_char(c) {
                self.ctrl.push(c);
            }
        }
    }

    /// The finger `id` is at `at`. `Stationary` is this type's own to
    /// say, for a finger nothing was heard of.
    pub fn touch(&mut self, id: u64, at: Vec2, phase: TouchPhase) {
        self.touched = true;
        let known = self.touches.iter().position(|t| t.id == id);
        // A finger that came and moved within one frame still came.
        let came = known.is_some_and(|i| self.touches[i].phase == TouchPhase::Started);
        let phase = match phase {
            TouchPhase::Moved if came => TouchPhase::Started,
            phase => phase,
        };
        let point = TouchPoint::new(id, at, phase);
        match known {
            Some(i) => self.touches[i] = point,
            None => self.touches.push(point),
        }
    }

    /// The window has the focus, or lost it. Without it nothing stays
    /// held: a key's release goes to the window that has the focus now.
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.released.append(&mut self.down);
            for button in [&mut self.left, &mut self.right, &mut self.middle] {
                button.set(false);
            }
        }
    }

    /// Nobody can see the window, or somebody can again.
    pub fn hide(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    pub fn hidden(&self) -> bool {
        self.hidden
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
            touch_screen: self.touched,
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

/// The Latin letter of a shortcut's text: the letter itself, or the
/// control character a system made of it.
fn shortcut_letter(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match c {
        '\u{1}'..='\u{1a}' => Some(char::from(b'a' + c as u8 - 1)),
        c => c.is_ascii_alphabetic().then(|| c.to_ascii_lowercase()),
    }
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

    const PLAIN: Chord = Chord {
        ctrl: false,
        command: false,
    };

    #[test]
    fn a_button_pressed_and_let_go_within_a_frame_is_told_both() {
        let mut g = Gatherer::new();
        g.button(MouseButton::Right, true);
        g.button(MouseButton::Right, false);
        let i = g.take();
        assert!(i.mouse_right_pressed && i.mouse_right_released && !i.mouse_right_down);
        let i = g.take();
        assert!(!i.mouse_right_pressed && !i.mouse_right_released);
    }

    #[test]
    fn a_snapshot_forgets_what_happened_and_keeps_what_is_held() {
        let mut g = Gatherer::new();
        g.press(Key::A);
        g.press(Key::A);
        g.text("a", Some(Key::A), PLAIN);
        g.wheel(Vec2::new(0.0, 1.0));
        g.wheel(Vec2::new(0.0, 2.0));
        g.button(MouseButton::Left, true);
        g.pointer(Vec2::new(5.0, 6.0));
        let first = g.take();
        assert_eq!(first.keys_pressed, [Key::A]);
        assert_eq!(first.keys_down, [Key::A]);
        assert_eq!(first.chars_typed, ['a']);
        assert!(first.mouse_left_pressed && first.mouse_left_down);
        assert_eq!(first.mouse_wheel, Vec2::new(0.0, 3.0));
        assert!(first.app.focused && !first.app.hidden && !first.touch_screen);
        let second = g.take();
        assert!(second.keys_pressed.is_empty() && second.chars_typed.is_empty());
        assert_eq!(second.keys_down, [Key::A]);
        assert!(!second.mouse_left_pressed && second.mouse_left_down);
        assert_eq!(second.mouse_wheel, Vec2::ZERO);
        assert_eq!(second.mouse_pos, Vec2::new(5.0, 6.0));
        g.release(Key::A);
        g.release(Key::B);
        assert_eq!(g.take().keys_released, [Key::A], "B was never down");
    }

    #[test]
    fn losing_the_focus_lets_go_of_everything() {
        let mut g = Gatherer::new();
        g.press(Key::Left);
        g.press(Key::Space);
        g.button(MouseButton::Left, true);
        g.take();
        g.focus(false);
        let i = g.take();
        assert!(i.keys_down.is_empty());
        assert_eq!(i.keys_released, [Key::Left, Key::Space]);
        assert!(i.mouse_left_released && !i.mouse_left_down);
        assert!(!i.app.focused);
    }

    #[test]
    fn a_finger_comes_rests_and_leaves_and_the_screen_stays_a_touch_screen() {
        let mut g = Gatherer::new();
        let phase = |i: &Input| i.touch_points.iter().map(|t| t.phase).collect::<Vec<_>>();
        g.touch(7, Vec2::ZERO, TouchPhase::Started);
        g.touch(7, Vec2::new(3.0, 4.0), TouchPhase::Moved);
        let i = g.take();
        assert_eq!(phase(&i), [TouchPhase::Started], "it still came");
        assert_eq!(i.touch_points[0].position, Vec2::new(3.0, 4.0));
        assert_eq!(phase(&g.take()), [TouchPhase::Stationary]);
        g.touch(7, Vec2::ZERO, TouchPhase::Moved);
        assert_eq!(phase(&g.take()), [TouchPhase::Moved]);
        g.touch(7, Vec2::ZERO, TouchPhase::Ended);
        assert_eq!(phase(&g.take()), [TouchPhase::Ended]);
        let later = g.take();
        assert!(later.touch_points.is_empty() && later.touch_screen);
    }

    #[test]
    fn a_chord_is_not_text() {
        let mut g = Gatherer::new();
        let ctrl = Chord {
            ctrl: true,
            ..PLAIN
        };
        let command = Chord {
            command: true,
            ..PLAIN
        };
        g.text("s", Some(Key::S), ctrl);
        g.text("v", Some(Key::V), command);
        g.text("\t", Some(Key::Tab), PLAIN);
        g.text("\u{F700}", Some(Key::Up), PLAIN);
        g.text("é", None, PLAIN);
        let i = g.take();
        assert_eq!(i.ctrl_chars, ['\u{13}', '\u{16}']);
        assert_eq!(i.chars_typed, ['é']);
    }

    /// On AZERTY the key that types `z` is where QWERTY has W, and `a`
    /// where it has Q: Ctrl+A must not be Ctrl+Q, which quits an app.
    #[test]
    fn a_shortcut_is_named_by_the_letter_its_key_types() {
        let ctrl = Chord {
            ctrl: true,
            ..PLAIN
        };
        let command = Chord {
            command: true,
            ..PLAIN
        };
        for chord in [ctrl, command] {
            for (text, at, is) in [
                ("z", Key::W, Key::Z),
                ("Z", Key::W, Key::Z),
                ("a", Key::Q, Key::A),
                ("\u{1a}", Key::W, Key::Z),
                // No Latin letter: the physical key.
                ("ц", Key::W, Key::W),
                ("", Key::W, Key::W),
            ] {
                let mut g = Gatherer::new();
                g.press(at);
                g.text(text, Some(at), chord);
                let mut i = g.take();
                crate::KeyLayout::new().apply(&mut i);
                assert!(i.is_key_pressed(is), "{text:?} at {at:?}: {i:?}");
                assert!(i.chars_typed.is_empty(), "a shortcut types nothing");
            }
        }
    }
}
