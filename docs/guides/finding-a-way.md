# Finding a way: a map to walk on

A `NavMap2D` is a rectangle of the world that knows where one can walk. It
reads the walls by itself. A `NavAgent2D` walks over it: round the walls, and
clear of the others. Or a script asks the map for the way from here to there,
and walks it itself. The decision behind both is ADR-165.

## Somebody who walks

```text
Level (Node2D)
├── Wall (StaticBody2D)             position 160, 70
│   └── Shape (CollisionShape2D)    size 16, 140
├── Nav (NavMap2D)                  size 320, 180
└── Guard (KinematicBody2D)         position 40, 40, with this script
    ├── Shape (CollisionShape2D)    a circle, radius 8
    └── Agent (NavAgent2D)
```

```lua
-- scripts/guard.luau
function ready(self)
  local agent = self:get_node("Agent")
  self:connect(agent, "arrived", "on_arrived")
  agent:go_to(vec2(280, 40))
end

function on_arrived(self)
  print("here I am")
end
```

The agent moves its parent: a `KinematicBody2D` by `move_and_slide`, any other
node by its position. Put it where the feet are.

| | |
|---|---|
| `go_to(point)` | walks to a place of the world |
| `follow(node)` | walks after a node until `stop`, and waits beside it while it stands |
| `stop()` | stands, and forgets where it was going |
| `is_walking()`, `is_blocked()` | how it gets on |
| `way()` | the points still before it |
| `problem()` | why it is blocked, in words |
| `speed` | pixels a second |
| `radius` | half its width: how far it keeps from the other agents |
| `stop_distance` | how near is near enough |
| `moves_parent` | off: it only sets `velocity`, and the script moves the node |
| `avoids` | off: the others walk through it, and it through them |
| `map` | the path to its `NavMap2D`; empty: it finds one |

**`arrived`** comes once for each place it gets to; of one that follows, each
time it has come up to what it follows. In a crowd sent to one place, those
who find it taken have arrived beside it.

**`blocked`** comes when there is no way, or not any more. The agent stands.
It goes on by itself as soon as the map has a way again, so a guard before a
shut door needs no code.

**Its map** is the one it stands on. Of several, it takes the one with the
smallest `agent_radius` that it fits in, by its own `radius`: one map for the
mice and one for the ogres is all there is to do. On none, it takes the
nearest. With `map` you say which.

**A new way** is looked for when the map changed under it, or when what it
follows moved. A few agents do so in a step and the others keep their old way
until it is their turn, so a crowd does not stop a frame.

**Keeping clear** works between the agents on one map, those that stand too.
Two that meet each make half the turn. An agent is never pushed through a
wall; two that meet where only one fits walk through each other after a
second. If agents move `KinematicBody2D`s, take the layer of those bodies out of
their `collision_mask`, or the bodies stop each other first. Somebody who is
steered by the player can have an agent too, with `moves_parent` off: the
others then go round them.

To walk with your own hand, turn `moves_parent` off and read `velocity` in
`physics_process`. It has been worked out for this step already:

```lua
function physics_process(self, dt)
  local agent = self:get_node("Agent")
  self.position += agent.velocity * dt * (self.in_mud and 0.5 or 1)
end
```

## A way without an agent

