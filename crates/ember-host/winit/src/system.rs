//! The system around the window (ADR-143): what a game asks of it
//! beyond the window itself, and what it hands the game.
//!
//! winit knows a window and its events. The clipboard is not one of
//! them, so it is `ember-platform`'s, the same code the macroquad host
//! uses; this file keeps what waits between two frames and puts it in
//! the frame's `Input`.

use ember_input::Input;
use ember_platform::{Clipboard, TextBoard};

/// The system's side of a window, for one run. `B` is the clipboard: the
/// system's, or a test's.
pub struct System<B = Clipboard> {
    board: B,
}

impl System {
    pub fn new() -> Self {
        Self {
            board: Clipboard::new(),
        }
    }
}

impl<B: TextBoard> System<B> {
    /// `PlatformRequest::CopyText`.
    pub fn copy(&mut self, text: &str) {
        self.board.set(text);
    }

    /// What the system has for this frame's input, read from the keys
    /// already in it: the text of a paste (`Input::pasted`).
    pub fn fill(&mut self, input: &mut Input) {
        input.pasted = ember_platform::pasted(input, &mut self.board);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ember_input::Key;

    /// A clipboard of the test's own.
    #[derive(Default)]
    struct Fake(Option<String>);

    impl TextBoard for Fake {
        fn set(&mut self, text: &str) {
            self.0 = Some(text.to_owned());
        }
        fn get(&mut self) -> Option<String> {
            self.0.clone()
        }
    }

    fn system() -> System<Fake> {
        System {
            board: Fake::default(),
        }
    }

    /// A frame's input with the paste shortcut pressed in it.
    fn paste() -> Input {
        let command = if cfg!(target_os = "macos") {
            Key::LeftSuper
        } else {
            Key::LeftControl
        };
        Input {
            keys_down: vec![command, Key::V],
            keys_pressed: vec![Key::V],
            ..Input::default()
        }
    }

    #[test]
    fn copied_text_is_pasted_on_the_frame_of_the_shortcut_and_only_then() {
        let mut system = system();
        let mut input = paste();
        system.fill(&mut input);
        assert_eq!(input.pasted, None, "nothing was copied yet");
        system.copy("SAVE-1234");
        let mut input = Input::default();
        system.fill(&mut input);
        assert_eq!(input.pasted, None, "no shortcut, no paste");
        let mut input = paste();
        system.fill(&mut input);
        assert_eq!(input.pasted.as_deref(), Some("SAVE-1234"));
        // The keys still held on the next frame do not paste again.
        let mut input = paste();
        input.keys_pressed.clear();
        system.fill(&mut input);
        assert_eq!(input.pasted, None);
    }
}
