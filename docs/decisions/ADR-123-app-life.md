# ADR-123: The app's life reaches every node, and a hidden game saves before it sleeps

Status: proposed 2026-12-27 (engine v0.5, round H3).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

On a phone a game goes to the background all the time: the home button,
a call, the screen locking. In a browser it is a hidden tab. The system
may then end it without warning, so a game must save when it leaves,
and when it comes back it should know how long it was away (the
saplings of a garden game grow while the player sleeps). Until now an
Ember game knew nothing of this: the web build simply stopped drawing
in a hidden tab, and a desktop window's close button ended the run
without a last frame (only `WindowConfig::confirm_close` games heard
it, ADR-045).

The phone exports come later (H4 to H6), so this round must work, and
be tested, on the desktop and in a browser, with the same names a phone
export will fill in.

## Decision

1. **The backend says, the scene decides.** The runner fills
   `Input::app` (`ember_input::AppState`) every frame: `hidden`,
   `focused`, `quitting`. Default: shown and focused, so tests and tools
   that never set it see nothing happen.
   - **Web:** `ember_platform.js` (plugin version 4) answers
     `ember_platform_app_state()`: hidden is `visibilityState` or the page
     being left (`pagehide`, until `pageshow`), focused is
     `document.hasFocus()`. A hidden tab draws no frames, so when the tab
     hides or the page is left **the plugin runs one frame itself**
     (miniquad's `frame` export, between events, never inside a frame).
     That frame sees the game hidden: scripts save, and the browser may
     then freeze or close the page.
   - **macOS:** AppKit, read each frame: focused while the app is active
     with a key window; hidden while every window is minimised or fully
     covered (`occlusionState`). miniquad's own focus events are not used
     there (it also sends one when the window is moved).
   - **Windows, Linux:** miniquad's focus events (named minimised and
     restored, sent on focus changes). `hidden` is never set: miniquad
     cannot tell a minimised window from an unfocused one.
   - **Quitting:** the runner always holds the close button now
     (`prevent_quit`). With `confirm_close` the game decides, as before;
     without, `quitting` is set for one frame, the loop ends after it,
     and `finalize` runs (it did not before).
2. **Events, in a player's order.** `ember_scene::AppLife`, kept in the
   tree through scene changes, turns changes into `AppEvent`s:
   `FocusChanged(false)`, `Paused`, `Resumed { away }`,
   `FocusChanged(true)`, `Quitting`. Focus goes before the game hides and
   comes back after it is shown. `away` is wall-clock seconds
   (`ember_core::wall`, `SystemTime`, or the page's `Date.now()` on the
   web), never below 0.
3. **Every node hears them**, at the start of the frame after the change,
   paused tree or not, top-down in pass order: `Node::app_event` in Rust,
   and in a script the functions `app_paused(self)`,
   `app_resumed(self, away)`, `app_focus(self, focused)` and
   `app_quit(self)` (`Callback::App`), as `ready` and `process` are
   found by name. No connection to make, and nothing to undo when a node
   goes. A missing function is no error.
4. **Time away survives closing.** The `SceneLoop` writes the wall-clock
   time in the game's own saves (`storage`, key `ember-last-seen`) at
   start, on a pause, on quitting, at the end and every minute while it
   runs; `init` reads it before any `ready`. `app.time_away()` is the
   last absence: from the last pause to the return (so far, while
   paused), and before any pause, from the last run to this start (0 the
   first time). A crash or a killed tab loses at most a minute.
5. **Pause and mute are the project's choice**, both off by default:
   `pause_when_hidden` pauses the tree (only `Always` nodes run) and
   `mute_when_hidden` sets the master volume to 0, after the nodes heard
   `Paused` (a handler may save or play a last sound); both are undone
   before they hear `Resumed`. A tree the game paused itself stays
   paused. The editor's Play passes the events to the game but neither
   pauses nor mutes.
6. **No jump on the way back.** `FrameStepper::resume` makes the frame
   after a hidden spell run with a `dt` of 0 and no physics step, and
   drops the time carried over; the runner calls it when `hidden` goes
   back to false. `MAX_FRAME_DT` (0.25 s) still caps any other long
   frame.
7. **A shake**: `PlatformRequest::Vibrate(ms)`, `app.vibrate(ms)` in
   Luau: `navigator.vibrate` on the web (Android browsers), nothing
   natively until the phone exports.
8. **The editor copies on leaving.** `EditorApp` hears the same events
   from its own window: losing the focus, hiding or quitting writes the
   recovery copies at once if they are behind (ADR-113), instead of at
   the next tick.

## Not decided here

The phone's back button and its on-screen keyboard (planned for H3)
need the phone exports to be tried: they move to H4 and H5. Android and
iOS will fill the same `AppState` from their own pause and resume
callbacks (miniquad already sends them on Android).

## Consequences

A game saves in one place (`app_paused`) and it works for a hidden tab,
a minimised window and, later, a phone. The cost: a `storage` write a
minute (one small file natively, one `localStorage` key on the web), a
few AppKit reads a frame on macOS, and one extra frame on the web when
the tab hides. A game that kept running in a background tab cannot (it
never could: browsers stop drawing). A game's player who sets the clock
back gets no time away, not a negative one; one who sets it forward is
believed.
