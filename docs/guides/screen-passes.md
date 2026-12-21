# Screen passes and the palette swap

A **screen pass** changes how the whole picture looks: a colour grade for
the evening, a dither for an old-console feel, film grain, a line round
shapes. A **palette swap** changes the colours of one sprite: a red cloak
that becomes blue, a hero that goes dark at night.

Both are **off until you add them**. A scene with none looks exactly as it
did before. Both work on the desktop and on the web.

## Use a pass

1. Add a `ScreenEffect` node to the scene (Add Node › Screen Effect).
2. Pick its **Material**: `grade`, `dither`, `grain` or `edges`. Its
   parameters show in the inspector, under the material.
3. Everything drawn **before** the node goes through the pass. That is a
   question of `z` (lower is earlier) and of canvas layers. Put the node on a
   `CanvasLayer` above the HUD to cover the HUD as well.

**Several passes** are several nodes. The one with the lower `z` runs first.
A good order is:

| `z` | Node | Why |
|---|---|---|
| 99 | `edges` | sees the clean picture |
| 100 | `grade` | colours, before they are cut |
| 101 | `dither` | cuts the graded colours to few steps |
| 102 | `grain` | on top, so it stays fine and even |

Turn one off with its **Visible** check (or `node.visible = false` in Luau).
From Luau you can change anything too:

```lua
local grade = self:get_node("Grade")
grade:set_material_param("lut", "art/lut_night.png")   -- another colour table
grade:set_material_param("strength", 0.6)
self:get_node("Hero"):set_material_param("variant", 1) -- the second palette row
```

A parameter can also be tweened (`material_params/strength`, ADR-097).

With **sharp pixels** on, a pass runs at the canvas size, so one dither dot
is one art pixel. Without it, a pass runs at the window's size.

## The passes

### `grade`: colour table (LUT), tint, saturation

| Parameter | Does |
|---|---|
| `lut` | The colour table (below). Empty: none. |
| `strength` | 0 to 1: how much of the table shows. |
| `saturation` | 0 grey, 1 as it is, 2 twice as strong. |
| `tint` | Every colour is multiplied by this. |

With the defaults it changes nothing.

**Making a colour table.** A table says "this colour becomes that colour"
for every colour at once. It is a picture of **16 squares of 16 x 16 pixels
side by side: 256 x 16 pixels**.

- Inside a square, **red** grows to the right (0 on the left edge, 255 on the
  right) and **green** grows downwards.
- From square to square **blue** grows, from the left square to the right one.

So the table of "no change" is the colours themselves, laid out like that.
`crates/ember-player/passcheck/art/lut_neutral.png` is one. To make a look:

1. Take a screenshot of your game and put the neutral table beside it (or on
   a corner of it) in your picture program (Aseprite, Krita, Photoshop,
   GIMP).
2. Grade the screenshot as you like with **curves, hue, levels** only (anything
   that works on single colours; not blur, noise or layers that depend on the
   place).
3. Cut the table out again, without moving it, and save it as a PNG with **no
   smoothing and no colour profile**. Use it as `lut`.

A table of 32 squares (1024 x 32) works too and is finer, but 16 is enough for
pixel art. Keep the file as PNG: a JPEG blurs the colours.
`passcheck/art/lut_evening.png`, `lut_night.png` and `lut_sepia.png` are
examples.

### `dither`: an ordered dither

| Parameter | Does |
|---|---|
| `matrix_size` | The pattern: 2, 4 or 8 pixels across. |
| `levels` | How many steps each colour has (2 to 32). |
| `strength` | 0 to 1: how much of the pattern shows. |
| `pixel` | How big one dot is, in pixels. |

Each colour is cut to `levels` steps, and the pattern decides, pixel by pixel,
which side of a step it falls on. The pattern is fixed to the canvas: it stays
still when the camera moves.

Which size? **2** is a coarse checker, with 5 shades per step. **4** (the
default) is the classic look with 17 shades. **8** has 65 shades and the
finest, softest ramps, with a larger repeat. A low `levels` (2 to 4) with
`4` gives the "old console" look; a higher one (8 to 16) only adds texture to
the sky.

### `grain`: film grain

| Parameter | Does |
|---|---|
| `amount` | How strong (0 to 0.5). |
| `size` | How big one grain is, in pixels. |
| `speed` | How many times a second it changes. 0: it stands still. |

### `edges`: an outline round shapes

| Parameter | Does |
|---|---|
| `color` | The line's colour; its alpha is how strong. |
| `threshold` | How different two pixels must be to get a line. |
| `width` | 1 to 3 pixels. |

A line goes on the **lighter side** of every edge, so a dark shape on grass is
circled by it. It works best on bold shapes; thin light details (a fence)
are covered whole by a line. Raise the threshold for fewer lines. A sprite's
own outline is the `outline` material instead.

## Palette swap

`palette_swap` is a material for a `Sprite` or `AnimatedSprite`.

1. Make a **palette picture**: one pixel for each colour, **up to 32 wide**.
   The **top row** holds the colours your sprite is drawn in. Each row under it
   is a replacement, **in the same order**.
2. Set the sprite's **Material** to `palette_swap`, and its `palette` to the
   picture.
3. `variant` picks the row: 0 is the sprite as drawn, 1 the row below, and so
   on. A number between two rows blends them, so a tween from 0 to 1 fades
   day into night.

`tolerance` (0 to 1) is how close to a palette colour a pixel must be to be
swapped; a colour that is not in the palette stays as it is. Draw the sprite
in exactly the colours of the top row. `passcheck/art/hero.png` and
`hero_palette.png` are an example.

## Try them

`crates/ember-player/passcheck` is a small game with all of these: keys 1 to
4 switch the passes, 5 changes the hero's palette, 6 changes the colour table
from Luau. Run it with the editor or the player, or on the web
(`scripts/build-player-web.sh crates/ember-player/passcheck`).
