# ADR-154: loose grains, a hundred thousand at once

Status: proposed 2026-12-29.
Move this page to the design notes' decisions page when it is accepted.

## Context

The rigid world is made for thousands of bodies of any shape. Sand, corn
or beads are another matter: a hundred thousand bodies, all alike, that
still have to weigh on a crate, turn a wheel and run through a gap.
`Matter2D` (ADR-153) is a world of live pixels on a grid; `Snowfall2D` and
the particles are drawn and push nothing.

The aim: 100,000 grains among a thousand nodes, scripts, joints and
lights, at 60 frames a second in a release build.

## Decision

- **`ember_physics::grains`**, a solver of its own beside the rigid one.
  It knows points and convex solids, no nodes and no units.
- One step, in this order: gravity; the **heap as a whole** answers with
  pressure and friction on a grid four grains wide (after Narain, Golas
  and Lin, 2010); each grain moves; a counting sort into cells one grain
  wide; overlaps are pushed apart; solids push the grains out; what a
  grain moved is its speed.
- The grid is what a pair-by-pair solver lacks. One pass over the
  contacts tells a grain of its neighbours only, and a heap is hundreds
  deep: without it sand was either crushed or thrown about, whatever the
  number of passes.
- **A body the grains push is told of the whole push, and gives way as its
  joints let it.** A wheel on an axle turns and does not move. Taken for a
  free body it "gave way" each step, the grains followed it, and five
  hundred lay in the place of one.
- Grains on top of a heap are pressed together by half their own weight,
  and one slower than what friction holds lies still. Without that a small
  heap ran flat in ten seconds.
- Work is cut in stripes of columns, on up to eight threads
  (`std::thread::scope`). Neighbouring stripes never write the same grain,
  and sums are made in the stripes' order, so **the outcome is the same
  bit for bit with any number of threads**.
- **`Grains2D`** is one node that holds them all. Scripts have
  `fill_grains`, `pour_grains`, `push_grains`, `blast_grains`,
  `remove_grains` and `count_grains`, in world positions.
- **`RenderingServer::draw_dots`** draws many circles of one picture in one
  batch; by default it is a sprite each.

## Measured

Apple M2 Pro, release, 1920 × 1080, no window, GPU done, 2,000 frames,
three runs, other programs busy:

| `crates/ember-player/hourglass` | |
|---|---|
| grains, nodes | 100,000 and 1,138 |
| mean, 95th and worst frame | 12.1, 13.7 and 15.8 ms |
| frames over 16.7 ms | none |
| physics, scripts, draw | 6.5, 0.8 and 2.3 ms |

On a busier computer (load 14), the same frames: mean 12.0, 95th 14.1 ms,
2.6 % over 16.7 ms, none of them late in all three runs.

In a real window on a 120 Hz screen, a full turn of the glass included:
120 frames a second for 40 seconds, the slowest frame 15.3 ms. The first
five seconds, while everything falls into place, had 33 late frames.

## Consequences

- It is an approximation. A heap in a trough weighs what it should to
  within about a quarter; a layer a few grains thin presses too little.
- `friction` is not an angle of rest to look up: more is steeper.
- A grain moves three widths a sub-step at most. Walls thinner than about
  four grains let fast ones through; `sub_steps` helps, at its price.
- A web page has one core for it. How many grains it takes there has not
  been measured.
- All grains of a node are one size.
