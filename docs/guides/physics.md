# Rigid bodies: things that fall, roll, pile up and break

A `RigidBody2D` is moved by physics, not by your script: gravity pulls it,
it bounces off the ground, rolls, stacks on other bodies, and falls asleep
when it stops. Joints pin two bodies together: a `HingeJoint2D` lets them
turn about a point (a door, a seesaw, a tree on its stump), a
`WeldJoint2D` holds them stiff. Both can break when pulled too hard.

Ember's physics is its own library, `ember-physics`, forked from
box2d-rust (a Rust port of Box2D). The decision behind it is ADR-118. A
small game shows it all: `crates/ember-player/physicscheck` (a tree felled
on its hinge, a crib of logs, a seesaw).

## A first scene

```text
Yard (Node2D)
├── Ground (StaticBody2D)
│   └── Shape (CollisionShape2D)    size 320, 20
└── Crate (RigidBody2D)             density 600
    ├── Shape (CollisionShape2D)    size 16, 16
    └── Box (Sprite)
```

Press Play: the crate falls and lands on the ground. A body's shape comes
from its `CollisionShape2D` children: boxes (turn them with `rotation`),
circles, capsules (`radius` and `height`) and convex polygons (`points`,
up to 8 corners). Several shapes make one compound body.

`StaticBody2D`, `KinematicBody2D`, `TileMap` and `ChunkedTileMap`
collision all hold rigid bodies up (an endless map's chunks too, as they
load, and a dug cell lets the body fall in). A kinematic body moved by your script carries the bodies on it.

## Units

Physics works in metres. The project's *pixels per metre*
(`physics.pixels_per_metre` in `game.eproject`, 32 by default) converts:

```ron
physics: (
    pixels_per_metre: 24.0,  // a 1.8 m person is 43 pixels tall
    gravity: 9.81,           // metres a second, a second (down)
    sub_steps: 4,            // more: stiffer stacks, slower steps
),
```

What you set on nodes stays in the units you see:

