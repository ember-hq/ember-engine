# Tile editing and endless maps

A game can change its tile maps while it runs: dig a hole, build a bridge,
let snow pile up. And with a `ChunkedTileMap` the map has no edge at all:
it is made by code, a piece (a *chunk*) at a time, as the camera moves, and
only what the player changed is saved.

The decision behind it is ADR-120. A small game shows it all:
`crates/ember-player/chunkcheck` (an endless snowy strip made by a short
Luau rule; the left mouse button digs, the right one builds planks).

## Changing cells from a script

Every `TileMap` and `ChunkedTileMap` takes these. A cell is a pair of whole
numbers `x, y` (column, row); a *tile* is its symbol in the tile set
(`"#"`) or its name (`"stone"`); `nil` or `""` is no tile.

```lua
local map = self:get_node("World/Ground")
map:set_cell(4, 10, "stone")        -- one cell; true if it changed
map:erase_cell(4, 10)               -- empty it
map:fill_rect(0, 12, 20, 3, "soil") -- 20 × 3 cells from (0, 12)
print(map:get_cell(4, 11))          -- "s", or nil when empty

for _, c in map:cells_in_rect(0, 0, 10, 10) do
    print(c.x, c.y, c.tile)
end

-- Where the mouse is, in cells, and back.
local x, y = map:world_to_cell(input.pointer_world())
local corner = map:cell_to_world(x, y)  -- the cell's top-left corner
local middle = map:cell_center(x, y)
```

With an **autotile** in the tile set (ADR-079), a changed cell and its four
neighbours take the tile their neighbours call for, so the edges of a dug
hole look right at once.

### Blob tiles (corners too)

An autotile `edges` of **47** symbols instead of 16 is a *blob* set: the
cell looks at its eight neighbours, so an inside corner (ground on both
sides but not on the diagonal) gets its own tile. A corner counts only when
both sides next to it are terrain too, which leaves 47 cases. Their order,
as `index:mask` with the neighbours that are terrain (U up 1, R right 2,
D down 4, L left 8, UR 16, DR 32, DL 64, UL 128):

0:0 —; 1:1 U; 2:2 R; 3:3 U R; 4:4 D; 5:5 U D; 6:6 R D; 7:7 U R D; 8:8 L; 9:9 U L; 10:10 R L; 11:11 U R L; 12:12 D L; 13:13 U D L; 14:14 R D L; 15:15 U R D L; 16:19 U R UR; 17:23 U R D UR; 18:27 U R L UR; 19:31 U R D L UR; 20:38 R D DR; 21:39 U R D DR; 22:46 R D L DR; 23:47 U R D L DR; 24:55 U R D UR DR; 25:63 U R D L UR DR; 26:76 D L DL; 27:77 U D L DL; 28:78 R D L DL; 29:79 U R D L DL; 30:95 U R D L UR DL; 31:110 R D L DR DL; 32:111 U R D L DR DL; 33:127 U R D L UR DR DL; 34:137 U L UL; 35:139 U R L UL; 36:141 U D L UL; 37:143 U R D L UL; 38:155 U R L UR UL; 39:159 U R D L UR UL; 40:175 U R D L DR UL; 41:191 U R D L UR DR UL; 42:205 U D L DL UL; 43:207 U R D L DL UL; 44:223 U R D L UR DL UL; 45:239 U R D L DR DL UL; 46:255 U R D L UR DR DL UL

Index 0 is a lone cell, 46 a cell inside the ground. Variants work as with
16 edges: `variants: [('u', 'v', 250)]` gives a quarter of the full inside
cells the tile `v`, picked by a hash of the cell so the same cell always
gets the same one. An edit re-picks the eight cells around it, over chunk
borders too. In Rust: `Autotile::new(47 symbols)`, `BLOB_MASKS`,
`blob_reduce(mask)`.

```ron
autotile: Some((
    edges: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstu",
    variants: [('u', 'v', 250)],
)),
``` A `TileMap` ignores cells outside it
(`world_to_cell` gives `nil` there).

