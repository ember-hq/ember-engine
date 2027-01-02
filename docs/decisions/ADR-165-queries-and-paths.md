# ADR-165: Asking what is there, and finding a way

Status: accepted 2027-01-02. Round 1 of 0.6.5 ("what every game builds for
itself"). Built; what was settled while building is under "As built".

## Context

A script can ask what a line meets (`physics.ray`) and an area tells of
bodies. Nothing answers "what is under the mouse", "who is in this blast" or
"does this box fit through there", two areas never meet each other, and every
game writes its own pathfinding.

## Decision

### Questions to the physics

World points and sizes; answers are where the last physics step left things.

| Call | Answers |
|---|---|
| `physics.at_point(point, opts?)` | the nodes there |
| `physics.in_circle(center, radius, opts?)` | the nodes touching it |
| `physics.in_rect(center, size, opts?)` | the nodes touching it |
| `physics.cast_circle(from, to, radius, opts?)` | the first hit, as `ray` |
| `physics.cast_rect(from, to, size, opts?)` | the first hit, as `ray` |

`opts` is `{ mask, areas, except, angle }`: the layers to meet (all), whether
areas count (no), a node to leave out, a rectangle's turn in degrees. A node
is listed once however many shapes it has, in tree order, so the same game
gives the same answer. Static, kinematic and rigid bodies, tile maps and
matter all answer, as they do to `ray`. Rust has the same on `NodeContext`.

### Areas meet areas

`Area2D` emits `area_entered` and `area_exited` with the other area, when the
other's layer is in its mask, and has `overlapping_areas()`. `monitoring` off
ends both kinds. Body signals stay exactly as they are.

### A map to walk on

**`NavMap2D`**, a node: a rectangle of the world that knows where one can walk.

- `mode` **grid**: square cells of `cell_size`. A cell is blocked when a
  shape on `collision_mask` comes within `agent_radius` of its centre. `diagonals` is
  never, always, or only when both sides are free (the default).
- `mode` **mesh**: an outline polygon, minus the shapes on
  `collision_mask` grown by
  `agent_radius`, cut into convex pieces. For large open places and slopes
  no grid fits.
- It reads the scene when it is ready, and again where told:
  `nav:refresh(center?, size?)`. In the grid only what moved is worked out
  again; a mesh is built anew as a whole.
- Static and rigid bodies, tile maps, surface layers and matter block. Areas
  do not, and **kinematic bodies do not** either: they are the walkers. A door
  that blocks is a `StaticBody2D`.
- **Cost**: `nav:set_cost(center, size, cost)` makes mud slow and roads fast;
  a cost of 0 blocks. Grid only. Tile costs wait for tile data (0.6.6).

`nav:path(from, to)` gives a list of points, pulled tight round the corners,
or `nil` when there is no way; `nav:path_near(from, to)` goes as near as it
can. `nav:can_walk(point)` and `nav:nearest(point)` answer about one place.
Equal ways are settled by a fixed order: the same map gives the same path on
every machine.

### Walking it

**`NavAgent2D`**, a child of the node that walks. `agent:go_to(point)` or
`agent:follow(node)`; each physics step `agent.velocity` is where to go, and
with `moves_parent` on (the default) the agent moves its parent: a
`KinematicBody2D` by `move_and_slide`, another `Node2D` by its position.

- `speed`, `radius`, `stop_distance`; signals `arrived` and `blocked`.
- It looks for a new way when its map changed under it or its target moved,
  at most a few agents a step, so a hundred do not stop a frame.
- **Avoidance**: agents on one map keep clear of each other, each taking half
  the turn (reciprocal velocity obstacles). `avoids` off leaves one out.

### In the editor

- The two nodes in Add Node, with their own icons.
- A selected `NavMap2D` shows its free cells or pieces in the Scene tab, its
  size dragged by its corners; the Game tab's **Shapes** shows maps, paths
  and agents too.
- For the AI: `find_path` (from, to) answers with the points, or with what
  blocks the way. Editor scripts have `editor.find_path`.
- A guide, `docs/guides/finding-a-way.md`, with an example game.

## As built

- **An agent's map** is the one it stands on; of several the one with the
  smallest `agent_radius` it fits in by its `radius`; on none, the nearest. So
  two maps for two sizes need nothing set. `map`, a path, names one.
- **Searches**: at most 8 a step over all agents, and no new one once about
  8,000 cells were looked at in the step. A search that needs more goes on
  in the next step. Those with no way left to walk come
  first, then who waited longest; the others keep their old way. A way that
  the change did not touch is kept without a search. What an agent follows is
  looked after four times a second.
- **Avoidance** is ORCA with the ten nearest, and a slight lean to the right so
  that two head on do not mirror each other. What comes out is cut off at the
  map's edge, so nobody is pushed through a wall. Three rules end what ORCA
  alone leaves standing: who finds its place taken by others has arrived; who
  has not got on for half a second looks for a way with more room; after a
  second it walks through the others for a second.
- **`blocked`** is not an end: the agent goes on when the map has a way again.
  `stop()` ends it.
- **Signal names**: a script may still declare signals of its own called
  `arrived` or `blocked`; games have them already.
- **Tools look at copies.** The Scene tab, Shapes and `find_path` read a copy
  of the map, so that looking never changes a game or its replay. `find_path`
  on a running game says `out_of_date` when something moved without `refresh`.
- **What closes a way**: the nodes that would each open it if they were gone,
  the smallest first (a door before the wall it is in); if it takes several,
  all of them; and the widest gap there is, for a creature that is too wide.

## Not in this round

- Hexagonal and isometric grids: with their tile maps, in 0.6.6.
- Jumping and ladders in platform games.
- Maps without an end: one `NavMap2D` covers a rectangle.

## Done when

- A hundred agents cross a 128 × 128 grid past each other in under 2 ms a
  step on the M2 Pro, in a release build.
- A wall put across a path is walked round within half a second of
  `refresh`, and `blocked` fires when it closes the last way.
- The same map and agents give the same steps twice, and in a replay.
- A game with neither node pays nothing.
- An AI finds out why a guard cannot reach a door with `find_path` alone.

## Limits to know

A patch release: no exhaustive public type gains a field or a variant, and
new trait methods have defaults.
