# ADR-136: A host, as the engine sees it

Status: proposed 2026-12-27 (engine v0.4.x; the second door of ADR-134,
its step 0b).
Move this page to the design notes' decisions page when it is accepted.

## Context

ADR-135 said what a backend is for the tools that need no window. The
window itself was still macroquad's: its loop held the rules of a frame
(when a game is told of a new size, what the close button does, what
coming back from a hidden tab means), the window's settings were a
macroquad type, and a game, the player and the editor each built a
macroquad renderer by name before opening it.

Two things in that do not survive a second host:

- **The rules of a frame would be written twice**, once for each loop,
  and drift apart. They were also tested by nothing: they lived where
  only a real window runs.
- **The renderer was built before the window.** macroquad lets that
  pass, because its renderer does nothing until the first draw. wgpu
  does not: a device comes from a surface, a surface from a window, and
  on the web the window's first events come before either (ADR-134's
  web spike). A game cannot be handed to such a host ready made.

## Decision

**The engine owns the frame and the window's settings; a host answers a
few questions and opens the window.** In `ember_servers::host`:

- `WindowConfig` and `WindowIcon` are the engine's, as plain data. The
  macroquad crate turns one into its own configuration (`conf_of`) and
  still exports both names.
- `HostWindow` is what the engine asks of an open window, once a frame:
  its size, its safe area, the time since the frame before, the input
  it heard, whether the close button was pressed, and `apply` for what
  the game asked of the system (fullscreen, the clipboard, a cursor, a
  rumble).
- `FrameDriver::frame(host, game)` is one frame, the same under every
  host: a new size and a new safe area are told to the game, the input
  is handed over, the game is stepped and draws, and its requests go to
  the host. The close button and the return from hidden are decided
  here. It owns no loop: a host calls it when a frame is due, from a
  loop of its own or each time the system asks for a frame.
- `Host` opens the window and runs a game in it. The game is **built by
  a closure the host calls once it can draw**, with the renderer to draw
  with: `Host::run(config, |renderer| game)`. `run_fetching` is the same
  for a game whose files come over the network after the window is open
  (the web); `run` is written with it, so a host has one method to
  write.

macroquad is the first host: `impl Host for Macroquad`, the same type
that is a `Backend` for the tools. Its loop is now the driver's frame
plus what is macroquad's own (pacing, the screenshot aid, its gamepads).

**One place names the host, in the facade and in the editor.**

- `ember::host` has the host, its renderer and its audio as three type
  aliases, and `ember::open_window(config, |renderer, audio| game)`. The
  project runner, the examples and the crate's own first example use
  it. A game written this way names no backend, so it is the same code
  when the engine draws with something else.
- `ember_editor::backend` has the same for the editor's own window. A
  test reads every source file of the editor: no other file may name
  macroquad.

**The frame clears itself.** `begin_frame` clears to black in a window
as it did on a picture. macroquad clears its window too, so nothing
changes there today; another backend will not be asked to imitate it.

## What it is not

- **Not a second host.** winit is stage 1. This is the shape it fits.
- **Not audio.** A game is still handed macroquad's audio; `open_window`
  hides the name, and stage 4 replaces what is behind it.
- **Not the end of `run_window`.** `ember::run`, `run_window` and
  `run_window_with` take a game built with `MacroquadRenderer::new()`
  and still work. They cannot outlive macroquad: they are to be marked
  deprecated when 0.5 has a second host, in favour of `open_window`.
- **Not the gamepads and the system calls.** Reading gamepads (gilrs),
  the clipboard, the file dialogs and the downloads folder are in the
  macroquad crate and are not macroquad's. They move to where a second
  host can use them when there is one.

## Consequences

- The rules of a frame have tests with no window: the first frame tells
  the size and the safe area, the close button gives one last frame or
  asks the game, the time spent hidden is not game time, every request
  reaches the host.
- `ember-servers` now depends on `ember-input` (a host hands a game its
  input). `ember-input` depends on `ember-core` only, so the layers stay
  in order; `make gates` knows the new edge.
- For an engine built in Rust: `WindowConfig::to_conf()` is now
  `ember_render_macroquad::conf_of(&config)`, and `run_window_fetching`
  and its `FetchStep::Run(game)` are `Host::run_fetching` with
  `FetchStep::Run(Box::new(|renderer| game))`. Nothing a game made of
  scenes and scripts sees has changed.
