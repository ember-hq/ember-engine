# ADR-139: The wgpu renderer, stage 1

Status: proposed 2026-12-27 (engine v0.4.x; stage 1 of ADR-134, the
first of the stages that make 0.5).
Move this page to the design notes' decisions page when it is accepted.

This page is written in parts, as the stage's pull requests land. Part
one is the renderer, drawing a picture with no window. The window and
input, and then the numbers side by side with the trial of instanced
sprites, add their sections.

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

Whether sprites are better drawn as instances is not decided here: it
is tried against `make perf` once the numbers exist, and this page says
which stayed.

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

## Consequences

- The editor's tools now build wgpu (55 more crates in the lock file).
  The player, the facade and the web build do not. Measured on an
  Apple M-series laptop, a release build of the editor from nothing:
  101 s before, 105 s with wgpu; its binary 21.3 MB before, 25.7 MB
  with (4.3 MB more, a fifth). naga was already built (ADR-138), which
  is why the time barely moves. The window (winit) is still to come
  and is measured with it.
- Every stage-1 drawing feature now exists twice, as ADR-134 said it
  would. `mesh::shapes` is a second copy of macroquad's shape cutting,
  kept in step by the pictures.
- CI draws the wgpu pictures on Linux with Mesa's software Vulkan
  (lavapipe), with no display.
- A game whose art sits on half pixels shows the tie rule above when it
  moves to wgpu: a row of pixels going to the other shape.

## Open

- Instanced sprites or the plain triangle list (the numbers decide).
- The window, input and gamepads (the host crate), and a silent window
  until the sound stage.
