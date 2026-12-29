# ADR-153: Matter, a world of live pixels

Status: proposed 2026-12-29 (round M1 of the matter node, the first part of
M2: bodies, and the first part of M3: both touch each other).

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

9. **Bodies stand on it through the `TileCollider`** the tile maps and the
   snow layer use. The matter is told where the kinematic and rigid bodies
   are, makes ground in boxes of 32 pixels within 24 pixels of them, and makes
   a box again only when something changed in or beside it. Boxes nobody is
   near are dropped, so sleeping matter and matter without bodies cost
   nothing. In the rigid world each box is a static body of its own: a print
   beside a sleeping crate does not wake it. Matter still counts as one body
   for `body_entered`.
10. **The ground is smoothed, the picture is not.** Between two columns a step
   of 3 pixels or less (12 cm) is one surface, whose height is the mean of 7
   columns; a higher step has a side (see 14). A walker crossing bumps of one pixel
   moves less than 0.15 pixels up or down a step.
11. **Matter is a rough floor.** A contact up to 8 degrees steeper than
   `floor_max_angle` is a floor, and carries the body straight up: it stands
   still on slopes. Anything steeper pushes it sideways only, so nobody walks
   up a cliff on their speed. This holds for matter alone: other colliders
   behave as before.
12. **A foot stands where its print will be.** The rule for tracks: pressing
   makes one pixel of packed snow out of two, up to 3 times in fresh snow
   (under 175 kg/m³), once in settled snow and in what fell on a print, never
   past 700 kg/m³. The ground a body feels is already that much lower, so
   packing the snow never moves the body, and when it is done does not matter.
   That lets a walker leave prints a `stride` apart and not a furrow.
13. **Rays ask the pixels,** not the ground made for bodies: they meet matter
   everywhere, at the exact row. Areas do not see matter: with ground only
   near bodies their answer would depend on who stands by.
14. **A walker wades.** Snow falls round someone who stands still, and leaves
   him in a hollow whose loose edge is higher than a step. A kinematic body
   that stood on the floor and pushes against matter gets up an edge of up to
   `wade_height` (8 pixels, knee height, counted from where it last stood),
   1 pixel a step through snow and 2 on harder ground. It needs room for its
   shapes up there, and ground that one or two edge heights further on is no
   higher than the steepest floor would reach: that tells an edge from a steep
   heap. It stays on the floor meanwhile, and if the loose edge slips from
   under it, it keeps its height for some steps and then sinks a pixel a step.
   Where it cannot get up, it stands still: before, it trembled 1.3 pixels up
   and down against slopes of 55 to 65 degrees and was in the air in 3 steps
   of 10. It follows matter down by 2 pixels a step, so its feet stay on a
   slope. All of this is for matter alone.

15. **A tree is one body with a core.** `CarvableSprite` has a `core_mask`: the
   pixels that carry weight. Only they collide. The others (twigs, needles)
   snap where a rigid body pushes them into soil, stone, ice or packed snow,
   and one in four lies there as wood, never two on top of each other: piled
   up, a tree's own needles held its trunk in the air.

16. **The ground has warm earth below it.** The bottom of the box is held at
   `ground_temperature`, and ground put in cold air starts with a frost of
   `frost_depth`. Damp soil (120 kg/m³ of water) keeps its heat as water does,
   so its frost takes and gives latent heat, at `water_speed`. A pixel under
   snow then freezes 5 to 10 times slower than bare ground, by itself. The slow
   drift of such ground counts for a quarter when a block decides to sleep:
   otherwise it kept half the ground awake for a quarter of an hour. Frost
   deeper than about 30 pixels stops growing for that.
17. **Soil moves only when it was disturbed.** A pixel of soil is firm, cut (a
   spade or a slide took what was beside it) or loose. Only thawed, cut soil
   that is too steep or undercut gets loose, and cuts its neighbours as it
   goes: a slump grows until the slope rests at 3 in 4. So a scene's own cliffs
   stay, and flat ground thaws in peace. Small lumps of frozen soil and stone
   (up to 40 pixels) with nothing under them fall in one piece.
18. **What soil is fits in its `life` byte:** frost on it (3 bits, by
   8 kg/m³), thawed, loose, cut, and its layer (2 bits). A picture sampled
   by world position was the other way: poured soil would have changed colour
   as it fell, and layers follow the surface, not the height.

19. **Fires are lights of the node, not nodes.** Embers and flames are counted
   by block in passes that visit them anyway; blocks near each other are one
   fire. `Node::lights` lets a node give several lights to a `Darkness2D`: a
   wide one and a small strong one for each fire, so embers keep their painted
   colour. The flicker is part of the picture, never of the world.
20. **The sky tints snow in the shader.** Snow's pixels have an alpha of 254
   (lit top) or 253 (body), which nobody sees and a shader can read. The hour
   is then two colours of the draw: no pixel is made or sent again. With both
   tints white the plain sprite path is used.

21. **Matter tells what happened by one signal,** `matter_event(kind, at,
   amount)`, counted by kind and block and told four times a second at most.
   It is counted only while something is connected, and listening never changes
   the world: the same calls give the same world, heard or not. For this a
   falling drop keeps how far it fell in its `life`, always.

22. **Bodies are drawn into the cells.** `collision_mask` names the layers whose
   bodies matter meets; 0, none, is the default. What they cover is a material
   of its own that nothing can enter, so no rule of snow or water asks a second
   question, and a world without bodies pays nothing. A count beside the cells
   says how many bodies cover a pixel. Only a body that moved is drawn again.
   The mask is the matter's, and not a flag of each body, because that is how
   layers work everywhere: a hero is left out by the layer they are on.
