# Plugins

A **plugin** is a folder of Luau scripts, scenes, shaders and assets that
more than one game can use: a dev menu, a pause screen, a set of
helpers. A game keeps its plugins in its own `plugins/` folder and
turns each one on or off. Nothing is compiled, so a plugin works the
same on the desktop and on the web, and you can open and read every
file of it.

```text
my-game/
  game.eproject
  plugins.ron              which plugins are on, and what the game set on them
  plugins/
    dev-tool/
      plugin.ron           what the plugin is
      menu.escene
      menu.luau
      editor/              never in a build
      tests/               never in a build
```

A plugin's **id** is its folder's name: lowercase letters, digits and
`-`. Its files are named from the game's folder like any other file
(`plugins/dev-tool/menu.escene`), so a plugin is the same in every game
it is copied into.

## In the editor

**File › Plugins…** opens the Plugins dialog.

- **In this game** lists the folders under `plugins/`. The switch turns
  a plugin on or off. While it is on, its settings show under it and
  each change is written at once; what you type in a field is kept when
  you press Return or do anything else but Escape. **Update** takes a
  newer version from your library. **Remove** takes the plugin out of
  the game. Neither is done while one of the plugin's scenes is the
  open scene.
- **Library** lists the plugins your library folders hold. **Add**
  copies one into the game and turns it on. A plugin that needs a newer
  Ember is listed, with the version it needs, and cannot be added.

A **library folder** is any folder that holds plugin folders. Add one
at the bottom of the Library page. The list is kept in your editor
settings (`"plugins": {"libraries": […]}` in `settings.json`), not in
a game, so every game you open finds the same library.

Adding **copies**. The game then has its own copy and does not need the
library to run, to be shared or to be exported. An update replaces the
game's copy whole, once the new one is copied; the copy it replaces
goes to the trash, and so does a plugin you remove. What the game set
on the plugin, and whether it is on, is kept.

A plugin that is on can offer scenes as nodes: they show in **Add
Node**, under the plugin's name, and adding one places an instance of
that scene.

## From the command line

```sh
ember-editor plugins my-game                      # list
ember-editor plugins my-game add dev-tool         # from a library, by id
ember-editor plugins my-game add ~/kits/dev-tool  # from a folder
ember-editor plugins my-game off dev-tool
ember-editor plugins my-game set dev-tool key f2
ember-editor plugins my-game remove dev-tool
```

`--library <folder>` names a library for one command, `--json` lists as
JSON. `ember-editor check` reads the plugins that are on, and says when
`plugins.ron` turns on a plugin that is not there, when a `plugin.ron`
does not read, and when a scene it names is missing.

## In a script

```lua
local menu = require("plugins/dev-tool/menu")   -- a plugin that is on

if plugins.enabled("dev-tool") then
    local s = plugins.settings("dev-tool")
    print(s.key)                                 -- the game's value, or the default
end

for _, p in plugins.list() do
    print(p.id, p.name, p.version)
end
```

`require` loads a file of a plugin that is on, by its path from the
game's folder. A plugin that is off cannot be required: the error says
to turn it on. `plugins.settings(id)` is `nil` for a plugin that is off,
so a game can use a plugin only when it is there.

## Writing a plugin

Make a folder with a `plugin.ron`:

```ron
(
    name: "Dev Tool",
    version: "1.0.0",
    description: "A menu on F1 with the game's numbers",
    needs: "0.4",              // the oldest Ember it runs on
    ships: false,              // for making the game: no export takes it
    autoload: "menu.escene",   // built when the game starts, kept through scene changes
    nodes: [                   // for a plugin that ships: see below
        (name: "Dev Marker", scene: "marker.escene", description: "A dot with a label"),
    ],
    settings: [
        (name: "key", default: "f1", description: "The key that opens the menu"),
        (name: "speed", default: 1.0, min: 0.25, max: 8.0),
        (name: "corner", default: "top", choices: ["top", "bottom"]),
        (name: "sounds", default: true),
    ],
)
```

Only `name` is needed. Paths (`autoload`, a node's `scene`) are from the
plugin's own folder. A field the file does not know (`ship:` for
`ships:`) is an error that names it, not a silent default.

