# ADR-134: wgpu everywhere, macroquad retired once the web has moved

Status: direction accepted 2026-12-27; the stages are proposed, and
nothing here is built yet.
Move this page to the design notes' decisions page when it is accepted.

## Context

Ember draws through one trait, `RenderingServer` (64 methods, 38 of them
required), and one backend implements it for real:
`ember-render-macroquad` (OpenGL and WebGL through miniquad). A gate
keeps macroquad out of every other crate, and `MockRenderer` shows the
trait can be implemented twice.

Decided on 2026-12-27:

- **0.5 is the release where Ember draws with wgpu** (Metal, Direct3D 12,
  Vulkan). Work that keeps macroquad as the only backend ships as 0.4.x.
- **wgpu is where the whole engine goes**: the desktop first, then the
  phones, then the web. Two backends are a way across, not a place to
  stay: macroquad is removed once the web runs on wgpu.

### What wgpu buys, and what it does not

The numbers (ADR-131 to 133) say the GPU is not what limits Ember today:
50,000 sprites of one texture take 19 ms a frame, 17 of them on the CPU,
in one draw call. wgpu does not make that faster by itself, and this
page promises no speed. `make perf` on both backends will say.

What it buys:

- **A future on Apple's systems**, where OpenGL is deprecated and Ember
  draws with it today.
- **Each system's own API**, with its debuggers and its drivers, instead
  of each vendor's OpenGL.
- **Phones built on a maintained base.** Ember has no Android or iOS
  build yet (only a few platform checks in code), so nothing is lost by
  building them on wgpu from the start.
- **Room to grow**: instanced sprites, MSAA, targets of more than 8
  bits, compute, when a later round needs them.

### What a backend is, beyond drawing (survey of 2026-12-27)

1. **Shaders.** A game's `.eshader` is GLSL ES 1.00 with the engine's
   prelude; 13 are built in, and the backend has 16 more of its own
   (lights, shadows, normal maps, sprite effects). `UV` and the bounds
   in layers and screen passes follow OpenGL's bottom-up convention, and
   a layer is premultiplied where a texture is not.
2. **The window, the frame loop, input, gamepads and the platform**
   (clipboard, fullscreen, files, safe area, app life) live in the
   macroquad crate.
3. **Audio** plays through macroquad, which panics with no macroquad
   window alive: a wgpu player needs another audio backend.
4. **Text.** macroquad rasterizes and measures. The UI's layout (about
   80 call sites) and every approved picture with text depend on its
   metrics, and on its built-in font when a game sets none.
5. **The editor's tools** (`play`, `render`, `perf`, `test`, the
   pictures) name `MacroquadRenderer` for what the trait lacks: an
   offscreen renderer, reading pixels back, waiting for the GPU, render
   stats, a hidden window.
6. **The web build** uses miniquad's own loader and three JS plugins
   (storage, platform, the WASI shim for Luau), not wasm-bindgen, which
   wgpu and winit need in a browser.
7. **Habits of macroquad the engine leans on**: the window cleared to
   black every frame, its screen copy for screen passes, its batcher's
   stats.

### The web, as of this writing

WebGPU is in Chrome and Edge (desktop, and Android 12 and later), in
Safari 26 (macOS, iOS), and in Firefox on Windows and macOS; Firefox on
Linux and Android was still on its way at the end of 2025. wgpu also
runs on WebGL2, with less (no compute, lower limits). So a web build on
wgpu asks for WebGPU and falls back to WebGL2, and anything the engine
requires must exist on WebGL2 for as long as that fallback is kept.

## Decision

One backend at the end: `ember-render-wgpu`, on winit, on every system.
Until then both backends draw the same games, and each stage ends with
something that runs and is measured.

### Before 0.5: the doors (0.4.x, no wgpu yet)

Each is worth having with macroquad alone, and together they make the
wgpu backend a backend, not a second engine.

- **0a. The tools go through traits.** Offscreen drawing, reading pixels
  back, waiting for the GPU and render stats become a trait a backend
  implements. The editor's `SceneLoop<MacroquadRenderer, _>` sites
  choose the backend in one place.
- **0b. A host trait.** The window, the frame loop, input, gamepads and
  the platform's requests behind an interface of the engine's own;
  macroquad's is its first implementation. The frame clears itself: no
  reliance on macroquad's black.
- **0c. Text in the engine.** Fonts rasterized and measured by the
  engine (fontdue, which macroquad uses itself), glyphs in ordinary
  textures drawn as sprites, the built-in font Ember's own. Layout then
  does not depend on the backend. The pictures with text are approved
  again once, here.
- **0d. Shaders described once.** `.eshader` stays the language a game
  writes, with today's conventions (`UV`, premultiplied layers), so no
  game's shader changes. `ShaderCode` gains a second prelude (GLSL 4.50,
  for naga) beside today's, and naga checks a shader on every system
  before any driver sees it, with the error on the game's line.
- **0e. A backend's exam.** The picture tests and `make perf` take the
  backend as a parameter, with approved pictures per backend only where
  they must differ.

### What the two spikes found (2026-12-27)

Run before anything else, because they decide what follows. Their code
and full findings are on the branch `claude/v0.5-wgpu-spikes`
(`spikes/shader-naga`, `spikes/web-wgpu-luau`), outside the workspace.

**Shaders through naga: it goes through.** With naga 31.0.1 and a small
rewrite of the GLSL ES 1.00 parts to GLSL 4.50, every shader the engine
has becomes WGSL that validates, and validates again when read back: the
13 built in, in their 6 variants each, the one game shader in the
repository (84 of 84), and the macroquad backend's 12 internal programs
(24 of 24). So `.eshader` stays the one language a game writes.