23. **What a body moves into goes aside, all of it.** Snow under it is packed,
   snow in front goes to the nearest open pixels, up and to the sides; water
   goes to the lowest places of the surface beside the body, and comes back
   from the highest. Every pixel is moved, never made or dropped.
24. **Snow that gives way is no ground.** Whether a body rests on snow or goes
   through it is asked before the rigid step, from the snow's density, the
   body's speed and its weight. Snow that is too weak is left out of the
   ground, and slows the body by an impulse afterwards: its own mass, and the
   work of crushing it. That impulse never turns a body back, so pushed snow
   throws nobody. A first version pushed the snow out of the way of the next
   step instead: bodies caught on the edge of their own hole.
25. **Water lifts by what a body covers** below the level beside it, with drag
   and with the water it takes along. A body that hardly moves and is nearly
   level is brought to rest, and sleeps; sleepers look at the level every 4
   steps.
26. **Ice carries `5 h²` kg** (h in cm, a pixel is 4.2), for a body up to a
   metre wide, and in proportion above. That is the usual rule for ice, 3.5 to
   7. Above it the ice breaks after a second at most, sooner the more it is too
   much; from 0.7 on it creaks. Both are signals of the matter, because it is
   the ice that breaks. What floats does not stand on the ice that touches it.
27. **Loose soil goes aside as snow of 350 kg/m³ does,** and weighs its own
   1400. It is thrown, never tamped: soil has no density of its own to rise. A
   moved pixel keeps every bit it has, and moving it cuts nothing and tells no
   event. A body packs the soil under it only when it lies there: one that
   still falls (over 30 pixels a second) would harden it before it lands.
28. **A body never holds a frozen lump from its side or from above,** only from
   below, so no clod hangs on a sled. A body that rises lifts the whole lump.
29. **Materials have a saved code** (`saved_code` and `from_saved_code` in
   `mats.rs`) apart from their number in memory. Numbers in memory are in an
   order the rules need and move when a material is added; saved codes never
   change. A body's pixels are saved as air.
30. **A piece of ground knows where the ground goes on.** The ground is many
    solid pieces, and a rigid body that slid from one to the next met the side
    of the next one, inside the ground: it stopped, hopped or tumbled, on flat
    soil too. Each piece now carries the height of the ground past both its
    sides (`GroundEdge`). A side where the ground goes on pushes nothing,
    neither in a contact nor in the test for fast bodies; there the piece is
    one link of a chain and only its top holds. Open sides and walls push as
    before. Pieces also go on inside the matter over their block, so that
    nothing that falls along a wall lands on a hidden top.
31. **The stairs of a gentle slope are a straight line.** A step of one pixel
    is taken over up to 8 columns each side, half way to the next step at
    most. Not beside an edge or a wall, nor in loose snow and soil, which a
    body goes into.
32. **What slides on packed snow does not dig.** Up to 2 pixels of snow of 500
    kg/m³ or more under a sole stay, unless the body presses into them faster
    than such snow gives way.

Measured on an Apple M2 Pro, 780 × 360, release, the physics step alone (mean,
best of three runs):

| Yard | no body | a walker | and 8 crates |
|---|---|---|---|
| settled | 0.10 ms | 0.13 | 0.19 |
| with a fire | 0.40 | 0.45 | 0.58 |
| blizzard | 0.75 | 0.82 | 1.13 |
| thaw | 0.29 | 0.34 | 0.67 |
| everything stirred | 0.84 | 0.94 | 3.17 |

Bodies that hold matter back, 1024 × 512, the whole step (mean, and the worst
of a hundred):

| Scene | let through | held back |
|---|---|---|
| blizzard, 12 standing trees | 1.05 ms (1.5) | 0.51 ms (0.8): the crowns catch the flakes |
| an oak falls into 14 pixels of snow | 0.39 (0.8) | 0.93 (1.9); one step takes 3.6 |
| and lies there | 0.05 (0.1) | 0.06 (0.2) |
| 8 crates in a pond | 0.02 (0.1): they sink | 0.28 (0.5): they float |

Left as it is: a body that is not in `collision_mask` does not hold matter
back. Snow falls through it, and a load that buries it makes it climb out, 2
pixels a step. Tiles do not hold matter back. Ice feels each body by itself,
not a stack, and not how hard it lands. A sled leaves the snow on it behind. A
trunk over a whole pond, from bank to bank, is not lifted.

## Rounds

- **M1 (done):** the crate with its rules, the node, its Luau methods,
  a guide.
- **M2:** bodies stand on it and leave tracks (done); then saving, and a
  world larger than the screen whose blocks sleep and catch up by the clock.
- **M3:** solid pieces of wood that push snow and float (done), and break as
  they burn.
  A piece keeps its own pixels for good: a felled tree lies, is sawn and is
  saved as the tree that stood, cuts and branches included. Whole trees are
  such pieces (up to 36,000 pixels, 560 tall), with bark, twigs and needles
  as materials: a falling one is measured on a phone first.
- Then the game's yard moves onto it.

## Rejected

- *Collision for the whole world:* a blizzard changes every box of a yard that
  one hero walks in.
- *A box for each column of pixels:* a body catches on every step.
- *Steps of every collider handled in `move_and_slide`:* every game's bodies
  would change. Edges of matter are (14): no game stands on matter yet.
- *A compute shader:* not on WebGL 2, and the game must read the result back.
- *The core from how thick the wood is:* a tuft of needles is thicker than a
  young trunk; at one width a pine lay on its tufts, at the next its sawn
  trunk sank into the ground.
- *Threads:* not in the web player, and the order of the work would show.
- *Materials written in Luau, now:* a rule per material in Luau is too slow;
  a table of numbers is possible, and waits until a second game asks.