| What | Unit |
|---|---|
| `position`, `linear_velocity` | pixels, pixels a second |
| `rotation` | radians (the inspector shows degrees) |
| `angular_velocity`, joint angles, `motor_speed` | degrees, degrees a second |
| `mass` | kilograms (0: from the shapes' area × `density`) |
| `density` | kilograms a square metre |
| `break_force`, `break_torque`, `max_motor_torque` | newtons, newton metres |

The same three numbers are on the editor's **Project Settings ›
Physics** card; saving changes them in `game.eproject` in place, comments
kept.

Pick a real size for things (a log 50 cm long is 12 pixels at 24 px/m)
and real densities (wood 500–800, water 1000): they then fall and swing
the way they look like they should.

## RigidBody2D

| Property | What it does |
|---|---|
| `mass` / `density` | how heavy it is |
| `friction` | 0 ice … 1 rubber |
| `restitution` | bounce: 0 none … 1 bounces back as high |
| `linear_damping`, `angular_damping` | air drag on moving and spinning |
| `gravity_scale` | 0: floats, 1: falls, 2: falls twice as hard |
| `can_sleep`, `sleeping` | stopped bodies sleep and cost nothing; set `sleeping` false to wake one |
| `ccd` | for fast small things (bullets): never passes through a wall |
| `lock_rotation` | never turns (a character) |
| `wind_drag` | how much a `WindZone2D`'s wind pushes it: newtons per metre a second of wind; 0 (the default) feels none (see `weather.md`) |
| `collision_layer`, `collision_mask` | two rigid bodies touch when each one's mask holds the other's layer |

Push it from Luau (pixel units, applied at the next physics step):

```lua
function physics_process(self, dt)
  if input.pressed("jump") then
    self:apply_impulse(vec2(0, -300))          -- once, through the middle
  end
  self:apply_force(vec2(50, 0))                -- every step: wind
  self:apply_torque_impulse(20)                  -- spin clockwise
end
```

`apply_impulse(v, at)` with a world point `at` also spins the body.
`is_sleeping()` says whether it stopped.

Its signals `body_entered(body)` and `body_exited(body)` say when it
starts and stops touching another body (once a pair, even when shapes
change).

## Joints

A joint sits where its pin is: put the `HingeJoint2D` node at the hinge's
point, then name the two bodies in `node_a` and `node_b` (paths from the
joint). Leave `node_a` empty to pin `node_b` to the world.

`HingeJoint2D`:

* `limit_enabled`, `lower_angle`, `upper_angle`: how far it turns, in
  degrees from where it starts (clockwise positive).
* `motor_enabled`, `motor_speed`, `max_motor_torque`: drives it, or with
  speed 0 brakes it (a door that closes slowly, a tree's holding wood).
* `force()`, `torque()`, `angle()` from Luau read it after each step.

Changing the limits or the motor while the game runs (`hinge.motor_speed =
-90`, `hinge.limit_enabled = true`) changes the joint in place: its angle
keeps counting from where it started, so the bodies do not jump. Changing
`node_a`, `node_b` or `collide_connected` makes a new joint, whose angle
counts from where the bodies are then.

`WeldJoint2D` holds both bodies as one; `stiffness` and `damping` above 0
make it springy.

### Breaking

Both have `break_force` (N) and `break_torque` (N·m), infinite by default.
When the joint carries more after a step, it breaks: it lets go, `broken`
turns true and the `broken` signal fires once.

```lua
function ready(self)
  self:connect("Hinge", "broken", "on_broken")
end

function on_broken(self)
  print("timber! at " .. self:get_node("Hinge"):angle() .. " degrees")
end
```

The physics check's tree is a hinge limited to 0–70° with a braking motor:
when the notch closes at 70° the stop takes the whole fall, the torque goes
past `break_torque`, and the trunk falls free.

Set `broken` to true yourself to cut a joint from a script.

## One-way platforms

A log bridge or a shelf that a walker jumps up through and lands on:

- a `CollisionShape2D` with `one_way_collision` on, under a `StaticBody2D`
  (or a moving `KinematicBody2D`);
- or a tile with `one_way: true` in the `.etileset`:
  `(symbol: '=', name: "log", one_way: true)`. Its runs are kept apart
  from the solid tiles.

A `KinematicBody2D` stops on it only when it comes down onto its top
(a contact whose normal is a floor, no deeper than the body fell in that
step); from below or the side it passes through. Up is the body's
`up_direction`. Rigid bodies take it as solid (a crate rests on the bridge
but cannot jump through it).

## Changing a body's shape (carving)

Put a `CarvableSprite` under a `RigidBody2D` and the sprite's solid
pixels are the body's shape: its `CollisionShape2D` children are then
left out. Each chop or carve rebuilds the shape at the next physics step;
the body keeps where it is and how fast it moves, only its mass changes
(from the wood left × `density`).

When a carve splits the sprite in two (`split`), the new piece gets a
body of its own at the next step: a copy of the first body (same
density, friction, layers, velocity, awake, groups) named `Tree_1`, `Tree_2`…
beside it, with the piece moved under it. A body with a set `mass` shares
it between the pieces by their area. So a saw cut through a fallen trunk
gives two logs that roll and stack on their own.

`set_pieces` replaces a body's shapes with your own convex pieces, in the
body's own pixels (Luau: `body:set_pieces({{vec2(-8, -8), vec2(8, -8),
vec2(0, 8)}})`; `{}` goes back to the body's shapes). Pieces too thin or
with more than 8 corners are left out.

`crates/ember-player/fellcheck` puts it all together: a tree felled with
a notch and a back cut on a hinge, then sawn into logs, on a procgen
ground made in chunks.

## Sand and other loose grains

A `Grains2D` is a box of small round grains, up to 100,000 of them: sand,
corn, beads. They are not nodes and turn no corners, but each has a mass
and friction: they fall, pile up at a slope, run through gaps, and push the
bodies they meet, which push back.

```lua
function ready(self)
  -- A heap: 200 × 60 pixels full of grains.
  self:get_node("Sand"):fill_grains(vec2(100, 240), vec2(200, 60))
end

function physics_process(self, dt)
  -- A stream out of a pipe.
  self:get_node("Sand"):pour_grains(vec2(160, 20), 6, 10, vec2(0, 200))
end
```

| | |
|---|---|
| `size` | the box they live in, from the node's place; a grain that leaves it is gone |
| `grain_size` | how wide one is, in pixels |
| `friction` | 0 runs like water, 0.6 piles up like sand |
| `density` | as a `RigidBody2D`'s: a crate lighter than the sand rides on it |
| `sub_steps` | 1; more keep fast grains and thin bodies apart, and cost as much more time |
| `collision_mask` | the layers whose bodies they meet: static, kinematic, rigid, tile maps |
| `max_grains` | pouring stops there |

`fill_grains`, `pour_grains`, `push_grains`, `blast_grains`,
`remove_grains` and `count_grains` take world positions.

A wheel on a `HingeJoint2D` to the world or to a body that is not rigid is
turned by them and stays on its axle.

A wall has to be thicker than about four grains, or fast ones get
through it. A body the grains press on does not fall asleep. A
`KinematicBody2D` moved with `move_and_slide` pushes through the grains
and does not stand on them.

The work is shared by the processor's cores, so a big heap is for
computers; a web page has one core for it.

`crates/ember-player/hourglass` is 100,000 of them in a glass that turns
over, with wheels, crates and critters among them: `make player
PROJECT=crates/ember-player/hourglass`.

## Asking what is there

A script asks the physics about a place or a way in the world. Static,
kinematic and rigid bodies, tile maps and matter all answer, where the last
physics step left them.

```lua
-- Who is under the mouse?
for _, node in physics.at_point(input.pointer_world()) do
  print(node:node_name())
