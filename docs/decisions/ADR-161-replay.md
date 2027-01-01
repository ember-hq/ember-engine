# ADR-161: Record a run, replay it, rewind

Status: accepted 2027-01-01. Round 3 of 0.6.4 ("AI and developer
together").

## Context

A bug that shows once in a run is hard to show again, for a developer and
for an AI. Since ADR-159 the same input gives the same run, but nothing
keeps the input of a run you just played.

## Decision

### What a recording holds

A `.ereplay` text file:

- the engine version and the scene;
- the random seed (Play now picks one and keeps it);
- the game's saves as they were at the start;
- each frame's time and input changes;
- once a second, a short fingerprint of where every node is.

A recording is the input, not a film: replaying it runs the game again. So
it is small, and it runs on the code as it is now. That answers "is the bug
fixed?", and the fingerprints say at which second the run first differed.

### In the editor

- Play always records the run from its start, up to an hour. Nothing is
  written until you ask. (A replay runs the game from the start, so it
  cannot keep only the last minutes.)
- While held, a **time bar** under the game: drag back to rewind, drag
  forward to replay, **Play From Here** to take over with your own keys.
- **Run > Save Replay** and **Open Replay**. Saves go to `replays/` in the
  game.
- A replay uses its own copy of the saves: your real ones are not touched.

Rewinding starts the run again and plays it quickly up to the moment you
chose, without drawing. A minute of a small game takes about a second; a
heavy one takes longer.

### In a shipped game

Off unless the game asks:

```lua
replay.record()              -- in the first scene's ready
replay.save("stuck-in-wall") -- a file on desktop, a download on the web
```

A tester sends the file; you open it in the editor. Typed text is not
recorded.

### For the AI and for tests

| | |
|---|---|
| `save_replay`, `open_replay` | MCP tools |
| `seek` | Moves a held replay to a step, so the AI can look there |
| `test.replay(file)` | A test scene plays a recording, then checks: a bug becomes a test |

## Limits, said wherever replays are offered

- Exact on the same machine and engine version only. Elsewhere it may
  drift, and the editor says when.
- A script that depends on the order of `pairs` over objects, or on the
  computer's clock, will differ.
- Editing a script or scene while recording ends the recording there.

## Nothing released changes shape

The time bar is a strip of its own and recording is asked for from a
script, so no released public type gains a field or a variant.

## Not in this round

- Jumping straight to a moment without replaying up to it (that needs the
  whole game's state copied).
- Sending reports over the network: you get a file.
- The same result on every machine: 0.6.9.

## Done when

- A run of the platformer, saved and reopened, ends with every node where
  it was.
- Rewinding ten seconds and replaying gives the same positions.
- A game in the browser saves a file that the editor replays.
- A recording becomes a passing test scene.
- The bridge and testing guides describe it.