From Rust: `map.place(x, y, Some('#'))`, `erase_cell`, `fill_rect`,
`cells_in_rect`, `get_cell` (the old `set_cell(col, row, symbol)` is the
raw write the editor's brush uses, with no autotile).

**Only what changed is redone.** A colliding cell that changes re-registers
the collision of its row only, the next physics step. Drawing has nothing
to rebuild: the map draws the cells in view every frame.

## An endless map

Add one with **Add Node › CanvasItem › ChunkedTileMap**, give it a tile
set, a `collision_layer` if bodies should stand on it, and something that
makes its chunks (below). Put it under the same parent as the player and
the camera:

```text
Game (Node2D)                    the script that makes the chunks
├── Sky (ParallaxLayer)
└── World (Node2D)               everything that moves back together
    ├── Ground (ChunkedTileMap)  chunk_size 16, chunk_rows 2, seed 7
    ├── Walker (…)
    └── Camera (Camera2D)        follow ../Walker
```

| Property | Default | What it does |
|---|---|---|
| `chunk_size` | `32` | Cells per side of one chunk. |
| `chunk_rows` | `0` | 0: endless up and down. Otherwise only that many rows of chunks, from row 0 down: a strip that is endless sideways (a side-view world). |
| `load_radius` | `1` | Chunks made around the camera's view, ahead of time. |
| `unload_radius` | `2` | Chunks farther than this from the view are dropped. Keep it bigger than `load_radius`. |
| `chunks_per_frame` | `2` | The most chunks made in one frame ahead of the view. Chunks the view touches are always made at once. |
| `generate_budget_ms` | `2` | The most milliseconds per frame a Rust generator spends ahead of the view. |
| `seed` | `0` | Given to whatever makes the chunks: the same seed, the same world. |
| `rebase_distance` | `16384` | See *Far away* below. 0: never. |
| `edits` | empty | The cells changed since they were made, by chunk. Saved. |
| `cell_size`, `tile_set`, `normal_map`, `modulate`, `collision_layer`, `casts_shadow` | | As on a `TileMap`. |

### Making chunks in Luau

Without a generator, the map asks for each new chunk with the signal
`chunk_needed`. Fill the chunk's cells with `set_cell` or, faster,
`fill_rect`, and only inside its rectangle:

```lua
function ready(self)
    self:connect("World/Ground", "chunk_needed", "make_chunk")
end

function make_chunk(self, cx, cy, x, y, w, h, seed)
    local map = self:get_node("World/Ground")
    for col = x, x + w - 1 do
        -- Rolling hills: math.noise is Luau's own Perlin noise.
        local top = 12 + math.floor(math.noise(col / 24, seed * 0.37) * 8)
        local from = math.max(top, y)
        if from < y + h then
            map:fill_rect(col, from, 1, y + h - from, "stone")
        end
    end
end
```

It must give the same cells every time for the same chunk: a chunk that was
dropped is made again when you come back. The chunk counts as made right
after your handler ran; from then on every change is an edit.

`chunk_dropped(cx, cy)` tells you a chunk went: free the trees or props you
placed on it.

A chunk's solid cells hold rigid bodies up as soon as it is made, and a
cell you dig out lets them fall in (see [rigid bodies](physics.md)). For a
ground from noise, see [procedural generation](procedural-generation.md#on-a-chunkedtilemap).

### Making chunks in Rust (procedural nodes)

```rust
let map = ChunkedTileMap::new(Vec2::splat(16.0), 32).with_generator(
    |req: &ChunkRequest, out: &mut ChunkBuffer<'_>| {
        let r = req.rect; // the chunk's cells; req.chunk, req.seed
        for x in r.x..r.x + r.w {
            out.fill_rect(x, 12, 1, 100, Some('#'));
        }
    },
);
```

Or `map.set_generator(Arc::new(my_node_generator))`: a procedural node does
it from its `ready`. `NoiseGround` is one ready made: ground columns from a
`NoiseLayer`, a tile per depth band. A generator runs on the main thread, one chunk at a
time, within `generate_budget_ms` per frame.

### What is saved

Only edits: the cells a game changed that differ from what was made, per
chunk. Dig a hole and fill it back, and nothing is saved. In the scene file
(and in Luau, `map.edits`) they look like this: chunk `3,0` has cells
`5..7` of row 13 emptied, and a plank at column 2 of row 4.

```text
"edits": Map({"3,0": Array([String("5,13,3="), String("2,4==")])}),
```

To keep a world in a game's save, copy `map.edits` into it, and give it
back to `map.edits` when the save is loaded. A change to a chunk that is not
made yet is kept too, for when it is.

### Far away

Positions are 32-bit numbers: thousands of metres from the start they get
coarse, bodies shake and pixels swim. So when the camera is farther than
`rebase_distance` pixels from the start, the map moves the world back: it
shifts its own first cell by whole chunks, and moves everything beside it
(its parent's other children) back by the same amount. Nothing moves on
screen. Cells keep their numbers, so generators, edits and saves never
notice.

What to know:

- Keep the world under one parent (the `World` above). A `CanvasLayer` UI is
  not moved.
- A script that keeps world positions in its own fields hears
  `origin_shifted(moved)` and adds `moved`. Easier: keep cells, which
  never move.
- `Camera2D` limits are world positions and do not move with it.
- `map:origin_cell()` is the cell at the map's own (0, 0): save it with
  positions, or save cells.

## In the editor

The edit view makes the map's chunks around what it shows: with its
generator when it has one (a Rust one), else empty with the saved edits
(scripts do not run in the edit view). Press Play to see a Luau-made world.
The brush paints `TileMap`s only.

## Limits

- One camera: chunks follow the current camera's view.
- Generators run on the main thread.
- A `chunk_needed` handler that writes outside its chunk writes edits into
  the neighbours.
