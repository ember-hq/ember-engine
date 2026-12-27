# ADR-129: Polish for the demo game (round P1)

Status: proposed 2026-12-27 (engine v0.5, round P1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The demo game, "Let's Make Some Firewood", found six rough edges after
round E1 (ADR-128): snow drawn as steps, a capsule that catches on
footprints, lights that tint far parallax layers, a slow and streaky
ground normal map at night, carving that is a frame late or forgets what
a piece is, and hinges that jump when a script changes their motor. It
also asked for blob tiles and one-way platforms. Each fix had to be
general, opt-in where it changes what is drawn, and keep the approved
pictures.

## Decision

1. **Smooth snow tops (opt-in).** `SurfaceLayer2D.smooth_top` draws each
   column's top as a slope to its neighbours (a 1-2-1 average with
   neighbours of the same rest, so cliffs and holes stay sharp). The
   mesh of a chunk is redrawn when a neighbour chunk changes too. Off by
   default: old scenes draw as before.
2. **Smooth snow collision (opt-in).** `SurfaceLayer2D.smooth_collision`
   gives each row of columns sloped pieces, from column centre to column
   centre, merged where collinear. The kinematic world gets a new shape,
   `Shape::Ramp { half_size, drop, joined }` (a box with its top corners
   lowered; SAT contact that never pushes out through a joined side, and
   a Cyrus–Beck ray). The rigid world gets the same pieces as convex
   polygons. A capsule or circle walker glides over 1–2 px steps at 20 to
   60 px/s; a wall of snow still stops it.
3. **Layers kept from the lights.** `ParallaxLayer.lit` and
   `CanvasLayer.lit` (default on). The tree finds the last unlit item
   drawn before the first `Darkness2D` and calls the new
   `RenderingServer::draw_unlit(ambient, lights, shadows)` right after it
   (a no-op by default). The macroquad renderer draws a light map and
   multiplies by `ambient / light`, a new material kind `Unlit`
   (materials array 13 → 14). So what is drawn before that point ends up
   lit by the ambient only: the sky keeps its exact night colour and no
   lamp halo shows on the mountains.
4. **Tile normal maps at night.** Measured on the current engine (M2 Pro,
   release, the game's night view with the ground's normal map on and
   off): 3.84 ms against 3.77 ms a frame, so +0.07 ms. A chunked map with
   six lights in a scratch scene: 1.56 ms against 0.97 ms. The 20 ms the
   game noted came from before round Q10 (a flush per normal map). The
   faint lines between tiles are the game's art: `ground_n.png` was made
   over the whole sheet, so a full tile has bevel normals on the columns
   next to empty sheet cells (red 156 to 196 on columns 13–15 of a full
   tile); a flat normal map draws the ground exactly like none. The
   engine fix that the check did find: filled rectangles and triangle
   meshes (snow, shapes) drawn over a normal-mapped tile took the tile's
   bumps; they now write a flat spot into the relief picture, as sprites
   do. Text, lines and circles still take the relief (documented).
5. **Carving.** A `CarvableSprite` loads its pixels inside the Luau call
   that needs them (`area`, `count_solid`, `pixel_solid`, the cuts), so
   a sprite made or given a texture this frame is never empty. A piece
   split off keeps the `texture`, `normal_map` and `carved_mask` names
   (marked loaded: it keeps its own cut pixels) and the node's groups; a
   body copied for a piece keeps the body's groups. The engine has no
   per-node meta store, so there is nothing else to copy.
6. **Joints change in place.** `RigidServer::set_joint_kind` (default
   `false`) changes a joint's limits, motor or springiness and wakes its
   bodies; the scene uses it when only those changed. A hinge's angle
   keeps counting from where it started. The fell check sets
   `max_motor_torque` every frame, so its hinge used to be remade every
   frame; it now keeps one joint and its felled log ends a little
   elsewhere (its approved picture is updated: 0.255 % of pixels).
7. **Blob autotiles.** An autotile with 47 `edges` is a blob set: masks
   take the corners (up-right 16, down-right 32, down-left 64, up-left
   128), a corner counts only with both its sides, and the 47 cases come
   in `BLOB_MASKS` order (ascending). An edit re-picks the 8 cells
   around it. Hash variants work as before. 16 edges are unchanged.
8. **One-way platforms.** A tile with `one_way: true` or a
   `CollisionShape2D` with `one_way_collision` stops a `KinematicBody2D`
   only when the contact is a floor (normal within `floor_max_angle` of
   up) and no deeper than the body came down in that sub-step plus half a
   pixel. One-way tiles get their own runs. Rigid bodies take them as
   solid.

## Consequences

- Every new visual is opt-in; the 20 approved pictures match at 0 px
  except `fellcheck-felled`, which changed because the hinge bug it
  relied on is fixed.
- `RenderingServer` and `RigidServer` each gained a method with a default
  body, so other back ends keep compiling and behave as before.
- Not done: dropping down through a one-way platform (a game can turn
  the shape's `disabled` on for a moment), one-way for rigid bodies, an
  editor grid for the 47 blob slots (the `.etileset` takes them), and a
  tool that builds per-tile normal maps.
