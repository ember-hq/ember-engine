# Animations on a timeline

An `AnimationPlayer` plays the animations of an `.eanim` file: properties
that move, script methods called and sounds, all against one clock.

For one value from here to there, a `Tween` is simpler. For the frames of a
sprite sheet, an `AnimatedSprite`.

## The file

```ron
(
    format: 1,
    animations: {
        "open": (
            length: 0.8,
            repeat: Once,
            tracks: [
                Value(node: "Door", property: "rotation", keys: [
                    (at: 0.0, value: Float(0.0), ease: CubicOut),
                    (at: 0.8, value: Float(-1.6)),
                ]),
                Call(node: ".", keys: [(at: 0.4, method: "let_light_in")]),
                Sound(keys: [(at: 0.0, clip: "sounds/creak.wav", volume: 0.8)]),
            ],
        ),
    },
)
```

- `length` is in seconds. `repeat` is `Once` (the default), `Loop` or
  `PingPong`.
- `node` is a path from the player's `root`, which is its parent unless you
  set it. `"."` is the root itself.
- A file saved while the game runs is read again.

### Value tracks

`property` is any property of the node, or `material_params/<name>` for a
shader parameter. Numbers, `Vec2` and colours move between keys; whole
numbers are rounded; booleans and text change at the key.

`ease` says how the value leaves a key: `Linear` (the default), any ease a
`Tween` has, `Hold` to stay until the next key, or
`Curve(x1, y1, x2, y2)`, a cubic curve as animation tools draw it.

### Call and sound tracks

A call key names a method of the node's script, with `args` if it takes any:
`(at: 0.5, method: "spark", args: [Int(3)])`. A sound key names a clip, with
`volume` and `pitch`.

Every key the clock passes runs once, in order, across the end of a lap
too. `seek` runs none.

A `Vec2` value is written `Vec2(0.0, 8.0)`, a colour `Color(1.0, 0.5, 0.0, 1.0)`.

## In the editor

