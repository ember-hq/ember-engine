//! The clipboard: text copied to it, and what a paste brings.
//!
//! A desktop has no paste event a window is sent: the player presses
//! Cmd+V (macOS) or Ctrl+V and the window reads the clipboard itself.
//! [`pasted`] is that rule, written once for every host; [`TextBoard`]
//! is the clipboard it reads, so the rule is tested with no system
//! clipboard at all.

use ember_input::{Input, Key};

/// Somewhere text is copied to and pasted from: the system's clipboard,
/// or a test's.
pub trait TextBoard {
    /// Put `text` on it, in place of what it held.
    fn set(&mut self, text: &str);

    /// The text on it, or `None` when it holds none (nothing, or a
    /// picture).
    fn get(&mut self) -> Option<String>;
}

/// Whether the player asked for a paste this frame: V pressed with
/// Command held (macOS) or Control (elsewhere).
pub fn paste_asked(input: &Input) -> bool {
    paste_asked_on(input, cfg!(target_os = "macos"))
}

fn paste_asked_on(input: &Input, macos: bool) -> bool {
    // A quick Cmd+V can press and let go of Command inside one frame,
    // so "held" is down, or pressed or released this frame.
    let touched = |k: Key| {
        input.keys_down.contains(&k)
            || input.keys_pressed.contains(&k)
            || input.keys_released.contains(&k)
    };
    let command = if macos {
        touched(Key::LeftSuper) || touched(Key::RightSuper)
    } else {
        touched(Key::LeftControl) || touched(Key::RightControl)
    };
    command && input.keys_pressed.contains(&Key::V)
}

/// The text a paste brings this frame, for `Input::pasted`: what is on
/// `board` when the player asked for a paste, unless it is empty.
pub fn pasted(input: &Input, board: &mut impl TextBoard) -> Option<String> {
    if !paste_asked(input) {
        return None;
    }
    board.get().filter(|text| !text.is_empty())
}

pub use system::Clipboard;

/// Where there is no desktop (a browser, a phone) this crate has no
/// clipboard: text copied goes nowhere and nothing is pasted. A host
/// there has its own way (the page's paste event).
#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
mod system {
    use super::TextBoard;

    #[derive(Default)]
    pub struct Clipboard;

    impl Clipboard {
        pub fn new() -> Self {
            Self
        }
    }

    impl TextBoard for Clipboard {
        fn set(&mut self, _text: &str) {}

