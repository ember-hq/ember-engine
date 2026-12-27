# A snow layer

Snow on the ground that the player walks in, digs and builds up, that
falls, and that slides down when it piles too high: a `SurfaceLayer2D`
lying on a tile map. It is snow by default; other colours make it sand,
mud or ash.

The decision behind it is ADR-127. A small game shows it all:
`crates/ember-player/snowcheck` (an endless soil and stone strip with snow
on it; a walker leaves footprints, the left mouse button digs snow and then
the soil under it, the right one adds snow, and snow falls slowly).

## Adding one

**Add Node › CanvasItem › SurfaceLayer2D**, beside the map it lies on
(a `TileMap` or a `ChunkedTileMap`, see `tile-editing.md`):

```text
World (Node2D)
├── Ground (ChunkedTileMap)   collision_layer 1
├── Snow (SurfaceLayer2D)     map "" (the first map beside it)
├── Walker (KinematicBody2D)
└── Camera (Camera2D)
```

That is all: the layer finds the top of the map's solid cells, puts snow
on it, follows the map as its chunks are made and dropped, and bodies on
the map's `collision_layer` stand on it. The edit view shows it over the
map.

The layer keeps a depth per narrow *column* (`column_width`, 2 px). Its
starting depth comes from noise: `base_depth` (8 px) `± depth_noise` (4),
with bumps `noise_size` (160 px) wide, from the scene's `WorldSeed`, so the
same world has the same snow. `max_depth` (16) is the deepest it gets.

## Changing it from a script

Every change takes a world x; `width` (optional) is how wide, in pixels
(one column when left out). Amounts are pixels.

```lua
local snow = self:get_node("World/Snow")

snow:dig(x, 2, 8)      -- takes up to 2 px off, 8 px wide; returns how much (px²)
snow:add(x, 2, 8)      -- puts 2 px of loose snow on
snow:press(x, 4, 4)    -- a footprint: presses loose snow down, packing it
snow:set_depth(x, 6)   -- this deep exactly
snow:fall(0.1)         -- 0.1 px on every column held: snowfall

print(snow:depth_at(x))    -- loose + packed, px
print(snow:packed_at(x))   -- the packed part
print(snow:surface_y(x))   -- the snow's top (world y), nil with no ground
print(snow:ground_y(x))    -- the tile top it lies on
```

From Rust the same methods are on `SurfaceLayer2D` (`dig`, `add`, `press`,
`set_depth`, `fall`, `depth_at`, `surface_y`…).

- **Loose and packed.** `press` turns loose snow into packed snow
  (`press_keep`, 0.5, of it stays): the surface goes down, the snow is
  still there, and it is drawn darker (`pressed_color`). Digging takes
  loose snow first.
- **Repose.** After a dig or an add, a column stands at most `repose`
  (3 px) above its neighbours: the extra snow slides down to them, so a
  dug pit gets soft edges and a pile spreads. A footprint does not slide.
  `0` turns it off.
- **The ground moves, the snow follows.** Dig the tile under the snow and
  the snow falls to the next solid cell; place a tile right on top of the
  ground and the snow is lifted onto it. A tile placed higher, with air
  under it, is a roof: the snow stays below.

Depths are whole eighths of a pixel, so adding and digging the same amount
gives back the same snow, on every machine.

## Footprints and walkers

A walker's script presses the snow under its feet every few pixels:

```lua
local STEP = 14
function physics_process(self, dt)
    -- … move_and_slide …
    if self:is_on_floor() and math.abs(self.position.x - self.last) >= STEP then
        self.last = self.position.x
        self.foot = 1 - self.foot
        snow:press(self.position.x + (self.foot * 2 - 1) * 2, 16, 4)
    end
end
```

How bodies stand on it:

- `sink` (0 to 1): the share of loose snow a body sinks into. `0.25` feels
  soft; packed snow is always firm.
- `collision_slope` (0.5 px per px): the surface bodies stand on never
  rises faster than that, so a footprint or a dug edge is a small ramp.
- `smooth_collision` (off): bodies stand on a smooth surface instead of
  a box per run of columns: a line through the middles of the columns'
  firm tops, in sloping pieces (`Ramp` shapes) whose seams never push a
  body sideways. **Turn it on for a walker.** Any shape (box, capsule,
  circle) then glides over footprints and dug dents at a slow walk
  (20 px/s and up); only a step much steeper than 45° (a wall of snow
  with `collision_slope` 0) stops it. Rigid bodies rest on the same
  surface.