```lua
-- scripts/guard.luau, on a Guard without an Agent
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

A way from `path` does not change by itself: ask for a new one. A `NavAgent2D`
does so on its own.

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

## Seeing it

Select a `NavMap2D`: the Scene tab tints where one can walk, and shows its
cells or pieces. Drag a corner to change its size. While a game plays,
**Shapes** over the Game tab draws the maps, each agent as a ring and the way
before it; a blocked one is red.

## When nothing is found

An editor script, or an AI through the editor's bridge (`find_path`), can ask
why. Ends are places or nodes:

```lua
local found = editor.find_path("Guard", "Exit")
print(found.found, found.why)
-- false  Door closes the way at (164, 92). One gets as near as (152, 90).
print(found.blocked_by[1].path)
-- Door
```

`blocked_by` names what is in the way, a door before the wall it is in. When a
gap is there but too narrow, `widest_gap` says where, and for which
`agent_radius`. While a game plays, the AI's tool looks at the game, and says so
when something moved that the map was not told of.

If a property makes no map (a `cell_size` of 0, too many cells), the log says
so once, with what to change, and there is no way anywhere. In Rust,
`NavMap2D::problem` has the same words.

## In Rust

`ctx.nav_map(id)` gives the map, up to date: `path`, `path_near`, `can_walk`,
`nearest`, `set_cost`, `refresh` and `refresh_at(center, size)`. `revision`
moves whenever the map changed, so one knows when to ask for a new way.

`NavAgent2D` has the same functions as in a script; its signals are
`AgentArrived` and `AgentBlocked`. For a tool, `NodeTree::nav_map` gives a copy
of a map that is up to date, and `NodeTree::why_no_way` what closes a way.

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

A hundred agents that cross a map with 200 walls past each other, while a wall
moves twice a second, take with all the rest of the physics step (the long
steps are those in which the map changes):

| | A step on average | 99 of 100 steps are under |
|---|---|---|
| Grid 128 × 128 | 0.28 ms | 0.9 ms |
| Grid 128 × 128, each a `KinematicBody2D` | 0.43 ms | 1.2 ms |
| Grid 512 × 512 | 0.55 ms | 2.4 ms |

The same map and the same question give the same way, bit for bit, on every
machine, and the same agents walk the same steps, in a replay too. A game
without a map and an agent pays nothing.

## A small game: Closing Time

Three guards are after you. Click to walk, and press Space to shut the door
for three seconds. Stay away from them until morning.

```text
Museum (Node2D)                     scripts/museum.luau
├── Floor (Shape2D)                 position 160, 90   size 320, 180
├── Nav (NavMap2D)                  size 320, 180   cell_size 8   agent_radius 7
├── Upper (StaticBody2D)            position 160, 35
│   ├── Shape (CollisionShape2D)    size 12, 70
│   └── Look (Shape2D)              size 12, 70
├── Lower (StaticBody2D)            position 160, 145, and the same two
├── Case (StaticBody2D)             position 80, 90, and the same two: size 40, 30
├── Door (StaticBody2D)             position 160, 90
│   ├── Shape (CollisionShape2D)    size 8, 40   disabled
│   └── Look (Shape2D)              size 8, 40   not visible
├── Player (Node2D)                 position 290, 90
│   ├── Look (Shape2D)              a circle, radius 6
│   └── Agent (NavAgent2D)          speed 90   radius 6   avoids off
└── Text (Label2D)                  position 8, 6   font_size 12
```

And `guard.escene`:

```text
Guard (Node2D)
├── Look (Shape2D)                  a circle, radius 6
└── Agent (NavAgent2D)              speed 55   radius 7   stop_distance 13
```

```lua
-- Keep away from the guards until morning. Click: walk. Space: shut the door.
export = { morning = 30, door_time = 3 }

function ready(self)
  self.time, self.over = 0, false
  self.shut = -2 * self.door_time   -- seconds until it opens; below 0, since then
  local player = self:get_node("Player")
  for i = 1, 3 do
    local guard = tree.spawn("guard.escene", self)
    guard.position = vec2(20, 30 + 30 * i)
    local agent = guard:get_node("Agent")
    agent:follow(player)
    self:connect(agent, "arrived", "on_caught")
    self:connect(agent, "blocked", "on_blocked")
  end
end

function set_door(self, shut)
  local door = self:get_node("Door")
  door:get_node("Shape").disabled = not shut
  door:get_node("Look").visible = shut
  self:get_node("Nav"):refresh(door.position, vec2(8, 40))
end

function process(self, dt)
  if self.over then return end
  self.time += dt
  if input.mouse_pressed() then
    self:get_node("Player/Agent"):go_to(input.pointer_world())
  end
  if input.key_pressed("Space") and self.shut <= -2 * self.door_time then
    self.shut = self.door_time
    set_door(self, true)
  end
  local was = self.shut
  self.shut -= dt
  if was > 0 and self.shut <= 0 then set_door(self, false) end
  self:get_node("Text").text = `{math.ceil(self.morning - self.time)}`
  if self.time >= self.morning then finish(self, "Morning!") end
end

function on_blocked(self)
  print("A guard waits at the door")
end

function on_caught(self)
  finish(self, "Caught!")
end

function finish(self, text)
  self.over = true
  self:get_node("Text").text = text
  self:get_node("Player/Agent"):stop()
end
```

The guards go round the case and through the door one after the other. Shut it:
each stands and says so, and when it opens they come on, without a line for
it. Play it with **Shapes** on to see what they think.
