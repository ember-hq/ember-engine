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
print(m:top_y(200, 90))                        -- the same from y 90 down: under a tree
```

The names: air, smoke, steam, flame, soil, loose soil, turf, clay, gravel,
mud, stone, dry wood, fresh wood, char, ember, ash, fresh snow, snow, packed
snow, ice, water.

## The ground

```lua
m:put("soil", vec2(0, 140), vec2(320, 60))
m:layer_soil()                          -- roots, earth, clay, gravel, stones
local dug = m:dig_circle(vec2(80, 150), 6, true)
m:pour("soil", vec2(120, 100), 4)       -- loose: it heaps
print(m:matter_at(vec2(80, 160)).layer) -- "earth"
```

- **Frost is a layer.** Put in cold air, soil is as cold as the air on top, at
  0 degrees `frost_depth` pixels down (12) and warm below, up to
  `ground_temperature` (4 °C). From then on heat decides: on bare ground a
  clear night takes the frost a pixel or two deeper, under half a metre of snow
  hardly; a warm day or a fire thaws it from the top. The water in soil gives
  and takes its latent heat. For frost to the bottom, set `ground_temperature`
  below 0. Give the ground 40 pixels or more under the frost's end.
- **Order.** Before the first step the parts of the ground may be put in any
  order. Later, put a column from the top down: its depth counts.
- **It slumps.** Thawed soil whose support is dug away holds a moment, then
  comes down and lies at 37 degrees; wet mud at 22. Frozen soil holds, as a
  bridge too, until it thaws. Only what a spade or a slide disturbed moves: a
  thawed cliff a scene starts with stands, and the sun thaws a field without
  moving it. But a thawed roof over a cave comes down, wherever it came from;
  a hole up to 3 pixels wide stays.
- **What is cut free falls.** A block of frozen soil that is dug, thawed or
  burnt free on all sides comes down in one piece, whatever its size, with the
  snow, the posts and the walker on it, and the soft earth that hangs under it,
  and lies on what is below: it does not turn. Soft earth that still stands on
  the ground holds it up, a pillar too. It presses snow, and sinks in water.
  Joined to the ground at one side it stays, as a ledge of any length; only a
  thread one pixel thin breaks. An island of frozen soil that a scene puts in
  the air falls too: put stone, or hold it with wood. Someone under it comes
  out on top.
- **Dug soil can be poured.** It comes out loose and thawed, heaps, sinks in
  water and freezes as it lies. A boot packs it firm. Pour it by its layer
  (`"clay"`) to keep its colour. `dig_circle` counts all of it as `soil`.
- **Layers** are looks and names, not other rules: `turf`, `soil`, `clay`,
  `gravel`. The stones in them are stone: they need a pick (`hard`), and fall
  when the soil under them goes. Stone a script puts never falls.
- Frozen soil is paler with crystals, wet soil darker.

## The weather

| Property | What it does |
|---|---|
| `temperature` | the air, °C: below 0 water freezes, above it snow melts |
| `ground_temperature` | the earth far below, °C (4) |
| `frost_depth` | how deep the frost is where a script puts ground, in pixels (12) |
| `sun` | W/m² on what lies under the sky: 400 a winter's noon, -60 a clear night |
| `snowfall` | 0 none, 1 a blizzard |
| `wind` | -1 left, 1 right: flakes, smoke and flames |
| `water_speed` | how many times faster than nature water freezes and melts (4) |
| `fire_speed` | the same for wood that dries, catches and burns (3) |

The sun warms a surface only so far above the air: a low sun melts nothing at
-6 °C, and melts snow at +4. Snow throws back three quarters of it and gives
the air 10 W/m² for each degree it is warmer; only the rest melts. Ten hours of
sun, with `water_speed` 4:

| Air | `sun` | Rows of snow that melt |
|---|---|---|
| -10 °C | 370 | 0: it stays dry |
| -6.5 °C | 370 | 1, wet on top; a crust the next night |
| +3 °C | 400 | 5 |

Matter runs on a clock 240 times faster than outside: a day of 6 minutes.
With `water_speed` 4, a clear night at -18 freezes 2 pixels of a pond.

## Its light

Fires light the dark by themselves: put a `Darkness2D` in the scene, on the
same canvas as the `Matter2D` (see the lights guide). Without one, nothing
changes. Embers near each other are one fire; its light follows them, grows and
fades with them and flickers a little.

| Property | What it does |
|---|---|
| `glow_color` | the light's colour |
| `glow_energy` | how bright (1.2); 0: fires give no light. At dusk, take less |
| `glow_radius` | how far a good fire lights, in pixels (130) |
| `glow_lights` | the most fires that light at a time, the brightest first (4) |
| `snow_light` | tints snow and ice where the sky shines on them, 3 pixels deep |
| `snow_shade` | tints the body of the snow under that |

The two snow tints follow the hour. They are settings of the draw, so a script
may change them every frame:

```lua
m.snow_light = { r = 1.0, g = 0.9, b = 0.85, a = 1 }   -- dusk: pink on top,
m.snow_shade = { r = 0.9, g = 0.82, b = 0.95, a = 1 }  -- violet below
```

White on both, the default, draws the snow as it is painted.

## Its sounds

A `Matter2D` tells what happened in it, so a game can play sounds:

```lua
self:connect("Matter", "matter_event", "on_matter")

