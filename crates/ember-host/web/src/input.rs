//! What a page's events mean: no browser here, so it is tested on the
//! desktop.
//!
//! [`Events`] is told of each event in plain numbers and words; the
//! engine's [`Gatherer`] keeps them between two frames.

use ember_input::{Chord, Gatherer, Input, Key, MouseButton, TouchPhase};
use glam::Vec2;

/// The browser's name of each key (`KeyboardEvent.code`), by where it
/// sits on the keyboard, not by its letter.
const KEYS: &[(&str, Key)] = &[
    ("Space", Key::Space),
    ("Enter", Key::Enter),
    ("NumpadEnter", Key::Enter),
    ("Escape", Key::Escape),
    ("Tab", Key::Tab),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("ArrowUp", Key::Up),
    ("ArrowDown", Key::Down),
    ("ArrowLeft", Key::Left),
    ("ArrowRight", Key::Right),
    ("KeyA", Key::A),
    ("KeyB", Key::B),
    ("KeyC", Key::C),
    ("KeyD", Key::D),
    ("KeyE", Key::E),
    ("KeyF", Key::F),
    ("KeyG", Key::G),
    ("KeyH", Key::H),
    ("KeyI", Key::I),
    ("KeyJ", Key::J),
    ("KeyK", Key::K),
    ("KeyL", Key::L),
    ("KeyM", Key::M),
    ("KeyN", Key::N),
    ("KeyO", Key::O),
    ("KeyP", Key::P),
    ("KeyQ", Key::Q),
    ("KeyR", Key::R),
    ("KeyS", Key::S),
    ("KeyT", Key::T),
    ("KeyU", Key::U),
    ("KeyV", Key::V),
    ("KeyW", Key::W),
    ("KeyX", Key::X),
    ("KeyY", Key::Y),
    ("KeyZ", Key::Z),
    ("Digit0", Key::Num0),
    ("Digit1", Key::Num1),
    ("Digit2", Key::Num2),
    ("Digit3", Key::Num3),
    ("Digit4", Key::Num4),
    ("Digit5", Key::Num5),
    ("Digit6", Key::Num6),
    ("Digit7", Key::Num7),
    ("Digit8", Key::Num8),
    ("Digit9", Key::Num9),
    ("F1", Key::F1),
    ("F2", Key::F2),
    ("F3", Key::F3),
    ("F4", Key::F4),
    ("F5", Key::F5),
    ("F6", Key::F6),
    ("F7", Key::F7),
    ("F8", Key::F8),
    ("F9", Key::F9),
    ("F10", Key::F10),
    ("F11", Key::F11),
    ("F12", Key::F12),
    ("Semicolon", Key::Semicolon),
    ("Backquote", Key::Backquote),
    ("Equal", Key::Equal),
    ("Minus", Key::Minus),
    ("Comma", Key::Comma),
    ("BracketLeft", Key::BracketLeft),
    ("BracketRight", Key::BracketRight),
    ("ShiftLeft", Key::LeftShift),
    ("ShiftRight", Key::RightShift),
    ("ControlLeft", Key::LeftControl),
    ("ControlRight", Key::RightControl),
    ("MetaLeft", Key::LeftSuper),
    ("MetaRight", Key::RightSuper),
    ("AltLeft", Key::LeftAlt),
    ("AltRight", Key::RightAlt),
];

/// The engine's key for the browser's.
pub fn key_of(code: &str) -> Option<Key> {
    KEYS.iter().find(|(c, _)| *c == code).map(|(_, k)| *k)
}

/// Keys the browser must not act on: they move the focus off the
/// canvas, scroll the page, leave it, or open a search. The rest stay
/// its own: a Cmd+V kept from it would never paste.
const OURS: &[&str] = &[
    "Space",
    "Tab",
    "Backspace",
    "Quote",
    "Slash",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "PageUp",
    "PageDown",
    "Home",
    "End",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
];

