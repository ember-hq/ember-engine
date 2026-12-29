# The web on wgpu: a work plan

> **Done, and kept as a record.** Web games draw with wgpu since 0.6.0 and
> macroquad is gone. What was decided is in ADR-149 to ADR-152
> ([`docs/decisions`](../decisions)); how it works now is in
> [the architecture page](../architecture.md). Files named here may no
> longer exist.

Stage 7 of ADR-134: the web build leaves macroquad for wgpu, so that
macroquad can be deleted (stage 8). Written against `0791069`
(2026-12-28) with wgpu 31.0.1, where desktop games and the editor
already draw with wgpu (ADR-145, ADR-146). "Seen" means it was run; the
rest was read in the code named.

## In short

- One wasm-bindgen module draws through `ember-render-wgpu`: WebGPU
  where the browser has it, WebGL2 elsewhere, chosen at start.
- A small canvas host of our own (`ember-host-web`), not winit.
- Sound stays with the browser's WebAudio nodes, reached through web-sys.
- Shared crates stop importing JavaScript. The host gives them their
  clock, storage and pads, as it already gives the clock and the log.
- The new player is built beside the old one until the browser matrix
  passes on both; then the default changes; then macroquad goes.

The first step is done: the renderer opens on a page's canvas, and a
test page draws the same picture as the desktop.

The owner agreed on 2026-12-29 to `wasm-bindgen` and to sound played by
the browser. The second departs from ADR-142; step 6 brings the ADR.

## 1. What a page gets from macroquad today, and what replaces it

The player's module (built from `crates/ember-player/webcheck`) has 145
imports: 88 GL functions, 49 other `env` functions and 8 WASI functions.
The JavaScript is `mq_js_bundle.js`, `ember_platform.js`,
`ember_storage.js`, `wasi_shim.js`.

| Today | Where | On wgpu |
| --- | --- | --- |
| Loader (`load("ember-player.wasm")`) | `ember-player/web/index.html`, bundle | wasm-bindgen's module, `init()` |
| GL, 88 functions | bundle | wgpu, through web-sys |
| Canvas size, `dpi_scale` | bundle; `render/macroquad/src/run.rs` | asked at each frame, with `devicePixelRatio`, then `WindowLink::resize` |
| Frame loop | bundle `run_animation_loop` | `requestAnimationFrame` calling `FrameDriver::frame` (`ember-servers/src/host.rs`), which owns no loop |
| Keys, mouse, wheel, touch | bundle events | listeners in the host; `KeyboardEvent.code` to `Key`, as `ember-host/winit/src/input.rs` does by key code |
| Focus, hidden, one last frame on `pagehide` | `ember_platform.js` | the same listeners in the host |
| Fetching files | bundle XHR, `Host::run_fetching` | `fetch`. The page's "Loading… %" counts `xmlhttprequest` entries and must count `fetch` ones |
| Clock (`now`) | bundle, set by `run.rs` `install_page_hooks` | `performance.now` and `Date.now`, by the same `set_clock` hooks |
| Console | `ember_core::log::set_sink` | `web_sys::console`, same hook |
| Saves | `ember-assets/src/storage.rs`, `ember_storage.js` | `localStorage`, given by the host. Keys must stay the same, or players lose their saves |
| Clipboard, paste, save, pick, drop | `render/macroquad/src/platform.rs`, `ember_platform.js` | the same code behind the host |
| Fullscreen, orientation, safe area, vibration, touch screen | same | same |
| Cursor and its grab | bundle `sapp_set_cursor*` | CSS `cursor`, `requestPointerLock` |
| Pads and rumble | `ember-gamepads/src/lib.rs`, `ember_platform.js` | same, given by the host |
| Sound, 7 functions | `ember-audio/macroquad/src/web.rs` | WebAudio nodes (section 5) |
| WASI for Luau, 8 functions | `ember-script/web/wasi_shim.js` | Rust functions in `ember-script` (section 2) |
| Frame-time report (`__ember`) | `ember-player/web/index.html` | unchanged: it wraps `requestAnimationFrame` itself |

## 2. wasm-bindgen beside the hand-written imports

wgpu's web backends are web-sys, so wasm-bindgen comes with them. Its
`--target web` output turns a plain `extern "C"` import into
`import … from "env"`, which a page cannot load. No hand-written import
can stay in a crate the new player uses. There are three such crates:
`ember-assets` (storage), `ember-gamepads`, `ember-script` (the shim's
version check). Miniquad's own exports keep its GL imports alive, so the
facade must also be able to leave `ember-render-macroquad` out; today it
always depends on it (`crates/ember/Cargo.toml`), on the desktop too,
for the older `run_window` names.