function on_matter(self, kind, at, amount)
    if kind == "hissed" then hiss(at, math.min(1, amount / 20)) end
end
```

`at` is where, in the world; `amount` how many pixels.

| Kind | When |
|---|---|
| `caught` | wood or char starts to glow. A log that burns on gives small amounts: a crackle |
| `hissed` | water puts embers out |
| `melted` | snow or ice becomes water |
| `froze` | water becomes ice |
| `splashed` | water that fell 4 pixels or more lands (not on snow), or loose soil sinks into water |
| `slumped` | firm ground comes loose and slides, or a lump breaks free, and again when it lands |
| `collapsed` | wood is burnt through: only embers are left from its top to its bottom |

For each kind, a place 64 pixels wide tells at most four times a second
(`melted` and `froze`: twice). The amounts in between are added up, not lost.
With nothing connected nothing is counted.

## Bodies on it

A `KinematicBody2D` (`move_and_slide`, `is_on_floor`) and a `RigidBody2D`
whose `collision_mask` has one of the matter's `collision_layer` bits (1 at
first) stand on it. Soil, stone, wood, char, embers, ice, packed snow and snow
that lies hold; gases, flames, water, ash and falling snow do not.

- **Steps.** Up to 3 pixels, 12 cm, are felt as a gentle slope, so a walker
  does not shake on single pixels.
- **Edges.** A walker that pushes against an edge of up to `matter_wade_height`
  pixels (8, 32 cm; an export of `KinematicBody2D`, 0 turns it off) gets up it
  without a jump, if there is room above: 2 pixels a step, 1 through snow. It
  stays `is_on_floor`. Higher edges are walls. A walker also follows the
  ground down, up to 2 pixels a step, so it does not hop down a slope.
- **Slopes.** Ground up to `floor_max_angle` and 8 degrees more is a floor: a
  body stands still on it and climbs as fast as it walks. Steeper ground stops
  it like a wall, where it stands still. Heaps of snow (38 degrees) can be
  walked up; the sides of a deep hole cannot.
- **Loose soil** holds a body once it lies; what still falls does not.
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
- **Loose soil gives way too.** A trunk that falls on a freshly dug heap sinks
  in a few pixels and throws soil to its sides; what stands on it packs it
  firm. Firm soil and mud never give way. When a thawed edge slumps, the crate
  on it comes down with it.
- **A lump of frozen soil or a stone of the ground** that falls on a body lies
  on it, goes up with it, and falls when the body leaves.
- **Water carries them,** by their density (kg/m³; water has 1000, wood 500
  to 700). A log floats level, a stone sinks, and the pond rises round them.
- **Ice carries what stands on it** up to a load: 1 pixel 87 kg, 2 pixels four
  times that, 3 pixels nine times, and more under a body wider than a metre.
  Above it the ice breaks within a second. `Matter2D` tells it with two
  signals: `ice_creaked(body, strain)`, every half second from `strain` 0.7 (1
  is all it carries), and `ice_broke(body)`. This works for every body that
  stands on the matter, on any layer. A `RigidBody2D` weighs its area times
  its density; give a `KinematicBody2D` its `matter_mass` in kg (0: ice does not feel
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
- Matter that lies on ice (a heap, a frozen lump) does not load it. A body on
  up to 8 pixels of soil on the ice does.
- A trunk that reaches from bank to bank of a pond is not lifted by it.
- `TileMap` tiles do not hold matter back.

## A world larger than the box

Turn on `scrolls`, and the box is a window onto a world without edges. It
moves by blocks of 64 pixels to keep one node in its middle (`follow`, a path
such as `../Hero`; empty: the camera's view), sideways and up and down.
Nothing on the screen or under a body moves with it. Set `size` to the view
and at least 128 pixels more each way, in multiples of 64: 1024 x 512 for a
view of 640 x 360.

The box asks for ground it has never seen. Fill it from the game's seed:

```lua
function ready(self)
    self:connect("Matter", "matter_needed", "fill")
end

function fill(self, at, size, seed)
    local m = self:get_node("Matter")
    for x = at.x, at.x + size.x - 1 do
        local top = ground(x)                       -- the game's own function
        m:put("soil", vec2(x, top), vec2(1, 2000))  -- only the part asked for takes it
        m:put("snow", vec2(x, top - 12), vec2(1, 12))
    end
    m:layer_soil(at.x, size.x)                      -- joins its neighbours
