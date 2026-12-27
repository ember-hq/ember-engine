# Procedural generation: worlds made from a seed

Ember can make a world from one number, the **seed**: hills, patches of dry
ground, trees placed by species, rocks and bushes. The same seed always makes
the same world, on every machine, native or web, so players can share a seed
and a save only needs the seed plus what changed. Any stretch of the world can
be made alone, so an endless world is made chunk by chunk as the player walks,
and the chunks meet without seams.

The decision behind it is ADR-121. A small game shows it all:
`crates/ember-player/procgencheck`, a snowy forest you walk through with the
arrow keys, with a new world on N.

## A first scene

```text
Forest (Node2D)                 a script: forest.luau
├── WorldSeed                   seed 2026
├── Camera (Camera2D)
├── Open (NoiseLayer)           stream "open", feature_size 260: where birches like it
├── Hills (NoiseLayer)          stream "hills", offset 118, amplitude 34, preview Ground, follow_camera
├── Trees (Scatter2D)           stream "trees", ground "../Hills", follow_camera
│   ├── Pine (ScatterKind)      radius 18, relief 1..: crests
│   ├── Birch (ScatterKind)     radius 14, mask "../../Open" 0..1: open ground
│   └── Oak (ScatterKind)       radius 24, relief ..-1: sheltered hollows
└── Ground cover (Scatter2D)    stream "cover": rocks and bushes
```

Add them with **Add Node**: `WorldSeed` and `ScatterKind` are under Node,
`NoiseLayer` and `Scatter2D` under Node2D.

## The seed

A `WorldSeed` holds one whole number from 0 to 4294967295. Every
`NoiseLayer` and `Scatter2D` in the scene draws from it. Each one also has a
`stream` name: two layers with different names never look alike, and adding a
new layer never changes the old ones.

```lua
local world = self:get_node("WorldSeed")
world.seed = math.random(0, 4294967295)  -- a new game: a new world
label.text = "seed " .. world:code()      -- "3F7K-Q2M": short, to show and share
world:set_text(typed)                     -- a code, a number, or any word
```

## NoiseLayer: smooth random values

A `NoiseLayer` gives a smooth value at any `x` (1D: hills along a side
view) or `(x, y)` (2D: patches, veins, fog). The value is
`offset + amplitude × noise`, the noise between -1 and 1.

| Property | |
|---|---|
| `kind` | Gradient (Perlin-style, the usual choice) or Value (softer, blobbier) |
| `feature_size` | the size of the biggest bumps, in pixels |
| `octaves`, `lacunarity`, `gain` | finer detail on top: how many layers, how much finer (2), how much weaker (0.5) |
| `ridged` | folds the noise into sharp crests: ridges, ravines, veins |
| `warp` | twists it with another noise, in pixels (about half the feature size) |
| `amplitude`, `offset` | how far up and down, and where the middle is |
| `flats`, `flat_blend` | stretches held level, each `(centre x, half width)`: a cabin's spot |

