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

`StaticBody2D`, `KinematicBody2D` and `TileMap` collision all hold rigid
bodies up. A kinematic body moved by your script carries the bodies on it.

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

## Changing a body's shape (carving)

`RigidBody2D.set_pieces` (Rust) replaces the body's shapes with convex
pieces in the body's own pixels. The body keeps where it is and how fast
it moves; only its mass changes. Pieces too thin or with more than 8
corners are left out.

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
