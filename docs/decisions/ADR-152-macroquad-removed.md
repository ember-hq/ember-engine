# ADR-152: macroquad is gone

Status: proposed 2026-12-29 (stage 8 of ADR-134, step 10 of the web's plan).
Move this page to the design notes' decisions page when it is accepted.

## Context

Since ADR-145 and ADR-146 the desktop's games, the editor and the tools
draw with wgpu; since ADR-151 the web does too. macroquad was left in
three places: the web player behind `--macroquad`, the `run_window` names
deprecated in 0.5.0, and `--backend macroquad` in the tools, whose
pictures were the reference wgpu was held to.

ADR-134 let it go once the web's test games pass the browser matrix on
wgpu in Chromium, Firefox and WebKit, within the bounds of stage 7. They
do.

## Decision

- The crates `ember-render-macroquad` and `ember-audio-macroquad` are
  deleted, with the older page, its scripts, the options that made it,
  and the linker's `--allow-undefined`, which only its loader needed: a
  function missing from a web build is an error of the build again.
- `ember` has no backend feature. `ember::open_window` is the one way to
  open a window. `run`, `run_window`, `run_window_with` and
  `MacroquadRenderer` go, in the release after the one that deprecated
  them.
- The tools draw with `wgpu` or not at all (`headless`).
- wgpu's pictures, drawn on macOS, are the only approved ones. Of the
  twenty, thirteen were already macroquad's to the pixel; the reasons for
  the others are in ADR-139 to ADR-141.
- What only macroquad used goes with it: the GLSL ES 1.00 form of a
  shader, three counters of `RenderStats`, its performance baseline. A
  `.eshader` file is still written in GLSL ES 1.00.
- The macroquad gate goes. `check-layers` already gives wgpu, winit, cpal
  and web-sys one owner each (`OWNED`, `BROWSER`).

## Consequences

- One renderer to keep right, and one set of pictures. A new drawing
  feature is done once.
- Fifteen fewer outside crates. A Linux machine needs neither X11's nor
  OpenGL's development packages to build a game.
- **There is no older player to go back to.** What was not tried on wgpu
  before this: Safari itself, and phones. A fault found there is mended
  in our host or our renderer, or a game stays on 0.5.0.
- A game built in Rust that opens its window with the older names, calls
  macroquad itself, or has a page of its own has to change when it moves
  to this version. One pinned to an older tag builds as before.
- Whether WebGL 2 is kept beside WebGPU stays open, as ADR-134 left it.
