# ADR-114: Parallax layers are a node the tree shifts, repeats and fogs as one block

Status: proposed 2026-12-21 (engine v0.5, round A6).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

A side-scrolling scene looks flat when everything moves with the camera.
Depth comes from layers that move at their own speed: a sky that stays
still, far mountains that crawl, near bushes that rush past. Far layers
also look paler, as if seen through air. Each layer is often one strip of
art that must repeat without end.

What Ember has: `Camera2D` builds the world camera in one place
(`WorldView::camera`) and can snap it to whole canvas pixels (ADR-112).
`CanvasLayer` is a screen-space layer (v0.3 U4). The tree collects every
visible node into a list, sorts it by layer and `z`, and draws each node in
its own space (v0.3 U3). Materials can lay a node on an offscreen layer and
draw it back through a shader (ADR-097). The blend modes Multiply and
Screen exist already (v0.4.2), so this round is only about parallax.

The look must be the same on native and on the web: GLSL ES 1.00 only.

## Decision

1. **A `ParallaxLayer` node** (group Node2D) with a transform, `visible`
   and `z`, and:
   - `scroll_factor` (Vec2, default 0.5, 0.5): how fast the layer moves on
     screen compared with the world. 0 is pinned to the screen, 1 moves with
     the world, above 1 is faster (in front).
   - `scroll_offset` (Vec2): moves it more, in pixels; a script turns it to
     make clouds drift.
   - `repeat_size` (Vec2, 0 = no repeat on that axis): the strip, laid out
     from 0, repeats every that many pixels of the layer's own space.
   - `fog_color` and `fog_amount` (0 to 1): everything in the layer is
     mixed toward the colour by the amount.
   All are `#[export]`ed: the inspector, scene files and Luau see them with
   no special code.
2. **The shift.** The tree adds a translation in its top space, before the
   layer's own transform: `(1 - factor) * origin + scroll_offset`, where
   `origin` is the world camera's top-left corner (its offset, after limits,
   shake and snap). The world itself moves by `-origin`, so the layer moves
   by `-factor * origin`. The corner, not the centre: a camera showing the
   world from (0, 0), and no camera at all (the editor), leave the layer
   where it was placed, so what the scene view shows is the first frame.
   Under a `CanvasLayer` nothing moves by the camera, so the shift is
   `-factor * origin * zoom + scroll_offset`, in screen pixels: the same
   speed on screen.
3. **Snapping (ADR-112).** When the camera has `pixel_snap`, the shift is
   rounded to whole canvas pixels too (`round(shift * zoom) / zoom`; on a
   screen layer, `round(shift)`). The camera's offset is already whole, so a
   layer drawn at whole world pixels lands on whole canvas pixels: nothing
   shimmers. With `smooth_scroll`, the leftover part of a pixel is shown by
   moving the whole world picture, layers included, at the world's speed;
   the error for a layer is under half a canvas pixel and the layers keep
   their order.
4. **Repeat.** The view (the visible rect in world or screen units) is
   mapped into the layer's own space; the children are collected once per
   copy, copy `k` moved by `k * repeat_size`, from the first copy that
   reaches the view to the last, plus one spare on each side (for children
   that stick out of the strip a little). At most 32 copies per axis.
5. **One block.** The layer's whole subtree sorts at the layer's `z`
   (then by tree order among equal `z`s); inside it, nodes sort by their own
   `z`. That is what depth layers mean, and it lets the fog wrap the layer
   in one offscreen pass. Nested layers add their shifts; the outermost one
   makes the block and its fog is the one used.
6. **Fog through the existing material path.** A layer with fog opens one
   offscreen layer (`begin_layer` over the visible area) before its first
   draw and closes it after its last with `end_layer` through the built-in
   `flash` shader (`mix(rgb, color.rgb, amount * color.a)`, alpha kept): no
   new shader, no new server method, the same GLSL ES 1.00 code on the
   web. A backend without layers draws the layer plainly. A layer without
   fog costs nothing extra.
7. **Lights (ADR-090, ADR-101, ADR-111).** The light map is a screen
   picture: a `Light2D` lights whatever is drawn where it shines on screen,
   whatever layer it is in. A light that belongs to a layer (a lamp on the
   far hills) goes inside the layer: it is shifted and repeated with it.
   Shadow casters in a layer cast from their shifted place. A normal-mapped
   sprite in a layer without fog is lit with its relief as usual; in a
   fogged layer it is lit flat, because normals are not written on an
   offscreen layer (ADR-111). Keep a `Darkness2D` outside parallax layers.

## Consequences

- Nothing changes for a scene without a `ParallaxLayer`; the sort gains two
  keys that give the old order for every other node.
- `global_position` of a node inside a layer is its place before the shift
  (where it is laid out), not where it shows; picking a node in a moving
  layer with the mouse needs the shift added by hand.
- A fogged layer costs one canvas-sized offscreen pass; several fogged
  layers cost one each.
- The editor shows layers unshifted, but repeated around the scene view, so
  a strip can be laid out and its seams seen.
- Not done here: auto-scrolling as a property (a script moving
  `scroll_offset` does it), a fog that fades with height, follow-the-camera
  zoom for layers (layers zoom with the world camera).

## Rejected

- *A `ParallaxBackground` parent (Godot 3) that must hold the layers:* one
  more node with no job; a layer stands alone, in the world or under a
  `CanvasLayer`.
- *Shifting from the camera's centre:* the layer's place in the editor and
  on the first frame would differ by half a screen times `1 - factor`.
- *Fog as a tint multiplied into every draw:* a multiply only darkens, fog
  must lighten toward the sky, and every node type would have to read it.
- *Keeping the children in the world's `z` order:* the fog could not wrap
  them in one pass, and a far layer's child with a high `z` would draw in
  front of the player.
- *Rounding the shift to whole art pixels (world units) at any zoom:* at
  zoom 3 a layer would jump three canvas pixels at a time, and the camera
  itself rounds to canvas pixels.
