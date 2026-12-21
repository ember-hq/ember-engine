# ADR-112: A pixel-perfect camera, and screen passes and a palette swap as built-in materials

Status: proposed 2026-12-21 (engine v0.5, round A5).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The demo game is cosy pixel art, so every art pixel must be the same size
on screen and nothing may shimmer when the camera scrolls in sub-pixel
steps. The game also wants whole-picture looks that a scene can switch on:
a colour grade (for the evening and the night), an ordered dither, grain,
an outline, and a sprite's palette swapped (day and night, variants).

Ember already has what these need. `sharp_pixels` draws the canvas at one
pixel per unit and grows it (ADR-090). `ScreenEffect` runs a shader over
everything drawn before it, and a material is a built-in or a project
`.eshader` with named parameters that the inspector, scenes, Luau and tweens
already handle (ADR-097). The missing parts are a whole-number scale, a
camera that lands on whole art pixels, and a shader parameter that is a
picture (a colour table, a palette).

Everything must run on the web: GLSL ES 1.00 only, one colour output, no
derivatives, no integer maths, no array indexing by a variable.

## Decision

### The camera

1. **`scale` in the project window**: `Fit` (default, as before) or
   `Integer`. `Integer` uses the biggest whole scale that fits the window
   (at least 1; a window smaller than the canvas falls back to fit),
   centres the canvas with its corner on a whole pixel, and leaves bars.
   `Camera2d::letterbox_integer_rect` is the one rect that the drawing, the
   screen camera and the mouse and touch mapping all use. It is its own
   setting, not a `CanvasFit` value: `fit` says how much of the world a
   window shows, `scale` says how it is grown.
2. **`Camera2D.pixel_snap`** (off by default): the world camera's offset is
   rounded to whole canvas pixels, `round(offset * zoom) / zoom`, in the one
   place the world camera is built (`WorldView::camera`), shake included. No
   pixel swims or shimmers. The zoom should be a whole number.
3. **`Camera2D.smooth_scroll`** (on, used only with `pixel_snap`, sharp pixels
   and a virtual resolution): the rounding's remainder (at most half a canvas
   pixel) is shown by presenting the world picture moved by whole *screen*
   pixels, `round(remainder * scale)`. The world is drawn into the canvas
   picture; the screen-space layers and the UI are drawn afterwards on the
   window at the same zoom, so the HUD does not wobble. `NodeTree::draw`
   takes a `DrawPass` (`All`, `World`, `Screen`); `All` is the old path.

### The passes and the palette swap

4. **They are built-in materials**, in the existing list: `grade`, `dither`,
   `grain`, `edges` (screen passes, used on a `ScreenEffect`) and
   `palette_swap` (a sprite material). No new node, no new server method.
   *Ordered and stackable* means what it already means for `ScreenEffect`:
   one node per pass, the lower `z` first (then tree order); several of the
   same pass may stand in a scene. They are off until a scene adds the node,
   and a node's `visible` switches it in the editor and in Luau.
5. **A picture is a shader parameter**: `uniform sampler2D name;` in an
   `.eshader` (kind `Image`). The scene gives its path (a string, saved and
   set from Luau and the inspector like any parameter; empty is none). The
   shader reads it with `texture2D` and gets `name_size`, a `vec4` of
   `width, height, 1/width, 1/height` (all zero while there is none), written
   on the same line so the file's line numbers stay. A material slot loads the
   path through the `AssetServer`; the renderer hands the texture to the
   shader. Taps are made at pixel centres, so the picture's filter does not
   matter.
6. **`grade`**: `lut`, `strength`, `saturation`, `tint`. The table is the
   common strip of N squares of N x N pixels (16 x 16 squares: 256 x 16):
   red goes right inside a square, green goes down, blue goes from square to
   square. Eight taps, interpolated by hand. No table: only the tint and the
   saturation, and with the defaults nothing changes.
7. **`dither`**: `matrix_size` (2, 4 or 8), `levels`, `strength`, `pixel`.
   The Bayer pattern is computed from the pixel's bits, no texture. It is
   anchored to the canvas, so it does not crawl when the camera moves.
8. **`grain`**: `amount`, `size`, `speed`. A hash of the pixel and of the
   time step, with no `sin` (not the same on every phone).
9. **`edges`** ("the outline pass"): `color`, `threshold`, `width`. A pixel
   that is lighter than a neighbour by more than the threshold gets the line,
   so the line goes on the light side of an edge. A pixel outside the canvas
   counts as no neighbour. A sprite's own outline stays the `outline`
   material.
10. **`palette_swap`**: `palette`, `variant`, `tolerance`. The palette picture
    is up to 32 colours wide; its top row holds the colours the sprite is
    drawn in and each row below holds a replacement. Each pixel is matched to
    the nearest top-row colour (within `tolerance`, else left alone) and takes
    that column of row `variant`; a fractional `variant` blends two rows, so a
    tween can fade day into night.
11. Passes work at the resolution of the surface they draw on: with sharp
    pixels, at canvas resolution (one dither dot is one art pixel); otherwise
    at window resolution.

## Consequences

- The default scene is unchanged: no new work is done unless a scene has the
  new node, `scale: Integer` or `pixel_snap`. The five new shaders are
  compiled the first time a scene uses them (they count against the 16 shader
  pipelines of `MOST`, as any shader does).
- A picture parameter is general: custom `.eshader` files can use a lookup
  picture, a noise or a gradient ramp too.
- With smooth scrolling on, the HUD is drawn at window resolution, not grown
  from the canvas, and passes over screen layers run at window resolution.
  An object locked to the camera wobbles by up to half an art pixel (turn
  `smooth_scroll` off for the classic pixel-snapped look). A screen layer
  with a negative layer number is drawn over the world in this mode. Only the
  camera snaps: a sprite at x = 10.4 still lands on the nearest canvas pixel.
- Not done here: parallax and blends (A6), toon bands (A7), a built-in
  "passes" list on one node, bones, anything about phones.

## Rejected

- *A `ScreenPasses` node (or a list on the camera) with the four passes in a
  fixed order:* a second way to do what `ScreenEffect` already does, a fixed
  order nobody can change, and a new inspector widget for lists. Separate
  nodes stack by `z` and can be switched one by one.
- *A LUT as a 3D texture:* not in WebGL 1. The strip is the same data.
- *A palette as a list of colour parameters:* the shader limit is 16
  parameters, so eight pairs at most; and a picture can be drawn in any
  pixel editor.
- *Showing the camera's remainder by shifting the whole picture, UI
  included:* the HUD wobbles. *A second, alpha-blended UI picture:* the
  premultiplied-alpha edges come out wrong. *A sub-pixel camera at window
  resolution:* art pixels become uneven, which is the problem.
- *Making the whole-number scale a `CanvasFit` value:* a different axis.