- Without it, give a walker round feet. The physics pushes a box out
  along its shortest axis: a box walker (and a capsule, which the
  kinematic world sees as its box) climbs a 1 px step only above about
  60 px/s and gets stuck in its own footprint below that. A circle
  climbs at any speed. Either way, let gravity build up (`vy += gravity
  * dt`) rather than setting a large constant fall speed, which pushes
  into the ramp too hard.
- `collides` off: nothing stands on it (a film of water, a dusting).

Rigid bodies (crates, logs) rest on it too.

## Snowfall and weather

`fall_rate` adds that many pixels a second everywhere. For weather that
comes and goes, call `fall` from a script or a weather node, or `add`
where flakes land:

```lua
function process(self, dt)
    snow:fall(self.strength * 0.5 * dt)
end
```

Fractions under an eighth of a pixel are kept for the next call, so tiny
amounts every frame add up.

### Snow from a Snowfall2D, drifted by the wind

The simplest weather is a `Snowfall2D` (see `weather.md`) with `surface`
naming the layer (`"../Snow"`): while it snows, the layer gets
`surface_rate` × intensity² pixels a second, following the shown
intensity as it blends:

| Intensity | With the default `surface_rate` 0.5 |
|---|---|
| 0.3, light snow | 0.045 px a second: a pixel in about 22 seconds |
| 0.6 | 0.18 px a second |
| 1, a blizzard | 0.5 px a second: a pixel in 2 seconds |

The wind (`WindZone2D`, times the snowfall's `wind_factor`) drifts it. For
each chunk of the layer the snowfall asks for the wind across at the
chunk's middle; each column then gets `1 ± drift × w × s` times the
amount, where `w` is that wind over 60 px a second (at most 1) and `s` the
surface's slope over 8 px each side, doubled (at most 1). So in a strong
wind the **lee side of a rise piles up** (up to twice the amount) and the
**slope facing the wind stays thin** (down to none), while flat ground gets
the plain amount. As a drift fills a hollow the slope evens out and it
stops growing. `drift` 0 lays it evenly. A share of an eighth of a pixel
goes to a column by a hash of the column and the call, so the same game
drifts the same way on every machine.

From Rust: `layer.fall_drifted(amount, &[(chunk, wind_x)], drift)`, with
the chunks and the points to sample from `layer.drift_samples()`.

Footprints still work on top: `press` packs the drifted snow, and the snow
that keeps falling fills the print again. A `Decals2D` (`z` above the
layer's) stamps marks at `surface_y` that fade while it snows.

## Hearing changes

`surface_changed(chunk, from_x, to_x)` comes once a frame per chunk that
changed, with the changed span in world x: to spawn a puff, play a crunch,
or move a plant up.

```lua
self:connect("World/Snow", "surface_changed", "crunched")
```

## Making the starting depth yourself

Set `source` to `Script` and answer `surface_needed`: it comes once for
each new chunk of the layer, with its first column and how many there
are. Set each column's depth with `set_depth` (inside the handler it is
the starting depth, not a change):

```lua
function ready(self)
    self:connect("World/Snow", "surface_needed", "snow_base")
end

function snow_base(self, chunk, first, count, seed)
    local snow = self:get_node("World/Snow")
    for col = first, first + count - 1 do
        local x = snow:column_x(col)
        snow:set_depth(x, 6 + 3 * math.noise(x / 200, seed))
    end
end
```

In Rust: `layer.set_generator(Arc::new(|req: &SurfaceRequest, out: &mut [f32]| …))`,
filling `out` with one depth per column (`req.column_x(i)` is column
`i`'s world x).

## Saving

Only what the player changed is saved, in the scene's `edits` (empty by
default). A game copies it into its own save, as with a map's edits:

```lua
save.snow = snow.edits
-- later
snow.edits = save.snow
```

Snowfall changes every column, so after it falls everything held is an
edit; rewrite `edits` before saving if the snow that fell should not be
kept.

## The look

| Property | Default | What |
|---|---|---|
| `color` | pale blue-white | the snow near the top |
| `shade_color` | soft blue | the snow against the ground |
| `top_color` | white | the thin top edge |
| `pressed_color` | grey-blue | packed snow (prints, tracks) |
| `edge_width` | 1 | the top edge's thickness, px |
| `smooth_top` | off | draw the top as a smooth line, not column steps |

**Close-ups.** Each column is drawn flat, so a camera zoomed in a lot
(a 4x or 8x close-up) shows the columns as blocks. Turn `smooth_top` on:
the top becomes a line through the middles of the columns, their depths
a little smoothed with their neighbours (for drawing only: digging,
collision and `surface_y` still read the columns). The edge then slopes
gently at screen pixels. A cliff in the ground under it stays upright.

It is lit flat (no normal map). Only chunks that changed rebuild their
mesh, and only chunks in view are drawn.
