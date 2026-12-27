# Particles

Sparks, chips, smoke, dust and snow puffs: a `Particles2D` sends out small
dots from a pool it allocates once. The node came in v0.3 (ADR-069); v0.5
round E1 gave it emission shapes, a three-stop colour ramp, square pixel
dots, ground collision and bursts that do not clear the particles alive.
Every addition is off by default, so an older scene looks the same.

## Adding one

**Add Node › CanvasItem › Particles2D**. Out of the box it is a small
fountain of orange sparks: `rate` (16) particles a second, never more than
`amount` (32) alive, each living `lifetime` (1) seconds.

| Property | What it does |
|---|---|
| `direction`, `spread` | The way particles leave (turned with the node) and how far they may stray, in degrees either side |
| `speed_min`, `speed_max` | Their speed when they leave, in pixels a second |
| `gravity`, `drag` | What pulls them, and how much speed they lose a second |
| `size` | A dot's radius (a pixel dot's half side) |
| `color_start`, `color_end` | Their colour at birth and at death |
| `local_coords` | On: they move with the node. Off: they stay in the world, so a moving emitter leaves a trail |
| `wind_factor` | How much a `WindZone2D` carries them (see `weather.md`) |
| `one_shot` | Send one burst of `amount`, then stop and emit `particles_finished` |
| `blend`, `material` | How they are laid over the picture, and a shader |

## Where they come out

`emission_shape` picks where particles are born, in the node's own space
(turned and scaled with it), sized by `emission_extents`:

| Shape | Born |
|---|---|
| `Point` (default) | on the node's origin |
| `Line` | anywhere on the segment from `-emission_extents` to `emission_extents`: `(16, 0)` is a 32 px wide line, `(8, 8)` a diagonal |
| `Rect` | anywhere in the box reaching `emission_extents` either side |
| `Circle` | anywhere in the ellipse of radii `emission_extents`, spread evenly over its area |

Snow sliding off a whole roof is a `Line` along the roof's edge; dust from
a log hitting the ground a `Rect` the size of the log.

## The colour ramp

A particle fades from `color_start` to `color_end` over its life. Set
`color_mid_at` between 0 and 1 to put `color_mid` on the way: a spark that
goes white → orange → dark red, or a smoke puff that stays opaque until
the middle of its life and then thins. `color_mid_at` 0 (the default)
leaves the ramp straight.

## Pixel dots

Turn `pixel` on for pixel art: each particle is drawn as a square of whole
pixels (`size × 2` wide, at least one pixel), snapped to the pixel grid,
instead of a round dot at a fractional place. `size` 0.5 is one pixel,
1 is two. All the squares of one emitter are drawn in one batch.

## Landing on the ground

`collide` says what a particle does when it reaches the ground:

| `collide` | The particle |
|---|---|
| `None` (default) | falls through |
| `Stop` | lands and lies there until its lifetime ends |
| `Bounce` | bounces off, keeping `bounce` (0.4) of its speed, and lies down once slow |
| `Die` | dies at once |

The ground is `ground`, a path from the emitter to a `TileMap`, a
`ChunkedTileMap` or a `SurfaceLayer2D` (`../World/Snow`); with `ground`
empty, a flat line at the world y `ground_y`. On a tile map the cells whose
tile `collides` are ground (every cell, for a map without a tile set); on a
snow layer, everything below its surface. A floor turns a bouncing
particle's fall; a wall turns its run. A resting particle falls again if
the ground under it is dug away. The test is a lookup per moving particle
per frame, with no script called.

```text
World (Node2D)
├── Ground (ChunkedTileMap)
├── Snow (SurfaceLayer2D)
└── Axe (Node2D)
    └── Chips (Particles2D)   collide Bounce, ground "../../Snow", pixel on
```

## Bursts from a script

```lua
local chips = self:get_node("Chips")

chips:burst(12)                    -- 12 now, from the node, emitting or not
chips:burst(6, vec2(140, 88))      -- 6 from a world point
chips:restart()                    -- clear them all and start again (a one-shot fires again)
chips:restart(true)                -- start again, keeping the ones alive
```

`burst` and `restart(true)` never clear the particles alive, so one emitter
can throw a burst at every axe stroke while the last ones are still in the
air. They send no more than the pool has free: `amount` minus those alive,
so give a bursting emitter an `amount` of a few bursts. A `one_shot`
emitter emits `particles_finished` once the last of them has died. From Rust:
`Particles2D::burst(count, at)`, `restart_keeping()`, `restart()`.

## Presets

`Particles2D::breath()` (one breath in the cold) and
`Particles2D::snow_puff()` (snow shaken off a branch) are ready-made
one-shots, from Rust.
