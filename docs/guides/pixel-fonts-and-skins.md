# Pixel fonts, 9-slice boxes and UI skins

A pixel-art game wants text drawn from its own little font, pixel for
pixel, and buttons and panels drawn from its own art, not smooth TTF
letters on flat grey boxes. Ember has three pieces for that (v0.5 E1):

- **bitmap pixel fonts**: a font atlas picture plus a BMFont `.fnt`
  file, used anywhere a font goes (`Label2D`, `Label`, `Button`, a
  theme);
- the **`NinePatch`** node: a box of any size from a small picture cut in
  nine;
- **UI skins**: buttons, panels and text inputs drawn from such a
  picture instead of the theme's colours.

The pixel font check game, `crates/ember-player/fontcheck`, uses all
three. Play it with `ember-player crates/ember-player/fontcheck`.

## Pixel fonts

### What a pixel font is

Two files side by side in your project:

- `fonts/my_font.png`: every letter drawn once, white (or in colour) on a
  transparent background;
- `fonts/my_font.fnt`: where each letter is in the picture, how far the
  pen moves after it, and which pairs sit closer (kerning). This is the
  **BMFont text format**, which most font tools write.

Name the `.fnt` wherever a font path goes, and Ember loads the picture
it names with it:

```
font: "fonts/my_font.fnt"
```

Only the **text** flavour of `.fnt` is read (lines that start with
`info`, `common`, `page`, `char`, `kerning`), not the binary or XML
ones. A font may have several pages (pictures); each is loaded sharp.

### Making one

**Draw it yourself, on a grid** (the simplest for pixel art). Draw your
letters in a PNG, one per cell of a fixed grid, left to right, top to
bottom, on a transparent background. Then let Ember's script measure
them and write the `.fnt` beside the picture:

```bash
python3 scripts/make-pixel-font.py fonts/my_font.png --cell 6x9 --base 7 \
    --chars " ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,!?"
```

- `--cell 6x9`: the grid's cell size in pixels;
- `--base 7`: the baseline, the number of rows above it in a cell (the
  letters sit on it; `g`, `j`, `p`, `q`, `y` hang below);
- `--chars` (or `--chars-file`): the characters of the cells in order. A
  space's cell can stay empty;
- `--spacing 1` (the default): pixels between letters; `--space 3` the
  width of a space; `--lower` lets lowercase letters without a cell of
  their own use their capitals.

The script trims each cell's empty columns, so the font is proportional
(an `i` is narrower than an `m`). It needs only Python, no Pillow. The
sample font `assets/test_fixtures/ember_pixel.png` (a 5 × 7 font in 6 × 9
cells) was made this way.

**BMFont** (AngelCode, Windows): load a TTF pixel font, set the size to
the font's pixel size, turn off smoothing and anti-aliasing, and export
with *File format: Text* and *Textures: png*.

**Hiero** (libGDX, any OS): pick the font, set the size, choose the
*Java* rendering with no effects (or *Native* with anti-aliasing off), and
*File → Save BMFont files (text)*.

Other tools that write BMFont text files (Littera, fontbm, msdf-bmfont
in text mode, ShoeBox) work too; keep anti-aliasing off for crisp pixels.

### Size: whole steps

A pixel font is drawn at a **whole scale** of its own size, so every
pixel of the picture becomes a square of whole screen units. Its own
size is the `.fnt`'s `info size` (written as a negative number by some
tools; Ember takes the number), else its `lineHeight`.

| `font_size` (9 px font) | Drawn at |
|---|---|
| 9 | 1× (9 units) |
| 18 | 2× |
| 27 | 3× |
| 20 | 2× (the nearest whole step) |
| 4 | 1× (never smaller) |

So give it its own size or a multiple. Measuring follows the drawn size:
`Label2D`'s line spacing, wrap width and alignment, a `Label`'s or
`Button`'s size in the layout, all work as with a TTF font. Each line's
start is put on a whole unit, so a centred line of odd width does not
blur.

### In the world: Label2D

Set its **Font** to the `.fnt` and its **Font size** to the font's size
or a multiple:

```
(name: "Title", class: "Label2D", properties: {
    "text": String("Pixel fonts"),
    "font": String("fonts/my_font.fnt"),
    "font_size": Float(18.0),
    "align": String("Center"),
})
```

From a script: `label.font = "fonts/my_font.fnt"`. The colour tints the
letters (white letters take the colour exactly).

### In the UI

- A `Label` or `Button` has a **Font** of its own (`font`), which wins
  over the theme's: `"font": String("fonts/my_font.fnt")`, with
  `"size": Float(9.0)`.
- In code, a theme's fonts may be pixel fonts: load the font through the
  `AssetServer` (`assets.font("fonts/my_font.fnt", r)`) and set
  `theme.font_body` (labels and buttons), `font_strong` or `font_mono`
  to its id.
- The `ember_ui::text` helpers (`TextStyle::font`) draw pixel fonts too.

Text inputs, tooltips and the editor's own UI keep the default font.

### In code

`ember_servers::bitmap_font` has the pieces: `BitmapFontData::parse`
(the `.fnt` reader), `BitmapFont` (metrics and pages: `measure_line`,
`quads`, `draw`), `register` (its `FontId`), and `draw_text` /
`measure_text`, which take any `Option<FontId>`, TTF or pixel. A
renderer's own `measure_line` knows pixel fonts; its `draw_text_with_font`
and `set_default_font` do not, so draw through `bitmap_font::draw_text`.

