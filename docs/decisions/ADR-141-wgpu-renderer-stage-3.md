# ADR-141: The wgpu renderer, stage 3

Status: proposed 2026-12-28 (engine v0.4.x; stage 3 of ADR-134:
lights).
Move this page to the design notes' decisions page when it is accepted.

This page is written in parts, as the stage's pull requests land. Part
one moves what a light is made of into the engine; part two is lights
and shadows on wgpu; part three is relief from normal maps, which ends
the stage.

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

## Open

- Parts two and three.
