# Ember

A 2D game engine in Rust, with a node/scene model, signals, swappable servers and a scene editor. It grew out of 17 games written first without it; all 17 now run on the engine, and an 18th, **Moon Gate**, is the first game designed for it.

- **Version**: `0.3.0` (see [CHANGELOG.md](CHANGELOG.md))
- **Language**: Rust, edition 2024, resolver 3
- **Backend**: macroquad 0.4 (window, rendering, audio), isolated in two backend crates
- **Math**: glam 0.27 · **Data**: serde + RON (`.escene` scenes, `.ron` content) · **Native config**: dotenvy (`.env`)
- **Targets**: native (macOS, Linux, Windows) + `wasm32-unknown-unknown`
- **Quality gate**: `make ci` — rustfmt, clippy with `-D warnings`, the architecture gates and all tests

## Architecture

Engine crates sit in layers; each may only depend on the layers below it (checked by `make layers`). Games depend on the `ember` facade, never on macroquad (checked by `make macroquad`).

| Layer | Crate | Role |
|---|---|---|
| L1 Core | `ember-core` | Math, colour, time, `Object`, `MainLoop`, `Transform2D`, `Grid`, `.env` config — no graphics dependency |
| L1 Core | `ember-macros` | `#[derive(Node)]` (with `#[export]` fields), `#[signal]` |
| L2 Servers | `ember-servers` | `RenderingServer`, `AudioServer`, `Camera2d` traits |
| L2 Servers | `ember-input` | `Input` frame snapshot, action map (keys, gamepad, mouse, swipes) |
| L2 Backend | `ember-render-macroquad`, `ember-audio-macroquad` | The only crates that import macroquad |
| L3 Scene | `ember-scene` | `NodeTree`, signals, groups, `PackedScene` / `.escene`, `TileMap`, scene change, `SceneLoop` |
| L3 Scene | `ember-ui` | UI nodes: buttons, labels, containers, `ScrollContainer` |
| L3 Scene | `ember-assets` | `AssetServer`: textures, fonts, clips, hot reload |
| L3 Scene | `ember-script` | Luau scripts on nodes: sandboxed, natively and on the web |
| L4 Main | `ember-editor` | The editor: projects, scenes, scripts, sprites, tiles, Play, export |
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
make player PROJECT=<dir>   # play a project folder
make example                # engine demo: crates/ember/examples/hello_scene.rs
make ui-demo                # UI demo
make player-web PROJECT=<dir>    # build it for the browser (needs make setup-wasi once)
make player-serve PROJECT=<dir>
```

Tests and checks:

```bash
make test                   # whole workspace
make test-engine            # the 11 engine crates
make test-crate CRATE=ember-scene
make check                  # clippy, warnings as errors
make gates                  # layer and macroquad architecture checks
make ci                     # everything CI runs, before each push
```

Run `make help` for the full list. Web builds go through the shared `scripts/build-web.sh <crate>` (each game's `tools/build-web.sh` wraps it).

## Principles

- **Rule of Three** — a pattern moves into the engine only after it has appeared three times.
- **One decision, one ADR** — engine changes are recorded in an ADR; the starter kit has a public digest.
- **Data-driven** — scenes live in `.escene` files and game content in `.ron` where practical.
- **Tests required** — every engine change and game ships with tests; games are tested headless through `SceneLoop`.
- **Gates stay green** — clippy, formatting and the architecture checks must pass before a push.

## Documentation

- The public docs (getting started, the editor, the scene format, web builds, the design and the decisions) are in the [starter kit](https://github.com/ember-hq/ember-starter-kit).
- The Luau API → [`crates/ember-script/API.md`](crates/ember-script/API.md), generated by `make script-api`
- Claude (or any MCP client) in the open editor → [`crates/ember-editor/BRIDGE.md`](crates/ember-editor/BRIDGE.md)
- Rust API → `make doc`
- What changed → [`CHANGELOG.md`](CHANGELOG.md)
