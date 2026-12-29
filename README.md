# Ember

A 2D game engine in Rust, with a node/scene model, signals, swappable servers and a scene editor. It grew out of 17 games written first without it; all 17 now run on the engine, and an 18th, **Moon Gate**, is the first game designed for it.

- **Version**: `0.5.0` (see [CHANGELOG.md](CHANGELOG.md))
- **Language**: Rust, edition 2024, resolver 3
- **Backend**: on the desktop winit and wgpu (Metal, Vulkan, Direct3D 12, OpenGL ES 3) with the engine's own sound mixer over cpal; on the web, macroquad 0.4 until it moves too (ADR-145). Each library is named by its backend crate only
- **Math**: glam 0.27 · **Data**: serde + RON (`.escene` scenes, `.ron` content) · **Native config**: dotenvy (`.env`)
- **Targets**: native (macOS, Linux, Windows) + `wasm32-unknown-unknown`
- **Quality gate**: `make ci` — rustfmt, clippy with `-D warnings`, the architecture gates and all tests

## Architecture

Engine crates sit in layers; each may only depend on the layers below it (checked by `make layers`). Games depend on the `ember` facade, never on macroquad (checked by `make macroquad`).

| Layer | Crate | Role |
|---|---|---|
| L1 Core | `ember-core` | Math, colour, time, `Object`, `MainLoop`, `Transform2D`, `Grid`, `.env` config, the profiler's clock (`perf`) and the game's log lines (`log`) — no graphics dependency |
| L1 Core | `ember-macros` | `#[derive(Node)]` (with `#[export]` fields), `#[signal]` |
| L2 Servers | `ember-servers` | `RenderingServer`, `AudioServer`, `Camera2d` traits; looks, lights, shadow outlines and the `.eshader` language |
| L2 Servers | `ember-input` | `Input` frame snapshot, action map (keys, gamepad buttons, sticks and triggers, mouse, swipes) |
| L2 Backend | `ember-host-winit`, `ember-render-wgpu`, `ember-audio-cpal` | The desktop: the window and its input, what draws in it, the sound device |
| L2 Backend | `ember-host-web` | A page's canvas and its input, for the coming web build on wgpu (not used yet) |
| L2 Backend | `ember-audio-web` | The sound of the coming web build, played by the browser (not used yet) |
| L2 Backend | `ember-render-macroquad`, `ember-audio-macroquad` | The only crates that import macroquad; the window, shaders, gamepads (gilrs) and the web page's plugins |
| L3 Scene | `ember-scene` | `NodeTree`, signals, groups, `PackedScene` / `.escene`, the built-in nodes (lights, `ScreenEffect`…), materials, the profiler, `SceneLoop` |
| L3 Scene | `ember-ui` | UI nodes: buttons, labels, containers, `ScrollContainer` |
| L3 Scene | `ember-assets` | `AssetServer`: textures, fonts, clips, shaders, hot reload; `Storage` and the save kit |
| L3 Scene | `ember-script` | Luau scripts on nodes: sandboxed, natively and on the web; the console and the editor's `editor` table |
| L4 Main | `ember-editor` | The editor: projects, scenes, scripts, sprites, tiles, Play, export; shell, console, profiler, live inspector, MCP bridge; commands with no window (`run`, `check`, `classes`, `render`, `play`, `mcp`) |
| L4 Main | `ember-player` | Plays any project folder, natively and in the browser |
| L4 Main | `ember` | Facade: `ember::prelude::*`, `run()` |

A game's `main.rs` is one call; the game itself is a tree of nodes:

```rust
fn main() {
    my_game::scene::run();
}
```

## Games

