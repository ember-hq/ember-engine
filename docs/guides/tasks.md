# Code that waits: tasks

A cutscene, a boss's attack, a tutorial: "say this, wait two seconds,
open the door, wait until the player walks in". Written with timers and
flags it falls apart into pieces. In a *task* it stays one function, read
from top to bottom:

```lua
function ready(self)
  task.start(function()
    self:say("Who goes there?")
    task.wait(2)
    local came, who = task.wait_signal("../Door", "body_entered", 10)
    if not came then
      self:say("Nobody. Good.")
      return
    end
    self:say(`You again, {who.name}.`)
    task.wait_until(function() return input.pressed("confirm") end)
    self:get_node("../Gate"):call("open")
  end)
end
```

The game goes on while a task waits. Nothing runs at the same time as
something else: a task runs until its next wait, then the rest of the
frame does.

## The calls

| Call | What it does |
|---|---|
| `task.start(fn, ...)` | Runs `fn(...)` now, until its first wait. Gives the task back. |
| `task.wait(seconds)` | Goes on after that much game time. |
| `task.wait()` | Goes on in the next frame. Returns that frame's `dt`. |
| `task.wait_signal(source, name, timeout?)` | Goes on when the node emits the signal: `true` and its arguments. `false` once the time is up. |
| `task.wait_until(fn, timeout?)` | Asks `fn()` every frame, and goes on once it is true. `false` once the time is up. |
| `task.stop(t)` | Ends a task where it waits. |
| `task.is_running(t)` | Whether it is not over yet. |

The `wait` calls work in a task only: anywhere else they are an error that
says so.

## Moving something over time

```lua
local function slide(self, to, seconds)
  local from, t = self.position, 0
  while t < 1 do
    t = math.min(t + task.wait() / seconds, 1)
    self.position = from + (to - from) * t
  end
end

function open(self)
  task.start(function()
    slide(self, self.position + vec2(0, -48), 0.8)
    self:emit("opened")
  end)
end
```

`slide` is a plain function. It may wait because a task calls it.

## One at a time

Starting the same attack twice runs it twice. Keep the task and stop the
old one first:

```lua
function attack(self)
  if self.attacking then task.stop(self.attacking) end
  self.attacking = task.start(swing, self)
end
```

For something that is always in one of a few states (a guard who idles,
walks, chases), a state machine reads better:
[state-machines.md](state-machines.md).

## Good to know

- A task belongs to the script that started it. It is dropped when that
  node leaves the tree, and it stands still while the node is paused. Game
  time counts, so `tree.set_time_scale(0.5)` makes it wait twice as long.
- A mistake in a task is the script's mistake, with its file and line, and
  stops the script as any other does.
- A signal of a node that is gone never comes. Give `wait_signal` a
  `timeout` when that can happen.
- After a hot reload, a task that is under way finishes with the old code.
- Breakpoints work in tasks.
- Luau's own `coroutine` library is there for generators
  (`coroutine.wrap`). `task.wait` does not work inside a coroutine you made
  yourself.
- To do one thing later, `tree.after(seconds, fn)` is enough.