end

-- Who is in this blast? Crates on layer 2, and not the bomb itself.
for _, crate in physics.in_circle(self.position, 48, { mask = 2, except = self }) do
  crate:free()
end

-- Is this place free for a wall 64 wide, turned by 30 degrees?
local free = #physics.in_rect(place, vec2(64, 16), { angle = 30 }) == 0

-- Where would a ball of radius 6 hit?
local hit = physics.cast_circle(self.position, target, 6, { except = self })
if hit then
  print(hit.node:node_name(), hit.distance)
end

-- Does this crate fit through there?
local fits = physics.cast_rect(from, to, vec2(24, 24)) == nil
```

The last argument, `opts`, is a table with any of these:

| Option | |
|---|---|
| `mask` | the collision layers to meet; all without it |
| `areas` | `true`: an `Area2D` counts too, by its `collision_layer` |
| `except` | a node to leave out, often `self` |
| `angle` | how far the rectangle is turned, in degrees clockwise |

`at_point`, `in_circle` and `in_rect` give a list of nodes, each once, in
tree order. A box that only lies against the rectangle is not in it; a point
on an edge, or a circle that touches, counts.

`cast_circle` and `cast_rect` give the first hit as `physics.ray` does, or
`nil`: `hit.node`, `hit.distance` (how far the shape went), `hit.point` (where
the two touch) and `hit.normal` (the side it met). One that starts inside
something meets it at once: `distance` 0, `point` where it started, `normal`
back along the way. What it only touches at the start, such as the floor under
it, stops it only when it goes into it.

They see the shapes that areas and `move_and_slide` use: a
turned rectangle as if it was not turned, a capsule or a polygon as the
upright box round it. Only under a `RigidBody2D` the rotation counts: there it
is the upright box round the turned shape. Matter answers by its pixels.

In Rust they are `NodeContext::at_point`, `in_circle`, `in_rect`,
`cast_circle` and `cast_rect`, with a `QueryOptions`.

## Areas

An `Area2D` bumps into nothing. Its signals say what comes in and goes out, on
the layers of its `collision_mask`: `body_entered` and `body_exited` for
bodies and tile maps, `area_entered` and `area_exited` for other areas.

```lua
-- A sword's area meets the area an enemy can be hurt in.
function ready(self)
  self:connect("Sword", "area_entered", "on_hit")
end

function on_hit(self, other)
  print("hit " .. other:parent():node_name())
end

function physics_process(self, dt)
  -- All that are in it now.
  for _, area in self:get_node("Sword"):overlapping_areas() do
    print(area:node_name())
  end
end
```

An area sees another when the other's `collision_layer` is in its own
`collision_mask`; the other may not see it back. With `monitoring` off it
reports nothing and what was in it goes out, but other areas still see it.

## Determinism

The same scene with the same input gives the same result, bit for bit, on
the same machine: one fixed step a physics frame, bodies in node order.
Replays and tests can count on it.

## Speed

On an Apple M2 Pro, a pile of 1000 logs all moving costs about 0.7 ms a
step (1.8 ms at worst); at rest, sleeping bodies cost almost nothing.
`cargo run --release -p ember-physics --example step_times` prints the
numbers on your machine.

## Not yet

* `KinematicBody2D.move_and_slide` does not push rigid bodies (a kinematic
  body moved by setting its position does).
* No springs, ropes or slider joints yet; no debug drawing of contacts.

## See the shapes

While a game plays, **Shapes** over the Game tab (or View > Collision Shapes)
draws what the physics works with: bodies, areas, disabled shapes, the tiles
that collide and the joints. A shape that touches another is drawn thicker, in
orange. Except under a `RigidBody2D`, physics leaves out the rotation of a
shape (a turned rectangle counts as if it was not turned), and that is what you
see.

**Free camera** (or View > Free Camera) looks around without moving the game's
camera: drag with the right button, scroll to zoom, click a node to pick it
and drag it to move it. An orange frame shows what the game's own camera sees.
The game gets no mouse until you turn it off. Its screen passes and sharp-pixel
picture are left out of this view. Moving a node by hand ends the run's
recording there, as any change by hand does: a replay stays true up to it.

A game played in its own window shows neither. An editor script can call
`editor.show_shapes(true)` before Play, and an AI can pass `shapes` and
`camera` to `viewport_picture`.
