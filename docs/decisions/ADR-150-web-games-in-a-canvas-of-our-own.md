# ADR-150: The web's window is our own canvas host

Status: proposed 2026-12-29 (engine v0.5; stage 7 of ADR-134, with
ADR-149 for the sound).
Move this page to the design notes' decisions page when it is accepted.

## Context

The desktop left macroquad (ADR-145, ADR-146). The web's page is what
keeps it in the engine: its loader, its canvas, its events and its GL.
`WgpuRenderer::on_canvas` draws in a page with WebGPU or WebGL2. Something
has to give it a canvas, call it at the browser's frames and tell the
game what the player did.

winit runs in a page too, and the desktop uses it. But it knows nothing
of a paste, a dropped file, the clipboard, the safe area, a screen's
orientation or the last moment before a page is left, which
`ember_platform.js` gives a game today. They would still be ours to
write, beside winit's own 217 KB.

## Decision

### `ember-host-web`

A small host over web-sys, built for wasm32 only but for its rules: what
an event means (`input`) is plain code, tested on the desktop. The
frame's rules stay the engine's (`FrameDriver`, ADR-136).

`ember-host-web` and `ember-audio-web` are the only crates that may
depend on web-sys, js-sys and wasm-bindgen (`xtask check-layers`). The
crates below them get what a page has through hooks, set before `main`.

### What stays as it was

- The canvas is `#glcanvas`, sized by the page's style. With `high_dpi`
  off a pixel is a unit and the browser stretches the picture.
- The first finger plays the left mouse button. macroquad did this by
  itself, and menus hear only the mouse.
- What a browser refuses outside a click or a key waits for the next one.
- A page that hides or is left runs one last frame, so the game saves
  (ADR-123).
- `?ember_insets=47,0,34,0` tries a safe area on a desktop.

### What changes

- The canvas's size is asked for at each frame, not heard of. A page
  dragged to a screen with other pixels changes them without an event.
- Letting go of Cmd lets go of the keys pressed with it: a Mac's browser
  never says they came up, and they stayed held.
- A mouse button let go outside the canvas is let go.
- A cancelled finger lets go of the mouse button it played.
- The game's files are fetched all at once.
- A panic is written to the console before the module stops.
- Where nothing can be drawn, the canvas gets an `emberfailed` event
  with the reason, and the page says so in its own words.
- `?ember_gpu=webgl` keeps a browser off WebGPU, to see what the others
  draw.

### A feature chooses, for now

`ember` has two features for the web: `macroquad`, on by default, and
`wgpu-web`. They are alternatives: macroquad's imports cannot be in a page
made by wasm-bindgen. Both go when macroquad does, with the older
`run_window` names, which are behind the first.

## Consequences

- A web build needs the `wasm-bindgen` tool, at the lock file's exact
  version.
- The page must be served and load a module: opening it from a file did
  not work before either.
- `read_back` gives nothing on WebGPU, where a page cannot wait for the
  GPU. Only the editor's tools use it, and they are not in a page.
- A lost WebGL context or GPU device still ends the picture.
