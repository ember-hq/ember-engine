# Matter: live pixels

A box in which every pixel is simulated: snow falls, packs, melts and
freezes, water runs and soaks in, wood dries, burns and leaves embers. The
node is `Matter2D`.

The decision behind it is ADR-153. A small game shows it all:
`crates/ember-player/mattercheck` (a snowy yard with a pond and a fire; the
left mouse button puts what 1 to 7 choose, the right one digs, N is night, the
arrows and space move a walker).

## Adding one

**Add Node › CanvasItem › Matter2D**. Its top-left corner is at the node,
and `size` is how many pixels it holds. It starts empty: a script fills it.
Do not turn the node; moving and scaling it are fine.

```lua
function ready(self)
    local m = self:get_node("Matter")
    m:put("soil", vec2(0, 140), vec2(320, 40))
    m:put("snow", vec2(0, 128), vec2(320, 12))
end
```

## Working it from a script

Every place is a world position.

```lua
m:put("dry wood", vec2(100, 120), vec2(30, 4)) -- a box; replaces what was there
m:pour("water", vec2(110, 60), 6)              -- a disc, only where it is open
local dug = m:dig_circle(vec2(80, 130), 5)     -- { snow = 61, soil = 9 }
m:dig_circle(vec2(80, 130), 5, true)           -- ice, stone and wood too
m:press_snow(200, 6)                           -- a print, 6 px wide

local at = m:matter_at(vec2(100, 121))
print(at.name, at.water, at.degrees, at.melted)
print(m:top_y(200))                            -- the top of what lies there
```

The names: air, smoke, steam, flame, soil, mud, stone, dry wood, fresh
wood, char, ember, ash, fresh snow, snow, packed snow, ice, water.

## The weather

| Property | What it does |
|---|---|
| `temperature` | the air, °C: below 0 water freezes, above it snow melts |
| `sun` | W/m² on what lies under the sky: 400 a winter's noon, -60 a clear night |
| `snowfall` | 0 none, 1 a blizzard |
| `wind` | -1 left, 1 right: flakes, smoke and flames |
| `water_speed` | how many times faster than nature water freezes and melts (4) |
| `fire_speed` | the same for wood that dries, catches and burns (3) |

The sun warms a surface only so far above the air: a low sun melts nothing at
-6 °C, and melts snow at +4.

Matter runs on a clock 240 times faster than outside: a day of 6 minutes.
With `water_speed` 4, a clear night at -18 freezes 2 pixels of a pond.

## Bodies on it

A `KinematicBody2D` (`move_and_slide`, `is_on_floor`) and a `RigidBody2D`
whose `collision_mask` has one of the matter's `collision_layer` bits (1 at
first) stand on it. Soil, stone, wood, char, embers, ice, packed snow and snow
that lies hold; gases, flames, water, ash and falling snow do not.

- **Steps.** Up to 3 pixels, 12 cm, are felt as a gentle slope, so a walker
  does not shake on single pixels.
- **Edges.** A walker that pushes against an edge of up to `wade_height`
  pixels (8, 32 cm; an export of `KinematicBody2D`, 0 turns it off) gets up it
  without a jump, if there is room above: 2 pixels a step, 1 through snow. It
  stays `is_on_floor`. Higher edges are walls. A walker also follows the
  ground down, up to 2 pixels a step, so it does not hop down a slope.
- **Slopes.** Ground up to `floor_max_angle` and 8 degrees more is a floor: a
  body stands still on it and climbs as fast as it walks. Steeper ground stops
  it like a wall, where it stands still. Heaps of snow (38 degrees) can be
  walked up; the sides of a deep hole cannot.
- **Tracks.** A body sinks into the snow and packs it, by itself: up to 3
  pixels in fresh snow, 1 in settled snow, 0 on a trodden track. A walker
  leaves a print every `stride` pixels (14; 0 for one long furrow), half as
  wide as its lowest shape. A crate leaves its whole mark.
