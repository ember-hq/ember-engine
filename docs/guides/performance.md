# Performance numbers: catch a slowdown before it ships

`make perf` plays a fixed set of scenes for a fixed number of frames and
writes how long their frames take and how much memory they use. Compared
with a baseline saved on the same machine, it fails when a change made a
case slower. It is not part of `make ci`: the numbers depend on the
machine (ADR-124).

## What is measured

Eleven cases (`ember-editor perf --list`):

| Case | What it stresses |
|---|---|
| `sprites` (`perf/sprites`) | 4000 sprites, two textures, under a parent that turns |
| `lights` (`perf/lights`) | 600 normal-mapped sprites, 12 moving lights (4 with shadows), 24 occluders |
| `particles` (`perf/particles`) | 32 emitters, about 12,000 particles alive |
| `tilemap` (`perf/tilemap`) | a 512×256 TileMap with collision, the camera panning |
| `luau` (`perf/luau`) | 1500 scripted nodes moving each frame, one script doing table work |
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
| Mean frame, p95 frame, max frame | one frame, until the GPU has drawn it (`glFinish`). p95: 95 frames out of 100 are at most this long |
| Mean work | the engine's frame on the CPU: scripts, physics, nodes, the renderer's calls |
| Open | building the scene before the first frame (the editor: opening the game) |
| Peak memory | the case's process at its biggest (not measured on Windows) |

A frame much longer than its work is spent sending draws and on the GPU.

## Run it

```bash
make perf                                   # all cases, ~1 minute
make perf PERF="--only sprites,lights --runs 1"
```

It builds the editor in release first: debug numbers mean nothing (a
debug run says so). The table is printed and written to
`target/perf/perf.md`; `target/perf/results.json` has the same numbers.

## Compare with the baseline

```bash
make perf-compare
```

This reads the baseline of this kind of machine,
`perf/baselines/<os>-<arch>.json` (`macos-aarch64` on an Apple silicon
Mac), and adds a column with each case's change. It fails (exit code 1)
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

- Waiting for the GPU every frame stalls its pipeline, so *frame* is a
  little longer than a game pays. It is the same on every run, which is
  what a comparison needs.
- The editor case uses the editor's own UI at 1440×900 with no theme or
  font loading; it times the editor's frames, not its start-up.
- CI does not run it. Its machines are shared and have no GPU.
