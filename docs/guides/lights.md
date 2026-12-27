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
