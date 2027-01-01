# ADR-153: Matter, a world of live pixels

Status: proposed 2026-12-29 (rounds M1 and M2 of the matter node: the matter,
bodies, a world larger than the box, saving; and the first part of M3: bodies
and matter touch each other).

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
   `matter_wade_height` (8 pixels, knee height, counted from where it last stood),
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
   stay, and flat ground thaws in peace. Frozen soil that is cut free falls in
   one piece (38).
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
30. **The box is a window (`scrolls`).** It moves by whole blocks. The cells
   slide in memory, so the rules, the ground and the rays know nothing of it
   and boxes with walls run the same code at the same speed. The picture does
   not slide: a block keeps its place in the texture, which is drawn in up to
   four pieces, so only blocks that come in are drawn and sent again. The keys
   of the ground's boxes are places in the world, so ground that stays is not
   made again.
31. **New ground is asked for** with `matter_needed`, as tile maps ask for
   chunks, and filled in as it was when the world began. While a handler
   fills, only the part it was asked for can change.
32. **A sleeping edge.** The outer blocks left, right and below are held but
   not stepped, and what enters them comes to rest: that hides new ground
   coming in, and nothing dams or piles up against a wall. The top needs none.
   Water that runs in for minutes backs up in the end: letting it go would
   need a ledger of water below and beside the world.
33. **Blocks that were away catch up from sums, not steps.** One clock adds up
   the ticks, the degrees above and below zero, the sun, the clear nights and
   the snow. The cold of the hours when the sun melts snow is told from the
   rest: it takes from what the sun gives, and freezes nothing later. (Spent
   one after the other, the two left a line of water and ice on all snow after
   a cold sunny day.) A block's share is the difference since it slept; each
   column burns down, is snowed on, melts, freezes and settles by it, once, and
   meltwater soaks into the snow under it. Where snow melts as the block comes
   back, the cold comes first, or the last sun would find ice. Heat goes
   through its ground in at most 18 long steps, each worked out for the whole
   column at once (implicitly, with the latent heat of its water), from the
   air above and the warm earth below. Catching up tells no events and moves
   no ground.
34. **Only what differs is saved** (ADR-092). A block differs when it was
   written to (put, dug, trodden, littered), when the places of what is solid
   and not made of water changed, or when its water is not what it was filled
   with and the snow since can explain. Weather alone is no difference: it is
   worked out again. Blocks are packed by an adaptive range coder of our own,
   water exactly, heat in half degrees, and written as text. Materials are
   written by their saved code (point 29).
35. **Ground belongs to its place in the world**, not in the box: grain, ends
   of layers, stones and the unevenness of the frost come from the world's
   coordinates and the seed. While a part is filled the box remembers what is
   put in each column, also above the part, so depth, and with it frost and
   layer, does not depend on which part comes first. New ground gets the
   weather of the world's first step.
36. **Bodies go with the cells.** What a body covers is kept in the box's pixels
   and slides with them, so one that lies still is not drawn again: it does not
   jump, shed its snow or wake. What of it is outside the box is nowhere. A
   block that leaves keeps air where a body was, and a body that comes in,
   whole or more of it, is drawn again before the block it is in catches up, so
   the snow of the days away lies on the roof and not in the house. A body out
   of the box floats on the water it floated on. Its ground's heights are rounded
   to a 256th of a pixel: their last bits depend on where the box is, and ground
   that looks new wakes what sleeps on it.
37. **A body that moves writes.** What it pushes is a change to save. What makes
   way for a body at rest is not: it does so again after a load. So a wood of
   standing trees costs a save nothing.
38. **What is cut free falls in one piece, whatever its size** (`lumps.rs`):
   frozen soil with the stones, ice and loose pockets in it, and what lies or
   stands on it. It moves down by whole columns inside the matter and does not
   turn. A body for each lump would have tumbled, but it would have to be cut
   out of the ground and laid back into it, for lumps of any size.
   - **Looked for only after a cut**: where something stiff was dug, thawed,
     melted or burnt away, or a woken pixel has nothing under it. The search
     goes down first, so ground on ground answers within a few pixels. It looks
     at 16,384 pixels a step at most and goes on in the next.
   - **Held** is what lies on anything but air and water, what is joined to such
     ground, and what reaches the end of the stepped part or ground not filled
     in yet; that is asked again when the box moves. A bridge or ledge two
     pixels thick or more stays, however long, until it thaws. A link one pixel
     thin holds 60 pixels and no more.
   - **Built wood and stone keep their rule:** they hold a lump and never fall by
     themselves. Only what stands on nothing but the lump goes down with it.
   - **Soft earth hangs from it.** Thawed soil that nothing loosened is searched
     too, from the crust down. Where any of it rests on the ground, on a narrow
     pillar too, it holds the crust; where it rests on nothing it falls with the
     crust. It does not hold a crust from its side or from above. Without frozen
     soil in it there is no lump, and it slumps as in 17.
   - **It beds in.** Where it lands on soft earth with half of its columns or
     less, those points are pressed aside into the gaps, 6 pixels at most.
   - Water it sinks into rises beside it, loose snow is pressed to 500 kg/m³.
     On a body it lies as in 28; a body stuck in the lump does not hold it.
