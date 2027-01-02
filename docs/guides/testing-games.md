# Testing a game: its own tests, in Luau

`ember-editor test` runs a game's tests and says which passed. Write them
in Luau, beside the scripts they check, and run them before you commit or
in CI. There are two kinds:

- **Test files**, named `*.test.luau`: small functions that check your
  modules (a forest grows the same from the same seed, an order's price
  adds up, a save loads back). They run in a second or less, with no
  window.
- **Test scenes**, named `*.test.escene`: a scene played frame by frame,
  as `ember-editor play` plays it, until one of its scripts says it
  passed or failed. For what needs nodes and a tree: a body falls on the
  floor, a door opens when the player walks in.

## A test file

Put it anywhere in the game folder: next to the module
(`scripts/forest/life.test.luau`) or in a `tests/` folder.

```luau
local Forest = require("scripts/forest/life")

test("a seed makes the same forest", function()
    local a, b = Forest.new(2026), Forest.new(2026)
    check.equal(a:trees_in(0, 1000, 0), b:trees_in(0, 1000, 0))
end)

test("a birch is 10.7 m at 30 years", function()
    check.near(Forest.curve(Forest.SPECIES.birch.height, 30), 10.7)
end)

test("a felled tree is gone", function()
    local f = Forest.new(7)
    local first = f:trees_in(0, 500, 0)[1]
    f:fell(first.id, 0)
    check(f:find(first.id, 0).felled, "felled")
end)
```

Each `test(name, fn)` is one test. It passes when `fn` returns, and fails
when it raises an error: a failed check, `error(...)`, or a bug (indexing
`nil`). A failure stops that test only; the next one runs. Tests run in
the order they are written and share the file's top-level locals.

| Call | |
|---|---|
| `test(name, fn)` | a test of this file |
| `test.all(t)` | each function of the table `t` is a test, named by its key, in name order |
| `check(cond, msg?)` | fails here unless `cond` |
| `check.equal(actual, expected, msg?)` | the same values; tables are compared key by key |
| `check.near(actual, expected, within?, msg?)` | two numbers or two `vec2`s at most `within` apart (`1e-6` by default) |
| `check.fails(fn, part?)` | `fn` raises an error, whose message contains `part` if given; returns the message |
| `test.fail(msg)` | fails here with `msg` |

A failure names the line it happened on:
`tests/forest.test.luau:12: same clock: expected 12, got 11`.

What a test file can use is the game's script API without a scene:
`require` (modules under `scripts/`), `storage` (in memory: the game's
saves are not touched), `saves`, `procgen`, `vec2`, `math`, `string`,
`table`, `perf.clock()`. `math.random` starts from seed 1, so a run is
the same every time. `tree`, `input`, `time`, `audio` and `self` need a
node in a running scene: use them in a test scene. Each file gets a
fresh VM: one file's tests cannot change another's.

### From a table of tests

A file that keeps its tests in a table, as
`scripts/forest/tests.luau` in *Let's Make Some Firewood* does, needs one
line at the end instead of its own loop:

```luau
local TESTS = {}
TESTS.growth_follows_the_tables = function() ... end
TESTS.determinism = function() ... end
test.all(TESTS)
```

Its own `local function check(cond, what) error(what, 2) end` still works
(it hides the global `check`). Rename the file `forest.test.luau`, and the
`forest_tests.escene` that ran it in `ready` is no longer needed.

A file with its own `local function test(name, fn)` that collects tests
in a list (`scripts/story/tests.luau`) drops that function and its
`ready`: the same `test("…", function() … end)` calls then register with
the runner.

## A test scene

A scene named `*.test.escene` (for example `scenes/door.test.escene`)
whose scripts call `test.pass()` when what they wait for has happened,
or `test.fail(msg)` when it went wrong:

```luau
-- scripts/door_check.luau, on the scene's root
function ready(self)
    self.frames = 0
end

function process(self, dt)
    self.frames += 1
    local door = self:get_node("Door")
    if door.open then
        test.pass()
    elseif self.frames > 120 then
        test.fail("the door did not open in two seconds")
    end
end
```

The scene is played as `ember-editor play` plays a scene: the project's
canvas, one physics step a frame, `math.random` from seed 1, with no
window and no display (it needs a graphics adapter: see below). It
fails on a script error (a failed `check` included), when the game quits
before `test.pass()`, and after `--frames` frames (600, ten seconds) with
neither call. `test(name, fn)` is refused in a test scene. `storage` is
in memory here too.

