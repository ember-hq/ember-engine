# Parallax layers: depth in a 2D scene

When the camera moves, things far away should move slowly and things close
by should rush past. A `ParallaxLayer` gives a scene that depth: put art
under it and it moves at its own speed when a `Camera2D` moves. It can also
repeat a strip of art without end, and fade it into mist.

The decision behind it is ADR-114. A small game shows it all:
`crates/ember-player/parallaxcheck` (a pinned sky, misty mountains and hills
that repeat, bushes in front, and a camera that drives right on its own).

## A first scene

```text
Valley (Node2D)
├── Camera (Camera2D)             the camera, moved by the player or a script
├── Sky (ParallaxLayer)           scroll_factor 0, 0       z -40
│   └── Blue (Shape2D)
├── Mountains (ParallaxLayer)     scroll_factor 0.25, 1    z -30   repeat 120, 0   fog 0.55
│   └── Peak (Shape2D or Sprite)
├── Hills (ParallaxLayer)         scroll_factor 0.5, 1     z -20   repeat 90, 0    fog 0.25
│   └── Round (…)
├── Ground, Player, …             the world: moves with the camera
└── Bushes (ParallaxLayer)        scroll_factor 1.5, 1     z 20    repeat 150, 0
    └── Bush (…)
```

Add a layer with **Add Node › Node2D › ParallaxLayer**, then put sprites,
shapes or a tile map under it.

## The properties

| Property | Default | What it does |
|---|---|---|
| `scroll_factor` | `0.5, 0.5` | How fast the layer moves compared with the world. **0** stays fixed on the screen (a sky), **0.5** moves at half speed (far hills), **1** moves with the world, **more than 1** is faster (leaves in front). x and y are apart: a side-scroller often wants `0.3, 1`. |
| `scroll_offset` | `0, 0` | Moves the layer more, in pixels. Change it from a script for clouds that drift. |
| `repeat_size` | `0, 0` | Repeats the layer every that many pixels. Lay one strip out from 0 to that width; it is drawn again and again to cover the screen. 0 on an axis: no repeat there. |
| `fog_color` | pale blue | The colour of the mist: usually the sky's. |
| `fog_amount` | `0` | 0 shows the layer as painted, 1 paints it all in `fog_color`. Far layers want more. |
| `z` | `0` | Where the **whole layer** draws: lower is behind. |
| `position`, `rotation`, `scale`, `visible` | | As on any `Node2D`. |

## How it moves

The layer is shifted by how far the camera's **top-left corner** is from
the world's (0, 0). So:

- With **no camera**, and **in the editor**, every layer sits where you put
  it. Lay out the first screen of your level as it should look.
- A camera that starts showing the world from (0, 0) (a `Camera2D` at
  `160, 90` for a 320 x 180 game) shows that same picture on the first
  frame. Then each layer moves at its own speed.
- A camera that starts elsewhere shifts the layers from the start:
  a layer with factor 0.5 is then half that distance away from where you
  put it. Place it with that in mind, or move it with `scroll_offset`.

The zoom applies to layers as to the world.

## Repeating strips

Draw one strip of art that starts at x = 0 and is `repeat_size.x` wide,
with its left and right edges matching. Set `repeat_size` to that width:
the layer draws as many copies as the screen needs, plus one on each side,
so a piece that sticks out of the strip a little is still covered. In the
editor the copies are drawn too, so you can see the seams. A strip far
smaller than the screen stops at 32 copies per axis.

## Draw order

A parallax layer draws as **one block** at its own `z`. The `z` of the
nodes inside it only sorts them among themselves. A tree at `z 100` inside
the far mountains still draws behind the player. Order your layers by their
`z`: the sky lowest, then the far layers, the world around 0, the near
layers above.

## Fog

`fog_amount` mixes every colour of the layer toward `fog_color`. Set
`fog_color` to your sky colour and give far layers more fog than near ones:
the scene gets air between its layers. It works through the same offscreen
pass as materials, so it looks the same on desktop and on the web. A layer
without fog costs nothing extra; each fogged layer is one more pass.

## Pixel art

With `pixel_snap` on the camera (see `pixel-perfect-camera.md`), the layers
snap too: each shift is rounded to whole canvas pixels, so a layer never sits
between pixels and nothing shimmers. Layers move in whole-pixel steps at their
own speed, so a slow layer steps less often than the world. With
`smooth_scroll` the leftover part of a pixel moves the whole picture,
layers included; the difference is under half a pixel.

## Lights

The lights of a `Darkness2D` are drawn over the screen, so a `Light2D` lights
whatever shows where it shines, in any layer. For a lamp that belongs to a
far layer (a window in the far town), put the `Light2D` inside that layer: it
moves and repeats with it. Shadow casters in a layer cast from where they
show. Normal-mapped sprites in a layer are lit with their relief, except in a
fogged layer, where they are lit flat. Keep the `Darkness2D` itself outside
the layers.

## Under a CanvasLayer

A `ParallaxLayer` under a `CanvasLayer` (a backdrop on layer -1, say) moves in
screen pixels, at the same speed on screen as it would in the world. Useful
for a background that must stay behind everything, whatever its `z`.

## From Luau

```lua
function process(self, dt)
  local clouds = self:get_node("Clouds")
  clouds.scroll_offset = clouds.scroll_offset + vec2(-8 * dt, 0)
  if self.night then
    self:get_node("Mountains").fog_color = { r = 0.1, g = 0.12, b = 0.25, a = 1 }
  end
end
```

Every property reads and writes like any other (`layer.scroll_factor`,
`layer.fog_amount`, …); see `crates/ember-script/API.md`.

## Good to know

- A node's `global_position` inside a layer is where it is laid out, not
  where it shows after the shift. Clicking on something in a moving layer
  needs the shift added by hand.
- Layers inside layers add their shifts; the outer one sets the draw order
  and the fog.

## At night

Lights under a `Darkness2D` reach every layer drawn before the darkness.
Turn `lit` off on far layers so a lantern does not paint a halo on the
mountains; see `lights.md`, *Keeping lights off far layers*.

