# Normal maps: relief for lit pixel art

A normal map tells the engine which way each pixel of a sprite faces. A
`Light2D` then lights it from the side: a stone's round edge turns bright
towards the lamp and dark away from it. A sprite with no normal map is lit
flat, exactly as before, so you can add them one sprite at a time.

## Use one

1. Put the normal map next to the colour picture, **the same size and the
   same layout**: for a sprite sheet, the same frames in the same places;
   for a tile atlas, the same cells.
2. In the inspector, pick it in the **Normal Map** field of the `Sprite`,
   the `AnimatedSprite` (a sheet laid out like its colour sheet) or the
   `TileMap` (laid out like the tile set's picture). From Luau:
   `sprite.normal_map = "art/stone_n.png"`.
3. The scene needs a `Darkness2D` and a `Light2D`. Set the light's
   **Height**: how high the lamp hangs over the picture, in pixels. Low
   (10 to 30) shows strong relief, high (200 and more) lights it nearly
   flat.
4. To try a normal map without building a scene: press **L** in the edit
   view (Tools › Preview Light). A lamp follows the pointer.

Edit the normal map's file and save: the game and the editor show the new
picture at once.

## What to draw

The map is an ordinary PNG:

| Channel | Means | Flat |
|---|---|---|
| Red | left (0) to right (255) | 128 |
| Green | **down (0) to up (255)** | 128 |
| Blue | away from the viewer (0) to towards the viewer (255) | 255 |
| Alpha | 255 where the sprite is, 0 where it is not | |

A flat pixel is `(128, 128, 255)`. A pixel on the right-hand slope of a
bump leans to the right: more red, e.g. `(200, 128, 220)`. A pixel on the
upper slope leans up: more green.

**Green up.** This is the "OpenGL" convention of Blender, Substance and
most pixel-art tools. If your tool writes Y-down ("DirectX") maps, invert
the green channel, or the lamp will light the bottom of bumps instead of
the top. A quick check with the light preview: a dome must be bright on
the side the lamp is.

Tips for pixel art:

- Use **Nearest** filtering (the node's `filter`), so the normals are not
  blended between pixels.
- Alpha can stay fully opaque, as many tools save it: the normal only
  counts where the colour picture shows too (the smaller of the two
  alphas). Where either is 0 there is no normal.
- Few normals look best: a flat face, a bevel one or two pixels wide, a
  rounded edge. Smooth gradients of normals read as soft clay.
- Turning and mirroring a node turns and mirrors its normals with it.

## Tile maps

A `TileMap` or `ChunkedTileMap` takes a `normal_map` of its tile set's
picture, with the same cells, like a sprite. Each tile's cell of the normal
map is drawn on its own, so make each tile's normals **for that tile**:
a normal map computed over the whole sheet at once puts bevels where
tiles meet on the sheet (a cell beside an empty one gets a rim on that
side), and those rims show as lines between tiles at night. For a blob
set, compute each tile's normals with its neighbours in place, then crop
it. The cost is small: one draw call for the whole map's normals (a
640×360 view of two chunked maps adds under 0.1 ms a frame on an M2).

## Limits

- Text, lines, circles and outlines drawn on top of a normal-mapped
  sprite, below the `Darkness2D`, take that sprite's relief. Sprites,
  filled rectangles (`Shape2D` rects) and meshes (`SurfaceLayer2D` snow,
  triangles) do not: they cover it and are lit flat (v0.5 P1).
- Nodes drawn through a shader that works on a layer (a `material` with a
  screen effect) are lit flat.
- Only light is shaded: there are no shiny highlights.