### Pressing buttons

A test scene can play the game, not only watch it:

| Call | |
|---|---|
| `test.press(name)`, `test.release(name)` | Down, up |
| `test.tap(name)` | Down for one frame |
| `test.hold(name, frames)` | Down for that many frames |
| `test.click(x, y)` | A left click, in the game's pixels |

`name` is an action of the game or a key (`"jump"`, `"Space"`). The input
starts at the next frame:

```luau
function ready(self)
    self.frames = 0
    test.hold("right", 60)
end

function physics_process(self, dt)
    self.frames += 1
    if self.frames == 70 then
        check(self:get_node("Player").position.x > 80, "the player ran")
        test.pass()
    end
end
```

Other scenes (`forest_test.escene`, a scene to try things by hand) are
not test scenes: only the `.test.escene` ending counts.

### A bug as a test

A replay holds the input of a run that showed a bug (**Run > Save
Replay** in the editor, or `replay.save()` in the game). A test scene
plays it again and checks:

```luau
function ready(self)
    test.replay("replays/stuck.ereplay")
end

function process(self, dt)
    if test.replayed() then
        check(self:get_node("Level/Player").position.y < 400, "not in the pit")
        test.pass()
    end
end
```

The test scene has the recording's scene as a child (`instance:`), so a
node's path starts with that child's name. `test.replay` starts the scene
again with the recording's random seed and saves, then takes its input
frame by frame. Keep `--frames` above the replay's length.

## Run them

```bash
ember-editor test games/my-game
make game-test PROJECT=games/my-game
make game-test PROJECT=games/my-game ARGS="--filter forest --verbose"
```

```text
test: My Game (games/my-game), 2 test files, 1 test scene
ok   scripts/forest/life.test.luau › a seed makes the same forest
FAIL scripts/forest/life.test.luau › a felled tree is gone: scripts/forest/life.test.luau:17: felled
     print: tree 41 at 312.5
ok   tests/orders.test.luau › prices add up
ok   scenes/door.test.escene (48 frames)
3 passed, 1 failed
```

One line per test: `ok` or `FAIL`, the file, `›`, the test's name, and
for a failure where and why. What a failed test printed comes under it
(`--verbose`: for every test). A file that does not load, or registers no
tests, is one failure. Then the counts.

| Option | |
|---|---|
| `--filter TEXT` | only the tests whose `path › name` contains `TEXT` |
| `--frames N` | frames a test scene may play before it fails (600) |
| `--json` | one JSON object: `passed`, `failed`, and `tests`, each with `path`, `name`, `ok`, `error`, `frames`, `output` |
| `--verbose` | what every test printed |

Exit code: **0** every test passed, **1** a test failed or none was found,
**2** a bad command (an unknown option, not a game folder).

## In the editor

**Run > Run Tests** runs them on the saved files and lists one line per
test in Output; a click on a failure opens its line. An AI on the editor
bridge has `test_game` for the same.

While a game plays, **F7** holds it and **F8** moves it one step of
1/60 s; **Shift+F8** (or Run > Step Ten Frames) moves it ten.

## In CI

```bash
ember-editor test games/my-game
```

Test files need nothing else: no display, no GPU. Test scenes are drawn
with wgpu, with no window: no display, but a graphics adapter. On a
Linux runner without one, Mesa's software Vulkan is enough
(`apt-get install mesa-vulkan-drivers`).

Or with nothing drawn at all: `ember-editor test games/my-game --backend
headless` (or `EMBER_BACKEND=headless`) plays the scenes with no window
and no GPU, on any machine. The scripts, the physics and the checks run
the same; only what depends on a drawn picture or on a text's real
width does not (text is measured by fixed widths there).
`--json` gives a machine-readable report to keep as an artifact.

## Tips

- Keep the logic in modules under `scripts/` and test the modules: a
  test file is faster and steadier than a scene.
- A test that needs a seed sets it (`Forest.new(2026)`): the same numbers
  on every run and every machine.
- `check.equal` on tables shows both sides, nested up to two levels:
  compare small tables, or the fields that matter.
- A test that loops forever is stopped after five seconds as a script
  error, and the next test runs.
