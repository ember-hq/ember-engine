# ADR-151: The web player on wgpu, small and quick enough to be the default

Status: proposed 2026-12-29 (step 9 of the web's plan, stage 7 of ADR-134).
Move this page to the design notes' decisions page when it is accepted.

## Context

The web player drawn with wgpu (ADR-150) ran every test game, but it was
3.22 MB to download, gzipped and without names, where macroquad's was
1.93 MB. In WebKit it also spent 9.5 ms of each frame of a real game's
title, against 4 ms.

Of the 9.5 ms, 7.5 were one call: `fenceSync`, made by wgpu each time
work is sent to the GPU. The renderer sent every pass by itself, 14 a
frame there, and each send costs WebKit's WebGL2 about half a
millisecond.

## Decision

### A frame is sent once

`WgpuRenderer` records a frame's passes into one encoder and sends it at
the frame's end, on the desktop too. Each pass has buffers of its own,
kept from frame to frame, because what is written in a buffer is there
before any pass sent with it.

One thing sends early: a texture that changes after a pass recorded in
the same frame read it. `WgpuRenderer::sends` counts the sends, and a
test holds a frame with a canvas, a layer, a screen effect and lights to
one.

### The wasm is built for size

A cargo profile, `web`: `opt-level = "z"`, whole-program optimisation, one
codegen unit. The names of functions are taken out. The stress scenes of
`make perf` and the physics check chose the level: mean work a frame in
milliseconds, 960 × 540, headless, on an Apple silicon Mac.

| | macroquad | `3` | `s` | `z` |
| --- | --- | --- | --- | --- |
| Download, gzipped | 1.93 MB | 3.10 MB | 2.54 MB | 2.19 MB |
| Scripts, WebKit | 6.4 | 5.9 | 6.6 | 6.7 |
| Sprites, WebKit | 4.5 | 3.5 | 3.6 | 3.8 |
| Tile map, WebKit | 2.4 | 2.0 | 2.5 | 2.6 |
| Physics, WebKit | 1.4 | 2.0 | 1.9 | 2.0 |
| Scripts, Chromium | 5.6 | 5.0 | 5.3 | 5.4 |
| Sprites, Chromium | 3.0 | 1.7 | 1.8 | 2.4 |
| Tile map, Chromium | 0.80 | 0.49 | 0.61 | 0.69 |
| Physics, Chromium | 0.34 | 0.27 | 0.33 | 0.35 |

One run each, macroquad's built as it ships (`release`). WebKit's clock
counts whole milliseconds, so its small differences mean little.

`z` with the script engine, physics and drawing at `3` was tried: as quick
as `3`, and 2.65 MB.

### It is the default

`scripts/build-web.sh`, `make player-web`, `make export-players` and so
File > Export make this player. `--macroquad` makes the older one until
macroquad goes, and CI plays the browser matrix on both.

## Consequences

- An export has other files: `ember-player.js` and `ember-player_bg.wasm`,
  and none of the three scripts there were.
- Players keep their saves: the keys are the same.
- A game with a page of its own must take the new page, or build with
  `--macroquad`. The script says so.
- A stack trace in the console has no names of functions. A script's error
  and a panic still say their file and line.
- An invalid draw loses its whole frame, no longer its pass alone.
- `wasm-opt` is not run on this module: it was not tried.
