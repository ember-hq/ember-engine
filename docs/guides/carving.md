# Carving: sprites you cut pixel by pixel

A `CarvableSprite` is a picture you can cut while the game runs: an axe
bites a trunk, a saw goes through a log, a bomb digs a hole in a wall.
What it collides with follows the cuts, and a cut that goes all the way
through splits it into pieces.

The decision behind it is ADR-119. A small game shows it:
`crates/ember-player/carvecheck` (click the trunk to chop a notch from
that side, click a log to saw it in two).

## A first carvable

Add one with **Add Node › CanvasItem › CarvableSprite** and pick its
`texture`. Every pixel at least half opaque is solid wood; the clear ones
are already empty.

```text
Yard (Node2D)
├── Tree (StaticBody2D)        things bump into it
│   └── Trunk (CarvableSprite)     texture art/trunk.png, normal_map art/trunk_n.png
└── Log (CarvableSprite)       no body: only drawn and cut
```

Put it under a `StaticBody2D`, `KinematicBody2D` or `Area2D` to make it
collide; on its own it is only drawn.

## Cutting from a script

Positions are **world** positions, like `input.pointer_world()`. Sizes
(radius, width, depth) are in the **picture's pixels**.

```lua
local trunk = self:get_node("Tree/Trunk")

-- An axe stroke from the left, aimed a little down: a V 10 pixels wide,
-- 5 deep, where the ray meets the wood.
trunk:bite(vec2(20, 120), vec2(1, 0.3), 5, 10)

-- A saw kerf 2 pixels wide right across: the log splits.
log:carve_line(vec2(200, 100), vec2(200, 160), 2)

-- A hole, and a felling notch (two rays out to the edge).
wall:carve_circle(vec2(50, 50), 6)
trunk:carve_wedge(vec2(70, 130), vec2(-1, -0.6), vec2(-1, 0.2))
```

Each call returns the pixels it cut (0 when it missed). The picture, the
collision and any split follow before the frame is drawn. A sprite a script
has just made (`tree.new("CarvableSprite", { texture = … })`) or given a
new `texture` already has its pixels for these calls and the ones below:
no frame where `area()` is 0.

Reading what is left:

| Call | Gives |
|---|---|
| `sprite:area()` | The solid pixels left. |
| `sprite:pixel_solid(x, y)` | Whether a pixel of the picture is still there (from its top-left). |
| `sprite:count_solid(x, y, w, h)` | Solid pixels in a rectangle of the picture: how thick the hinge between two notches is. |
| `sprite:to_pixel(point)` | A world position as a pixel of the picture: `local p = log:to_pixel(at); if log:pixel_solid(p.x, p.y) then … end`. |

## Splits

With `splits` on (the default), a cut that leaves two or more separate
pieces keeps the **biggest** one in the node. Each other piece becomes a
new `CarvableSprite` beside it, named `Log_1`, `Log_2`, …, with its part
of the picture. It keeps the same `texture` name (so `piece.texture` says
what wood it is), the node's settings and its groups. Pieces smaller than `min_piece_area` pixels (6) are
crumbs and simply vanish.

Pixels that touch only at a corner are apart (`connectivity` **Four**), so
a thin slanted cut still goes through. **Eight** holds them together.

Two signals tell a script what happened:

```lua
function ready(self)
  self:connect("Log", "carved", "on_carved")
  self:connect("Log", "split", "on_split")
end

function on_carved(self, removed)   -- pixels cut this frame
  self.sawdust = self.sawdust + removed
end

function on_split(self, pieces)     -- a list of the new nodes
  for _, piece in ipairs(pieces) do
    piece:add_to_group("logs")
    self:connect(piece, "split", "on_split")   -- they split again too
  end
end
```

## The properties

| Property | Default | What it does |
|---|---|---|
| `texture` | | The picture to cut. Each node keeps its own copy: cutting one log leaves the others whole. |
| `normal_map` | | A normal map the size of `texture`, cut with it, so lights shade the cut faces (see [normal maps](normal-maps.md)). |
| `carved_mask` | | Optional: a picture the size of `texture` whose **clear** pixels start cut. |
| `core_mask` | | Optional: a picture the size of `texture` whose **solid** pixels carry weight (see [a tree that falls](#a-tree-that-falls)). |
| `inner_texture` | | Optional: a picture the size of `texture` with what is inside: the pale wood under the bark. A cut shows it on the pixels beside the hole, and a piece cut off keeps it. |
| `inner_depth` | `1` | How many pixels beside a cut show `inner_texture`. |
| `alpha_threshold` | `0.5` | How opaque a pixel must be to be solid. |
| `splits` | on | Split into nodes when a cut goes through. |
| `connectivity` | `Four` | Whether a corner holds two pixels together. |
| `min_piece_area` | `6` | Smaller pieces are crumbs: cleared. |
| `simplify` | `0.75` | How far, in pixels, the outline for a rigid body may stray from the pixels. |
| `pixels_per_metre` | `100` | The metres of `convex_shapes()` for your own Rust code. Rigid bodies use the project's pixels per metre, not this. |
| `centered`, `offset`, `modulate`, `filter` | | As on `Sprite`. |

## A tree that falls

A whole tree can be one `CarvableSprite` under a `RigidBody2D`: the picture
that stands is the picture that falls, lies and is sawn. Two things make it
behave like wood:

- **`core_mask`** says which pixels carry weight: the trunk and the big
  limbs. Only they collide, so the trunk comes to lie on the ground and not
  on its needles, and a crown of thousands of twigs costs little.
- **On a [`Matter2D`](matter.md)** the other pixels snap where they are
  pushed into hard ground (soil, stone, ice, packed snow). Loose snow lets
  them in. One in four stays on the ground as litter, one pixel thick.

A piece you cut off keeps its part of the core. A piece with none, such as a
branch, collides whole. Set `connectivity` to **Eight** for thin art: twigs
often hold on by a corner only.

## What is saved

The scene keeps the picture and the settings, not the cuts: every run
starts from `texture`, minus the clear pixels of `carved_mask`. Use
`carved_mask` for something that starts damaged (a notched log, a broken
wall). If your game must remember cuts between runs, keep the cuts in
your own save and play them again.

## Collision

A carvable under a body collides. For character movement
(`move_and_slide`, areas) it is a set of rectangles that cover its solid
pixels exactly; they follow the node's place, scale and rotation (a
turned carvable collides with the box around each rectangle).

For rigid bodies it is its convex pieces, rebuilt after each cut: a
carvable wall under a `StaticBody2D` holds crates up, and under a
`RigidBody2D` the carvable **is** the body's shape. A piece split off a
rigid body's carvable gets a body of its own (see
[rigid bodies](physics.md#changing-a-bodys-shape-carving)).

## Speed

A cut takes a few microseconds. After cuts, the node rebuilds its
outline once in that frame: about a quarter of a millisecond for a
58 × 400 trunk with 70 bites, native or on the web. A carvable the size of
a whole screen (512 × 256, 60 holes) takes about a millisecond: fine for a
blast now and then, not for every frame.
