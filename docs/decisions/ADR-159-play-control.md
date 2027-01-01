# ADR-159: An AI plays the game

Status: accepted 2027-01-01. Round 1 of 0.6.4 ("AI and developer
together").

## Context

An AI on the MCP bridge can start the game, stop it, take a picture and run
Luau in it. It cannot press a key, hold the game, or move it forward by a
known number of frames, so it cannot check that a jump works.

A developer can already hold the game (F7) and step it (F8). But a step
runs however much time the screen's last frame took: on a 120 Hz screen it
can run no physics step at all.

Test scenes pass or fail on their own, but cannot press anything.

## Decision

### A step is one step

While the game is held, a step is exactly one fixed step (1/60 s): one
`physics_process`, one `process`. Playing the same input from the same
start then does the same thing, on the same machine, as long as the game
draws no random numbers.

### One way to write input

Everything below uses the lines of an `.input` file, which `play` and
`measure_game` already read: `1 hold right 60`, `10 tap jump`,
`20 click 120 80`. Frames count from 1 at the moment the input is sent.

### For the AI: three MCP tools

| Tool | What it does |
|---|---|
| `pause_game` | Holds the game, or lets it go on |
| `play_frames` | Holds it if needed, runs exactly N steps with the given input, and stays held. Returns what the game printed and any script errors |
| `test_game` | Runs the game's tests on the saved files, in a process of its own, and returns each result |

- `play_frames` takes up to 600 steps a call. It runs at game speed, so
  you can watch; `fast: true` runs them as quickly as the editor draws.
- While it runs, your keys and mouse do not reach the game: only the
  input sent does. F7 or Stop interrupts it, and the AI is told.

### For the developer: see and do the same

- Run menu: **Step Ten Frames** (Shift+F8). Shift on the Step button or F8
  does the same.
- While held, the status line shows the frame number.
- While an AI plays, the status line says who and how far
  (`claude is playing: 12/60`), and Output lists what it sent.
- Run menu: **Run Tests**, with one line per test in Output. A failed
  one opens its file at the line.

### For scripts: hands in test scenes

```lua
test.hold("right", 60)
test.tap("jump")        -- also press, release, click(x, y)
```

The input starts at the next frame. A test scene then checks what
happened, and calls `test.pass()` or `test.fail(msg)`.

Editor scripts get no new calls: they run from start to end at once, and a
game needs frames to move.

## Nothing released changes shape

Tools, script calls and menu entries are added. No released public type
gains a field or a variant.

## Not in this round

- Record, replay, rewind, and fixed random numbers: round 3.
- Keeping or rejecting an AI's changes: round 2.
- Gamepad sticks and touch from `test.*` (`.input` lines already do both).

## Done when

- An AI, with only the MCP tools, holds right and jumps in the
  platformer template, and checks where the player ended up.
- The same input twice gives the same positions.
- A test scene presses a button and passes.
- `docs/guides/testing-games.md` and the bridge guide describe it.
