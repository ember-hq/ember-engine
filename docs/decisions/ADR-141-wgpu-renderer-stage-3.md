# ADR-141: The wgpu renderer, stage 3

Status: proposed 2026-12-28 (engine v0.4.x; stage 3 of ADR-134:
lights).
Move this page to the design notes' decisions page when it is accepted.

This page was written in parts, as the stage's pull requests landed.
Part one moves what a light is made of into the engine; part two is
lights and shadows on wgpu; part three is relief from normal maps,
which ends the stage.

## Context

After stage 2 (ADR-140) the wgpu renderer draws all a game can ask for
but its lights: `draw_lights`, `draw_unlit` and `draw_normal_map` are
the three methods of the rendering server it still leaves undrawn, and
four of the twenty approved pictures wait for them (the carve check,
the winter night, the web check and the light check).

How a scene is lit was decided for OpenGL and does not change here
(ADR-090 the light map, ADR-101 shadows, ADR-105 their soft edges,
ADR-111 relief, ADR-129 layers the lights leave alone). Stage 3 draws
the same thing with wgpu, held to the same pictures.

## Decision

### What a light is made of is the engine's

Before a light map sees a GPU, a light is geometry: the fall-off
picture, the fan of triangles that reads it, the convex pieces a
shadow is cut into, the wedges of its soft edges, and how a turned
sprite turns its normals. That code sat in the macroquad backend. It
moves to `ember_servers::mesh::lights`, beside the sprites, circles
and shapes that moved for stage 1 (ADR-139), and names no GPU:

- `glow_pixels`: the fall-off picture, 128 pixels a side.
- `light_mesh`: one light as a fan of that picture, each point with
  how strong the light is there.
- `passes`: a colour holds up to 1, so a light of more energy is drawn
  again, at most eight times; the strengths of those draws.
- `shadow_pieces` and `penumbra_points`: a light's shadows and their
  soft edges, placed on the surface.
- `map_pixels` and `map_side`: how many pixels the light map has. Half
  a window's each way (light is soft), one per canvas pixel in a sharp
  picture, every pixel when the scene has relief.
- `normal_basis`: a sprite's turn, for the shader that writes its
  normals.

Both backends call it, so both light a scene from the same triangles;
what is left to a backend is how they are blended into the map. The
OpenGL backend's twenty pictures are the same to the pixel after the
move.

### The light map is a picture of its own, drawn in one pass

`draw_lights` first sends what the frame holds (it is under the
light), then draws the light map: a texture as large as the surface in
units, with `map_pixels` pixels to a unit, read smoothly. One render
pass clears it to the ambient colour with alpha 1 and draws every
light in turn, placed by the camera alone: no node transform, no clip.
The map is then one more picture the frame's list reads, multiplied
over the surface under the clip in force.

The blends are the OpenGL backend's, one for one. A light with nothing
in its way is added by its own alpha. A light that casts shadows uses
the map's alpha (ADR-101), in four steps that stay in the same pass:

1. its shadows' pieces write alpha 0, and no colour;
2. their soft edges multiply the alpha by how far across the wedge a
   pixel is (ADR-105), and write no colour;
3. the light is added by that alpha, which it leaves as it is;
4. the pieces and edges write alpha 1 again, for the next light.

Three looks join the renderer's pipelines for this (`ShadowMask`,
`Penumbra`, `Through`): the plain vertex stage, a fragment stage of a
few lines each, and a write mask (alpha only, or colour only). A light
of more energy than 1 is drawn again for what is left (`passes`).

In a sharp picture the map has the picture's pixels; in a window half
of them each way. Lights under an open layer land on the layer.

### A layer the lights leave alone reads the same map

`draw_unlit` (ADR-129) draws the same map and lays it differently:
what is there is multiplied by the ambient colour over the light, at
most 1, so the `draw_lights` that follows leaves it at the ambient
colour. The ambient colour must reach the shader as the number it is,
not as a byte, so this is a shader of the engine's own in its shader
language, with one parameter, drawn through the path of stage 2's
materials in a multiply blend: the same path as a sprite's flash and
outline, and no new kind of pipeline.

### Held to the same pictures

The web check and the winter night join the pictures wgpu is held to:
eighteen of twenty. Measured on macOS against the OpenGL backend's
approved pictures, counting every pixel that is not the same:

- The winter night at the camera's own zoom (its lantern lit, its sky
  under the darkness): 0 of 57,600.
