# ADR-116: The web player's page times its frames in `window.__ember`

Status: proposed 2026-12-21 (engine v0.5, round Q7).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The browser matrix (`make browsers`, the `browser matrix` CI job) plays
web builds in Chromium, Firefox and WebKit and writes their frame times.
It needs to know that the game runs and how long its frames take, in
every browser, without changing what the game does. Until now
`scripts/web-check.mjs` counted frames with its own script injected into
the page, so nothing outside the test could read them, and it had no
times.

## Decision

1. **In the page, not in Rust.** `crates/ember-player/web/index.html`
   wraps `window.requestAnimationFrame` before `mq_js_bundle.js` loads.
   miniquad draws each frame in an animation frame callback, so the
   wrapper sees every frame. The engine and the wasm do not change.
2. **What it keeps.** `window.__ember` holds `frames` (frames so far),
   `intervals` (time from one frame to the next) and `work` (time spent
   in the frame callbacks, the game's frame code), the newest 600 of
   each, in milliseconds. Callbacks with the same timestamp count as one
   frame. `__ember.stats(n)` gives `{ frames, fps, interval: { mean, p95 },
   work: { mean, p95 } }` over the newest `n` frames.
3. **It changes nothing.** The callback gets the same time and runs as
   before; an exception still goes up; `cancelAnimationFrame` still works
   (the wrapper returns the browser's id). The cost is two
   `performance.now()` calls and two array pushes a frame.
4. **It ships.** Every web export carries it (the page is the player's).
   A developer can type `__ember.stats()` in the console of a published
   game. The name is the only promise: other tests and tools read
   `window.__ember.frames` and `stats()`.

## Consequences

The matrix reads the same numbers in all three browsers, from the same
page players get. *Work* does not include the GPU's time (WebGL runs
after the callback returns), so a GPU-bound game shows a long interval
with a short work time. In headless browsers and on CI (software GL) the
interval follows the browser's own frame clock (WebKit headless on macOS
runs at 30 Hz), so the numbers are for comparing runs, not for a
player's computer.
