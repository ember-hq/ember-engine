# ADR-163: Debugging game scripts

Status: accepted 2027-01-01. Round 5 of 0.6.4 ("AI and developer
together").

## Context

To see what a script does, a developer or an AI adds `print` and plays
again. There is no way to stop at a line and look.

Luau has breakpoints, single steps and locals in its VM (`lua_breakpoint`,
`lua_singlestep`, `lua_getlocal`). `mlua-sys` has those calls; `mlua` does
not wrap them.

The hard part is where to stop. Play runs the game inside the editor, on
the editor's own thread. A script halted at a line would halt the editor
with it. Luau can suspend a coroutine instead, but not through the Rust
calls between one script and the next (a signal emitted inside a handler).

## Decision

### One hook, two ways to wait

`ember-script` gets a debugger hook: at a breakpoint or a step it calls a
function with the place, and goes on when that function returns. What
waiting means is up to the host.

- **Play in the editor:** each game frame runs on its own stack
  (`corosensei`, MIT or Apache, a new dependency of the editor). Stopping
  switches back to the editor's stack. The game's whole stack stays as it
  was, whatever called what, and the editor goes on drawing. Same thread,
  so nothing has to become thread-safe.
- **A game in its own process** (play in a window, another computer): the
  game simply blocks, and answers the debugger over its pipe or a socket.

The first step is a trial of the editor's case on macOS, with a stop inside
a signal handler called from a script. The frame borrows the editor's
renderer, which the editor needs while the game is stopped, so the game
gets it through a wrapper that only reaches it while the game runs. If the
trial is not sound, Play runs the game as its own process whenever a
breakpoint is set, and the picture is in a separate window.

### What you get

| | Developer | AI (MCP) |
|---|---|---|
| Breakpoints, with an optional condition | click a line's number | `set_breakpoints` |
| Where it stopped | the line, and a Debug tab: the call stack, locals, upvalues, `self` | `debug_state` |
| Moving | continue, step over, into, out (F5, F10, F11, ⇧F11) | `debug_step` |
| Asking | watches, and the console in the stopped frame | `debug_eval` |
| Errors | "Stop on errors" | same, a flag of `set_breakpoints` |

Editor scripts set them with `editor.breakpoints(path, lines)`.

It works on replays too: open a bug report, set a breakpoint, play to it.

### Other editors and other computers

- `ember-editor debug-adapter <game>` speaks the Debug Adapter Protocol.
  Zed, Neovim and Helix take it as it is. VS Code needs a small extension,
  which goes in `editors/vscode` (publishing it is a separate decision).
- `ember-player --debug <address>` waits for a debugger on another
  computer. It asks for a token, printed at start, because a debugger can
  run code in the game. Nothing listens without that flag.

### While the game is stopped

- The picture is the last frame drawn, and sound is paused.
- The time limit on scripts does not count the wait.
- The live inspector keeps what it showed before the stop: the scene is in
  the middle of a frame. Ask for `self.position` in the console instead.
- Saved script changes load after you continue.
- Moving the time bar ignores breakpoints until it arrives.

## Nothing released changes shape

The hook, the frame's stack and the Debug tab are new. A game built without
a debugger attached runs as before, with no hook installed.

## Not in this round

- **Web and phones.** A page cannot stop in the middle of its script and
  wait. The browser's own tools do not see Luau.
- Changing a local's value.
- Stepping into a script's own coroutines.
- Comfort (project find and replace, folding, several cursors): round 6.

## Order of work

1. The trial.
2. Breakpoints, stepping and the Debug tab in Play.
3. MCP tools and editor scripts.
4. Play in a window, then another computer.
5. The debug adapter and the VS Code extension.

## Done when

- A breakpoint in a signal handler stops Play, the editor still answers,
  and stepping reaches the next line and returns to the caller.
- The stack and locals are right in a module loaded with `require`.
- An AI finds a wrong value with the MCP tools alone.
- The same breakpoint stops a game in a window, and one driven by the
  debug adapter.
- With no breakpoint, frame times are as before.

## What building it found

- The trial held. A run takes ownership of the game and hands it back, so
  nothing of a stopped game can be touched; only the renderer is lent, and
  every question goes back into the script's own stack.
- Steps use breakpoints on every line, not `lua_singlestep`, which only takes
  hold in functions entered after it is set.
- A debugged game compiles with no optimisation, or constants are folded away
  and cannot be stopped on or shown. No difference was measurable.
- The Debug view is a panel over the inspector while stopped, not a tab: the
  dock's tab list is a public type, closed in a patch release.
- Attaching to another computer is done through the debug adapter; the editor
  window has no screen for it.
- A stop in `ready` of a replay, or in a console line, does not happen.

## Limits to know

- "Stop on errors" also stops on an error a script catches with `pcall`.
- A breakpoint on a line with no code moves to the next one that has some.
- Windows and Linux are first built and run in the release CI.
