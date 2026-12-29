# The browser matrix: every web build in Chromium, Firefox and WebKit

The browser matrix builds a few games for the web and plays each one in
headless Chromium (Chrome, Edge), Firefox and WebKit (Safari's engine).
A run fails when the game does not start, draws a blank canvas, or puts
an error in the browser's console. It writes a table with each run's
frame times. CI runs it on every push and pull request, so Firefox,
Safari and the frame rate are no longer only hand checks.

## What is covered

Four games, each in three browsers, 300 frames timed per run:

| Game | Why |
|---|---|
| Player demo (`crates/ember-player/demo`) | Luau scripts, sprites, tiles, text |
| Look check (`crates/ember-player/passcheck`) | the four screen passes and `palette_swap` |
| Lit check (`crates/ember-player/litcheck`) | lights and a normal map |
| Platformer template | the kit game a new user starts from |

No game in the repository has sound yet, so sound is not covered. A game
with sound can be added with `--games` (and to `DEFAULT_GAMES` in the
script) once one exists.

CI plays them twice: the web build players get, and with `--macroquad` the
older one drawn with macroquad, until that goes (ADR-150). That one has its
own folder and table, `target/browser-matrix-macroquad` and
`target/browser-matrix-macroquad.md`.

`make web-check` is a different, longer check of what a page must do
(keys, saves after a reload, the clipboard, fullscreen); it stays a hand
check.

## Run it

```bash
make browsers
```

The first run installs Playwright in `scripts/browser-matrix/node_modules`
(the version is pinned by `package-lock.json`) and its three browsers in
Playwright's cache (a few hundred MB, once). Then it builds the four games
(`scripts/build-player-web.sh`), serves them on
`127.0.0.1`, and plays them. It needs Node.js 18 or newer and the WASI SDK
(`make setup-wasi`).

Options go in `BROWSERS`:

```bash
make browsers BROWSERS="--browsers chromium,webkit"
make browsers BROWSERS="--no-build --frames 600"
node scripts/browser-matrix/matrix.mjs --help
```

## What fails a run

- a console error, a failed assertion, an uncaught page error, a page
  crash, a file that does not load (HTTP 400 or more);
- a console warning that is a GL or engine error in disguise: Chromium and
  Firefox report WebGL errors as warnings (`WebGL: INVALID_…`,
  `WebGL warning: …`), and the engine marks its own with ⚠️;
- the page shows "this browser cannot run this game";
- fewer than 60 frames in 60 s after loading, or the 300 timed frames not
  done in 60 s more;
- a blank canvas (fewer than 3 colours in the screenshot);
- a browser that does not start.

An error like the one fixed in 0.4.3, "glBindTexture called with an
already deleted texture", fails it. CI checks that first: one step plays
the demo with `--inject-error`, which makes the page log such an error,
and fails if the matrix lets it through.

Other warnings are listed under the table but do not fail.

### The allow-list

`scripts/browser-matrix/allow.txt` lists browser messages that are not
the game's fault. One per line: a part of the message, or
`/a regular expression/`. A message that matches is counted as *allowed*
and does not fail the run. It is empty: add a line only for real browser
noise, with a comment saying which browser prints it and why it is
harmless.

## The table

The table goes to `target/browser-matrix.md`, and on GitHub Actions to
the job's summary (the run's page). `target/browser-matrix/` keeps a
screenshot per game and browser and `results.json`; CI uploads them as
the `browser-matrix` artifact.

| Column | Meaning |
|---|---|
| Mean frame, p95 frame | time from one animation frame to the next; 16.7 ms is 60 frames a second. p95: 95 frames out of 100 are at most this long |
| Mean work, p95 work | time spent in the game's frame code, on the CPU |
| First error | the first message that failed the run |

A second table gives each browser's version and the renderer its WebGL
uses.

The times come from `window.__ember`, a small frame timer in the web
player's page (ADR-116). It ships with every web export: type
`__ember.stats()` in a browser's console to see a game's frame times.

## The frame times are not a player's

Headless browsers keep their own frame clock, and CI has no GPU:

- **On CI** (Linux), WebGL is drawn in software: SwiftShader in Chromium,
  Mesa's llvmpipe in Firefox and WebKit. The times say whether a change
  made a game slower than the run before it, not how fast it is on a
  player's computer.
- **On a Mac**, headless Chromium also draws with SwiftShader and runs
  faster than 60 Hz; headless WebKit uses the GPU but runs at 30 Hz
  (33.3 ms a frame, whatever the game does).

WebKit's clock moves in 1 ms steps, so its *work* p95 reads 0 or 1 ms;
its mean is still right over many frames.

*Work* is the better number to compare: it is the game's own time, not the
browser's clock. It does not include the GPU's time.

## Known limits

- **Firefox on Linux has no WebGL headless.** With no display it finds
  no GL driver ("Exhausted GL driver options"). CI runs it with a window
  on a virtual display: `--headed firefox` under `xvfb-run`. The other
  two stay headless.
- **Firefox on macOS 27.** Playwright's Firefox (150, Playwright 1.60) does
  not start headless on macOS 27.2: it stops at "RenderCompositorSWGL
  failed mapping default framebuffer" and Playwright times out. Locally,
  use `BROWSERS="--browsers chromium,webkit"`; CI (Linux) runs Firefox.
- **WebKit on a macOS newer than Playwright knows** may want
  `PLAYWRIGHT_HOST_PLATFORM_OVERRIDE=mac14-arm64` in front of
  `make browsers`.
- No sound, no input: the games run on their own. Keys, saves and the
  clipboard are `make web-check`'s.
