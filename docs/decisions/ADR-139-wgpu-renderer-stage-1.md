# ADR-139: The wgpu renderer, stage 1

Status: proposed 2026-12-27 (engine v0.4.x; stage 1 of ADR-134, the
first of the stages that make 0.5).
Move this page to the design notes' decisions page when it is accepted.

This page was written in parts, as the stage's pull requests landed:
the renderer drawing a picture with no window, then the window and
input, then the numbers side by side and the trial of instanced
sprites.

## Context

ADR-134 decided that Ember draws with wgpu on every system, and that
macroquad stays only while the crossing lasts. Its four doors are shut
(ADR-135 to ADR-138): the tools choose a backend by name, the frame's
rules and the text are the engine's, and a shader has a form wgpu can
read. Stage 1 is the first code that draws.

What stage 1 must show: the demo game and the platformer drawn by wgpu
and passing their pictures, with macroquad untouched and still the
default.

## Decision

### A crate that names wgpu, and only it

`crates/ember-render/wgpu` (`ember-render-wgpu`) implements
`RenderingServer` and `Backend`. `make gates` holds that no other crate
depends on wgpu, and that this one depends only on `ember-servers` and
`ember-core`. The editor's tools reach it as `--backend wgpu`
(ADR-135); nothing else in the workspace knows it is there. A game does
not: the facade and the player still draw with macroquad.

### Placed on the CPU, by the engine's own code

Every draw becomes coloured, textured triangles in surface units. The
code that places them is in `ember_servers::mesh`, shared with the
OpenGL backend where it already had its own (the sprite queue of
ADR-126, the circle fans, the pixel rules of text and clipping) and
written for this stage where macroquad did the work (`mesh::shapes`:
rectangles, lines, polygons, arcs and ellipses, cut as macroquad cuts
them, so a shape covers the same pixels).

The node transform is applied to the points on the CPU. There is no
model matrix on the GPU, so no draw call per matrix: a turned sprite
joins the same run as its neighbours.

### One list for the frame, few draw calls

Draws join one list in the order they were asked. A run with the same
picture, blend and clip is one draw call. Sprites wait in the ADR-126
queue first, as on OpenGL, so sprites of two pictures taking turns
still cost few calls. The frame goes to the GPU in one render pass at
its end (or sooner, when something reads the picture back or changes a
texture that was drawn with).

Four pipelines, one per blend mode, with the blend states and the
fragment formulas of the OpenGL backend, one for one. One shader module
(`draw.wgsl`). A shape reads a white pixel, so shapes and sprites share
the pipeline.

Sprites are corners in that list, four to a sprite, not instances. The
numbers below say why.

### Colours as the numbers they are

The target is `Rgba8Unorm`, not an sRGB format: colours are blended as
OpenGL blends them today. A change of colour space would change every
game's look and is not this stage's to make.

### What it does not draw, it says

`supports()` answers yes for alpha blending and the blend modes, no for
pictures, lights, shadows and a game's shaders. The trait's defaults do
the rest: a node with a material is drawn plainly, a layer is drawn
straight to the frame. Those are stages 2 and 3.

### Pictures with no window

`Wgpu::offscreen` draws to a texture and reads it back. No window, no
display: `Backend::run_hidden` is a plain loop. A machine with no
graphics adapter at all is told so by `ready()`; one with only a
software adapter draws with that.

### The same approved pictures

