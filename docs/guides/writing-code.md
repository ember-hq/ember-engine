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

## Selecting, and several cursors

Shift with the arrows, a drag or a double click selects. Several cursors type,
delete, move and paste together, as one undo step.

| Do | macOS | Windows and Linux |
| --- | --- | --- |
| Select the word, then add the next place it appears | ⌘D | Ctrl+D |
| Add a cursor where you click, or take it away | ⌥-click | Alt+click |
| Add one on the line above or below | ⌥⌘↑ ⌥⌘↓ | Ctrl+Alt+↑ ↓ |
| Go back to one | Escape | Escape |
| Indent or outdent the selected lines | Tab, ⇧Tab | Tab, Shift+Tab |
| Move by a word | ⌥← ⌥→ | Ctrl+← → |

Paste as many lines as there are cursors and each one gets a line.

## Folding

The arrow beside a line's number folds the function, block or table that
starts there. ⌥⌘`[` (Ctrl+Alt+`[`) folds the one around the cursor, and again
the one around that; ⌥⌘`]` unfolds. Those are the two keys right of P,
whatever your keyboard prints on them.

A fold opens by itself when a search, a problem you click or a breakpoint goes
inside it. Folds stay as they are while the editor is open, unless the
file changes outside it.

## Find and replace in the whole game

Shift+Cmd+F (Ctrl+Shift+F), or **Edit › Find in Project…**, opens Search. It
looks in scripts, shaders, notes, scenes and data files, and in the text you
have not saved yet.

- Results are under their files. Click one to open its line, or use ↑ ↓ and
  Enter.
- **Match case**, **Whole word** and **Regular expression** narrow it. In a
  regular expression, `$1` in the replacement is its first group.
- Type a replacement to see each new text. Clear a box to leave a match or a
  file as it is, then press **Replace**.
- Scenes and data files are listed but never changed: change them in the
  editor.
- Files are saved at once, except a script with unsaved work: it changes on
  screen and stays yours to save.
- **Undo Replace** puts every file back, as long as none changed since.
- In a file just replaced in, or changed since you left a match out, the boxes
  are clear: tick what Replace should still change.

A match lies on one line. Search stops at 2000 matches and skips files over
4 MB; it says so when it does.

An AI has the same with the `find_in_project` and `replace_in_project` MCP
tools, and a script with `editor.find_in_project` and
`editor.replace_in_project`. Asked to replace, they first answer with what
would change, and change it only with `apply`. Your review of an AI's changes
lists it.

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
