//! The app's life, the tree's side (v0.5 H3, ADR-123).
//!
//! The runner says each frame whether the game is shown, focused or
//! closing ([`ember_input::AppState`] in `Input::app`). [`AppLife`] keeps
//! the last state it saw and turns each change into an [`AppEvent`]:
//!
//! - hidden → [`AppEvent::Paused`]; shown again → [`AppEvent::Resumed`]
//!   with the seconds it was away (the wall clock's, so a phone asleep
//!   all night counts the night);
//! - focus lost or gained → [`AppEvent::FocusChanged`];
//! - the close button → [`AppEvent::Quitting`], once.
//!
//! The loop ([`SceneLoop`](crate::SceneLoop)) gives every node the
//! events at the start of its next frame
//! ([`Node::app_event`](crate::Node::app_event), and a script's
//! `app_paused`, `app_resumed`, `app_focus` and `app_quit` functions),
//! keeps the time the game was last seen in its save folder, and, as the
//! project asks, pauses the tree and mutes the sound while the game is
//! hidden.
//!
//! [`time_away`](AppLife::time_away) is how long the game was last away:
//! from its last pause to now, or, until the first pause, from when it
//! last ran to its start. A game grows its saplings by it.

use ember_input::AppState;

/// A change in the app's life (ADR-123).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppEvent {
    /// The game went to the background: a hidden tab, a minimised
    /// window, a phone's home screen. Save now: on a phone or in a
    /// browser the game may be closed from there without another frame.
    Paused,
    /// Shown again after `away` seconds (wall clock, 0 or more).
    Resumed { away: f64 },
    /// The window or tab got (`true`) or lost the keyboard.
    FocusChanged(bool),
    /// The player is closing the game: its last frame. Save now.
    Quitting,
}

impl AppEvent {
    /// The function a script defines for it: `app_paused`,
    /// `app_resumed` (gets `away`), `app_focus` (gets `focused`) or
    /// `app_quit`.
    pub fn callback_name(self) -> &'static str {
        match self {
            Self::Paused => "app_paused",
            Self::Resumed { .. } => "app_resumed",
            Self::FocusChanged(_) => "app_focus",
            Self::Quitting => "app_quit",
        }
    }
}

/// What the project asks while the game is hidden (`game.eproject`'s
/// `pause_when_hidden` and `mute_when_hidden`). Both off by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppLifeSettings {
    /// Pause the tree while hidden ([`NodeTree::set_paused`](crate::NodeTree::set_paused)):
    /// only `Always` nodes run.
    pub pause_when_hidden: bool,
    /// Silence every sound and music while hidden (the master volume
    /// goes to 0 and comes back).
    pub mute_when_hidden: bool,
}

/// The app state the tree last saw, and what changed (ADR-123).
#[derive(Debug, Clone)]
pub struct AppLife {
    seen: AppState,
    settings: AppLifeSettings,
    /// Wall-clock time of the last pause.
    paused_at: Option<f64>,
    time_away: f64,
    pending: Vec<AppEvent>,
    /// The wall clock: `ember_core::wall::now` unless a test set one.
    clock: fn() -> Option<f64>,
}

impl Default for AppLife {
    fn default() -> Self {
        Self {
            seen: AppState::default(),
            settings: AppLifeSettings::default(),
            paused_at: None,
            time_away: 0.0,
            pending: Vec::new(),
            clock: ember_core::wall::now,
        }
    }
}

impl AppLife {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the time from `clock` (seconds since 1970) instead of the
    /// wall clock: tests play a night away in a frame.
    pub fn set_clock(&mut self, clock: fn() -> Option<f64>) {
        self.clock = clock;
    }

    /// Seconds since 1970 now, `None` where there is no clock.
    pub fn now(&self) -> Option<f64> {
        (self.clock)()
    }

