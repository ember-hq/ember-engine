# ADR-111: Normal maps are lit through a relief picture, in tangent space with green up

Status: proposed 2026-12-21 (engine v0.5, round A2).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

`Light2D` lights a scene by drawing every light into a light map and
multiplying the scene with it (ADR-090, ADR-101). The light map knows how
much light reaches a place, not which way a surface faces, so a sprite
could only be lit flat. Pixel art that is lit from the side should show
relief: the round side of a stone facing the lamp bright, the other side
dark. That takes a normal for each pixel.

The same look must come out on native and on the web, so only GLSL ES 1.00
may be used: one colour output (no multiple render targets), no
derivatives, no integer maths.

## Decision

1. **A `normal_map` property** (an image path) on `Sprite`,
   `AnimatedSprite` and `TileMap`. It is a picture with the same size and
   layout as the colour picture: the same frame, the same tile cell, the
   same flips. An empty path means no normal map.
2. **A `height` property on `Light2D`**, in pixels (default 24): how high
   the light hangs over the picture. The light's direction to a pixel is
   `(light.xy - pixel.xy, height)`. A low light grazes the surface and
   shows relief; a high light lights it nearly flat. A beam keeps its
   cone, the height only tilts the light.
3. **Encoding: tangent space, RGB, `n = rgb * 2 - 1`, then normalised.**
   Flat is `(128, 128, 255)`.
   **Green is up** (+Y points to the top of the picture, the "OpenGL"
   convention of Blender, Substance and most pixel-art tools), red points
   right, blue points out of the picture at the viewer. Screen space is
   Y-down; the renderer flips the sign once, in the shader. A Y-down
   ("DirectX") map must have its green channel inverted.
   Alpha is coverage: a pixel with alpha 0 has no normal. The colour
   picture's alpha cuts it too (the smaller one counts), so a map saved
   fully opaque covers only where the sprite shows.
4. **How it is lit.** When a frame draws any normal map before a
   `Darkness2D`, the renderer keeps a *relief picture* the size of the
   light map: each normal-mapped draw is also written there (rgb the
   normal turned by the node's rotation and flips; alpha its coverage),
   and the light map is then drawn at the screen's full resolution (not
   half) so the relief stays sharp. Each light's fragment shader reads
   the relief picture at the same place and multiplies its strength by
   `clamp(dot(n, l) / l.z, 0, 1)`, with `l` the direction to the light.
   Dividing by `l.z` makes the flat normal `(0, 0, 1)` give exactly 1: a
   pixel with no normal, or a flat one, is lit as it always was; relief
   only makes faces turned from the light darker. Light colour and
   energy, beam cones and shadows are untouched: the factor multiplies
   the light drawn, inside the shadow pass.
5. **Flat fallback.** A frame with no normal map draws exactly as in 0.4:
   the same materials, the same half-resolution light map. A sprite with
   no `normal_map` drawn over one that has one writes the flat normal
   where it is opaque, so it is not shaded by what is under it.
6. **Server API.** `RenderingServer::draw_normal_map(normal, dst, src)`,
   called right after the colour draw with the same rectangle and the
   same transform; the default does nothing (a backend without it lights
   everything flat). `Light` carries `height`.

## Consequences

- Normal maps cost one extra textured draw per node and, only when used,
  a full-resolution light map. A game with no normal maps pays nothing.
- Normals are written only for the plain alpha blend, and not on a layer
  (a node with a material that draws on a layer, ADR-097): those draw lit
  flat. Shapes and text drawn over a normal-mapped sprite take its relief
  (they write no flat normal): draw them above the `Darkness2D`, or give
  the sprite below them no normal map.
- Rotation and flips of the node turn the normals with it. A camera
  rotation does not (the camera does not rotate in 2D scenes today).
- Not done here: toon bands (A7), making normal maps from art (the art
  toolkit does it), per-light opt-out, specular highlights.

## Rejected

- *A second render target written by the same shader (MRT):* not in
  WebGL 1 / GLSL ES 1.00.
- *Shading each sprite when it is drawn, with the lights as uniforms:* a
  scene with many lights and sprites needs a shader per light count, and
  shadows, which live in the light map, would not apply.
- *Y-down green:* it is what Unity and Unreal use, but pixel-art
  tools and the toolkit write Y-up, and one convention is easier to teach.
