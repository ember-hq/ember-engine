# Writing code

The editor checks your scripts as you write them, with Luau's own checker,
told the engine's API and your game's node classes.

## In the Script view

- A mistake is underlined and listed under the code: red for what would break
  the game, amber for the rest.
- Typing a name or a `.` opens a list. ↑ and ↓ pick, Tab or Enter takes the
  name, Escape closes.
- Inside a call, its signature and what it does show by the caret.
- Resting the pointer on a name shows its type.

## How strict it is

By default only what would break is an error: a function the engine does not
have, an unknown name, a number where a string goes. Your own tables may grow
fields as they go.

Put `--!strict` on a script's first line, or `{ "languageMode": "strict" }` in
a `.luaurc` in the game's folder, to have every type error.

A node a script holds (`self`, what `tree.find` returns) has no type of its
own, so nothing on it is checked.

## From the command line and for an AI

- `ember-editor check` fails on a script's errors.
- The `check_scripts` MCP tool and `editor.check(path?)` give every problem
  with its file and line.

## In another editor

`ember-editor types <game>` writes `ember.d.luau`, the declarations, and a
`.luaurc`. For luau-lsp, add the file to `luau-lsp.types.definitionFiles`.
Run it again after an engine update or a new node class. Exports leave the
file out.

## Your own modules in Help

Comments that start with `---` show in Help, on a page for each script:

```luau
--- Numbers the whole game uses.

local M = {}

--- Twice `n`.
function M.double(n: number)
  return n * 2
end

return M
```
