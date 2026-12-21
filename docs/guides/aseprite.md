# Aseprite files

Ember reads `.aseprite` and `.ase` files itself. You do not need the
Aseprite program on the machine that runs the game or the editor, and
there is nothing to export: save the file in your project folder and use it.

## In the editor

Drag the file from the Project tab onto the scene view. It becomes an
`AnimatedSprite` whose `frames` is the file, playing its first tag. The
inspector's **Clips** section lists every tag (frames, length, direction,
loops or plays once) and every slice. Change `clip` to play another tag.
`frames` takes a `.esprites` file or an Aseprite file.

## What is read

- **Frames.** Every frame is drawn from its visible layers, with each
  layer's blend mode, its opacity and the cel's opacity, in RGBA, indexed
  or grayscale files. A hidden layer, or a layer in a hidden group, is not
  drawn. Linked cels are followed. The frames sit in one sheet, drawn
  sharp (`Nearest`): one row when it fits in 2048 pixels, else a
  near-square grid. A file whose sheet would pass 8192 pixels on a side
  is refused with a message.
- **Tags are clips.** A tag's name is the clip's name (a nameless one is
  `tag_3`, a repeated one `run_2`). A file with no tag has one clip,
  `default`. Direction is kept: forward, reverse, ping-pong and ping-pong
  reverse. A tag that repeats once or more plays that many times and then
  stops (`animation_finished`); one with no repeat loops. As in Aseprite,
  each way of a ping-pong counts as one repeat: repeat 2 goes there and
  back.
- **Frame times.** Each frame keeps its own time in milliseconds. A clip
  ticks at the biggest step that divides all its times (100, 100 and
  200 ms tick every 100 ms and the long frame shows twice). Times with no
  common step over 10 ms are rounded to the nearest 10 ms.
- **Slices** are named boxes that may change from frame to frame, with an
  optional nine-patch centre and pivot. `sprite:slice("hurt")` in Luau, or
  `AnimatedSprite::slice_rect` in Rust, gives the box at the frame shown
  in the sprite's own pixels (mirrored with `flip_h` / `flip_v`). Give it
  to a `CollisionShape2D` as its `size` and `position`
  (`AnimatedSprite::fit_collision_shape` does it in Rust). A nine-patch
  slice also gives its margins `left`, `top`, `right`, `bottom`.
  Ember has no nine-patch node yet: the margins are data for now.
- **User data** text on layers, tags and slices is kept in the file's data.

## Hot reload

Saving the file changes the sprite at once, while the game plays in the
editor and in the editor's scene view too (it looks twice a second). The clip and frame being shown stay when the new file still has
that clip; otherwise the sprite falls back to the first clip. A file that
cannot be read leaves the old sprite and puts a warning in the Output panel.

## Not read

Tilemap layers and cels, the hue / saturation / colour / luminosity blend
modes (drawn as Normal), the blend mode and tint of a group (its eye and
opacity do apply: a group with opacity is drawn whole, then laid at it), reference layers, the colour profile and
the file's palette names.