| Field | |
|---|---|
| `version` | `1.2` or `1.2.3`. The Library offers an update when its copy is newer. |
| `needs` | A game on an older Ember cannot turn the plugin on, and says which version it needs. |
| `ships` | `false` keeps the plugin out of every export, and `plugins.enabled` is then `false` in the exported game. |
| `autoload` | A scene built once when the game starts and kept while scenes change, like a persistent node. Its root's name must not be one the game already keeps. |
| `nodes` | Scenes offered in Add Node. Placing one in a scene of the game makes that scene need the plugin: `check` says so when the plugin is off or has `ships: false`, since a build would not have the scene. |
| `settings` | Values the game may set. The kind is the default's: `true`, a whole number, a number, a text. `min` and `max` bound a number; `choices` lists the only texts allowed. |

Inside the plugin, name your own files by their full path
(`require("plugins/dev-tool/menu")`, `tree.change_scene("plugins/dev-tool/menu.escene")`).

Two folders never reach a build: `editor/` and `tests/`. `tests/` is for
the plugin's own tests. `editor/` is for scripts that run inside the
editor (below); a game cannot `require` them.
`autoload` and `nodes` cannot name a scene in either.

## Adding to the editor

`editor/main.luau` runs when the editor opens a game with the plugin on.
It adds commands, panels and inspector sections:

```lua
local count = 12

editor.command({ title = "Scatter Here", run = function()
    local parent = editor.selection()[1] or "."
    for i = 1, count do
        editor.add("Shape2D", {
            parent = parent,
            position = vec2(math.random(-180, 180), math.random(-90, 90)),
        })
    end
end })

editor.panel({ title = "Scatter", draw = function(ui)
    ui.number("Count", count, function(n) count = n end, { min = 1, max = 60, whole = true })
    ui.label("Under " .. (editor.selection()[1] or "the root"))
end })

editor.inspector({ class = "Shape2D", title = "Scatter", draw = function(ui, node)
    ui.button("Back to the middle", function()
        editor.set(node, "position", vec2(0, 0))
    end)
end })
```

- A **command** is an item of the **Plugins** menu, which shows when a
  plugin has one.
- A **panel** is on the right dock's **Plugins** tab, which shows when a
  plugin has one.
- An **inspector section** shows under the properties of a node of its
  `class` (`"*"` for every node).

`draw` says which rows to show, and runs again when the scene or the
selection changes: `ui.label`, `ui.heading`, `ui.button`, `ui.toggle`,
`ui.number`, `ui.text`, `ui.choice` and `ui.color`. The function you give
a row is called with the new value.

Everything one click does is **one undo step**, and is undone whole if
the script fails; the error is in the Output. While the file loads it
can only add these three, and a `draw` function can read the scene but
not change it, so opening a game never changes it.

`editor.settings()` has the plugin's settings and `require` loads the
plugin's own files. `print` writes in the Output. Saving a script loads
it again. The whole `editor` table is in the script API reference.

Turn on only plugins you would let edit your game: a command can change
and save its scenes. It cannot touch other files, the network or your
computer.

## What a build takes

An export, the web build and `ember-player --index` take the same files:

- plugins that are **on** and **ship**, without their `editor/` and
  `tests/` folders;
- not the plugins that are off, and not those with `ships: false`.

So a dev menu can stay in the game's folder, on, for everyone who makes
the game, and never be in what players download.

`require` is refused for a plugin that is off, so a script cannot lean
on one by accident. A scene of the game that instances a scene of such
a plugin, or gives a node one of its scripts, would be broken in the
build: `ember-editor check` reports it. A plugin's own scenes and the
game's test scenes (`*.test.escene`) may.

## Good to know

- `plugins.ron` is the editor's to write. It is small and readable, and
  a change by hand is fine: a plugin it does not name is off.
- A plugin `plugins.ron` turns on but whose folder is missing is off,
  with a warning when you play from the editor; the game still starts.
  The Plugins dialog lists it, to turn it off or remove its line.
- A plugin that is on and whose `plugin.ron` does not read stops the
  game with the file named. It can always be turned off.
- A plugin's files are part of the game: commit `plugins/` and
  `plugins.ron` with it.
- Today a plugin is added from a folder. Adding from a git address and
  pinning versions in a lock file is planned.
