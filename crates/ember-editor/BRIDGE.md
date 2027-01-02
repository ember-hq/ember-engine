# The editor bridge: Claude in the editor you have open

The bridge lets Claude Code, or any other MCP client, work in the Ember
editor window you have open. What it changes appears in your window at
once; each change is one step of the editor's undo (Cmd+Z takes it back)
and a line in Output. It is off until you turn it on, and only for that
window.

## Set up once

Tell your MCP client how to start Ember's MCP server, `ember-editor mcp`.
For Claude Code:

```bash
claude mcp add ember -- ember-editor mcp
```

`ember-editor` must be the editor's program: on your `PATH`, or give its
full path (`claude mcp add ember -- /path/to/ember-editor mcp`). When the
bridge is on, Output shows that command with the editor's own path. In
this repository, `cargo build -p ember-editor` makes it in
`target/debug/ember-editor`.

Other clients take the same command in their settings, for example:

```json
{ "mcpServers": { "ember": { "command": "ember-editor", "args": ["mcp"] } } }
```

## Each time

1. Open your game in the editor.
2. Choose **Run > Editor Bridge (MCP)**. A chip appears in the menu bar:
   `● Bridge on · K7QF2-M2XAB-9TZDH-3PW0Q`, the token of this session.
   When a client connects, the chip turns violet and names it.
3. Ask Claude to work on the scene. It finds the editor by itself.

To stop, click the chip or choose the menu item again. Closing the game
or the editor stops it too. A new session gets a new token.

## What a client can do

| Tool | What it does |
|---|---|
| `editor_status` | The game, the open scene, unsaved changes, playing or not, the selection |
| `scene_tree` | The scene's nodes (paths, classes, scripts), with their properties if asked |
| `inspect_node` | One node: properties, script values, groups, connections, children |
| `get_selection`, `select_nodes` | What you have selected; select nodes to show them |
| `run_luau` | Luau with the `editor` table on the open scene: **one undo step per call** |
| `viewport_picture` | A PNG of the viewport: the edit view, or the game while it plays; then `shapes` draws its collision shapes and `camera` (`x`, `y`, `zoom`) looks from elsewhere, for that picture only |
| `read_output` | The last lines of Output |
| `play_game`, `stop_game` | Play (the main scene, or the open one; `held` to start held) and Stop |
| `start_task`, `review_changes` | Name the job, and see what it has changed (below) |
| `check_scripts` | Type check the scripts: file, line, column, severity, message |
| `find_path` | The way between two places or nodes over a `NavMap2D`, or what closes it (`docs/guides/finding-a-way.md`) |
| `find_in_project` | Where a text is in the scripts, shaders, notes, scenes and data |
| `replace_in_project` | What replacing a text would change; with `apply`, changes it; with `undo`, puts it back |
| `set_breakpoints`, `debug_state`, `debug_step`, `debug_eval` | Stop the game at a line and look (below) |
| `save_replay`, `open_replay`, `seek` | Keep a run, replay it, go to a step (below) |
| `pause_game` | Holds the game, or lets it go on |
| `play_frames` | Plays exactly N steps of 1/60 s with the input sent, then holds |
| `test_game` | Runs the game's tests (`docs/guides/testing-games.md`) |
| `game_console` | A line of Luau in the running game, as the Console tab |
| `measure_game` | Times the game with no window, in its own process: frame times, where the CPU's time goes, allocations, draw calls (`docs/guides/performance.md`) |
| `undo`, `redo` | As Cmd+Z and Shift+Cmd+Z |
| `animation_read` | The animations of one `.eanim` file |
| `animation_change` | Makes or removes an animation; adds, moves and removes its keys. Written at once |
| `sound_read` | The sound mix: groups, effects, ducking, clips |
| `sound_change` | Changes `sound.emix`. Written at once |

Nothing is saved unless the client calls `editor.save()` in Luau, or you
save. Selecting is noted in Output but is not an undo step. While the game
plays, editing tools are refused, as the editor's panels are.

## Letting an AI play

A client checks its own work like this: `play_game` with `held`, then
`play_frames` with input, then `game_console` to read where things are:

```json
{ "frames": 40, "input": "1 hold right 30\n5 tap jump" }
```