**Tune it by eye** with `preview`: Line draws the 1D values, Ground fills
below the line (the procgen check's snow is just this), Field draws the 2D
values as cells from `low_color` to `color`. The preview draws in the node's
own space from (0, 0): leave the node at (0, 0) to see it where the world uses
it. `follow_camera` makes it cover the view, endlessly, while the game runs.

From a script: `hills:sample(x)`, `hills:sample2(x, y)`. In a loop (a
chunk's cells), take the noise once: `local n = hills:noise()`, then
`n:sample(x)` is faster.

## Scatter2D and ScatterKind: things placed by rules

A `Scatter2D` places points so that no two are closer than their kind's
`radius` (blue noise: even, but not a grid). Its `ScatterKind` children say
what may stand where. A spot keeps the kinds whose ranges it fits, and picks
one by `weight`. Each range is `(min, max)`:

| Rule | |
|---|---|
| `height` | the ground's y there (down is positive) |
| `slope` | how steep: 0 flat, 1 is 45° |
| `relief` | how much higher than the ground `relief_reach` pixels each side: above 0 a crest, below 0 a hollow |
| `depth` | how far below the ground (Area scatters: stones in the soil) |
| `mask`, `mask_range` | a `NoiseLayer` whose value must fall in the range |
| `age`, `age_bias` | the ages drawn: bias 1 even, 2 or more mostly young (a natural forest) |

`mode` Line places along x on its `ground` (a `NoiseLayer`'s 1D values);
Area places anywhere in a box. `keep_out` lists x ranges with nothing (the
cabin). The preview draws each kind's `marker` (Dot, Tree taller with age,
Rock) over `region`, or around the camera with `follow_camera`.

Typical gaps are 1.5 to 2 times the radius; raise `tries` (up to 16) to
pack them closer.

## Tuning in the editor

You do not need to press Play to tune a world. In the edit view:

- Every `NoiseLayer` preview and `Scatter2D` uses the scene's `WorldSeed`.
  Trees stand on their ground with their markers, older trees taller. With
  `follow_camera` on, they fill the part of the world you look at as you pan
  and zoom; without it, `preview_size` or `region` from the node's (0, 0).
  What you see is what the game shows for the same view.
- Drag a number's label in the inspector (`octaves`, `feature_size`, a
  kind's `radius`, a rule's range) and the hills and trees follow while you
  drag. Only what reads the changed value is made again.
- A selected `NoiseLayer` shows a small picture of itself in the inspector,
  under **Noise**: its line, or its 2D field in greys when `preview` is
  Field.
- A selected `WorldSeed` shows its code under **Seed code**. **Copy** puts
  the code on the clipboard to share; **New seed** makes a new random world
  (Ctrl+Z brings the old one back); type a code, a number or any word in the
  field and press Enter or **Use** for that world.
- Turn on a scatter's `preview_rules` to see why trees are where they are:
  under the ground, a band in each kind's colour shows where its rules and
  mask allow it, and keep-out ranges are tinted red. Area scatters tint
  cells instead.

Zoomed very far out, the previews cover the middle of the view only, so the
editor stays quick.

## Endless worlds: one chunk at a time

Every piece is a pure function of the seed and world coordinates, so a chunk
needs nothing else. Ask a scatter for each new stretch as it comes into view:

```lua
local CHUNK = 512
local made = {}

function process(self, dt)
    local cx = math.floor(camera.position.x / CHUNK)
    for c = cx - 1, cx + 1 do
        if not made[c] then
            made[c] = {}
            for _, p in trees:points(c * CHUNK, (c + 1) * CHUNK) do
                local node = tree.spawn("scenes/" .. p.name .. ".escene")
                node.position = vec2(p.x, p.y)
                table.insert(made[c], node)
            end
        end
    end
    -- free the chunks far away: made[c] for c < cx - 2 or c > cx + 2
end
```

Two stretches that meet give exactly the points of the stretch they make, so
the chunks join without seams. Each point has an `id` (a string) that stays
the same: save the ids of felled trees, and skip them when the chunk is made
again.

### Filling a chunk of tiles

A chunk generator turns world coordinates into cells. With 16-pixel cells:

```lua
local seed = 2026
local hills = procgen.noise(seed, "hills", { scale = 160, octaves = 4, amplitude = 34, offset = 118 })
local soil = procgen.noise(seed, "soil", { scale = 90, amplitude = 2, offset = 4 })

-- What is at cell (cx, cy): air, snow, soil or stone.
local function cell(cx, cy)
    local x, y = cx * 16 + 8, cy * 16 + 8
    local ground = hills:sample(x)
    local snow = procgen.cover(hills, x, 12, 0.8, 0.5)  -- deep on flats, blown to the lee side
    if y < ground - snow then return nil end
    if y < ground then return "snow" end
    if y < ground + soil:sample(x) * 16 then return "soil" end
    return "stone"
end
```

### On a ChunkedTileMap

A `ChunkedTileMap` (see the tile editing guide) asks for each chunk with
`chunk_needed`; answer from the noise, column by column, and place the
scatter's points that fall on the chunk's cells:

```lua
-- An endless snowy ground, made chunk by chunk from the seed.
local seed = 7
local CELL = 16
local hills = procgen.noise(seed, "hills", { scale = 240, octaves = 3, amplitude = 40, offset = 120 })
local trees = procgen.scatter(seed, "trees", {
    ground = hills,
    kinds = { { name = "pine", radius = 48 } },
})
local planted = {}

function ready(self)
    self:connect("Ground", "chunk_needed", "make_chunk")
end

function make_chunk(self, cx, cy, x, y, w, h)
    local map = self:get_node("Ground")
    -- The ground: a column's top from the noise, snow, then stone.
    for col = x, x + w - 1 do
        local top = math.floor(hills:sample(col * CELL + CELL / 2) / CELL)
        if top >= y and top < y + h then
            map:set_cell(col, top, "snow")
        end
        local from = math.max(top + 1, y)
        if from < y + h then
            map:fill_rect(col, from, 1, y + h - from, "stone")
        end
    end
    -- The trees on this chunk's cells: each point falls on one chunk.
    local origin = map:cell_to_world(0, 0)
    for _, p in trees:points(x * CELL, (x + w) * CELL) do
        if p.y >= y * CELL and p.y < (y + h) * CELL then
            -- Spawn your tree scene here, at origin + vec2(p.x, p.y).
            planted[p.id] = origin + vec2(p.x, p.y)
        end
    end
end
```

The noise and the scatter take world pixels made from cells (`col * CELL`),
never node positions, so the map moving its origin far from the start
changes nothing; `map:cell_to_world(0, 0)` turns them back into places.
A `Scatter2D` node works the same: `self:get_node("Trees"):points(x0, x1)`.
In Rust, `NoiseGround` is that column filler as a `ChunkGenerator`
(`map.set_generator(Arc::new(NoiseGround::new(layer.layer(seed),
map.cell_size).with_layer(16.0, 's').with_layer(0.0, '#')))`), and
`ScatterSetup::chunk_points(request, cell_size)` gives a chunk's points.

The `procgen` table works anywhere, even at a script's top level:

| Call | |
|---|---|
| `procgen.noise(seed, stream, opts)` | a noise: `n:sample(x)`, `n:sample2(x, y)`, `n:slope(x)`, `n:fill(x0, step, count)` |
| `procgen.scatter(seed, stream, opts)` | the same rules as `ScatterKind`s, in a table; `s:points(x0, x1)` |
| `procgen.random(seed, stream, cx, cy)` | a chunk's own random numbers: `r:next()`, `r:int(1, 6)`, `r:chance(0.1)` |
| `procgen.hash(seed, stream, x, y)` | one number from 0 to 1 for a cell |
| `procgen.cover(ground, x, depth, max_slope, wind)` | snow or sand depth by slope and wind |
| `procgen.flattest(ground, x0, x1, width)` | where to put a cabin |

In Rust the same pieces are `ember_core::procgen` (`Noise::fill1` and `fill2`
for a chunk's rows, `Scatter::points`, `Stream::rng_at2`), and
`ember_scene::world_seed(tree)` gives the scene's seed: a chunked tile map's
generation callback calls them with the chunk's rect and the seed.

### A pond

A pond fits the same pattern: a big, rare kind in a hollow, then the
ground lowered around it.

```lua
local ponds = procgen.scatter(seed, "ponds", {
    ground = hills,
    kinds = { { name = "pond", radius = 900, relief = vec2(-1e6, -6) } },
})
```

Ask for the ponds a little beyond each chunk (their radius), and fill water
up to the level of the pond's banks.

## Luau's own math.noise

Luau has `math.noise(x, y, z)` (Perlin noise) and Ember keeps it. It has no
seed and no octaves, so every world would look the same: use `procgen.noise`
for worlds.

## Same everywhere

The numbers come from integer hashes (SplitMix64, PCG32) and plain
arithmetic, never `sin` or `pow`, so native and web builds make the same
world. Tests keep a fingerprint of four seeds' worlds: if a change to the
engine would change saved worlds, they fail.
