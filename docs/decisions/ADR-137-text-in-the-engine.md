# ADR-137: Text in the engine

Status: proposed 2026-12-27 (engine v0.4.x; the third door of ADR-134,
its step 0c).
Move this page to the design notes' decisions page when it is accepted.

## Context

A backend was asked for everything about text: to read a font, to say
how wide a line is, to draw it. With macroquad that meant macroquad's
font code, its glyph atlas and its built-in font. Three things followed:

- **A line was as wide as the backend said.** Every label, button and
  wrapped paragraph is laid out from those numbers. A second backend
  with its own font code would move them.
- **The built-in font was macroquad's.** A game that names no font got
  a file that is not in the engine.
- **The renderer worked around the atlas.** macroquad's atlas deletes
  its texture when it grows, while text queued earlier in the frame
  still points at it; the renderer kept a list of every glyph seen to
  flush in time.

## Decision

**The engine reads fonts, measures text and places glyphs. A backend
puts pages of glyphs in textures and draws rectangles of them.**

`ember_servers::text::Fonts`:

- `add(bytes)` reads a TrueType or OpenType font; `BUILTIN_FONT` is the
  one used when a game names none.
- `measure(font, text, size, scale)` gives a text's size from the
  font's numbers alone. Nothing is rasterized, and no GPU is needed.
- `layout(font, text, size, scale, origin, on_pixels, quads)` gives the
  same size and, for each glyph with ink, which rectangle of which page
  goes where. Measuring and placing walk the same steps, kerning
  included, so a text is as wide as it is drawn. (macroquad kerned when
  drawing and not when measuring.)
- Glyphs are rasterized the first time they are placed, into *pages*:
  plain images, 512 pixels square, filled shelf by shelf, with a clear
  gap around each glyph. A glyph too big for a page gets one of its own
  size. **A page never moves and never grows**, so a texture made for
  one stays good and only rows of it are sent again
  (`take_dirty`, `rows`). The workaround is gone.

The rasterizer is `fontdue`, which macroquad uses itself, at the same
version. The numbers and the pixels are the ones macroquad gave.
`fontdue` belongs to `ember-servers` alone (`make gates` checks it).

**The built-in font is the engine's**: ProggyClean, the file macroquad
carries, now in `crates/ember-servers/assets/` with its MIT notice. A
game's default text looks as it did.

**A sharp font, and whole pixels.** The built-in font is a pixel font:
its pages are read to the nearest pixel, never smoothed (`Fonts::sharp`;
a loaded font is smoothed, as before). Its letters advance by a
fraction of a pixel at most sizes, and at size 8 by exactly three and a
half: every other letter starts exactly between two pixels. Which
column of the glyph a pixel then shows was the GPU's to round, and it
went either way with the last bit of a texture coordinate, so with
where the glyph happened to sit in its atlas. The engine now places a
sharp font's glyphs on whole pixels itself when the text is drawn on
the pixel grid (not turned or stretched): the nearest pixel, and the
left one at exactly half, which is what a GPU that rounds exactly
shows. Text in the built-in font is then the same on every GPU and
under every backend.

## What changed in the pictures

Compared to the pixel on macOS, before and after:

- Every picture is the same except four, where one to three letters of
  built-in-font text moved by one pixel: the ones the GPU had rounded
  the other way. `demo-title` 12 pixels, `procgencheck-forest` 19,
  `procgencheck-new-world` 11, `carvecheck-chop-saw` 6. All four were
  inside the comparison's allowance already; they are approved again so
  that the approved pictures are the engine's exact output.
  (`carvecheck-chop-saw` also takes in 37 pixels by which it had
  differed since before this change.)
- The editor's text (loaded fonts, smoothed, on a Retina window) is the
  same to the pixel.

Measured on the way (M2 Pro, one run, the editor case of `make perf`):
180 MB to 161 MB held, the engine's work 2.15 ms to 1.91 ms a frame,
draw counts unchanged. The memory is macroquad's atlases, which grew by
doubling and were filled with every ASCII glyph at load.

## What it is not

- **Not text shaping.** One glyph per character, left to right, with
  the font's `kern` table: what there was. Ligatures, right-to-left and
  combining marks are their own piece of work.
- **Not the headless backend's text.** The mock still measures by fixed
  widths, and hundreds of tests are written to those. `Fonts` needs no
  GPU, so a headless run could measure as a window does; that is a
  choice for later.
- **Not bitmap fonts.** They were sprites already (ADR-128).

## Consequences

- A second backend draws text by uploading pages and drawing quads;
  it writes no font code, and a line is the same width under it.
- `MacroquadRenderer::adopt_font` is gone (it took a macroquad font);
  `create_font(bytes)` is the way, as it was for everything in the
  engine.
- `measure_text("")` is all zeros. It used to be macroquad's answer for
  no glyphs, a height of minus infinity; `measure_line` and the UI
  already returned zeros for an empty text themselves.