/// Whether the key `code` is kept from the browser.
pub fn is_ours(code: &str) -> bool {
    OURS.contains(&code)
}

/// A key press, as the browser tells it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Press<'a> {
    /// `KeyboardEvent.code`: the key.
    pub code: &'a str,
    /// `KeyboardEvent.key`: the text it makes, or its name.
    pub key: &'a str,
    pub ctrl: bool,
    /// Cmd on a Mac.
    pub meta: bool,
    /// AltGr is held: Windows says Ctrl is too, though it types text.
    pub alt_graph: bool,
}

/// The page's events, between two frames. Positions are in the page's
/// own pixels, from the canvas's corner.
#[derive(Debug, Default)]
pub struct Events {
    seen: Gatherer,
    /// The keys down, to let go of those a Mac's browser forgets.
    held: Vec<Key>,
    /// The finger that plays the left mouse button.
    mouse_finger: Option<u64>,
    /// The page is being left, or put aside.
    pub left: bool,
}

impl Events {
    pub fn new() -> Self {
        Self {
            seen: Gatherer::new(),
            ..Self::default()
        }
    }

    pub fn pointer(&mut self, at: Vec2) {
        self.seen.pointer(at);
    }

    /// `MouseEvent.button` went down or came up.
    pub fn button(&mut self, button: i16, down: bool) {
        let button = match button {
            0 => MouseButton::Left,
            1 => MouseButton::Middle,
            2 => MouseButton::Right,
            _ => return,
        };
        self.seen.button(button, down);
    }

    /// The wheel moved the page by `x` and `y` pixels, down and right:
    /// the engine counts up and left.
    pub fn wheel(&mut self, x: f64, y: f64) {
        self.seen.wheel(Vec2::new(-x as f32, -y as f32));
    }

    pub fn press(&mut self, press: Press) {
        let key = key_of(press.code);
        if let Some(key) = key {
            self.seen.press(key);
            if !self.held.contains(&key) {
                self.held.push(key);
            }
        }
        // `key` is one character for a key that types, a name (`Enter`,
        // `Dead`) for one that does not.
        let mut chars = press.key.chars();
        if let (Some(_), None) = (chars.next(), chars.next()) {
            let chord = Chord {
                ctrl: press.ctrl && !press.alt_graph,
                command: press.meta,
            };
            self.seen.text(press.key, key, chord);
        }
    }

    pub fn release(&mut self, code: &str) {
        if let Some(key) = key_of(code) {
            self.seen.release(key);
            self.held.retain(|k| *k != key);
        }
        // A Mac's browser tells of no key let go while Cmd is down: they
        // would stay held for ever. One still held repeats, and is
        // pressed again.
        if code.starts_with("Meta") {
            for key in self.held.drain(..) {
                self.seen.release(key);
            }
        }
    }

    /// A finger. The first one down plays the left mouse button too:
    /// a game made for the mouse works on a phone.
    pub fn touch(&mut self, id: i32, at: Vec2, phase: TouchPhase) {
        let id = u64::from(id as u32);
        self.seen.touch(id, at, phase);
        if phase == TouchPhase::Started && self.mouse_finger.is_none() {
            self.mouse_finger = Some(id);
            self.seen.pointer(at);
            self.seen.button(MouseButton::Left, true);
        } else if self.mouse_finger == Some(id) {
            self.seen.pointer(at);
            if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                self.mouse_finger = None;
                self.seen.button(MouseButton::Left, false);
            }
        }
    }

    /// This frame's snapshot, on a page that is `visible` and has the
    /// `focus` as the document says now.
    pub fn take(&mut self, visible: bool, focus: bool) -> Input {
        let hidden = self.left || !visible;
        let focused = focus && !hidden;
        self.seen.hide(hidden);
        self.seen.focus(focused);
        if !focused {
            self.held.clear();
        }
        self.seen.take()
    }
}