The games live in their own repositories and depend on this one by `git`. Two are public, in the [starter kit](https://github.com/ember-hq/ember-starter-kit): **Moon Gate** (a puzzle game in Rust, its levels made in the editor) and **Afterglow** (a platformer with no Rust: Luau scripts on built-in nodes, played by `ember-player`).

## Engine bricks

The shared game bricks live in the layer that owns them (ADR-065; `ember-stdlib` was removed in v0.3):

- **`ember_core`** — `clock` (`format_time`), `grid` (`Grid<T>`, 4/8 neighbours), `config` (`.env` loaders: `env_f32`, `env_color`, …)
- **`ember_servers::physics`** — one collision path (ADR-066): local AABB / circle `Shape`s, `contact` / `overlaps`, swept tests, and `LinearPhysics` queries and raycasts on the same tests
- **`ember_assets`** — `storage` (`Storage`: files natively, `localStorage` on the web) and `persistence` (`Persistence<T>`, typed RON saves)
- **`ember_scene`** — `tween` (`Tween<T>`, `Ease`, `Repeat`), `fx` (particles, floating text, shockwaves, flashes, screen shake), `music` (`MusicPlayer` playlists)
- **`ember_ui`** — `text` (aligned, shadowed, bold text) and `layout::centered_rect`

## Build and run

```bash
make setup                  # toolchain components + git hooks
make start                  # the editor: New Game…, Open Game…
make demo                   # the editor plays a scripted tour of itself (docs/guides/demos.md)
make player PROJECT=<dir>   # play a project folder
make example                # engine demo: crates/ember/examples/hello_scene.rs
make ui-demo                # UI demo
make player-web PROJECT=<dir>    # build it for the browser (needs make setup-wasi once)
make player-serve PROJECT=<dir>
make export-players         # the release editor with the players File > Export copies
```

To ship a game, follow the export guides: [desktop](docs/guides/export-desktop.md) and [web](docs/guides/export-web.md).

Tests and checks:

```bash
make test                   # whole workspace
make test-engine            # the engine crates
make test-crate CRATE=ember-scene
make check                  # clippy, warnings as errors
make gates                  # layer and macroquad architecture checks
make ci                     # everything CI runs, before each push
```

Run `make help` for the full list. Web builds go through the shared `scripts/build-web.sh <crate>` (each game's `tools/build-web.sh` wraps it).

### Web check

`make web-check` builds `ember-player` for the web with two games (`crates/ember-player/demo`, and `crates/ember-player/webcheck`, which uses the v0.4 features), then plays them in headless Chromium, Firefox and WebKit (Safari's engine) with Playwright. For each browser it checks that the page loads with a clean console, that frames run and draw, that keys reach the game, that a save survives a reload, the profiler, gamepads with none plugged in, a paste, and what fullscreen and the clipboard do; it saves a screenshot of each game in `target/web-check/`. It needs Node.js; the first run installs `playwright-core` in `target/web-check`, and `npx playwright-core install chromium firefox webkit` fetches the browsers once. `WEB_CHECK="--browsers webkit"` picks browsers. A browser that cannot start is reported as not run (`--strict` makes that a failure).

## Principles

- **Rule of Three** — a pattern moves into the engine only after it has appeared three times.
- **One decision, one ADR** — engine changes are recorded in an ADR; the starter kit has a public digest.
- **Data-driven** — scenes live in `.escene` files and game content in `.ron` where practical.
- **Tests required** — every engine change and game ships with tests; games are tested headless through `SceneLoop`.
- **Gates stay green** — clippy, formatting and the architecture checks must pass before a push.

## Documentation

- The public docs (getting started, the editor, the scene format, web builds, the design and the decisions) are in the [starter kit](https://github.com/ember-hq/ember-starter-kit).
- The Luau API → [`crates/ember-script/API.md`](crates/ember-script/API.md), generated by `make script-api`
- Export a game for the desktop → [`docs/guides/export-desktop.md`](docs/guides/export-desktop.md), for the web (itch.io) → [`docs/guides/export-web.md`](docs/guides/export-web.md)
- Plugins: folders of Luau and scenes a game turns on, File › Plugins… → [`docs/guides/plugins.md`](docs/guides/plugins.md)
- Autosave and recovering unsaved work after a crash → [`docs/guides/autosave.md`](docs/guides/autosave.md)
- Help in the editor (F1), offline, and the docs as Markdown files (`make help-docs`) → [`docs/guides/help.md`](docs/guides/help.md)
- Scripted tours of the editor (`make demo`, videos with `make demo-record`) → [`docs/guides/demos.md`](docs/guides/demos.md)
- Approved pictures of the demo and kit games, `make pictures` → [`docs/guides/picture-tests.md`](docs/guides/picture-tests.md)
- What CI tries on the systems nobody on the team has (the wgpu window, a sound device, a gamepad), `make window-check` → [`docs/guides/untouched-platforms.md`](docs/guides/untouched-platforms.md)
- How the engine is built (v0.4) → [`docs/architecture-v0.4.md`](docs/architecture-v0.4.md)
- Claude (or any MCP client) in the open editor → [`crates/ember-editor/BRIDGE.md`](crates/ember-editor/BRIDGE.md)
- Rust API → `make doc`
- What changed → [`CHANGELOG.md`](CHANGELOG.md)