## NinePatch: boxes of any size

A **NinePatch** (Add Node → CanvasItem) draws a box from a small
picture cut in nine: the four corners stay as drawn, the four edges and
the middle stretch (or tile) to fill its **Size**.

| Property | What it does |
|---|---|
| `texture` | the picture |
| `region_position`, `region_size` | the part of it used (one frame of a sheet); (0, 0) uses all of it |
| `margins` | how far in the corners reach, in picture pixels: `"left, top, right, bottom"`, or one number for all four |
| `size` | the box drawn, in pixels |
| `centered` | on: the box's middle on the node; off: its top-left |
| `fill` | `Stretch` or `Tile` the edges and middle (a tiled last copy is cut) |
| `draw_center` | off: only the frame |
| `modulate`, `filter`, `visible`, `z` | as a Sprite's (`filter` is `Nearest` by default) |

A box smaller than two corners shrinks them, in proportion, to meet.

From a script: `box.size = vec2(120, 40)`, `box.margins = "4, 4, 4, 6"`
(or `box.margins = 4`). An Aseprite slice with a nine-patch centre gives
its margins too: `SliceMargins::from(sprite.slice_nine_patch("box")?)`.

## UI skins

A skin draws a control from a picture cut in nine, instead of the theme's
fill and border. A picture can hold every state of the control side by
side: normal, under the pointer, pressed, disabled, and a frame drawn
over it when it has the keyboard's focus.

### A control's own skin

`Button` and `Panel` have **skin** properties (a `Panel` has the first
three):

| Property | Value |
|---|---|
| `skin` | the picture (empty: the theme's look) |
| `skin_margins` | how far in its corners reach: `"l, t, r, b"` or one number |
| `skin_normal` | the region drawn normally, `"x, y, w, h"` (empty: the whole picture) |
| `skin_hover` | under the pointer (empty: normal) |
| `skin_pressed` | while pressed (empty: hover) |
| `skin_disabled` | while disabled (empty: normal) |
| `skin_focus` | drawn over the button while it has the keyboard's focus, instead of the focus ring (empty: the ring) |

```
(name: "Start", class: "Button", parent: "Hud/Ui/Card", properties: {
    "text": String("Start"),
    "font": String("fonts/my_font.fnt"),
    "size": Float(9.0),
    "skin": String("ui/button.png"),
    "skin_margins": String("4"),
    "skin_normal": String("0, 0, 16, 16"),
    "skin_hover": String("16, 0, 16, 16"),
    "skin_pressed": String("32, 0, 16, 16"),
    "skin_focus": String("0, 16, 16, 16"),
})
```

The text keeps the theme's colours for the button's state; pick a skin
they read on, or give the button a `text_color` in code.

### A skin for every control: the theme

In code, set the theme's skins and every control of that kind under the
`UiRoot` takes it:

```rust
use ember::ui::{UiSkin, Theme};
use ember::scene::SliceMargins;

let mut theme = Theme::dark();
let button = UiSkin::new(texture.id, Rect::new(0.0, 0.0, 16.0, 16.0), SliceMargins::all(4.0))
    .with_states(Some(Rect::new(16.0, 0.0, 16.0, 16.0)), Some(Rect::new(32.0, 0.0, 16.0, 16.0)), None)
    .with_focus(Rect::new(0.0, 16.0, 16.0, 16.0));
theme.button_skin = Some(button);
theme.panel_skin = Some(UiSkin::new(panel.id, Rect::new(0.0, 0.0, 12.0, 12.0), SliceMargins::all(4.0)));
theme.field_skin = None; // text inputs keep the colours
```

- `button_skin`: buttons of the `normal` and `accent` styles (flat rows,
  tabs and swatches keep the theme's look);
- `panel_skin`: panels that are not floating and have no `background`
  of their own (a dialog's dim scrim keeps its colour);
- `field_skin`: text inputs' boxes (its disabled, hover and focus
  regions too).

A control's own skin wins over the theme's. Load skin pictures with
`Nearest` filtering for pixel art (a control's own skin is loaded that
way).

### Nothing set, nothing changes

With no skin and no font set, every control draws exactly as before:
the same calls, the same picture.

## Sharp pixels and the UI

With a virtual resolution, a `UiRoot` lays out in **canvas units** (the
viewport is the canvas). With `sharp_pixels` on, the whole tree, the UI
too, is drawn into the canvas picture, one picture pixel per canvas unit,
and that picture is scaled up: a pixel font, a skin, even a TTF label land
on the art's pixels. Give the theme sizes that suit the canvas (a 9 px
pixel font in a 320 × 180 game, not 20 px).

One case still draws the UI at the window's resolution: a camera with
both `snap` and `smooth` scrolling on. The world's picture is then shown
moved by the part of a pixel the snap took, and the screen space (the
`UiRoot`s and `CanvasLayer`s) is drawn after it, still, through the
canvas scale. With an `Integer` scale a pixel font and a skin stay sharp
there (each picture pixel is a whole number of window pixels); a TTF
label is smooth.