- Most of the rewrite is a second prelude (`#version`, varyings and
  uniforms laid out, the output colour). Four steps touch a game's
  lines: `texture2D`, a sampler as a function parameter, precision
  words, and names that became keywords.
- naga gives each parameter's name, offset and size with no GPU: enough
  to fill a uniform block from the engine's name and value list.
- Errors map back to the game's line exactly, in under a millisecond a
  shader: a check that can run on every system. It is more lenient than
  OpenGL ES in places, so it does not replace the GL driver's check
  while macroquad stays.
- **`texture2D` must become `textureLod(.., 0.0)`.** A browser's WebGPU
  refuses an implicit-level sample after an early return (`crt` does
  this; Chromium 148: "'textureSample' must only be called from uniform
  control flow"), and naga alone does not catch it. Textures drawn
  through a game's shader therefore have no mip levels on wgpu.
- Does not go through: a sampler passed through two nested macros of a
  game's own.

**A wgpu page with Luau in it: it works.** One wasm32-unknown-unknown
module, through wasm-bindgen 0.2.131, holds winit 0.30, wgpu 31 on
WebGL2 and `ember-script`'s Luau VM unchanged. A script's `error`, a
`pcall`, a host error and a script that fails every frame all behave,
in headless Chromium 148 and WebKit 26.4; the colour Luau returns each
frame is the colour on the canvas.

- The eight WASI functions Luau's C++ runtime wants are defined in
  Rust, so the module imports none, and the static constructors are run
  once from Rust. `ember-script` will need both behind a cfg, and they
  must not run twice while today's loader also exists.
- wasm-bindgen's glue needs `WebAssembly.JSTag` beside the exceptions
  Luau already needs. Pin the versions and keep a browser test on it.
- Size, names stripped, before any engine code: 3.46 MB (1.23 MB
  gzipped), of which winit, wgpu and naga are 2.3 MB. Today's whole
  player is 4.1 MB (1.28 MB gzipped). A wgpu web build will be a larger
  download: by how much is measured at stage 7.
- The frame loop turns inside out: the browser asks for each frame, and
  the renderer is ready only after the first events. The host trait
  (0b) is designed for that from the start.
- WebGPU itself ran but could not be looked at in a headless browser:
  the browser matrix can check the WebGL2 path only.
- Not covered: Firefox, audio, phones, the JS plugins (storage,
  platform, gamepads), which are stage 7's work.

### 0.5: the desktop draws with wgpu

- **Stage 1, sprites.** A winit window, textures, sprites (instanced),
  shapes, text (from 0c), clip, the transform stack, blend modes. The
  platformer and the demo game play and pass their pictures. First
  numbers side by side.
- **Stage 2, targets and materials.** Pictures and the sharp-pixel
  upscale, layers, screen passes, materials with a game's own shaders.
- **Stage 3, lights.** Light maps, shadows and penumbras, normal maps,
  unlit layers.
- **Stage 4, sound without macroquad.** A second `AudioServer` backend
  that needs no macroquad window, chosen by a spike for what also runs
  on phones and in a browser.
- **Stage 5, the editor and the player.** The editor runs on wgpu and
  winit (clipboard, files, fullscreen, gamepads through gilrs as today).
  The desktop downloads use wgpu; macroquad stays buildable and still
  makes the web build.

0.5 is released when every picture passes on wgpu on macOS, Windows and
Linux, and `make perf` shows no case worse than on macroquad beyond a
stated margin.

### After 0.5

(The order changed with ADR-145: the web, then macroquad removed, then
phones.)

- **Stage 6, phones.** Android (Vulkan) and iOS (Metal) on wgpu and
  winit, with touch, the safe area and app life through the host trait.
  Built here for the first time: there is no macroquad build to match.
- **Stage 7, the web.** A wasm-bindgen build: WebGPU with the WebGL2
  fallback, the storage and platform plugins rewritten for it, audio in
  the page. The browser matrix runs it beside today's build.
- **Stage 8, macroquad removed.** When the four web games pass the
  browser matrix on wgpu in Chromium, Firefox and WebKit, and the
  download size and frame times are within bounds set at stage 7: the
  two macroquad crates, their gate and their pictures go.

## Consequences

- From stage 1 to stage 8 every drawing feature exists twice. A new one
  is not done until both backends pass its pictures, or it says through
  `supports()` that one of them lacks it. This is the price of the
  crossing and the reason it has an end.
- The engine may require nothing WebGL2 lacks while the fallback is
  kept. Compute and the like stay optional, behind `supports()`.
- New dependencies: wgpu, winit, naga, fontdue, an audio library,
  wasm-bindgen for the web. Each is confined to its backend or host
  crate by the same kind of gate as macroquad. Build times and the web
  download grow; both are measured at stage 1 and stage 7.
- Pictures: text is approved again once (0c). During the crossing some
  pictures have one approved copy per backend; at stage 8 wgpu's are the
  only ones.
- CI draws wgpu in software on Linux (Mesa's Vulkan or GL). The
  per-picture allowances of today are measured again there.
- The doors (0a to 0e) move a lot of code without changing what a game
  does. They are the larger part of the risk and none of the headline.

## Not decided here

- Which audio library (stage 4's spike).
- Whether instancing replaces the CPU batcher of ADR-126 or sits beside
  it (stage 1's numbers).
- Whether the WebGL2 fallback is kept after stage 8, or the web becomes
  WebGPU only: it depends on the browsers at that time.
