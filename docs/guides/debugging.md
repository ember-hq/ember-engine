# Debugging

Stop a game at a line of its scripts and look.

## In the editor

- Click a line's number in the Script view: a red dot is a breakpoint.
- Play. When the game gets there it stops, the script comes to the front with
  the line lit, and a panel says why, with the call stack, the variables and
  your watches.
- **F5** goes on, **F10** steps over, **F11** into, **⇧F11** out. **⇧F5** or
  Stop ends the game.
- Click a caller in the stack to look from there. A `+` opens a table, or what
  a script keeps on `self`.
- While stopped, the Console runs in the stopped frame.
- "Stop on errors", in the panel, also stops where an error is raised, one
  that `pcall` catches included.

The same breakpoints stop a game played in a window, and a replay as it plays.
Seeking in a replay runs past them.

While stopped, the picture is the last one drawn, sound is held, and the time
limit on scripts does not count the wait. The live inspector keeps what it
showed: ask for `self.position` in a watch. Changing a local changes nothing.

## For an AI

`set_breakpoints` (with conditions, and `stop_on_error`), then `play_game`;
`debug_state`, `debug_eval` and `debug_step`. Editor scripts have
`editor.breakpoints(path, lines)`.

## In another editor

`ember-editor debug-adapter <game folder>` speaks the Debug Adapter Protocol
on its standard input and output. It wants `ember-player` beside it (or in
`EMBER_PLAYER_DIR`).

- **VS Code:** the extension in [`editors/vscode`](../../editors/vscode).
- **Zed, Neovim, Helix:** register the command above as a debug adapter, and
  give `launch` the fields `game` and, if not the main one, `scene`.

The adapter is tested against a real game. It has not yet been tried inside
any of these editors.

## On another computer

```bash
ember-player my-game --debug 0.0.0.0:7777
```

It prints a token and waits. Attach with `address` and `token` (and `game`,
your copy of the folder). Whoever has the token can run code in the game, and
the connection is not encrypted: use it on a network you trust.

## Not here

Web and phone builds cannot be stopped.
