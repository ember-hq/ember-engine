# Dissolving one look into another

A `Dissolve2D` turns one picture of a place into another: day into night,
the room into the memory of it (ADR-158).

Give it two children. The **first** is the look that leaves, the **second**
the look that comes; each can hold as many nodes as you like. Then move
`progress` from 0 to 1.

```text
Dissolve2D            progress 0 … 1
├── Day  (Node2D)     sky, sun, house with dark windows
└── Night (Node2D)    sky, moon, house with a lit window
```

At 0 only `Day` is drawn and at 1 only `Night`, at no extra cost. Both keep
running the whole time: scripts, physics and sounds do not stop with the
picture. Put what both looks share, the player for one, outside the dissolve,
with a higher `z` to stay in front.

## Moving it

On the timeline, add a track for the dissolve's `progress` and key 0 and 1
(see [animation](animation.md)). Or add a `Tween` under the dissolve with
`property` set to `progress`, `to` to 1 and a `duration`, and call its
`tween:play()` from a script.

## How it looks

`material_params` of the built-in `dissolve` shader:

| Parameter | What it does |
|---|---|
| `pattern` | what goes first: 0 noise, 1 a wipe, 2 a circle opening |
| `toward` | where the wipe goes, `(1, 0)` to the right |
| `centre` | where the circle opens, 0 to 1 across and down the view |
| `edge_width`, `edge_color` | the burning edge; width 0 for none |
| `grain` | noise only: more makes smaller holes |

For any other shape, set `material` to your own `.eshader`. It needs
`uniform float progress` and `uniform bool inverse`: with `inverse` off draw
what has not gone yet, with it on draw only what has.

`crates/ember-player/dissolvecheck` is day turning into night and back,
with all three: `make player PROJECT=crates/ember-player/dissolvecheck`.

## Limits

- A dissolve inside another's look does not blend: it shows its nearer one.
- Keep `Darkness2D` outside the looks: it darkens the whole view.
