# ADR-140: The wgpu renderer, stage 2

Status: proposed 2026-12-28 (engine v0.4.x; stage 2 of ADR-134:
targets and materials).
Move this page to the design notes' decisions page when it is accepted.

This page is written in parts, as the stage's pull requests land. Part
one is the picture off screen and its sharp pixels; part two is layers,
screen effects and the built-in shaders; part three is a game's own
shaders, which ends the stage.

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

## Part two: layers, screen effects and the built-in shaders

### A shader is the engine's WGSL under the renderer's vertex stage

The engine already writes any shader out as WGSL with no GPU, with the
layout of its one uniform block (ADR-138). The renderer makes a
*program* of it the first time it is drawn with: that fragment stage
(entry `main`, reading `ember_uv` and `ember_color`) under the
renderer's own vertex stage, which hands it exactly those two. A
program is kept for each (shader, read as a picture or as the screen,
way it is laid, format drawn on). The ways it is laid are the four
blend modes and "in its place" for a screen effect, with the blend
states of the OpenGL backend one for one.

What wgpu itself says of a program is caught (an error scope) and told
as a warning; the draw is then plain, as on OpenGL. A test makes all
thirteen built-in shaders each way (130 programs) so a shader the
engine's check lets through and wgpu refuses is found there.

### A draw through a shader

Such a draw is one draw call with a look of its own, never gathered
with another. What it tells the shader is one block of bytes, written
at the offsets the engine's layout gives: the box drawn (`ember_bounds`),
one pixel and the box's size (`ember_texel`), the clock and whether the
picture is premultiplied (`ember_info`), then its parameters. A
picture parameter's block entry is its size; the picture itself is
bound after the one drawn, in order (ADR-138's bindings). A picture
that is gone reads white with size zero, so the shader leaves it out.

All the blocks of one pass sit end to end in one buffer, each on the
alignment the GPU asks for, and each draw's group points at its own
with an offset. The group (the block, the pictures, how each is read)
is made for the pass. That is one small object per shaded draw per
frame: nothing for the few a game has today (four swaying trees, two
screen effects), and the first thing to keep between frames if a game
ever shades hundreds of sprites. It has not been measured.

### A layer is a third place draws land

`begin_layer` sends what is under it, then draws land on a clear
texture of the surface's size until `end_layer` lays it down through
the material. Layers nest four deep, as on OpenGL, each depth with a
texture kept from frame to frame. In a picture the layer is the
picture's size and read sharp; on the frame it is read smoothly.

- On a layer the plain blend adds alpha up as "over" does (a look of
  its own, `LayerAlpha`), so the layer's alpha is right when it is laid
  down and the shader is told the colour is premultiplied.
- The quad laid down reaches `MARGIN` pixels past the layer's box, so
  an outline or a glow has room.
- A layer left open at the end of a frame is dropped, not shown.

### A screen effect reads a copy

wgpu will not read a texture in the pass that draws on it. So
`draw_screen_material` sends the list, copies what draws have landed
on so far (the frame, the picture or the layer) to a texture of the
same size and format, and draws the area through the shader reading
the copy, in place, alpha and all. OpenGL does the same with its
"grab the screen". A window gives its picture when the system lets it
be copied; if not, the effect is left out.

### Rows are stored top first

On OpenGL a target's rows are stored bottom first, so that backend
hands layers and screen effects a box and a pixel step with the y
turned over. wgpu stores them top first: the box is the area as it is
and one pixel down is `+1 / height`. A shader sees the same `UV`,
`LOCAL` and `PIXEL_SIZE` on both; the test for it draws an outline and
checks that the line is where "down" says.

### Held to the same pictures

- `parallaxcheck-drive` and `wintercheck-snow` (four swaying sprites):
  0 pixels differ from OpenGL's approved pictures.
- `wintercheck-blizzard` (swaying sprites, the whiteout and frost
  effects): 2 pixels of 57,600 differ, within the test's allowance.
  Drawn with one effect at a time: one is on the slanted edge of a
  snow streak where two streaks overlap (three steps of 255), the
  other is one rounding step that shows only with both effects on.
- By hand, for the shaders no approved picture covers on wgpu yet: the
  pass check (grade with its colour table, dither, grain, edges,
  palette swap) is the same on both backends, 0 pixels; a copy of the
  web check with water, outline, flash, dissolve and the old-screen
  effect, in all four blend modes and without its lights, differs on 5
  pixels by one step.
- The carve check has no layer and no shader, only lights: without its
  two light nodes both backends draw it the same, 0 pixels. It and
  `wintercheck-night` wait for stage 3 with the light check.

Sixteen pictures now.

## Part three: a game's own shaders

A game's `.eshader` goes the way a built-in one does: the same WGSL
from the engine, the same program for each way it is read and laid,
the same block of values. Two things are its own.

- **Its mistakes are told when it is loaded, by the engine.**
  `create_shader` runs the engine's check (ADR-138: naga, with no GPU)
  and answers with the first error at the file's own line. That check
  says the same on every system, which a driver's compiler never did.
  The OpenGL backend compiles on the GPU at that point; wgpu makes the
  program at the first draw, and if wgpu then refuses what the check
  let through, it is a warning and the draw is plain.
- **Forgotten, it is drawn plainly.** `destroy_shader` drops the code
  and its programs; a draw already in the frame keeps the program it
  holds.

`supports(RenderFeature::CustomShaders)` is yes.

### A sprite's flash and outline go the same way

`draw_sprite_fx` (the flash and the outline every sprite can have) was
a shader of the OpenGL backend's own. On wgpu it is the same code
written as an engine shader, kept with the game's under an id no game
is given, and drawn like any material with one texture pixel of room
for the line. It keeps OpenGL's rule: in a blend other than the plain
one the sprite is drawn as it is. A copy of the web check with three
such sprites (painted, lined, both with a turn, a flip and half clear)
is the same on both backends but for the 2 pixels above.

### Held to the same pictures

The one game with a shader of its own, the web check, also has a lamp
with shadows, so `webcheck-looks` cannot match until stage 3. Without
its two light nodes, with its own tint shader, the water and the
old-screen effect, both backends draw it the same but for 2 pixels of
57,600, one step each. A pixel test draws a shader written in the test
(a colour, a bool and a second picture as parameters) on the screen
and on a sprite, forgets it, and reads a mistake's line.

## Consequences

- `supports(RenderFeature::Pictures)` is yes on wgpu. A sharp-pixel
  game is drawn sharp in a wgpu window at any size.
- A draw call's pipeline is chosen by a look, not a blend mode: a
  blend, opaque, the layer's blend, or a material's own.
- Sprite materials, layer materials and screen effects draw on wgpu,
  with a built-in shader or one of the game's own.
- One more approved picture to keep, for one backend.
- `ember-render-wgpu` asks `ember-servers` for its `naga` feature, as
  the editor does.

## Open

- The pictures that wait for lights (stage 3): the light check, the
  carve check, `wintercheck-night` and `webcheck-looks`. Every other
  approved picture is drawn by wgpu.
- Keeping a shaded draw's group between frames, if a game needs it.
