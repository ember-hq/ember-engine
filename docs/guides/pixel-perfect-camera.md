# Pixel-perfect camera: crisp pixels that still scroll smoothly

Pixel art looks best when every art pixel is the same size on screen, and
nothing shimmers when the camera moves. Ember has three small switches for
this. All are **off by default**: a game that does not turn them on draws
exactly as before.

| Switch | Where | What it does |
|---|---|---|
| Sharp pixels | Project Settings | Draws the game at its own small size, then grows the picture with no smoothing |
| Whole-number scale | Project Settings (`scale: Integer`) | Grows the picture only by 1x, 2x, 3x… |
| Pixel snap | `Camera2D` (`pixel_snap`, `smooth_scroll`) | Puts the camera on whole art pixels |

## Whole-number scale or fit

Your game has a **canvas size** (the virtual resolution), for example
320 x 180. The window is almost never exactly that shape, so the canvas is
scaled into it and **bars** (black, or your backdrop) fill the rest.

- **Fit** (the default): as big as fits. In a 1000 x 700 window a 320 x 180
  canvas grows 3.1 times. Some art pixels are then a little wider than
  others, which shows on pixel art.
- **Whole-number scale** (`scale: Integer` in `game.eproject`, or the
  *Whole-number scale* switch): the biggest **whole** number that fits, here
  3 times (960 x 540), centred, with bars around it. Every art pixel is
  exactly 3 x 3 screen pixels. The corner of the canvas sits on a whole
  pixel too.

If the window is smaller than the canvas, the whole-number scale gives up
and fits (a whole number would cut the picture). Mouse and touch positions
are always mapped with the same rectangle that is drawn.

The unit is the window's own pixel. On a high-density screen (a laptop with
a 2x display) one window pixel is 2 x 2 device pixels, so a whole number of
window pixels is still a whole number of device pixels.

Tip: pick a canvas size that many windows are a whole number of times,
such as 320 x 180 (1280 x 720 is 4x, 1920 x 1080 is 6x, 2560 x 1440 is 8x).

## The snapping rule

A `Camera2D` with **Pixel Snap** on rounds its view to a **whole canvas
pixel**: the world point at the canvas's top-left is
`round(offset x zoom) / zoom`, on each axis. A camera that follows a
player at x = 100.3 draws exactly as if it were at 100. No art pixel ever
falls between two canvas pixels, so nothing swims or shimmers while the
camera glides.

- Use a **whole zoom** (1, 2, 3) with pixel snap. A zoom of 1.5 cannot put
  every art pixel on a whole canvas pixel.
- The camera's shake is snapped too: a shake moves in whole pixels.
- `Camera2D.limits` still keep the view inside; they act before the snap.

Snapping alone moves the world one canvas pixel at a time. At a slow
scroll that looks like small jumps (at 3x scale each jump is 3 screen
pixels).

## Smooth scroll

**Smooth Scroll** (on by default, and only used with pixel snap on and
Sharp pixels in the project) shows the part of a pixel that the snap took
away. The world is drawn on the snapped grid as always, then the finished
picture is moved by that part, in **whole screen pixels** (at 3x scale, 0,
1 or 2 screen pixels). Art pixels stay square and crisp, and the scroll
moves smoothly. At 1x scale the part is less than a screen pixel, so
nothing visibly changes; the effect grows with the scale.

What smooth scroll changes, so you can choose:

- The **HUD and every `CanvasLayer`** are drawn *after* the world picture,
  straight on the window at the same scale, so the HUD does not move with
  the shift. They are drawn at window resolution: sprites and boxes are
  identical, but text is drawn at the window's full detail, not blown up
  from the small canvas.
- Screen passes on the world (a dither, a grade) run at canvas resolution;
  the same pass on a screen-space layer runs at window resolution.
- A `CanvasLayer` with a **negative layer** (a backdrop) is drawn over the
  world in this mode, not under it. Keep backdrops as world nodes
  (use a `ParallaxLayer` when it arrives) or turn smooth scroll off.
- A thing that is locked to the camera (a player the camera follows with no
  smoothing) is drawn on whole pixels but the picture moves under it, so
  it wobbles by up to half an art pixel while you move. For the classic
  look, turn **Smooth Scroll off**: the whole world then moves by whole
  art pixels, nothing wobbles.
- A thin edge of the canvas (less than half an art pixel wide) shows the
  bars' colour on the side the picture moved away from.

In the editor's Play preview the snap is shown, but not the smooth shift:
the shift appears in the game window and the picture tests.

## Recipe: the forest-clearing garden

1. Project Settings: canvas size **320 x 180**, **Sharp pixels** on,
   **Whole-number scale** on. Use a backdrop picture so the bars look like
   part of the game.
2. `Camera2D`: **Pixel Snap** on, **Zoom** 1 (or 2 for a close-up scene),
   **Smoothing** 5 so it follows softly, **Smooth Scroll** on.
3. Keep the HUD in a `CanvasLayer` (or a `UiRoot`).
4. Draw art at its real size. Move characters at any speed; the camera and
   the art pixels stay crisp.

From Luau:

```lua
local cam = tree.find("Camera2D")
cam.pixel_snap = true
cam.smooth_scroll = false  -- the classic look
```

## Limits

- Sprites that are drawn at a fraction of a pixel (a character at
  x = 10.4) are still placed on the nearest canvas pixel, as always; only
  the **camera** is snapped. If your art should also never sit between
  pixels, round its position in your script.
- Rotated sprites cannot stay pixel-exact. That is true of any pixel art.
- On the web the same rules apply: nothing here needs more than the
  graphics features every browser has.