        fn get(&mut self) -> Option<String> {
            None
        }
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod system {
    use super::TextBoard;

    /// A desktop's clipboard, through arboard: this is the one crate
    /// that names it (`make gates`).
    ///
    /// Opened at its first use and kept for as long as the window
    /// lives: on Linux what was copied is served by the program that
    /// copied it, so a clipboard dropped at once would take the text
    /// with it.
    #[derive(Default)]
    pub struct Clipboard {
        system: Option<arboard::Clipboard>,
        /// That it cannot be reached was said already.
        warned: bool,
    }

    impl Clipboard {
        /// Nothing is opened yet.
        pub fn new() -> Self {
            Self::default()
        }

        fn open(&mut self) -> Option<&mut arboard::Clipboard> {
            if self.system.is_none() {
                match arboard::Clipboard::new() {
                    Ok(system) => self.system = Some(system),
                    Err(e) if !self.warned => {
                        self.warned = true;
                        ember_core::log_warn!("the clipboard cannot be reached: {e}");
                    }
                    Err(_) => {}
                }
            }
            self.system.as_mut()
        }
    }

    impl TextBoard for Clipboard {
        fn set(&mut self, text: &str) {
            let Some(system) = self.open() else { return };
            if let Err(e) = system.set_text(text) {
                ember_core::log_warn!("the text was not copied: {e}");
            }
        }

        fn get(&mut self) -> Option<String> {
            match self.open()?.get_text() {
                Ok(text) => Some(text),
                // Nothing there, or something that is not text.
                Err(arboard::Error::ContentNotAvailable) => None,
                Err(e) => {
                    ember_core::log_warn!("the clipboard was not read: {e}");
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clipboard of the test's own, and how often it was read.
    #[derive(Default)]
    struct Fake {
        text: Option<String>,
        reads: u32,
    }

    impl TextBoard for Fake {
        fn set(&mut self, text: &str) {
            self.text = Some(text.to_owned());
        }
        fn get(&mut self) -> Option<String> {
            self.reads += 1;
            self.text.clone()
        }
    }

    fn keys(down: &[Key], pressed: &[Key], released: &[Key]) -> Input {
        Input {
            keys_down: down.to_vec(),
            keys_pressed: pressed.to_vec(),
            keys_released: released.to_vec(),
            ..Input::default()
        }
    }

    #[test]
    fn a_paste_is_v_pressed_with_the_systems_command_key() {
        use Key::*;
        for (macos, command, other) in [
            (true, [LeftSuper, RightSuper], LeftControl),
            (false, [LeftControl, RightControl], LeftSuper),
        ] {
            for key in command {
                let held = keys(&[key, V], &[V], &[]);
                assert!(paste_asked_on(&held, macos), "{key:?}, macos: {macos}");
            }
            let wrong = keys(&[other, V], &[V], &[]);
            assert!(!paste_asked_on(&wrong, macos), "the other system's key");
            let alone = keys(&[V], &[V], &[]);
            assert!(!paste_asked_on(&alone, macos), "V alone types a v");
            // Held since an earlier frame: one paste, not one a frame.
            let still = keys(&[command[0], V], &[], &[]);
            assert!(!paste_asked_on(&still, macos));
            // Command pressed and let go within the frame V came in.
            let quick = keys(&[V], &[command[0], V], &[command[0]]);
            assert!(paste_asked_on(&quick, macos));
            let let_go = keys(&[V], &[V], &[command[0]]);
            assert!(paste_asked_on(&let_go, macos));
        }
    }

    #[test]
    fn a_paste_brings_the_clipboards_text_and_only_when_asked() {
        let command = if cfg!(target_os = "macos") {
            Key::LeftSuper
        } else {
            Key::LeftControl
        };
        let paste = keys(&[command, Key::V], &[Key::V], &[]);
        let mut board = Fake::default();
        assert_eq!(pasted(&paste, &mut board), None, "nothing on it");
        board.set("");
        assert_eq!(pasted(&paste, &mut board), None, "empty text is no paste");
        board.set("SAVE-1234\n");
        assert_eq!(pasted(&paste, &mut board).as_deref(), Some("SAVE-1234\n"));
        let reads = board.reads;
        let typing = keys(&[Key::V], &[Key::V], &[]);
        assert_eq!(pasted(&typing, &mut board), None);
        assert_eq!(pasted(&Input::default(), &mut board), None);
        assert_eq!(board.reads, reads, "the clipboard is read on a paste only");
    }

    /// Touches the real clipboard, so it runs only when asked for
    /// (`cargo test -p ember-platform -- --ignored`), and puts back the
    /// text it found. Anything else that was there (a picture, a file)
    /// is lost: do not run it with one you want to keep.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    #[test]
    #[ignore = "writes to the system's clipboard"]
    fn the_systems_clipboard_gives_back_what_it_was_given() {
        let mut board = Clipboard::new();
        let before = board.get();
        board.set("ember-platform: héllo ✓\nline two");
        assert_eq!(
            board.get().as_deref(),
            Some("ember-platform: héllo ✓\nline two")
        );
        // A second clipboard reads what the first one copied.
        assert_eq!(
            Clipboard::new().get().as_deref(),
            Some("ember-platform: héllo ✓\nline two")
        );
        board.set(before.as_deref().unwrap_or_default());
        assert_eq!(
            board.get().filter(|t| !t.is_empty()),
            before.filter(|t| !t.is_empty())
        );
    }
}
