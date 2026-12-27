# ADR-135: A backend, as the tools see it

Status: proposed 2026-12-27 (engine v0.4.x; the first door of ADR-134,
its steps 0a and 0e).
Move this page to the design notes' decisions page when it is accepted.

## Context

ADR-134 sends the engine to wgpu, with macroquad kept until the web has
moved. Before a second backend exists, what a backend *is* has to be
something the engine says, not something macroquad happens to be.

The tools that play a game with no window (`ember-editor play`,
`render`, `test`, `perf`, the picture tests) were the place where it was
not said. They named the macroquad renderer for four things the
`RenderingServer` trait did not have: a renderer that draws on a picture
instead of the window, the pixels of that picture, a wait for the GPU,
and the frame's render stats; and they called macroquad's hidden-window
loop directly. A second backend would have meant a second copy of each
tool.

## Decision

**The tools are written against a trait, and one module knows the
backends by name.**

- `RenderingServer` gains two methods with defaults, beside `read_back`
  which it already had: `wait_for_gpu` (nothing to do without a GPU) and
  `frame_stats` (all zeros for a server that does not count).
  `RenderStats` moves from the macroquad crate to `ember-servers`; a
  backend fills what it has a notion of.
- `ember_servers::Backend` is what remains, and it is small: the
  renderer's type, a name, whether its pictures hold what was drawn,
  `ready()` (can it start here, in words for the person at the
  terminal), `offscreen(width, height)` and `run_hidden(title, frame)`.
- Two backends implement it:
  - `Macroquad`, in the macroquad crate: what the tools did before.
  - `Headless`, in `ember-servers`: the mock renderer in a plain loop.
    No GPU, no window, no pictures; the game and its scripts run. It is
    there for machines with no display, and because a trait with one
    implementation proves nothing: the same tools now run through two.
- `ember-editor`'s `backend` module is the one place that names them:
  `--backend <name>` on `play`, `render`, `test` and `perf`, or the
  `EMBER_BACKEND` variable when the option is not given. A test keeps
  backend names out of the tools' own files.
- Numbers and pictures are a backend's own:
  - `perf` writes the backend in its results, and another backend than
    macroquad has its own baseline, `<machine>-<backend>.json`.
  - The picture tests read `EMBER_BACKEND`. Another backend matches the
    shared approved pictures, except those it has in its own folder,
    `tests/approved/<backend>/`, which is also where an approval made
    with it is written.

A picture is now read with `read_back` over the whole picture, not with
the macroquad renderer's own `read_pixels`. Every approved picture is
the same to the pixel on macOS through the new path.

## What it is not

- **Not the host.** The window a player sees, the frame loop, input,
  gamepads and the platform are the next door (ADR-134, 0b). `ember`,
  `ember-player` and the editor's own window still name macroquad.
- **Not a way to see a game.** The headless backend draws nothing, and
  its text is measured by the mock's fixed widths: a layout under it is
  not the one a player sees. `play --snap` and `render` refuse it before
  they start.

## What it showed on the way

With nothing drawn, the 4000-sprite stress case's frame is 0.70 ms of
the engine's own work (scene, scripts, the draw list); with macroquad
its work is 1.40 ms and its whole frame 4.7 ms (M2 Pro, one run). So for
that case about half of the CPU time and most of the frame are the
backend's: the first number a second backend will be measured against.

## Consequences

- A second backend is one `impl Backend` and one line in the editor's
  `backend` module, and every tool, picture and perf case runs on it.
- `ember-editor test` can run a game's test scenes on a machine with no
  display (`--backend headless`): the scenes' scripts and checks do not
  need pictures.
- A backend that counts differently from macroquad leaves some of
  `RenderStats` at zero; the report's "draw calls" guess is then that
  backend's to define.
