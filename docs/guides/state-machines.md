# State machines for scripts

A guard walks his round, sees you, runs after you, loses you, goes back. In
one `process` that is a pile of flags. As a *state machine* it is a few
states, each with its own small functions, and arrows that say when to go
from one to another.

## Three steps

1. Add a **StateMachine** node under the node with the script. Give it a
   `file` (`guard.eanim`, made if it is not there) and a `machine` name.
2. Select it. The Timeline tab shows its **States**: double-click for a new
   state, drag from a state's edge to another for an arrow, click an arrow
   to say when it is taken.
3. Write the functions in the parent's script. Each is optional:

```lua
function enter_patrol(self, from)      -- once, on the way in
  self.agent:go_to(self.next_stop)
end

function update_patrol(self, dt)       -- every frame, while in it
  self.brain:set_param("seen", self:sees_player())
end

function exit_patrol(self, to)         -- once, on the way out
  self.agent:stop()
end

function enter_chase(self, from)
  self.agent:follow("../Player")
end
```

A state's name becomes part of a function's name, so every character but
letters, digits and `_` turns into `_`: `look around` has
`enter_look_around`. Click a state in the editor to read its three names.

## When an arrow is taken

An arrow holds when all its conditions do. Without any, and without `at_end`,
it holds at once.

| Condition | Holds when |
|---|---|
| `Is("seen", Bool(true))` / `Not` | the parameter is, or is not, the value |
| `Above("speed", 10.0)` / `Below` | the number is above, or below |
| `Trigger("hit")` | a script called `trigger("hit")`; used up by the arrow |
| `Above("time", 2.0)` | the machine has been in the state that many seconds |

`time` is counted for you, unless a script sets a parameter of that name. An
arrow from `*` starts in any state. The first arrow that holds is taken, one
a frame; then the new state's `update_` runs.

## From the script

```lua
local brain = self:get_node("Brain")
brain:set_param("seen", true)
brain:trigger("hit")
brain:go("dead")            -- there at once, whatever the arrows say
print(brain:state(), brain:time())
```

`state_changed(machine, from, to)` is emitted at every change; connect it, or
wait for it in a [task](tasks.md).

## The node

- `target`: whose script has the functions; the parent, `..`, unless you
  change it.
- `player`: an `AnimationPlayer` that plays the states' animations. A state's
  animation may be empty: what plays goes on.
- `physics`: on, it steps with `physics_process`, for states that move a body.
- `running`: off, it stays where it is.

Two machines for one script (legs and hands) are two nodes; give their states
different names.

While the game runs, the state it is in is lit in the same view, for a node
selected under *Running game*.

The file is the one an `AnimationPlayer` has, and so are the machines in it:
[animation.md](animation.md). An AI makes one with `animation_change`, op
`set_machine`; an editor script with `editor.set_machine`.