39. **The sun melts snow with what the air leaves of it.** Snow takes in a
   quarter of the sun and gives the air 10 W/m² for each degree it is warmer.
   The heat steps take only what loose snow lets through, down to a tenth of
   that, so the surface pixel loses the rest as the sun warms it. At -6.5 °C
   and 370 W/m² that leaves 27 of 92 W/m², as on real snow: 2.8 kg/m² in ten
   hours, a row of snow at `water_speed` 4. Before, all 92 melted. A catch-up
   counts the same. Not counted: heat rays of the snow and sublimation, which
   take more, and warm air on loose snow, which gives too little.
40. **The bed of a pond is filled in soaked, not frozen.** The water over it
   never froze through, so neither did the bed. It holds what sinking water
   leaves at rest, 400 kg/m³ and 60 less each pixel down, or it would drink a
   tenth of the pond and leave a gap under the ice. The box finds beds when a
   part is filled, from what was put in each column.
41. **A piece of ground knows where the ground goes on.** The ground is many
    solid pieces, and a rigid body that slid from one to the next met the side
    of the next one, inside the ground: it stopped, hopped or tumbled, on flat
    soil too. Each piece now carries the height of the ground past both its
    sides (`GroundEdge`). A side where the ground goes on pushes nothing,
    neither in a contact nor in the test for fast bodies; there the piece is
    one link of a chain and only its top holds. Open sides and walls push as
    before. Pieces also go on inside the matter over their block, so that
    nothing that falls along a wall lands on a hidden top.
    A piece also knows how far down the ground beside it goes. Under that its
    side is open: the wall of a cave. What touches a piece from below is under
    a roof, not buried: only a body whose middle is in a piece comes out at its
    top. Without this a crate that leaned half a degree against a roof went up
    through it, and one under a crust that had just landed did; a walker who
    walked against the end of a tunnel, or a wall with its foot at certain
    heights, came out on top of the ground.
42. **The stairs of a gentle slope are a straight line.** A step of one pixel
    is taken over up to 8 columns each side, half way to the next step at
    most. Not beside an edge or a wall, nor in loose snow and soil, which a
    body goes into.
43. **What slides on packed snow does not dig.** Up to 2 pixels of snow of 500
    kg/m³ or more under a sole stay, unless the body presses into them faster
    than such snow gives way.

A move of the box measured on an Apple M2 Pro, 1024 × 512, over layered
ground, release:

| | mean | most |
|---|---|---|
| sliding the cells, one block sideways | 0.34 ms | 0.61 |
| the same with a move up or down | 0.64 | 1.28 |
| filling the new blocks, in Rust | 0.64 | 5.1 |
| drawing the new blocks | 0.30 | 1.1 |
| the step after it, with the catching up (0.45 without) | 1.2 | 4.7 |
| a whole frame with a move, a runner in a settled valley | 0.70 | 1.7 |
| the pass after it in a wood, 11 trees of 26,000 pixels, sideways | 2.5 | 3.5 |
| the same up or down, where the trees stand out of the box above | 5.6 | 10 |

A ring buffer for the cells would save the 0.3 ms every 64 pixels, and pay for
it with a wrapped index in every loop of every step.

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
- **M2 (done):** bodies stand on it and leave tracks; saving, and a world
  larger than the screen whose blocks sleep and catch up by the clock.
- **M3:** solid pieces of wood that push snow and float (done), and break as
  they burn.
  A piece keeps its own pixels for good: a felled tree lies, is sawn and is
  saved as the tree that stood, cuts and branches included. Whole trees are
  such pieces (up to 36,000 pixels, 560 tall), with bark, twigs and needles
  as materials: a falling one is measured on a phone first.
- **M4 (done):** wood that is laid down, not built. It keeps the colours of its
  picture in the spare bits of its cell (63 tones a world, saved with it), falls
  by what is under it, takes a spark only as tinder, and goes out alone, on snow
  and when it is wet.
- Then the game's yard moves onto it.

## Rejected

- *Saving every block that changed:* snow falls everywhere, so that is all of
  them.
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
