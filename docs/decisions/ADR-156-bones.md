# ADR-156: bones

Status: accepted 2026-12-31. Rounds 1 to 4 built.

## Context

A character today is one `AnimatedSprite`: every move is drawn frame by
frame. Cut-out and skinned characters need bones. The timeline (ADR-155)
is the clock that holds their poses.

A person poses by dragging bones in the view. An AI builds and animates
the same character through the editor API. Both write the same files.

## Decision

### Bones are ordinary nodes

```
Hero (Skeleton2D)
└ Hip (Bone2D)
  ├ Chest (Bone2D)
  │ ├ TorsoArt (Sprite)
  │ └ Head (Bone2D)
  │   ├ Face (AnimatedSprite)
  │   └ Hurtbox (Area2D)
  └ Thigh (Bone2D) …
```

- `Bone2D` is a `Node2D` with a `length` and a rest pose. `Skeleton2D` is
  the root of one character.
- A picture hangs on a bone by being its child. A hitbox too.
- So nothing new is needed for: animating a pose (value tracks), recording
  one (Rec), swapping a face or a hand (a key on `frame` or `texture`),
  writing one from a script or an AI tool.
- **Rest pose**: each bone keeps the pose it was built in. The editor can
  go back to it, and bending is measured from it.

### Draw order

`z` counts from the parent's, but every node is sorted against all the
others, so two characters' parts would interleave. A `Skeleton2D` keeps
its parts together: their `z` orders them among themselves, and the
skeleton's `z` places the whole character.

### Reach and springs

- `Reach2D`: two bones reach for a target node (a foot for the ground, a
  paw for a button), with a bend side and a weight from 0 to 1.
- `Spring2D`: a bone that lags and settles (tail, ears, hair), with
  stiffness, damping and gravity.
- Both run after every animation has written, wherever the nodes are in
  the tree. Springs first, then reach.
- Both work on a mirrored character (`scale.x = -1`).

### Skins

A `.eskin` file names, for parts of a skeleton (by node path), the picture
and region each shows. `Skeleton2D.skin` picks one; scripts change it.

### Bending

- `Mesh2D`: a picture cut into triangles, each corner following up to four
  bones by weight. Its mesh and weights are a `.emesh` text file.
- It needs textured triangles in the renderer: a new `RenderingServer`
  method with a default, drawn by wgpu on desktop and web.
- The editor covers the picture's solid pixels with a grid of triangles
  (even triangles bend better than ones fanned from an outline), gives
  first weights by distance to the bones lying over the picture, and lets
  a person move corners and paint weights.

### The editor and tools

- Bones drawn in the view. Drag a joint to turn a bone, drag its tip to
  set its length, draw a new bone by dragging from a tip.
- With Rec on, posing keys the timeline.
- The editor API and MCP tools already create nodes and set properties.
  They gain: rest pose, skin and mesh operations.

### Spine import

A one-time converter, written by us, from a Spine JSON export and its
atlas to a scene, a `.eanim`, a `.eskin` and `.emesh` files. No Spine
runtime code.

Spine's licences cover its runtimes and its editor; neither text mentions
a loader written independently. Reading them that way is our inference,
not legal advice.

Imported: bones, slots, skins, region and mesh attachments, two-bone IK,
bone, slot, draw-order, deform and event timelines. Refused with a message
naming what was found: path and transform constraints, two-colour tint,
clipping, shear.

### Staying a patch

New nodes, new files and defaulted trait methods only. No new field on
`Transform2D` (so no shear), no new icons until 0.7.

## Rounds

1. `Skeleton2D`, `Bone2D`, rest pose, draw order; bones drawn and posed in
   the editor. A cut-out character is usable.
2. Reach, springs, skins.
3. Textured triangles, `Mesh2D`, weight painting.
4. Spine import and nested animations (ADR-155 round 5).

The **Bones** demo grows with each round.

## Considered

- **A skeleton as one data asset with slots**, as Spine stores it: compact,
  but its parts would not be nodes, so the timeline, hitboxes, scripts and
  tools would each need a second way in.
- **Spine's runtime**: ties every game's makers to a Spine licence.
- **DragonBones import**: its tool has moved to a new product and its
  format's licence is unchecked. Later, if someone needs it.
