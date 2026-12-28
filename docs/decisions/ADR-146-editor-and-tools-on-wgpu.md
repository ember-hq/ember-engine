# ADR-146: The editor and the tools draw with wgpu

Status: proposed 2026-12-28 (engine v0.5; stage 5 of ADR-134, its last
piece, beside ADR-145).
Move this page to the design notes' decisions page when it is accepted.

## Context

ADR-145 gives desktop games the wgpu window. The editor still opened
macroquad's, so a game looked at in Play and the same game exported
were drawn by two different backends. The tools (`play`, `render`,
`test`, `perf`) drew with macroquad unless told `--backend wgpu`.

## Decision

### The editor's window is winit's, drawn with wgpu

One line in `backend.rs`, the file that names the host (ADR-136). The
start screen, a project, a demo and its recording all open through it.
There is no option to get macroquad's window back: it is on its way out
(ADR-145).

### The tools draw with wgpu unless told otherwise

`play`, `render`, `test` and `perf` default to wgpu, so they show what a
player sees. They then need no window and no display, only a graphics
adapter; `--backend macroquad` still draws as the web does, and
`--backend headless` still needs neither.

### macroquad's pictures stay the shared ones, for now

The web draws with macroquad, so CI goes on comparing its pictures, in a
job that names it. The approved pictures shared by the two backends stay
macroquad's, and `make pictures-approve` writes those; a picture wgpu
must draw differently is approved with
`make pictures-approve EMBER_BACKEND=wgpu`. When macroquad goes, wgpu's
become the only ones.

Each backend has its own performance baseline, and macroquad keeps the
name it had (`<machine>.json`).

## Consequences

- A CI machine that ran a game's test scenes under Xvfb with OpenGL now
  needs a Vulkan driver instead, and no Xvfb: Mesa's software one is
  enough.
- An edge that lies exactly on a pixel's centre may move by one pixel
  between an older picture made with macroquad and a new one (ADR-139).