The storage hook is `ember_core::store`, not something in `ember-assets`:
the layer rules keep the hosts from depending on that crate, and
`ember-assets` asks the hook as any other crate would.

**Luau.** An earlier spike ran winit, wgpu and `ember-script` unchanged in
one wasm-bindgen page, in headless Chromium 148 and WebKit 26.4, with
`pcall`, script errors and errors raised from Rust. It needs:

- the eight WASI functions defined in Rust;
- `__wasm_call_ctors` called once, before the VM is made, and by one
  party only: today `wasi_shim.js` calls it;
- `WebAssembly.JSTag` in the browser. This is new; exceptions with
  exnref are needed already.

The Rust WASI functions should serve today's loader too, so
`wasi_shim.js` can go before the move. That is not tried yet.

**The CLI.** `wasm-bindgen` must be exactly the lock file's version. The
lock has 0.2.130. Pin it in one place, and install it in CI and `make`.

**The exported folder** becomes `index.html` (a module script),
`ember-player.js`, `ember-player_bg.wasm`, `project.files` and the game's
files. The four JavaScript files of today go. It is still a plain folder
or zip with no special headers, so any static host will do.

**Size**, seen, `opt-level = "s"`, LTO, names stripped, no `wasm-opt`:

| Module | Wasm | Gzip | Glue |
| --- | --- | --- | --- |
| Renderer, WebGPU and WebGL2, no scene or Luau | 3.18 MB | 1.10 MB | 121 KB |
| The same with winit | 3.40 MB | 1.18 MB | 146 KB |

About a third of the first (1.0 MB of code) is naga, which translates
shaders at run time. ADR-138 kept it out of today's web build for its
size. Translating the engine's and the game's shaders at export would
let the page drop naga's GLSL reader, but WebGL2 still needs its WGSL
reader and GLSL writer. Measure the whole player before deciding. The
spike's Luau and wgpu page was 3.46 MB, 1.23 MB gzipped; today's player
is 4.11 MB stripped, 1.28 MB gzipped.

## 3. WebGPU, with WebGL2 behind it

The renderer already asks for no more than WebGL2's limits
(`Limits::downlevel_webgl2_defaults`), and every shader tried ran on both.
What stood in the way, and is now fixed in `ember-render-wgpu`:

- **No web backend was built.** The crate compiled for wasm32 before,
  but with neither `webgl` nor `webgpu` on. They are now on for wasm32
  only, with `fragile-send-sync-non-atomic-wasm` (one thread).
- **WebGL has a GPU only for a canvas.** `Gpu::open` takes the surface.
  `gpu()`, one GPU for the program, says why it cannot in a page.
- **A page cannot block.** WebGPU answers through promises.
  `WgpuRenderer::on_canvas` is a future. A shader's verdict is asked for
  once and, if late, heard at the start of a later frame
  (`Shaders::settle`): a refused program is then drawn plainly. Until
  then the browser drops the frames that used it.
- **A canvas cannot be read.** wgpu gives it `RENDER_ATTACHMENT` only, on
  both backends, and screen effects read what is under them. The frame
  is drawn on a texture beside it and laid on the canvas at the end,
  opaque, which also keeps the page from showing through a half-clear
  sprite. It costs one full-canvas copy a frame.

- **`Instant::now()` panics in a page**, and nothing says so before it
  runs: clippy and the build pass. The renderer timed its wait for the
  display with it, and stopped at the first frame. It uses
  `ember_core::perf::now` now. Only a page that draws catches the next
  one, so step 5 should bring such a check to CI.

`read_pixels` waits for the GPU, so on WebGPU it gives nothing, and on
WebGL2 it may. Only the editor's tools read pixels, and they are not in a
page: nothing is done about it. Still open: a lost context or device is
not handled.

## 4. Our own canvas host, not winit

winit gives a canvas, pointer, keys, wheel, resizing and a frame loop.
It does not give paste, dropped files, the clipboard, pads, the safe
area, orientation or a last frame on `pagehide`. `ember_platform.js`
does all of that in 514 lines, and it would still be needed.

- `with_prevent_default(true)` blocks every key, so the browser never
  sends the paste event; with `false` the page must keep its own list of
  game keys, as now.
- The canvas is 0 × 0 at first and gets a `tabindex`.
- It adds 217 KB of wasm (76 KB gzipped) and 25 KB of glue, seen.