The input is the lines of an `.input` file, frames counted from 1 at each
call; what is pressed stays down until released. From the same start, the
same input does the same thing on the same machine, unless the game draws
random numbers.

While frames play, your keys do not reach the game. **F7** takes it back,
held; **F5** stops. The client is told which happened.

## Debugging

`set_breakpoints` takes a script and line numbers, or `{ line, condition }`,
and `stop_on_error`. Play the game; when it stops, `editor_status` has
`stopped_at`, `debug_state` the stack with each frame's variables and what the
script keeps on `self`, `debug_eval` runs Luau in a frame, and `debug_step`
goes on. While it is stopped `play_frames` is refused, and `game_console` runs
in the stopped frame. See [the guide](../../docs/guides/debugging.md).

## Replays

Play records every run from its start (up to an hour): its input, random
seed and saves. `save_replay` writes it to the game's `replays/` folder,
`open_replay` runs one again on the game as it is now, and `seek` holds
it at a physics step, back or forward. `differs_at_seconds` says when a
replay first went another way than recorded, so "is the bug fixed?" is
one call. Typed text is not recorded.

The same in the editor: hold the game (F7), drag the time bar, **Play
From Here**, **Run > Save Replay** and **Open Replay…**. A replay is exact
on the same machine and engine version; a script that reads the
computer's clock or depends on the order of `pairs` can differ.

## Keeping or rejecting what a client changed

At a client's first change (or its `start_task`), the editor copies the
game folder into its own config folder, with the open scene as it is on
screen. A chip in the top bar then reads **claude: 3 changes**; it (or
**Run > Review AI Changes**) opens the list: files added, changed and
removed, changed lines, changed nodes.

- **Keep** accepts them.
- **Reject All**, or **Reject** on one file, puts the copy back. **Restore**
  undoes that until the next task starts.
- A file you saved during the task too is marked, and **Reject All** leaves
  it. Only saves made in the editor are seen: a file you edit in another
  program is put back with the rest.

No tool keeps or rejects. A client reads its changes with
`review_changes` (or `editor.changes()`), and hears your answer in a later
reply. Files it writes with its own tools are compared too, if written
after the task began, so it should call `start_task` first. The task does
not outlive the editor: closing it keeps the changes.

## Safety

- **Off by default**, and on for one editor window and one game.
- **This machine only.** It listens on `127.0.0.1`, on a port the system
  picks. A connection from elsewhere is dropped.
- **A token per session.** 100 random bits, shown on the chip and in
  Output. `ember-editor mcp` reads it from a session file in the editor's
  config folder (`bridge/<pid>.json`, readable by you only), so you do not
  paste it. Five connections with a wrong token turn the bridge off.
- **No shell, no files.** The bridge reaches no shell (the Shell tab is not
  reachable), no file outside the game folder, and runs no script that a
  scene or project file names: only the Luau the client sends, in the same
  sandbox as the editor's console (no `os`, `io`, `require`, network).
  Play runs the game's own scripts, as the Play button does, and so does
  `test_game` and `measure_game`, each in a process of its own: the editor's own program, with
  no window, playing the game folder as saved (an input script it is given
  must be a file of that folder).
- **Seen and undone.** While a client is connected the chip says so. Every
  change is an undo step and a line in Output.
- The editor never asks for, stores or logs a password.

Any program running as you can read the session file. Such a program can
already change your game's files, so the bridge gives it nothing more; the
token keeps out other users of the machine and web pages.

## By hand

If the client cannot read the session file (another user, a container),
give it the port and token from the chip and Output:

```bash
EMBER_BRIDGE_PORT=52817 EMBER_BRIDGE_TOKEN=K7QF2-M2XAB-9TZDH-3PW0Q ember-editor mcp
```

With several editors open with the bridge on, `ember-editor mcp` takes the
one whose game folder holds its current folder, else the newest.
`EMBER_EDITOR_HOME` moves the editor's config folder, and the session
files with it.

## Protocol

`ember-editor mcp` speaks MCP over stdio, one JSON-RPC message a line:
the current revision `2026-07-28` (`server/discover`, the version in each
request's `_meta`) and the `initialize` revisions `2025-11-25`,
`2025-06-18`, `2025-03-26` and `2024-11-05`. It connects to the editor on
the first tool call, and again after the editor restarts. The design is
ADR-103.
