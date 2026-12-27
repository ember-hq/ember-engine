# ADR-127: A snow layer on a tile map

Status: proposed 2026-12-27 (engine v0.5, round W2).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The v0.5 demo is a side-view lumberjack game in an endless snowy forest
(ADR-120, ADR-121). Snow is part of the play: it lies on the ground, the
player leaves footprints, digs it away, it piles up, it falls. Ember had:

- tile maps, finite (`TileMap`) and endless (`ChunkedTileMap`), whose cells
  a game changes, with collision rebuilt row by row (ADR-120);
- `procgen` noise from a world seed (ADR-121);
- snow only as tiles: a 16 px cell is far too coarse for a footprint, and
  a tile cannot be half full.

What was needed: a thin, smooth layer whose depth changes by fractions of
a pixel, lying on whatever the map's top is, following the map as it is
made, dug and dropped, that bodies stand on, saved as the player changed
it, cheap enough to change every frame (snowfall, a walker's steps).

## Decision

1. **A node of its own, `SurfaceLayer2D`** (Add Node › CanvasItem), beside
   a `TileMap` or `ChunkedTileMap` (`map`, a path; empty: the first map
   beside it). Snow is its default look; colours make it sand or mud. It
   is not part of the map: the map stays made of tiles, and a game without
   snow pays nothing. It copies the map's transform each frame, so it
   follows origin rebasing (ADR-120 §9) with no work of its own.
2. **Columns of depth, in ticks.** The layer keeps one depth per narrow
   *column* (`column_width`, 2 px; a cell is split into whole columns).
   Depths are whole *ticks* of 1/8 px (`u16`), so every change is exact,
   adding then digging the same amount gives back the same snow, and the
   same frames make the same snow on every machine. 1/8 px is below what a
   pixel-snapped screen shows; `u16` ticks reach 8191 px (`max_depth` is
   capped at 4096).
3. **Loose and packed.** A column holds loose ticks over packed ticks.
   Digging takes from the top (loose first), `add` and snowfall add loose,
   `press` turns loose into fewer packed ticks (`press_keep` of it stays:
   the surface goes down without snow being removed). Packed snow is drawn
   under the loose snow in `pressed_color`, so prints read at a glance.
4. **Chunks that match the map's.** Layer chunk `cx` is held while the map
   holds a finished chunk in column `cx` (for a plain `TileMap`: virtual
   32-cell chunks). A chunk's starting depth (its *base*) comes from
   `source`: `Noise` (seeded `procgen` noise, `base_depth ± depth_noise`,
   stream `stream`, seed from the scene's `WorldSeed` and the map's own
   `seed`), or `Script` (a Rust `SurfaceGenerator`, else a Luau
   `surface_needed(chunk, first_column, columns, seed)` handler that calls
   `set_depth`). A layer chunk waits until the map's chunks under it are
   finished, so it never sees a half-made column.
5. **Sparse edits, saved.** Per column, what differs from the base: loose
   ticks as a signed difference, packed ticks as they are. Kept for dropped
   chunks and laid over the chunk when it is made again. Saved as `edits`,
   empty by default (not written, ADR-092): `{ "cx": ["col[,count]=dloose[/packed]"] }`
   in ticks, runs of equal columns merged. Luau reads and writes it
   (`layer.edits`) for a game's own save, as with a map's `edits`.
6. **Resting on the map.** Each tile column remembers the row its snow
   rests on. When the map changes: the cell under it dug away, the snow
   falls to the next solid cell below; a cell put right on top of it lifts
   it; a cell put higher with air under it (a roof, a bridge) leaves it
   where it is. Snow over a column with no ground held is ignored.
7. **Repose.** After `dig`, `add`, `set_depth` (outside a base handler)
   and a re-flow, a column
   stands at most `repose` px (3) above a neighbour on the same ground
   height; the extra loose snow slides down to them, conserving the snow,
   within 24 columns each side. `press` does not slide: a footprint keeps
   its walls.
8. **Collision through `tile_collision.rs`.** The layer is a `TileCollider`
   like the maps: one collision "row" per layer chunk, boxes from the
   surface down to the tile it rests on, equal neighbours merged, on the
   map's `collision_layer` (`collides` turns it off). A changed chunk
   bumps its row and its two neighbours (the ramp below crosses borders),
   so only they are rebuilt. The physics world (`rigid_world.rs`) builds
   the layer through `as_collider` like a map, so rigid bodies rest on it.
   - `sink` (0 to 1): the share of loose snow a body sinks into. Packed
     snow is firm.
   - `collision_slope` (0.5): the surface bodies stand on never rises
     faster than this, in pixels per pixel, so a footprint's 2 px step or
     a dug edge becomes a ramp. The physics pushes a box out along its
     shortest axis, so a box walker climbs a 1 px step only above about
     60 px/s; with the ramp and a circle (or capsule) for the feet it
     climbs at any speed. The guide says so.
9. **Drawing.** Per chunk, one mesh: the fill (`color` fading to
   `shade_color` at the ground; packed snow in `pressed_color`) and a top
   edge (`edge_width`, `top_color`, darkened toward `pressed_color` where
   the loose snow is thinner than the edge). Meshes are cached per chunk
   and rebuilt only when that chunk changed; only chunks in view are
   drawn. The layer is lit flat: no normals.
10. **The weather hook.** `fall(amount)` adds `amount` px of loose snow to
    every held column (fractions under a tick are carried to the next
    call), and `fall_rate` does it each frame. A weather node (W1's
    `Snowfall2D`, a script) calls `layer:fall(rate * dt)` or `add(x, …)`
    where its flakes land; the layer does not know about it. Wired
    later in the round: `Snowfall2D.surface` names a layer and feeds it
    `surface_rate × intensity²` px a second through `fall_drifted`,
    which biases each column by `1 ± drift × wind × slope` (wind at the
    chunk's middle over 60 px/s, surface slope over ±8 px, both capped
    at 1), with a hash of the column and the call for the share of a
    tick: drifts on the lee side, deterministic, no state per column.
11. **Changes are announced once a frame.** `surface_changed(chunk,
    from_x, to_x)` per changed chunk, at the end of the frame, with the
    changed span in world x (`SurfaceChanged` in Rust).
12. **Editor.** An icon, an Add Node summary and an inspector like any
    node. The edit view lays the layer over the map's chunks (the base and
    saved edits; no scripts run) and the scene saves byte for byte.