end
```

- Fill in what was there **when the world began**, from the place and the seed
  alone, never from what the player did: the same part is asked for again
  after a load. The box then lets the weather since the beginning pass over it.
- Put each column **from its real top down**, even when that is far above the
  part: how deep a pixel lies decides its frost and its layer, and the box
  only knows the top from what was put. Then the parts join without a seam,
  in whatever order they are filled.
- Soil right under water is filled in soaked and not frozen, so a pond keeps
  its water and its level under the ice. Under ice down to the bottom it is
  frozen. (With `scrolls` off, and with no `ground_temperature`, soil under
  water is as any other.)
- Frost and warmth are those of the first step too, whatever `temperature`,
  `ground_temperature` and `frost_depth` are by then.
- Work out only the part asked for: a handler that is slow is felt as a hitch.
- Writes outside the part, while its handler runs, are dropped, and so are
  writes to ground that was not filled yet. `put`, `pour` and `dig_circle`
  say how many pixels they changed.
- `matter_at` and `top_y` know the box only: they are `nil` outside it.

**What it leaves** is kept in memory, packed (a 10-minute walk: 0.7 MB), and
catches up when it comes back, from the time and the weather that passed: snow
fell and settled, water froze or thawed, frost went deeper or left the ground,
embers burned out, smoke is gone. Nothing of this is told as a `matter_event`,
and no bank slides while it sleeps: it does once it is back. It is near what
would have happened, not the same: after a snowy, a sunny or a warm day the
snow is within a pixel and as wet or as hard on top, after two days pond ice
was 4 pixels thick instead of 3, and after three days of sun and frost there
were 8 rows of snow instead of 10. Frost is within a pixel after a night or a
warm day; bare ground after four cold days had 19 rows of it instead of 17. The
order of the weather is not kept: after a hard night and then a warm day it had
11 rows instead of 8.
Water stays counted.

**The outer 64 pixels** on the left, on the right and below sleep. What gets
there comes to rest: snow and loose soil drop, water runs outwards, smoke is
gone. So nothing piles up at the edge of the live part. A stream that runs into it for
minutes, while the box stays where it is, does fill it up and backs up in the
end. Bodies out of the box keep the ground they had, and a log floats on where
the water was; one that a script puts where the box never was has none, and
falls. What lies or floats at rest sleeps on when the box moves, leaves it and
comes back, with the snow on it.

## Saving

`edits` is all a save needs. Copy it into the save, and give it back:

```lua
save.matter = m.edits
-- another day
m.edits = save.matter
```

Saves do not depend on how the engine numbers its materials. A body in the
matter is not saved: put it where it was before the next step, and it draws
itself again under its snow. What a moving body pushed is saved; what made way
for one that stands is not, it does so again.

It is a table of texts: `clock`, and one for each block of 64 pixels
(`"3,-1"`) that differs from what `matter_needed` filled in: dug, trodden,
built on, burned, or with water that came or went. Weather alone does not
count, so untouched ground is not saved. It is filled in and aged again. With
`scrolls` off the whole box is saved.

| World | Size as text |
|---|---|
| 1024 x 512, untouched, after a day of snow and sun | 105 bytes |
| the same with a hole and 200 pixels of tracks | 3.7 KB |
| a 10-minute walk over new ground, a print every 14 pixels | 295 KB |

Materials, water, layers and what is loose or cut are kept to the unit. Heat is
kept in steps of half a degree, never across freezing or thawing; the air's own
heat is not kept.
A world that was loaded goes on like the old one but for that: some pixels
settle or freeze a little sooner or later. Reading `edits` takes time in a
world walked for long (120 ms for the walk above): do it when the game saves,
not every frame.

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

## A fire

Wood that a script *puts* is built: a wall of it stays where it is. Firewood is
*laid*, from the picture it has, turned as it is:

```lua
local far = m:room_under(log)           -- how far it can go down; nil: no room
if far then
    log.position += vec2(0, far)
    m:lay(log, 0, 0.7)                  -- water, fuel; the pixels it laid
    log:free()
end
m:lay(strip_of_bark, 0, 0.2)            -- under 0.3 it is tinder
if m:spark(vec2(120, 88)) then          -- true: a pixel of it glows
    m:blow(vec2(120, 88), 9, 0.7)       -- each step he blows
end
```

- `log` is a `CarvableSprite`. Its pixels keep their colours till they burn (63
  colours in one world; after that the nearest).
- **It falls as it burns.** What is under a piece holds it, not what is beside
  it. Pieces that touch are one piece. An ember that is nearly burnt out drops
  into the coals.
- **Only tinder takes a spark**, or char that is dry. Tinder lights thin
  sticks, sticks light a log. A lone ember on a log goes out.
- **Green wood** (`water` 0.4) steams and smokes; a small fire dies under it.
- **Snow** draws the heat out of the embers on it, and the water it leaves
  soaks wood and char. A fire in a hole dug to the soil burns clean.

## Not yet

Built wood and built stone do not fall when what holds them burns or is cut.