    pub fn settings(&self) -> AppLifeSettings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: AppLifeSettings) {
        self.settings = settings;
    }

    /// The game is in the background now.
    pub fn is_paused(&self) -> bool {
        self.seen.hidden
    }

    /// The game's window or tab has the keyboard now.
    pub fn is_focused(&self) -> bool {
        self.seen.focused
    }

    /// The player is closing the game.
    pub fn is_quitting(&self) -> bool {
        self.seen.quitting
    }

    /// Seconds the game was last away (wall clock): from its last pause
    /// to when it came back; while paused, so far; before any pause,
    /// from when it last ran to its start (0 if never, or if the clock
    /// went back).
    pub fn time_away(&self) -> f64 {
        match (self.seen.hidden, self.paused_at, self.now()) {
            (true, Some(at), Some(now)) => (now - at).max(0.0),
            _ => self.time_away,
        }
    }

    /// The game last ran at `left_at` (seconds since 1970, from its save
    /// folder): until the first pause, [`time_away`](Self::time_away) is
    /// the time since.
    pub fn started_after(&mut self, left_at: f64) {
        if let Some(now) = self.now() {
            self.time_away = (now - left_at).max(0.0);
        }
    }

    /// This frame's state: what changed since the last is queued, in the
    /// order a player meets it (focus goes before the game hides, comes
    /// back after it is shown).
    pub fn observe(&mut self, state: AppState) {
        let was = self.seen;
        self.seen = state;
        if !state.focused && was.focused {
            self.pending.push(AppEvent::FocusChanged(false));
        }
        if state.hidden && !was.hidden {
            self.paused_at = self.now();
            self.pending.push(AppEvent::Paused);
        }
        if !state.hidden && was.hidden {
            let away = match (self.paused_at.take(), self.now()) {
                (Some(at), Some(now)) => (now - at).max(0.0),
                _ => 0.0,
            };
            self.time_away = away;
            self.pending.push(AppEvent::Resumed { away });
        }
        if state.focused && !was.focused {
            self.pending.push(AppEvent::FocusChanged(true));
        }
        if state.quitting && !was.quitting {
            self.pending.push(AppEvent::Quitting);
        }
    }

    /// The events not yet given to the nodes, oldest first.
    pub fn take_events(&mut self) -> Vec<AppEvent> {
        std::mem::take(&mut self.pending)
    }

    /// Whether events wait for the next frame.
    pub fn has_events(&self) -> bool {
        !self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_100() -> Option<f64> {
        Some(100.0)
    }

    fn state(hidden: bool, focused: bool) -> AppState {
        AppState {
            hidden,
            focused,
            quitting: false,
        }
    }

    #[test]
    fn nothing_happens_while_nothing_changes() {
        let mut life = AppLife::new();
        life.observe(AppState::default());
        life.observe(AppState::default());
        assert!(life.take_events().is_empty());
    }

    #[test]
    fn a_tab_switch_loses_focus_then_hides_and_comes_back_the_other_way() {
        let mut life = AppLife::new();
        life.set_clock(at_100);
        life.observe(state(true, false));
        assert_eq!(
            life.take_events(),
            [AppEvent::FocusChanged(false), AppEvent::Paused]
        );
        assert!(life.is_paused() && !life.is_focused());
        life.observe(state(false, true));
        assert_eq!(
            life.take_events(),
            [
                AppEvent::Resumed { away: 0.0 },
                AppEvent::FocusChanged(true)
            ]
        );
    }

    #[test]
    fn quitting_is_said_once() {
        let mut life = AppLife::new();
        let closing = AppState {
            quitting: true,
            ..AppState::default()
        };
        life.observe(closing);
        life.observe(closing);
        assert_eq!(life.take_events(), [AppEvent::Quitting]);
        assert!(life.is_quitting());
    }

    #[test]
    fn time_away_starts_from_the_last_run_and_never_goes_below_zero() {
        let mut life = AppLife::new();
        assert_eq!(life.time_away(), 0.0);
        life.set_clock(at_100);
        life.started_after(40.0);
        assert_eq!(life.time_away(), 60.0);
        // A clock set back is no time at all.
        life.started_after(400.0);
        assert_eq!(life.time_away(), 0.0);
    }

    #[test]
    fn script_names_follow_the_events() {
        let names: Vec<_> = [
            AppEvent::Paused,
            AppEvent::Resumed { away: 1.0 },
            AppEvent::FocusChanged(true),
            AppEvent::Quitting,
        ]
        .map(AppEvent::callback_name)
        .into();
        assert_eq!(
            names,
            ["app_paused", "app_resumed", "app_focus", "app_quit"]
        );
    }
}
