# Lights

Two ways a `Light2D` shows:

- **In the dark.** A `Darkness2D` darkens what is drawn below its `z` down to
  its `color`, except where a `Light2D` shines (ADR-090). Lights cast shadows
  when asked (`shadows`, ADR-101 and ADR-105) and shade normal-mapped sprites
  (`height`, see `normal-maps.md`). Without a darkness these lights show
  nothing.
- **As a glow** (v0.5 E1). A light's `glow` adds its colour over the picture,
  blended additively, with or without a darkness: a lamp by day, the flash of
  a spark, an ember in the fire, a lit window.

The embers and flames of a `Matter2D` light the same dark without a `Light2D`
(`glow_color`, `glow_energy`): see `matter.md`.

## A glow

**Add Node › CanvasItem › Light2D** and raise `glow` above 0:

| Property | For the glow |
|---|---|
| `glow` | How much colour it adds: 1 is the light's full colour at the centre. 0 (the default) adds nothing |
| `color` | The colour added; its alpha scales it |
| `radius` | Where it fades to nothing, in pixels |
| `energy` | 1 fades softly from the centre; more keeps it full further out |
| `spread`, `softness` | A beam instead of a circle, along the node's +x, with soft sides |
| `z` | Where it is drawn: it brightens what has a lower `z` |

The glow is drawn as one batch of triangles in the `Add` blend at the light's
place in the draw order, so the scene's other nodes and passes are untouched,
and a scene whose lights have no `glow` looks exactly as before.

Under a `Darkness2D`, a glow below the darkness's `z` is darkened with the
rest (the darkness's light still brightens it); put the light above the
darkness's `z` when the glow itself must stay bright. A glow casts no shadow:
it is a brightening, not a lamp.

From a script, a flash is a tween of `glow`:

```lua
local flash = self:get_node("Flash")
flash.glow = 1.5
-- …then each frame:
flash.glow = math.max(0, flash.glow - dt * 6)
```

## Keeping lights off far layers

A light under a `Darkness2D` brightens everything drawn before the
darkness, whatever its depth: a lantern in the foreground paints a halo
on mountains a mile behind. Turn **`lit` off** on the far layer
(`ParallaxLayer`, or a `CanvasLayer` drawn behind the world, `layer`
below 0):

```lua
self:get_node("Mountains").lit = false
```

That layer, and everything drawn before it, is darkened flat to the
darkness's `color`; the lights reach only what is drawn after it (the
world in front). It works by order, so an unlit layer belongs at the
back: give it the lowest `z`. A layer above the darkness's `z` is not
darkened at all, `lit` or not. A glow (`glow` above 0) is drawn where the
light stands and is not affected.

(The tree keeps the lights out by darkening what is drawn so far by the
darkness's colour over the light map, so that the darkness's own pass
then leaves it at that colour, ADR-129. It costs one more light map a
frame, only in scenes that use it.)

