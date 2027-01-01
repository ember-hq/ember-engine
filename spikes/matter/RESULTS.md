# How many pixels can be alive?

Measured on 2026-12-29 with the crate in this folder. Times are in milliseconds
for one tick, as **mean / p95 / worst**. The goal is a quarter of a 60 FPS
frame: **4.2 ms**.

## The answer so far

- On this Mac, natively and in a browser, the settled yard, the fire, the
  blizzard and the thaw fit in 4.2 ms at p95 at every size tried, up to
  1280x720. Only two worst ticks went over it: 4.5 ms (fire, 780x360, browser)
  and 4.4 ms (blizzard, 1280x720, Node with SIMD).
- The scene with everything stirred does not fit at any size. It is a limit
  and not a yard: 40% of all pixels move each tick.
- On an iPhone (in the Claude app, one 70 second run, SIMD build) the normal
  scenes fit at 640x360 and 780x360. 1024x512 is borderline: the blizzard
  averages 4.08 ms. At 1280x720 the blizzard does not fit (5.25 ms).
  Long play, when the phone heats up, is not measured.

Pixels of the stirred scene that fit in 4.2 ms, from the 1024x512 runs:

| target | by the mean | by p95 |
|---|---|---|
| Native, this Mac | 153,000 | 145,000 |
| Node, SIMD wasm | 132,000 | 125,000 |
| Node, plain wasm | 134,000 | 129,000 |
| Browser pane, SIMD wasm, upload calls included | 133,000 | 124,000 |
| iPhone, upload calls included (scaled from 640x360) | 128,000 | not known: its clock steps 1 ms |

These are pixels in a world where everything is awake. A yard is mostly asleep,
so its size can be several times larger.

## One tick: movement, heat and colours together

Heat runs one tick in 4, a quarter of the blocks each tick.

| scene | size | native | Node, SIMD | Node, plain | browser, SIMD |
|---|---|---|---|---|---|
| settled yard | 640x360 | 0.06 / 0.07 / 0.12 | 0.08 / 0.09 / 0.11 | 0.09 / 0.10 / 0.18 | 0.10 / 0.20 / 0.20 |
| yard with a fire | 640x360 | 0.27 / 0.31 / 0.39 | 0.36 / 0.41 / 0.56 | 0.39 / 0.48 / 0.55 | 0.42 / 0.50 / 0.60 |
| blizzard | 640x360 | 1.06 / 1.26 / 1.43 | 1.33 / 1.57 / 1.68 | 1.37 / 1.62 / 1.72 | 1.25 / 1.40 / 1.60 |
| thaw | 640x360 | 0.26 / 0.32 / 0.46 | 0.37 / 0.45 / 0.50 | 0.40 / 0.51 / 0.57 | 0.45 / 0.60 / 0.60 |
| everything stirred | 640x360 | 6.15 / 6.75 / 7.04 | 7.07 / 7.51 / 7.83 | 7.04 / 7.50 / 7.66 | 6.70 / 7.30 / 7.40 |
| settled yard | 780x360 | 0.08 / 0.12 / 0.15 | 0.11 / 0.16 / 0.20 | 0.12 / 0.17 / 0.24 | 0.23 / 0.70 / 1.00 |
| yard with a fire | 780x360 | 0.52 / 0.64 / 0.86 | 0.68 / 0.82 / 0.94 | 0.73 / 0.88 / 0.96 | 1.20 / 2.70 / 4.50 |
| blizzard | 780x360 | 1.28 / 1.51 / 1.68 | 1.56 / 1.77 / 1.99 | 1.65 / 1.96 / 4.18 | 1.73 / 2.30 / 4.00 |
| thaw | 780x360 | 0.36 / 0.45 / 0.56 | 0.48 / 0.60 / 0.76 | 0.52 / 0.67 / 0.79 | 0.87 / 1.80 / 3.50 |
| everything stirred | 780x360 | 7.51 / 8.30 / 8.65 | 8.61 / 9.40 / 9.85 | 8.71 / 9.33 / 9.61 | 8.40 / 9.20 / 9.40 |
| settled yard | 1024x512 | 0.11 / 0.13 / 0.14 | 0.16 / 0.20 / 0.32 | 0.17 / 0.20 / 0.27 | 0.55 / 1.00 / 1.30 |
| yard with a fire | 1024x512 | 0.63 / 0.76 / 0.93 | 0.82 / 0.93 / 1.11 | 0.91 / 1.12 / 1.22 | 1.36 / 3.20 / 3.90 |
| blizzard | 1024x512 | 1.82 / 2.34 / 2.62 | 2.25 / 2.80 / 3.18 | 2.39 / 2.96 / 3.23 | 2.53 / 3.00 / 3.40 |
| thaw | 1024x512 | 0.50 / 0.61 / 0.71 | 0.69 / 0.85 / 0.98 | 0.74 / 0.92 / 1.06 | 1.29 / 1.70 / 3.80 |
| everything stirred | 1024x512 | 14.42 / 15.22 / 18.89 | 16.70 / 17.61 / 18.24 | 16.39 / 17.13 / 17.43 | 16.55 / 17.70 / 18.00 |
| settled yard | 1280x720 | 0.12 / 0.14 / 0.30 | 0.15 / 0.18 / 0.26 | 0.17 / 0.21 / 0.34 | 0.30 / 0.50 / 0.80 |
| yard with a fire | 1280x720 | 0.89 / 1.09 / 1.44 | 1.16 / 1.40 / 1.68 | 1.36 / 1.71 / 2.16 | 1.74 / 2.40 / 2.80 |
| blizzard | 1280x720 | 2.41 / 3.10 / 3.42 | 2.96 / 3.79 / 4.42 | 3.09 / 3.97 / 4.17 | 2.85 / 3.20 / 3.40 |
| thaw | 1280x720 | 0.78 / 0.96 / 1.41 | 1.00 / 1.15 / 1.31 | 1.12 / 1.33 / 1.50 | 1.22 / 1.40 / 1.50 |
| everything stirred | 1280x720 | 26.77 / 28.50 / 29.36 | 30.78 / 32.55 / 37.21 | 31.08 / 32.87 / 38.57 | 31.37 / 33.40 / 36.00 |