`FrameDriver` already holds the shared part of the loop. The host is
listeners and a `HostWindow`. Keep winit in mind only if the listeners
prove hard on phones.

## 5. Sound: WebAudio nodes

One `AudioBufferSourceNode` and one `GainNode` a sound, a master gain,
through web-sys. The browser decodes and mixes off the page's thread, so
a slow frame makes no gap. `pitch`, ignored on the web today, becomes
`playbackRate`; volume and stop work per sound, with a short ramp
against clicks. The fake page of `ember-audio/macroquad/src/web.rs` can
test it.

The other way is the engine's own mixer:

- cpal 0.18.2's default web host mixes on the page's thread in blocks of
  2,048 frames: a slow frame is heard.
- cpal's `audioworklet` needs wasm threads, so headers that many game
  hosts do not send.
- A small module of its own inside an AudioWorklet needs no headers, but
  is a second wasm file and a message protocol.

ADR-142 says the web's sound moves to the mixer with this move. This plan
does not do that, and needs an ADR to say so. The cost is that desktop
and web do not mix with the same code. The worklet can come later behind
the same trait if a game needs it.

## 6. The steps

Each is one pull request, and today's web build works after each.

1. **The renderer on a canvas.** Done (section 7).
2. **No JavaScript imports in shared crates.** Storage
   (`ember_core::store`, section 2), pads and the shim's version check go
   behind hooks the host sets; miniquad's side moves to the macroquad
   crate. *Risk:* a save key that changes. Check with `web-check.mjs`
   across a reload.
3. **WASI in Rust**, for both builds; `wasi_shim.js` goes. *Risk:* the
   constructors run twice or never.
4. **The facade can leave macroquad out on the web.** ADR-145 already
   picks the window by target in `crates/ember/src/host.rs`; the web
   needs a second choice there, by a cargo feature, and
   `ember-render-macroquad` made optional. *Risk:* the older
   `run_window` names, which come from macroquad.
5. **`ember-host-web`**: canvas, frame loop, input, focus, fetch, clock,
   log, storage. The host sets the store before the game's `main`, not in
   `open_window`: a game may read its save before it opens a window
   (section 8 has how). Ends with the player showing the demo game. Adds
   the crate to `xtask`'s layer rules and a gate on web-sys. ADR-150.
6. **`ember-audio-web`**: section 5, with its ADR.
7. **The rest of the platform**: clipboard, files, pads, fullscreen, safe
   area, orientation. *Risk:* browsers allow several of these only inside
   a user's gesture.
8. **The build and the page**: a wgpu choice in `build-web.sh`, the pinned
   CLI, the new `index.html`, and the browser matrix on both builds. Keep
   a check of `pcall` and a script error: wasm-bindgen picks its
   exception mode from Luau's code, a pairing neither project tests.
9. **Bounds, then the default.** Whole-player size and frame times against
   today's, checks on real browsers and phones; then the export and the
   editor use the new player, and the guides change.
10. **Delete**: the two macroquad crates, the bundle, the plugins,
    `--allow-undefined` in `.cargo/config.toml`, their gate.

2, 3, 4 and 6 can run side by side at once. 5 needs 2 and 4; 7 needs 5;
8 needs 3 and 5, and can overlap 6 and 7. 9 needs them all, then 10.

**Where it is.** All ten are written (10: ADR-152). The bounds are in
section 9. The checks 9 asks for on phones and in Safari itself are still
to do.

## 7. What was run

On a Mac (Apple silicon), rustc 1.100.1, browsers headless.

- `cargo clippy --target wasm32-unknown-unknown -p ember-render-wgpu`
  with warnings as errors: clean. `make check-web` and CI now run it.
- The renderer's tests on the desktop: 34 pass, 2 ignored, as before.
  `make pictures` too.
- A test page outside the repository, built with wasm-bindgen 0.2.131,
  and the same drawing made on the desktop (Metal): sprites, a half-clear
  one, text, a picture off screen, an outlined layer, a game's own
  shader, a normal map, a light with a shadow, and a screen effect, at
  320 × 180.

| Browser | Backend | Pixels off by more than one step |
| --- | --- | --- |
| WebKit | WebGL2 | 0 of 57,600 |
| Chromium 148 | WebGL2, in software | 92, by two steps |
| Chromium 148 | WebGPU, in software | 92, by two steps |

- Every pixel was opaque on all three. The canvas followed a new size on
  WebGL2.
