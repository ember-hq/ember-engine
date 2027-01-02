# Ember

Ember is a 2D game engine written in Rust, with its own editor. You build a
game from scenes and nodes, script it in Luau or write it in Rust, and ship
it to macOS, Windows, Linux and the web.

![The Ember editor with a small game open](docs/images/editor.png)

- **Version** 0.6.41 · [what changed](CHANGELOG.md)
- **Licence** MIT or Apache 2.0, as you prefer
- **Not 1.0 yet**: a new minor version (0.6 to 0.7) may ask you to change
  something. The changelog then says what.

## Try it

You need [Rust](https://rustup.rs), `make` and a C++ compiler:

- **macOS**: `xcode-select --install`
- **Debian or Ubuntu**: `sudo apt install build-essential pkg-config libasound2-dev libudev-dev`
- **Windows**: Visual Studio's "Desktop development with C++", and Git Bash
  to run `make`

```bash
git clone https://github.com/ember-hq/ember-engine
cd ember-engine
make setup      # clippy, rustfmt, the web target and the commit hook
make start      # opens the editor: New Game… or Open Game…
```

The first build takes several minutes; later ones do not. To see a finished
game first, play the demo that comes with the engine:

```bash
make player PROJECT=crates/ember-player/demo
```

`make demo` shows the editor building something by itself, and F1 in the
editor opens the help, offline.

## Make a game

**In the editor, with Luau.** A game is a folder: a `game.eproject` file,
scenes, scripts and art. A script extends the node it is attached to, and
saving it reloads it while the game runs. This moves
the player of the demo:

```lua
export = { speed = 90, jump = 250, gravity = 900 }

function physics_process(self, dt)
  local y = self.velocity.y + self.gravity * dt
  if self:is_on_floor() and input.pressed("jump") then
    y = -self.jump
  end
  self.velocity = vec2(input.axis("left", "right") * self.speed, y)
  self:move_and_slide()
end
```

Everything a script can call is in the [Luau API](crates/ember-script/API.md).

**In Rust.** Depend on the `ember` crate and write your own nodes:

```toml
[dependencies]
ember = { git = "https://github.com/ember-hq/ember-engine", tag = "v0.6.41" }
```

```rust
use ember::prelude::*;

#[derive(Node)]
#[class_name = "Hello"]
struct Hello {
    name: String,
}

impl Node for Hello {
    fn draw(&self, ctx: &mut DrawContext) {
        ctx.render().draw_rect(Rect::new(40.0, 40.0, 80.0, 80.0), Color::WHITE);
    }
}

fn main() {
    let mut tree = NodeTree::new();
    let root = tree.insert(Hello { name: "Hello".into() });
    tree.set_root(root);
    open_window(WindowConfig::new("Hello", 320, 240), move |renderer, audio| {
        SceneLoop::new(tree, renderer, audio, Rect::new(0.0, 0.0, 320.0, 240.0))
    });
}
```

`make example` runs a longer one, and `make doc` opens the Rust API.

**Two complete games** to read, one in Rust and one in Luau only, are in the
[starter kit](https://github.com/ember-hq/ember-starter-kit), which is on
engine 0.6.1.

## What is in it

| | |
|---|---|
| **Drawing** | Sprites and Aseprite files, tile maps, parallax, particles, [lights with shadows](docs/guides/lights.md), [normal maps](docs/guides/normal-maps.md), shaders and [screen passes](docs/guides/screen-passes.md), a [pixel-perfect camera](docs/guides/pixel-perfect-camera.md), [lines, shapes and drawing from a script](docs/guides/drawing.md) |
| **Worlds** | [Rigid bodies](docs/guides/physics.md), [finding a way](docs/guides/finding-a-way.md), [sprites you can cut](docs/guides/carving.md), [endless tile maps](docs/guides/tile-editing.md), [worlds made from a seed](docs/guides/procedural-generation.md), [weather](docs/guides/weather.md), [live matter](docs/guides/matter.md) |
| **Playing** | Keyboard, mouse, gamepads and [touch](docs/guides/touch-controls.md) as named actions; [state machines](docs/guides/state-machines.md) and [code that waits](docs/guides/tasks.md); saves with backups; sound; UI nodes |
| **Editor** | Scenes, scripts, sprites and tiles in one window; undo for everything; Play with a live inspector, a console and a profiler; [recovery after a crash](docs/guides/autosave.md); [plugins](docs/guides/plugins.md) |
| **Tools** | [Tests for your game](docs/guides/testing-games.md), pictures of a scene with no window, [frame times](docs/guides/performance.md), and an [MCP bridge](crates/ember-editor/BRIDGE.md) that lets an AI assistant work in the open editor |

## Ship it

File › Export in the editor makes the game's folder for your own system or
for the web. Build the players it copies once, with `make export-players`
(for the web, after `make setup-wasi`).

| | Drawn with | Guide |
|---|---|---|
| macOS, Windows, Linux | wgpu: Metal, Direct3D 12, Vulkan or OpenGL | [Desktop](docs/guides/export-desktop.md) |
| Browsers | wgpu: WebGPU, or WebGL 2 where there is none | [Web and itch.io](docs/guides/export-web.md) |

There is no Android or iOS export. A web game does play in a phone's browser.

## How it is built

A game is a tree of nodes. Each frame, a host (the window, or the web page)
reads the input and hands it to the tree; the tree runs its scripts and
physics, then draws through two traits, `RenderingServer` and `AudioServer`.
Nothing above those traits knows which library draws or plays, so games are
tested with no window and no sound card.

The crates form four layers, and none uses a layer above its own:

```mermaid
flowchart TB
  subgraph L4 [Main]
    ember["ember<br/>what a game depends on"]
    player["ember-player<br/>plays a game folder"]
    editor["ember-editor"]
  end
  subgraph L3 [Scene]
    scene["ember-scene<br/>nodes, signals, scenes"]
    ui["ember-ui"]
    script["ember-script<br/>Luau"]
    assets["ember-assets<br/>files and saves"]
  end
  subgraph L2 [Servers]
    servers["ember-servers<br/>drawing, sound and physics"]
    input["ember-input"]
    desktop["Desktop<br/>host-winit, render-wgpu, audio-cpal"]
    web["Web<br/>host-web, render-wgpu, audio-web"]
  end
  subgraph L1 [Core]
    core["ember-core<br/>maths, time, main loop"]
  end
  L4 --> L3 --> L2 --> L1
```

Five small crates help them: `ember-macros` (`#[derive(Node)]`),
`ember-physics` (rigid bodies), `ember-aseprite` (reads `.aseprite` files),
`ember-gamepads`, and `ember-platform` (the clipboard and dropped files). An
outside library such as wgpu, winit or Luau belongs to one crate only.
`make gates` checks both rules.

[The architecture page](docs/architecture.md) goes through each part, and
[`docs/decisions`](docs/decisions) says why things are as they are.

## Work on the engine

```bash
make test-crate CRATE=ember-scene   # one crate's tests
make check gates                    # clippy, and who may depend on whom
make ci                             # formatting, clippy, gates and every test
make pictures                       # draws the demo games, compares them with approved pictures
make help                           # every command
```

GitHub runs the same checks on macOS, Windows and Linux for each pull
request, opens a real window on all three, and plays web builds in Chromium,
Firefox and WebKit ([how](docs/guides/browser-matrix.md)).

- Commit messages read `type(scope): Description`; the hook from `make setup`
  checks them.
- A change comes with a test, and a line in the [changelog](CHANGELOG.md).
- A decision others must follow gets a page in `docs/decisions`.
- Something moves into the engine once three games have needed it.

All the guides are in [`docs/guides`](docs/guides).