- **Rays.** `physics.ray` meets the first pixel that holds, near a body or
  not. `Area2D` does not report matter: ask `matter_at`.
- Matter that falls on a body does not push it aside: it climbs out upwards, 2
  pixels a step (unless the body holds matter back: see below).

Only the ground near bodies has collision, and only what changed is made
again: a walker costs about 0.05 ms a step. A body put somewhere far off by a
script has ground there from the next step on.

## Bodies that hold matter back

`collision_mask` (0 at first: none) says on which layers the bodies are that
matter meets: `StaticBody2D`, `RigidBody2D` and `KinematicBody2D`, by their
shapes, and a `CarvableSprite` by its pixels. Put the hero on another layer
than roofs, logs and sleds, and no snow lies on their head.

```lua
m.collision_mask = 2          -- roofs, logs and sleds are on layer 2
roof.collision_layer = 2
log.collision_layer = 2
log.collision_mask = 1        -- and they stand on the matter as before
```

- **Snow lies on them,** and ash, soil and water too. Off a roof steeper than
  snow holds (about 38 degrees) it slides. When the body moves or turns, what
  lay on it falls.
- **They push matter aside.** A trunk that falls into snow throws some to both
  sides and packs the rest under it; a sled's nose makes a small heap. Snow
  slows them, and never throws them back.
- **Water carries them,** by their density (kg/m³; water has 1000, wood 500
  to 700). A log floats level, a stone sinks, and the pond rises round them.
- **Ice carries what stands on it** up to a load: 1 pixel 87 kg, 2 pixels four
  times that, 3 pixels nine times, and more under a body wider than a metre.
  Above it the ice breaks within a second. `Matter2D` tells it with two
  signals: `ice_creaked(body, strain)`, every half second from `strain` 0.7 (1
  is all it carries), and `ice_broke(body)`. This works for every body that
  stands on the matter, on any layer. A `RigidBody2D` weighs its area times
  its density; give a `KinematicBody2D` its `mass` in kg (0: ice does not feel
  it).

```lua
self:connect("Matter", "ice_creaked", "on_creak")
function on_creak(self, body, strain) self:get_node("Creak"):play() end
```

What to know:

- Snow on a sled that drives off stays behind, in the air for a moment, and
  falls.
- Twigs (outside a `core_mask`) hold snow while the tree is at rest. While it
  moves, only its solid wood pushes.
- A body lighter than wood for its size (a tree of density 30) meets less
  snow, so that it still falls.
- The ice feels each body by itself: not what is stacked on it, and not how
  hard it lands.
- A trunk that reaches from bank to bank of a pond is not lifted by it.
- `TileMap` tiles do not hold matter back.

## What it does

- **Snow** starts light and sinks to less than half its height in a day.
  Boots pack it. Heaps stand at 38 degrees, ash at 40. Slush that freezes
  again is a crust; a trodden track turns to ice.
- **Water** runs level, sinks into snow (which freezes it while it is cold
  enough) and into thawed soil (mud, which slumps), and stays on frozen soil.
  Ice floats.
- **Wood** gives off steam until it is dry, then smokes and catches. Embers
  need air: under ash they last four times longer. Water puts them out as
  char, which lights again sooner.
- **Steam** leaves frost on cold wood, soil and stone, and drips when it warms.
- Water is never lost: what melts, freezes, soaks in or rises is counted.

## What it costs

Matter at rest sleeps and costs nothing. What moves costs: about 130,000
moving pixels fill a quarter of a frame on a phone. A 780 × 360 yard in a
blizzard fits; a box where everything moves at once does not.

A body at rest that holds matter back costs nothing. One that moves is drawn
into the matter again every step: a crate about 0.04 ms, a grown oak while it
falls 0.5 to 1 ms on an Apple M2 Pro.

## Not yet

Wood does not fall when what holds it burns, matter is not saved, and it does
not scroll with a world larger than its box: the next rounds of ADR-153.
