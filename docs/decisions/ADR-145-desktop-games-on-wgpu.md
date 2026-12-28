# ADR-145: Desktop games draw with wgpu, and the shorter way to one backend

Status: proposed 2026-12-28 (engine v0.5; stage 5 of ADR-134, its
second piece after ADR-143).
Move this page to the design notes' decisions page when it is accepted.

## Context

Stages 1 to 4 of ADR-134 gave the wgpu backend everything a game draws
and plays, and ADR-143 gave its window what the system owes a game. It
was still a tool's choice (`--backend wgpu`): `ember-player`, exported
games and every game that calls `open_window` opened macroquad's window.

## Decision

### The window is chosen by target

`ember::host::Window` is winit's window drawn with wgpu on the desktop,
and macroquad's on the web. Nothing else changes for a game that opens
its window with `open_window` (ADR-136), or that has no Rust at all: the
player and the desktop exports follow without a line of their own.

### The older names keep macroquad's window, for now

`run`, `run_window`, `run_window_with` and `MacroquadRenderer` date from
before `open_window`. A game that uses them makes its renderer first and
opens the window after. A wgpu renderer cannot be made that way: it is
made for a window that is there. So these names were not turned into
other names for the wgpu window. They are deprecated, still open
macroquad's window on the desktop, and go when macroquad does. Moving
off them is one call: `open_window(config, |renderer, audio| …)`.

### `EMBER_FRAME_STATS` is the engine's

The counter moved from macroquad's loop to `ember_servers::host`, and
both windows use it. On wgpu the wait for the display happens while the
frame is drawn, when the renderer asks the window for its next picture:
the renderer times that wait and it is not counted as the game's work.

### The order of what is left

ADR-134 put phones before the web. Phones have no macroquad build to
replace, so nothing about them keeps macroquad in the engine; the web
does. The order is now:

1. The editor on wgpu, then the tools and CI (the rest of stage 5).
   **0.5 is released there.**
2. The web on wgpu. Its groundwork starts beside the editor's move, as
   the two share no code.
3. macroquad removed, with the older names above.
4. Phones.

The editor and the tools do not get a macroquad window to fall back on:
keeping both would be work thrown away at step 3. Macroquad's pictures
stay in the tests until the web has moved.

## Consequences

- A desktop game needs Metal, Vulkan, Direct3D 12 or OpenGL ES 3 from
  its system. A machine that only had old OpenGL is no longer served.
- With no window to open, the program says why and ends with exit code
  1, where macroquad ended it by itself.
- A desktop build still links macroquad, for the older names only, until
  step 3.