/// The surface of a canvas `width` × `height` page pixels large, on a
/// screen with `ratio` of its own to one of them: its size in pixels and
/// its pixels to a unit. Not `dense`, a pixel is a unit and the browser
/// stretches the picture.
pub fn surface(width: f32, height: f32, ratio: f32, dense: bool) -> (u32, u32, f32) {
    let ratio = if dense && ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let pixels = |units: f32| ((units * ratio).round() as u32).max(1);
    (pixels(width), pixels(height), ratio)
}

/// The value of `name` in a page's query (`?a=1&b=2`), as it is written.
pub fn asked<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, value)| value)
}

/// The address of a file, from its path: a `#`, and a `%` that begins no
/// code, mean something else in an address, so they are written as their
/// codes. The browser does so itself for the other characters. A `?` and a
/// code (`%20`) stay: a game may ask for `a.png?v=2`. The page writes them
/// the same way, so that a file it has fetched is not fetched again.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn address(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for (i, c) in path.char_indices() {
        let code = path.as_bytes().get(i + 1..i + 3);
        match c {
            '#' => out.push_str("%23"),
            '%' if !code.is_some_and(|c| c.iter().all(u8::is_ascii_hexdigit)) => {
                out.push_str("%25");
            }
            c => out.push(c),
        }
    }
    out
}

