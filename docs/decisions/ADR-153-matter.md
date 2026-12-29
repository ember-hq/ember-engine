# ADR-153: Matter, a world of live pixels

Status: proposed 2026-12-29 (round M1 of the matter node).

## Context

Let's Make Some Firewood wants its next yard made of matter: snow that
falls, packs, melts and freezes, water that runs, wood that dries, burns
and leaves embers, every pixel by itself. Luau is far too slow for that,
and the web player has no compute shaders everywhere (ADR-134) and no
threads.

A spike measured it (branch `claude/matter-spike`, `spikes/matter`): 8
bytes a cell, blocks of 64 × 64 that sleep, one thread. The normal scenes
of a 780 × 360 yard fit in a quarter of a frame (4.2 ms) on an Apple M2
Pro, in a browser and on an iPhone. About 130,000 *moving* pixels fit; a
world where everything moves at once does not. On the iPhone, half of a
blizzard's time went into sending many small pieces of the picture.

## Decision

1. **A crate of its own, `ember-matter` (L1).** It depends on nothing and
   knows nothing of nodes or drawing beyond an RGBA buffer, like
   `ember-physics`. `ember-scene` steps and draws it; `ember-script`
   uses its names.
2. **A cell is 8 bytes:** material, life, water (kg/m³) and heat. What can
   be read from water and heat is not a material: wet wood is wood with
   water, slush is snow partly melted, frozen soil is soil below zero.
3. **Heat is energy for what is made of water.** Such a cell keeps its
   specific enthalpy, so melting and freezing take and give the real latent
   heat. Everything else keeps its temperature.
4. **Water is counted.** Every change keeps it, to the last unit; only
   snowfall brings some and steam takes some, and both are counted.
5. **Same seed, same calls, same world,** on every machine: `f32` with only
   `+ - * /` and comparisons, one seeded generator, fixed ticks of 1/60 s.
6. **Nature's numbers, bent where a game needs it.** One pixel is 1/24 m
   and time runs 240 times faster than outside. `water_speed` makes what is
   made of water take and give heat faster still (4 by default): at nature's
   pace a night of 216 s freezes nothing. `fire_speed` does the same for
   wood that dries, catches and burns (3).
7. **One node, `Matter2D`** (Add Node, CanvasItem): `size`, `seed`,
   `temperature`, `sun`, `snowfall`, `wind`, `water_speed`, `fire_speed`. It
   steps in the fixed step and draws one texture of its own. Luau puts, digs
   and presses matter in world positions, and asks what is there.
8. **Few uploads.** The changed rectangles are merged while one larger
   upload is cheaper than two small ones.

## Rounds

- **M1 (this one):** the crate with its rules, the node, its Luau methods,
  a guide.
- **M2:** bodies stand on it (a `TileCollider`, as the snow layer), a hero
  leaves tracks, saving, a world larger than the screen whose blocks sleep
  and catch up by the clock.
- **M3:** solid pieces of wood that push snow, float and break as they burn.
  A piece keeps its own pixels for good: a felled tree lies, is sawn and is
  saved as the tree that stood, cuts and branches included. Whole trees are
  such pieces (up to 36,000 pixels, 560 tall), with bark, twigs and needles
  as materials: a falling one is measured on a phone first.
- Then the game's yard moves onto it.

## Rejected

- *A compute shader:* not on WebGL 2, and the game must read the result back.
- *Threads:* not in the web player, and the order of the work would show.
- *Materials written in Luau, now:* a rule per material in Luau is too slow;
  a table of numbers is possible, and waits until a second game asks.