The browser column also has the texture upload calls: 0.10 to 0.47 ms mean when
stirred, 0.12 ms or less in the other scenes. Those calls return before the
graphics card is done. Sending and drawing the whole 1024x512 texture and
waiting for one pixel back took 3.84 / 5.00 / 5.10 ms.

### iPhone

Means only: the phone's clock steps 1 ms, so its p95 and worst are coarse.
Upload calls are included. Screen 375 x 812 at 3x, 2026-12-29.

| scene | 640x360 | 780x360 | 1024x512 | 1280x720 |
|---|---|---|---|---|
| settled yard | 0.37 | 0.63 | 0.61 | 0.75 |
| yard with a fire | 1.55 | 2.55 | 1.98 | 3.11 |
| blizzard | 2.89 | 3.55 | 4.08 | 5.25 |
| thaw | 1.71 | 2.15 | 2.01 | 2.56 |
| everything stirred | 7.57 | 9.79 | 19.79 | 38.75 |

Upload is about half of a blizzard tick (1.80 of 3.55 ms at 780x360). A whole
1024x512 texture, waiting for the graphics card: 5.53 ms mean, 6 ms worst.

## The parts, native, 640x360

| scene | movement | heat | cells to RGBA |
|---|---|---|---|
| settled yard | 0.00 / 0.00 / 0.00 | 0.06 / 0.07 / 0.12 | 0.00 / 0.00 / 0.00 |
| yard with a fire | 0.04 / 0.05 / 0.07 | 0.21 / 0.25 / 0.34 | 0.01 / 0.02 / 0.04 |
| blizzard | 0.34 / 0.41 / 0.49 | 0.45 / 0.53 / 0.74 | 0.27 / 0.33 / 0.44 |
| thaw | 0.01 / 0.04 / 0.05 | 0.23 / 0.27 / 0.38 | 0.02 / 0.04 / 0.06 |
| everything stirred | 3.64 / 4.12 / 4.30 | 0.87 / 1.01 / 1.15 | 1.64 / 1.83 / 2.06 |

## How often heat runs, native, 640x360

Heat's mean / p95 / worst, and in brackets the mean of the whole tick.

