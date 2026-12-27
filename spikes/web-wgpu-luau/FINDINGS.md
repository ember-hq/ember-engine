# Spike: winit + wgpu + Luau in one wasm-bindgen page

Status: DONE (2026-12-27). Nothing outside `spikes/web-wgpu-luau/` was
changed (apart from `npm ci` in `scripts/browser-matrix`, git-ignored).

## Verdict

**Yes.** One module built for `wasm32-unknown-unknown` and processed by
wasm-bindgen holds winit + wgpu (WebGL2) and the engine's Luau VM
(`ember-script`, unchanged), and Luau errors work: `pcall`, a script error
returned to Rust as `Err`, a Rust `Err` raised into Luau, a script failing
every frame while frames keep running. Seen in headless Chromium 148 and
WebKit 26.4. Conditions:

1. the eight WASI functions are defined in Rust (`src/wasi.rs`);
2. `__wasm_call_ctors` is called once from Rust before the VM is made;
3. the wasm-bindgen CLI is the lockfile's version (0.2.131 here); older
   ones were not tried;
4. the browser has Wasm exceptions with exnref (already needed today) and
   `WebAssembly.JSTag` (new: wasm-bindgen's glue imports it).

Nothing blocks the web from moving to wgpu on the Luau side.

## Build and run (two commands)

    ./build.sh                 # luau,gfx into dist/ (installs the CLI into .tools/ the first time)
    node check.mjs --tag step3 --browsers chromium,webkit

`check.mjs` serves `dist/` on 127.0.0.1 (a free port, closed at the end),
prints the console and writes screenshots to `out/`. It uses
`playwright-core` from `scripts/browser-matrix` (`npm ci` there once).
Other builds: `./build.sh luau`, `./build.sh gfx`, `./build.sh luau,webgpu`;
`STRIP=1` puts the wasm without its name section in `dist/`.

## Versions

| What | Version |
|---|---|
| rustc / cargo | 1.100.1, target wasm32-unknown-unknown (std as shipped, panic=abort) |
| WASI SDK | 34.0 (clang 23.1.0), `~/.local/wasi-sdk-34.0-arm64-macos` |
| mlua / mlua-sys / luau0-src | 0.12.3 / 0.14.0 / 0.24.1+luau748 (same as the engine's lockfile) |
| wasm-bindgen crate and CLI | 0.2.131 (js-sys, web-sys 0.3.108; wasm-bindgen-futures 0.4.81) |
| wgpu / naga | 31.0.1, features `std`, `webgl`, `wgsl` (+ `webgpu` for step 4) |
| winit | 0.30.13 (what wgpu 31.0.1's own workspace pins: `0.30.8`; 0.31 is a beta), feature `rwh_06` |
| Playwright | playwright-core 1.60.0: Chromium 148.0.7778.96, WebKit 26.4 |

Environment variables: only those of `wasi-env.sh` (a copy of
`crates/ember-script/web/wasi-env.sh`, same settings), and only for builds
with `luau`:
`CC_/CXX_/AR_wasm32_unknown_unknown`, `CXXSTDLIB_wasm32_unknown_unknown=c++`,
`CFLAGS_wasm32_unknown_unknown=--target=wasm32-wasip1`,
`LUAU_CXXFLAGS=--target=wasm32-wasip1 -fexceptions -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false`,
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS=-Lnative=…/eh -Lnative=… -lstatic=c++abi -lstatic=unwind -lstatic=wasi-emulated-process-clocks -lstatic=c -Clink-arg=--export=__wasm_call_ctors`.
wasm-bindgen: `--target web --no-typescript --out-dir dist` (no feature
flag of any kind). Release profile of the spike: `opt-level = "s"`,
`lto = true`, `codegen-units = 1`, `panic = "abort"` (the engine workspace
uses the default release profile: sizes there will differ).

## Step 1: Luau alone under wasm-bindgen — WORKS

Verified in headless Chromium 148 (Playwright 1.60.0), `./build.sh luau`
then `node check.mjs --tag step1`.

- The spike depends on `ember-script` itself by path (no change to it) and
  uses `ScriptVm::new()`, `set_global`, `seal()` (the sandbox), then
  `vm.lua().load(src).eval()`. `ember-script`'s tree for this target has no
  macroquad/miniquad crate, so it builds as is; its `wasi_alloc.rs` global
  allocator (libc's malloc for Rust too) is used unchanged.
- Build environment: `wasi-env.sh`, a copy of the engine's with only its
  header comment changed
  (WASI SDK 34 clang, `--target=wasm32-wasip1`, `-fwasm-exceptions`,
  `-mllvm -wasm-use-legacy-eh=false`, static c++abi/unwind/libc,
  `--export=__wasm_call_ctors`). No extra flag was needed for wasm-bindgen.
- **wasm-bindgen CLI 0.2.131 accepts the module** (new exception-handling
  encoding: `try_table`/exnref, a tag section) with no flag. It notices the
  `try_table` instructions and switches to its "Modern" exception mode
  (`detect_exception_handling_version` in wasm-bindgen-cli-support): the
  JS glue then imports `WebAssembly.JSTag`, wraps every export in a
  try/catch and marks the instance "terminated" if anything other than a
  wrapped JS exception escapes (a trap, a Rust panic with panic=abort).
  Later calls then throw `Module terminated`. This is the behaviour meant
  for panic=unwind builds; here it is a side effect of Luau's C++ and it
  is harmless in the tests.
- **WASI imports: defined in Rust** (`src/wasi.rs`). wasi-libc declares
  each import as the undefined symbol
  `__imported_wasi_snapshot_preview1_<name>`; `#[no_mangle]` functions
  with those names make wasm-ld resolve them inside the module, so the
  final wasm has no `wasi_snapshot_preview1` import at all. Eight are
  needed: `environ_get`, `environ_sizes_get`, `clock_time_get`,
  `fd_close`, `fd_fdstat_get`, `fd_seek`, `fd_write`, `proc_exit`.
  `fd_write` goes to `console.log`/`console.error`, the clock to
  `performance.now()`.
  Why this way: without them wasm-bindgen (`--target web`) emits
  `import * as import1 from "wasi_snapshot_preview1"` (a bare module
  specifier, eight times), which a page can only satisfy with an import
  map or a bundler; post-processing the wasm needs another tool. The Rust
  definitions need nothing on the page and can live in `ember-script`.
  Side effect: the eight functions are also exported (unused, harmless).
- **`__wasm_call_ctors`**: declared `extern "C"` and called once at the
  top of the `#[wasm_bindgen(start)]` function, before the VM is made.
  wasm-ld then does not wrap every export with a call to it: the raw
  module has no `.command_export` function (checked in its name section).
  Under wasm-bindgen nothing else would call it (`wasi_shim.js` did), so
  the explicit call is needed. Not tried: what happens without it.
- Results in the page (`luau_run(source)` returns `ok: …` / `err: …`):

      compute                  return 6 * 7                 ok: Integer(42)
      pcall                    pcall(function() error("inner") end)
                                                            ok: Boolean(false), page:1: inner
      script error             error("boom")                err: page:1: boom
      host error under pcall   pcall(host_fail, "no")       ok: Boolean(false), Error(CallbackError…"host says: no")
      host error               host_fail("no")              err: host says: no
      syntax error             return +                     err: page:1: Expected identifier when parsing expression, got '+'
      print                    print("hello…")              console.log line, then ok: printed
      after errors             a loop, string.rep           ok: Integer(100), Integer(10000), ababab

  `pcall`, a script error returned to Rust as `Err`, and a Rust `Err`
  raised as a Luau error (a C++ exception thrown through Rust frames) all
  work; the module keeps running after each.

## Step 2: wgpu alone — WORKS

`./build.sh gfx`, `node check.mjs --tag step2`.

- winit 0.30: `EventLoop::new()`, then `spawn_app(app)` (the web
  extension; it returns at once). The window takes the page's canvas
  (`WindowAttributesExtWebSys::with_canvas`). `request_redraw()` is
  `requestAnimationFrame`; each `RedrawRequested` draws and asks again.
- wgpu 31: `InstanceDescriptor::new_without_display_handle()` with
  `Backends::GL`, `create_surface(Arc<Window>)`, `request_adapter` and
  `request_device` (both promises, awaited in a
  `wasm_bindgen_futures::spawn_local` task), limits
  `downlevel_webgl2_defaults()`, a WGSL shader, one vertex buffer rewritten
  each frame with `queue.write_buffer`, `queue.present(frame)`.
  The API differs from older wgpu in many small ways (descriptor fields,
  `CurrentSurfaceTexture` enum, `Queue::present`): all read from the 31.0.1
  source, none from memory.
- Chromium reports: `backend Gl, adapter "ANGLE (Google, Vulkan 1.3.0
  (SwiftShader Device (LLVM 10.0.0) (0x0000C0DE)), SwiftShader driver)",
  WebGL 2.0 (OpenGL ES 3.0 Chromium), surface Rgba8Unorm`.
- Seen: `window.inner_size()` is 0x0 when the window is created; the real
  size (640x360) comes with the first `Resized`. The renderer must cope
  with a zero size at start.
- winit gives the canvas a tab index (a focus ring shows in screenshots).

## Step 3: both in one module — WORKS

`./build.sh` (luau,gfx), `node check.mjs --tag step3 --browsers chromium,webkit`.
Log of the last run: `out/step3-check.log`.

- Every frame Rust calls the Luau function `colour(t)` of a script loaded
  with `ScriptVm::load("scripts/colour.luau", …)` (its own environment, as
  the engine does): `return math.sin(t) * 0.5 + 0.5, 0.2, 0.4`.
- Screenshots (looked at): `out/step3-chromium-a.png` quad pink-red
  (colour 0.996 0.2 0.4), `out/step3-chromium-b.png` 1.5 s later purple
  (0.448 0.2 0.4), `-c.png` green after the script was swapped from the
  page. Same three for WebKit (`out/step3-webkit-*.png`).
- Pixels read back in the page (canvas drawn into a 2D canvas): corner
  `13,18,38` (the clear colour 0.05 0.07 0.15), centre `109,51,102`
  (= 0.43 0.2 0.4, the Luau colour at that moment). Both browsers.
- The eight Luau results of step 1 are identical on this page, in both
  browsers.
- A script that fails every frame (`error("frame boom")`, then an index
  of nil): frames keep counting (about 180 C++ exceptions thrown and caught
  over 1.5 s in Chromium), `gfx_info()` shows
  `script error: scripts/colour.luau:1: frame boom`; a script with a syntax
  error is refused and the old one stays; a new script then takes over.
- WebKit 26.4: `backend Gl, adapter "Apple GPU", WebGL 2.0`,
  `navigator.gpu` false. No page error in either browser.

## Step 4: WebGPU first, WebGL2 as fallback — PARTLY VERIFIED

`./build.sh luau,webgpu` (wgpu features `webgpu` + `webgl`), instance made
with `wgpu::util::new_instance_with_webgpu_detection` (it asks the browser
for an adapter and drops WebGPU from the list when there is none).

- Headless Chromium, the project's flags (`--enable-unsafe-swiftshader
  --ignore-gpu-blocklist`): `navigator.gpu` exists, the browser warns
  `No available adapters.`, wgpu falls back: `backend Gl`, picture right
  (`out/step4-chromium-*.png`). The fallback works.
- `?backend=gl` in the address forces WebGL2 in the same build: works
  (`out/step4-gl-chromium-*.png`, pixels read back right).
- With `--enable-unsafe-webgpu --enable-features=Vulkan`: `backend
  BrowserWebGpu, surface Bgra8Unorm 640x360`, frames count, Luau drives the
  colour, no error. **The picture could not be checked**: the screenshot
  is wrong (`out/step4-webgpu-chromium-a.png`: black with a white band) and
  so is a plain JavaScript WebGPU page with no wgpu at all
  (`control-webgpu.html`, `out/control-webgpu-chromium-a.png`: nothing
  drawn). Headless Chromium on SwiftShader does not show WebGPU canvases
  here; WebGPU needs a look in a real browser by hand.
- Cost of having both backends: +87 KB wasm (stripped), +38 KB JS.

## Sizes

Release, the spike's profile, no wasm-opt (none on this machine: not
measured). "bindgen" is what wasm-bindgen writes (it drops its own
descriptors); "no names" adds `--remove-name-section
--remove-producers-section`. Bytes (gzip -9).

| Build | cargo output | bindgen | bindgen, no names | JS glue |
|---|---|---|---|---|
| `luau` | 1,585,714 (462,829) | 1,475,555 (466,523) | 1,196,290 (410,140) | 10,735 (2,825) |
| `gfx` | 4,229,036 (1,195,223) | 3,042,058 (940,645) | 2,300,608 (835,521) | 97,334 (14,332) |
| `luau,gfx` | 5,710,548 (1,613,210) | 4,532,617 (1,418,356) | 3,464,123 (1,230,078) | 98,314 (14,712) |
| `luau,webgpu` | 6,192,408 (1,714,677) | 4,759,391 (1,472,957) | 3,551,496 (1,259,973) | 136,367 (20,850) |

For comparison, the released v0.4 player (the Butterpaws web build of
2026-12-19, the whole engine on macroquad, default release profile):
`ember-player.wasm` 5,037,411 (1,408,638 gzip) as shipped, with its name
section; 4,107,153 (1,277,652) with the names stripped by `llvm-strip`.
Its JS: `mq_js_bundle.js` 37,427 (10,287), `ember_platform.js` 11,817,
`ember_storage.js` 3,815, `wasi_shim.js` 3,877. No engine web build was
run for this spike.

Reading: winit + wgpu + naga for one quad is 2.3 MB (0.84 MB gzip),
before any engine code. The web player will grow; by how much depends on
what macroquad takes away (not measured).

Clean build of `luau,gfx` (cargo clean, then `./build.sh`): 51 s wall,
154 s CPU on this Mac, Luau's C++ included. Installing the wasm-bindgen
CLI from source is a separate one-off of a minute or two (not timed).

## What the real port needs (nothing of this was changed)

- `ember-script`: the WASI functions of `src/wasi.rs` and the one call to
  `__wasm_call_ctors` belong there, behind a cfg or feature for the
  wasm-bindgen build. While the miniquad loader still exists the two must
  not both run the constructors (`wasi_shim.js` calls them in `on_init`).
  `ember_wasi_shim_crate_version` and `wasi_shim.js` go away with miniquad.
- Other JS reached through miniquad plugins has to move to wasm-bindgen:
  `crates/ember-assets/src/storage.rs` (`ember_storage.js`) and
  `crates/ember-render/macroquad/src/{platform,app,gamepad}.rs`
  (`ember_platform.js`). A plain `extern "C"` import lands in the `env`
  namespace, and wasm-bindgen turns such imports into
  `import … from "env"`, which a page cannot load (seen with the WASI
  imports before they were defined in Rust).
- `scripts/build-web.sh`: a wasm-bindgen step, the CLI pinned to the
  lockfile's `wasm-bindgen` version (CI must install it), a page that
  loads an ES module instead of `mq_js_bundle.js`.

## Risks for the real port

- **wasm-bindgen's exception mode is chosen by Luau's code.** The CLI sees
  `try_table` and treats the module as one that unwinds: the glue needs
  `WebAssembly.JSTag`, wraps imports marked `catch` inside Wasm, and marks
  the instance terminated when anything else escapes an export (a trap,
  a Rust panic: every later call throws `Module terminated`). It works,
  but it is wasm-bindgen internals meeting mlua's WASI build, a pairing
  neither project tests. Pin both versions and keep a browser test of
  `pcall` and a script error in CI.
- **The frame loop turns inside out.** No `async fn main` with
  `next_frame().await`: `spawn_app` returns and the browser calls
  `RedrawRequested`. Adapter and device arrive through promises, so there
  are frames before the renderer exists. Loading that waits today
  (files, textures) becomes tasks or a state machine.
- **One thread.** wgpu's types are not `Send`/`Sync` on the web unless
  `fragile-send-sync-non-atomic-wasm` is on; engine code that asks for
  `Send` on render resources will need it.
- **Audio is not covered.** macroquad's web audio lives in
  `mq_js_bundle.js`; it needs a new backend (WebAudio through web-sys or
  a crate), untested here.
- **Size**, as above.
- **Canvas size and pixels.** winit sizes the canvas from CSS pixels times
  the device pixel ratio; only ratio 1 was run. The engine's pixel-perfect
  scaling needs its own check. A 0x0 size at start, a focus ring.
- **WebGPU** cannot be checked by the headless matrix (see step 4).

## Not verified

- Firefox (does not start headless on this macOS). It needs exnref and
  `WebAssembly.JSTag` like the others.
- A real GPU, a real (headed) browser, phones.
- wasm-opt on this module (not installed), and which flags it wants.
- What a Rust panic does on the page (read from the glue code only).
- Frame times, context loss, resizing, input, audio, file loading.
- wasm-bindgen CLI versions other than 0.2.131; Luau built with longjmp
  instead of C++ exceptions (not needed).
