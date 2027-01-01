# ADR-155: the animation timeline

Status: accepted 2026-12-31. Rounds 1 to 5 built.

## Context

A game can move one property with a `Tween` and play frames with an
`AnimatedSprite`. Nothing keys several nodes against one clock: a door
that opens, creaks and lets the light in is three nodes, two timers and a
script. Bones (planned next) need that clock to hold their poses.

The person works on a timeline they can scrub. The AI works on the same
animation as text and through calls. Neither is the second-class way.

## Decision

### A node and a file

- **`AnimationPlayer`**, a node in `ember-scene`. `file` names an
  animation file, `root` is the node its paths start from (`..`, the
  parent, by default), `autoplay` names the animation to start with, and
  `speed` multiplies time.
- **`.eanim`**, a text file in the scene files' notation, holding any
  number of named animations. Scenes and instances share it, and it
  reloads while the game runs.

```ron
(
    format: 1,
    animations: {
        "open": (
            length: 0.8,
            repeat: Once,          // Once, Loop, PingPong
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

### Tracks and keys

- A **value** track names a node and a property, `material_params/<name>`
  included. Numbers, `Vec2` and colours are eased; whole numbers are
  rounded; booleans and text change at the key.
- `ease` belongs to the stretch that leaves a key: the engine's `Ease`,
  `Hold` (stay until the next key), or `Curve(x1, y1, x2, y2)`, the
  cubic curve every animation tool draws.
- A **call** track calls a method of the node's script. A **sound** track
  plays a clip.
- A step that passes several event keys runs each of them, in order,
  across a loop's end too. Seeking runs none. A step of no time (a
  hit-stop) runs nothing.

### Playing

- Script: `play(name, {blend, from, speed, layer, weight})`, `stop`,
  `pause`, `seek`, `is_playing`, `current`, `time`, and the signal
  `animation_finished(name)`.
- **Crossfade**: for `blend` seconds numbers, vectors and colours go from
  the old animation to the new one; what cannot be mixed changes halfway.
- **Layers**: a higher layer covers the lower ones by its `weight`, only
  in the properties it keys. Stopping one gives back what it covered.
- A crossfade cut short goes on from where it had got to.
- A property that two players key takes the value of the later one in
  the tree. A missing node or property is skipped, said once.
- The player writes when its turn comes in `process`, in tree order: what
  runs after it wins. `Tween` stays for one-off moves.

### State machine

An animation file may hold `machines`: states that each name an
animation, and transitions with a blend time, taken at the end of an
animation or when a parameter a script set (`set_param`) meets a
condition. It is data, so the editor can draw it and a tool can write it.

- One transition a step, the first that holds, in file order. `*` stands
  for any other state.
- A trigger is kept until a transition takes it. Entering a state restarts
  its animation.
- A machine runs on a layer; `play` on that layer ends it.
- Scripts, the editor API and the MCP tools write machines, and the
  Timeline tab draws them (**States**). Where a person put a state is kept
  in the file (`at`), so it travels with the machine; `set_machine` keeps
  the places of the states it names again.

### The editor and tools

- A timeline panel along the bottom: scrub, add, move and remove keys,
  pick the ease and drag its curve.
- **Recording**: while armed, a change made in the inspector or by
  dragging in the view becomes a key at the playhead.
- Scrubbing writes values into the open scene and takes them back before
  anything else reads or changes it. The saved scene never changes by
  previewing.
- The editor API and the MCP tools read and write animations and keys
  with the same operations as the panel. Every change is saved at once; the
  panel's undo keeps the file's earlier texts, so it takes back theirs too.

### Staying a patch

- Everything is new; no existing public type gains a field or a variant.
- The editor crate's own Rust types (`BottomTab`, `EditorCommand`,
  `Panels`) gain the timeline. The crate is not published and games do not
  build on it.
- The node borrows an existing icon until the icon sheet may grow (0.7).

## Rounds

1. The file, the player, value, call and sound tracks, script API, guide.
2. Crossfade and layers.
3. The timeline panel, recording, editor API and MCP tools.
4. State machines.
5. With bones: nested animations and Spine import.

## Considered

- **Keys inside the scene file**: no sharing between scenes, and scene
  files grow past reading.
- **Growing `Tween`** into a timeline: its single target and two values
  are what makes it simple.
- **A binary format**: faster to load and useless to a tool that writes
  text.
