# ADR-119: Carvable sprites, cut pixel by pixel

Status: proposed 2026-12-27 (engine v0.5, round C1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The next showcase is a side-view lumberjack game: an axe bites a trunk
from either side, a felling notch and a back cut leave a hinge, and a saw
cuts a log into rounds. The felling study puts a close-up pine at about
58 pixels wide, so a stroke takes a few pixels and the hinge is a few
pixel columns. That needs a sprite whose picture, outline and collision
follow cuts made while the game runs, and that falls apart in pieces
when a cut goes all the way through.

The physics bench (round P0) ported a carving prototype and measured
it. It ignored holes, and its pieces were not checked against the
pixels. Round P1 builds the engine's own rigid bodies at the same time
as this round, so the collision side must not depend on P1's code.

## Decision

1. **The geometry is pure and lives in `ember_core::carve`.** No new
   crate: a crate would add a workspace entry and a layer that P1, T1
   and G1 all edit at the same time, for about 2,000 lines with no
   dependency of their own. The module has no engine types:
   * `Mask`: one byte per pixel, solid or clear, made from a picture's
     alpha (`alpha_threshold`, 0.5 by default).
   * Cuts sample pixel centres: `carve_circle`, `carve_polygon`,
     `carve_line` (a capsule: a saw kerf), `carve_wedge` (two rays from
     an apex out to the edge, under 180°: a felling notch) and
     `bite(point, direction, depth, width)` (walks the ray in half-pixel
     steps to the first solid pixel, then cuts a V `width` wide and
     `depth` deep, its base a pixel outside the surface). Each returns a
     `Carved`: the pixels taken and the rectangle they were in.
   * `components(Connectivity)`: run-based union-find, largest first.
     **Four** neighbours by default: pixels that touch only at a corner
     are apart, so a thin diagonal cut goes through. **Eight** keeps them
     together. It is a property of the node.
   * Outlines are traced on pixel corners (outer loops counter-clockwise
     in a y-down frame, positive shoelace area; holes the other way). At a
     corner where two solid pixels touch diagonally the trace turns toward
     the solid side, which matches four-neighbour components.
   * `simplify`: Ramer–Douglas–Peucker on whole corners (0.75 px by
     default), then collinear points are dropped.
   * Holes are bridged into their outer loop, the polygon is cut into
     triangles by ear clipping with exact integer tests, the triangles are
     improved by Delaunay flips (an exact `i128` in-circle test), and
     Hertel–Mehlhorn merges them into **convex pieces of at most 8
     vertices** (longest diagonals first). If a simplified loop cannot be
     cut it is tried again unsimplified, then covered with rectangles;
     the count of such fallbacks is kept (0 in 60 random carving rounds).
   * Slivers are dropped: a piece under 0.5 px² or thinner than 0.25 px
     (area over longest edge). The pieces miss 0.07% of the solid pixels
     over the random test (87 of 133,337), all along slanted edges.
   * `Pieces::to_metres(origin, metres_per_pixel, flip_y)` is the pixels
     to metres hook. It keeps the winding positive in either frame.
   * Deterministic: integer geometry, no hashing order, no time.
2. **`CarvableSprite`** is a `CanvasItem` node in `ember-scene`. It owns a
   copy of its picture, normal map and mask, and its own textures (freed
   with the node; a copy of the node shares nothing). A cut clears the
   pixels in both pictures (the normal map's alpha is its coverage,
   ADR-111), and at the end of the frame the node sends only the
   changed rectangle with the new `RenderingServer::update_texture`
   (macroquad `update_part`; a renderer without it gets a whole new
   texture). Shapes are rebuilt once per frame however many cuts it had.
3. **World positions in Luau, picture pixels for sizes.** Script calls
   take world positions (turned through the node's inverse global
   transform), and widths, radii and depths in picture pixels.
   `pixel_solid` and `count_solid` take picture pixels from the top-left;
   `to_pixel` converts. The Rust methods take node-local positions.
   A script's cut touches the node, so the picture, the shapes and any
   split follow in the same frame, before drawing.
4. **Splits keep the largest piece.** With `splits` on, when a frame's
   cuts leave more than one component, the node keeps the largest and
   each other piece of at least `min_piece_area` pixels (6) becomes a new
   `CarvableSprite` beside it (same parent, same transform, a cropped
   picture, named `Name_1`, `Name_2`, …). Smaller crumbs are cleared.
   `carved(removed)` is emitted for the pixels cut, then
   `split(pieces)` with the new nodes, deferred to the end of the pass so
   a handler can use them. With `splits` off only crumbs are cleared.
5. **Saved scenes keep the setup, not the cuts.** The carved mask is
   runtime state. `carved_mask` is an optional PNG the size of the
   texture whose clear pixels start cut: a log already notched, a level's
   damaged wall. Cuts made while the game runs are not written to the
   scene. A game that saves cuts writes its own file (a later round may
   add `save_mask`).
6. **Collision today: an exact rectangle cover.** The engine's physics
   has boxes and circles only. Under a `StaticBody2D`, `KinematicBody2D`
   or `Area2D`, a carvable registers `Mask::rects()`: non-overlapping
   rectangles that cover the solid pixels exactly, scaled with the node
   and not rotated (like every shape there). They are re-sent when the
   mask changes. A kinematic body's own boxes do not block its
   `move_and_slide`.
7. **Integration point for rigid bodies (P1).** The node implements
   `ConvexShapeSource`: `convex_shapes()` gives the pieces in the node's
   space in metres (y down; `to_metres` flips for a y-up world) and
   `shapes_version()` changes whenever they do. A `RigidBody2D` with a
   carvable child reads it after the frame's cuts and, when the version
   moved, calls `replace_shapes` on its body. On a split, each new piece
   should get its own `RigidBody2D`: a clone of the body with the same
   pose, linear and angular velocity, its mass from the piece's area.
   Today the pieces are spawned as siblings of the carvable, so under a
   body they stay part of it until P1 does that.

   *Wave 3 note (2026-12-27): built.* The rigid world reads
   `convex_shapes()` when `shapes_version()` moves and turns the metres
   back into the sprite's pixels with the node's own `pixels_per_metre`,
   then into the body's pixels, so the project's pixels per metre alone
   sets the scale (the node's value only matters to other Rust users).
   A carvable child replaces the body's `CollisionShape2D` children.
   Before each rigid step, a `RigidBody2D` holding two or more carvables
   (after a split) is cut into bodies: each extra carvable moves under a
   copy of the body (pose, velocities, material, layers, awake), named
   `Body_1`, `Body_2`… A body with a set `mass` shares it by area; with
   `mass` 0 each piece's mass comes from its area × `density` as before.

## Timings

`cargo run --release -p ember-core --example carve_bench` (native: M2 Pro;
web: the same code built for wasm32 and run in Node 22). Mean / worst
milliseconds per frame. "Split test" is the component search; "pieces" is
the outline, simplification and convex pieces of the whole sprite. A cut
itself takes 1 to 2 µs.

| Scene | Native split test | Native pieces | Web split test | Web pieces |
|---|---|---|---|---|
| A: trunk 40×200, 15 cuts | 0.009 / 0.013 | 0.11 / 0.82 | 0.007 / 0.008 | 0.047 / 0.049 |
| B: close-up pine 58×400, 70 bites (90 pieces) | 0.021 / 0.035 | 0.26 / 0.42 | 0.022 / 0.075 | 0.23 / 0.62 |
| C: ground 512×256, 60 holes (293 pieces) | 0.084 / 0.18 | 1.15 / 2.04 | 0.073 / 0.30 | 1.12 / 5.68 |

A tree or a log costs well under a millisecond a frame on both. A whole
destructible level the size of scene C should rebuild only the parts a
cut touched (by tiles), which this round does not do.

## Consequences

* Games get axes, saws and holes with no physics change, and the same
  node gives P1 its convex shapes.
* Collision with today's boxes is exact on the pixels but follows a
  rotated sprite badly: rotated carvables collide well only with P1.
* A big carvable rebuilt every frame of cutting costs about a
  millisecond (scene C); splitting it in tiles is left for later.