- The web check (a lamp, a box that casts a shadow): 107, of which 105
  at the box's top and bottom and 2 by one step. A light map has half the picture's pixels, so
  its pixels' centres are the picture's odd units, and the box's edges
  are at 55 and 85: the shadow starts on a centre, which OpenGL gives
  to one side and Metal, Vulkan and Direct3D to the other (ADR-139).
  With the box a quarter unit lower: 4 pixels, one step each.
- The winter night as approved, its camera showing the world at half
  size: every star and every edge of the sky's bands lies on a centre
  (66 pixels of stars; three rows of the sky a few steps off), and the
  pines and the walker are drawn smaller than they are, which leaves
  the choice of texels to the system (198 pixels). 264 pixels are past
  the test's threshold, under the allowance the two OpenGLs already
  have between them for this picture (1.2%).
- An unlit backdrop under the web check's lamp, by hand: 2 pixels, one
  step each.

No picture got an approved one of its own.

### Relief is a picture of normals the lights read

A sprite's normal map is not drawn when it is asked for. It is noted,
and written when the darkness is drawn, into a picture the size of the
surface that keeps the way each pixel faces: cleared to "facing the
viewer" with alpha 0, never smoothed. A light then reads it. Its glow
is drawn by a shader of the engine's own, through stage 2's material
path, which finds each pixel's place from the glow's own coordinates,
reads the normal there, and dims the light by how far the surface
turns away from it (never brighter than a flat surface). Where the
picture's alpha is 0 the light is flat, so a game without normal maps
is lit as before, and so is a frame with none in it: the picture is
not made, and the lights use part two's plain looks.

What is drawn over a normal map must not be lit by the relief under
it. So a sprite, a rectangle and a shape drawn after it are noted too,
as flat spots, and written in their order. A flat spot is noted only
where there is relief to cover, only in the plain blend, never inside a
layer. This is the OpenGL backend's rule (ADR-111), one for one, and
the normals are turned, flipped and mirrored with their sprite by the
same four numbers (`mesh::lights::normal_basis`).

The two shaders are texts in the engine's shader language, as the
unlit one is. Two more blends join the material pipelines for the lit
glow: added, and added through the map's alpha where the light is
shaded. The relief picture reaches a material as a source of the
renderer's own, in place of a picture a game would give.

### A normal map shows only where its sprite does

The sprite drawn just before a normal map, at the same place, is its
mask: the relief is written with the lesser of the two alphas. Writing
this for wgpu showed two mistakes on the OpenGL backend, fixed with it.

- The first sprite with a normal map in a frame had no mask. A sprite
  was remembered only as a flat spot, and a flat spot is noted only
  over relief, so with none yet the sprite was forgotten. A normal map
  saved opaque then lit the floor in its sprite's clear corners as if
  it were the stone: 2,560 pixels of a 96 by 96 stone, by hand. The
  sprite is now kept for the normal map that follows either way.
- A sprite with a normal map drawn after a shape was written flat when
  its mask changed. Changing the mask draws macroquad's queue first,
  and drawing leaves a material with the uniforms of the last draw in
  it, the shape's, where ours were thought to be set already. They are
  set again after it. Of three stones with a shape before the third,
  the third was lit flat: 5,867 of its 9,216 pixels.

No approved picture showed either: the kit's normal maps were saved
with their sprite's alpha, and no check drew a shape between two
sprites with normal maps whose pictures differ, each after one that
had a mask. The light check's normal map is now saved opaque, so its
picture holds the first. The carve check's picture holds the second
now that its first log has a mask (with the first fix alone it changed
by 3,748 pixels), and so does a test of the editor's own, which draws
a shape before or between three stones and wants the same picture.
All twenty OpenGL pictures are the same to the pixel after both fixes.

### All twenty pictures

With relief the wgpu backend draws every approved picture, and the
test's list of the games it could draw is gone. Against the OpenGL
backend's pictures on macOS: the carve check 0 pixels, the light check
2 pixels by one step. By hand, a scene of turned, flipped and mirrored
stones, a half-clear patch and a flat sprite over them, a shadow with
a soft edge across one, a light past full strength and a beam: 0 of
57,600. Three stones with a shape between them, the scene that showed
the second mistake: 0 of 57,600.

Thirteen of the twenty match to the pixel. The seven that do not are
listed with their counts in `picture_approval.rs`; each is the centre
rule of ADR-139, a minified texture, or a single step of rounding.

## Open

- Lights and relief in a wgpu window are drawn by the same code but
  were looked at off screen only.
- The cost of many sprites with normal maps: each distinct one is a
  bind group in the relief pass, and each light with relief one more.
  Not measured; no kit game has more than a few.
- `supports` still says no to texture arrays and instancing, which the
  OpenGL backend does not have either.
