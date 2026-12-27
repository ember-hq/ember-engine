//! The app's life as the backend sees it (v0.5 H3, ADR-123).
//!
//! The runner fills [`Input::app`](crate::Input::app) every frame: is
//! the game shown (`hidden`), does its window or tab have the keyboard
//! (`focused`), and is the player closing it (`quitting`). The scene
//! turns the changes into events (`ember_scene::AppLife`). The default
//! is a shown, focused game, so a test that never sets it sees nothing
//! happen.

/// The app's state this frame, from the window or the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppState {
    /// Nobody can see the game: the browser tab is hidden or the page
    /// is being left, the window is minimised or fully covered (macOS),
    /// a phone went to its home screen. Frames may stop until it is
    /// shown again (a hidden tab draws none).
    pub hidden: bool,
    /// The game's window or tab has the keyboard.
    pub focused: bool,
    /// The player is closing the game (the window's close button, when
    /// the game does not ask itself, `WindowConfig::confirm_close`):
    /// this is its last frame.
    pub quitting: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            hidden: false,
            focused: true,
            quitting: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AppState;

    #[test]
    fn the_default_is_a_shown_focused_game() {
        let s = AppState::default();
        assert!(!s.hidden && s.focused && !s.quitting);
        assert!(crate::Input::default().app.focused);
    }
}
