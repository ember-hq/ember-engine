# ADR-140: The wgpu renderer, stage 2

Status: proposed 2026-12-28 (engine v0.4.x; stage 2 of ADR-134:
targets and materials).
Move this page to the design notes' decisions page when it is accepted.

This page is written in parts, as the stage's pull requests land. Part
one is the picture off screen and its sharp pixels. Layers and screen
passes with the built-in shaders, then a game's own shaders, add their
sections.

## Context

After stage 1 (ADR-139) the wgpu renderer draws sprites, shapes and
text on one surface, the frame. Three things a game can ask for still
answered "not here": a picture off screen (`RenderFeature::Pictures`,
the sharp canvas of pixel art), layers and screen passes shaded by a
material, and a game's own shaders. Stage 2 is those three, in that
order, each held to the pictures the OpenGL backend already has
approved.

## Decision

### A picture is a second place draws can land

Between `begin_picture` and `end_picture` draws land on the game's
canvas, a texture of the size asked, one pixel to a unit. The renderer
keeps what it kept for the frame: one list, a run with the same
picture, look and clip is one draw call. A change of place sends the
list first:

- `begin_picture` sends what the frame holds so far (it is under the
  picture), then sets the frame's size, scale, clear colour, clip and
  camera aside. The picture starts with no clip and the plain camera.
- `end_picture` sends the picture's list to the canvas and puts the
  frame's own back.
- A picture left open at the end of a frame is closed there.

Pictures do not nest, and a picture is not read while draws land on
it: `draw_picture` inside one draws nothing. wgpu refuses a texture
that is drawn on and read in the same pass, and the trait never
promised it.

Those sends are passes, not draw calls. The perf table's draw calls
stay the batches (ADR-139), and a sharp-pixel game shows two passes
more a frame than a plain one, which the table does not count.

### Shown whole, with the rule the OpenGL backend has

`draw_picture` lays the canvas over a rectangle of the frame with no
blend and alpha 1 (the fragment entry `opaque`), which is what the
OpenGL backend's "opaque" material does. A draw call has a *look*
where it had a blend: one of the four blend modes, or opaque.

When the size shown is a whole number of times the canvas, or smaller
than it, the canvas is read as it is, nearest pixel. Otherwise it is
first grown by the next whole number onto a second texture, each pixel
a sharp square, and that one is read smoothly (linear) down to the
size shown. The rule that says which (`grow_by`, never past 4096
pixels) moved from the macroquad backend to
`ember_servers::mesh::place`, so both backends ask the same function.

### What follows the frame and what follows the picture

In a picture, as on OpenGL:

- a rounded rect's edge has no fade (a picture's pixels are sharp);
- text is placed on the picture's pixels;
- text is still rasterized for the *window's* density, and
  `pixel_density` still answers the window's. A game on a dense screen
  measures and draws text the same in and out of the canvas.

### Held to the same pictures

`fontcheck-pixel-ui`, the one check that is nothing but a sharp canvas,
went through the plain path in stage 1 and now goes through the
picture: 0 pixels differ from the approved one, as before. The grow
path has no approved picture (the tools draw at a whole number of
times the canvas), so it was compared by hand: a copy of that game set
to fit its window, drawn at 800 × 450, 700 × 400 and 1100 × 620 by both
backends. The pictures are the same byte for byte. A wgpu window
showing the canvas matches the OpenGL picture too.

### `snowcheck-walk` has a picture of its own

The snow check drew in stage 1 already, 106 pixels away from the
approved picture: the tops of its snow columns sit exactly on pixel
centres all along the ground, and the two graphics APIs give such a
row to opposite sides (ADR-139's tie rule). That is over the test's
allowance, and widening the allowance for one game would hide a real
difference in it later. So it has the first picture in
`tests/approved/wgpu/`, the folder ADR-135 set aside, and joins the
list wgpu must draw. Thirteen pictures now.

## Consequences

- `supports(RenderFeature::Pictures)` is yes on wgpu. A sharp-pixel
  game is drawn sharp in a wgpu window at any size.
- A draw call's pipeline is chosen by a look, not a blend mode: the
  place where layers and materials add theirs.
- One more approved picture to keep, for one backend.

## Open

- Layers and screen passes with the thirteen built-in shaders.
- A game's own shaders.
- The pictures that wait for those: the parallax, carve and three
  winter checks, and the web check. The light check waits for stage 3.
