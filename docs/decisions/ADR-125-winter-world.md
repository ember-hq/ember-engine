# ADR-125: A winter world: wind, weather, decals, camera zoom and sky

Status: proposed 2026-12-27 (engine v0.5, round W1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The v0.5 showcase is a snowy side-view lit pixel-art world (640 × 360, 24
pixels a metre): pines that bend in gusts, snow falling in near and far
layers, blizzards that white the world out, frost at the screen's edges
and breath in the cold, footprints that fill in, a camera that comes close
for a chop and pulls back for a tall tree's fall, and clear starry nights.
None of that is particular to one game: wind, weather, marks in the world,
a zooming camera and a sky are what many 2D games want. The game's rules
(how cold the hero is, when it snows) stay in its Luau.

What Ember had: `Particles2D` (pooled, seeded), `ParallaxLayer` (ADR-114),
the pixel camera and screen passes as built-in materials (ADR-112), a
material's parameters filled by the scene, `Darkness2D` and `Light2D`, and
the tree's per-frame state set by a node (the camera's `WorldView`).

Other rounds of v0.5 add rigid bodies, chunked tile maps and procedural
nodes on their own branches; nothing here depends on them, and the wind is
a query they can call.

## Decision

### Wind

1. **A `Wind` is a pure function** of a world point and the tree's clock:
   a steady push along `direction` at `strength` pixels a second, gusts up
   to `gust_strength` times more about every `gust_interval` seconds (a 1D
   value noise, shaped so it is mostly calm), and `turbulence` (2D value
   noise carried along the wind). A gust **rolls** across the world at
   `gust_speed`: a point further down the wind gets it later, so a row of
   trees bends one after the other. All from `seed`: the same scene blows
   the same on every run. Times are wrapped so f32 stays precise for hours.
2. **A `WindZone2D` node** gives the tree its `Wind` each frame
   (`NodeTree::publish_wind`), everywhere or in a box (`size`, fading in
   over `falloff`). The tree **sums** the zones (at most 8). What a zone
   says during a frame is read from the end of that `process` on, so every
   node reads the same wind in a frame whatever its place in the tree. A
   zone that says nothing (paused) keeps its wind while it is in the tree.
3. **One query, four doors**: `NodeTree::wind_at(pos)`,
   `NodeContext::wind_at(pos)`, `DrawContext::wind_at(pos)` and Luau's
   `physics.wind_at(pos)`; `WindField` is the cheap shared snapshot
   (`gust_at` too). The physics integration pushes bodies with
   `tree.wind_at(body_position)`, scaled by its own drag.
4. **Particles opt in**: `Particles2D.wind_factor` (0 by default, so
   nothing changes) carries each particle by that share of the wind where
   it is.
5. **Shaders read it by name**: a material parameter that is a `vec2`
   called `wind`, left unset by the scene, is filled with the wind where
   the node is drawn (for a screen pass, at the middle of the view). The
   built-in `sway` material (a sprite's top bends, by whole pixels per row
   for crisp pixel art, within the 4-pixel shader margin) uses it; any
   project shader can.

### Weather

6. **`Snowfall2D`** draws snow everywhere the camera looks, in 1 to 4
   layers of depth: far flakes small, faint, slow and scrolling behind
   (`far_scroll`, like a far `ParallaxLayer`), near ones big and rushing
   past (`near_scroll`). Each layer's flakes repeat in a square (256 pixels
   for the nearest, a little more for farther ones so the repeats never line
   up) laid over the view: **nothing is kept per flake**, the cost is the
   same anywhere in an endless world and when the camera zooms out (capped
   per layer). One batch of coloured triangles a frame, on whole pixels.
7. **`intensity`** (0 none, about 0.3 light snow, 1 a blizzard) sets how
   many of each square's flakes show, adding or taking them one at a time
   (the last fades), so a change over `blend_seconds` never pops. Storms
   fall and drift faster (`storm_speed`). It can drive a `ScreenEffect`'s
   `amount` (`fog`, `fog_from`, `fog_max`): the whiteout.
