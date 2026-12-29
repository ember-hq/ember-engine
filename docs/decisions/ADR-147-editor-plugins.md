# ADR-147: A plugin's editor scripts add commands, panels and sections

Status: proposed 2026-12-29 (stage 2 of the plugins, ADR-144).
Move this page to the design notes' decisions page when it is accepted.

## Context

ADR-144 left a plugin's `editor/` folder for scripts that run in the
editor. The editor already has a script API, the `editor` table
(ADR-091), used by `ember-editor run`, the Console and the bridge. What
was missing is a way for a plugin to offer what it does: something to
click, something to set, something beside the node it is about.

## Decision

### One file, which only registers

`plugins/<id>/editor/main.luau` runs when the editor opens a game with
the plugin on, and again when one of its files, `plugins.ron` or a
setting changes. It can add:

- `editor.command({ title, run })`: an item of the **Plugins** menu;
- `editor.panel({ title, draw })`: a panel on the right dock's
  **Plugins** page;
- `editor.inspector({ class, title?, draw })`: a section of the
  inspector for nodes of a class.

What a script may do depends on why it runs:

| Runs | adds the above | reads the scene | changes it |
|---|---|---|---|
| the file, as it loads | yes | no | no |
| a `draw` function | no | yes | no |
| a command, or a row somebody used | no | yes | yes |

Opening a game therefore changes nothing in it, whatever its plugins
hold, and a panel cannot change the scene by being looked at. The
sandbox is an editor script's: no files, no system, no network.

### A click is one undo step

`editor.*` calls are one step each in the Console. A command that adds
thirty nodes would take thirty undos, so everything one click does is
one step. If the script fails, the step is undone whole and the error,
with its line, goes to the Output.

### `draw` describes rows, the editor shows them

`draw(ui)` calls `ui.number("Count", count, function(n) … end)` and the
like: labels, headings, buttons, switches, numbers, texts, choices and
colours. The editor shows them with the inspector's own rows, so a
plugin's fields scrub, pick colours and follow the theme as the others
do, and a plugin has no layout to get wrong. `draw` runs again when the
scene, the selection or the plugin's own values may have changed. The
same rows with other values keep their widgets, so a field keeps the
keyboard.

A plugin that needs a canvas of its own is not served by this. Nothing
asked for one yet.

### One VM for each plugin

A plugin cannot read or break another's scripts, and one that does not
load leaves the others working. `require` loads the plugin's own files
only. A load may take 2 s, a `draw` 250 ms and a click 10 s, after which
the script is stopped.

### Also in the script API

`editor.selection()` and `editor.select(nodes)` read and set the
selection, everywhere the `editor` table is.

`ember-editor check` loads each editor script, so a mistake is told
without the window.

## Not done, and why

- **Shortcuts for commands.** They would need a way to see and settle
  two plugins that want the same key.
- **Values kept between sessions.** A panel's values are the script's
  variables and start again with the editor. What should last is a
  setting of the plugin.
- **Reaching a running game.** While a game plays, plugins wait.
