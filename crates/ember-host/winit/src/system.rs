//! The system around the window (ADR-143): what a game asks of it
//! beyond the window itself, and what it hands the game.
//!
//! winit knows a window and its events. The clipboard is not one of
//! them, and a dropped file arrives as a path only: both are
//! `ember-platform`'s, the same code the macroquad host uses. This file
//! keeps what waits between two frames and puts it in the frame's
//! `Input`.

use std::path::PathBuf;

use ember_input::Input;
use ember_platform::{Clipboard, TextBoard};
use winit::event::WindowEvent;

/// The system's side of a window, for one run. `B` is the clipboard: the
/// system's, or a test's.
pub struct System<B = Clipboard> {
    board: B,
    /// The files dropped on the window since the last frame, oldest
    /// first: winit tells of each in an event of its own.
    dropped: Vec<PathBuf>,
    /// Where a save goes: `None` is the player's Downloads folder.
    downloads: Option<PathBuf>,
    /// Where the last save went, for the next frame's input.
    exported: Option<Result<String, String>>,
}

impl System {
    pub fn new() -> Self {
        Self::with(Clipboard::new())
    }
}

impl<B: TextBoard> System<B> {
    fn with(board: B) -> Self {
        Self {
            board,
            dropped: Vec::new(),
            downloads: None,
            exported: None,
        }
    }

    /// Note one event of the window: a file dropped on it.
    pub fn note(&mut self, event: &WindowEvent) {
        if let WindowEvent::DroppedFile(path) = event {
            self.dropped.push(path.clone());
        }
    }

    /// `PlatformRequest::CopyText`.
    pub fn copy(&mut self, text: &str) {
        self.board.set(text);
    }

    /// `PlatformRequest::SaveFile`: `text` written to the Downloads
    /// folder under a safe form of `name`, never over a file. Where it
    /// went, or why it did not, is in the next frame's input.
    pub fn save(&mut self, name: &str, text: &str) {
        let name = ember_platform::safe_name(name);
        let dir = self
            .downloads
            .clone()
            .unwrap_or_else(ember_platform::downloads_dir);
        self.exported = Some(ember_platform::save_in(&dir, &name, text));
    }

    /// What the system has for this frame's input: the text of a
    /// paste, told from the keys already in it (`Input::pasted`), the
    /// dropped files that are text (`Input::files`), and where the last
    /// save went (`Input::exported`), once. A file left out is said why
    /// in the log.
    pub fn fill(&mut self, input: &mut Input) {
        input.pasted = ember_platform::pasted(input, &mut self.board);
        input.exported = self.exported.take();
        input.files = self
            .dropped
            .drain(..)
            .filter_map(|path| {
                ember_platform::read_dropped(&path)
                    .map_err(|e| ember_core::log_warn!("⚠️  {e}"))
                    .ok()
            })
            .collect();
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
        System::with(Fake::default())
    }

    /// A folder of this test's own, emptied.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ember-winit-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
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

    #[test]
    fn dropped_files_come_in_once_in_order_and_only_the_text_ones() {
        let dir = scratch("dropped");
        std::fs::write(dir.join("a.txt"), "SAVE-1").unwrap();
        std::fs::write(dir.join("p.png"), [0x89, 0x50, 0xff, 0xfe]).unwrap();
        std::fs::write(dir.join("b.txt"), "SAVE-2").unwrap();
        let mut system = system();
        // Other events are not files.
        system.note(&WindowEvent::HoveredFile(dir.join("a.txt")));
        system.note(&WindowEvent::Focused(true));
        for name in ["a.txt", "p.png", "gone.txt", "b.txt"] {
            system.note(&WindowEvent::DroppedFile(dir.join(name)));
        }
        let mut input = Input::default();
        system.fill(&mut input);
        let got: Vec<_> = input
            .files
            .iter()
            .map(|f| (f.name.as_str(), f.text.as_str()))
            .collect();
        assert_eq!(got, [("a.txt", "SAVE-1"), ("b.txt", "SAVE-2")]);
        let mut next = Input::default();
        system.fill(&mut next);
        assert!(next.files.is_empty(), "a drop is told once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_goes_to_the_downloads_folder_and_is_told_on_the_next_frame_once() {
        let dir = scratch("save");
        let mut system = system();
        system.downloads = Some(dir.clone());
        let mut input = Input::default();
        system.fill(&mut input);
        assert_eq!(input.exported, None, "nothing was saved yet");
        // A folder in the name is dropped: the file lands in Downloads.
        system.save("../elsewhere/save.txt", "SAVE-1");
        let mut input = Input::default();
        system.fill(&mut input);
        let first = dir.join("save.txt");
        assert_eq!(input.exported, Some(Ok(first.display().to_string())));
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "SAVE-1");
        let mut next = Input::default();
        system.fill(&mut next);
        assert_eq!(next.exported, None, "told once");
        // The same name again is written beside the first.
        system.save("save.txt", "SAVE-2");
        let mut input = Input::default();
        system.fill(&mut input);
        let second = dir.join("save (2).txt");
        assert_eq!(input.exported, Some(Ok(second.display().to_string())));
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "SAVE-1");
        // A folder that is gone: the game is told why.
        system.downloads = Some(dir.join("gone"));
        system.save("save.txt", "SAVE-3");
        let mut input = Input::default();
        system.fill(&mut input);
        assert!(matches!(input.exported, Some(Err(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