- Headless Chromium shows nothing on a WebGPU canvas, so there the
  canvas's texture was swapped for a readable one. What was drawn is
  checked; showing it on screen is not.
- A shader broken on purpose on WebGPU: the warning came some frames
  later, the sprite was then drawn plainly, and the rest stayed right.
- Today's web player still builds, and its web check runs in Chromium
  and WebKit.

Not checked: Firefox (it does not start headless on this macOS), a real
GPU in a browser, phones, frame times, a lost context, a scale other
than 1, and the engine's own scenes on this renderer in a page.

## 8. The whole player on wgpu

The engine's own checks, headless, on a Mac (Apple silicon):

- `web-check.mjs` on the demo and the check game: no failed check in
  Chromium 148 and WebKit 26.4. It covers saves after a reload, keys,
  paste, copy, fullscreen, a caught and an uncaught script error.
- The browser matrix's four games in both: no error, no blank canvas.
- A pad made up in the page is read, and rumbles.

**A start function takes the place of `main`.** wasm-bindgen runs `main`
only in a module that has no `#[wasm_bindgen(start)]`. The host has one,
because a game may read its save first thing in `main` and must find the
page's storage there. So it calls `main` itself, after the hooks. Without
that call the page loads, runs nothing and says nothing.

**Size** of the player, names taken out, gzipped:

| Build | macroquad | wgpu |
| --- | --- | --- |
| `release` | 1.93 MB | 3.22 MB |
| `opt-level = "s"`, LTO, one codegen unit | 1.62 MB | 2.54 MB |

**Frame times**, mean, from the matrix; *work* is the time in the game's
frame code:

| Game | Chromium (software) | its work | WebKit | its work |
| --- | --- | --- | --- | --- |
| Demo | 8.3, was 8.3 ms | 0.29, was 0.21 | 33.3, was 33.3 | 4.0, was 1.4 |
| Lit check | 13.4, was 17.2 ms | 0.38, was 0.16 | 33.3, was 33.3 | 5.8, was 1.0 |

Headless WebKit shows 30 frames a second whatever is drawn. Its *work* is
what to look at before the default changes: four times as much, and
phones are slower.

**A real game**, 2,984 files, its title with snow and lights:

| | macroquad | wgpu |
| --- | --- | --- |
| Until it shows, from this machine, WebKit | over a minute | 4 s |
| Until it shows, Chromium | 38 % loaded after 10 s | 3 s |
| Work a frame, WebKit | 4 ms | 10 ms |
| Work a frame, Chromium | 1.2 ms | 2.0 ms |

macroquad's page reads one file a frame. Ours asked for all of them at
once at first, and Chromium refused them, the player's wasm too: now 64
are on their way at a time. The work in WebKit is WebGL2's; Safari 26
has WebGPU, which was not timed.

**A lost file is asked for again**, three more times, a little later
each time. A small server dropped two of the 2,984 and the game stopped
there. With a server that drops the first three requests of every script
the game now starts, in both browsers; a file that never comes is named
on the page.

**On a real GPU**, the same game in the desktop app's Chromium 156 (Apple
silicon, 524 × 785, the pane in view), 300 frames:

| | Frame | Work a frame |
| --- | --- | --- |
| WebGPU | 8.3 ms (120 a second) | 2.2 ms |
| WebGL2 | 8.3 ms (120 a second) | 1.9 ms |
| macroquad | 9.3 ms (107 a second) | 1.6 ms |

Some runs held about 36 a second instead: a screenshot of the pane had
been taken on that page, which slows it on WebGPU and WebGL2 alike until
it is loaded again. With the pane hidden every canvas is slow there, on
both backends.

Not checked: Firefox here (CI's matrix has it), Safari itself, phones, a
real pad, and how it sounds.

## 9. The bounds

Section 8's numbers are from before these two changes (ADR-151).

**The work in WebKit** was the sends: 14 a frame in the real game, each a
`fenceSync` of half a millisecond. A frame is sent once now, and its
title takes 3.1 ms of work, from 9.5, both timed the same way; macroquad
takes 4.

**The size** is 2.19 MB gzipped, from 3.22 MB, built with
`opt-level = "z"`. The demo's whole export is 6.0 MB, 2.2 MB zipped. Next
to be had, not tried: `wasm-opt`, and a page without naga's GLSL reader,
if shaders are translated at export.

The stress scenes, against macroquad's, are in ADR-151: scripts, sprites
and tile maps are as quick or quicker in Chromium, and within a few tenths
of a millisecond in WebKit. In WebKit the physics check takes 2.0 ms where
it took 1.4.
