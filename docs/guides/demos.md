# Demos: scripted tours of the editor

A demo is a short Luau script that plays the Ember editor by itself, on
its real UI: a pointer glides to each button and clicks it, fields fill
one character at a time, shortcuts show as key chips (`⌘ S`), and
captions say what is going on. It is the same editor a person uses: the
demo's clicks and keys go through the editor's input path, so what you
see is what a person would get.

Use it to show what Ember does (a trailer, a release video, a talk), to
teach a feature, or to check that a whole flow still works: the same
script plays in tests, with no window and at full speed.

The engine ships one: [`demos/first-scene.luau`](../../demos/first-scene.luau),
about 40 seconds. It opens a scene, adds a Sprite from the Add Node
dialog, names it, moves it by typing and by dragging, picks a value in a
dropdown, runs Luau in the Console and saves.

## Play one

From the `ember-engine` folder:

```sh
make demo                                     # the sample demo, in a window
make demo DEMO=demos/my-tour.luau GAME=~/my-game
make demo DEMO=demos/my-tour.luau GAME=       # no game: starts on the start screen
make demo ARGS="--speed 1.5 --theme light"
```

Or with the editor itself:

```sh
ember-editor demo <script.luau> [<game folder>] [--speed X] [--theme dark|light]
                  [--work <folder>] [--record <folder>] [--check]
```

In the editor, **Help** lists the built-in demos: each opens in a new
window, on a fresh copy of the sample game, and leaves your window as it
is.

While a demo plays:

| Key | Does |
| --- | --- |
| Space | Pauses and resumes |
| Escape | Stops the demo |
| `+` and `-` | Faster and slower |

The pointer and keyboard are the demo's while it plays. When it ends, a
caption says so and the editor is yours: the game it made is a normal
game you can keep working on. If a step fails, the caption shows the
error until you click or press a key.

### The game it plays on

The demo never changes a game you have. It works in a **work folder**: a
new folder in the system's temp folder, or the one `--work` names (empty
or new). The game given on the command line is copied there first, and
New Game creates its games there. The editor's settings and recent list
for the run live there too, so a demo starts the same on every machine
and leaves your own settings alone.

### Record a video

```sh
make demo-record                              # target/demo/first-scene.mp4
make demo-record DEMO=demos/my-tour.luau GAME=~/my-game
```

Every frame is saved at 30 frames a second, however fast the machine
draws. With `ffmpeg` on the `PATH` the frames go straight into an H.264
mp4 in `target/demo/`; without it, the demo says so and keeps numbered
PNG files in `target/demo/<name>-frames/` (with the ffmpeg command that
makes the video later). PNG frames of a Retina window take about 0.6 GB
a minute. The window closes when the demo ends. On macOS,
`brew install ffmpeg` installs it.

### In tests

```sh
ember-editor demo demos/my-tour.luau ~/my-game --check
```

`--check` plays with no window, at full speed, and skips Shell steps. It
exits 0 when the demo reaches its end, and 1 with the line that failed.
Rust tests can do the same with `ember_editor::demo::headless` and
`run_headless` (see `crates/ember-editor/tests/demo.rs`, which plays the
sample demo and checks the scene it saved).

## Write one

A demo is a list of steps. Each step waits for its target to show (up to
3 seconds, `demo.timeout` changes it), moves there like a person would,
and acts:

```lua
demo.say("Let's add a node.")
demo.click({ tooltip = "Add a node" })
demo.type("Sprite")
demo.key("enter")
demo.say("Now a name.", 0)
demo.click({ tooltip = "The node's name" })
demo.key("cmd+a")
demo.type("Hero")
demo.key("enter")
demo.key("cmd+s")
```

Start with `demo.dump()`: it prints every target on screen, with the text
or tooltip that names it, its kind (`text` or `tooltip`), the region it
is in and where. Run the script with `--check` while you write it:

```sh
ember-editor demo draft.luau ~/my-game --check
```

```text
"Add a node under the selected one (⌘A)." (tooltip, top bar) at 598,8 (28×28)
"Inspector" (text, right dock) at 817,52 (70×13)
"Position" (text, right dock) at 812,195 (58×12)
```

