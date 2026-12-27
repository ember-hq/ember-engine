# ADR-120: Tile edits from code, and an endless map made in chunks

Status: proposed 2026-12-27 (engine v0.5, round T1).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The v0.5 demo game is a side-view lumberjack game in the Terraria genre: an
endless snowy forest made by code as you walk left or right, where the
player digs soil, stone and snow, snow piles up and paths are cut. What
Ember had:

- `TileMap` (ADR-053) keeps one symbol per cell in a flat grid and saves
  its cells as one text per row (`rows`). Rust could set a cell, but Luau
  could not, and nothing kept autotiles (ADR-079) right around a cell a
  game changed.
- The physics world rebuilt and compared the whole map's colliding runs
  (ADR-070) every physics step: fine for a screen, not for a world.
- Nothing made a map larger than it was written, or dropped parts of it.
- `f32` positions lose precision far from the origin, and an endless walk
  goes far.

Saves already write only what differs (ADR-092). Shadows come from the
faces of colliding cells (ADR-101, ADR-105), normal maps from a second
picture laid out as the tile set (ADR-111).

## Decision

1. **Game edits on `TileMap`.** `place(x, y, symbol)`, `erase_cell`,
   `fill_rect`, `cells_in_rect` and `get_cell` take `i64` cells (outside
   the map: nothing). After a write, with an autotile in the set, the cell
   and its four neighbours that are terrain take the tile their
   neighbours call for (`fill_rect`: the rectangle and a ring around it).
   The old `set_cell(col, row, symbol)` stays the raw write the editor's
   brush and `paint_terrain` use. Luau gets the same on both tile maps:
   `set_cell(x, y, tile)`, `get_cell`, `erase_cell`, `fill_rect`,
   `cells_in_rect`, `world_to_cell`, `cell_to_world`, `cell_center`. A
   `tile` is a symbol (`"#"`) or a tile's name (`"stone"`); `nil` or `""`
   is none.
2. **The grid stays, the file format stays.** The cells were already a
   grid in memory; `rows` is only how they are saved, so old scenes load
   and save byte for byte (the lossless tests did not change). The grid
   now counts revisions: every change of a cell bumps the map's revision
   and its row's; adding or dropping rows (and a new tile set) bumps its
   *layout*.
3. **Only changed rows are rebuilt.** Tile collision moves to
   `tile_collision.rs` (`physics_world.rs` only calls it, so the physics
   rewrite, round P1, can change there without touching tiles). Per map it
   keeps each row's server handles and the revision it saw. A step does
   nothing when the map's revision did not move; otherwise it re-registers
   the rows whose revision moved and drops rows the map no longer has.
   Everything is rebuilt only when the map moved, its layer or cell size
   changed, or its layout moved. Drawing has nothing to rebuild: it already
   draws only the cells in view each frame (v0.4 Q1), so an edit shows the
   next frame.
4. **`ChunkedTileMap`, a node of its own** (Add Node › CanvasItem), not a
   mode of `TileMap`. They share their cell edits, autotile picking,
   shadow faces and collision (in `tile_grid.rs` and `tile_collision.rs`),
   but not their model: a `TileMap` is a finite grid written by hand, with
   `rows`, a size and an editor brush; an endless map has no size, no rows
   to save, cells left of and above `(0, 0)`, an origin that moves, chunks
   that come and go, a generator and edits. One node with both would make
   every property and method say which half it means. The endless map's
   properties are `cell_size`, `tile_set`, `normal_map`, `modulate`,
   `collision_layer`, `casts_shadow` as on a `TileMap`, plus
   `chunk_size` (32), `chunk_rows` (0: endless up and down; n: only chunk
   rows `0..n`, endless sideways), `load_radius` (1), `unload_radius` (2),
   `chunks_per_frame` (2), `generate_budget_ms` (2), `seed`,
   `rebase_distance` (16384 px) and `edits`.
5. **Chunks follow the view.** Each frame (`process`) the map takes the
   camera's view (the four corners of the canvas through the world view)
   into its own space. Chunks farther than `unload_radius` chunks from the
   view are dropped (`chunk_dropped`). Of the missing chunks within
   `load_radius`, those the view touches are made at once (a hole on
   screen is worse than a slow frame); the others nearest first, at most
   `chunks_per_frame` and `generate_budget_ms` a frame. The gap between
   the two radii keeps a chunk at the edge from being made and dropped
   again and again. At most 24 chunks per axis are wanted (a view zoomed
   far out).
6. **The generator interface** (for the procedural nodes of round G1):

   ```rust
   pub trait ChunkGenerator: Send + Sync {
       fn generate(&self, request: &ChunkRequest, out: &mut ChunkBuffer<'_>);
   }
   pub struct ChunkRequest { pub chunk: (i32, i32), pub rect: CellRect, pub seed: i64 }
   // ChunkBuffer: get(x, y), set(x, y, Option<char>), fill_rect(x, y, w, h, Option<char>),
   // rect(); map cell coordinates, writes outside the chunk ignored, every cell starts empty.
   ```

   `map.set_generator(Arc<dyn ChunkGenerator>)` (or `with_generator`, any
   `Fn(&ChunkRequest, &mut ChunkBuffer)`). It runs on the main thread, one
   chunk at a time, inside the frame budget, and must give the same cells
   for the same request: a dropped chunk is made again, and only edits are
   saved. A procedural node finds its map (a path property) and sets
   itself as the generator in `ready`. Without a generator the map emits
   `ChunkNeeded` (scripts: `chunk_needed(chunk_x, chunk_y, x, y, w, h,
   seed)`) at the end of the pass, and the handlers fill the chunk with
   `set_cell` / `fill_rect` inside its rectangle. The chunk is finished
   right after its handlers ran.
