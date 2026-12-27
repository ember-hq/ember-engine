# ADR-126: Render batching: placed sprites, a sprite queue and a relief pass without flushes

Status: proposed 2026-12-27 (engine v0.5, round Q10).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The first performance numbers (ADR-124, M2 Pro) showed two scenes far
slower than the engine's own work:

- `sprites` (4000 sprites, two textures taking turns every ten, under a
  turning parent): 22.9 ms a frame for 1.1 ms of work.
- `lights` (600 normal-mapped sprites, 12 lights, 4 with shadows):
  41.7 ms natively, nearly all of it *work*, and 270 ms a frame in
  WebKit.

macroquad gathers draws into one GPU draw call until something changes
between two of them: the texture, the model matrix, the material or one
of its uniforms, the render target, the clip. Each draw call then costs
a buffer upload (a Metal blit on a Mac), a pass, a pipeline and its
uniforms. The renderer had no way to say how many it sent, so we added
counters first (`RenderStats`, below) and wrote down the causes before
changing code:

| Case | Draw calls (guess) | Why |
|---|---:|---|
| sprites | ~4400 | 4000 sprites under a model matrix: a turned parent cannot be folded into the camera (ADR-064), so each sprite pushed its own matrix and macroquad started a draw call for each. Plus 399 texture switches. |
| lights | ~2484 | The relief pass (ADR-111) set two uniforms and the `Mask` texture for each of the 600 normal maps, then flushed macroquad's whole queue so that its mask was the one read: 1881 material changes, 599 flushes a frame. Each flush reused the same GPU buffers, so the driver waited for the GPU: GPU time showed up as *work*. |

The pictures had to stay the same, pixel for pixel (`make pictures`).

## Decision

1. **Counters.** `MacroquadRenderer::frame_stats()` gives the last whole
   frame's `RenderStats`: draw requests, sprites (and how many were
   placed, see 2), sprite batches, draws under a model matrix, texture
   switches, material changes, flushes, render target switches, vertices
   built. `draw_calls_guess()` adds the batches and the breaks; text and
   shapes switching textures inside macroquad are not seen, so a UI
   sends more than the guess. `ember-editor perf` writes the guess per
   case (`draw_calls` in the JSON, a *Draw calls* column in the table).
   They cost a few additions a draw and stay on.
2. **Placed sprites.** A sprite under a model matrix keeps only the
   matrix's turn and scale on macroquad's model matrix, which sprites
   under one parent share, and gives its move (the matrix's translation)
   with each vertex, in the vertex's spare `normal` attribute. A new
   material, `Kind::Placed`, is macroquad's own shader with one line
   more, `model[3] = vec4(normal.xy, 0.0, 1.0)`, so the GPU computes
   `Projection * Model * position` from the same numbers as before and
   draws the same pixels. Moving the corners on the CPU instead was
   tried first: about 200 pixels of `perf/sprites` changed (mostly by
   one level, up to 214 at edges), because the GPU's rounding of that
   product cannot be reproduced on the CPU. The effect and material
   sprites (`draw_sprite_fx`, `draw_sprite_material`), other blends and
   layers are drawn as before.
3. **A sprite queue.** Plain-blend sprites wait in a queue until
   anything else is drawn or the state changes (a blend, the camera, a
   clip, a target, a layer, the frame's end, a read-back). Each joins the
   latest batch of its kind (texture and, for placed sprites, the turn)
   unless it overlaps a sprite drawn after that batch; it looks at most
   64 batches back. Two sprites that do not overlap cover no pixel in
   common, so the order between them shows nowhere, and a sprite never
   moves before one it overlaps. The overlap test is exact for the two
   quads (separating axes) with a margin of 0.05 units for the rounding
   between the corners computed here and the GPU's; touching quads count
   as overlapping. Neighbours are found through a grid of 32-unit cells,
   filled only when a sprite looks past the newest batch, so a frame of
   one texture (a TileMap) pays nothing for it. A batch holds its
   texture once. Draw order and pixels are the same; only sprites that
   do not overlap change places.
4. **The relief pass without flushes.** Normal maps set their two
   uniforms only when they change and the `Mask` texture only when it
   changes, and macroquad's queue is drawn only before the mask changes
   while draws that read the old one wait. 600 normal maps of one
   sprite picture are one draw call.
5. **No atlas, no array textures.** In `perf/sprites` the flames
   overlap the stones beside them, so their order matters and the
   queue keeps about 300 batches. An atlas would make them one draw
   call, but sampling from an atlas changes texture coordinates and
   filtering at edges: not the same pixels. Not done.

## Consequences

M2 Pro, release, median of 3 runs of 300 frames (ADR-124):

| Case | Mean frame before | after | Work before | after | Draw calls before | after |
|---|---:|---:|---:|---:|---:|---:|
| sprites | 22.9 ms | 3.9 ms | 1.11 ms | 1.2 ms | ~4400 | ~302 |
| lights | 41.7 ms | 1.2 ms | 40.8 ms | 0.5 ms | ~2484 | ~89 |

WebKit (`make perf-web`, 60 frames): `lights` 270.7 ms to 16.7 ms (the
browser's 60 Hz floor), `sprites` 24.7 ms to 16.7 ms (work 16.7 to
3.9 ms). The other cases did not move beyond noise.

The renderer is no longer a thin shim: sprites are drawn late, at the
next other draw. Code that reaches macroquad directly between two
`RenderingServer` calls (the editor draws its own UI through the same
renderer, not around it) must go through `begin_draw`, which draws the
queue first; a new drawing method must call it, and a new state change
(pipeline, model matrix, target) must draw the queue before it.

A game whose sprites overlap in texture order (a dense crowd of mixed
pictures) still pays a draw call per run; a sheet or atlas the game
makes itself is the way out, as with any batching renderer. Rotated
normal-mapped sprites still write their normals with one draw call
each (their model matrix); none of the stress scenes has them.

The web numbers come from headless browsers whose screenshots are taken
at a moment that depends on their frame clock, so pixel sameness is
checked natively: `make pictures` (8 pictures, 0 pixels differ), and
old and new builds rendering every game folder at three frames each,
plus a scratch scene mixing turned, flipped, outlined, material, Add and
Multiply sprites, shapes, labels, normal maps, lights and shadows under
a turning parent: no pixel differs.