## Consequences

- Measured on an Apple-silicon Mac, debug build: the snow check
  (`ember-player/snowcheck`: 16-cell chunks, 2 px columns, a walker
  pressing prints, snowfall, mouse digging) keeps the 99th percentile of
  whole frames between 2 and 4 ms (`ember-player/tests/snowcheck.rs`).
- Snowfall writes every held column, so after it a whole held world is
  edits. `fall` with many held chunks costs one pass over their columns;
  `edits` grows with the snow that fell. A game that wants snowfall not to
  be saved clears or rewrites `edits` before saving.
- A body on loose snow with `sink` sinks the same share everywhere; there
  is no slow sinking over time.
- Not done here: snow on walls or under overhangs (the layer is one depth
  per column, lying on the top), wind drifts (a script can `add` on one
  side), normals for lights, melting, the brush painting snow in the
  editor.

## Rejected

- *Snow as tiles or quarter tiles:* far too coarse for a footprint, and
  each change would be an autotile pass.
- *A heightfield of floats:* adding and digging the same amount would
  drift, and saves and replays would differ between machines.
- *One collision box per column:* a 2 px column gives 8 boxes a cell;
  merged runs and the ramp give a few per chunk, and a walker does not
  catch on 1/8 px differences.
- *Rebuilding the whole layer's collision on each change:* snowfall and
  footprints change it every frame; per-chunk rows keep it to what moved.
- *Depending on W1's snowfall and decal nodes:* the layer is useful
  without them, and rounds W1 and W2 are built side by side; `fall` and
  `add` are the seam.