The wgpu backend is held to OpenGL's approved pictures, for the games
it can draw so far (`WGPU_DRAWS` in `picture_approval.rs`). ADR-134
expected a second set of pictures; so far none is needed. On macOS
(Metal against Apple's OpenGL), with no tolerance at all:

| Picture | Pixels that differ, of 57 600 |
| --- | --- |
| demo-title, demo-walk | 0 |
| platformer-start, platformer-run-jump | 0 |
| empty-start | 0 |
| procgencheck-forest, procgencheck-new-world | 0 |
| chunkcheck-walk, fellcheck-felled, fontcheck-pixel-ui | 0 |
| physicscheck-fall | 12 |
| safecheck-phone | 98 |
| snowcheck-walk | 106 |

The three that differ do so for one reason. An edge that lies exactly
on a pixel's centre belongs to one of the two shapes it parts. OpenGL
counts rows from the bottom and gives the pixel to the shape below the
edge; Metal, Vulkan and Direct3D give it to the shape above. Neither is
wrong, and the renderer does not nudge its triangles to imitate the
other: a nudge large enough to survive the GPU's rounding would move
every sharp texture read with it. `snowcheck-walk` is over the test's
allowance and waits for an approved picture of its own.

The seven other pictures need layers, materials or lights, and are
drawn without them for now.

### The window is a crate of its own

`crates/ember-host/winit` (`ember-host-winit`) is the `Host` (ADR-136)
of the wgpu backend on a desktop: a winit window and the loop that runs
a game in it. It is the only crate that names winit, and it does not
name wgpu: the renderer takes the window as a plain handle
(`WgpuRenderer::in_window`) and hands back a `WindowLink`, through which
the host says the window changed size and may ask for a picture of a
frame. The game owns the renderer, the host owns the window, and that
link is all they share.

- **One frame per redraw.** winit calls back; the game is built on the
  first resume (the window, then the GPU, then the game), and each
  redraw is one `FrameDriver::frame`. The display paces the frames
  (vertical sync).
- **One `Input` a frame.** winit hands events one by one; `Events`
  keeps what is held and what happened since the last frame, and makes
  the snapshot. Keys are told by where they sit on the keyboard, as
  under macroquad. A wheel notch counts what macroquad counted on each
  system, since games scroll by those numbers. A window that loses the
  focus lets go of every key and button: their releases go elsewhere.
- **Gamepads are shared.** The gilrs code moved to `ember-gamepads`,
  used by both hosts: a pad is read one way.
- **One pixel to a unit unless the game asks.** With `high_dpi` off (a
  project's default) macroquad drew a Retina window at its logical
  size. On macOS the wgpu window does the same (the surface is the
  logical size and the system stretches it). Elsewhere a surface must
  have the window's own pixels, so there the game is drawn at the
  window's density.
- **A hidden window waits.** The display paces a window that is seen.
  One that is hidden or minimised is not paced, and on some systems is
  sent no redraw at all, so the loop itself waits 16 ms a turn.
  (As first written the wait never happened on macOS: the redraw
  asked each turn woke the loop at once. Since ADR-143's follow-up
  the redraw is asked only when a frame is due.)
- **Silent, for now.** `ember-editor play <game> --window --backend
  wgpu` plays a game in this window, built as the headless `play`
  builds it. The tools play no sound; a wgpu window with sound waits
  for the sound stage (4), and the clipboard and opened files for the
  editor's (5). `ember-player`, the facade and an exported game still
  open macroquad's window.

### The numbers, and no instances

`ember-editor perf --backend <b>`, seven cases, five runs with each
backend taking turns, the median of each. One laptop (Apple M2 Pro),
which was busy with other work while this was measured: the turns make
the two columns fair to each other, and none of them is a baseline.
Neither backend shows a window here: macroquad's is hidden, wgpu draws
to a picture.

| Case | Frame, macroquad | Frame, wgpu | Work, macroquad | Work, wgpu | Peak memory | Allocated a frame |
|---|---|---|---|---|---|---|
| sprites (4,000 nodes, 302 draw calls) | 4.91 ms | 2.86 ms | 1.48 ms | 1.62 ms | 109 → 35 MB | 107 → 194 kB |
| particles | 3.94 ms | 3.29 ms | 1.12 ms | 1.87 ms | 114 → 40 MB | 355 → 375 kB |
| tilemap | 1.35 ms | 1.68 ms | 0.37 ms | 0.48 ms | 104 → 32 MB | 0 → 11 kB |
| calls (scripts) | 2.61 ms | 3.13 ms | 1.79 ms | 1.98 ms | 155 → 83 MB | 760 → 768 kB |
| the demo game | 1.01 ms | 1.21 ms | 0.05 ms | 0.17 ms | 102 → 30 MB | 5 → 16 kB |
| the platformer | 1.03 ms | 1.17 ms | 0.03 ms | 0.11 ms | 99 → 28 MB | 1 → 12 kB |
| 50,000 sprites | 19.0 ms | 18.7 ms | 16.4 ms | 17.1 ms | 188 → 110 MB | 1025 → 1035 kB |

What they say:

- **Level, as expected.** ADR-134 promised no speed from wgpu, and
  there is none to speak of. At 50,000 sprites the two are within the
  noise, because the time is the scene's draw walk and the sprite
  queue, on the CPU, which both backends share.
- **"Work" is not the same thing in both columns.** wgpu hands the
  frame to the GPU inside `end_frame`, which is counted as work;
  macroquad does it after, in the part counted as the frame only. The
  frame column is the fair one, and it moves both ways by less than a
  millisecond. A frame of ten shapes costs wgpu about 0.2 ms to send.
- **About 70 MB less memory**, in every case. Part of that is the
  window macroquad keeps even when hidden, so it will shrink once wgpu
  has a window in this measure too.
- **wgpu allocates each frame, and those are its own.** It records a
  pass afresh every frame: 32 allocations and about 9 kB for an empty
  frame, more with the draw calls (about 130 kB at 300). None is in
  the renderer's drawing; all are in `end_frame`, inside wgpu. The
  renderer says a clip or a picture again only when it changes, to
  keep that record short. "No allocation in a frame" cannot be a gate
  for this backend as wgpu stands.
- **wgpu's draw calls are counted, macroquad's are guessed.** The
  perf table shows 32 for the particle scene on wgpu and "~1" on
  macroquad. The scene has 32 emitters, every other one glowing, so
  the blend changes 32 times and both backends send 32 calls. wgpu
  counts the calls it makes; under macroquad the number is a guess
  from the sprite batches, which does not see shapes (ADR-124 says
  so). The two columns are not to be compared.

**Sprites stay corners in a triangle list; instances were tried on the
numbers and left.** Timed alone at 50,000 sprites (the ignored test
`many_sprites_cost`), the renderer spends 4.0 ms queueing them and
2.3 ms sending them, of which 1.4 ms is the upload of 5.2 MB (four
corners of 20 bytes and six indices a sprite, 104 bytes). An instance
would be a little over half that, so instancing saves at most about
0.6 ms of a 19 ms frame, 0.15 ms at 10,000 sprites, and nothing a
person could measure at the few hundred sprites a game here has. Its
price: a second pipeline for each blend, sprites and shapes no longer
in one list, and sprites placed by a shader instead of the code the
pictures prove pixel for pixel. If 50,000 sprites ever matter, the
4 ms of queueing and the scene's walk come first, and they are the
engine's, for both backends.

## Consequences

- The editor's tools now build wgpu (55 more crates in the lock file).
  The player, the facade and the web build do not. Measured on an
  Apple M-series laptop, a release build of the editor from nothing:
  101 s before, 105 s with wgpu; its binary 21.3 MB before, 25.7 MB
  with (4.3 MB more, a fifth). naga was already built (ADR-138), which
  is why the time barely moves. With the window (winit, 92 more
  crates in the lock file) the binary is 26.4 MB, 0.7 MB more.
- Every stage-1 drawing feature now exists twice, as ADR-134 said it
  would. `mesh::shapes` is a second copy of macroquad's shape cutting,
  kept in step by the pictures.
- CI draws the wgpu pictures on Linux with Mesa's software Vulkan
  (lavapipe), with no display.
- A game whose art sits on half pixels shows the tie rule above when it
  moves to wgpu: a row of pixels going to the other shape.

## Open

- The window's input is tested as far as the snapshot it makes of
  winit's events. Nobody has yet played a game through it on Windows
  or Linux.
