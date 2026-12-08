# Ember

A 2D game engine in Rust, with a node/scene model, signals, swappable servers and a scene editor. It grew out of 17 games written first without it; all 17 now run on the engine, and an 18th, **Moon Gate**, is the first game designed for it.

- **Version**: `v0.2.1` tagged (see [CHANGELOG.md](CHANGELOG.md)); v0.3 planned
- **Language**: Rust, edition 2024, resolver 3
- **Backend**: macroquad 0.4 (window, rendering, audio), isolated in two backend crates
- **Math**: glam 0.27 · **Data**: serde + RON (`.escene` scenes, `.ron` content) · **Native config**: dotenvy (`.env`)
- **Targets**: native (macOS, Linux, Windows) + `wasm32-unknown-unknown`
- **Quality gate**: `make pre-push` — rustfmt, clippy with `-D warnings`, the architecture gates, the docs guard, all tests, and the vault link check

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
| L4 Main | `ember-editor` | Scene editor: outline, typed inspector, preview, undo/redo, lossless save |
| L4 Main | `ember` | Facade: `ember::prelude::*`, `run()` |

A game's `main.rs` is one call; the game itself is a tree of nodes:

```rust
fn main() {
    pong::scene::run();
}
```

## Games

| Game | What it exercises | Platform |
|---|---|---|
| **Pong** | AABB collisions, simple AI, score via signals, scene in `pong.escene`, opens in the editor | Native |
| **Breakout** | RON levels, substepping, angular bounce | Native |
| **Snake** | Grid logic, fixed-step timer, level progression | Native |
| **Asteroids** | Rotation, inertia, wrap-around, seeded RNG, high score | Native |
| **Bullet Hell** | Data-driven waves, emitters, graze multiplier, screen shake, hitstop | Native |
| **Minesweeper** | `Grid<T>`, mouse input, UI buttons, flood fill, chord, best times | Native |
| **Simon** | Audio, circle buttons, sequence timers, best score | Native |
| **Memory** | Grid clicking, two-step selection, best time | Native |
| **FreeCell** | Drag-and-drop state machine, super-moves, undo/redo | Native |
| **Air Hockey** | PvP / PvAI, goalkeeper AI, sound bank, countdown | Native |
| **Zhuo Ji** | 108 tiles, 4-player turns, shanten, claim window, CJK tiles | Native |
| **ember-wars** | Catapult, auto-combat, 28-node upgrade tree, units as nodes | Native |
| **Jade Garden** | Match-3, cascades, tweens, CJK subset, parallax, music | Native + web |
| **Accretion** | Incremental production chain, prestige, high DPI | Native + web |
| **Taiji** | Time-dilation Pong, letterboxed virtual resolution | Native (prototype) |
| **Pagoda** | One-button stacker, procedural ink-wash art, mobile web shell | Native + web |
| **Bore Inc** | Incremental mining, pixel-perfect textures | Abandoned (kept as a reference) |
| **Moon Gate** | Sliding grid puzzle, 25 levels made in the editor, instanced pieces, persistent progress, art and sound made in code — the v0.2 showcase | Native + web (touch) |
| **Scaling Law** | Narrative incremental (run an AI lab, 7 endings), RON story, tweens, `Storage` saves, headless balance bot | Native + web |
| **Afterglow** | Incremental platformer, a project folder with **no Rust**: Luau scripts on built-in nodes, played by `ember-player`; afterglows replay your best run (AG1 slice; v0.3's proof game) | Native + web |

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
make run GAME=pong          # or: cargo run -p pong
make run-release GAME=pagoda
make example                # engine demo: crates/ember/examples/hello_scene.rs
make ui-demo                # UI demo
make edit GAME=pong         # open a game's scene in the editor
make web GAME=pagoda        # browser build (jade-garden, accretion, pagoda, bore-inc, scaling-law, moon-gate, house-edge)
make web-serve GAME=pagoda
```

Tests and checks:

```bash
make test                   # whole workspace
make test-engine            # the 11 engine crates
make test-game GAME=ember-wars FILTER=catapult
make check                  # clippy, warnings as errors
make gates                  # layer and macroquad architecture checks
make pre-push               # everything, before each push
```

Run `make help` for the full list. Web builds go through the shared `scripts/build-web.sh <crate>` (each game's `tools/build-web.sh` wraps it) and are described in `ember-vault/20 Workspace/Browser Build (WASM).md`.

## Principles

- **Rule of Three** — a pattern moves into the engine only after it has appeared three times.
- **One decision, one ADR** — engine changes are recorded in `ember-vault/50 Decisions/`.
- **Data-driven** — scenes live in `.escene` files and game content in `.ron` where practical.
- **Tests required** — every engine change and game ships with tests; games are tested headless through `SceneLoop`.
- **Gates stay green** — clippy, formatting and the architecture checks must pass before a push.

## Documentation

All documentation lives in the Obsidian vault **`ember-vault/`** (open the folder with Obsidian → *Open folder as vault*, or `make vault`). Start at `00 Home.md`.

- Engine spec → `ember-vault/10 Engine Spec v0.1/` and the v0.2 deltas in `10 Engine Spec v0.2/`
- WASM builds → `ember-vault/20 Workspace/Browser Build (WASM).md`
- Game hubs and design notes → `ember-vault/30 Games/<Game>/`
- One note per crate → `ember-vault/40 Crates/`
- Decisions (ADRs) → `ember-vault/50 Decisions/`
- Current plan, roadmap tracker, handover → `ember-vault/60 Progress/`

Rule: only `README.md` files and the root `CHANGELOG.md` live outside the vault (checked by `make docs-guard`).
