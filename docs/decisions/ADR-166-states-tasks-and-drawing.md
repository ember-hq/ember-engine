# ADR-166: States, tasks and drawing, for scripts

Status: accepted 2027-01-02. Round 2 of 0.6.5 ("what every game builds for
itself"). Built.

## Context

Three things every game's scripts make for themselves, each time a little
wrong: a state machine for whoever thinks, a way to say "wait two seconds,
then", and a way to draw a bar or a line without a node for it.

## Decision

### `StateMachine`, a node

It runs the machines `AnimationPlayer` already has (ADR-155: same file, same
editor view, same conditions) for a script: `enter_<state>`,
`update_<state>` and `exit_<state>` of its `target`, the parent by default. A
state's animation may be empty. One change a step; the first arrow that holds.
`time`, the seconds in the state, is a parameter of every machine, unless a
script sets one of that name.

Not taken: a second format and a second editor for "logic" machines (one thing
to learn is better than two), and states as child nodes with scripts each (a
file for every three lines).

### `task`

`task.start(fn)` runs a function that may wait: `task.wait(seconds?)`,
`task.wait_signal(node, signal, timeout?)`, `task.wait_until(fn, timeout?)`.
Under it are Luau's coroutines, whose library is open now.

- Game time, as `tree.after`: a paused game's tasks wait. So a replay and a
  test give the same run.
- A task belongs to the node whose script started it and ends with it.
- An error names the line and ends the task, not the script.
- No `await` word: Luau has none, and a call that waits reads the same.

### `draw(self)` and `paint`

A script's `draw` runs once a frame, after everything has moved, and leaves a
list of drawings; the tree draws the list with the node, over it and under its
children. The list stays until the next.

- Called after the frame's work, not from inside the drawing: a script may use
  every call there, and drawing twice (a screenshot) draws the same.
- The table is named `paint`: `draw` is the function's own name.
- It is no `Callback`, whose list cannot grow in a patch release; the script
  host has `draws` and `draw`, both with defaults.

### `Line2D` and `Polygon2D`, nodes

Points with a width, and points filled, with handles in the editor. Their
triangles come from `ember_scene::strokes`, which `paint` uses too. A line's
pieces share the inner side of each corner, so a see-through line has no
darker spots where it turns. They are worked out again only when something
about them changes.

## As built

- `AnimationPlayer` machines have `time` too, and may have states without an
  animation: what plays goes on.
- A corner sharper than about 29 degrees is cut flat, or it would be a long
  needle.
