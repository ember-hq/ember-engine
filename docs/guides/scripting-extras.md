# Scripting extras: raw keys, nodes from code, real time, the platform

Small Luau tools the v0.5 demo game asked for (ADR-128). Each is a
function of an engine table; `crates/ember-script/API.md` lists them all.

## Keys and buttons by name

A game's controls belong in actions (`input.pressed("jump")`): players
can rebind them, and one action covers keys, pads and touch. For dev
keys, debug menus and tools, ask for a key by its name:

```lua
if input.key_pressed("F3") then self.debug = not self.debug end
if input.key_down("LeftShift") and input.key_pressed("1") then ... end
if input.button_pressed("Start") then pause() end
if input.mouse_pressed("right") then cancel() end
```

Key names are those of the action map: `A` to `Z` (any case), `0` to
`9`, `F1` to `F12`, `Space`, `Enter`, `Escape`, `Tab`, `Backspace`,
`Left`, `Right`, `Up`, `Down`, `LeftShift`, `LeftControl`… A wrong name
is an error that says so. Pad buttons: `South`, `East`, `West`,
`North`, `LeftBumper`, `RightBumper`, `LeftTrigger`, `RightTrigger`,
`Select`, `Start`, `LeftThumb`, `RightThumb`, `DPadUp`, `DPadDown`,
`DPadLeft`, `DPadRight`. Mouse: `left` (the default), `right`,
`middle`.

`input.typed()` is the text typed this frame as the keyboard's layout
made it (`é`, `?`), without Backspace or Enter: `""` when nothing was
typed. A focused `TextInput` takes it on its own; `tree.focus(field)`
focuses one from a script (the next frame), `tree.focus(nil)` drops the
focus.

## Actions for one scene

A scene may bring its own actions: put `<scene>.actions.ron` beside it
(`scenes/workshop.actions.ron` for `scenes/workshop.escene`), in the
format of the project's `actions.ron`. While that scene runs, its
actions are laid over the project's: one with the same name replaces
the project's, a new one is added. The next scene without a file gets
the project's map back.

## Rumble

`input.rumble(strength, ms)` shakes the gamepads: `strength` from 0 to
1 (0.5), for `ms` milliseconds (120, at most 5000), sent after the
frame. It works natively on Linux and Windows and in Chromium browsers;
elsewhere it does nothing, so call it freely. A phone shakes with
`app.vibrate(ms)`.

## Nodes without a scene file

```lua
local chip = tree.new("Sprite", {
  texture = "art/chip.png",
  position = vec2(12, -4),
  name = "Chip",
  script = "scripts/chip.luau",
}, self)
```

`tree.new(class, props?, parent?)` makes a node of any registered class
(the built-ins and the game's own). Every property is checked as
`node.key = value` would be: a misspelt name or a wrong type is an
error naming it. Without a parent the node waits (not drawn, not run)
until `parent:add_child(node)`; `add_child` also moves a node from
elsewhere in the tree. New nodes are readied at the end of the pass.
For many nodes of one kind, a scene and `tree.spawn` stay the better
tool: the editor shows them.

## Real time

`tree.set_time_scale(0)` freezes the game for a hit-stop, and every
`dt` is 0 meanwhile. `time.real_delta()` is the step's real seconds, the
scale aside, and `time.real_now()` the real seconds the tree has run:
use them for the hit-stop's own timer, for UI that keeps moving, for
input timing. Rust nodes read `ctx.real_delta()`.

## The platform

`app.platform()` is `"web"` (any browser, a phone's too), `"macos"`,
`"windows"`, `"linux"`, `"ios"` or `"android"`. `app.is_touch()` is
true on a phone, in a browser on a touch device, once a finger has been
seen, or when the project's mouse plays a finger (`mouse_touch`): show
touch hints then, key hints otherwise.

## Files, bits and hashes

`assets.exists(path)` says whether the game has a file (`"art/hero.png"`)
without loading it: optional art, a level that may not exist yet.

The sandbox opens Luau's `bit32`, `buffer`, `utf8` and `coroutine`
libraries (for code that waits, [`task`](tasks.md) is easier). And
`procgen.hash(seed, stream, x, y?)` takes text as well as whole numbers
(`procgen.hash(seed, "loot", "chest:12:3")`), the same on every
platform.

## Testing them

`ember-editor test <game folder>` runs the game's `*.test.luau` files
and `*.test.escene` scenes: see `testing-games.md`.