8. **Screen passes are built-in materials** (as ADR-112): `whiteout`
   (drifting fog patches, thicker low in the view) and `frost` (ice growing
   in from the edges and corners, crystal lines bent by noise, the middle
   kept clear; `amount` 0 to 1 is for the game's cold). GLSL ES 1.00, hash
   noise without `sin`, as `grain`.
9. **Presets are builders**: `Particles2D::breath()` and
   `Particles2D::snow_puff()` (snow off a branch, a felled tree's powder),
   with their values in the guide for a scene; no new node.

### Marks

10. **`Decals2D`** keeps marks stamped at world points (`stamp(texture,
    pos, rotation)`): footprints, drag lines. In square chunks
    (`chunk_size`) in a sorted map; only the chunks the camera sees are
    drawn; at most `max_stamps` (the oldest goes); `clear_rect` drops a
    chunk of an endless world. They can fade over `fade_seconds`, on a
    clock that runs at `fade_rate` (a game raises it while it snows and
    sets it to 0 when it stops). Up to 64 pictures a layer, loaded by path.
    Marks are runtime state, not saved with the scene (a game that wants
    them saved reads `stamps_in`).

### Camera

11. **`Camera2D.zoom_to(factor, seconds, ease)`** glides `zoom`;
    **`frame(targets, margin, seconds)`** keeps points and nodes (followed
    as they move) in view, zooming out as far as they need but never in
    past `zoom`, blended in and out (`release`).
12. **`whole_zoom`** (off by default): the zoom the view shows is a whole
    number from 1 up, or a whole share (1/2, 1/3) below, rounded so what is
    framed still fits. With `pixel_snap` and the whole-number window scale
    (ADR-112) every art pixel stays one size: a close-up of 8 is 8 canvas
    pixels per art pixel, and an animated zoom steps 1, 2, …, 8. A
    pull-back to 1/2 shows every other art pixel (nearest sampling): sharp
    but thinned; that is the price of keeping the canvas at its size.
    Without `whole_zoom` the zoom is smooth and art pixels are uneven while
    it moves.

### Sky and night

13. **`Sky2D`** fills the view with a gradient that turns through night,
    dawn, day and dusk by `time_of_day` (keys around `sunrise` and
    `sunset`), with seeded stars that twinkle on clear nights (`stars`),
    and gives the hour's **ambient** light. With `darkness` naming a
    `Darkness2D` it sets its colour, so the lit world darkens at night and
    lamps show. The darkness multiplies what is drawn before it, the sky
    included, so the sky divides its colours by the ambient first and shows
    them as given (a star is at most as bright as the ambient lets it).
    `bands` draws the gradient in flat bands for a pixel look.

## Consequences

- A scene without the new nodes draws and runs as before: every approved
  picture is unchanged. `wind_factor` is 0 and `whole_zoom` off by default.
- Three built-in materials more (13): they count against the shader
  pipelines only when a scene uses them.
- The wind costs nothing without a `WindZone2D`. With one, a query is a
  few hashes; snow samples it once a frame at the view's middle.
- Measured on the winter check (320 × 180, Apple silicon): a blizzard
  (snow, whiteout, frost) adds about 0.006 ms of CPU a frame natively (mock
  renderer) and about 0.06 ms of main-thread time a frame on the web; one
  draw batch more.
- Not done here: wind on rigid bodies (the integration branch calls
  `wind_at`), snow piling up on tiles, northern lights, rain, a sun and
  moon that move, decals saved with a scene.

## Rejected

- *Snow as several `Particles2D` under `ParallaxLayer`s:* particles live in
  the world and are spawned at a point; following the camera without end
  means respawning around it, a pool per layer and per zoom, and pops when
  the camera jumps. The stateless repeat is cheaper and endless by
  construction.
- *A wind a node reads by a path to the zone:* every reader would need the
  path, and two zones could not add up. A tree-wide sum is the one query
  physics, particles and shaders all want.
- *Feeding the wind to every material:* a hidden parameter on every draw.
  Only a shader that declares `wind` gets it.
- *Frost and whiteout as new nodes:* ADR-112 already made screen passes
  materials on `ScreenEffect`, stackable by `z`.
- *A zoom that always rounds to whole numbers:* games without pixel art
  want a smooth zoom; it is a switch.
- *Excluding the sky from the darkness:* the darkness is one multiply over
  everything drawn before it; the sky making up for it is local and exact
  where no lamp shines.
