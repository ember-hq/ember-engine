# Performance numbers: catch a slowdown before it ships

`make perf` plays a fixed set of scenes for a fixed number of frames and
writes how long their frames take and how much memory they use. Compared
with a baseline saved on the same machine, it fails when a change made a
case slower. It is not part of `make ci`: the numbers depend on the
machine (ADR-124). Since v0.5 it also says how many of a thing fit in a
frame, what a frame allocates, where the CPU's time goes and what single
calls cost (ADR-131), and it times a game of your own the same way
(`make perf-game`, or the bridge's `measure_game`).

## What is measured

Seventeen cases (`ember-editor perf --list`):

| Case | What it stresses |
|---|---|
| `sprites` (`perf/sprites`) | 4000 sprites, two textures, under a parent that turns |
| `lights` (`perf/lights`) | 600 normal-mapped sprites, 12 moving lights (4 with shadows), 24 occluders |
| `particles` (`perf/particles`) | 32 emitters, about 12,000 particles alive |
| `tilemap` (`perf/tilemap`) | a 512×256 TileMap with collision, the camera panning |
| `luau` (`perf/luau`) | 1500 scripted nodes moving each frame, one script doing table work |
| `ramp-sprites` (`perf/ramp`) | a ramp: 1000 to 50,000 sprites of one texture under a parent that moves |
| `ramp-movers` | a ramp: the same sprites, each moved every frame by one Luau script (the bunny test) |
| `ramp-nodes`, `ramp-deep` | ramps: 1000 to 100,000 plain nodes, right under one parent or in chains twenty deep |
| `calls` (`perf/calls`) | 2000 nodes whose script's callbacks do nothing (4000 calls a frame), and single calls between Luau and the engine, timed in loops |
| `micro` | small costs in Rust, no window: a signal's `emit` with 0, 1, 10 and 100 handlers, a node made and removed |
| `editor` | the editor on a game of 2000 sprites, the pointer over the view |
| `demo`, `platformer`, `litcheck`, `passcheck`, `parallaxcheck` | the kit games |

The `perf/` folders are small games: a Luau script spawns their nodes when
the scene starts. Open one in the editor (`make editor SCENE=perf/lights/scenes/main.escene`)
or play it (`make player PROJECT=perf/lights`) to see what is timed.

Each case runs in its own process with the window hidden, as
`ember-editor play` does: one physics step a frame, the same input and
random seed every time. A warm-up is played first (30 frames, more for
particles), then 300 frames are timed. Each case runs three times and
each number is the median.

| Column | Meaning |
|---|---|
| Mean frame, p95 frame, max frame | one frame, until the GPU has drawn it. p95: 95 frames out of 100 are at most this long |
| Over 16.7 ms | how many frames in a hundred took longer than a 60 Hz screen waits, so would be shown late |
| Mean work | the engine's frame on the CPU: scripts, physics, nodes, the renderer's calls |
| Open | building the scene before the first frame (the editor: opening the game) |
| Peak memory | the case's process at its biggest (not measured on Windows) |
| Draw calls | the renderer's guess of the GPU draw calls in the last frame (below) |
| Allocations a frame | what the frame's work asks the allocator for, and the kilobytes asked (below) |

*Over 16.7 ms* says what the mean hides: a game at 8 ms a frame with 2%
over stutters about once a second. Compared with a baseline that has it,
the column shows both (`2.0% (was 0%)`), but it never fails the
comparison: a case close to 16.7 ms goes from none to all on noise, and
the mean and the p95 already catch a case that got slower.

A frame much longer than its work is spent sending draws and on the GPU.

After the timed frames, 60 more are played with the profiler on
(ADR-099) and not timed: the table *Where the CPU's time goes* gives
their mean scripts, physics, process, UI and draw, and the slowest
script with its calls a frame. The profiler is off while frames are
timed, so it costs them nothing.

## Ramps: how many fit in a frame

A ramp is a scene whose script grows the tree in steps (1000, 2000,
5000… sprites) and holds each step for 90 frames. `perf` reads the steps
from the tree's size: a step is the frames where it holds, without the
first 15 (the tree settling after it grew). Each step gets its mean and
p95 frame, its share of frames over 16.7 ms and its mean work, and the
ramp one line:

```text
ramp-sprites: at 60 FPS, about 40600 nodes.
```

That is the node count whose mean frame is 16.7 ms, on the line between
the two steps round it (`more than N` when the last step still fits).
It is a frame with the GPU waited for, in a hidden window: a ceiling to
compare runs with, not a promise for a game, whose sprites also carry
scripts, physics and more than one texture. A ramp's row in the main
table, and what `--compare` checks, is its last step.

Each step also says what the program *held* at its last frame: the bytes
asked of the allocator and not given back (ADR-133). Under the table,
`A node holds about N bytes` is the last step's less the first's, over
the nodes between them. It is less than the process's memory, which also
has what the allocator keeps for itself and what the GL driver takes.

Two ramps differ only in who moves the sprites: `ramp-sprites` (their
parent) and `ramp-movers` (one Luau script, a `position` written for
each). The gap between them is what moving things from Luau costs.

## Allocations

`ember-editor`'s program counts what it asks the allocator for
(`alloc_count.rs`: the system's allocator with two counters in front),
and `perf` reads the counters round each frame's work. The column is the
mean of the timed frames: how many allocations, and the kilobytes they
asked for. Every allocation made through Rust counts, the Luau VM's
included; memory C code takes itself (the GL driver) does not. A
`realloc` counts as one allocation of the new size, so a list that grows
by doubling to 1 MB reads as about 2 MB.

Read it as a lead, not a verdict: many allocations a frame for few nodes
(`calls`: about three for each script call) or many kilobytes for few
allocations (a ramp: big lists built again each frame) show where to
look. `--compare` fails when the count grows past the tolerance and by
more than 50.

## Small costs

The `calls` case times single calls from Luau, during its warm-up: a
loop of 100,000 of the same call, timed with `perf.clock()`, the best of
five rounds, with the empty loop's own time taken off. The `micro` case
does the same in Rust for a typed signal's `emit` and for the tree's
bookkeeping. They are in the table *Small costs*, in nanoseconds, and
`--compare` checks each (past the tolerance and 5 ns).

`ember-editor perf`, `play` and `test`, and the editor's Play, stop a
script callback that runs for five seconds. The hook that does it counts
the turns of a Luau loop and reads the clock once in 64 (ADR-132): a
count for every turn, which `ember-player` and an exported game, with no
limit set, do not pay.

## A game of your own

```bash
make perf-game PROJECT=games/my-game
make perf-game PROJECT=games/my-game PERF="--scene scenes/night.escene --frames 600 --input tests/walk.input"
```

plays the game's main scene (or `--scene`) as a perf case: the same
table, three runs, the median. `--warmup N` sets the frames played
first (30), `--input` gives the player's hands (an input script, as for
`ember-editor play`), and `--baseline <file>` with `--save-baseline` or
`--compare` keeps the game's own baseline.

### Its slowest frames

A mean hides the one frame in a thousand a player feels. With `--game`,
the report ends with the ten slowest frames and where their time went:

```text
1 of 5000 frames over 16.7 ms in every run, 309 more in some runs only (a busy computer).

| Frame | Time    | Scripts | Physics | … | Slowest scripts                    |
| usual | 7.96 ms | 2.68 ms | 0.11 ms | … | `scripts/game.luau` 0.79 ms (2 calls) |
| 4587  | 19.9 ms | 9.47 ms | 5.80 ms | … | `scripts/game.luau` 7.56 ms (6 calls) |
```

Each run plays the same frames, so they are compared one by one. The
work is the same each time and another program can only slow it down: a
frame's time here is its fastest run's. A frame late in every run is the
game's doing; one late in some runs only is the computer's, counted
apart. Give it the three runs of the default, more on a busy computer:
with one, every slow frame looks like the game's.

A frame whose time is far above its parts' sum was slowed by something
else in every run: run it again on a quieter computer.

The parts come from one more run, played with the profiler on, so they
are not the timed runs' own: read them against the *usual* row, not to
the last tenth. *Frame* counts from the start of the game, the warm-up
included: it is the `[n]` `ember-editor play` prints, and the frame an
input script names. `ember-editor play <game> <scene> --input <file>
--frames 4587 --snap 4587` pictures it.

`--slow N` looks into N frames (up to 100), `--slow 0` into none and
saves the run. For the suite's cases it is off unless asked for
(`make perf PERF="--only demo --slow 5"`); ramps have no single frames
to look into.

### Its own numbers

A game's scripts add numbers of their own by printing them:

```luau
local t = perf.clock()
rebuild_forest()
print(string.format("perf: rebuild the forest %.2f ms", (perf.clock() - t) * 1000))
```

A printed line `perf: <name> <value> <unit>` is kept with the case, shown
in *Small costs* and compared with the baseline's number of that name.
A name printed more than once keeps its last value.

From an MCP client, the bridge's `measure_game` tool does one such run
on the open game and answers with the same numbers as JSON
(`crates/ember-editor/BRIDGE.md`): call it before and after a change.

## Draw calls: why a frame is slow on the GPU

Each GPU draw call costs a buffer upload, a pass and a pipeline, about
10 µs on an M2 Pro: a few hundred are a few milliseconds. The renderer
counts what starts one (`RenderStats`, ADR-126) and `perf` writes the
guess in the *Draw calls* column. To see the counts behind it, run one
case by hand:

```bash
target/release/ember-editor perf --case sprites --json /tmp/s.json --frames 30
# sprites: render, last frame: ~302 draw calls: 4000 draws, 4000 sprites (4000 placed)
#   in 302 batches, 0 under a model matrix, 301 texture switches, 0 material changes, …
```

What the renderer does to keep the count low (ADR-126), and what a game
can do:

- **Sprites of one texture go together.** Sprites wait in a queue and
  each joins the latest batch of its texture, unless it overlaps a
  sprite drawn after that batch. Sprites that do not overlap may change
  places; ones that overlap keep their order, so the picture is the same.
  A game whose sprites overlap in texture order (a crowd of mixed
  pictures, `perf/sprites`: flames over stones) still pays a draw call
  per run: put such pictures on one sheet and draw regions of it.
- **Turned and flipped sprites batch too.** Under a turning parent each
  sprite has its own model matrix; the renderer keeps the shared turn on
  the GPU and gives each sprite's move with its vertices.
- **Normal maps batch.** The relief pass draws normal maps with the
  same picture in one draw call.
- **What still breaks a batch:** another blend, a layer or a material
  (`material`, `flash`, `outline` draw each sprite with its own shader),
  a clip change, text and shapes between sprites, a light pass.

## Run it

```bash
make perf                                   # all cases, several minutes
make perf PERF="--only sprites,lights --runs 1"
```

It builds the editor in release first: debug numbers mean nothing (a
debug run says so). The table is printed and written to
`target/perf/perf.md`; `target/perf/results.json` has the same numbers.

`PERF="--backend headless"` times the same cases with nothing drawn
(ADR-135): no GPU, no window, the engine's own work only. Next to the
usual run it tells the engine's share of a frame from the backend's.
Each backend's numbers compare with its own baseline,
`perf/baselines/<machine>-<backend>.json`: wgpu's, the usual one, and
`headless`'s.

## Compare with the baseline

```bash
make perf-compare
```

This reads the baseline of this kind of machine,
`perf/baselines/<os>-<arch>-wgpu.json` (`macos-aarch64-wgpu` on an Apple
silicon Mac), and adds a column with each case's change. It fails (exit code 1)
when a case's mean frame grew by more than **25%** and by more than
0.25 ms, its p95 frame by more than **50%** and 0.25 ms, or its peak
memory by more than 25% and 16 MB. Two runs on one Mac differ by up to
about 15% in the mean and 30% in the p95, which rests on a case's 15
slowest frames; the slack keeps a 0.4 ms kit game from failing on noise.
Drawing 50% more sprites (6000 instead of 4000) fails it: +35%.

- `PERF="--tolerance 15"`: a tighter check.
- `PERF="--baseline perf/baselines/my-mac.json"`: another baseline file.
- `PERF="--machine my-mac"`: name this machine's baseline yourself (the
  default name only says the system and the processor kind, and an M1
  is not an M4). The table warns when the baseline's CPU is not this one.