The **Timeline** tab of the bottom dock shows the animations of the selected
`AnimationPlayer` (else of the scene's first). Each track is a lane, each key
a diamond.

- **Look**: click or drag on the ruler to move the playhead; the scene view
  shows the animation there. Play runs it. The scene itself is not changed,
  and saving writes it as it was.
- **Keys**: drag a diamond to move it, double-click a lane to add one, click
  one and press Delete to take it away. With a key selected, the arrows next
  to its ease change it; a `Curve` has two handles to drag.
- **Record**: press Rec, put the playhead at a time, then change nodes under
  the player's `root` in the view or the inspector. Each change becomes a key.
  The first key of a new track after 0 also writes one at 0, with what the
  node held. A change to a node outside the root stays a change to the scene.
- **Calls and sounds**: type a method's name, or a sound file, next to the
  repeat button: it is added at the playhead. Calls go to the root node; for
  another node, write the key in a script or in the file.
- **Undo**: the panel's Undo and Redo, or the usual keys after a click in it,
  work on the file, changes made by scripts and AI tools included.

## From the editor's scripts and AI tools

```lua
local file = "anims/door.eanim"
editor.set_animation(file, "open", { length = 0.8 })
editor.set_key(file, "open", 0,   { node = "Door", property = "rotation", value = 0, ease = "CubicOut" })
editor.set_key(file, "open", 0.8, { node = "Door", property = "rotation", value = -1.6 })
editor.set_key(file, "open", 0.4, { node = ".", method = "let_light_in" })
```

`editor.set_machine(file, name, { start = "idle", states = {...},
transitions = {...} })` writes a machine (`when = { { "speed", "above", 10 } }`),
`editor.machines(file)` reads them and `remove_machine` takes one out.
`editor.animation(file)` reads it back; `remove_key`, `move_key` and
`remove_animation` take things away. An AI working through the editor bridge
has `animation_read` and `animation_change`. Every change is written to the
file at once, keeping the comment at its top; comments further down are not
kept.

## Crossfade

```lua
anim:play("run", { blend = 0.2 })
```

For `blend` seconds, numbers, vectors and colours go from the old animation
to the new one; booleans and text change halfway. With nothing playing, they
go from what the nodes hold. Only the new animation's calls and sounds run.

## Layers

A layer is a second animation on top of the first: an arm that waves while
the legs keep walking, a flash on a hit.

```lua
anim:play("walk")
anim:play("wave", { layer = 1 })
-- later
anim:stop({ layer = 1, blend = 0.2 })
```

- Layer 0 is the base. A higher layer covers the lower ones, only in the
  properties it keys, by its `weight` (1 covers fully, 0.5 halfway).
- A layer that reaches the end of a `Once` animation holds there until you
  stop it.
- Stopping a layer above the base gives back what it covered: the layers
  below, or what the property held before. Stopping the base leaves its
  values as they are.
- `animation_finished` gives the animation's name, whatever its layer.

## State machines

A machine says which animation plays, and when to go to another. It lives in
the same file, next to the animations:

```ron
machines: {
    "hero": (
        start: "idle",
        states: {
            "idle": (animation: "idle"),
            "walk": (animation: "walk", speed: 1.5),
            "jump": (animation: "jump"),
        },
        transitions: [
            (from: "*", to: "jump", when: [Trigger("jump")]),
            (from: "idle", to: "walk", blend: 0.2, when: [Above("speed", 10.0)]),
            (from: "walk", to: "idle", blend: 0.2, when: [Below("speed", 10.0)]),
            (from: "jump", to: "idle", at_end: true),
        ],
    ),
},
```

Set the player's `machine` to `hero`, then tell it what happens (a
`StateMachine` node runs the same machine for a script instead: a guard's
mind, a boss's phases; see [state-machines.md](state-machines.md)):

```lua
local anim = self:get_node("Anim")
anim:set_param("speed", math.abs(velocity.x))
if input.is_action_just_pressed("jump") then
    anim:trigger("jump")
end
```

- Each step takes at most one transition: the first in the list that holds.
  `from: "*"` means any state but the one it goes to.
- All conditions of `when` must hold: `Trigger`, `Is`, `Not`, `Above`,
  `Below`. An unset parameter is above and below nothing, and is no value,
  so only `Not` holds.
- With `at_end`, it waits for the animation to end, or to finish a lap of
  one that repeats.
- A trigger stays pulled until a transition takes it, so a jump pressed a
  little early is not lost. `set_param(name, nil)` lets it go.
- Entering a state starts its animation from the beginning, after `blend`
  seconds of crossfade. A state's `speed` multiplies the player's.
- `anim:state()` says where it is. `anim:start_machine(name, {layer, blend,
  weight})` runs one on any layer, and `play` on that layer ends it.
- Paused layers and a `speed` of 0 take no transitions.

### Drawing it in the editor

**States** in the Timeline tab shows the player's machines as boxes and
arrows; **Keys** brings the lanes back.

- Type a name in **New machine**, then double-click the empty view for each
  new state. Drag a box to place it, the view to move around.
- Drag from a box's dot to another box to link them. Drag from **any**'s dot
  for a transition from every state.
- Click a state to pick its animation and speed, or to begin in it. Click an
  arrow to set its blend, **At end**, and its conditions, written as
  `speed > 10, jump` (also `<`, `=`, `!=`).
- A selected state's name can be typed over. A selected arrow can be moved
  earlier or later with **‹** and **›**: the first that holds is taken.
- Delete takes the selection away, Undo brings it back.
- In **Keys**, **Edit** renames or deletes the animation. The machine's
  states follow a new name; scenes and scripts that name it do not.
- While the game plays, the state it is in is lit.

Every change is written to the `.eanim` at once. A box's place is kept there
as `at`, which the game ignores.

## The node

| Property | |
|---|---|
| `file` | the `.eanim` file |
| `root` | where the tracks' paths start (`..`) |
| `autoplay` | the animation to start with |
| `machine` | the state machine to run from the start, in place of `autoplay` |
| `speed` | 1 is the file's pace, 0 holds |

## From a script

```lua
function ready(self)
    self:connect("Anim", "animation_finished", "after")
    self:get_node("Anim"):play("open")
end

function after(self, name)
    print(name, "is over")
end
```

`play(name?, {blend?, from?, speed?, layer?, weight?}?)`,
`stop({layer?, blend?}?)`, `pause(layer?)`, `seek(seconds, layer?)`,
`is_playing(layer?)`, `current(layer?)`, `time(layer?)`, and for machines
`start_machine`, `state(layer?)`, `set_param`, `param` and `trigger`. Without a layer,
`stop`, `pause` and `is_playing` mean all of them, and the others the base.
`speed` belongs to the player, so every layer shares it.

`play` of the animation already playing does not start it over; `stop` first
if it should.

## Order

The player writes when its turn comes in `process`, in tree order. A script
that runs after it and sets the same property wins for that frame.

## Animations inside animations

An `AnimationPlayer` has an `animation` property: setting it plays that one,
and `""` stops. Key it on another player's timeline to run this player's
animation from that moment: a face that blinks inside a walk, a torch that
flickers inside a cutscene. Give the track a key at 0 (`""` for "nothing
yet"), as a track holds its first key's value before it. Scrubbing the outer
timeline shows the inner animation too.
