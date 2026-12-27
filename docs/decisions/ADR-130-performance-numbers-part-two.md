# ADR-130: Performance numbers, part two: ramps, allocations, the CPU's parts, small costs, any game

Status: proposed 2026-12-27 (engine v0.5, round Q11).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

`make perf` (ADR-124) says how long a fixed scene's frames take and fails
when one gets slower. An outside review of 0.4.3 asked for more: a
benchmark base (sprites at 60 FPS, node counts, signal and Luau call
costs, a frame's parts, allocations a frame), then an optimization plan
ending in a second renderer. The review did not know of ADR-124 and
ADR-126, and its performance claims were guesses, as it said itself. We
took its first part only: measure, then let the numbers choose the work.

What ADR-124 could not answer:

- **How many fit.** Each stress scene has one size. "4000 sprites take
  3.8 ms" does not say where 60 FPS ends.
- **Where the CPU's time goes.** *Work* is one number; the profiler
  (ADR-099) knows its parts but `perf` did not ask it.
- **Allocations.** Nothing counted them.
- **Single calls.** A signal's `emit`, a property written from Luau, a
  callback into a script: too small to see in a frame.
- **A game of one's own.** Only the suite's cases could be timed, and an
  MCP client could not ask for a number at all.

## Decision

1. **Ramps.** A new kind of case: a scene whose script grows the tree in
   steps and holds each for 90 frames. `perf` reads the steps from the
   tree's size after each frame (a step is a run of frames where it
   holds, at least 25 long, without its first 15) and gives each step's
   mean and p95 frame and mean work. *At 60 FPS* is the node count whose
   mean frame is 16.7 ms, on the line between the two steps round it,
   rounded down to the hundred; `more than N` when the last step fits,
   `fewer than N` when the first does not. The harness and the script
   share no schedule: the script may grow over several frames (2500
   nodes a frame, so that no callback runs long), and those frames belong
   to no step. A ramp's own numbers (what the main table shows and
   `--compare` checks) are its last step's.

   Four ramps, one game folder (`perf/ramp`, a scene each):
   `ramp-sprites` (1000 to 50,000 sprites of one texture, scattered and
   overlapping, under a parent that moves), `ramp-movers` (the same,
   each moved every frame by one Luau script: the bunny test),
   `ramp-nodes` (1000 to 100,000 plain `Node2D`s under one parent that
   moves) and `ramp-deep` (the same count in chains twenty deep).
2. **Allocations a frame.** `ember-editor`'s binary installs a counting
   allocator (`alloc_count::Counting`: the system's, with two relaxed
   atomic counters in front), and `perf` reads the counters round each
   frame's work. A case gives the mean count and kilobytes of its timed
   frames. Always on, in the editor's program only: the players do not
   carry it, and a program that did not install it reports nothing. It
   needs `unsafe` (`GlobalAlloc`), each call passed on unchanged to
   `System`. A `realloc` counts as one allocation of the new size.
3. **The CPU's parts.** After the timed frames a case plays 60 more with
   the profiler on, not timed, and gives their mean scripts, physics,
   process, UI and draw, and the five slowest scripts with their calls a
   frame. Timed frames stay unprofiled, so the baselines do not move.
4. **Small costs.** Two cases of numbers only. `micro` (Rust, no window)
   times a typed signal's `emit` with 0, 1, 10 and 100 handlers, in a
   tree stepped once with the mock servers, and a node made, attached
   and removed on a bare tree: a loop sized to two milliseconds, 21
   rounds, the median. It checks that every handler heard every emit.
   `calls` (`perf/calls`) times calls from Luau during its warm-up, with
   `perf.clock()`: an empty loop, a Luau call, `time.frame()`, `vec2`,
   a property read and written, `get_node`, a script signal, `tree.new`
   with `free`; the best of five rounds, the empty loop's time taken
   off. Its timed frames are 2000 nodes whose script's `process` and
   `physics_process` do nothing: 4000 callbacks a frame. We wrote the
   loops ourselves instead of adding criterion: the numbers then live in
   the same `results.json`, baseline and comparison as the frames, and
   no dependency is added.
5. **Numbers from a game's scripts.** A line a script prints as
   `perf: <name> <value> <unit>` is kept with the case (`numbers`), the
   last value of a name. This is how `calls` reports, and any game can.
6. **Compared.** `--compare` now also fails when a case's allocations a
   frame grew past the tolerance and by more than 50, or a number past
   the tolerance (and 5 ns for nanoseconds). The baseline's format stays
   1: the new fields are optional and an old baseline still reads.
7. **Any game.** `ember-editor perf --game <folder> [--scene s]
   [--input file] [--warmup N]` (`make perf-game PROJECT=…`) times a game
   folder as a case: three runs, the median, the same tables. Its
   baseline is wherever `--baseline` says.
