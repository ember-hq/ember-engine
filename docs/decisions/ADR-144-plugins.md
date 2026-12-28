# ADR-144: Plugins are folders of Luau, scenes and assets

Status: proposed 2026-12-28 (engine v0.4.x; stage 1 of three).
Move this page to the design notes' decisions page when it is accepted.

## Context

Games made with Ember share things by copying them. The dev menu on F1
(numbers, freeze, frame step) was written for one game and copied into
the next, and each copy has drifted from the others since. A pause
screen, a set of easing helpers or a touch layout would go the same
way. There is nowhere to put "a piece more than one game uses", no way
to see which pieces a game has, and no way to keep a tool for the
people making a game out of what its players download.

Two things were asked for: a plugin system for the engine, and plugins
that are managed from the editor.

## Decision

### A plugin is a folder, not compiled code

A plugin is a folder of Luau scripts, scenes, shaders and assets with
one file, `plugin.ron`, that says what it is. A game keeps its plugins
under `plugins/<id>/`; the id is the folder's name (lowercase letters,
digits, `-`).

| | folders of Luau and scenes (chosen) | compiled Rust loaded at run time | WebAssembly modules |
|---|---|---|---|
| Works in the web player | yes, as the game's own files do | no | a second runtime to ship and bind |
| Works in a game made only in the editor | yes | no: the player would be rebuilt per game | yes |
| Safe to add from someone else | as safe as a game's script: the same sandbox | runs with the user's rights | sandboxed, with an API to design and keep |
| Can add a node class or a renderer | no | yes | no |
| Cost | small | a stable Rust ABI the engine does not have | a large new surface |

What a Luau plugin cannot do, a new node class or a backend, is what
the engine's crates are for, and a game written in Rust already adds
its own classes through the `ClassDB`. Everything games have copied
between them so far is scripts and scenes.

The files of a plugin are named from the game's folder
(`plugins/dev-tool/menu.escene`), like every other file of the game, so
nothing in scenes, scripts or the asset server had to learn a second
kind of path, and a plugin is identical in every game that has it.

### Two files

`plugins/<id>/plugin.ron` is the plugin's, and travels with it:

- `name`, `version`, `description`;
- `needs`: the oldest engine it runs on; a game on an older one cannot
  turn it on;
- `ships: false`: for making the game, never in a build;
- `autoload`: a scene built when the game starts and kept through scene
  changes (a persistent node, ADR-059);
- `nodes`: scenes offered in the editor's Add Node;
- `settings`: values a game may set, each typed by its default, a number
  with `min` and `max`, a text with `choices`.

`plugins.ron`, beside `game.eproject`, is the game's, and the editor
writes it: which plugins are on, and the settings the game changed. A
plugin it does not name is off. A setting at its default is not
written, so a plugin's new default reaches the games that never chose.

### What a running game gets

- `require("plugins/<id>/…")` loads a file of a plugin that is on. One
  that is off is refused with a message that says to turn it on; a
  plugin's `editor/` folder is refused always.
- `plugins.enabled(id)`, `plugins.settings(id)` (read-only; `nil` when
  off) and `plugins.list()`.
- Each plugin's `autoload` scene, built after the main scene and kept.

The player reads both files through the same source it reads the game
from, so plugins work on the web without listing a folder. A plugin
that `plugins.ron` turns on and that is not there is off, with a
warning on a dev run: a game must still start when a folder is missing.
A file that does not parse, or a plugin that needs a newer engine, stops
the game with the file's name: that is a mistake to fix, not to hide.

### What a build takes

`shipped_files`, which the desktop export, the web build and
`ember-player --index` all use, leaves out the plugins that are off,
those with `ships: false`, and every plugin's `editor/` and `tests/`
folders. In the exported game a plugin that does not ship is simply
off, so `plugins.enabled("dev-tool")` is the one test a game needs.

### The editor manages them

**File › Plugins…** is a dialog with two pages.

- *In this game*: every folder under `plugins/`, with a switch, the
  plugin's settings while it is on, Update when a library has a newer
  version, and Remove.
- *Library*: the plugins found in the **library folders**, with Add,
  and the folders themselves. A library folder is a folder of plugin
  folders; the list is the editor's setting, not the game's.

Add **copies** the plugin into the game. A game is then whole by
itself: it runs, is shared and is exported without the library. The
price is that an update is a step somebody takes; the dialog shows when
one is there. An update replaces the game's copy whole and keeps the
game's settings. Every copy that is replaced or removed goes to the
trash, as a file deleted in the Project tab does.

Changes apply when made, as in Editor Settings; there is no Save, since
adding and removing are file copies that a Cancel could not take back.

`ember-editor plugins` does the same with no window (list, add, remove,
on, off, set), and `ember-editor check` reads the plugins that are on
and reports what is wrong with them. Play, render and the game tests in
the editor start plugins as the player does.

Add Node lists the `nodes` of the plugins that are on, each plugin a
group; adding one places an instance of its scene (ADR-060).

## Not done, and why

- **A plugin's own uid registry.** Asset uids are given per game, from
  a file's path and content, the first time the game loads it, and
  scenes name files by path. A plugin's files get their uids in each
  game like any other file.
- **A `scripts/` folder inside a plugin.** `require` takes any file of
  the plugin by its path. A plugin lays its folder out as it likes.
- **Adding from a zip.** Nothing in the engine reads zip files, and a
  folder does the same job on one machine. It belongs with sharing,
  below.
- **Classes in Add Node.** A Luau plugin has no classes; what it offers
  is scenes, which is what `nodes` lists.

## Later

- **Stage 2, editor plugins.** Scripts in a plugin's `editor/` folder
  that add panels, commands and inspectors to the editor, on the
  editor's script API. The folder is already reserved and
  already left out of builds.
- **Stage 3, sharing.** Add from a git address, a lock file with the
  version each game took, and updates that say what changed.

## Consequences

- The dev menu becomes the first plugin: one copy, with the pages each
  game adds to it, instead of one fork per game.
- `plugins/` and `plugins.ron` are two more names a game's folder may
  hold. A game without them behaves exactly as before.
- A game can only use plugins on an engine that has them, so the games
  in the workspace take the dev-menu plugin when they move to that
  release.
