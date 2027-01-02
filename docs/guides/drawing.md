# Lines, shapes and drawing from a script

## Two nodes: `Line2D` and `Polygon2D`

**`Line2D`** draws a line through points: a rope, a trail, a road on a map, a
graph. It can get thinner (`end_width`) and change colour (`gradient`,
`end_color`) on the way, turn its corners sharp, cut flat or round (`joint`),
end flat, square or round (`cap`), and be dashed (`dash`, `gap`; change
`dash_offset` over time for marching ants).

**`Polygon2D`** fills the shape between its points, with an outline if
`outline_width` is above 0. It may bend inwards, but not cross itself. With
`casts_shadow` it stops the light of a `Light2D`.

Select one to drag its points in the scene. A script sets them all at once:

```lua
local points = {}
for i = 0, 20 do
  points[i + 1] = vec2(i * 8, math.sin(i / 3 + self.time) * 10)
end
self:get_node("Rope").points = points
```

## `draw(self)`

For what changes all the time, or needs no node of its own (a health bar, a
cooldown, an aiming line, a graph for yourself), a script has `draw`:

```lua
function draw(self)
  local green = { r = 0.3, g = 0.9, b = 0.4 }
  paint.rect(vec2(0, -30), vec2(34, 6), { r = 0, g = 0, b = 0, a = 0.5 })
  paint.rect(vec2(-16 + 16 * self.health, -30), vec2(32 * self.health, 4), green)
  paint.arc(vec2(0, 0), 20, 0, self.cooldown * math.pi * 2, nil, 2)
  paint.text(self.name, vec2(0, -46), nil, { align = "Center", size = 10 })
end
```

The engine calls it once a frame, after everything has moved. `paint` only
works there.

| Call | Draws |
|---|---|
| `paint.line(from, to, color?, width?)` | a straight line |
| `paint.polyline(points, color?, opts?)` | a line as `Line2D` has it |
| `paint.rect(center, size, color?, outline?)` | a rectangle |
| `paint.circle(center, radius, color?, outline?)` | a circle |
| `paint.arc(center, radius, from, to, color?, width?)` | part of a circle's line |
| `paint.polygon(points, color?, outline?)` | the shape between the points |
| `paint.text(text, pos, color?, opts?)` | text, its top at `pos` |
| `paint.picture(path, center, opts?)` | a picture from a file |
| `paint.place(pos?, rotation?, scale?)` | moves all that comes after it |
| `paint.size()` | nothing: how big the node is |

- Places are in the **node's own space**: `vec2(0, 0)` is the node, and what
  you draw moves, turns and scales with it. For a UI control it is the top
  left corner, and `paint.size()` is its size.
- It lies **over the node and under its children**.
- A colour is `{ r =, g =, b =, a = }`, 0 to 1; white without one. With an
  `outline` a shape is a line that wide, without one it is filled.
- What was drawn **stays** until the next `draw`: in a paused game too. A
  hidden node is not asked.
- A node without looks of its own (`Node2D`) draws as well as any other. In
  the editor nothing is drawn, as no script runs there.

Every frame the list is made again, so what never changes is cheaper as a
node. In Rust a node has `Node::draw`; `ember_scene::strokes` has the lines
and the filling.
