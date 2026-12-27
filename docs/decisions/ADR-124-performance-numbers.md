# ADR-124: Performance numbers: fixed scenes, timed in their own process, compared with a baseline per machine

Status: proposed 2026-12-27 (engine v0.5, round Q9).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

Nothing told us when a change made the engine slower. The editor's
`perf_budget` test guards one thing (the editor's frame must not grow
with the node count) by comparing the editor with itself; the browser
matrix (Q7, ADR-116) writes web frame times but compares them with
nothing. The v0.5 plan asks for a performance number per release, native
and web, so that a slowdown is seen before it ships.

Frame times depend on the machine: CI runners are shared, have no GPU
(Linux draws in software) and macOS runners cannot open a GL context
(Q6). A number is only worth comparing with one made on the same kind of
machine.

## Decision

1. **Fixed scenes.** `ember-editor perf` plays a fixed set of cases
   (`SUITE` in `crates/ember-editor/src/perf.rs`):
   - five stress scenes in `perf/`: many sprites (4000, two textures,
     under a turning parent), lights (600 normal-mapped sprites, 12
     moving lights, 4 with shadows, 24 occluders), particles (32 emitters,
     about 12,000 particles), a big TileMap (512×256 with collision, the
     camera panning), Luau (1500 scripted nodes, one script doing table
     work). Each is a small game folder whose Luau script spawns the
     nodes when the scene starts, so the repository holds a few kB, not
     megabytes of scene text, and each opens in the editor and plays in
     a browser;
   - the editor opening a game of 2000 sprites (written by the case, the
     same game `perf_budget` uses), the pointer moving over the view;
   - the kit games: the player's demo, the platformer template, the lit,
     look and parallax checks.

   The set changes only with new baselines.
2. **Played as `ember-editor play` plays.** Same `SceneLoop`, real
   renderer drawing off-screen in a hidden window, one physics step a
   frame, `math.random` seed 1, the same input script on every run. A
   warm-up (30 frames; 150 for particles, which need two seconds to fill
   up; 20 for the editor) is played first and not timed. Then 300 frames
   are timed.
3. **Two times a frame.** *Work* is the engine's frame on the CPU
   (scripts, physics, nodes, the renderer's calls), from the frame's
   start to the end of `SceneLoop`'s step. *Frame* adds sending the
   batched draws to GL and waiting until the GPU has drawn them
   (`MacroquadRenderer::wait_for_gpu`, a `glFinish`). The wait stalls the
   pipeline, so *frame* is a little more than a game pays; it is what
   makes the GPU's share visible and repeatable. Each case reports mean,
   p95 (nearest rank) and max of both, the time to build the scene, the
   node count and the process's peak resident memory (`getrusage`;
   none on Windows).
4. **One process per case, three runs.** Each run of each case is a
   child process (`ember-editor perf --case <name> --json <file>`), so
   peak memory is the case's own and one case's textures or caches do
   not help or hurt the next. Each number is the median of three runs.
5. **Results as JSON and Markdown.** `target/perf/results.json` (format
   1: the machine, the engine version, the commit, the date, the build
   profile, the cases) and `target/perf/perf.md`, a table. A debug build
   says so in the file and refuses to compare with a release one.
6. **A baseline per machine class, checked in.** `perf/baselines/
   <os>-<arch>.json` is a `results.json` saved with `--save-baseline`
   (`make perf-baseline`), named after the machine (`macos-aarch64`, or
   `--machine <name>`). `--compare` (`make perf-compare`) fails, exit
   code 1, when a case's mean frame grew past the tolerance (25% by
   default, `--tolerance`) *and* by more than 0.25 ms, its p95 frame past
   twice the tolerance and 0.25 ms, or its peak memory past the tolerance
   and 16 MB. The p95 rests on the slowest 15 frames of 300 and moves
   about twice as much as the mean between runs (up to 30% against 15%
   on an M2 Pro); the absolute slack keeps a 0.4 ms kit game from failing
   on noise. A baseline made
   on another CPU is still compared, with a warning in the table.
7. **Not in `make ci`.** Comparing numbers from shared runners would
   fail at random. The numbers are taken on a developer's machine: at
   least before each release (`make perf-compare`, then a new baseline
   when a change was meant), and on any change to the renderer, the
   scene loop or the script host.
8. **The web through the browser matrix.** `make perf-web` plays the
   perf scenes and two kit games in headless Chromium and WebKit with
   the browser matrix (Q7) and keeps its table as `target/perf/web.md`.
   Its times come from the page's `window.__ember` (ADR-116); there is no
   web baseline, since headless browsers keep their own frame clock
   and headless Chromium on a Mac draws WebGL in software. It plays 60
   frames, not 300: the stress scenes take up to 300 ms a frame there,
   and the matrix gives a run 60 s.

## Consequences

A release gets a table of numbers per machine, and a change that makes
one case 25% slower fails `make perf-compare` on the machine that made
the baseline. A slowdown smaller than the tolerance, or on a machine
with no baseline, goes unseen: the tolerance trades sensitivity for
runs that do not fail on noise. Drawing 6000 sprites instead of 4000
fails it (+35% mean frame).

The first numbers (M2 Pro) already show two costs worth a round of
their own. `sprites` spends 26 of its 28 ms after the engine's work,
sending draws and on the GPU. `lights` takes 50 ms a frame natively and
270 ms in WebKit; its *work* is nearly all of its frame natively because
the normal-map pass flushes and switches targets in the middle of the
frame, so the GPU's time shows up there. *Work* is therefore the
engine's CPU time only for scenes whose renderer does not wait on the
GPU mid-frame.
Round Q10 (ADR-126) fixed both: 3.9 ms and 1.2 ms on the same Mac.

Adding a case means a new baseline on every machine that has one. The
editor case writes its game into `target/perf/editor-game` each run.
