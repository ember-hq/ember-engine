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

## The node

| Property | |
|---|---|
| `file` | the `.eanim` file |
| `root` | where the tracks' paths start (`..`) |
| `autoplay` | the animation to start with |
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
`is_playing(layer?)`, `current(layer?)` and `time(layer?)`. Without a layer,
`stop`, `pause` and `is_playing` mean all of them, and the others the base.
`speed` belongs to the player, so every layer shares it.

`play` of the animation already playing does not start it over; `stop` first
if it should.

## Order

The player writes when its turn comes in `process`, in tree order. A script
that runs after it and sets the same property wins for that frame.