When a step fails, the demo stops with the script's line and what it saw
instead:

```text
draft.luau:2: no control shows "Add Nod" (text or tooltip) on screen now.
Closest: "Add a node under the selected one (⌘A)." (tooltip, top bar) …
```

```text
draft.luau:3: "Scene" matches 2 places, in reading order: 1 "Scene" (text, left dock)
at 26,52, 2 "Scene" (text, scene view) at 276,52. Add `index = …` (its number here)
or `within = "…"` (a region: top bar, status bar, left dock, …) to pick one
```

### Targets

A target names one control by what a person sees: its text or its
tooltip. Only what is visible counts (nothing behind a dialog, nothing
scrolled away), and an exact match wins over a close one.

| Target | Points at |
| --- | --- |
| `"Play"` | A visible text or a tooltip reading `Play` |
| `{ text = "main.escene" }` | A visible text only (a label, a button's title, a row) |
| `{ tooltip = "Add a node" }` | A control by its tooltip: the toolbar's icon buttons have no text |
| `{ tab = "Console" }` | A tab of a dock, a dialog or the bottom strip |
| `{ row = "Position" }` | An inspector row's label (drag it to scrub the value) |
| `{ row = "Position", field = 2 }` | The row's second field (Y); a dropdown row's `field = 1` is its button |
| `{ node = "Firefly" }` | A node of the open scene, in the scene view: its move gizmo's square while it is selected (drag it to move the node), else its origin. `"Firefly/Glow"` names a child; `fx`/`fy` point into the box it covers |
| `{ within = "dialog" }` | The middle of a region |

Names match loosely, so a demo survives small changes to the UI: case is
ignored, and so are a trailing `…`, `:` and a tooltip's shortcut
(`"Save the scene"` finds "Save the scene (⌘S)."). A name may also be
the start of a longer text, a whole word of it (three letters or more),
or its words in order (`"Add node"` finds "Add a node under the selected
one"). `exact = true` turns that off.

When several controls match equally well, the demo stops and lists them,
with one exception each way a person would not hesitate: the words in
the field being typed in never count (after `demo.type("Sprite")`,
`"Sprite"` is the result, not the search box), and inside one region a
text in a much smaller control wins (a row of the Add Node list over the
title of the description beside it). Otherwise, add `within` or `index`.

Keys that narrow or move the point:

| Key | Means |
| --- | --- |
| `within = "…"` | Only inside a region, or inside the panel holding a text (`within = "Inspector"`). `in = "…"` is the same (`["in"]`: `in` is a Luau word) |
| `index = n` | The n-th match in reading order (top to bottom, left to right) |
| `exact = true` | Only the exact text |
| `fx = 0.1, fy = 0.5` | Where in the control, as a fraction of its size (default: the middle) |
| `dx = 4, dy = -2` | Points from there |

Regions: `top bar`, `status bar`, `left dock`, `right dock`, `scene view`,
`bottom dock`, `bottom strip`, `zoom bar`, `tool strip`, `dialog`, and
`list` while a dropdown's list is open. `demo.dump()` prints the regions
on screen first.

### Every call

Every call waits for what it needs and raises an error naming its line
when it cannot go on; the demo stops there.

| Call | Does |
| --- | --- |
| `demo.say(text, seconds?)` | Shows a caption and waits `seconds` (default: long enough to read it; 0 goes on at once). It stays while the next steps play, until the next `say`; `demo.say()` hides it |
| `demo.wait(seconds)` | Waits, the editor running as usual |
| `demo.speed(factor)` | Plays faster (2) or slower (0.5) from here on. The viewer's `+` and `-` multiply it |
| `demo.timeout(seconds)` | How long a step waits for its target before the demo stops (default 3) |
| `demo.click(target, mods?)` | Glides the pointer to `target` and clicks it. `mods` holds keys down meanwhile: `"cmd"`, `"shift"`, `"alt"`, joined with `+` |
| `demo.double_click(target, mods?)` | As `click`, twice quickly |
| `demo.right_click(target, mods?)` | As `click`, with the right button |
| `demo.hover(target, seconds?)` | Glides to `target` and rests there (default 1.2 s: a tooltip shows) |
| `demo.drag(from, to, mods?)` | Presses on `from`, moves to `to` and lets go. `to` is a target, or `{ dx = 80, dy = 0 }` from where the drag started. `"cmd"` scrubs a value in big steps, `"shift"` in fine ones |
| `demo.scroll(target, notches)` | Turns the wheel over `target`: positive scrolls down, negative up |
| `demo.type(text)` | Types into the focused field, one character at a time. `\n` presses Enter, `\t` Tab and `\b` Backspace, as a person would: the script view indents a new line itself, and `\b` takes a level back before an `end`. Never into the Shell |
| `demo.key(chord, seconds?)` | Presses a key or shortcut: `"enter"`, `"escape"`, `"tab"`, `"cmd+s"`, `"shift+f5"`. `cmd` is Cmd on macOS and Ctrl elsewhere. Shown as a key chip. With `seconds`, holds it down that long: a player walks in the game (held in game time, even with `--check`) |
| `demo.shell(command)` | Types `command` and Enter in the Shell (see below) |
| `demo.find(target)` | Where `target` is now, or `nil`: `{ text, kind, x, y, w, h, within, count }`. Does not wait |
| `demo.wait_for(target, seconds?)` | Waits until `target` shows (default 5 s) |
| `demo.wait_gone(target, seconds?)` | Waits until `target` no longer shows (default 5 s): a dialog closed |
| `demo.dump(within?)` | Prints every target on screen, or inside `within` |

`print` writes to the terminal that started the demo. The script is
ordinary sandboxed Luau (`math`, `string`, `table`, `vector`), so a demo
can use variables, loops and functions; `demo.find` lets it branch on
what shows.

### Tips for a good demo

- **Caption, then act.** `demo.say("…", 0)` before a group of steps
  explains them while they play; a plain `demo.say("…")` waits for the
  viewer to read it.
- **Prefer what a person reads.** A tooltip or a label is steadier than
  a position, and reads well in the script.
- **Wait for things, not for time.** `demo.wait_for` and `demo.wait_gone`
  after a dialog opens or closes keep a demo right on a slow machine.
- **Keep it short.** 30 to 60 seconds holds attention; one feature a
  caption.
- **Check both themes.** `--theme light` plays the same demo in Ember
  Light.

## Safety

A demo drives a real editor on your computer, so it is held to a few
rules (ADR-style note: [why](#why-these-rules)).

- **Only your own clicks start a demo**: the `ember-editor demo` command
  and the Help menu. The editor bridge (MCP) has no way to start one, and
  the editor's Luau (scripts, the Console) has no `demo` table.
- **The Shell is yours.** It runs commands as you, so a demo never types
  there with `demo.type`; only `demo.shell("…")` does, with a plain
  string written in the script. Before the demo starts, the editor reads
  the script and shows every command it will type, in a dialog. **Type
  Them** lets them run; **Skip Shell Steps** (or Escape) plays the rest
  of the demo and shows a caption where each would have been. A command
  built at run time (a variable, `..`, a function's result) is refused
  before the demo starts, so the list you agree to is the whole list.
  `--check` and tests always skip them.
- **Your games stay as they are.** The demo writes only in its work
  folder: a copy of the game you gave, and games New Game creates there.
- **Sandboxed Luau.** A demo script cannot read or write files, start
  programs or reach the network: it has the `demo` table and the safe
  standard libraries. A step that runs longer than 10 seconds without
  yielding stops the demo.

### Why these rules

The demo tool injects input into a live editor, and that editor holds a
terminal. A script that could type into it would be a script that runs
commands on the viewer's machine, so the Shell is handled as a
permission, not as a text field: commands are declared as literals,
listed before anything happens, and need a yes. Reading them from the
script's text (not from a run) makes the list complete, which a dry run
could not promise for a script with branches. Keeping the bridge out
means a connected AI client can read and edit a scene, but cannot take
over the pointer and keyboard; a person starts every demo. The work
folder keeps a demo from saving over a game: it is a show, not an edit.
