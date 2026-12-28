# Picture tests: approved pictures of every demo and kit game

A picture test draws a game with no window and checks that it looks the
way a person approved. If a change moves a sprite, shifts a colour or
breaks a light, the test fails and shows you the difference.

## What is covered

Twenty pictures from fifteen games (`crates/ember-editor/tests/picture_approval.rs`):

| Game | Pictures |
|---|---|
| Player demo (`crates/ember-player/demo`) | `demo-title` (frame 90), `demo-walk` (walking right, frame 90) |
| Lit check (`crates/ember-player/litcheck`) | `litcheck-relief` (normal map, frame 30) |
| Web check (`crates/ember-player/webcheck`) | `webcheck-looks` (frame 90) |
| Parallax check (`crates/ember-player/parallaxcheck`) | `parallaxcheck-drive` (frame 120) |
| Procgen check (`crates/ember-player/procgencheck`) | `procgencheck-forest` (frame 10), `procgencheck-new-world` (a new seed, walking right, frame 60) |
| Chunk check (`crates/ember-player/chunkcheck`) | `chunkcheck-walk` (frame 120) |
| Physics check (`crates/ember-player/physicscheck`) | `physicscheck-fall` (the tree halfway down, frame 120) |
| Carve check (`crates/ember-player/carvecheck`) | `carvecheck-chop-saw` (eight axe strokes and a saw cut, frame 60) |
| Fell check (`crates/ember-player/fellcheck`) | `fellcheck-felled` (notch, back cut, the tree falls, a saw cut makes two logs, frame 240) |
| Snow check (`crates/ember-player/snowcheck`) | `snowcheck-walk` (footprints in the snow layer, a trench and soil pit, a pit the snow fell into, a mound, frame 150) |
| Safe area check (`crates/ember-player/safecheck`) | `safecheck-phone` (a pretend phone held sideways, frame 10) |
| Pixel font check (`crates/ember-player/fontcheck`) | `fontcheck-pixel-ui` (a pixel font in Label2D, NinePatch boxes, a skinned HUD, frame 10) |
| Winter check (`crates/ember-player/wintercheck`) | `wintercheck-snow` (walking right, frame 110), `wintercheck-blizzard` (frost, frame 150), `wintercheck-night` (stars, framing, frame 150) |
| Platformer template | `platformer-start` (frame 20), `platformer-run-jump` (frame 100) |
| Empty template | `empty-start` (frame 1) |

Each picture is 320×180 (the games' pixel size), drawn with
`ember-editor play`: one physics step per frame, `math.random` seed 1, the
player's hands from a small input script. Nothing depends on the clock, so
the same game gives the same picture on every run.

The editor's scripted demos (`demos/*.luau`) play the editor's own UI, not a
game, and are not part of this.

## Run them

```bash
make pictures
```

They are drawn with wgpu, as a desktop game is (ADR-146): no window and
no display, but a graphics adapter (on Linux with none, Mesa's software
Vulkan). On a difference the test fails and writes, to
`target/picture-diffs/` (or `$EMBER_PICTURE_OUT`):

- `<name>.actual.png`: what the game draws now,
- `<name>.expected.png`: the approved picture,
- `<name>.diff.png`: the differing pixels in red on a dark copy.

In CI these files are uploaded as the artifact `picture-diffs-<os>`.

## After an intended change

Look at the diff, and if the new look is what you want:

```bash
make pictures-approve
git diff --stat crates/ember-editor/tests/approved
```

Open the changed PNGs, then commit them with your change. Approve only on
macOS if you can: that is where the approved pictures come from.
To add a game or frame, add a `Case` in `picture_approval.rs` and approve.
Keep the set small (one to three pictures a game, 320×180).

## How exact is it

On the machine they were made on, the match is exact (`EMBER_PICTURE_STRICT=1`
asks for that). The approved pictures were made on **macOS** (Apple
silicon). Otherwise the test allows a small difference:

- a pixel counts as different only when a channel is off by **more than 8** of 255,
- and a picture fails only when **more than 0.1%** of its pixels (57 of 57 600) differ.

That is small on purpose: recolouring the platformer's whole player is
192 pixels and must fail. The numbers come from the first Linux CI run:
the demo's title differed by 28 pixels, the others by none, except one.

`webcheck-looks` is allowed **0.5%** (288 pixels). Its corridor is made of
slanted polygons. Mesa's software GL (Linux) and Apple's GL decide
differently which pixels on a slanted edge belong to the polygon: CI showed
155 pixels (0.27%), all on the two slanted wall edges. It is not time or
random: one machine draws the same picture every run.

## Another backend

The pictures are drawn by the backend the `EMBER_BACKEND` variable
names (ADR-135; wgpu when it is not set). The approved pictures are
macroquad's, and wgpu is held to them, except those it has in a folder
of its own, `tests/approved/wgpu/`. So `make pictures-approve` draws
with macroquad, and `make pictures-approve EMBER_BACKEND=wgpu` writes in
that folder, for a picture wgpu must draw differently
(`EMBER_PICTURE_ONLY` names it). The `headless` backend draws nothing
and has no pictures.

`make pictures-macroquad` draws every game as the web does, until it
moves to wgpu (ADR-145). It opens a hidden window, so it needs a display
(on Linux with none, under `xvfb-run`); so does `make pictures-approve`.

wgpu draws every game (ADR-139 to ADR-141). On macOS thirteen of the
twenty match macroquad's to the pixel, and the light check but for 2
pixels by one step. Where the others do not, it is an edge lying
exactly on a pixel's
centre: OpenGL gives that pixel to the shape below the edge, Metal,
Vulkan and Direct3D to the shape above it. Neither is wrong; a game
that must look the same on both keeps its edges off the half pixel.
The snow check has many such edges, so it is the one game with a wgpu
picture of its own, in `tests/approved/wgpu/` (ADR-140).

A light map has half a window's pixels each way, so there the centres
of its pixels are the odd units: a box that casts a shadow from an odd
coordinate has its shadow's edge on them, and the two backends differ
by a row of the map along it (the web check's box, 107 pixels). Moved
a quarter unit, the same picture differs by 4 pixels, one step each.

`EMBER_PICTURE_ONLY=a,b` draws only the cases named, with any backend.

## Where it runs

- **CI covers Linux only**, with both backends: wgpu on Mesa's software
  Vulkan, macroquad on its software GL under Xvfb. GitHub's macOS
  runners have no OpenGL context for macroquad.
- **macOS and Windows are checked by the developers**, on their own
  machine, with `make pictures` (and `make pictures-approve` after an
  intended change). Windows has not been run by us yet.