| scene | each tick | 1 in 2 | 1 in 4 | 1 in 8 |
|---|---|---|---|---|
| settled yard | 0.23 / 0.27 / 0.41 (0.23) | 0.12 / 0.14 / 0.20 (0.12) | 0.06 / 0.07 / 0.11 (0.06) | 0.03 / 0.04 / 0.08 (0.03) |
| yard with a fire | 0.85 / 1.00 / 1.11 (0.92) | 0.43 / 0.53 / 0.62 (0.50) | 0.22 / 0.29 / 0.38 (0.28) | 0.10 / 0.15 / 0.20 (0.14) |
| blizzard | 1.80 / 2.16 / 2.36 (2.41) | 0.90 / 1.08 / 1.21 (1.51) | 0.45 / 0.55 / 0.67 (1.05) | 0.23 / 0.29 / 0.37 (0.84) |
| thaw | 0.94 / 1.11 / 1.24 (1.00) | 0.48 / 0.58 / 0.65 (0.52) | 0.24 / 0.31 / 0.43 (0.28) | 0.12 / 0.16 / 0.23 (0.15) |
| everything stirred | 3.28 / 3.68 / 3.98 (8.48) | 1.72 / 1.92 / 2.06 (6.89) | 0.86 / 0.98 / 1.03 (6.00) | 0.42 / 0.50 / 0.63 (5.59) |

The snow left during a thaw was the same to one pixel in about 4,000 at all
four rates (test `how_often_heat_runs_changes_little`).

## Method

- 8 bytes a cell; 64x64 blocks, each with a changed rectangle; one thread.
- 300 ticks to warm up, then 300 timed (150 in the browser, at most 60 a
  second). Native and Node: the run with the lowest mean of three. Browser: one
  run.
- In "everything stirred", 2% of the world's cells are swapped at random before
  each tick, outside the timing.
- Again: `cargo run --release --bin bench sizes` (or `heat`),
  `sh web/build.sh`, `node web/node.mjs bench simd` (or `plain`, or `hash`).

## Machine and load

Apple M2 Pro, 16 GB, macOS 27.2, rustc 1.100.1, Node 22.13.1, the Claude app's
browser pane (Chrome 156). The Mac was in use, with an editor build going on in
another folder. Compiler activity was logged every 3 s; a run that overlapped
any was thrown away and repeated.

| run | time | 1-minute load | compilers |
|---|---|---|---|
| native, sizes | 15:16 to 15:18 | 4.2 to 6.2 | none |
| native, heat rates | 15:18 | 4.4 to 6.1 | none |
| Node, SIMD | 15:18 to 15:20 | 4.0 to 4.9 | none |
| Node, plain (second try) | 15:25 to 15:27 | 5.3 to 6.7 | none |
| browser | 15:23 to 15:25 | 9.5 falling to 5.7 | none |

So it was never idle. The browser started while the load was still falling, and
its p95 and worst for the light scenes at 780x360 and 1024x512 are higher than
at 1280x720, which came last: read those as noisy. Its clock steps by 0.1 ms.

## What the tests hold

- Same seed, same world, after 600 ticks of all five scenes at 640x360: native
  (arm64), plain wasm and SIMD wasm gave the same hash. Heat is `f32` with only
  `+ - * /`, not fixed-point. Native x86 was not tried.
- Water is conserved to the last unit, with steam and snowfall counted.
- Snow at rest costs nothing: no cell looked at, none heated.
- A puddle 4 cm deep freezes at -20 degrees in 13,785 ticks and melts at +20 in
  13,483: nearly 4 minutes of play each, about 15 hours of the game's clock.

## Not measured, not in it

- A phone, Safari, Firefox, and a machine that gets hot over a long session.
- Light, tools and bodies that push matter, sound, and the rest of the game.
- Whether heat as a whole is conserved. It is not exact: blocks take turns, and
  light cells have their step limited to stay stable.
- Air is a stand-in: it holds ten times real air's heat and returns to the
  outside temperature by itself.
- Soil does not soak up water, packed snow is made only by a call (`press`), and
  loose ice falls only as single pixels.
- The engine's own `update_texture`: the upload was measured with bare WebGL2.
