# ADR-164: Comfort

Status: partly built. Collision shapes, the free camera and find and replace
are in (2027-01-02); folding and several cursors are proposed. Round 6 of 0.6.4
("AI and developer together"), the last one.

## Context

The editor can do the work now. Five things other engines' users expect are
still missing: finding and replacing across a project, folding code, several
cursors, seeing collision shapes while the game runs, and looking around a
running game with the editor's own camera (today the Game tab shows only what
the game's camera shows, and the Scene tab shows the saved scene).

## Decision

### Find and replace in the project

⇧⌘F (Ctrl+Shift+F) opens a **Search** window: what to find, what to put
instead, and three switches: match case, whole word, regular expression.

- It searches the game's text files: scripts, shaders, notes, scenes and the
  other data files. Results are grouped by file; a click opens the line.
- **Replace** covers scripts, shaders and notes. Scenes and data files are
  listed but not rewritten: a text replace can break them, and renaming a
  node or a file already has its own way.
- Every change is listed with its new text before anything happens, and can
  be left out. One **Undo replace** puts all the files back, as long as
  none changed since.
- Unsaved text in an open script is what gets searched and changed.

For the AI and editor scripts: `find_in_project` and `replace_in_project`
(which first answers with what it would change, and changes it only when
told), `editor.find_in_project` and `editor.replace_in_project`. A replace
made during an AI's task shows in the review (ADR-160).

Regular expressions need the `regex` crate (MIT or Apache), a new dependency
of the editor.

### Folding

A small arrow by the line number folds a function, block or table that spans
lines; ⌥⌘[ folds the one around the caret and ⌥⌘] unfolds. A fold opens by
itself when anything goes inside it: a search, an error, a breakpoint's stop.
Folds are kept per file while the editor is open.

### Several cursors

- ⌘D selects the next place the selection appears and adds a cursor there.
- ⌥-click adds a cursor; ⌥⌘↑ and ⌥⌘↓ add one on the line above or below.
- Typing, deleting, moving, pasting and Tab apply to all of them, as one
  undo step. Pasting as many lines as there are cursors gives one to each.
- Escape goes back to one. Completion follows the first.

This is the largest change of the round: the code editor assumes one cursor
almost everywhere.

### Collision shapes while playing

A **Shapes** button over the game view, also Collision Shapes in the View menu,
draws the running game's collision shapes, areas, tiles' collision and
joints over the picture, in the editor's colours: solid bodies, areas and
disabled ones differ, and a shape touching another lights up.

For the AI: `viewport_picture` takes `shapes: true`, and editor scripts have
`editor.show_shapes(on)`. A game played in its own window does not draw them.

### Looking around the running game

The Game tab gets a **Free camera** button: the game keeps running (or holds,
with Pause) while you pan and zoom away from what its camera shows. Clicking
picks a node and the live inspector edits it, as today; a selected node can
be dragged. Turn it off and the game's camera is back. The game itself cannot
tell: its camera and scripts are unchanged. Dragging a node ends the run's recording
there, as any change by hand does.

For the AI: `viewport_picture` takes `camera: { x, y, zoom }`.

The free view is drawn without the game's screen passes and sharp-pixel
picture, which belong to the game's own view.

This is how we read the plan's "the game running inside the editor view".

## Not in this round

- Renaming a symbol across files, or "go to definition".
- Multiple selections by column (box select).
- Shapes in exported or web games.
- Moving a node in the running game back into the scene, beyond the live
  inspector's Keep.

## Order

1. Collision shapes, then the free camera (they share the overlay).
2. Find and replace: the search, its window, then MCP and editor scripts.
3. Folding.
4. Several cursors.

Each ends with a recorded run in a real window, which found what headless
tests missed in the last round.

## Done when

- A body's shape and a tile map's collision sit on the picture where they
  collide, at any camera zoom.
- With the free camera on, a node off screen can be found, picked and moved;
  a replay of the run plays the same.
- A word renamed across three files, one of them open and unsaved, comes back
  with one Undo replace. An AI does the same with MCP tools alone.
- A folded function opens when a breakpoint stops inside it.
- ⌘D three times and one typed word changes three places, and one undo
  restores them.
- Nothing is slower with all of it off.

## Limits to know

A patch release: no public type gains a field or a variant, so the new
windows and buttons are their own types beside the existing ones.
