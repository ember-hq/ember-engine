# How Ember is built

A map of the engine and its editor as they are now, for someone about to
change them. The decisions behind each part are ADRs (numbers in
brackets): from 111 on they are in [`decisions`](decisions), and the
starter kit has a digest of the earlier ones. The Luau API is [`crates/ember-script/API.md`](../crates/ember-script/API.md),
the editor bridge [`crates/ember-editor/BRIDGE.md`](../crates/ember-editor/BRIDGE.md),
what changed [`CHANGELOG.md`](../CHANGELOG.md).

## Crates

A crate never depends on a layer above its own, and an outside crate such
as wgpu, winit or mlua belongs to one crate only. `make gates` checks both;
the table it reads is `xtask/src/check_layers.rs`.

| Layer | Crate | Owns |
|---|---|---|
| L1 | `ember-core` | Maths, colour, time, `Object`, `Variant`, `MainLoop` and the requests a game makes of its window (`PlatformRequest`); `perf`, the profiler's clock; `log`, the lines a game prints or warns (stdout and stderr natively, the page's console on the web) [104]; `store`, where a web game's saves go: the host gives it |
| L1 | `ember-physics` | The rigid-body library, a fork of box2d-rust, and the solver for loose grains, `grains`. It depends on nothing of ours; only `ember-servers` uses it [118, 154] |
| L1 | `ember-matter` | A world of live pixels: snow, water, heat and fire. It depends on nothing; `ember-scene`'s `Matter2D` steps and draws it, `ember-script` names it [153] |
| L1 | `ember-aseprite` | Reads `.ase` and `.aseprite` files, without the Aseprite program |
| L1 | `ember-macros` | `#[derive(Node)]`, `#[export]` (its `///` comment is the property's description, `property_doc` [108]), `#[signal]` |
| L2 | `ember-servers` | The `RenderingServer` and `AudioServer` traits, with a plain default for every look (`looks.rs`) [090]; the `.eshader` language, its built-ins, and its translation for the GPU (`shader.rs`, `shader/`) [097, 138]; text and its glyphs (`text.rs`) [137]; the triangles of every shape and light (`mesh/`); `FrameDriver`, which steps a game for its host (`host.rs`) [136]; shadow outlines (`Outlines`) [101]; rounded and soft rects (`rounded.rs`); physics shapes, queries and rigid bodies; `MockRenderer` and `MockAudio` for tests |
| L2 | `ember-input` | `Input`, the frame's snapshot; the action map (keys, mouse, buttons, stick and trigger halves with a dead zone) [095]; `StepInput`, which hands each fixed step the presses since the last one [088] |
| L2 | `ember-gamepads` | Every pad plugged in, as one player: gilrs, or on the web what the host reads (`set_source`) [095] |
| L2 | `ember-platform` | The clipboard, dropped files and the Downloads folder, for both hosts [143] |
| L2 | `ember-audio-web` | The web's sound: the browser's WebAudio nodes [149] |
| L2 | `ember-render-wgpu` | What draws, everywhere: Metal, Direct3D 12, Vulkan or OpenGL on a desktop, WebGPU or WebGL 2 in a page [139 to 141] |
| L2 | `ember-host-winit`, `ember-audio-cpal` | A desktop game's window and its sound device [142, 145] |
| L2 | `ember-host-web` | A web game's window: the page's canvas, its frames, input, files, clipboard, saves, gamepads, clock and console [150] |
| L3 | `ember-scene` | `NodeTree`, signals (and `ctx.wire` / `ctx.relay`, how a root joins its children [107]), groups, `.escene` (`PackedScene`), the built-in nodes (`library/`: sprites, shapes, tile maps, `Light2D`, `Darkness2D`, `Occluder2D`, `ScreenEffect`…), materials (`material.rs`), the profiler (`profiler.rs`) [099], the player's dev console (`dev_console.rs`) [098], `SceneLoop` |
| L3 | `ember-ui` | UI controls (buttons, labels, text fields, containers), `UiRoot`, themes (square by default, rounded corners and soft shadows when a theme asks), a tooltip for any control (`tooltip.rs`) [108]; the editor is built from them, with its own look in `ember-editor/src/app/style.rs` |
| L3 | `ember-assets` | `AssetServer` (textures, fonts, clips, shaders, hot reload); `Storage` (a file per key, or on the web the host's `ember_core::store`); the save kit (`save_kit.rs`) [094]; `shipped_files`, the files an export ships |
| L3 | `ember-script` | Luau through `mlua`, sandboxed (`LuaHost`) [068]: the game's tables (`input`, `tree`, `perf`, `window`, `clipboard`, `files`, `storage`, `saves`…), methods added in v0.4 looked up last (`late.rs`) [089], the console's line runner (`console.rs`) [098], and the editor's `editor` table (`editor.rs`, native only) [091]; on the web, the system calls Luau's C++ makes, answered in Rust |
| L4 | `ember` | The facade a game depends on; `ProjectRun`, which loads a project folder (or the files the web page fetched) into a `SceneLoop` |
| L4 | `ember-player` | Plays any project folder, natively and in the browser; `webcheck/`, the game `make web-check` plays |
| L4 | `ember-editor` | The editor and its commands with no window |

## A frame

The runner owns the window: `ember_host_winit` for a desktop game
and the editor, `ember_host_web` for the web [145, 146, 150]. Each frame it
reads the window's events and the gamepads into an `Input`, adds what the
window answered (fullscreen, pasted text, files dropped or picked, where an
export went), and calls the game's `MainLoop`. `SceneLoop` runs the fixed
steps (1/60 s, each with the input since the last one), then `process`,
then `draw`. What the game asked of its window (`quit`, fullscreen, copy,
save a file, open the picker) comes back from `take_requests` and the
runner carries it out after the frame [093]. On the web, fullscreen,
copying and the picker are allowed only just after a click or a key, so
`ember-host-web` keeps a refused request for the player's next one.

## Drawing: looks, shaders, lights, shadows

- **Every look is optional.** Blend modes, flash, outline, pictures
  (off-screen targets), materials and lights are `RenderingServer` methods
  whose default draws the plain thing; `RenderFeature` says what a backend
  can do [090]. `MockRenderer` records them for tests.
- **Sharp pixels** draw the canvas on a picture of its own size, then grow
  it whole. `fit` and `backdrop` are project settings [090].
- **Materials** [097]. A drawable node names a shader in `material`: a
  built-in (`outline`, `flash`, `dissolve`, `water`, `crt`…) or a project
  `.eshader` (GLSL ES 1.00 with `vec4 fragment()`, its `uniform`s the
  parameters). The node loads it in `ready` through the `AssetServer`. A
  sprite is shaded per draw; any other drawable draws into a reused
  layer (at most 4 deep) that then goes through the shader; a
  `ScreenEffect` shades a copy of the screen. `ember-servers` translates
  the code to WGSL [138], and the renderer compiles it the first time it
  is drawn with. One that does not compile is reported once as
  `file:line: message` and the node draws plainly. A `Tween` moves one
  parameter when its `property` is `material_params/<name>`; the
  inspector's list button on `property` offers them with the target's
  other tweenable properties. A
  `uniform`'s comment is its description, and `[min, max]` at its start a
  range the inspector shows but never enforces [108].
- **Lights** [090]. `Darkness2D` multiplies what is drawn below its `z` on
  its layer by a light map. `Light2D`s are added into that map, which has
  fewer pixels than the window, light being soft; with normal maps in
  view it has them all [111].
- **Shadows** [101, 105]. The tree gives each light with `shadows` the
  outlines under it (colliding tile faces merged, minus tiles whose
  `casts_shadow` is off; `Shape2D` and `CollisionShape2D` with
  `casts_shadow`; an `Occluder2D`'s polygon, convex or not). The CPU turns each face that
  looks away from the light into a shadow piece; the GPU cuts those out
  of the light map's alpha before adding that light. A light with
  `shadow_blur` also multiplies that alpha by a thin wedge outside each
  side of a shadow, from none of the light to all of it [105]. No
  stencil and no second pass. `tree.set_shadows(false)`
  turns them all off.

## Input, devices and saves

- **Actions** [052, 095]. `actions.ron` binds keys, mouse buttons, pad
  buttons and stick or trigger halves to named actions; an action has a
  strength from 0 to 1, so `input.axis` and `input.vector` are analog.
- **Gamepads** [095]: gilrs natively (macOS, Windows, Linux, Steam Deck),
  the Gamepad API on the web; every pad drives the same player.
- **Text in and out** [093]: `clipboard.copy`, `input.pasted()`,
  `files.export` (Downloads, or a download on the web), files dropped on
  the window or picked in the browser.
- **Saves.** `Storage` writes one file per key in the player's save folder
  natively and uses `localStorage` (`<game>:<key>`) on the web. The save kit
  [094] sits on it: a checksum and a version on each save, rolling
  backups, migration steps and one-line save codes (`EMBER1.…`). Luau has
  both, as `storage` and `saves`.

## The editor

One `Document` per open scene, every change an undoable command [045].
Around it:

| Piece | Where | What |
|---|---|---|
| Luau API | `ember-script/src/editor.rs`, `ember-editor/src/scripting.rs` | The `editor` table over a `SceneEditor` trait: one undo step per call, checked like an inspector edit [091] |
| Commands | `ember-editor/src/cli.rs` | `run`, `check`, `classes`, `render`, `play`, `mcp`, `export`, `demo` (File > Export's `export::export_to`, for CI; desktop for the OS it runs on [077]); no window, exit codes 0, 1, 2 [091]. Those that only read (`check`, `render`, `play`, `--print`) write nothing, not even a new uid (`AssetServer::read_only`). `check` reads a game's own scene folder (one with its own `uid_registry.ron`) as that folder's editor does [060] |
| Console | `console.rs`, `app/console_view.rs`, `ember-script/src/console.rs`, `ember-script/src/complete.rs` | A line of Luau in the running game's VM, or on the open scene through `editor`; the same in the player's dev console [098]. In the editor, Tab completes from what the VM reaches without running anything, and an open chunk waits for more lines [106] |
| Profiler | `ember-scene/src/profiler.rs`, the Profiler tab (`app/profiler_view.rs`) | Each frame's time by part and by script, `perf` in Luau; off until asked [099]. The tab graphs the last 300 frames by part, with hover, pick and pause, kept by the editor only while it is open [106] |
| Live inspector | `live.rs`, `app/live_view.rs`, `app/preview.rs` | While playing: the running tree and a node's values, changed at once, and **Keep** into the scene [102]; the node outlined in the game view, and picked there with **Pick** or Cmd/Ctrl+click [106] |
| Pictures | `pictures.rs` | `render` and `play`: the player's drawing on an off-screen picture, with no window, the same every run [100] |
| Shell | `shell.rs`, `app/shell_view.rs` | The user's own shell in a PTY (`alacritty_terminal`) [096] |
| Demos | `demo/`, `ember-script/src/demo.rs`, `demos/` | `ember-editor demo` and the Help menu play a Luau script on the editor's own UI: a `DemoLoop` wraps the `SceneLoop` and feeds it made-up `Input` (the real path, after the window's), a `Tap` around the renderer notes what text is drawn where and what covers it, so targets are found by their visible text or tooltip; the pointer, ripples, key chips and captions are drawn over the frame. With no window and at full speed for tests (`--check`), or recorded to an mp4 / PNG frames. Shell steps are declared in the script, listed and agreed to before it starts. How to: [`docs/guides/demos.md`](guides/demos.md) |
| Bridge | `bridge.rs`, `mcp.rs`, `app/bridge_view.rs` | An MCP client works in the open window: `ember-editor mcp` on stdio, forwarding to the editor over loopback TCP [103] |
| Descriptions | `Document::property_doc`, `app/inspector.rs`, `ember-script/src/export_docs.rs` | What each property does, written once: a Rust field's `///` comment, a shader `uniform`'s comment, a script export's `--` comment. The inspector shows it as a tooltip, `classes` and `classes --json` print it, `API.md`'s tables have it [108] |
| Icons | `assets/icons/`, `icons.rs`, `icons_table.rs`, `xtask/src/icons.rs`, `ember-ui/src/widgets/icon.rs` | SVG line icons (20 px grid, white, tinted when drawn), one per node class grouped by kind. `make icons` draws them with resvg (in xtask only) into `icons@1x.png` and `icons@2x.png` and writes the `Icon` table; `cargo test -p xtask` fails while they are stale. The editor loads the sheet for `RenderingServer::pixel_density` with a linear filter; ember-ui's `Icon` and `Button::with_icon` take a texture and a cell, not the editor's names |
| Docks | `app/docks.rs`, `app/layout.rs`, `prefs.rs`, `ember-ui/src/widgets/splitter.rs` | Left, right and bottom docks: `DockLayout` (sizes, shown, tabs) drives `EditorLayout`, whose rects never overlap and keep `MIN_PREVIEW_W`; `Splitter`s resize, rails and the bottom strip stand in for hidden docks. Saved per user under `"layout"` in the editor's `settings.json` (`config_dir`, ADR-058), written atomically and read leniently, other keys kept. A splitter's resize arrows come from `Control::cursor`; the editor's `UiRoot` does not send them itself (`set_drives_cursor(false)`): `EditorApp::show_cursor` lets them win over the scene view's gizmo shape and asks `NodeContext::set_cursor` once per change |
| Export | `export.rs` | File > Export copies the release players found beside the editor (`make export-players` builds them) with the game's files, for the desktop or the web. The web build and `ember-player --index` use the same list (`shipped_files`): no `tools/`, earlier exports or what `leave_out` names. How to ship: [`docs/guides/export-desktop.md`](guides/export-desktop.md), [`docs/guides/export-web.md`](guides/export-web.md) |
| Plugins | `ember-assets/src/plugins.rs`, `plugins.rs`, `app/plugins_view.rs` | A plugin is a folder of Luau, scenes and assets under the game's `plugins/<id>/` with a `plugin.ron`; `plugins.ron` says which are on and what the game set on them. `ProjectPlugins::open` is what a run knows (the player and every run in the editor), `require` and the `plugins` table read it, `shipped_files` leaves out what is off, what does not ship and every `editor/` and `tests/` folder. File > Plugins… and `ember-editor plugins` list, add from library folders, update, remove and set them [144]. How to: [`docs/guides/plugins.md`](guides/plugins.md) |

## Tests

Every file right in a crate's `tests/` folder is a program of its own, to
link and to start. The large crates (scene, editor, player, UI, matter,
script) keep their integration tests in `tests/it/`, one module a file,
named in `tests/it/main.rs`. Run one with
`cargo test -p ember-scene --test it tween::`.

A file stays right in `tests/` only if it cannot share a program: it sets
something for the whole process (an environment variable, the log, the
theme), it measures time, or a command names it. The list, with the reason
for each, is in `xtask/src/check_tests.rs`, and `make gates` fails on any
other.

## Native and web

| | Native | Web |
|---|---|---|
| The player, scripts, looks, shaders, lights, shadows | yes | yes (WebGPU, else WebGL2; Luau's C++ built with the WASI SDK) |
| Saves | a file per key | `localStorage` |
| Gamepads | gilrs | the Gamepad API (a pad shows after its first press) |
| Fullscreen, copy, file picker | at once | after a click or a key |
| Profiler clock | `Instant` | the page's `performance.now()` |
| `print`, warnings, errors | stdout, stderr | the browser's console (`ember_core::log`) [104] |
| Sound | the engine's own mixer; WAV, Ogg Vorbis and MP3 decoded in Rust | the browser decodes and plays |
| Dev console | `ember-player <folder>` | off unless `dev_console: true` |
| The editor, its shell, bridge, commands and pictures | yes | none |

The page imports one module, made by wasm-bindgen, which loads the wasm
built for size (the `web` profile) [150, 151]. There is no plugin.
Luau's C++ runtime needs no JavaScript: `ember-script` answers its WASI
calls in Rust. `scripts/build-web.sh`
puts them beside the game; `make web-check` plays two games in headless
Chromium, Firefox and WebKit.

`Storage` and the gamepads import no JavaScript: the host gives them the
page's, with its clock and console. `ember-host-web` does so just before
`main`, since a game may read its save before it opens a window.

## Security

- **Scripts are sandboxed.** A game's Luau has no `os`, `io`, files,
  network or shell; files go through `storage`, `saves` and `files`, which
  stay in the game's save folder, Downloads and the player's own drops
  and picks. The console adds a few helpers in its own environment and
  nothing that reaches out.
- **The shell is editor-only.** Only `ember-editor` depends on
  `alacritty_terminal`; no player, export or web build has it. Only the
  user types in it: nothing in a project, a script or the bridge can
  start a command or write to it. The one exception is a demo the user
  starts: its `demo.shell("…")` commands are plain strings read from the
  script before it plays, listed in a dialog, and typed only if the user
  agrees (else skipped).
- **Only the user starts a demo** (`ember-editor demo`, the Help menu).
  The bridge has no operation for it and the editor's Luau no `demo`
  table. A demo works on a copy of the game in its own work folder, with
  the editor's settings for the run kept there too.
- **The bridge is off by default**, on for one window and one game at a
  time, until turned off or the game closes. It listens on `127.0.0.1`
  only, with a new 100-bit token each session (shown on screen, written to
  a session file only the user can read, compared in constant time); five
  wrong greetings turn it off. It knows a fixed list of operations: no
  shell, no file outside the game, no script a file names. Every change is
  an undo step and a line in Output. It is editor-only code.
- **The dev console is off in exports and on the web**, unless the game's
  `game.eproject` sets `dev_console: true`; `ember-player <folder>` (a dev
  run) has it.
- **Nothing asks for, stores or logs a password.**