/// Four sides, in CSS's order, as an address writes them:
/// `47,0,34,0`.
pub fn sides(text: &str) -> Option<[f32; 4]> {
    let sides: Vec<f32> = text
        .replace("%2C", ",")
        .split(',')
        .map(|side| side.trim().parse().ok().filter(|s: &f32| s.is_finite()))
        .collect::<Option<_>>()?;
    sides.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(events: &mut Events) -> Input {
        events.take(true, true)
    }

    fn press<'a>(code: &'a str, key: &'a str) -> Press<'a> {
        Press {
            code,
            key,
            ..Press::default()
        }
    }

    #[test]
    fn each_key_of_the_engine_is_reached_once_but_enter() {
        let mut reached = Vec::new();
        for (code, key) in KEYS {
            if *code == "NumpadEnter" {
                continue;
            }
            assert!(!reached.contains(key), "{key:?} twice");
            reached.push(*key);
            assert_eq!(key_of(code), Some(*key));
        }
        assert_eq!(key_of("NumpadEnter"), Some(Key::Enter));
        assert_eq!(key_of("Pause"), None);
    }

    #[test]
    fn the_browser_keeps_the_keys_it_pastes_and_copies_with() {
        assert!(is_ours("Tab") && is_ours("Space") && is_ours("ArrowDown"));
        assert!(!is_ours("KeyV") && !is_ours("KeyC") && !is_ours("F12"));
    }

    #[test]
    fn a_key_that_types_is_text_and_a_name_is_not() {
        let mut e = Events::new();
        e.press(press("KeyQ", "a"));
        e.press(press("Enter", "Enter"));
        e.press(press("BracketLeft", "Dead"));
        let i = seen(&mut e);
        assert_eq!(i.keys_pressed, [Key::Q, Key::Enter]);
        assert_eq!(i.chars_typed, ['a'], "the layout's letter");
    }

    #[test]
    fn alt_graph_types_and_a_shortcut_does_not() {
        let mut e = Events::new();
        e.press(Press {
            ctrl: true,
            alt_graph: true,
            ..press("Digit0", "@")
        });
        e.press(Press {
            ctrl: true,
            ..press("KeyC", "c")
        });
        e.press(Press {
            meta: true,
            ..press("KeyV", "v")
        });
        let i = seen(&mut e);
        assert_eq!(i.chars_typed, ['@']);
        assert_eq!(i.ctrl_chars, ['\u{3}', '\u{16}']);
    }

    #[test]
    fn letting_go_of_cmd_lets_go_of_what_the_browser_forgot() {
        let mut e = Events::new();
        e.press(press("MetaLeft", "Meta"));
        e.press(press("KeyV", "v"));
        seen(&mut e);
        e.release("MetaLeft");
        let i = seen(&mut e);
        assert!(i.keys_down.is_empty());
        assert_eq!(i.keys_released, [Key::LeftSuper, Key::V]);
        // One that was held all along repeats.
        e.press(press("KeyV", "v"));
        assert_eq!(seen(&mut e).keys_down, [Key::V]);
    }

    #[test]
    fn the_first_finger_plays_the_mouse_and_the_second_does_not() {
        let mut e = Events::new();
        e.touch(4, Vec2::new(10.0, 20.0), TouchPhase::Started);
        e.touch(5, Vec2::new(90.0, 90.0), TouchPhase::Started);
        let i = seen(&mut e);
        assert_eq!(i.touch_points.len(), 2);
        assert!(i.touch_screen && i.mouse_left_pressed);
        assert_eq!(i.mouse_pos, Vec2::new(10.0, 20.0));
        e.touch(5, Vec2::new(80.0, 90.0), TouchPhase::Ended);
        let i = seen(&mut e);
        assert!(i.mouse_left_down && !i.mouse_left_released);
        e.touch(4, Vec2::new(11.0, 20.0), TouchPhase::Cancelled);
        let i = seen(&mut e);
        assert!(i.mouse_left_released && !i.mouse_left_down);
        assert_eq!(i.mouse_pos, Vec2::new(11.0, 20.0));
    }

    #[test]
    fn the_wheel_and_the_buttons_are_the_engines() {
        let mut e = Events::new();
        e.wheel(0.0, 100.0);
        e.button(2, true);
        e.button(4, true);
        let i = seen(&mut e);
        assert_eq!(i.mouse_wheel, Vec2::new(0.0, -100.0));
        assert!(i.mouse_right_down && !i.mouse_left_down && !i.mouse_middle_down);
    }

    #[test]
    fn a_page_put_aside_is_hidden_and_holds_nothing() {
        let mut e = Events::new();
        e.press(press("KeyA", "a"));
        let i = e.take(false, true);
        assert!(i.app.hidden && !i.app.focused && i.keys_down.is_empty());
        e.left = true;
        assert!(e.take(true, true).app.hidden);
        e.left = false;
        let i = e.take(true, false);
        assert!(!i.app.hidden && !i.app.focused);
        assert!(e.take(true, true).app.focused);
    }

    #[test]
    fn a_files_name_is_no_part_of_an_address() {
        assert_eq!(address("art/Card #2.png"), "art/Card %232.png");
        assert_eq!(address("100%.png"), "100%25.png");
        assert_eq!(address("50%é.ogg"), "50%25é.ogg");
        assert_eq!(address("50%"), "50%25");
        // What the browser writes itself is left to it, and what a game
        // wrote as an address is one.
        for same in [
            "scenes/main.escene",
            "hero@2x, é+&.png",
            "a b/c.png",
            "a%20b.png?v=2",
            "https://a.b/c%20d.png?v=2",
        ] {
            assert_eq!(address(same), same);
        }
    }

    #[test]
    fn a_surface_has_the_screens_pixels_only_when_asked() {
        assert_eq!(surface(400.0, 300.5, 2.0, true), (800, 601, 2.0));
        assert_eq!(surface(400.0, 300.0, 2.0, false), (400, 300, 1.0));
        assert_eq!(surface(0.0, 0.0, 0.0, true), (1, 1, 1.0));
    }

    #[test]
    fn a_page_is_asked_by_its_query() {
        assert_eq!(asked("?a=1&ember_gpu=webgl", "ember_gpu"), Some("webgl"));
        assert_eq!(asked("", "ember_gpu"), None);
        assert_eq!(sides("47,0,34.5,0"), Some([47.0, 0.0, 34.5, 0.0]));
        assert_eq!(sides("47%2C0%2C34%2C0"), Some([47.0, 0.0, 34.0, 0.0]));
        assert_eq!(sides("47,0,34"), None);
        assert_eq!(sides("a,b,c,d"), None);
    }
}