7. **What was made, and edits.** When a chunk is finished the map keeps a
   copy of what was made (autotile picks included: the chunk and the ring
   of cells around it are picked, and a pick in a neighbour chunk counts
   as made too). A later write is an *edit* when the cell differs from
   that copy, and stops being one when it is put back. Edits are kept per
   chunk, also for dropped chunks, and laid over the chunk when it is made
   again. A write to a chunk not held is kept as an edit for when it is
   made. Saved as the `edits` property, empty by default (so not written,
   ADR-092): `{ "cx,cy": ["col,row,count=symbol", …] }`, runs along a row
   of the chunk, `count` left out when 1, nothing after `=` for an emptied
   cell. Luau reads and writes the same value (`map.edits`), which is how
   a game puts its world in a save. Setting `edits` (or `seed`, or
   `chunk_size`) makes every held chunk again.
8. **Collision and light over chunk borders.** A row of runs is built
   across every chunk held in its band, and runs that meet at a border are
   merged, so a body slides from chunk to chunk without catching. Shadow
   faces are found over the light's whole reach with the cells of every
   chunk held; cells of chunks not held are open. A chunk made or dropped
   bumps the rows of its band; a band with no chunk left loses its rows.
9. **Far from the origin: moving the world back** (*origin rebasing*). An
   `f32` has 24 bits of mantissa, so the step between two positions near
   `x` is about `x / 8 388 608`: 0.002 px at 16 384 px (680 m at 24 px a
   metre), 0.03 px at 262 144 px (11 km), 0.25 px at 2 million (87 km),
   2 px at 16.7 million. Contacts and pixel snapping fail long before that
   (the physics' touch distance is 0.0001 px). When the view's centre is
   farther than `rebase_distance` from the map's parent origin, the map
   moves its *origin cell* by whole chunks toward the view and moves every
   sibling (the other children of its parent) back by the same distance,
   so nothing moves on screen. Every node hears `Node::origin_shifted`
   (a `Camera2D` moves its glide, world-space `Particles2D` their dots),
   the tree's world view moves, and `OriginShifted` is emitted (scripts:
   `origin_shifted(moved)`). Cells keep their whole `i64` numbers, so
   generators, edits and saves never see the shift. With the default, no
   position near the camera is ever over about 16 900 px.
10. **Editor.** `ChunkedTileMap` has an icon, an Add Node summary and an
    inspector like any node (all properties are plain values; `edits` shows
    as text, as a `TileMap`'s `rows` do). The edit view makes chunks around what it shows, with the
    map's generator if it has one, else empty with the saved edits; it runs
    no scripts and the scene is not changed (it saves byte for byte). The
    brush paints `TileMap` only.

## Consequences

- Scenes without a `ChunkedTileMap` change in one way: tile collision is
  registered row by row (the same shapes, other handle order), and a map
  whose cells do not change costs nothing per step.
- Put the world under one parent (`World`: the map, the player, the
  camera, props): only the map's siblings are moved back. A UI under a
  `CanvasLayer` is not touched. A rotated map rebases along its own axes.
- A script that keeps world positions in its own fields must add the
  `moved` of `origin_shifted`; better, keep cells (`world_to_cell`), which
  never move. `Camera2D` limits are world positions and are not moved.
  Luau `vector`s are `f32` too: keep big coordinates as numbers (`f64`).
- A save of an endless world should store cells, not positions, or the
  map's `origin_cell()` with the positions.
- A `chunk_needed` handler that writes outside its chunk writes edits into
  the neighbours. The frame budget cannot time Luau handlers (they run at
  the end of the pass); `chunks_per_frame` limits them.
- Generation is on the main thread. Measured on an Apple-silicon Mac in a
  debug build: a Rust generator made 8 × 8 chunks in at most 0.09 ms a
  frame while walking 100 chunks (`chunked_tiles.rs`); the chunk check's
  Luau rule (16 × 16 chunks, `math.noise`, `fill_rect` per column) kept the
  99th percentile of whole frames at 0.5 ms (`ember-player/tests/chunkcheck.rs`).
- Not done here: threads for generators, chunks around more than the one
  camera (a second player, a far machine that must keep working), painting
  an endless map in the editor, saving edits outside the scene by
  themselves (a game copies `map.edits` into its save).

## Rejected

- *An endless mode on `TileMap`:* see 4; the two models share code, not
  properties.
- *Storing edits as whole chunks:* a dug tunnel would save 1024 cells per
  chunk it crosses; runs of cells are a few bytes, and a chunk put back as
  it was is not saved at all.
- *Chunk-local coordinates only (no rebasing):* the map's cells would stay
  precise, but the player, the camera and the bodies would still sit at
  huge `f32` positions; physics and pixel snapping would break first.
- *Moving every node in the tree:* a `CanvasLayer`'s UI and nodes not in
  the world would jump; the world's parent is the natural boundary.
- *`f64` positions in the engine:* every node, server and backend would
  change, and the GPU draws in `f32` anyway.
- *Rebuilding a dirty rectangle of collision instead of rows:* runs are
  horizontal, so a row is the unit a run lives in; a dug cell rebuilds a
  few runs of one row.
- *Generating on a thread now:* the scene's nodes and Luau are not `Send`;
  the generator trait is `Send + Sync` so a later round can.