## Save a new baseline

After a change that was meant to cost more (or that made things faster),
and before each release:

```bash
make perf-baseline
git add perf/baselines && git commit
```

Take the numbers on a quiet machine: plugged in, other apps closed. A
baseline is saved only when every case ran.

## When to run it

- Before each release: `make perf-compare`, then a new baseline, so each
  version has its numbers in the repository's history.
- On a change to the renderer, the scene loop, the script host, physics,
  tiles or particles.
- When adding a case to `SUITE` (`crates/ember-editor/src/perf.rs`):
  save new baselines.

## The web

```bash
make perf-web
```

plays the perf scenes and two kit games in headless Chromium and WebKit
with the browser matrix (`docs/guides/browser-matrix.md`), 60 frames each,
and keeps its table in `target/perf/web.md`. The times come from the
page's `window.__ember` (ADR-116). There is no web baseline: headless
browsers keep their own frame clock (WebKit's at 60 Hz, the frame never
shorter than 16.7 ms) and headless Chromium on a Mac draws WebGL in
software (SwiftShader), so compare a run with the one before it, on the
same machine, by eye. *Work* (the game's own time) is the steadier
number.
`PERF_BROWSERS=chromium,firefox,webkit` adds Firefox where it starts
(not headless on macOS 27).

## A game's own numbers: `perf` in Luau

A script reads where its frames' time goes with `perf.frame()` (ADR-099):
`total`, `scripts`, `physics`, `process`, `ui` and `draw` in milliseconds,
`draw_calls`, `nodes` and `fps`, plus `perf.scripts(n)` and
`perf.slowest()`. The first read turns the profiler on and gives zeros;
from the next frame each read gives the last frame drawn. It reads the
same in the player, the editor's Play, and `ember-editor play` and
`render`, so a script can log its own cost in a headless run:

```luau
if time.frame() % 30 == 0 then
  local f = perf.frame()
  print(string.format("frame %.2f ms: scripts %.2f, draw %.2f, %d calls",
    f.total, f.scripts, f.draw, f.draw_calls))
end
```

```bash
ember-editor play games/my-game --frames 120 | grep "frame "
```

`fps` in a headless run is how fast the frames were played, not a
screen's rate. Before 0.5 a pixel-art canvas (`sharp_pixels`) with a
snapped, smooth-scrolling camera read zeros for everything but `draw`:
such a frame is drawn in two passes and the profiler closed a frame after
each. It now closes one frame with both passes' draws.

## Known limits

- A ramp's steps grow by a factor of two to five, and what fits at 60
  FPS is read on a straight line between two of them: where the cost
  grows faster than the count, the true number is lower than the line
  says.
- The allocation count is the editor program's; `ember-player` does not
  count.
- The draw call guess counts the breaks the renderer knows of; text and
  shapes are not seen, so a UI (the `editor` case) sends more than it
  says.
- Waiting for the GPU every frame stalls its pipeline, so *frame* is a
  little longer than a game pays. It is the same on every run, which is
  what a comparison needs.
- The editor case uses the editor's own UI at 1440×900 with no theme or
  font loading; it times the editor's frames, not its start-up.
- CI does not run it. Its machines are shared and have no GPU.
