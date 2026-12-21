# Picture tests: approved pictures of every demo and kit game

A picture test draws a game with no window and checks that it looks the
way a person approved. If a change moves a sprite, shifts a colour or
breaks a light, the test fails and shows you the difference.

## What is covered

Seven pictures from five games (`crates/ember-editor/tests/picture_approval.rs`):

| Game | Pictures |
|---|---|
| Player demo (`crates/ember-player/demo`) | `demo-title` (frame 90), `demo-walk` (walking right, frame 90) |
| Lit check (`crates/ember-player/litcheck`) | `litcheck-relief` (normal map, frame 30) |
| Web check (`crates/ember-player/webcheck`) | `webcheck-looks` (frame 90) |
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

They open a hidden window, so they need a display (on Linux with none:
`xvfb-run make pictures`). On a difference the test fails and writes, to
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
silicon). CI also checks **Linux** (Mesa software GL under Xvfb), whose
blending and sampling can round a step differently, so the test allows:

- a pixel counts as different only when a channel is off by **more than 8** of 255,
- and the picture fails only when **more than 0.05%** of its pixels (28 of 57 600) differ.

That is small on purpose: recolouring the platformer's whole player is
192 pixels and must fail. The numbers are a first guess for Linux: we could
not run Linux or Windows CI while writing this. If a Linux run fails on
noise only, the artifact shows how much; then change the two constants in
`picture_approval.rs` and say why here. Windows is not checked.
