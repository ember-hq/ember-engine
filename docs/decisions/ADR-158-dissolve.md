# ADR-158: A dissolve between two looks

Status: accepted, 2027-01-01. Engine 0.6.3.

## What it is for

One picture of a place turns into another in front of the player: day into
night, the room into the memory of it, a ruin into what it was. It is keyed
on the timeline, like any other property.

## Decision

A node, `Dissolve2D`. Its **first child** is the look that leaves, its
**second** the look that comes; each is a whole subtree. Further children are
drawn as usual.

- `progress`, 0 to 1. At 0 only the first look is drawn, at 1 only the
  second, and no shader runs: a finished dissolve costs nothing.
- `material`, a shader: `dissolve` (built in) or a project `.eshader` that
  has the uniforms `progress` and `inverse`. `material_params` are its other
  values. The built-in gains `pattern` (noise, wipe, circle), `toward` and
  `centre`.
- `z` sorts the whole dissolve among the other nodes, as one block. Inside a
  look, nodes sort by their own `z`.

Between 0 and 1 each look is drawn on a layer and laid down through the
shader, the leaving one with the pixels the coming one takes cut out
(`inverse` off and on). The two masks are the same noise, so nothing is drawn
twice and nothing is left bare.

Both looks keep running: their scripts, physics and sounds do not know which
is shown. Hiding a look does not stop it.

## Why not

- **A transition between two scenes.** Two scenes running at once is a far
  larger change, and what the plan asks for is two looks of one place.
- **Two node paths instead of the first two children.** Children need no
  names to be kept right, and the tree shows which is which.
- **New renderer code.** Layers and shaders already do this on desktop and
  web.

## Limits

- A dissolve inside a look does not blend: it shows its nearer look.
- `Darkness2D` darkens the whole canvas, so it belongs outside the looks.
  Lights in either look light it while both are drawn.
- A renderer without layers (the headless one) switches at 0.5.