8. **`measure_game` on the bridge.** The MCP server gets one tool more.
   The editor starts its own program with `perf --game` on the open
   game (one run, 30 to 1200 frames, at most 50 s), from a thread, and
   answers with the case's JSON and the game's errors and warnings. It
   plays what is saved; the editor's own Play is not touched. The
   bridge's promises (ADR-103) hold: no shell, the game's scripts in
   their sandbox as Play runs them, and an input script must be a file
   of the game folder. The name is not `profile_game`: the bridge's
   tests refuse a tool whose name holds `file`.

Not done, on purpose: a second renderer (wgpu), culling on the GPU,
passes run in parallel, another way to store nodes. None is asked for by
a number below; the first two would also replace what macroquad gives
the web and the phones.

## Consequences

M2 Pro, release, median of 3 runs (the machine not quiet: every case's
frame was 0.2 to 0.5 ms longer than in the baseline of the same morning,
and so was the unchanged `main` build run beside it).

How many fit in a frame at 60 FPS:

| Ramp | At 60 FPS | Mean frame at the last step | Where its work goes there |
|---|---:|---:|---|
| `ramp-sprites` | about 41,200 sprites | 20.1 ms at 50,000 | draw 13.3 ms, process 3.0 ms; one draw call |
| `ramp-movers` | about 6,700 | 566 ms at 50,000 | scripts 542 ms |
| `ramp-nodes` | more than 100,000 nodes | 14.5 ms at 100,000 | draw 13.2 ms (nothing is drawn) |
| `ramp-deep` | more than 100,000 | 14.8 ms at 100,000 | draw 13.8 ms |

Small costs:

| What | Each |
|---|---:|
| A typed signal's `emit`: 0, 1, 10, 100 handlers | 13, 57, 234, 2356 ns |
| A `Node2D` made, attached, removed (bare tree) | 112 ns |
| Luau: one loop turn / a Luau call | 20 ns / 45 ns |
| Luau to engine: `time.frame()` / read / write `node.position` | 46 / 78 / 92 ns |
| Luau to engine: `node:get_node("Child")` | 378 ns |
| A script signal to one Luau listener | 422 ns |
| `tree.new("Node2D")` and `free` | 586 ns |
| Engine to Luau: an empty callback | 230 ns |

The demo game ("Let's Make Some Firewood", its first morning played by
`tests/tutorial.input`, 2440 frames, one run): mean frame 6.9 ms, p95
11.0 ms, worst 16.6 ms; work 5.1 ms (draw 3.4, scripts 1.7); 1446 nodes,
about 200 draw calls, 6700 allocations a frame.

What the numbers found. None is fixed in this round: this one only
measures. Findings 1 and 2 are fixed in round Q12 (ADR-131), which has
the numbers after; the table above is the *before*.

1. **Writing a property of many nodes from Luau is quadratic.**
   `NodeTree::touch` keeps the nodes a script wrote to in a list and
   looks through it at every write. `ramp-movers` shows it: 1.8 ms for
   1000 sprites, 29.7 ms for 10,000, 566 ms for 50,000. Tried with a set
   beside the list (not kept): 43.6 ms for 50,000, the ramp a straight
   line, about 19,100 sprites at 60 FPS instead of 6,700.
2. **The script time limit costs every loop turn.** The hook that stops
   a callback after five seconds reads the clock at each turn of a Luau
   loop and each call: an empty loop turn takes 20 ns, and 8 ns when the
   clock is read every 1024th time (tried, not kept). Only where the
   limit is set: `perf`, `play`, `test`, the editor's Play; not
   `ember-player`.
3. **The draw pass costs per node even when nothing is drawn:** 13 ms
   for 100,000 plain nodes, and about 630 bytes asked of the allocator
   per node each frame, in a few dozen big allocations (lists built again
   each frame). Peak memory is 1.4 GB for 100,000 plain nodes.
4. **Script callbacks allocate.** `calls` makes about 8000 allocations a
   frame for 4000 empty callbacks (two each), `luau` 17,100 for 3000;
   a property written from Luau makes one (`ramp-movers`: 50,100 for
   50,000 writes). The engine also calls into the script host for a
   callback the script does not define.
5. **A signal's `emit` is cheap** (57 ns to one handler, about 23 ns a
   handler more), though it builds a list of its handlers each time.
   Not worth a change before a game shows it.
6. **The review's ceilings did not hold.** It expected fewer than 10,000
   sprites at 60 FPS with macroquad: 41,200 are measured. Its targets for
   0.5 (10,000 sprites, a frame under 16 ms with draw under 4 ms for the
   reference scenes) are met by every case but the two ramps' last
   steps.

`make perf` takes several minutes instead of one. Most of it was
`ramp-movers`' last step until finding 1 below was fixed (ADR-131): 150
frames of 566 ms, three times, is over four minutes. The ramps hold up to 1.4 GB
for a moment (100,000 nodes).

The numbers are the editor's way of playing: `perf`, `play`, `test` and
the editor's Play set a five-second limit on script callbacks, whose
hook reads the clock at every turn of a Luau loop; `ember-player` sets
none. Loop-heavy scripts are faster in an exported game than here.
