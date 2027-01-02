# Finding a way: a map to walk on

A `NavMap2D` is a rectangle of the world that knows where one can walk. It
reads the walls by itself, and a script asks it for the way from here to
there. The decision behind it is ADR-165.

## A first map

```text
Level (Node2D)
├── Wall (StaticBody2D)             position 160, 70
│   └── Shape (CollisionShape2D)    size 16, 140
├── Nav (NavMap2D)                  size 320, 180
└── Guard (KinematicBody2D)         position 40, 40, with this script
```

```lua
-- scripts/guard.luau
function ready(self)
  self.way = self:get_node("../Nav"):path(self.position, vec2(280, 40)) or {}
  self.next = 2
end

function physics_process(self, dt)
  local to = self.way[self.next]
  if not to then return end
  local left = to - self.position
  local step = 80 * dt
  if vector.magnitude(left) <= step then
    self.position = to
    self.next += 1
  else
    self.position += vector.normalize(left) * step
  end
end
```

`path` gives a list of points in the world: where it starts, the corners to
walk round, and where it ends. It is pulled tight, so there is no point to
skip and nothing to smooth. It is `nil` when there is no way.

The map begins at the node's `position` and goes `size` to the right and
down. Its rotation and scale do not count.

## What is in the way

Everything on the layers of `collision_mask` that stands: the shapes of
`StaticBody2D` and `RigidBody2D`, tile maps (one-way tiles too), surface
layers and matter. An `Area2D` does not block, and a `KinematicBody2D` does
not either: it is what walks. So a door that should block is a
`StaticBody2D`.

`agent_radius` is how far from all of that the middle of what walks stays:
half its width. For small and large creatures, use two maps.

The shapes count as `move_and_slide` meets them. On a `StaticBody2D` that is
an upright box: a turned rectangle counts as if it was not turned, a capsule or
a polygon as the box round it. On a `RigidBody2D` a turned rectangle counts as
it lies.

## Grid or mesh

| `mode` | What it is | Use it for |
|---|---|---|
| `Grid` | square cells of `cell_size`; one is free when its middle is | rooms, mazes, tile maps, matter, costs |
| `Mesh` | the free place cut into pieces, with its true edges | large open places, slanted edges |

**Grid.** Keep `cell_size` at most twice `agent_radius`, or a thin wall may
slip between two cells. With tiles, the side of a tile fits, or half of it.
`diagonals` says whether a way goes slanted: `WhenFree` (only where both cells
beside it are free), `Never` (rows and columns only) or `Always` (between two
blocked cells that touch at a corner, too). A map has a million cells at most.

**Mesh.** `outline` is the corners round the place to walk in, in pixels from
the node (in the Inspector: `0, 0; 300, 100; 300, 400`). Without it, it is the
rectangle of `size`. The ways are the shortest there are. Round a corner it
stays up to a tenth further out than `agent_radius`. It takes 4096 shapes; for
a large tile map or a pile of matter, the grid is faster.

## When a wall moves

The map reads the scene once, when it is first asked or at the first physics
step. After that, tell it where something came, went or moved:

```lua
function open_gate(self)
  local gate = self:get_node("Gate")
  local at = gate.position
  gate.position = vec2(-500, 0)
  local nav = self:get_node("Nav")
  nav:refresh(at, vec2(16, 60))   -- the box the gate stood in
  print(nav:path(vec2(40, 40), vec2(280, 40)) ~= nil)
end
```

`refresh` takes a middle and a size, in the world. Without them it reads the
whole scene, which costs little too: only what moved is worked out again. If a
wall moves from one place to another, name both, in two calls.

Call `nav:refresh()` after a change of the map's own properties or place, too.
What is asked next has the change already, in the same function.

A way found earlier does not change by itself: ask for a new one.

## Mud and roads

In the grid, a place can cost more or less to walk on:

```lua
function ready(self)
  local nav = self:get_node("Nav")
  nav:set_cost(vec2(160, 60), vec2(80, 120), 4)   -- mud: four times as slow
  nav:set_cost(vec2(160, 170), vec2(320, 20), 0.5) -- a road
  local way = nav:path(vec2(20, 90), vec2(300, 90))
  print(#way)
end
```

1 is plain ground, and 0 blocks. It goes by the cells whose middle is in the
box, and it stays through `refresh`: give the same box 1 to take it back.

## Where one cannot go

```lua
function ready(self)
  local nav = self:get_node("Nav")
  local here, wall = vec2(40, 40), vec2(160, 60)
  print(nav:can_walk(wall))            -- false
  print(nav:path(here, wall))          -- nil
  print(#nav:path_near(here, wall))    -- as near to it as one can get
  print(nav:nearest(wall))             -- the free place nearest to it
end
```

`path_near` is for a click on a wall, or someone on the other side of a shut
door. `nearest` looks only at the distance: one may not get there.

A body that leans on a wall is a little nearer to it than `agent_radius`. Its
way then first leads out. Deep in a wall, `path` is `nil` and `path_near`
still leads out.

## When nothing is found

If a property makes no map (a `cell_size` of 0, too many cells), the log says
so once, with what to change, and there is no way anywhere. In Rust,
`NavMap2D::problem` has the same words.

## In Rust

`ctx.nav_map(id)` gives the map, up to date: `path`, `path_near`, `can_walk`,
`nearest`, `set_cost`, `refresh` and `refresh_at(center, size)`. `revision`
moves whenever the map changed, so one knows when to ask for a new way.

## Speed

On an Apple M2 Pro, in a release build:

| | Read the scene | `refresh` of 64 px, a wall moved | A way from corner to corner |
|---|---|---|---|
| Grid 128 × 128, 200 shapes | 0.3 ms | 0.02 ms | 0.07 ms |
| Grid 512 × 512, 200 shapes | 0.6 ms | 0.02 ms | 2 ms |
| Mesh, 50 shapes | 0.13 ms | 0.12 ms | 0.06 ms |
| Mesh, 1000 shapes | 9 ms | 9 ms | 0.2 ms (between any two places) |

The first way after a change takes longer on a large grid: 4 ms on the
512 × 512 one. So ask for ways when something changes, not every frame for
everybody.

The same map and the same question give the same way, bit for bit, on every
machine. A game without a `NavMap2D` pays nothing.
